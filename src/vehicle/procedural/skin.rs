//! What is drawn of the built-in cars, put together: the coachwork (coach.rs), the cabin (fitout.rs) and the wheels
//! (rims.rs), each vertex hung on nodes of the frame (frame.rs), and the simpler models for cars further off.

use super::coach::Coach;
use super::frame::*;
use super::look::Look;
use super::piece::*;
use super::{fitout, rims, Spec};
use crate::treegen::{pack_snorm, Mesh, Vertex};
use crate::vehicle::def::VehicleDef;
use crate::vehicle::flex::{self, DamageLook, Visual};
use crate::vehicle::lights::*;
use crate::vehicle::materials::M_VEH_GLASS;
use crate::vehicle::bend::Bend;
use glam::{DVec2, DVec3, Vec3};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Metres between grid lines, as a share of the finest model's, by level of detail; the last is [`Coach::distant`].
pub const COARSE: [f64; 4] = [1.3, 2.4, 4.0, 10.0];

const WHITE: [f32; 4] = [1.0; 4];

fn rgba(c: [f32; 4]) -> u32 {
    c.iter().enumerate().fold(0, |a, (i, x)| a | (((x.clamp(0.0, 1.0) * 255.0).round() as u32) << (8 * i)))
}

impl Mat {
    fn flags(&self) -> u32 {
        self.id | (255 << 8) | (self.layer << 20)
    }
}

/// The right side's lamps: its indicator is the other one.
fn other_side(m: Mat) -> Mat {
    if m.id == 62 && m.layer == F_SIGNAL_L { Mat { layer: F_SIGNAL_R, ..m } } else { m }
}

/// The model's name on its tail (made up, like the makes of these cars).
fn badge(kind: &str) -> &'static str {
    match kind {
        "hatch" => "NIVO",
        "suv" => "TALUNO",
        "pickup" => "HAULER",
        "van" => "NOVAR",
        _ => "LERANO",
    }
}

/// The body without its wheels, in pieces.
fn pieces(l: &Look, s: &Spec, kind: &str, coarse: f64) -> Vec<Piece> {
    // (the bus is large, and seen from further off)
    if matches!(kind, "bus" | "omnibus") {
        return super::citybus::pieces(l, s.wheel_r, kind == "omnibus", if coarse < 1.5 { coarse * 1.15 } else { coarse }, other_side);
    }
    if matches!(kind, "vintage" | "delivery") {
        return super::vintage::pieces(l, kind == "delivery", s.wheel_r, coarse, other_side);
    }
    let c = Coach::new(*l, kind, s.wheel_r, coarse);
    let mut out = vec![];
    let mut both = |p: Piece| {
        let m = p.mirrored(&p.name, other_side);
        let mut p = p;
        p.add(&m);
        out.push(p);
    };
    if coarse > 8.0 {
        both(c.distant());
        return out;
    }
    for p in c.body(SHELL, HOOD, BUMPER_F, BUMPER_R) {
        both(p);
    }
    both(c.cabin(&[SHELL, ROOF]));
    let marks = c.marks(SHELL, badge(kind));
    if !marks.pos.is_empty() {
        out.push(marks);
    }
    // lamps go one corner at a time, panes one side at a time
    for (i, p) in c.lamps(SHELL).into_iter().enumerate() {
        for (k, mut q) in [(0, p.clone()), (1, p.mirrored(&p.name, other_side))] {
            q.breaks(LAMPS[i * 2 + k], 0);
            out.push(q);
        }
    }
    // (as far as one can see into a car there is a cabin to see, plainer than close by; beyond, the panes are dark)
    let seen = coarse < 1.5 || coarse < 3.0 && std::env::var_os("AUTBOT_DARK").is_none();
    let (m, lift) = if seen { (CLEAR, -0.006) } else { (TINTED, 0.0) };
    let [front, rear, side] = c.glass(&[SHELL, ROOF], m, lift);
    let mirrored = side.mirrored(&side.name, |m| m);
    for (i, mut p) in [front, rear].into_iter().enumerate() {
        let q = p.mirrored(&p.name, |m| m);
        p.add(&q);
        p.breaks(PANES[i], 0);
        out.push(p);
    }
    for (i, mut p) in [side, mirrored].into_iter().enumerate() {
        p.breaks(PANES[2 + i], 0);
        out.push(p);
    }
    if seen {
        out.push(fitout::cabin(&c, &[SHELL]));
        out.push(fitout::car_wheel(&c, &[SHELL]));
    }
    out
}

