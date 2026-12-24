//! What is drawn of the built-in cars: panels, glass, lamps and wheels modelled round the frame (frame.rs) from the
//! car's shape in numbers ([`Look`]), each vertex bound to three of its nodes.

use super::frame::*;
use super::{Look, Spec, WHITE};
use crate::treegen::{pack_snorm, Mesh, Vertex};
use crate::vehicle::def::VehicleDef;
use crate::vehicle::flex::{self, DamageLook, Visual};
use crate::vehicle::lights::*;
use crate::vehicle::materials::{M_VEH, M_VEH_LAMP, M_VEH_METAL};
use glam::{DVec2, DVec3, Vec3};
use std::f64::consts::{FRAC_PI_2, PI, TAU};

#[derive(Clone, Copy)]
struct Mat {
    col: [f32; 4],
    id: u32,
    layer: u32,
}

const fn veh(c: [f32; 3], rough: u32) -> Mat {
    Mat { col: [c[0], c[1], c[2], 0.0], id: M_VEH, layer: rough }
}

/// The paint: white here, coloured by [`painted`] or by the instance.
const PAINT: Mat = Mat { col: WHITE, id: M_VEH, layer: 38 };
/// Opaque: there is no interior behind it to look at.
const GLASS: Mat = veh([0.022, 0.027, 0.031], 10);
const TRIM: Mat = veh([0.02, 0.02, 0.022], 130);
const GAP: Mat = veh([0.006, 0.006, 0.007], 220);
const UNDER: Mat = veh([0.018, 0.018, 0.019], 235);
/// The stripe along a bus.
const BAND: Mat = veh([0.75, 0.74, 0.7], 60);
const PLATE: Mat = veh([0.62, 0.62, 0.58], 120);
const RUBBER: Mat = veh([0.022, 0.022, 0.023], 215);
const CAST: Mat = veh([0.16, 0.16, 0.165], 140);
const CHROME: Mat = Mat { col: [0.62, 0.63, 0.65, 0.0], id: M_VEH_METAL, layer: 50 };
const RIM: Mat = Mat { col: [0.6, 0.61, 0.63, 0.0], id: M_VEH_METAL, layer: 80 };

const fn lamp(c: [f32; 3], f: u32) -> Mat {
    Mat { col: [c[0], c[1], c[2], 0.0], id: M_VEH_LAMP, layer: f }
}

fn rgba(c: [f32; 4]) -> u32 {
    c.iter().enumerate().fold(0, |a, (i, x)| a | (((x.clamp(0.0, 1.0) * 255.0).round() as u32) << (8 * i)))
}

impl Mat {
    fn flags(&self) -> u32 {
        self.id | (230 << 8) | (self.layer << 20)
    }
}

/// A piece being modelled: its vertices are bound to nodes of the groups in `on`.
#[derive(Default)]
struct Piece {
    name: String,
    on: Vec<&'static str>,
    pos: Vec<DVec3>,
    nor: Vec<DVec3>,
    mat: Vec<Mat>,
    idx: Vec<u32>,
    damage: Vec<DamageLook>,
}

