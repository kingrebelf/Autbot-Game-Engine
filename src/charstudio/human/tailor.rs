//! What is cut how: the pattern of each garment, and its making up (tailor's work): cut from the body (cut.rs), hung
//! on it (drape.rs), given thickness, collars, cuffs, plackets, pockets, buttons and belts (trim.rs).

use super::cut::{self, Cloth, Cv, Sections, Zone, BINS, HIPS_Y as HIPS};
use super::drape::{self, Hand, Touch};
use super::pack::pack;
use super::rig::{sstep, W};
use super::wear::{Look, Wardrobe};
use super::{Mat, Piece};
use glam::Vec3;
use std::collections::HashMap;

/// A garment's pattern. Lengths are decimetres on the neutral body (cut.rs), so they follow every build.
#[derive(Clone, Debug)]
pub struct Pattern {
    /// neck opening: its radius, how much deeper it is in front, how far down a V runs from there (0: round)
    pub neck: [f32; 3],
    /// where a sleeve ends along the arm (0: none; 4.55: the wrist)
    pub sleeve: f32,
    /// the lower edge (a trunk garment) and the upper (what hangs from the waist)
    pub hem: f32,
    pub waist: f32,
    /// where the legs end (None: no legs)
    pub leg: Option<f32>,
    /// how far off the body it is cut; how fast it comes back in below the chest (0: hangs straight, 1: hugs); how much
    /// it follows the hollows
    pub ease: f32,
    pub fall: f32,
    pub hug: f32,
    /// a sleeve's radius at the shoulder, elbow, wrist; a leg's at the thigh, knee, hem (the least it is cut to)
    pub arm_r: [f32; 3],
    /// how far a sleeve hangs straight from the shoulder's muscle to the cuff (1), or follows the arm in it (0)
    pub tube: f32,
    pub leg_r: [f32; 3],
    /// how much wider the hem of what hangs is than its top, all round (dm)
    pub flare: f32,
    /// extra length of sleeves, legs and body (0.05: a twentieth)
    pub slack: [f32; 3],
    /// an opening down the front: its top, its bottom, half its width at each
    pub open: Option<[f32; 4]>,
    /// the fronts part again below here (the last button of a suit) and fall away in a curve to so far from the middle at
    /// the hem (base height, dm)
    pub away: Option<[f32; 2]>,
    pub hand: Hand,
    /// how much of the thighs' swing hanging cloth takes
    pub swing: f32,
    /// a skirt: laid out at the width of its hem and gathered in at the waist in this many folds (0: cut in one with
    /// the body)
    pub gather: f32,
    /// the lower edge is tucked in, or drawn in by ribbing: it is held in place
    pub tuck: bool,
    /// drawn in to the body from the lower edge up to so far above it, and how much (a waistband, ribbing)
    pub band: [f32; 2],
    /// over what height above that it comes out to its full width again
    pub full: f32,
    /// where a belt draws it in (base height; 0: nowhere)
    pub cinch: f32,
    /// how much lower its upper edge is over the hips
    pub dip: f32,
    /// a sleeve cut as a bag: how far it hangs below the forearm (dm)
    pub bag: f32,
}

impl Default for Pattern {
    fn default() -> Self {
        Pattern {
            neck: [0.78, 0.12, 0.0],
            sleeve: 0.0,
            hem: -0.2,
            waist: 9.0,
            leg: None,
            away: None,
            ease: 0.12,
            fall: 0.12,
            hug: 0.0,
            arm_r: [0.0; 3],
            tube: 0.0,
            leg_r: [0.0; 3],
            flare: 0.0,
            slack: [0.03; 3],
            open: None,
            hand: Hand { stiff: 0.25, rounds: 90, gap: 0.0025, grip: 0.5, wraps: false, bare: false },
            swing: 0.7,
            gather: 0.0,
            tuck: false,
            band: [0.0; 2],
            full: 0.9,
            cinch: 0.0,
            dip: 0.0,
            bag: 0.0,
        }
    }
}


/// A jacket's sleeve is cut as a tube and hangs from the shoulder's muscle to the cuff: laid at an even distance from the
/// skin it shows the biceps, the hollow above the elbow and the forearm, like paint. `j`: the joints of each arm.
fn straight_sleeves(c: &Cloth, p: &mut [Vec3], pat: &Pattern, j: [&[Vec3; 6]; 2], u: f32) {
    const N: usize = 16;
    const FROM: f32 = 1.15;
    let axis = |b: Vec3, t: f32| {
        let j = if b.x > 0.0 { j[0] } else { j[1] };
        if t < cut::T_ELBOW { j[0].lerp(j[1], t / cut::T_ELBOW) } else { j[1].lerp(j[2], (t - cut::T_ELBOW) / (cut::T_WRIST - cut::T_ELBOW)) }
    };
    let bin = |a: f32| (a / std::f32::consts::TAU).rem_euclid(1.0) * N as f32;
    // how far out it is where it begins to hang, all round the arm
    let mut top = [[0.0f32; N]; 2];
    let mut end = 0.0f32;
    for (v, q) in c.v.iter().zip(p.iter()).filter(|(v, _)| cut::arm(v.b) > 0.0) {
        let (t, a) = cut::arm_at(v.b);
        end = end.max(t);
        if (t - FROM).abs() < 0.3 {
            let r = &mut top[(v.b.x < 0.0) as usize][bin(a) as usize % N];
            *r = r.max((*q - axis(v.b, t)).length());
        }
    }
    for t in &mut top {
        for _ in 0..4 {
            let o = *t;
            (0..N).for_each(|i| t[i] = o[i].max(0.25 * o[(i + 1) % N] + 0.5 * o[i] + 0.25 * o[(i + N - 1) % N]));
        }
    }
    for (v, q) in c.v.iter().zip(p.iter_mut()).filter(|(v, _)| cut::arm(v.b) > 0.0) {
        let (t, a) = cut::arm_at(v.b);
        if t < FROM {
            continue;
        }
        let f = bin(a);
        let o = &top[(v.b.x < 0.0) as usize];
        let r = o[f as usize % N] + (o[(f as usize + 1) % N] - o[f as usize % N]) * f.fract();
        let k = ((t - FROM) / (end - FROM).max(0.1)).min(1.0);
        let c = axis(v.b, t);
        let d = *q - c;
        let l = d.length().max(1e-5);
        // (less on the side of the body, where there is no room)
        let inner = 1.0 - 0.6 * (0.5 - 0.5 * a.cos()).powi(2);
        let want = (r + (pat.arm_r[2] * u - r) * k).max(l);
        *q = c + d * (1.0 + (want / l - 1.0) * pat.tube * inner * sstep(FROM, FROM + 0.6, t));
    }
}

/// The upper edge of what hangs from the waist: a waistband is a little lower over the hips, where the body lifts it.
fn waist_at(pat: &Pattern, b: Vec3) -> f32 {
    let side = b.x.abs() / (b.x * b.x + b.z * b.z).sqrt().max(1e-3);
    pat.waist - pat.dip * sstep(0.55, 0.95, side)
}

/// The edge of a waistband was cut on the bare skin: where that went over the navel it went up and in with it, a notch in
/// the middle of the front. There it takes the curve of the edge on both sides (least squares, a parabola across).
fn over_the_navel(c: &mut Cloth, pat: &Pattern, edge: &[bool], min: &[(Vec3, Vec3, f32)]) {
    let on: Vec<usize> = (0..c.v.len()).filter(|&i| edge[i] && c.v[i].b.z > 0.3 && c.v[i].b.x.abs() < 0.9 && (c.v[i].b.y - waist_at(pat, c.v[i].b)).abs() < 0.05).collect();
    let mut m = [[0.0f64; 6]; 3];
    for &i in on.iter().filter(|&&i| c.v[i].b.x.abs() > 0.34) {
        let (x, at) = (c.v[i].p.x as f64 * 10.0, c.v[i].p.to_array());
        let f = [1.0, x, x * x];
        for r in 0..3 {
            (0..3).for_each(|k| m[r][k] += f[r] * f[k]);
            (0..3).for_each(|k| m[r][3 + k] += f[r] * at[k] as f64);
        }
    }
    if m[0][0] < 6.0 {
        return;
    }
    for r in 0..3 {
        let d = m[r][r];
        if d.abs() < 1e-9 {
            return;
        }
        (0..6).for_each(|k| m[r][k] /= d);
        for q in (0..3).filter(|q| *q != r) {
            let f = m[q][r];
            (0..6).for_each(|k| m[q][k] -= f * m[r][k]);
        }
    }
    for &i in &on {
        // (higher or lower, further out or in, not sideways: the buckle of a belt goes by the cloth's own measure)
        let (p, x) = (c.v[i].p, c.v[i].p.x as f64 * 10.0);
        let [y, z] = [4, 5].map(|k| (m[0][k] + m[1][k] * x + m[2][k] * x * x) as f32);
        let q = p.lerp(Vec3::new(p.x, y, z), 1.0 - sstep(0.28, 0.55, c.v[i].b.x.abs()));
        // (and never in under the skin, or what is tucked in there)
        let (on, n, o) = min[i];
        c.v[i].p = q + n * (o - (q - on).dot(n)).max(0.0);
    }
}

/// Behind, a hem hangs from the seat as one cloth. Hung in few steps it was drawn in between the legs as a deep pleat, a dark
/// slot in the back of a cardigan: it is brought out to the line that spans the two halves, height by height, and what lay
/// folded in there is spread out.
fn span_the_seat(c: &mut Cloth, unit: f32) {
    const W: usize = 56;
    const H: usize = 40;
    let wide = 1.5 * unit;
    let on: Vec<usize> = (0..c.v.len()).filter(|&i| { let v = &c.v[i]; v.b.z < 0.1 && v.b.y < 1.3 && cut::arm(v.b) < 0.0 && v.p.x.abs() < wide }).collect();
    let (lo, hi) = on.iter().map(|&i| c.v[i].p.y).fold((f32::MAX, f32::MIN), |m, y| (m.0.min(y), m.1.max(y)));
    if on.len() < 100 || hi - lo < 1e-3 {
        return;
    }
    let near = c.near();
    let mut edge = vec![false; c.v.len()];
    c.loops().iter().flatten().for_each(|&i| edge[i as usize] = true);
    let mut free = vec![false; c.v.len()];
    on.iter().for_each(|&i| free[i] = true);
    let at = |q: Vec3| (((q.x / wide * 0.5 + 0.5) * (W - 1) as f32).clamp(0.0, W as f32 - 1.001), ((q.y - lo) / (hi - lo) * (H - 1) as f32).clamp(0.0, H as f32 - 1.001));
    let mut moved = vec![false; c.v.len()];
    for _ in 0..3 {
        // how far back the cloth stands, row by row, and the line that spans it
        let mut out = vec![[f32::MIN; W]; H];
        for t in c.tris.iter().filter(|t| t.iter().all(|&i| free[i as usize])) {
            let q = t.map(|i| c.v[i as usize].p);
            for (a, b) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5), (0.33, 0.33)] {
                let q = q[0] + (q[1] - q[0]) * a + (q[2] - q[0]) * b;
                let (x, y) = at(q);
                let z = &mut out[y.round() as usize][x.round() as usize];
                *z = z.max(-q.z);
            }
        }
        // (and how wide each row is)
        let mut half = [0.0f32; H];
        for (h, row) in half.iter_mut().zip(&out) {
            let on = |x: &usize| row[*x] > f32::MIN;
            let (a, b) = ((0..W).find(on).unwrap_or(W / 2), (0..W).rev().find(on).unwrap_or(W / 2));
            *h = (b - a) as f32 / (W - 1) as f32 * wide;
        }
        let mut line: Vec<Option<[f32; W]>> = out
            .iter()
            .map(|row| {
                let mut hull: Vec<(f32, f32)> = vec![];
                for (x, z) in row.iter().enumerate().filter(|x| *x.1 > f32::MIN).map(|(x, z)| (x as f32, *z)) {
                    while hull.len() > 1 {
                        let ((x0, z0), (x1, z1)) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                        if (z1 - z0) * (x - x0) > (z - z0) * (x1 - x0) {
                            break;
                        }
                        hull.pop();
                    }
                    hull.push((x, z));
                }
                (hull.len() > 1 && hull[hull.len() - 1].0 - hull[0].0 > W as f32 * 0.6).then(|| {
                    std::array::from_fn(|x| {
                        let x = (x as f32).clamp(hull[0].0, hull[hull.len() - 1].0);
                        let j = hull.iter().position(|h| h.0 >= x).unwrap_or(hull.len() - 1).max(1);
                        let ((x0, z0), (x1, z1)) = (hull[j - 1], hull[j]);
                        z0 + (z1 - z0) * (x - x0) / (x1 - x0)
                    })
                })
            })
            .collect();
        // (even from one row to the next)
        for _ in 0..6 {
            let (old, was) = (line.clone(), half);
            for y in 1..H - 1 {
                if let (Some(a), Some(b), Some(d)) = (&old[y - 1], &old[y], &old[y + 1]) {
                    line[y] = Some(std::array::from_fn(|x| (a[x] + 2.0 * b[x] + d[x]) * 0.25));
                    half[y] = (was[y - 1] + 2.0 * was[y] + was[y + 1]) * 0.25;
                }
            }
        }
        for &i in &on {
            let v = &mut c.v[i];
            let (x, y) = at(v.p);
            let (x0, y0) = (x as usize, y as usize);
            let (Some(a), Some(b)) = (&line[y0], &line[y0 + 1]) else { continue };
            let row = |l: &[f32; W]| l[x0] + (l[x0 + 1] - l[x0]) * (x - x0 as f32);
            let want = row(a) + (row(b) - row(a)) * (y - y0 as f32);
            // (from the seat down; the sides, where the cloth turns to the front, stay)
            let k = sstep(1.3, 0.6, v.b.y) * sstep(0.75, 0.4, v.p.x.abs() / (half[y0] + (half[y0 + 1] - half[y0]) * (y - y0 as f32)).max(1e-3));
            let deep = (want + v.p.z) * k;
            if deep > 0.0 {
                moved[i] |= deep > 0.004;
                v.p.z -= deep;
            }
        }
        for _ in 0..3 {
            let was = moved.clone();
            on.iter().for_each(|&i| moved[i] |= near[i].iter().any(|&j| was[j as usize]));
        }
        for _ in 0..24 {
            let old: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
            for &i in on.iter().filter(|&&i| moved[i]) {
                // (the hem is evened along itself)
                let of = near[i].iter().map(|&j| j as usize).filter(|&j| !edge[i] || edge[j]);
                let (sum, n) = of.fold((Vec3::ZERO, 0.0), |a, j| (a.0 + old[j], a.1 + 1.0));
                if n > 1.0 {
                    c.v[i].p = old[i].lerp(sum / n, 0.6);
                }
            }
        }
    }
}

