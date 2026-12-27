//! House plants, leaf by leaf, and open flames: what lives and moves in a room.
//!
//! A leaf is a sheet along a spine, dished or folded, with its veins drawn by rooms.wgsl (`leaf_face`). A flame is one
//! card that entity.wgsl turns to the eye and draws the fire on.

use super::furniture::{plain, shade, v3, F};
use super::kit::{Kb, INDOORS, M_FLAME, M_LEAF};
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// How a leaf's skin is drawn (the layer of M_LEAF).
#[derive(Clone, Copy, PartialEq)]
enum Skin {
    /// a midrib and side veins
    Veined = 0,
    /// fine veins from end to end: palms, grasses, lilies
    Ribbed = 1,
    /// grey-green bands across, a yellow edge: the snake plant
    Banded = 2,
}

/// The outline: half the width goes with t^a (1 - t)^b, 1 at its widest.
#[derive(Clone, Copy)]
struct Outline(f32, f32);
const OVAL: Outline = Outline(0.55, 0.6);
/// widest beyond the middle: fig, rubber plant
const PADDLE: Outline = Outline(0.85, 0.36);
/// widest near the stalk, a long point: lily, aspidistra
const LANCE: Outline = Outline(0.5, 0.95);
/// broad at the stalk: monstera, pothos
const HEART: Outline = Outline(0.22, 0.66);

impl Outline {
    fn at(self, t: f32) -> f32 {
        let Outline(a, b) = self;
        let top = a / (a + b);
        (t.max(0.0).powf(a) * (1.0 - t).max(0.0).powf(b)) / (top.powf(a) * (1.0 - top).powf(b))
    }
}

struct Leaf {
    /// where the blade begins, the way it sets out, and the way across it
    at: Vec3,
    dir: Vec3,
    side: Vec3,
    len: f32,
    /// widest, from edge to edge
    wide: f32,
    /// how far the tip has bent down, radians
    bend: f32,
    /// how far the edges stand up, as a share of half the width: a dish; `fold` a crease along the rib
    cup: f32,
    fold: f32,
    /// waves in the edge
    wave: f32,
    twist: f32,
    form: Outline,
    /// pieces along it, and columns of corners across
    segs: usize,
    cols: usize,
    /// deep cuts between the side veins
    cut: bool,
    skin: Skin,
    col: [f32; 3],
}

impl Leaf {
    fn new(at: Vec3, dir: Vec3, len: f32, wide: f32, col: [f32; 3]) -> Leaf {
        let side = Vec3::Y.cross(dir).try_normalize().unwrap_or(Vec3::X);
        Leaf { at, dir: dir.normalize_or(Vec3::Y), side, len, wide, bend: 0.8, cup: 0.2, fold: 0.12, wave: 0.0, twist: 0.0, form: OVAL, segs: 6, cols: 5, cut: false, skin: Skin::Veined, col }
    }
}

