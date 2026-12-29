//! Sheds and parking decks from the inside: the steel or concrete that holds the roof up, sheet cladding, and the
//! markings on the floor. `frame` lays it out from the plan (clear of doors, windows and what stands along the
//! walls), `draw` builds it as part of the storey's mesh (interior.rs), `solids` are the posts a body bumps into.

use super::floorplan::{Level, Room};
use super::furniture::plain;
use super::geom::{hash_str, Axis};
use super::interior::Hole;
use super::kit::{Kb, Mat};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// Depth of the purlins the roof sheets lie on, and of the sheets' ribs.
const PURLIN: f32 = 0.18;
const RIB: f32 = 0.04;
/// How far a steel post stands into the room.
const POST: f32 = 0.42;
/// A parking bay, and the side of a concrete column.
const BAY: [f32; 2] = [2.5, 5.0];
const COLUMN: f32 = 0.45;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Rolled steel beams on steel posts.
    #[default]
    Beams,
    /// Lattice girders on steel posts, in high halls.
    Trusses,
    /// Concrete beams and columns over marked bays.
    Deck,
}

/// Sliding doors across the front of a hangar or a works hall, shut (kit_building.rs `hall` has them from outside).
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Gate {
    /// From and to along the front, and height.
    pub x: [f32; 2],
    pub h: f32,
    /// Leaves side by side: an odd number, the door for people is in the middle one.
    pub leaves: u32,
    /// Bottom and top of the panes in each leaf.
    pub pane: [f32; 2],
    /// The door for people: from, to and its top.
    pub door: [f32; 3],
}

/// How far the gate stands into the room.
const GATE: f32 = 0.34;

impl Gate {
    pub fn leaf(&self, i: u32) -> [f32; 2] {
        let w = (self.x[1] - self.x[0]) / self.leaves as f32;
        [self.x[0] + w * i as f32, self.x[0] + w * (i + 1) as f32]
    }
    /// The panes along the front: middle and width of each.
    pub fn panes(&self) -> Vec<(f32, f32)> {
        (0..self.leaves).map(|i| self.leaf(i)).map(|[a, b]| ((a + b) * 0.5, b - a - 1.1)).filter(|p| p.1 > 0.6).collect()
    }
}

