//! Road wheels: a tyre with shoulders and grooves, a rim with spokes, the brake disc behind them.

use super::coach::{dome, mix, ring};
use super::piece::*;
use super::sheet::grid;
use glam::{DMat3, DVec3};
use std::f64::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    /// cast alloy: pairs of spokes
    Twin(usize),
    /// cast alloy: single spokes
    Spokes(usize),
    /// pressed steel with holes round it
    Steel,
    /// a painted steel disc with a chromed cap, as before about 1975
    Capped,
    /// a painted rim on wire spokes
    Wire,
}

impl Style {
    pub fn of(kind: &str) -> Style {
        match kind {
            "van" | "bus" | "omnibus" => Style::Steel,
            "classic" => Style::Capped,
            "vintage" | "delivery" => Style::Wire,
            "hatch" => Style::Spokes(7),
            "estate" => Style::Spokes(10),
            "suv" => Style::Spokes(5),
            "pickup" => Style::Spokes(6),
            _ => Style::Twin(5),
        }
    }
}

/// Turned on a lathe about `out` through `c`: (radius, out) along a line, smooth in itself, facing `towards`; `ts` the
/// angles from straight up. `uv` gives the texture place of (angle, point of the line).
#[allow(clippy::too_many_arguments)]
pub(crate) fn turned(p: &mut Piece, c: DVec3, out: DVec3, ts: &[f64], line: &[(f64, f64)], m: Mat, towards: (f64, f64), uv: &dyn Fn(f64, (f64, f64)) -> [f32; 2]) {
    let up = if out.z.abs() > 0.9 { DVec3::Y } else { DVec3::Z };
    let side = out.cross(up).normalize();
    let up = side.cross(out);
    let first = p.pos.len() as u32;
    for i in 0..line.len() {
        let (a, b) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
        let d = (b.1 - a.1, a.0 - b.0);
        let l = d.0.hypot(d.1).max(1e-9);
        let s = if d.0 * towards.0 + d.1 * towards.1 < 0.0 { -1.0 } else { 1.0 };
        let n = (d.0 / l * s, d.1 / l * s);
        for &t in ts {
            let dir = up * t.cos() + side * t.sin();
            p.vert_uv(c + dir * line[i].0 + out * line[i].1, dir * n.0 + out * n.1, m, uv(t, line[i]));
        }
    }
    let w = ts.len() as u32;
    for i in 0..line.len() as u32 - 1 {
        for k in 0..w - 1 {
            p.quad([first + i * w + k, first + i * w + k + 1, first + (i + 1) * w + k + 1, first + (i + 1) * w + k]);
        }
    }
}

