//! Hair cards: head hair and facial hair as strips of alpha-tested quads with generated strand textures.
//!
//! A style is a handful of numbers (length, lift off the scalp, droop, volume, curl, frizz, clumping, card width).
//! Roots are spread over the scalp shell (dress.rs makes it: a dense shell that hides the skin underneath).
//! Guide strands grow from a few of them (a sixth), combed away from the parting or towards a gather point
//! (ponytail, bun), pulled down by gravity, kept clear of the head by the body's distance field and curled
//! round their own axis. Every card follows the guide of its clump, closer towards the tip (clumping), with a
//! little noise (frizz). A card is a ribbon along its strand lying flat on the head, both faces modelled (the
//! renderer culls back faces), its texture's v axis running root to tip (the hair shading reads the strand
//! direction from it, docs/RENDERING.md).
//!
//! Colour is a melanin model: the profile's hair colour is fitted to eumelanin and pheomelanin concentrations
//! (d'Eon et al.'s absorption coefficients), each strand of the texture varies them a little, grey strands come
//! in with age, and the tips are a little lighter than the roots. Long styles carry pin weights (root 1, tip 0)
//! for the engine's hair and cloth simulation (src/cloth).

use super::body::Body;
use super::profile::{Resolved, Rng};
use super::rig::W;
use super::{Mat, Piece};
use glam::Vec3;

/// An RGBA image (sRGB, 8 bits a channel) written into the .glb.
#[derive(Clone, Debug)]
pub struct Tex {
    pub name: String,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
    /// repeat in both directions (stubble); cards clamp
    pub tile: bool,
}