impl F {
    /// One leaf, both its faces.
    fn leaf(&mut self, l: &Leaf) {
        // where along it there are corners: closer at the ends, or at each edge of its cuts
        let ts: Vec<(f32, f32)> = if l.cut {
            let mut v = vec![(0.0, 1.0), (0.05, 1.0), (0.12, 1.0)];
            for i in 0..6 {
                let (a, b) = (0.17 + 0.128 * i as f32, 0.17 + 0.128 * (i + 1) as f32);
                v.extend([(a, 0.36), (a + 0.012, 0.9), (a + 0.06, 1.0), (b - 0.022, 0.94), (b - 0.006, 0.36)]);
            }
            v.extend([(0.95, 1.0), (1.0, 1.0)]);
            v
        } else {
            (0..=l.segs).map(|i| (0.5 - 0.5 * (PI * i as f32 / l.segs as f32).cos(), 1.0)).collect()
        };
        let m = plain(shade(l.col, 1.0), 0.45);
        let seed = self.r.range([0.0, 50.0]);
        // the spine: an arc that bends by `bend` over its length, stiffest at the stalk
        let up0 = l.dir.cross(l.side).normalize_or(Vec3::Y);
        let (axis, over) = if up0.y >= 0.0 { (l.side, 1.0) } else { (l.side, -1.0) };
        let steps = 24;
        let mut spine = vec![(l.at, l.dir)];
        for i in 0..steps {
            let t = (i as f32 + 0.5) / steps as f32;
            let d = Quat::from_axis_angle(axis, over * l.bend * t.powf(1.4)) * l.dir;
            let p = spine[i].0 + d * l.len / steps as f32;
            spine.push((p, d));
        }
        let along = |t: f32| {
            let x = (t * steps as f32).clamp(0.0, steps as f32 - 0.001);
            let i = x as usize;
            let (a, b) = (spine[i], spine[i + 1]);
            (a.0.lerp(b.0, x.fract()), a.1.lerp(b.1, x.fract()).normalize_or(l.dir))
        };
        let across: Vec<f32> = (0..l.cols).map(|i| i as f32 / (l.cols - 1) as f32 * 2.0 - 1.0).collect();
        let at = |t: f32, open: f32, s: f32| {
            let (o, d) = along(t);
            let q = Quat::from_axis_angle(d, l.twist * t);
            let side = q * l.side;
            let nn = d.cross(side).normalize_or(Vec3::Y);
            let w = l.wide * 0.5 * l.form.at(t) * open;
            let a = s.abs();
            let ripple = l.wave * l.wide * 0.5 * a * a * ((t * 9.0 + s.signum() * 1.3 + seed).sin() + 0.5 * (t * 19.0 + seed * 1.7 + s).sin());
            // (between the cuts the lobes reach on towards the tip)
            let on = if l.cut { d * (a * l.len * 0.11) } else { Vec3::ZERO };
            o + side * (s * w) + nn * (w * (l.cup * s * s + l.fold * a) + ripple) + on
        };
        let base = self.k.m.vertices.len() as u32;
        let n = across.len() as u32;
        for face in [1.0f32, -1.0] {
            for &(t, open) in &ts {
                for &s in &across {
                    let (t0, t1) = ((t - 0.03).max(0.01), (t + 0.03).min(0.985));
                    let (s0, s1) = ((s - 0.15).max(-1.0), (s + 0.15).min(1.0));
                    let tm = t.clamp(0.02, 0.97);
                    let normal = ((at(t1, 1.0, s) - at(t0, 1.0, s)) * 1e3).cross((at(tm, 1.0, s1) - at(tm, 1.0, s0)) * 1e3).normalize_or(Vec3::Y) * face;
                    // (the side veins are counted along it: longer leaves have more)
                    let c = m.col * if face > 0.0 { 1.0 } else { 1.12 };
                    self.k.m.vert_ex(at(t, open, s), normal, c, 0.0, [s * open, t], M_LEAF, 0.55 + 0.45 * t.min(0.5) * 2.0, 0, l.skin as u32);
                }
            }
        }
        let rows = ts.len() as u32;
        for f in 0..2 {
            let b0 = base + f * rows * n;
            for i in 0..rows - 1 {
                for j in 0..n - 1 {
                    let k = b0 + i * n + j;
                    if f == 0 { self.k.m.quad(k, k + n, k + n + 1, k + 1) } else { self.k.m.quad(k, k + 1, k + n + 1, k + n) }
                }
            }
        }
    }

