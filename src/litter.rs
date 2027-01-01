//! Small things lying on the ground near the camera: fallen leaves, cones,
//! pebbles, moss cushions, dense grass tufts and the soil thrown up by a
//! windthrown tree. They are ordinary vegetation archetypes (indices 26 to 31,
//! see `treegen::species_catalog`), streamed by the fine "litter" layer of
//! `forest.rs` (0.5 m cells, a few tens of metres around the camera).
//!
//! Every mesh is a patch about half a metre across holding several items, so
//! one instance per lattice cell with a random yaw gives a continuous, varied
//! cover. Patches that lie (everything but the grass) carry `FLAG_LIES`: the
//! vertex shader rotates them rigidly onto the ground normal, so nothing floats
//! on the downhill side or digs in uphill.

use crate::treegen::{Mesh, Rng, Species, MAT_BARK, MAT_CAP, MAT_LEAF, MAT_TRIPLANAR};
use crate::vegtex::{LEAF_BEECH1, LEAF_BIRCH1, LEAF_HERB, LEAF_MAPLE1, LEAF_OAK1, SURF_DEAD, SURF_MOSS, SURF_ROCK};
use glam::{Mat3, Vec3};

/// Draw distance of the litter archetypes as a fraction of the ground-cover radius
/// (33 m at the High preset); `forest.rs` streams the litter layer a little further.
pub const LITTER_DRAW: f32 = 0.15;

fn seed_of(sp: &Species) -> u64 {
    sp.name.bytes().fold(0x51_7cc1u64, |h, b| h.wrapping_mul(131).wrapping_add(b as u64))
}

/// Emit a small grid surface: `rows` x `cols` points with per-point colour and
/// ambient occlusion; normals are computed from the surface itself.
#[allow(clippy::too_many_arguments)]
fn grid(mesh: &mut Mesh, pts: &[Vec3], cols: usize, col: &dyn Fn(usize) -> Vec3, ao: &dyn Fn(usize) -> f32, wind: &dyn Fn(usize) -> f32, uv: &dyn Fn(usize) -> [f32; 2], mat: u32, layer: u32, lod: u32, up: Vec3) {
    let rows = pts.len() / cols;
    let mut nrm = vec![Vec3::ZERO; pts.len()];
    let mut tris = vec![];
    for r in 0..rows - 1 {
        for c in 0..cols - 1 {
            let (a, b, d, e) = (r * cols + c, r * cols + c + 1, (r + 1) * cols + c, (r + 1) * cols + c + 1);
            for t in [[a, b, e], [a, e, d]] {
                let n = (pts[t[1]] - pts[t[0]]).cross(pts[t[2]] - pts[t[0]]);
                if n.length_squared() < 1e-14 {
                    continue;
                }
                for i in t {
                    nrm[i] += n;
                }
                tris.push(t);
            }
        }
    }
    let base = mesh.vertices.len() as u32;
    for (i, p) in pts.iter().enumerate() {
        let mut n = nrm[i].normalize_or_zero();
        if n.dot(up) < 0.0 {
            n = -n;
        }
        if n == Vec3::ZERO {
            n = up;
        }
        mesh.vert_ex(*p, n, col(i), wind(i), uv(i), mat, ao(i), lod, layer);
    }
    for t in tris {
        mesh.tri(base + t[0] as u32, base + t[1] as u32, base + t[2] as u32);
    }
}

/// One fallen leaf as real geometry (no alpha): a midrib with two edges, cupped
/// and twisted, 5 to 11 cm long. `frame` maps leaf space (x along the midrib,
/// y up, z across) to the patch, `rows` the steps along the midrib.
fn leaf(mesh: &mut Mesh, rng: &Rng, at: Vec3, frame: Mat3, len: f32, lod: u32, rows: usize) {
    // a photographed leaf of the woods' trees (its cell is square: one leaf length across), brown by age (veg.wgsl)
    let r = rng.next();
    let layer = if r < 0.40 { LEAF_OAK1 } else if r < 0.72 { LEAF_BEECH1 } else if r < 0.90 { LEAF_MAPLE1 } else { LEAF_BIRCH1 };
    let len = len * if layer == LEAF_MAPLE1 { 1.35 } else if layer == LEAF_BIRCH1 { 0.75 } else { 1.0 };
    // weathered: some still tan, most bleached or wet and dark
    let tone = rng.range(0.40, 1.0);
    let tint = Vec3::new(tone, tone * rng.range(0.93, 1.0), tone * rng.range(0.90, 1.0));
    let cup = rng.range(-0.08, 0.30);
    // dry leaves curl: tip and stalk end lift, some roll right up along one edge
    let curl = rng.range(0.0, 0.16) * if rng.next() < 0.3 { 2.2 } else { 1.0 };
    let roll_edge = if rng.next() < 0.25 { rng.range(0.25, 0.6) } else { 0.0 };
    let twist = rng.range(-0.25, 0.25);
    let sag = rng.range(-0.06, 0.10);
    let cols = if lod == 0 { 3usize } else { 2 };
    let (mut pts, mut uvs) = (vec![], vec![]);
    for row in 0..=rows {
        let t = row as f32 / rows as f32;
        let y_mid = sag * len * (4.0 * t * (1.0 - t)) - 0.004 + curl * len * (2.0 * t - 1.0).powi(2);
        for k in 0..cols {
            let side = k as f32 / (cols - 1) as f32 * 2.0 - 1.0;
            let y = y_mid + (cup * side.abs() + twist * (t - 0.5) * side + roll_edge * side.max(0.0)) * len * 0.35;
            // (what rolls up reaches less far)
            pts.push(at + frame * Vec3::new((t - 0.5) * len, y, side * len * 0.5 * (1.0 - 0.35 * roll_edge * side.max(0.0))));
            uvs.push([(side + 1.0) * 0.5, t]);
        }
    }
    grid(mesh, &pts, cols, &|_| tint, &|_| 0.85, &|_| 0.0, &|i| uvs[i], MAT_LEAF, layer, lod, frame * Vec3::Y);
}

