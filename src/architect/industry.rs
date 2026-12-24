//! Industrial zones: which works a place has at its time, what they make and need, and how each lays out its plot.
//!
//! The frame's `u` runs along the zone's road. Plots line it on both sides (large zones have two roads and a cross
//! road at each end); every plot has a hall with its front to the road, a yard with loading docks reached from the
//! side, and the things its trade is known by: chimneys and coal for a steam mill, columns, tanks and a flare for a
//! refinery, silos for a flour mill, stacked logs for a sawmill. Works that need the sea come first beside a port,
//! those that need speed beside an airport.

use super::epoch;
use super::geom::r2;
use super::rules::RuleSet;
use super::settlement::SettlementPlan;
use super::sites::{livery, Firm, Frame, SiteOptions, Yard};
use super::terrain::Ground;
use glam::Vec2;

pub const SIZES: [&str; 3] = ["small", "medium", "large"];

pub struct Works {
    /// Also the kind of name it gets (rules/architect/names.json).
    pub kind: &'static str,
    /// Exists from (and until) these technology levels.
    pub from: f32,
    pub until: f32,
    /// Its hall, a key of buildings.json, with the front and depth it wants in metres (modern size).
    pub hall: &'static str,
    pub size: [f32; 2],
    pub floors: u32,
    pub makes: &'static [&'static str],
    pub needs: &'static [&'static str],
    /// Tonnes a day out of a modern works; earlier ones make a tenth or less.
    pub tonnes: f32,
    /// How much it wants to be at a port, an airport, or in the town.
    pub at: [f32; 3],
    /// What stands in its yard.
    pub yard: &'static str,
}

const fn w(kind: &'static str, from: f32, until: f32, hall: &'static str, size: [f32; 2], floors: u32, makes: &'static [&'static str], needs: &'static [&'static str], tonnes: f32, at: [f32; 3], yard: &'static str) -> Works {
    Works { kind, from, until, hall, size, floors, makes, needs, tonnes, at, yard }
}

