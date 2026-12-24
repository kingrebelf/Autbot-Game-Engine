//! Cheap built-in cars for traffic, so a game does not need a BeamNG mod for every car on the road: a body
//! box and a cabin box made of a small lattice of nodes and beams (with collision triangles on its skin), four
//! wheels on axle nodes, and a rear-driven powertrain (engine, gearbox, open differential).
//!
//! They are meant for the Rigid and Light simulation levels (levels.rs): the wheels have no tyre nodes, so
//! the soft-body solver cannot drive one (`max_level` is Rigid), but the lattice is a proper soft body, which
//! the collision tests use.
//!
//! They are drawn with a mesh made here: the body, the cabin with dark glass and four dark wheels, bound to
//! the lattice nodes the same way BeamNG flexbodies are (flex.rs), so the renderer treats them like any
//! other vehicle.

use super::def::*;
use super::flex::{self, Visual};
use super::lights::{F_BRAKE, F_LOWBEAM, F_REVERSE, F_SIGNAL_L, F_SIGNAL_R, F_TAIL};
use super::materials::{M_VEH, M_VEH_LAMP};
use crate::treegen::{pack_snorm, Mesh, Vertex};
use glam::{DVec3, Vec2};
use serde_json::json;

/// The kinds on offer, for tools and docs.
pub const KINDS: &[&str] = &["sedan", "hatch", "van"];

#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub length: f64,
    pub width: f64,
    /// body box height (the cabin sits on it)
    pub body_h: f64,
    pub cabin_h: f64,
    pub mass: f64,
    pub wheelbase: f64,
    pub track: f64,
    pub wheel_r: f64,
    /// engine peak torque, N m
    pub torque: f64,
}

pub fn spec(kind: &str) -> Option<Spec> {
    Some(match kind {
        "sedan" | "" | "car" => Spec { length: 4.5, width: 1.8, body_h: 0.75, cabin_h: 0.5, mass: 1300.0, wheelbase: 2.7, track: 1.55, wheel_r: 0.31, torque: 220.0 },
        "hatch" => Spec { length: 3.9, width: 1.72, body_h: 0.72, cabin_h: 0.55, mass: 1050.0, wheelbase: 2.45, track: 1.48, wheel_r: 0.29, torque: 160.0 },
        "van" => Spec { length: 5.0, width: 1.95, body_h: 1.05, cabin_h: 0.75, mass: 2000.0, wheelbase: 3.1, track: 1.68, wheel_r: 0.33, torque: 320.0 },
        _ => return None,
    })
}

fn node(id: String, pos: DVec3, mass: f64) -> NodeDef {
    NodeDef { id, pos, mass, friction: 0.5, sliding_friction: 0.4, collision: true, self_collision: false, static_collision: true, groups: vec!["body".into()], tire: false, wheel: None }
}

fn beam(a: usize, b: usize, k: f64, c: f64, deform: f64, strength: f64) -> BeamDef {
    BeamDef { a, b, spring: k, damp: c, deform, strength, damp_rebound: c, spring_expansion: k, damp_expansion: c, ..Default::default() }
}