/// A thin stick lying along `dir`, kinked at its buds, tapering and snapped off aslant, its bark blotched.
/// Three-sided: a patch has four hundred triangles for all of its leaves and sticks.
#[allow(clippy::too_many_arguments)]
fn stick(mesh: &mut Mesh, rng: &Rng, a: Vec3, dir: Vec3, len: f32, r: f32, lod: u32, tint: f32) {
    let sides = 3usize;
    let segs = if lod == 0 { 4 } else { 1 };
    let mut yaw = dir.x.atan2(dir.z);
    let mut c = a;
    let base = mesh.vertices.len() as u32;
    let (u0, v0) = (rng.next(), rng.next());
    for s in 0..=segs {
        let t = s as f32 / segs as f32;
        let d = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let side = d.cross(Vec3::Y);
        // (a bud or an old scar thickens it here and there)
        let rr = r * (1.0 - 0.68 * t) * if lod == 0 { rng.range(0.86, 1.22) } else { 1.0 };
        let mid = c + Vec3::Y * (r * 0.8 + if s > 0 && s < segs { rng.range(0.0, 0.012) * len / 0.3 } else { 0.0 });
        for k in 0..=sides {
            let ang = k as f32 / sides as f32 * std::f32::consts::TAU + 0.6;
            let n = side * ang.cos() + Vec3::Y * ang.sin();
            // the ends are splintered, longer on one side
            let slant = if s == 0 { -d * r * (1.2 + 1.8 * ang.cos()) } else if s == segs { d * rr * (1.0 + 2.0 * ang.sin()) } else { Vec3::ZERO };
            let blotch = tint * if lod == 0 { [0.50, 1.05, 0.74, 0.32, 0.88][(k % sides + 3 * s) % 5] } else { 0.80 };
            mesh.vert_ex(mid + n * rr + slant, n, Vec3::new(blotch, 0.25, 0.0), 0.0, [u0 + 0.12 * k as f32 / sides as f32, v0 + t * len / 0.30], MAT_BARK, 0.7, lod, SURF_DEAD);
        }
        yaw += rng.range(0.10, 0.42) * if rng.next() < 0.5 { -1.0 } else { 1.0 };
        c += Vec3::new(yaw.sin(), 0.0, yaw.cos()) * len / segs as f32;
    }
    let stride = sides as u32 + 1;
    for s in 0..segs as u32 {
        for k in 0..sides as u32 {
            let i = base + s * stride + k;
            mesh.quad(i, i + 1, i + stride + 1, i + stride);
        }
    }
    if lod == 0 {
        // (the pale wood of the break: no hollow pipe)
        for (s, flip) in [(0usize, true), (segs, false)] {
            let first = base + s as u32 * stride;
            let at: Vec<Vec3> = (0..sides as u32).map(|k| Vec3::from(mesh.vertices[(first + k) as usize].pos)).collect();
            let n = (at[1] - at[0]).cross(at[2] - at[0]).normalize_or_zero() * if flip { -1.0 } else { 1.0 };
            let q: Vec<u32> = at.iter().map(|p| mesh.vert_ex(*p, n, Vec3::new(1.3 * tint, 0.0, 0.0), 0.0, [u0, v0], MAT_BARK, 0.7, lod, SURF_DEAD)).collect();
            if flip { mesh.tri(q[2], q[1], q[0]) } else { mesh.tri(q[0], q[1], q[2]) }
        }
    }
}

/// Leaf litter patch: a small heap of fallen leaves (most flat, a few propped up) and two twigs.
fn leaves(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp));
    // (up close a patch is a real pile: leaves on leaves, with twig ends and mast between them)
    let n = if lod == 0 { 34 } else { 11 };
    for k in 0..n {
        let a = rng.range(0.0, std::f32::consts::TAU);
        // (they gather: thick in the middle, single leaves at the rim)
        let rad = 0.44 * rng.next().powf(0.7);
        let yaw = rng.range(0.0, std::f32::consts::TAU);
        // most leaves lie within a few degrees of flat; a few lean on their neighbours
        let propped = rng.next() < 0.18;
        let pitch = if propped { rng.range(0.3, 0.9) } else { rng.range(-0.10, 0.12) };
        let roll = if propped { rng.range(-0.5, 0.5) } else { rng.range(-0.12, 0.12) };
        let len = sp.height * rng.range(0.55, 1.1) * if lod == 0 { 1.0 } else { 1.35 };
        let frame = Mat3::from_rotation_y(yaw) * Mat3::from_rotation_z(pitch) * Mat3::from_rotation_x(roll);
        // on one another in the middle of the heap; at its rim flat on the mould
        let lift = 0.003 + 0.42 * len * pitch.abs().sin() + 0.007 * (k % 5) as f32 * (1.0 - rad / 0.44);
        // (only the leaves on top show their whole curl; those under them make do with half the triangles)
        let rows = if lod > 0 { 1 } else if k % 5 == 4 { 4 } else { 2 };
        leaf(&mut mesh, &rng, Vec3::new(a.cos() * rad, lift, a.sin() * rad), frame, len, lod, rows);
    }
    for _ in 0..if lod == 0 { 3 } else { 1 } {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let start = Vec3::new(rng.range(-0.3, 0.3), 0.006, rng.range(-0.3, 0.3));
        stick(&mut mesh, &rng, start, Vec3::new(a.cos(), 0.0, a.sin()), rng.range(0.12, 0.34), rng.range(0.0025, 0.005), lod, rng.range(0.7, 1.0));
    }
    mesh
}

/// A conifer cone lying on its side: overlapping scales as a zigzag of rings.
fn cone(mesh: &mut Mesh, rng: &Rng, at: Vec3, yaw: f32, len: f32, slim: f32, lod: u32) {
    let (rings, sides) = if lod == 0 { (5usize, 8usize) } else { (3, 5) };
    let axis = Vec3::new(yaw.cos(), 0.0, yaw.sin());
    let side = Vec3::new(-yaw.sin(), 0.0, yaw.cos());
    let rmax = len * slim;
    let base = mesh.vertices.len() as u32;
    let open = rng.range(0.6, 1.0);
    for r in 0..=rings {
        let t = r as f32 / rings as f32;
        // egg profile, blunt at the stalk end
        let prof = (t * std::f32::consts::PI).sin().powf(0.6) * (1.0 - 0.35 * t);
        for k in 0..=sides {
            let kk = k % sides;
            // every other vertex stands out: the tips of the scales
            let out = if (kk + r) % 2 == 0 { 1.0 } else { 1.0 - 0.28 * open };
            let ang = kk as f32 / sides as f32 * std::f32::consts::TAU;
            let n = side * ang.cos() + Vec3::Y * ang.sin();
            let rad = rmax * prof * out;
            let p = at + axis * (t - 0.5) * len + n * rad + Vec3::Y * rmax * 0.82;
            let c = if (kk + r) % 2 == 0 { Vec3::new(0.24, 0.155, 0.085) } else { Vec3::new(0.085, 0.052, 0.032) } * (0.8 + 0.4 * ((r * 7 + kk * 3) % 5) as f32 / 4.0);
            mesh.vert_ex(p, (n + axis * (0.5 - t) * 0.6).normalize(), c, 0.0, [0.0, 0.0], MAT_CAP, 0.45 + 0.5 * (ang.sin() * 0.5 + 0.5), lod, 0);
        }
    }
    let stride = sides as u32 + 1;
    for r in 0..rings as u32 {
        for k in 0..sides as u32 {
            let i = base + r * stride + k;
            mesh.quad(i, i + 1, i + stride + 1, i + stride);
        }
    }
}

