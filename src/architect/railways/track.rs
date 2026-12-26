//! The double track of a line: ballast, sleepers and rails along the ribbon the highway drawer cuts a way into.

use super::timetable::ease;
use super::{RAIL_TOP, TRACK};
use crate::architect::highways::draw::Ribbon;
use crate::architect::kit::{Kb, Mat, M_CONCRETE, M_DIRT, M_METAL, M_RUBBLE, M_WOOD};
use crate::treegen::Mesh;
use glam::Vec3;

/// Half the way between the rails' middles, and between sleepers.
const GAUGE: f32 = 0.752;
const SLEEPER: f32 = 0.62;
/// From this technology on the sleepers are of concrete.
pub const CONCRETE: f32 = 7.5;
/// The ballast: how high, and how wide on top and at its foot (from the middle).
const BALLAST: f32 = 0.25;
const SHOULDER: f32 = 3.75;
const FOOT: f32 = 4.35;

fn stones() -> Mat {
    Mat::new(M_DIRT, [0.47, 0.455, 0.435]).layer(32)
}

pub fn mesh(s: &Ribbon) -> Mesh {
    let mut k = Kb::default();
    if s.rows.len() < 2 {
        return k.m;
    }
    let cess = Mat::new(M_DIRT, [0.34, 0.315, 0.28]).layer(1 | 4);
    let grass = Mat::new(M_DIRT, [0.42, 0.37, 0.3]).layer(2 | 4);
    let wall = Mat::new(M_RUBBLE, [0.55, 0.52, 0.47]);
    let v = |r: &[f32; 18], i: usize| Vec3::new(r[i], r[i + 1], r[i + 2]);
    let up = Vec3::Y;
    for w in s.rows.windows(2) {
        let (a, b) = (&w[0], &w[1]);
        let (ca, cb) = (v(a, 4), v(b, 4));
        let u = [a[0], b[0]];
        // (the bed is level across; the ribbon's edges have a road's fall)
        let side = |e: Vec3, c: Vec3| Vec3::new(e.x - c.x, 0.0, e.z - c.z).normalize_or(Vec3::X);
        for (sd, ea, eb) in [(0usize, v(a, 1), v(b, 1)), (1, v(a, 7), v(b, 7))] {
            let sg = if sd == 0 { -1.0f32 } else { 1.0 };
            let (oa, ob) = (side(ea, ca), side(eb, cb));
            let (wa, wb) = ((ea - ca).length(), (eb - cb).length());
            let mut strip = |x: [f32; 2], y: [f32; 2], m: &Mat| {
                let p = [ca + oa * x[0] + up * y[0], ca + oa * x[1] + up * y[1], cb + ob * x[1] + up * y[1], cb + ob * x[0] + up * y[0]];
                let n = (p[2] - p[0]).cross(p[3] - p[1]).normalize_or(up);
                let n = if n.y < 0.0 { -n } else { n };
                k.quad_uv(p, [[u[0], sg * x[0]], [u[0], sg * x[1]], [u[1], sg * x[1]], [u[1], sg * x[0]]], n, m, [1.0; 4]);
            };
            strip([0.0, SHOULDER], [BALLAST; 2], &stones());
            strip([SHOULDER, FOOT], [BALLAST, 0.0], &stones());
            strip([FOOT, wa.min(wb).max(FOOT + 0.1)], [0.0, -0.05], &cess);
            // the bank down to the land, as beside a road
            let (fa, fb) = (a[10 + 2 * sd], b[10 + 2 * sd]);
            if fa < 0.01 || fb < 0.01 {
                continue;
            }
            let (ea, eb) = (ca + oa * wa - up * 0.05, cb + ob * wb - up * 0.05);
            let (qa, qb) = (ea + oa * fa - up * a[11 + 2 * sd], eb + ob * fb - up * b[11 + 2 * sd]);
            let steep = fa < 0.6 || fb < 0.6;
            let n = (qb - ea).cross(eb - qa).normalize_or(up);
            let n = if steep { oa } else if n.y < 0.0 { -n } else { n };
            k.quad_uv([ea, eb, qb, qa], [[u[0], sg * wa], [u[1], sg * wb], [u[1], sg * (wb + fb)], [u[0], sg * (wa + fa)]], n, if steep { &wall } else { &grass }, [1.0; 4]);
        }
    }
    let line: Vec<(f32, Vec3)> = s.rows.iter().map(|r| (r[0], v(r, 4))).collect();
    for t in [-TRACK, TRACK] {
        rails(&mut k, &line, &|_| t, s.lanes == 0 && s.wear > 0.5, s.seed);
    }
    k.m
}