/// A procedural car of a kind (`sedan`, `hatch`, `van`), in BeamNG's vehicle frame (+X left, +Y back, +Z up,
/// the ground at z = 0 under the wheels).
pub fn def(kind: &str) -> Option<VehicleDef> {
    let s = spec(kind)?;
    let mut d = VehicleDef { model: "procedural".into(), config: kind.to_string(), name: format!("Procedural {kind}"), ..Default::default() };
    let (hl, hw) = (s.length * 0.5, s.width * 0.5);
    let z0 = s.wheel_r * 0.75;
    let z1 = z0 + s.body_h;
    // body lattice: 3 across, 5 along, 2 high; cabin roof: 2 across, 3 along
    let xs = [hw, 0.0, -hw];
    let ys = [-hl, -hl * 0.5, 0.0, hl * 0.5, hl];
    let zs = [z0, z1];
    let body_nodes = xs.len() * ys.len() * zs.len();
    let roof_x = [hw * 0.85, -hw * 0.85];
    let roof_y = [-hl * 0.25, hl * 0.05, hl * 0.4];
    let n_total = body_nodes + roof_x.len() * roof_y.len();
    let m_node = s.mass * 0.92 / n_total as f64;
    let ix = |i: usize, j: usize, k: usize| (k * ys.len() + j) * xs.len() + i;
    for (k, &z) in zs.iter().enumerate() {
        for (j, &y) in ys.iter().enumerate() {
            for (i, &x) in xs.iter().enumerate() {
                d.nodes.push(node(format!("b{i}{j}{k}"), DVec3::new(x, y, z), m_node));
                debug_assert_eq!(d.nodes.len() - 1, ix(i, j, k));
            }
        }
    }
    let roof0 = d.nodes.len();
    for (j, &y) in roof_y.iter().enumerate() {
        for (i, &x) in roof_x.iter().enumerate() {
            d.nodes.push(node(format!("r{i}{j}"), DVec3::new(x, y, z1 + s.cabin_h), m_node));
        }
    }
    let rf = |i: usize, j: usize| roof0 + j * roof_x.len() + i;
    // axle nodes: inner and outer on each wheel's axis (the rest of the mass)
    let m_axle = s.mass * 0.08 / 8.0;
    let mut axles = vec![];
    for (name, y, x_sign) in [("FL", -s.wheelbase * 0.5, 1.0), ("FR", -s.wheelbase * 0.5, -1.0), ("RL", s.wheelbase * 0.5, 1.0), ("RR", s.wheelbase * 0.5, -1.0)] {
        let inner = d.nodes.len();
        d.nodes.push(NodeDef { collision: false, ..node(format!("{name}i"), DVec3::new(x_sign * (s.track * 0.5 - 0.15), y, s.wheel_r), m_axle) });
        let outer = d.nodes.len();
        d.nodes.push(NodeDef { collision: false, ..node(format!("{name}o"), DVec3::new(x_sign * s.track * 0.5, y, s.wheel_r), m_axle) });
        axles.push((name, inner, outer));
    }
    // beams: every pair of lattice nodes closer than the longest cell diagonal, so the box holds its shape
    let (k, c, deform, strength) = (1.2e6, 120.0, 4.0e4, 4.0e5);
    let reach = ((hw).powi(2) + (hl * 0.5).powi(2) + s.body_h.powi(2)).sqrt() * 1.01;
    for a in 0..roof0 + roof_x.len() * roof_y.len() {
        for b in a + 1..roof0 + roof_x.len() * roof_y.len() {
            let l = (d.nodes[a].pos - d.nodes[b].pos).length();
            let roof_pair = a >= roof0 || b >= roof0;
            if l < reach || (roof_pair && l < reach * 1.25) {
                d.beams.push(beam(a, b, k, c, deform, strength));
            }
        }
    }
    // each axle node to the four nearest lower body nodes (stiff: the suspension is the rigid level's own)
    for &(_, inner, outer) in &axles {
        for an in [inner, outer] {
            let p = d.nodes[an].pos;
            let mut near: Vec<(f64, usize)> = (0..body_nodes).map(|b| ((d.nodes[b].pos - p).length(), b)).collect();
            near.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            for &(_, b) in near.iter().take(4) {
                d.beams.push(beam(an, b, k * 0.5, c * 0.5, f64::MAX, f64::MAX));
            }
        }
        d.beams.push(beam(inner, outer, k, c, f64::MAX, f64::MAX));
    }
    // skin triangles, wound outward: body box faces and the cabin
    let quad = |a: usize, b: usize, c: usize, e: usize, out: DVec3, d: &mut VehicleDef| {
        let (pa, pb, pc) = (d.nodes[a].pos, d.nodes[b].pos, d.nodes[c].pos);
        let n = (pb - pa).cross(pc - pa);
        let (t1, t2) = if n.dot(out) >= 0.0 { ([a, b, c], [a, c, e]) } else { ([a, c, b], [a, e, c]) };
        d.triangles.push(TriangleDef { n: t1, drag: 1.0, lift: 0.0, collision: true });
        d.triangles.push(TriangleDef { n: t2, drag: 1.0, lift: 0.0, collision: true });
    };
    for j in 0..ys.len() - 1 {
        for i in 0..xs.len() - 1 {
            quad(ix(i, j, 0), ix(i + 1, j, 0), ix(i + 1, j + 1, 0), ix(i, j + 1, 0), -DVec3::Z, &mut d);
            quad(ix(i, j, 1), ix(i + 1, j, 1), ix(i + 1, j + 1, 1), ix(i, j + 1, 1), DVec3::Z, &mut d);
        }
        quad(ix(0, j, 0), ix(0, j + 1, 0), ix(0, j + 1, 1), ix(0, j, 1), DVec3::X, &mut d);
        quad(ix(2, j, 0), ix(2, j + 1, 0), ix(2, j + 1, 1), ix(2, j, 1), -DVec3::X, &mut d);
    }
    for i in 0..xs.len() - 1 {
        quad(ix(i, 0, 0), ix(i + 1, 0, 0), ix(i + 1, 0, 1), ix(i, 0, 1), -DVec3::Y, &mut d);
        let l = ys.len() - 1;
        quad(ix(i, l, 0), ix(i + 1, l, 0), ix(i + 1, l, 1), ix(i, l, 1), DVec3::Y, &mut d);
    }
    // cabin: roof, sides, windscreen and rear window down to the body top
    for j in 0..roof_y.len() - 1 {
        quad(rf(0, j), rf(1, j), rf(1, j + 1), rf(0, j + 1), DVec3::Z, &mut d);
    }
    let low = |x: usize, y: usize| ix(x, y, 1);
    quad(low(0, 1), low(0, 3), rf(0, 2), rf(0, 0), DVec3::X, &mut d);
    quad(low(2, 1), low(2, 3), rf(1, 2), rf(1, 0), -DVec3::X, &mut d);
    quad(low(0, 1), low(2, 1), rf(1, 0), rf(0, 0), -DVec3::Y, &mut d);
    quad(low(0, 3), low(2, 3), rf(1, 2), rf(0, 2), DVec3::Y, &mut d);
    for (wi, &(name, inner, outer)) in axles.iter().enumerate() {
        let rear = wi >= 2;
        d.wheels.push(WheelDef {
            name: name.into(),
            node1: inner,
            node2: outer,
            dir: 1.0,
            radius: s.wheel_r,
            width: 0.2,
            hub_radius: s.wheel_r * 0.6,
            brake_torque: if rear { 1400.0 } else { 2200.0 } * s.mass / 1300.0,
            parking_torque: if rear { 1500.0 } else { 0.0 },
            pressure_psi: 30.0,
            speedo: true,
            ..Default::default()
        });
    }
    d.sides();
    let t = s.torque;
    let dev = |kind: &str, name: &str, input: &str, idx: i64, data: serde_json::Value| DeviceDef { kind: kind.into(), name: name.into(), input: input.into(), input_index: idx, data };
    d.devices = vec![
        dev("combustionEngine", "mainEngine", "dummy", 0, json!({"torque": [[0, 0], [1000, t * 0.7], [3000, t * 0.95], [4500, t], [6000, t * 0.85], [6500, t * 0.75]], "idleRPM": 800, "maxRPM": 6500, "inertia": 0.15})),
        dev("manualGearbox", "gearbox", "mainEngine", 1, json!({"gearRatios": [-3.4, 0, 3.5, 2.1, 1.45, 1.1, 0.88]})),
        dev("differential", "differential_R", "gearbox", 1, json!({"gearRatio": 3.9, "diffType": "open"})),
        dev("shaft", "wheelaxleRL", "differential_R", 1, json!({"connectedWheel": "RL"})),
        dev("shaft", "wheelaxleRR", "differential_R", 2, json!({"connectedWheel": "RR"})),
    ];
    d.ref_nodes = [Some(ix(1, 2, 0)), Some(ix(1, 3, 0)), Some(ix(0, 2, 0)), Some(ix(1, 2, 1))];
    d.camera = json!({"distance": s.length * 1.2, "offset": {"z": s.body_h + s.cabin_h - 0.4}});
    d.info = json!({"Name": d.name, "procedural": true});
    Some(d)
}