/// Conifer floor patch: cones, shed bark flakes and dead twigs.
fn cones(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp));
    let n = if lod == 0 { 3 } else { 2 };
    for k in 0..n {
        let at = Vec3::new(rng.range(-0.3, 0.3), 0.0, rng.range(-0.3, 0.3));
        // one long spruce cone, the rest short pine cones
        let (len, slim) = if k == 0 { (sp.height * rng.range(0.9, 1.2), 0.17) } else { (sp.height * rng.range(0.42, 0.6), 0.36) };
        cone(&mut mesh, &rng, at, rng.range(0.0, 6.28), len, slim, lod);
    }
    if lod == 0 {
        // bark flakes: small dark plates lying flat
        for _ in 0..5 {
            let c = Vec3::new(rng.range(-0.34, 0.34), rng.range(0.008, 0.014), rng.range(-0.34, 0.34));
            let yaw = rng.range(0.0, 6.28);
            let (u, v) = (Vec3::new(yaw.cos(), rng.range(-0.1, 0.1), yaw.sin()) * rng.range(0.012, 0.03), Vec3::new(-yaw.sin(), rng.range(-0.1, 0.1), yaw.cos()) * rng.range(0.008, 0.02));
            let col = Vec3::new(0.105, 0.066, 0.045) * rng.range(0.7, 1.3);
            let pts = [c - u - v, c + u - v * 0.6, c - u * 0.7 + v, c + u + v];
            grid(&mut mesh, &pts, 2, &|_| col, &|_| 0.7, &|_| 0.0, &|_| [0.0, 0.0], MAT_CAP, 0, lod, Vec3::Y);
        }
    }
    for _ in 0..if lod == 0 { 3 } else { 1 } {
        let a = rng.range(0.0, 6.28);
        stick(&mut mesh, &rng, Vec3::new(rng.range(-0.3, 0.3), 0.004, rng.range(-0.3, 0.3)), Vec3::new(a.cos(), 0.0, a.sin()), rng.range(0.1, 0.3), rng.range(0.002, 0.0045), lod, rng.range(0.6, 0.9));
    }
    mesh
}

/// An irregular lump on the ground: a displaced dome (stones, moss cushions).
/// `sink` is the fraction of its height hidden below the surface.
#[allow(clippy::too_many_arguments)]
fn lump(mesh: &mut Mesh, rng: &Rng, at: Vec3, r: f32, h: f32, rough: f32, sink: f32, sides: usize, rings: usize, layer: u32, col: Vec3) {
    let mut pts = vec![];
    let stretch = rng.range(0.7, 1.0);
    let yaw = rng.range(0.0, 6.28f32);
    let ph: Vec<f32> = (0..6).map(|_| rng.range(0.0, 6.28)).collect();
    for ring in 0..=rings {
        // from the buried skirt up to the crown
        let t = ring as f32 / rings as f32;
        let elev = -0.35 + 1.35 * t;
        let rr = (1.0 - (elev.max(0.0)).powf(1.6)).max(0.0).sqrt() * if elev < 0.0 { 1.0 + elev * 0.5 } else { 1.0 };
        for k in 0..=sides {
            let kk = k % sides;
            let ang = kk as f32 / sides as f32 * std::f32::consts::TAU;
            let wob = 1.0 + rough * ((ang * 2.0 + ph[0]).sin() * 0.5 + (ang * 3.0 + ph[1] + t * 2.0).sin() * 0.3 + (ang * 5.0 + ph[2]).sin() * 0.2) + rough * 1.4 * (1.0 - t).powi(3) * (ang * 7.0 + ph[4]).sin();
            let (x, z) = (ang.cos() * rr * r * wob, ang.sin() * rr * r * wob * stretch);
            let y = (elev - sink) * h * (1.0 + rough * 0.4 * (ang * 2.0 + ph[3]).sin() * (1.0 - t)) + rough * h * 0.35 * t * (1.0 - t) * 4.0 * (ang * 4.0 + ph[5]).sin();
            pts.push(at + Vec3::new(x * yaw.cos() - z * yaw.sin(), y, x * yaw.sin() + z * yaw.cos()));
        }
    }
    let cols = sides + 1;
    let ao = |i: usize| 0.4 + 0.6 * (i / cols) as f32 / rings as f32;
    let p2 = pts.clone();
    // crowns catch the light and dry paler; the skirt stays dark and wet
    grid(mesh, &pts, cols, &|i| col * (0.62 + 0.55 * (i / cols) as f32 / rings as f32), &ao, &|_| 0.0, &|i| [p2[i].x, p2[i].z], MAT_TRIPLANAR, layer, 0, Vec3::Y);
}