/// The gate of a room (rect in the building's plan) that has one: the great hall behind the front of such a building.
pub fn gate(building: &str, kind: &str, r: [f32; 4], floor_h: f32) -> Option<Gate> {
    let w = r[2] - r[0];
    if !matches!(building, "hangar" | "works_hall") || !matches!(kind, "hangar" | "factory_floor") || r[1] > 0.7 || w < 9.0 || floor_h < 4.5 {
        return None;
    }
    let x = [round(r[0] + 0.6), round(r[2] - 0.6)];
    let n = ((x[1] - x[0]) / 5.5).round().max(3.0) as u32;
    let h = round((floor_h * 0.58).min(floor_h - 1.6));
    let pane = [round(h * 0.62), round(h * 0.62 + (h * 0.16).min(1.2))];
    Some(Gate { x, h, leaves: n | 1, pane, door: [0.0; 3] })
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Frame {
    pub kind: Kind,
    /// The frames stand one after the other along x (else along z).
    pub along_x: bool,
    /// Height of the beams or girders.
    pub depth: f32,
    /// Where each frame stands on that axis, and whether it has a post at the low and the high wall.
    pub at: Vec<(f32, bool, bool)>,
    /// Sheet metal above the blockwork.
    pub clad: bool,
    pub paint: u32,
    /// Free-standing columns (middle) and parking bays (rect, the side its head is on: -1 or 1 across the frames).
    pub columns: Vec<[f32; 2]>,
    pub bays: Vec<([f32; 4], f32)>,
    pub gate: Option<Gate>,
}

fn round(v: f32) -> f32 {
    (v * 1000.0).round() / 1000.0
}

/// Is this a shed or a parking deck, and how is it built? `h` is the height of the ceiling.
pub fn frame(building: &str, e: u8, l: &Level, r: &Room, h: f32) -> Option<Frame> {
    let deck = r.kind == "parking_deck";
    if r.outdoor || !(4..=6).contains(&e) || !deck && !matches!(r.kind.as_str(), "hangar" | "factory_floor" | "warehouse_floor") {
        return None;
    }
    let [x0, z0, x1, z1] = r.rect;
    let along_x = x1 - x0 >= z1 - z0;
    let ((a0, a1), (c0, c1)) = if along_x { ((x0, x1), (z0, z1)) } else { ((z0, z1), (x0, x1)) };
    let (long, span) = (a1 - a0, c1 - c0);
    if span < 6.0 {
        return None;
    }
    let mut f = Frame { along_x, paint: (hash_str(building) ^ l.items.len() as u64) as u32 % 4, ..Default::default() };
    if deck {
        f.kind = Kind::Deck;
        f.depth = 0.42;
        if h < 2.45 + f.depth * 0.5 {
            return None;
        }
        lay_deck(&mut f, l, r, (a0, a1), (c0, c1));
        return Some(f);
    }
    f.clad = e >= 5 && super::Library::get().wall_of(building) == "metal";
    let under = h - RIB - PURLIN;
    if h >= 6.0 && span > 9.0 {
        f.kind = Kind::Trusses;
        f.depth = (span / 16.0).clamp(0.7, 2.6).min(h * 0.2);
    } else {
        f.depth = (span / 30.0).clamp(0.24, 0.6);
    }
    f.depth = round(f.depth);
    if under - f.depth < 2.55 {
        return None;
    }
    f.gate = gate(building, &r.kind, r.rect, h + super::floorplan::SLAB_M).map(|mut g| {
        if let Some(d) = l.doors.iter().find(|d| d.axis == Axis::X && d.at < 0.7 && (d.a == r.id || d.b == r.id)) {
            g.door = [round(d.centre - d.width * 0.5), round(d.centre + d.width * 0.5), d.height];
        }
        // (its panes are windows of the plan)
        if let Some(w) = l.windows.iter().find(|w| w.room == r.id && w.axis == Axis::X && w.at < 0.7) {
            g.pane = [w.sill, w.head];
        }
        g
    });
    // what a post at `v` along the wall at `side` would stand in the way of
    let free = |v: f32, high: bool| {
        if f.gate.as_ref().is_some_and(|g| along_x && !high && v > g.x[0] - 0.2 && v < g.x[1] + 0.2) {
            return false;
        }
        let wall = if high { c1 } else { c0 };
        let door = |axis: Axis, at: f32, centre: f32, width: f32| (axis == Axis::X) == along_x && (at - wall).abs() < 0.8 && (centre - v).abs() < width * 0.5 + 0.22;
        !l.doors.iter().any(|d| (d.a == r.id || d.b == r.id) && door(d.axis, d.at, d.centre, d.width))
            && !l.windows.iter().any(|w| w.room == r.id && door(w.axis, w.at, w.centre, w.width))
            && !l.items.iter().any(|i| {
                let q = if along_x { i.rect } else { [i.rect[1], i.rect[0], i.rect[3], i.rect[2]] };
                let near = if high { q[3] > c1 - POST - 0.03 } else { q[1] < c0 + POST + 0.03 };
                i.room == r.id && i.kind != "light" && near && q[0] < v + 0.16 && q[2] > v - 0.16
            })
    };
    let n = (long / 7.0).round().max(1.0) as i32;
    for j in 0..n {
        let v = a0 + long * (j as f32 + 0.5) / n as f32;
        // a little to one side if that clears both ends, else as many posts as find room
        let tries = [0.0f32, 0.35, -0.35, 0.7, -0.7, 1.05, -1.05, 1.4, -1.4];
        let score = |o: &f32| free(v + o, false) as i32 + free(v + o, true) as i32;
        let mut best = (0.0, score(&0.0));
        for o in &tries[1..] {
            if best.1 < 2 && score(o) > best.1 {
                best = (*o, score(o));
            }
        }
        let v = v + best.0;
        f.at.push((round(v), free(v, false), free(v, true)));
    }
    Some(f)
}

/// Rows of bays either side of the aisles, columns between them, a beam over every third line.
fn lay_deck(f: &mut Frame, l: &Level, r: &Room, (a0, a1): (f32, f32), (c0, c1): (f32, f32)) {
    let span = c1 - c0;
    let rows = (span / 16.0).floor().max(1.0);
    let module = span / rows;
    // (a cross aisle at both ends)
    let ends = if a1 - a0 > 30.0 { 6.0 } else { 0.5 };
    let n = ((a1 - a0 - 2.0 * ends) / (BAY[0] * 3.0)).floor().max(0.0) as i32;
    let first = (a0 + a1) * 0.5 - n as f32 * BAY[0] * 1.5;
    let real = |a: f32, c: f32| if f.along_x { [a, c] } else { [c, a] };
    // doors, stairs and what else stands on the deck keep their way
    let blocked = |q: [f32; 4], pad: f32| {
        let hit = |b: [f32; 4]| q[0] < b[2] + pad && b[0] < q[2] + pad && q[1] < b[3] + pad && b[1] < q[3] + pad;
        l.doors.iter().any(|d| (d.a == r.id || d.b == r.id) && {
            let (x, z) = if d.axis == Axis::X { (d.centre, d.at) } else { (d.at, d.centre) };
            let g = d.width * 0.5 + 0.3;
            hit([x - g, z - g, x + g, z + g])
        }) || l.voids.iter().any(|v| hit(*v))
            || l.rooms.iter().any(|o| o.id != r.id && q[0] < o.rect[2] && o.rect[0] < q[2] && q[1] < o.rect[3] && o.rect[1] < q[3])
            || l.items.iter().any(|i| i.room == r.id && i.kind != "light" && i.mount_height <= 0.0 && hit(i.rect))
    };
    let rect = |a: [f32; 2], c: [f32; 2]| {
        let (p, q) = (real(a[0], c[0]), real(a[1], c[1]));
        [round(p[0]), round(p[1]), round(q[0]), round(q[1])]
    };
    let deep = BAY[1].min((module - 5.0) * 0.5);
    let (mut bays, mut columns) = (vec![], vec![]);
    for k in 0..rows as i32 {
        let (lo, hi) = (c0 + module * k as f32, c0 + module * (k + 1) as f32);
        // (the columns stand between the heads of two rows)
        let gap = |inner: bool| if inner { COLUMN * 0.5 + 0.05 } else { 0.12 };
        for (from, to, head) in [(lo + gap(k > 0), lo + gap(k > 0) + deep, -1.0), (hi - gap(k + 1 < rows as i32) - deep, hi - gap(k + 1 < rows as i32), 1.0)] {
            for i in 0..n * 3 {
                let a = first + i as f32 * BAY[0];
                let q = rect([a, a + BAY[0]], [from, to]);
                if deep > 4.0 && !blocked(q, 0.9) {
                    bays.push((q, head));
                }
            }
        }
    }
    let lines: Vec<f32> = if n > 0 { (0..=n).map(|i| first + i as f32 * BAY[0] * 3.0).collect() } else { vec![(a0 + a1) * 0.5] };
    for a in lines {
        f.at.push((round(a), false, false));
        for k in 1..rows as i32 {
            let c = c0 + module * k as f32;
            let g = COLUMN * 0.5;
            if !blocked(rect([a - g, a + g], [c - g, c + g]), 0.6) {
                let p = real(a, c);
                columns.push([round(p[0]), round(p[1])]);
            }
        }
    }
    f.bays = bays;
    f.columns = columns;
}

impl Frame {
    /// Height of the underside of what spans the room, below a ceiling at `h`.
    pub fn clear(&self, h: f32) -> f32 {
        if self.kind == Kind::Deck { h - self.depth } else { h - RIB - PURLIN - self.depth }
    }

    /// A lamp at (x, z) moved clear of the beams.
    pub fn beside(&self, q: Vec2) -> Vec2 {
        let v = if self.along_x { q.x } else { q.y };
        let Some(b) = self.at.iter().map(|a| a.0).min_by(|a, b| (a - v).abs().total_cmp(&(b - v).abs())) else { return q };
        let gap = v - b;
        if gap.abs() >= 0.75 {
            return q;
        }
        let v = b + if gap < 0.0 { -0.75 } else { 0.75 };
        if self.along_x { Vec2::new(v, q.y) } else { Vec2::new(q.x, v) }
    }

    /// Posts and columns as rectangles on the floor of `room`.
    pub fn solids(&self, room: [f32; 4]) -> Vec<[f32; 4]> {
        let g = COLUMN * 0.5;
        let mut out: Vec<_> = self.columns.iter().map(|c| [c[0] - g, c[1] - g, c[0] + g, c[1] + g]).collect();
        let [x0, z0, x1, z1] = room;
        if let Some(q) = &self.gate {
            let (a, b) = if q.door[1] > q.door[0] { (q.door[0] - 0.02, q.door[1] + 0.02) } else { (q.x[1], q.x[1]) };
            out.extend([[q.x[0], z0, a, z0 + GATE], [b, z0, q.x[1], z0 + GATE]].into_iter().filter(|r| r[2] - r[0] > 0.05));
        }
        for (v, lo, hi) in &self.at {
            let w = 0.11;
            if *lo {
                out.push(if self.along_x { [v - w, z0, v + w, z0 + POST] } else { [x0, v - w, x0 + POST, v + w] });
            }
            if *hi {
                out.push(if self.along_x { [v - w, z1 - POST, v + w, z1] } else { [x1 - POST, v - w, x1, v + w] });
            }
        }
        out
    }

    fn steel(&self, old: bool) -> Mat {
        plain(if old { [0.24, 0.29, 0.25] } else { [[0.52, 0.54, 0.55], [0.4, 0.2, 0.15], [0.24, 0.32, 0.42], [0.62, 0.62, 0.6]][self.paint as usize % 4] }, 0.5)
    }
}

/// A rolled section from `a` to `b`: its web lies along `up`, `wide` is the breadth of its flanges.
fn section(k: &mut Kb, a: Vec3, b: Vec3, up: Vec3, deep: f32, wide: f32, m: &Mat) {
    let t = (b - a).normalize();
    let side = t.cross(up);
    let (c, half) = ((a + b) * 0.5, a.distance(b) * 0.5);
    let ft = (deep * 0.05).clamp(0.01, 0.022);
    for s in [-1.0, 1.0] {
        k.block(c + up * (s * (deep - ft) * 0.5), [t, up, side], Vec3::new(half, ft * 0.5, wide * 0.5), m);
    }
    k.block(c, [t, up, side], Vec3::new(half, deep * 0.5 - ft, ft * 0.35), m);
}

fn bar(k: &mut Kb, a: Vec3, b: Vec3, up: Vec3, deep: f32, wide: f32, m: &Mat) {
    let t = (b - a).normalize();
    let side = t.cross(up).normalize();
    k.block((a + b) * 0.5, [t, side.cross(t), side], Vec3::new(a.distance(b) * 0.5, deep * 0.5, wide * 0.5), m);
}

/// The profile of trapezoid sheets between `a` and `b`: points (along, out of the wall).
fn ribs(a: f32, b: f32, pitch: f32) -> Vec<(f32, f32)> {
    let n = ((b - a) / pitch).round().max(1.0) as usize;
    let p = (b - a) / n as f32;
    let mut v = vec![(a, 0.0)];
    for i in 0..n {
        let x = a + p * i as f32;
        v.extend([(x + p * 0.3, 0.0), (x + p * 0.42, RIB), (x + p * 0.72, RIB), (x + p * 0.84, 0.0)]);
    }
    v.push((b, 0.0));
    v
}

/// Upright sheets on a wall face (x along it, z out of it) from `low` to `h`, cut round the holes, with a folded trim.
pub fn cladding(k: &mut Kb, half: f32, low: f32, h: f32, holes: &[Hole], m: &Mat) {
    let prof = ribs(-half, half, 0.33);
    let cut: Vec<&Hole> = holes.iter().filter(|q| q.y1 > low).collect();
    for w in prof.windows(2) {
        let ((xa, za), (xb, zb)) = (w[0], w[1]);
        let mut xs = vec![xa, xb];
        xs.extend(cut.iter().flat_map(|q| [q.a, q.b]).filter(|x| *x > xa + 1e-3 && *x < xb - 1e-3));
        xs.sort_by(f32::total_cmp);
        let z = |x: f32| za + (zb - za) * (x - xa) / (xb - xa);
        let n = Vec3::new(-(zb - za), 0.0, xb - xa).normalize();
        for p in xs.windows(2) {
            let mid = (p[0] + p[1]) * 0.5;
            // upright pieces between the holes over this strip
            let mut over: Vec<(f32, f32)> = cut.iter().filter(|q| q.a < mid && mid < q.b).map(|q| (q.y0.max(low), q.y1)).collect();
            over.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut y = low;
            for (a, b) in over.into_iter().chain([(h, h)]) {
                if a - y > 0.01 {
                    let v = |x: f32, y: f32| Vec3::new(x, y, z(x) + 0.001);
                    k.quad_uv([v(p[0], y), v(p[1], y), v(p[1], a), v(p[0], a)], [[p[0], y], [p[1], y], [p[1], a], [p[0], a]], n, m, [1.0; 4]);
                }
                y = y.max(b);
            }
        }
    }
    let trim = Mat { col: m.col * 0.72, ..*m };
    let out = RIB + 0.012;
    // (a sill between the blockwork and the sheets)
    let mut x = -half;
    let mut doors: Vec<(f32, f32)> = holes.iter().filter(|q| q.y0 < low + 0.05 && q.y1 > low - 0.05).map(|q| (q.a, q.b)).collect();
    doors.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (a, b) in doors.into_iter().chain([(half, half)]) {
        if a - x > 0.05 {
            k.bx([x, low - 0.03, 0.0], [a, low + 0.03, out + 0.02], &trim);
        }
        x = x.max(b);
    }
    for q in cut {
        let (y0, w) = (q.y0.max(low), 0.09);
        k.bx([q.a - w, y0, 0.0], [q.a, q.y1, out], &trim);
        k.bx([q.b, y0, 0.0], [q.b + w, q.y1, out], &trim);
        k.bx([q.a - w, q.y1, 0.0], [q.b + w, q.y1 + w, out], &trim);
        if q.y0 > low {
            k.bx([q.a - w, q.y0 - w, 0.0], [q.b + w, q.y0, out], &trim);
        }
    }
}

/// Everything but the walls and the floor's own surface, in the building's coordinates, the floor at y = 0.
/// `h` is the height of the ceiling; the roof sheets take its place.
pub fn draw(k: &mut Kb, f: &Frame, room: [f32; 4], h: f32, old: bool) {
    let [x0, z0, x1, z1] = room;
    let ((a0, a1), (c0, c1)) = if f.along_x { ((x0, x1), (z0, z1)) } else { ((z0, z1), (x0, x1)) };
    let p = |a: f32, y: f32, c: f32| if f.along_x { Vec3::new(a, y, c) } else { Vec3::new(c, y, a) };
    let along = p(1.0, 0.0, 0.0);
    let across = p(0.0, 0.0, 1.0);
    if f.kind == Kind::Deck {
        return draw_deck(k, f, h, (c0, c1), &p, along, across);
    }
    let steel = f.steel(old);
    if let Some(g) = &f.gate {
        draw_gate(k, g, z0, &steel);
    }
    // the roof sheets, seen from below, and the purlins that carry them
    let sheet = plain([0.8, 0.81, 0.81], 0.45);
    let top = h - 0.008;
    for w in ribs(a0, a1, 0.33).windows(2) {
        let ((a, da), (b, db)) = (w[0], w[1]);
        let n = (Vec3::NEG_Y * (b - a) - along * (db - da)).normalize();
        k.quad_uv([p(a, top - da, c0), p(b, top - db, c0), p(b, top - db, c1), p(a, top - da, c1)], [[c0, a], [c0, b], [c1, b], [c1, a]], n, &sheet, [0.92; 4]);
    }
    let under = h - RIB - PURLIN;
    let np = ((c1 - c0) / 2.2).round().max(2.0) as i32;
    let galv = plain([0.6, 0.61, 0.62], 0.4);
    for j in 0..=np {
        let c = (c0 + (c1 - c0) * j as f32 / np as f32).clamp(c0 + 0.05, c1 - 0.05);
        let (y0, y1) = (under, h - RIB);
        // a cold-rolled channel: a web and two short flanges
        k.block(p((a0 + a1) * 0.5, (y0 + y1) * 0.5, c), [along, Vec3::Y, across], Vec3::new((a1 - a0) * 0.5, PURLIN * 0.5, 0.003), &galv);
        for (y, s) in [(y0 + 0.003, 1.0), (y1 - 0.003, -1.0)] {
            k.block(p((a0 + a1) * 0.5, y, c + s * 0.033), [along, Vec3::Y, across], Vec3::new((a1 - a0) * 0.5, 0.003, 0.033), &galv);
        }
    }
    let low = under - f.depth;
    for (v, post0, post1) in &f.at {
        let v = *v;
        if f.kind == Kind::Trusses {
            let (hi, lo) = (under - 0.08, low + 0.07);
            section(k, p(v, hi, c0), p(v, hi, c1), Vec3::Y, 0.16, 0.18, &steel);
            section(k, p(v, lo, c0), p(v, lo, c1), Vec3::Y, 0.14, 0.16, &steel);
            // lattice bars, leaning by turns, an upright at every second point
            let n = (((c1 - c0) / (f.depth * 1.1)).round() as i32 / 2 * 2).max(4);
            let at = |i: i32| c0 + (c1 - c0) * i as f32 / n as f32;
            for i in 0..n {
                let (ya, yb) = if i % 2 == 0 { (lo + 0.06, hi - 0.07) } else { (hi - 0.07, lo + 0.06) };
                bar(k, p(v, ya, at(i)), p(v, yb, at(i + 1)), along, 0.08, 0.08, &steel);
                if i % 2 == 0 && i > 0 {
                    bar(k, p(v, lo + 0.06, at(i)), p(v, hi - 0.07, at(i)), along, 0.06, 0.06, &steel);
                    // the plate they are welded to
                    k.block(p(v, lo + 0.13, at(i)), [across, Vec3::Y, along], Vec3::new(0.17, 0.1, 0.006), &steel);
                }
            }
        } else {
            section(k, p(v, under - f.depth * 0.5, c0), p(v, under - f.depth * 0.5, c1), Vec3::Y, f.depth, (f.depth * 0.45).max(0.14), &steel);
        }
        for (post, wall, s) in [(*post0, c0, 1.0), (*post1, c1, -1.0)] {
            let c = wall + s * POST * 0.5;
            if post {
                section(k, p(v, 0.02, c), p(v, under, c), across, POST - 0.02, 0.2, &steel);
                k.block(p(v, 0.012, c), [along, Vec3::Y, across], Vec3::new(0.17, 0.012, POST * 0.5 + 0.03), &steel);
                for (da, dc) in [(-0.13, -0.12), (0.13, -0.12), (-0.13, 0.12), (0.13, 0.12)] {
                    k.block(p(v + da, 0.036, c + dc), [along, Vec3::Y, across], Vec3::new(0.014, 0.012, 0.014), &galv);
                }
                if f.kind == Kind::Beams {
                    // the haunch that stiffens the corner
                    let r = f.depth * 1.3;
                    bar(k, p(v, low - r, wall + s * POST), p(v, low, wall + s * (POST + r)), along, 0.014, 0.16, &steel);
                }
            } else {
                // no room for a post: a bracket on the wall
                k.block(p(v, low - 0.12, wall + s * 0.12), [along, Vec3::Y, across], Vec3::new(0.12, 0.12, 0.12), &steel);
            }
        }
    }
}

/// The leaves hang on two tracks one behind the other: sheets outside, seen from behind, on a frame of box sections.
fn draw_gate(k: &mut Kb, g: &Gate, z0: f32, steel: &Mat) {
    let sheet = plain([0.76, 0.77, 0.77], 0.45);
    let galv = plain([0.6, 0.61, 0.62], 0.4);
    let (dark, yellow) = (plain([0.05, 0.05, 0.05], 0.8), plain([0.82, 0.6, 0.1], 0.5));
    let panes = g.panes();
    for i in 0..g.leaves {
        let [a, b] = g.leaf(i);
        let z = z0 + if i % 2 == 0 { 0.08 } else { 0.2 };
        let (mid, half) = ((a + b) * 0.5, (b - a) * 0.5 + 0.06);
        let mut holes = vec![];
        if let Some((c, w)) = panes.iter().find(|p| (p.0 - mid).abs() < 0.1) {
            holes.push(Hole { a: c - w * 0.5 - mid, b: c + w * 0.5 - mid, y0: g.pane[0], y1: g.pane[1], kind: "window".into() });
        }
        if g.door[1] > g.door[0] && g.door[0] > a && g.door[1] < b {
            holes.push(Hole { a: g.door[0] - mid, b: g.door[1] - mid, y0: 0.0, y1: g.door[2], kind: "door".into() });
        }
        let mut o = Kb::default();
        cladding(&mut o, half, 0.04, g.h, &holes, &sheet);
        // the frame: stiles, rails, and braces in the lowest field
        let (f0, f1) = (RIB + 0.006, RIB + 0.086);
        let fm = (f0 + f1) * 0.5;
        for s in [-1.0, 1.0] {
            o.bx([s * (half - 0.05) - 0.05, 0.04, f0], [s * (half - 0.05) + 0.05, g.h, f1], steel);
        }
        let n = (g.h / 1.7).round().max(2.0) as i32;
        let mut rails = vec![(0.04, 0.24), (g.h - 0.14, g.h)];
        rails.extend((1..n).map(|j| g.h * j as f32 / n as f32).filter(|y| !holes.iter().any(|q| *y > q.y0 - 0.12 && *y < q.y1 + 0.12 && q.y0 > 0.1)).map(|y| (y - 0.04, y + 0.04)));
        for q in &holes {
            rails.push((q.y1 + 0.02, q.y1 + 0.1));
            if q.y0 > 0.1 {
                rails.push((q.y0 - 0.1, q.y0 - 0.02));
            }
            for x in [q.a - 0.09, q.b + 0.01] {
                o.bx([x, q.y0.max(0.04), f0], [x + 0.08, q.y1, f1], steel);
            }
            // the reveal through the sheets, back to the wall
            let back = z0 - z;
            let trim = Mat { col: sheet.col * 0.72, ..sheet };
            for x in [q.a - 0.012, q.b] {
                o.bx([x, q.y0, back], [x + 0.012, q.y1, f1], &trim);
            }
            o.bx([q.a, q.y1, back], [q.b, q.y1 + 0.012, f1], &trim);
            if q.y0 > 0.1 {
                o.bx([q.a, q.y0 - 0.012, back], [q.b, q.y0, f1], &trim);
            }
        }
        for (y0, y1) in rails {
            let mut x = -half + 0.1;
            let mut cut: Vec<_> = holes.iter().filter(|q| q.y0 < y0 && q.y1 > y0).collect();
            cut.sort_by(|a, b| a.a.total_cmp(&b.a));
            for (p, q) in cut.iter().map(|q| (q.a - 0.09, q.b + 0.09)).chain([(half - 0.1, half)]) {
                if p - x > 0.05 {
                    o.bx([x, y0, f0], [p, y1, f1], steel);
                }
                x = q;
            }
        }
        if holes.iter().all(|q| q.y0 > 0.1) {
            let y = g.h / n as f32 - 0.04;
            for s in [-1.0, 1.0] {
                bar(&mut o, Vec3::new(-s * (half - 0.1), 0.24, fm), Vec3::new(s * (half - 0.1), y, fm - s * 0.012), Vec3::Y, 0.05, 0.012, steel);
            }
        }
        // rubber down the edge, a wheel box at either end, a drive on every second leaf
        o.bx([half, 0.05, f0 - 0.03], [half + 0.03, g.h - 0.02, f1 - 0.02], &dark);
        for s in [-1.0, 1.0] {
            let x = s * (half - 0.32);
            o.bx([x - 0.16, 0.03, f0 - 0.02], [x + 0.16, 0.2, f1 + 0.025], &galv);
        }
        if i % 2 == 1 {
            o.eased(Vec3::new(-half + 0.75, 0.42, f1 + 0.06), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.2, 0.13, 0.06), 0.02, &yellow);
            o.tube(&[Vec3::new(-half + 0.75, 0.55, f1 + 0.02), Vec3::new(-half + 0.75, 1.5, f1 + 0.02)], 0.012, 8, &dark);
            o.eased(Vec3::new(-half + 0.75, 1.58, f1 + 0.03), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(0.07, 0.1, 0.03), 0.01, &galv);
        }
        k.place(&o, Vec3::new(mid, 0.0, z), 0.0);
    }
    // rails let into the floor, and the box girder that guides the leaves at the top
    for z in [0.17, 0.29] {
        k.bx([g.x[0], 0.0, z0 + z - 0.05], [g.x[1], 0.003, z0 + z + 0.05], &dark);
        k.bx([g.x[0], 0.0, z0 + z - 0.02], [g.x[1], 0.006, z0 + z + 0.02], &galv);
    }
    let c = (g.x[0] + g.x[1]) * 0.5;
    let wide = (g.x[1] - g.x[0]) * 0.5 + 0.3;
    section(k, Vec3::new(c - wide, g.h + 0.22, z0 + 0.19), Vec3::new(c + wide, g.h + 0.22, z0 + 0.19), Vec3::Y, 0.46, GATE, steel);
}