fn pack_rgba(c: [f32; 4]) -> u32 {
    let f = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    f(c[0]) | (f(c[1]) << 8) | (f(c[2]) << 16) | (f(c[3]) << 24)
}

/// The drawn car: body and cabin from the skin triangles (flat shaded, painted; the cabin's glass dark), and a
/// 16-sided wheel at each axle, all bound to the lattice nodes.
pub fn visual(d: &VehicleDef, paints: &[[f32; 4]]) -> Visual {
    let rest: Vec<DVec3> = d.nodes.iter().map(|n| n.pos).collect();
    let body: Vec<u32> = d.nodes.iter().enumerate().filter(|(_, n)| n.collision).map(|(i, _)| i as u32).collect();
    let paint = paints.first().copied().unwrap_or([0.5, 0.5, 0.52, 1.0]);
    let mut vis = Visual { mesh: Mesh { vertices: vec![], indices: vec![] }, chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: 3, triangles: 0, placement: vec![] };
    let vert = |p: DVec3, n: DVec3, col: [f32; 4], mat: u32, rough: f32| Vertex {
        pos: p.as_vec3().to_array(),
        normal: pack_snorm(n.as_vec3()),
        color: pack_rgba(col),
        uv: Vec2::ZERO.to_array(),
        flags: mat | (230 << 8) | (((rough * 255.0) as u32) << 20),
    };
    // skin: one chunk, flat shaded (three vertices a triangle); triangles touching a roof node are glass,
    // except the roof itself
    let roof: Vec<bool> = d.nodes.iter().map(|n| n.id.starts_with('r')).collect();
    let (mut verts, mut binds, mut idx) = (vec![], vec![], vec![]);
    for t in &d.triangles {
        let p = t.n.map(|i| rest[i]);
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or(DVec3::Z);
        let roofs = t.n.iter().filter(|&&i| roof[i]).count();
        let glass = roofs > 0 && roofs < 3;
        // the glass is drawn opaque (dark, glossy): there is no interior behind it, and see-through car glass
        // (M_VEH_GLASS, drawn in the glass pass) left only the roof floating over the body
        let (col, mat, rough) = if glass { ([0.025, 0.03, 0.035, 0.0], M_VEH, 0.04) } else { (paint, M_VEH, 0.15) };
        for &pp in &p {
            let Some(b) = flex::bind(&rest, &body, pp, n) else { continue };
            idx.push(verts.len() as u32);
            verts.push(vert(pp, n, col, mat, rough));
            binds.push(b);
        }
    }
    push(&mut vis, "body".into(), verts, binds, idx);
    // lamps: lenses on the front and back faces of the body box, lit by the vehicle's light mask (the layer byte
    // of a lamp vertex is its light function, shaders/entity.wgsl)
    {
        let lo = d.nodes.iter().filter(|n| n.collision).fold(DVec3::splat(f64::MAX), |a, n| a.min(n.pos));
        let hi = d.nodes.iter().filter(|n| n.collision && !n.id.starts_with('r')).fold(DVec3::splat(f64::MIN), |a, n| a.max(n.pos));
        let (hw, z0, bh) = (hi.x, lo.z, hi.z - lo.z);
        let (front, back) = (lo.y - 0.01, hi.y + 0.01);
        let (mut verts, mut binds, mut idx) = (vec![], vec![], vec![]);
        let lamp = |x: f64, y: f64, z: f64, w: f64, h: f64, out: DVec3, col: [f32; 3], f: u32, verts: &mut Vec<Vertex>, binds: &mut Vec<flex::Bind>, idx: &mut Vec<u32>| {
            let across = DVec3::X * (w * 0.5);
            let up = DVec3::Z * (h * 0.5);
            let c = DVec3::new(x, y, z);
            let q = [c - across - up, c + across - up, c + across + up, c - across + up];
            let mut ids = [0u32; 4];
            for (k, p) in q.iter().enumerate() {
                let Some(b) = flex::bind(&rest, &body, *p, out) else { return };
                ids[k] = verts.len() as u32;
                verts.push(Vertex { pos: p.as_vec3().to_array(), normal: pack_snorm(out.as_vec3()), color: pack_rgba([col[0], col[1], col[2], 1.0]), uv: [0.0, 0.0], flags: M_VEH_LAMP | (230 << 8) | (f << 20) });
                binds.push(b);
            }
            let n = (q[1] - q[0]).cross(q[2] - q[0]);
            if n.dot(out) >= 0.0 {
                idx.extend_from_slice(&[ids[0], ids[1], ids[2], ids[0], ids[2], ids[3]]);
            } else {
                idx.extend_from_slice(&[ids[0], ids[2], ids[1], ids[0], ids[3], ids[2]]);
            }
        };
        let zl = z0 + bh * 0.68;
        for side in [1.0, -1.0] {
            // (+X is the car's left)
            let sig = if side > 0.0 { F_SIGNAL_L } else { F_SIGNAL_R };
            lamp(side * hw * 0.68, front, zl, hw * 0.42, bh * 0.16, -DVec3::Y, [0.85, 0.86, 0.8], F_LOWBEAM, &mut verts, &mut binds, &mut idx);
            lamp(side * hw * 0.93, front, zl, hw * 0.1, bh * 0.14, -DVec3::Y, [0.9, 0.42, 0.03], sig, &mut verts, &mut binds, &mut idx);
            lamp(side * hw * 0.8, back, zl, hw * 0.26, bh * 0.2, DVec3::Y, [0.32, 0.015, 0.01], F_TAIL, &mut verts, &mut binds, &mut idx);
            lamp(side * hw * 0.53, back, zl, hw * 0.24, bh * 0.2, DVec3::Y, [0.95, 0.03, 0.02], F_BRAKE, &mut verts, &mut binds, &mut idx);
            lamp(side * hw * 0.95, back, zl, hw * 0.08, bh * 0.2, DVec3::Y, [0.9, 0.42, 0.03], sig, &mut verts, &mut binds, &mut idx);
            lamp(side * hw * 0.32, back, zl, hw * 0.12, bh * 0.12, DVec3::Y, [0.8, 0.8, 0.8], F_REVERSE, &mut verts, &mut binds, &mut idx);
        }
        push(&mut vis, "lamps".into(), verts, binds, idx);
    }
    // wheels: a short cylinder round each axle, bound to its axle nodes and the body
    for (wi, w) in d.wheels.iter().enumerate() {
        let (a, b) = (rest[w.node1], rest[w.node2]);
        let axis = (b - a).normalize_or(DVec3::X);
        let c = b - axis * (w.width * 0.5);
        let u = DVec3::Z;
        let v = axis.cross(u);
        // one frame for the whole wheel (its axle and the body node above it), so it can be turned and steered
        let above = body.iter().copied().max_by(|&i, &j| {
            let q = |i: u32| { let d = rest[i as usize] - a; d.cross(axis).length() / (1.0 + d.length()) };
            q(i).total_cmp(&q(j))
        }).unwrap_or(0);
        let nodes = [w.node1 as u32, w.node2 as u32, above];
        let m = flex::frame(rest[w.node1], rest[w.node2], rest[above as usize]);
        let inv = m.inverse();
        let (mut verts, mut binds, mut idx) = (vec![], vec![], vec![]);
        let segs = 20;
        let dark = [0.03, 0.03, 0.032, 1.0];
        let rim = [0.35, 0.35, 0.36, 1.0];
        let add = |p: DVec3, n: DVec3, col: [f32; 4], verts: &mut Vec<Vertex>, binds: &mut Vec<flex::Bind>| -> Option<u32> {
            let bd = flex::Bind { n: nodes, c: (inv * (p - a)).as_vec3().to_array(), nc: (inv * n).as_vec3().to_array() };
            verts.push(vert(p, n, col, M_VEH, 0.85));
            binds.push(bd);
            Some(verts.len() as u32 - 1)
        };
        let mut ok = true;
        for s in 0..segs {
            let (a0, a1) = (s as f64 / segs as f64 * std::f64::consts::TAU, (s + 1) as f64 / segs as f64 * std::f64::consts::TAU);
            let (r0, r1) = (u * a0.cos() + v * a0.sin(), u * a1.cos() + v * a1.sin());
            let hw = axis * (w.width * 0.5);
            // tread quad
            let q: Vec<Option<u32>> = vec![
                add(c - hw + r0 * w.radius, r0, dark, &mut verts, &mut binds),
                add(c + hw + r0 * w.radius, r0, dark, &mut verts, &mut binds),
                add(c + hw + r1 * w.radius, r1, dark, &mut verts, &mut binds),
                add(c - hw + r1 * w.radius, r1, dark, &mut verts, &mut binds),
            ];
            // outer face fan: five spokes, so that one sees it turn
            let rim = if s % 4 < 2 { rim } else { [0.05, 0.05, 0.055, 1.0] };
            let rr = w.radius * 0.68;
            let f: Vec<Option<u32>> = vec![add(c + hw, axis, rim, &mut verts, &mut binds), add(c + hw + r0 * rr, axis, rim, &mut verts, &mut binds), add(c + hw + r1 * rr, axis, rim, &mut verts, &mut binds)];
            // and the sidewall round it
            let sw: Vec<Option<u32>> = [(r0, rr), (r0, w.radius), (r1, w.radius), (r1, rr)].iter().map(|(r, k)| add(c + hw + *r * *k, axis, dark, &mut verts, &mut binds)).collect();
            if q.iter().chain(f.iter()).chain(sw.iter()).any(|x| x.is_none()) {
                ok = false;
                break;
            }
            let q: Vec<u32> = q.into_iter().flatten().collect();
            let f: Vec<u32> = f.into_iter().flatten().collect();
            idx.extend_from_slice(&[q[0], q[1], q[2], q[0], q[2], q[3]]);
            idx.extend_from_slice(&[f[0], f[1], f[2]]);
            let sw: Vec<u32> = sw.into_iter().flatten().collect();
            idx.extend_from_slice(&[sw[0], sw[1], sw[2], sw[0], sw[2], sw[3]]);
        }
        if ok {
            // wind every triangle to face away from the wheel centre
            for t in idx.chunks_mut(3) {
                let p: Vec<DVec3> = t.iter().map(|&i| DVec3::from(verts[i as usize].pos.map(|x| x as f64))).collect();
                let mid = (p[0] + p[1] + p[2]) / 3.0;
                let out = mid - (b - axis * (w.width * 0.5)) + axis * 1e-3;
                if (p[1] - p[0]).cross(p[2] - p[0]).dot(out) < 0.0 {
                    t.swap(1, 2);
                }
            }
            push(&mut vis, format!("wheel {}", w.name), verts, binds, idx);
            if let Some(ch) = vis.chunks.last_mut() {
                ch.rig = Some(flex::Rig::wheel(wi, c.as_vec3(), axis.as_vec3(), m.as_mat3(), a.as_vec3()));
            }
        }
    }
    vis
}