/// A heap of drifted leaves: a low body of packed, damp litter (vertex-coloured, mottled)
/// with loose curled leaves lying over it. What gathers on the uphill side of a log or
/// in the lee of a stone; it has real depth, unlike the single leaves of `leaves`.
fn drift(sp: &Species, lod: u32) -> Mesh {
    // A windrow, not a dome: long along local X (the log or the stone's flank it lies against),
    // with a ragged outline, a crest that wanders and ends that thin out to nothing.
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp) ^ 0xd21f);
    let (rx, rz, hgt) = (0.95f32, 0.30f32, sp.height * 1.25);
    let (sides, rings) = if lod == 0 { (22usize, 4usize) } else { (10, 2) };
    let ph: Vec<f32> = (0..6).map(|_| rng.range(0.0, 6.28)).collect();
    // outline: lobes and bays (the heap is fed from one side and slumps unevenly)
    let wob = |ang: f32| 1.0 + 0.16 * (ang * 2.0 + ph[2]).sin() + 0.15 * (ang * 3.0 + ph[3]).sin() + 0.10 * (ang * 7.0 + ph[4]).sin();
    let crest = |x: f32| 0.10 * (x * 3.3 + ph[5]).sin();
    let body = |x: f32, z: f32, f: f32| -> f32 {
        // two unequal humps along the length
        let humps = 0.62 + 0.38 * (x * 2.6 + ph[0]).sin() * (x * 1.1 + ph[1]).cos();
        hgt * (1.0 - f * f) * humps.max(0.25) * (0.85 + 0.15 * (x * 9.0 + ph[0]).sin() * (z * 7.0 + ph[1]).cos())
    };
    let mut pts = vec![];
    let mut cols = vec![];
    for ring in 0..=rings {
        let f = ring as f32 / rings as f32;
        for k in 0..=sides {
            let ang = (k % sides) as f32 / sides as f32 * std::f32::consts::TAU;
            // the hem is ragged at the scale of single leaves, and tucked under the floor's own litter
            let w = wob(ang) * if ring == rings { 1.0 + 0.13 * if k % 2 == 0 { 1.0 } else { -1.0 } * (0.5 + 0.5 * (ang * 5.0 + ph[1]).sin().abs()) } else { 1.0 };
            let x = ang.cos() * rx * f * w;
            let z = ang.sin() * rz * f * w + crest(x) * (1.0 - f * 0.5);
            pts.push(Vec3::new(x, body(x, z, f) - if ring == rings { 0.045 } else { 0.0 }, z));
            // vertex colour r = tone (a little darker than the open floor: damp, packed), g = no moss
            cols.push(Vec3::new(0.80 + 0.15 * (1.0 - f), 0.0, 0.0));
        }
    }
    let nc = sides + 1;
    let p2 = pts.clone();
    grid(&mut mesh, &pts, nc, &|i| cols[i], &|i| 0.6 + 0.4 * (1.0 - (i / nc) as f32 / rings as f32), &|_| 0.0, &|i| [p2[i].x, p2[i].z], MAT_TRIPLANAR, crate::vegtex::SURF_LITTER, lod, Vec3::Y);
    // loose leaves on top and spilling past the edge, so the outline is leaves and not a hem
    for _ in 0..if lod == 0 { 18 } else { 5 } {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let f = rng.next().sqrt() * 1.12;
        let w = wob(a);
        let x = a.cos() * rx * f * w;
        let z = a.sin() * rz * f * w + crest(x) * (1.0 - f.min(1.0) * 0.5);
        let frame = Mat3::from_rotation_y(rng.range(0.0, 6.28)) * Mat3::from_rotation_z(rng.range(-0.25, 0.35)) * Mat3::from_rotation_x(rng.range(-0.25, 0.25));
        leaf(&mut mesh, &rng, Vec3::new(x, body(x, z, f.min(1.0)) + rng.range(0.012, 0.03), z), frame, rng.range(0.06, 0.10) * if lod == 0 { 1.0 } else { 1.5 }, lod, if lod == 0 { 4 } else { 1 });
    }
    mesh
}

fn set_lod(mut m: Mesh, lod: u32) -> Mesh {
    for v in &mut m.vertices {
        v.flags = (v.flags & !(15 << 16)) | ((lod & 15) << 16);
    }
    m
}

/// Loose small stones, 2 to 9 cm, bedded a third into the soil: water-worn, so each is a flattened egg of its own
/// proportions with a dent or two, and never a facet.
fn pebbles(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp));
    let n = if lod == 0 { 6 } else { 3 };
    for k in 0..n {
        let r = sp.height * if k == 0 { 1.0 } else { rng.range(0.25, 0.7) };
        let a = rng.range(0.0, std::f32::consts::TAU);
        // (a handful lies together, the small ones round the largest)
        let at = if k == 0 { Vec3::ZERO } else { Vec3::new(a.cos(), 0.0, a.sin()) * rng.range(sp.height * 1.2, 0.26) };
        // (the largest is seen from a step away)
        let (sides, rings) = if lod > 0 { (6, 2) } else if k == 0 { (14, 6) } else { (8, 3) };
        let e = Vec3::new(rng.range(0.95, 1.15), rng.range(0.48, 0.72), rng.range(0.66, 0.9)) * r;
        let (yaw, blunt, dent) = (rng.range(0.0, std::f32::consts::TAU), rng.range(-0.14, 0.14), rng.unit());
        let tone = rng.range(0.80, 1.0);
        let (mut pts, mut ao, mut nrm) = (vec![], vec![], vec![]);
        for ring in 0..=rings {
            // from a skirt under the ground, a little below the widest part, up over the crown
            let el = -0.62 + (std::f32::consts::FRAC_PI_2 + 0.62) * ring as f32 / rings as f32;
            for s in 0..=sides {
                let az = (s % sides) as f32 / sides as f32 * std::f32::consts::TAU;
                let u = Vec3::new(az.cos() * el.cos(), el.sin(), az.sin() * el.cos());
                let p = u * e * (1.0 + blunt * u.x) * (1.0 - 0.10 * smoothstep(0.55, 1.0, u.dot(dent)));
                let turn = |p: Vec3| Vec3::new(p.x * yaw.cos() - p.z * yaw.sin(), p.y, p.x * yaw.sin() + p.z * yaw.cos());
                pts.push(at + turn(p) + Vec3::Y * 0.22 * e.y);
                nrm.push(turn(u / e).normalize());
                ao.push(0.45 + 0.55 * smoothstep(-0.5, 0.35, u.y));
            }
        }
        // (uv: which stone of the handful it is, for each has its own colour, and its radius: veg.wgsl strikes faces off it)
        grid(&mut mesh, &pts, sides + 1, &|_| Vec3::new(tone, 0.35, 0.0), &|i| ao[i], &|_| 0.0, &|_| [k as f32 / 16.0, r], MAT_TRIPLANAR, SURF_ROCK, 0, Vec3::Y);
        // (the egg's own normals: worked out from the triangles its crown had ribs like an umbrella)
        let v0 = mesh.vertices.len() - nrm.len();
        for (v, n) in mesh.vertices[v0..].iter_mut().zip(nrm) {
            v.normal = crate::treegen::pack_snorm(n);
        }
    }
    set_lod(mesh, lod)
}

