//! What stands in airport terminals and other places people travel from: airline desks, queues, security lanes,
//! passport booths, baggage belts, departure boards, gates, kiosks and signs, as they were in each period.
//! Same frame as furniture.rs: the piece stands at the origin, x along its front, its front towards +z.
//! `FurnSpec::text` holds the words on it (lines apart by '\n', columns by '\t'), `colors` its house colours.

use super::furniture::*;
use super::kit::*;
use super::lettering::{self, Align, Face, Text};
use glam::Vec3;
use std::f32::consts::{FRAC_PI_2, PI};

fn glow(c: [f32; 3], l: u32) -> Mat {
    Mat::new(M_GLOW, c).layer(l)
}

/// What a body bumps into, as (middle, half size) from the foot of the piece, where that is not simply its box.
pub fn solids(item: &str, size: [f32; 3]) -> Option<Vec<(Vec3, Vec3)>> {
    let [w, h, d] = size;
    Some(match item {
        // belts between posts: people step over or duck under them, and the line would trap whoever follows it
        "queue_maze" | "portal" | "hanging_sign" | "gate_sign" => vec![],
        "security_lane" => {
            let x = -w * 0.5 + 0.75;
            vec![(v3(x, 0.45, 0.0), v3(0.55, 0.45, d * 0.5)), (v3(x, 0.8, 0.0), v3(0.7, 0.8, 1.3))]
        }
        "baggage_carousel" => vec![(v3(0.0, 0.25, 0.0), v3(w * 0.5, 0.25, d * 0.5)), (v3(0.0, h * 0.5, 0.0), v3((w * 0.5 - 1.6).max(0.2), h * 0.5, (d * 0.5 - 1.6).max(0.2)))],
        // (the overhead sign is out of reach)
        "check_in_desk" | "service_desk" | "ticket_counter" | "gate_desk" => vec![(v3(0.0, 0.55, 0.0), v3(w * 0.5, 0.55, d * 0.5))],
        "kiosk_stand" => vec![(v3(0.0, 0.6, 0.0), v3(w * 0.5, 0.6, d * 0.5))],
        "passport_booth" => vec![(v3(0.0, 1.1, 0.0), v3(w * 0.5, 1.1, d * 0.5))],
        "moving_walkway" => vec![(v3(-w * 0.5 + 0.1, 0.5, 0.0), v3(0.1, 0.5, d * 0.5)), (v3(w * 0.5 - 0.1, 0.5, 0.0), v3(0.1, 0.5, d * 0.5)), (v3(0.0, 0.05, 0.0), v3(w * 0.5, 0.05, d * 0.5))],
        _ => return None,
    })
}

impl F {
    /// Build one of this file's pieces; false if there is no such thing.
    pub(super) fn transport(&mut self, s: &FurnSpec) -> bool {
        let col = |i: usize, or: [f32; 3]| s.colors.get(i).copied().unwrap_or(or);
        let (a, b) = (col(0, [0.12, 0.26, 0.45]), col(1, [0.95, 0.95, 0.95]));
        let y = s.year;
        match s.item.as_str() {
            "check_in_desk" => self.check_in(&s.text, a, b, y),
            "service_desk" | "ticket_counter" | "gate_desk" => self.service(&s.item, &s.text, a, b, y),
            "self_check_in" => self.self_check(a, b),
            "queue_maze" => self.maze(a),
            "security_lane" => self.security(y),
            "passport_booth" => self.passport_booth(&s.text),
            "baggage_carousel" => self.carousel(&s.text),
            "conveyor" => self.conveyor(true),
            "baggage_counter" => self.baggage_counter(),
            "baggage_cart" => self.cart(),
            "seat_bank" => self.seats(y),
            "flight_board" => self.board_of_flights(&s.text, y),
            "hanging_sign" | "gate_sign" => self.hung(&s.text, a, b, y),
            "wall_sign" | "shop_fascia" => self.fascia(&s.text, a, b, y, s.item == "shop_fascia"),
            "kiosk_stand" => self.kiosk(&s.text, a, b, y),
            "ad_panel" => self.advert(&s.text, a, b, y),
            "hall_column" => self.column(y),
            "wall_clock" => self.clock(),
            "route_map" => self.route_map(),
            "platform_scale" => self.scale(),
            "luggage_trolleys" => self.trolleys(),
            "litter_bins" => self.bins(y),
            "vending_machine" => self.vending(a),
            "phone_booths" => self.phones(y),
            "moving_walkway" => self.walkway(),
            "portal" => self.portal(y),
            "radio_desk" => self.radio(),
            _ => return false,
        }
        true
    }

    /// A line of lettering on a face towards +z, its middle at `o`.
    #[allow(clippy::too_many_arguments)]
    fn say(&mut self, t: &str, o: Vec3, h: f32, wide: f32, face: Face, al: Align, m: &Mat) {
        lettering::write(&mut self.k, o, Vec3::X, Vec3::Y, &Text::new(t, face, h).fit(wide).align(al), m);
    }

    fn monitor(&mut self, at: Vec3, w: f32, h: f32, lit: [f32; 3]) {
        let iron = self.c.iron;
        self.k.bx([at.x - w * 0.5, at.y, at.z - 0.02], [at.x + w * 0.5, at.y + h, at.z + 0.02], &iron);
        self.k.bx([at.x - w * 0.5 + 0.015, at.y + 0.015, at.z + 0.02], [at.x + w * 0.5 - 0.015, at.y + h - 0.015, at.z + 0.023], &glow(lit, 5));
    }

    fn suitcase(&mut self, at: Vec3, n: usize) {
        let c = [[0.08, 0.09, 0.11], [0.45, 0.08, 0.1], [0.12, 0.22, 0.38], [0.5, 0.36, 0.2], [0.35, 0.37, 0.4], [0.1, 0.32, 0.26]][n % 6];
        let m = plain(c, 0.5);
        let (iron, l) = (self.c.iron, 0.52 + (n % 3) as f32 * 0.1);
        self.k.soft([at.x - l * 0.5, at.y, at.z - 0.2], [at.x + l * 0.5, at.y + 0.26, at.z + 0.2], 0.04, &m);
        self.k.bx([at.x - 0.09, at.y + 0.11, at.z + 0.2], [at.x + 0.09, at.y + 0.14, at.z + 0.225], &iron);
        if n % 2 == 0 {
            for x in [-0.32f32, 0.32] {
                self.k.bx([at.x + x * l - 0.012, at.y + 0.002, at.z - 0.203], [at.x + x * l + 0.012, at.y + 0.263, at.z + 0.203], &iron);
            }
        }
    }

    // ------------------------------------------------------------ desks