fn sstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Absorption of eumelanin and pheomelanin per unit concentration (d'Eon, Francois, Hill, Letteri and Aubry 2011).
const EU: [f32; 3] = [0.419, 0.697, 1.37];
const PHEO: [f32; 3] = [0.187, 0.4, 1.05];
/// The lightest a strand gets (a white hair is not a white sheet of paper).
const WHITE: f32 = 0.82;

/// The albedo of a strand of hair with these melanin concentrations.
pub fn melanin_albedo(eu: f32, pheo: f32) -> [f32; 3] {
    [0, 1, 2].map(|c| WHITE * (-(EU[c] * eu + PHEO[c] * pheo)).exp())
}

/// The eumelanin and pheomelanin concentrations whose albedo is nearest a colour (in log space).
pub fn melanin_fit(c: [f32; 3]) -> (f32, f32) {
    let target = c.map(|x| (x.max(0.0) + 0.004).ln());
    let mut best = (f32::MAX, 0.0, 0.0);
    for i in 0..=220 {
        let e = i as f32 * 0.07;
        for j in 0..=110 {
            let p = j as f32 * 0.075;
            let a = melanin_albedo(e, p);
            let err: f32 = (0..3).map(|k| ((a[k] + 0.004).ln() - target[k]).powi(2)).sum();
            if err < best.0 {
                best = (err, e, p);
            }
        }
    }
    (best.1, best.2)
}

fn to_srgb(x: f32) -> u8 {
    let x = x.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 { x * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5) as u8
}

/// Share of grey strands for an age, kept so the mean of the strands is still the profile's colour.
pub fn grey_share(color: [f32; 3], age: f32) -> f32 {
    let g = ((age - 38.0) / 40.0).clamp(0.0, 0.8);
    // the pigmented strands keep at least a third of the colour: a black-haired old man is still mostly dark
    let room = (0..3).map(|k| (color[k] * 0.67 / (WHITE - color[k] * 0.33).max(1e-3)).clamp(0.0, 1.0)).fold(1.0f32, f32::min);
    g.min(room)
}

/// A strand texture: `cols` card variants side by side, strands running down v (root at the top). Each strand has
/// its own melanin (around the fitted concentrations), width, waviness and length (tips end at different
/// places and taper); grey strands come in with `grey`.
#[allow(clippy::too_many_arguments)]
pub fn strand_texture(name: &str, color: [f32; 3], grey: f32, wave: f32, seed: u64, w: u32, h: u32, cols: u32) -> Tex {
    let mut rng = Rng::new(seed ^ 0x51a7_d00d);
    // the pigmented strands' colour, so that the mean with the grey ones is the asked colour
    let natural: [f32; 3] = [0, 1, 2].map(|k| ((color[k] - grey * WHITE) / (1.0 - grey).max(0.05)).max(color[k] * 0.3).max(0.002));
    let (eu, pheo) = melanin_fit(natural);
    // two pigments cannot make every colour: what they miss is made up by a tint over all strands, so their mean
    // is the asked colour while their variation (and the grey) still follows the pigments
    let fit = melanin_albedo(eu, pheo);
    // (black hair's blue is many orders of magnitude off: the tint may be large)
    let tint: [f32; 3] = [0, 1, 2].map(|k| (natural[k] / fit[k].max(1e-12)).clamp(0.05, 1e6));
    let mut acc = vec![[0.0f32; 4]; (w * h) as usize];
    let cw = w / cols;
    for col in 0..cols {
        // the last variant is sparse (flyaways at the edge of a clump)
        // (dense enough that a card reads as a lock of hair, not a few threads, once mip-mapped and dithered)
        let n = if col == cols - 1 { cw / 4 } else { cw * 9 / 10 };
        for _ in 0..n {
            let x0 = (col * cw) as f32 + 1.5 + rng.f() * (cw as f32 - 3.0);
            let width = 0.8 + rng.f() * 1.0;
            let amp = (0.4 + rng.f() * 1.6) * (1.0 + 3.0 * wave);
            let freq = (1.5 + rng.f() * 2.5) * (1.0 + 4.0 * wave);
            let ph = rng.f() * 6.283;
            let drift = rng.normal(1.5);
            let end = 0.72 + rng.f() * 0.27;
            let gr = rng.f() < grey;
            // (concentrations vary by a fixed amount, not a share: a share of a black hair's would swing its blue
            // channel by orders of magnitude)
            let e = (eu + rng.normal(0.3)).max(0.0);
            let p = (pheo + rng.normal(0.12)).max(0.0);
            let bright = 1.0 + rng.normal(0.08);
            for y in 0..h {
                let v = (y as f32 + 0.5) / h as f32;
                if v > end {
                    break;
                }
                // tips taper; the strand lightens a little towards its tip (older, sun-bleached keratin)
                let taper = 1.0 - sstep(end - 0.18, end, v) * 0.85;
                let mut c = if gr { melanin_albedo(0.03, 0.02) } else { let a = melanin_albedo(e, p); [0, 1, 2].map(|k| (a[k] * tint[k] * (0.92 + 0.25 * v)).min(0.95)) };
                // darker at the root, where the hair is in its own shadow
                let root = 0.55 + 0.45 * sstep(0.0, 0.12, v);
                for x in c.iter_mut() {
                    *x *= root * bright;
                }
                let xc = x0 + amp * (v * freq * 6.283 + ph).sin() + drift * v;
                let half = width * taper * 0.5;
                let lo = (xc - half - 1.0).floor().max((col * cw) as f32) as i32;
                let hi = (xc + half + 1.0).ceil().min(((col + 1) * cw - 1) as f32) as i32;
                for x in lo..=hi {
                    let cov = (half + 0.5 - ((x as f32 + 0.5) - xc).abs()).clamp(0.0, 1.0);
                    if cov <= 0.0 {
                        continue;
                    }
                    let a = &mut acc[(y * w + x as u32) as usize];
                    // over: the strand on top of what is there
                    for k in 0..3 {
                        a[k] = a[k] * (1.0 - cov) + c[k] * cov;
                    }
                    a[3] = a[3] * (1.0 - cov) + cov;
                }
            }
        }
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    // the colour under transparent texels is the mean strand colour, so filtering does not darken the edges
    let mean = natural;
    for a in &acc {
        // (the sums are premultiplied by coverage)
        let c = if a[3] > 1e-3 { [a[0] / a[3], a[1] / a[3], a[2] / a[3]] } else { mean };
        rgba.extend_from_slice(&[to_srgb(c[0]), to_srgb(c[1]), to_srgb(c[2]), (a[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u8]);
    }
    Tex { name: name.into(), w, h, rgba, tile: false }
}

/// A stubble texture (tiles): short dark hairs a fraction of a millimetre across, in random directions.
pub fn stubble_texture(color: [f32; 3], seed: u64) -> Tex {
    let (w, h) = (128u32, 128u32);
    let mut rng = Rng::new(seed ^ 0x57ab_b1e5);
    let mut a = vec![0.0f32; (w * h) as usize];
    let n = 900;
    for _ in 0..n {
        let (x0, y0) = (rng.f() * w as f32, rng.f() * h as f32);
        let ang = -1.57 + rng.normal(0.5);
        let len = 1.0 + rng.f() * 2.2;
        let (dx, dy) = (ang.cos(), ang.sin());
        for s in 0..=6 {
            let t = s as f32 / 6.0 * len;
            let (x, y) = ((x0 + dx * t).rem_euclid(w as f32) as u32, (y0 + dy * t).rem_euclid(h as f32) as u32);
            let i = (y * w + x) as usize;
            a[i] = a[i].max(0.9 - 0.3 * t / len);
        }
    }
    // a little darker than the hair (short hairs seen end on), in the hair's own colour
    let c: [f32; 3] = color.map(|x| (x * 0.85).min(0.95));
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for x in &a {
        rgba.extend_from_slice(&[to_srgb(c[0]), to_srgb(c[1]), to_srgb(c[2]), (x * 255.0) as u8]);
    }
    Tex { name: "stubble".into(), w, h, rgba, tile: true }
}

/// The numbers of a card style.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// strand length (m)
    pub len: f32,
    pub segs: usize,
    /// cards at standard detail
    pub cards: usize,
    /// how far the roots rise off the scalp before they turn (0 lying flat .. 1 standing straight out)
    pub lift: f32,
    /// how hard gravity pulls (per 5 cm of strand)
    pub droop: f32,
    /// how far from the head the strands keep, gained along their length (m)
    pub volume: f32,
    /// curl radius (m) and turns per metre
    pub curl_r: f32,
    pub curl_f: f32,
    pub frizz: f32,
    /// how close to their guide the cards of a clump come at the tip (0..1)
    pub clump: f32,
    /// card width at the root (m)
    pub width: f32,
    /// simulated (long styles): pin weights from root to tip
    pub dynamic: bool,
    /// waviness of the strands in the texture
    pub wave: f32,
}

/// The card style of a hair style; None for styles that are only a shell (bald, buzz).
pub fn style(name: &str) -> Option<Style> {
    let base = Style { len: 0.06, segs: 4, cards: 500, lift: 0.3, droop: 0.25, volume: 0.007, curl_r: 0.0, curl_f: 0.0, frizz: 0.08, clump: 0.4, width: 0.016, dynamic: false, wave: 0.0 };
    Some(match name {
        "short" => base,
        "fade" => Style { len: 0.05, cards: 300, lift: 0.4, ..base },
        // (more and narrower cards than the other long styles: a bob's sides are seen close up at the cheeks, where
        // 520 cards of 2 cm read as a few thick strands)
        "bob" => Style { len: 0.2, segs: 7, cards: 760, lift: 0.15, droop: 1.0, volume: 0.014, clump: 0.42, width: 0.013, dynamic: true, ..base },
        "long" => Style { len: 0.46, segs: 11, cards: 640, lift: 0.12, droop: 1.2, volume: 0.012, clump: 0.6, width: 0.022, dynamic: true, ..base },
        "curly" => Style { len: 0.2, segs: 12, cards: 620, lift: 0.45, droop: 0.55, volume: 0.022, curl_r: 0.012, curl_f: 28.0, frizz: 0.15, clump: 0.65, width: 0.016, dynamic: true, wave: 0.4 },
        "afro" => Style { len: 0.11, segs: 7, cards: 950, lift: 0.95, droop: 0.04, volume: 0.035, curl_r: 0.006, curl_f: 55.0, frizz: 0.4, clump: 0.3, width: 0.018, wave: 1.0, ..base },
        "ponytail" => Style { len: 0.3, segs: 6, cards: 380, lift: 0.05, droop: 0.0, volume: 0.005, clump: 0.3, width: 0.018, ..base },
        "bun" => Style { len: 0.3, segs: 6, cards: 340, lift: 0.05, droop: 0.0, volume: 0.005, clump: 0.3, width: 0.018, ..base },
        _ => return None,
    })
}

/// A strand: points from root to tip, and the outward direction at the root.
struct Strand {
    pts: Vec<Vec3>,
    out: Vec3,
}

/// Push a point out of the body to at least `gap` from it.
fn clear(body: &Body, p: Vec3, gap: f32) -> Vec3 {
    super::dress::clear_of(body, p, gap)
}

/// Grow a strand from a root (with the scalp normal there): combed along `comb`, towards `gather` if given (it
/// ends there), pulled down, kept `gap0 .. gap0 + volume` clear of the head and out of the face.
#[allow(clippy::too_many_arguments)]
fn grow(body: &Body, root: Vec3, nrm: Vec3, comb: Vec3, gather: Option<Vec3>, st: &Style, len: f32, segs: usize, keep_face: bool) -> Vec<Vec3> {
    let hf = &body.marks.head;
    let seg = len / segs as f32;
    let down = -Vec3::Y;
    let mut d = (nrm * st.lift + comb * (1.0 - st.lift)).normalize_or(down);
    let mut p = root;
    let mut pts = Vec::with_capacity(segs + 1);
    pts.push(p);
    for k in 1..=segs {
        let t = k as f32 / segs as f32;
        let mut want = d;
        if let Some(g) = gather {
            let to = g - p;
            if to.length() <= seg {
                p = g;
                pts.push(p);
                continue;
            }
            want = want * 0.3 + to.normalize() * 1.2;
        } else {
            want += down * st.droop * (seg / 0.05) + comb * 0.15 * (seg / 0.05);
        }
        d = want.normalize_or(down);
        let mut q = p + d * seg;
        if keep_face {
            // long hair falls beside the face, not over it
            let l = hf.local(q);
            if l.z > -0.08 && l.y < 0.3 && l.y > -0.9 && l.x.abs() < 0.36 {
                let side = if l.x >= 0.0 { 1.0 } else { -1.0 };
                q = hf.p(side * 0.36, l.y, l.z.min(0.05));
            }
        }
        let gap = 0.003 + st.volume * t.sqrt();
        q = clear(body, q, gap);
        d = (q - p).normalize_or(d);
        p = q;
        pts.push(p);
    }
    pts
}

/// Curl a strand round its own axis (the root stays put).
fn curl(pts: &mut [Vec3], out: Vec3, r: f32, f: f32, phase: f32) {
    if r <= 0.0 || pts.len() < 3 {
        return;
    }
    let base: Vec<Vec3> = pts.to_vec();
    let mut s = 0.0;
    for k in 1..pts.len() {
        s += (base[k] - base[k - 1]).length();
        let t = (base[(k + 1).min(base.len() - 1)] - base[k - 1]).normalize_or(-Vec3::Y);
        let b1 = t.cross(out).normalize_or(Vec3::X);
        let b2 = t.cross(b1);
        let a = std::f32::consts::TAU * f * s + phase;
        let ramp = sstep(0.0, 0.03, s);
        pts[k] = base[k] + (b1 * (a.cos() - phase.cos()) + b2 * (a.sin() - phase.sin())) * r * ramp;
    }
}

/// Roots spread over a shell's triangles by area times `weight` at the triangle's centre: (position, normal, a source
/// vertex of the triangle).
fn roots(p: &Piece, n: usize, rng: &mut Rng, keep: &dyn Fn(Vec3) -> bool, weight: &dyn Fn(Vec3) -> f32) -> Vec<(Vec3, Vec3, usize)> {
    let tris: Vec<[u32; 3]> = p.tris.iter().copied().filter(|t| t.iter().all(|&v| keep(p.pos[v as usize]))).collect();
    let areas: Vec<f32> = tris
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| p.pos[v as usize]);
            (b - a).cross(c - a).length() * 0.5 * weight((a + b + c) / 3.0).max(0.0)
        })
        .collect();
    let total: f32 = areas.iter().sum();
    if tris.is_empty() || total <= 0.0 {
        return vec![];
    }
    let mut cum = Vec::with_capacity(areas.len());
    let mut s = 0.0;
    for a in &areas {
        s += a;
        cum.push(s);
    }
    (0..n)
        .map(|_| {
            let x = rng.f() * total;
            let i = cum.partition_point(|c| *c < x).min(tris.len() - 1);
            let t = tris[i];
            let (mut u, mut v) = (rng.f(), rng.f());
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let (a, b, c) = (t[0] as usize, t[1] as usize, t[2] as usize);
            let pos = p.pos[a] * (1.0 - u - v) + p.pos[b] * u + p.pos[c] * v;
            let nrm = (p.nrm[a] * (1.0 - u - v) + p.nrm[b] * u + p.nrm[c] * v).normalize_or(Vec3::Y);
            (pos, nrm, a)
        })
        .collect()
}