    /// A frond: leaflets in two rows along an arching rib, longest in the middle.
    #[allow(clippy::too_many_arguments)]
    fn frond(&mut self, at: Vec3, dir: Vec3, len: f32, bend: f32, bare: f32, pairs: usize, leaflet: f32, wide: f32, col: [f32; 3]) {
        let side = Vec3::Y.cross(dir).try_normalize().unwrap_or(Vec3::X);
        let n = 14;
        let (mut p, mut pts) = (at, vec![at]);
        let mut dirs = vec![dir];
        for i in 0..n {
            let d = Quat::from_axis_angle(side, bend * ((i as f32 + 0.5) / n as f32).powf(1.5)) * dir;
            p += d * len / n as f32;
            pts.push(p);
            dirs.push(d);
        }
        let stalk = plain(shade(col, 1.25), 0.6);
        let r = (len * 0.0055).clamp(0.0012, 0.006);
        self.k.sweep(&pts.iter().enumerate().map(|(i, p)| (*p, r * (1.1 - i as f32 / n as f32), r * (1.1 - i as f32 / n as f32))).collect::<Vec<_>>(), side, &stalk);
        for i in 0..pairs {
            let t = bare + (1.0 - bare) * (i as f32 + 0.4) / pairs as f32;
            let x = t * n as f32;
            let k = (x as usize).min(n - 1);
            let (o, d) = (pts[k].lerp(pts[k + 1], x - k as f32), dirs[k + 1]);
            let up = d.cross(side);
            let u = (t - bare) / (1.0 - bare);
            // short at the foot, longest at a third, tapering to the tip
            let l = leaflet * (0.45 + 0.55 * (u / 0.3).min(1.0)) * (1.0 - u.powi(3) * 0.75);
            for s in [-1.0f32, 1.0] {
                let sweep = 0.35 + 0.75 * u + self.r.range([-0.06, 0.06]);
                let v = (side * s * sweep.cos() + d * sweep.sin() + up * self.r.range([0.05, 0.28])).normalize_or(d);
                let q = Leaf { bend: self.r.range([0.35, 0.8]), cup: 0.0, fold: 0.28, form: LANCE, segs: if leaflet > 0.1 { 4 } else { 2 }, cols: if leaflet > 0.1 { 3 } else { 2 }, skin: Skin::Ribbed, ..Leaf::new(o, v, l * self.r.range([0.9, 1.08]), wide, shade(col, self.r.range([0.86, 1.14]))) };
                self.leaf(&q);
            }
        }
    }

    /// Leaves that rise from the pot on their own stalks and arch over: `n` of them, blade `len` by `wide`.
    #[allow(clippy::too_many_arguments)]
    fn rosette(&mut self, c: Vec3, n: usize, stalk: f32, len: f32, wide: f32, lean: [f32; 2], bend: f32, form: Outline, skin: Skin, col: [f32; 3]) {
        let turn = self.r.range([0.0, TAU]);
        for i in 0..n {
            let k = ((i as f32 + 0.5) / n as f32).sqrt();
            let a = turn + i as f32 * 2.399 + self.r.range([-0.2, 0.2]);
            let out = v3(a.cos(), 0.0, a.sin());
            let tilt = lean[0] + (lean[1] - lean[0]) * k + self.r.range([-0.08, 0.08]);
            let dir = Vec3::Y * tilt.cos() + out * tilt.sin();
            let size = self.r.range([0.78, 1.1]) * (1.0 - 0.18 * (1.0 - k));
            let foot = c + out * (0.012 + 0.05 * k * wide);
            let mut at = foot;
            let mut d = dir;
            if stalk > 0.0 {
                let l = stalk * self.r.range([0.75, 1.1]) * (1.0 - 0.25 * k);
                let mid = foot + dir * l * 0.55;
                d = (dir + out * 0.35 - Vec3::Y * 0.12).normalize_or(dir);
                at = mid + d * l * 0.45;
                self.k.pipe_thin(&[foot - Vec3::Y * 0.01, mid, at], (wide * 0.022).clamp(0.0012, 0.0045), &plain(shade(col, 1.2), 0.55));
                d = (d + out * 0.5).normalize_or(d);
            }
            let big = wide > 0.03;
            let tone = shade(col, self.r.range([0.84, 1.16]));
            let l = Leaf { bend: bend * self.r.range([0.75, 1.3]), cup: 0.16, fold: 0.16, wave: if big { 0.07 } else { 0.0 }, twist: self.r.range([-0.35, 0.35]), form, segs: if big { 8 } else { 5 }, cols: if big { 5 } else { 3 }, skin, ..Leaf::new(at, d, len * size, wide * size, tone) };
            self.leaf(&l);
        }
    }

    // -------------------------------------------------------------- plants

