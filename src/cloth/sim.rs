//! The cloth and hair solver: a proxy particle mesh per model, simulated with extended position-based dynamics
//! (XPBD, small steps: several substeps of one or two constraint passes each), and the map that carries the
//! particles' offsets to the render mesh.
//!
//! Pure (no engine types), so it can be tested and timed on its own; mod.rs drives it from the animation tick.
//!
//! - **Proxy.** The render vertices of each simulated part (a garment, the long hair) are clustered on a grid
//!   (`cell` metres): one particle per occupied cell, at the members' mean, with their mean pin weight and the
//!   skin influences of the member nearest the mean. Render triangles give the stretch edges and the proxy
//!   triangles; two neighbours of a particle on opposite sides of it give a bending constraint (works for
//!   sheets and for the chains hair cards make alike).
//! - **Pins.** Each particle has a target: its rest position moved by the bones (linear blend skinning). Pin 1
//!   follows it exactly; between 0 and 1 a soft attachment pulls it there (stiffer as the pin rises) and a tether
//!   keeps it within `max_dist * (1 - pin)`; pin 0 hangs free on the tether alone.
//! - **Forces.** Gravity, air drag towards the wind (along the surface normal for sheets, all round for hair),
//!   and damping.
//! - **Collisions.** Capsules from the skeleton (one per bone with enough skin under it, sized from the skin's
//!   distances to the bone, so it lies inside the body), the floor, and a seat when the character sits.
//! - **Map.** Each render vertex of cloth takes the offsets (simulated minus target) of the corners of the proxy
//!   triangle it lies on, by its place there (an apron's of its skirt's triangles); hair takes those of the three
//!   nearest particles, weighted by inverse squared distance; normals likewise. The skinning shader adds them after the bones (shaders/skin.wgsl), so the render mesh never leaves the skinning path.

use crate::charstudio::human::drape::closest;
use glam::{Mat4, Vec3};
use std::collections::HashMap;

pub const NONE: u32 = u32::MAX;

/// A part to simulate: render vertices `start..start + count` of the model, with a pin weight each.
#[derive(Clone, Debug)]
pub struct PartSrc {
    pub name: String,
    /// "cloth:<garment>" or "hair"
    pub kind: String,
    pub start: u32,
    pub count: u32,
    pub pin: Vec<f32>,
}

/// A bone for the collision capsules: its palette index, its head in bind space, and the farthest of its
/// children (None for a leaf: a sphere is fitted round its skin instead).
#[derive(Clone, Debug)]
pub struct BoneSrc {
    pub palette: u16,
    pub name: String,
    pub head: Vec3,
    pub tail: Option<Vec3>,
}

/// What a model gives the builder.
pub struct ModelSrc<'a> {
    pub pos: &'a [Vec3],
    pub tris: &'a [[u32; 3]],
    pub inf: &'a dyn Fn(usize) -> ([u16; 4], [f32; 4]),
    pub parts: Vec<PartSrc>,
    pub bones: Vec<BoneSrc>,
    /// vertices of the body (not simulated): the capsules are fitted to them
    pub body: Vec<u32>,
    /// grid cell of the proxy for cloth and for hair (m)
    pub cell_cloth: f32,
    pub cell_hair: f32,
}

#[derive(Clone, Debug)]
pub struct Capsule {
    pub palette: u16,
    pub name: String,
    pub a: Vec3,
    pub b: Vec3,
    pub r: f32,
    /// a leg is not round: how far its skin (or its trousers) reaches from the bone, by place along it and by turn
    pub outline: Option<Box<Outline>>,
}

/// Radii of a limb at `ALONG` places by `ROUND` turns, the turns counted from `x` towards `y` (bind space).
#[derive(Clone, Debug)]
pub struct Outline {
    pub x: Vec3,
    pub y: Vec3,
    pub r: [[f32; ROUND]; ALONG],
}
const ALONG: usize = 5;
const ROUND: usize = 12;

impl Outline {
    /// Round the points `pts` about the line `a`-`b`; between them `r`, and `unseen` at the places along it that have none.
    fn new(pts: &[Vec3], a: Vec3, b: Vec3, r: f32, unseen: f32) -> Outline {
        let dir = (b - a).normalize();
        let (x, y) = dir.any_orthonormal_pair();
        let mut o = Outline { x, y, r: [[r; ROUND]; ALONG] };
        let mut any = [[false; ROUND]; ALONG];
        for p in pts {
            let t = (*p - a).dot(dir) / (b - a).length();
            if !(-0.05..=1.05).contains(&t) {
                continue;
            }
            let d = *p - a - dir * (*p - a).dot(dir);
            let i = (t.clamp(0.0, 0.999) * ALONG as f32) as usize;
            let k = (d.dot(y).atan2(d.dot(x)).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * ROUND as f32) as usize % ROUND;
            o.r[i][k] = o.r[i][k].max(d.length());
            any[i][k] = true;
        }
        for (row, any) in o.r.iter_mut().zip(any) {
            if !any.contains(&true) {
                *row = [r.max(unseen); ROUND];
                continue;
            }
            // (a light body has turns without a corner: the skin goes straight on between its neighbours there. Held at the
            // round capsule well inside of it, a gown was cut by the calf)
            let had = *row;
            for k in (0..ROUND).filter(|&k| !any[k]) {
                let next = |step: usize| (1..=ROUND).map(|n| (n, (k + n * step) % ROUND)).find(|&(_, j)| any[j]).unwrap_or((1, k));
                let ((a, i), (b, j)) = (next(1), next(ROUND - 1));
                row[k] = ((had[i] * b as f32 + had[j] * a as f32) / (a + b) as f32).max(r);
            }
        }
        o
    }
    fn at(&self, t: f32, turn: f32) -> f32 {
        let i = (t * ALONG as f32 - 0.5).clamp(0.0, (ALONG - 1) as f32);
        let k = (turn.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * ROUND as f32 - 0.5).rem_euclid(ROUND as f32);
        let (i0, k0) = (i as usize, k as usize % ROUND);
        let (fi, fk) = (i - i0 as f32, k - k.floor());
        let row = |i: usize| self.r[i][k0] * (1.0 - fk) + self.r[i][(k0 + 1) % ROUND] * fk;
        row(i0) * (1.0 - fi) + row((i0 + 1).min(ALONG - 1)) * fi
    }
}

/// How far stiff cloth stays off a capsule besides the collision margin. A shoe has corners and the threads that cross its
/// heel are long: held at the capsule itself, a robe was cut by the heel that swings back in it. It is for the heel (`a`
/// of the capsule) and fades to the toes; a light gown falls in there by itself, and more room only held it out until a
/// shin came through.
fn room(c: &Capsule) -> f32 {
    if c.name.starts_with("foot") { c.r * 0.65 } else { 0.0 }
}

/// Within this of a leg or a shoe cloth is evened less and less: there it is held out, not creased.
const HELD: f32 = 0.06;

/// How far cloth reaches down to the leg under it: less than its skin by this much, plus the collision margin.
const SKIN_IN: f32 = 0.003;
/// How far a cloak may fall in from where it was hung, towards the legs: a tunic's skirt is under it (m).
const CLOAK_IN: f32 = 0.012;

/// One simulated part of a model: its particles are `first..first + count` of the model's.
#[derive(Clone, Debug)]
pub struct Part {
    pub name: String,
    pub kind: String,
    pub first: u32,
    pub count: u32,
    pub render_vertices: u32,
    pub hair: bool,
}

