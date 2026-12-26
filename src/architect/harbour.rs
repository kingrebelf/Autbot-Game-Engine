//! Ports, from a beach with canoes to an automated container terminal.
//!
//! The frame's `u` runs along the quay, `t = 0` is its edge, the land lies at `t > 0` and the basin at `t < 0`. The
//! waterfront is cut into sections (tanker, bulk, container, general cargo, ferries, fishing, a shipyard), the loud and
//! dusty ones at the end away from the town. Every section lays its own quay furniture, stores and loading places; one
//! port road behind them all collects the lorries and leads to the gates.

use super::craft::ship_for;
use super::geom::r2;
use super::rules::RuleSet;
use super::sites::{livery, yaw_facing, Berth, Firm, Frame, Loading, Object, SiteOptions, Yard};
use super::siting::PortNeeds;
use super::terrain::Ground;
use super::{epoch, names, settlement::SettlementPlan};
use glam::Vec2;

pub const SIZES: [&str; 4] = ["landing", "harbour", "port", "major"];
/// Kinds of waterfront an agent may ask for, from the dirtiest to the most genteel.
pub const TERMINALS: [&str; 9] = ["tanker", "bulk", "shipyard", "container", "general", "ro_ro", "fishing", "ferry", "passenger"];

/// The port a town of this size and time would have.
pub fn size_for(tech: f32, people: u32) -> &'static str {
    if !epoch::has(tech, "sail") {
        return "landing";
    }
    // before steam a town of ten thousand was a big one
    let k = if epoch::has(tech, "steamship") { 1 } else { 8 };
    match people.saturating_mul(k) { 0..=1500 => "landing", 1501..=15_000 => "harbour", 15_001..=250_000 => "port", _ => "major" }
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub size: String,
    /// Section kind and its length along the quay.
    pub sections: Vec<(String, f32)>,
    pub quay: f32,
    pub deep: f32,
    pub basin: f32,
    pub depth: f32,
    /// Quay above the water.
    pub height: f32,
}

pub fn shape(tech: f32, size: &str, wanted: &[String]) -> Shape {
    let has = |c: &str| epoch::has(tech, c);
    let mut size = if SIZES.contains(&size) { size } else { "port" };
    if !has("stone_quay") {
        size = "landing";
    }
    let big = size == "major";
    let (deep, basin, depth, height);
    let mut list: Vec<(&str, f32)>;
    if size == "landing" {
        list = vec![("fishing", 90.0)];
        (deep, basin, depth, height) = (70.0, 60.0, if has("steamship") { 2.0 } else { 0.8 }, 1.4);
    } else if !has("steamship") {
        list = match size {
            "harbour" => vec![("general", 100.0), ("fishing", 60.0)],
            "port" => vec![("shipyard", 90.0), ("general", 220.0), ("fishing", 70.0)],
            _ => vec![("shipyard", 150.0), ("general", 420.0), ("fishing", 90.0)],
        };
        (deep, basin, depth, height) = (if big { 130.0 } else { 100.0 }, if big { 230.0 } else { 150.0 }, if has("ocean_ship") { 6.0 } else { 4.0 }, 2.0);
    } else if !has("container") {
        list = match size {
            "harbour" => vec![("general", 170.0), ("fishing", 110.0)],
            "port" => vec![("bulk", 180.0), ("shipyard", 170.0), ("general", 330.0), ("fishing", 90.0), ("passenger", 190.0)],
            _ => vec![("bulk", 300.0), ("shipyard", 260.0), ("general", 640.0), ("fishing", 110.0), ("passenger", 300.0)],
        };
        if big && has("oil") {
            list.insert(0, ("tanker", 230.0));
        }
        (deep, basin, depth, height) = (if size == "harbour" { 120.0 } else { 220.0 }, match size { "harbour" => 190.0, "port" => 330.0, _ => 430.0 }, match size { "harbour" => 7.0, "port" => 9.5, _ => 11.5 }, 2.6);
    } else {
        list = match size {
            "harbour" => vec![("general", 190.0), ("fishing", 130.0), ("ferry", 150.0)],
            "port" => vec![("bulk", 270.0), ("container", 440.0), ("general", 220.0), ("ro_ro", 230.0), ("fishing", 110.0)],
            _ => vec![("tanker", 330.0), ("bulk", 290.0), ("container", 860.0), ("ro_ro", 250.0), ("passenger", 380.0)],
        };
        (deep, basin, depth, height) = match size { "harbour" => (150.0, 220.0, 7.0, 2.6), "port" => (330.0, 420.0, 13.0, 3.2), _ => (430.0, 620.0, 16.5, 3.8) };
    }
    if !wanted.is_empty() {
        let usual = |k: &str| match k {
            "container" => if big { 860.0 } else { 440.0 },
            "tanker" => 300.0,
            "bulk" => 270.0,
            "passenger" => if big { 380.0 } else { 220.0 },
            "ro_ro" => 230.0,
            "general" => 240.0,
            "shipyard" => if has("steamship") { 200.0 } else { 90.0 },
            _ => 110.0,
        };
        let k = if has("steamship") { 1.0 } else { 0.5 };
        list = TERMINALS.iter().filter(|t| wanted.iter().any(|w| w == *t)).map(|t| (*t, usual(t) * k)).collect();
    }
    // what the time does not know becomes what it had instead
    for (k, l) in &mut list {
        *k = match *k {
            "container" | "ro_ro" if !has("container") => "general",
            "tanker" if !has("oil") => "general",
            "bulk" | "ferry" | "passenger" if !has("steamship") => "general",
            k => k,
        };
        if size == "landing" {
            *l = l.min(120.0);
        }
    }
    let gap = 14.0;
    let quay = list.iter().map(|s| s.1 + gap).sum::<f32>() + 20.0;
    Shape { size: size.into(), sections: list.into_iter().map(|(k, l)| (k.to_string(), l)).collect(), quay, deep, basin, depth, height }
}

pub fn needs(sh: &Shape) -> PortNeeds {
    PortNeeds { quay: sh.quay, deep: sh.deep, basin: sh.basin, depth: sh.depth }
}

/// What the site search found out about the water.
#[derive(Clone, Debug, Default)]
pub struct Waters {
    /// From the basin to the open sea.
    pub channel: Vec<Vec2>,
    /// 0 open sea .. 1 landlocked.
    pub shelter: f32,
}

struct Port<'a> {
    y: Yard<'a>,
    sh: Shape,
    /// Water level and height of the quay.
    sea: f32,
    top: f32,
    /// Where the port road runs.
    road_t: f32,
    trucks: f32,
}

pub fn plan(land: &dyn Ground, rs: &RuleSet, opt: &SiteOptions, waters: &Waters, o: Vec2, dir: Vec2, v_side: f32) -> SettlementPlan {
    let size = if opt.size.is_empty() { size_for(rs.technology, opt.population) } else { opt.size.as_str() };
    let mut sh = shape(rs.technology, size, &opt.industries);
    let f = Frame::new(o, dir, v_side);
    // the genteel end towards the town
    if opt.town_at.is_some_and(|t| f.local(t).x < 0.0) {
        sh.sections.reverse();
    }
    let mut y = Yard::new(land, rs, opt, "port", f);
    y.fac.size = sh.size.clone();
    y.fac.name = y.name("port", "port");
    let n = if rs.technology < 5.0 { 2 } else { 6 };
    y.fac.operators = names::several("shipping_line", n, opt.seed, &y.place());
    let sea = land.water_level();
    let mut p = Port { road_t: sh.deep - 26.0, y, sea, top: sea + sh.height, sh, trucks: 0.0 };
    if p.sh.size == "landing" {
        p.landing();
    } else {
        p.ground(waters);
        p.waterfront();
        p.moles(waters);
        p.roads();
    }
    p.water(waters);
    let y = &mut p.y;
    y.fac.elevation_m = r2(p.top);
    y.fac.noise = match p.sh.size.as_str() { "landing" => 0.1, "harbour" => 0.25, "port" => 0.45, _ => 0.6 };
    y.fac.noise_m = p.sh.deep * 2.0;
    let c = y.f.at(0.0, p.sh.deep * 0.3);
    y.fac.keep_clear.push([r2(c.x), r2(c.y), r2(p.sh.quay * 0.55)]);
    p.y.finish()
}