    /// Desk with a weighing belt beside it and the airline over it (size: 2.2 wide, 2.4 deep, 3 high).
    fn check_in(&mut self, text: &str, a: [f32; 3], b: [f32; 3], year: i32) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        if year < 1958 {
            return self.service("ticket_counter", text, a, b, year);
        }
        let (steel, iron, house) = (plain([0.72, 0.73, 0.75], 0.35), self.c.iron, plain(a, 0.4));
        let front = if year < 1990 { self.c.wood } else { plain([0.88, 0.88, 0.87], 0.4) };
        // the desk on the left, its front in the house colour
        let x1 = w - 0.85;
        self.k.soft([-w, 0.08, d - 0.75], [x1, 1.02, d - 0.12], 0.03, &front);
        self.k.bx([-w + 0.05, 0.0, d - 0.7], [x1 - 0.05, 0.09, d - 0.18], &iron);
        self.k.soft([-w - 0.01, 1.02, d - 0.62], [x1 + 0.01, 1.07, d], 0.02, &steel);
        self.k.bx([-w + 0.06, 0.25, d - 0.12], [x1 - 0.06, 0.85, d - 0.1], &house);
        let name = text.lines().next().unwrap_or("");
        let face = lettering::face_for(year, "", "airline", 1);
        self.say(name, v3((x1 - w) * 0.5, 0.5, d - 0.095), 0.1, (x1 + w) * 0.8, face, Align::Centre, &plain(b, 0.5));
        // agent's side: screen, keyboard, bag tag printer, stool
        if year >= 1975 {
            self.monitor(v3(-w + 0.45, 1.0, d - 0.66), 0.42, 0.28, [0.3, 0.45, 0.6]);
        }
        self.k.soft([x1 - 0.42, 1.07, d - 0.55], [x1 - 0.16, 1.2, d - 0.3], 0.02, &iron);
        let c = self.chair(9);
        self.k.place(&c, v3(-w * 0.35, 0.0, -0.05), 0.0);
        // the belt: scale plate, then up over the step to the collector behind
        let (bx0, bx1) = (x1 + 0.08, w - 0.05);
        let rubber = plain([0.05, 0.05, 0.055], 0.85);
        self.k.bx([bx0 - 0.05, 0.0, -d], [bx0, 0.52, d - 0.1], &steel);
        self.k.bx([bx1, 0.0, -d], [bx1 + 0.05, 0.52, d - 0.1], &steel);
        self.k.bx([bx0, 0.05, d - 1.15], [bx1, 0.34, d - 0.12], &rubber);
        self.k.bx([bx0, 0.05, -d], [bx1, 0.42, d - 1.2], &rubber);
        self.k.bx([bx0, 0.02, d - 0.12], [bx1, 0.34, d - 0.1], &steel);
        if self.r.chance(0.4) {
            let n = self.r.int(0, 5) as usize;
            self.suitcase(v3((bx0 + bx1) * 0.5, 0.34, d - 0.6), n);
        }
        // the sign over it on two posts
        for x in [-w + 0.05, w - 0.05] {
            self.k.bx([x - 0.03, 0.0, -d + 0.02], [x + 0.03, h - 0.1, -d + 0.08], &steel);
        }
        let sign = if year >= 2004 { glow(a, 7) } else { house };
        self.k.bx([-w, h - 0.62, -d - 0.02], [w, h, -d + 0.1], &iron);
        self.k.bx([-w + 0.03, h - 0.59, -d + 0.1], [w - 0.03, h - 0.03, -d + 0.11], &sign);
        let ink = if year >= 2004 { glow(b, 16) } else { plain(b, 0.5) };
        let l: Vec<&str> = text.lines().collect();
        self.say(name, v3(0.0, h - 0.3, -d + 0.114), 0.15, self.w * 0.88, face, Align::Centre, &ink);
        self.say(l.get(1).unwrap_or(&""), v3(0.0, h - 0.51, -d + 0.114), 0.09, self.w * 0.88, Face::Sans, Align::Centre, &ink);
    }

    /// A counter with a name over it: tickets, car hire, information, a gate.
    fn service(&mut self, item: &str, text: &str, a: [f32; 3], b: [f32; 3], year: i32) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let l: Vec<&str> = text.lines().collect();
        let (iron, metal, dark) = (self.c.iron, self.c.metal, self.c.dark);
        let face = lettering::face_for(year, "", "airline", 1);
        if year < 1958 {
            // panelled joinery, a brass rail and a painted board
            let (h0, wd) = (1.05, self.c.wood);
            self.k.bx([-w, 0.0, d - 0.6], [w, h0 - 0.05, d - 0.1], &wd);
            self.k.soft([-w - 0.02, h0 - 0.05, d - 0.7], [w + 0.02, h0, d], 0.012, &dark);
            self.fronts(-w + 0.03, w - 0.03, 0.14, h0 - 0.12, d - 0.1, (self.w / 0.7).round().max(1.0) as usize, 1, false, &wd);
            self.k.tube(&[v3(-w, 0.16, d - 0.02), v3(w, 0.16, d - 0.02)], 0.018, 6, &metal);
            for x in [-w + 0.05, w - 0.05] {
                self.k.bx([x - 0.04, 0.0, -d], [x + 0.04, h, -d + 0.08], &dark);
            }
            self.k.bx([-w, h - 0.55, -d + 0.06], [w, h, -d + 0.1], &plain(a, 0.5));
            self.k.bx([-w + 0.03, h - 0.52, -d + 0.1], [w - 0.03, h - 0.5, -d + 0.105], &plain(b, 0.5));
            self.k.bx([-w + 0.03, h - 0.05, -d + 0.1], [w - 0.03, h - 0.03, -d + 0.105], &plain(b, 0.5));
            self.say(l.first().unwrap_or(&""), v3(0.0, h - 0.33, -d + 0.108), 0.17, self.w * 0.86, face, Align::Centre, &plain(b, 0.5));
            // blotter, ink stand and a bell; ledgers behind
            self.k.bx([-0.3, h0, d - 0.5], [0.2, h0 + 0.008, d - 0.18], &plain([0.2, 0.3, 0.22], 0.9));
            self.k.turned(v3(w * 0.6, h0, d - 0.3), &[(0.05, 0.0), (0.045, 0.02), (0.03, 0.045), (0.006, 0.05), (0.006, 0.062)], 10, [1.0; 2], &metal);
            self.k.turned(v3(-w * 0.6, h0, d - 0.35), &[(0.03, 0.0), (0.03, 0.05), (0.012, 0.06)], 8, [1.0; 2], &iron);
            return;
        }
        let modern = year >= 1990;
        let (body, top) = if modern { (plain([0.9, 0.9, 0.89], 0.35), plain([0.22, 0.23, 0.25], 0.3)) } else { (self.c.wood, dark) };
        self.k.soft([-w, 0.08, d - 0.7], [w, 1.02, d - 0.1], 0.03, &body);
        self.k.bx([-w + 0.05, 0.0, d - 0.64], [w - 0.05, 0.09, d - 0.18], &iron);
        self.k.soft([-w - 0.01, 1.02, d - 0.62], [w + 0.01, 1.07, d], 0.02, &top);
        self.k.bx([-w + 0.05, 0.62, d - 0.1], [w - 0.05, 0.92, d - 0.085], &plain(a, 0.4));
        self.say(l.first().unwrap_or(&""), v3(0.0, 0.71, d - 0.08), 0.12, self.w * 0.8, face, Align::Centre, &plain(b, 0.5));
        for i in 0..((self.w / 1.3) as i32).max(1) {
            let x = -w + self.w * (i as f32 + 0.5) / ((self.w / 1.3) as i32).max(1) as f32;
            if year >= 1975 {
                self.monitor(v3(x - 0.2, 1.0, d - 0.64), 0.42, 0.28, [0.3, 0.45, 0.6]);
            }
            let c = self.chair(9);
            self.k.place(&c, v3(x, 0.0, -d + 0.45), 0.0);
        }
        // the wall behind: a panel in the house colour, lit letters
        let lit = year >= 2004;
        self.k.bx([-w, if item == "gate_desk" { 0.0 } else { h - 0.75 }, -d], [w, h, -d + 0.07], &if lit { plain(a.map(|c| c * 0.8), 0.4) } else { plain(a, 0.45) });
        if h - 0.75 > 1.0 && item != "gate_desk" {
            for x in [-w + 0.05, w - 0.05] {
                self.k.bx([x - 0.03, 0.0, -d], [x + 0.03, h - 0.7, -d + 0.06], &metal);
            }
        }
        let ink = if lit { glow(b, 18) } else { plain(b, 0.5) };
        self.say(l.first().unwrap_or(&""), v3(0.0, h - 0.42, -d + 0.075), 0.24, self.w * 0.86, face, Align::Centre, &ink);
        self.say(l.get(1).unwrap_or(&""), v3(0.0, h - 0.65, -d + 0.075), 0.11, self.w * 0.86, Face::Sans, Align::Centre, &ink);
        if item == "gate_desk" {
            // the screen with the flight
            self.monitor(v3(0.0, h - 1.5, -d + 0.09), (self.w * 0.5).min(1.4), 0.7, [0.03, 0.07, 0.14]);
            for (i, t) in l.iter().skip(2).take(3).enumerate() {
                self.say(t, v3(0.0, h - 1.02 - i as f32 * 0.19, -d + 0.115), 0.1, (self.w * 0.45).min(1.25), Face::Sans, Align::Centre, &glow([0.95, 0.95, 0.9], 14));
            }
        }
    }

    fn self_check(&mut self, a: [f32; 3], b: [f32; 3]) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (body, dark) = (plain([0.87, 0.88, 0.89], 0.3), self.c.iron);
        self.k.soft([-w, 0.0, -d], [w, 0.05, d], 0.02, &dark);
        self.k.soft([-w * 0.8, 0.05, -d * 0.6], [w * 0.8, h * 0.62, d * 0.35], 0.04, &body);
        self.k.beam(v3(0.0, h * 0.62, d * 0.1), v3(0.0, h * 0.97, -d * 0.3), v3(0.0, 0.4, 1.0), self.w * 0.9, 0.06, &dark);
        self.k.beam(v3(0.0, h * 0.65, d * 0.1 + 0.032), v3(0.0, h * 0.94, -d * 0.24 + 0.032), v3(0.0, 0.4, 1.0), self.w * 0.76, 0.008, &glow([0.75, 0.85, 0.95], 7));
        self.k.bx([-w * 0.8, h * 0.42, d * 0.35], [w * 0.8, h * 0.56, d * 0.35 + 0.01], &plain(a, 0.4));
        self.k.bx([-0.07, h * 0.3, d * 0.35], [0.07, h * 0.33, d * 0.35 + 0.015], &plain(b, 0.4));
    }

    /// Belts on posts, folded into a line.
    fn maze(&mut self, a: [f32; 3]) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (post, belt) = (self.c.metal, plain(a, 0.9));
        let rope = self.e < 5;
        let rows = (self.d / 1.2).round().max(1.0) as usize;
        let n = (self.w / 1.9).round().max(1.0) as usize;
        for r in 0..=rows {
            let z = -d + self.d * r as f32 / rows as f32;
            // each row leaves a gap at one end, by turns
            let (lo, hi) = if r == 0 || r == rows { (0, n) } else if r % 2 == 0 { (1, n) } else { (0, n - 1) };
            for i in lo..=hi {
                let x = -w + self.w * i as f32 / n as f32;
                self.k.turned(v3(x, 0.0, z), &[(0.0, 0.0), (0.16, 0.0), (0.16, 0.015), (0.03, 0.04), (0.027, 0.9), (0.036, 0.92), (0.036, 0.97), (0.0, 0.98)], 8, [1.0; 2], &post);
                if i < hi && !(r == 0 && i == n / 2 || r == rows && i == n - 1) {
                    let x2 = -w + self.w * (i + 1) as f32 / n as f32;
                    if rope {
                        let m = plain([0.4, 0.06, 0.08], 0.9);
                        let p: Vec<Vec3> = (0..=6).map(|t| { let t = t as f32 / 6.0; v3(x + (x2 - x) * t, 0.9 - 0.18 * (1.0 - (2.0 * t - 1.0).powi(2)), z) }).collect();
                        self.k.tube(&p, 0.018, 6, &m);
                    } else {
                        self.k.bx([x, 0.87, z - 0.002], [x2, 0.92, z + 0.002], &belt);
                    }
                }
            }
        }
    }

    /// X-ray machine with its roller tables on the left, the arch people walk through on the right; they come from +z.
    fn security(&mut self, year: i32) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (steel, grey, iron) = (plain([0.72, 0.73, 0.75], 0.35), plain([0.8, 0.8, 0.77], 0.5), self.c.iron);
        let x = -w + 0.75;
        // tables
        for (z0, z1) in [(-d, -1.3), (1.3, d)] {
            self.k.bx([x - 0.5, 0.72, z0], [x - 0.44, 0.84, z1], &steel);
            self.k.bx([x + 0.44, 0.72, z0], [x + 0.5, 0.84, z1], &steel);
            let n = ((z1 - z0) / 0.12) as usize;
            for i in 0..n {
                let z = z0 + (z1 - z0) * (i as f32 + 0.5) / n as f32;
                self.k.tube(&[v3(x - 0.44, 0.78, z), v3(x + 0.44, 0.78, z)], 0.026, 5, &steel);
            }
            for z in [z0 + 0.15, (z0 + z1) * 0.5, z1 - 0.15] {
                for q in [-0.46f32, 0.46] {
                    self.k.bx([x + q - 0.025, 0.0, z - 0.025], [x + q + 0.025, 0.72, z + 0.025], &iron);
                }
            }
            // trays
            let tray = plain([0.5, 0.52, 0.55], 0.6);
            for i in 0..2 {
                let z = z0 + (z1 - z0) * (0.3 + 0.4 * i as f32);
                self.k.bx([x - 0.3, 0.81, z - 0.22], [x + 0.3, 0.825, z + 0.22], &tray);
                for (p, q) in [([x - 0.3, 0.82, z - 0.22], [x - 0.285, 0.92, z + 0.22]), ([x + 0.285, 0.82, z - 0.22], [x + 0.3, 0.92, z + 0.22]), ([x - 0.3, 0.82, z - 0.22], [x + 0.3, 0.92, z - 0.205]), ([x - 0.3, 0.82, z + 0.205], [x + 0.3, 0.92, z + 0.22])] {
                    self.k.bx(p, q, &tray);
                }
                let c = self.c.cloth;
                self.k.soft([x - 0.2, 0.825, z - 0.14], [x + 0.12, 0.93, z + 0.12], 0.04, &c);
            }
        }
        // the machine: hood, tunnel mouths with lead curtains, console
        self.k.soft([x - 0.7, 0.05, -1.3], [x + 0.7, 1.6, 1.3], 0.06, &grey);
        for s in [-1.0f32, 1.0] {
            let z = s * 1.302;
            self.k.bx([x - 0.42, 0.8, z - 0.01], [x + 0.42, 1.4, z + 0.01], &iron);
            for i in 0..8 {
                let q = x - 0.4 + i as f32 * 0.1;
                self.k.bx([q + 0.004, 0.82, z - 0.02], [q + 0.096, 1.38, z + 0.02], &plain([0.1, 0.1, 0.11], 0.7));
            }
        }
        self.k.bx([x + 0.7, 0.95, -0.5], [x + 1.15, 1.0, 0.4], &iron);
        self.monitor(v3(x + 0.95, 1.02, -0.05), 0.5, 0.34, [0.75, 0.6, 0.35]);
        // walk-through: a metal detector, later a scanner to stand in
        let ax = w - 0.85;
        if year < 2010 {
            for s in [-0.5f32, 0.5] {
                self.k.soft([ax + s - 0.07, 0.0, -0.3], [ax + s + 0.07, 2.1, 0.3], 0.02, &grey);
            }
            self.k.soft([ax - 0.57, 2.1, -0.3], [ax + 0.57, 2.3, 0.3], 0.02, &grey);
            self.k.bx([ax - 0.12, 2.16, 0.3], [ax + 0.12, 2.24, 0.31], &glow([0.2, 0.9, 0.3], 10));
        } else {
            for s in [-1.0f32, 1.0] {
                let c = v3(ax, 0.0, 0.0);
                let p: Vec<Vec3> = (0..=5).map(|i| { let t = (i as f32 / 5.0 - 0.5) * 1.5; c + v3(s * t.cos() * 0.62, 0.0, t.sin() * 0.62) }).collect();
                for q in p.windows(2) {
                    let n = v3(q[1].z - q[0].z, 0.0, q[0].x - q[1].x).normalize_or(Vec3::X);
                    self.k.beam(q[0] + Vec3::Y * 1.12, q[1] + Vec3::Y * 1.12, n, 2.2, 0.03, &plain([0.55, 0.66, 0.72], 0.15));
                }
            }
            self.k.prism(v3(ax, 0.0, 0.0), 0.72, 0.0, 0.03, 20, &iron, true);
            self.k.prism(v3(ax, 0.0, 0.0), 0.72, 2.2, 2.35, 20, &grey, true);
        }
        // the panel between lanes
        self.k.bx([w - 0.05, 0.0, -d * 0.5], [w, 1.3, d * 0.5], &plain([0.62, 0.66, 0.7], 0.3));
    }

    fn passport_booth(&mut self, text: &str) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (body, iron) = (if self.e < 5 { self.c.wood } else { plain([0.3, 0.34, 0.4], 0.4) }, self.c.iron);
        let g = clear_glass();
        self.k.soft([-w, 0.0, -d], [w, 1.0, d], 0.03, &body);
        self.k.soft([-w - 0.03, 1.0, -d - 0.03], [w + 0.03, 1.05, d + 0.12], 0.015, &iron);
        for (x, z) in [(-w, -d), (w, -d), (w, d), (-w, d)] {
            self.k.bx([x - 0.025, 1.05, z - 0.025], [x + 0.025, h - 0.45, z + 0.025], &iron);
        }
        self.k.bx([-w, 1.05, d - 0.004], [w, h - 0.5, d + 0.004], &g);
        self.k.bx([-w - 0.004, 1.05, -d], [-w + 0.004, h - 0.5, d], &g);
        self.k.bx([w - 0.004, 1.05, -d], [w + 0.004, h - 0.5, d], &g);
        self.monitor(v3(-w * 0.4, 1.05, 0.0), 0.4, 0.26, [0.3, 0.45, 0.6]);
        // the board over it
        self.k.bx([-w - 0.1, h - 0.45, -d - 0.05], [w + 0.1, h, d + 0.05], &body);
        let l: Vec<&str> = text.lines().collect();
        let ink = if self.e >= 5 { glow([0.98, 0.9, 0.4], 12) } else { plain([0.9, 0.86, 0.7], 0.5) };
        for s in [1.0f32, -1.0] {
            let r = Vec3::X * s;
            for (i, t) in l.iter().take(2).enumerate() {
                lettering::write(&mut self.k, v3(0.0, h - 0.2 - 0.17 * i as f32, s * (d + 0.055)), r, Vec3::Y, &Text::new(t, Face::Sans, if i == 0 { 0.12 } else { 0.08 }).fit(self.w), &ink);
            }
        }
    }

    // ------------------------------------------------------------ baggage

    /// An oval of overlapping plates with bags on it.
    fn carousel(&mut self, text: &str) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (steel, rubber) = (plain([0.68, 0.69, 0.71], 0.3), plain([0.06, 0.06, 0.065], 0.8));
        // the track runs round a stadium whose straight sides lie along z
        let r = (w - 0.75).max(0.5);
        let l = (d - w).max(0.0);
        let at = |t: f32, r: f32| -> (Vec3, Vec3) {
            let (s, arc) = (2.0 * l, PI * r);
            let len = 2.0 * s + 2.0 * arc;
            let q = t.rem_euclid(1.0) * len;
            if q < s {
                (v3(r, 0.0, -l + q), Vec3::X)
            } else if q < s + arc {
                let a = (q - s) / r;
                (v3(a.cos() * r, 0.0, l + a.sin() * r), v3(a.cos(), 0.0, a.sin()))
            } else if q < 2.0 * s + arc {
                (v3(-r, 0.0, l - (q - s - arc)), -Vec3::X)
            } else {
                let a = (q - 2.0 * s - arc) / r;
                (v3(-a.cos() * r, 0.0, -l - a.sin() * r), v3(-a.cos(), 0.0, -a.sin()))
            }
        };
        let len = 4.0 * l + 2.0 * PI * r;
        let n = (len / 0.55).round() as usize;
        for i in 0..n {
            let (p, o) = at(i as f32 / n as f32, r);
            let (q, o2) = at((i as f32 + 1.06) / n as f32, r);
            let up = v3(0.0, 0.004 + 0.012 * (i % 2) as f32, 0.0);
            let y = Vec3::Y * 0.4 + up;
            // sloped plates, lower at the outer edge
            let (a, b) = (p + o * 0.5 + y - Vec3::Y * 0.12, q + o2 * 0.5 + y - Vec3::Y * 0.12);
            let (c, e) = (q - o2 * 0.5 + y + Vec3::Y * 0.12, p - o * 0.5 + y + Vec3::Y * 0.12);
            self.k.quad_uv([a, b, c, e], [[0.0; 2]; 4], (Vec3::Y + o * 0.25).normalize(), &rubber, [1.0, 1.0, 0.8, 0.8]);
            // the skirt outside
            let (s0, s1) = (p + o * 0.68, q + o2 * 0.68);
            self.k.quad_uv([s0, s1, s1 + Vec3::Y * 0.42, s0 + Vec3::Y * 0.42], [[0.0; 2]; 4], o, &steel, [0.7, 0.7, 1.0, 1.0]);
            self.k.quad_uv([s0 + Vec3::Y * 0.42, s1 + Vec3::Y * 0.42, b, a], [[0.0; 2]; 4], Vec3::Y, &steel, [1.0; 4]);
        }
        let bags = (len / 2.6) as usize;
        for i in 0..bags {
            if self.r.chance(0.6) {
                let t = (i as f32 + self.r.range([0.1, 0.7])) / bags as f32;
                let (p, o) = at(t, r);
                let n = self.r.int(0, 5) as usize;
                let b = self.apart(|f| f.suitcase(Vec3::ZERO, n));
                let q = glam::Quat::from_rotation_arc(Vec3::Y, (Vec3::Y + o * 0.24).normalize()) * glam::Quat::from_rotation_y(o.x.atan2(o.z) + self.r.range([-0.5, 0.5]));
                self.k.place_q(&b, p + Vec3::Y * 0.42, q);
            }
        }
        // the island in the middle carries the number
        let (iw, id) = ((r - 0.62).max(0.15), l + (r - 0.62).max(0.15) * 0.6);
        self.k.soft([-iw, 0.0, -id], [iw, 0.62, id], 0.05, &steel);
        let lit = [glow([0.98, 0.8, 0.12], 7), plain([0.05, 0.05, 0.05], 0.6)];
        self.k.bx([-0.06, 0.6, -0.06], [0.06, h - 0.9, 0.06], &steel);
        self.k.bx([-0.12, h - 0.95, -0.7], [0.12, h, 0.7], &lit[1]);
        for s in [-1.0f32, 1.0] {
            self.k.bx([s * 0.12 - 0.005, h - 0.92, -0.67], [s * 0.12 + 0.005, h - 0.03, 0.67], &lit[0]);
            let mut ls = text.lines();
            lettering::write(&mut self.k, v3(s * 0.128, h - 0.6, 0.0), Vec3::NEG_Z * s, Vec3::Y, &Text::new(ls.next().unwrap_or("1"), Face::Sans, 0.46).fit(1.2), &lit[1]);
            lettering::write(&mut self.k, v3(s * 0.128, h - 0.83, 0.0), Vec3::NEG_Z * s, Vec3::Y, &Text::new(ls.next().unwrap_or(""), Face::Sans, 0.13).fit(1.2), &lit[1]);
        }
    }

    /// A belt along x at working height.
    fn conveyor(&mut self, bags: bool) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (steel, rubber, yellow) = (plain([0.6, 0.62, 0.64], 0.4), plain([0.06, 0.06, 0.065], 0.85), plain([0.85, 0.62, 0.08], 0.5));
        self.k.bx([-w, h - 0.2, -d + 0.05], [w, h - 0.06, d - 0.05], &rubber);
        for z in [-d, d - 0.05] {
            self.k.bx([-w, h - 0.26, z], [w, h, z + 0.05], &steel);
        }
        self.k.bx([-w, h - 0.12, d], [w, h - 0.07, d + 0.004], &yellow);
        let n = (self.w / 2.4).ceil() as usize;
        for i in 0..=n {
            let x = (-w + self.w * i as f32 / n as f32).clamp(-w + 0.05, w - 0.05);
            for z in [-d + 0.05, d - 0.05] {
                self.k.bx([x - 0.04, 0.0, z - 0.04], [x + 0.04, h - 0.2, z + 0.04], &steel);
            }
        }
        if bags {
            for i in 0..(self.w / 1.7) as usize {
                if self.r.chance(0.55) {
                    let n = self.r.int(0, 5) as usize;
                    self.suitcase(v3(-w + 0.9 + i as f32 * 1.7, h - 0.06, 0.0), n);
                }
            }
        }
    }

    fn baggage_counter(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (wd, dark, metal) = (self.c.wood, self.c.dark, self.c.metal);
        self.k.bx([-w, 0.0, -d + 0.06], [w, h - 0.06, d - 0.06], &wd);
        self.k.bx([-w, h - 0.06, -d], [w, h, d], &dark);
        self.k.bx([-w, h, -d], [w, h + 0.004, d], &metal);
        for i in 0..(self.w / 0.9) as usize {
            if self.r.chance(0.6) {
                let n = [3, 3, 1, 0][self.r.int(0, 3) as usize];
                self.suitcase(v3(-w + 0.5 + i as f32 * 0.9, h, 0.0), n);
            }
        }
    }

    /// A dolly with a tarpaulin roof, loaded.
    fn cart(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, self.h);
        let (steel, tarp, tyre) = (plain([0.55, 0.57, 0.6], 0.5), plain([0.16, 0.24, 0.36], 0.9), plain([0.05, 0.05, 0.05], 0.9));
        self.k.bx([-w, 0.4, -d], [w, 0.48, d], &steel);
        for (x, z) in [(-w + 0.3, -d), (w - 0.3, -d), (w - 0.3, d - 0.12), (-w + 0.3, d - 0.12)] {
            let from = self.k.m.vertices.len();
            self.k.prism(Vec3::ZERO, 0.2, 0.0, 0.12, 14, &tyre, true);
            let q = glam::Mat3::from_rotation_x(FRAC_PI_2);
            super::sitekit::shift(&mut self.k, from, q, v3(x, 0.2, z));
        }
        for x in [-w, w - 0.05] {
            for z in [-d, d - 0.05] {
                self.k.bx([x, 0.48, z], [x + 0.05, h - 0.06, z + 0.05], &steel);
            }
        }
        self.k.bx([-w - 0.03, h - 0.06, -d - 0.03], [w + 0.03, h, d + 0.03], &tarp);
        self.k.bx([-w, 0.48, -d - 0.01], [w, h - 0.06, -d], &tarp);
        for i in 0..((self.w - 0.3) / 0.75) as usize {
            for j in 0..2 {
                let n = self.r.int(0, 5) as usize;
                if self.r.chance(0.8) {
                    self.suitcase(v3(-w + 0.5 + i as f32 * 0.75, 0.48 + j as f32 * 0.27, 0.05), n);
                }
            }
        }
    }

    fn trolleys(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let m = self.c.metal;
        let red = plain([0.6, 0.1, 0.1], 0.5);
        let n = ((self.w - 0.7) / 0.28) as usize;
        for i in 0..n {
            let x = -w + 0.05 + i as f32 * 0.28;
            for z in [-d + 0.05, d - 0.05] {
                self.k.tube(&[v3(x + 0.85, 0.14, z * 0.8), v3(x + 0.1, 0.17, z), v3(x, 0.98, z)], 0.014, 5, &m);
            }
            self.k.tube(&[v3(x, 0.98, -d + 0.05), v3(x, 0.98, d - 0.05)], 0.02, 6, &red);
            self.k.tube(&[v3(x + 0.05, 0.6, -d + 0.05), v3(x + 0.05, 0.6, d - 0.05)], 0.01, 5, &m);
        }
    }

    // ------------------------------------------------------------ waiting

    /// Seats on a beam, back to back when it is deep enough.
    fn seats(&mut self, year: i32) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        if year < 1950 {
            // slatted hall benches
            let (wd, iron) = (self.c.wood, self.c.iron);
            let sides: &[f32] = if self.d > 1.0 { &[1.0, -1.0] } else { &[1.0] };
            for s in sides {
                let z = |q: f32| if self.d > 1.0 { s * q } else { q - d };
                for i in 0..5 {
                    let q = 0.1 + i as f32 * 0.085;
                    let (a, b) = (z(q), z(q + 0.065));
                    self.k.bx([-w, 0.42, a.min(b)], [w, 0.45, a.max(b)], &wd);
                }
                for i in 0..4 {
                    let q = 0.03 + (4 - i) as f32 * 0.012;
                    let (a, b) = (z(q), z(q + 0.025));
                    self.k.bx([-w, 0.52 + i as f32 * 0.1, a.min(b)], [w, 0.595 + i as f32 * 0.1, a.max(b)], &wd);
                }
                for i in 0..=(self.w / 1.4) as usize {
                    let x = (-w + 0.06 + i as f32 * 1.4).min(w - 0.06);
                    let (a, b) = (z(0.08), z(0.5));
                    self.k.bx([x - 0.02, 0.0, a - 0.02], [x + 0.02, 0.92, a + 0.02], &iron);
                    self.k.bx([x - 0.02, 0.0, b - 0.02], [x + 0.02, 0.42, b + 0.02], &iron);
                }
            }
            return;
        }
        let (steel, iron) = (self.c.metal, self.c.iron);
        let pad = if year < 1985 { plain([[0.72, 0.32, 0.1], [0.16, 0.34, 0.42], [0.45, 0.42, 0.16]][self.r.int(0, 2) as usize], 0.7) } else { plain([[0.09, 0.1, 0.12], [0.12, 0.2, 0.32], [0.24, 0.24, 0.26]][self.r.int(0, 2) as usize], 0.6) };
        let n = (self.w / 0.58).floor().max(1.0) as usize;
        let p = self.w / n as f32;
        let both = self.d > 1.0;
        for s in if both { vec![1.0f32, -1.0] } else { vec![1.0] } {
            let base = if both { 0.06 } else { -d };
            let z = |q: f32| s * (base + q);
            let span = |a: f32, b: f32| (z(a).min(z(b)), z(a).max(z(b)));
            for i in 0..n {
                let (a, b) = (-w + p * i as f32 + 0.03, -w + p * (i + 1) as f32 - 0.03);
                let (z0, z1) = span(0.08, 0.56);
                self.k.soft([a, 0.4, z0], [b, 0.47, z1], 0.03, &pad);
                let (z0, z1) = span(0.0, 0.07);
                self.k.soft([a, 0.5, z0], [b, 0.92, z1], 0.03, &pad);
                // power sockets between seats these days
                let (z0, z1) = span(0.12, 0.5);
                self.k.bx([a - 0.045, 0.62, z0], [a - 0.015, 0.65, z1], &iron);
                self.k.bx([a - 0.04, 0.4, z0 * 0.7 + z1 * 0.3 - 0.015], [a - 0.02, 0.62, z0 * 0.7 + z1 * 0.3 + 0.015], &steel);
            }
        }
        let zc = if both { 0.0 } else { -d + 0.3 };
        self.k.bx([-w, 0.32, zc - 0.04], [w, 0.38, zc + 0.04], &steel);
        for i in 0..=(self.w / 1.8).round() as usize {
            let x = -w + 0.15 + (self.w - 0.3) * i as f32 / (self.w / 1.8).round().max(1.0);
            self.k.bx([x - 0.03, 0.03, zc - 0.03], [x + 0.03, 0.34, zc + 0.03], &steel);
            self.k.bx([x - 0.03, 0.0, (zc - 0.4).max(-d)], [x + 0.03, 0.035, (zc + 0.4).min(d)], &steel);
        }
    }

    // ------------------------------------------------------------ boards and signs

    /// Departures: chalk, split flaps, tubes or a wall of light, by the year. First line of the text is the heading.
    fn board_of_flights(&mut self, text: &str, year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (iron, wd) = (self.c.iron, self.c.wood);
        let l: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        let rows = l.len().max(2) as f32;
        let (frame, ground, head, ink, face) = match year {
            ..=1945 => (wd, plain([0.06, 0.08, 0.07], 0.95), plain([0.9, 0.88, 0.8], 0.9), plain([0.86, 0.86, 0.82], 0.95), Face::Condensed),
            1946..=1999 => (iron, plain([0.02, 0.02, 0.022], 0.5), plain([0.95, 0.8, 0.15], 0.5), plain([0.93, 0.92, 0.86], 0.6), Face::Sans),
            _ => (iron, glow([0.01, 0.025, 0.06], 4), glow([0.98, 0.82, 0.2], 16), glow([0.92, 0.95, 1.0], 13), Face::Sans),
        };
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.02], &frame);
        self.k.bx([-w + 0.05, 0.05, d - 0.02], [w - 0.05, h - 0.05, d - 0.01], &ground);
        let rh = (h - 0.14) / rows;
        let cols = l.iter().skip(1).map(|r| r.len()).max().unwrap_or(1);
        // time, flight, to, gate, remarks
        let wide: &[f32] = match cols { 5 => &[0.1, 0.15, 0.4, 0.11, 0.24], 4 => &[0.13, 0.19, 0.5, 0.18], 3 => &[0.18, 0.55, 0.27], _ => &[1.0] };
        let flap = (1955..=1999).contains(&year);
        for (i, r) in l.iter().enumerate() {
            let y = h - 0.07 - rh * (i as f32 + 1.0);
            if i == 0 {
                self.say(r[0], v3(-w + 0.12, y + rh * 0.22, d - 0.004), rh * 0.62, self.w * 0.9, face, Align::Left, &head);
                continue;
            }
            let mut x = -w + 0.12;
            let total = self.w - 0.24;
            for (j, t) in r.iter().enumerate() {
                let cw = total * wide.get(j).copied().unwrap_or(0.2);
                if flap {
                    // the leaves they are printed on
                    let n = (cw / (rh * 0.62)).floor().max(1.0) as usize;
                    for q in 0..n {
                        let a = x + cw * q as f32 / n as f32;
                        self.k.bx([a, y + rh * 0.08, d - 0.01], [a + cw / n as f32 - 0.012, y + rh * 0.9, d - 0.006], &plain([0.07, 0.07, 0.075], 0.5));
                    }
                }
                let m = if j == 4 && year >= 2000 && (t.contains("DELAY") || t.contains("LAST")) { glow([1.0, 0.45, 0.12], 16) } else if j == 4 && year >= 2000 { glow([0.45, 0.95, 0.5], 12) } else { ink };
                self.say(t, v3(x + 0.01, y + rh * 0.24, d - 0.003), rh * 0.52, cw * 0.94, face, Align::Left, &m);
                x += cw;
            }
        }
    }

    /// A sign hung from the ceiling, written on both sides. A line may begin with < > ^ v for an arrow.
    fn hung(&mut self, text: &str, a: [f32; 3], b: [f32; 3], year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (iron, lit) = (self.c.iron, year >= 1965);
        // half its height is the rods it hangs by
        let p = h * 0.55;
        for x in [-w * 0.8, w * 0.8] {
            self.k.tube(&[v3(x, p, 0.0), v3(x, h, 0.0)], 0.012, 5, &iron);
        }
        self.k.bx([-w, 0.0, -d], [w, p, d], &iron);
        let (ground, ink) = if lit { (glow(a, 7), if b.iter().sum::<f32>() < 0.6 { plain(b, 0.8) } else { glow(b, 18) }) } else { (plain(a, 0.6), plain(b, 0.6)) };
        let l: Vec<&str> = text.lines().collect();
        let n = l.len().max(1) as f32;
        let face = if year < 1950 { Face::Condensed } else { Face::Sans };
        for s in [1.0f32, -1.0] {
            let z = s * (d + 0.004);
            self.k.bx([-w + 0.02, 0.02, z.min(s * d)], [w - 0.02, p - 0.02, z.max(s * d)], &ground);
            let r = Vec3::X * s;
            for (i, t) in l.iter().enumerate() {
                let (cy, lh) = (p * (n - i as f32 - 0.5) / n, p / n);
                let (arrow, t) = match t.chars().next() { Some(c @ ('<' | '>' | '^' | 'v')) if t.len() > 1 && !t[1..].starts_with(|c: char| c.is_alphanumeric()) => (Some(c), t[1..].trim()), _ => (None, *t) };
                let zz = z + s * 0.004;
                if let Some(c) = arrow {
                    // seen from behind the way is the other way round
                    let c = match (c, s < 0.0) { ('<', true) => '>', ('>', true) => '<', (c, _) => c };
                    let dir = match c { '<' => -r, '>' => r, 'v' => -Vec3::Y, _ => Vec3::Y };
                    let o = v3(0.0, cy, zz) - r * (w - lh * 0.55);
                    let q = lh * 0.27;
                    let n = Vec3::Z * s;
                    let side = dir.cross(n);
                    self.k.beam(o - dir * q, o + dir * q * 0.8, n, lh * 0.09, 0.004, &ink);
                    for k in [-1.0f32, 1.0] {
                        self.k.beam(o + dir * q, o + dir * q * 0.15 + side * k * q * 0.8, n, lh * 0.09, 0.004, &ink);
                    }
                }
                let (o, al, room) = if arrow.is_some() { (v3(0.0, cy - lh * 0.2, zz) - r * (w - lh * 1.05), Align::Left, self.w - lh * 1.4) } else { (v3(0.0, cy - lh * 0.2, zz), Align::Centre, self.w * 0.9) };
                lettering::write(&mut self.k, o, r, Vec3::Y, &Text::new(t, face, lh * 0.42).fit(room).align(al), &ink);
            }
        }
    }

    /// A board on the wall: over a shop front, or with a room's name.
    fn fascia(&mut self, text: &str, a: [f32; 3], b: [f32; 3], year: i32, shop: bool) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let lit = year >= 1965 && shop;
        self.k.bx([-w, 0.0, -d], [w, h, d], &plain(a, 0.45));
        self.k.bx([-w, 0.0, d], [w, h * 0.06, d + 0.01], &plain(b, 0.5));
        let face = lettering::face_for(year, "", if shop { "shop" } else { "wayfinding" }, a[0].to_bits() as u64);
        let ink = if lit { glow(b, 20) } else { plain(b, 0.5) };
        let t = Text::new(text, face, h * 0.46).fit(self.w * 0.9);
        lettering::write(&mut self.k, v3(0.0, h * 0.3, d + 0.004), Vec3::X, Vec3::Y, &if shop { t.raised(0.03) } else { t }, &ink);
    }

    fn advert(&mut self, text: &str, a: [f32; 3], b: [f32; 3], year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let iron = self.c.iron;
        self.k.bx([-w, 0.0, -d], [w, h, d], &iron);
        let m = |c: [f32; 3], l: u32| if year >= 1965 { glow(c, l) } else { plain(c, 0.8) };
        let l: Vec<&str> = text.lines().collect();
        for s in [1.0f32, -1.0] {
            let z = |q: f32| s * (d + q);
            let bx = |k: &mut Kb, x0: f32, y0: f32, x1: f32, y1: f32, q: f32, m: &Mat| k.bx([x0, y0, z(q).min(z(0.0))], [x1, y1, z(q).max(z(0.0))], m);
            // a sky, hills and a sun behind the words
            let (y0, y1) = (h * 0.12, h - 0.05);
            let sky = [a[0] * 0.5 + 0.35, a[1] * 0.5 + 0.38, a[2] * 0.5 + 0.42];
            bx(&mut self.k, -w + 0.05, y0, w - 0.05, y1, 0.004, &m(sky, 8));
            for i in 0..5 {
                let x = -w + 0.05 + (self.w - 0.1) * i as f32 / 5.0;
                let q = self.r.range([0.12, 0.34]);
                bx(&mut self.k, x, y0, x + (self.w - 0.1) / 5.0, y0 + (y1 - y0) * q, 0.006, &m(a.map(|c| c * (0.55 + 0.1 * i as f32)), 7));
            }
            let r = Vec3::X * s;
            lettering::write(&mut self.k, v3(0.0, y1 - h * 0.17, z(0.012)), r, Vec3::Y, &Text::new(l.first().unwrap_or(&""), lettering::face_for(year, "", "airline", 3), h * 0.075).fit(self.w * 0.84), &m(b, 20));
            lettering::write(&mut self.k, v3(0.0, y1 - h * 0.25, z(0.012)), r, Vec3::Y, &Text::new(l.get(1).unwrap_or(&""), Face::Sans, h * 0.032).fit(self.w * 0.84), &m(b, 18));
        }
    }

    fn kiosk(&mut self, text: &str, a: [f32; 3], b: [f32; 3], year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (iron, metal, wd) = (self.c.iron, self.c.metal, self.c.wood);
        let body = if year < 1990 { wd } else { plain([0.92, 0.91, 0.88], 0.4) };
        let g = clear_glass();
        // counters on all four sides, staff inside
        for (p, q) in [([-w, 0.0, d - 0.6], [w, 1.0, d]), ([-w, 0.0, -d], [w, 1.0, -d + 0.6]), ([-w, 0.0, -d + 0.6], [-w + 0.6, 1.0, d - 0.6])] {
            self.k.bx(p, q, &body);
            self.k.soft([p[0] - 0.02, 1.0, p[2] - 0.02], [q[0] + 0.02, 1.04, q[2] + 0.02], 0.012, &iron);
        }
        for s in [1.0f32, -1.0] {
            let z = s * d;
            self.k.bx([-w + 0.04, 0.2, z - 0.006], [w - 0.04, 0.9, z + 0.006], &plain(a, 0.45));
        }
        // a glass case with things in it, the till, the machine
        self.k.bx([-w + 0.1, 1.04, d - 0.5], [w * 0.2, 1.42, d - 0.06], &g);
        self.k.bx([-w + 0.1, 1.42, d - 0.5], [w * 0.2, 1.45, d - 0.06], &metal);
        for i in 0..((self.w * 0.55) / 0.2) as usize {
            let x = -w + 0.22 + i as f32 * 0.2;
            let c = [[0.72, 0.48, 0.24], [0.5, 0.28, 0.14], [0.85, 0.72, 0.5], [0.6, 0.16, 0.14]][self.r.int(0, 3) as usize];
            self.k.turned(v3(x, 1.045, d - 0.27), &[(0.06, 0.0), (0.075, 0.03), (0.05, 0.07), (0.0, 0.085)], 9, [1.0; 2], &plain(c, 0.8));
        }
        self.k.bx([w * 0.55, 1.04, d - 0.42], [w * 0.55 + 0.34, 1.12, d - 0.1], &iron);
        self.monitor(v3(w * 0.55 + 0.17, 1.12, d - 0.32), 0.32, 0.22, [0.6, 0.7, 0.8]);
        self.k.soft([-w * 0.5, 1.04, -d + 0.1], [w * 0.2, 1.5, -d + 0.52], 0.03, &metal);
        for i in 0..5 {
            self.k.turned(v3(w * 0.4 + i as f32 * 0.09, 1.04, -d + 0.3), &[(0.03, 0.0), (0.04, 0.12), (0.0, 0.125)], 9, [1.0; 2], &self.c.linen.clone());
        }
        // canopy on posts with the name on every side
        for (x, z) in [(-w + 0.05, -d + 0.05), (w - 0.05, -d + 0.05), (w - 0.05, d - 0.05), (-w + 0.05, d - 0.05)] {
            self.k.bx([x - 0.04, 1.0, z - 0.04], [x + 0.04, h - 0.45, z + 0.04], &iron);
        }
        self.k.bx([-w, h - 0.45, -d], [w, h, d], &plain(a, 0.45));
        self.k.bx([-w + 0.3, h - 0.47, -d + 0.3], [w - 0.3, h - 0.45, d - 0.3], &glow([1.0, 0.92, 0.78], 22));
        let ink = if year >= 1965 { glow(b, 20) } else { plain(b, 0.5) };
        let face = lettering::face_for(year, "", "cafe", a[1].to_bits() as u64);
        for (o, r, wide) in [(v3(0.0, h - 0.31, d + 0.004), Vec3::X, self.w), (v3(0.0, h - 0.31, -d - 0.004), -Vec3::X, self.w), (v3(w + 0.004, h - 0.31, 0.0), -Vec3::Z, self.d), (v3(-w - 0.004, h - 0.31, 0.0), Vec3::Z, self.d)] {
            lettering::write(&mut self.k, o, r, Vec3::Y, &Text::new(text, face, 0.2).fit(wide * 0.86), &ink);
        }
    }

    // ------------------------------------------------------------ the hall itself

    fn column(&mut self, year: i32) {
        let (r, h) = (self.w * 0.5, self.h);
        if year < 1950 {
            // square, fluted at the corners, a stepped head
            let m = dressed_stone([0.82, 0.79, 0.72]);
            self.k.soft([-r, 0.0, -r], [r, 0.3, r], 0.02, &m);
            self.k.soft([-r * 0.8, 0.3, -r * 0.8], [r * 0.8, h - 0.35, r * 0.8], 0.04, &m);
            for (i, q) in [0.86f32, 0.93, 1.0].into_iter().enumerate() {
                self.k.bx([-r * q, h - 0.35 + i as f32 * 0.117, -r * q], [r * q, h - 0.234 + i as f32 * 0.117, r * q], &m);
            }
        } else {
            let m = if year < 1990 { Mat::new(M_CONCRETE, [0.72, 0.71, 0.68]) } else { plain([0.86, 0.87, 0.88], 0.35) };
            let steel = self.c.metal;
            self.k.prism(Vec3::ZERO, r * 0.86, 0.0, h, 20, &m, false);
            self.k.prism(Vec3::ZERO, r, 0.0, 0.32, 20, &steel, true);
            self.k.prism(Vec3::ZERO, r * 0.93, h - 0.08, h, 20, &steel, true);
        }
    }

    fn clock(&mut self) {
        let (r, z) = (self.w * 0.5, self.d * 0.5);
        let (iron, white) = (self.c.iron, plain([0.95, 0.94, 0.9], 0.5));
        let from = self.k.m.vertices.len();
        self.k.prism(Vec3::ZERO, r, -z, z * 0.7, 28, &iron, true);
        self.k.prism(Vec3::ZERO, r * 0.92, z * 0.7, z * 0.75, 28, &white, true);
        super::sitekit::shift(&mut self.k, from, glam::Mat3::from_rotation_x(FRAC_PI_2), v3(0.0, r, 0.0));
        let face = z * 0.75 + 0.004;
        for i in 0..12 {
            let a = i as f32 / 12.0 * PI * 2.0;
            let o = v3(a.sin(), a.cos(), 0.0);
            self.k.beam(v3(0.0, r, face) + o * r * if i % 3 == 0 { 0.7 } else { 0.78 }, v3(0.0, r, face) + o * r * 0.86, Vec3::Z, r * if i % 3 == 0 { 0.07 } else { 0.035 }, 0.004, &iron);
        }
        for (a, l, t) in [(5.2f32, 0.48, 0.075), (0.9, 0.74, 0.05)] {
            self.k.beam(v3(0.0, r, face + 0.004), v3(a.sin() * l * r, r + a.cos() * l * r, face + 0.004), Vec3::Z, t * r, 0.005, &iron);
        }
    }

    /// The routes flown from here, on a painted map.
    fn route_map(&mut self) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (wd, sea) = (self.c.wood, plain([0.55, 0.68, 0.7], 0.8));
        self.k.bx([-w, 0.0, -d], [w, h, d - 0.01], &wd);
        self.k.bx([-w + 0.05, 0.05, d - 0.01], [w - 0.05, h - 0.05, d - 0.005], &sea);
        let land = plain([0.8, 0.74, 0.55], 0.85);
        for i in 0..14 {
            let (x, y) = (self.r.range([-w * 0.8, w * 0.8]), self.r.range([h * 0.2, h * 0.8]));
            let (a, b) = (self.r.range([0.08, 0.26]) * self.w, self.r.range([0.06, 0.16]) * h);
            let z = d - 0.004 + i as f32 * 0.0001;
            self.k.bx([(x - a * 0.5).max(-w + 0.05), (y - b * 0.5).max(0.05), d - 0.005], [(x + a * 0.5).min(w - 0.05), (y + b * 0.5).min(h - 0.05), z], &land);
        }
        let red = plain([0.68, 0.12, 0.1], 0.7);
        let home = v3(self.r.range([-0.2, 0.2]) * w, h * 0.5, d);
        for _ in 0..7 {
            let p = v3(self.r.range([-w * 0.85, w * 0.85]), self.r.range([h * 0.15, h * 0.85]), d);
            self.k.beam(home, p, Vec3::Z, 0.012, 0.003, &red);
            self.k.bx([p.x - 0.02, p.y - 0.02, d - 0.002], [p.x + 0.02, p.y + 0.02, d + 0.004], &red);
        }
    }

    fn scale(&mut self) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let (iron, metal) = (self.c.iron, self.c.metal);
        self.k.soft([-w, 0.0, -d], [w, 0.12, d], 0.02, &iron);
        self.k.bx([-w + 0.04, 0.12, -d + 0.2], [w - 0.04, 0.135, d - 0.04], &metal);
        self.k.bx([-0.06, 0.1, -d + 0.02], [0.06, h - 0.4, -d + 0.14], &iron);
        let from = self.k.m.vertices.len();
        self.k.prism(Vec3::ZERO, 0.24, -0.06, 0.05, 22, &metal, true);
        self.k.prism(Vec3::ZERO, 0.21, 0.05, 0.055, 22, &plain([0.94, 0.93, 0.88], 0.5), true);
        super::sitekit::shift(&mut self.k, from, glam::Mat3::from_rotation_x(FRAC_PI_2), v3(0.0, h - 0.24, -d + 0.1));
        self.k.beam(v3(0.0, h - 0.24, -d + 0.16), v3(0.1, h - 0.1, -d + 0.16), Vec3::Z, 0.012, 0.004, &iron);
    }

    fn bins(&mut self, year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let steel = self.c.metal;
        if year < 1990 {
            let g = plain([0.2, 0.28, 0.22], 0.5);
            self.k.turned(Vec3::ZERO, &[(0.0, 0.0), (d * 0.8, 0.0), (d, h), (d * 0.9, h), (d * 0.86, h * 0.9), (0.0, h * 0.88)], 14, [1.0; 2], &g);
            return;
        }
        for (i, c) in [[0.18, 0.18, 0.2], [0.1, 0.32, 0.55], [0.16, 0.45, 0.24]].into_iter().enumerate() {
            let (a, b) = (-w + self.w * i as f32 / 3.0 + 0.01, -w + self.w * (i + 1) as f32 / 3.0 - 0.01);
            self.k.soft([a, 0.02, -d], [b, h, d], 0.02, &steel);
            self.k.bx([a + 0.03, h * 0.72, d], [b - 0.03, h * 0.94, d + 0.006], &plain(c, 0.5));
            self.k.bx([a + 0.06, h * 0.78, d + 0.004], [b - 0.06, h * 0.88, d + 0.009], &self.c.iron.clone());
        }
    }

    fn vending(&mut self, a: [f32; 3]) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let iron = self.c.iron;
        self.k.soft([-w, 0.03, -d], [w, h, d - 0.02], 0.03, &plain(a, 0.4));
        let x1 = w - 0.24;
        self.k.bx([-w + 0.05, 0.42, d - 0.02], [x1, h - 0.1, d - 0.012], &glow([0.75, 0.78, 0.8], 5));
        for j in 0..5 {
            let y = 0.48 + j as f32 * (h - 0.65) / 5.0;
            for i in 0..6 {
                let x = -w + 0.1 + (x1 + w - 0.15) * i as f32 / 6.0;
                let c = [[0.75, 0.12, 0.1], [0.12, 0.35, 0.65], [0.9, 0.7, 0.15], [0.2, 0.5, 0.25], [0.85, 0.85, 0.85]][self.r.int(0, 4) as usize];
                self.k.bx([x, y, d - 0.012], [x + 0.075, y + 0.17, d - 0.002], &plain(c, 0.4));
            }
            self.k.bx([-w + 0.05, y - 0.02, d - 0.012], [x1, y - 0.005, d], &iron);
        }
        self.k.bx([-w + 0.08, 0.12, d - 0.02], [x1 - 0.03, 0.34, d - 0.005], &iron);
        self.k.bx([x1 + 0.05, 1.05, d - 0.02], [w - 0.05, 1.4, d], &iron);
        self.k.bx([x1 + 0.07, 1.28, d], [w - 0.07, 1.37, d + 0.003], &glow([0.2, 0.8, 0.5], 8));
    }

    fn phones(&mut self, year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let n = (self.w / 0.9).round().max(1.0) as usize;
        let (iron, metal) = (self.c.iron, self.c.metal);
        let wall = if year < 1960 { self.c.dark } else { plain([0.7, 0.71, 0.72], 0.35) };
        let foot = if year < 1960 { 0.0 } else { 0.75 };
        for i in 0..=n {
            let x = -w + self.w * i as f32 / n as f32;
            self.k.bx([(x - 0.025).max(-w), foot, -d], [(x + 0.025).min(w), h, d], &wall);
        }
        self.k.bx([-w, foot, -d], [w, h, -d + 0.04], &wall);
        self.k.bx([-w, h - 0.12, -d], [w, h, d], &wall);
        for i in 0..n {
            let x = -w + self.w * (i as f32 + 0.5) / n as f32;
            self.k.soft([x - 0.13, 1.1, -d + 0.04], [x + 0.13, 1.6, -d + 0.2], 0.02, &iron);
            self.k.bx([x - 0.04, 1.3, -d + 0.2], [x + 0.08, 1.42, -d + 0.205], &metal);
            self.k.tube(&[v3(x - 0.18, 1.28, -d + 0.16), v3(x - 0.18, 1.5, -d + 0.16)], 0.025, 7, &iron);
            self.k.bx([x - 0.38, 0.9, -d + 0.04], [x + 0.38, 0.93, d - 0.08], &wall);
        }
    }

    fn walkway(&mut self) {
        let (w, d) = (self.w * 0.5, self.d * 0.5);
        let (steel, rubber, g) = (self.c.metal, plain([0.06, 0.06, 0.065], 0.8), clear_glass());
        self.k.bx([-w, 0.0, -d], [w, 0.03, d], &steel);
        let n = (self.d / 0.4) as usize;
        for i in 0..n {
            let z = -d + 0.6 + (self.d - 1.2) * i as f32 / n as f32;
            self.k.bx([-w + 0.24, 0.03, z], [w - 0.24, 0.05, z + (self.d - 1.2) / n as f32 - 0.02], &rubber);
        }
        for x in [-w + 0.1, w - 0.1] {
            self.k.bx([x - 0.1, 0.0, -d], [x + 0.1, 0.2, d], &steel);
            self.k.bx([x - 0.006, 0.2, -d + 0.2], [x + 0.006, 0.9, d - 0.2], &g);
            self.k.soft([x - 0.045, 0.9, -d], [x + 0.045, 0.98, d], 0.02, &rubber);
            self.k.bx([x - 0.1, 0.2, -d + 0.2], [x + 0.1, 0.215, d - 0.2], &glow([0.75, 0.9, 1.0], 9));
        }
    }

    /// The frame of an entrance: glass leaves slid open, or swing doors hooked back.
    fn portal(&mut self, year: i32) {
        let (w, h, d) = (self.w * 0.5, self.h, self.d * 0.5);
        let m = if year < 1960 { self.c.dark } else { self.c.metal };
        for x in [-w, w - 0.08] {
            self.k.bx([x, 0.0, -d], [x + 0.08, h, d], &m);
        }
        self.k.bx([-w, h - 0.14, -d], [w, h, d], &m);
        for s in [-1.0f32, 1.0] {
            let (a, b) = (s * (w - 0.08), s * (w - 0.08 - (self.w - 0.16) * 0.2));
            let (a, b) = (a.min(b), a.max(b));
            for (p, q) in [([a, 0.0], [a + 0.05, h - 0.14]), ([b - 0.05, 0.0], [b, h - 0.14]), ([a, 0.0], [b, 0.1]), ([a, h - 0.22], [b, h - 0.14])] {
                self.k.bx([p[0], p[1], -0.02], [q[0], q[1], 0.02], &m);
            }
            self.k.bx([a + 0.05, 0.1, -0.004], [b - 0.05, h - 0.22, 0.004], &clear_glass());
        }
    }

    /// Wireless and Morse key, headphones, a log and a lamp.
    fn radio(&mut self) {
        let (w, d, h) = (self.w * 0.5, self.d * 0.5, 0.76);
        let (wd, dark, iron, metal) = (self.c.wood, self.c.dark, self.c.iron, self.c.metal);
        self.k.bx([-w, h - 0.05, -d], [w, h, d * 0.55], &wd);
        for x in [-w, w - 0.42] {
            self.k.bx([x, 0.0, -d], [x + 0.42, h - 0.05, d * 0.5], &dark);
        }
        for i in 0..3 {
            let x = -w + 0.1 + i as f32 * (self.w - 0.2) / 3.0;
            let x1 = x + (self.w - 0.2) / 3.0 - 0.04;
            self.k.soft([x, h, -d + 0.02], [x1, h + 0.42, -d + 0.36], 0.015, &iron);
            for j in 0..4 {
                let c = v3(x + (x1 - x) * (0.2 + 0.2 * j as f32), h + if j % 2 == 0 { 0.13 } else { 0.28 }, -d + 0.37);
                self.k.beam(c - Vec3::X * 0.035, c + Vec3::X * 0.035, Vec3::Z, 0.07, 0.02, &metal);
            }
            self.k.bx([x + 0.05, h + 0.33, -d + 0.36], [x + 0.13, h + 0.38, -d + 0.365], &glow([1.0, 0.65, 0.25], 9));
        }
        let c = self.chair(0);
        self.k.place(&c, v3(0.0, 0.0, d * 0.55 + 0.15), PI);
    }
}