/// The proxy of a model, built once.
#[derive(Clone, Debug, Default)]
pub struct ClothModel {
    pub parts: Vec<Part>,
    pub rest: Vec<Vec3>,
    pub pin: Vec<f32>,
    pub inf: Vec<([u16; 4], [f32; 4])>,
    /// part of each particle
    pub part_of: Vec<u16>,
    /// (i, j, rest length)
    pub edges: Vec<(u32, u32, f32)>,
    pub bends: Vec<(u32, u32, f32)>,
    pub tris: Vec<[u32; 3]>,
    pub capsules: Vec<Capsule>,
    /// per bending constraint: whether it is hair (stiffer)
    pub bend_hair: Vec<bool>,
    /// per model vertex: [a | b << 16, c | wa << 16 | wb << 24] or [NONE, 0]
    pub map: Vec<[u32; 2]>,
    /// lowest bind-space height of the model (the floor at rest)
    pub floor: f32,
    /// per particle: it hangs from an arm
    pub sleeve: Vec<bool>,
    /// cloth reaches down to the shoes
    pub long: bool,
    /// what hanging hair lies on: the outside of the neck, the shoulders and all that is worn there
    pub bed: Vec<Bed>,
    /// per particle of hair: how high over it (m)
    pub over: Vec<f32>,
}

/// One place of the surface under hanging hair, with its normal (bind space) and the bones it goes with.
#[derive(Clone, Copy, Debug)]
pub struct Bed {
    pub p: Vec3,
    pub n: Vec3,
    pub inf: ([u16; 4], [f32; 4]),
    /// how much of it the strap of a bag covers, 0..1
    pub strap: f32,
}
/// Size of the grid the bed's places are spread on, how far off a place still counts, how deep hair may be under it and
/// still come out on the same side (m).
const BED: f32 = 0.030;
const BED_NEAR: f32 = 0.05;
const BED_DEEP: f32 = 0.05;

/// Height over the bed at `p` and the way out of it, from the places `at`.
fn over_bed(p: Vec3, at: impl Iterator<Item = (Vec3, Vec3)>) -> Option<(f32, Vec3)> {
    let mut sum = (0.0f32, 0.0f32, Vec3::ZERO);
    for (q, n) in at {
        let d2 = (p - q).length_squared();
        if d2 > BED_NEAR * BED_NEAR {
            continue;
        }
        let w = (-d2 / (2.0 * 0.018 * 0.018)).exp();
        sum = (sum.0 + w, sum.1 + w * (p - q).dot(n), sum.2 + n * w);
    }
    // (between the two sides of an edge there is no way out)
    (sum.0 > 1e-6 && sum.2.length() > 0.5 * sum.0).then(|| (sum.1 / sum.0, sum.2.normalize()))
}