/// The car as one simple mesh for distant traffic (traffic/world.rs draws one instance per car): body, cabin
/// and lamps in the car frame (right, up, back; the ground under its middle at the origin), without wheels.
/// The paint is white with alpha 1, so the instance's colour paints it; glass and lamps keep their colours.
pub fn far_mesh(kind: &str) -> Option<Mesh> {
    let d = def(kind)?;
    let vis = visual(&d, &[[1.0, 1.0, 1.0, 1.0]]);
    let mut keep = vec![false; vis.mesh.vertices.len()];
    for ch in vis.chunks.iter().filter(|c| !c.name.starts_with("wheel")) {
        for k in 0..ch.verts.len() {
            keep[ch.first as usize + k] = true;
        }
    }
    let white = pack_rgba([1.0, 1.0, 1.0, 1.0]);
    let mut remap = vec![u32::MAX; keep.len()];
    let mut out = Mesh { vertices: vec![], indices: vec![] };
    for (i, v) in vis.mesh.vertices.iter().enumerate() {
        if !keep[i] {
            continue;
        }
        let p = v.pos;
        let b = |k: u32| ((v.normal >> (8 * k)) & 255) as u8 as i8 as f32 / 127.0;
        let n = glam::Vec3::new(-b(0), b(2), b(1));
        let mut w = *v;
        w.pos = [-p[0], p[2], p[1]];
        w.normal = pack_snorm(n);
        w.color = if v.color == white { white } else { v.color & 0x00ff_ffff };
        remap[i] = out.vertices.len() as u32;
        out.vertices.push(w);
    }
    for t in vis.mesh.indices.chunks(3) {
        let r: Vec<u32> = t.iter().map(|&i| remap[i as usize]).collect();
        if r.iter().all(|&i| i != u32::MAX) {
            out.indices.extend_from_slice(&r);
        }
    }
    Some(out)
}