    /// A plant that stands on the floor: `h` high, its pot as wide as it stands.
    pub(super) fn plant(&mut self) {
        let h = self.h;
        let clay = plain([0.58, 0.39, 0.29], 0.85);
        let pot = if self.e < 5 { clay } else { [self.c.china, self.c.iron, clay, plain([0.56, 0.55, 0.52], 0.8)][self.r.int(0, 3) as usize] };
        let r = self.w.min(self.d) * 0.36;
        floor_shade(&mut self.k, Vec3::ZERO, r * 2.6, r * 2.6, 0.8);
        floor_shade(&mut self.k, Vec3::ZERO, r * 1.35, r * 1.35, 1.3);
        self.k.turned(Vec3::ZERO, &[(r * 0.68, 0.0), (r * 0.72, 0.01), (r * 0.92, h * 0.21), (r, h * 0.215), (r, h * 0.255), (r * 0.98, h * 0.26), (r * 0.9, h * 0.258), (r * 0.86, h * 0.235)], 28, [1.0; 2], &pot);
        self.k.turned(Vec3::ZERO, &[(r * 0.88, h * 0.236), (r * 0.5, h * 0.243), (0.0, h * 0.24)], 14, [1.0; 2], &plain([0.16, 0.12, 0.09], 1.0));
        self.k.turned(Vec3::ZERO, &[(r * 0.72, 0.001), (r * 0.95, 0.012), (r * 0.93, 0.013), (r * 0.7, 0.005)], 20, [1.0; 2], &pot);
        let y0 = h * 0.235;
        let c = v3(0.0, y0, 0.0);
        let up = h - y0;
        // (the parlour palm, the fern and the aspidistra are the old houses' plants)
        match if self.e < 5 { self.r.int(0, 2) } else { self.r.int(0, 6) } {
            0 => {
                let n = 9;
                let turn = self.r.range([0.0, TAU]);
                for i in 0..n {
                    let a = turn + i as f32 * 2.399;
                    let tilt = 0.1 + 0.5 * (i as f32 / n as f32) + self.r.range([-0.05, 0.05]);
                    let out = v3(a.cos(), 0.0, a.sin());
                    let len = up * self.r.range([0.98, 1.16]) * (1.0 - 0.02 * i as f32);
                    self.frond(c + out * 0.02, Vec3::Y * tilt.cos() + out * tilt.sin(), len, 1.25, 0.42, 15, up * 0.27, 0.026, [0.25, 0.36, 0.16]);
                }
            }
            1 => {
                for (n, tilt, k) in [(9, 0.35, 0.8), (13, 0.95, 0.78)] {
                    let turn = self.r.range([0.0, TAU]);
                    for i in 0..n {
                        let a = turn + i as f32 / n as f32 * TAU + self.r.range([-0.15, 0.15]);
                        let out = v3(a.cos(), 0.0, a.sin());
                        let t = tilt + self.r.range([-0.15, 0.15]);
                        let len = up * k * self.r.range([0.8, 1.05]);
                        self.frond(c + out * 0.03, Vec3::Y * t.cos() + out * t.sin(), len, 1.5, 0.1, 19, up * 0.1, 0.021, [0.29, 0.41, 0.17]);
                    }
                }
            }
            2 => self.rosette(c, 17, up * 0.3, up * 0.66, 0.1, [0.05, 0.6], 1.0, LANCE, Skin::Ribbed, [0.2, 0.31, 0.15]),
            // the snake plant: stiff, upright, each blade with a turn of its own
            3 => {
                let turn = self.r.range([0.0, TAU]);
                for i in 0..13 {
                    let k = ((i as f32 + 0.5) / 13.0).sqrt();
                    let a = turn + i as f32 * 2.399;
                    let out = v3(a.cos(), 0.0, a.sin());
                    let tilt = 0.03 + 0.2 * k;
                    let len = up * self.r.range([0.68, 1.0]) * (1.0 - 0.22 * k);
                    let mut l = Leaf { bend: self.r.range([-0.12, 0.12]), cup: 0.42, fold: 0.05, wave: 0.05, twist: self.r.range([-0.8, 0.8]), form: Outline(0.14, 0.4), segs: 9, skin: Skin::Banded, ..Leaf::new(c + out * (r * 0.5 * k), Vec3::Y * tilt.cos() + out * tilt.sin(), len, 0.062, [0.27, 0.36, 0.23]) };
                    l.side = Quat::from_rotation_y(self.r.range([0.0, TAU])) * Vec3::X;
                    l.side = (l.side - l.dir * l.side.dot(l.dir)).normalize_or(Vec3::X);
                    self.leaf(&l);
                }
            }
            // monstera: stalks from the pot, great cut leaves held flat to the light
            4 => {
                let turn = self.r.range([0.0, TAU]);
                for i in 0..11 {
                    let k = (i as f32 + 0.5) / 11.0;
                    let a = turn + i as f32 * 2.399;
                    let out = v3(a.cos(), 0.0, a.sin());
                    let top = c + out * (up * (0.1 + 0.36 * k)) + Vec3::Y * (up * (0.92 - 0.6 * k));
                    let mid = c.lerp(top, 0.5) + Vec3::Y * up * 0.1;
                    let col = [0.19, 0.31, 0.14];
                    self.k.pipe_thin(&[c, mid, top], 0.0045, &plain(shade(col, 1.3), 0.5));
                    let l = Leaf { bend: self.r.range([0.5, 0.9]), cup: -0.08, fold: 0.16, wave: 0.02, twist: self.r.range([-0.3, 0.3]), form: HEART, cut: i > 1, segs: 9, ..Leaf::new(top, (out - Vec3::Y * self.r.range([0.05, 0.5])).normalize_or(out), up * self.r.range([0.27, 0.36]), up * 0.3, shade(col, self.r.range([0.85, 1.2]))) };
                    self.leaf(&l);
                }
            }
            // fig or rubber plant: one or two stems, big leaves all the way round, the small new ones on top
            k => {
                let fig = k == 5;
                let col = if fig { [0.24, 0.35, 0.16] } else { [0.13, 0.2, 0.12] };
                let bark = plain([0.37, 0.3, 0.23], 0.9);
                for (x, z, top, n) in [(-0.025f32, 0.02f32, 0.97f32, 15usize), (0.035, -0.025, 0.7, 10)] {
                    let stem = [v3(x, y0 - 0.02, z), v3(x * 2.0, y0 + up * top * 0.5, z * 1.2), v3(x * 1.6, y0 + up * top * 0.93, z * 3.0)];
                    self.k.tube(&stem, 0.0085, 8, &bark);
                    let turn = self.r.range([0.0, TAU]);
                    for i in 0..n {
                        let t = 0.32 + 0.68 * i as f32 / (n - 1) as f32;
                        let p = if t < 0.5 { stem[0].lerp(stem[1], t * 2.0) } else { stem[1].lerp(stem[2], t * 2.0 - 1.0) };
                        let a = turn + i as f32 * 2.399;
                        let out = v3(a.cos(), 0.0, a.sin());
                        // (the low ones hang, the top ones stand)
                        let rise = -0.25 + 1.45 * t.powi(3) + self.r.range([-0.15, 0.15]);
                        let d = (out * rise.cos() + Vec3::Y * rise.sin()).normalize_or(out);
                        let from = p + d * 0.035;
                        self.k.pipe_thin(&[p, from], 0.0025, &plain(shade(col, 1.35), 0.6));
                        let young = if t > 0.9 { 0.6 } else { 1.0 };
                        let len = up * 0.27 * young * self.r.range([0.85, 1.1]);
                        let l = Leaf { bend: self.r.range([0.3, 0.75]), cup: 0.14, fold: 0.1, wave: if fig { 0.09 } else { 0.02 }, twist: self.r.range([-0.25, 0.25]), form: if fig { PADDLE } else { OVAL }, segs: 8, ..Leaf::new(from, d, len, len * if fig { 0.62 } else { 0.46 }, shade(col, self.r.range([0.82, 1.15]) * if young < 1.0 { 1.35 } else { 1.0 })) };
                        self.leaf(&l);
                    }
                }
            }
        }
    }

