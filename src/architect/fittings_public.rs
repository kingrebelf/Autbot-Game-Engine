//! Counters, waiting rooms, staff rooms, libraries, post offices, museums, courts and council chambers.
//! Shared parts are in fittings_civic.rs; the frame and conventions are those of furniture.rs.

use super::fittings_civic::*;
use super::furniture::*;
use super::greenery::{box_shade, floor_shade};
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

impl F {
    pub(super) fn public_fitting(&mut self, item: &str) -> bool {
        match item {
            // front of house
            "public_counter" | "service_counter" | "ticket_window" => self.glass_counter(item),
            "issue_desk" | "nurse_station" | "booking_desk" | "reception_point" => self.island_desk(item),
            "entry_mat" => self.entry_mat(),
            "hand_gel" => self.hand_gel(),
            "beam_seats" => self.beam_seats(),
            "leaflet_rack" | "newspaper_rack" => self.leaflets(),
            "ticket_machine" | "self_checkout" | "fingerprint_station" | "scales" => self.info_kiosk(item),
            "metal_detector" => self.detector(),
            "bag_scanner" => self.bag_scanner(),
            "turnstiles" => self.turnstiles(),
            "rope_line" => self.ropes(),
            "kiosk_counter" => self.food_kiosk(),
            // staff
            "vending_machine" => self.vendor(),
            "water_cooler" => self.cooler(),
            "photocopier" => self.copier(),
            "server_rack" => self.server(),
            "locker_row" => self.lockers(),
            "locker_bench" => self.changing_bench(),
            "steel_shelving" => self.steel_shelves(),
            "pigeonholes" | "sorting_frame" => self.cubbies(item == "sorting_frame"),
            "po_boxes" => self.po_boxes(),
            "vault_safe" => self.strong_safe(),
            "break_counter" => self.tea_point(),
            "canteen_table" => self.canteen(),
            "fixed_table" => self.fixed_seats(),
            "serving_line" => self.serving(),
            "tray_rack" | "linen_cage" | "mail_cage" | "ball_cage" => self.cage(item),
            // library and post
            "book_stack" | "low_book_stack" => self.stack(),
            "reading_table" => self.reading_table(),
            "card_catalogue" | "map_drawers" => self.many_drawers(item == "map_drawers"),
            "parcel_table" => self.parcels(),
            "sorting_machine" => self.sorter(),
            "conveyor" => self.belt_line(),
            // museum
            "display_case" | "table_case" => self.museum_case(item == "table_case"),
            "medicine_cabinet" | "lab_fridge" | "trophy_case" | "wall_case" => self.glass_cupboard(item),
            "dinosaur" => self.dinosaur(),
            "bust_plinth" => self.bust(),
            "armour_stand" => self.armour(),
            "gallery_bench" => self.gallery_bench(),
            "diorama" => self.diorama(),
            "holo_table" => self.holo(),
            // court and council
            "judge_bench" | "dais" => self.high_bench(item == "judge_bench"),
            "clerk_table" | "counsel_table" => self.counsel(),
            "witness_stand" => self.witness(),
            "dock" => self.dock(),
            "jury_box" => self.jury(),
            "court_rail" => self.rail(),
            "public_bench" => self.public_bench(),
            "council_ring" => self.council(),
            _ => return false,
        }
        true
    }

    // -------------------------------------------------------------- front of house

    /// A counter behind glass, or behind brass bars before the modern era.
    fn glass_counter(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let (old, tickets) = (self.e < 5, item == "ticket_window");
        let (wd, dark) = (self.c.wood, self.c.dark);
        let metal = if old { brass() } else { steel() };
        let base = if old { wd } else { [grey(), plain([0.24, 0.3, 0.38], 0.5), wd][self.r.int(0, 2) as usize] };
        let ch = if tickets { 1.05 } else { h.min(1.1) };
        let top = ch + 1.1;
        self.k.bx([-w, 0.0, -d * 0.4], [w, ch - 0.04, d - 0.1], &base);
        self.k.bx([-w, 0.0, d - 0.1], [w, 0.1, d - 0.07], &dark);
        self.k.soft([-w - 0.02, ch - 0.04, -d], [w + 0.02, ch, d], 0.01, &if old { dark } else { dressed_stone([0.7, 0.7, 0.68]) });
        let frame = if old { wd } else { metal };
        let n = self.w.round().max(1.0) as usize;
        for i in 0..=n {
            let x = -w + self.w * i as f32 / n as f32;
            self.k.bx([x - 0.02, ch, -0.02], [x + 0.02, top, 0.03], &frame);
        }
        self.k.bx([-w, top - 0.04, -0.03], [w, top + if tickets { 0.3 } else { 0.02 }, 0.04], &if old { wd } else { base });
        for i in 0..n {
            let (a, b) = (-w + self.w * i as f32 / n as f32 + 0.02, -w + self.w * (i + 1) as f32 / n as f32 - 0.02);
            let c = (a + b) * 0.5;
            if old {
                for j in 0..=((b - a) / 0.09) as usize {
                    let x = a + 0.09 * j as f32;
                    self.rod(v3(x, ch + 0.28, 0.0), v3(x, top, 0.0), 0.006, &metal);
                }
                self.rod(v3(a, ch + 0.28, 0.0), v3(b, ch + 0.28, 0.0), 0.01, &metal);
            } else {
                self.k.bx([a, ch + 0.14, 0.0], [b, top - 0.04, 0.008], &clear_glass());
            }
            self.k.bx([c - 0.14, ch, -0.1], [c + 0.14, ch + 0.012, 0.16], &metal);
            self.desk_top(v3(c + 0.05, ch, -d + 0.22), true);
            self.seat(v3(c, 0.0, -d - 0.3), 0.0);
            // the number over the window
            let y = if tickets { top + 0.05 } else { top - 0.26 };
            self.k.bx([c - 0.1, y, 0.02], [c + 0.1, y + 0.18, 0.05], &paint(BLUE));
            self.k.bx([c - 0.012, y + 0.04, 0.05], [c + 0.012, y + 0.14, 0.053], &white());
        }
    }