fn draw_deck(k: &mut Kb, f: &Frame, h: f32, (c0, c1): (f32, f32), p: &dyn Fn(f32, f32, f32) -> Vec3, along: Vec3, across: Vec3) {
    let raw = Mat { col: Vec3::splat(0.36), ..super::furniture::floated([0.6; 3]) };
    let under = h - f.depth;
    for (v, ..) in &f.at {
        k.block(p(*v, under + f.depth * 0.5, (c0 + c1) * 0.5), [along, Vec3::Y, across], Vec3::new(0.2, f.depth * 0.5, (c1 - c0) * 0.5), &raw);
    }
    let (yellow, black, white) = (plain([0.82, 0.63, 0.14], 0.6), plain([0.07, 0.07, 0.07], 0.65), plain([0.8, 0.8, 0.77], 0.75));
    let g = COLUMN * 0.5;
    for c in &f.columns {
        k.bx([c[0] - g, 0.0, c[1] - g], [c[0] + g, under, c[1] + g], &raw);
        // painted where cars come close
        for (y0, y1, m) in [(0.1, 0.4, &black), (0.4, 0.7, &yellow), (0.7, 1.0, &black), (1.0, 1.3, &yellow)] {
            k.bx([c[0] - g - 0.002, y0, c[1] - g - 0.002], [c[0] + g + 0.002, y1, c[1] + g + 0.002], m);
        }
    }
    let mut line = |a: [f32; 2], c: [f32; 2]| {
        let y = 0.003;
        k.quad_uv([p(a[0], y, c[0]), p(a[1], y, c[0]), p(a[1], y, c[1]), p(a[0], y, c[1])], [[0.0; 2]; 4], Vec3::Y, &white, [1.0; 4]);
    };
    let mut stops = vec![];
    let mut done: Vec<(f32, f32)> = vec![];
    for (q, head) in &f.bays {
        let [a0, b0, a1, b1] = if f.along_x { *q } else { [q[1], q[0], q[3], q[2]] };
        // (neighbours share the line between them)
        for a in [a0, a1] {
            if !done.iter().any(|d| (d.0 - a).abs() < 0.02 && (d.1 - b0).abs() < 0.02) {
                line([a - 0.05, a + 0.05], [b0, b1]);
                done.push((a, b0));
            }
        }
        let c = if *head < 0.0 { b0 + 0.55 } else { b1 - 0.55 };
        stops.push(((a0 + a1) * 0.5, c));
    }
    for (a, c) in stops {
        k.eased(p(a, 0.05, c), [along, Vec3::Y, across], Vec3::new(0.85, 0.05, 0.075), 0.02, &raw);
    }
}