pub const WORKS: [Works; 26] = [
    w("pottery_works", 0.8, 6.5, "smithy", [16.0, 10.0], 1, &["pottery", "bricks"], &["clay", "timber"], 90.0, [0.6, 0.0, 0.8], "kilns"),
    w("steelworks", 1.6, 5.3, "smithy", [16.0, 10.0], 1, &["iron"], &["ore", "charcoal"], 60.0, [0.7, 0.0, 0.8], "forge"),
    w("sawmill", 1.0, 10.0, "barn", [34.0, 16.0], 1, &["timber"], &["logs"], 220.0, [0.9, 0.0, 0.7], "timber"),
    w("textile_mill", 1.5, 4.6, "barn", [24.0, 12.0], 2, &["cloth"], &["wool", "dye"], 20.0, [0.5, 0.0, 0.8], "carts"),
    w("textile_mill", 4.7, 7.5, "factory", [70.0, 38.0], 4, &["cloth"], &["cotton", "coal"], 160.0, [0.7, 0.0, 1.0], "coal"),
    w("steelworks", 5.3, 10.0, "works_hall", [130.0, 62.0], 1, &["steel"], &["ore", "coal", "limestone"], 4500.0, [1.0, 0.0, 0.4], "steel"),
    w("foundry", 4.7, 10.0, "factory", [64.0, 38.0], 1, &["castings"], &["steel", "coal"], 260.0, [0.6, 0.1, 0.8], "coal"),
    w("machine_works", 4.8, 10.0, "factory", [74.0, 42.0], 1, &["machinery"], &["steel", "castings"], 180.0, [0.6, 0.4, 1.0], "crates"),
    w("brewery", 2.4, 10.0, "barn", [36.0, 18.0], 2, &["beer"], &["grain", "water"], 260.0, [0.3, 0.0, 1.0], "barrels"),
    w("food_plant", 1.5, 4.6, "barn", [24.0, 13.0], 1, &["flour", "bread"], &["grain"], 40.0, [0.6, 0.0, 0.9], "carts"),
    w("food_plant", 4.7, 10.0, "factory", [76.0, 44.0], 2, &["food"], &["grain", "sugar"], 420.0, [0.9, 0.5, 0.9], "silo"),
    w("cannery", 5.0, 10.0, "factory", [56.0, 32.0], 1, &["tinned fish"], &["fish", "steel"], 140.0, [1.0, 0.0, 0.3], "crates"),
    w("paper_mill", 4.7, 10.0, "factory", [84.0, 36.0], 1, &["paper"], &["logs", "chemicals"], 600.0, [0.8, 0.0, 0.6], "timber"),
    w("cement", 5.0, 10.0, "works_hall", [60.0, 34.0], 1, &["cement"], &["limestone", "coal"], 1800.0, [0.9, 0.0, 0.5], "cement"),
    w("chemicals", 5.0, 10.0, "factory", [58.0, 34.0], 1, &["chemicals"], &["fuel", "salt"], 900.0, [0.9, 0.0, 0.5], "chemicals"),
    w("refinery", 5.9, 10.0, "office_block", [34.0, 14.0], 2, &["fuel", "tar"], &["crude oil"], 9000.0, [1.0, 0.0, 0.1], "refinery"),
    w("vehicle_plant", 6.2, 10.0, "works_hall", [150.0, 72.0], 1, &["cars"], &["steel", "electronics", "glass"], 1400.0, [0.8, 0.5, 0.8], "cars"),
    w("vehicle_plant", 4.0, 6.1, "barn", [30.0, 15.0], 1, &["wagons"], &["timber", "iron"], 30.0, [0.3, 0.0, 0.9], "carts"),
    w("aircraft_maker", 6.2, 10.0, "hangar", [96.0, 66.0], 1, &["aircraft"], &["aluminium", "electronics"], 60.0, [0.1, 1.2, 0.1], "crates"),
    w("electronics_plant", 6.6, 10.0, "office_block", [70.0, 34.0], 3, &["electronics"], &["chemicals", "glass"], 90.0, [0.2, 1.0, 0.7], "clean"),
    w("freight", 7.0, 10.0, "warehouse", [140.0, 74.0], 1, &["parcels"], &["containers", "parcels"], 1600.0, [1.0, 1.1, 0.8], "docks"),
    w("warehouse", 7.6, 10.0, "warehouse", [170.0, 86.0], 1, &["parcels", "food"], &["containers"], 2200.0, [1.0, 1.0, 0.8], "docks"),
    w("warehouse", 4.7, 7.5, "warehouse", [58.0, 28.0], 4, &["crates"], &["crates"], 220.0, [1.0, 0.4, 0.8], "crates"),
    w("data_center", 7.9, 10.0, "data_center", [92.0, 48.0], 2, &["data"], &["electricity"], 1.0, [0.2, 0.6, 0.5], "clean"),
    w("recycling", 6.6, 10.0, "warehouse", [62.0, 34.0], 1, &["scrap"], &["waste"], 700.0, [0.7, 0.1, 0.7], "scrap"),
    w("freight", 1.0, 5.9, "barn", [22.0, 11.0], 1, &["goods"], &["goods"], 30.0, [1.0, 0.0, 0.7], "carts"),
];

/// What a zone of this size has: the works at this technology, best placed first, mixed by the seed.
pub fn choose(tech: f32, opt: &SiteOptions, n: usize) -> Vec<&'static Works> {
    let there: Vec<&Works> = WORKS.iter().filter(|w| tech >= w.from && tech <= w.until + 0.09).collect();
    if !opt.industries.is_empty() {
        let own: Vec<&Works> = opt.industries.iter().filter_map(|k| there.iter().find(|w| w.kind == k).copied()).collect();
        if !own.is_empty() {
            return own.iter().cycle().take(n.max(own.len())).copied().collect();
        }
    }
    let i = match opt.beside.as_str() { "port" => 0, "airport" => 1, _ => 2 };
    let mut l: Vec<(f32, &Works)> = there.iter().enumerate().map(|(k, w)| (w.at[i] + 0.55 * (super::geom::hash_str(&format!("{}{k}", opt.seed)) % 1000) as f32 / 1000.0, *w)).filter(|(s, w)| *s > 0.45 && w.at[i] > 0.05).collect();
    l.sort_by(|a, b| b.0.total_cmp(&a.0));
    // one refinery or steelworks is plenty; stores and hauliers may repeat
    let twice: Vec<&Works> = l.iter().map(|x| x.1).filter(|w| matches!(w.kind, "freight" | "warehouse" | "machine_works" | "food_plant" | "pottery_works" | "sawmill")).collect();
    let mut out: Vec<&Works> = l.iter().map(|x| x.1).collect();
    while out.len() < n && !twice.is_empty() {
        out.extend(twice.iter());
    }
    out.truncate(n);
    out
}

