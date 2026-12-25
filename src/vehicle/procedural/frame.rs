//! The built-in cars as soft bodies: a floor and body shell that crumple at the ends and hold in the middle, a
//! bonnet on hinges and a latch, bumpers on brackets that tear, an engine that stops the crush, double-wishbone
//! suspension with springs and shock absorbers, a steering rack, and air-filled tyres (wheels.rs makes those, as it
//! does for BeamNG's cars).

use super::{Look, Spec};
use crate::vehicle::def::*;
use glam::DVec3;
use serde_json::{json, Map, Value};
use std::collections::HashMap;

/// Node groups the skin binds to.
pub const SHELL: &str = "shell";
/// the suspension's mounts on the body: nothing is drawn on them
pub const FRAME: &str = "frame";
pub const HOOD: &str = "hood";
pub const BUMPER_F: &str = "bumper_F";
pub const BUMPER_R: &str = "bumper_R";
pub const ROOF: &str = "roof";
pub const ENGINE: &str = "engine";

/// Damage groups (deform.rs): panes and lamps that break with the metal round them.
pub const PANES: [&str; 4] = ["glass_front", "glass_rear", "glass_left", "glass_right"];
pub const LAMPS: [&str; 4] = ["lamp_FL", "lamp_FR", "lamp_RL", "lamp_RR"];

/// Newtons a beam of the shell takes before it bends (a 1.3 t car): in the crumple zones, and more round the people.
const SOFT: f64 = 5.0e3;
const HARD: f64 = 2.6e4;

struct Build {
    d: VehicleDef,
    ix: HashMap<String, usize>,
}

/// Stiffness, damping, the force that bends it and the force that tears it.
#[derive(Clone, Copy)]
struct Steel(f64, f64, f64, f64);

impl Build {
    fn node(&mut self, id: String, group: &str, p: DVec3, mass: f64) -> usize {
        self.d.nodes.push(NodeDef { id: id.clone(), pos: p, mass, friction: 0.45, sliding_friction: 0.35, collision: true, self_collision: false, static_collision: true, groups: vec![group.into()], tire: false, wheel: None });
        self.ix.insert(id, self.d.nodes.len() - 1);
        self.d.nodes.len() - 1
    }
    fn beam(&mut self, a: usize, b: usize, s: Steel) -> &mut BeamDef {
        self.d.beams.push(BeamDef { a, b, spring: s.0, damp: s.1, deform: s.2, strength: s.3, damp_rebound: s.1, spring_expansion: s.0, damp_expansion: s.1, ..Default::default() });
        self.d.beams.last_mut().unwrap()
    }
    fn near(&self, from: usize, among: &[usize], n: usize) -> Vec<usize> {
        let p = self.d.nodes[from].pos;
        let mut v: Vec<usize> = among.iter().copied().filter(|&i| i != from).collect();
        v.sort_by(|&a, &b| self.d.nodes[a].pos.distance_squared(p).total_cmp(&self.d.nodes[b].pos.distance_squared(p)));
        v.truncate(n);
        v
    }
    fn tri(&mut self, a: usize, b: usize, c: usize, out: DVec3) {
        let (pa, pb, pc) = (self.d.nodes[a].pos, self.d.nodes[b].pos, self.d.nodes[c].pos);
        let n = if (pb - pa).cross(pc - pa).dot(out) >= 0.0 { [a, b, c] } else { [a, c, b] };
        self.d.triangles.push(TriangleDef { n, drag: 1.0, lift: 0.0, collision: true });
    }
    fn quad(&mut self, q: [usize; 4], out: DVec3) {
        self.tri(q[0], q[1], q[2], out);
        self.tri(q[0], q[2], q[3], out);
    }
}