/// Cloth hangs from the fullest part of the chest down to the waist, across the hollow under it. Hung in few steps it lay in
/// that hollow like a skin and was tucked in under the breast: dents that faced away from the sun, dark spots on every
/// shirt. The front is brought out towards the line that spans it (`k`: how far, the soft stuffs less).
fn span_the_chest(c: &mut Cloth, unit: f32, k: f32) {
    const W: usize = 48;
    const H: usize = 64;
    let front = |v: &Cv| v.b.z > 0.15 && v.b.x.abs() < 1.75 && (1.9..5.1).contains(&v.b.y) && cut::arm(v.b) < 0.0;
    let on: Vec<usize> = (0..c.v.len()).filter(|&i| front(&c.v[i])).collect();
    let (lo, hi) = on.iter().map(|&i| c.v[i].p.y).fold((f32::MAX, f32::MIN), |m, y| (m.0.min(y), m.1.max(y)));
    if on.len() < 100 || hi - lo < 1e-3 {
        return;
    }
    let wide = 1.8 * unit;
    let at = |q: Vec3| (((q.x / wide * 0.5 + 0.5) * (W - 1) as f32).clamp(0.0, W as f32 - 1.001), ((q.y - lo) / (hi - lo) * (H - 1) as f32).clamp(0.0, H as f32 - 1.001));
    // how far out the front stands, column by column
    let mut out = vec![[f32::MIN; H]; W];
    for t in c.tris.iter().filter(|t| t.iter().all(|&i| front(&c.v[i as usize]))) {
        let q = t.map(|i| c.v[i as usize].p);
        for (a, b) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.5, 0.0), (0.0, 0.5), (0.5, 0.5), (0.33, 0.33)] {
            let q = q[0] + (q[1] - q[0]) * a + (q[2] - q[0]) * b;
            let (x, y) = at(q);
            let z = &mut out[x.round() as usize][y.round() as usize];
            *z = z.max(q.z);
        }
    }
    // the line that spans each column
    let mut line: Vec<Option<[f32; H]>> = out
        .iter()
        .map(|col| {
            let mut hull: Vec<(f32, f32)> = vec![];
            for (y, z) in col.iter().enumerate().filter(|x| *x.1 > f32::MIN).map(|(y, z)| (y as f32, *z)) {
                while hull.len() > 1 {
                    let ((y0, z0), (y1, z1)) = (hull[hull.len() - 2], hull[hull.len() - 1]);
                    if (z1 - z0) * (y - y0) > (z - z0) * (y1 - y0) {
                        break;
                    }
                    hull.pop();
                }
                hull.push((y, z));
            }
            (hull.len() > 1 && hull[hull.len() - 1].0 - hull[0].0 > H as f32 * 0.5).then(|| {
                std::array::from_fn(|y| {
                    let y = (y as f32).clamp(hull[0].0, hull[hull.len() - 1].0);
                    let j = hull.iter().position(|h| h.0 >= y).unwrap_or(hull.len() - 1).max(1);
                    let ((y0, z0), (y1, z1)) = (hull[j - 1], hull[j]);
                    z0 + (z1 - z0) * (y - y0) / (y1 - y0)
                })
            })
        })
        .collect();
    // (even from one column to the next)
    for _ in 0..3 {
        let old = line.clone();
        for x in 1..W - 1 {
            if let (Some(a), Some(b), Some(d)) = (&old[x - 1], &old[x], &old[x + 1]) {
                line[x] = Some(std::array::from_fn(|y| (a[y] + 2.0 * b[y] + d[y]) * 0.25));
            }
        }
    }
    let mut eased: Vec<(usize, f32)> = vec![];
    for &i in &on {
        let v = &mut c.v[i];
        let (x, y) = at(v.p);
        let (x0, y0) = (x as usize, y as usize);
        let (Some(a), Some(b)) = (&line[x0], &line[x0 + 1]) else { continue };
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let z = (a[y0] * (1.0 - fy) + a[y0 + 1] * fy) * (1.0 - fx) + (b[y0] * (1.0 - fy) + b[y0 + 1] * fy) * fx;
        let share = k * sstep(2.0, 2.7, v.b.y) * (1.0 - sstep(4.4, 5.0, v.b.y)) * (1.0 - sstep(1.15, 1.6, v.b.x.abs())) * sstep(0.2, 0.55, v.b.z);
        v.p.z += (z - v.p.z).clamp(0.0, 0.06) * share;
        eased.push((i, share / k));
    }
    // (what was tucked in there comes out puckered: eased, never back in towards the skin)
    let near = c.near();
    c.loops().iter().flatten().for_each(|&e| eased.iter_mut().filter(|x| x.0 == e as usize).for_each(|x| x.1 = 0.0));
    for _ in 0..8 {
        let was: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        for &(i, share) in eased.iter().filter(|x| x.1 > 0.0 && !near[x.0].is_empty()) {
            let m = near[i].iter().map(|&j| was[j as usize]).sum::<Vec3>() / near[i].len() as f32;
            let q = was[i].lerp(m, 0.6 * share);
            c.v[i].p = Vec3::new(q.x, q.y, q.z.max(was[i].z - 0.0004));
        }
    }
}

/// How far a place lies outside the neck opening.
pub fn neck_field(b: Vec3, [r, scoop, vee]: [f32; 3]) -> f32 {
    let d = b - Vec3::new(0.0, 5.72, 0.10);
    let l = d.length();
    let front = (d.z / l.max(1e-4)).max(0.0);
    // (behind it lies on the top of the spine, two fingers higher: the round alone, on a back that slopes away from the
    // neck, dips there in a V)
    let behind = (-d.z / l.max(1e-4)).max(0.0);
    let mut f = l - r * (1.0 + scoop * front * front * 2.0 - 0.36 * behind * behind * behind);
    if vee > 0.0 && b.z > 0.3 {
        // two straight edges from the sides of the neck to the point of the V
        let y = (b.y - (5.55 - vee)) / vee;
        f = f.min(if y > 0.0 { b.x.abs() - r * 0.92 * y } else { -y * vee + b.x.abs() });
    }
    // (no higher than the throat: the round would leave a scrap under the chin)
    f.min(5.98 - b.y)
}

/// One garment cut and hung.
pub struct Made {
    pub cloth: Cloth,
    pub touch: Vec<Option<Touch>>,
    pub ws: Vec<W>,
    /// the skin it covers
    pub cover: Vec<bool>,
}

impl Made {
    /// Cut away what lies where `f` is below zero, along a clean line; what is left keeps its weights.
    pub fn trim(&mut self, f: impl Fn(&Cv) -> f32) {
        let was: Vec<(Vec3, W)> = self.cloth.v.iter().zip(&self.ws).map(|(v, w)| (v.p, *w)).collect();
        self.cloth.trim(f);
        self.ws = self.cloth.v.iter().map(|v| was.iter().min_by(|a, b| (a.0 - v.p).length_squared().total_cmp(&(b.0 - v.p).length_squared())).map_or(W::default(), |x| x.1)).collect();
        self.touch = vec![None; self.cloth.v.len()];
    }

    /// Lay it over the skirts it hangs on: everywhere just outside them, seen from the middle of the body (at depth `zc`).
    /// Above the hips (`hip`) it lies on the body as it was cut.
    pub fn lie_over(&mut self, under: &[&super::Piece], zc: f32, hip: f32) {
        const TURN: usize = 120;
        const DY: f32 = 0.014;
        let base = &pack().base;
        let low = under.iter().flat_map(|p| &p.pos).map(|q| q.y).fold(f32::MAX, f32::min) - 2.0 * DY;
        let high = self.cloth.v.iter().map(|v| v.p.y).fold(f32::MIN, f32::max) + 2.0 * DY;
        let rows = ((high - low) / DY).ceil().max(2.0) as usize;
        let mut far = vec![[0.0f32; TURN]; rows];
        let turn = |q: Vec3| (q.x.atan2(q.z - zc) / std::f32::consts::TAU + 0.5) * TURN as f32;
        for p in under {
            for t in &p.tris {
                let t = t.map(|i| i as usize);
                if t.iter().any(|&i| cut::arm(base[p.refs[i][0] as usize]) > 0.0) {
                    continue;
                }
                for i in 0..=5 {
                    for j in 0..=5 - i {
                        let (a, b) = (i as f32 / 5.0, j as f32 / 5.0);
                        let q = p.pos[t[0]] * a + p.pos[t[1]] * b + p.pos[t[2]] * (1.0 - a - b);
                        let (k, r) = ((q.y - low) / DY, q.x.hypot(q.z - zc));
                        // (wide sleeves hang beside the hips: no skirt is so wide so high up)
                        if k >= 0.0 && (k as usize) < rows && r < 0.27 + 0.6 * (hip - q.y).max(0.0) {
                            let far = &mut far[k as usize][turn(q) as usize % TURN];
                            *far = far.max(r);
                        }
                    }
                }
            }
        }
        // (over its folds, not into each: the widest near by, then even)
        for round in 0..5 {
            let o = far.clone();
            for k in 0..rows {
                for i in 0..TURN {
                    let near = [o[k][i], o[k][(i + 1) % TURN], o[k][(i + TURN - 1) % TURN], o[k.saturating_sub(1)][i], o[(k + 1).min(rows - 1)][i]];
                    far[k][i] = if round < 2 { near.iter().copied().fold(0.0, f32::max) } else { (near[0] * 2.0 + near[1] + near[2] + near[3] + near[4]) / 6.0 };
                }
            }
        }
        for v in &mut self.cloth.v {
            let (k, i) = (((v.p.y - low) / DY - 0.5).clamp(0.0, (rows - 1) as f32), (turn(v.p) - 0.5).rem_euclid(TURN as f32));
            let (k0, i0) = (k as usize, i as usize % TURN);
            let row = |k: usize| far[k][i0] + (far[k][(i0 + 1) % TURN] - far[k][i0]) * i.fract();
            let want = row(k0) + (row((k0 + 1).min(rows - 1)) - row(k0)) * k.fract();
            let r = v.p.x.hypot(v.p.z - zc);
            if want > 0.0 && r > 1e-4 {
                let s = r + (r.clamp(want + 0.006, want + 0.016) - r) * sstep(hip + 0.02, hip - 0.06, v.p.y);
                let s = s / r;
                (v.p.x, v.p.z) = (v.p.x * s, zc + (v.p.z - zc) * s);
            }
        }
        // It goes where they go: moved by weights of its own, a skirt came through an apron in patches at every step.
        const NEAR: f32 = 0.03;
        let cell = |q: Vec3| (q / NEAR).floor().as_ivec3();
        let mut at = std::collections::HashMap::<glam::IVec3, Vec<(Vec3, &W)>>::new();
        for p in under {
            for ((q, w), r) in p.pos.iter().zip(&p.weights).zip(&p.refs) {
                if cut::arm(base[r[0] as usize]) <= 0.0 && q.y < hip + 0.1 {
                    at.entry(cell(*q)).or_default().push((*q, w));
                }
            }
        }
        for (v, w) in self.cloth.v.iter().zip(self.ws.iter_mut()) {
            let own = sstep(hip - 0.06, hip + 0.02, v.p.y);
            if own >= 1.0 {
                continue;
            }
            let c = cell(v.p);
            let near: Vec<&(Vec3, &W)> = (0..125).filter_map(|i| at.get(&(c + glam::IVec3::new(i % 5 - 2, i / 5 % 5 - 2, i / 25 - 2)))).flatten().collect();
            let Some(d) = near.iter().map(|q| q.0.distance(v.p)).min_by(f32::total_cmp) else { continue };
            let of = |q: Vec3| (-((q.distance(v.p) - d) / 0.012).powi(2)).exp();
            let sum: f32 = near.iter().map(|q| of(q.0)).sum();
            let mut m = w.scaled(own);
            near.iter().filter(|q| of(q.0) > 0.01).for_each(|q| m.mix(q.1, (1.0 - own) * of(q.0) / sum));
            *w = m.limited();
        }
    }
}