/// A wheel about `c`, its outside towards `out`: tyre radius, rim radius, half the width.
#[allow(clippy::too_many_arguments)]
pub fn wheel(p: &mut Piece, c: DVec3, out: DVec3, r: f64, hub: f64, hw: f64, style: Style, coarse: f64) {
    let side = out.cross(DVec3::Z);
    let dir = |t: f64| DVec3::Z * t.cos() + side * t.sin();
    let at = |t: f64, r: f64, o: f64| c + dir(t) * r + out * o;
    let fine = coarse < 1.5;
    let n = if fine { 56 } else if coarse < 3.5 { 20 } else { 10 };
    let ts = grid(0.0, TAU, TAU / n as f64);
    let mut lathe = |line: &[(f64, f64)], m: Mat, towards: (f64, f64)| {
        turned(p, c, out, &ts, line, m, towards, &|t, q| [(t / TAU) as f32, if m.layer == finish::SIDEWALL { ((q.0 - hub) / (r - hub)) as f32 } else { q.1 as f32 }]);
    };
    let h = r - hub;
    if coarse >= 3.5 {
        lathe(&[(r, -hw), (r, hw)], TREAD, (1.0, 0.0));
        lathe(&[(r, hw), (hub, hw)], SIDEWALL, (0.0, 1.0));
        lathe(&[(hub, hw), (hub * 0.86, hw * 0.92), (0.0, hw * 0.6)], ALLOY, (0.0, 1.0));
        return;
    }
    // the tyre: tread, rounded shoulders, bulging walls, a bead against the rim
    let wall = |s: f64| {
        vec![(r - 0.012, s * hw * 0.80), (r - 0.022, s * hw * 0.93), (r - h * 0.30, s * hw * 1.02), (r - h * 0.55, s * hw * 1.035), (r - h * 0.8, s * hw * 0.98), (hub + 0.006, s * hw * 0.90), (hub - 0.004, s * hw * 0.86)]
    };
    if fine {
        // four grooves round it
        let g = 0.007;
        let mut line = vec![(r - 0.012, -hw * 0.80), (r - 0.003, -hw * 0.68)];
        for x in [-0.45, -0.15, 0.15, 0.45] {
            let (a, b) = (hw * (x - 0.045), hw * (x + 0.045));
            line.extend([(r, a), (r - g, a + 0.001), (r - g, b - 0.001), (r, b)]);
        }
        line.extend([(r - 0.003, hw * 0.68), (r - 0.012, hw * 0.80)]);
        lathe(&line, TREAD, (1.0, 0.0));
    } else {
        lathe(&[(r - 0.012, -hw * 0.80), (r, -hw * 0.6), (r, hw * 0.6), (r - 0.012, hw * 0.80)], TREAD, (1.0, 0.0));
    }
    lathe(&wall(1.0), SIDEWALL, (0.0, 1.0));
    lathe(&wall(-1.0), SIDEWALL, (0.0, -1.0));
    // the rim: a rolled lip, the barrel
    let capped = style == Style::Capped;
    let steel = style == Style::Steel || capped;
    let m = if steel { Mat { col: [0.32, 0.325, 0.33, 0.0], ..ALLOY } } else { ALLOY };
    let lip = hub - 0.012;
    lathe(&[(hub - 0.003, hw * 0.85), (hub + 0.001, hw * 0.92), (hub - 0.004, hw * 0.95), (lip, hw * 0.92), (lip - 0.003, hw * 0.82)], m, (0.0, 1.0));
    lathe(&[(lip - 0.003, hw * 0.82), (lip - 0.014, hw * 0.55), (lip - 0.018, -hw * 0.85)], if steel { m } else { DARK_ALLOY }, (-1.0, 0.0));
    lathe(&[(hub, -hw * 0.86), (0.05, -hw * 0.7)], UNDER, (0.0, -1.0));
    if style == Style::Wire {
        // a painted well, spokes crossing from both ends of the hub, a drum behind them, a bright cap
        let paint = Mat { col: [0.55, 0.50, 0.38, 0.0], ..ALLOY };
        lathe(&[(lip - 0.004, hw * 0.84), (lip - 0.022, hw * 0.52), (lip - 0.034, 0.0), (lip - 0.022, -hw * 0.6)], paint, (-1.0, 0.0));
        lathe(&[(lip * 0.62, -hw * 0.95), (lip * 0.62, -hw * 0.25), (lip * 0.58, -hw * 0.15), (0.03, -hw * 0.10)], car_drum(), (0.6, 1.0));
        lathe(&[(0.052, -hw * 0.3), (0.052, hw * 0.95), (0.046, hw * 1.12), (0.036, hw * 1.20), (0.0, hw * 1.26)], CHROME, (0.6, 1.0));
        let n = if fine { 40 } else { 20 };
        for k in 0..n {
            let t = TAU * k as f64 / n as f64;
            let lean = if k % 2 == 0 { 0.30 } else { -0.30 };
            let o = if k % 4 < 2 { hw * 0.85 } else { -hw * 0.2 };
            p.bar(&[at(t - lean, 0.050, o), at(t, lip - 0.030, hw * 0.05)], if fine { 0.0026 } else { 0.004 }, if fine { 5 } else { 3 }, paint);
        }
        return;
    }
    if steel {
        // a pressed disc, domed at the hub, with round holes
        let rr = lip - 0.012;
        lathe(&[(rr, hw * 0.25), (rr * 0.86, hw * 0.42), (rr * 0.78, hw * 0.45), (rr * 0.62, hw * 0.40), (rr * 0.5, hw * 0.62), (rr * 0.36, hw * 0.68), (rr * 0.33, hw * 0.60), (0.0, hw * 0.60)], m, (0.0, 1.0));
        if capped {
            // a chromed cap over the nuts, pressed with a ring, and a bright trim ring at the rim
            let c = rr * 0.56;
            lathe(&[(c, hw * 0.60), (c * 0.98, hw * 0.70), (c * 0.86, hw * 0.78), (c * 0.76, hw * 0.79), (c * 0.70, hw * 0.76), (c * 0.62, hw * 0.79), (c * 0.40, hw * 0.88), (0.0, hw * 0.92)], CHROME, (0.0, 1.0));
            lathe(&[(hub - 0.006, hw * 0.955), (lip - 0.004, hw * 0.94), (lip - 0.02, hw * 0.72)], CHROME, (0.0, 1.0));
        }
        for k in 0..if fine { 10 } else { 5 } {
            let t = TAU * k as f64 / 10.0 * if fine { 1.0 } else { 2.0 };
            dome(p, at(t, rr * 0.72, hw * 0.445), out, 0.017, 0.001, 10, GAP);
        }
        if capped {
            return;
        }
        lugs(p, &at, out, rr * 0.22, hw * 0.62, 5, 0.009);
        dome(p, at(0.0, 0.0, hw * 0.6), out, rr * 0.17, 0.02, 16, DARK_ALLOY);
        return;
    }
    // brake disc, its bell, the dark behind
    let rd = lip * 0.84;
    lathe(&[(rd, hw * 0.12), (rd, hw * 0.16), (rd - 0.002, hw * 0.18), (rd * 0.58, hw * 0.18), (rd * 0.55, hw * 0.35), (0.03, hw * 0.35)], DISC, (0.0, 1.0));
    lathe(&[(lip - 0.018, -hw * 0.2), (rd * 0.5, -hw * 0.2)], UNDER, (0.0, 1.0));
    // spokes: bars that run from the hub out to the lip, dished, with rounded backs
    let (count, twin) = match style {
        Style::Twin(k) => (k, true),
        Style::Spokes(k) => (k, false),
        Style::Steel | Style::Capped | Style::Wire => (0, false),
    };
    let rows = grid(0.0, 1.0, if fine { 0.125 } else { 0.5 });
    // (across a spoke: place, drop)
    let cross: &[(f64, f64)] = if fine { &[(-1.0, 1.0), (-1.0, 0.35), (-0.86, 0.08), (-0.55, 0.0), (0.55, 0.0), (0.86, 0.08), (1.0, 0.35), (1.0, 1.0)] } else { &[(-1.0, 1.0), (-1.0, 0.0), (1.0, 0.0), (1.0, 1.0)] };
    for k in 0..count {
        for s in if twin { &[-1.0, 1.0][..] } else { &[0.0][..] } {
            let t0 = TAU * k as f64 / count as f64;
            let line = |v: f64| {
                let rad = mix(0.045, lip + 0.001, v);
                // the pair spreads towards the lip
                let off = if twin { s * mix(0.016, 0.052, v) * hub / 0.21 } else { 0.0 };
                let face = hw * (0.88 - 0.22 * (1.0 - v).powf(1.6) - 0.05 * (v * std::f64::consts::PI).sin());
                let wide = if twin { mix(0.013, 0.0125, v) + 0.006 * smooth_end(v) } else { mix(0.024, 0.016, v) + 0.008 * smooth_end(v) };
                (rad, off, face, wide)
            };
            let first = p.pos.len() as u32;
            for &v in &rows {
                let (rad, off, face, wide) = line(v);
                let d = dir(t0);
                let a = dir(t0 + TAU * 0.25);
                for (i, &(x, z)) in cross.iter().enumerate() {
                    let q = c + d * rad + a * (off + x * wide) + out * (face - z * 0.03);
                    let nx = if z >= 1.0 || (z - 0.35).abs() < 1e-9 { (x, 0.15) } else if i <= 2 { (-0.7, 0.7) } else if x.abs() > 0.7 { (0.7, 0.7) } else { (0.0, 1.0) };
                    p.vert_uv(q, a * nx.0 + out * nx.1, m, [t0 as f32, rad as f32]);
                }
            }
            let w = cross.len() as u32;
            for j in 0..rows.len() as u32 - 1 {
                for i in 0..w - 1 {
                    p.quad([first + j * w + i, first + j * w + i + 1, first + (j + 1) * w + i + 1, first + (j + 1) * w + i]);
                }
            }
        }
    }
    // the hub: a boss the spokes grow from, nuts, a cap
    let mut boss = |line: &[(f64, f64)], m: Mat| {
        let (a, b) = (line[0], line[1]);
        p.sheet_by(&grid(0.0, TAU, TAU / if fine { 28.0 } else { 10.0 }), &[0.0, 1.0], |q| (q - c).normalize_or(out) + out, m, |t, v| at(t, mix(a.0, b.0, v), mix(a.1, b.1, v)));
    };
    boss(&[(0.078 * hub / 0.21, hw * 0.52), (0.066 * hub / 0.21, hw * 0.69)], m);
    boss(&[(0.066 * hub / 0.21, hw * 0.69), (0.001, hw * 0.70)], m);
    if fine {
        lugs(p, &at, out, 0.05 * hub / 0.21, hw * 0.70, 5, 0.008);
        ring(p, at(0.0, 0.0, hw * 0.705), out, 0.029, 0.002, 20, CHROME);
    }
    dome(p, at(0.0, 0.0, hw * 0.70), out, 0.028, 0.006, if fine { 20 } else { 8 }, DARK_ALLOY);
}

fn car_drum() -> Mat {
    Mat { col: [0.02, 0.02, 0.021, 0.0], ..CAST }
}

fn smooth_end(v: f64) -> f64 {
    ((v - 0.8) / 0.2).max(0.0).powi(2) + ((0.25 - v) / 0.25).max(0.0).powi(2)
}

fn lugs(p: &mut Piece, at: &impl Fn(f64, f64, f64) -> DVec3, out: DVec3, r: f64, o: f64, n: usize, size: f64) {
    for k in 0..n {
        let t = TAU * (k as f64 + 0.5) / n as f64;
        let c = at(t, r, o);
        dome(p, c, out, size * 1.5, 0.0005, 10, GAP);
        p.lump(c, DVec3::new(size, size, size) * 0.9, DMat3::from_rotation_z(t), 0.4, 2, CHROME, |q| q);
    }
}