pub fn build(kind: &str, s: &Spec) -> VehicleDef {
    let look = Look::of(kind, s);
    let mut b = Build { d: VehicleDef { model: "procedural".into(), config: kind.to_string(), name: format!("Procedural {kind}"), ..Default::default() }, ix: HashMap::new() };
    let hl = s.length * 0.5;
    // (a long cabin has more hoops)
    let bays = |len: f64| (len / 1.15).ceil().max(3.0) as usize;
    let z0 = look.floor;
    let m = s.mass / 1300.0;
    // the shell: rings of nodes across the car, closer together where it crumples
    let (front, rear) = (-hl + 0.26, hl - 0.24);
    let mut ys = vec![];
    let zones = [(front, look.cowl, 3), (look.cowl, look.back, bays(look.back - look.cowl)), (look.back, rear, if rear - look.back > 0.5 { 2 } else { 1 })];
    for (a, z, n) in zones {
        for k in 0..n {
            ys.push(a + (z - a) * k as f64 / n as f64);
        }
    }
    ys.push(rear);
    let mut rings: Vec<[usize; 9]> = vec![];
    // (more rings are not more steel)
    let share = (9.0 / ys.len() as f64).min(1.0);
    for (j, &y) in ys.iter().enumerate() {
        let w = look.half_width(y);
        let zs = look.shoulder(y);
        let zm = z0 + (zs - z0) * 0.52;
        let mut n = |t: &str, x: f64, z: f64, kg: f64| b.node(format!("s{j}{t}"), SHELL, DVec3::new(x, y, z), kg * m * share);
        rings.push([
            n("fl", w - 0.07, z0 + 0.02, 14.0),
            n("fc", 0.0, z0 + 0.02, 22.0),
            n("fr", -w + 0.07, z0 + 0.02, 14.0),
            n("ml", w - 0.01, zm, 5.0),
            n("mr", -w + 0.01, zm, 5.0),
            n("tl", w - 0.07, zs - 0.01, 4.0),
            n("tr", -w + 0.07, zs - 0.01, 4.0),
            // the inner frame rails (under the bonnet and the boot) and, between them, the seats
            n("rl", 0.45, zm, 6.0),
            n("rr", -0.45, zm, 6.0),
        ]);
    }
    let shell: Vec<usize> = rings.iter().flatten().copied().collect();
    // the roof
    let mut roof: Vec<[usize; 3]> = vec![];
    let hoops = bays(look.roof_r - look.roof_f) - 1;
    for j in 0..=hoops {
        let y = look.roof_f + (look.roof_r - look.roof_f) * j as f64 / hoops as f64;
        let x = look.half_width(0.0) - look.tumble - 0.07;
        let mut n = |t: &str, x: f64, dz: f64| b.node(format!("r{j}{t}"), ROOF, DVec3::new(x, y, look.top - dz), 5.0 * m);
        roof.push([n("l", x, 0.045), n("c", 0.0, 0.005), n("r", -x, 0.045)]);
    }
    // bonnet: hinged at the windscreen, latched at the nose
    let hood_y = [-hl + 0.16, (-hl + 0.16 + look.cowl) * 0.5, look.cowl - 0.08];
    let mut hood: Vec<[usize; 3]> = vec![];
    for (j, &y) in hood_y.iter().enumerate() {
        let x = look.half_width(y) * look.hood_edge - 0.03;
        let mut n = |t: &str, x: f64, dz: f64| b.node(format!("h{j}{t}"), HOOD, DVec3::new(x, y, look.shoulder(y) + dz), 1.9);
        hood.push([n("l", x, 0.0), n("c", 0.0, 0.035), n("r", -x, 0.0)]);
    }
    // bumpers: two rows of five, bowed
    let mut bumpers: Vec<Vec<[usize; 5]>> = vec![];
    for (group, end) in [(BUMPER_F, -1.0), (BUMPER_R, 1.0)] {
        let mut rows = vec![];
        for (k, f) in [0.12, 0.88].into_iter().enumerate() {
            let zs = look.shoulder(end * hl);
            let z = z0 + (zs - z0) * f;
            let row = [0.9, 0.48, 0.0, -0.48, -0.9].map(|u| {
                let x = u * look.half_width(0.0);
                let y = look.end_y(x, end) - end * 0.02;
                b.node(format!("{group}{k}{:.0}", u * 100.0), group, DVec3::new(x, y, z), 1.6)
            });
            rows.push(row);
        }
        bumpers.push(rows);
    }
    // the engine: a block that does not crush
    let (ey, ez) = (look.axle_f - 0.02, z0 + 0.3);
    let mut engine = vec![];
    for (i, c) in (0..8).map(|i| (i, DVec3::new(if i & 1 == 0 { 0.24 } else { -0.24 }, if i & 2 == 0 { -0.2 } else { 0.2 }, if i & 4 == 0 { -0.17 } else { 0.17 }))) {
        engine.push(b.node(format!("e{i}"), ENGINE, DVec3::new(0.0, ey, ez) + c, 20.0 * m));
    }

    // how hard the shell is, along the car: crumple zones, a cell for the people, a boot
    let zone = |y: f64| {
        if y < look.cowl - 0.05 {
            0.0
        } else if y > look.back + 0.1 {
            // (a pickup carries its load there, on a frame that runs through)
            if kind == "pickup" { 0.6 } else { 0.15 }
        } else {
            1.0
        }
    };
    let k = 2.4e6;
    let shell_steel = |y: f64| {
        let h = zone(y);
        let deform = (SOFT + HARD * h) * m;
        // (damped enough that the brakes' pulsing does not make the rails ring)
        Steel(k, 320.0, deform, deform * 9.0)
    };
    // within a ring, and from ring to ring
    let pairs = |b: &mut Build, a: &[usize], c: &[usize], reach: f64| {
        for &i in a {
            for &j in c {
                if i == j || (a == c && j < i) {
                    continue;
                }
                let (p, q) = (b.d.nodes[i].pos, b.d.nodes[j].pos);
                if p.distance(q) < reach {
                    b.beam(i, j, shell_steel((p.y + q.y) * 0.5));
                }
            }
        }
    };
    for j in 0..rings.len() {
        pairs(&mut b, &rings[j], &rings[j], 2.2);
        if j + 1 < rings.len() {
            let gap = ys[j + 1] - ys[j];
            pairs(&mut b, &rings[j], &rings[j + 1], gap.hypot(0.95).max(gap + 0.05));
        }
    }
    // roof and pillars
    let cabin: Vec<usize> = (0..rings.len()).filter(|&j| ys[j] > look.cowl - 0.1 && ys[j] < look.back + 0.1).flat_map(|j| [rings[j][5], rings[j][6]]).collect();
    let roof_all: Vec<usize> = roof.iter().flatten().copied().collect();
    for (i, &a) in roof_all.iter().enumerate() {
        for &c in &roof_all[i + 1..] {
            if b.d.nodes[a].pos.distance(b.d.nodes[c].pos) < 1.5 {
                b.beam(a, c, Steel(k, 160.0, 2.2e4 * m, 2.5e5 * m));
            }
        }
    }
    for (j, r) in roof.iter().enumerate() {
        for (side, &a) in r.iter().enumerate() {
            let on_side: Vec<usize> = cabin.iter().copied().filter(|&c| side == 1 || (b.d.nodes[c].pos.x > 0.0) == (side == 0)).collect();
            for c in b.near(a, &on_side, if side == 1 { 4 } else { 3 }) {
                let g = if side == 1 && j == 0 {
                    PANES[0]
                } else if side == 1 && j == hoops {
                    PANES[1]
                } else if side == 0 {
                    PANES[2]
                } else if side == 2 {
                    PANES[3]
                } else {
                    ""
                };
                let bd = b.beam(a, c, Steel(k, 160.0, 3.0e4 * m, 3.0e5 * m));
                bd.deform_group = g.into();
                bd.deform_ratio = 0.05;
            }
        }
        // across: keeps the roof from folding sideways
        for (a, side) in [(r[0], 6), (r[2], 5)] {
            let c: Vec<usize> = rings.iter().map(|q| q[side]).collect();
            for c in b.near(a, &c, 1) {
                b.beam(a, c, Steel(k, 160.0, 3.0e4 * m, 3.0e5 * m));
            }
        }
    }
    // the windscreen, when the crush reaches the bulkhead it stands on
    for x in b.d.beams.iter_mut().filter(|x| rings[2].contains(&x.a) && rings[3].contains(&x.b)) {
        (x.deform_group, x.deform_ratio) = (PANES[0].into(), 0.3);
    }
    // side glass goes with the door under it, too
    for (g, t, mid) in [(PANES[2], 5, 3), (PANES[3], 6, 4)] {
        for j in 0..rings.len() - 1 {
            if ys[j] >= look.cowl - 0.05 && ys[j + 1] <= look.back + 0.05 {
                for (a, c) in [(rings[j][t], rings[j + 1][mid]), (rings[j][mid], rings[j + 1][t])] {
                    if let Some(x) = b.d.beams.iter_mut().find(|x| (x.a, x.b) == (a, c)) {
                        (x.deform_group, x.deform_ratio) = (g.into(), 0.05);
                    }
                }
            }
        }
    }

    // bonnet panel, hinges, latch and the rubber it rests on
    let panel = Steel(3.0e5, 40.0, 2.2e3, 9.0e4);
    let hood_all: Vec<usize> = hood.iter().flatten().copied().collect();
    for (i, &a) in hood_all.iter().enumerate() {
        for &c in &hood_all[i + 1..] {
            if b.d.nodes[a].pos.distance(b.d.nodes[c].pos) < 1.25 {
                b.beam(a, c, panel);
            }
        }
    }
    let cowl_ring = 3;
    for (h, t, r) in [(hood[2][0], 5, 7), (hood[2][2], 6, 8)] {
        for c in [rings[cowl_ring][t], rings[cowl_ring][r], rings[cowl_ring - 1][t]] {
            b.beam(h, c, Steel(6.0e5, 60.0, 9.0e3, 4.5e4)).break_group = "hood".into();
        }
    }
    for (h, t) in [(0, 5), (1, 1), (2, 6), (1, 7), (1, 8)] {
        let bd = b.beam(hood[0][h], rings[0][t], Steel(4.0e5, 50.0, 6.0e3, 9.0e3));
        bd.break_group = "hood:latch".into();
        bd.name = "hood:latch".into();
    }
    for (h, ring) in [(0usize, 0usize), (1, 1), (1, 2)] {
        for (side, t) in [(0, 5), (2, 6), (0, 7), (2, 8)] {
            let bd = b.beam(hood[h][side], rings[ring][t], Steel(1.5e5, 60.0, 6.0e3, 5.0e4));
            bd.kind = BeamKind::Support;
            bd.disable_triangle_breaking = true;
        }
    }
    // bumpers on their brackets
    for (e, rows) in bumpers.iter().enumerate() {
        let (ring, group) = if e == 0 { (rings[0], BUMPER_F) } else { (rings[rings.len() - 1], BUMPER_R) };
        let all: Vec<usize> = rows.iter().flatten().copied().collect();
        for (i, &a) in all.iter().enumerate() {
            for &c in &all[i + 1..] {
                if b.d.nodes[a].pos.distance(b.d.nodes[c].pos) < 1.0 {
                    b.beam(a, c, Steel(3.0e5, 45.0, 2.4e3, 9.0e4));
                }
            }
        }
        for row in rows {
            for (i, &a) in row.iter().enumerate() {
                let on: Vec<usize> = ring.to_vec();
                for c in b.near(a, &on, 3) {
                    let bd = b.beam(a, c, Steel(5.0e5, 60.0, 4.0e3 * m, 1.6e4 * m));
                    // (each side holds by itself, so it can hang down at one end; a bracket folded flat or pulled out lets go)
                    bd.break_group = format!("{group}{}", if i < 2 { "_L" } else if i > 2 { "_R" } else { "_C" });
                    (bd.deform_limit, bd.deform_limit_expansion) = (0.78, 0.78);
                    if i == 0 || i == 4 {
                        bd.deform_group = LAMPS[e * 2 + i / 4].into();
                        bd.deform_ratio = 0.07;
                    }
                }
            }
        }
    }
    // a lamp also goes when the corner of the wing it sits in folds
    for (e, rows) in bumpers.iter().enumerate() {
        let (end, next) = if e == 0 { (rings[0], rings[1]) } else { (rings[rings.len() - 1], rings[rings.len() - 2]) };
        let left = b.d.nodes[rows[0][0]].pos.x.signum();
        for t in [5, 6, 7, 8] {
            let side = usize::from(b.d.nodes[end[t]].pos.x.signum() != left);
            let pair = [end[t], next[t]];
            for x in b.d.beams.iter_mut().filter(|x| pair.contains(&x.a) && pair.contains(&x.b)) {
                (x.deform_group, x.deform_ratio) = (LAMPS[e * 2 + side].into(), 0.15);
            }
        }
    }
    // engine block and mounts
    for i in 0..8 {
        for j in i + 1..8 {
            b.beam(engine[i], engine[j], Steel(4.0e6, 200.0, f64::MAX, f64::MAX));
        }
    }
    let bay: Vec<usize> = rings[..=cowl_ring].iter().flat_map(|r| [r[0], r[1], r[2], r[7], r[8]]).collect();
    for &e in &engine {
        for c in b.near(e, &bay, 4) {
            b.beam(e, c, Steel(9.0e5, 200.0, 1.3e4 * m, 1.4e5 * m));
        }
    }

    // ---------------------------------------------------------------- suspension
    let r = s.wheel_r;
    let mut rows: Vec<Map<String, Value>> = vec![];
    // (a link's rubber bushings swallow about a tenth of a swing. With next to nothing the wheel shook on its links at
    // 25 to 30 km/h, where the tyre's nodes meet the road at the links' own 40 Hz, until the front rails bent)
    let link = Steel(4.0e6, 2500.0, 9.0e4 * m, 4.0e5 * m);
    for (name, y, side, is_front) in [("FL", look.axle_f, 1.0, true), ("FR", look.axle_f, -1.0, true), ("RL", look.axle_r, 1.0, false), ("RR", look.axle_r, -1.0, false)] {
        let t = s.track * 0.5;
        let at = |x: f64, dy: f64, z: f64| DVec3::new(side * x, y + dy, z);
        let unsprung = "suspension";
        let inner = b.node(format!("{name}i"), unsprung, at(t - 0.1, 0.0, r), 9.0 * m);
        let outer = b.node(format!("{name}o"), unsprung, at(t + 0.1, 0.0, r), 8.0 * m);
        let low = b.node(format!("{name}l"), unsprung, at(t - 0.16, 0.0, r - 0.11), 5.0 * m);
        let up = b.node(format!("{name}u"), unsprung, at(t - 0.18, 0.0, r + 0.26), 4.0 * m);
        // (behind the axle, so a rack that moves left turns the wheels right)
        let arm = b.node(format!("{name}s"), unsprung, at(t - 0.16, 0.15, r), 5.0 * m);
        let mut hub = vec![inner, outer, low, up, arm];
        // chassis side: the arms' bushings, the rack and the spring's tower
        let xin = 0.34;
        let c1 = b.node(format!("{name}c1"), FRAME, at(xin, -0.2, r - 0.11), 5.0 * m);
        let c2 = b.node(format!("{name}c2"), FRAME, at(xin, 0.2, r - 0.11), 5.0 * m);
        let d1 = b.node(format!("{name}d1"), FRAME, at(xin, -0.18, r + 0.26), 4.0 * m);
        let d2 = b.node(format!("{name}d2"), FRAME, at(xin, 0.18, r + 0.26), 4.0 * m);
        let rack = b.node(format!("{name}k"), FRAME, at(xin, 0.15, r), 4.0 * m);
        let tower = b.node(format!("{name}t"), FRAME, at(t - 0.22, 0.02, r + 0.47), 6.0 * m);
        // the driven axle has a link ahead of it as well: thrust would turn its wheels in
        let ahead = (!is_front).then(|| (b.node(format!("{name}a"), unsprung, at(t - 0.16, -0.15, r), 5.0 * m), b.node(format!("{name}n"), FRAME, at(xin, -0.15, r), 4.0 * m)));
        hub.extend(ahead.map(|a| a.0));
        // nothing of it touches the world by itself but the ends of the arms
        for &i in &hub {
            b.d.nodes[i].collision = false;
        }
        for (i, &a) in hub.iter().enumerate() {
            for &c in &hub[i + 1..] {
                b.beam(a, c, Steel(6.0e6, 200.0, 2.0e5 * m, 6.0e5 * m));
            }
        }
        for (a, c) in [(low, c1), (low, c2), (up, d1), (up, d2)] {
            b.beam(a, c, link).break_group = format!("wheel_{name}");
        }
        if let Some((a, n)) = ahead {
            b.beam(a, n, link).break_group = format!("wheel_{name}");
        }
        let toe = b.d.beams.len();
        b.beam(arm, rack, link).break_group = format!("wheel_{name}");
        if is_front {
            b.d.beams[toe].kind = BeamKind::Hydro;
            // the arm swings 0.15 m from the axle: about 32 degrees at full lock
            let len = t - 0.16 - xin;
            b.d.hydros.push(HydroDef { beam: toe, factor: side * 0.082 / len, input: "steering".into(), in_rate: 2.0, out_rate: 2.0, in_limit: -1.0, out_limit: 1.0 });
        }
        // the frame round it
        let mut frame = vec![c1, c2, d1, d2, rack, tower];
        frame.extend(ahead.map(|a| a.1));
        let body: Vec<usize> = shell.iter().copied().filter(|&i| b.d.nodes[i].pos.x * side > -0.1).collect();
        for (i, &a) in frame.iter().enumerate() {
            for &c in &frame[i + 1..] {
                b.beam(a, c, Steel(3.0e6, 360.0, 5.0e4 * m, 4.0e5 * m));
            }
            for c in b.near(a, &body, 5) {
                b.beam(a, c, Steel(3.0e6, 360.0, 2.4e4 * m, 2.5e5 * m));
            }
        }
        // spring, shock absorber with its stops: 1.4 Hz or so on a corner
        let corner = s.mass / 4.0;
        let rate = corner * (std::f64::consts::TAU * 1.45).powi(2);
        {
            let bd = b.beam(low, tower, Steel(rate, 0.0, f64::MAX, 5.0e5));
            bd.precompression_range = corner * 9.81 * 0.9 / rate;
            bd.name = format!("spring_{name}");
        }
        let c = 2.0 * 0.32 * (rate * corner).sqrt();
        let bd = b.beam(low, tower, Steel(0.0, c * 0.75, f64::MAX, 5.0e5));
        bd.kind = BeamKind::Bounded;
        (bd.damp_rebound, bd.damp_fast, bd.damp_rebound_fast, bd.damp_split) = (c * 1.35, c * 0.45, c * 0.8, 0.25);
        (bd.short_range, bd.long_range) = (Some(0.085), Some(0.1));
        (bd.limit_spring, bd.limit_damp, bd.limit_damp_rebound) = (rate * 6.0, 400.0, 400.0);
        bd.name = format!("shock_{name}");
        let mut row = Map::new();
        // (a heavy vehicle's tyre has more plies and more air: with a car's walls a bus tyre blew itself up and burst)
        let stout = m.max(1.0).powf(0.8);
        for (key, v) in [
            ("name", json!(name)), ("hubGroup", json!(format!("wheel_{name}"))), ("group", json!(format!("tire_{name}"))),
            ("node1", json!(format!("{name}i"))), ("node2", json!(format!("{name}o"))), ("nodeArm", json!(format!("{name}u"))), ("wheelDir", json!(side)),
            ("radius", json!(r)), ("hubRadius", json!(r * 0.66)), ("tireWidth", json!(look.tyre)), ("hubWidth", json!(look.tyre)), ("numRays", json!(12)), ("hasTire", json!(true)), ("pressurePSI", json!(32.0 * m.powf(0.8))),
            ("wheelSideBeamSpring", json!(2.0e4 * stout)), ("wheelSideBeamDamp", json!(25.0 * stout)), ("wheelReinfBeamSpring", json!(4.0e4 * stout)), ("wheelReinfBeamDamp", json!(20.0 * stout)),
            ("wheelSideReinfBeamSpring", json!(1.2e5 * stout)), ("wheelSideReinfBeamDamp", json!(30.0 * stout)),
            ("frictionCoef", json!(1.15)), ("slidingFrictionCoef", json!(0.92)), ("nodeWeight", json!(0.38 * stout)), ("hubNodeWeight", json!(0.4 * stout)),
            ("brakeTorque", json!(if is_front { 2400.0 } else { 1300.0 } * m)), ("parkingTorque", json!(if is_front { 0.0 } else { 1700.0 * m })), ("enableABS", json!(true)),
        ] {
            row.insert(key.into(), v);
        }
        rows.push(row);
    }
    // the mass the drawings promise: what is left goes into the floor
    let ix = std::mem::take(&mut b.ix);
    crate::vehicle::wheels::build(&mut b.d, &rows, &ix, None);
    let left = s.mass - b.d.mass();
    let floor: Vec<usize> = rings.iter().enumerate().filter(|(j, _)| (2..rings.len() - 1).contains(j)).flat_map(|(_, r)| [r[0], r[1], r[2]]).collect();
    let share = (left / floor.len() as f64).max(-8.0);
    for i in floor {
        b.d.nodes[i].mass += share;
    }

    // ---------------------------------------------------------------- skin the world can touch
    for j in 0..rings.len() - 1 {
        let (p, q) = (rings[j], rings[j + 1]);
        b.quad([p[0], p[1], q[1], q[0]], -DVec3::Z);
        b.quad([p[1], p[2], q[2], q[1]], -DVec3::Z);
        for (f, md, t, out) in [(0, 3, 5, DVec3::X), (2, 4, 6, -DVec3::X)] {
            b.quad([p[f], p[md], q[md], q[f]], out);
            b.quad([p[md], p[t], q[t], q[md]], out);
        }
        if j >= cowl_ring {
            b.quad([p[5], p[6], q[6], q[5]], DVec3::Z);
        }
    }
    // bulkheads across the cabin: what has come through the skin of the other car's nose stops here
    for (j, r) in rings.iter().enumerate().filter(|&(j, _)| j >= cowl_ring - 1 && ys[j] < look.back + 0.1) {
        let n = b.d.triangles.len();
        let out = DVec3::Y * if j * 2 < rings.len() { -1.0 } else { 1.0 };
        b.quad([r[0], r[2], r[4], r[3]], out);
        b.quad([r[3], r[4], r[6], r[5]], out);
        // (no air gets there)
        b.d.triangles[n..].iter_mut().for_each(|t| t.drag = 0.0);
    }
    let (a, z) = (rings[0], rings[rings.len() - 1]);
    for (r, out) in [(a, -DVec3::Y), (z, DVec3::Y)] {
        b.quad([r[0], r[1], r[7], r[3]], out);
        b.quad([r[1], r[2], r[4], r[8]], out);
        b.quad([r[3], r[4], r[6], r[5]], out);
    }
    for w in hood.windows(2) {
        b.quad([w[0][0], w[0][1], w[1][1], w[1][0]], DVec3::Z);
        b.quad([w[0][1], w[0][2], w[1][2], w[1][1]], DVec3::Z);
    }
    for (rows, out) in bumpers.iter().zip([-DVec3::Y, DVec3::Y]) {
        for i in 0..4 {
            b.quad([rows[0][i], rows[0][i + 1], rows[1][i + 1], rows[1][i]], out);
        }
    }
    for w in roof.windows(2) {
        b.quad([w[0][0], w[0][1], w[1][1], w[1][0]], DVec3::Z);
        b.quad([w[0][1], w[0][2], w[1][2], w[1][1]], DVec3::Z);
    }
    let ring_at = |y: f64| (0..ys.len()).min_by(|&a, &c| (ys[a] - y).abs().total_cmp(&(ys[c] - y).abs())).unwrap();
    let (rc, rb) = (rings[ring_at(look.cowl)], rings[ring_at(look.back)]);
    b.quad([rc[5], rc[6], roof[0][2], roof[0][0]], -DVec3::Y);
    b.quad([rb[5], rb[6], roof[hoops][2], roof[hoops][0]], DVec3::Y);
    let under = |j: usize| rings[ring_at(look.cowl + (look.back - look.cowl) * j as f64 / hoops as f64)];
    for j in 0..hoops {
        let (p, q) = (under(j), under(j + 1));
        for (t, k, out) in [(5, 0, DVec3::X), (6, 2, -DVec3::X)] {
            b.quad([p[t], q[t], roof[j + 1][k], roof[j][k]], out);
        }
    }
    let mid = rings.len() / 2;
    b.d.ref_nodes = [Some(rings[mid][1]), Some(rings[mid + 1][1]), Some(rings[mid][0]), Some(roof[hoops / 2][1])];
    b.d
}