/// Moss cushions: low, soft domes 10 to 30 cm across.
fn moss(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp));
    // a colony: one main cushion with smaller ones budding off its edge, never a single disc
    let n = if lod == 0 { 4 } else { 3 };
    let (sides, rings) = if lod == 0 { (10, 4) } else { (6, 2) };
    for k in 0..n {
        let r = sp.height * if k == 0 { 1.0 } else { rng.range(0.30, 0.62) };
        let a = rng.range(0.0, std::f32::consts::TAU);
        let d = if k == 0 { 0.0 } else { sp.height * rng.range(0.75, 1.25) };
        let at = Vec3::new(a.cos() * d, 0.0, a.sin() * d);
        lump(&mut mesh, &rng, at, r, r * rng.range(0.42, 0.62), 0.26, 0.10, sides, rings, SURF_MOSS, Vec3::new(rng.range(1.5, 2.0), 0.0, 0.0));
    }
    let mut mesh = set_lod(mesh, lod);
    // fallen leaves lodge against and on the cushions
    for _ in 0..if lod == 0 { 6 } else { 2 } {
        let a = rng.range(0.0, std::f32::consts::TAU);
        let d = sp.height * rng.range(0.7, 1.5);
        let frame = Mat3::from_rotation_y(rng.range(0.0, 6.28)) * Mat3::from_rotation_z(rng.range(-0.3, 0.5)) * Mat3::from_rotation_x(rng.range(-0.3, 0.3));
        leaf(&mut mesh, &rng, Vec3::new(a.cos() * d, sp.height * rng.range(0.06, 0.16), a.sin() * d), frame, rng.range(0.05, 0.09), lod, if lod == 0 { 4 } else { 1 });
    }
    mesh
}

/// Dense grass tuft: individual curved blades (real geometry, shaded as foliage)
/// splaying from a common root, with a few dry ones. Stands upright; the vertex
/// shader shears its foot onto the slope.
fn tuft(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(seed_of(sp));
    let n = if lod == 0 { 26 } else { 9 };
    // a solid patch of the herb leaf texture: opaque, green, finely veined
    let (u0, v0) = (0.69, 0.47);
    for k in 0..n {
        let ang = rng.range(0.0, std::f32::consts::TAU);
        let out = Vec3::new(ang.cos(), 0.0, ang.sin());
        let side = Vec3::new(-ang.sin(), 0.0, ang.cos());
        let root = out * rng.range(0.0, 0.11) + Vec3::new(rng.range(-0.16, 0.16), -0.015, rng.range(-0.16, 0.16)) * if k % 3 == 0 { 1.0 } else { 0.35 };
        let h = sp.height * rng.range(0.35, 1.0) * if lod == 0 { 1.0 } else { 1.1 };
        let lean = rng.range(0.1, 0.75);
        let w = rng.range(0.0028, 0.0052) * if lod == 0 { 1.0 } else { 2.6 };
        let dry = rng.next() > 0.86;
        let tint = if dry { Vec3::new(1.0, 0.82, 0.42) } else { Vec3::new(rng.range(0.62, 0.9), rng.range(0.8, 1.0), rng.range(0.45, 0.8)) };
        let rows: &[f32] = if lod == 0 { &[0.0, 0.22, 0.42, 0.60, 0.76, 0.90, 1.0] } else { &[0.0, 0.55, 1.0] };
        let mut pts = vec![];
        for &t in rows {
            let c = root + Vec3::Y * h * (t - 0.3 * lean * t * t) + out * h * lean * t * t;
            let ww = w * (1.0 - 0.85 * t * t);
            pts.push(c - side * ww);
            pts.push(c + side * ww);
        }
        let base = mesh.vertices.len() as u32;
        let nn = (Vec3::Y * 0.75 + out * 0.5).normalize();
        for (i, p) in pts.iter().enumerate() {
            let t = rows[i / 2];
            let uv = [u0 + 0.05 * (i % 2) as f32, v0 + 0.06 * t];
            // (folded along its keel: the two halves face apart)
            let half = (nn + side * if i % 2 == 0 { -0.45 } else { 0.45 }).normalize();
            mesh.vert_ex(*p, half, tint * (0.7 + 0.3 * t), 0.22 * t * t, uv, MAT_LEAF, 0.35 + 0.65 * t, lod, LEAF_HERB);
        }
        for r in 0..rows.len() as u32 - 1 {
            let i = base + r * 2;
            mesh.quad(i, i + 1, i + 3, i + 2);
        }
    }
    mesh
}