/// The middles of the dipped and main beam lamps on the left of a car as they are drawn (left, back, up).
fn lens_of(l: &Look, s: &Spec, kind: &str) -> [Option<DVec3>; 2] {
    // (just the lamps where they are made by themselves: a whole body takes 40 ms)
    let made: Vec<Piece> = match kind {
        "bus" | "omnibus" | "vintage" | "delivery" => pieces(l, s, kind, COARSE[2]),
        _ => Coach::new(*l, kind, s.wheel_r, COARSE[2]).lamps("").into(),
    };
    [F_LOWBEAM, F_HIGHBEAM].map(|f| {
        let (mut sum, mut n) = (DVec3::ZERO, 0);
        for p in &made {
            for (q, _) in p.pos.iter().zip(&p.mat).filter(|(q, m)| q.x > 0.0 && m.id == 62 && m.layer == f) {
                sum += *q;
                n += 1;
            }
        }
        (n > 0).then(|| sum / n as f64)
    })
}

/// Where a built-in car's left dipped and main beams shine from: in the lamps one sees.
pub fn beams(kind: &str) -> [Option<DVec3>; 2] {
    static B: OnceLock<Mutex<HashMap<String, [Option<DVec3>; 2]>>> = OnceLock::new();
    let known = || B.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(b) = known().get(kind) {
        return *b;
    }
    // (worked out with the list free: it takes 10 ms, and a frame may be asking for another kind)
    let (l, s) = super::look(kind);
    let b = lens_of(&l, &s, kind);
    known().insert(kind.into(), b);
    b
}

fn wheel_at(c: DVec3, out: DVec3, s: &Spec, l: &Look, kind: &str, coarse: f64) -> Piece {
    let mut p = Piece::new("wheel", &[]);
    rims::wheel(&mut p, c, out, s.wheel_r, s.wheel_r * RIM, l.tyre * 0.5, rims::Style::of(kind), coarse);
    p
}
/// The rim's radius as a share of the tyre's.
const RIM: f64 = 0.70;

/// The whole car hung on the nodes of `d`, for a car that bends.
pub fn soft(d: &VehicleDef, l: &Look, s: &Spec, coarse: f64) -> Visual {
    let mut all = pieces(l, s, &d.config, coarse);
    let mut e = Piece::new("engine", &[ENGINE]);
    let (lo, hi) = d.nodes.iter().filter(|n| n.groups.iter().any(|g| g == ENGINE)).fold((DVec3::MAX, DVec3::MIN), |a, n| (a.0.min(n.pos), a.1.max(n.pos)));
    let hi = DVec3::new(hi.x, hi.y, hi.z.min(l.shoulder(l.axle_f) - 0.1));
    let id = glam::DMat3::IDENTITY;
    e.lump((lo + hi) * 0.5, (hi - lo) * 0.5, id, 0.15, 4, CAST, |q| q);
    e.lump(DVec3::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, hi.z), DVec3::new((hi.x - lo.x) * 0.38, (hi.y - lo.y) * 0.32, 0.05), id, 0.3, 4, PLASTIC, |q| q);
    // (the town bus has it under the rear seats, out of sight)
    if !matches!(d.config.as_str(), "bus" | "omnibus") {
        all.push(e);
    }
    for w in &d.wheels {
        let (a, b) = (d.nodes[w.node1].pos, d.nodes[w.node2].pos);
        let mut p = wheel_at((a + b) * 0.5, (b - a).normalize_or(DVec3::X), s, l, &d.config, coarse);
        p.name = format!("wheel {}", w.name);
        all.push(p);
    }
    bound(d, all)
}