fn sample3(k: &[f32; 3], t: f32) -> f32 {
    let t = t.clamp(0.0, 2.0);
    if t < 1.0 { k[0] + (k[1] - k[0]) * t } else { k[1] + (k[2] - k[1]) * (t - 1.0) }
}

/// Cut a garment to a pattern and hang it, in about `count` vertices.
pub fn make(ward: &Wardrobe, pat: &Pattern, count: usize, seed: u64) -> Made {
    let (b, p) = (ward.body, pack());
    let u = b.unit;
    let trunk = pat.waist > 6.0;
    let hangs = pat.leg.is_none();
    // --- what of the skin it lies on
    let keep = |q: Vec3| -> f32 {
        let mut f = 5.0f32;
        if q.y > 6.35 {
            return -1.0;
        }
        let past = cut::arm(q);
        if trunk {
            f = f.min(neck_field(q, pat.neck));
            if pat.sleeve > 0.0 {
                if past > 0.0 {
                    f = f.min(pat.sleeve - cut::arm_at(q).0);
                }
            } else {
                f = f.min(-past + 0.02 - pit(q.y));
            }
        } else {
            f = f.min(waist_at(pat, q) - q.y).min(-past);
        }
        f = f.min(match pat.leg {
            Some(l) => q.y - l,
            None if past > 0.0 => 5.0,
            None => q.y - pat.hem.max(HIPS),
        });
        f
    };
    let mut c = Cloth::from_skin(b, keep);
    // (coarse first, then the edges, then fine: the edges come out even)
    let coarse = if count < 1500 { 0.062 } else { 0.034 };
    c.refine(coarse);
    // --- seams and edges
    c.score(|v| v.b.x);
    if trunk && pat.sleeve > 0.0 {
        c.score(|v| if cut::arm(v.b) > -0.01 { let (_, a) = cut::arm_at(v.b); if a.abs() > 1.6 { a.sin() } else { f32::NAN } } else { f32::NAN });
    }
    if trunk && count > 1500 {
        // over the shoulders, where front and back meet
        c.score(|v| if v.b.y > 4.7 && cut::arm(v.b) < 0.05 { cut::girth(v.b).abs() - 0.25 } else { f32::NAN });
    }
    if trunk && pat.sleeve > 0.0 {
        // (the armhole last: a line laid after it drew its places aside, and a sleeve of another colour had a notch there)
        c.score(|v| cut::arm(v.b));
    }
    if pat.leg.is_some() {
        c.score(|v| if v.b.y < -0.1 { let a = cut::leg_turn(v.b); if a.abs() > 1.6 { a.sin() } else { f32::NAN } } else { f32::NAN });
    }
    if trunk {
        c.trim(|v| neck_field(v.b, pat.neck));
        if pat.sleeve > 0.0 {
            c.trim(|v| if cut::arm(v.b) > 0.0 { pat.sleeve - cut::arm_at(v.b).0 } else { 1.0 });
        } else {
            c.trim(|v| -cut::arm(v.b) - pit(v.b.y));
        }
    } else {
        c.trim(|v| waist_at(pat, v.b) - v.b.y);
    }
    match pat.leg {
        Some(l) => c.trim(|v| v.b.y - l),
        None => c.trim(|v| if cut::arm(v.b) > 0.0 { 1.0 } else { v.b.y - pat.hem.max(HIPS) }),
    }
    if let Some([top, bottom, w0, w1]) = pat.open {
        c.part(|v| v.b.x.abs() < 1e-4 && v.b.z > 0.3 && v.b.y < top + 0.02 && v.b.y > bottom - 0.02);
        if w0.max(w1) > 0.0 {
            c.trim(|v| {
                let k = ((top - v.b.y) / (top - bottom).max(0.1)).clamp(0.0, 1.0);
                (v.b.x.abs() - (w0 + (w1 - w0) * k)).max(bottom - v.b.y).max(0.3 - v.b.z).max(v.b.y - top - 0.3)
            });
        }
    }
    // --- how far out it is cut
    let thick: Vec<Vec3> = ward.soft.iter().zip(&ward.soft_n).zip(&ward.out).map(|((q, n), o)| *q + *n * *o).collect();
    let zc = 0.35 * u;
    let (y0, y1) = (0.35 * u, b.at("neck_01").y);
    let dy = 0.2 * u;
    let s = Sections::new(&thick, zc, y0, y1, dy);
    let rows = s.raw.len();
    let mut reach = vec![[0.0f32; BINS]; rows];
    let slope = pat.fall * dy;
    // (below the shoulder blades; the chest is where hanging starts)
    let chest = b.at("upperarm_l").y - 0.4 * u;
    for k in (0..rows).rev() {
        let y = y0 + k as f32 * dy;
        for i in 0..BINS {
            let r = s.hull[k][i] + (s.raw[k][i] - s.hull[k][i]) * pat.hug + pat.ease * u;
            let above = if k + 1 < rows && y < chest && trunk { reach[k + 1][i] - slope } else { 0.0 };
            reach[k][i] = r.max(above);
        }
        // (a smooth outline)
        for _ in 0..3 {
            let r = reach[k];
            for i in 0..BINS {
                reach[k][i] = r[i].max(0.25 * r[(i + 1) % BINS] + 0.5 * r[i] + 0.25 * r[(i + BINS - 1) % BINS]);
            }
        }
    }
    let radial = |q: Vec3| ((q.x * q.x + (q.z - zc) * (q.z - zc)).sqrt(), q.x.atan2(q.z - zc));
    let joints = |s: &str| ["upperarm", "lowerarm", "hand", "thigh", "calf", "foot"].map(|n| b.at(&format!("{n}_{s}")));
    let (jl, jr) = (joints("l"), joints("r"));
    let sn = |v: &Cv, f: &[Vec3]| (0..3).map(|j| f[v.r[j] as usize] * v.w[j]).sum::<Vec3>();
    let so = |v: &Cv| (0..3).map(|j| ward.out[v.r[j] as usize] * v.w[j]).sum::<f32>();
    let push_to = |q: Vec3, axis: Vec3, r: f32| {
        let d = q - axis;
        let l = d.length().max(1e-5);
        axis + d * (r.max(l) / l)
    };
    let cut_at = |v: &Cv| -> Vec3 {
        let skin = sn(v, &ward.soft);
        let n = sn(v, &ward.soft_n).normalize_or(Vec3::Y);
        let out = so(v);
        let past = cut::arm(v.b);
        let j = if v.b.x > 0.0 { &jl } else { &jr };
        let drawn = if past < 0.0 && trunk { pat.band[1] * (1.0 - sstep(0.0, pat.full, v.b.y - pat.hem - pat.band[0])) } else { 0.0 };
        // (a waistband, or a belt round what is loose)
        let drawn = if pat.leg.is_some() && pat.cinch > 0.0 { drawn.max((-((v.b.y - pat.cinch) / 0.30).powi(2)).exp()) } else { drawn };
        let mut q = skin + n * (out + 0.4 * pat.ease * u * (1.0 - 0.9 * drawn));
        if past > -0.3 && v.b.y > 1.0 {
            // the sleeve
            let (t, _) = cut::arm_at(v.b);
            let (k, axis) = if t < cut::T_ELBOW { (t / cut::T_ELBOW, j[0].lerp(j[1], t / cut::T_ELBOW)) } else { let f = (t - cut::T_ELBOW) / (cut::T_WRIST - cut::T_ELBOW); (1.0 + f, j[1].lerp(j[2], f)) };
            let r = sample3(&pat.arm_r, k) * u;
            let k = sstep(0.0, 0.9, past);
            q = q.lerp(push_to(q, axis, r.max(1e-4)), k);
        } else if v.b.y < 1.2 && pat.leg.is_some() {
            let (hip, knee) = (j[3], j[4]);
            let (k, axis) = if skin.y > knee.y { let f = ((hip.y - skin.y) / (hip.y - knee.y)).clamp(0.0, 1.0); (f, hip.lerp(knee, f)) } else { let f = ((knee.y - skin.y) / (knee.y - j[5].y)).clamp(0.0, 1.1); (1.0 + f, knee.lerp(j[5], f)) };
            let axis = Vec3::new(axis.x, skin.y, axis.z);
            let r = sample3(&pat.leg_r, k) * u;
            q = q.lerp(push_to(q, axis, r.max(1e-4)), sstep(0.4, -1.0, v.b.y));
        }
        if past < 0.3 && v.b.y > -0.5 {
            let (r, a) = radial(q);
            let want = Sections::at(&reach, y0, dy, q.y, a);
            let k = (1.0 - sstep(4.0, 5.0, v.b.y)) * (1.0 - sstep(-0.1, 0.3, past)) * if pat.leg.is_some() { sstep(-0.4, 0.5, v.b.y) } else { 1.0 };
            let drawn = pat.band[1] * (1.0 - sstep(0.0, pat.full, v.b.y - pat.hem - pat.band[0]));
            let belt = if pat.cinch > 0.0 { (-((v.b.y - pat.cinch) / 0.30).powi(2)).exp() } else { 0.0 };
            // (close up under the arm: what is crammed in there comes out as a flap when the arm swings)
            let pit = sstep(2.2, 3.5, v.b.y) * a.sin().powi(4);
            let r2 = r + (want.max(r) - r) * k * (1.0 - 0.92 * drawn.max(belt)) * (1.0 - 0.85 * pit);
            if r > 1e-4 {
                q = Vec3::new(q.x * r2 / r, q.y, zc + (q.z - zc) * r2 / r);
            }
        }
        q
    };
    let mut placed: Vec<Vec3> = c.v.iter().map(cut_at).collect();
    if pat.tube > 0.0 && pat.sleeve > 3.0 {
        straight_sleeves(&c, &mut placed, pat, [&jl, &jr], u);
    }
    c.v.iter_mut().zip(placed).for_each(|(v, q)| v.p = q);
    // --- what hangs below the hips
    if hangs && pat.hem < HIPS.min(pat.waist) - 0.05 {
        let from = pat.hem.max(HIPS);
        let hip_y = |y: f32| {
            // base height to this body's: the hip, the knee and the ground
            let k = [(cut_y("hip"), b.at("thigh_l").y), (cut_y("knee"), b.at("calf_l").y), (cut_y("foot"), b.at("foot_l").y)];
            if y > k[1].0 { k[1].1 + (y - k[1].0) / (k[0].0 - k[1].0) * (k[0].1 - k[1].1) } else { k[2].1 + (y - k[2].0) / (k[1].0 - k[2].0) * (k[1].1 - k[2].1) }
        };
        let deep = from - pat.hem;
        let rows = ((hip_y(from) - hip_y(pat.hem)) / (coarse * 0.9)).ceil().max(1.0) as usize;
        let top: f32 = {
            let on: Vec<f32> = c.v.iter().filter(|v| (v.b.y - from).abs() < 0.02 && cut::arm(v.b) < 0.0).map(|v| v.p.y).collect();
            on.iter().sum::<f32>() / on.len().max(1) as f32
        };
        let down = move |y: f32| top - (hip_y(from) - hip_y(y));
        c.hang(from, |_| pat.hem, rows, |v, y| {
            let (r, a) = radial(v.p);
            let k = (from - y) / deep.max(1e-3);
            // (it falls from the widest place above it, and clears both legs)
            let mut want = r;
            let yy = down(y);
            let mut h = down(from);
            while h > yy {
                want = want.max(Sections::at(&reach, y0, dy, h, a));
                h -= dy;
            }
            let fold = if pat.gather > 0.0 { (a * pat.gather + (a * 3.0 + seed as f32).sin() * 1.3).cos() * (0.25 + pat.flare * 0.16) * k.min(0.5) * u } else { 0.0 };
            let r = want + pat.flare * u * k + fold;
            let yy = yy + (v.p.y - top) * (1.0 - k);
            Vec3::new(a.sin() * r, yy, zc + a.cos() * r)
        });
    }
    // as fine as the count allows (the skin it was cut from is finer than a person in a crowd needs: thinned out first,
    // but for the sleeve seams, where the flat pattern parts)
    let thin = c.tris.len() > count * 3;
    if thin {
        let pos: Vec<[f32; 3]> = c.v.iter().map(|v| v.p.to_array()).collect();
        let mut lock: Vec<bool> = c.v.iter().map(|v| pat.sleeve > 0.0 && trunk && cut::arm(v.b).abs() < 2e-3).collect();
        if let Some([top, bottom, w0, w1]) = pat.open.filter(|o| o[1] > pat.hem + 0.3) {
            // (and an opening that ends above the hem, which would close up from below: every other place of its edge stays)
            for (k, &i) in c.loops().iter().flatten().enumerate() {
                let b = c.v[i as usize].b;
                if k % 2 == 0 && b.z > 0.3 && b.x.abs() < w0.max(w1) + 0.03 && b.y < top && b.y > bottom - 0.05 {
                    lock[i as usize] = true;
                }
            }
        }
        let idx: Vec<u32> = c.tris.iter().flatten().copied().collect();
        if let Ok(a) = meshopt::VertexDataAdapter::new(bytemuck::cast_slice(&pos), 12, 0) {
            let out = meshopt::simplify_with_locks(&idx, &a, &lock, count * 3 / 2 * 3, 0.03, meshopt::SimplifyOptions::None, None);
            c.tris = out.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
            c.compact();
        }
    }
    let area: f32 = c.tris.iter().map(|t| { let q = t.map(|i| c.v[i as usize].p); (q[1] - q[0]).cross(q[2] - q[0]).length() * 0.5 }).sum();
    let len = (area / (0.866 * count as f32)).sqrt() * if thin { 2.1 } else { 1.32 };
    c.refine(len);
    // (how far inside the cloth a place is where the fronts fall away)
    let away = |q: Vec3| {
        let Some([y, w]) = pat.away else { return 1.0 };
        let k = ((y - q.y) / (y - pat.hem)).max(0.0);
        // (nearly straight down from the button, then round into the hem)
        (q.x.abs() - w * (0.30 * k + 0.70 * k.powi(4))).max(q.y - y).max(0.3 - q.z)
    };
    if pat.away.is_some() {
        c.trim(|v| away(v.b));
    }
    // --- a smooth cut: the body's small forms (a navel, a shoulder blade) are not in the cloth
    let near = c.near();
    let mut edge = vec![false; c.v.len()];
    c.loops().iter().flatten().for_each(|&i| edge[i as usize] = true);
    let min: Vec<(Vec3, Vec3, f32)> = c.v.iter().map(|v| (sn(v, &ward.soft), sn(v, &ward.soft_n).normalize_or(Vec3::Y), so(v) + pat.hand.gap)).collect();
    if !trunk {
        over_the_navel(&mut c, pat, &edge, &min);
    }
    for _ in 0..(8.0 * (0.016 / len).max(0.5)) as usize {
        let y: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        for i in 0..y.len() {
            if edge[i] || near[i].is_empty() {
                continue;
            }
            let m = near[i].iter().map(|&j| y[j as usize]).sum::<Vec3>() / near[i].len() as f32;
            let mut q = y[i].lerp(m, 0.6);
            if c.v[i].hang == 0.0 {
                let (s, n, o) = min[i];
                let d = (q - s).dot(n);
                if d < o {
                    q += n * (o - d);
                }
            }
            c.v[i].p = q;
        }
    }
    // --- hang it
    let mut ws: Vec<W> = c.v.iter().map(|v| cut::weights(v, ward.w, b, pat.swing)).collect();
    // (a shirt or a T-shirt is one cloth before both legs as well: passing from one to the other within a hand's width,
    // half of its hem stood five centimetres over the other half at every step. The few triangles of somebody in a crowd
    // have to keep to the legs)
    let heavy = if pat.gather == 0.0 && pat.sleeve > 0.0 && pat.hem < -1.0 && pat.hand.stiff >= 0.45 {
        1.0
    } else if count > 1000 && trunk && pat.leg.is_none() && pat.gather == 0.0 && (-1.0..0.6).contains(&pat.hem) {
        if pat.away.is_some() { 1.0 } else { 0.6 }
    } else {
        0.0
    };
    // (open down the front, all of it hangs from the back: a cardigan's folded over itself in the middle when its wearer stood
    // on one leg)
    let one_back = heavy == 0.6 && pat.open.is_some_and(|o| o[1] < pat.hem);
    // (what hangs to the knee or lower, close up)
    let even = count > 1000 && pat.leg.is_none() && pat.hem < -1.9;
    if hangs {
        lean_on_legs(&c, ward, &mut ws, false, heavy, even, pat.away.is_some(), one_back);
    }
    if trunk && pat.sleeve > 0.0 {
        // (under the arm cloth passes from the trunk to the sleeve by degrees: a swinging arm would tear a flap out of it)
        let near = c.near();
        let pit: Vec<(usize, f32)> = c.v.iter().enumerate().map(|(i, v)| (i, (1.0 - sstep(0.8, 1.5, cut::arm(v.b).abs())) * sstep(2.0, 2.9, v.b.y) * (1.0 - sstep(4.8, 5.4, v.b.y)))).filter(|x| x.1 > 0.0 && !near[x.0].is_empty()).collect();
        for _ in 0..(38.0 * (c.v.len() as f32 / 4000.0).sqrt().clamp(0.3, 2.0)) as usize {
            let old = ws.clone();
            for &(i, k) in &pit {
                let mut w = old[i].scaled(1.0 - 0.7 * k);
                near[i].iter().for_each(|&j| w.mix(&old[j as usize], 0.7 * k / near[i].len() as f32));
                ws[i] = w.limited();
            }
        }
    }
    // (a wide sleeve falls on the wrist and hangs from it: held to its cut, its end stood round the hand like a hoop)
    let cuffed = if pat.arm_r[2] > 0.7 && count > 1000 { 0.08 } else { 0.8 };
    let hold: Vec<f32> = c
        .v
        .iter()
        .map(|v| {
            if trunk {
                // the neckline keeps its place
                let hem = if pat.tuck && v.hang == 0.0 && cut::arm(v.b) < 0.0 { 1.0 - sstep(0.0, 0.3, v.b.y - pat.hem) } else { 0.0 };
                let belt = if pat.cinch > 0.0 && cut::arm(v.b) < 0.0 && v.hang == 0.0 { 0.9 * (-((v.b.y - pat.cinch) / 0.20).powi(2)).exp() } else { 0.0 };
                // (nor does a cuff crumple over the hand: the sleeve's folds end above it)
                let cuff = if pat.sleeve > 3.6 && cut::arm(v.b) > 0.0 { cuffed * (1.0 - sstep(0.15, 0.75, pat.sleeve - cut::arm_at(v.b).0)) } else { 0.0 };
                (0.9 * (1.0 - sstep(0.0, 0.35, neck_field(v.b, pat.neck)))).max(hem).max(belt).max(cuff)
            } else {
                1.0 - sstep(0.0, 0.5, pat.waist - v.b.y)
            }
        })
        .collect();
    let slack = pat.slack;
    let size = |c: &Cloth, x: u32, y: u32| -> f32 {
        let (p, q) = (&c.v[x as usize], &c.v[y as usize]);
        let m = (p.b + q.b) * 0.5;
        let d = q.b - p.b;
        let l = d.length().max(1e-6);
        if cut::arm(m) > 0.1 && m.y > 1.0 {
            let (t0, t1) = (cut::arm_at(p.b).0, cut::arm_at(q.b).0);
            1.0 + slack[0] * ((t1 - t0) / l).powi(2).min(1.0) * sstep(0.0, 0.8, cut::arm(m))
        } else if m.y < 0.0 && pat.leg.is_some() {
            1.0 + slack[1] * (d.y / l).powi(2) * (0.4 + 1.6 * sstep(-4.5, -7.2, m.y))
        } else {
            // (what is worn loose falls straight from the shoulder blades: cloth to spare pleated across the seat)
            let loose = if pat.tuck { 1.0 } else { 0.2 + 0.8 * sstep(1.2, 2.6, m.y) };
            1.0 + slack[2] * loose * (d.y / l).powi(2) * (1.0 - sstep(4.0, 5.0, m.y))
        }
    };
    let touch = drape::hang(&mut c, ward.form(), &ws, &hold, size, &pat.hand, seed);
    if trunk && count > 1000 && pat.arm_r[2] > 0.7 {
        soft_sleeves(&mut c, &edge);
    }
    if pat.bag > 0.0 {
        bag_sleeves(&mut c, ward.body, pat.bag);
    }
    // (not what stands open in front: it hangs from the chest by itself, and its edges would bend)
    if trunk && count > 1500 && pat.open.is_none() {
        span_the_chest(&mut c, u, if pat.hand.stiff < 0.24 { 0.65 } else { 0.8 });
    }
    if heavy > 0.0 && !pat.tuck {
        span_the_seat(&mut c, u);
    }
    // (hanging it slid it over the body: at the hips, where a step folds everything, each layer moves as the body does
    // right where it came to lie, so that one does not fold through the other)
    let was: Vec<drape::Move> = ws.iter().map(|w| drape::blend(w, &ward.form().bones)).collect();
    lean_on_legs(&c, ward, &mut ws, true, heavy, even, pat.away.is_some(), one_back);
    if pat.away.is_some() {
        // (each front follows the leg under it by degrees, or the edge between them stands in steps)
        let near = c.near();
        let front: Vec<(usize, f32)> = c.v.iter().enumerate().map(|(i, v)| (i, 1.0 - sstep(0.25, 0.9, away(v.b)))).filter(|x| x.1 > 0.0 && !near[x.0].is_empty()).collect();
        for _ in 0..(24.0 * (c.v.len() as f32 / 4000.0).sqrt().clamp(0.3, 2.0)) as usize {
            let old = ws.clone();
            for &(i, k) in &front {
                let mut w = old[i].scaled(1.0 - 0.7 * k);
                near[i].iter().for_each(|&j| w.mix(&old[j as usize], 0.7 * k / near[i].len() as f32));
                ws[i] = w.limited();
            }
        }
    }
    if even {
        at_one(&mut c, &was, &mut ws);
    }
    for ((v, w), m) in c.v.iter_mut().zip(&ws).zip(&was) {
        let now = drape::blend(w, &ward.form().bones);
        v.p = now.m.inverse() * (m.m * v.p + m.t - now.t);
    }
    if trunk && pat.sleeve > 0.0 {
        even_seam(&mut c);
    }
    straighten(&mut c);
    if pat.leg.is_none() && pat.gather == 0.0 && pat.hem < -4.0 && count > 1000 {
        plumb(&mut c);
        // (a lap of a few millimetres was left here and there: a dark speck on a pale robe)
        let mut at: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        unfold(&c, &mut at);
        c.v.iter_mut().zip(at).for_each(|(v, p)| v.p = p);
    }
    if pat.leg.is_some_and(|l| l < -7.35) && pat.leg_r[2] > 0.0 {
        // (long trousers are cut lower behind: the hem breaks on the shoe in front and hangs over its heel)
        for v in c.v.iter_mut().filter(|v| v.b.y < -6.0) {
            let behind = 0.5 - 0.5 * cut::leg_turn(v.b).cos();
            v.p.y -= (0.03 + 0.19 * behind) * u * sstep(-6.0, -7.4, v.b.y);
        }
    }
    // --- the skin it covers
    let cover = (0..p.base.len())
        .map(|i| {
            if p.ring[i].is_empty() {
                return false;
            }
            let q = p.base[i];
            if away(q) < 0.15 {
                return false;
            }
            if keep(q) > 0.0 && pat.open.is_none_or(|[t, bt, w0, w1]| q.z < 0.3 || q.y > t || q.y < bt || q.x.abs() > w0.max(w1)) {
                return true;
            }
            // under what hangs: the seat and the thighs, well above the hem
            // (the shins stay under a long robe: when it swung up, there were two shoes with nothing in them)
            hangs && cut::arm(q) < 0.0 && q.y > SHINS && q.y <= pat.hem.max(HIPS) && q.y > pat.hem + if pat.gather > 0.0 { 1.4 } else { 0.25 } && pat.open.is_none_or(|o| o[1] > pat.hem || q.z < 0.0)
        })
        .collect();
    Made { cloth: c, touch, ws, cover }
}