/// What a windthrown tree leaves behind (origin = the butt of the trunk, +X along
/// the trunk): the scar where the root plate tore out, bare and darker than the
/// floor around it with a raised lip, and the soil that has slumped off the
/// plate into a ridge beneath it. The pit cannot be dug into the terrain from
/// an instance, so it is modelled as a dished disc of bare soil a few
/// centimetres proud of the ground with a rim; see the report for the limits.
fn mound(_sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(77);
    let (sides, rings) = if lod == 0 { (18usize, 4usize) } else { (9, 2) };
    // scar: an ellipse behind the plate (the side the roots were pulled from)
    let centre = Vec3::new(-1.0, 0.0, 0.0);
    let mut pts = vec![];
    let ph: Vec<f32> = (0..4).map(|_| rng.range(0.0, 6.28)).collect();
    for ring in 0..=rings {
        let f = ring as f32 / rings as f32;
        for k in 0..=sides {
            let kk = k % sides;
            let ang = kk as f32 / sides as f32 * std::f32::consts::TAU;
            let wob = 1.0 + 0.16 * (ang * 3.0 + ph[0]).sin() + 0.08 * (ang * 7.0 + ph[1]).sin();
            let (x, z) = (ang.cos() * 1.05 * f * wob, ang.sin() * 1.55 * f * wob);
            // dished: lowest in the middle, a lip of thrown soil at the rim, feathering into the ground
            let lip = (1.0 - ((f - 0.78) / 0.22).powi(2)).max(0.0);
            let y = 0.03 + 0.26 * lip * (0.7 + 0.3 * (ang * 5.0 + ph[2]).sin()) - 0.06 * (1.0 - f) + if ring == rings { -0.06 } else { 0.0 };
            pts.push(centre + Vec3::new(x, y, z));
        }
    }
    let cols = sides + 1;
    let p2 = pts.clone();
    let col = |i: usize| {
        let f = (i / cols) as f32 / rings as f32;
        // wet subsoil in the hollow, drier crumbs on the lip
        Vec3::new(0.045, 0.034, 0.024).lerp(Vec3::new(0.13, 0.095, 0.06), f)
    };
    grid(&mut mesh, &pts, cols, &col, &|i| 0.35 + 0.6 * (i / cols) as f32 / rings as f32, &|_| 0.0, &|i| [p2[i].x * 0.9, p2[i].z * 0.9], MAT_CAP, 1, lod, Vec3::Y);
    // slump under the plate: a lumpy ridge across the trunk axis
    let (segs, arc) = if lod == 0 { (12usize, 5usize) } else { (6, 3) };
    let mut pts = vec![];
    for s in 0..=segs {
        let t = s as f32 / segs as f32;
        let z = (t - 0.5) * 3.0;
        let hgt = 0.62 * (1.0 - (2.0 * t - 1.0).powi(2)).max(0.0).sqrt() * (0.75 + 0.25 * (t * 9.0 + ph[3]).sin());
        for a in 0..=arc {
            let u = a as f32 / arc as f32;
            let ang = u * std::f32::consts::PI;
            pts.push(Vec3::new(0.05 - ang.cos() * 0.75 * (0.6 + 0.4 * hgt / 0.62), ang.sin() * hgt - 0.03, z));
        }
    }
    let cols = arc + 1;
    let p2 = pts.clone();
    grid(&mut mesh, &pts, cols, &|i| Vec3::new(0.07, 0.052, 0.035).lerp(Vec3::new(0.14, 0.10, 0.065), (p2[i].y / 0.62).clamp(0.0, 1.0)), &|i| 0.4 + 0.6 * (p2[i].y / 0.62).clamp(0.0, 1.0), &|_| 0.0, &|i| [p2[i].z * 0.9, p2[i].x * 0.9 + p2[i].y], MAT_CAP, 1, lod, Vec3::Y);
    mesh
}

/// A boulder or loose rock: a block bounded by joint planes (flat facets that
/// meet in blunt edges), one or two corners spalled off, weathered round where
/// no joint cut it, and sunk a quarter into the ground. Vertex colour: r = tone,
/// g = how readily moss settles (see MAT_TRIPLANAR in veg.wgsl).
pub fn boulder(sp: &Species, subdiv: usize, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    block(&mut mesh, seed_of(sp), Vec3::splat(sp.height), Vec3::ZERO, 0.36, subdiv, lod, SURF_ROCK, false);
    mesh
}

/// Frost-shattered rock: two or three angular blocks with flat joint faces, lying where they split.
pub fn frost_block(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let h = sp.height;
    let seed = seed_of(sp);
    let mut parts = vec![(Vec3::new(1.25, 0.62, 0.85), Vec3::ZERO, 0.22), (Vec3::new(0.55, 0.42, 0.7), Vec3::new(0.95, -0.05, 0.25), 0.2)];
    if lod == 0 {
        parts.push((Vec3::new(0.4, 0.3, 0.35), Vec3::new(-0.75, -0.05, -0.6), 0.2));
    }
    // (fine enough that the outline of the snow on it is round from two steps away)
    for (k, (size, at, lift)) in parts.into_iter().enumerate() {
        let (v0, i0) = (mesh.vertices.len(), mesh.indices.len());
        block(&mut mesh, seed + k as u64, size * h, at * h, lift, if lod > 0 { 2 - k.min(1) } else if k == 0 { 4 } else { 3 }, lod, SURF_ROCK, true);
        laden(&mut mesh, v0, i0, seed as u32 + k as u32);
    }
    mesh
}

/// Lays snow on the block whose vertices begin at `v0` and indices at `i0`: a cushion that rounds its top and its upper
/// edges, over sides that wave a little. (A block's own flat top painted white was a sheet of paper with ruled edges.)
fn laden(mesh: &mut Mesh, v0: usize, i0: usize, seed: u32) {
    let (mut lo, mut hi) = (Vec3::MAX, Vec3::MIN);
    for v in &mesh.vertices[v0..] {
        lo = lo.min(Vec3::from(v.pos));
        hi = hi.max(Vec3::from(v.pos));
    }
    let (mid, e) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
    let f = |a: f32, b: f32, k: u32| crate::noise::fbm(glam::Vec2::new(a, b), 3, seed.wrapping_add(k));
    let mut soft = vec![];
    for v in &mut mesh.vertices[v0..] {
        let p = Vec3::from(v.pos) - mid;
        let u = p.normalize_or_zero();
        // the cushion: flatter than a ball, broader than it is high, and lumpy
        let q = (u.abs() / e + Vec3::splat(1e-6)).powf(2.3);
        let ball = u * (q.x + q.y + q.z).powf(-1.0 / 2.3) * (1.0 + 0.16 * f(u.x * 1.7 + 11.0, u.z * 1.7 + u.y, 31));
        let w = smoothstep(-0.35, 0.55, p.y / e.y);
        let side = 1.0 + 0.14 * f(u.x * 2.1, u.z * 2.1 + 5.0, 32) * (1.0 - w);
        v.pos = (mid + (p * Vec3::new(side, 1.0, side)).lerp(ball, 0.92 * w)).into();
        soft.push(w);
    }
    // Snow settles: where the block's corners crowd its vertices together the cushion had horns and folds a finger wide.
    let tris: Vec<[usize; 3]> = mesh.indices[i0..].chunks_exact(3).map(|t| [t[0], t[1], t[2]].map(|i| i as usize - v0)).collect();
    for _ in 0..match soft.len() {
        n if n > 2000 => 7,
        n if n > 600 => 3,
        n if n > 100 => 1,
        _ => 0,
    } {
        let mut near = vec![(Vec3::ZERO, 0.0f32); soft.len()];
        for t in &tris {
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                near[a].0 += Vec3::from(mesh.vertices[v0 + b].pos);
                near[a].1 += 1.0;
            }
        }
        for (k, (sum, n)) in near.into_iter().enumerate() {
            let p = Vec3::from(mesh.vertices[v0 + k].pos);
            mesh.vertices[v0 + k].pos = p.lerp(sum / n.max(1.0), if n > 0.0 { 0.12 + 0.5 * soft[k] } else { 0.0 }).into();
        }
    }
    let mut sum = vec![Vec3::ZERO; soft.len()];
    for t in mesh.indices[i0..].chunks_exact(3) {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| Vec3::from(mesh.vertices[i as usize].pos));
        for &i in t {
            sum[i as usize - v0] += (b - a).cross(c - a);
        }
    }
    for ((v, n), w) in mesh.vertices[v0..].iter_mut().zip(sum).zip(soft) {
        let was = crate::anim::unpack_snorm(v.normal);
        let n = was.lerp(n.normalize_or(was), 0.35 + 0.65 * w).normalize_or(was);
        v.normal = crate::treegen::pack_snorm(n);
    }
}

