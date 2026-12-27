//! What stands beside a highway, piece by piece: rails, walls, posts, signs, poles. Pieces run along z with their foot at
//! y = 0; signs face -z. They are drawn as unit meshes scaled to their size, so a rail is as solid as it is long.

use crate::architect::kit::{self, Kb, Mat};
use crate::treegen::Mesh;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Piece {
    /// w_beam | w_beam_2 (a band on either side) | w_beam_end | concrete | stone_wall | timber | stones | glass | hedge | post | chevron | speed | stop |
    /// yield | direction | place | pole | telegraph | wires | milestone | cairn
    pub kind: String,
    #[serde(skip_serializing_if = "zero")]
    pub len: f32,
    /// 0 new, 1 weathered, 2 falling apart
    #[serde(skip_serializing_if = "none")]
    pub wear: u32,
    #[serde(skip_serializing_if = "none")]
    pub seed: u32,
    /// the number on a speed sign
    #[serde(skip_serializing_if = "none")]
    pub value: u32,
    /// lines of a sign; a leading < ^ or > is an arrow
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<String>,
    /// board colour: green | blue | white | brown
    #[serde(skip_serializing_if = "String::is_empty")]
    pub colour: String,
}

fn zero(v: &f32) -> bool {
    *v == 0.0
}
fn none(v: &u32) -> bool {
    *v == 0
}

impl Piece {
    pub fn of(kind: &str) -> Piece {
        Piece { kind: kind.into(), ..Default::default() }
    }
    pub fn key(&self) -> String {
        format!("arch:hp{:x}", crate::architect::draw::fxhash(&serde_json::to_string(self).unwrap_or_default()))
    }
}

pub fn unit(p: &Piece) -> Mesh {
    let (m, size, cy) = build(p);
    kit::unitize(m, size, cy)
}

/// Size of its box and how high the middle of that is.
pub fn size(p: &Piece) -> (Vec3, f32) {
    let l = p.len.max(1.0);
    match p.kind.as_str() {
        "w_beam" => (Vec3::new(0.34, 1.2, l), 0.2),
        "w_beam_2" => (Vec3::new(0.34, 1.2, l), 0.2),
        "w_beam_end" => (Vec3::new(0.34, 1.2, l), 0.2),
        "concrete" => (Vec3::new(0.62, 1.2, l), 0.35),
        "stone_wall" => (Vec3::new(0.62, 1.6, l), 0.3),
        "timber" => (Vec3::new(0.34, 1.4, l), 0.2),
        "stones" => (Vec3::new(0.4, 1.2, l), 0.2),
        "glass" => (Vec3::new(0.3, 1.8, l), 0.5),
        "hedge" => (Vec3::new(1.3, 2.2, l), 0.7),
        "post" => (Vec3::new(0.14, 1.4, 0.14), 0.4),
        "chevron" => (Vec3::new(0.72, 2.1, 0.12), 0.85),
        "speed" => (Vec3::new(0.8, 3.1, 0.14), 1.35),
        "stop" | "yield" => (Vec3::new(0.95, 3.2, 0.14), 1.4),
        "direction" | "place" => {
            let (w, h, foot) = board(p);
            (Vec3::new(w + 0.1, h + foot + 0.4, 0.3), (h + foot - 0.4) * 0.5)
        }
        "pole" => (Vec3::new(2.4, 10.4, 0.5), 4.6),
        "telegraph" => (Vec3::new(1.6, 8.0, 0.4), 3.4),
        "wires" => (Vec3::new(2.2, 1.0, 1.0), 0.5),
        "milestone" => (Vec3::new(0.8, 2.6, 0.8), 1.0),
        _ => (Vec3::new(1.0, 1.0, 1.0), 0.4),
    }
}

const LETTER: f32 = 0.24;

/// Width and height of a sign's board, and how high its foot is.
fn board(p: &Piece) -> (f32, f32, f32) {
    let k = if p.value > 0 { p.value as f32 * 0.01 } else { LETTER };
    let w = p.text.iter().map(|t| text_width(t)).fold(3.0, f32::max) * k + 1.6 * k;
    (w, p.text.len().max(1) as f32 * k * 1.75 + 0.8 * k, if k > 0.3 { 2.4 } else { 1.9 })
}