impl Port<'_> {
    fn has(&self, c: &str) -> bool {
        self.y.has(c)
    }

    /// Level the quays and dig the basin.
    fn ground(&mut self, _w: &Waters) {
        let (hq, sh) = (self.sh.quay * 0.5, self.sh.clone());
        let bed = self.sea - sh.depth;
        let (_, dev) = self.y.level([-hq, hq], [0.0, sh.deep], self.top);
        // the order matters: the basin, the land that is filled or cut behind it, and the basin's edge at the wall
        self.y.pad([-hq, hq], [-sh.basin, 0.0], [bed, bed], 70.0, true);
        self.y.pad([-hq - 4.0, hq + 4.0], [0.0, sh.deep], [self.top, self.top], (dev * 2.6).clamp(18.0, 120.0), true);
        self.y.pad([-hq, hq], [-sh.basin, -0.9], [bed, bed], 0.6, true);
        self.y.fac.notes.push(format!("{:.0} m of quay with {:.0} m of water; the ground behind it is cut or filled by up to {dev:.0} m.", sh.quay, sh.depth));
    }

    fn hard(&self) -> &'static str {
        if self.has("steel") { "concrete" } else if self.has("macadam") { "setts" } else { "stone_paving" }
    }

    fn quay(&mut self, a: f32, b: f32) {
        self.wall((a, 0.0), (b, 0.0), (0.0, -1.0), self.sh.depth + self.sh.height);
    }

    /// A quay wall between two points, its face towards `water`.
    fn wall(&mut self, a: (f32, f32), b: (f32, f32), water: (f32, f32), high: f32) {
        let len = (b.0 - a.0).hypot(b.1 - a.1);
        let n = (len / 60.0).ceil().max(1.0);
        let face = self.y.f.dir(water.0, water.1);
        for i in 0..n as i32 {
            let k = (i as f32 + 0.5) / n;
            let top = self.top;
            let o = self.y.put("quay", (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k), face, [len / n, high, self.sh.height]);
            o.pos[1] = r2(top);
        }
    }

    /// A ship along the quay between `a` and `b` (or at a pier: `at` is the middle of its side, `water` points off the quay).
    #[allow(clippy::too_many_arguments)]
    fn berth(&mut self, kind: &str, trade: &str, side: (f32, f32), water: (f32, f32), room: f32, size: f32, cranes: u32, moored: bool) {
        let y = &mut self.y;
        // the largest ship of the trade that fits the berth and floats in it
        let mut s = size;
        let mut ship = ship_for(y.rs.technology, trade, &y.rs.region, s);
        while s > 0.0 && (ship.1[2] > room - 8.0 || ship.2 > self.sh.depth - 0.4) {
            s -= 0.05;
            ship = ship_for(y.rs.technology, trade, &y.rs.region, s);
        }
        let (model, dim, draught) = ship;
        let off = 2.6 + dim[0] * 0.5;
        let at = (side.0 + water.0 * off, side.1 + water.1 * off);
        let p = y.f.at(at.0, at.1);
        let along = y.f.dir(-water.1, water.0) * if y.rng.chance(0.5) { 1.0 } else { -1.0 };
        let k = y.fac.berths.len();
        let line = k % y.fac.operators.len().max(1);
        let op = y.fac.operators[line].clone();
        y.fac.berths.push(Berth {
            id: format!("{}", k + 1), pos: [r2(p.x), r2(self.sea), r2(p.y)], yaw_deg: yaw_facing(along), length_m: r2(room), depth_m: self.sh.depth,
            kind: kind.into(), cranes, operator: op.name.clone(), max_ship_m: r2(dim[2].min(room - 8.0)), max_draught_m: r2(self.sh.depth - 0.4),
        });
        if moored && dim[2] <= room {
            let seed = (y.rng.next_u64() >> 40) & !8;
            y.plan.objects.push(Object { kind: format!("ship:{model}"), pos: [r2(p.x), r2(self.sea), r2(p.y)], yaw_deg: yaw_facing(along), size: dim, colors: livery(&op), text: op.name, seed, mobile: true });
        }
        let _ = draught;
    }

    fn firm(&mut self, kind: &str, id: &str, at: (f32, f32), makes: &[&str], needs: &[&str], buildings: Vec<usize>) -> names::Name {
        let n = self.y.name(kind, id);
        for b in &buildings {
            self.y.title(Some(*b), &n);
        }
        let p = self.y.f.at(at.0, at.1);
        let own = |l: &[&str]| l.iter().map(|s| s.to_string()).collect();
        self.y.fac.firms.push(Firm { id: id.into(), name: n.clone(), kind: kind.into(), pos: p.into(), makes: own(makes), needs: own(needs), buildings });
        n
    }

    fn goods(&mut self, id: &str, kind: &str, at: (f32, f32), firm: &names::Name, goods: &[&str], per_day: f32) {
        let l: Vec<String> = goods.iter().map(|s| s.to_string()).collect();
        let back = self.y.f.dir(0.0, 1.0);
        self.y.loading(id, kind, at, back, if kind == "quay" { [40.0, 12.0] } else { [4.0, 18.0] }, &firm.name, &l, &l, per_day);
        if kind == "quay" {
            self.y.fac.freight_t_per_day += per_day;
            // half goes on by rail or ship where there are rails; a lorry carries what its time allows
            let rail = if self.has("rail") { 0.6 } else { 1.0 };
            let load = if self.has("motorway") { 18.0 } else if self.has("motor_road") { 5.0 } else { 0.9 };
            // out full and back, both counted
            self.trucks += per_day * rail / load * 2.0;
        }
    }

    fn waterfront(&mut self) {
        let hq = self.sh.quay * 0.5;
        self.quay(-hq, hq);
        let hard = self.hard();
        let sections = self.sh.sections.clone();
        let mut s = -hq + 10.0;
        for (i, (kind, len)) in sections.iter().enumerate() {
            let (a, b) = (s + 7.0, s + 7.0 + len);
            let id = format!("{kind}{}", i + 1);
            match kind.as_str() {
                "container" => self.container(&id, a, b),
                "bulk" => self.bulk(&id, a, b),
                "tanker" => self.tanker(&id, a, b),
                "ro_ro" => self.ro_ro(&id, a, b),
                "ferry" | "passenger" => self.passengers(&id, a, b, kind == "ferry"),
                "fishing" => self.fishing(&id, a, b),
                "shipyard" => self.shipyard(&id, a, b),
                _ => self.general(&id, a, b),
            }
            s = b + 7.0;
        }
        // the whole ground behind the wall is hard, worn or not, and the quay itself better than the rest
        let rough = if self.has("macadam") { hard } else { "dirt" };
        self.y.pave("yard", rough, [-hq, hq], [-0.5, self.road_t - 9.0], 0);
        self.y.pave("quayside", hard, [-hq, hq], [-1.0, if self.has("container") { 34.0 } else { 13.0 }], 1);
        if self.has("electricity") {
            let n = (self.sh.quay / 90.0) as i32;
            for i in 0..=n {
                let s = -hq + 6.0 + (self.sh.quay - 12.0) * i as f32 / n as f32;
                let t = self.road_t - 11.0;
                let face = self.y.f.dir(0.0, -1.0);
                self.y.put("flood_mast", (s, t), face, [2.0, if self.has("container") { 30.0 } else { 16.0 }, 1.0]);
            }
        }
    }

    fn container(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0));
        let along = self.y.f.dir(1.0, 0.0);
        let auto = self.has("autonomous");
        let len = b - a;
        let berths = (len / 400.0).round().max(1.0) as i32;
        let room = len / berths as f32;
        let n = self.firm("stevedore", id, ((a + b) * 0.5, 100.0), &[], &[], vec![]);
        let cols = livery(&n);
        let (reach, high) = if self.sh.depth > 15.0 { (112.0, 82.0) } else { (92.0, 66.0) };
        self.y.pave("yard", "concrete", [a, b], [-1.0, self.road_t - 14.0], 1);
        let mut crane = 0;
        for i in 0..berths {
            let m = a + (i as f32 + 0.5) * room;
            let k = (room / 105.0).round().max(2.0) as i32;
            let size = if self.sh.depth > 15.0 { 1.0 - i as f32 * 0.3 } else { 0.35 };
            let there = i == 0 || self.y.rng.chance(0.75);
            self.berth("container", "container", (m, -1.4), (0.0, -1.0), room, size, k as u32, there);
            for j in 0..k {
                crane += 1;
                let s = m + (j as f32 - (k - 1) as f32 * 0.5) * (room * 0.62 / k as f32) + self.y.rng.range([-6.0, 6.0]);
                let o = self.y.put("sts_crane", (s, 3.0 + reach * 0.13), sea, [24.0, high, reach]);
                o.colors = cols.clone();
                o.text = n.name.clone();
            }
            self.goods(&format!("{id}-quay{}", i + 1), "quay", (m, 14.0), &n, &["containers"], room * 38.0);
        }
        let _ = crane;
        let gauge = reach * 0.26;
        self.y.put("crane_rail", ((a + b) * 0.5, 3.0 + reach * 0.13), sea, [len, 0.1, gauge]);
        for i in 0..5 {
            let t = 6.5 + i as f32 * (gauge - 7.0) / 5.0;
            self.y.dashes((a + 4.0, t), (b - 4.0, t), 0.15, "yellow", 3.0, 3.0);
        }
        // blocks of stacked boxes under gantries, end to end along the quay, lanes between
        let (t0, t1) = (gauge + 34.0, self.road_t - 78.0);
        let (wide, pitch) = (24.5, 38.0);
        let rows = ((t1 - t0 + 10.0) / pitch).floor().max(1.0) as i32;
        let across = (len / 150.0).round().max(1.0) as i32;
        let bl = (len - (across + 1) as f32 * 20.0) / across as f32;
        for r in 0..rows {
            let t = t0 + (r as f32 + 0.5) * pitch;
            for c in 0..across {
                let s = a + 20.0 + bl * 0.5 + c as f32 * (bl + 20.0);
                // three piles a block, so that they thin out one by one
                for q in 0..3 {
                    let l = bl / 3.0 - 1.0;
                    let at = s + (q as f32 - 1.0) * bl / 3.0;
                    let h = 2.6 * self.y.rng.int(2, 5) as f32;
                    let o = self.y.put("container_stack", (at, t - 2.4), along, [16.0, h, l]);
                    o.colors = vec![cols[0]];
                }
                let g = s + self.y.rng.range([-0.35, 0.35]) * bl;
                let o = self.y.put(if auto { "gantry" } else { "rtg" }, (g, t), along, [wide, 21.0, 14.0]);
                if auto { o.colors = vec![[0.9, 0.92, 0.94]]; }
                self.y.text((s - bl * 0.5 - 6.0, t), -land, 5.0, "white", &format!("{}{}", (b'A' + (r % 26) as u8) as char, c + 1));
                self.y.line((s - bl * 0.5, t + 8.2), (s + bl * 0.5, t + 8.2), 0.15, "yellow");
                self.y.loading(&format!("{id}-{}{}", (b'A' + (r % 26) as u8) as char, c + 1), "yard", (s, t + 10.0), along, [4.0, 18.0], &n.name, &["containers".into()], &["containers".into()], len * 38.0 / (rows * across) as f32);
            }
            for c in 0..self.y.rng.int(1, 3) {
                let s = self.y.rng.range([a + 20.0, b - 20.0]);
                let dir = self.y.f.dir(if c % 2 == 0 { 1.0 } else { -1.0 }, 0.0);
                let col = livery(&self.y.fac.operators[c as usize % 6]);
                self.y.put("lorry", (s, t + pitch * 0.5), dir, [2.55, 4.0, 16.5]).colors = col;
            }
        }
        // the lorry gate: lanes with booths, then the office
        let gt = self.road_t - 44.0;
        let gs = a + len * 0.36;
        for i in 0..6 {
            let s = gs + i as f32 * 6.0;
            self.y.put("gatehouse_barrier", (s, gt), land, [5.4, 3.0, 3.6]);
            self.y.line((s - 3.0, gt - 24.0), (s - 3.0, gt + 24.0), 0.15, "white");
        }
        self.y.put("shed_roof", (gs + 15.0, gt), land, [38.0, 6.4, 12.0]);
        let class = self.y.class("freight");
        self.y.road(&class, &[(gs + 15.0, gt + 20.0), (gs + 15.0, self.road_t)], "yard");
        let o = self.y.building("office_block", (a + len * 0.72, self.road_t - 40.0), land, 46.0, 17.0, if self.sh.size == "major" { 6 } else { 3 });
        self.y.title(o, &n);
        let sh = self.y.building("warehouse", (a + len * 0.12, self.road_t - 44.0), land, (len * 0.2).clamp(40.0, 110.0), 38.0, 1);
        self.y.title(sh, &n);
        self.y.pave("parking", "asphalt", [a + len * 0.72 + 30.0, (a + len * 0.72 + 74.0).min(b - 4.0)], [self.road_t - 58.0, self.road_t - 18.0], 2);
    }

    /// Break bulk: sheds and cranes along the quay; in the steam age on finger piers.
    fn general(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land, along) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0), self.y.f.dir(1.0, 0.0));
        let len = b - a;
        let steam = self.has("steamship");
        let modern = self.has("container");
        let n = self.firm(if steam { "stevedore" } else { "warehouse" }, id, ((a + b) * 0.5, 40.0), &[], &[], vec![]);
        let hard = self.hard();
        let goods: &[&str] = if modern { &["steel", "timber", "machinery", "paper"] } else if steam { &["cotton", "sacks", "crates", "machinery"] } else { &["wine", "grain", "cloth", "timber"] };
        if steam && !modern && len > 160.0 && self.sh.basin > 250.0 {
            return self.finger_piers(id, a, b, &n, goods);
        }
        // sheds in a row with alleys, their long side to the quay
        let sheds = (len / if steam { 85.0 } else { 34.0 }).round().max(1.0) as i32;
        let step = len / sheds as f32;
        let (sw, sd) = (step - if steam { 14.0 } else { 7.0 }, if steam { 32.0 } else { 14.0 });
        let t0 = if modern { 36.0 } else if steam { 24.0 } else { 16.0 };
        for i in 0..sheds {
            let s = a + (i as f32 + 0.5) * step;
            let i2 = self.y.building(if modern { "warehouse" } else { "dock_shed" }, (s, t0 + sd * 0.5), sea, sw, sd, if steam || i % 3 == 1 { 1 } else { 2 });
            if i % 2 == 0 {
                self.y.title(i2, &n);
            }
            self.goods(&format!("{id}-dock{}", i + 1), "truck_dock", (s, t0 + sd + 9.0), &n, goods, len * 4.0 / sheds as f32);
        }
        self.y.pave("yard", hard, [a, b], [t0 - 4.0, t0 + sd + 18.0], 1);
        // goods in the open
        for i in 0..(len / if steam { 26.0 } else { 11.0 }) as i32 {
            let s = a + 5.0 + i as f32 * if steam { 26.0 } else { 11.0 } + self.y.rng.range([0.0, 3.0]);
            let kinds: &[(&str, [f32; 3])] = if modern { &[("container_stack", [7.8, 5.2, 12.2]), ("pallets", [6.3, 3.0, 5.3]), ("logs", [6.0, 3.0, 9.0]), ("crates", [5.5, 2.7, 4.4])] } else if steam { &[("crates", [5.5, 2.7, 4.4]), ("sacks", [4.5, 1.7, 4.0]), ("barrels", [3.9, 1.8, 2.6]), ("logs", [4.5, 2.4, 8.0])] } else if self.y.rs.technology < 2.9 { &[("amphorae", [2.9, 1.0, 1.7]), ("sacks", [2.2, 0.9, 2.0]), ("crates", [2.2, 0.9, 1.1]), ("amphorae", [2.1, 1.0, 2.1])] } else { &[("barrels", [2.6, 1.8, 1.95]), ("sacks", [2.2, 0.9, 2.0]), ("crates", [2.2, 1.8, 2.2]), ("logs", [2.8, 1.6, 6.0])] };
            let (k, z) = kinds[self.y.rng.int(0, kinds.len() as i64 - 1) as usize];
            self.y.put(k, (s, t0 - if modern { 8.0 } else { 4.0 }), along, z);
        }
        let ship = if steam { if modern { 0.5 } else { 0.3 } } else { 0.6 };
        let room = ship_for(self.y.rs.technology, "general", &self.y.rs.region, ship).1[2] + 14.0;
        let k = (len / room).floor().max(1.0) as i32;
        let room = len / k as f32;
        for i in 0..k {
            let s = a + (i as f32 + 0.5) * room;
            let moored = i == 0 || self.y.rng.chance(0.7);
            self.berth("general", "general", (s, -1.4), (0.0, -1.0), room, ship, 1, moored);
            self.goods(&format!("{id}-quay{}", i + 1), "quay", (s, 6.0), &n, goods, room * if modern { 9.0 } else if steam { 5.0 } else { 0.9 });
            if self.has("crane_portal") {
                for q in [-0.2, 0.22] {
                    let o = self.y.put("portal_crane", (s + room * q, 7.0), sea, [11.0, if modern { 38.0 } else { 27.0 }, if modern { 48.0 } else { 34.0 }]);
                    o.text = n.name.clone();
                }
            } else if self.has("crane_wood") && i % 2 == 0 {
                self.y.put("treadwheel_crane", (s + room * 0.24, 6.5), sea, [6.0, 9.5, 9.0]);
            }
            if !self.has("rail") {
                let d = self.y.f.dir(if i % 2 == 0 { 1.0 } else { -1.0 }, 0.15);
                self.y.put("lorry", (s - room * 0.2, t0 - 6.5 + sd + 14.0), d, [2.0, 2.0, 5.5]);
            }
        }
        let _ = land;
        if self.has("rail") {
            self.siding(a, b, 13.5, if modern { 3 } else { 5 });
        }
    }

    /// Rails along the quay with a few wagons and their engine on them.
    fn siding(&mut self, a: f32, b: f32, t: f32, wagons: i32) {
        let along = self.y.f.dir(1.0, 0.0);
        let n = ((b - a) / 60.0).ceil() as i32;
        let l = (b - a) / n as f32;
        for i in 0..n {
            self.y.put("track", (a + (i as f32 + 0.5) * l, t), along, [3.2, 0.35, l]);
        }
        let wl = if self.has("motorway") { 13.5 } else { 8.0 };
        let mut s = a + 10.0 + self.y.rng.range([0.0, 1.0]) * ((b - a) * 0.4).max(1.0);
        for _ in 0..wagons {
            if s + wl > b - 6.0 {
                break;
            }
            let o = self.y.put("wagon", (s + wl * 0.5, t), along, [2.9, 4.0, wl]);
            o.pos[1] += 0.34;
            s += wl + 0.6;
        }
        // the engine that brought them, if it finds room at their head
        let size = super::wheeled::engine_size(self.has("motorway"));
        if s + size[2] < b - 4.0 {
            self.y.put("engine", (s + size[2] * 0.5, t), along, size).pos[1] += 0.34;
        }
    }

    /// Piers at right angles to the shore, a shed on each, ships on both sides: the harbour of the steamship.
    fn finger_piers(&mut self, id: &str, a: f32, b: f32, n: &names::Name, goods: &[&str]) {
        let len = b - a;
        let ship = ship_for(self.y.rs.technology, "general", &self.y.rs.region, 0.6).1;
        let (pw, pl) = (46.0, (ship[2] + 26.0).min(self.sh.basin * 0.5));
        let slip = ship[0] * 2.0 + 26.0;
        let k = (((len + slip) / (pw + slip)).floor() as i32).max(1);
        let slip = if k > 1 { (len - pw * k as f32) / k as f32 } else { len - pw };
        let along = self.y.f.dir(1.0, 0.0);
        let hard = self.hard();
        let high = self.sh.depth + self.sh.height;
        for i in 0..k {
            let m = a + slip * 0.5 + pw * 0.5 + i as f32 * (pw + slip);
            let (l, r) = (m - pw * 0.5, m + pw * 0.5);
            self.y.pad([l + 0.9, r - 0.9], [-pl + 0.9, 1.0], [self.top, self.top], 0.6, true);
            self.wall((l, -pl), (l, 0.0), (-1.0, 0.0), high);
            self.wall((r, -pl), (r, 0.0), (1.0, 0.0), high);
            self.wall((l, -pl), (r, -pl), (0.0, -1.0), high);
            self.y.pave("pier", hard, [l, r], [-pl, 0.5], 1);
            let shed = self.y.building("dock_shed", (m, -pl * 0.5 - 4.0), self.y.f.dir(0.0, 1.0), pw - 24.0, pl - 30.0, 2);
            self.y.title(shed, n);
            self.y.text((m, -pl + 7.0), self.y.f.dir(0.0, -1.0), 5.0, "white", &format!("{}", i + 1));
            for q in [-1.0f32, 1.0] {
                let e = m + q * pw * 0.5;
                let there = self.y.rng.chance(0.75);
                self.berth("general", "general", (e + q * 1.4, -pl * 0.5), (q, 0.0), pl, 0.6, 2, there);
                self.goods(&format!("{id}-pier{}{}", i + 1, if q < 0.0 { "w" } else { "e" }), "quay", (e - q * 5.0, -pl * 0.5), n, goods, pl * 6.0);
                let out = self.y.f.dir(q, 0.0);
                for t in [0.3, 0.72] {
                    if self.has("crane_portal") {
                        self.y.put("portal_crane", (e - q * 5.6, -pl * t), out, [9.0, 25.0, 30.0]);
                    }
                }
                for t in 0..4 {
                    let kinds: [(&str, [f32; 3]); 4] = [("crates", [3.3, 2.7, 4.4]), ("sacks", [3.0, 1.7, 4.0]), ("barrels", [2.6, 1.8, 2.6]), ("crates", [2.2, 1.8, 3.3])];
                    let (kind, z) = kinds[self.y.rng.int(0, 3) as usize];
                    self.y.put(kind, (e - q * 9.6, -pl * (0.12 + 0.21 * t as f32)), along, z);
                }
            }
        }
        // behind the piers: the railway and the brick warehouses
        self.siding(a, b, 17.0, 9);
        self.siding(a, b, 22.0, 6);
        self.y.pave("yard", hard, [a, b], [12.0, 34.0], 1);
        let c = (len / 75.0).round().max(1.0) as i32;
        let step = len / c as f32;
        for i in 0..c {
            let s = a + (i as f32 + 0.5) * step;
            let w = self.y.building("warehouse", (s, 56.0), self.y.f.dir(0.0, 1.0), step - 16.0, 30.0, 4);
            let own = self.firm("warehouse", &format!("{id}-store{}", i + 1), (s, 56.0), &[], &[], w.into_iter().collect());
            self.goods(&format!("{id}-store{}", i + 1), "truck_dock", (s, 80.0), &own, goods, 60.0);
        }
        self.y.pave("yard", hard, [a, b], [34.0, 90.0], 1);
    }

    /// Coal, ore and grain: heaps, belts, silos and loaders.
    fn bulk(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land, along) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0), self.y.f.dir(1.0, 0.0));
        let len = b - a;
        let n = self.firm("stevedore", id, ((a + b) * 0.5, 80.0), &[], &[], vec![]);
        let modern = self.has("motorway");
        self.berth("bulk", "bulk", ((a + b) * 0.5, -1.4), (0.0, -1.0), len, if self.sh.depth > 15.0 { 1.0 } else { 0.45 }, 2, true);
        self.y.pave("yard", if modern { "concrete" } else { "gravel" }, [a, b], [-1.0, self.road_t - 14.0], 1);
        self.goods(&format!("{id}-quay"), "quay", ((a + b) * 0.5, 8.0), &n, &["coal", "ore", "grain"], len * if modern { 45.0 } else { 12.0 });
        for q in [-0.2, 0.2] {
            let s = (a + b) * 0.5 + len * q;
            if modern {
                self.y.put("ship_loader", (s, 13.0), sea, [16.0, 34.0, 62.0]).colors = livery(&n);
            } else {
                self.y.put("portal_crane", (s, 8.0), sea, [11.0, 28.0, 36.0]);
            }
        }
        // long heaps along the quay, coal, ore and sand
        let end = self.road_t - 60.0;
        let mut t = if modern { 66.0 } else { 40.0 };
        let mut i = 0;
        let sl = len * 0.66;
        while t + 16.0 < end {
            let c = [[0.07, 0.07, 0.075], [0.36, 0.17, 0.11], [0.6, 0.52, 0.38]][i % 3];
            for q in 0..2 {
                let w = self.y.rng.range([20.0, 27.0]);
                let l = sl * 0.5 - 8.0;
                self.y.put("heap", (a + 6.0 + sl * (0.25 + 0.5 * q as f32), t), along, [w, w * 0.36, l]).colors = vec![c];
            }
            if modern {
                self.y.put("conveyor", (a + 6.0 + sl * 0.5, t + 17.0), along, [2.4, 5.0, sl]);
            }
            t += 36.0;
            i += 1;
        }
        // grain in silos, with a belt to the quay
        let sx = a + len * 0.86;
        let silo = if modern { [30.0, 42.0, 45.0] } else { [22.5, 26.0, 22.5] };
        self.y.put("silo", (sx, 40.0 + silo[2] * 0.5), sea, silo).text = n.name.clone();
        self.y.put("conveyor", (sx, 24.0), sea, [2.6, silo[1] * 0.62, 32.0]);
        self.goods(&format!("{id}-silo"), "silo", (sx - silo[0] * 0.5 - 6.0, 60.0), &n, &["grain"], 400.0);
        if self.has("rail") {
            self.siding(a, b, self.road_t - 32.0, 8);
            self.goods(&format!("{id}-rail"), "rail", ((a + b) * 0.5, self.road_t - 32.0), &n, &["coal", "ore"], len * 14.0);
        }
        let o = self.y.building("office_block", (sx, self.road_t - 52.0), land, 24.0, 12.0, 2);
        self.y.title(o, &n);
        for i in 0..2 {
            self.y.put("lorry", (a + 20.0 + i as f32 * 30.0, self.road_t - 44.0), along, if modern { [2.55, 3.4, 12.0] } else { [2.2, 2.6, 6.5] });
        }
    }

    fn tanker(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0));
        let len = b - a;
        let m = (a + b) * 0.5;
        let n = self.firm("refinery", id, (m, 100.0), &[], &["crude oil"], vec![]);
        let cols = livery(&n);
        self.berth("tanker", "tanker", (m, -1.4), (0.0, -1.0), len, if self.sh.depth > 15.0 { 0.9 } else { 0.5 }, 0, true);
        self.goods(&format!("{id}-quay"), "quay", (m, 6.0), &n, &["crude oil", "fuel"], len * 60.0);
        self.y.pave("yard", "gravel", [a, b], [30.0, self.road_t - 14.0], 1);
        self.y.pave("yard", "concrete", [a, b], [-1.0, 30.0], 1);
        // hoses at the manifold, pipes back to the farm
        for i in -1..=1 {
            self.y.put("portal_crane", (m + i as f32 * 15.0, 5.5), sea, [6.0, 17.0, 16.0]).colors = vec![[0.75, 0.76, 0.78]];
        }
        self.y.put("pipe_rack", (m, 34.0), sea, [6.0, 6.0, 46.0]);
        let (t0, t1) = (62.0, self.road_t - 52.0);
        let r = 19.0;
        let rows = ((t1 - t0) / (r * 2.0 + 14.0)).floor().max(1.0) as i32;
        let across = (len / (r * 2.0 + 16.0)).floor().max(1.0) as i32;
        for j in 0..rows {
            for i in 0..across {
                let s = a + len * (i as f32 + 0.5) / across as f32;
                let t = t0 + (t1 - t0) * (j as f32 + 0.5) / rows as f32;
                let big = self.y.rng.range([0.72, 1.0]) * r;
                if (i + j * 2) % 6 == 5 {
                    self.y.put("sphere_tank", (s, t), sea, [22.0, 25.0, 22.0]);
                } else {
                    let h = self.y.rng.range([13.0, 19.0]);
                    let o = self.y.put("tank", (s, t), sea, [big * 2.0, h, big * 2.0]);
                    o.colors = vec![[0.88, 0.89, 0.88], cols[0]];
                    o.text = n.name.clone();
                }
            }
        }
        // lorry racks by the road
        for i in 0..4 {
            let s = m - 24.0 + i as f32 * 14.0;
            self.y.put("shed_roof", (s, self.road_t - 34.0), land, [7.0, 5.6, 14.0]);
            if i != 2 {
                self.y.put("tank_lorry", (s, self.road_t - 34.0), land, [2.55, 3.5, 13.0]).colors = cols.clone();
            }
            self.goods(&format!("{id}-rack{}", i + 1), "tank_farm", (s, self.road_t - 34.0), &n, &["fuel"], 900.0);
        }
        let o = self.y.building("office_block", (b - 22.0, self.road_t - 34.0), land, 26.0, 12.0, 2);
        self.y.title(o, &n);
    }

    fn ro_ro(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0));
        let len = b - a;
        let n = self.firm("stevedore", id, ((a + b) * 0.5, 80.0), &[], &[], vec![]);
        self.berth("ro_ro", "ro_ro", ((a + b) * 0.5, -1.4), (0.0, -1.0), len, 0.8, 0, true);
        self.y.pave("yard", "asphalt", [a, b], [30.0, self.road_t - 14.0], 1);
        self.goods(&format!("{id}-quay"), "quay", ((a + b) * 0.5, 14.0), &n, &["cars", "lorries", "trailers"], len * 22.0);
        // cars in rows, trailers nose to tail
        let t1 = self.road_t - 58.0;
        let split = 34.0 + (t1 - 34.0) * 0.62;
        let mut t = 38.0;
        while t + 6.0 < split {
            self.y.line((a + 6.0, t), (b - 6.0, t), 0.12, "white");
            let mut s = a + 9.0;
            while s < b - 9.0 {
                self.y.line((s - 1.4, t), (s - 1.4, t + 5.4), 0.1, "white");
                s += 2.8;
            }
            t += if ((t - 38.0) / 5.4).round() as i32 % 2 == 0 { 5.4 } else { 12.0 };
        }
        for i in 0..((len - 20.0) / 4.4) as i32 {
            if self.y.rng.chance(0.45) {
                let cols = livery(&self.y.fac.operators[i as usize % 6]);
                self.y.put("lorry", (a + 12.0 + i as f32 * 4.4, (split + t1) * 0.5 + 6.0), land, [2.55, 4.0, 16.5]).colors = cols;
            }
        }
        let g = a + len * 0.3;
        for i in 0..4 {
            self.y.put("gatehouse_barrier", (g + i as f32 * 6.0, self.road_t - 38.0), land, [5.4, 3.0, 3.6]);
        }
        let class = self.y.class("freight");
        self.y.road(&class, &[(g + 9.0, self.road_t - 20.0), (g + 9.0, self.road_t)], "yard");
        let o = self.y.building("office_block", (b - 36.0, self.road_t - 38.0), land, 34.0, 14.0, 3);
        self.y.title(o, &n);
        let _ = sea;
    }

    fn passengers(&mut self, id: &str, a: f32, b: f32, ferry: bool) {
        let (sea, land) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0));
        let len = b - a;
        let m = (a + b) * 0.5;
        let kind = if ferry { "ferry" } else { "passenger" };
        self.berth(kind, kind, (m, -1.4), (0.0, -1.0), len, if self.sh.size == "major" { 0.8 } else { 0.35 }, 0, true);
        let td = if ferry { 26.0 } else { 40.0 };
        let t0 = if self.has("container") { 36.0 } else { 16.0 };
        let b1 = self.y.building("ferry_terminal", (m, t0 + td * 0.5), land, (len * 0.62).clamp(44.0, 200.0), td, if ferry { 1 } else { 2 });
        let n = self.firm(if ferry { "ferry" } else { "cruise_line" }, id, (m, t0 + 20.0), &[], &[], b1.into_iter().collect());
        self.y.pave("forecourt", "stone_paving", [a, b], [t0 - 2.0, t0 + td + 14.0], 2);
        let (p0, p1) = (t0 + td + 18.0, (self.road_t - 18.0).min(t0 + td + 110.0));
        if p1 > p0 + 14.0 {
            self.y.pave("parking", if self.has("asphalt") { "asphalt" } else { "gravel" }, [a + 10.0, m - 8.0], [p0, p1], 2);
            if self.has("asphalt") {
                super::airport::bays(&mut self.y, [a + 10.0, m - 8.0], [p0, p1]);
            }
        }
        let class = self.y.class("main");
        self.y.road(&class, &[(m, t0 + td + 14.0), (m, self.road_t)], "yard");
        if self.has("motorway") && !ferry && p1 > p0 + 50.0 {
            let h = self.y.building("hotel", (m + len * 0.26, (p0 + p1) * 0.5), land, 48.0, 18.0, 8);
            let hn = self.y.name("hotel", &format!("{id}-hotel"));
            self.y.title(h, &hn);
        }
        if self.has("jet_bridge") {
            for q in [-0.18, 0.12] {
                self.y.put("jet_bridge", (m + len * q, 18.0), sea, [3.2, 8.5, 34.0]);
            }
        }
        let pax = if ferry { 1800.0 } else { len * 14.0 };
        self.y.fac.passengers_per_day += pax;
        self.y.loading(&format!("{id}-stores"), "truck_dock", (m + len * 0.36, t0 + 10.0), land, [4.0, 12.0], &n.name, &[], &["food".into(), "linen".into()], 40.0);
        for i in 0..4 {
            if self.has("electricity") {
                self.y.put("lamp_mast", (a + len * (i as f32 + 0.5) / 4.0, t0 + td + 12.0), land, [0.4, 8.0, 2.0]);
            }
        }
    }

    fn fishing(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land, along) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0), self.y.f.dir(1.0, 0.0));
        let len = b - a;
        let dim = ship_for(self.y.rs.technology, "fishing", &self.y.rs.region, 0.5).1;
        let steam = self.has("steamship");
        // side by side, bow to the quay
        let step = dim[0] + 3.4;
        let n = (len / step).floor() as i32;
        for i in 0..n {
            if self.y.rng.chance(0.3) {
                continue;
            }
            let size = self.y.rng.range([0.1, if steam { 0.6 } else { 1.0 }]);
            let (model, d, _) = ship_for(self.y.rs.technology, "fishing", &self.y.rs.region, size);
            let p = self.y.f.at(a + (i as f32 + 0.5) * step, -4.0 - d[2] * 0.5);
            let cols = [[0.1, 0.25, 0.45], [0.55, 0.12, 0.1], [0.12, 0.35, 0.22], [0.85, 0.83, 0.78]];
            let c = cols[self.y.rng.int(0, 3) as usize];
            let seed = (self.y.rng.next_u64() >> 40) & !8;
            let name = self.y.name("ship", &format!("{id}-boat{i}")).name;
            self.y.plan.objects.push(Object { kind: format!("ship:{model}"), pos: [r2(p.x), r2(self.sea), r2(p.y)], yaw_deg: yaw_facing(land), size: d, colors: vec![c, [0.9, 0.9, 0.88]], text: name, seed, mobile: true });
        }
        let p = self.y.f.at((a + b) * 0.5, -5.0 - dim[2] * 0.5);
        self.y.fac.berths.push(Berth { id: id.into(), pos: [r2(p.x), r2(self.sea), r2(p.y)], yaw_deg: yaw_facing(land), length_m: r2(dim[2] + 4.0), depth_m: self.sh.depth, kind: "fishing".into(), max_ship_m: r2(dim[2] * 1.3), max_draught_m: r2(self.sh.depth * 0.7), ..Default::default() });
        let t0 = if self.has("container") { 36.0 } else { 16.0 };
        let market = self.y.building("dock_shed", (a + len * 0.36, t0 + 9.0), sea, (len * 0.55).clamp(22.0, 70.0), 17.0, 1);
        let f = self.firm("cannery", id, ((a + b) * 0.5, t0 + 10.0), &["fish"], &["salt", "ice"], market.into_iter().collect());
        self.goods(&format!("{id}-market"), "truck_dock", (a + len * 0.36, t0 + 24.0), &f, &["fish"], if steam { 60.0 } else { 6.0 });
        self.y.pave("yard", self.hard(), [a, b], [t0 - 5.0, t0 + 30.0], 1);
        for i in 0..4 {
            let s = a + len * (0.72 + 0.075 * i as f32);
            self.y.put("nets", (s, t0 + 4.0 + (i % 2) as f32 * 7.0), if i % 2 == 0 { along } else { land }, [5.5, 2.4, 0.4]);
            self.y.put("crates", (s, t0 - 5.0), along, [2.2, 1.8, 2.2]);
        }
    }

    /// Ships being built: frames on the slips, a hall or a carpenters' shed, timber or plates.
    fn shipyard(&mut self, id: &str, a: f32, b: f32) {
        let (sea, land, along) = (self.y.f.dir(0.0, -1.0), self.y.f.dir(0.0, 1.0), self.y.f.dir(1.0, 0.0));
        let len = b - a;
        let steam = self.has("steamship");
        let dim = ship_for(self.y.rs.technology, "general", &self.y.rs.region, if steam { 0.3 } else { 0.6 }).1;
        let l = dim[2].min(self.road_t - if steam { 100.0 } else { 40.0 });
        let w = dim[0] * l / dim[2];
        let slips = ((len * 0.62) / (w + 14.0)).floor().clamp(1.0, 3.0) as i32;
        self.y.pave("yard", if steam { "concrete" } else { "dirt" }, [a, b], [-1.0, self.road_t - 14.0], 1);
        for i in 0..slips {
            let s = a + (i as f32 + 0.5) * (w + 14.0);
            self.y.put("ship_frame", (s, 6.0 + l * 0.5), land, [w, dim[1].min(w * 1.1).max(3.0), l]);
            self.y.strip("slip", if steam { "concrete" } else { "stone_paving" }, (s, 0.0), (s, l + 10.0), w + 3.0, 3);
            if steam && i == 0 {
                self.y.put("gantry", (s, 10.0 + l * 0.4), land, [w + 12.0, w * 1.3 + 12.0, 16.0]).colors = vec![[0.2, 0.36, 0.55]];
            }
        }
        if self.has("crane_portal") {
            self.y.put("portal_crane", (a + slips as f32 * (w + 14.0) + 8.0, 20.0), sea, [11.0, 34.0, 38.0]);
        }
        let end = a + slips as f32 * (w + 14.0);
        let hall = if self.has("steel") {
            self.y.building("works_hall", ((a + b) * 0.5, self.road_t - 48.0), sea, len - 14.0, 44.0, 1)
        } else {
            self.y.building("smithy", ((end + b) * 0.5, 30.0), sea, (b - end - 6.0).clamp(9.0, 16.0), 9.0, 1)
        };
        let n = self.firm("shipyard", id, ((a + b) * 0.5, 40.0), &["ships"], if steam { &["steel", "machinery"] } else { &["timber", "rope", "iron"] }, hall.into_iter().collect());
        self.goods(&format!("{id}-stores"), "store", ((end + b) * 0.5, 48.0), &n, if steam { &["steel"] } else { &["timber"] }, if steam { 200.0 } else { 5.0 });
        if !steam {
            for i in 0..3 {
                self.y.put("logs", ((end + b) * 0.5, 42.0 + i as f32 * 6.0), along, [3.4, 1.9, (b - end - 6.0).clamp(6.0, 12.0)]);
            }
        }
        let room = b - end;
        if steam && room > 60.0 {
            self.berth("fitting_out", "general", ((end + b) * 0.5, -1.4), (0.0, -1.0), room, 0.2, 1, true);
        }
    }

    /// Boats drawn up on the beach, a few huts and drying nets, perhaps a jetty.
    fn landing(&mut self) {
        let f = self.y.f;
        let hq = self.sh.quay * 0.5;
        let dir = f.dir(0.0, 1.0);
        let along = f.dir(1.0, 0.0);
        let sail = self.has("sail");
        for i in 0..(hq * 2.0 / 7.5) as i32 {
            let s = -hq + 4.0 + i as f32 * 7.5;
            let k = self.y.rng.range([0.2, 1.0]);
            let (model, d, _) = ship_for(self.y.rs.technology, "fishing", &self.y.rs.region, k);
            // on the beach just above the water, or afloat
            let ashore = self.y.rng.chance(0.6);
            let mut t = if ashore { 14.0 } else { -7.0 };
            for _ in 0..40 {
                let p = f.at(s, t);
                let h = self.y.h(p) - self.sea;
                if ashore && h < 0.25 { t += 1.0 } else if ashore && h > 1.0 { t -= 1.0 } else if !ashore && h > -0.8 { t -= 1.0 } else { break }
            }
            let p = f.at(s, t);
            let y = if ashore { self.y.h(p) + d[2] * 0.04 } else { self.sea };
            let turn = f.dir(self.y.rng.range([-0.3, 0.3]), 1.0).normalize_or(dir);
            let seed = (self.y.rng.next_u64() >> 40) & !8;
            self.y.plan.objects.push(Object { kind: format!("ship:{model}"), pos: [r2(p.x), r2(y), r2(p.y)], yaw_deg: yaw_facing(turn), size: d, colors: vec![[0.3, 0.4, 0.45], [0.8, 0.78, 0.7]], seed, mobile: !ashore, ..Default::default() });
        }
        let p = f.at(0.0, -12.0);
        self.y.fac.berths.push(Berth { id: "beach".into(), pos: [r2(p.x), r2(self.sea), r2(p.y)], yaw_deg: yaw_facing(dir), length_m: r2(hq * 2.0), depth_m: self.sh.depth, kind: "beach".into(), max_ship_m: 14.0, max_draught_m: 1.0, ..Default::default() });
        let key = if sail { "boathouse" } else { "roundhouse" };
        let mut own = vec![];
        for i in 0..3 {
            let s = (i as f32 - 1.0) * 24.0;
            // up the beach until the ground is dry and firm
            let mut t = 26.0;
            while t < 64.0 && self.y.h(f.at(s, t)) < self.sea + 1.8 {
                t += 3.0;
            }
            let y = self.y.h(f.at(s, t + 5.0)).max(self.sea + 1.8);
            self.y.pad([s - 7.0, s + 7.0], [t, t + 11.0], [r2(y), r2(y)], 6.0, true);
            if i != 1 || sail {
                own.extend(self.y.building(key, (s, t + 5.5), f.dir(0.0, -1.0), 10.0, 7.0, 1));
            }
            self.y.put("nets", (s + 11.5, t + 2.0), along, [5.0, 2.2, 0.4]);
            self.y.put("logs", (s + 11.0, t + 8.0), dir, [2.2, 1.2, 4.0]);
        }
        let n = self.firm("ferry", "boats", (0.0, 30.0), &["fish"], &["timber"], vec![]);
        self.goods("beach", "quay", (0.0, 8.0), &n, &["fish", "timber"], 3.0);
        self.top = self.y.h(f.at(0.0, 40.0));
        let class = self.y.class("service");
        self.y.road(&class, &[(0.0, 48.0), (0.0, self.sh.deep + 20.0)], "exit");
        self.y.gate("track", (0.0, self.sh.deep + 20.0), dir, "freight", 2.0, 20.0);
    }

    /// Arms of rubble round a basin that lies open to the sea.
    fn moles(&mut self, w: &Waters) {
        if w.shelter > 0.5 || !self.has("stone_quay") {
            return;
        }
        let (hq, basin) = (self.sh.quay * 0.5, self.sh.basin);
        // the mouth faces the way in
        let mouth = w.channel.get(1).map_or(1.0, |p| if self.y.f.local(*p).x >= 0.0 { 1.0 } else { -1.0f32 });
        let gap = if self.has("container") { 260.0 } else if self.has("steamship") { 130.0 } else { 46.0f32 }.min(hq);
        let t = -basin - 30.0;
        let top = self.sea + if self.has("steamship") { 4.0 } else { 2.6 };
        let long = [(-mouth * (hq + 24.0), 0.0), (-mouth * (hq + 24.0), t), (mouth * (hq + 24.0 - gap), t)];
        let short = [(mouth * (hq + 24.0), 0.0), (mouth * (hq + 24.0), t * 0.78)];
        for arm in [&long[..], &short[..]] {
            for s in arm.windows(2) {
                let (a, b) = (s[0], s[1]);
                let len = (b.0 - a.0).hypot(b.1 - a.1);
                let n = (len / 40.0).ceil().max(1.0);
                let d = ((b.0 - a.0) / len, (b.1 - a.1) / len);
                for i in 0..n as i32 {
                    let k = (i as f32 + 0.5) / n;
                    let at = (a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k);
                    let bed = self.y.h(self.y.f.at(at.0, at.1));
                    if bed > top - 0.5 {
                        continue; // the arm starts on dry land
                    }
                    let h = (top - bed).clamp(2.0, 30.0);
                    let face = self.y.f.dir(-d.1, d.0);
                    let o = self.y.put("breakwater", at, face, [len / n + 1.5, h + 1.0, h * 2.6 + 7.0]);
                    o.pos[1] = r2(top);
                }
            }
            let e = arm[arm.len() - 1];
            let red = std::ptr::eq(arm.as_ptr(), short.as_ptr());
            let face = self.y.f.dir(0.0, -1.0);
            let o = self.y.put("buoy", e, face, [2.2, 6.0, 2.2]);
            o.pos[1] = r2(top + 0.7);
            o.colors = vec![if red { [0.75, 0.1, 0.08] } else { [0.05, 0.45, 0.2] }];
        }
    }

    /// The road along the back of the quays and the ways out.
    fn roads(&mut self) {
        let hq = self.sh.quay * 0.5;
        let t = self.road_t;
        let land = self.y.f.dir(0.0, 1.0);
        let e = self.sh.deep + 24.0;
        let (trucks, pax) = (self.trucks, self.y.fac.passengers_per_day);
        let class = self.y.class("freight");
        self.y.road(&class, &[(-hq + 6.0, t), (hq - 6.0, t)], "spine");
        let two = self.sh.quay > 700.0;
        let outs: &[f32] = if two { &[-0.3, 0.3] } else { &[0.0] };
        for (i, k) in outs.iter().enumerate() {
            let s = hq * k;
            self.y.road(&class, &[(s, t), (s, e)], "exit");
            let share = 1.0 / outs.len() as f32;
            self.y.gate(&format!("gate{}", i + 1), (s, e), land, "freight", trucks * share, trucks * share + pax * share * 0.6 + self.sh.quay * 1.2);
        }
        // the harbour master beside the gate, with the name of the port
        let o = self.y.building("harbour_office", (hq * outs[0] + 30.0, t + 0.0 + 13.0 + 8.0), self.y.f.dir(0.0, -1.0), 20.0, 13.0, if self.has("steel") { 3 } else { 2 });
        let n = self.y.fac.name.clone();
        self.y.title(o, &n);
        if self.has("electricity") {
            let gaps: Vec<(f32, f32)> = outs.iter().map(|k| (hq * k, 34.0)).collect();
            self.y.fence([-hq - 2.0, hq + 2.0], [3.0, self.sh.deep], &gaps);
        }
    }

    /// The way in: dredged where it is too shallow, buoyed on both sides.
    fn water(&mut self, w: &Waters) {
        let need = self.sh.depth;
        let (r, wide) = (self.sh.basin * 0.42, (self.sh.basin * 0.16).clamp(14.0, 90.0));
        let c = self.y.f.at(0.0, -self.sh.basin * 0.55);
        self.y.fac.turning = Some([r2(c.x), r2(c.y), r2(r)]);
        self.y.fac.channel_depth_m = need;
        self.y.fac.ships_per_day = (self.y.fac.berths.len() as f32 * if self.has("steamship") { 0.8 } else { 0.4 }).max(1.0).round();
        if w.channel.len() < 2 {
            return;
        }
        self.y.fac.channel = std::iter::once(c).chain(w.channel.iter().skip(1).copied()).map(|p| [r2(p.x), r2(p.y)]).collect();
        let line: Vec<Vec2> = self.y.fac.channel.iter().map(|p| Vec2::from(*p)).collect();
        let bed = self.sea - need;
        let mut dug = 0.0;
        let mut along = 0.0;
        let mut next = self.sh.basin * 0.7;
        let mut side = 0;
        for s in line.windows(2) {
            let len = s[0].distance(s[1]);
            let d = (s[1] - s[0]) / len.max(1.0);
            let n = (len / 120.0).ceil().max(1.0) as i32;
            for i in 0..n {
                let (a, b) = (s[0].lerp(s[1], i as f32 / n as f32), s[0].lerp(s[1], (i + 1) as f32 / n as f32));
                let (ha, hb) = (self.y.land.height(a.x, a.y), self.y.land.height(b.x, b.y));
                if ha.max(hb) > bed + 0.3 && self.sh.size != "landing" {
                    // (first of all pads: the basin and the quays are laid over it)
                    self.y.plan.pads.insert(0, super::sites::Pad { a: a.into(), b: b.into(), half: wide, ya: r2(ha.min(bed)), yb: r2(hb.min(bed)), ease: (ha.max(hb) - bed).abs().max(4.0) * 4.0, bare: true });
                    dug += len / n as f32;
                }
            }
            while next < along + len && self.has("steel") && self.sh.size != "landing" {
                let p = s[0] + d * (next - along);
                let q = p + Vec2::new(-d.y, d.x) * wide * if side % 2 == 0 { 1.0 } else { -1.0 };
                if self.y.land.height(q.x, q.y) < self.sea - 1.5 {
                    let seed = side as u64;
                    self.y.plan.objects.push(Object { kind: "buoy".into(), pos: [r2(q.x), r2(self.sea), r2(q.y)], yaw_deg: 0.0, size: [2.2, 6.0, 2.2], colors: vec![if side % 2 == 0 { [0.05, 0.45, 0.2] } else { [0.75, 0.1, 0.08] }], seed, ..Default::default() });
                }
                side += 1;
                next += if side % 2 == 0 { 420.0 } else { 40.0 };
            }
            along += len;
        }
        if dug > 0.0 {
            self.y.fac.notes.push(format!("{dug:.0} m of the way in is dredged to {need:.0} m."));
        }
        if let Some(e) = line.last() {
            let d = (*e - line[line.len() - 2]).normalize_or(Vec2::X);
            let q = *e + Vec2::new(-d.y, d.x) * 600.0;
            self.y.fac.anchorage = Some([r2(q.x), r2(q.y), 400.0]);
        }
    }
}

/// Loading places by quay, for the tools.
pub fn quays(l: &[Loading]) -> impl Iterator<Item = &Loading> {
    l.iter().filter(|l| l.kind == "quay")
}