/// What hangs to the shins is drawn straight by its own weight: from the hip to where the hem swings out it bends round the
/// body but hardly along its fall. It had ripples across, as of a curtain pushed together, and hollows under the thighs that
/// lay in their own shade. Places go out to the line between what is over and under them, and hardly ever in (towards the
/// legs).
fn plumb(c: &mut Cloth) {
    let near = c.near();
    // (how far each hangs free: by degrees from the hip)
    let free: Vec<(usize, f32)> = c.v.iter().enumerate().filter(|(i, v)| v.hang > 0.0 && !near[*i].is_empty()).map(|(i, v)| (i, sstep(0.0, 0.8, v.hang))).collect();
    let at: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
    let pull: Vec<Vec<(u32, f32, bool)>> = free
        .iter()
        .map(|&(i, _)| near[i].iter().map(|&j| (j, (at[j as usize] - at[i]).normalize_or_zero().y)).map(|(j, y)| (j, y.powi(6), y > 0.0)).filter(|x| x.1 > 0.05).collect())
        .collect();
    for _ in 0..40 {
        let old: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        let out = c.normals();
        for (&(i, k), pull) in free.iter().zip(&pull) {
            let side = |over: bool| {
                let (s, a) = pull.iter().filter(|x| x.2 == over).fold((Vec3::ZERO, 0.0f32), |(s, a), x| (s + old[x.0 as usize] * x.1, a + x.1));
                (a > 0.0).then(|| s / a)
            };
            let (Some(a), Some(b)) = (side(true), side(false)) else { continue };
            // (on the line between the two, at its own height)
            let t = ((old[i].y - b.y) / (a.y - b.y).max(1e-4)).clamp(0.0, 1.0);
            let d = b.lerp(a, t) - old[i];
            let n = Vec3::new(out[i].x, 0.0, out[i].z).normalize_or_zero();
            let d = n * d.dot(n);
            c.v[i].p += d * (0.6 * k * if d.dot(n) > 0.0 { 1.0 } else { 0.3 });
        }
    }
}

