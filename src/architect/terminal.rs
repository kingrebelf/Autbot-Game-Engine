//! The inside of airport terminals and piers: laid out as people and bags move through them, not packed from a
//! list of rooms.
//!
//! - A field's clubhouse: booking hall with a counter, scales and a blackboard, wireless room, tea room, customs.
//! - A regional terminal: check-in along the hall, baggage room behind it, security, departure lounge with shops,
//!   baggage claim and customs on the arrivals side; upstairs gates where aircraft have bridges.
//! - A big one: check-in islands in a tall hall, up the escalators through security into the shops and lounges and on
//!   to the piers; arrivals come down to passport control, the carousels and out past customs.
//!
//! What there is follows the year: passports from 1915, screening from 1973, belts, flap boards and screens in their
//! time. Frame as in floorplan.rs: x across the front, z from the kerb (0) to the apron (depth).

use super::fittings_transport as fit;
use super::floorplan::{BuildingPlan, Door, Flight, Input, Item, Landing, Level, Railing, Room, Stair, Window, SLAB_M};
use super::geom::{hash_str, Axis, Rect, Rng};
use super::names::{self, Name, Place};
use super::rules::RuleSet;
use glam::Vec2;

/// What the airport round the building says about it.
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// The plan it stands in, for the names of its shops ("<plan>/<shop>").
    pub site: String,
    pub airport: String,
    pub town: String,
    pub airlines: Vec<Name>,
    /// Middles of the piers along the back wall.
    pub piers: Vec<f32>,
    /// Gates by name and where their aircraft stand, in the building's frame.
    pub gates: Vec<(String, Vec2)>,
}

/// Whether this file plans the building.
pub fn plans(building: &str) -> bool {
    matches!(building, "airport_terminal" | "airport_pier")
}

/// Storey height of a terminal this wide.
pub fn storey(width: f32, usual: f32) -> f32 {
    if width < 40.0 { 3.7 } else { usual }
}

/// The room whose finishes a room of these buildings gets (interior.rs).
pub fn finish_like(kind: &str) -> &str {
    match kind {
        "check_in_hall" | "departures" | "arrivals_hall" | "baggage_claim" | "passport_hall" | "screening" | "gates" | "gallery" => "concourse",
        "duty_free" => "shop",
        "airline_lounge" | "wireless_room" | "customs" => "office",
        "baggage_hall" | "ramp_services" => "warehouse_floor",
        "tea_room" => "taproom",
        k => k,
    }
}

const YELLOW: [f32; 3] = [0.98, 0.78, 0.08];
const BLACK: [f32; 3] = [0.04, 0.04, 0.045];
const WHITE: [f32; 3] = [0.96, 0.96, 0.95];
const SLATE: [f32; 3] = [0.16, 0.2, 0.26];

struct T<'a> {
    rs: &'a RuleSet,
    info: Info,
    place: Place,
    p: BuildingPlan,
    r: Rng,
    /// Half an inner wall; the outer wall.
    ti: f32,
    te: f32,
    y: i32,
}

pub fn plan(rs: &RuleSet, inp: &Input, info: &Info) -> Result<BuildingPlan, String> {
    let bt = rs.buildings.get(&inp.building).ok_or("unknown building")?;
    let pier = inp.building == "airport_pier";
    let (w, d) = (inp.width.unwrap_or(if pier { 24.0 } else { 90.0 }), inp.depth.unwrap_or(if pier { 170.0 } else { 34.0 }));
    if w < 18.0 || d < 9.0 {
        return Err(format!("a terminal needs at least 18 x 9 m, not {w:.0} x {d:.0}"));
    }
    let floors = inp.floors.unwrap_or(if pier || w >= 170.0 { 2 } else { 1 }).clamp(1, 2);
    let fh = if pier { bt.floor_height_m } else { storey(w, bt.floor_height_m) };
    let mut info = info.clone();
    let place = Place::of(rs, &info.town);
    if info.airlines.is_empty() {
        info.airlines = names::several("airline", if w < 40.0 { 1 } else if w < 170.0 { 3 } else { 6 }, inp.seed, &place);
    }
    if info.site.is_empty() {
        info.site = "airport".into();
    }
    if info.airport.is_empty() {
        info.airport = names::company("airport", inp.seed, &place).name;
    }
    if info.piers.is_empty() && w >= 170.0 {
        info.piers = vec![-w * 0.32, w * 0.32].into_iter().map(|x| x + w * 0.5).collect();
    }
    let ir = &rs.interior;
    let mut t = T {
        rs,
        info,
        place,
        p: BuildingPlan {
            name: String::new(),
            technology: 0.0,
            building: inp.building.clone(), label: bt.label.clone(), plan: "terminal".into(), width: w, depth: d, floors, floor_height_m: fh, exterior_wall_m: ir.exterior_wall_m, interior_wall_m: ir.interior_wall_m,
            occupants: (w * d * floors as f32 / 8.0) as u32, bedrooms: 0, wcs_required: 0,
            levels: (0..floors).map(|i| Level { index: i, y: i as f32 * fh, rooms: vec![], doors: vec![], windows: vec![], items: vec![], railings: vec![], voids: vec![], void_r: vec![] }).collect(),
            stairs: vec![], notes: vec![], is_unit: false, tier: inp.tier.clone(), seed: inp.seed, is_public: true, year: rs.year,
        },
        r: Rng::new(inp.seed ^ 0xa1f),
        ti: ir.interior_wall_m * 0.5,
        te: ir.exterior_wall_m,
        y: rs.year,
    };
    match () {
        _ if pier => t.pier(),
        _ if w < 40.0 => t.clubhouse(),
        _ if w < 170.0 || floors < 2 || d < 55.0 => t.regional(),
        _ => t.international(),
    }
    for l in &mut t.p.levels {
        l.voids = l.void_r.iter().map(|r| r.arr()).collect();
    }
    for l in 0..t.p.levels.len() {
        for r in 0..t.p.levels[l].rooms.len() {
            if matches!(t.p.levels[l].rooms[r].kind.as_str(), "check_in_hall" | "departures" | "arrivals_hall" | "baggage_claim" | "passport_hall" | "gallery" | "gates") {
                t.dress(l, r);
            }
        }
    }
    let blocked = unreachable(&t.p);
    if !blocked.is_empty() {
        return Err(format!("no way to {}", blocked.join(", ")));
    }
    Ok(t.p)
}

/// Rooms and gates nobody can walk to from the front door (or, in a pier, from the terminal), on a grid of 0.3 m.
pub fn unreachable(p: &BuildingPlan) -> Vec<String> {
    const C: f32 = 0.3;
    let (nx, nz) = ((p.width / C) as usize + 1, (p.depth / C) as usize + 1);
    let nl = p.levels.len();
    let mut free = vec![false; nx * nz * nl];
    let at = |l: usize, x: f32, z: f32| l * nx * nz + ((z / C) as usize).min(nz - 1) * nx + ((x / C) as usize).min(nx - 1);
    let fill = |f: &mut Vec<bool>, l: usize, r: [f32; 4], v: bool| {
        // cells whose middle is inside
        let (i0, i1) = (((r[0] / C - 0.5).ceil().max(0.0)) as usize, ((r[2] / C - 0.5).floor().max(-1.0) + 1.0) as usize);
        let (j0, j1) = (((r[1] / C - 0.5).ceil().max(0.0)) as usize, ((r[3] / C - 0.5).floor().max(-1.0) + 1.0) as usize);
        for j in j0..j1.min(nz) {
            for i in i0..i1.min(nx) {
                f[l * nx * nz + j * nx + i] = v;
            }
        }
    };
    for (li, l) in p.levels.iter().enumerate() {
        for r in &l.rooms {
            fill(&mut free, li, r.rect, true);
        }
        for d in &l.doors {
            let (hw, t) = (d.width * 0.5, p.exterior_wall_m + 0.35);
            fill(&mut free, li, match d.axis { Axis::X => [d.centre - hw, d.at - t, d.centre + hw, d.at + t], Axis::Z => [d.at - t, d.centre - hw, d.at + t, d.centre + hw] }, true);
        }
        for v in &l.void_r {
            fill(&mut free, li, v.arr(), false);
        }
        // a body is 0.3 m from middle to side
        for it in l.items.iter().filter(|i| i.mount_height <= 0.0 && i.kind != "light" && i.height > 0.35) {
            let c = Vec2::new((it.rect[0] + it.rect[2]) * 0.5, (it.rect[1] + it.rect[3]) * 0.5);
            let f = Vec2::from(it.facing);
            let side = f.x.abs() > 0.5;
            let (w, d) = if side { (it.rect[3] - it.rect[1], it.rect[2] - it.rect[0]) } else { (it.rect[2] - it.rect[0], it.rect[3] - it.rect[1]) };
            let boxes = fit::solids(&it.item, [w, it.height, d]).unwrap_or_else(|| vec![(glam::Vec3::ZERO, glam::Vec3::new(w * 0.5, 1.0, d * 0.5))]);
            for (o, h) in boxes.into_iter().filter(|b| b.1.y > 0.1) {
                // the piece's +z is `facing`, its +x is a quarter turn from that
                let r = Vec2::new(f.y, -f.x);
                let m = c + r * o.x + f * o.z;
                let (hx, hz) = if side { (h.z, h.x) } else { (h.x, h.z) };
                fill(&mut free, li, [m.x - hx - 0.25, m.y - hz - 0.25, m.x + hx + 0.25, m.y + hz + 0.25], false);
            }
        }
    }
    let start = p.levels.iter().enumerate().find_map(|(li, l)| if p.building == "airport_pier" { (li + 1 == nl).then_some((li, p.width * 0.5, p.depth - 1.5)) } else { l.doors.iter().find(|d| d.kind == "entrance").map(|d| (li, d.centre, 1.2)) });
    let Some((l0, x0, z0)) = start else { return vec!["the front door".into()] };
    let mut seen = vec![false; free.len()];
    let mut q = vec![at(l0, x0, z0)];
    seen[q[0]] = true;
    // stairs join the storeys: foot and head of each flight
    let joins: Vec<(usize, usize)> = p.stairs.iter().flat_map(|s| s.flights.iter().map(move |f| (s, f))).map(|(s, f)| {
        let c = Vec2::new((f.rect[0] + f.rect[2]) * 0.5, (f.rect[1] + f.rect[3]) * 0.5);
        let d = Vec2::from(f.dir);
        let run = if d.x.abs() > 0.5 { f.rect[2] - f.rect[0] } else { f.rect[3] - f.rect[1] } * 0.5 + 0.6;
        let (a, b) = (c - d * run, c + d * run);
        (at(s.from_level as usize, a.x, a.y), at(s.to_level as usize, b.x, b.y))
    }).collect();
    while let Some(i) = q.pop() {
        let (l, r) = (i / (nx * nz), i % (nx * nz));
        let (x, z) = (r % nx, r / nx);
        let mut go = |j: usize, any: bool| {
            if (free[j] || any) && !seen[j] {
                seen[j] = true;
                q.push(j);
            }
        };
        let b = l * nx * nz;
        if x > 0 { go(b + z * nx + x - 1, false) }
        if x + 1 < nx { go(b + z * nx + x + 1, false) }
        if z > 0 { go(b + (z - 1) * nx + x, false) }
        if z + 1 < nz { go(b + (z + 1) * nx + x, false) }
        for (a, c) in &joins {
            if i == *a { go(*c, true) }
            if i == *c { go(*a, true) }
        }
    }
    let mut out = vec![];
    for (li, l) in p.levels.iter().enumerate() {
        // (what is under a pier's gates opens to the apron alone)
        for r in l.rooms.iter().filter(|r| r.kind != "ramp_services") {
            let (mut n, mut all) = (0, 0);
            for j in ((r.rect[1] / C) as usize)..((r.rect[3] / C) as usize) {
                for i in ((r.rect[0] / C) as usize)..((r.rect[2] / C) as usize) {
                    let k = li * nx * nz + j * nx + i;
                    all += free[k] as u32;
                    n += (free[k] && seen[k]) as u32;
                }
            }
            if (n as f32) < all as f32 * 0.55 {
                out.push(format!("{} (level {li}: {n} of {all} cells)", r.label));
            }
        }
        for it in l.items.iter().filter(|i| i.item == "gate_desk") {
            let f = Vec2::from(it.facing);
            let c = Vec2::new((it.rect[0] + it.rect[2]) * 0.5, (it.rect[1] + it.rect[3]) * 0.5) + f * 1.8;
            if !seen[at(li, c.x.clamp(0.0, p.width), c.y.clamp(0.0, p.depth))] {
                out.push(format!("the desk of {}", it.text.lines().next().unwrap_or("a gate")));
            }
        }
    }
    out
}