fn vertex(p: &Piece, i: usize) -> Vertex {
    Vertex { pos: p.pos[i].as_vec3().to_array(), normal: pack_snorm(p.nor[i].as_vec3()), color: rgba(p.mat[i].col), uv: p.uv[i], flags: p.mat[i].flags() }
}

/// How a piece's vertices in a deform group look once it has fired: lamps go dark and lose their covers, the
/// windscreen (laminated) crazes and stays, the other panes (toughened) fall out.
fn broken(p: &Piece) -> Vec<DamageLook> {
    let mut out = vec![];
    for (group, r) in &p.breaks {
        let mut i = r.start;
        while i < r.end {
            let clear = p.mat[i].id == M_VEH_GLASS;
            let mut j = i;
            while j < r.end && (p.mat[j].id == M_VEH_GLASS) == clear {
                j += 1;
            }
            let other = if clear && group == PANES[0] {
                (i..j).map(|k| (rgba(p.mat[k].col), Mat { layer: CRAZED, ..p.mat[k] }.flags())).collect()
            } else if clear {
                vec![]
            } else {
                (i..j)
                    .map(|k| {
                        let m = p.mat[k];
                        // (a pane without a cabin behind it: a dark hole, or crazed)
                        let m = if m.layer == finish::TINTED && m.id == M_CAR {
                            if group == PANES[0] { Mat { layer: finish::CRAZED, ..m } } else { GAP }
                        } else if m.id == 62 || m.layer == finish::LENS { Mat { col: [m.col[0] * 0.25 + 0.01, m.col[1] * 0.2 + 0.01, m.col[2] * 0.2 + 0.01, 0.0], ..GAP } } else { m };
                        (rgba(m.col), m.flags())
                    })
                    .collect()
            };
            out.push(DamageLook::new(group, i..j, other));
            i = j;
        }
    }
    out
}

/// The layer of car glass that is cracked all over (shaders/entity.wgsl fs_glass).
const CRAZED: u32 = 9;