/// The laps themselves (`at_one`) are spread out: a place whose cloth faces another way than all of the cloth within two
/// centimetres of it goes, with those round it, between its neighbours, until it lies flat.
fn unfold(c: &Cloth, at: &mut [Vec3]) {
    let near = c.near();
    let mut edge = vec![false; at.len()];
    c.loops().iter().flatten().for_each(|&i| edge[i as usize] = true);
    let low: Vec<bool> = c.v.iter().map(|v| v.hang > 0.0 && v.b.y < -0.6).collect();
    let mut moved = vec![false; at.len()];
    for _ in 0..12 {
        // (each cell and those round it: the way all of the cloth there faces)
        let cell = |p: Vec3| (p / 0.02).floor().as_ivec3();
        let mut all: HashMap<glam::IVec3, Vec3> = HashMap::new();
        let mut faces = vec![];
        for t in c.tris.iter().filter(|t| t.iter().all(|&i| low[i as usize])) {
            let q = t.map(|i| at[i as usize]);
            let f = (q[1] - q[0]).cross(q[2] - q[0]);
            let mid = cell((q[0] + q[1] + q[2]) / 3.0);
            *all.entry(mid).or_default() += f;
            faces.push((t, f, mid));
        }
        let mut any = false;
        for (t, f, mid) in faces {
            let sum: Vec3 = (0..27).filter_map(|d| all.get(&(mid + glam::IVec3::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1)))).sum();
            if f.dot(sum) < 0.35 * f.length() * sum.length() {
                any = true;
                for &i in t {
                    moved[i as usize] = true;
                    near[i as usize].iter().for_each(|&j| moved[j as usize] = true);
                }
            }
        }
        if !any {
            break;
        }
        for _ in 0..10 {
            let old = at.to_vec();
            for i in (0..at.len()).filter(|&i| moved[i] && low[i]) {
                // (the hem's edge is evened along itself)
                let of = near[i].iter().map(|&j| j as usize).filter(|&j| !edge[i] || edge[j]);
                let (sum, n) = of.fold((Vec3::ZERO, 0.0), |a, j| (a.0 + old[j], a.1 + 1.0));
                if n > 1.0 {
                    at[i] = old[i].lerp(sum / n, 0.6);
                }
            }
        }
    }
}

/// What hangs below the hips moves alike where it lies in one place. The pattern of a skirt comes from a body with two legs:
/// behind and in front, what is cut between them ends up as a lap of a few millimetres, whose one side went with the left
/// leg and the other with the right. At every step it was pulled open, a row of black slits down the back of a kimono.
fn at_one(c: &mut Cloth, was: &[drape::Move], ws: &mut [W]) {
    const REACH: f32 = 0.018;
    let mut at: Vec<Vec3> = c.v.iter().zip(was).map(|(v, m)| m.m * v.p + m.t).collect();
    unfold(c, &mut at);
    for ((v, m), p) in c.v.iter_mut().zip(was).zip(&at).filter(|x| x.0.0.hang > 0.0) {
        v.p = m.m.inverse() * (*p - m.t);
    }
    let cell = |p: Vec3| (p / REACH).floor().as_ivec3();
    let mut grid: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
    let low: Vec<(usize, f32)> = c.v.iter().enumerate().filter(|(_, v)| v.hang > 0.0).map(|(i, v)| (i, sstep(-0.6, -1.4, v.b.y))).collect();
    low.iter().for_each(|&(i, _)| grid.entry(cell(at[i])).or_default().push(i as u32));
    let old = ws.to_vec();
    for &(i, k) in low.iter().filter(|x| x.1 > 0.0) {
        let (mut w, mut sum, o) = (W::default(), 0.0, cell(at[i]));
        for d in 0..27 {
            for &j in grid.get(&(o + glam::IVec3::new(d % 3 - 1, d / 3 % 3 - 1, d / 9 - 1))).into_iter().flatten() {
                let f = 1.0 - (at[j as usize] - at[i]).length_squared() / (REACH * REACH);
                if f > 0.0 {
                    w.mix(&old[j as usize], f);
                    sum += f;
                }
            }
        }
        let mut n = old[i].scaled(1.0 - k);
        n.mix(&w, k / sum);
        ws[i] = n.limited();
    }
}

/// A wide sleeve has far more cloth than arm and was hung in small sharp creases: seen past its edge, beside a belt, they
/// were a torn border. Heavy cloth falls in few large folds: what is smaller is evened out, without making the sleeve thinner.
fn soft_sleeves(c: &mut Cloth, edge: &[bool]) {
    let near = c.near();
    let arm: Vec<(usize, f32)> = c.v.iter().enumerate().map(|(i, v)| (i, sstep(0.2, 1.0, cut::arm(v.b)))).filter(|x| x.1 > 0.0 && !near[x.0].is_empty()).collect();
    for pass in 0..28 {
        let y: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        let much = if pass % 2 == 0 { 0.60 } else { -0.62 };
        for &(i, k) in &arm {
            // (the cuff's edge is evened along itself)
            let of = near[i].iter().map(|&j| j as usize).filter(|&j| !edge[i] || edge[j]);
            let (sum, n) = of.fold((Vec3::ZERO, 0.0), |a, j| (a.0 + y[j], a.1 + 1.0));
            if n > 1.0 {
                c.v[i].p = y[i] + (sum / n - y[i]) * much * k;
            }
        }
    }
}

/// A kimono's sleeve is sewn from flat widths of cloth: narrow over the arm and, from the elbow to the wrist, a flat bag
/// that hangs below it. As a wide tube round the arm it stood out from a bent elbow in a round puff.
fn bag_sleeves(c: &mut Cloth, body: &super::body::Body, deep: f32) {
    let arms = ["l", "r"].map(|s| ["upperarm", "lowerarm", "hand"].map(|b| body.at(&format!("{b}_{s}"))));
    for v in c.v.iter_mut().filter(|v| cut::arm(v.b) > 0.2) {
        let k = sstep(1.5, 3.3, cut::arm_at(v.b).0);
        if k <= 0.0 {
            continue;
        }
        let [shoulder, elbow, wrist] = arms[(v.b.x < 0.0) as usize];
        // (the way the arm goes turns by degrees over the elbow)
        let along = (elbow - shoulder).normalize().lerp((wrist - elbow).normalize(), sstep(1.7, 2.8, cut::arm_at(v.b).0)).normalize();
        let q = (v.p - elbow).reject_from_normalized(along);
        let down = Vec3::NEG_Y.reject_from_normalized(along).normalize_or(Vec3::NEG_Y);
        let low = q.dot(down);
        let under = k * sstep(-0.3, 0.9, low / q.length().max(1e-4));
        let across = q - down * low;
        v.p += down * (deep * body.unit * under) - across * (0.55 * under);
    }
}