fn scale(tech: f32) -> f32 {
    if tech >= 6.8 { 1.0 } else if tech >= 4.7 { 0.72 } else { 1.0 }
}

/// Width and depth of a works' plot.
fn plot(w: &Works, tech: f32) -> [f32; 2] {
    let k = scale(tech);
    let (a, b) = (w.size[0] * k, w.size[1] * k);
    if tech < 4.7 {
        return [a + 20.0, 44.0];
    }
    match w.yard {
        "refinery" => [250.0 * k.max(0.8), 170.0],
        "steel" => [a + 90.0, 170.0],
        "cement" | "chemicals" => [a + 70.0, 130.0],
        "docks" => [a + 40.0, 165.0],
        _ => [a + 46.0, if tech >= 6.8 { 130.0 } else { 100.0 }],
    }
}

pub struct Shape {
    pub size: String,
    pub works: Vec<&'static Works>,
    pub width: f32,
    pub deep: f32,
    /// Plot rows' depth and the roads they lie along.
    pub row: f32,
    pub spines: Vec<f32>,
}

pub fn size_for(people: u32) -> &'static str {
    match people { 0..=20_000 => "small", 20_001..=400_000 => "medium", _ => "large" }
}

pub fn shape(tech: f32, opt: &SiteOptions) -> Shape {
    let size = match opt.size.as_str() {
        s if SIZES.contains(&s) => s,
        _ => size_for(opt.population),
    };
    let n = match size { "small" => 5, "medium" => 11, _ => 20 };
    let works = choose(tech, opt, n);
    let row = works.iter().map(|w| plot(w, tech)[1]).fold(40.0, f32::max);
    let road = if tech >= 4.7 { 13.0 } else { 6.0 };
    let spines: Vec<f32> = if size == "large" { vec![-(row + road), row + road] } else { vec![0.0] };
    let rows = spines.len() * 2;
    // rows of equal length: the widest plots first, each to the shortest row
    let mut len = vec![0.0f32; rows];
    for w in sorted(&works, tech) {
        let i = (0..rows).min_by(|a, b| len[*a].total_cmp(&len[*b])).unwrap_or(0);
        len[i] += plot(w, tech)[0] + 8.0;
    }
    let width = len.iter().copied().fold(0.0, f32::max) + if tech >= 4.7 { 70.0 } else { 30.0 };
    Shape { size: size.into(), works, width, deep: rows as f32 * (row + road) + 12.0, row, spines }
}