/// Rails on sleepers along a line of (distance, bed level), `off` metres to its right.
pub fn rails(k: &mut Kb, line: &[(f32, Vec3)], off: &dyn Fn(f32) -> f32, concrete: bool, seed: u64) {
    let (s0, s1) = (line[0].0, line[line.len() - 1].0);
    let at = |s: f32| {
        let i = line.partition_point(|l| l.0 <= s).clamp(1, line.len() - 1) - 1;
        let (a, b) = (line[i], line[i + 1]);
        let d = (b.1 - a.1).normalize_or(Vec3::X);
        // the middle of the line bends at its points: turn over the pieces either side
        let near = |j: usize| (line[(j + 1).min(line.len() - 1)].1 - line[j.saturating_sub(1)].1).normalize_or(d);
        let f = (s - a.0) / (b.0 - a.0).max(1e-3);
        let t = near(i).lerp(near(i + 1), f).normalize_or(d);
        let r = Vec3::new(-t.z, 0.0, t.x).normalize_or(Vec3::X);
        (a.1.lerp(b.1, f) + r * off(s), t, r)
    };
    let turned = |s: f32| {
        // (a track that swings across turns its sleepers with it)
        let (p, t, _) = at(s);
        let e = 0.4;
        let d = (at((s + e).min(s1)).0 - at((s - e).max(s0)).0).normalize_or(t);
        (p, d, Vec3::new(-d.z, 0.0, d.x).normalize_or(Vec3::X))
    };
    let sleeper = if concrete { Mat::new(M_CONCRETE, [0.56, 0.55, 0.52]) } else { Mat::new(M_WOOD, [0.20, 0.155, 0.12]) };
    let n = ((s1 - s0) / SLEEPER).floor() as i32;
    let hash = |i: i32, q: i32| crate::noise::hashf(i + (s0 * 1.6) as i32, seed as i32 + q, 77);
    for i in 0..n {
        let (p, d, r) = turned(s0 + (i as f32 + 0.5) * (s1 - s0) / n as f32);
        let m = Mat { col: sleeper.col * (0.8 + 0.4 * hash(i, 0)), ..sleeper };
        let turn = if concrete { 0.0 } else { (hash(i, 1) - 0.5) * 0.03 };
        let (r, d) = ((r + d * turn).normalize(), (d - r * turn).normalize());
        let up = r.cross(d).normalize_or(Vec3::Y);
        let up = if up.y < 0.0 { -up } else { up };
        // (its foot is in the ballast: only what shows)
        let (hl, hw, y) = (1.29, 0.125, BALLAST + 0.065);
        let c = |x: f32, z: f32, h: f32| p + r * x * hl + d * z * hw + up * h;
        let low = BALLAST - 0.03;
        k.quad_uv([c(-1.0, -1.0, y), c(1.0, -1.0, y), c(1.0, 1.0, y), c(-1.0, 1.0, y)], [[0.0, 0.0], [2.58, 0.0], [2.58, 0.25], [0.0, 0.25]], up, &m, [1.0; 4]);
        for z in [-1.0f32, 1.0] {
            k.quad_uv([c(-1.0, z, low), c(1.0, z, low), c(1.0, z, y), c(-1.0, z, y)], [[0.0, 0.0], [2.58, 0.0], [2.58, 0.1], [0.0, 0.1]], d * z, &m, [0.6, 0.6, 1.0, 1.0]);
        }
        for x in [-1.0f32, 1.0] {
            k.quad_uv([c(x, -1.0, low), c(x, 1.0, low), c(x, 1.0, y), c(x, -1.0, y)], [[0.0, 0.0], [0.25, 0.0], [0.25, 0.1], [0.0, 0.1]], r * x, &m, [0.6, 0.6, 1.0, 1.0]);
        }
    }
    // rails: rusty sides, a foot, and a head the wheels keep bright
    let rust = Mat::new(M_METAL, [0.30, 0.215, 0.165]);
    let bright = Mat::new(M_METAL, [0.62, 0.62, 0.63]);
    let mut st: Vec<f32> = line.iter().map(|l| l.0).collect();
    if (off(s0) - off(s1)).abs() > 0.1 {
        st = (0..=((s1 - s0) / 2.0).ceil() as i32).map(|i| s0 + (s1 - s0) * i as f32 / ((s1 - s0) / 2.0).ceil()).collect();
    }
    let base = BALLAST + 0.065;
    let shape: [([f32; 2], [f32; 2], bool); 7] = [
        ([-0.036, RAIL_TOP], [0.036, RAIL_TOP], true),
        ([0.036, RAIL_TOP], [0.036, RAIL_TOP - 0.035], false),
        ([0.012, RAIL_TOP - 0.05], [0.012, base + 0.02], false),
        ([0.012, base + 0.02], [0.07, base + 0.005], false),
        ([-0.036, RAIL_TOP - 0.035], [-0.036, RAIL_TOP], false),
        ([-0.012, base + 0.02], [-0.012, RAIL_TOP - 0.05], false),
        ([-0.07, base + 0.005], [-0.012, base + 0.02], false),
    ];
    for g in [-GAUGE, GAUGE] {
        for w in st.windows(2) {
            let ((p, dp, r), (q, dq, t)) = (turned(w[0]), turned(w[1]));
            for (a, b, top) in &shape {
                let v = |c: Vec3, r: Vec3, x: &[f32; 2]| c + r * (g + x[0]) + Vec3::Y * x[1];
                let e = Vec3::new(b[0] - a[0], b[1] - a[1], 0.0);
                let out = |r: Vec3| (r * -e.y + Vec3::Y * e.x).normalize_or(Vec3::Y);
                let _ = (dp, dq);
                k.quad_uv([v(p, r, a), v(q, t, a), v(q, t, b), v(p, r, b)], [[w[0], 0.0], [w[1], 0.0], [w[1], 0.08], [w[0], 0.08]], out(r), if *top { &bright } else { &rust }, [1.0; 4]);
            }
        }
    }
}

/// A crossover between the two tracks, `len` long, along -z from +z, from the left track to the right one.
pub fn crossover(k: &mut Kb, len: f32, turn: f32, concrete: bool) {
    let n = (len / 2.0).ceil() as i32;
    let line: Vec<(f32, Vec3)> = (0..=n).map(|i| { let s = len * i as f32 / n as f32; (s, Vec3::new(0.0, 0.0, len * 0.5 - s)) }).collect();
    rails(k, &line, &|s| turn * TRACK * (2.0 * ease(s / len) - 1.0), concrete, 5);
}