/// What hangs over the hips and the thighs goes where they go: it takes the weights of the body right under it, so that
/// a leg put forward or out carries the hem before it instead of coming through. Between the legs it passes from one
/// to the other; from the knees down it hangs by itself (cut.rs `weights`). `all`: the cloth over the hips too, not only
/// what is cut to hang below them. `heavy`: how much it spans
/// a stride in one wide bow (1: a coat); `one_back`: behind as much as a coat.
fn lean_on_legs(c: &Cloth, ward: &Wardrobe, ws: &mut [W], all: bool, heavy: f32, even: bool, open: bool, one_back: bool) {
    let form = ward.form();
    let u = ward.body.unit;
    let hips = ward.body.bone("pelvis");
    // (a skirt to the ankles, behind: a short one, and any at the front, has to keep to each leg, or that comes out)
    let long = sstep(-4.0, -6.0, c.v.iter().filter(|v| v.hang > 0.0).map(|v| v.b.y).fold(0.0, f32::min));
    let at = |t: &Touch| {
        let mut w = W::default();
        (0..3).for_each(|j| w.mix(&ward.w[t.r[j] as usize], t.w[j]));
        w
    };
    for (v, w) in c.v.iter().zip(ws.iter_mut()) {
        let k = if v.hang > 0.0 {
            1.0 - sstep(3.0, 4.6, v.hang)
        } else if all && cut::arm(v.b) < -0.3 {
            sstep(2.0, 1.4, v.b.y) * sstep(-2.6, -1.6, v.b.y)
        } else {
            0.0
        };
        if k <= 0.0 {
            continue;
        }
        let m = drape::blend(w, &form.bones);
        let x = m.m * v.p + m.t;
        // (a skirt is one cloth across both legs, a jacket's hem lies on each, a trouser leg is on its own)
        // (passing from leg to leg within a hand's width, the back of a coat folded over itself at every step)
        // (fronts that part follow each its own leg; behind, a jacket is one cloth: passing within a hand's width, half of its
        // hem hung three centimetres under the other)
        let back = sstep(0.5, -0.2, v.b.z);
        let heavy = if open { heavy * back } else if one_back { heavy + (1.0 - heavy) * back } else { heavy };
        let half = if heavy > 0.0 { 0.60 + 0.70 * heavy } else { 0.60 + 0.20 * sstep(0.4, 1.6, v.hang) + 0.45 * long * sstep(1.2, 3.6, v.hang) * sstep(0.2, -0.5, v.b.z) };
        let left = if v.hang == 0.0 && v.b.y < 0.0 { (v.b.x > 0.0) as u8 as f32 } else { sstep(-half, half, x.x / u) };
        let mut lies = W::default();
        let (mut sum, mut off) = (0.0, f32::MAX);
        for (k, side) in [(left, drape::LEG_L), (1.0 - left, drape::LEG_R)] {
            if k > 1e-3
                && let Some(t) = form.touch(x, drape::TRUNK | side, 6)
            {
                lies.mix(&at(&t), k);
                sum += k;
                off = off.min(t.d);
            }
        }
        if sum > 0.0 {
            // (what stands far off the leg is not lifted by all of its swing)
            let free = 0.45 * sstep(0.03, 0.13, off) * if v.hang > 0.0 { sstep(-3.2, -1.9, v.b.y) } else { 1.0 };
            // (the back of a jacket hangs from the shoulders: a leg put back pushes it out, it does not draw it down)
            let free = if open || one_back { free.max(0.5 * back) } else { free };
            let mut n = w.scaled(1.0 - k);
            n.mix(&lies, k * (1.0 - free) / sum);
            n.add(hips, k * free);
            *w = n.limited();
        }
    }
    if heavy > 0.0 || even {
        // (what lies nearest under the seat or before the groin, a leg or the trunk, changes from one place to the next:
        // cloth does not, or a ragged V stands under the belt of a robe. Light cloth keeps to each leg from the thigh down)
        let low = |y: f32| if heavy > 0.0 { 1.0 } else { sstep(-1.9, -0.8, y) };
        let near = c.near();
        let zone: Vec<(usize, f32)> = c.v.iter().enumerate().map(|(i, v)| (i, if cut::arm(v.b) < -0.3 { sstep(2.2, 1.4, v.b.y) * low(v.b.y) * if open { sstep(0.5, -0.2, v.b.z) } else if one_back { 0.6 + 0.4 * sstep(0.5, -0.2, v.b.z) } else { 1.0 } } else { 0.0 })).filter(|x| x.1 > 0.0 && !near[x.0].is_empty()).collect();
        for _ in 0..(30.0 * if one_back { 1.0 } else if heavy > 0.0 { heavy } else { 0.7 } * (c.v.len() as f32 / 4000.0).sqrt().clamp(0.3, 2.0)) as usize {
            let old = ws.to_vec();
            for &(i, k) in &zone {
                let mut w = old[i].scaled(1.0 - 0.7 * k);
                near[i].iter().for_each(|&j| w.mix(&old[j as usize], 0.7 * k / near[i].len() as f32));
                ws[i] = w.limited();
            }
        }
    }
}

/// An armhole without a sleeve is cut deeper under the arm.
fn pit(y: f32) -> f32 {
    0.24 * (1.0 - sstep(3.7, 4.7, y))
}

fn cut_y(n: &str) -> f32 {
    match n {
        "hip" => 0.49,
        "knee" => -3.69,
        _ => -7.45,
    }
}

/// The picture a garment's seams and pockets are drawn on: how many decimetres of pattern it holds each way, the
/// pattern height at its top edge.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub w: f32,
    pub h: f32,
    pub top: f32,
    /// a corner nothing is painted on, for collars and pockets: where, how large
    pub blank: (f32, f32, f32, f32),
}
pub const TOPS: Sheet = Sheet { w: 16.0, h: 8.0, top: 6.3, blank: (10.9, 5.4, 4.9, 2.4) };
pub const LONG: Sheet = Sheet { w: 16.0, h: 16.0, top: 6.3, blank: (10.9, 5.4, 4.9, 4.0) };
pub const LEGS: Sheet = Sheet { w: 6.6, h: 13.2, top: 2.6, blank: (0.2, 11.0, 6.2, 2.0) };

/// Above this height of the neutral body legs are taken out under what hangs over them: below the
/// thickest part of the calves, which came out through the back of a kimono that lay on them.
const SHINS: f32 = -5.5;

pub fn on_sheet(s: &Sheet, z: Zone, q: [f32; 2]) -> [f32; 2] {
    match z {
        Zone::ArmL | Zone::ArmR => [(13.3 + q[0]) / s.w, (0.4 - q[1]) / s.h],
        Zone::LegL | Zone::LegR => [(s.w * 0.5 + q[0]) / s.w, (s.top - q[1]) / s.h],
        _ => [(5.2 + q[0]) / s.w, (s.top - q[1]) / s.h],
    }
}

/// The normals a cloth is lit by. It is never as even as cloth between its folds: humps of a few degrees, that a low sun
/// drew as pale clouds with hard edges. Neighbours that face nearly the same way share their normals over two or three
/// centimetres; across a fold, a seam or an edge they do not.
fn calm(c: &Cloth) -> Vec<Vec3> {
    let mut n = c.normals();
    if c.v.len() < 1500 {
        return n;
    }
    let near = c.near();
    let long = c.v.iter().any(|v| v.hang > 2.5);
    for _ in 0..10 {
        let old = n.clone();
        for (i, n) in n.iter_mut().enumerate() {
            // (15 degrees apart they still count for a third)
            let sum = near[i].iter().map(|&j| old[j as usize]).fold(old[i], |s, q| s + q * (-(1.0 - q.dot(old[i])).max(0.0) / 0.034).exp());
            *n = sum.normalize_or(old[i]);
        }
    }
    // Cloth that hangs is straight along its pull and bends across it: whatever makes it uneven runs down it as a fold.
    // Humps as wide as they were high lay on a robe in a raking sun as smoky blots.
    let hangs: Vec<f32> = c.v.iter().map(|v| if v.hang > 0.0 || v.b.y < 1.6 && cut::arm(v.b) < 0.0 && long { 1.0 } else if long && cut::arm(v.b) < -0.2 { 0.45 * sstep(5.0, 4.2, v.b.y) } else { 0.0 }).collect();
    if long {
        for _ in 0..36 {
            let old = n.clone();
            for (i, n) in n.iter_mut().enumerate().filter(|(i, _)| hangs[*i] > 0.0) {
                let (sum, all) = near[i].iter().fold((Vec3::ZERO, 0.0f32), |(s, a), &j| {
                    let w = (c.v[j as usize].p - c.v[i].p).normalize_or_zero().y.powi(6);
                    (s + old[j as usize] * w, a + w)
                });
                if all > 0.05 {
                    *n = old[i].lerp(sum / all, 0.6 * hangs[i]).normalize_or(old[i]);
                }
            }
        }
    }
    n
}

/// A hung garment as a drawn piece: vertices part where its pattern pieces meet.
/// `part`: which of its triangles (a gown's skirt is a piece of its own).
pub fn piece(m: &Made, label: &str, mat: Mat, look: &Look, sheet: &Sheet, legs: bool, part: impl Fn(&Cloth, &[u32; 3]) -> bool, skirt: Option<f32>) -> Piece {
    let c = &m.cloth;
    let nrm = calm(c);
    let mut p = Piece::new(label, mat);
    (p.tex, p.nor, p.tint) = (look.tex.clone(), look.nor.clone(), look.tint);
    let mut new: HashMap<(u32, Zone, bool, bool), u32> = HashMap::new();
    for t in c.tris.iter().filter(|t| part(c, t)) {
        let mut z = c.zone(t);
        let mid = (c.v[t[0] as usize].b + c.v[t[1] as usize].b + c.v[t[2] as usize].b) / 3.0;
        if legs {
            z = if mid.x > 0.0 { Zone::LegL } else { Zone::LegR };
        }
        let side = cut::chart_side(z, mid);
        // (front and back are two cloths, sewn at the sides and over the shoulders)
        let back = z == Zone::Torso && cut::girth(mid).abs() > 0.25;
        let tri = t.map(|i| {
            *new.entry((i, z, side > 0.0 && (back || z != Zone::Torso), back)).or_insert_with(|| {
                let v = &c.v[i as usize];
                p.pos.push(v.p);
                p.nrm.push(nrm[i as usize]);
                p.high.push(v.b.y);
                let q = cut::chart(z, v, side);
                // (a skirt's cloth is as wide as its hem all the way up: decimetres of stuff)
                p.uv.push(match skirt {
                    Some(wide) => [q[0] / cut::TORSO_U * wide, -q[1]],
                    None => on_sheet(sheet, z, q),
                });
                p.bound.push((p.pos.len() - 1).min(65535) as u16);
                p.weights.push(m.ws[i as usize]);
                let (r, w) = match &m.touch[i as usize] {
                    Some(t) => (t.r.map(|x| x as u16), t.w),
                    None => (v.r, v.w),
                };
                p.refs.push(r);
                p.ref_w.push(w);
                p.pos.len() as u32 - 1
            })
        });
        p.tris.push(tri);
    }
    let size = if skirt.is_some() { [1.0, 1.0] } else { [sheet.w, sheet.h] };
    p.drawn = p.uv.clone();
    // (where front and back are sewn together both pictures stay at one height: a line round the chest had a step there)
    let mut sewn: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    new.iter().filter(|(k, _)| k.1 == Zone::Torso).for_each(|(k, &n)| sewn.entry(k.0).or_default().push(n as usize));
    let mut sewn: Vec<Vec<usize>> = sewn.into_values().filter(|g| g.len() > 1).collect();
    sewn.iter_mut().for_each(|g| g.sort_unstable());
    run_true(&mut p, size, &sewn);
    p
}