const N: [f32; 2] = [0.0, -1.0];
const S: [f32; 2] = [0.0, 1.0];
const E: [f32; 2] = [1.0, 0.0];
const W: [f32; 2] = [-1.0, 0.0];

impl T<'_> {
    fn has(&self, k: &str) -> bool {
        super::epoch::has(self.rs.technology, k)
    }

    /// A room between wall centre lines (outer walls at 0 and the building's size).
    fn room(&mut self, l: usize, kind: &str, label: &str, r: [f32; 4]) -> usize {
        let (w, d) = (self.p.width, self.p.depth);
        let (ti, te) = (self.ti, self.te);
        let q = Rect::new(if r[0] <= 0.01 { te } else { r[0] + ti }, if r[1] <= 0.01 { te } else { r[1] + ti }, if r[2] >= w - 0.01 { w - te } else { r[2] - ti }, if r[3] >= d - 0.01 { d - te } else { r[3] - ti });
        let lv = &mut self.p.levels[l];
        let id = format!("l{l}r{}", lv.rooms.len());
        lv.rooms.push(Room { dept: String::new(), zone: String::new(), id, kind: kind.into(), label: label.into(), rect: q.arr(), area_m2: q.area(), outdoor: false, open: true, lux_target: 200.0, lux_planned: 200.0, lumens: 0.0, unit: None, r: q });
        lv.rooms.len() - 1
    }

    fn rect(&self, l: usize, r: usize) -> [f32; 4] {
        self.p.levels[l].rooms[r].rect
    }

    /// A way between two rooms (None: outside), `open` without a leaf.
    #[allow(clippy::too_many_arguments)]
    fn door(&mut self, l: usize, a: usize, b: Option<usize>, axis: Axis, at: f32, c: f32, w: f32, h: f32, kind: &str) {
        let id = |s: &Self, i: usize| s.p.levels[l].rooms[i].id.clone();
        let (ia, ib) = (id(self, a), b.map_or("outside".into(), |b| id(self, b)));
        let open = matches!(kind, "opening" | "entrance" | "airside");
        let h = h.min(self.p.floor_height_m - SLAB_M - 0.1);
        self.p.levels[l].doors.push(Door { kind: kind.into(), a: ia.clone(), b: ib, axis, at, centre: c, width: w, height: h, open, swing_into: ia });
    }

    /// An outside entrance with its frame.
    fn entrance(&mut self, l: usize, room: usize, front: bool, c: f32, w: f32) {
        let (at, z, f) = if front { (0.0, self.te * 0.5, S) } else { (self.p.depth, self.p.depth - self.te * 0.5, N) };
        let h = if self.p.width < 40.0 { 2.3 } else { 2.8 };
        self.door(l, room, None, Axis::X, at, c, w, h, if front { "entrance" } else { "airside" });
        self.item(l, room, "portal", c, z, [w, 0.3, h], f, "", &[]);
    }

    /// One piece: width along its front, depth, height; its middle on the floor; where it faces.
    #[allow(clippy::too_many_arguments)]
    fn item(&mut self, l: usize, room: usize, item: &str, x: f32, z: f32, s: [f32; 3], facing: [f32; 2], text: &str, colors: &[[f32; 3]]) {
        self.hang(l, room, item, x, z, s, facing, 0.0, text, colors)
    }

    /// The same with its middle at a height above the floor.
    #[allow(clippy::too_many_arguments)]
    fn hang(&mut self, l: usize, room: usize, item: &str, x: f32, z: f32, s: [f32; 3], facing: [f32; 2], mount: f32, text: &str, colors: &[[f32; 3]]) {
        let (hx, hz) = if facing[0].abs() > 0.5 { (s[1] * 0.5, s[0] * 0.5) } else { (s[0] * 0.5, s[1] * 0.5) };
        let body = Rect::new(x - hx, z - hz, x + hx, z + hz);
        let lv = &mut self.p.levels[l];
        let room = lv.rooms[room].id.clone();
        lv.items.push(Item { item: item.into(), kind: if mount > 0.0 { "decor" } else { "furniture" }.into(), room, rect: body.arr(), facing, height: s[2], mount_height: mount, required: false, body, clear: vec![], text: text.into(), colors: colors.to_vec() });
    }

    /// A sign hung from the ceiling over a point; its board is `h` high.
    #[allow(clippy::too_many_arguments)]
    fn sign(&mut self, l: usize, room: usize, x: f32, z: f32, w: f32, h: f32, along_x: bool, text: &str, colors: [[f32; 3]; 2]) {
        let ceil = self.p.floor_height_m - SLAB_M;
        // the board's foot is at 2.55 m, or as high as it goes under a low ceiling
        let foot = (2.55f32).min(ceil - h - 0.05).max(2.1);
        let tall = (ceil - foot).min(h / 0.55);
        let tall = tall.max(h);
        self.hang(l, room, "hanging_sign", x, z, [w, 0.12, tall], if along_x { S } else { E }, foot + tall * 0.5, text, &colors);
    }

    /// Lamps in the ceiling, on a grid over the room but not over holes in it.
    fn light(&mut self, l: usize, room: usize) {
        let r = self.rect(l, room);
        // globes, then fluorescent tubes, then lines of light
        let (key, size) = match self.y {
            ..=1949 => ("bulb_pendant", [0.45, 0.45, if self.p.floor_height_m > 4.5 { 1.3 } else { 0.7 }]),
            1950..=1994 => ("led_panel", [1.5, 0.3, 0.09]),
            _ => ("led_panel", [2.6, 0.16, 0.07]),
        };
        let ceil = self.p.floor_height_m - SLAB_M;
        let id = self.p.levels[l].rooms[room].id.clone();
        let gap = if self.p.width < 40.0 && self.p.building != "airport_pier" { 2.6 } else if matches!(self.p.levels[l].rooms[room].kind.as_str(), "office" | "washroom" | "shop" | "duty_free") { 3.0 } else { 4.2 };
        let (nx, nz) = (((r[2] - r[0]) / gap).round().max(1.0), ((r[3] - r[1]) / gap).round().max(1.0));
        let above: Vec<Rect> = self.p.levels.get(l + 1).map(|u| u.void_r.clone()).unwrap_or_default();
        for i in 0..nx as i32 {
            for j in 0..nz as i32 {
                let c = Vec2::new(r[0] + (r[2] - r[0]) * (i as f32 + 0.5) / nx, r[1] + (r[3] - r[1]) * (j as f32 + 0.5) / nz);
                if above.iter().any(|v| c.x > v.x0 - 0.7 && c.x < v.x1 + 0.7 && c.y > v.z0 - 0.7 && c.y < v.z1 + 0.7) {
                    continue;
                }
                let body = Rect::new(c.x - size[0] * 0.5, c.y - size[1] * 0.5, c.x + size[0] * 0.5, c.y + size[1] * 0.5);
                self.p.levels[l].items.push(Item { item: key.into(), kind: "light".into(), room: id.clone(), rect: body.arr(), facing: [0.0, 0.0], height: size[2], mount_height: ceil - size[2], required: false, body, clear: vec![], text: String::new(), colors: vec![] });
            }
        }
    }

    /// Glass along an outside wall of a room, between its doors.
    fn glaze(&mut self, l: usize, room: usize, side: [f32; 2]) {
        let r = self.rect(l, room);
        let (w, d) = (self.p.width, self.p.depth);
        let (axis, at, lo, hi) = match side { N => (Axis::X, 0.0, r[0], r[2]), S => (Axis::X, d, r[0], r[2]), W => (Axis::Z, 0.0, r[1], r[3]), _ => (Axis::Z, w, r[1], r[3]) };
        let small = w < 40.0 && self.p.building != "airport_pier";
        let old = self.y < 1950;
        let (bay, ww, sill, head) = if small { (2.4, 1.5, 0.9, 2.3) } else if old { (3.6, 2.2, 0.8, self.p.floor_height_m - 1.3) } else { (3.3, 3.0, 0.25, self.p.floor_height_m - SLAB_M - 0.35) };
        let id = self.p.levels[l].rooms[room].id.clone();
        let busy: Vec<(f32, f32)> = self.p.levels[l].doors.iter().filter(|q| q.axis == axis && (q.at - at).abs() < 0.3).map(|q| (q.centre - q.width * 0.5 - 0.2, q.centre + q.width * 0.5 + 0.2)).collect();
        // the bays run through the whole wall, so windows line up from room to room
        let n = (((if axis == Axis::X { w } else { d }) / bay).floor()).max(1.0);
        let step = (if axis == Axis::X { w } else { d }) / n;
        for i in 0..n as i32 {
            let c = (i as f32 + 0.5) * step;
            let (mut a, mut b) = (c - ww * 0.5, c + ww * 0.5);
            for q in &busy {
                if a < q.1 && b > q.0 {
                    if q.0 - a > b - q.1 { b = q.0 } else { a = q.1 }
                }
            }
            if a < lo + 0.15 || b > hi - 0.15 || b - a < 0.7 {
                continue;
            }
            self.p.levels[l].windows.push(Window { room: id.clone(), axis, at, centre: (a + b) * 0.5, width: b - a, sill, head, faces: "outside".into() });
        }
    }

    /// Lit advertisements along the bare inner walls of a hall, and plants under them.
    fn dress(&mut self, l: usize, room: usize) {
        let r = self.rect(l, room);
        let (w, d) = (self.p.width, self.p.depth);
        let lines = self.info.airlines.clone();
        let mut n = room;
        for side in [N, S, W, E] {
            let (axis, at, lo, hi, out) = match side { N => (Axis::X, r[1], r[0], r[2], r[1] < 1.0), S => (Axis::X, r[3], r[0], r[2], r[3] > d - 1.0), W => (Axis::Z, r[0], r[1], r[3], r[0] < 1.0), _ => (Axis::Z, r[2], r[1], r[3], r[2] > w - 1.0) };
            if out {
                continue;
            }
            let face = [-side[0], -side[1]];
            let step = 6.5;
            let mut c = lo + 2.4;
            while c < hi - 2.0 {
                let (x, z) = if axis == Axis::X { (c, at + face[1] * 0.07) } else { (at + face[0] * 0.07, c) };
                let lv = &self.p.levels[l];
                let near = |q: &[f32; 4], a: f32, b: f32| if axis == Axis::X { x + a > q[0] && x - a < q[2] && z + b > q[1] && z - b < q[3] } else { z + a > q[1] && z - a < q[3] && x + b > q[0] && x - b < q[2] };
                let busy = lv.items.iter().any(|i| i.kind != "light" && near(&i.rect, 1.2, 1.2)) || lv.doors.iter().any(|q| { let p = q.pos(); near(&[p.x - q.width * 0.5, p.y - q.width * 0.5, p.x + q.width * 0.5, p.y + q.width * 0.5], 1.2, 0.5) }) || self.p.stairs.iter().any(|s| near(&s.slot, 1.4, 1.4)) || lv.void_r.iter().any(|v| near(&v.arr(), 0.5, 0.5));
                if busy {
                    c += 1.1;
                    continue;
                }
                n += 1;
                if n % 3 == 0 && self.y >= 1925 {
                    let q = 0.4;
                    self.item(l, room, "plant", x + face[0] * q, z + face[1] * q, [0.8, 0.8, 1.7], face, "", &[]);
                } else {
                    let a = lines[n % lines.len()].clone();
                    let to = names::town(self.p.seed ^ (n as u64 * 71), ["mediterranean", "east_asia", "latin_america", "western_europe"][n % 4], self.y);
                    let s = if self.y < 1960 { [1.0, 0.06, 1.5] } else { [1.9, 0.12, 2.5] };
                    self.hang(l, room, "ad_panel", x, z, s, face, 1.75, &format!("{to}\n{} {}", if self.y < 1960 { "By air with" } else { "Fly there with" }, a.name), &Self::two(&a));
                }
                c += step;
            }
        }
    }

    /// Columns on a grid through a storey, where nothing else stands.
    fn columns(&mut self, l: usize, dx: f32, zs: &[f32]) {
        let n = (self.p.width / dx).round().max(2.0);
        let h = self.p.floor_height_m - SLAB_M;
        let s = if self.y < 1950 { 0.75 } else { 0.7 };
        for z in zs {
            for i in 1..n as i32 {
                let x = self.p.width * i as f32 / n;
                let Some(room) = self.p.levels[l].rooms.iter().position(|r| x > r.rect[0] + 0.6 && x < r.rect[2] - 0.6 && *z > r.rect[1] + 0.6 && *z < r.rect[3] - 0.6) else { continue };
                if matches!(self.p.levels[l].rooms[room].kind.as_str(), "office" | "washroom" | "shop" | "duty_free" | "tea_room") {
                    continue;
                }
                let near = |r: &[f32; 4], m: f32| x > r[0] - m && x < r[2] + m && *z > r[1] - m && *z < r[3] + m;
                let lv = &self.p.levels[l];
                if lv.items.iter().any(|i| i.kind != "light" && (i.mount_height <= 0.0 || i.item == "hanging_sign") && near(&i.rect, 0.8)) || lv.void_r.iter().any(|v| near(&v.arr(), 0.6)) || lv.doors.iter().any(|d| { let c = d.pos(); (c.x - x).abs() < d.width * 0.5 + 1.0 && (c.y - z).abs() < 3.5 }) || self.p.stairs.iter().any(|s| near(&s.slot, 1.5)) {
                    continue;
                }
                // a double height column needs a taller shaft
                let open = self.p.levels.get(l + 1).is_some_and(|u| u.void_r.iter().any(|v| near(&v.arr(), 0.0)));
                self.item(l, room, "hall_column", x, *z, [s, s, if open { h + self.p.floor_height_m } else { h }], S, "", &[]);
            }
        }
    }

    /// A stair or escalators going up from storey 0 along `dir` from the foot at (x, z).
    fn rise(&mut self, x: f32, z: f32, dir: [f32; 2], widths: &[(f32, bool)]) {
        let h = self.p.floor_height_m;
        let total: f32 = widths.iter().map(|q| q.0 + 0.35).sum::<f32>() - 0.35;
        // escalators at 30 degrees; stairs a little steeper with a landing would not fit beside them, so alike
        let n = (h / 0.165).ceil();
        let run = (n - 1.0) * 0.286;
        let d = Vec2::from(dir);
        let side = Vec2::new(-d.y, d.x);
        let foot = Vec2::new(x, z);
        let mut o = -total * 0.5;
        let r4 = |a: Vec2, b: Vec2| Rect::new(a.x.min(b.x), a.y.min(b.y), a.x.max(b.x), a.y.max(b.y));
        for (w, moving) in widths {
            let a = foot + side * o;
            let b = foot + side * (o + w) + d * run;
            let r = r4(a, b);
            let (e0, e1) = (foot + side * (o + 0.05), foot + side * (o + w - 0.05));
            let gh = 1.0;
            let rail = |p: Vec2| Railing { kind: "guard".into(), from: [p.x, gh, p.y], to: [(p + d * run).x, h + gh, (p + d * run).y], height: gh };
            self.p.stairs.push(Stair {
                kind: if *moving { "escalator" } else { "straight" }.into(), from_level: 0, to_level: 1, slot: r.arr(), width: *w, risers: n as u32, riser_m: h / n, tread_m: 0.286,
                flights: vec![Flight { rect: r.arr(), dir, y0: 0.0, y1: h, risers: n as u32, r }],
                landings: vec![Landing { rect: r4(foot + side * o - d * 0.1, foot + side * (o + w)).arr(), y: 0.0, r }],
                railings: vec![rail(e0), rail(e1)], slot_r: r,
            });
            o += w + 0.35;
        }
        // the hole over them, a rail on the three sides nobody steps off
        let (a, b) = (foot - side * (total * 0.5 + 0.1), foot + side * (total * 0.5 + 0.1) + d * (run - 0.02));
        let v = r4(a + d * 0.6, b);
        self.p.levels[1].void_r.push(v);
        let g = |p: Vec2, q: Vec2| Railing { kind: "guard".into(), from: [p.x, h + 1.05, p.y], to: [q.x, h + 1.05, q.y], height: 1.05 };
        let (p, q) = (a + d * 0.55, foot + side * (total * 0.5 + 0.1) + d * 0.55);
        let far = d * (run - 0.55);
        self.p.levels[1].railings.extend([g(p, q), g(p, p + far), g(q, q + far)]);
    }

    fn void(&mut self, r: [f32; 4], rails: &[[f32; 4]]) {
        let y = self.p.floor_height_m + 1.05;
        self.p.levels[1].void_r.push(Rect::new(r[0], r[1], r[2], r[3]));
        self.p.levels[1].railings.extend(rails.iter().map(|q| Railing { kind: "guard".into(), from: [q[0], y, q[1]], to: [q[2], y, q[3]], height: 1.05 }));
    }

    fn shop_name(&mut self, kind: &str, n: usize) -> Name {
        names::company(kind, self.p.seed ^ hash_str(&format!("{kind}{n}")), &self.place.clone().at(&format!("{}/{kind}{n}", self.info.site)))
    }

    fn two(n: &Name) -> [[f32; 3]; 2] {
        // letters that can be read on the main colour
        let lum = |c: [f32; 3]| c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
        let a = n.rgb(0);
        let b = [n.rgb(1), n.rgb(2), WHITE, BLACK].into_iter().max_by(|p, q| (lum(*p) - lum(a)).abs().min(0.55).total_cmp(&(lum(*q) - lum(a)).abs().min(0.55))).unwrap();
        [a, b]
    }

    /// The next flights: out or in, as the board shows them.
    fn flights(&mut self, out: bool, rows: usize, gates: bool) -> String {
        let mut r = Rng::new(self.p.seed ^ if out { 0x0f } else { 0x1f });
        let mut t = 6 * 60 + r.int(0, 50);
        let old = self.y < 1946;
        let mut s = String::from(if old { "DEPARTURES TO-DAY" } else if out { "DEPARTURES" } else { "ARRIVALS" });
        if old && !out {
            s = "ARRIVALS EXPECTED".into();
        }
        for i in 0..rows {
            t += r.int(if old { 55 } else { 4 }, if old { 170 } else { 24 });
            let a = &self.info.airlines[r.int(0, self.info.airlines.len() as i64 - 1) as usize];
            // far places come from anywhere people flew to by then
            let regions = ["western_europe", "mediterranean", "north_america", "east_asia", "middle_east", "latin_america", "south_asia"];
            let region = if old || r.chance(0.5) { self.rs.region.clone() } else { regions[r.int(0, 6) as usize].into() };
            let to = names::town(self.p.seed ^ (i as u64 * 977 + 31 + out as u64 * 7), &region, self.y).to_uppercase();
            let gate = if self.info.gates.is_empty() { format!("{}", 1 + r.int(0, 11)) } else { self.info.gates[r.int(0, self.info.gates.len() as i64 - 1) as usize].0.clone() };
            let time = format!("{:02}:{:02}", t / 60 % 24, t % 60);
            let code = if a.code.is_empty() { a.name.chars().take(2).collect::<String>().to_uppercase() } else { a.code.chars().take(2).collect::<String>() };
            let no = format!("{code} {}", r.int(if old { 1 } else { 100 }, if old { 30 } else { 1999 }));
            let state = if out { ["BOARDING", "LAST CALL", "GO TO GATE", "ON TIME", "ON TIME", "DELAYED", "ON TIME"][i.min(3) + if i > 3 { r.int(0, 3) as usize } else { 0 }] } else { ["LANDED", "BAGGAGE", "LANDED", "EXPECTED", "ON TIME", "DELAYED", "ON TIME"][i.min(3) + if i > 3 { r.int(0, 3) as usize } else { 0 }] };
            s += &if old { format!("\n{time}\t{to}\t{}", a.name.split(' ').next().unwrap_or("").to_uppercase()) } else if gates { format!("\n{time}\t{no}\t{to}\t{gate}\t{state}") } else { format!("\n{time}\t{no}\t{to}\t{gate}") };
        }
        s
    }

    /// Rows of seats in a box, their backs across the way people come in.
    fn seating(&mut self, l: usize, room: usize, r: [f32; 4], along_x: bool) {
        let (len, across) = if along_x { (r[2] - r[0], r[3] - r[1]) } else { (r[3] - r[1], r[2] - r[0]) };
        let deep = 1.3;
        let rows = ((across + 1.5) / (deep + 1.5)).floor() as i32;
        // banks of up to six with a gangway between them
        let banks = ((len + 1.3) / 4.8).round().max(1.0);
        let bl = (((len - (banks - 1.0) * 1.3) / banks) / 0.58).floor() * 0.58;
        if rows < 1 || bl < 1.1 {
            return;
        }
        for i in 0..rows {
            let q = (across - rows as f32 * deep - (rows - 1) as f32 * 1.5) * 0.5 + deep * 0.5 + i as f32 * (deep + 1.5);
            for b in 0..banks as i32 {
                let a = bl * 0.5 + b as f32 * (len - bl) / (banks - 1.0).max(1.0) + if banks < 2.0 { (len - bl) * 0.5 } else { 0.0 };
                let (x, z) = if along_x { (r[0] + a, r[1] + q) } else { (r[0] + q, r[1] + a) };
                self.item(l, room, "seat_bank", x, z, [bl, deep, 0.92], if along_x { S } else { E }, "", &[]);
            }
        }
    }

    /// Put a thing on the floor if there is room for people to walk round it and it bars no door.
    #[allow(clippy::too_many_arguments)]
    fn try_item(&mut self, l: usize, room: usize, item: &str, x: f32, z: f32, size: [f32; 3], face: [f32; 2], text: &str, colors: &[[f32; 3]]) -> bool {
        let (hx, hz) = if face[0] == 0.0 { (size[0] * 0.5, size[1] * 0.5) } else { (size[1] * 0.5, size[0] * 0.5) };
        let e = self.rect(l, room);
        let hits = |q: [f32; 4], m: f32| x + hx + m > q[0] && x - hx - m < q[2] && z + hz + m > q[1] && z - hz - m < q[3];
        let lv = &self.p.levels[l];
        if x - hx < e[0] + 0.3 || x + hx > e[2] - 0.3 || z - hz < e[1] + 0.3 || z + hz > e[3] - 0.3
            || lv.items.iter().any(|i| i.kind != "light" && i.mount_height <= 0.0 && hits(i.rect, 1.5))
            || lv.doors.iter().any(|d| { let (p, w) = (d.pos(), d.width * 0.5 + 0.4); hits([p.x - w, p.y - w, p.x + w, p.y + w], 1.6) })
            || self.p.stairs.iter().any(|s| hits(s.slot, 2.5))
        {
            return false;
        }
        self.item(l, room, item, x, z, size, face, text, colors);
        true
    }

    /// What fills the floor of a hall between the ways through it: seats round planters, stands, posters, trolleys.
    fn furnish_hall(&mut self, l: usize, room: usize, z0: f32, z1: f32) {
        let e = self.rect(l, room);
        let lines = self.info.airlines.clone();
        let mid = (z0 + z1) * 0.5;
        let (mut x, mut n) = (e[0] + 5.0, room);
        while x < e[2] - 5.0 {
            n += 1;
            let done = match n % 4 {
                0 if self.y >= 1930 => {
                    let k = self.shop_name(["newsagent", "cafe", "florist"][n / 4 % 3], 50 + n);
                    self.try_item(l, room, "kiosk_stand", x, mid, [3.8, 2.6, 2.9], N, &k.name, &Self::two(&k))
                }
                2 if self.y >= 1925 => {
                    let a = lines[n % lines.len()].clone();
                    let to = names::town(self.p.seed ^ (n as u64 * 53), ["mediterranean", "western_europe", "east_asia"][n % 3], self.y);
                    self.try_item(l, room, "ad_panel", x, mid, [1.3, 0.25, 2.3], W, &format!("{to}\n{} {}", if self.y < 1960 { "By air with" } else { "Fly there with" }, a.name), &Self::two(&a))
                }
                _ => {
                    // two banks of seats back to back between a pair of planters
                    let ok = self.try_item(l, room, "seat_bank", x, mid, [3.48, 1.3, 0.92], S, "", &[]);
                    if ok {
                        for s in [-1.0f32, 1.0] {
                            let px = x + s * 2.35;
                            if px - 0.5 > e[0] && px + 0.5 < e[2] {
                                self.item(l, room, "plant", px, mid, [0.8, 0.8, 1.7], S, "", &[]);
                            }
                        }
                    }
                    ok
                }
            };
            x += if done { 7.5 } else { 1.5 };
        }
    }

    /// A shop, cafe or bar fitted out: its opening is on the side `front`.
    fn shop(&mut self, l: usize, room: usize, kind: &str, n: usize, front: [f32; 2]) {
        let r = self.rect(l, room);
        let name = self.shop_name(kind, n);
        let c = Self::two(&name);
        self.p.levels[l].rooms[room].label = name.name.clone();
        let food = matches!(kind, "cafe" | "restaurant" | "fast_food" | "wine_bar" | "pub");
        // work in a frame with the front at z = 0 going in
        let along_x = front[1] != 0.0;
        let (w, d) = if along_x { (r[2] - r[0], r[3] - r[1]) } else { (r[3] - r[1], r[2] - r[0]) };
        let at = |x: f32, z: f32| match front { N => (r[0] + x, r[1] + z), S => (r[0] + x, r[3] - z), W => (r[0] + z, r[1] + x), _ => (r[2] - z, r[1] + x) };
        let inward = [-front[0], -front[1]];
        let sideways = if along_x { E } else { S };
        // its name over the opening, outside
        let (x, z) = at(w * 0.5, -self.ti * 2.0 - 0.09);
        let sw = (w - 1.0).min(9.0);
        self.hang(l, room, "shop_fascia", x, z, [sw, 0.14, 0.62], front, 3.32f32.min(self.p.floor_height_m - 0.75), &name.name, &c);
        if food {
            let (x, z) = at(w * 0.5, d - 1.0);
            self.item(l, room, if matches!(kind, "wine_bar" | "pub") { "bar_counter" } else { "shop_counter" }, x, z, [(w - 1.6).min(7.0), 0.75, 1.1], front, "", &[]);
            let (x, z) = at(w * 0.5, d - 0.03);
            self.hang(l, room, "wall_sign", x, z, [(w * 0.5).min(3.4), 0.05, 0.8], front, 2.3, if self.y < 1950 { "TEAS   LUNCHES   SANDWICHES" } else { "COFFEE   FOOD   DRINKS" }, &[BLACK, WHITE]);
            let (nx, nz) = (((w - 1.0) / 2.5).floor() as i32, ((d - 3.6) / 2.4).floor() as i32);
            for i in 0..nx {
                for j in 0..nz {
                    if (i * 7 + j * 3 + n as i32) % 6 == 5 {
                        continue;
                    }
                    let (x, z) = at(w * 0.5 + (i as f32 - (nx - 1) as f32 * 0.5) * 2.5, 1.7 + j as f32 * 2.4);
                    self.item(l, room, "dining_set_4", x, z, [1.2, 0.9, 0.75], if (i + j) % 2 == 0 { front } else { sideways }, "", &[]);
                }
            }
        } else {
            let (x, z) = at(w - 1.6, 1.9);
            self.item(l, room, "checkout", x, z, [1.8, 0.7, 0.95], if along_x { W } else { N }, "", &[]);
            // shelves round the walls, gondolas between
            let n_back = ((w - 0.6) / 1.25).floor() as i32;
            for i in 0..n_back {
                let (x, z) = at(w * 0.5 + (i as f32 - (n_back - 1) as f32 * 0.5) * 1.22, d - 0.24);
                self.item(l, room, "display_shelf", x, z, [1.2, 0.42, 2.0], front, "", &[]);
            }
            let rows = ((w - 4.0) / 2.6).floor() as i32;
            let len = (d - 4.2).min(7.0);
            for i in 0..rows {
                if len > 1.2 {
                    let (x, z) = at(1.9 + i as f32 * 2.6, 1.7 + len * 0.5);
                    self.item(l, room, "gondola", x, z, [len, 0.9, 1.5], sideways, "", &[]);
                }
            }
        }
        let _ = inward;
    }

    /// A row of rooms open to the space in front of them. `kinds`: shop kinds, or "wc" for washrooms.
    #[allow(clippy::too_many_arguments)]
    fn parade(&mut self, l: usize, r: [f32; 4], front: [f32; 2], hall: usize, kinds: &[&str], first: usize) {
        let n = kinds.len().max(1);
        for (i, k) in kinds.iter().enumerate() {
            let (a, b) = (r[0] + (r[2] - r[0]) * i as f32 / n as f32, r[0] + (r[2] - r[0]) * (i + 1) as f32 / n as f32);
            let at = if front == S { r[3] } else { r[1] };
            if *k == "wc" {
                self.washrooms(l, [a, r[1], b, r[3]], front, hall);
                continue;
            }
            let room = self.room(l, if *k == "duty_free" { "duty_free" } else { "shop" }, k, [a, r[1], b, r[3]]);
            let w = (b - a - 1.2).min(9.0);
            self.door(l, hall, Some(room), Axis::X, at, (a + b) * 0.5, w, 3.0, "opening");
            self.shop(l, room, k, first + i, front);
        }
    }

    /// Two washrooms side by side with a door each.
    fn washrooms(&mut self, l: usize, r: [f32; 4], front: [f32; 2], hall: usize) {
        let mid = (r[0] + r[2]) * 0.5;
        let at = if front == S { r[3] } else { r[1] };
        for (k, (a, b)) in [(r[0], mid), (mid, r[2])].into_iter().enumerate() {
            let label = if k == 0 { "Ladies" } else { "Gentlemen" };
            let q = self.room(l, "washroom", label, [a, r[1], b, r[3]]);
            // the door stands at the shared wall so the stalls keep the far corner
            let c = if k == 0 { b - 1.0 } else { a + 1.0 };
            self.door(l, q, Some(hall), Axis::X, at, c, 0.95, 2.1, "bathroom");
            let z = if front == S { at + self.ti + 0.03 } else { at - self.ti - 0.03 };
            self.hang(l, hall, "wall_sign", c, z, [0.9, 0.04, 0.3], front, 2.45, if self.y < 1960 { label } else if k == 0 { "WOMEN" } else { "MEN" }, &[SLATE, WHITE]);
            let e = self.rect(l, q);
            let (w, d) = (e[2] - e[0], e[3] - e[1]);
            let far = if front == S { e[1] } else { e[3] };
            let back = if front == S { S } else { N };
            let s = if front == S { 1.0 } else { -1.0 };
            let stalls = ((w - 0.2) / 0.95).floor() as i32;
            for i in 0..stalls {
                self.item(l, q, "wc_stall", e[0] + 0.1 + 0.95 * (i as f32 + 0.5), far + s * 0.8, [0.95, 1.55, 2.0], back, "", &[]);
            }
            if d > 3.6 {
                let (x, f) = if k == 0 { (e[0] + 0.3, E) } else { (e[2] - 0.3, W) };
                let len = (d - 2.9).min(3.0);
                if len > 1.0 {
                    self.item(l, q, "lavatory_bank", x, far + s * (2.6 + len * 0.5), [len, 0.55, 0.85], f, "", &[]);
                }
            }
            self.light(l, q);
        }
    }

    fn office(&mut self, l: usize, r: [f32; 4], label: &str, hall: usize, axis: Axis, at: f32, c: f32) -> usize {
        let q = self.room(l, "office", label, r);
        self.door(l, q, Some(hall), axis, at, c, 0.95, 2.1, "room");
        let e = self.rect(l, q);
        let (nx, nz) = ((((e[2] - e[0]) - 1.6) / 2.7).floor().max(0.0) as i32, (((e[3] - e[1]) - 1.8) / 2.3).floor().max(0.0) as i32);
        for i in 0..nx {
            for j in 0..nz {
                self.item(l, q, if self.y >= 1980 { "workstation" } else { "desk" }, e[0] + 1.7 + i as f32 * 2.7, e[1] + 1.5 + j as f32 * 2.3, [1.5, 0.8, 0.75], if j % 2 == 0 { S } else { N }, "", &[]);
            }
        }
        self.light(l, q);
        q
    }

    // ------------------------------------------------------------ a field

    fn clubhouse(&mut self) {
        let (w, d, y) = (self.p.width, self.p.depth, self.y);
        let (a, b) = ((w * 0.29).round(), (w * 0.71).round());
        let hall = self.room(0, "check_in_hall", if y < 1950 { "Booking hall" } else { "Terminal hall" }, [a, 0.0, b, d]);
        let m = (a + b) * 0.5;
        self.entrance(0, hall, true, w * 0.5, 2.0);
        self.entrance(0, hall, false, w * 0.5, 2.0);
        let line = self.info.airlines[0].clone();
        let c = Self::two(&line);
        let r = self.rect(0, hall);
        // the counter on the left, scales beside it; benches on the right
        self.item(0, hall, "ticket_counter", r[0] + 1.0, d * 0.42, [3.4, 1.9, 2.5], E, &format!("{}\nPASSENGERS & PARCELS", line.name), &c);
        self.item(0, hall, "platform_scale", r[0] + 0.75, d * 0.42 + 2.6, [0.7, 1.0, 1.6], E, "", &[]);
        self.item(0, hall, "seat_bank", r[2] - 0.45, d * 0.3, [2.8, 0.7, 0.92], W, "", &[]);
        self.item(0, hall, "seat_bank", r[2] - 0.45, d * 0.68, [2.8, 0.7, 0.92], W, "", &[]);
        let t = self.flights(true, 5, false);
        self.hang(0, hall, "flight_board", r[2] - 0.04, d * 0.5, [2.6, 0.08, 1.5], W, 1.9, &t, &[]);
        self.hang(0, hall, "route_map", r[0] + 0.04, d * 0.42 - 3.0, [1.7, 0.07, 1.3], E, 1.75, "", &[]);
        self.hang(0, hall, "wall_clock", r[0] + (w * 0.5 - 1.0 - r[0]) * 0.5, r[3] - 0.05, [0.62, 0.1, 0.62], N, 2.6, "", &[]);
        self.item(0, hall, "litter_bins", r[2] - 0.4, 0.75, [0.42, 0.42, 0.8], W, "", &[]);
        let name = self.info.airport.clone();
        self.hang(0, hall, "wall_sign", m, r[1] + 0.03, [4.6, 0.05, 0.42], S, 2.85, &name, &[SLATE, WHITE]);
        if self.y < 1960 {
            self.item(0, hall, "phone_booths", r[2] - 0.45, d - 1.1, [0.95, 0.85, 2.15], W, "", &[]);
        } else {
            self.item(0, hall, "vending_machine", r[2] - 0.5, d - 1.1, [1.0, 0.8, 1.85], W, "", &[[0.62, 0.08, 0.1]]);
        }
        // left: wireless and weather in front, offices behind
        let mid = (d * 0.55).round();
        let radio = self.room(0, "wireless_room", if y < 1950 { "Wireless and weather room" } else { "Operations room" }, [0.0, 0.0, a, mid]);
        self.door(0, radio, Some(hall), Axis::Z, a, 1.4, 0.95, 2.1, "room");
        let e = self.rect(0, radio);
        self.item(0, radio, "radio_desk", e[0] + (e[2] - e[0]) * 0.45, e[3] - 0.55, [2.6, 1.0, 0.76], N, "", &[]);
        self.item(0, radio, "filing_cabinet", e[0] + 0.4, e[1] + 0.9, [0.5, 0.65, 1.3], E, "", &[]);
        self.hang(0, radio, "route_map", e[0] + 0.04, (e[1] + e[3]) * 0.5 + 0.6, [1.5, 0.07, 1.1], E, 1.75, "", &[]);
        let back = self.room(0, "washroom", "Washroom", [0.0, mid, a * 0.5, d]);
        let lobby = self.room(0, "corridor", "Passage", [a * 0.5, mid, a, d]);
        self.door(0, lobby, Some(hall), Axis::Z, a, d - 1.4, 0.95, 2.1, "room");
        self.door(0, back, Some(lobby), Axis::Z, a * 0.5, d - 1.4, 0.9, 2.1, "bathroom");
        let q = self.rect(0, back);
        self.item(0, back, "wc_stall", q[0] + 0.85, q[1] + 0.55, [0.95, 1.5, 2.0], E, "", &[]);
        self.item(0, back, "lavatory", q[0] + 0.3, q[3] - 0.6, [0.6, 0.5, 0.85], E, "", &[]);
        // right: the tea room to the front, customs to the field
        let cut = (d * 0.6).round();
        let tea = self.room(0, "tea_room", "Tea room", [b, 0.0, w, cut]);
        self.door(0, tea, Some(hall), Axis::Z, b, 1.6, 1.5, 2.2, "opening");
        let e = self.rect(0, tea);
        let n = self.shop_name("cafe", 0);
        self.p.levels[0].rooms[tea].label = n.name.clone();
        self.item(0, tea, "shop_counter", (e[0] + e[2]) * 0.5, e[3] - 0.9, [2.8, 0.7, 1.05], N, "", &[]);
        self.hang(0, tea, "wall_sign", (e[0] + e[2]) * 0.5, e[3] - 0.03, [3.0, 0.05, 0.45], N, 2.45, &n.name, &Self::two(&n));
        for (x, z) in [(0.32, 0.36), (0.74, 0.3)] {
            self.item(0, tea, "dining_set_4", e[0] + (e[2] - e[0]) * x, e[1] + (e[3] - e[1] - 1.8) * z + 0.6, [1.1, 0.85, 0.75], S, "", &[]);
        }
        let cu = self.room(0, "customs", if y >= 1915 { "Customs" } else { "Pilots' room" }, [b, cut, w, d]);
        self.door(0, cu, Some(hall), Axis::Z, b, d - 1.7, 1.2, 2.1, "room");
        let e = self.rect(0, cu);
        if y >= 1915 {
            self.item(0, cu, "baggage_counter", (e[0] + e[2]) * 0.5 + 0.5, e[1] + 1.3, [2.6, 0.75, 0.8], S, "", &[]);
            self.hang(0, cu, "wall_sign", (e[0] + e[2]) * 0.5, e[1] + 0.03, [2.2, 0.05, 0.36], S, 2.3, "CUSTOMS", &[[0.35, 0.08, 0.08], WHITE]);
        } else {
            self.item(0, cu, "sofa", (e[0] + e[2]) * 0.5 + 0.5, e[1] + 0.9, [2.0, 1.4, 0.85], S, "", &[]);
        }
        for r in [hall, radio, back, tea, cu, lobby] {
            for s in [N, S] {
                if (s == N && self.rect(0, r)[1] < 1.0) || (s == S && self.rect(0, r)[3] > d - 1.0) {
                    self.glaze(0, r, s);
                }
            }
            self.light(0, r);
        }
        self.glaze(0, tea, E);
        self.glaze(0, radio, W);
    }

    // ------------------------------------------------------------ a regional terminal

    fn regional(&mut self) {
        let (w, d, y) = (self.p.width, self.p.depth, self.y);
        let up = self.p.floors > 1;
        let secure = self.has("airport_security");
        let f = (d * 0.44).clamp(11.0, 20.0);
        // along the front: the hall, then a cafe and washrooms at the arrivals end
        let side = w * 0.84;
        let hall = self.room(0, "check_in_hall", "Check-in and arrivals hall", [0.0, 0.0, side, f]);
        let (b0, s1, l1) = (w * 0.26, w * 0.26 + if secure { (w * 0.17).clamp(9.0, 24.0) } else { 0.0 }, w * 0.72);
        // behind the desks the bags go straight out to the apron
        let bags = self.room(0, "baggage_hall", "Baggage make-up", [0.0, f, b0, d]);
        let lounge = self.room(0, "departures", if y < 1955 { "Waiting room" } else { "Departure lounge" }, [s1, f, l1, d]);
        let claim = self.room(0, "baggage_claim", if y < 1958 { "Baggage room and customs" } else { "Baggage claim" }, [l1, f, w, d]);
        self.entrance(0, hall, true, w * 0.5, 3.2);
        self.entrance(0, hall, true, w * 0.2, 3.2);
        self.entrance(0, hall, true, w * 0.74, 3.2);
        // ---- check-in along the back wall, in front of the make-up room
        let pitch = 2.35;
        let n = ((b0 - 2.6) / pitch).floor().max(2.0) as i32;
        let lines = self.info.airlines.clone();
        for i in 0..n {
            let a = &lines[(i as usize * lines.len() / n as usize).min(lines.len() - 1)];
            self.item(0, hall, "check_in_desk", 1.4 + pitch * (i as f32 + 0.5), f - 1.6, [2.25, 2.3, if y < 1958 { 2.6 } else { 3.0 }], N, &format!("{}\n{}", a.name, if y < 1958 { "TICKETS" } else { ["CHECK-IN", "BAG DROP", "ALL FLIGHTS"][i as usize % 3] }), &Self::two(a));
        }
        if y >= 1965 && f > 13.0 {
            self.item(0, hall, "queue_maze", 1.4 + pitch * n as f32 * 0.5, f - 6.4, [(pitch * n as f32 - 1.0).min(11.0), 2.4, 1.0], N, "", &[lines[0].rgb(0)]);
        }
        if self.has("self_check_in") {
            for i in 0..4 {
                self.item(0, hall, "self_check_in", 3.0 + i as f32 * 1.5, 3.4, [0.6, 0.55, 1.65], S, "", &Self::two(&lines[0]));
            }
        }
        self.item(0, bags, "conveyor", b0 * 0.5, f + 1.4, [(b0 - 3.0).max(4.0), 0.95, 0.9], S, "", &[]);
        for i in 0..((b0 - 4.0) / 4.0) as i32 {
            self.item(0, bags, "baggage_cart", 3.2 + i as f32 * 4.0, d - 3.0, [2.6, 1.5, 1.9], N, "", &[]);
        }
        self.door(0, bags, None, Axis::X, d, b0 * 0.5, 3.4, 3.2, "airside");
        self.door(0, bags, Some(hall), Axis::X, f, 0.95, 0.95, 2.1, "room");
        // ---- the way to the aircraft
        let door_c;
        if secure {
            let sec = self.room(0, "screening", "Security", [b0, f, s1, d]);
            door_c = (b0 + s1) * 0.5;
            self.door(0, hall, Some(sec), Axis::X, f, door_c, 3.2, 2.8, "opening");
            let lanes = ((s1 - b0 - 0.6) / 4.2).floor().max(1.0);
            let lw = ((s1 - b0 - 0.6) / lanes).min(4.6);
            for i in 0..lanes as i32 {
                self.item(0, sec, "security_lane", door_c + (i as f32 - (lanes - 1.0) * 0.5) * lw, f + 7.2, [4.0, 7.4, 2.35], N, "", &[]);
            }
            self.door(0, sec, Some(lounge), Axis::Z, s1, d - 2.4, 3.2, 2.8, "opening");
            self.light(0, sec);
            self.sign(0, hall, door_c, f - 1.2, 3.6, 0.42, true, "^ DEPARTURES   ALL GATES", [YELLOW, BLACK]);
        } else {
            door_c = s1 + (l1 - s1) * 0.3;
            self.door(0, hall, Some(lounge), Axis::X, f, door_c, 3.2, 2.8, "opening");
            self.sign(0, hall, door_c, f - 1.2, 3.6, 0.42, true, if y < 1965 { "TO THE AIRCRAFT" } else { "^ DEPARTURES" }, if y < 1965 { [SLATE, WHITE] } else { [YELLOW, BLACK] });
        }
        // the lounge: shops against the hall, seats towards the glass, doors to the apron
        let strip = if d - f > 13.5 { 6.4 } else { 0.0 };
        let from = if secure { s1 } else { (door_c + 2.2).max(s1) };
        if strip > 0.0 && l1 - from > 14.0 {
            let k = (((l1 - from) / 11.0).round() as usize).clamp(2, 4);
            let kinds: Vec<&str> = (if y < 1955 { ["newsagent", "wc", "wine_bar", "gift_shop"] } else { ["duty_free", "wc", "cafe", "bookshop"] }).into_iter().take(k).collect();
            self.parade(0, [from, f, l1, f + strip], S, lounge, &kinds, 0);
            // (the lounge starts behind them)
            self.trim(0, lounge, [from, f + strip]);
        }
        let z0 = f + strip + 3.4;
        let gates: Vec<(String, f32)> = self.gate_doors(s1 + 2.0, l1 - 2.0);
        for (g, x) in gates.iter() {
            self.door(0, lounge, None, Axis::X, d, *x, 1.6, 2.4, "airside");
            self.item(0, lounge, "portal", *x, d - self.te * 0.5, [1.6, 0.3, 2.4], N, "", &[]);
            let dir = if *x + 5.0 > l1 { -1.0 } else { 1.0 };
            self.gate(0, lounge, g, x + dir * 2.6, d - 1.6, N);
            self.sign(0, lounge, *x, d - 2.4, 1.5, 0.6, true, &if y < 1955 { format!("GATE {g}") } else { g.clone() }, [YELLOW, BLACK]);
        }
        self.seating(0, lounge, [s1 + if secure { 4.0 } else { 1.5 }, z0, l1 - 1.5, d - 4.2], true);
        if strip == 0.0 {
            let (c0, k) = (l1 - 4.0, self.shop_name("cafe", 0));
            self.item(0, lounge, "kiosk_stand", c0, f + 2.4, [3.4, 2.4, 2.9], S, &k.name, &Self::two(&k));
        }
        // ---- arrivals
        let e = self.rect(0, claim);
        let mid = (e[0] + e[2]) * 0.5;
        self.door(0, claim, None, Axis::X, d, e[2] - 3.0, 2.4, 2.6, "airside");
        let out_c = (l1 + (side - l1) * 0.5).clamp(l1 + 2.4, side - 2.0);
        self.door(0, hall, Some(claim), Axis::X, f, out_c, 3.0, 2.8, "opening");
        if y >= 1958 {
            let k = if e[2] - e[0] > 22.0 { 2 } else { 1 };
            for i in 0..k {
                let x = if k == 1 { mid - 0.5 } else { e[0] + (e[2] - e[0]) * (0.28 + 0.42 * i as f32) };
                let len = (e[3] - e[1] - 7.6).clamp(5.0, 12.0);
                self.item(0, claim, "baggage_carousel", x, (e[1] + e[3]) * 0.5 - 0.2, [4.6, len, 3.0], S, &format!("{}\nBAGGAGE", i + 1), &[]);
            }
            self.item(0, claim, "luggage_trolleys", e[0] + 0.6, e[3] - 2.6, [3.4, 0.7, 1.0], E, "", &[]);
        } else {
            self.item(0, claim, "baggage_counter", mid, (e[1] + e[3]) * 0.5, [(e[2] - e[0]) * 0.55, 0.9, 0.8], N, "", &[]);
            self.hang(0, claim, "wall_sign", mid + 2.0, e[1] + 0.03, [3.0, 0.05, 0.5], S, 2.7, "CUSTOMS", &[[0.35, 0.08, 0.08], WHITE]);
        }
        if y >= 1915 && e[2] - e[0] > 10.0 && d > 30.0 {
            // from the apron people pass the passport desks before they reach their bags
            for i in 0..2 {
                self.item(0, claim, "passport_booth", e[2] - 5.6 + i as f32 * 3.6 - 1.4, e[3] - 2.6, [1.5, 1.5, 2.7], S, "PASSPORTS\nALL PASSENGERS", &[]);
            }
        }
        self.sign(0, claim, out_c, f + 1.4, 3.2, 0.42, true, "^ WAY OUT", if y < 1965 { [SLATE, WHITE] } else { [YELLOW, BLACK] });
        self.sign(0, hall, out_c, f - 1.2, 3.0, 0.42, true, "ARRIVALS", if y < 1965 { [SLATE, WHITE] } else { [YELLOW, BLACK] });
        // ---- the hall: board, information, car hire, seats
        let info_x = (door_c + 5.0).max(w * 0.5);
        let t = self.flights(true, if f > 13.0 { 9 } else { 7 }, y >= 1950);
        self.hang(0, hall, "flight_board", info_x + 1.6, f - self.ti - 0.12, [5.4, 0.16, 2.3], N, 2.75, &t, &[]);
        self.item(0, hall, "service_desk", (info_x + out_c) * 0.5 + 0.5, f * 0.5, [3.2, 2.2, 2.8], N, "INFORMATION", &[[0.1, 0.3, 0.5], WHITE]);
        let hire = if y >= 1950 { "car_rental" } else { "newsagent" };
        for i in 0..2 {
            let n = self.shop_name(hire, i);
            if side - (out_c + 2.6) > (i + 1) as f32 * 3.4 {
                self.item(0, hall, "service_desk", out_c + 4.0 + i as f32 * 3.4, f - 1.5, [3.0, 2.2, 2.8], N, &format!("{}\n{}", n.name, n.trade), &Self::two(&n));
            }
        }
        self.seating(0, hall, [w * 0.55, 2.4, w * 0.55 + 10.5, 5.2], true);
        self.item(0, hall, "litter_bins", w * 0.5 + 3.2, 0.9, [1.3, 0.45, 1.1], S, "", &[]);
        if y >= 1965 {
            self.item(0, hall, "vending_machine", w * 0.5 - 3.0, 0.9, [1.0, 0.8, 1.85], S, "", &[[0.1, 0.25, 0.55]]);
        }
        if (1890..2012).contains(&y) {
            self.item(0, hall, "phone_booths", w * 0.5 - 5.6, 0.85, [2.7, 0.8, 2.1], S, "", &[]);
        }
        self.furnish_hall(0, hall, 3.2, f * 0.62);
        // ---- the end of the front: cafe over washrooms
        let cut = f * 0.62;
        let cafe = self.room(0, "shop", "Cafe", [side, 0.0, w, cut]);
        self.door(0, hall, Some(cafe), Axis::Z, side, cut * 0.5, (cut - 2.0).min(6.0), 3.0, "opening");
        self.shop(0, cafe, "cafe", 7, W);
        let wc = self.room(0, "washroom", "Washrooms", [side, cut, w, f]);
        self.door(0, wc, Some(hall), Axis::Z, side, cut + 1.1, 0.95, 2.1, "bathroom");
        let q = self.rect(0, wc);
        for i in 0..(((q[2] - q[0]) - 1.8) / 0.95) as i32 {
            self.item(0, wc, "wc_stall", q[2] - 0.5 - i as f32 * 0.95, q[3] - 0.8, [0.95, 1.55, 2.0], N, "", &[]);
        }
        self.item(0, wc, "lavatory_bank", q[2] - 1.8, q[1] + 0.3, [2.4, 0.55, 0.85], S, "", &[]);
        self.light(0, wc);
        if up {
            self.upper_regional(lounge, f, s1, l1);
        }
        let zs = if d > 32.0 { vec![f * 0.5 + 1.0, f + (d - f) * 0.62] } else { vec![f * 0.52] };
        self.columns(0, 9.0, &zs);
        for r in [hall, bags, lounge, claim, cafe] {
            self.light(0, r);
        }
        for r in [hall, cafe] {
            self.glaze(0, r, N);
        }
        for r in [lounge, claim] {
            self.glaze(0, r, S);
        }
        for r in [claim, cafe] {
            self.glaze(0, r, E);
        }
    }

    /// Gate names along the glass between two places, each with a door: the stands nearest, at least 9 m apart.
    fn gate_doors(&mut self, x0: f32, x1: f32) -> Vec<(String, f32)> {
        let mut g: Vec<(String, f32)> = self.info.gates.iter().map(|(n, p)| (n.clone(), p.x)).collect();
        if g.is_empty() {
            let n = ((x1 - x0) / 14.0).floor().max(1.0) as i32;
            g = (0..n).map(|i| (format!("{}", i + 1), x0 + (x1 - x0) * (i as f32 + 0.5) / n as f32)).collect();
        }
        g.sort_by(|a, b| a.1.total_cmp(&b.1));
        let most = ((x1 - x0) / 9.0).floor().max(1.0) as usize;
        let n = g.len().min(most);
        // spread evenly, the names in the order of the stands outside
        (0..n).map(|i| (g[i * g.len() / n].0.clone(), x0 + 1.5 + (x1 - x0 - 3.0) * (i as f32 + 0.35) / n as f32)).collect()
    }

    /// A gate's desk with the flight on its screen.
    fn gate(&mut self, l: usize, room: usize, g: &str, x: f32, z: f32, facing: [f32; 2]) {
        let i = hash_str(g) as usize;
        let a = self.info.airlines[i % self.info.airlines.len()].clone();
        let to = names::town(self.p.seed ^ i as u64, &self.rs.region, self.y);
        let h = 5 + i % 17;
        self.item(l, room, "gate_desk", x, z, [2.4, 2.0, 2.7], facing, &format!("GATE {g}\n{}\n{} {}\n{}\n{h:02}:{:02}", a.name, a.code.chars().take(2).collect::<String>(), 100 + i % 1800, to.to_uppercase(), i % 12 * 5), &Self::two(&a));
    }

    /// Upstairs: gates at the bridges, a restaurant with a view, offices over the check-in.
    fn upper_regional(&mut self, lounge: usize, f: f32, s1: f32, l1: f32) {
        let (w, d) = (self.p.width, self.p.depth);
        let gates = self.room(1, "gates", "Departure gates", [0.0, f, w, d]);
        // up from the lounge, along its glass
        let run = ((self.p.floor_height_m / 0.165).ceil() - 1.0) * 0.286;
        let r = self.rect(0, lounge);
        let x = (l1 - run - 3.5).max(s1 + 3.0);
        let z = r[3] - 7.2;
        self.clear(0, [x - 2.0, z - 2.4, x + run + 2.5, z + 2.4]);
        self.rise(x, z, E, &[(1.1, true), (1.1, true), (1.5, false)]);
        self.sign(0, lounge, x - 0.8, z, 3.4, 0.42, false, "^ GATES UPSTAIRS", [YELLOW, BLACK]);
        let g = self.gate_doors(4.0, w - 4.0);
        for (k, (n, x)) in g.iter().enumerate() {
            self.door(1, gates, None, Axis::X, d, *x, 1.6, 2.4, "airside");
            self.gate(1, gates, n, x + 2.8, d - 1.5, N);
            self.sign(1, gates, *x, d - 2.4, 1.5, 0.6, true, n, [YELLOW, BLACK]);
            let next = g.get(k + 1).map_or(w - 1.0, |q| q.1);
            self.seating(1, gates, [x + 5.0, d - 6.0, next - 1.8, d - 1.6], true);
        }
        self.clear_for_void(1);
        // over the hall: the restaurant in the middle, airline offices at the ends
        let (a, b) = (w * 0.34, w * 0.72);
        let food = self.room(1, "shop", "Restaurant", [a, 0.0, b, f]);
        self.door(1, gates, Some(food), Axis::X, f, (a + b) * 0.5, 7.0, 3.0, "opening");
        self.shop(1, food, "restaurant", 3, S);
        self.office(1, [0.0, 0.0, a, f], "Airline offices", gates, Axis::X, f, a * 0.5);
        self.office(1, [b, 0.0, w, f], "Airport management", gates, Axis::X, f, (b + w) * 0.5);
        self.light(1, gates);
        self.light(1, food);
        for r in 0..self.p.levels[1].rooms.len() {
            let e = self.rect(1, r);
            for (s, on) in [(N, e[1] < 1.0), (S, e[3] > d - 1.0), (W, e[0] < 1.0), (E, e[2] > w - 1.0)] {
                if on {
                    self.glaze(1, r, s);
                }
            }
        }
    }

    /// Make a room start further in (its wall moves from the hall to behind a row of shops).
    fn trim(&mut self, l: usize, room: usize, to: [f32; 2]) {
        let ti = self.ti;
        let lv = &mut self.p.levels[l];
        let whole = lv.rooms[room].clone();
        if to[0] <= whole.r.x0 + 1.0 {
            // the shops take the whole of that side
            let q = Rect::new(whole.r.x0, to[1] + ti, whole.r.x1, whole.r.z1);
            lv.rooms[room].r = q;
            lv.rooms[room].rect = q.arr();
            lv.rooms[room].area_m2 = q.area();
            return;
        }
        // what is left beside them is a passage, open to the rest
        let q = Rect::new(whole.r.x0, to[1] + ti, whole.r.x1, whole.r.z1);
        lv.rooms[room].r = q;
        lv.rooms[room].rect = q.arr();
        lv.rooms[room].area_m2 = q.area();
        let p = self.room(l, "departures", "Way to the lounge", [whole.r.x0 - ti, whole.r.z0 - ti, to[0], to[1]]);
        let (id, pid) = (self.p.levels[l].rooms[room].id.clone(), self.p.levels[l].rooms[p].id.clone());
        for d in self.p.levels[l].doors.iter_mut().filter(|d| d.b == id && d.at < to[1]) {
            d.b = pid.clone();
        }
        let e = self.rect(l, p);
        self.door(l, room, Some(p), Axis::X, to[1], (e[0] + e[2]) * 0.5, e[2] - e[0] - 0.3, 3.0, "opening");
        self.light(l, p);
    }

    /// Take away what stands in a box.
    fn clear(&mut self, l: usize, r: [f32; 4]) {
        self.p.levels[l].items.retain(|i| i.mount_height > 0.0 || i.rect[0] > r[2] || i.rect[2] < r[0] || i.rect[1] > r[3] || i.rect[3] < r[1]);
    }

    fn clear_for_void(&mut self, l: usize) {
        for v in self.p.levels[l].void_r.clone() {
            self.clear(l, [v.x0 - 1.4, v.z0 - 1.4, v.x1 + 2.4, v.z1 + 1.4]);
        }
    }

    // ------------------------------------------------------------ an international terminal

    fn international(&mut self) {
        let (w, d, y) = (self.p.width, self.p.depth, self.y);
        let secure = self.has("airport_security");
        let lines = self.info.airlines.clone();
        // ground floor: the hall along the whole front; bags behind the departures half, claim behind the other
        let f = 24.0;
        let (m0, m1) = (w * 0.47, w * 0.55);
        let hall = self.room(0, "check_in_hall", "Main hall", [0.0, 0.0, w, f]);
        let bags = self.room(0, "baggage_hall", "Baggage sorting hall", [0.0, f, m0, d]);
        let core = self.room(0, "office", "Control centre", [m0, f, m1, d]);
        let pz = d - 17.0;
        let claim = self.room(0, "baggage_claim", "Baggage claim", [m1, f, w, pz]);
        let pass = self.room(0, "passport_hall", "Passport control", [m1, pz, w, d]);
        let doors = (w / 42.0).round().max(4.0);
        for i in 0..doors as i32 {
            self.entrance(0, hall, true, w * (i as f32 + 0.5) / doors, 3.6);
        }
        // ---- check-in islands: two rows of desks back to back with the belt between
        let mid = w * 0.5;
        let isl = ((mid - 20.0) / 21.0).floor().max(1.0);
        let step = (mid - 20.0) / isl;
        for i in 0..isl as i32 {
            let x = 8.0 + (i as f32 + 0.5) * step;
            let a = lines[i as usize % lines.len()].clone();
            let letter = (b'A' + i as u8) as char;
            let n = 5;
            for j in 0..n {
                let z = 8.4 + j as f32 * 2.35;
                for (s, face) in [(1.0f32, E), (-1.0, W)] {
                    let k = j * 2 + if s > 0.0 { 1 } else { 2 };
                    let what = if self.has("self_check_in") && j < 2 { "BAG DROP" } else { ["ECONOMY", "ECONOMY", "GROUPS", "FAMILIES", "FIRST CLASS"][j as usize] };
                    self.item(0, hall, "check_in_desk", x + s * 1.75, z, [2.25, 2.3, 3.0], face, &format!("{}\n{letter}{k:02}  {what}", a.name), &Self::two(&a));
                }
            }
            self.item(0, hall, "conveyor", x, 8.4 + 2.35 * 2.0, [2.35 * n as f32, 0.95, 0.75], E, "", &[]);
            for s in [1.0f32, -1.0] {
                if step > 17.0 {
                    self.item(0, hall, "queue_maze", x + s * (step * 0.5 - 1.7), 13.4, [6.8, 2.4, 1.0], if s > 0.0 { W } else { E }, "", &[a.rgb(0)]);
                }
            }
            self.sign(0, hall, x, 5.6, 2.6, 1.3, true, &letter.to_string(), [YELLOW, BLACK]);
            if self.has("self_check_in") {
                for q in 0..4 {
                    self.item(0, hall, "self_check_in", x - 2.4 + q as f32 * 1.6, 4.0, [0.6, 0.55, 1.65], N, "", &Self::two(&a));
                }
            }
        }
        // ---- the middle: the great stair and escalators to security, the big board over the way
        self.rise(mid, 8.0, S, &[(1.1, true), (1.1, true), (2.6, false), (1.1, true), (1.1, true)]);
        let t = self.flights(true, 11, true);
        self.hang(0, hall, "flight_board", mid - 12.5, f - self.ti - 0.14, [9.0, 0.2, 3.0], N, 3.0, &t, &[]);
        let t = self.flights(false, 11, true);
        self.hang(0, hall, "flight_board", mid + 12.5, f - self.ti - 0.14, [9.0, 0.2, 3.0], N, 3.0, &t, &[]);
        self.sign(0, hall, mid, 6.6, 7.0, 0.5, true, if secure { "^ DEPARTURES   SECURITY   GATES" } else { "^ DEPARTURES   GATES" }, [YELLOW, BLACK]);
        self.item(0, hall, "service_desk", mid + 9.0, 5.6, [4.2, 2.4, 2.9], N, &format!("INFORMATION\n{}", self.info.airport), &[[0.1, 0.3, 0.5], WHITE]);
        // ---- the arrivals half: customs doors, meeting place, hire desks, shops and the exchange
        let (c1, c2) = (m1 + (w - m1) * 0.3, m1 + (w - m1) * 0.62);
        for (c, t, col) in [(c1, "NOTHING TO DECLARE", [0.05, 0.42, 0.2]), (c2, "GOODS TO DECLARE", [0.68, 0.08, 0.08])] {
            self.door(0, hall, Some(claim), Axis::X, f, c, 4.0, 2.8, "opening");
            self.sign(0, claim, c, f + 1.6, 4.4, 0.5, true, t, [col, WHITE]);
            self.sign(0, hall, c, f - 1.4, 3.4, 0.5, true, "ARRIVALS", [YELLOW, BLACK]);
        }
        let mut x = c1 + 4.6;
        let mut k = 0;
        while x + 1.6 < c2 - 3.0 {
            let n = self.shop_name(if k % 3 == 2 { "money_exchange" } else { "car_rental" }, k);
            self.item(0, hall, "service_desk", x, f - 1.5, [3.0, 2.2, 2.9], N, &format!("{}\n{}", n.name, n.trade), &Self::two(&n));
            x += 3.5;
            k += 1;
        }
        let end = w - 15.0;
        self.seating(0, hall, [c1 - 6.0, 10.0, c1 + 9.0, 15.5], true);
        self.seating(0, hall, [c2 - 4.0, 10.0, end - 4.0, 15.5], true);
        for (i, kind) in ["cafe", "newsagent", "florist"].into_iter().enumerate() {
            let x = c1 + 14.0 + i as f32 * 13.0;
            if x + 4.0 < end {
                let n = self.shop_name(kind, 20 + i);
                self.item(0, hall, "kiosk_stand", x, 7.0, [4.4, 2.8, 2.9], N, &n.name, &Self::two(&n));
            }
        }
        for i in 0..5 {
            let x = w * (0.12 + 0.19 * i as f32);
            // (a wall comes at `end`)
            if (x - end).abs() > 1.2 {
                self.item(0, hall, "litter_bins", x, 0.85, [1.3, 0.45, 1.1], S, "", &[]);
            }
            if (x + 4.0 - end).abs() < 1.2 {
                continue;
            }
            let to = names::town(self.p.seed ^ (900 + i), if i % 2 == 0 { "mediterranean" } else { "east_asia" }, y);
            let a = lines[i as usize % lines.len()].clone();
            self.item(0, hall, "ad_panel", x + 4.0, 0.95, [1.3, 0.25, 2.3], S, &format!("{to}\nFly there with {}", a.name), &Self::two(&a));
        }
        self.item(0, hall, "luggage_trolleys", w - 3.0, 1.2, [4.2, 0.75, 1.0], S, "", &[]);
        self.washroom_block(0, hall, [end, f - 8.0, w, f]);
        self.furnish_hall(0, hall, 5.0, 9.0);
        // ---- bags: belts down from the islands, loops, trains of carts to the apron
        self.door(0, bags, Some(hall), Axis::X, f, 2.4, 1.0, 2.1, "room");
        self.door(0, bags, Some(core), Axis::Z, m0, d - 5.0, 1.0, 2.1, "room");
        let n = ((m0 - 10.0) / 17.0).floor().max(1.0);
        for i in 0..n as i32 {
            let x = 5.0 + (m0 - 10.0) * (i as f32 + 0.5) / n;
            self.item(0, bags, "conveyor", x, f + 7.0, [9.0, 0.95, 1.1], E, "", &[]);
            self.item(0, bags, "baggage_carousel", x, f + 20.0, [4.8, 12.0, 2.6], S, &format!("{}\nMAKE-UP", i + 1), &[]);
            for j in 0..3 {
                self.item(0, bags, "baggage_cart", x + 4.4, f + 15.0 + j as f32 * 3.4, [2.7, 1.5, 1.9], W, "", &[]);
            }
            self.door(0, bags, None, Axis::X, d, x + 5.6, 4.2, 3.6, "airside");
        }
        let e = self.rect(0, core);
        for j in 0..((e[3] - e[1] - 6.0) / 3.0) as i32 {
            for i in 0..((e[2] - e[0] - 3.0) / 2.6) as i32 {
                self.item(0, core, if y >= 1970 { "workstation" } else { "desk" }, e[0] + 2.4 + i as f32 * 2.6, e[1] + 4.0 + j as f32 * 3.0, [1.6, 0.8, 0.75], S, "", &[]);
            }
        }
        // ---- arrivals: down from the gates, passports, carousels
        let run = ((self.p.floor_height_m / 0.165).ceil() - 1.0) * 0.286;
        let ax = w - 7.0 - run;
        self.rise(ax + run, d - 6.5, W, &[(1.1, true), (1.1, true), (1.6, false)]);
        let gaps = ((w - m1 - 8.0) / 30.0).round().max(1.0);
        for i in 0..gaps as i32 {
            let c = m1 + 4.0 + (w - m1 - 8.0) * (i as f32 + 0.5) / gaps;
            self.door(0, claim, Some(pass), Axis::X, pz, c, 11.0, 3.0, "opening");
            for j in 0..4 {
                self.item(0, pass, "passport_booth", c - 4.6 + j as f32 * 3.07, pz + 2.2, [1.4, 1.7, 2.7], S, if j < 2 { "PASSPORTS\nRESIDENTS" } else { "PASSPORTS\nVISITORS" }, &[]);
            }
            let zc = pz + 6.2;
            if c + 5.0 < ax - 1.0 || zc + 1.4 < d - 9.5 {
                self.item(0, pass, "queue_maze", c, zc, [9.4, 2.4, 1.0], S, "", &[SLATE]);
            }
        }
        self.sign(0, pass, ax - 3.0, d - 6.5, 6.0, 0.5, false, "^ PASSPORT CONTROL   BAGGAGE", [YELLOW, BLACK]);
        let e = self.rect(0, claim);
        let n = ((e[2] - e[0]) / 17.0).floor().max(2.0);
        for i in 0..n as i32 {
            let x = e[0] + (e[2] - e[0]) * (i as f32 + 0.5) / n;
            self.item(0, claim, "baggage_carousel", x, (e[1] + e[3]) * 0.5 - 0.4, [5.4, (e[3] - e[1] - 9.5).clamp(6.0, 16.0), 3.2], S, &format!("{}\nBAGGAGE", i + 1), &[]);
            if i > 0 {
                self.item(0, claim, "luggage_trolleys", x - (e[2] - e[0]) / n * 0.5, (e[1] + e[3]) * 0.5, [3.4, 0.7, 1.0], S, "", &[]);
            }
        }
        // ==== upstairs
        let g = 14.0;
        let (s0, s1) = (f, f + if secure { 17.5 } else { 6.0 });
        let sh = s1 + 8.5;
        let gal = self.room(1, "gallery", "Gallery", [0.0, 0.0, w, s0]);
        // the hall stands open to the roof on both sides of the stair, and the glass front is one
        for (a, b) in [(self.te + 0.2, mid - 9.0), (mid + 9.0, w - self.te - 0.2)] {
            let r = [a, self.te + 0.2, b, g];
            let rails = if a < mid { vec![[a, g, b, g], [b, self.te + 0.2, b, g]] } else { vec![[a, g, b, g], [a, self.te + 0.2, a, g]] };
            self.void(r, &rails);
        }
        let half = if secure { (w * 0.13).clamp(18.0, 30.0) } else { 12.0 };
        let sec = self.room(1, if secure { "screening" } else { "departures" }, if secure { "Security" } else { "Passage to departures" }, [mid - half, s0, mid + half, s1]);
        let dep = self.room(1, "departures", "Departure lounge", [0.0, sh, w, d]);
        let walk = 7.5;
        let thru = self.room(1, "departures", "Way to the lounge", [mid - walk, s1, mid + walk, sh]);
        self.door(1, gal, Some(sec), Axis::X, s0, mid, 14.0, 3.2, "opening");
        self.door(1, sec, Some(thru), Axis::X, s1, mid, 12.0, 3.2, "opening");
        self.door(1, thru, Some(dep), Axis::X, sh, mid, 14.0, 3.6, "opening");
        if secure {
            let lanes = ((half * 2.0 - 1.0) / 4.4).floor();
            for i in 0..lanes as i32 {
                self.item(1, sec, "security_lane", mid + (i as f32 - (lanes - 1.0) * 0.5) * 4.4, s1 - 6.2, [4.2, 8.4, 2.35], N, "", &[]);
            }
            for s in [-1.0f32, 1.0] {
                self.item(1, sec, "queue_maze", mid + s * (half * 0.5), s0 + 3.4, [(half - 3.0).min(13.0), 3.6, 1.0], S, "", &[SLATE]);
            }
            self.sign(1, gal, mid, s0 - 1.0, 6.0, 0.5, true, "^ SECURITY   ALL GATES", [YELLOW, BLACK]);
        }
        // landside: food and shops on the gallery, offices behind
        let (a0, a1) = (w * 0.14, mid - half);
        let kinds: [&[&str]; 2] = [&["restaurant", "wc", "cafe"], &["pub", "bookshop", "wc"]];
        for (i, (p, q)) in [(a0, a1), (w - a1, w - a0)].into_iter().enumerate() {
            let n = (((q - p) / 15.0).round() as usize).clamp(1, 3);
            // (without security the airside shops stand back to back with these)
            self.parade(1, [p, s0, q, s1.min(s0 + 9.0)], N, gal, &kinds[i][..n], 40 + i * 5);
            self.seating(1, gal, [p + 2.0, g + 1.8, q - 2.0, g + 4.6], true);
        }
        self.office(1, [0.0, s0, a0, sh], "Airline offices", gal, Axis::X, s0, a0 * 0.5);
        self.office(1, [w - a0, s0, w, sh], "Airport management", gal, Axis::X, s0, w - a0 * 0.5);
        if s1 - (s0 + 9.0) > 3.0 {
            // staff rooms behind the landside shops, reached from the office wings
            for (i, (p, q)) in [(a0, a1), (w - a1, w - a0)].into_iter().enumerate() {
                let host = self.p.levels[1].rooms.iter().position(|r| r.label == if i == 0 { "Airline offices" } else { "Airport management" }).unwrap();
                self.office(1, [p, s0 + 9.0, q, s1], if i == 0 { "Crew rooms" } else { "Border and customs offices" }, host, Axis::Z, if i == 0 { p } else { q }, s0 + 12.0);
            }
        }
        // airside: a parade of shops with their fronts to the lounge
        let line = |k: &[&'static str], n: usize| -> Vec<&'static str> { (0..n).map(|i| k[i % k.len()]).collect() };
        let nl = (((mid - walk - a0) / 14.0).round() as usize).max(2);
        let left = line(if y >= 1955 { &["cafe", "wc", "bookshop", "clothier", "duty_free", "restaurant"] } else { &["wc", "gift_shop", "wine_bar"] }, nl);
        let right = line(if y >= 1955 { &["duty_free", "wc", "electronics", "wine_bar", "gift_shop", "fast_food"] } else { &["duty_free", "wc", "newsagent"] }, nl);
        self.parade(1, [a0, s1, mid - walk, sh], S, dep, &left, 60);
        self.parade(1, [mid + walk, s1, w - a0, sh], S, dep, &right, 80);
        // the airline's own lounge at one end
        let vip = 17.0f32.min(w * 0.09);
        let lounge = self.room(1, "airline_lounge", "Lounge", [0.0, sh, vip, d]);
        let whole = self.rect(1, dep);
        let q = Rect::new(vip + self.ti, whole[1], whole[2], whole[3]);
        (self.p.levels[1].rooms[dep].r, self.p.levels[1].rooms[dep].rect) = (q, q.arr());
        let a = lines[0].clone();
        self.p.levels[1].rooms[lounge].label = format!("{} Lounge", a.name);
        self.door(1, lounge, Some(dep), Axis::Z, vip, sh + 2.2, 1.8, 2.4, "opening");
        self.hang(1, dep, "shop_fascia", vip + self.ti + 0.08, sh + 2.2, [3.4, 0.14, 0.5], E, 2.85, &format!("{} Lounge", a.name), &Self::two(&a));
        let e = self.rect(1, lounge);
        for i in 0..((e[3] - e[1] - 6.5) / 3.2) as i32 {
            for j in 0..((e[2] - e[0] - 1.0) / 3.4) as i32 {
                self.item(1, lounge, if (i + j) % 3 == 0 { "armchair" } else { "sofa" }, e[0] + 1.8 + j as f32 * 3.4, e[1] + 5.4 + i as f32 * 3.2, if (i + j) % 3 == 0 { [0.85, 0.85, 0.9] } else { [2.1, 1.45, 0.85] }, S, "", &[]);
            }
        }
        self.item(1, lounge, "bar_counter", (e[0] + e[2]) * 0.5 - 1.0, e[3] - 1.4, [(e[2] - e[0] - 4.0).max(2.5), 0.75, 1.1], N, "", &[]);
        // ---- the lounge: ways to the piers, seats between, arrivals stair kept clear
        let mut ways: Vec<f32> = self.info.piers.iter().copied().filter(|x| *x > vip + 7.0 && *x < w - 7.0).collect();
        ways.sort_by(f32::total_cmp);
        for (i, x) in ways.clone().into_iter().enumerate() {
            let letter = (b'A' + i as u8) as char;
            self.door(1, dep, None, Axis::X, d, x, 9.0, 3.2, "airside");
            self.sign(1, dep, x, d - 1.6, 6.0, 0.8, true, &format!("^ GATES {letter}"), [YELLOW, BLACK]);
        }
        let mut from = vip + 3.0;
        for x in ways.iter().map(|x| x - 7.0).chain([w - 3.0]) {
            if x - from > 6.0 {
                self.seating(1, dep, [from, sh + 5.4, x, d - 1.6], true);
            }
            from = x + 14.0;
        }
        for (i, x) in [mid - 11.0, mid + 11.0].into_iter().enumerate() {
            let kind = ["cafe", "newsagent"][i];
            let n = self.shop_name(kind, 30 + i);
            self.clear(1, [x - 4.0, sh + 2.6, x + 4.0, sh + 8.4]);
            self.item(1, dep, "kiosk_stand", x, sh + 5.6, [4.4, 2.8, 2.9], N, &n.name, &Self::two(&n));
        }
        self.clear(1, [mid - 6.0, sh, mid + 6.0, d - 1.0]);
        let t = self.flights(true, 10, true);
        self.item(1, dep, "flight_board", mid, d - 2.0, [5.6, 0.3, 3.0], N, &t, &[]);
        self.sign(1, dep, mid, sh + 2.0, 8.0, 0.55, true, "< GATES A   GATES B AND ON >", [YELLOW, BLACK]);
        self.sign(1, dep, w - 5.0, d - 6.5, 5.0, 0.5, false, "^ ARRIVALS   PASSPORTS", [YELLOW, BLACK]);
        self.clear_for_void(1);
        // ---- shell and lights
        self.columns(0, 12.0, &[6.2, 18.0, f + 13.0, d - 9.5]);
        self.columns(1, 12.0, &[g + 5.6, sh + 4.0]);
        for l in 0..2 {
            for r in 0..self.p.levels[l].rooms.len() {
                let e = self.rect(l, r);
                if l == 0 && r == bags {
                    self.light(l, r);
                    continue;
                }
                for (s, on) in [(N, e[1] < 1.0), (S, e[3] > d - 1.0), (W, e[0] < 1.0), (E, e[2] > w - 1.0)] {
                    if on {
                        self.glaze(l, r, s);
                    }
                }
                if !matches!(self.p.levels[l].rooms[r].kind.as_str(), "washroom") && !self.p.levels[l].items.iter().any(|i| i.kind == "light" && i.room == self.p.levels[l].rooms[r].id) {
                    self.light(l, r);
                }
            }
        }
    }

    /// Washrooms as a block in the corner of a hall, whose floor goes round it.
    fn washroom_block(&mut self, l: usize, hall: usize, r: [f32; 4]) {
        // the hall gives up that corner: what is left beside the block becomes part of it by an opening
        let ti = self.ti;
        let e = self.rect(l, hall);
        let q = Rect::new(e[0], e[1], r[0] - ti, e[3]);
        (self.p.levels[l].rooms[hall].r, self.p.levels[l].rooms[hall].rect) = (q, q.arr());
        let bay = self.room(l, "check_in_hall", "East entrance", [r[0], 0.0, self.p.width, r[1]]);
        let c = r[1] * 0.5;
        self.door(l, hall, Some(bay), Axis::Z, r[0], c, r[1] - 1.2, 3.6, "opening");
        // doors and things that stood there belong to the bay now
        let (hid, bid) = (self.p.levels[l].rooms[hall].id.clone(), self.p.levels[l].rooms[bay].id.clone());
        for d in self.p.levels[l].doors.iter_mut().filter(|d| d.a == hid && d.b == "outside" && d.centre > r[0]) {
            d.a = bid.clone();
            d.centre = d.centre.clamp(r[0] + d.width * 0.5 + 0.6, 1.0e6);
        }
        for i in self.p.levels[l].items.iter_mut().filter(|i| i.room == hid && i.rect[0] > r[0] - 1.0) {
            i.room = bid.clone();
        }
        self.washrooms(l, r, N, bay);
    }

    // ------------------------------------------------------------ a pier

    fn pier(&mut self) {
        let (w, d, y) = (self.p.width, self.p.depth, self.y);
        // it is entered from the terminal at the far end (z = depth); the nose is at the front
        let top = self.p.floors as usize - 1;
        let hall = self.room(top, "gates", "Gates", [0.0, 0.0, w, d]);
        self.door(top, hall, None, Axis::X, d, w * 0.5, 9.0f32.min(w - 4.0), 3.2, "airside");
        let mut gates = self.info.gates.clone();
        if gates.is_empty() {
            let n = (d / 42.0).floor().max(1.0) as i32;
            gates = (0..n * 2).map(|i| (format!("A{}", i + 1), Vec2::new(if i % 2 == 0 { -20.0 } else { w + 20.0 }, d - (d / n as f32) * ((i / 2) as f32 + 0.5)))).collect();
        }
        let mid = w * 0.5;
        // the way down the middle: moving walkways where they had them, else a clear floor
        let walks = y >= 1965 && w > 20.0;
        let belt = 1.5;
        if walks {
            let len = 26.0;
            let n = ((d - 16.0) / (len + 9.0)).floor() as i32;
            for i in 0..n {
                let z = d - 12.0 - len * 0.5 - i as f32 * (len + 9.0);
                for s in [-1.0f32, 1.0] {
                    self.item(top, hall, "moving_walkway", mid + s * (belt * 0.5 + 0.1), z, [belt, len, 0.98], if s > 0.0 { S } else { N }, "", &[]);
                }
            }
        }
        let lane = 4.2;
        for s in [-1.0f32, 1.0] {
            let mut l: Vec<(String, f32)> = gates.iter().filter(|g| (g.1.x - mid) * s > 0.0).map(|g| (g.0.clone(), g.1.y.clamp(6.0, d - 8.0))).collect();
            l.sort_by(|a, b| a.1.total_cmp(&b.1));
            let wall = if s > 0.0 { w - self.te } else { self.te };
            let face = if s > 0.0 { W } else { E };
            for (i, (g, z)) in l.iter().enumerate() {
                // the door to the bridge, its number over it and the desk beside
                self.door(top, hall, None, Axis::Z, if s > 0.0 { w } else { 0.0 }, *z, 1.7, 2.4, "airside");
                self.gate(top, hall, g, wall - s * 1.3, z + 2.9, face);
                self.sign(top, hall, wall - s * 2.6, *z, 1.6, 0.7, false, g, [YELLOW, BLACK]);
                self.sign(top, hall, mid + s * (lane - 0.4), z + 6.0, 1.3, 0.6, true, g, [YELLOW, BLACK]);
                let lo = z + 5.2;
                let hi = l.get(i + 1).map_or(d - 5.0, |q| q.1 - 2.2);
                let (x0, x1) = if s > 0.0 { (mid + lane, w - 1.4) } else { (1.4, mid - lane) };
                if hi - lo > 3.0 {
                    // seats in rows across the pier, so people look out at the aircraft
                    let cells = ((hi - lo) / 24.0).ceil().max(1.0);
                    for c in 0..cells as i32 {
                        let (a, b) = (lo + (hi - lo) * c as f32 / cells, lo + (hi - lo) * (c + 1) as f32 / cells - 1.4);
                        self.seating(top, hall, [x0, a, x1, b], true);
                    }
                }
                if i == 0 && z > &9.0 {
                    self.seating(top, hall, [x0, 2.5, x1, z - 2.4], true);
                }
            }
            // something to eat halfway, and to throw away
            if let Some(z) = l.iter().map(|g| g.1 + 14.0).find(|z| (*z - d * 0.5).abs() < d * 0.3) {
                let n = self.shop_name(if s > 0.0 { "cafe" } else { "newsagent" }, if s > 0.0 { 50 } else { 51 });
                let x = mid + s * (w * 0.25 + lane * 0.5);
                self.clear(top, [x - 3.4, z - 3.6, x + 3.4, z + 3.6]);
                self.item(top, hall, "kiosk_stand", x, z, [4.2, 2.6, 2.9], if s > 0.0 { W } else { E }, &n.name, &Self::two(&n));
            }
            for z in [d * 0.22, d * 0.5, d * 0.8] {
                let x = mid + s * (lane - 0.2);
                self.clear(top, [x - 0.8, z - 1.2, x + 0.8, z + 1.2]);
                self.item(top, hall, "litter_bins", x, z, [1.3, 0.45, 1.1], if s > 0.0 { E } else { W }, "", &[]);
            }
        }
        let a = self.info.airlines[0].clone();
        self.item(top, hall, "ad_panel", mid, 2.4, [1.6, 0.25, 2.4], S, &format!("{}\nWelcome aboard", a.name), &Self::two(&a));
        self.sign(top, hall, mid, d - 3.0, 6.0, 0.5, true, "^ ARRIVALS   BAGGAGE   WAY OUT", [YELLOW, BLACK]);
        if top > 0 {
            // under the gates: crews, workshops and carts, open to the apron
            let n = (d / 30.0).round().max(1.0) as i32;
            for i in 0..n {
                let (a, b) = (d * i as f32 / n as f32, d * (i + 1) as f32 / n as f32);
                let r = self.room(0, "ramp_services", ["Ramp crew room", "Baggage run", "Ground equipment store"][i as usize % 3], [0.0, a, w, b]);
                let c = (a + b) * 0.5;
                for x in [0.0, w] {
                    self.door(0, r, None, Axis::Z, x, c, 4.0, 3.4, "airside");
                }
                for j in 0..3 {
                    self.item(0, r, "baggage_cart", w * 0.3 + j as f32 * w * 0.2, a + 3.6, [2.6, 1.5, 1.9], S, "", &[]);
                }
                self.item(0, r, "workbench", w * 0.5, b - 1.2, [2.4, 0.8, 0.9], N, "", &[]);
                self.light(0, r);
            }
            // (nobody walks here from the gates: it opens to the apron)
        }
        self.light(top, hall);
        for s in [N, W, E] {
            self.glaze(top, hall, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::architect::{Library, Profile};

    fn rs(year: i32) -> RuleSet {
        let (p, _) = crate::architect::profile_from(&serde_json::json!({"year": year}));
        let _: &Profile = &p;
        Library::get().resolve(&p).unwrap()
    }

    /// Every room and every gate can be walked to from the door, over sizes and years; nothing stands in a wall.
    #[test]
    fn terminals_can_be_walked_through() {
        let mut bad = vec![];
        for year in [1922, 1938, 1956, 1972, 1998, 2024, 2060] {
            let rs = rs(year);
            for (b, w, d, f) in [("airport_terminal", 26.0, 11.0, 1), ("airport_terminal", 30.0, 13.0, 1), ("airport_terminal", 46.0, 24.0, 1), ("airport_terminal", 96.0, 33.0, 1), ("airport_terminal", 120.0, 41.0, 2), ("airport_terminal", 190.0, 46.0, 2), ("airport_terminal", 170.0, 66.0, 2), ("airport_terminal", 250.0, 66.0, 2), ("airport_terminal", 330.0, 66.0, 2), ("airport_pier", 24.0, 170.0, 2)] {
                for seed in 1..=2 {
                    let i = Input { building: b.into(), width: Some(w), depth: Some(d), floors: Some(f), tier: "middle".into(), seed, ..Default::default() };
                    match plan(&rs, &i, &Info::default()) {
                        Err(e) => bad.push(format!("{year} {b} {w}x{d}x{f}: {e}")),
                        Ok(p) => {
                            for l in &p.levels {
                                for it in &l.items {
                                    let r = l.rooms.iter().find(|r| r.id == it.room).unwrap();
                                    if !Rect::new(-0.5, -0.5, w + 0.5, d + 0.5).contains(&it.body) || it.mount_height <= 0.0 && it.item != "portal" && !r.r.shrink(-0.06).contains(&it.body) {
                                        bad.push(format!("{year} {b} {w}x{d}: {} at {:?} is not in {} {:?}", it.item, it.rect, r.label, r.rect));
                                    }
                                }
                                let solid: Vec<&Item> = l.items.iter().filter(|i| i.mount_height <= 0.0 && i.kind != "light" && !matches!(i.item.as_str(), "portal" | "queue_maze")).collect();
                                for (k, a) in solid.iter().enumerate() {
                                    for c in &solid[k + 1..] {
                                        if a.body.shrink(0.06).overlaps(&c.body.shrink(0.06)) {
                                            bad.push(format!("{year} {b} {w}x{d} level {}: {} {:?} stands in {} {:?}", l.index, a.item, a.rect, c.item, c.rect));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "{} faults:\n{}", bad.len(), bad.iter().take(60).cloned().collect::<Vec<_>>().join("\n"));
    }
}