    /// A manned desk with its high front to the visitors and work places inside.
    fn island_desk(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let (old, wd, dark, pale) = (self.e < 5, self.c.wood, self.c.dark, self.c.pale);
        let body = if item == "nurse_station" && !old { white() } else { wd };
        let top = if old { dark } else { dressed_stone([0.74, 0.73, 0.7]) };
        let t = 0.42;
        self.k.bx([-w, 0.0, d - 0.12], [w, h - 0.03, d - 0.06], &body);
        self.k.soft([-w - 0.02, h - 0.04, d - t], [w + 0.02, h, d + 0.02], 0.012, &top);
        self.k.bx([-w + 0.02, 0.0, d - 0.06], [w - 0.02, 0.1, d - 0.03], &dark);
        for s in SIDES {
            let (a, b) = (s * w, s * (w - 0.06));
            self.k.bx([a.min(b), 0.0, -d], [a.max(b), h - 0.03, d - 0.06], &body);
        }
        self.k.soft([-w + 0.06, 0.72, d - t - 0.42], [w - 0.06, 0.76, d - 0.12], 0.008, &pale);
        let n = (self.w / 0.5).round() as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            if old {
                self.k.bx([x - 0.19, 0.18, d - 0.06], [x + 0.19, h - 0.14, d - 0.045], &dark);
                self.k.bx([x - 0.15, 0.22, d - 0.045], [x + 0.15, h - 0.18, d - 0.035], &wd);
            } else {
                self.k.bx([x - 0.235, 0.12, d - 0.06], [x + 0.235, h - 0.06, d - 0.045], &if i % 2 == 0 { pale } else { body });
            }
        }
        for x in if self.w > 3.0 { vec![-w * 0.5, w * 0.5] } else { vec![0.0] } {
            self.desk_top(v3(x, 0.76, d - t - 0.1), true);
            self.seat(v3(x + 0.05, 0.0, (d - t - 0.75).max(-d - 0.25)), 0.1);
        }
        match item {
            "booking_desk" => {
                let linen = self.c.linen;
                self.k.bx([w * 0.1, h, d - 0.3], [w * 0.1 + 0.32, h + 0.03, d - 0.06], &linen);
                self.k.bx([-w * 0.7, h, d - 0.32], [-w * 0.7 + 0.35, h + 0.1, d - 0.08], &grey());
            }
            "issue_desk" => {
                for (i, c) in [RED, BLUE, GREEN, YELLOW].into_iter().enumerate() {
                    let y = h + 0.035 * i as f32;
                    self.k.bx([w * 0.55 + 0.01 * i as f32, y, d - 0.32], [w * 0.55 + 0.2, y + 0.033, d - 0.06], &plain(shade(c, 0.8), 0.7));
                }
                self.k.bx([-0.1, h, d - 0.15], [0.1, h + 0.14, d - 0.13], &clear_glass());
            }
            _ => {
                self.k.bx([w * 0.3, h, d - 0.35], [w * 0.3 + 0.3, h + 0.24, d - 0.1], &grey());
                self.k.turned(v3(-w * 0.3, h, d - 0.2), &[(0.03, 0.0), (0.04, 0.12), (0.03, 0.14), (0.01, 0.17)], 10, [1.0; 2], &plain([0.6, 0.8, 0.9], 0.3));
            }
        }
    }

    /// Ribbed matting in a metal frame, let into the floor inside a street door.
    fn entry_mat(&mut self) {
        let (w, d, h) = self.half();
        let (rib, bar) = (carpet([0.12, 0.12, 0.13]), steel());
        self.k.bx([-w, 0.0, -d], [w, h * 0.35, d], &plain([0.05, 0.05, 0.055], 0.9));
        let n = (self.d / 0.045) as usize;
        for i in 0..n {
            let z = -d + 0.02 + (self.d - 0.04) * (i as f32 + 0.5) / n as f32;
            self.k.bx([-w + 0.015, 0.0, z - 0.017], [w - 0.015, h * 0.8, z + 0.017], &rib);
        }
        for s in SIDES {
            self.k.bx([(s * w).min(s * (w - 0.012)), 0.0, -d], [(s * w).max(s * (w - 0.012)), h, d], &bar);
            self.k.bx([-w, 0.0, (s * d).min(s * (d - 0.012))], [w, h, (s * d).max(s * (d - 0.012))], &bar);
        }
    }

    /// A soap or hand gel dispenser on the wall, its drip tray under it.
    fn hand_gel(&mut self) {
        let (w, d, h) = self.half();
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.006], &plain([0.2, 0.42, 0.62], 0.5));
        self.k.pad([-w * 0.8, h * 0.3, -d], [w * 0.8, h * 0.94, d * 0.8], 0.018, 0.0, 63, &white());
        self.k.bx([-w * 0.35, h * 0.42, d * 0.8], [w * 0.35, h * 0.72, d * 0.8 + 0.002], &plain([0.45, 0.62, 0.72], 0.25));
        self.k.pad([-w * 0.45, h * 0.23, 0.0], [w * 0.45, h * 0.32, d], 0.008, 0.0, 63, &grey());
        self.k.pad([-w * 0.7, 0.0, -d], [w * 0.7, 0.012, d], 0.005, 0.0, 63, &grey());
    }

    fn beam_seats(&mut self) {
        let (w, d, _) = self.half();
        if self.e < 5 {
            return self.public_bench();
        }
        let m = steel();
        box_shade(&mut self.k, Vec3::ZERO, w - 0.08, 0.16, 0.5);
        self.k.bx([-w, 0.34, -0.04], [w, 0.4, 0.04], &m);
        for x in [-w * 0.7, w * 0.7] {
            floor_shade(&mut self.k, v3(x, 0.0, 0.0), 0.13, d + 0.05, 0.9);
            self.k.bx([x - 0.03, 0.02, -0.03], [x + 0.03, 0.36, 0.03], &m);
            self.k.bx([x - 0.03, 0.0, -d + 0.08], [x + 0.03, 0.03, d - 0.08], &m);
        }
        let n = (self.w / 0.56).floor() as usize;
        let c = if self.r.chance(0.4) { m } else { self.c.cloth };
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.soft([x - 0.24, 0.42, -0.2], [x + 0.24, 0.46, 0.25], 0.018, &c);
            self.k.lath(v3(x - 0.24, 0.64, -0.26), v3(x + 0.24, 0.64, -0.26), v3(0.0, 0.18, 1.0), 0.38, 0.03, &c);
            if i > 0 {
                let a = x - self.w / n as f32 * 0.5;
                self.k.tube(&[v3(a, 0.4, -0.1), v3(a, 0.64, -0.12), v3(a, 0.64, 0.18)], 0.014, 6, &m);
            }
        }
    }

    fn public_bench(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        let h = h.max(0.85);
        box_shade(&mut self.k, v3(0.0, 0.0, 0.12), w - 0.08, 0.14, 0.5);
        for i in 0..4 {
            let z = -0.02 + 0.11 * i as f32;
            self.k.soft([-w, 0.42, z - 0.05], [w, 0.455, z + 0.05], 0.01, &wd);
            let (y, b) = (0.55 + (h - 0.6) * i as f32 / 3.0, -0.12 - 0.03 * i as f32);
            self.k.lath(v3(-w, y, b), v3(w, y, b), v3(0.0, 0.2, 1.0), 0.085, 0.025, &wd);
        }
        let n = (self.w / 1.4).ceil() as usize + 1;
        for i in 0..n {
            let x = -w + 0.05 + (self.w - 0.1) * i as f32 / (n - 1) as f32;
            self.k.bx([x - 0.03, 0.0, -0.13], [x + 0.03, 0.42, -0.06], &dark);
            self.k.bx([x - 0.03, 0.0, d - 0.12], [x + 0.03, 0.42, d - 0.05], &dark);
            self.k.lath(v3(x, 0.38, -0.1), v3(x, h, -0.25), Vec3::X, 0.05, 0.05, &dark);
            if i == 0 || i == n - 1 {
                self.k.bx([x - 0.03, 0.62, -0.14], [x + 0.03, 0.66, d - 0.05], &dark);
                self.k.bx([x - 0.025, 0.42, d - 0.12], [x + 0.025, 0.62, d - 0.07], &dark);
            }
        }
    }

    fn leaflets(&mut self) {
        let (w, d, h) = self.half();
        let old = self.e < 5;
        let m = if old { self.c.wood } else { steel() };
        for s in SIDES {
            let (a, b) = (s * w, s * (w - 0.025));
            self.k.bx([a.min(b), 0.0, -d], [a.max(b), h, d * 0.3], &m);
        }
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.015], &m);
        let rows = (h / 0.32) as usize;
        for j in 0..rows {
            let t = j as f32 / rows as f32;
            let (y, z) = (0.12 + (h - 0.15) * t, d * 0.6 - self.d * 0.55 * t);
            self.k.bx([-w + 0.025, y, z - 0.12], [w - 0.025, y + 0.015, z + 0.02], &m);
            self.k.bx([-w + 0.025, y, z + 0.01], [w - 0.025, y + 0.06, z + 0.02], &m);
            let n = (self.w / 0.13) as usize;
            for i in 0..n {
                if self.r.chance(0.9) {
                    let x = -w + 0.035 + (self.w - 0.07) * i as f32 / n as f32;
                    let c = if old { [0.85, 0.82, 0.74] } else { [[0.2, 0.45, 0.65], [0.85, 0.3, 0.25], [0.95, 0.9, 0.8], [0.3, 0.6, 0.4], [0.9, 0.7, 0.2]][self.r.int(0, 4) as usize] };
                    // each leans back in its pocket
                    let mid = y + 0.13;
                    self.k.lath(v3(x, mid, z - 0.04), v3(x + 0.1, mid, z - 0.04), v3(0.0, 0.25, 1.0), 0.21, 0.01, &plain(c, 0.6));
                    self.k.lath(v3(x + 0.012, mid + 0.06, z - 0.05), v3(x + 0.088, mid + 0.06, z - 0.05), v3(0.0, 0.25, 1.0), 0.03, 0.012, &white());
                }
            }
        }
    }

    fn info_kiosk(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let scales = item == "scales";
        if self.e < 5 {
            let (wd, dark, iron) = (self.c.wood, self.c.dark, self.c.iron);
            if scales {
                self.k.soft([-w, 0.0, -d], [w, 0.12, d], 0.02, &iron);
                self.k.bx([-0.03, 0.1, -d + 0.02], [0.03, h - 0.15, -d + 0.08], &iron);
                self.k.bx([-w, h - 0.16, -d + 0.03], [w, h - 0.12, -d + 0.06], &brass());
                self.k.bx([w * 0.2, h - 0.2, -d + 0.02], [w * 0.2 + 0.05, h - 0.09, -d + 0.09], &iron);
                return;
            }
            // a clerk's stand: ink pad, cards and a lamp
            self.legs(self.w, self.d, 0.95, 0.05, &dark);
            self.k.soft([-w, 0.95, -d], [w, 1.0, d], 0.01, &wd);
            self.desk_top(v3(0.0, 1.0, 0.0), false);
            return;
        }
        if scales {
            self.k.soft([-w, 0.0, -d], [w, 0.08, d], 0.02, &black());
            self.rod(v3(0.0, 0.05, -d + 0.05), v3(0.0, h - 0.1, -d + 0.05), 0.02, &steel());
            self.screen(-0.1, h - 0.15, 0.1, h, -d + 0.1);
            return;
        }
        let c = [white(), paint([0.15, 0.3, 0.5]), grey()][self.r.int(0, 2) as usize];
        self.k.soft([-w, 0.0, -d], [w, 0.9, d * 0.6], 0.02, &c);
        self.k.soft([-w * 0.9, 0.85, -d], [w * 0.9, h, -d * 0.2], 0.02, &c);
        let k = self.apart(|f| f.screen(-w * 0.75, 0.0, w * 0.75, 0.36, 0.0));
        self.k.place_q(&k, v3(0.0, h - 0.42, -d * 0.2 + 0.1), Quat::from_rotation_x(-0.22));
        self.k.bx([-w * 0.8, 0.9, -d * 0.1], [w * 0.8, 0.93, d * 0.6], &black());
        if item == "fingerprint_station" {
            self.k.bx([-0.12, 0.93, d * 0.05], [0.12, 0.99, d * 0.5], &grey());
            self.k.bx([-0.09, 0.99, d * 0.1], [0.09, 0.995, d * 0.45], &plain([0.2, 0.8, 0.45], 0.25));
        } else {
            self.k.bx([-0.05, 0.6, d * 0.6], [0.05, 0.62, d * 0.6 + 0.03], &black());
            self.k.bx([-0.04, 0.54, d * 0.6], [0.04, 0.61, d * 0.6 + 0.02], &white());
        }
    }

    fn detector(&mut self) {
        let (w, d, h) = self.half();
        for s in SIDES {
            let (a, b) = (s * w, s * (w - 0.09));
            self.k.soft([a.min(b), 0.0, -d + 0.02], [a.max(b), h, d - 0.02], 0.02, &grey());
            for i in 0..6 {
                let (x, y) = (s * (w - 0.045), 0.3 + 0.28 * i as f32);
                self.k.bx([x - 0.015, y, d - 0.02], [x + 0.015, y + 0.1, d - 0.012], &plain(if i == 3 { [0.9, 0.2, 0.1] } else { [0.2, 0.7, 0.3] }, 0.3));
            }
        }
        self.k.soft([-w, h - 0.2, -d + 0.05], [w, h, d - 0.05], 0.02, &grey());
        self.k.bx([-0.15, h - 0.15, d - 0.05], [0.15, h - 0.05, d - 0.04], &black());
        self.k.bx([-w, 0.0, -d], [w, 0.012, d], &black());
    }

    fn bag_scanner(&mut self) {
        let (w, d, h) = self.half();
        self.k.bx([-w, 0.1, -d + 0.12], [w, 0.55, d - 0.12], &grey());
        self.k.bx([-w, 0.55, -d + 0.15], [w, 0.6, d - 0.15], &black());
        self.k.soft([-w * 0.42, 0.45, -d], [w * 0.42, h, d], 0.03, &plain([0.82, 0.83, 0.82], 0.4));
        for s in SIDES {
            // the tunnel mouth with its lead curtain
            let o = |a: f32, b: f32| ((s * a).min(s * b), (s * a).max(s * b));
            let (a, b) = o(w * 0.42, w * 0.42 + 0.006);
            self.k.bx([a, 0.6, -d + 0.2], [b, h - 0.2, d - 0.2], &black());
            let (a, b) = o(w * 0.42 + 0.006, w * 0.42 + 0.014);
            for i in 0..5 {
                let z = -d + 0.25 + (self.d - 0.5) * i as f32 / 4.0;
                self.k.bx([a, 0.62, z - 0.05], [b, h - 0.22, z + 0.05], &plain([0.16, 0.16, 0.17], 0.8));
            }
            let (a, b) = o(w * 0.9, w * 0.9 - 0.08);
            self.k.bx([a, 0.0, -d + 0.15], [b, 0.1, d - 0.15], &black());
        }
        self.k.soft([w * 0.55, 0.6, -0.18], [w * 0.55 + 0.42, 0.88, 0.18], 0.05, &plain([0.2, 0.24, 0.34], 0.9));
        self.k.soft([-w * 0.95, 0.6, -0.2], [-w * 0.95 + 0.45, 0.68, 0.2], 0.02, &grey());
        self.screen_on(v3(0.0, h, -0.1), 0.5);
        self.k.bx([-0.3, h - 0.45, d], [0.3, h - 0.25, d + 0.004], &paint(BLUE));
    }

    fn turnstiles(&mut self) {
        let (w, d, h) = self.half();
        let old = self.e < 5;
        let n = 3;
        for i in 0..=n {
            let x = -w + 0.12 + (self.w - 0.24) * i as f32 / n as f32;
            self.k.soft([x - 0.11, 0.0, -d], [x + 0.11, h - 0.1, d], 0.03, &if old { paint([0.14, 0.24, 0.19]) } else { steel() });
            self.k.soft([x - 0.12, h - 0.1, -d], [x + 0.12, h - 0.05, d], 0.02, &black());
            if i == n {
                break;
            }
            let c = v3(x + 0.13, h - 0.25, 0.0);
            for a in 0..3 {
                let (s, co) = (a as f32 / 3.0 * TAU).sin_cos();
                self.rod(c, c + v3(0.36, 0.2 * s - 0.05, 0.36 * co), 0.018, &steel());
            }
            if !old {
                self.k.bx([x - 0.06, h - 0.05, d - 0.3], [x + 0.06, h - 0.035, d - 0.15], &plain([0.2, 0.75, 0.35], 0.3));
            }
        }
    }

    fn ropes(&mut self) {
        let (w, _, h) = self.half();
        let m = if self.e < 5 { brass() } else { steel() };
        for x in [-w + 0.17, 0.0, w - 0.17] {
            self.k.turned(v3(x, 0.0, 0.0), &[(0.0, 0.0), (0.16, 0.0), (0.15, 0.03), (0.025, 0.05), (0.022, h - 0.05), (0.035, h - 0.03), (0.0, h)], 14, [1.0; 2], &m);
        }
        for s in SIDES {
            let b = s * (w - 0.17);
            let sag = |t: f32| v3(b * t, h - 0.08 - 0.2 * (1.0 - (2.0 * t - 1.0).powi(2)), 0.0);
            let p: Vec<Vec3> = (0..=8).map(|i| sag(i as f32 / 8.0)).collect();
            self.k.tube(&p, 0.02, 6, &plain([0.5, 0.06, 0.08], 0.9));
        }
    }

    fn food_kiosk(&mut self) {
        let (w, d, h) = self.half();
        let c = [RED, GREEN, BLUE, YELLOW][self.r.int(0, 3) as usize];
        self.k.bx([-w, 0.0, d - 0.65], [w, 1.02, d - 0.12], &paint(shade(c, 0.9)));
        self.k.soft([-w, 1.02, d - 0.72], [w, 1.06, d], 0.01, &steel());
        self.k.bx([-w, 0.0, -d], [w, h, -d + 0.05], &white());
        for x in [-w, w - 0.08] {
            self.k.bx([x, 0.0, -d], [x + 0.08, h, d - 0.1], &white());
        }
        self.k.bx([-w, h - 0.5, d - 0.35], [w, h, d - 0.2], &paint(c));
        self.k.bx([-w * 0.6, h - 0.36, d - 0.2], [w * 0.6, h - 0.16, d - 0.185], &white());
        // the menu, fryers, a warm cabinet, tills
        for i in 0..3 {
            let q = (self.w - 0.4) / 3.0;
            let x = -w + 0.2 + i as f32 * q;
            if self.e >= 5 {
                self.screen(x + 0.05, h - 0.95, x + q - 0.05, h - 0.55, -d + 0.09);
            } else {
                self.k.bx([x + 0.05, h - 0.95, -d + 0.05], [x + q - 0.05, h - 0.55, -d + 0.07], &black());
                for j in 0..4 {
                    self.k.bx([x + 0.1, h - 0.65 - 0.08 * j as f32, -d + 0.07], [x + q * 0.7, h - 0.63 - 0.08 * j as f32, -d + 0.072], &white());
                }
            }
        }
        self.k.bx([-w + 0.1, 0.0, -d + 0.05], [w - 0.1, 0.92, -d + 0.65], &steel());
        for i in 0..3 {
            let x = -w * 0.7 + i as f32 * 0.42;
            self.k.bx([x, 0.92, -d + 0.15], [x + 0.3, 0.94, -d + 0.55], &black());
            self.rod(v3(x + 0.15, 0.98, -d + 0.3), v3(x + 0.15, 1.06, -d + 0.75), 0.01, &black());
        }
        self.k.bx([w * 0.1, 1.06, d - 0.6], [w * 0.1 + 0.7, 1.5, d - 0.25], &clear_glass());
        for i in 0..6 {
            let x = w * 0.1 + 0.05 + 0.1 * i as f32;
            self.k.soft([x, 1.12, d - 0.5], [x + 0.08, 1.18, d - 0.32], 0.025, &plain([0.78, 0.52, 0.26], 0.8));
        }
        for x in [-w * 0.6, w * 0.75] {
            self.k.bx([x - 0.15, 1.06, d - 0.5], [x + 0.15, 1.1, d - 0.25], &black());
            self.k.lath(v3(x - 0.15, 1.24, d - 0.38), v3(x + 0.15, 1.24, d - 0.38), v3(0.0, -0.3, -1.0), 0.22, 0.02, &black());
        }
    }

    // -------------------------------------------------------------- staff rooms

    fn vendor(&mut self) {
        let (w, d, h) = self.half();
        self.feet(0.1);
        if self.e < 5 {
            let k = self.part("break_counter", self.w, 1.6, self.d);
            return self.k.place(&k, Vec3::ZERO, 0.0);
        }
        let c = [[0.55, 0.06, 0.07], [0.08, 0.2, 0.45], [0.12, 0.13, 0.15]][self.r.int(0, 2) as usize];
        self.k.soft([-w, 0.03, -d], [w, h, d - 0.16], 0.015, &paint(c));
        // the frame round the window
        for (a, b, y0, y1) in [(-w, -w + 0.06, 0.03, h), (w * 0.45, w, 0.03, h), (-w + 0.06, w * 0.45, 0.03, 0.45), (-w + 0.06, w * 0.45, h - 0.12, h)] {
            self.k.bx([a, y0, d - 0.17], [b, y1, d - 0.03], &paint(c));
        }
        self.k.bx([-w + 0.06, 0.45, d - 0.16], [w * 0.45, h - 0.12, d - 0.155], &plain([0.93, 0.95, 0.96], 0.5));
        for j in 0..5 {
            let y = 0.5 + 0.235 * j as f32;
            self.k.bx([-w + 0.07, y - 0.02, d - 0.15], [w * 0.44, y, d - 0.05], &steel());
            for i in 0..6 {
                let x = -w + 0.12 + 0.095 * i as f32;
                let c = [[0.8, 0.1, 0.1], [0.1, 0.5, 0.25], [0.95, 0.7, 0.1], [0.15, 0.3, 0.7], [0.9, 0.45, 0.1]][self.r.int(0, 4) as usize];
                if j > 2 {
                    self.k.soft([x - 0.035, y, d - 0.1], [x + 0.035, y + 0.15, d - 0.06], 0.012, &plain(c, 0.4));
                } else {
                    self.k.turned(v3(x, y, d - 0.085), &[(0.0, 0.0), (0.03, 0.0), (0.032, 0.11), (0.012, 0.15), (0.012, 0.18), (0.0, 0.18)], 8, [1.0; 2], &plain(c, 0.3));
                }
            }
        }
        self.k.bx([-w + 0.05, 0.44, d - 0.045], [w * 0.46, h - 0.11, d - 0.04], &clear_glass());
        self.k.bx([w * 0.55, 1.0, d - 0.03], [w * 0.92, 1.5, d - 0.02], &black());
        self.screen(w * 0.58, 1.3, w * 0.89, 1.47, d - 0.01);
        for i in 0..9 {
            let (x, y) = (w * (0.62 + 0.1 * (i % 3) as f32), 1.08 + 0.05 * (i / 3) as f32);
            self.k.bx([x, y, d - 0.02], [x + 0.03, y + 0.03, d - 0.012], &grey());
        }
        self.k.bx([-w + 0.08, 0.14, d - 0.03], [w * 0.42, 0.36, d - 0.02], &black());
    }

    fn cooler(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (w, 0.0), (w * 0.9, 0.7), (w, 0.72), (w * 0.95, h - 0.1), (0.06, h - 0.04), (0.0, h)], 14, [1.0; 2], &plain([0.62, 0.52, 0.4], 0.3));
            self.rod(v3(0.0, 0.8, w * 0.9), v3(0.0, 0.8, w * 0.9 + 0.08), 0.012, &brass());
            return;
        }
        self.k.soft([-w, 0.0, -d], [w, h * 0.72, d], 0.02, &white());
        self.k.bx([-w + 0.04, h * 0.45, d - 0.03], [w - 0.04, h * 0.62, d + 0.002], &grey());
        for (s, c) in [(-0.06, BLUE), (0.06, RED)] {
            self.k.bx([s - 0.02, h * 0.58, d], [s + 0.02, h * 0.63, d + 0.05], &paint(c));
        }
        self.k.turned(v3(0.0, h * 0.72, 0.0), &[(0.05, 0.0), (0.05, 0.03), (0.13, 0.08), (0.135, 0.18), (0.128, 0.2), (0.135, 0.22), (0.13, 0.33), (0.0, 0.34)], 14, [1.0; 2], &plain([0.62, 0.8, 0.92], 0.21));
    }

    fn copier(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            // a letter press on a stand
            let (wd, dark, iron) = (self.c.wood, self.c.dark, self.c.iron);
            self.legs(self.w, self.d, 0.82, 0.06, &dark);
            self.k.soft([-w, 0.82, -d], [w, 0.86, d], 0.01, &wd);
            self.k.soft([-0.2, 0.86, -0.16], [0.2, 0.92, 0.16], 0.01, &iron);
            self.k.tube(&[v3(-0.18, 0.9, 0.0), v3(-0.14, 1.15, 0.0), v3(0.14, 1.15, 0.0), v3(0.18, 0.9, 0.0)], 0.02, 6, &iron);
            self.rod(v3(0.0, 0.95, 0.0), v3(0.0, 1.25, 0.0), 0.016, &steel());
            self.rod(v3(-0.18, 1.25, 0.0), v3(0.18, 1.25, 0.0), 0.012, &iron);
            return;
        }
        self.feet(0.06);
        let c = plain([0.84, 0.84, 0.82], 0.45);
        self.k.soft([-w * 0.62, 0.05, -d], [w * 0.62, h - 0.16, d - 0.03], 0.02, &c);
        for i in 0..3 {
            let y = 0.1 + 0.2 * i as f32;
            self.k.bx([-w * 0.58, y, d - 0.03], [w * 0.58, y + 0.18, d - 0.01], &plain([0.76, 0.77, 0.77], 0.5));
            self.k.bx([-0.1, y + 0.13, d - 0.01], [0.1, y + 0.15, d - 0.004], &black());
        }
        self.k.bx([-w * 0.6, h - 0.32, -d + 0.05], [w * 0.6, h - 0.2, d - 0.028], &black());
        self.k.soft([-w * 0.62, h - 0.14, -d], [w * 0.62, h, d - 0.1], 0.02, &c);
        self.screen(w * 0.2, h - 0.16, w * 0.55, h - 0.02, d - 0.04);
        self.k.lath(v3(w * 0.8, 0.62, -d * 0.6), v3(w * 0.8, 0.62, d * 0.4), v3(-0.3, 1.0, 0.0), 0.32, 0.02, &c);
    }

    fn server(&mut self) {
        let (w, d, h) = self.half();
        if self.e < 5 {
            // card cabinets did the job
            let k = self.part("card_catalogue", self.w, 1.5, 0.5);
            return self.k.place(&k, v3(0.0, 0.0, -d + 0.25), 0.0);
        }
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.05], &black());
        for x in [-w, w - 0.05] {
            self.k.bx([x, 0.0, d - 0.05], [x + 0.05, h, d], &black());
        }
        let mut y = 0.08;
        while y < h - 0.14 {
            let u = [0.044, 0.088, 0.133][self.r.int(0, 2) as usize];
            let m = plain(shade([0.24, 0.25, 0.27], self.r.range([0.6, 1.3])), 0.4);
            self.k.bx([-w + 0.05, y, d - 0.05], [w - 0.05, y + u - 0.004, d - 0.02], &m);
            for i in 0..4 {
                if self.r.chance(0.7) {
                    let x = w - 0.1 - 0.03 * i as f32;
                    self.k.bx([x, y + 0.012, d - 0.02], [x + 0.015, y + 0.022, d - 0.017], &plain([[0.2, 0.9, 0.4], [0.3, 0.6, 1.0], [1.0, 0.7, 0.2]][i % 3], 0.3));
                }
            }
            y += u;
        }
        self.k.tube(&[v3(-w + 0.07, h * 0.8, d - 0.01), v3(-w + 0.1, h * 0.6, d + 0.01), v3(-w + 0.06, h * 0.35, d - 0.01)], 0.006, 4, &paint(BLUE));
    }

    fn lockers(&mut self) {
        let (w, d, h) = self.half();
        let c = if self.e < 5 { self.c.wood } else { paint([[0.32, 0.42, 0.5], [0.55, 0.57, 0.58], [0.6, 0.22, 0.16], [0.2, 0.38, 0.34], [0.75, 0.6, 0.25]][self.r.int(0, 4) as usize]) };
        self.k.bx([-w, 0.08, -d], [w, h, d - 0.022], &c);
        self.k.bx([-w + 0.02, 0.0, -d], [w - 0.02, 0.08, d - 0.06], &black());
        let n = (self.w / 0.36).round().max(1.0) as usize;
        let rows = if self.r.chance(0.5) { 2 } else { 1 };
        for q in 0..n * rows {
            let (i, j) = (q % n, q / n);
            let (x0, x1) = (-w + self.w * i as f32 / n as f32 + 0.005, -w + self.w * (i + 1) as f32 / n as f32 - 0.005);
            let (y0, y1) = (0.085 + (h - 0.09) * j as f32 / rows as f32, 0.076 + (h - 0.09) * (j + 1) as f32 / rows as f32);
            self.k.bx([x0, y0, d - 0.022], [x1, y1, d - 0.004], &c);
            if self.e >= 4 {
                for s in 0..4 {
                    let y = y1 - 0.12 - 0.03 * s as f32;
                    self.k.bx([x0 + 0.08, y, d - 0.004], [x1 - 0.08, y + 0.012, d - 0.001], &black());
                }
            }
            self.k.bx([x0 + 0.1, y1 - 0.075, d - 0.004], [x0 + 0.16, y1 - 0.045, d], &white());
            let m = (y0 + y1) * 0.5;
            self.k.bx([x1 - 0.05, m - 0.05, d - 0.004], [x1 - 0.03, m + 0.05, d + 0.012], &steel());
        }
    }

    fn changing_bench(&mut self) {
        let (w, d, h) = self.half();
        let (wd, cloth, m) = (self.c.pale, self.c.cloth, if self.e < 5 { self.c.dark } else { steel() });
        for i in 0..3 {
            let z = -d + 0.07 + (self.d - 0.14) * i as f32 / 2.0;
            self.k.soft([-w, h - 0.03, z - 0.055], [w, h, z + 0.055], 0.008, &wd);
        }
        for x in [-w + 0.15, w - 0.15] {
            self.k.tube(&[v3(x, 0.0, -d + 0.05), v3(x, h - 0.03, -d + 0.05), v3(x, h - 0.03, d - 0.05), v3(x, 0.0, d - 0.05)], 0.018, 6, &m);
        }
        if self.r.chance(0.6) {
            // a kit bag
            let x = self.r.range([-w + 0.3, w - 0.6]);
            self.k.soft([x, h, -0.14], [x + 0.42, h + 0.24, 0.14], 0.08, &cloth);
            self.k.tube(&[v3(x + 0.12, h + 0.22, 0.0), v3(x + 0.16, h + 0.32, 0.0), v3(x + 0.26, h + 0.32, 0.0), v3(x + 0.3, h + 0.22, 0.0)], 0.01, 5, &black());
        }
    }

    fn steel_shelves(&mut self) {
        let (w, d, h) = self.half();
        let m = if self.e < 5 { self.c.wood } else { grey() };
        for x in [-w, w - 0.04] {
            for z in [-d, d - 0.04] {
                self.k.bx([x, 0.0, z], [x + 0.04, h, z + 0.04], &m);
            }
        }
        let n = 5;
        let what = self.r.int(0, 3);
        let gap = (h - 0.12) / (n - 1) as f32;
        for j in 0..n {
            let y = 0.08 + gap * j as f32;
            self.k.bx([-w, y, -d], [w, y + 0.03, d], &m);
            if j == n - 1 {
                break;
            }
            let mut x = -w + 0.06;
            while x < w - 0.2 {
                let bw = self.r.range([0.2, 0.42]).min(w - 0.05 - x);
                if self.r.chance(0.85) {
                    let bh = (gap - 0.06) * self.r.range([0.55, 0.95]);
                    if what == 0 || self.e < 5 && what == 1 {
                        self.books(x, x + bw, y + 0.03, -d + 0.08, d - 0.08, (gap - 0.06) * 0.9);
                    } else if what == 3 {
                        let c = [[0.3, 0.45, 0.6], [0.75, 0.3, 0.2], [0.4, 0.42, 0.42]][self.r.int(0, 2) as usize];
                        self.k.soft([x, y + 0.03, -d + 0.05], [x + bw - 0.03, y + 0.03 + bh, d - 0.05], 0.015, &plain(c, 0.6));
                        self.k.bx([x + bw * 0.25, y + 0.03 + bh * 0.4, d - 0.05], [x + bw * 0.6, y + 0.03 + bh * 0.7, d - 0.047], &white());
                    } else {
                        self.parcel([x, y + 0.03, -d + 0.05], [x + bw - 0.03, y + 0.03 + bh, d - 0.05]);
                    }
                }
                x += bw;
            }
        }
    }

    fn po_boxes(&mut self) {
        let (w, d, h) = self.half();
        let m = if self.e < 5 { self.c.wood } else { grey() };
        let face = if self.e < 5 { brass() } else { steel() };
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.03], &m);
        let (nx, ny) = ((self.w / 0.17) as usize, 9);
        let (cw, ch) = ((self.w - 0.08) / nx as f32, (h - 0.4) / ny as f32);
        for q in 0..nx * ny {
            let (x, y) = (-w + 0.04 + cw * (q % nx) as f32, 0.35 + ch * (q / nx) as f32);
            self.k.bx([x + 0.004, y + 0.004, d - 0.03], [x + cw - 0.004, y + ch - 0.004, d - 0.015], &face);
            self.k.bx([x + 0.05, y + 0.1, d - 0.015], [x + 0.11, y + 0.125, d - 0.012], &white());
            self.k.bx([x + 0.07, y + 0.05, d - 0.015], [x + 0.085, y + 0.07, d - 0.008], &black());
        }
    }

    /// Pigeonholes over cupboards, or a sorting frame over a bench.
    fn cubbies(&mut self, sort: bool) {
        let (w, d, h) = self.half();
        let m = if self.e < 5 { self.c.wood } else { self.c.pale };
        let y0 = if sort { 0.85 } else { 0.35 };
        if sort {
            self.legs(self.w, self.d, y0 - 0.04, 0.06, &m);
            self.k.soft([-w, y0 - 0.04, -d], [w, y0, d], 0.01, &m);
        } else {
            self.k.bx([-w, 0.0, -d], [w, y0, d - 0.03], &m);
            self.fronts(-w, w, 0.03, y0 - 0.02, d - 0.03, 3, 1, false, &m);
        }
        let front = if sort { -d + 0.36 } else { d };
        self.k.bx([-w, y0, -d], [w, h, -d + 0.015], &m);
        let (nx, ny) = ((self.w / 0.2).round() as usize, ((h - y0) / 0.14).round() as usize);
        for i in 0..=nx {
            let x = -w + (self.w - 0.012) * i as f32 / nx as f32;
            self.k.bx([x, y0, -d], [x + 0.012, h, front], &m);
        }
        for j in 0..=ny {
            let y = y0 + (h - y0 - 0.012) * j as f32 / ny as f32;
            self.k.bx([-w, y, -d], [w, y + 0.012, front], &m);
            for i in 0..if j < ny { nx } else { 0 } {
                if self.r.chance(0.6) {
                    let x = -w + self.w * i as f32 / nx as f32 + 0.02;
                    let (t, z) = (self.r.range([0.01, 0.07]), front - self.r.range([0.01, 0.05]));
                    let c = [[0.93, 0.92, 0.88], [0.8, 0.68, 0.5], [0.85, 0.9, 0.95]][self.r.int(0, 2) as usize];
                    self.k.bx([x, y + 0.012, -d + 0.03], [x + self.w / nx as f32 - 0.03, y + 0.012 + t, z], &plain(c, 0.85));
                }
            }
        }
    }

    fn strong_safe(&mut self) {
        let (w, d, h) = self.half();
        self.feet(0.1);
        let c = plain(if self.e < 5 { [0.1, 0.16, 0.13] } else { [0.3, 0.32, 0.34] }, 0.45);
        let metal = if self.e < 5 { brass() } else { steel() };
        self.k.soft([-w, 0.05, -d], [w, h, d - 0.06], 0.02, &c);
        self.k.soft([-w + 0.06, 0.12, d - 0.07], [w - 0.06, h - 0.07, d - 0.01], 0.012, &c);
        self.k.bx([-w + 0.1, 0.16, d - 0.01], [w - 0.1, h - 0.11, d - 0.007], &plain([0.7, 0.55, 0.25], 0.4));
        self.k.bx([-w + 0.115, 0.175, d - 0.007], [w - 0.115, h - 0.125, d - 0.004], &c);
        let p = v3(0.05, h * 0.55, d - 0.005);
        self.lying(p, p + Vec3::Z, &[(0.05, 0.0), (0.05, 0.03), (0.03, 0.05), (0.0, 0.05)], 12, &metal);
        for i in 0..3 {
            let (s, co) = (i as f32 / 3.0 * TAU + 0.4).sin_cos();
            self.rod(p + Vec3::Z * 0.04, p + v3(co * 0.13, s * 0.13, 0.04), 0.012, &metal);
        }
        self.gauge(v3(-w * 0.45, h * 0.62, d - 0.01), 0.045);
    }

    fn tea_point(&mut self) {
        let (w, d, h) = self.half();
        let (old, wd, china, dark, cloth) = (self.e < 5, self.c.wood, self.c.china, self.c.dark, self.c.cloth2);
        let front = if old { wd } else { [white(), self.c.pale, plain([0.3, 0.4, 0.42], 0.5)][self.r.int(0, 2) as usize] };
        self.k.bx([-w, 0.08, -d], [w, 0.87, d - 0.03], &front);
        self.fronts(-w, w, 0.1, 0.86, d - 0.03, 4, 1, false, &front);
        self.k.soft([-w, 0.87, -d], [w, 0.91, d + 0.01], 0.008, &if old { dark } else { dressed_stone([0.35, 0.35, 0.36]) });
        self.k.bx([-w, 1.4, -d], [w, h, -d + 0.32], &front);
        self.fronts(-w, w, 1.41, h - 0.01, -d + 0.32, 4, 1, false, &front);
        self.k.bx([-w * 0.5, 0.905, -d + 0.12], [-w * 0.08, 0.914, d - 0.1], &steel());
        self.k.tube(&[v3(-w * 0.3, 0.91, -d + 0.1), v3(-w * 0.3, 1.15, -d + 0.1), v3(-w * 0.3, 1.15, -d + 0.26), v3(-w * 0.3, 1.1, -d + 0.27)], 0.011, 6, &steel());
        if old {
            self.k.turned(v3(w * 0.6, 0.91, -0.02), &[(0.1, 0.0), (0.1, 0.02), (0.06, 0.05), (0.14, 0.12), (0.15, 0.38), (0.06, 0.45), (0.0, 0.5)], 14, [1.0; 2], &brass());
        } else {
            self.k.soft([w * 0.45, 0.91, -d + 0.05], [w * 0.95, 1.19, -d + 0.4], 0.015, &black());
            self.k.bx([w * 0.48, 0.95, -d + 0.4], [w * 0.8, 1.16, -d + 0.405], &plain([0.12, 0.13, 0.15], 0.21));
            self.k.soft([0.12, 0.91, -d + 0.08], [0.32, 1.24, -d + 0.36], 0.02, &grey());
        }
        for i in 0..6 {
            let p = v3(-w * 0.92 + 0.09 * i as f32, 0.91, -0.05 + 0.08 * (i % 2) as f32);
            self.k.turned(p, &[(0.025, 0.0), (0.038, 0.03), (0.038, 0.085), (0.032, 0.085), (0.02, 0.01)], 9, [1.0; 2], &if i % 3 == 0 { cloth } else { china });
        }
    }

    /// A steel table and its four stools in one piece, for cells.
    fn fixed_seats(&mut self) {
        let (w, d, h) = self.half();
        let (top, frame) = if self.e < 5 { (self.c.wood, self.c.dark) } else { (steel(), paint([0.25, 0.27, 0.3])) };
        self.k.soft([-0.42, h - 0.03, -0.42], [0.42, h, 0.42], 0.01, &top);
        self.k.bx([-0.06, 0.0, -0.06], [0.06, h - 0.03, 0.06], &frame);
        for i in 0..4 {
            let (s, c) = (i as f32 * FRAC_PI_2).sin_cos();
            let p = v3(c * (w - 0.17), 0.0, s * (d - 0.17));
            self.rod(v3(0.0, 0.2, 0.0), p + Vec3::Y * 0.42, 0.028, &frame);
            self.k.turned(p, &[(0.0, 0.42), (0.17, 0.42), (0.17, 0.45), (0.0, 0.455)], 14, [1.0; 2], &top);
        }
    }

    fn canteen(&mut self) {
        let (w, d, h) = self.half();
        let (cloth, tray, china) = (self.c.cloth, self.c.cloth2, self.c.china);
        let (top, frame) = if self.e < 5 { (self.c.wood, self.c.dark) } else { ([plain([0.8, 0.8, 0.78], 0.4), self.c.pale][self.r.int(0, 1) as usize], paint([0.25, 0.27, 0.3])) };
        self.k.soft([-w, h - 0.03, -0.38], [w, h, 0.38], 0.01, &top);
        let n = (self.w / 0.6).round() as usize;
        let sz = d - 0.17;
        for x in [-w * 0.6, w * 0.6] {
            self.k.bx([x - 0.03, 0.0, -d + 0.1], [x + 0.03, 0.05, d - 0.1], &frame);
            self.k.bx([x - 0.03, 0.05, -0.05], [x + 0.03, h - 0.03, 0.05], &frame);
            for s in SIDES {
                self.k.lath(v3(x, 0.05, s * 0.3), v3(x, 0.4, s * sz), Vec3::X, 0.05, 0.05, &frame);
            }
        }
        for s in SIDES {
            self.k.bx([-w + 0.1, 0.37, s * sz - 0.025], [w - 0.1, 0.41, s * sz + 0.025], &frame);
            for i in 0..n {
                let x = -w + self.w * (i as f32 + 0.5) / n as f32;
                self.k.turned(v3(x, 0.41, s * sz), &[(0.0, 0.0), (0.16, 0.0), (0.17, 0.02), (0.15, 0.035), (0.0, 0.03)], 12, [1.0; 2], &cloth);
                if self.r.chance(0.3) {
                    let z = s * 0.2;
                    self.k.soft([x - 0.2, h, z - 0.14], [x + 0.2, h + 0.02, z + 0.14], 0.008, &tray);
                    self.k.turned(v3(x - 0.05, h + 0.02, z), &[(0.0, 0.0), (0.07, 0.003), (0.1, 0.02), (0.07, 0.01), (0.0, 0.008)], 12, [1.0; 2], &china);
                    self.k.turned(v3(x + 0.13, h + 0.02, s * 0.12), &[(0.025, 0.0), (0.033, 0.1), (0.028, 0.1), (0.02, 0.01)], 8, [1.0; 2], &clear_glass());
                }
            }
        }
    }

    fn serving(&mut self) {
        let (w, d, h) = self.half();
        let (wd, cloth, m) = (self.c.wood, self.c.cloth, steel());
        self.k.bx([-w, 0.0, -d + 0.1], [w, 0.86, d - 0.3], &if self.e < 5 { wd } else { cloth });
        self.k.bx([-w, 0.86, -d], [w, 0.9, d - 0.28], &m);
        for i in 0..3 {
            let z = d - 0.22 + 0.1 * i as f32;
            self.k.tube(&[v3(-w, 0.86, z), v3(w, 0.86, z)], 0.012, 6, &m);
        }
        let n = (self.w / 0.62) as usize;
        let t = (self.w - 0.1) / n as f32 - 0.05;
        for i in 0..n {
            let x = -w + 0.05 + (t + 0.05) * i as f32;
            if i == n - 1 {
                self.k.bx([x, 0.9, -0.1], [x + t, 0.94, 0.15], &black());
                self.k.lath(v3(x, 1.1, 0.0), v3(x + 0.3, 1.1, 0.0), v3(0.0, -0.3, -1.0), 0.22, 0.02, &black());
                continue;
            }
            self.k.bx([x, 0.885, -d + 0.12], [x + t, 0.905, d - 0.36], &black());
            let c = [[0.75, 0.52, 0.2], [0.55, 0.16, 0.08], [0.35, 0.5, 0.15], [0.86, 0.78, 0.5], [0.4, 0.24, 0.12]][self.r.int(0, 4) as usize];
            for q in 0..6 {
                let (a, b) = (x + 0.03 + (t - 0.19) * (q % 3) as f32 / 2.0, -d + 0.16 + 0.2 * (q / 3) as f32);
                self.k.soft([a, 0.9, b], [a + 0.13, 0.94 + 0.015 * (q % 2) as f32, b + 0.18], 0.018, &plain(shade(c, 0.85 + 0.06 * q as f32), 0.7));
            }
        }
        self.k.bx([-w, h - 0.06, -0.2], [w, h, 0.12], &m);
        for x in [-w + 0.03, 0.0, w - 0.03] {
            self.rod(v3(x, 0.9, -0.05), v3(x, h, -0.05), 0.016, &m);
        }
        self.k.lath(v3(-w, 1.2, 0.12), v3(w, 1.2, 0.12), v3(0.0, 0.4, 1.0), 0.3, 0.008, &clear_glass());
    }

    /// A wire cage on wheels with whatever it carries.
    fn cage(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let (linen, cloth, tray) = (self.c.linen, self.c.cloth, self.c.cloth2);
        let m = steel();
        for q in 0..4 {
            let (x, z) = (SIDES[q % 2] * (w - 0.02), SIDES[q / 2] * (d - 0.02));
            self.rod(v3(x, 0.12, z), v3(x, h, z), 0.014, &m);
            self.k.turned(v3(x, 0.0, z), &[(0.0, 0.0), (0.05, 0.02), (0.05, 0.09), (0.0, 0.11)], 8, [0.4, 1.0], &black());
        }
        self.k.bx([-w, 0.12, -d], [w, 0.15, d], &m);
        if item == "tray_rack" {
            for j in 0..9 {
                let y = 0.22 + (h - 0.3) * j as f32 / 9.0;
                self.k.bx([-w + 0.02, y, -d + 0.02], [w - 0.02, y + 0.012, d - 0.02], &m);
                if self.r.chance(0.7) {
                    self.k.soft([-w + 0.05, y + 0.012, -d + 0.05], [w - 0.05, y + 0.035, d - 0.04], 0.01, &tray);
                }
            }
            return;
        }
        let (a, b) = (w - 0.02, d - 0.02);
        for y in [0.4, 0.7, 1.0, h - 0.02] {
            self.k.tube(&[v3(-a, y, b), v3(-a, y, -b), v3(a, y, -b), v3(a, y, b)], 0.008, 4, &m);
        }
        for i in 1..7 {
            let (x, z) = (-w + self.w * i as f32 / 7.0, -d + self.d * i as f32 / 7.0);
            self.rod(v3(x, 0.15, -b), v3(x, h, -b), 0.005, &m);
            for s in SIDES {
                self.rod(v3(s * a, 0.15, z), v3(s * a, h, z), 0.005, &m);
            }
        }
        for i in 0..10 {
            let y = 0.16 + h * 0.62 * (i / 4) as f32 / 3.0;
            let (x, z) = (w * [-0.5, 0.42, -0.4, 0.5][i % 4], d * [-0.4, -0.45, 0.42, 0.4][i % 4]);
            match item {
                "ball_cage" => {
                    let c = [[0.85, 0.4, 0.12], [0.92, 0.92, 0.9], [0.75, 0.15, 0.12], [0.2, 0.35, 0.6]][self.r.int(0, 3) as usize];
                    self.k.turned(v3(x, y, z), &[(0.0, 0.0), (0.075, 0.03), (0.105, 0.07), (0.115, 0.115), (0.105, 0.16), (0.075, 0.2), (0.0, 0.23)], 14, [1.0; 2], &plain(c, 0.6));
                }
                "linen_cage" => self.k.soft([x - w * 0.42, y, z - d * 0.42], [x + w * 0.42, y + h * 0.18, z + d * 0.42], 0.06, &if i % 5 == 0 { cloth } else { linen }),
                _ => {
                    let q = self.r.range([0.6, 0.95]);
                    self.parcel([x - w * 0.4 * q, y, z - d * 0.4 * q], [x + w * 0.4 * q, y + h * 0.19 * q, z + d * 0.4 * q]);
                }
            }
        }
    }

    // -------------------------------------------------------------- library and post

    fn stack(&mut self) {
        let (w, d, h) = self.half();
        let wd = self.c.wood;
        let m = if self.e < 5 { wd } else { [self.c.pale, plain([0.78, 0.78, 0.76], 0.5), self.c.dark][self.r.int(0, 2) as usize] };
        self.k.bx([-w + 0.02, 0.0, -d + 0.03], [w - 0.02, 0.08, d - 0.03], &black());
        self.k.bx([-w, 0.08, -0.012], [w, h, 0.012], &m);
        self.k.bx([-w, h - 0.03, -d], [w, h, d], &m);
        let bays = (self.w / 0.92).round().max(1.0) as usize;
        for i in 0..=bays {
            let x = -w + (self.w - 0.025) * i as f32 / bays as f32;
            self.k.bx([x, 0.0, -d], [x + 0.025, h, d], &if i == 0 || i == bays { wd } else { m });
        }
        // the class sign on the ends
        for (x, q) in [(-w - 0.008, -w - 0.01), (w, w + 0.008)] {
            self.k.bx([x, h - 0.45, -0.13], [x + 0.008, h - 0.2, 0.13], &paint([0.16, 0.3, 0.42]));
            self.k.bx([q, h - 0.34, -0.08], [q + 0.002, h - 0.3, 0.08], &white());
        }
        let rows = ((h - 0.1) / 0.34) as usize;
        let (gap, q) = ((h - 0.12) / rows as f32, self.w / bays as f32);
        for j in 0..rows {
            let y = 0.08 + gap * j as f32;
            self.k.bx([-w, y, -d], [w, y + 0.02, d], &m);
            for i in 0..bays {
                let x = -w + q * i as f32;
                self.books_of(x + 0.035, x + q - 0.01, y + 0.02, 0.04, d - 0.02, gap * 0.92, [0.022, 0.052], 1.4);
                let k = self.apart(|f| f.books_of(-q + 0.045, -0.02, 0.0, 0.04, d - 0.02, gap * 0.92, [0.022, 0.052], 1.4));
                self.k.place(&k, v3(x + 0.02, y + 0.02, 0.0), PI);
            }
        }
    }

    /// A rail of lamps down the middle, chairs both sides, open books.
    fn reading_table(&mut self) {
        let (w, d, h) = self.half();
        let (old, wd, dark) = (self.e < 5, self.c.wood, self.c.dark);
        self.k.eased(v3(0.0, h - 0.02, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], v3(w, 0.02, d), 0.007, &wd);
        self.legs(self.w - 0.08, self.d - 0.08, h - 0.04, 0.07, &dark);
        self.k.bx([-w + 0.1, h, -0.02], [w - 0.1, h + 0.28, 0.02], &wd);
        let n = (self.w / 0.8).round() as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.rod(v3(x, h + 0.28, 0.0), v3(x, h + 0.42, 0.0), 0.012, &brass());
            for s in SIDES {
                self.rod(v3(x, h + 0.42, 0.0), v3(x, h + 0.4, s * 0.16), 0.008, &brass());
                self.k.lath(v3(x - 0.15, h + 0.38, s * 0.17), v3(x + 0.15, h + 0.38, s * 0.17), v3(0.0, 1.0, s * 0.45), 0.14, 0.02, &if old { plain([0.1, 0.38, 0.22], 0.25) } else { black() });
                self.hall_seat(v3(x, 0.0, s * (d + 0.12)), if s > 0.0 { PI } else { 0.0 });
                if self.r.chance(0.5) {
                    let yaw = if s > 0.0 { 0.0 } else { PI } + self.r.range([-0.2, 0.2]);
                    self.open_book(v3(x, h, s * 0.35), yaw);
                } else if self.r.chance(0.5) {
                    self.book_pile(v3(x + 0.12, h, s * 0.33), 2);
                }
            }
        }
    }

    fn many_drawers(&mut self, maps: bool) {
        let (w, d, h) = self.half();
        let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
        let y0 = if maps { 0.1 } else { 0.35 };
        if maps {
            self.k.bx([-w + 0.03, 0.0, -d], [w - 0.03, y0, d - 0.05], &dark);
        } else {
            self.legs(self.w, self.d, y0, 0.05, &dark);
        }
        self.k.bx([-w, y0, -d], [w, h, d - 0.02], &wd);
        self.k.soft([-w - 0.02, h - 0.03, -d], [w + 0.02, h, d + 0.01], 0.008, &wd);
        let (nx, ny) = if maps { (1, 9) } else { ((self.w / 0.17) as usize, ((h - y0) / 0.15) as usize) };
        let (cw, ch) = ((self.w - 0.04) / nx as f32, (h - y0 - 0.06) / ny as f32);
        for q in 0..nx * ny {
            let (x0, a) = (-w + 0.02 + cw * (q % nx) as f32, y0 + 0.02 + ch * (q / nx) as f32);
            self.k.bx([x0 + 0.004, a + 0.003, d - 0.02], [x0 + cw - 0.004, a + ch - 0.003, d - 0.005], &wd);
            let m = a + ch * 0.5;
            for c in if maps { vec![-w * 0.5, w * 0.5] } else { vec![x0 + cw * 0.5] } {
                self.k.bx([c - 0.03, m + 0.005, d - 0.005], [c + 0.03, m + 0.03, d - 0.002], &white());
                self.k.bx([c - 0.015, m - 0.03, d - 0.005], [c + 0.015, m - 0.01, d + 0.015], &brass());
            }
        }
        if maps {
            self.k.bx([-w * 0.7, h, -d * 0.6], [w * 0.5, h + 0.004, d * 0.6], &plain([0.85, 0.8, 0.65], 0.9));
            self.k.tube(&[v3(w * 0.6, h + 0.03, -d * 0.7), v3(w * 0.75, h + 0.03, d * 0.6)], 0.03, 8, &linen);
        }
    }

    fn parcels(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.legs(self.w, self.d, 0.86, 0.06, &dark);
        self.k.soft([-w, 0.86, -d], [w, 0.9, d], 0.01, &wd);
        self.k.bx([-w + 0.05, 0.25, -d + 0.05], [w - 0.05, 0.28, d - 0.05], &wd);
        self.parcel([-w * 0.55 - 0.17, 0.9, -0.14], [-w * 0.55 + 0.17, 1.14, 0.14]);
        self.parcel([-w * 0.5 - 0.12, 1.14, -0.12], [-w * 0.5 + 0.12, 1.3, 0.08]);
        // the scales
        self.k.soft([w * 0.3, 0.9, -0.17], [w * 0.3 + 0.36, 0.97, 0.17], 0.015, &grey());
        self.k.bx([w * 0.3 + 0.02, 0.97, -0.15], [w * 0.3 + 0.34, 0.985, 0.15], &steel());
        if self.e >= 5 {
            self.screen(w * 0.3 + 0.08, h - 0.15, w * 0.3 + 0.28, h, -0.15);
            self.rod(v3(w * 0.3 + 0.18, 0.95, -0.17), v3(w * 0.3 + 0.18, h - 0.1, -0.17), 0.012, &grey());
        } else {
            self.gauge(v3(w * 0.3 + 0.18, h - 0.1, -0.15), 0.12);
            self.k.bx([w * 0.3 + 0.12, 0.95, -0.17], [w * 0.3 + 0.24, h - 0.15, -0.13], &grey());
        }
        self.drum(v3(-0.12, 0.36, 0.0), v3(0.5, 0.36, 0.0), 0.08, 12, &plain([0.72, 0.58, 0.4], 0.9));
    }

    fn sorter(&mut self) {
        let (w, d, h) = self.half();
        let c = plain([0.75, 0.78, 0.8], 0.4);
        self.k.bx([-w, 0.1, -d + 0.2], [w, 0.95, d - 0.45], &c);
        self.k.bx([-w, 0.95, -d + 0.2], [-w + 1.4, h, d - 0.5], &paint([0.15, 0.3, 0.5]));
        self.screen(-w + 0.3, 1.15, -w + 0.9, 1.5, d - 0.47);
        for i in 0..((self.w - 1.6) / 0.28) as usize {
            let x = -w + 1.5 + 0.28 * i as f32;
            self.k.bx([x, 0.95, -d + 0.2], [x + 0.02, h - 0.3, d - 0.2], &steel());
            self.k.bx([x + 0.02, 0.88, d - 0.45], [x + 0.27, 0.9, d - 0.05], &steel());
            for j in 0..self.r.int(0, 9) {
                let q = x + 0.03 + 0.02 * j as f32;
                self.k.bx([q, 0.9, d - 0.4], [q + 0.015, 1.03, d - 0.12], &plain([[0.93, 0.92, 0.88], [0.85, 0.75, 0.55]][j as usize % 2], 0.85));
            }
            self.k.bx([x + 0.08, 1.12, d - 0.2], [x + 0.2, 1.18, d - 0.19], &black());
        }
        self.k.bx([-w + 1.4, h - 0.3, -d + 0.2], [w, h - 0.05, d - 0.6], &c);
        for x in [-w + 0.1, 0.0, w - 0.1] {
            self.k.bx([x - 0.05, 0.0, -d + 0.25], [x + 0.05, 0.1, d - 0.5], &black());
        }
    }

    fn belt_line(&mut self) {
        let (w, d, h) = self.half();
        let (m, y) = (paint([0.3, 0.42, 0.5]), h * 0.75);
        let n = (self.w / 0.12) as usize;
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.tube(&[v3(x, y - 0.01, -d + 0.05), v3(x, y - 0.01, d - 0.05)], 0.032, 7, &steel());
        }
        for z in [-d, d - 0.05] {
            self.k.bx([-w, y - 0.1, z], [w, y + 0.05, z + 0.05], &m);
            for i in 0..3 {
                let x = -w + 0.15 + (self.w - 0.3) * i as f32 / 2.0;
                self.k.bx([x - 0.04, 0.0, z], [x + 0.04, y - 0.1, z + 0.05], &m);
            }
        }
        for i in 0..4 {
            let x = -w + 0.5 + (self.w - 1.0) * i as f32 / 3.0;
            let (a, b, t) = (self.r.range([0.15, 0.3]), self.r.range([0.15, 0.28]), self.r.range([0.12, 0.34]));
            self.parcel([x - a, y + 0.025, -b], [x + a, y + 0.025 + t, b]);
        }
    }

    // -------------------------------------------------------------- museum

    /// Something worth a label: a pot, a skull, crystals, a blade, a dish, a model ship.
    fn exhibit(&mut self, at: Vec3, h: f32) {
        let q = h.min(0.42);
        let bone = plain([0.82, 0.76, 0.62], 0.7);
        match self.r.int(0, 5) {
            0 => {
                let clay = plain([[0.62, 0.36, 0.22], [0.45, 0.3, 0.2], [0.2, 0.18, 0.16]][self.r.int(0, 2) as usize], 0.7);
                self.k.turned(at, &[(q * 0.12, 0.0), (q * 0.36, q * 0.45), (q * 0.3, q * 0.7), (q * 0.12, q * 0.85), (q * 0.18, q), (q * 0.12, q * 0.97)], 14, [1.0; 2], &clay);
                self.k.turned(at, &[(q * 0.37, q * 0.44), (q * 0.375, q * 0.5), (q * 0.355, q * 0.55)], 14, [1.0; 2], &black());
            }
            1 => {
                self.k.turned(at + Vec3::Y * q * 0.1, &[(0.0, 0.0), (q * 0.22, q * 0.12), (q * 0.27, q * 0.35), (q * 0.18, q * 0.55), (0.0, q * 0.62)], 12, [0.85, 1.1], &bone);
                self.k.soft([at.x - q * 0.13, at.y, at.z + q * 0.05], [at.x + q * 0.13, at.y + q * 0.22, at.z + q * 0.32], q * 0.05, &bone);
                for s in SIDES {
                    let x = at.x + s * q * 0.1;
                    self.k.soft([x - q * 0.05, at.y + q * 0.3, at.z + q * 0.2], [x + q * 0.05, at.y + q * 0.4, at.z + q * 0.3], q * 0.03, &black());
                }
            }
            2 => {
                for i in 0..6 {
                    let (s, c) = (i as f32 * 1.05).sin_cos();
                    let l = q * self.r.range([0.4, 0.9]);
                    self.lying(at, at + v3(c * 0.5, 1.0, s * 0.5), &[(q * 0.09, 0.0), (q * 0.09, l * 0.75), (0.0, l)], 6, &plain([0.55, 0.4, 0.7], 0.21));
                }
            }
            3 => {
                self.k.lath(at + v3(-q * 0.4, q * 0.2, 0.0), at + v3(q * 0.4, q * 0.75, 0.0), Vec3::Z, q * 0.1, 0.02, &steel());
                self.k.lath(at + v3(-q * 0.36, q * 0.35, 0.0), at + v3(-q * 0.2, q * 0.12, 0.0), Vec3::Z, q * 0.06, 0.03, &brass());
                self.k.bx([at.x - 0.015, at.y, at.z - 0.03], [at.x + 0.015, at.y + q * 0.4, at.z - 0.01], &black());
            }
            4 => {
                // a dish on a stand
                let c = at + v3(0.0, q * 0.42, -0.02);
                self.lying(c, c + v3(0.0, 0.25, 1.0), &[(0.0, 0.0), (q * 0.3, 0.01), (q * 0.4, q * 0.08), (q * 0.36, q * 0.08), (0.0, 0.025)], 18, &brass());
                self.k.bx([at.x - q * 0.2, at.y, at.z - 0.03], [at.x + q * 0.2, at.y + q * 0.12, at.z + 0.01], &black());
            }
            _ => {
                let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
                self.k.soft([at.x - q * 0.45, at.y + 0.03, at.z - q * 0.08], [at.x + q * 0.45, at.y + q * 0.25, at.z + q * 0.08], q * 0.07, &wd);
                for s in [-0.2f32, 0.12] {
                    let x = at.x + s * q;
                    self.rod(v3(x, at.y + q * 0.2, at.z), v3(x, at.y + q, at.z), 0.004, &dark);
                    self.k.bx([x - q * 0.12, at.y + q * 0.4, at.z + 0.01], [x + q * 0.12, at.y + q * 0.85, at.z + 0.014], &linen);
                }
            }
        }
        self.k.bx([at.x - 0.05, at.y, at.z + 0.14], [at.x + 0.05, at.y + 0.035, at.z + 0.15], &white());
    }

    fn glass_cupboard(&mut self, item: &str) {
        let (w, d, h) = self.half();
        let m = match item {
            "medicine_cabinet" | "lab_fridge" if self.e >= 4 => white(),
            "wall_case" if self.e >= 5 => plain([0.16, 0.17, 0.19], 0.5),
            _ => self.c.wood,
        };
        let y0 = match item {
            "lab_fridge" => 0.12,
            "medicine_cabinet" => 0.75,
            "wall_case" => 0.5,
            _ => 0.55,
        };
        self.k.bx([-w, 0.0, -d], [w, y0, d - 0.02], &m);
        if y0 > 0.4 {
            self.fronts(-w + 0.01, w - 0.01, 0.06, y0 - 0.02, d - 0.02, (self.w / 0.55).round().max(1.0) as usize, 1, false, &m);
        }
        self.k.bx([-w, y0, -d], [w, h, -d + 0.02], &if item == "wall_case" { plain([0.72, 0.66, 0.56], 0.95) } else { m });
        self.k.bx([-w, h - 0.05, -d], [w, h, d], &m);
        for x in [-w, w - 0.03] {
            self.k.bx([x, y0, -d], [x + 0.03, h, d], &m);
        }
        let rows = if item == "wall_case" { 2 } else { 4 };
        let gap = (h - y0 - 0.05) / rows as f32;
        for j in 0..rows {
            let y = y0 + gap * j as f32;
            self.k.bx([-w + 0.03, y, -d + 0.02], [w - 0.03, y + 0.015, d - 0.05], &if j == 0 { m } else { clear_glass() });
            let mut x = -w + 0.1;
            while x < w - 0.08 {
                let at = v3(x, y + 0.015, -0.03);
                match item {
                    "medicine_cabinet" | "lab_fridge" => {
                        let c = plain([[0.9, 0.9, 0.88], [0.6, 0.35, 0.1], [0.3, 0.55, 0.75], [0.85, 0.3, 0.25], [0.35, 0.6, 0.4]][self.r.int(0, 4) as usize], 0.4);
                        let q = self.r.range([0.4, 0.8]) * gap;
                        if self.r.chance(0.5) {
                            self.k.turned(at, &[(0.0, 0.0), (0.03, 0.0), (0.03, q * 0.7), (0.014, q * 0.82), (0.016, q), (0.0, q)], 8, [1.0; 2], &c);
                            x += 0.075;
                        } else {
                            self.k.bx([x - 0.03, at.y, -0.1], [(x + 0.06).min(w - 0.04), at.y + q, 0.04], &c);
                            x += 0.12;
                        }
                    }
                    "trophy_case" => {
                        let q = self.r.range([0.5, 0.85]) * gap;
                        let c = if self.r.chance(0.6) { brass() } else { steel() };
                        self.k.turned(at, &[(0.0, 0.0), (0.05, 0.0), (0.05, q * 0.15), (0.015, q * 0.25), (0.015, q * 0.45), (0.06, q * 0.65), (0.07, q), (0.06, q), (0.0, q * 0.6)], 12, [1.0; 2], &c);
                        for s in SIDES {
                            self.k.tube(&[at + v3(s * 0.055, q * 0.62, 0.0), at + v3(s * 0.1, q * 0.8, 0.0), at + v3(s * 0.065, q * 0.95, 0.0)], 0.007, 5, &c);
                        }
                        x += 0.24;
                    }
                    _ => {
                        self.exhibit(at + Vec3::X * 0.1, gap * 0.75);
                        x += 0.42;
                    }
                }
            }
        }
        self.k.bx([-w + 0.03, y0, d - 0.02], [w - 0.03, h - 0.05, d - 0.012], &clear_glass());
        self.k.bx([-0.01, y0, d - 0.03], [0.01, h - 0.05, d], &m);
    }

    fn museum_case(&mut self, table: bool) {
        let (w, d, h) = self.half();
        let old = self.e < 5;
        let m = if old { self.c.dark } else { [plain([0.15, 0.16, 0.18], 0.5), white(), self.c.wood][self.r.int(0, 2) as usize] };
        let y0 = if table { h - 0.28 } else { 0.85 };
        if table && old {
            self.legs(self.w, self.d, y0 - 0.1, 0.07, &m);
            self.k.bx([-w, y0 - 0.1, -d], [w, y0, d], &m);
        } else {
            self.k.bx([-w + 0.04, 0.0, -d + 0.04], [w - 0.04, 0.08, d - 0.04], &black());
            self.k.bx([-w, 0.08, -d], [w, y0, d], &m);
        }
        self.k.bx([-w + 0.02, y0, -d + 0.02], [w - 0.02, y0 + 0.01, d - 0.02], &plain([[0.5, 0.12, 0.12], [0.2, 0.26, 0.34], [0.75, 0.72, 0.65]][self.r.int(0, 2) as usize], 1.0));
        for x in [-w, w - 0.01] {
            self.k.bx([x, y0, -d + 0.02], [x + 0.01, h - 0.02, d - 0.02], &clear_glass());
        }
        for z in [-d, d - 0.01] {
            self.k.bx([-w + 0.02, y0, z], [w - 0.02, h - 0.02, z + 0.01], &clear_glass());
        }
        for x in [-w, w - 0.02] {
            for z in [-d, d - 0.02] {
                self.k.bx([x, y0, z], [x + 0.02, h, z + 0.02], &m);
            }
        }
        if table {
            self.k.bx([-w, h - 0.012, -d], [w, h, d], &clear_glass());
            for i in 0..5 {
                self.exhibit(v3(-w + self.w * (i as f32 + 0.5) / 5.0, y0 + 0.01, -0.04), 0.22);
            }
        } else {
            self.k.bx([-w, h - 0.04, -d], [w, h, d], &m);
            self.k.bx([-w * 0.35, y0 + 0.01, -d * 0.4], [w * 0.35, y0 + 0.2, d * 0.4], &white());
            self.exhibit(v3(0.0, y0 + 0.2, -0.05), 0.42);
            for s in SIDES {
                self.exhibit(v3(s * w * 0.67, y0 + 0.01, 0.0), 0.3);
            }
        }
    }

    /// A two-legged hunter in full stride, its skeleton on iron props.
    fn dinosaur(&mut self) {
        let (w, d, h) = self.half();
        let (bone, tooth, iron) = (plain([0.45, 0.34, 0.24], 0.7), plain([0.85, 0.8, 0.66], 0.4), self.c.iron);
        self.k.bx([-w, 0.0, -d], [w, 0.28, d], &plain([0.2, 0.2, 0.22], 0.7));
        self.k.bx([-w + 0.08, 0.28, -d + 0.08], [w - 0.08, 0.31, d - 0.08], &plain([0.6, 0.52, 0.4], 1.0));
        let len = self.d;
        let hip = v3(0.0, 0.31 + (h - 0.31) * 0.62, -0.06 * len);
        // the spine: t is -1 at the tail tip, 0 at the hip, 1 at the skull
        let p = |t: f32| -> Vec3 {
            if t < 0.0 {
                hip + v3((t * 2.5).sin() * 0.12, 0.35 * t * t + 0.1 * t, t * len * 0.4)
            } else {
                hip + v3(0.0, 0.1 * (t * PI).sin() + 0.2 * t * t * h * 0.5, t * len * 0.38)
            }
        };
        let n = 46;
        for i in 0..n {
            let t = i as f32 / n as f32 * 2.0 - 1.0;
            let (a, b) = (p(t), p(t + 2.0 / n as f32));
            let r = 0.012 + 0.062 * (1.0 - t.abs()).powf(0.7);
            self.k.lath(a, a.lerp(b, 0.78), Vec3::Y, r * 1.5, r * 1.5, &bone);
            self.k.lath(a, a + v3(0.0, r * 2.6 + 0.02, -0.02), Vec3::X, r * 0.4, r * 0.7, &bone);
            if (0.06..0.66).contains(&t) {
                let q = 1.0 - ((t - 0.33) / 0.36).powi(2) * 0.55;
                for s in SIDES {
                    self.k.tube(&[a, a + v3(s * 0.3 * q, -0.08, 0.02), a + v3(s * 0.38 * q, -0.42 * q, 0.08), a + v3(s * 0.16 * q, -0.78 * q, 0.16)], 0.016, 5, &bone);
                }
            }
        }
        let sk = p(1.0);
        self.k.soft([-0.17, sk.y - 0.08, sk.z - 0.05], [0.17, sk.y + 0.3, sk.z + 0.35], 0.08, &bone);
        self.k.lath(v3(0.0, sk.y + 0.12, sk.z + 0.3), v3(0.0, sk.y + 0.04, sk.z + 0.8), Vec3::X, 0.22, 0.22, &bone);
        self.k.lath(v3(0.0, sk.y - 0.12, sk.z + 0.05), v3(0.0, sk.y - 0.3, sk.z + 0.74), Vec3::X, 0.18, 0.07, &bone);
        for s in SIDES {
            let (a, b) = (s * 0.13, s * 0.178);
            self.k.soft([a.min(b), sk.y + 0.12, sk.z + 0.1], [a.max(b), sk.y + 0.24, sk.z + 0.24], 0.02, &black());
            for i in 0..8 {
                let (z, y) = (sk.z + 0.32 + 0.06 * i as f32, sk.y + 0.02 - 0.009 * i as f32);
                self.k.lath(v3(s * 0.1, y, z), v3(s * 0.1, y - 0.08, z - 0.02), Vec3::X, 0.02, 0.012, &tooth);
                self.k.lath(v3(s * 0.08, y - 0.2, z - 0.04), v3(s * 0.08, y - 0.135, z - 0.05), Vec3::X, 0.016, 0.01, &tooth);
            }
            // one leg forward, one back, and small arms
            let f = s * 0.55;
            let (a, k, an) = (hip + v3(s * 0.2, -0.05, 0.0), hip + v3(s * 0.3, -0.62, 0.38 + 0.35 * f), v3(s * 0.28, 0.66, hip.z - 0.2 + 0.75 * f));
            let toe = v3(s * 0.28, 0.37, an.z + 0.28);
            self.k.tube(&[a, k], 0.065, 8, &bone);
            self.k.tube(&[k, an], 0.045, 8, &bone);
            self.k.tube(&[an, toe], 0.035, 7, &bone);
            for q in [-0.14f32, 0.0, 0.14] {
                self.k.tube(&[toe, toe + v3(q, -0.02, 0.22), toe + v3(q * 1.3, -0.045, 0.34)], 0.022, 5, &bone);
            }
            self.k.soft([a.x - 0.04, hip.y - 0.25, hip.z - 0.3], [a.x + 0.04, hip.y + 0.16, hip.z + 0.25], 0.03, &bone);
            let sh = p(0.68);
            self.k.tube(&[sh + v3(s * 0.22, -0.2, 0.0), sh + v3(s * 0.26, -0.45, 0.06), sh + v3(s * 0.22, -0.5, 0.26)], 0.018, 5, &bone);
        }
        for t in [-0.55f32, 0.0, 0.6] {
            let q = p(t);
            self.k.tube(&[v3(q.x, 0.3, q.z), q], 0.018, 6, &iron);
        }
        self.k.lath(v3(-w * 0.5, 0.3, d + 0.02), v3(w * 0.1, 0.3, d + 0.02), v3(0.0, 1.0, 1.0), 0.3, 0.02, &white());
    }

    fn bust(&mut self) {
        let (w, d, h) = self.half();
        let stone = dressed_stone(if self.r.chance(0.7) { [0.88, 0.86, 0.82] } else { [0.4, 0.33, 0.24] });
        let y = h - 0.62;
        self.k.bx([-w, 0.0, -d], [w, 0.1, d], &white());
        self.k.bx([-w + 0.08, 0.1, -d + 0.08], [w - 0.08, y - 0.06, d - 0.08], &white());
        self.k.bx([-w + 0.04, y - 0.06, -d + 0.04], [w - 0.04, y, d - 0.04], &white());
        self.k.turned(v3(0.0, y, 0.0), &[(0.0, 0.0), (0.1, 0.0), (0.1, 0.03), (0.05, 0.06), (0.05, 0.1)], 14, [1.0; 2], &stone);
        self.k.turned(v3(0.0, y + 0.08, 0.0), &[(0.03, 0.0), (0.2, 0.12), (0.21, 0.18), (0.08, 0.24), (0.058, 0.3)], 18, [1.0, 0.55], &stone);
        self.k.turned(v3(0.0, y + 0.34, 0.01), &[(0.04, 0.0), (0.075, 0.05), (0.09, 0.13), (0.085, 0.2), (0.05, 0.26), (0.0, 0.275)], 18, [0.86, 1.05], &stone);
        self.k.lath(v3(0.0, y + 0.44, 0.1), v3(0.0, y + 0.5, 0.092), Vec3::X, 0.022, 0.03, &stone);
        self.k.soft([-0.05, y + 0.5, 0.075], [0.05, y + 0.515, 0.105], 0.006, &stone);
        for i in 0..14 {
            let (s, c) = (i as f32 / 14.0 * TAU).sin_cos();
            if s < 0.75 {
                self.k.soft([c * 0.068 - 0.03, y + 0.5, s * 0.08 - 0.03], [c * 0.068 + 0.03, y + 0.6, s * 0.08 + 0.03], 0.025, &stone);
            }
        }
        self.k.bx([-0.12, y - 0.3, d - 0.08], [0.12, y - 0.2, d - 0.075], &brass());
    }

    fn armour(&mut self) {
        let (w, d, h) = self.half();
        let (m, dark) = (bright([0.55, 0.57, 0.6], 0.3), self.c.dark);
        self.k.bx([-w, 0.0, -d], [w, 0.12, d], &dark);
        let s = (h - 0.12) / 1.85;
        let p = |x: f32, y: f32, z: f32| v3(x * s, 0.12 + y * s, z * s);
        for q in SIDES {
            self.k.soft(p(q * 0.13 - 0.05, 0.0, -0.07).into(), p(q * 0.13 + 0.05, 0.07, 0.2).into(), 0.02, &m);
            self.lying(p(q * 0.13, 0.06, 0.0), p(q * 0.12, 0.48, 0.0), &[(0.045, 0.0), (0.065, 0.28 * s), (0.055, 0.42 * s)], 10, &m);
            self.lying(p(q * 0.12, 0.5, 0.0), p(q * 0.1, 0.9, 0.0), &[(0.065, 0.0), (0.09, 0.3 * s), (0.09, 0.4 * s)], 10, &m);
            self.k.turned(p(q * 0.12, 0.45, 0.04), &[(0.0, 0.0), (0.07, 0.03), (0.06, 0.09), (0.0, 0.11)], 9, [1.0; 2], &m);
            self.k.turned(p(q * 0.24, 1.3, 0.0), &[(0.1, 0.0), (0.11, 0.06), (0.07, 0.15), (0.0, 0.18)], 12, [1.0; 2], &m);
            self.lying(p(q * 0.25, 1.32, 0.0), p(q * 0.3, 1.02, 0.03), &[(0.055, 0.0), (0.055, 0.3 * s)], 9, &m);
            self.lying(p(q * 0.3, 1.02, 0.03), p(q * 0.06, 0.92, 0.27), &[(0.055, 0.0), (0.045, 0.34 * s)], 9, &m);
        }
        self.k.turned(p(0.0, 0.8, 0.0), &[(0.2, 0.0), (0.16, 0.14), (0.15, 0.2), (0.2, 0.45), (0.18, 0.56), (0.07, 0.62)], 18, [1.0, 0.72], &m);
        self.k.turned(p(0.0, 1.5, 0.01), &[(0.085, 0.0), (0.105, 0.1), (0.1, 0.22), (0.0, 0.32)], 14, [0.9, 1.1], &m);
        self.k.bx([-0.07 * s, 0.12 + 1.66 * s, 0.1 * s], [0.07 * s, 0.12 + 1.675 * s, 0.13 * s], &black());
        // the sword it leans on
        self.k.lath(p(0.0, 0.0, 0.3), p(0.0, 0.85, 0.27), Vec3::X, 0.045, 0.008, &steel());
        self.k.bx([-0.11, 0.12 + 0.85 * s, 0.25 * s], [0.11, 0.12 + 0.88 * s, 0.28 * s], &m);
    }

    fn gallery_bench(&mut self) {
        let (w, d, h) = self.half();
        self.k.soft([-w, h - 0.13, -d], [w, h, d], 0.045, &plain([0.13, 0.12, 0.12], 0.5));
        let m = if self.e < 5 { self.c.dark } else { steel() };
        for x in [-w + 0.25, w - 0.25] {
            self.k.bx([x - 0.04, 0.0, -d + 0.08], [x + 0.04, h - 0.13, d - 0.08], &m);
        }
    }

    /// A habitat behind glass: painted sky and hills, ground, trees, animals.
    fn diorama(&mut self) {
        let (w, d, h) = self.half();
        let (trunk, frame) = (self.c.dark, if self.e < 5 { self.c.dark } else { plain([0.12, 0.13, 0.14], 0.6) });
        self.k.bx([-w, 0.0, -d], [w, 0.5, d], &frame);
        self.k.bx([-w, h - 0.3, -d], [w, h, d], &frame);
        for x in [-w, w - 0.1] {
            self.k.bx([x, 0.5, -d], [x + 0.1, h - 0.3, d], &frame);
        }
        self.k.bx([-w + 0.1, 0.5, -d], [w - 0.1, h - 0.3, -d + 0.03], &plain([0.6, 0.72, 0.8], 0.9));
        let cold = self.r.chance(0.4);
        let pick = |a: [f32; 3], b: [f32; 3]| plain(if cold { a } else { b }, 0.95);
        for i in 0..7 {
            let x = -w + 0.6 + (self.w - 1.2) * i as f32 / 6.0;
            let q = self.r.range([0.25, 0.6]);
            self.k.turned(v3(x, 0.5, -d + 0.05), &[(0.5, 0.0), (0.3, q * 0.6), (0.0, q)], 9, [1.0, 0.08], &pick([0.75, 0.8, 0.85], [0.42, 0.5, 0.42]));
        }
        self.k.soft([-w + 0.1, 0.42, -d + 0.03], [w - 0.1, 0.58, d - 0.05], 0.06, &pick([0.9, 0.92, 0.94], [0.45, 0.4, 0.22]));
        for _ in 0..5 {
            let (x, z, q) = (self.r.range([-w + 0.4, w - 0.4]), self.r.range([-d + 0.3, -0.1]), self.r.range([0.6, 1.1]));
            self.rod(v3(x, 0.55, z), v3(x, 0.55 + q, z), 0.025, &trunk);
            for j in 0..3 {
                self.k.turned(v3(x, 0.55 + q * (0.25 + 0.25 * j as f32), z), &[(0.24 - 0.06 * j as f32, 0.0), (0.0, q * 0.35)], 9, [1.0; 2], &pick([0.35, 0.48, 0.42], [0.25, 0.38, 0.18]));
            }
        }
        let (coat, horn) = (pick([0.82, 0.8, 0.74], [0.5, 0.32, 0.18]), plain([0.7, 0.6, 0.45], 0.6));
        for (x, sc) in [(-w * 0.35, 1.0f32), (w * 0.35, 0.75)] {
            let p = |a: f32, b: f32, c: f32| v3(x + a * sc, 0.56 + b * sc, 0.1 + c * sc);
            self.k.soft(p(-0.38, 0.4, 0.0).into(), p(0.32, 0.74, 0.26).into(), 0.12 * sc, &coat);
            for (a, c) in [(-0.28, 0.05), (0.22, 0.05), (-0.28, 0.2), (0.22, 0.2)] {
                self.k.tube(&[p(a, 0.0, c), p(a + 0.02, 0.45, c)], 0.03 * sc, 6, &coat);
            }
            self.k.lath(p(0.26, 0.6, 0.13), p(0.46, 0.95, 0.13), Vec3::Z, 0.14 * sc, 0.16 * sc, &coat);
            self.k.soft(p(0.38, 0.88, 0.06).into(), p(0.7, 1.05, 0.2).into(), 0.05 * sc, &coat);
            for s in if cold { vec![] } else { SIDES.to_vec() } {
                let z = 0.13 + s * 0.04;
                self.k.tube(&[p(0.44, 1.04, z), p(0.38, 1.24, z + s * 0.12), p(0.5, 1.4, z + s * 0.16)], 0.012, 5, &horn);
                self.k.tube(&[p(0.38, 1.24, z + s * 0.12), p(0.28, 1.36, z + s * 0.14)], 0.01, 4, &horn);
            }
        }
        self.k.bx([-w + 0.1, 0.5, d - 0.05], [w - 0.1, h - 0.3, d - 0.04], &clear_glass());
        self.k.bx([-w * 0.4, h - 0.22, d], [w * 0.4, h - 0.08, d + 0.01], &white());
    }

    fn holo(&mut self) {
        let (w, d, _) = self.half();
        self.k.soft([-w, 0.0, -d], [w, 0.8, d], 0.08, &plain([0.13, 0.14, 0.16], 0.35));
        self.k.bx([-w + 0.1, 0.8, -d + 0.1], [w - 0.1, 0.805, d - 0.1], &plain([0.1, 0.35, 0.45], 0.21));
        for i in 0..24 {
            let (x, z) = (-w + 0.25 + (self.w - 0.6) * (i % 6) as f32 / 5.0, -d + 0.2 + (self.d - 0.5) * (i / 6) as f32 / 3.0);
            let q = self.r.range([0.05, 0.42]);
            self.k.bx([x, 0.805, z], [x + 0.14, 0.805 + q, z + 0.12], &plain([0.45, 0.85, 0.95], 0.3));
        }
    }

    // -------------------------------------------------------------- court and council

    /// A panelled front in wood; `z` is its face, towards +z.
    fn panelled(&mut self, x0: f32, x1: f32, y0: f32, y1: f32, z: f32) {
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.bx([x0, y0, z - 0.06], [x1, y1, z], &wd);
        let n = ((x1 - x0) / 0.55).round().max(1.0) as usize;
        for i in 0..n {
            let (a, b) = (x0 + (x1 - x0) * i as f32 / n as f32 + 0.06, x0 + (x1 - x0) * (i + 1) as f32 / n as f32 - 0.06);
            self.k.bx([a, y0 + 0.14, z], [b, y1 - 0.12, z + 0.012], &dark);
            self.k.bx([a + 0.04, y0 + 0.18, z + 0.012], [b - 0.04, y1 - 0.16, z + 0.022], &wd);
        }
        self.k.soft([x0 - 0.02, y1 - 0.05, z - 0.08], [x1 + 0.02, y1, z + 0.04], 0.012, &dark);
        self.k.bx([x0, y0, z], [x1, y0 + 0.09, z + 0.025], &dark);
    }

    /// The judges' bench or a council dais: a platform, a panelled front and high-backed chairs.
    fn high_bench(&mut self, judge: bool) {
        let (w, d, h) = self.half();
        let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
        let leather = plain([0.28, 0.07, 0.06], 0.45);
        self.k.bx([-w, 0.0, -d], [w, 0.42, d - 0.25], &wd);
        for i in 0..2 {
            self.k.bx([w, 0.0, -d + 0.1], [w + 0.3 - 0.15 * i as f32, 0.14 + 0.14 * i as f32, -d + 0.95], &dark);
        }
        let top = 0.42 + if judge { 0.98 } else { 0.76 };
        self.panelled(-w, w, 0.0, top, d - 0.2);
        self.k.soft([-w, top - 0.2, d - 0.85], [w, top - 0.16, d - 0.26], 0.01, &dark);
        for x in [-w, w - 0.05] {
            self.k.bx([x, 0.0, d - 0.85], [x + 0.05, top - 0.05, d - 0.25], &wd);
        }
        if judge {
            self.panelled(-w * 0.6, w * 0.6, 0.42, h + 0.7, -d + 0.06);
        }
        let n = if judge { 3 } else { 5 };
        for i in 0..n {
            let t = i as f32 - (n - 1) as f32 * 0.5;
            let x = t * self.w / (n as f32 + 0.3);
            let mid = t.abs() < 0.1;
            let (cz, bh) = (d - 1.2, if mid { 1.35 } else { 1.05 });
            self.k.soft([x - 0.27, 0.84, cz - 0.22], [x + 0.27, 0.94, cz + 0.26], 0.03, &leather);
            self.k.soft([x - 0.27, 0.9, cz - 0.3], [x + 0.27, 0.42 + bh, cz - 0.2], 0.03, &leather);
            for s in SIDES {
                self.k.bx([x + s * 0.3 - 0.025, 0.42, cz - 0.28], [x + s * 0.3 + 0.025, 1.1, cz + 0.2], &dark);
            }
            if judge && !mid {
                continue;
            }
            if self.e >= 5 {
                self.k.tube(&[v3(x + 0.2, top - 0.16, d - 0.5), v3(x + 0.18, top + 0.12, d - 0.5), v3(x + 0.1, top + 0.18, d - 0.6)], 0.006, 5, &black());
            }
            self.k.bx([x - 0.2, top - 0.16, d - 0.75], [x + 0.12, top - 0.13, d - 0.5], &linen);
        }
        if judge {
            // the gavel
            let y = top - 0.1;
            self.k.turned(v3(0.45, top - 0.16, d - 0.55), &[(0.0, 0.0), (0.06, 0.0), (0.055, 0.025), (0.0, 0.03)], 12, [1.0; 2], &dark);
            self.k.tube(&[v3(0.4, y, d - 0.55), v3(0.5, y, d - 0.55)], 0.022, 8, &wd);
            self.k.tube(&[v3(0.45, y, d - 0.55), v3(0.45, y - 0.01, d - 0.78)], 0.009, 5, &wd);
        }
    }

    fn counsel(&mut self) {
        let (w, d, h) = self.half();
        let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
        self.k.soft([-w, h - 0.04, -d], [w, h, d], 0.01, &wd);
        self.k.bx([-w + 0.06, 0.12, -d + 0.05], [w - 0.06, h - 0.04, -d + 0.08], &wd);
        for x in [-w + 0.04, w - 0.1] {
            self.k.bx([x, 0.0, -d + 0.03], [x + 0.06, h - 0.04, d - 0.06], &dark);
        }
        for s in SIDES {
            let x = s * w * 0.5;
            self.seat(v3(x, 0.0, d + 0.2), PI);
            self.k.bx([x - 0.25, h, -0.05], [x - 0.02, h + 0.05, 0.25], &plain([0.7, 0.6, 0.42], 0.85));
            self.k.bx([x + 0.03, h, 0.0], [x + 0.25, h + 0.012, 0.3], &linen);
            if self.e >= 5 {
                self.k.tube(&[v3(x, h, -d + 0.15), v3(x, h + 0.25, -d + 0.15), v3(x, h + 0.32, 0.0)], 0.006, 5, &black());
            }
        }
        self.k.turned(v3(0.25, h, -0.1), &[(0.04, 0.0), (0.06, 0.1), (0.04, 0.2), (0.045, 0.22)], 10, [1.0; 2], &clear_glass());
        self.books(-0.15, 0.1, h, -d + 0.03, -d + 0.2, 0.24);
    }

    /// A boxed platform with a panelled front: `y` its floor, `top` the rail.
    fn stand(&mut self, y: f32, top: f32) {
        let (w, d, _) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.bx([-w, 0.0, -d], [w, y, d - 0.06], &wd);
        self.panelled(-w, w, 0.0, top, d);
        for (x, c) in [(-w, -w), (w - 0.06, w)] {
            self.k.bx([x, 0.0, -d], [x + 0.06, top, d - 0.06], &wd);
            self.k.soft([c - 0.04, top - 0.04, -d], [c + 0.04, top + 0.002, d], 0.01, &dark);
        }
    }

    fn witness(&mut self) {
        let (w, d, h) = self.half();
        let top = h.min(1.25);
        self.stand(0.25, top);
        self.hall_seat(v3(0.0, 0.25, -0.15), 0.0);
        let dark = self.c.dark;
        self.k.soft([-w + 0.1, top - 0.18, d - 0.35], [w - 0.1, top - 0.14, d - 0.05], 0.01, &dark);
        if self.e >= 5 {
            self.k.tube(&[v3(0.1, top - 0.14, d - 0.15), v3(0.1, top + 0.15, d - 0.15), v3(0.05, top + 0.2, d - 0.3)], 0.007, 5, &black());
        }
    }

    fn dock(&mut self) {
        let (w, d, h) = self.half();
        let top = 1.15;
        self.stand(0.2, top);
        for s in SIDES {
            self.hall_seat(v3(s * w * 0.45, 0.2, -d + 0.45), 0.0);
        }
        if self.e >= 5 {
            self.k.bx([-w, top, d - 0.04], [w, h + 0.3, d - 0.028], &clear_glass());
            for x in [-w, 0.0, w] {
                self.k.bx([x - 0.02, top, d - 0.05], [x + 0.02, h + 0.32, d - 0.015], &steel());
            }
            return;
        }
        let iron = self.c.iron;
        for i in 0..=(self.w / 0.14) as usize {
            let x = -w + 0.14 * i as f32;
            self.rod(v3(x, top, d - 0.03), v3(x, top + 0.3, d - 0.03), 0.009, &iron);
        }
        self.rod(v3(-w, top + 0.3, d - 0.03), v3(w, top + 0.3, d - 0.03), 0.014, &iron);
    }

    fn jury(&mut self) {
        let (w, d, _) = self.half();
        let wd = self.c.wood;
        self.k.bx([-w, 0.0, -d], [w, 0.36, 0.1], &wd);
        self.k.bx([-w, 0.0, 0.1], [w, 0.12, d - 0.1], &wd);
        self.panelled(-w, w, 0.0, 0.95, d - 0.02);
        for x in [-w, w - 0.05] {
            self.k.bx([x, 0.0, -d], [x + 0.05, 0.93, d - 0.08], &wd);
        }
        for i in 0..6 {
            let x = -w + self.w * (i as f32 + 0.5) / 6.0;
            self.hall_seat(v3(x, 0.36, -d + 0.5), 0.0);
            self.hall_seat(v3(x, 0.12, 0.5), 0.0);
        }
    }

    fn rail(&mut self) {
        let (w, _, h) = self.half();
        let (wd, dark) = (self.c.wood, self.c.dark);
        self.k.soft([-w, h - 0.06, -0.06], [w, h, 0.06], 0.015, &dark);
        self.k.bx([-w, 0.08, -0.03], [w, 0.14, 0.03], &wd);
        let n = (self.w / 0.13) as usize;
        for i in 0..=n {
            let x = -w + 0.04 + (self.w - 0.08) * i as f32 / n as f32;
            if i % 6 == 0 {
                self.k.bx([x - 0.04, 0.0, -0.04], [x + 0.04, h - 0.05, 0.04], &wd);
            } else {
                self.k.turned(v3(x, 0.14, 0.0), &[(0.015, 0.0), (0.024, h * 0.2), (0.012, h * 0.35), (0.022, h * 0.6), (0.015, h - 0.2)], 7, [1.0; 2], &wd);
            }
        }
    }

    /// Members' desks on a horseshoe, open towards the dais behind it (-z).
    fn council(&mut self) {
        let (w, d, _) = self.half();
        let (wd, dark, linen) = (self.c.wood, self.c.dark, self.c.linen);
        let n = 13;
        let at = |i: usize, k: f32| {
            let a = PI * i as f32 / n as f32;
            v3(-a.cos() * (w - 0.85 - k), 0.0, -d + 0.4 + a.sin().max(0.0).powf(0.8) * (self.d - 1.35 - k))
        };
        let (ps, ins): (Vec<Vec3>, Vec<Vec3>) = (0..=n).map(|i| (at(i, 0.0), at(i, 0.55))).unzip();
        for i in 0..n {
            let (m, q) = ((ps[i] + ps[i + 1]) * 0.5, (ins[i] + ins[i + 1]) * 0.5);
            let out = (m - q).normalize_or_zero();
            let along = (ps[i + 1] - ps[i]) * 0.5;
            let u = along.normalize_or_zero();
            let mid = m.lerp(q, 0.5) + Vec3::Y * 0.74;
            self.k.lath(mid - along, mid + along, Vec3::Y, 0.56, 0.035, &dark);
            self.k.lath(ins[i] + Vec3::Y * 0.4, ins[i + 1] + Vec3::Y * 0.4, out, 0.66, 0.03, &wd);
            self.seat(m + out * 0.35, (-out.x).atan2(-out.z));
            let p = m.lerp(q, 0.55) + Vec3::Y * 0.762;
            self.k.lath(p - u * 0.12, p + u * 0.12, Vec3::Y, 0.28, 0.008, &linen);
            let g = q + out * 0.06;
            if self.e >= 5 {
                self.k.tube(&[g + Vec3::Y * 0.76, g + Vec3::Y * 0.98, g + Vec3::Y * 1.03 + out * 0.1], 0.006, 4, &black());
            }
            let p = q - out * 0.02 + Vec3::Y * 0.62;
            self.k.lath(p - u * 0.12, p + u * 0.12, out, 0.07, 0.012, &brass());
        }
    }
}