impl Piece {
    fn new(name: &str, on: &[&'static str]) -> Piece {
        Piece { name: name.into(), on: on.to_vec(), ..Default::default() }
    }
    fn vert(&mut self, p: DVec3, n: DVec3, m: Mat) -> u32 {
        self.pos.push(p);
        self.nor.push(n.normalize_or(DVec3::Z));
        self.mat.push(m);
        self.pos.len() as u32 - 1
    }
    /// A sheet over (u, v) in 0..1, its columns at `us` and rows at `vs`, facing `out` at its middle and lifted
    /// `lift` metres off the surface.
    fn sheet_at(&mut self, us: &[f64], vs: &[f64], out: DVec3, lift: f64, m: Mat, f: impl Fn(f64, f64) -> DVec3) {
        let d = |a: DVec3, b: DVec3| (b - a).normalize_or_zero();
        const E: f64 = 1e-3;
        let normal = |u: f64, v: f64| d(f(u - E, v), f(u + E, v)).cross(d(f(u, v - E), f(u, v + E))).normalize_or_zero();
        self.sheet_with(us, vs, out, lift, m, &f, normal)
    }
    #[allow(clippy::too_many_arguments)]
    fn sheet_with(&mut self, us: &[f64], vs: &[f64], out: DVec3, lift: f64, m: Mat, f: impl Fn(f64, f64) -> DVec3, normal: impl Fn(f64, f64) -> DVec3) {
        let (cu, cv) = ((us[0] + us[us.len() - 1]) * 0.5, (vs[0] + vs[vs.len() - 1]) * 0.5);
        let flip = normal(cu, cv).dot(out) < 0.0;
        let first = self.pos.len() as u32;
        for &v in vs {
            for &u in us {
                let n = if flip { -normal(u, v) } else { normal(u, v) };
                self.vert(f(u, v) + n * lift, n, m);
            }
        }
        let w = us.len() as u32;
        for j in 0..vs.len() as u32 - 1 {
            for i in 0..w - 1 {
                let q = [first + j * w + i, first + j * w + i + 1, first + (j + 1) * w + i + 1, first + (j + 1) * w + i];
                let q = if flip { [q[0], q[3], q[2], q[1]] } else { q };
                self.idx.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
            }
        }
    }
    fn sheet(&mut self, n: (usize, usize), out: DVec3, m: Mat, f: impl Fn(f64, f64) -> DVec3) {
        self.sheet_at(&steps(0.0, 1.0, n.0), &steps(0.0, 1.0, n.1), out, 0.0, m, f)
    }
    /// A small box (engine, mirror) with its corners at `lo` and `hi`.
    fn block(&mut self, lo: DVec3, hi: DVec3, m: Mat) {
        for ax in 0..3 {
            for s in [0.0, 1.0] {
                let mut n = DVec3::ZERO;
                n[ax] = s * 2.0 - 1.0;
                self.sheet((1, 1), n, m, |u, v| {
                    let mut t = DVec3::splat(s);
                    t[(ax + 1) % 3] = u;
                    t[(ax + 2) % 3] = v;
                    lo + (hi - lo) * t
                });
            }
        }
    }
    /// The vertices added since `from` look like `to` once the group has fired.
    fn breaks(&mut self, group: &str, from: usize, to: impl Fn(usize) -> Mat) {
        let r = from..self.pos.len();
        let other = r.clone().map(|i| to(i)).map(|m| (rgba(m.col), m.flags())).collect();
        self.damage.push(DamageLook::new(group, r, other));
    }
}

fn steps(a: f64, b: f64, n: usize) -> Vec<f64> {
    (0..=n).map(|i| a + (b - a) * i as f64 / n as f64).collect()
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

/// The side's lower edge is cut out round the wheels with this much room.
const ARCH: f64 = 0.055;
/// How far the body's top edge is drawn in from its widest line.
const INSET: f64 = 0.06;

impl Look {
    /// The bonnet, roof and boot are higher in the middle.
    fn crown(&self, x: f64) -> f64 {
        0.035 * (1.0 - (x / self.hw).powi(2))
    }
    /// Outward, seen from above, at a point of the outline.
    fn out(&self, x: f64, y: f64) -> DVec3 {
        let (p, q) = self.corner;
        let gx = q * (x / self.hw).abs().powf(q - 1.0) / self.hw * x.signum();
        let gy = p * (y / self.hl).abs().powf(p - 1.0) / self.hl * y.signum();
        DVec3::new(gx, gy, 0.0).normalize_or(DVec3::Y * y.signum())
    }
    /// The body's flank at a point of the outline, `z` up: tucked in at the sill, with a waistline, drawn in on top.
    fn flank(&self, x: f64, y: f64, z: f64) -> DVec3 {
        let h = (z - self.floor) / (self.shoulder(y) + self.crown(x) - self.floor);
        let low = ((0.35 - h) / 0.35).max(0.0).powi(2) * 0.05;
        let top = ((h - 0.7) / 0.3).max(0.0).powi(2) * INSET;
        let line = 0.012 * (1.0 - ((h - 0.62) / 0.12).abs()).max(0.0);
        DVec3::new(x, y, z) - self.out(x, y) * (low + top - line)
    }
    /// Front or rear face: `x` across, `h` 0 at the underside to 1 at the top edge.
    fn face(&self, end: f64, x: f64, h: f64) -> DVec3 {
        let y = self.end_y(x, end);
        self.flank(x, y, mix(self.floor, self.shoulder(y) + self.crown(x), h))
    }
    /// The side at `y`, `h` 0 at `lo` to 1 at the top edge.
    fn side(&self, s: f64, y: f64, h: f64, lo: f64) -> DVec3 {
        let x = s * self.half_width(y);
        // (the waistline runs level over the arches)
        let top = self.shoulder(y) + self.crown(x);
        let waist = mix(self.floor, top, 0.62);
        self.flank(x, y, if h < 0.62 { mix(lo, waist, h / 0.62) } else { mix(self.floor, top, h) })
    }
    /// A stretch of the side, its lower edge at `lo`.
    #[allow(clippy::too_many_arguments)]
    fn side_sheet(&self, p: &mut Piece, s: f64, ys: &[f64], hs: &[f64], lift: f64, m: Mat, lo: impl Fn(f64) -> f64) {
        let normal = |y: f64, h: f64| {
            let z = self.side(s, y, h, lo(y)).z;
            let at = |y: f64, z: f64| self.flank(s * self.half_width(y), y, z);
            (at(y + 1e-3, z) - at(y - 1e-3, z)).cross(at(y, z + 1e-3) - at(y, z - 1e-3)).normalize_or_zero()
        };
        p.sheet_with(ys, hs, DVec3::X * s, lift, m, |y, h| self.side(s, y, h, lo(y)), normal)
    }
    fn arch(&self, r: f64, y: f64) -> f64 {
        let ra = r + ARCH;
        for a in [self.axle_f, self.axle_r] {
            let d = (y - a).abs();
            if d < ra {
                return r + (ra * ra - d * d).sqrt();
            }
        }
        self.floor
    }
    /// The upper body at (x, y).
    fn deck_at(&self, x: f64, y: f64) -> DVec3 {
        DVec3::new(x, y, self.shoulder(y) + self.crown(x))
    }
    fn xt(&self) -> f64 {
        self.hw - self.tumble
    }
    /// The glasshouse: the screens (`end` -1 or 1, u -1..1 across) and the sides (u 0..1 from front to back), v up.
    fn screen(&self, end: f64, u: f64, v: f64) -> DVec3 {
        let (y0, y1, bow) = if end < 0.0 { (self.cowl, self.roof_f, -0.09) } else { (self.tail, self.roof_r, 0.05) };
        let round = 1.0 - u * u;
        let xb = self.half_width(y0) - 0.08;
        let x = u * (mix(xb, self.xt(), v) + 0.12 * v * (1.0 - v));
        let z0 = self.shoulder(y0) + self.crown(u * xb) - 0.01;
        let z1 = self.top - 0.045 * u * u - 0.01;
        DVec3::new(x, mix(y0, y1, v) + bow * round * mix(1.0, 0.65, v), mix(z0, z1, v))
    }
    fn window(&self, s: f64, u: f64, v: f64) -> DVec3 {
        let yb = mix(self.cowl, self.tail, u);
        let y = mix(yb, mix(self.roof_f, self.roof_r, u), v);
        let xb = self.half_width(yb) - 0.08;
        let x = s * (mix(xb, self.xt(), v) + 0.12 * v * (1.0 - v));
        let z0 = self.shoulder(yb) + self.crown(xb) - 0.01;
        DVec3::new(x, y, mix(z0, self.top - 0.055, v))
    }
    /// The side's strip between two places along it, `t` 0..1 from one to the other. Edges marked upright stand like a
    /// door's edge, the others lean with the screens.
    fn pane(&self, s: f64, a: (f64, bool), b: (f64, bool), t: f64, v: f64) -> DVec3 {
        let edge = |(u, upright): (f64, bool)| {
            if !upright {
                return u;
            }
            let y = mix(self.cowl, self.tail, u);
            let at = (y - mix(self.cowl, self.roof_f, v)) / mix(self.tail - self.cowl, self.roof_r - self.roof_f, v);
            mix(u, at, 0.85)
        };
        self.window(s, mix(edge(a), edge(b), t), v)
    }
    fn roof(&self, u: f64, v: f64) -> DVec3 {
        let round = 1.0 - u * u;
        DVec3::new(u * self.xt(), mix(self.roof_f - 0.0585 * round, self.roof_r + 0.0325 * round, v), self.top - 0.045 * u * u - 0.01 * (2.0 * v - 1.0).powi(2))
    }
    /// Where the faces end and the sides begin.
    fn corner_x(&self) -> f64 {
        self.hw * 0.74
    }
    /// The columns of the side between two places, closer at the arches and the corners.
    fn columns(&self, r: f64, from: f64, to: f64, n_arch: usize, n: usize) -> Vec<f64> {
        let mut ys = vec![from, to];
        let ra = r + ARCH;
        for a in [self.axle_f, self.axle_r] {
            ys.extend((0..=n_arch).map(|i| a - ra * 0.9999 * (PI * i as f64 / n_arch as f64).cos()));
            ys.extend([a - ra - 1e-3, a + ra + 1e-3]);
        }
        ys.extend(steps(self.axle_f + ra, self.axle_r - ra, n));
        for (e, a) in [(-1.0, self.axle_f - ra), (1.0, self.axle_r + ra)] {
            let c = self.end_y(self.corner_x(), e);
            ys.extend((1..n / 2 + 1).map(|i| mix(c, a, (i as f64 / (n / 2 + 1) as f64).powf(1.6))));
        }
        ys.retain(|y| (from..=to).contains(y));
        ys.sort_by(f64::total_cmp);
        ys.dedup_by(|a, b| (*a - *b).abs() < 5e-4);
        ys
    }
}

/// How high the bumper reaches on the front and rear face.
const BUMPER_H: [f64; 2] = [0.6, 0.54];
const HEAD: [f32; 3] = [0.8, 0.82, 0.8];
const AMBER: [f32; 3] = [0.85, 0.36, 0.03];
const RED: [f32; 3] = [0.42, 0.012, 0.01];
const DEAD: Mat = veh([0.03, 0.03, 0.032], 190);

/// Lens areas of a corner on the front or rear face: (from, to) as shares of the half width, height range, function.
fn lenses(end: f64, van: bool) -> Vec<((f64, f64), (f64, f64), Mat, bool)> {
    if end < 0.0 {
        vec![((0.54, 0.8), (0.67, 0.89), lamp(HEAD, F_LOWBEAM), false), ((0.8, 0.9), (0.68, 0.87), lamp(AMBER, 99), true)]
    } else if van {
        vec![((0.76, 0.9), (0.74, 0.9), lamp(RED, F_TAIL), false), ((0.76, 0.9), (0.66, 0.74), lamp(RED, F_BRAKE), false), ((0.76, 0.9), (0.6, 0.66), lamp(AMBER, 99), true), ((0.68, 0.76), (0.6, 0.66), lamp(HEAD, F_REVERSE), false)]
    } else {
        vec![((0.7, 0.92), (0.66, 0.88), lamp(RED, F_TAIL), false), ((0.5, 0.7), (0.72, 0.88), lamp(RED, F_BRAKE), false), ((0.5, 0.7), (0.66, 0.72), lamp(AMBER, 99), true), ((0.42, 0.5), (0.66, 0.88), lamp(HEAD, F_REVERSE), false)]
    }
}

/// Windscreen and rear window in their frames: half width, bottom, top (as shares).
const SCREEN: (f64, f64, f64) = (0.92, 0.05, 0.94);
const REAR: (f64, f64, f64) = (0.88, 0.08, 0.9);

/// The windows of a side: (from, to) along it.
fn windows(kind: &str) -> &'static [(f64, f64)] {
    match kind {
        "van" => &[(0.05, 0.285)],
        "bus" => &[(0.035, 0.19), (0.205, 0.325), (0.345, 0.5), (0.515, 0.67), (0.685, 0.84), (0.855, 0.97)],
        "hatch" => &[(0.07, 0.46), (0.49, 0.76), (0.79, 0.93)],
        _ => &[(0.07, 0.49), (0.52, 0.9)],
    }
}

pub fn near(d: &VehicleDef, l: &Look) -> Visual {
    let kind = d.config.as_str();
    let bus = kind == "bus";
    let van = kind == "van" || bus;
    let r = d.wheels[0].radius;
    let cx = l.corner_x();
    let ends = [(-1.0, BUMPER_F, BUMPER_H[0]), (1.0, BUMPER_R, BUMPER_H[1])];
    let arch_edge = [l.axle_f - r - ARCH - 1e-3, l.axle_r + r + ARCH + 1e-3];
    let mut pieces = vec![];

    // ---------------------------------------------------------------- body
    let mut b = Piece::new("body", &[SHELL]);
    let rows = [0.0, 0.12, 0.3, 0.5, 0.62, 0.72, 0.84, 0.94, 1.0];
    for s in [1.0, -1.0] {
        let ys = l.columns(r, arch_edge[0], arch_edge[1], 10, 8);
        l.side_sheet(&mut b, s, &ys, &rows, 0.0, PAINT, |y| l.arch(r, y));
        // wheel arches: a lining over the wheel and a wall behind it
        for a in [l.axle_f, l.axle_r] {
            let ra = r + ARCH;
            let xi = d.wheels[0].width * 0.5 + 0.1;
            let xi = d.nodes[d.wheels[0].node1].pos.x.abs() + 0.1 - xi;
            b.sheet((10, 1), -DVec3::Z, UNDER, |u, v| {
                let t = PI * u;
                let y = a - ra * t.cos();
                DVec3::new(s * mix(xi, l.half_width(y) - 0.004, v), y, r + ra * t.sin())
            });
            b.sheet((10, 1), DVec3::X * s, UNDER, |u, v| {
                let t = PI * u;
                DVec3::new(s * xi, a - ra * t.cos() * (0.02 + 0.98 * v), r - 0.05 + (ra * t.sin() + 0.05) * v)
            });
        }
        // the edge beside the bonnet, the ledge under the windows
        let xh = |v: f64| l.hw * l.hood_edge * mix(0.94, 1.0, v);
        b.sheet((2, 8), DVec3::Z, PAINT, |u, v| {
            let y = mix(l.end_y(xh(0.0), -1.0) + INSET, l.cowl + 0.05, v);
            let x = s * mix(xh(v), l.half_width(y) - INSET * 0.93, u);
            l.deck_at(x, y) - DVec3::Z * 0.012 * u.powi(3)
        });
        b.sheet((1, 12), DVec3::Z, PAINT, |u, v| {
            let y = mix(l.cowl, l.tail + 0.02, v);
            let x = s * mix(l.half_width(y) - 0.13, l.half_width(y) - INSET * 0.93, u);
            l.deck_at(x, y) - DVec3::Z * 0.004
        });
        // panel gaps: doors, and the sill
        let doors: &[f64] = match kind {
            "van" => &[0.06, 0.29, 0.62],
            "bus" => &[0.05, 0.2, 0.33],
            "hatch" => &[0.08, 0.475, 0.77],
            _ => &[0.08, 0.505, 0.82],
        };
        let at = |t: f64| mix(l.cowl, l.tail, t);
        for &t in doors {
            // (a rear door ends in the wheel arch)
            let y = at(t);
            let lo = l.arch(r, y).max(l.floor + 0.09);
            b.sheet_at(&[y - 0.004, y + 0.004], &steps(0.0, 0.985, 8), DVec3::X * s, 0.002, GAP, |y, h| l.side(s, y, h, lo));
        }
        let (d0, d1) = ((l.axle_f + r + ARCH).max(at(doors[0])), (l.axle_r - r - ARCH).min(at(doors[2])));
        b.sheet_at(&steps(d0, d1, 6), &[0.0, 1.0], DVec3::X * s, 0.002, GAP, |y, h| l.side(s, y, 0.112 + 0.01 * h, l.floor));
        // handles
        for &t in &doors[1..] {
            let y = at(t) - 0.17;
            b.sheet_at(&steps(y, y + 0.13, 2), &[0.76, 0.79], DVec3::X * s, 0.02, if van { TRIM } else { PAINT }, |y, h| l.side(s, y, h, l.floor));
            b.sheet_at(&[y - 0.01, y + 0.14], &[0.735, 0.76], DVec3::X * s, 0.003, GAP, |y, h| l.side(s, y, h, l.floor));
        }
        if bus {
            // the door people get in by, on the kerb's side, and the band along the side
            if s < 0.0 {
                b.sheet_at(&steps(at(0.21), at(0.32), 2), &steps(0.2, 0.96, 6), DVec3::X * s, 0.006, GLASS, |y, h| l.side(s, y, h, l.floor));
                b.sheet_at(&[at(0.265) - 0.012, at(0.265) + 0.012], &steps(0.14, 0.98, 6), DVec3::X * s, 0.012, TRIM, |y, h| l.side(s, y, h, l.floor));
            }
            b.sheet_at(&steps(at(0.34), l.axle_r - r - ARCH - 0.02, 5), &steps(0.5, 0.6, 1), DVec3::X * s, 0.004, BAND, |y, h| l.side(s, y, h, l.floor));
        }
        // mirrors
        let (y, z) = (l.cowl + if van { 0.2 } else { 0.24 }, l.belt + 0.09);
        let x = l.half_width(y) + 0.045;
        let (hx, hz) = if van { (0.07, 0.13) } else { (0.085, 0.06) };
        let c = DVec3::new(s * x, y, z + hz * 0.4);
        b.sheet((8, 6), -DVec3::Y, PAINT, |u, v| {
            let (a, e) = (TAU * u, FRAC_PI_2 * v);
            let sq = |t: f64| t.signum() * t.abs().powf(0.55);
            c + DVec3::new(sq(a.cos()) * hx * e.sin(), -0.07 * e.cos(), sq(a.sin()) * hz * e.sin())
        });
        b.sheet((1, 1), DVec3::Y, CHROME, |u, v| c + DVec3::new((u - 0.5) * hx * 1.8, 0.001, (v - 0.5) * hz * 1.8));
        b.block(c + DVec3::new(-s * 0.12 - 0.05, -0.02, -hz - 0.03), c + DVec3::new(-s * 0.12 + 0.05, 0.02, -hz + 0.01), TRIM);
    }
    for (end, _, hb) in ends {
        let y = DVec3::Y * end;
        // the face above the bumper, and what stands behind the bumper
        b.sheet_at(&steps(-cx, cx, 12), &[hb, hb + 0.02, 0.72, 0.84, 0.94, 1.0], y, 0.0, PAINT, |x, h| l.face(end, x, h));
        b.sheet_at(&steps(-cx, cx, 8), &[0.0, 0.3, hb + 0.03], y, -0.05, UNDER, |x, h| l.face(end, x, h));
        for s in [1.0, -1.0] {
            let (a, c) = if end < 0.0 { (l.end_y(cx, end), arch_edge[0]) } else { (arch_edge[1], l.end_y(cx, end)) };
            let ys = l.columns(r, a, c, 1, 8);
            b.sheet_at(&ys, &[hb, hb + 0.02, 0.72, 0.84, 0.94, 1.0], DVec3::X * s, 0.0, PAINT, |y, h| l.side(s, y, h, l.floor));
            b.sheet_at(&ys, &[0.0, 0.3, hb + 0.03], DVec3::X * s, -0.05, UNDER, |y, h| l.side(s, y, h, l.floor));
        }
    }
    // grille
    let gw = l.hw * 0.5;
    b.sheet_at(&steps(-gw, gw, 8), &[0.645, 0.885], -DVec3::Y, 0.004, GAP, |x, h| l.face(-1.0, x, h));
    for h in steps(0.67, 0.86, 3) {
        b.sheet_at(&steps(-gw, gw, 8), &[h - 0.008, h + 0.008], -DVec3::Y, 0.014, CHROME, |x, h| l.face(-1.0, x, h));
    }
    // boot, or the sill of the hatch
    b.sheet((10, 4), DVec3::Z, PAINT, |u, v| {
        let x = (u * 2.0 - 1.0) * (l.half_width(l.tail) - 0.1);
        let y0 = l.tail - 0.02;
        let p = l.deck_at(x, mix(y0, l.end_y(x, 1.0), v));
        DVec3::new(p.x, mix(y0, l.end_y(x, 1.0) - INSET * 0.95, v), p.z)
    });
    for s in [1.0, -1.0] {
        b.sheet((2, 5), DVec3::Z, PAINT, |u, v| {
            let x0 = l.half_width(l.tail) - 0.1;
            let y = mix(l.tail - 0.02, l.end_y(x0, 1.0) - INSET * 0.95, v);
            l.deck_at(s * mix(x0, (l.half_width(y) - INSET * 0.93).max(x0), u), y)
        });
    }
    let shut = l.half_width(l.tail) - 0.12;
    if van {
        b.sheet_at(&[-0.004, 0.004], &steps(BUMPER_H[1], 1.0, 4), DVec3::Y, 0.003, GAP, |x, h| l.face(1.0, x, h));
    } else {
        for s in [1.0, -1.0] {
            let x = s * l.hw * 0.505;
            b.sheet_at(&[x - 0.004, x + 0.004], &steps(BUMPER_H[1], 0.62, 1), DVec3::Y, 0.003, GAP, |x, h| l.face(1.0, x, h));
            if kind != "hatch" {
                b.sheet_at(&[s * shut - 0.004, s * shut + 0.004], &steps(0.05, 1.0, 4), DVec3::Z, 0.002, GAP, |x, v| l.deck_at(x, mix(l.tail, l.end_y(x, 1.0) - INSET, v)));
            }
        }
    }
    b.sheet_at(&steps(-0.26, 0.26, 2), &steps(0.62, 0.76, 2), DVec3::Y, 0.012, PLATE, |x, h| l.face(1.0, x, h));
    // underside, engine bay
    b.sheet((4, 16), -DVec3::Z, UNDER, |u, v| {
        let y = mix(-l.hl + 0.05, l.hl - 0.05, v);
        let w = if l.arch(r, y) > l.floor + 0.02 { l.hw * 0.62 } else { l.half_width(y) - 0.06 };
        DVec3::new((u * 2.0 - 1.0) * w, y, l.floor + 0.012)
    });
    let bay = l.cowl - 0.02;
    b.sheet((4, 3), DVec3::Z, UNDER, |u, v| DVec3::new((u * 2.0 - 1.0) * 0.62, mix(-l.hl + 0.25, bay, v), l.floor + 0.1));
    b.sheet((4, 1), -DVec3::Y, UNDER, |u, v| DVec3::new((u * 2.0 - 1.0) * (l.hw - 0.2), bay, mix(l.floor + 0.1, l.belt - 0.02, v)));
    b.sheet((4, 1), DVec3::Y, CAST, |u, v| DVec3::new((u * 2.0 - 1.0) * 0.5, -l.hl + 0.3, mix(l.floor + 0.12, l.nose - 0.06, v)));
    for s in [1.0, -1.0] {
        b.sheet((4, 1), -DVec3::X * s, UNDER, |u, v| {
            let y = mix(-l.hl + 0.25, bay, u);
            DVec3::new(s * mix(0.62, l.hw * l.hood_edge - 0.03, v), y, mix(l.floor + 0.1, l.shoulder(y) - 0.02, v))
        });
    }
    pieces.push(b);

    // ---------------------------------------------------------------- bonnet
    let mut h = Piece::new("bonnet", &[HOOD]);
    let hood = |u: f64, v: f64| {
        let x = (u * 2.0 - 1.0) * (l.hw * l.hood_edge * mix(0.94, 1.0, v) - 0.004);
        let y0 = l.end_y(x, -1.0);
        let p = l.deck_at(x, mix(y0, l.cowl + 0.02, v));
        DVec3::new(p.x, mix(y0 + INSET, l.cowl + 0.02, v), p.z)
    };
    h.sheet((12, 8), DVec3::Z, PAINT, hood);
    h.sheet_at(&steps(0.0, 1.0, 8), &steps(0.0, 1.0, 5), -DVec3::Z, 0.015, UNDER, hood);
    pieces.push(h);

    // ---------------------------------------------------------------- bumpers
    for (end, group, hb) in ends {
        let mut p = Piece::new(group, &[group]);
        let y = DVec3::Y * end;
        let rows = [0.0, 0.1, 0.22, 0.36, hb - 0.08, hb - 0.012];
        p.sheet_at(&steps(-cx, cx, 12), &rows, y, 0.012, PAINT, |x, h| l.face(end, x, h));
        for s in [1.0, -1.0] {
            let (a, c) = if end < 0.0 { (l.end_y(cx, end), arch_edge[0]) } else { (arch_edge[1], l.end_y(cx, end)) };
            p.sheet_at(&l.columns(r, a, c, 1, 8), &rows, DVec3::X * s, 0.012, PAINT, |y, h| l.side(s, y, h, l.floor));
        }
        // its upper edge, the opening or the diffuser below, a trim strip, the plate
        p.sheet((12, 1), DVec3::Z, PAINT, |u, v| {
            let x = (u * 2.0 - 1.0) * cx;
            l.face(end, x, hb - 0.012) + l.out(x, end * l.hl) * (0.012 - 0.06 * v)
        });
        let (w, h0, h1) = if end < 0.0 { (l.hw * 0.55, 0.1, 0.34) } else { (l.hw * 0.5, 0.0, 0.16) };
        p.sheet_at(&steps(-w, w, 12), &steps(h0, h1, 4), y, 0.02, GAP, |x, h| l.face(end, x, h));
        if end < 0.0 {
            p.sheet_at(&steps(-w, w, 8), &[0.2, 0.225], y, 0.028, TRIM, |x, h| l.face(end, x, h));
            p.sheet_at(&[-0.26, 0.0, 0.26], &[0.385, 0.52], y, 0.022, PLATE, |x, h| l.face(end, x, h));
            for s in [1.0, -1.0] {
                p.sheet_at(&[s * l.hw * 0.62, s * l.hw * 0.74], &steps(0.14, 0.28, 3), y, 0.024, CAST, |x, h| l.face(end, x, h));
            }
        } else if !van {
            for s in [1.0, -1.0] {
                p.sheet((8, 1), DVec3::new(0.0, 0.0, 1.0), CHROME, |u, v| {
                    let a = TAU * u;
                    let c = DVec3::new(s * l.hw * 0.42, l.end_y(0.0, 1.0) - 0.07 + 0.09 * v, l.floor + 0.035);
                    c + DVec3::new(a.cos(), 0.0, a.sin()) * 0.032
                });
            }
        }
        pieces.push(p);
    }

    // ---------------------------------------------------------------- roof and pillars
    let mut c = Piece::new("cabin", &[SHELL, ROOF]);
    c.sheet((8, 8), DVec3::Z, PAINT, |u, v| l.roof(u * 2.0 - 1.0, v));
    // (frames round the glass, and dark behind it: a bent frame does not show through a cracked pane)
    let ws = windows(kind);
    let (w0, w1) = (ws[0].0, ws[ws.len() - 1].1);
    for e in [-1.0, 1.0] {
        if van && !bus && e > 0.0 {
            c.sheet((8, 4), DVec3::Y, PAINT, |u, v| l.screen(e, u * 2.0 - 1.0, v));
        } else {
            let (w, v0, v1) = if e < 0.0 { SCREEN } else { REAR };
            for (us, vs) in [(steps(-1.0, 1.0, 8), [0.0, v0]), (steps(-1.0, 1.0, 8), [v1, 1.0])] {
                c.sheet_at(&us, &vs, DVec3::Y * e, 0.0, PAINT, |u, v| l.screen(e, u, v));
            }
            for s in [1.0, -1.0] {
                c.sheet_at(&[s * w, s], &steps(v0, v1, 4), DVec3::Y * e, 0.0, PAINT, |u, v| l.screen(e, u, v));
            }
            c.sheet_at(&steps(-w - 0.02, w + 0.02, 6), &steps(v0 - 0.02, v1 + 0.02, 3), DVec3::Y * e, -0.05, GAP, |u, v| l.screen(e, u, v));
        }
        for vs in [[0.0, 0.075], [0.92, 1.0]] {
            c.sheet_at(&steps(0.0, 1.0, 14), &vs, DVec3::X * e, 0.0, PAINT, |u, v| l.window(e, u, v));
        }
        let vs = steps(0.075, 0.92, 4);
        c.sheet_at(&[0.0, 1.0], &vs, DVec3::X * e, 0.0, PAINT, |t, v| l.pane(e, (0.0, false), (w0, false), t, v));
        c.sheet_at(&steps(0.0, 1.0, if van && !bus { 10 } else { 1 }), &vs, DVec3::X * e, 0.0, PAINT, |t, v| l.pane(e, (w1, van), (1.0, false), t, v));
        c.sheet_at(&steps(0.0, 1.0, 8), &[0.06, 0.5, 0.94], DVec3::X * e, -0.05, GAP, |t, v| l.pane(e, (w0, false), (w1, van), t, v));
    }
    // drip rails and wipers
    for s in [1.0, -1.0] {
        for w in ws.windows(2) {
            c.sheet_at(&[0.0, 1.0], &[0.07, 0.35, 0.65, 0.92], DVec3::X * s, 0.004, TRIM, |t, v| l.pane(s, (w[0].1, true), (w[1].0, true), t, v));
        }
        c.sheet_at(&steps(ws[0].0, ws[ws.len() - 1].1, 10), &[0.035, 0.075], DVec3::X * s, 0.006, if van { TRIM } else { CHROME }, |u, v| l.window(s, u, v));
        c.sheet_at(&steps(s * 0.45 - 0.42, s * 0.45 + 0.38, 3), &[0.045, 0.065], -DVec3::Y, 0.016, TRIM, |u, v| l.screen(-1.0, u, v + 0.06 * (u - s * 0.45)));
    }
    pieces.push(c);

    // ---------------------------------------------------------------- glass
    let mut g = Piece::new("glass", &[SHELL, ROOF]);
    // cracked: every little facet of the pane catches the light differently
    let crazed = |i: usize| {
        let h = (i as u32 + 7).wrapping_mul(0x9e37_79b1);
        let h = ((h ^ (h >> 15)).wrapping_mul(0x85eb_ca77) >> 24) as f32 / 255.0;
        let c = 0.12 + 0.3 * h * h;
        veh([c, c * 1.03, c * 1.04], 90 + (h * 90.0) as u32)
    };
    g.sheet_at(&steps(-SCREEN.0, SCREEN.0, 14), &steps(SCREEN.1, SCREEN.2, 7), -DVec3::Y, 0.005, GLASS, |u, v| l.screen(-1.0, u, v));
    g.breaks(PANES[0], 0, crazed);
    let from = g.pos.len();
    if van && !bus {
        for s in [-1.0, 1.0] {
            g.sheet_at(&steps(s * 0.48 - 0.36, s * 0.48 + 0.36, 5), &steps(0.2, 0.85, 4), DVec3::Y, 0.005, GLASS, |u, v| l.screen(1.0, u, v));
        }
    } else {
        g.sheet_at(&steps(-REAR.0, REAR.0, 12), &steps(REAR.1, REAR.2, 5), DVec3::Y, 0.005, GLASS, |u, v| l.screen(1.0, u, v));
    }
    g.breaks(PANES[1], from, crazed);
    for (k, s) in [1.0, -1.0].into_iter().enumerate() {
        let from = g.pos.len();
        for (i, w) in ws.iter().enumerate() {
            g.sheet_at(&steps(0.0, 1.0, 5), &steps(0.075, 0.92, 4), DVec3::X * s, 0.005, GLASS, |t, v| l.pane(s, (w.0, i > 0), (w.1, van || i + 1 < ws.len()), t, v));
        }
        g.breaks(PANES[2 + k], from, crazed);
    }
    pieces.push(g);

    // ---------------------------------------------------------------- lamps
    let mut p = Piece::new("lamps", &[SHELL]);
    for (k, (end, s)) in [(-1.0, 1.0), (-1.0, -1.0), (1.0, 1.0), (1.0, -1.0)].into_iter().enumerate() {
        let from = p.pos.len();
        let ls = lenses(end, van);
        let all = ls.iter().fold((9.0f64, 0.0f64, 9.0f64, 0.0f64), |a, x| (a.0.min(x.0 .0), a.1.max(x.0 .1), a.2.min(x.1 .0), a.3.max(x.1 .1)));
        p.sheet_at(&steps(s * (all.0 - 0.015) * l.hw, s * (all.1 + 0.01) * l.hw, 6), &[all.2 - 0.018, all.3 + 0.018], DVec3::Y * end, 0.004, GAP, |x, h| l.face(end, x, h));
        for (x, h, mut m, sig) in ls {
            if sig {
                m.layer = if s > 0.0 { F_SIGNAL_L } else { F_SIGNAL_R };
            }
            p.sheet_at(&steps(s * (x.0 + 0.005) * l.hw, s * (x.1 - 0.005) * l.hw, 4), &[h.0 + 0.004, h.1 - 0.004], DVec3::Y * end, 0.012, m, |x, h| l.face(end, x, h));
        }
        p.breaks(LAMPS[k], from, |_| DEAD);
    }
    pieces.push(p);

    // ---------------------------------------------------------------- engine
    let mut e = Piece::new("engine", &[ENGINE]);
    let (lo, hi) = d.nodes.iter().filter(|n| n.groups.iter().any(|g| g == ENGINE)).fold((DVec3::MAX, DVec3::MIN), |a, n| (a.0.min(n.pos), a.1.max(n.pos)));
    let hi = DVec3::new(hi.x, hi.y, hi.z.min(l.shoulder(l.axle_f) - 0.1));
    e.block(lo, hi, CAST);
    e.block(DVec3::new(lo.x + 0.06, lo.y + 0.08, hi.z), DVec3::new(hi.x - 0.06, hi.y - 0.08, hi.z + 0.05), TRIM);
    pieces.push(e);

    for w in 0..d.wheels.len() {
        pieces.push(wheel(d, w));
    }
    bound(d, pieces)
}

/// A road wheel: tyre, rim with five double spokes, brake disc.
fn wheel(d: &VehicleDef, wi: usize) -> Piece {
    let w = &d.wheels[wi];
    let mut p = Piece::new(&format!("wheel {}", w.name), &[]);
    let (a, b) = (d.nodes[w.node1].pos, d.nodes[w.node2].pos);
    let c = (a + b) * 0.5;
    let out = (b - a).normalize_or(DVec3::X);
    wheel_strips(&mut p, c, out, w.radius, w.hub_radius, w.width * 0.5, 20, true);
    p
}

fn wheel_strips(p: &mut Piece, c: DVec3, out: DVec3, r: f64, hub: f64, hw: f64, segs: usize, fine: bool) {
    let v = out.cross(DVec3::Z);
    let at = |t: f64, q: (f64, f64)| c + (DVec3::Z * t.cos() + v * t.sin()) * q.0 + out * q.1;
    let lip = hub - 0.012;
    // (radius, distance out from the middle) from one edge of each band to the other, and which way it looks
    type Band = ((f64, f64), (f64, f64), (f64, f64), Mat);
    let bands: Vec<Band> = if fine {
        vec![
            ((r, -hw * 0.72), (r, hw * 0.72), (1.0, 0.0), RUBBER),
            ((r, hw * 0.72), (r - 0.018, hw), (0.7, 0.7), RUBBER),
            ((r - 0.018, hw), (hub, hw * 0.94), (0.0, 1.0), RUBBER),
            ((hub, hw * 0.94), (lip, hw * 0.86), (0.0, 1.0), RIM),
            ((lip, hw * 0.86), (lip, hw * 0.1), (-1.0, 0.0), RIM),
            ((lip, hw * 0.1), (0.0, hw * 0.1), (0.0, 1.0), GAP),
            ((r, -hw * 0.72), (r - 0.018, -hw), (0.7, -0.7), RUBBER),
            ((r - 0.018, -hw), (0.0, -hw * 0.9), (0.0, -1.0), RUBBER),
        ]
    } else {
        vec![((r, -hw), (r, hw), (1.0, 0.0), RUBBER), ((r, hw), (hub * 0.9, hw), (0.0, 1.0), RUBBER), ((hub * 0.9, hw), (0.0, hw), (0.0, 1.0), CAST)]
    };
    for (q0, q1, n, m) in bands {
        strip(p, &steps(0.0, TAU, segs), &at, c, out, q0, q1, n, m);
    }
    if fine {
        // spokes, the hub's cap
        for k in 0..5 {
            for s in [-1.0, 1.0] {
                let t0 = k as f64 / 5.0 * TAU + s * 0.13;
                strip(p, &[t0 - 0.075, t0 + 0.075], &at, c, out, (lip, hw * 0.72), (hub * 0.18, hw * 0.62), (0.0, 1.0), RIM);
            }
        }
        strip(p, &steps(0.0, TAU, 8), &at, c, out, (hub * 0.24, hw * 0.64), (0.0, hw * 0.7), (0.0, 1.0), RIM);
    }
}

#[allow(clippy::too_many_arguments)]
fn strip(p: &mut Piece, ts: &[f64], at: &impl Fn(f64, (f64, f64)) -> DVec3, c: DVec3, out: DVec3, q0: (f64, f64), q1: (f64, f64), n: (f64, f64), m: Mat) {
    let first = p.pos.len() as u32;
    for &t in ts {
        let radial = at(t, (1.0, 0.0)) - c;
        for q in [q0, q1] {
            p.vert(at(t, q), radial * n.0 + out * n.1, m);
        }
    }
    for i in 0..ts.len() as u32 - 1 {
        let q = [first + i * 2, first + i * 2 + 1, first + i * 2 + 3, first + i * 2 + 2];
        let face = |a: u32, b: u32, c: u32| (p.pos[b as usize] - p.pos[a as usize]).cross(p.pos[c as usize] - p.pos[a as usize]);
        let q = if (face(q[0], q[1], q[2]) + face(q[0], q[2], q[3])).dot(p.nor[q[0] as usize]) < 0.0 { [q[0], q[3], q[2], q[1]] } else { q };
        p.idx.extend([q[0], q[1], q[2], q[0], q[2], q[3]]);
    }
}

fn vertex(p: DVec3, n: DVec3, m: Mat) -> Vertex {
    Vertex { pos: p.as_vec3().to_array(), normal: pack_snorm(n.as_vec3()), color: rgba(m.col), uv: [0.0, 0.0], flags: m.flags() }
}

/// Hang the pieces on their nodes.
fn bound(d: &VehicleDef, pieces: Vec<Piece>) -> Visual {
    let rest: Vec<DVec3> = d.nodes.iter().map(|n| n.pos).collect();
    let mut vis = Visual { mesh: Mesh { vertices: vec![], indices: vec![] }, chunks: vec![], missing_meshes: vec![], missing_textures: vec![], materials: 8, triangles: 0, placement: vec![] };
    for p in pieces {
        let wheel = p.name.strip_prefix("wheel ").and_then(|n| d.wheels.iter().find(|w| w.name == n));
        let on: Vec<u32> = match wheel {
            Some(w) => w.hub_nodes.iter().map(|&i| i as u32).collect(),
            None => (0..d.nodes.len() as u32).filter(|&i| d.nodes[i as usize].groups.iter().any(|g| p.on.contains(&g.as_str()))).collect(),
        };
        let tyre: Vec<u32> = wheel.map(|w| w.hub_nodes.iter().chain(&w.tire_nodes).map(|&i| i as u32).collect()).unwrap_or_default();
        let middle = wheel.map(|w| (rest[w.node1] + rest[w.node2]) * 0.5).zip(wheel);
        let binds: Vec<_> = (0..p.pos.len())
            .map(|i| {
                // (the rim keeps its shape on a flat tyre)
                let out = middle.is_some_and(|(c, w)| DVec2::new(p.pos[i].y - c.y, p.pos[i].z - c.z).length() > w.hub_radius + 0.004);
                flex::bind(&rest, if out { &tyre } else { &on }, p.pos[i], p.nor[i]).unwrap_or_default()
            })
            .collect();
        let verts: Vec<Vertex> = (0..p.pos.len()).map(|i| vertex(p.pos[i], p.nor[i], p.mat[i])).collect();
        let first = vis.mesh.vertices.len() as u32;
        vis.mesh.indices.extend(p.idx.iter().map(|i| i + first));
        vis.mesh.vertices.extend_from_slice(&verts);
        vis.triangles += p.idx.len() / 3;
        let mut nodes: Vec<u32> = binds.iter().flat_map(|b| b.n).collect();
        nodes.sort_unstable();
        nodes.dedup();
        let last = vec![Vec3::MAX; nodes.len()];
        vis.chunks.push(flex::Chunk { name: p.name, first, binds, verts, nodes, last, dirty: true, rig: None, damage: p.damage });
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
            .map(|c| flex::Chunk { name: c.name.clone(), first: c.first, binds: c.binds.clone(), verts: c.verts.iter().map(dye).collect(), nodes: c.nodes.clone(), last: c.last.clone(), dirty: true, rig: None, damage: c.damage.iter().map(DamageLook::copy).collect() })
            .collect(),
        missing_meshes: vec![],
        missing_textures: vec![],
        materials: v.materials,
        triangles: v.triangles,
        placement: vec![],
    }
}

/// The same shape with few triangles.
pub fn far(l: &Look, s: &Spec) -> Mesh {
    let r = s.wheel_r;
    let cx = l.corner_x();
    let mut p = Piece::default();
    for k in [1.0, -1.0] {
        let ys = l.columns(r, l.end_y(cx, -1.0), l.end_y(cx, 1.0), 4, 1);
        l.side_sheet(&mut p, k, &ys, &[0.0, 0.62, 1.0], 0.0, PAINT, |y| l.arch(r, y));
        p.sheet_at(&steps(-cx, cx, 4), &[0.0, 0.6, 1.0], DVec3::Y * k, 0.0, PAINT, |x, h| l.face(k, x, h));
        p.sheet((2, 1), DVec3::Y * k, GLASS, |u, v| l.screen(k, u * 2.0 - 1.0, v));
        if s.body_h > 0.9 && s.length < 6.0 {
            // a van's side is a wall behind the doors
            p.sheet((1, 1), DVec3::X * k, GLASS, |t, v| l.pane(k, (0.0, false), (0.29, true), t, v));
            p.sheet((2, 1), DVec3::X * k, PAINT, |t, v| l.pane(k, (0.29, true), (1.0, false), t, v));
        } else {
            p.sheet((2, 1), DVec3::X * k, GLASS, |u, v| l.window(k, u, v));
        }
        for (i, a) in [l.axle_f, l.axle_r].into_iter().enumerate() {
            wheel_strips(&mut p, DVec3::new(k * s.track * 0.5, a, r), DVec3::X * k, r, r * 0.66, l.tyre * 0.5, 7, false);
            let end = [-1.0, 1.0][i];
            for (x, h, mut m, sig) in lenses(end, s.body_h > 0.9) {
                if sig {
                    m.layer = if k > 0.0 { F_SIGNAL_L } else { F_SIGNAL_R };
                }
                p.sheet_at(&[k * x.0 * l.hw, k * x.1 * l.hw], &[h.0, h.1], DVec3::Y * end, 0.02, m, |x, h| l.face(end, x, h));
            }
        }
    }
    p.sheet((2, 1), DVec3::Z, PAINT, |u, v| l.roof(u * 2.0 - 1.0, v));
    for (end, foot) in [(-1.0, l.cowl + 0.02), (1.0, l.tail - 0.02)] {
        p.sheet((4, 2), DVec3::Z, PAINT, |u, v| {
            let x = (u * 2.0 - 1.0) * cx;
            l.deck_at(x, mix(foot, l.end_y(x, end) - end * INSET * 0.8, v))
        });
        for k in [1.0, -1.0] {
            p.sheet((1, 2), DVec3::Z, PAINT, |u, v| {
                let y = mix(foot, l.end_y(cx, end) - end * INSET * 0.8, v);
                l.deck_at(k * mix(cx, (l.half_width(y) - INSET * 0.8).max(cx), u), y)
            });
        }
    }
    Mesh { vertices: (0..p.pos.len()).map(|i| vertex(p.pos[i], p.nor[i], p.mat[i])).collect(), indices: p.idx }
}