/// The bed of the hair particles of `m`, and how high each lies over it at rest.
fn bed(src: &ModelSrc, m: &ClothModel) -> (Vec<Bed>, Vec<f32>) {
    let free: Vec<usize> = (0..m.rest.len()).filter(|&i| m.parts[m.part_of[i] as usize].hair && m.pin[i] < 0.999).collect();
    let mut over = vec![0.0; m.rest.len()];
    if free.is_empty() {
        return (vec![], over);
    }
    let (lo, hi) = free.iter().fold((Vec3::MAX, Vec3::MIN), |a, &i| (a.0.min(m.rest[i]), a.1.max(m.rest[i])));
    // (it swings to the sides and forward, and the head turns over it)
    let (lo, hi) = (lo - Vec3::new(0.10, 0.10, 0.10), hi + Vec3::new(0.10, 0.02, 0.10));
    let mut hair = vec![false; src.pos.len()];
    src.parts.iter().filter(|p| p.kind == "hair").for_each(|p| hair[p.start as usize..(p.start + p.count) as usize].fill(true));
    // (the head has its capsule)
    let head: std::collections::HashSet<u16> = src.bones.iter().filter(|b| b.name.to_lowercase().contains("head")).map(|b| b.palette).collect();
    // by cell and by the way it looks: the two sides of a collar are two places
    let mut cells: HashMap<(i32, i32, i32, u8), (Vec3, Vec3, f32, usize, f32)> = HashMap::new();
    for t in src.tris {
        let v = t.map(|i| i as usize);
        let c = v.map(|i| src.pos[i]);
        let mid = (c[0] + c[1] + c[2]) / 3.0;
        if v.iter().any(|&i| hair[i]) || mid.cmplt(lo).any() || mid.cmpgt(hi).any() {
            continue;
        }
        let f = (c[1] - c[0]).cross(c[2] - c[0]) * 0.5;
        let area = f.length();
        if area < 1e-10 {
            continue;
        }
        let (b, w) = (src.inf)(v[0]);
        if (0..4).any(|k| w[k] > 0.5 && head.contains(&b[k])) {
            continue;
        }
        let a = f.abs();
        let side = if a.y >= a.x && a.y >= a.z { (f.y > 0.0) as u8 } else if a.x >= a.z { 2 + (f.x > 0.0) as u8 } else { 4 + (f.z > 0.0) as u8 };
        // (a coarse triangle covers more than one cell)
        let n = ((0..3).map(|k| (c[k] - c[(k + 1) % 3]).length()).fold(0.0, f32::max) / BED).ceil().clamp(1.0, 6.0) as usize;
        for i in 0..n {
            for j in 0..n - i {
                let (x, y) = ((i as f32 + 0.33) / n as f32, (j as f32 + 0.33) / n as f32);
                let q = c[0] * (1.0 - x - y) + c[1] * x + c[2] * y;
                let g = (q / BED).floor();
                let e = cells.entry((g.x as i32, g.y as i32, g.z as i32, side)).or_insert((Vec3::ZERO, Vec3::ZERO, 0.0, v[0], 0.0));
                let area = area / (n * (n + 1) / 2) as f32;
                (e.0, e.1, e.2) = (e.0 + q * area, e.1 + f * (area / f.length()), e.2 + area);
                if area > e.4 {
                    (e.3, e.4) = (v[0], area);
                }
            }
        }
    }
    // (a bag's strap runs over the shoulder at this distance from the middle: carry/models.rs)
    let arm = src.bones.iter().find(|b| b.name.to_lowercase().starts_with("upperarm") && !b.name.contains("twist")).map(|b| b.head.x.abs() * crate::carry::STRAP_X);
    let strap = |p: Vec3| arm.map_or(0.0, |x| 1.0 - sstep(0.030, 0.055, (p.x.abs() - x).abs()));
    let mut out: Vec<((i32, i32, i32, u8), Bed)> = cells.into_iter().map(|(k, (p, n, a, v, _))| (k, Bed { p: p / a, n: n.normalize_or(Vec3::Y), inf: (src.inf)(v), strap: strap(p / a) })).collect();
    out.sort_by_key(|x| x.0);
    // (only what the hair can reach when the head turns)
    let out: Vec<Bed> = out.into_iter().map(|x| x.1).filter(|b| free.iter().any(|&i| (m.rest[i] - b.p).length_squared() < 0.10 * 0.10)).collect();
    let near: Vec<Vec<u32>> = {
        let mut near = vec![vec![]; m.rest.len()];
        for &i in &free {
            near[i] = (0..out.len() as u32).filter(|&k| (out[k as usize].p - m.rest[i]).length_squared() < 0.10 * 0.10).collect();
        }
        near
    };
    let height = |p: Vec3, i: usize| over_bed(p, near[i].iter().map(|&k| (out[k as usize].p, out[k as usize].n))).map(|x| x.0);
    let mut lies: Vec<Option<f32>> = vec![None; m.rest.len()];
    for &i in &free {
        lies[i] = height(m.rest[i], i);
        over[i] = lies[i].unwrap_or(0.012).clamp(0.007, 0.024);
    }
    // (a hair that hangs deeper than the particles that carry it stayed in the hood by as much, for good: they lie higher by that)
    for (v, map) in m.map.iter().enumerate().filter(|(v, map)| hair[*v] && map[0] != NONE) {
        let ids = [map[0] & 0xffff, map[0] >> 16, map[1] & 0xffff].map(|i| i as usize);
        let Some(&first) = ids.iter().find(|&&i| !near[i].is_empty()) else { continue };
        let Some(h) = height(src.pos[v], first).filter(|h| *h < 0.004 && *h > -BED_DEEP) else { continue };
        for i in ids {
            if let Some(own) = lies[i] {
                over[i] = over[i].max((own - h + 0.004).min(0.036));
            }
        }
    }
    (out, over)
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn seg_dist(p: Vec3, a: Vec3, b: Vec3) -> (f32, Vec3) {
    let ab = b - a;
    let t = if ab.length_squared() > 1e-12 { ((p - a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
    let c = a + ab * t;
    ((p - c).length(), c)
}

/// Build a model's proxy, map and capsules.
pub fn build(src: &ModelSrc) -> ClothModel {
    let mut m = ClothModel { floor: src.pos.iter().map(|p| p.y).fold(f32::MAX, f32::min), ..Default::default() };
    m.map = vec![[NONE, 0]; src.pos.len()];
    if m.floor == f32::MAX {
        m.floor = 0.0;
    }
    // vertex -> part (one part per vertex)
    let mut owner: HashMap<u32, (usize, f32)> = HashMap::new();
    for (pi, p) in src.parts.iter().enumerate() {
        for k in 0..p.count {
            owner.insert(p.start + k, (pi, p.pin.get(k as usize).copied().unwrap_or(1.0)));
        }
    }
    let mut cluster_of: HashMap<u32, u32> = HashMap::new();
    for (pi, p) in src.parts.iter().enumerate() {
        let hair = p.kind == "hair";
        let cell = if hair { src.cell_hair } else { src.cell_cloth };
        let first = m.rest.len() as u32;
        let mut cells: HashMap<(i32, i32, i32), u32> = HashMap::new();
        let mut members: Vec<Vec<u32>> = vec![];
        for k in 0..p.count {
            let v = p.start + k;
            let q = src.pos[v as usize] / cell;
            let key = (q.x.floor() as i32, q.y.floor() as i32, q.z.floor() as i32);
            let c = *cells.entry(key).or_insert_with(|| {
                members.push(vec![]);
                members.len() as u32 - 1
            });
            members[c as usize].push(v);
            cluster_of.insert(v, first + c);
        }
        for mem in &members {
            let mean = mem.iter().map(|&v| src.pos[v as usize]).sum::<Vec3>() / mem.len() as f32;
            let pin = mem.iter().map(|&v| owner[&v].1).sum::<f32>() / mem.len() as f32;
            let near = *mem.iter().min_by(|a, b| (src.pos[**a as usize] - mean).length_squared().total_cmp(&(src.pos[**b as usize] - mean).length_squared())).unwrap();
            m.rest.push(mean);
            // (a cluster that holds any fully pinned vertex is pinned: a waistband stays a waistband)
            let any_pinned = mem.iter().any(|&v| owner[&v].1 >= 0.999);
            m.pin.push(if any_pinned { 1.0 } else { pin.clamp(0.0, 1.0) });
            m.inf.push((src.inf)(near as usize));
            m.part_of.push(pi as u16);
        }
        m.parts.push(Part { name: p.name.clone(), kind: p.kind.clone(), first, count: members.len() as u32, render_vertices: p.count, hair });
    }
    // edges and proxy triangles from the render triangles of the parts
    let mut edge_set: HashMap<(u32, u32), ()> = HashMap::new();
    let mut tri_set: HashMap<[u32; 3], [u32; 3]> = HashMap::new();
    for t in src.tris {
        let (Some(&a), Some(&b), Some(&c)) = (cluster_of.get(&t[0]), cluster_of.get(&t[1]), cluster_of.get(&t[2])) else { continue };
        for (x, y) in [(a, b), (b, c), (c, a)] {
            if x != y {
                edge_set.insert((x.min(y), x.max(y)), ());
            }
        }
        if a != b && b != c && c != a {
            let mut k = [a, b, c];
            k.sort_unstable();
            tri_set.entry(k).or_insert([a, b, c]);
        }
    }
    let mut edges: Vec<(u32, u32)> = edge_set.into_keys().collect();
    edges.sort_unstable();
    let mut tris: Vec<[u32; 3]> = tri_set.into_values().collect();
    tris.sort_unstable();
    m.tris = tris;
    let n = m.rest.len();
    m.long = (0..n).any(|i| m.pin[i] < 0.5 && !m.parts[m.part_of[i] as usize].hair && m.rest[i].y < m.floor + 0.22);
    let arms: std::collections::HashSet<u16> = src.bones.iter().filter(|b| { let k = b.name.to_lowercase(); k.contains("arm") || k.contains("hand") }).map(|b| b.palette).collect();
    m.sleeve = m.inf.iter().map(|(b, w)| (0..4).filter(|&k| arms.contains(&b[k])).map(|k| w[k]).sum::<f32>() > 0.5).collect();
    let mut nb: Vec<Vec<u32>> = vec![vec![]; n];
    for &(a, b) in &edges {
        nb[a as usize].push(b);
        nb[b as usize].push(a);
    }
    // (constraints between two pinned particles do nothing)
    let pinned = |i: u32| m.pin[i as usize] >= 0.999;
    let edges: Vec<(u32, u32)> = edges.into_iter().filter(|&(a, b)| !(pinned(a) && pinned(b))).collect();
    m.edges = edges.iter().map(|&(a, b)| (a, b, (m.rest[a as usize] - m.rest[b as usize]).length())).collect();
    // bending: neighbours on opposite sides
    let mut bend_set: HashMap<(u32, u32), ()> = HashMap::new();
    // (the three straightest pairs through each particle: enough to hold a sheet's or a strand's shape)
    for (i, nbi) in nb.iter().enumerate().take(n) {
        let pi = m.rest[i];
        let mut pairs: Vec<(f32, u32, u32)> = vec![];
        for (x, &j) in nbi.iter().enumerate() {
            for &k in &nbi[x + 1..] {
                let (dj, dk) = (m.rest[j as usize] - pi, m.rest[k as usize] - pi);
                let c = dj.dot(dk) / (dj.length() * dk.length()).max(1e-9);
                if c < -0.6 {
                    pairs.push((c, j, k));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        for &(_, j, k) in pairs.iter().take(3) {
            bend_set.insert((j.min(k), j.max(k)), ());
        }
    }
    let mut bends: Vec<(u32, u32)> = bend_set.into_keys().filter(|&(a, b)| !(m.pin[a as usize] >= 0.999 && m.pin[b as usize] >= 0.999)).collect();
    bends.sort_unstable();
    m.bends = bends.iter().map(|&(a, b)| (a, b, (m.rest[a as usize] - m.rest[b as usize]).length())).collect();
    // the map: a vertex of cloth goes with its place on the proxy's surface (by weights that run on from triangle to
    // triangle: by distance alone the cloth between two particles would hang in steps, and its outline be scalloped)
    let mut at: Vec<Vec<u32>> = vec![vec![]; n];
    for (k, t) in m.tris.iter().enumerate() {
        t.iter().for_each(|&i| at[i as usize].push(k as u32));
    }
    let on = |p: Vec3, among: &mut dyn Iterator<Item = u32>| -> Option<[u32; 2]> {
        let mut best: Option<(f32, [u32; 3], Vec3)> = None;
        for k in among {
            let t = m.tris[k as usize];
            let (q, w) = closest(p, t.map(|i| m.rest[i as usize]));
            let d = (q - p).length_squared();
            if best.is_none_or(|b| d < b.0) {
                best = Some((d, t, w));
            }
        }
        best.map(|(_, t, w)| {
            let wa = (w.x * 255.0).round().clamp(0.0, 255.0) as u32;
            let wb = (w.y * 255.0).round().clamp(0.0, 255.0 - wa as f32) as u32;
            [t[0] | t[1] << 16, t[2] | wa << 16 | wb << 24]
        })
    };
    // (an apron over a skirt goes with the skirt: each by itself, the one would swing through the other; and the border of a
    // tunic with the tunic)
    let host_tris: Vec<Vec<u32>> = src
        .parts
        .iter()
        .map(|p| {
            let host = src.parts.iter().position(|q| match p.kind.as_str() {
                "cloth:apron" => matches!(q.kind.as_str(), "cloth:skirt" | "cloth:dress"),
                "cloth:edging" => q.name == p.name && q.kind != p.kind,
                _ => false,
            });
            host.map_or(vec![], |h| (0..m.tris.len() as u32).filter(|&k| m.part_of[m.tris[k as usize][0] as usize] as usize == h).collect())
        })
        .collect();
    for (&v, &c) in &cluster_of {
        let p = src.pos[v as usize];
        let part = m.part_of[c as usize] as usize;
        let found = if !host_tris[part].is_empty() {
            let x = on(p, &mut host_tris[part].iter().copied());
            if src.parts[part].kind == "cloth:apron" { x.map(laid_over) } else { x }
        } else if !m.parts[part].hair {
            on(p, &mut std::iter::once(c).chain(nb[c as usize].iter().copied()).flat_map(|q| at[q as usize].iter().copied()))
        } else {
            None
        };
        if let Some(x) = found {
            m.map[v as usize] = x;
            continue;
        }
        let mut cand: Vec<(f32, u32)> = std::iter::once(c).chain(nb[c as usize].iter().copied()).map(|q| ((m.rest[q as usize] - p).length(), q)).collect();
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        cand.truncate(3);
        while cand.len() < 3 {
            cand.push(cand[0]);
        }
        // (hair: evenly from one particle to the next, or two neighbours on a strand go different ways)
        let near = if m.parts[part].hair { 1.5e-4 } else { 1e-6 };
        let w: Vec<f32> = cand.iter().map(|(d, _)| 1.0 / (d * d + near)).collect();
        let s: f32 = w.iter().sum();
        let wa = ((w[0] / s) * 255.0).round().clamp(0.0, 255.0) as u32;
        let wb = ((w[1] / s) * 255.0).round().clamp(0.0, 255.0 - wa as f32) as u32;
        m.map[v as usize] = [cand[0].1 | cand[1].1 << 16, cand[2].1 | wa << 16 | wb << 24];
    }
    // capsules: the skin under each bone, its distances from the bone (a low percentile: inside the body)
    let mut by_bone: HashMap<u16, Vec<Vec3>> = HashMap::new();
    for &v in &src.body {
        let (b, w) = (src.inf)(v as usize);
        let k = (0..4).max_by(|x, y| w[*x].total_cmp(&w[*y])).unwrap_or(0);
        by_bone.entry(b[k]).or_default().push(src.pos[v as usize]);
    }
    let cloth = m.parts.iter().any(|p| !p.hair);
    let loose = (0..m.rest.len()).any(|i| m.sleeve[i] && m.pin[i] < 0.5 && !m.parts[m.part_of[i] as usize].hair);
    for bone in &src.bones {
        let name = bone.name.to_lowercase();
        let limb = !name.contains("twist") && ["thigh", "calf", "upleg", "shin"].iter().any(|k| name.contains(k));
        let none = vec![];
        let pts = by_bone.get(&bone.palette).unwrap_or(&none);
        // (the legs under a long gown are not in the model, yet the gown has to feel them: a leg as thick as its bone is long)
        let unseen = match bone.tail {
            Some(t) if limb && cloth => (t - bone.head).length() * if name.contains("thigh") || name.contains("upleg") { 0.15 } else { 0.11 },
            // (nor is an arm in the model where a sleeve covers it)
            Some(t) if loose && !name.contains("twist") && ["lowerarm", "forearm"].iter().any(|k| name.contains(k)) => (t - bone.head).length() * 0.13,
            // (a foot is in a shoe, which is no skin either: it lifts the hem)
            Some(t) if cloth && name.starts_with("foot") => (t - bone.head).length() * 0.33,
            _ => 0.0,
        };
        if pts.len() < 12 && unseen < 0.01 {
            continue;
        }
        let (a, b) = match bone.tail {
            // (from the back of the heel, as high as the edge of a shoe, to its tip)
            Some(t) if cloth && name.starts_with("foot") => {
                let d = t - bone.head;
                (bone.head + Vec3::new(-0.38 * d.x, 0.4 * d.y, -0.38 * d.z), t + Vec3::new(0.5 * d.x, 0.0, 0.5 * d.z))
            }
            Some(t) if (t - bone.head).length() > 0.02 => (bone.head, t),
            _ => {
                let c = pts.iter().sum::<Vec3>() / pts.len() as f32;
                (c, c)
            }
        };
        let mut d: Vec<f32> = pts.iter().map(|p| seg_dist(*p, a, b).0).collect();
        d.sort_by(|x, y| x.total_cmp(y));
        let r = if pts.len() < 12 || name.starts_with("foot") && cloth { unseen } else { d[d.len() / 5] * 0.92 };
        if r < 0.01 {
            continue;
        }
        // (inside a loose sleeve the arm has to be as thick as its skin: with less a wrist lay outside of the cloth.
        // Not the hand: spread fingers would make it a ball that holds the cuff of a raised arm open like a funnel)
        let r = if loose && name.contains("arm") { r.max(unseen).max(d.get(d.len() * 9 / 10).copied().unwrap_or(0.0).min(0.06)) } else { r };
        // (the ends pulled in by the radius, so a capsule does not stick out past the joint into the next limb)
        let (a2, b2) = if a != b {
            let dir = (b - a).normalize();
            let l = (b - a).length();
            let cut = (r * 0.5).min(l * 0.25);
            (a + dir * cut, b - dir * cut)
        } else {
            (a, b)
        };
        // (for skirts and coat tails: a round capsule well inside the skin lets a thigh through the cloth)
        let leg = a != b && limb && cloth;
        let outline = leg.then(|| {
            let side = (a.x + b.x).signum();
            let own: Vec<Vec3> = src.body.iter().map(|&v| src.pos[v as usize]).filter(|p| p.x * side > 0.0 && seg_dist(*p, a, b).0 < 0.16).collect();
            let mut o = Outline::new(&own, a2, b2, r, unseen);
            // (calves under a robe down to the shoes are drawn slimmer than they are, charstudio/human/mod.rs `slim`: the cloth
            // still keeps off all of them)
            if m.long && !name.contains("thigh") && !name.contains("upleg") {
                o.r.iter_mut().flatten().for_each(|r| *r += 0.017);
            }
            Box::new(o)
        });
        m.capsules.push(Capsule { palette: bone.palette, name: bone.name.clone(), a: a2, b: b2, r, outline });
    }
    finish(&mut m);
    (m.bed, m.over) = bed(src, &m);
    m
}

/// The per-particle capsule lists and per-constraint flags (after the capsules or pins change).
pub fn finish(m: &mut ClothModel) {
    m.bend_hair = m.bends.iter().map(|b| m.parts[m.part_of[b.0 as usize] as usize].hair).collect();
}

/// Per-entity settings of the solver.
#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// 0 soft .. 1 stiff (stretch and bending)
    pub stiffness: f32,
    /// velocity damping per second
    pub damping: f32,
    /// gravity in model space (m/s²)
    pub gravity: Vec3,
    /// wind in model space (m/s)
    pub wind: Vec3,
    pub substeps: usize,
    pub iterations: usize,
    /// how far a free particle may stray from its target (m, at pin 0)
    pub max_dist: f32,
    /// collision margin outside the capsules (m)
    pub thickness: f32,
    /// a seat under the thighs: (min x, max x, min z, max z, height), model space
    pub seat: Option<[f32; 5]>,
    pub floor: Option<f32>,
    /// how high the strap of a bag lies on the left and the right shoulder (m; 0: none): hair falls over it
    pub straps: [f32; 2],
}

impl Default for Params {
    fn default() -> Self {
        Params { stiffness: 0.8, damping: 0.6, gravity: Vec3::new(0.0, -9.81, 0.0), wind: Vec3::ZERO, substeps: 4, iterations: 1, max_dist: 0.35, thickness: 0.006, seat: None, floor: None, straps: [0.0; 2] }
    }
}

/// One entity's simulation state (model space).
#[derive(Clone, Debug, Default)]
pub struct State {
    pub x: Vec<Vec3>,
    pub v: Vec<Vec3>,
    /// last targets (rest positions moved by the bones)
    pub target: Vec<Vec3>,
    /// where the capsules' ends were last
    pub ends: Vec<(Vec3, Vec3)>,
    /// what hair lies on, where it was in the last step
    pub bed: Vec<(Vec3, Vec3)>,
    /// parts switched off (they follow the skin)
    pub off: Vec<bool>,
    pub steps: u64,
    /// how the entity moved since the last step, and the share of it the cloth stays behind by (`stay_behind`)
    pub drift: Option<(Mat4, f32)>,
}

impl State {
    pub fn new(m: &ClothModel) -> State {
        State { x: vec![], v: vec![], target: vec![], ends: vec![], bed: vec![], off: vec![false; m.parts.len()], steps: 0, drift: None }
    }
    pub fn ready(&self) -> bool {
        !self.x.is_empty()
    }
}

/// Targets of the particles for a palette (linear blend skinning of their rest positions).
pub fn targets(m: &ClothModel, pal: &[Mat4], out: &mut Vec<Vec3>) {
    out.clear();
    out.extend(m.rest.iter().zip(&m.inf).map(|(p, (b, w))| {
        let mut q = Vec3::ZERO;
        let mut tw = 0.0;
        for k in 0..4 {
            if w[k] > 0.0
                && let Some(mat) = pal.get(b[k] as usize)
            {
                q += mat.transform_point3(*p) * w[k];
                tw += w[k];
            }
        }
        if tw > 1e-6 { q / tw } else { *p }
    }));
}

/// Put every particle on its target, at rest (first frame, teleports).
pub fn reset(m: &ClothModel, st: &mut State, pal: &[Mat4]) {
    targets(m, pal, &mut st.target);
    st.x = st.target.clone();
    st.v = vec![Vec3::ZERO; st.x.len()];
    st.ends.clear();
    st.drift = None;
    if st.off.len() != m.parts.len() {
        st.off = vec![false; m.parts.len()];
    }
}

/// The entity moved: the cloth keeps a share of its place in the world (inertia). `back` takes a place under the old
/// transform to the same place under the new one. It happens along the next step, as the legs move: done at once, cloth
/// jumped by a hand's breadth in a slow frame, past the shin and the heel, which then stood out through a robe.
pub fn stay_behind(st: &mut State, back: Mat4, share: f32) {
    st.drift = Some((back, share));
}

/// Move every particle by `f` at once.
#[cfg_attr(not(test), allow(dead_code))]
pub fn shift(st: &mut State, f: impl Fn(Vec3) -> Vec3) {
    for x in st.x.iter_mut() {
        *x = f(*x);
    }
}

/// Advance a state by `dt` seconds towards the pose `pal`.
pub fn step(m: &ClothModel, st: &mut State, pal: &[Mat4], prm: &Params, dt: f32) {
    if !st.ready() || st.x.len() != m.rest.len() {
        reset(m, st, pal);
        return;
    }
    let n = m.rest.len();
    let t0 = std::mem::take(&mut st.target);
    let mut t1 = Vec::with_capacity(n);
    targets(m, pal, &mut t1);
    let caps: Vec<(Vec3, Vec3, f32)> = m
        .capsules
        .iter()
        .map(|c| {
            let mat = pal.get(c.palette as usize).copied().unwrap_or(Mat4::IDENTITY);
            (mat.transform_point3(c.a), mat.transform_point3(c.b), c.r + prm.thickness + room(c))
        })
        .collect();
    // (each leg's outline: which way its turns are counted now, its largest radius)
    let legs: Vec<Option<(Vec3, Vec3, f32, &Outline)>> = m
        .capsules
        .iter()
        .map(|c| {
            let o = c.outline.as_deref()?;
            let mat = pal.get(c.palette as usize).copied().unwrap_or(Mat4::IDENTITY);
            Some((mat.transform_vector3(o.x), mat.transform_vector3(o.y), o.r.iter().flatten().fold(0.0, |a: f32, b| a.max(*b)), o))
        })
        .collect();
    // (they move with the frame's steps as the cloth does: put where they end up at once, a shin jumps past the skirt in a
    // slow frame and holds it out behind)
    let was = if st.ends.len() == caps.len() { std::mem::take(&mut st.ends) } else { caps.iter().map(|c| (c.0, c.1)).collect() };
    let last = caps;
    let mut caps = last.clone();
    // (a step is at most 1/120 s in a slow frame: a shin swings 4 cm in it, about its own radius)
    let subs = prm.substeps.max(1).max((dt * 120.0).ceil().min(8.0) as usize);
    let h = (dt / subs as f32).max(1e-5);
    let drift = st.drift.take().map(|(back, share)| {
        let (scale, turn, way) = back.to_scale_rotation_translation();
        let a = 1.0 / subs as f32;
        (Mat4::from_scale_rotation_translation(Vec3::ONE.lerp(scale, a), glam::Quat::IDENTITY.slerp(turn, a), way * a), share)
    });
    // per particle: inverse mass (0 pinned), tether radius, attachment compliance
    let off = |i: usize| st.off.get(m.part_of[i] as usize).copied().unwrap_or(false);
    let inv: Vec<f32> = (0..n).map(|i| if m.pin[i] >= 0.999 || off(i) { 0.0 } else { 1.0 }).collect();
    let tether: Vec<f32> = (0..n).map(|i| prm.max_dist * (1.0 - m.pin[i])).collect();
    let attach: Vec<f32> = (0..n).map(|i| if m.pin[i] > 0.05 { 1e-4 * ((1.0 - m.pin[i]) / m.pin[i]).powi(2) } else { -1.0 }).collect();
    // a cloak hangs over the skirts of what is worn under it, not over the bare legs, which the capsules stand for (wider
    // ones would push it through between them): it stays outside of where it was hung, seen from between the legs
    // (a coat too: its lining does not fall in through the trousers)
    let cloak: Vec<bool> = m.parts.iter().map(|p| matches!(p.kind.as_str(), "cloth:cloak" | "cloth:coat")).collect();
    let between = {
        let l: Vec<Vec3> = legs.iter().zip(&caps).filter(|(l, _)| l.is_some()).map(|(_, c)| (c.0 + c.1) * 0.5).collect();
        (!l.is_empty()).then(|| l.iter().sum::<Vec3>() / l.len() as f32)
    };
    let soft = 1.0 - prm.stiffness.clamp(0.0, 1.0);
    let c_stretch = 1e-8 + soft * 2e-5;
    let damp = (-prm.damping.max(0.0) * h).exp();
    let mut prev = vec![Vec3::ZERO; n];
    let mut nrm = vec![Vec3::ZERO; n];
    // normals of the sheet (for the wind), once a frame
    for t in &m.tris {
        let f = (st.x[t[1] as usize] - st.x[t[0] as usize]).cross(st.x[t[2] as usize] - st.x[t[0] as usize]);
        for &k in t {
            nrm[k as usize] += f;
        }
    }
    for x in nrm.iter_mut() {
        *x = x.normalize_or_zero();
    }
    let arm_cap: Vec<bool> = m.capsules.iter().map(|c| { let k = c.name.to_lowercase(); k.contains("arm") || k.contains("hand") }).collect();
    // broad phase, once a frame: the capsules within reach of each free particle (it moves less than 15 cm a frame)
    let near: Vec<[u16; 6]> = (0..n)
        .map(|i| {
            let mut out = [u16::MAX; 6];
            if inv[i] == 0.0 {
                return out;
            }
            let mut k = 0;
            // (a sleeve feels its own arm first, whatever else is near)
            let sleeve = m.sleeve.get(i).copied().unwrap_or(false);
            let order = caps.iter().enumerate().filter(|(c, _)| !sleeve || arm_cap[*c]).chain(caps.iter().enumerate().filter(|(c, _)| sleeve && !arm_cap[*c]));
            // (what is still held to its arm goes with it: pushed off as well, it was thrown from side to side of a bent elbow)
            for (ci, &(ca, cb, r)) in order.filter(|(c, _)| !(sleeve && m.pin[i] > 0.6 && arm_cap[*c])) {
                if k < 6 && (seg_dist(st.x[i], ca, cb).0 < r + 0.15 || seg_dist(st.x[i], was[ci].0, was[ci].1).0 < r + 0.05) {
                    out[k] = ci as u16;
                    k += 1;
                }
            }
            out
        })
        .collect();
    let thigh: Vec<bool> = m.capsules.iter().map(|c| c.name.to_lowercase()).map(|n| n.contains("thigh") || n.contains("upleg")).collect();
    // how far from the bone of capsule `k` cloth at `p` is held: its radius, and the leg's own outline where it has one
    let reach = |cap: (Vec3, Vec3, f32), k: usize, p: Vec3, dist: f32, c: Vec3, stiff: bool| -> f32 {
        let (ca, cb, r) = cap;
        if let Some((x, y, most, o)) = legs[k]
            && dist < most + prm.thickness
        {
            let (d, ab) = (p - c, cb - ca);
            let t = (p - ca).dot(ab) / ab.length_squared().max(1e-9);
            // (at the knee the two outlines meet: the round capsules, which end there and lie well inside the trousers, let a
            // bent knee out through the front of a coat)
            let past = if t > 1.0 { t - 1.0 } else { -t } * ab.length();
            let knee = if thigh[k] { t > 1.0 } else { t < 0.0 };
            if knee && past < r * 0.5 {
                let off = (p - ca - ab * t).length();
                if off > dist * 0.5 {
                    let want = o.at(t.clamp(0.0, 1.0), d.dot(y).atan2(d.dot(x))) - SKIN_IN + prm.thickness;
                    return r.max(want * dist / off);
                }
            }
            // (beyond its ends the round capsule holds)
            if (0.0..=1.0).contains(&t) {
                return r.max(o.at(t, d.dot(y).atan2(d.dot(x))) - SKIN_IN + prm.thickness);
            }
        }
        let toes = if stiff { ((p - ca).dot(cb - ca) / (cb - ca).length_squared().max(1e-9)).clamp(0.0, 1.0) } else { 1.0 };
        r - room(&m.capsules[k]) * toes
    };
    let (legs, arm_cap) = (&legs, &arm_cap);
    // what hair lies on, where it is now, and the places near each particle of hair
    let bed: Vec<(Vec3, Vec3)> = m
        .bed
        .iter()
        .map(|b| {
            let (mut p, mut q) = (Vec3::ZERO, Vec3::ZERO);
            for k in (0..4).filter(|&k| b.inf.1[k] > 0.0) {
                if let Some(mat) = pal.get(b.inf.0[k] as usize) {
                    p += mat.transform_point3(b.p) * b.inf.1[k];
                    q += mat.transform_vector3(b.n) * b.inf.1[k];
                }
            }
            let q = q.normalize_or(Vec3::Y);
            (p + q * (b.strap * prm.straps[(b.p.x < 0.0) as usize]), q)
        })
        .collect();
    let on_bed: Vec<Vec<u16>> = (0..n)
        .map(|i| {
            if bed.is_empty() || inv[i] == 0.0 || !m.parts[m.part_of[i] as usize].hair {
                return vec![];
            }
            let far = BED_NEAR + 0.012;
            (0..bed.len()).filter(|&k| (bed[k].0 - st.x[i]).length_squared() < far * far).map(|k| k as u16).collect()
        })
        .collect();
    // the threads that may lie across a leg (or an arm in its sleeve): a knee fits between two particles, so their middles are held off it too
    let across: Vec<(u32, u32, u16)> = m
        .edges
        .iter()
        .filter(|&&(i, j, _)| inv[i as usize] + inv[j as usize] > 0.0 && !m.parts[m.part_of[i as usize] as usize].hair)
        .flat_map(|&(i, j, _)| {
            let (a, b) = (&near[i as usize], &near[j as usize]);
            let sleeve = m.sleeve.get(i as usize).copied().unwrap_or(false);
            let leg = move |k: &u16| legs.get(*k as usize).is_some_and(|l| l.is_some()) || m.capsules.get(*k as usize).is_some_and(|c| c.name.starts_with("foot")) || sleeve && arm_cap.get(*k as usize) == Some(&true);
            a.iter().copied().filter(leg).chain(b.iter().copied().filter(move |k| leg(k) && !a.contains(k))).map(move |k| (i, j, k))
        })
        .collect();
    for s in 0..subs {
        let a = (s + 1) as f32 / subs as f32;
        for ((c, l), w) in caps.iter_mut().zip(&last).zip(&was) {
            (c.0, c.1) = (w.0.lerp(l.0, a), w.1.lerp(l.1, a));
        }
        for i in 0..n {
            let tg = t0[i].lerp(t1[i], a);
            if let Some((back, share)) = drift {
                st.x[i] = st.x[i].lerp(back.transform_point3(st.x[i]), share);
            }
            prev[i] = st.x[i];
            if inv[i] == 0.0 {
                st.v[i] = (tg - st.x[i]) / h;
                st.x[i] = tg;
                continue;
            }
            let rel = prm.wind - st.v[i];
            let nn = nrm[i];
            let hair = m.parts[m.part_of[i] as usize].hair;
            let drag = if hair || nn == Vec3::ZERO { rel * 0.35 } else { nn * rel.dot(nn) * 1.2 + rel * 0.08 };
            st.v[i] = (st.v[i] + (prm.gravity + drag) * h) * damp;
            st.x[i] += st.v[i] * h;
        }
        for _ in 0..prm.iterations.max(1) {
            let at = c_stretch / (h * h);
            for &(i, j, l) in &m.edges {
                let (i, j) = (i as usize, j as usize);
                let w = inv[i] + inv[j];
                if w == 0.0 {
                    continue;
                }
                let d = st.x[i] - st.x[j];
                let len = d.length();
                if len < 1e-9 {
                    continue;
                }
                let c = len - l;
                let g = d / len * (-c / (w + at));
                st.x[i] += g * inv[i];
                st.x[j] -= g * inv[j];
            }
            let (ab_hair, ab_cloth) = (2e-6 * (0.2 + 4.0 * soft) / (h * h), 3e-5 * (0.2 + 4.0 * soft) / (h * h));
            for (k, &(i, j, l)) in m.bends.iter().enumerate() {
                let (i, j) = (i as usize, j as usize);
                let w = inv[i] + inv[j];
                if w == 0.0 {
                    continue;
                }
                let ab = if m.bend_hair.get(k).copied().unwrap_or(false) { ab_hair } else { ab_cloth };
                let d = st.x[i] - st.x[j];
                let len = d.length();
                if len < 1e-9 {
                    continue;
                }
                let c = len - l;
                let g = d / len * (-c / (w + ab));
                st.x[i] += g * inv[i];
                st.x[j] -= g * inv[j];
            }
            for i in 0..n {
                if inv[i] == 0.0 {
                    continue;
                }
                let tg = t0[i].lerp(t1[i], a);
                // soft attachment towards the target
                if attach[i] >= 0.0 {
                    let d = st.x[i] - tg;
                    let k = 1.0 / (1.0 + attach[i] / (h * h));
                    st.x[i] -= d * k;
                }
                // the tether
                let d = st.x[i] - tg;
                let l = d.length();
                if l > tether[i] {
                    st.x[i] = tg + d * (tether[i] / l);
                }
            }
        }
        // collisions: the capsules near each particle, the floor, a seat
        for i in 0..n {
            if inv[i] == 0.0 {
                continue;
            }
            let tg = t0[i].lerp(t1[i], a);
            {
                for &k in &near[i] {
                    let Some(&(ca, cb, r)) = caps.get(k as usize) else { break };
                    let (dist, c) = seg_dist(st.x[i], ca, cb);
                    let r = if m.parts[m.part_of[i] as usize].hair { r } else { reach((ca, cb, r), k as usize, st.x[i], dist, c, cloak[m.part_of[i] as usize]) };
                    if dist < r {
                        let dir = if dist > 1e-7 { (st.x[i] - c) / dist } else { (tg - c).normalize_or(Vec3::Y) };
                        st.x[i] = c + dir * r;
                    }
                }
                // (hair lies on what is worn: the capsules are the body's, and it sank into a hood until only scraps showed)
                if !on_bed[i].is_empty()
                    && let Some((d, out)) = over_bed(st.x[i], on_bed[i].iter().map(|&k| bed[k as usize]))
                    && d < m.over[i]
                    && d > -BED_DEEP
                {
                    st.x[i] += out * (m.over[i] - d);
                }
                // (a sleeve hangs from its arm, wherever that is)
                if cloak[m.part_of[i] as usize]
                    && !m.sleeve.get(i).copied().unwrap_or(false)
                    && let Some(b) = between
                {
                    let out = Vec3::new(tg.x - b.x, 0.0, tg.z - b.z).normalize_or_zero();
                    let far = (tg - st.x[i]).dot(out) - CLOAK_IN;
                    st.x[i] += out * far.max(0.0);
                }
                if let Some(f) = prm.floor
                    && st.x[i].y < f
                {
                    st.x[i].y = f;
                }
                if let Some([x0, x1, z0, z1, y]) = prm.seat {
                    let p = st.x[i];
                    if p.x > x0 && p.x < x1 && p.z > z0 && p.z < z1 && p.y < y && p.y > y - 0.25 {
                        st.x[i].y = y;
                    }
                }
            }
        }
        for &(i, j, k) in &across {
            let (i, j) = (i as usize, j as usize);
            let mid = (st.x[i] + st.x[j]) * 0.5;
            let (ca, cb, r) = caps[k as usize];
            let (dist, c) = seg_dist(mid, ca, cb);
            let r = reach((ca, cb, r), k as usize, mid, dist, c, cloak[m.part_of[i] as usize]);
            if dist < r && dist > 1e-7 {
                // (one that is held fast leaves the way to the other)
                let out = (mid - c) * ((r - dist) / dist * 2.0 / (inv[i] + inv[j]));
                st.x[i] += out * inv[i];
                st.x[j] += out * inv[j];
            }
        }
        for i in 0..n {
            if inv[i] > 0.0 {
                st.v[i] = (st.x[i] - prev[i]) / h;
            }
        }
    }
    st.target = t1;
    st.ends = last.iter().map(|c| (c.0, c.1)).collect();
    st.bed = bed;
    st.steps += 1;
    // a state that went wrong (it should not) starts again rather than spreading NaNs
    if st.x.iter().any(|p| !p.is_finite()) {
        reset(m, st, pal);
    }
}

/// How often the loose half of a wide sleeve is evened out before it is drawn.
const SLEEVE_ROUNDS: usize = 2;

/// Offsets for the skinning shader: per particle (position offset, 0, normal offset, 0) times `fade`.
pub fn offsets(m: &ClothModel, st: &State, fade: f32, out: &mut Vec<[f32; 8]>) {
    out.clear();
    let n = m.rest.len();
    if st.x.len() != n || st.target.len() != n {
        out.resize(n, [0.0; 8]);
        return;
    }
    // cloth has no creases as small as the proxy's cells: each particle takes part of the way its neighbours went (the
    // pinned ones stay). Heavy cloth takes more; light cloth lies closer on the legs and never goes inwards for it (one
    // particle that a leg pushed out alone hung from a hem as a torn point)
    let mut x = st.x.clone();
    let even: Vec<Option<bool>> = m.parts.iter().map(|p| (!p.hair).then_some(matches!(p.kind.as_str(), "cloth:coat" | "cloth:cloak"))).collect();
    if even.iter().any(|e| e.is_some()) {
        let mut out_of = vec![Vec3::ZERO; n];
        for t in &m.tris {
            let [a, b, c] = t.map(|k| x[k as usize]);
            t.iter().for_each(|&k| out_of[k as usize] += (b - a).cross(c - a));
        }
        out_of.iter_mut().for_each(|o| *o = o.normalize_or_zero());
        let loose = m.sleeve.iter().zip(&m.pin).any(|(s, p)| *s && *p < 0.5);
        let legs: Vec<(Vec3, Vec3, f32, f32)> = m.capsules.iter().zip(&st.ends).filter(|(c, _)| c.outline.is_some() || c.name.starts_with("foot") || loose && ["arm", "hand"].iter().any(|k| c.name.to_lowercase().contains(k))).map(|(c, e)| (e.0, e.1, c.r + Params::default().thickness, room(c))).collect();
        // (how far `p` is from the middle of a leg or a shoe, the place there, how far from it cloth is held)
        let from = |p: Vec3, &(a, b, r, room): &(Vec3, Vec3, f32, f32), stiff: bool| {
            let (d, c) = seg_dist(p, a, b);
            (d, c, if stiff { r + room * (1.0 - (c - a).length() / (b - a).length().max(1e-6)) } else { r })
        };
        for _ in 0..3 {
            let mut sum = vec![(Vec3::ZERO, 0.0f32); n];
            for &(i, j, _) in &m.edges {
                let (i, j) = (i as usize, j as usize);
                if even[m.part_of[i] as usize].is_some() {
                    sum[i] = (sum[i].0 + x[j] - st.target[j], sum[i].1 + 1.0);
                    sum[j] = (sum[j].0 + x[i] - st.target[i], sum[j].1 + 1.0);
                }
            }
            for i in (0..n).filter(|&i| sum[i].1 > 1.0 && m.pin[i] < 0.999) {
                let to = sum[i].0 / sum[i].1 - (x[i] - st.target[i]);
                let part = m.part_of[i] as usize;
                // (where a leg or a shoe holds it out it stays: evened, it went back in and a heel stood out through a robe)
                let held = m.parts[part].kind != "cloth:cloak";
                let stiff = even[part] == Some(true);
                let to = if held {
                    let free = |l: &(Vec3, Vec3, f32, f32)| {
                        let (d, _, r) = from(st.x[i], l, stiff);
                        ((d - r) / HELD).clamp(0.0, 1.0)
                    };
                    to * legs.iter().map(free).fold(1.0, f32::min)
                } else {
                    to
                };
                x[i] += if stiff { to * 0.6 } else { (to - out_of[i] * to.dot(out_of[i]).min(0.0)) * 0.5 };
                for l in legs.iter().filter(|_| held) {
                    let (d, c, r) = from(x[i], l, stiff);
                    let r = r.min(from(st.x[i], l, stiff).0);
                    if d < r && d > 1e-7 {
                        x[i] = c + (x[i] - c) * (r / d);
                    }
                }
            }
        }
    }
    // (a sleeve that swings round its arm folds over within one of the proxy's cells, and the fold stood in teeth: here
    // the places themselves are evened, not how far they moved)
    if m.sleeve.iter().zip(&m.pin).any(|(s, p)| *s && *p < 0.5) {
        let loose: Vec<f32> = (0..n).map(|i| if m.sleeve[i] && !m.parts[m.part_of[i] as usize].hair { 0.5 * (1.0 - m.pin[i]).sqrt() } else { 0.0 }).collect();
        let arms: Vec<(Vec3, Vec3, f32)> = m.capsules.iter().zip(&st.ends).filter(|(c, _)| c.name.contains("arm")).map(|(c, e)| (e.0, e.1, c.r + Params::default().thickness)).collect();
        for _ in 0..SLEEVE_ROUNDS {
            let mut sum = vec![(Vec3::ZERO, 0.0f32); n];
            for &(i, j, _) in m.edges.iter().filter(|e| loose[e.0 as usize] > 0.0 || loose[e.1 as usize] > 0.0) {
                let (i, j) = (i as usize, j as usize);
                sum[i] = (sum[i].0 + x[j], sum[i].1 + 1.0);
                sum[j] = (sum[j].0 + x[i], sum[j].1 + 1.0);
            }
            for i in (0..n).filter(|&i| loose[i] > 0.0 && sum[i].1 > 1.0) {
                let to = sum[i].0 / sum[i].1;
                x[i] = x[i].lerp(to, loose[i]);
                for &(a, b, r) in &arms {
                    let (d, c) = seg_dist(x[i], a, b);
                    let r = r.min(seg_dist(st.x[i], a, b).0);
                    if d < r && d > 1e-7 {
                        x[i] = c + (x[i] - c) * (r / d);
                    }
                }
            }
        }
    }
    // (hair moves in locks: each particle by itself, the strands that share it kinked and crossed at every one of them)
    if m.parts.iter().any(|p| p.hair) {
        let hair: Vec<bool> = m.part_of.iter().map(|p| m.parts[*p as usize].hair).collect();
        for _ in 0..4 {
            let mut sum = vec![(Vec3::ZERO, 0.0f32); n];
            for &(i, j, _) in m.edges.iter().filter(|e| hair[e.0 as usize]) {
                let (i, j) = (i as usize, j as usize);
                sum[i] = (sum[i].0 + x[j] - st.target[j], sum[i].1 + 1.0);
                sum[j] = (sum[j].0 + x[i] - st.target[i], sum[j].1 + 1.0);
            }
            for i in (0..n).filter(|&i| hair[i] && sum[i].1 > 0.0 && m.pin[i] < 0.999) {
                let to = sum[i].0 / sum[i].1 - (x[i] - st.target[i]);
                x[i] += to * 0.6;
            }
        }
        // (and on what it lies on again)
        if !st.bed.is_empty() && !m.over.is_empty() {
            for i in (0..n).filter(|&i| hair[i] && m.pin[i] < 0.999) {
                if let Some((d, out)) = over_bed(x[i], st.bed.iter().copied())
                    && d < m.over[i]
                    && d > -BED_DEEP
                {
                    x[i] += out * (m.over[i] - d);
                }
            }
        }
    }
    let mut ns = vec![Vec3::ZERO; n];
    let mut nt = vec![Vec3::ZERO; n];
    for t in &m.tris {
        let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
        let fs = (x[b] - x[a]).cross(x[c] - x[a]);
        let ft = (st.target[b] - st.target[a]).cross(st.target[c] - st.target[a]);
        for k in [a, b, c] {
            ns[k] += fs;
            nt[k] += ft;
        }
    }
    // (what hangs is straight along its pull: whatever makes it uneven runs down it as a fold. The humps of single cells
    // were smoky blots on a robe in a raking sun)
    if even.iter().any(|e| e.is_some()) {
        ns.iter_mut().chain(&mut nt).for_each(|v| *v = v.normalize_or_zero());
        let down: Vec<(usize, usize, f32)> = m
            .edges
            .iter()
            .map(|e| (e.0 as usize, e.1 as usize))
            .filter(|&(i, j)| even[m.part_of[i] as usize].is_some() && !m.sleeve[i] && !m.sleeve[j])
            .map(|(i, j)| (i, j, (m.rest[j] - m.rest[i]).normalize_or_zero().y.powi(6)))
            .filter(|e| e.2 > 0.05)
            .collect();
        for v in [&mut ns, &mut nt] {
            for _ in 0..4 {
                let mut sum: Vec<(Vec3, f32)> = v.iter().map(|q| (*q * 0.8, 0.8)).collect();
                for &(i, j, w) in &down {
                    sum[i] = (sum[i].0 + v[j] * w, sum[i].1 + w);
                    sum[j] = (sum[j].0 + v[i] * w, sum[j].1 + w);
                }
                v.iter_mut().zip(&sum).for_each(|(q, s)| *q = s.0 / s.1);
            }
        }
    }
    for i in 0..n {
        let d = (x[i] - st.target[i]) * fade;
        // (hair is lit by the outline of the whole head of it: ribbons lying every way have no common normal to turn)
        let hair = m.parts.get(m.part_of[i] as usize).is_some_and(|p| p.hair);
        let dn = if !hair && ns[i] != Vec3::ZERO && nt[i] != Vec3::ZERO { (ns[i].normalize() - nt[i].normalize()) * fade } else { Vec3::ZERO };
        out.push([d.x, d.y, d.z, 0.0, dn.x, dn.y, dn.z, 0.0]);
    }
}

/// How far an apron lies off the skirt it goes with (m; `lie_over`, tailor.rs). shaders/skin.wgsl has the same number.
const LAID: f32 = 0.011;

/// The entry of a vertex that lies on the cloth it goes with: where that turns, the vertex keeps its distance along the
/// new normal (moved alike, an apron and the skirt under it cross where a fold turns away). Marked by both weights
/// counted from the other end: their sum is over 255 then, as it never is else.
fn laid_over(map: [u32; 2]) -> [u32; 2] {
    let (mut wa, mut wb) = (map[1] >> 16 & 0xff, map[1] >> 24);
    if wa + wb == 255 {
        if wa > wb { wa -= 1 } else { wb -= 1 }
    }
    [map[0], map[1] & 0xffff | (255 - wa) << 16 | (255 - wb) << 24]
}

/// A render vertex's offset through the map (the CPU twin of the shader).
pub fn vertex_offset(map: [u32; 2], off: &[[f32; 8]]) -> Option<(Vec3, Vec3)> {
    if map[0] == NONE {
        return None;
    }
    let ids = [map[0] & 0xffff, map[0] >> 16, map[1] & 0xffff];
    let (mut wa, mut wb) = ((map[1] >> 16) & 0xff, map[1] >> 24);
    let over = wa + wb > 255;
    if over {
        (wa, wb) = (255 - wa, 255 - wb);
    }
    let (wa, wb) = (wa as f32 / 255.0, wb as f32 / 255.0);
    let ws = [wa, wb, (1.0 - wa - wb).max(0.0)];
    let mut dp = Vec3::ZERO;
    let mut dn = Vec3::ZERO;
    for k in 0..3 {
        let o = off.get(ids[k] as usize)?;
        dp += Vec3::new(o[0], o[1], o[2]) * ws[k];
        dn += Vec3::new(o[4], o[5], o[6]) * ws[k];
    }
    Some((if over { dp + dn * LAID } else { dp }, dn))
}

/// Free particles of a model (pin under 1).
pub fn free_particles(m: &ClothModel) -> usize {
    m.pin.iter().filter(|p| **p < 0.999).count()
}

/// The pin weight a vertex gets from its distance to the nearest of some bone segments (glTF characters without
/// painted pins): 1 within `radius * 0.3`, falling to 0 at `radius`.
pub fn pin_from_bones(p: Vec3, segs: &[(Vec3, Vec3)], radius: f32) -> f32 {
    let d = segs.iter().map(|(a, b)| seg_dist(p, *a, *b).0).fold(f32::MAX, f32::min);
    1.0 - sstep(radius * 0.3, radius, d)
}