/// Cards from strands: a ribbon along each strand, flat to `out`, both faces, texture column `col[i]` of `cols`.
/// `pin` gives a vertex's pin weight from its distance along the strand (None: not simulated); `weights` a
/// vertex's skin weights from (strand, point).
#[allow(clippy::too_many_arguments)]
fn ribbons(name: &str, mat: Mat, strands: &[Strand], width: f32, cols: u32, col: &[u32], color: [f32; 4], pin: Option<&dyn Fn(f32) -> f32>, weights: &dyn Fn(usize, Vec3) -> W) -> Piece {
    let mut p = Piece::new(name, mat);
    for side in 0..2 {
        for (si, s) in strands.iter().enumerate() {
            let n = s.pts.len();
            if n < 2 {
                continue;
            }
            let base = p.pos.len() as u32;
            let cw = 1.0 / cols as f32;
            let (u0, u1) = (col[si] as f32 * cw + 0.01, (col[si] + 1) as f32 * cw - 0.01);
            let mut dist = 0.0;
            for k in 0..n {
                if k > 0 {
                    dist += (s.pts[k] - s.pts[k - 1]).length();
                }
                let t = k as f32 / (n - 1) as f32;
                let tan = (s.pts[(k + 1).min(n - 1)] - s.pts[k.saturating_sub(1)]).normalize_or(-Vec3::Y);
                let b = tan.cross(s.out).normalize_or(Vec3::X);
                let w = width * (1.0 - 0.55 * t) * 0.5;
                let v = 0.01 + 0.98 * t;
                for (e, u) in [(-1.0f32, u0), (1.0, u1)] {
                    let q = s.pts[k] + b * w * e;
                    p.pos.push(q);
                    // hair normals point away from the head, the same on both faces (lit like a mass of hair)
                    p.nrm.push((s.out * 0.85 + tan.cross(b) * 0.15).normalize_or(s.out));
                    p.col.push(color);
                    p.uv.push([u, v]);
                    p.weights.push(weights(si, q));
                    p.source.push(u32::MAX);
                    if let Some(f) = pin {
                        p.pin.push(f(dist));
                    }
                }
            }
            for k in 0..n as u32 - 1 {
                let (a, b, c, d) = (base + 2 * k, base + 2 * k + 1, base + 2 * k + 3, base + 2 * k + 2);
                if side == 0 {
                    p.tris.push([a, b, c]);
                    p.tris.push([a, c, d]);
                } else {
                    p.tris.push([a, c, b]);
                    p.tris.push([a, d, c]);
                }
            }
        }
    }
    if pin.is_some() {
        p.sim = "hair".into();
    }
    p
}