fn sorted(l: &[&'static Works], tech: f32) -> Vec<&'static Works> {
    let mut l = l.to_vec();
    l.sort_by(|a, b| plot(b, tech)[0].total_cmp(&plot(a, tech)[0]));
    l
}

pub fn plan(land: &dyn Ground, rs: &RuleSet, opt: &SiteOptions, o: Vec2, dir: Vec2, v_side: f32) -> SettlementPlan {
    let tech = rs.technology;
    let sh = shape(tech, opt);
    let mut y = Yard::new(land, rs, opt, "industrial", Frame::new(o, dir, v_side));
    y.fac.size = sh.size.clone();
    let mut n = y.name("place", "zone");
    if !n.lore {
        n.name = format!("{} {}", n.name, if tech >= 6.8 { "Industrial Estate" } else if tech >= 4.7 { "Works" } else { "Yards" });
    }
    y.fac.name = n;
    let (hw, hd) = (sh.width * 0.5, sh.deep * 0.5);
    let wl = land.water_level() + 1.5;
    let ((a, da), (b, db)) = (y.level([-hw, 0.0], [-hd, hd], wl), y.level([0.0, hw], [-hd, hd], wl));
    let (mid, grade) = ((a + b) * 0.5, ((b - a) / hw).clamp(-0.008, 0.008));
    y.pad([-hw - 8.0, hw + 8.0], [-hd, hd], [r2(mid - grade * (hw + 8.0)), r2(mid + grade * (hw + 8.0))], (da.max(db) * 3.0).clamp(14.0, 110.0), true);
    y.fac.elevation_m = r2(mid);
    y.fac.notes.push(format!("{:.0} x {:.0} m for {} works; the deepest cut or fill is {:.0} m.", sh.width, sh.deep, sh.works.len(), da.max(db)));
    let road = if tech >= 4.7 { 13.0 } else { 6.0 };
    let rows = sh.spines.len() * 2;
    let mut at = vec![-hw + if tech >= 4.7 { 36.0 } else { 12.0 }; rows];
    let mut trucks = 0.0;
    for (i, w) in sorted(&sh.works, tech).into_iter().enumerate() {
        let r = (0..rows).min_by(|a, b| at[*a].total_cmp(&at[*b])).unwrap_or(0);
        let [pw, pd] = plot(w, tech);
        let side = if r % 2 == 0 { -1.0 } else { 1.0 };
        let spine = sh.spines[r / 2];
        let p = Plot { s: [at[r], at[r] + pw], t0: spine + side * road, q: side, d: pd };
        trucks += works(&mut y, w, &p, &format!("{}{}", w.kind, i + 1));
        at[r] += pw + 8.0;
    }
    // the roads: a spine along each pair of rows, joined at both ends
    let class = y.class(if tech >= 4.7 { "freight" } else { "service" });
    let x = hw - 10.0;
    for t in &sh.spines {
        y.road(&class, &[(-x, *t), (x, *t)], "spine");
    }
    if sh.spines.len() > 1 {
        for e in [-1.0f32, 1.0] {
            y.road(&class, &[(e * x, sh.spines[0]), (e * x, sh.spines[1])], "cross");
        }
    }
    // out at the end nearer the town, or at both if the traffic asks for it
    let near = opt.town_at.map_or(-1.0, |t| if y.f.local(t).x < 0.0 { -1.0 } else { 1.0f32 });
    let ends: Vec<f32> = if trucks > 600.0 || sh.spines.len() > 1 { vec![near, -near] } else { vec![near] };
    for (i, e) in ends.iter().enumerate() {
        y.road(&class, &[(e * x, 0.0), (e * (hw + 26.0), 0.0)], "exit");
        let out = y.f.dir(*e, 0.0);
        let share = 1.0 / ends.len() as f32;
        let jobs: f32 = y.plan.buildings.iter().map(|b| b.jobs as f32).sum();
        y.gate(&format!("gate{}", i + 1), (e * (hw + 26.0), 0.0), out, "freight", trucks * share, (trucks + jobs * 1.2) * share);
    }
    y.fac.noise = if tech >= 4.7 { 0.55 } else { 0.25 };
    y.fac.noise_m = if tech >= 4.7 { 500.0 } else { 120.0 };
    let c = y.f.at(0.0, 0.0);
    y.fac.keep_clear.push([r2(c.x), r2(c.y), r2(hw.max(hd))]);
    y.finish()
}

/// A plot beside the road: `t0` is its edge at the road, `q` the way it runs from there, `d` its depth.
struct Plot {
    s: [f32; 2],
    t0: f32,
    q: f32,
    d: f32,
}

impl Plot {
    fn t(&self, back: f32) -> f32 {
        self.t0 + self.q * back
    }
    fn range(&self, a: f32, b: f32) -> [f32; 2] {
        let (a, b) = (self.t(a), self.t(b));
        [a.min(b), a.max(b)]
    }
}

/// Lay out one works. Returns its lorry movements a day.
fn works(y: &mut Yard, w: &Works, p: &Plot, id: &str) -> f32 {
    let tech = y.rs.technology;
    let k = scale(tech);
    let (out, back) = (y.f.dir(0.0, -p.q), y.f.dir(0.0, p.q));
    let along = y.f.dir(1.0, 0.0);
    let [hw, hd] = [w.size[0] * k, w.size[1] * k];
    let (s0, s1) = (p.s[0], p.s[1]);
    let steam = tech >= 4.7;
    let modern = tech >= 6.8;
    let n = y.name(w.kind, id);
    let cols = livery(&n);
    let tonnes = w.tonnes * if modern { 1.0 } else if steam { 0.12 } else { 0.03 };
    let front = if modern { 26.0 } else if steam { 12.0 } else { 6.0 };
    // the hall at one side of the plot, its yard at the other
    let hs = s0 + 6.0 + hw * 0.5;
    let hall = y.building(w.hall, (hs, p.t(front + hd * 0.5)), out, hw, hd, w.floors);
    y.title(hall, &n);
    let mut own: Vec<usize> = hall.into_iter().collect();
    let ys = [hs + hw * 0.5 + 4.0, s1 - 4.0];
    let ym = (ys[0] + ys[1]) * 0.5;
    let yw = ys[1] - ys[0];
    let behind = front + hd;
    let hard = if modern { "concrete" } else if steam { "setts" } else { "dirt" };
    y.pave("yard", hard, [s0 + 2.0, s1 - 2.0], p.range(front * 0.6, p.d - 3.0), 1);
    if steam {
        // the way in from the road
        y.pave("yard", if modern { "asphalt" } else { "setts" }, [ym - 5.0, ym + 5.0], p.range(-9.0, front), 1);
    }
    let own_list = |l: &[&str]| -> Vec<String> { l.iter().map(|s| s.to_string()).collect() };
    let (makes, needs) = (own_list(w.makes), own_list(w.needs));
    if modern {
        // staff cars in front
        y.pave("parking", "asphalt", [s0 + 8.0, hs + hw * 0.5 - 6.0], p.range(3.0, front - 6.0), 2);
        let (a, b) = (s0 + 10.0, hs + hw * 0.5 - 8.0);
        for i in 0..=((b - a) / 2.6) as i32 {
            let s = a + i as f32 * 2.6;
            y.line((s, p.t(4.0)), (s, p.t(9.0)), 0.1, "white");
        }
    }
    // docks for lorries along the back, or the yard side of the hall
    let docks = if modern { (hw / if w.yard == "docks" { 9.0 } else { 26.0 }).clamp(1.0, 16.0) as i32 } else { 1 };
    for i in 0..docks {
        let (at, face) = if modern { ((s0 + 6.0 + hw * (i as f32 + 0.5) / docks as f32, p.t(behind + 10.0)), out) } else { ((ym, p.t(front + hd * 0.5)), back) };
        y.loading(&format!("{id}-dock{}", i + 1), "truck_dock", at, if modern { back } else { face }, if modern { [3.6, 18.0] } else { [3.0, 8.0] }, &n.name, &makes, &needs, tonnes / docks as f32);
        if modern && behind + 26.0 < p.d {
            for e in [-1.9f32, 1.9] {
                y.line((at.0 + e, p.t(behind + 2.0)), (at.0 + e, p.t(behind + 18.0)), 0.12, "yellow");
            }
            y.text((at.0, p.t(behind + 20.5)), out, 1.6, "yellow", &format!("{}", i + 1));
            if y.rng.chance(0.5) {
                y.put("lorry", (at.0, p.t(behind + 9.6)), back, [2.55, 4.0, 16.5]).colors = cols.clone();
            }
        }
    }
    let deep = p.d - 6.0;
    match w.yard {
        "kilns" => {
            for i in 0..3 {
                y.put("kiln", (s0 + 8.0 + i as f32 * 8.5, p.t(deep - 8.0)), out, [5.2, 5.6, 5.2]);
            }
            y.put(if tech < 3.0 { "amphorae" } else { "crates" }, (ym, p.t(20.0)), along, [2.9, 1.0, 2.9]);
            y.put("logs", (ym, p.t(30.0)), along, [2.8, 1.5, 4.0]);
        }
        "forge" => {
            y.put("kiln", (s0 + 9.0, p.t(deep - 7.0)), out, [4.4, 6.4, 4.4]);
            y.put("heap", (s0 + 20.0, p.t(deep - 6.0)), out, [6.0, 2.2, 6.0]).colors = vec![[0.1, 0.09, 0.08]];
            y.put("heap", (ym, p.t(20.0)), out, [5.0, 1.8, 5.0]).colors = vec![[0.4, 0.2, 0.13]];
        }
        "timber" => {
            let rows = ((deep - behind - 8.0) / 9.0).max(1.0) as i32;
            for i in 0..rows {
                for j in 0..((s1 - s0 - 12.0) / 13.0) as i32 {
                    let kind = if (i + j) % 3 == 0 && steam { "pallets" } else { "logs" };
                    y.put(kind, (s0 + 12.0 + j as f32 * 13.0, p.t(behind + if modern { 30.0 } else { 6.0 } + i as f32 * 9.0)), along, [4.0, 2.4, 10.0]);
                }
                if modern && i as f32 * 9.0 + behind + 44.0 > deep {
                    break;
                }
            }
        }
        "carts" => {
            for i in 0..2 {
                y.put("lorry", (ym, p.t(16.0 + i as f32 * 9.0)), along, [2.0, 2.0, 5.5]);
            }
            y.put("sacks", (ym, p.t(34.0)), along, [2.2, 1.1, 2.0]);
        }
        "coal" => {
            chimney(y, (ys[0] + 4.0, p.t(front + hd * 0.75)), modern);
            let r = (yw * 0.7).min(22.0);
            y.put("heap", (ym, p.t(behind + 6.0 + r * 0.5)), along, [r, r * 0.34, r * 1.1]);
            y.put("wagon", (ys[1] - 4.0, p.t(front + 16.0)), out, [2.9, 4.0, 8.0]);
        }
        "steel" => {
            for i in 0..3 {
                chimney(y, (ys[0] + 8.0 + i as f32 * 14.0, p.t(front + 16.0)), modern);
            }
            // blast furnaces are columns with a belt that feeds them
            for i in 0..2 {
                let s = ys[0] + 16.0 + i as f32 * 32.0;
                y.put("column", (s, p.t(behind - 8.0)), out, [11.0, 46.0, 11.0]);
                y.put("conveyor", (s, p.t(behind + 22.0)), out, [2.6, 34.0, 46.0]);
            }
            for (i, c) in [[0.08, 0.08, 0.085], [0.36, 0.17, 0.11], [0.6, 0.58, 0.54]].iter().enumerate() {
                let l = (s1 - s0 - 30.0) / 3.0;
                y.put("heap", (s0 + 12.0 + l * (i as f32 + 0.5), p.t(deep - 16.0)), along, [26.0, 9.5, l - 6.0]).colors = vec![*c];
            }
            if y.has("container") {
                y.put("cooling_tower", (s1 - 28.0, p.t(deep - 58.0)), out, [40.0, 52.0, 40.0]);
            }
        }
        "silo" => {
            let z = if modern { [22.5, 32.0, 30.0] } else { [15.0, 20.0, 15.0] };
            y.put("silo", (ym.max(ys[0] + z[0] * 0.5), p.t(front + 24.0)), out, z).text = n.name.clone();
            y.put("pallets", (ym, p.t(behind + 14.0)), along, [7.5, 3.0, 8.4]);
        }
        "cement" => {
            y.put("silo", (ys[0] + 14.0, p.t(front + 26.0)), out, [22.5, 38.0, 30.0]).text = n.name.clone();
            y.put("conveyor", (ys[0] + 14.0, p.t(front + 62.0)), out, [2.6, 30.0, 42.0]);
            chimney(y, (ys[1] - 10.0, p.t(front + 20.0)), modern);
            for i in 0..3 {
                y.put("heap", (s0 + 18.0 + i as f32 * 32.0, p.t(deep - 14.0)), along, [24.0, 8.0, 26.0]).colors = vec![[0.62, 0.6, 0.56]];
            }
        }
        "barrels" => {
            for i in 0..4 {
                y.put(if modern { "pallets" } else { "barrels" }, (ym, p.t(front + 6.0 + i as f32 * 8.0)), along, [3.9, 1.8, 3.9]);
            }
            if steam {
                chimney(y, (ys[1] - 6.0, p.t(behind + 10.0)), modern);
            }
            if modern {
                for i in 0..3 {
                    y.put("tank", (ys[0] + 5.0 + i as f32 * 9.0, p.t(behind + 26.0)), out, [6.5, 12.0, 6.5]).text = n.name.clone();
                }
            }
        }
        "chemicals" => {
            for i in 0..3 {
                let h = 24.0 + 8.0 * i as f32;
                y.put("column", (ys[0] + 10.0 + i as f32 * 15.0, p.t(front + 16.0)), out, [3.6, h, 3.6]);
            }
            y.put("pipe_rack", (ys[0] + 28.0, p.t(front + 32.0)), along, [6.0, 7.0, 50.0]);
            for i in 0..3 {
                y.put("tank", (ys[0] + 10.0 + i as f32 * 19.0, p.t(front + 50.0)), out, [14.0, 11.0, 14.0]).text = n.name.clone();
            }
            y.put("sphere_tank", (ys[0] + 14.0, p.t(front + 74.0)), out, [14.0, 16.5, 14.0]);
        }
        "refinery" => refinery(y, p, front, hd, &n.name, &cols),
        "cars" => {
            // the day's cars in rows behind the plant
            let mut t = behind + 34.0;
            while t + 6.0 < deep {
                y.line((s0 + 8.0, p.t(t)), (s1 - 8.0, p.t(t)), 0.12, "white");
                for i in 0..((s1 - s0 - 18.0) / 2.8) as i32 {
                    let s = s0 + 9.0 + i as f32 * 2.8;
                    y.line((s, p.t(t)), (s, p.t(t + 5.2)), 0.1, "white");
                }
                t += 5.2;
            }
        }
        "scrap" => {
            for i in 0..4 {
                let c = [[0.35, 0.25, 0.2], [0.45, 0.45, 0.47], [0.3, 0.36, 0.42], [0.5, 0.4, 0.25]][i];
                y.put("heap", (s0 + 14.0 + i as f32 * 21.0, p.t(deep - 14.0)), along, [16.0, 6.5, 18.0]).colors = vec![c];
            }
            y.put("portal_crane", (ym, p.t(behind + 14.0)), back, [8.0, 20.0, 22.0]).colors = vec![[0.8, 0.5, 0.1]];
        }
        "clean" => {
            for i in 0..3 {
                y.put("transformer", (ys[0] + 5.0 + i as f32 * 8.0, p.t(behind + 18.0)), out, [5.5, 5.0, 4.5]);
            }
        }
        "docks" => {
            for i in 0..((s1 - s0 - 20.0) / 22.0) as i32 {
                if y.rng.chance(0.6) {
                    y.put("container_stack", (s0 + 16.0 + i as f32 * 22.0, p.t(deep - 9.0)), out, [5.2, 2.6, 12.5]);
                }
            }
            if y.has("computing") {
                let i = y.building("office_block", (ym.max(ys[0] + 13.0), p.t(front + 10.0)), out, 24.0, 14.0, 3);
                own.extend(i);
            }
        }
        _ => {
            for i in 0..5 {
                let kind = ["crates", "pallets", "crates", "barrels", "pallets"][i];
                y.put(kind, (ym + if i % 2 == 0 { -3.0 } else { 4.0 }, p.t(front + 6.0 + i as f32 * 9.0)), along, [4.4, if steam { 2.7 } else { 1.0 }, 4.4]);
            }
            if steam && !modern {
                chimney(y, (ys[0] + 4.0, p.t(behind + 8.0)), false);
            }
        }
    }
    if steam {
        let [a, b] = p.range(1.0, p.d - 1.0);
        let gap = [(ym, if yw > 10.0 { 11.0 } else { 7.0 })];
        // (the open side of the fence faces the road)
        if p.q < 0.0 { y.fence([s0, s1], [a, b], &gap) } else { y.fence([s0, s1], [b, a], &gap) }
    }
    if y.has("electricity") {
        y.put("lamp_mast", (ym + 7.0, p.t(front * 0.5)), along, [0.4, 8.0, 2.0]);
    }
    let c = y.f.at((s0 + s1) * 0.5, p.t(p.d * 0.5));
    y.fac.firms.push(Firm { id: id.into(), name: n, kind: w.kind.into(), pos: c.into(), makes, needs, buildings: own });
    y.fac.freight_t_per_day += tonnes;
    let load = if modern { 18.0 } else if y.has("motor_road") { 5.0 } else { 0.9 };
    // goods in weigh about as much as goods out; heavy works send most by rail, pipe or ship
    let by_road = if tonnes > 3000.0 { 0.25 } else if y.has("rail") { 0.7 } else { 1.0 };
    tonnes * 2.0 * by_road / load * 2.0
}

fn chimney(y: &mut Yard, at: (f32, f32), modern: bool) {
    let face = y.f.dir(0.0, 1.0);
    let h = y.rng.range(if modern { [45.0, 80.0] } else { [28.0, 44.0] });
    y.put("chimney", at, face, [h * 0.09, h, h * 0.09]);
}

fn refinery(y: &mut Yard, p: &Plot, front: f32, office: f32, name: &str, cols: &[[f32; 3]]) {
    let (out, along) = (y.f.dir(0.0, -p.q), y.f.dir(1.0, 0.0));
    let (s0, s1) = (p.s[0], p.s[1]);
    // process units along two pipe racks
    let us = s0 + 66.0;
    let ue = s1 - 14.0;
    for (r, t) in [front + 10.0, front + 58.0].into_iter().enumerate() {
        y.put("pipe_rack", ((us + ue) * 0.5, p.t(t + 18.0)), along, [7.0, 8.0, ue - us]);
        let n = ((ue - us) / 15.0) as i32;
        for i in 0..n {
            let s = us + (i as f32 + 0.5) * (ue - us) / n as f32;
            let h = y.rng.range([18.0, 52.0]);
            let d = y.rng.range([2.6, 5.4]);
            match (i + r as i32) % 5 {
                3 => { y.put("sphere_tank", (s, p.t(t + 5.0)), out, [11.0, 13.0, 11.0]); }
                4 => { y.put("chimney", (s, p.t(t + 5.0)), out, [3.4, 48.0, 3.4]); }
                _ => { y.put("column", (s, p.t(t + 5.0)), out, [d, h, d]); }
            }
        }
    }
    y.put("flare", (s1 - 12.0, p.t(p.d - 16.0)), out, [3.0, 62.0, 3.0]);
    // the tank farm behind
    let (a, b) = (s0 + 18.0, s1 - 40.0);
    let n = ((b - a) / 32.0) as i32;
    for i in 0..n {
        let o = y.put("tank", (a + (i as f32 + 0.5) * (b - a) / n as f32, p.t(p.d - 24.0)), out, [25.0, 14.0, 25.0]);
        o.colors = vec![[0.88, 0.89, 0.88], cols[0]];
        o.text = name.into();
    }
    for i in 0..3 {
        let s = s0 + 12.0 + i as f32 * 12.0;
        y.put("shed_roof", (s, p.t(front + office + 24.0)), out, [6.0, 5.6, 13.0]);
        y.put("tank_lorry", (s, p.t(front + office + 24.0)), out, [2.55, 3.5, 12.0]).colors = cols.to_vec();
    }
}