fn push(vis: &mut Visual, name: String, verts: Vec<Vertex>, binds: Vec<flex::Bind>, idx: Vec<u32>) {
    if idx.is_empty() {
        return;
    }
    let first = vis.mesh.vertices.len() as u32;
    vis.mesh.indices.extend(idx.iter().map(|i| i + first));
    vis.mesh.vertices.extend_from_slice(&verts);
    vis.triangles += idx.len() / 3;
    let mut nodes: Vec<u32> = binds.iter().flat_map(|b| b.n).collect();
    nodes.sort_unstable();
    nodes.dedup();
    let last = vec![glam::Vec3::splat(f32::MAX); nodes.len()];
    vis.chunks.push(flex::Chunk { name, first, binds, verts, nodes, last, dirty: true, rig: None, damage: vec![] });
}

#[cfg(test)]
mod tests {
    #[test]
    fn procedural_cars_build() {
        for k in super::KINDS {
            let d = super::def(k).unwrap();
            assert!((d.mass() - super::spec(k).unwrap().mass).abs() < 1.0, "{k} mass {}", d.mass());
            assert_eq!(d.wheels.len(), 4);
            assert!(d.triangles.len() >= 40, "{k}: {} triangles", d.triangles.len());
            // skin triangles face outward (away from the body centre)
            let c = d.nodes.iter().filter(|n| n.collision).map(|n| n.pos).sum::<glam::DVec3>() / d.nodes.iter().filter(|n| n.collision).count() as f64;
            for t in &d.triangles {
                let p = t.n.map(|i| d.nodes[i].pos);
                let n = (p[1] - p[0]).cross(p[2] - p[0]);
                assert!(n.dot((p[0] + p[1] + p[2]) / 3.0 - c) > 0.0, "{k}: inward triangle {:?}", t.n);
            }
            let vis = super::visual(&d, &[[0.5, 0.1, 0.1, 1.0]]);
            assert_eq!(vis.chunks.len(), 6, "{k}: body, lamps and four wheels");
            let lamps = vis.chunks.iter().find(|c| c.name == "lamps").unwrap();
            assert_eq!(lamps.verts.len(), 48, "{k}: twelve lamp lenses");
            // nothing is see-through: the cabin has no interior, so clear glass would show only a floating roof
            assert!(!vis.mesh.vertices.iter().any(|v| crate::renderer::clear_glass_vertex(v.flags, &[])), "{k}: clear glass in a procedural car");
            let far = super::far_mesh(k).unwrap();
            assert!(!far.vertices.iter().any(|v| crate::renderer::clear_glass_vertex(v.flags, &[])), "{k}: clear glass in a far car");
            assert!(far.indices.len() / 3 < 120, "{k}: far car {} triangles", far.indices.len() / 3);
            // upright in the car frame: the roof is up (+y), the ground at y = 0
            let top = far.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
            let low = far.vertices.iter().map(|v| v.pos[1]).fold(f32::MAX, f32::min);
            let s = super::spec(k).unwrap();
            assert!((top as f64 - (s.wheel_r * 0.75 + s.body_h + s.cabin_h)).abs() < 0.05 && low > 0.0, "{k}: far car from {low} to {top}");
            let dt = super::super::drivetrain::Drivetrain::new(&d);
            assert!(dt.has_engine() && dt.driven[2] && dt.driven[3] && !dt.driven[0]);
        }
    }
}