/// Hang the pieces on their nodes.
fn bound(d: &VehicleDef, pieces: Vec<Piece>) -> Visual {
    let rest: Vec<DVec3> = d.nodes.iter().map(|n| n.pos).collect();
    let mut vis = Visual { mesh: Mesh { vertices: vec![], indices: vec![] }, chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: 20, triangles: 0, placement: vec![] };
    for p in pieces {
        let wheel = p.name.strip_prefix("wheel ").and_then(|n| d.wheels.iter().find(|w| w.name == n));
        let on: Vec<u32> = match wheel {
            Some(w) => w.hub_nodes.iter().map(|&i| i as u32).collect(),
            None => (0..d.nodes.len() as u32).filter(|&i| d.nodes[i as usize].groups.iter().any(|g| p.on.contains(&g.as_str()))).collect(),
        };
        let tyre: Vec<u32> = wheel.map(|w| w.hub_nodes.iter().chain(&w.tire_nodes).map(|&i| i as u32).collect()).unwrap_or_default();
        let middle = wheel.map(|w| (rest[w.node1] + rest[w.node2]) * 0.5).zip(wheel);
        // (sheet metal, trim and what is fixed to it; a wheel turns, so it hangs on its own nodes)
        let steel = |m: &Mat| m.id == M_CAR && matches!(m.layer, finish::PAINT | finish::BUMPER | finish::RADIATOR | finish::PLASTIC | finish::GAP | finish::UNDER | finish::CHROME | finish::GRILLE | finish::BAND | finish::PLATE);
        let bend = if wheel.is_none() && p.turns.is_none() { Bend::new(&rest, &on, &p.pos, &p.nor, p.mat.iter().map(steel).collect()).map(Arc::new) } else { None };
        let n = if bend.is_some() { 0 } else { p.pos.len() };
        let binds: Vec<_> = (0..n)
            .map(|i| {
                // (the rim keeps its shape on a flat tyre)
                let out = middle.is_some_and(|(c, w)| DVec2::new(p.pos[i].y - c.y, p.pos[i].z - c.z).length() > w.radius * RIM + 0.004);
                flex::bind(&rest, if out { &tyre } else { &on }, p.pos[i], p.nor[i]).unwrap_or_default()
            })
            .collect();
        let (binds, rig) = match p.turns.filter(|_| bend.is_none()).and_then(|t| flex::Rig::steering(&rest, &on, &p.pos, &p.nor, t)) {
            Some((b, r)) => (b, Some(r)),
            None => (binds, None),
        };
        let verts: Vec<Vertex> = (0..p.pos.len()).map(|i| vertex(&p, i)).collect();
        let first = vis.mesh.vertices.len() as u32;
        vis.mesh.indices.extend(p.idx.iter().map(|i| i + first));
        vis.mesh.vertices.extend_from_slice(&verts);
        vis.triangles += p.idx.len() / 3;
        let mut nodes: Vec<u32> = if bend.is_some() { on } else { binds.iter().flat_map(|b| b.n).collect() };
        nodes.sort_unstable();
        nodes.dedup();
        let last = vec![Vec3::MAX; nodes.len()];
        let damage = broken(&p);
        vis.chunks.push(flex::Chunk { name: p.name, first, binds, verts, nodes, last, dirty: true, rig, damage, bend });
    }
    vis
}

/// A copy of the car in its paint.
pub fn painted(v: &Visual, paint: [f32; 4]) -> Visual {
    let (white, col) = (rgba(WHITE), rgba([paint[0], paint[1], paint[2], 1.0]));
    let dye = |v: &Vertex| Vertex { color: if v.color == white { col } else { v.color }, ..*v };
    Visual {
        mesh: Mesh { vertices: v.mesh.vertices.iter().map(dye).collect(), indices: v.mesh.indices.clone() },
        chunks: v
            .chunks
            .iter()
            .map(|c| flex::Chunk { name: c.name.clone(), first: c.first, binds: c.binds.clone(), verts: c.verts.iter().map(dye).collect(), nodes: c.nodes.clone(), last: c.last.clone(), dirty: true, rig: c.rig.clone(), damage: c.damage.iter().map(DamageLook::copy).collect(), bend: c.bend.clone() })
            .collect(),
        missing_meshes: vec![],
        missing_textures: vec![],
        materials: v.materials,
        triangles: v.triangles,
        placement: vec![],
    }
}

/// The undamaged car as one mesh, with or without its wheels.
pub fn whole(l: &Look, s: &Spec, kind: &str, coarse: f64, wheels: bool) -> Mesh {
    let mut all = Piece::default();
    for p in pieces(l, s, kind, coarse) {
        all.add(&p);
    }
    if wheels {
        for y in [l.axle_f, l.axle_r] {
            for x in [1.0, -1.0] {
                all.add(&wheel_at(DVec3::new(x * s.track * 0.5, y, s.wheel_r), DVec3::X * x, s, l, kind, coarse));
            }
        }
    }
    Mesh { vertices: (0..all.pos.len()).map(|i| vertex(&all, i)).collect(), indices: all.idx }
}

/// One wheel about the origin, its outside towards the car's left.
pub fn wheel(l: &Look, s: &Spec, kind: &str, coarse: f64) -> Mesh {
    let p = wheel_at(DVec3::ZERO, DVec3::X, s, l, kind, coarse);
    Mesh { vertices: (0..p.pos.len()).map(|i| vertex(&p, i)).collect(), indices: p.idx }
}