    /// Leaves springing from `c`: `n` blades about `len` long and `wide` across that arch over by `droop`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn leaves(&mut self, c: Vec3, n: usize, len: f32, wide: f32, droop: f32, green: [f32; 3], spread: f32) {
        self.rosette(c, n, 0.0, len, wide, [0.2, 0.2 + spread], droop * 2.2, OVAL, Skin::Veined, green);
    }

    /// A small plant in a pot: a succulent, a grassy one, a trailing one or a leafy one.
    pub(super) fn little_plant(&mut self, at: Vec3) {
        let glaze = plain(if self.e < 5 { [0.58, 0.4, 0.3] } else { self.any(&super::clutter::GLAZE) }, 0.5);
        let r = self.r.range([0.045, 0.06]);
        self.k.turned(at, &[(r * 0.72, 0.0), (r * 0.98, r * 1.5), (r, r * 1.55), (r, r * 1.75), (r * 0.9, r * 1.75), (r * 0.88, r * 1.5), (0.0, r * 1.5)], 18, [1.0; 2], &glaze);
        let c = at + Vec3::Y * r * 1.5;
        match self.r.int(0, 3) {
            // fat pointed leaves in a rose
            0 => {
                let turn = self.r.range([0.0, TAU]);
                for i in 0..20 {
                    let k = i as f32 / 20.0;
                    let a = turn + i as f32 * 2.399;
                    let out = v3(a.cos(), 0.0, a.sin());
                    let tilt = 0.25 + 1.0 * k;
                    let l = Leaf { bend: -0.55, cup: 0.5, fold: 0.0, form: Outline(0.5, 0.4), segs: 4, cols: 3, skin: Skin::Ribbed, ..Leaf::new(c + out * r * 0.1, Vec3::Y * tilt.cos() + out * tilt.sin(), r * (0.6 + 0.75 * k), r * (0.34 + 0.24 * k), shade([0.4, 0.5, 0.41], self.r.range([0.9, 1.12]))) };
                    self.leaf(&l);
                }
            }
            1 => self.rosette(c, 22, 0.0, r * 3.6, r * 0.24, [0.05, 0.95], 1.5, LANCE, Skin::Ribbed, [0.33, 0.45, 0.22]),
            2 => self.rosette(c, 15, r * 1.3, r * 1.7, r * 1.15, [0.1, 1.25], 1.1, HEART, Skin::Veined, [0.27, 0.41, 0.18]),
            _ => self.rosette(c, 13, r * 0.9, r * 2.0, r * 0.95, [0.1, 1.05], 0.9, OVAL, Skin::Veined, [0.21, 0.33, 0.17]),
        }
    }

    // -------------------------------------------------------------- fire

    /// The card of a fire `w` across and `h` high with its foot at `at`.
    pub(super) fn fire(&mut self, at: Vec3, w: f32, h: f32) {
        flame(&mut self.k, at, w, h, 1, self.r.range([0.0, 1.0]));
    }

    /// The flame of a candle or a lamp whose wick ends at `at`.
    pub(super) fn wick(&mut self, at: Vec3, h: f32) {
        self.lit.push((at, 0.55));
        flame(&mut self.k, at - Vec3::Y * h * 0.1, h * 0.42, h, 0, self.r.range([0.0, 1.0]));
    }

    /// Fire on its bed of embers, an entity of its own with a light.
    pub(super) fn flames(&mut self) {
        let (w, h, d) = (self.w, self.h, self.d);
        // glowing ends and splits of wood
        for i in 0..9 {
            let a = i as f32 * 2.399;
            let q = (i as f32 / 9.0).sqrt() * 0.42;
            let s = self.r.range([0.018, 0.04]);
            let p = v3(a.cos() * w * q, s * 0.5, a.sin() * d * q);
            let m = super::kit::Mat::new(super::kit::M_GLOW, [1.0, 0.33 + 0.2 * self.r.range([0.0, 1.0]), 0.09]).layer(self.r.int(5, 16) as u32);
            self.k.soft([p.x - s, 0.0, p.z - s * 0.7], [p.x + s, s, p.z + s * 0.7], s * 0.45, &m);
        }
        self.fire(Vec3::ZERO, w * 1.15, h);
        // (a lower one before the logs)
        let x = w * self.r.range([-0.2, 0.2]);
        self.fire(v3(x, 0.0, d * 0.42), w * 0.62, h * 0.55);
    }
}