/// The threads run true: stripes, checks and ribs follow the cloth in long even lines. A place on the pattern comes from
/// a place on the base body, whose net bends every line a little; the directions the picture runs in are evened out
/// over the cloth, and the picture is laid along them again. Hems and seams keep theirs. `size`: decimetres of the
/// whole picture.
fn run_true(p: &mut Piece, size: [f32; 2], sewn: &[Vec<usize>]) {
    let n = p.pos.len();
    let pos = &p.pos;
    let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
    p.tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).for_each(|(a, b)| *uses.entry((a.min(b), a.max(b))).or_default() += 1);
    let mut held = vec![[0.0f32; 2]; n];
    // (in order: where three edges meet, the sum would depend in its last digit on the order a hash map gives them in)
    let mut rim: Vec<(u32, u32)> = uses.iter().filter(|x| *x.1 == 1).map(|x| *x.0).collect();
    rim.sort_unstable();
    for (a, b) in rim {
        let (q, r) = (p.uv[a as usize], p.uv[b as usize]);
        let (du, dv) = (((q[0] - r[0]) * size[0]).powi(2), ((q[1] - r[1]) * size[1]).powi(2));
        let all = (du + dv).max(1e-9);
        for i in [a as usize, b as usize] {
            held[i][0] += 3.0 * (dv / all).powi(2);
            held[i][1] += 3.0 * (du / all).powi(2);
        }
    }
    // each triangle's corners: the edge opposite each, its cotangent weights
    struct Tri {
        t: [usize; 3],
        n: Vec3,
        area: f32,
        cot: [f32; 3],
    }
    let tris: Vec<Tri> = p
        .tris
        .iter()
        .filter_map(|t| {
            let t = t.map(|i| i as usize);
            let c = (pos[t[1]] - pos[t[0]]).cross(pos[t[2]] - pos[t[0]]);
            let l = c.length();
            (l > 1e-10).then(|| Tri { t, n: c / l, area: l * 0.5, cot: [0, 1, 2].map(|k| ((pos[t[(k + 1) % 3]] - pos[t[k]]).dot(pos[t[(k + 2) % 3]] - pos[t[k]]) / l).clamp(0.05, 4.0)) })
        })
        .collect();
    let mut area = vec![0.0f32; n];
    tris.iter().for_each(|x| x.t.iter().for_each(|&i| area[i] += x.area / 3.0));
    // which way the picture runs across each triangle, and how fast
    let olds = [0, 1].map(|c| p.uv.iter().map(|q| q[c] * size[c]).collect::<Vec<f32>>());
    let [mut across, mut up] = [0, 1].map(|c| {
        let old = &olds[c];
        let mut g: Vec<Vec3> = tris.iter().map(|x| (0..3).map(|k| x.n.cross(pos[x.t[(k + 2) % 3]] - pos[x.t[(k + 1) % 3]]) * old[x.t[k]]).sum::<Vec3>() / (2.0 * x.area)).collect();
        for _ in 0..14 {
            let (mut at, mut much) = (vec![Vec3::ZERO; n], vec![0.0f32; n]);
            for (x, g) in tris.iter().zip(&g) {
                for &i in &x.t {
                    at[i] += *g * (x.area / 3.0 / area[i]);
                    much[i] += g.length() * (x.area / 3.0 / area[i]);
                }
            }
            for (x, g) in tris.iter().zip(&mut g) {
                let s = x.t.iter().map(|&i| at[i]).sum::<Vec3>().reject_from_normalized(x.n);
                *g = s.normalize_or_zero() * (x.t.iter().map(|&i| much[i]).sum::<f32>() / 3.0);
            }
        }
        g
    });
    // (on top of a shoulder the pattern's height hardly changes, and a row of stitches there was drawn out over
    // centimetres, aslant to its columns. Cloth is not stretched so: nowhere does the picture run at less than three quarters
    // of its usual pace or much faster, its rows cross its columns squarely, and where it had to be changed for that it keeps
    // less to its old place)
    let usual = [&across, &up].map(|g| {
        let mut l: Vec<f32> = g.iter().map(|g| g.length()).collect();
        l.sort_unstable_by(f32::total_cmp);
        l.get(l.len() / 2).copied().unwrap_or(0.0)
    });
    let mut looses = [vec![0.0f32; n], vec![0.0f32; n]];
    for (x, (a, b)) in tris.iter().zip(across.iter_mut().zip(&mut up)) {
        let old = [*a, *b];
        let l = [a.length(), b.length()];
        if l[0] < 0.02 * usual[0] && l[1] < 0.02 * usual[1] {
            continue;
        }
        let hand = if x.n.dot(a.cross(*b)) < 0.0 { -1.0 } else { 1.0 };
        // (the rows lead: a stripe that is not level shows sooner than a column that leans)
        let w = [0.35 * (l[0] / usual[0].max(1e-6)).min(1.0), (l[1] / usual[1].max(1e-6)).min(1.0).powi(2)];
        let row = (b.normalize_or_zero() * w[1] + x.n.cross(a.normalize_or_zero()) * (hand * w[0])).normalize_or_zero();
        if row == Vec3::ZERO {
            continue;
        }
        *b = row * l[1].clamp(0.75 * usual[1], 1.35 * usual[1]);
        *a = row.cross(x.n) * (hand * l[0].clamp(0.75 * usual[0], 1.35 * usual[0]));
        for (c, new) in [*a, *b].into_iter().enumerate() {
            let off = ((new - old[c]).length() / usual[c].max(1e-6) * 1.3 - 0.12).clamp(0.0, 1.0);
            x.t.iter().for_each(|&i| looses[c][i] += off * (x.area / 3.0 / area[i]));
        }
    }
    for (c, g) in [across, up].into_iter().enumerate() {
        let (old, loose) = (&olds[c], &looses[c]);
        // laid along them, near where it was
        let mut near: Vec<Vec<(usize, f32, f32)>> = vec![vec![]; n];
        for (x, g) in tris.iter().zip(&g) {
            for k in 0..3 {
                let (a, b, w) = (x.t[(k + 1) % 3], x.t[(k + 2) % 3], x.cot[k]);
                let d = g.dot(pos[a] - pos[b]);
                near[a].push((b, w, d));
                near[b].push((a, w, -d));
            }
        }
        let mut f = old.clone();
        for _ in 0..90 {
            for i in 0..n {
                let stay = (area[i] / (0.09 * 0.09) + held[i][c]) * (1.0 - loose[i]).max(0.0).powi(2);
                let (mut sum, mut all) = (old[i] * stay, stay);
                for &(j, w, d) in &near[i] {
                    sum += w * (f[j] + d);
                    all += w;
                }
                if all > 0.0 {
                    f[i] = sum / all;
                }
            }
            for g in sewn.iter().filter(|_| c == 1) {
                let m = g.iter().map(|&i| f[i]).sum::<f32>() / g.len() as f32;
                g.iter().for_each(|&i| f[i] = m);
            }
        }
        p.uv.iter_mut().zip(&f).for_each(|(q, f)| q[c] = f / size[c]);
    }
}

/// The neighbours of each vertex with weights by the angles across each edge (on flat cloth they leave an even picture
/// alone), and which vertices are inside, not on an edge.
fn spread(pos: &[Vec3], tris: &[[u32; 3]]) -> (Vec<Vec<(u32, f32)>>, Vec<bool>) {
    let mut uses: HashMap<(u32, u32), u32> = HashMap::new();
    let mut near: Vec<Vec<(u32, f32)>> = vec![vec![]; pos.len()];
    for t in tris {
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            let (u, v) = (pos[a as usize] - pos[c as usize], pos[b as usize] - pos[c as usize]);
            let w = (u.dot(v) / u.cross(v).length().max(1e-9)).clamp(0.05, 4.0);
            near[a as usize].push((b, w));
            near[b as usize].push((a, w));
        }
    }
    let mut free = vec![true; pos.len()];
    uses.iter().filter(|(_, n)| **n == 1).for_each(|(e, _)| (free[e.0 as usize], free[e.1 as usize]) = (false, false));
    (near, free)
}

/// The seam a sleeve is set in along runs in an even line. Its places lie closer together than the cloth's either side
/// (thinned out for a crowd, all the more so), and each was pulled to the side its few neighbours lie on: a saw, plain
/// to see where the sleeve has another colour.
fn even_seam(c: &mut Cloth) {
    let on: Vec<bool> = c.v.iter().map(|v| cut::arm(v.b).abs() < 2e-3).collect();
    let line: Vec<Vec<u32>> = c.near().iter().enumerate().map(|(i, n)| if on[i] { n.iter().copied().filter(|&j| on[j as usize]).collect() } else { vec![] }).collect();
    for round in 0..28 {
        // (one step in, one nearly as far out: the armhole does not shrink)
        let k = if round % 2 == 0 { 0.55 } else { -0.50 };
        let old: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
        for (i, n) in line.iter().enumerate() {
            if n.len() > 1 {
                let m = n.iter().map(|&j| old[j as usize]).sum::<Vec3>() / n.len() as f32;
                c.v[i].p = old[i] + (m - old[i]) * k;
            }
        }
    }
}

/// The pattern lies on the cloth without kinks. A place on it is known by the place on the base body, whose coarse net
/// bends every line drawn on it: what is finer than a hand's breadth goes, so that seams, plackets, pockets and lapels
/// run as straight as they were cut. Edges stay.
fn straighten(c: &mut Cloth) {
    let pos: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
    let (near, mut free) = spread(&pos, &c.tris);
    // (nor do the lines move along which the pattern pieces meet)
    for (f, v) in free.iter_mut().zip(&c.v) {
        let turn = |a: f32| a.abs() > 1.6 && a.sin().abs() < 0.04;
        let arm = cut::arm(v.b);
        *f &= v.b.x.abs() > 0.01 && arm.abs() > 0.015 && !(arm > 0.0 && turn(cut::arm_at(v.b).1)) && !(v.b.y < -0.1 && turn(cut::leg_turn(v.b)));
    }
    // (one step in, one nearly as far out: round things stay round)
    for round in 0..24 {
        let k = if round % 2 == 0 { 0.62 } else { -0.65 };
        let old: Vec<Vec3> = c.v.iter().map(|v| v.b).collect();
        for i in (0..old.len()).filter(|&i| free[i]) {
            let w: f32 = near[i].iter().map(|x| x.1).sum();
            if w > 0.0 {
                let m = near[i].iter().map(|&(j, w)| old[j as usize] * w).sum::<Vec3>() / w;
                c.v[i].b = old[i] + (m - old[i]) * k;
            }
        }
    }
}

/// Add what was sewn on (trim.rs) to the piece it is made of the same stuff as.
pub fn sew(p: &mut Piece, mut b: super::trim::Bit, sheet: Option<&Sheet>) {
    if b.tris.is_empty() {
        return;
    }
    // (before the blank cuts a long strip in two: both halves are lit alike along the cut)
    let mut nrm = super::mesh_normals(&b.pos, &b.tris);
    if let Some(s) = sheet {
        nrm.extend(super::trim::on_blank(&mut b, s).into_iter().map(|i| nrm[i as usize]).collect::<Vec<_>>());
    }
    let n = p.pos.len() as u32;
    p.nrm.extend(nrm);
    if p.occl.len() < p.pos.len() {
        p.occl.resize(p.pos.len(), 1.0);
    }
    p.bound.extend((0..b.pos.len()).map(|i| (n as usize + i).min(65535) as u16));
    p.pos.extend(b.pos);
    p.uv.extend(b.uv);
    p.weights.extend(b.ws);
    p.refs.extend(b.r);
    p.ref_w.extend(b.rw);
    p.occl.extend(b.occl);
    p.tris.extend(b.tris.iter().map(|t| t.map(|i| i + n)));
}

/// The same for what is cut to match: its checks and stripes go on across it, in the picture where the cloth under it
/// has them. `b`'s uvs are places on the front of the pattern.
pub fn sew_matched(p: &mut Piece, mut b: super::trim::Bit, sheet: &Sheet) {
    for q in &mut b.uv {
        *q = on_sheet(sheet, Zone::Torso, *q);
        let mut near = [(f32::MAX, [0.0f32; 2]); 4];
        for (d, u) in p.drawn.iter().zip(&p.uv) {
            let far = ((d[0] - q[0]) * sheet.w).powi(2) + ((d[1] - q[1]) * sheet.h).powi(2);
            if far < near[3].0 {
                near[3] = (far, [u[0] - d[0], u[1] - d[1]]);
                near.sort_by(|a, b| a.0.total_cmp(&b.0));
            }
        }
        let (mut by, mut all) = ([0.0f32; 2], 0.0);
        for (far, o) in near.iter().filter(|x| x.0 < 0.25) {
            let w = 1.0 / (far + 1e-4);
            by = [by[0] + o[0] * w, by[1] + o[1] * w];
            all += w;
        }
        if all > 0.0 {
            *q = [q[0] + by[0] / all, q[1] + by[1] / all];
        }
    }
    sew(p, b, None);
}