/// Detail level's share of the cards.
fn share(detail: &str) -> f32 {
    match detail {
        "crowd" => 0.4,
        "hero" => 1.6,
        _ => 1.0,
    }
}

/// Head hair cards over the scalp shell `scalp` for style `name` (texture `tex`). Empty for shell-only styles.
pub fn head_cards(r: &Resolved, body: &Body, scalp: &Piece, name: &str, tex: usize, mean: [f32; 3]) -> Vec<Piece> {
    let Some(st) = style(name) else { return vec![] };
    if scalp.tris.is_empty() {
        return vec![];
    }
    let m = &body.marks;
    let hf = &m.head;
    let hh = hf.hh;
    let centre = hf.p(0.0, 0.05, -0.3);
    let (hx, hy, hz) = (hf.dir(Vec3::X), hf.dir(Vec3::Y), hf.dir(Vec3::Z));
    let mut rng = Rng::new(r.seed ^ 0x4a1c_ca2d);
    let k = share(&r.detail);
    let n = ((st.cards as f32) * k) as usize;
    let part = *rng.pick(&[-0.13f32, 0.0, 0.13, 0.13, 99.0]);
    let keep: Box<dyn Fn(Vec3) -> bool> = if name == "fade" { Box::new(|p: Vec3| hf.local(p).y > 0.2) } else { Box::new(|_| true) };
    let long = matches!(name, "bob" | "long" | "curly");
    // long styles: half as many roots again over the sides and the back as over the crown, where the hair hangs
    // in view beside the face and would otherwise thin out into clumps
    let side_w = |p: Vec3| -> f32 {
        let q = hf.local(p);
        if long { 1.0 + 0.5 * sstep(0.3, 0.7, q.x.abs()) + 0.3 * sstep(0.2, 0.6, -q.z) * sstep(0.2, -0.2, q.y) } else { 1.0 }
    };
    let rs = roots(scalp, n, &mut rng, &*keep, &side_w);
    let gather = match name {
        "ponytail" => Some(hf.p(0.0, 0.05, -0.74)),
        "bun" => Some(hf.p(0.0, 0.38, -0.66)),
        _ => None,
    };
    let comb_at = |p: Vec3, nrm: Vec3| -> Vec3 {
        let q = hf.local(p);
        let side = if part > 9.0 { 0.0 } else if q.x >= part { 1.0 } else { -1.0 };
        let c = match name {
            "bob" | "long" | "curly" => {
                if q.z > 0.02 && q.y > 0.1 {
                    hx * side * 1.0 - hy * 0.25 - hz * 0.2
                } else {
                    hx * side * 0.5 - hy * 0.7 - hz * 0.35
                }
            }
            "afro" => -hy * 0.2 - hz * 0.2,
            _ => -hz * 0.8 + hx * side * 0.45 - hy * 0.1,
        };
        (c - nrm * c.dot(nrm)).normalize_or(-hz)
    };
    // guides: one clump in six (one in four for long styles: smaller clumps, more of them)
    let nclump = (rs.len() / if long { 4 } else { 6 }).max(1);
    let len_of = |p: Vec3| -> f32 {
        match gather {
            Some(g) => (g - p).length() * 1.25 + 0.01,
            None => st.len * (0.85 + 0.3 * sstep(-0.5, 0.3, -hf.local(p).z)),
        }
    };
    use rayon::prelude::*;
    let phases: Vec<f32> = (0..nclump).map(|_| rng.f() * 6.283).collect();
    let guides: Vec<Strand> = rs[..nclump]
        .par_iter()
        .enumerate()
        .map(|(i, &(p, nrm, _))| {
            let mut pts = grow(body, p, nrm, comb_at(p, nrm), gather, &st, len_of(p), st.segs, long);
            let out = (p - centre).normalize_or(nrm);
            curl(&mut pts, out, st.curl_r, st.curl_f, phases[i]);
            Strand { pts, out }
        })
        .collect();
    // each card follows the nearest guide
    let jitter: Vec<(Vec3, f32, u32)> = (0..rs.len()).map(|_| (Vec3::new(rng.f() - 0.5, rng.f() - 0.5, rng.f() - 0.5), 0.85 + 0.3 * rng.f(), (rng.u64() % 4) as u32)).collect();
    // how tightly each clump gathers (some locks are loose, some tight), and for each card a share of that: a
    // quarter of the cards hang loose between the clumps, so the tips do not all meet in a few thick strands
    let clump_k: Vec<f32> = (0..nclump).map(|_| 0.55 + 0.8 * rng.f()).collect();
    let card_k: Vec<f32> = (0..rs.len()).map(|_| if rng.f() < 0.25 { 0.25 * rng.f() } else { 0.7 + 0.3 * rng.f() }).collect();
    let cards: Vec<Strand> = rs
        .par_iter()
        .enumerate()
        .map(|(i, &(p, nrm, _))| {
            let gi = if i < nclump {
                i
            } else {
                (0..nclump).min_by(|a, b| (rs[*a].0 - p).length_squared().total_cmp(&(rs[*b].0 - p).length_squared())).unwrap_or(0)
            };
            let g = &guides[gi];
            let off = p - g.pts[0];
            let (j, lscale, _) = jitter[i];
            let nn = g.pts.len();
            let mut pts = Vec::with_capacity(nn);
            for (kk, gp) in g.pts.iter().enumerate() {
                let t = kk as f32 / (nn - 1).max(1) as f32;
                let tt = t * lscale.min(1.0);
                let ck = (st.clump * clump_k[gi] * card_k[i]).min(0.9);
                let mut q = *gp + off * (1.0 - ck * tt.powf(0.7)) + j * st.frizz * 0.03 * tt * tt;
                if kk > 0 {
                    q = clear(body, q, 0.002 + st.volume * 0.6 * t.sqrt());
                }
                pts.push(q);
            }
            // (shorter cards end early: the tips of a clump are ragged)
            if lscale < 1.0 && pts.len() > 2 {
                let last = pts.len() - 1;
                for kk in 1..=last {
                    let t = kk as f32 / last as f32;
                    let s = t * lscale;
                    let f = s * last as f32;
                    let (a, b) = (f.floor() as usize, (f.floor() as usize + 1).min(last));
                    let w = f - f.floor();
                    pts[kk] = pts[a].lerp(pts[b], w);
                }
            }
            let out = (p - centre).normalize_or(nrm);
            let _ = hh;
            Strand { pts, out }
        })
        .collect();
    let col: Vec<u32> = jitter.iter().map(|j| j.2).collect();
    let head = body.bone("head");
    let color = [mean[0], mean[1], mean[2], 1.0];
    let dyn_pin = |s: f32| 1.0 - sstep(0.025, 0.11, s);
    let pin: Option<&dyn Fn(f32) -> f32> = if st.dynamic { Some(&dyn_pin) } else { None };
    let wfn = |_: usize, q: Vec3| if long { super::dress::hang_weights(body, q.y) } else { W::one(head) };
    let mut out = vec![ribbons("hair_cards", Mat::HairCards(tex), &cards, st.width, 4, &col, color, pin, &wfn)];
    // the tail of a ponytail, or the bun
    if let Some(g) = gather {
        let tn = ((if name == "ponytail" { 130.0 } else { 90.0 }) * k) as usize;
        let mut tails = vec![];
        let mut tcol = vec![];
        for i in 0..tn {
            let a = rng.f() * 6.283;
            let rad = 0.012 * rng.f().sqrt();
            let off = (hx * a.cos() + hy * a.sin() * 0.6) * rad;
            let mut pts = vec![];
            if name == "ponytail" {
                // hanging from the tie: out behind the head, then down
                let len = 0.3 * (0.8 + 0.4 * rng.f());
                let segs = 9;
                let mut p = g + off;
                let mut d = (-hz * 0.8 - hy * 0.4).normalize();
                pts.push(p);
                for kk in 1..=segs {
                    let t = kk as f32 / segs as f32;
                    d = (d - hy * 0.35 + off.normalize_or(hx) * 0.05 * t).normalize();
                    let q = clear(body, p + d * (len / segs as f32) + off * 0.6 * (len / segs as f32) / 0.012 * 0.05, 0.01 + 0.012 * t);
                    p = q;
                    pts.push(p);
                }
            } else {
                // round the bun: an arc over a ball at the gather point
                let br = 0.04 * hh / 0.115 * (0.75 + 0.25 * rng.f());
                let axis = Vec3::new(rng.f() - 0.5, rng.f() - 0.5, rng.f() - 0.5).normalize_or(Vec3::X);
                let start = axis.any_orthonormal_vector();
                let c = g - hz * br * 0.4;
                for kk in 0..=8 {
                    let ang = kk as f32 / 8.0 * 4.2;
                    let rot = glam::Quat::from_axis_angle(axis, ang);
                    pts.push(c + rot * start * br);
                }
            }
            let out = if name == "ponytail" { (pts[pts.len() / 2] - g + hz * 0.05).normalize_or(-hz) } else { (pts[4] - g).normalize_or(-hz) };
            let _ = i;
            tails.push(Strand { pts, out });
            tcol.push((rng.u64() % 4) as u32);
        }
        let tail_pin = |s: f32| 1.0 - sstep(0.0, 0.07, s);
        let tp: Option<&dyn Fn(f32) -> f32> = if name == "ponytail" { Some(&tail_pin) } else { None };
        let tw = |_: usize, q: Vec3| super::dress::hang_weights(body, q.y);
        let hw = |_: usize, _: Vec3| W::one(head);
        let wf: &dyn Fn(usize, Vec3) -> W = if name == "ponytail" { &tw } else { &hw };
        out.push(ribbons(if name == "ponytail" { "ponytail_cards" } else { "bun_cards" }, Mat::HairCards(tex), &tails, if name == "ponytail" { 0.024 } else { 0.02 }, 4, &tcol, color, tp, wf));
    }
    out.retain(|p| !p.tris.is_empty());
    // (all of the head's cards together: a ponytail's tail lies over the cards of the nape)
    occlude_cards(&mut out, body);
    out
}