/// The shade a cupboard on the wall throws round itself, on the wall at `z`: over the edges of the rectangle and
/// `reach` metres beyond, fading out. `sides`: left, right, top, bottom.
pub(super) fn wall_shade(k: &mut Kb, [x0, y0, x1, y1]: [f32; 4], z: f32, reach: f32, dark: f32, sides: [bool; 4]) {
    let (xs, ys) = ([x0 - reach, x0, x1, x1 + reach], [y0 - reach, y0, y1, y1 + reach]);
    let on = |i: usize, j: usize| (i != 0 || sides[0]) && (i != 2 || sides[1]) && (j != 2 || sides[2]) && (j != 0 || sides[3]) && (i, j) != (1, 1);
    let far = |i: usize| if i == 0 || i == 3 { 1.0 } else { 0.0 };
    for (i, j) in (0..3).flat_map(|i| (0..3).map(move |j| (i, j))).filter(|(i, j)| on(*i, *j)) {
        let v = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)].map(|(a, b)| {
            let n = k.m.vert_ex(Vec3::new(xs[a], ys[b], z), Vec3::Z, Vec3::splat(dark), 0.0, [far(a), far(b)], M_FLAME, 1.0, 0, 2);
            k.m.vertices[n as usize].flags |= INDOORS;
            n
        });
        k.m.quad(v[0], v[1], v[2], v[3]);
    }
}