/// A stone no moss settles on, bleached a little by the sun (vertex colour: r tone up, g = 0).
fn dry(mut m: Mesh) -> Mesh {
    for v in m.vertices.iter_mut() {
        let r = ((v.color & 0xff) as f32 * 1.12).min(255.0) as u32;
        v.color = (v.color & !0xffff) | r;
    }
    m
}

/// A rock outcrop for steep faces: a stack of level beds, each a jointed block of its
/// own size, the upper ones stepping back or jutting out as a lip. It is placed upright
/// and half buried in the slope, so what shows is a set of ledges with real silhouettes
/// and shadows; the terrain shader only has to supply the fine relief between them.
pub fn outcrop(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let seed = seed_of(sp);
    let rng = Rng::new(seed ^ 0x51ed);
    let h = sp.height;
    // four level beds, widest at the bottom, each stepping back a little: once the stack is
    // sunk into a slope only the edges of the steps stand out of it
    let beds = 4;
    let mut y = -0.85 * h;
    for k in 0..beds {
        let f = k as f32 / (beds - 1) as f32;
        let thick = h * rng.range(0.16, 0.26);
        let wide = h * rng.range(1.6, 2.0) * (1.0 - 0.45 * f);
        let off = Vec3::new(rng.range(-0.25, 0.25) * h, y + thick * 0.62, rng.range(-0.25, 0.25) * h);
        block(&mut mesh, seed.wrapping_add(k as _).wrapping_mul(31), Vec3::new(wide, thick, wide * rng.range(0.75, 1.1)), off, 0.0, if lod == 0 { 2 } else { 1 }, lod, crate::vegtex::SURF_BEDROCK, true);
        y += thick * rng.range(1.0, 1.2);
    }
    mesh
}