/// Occlusion of hair cards, per vertex: how deep in the hair a point lies and how near its strand's root (roots sit
/// at the scalp, under every card). Without it every layer of cards takes the whole sky's light and its
/// reflection, and dark hair reads grey. The depth is measured the way the hair is layered, away from the body:
/// the point's distance from the skin against the farthest any card gets within a couple of centimetres of it
/// (the outside of the hair there).
pub fn occlude_cards(pieces: &mut [Piece], body: &Body) {
    use rayon::prelude::*;
    const CELL: f32 = 0.013;
    let key = |q: Vec3| (q / CELL).floor().as_ivec3();
    let dist: Vec<Vec<f32>> = pieces.iter().map(|p| p.pos.par_iter().map(|&q| body.dist_with(q, None)).collect()).collect();
    let mut outer: std::collections::HashMap<glam::IVec3, f32> = std::collections::HashMap::new();
    for (p, d) in pieces.iter().zip(&dist) {
        for (q, d) in p.pos.iter().zip(d) {
            let e = outer.entry(key(*q)).or_insert(f32::MIN);
            *e = e.max(*d);
        }
    }
    for (p, d) in pieces.iter_mut().zip(&dist) {
        p.occl = p
            .pos
            .iter()
            .zip(&p.uv)
            .zip(d)
            .map(|((&q, uv), &dq)| {
                let k = key(q);
                let mut top = dq;
                for x in -1..=1 {
                    for y in -1..=1 {
                        for z in -1..=1 {
                            if let Some(o) = outer.get(&(k + glam::IVec3::new(x, y, z))) {
                                top = top.max(*o);
                            }
                        }
                    }
                }
                let depth = (top - dq).max(0.0);
                // (v runs root to tip, 0.01 .. 0.99)
                let root = 0.55 + 0.45 * sstep(0.0, 0.35, uv[1]);
                ((0.35 + 0.65 * (-depth / 0.012).exp()) * root).clamp(0.15, 1.0)
            })
            .collect();
    }
}