/// The soft shade under something that stands on the floor: an oval round `at` that reaches `x` and `z` metres.
/// Shades add up where they overlap (a table and its four chairs), so each is only part of the dark.
pub(super) fn floor_shade(k: &mut Kb, at: Vec3, x: f32, z: f32, dark: f32) {
    let dark = dark * 0.55;
    let v = [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(a, b): (f32, f32)| {
        let n = k.m.vert_ex(at + Vec3::new(a * x, 0.005, b * z), Vec3::Y, Vec3::splat(dark), 0.0, [a, b], M_FLAME, 1.0, 0, 2);
        k.m.vertices[n as usize].flags |= INDOORS;
        n
    });
    k.m.quad(v[0], v[1], v[2], v[3]);
}

/// The same under something square and `x` by `z` metres to its sides: a counter, a case, the seat of a chair. It
/// reaches 0.6 m past them.
pub(super) fn box_shade(k: &mut Kb, at: Vec3, x: f32, z: f32, dark: f32) {
    let c = Vec3::new(dark, (x * 0.25).min(1.0), (z * 0.25).min(1.0));
    let v = [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)].map(|(a, b): (f32, f32)| {
        let n = k.m.vert_ex(at + Vec3::new(a * (c.y * 4.0 + 0.6), 0.005, b * (c.z * 4.0 + 0.6)), Vec3::Y, c, 0.0, [a, b], M_FLAME, 1.0, 0, 3);
        k.m.vertices[n as usize].flags |= INDOORS;
        n
    });
    k.m.quad(v[0], v[1], v[2], v[3]);
}

/// A flame's card: its left and right edges lie on one line until entity.wgsl draws them apart, square to the eye. The
/// colour carries the roots of its width and height in metres, and which of the flames it is.
pub(super) fn flame(k: &mut Kb, at: Vec3, w: f32, h: f32, kind: u32, seed: f32) {
    let c = Vec3::new(w.sqrt(), h.sqrt(), seed);
    let v = [(-1.0, 0.0), (1.0, 0.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y): (f32, f32)| {
        let i = k.m.vert_ex(at + Vec3::Y * h * y, Vec3::Y, c, 0.0, [x, y], M_FLAME, 1.0, 0, kind);
        k.m.vertices[i as usize].flags |= INDOORS;
        i
    });
    k.m.quad(v[0], v[1], v[2], v[3]);
}