/// A cloak or a shawl: a round of cloth laid on the shoulders and let fall. `hem`: base height of its edge, `gap`: how
/// far it stands open in front (radians either side, at the throat and from the elbows down), `wide`: how full it is.
pub fn cloak(ward: &Wardrobe, hem: f32, gap: [f32; 2], wide: f32, hand: &Hand, count: usize, seed: u64) -> Made {
    let b = ward.body;
    let u = b.unit;
    let neck = b.at("neck_01");
    let ground = b.at("foot_l").y;
    let (hip, top) = (b.at("thigh_l").y, neck.y - 0.02 * u);
    let end = if hem > 0.49 { hip + (hem - 0.49) / (5.7 - 0.49) * (top - hip) } else { ground + (hem + 7.45) / 7.94 * (hip - ground) };
    let half = (b.at("upperarm_l").x + 0.80 * u) * 1.05;
    let len = (((top - end) * 3.0 * half * 2.0 + 0.3) / (0.866 * count as f32)).sqrt();
    let rows = ((top - end) / len + 3.0) as usize;
    let cols = ((half * 6.0) / len).clamp(18.0, 220.0) as usize;
    let mut c = Cloth::default();
    let mut ws = vec![];
    let (pelvis, s1, s3) = (b.bone("pelvis"), b.bone("spine_01"), b.bone("spine_03"));
    let clav = [b.bone("clavicle_l"), b.bone("clavicle_r")];
    let legs = [[b.bone("thigh_l"), b.bone("calf_l")], [b.bone("thigh_r"), b.bone("calf_r")]];
    let knee = b.at("calf_l").y;
    // how far out the cloth has to hang at a height to go round the arms that hang there, as far as the elbows: from there it
    // falls behind the hands (over them too, it stood as wide as a tent)
    let arm = ["upperarm_l", "lowerarm_l"].map(|n| {
        let m = drape::blend(&W::one(b.bone(n)), &ward.form().bones);
        m.m * b.at(n) + m.t
    });
    let beside = |y: f32| {
        let t = ((arm[0].y - y) / (arm[0].y - arm[1].y)).clamp(0.0, 1.0);
        let past = sstep(0.0, 2.0 * u, arm[1].y - y);
        arm[0].x + (arm[1].x - arm[0].x).max(0.0) * t * (1.0 - 0.5 * past) + (0.85 - 0.25 * past) * u
    };
    for j in 0..=rows {
        let f = j as f32 / rows as f32;
        // (closed at the throat, thrown back from the arms further down: closed all the way, a hand held out came through it)
        let down = f * ((top - end) + half * 0.9);
        let gap = gap[0] + (gap[1] - gap[0]) * sstep(half * 0.5, half * 0.9 + 1.5 * u, down);
        for i in 0..=cols {
            let a = gap + (std::f32::consts::TAU - 2.0 * gap) * i as f32 / cols as f32;
            // out over the shoulders, then down
            let s = f * ((top - end) + half * 0.9);
            let out = (s / (half * 0.9)).min(1.0);
            let fall = (s - half * 0.9 * 0.75).max(0.0) / ((top - end) + half * 0.15) * 1.0;
            let r = 0.72 * u + (half - 0.72 * u) * out + wide * u * fall.min(1.0);
            let ripple = 1.0 + (0.05 * (a * 9.0 + (a * 2.0 + seed as f32).sin() * 1.5).cos() + 0.02 * (a * 17.0 + seed as f32).cos()) * wide * fall.min(1.0);
            let y = top - out * out * 0.9 * u * 0.55 - fall.min(1.0) * (top - end - 0.5 * u);
            // (outside of the arms from the start: hung inside them it stayed there, and they came out through it)
            let side = (r * ripple).max(beside(y) * out);
            let p = Vec3::new(a.sin() * side, y, neck.z + 0.35 * u + a.cos() * r * 0.72 * ripple);
            let by = 5.75 + (hem - 5.75) * f;
            let v = Cv { r: [0; 3], w: [1.0, 0.0, 0.0], b: Vec3::new(a.sin() * 1.5, by, 0.35 + a.cos() * 1.5), p, hang: 0.05 + f * 8.0 };
            c.v.push(v);
            let mut w = W::default();
            let low = sstep(0.35, 0.75, (top - y) / (top - hip).max(0.1));
            let sh = (1.0 - low) * (a.sin().abs() * 0.45);
            w.add(s3, (1.0 - low) - sh);
            w.add(clav[if a.sin() > 0.0 { 0 } else { 1 }], sh);
            // (a leg that swings carries the cloth before and behind it along)
            let (thigh, calf) = (sstep(hip - 0.2 * u, hip - 2.2 * u, y), sstep(knee + 0.8 * u, knee - 1.2 * u, y));
            let (thigh, calf) = (low * thigh * (0.45 - 0.20 * calf), low * thigh * 0.30 * calf);
            let left = sstep(-0.5, 0.5, a.sin());
            for (k, l) in [(left, 0), (1.0 - left, 1)] {
                w.add(legs[l][0], thigh * k);
                w.add(legs[l][1], calf * k);
            }
            let rest = low - thigh - calf;
            w.add(s1, rest * 0.4);
            w.add(pelvis, rest * 0.6);
            ws.push(w.limited());
        }
    }
    let n = cols as u32 + 1;
    for j in 0..rows as u32 {
        for i in 0..cols as u32 {
            let (a, d) = (j * n + i, (j + 1) * n + i);
            c.tris.extend(if (i + j) % 2 == 0 { [[a, d, a + 1], [a + 1, d, d + 1]] } else { [[a, d, d + 1], [a, d + 1, a + 1]] });
        }
    }
    let hold: Vec<f32> = c.v.iter().map(|v| 0.95 * (1.0 - sstep(0.0, 1.2, v.hang))).collect();
    let touch = drape::hang(&mut c, ward.form(), &ws, &hold, |_, _, _| 1.0, hand, seed);
    if hem < 0.0 {
        // (it hung in between the legs behind, crumpled there: it spans from one to the other)
        let row = cols + 1;
        for _ in 0..24 {
            let was: Vec<Vec3> = c.v.iter().map(|v| v.p).collect();
            for j in 1..rows {
                let k = 0.6 * sstep(0.40, 0.60, j as f32 / rows as f32);
                for i in 1..cols {
                    let at = j * row + i;
                    c.v[at].p = was[at].lerp((was[at - 1] + was[at + 1] + was[at - row] + was[at + row]) * 0.25, k);
                }
            }
            // (its hem, along itself)
            for i in 1..cols {
                let at = rows * row + i;
                c.v[at].p = was[at].lerp((was[at - 1] + was[at + 1]) * 0.5, 0.5);
            }
        }
        // the deep folds a full round of cloth falls in, from the shoulders down, no two as wide as each other
        let folds = (cols as f32 / 5.0).min(11.0);
        let at = |k: f32| (seed % 97) as f32 * 0.37 + k;
        for (i, v) in c.v.iter_mut().enumerate() {
            let t = (i % (cols + 1)) as f32 / cols as f32;
            let f = (i / (cols + 1)) as f32 / rows as f32;
            let turn = std::f32::consts::TAU * (folds * t + 0.55 * (t * 9.0 + at(0.0)).sin() + 0.25 * (t * 21.0 + at(2.0)).sin());
            let deep = 0.55 + 0.45 * (t * 13.0 + at(4.0)).sin();
            let out = Vec3::new(v.p.x, 0.0, v.p.z - neck.z).normalize_or_zero();
            // (outwards only: its valleys stay where the cloth found the body)
            v.p += out * u * (0.60 * sstep(0.35, 0.65, f) + 0.42 * deep * (0.5 + 0.5 * turn.cos()).powf(0.8) * sstep(0.22, 0.95, f));
        }
    }
    for (v, t) in c.v.iter_mut().zip(&touch) {
        if let Some(t) = t {
            (v.r, v.w) = (t.r.map(|x| x as u16), t.w);
        }
    }
    go_with_the_arms(ward, &mut c, &touch, &mut ws, cols + 1);
    Made { cloth: c, touch, ws, cover: vec![false; b.v.len()] }
}

/// What lies over an arm goes where the skin under it goes (bound to the back alone, a cloak stayed where it was while the
/// arms came out through its sides). `row`: how many places there are round the cloth.
fn go_with_the_arms(ward: &Wardrobe, c: &mut Cloth, touch: &[Option<Touch>], ws: &mut [W], row: usize) {
    let (b, form) = (ward.body, ward.form());
    let u = b.unit;
    // (the cloth was hung on somebody who stands at ease: this is done there too)
    let eased = |w: &W, p: Vec3| {
        let m = drape::blend(w, &form.bones);
        m.m * p + m.t
    };
    let stood: Vec<Vec3> = c.v.iter().zip(ws.iter()).map(|(v, w)| eased(w, v.p)).collect();
    let arms = ["l", "r"].map(|s| [format!("upperarm_{s}"), format!("lowerarm_{s}"), format!("hand_{s}")].map(|n| eased(&W::one(b.bone(&n)), b.at(&n))));
    let mut with: Vec<(f32, W)> = stood
        .iter()
        .zip(touch)
        .map(|(&v, t)| {
            let a = &arms[(v.x < 0.0) as usize];
            let to = |p: Vec3, q: Vec3| {
                let d = q - p;
                let t = ((v - p).dot(d) / d.length_squared()).clamp(0.0, 1.0);
                (t, (v - p - d * t).length())
            };
            let (up, low) = (to(a[0], a[1]), to(a[1], a[2]));
            let near = 1.0 - sstep(0.9 * u, 2.1 * u, up.1.min(low.1));
            // (along the forearm the cloth slips more and more)
            let held = near * if up.1 < low.1 { 1.0 } else { 1.0 - 0.35 * low.0 };
            let mut w = W::default();
            if held > 0.0 {
                if let Some(t) = t {
                    (0..3).for_each(|k| w.mix(&ward.w[t.r[k] as usize], t.w[k]));
                } else if let Some(k) = (0..form.v.len()).filter(|&k| ward.w[k].n > 0).min_by(|&i, &j| (form.v[i] - v).length_squared().total_cmp(&(form.v[j] - v).length_squared())) {
                    w = ward.w[k];
                }
            }
            (held, w)
        })
        .collect();
    let n = with.len();
    for _ in 0..4 {
        let was = with.clone();
        for i in 0..n {
            let at = i % row;
            let round = [(at > 0).then(|| i - 1), (at + 1 < row).then_some(i + 1), (i >= row).then(|| i - row), (i + row < n).then_some(i + row)];
            let (mut k, mut all, mut w) = (was[i].0 * 2.0, 2.0, was[i].1.scaled(was[i].0 * 2.0));
            for j in round.into_iter().flatten() {
                k += was[j].0;
                all += 1.0;
                w.mix(&was[j].1, was[j].0);
            }
            with[i] = (k / all, if k > 1e-4 { w.scaled(1.0 / k) } else { W::default() });
        }
    }
    for (w, (k, skin)) in ws.iter_mut().zip(&with).filter(|x| x.1.0 > 1e-3) {
        let mut to = w.scaled(1.0 - k);
        to.mix(skin, *k);
        *w = to.limited();
    }
    for ((v, w), p) in c.v.iter_mut().zip(ws.iter()).zip(&stood) {
        let m = drape::blend(w, &form.bones);
        v.p = m.m.inverse() * (*p - m.t);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Stitches keep their shape: what share of a knitted garment has its picture drawn out to nearly twice as much one way
    /// as the other. (On the shoulders of a cardigan they ran in swirls: 0.30, 0.37, 0.35 and 0.29 then.)
    #[test]
    fn stitches_keep_their_shape() {
        for (seed, sex, kind, most) in [(72, 0, "cardigan", 0.26), (5, 1, "sweater", 0.355), (9, 0, "sweater", 0.33), (12, 1, "cardigan", 0.24)] {
            let r = super::super::profile::resolve(&json!({"seed": seed, "sex": sex, "age": 50, "detail": "standard", "clothing": [{"garment": kind, "color": "oatmeal"}, {"garment": "chinos"}]})).unwrap();
            let c = super::super::generate(&r);
            let p = c.pieces.iter().find(|p| p.name.contains(kind)).unwrap();
            let sheet = p.stuff.as_ref().unwrap().span;
            let (mut all, mut bad) = (0.0, 0.0);
            for t in &p.tris {
                let [a, b, c] = t.map(|i| p.pos[i as usize]);
                let (e, f) = (b - a, c - a);
                let area = e.cross(f).length();
                if area < 1e-9 {
                    continue;
                }
                let x = e.normalize();
                let y = e.cross(f).normalize().cross(x);
                let q = t.map(|i| p.uv[i as usize]);
                let d = |k: usize, c: usize| (q[k][c] - q[0][c]) * sheet[c];
                let (e1, f1, f2) = (e.length(), f.dot(x), f.dot(y));
                let g = [0, 1].map(|c| { let u = d(1, c) / e1; [u, (d(2, c) - u * f1) / f2] });
                let (s, m) = (g.iter().flatten().map(|v| v * v).sum::<f32>(), (g[0][0] * g[1][1] - g[0][1] * g[1][0]).abs());
                let root = (s * s - 4.0 * m * m).max(0.0).sqrt();
                let stretch = ((s + root) / (s - root).max(1e-9)).sqrt();
                all += area;
                bad += if stretch > 1.8 { area } else { 0.0 };
            }
            let share = bad / all;
            eprintln!("{kind} {seed}: {share:.3}");
            assert!(share < most, "{kind} of seed {seed}: {share} of its stitches are pulled out of shape");
        }
    }

    /// A sleeve of another colour ends in one line: every place the sleeve and the front share lies on the armhole.
    #[test]
    fn sleeves_are_set_in_along_one_line() {
        for (seed, sex) in [(3, 1), (4, 0), (8, 1), (11, 0)] {
            let r = super::super::profile::resolve(&json!({"seed": seed, "sex": sex, "age": 35})).unwrap();
            let body = super::super::body::build(&r);
            let w = super::super::rig::base_weights(&body, &body.v);
            let mut ward = Wardrobe::new(&body, &w);
            ward.stand();
            for count in [900, 6000] {
                let m = make(&ward, &Pattern { sleeve: 1.5, hem: -0.6, ..Default::default() }, count, 7);
                let c = &m.cloth;
                let mut on = vec![[false; 2]; c.v.len()];
                c.tris.iter().for_each(|t| t.iter().for_each(|&i| on[i as usize][(c.zone(t) == Zone::Torso) as usize] = true));
                let off: Vec<f32> = on.iter().zip(&c.v).filter(|(o, _)| o[0] && o[1]).map(|(_, v)| cut::arm(v.b).abs()).collect();
                let most = off.iter().copied().fold(0.0, f32::max);
                assert!(off.len() > 20 && most < 0.06, "{seed}, {count}: {} places, one {most} dm off the armhole", off.len());
            }
        }
    }
}