/// Short cards over a beard, moustache or goatee shell (which hides the skin under them). They are in the face
/// mesh and follow the skin vertex under their root through the blend shapes.
pub fn beard_cards(r: &Resolved, body: &Body, shell: &Piece, style: &str, tex: usize, mean: [f32; 3]) -> Piece {
    let hf = &body.marks.head;
    let (hy, hz) = (hf.dir(Vec3::Y), hf.dir(Vec3::Z));
    let mut rng = Rng::new(r.seed ^ 0xbea2_d5ee);
    let n = ((match style {
        "beard" => 520.0,
        "goatee" => 180.0,
        _ => 120.0,
    }) * share(&r.detail)) as usize;
    let rs = roots(shell, n, &mut rng, &|_| true, &|_| 1.0);
    let len = if style == "beard" { 0.028 } else { 0.014 };
    let st = Style { len, segs: 3, cards: n, lift: 0.35, droop: 0.6, volume: 0.003, curl_r: 0.0, curl_f: 0.0, frizz: 0.2, clump: 0.0, width: 0.008, dynamic: false, wave: 0.6 };
    use rayon::prelude::*;
    let lens: Vec<f32> = (0..rs.len()).map(|_| 0.6 + 0.6 * rng.f()).collect();
    let strands: Vec<Strand> = rs
        .par_iter()
        .enumerate()
        .map(|(i, &(p, nrm, _))| {
            let q = hf.local(p);
            // down the chin and jaw; a moustache combs down and out from the middle
            let c = -hy * 0.8 + hz * 0.15 + hf.dir(Vec3::X) * q.x.signum() * if q.y > -0.25 { 0.5 } else { 0.1 };
            let comb = (c - nrm * c.dot(nrm)).normalize_or(-hy);
            let pts = grow(body, p, nrm, comb, None, &st, len * lens[i], st.segs, false);
            Strand { pts, out: nrm }
        })
        .collect();
    let col: Vec<u32> = (0..strands.len()).map(|_| (rng.u64() % 4) as u32).collect();
    let src: Vec<usize> = rs.iter().map(|x| x.2).collect();
    let wf = |si: usize, _: Vec3| shell.vertex_weights(src[si]);
    let mut p = ribbons("beard_cards", Mat::BeardCards(tex), &strands, st.width, 4, &col, [mean[0], mean[1], mean[2], 1.0], None, &wf);
    // the blend shapes move each card with the skin vertex under its root
    let per = p.pos.len() / strands.len().max(1) / 2;
    let half = p.pos.len() / 2;
    for i in 0..p.pos.len() {
        let si = (i % half.max(1)) / per.max(1);
        p.source[i] = shell.source.get(src.get(si).copied().unwrap_or(0)).copied().unwrap_or(u32::MAX);
    }
    p.morph = true;
    occlude_cards(std::slice::from_mut(&mut p), body);
    p
}