fn build(p: &Piece) -> (Mesh, Vec3, f32) {
    let mut k = Kb::default();
    let (sz, cy) = size(p);
    let l = p.len.max(1.0);
    let hl = l * 0.5;
    let h01 = |i: u32, s: u32| crate::noise::hashf(i as i32, p.seed as i32 * 7 + s as i32, 771);
    let fade = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
    let w = p.wear.min(2) as f32 * 0.5;
    // (galvanised; how far the rust has got is told to the shader)
    let steel = Mat::new(kit::M_METAL, fade([0.5, 0.51, 0.515], [0.44, 0.44, 0.43], w)).layer(16 + p.wear.min(2));
    let post = Mat { col: steel.col * 0.85, ..steel }.layer(20 + p.wear.min(2));
    let grey = Mat::new(kit::M_METAL, [0.55, 0.56, 0.57]);
    let concrete = Mat::new(kit::M_CONCRETE, fade([0.68, 0.67, 0.64], [0.46, 0.44, 0.39], w));
    let wood = Mat::new(kit::M_WOOD, fade([0.42, 0.33, 0.24], [0.36, 0.34, 0.31], w));
    let stone = Mat::new(kit::M_RUBBLE, fade([0.62, 0.59, 0.54], [0.5, 0.49, 0.44], w));
    let paint = |c: [f32; 3]| Mat::new(kit::M_PAINT, c);
    // a strip with this outline (x, y), extruded along z
    let extrude = |k: &mut Kb, o: &[(f32, f32)], z: [f32; 2], drop: [f32; 2], m: &Mat| {
        for s in o.windows(2) {
            let (a, b) = (Vec2::new(s[0].0, s[0].1), Vec2::new(s[1].0, s[1].1));
            let n = Vec3::new((b - a).y, -(b - a).x, 0.0).normalize_or(Vec3::Y);
            let q = |p: Vec2, e: usize| Vec3::new(p.x, p.y - drop[e], z[e]);
            k.quad_uv([q(a, 0), q(a, 1), q(b, 1), q(b, 0)], [[z[0], a.y], [z[1], a.y], [z[1], b.y], [z[0], b.y]], -n, m, [1.0; 4]);
        }
    };
    match p.kind.as_str() {
        "w_beam" | "w_beam_2" | "w_beam_end" => {
            // a band of steel rolled to a W, on steel posts 2 m apart with a spacer between. The coordinates of its surface
            // are metres along the rail and above the ground; posts stand at whole even metres of it, and lengths of band overlap
            // at every second post (entity.wgsl `barrier_steel` puts the bolts there).
            let end = p.kind == "w_beam_end";
            let sides: &[f32] = if p.kind == "w_beam_2" { &[-1.0, 1.0] } else { &[-1.0] };
            let n = (l / 2.0).round().max(1.0) as u32;
            let step = l / n as f32;
            // (dents where cars have touched it: where along it, how deep)
            let dents: Vec<(f32, f32)> = (0..n / 2).filter(|i| p.wear > 0 && !end && h01(*i, 3) < 0.2 * p.wear as f32).map(|i| (-hl + 1.0 + (i as f32 + h01(i, 4)) * 2.0 * step, 0.02 + 0.05 * h01(i, 5))).collect();
            let mut cuts: Vec<f32> = if end { (0..=6).map(|i| -hl + l * i as f32 / 6.0).collect() } else { vec![-hl, hl] };
            for d in &dents {
                cuts.extend([-0.55f32, -0.3, -0.12, 0.05, 0.2, 0.45].map(|o| d.0 + o).into_iter().filter(|z| z.abs() < hl - 0.05));
            }
            cuts.sort_by(f32::total_cmp);
            cuts.dedup_by(|a, b| (*a - *b).abs() < 0.03);
            let dip = |z: f32| if end { ((z + hl) / l).powi(2) * 0.62 } else { 0.0 };
            // how far the band stands out from its back at a height between its edges, 0 to 1: two rounded ridges and a valley
            let out = |t: f32| (0.5 - 0.5 * (t * 2.0 * std::f32::consts::TAU).cos()).powf(0.75);
            const STRIPS: usize = 12;
            let (y0, y1) = (0.45f32, 0.76f32);
            let uv = |z: f32, y: f32| [(z + hl) / step * 2.0 - 1.0, y];
            for &side in sides {
                let at = |z: f32, i: usize| {
                    let t = i as f32 / STRIPS as f32;
                    let pushed = dents.iter().filter(|_| side < 0.0).map(|d| d.1 * (-((z - d.0) / 0.25).powi(2)).exp()).fold(0.0, f32::max);
                    Vec3::new(side * (0.087 + 0.075 * out(t) * (1.0 - pushed * 6.0) - pushed), y0 + (y1 - y0) * t - dip(z), z)
                };
                for (inside, dx) in [(1.0f32, 0.0f32), (-1.0, -0.005 * side)] {
                    let mut last: Vec<u32> = vec![];
                    for (c, &z) in cuts.iter().enumerate() {
                        let row: Vec<u32> = (0..=STRIPS).map(|i| {
                            let v = at(z, i);
                            let up = at(z, (i + 1).min(STRIPS)) - at(z, i.saturating_sub(1));
                            let along = at((z + 0.05).min(hl), i) - at((z - 0.05).max(-hl), i);
                            let nn = along.cross(up).normalize_or(Vec3::X);
                            let nn = nn * (nn.x * side).signum() * inside;
                            k.m.vert_ex(v + Vec3::X * dx, nn, steel.col, 0.0, uv(z, y0 + (y1 - y0) * i as f32 / STRIPS as f32), steel.id, if inside > 0.0 { 1.0 } else { 0.7 }, 0, steel.layer + if inside > 0.0 { 0 } else { 8 })
                        }).collect();
                        if c > 0 {
                            for i in 0..STRIPS {
                                let q = [last[i], row[i], row[i + 1], last[i + 1]];
                                // (wound to face the way its normals point)
                                let v = q.map(|i| Vec3::from(k.m.vertices[i as usize].pos));
                                if (v[1] - v[0]).cross(v[2] - v[0]).x * side * inside > 0.0 { k.m.quad(q[0], q[1], q[2], q[3]) } else { k.m.quad(q[3], q[2], q[1], q[0]) }
                            }
                        }
                        last = row;
                    }
                }
            }
            for i in 0..n {
                let zp = -hl + step * (i as f32 + 0.5);
                let top = 0.74 - dip(zp);
                let mut slab = |lo: Vec3, hi: Vec3, m: &Mat| k.aabb(lo + Vec3::Z * zp, hi + Vec3::Z * zp, m);
                // the post: an I of 10 by 15 cm, thin as it is rolled
                let mid = if sides.len() == 2 { 0.0 } else { 0.095 };
                for x in [-0.05f32, 0.05] {
                    slab(Vec3::new(mid + x - 0.004, -0.4, -0.05), Vec3::new(mid + x + 0.004, top, 0.05), &post);
                }
                slab(Vec3::new(mid - 0.046, -0.4, -0.003), Vec3::new(mid + 0.046, top, 0.003), &post);
                for &side in sides {
                    let (a, b) = (side * 0.092, mid + side * 0.054);
                    if top > 0.5 {
                        slab(Vec3::new(a.min(b), top - 0.3, -0.05), Vec3::new(a.max(b), top + 0.015, 0.05), if p.seed % 2 == 0 { &post } else { &wood });
                    }
                }
            }
        }
        "concrete" => {
            // the "New Jersey" profile
            let half = [(0.3, -0.25), (0.3, 0.08), (0.19, 0.33), (0.115, 0.92)];
            let mut o: Vec<(f32, f32)> = half.iter().map(|(x, y)| (-x, *y)).collect();
            o.extend(half.iter().rev());
            let n = (l / 4.0).round().max(1.0) as u32;
            for i in 0..n {
                let (z0, z1) = (-hl + l * i as f32 / n as f32 + 0.012, -hl + l * (i + 1) as f32 / n as f32 - 0.012);
                extrude(&mut k, &o, [z0, z1], [0.0, 0.0], &concrete);
                for (z, s) in [(z0, -1.0), (z1, 1.0)] {
                    for (a, b) in half.windows(2).map(|w| (w[0], w[1])) {
                        k.quad_uv([Vec3::new(-a.0, a.1, z), Vec3::new(a.0, a.1, z), Vec3::new(b.0, b.1, z), Vec3::new(-b.0, b.1, z)], [[-a.0, a.1], [a.0, a.1], [b.0, b.1], [-b.0, b.1]], Vec3::Z * s, &concrete, [0.7; 4]);
                    }
                }
            }
        }
        "stone_wall" => {
            // rubble with a cope, some of it down where it is old
            let n = (l / 2.0).round().max(1.0) as u32;
            for i in 0..n {
                let (z0, z1) = (-hl + l * i as f32 / n as f32, -hl + l * (i + 1) as f32 / n as f32);
                let fallen = if p.wear >= 2 && h01(i, 1) < 0.3 { 0.45 } else { 0.03 * h01(i, 2) };
                let top = 0.82 - fallen;
                k.aabb(Vec3::new(-0.23, -0.5, z0), Vec3::new(0.23, top, z1), &stone);
                if fallen < 0.1 {
                    for q in 0..4 {
                        let (a, b) = (z0 + (z1 - z0) * q as f32 / 4.0 + 0.015, z0 + (z1 - z0) * (q + 1) as f32 / 4.0 - 0.015);
                        k.aabb(Vec3::new(-0.27, top, a), Vec3::new(0.27, top + 0.13 + 0.07 * h01(i * 4 + q, 4), b), &stone);
                    }
                } else {
                    for q in 0..3 {
                        let c = Vec3::new(-0.28 + 0.56 * h01(i * 3 + q, 5), top + 0.05, z0 + (z1 - z0) * h01(i * 3 + q, 6));
                        let a = h01(i * 3 + q, 7) * 3.0;
                        k.obox(c, [Vec3::new(a.cos(), 0.0, a.sin()), Vec3::Y, Vec3::new(-a.sin(), 0.0, a.cos())], Vec3::new(0.14, 0.09, 0.1), &stone);
                    }
                }
            }
        }
        "timber" => {
            let n = (l / 2.0).round().max(1.0) as u32;
            for i in 0..n {
                let (z0, z1) = (-hl + l * i as f32 / n as f32, -hl + l * (i + 1) as f32 / n as f32);
                let zp = (z0 + z1) * 0.5;
                k.aabb(Vec3::new(-0.02, -0.5, zp - 0.09), Vec3::new(0.16, 0.8 + 0.04 * h01(i, 1), zp + 0.09), &wood);
                if !(p.wear >= 2 && h01(i, 2) < 0.25) {
                    let sag = if p.wear >= 2 { 0.16 * h01(i, 3) } else { 0.0 };
                    let mut m = wood;
                    m.col *= 0.92 + 0.16 * h01(i, 4);
                    k.beam(Vec3::new(-0.09, 0.6, z0 + 0.01), Vec3::new(-0.09, 0.6 - sag, z1 - 0.01), Vec3::X, 0.24, 0.13, &m);
                }
            }
        }
        "stones" => {
            // upright stones, whitewashed where someone looks after them
            let white = if p.wear == 0 { Mat::new(kit::M_PLASTER, [0.86, 0.85, 0.8]) } else { stone };
            let n = (l / 2.0).round().max(1.0) as u32;
            for i in 0..n {
                if p.wear >= 2 && h01(i, 1) < 0.25 {
                    continue;
                }
                let z = -hl + l * (i as f32 + 0.5) / n as f32;
                let lean = if p.wear >= 1 { 0.18 * (h01(i, 2) - 0.5) } else { 0.0 };
                let up = Vec3::new(lean, 1.0, lean * 0.5).normalize();
                let ax = Vec3::X.reject_from(up).normalize();
                k.obox(Vec3::new(0.0, 0.18, z), [ax, up, ax.cross(up)], Vec3::new(0.13, 0.52 + 0.05 * h01(i, 3), 0.2), &white);
            }
        }
        "glass" => {
            let base = Mat::new(kit::M_CONCRETE, [0.75, 0.76, 0.78]);
            k.aabb(Vec3::new(-0.15, -0.4, -hl), Vec3::new(0.15, 0.35, hl), &base);
            let pane = Mat::new(kit::M_GLASS, [0.75, 0.88, 0.92]).layer(255);
            k.aabb(Vec3::new(-0.015, 0.35, -hl + 0.02), Vec3::new(0.015, 1.3, hl - 0.02), &pane);
            k.aabb(Vec3::new(-0.05, 1.28, -hl), Vec3::new(0.05, 1.36, hl), &Mat::new(kit::M_METAL, [0.8, 0.81, 0.83]));
        }
        "hedge" => {
            let green = Mat::new(kit::M_HEDGE, [0.2, 0.3, 0.12]);
            let n = (l / 2.0).round().max(1.0) as u32;
            for i in 0..n {
                let (z0, z1) = (-hl + l * i as f32 / n as f32 - 0.08, -hl + l * (i + 1) as f32 / n as f32 + 0.08);
                let (t, w) = (1.35 + 0.3 * h01(i, 1), 0.45 + 0.13 * h01(i, 2));
                let mut m = green;
                m.col *= 0.85 + 0.3 * h01(i, 3);
                k.aabb(Vec3::new(-w, -0.4, z0.max(-hl)), Vec3::new(w, t, z1.min(hl)), &m);
                k.aabb(Vec3::new(-w * 0.7, t, z0.max(-hl)), Vec3::new(w * 0.7, t + 0.13, z1.min(hl)), &m);
            }
        }
        "post" => {
            k.prism(Vec3::ZERO, 0.055, -0.3, 0.72, 6, &paint([0.9, 0.9, 0.88]), false);
            k.prism(Vec3::ZERO, 0.056, 0.72, 0.9, 6, &paint([0.06, 0.06, 0.06]), false);
            k.prism(Vec3::ZERO, 0.055, 0.9, 1.0, 6, &paint([0.9, 0.9, 0.88]), true);
            for s in [-1.0, 1.0] {
                k.aabb(Vec3::new(-0.025, 0.76, s * 0.058 - 0.004), Vec3::new(0.025, 0.86, s * 0.058 + 0.004), &paint(if s < 0.0 { [0.9, 0.35, 0.05] } else { [0.95, 0.95, 0.95] }));
            }
        }
        "chevron" => {
            for x in [-0.22, 0.22] {
                k.prism(Vec3::new(x, 0.0, 0.0), 0.03, -0.2, 1.8, 6, &grey, true);
            }
            let (black, yellow) = (paint([0.03, 0.03, 0.03]), paint([0.95, 0.72, 0.05]));
            k.aabb(Vec3::new(-0.34, 1.05, -0.05), Vec3::new(0.34, 1.85, -0.03), &yellow);
            // the point is towards +x, the inside of the bend, seen from either side
            for z in [-0.053f32, -0.027] {
                let n = Vec3::Z * if z < -0.04 { -1.0 } else { 1.0 };
                for s in [-1.0f32, 1.0] {
                    let q = [Vec3::new(-0.24, 1.45 + s * 0.36, z), Vec3::new(0.02, 1.45 + s * 0.36, z), Vec3::new(0.28, 1.45, z), Vec3::new(0.02, 1.45, z)];
                    k.quad_uv(q, [[0.0; 2]; 4], n, &black, [1.0; 4]);
                }
            }
        }
        "speed" | "stop" | "yield" => {
            k.prism(Vec3::ZERO, 0.035, -0.2, 2.2, 8, &grey, true);
            let c = Vec3::new(0.0, 2.4, -0.045);
            let disc = |k: &mut Kb, r: f32, n: usize, rot: f32, z: f32, m: &Mat| {
                for i in 0..n {
                    let at = |i: usize| {
                        let a = rot + i as f32 / n as f32 * std::f32::consts::TAU;
                        c + Vec3::new(a.cos() * r, a.sin() * r, z)
                    };
                    k.tri_uv([c + Vec3::Z * z, at(i), at(i + 1)], [[0.0; 2]; 3], Vec3::Z * if z > 0.0 { 1.0 } else { -1.0 }, m);
                }
            };
            let (red, white, ink) = (paint([0.72, 0.03, 0.03]), paint([0.93, 0.93, 0.92]), paint([0.04, 0.04, 0.04]));
            let tau = std::f32::consts::TAU;
            match p.kind.as_str() {
                "speed" if p.colour == "white" => {
                    k.aabb(c - Vec3::new(0.33, 0.42, 0.0), c + Vec3::new(0.33, 0.42, 0.015), &white);
                    write(&mut k, "SPEED", c + Vec3::new(0.0, 0.26, -0.004), 0.1, &ink);
                    write(&mut k, "LIMIT", c + Vec3::new(0.0, 0.11, -0.004), 0.1, &ink);
                    write(&mut k, &p.value.to_string(), c + Vec3::new(0.0, -0.32, -0.004), 0.3, &ink);
                }
                "speed" => {
                    disc(&mut k, 0.38, 28, 0.0, 0.012, &grey);
                    disc(&mut k, 0.38, 28, 0.0, -0.002, &red);
                    disc(&mut k, 0.3, 28, 0.0, -0.005, &white);
                    let h = if p.value >= 100 { 0.2 } else { 0.28 };
                    write(&mut k, &p.value.to_string(), c + Vec3::new(0.0, -h * 0.5, -0.008), h, &ink);
                }
                "stop" => {
                    disc(&mut k, 0.45, 8, tau / 16.0, 0.012, &grey);
                    disc(&mut k, 0.45, 8, tau / 16.0, -0.002, &white);
                    disc(&mut k, 0.42, 8, tau / 16.0, -0.005, &red);
                    write(&mut k, "STOP", c + Vec3::new(0.0, -0.13, -0.008), 0.26, &white);
                }
                _ => {
                    disc(&mut k, 0.5, 3, -tau / 4.0, 0.012, &grey);
                    disc(&mut k, 0.5, 3, -tau / 4.0, -0.002, &red);
                    disc(&mut k, 0.32, 3, -tau / 4.0, -0.005, &white);
                }
            }
        }
        "direction" | "place" => {
            let (w, h, foot) = board(p);
            let x = if p.value > 0 { p.value as f32 * 0.01 } else { LETTER };
            let (back, ink) = match p.colour.as_str() {
                "blue" => ([0.02, 0.16, 0.5], [0.95, 0.95, 0.95]),
                "brown" => ([0.3, 0.19, 0.1], [0.93, 0.9, 0.8]),
                "white" => ([0.93, 0.93, 0.91], [0.05, 0.05, 0.05]),
                "timber" => ([0.4, 0.31, 0.22], [0.1, 0.07, 0.05]),
                _ => ([0.0, 0.27, 0.14], [0.95, 0.95, 0.95]),
            };
            let (back, ink) = (if p.colour == "timber" { Mat::new(kit::M_WOOD, back) } else { paint(back) }, paint(ink));
            let leg = if p.colour == "timber" { wood } else { grey };
            for s in [-1.0f32, 1.0] {
                k.aabb(Vec3::new(s * w * 0.32 - 0.05, -0.3, -0.02), Vec3::new(s * w * 0.32 + 0.05, foot + h - 0.08, 0.08), &leg);
            }
            k.aabb(Vec3::new(-w * 0.5, foot, -0.045), Vec3::new(w * 0.5, foot + h, -0.02), &back);
            // a border as wide as a stroke
            let b = x * 0.12;
            for (a, c) in [([-w * 0.5 + b, foot + b], [w * 0.5 - b, foot + b * 2.0]), ([-w * 0.5 + b, foot + h - b * 2.0], [w * 0.5 - b, foot + h - b]), ([-w * 0.5 + b, foot + b], [-w * 0.5 + b * 2.0, foot + h - b]), ([w * 0.5 - b * 2.0, foot + b], [w * 0.5 - b, foot + h - b])] {
                k.quad_uv([Vec3::new(a[0], a[1], -0.048), Vec3::new(c[0], a[1], -0.048), Vec3::new(c[0], c[1], -0.048), Vec3::new(a[0], c[1], -0.048)], [[0.0; 2]; 4], -Vec3::Z, &ink, [1.0; 4]);
            }
            for (i, t) in p.text.iter().enumerate() {
                write(&mut k, t, Vec3::new(0.0, foot + h - (i as f32 + 1.0) * x * 1.75 + x * 0.35, -0.05), x, &ink);
            }
        }
        "pole" | "telegraph" => {
            let tall = if p.kind == "pole" { 9.6 } else { 7.2 };
            let post = Mat::new(kit::M_WOOD, [0.33, 0.27, 0.21]);
            k.prism(Vec3::ZERO, 0.15, -0.6, tall * 0.5, 9, &post, false);
            k.prism(Vec3::ZERO, 0.12, tall * 0.5, tall, 9, &post, true);
            let glass = paint([0.25, 0.35, 0.32]);
            let arms: &[(f32, f32)] = if p.kind == "pole" { &[(9.2, 1.1)] } else { &[(6.9, 0.7), (6.4, 0.7)] };
            for (y, w) in arms {
                k.aabb(Vec3::new(-w, y - 0.06, -0.17), Vec3::new(*w, y + 0.06, -0.06), &post);
                for x in [-w + 0.08, 0.35, w - 0.08] {
                    k.prism(Vec3::new(x, 0.0, -0.115), 0.045, y + 0.06, y + 0.22, 6, &glass, true);
                }
            }
            if p.kind == "pole" && p.seed % 4 == 1 {
                // a transformer
                k.prism(Vec3::new(0.0, 0.0, 0.3), 0.24, 7.2, 8.1, 10, &grey, true);
            }
        }
        "wires" => {
            // three wires sagging one unit over a span of one unit: the entity's size stretches them
            let m = paint([0.06, 0.06, 0.06]);
            let seg = 8;
            for x in [-1.02f32, 0.35, 1.02] {
                for i in 0..seg {
                    let f = |i: i32| {
                        let z = i as f32 / seg as f32 - 0.5;
                        Vec3::new(x, 4.0 * z * z, z)
                    };
                    let (a, b) = (f(i), f(i + 1));
                    let (u, v) = (Vec3::Y * 0.014, Vec3::X * 0.01);
                    k.quad_uv([a - u, b - u, b + u, a + u], [[0.0; 2]; 4], Vec3::X, &m, [1.0; 4]);
                    k.quad_uv([a - u, b - u, b + u, a + u], [[0.0; 2]; 4], -Vec3::X, &m, [1.0; 4]);
                    k.quad_uv([a - v, b - v, b + v, a + v], [[0.0; 2]; 4], -Vec3::Y, &m, [1.0; 4]);
                }
            }
        }
        "milestone" => {
            let s = Mat::new(kit::M_STONE, [0.7, 0.67, 0.6]).layer(2);
            if p.colour == "roman" {
                k.aabb(Vec3::new(-0.36, -0.3, -0.36), Vec3::new(0.36, 0.35, 0.36), &s);
                k.prism(Vec3::ZERO, 0.27, 0.35, 2.05, 14, &s, true);
            } else {
                k.aabb(Vec3::new(-0.26, -0.3, -0.14), Vec3::new(0.26, 0.85, 0.14), &s);
                k.prism(Vec3::new(0.0, 0.0, 0.0), 0.14, 0.85, 0.92, 10, &s, true);
            }
            write(&mut k, &roman(p.value.max(1)), Vec3::new(0.0, if p.colour == "roman" { 1.4 } else { 0.45 }, if p.colour == "roman" { -0.275 } else { -0.145 }), if p.colour == "roman" { 0.13 } else { 0.17 }, &paint([0.12, 0.1, 0.08]));
        }
        _ => {
            for i in 0..9 {
                let r = 0.42 * (1.0 - i as f32 / 10.0);
                let a = i as f32 * 2.4;
                k.obox(Vec3::new(a.cos() * r * 0.6, 0.05 + i as f32 * 0.075, a.sin() * r * 0.6), [Vec3::new(a.cos(), 0.0, a.sin()), Vec3::Y, Vec3::new(-a.sin(), 0.0, a.cos())], Vec3::new(0.2, 0.07, 0.15), &stone);
            }
        }
    }
    (k.m, sz, cy)
}