#[cfg(test)]
mod tests {
    use super::super::floorplan::{plan_building, Input};
    use super::*;

    #[test]
    fn posts_keep_doors_and_goods_free() {
        let rs = super::super::Library::get().resolve(&super::super::Profile { era: "modern".into(), ..Default::default() }).unwrap();
        for (building, kind, want) in [("hangar", "hangar", Kind::Trusses), ("works_hall", "factory_floor", Kind::Trusses), ("warehouse", "warehouse_floor", Kind::Trusses), ("parking_garage", "parking_deck", Kind::Deck)] {
            for seed in 4..6 {
                let p = plan_building(&rs, &Input { building: building.into(), tier: "middle".into(), seed, ..Default::default() }).unwrap();
                let l = &p.levels[0];
                let r = l.rooms.iter().find(|r| r.kind == kind).unwrap();
                let h = p.floor_height_m - 0.25;
                let f = frame(building, 5, l, r, h).unwrap_or_else(|| panic!("{building} has no frame"));
                assert_eq!(f.kind, want, "{building}");
                assert!(f.clear(h) > 2.2, "{building}: beams at {:.2} m", f.clear(h));
                assert!(f.at.len() >= 2);
                let posts = f.solids(r.rect);
                assert!(posts.len() >= f.at.len() / 2, "{building} {seed}: {} posts for {} frames", posts.len(), f.at.len());
                for q in &posts {
                    for d in l.doors.iter().filter(|d| d.a == r.id || d.b == r.id) {
                        let (x, z) = if d.axis == Axis::X { (d.centre, d.at) } else { (d.at, d.centre) };
                        let g = d.width * 0.5;
                        assert!(!(q[0] < x + g && x - g < q[2] && q[1] < z + g && z - g < q[3]), "{building} {seed}: a post in a door");
                    }
                    for i in l.items.iter().filter(|i| i.room == r.id && i.kind != "light" && i.mount_height <= 0.0) {
                        assert!(!(q[0] < i.rect[2] && i.rect[0] < q[2] && q[1] < i.rect[3] && i.rect[1] < q[3]), "{building} {seed}: a post in a {}", i.item);
                    }
                }
                if want == Kind::Deck {
                    assert!(f.bays.len() >= 12, "{} bays", f.bays.len());
                    for (n, (a, _)) in f.bays.iter().enumerate() {
                        assert!(a[0] >= r.rect[0] - 0.01 && a[1] >= r.rect[1] - 0.01 && a[2] <= r.rect[2] + 0.01 && a[3] <= r.rect[3] + 0.01, "a bay in the wall");
                        assert!(f.bays[..n].iter().all(|(b, _)| a[2] < b[0] + 0.01 || b[2] < a[0] + 0.01 || a[3] < b[1] + 0.01 || b[3] < a[1] + 0.01), "bays overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn a_hangar_is_one_hall_behind_its_gate() {
        let rs = super::super::Library::get().resolve(&super::super::Profile { era: "modern".into(), ..Default::default() }).unwrap();
        for (building, size) in [("hangar", None), ("hangar", Some((18.0, 16.0, 5.8))), ("hangar", Some((62.0, 52.0, 19.0))), ("works_hall", None), ("works_hall", Some((130.0, 62.0, 14.0)))] {
            let (width, depth) = size.map_or((None, None), |s| (Some(s.0), Some(s.1)));
            let p = plan_building(&rs, &Input { building: building.into(), tier: "middle".into(), seed: 5, width, depth, ..Default::default() }).unwrap();
            let l = &p.levels[0];
            let fh = size.map_or(p.floor_height_m, |s| s.2);
            let r = l.rooms.iter().find(|r| matches!(r.kind.as_str(), "hangar" | "factory_floor")).unwrap();
            assert!(r.rect[2] - r.rect[0] > p.width - 1.0 && r.area_m2 > p.width * p.depth * 0.5, "{building}: the hall is {:?} of {} x {}", r.rect, p.width, p.depth);
            let f = frame(building, 5, l, r, fh - 0.25).unwrap();
            let g = f.gate.as_ref().unwrap_or_else(|| panic!("{building} has no gate"));
            assert!(g.h < f.clear(fh - 0.25) + 0.3, "{building}: the gate reaches {} m, the girders hang at {}", g.h, f.clear(fh - 0.25));
            assert!((0..g.leaves).any(|i| g.leaf(i)[0] < g.door[0] - 0.2 && g.door[1] + 0.2 < g.leaf(i)[1]), "{building}: the small door {:?} is in no leaf", g.door);
            assert!(l.windows.iter().filter(|w| w.room == r.id && w.axis == Axis::X).count() == g.panes().len());
            for q in f.solids(r.rect).iter().filter(|q| q[1] < r.rect[1] + 0.01) {
                assert!(l.items.iter().filter(|i| i.room == r.id && i.kind != "light" && i.mount_height <= 0.0).all(|i| q[0] >= i.rect[2] || i.rect[0] >= q[2] || q[3] <= i.rect[1]), "{building}: something stands before the gate");
            }
        }
    }
}