/// One jointed block appended to `mesh`: `size` scales the unit shape, `at` moves it,
/// `lift` raises it by that fraction of its height (a boulder sits a third proud).
#[allow(clippy::too_many_arguments)]
fn block(mesh: &mut Mesh, seed: u64, size: Vec3, at: Vec3, lift: f32, subdiv: usize, lod: u32, layer: u32, slab: bool) {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut verts: Vec<Vec3> = [
        (-1., t, 0.), (1., t, 0.), (-1., -t, 0.), (1., -t, 0.), (0., -1., t), (0., 1., t), (0., -1., -t), (0., 1., -t), (t, 0., -1.), (t, 0., 1.), (-t, 0., -1.), (-t, 0., 1.),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
    .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..subdiv {
        let mut cache = std::collections::HashMap::new();
        let mut nf = vec![];
        for f in &faces {
            let mut mid = |a: usize, b: usize| -> usize {
                *cache.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    verts.push(((verts[a] + verts[b]) * 0.5).normalize());
                    verts.len() - 1
                })
            };
            let (ab, bc, ca) = (mid(f[0], f[1]), mid(f[1], f[2]), mid(f[2], f[0]));
            nf.extend_from_slice(&[[f[0], ab, ca], [f[1], bc, ab], [f[2], ca, bc], [ab, bc, ca]]);
        }
        faces = nf;
    }
    let rng = Rng::new(seed);
    // Two joint sets roughly at right angles plus the bedding give the blocky habit;
    // a few oblique fractures take corners off.
    let j1 = Vec3::new(rng.range(-1.0, 1.0), rng.range(-0.25, 0.25), rng.range(-1.0, 1.0)).normalize();
    let bed = (Vec3::Y + Vec3::new(rng.range(-0.3, 0.3), 0.0, rng.range(-0.3, 0.3))).normalize();
    // a slab of bedrock: dead level beds top and bottom, upright joints, nothing spalled off
    let (j1, bed) = if slab { (Vec3::new(j1.x, 0.0, j1.z).normalize(), Vec3::Y) } else { (j1, bed) };
    let j2 = j1.cross(bed).normalize();
    let mut planes: Vec<(Vec3, f32)> = vec![];
    for (n, lo, hi) in [(j1, 0.62, 0.80), (-j1, 0.55, 0.78), (j2, 0.50, 0.72), (-j2, 0.52, 0.76), (bed, 0.60, 0.84)] {
        planes.push(((n + rng.unit() * if slab { 0.03 } else { 0.12 }).normalize(), rng.range(lo, hi)));
    }
    if slab {
        // sides close enough that the corners of the block are cut square: blunt broken ends, no points
        for (k, n) in [j1, -j1, j2, -j2].into_iter().enumerate() {
            planes[k] = ((n + rng.unit() * 0.06).normalize(), rng.range(0.42, 0.52));
        }
        planes[4] = (Vec3::Y, 0.62);
        planes.push((-Vec3::Y, 0.62));
    }
    for _ in 0..if slab { 1 } else { 5 } {
        let mut n = rng.unit();
        n.y = n.y.abs() * 0.8 + 0.1; // spalls come off the exposed upper corners
        planes.push((n.normalize(), rng.range(0.66, 0.86)));
    }
    let stretch = Vec3::new(rng.range(1.05, 1.45), if slab { 1.0 } else { rng.range(0.70, 0.98) }, rng.range(0.85, 1.15));
    let s = seed as u32;
    let f = |a: f32, b: f32, k: u32| crate::noise::fbm(glam::Vec2::new(a, b), 4, s.wrapping_add(k));
    let mut pos = vec![];
    let mut nrm = vec![];
    let mut flat = vec![];
    for v in &verts {
        // weathered core: a slightly lumpy ball
        let nz = f(v.x * 1.1 + 7.0, v.y * 1.1, 1) + f(v.y * 1.1 + 3.0, v.z * 1.1, 2) + f(v.z * 1.1, v.x * 1.1 + 5.0, 3);
        let mut p = *v * (1.0 + nz * 0.07);
        let mut pn = Vec3::ZERO;
        for _ in 0..3 {
            for (n, d) in &planes {
                let over = p.dot(*n) - d;
                if over > -0.004 {
                    p -= *n * over.max(0.0);
                    pn += *n;
                }
            }
        }
        // facets are not machined: a little roughness, less on the fresh breaks
        let fine = f(v.x * 5.0 + v.y * 2.0, v.z * 5.0 - v.y * 3.0, 4);
        p *= 1.0 + fine * if pn == Vec3::ZERO { 0.03 } else { 0.012 };
        flat.push(pn != Vec3::ZERO);
        nrm.push(pn);
        pos.push(Vec3::new(p.x * stretch.x, p.y * stretch.y + stretch.y * lift, p.z * stretch.z) * size + at);
    }
    // smooth normals for the weathered parts, the joint plane's own normal on the facets
    let mut smooth = vec![Vec3::ZERO; pos.len()];
    for fc in &faces {
        let n = (pos[fc[1]] - pos[fc[0]]).cross(pos[fc[2]] - pos[fc[0]]);
        for &i in fc {
            smooth[i] += n;
        }
    }
    let base = mesh.vertices.len() as u32;
    let top = stretch.y * size.y;
    for i in 0..pos.len() {
        let sn = smooth[i].normalize_or_zero();
        let n = if flat[i] { ((nrm[i] / (stretch * size)).normalize_or_zero() * 0.8 + sn * 0.2).normalize_or_zero() } else { sn };
        let hgt = ((pos[i].y - at.y + top * (1.0 - lift) * 0.5) / top).clamp(0.0, 1.0);
        // the foot sits in shade and damp; fresh breaks are paler and carry less moss
        let ao = if slab { 0.85 } else { 0.30 + 0.70 * smoothstep(0.0, 0.35, hgt) };
        let tone = if flat[i] { 1.06 } else { 0.94 } + f(verts[i].x * 2.0, verts[i].z * 2.0, 5) * 0.10;
        mesh.vert_ex(pos[i], n, Vec3::new(tone, if flat[i] { 0.75 } else { 1.0 }, 0.0), 0.0, [pos[i].x, pos[i].z], MAT_TRIPLANAR, ao, lod, layer);
    }
    for fc in &faces {
        mesh.tri(base + fc[0] as u32, base + fc[1] as u32, base + fc[2] as u32);
    }
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// LOD meshes, draw distance (fraction of the ground-cover radius) and shadow
/// casting for one litter species; called from `treegen::build_archetypes`.
pub fn build(sp: &Species) -> (Vec<Mesh>, f32, bool) {
    match sp.name {
        "leaflitter" => (vec![leaves(sp, 0).lies(), leaves(sp, 1).lies()], LITTER_DRAW, false),
        "cones" => (vec![cones(sp, 0).lies(), cones(sp, 1).lies()], LITTER_DRAW, false),
        "pebbles" => (vec![pebbles(sp, 0).lies(), pebbles(sp, 1).lies()], LITTER_DRAW, false),
        "mosspad" => (vec![moss(sp, 0).lies(), moss(sp, 1).lies()], LITTER_DRAW, false),
        "turf" => (vec![tuft(sp, 0), tuft(sp, 1)], LITTER_DRAW, false),
        "drift" => (vec![drift(sp, 0).lies(), drift(sp, 1).lies()], LITTER_DRAW * 2.0, false),
        "outcrop" => (vec![outcrop(sp, 0), outcrop(sp, 1)], 1.0, true),
        // the stones of deserts and dry grassland: the same blocks, but nothing grows on them
        "drystone" => (vec![dry(boulder(sp, 2, 0)).lies(), dry(boulder(sp, 1, 1)).lies()], 0.7, true),
        "dryboulder" => (vec![dry(boulder(sp, 3, 0)).lies(), dry(boulder(sp, 2, 1)).lies()], 1.0, true),
        "frostblock" => (vec![dry(frost_block(sp, 0)).lies(), dry(frost_block(sp, 1)).lies()], 0.8, true),
        _ => (vec![mound(sp, 0).lies(), mound(sp, 1).lies()], 1.0, true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::treegen::{build_archetypes, ARCH_COUNT, ARCH_LEAFLITTER, ARCH_MOUND, FLAG_LIES};

    #[test]
    fn litter_meshes_are_small_sound_and_rest_on_the_ground() {
        let archs = build_archetypes();
        assert_eq!(archs.len(), ARCH_COUNT);
        for a in &archs[ARCH_LEAFLITTER as usize..=ARCH_MOUND as usize] {
            assert_eq!(a.lods.len(), 2, "{}", a.species.name);
            assert!(a.lods[1].triangles() < a.lods[0].triangles(), "{}: LOD 1 must be cheaper", a.species.name);
            assert!(a.lods[0].triangles() <= 400, "{}: {} triangles is too many for ground litter", a.species.name, a.lods[0].triangles());
            for (l, m) in a.lods.iter().enumerate() {
                assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
                let (lo, hi) = m.bounds();
                assert!(lo.is_finite() && hi.is_finite());
                // nothing hovers: the lowest point is at or just under the surface, and nothing is buried deep
                assert!(lo.y <= 0.02 && lo.y > -0.25, "{} lod {l}: lowest point {} m", a.species.name, lo.y);
                assert!(m.vertices.iter().all(|v| ((v.flags >> 16) & 15) == l as u32), "{} lod {l}: wrong LOD tag", a.species.name);
                let lies = m.vertices.iter().all(|v| v.flags & FLAG_LIES != 0);
                assert_eq!(lies, a.species.name != "turf", "{}: only grass stands upright", a.species.name);
            }
        }
        // true scale: a litter leaf patch is under a metre across and a few centimetres high
        let (lo, hi) = archs[ARCH_LEAFLITTER as usize].lods[0].bounds();
        assert!(hi.x - lo.x < 1.0 && hi.y < 0.12, "leaf patch {:?} {:?}", lo, hi);
    }
}