fn roman(mut n: u32) -> String {
    let mut s = String::new();
    for (v, t) in [(100, "C"), (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"), (5, "V"), (4, "IV"), (1, "I")] {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    s
}

/// Strokes of a letter on a grid 4 wide and 6 high ("xy" pairs, strokes parted by spaces).
fn glyph(c: char) -> &'static str {
    match c.to_ascii_uppercase() {
        'A' => "00143046 1131",
        'B' => "0006263544332203 23324231302000 0333",
        'C' => "4536160501103041",
        'D' => "00062645413000",
        'E' => "46060040 0333",
        'F' => "460600 0333",
        'G' => "45361605011030414323",
        'H' => "0600 4640 0343",
        'I' => "2620",
        'J' => "4641301001",
        'K' => "0600 460240",
        'L' => "060040",
        'M' => "0006234640",
        'N' => "00064046",
        'O' | '0' => "160501103041453616",
        'P' => "00063645443303",
        'Q' => "160501103041453616 2240",
        'R' => "00063645443303 2340",
        'S' => "453616050413334241301001",
        'T' => "0646 2620",
        'U' => "060110304146",
        'V' => "062046",
        'W' => "0610233046",
        'X' => "0640 0046",
        'Y' => "062346 2320",
        'Z' => "06460040",
        '1' => "152620 1030",
        '2' => "05163645440040",
        '3' => "05163645443342413010 1001 3313",
        '4' => "30360242",
        '5' => "460603334241301001",
        '6' => "453616050110304142331302",
        '7' => "064610",
        '8' => "13334445361605041302011030414233",
        '9' => "011030414536160504133344",
        '-' => "1333",
        '.' => "2021",
        '\'' => "2625",
        '<' => "4303 2503 2103",
        '>' => "0343 2543 2143",
        '^' => "2026 0426 4426",
        _ => "",
    }
}

fn text_width(t: &str) -> f32 {
    // in letter heights
    t.chars().map(|c| match c { 'I' | 'i' | '1' | '.' | '\'' => 0.55, ' ' => 0.5, 'M' | 'W' | 'm' | 'w' => 0.98, _ => 0.86 }).sum()
}

/// Write a line centred on `at`, letters `h` high with their foot there, read from the -z side.
fn write(k: &mut Kb, t: &str, at: Vec3, h: f32, m: &Mat) {
    let mut x = -text_width(t) * h * 0.5;
    let half = h * 0.075;
    for c in t.chars() {
        let w = text_width(&c.to_string()) * h;
        let sx = if matches!(c, 'M' | 'W' | 'm' | 'w') { 0.68 } else { 0.56 } * h / 4.0;
        let x0 = x + w * 0.5 - 2.0 * sx;
        for s in glyph(c).split(' ') {
            let d: Vec<f32> = s.bytes().map(|b| (b - b'0') as f32).collect();
            let pts: Vec<Vec2> = d.chunks_exact(2).map(|p| Vec2::new(x0 + p[0] * sx, p[1] * h / 6.0)).collect();
            for q in pts.windows(2) {
                let t = (q[1] - q[0]).normalize_or(Vec2::X);
                let n = Vec2::new(-t.y, t.x) * half;
                // ends run on by half a stroke so that corners close
                let (a, b) = (q[0] - t * half * 0.8, q[1] + t * half * 0.8);
                // the reader's right is -x
                let v = |p: Vec2| at + Vec3::new(-p.x, p.y, 0.0);
                k.quad_uv([v(a - n), v(b - n), v(b + n), v(a + n)], [[0.0; 2]; 4], -Vec3::Z, m, [1.0; 4]);
            }
        }
        x += w;
    }
}
