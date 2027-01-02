//! The picture hair is cut from: one atlas of strands, drawn here in code and shared by everybody (`strands` in
//! pack.rs). It holds no colour. Red is how light a strand is (half: the hair's own colour), green a number of its own
//! per strand (which of them have gone grey: pbr.wgsl), blue how deep it lies in its lock, alpha the cut-out.
//!
//! Sixteen columns of 128 texels, the strands running from the root (v 0) to the tip (v 1):
//! 0-3 full locks, 4-6 thinner ones, 7 stray hairs, 8 the cap's hair, which grows in from nothing to a solid cover, and
//! stubble, 9-10 wavy locks, 11 stray wavy hairs, 12 four tiles of cropped hair, 13 a nap of short hairs, coarse hair, lashes and brow hairs, 14-15 (one wide column) four tiles of coils.

use super::profile::Rng;

pub const W: usize = 2048;
pub const H: usize = 1024;
const COL: usize = 128;

/// A part of the atlas: u from and to, v from (root) and to (tip).
#[derive(Clone, Copy, Debug)]
pub struct Tile {
    pub u: [f32; 2],
    pub v: [f32; 2],
}

fn tile(c: f32, wide: f32, v0: f32, v1: f32) -> Tile {
    let (cw, e) = (COL as f32 / W as f32, 2.0 / W as f32);
    Tile { u: [c * cw + e, (c + wide) * cw - e], v: [v0 + 0.002, v1 - 0.002] }
}
pub fn full(k: usize) -> Tile {
    tile((k % 4) as f32, 1.0, 0.0, 1.0)
}
pub fn thin(k: usize) -> Tile {
    tile(4.0 + (k % 3) as f32, 1.0, 0.0, 1.0)
}
pub fn stray(k: usize) -> Tile {
    let r = (k % 2) as f32 * 0.5;
    tile(7.0, 1.0, r, r + 0.5)
}
/// Cover from none (v at the start) to all (at the end).
pub fn cap() -> Tile {
    tile(8.0, 1.0, 0.0, 0.5)
}
pub fn stubble(k: usize) -> Tile {
    let r = 0.5 + (k % 2) as f32 * 0.25;
    tile(8.0, 1.0, r, r + 0.25)
}
pub fn wavy(k: usize) -> Tile {
    tile(9.0 + (k % 2) as f32, 1.0, 0.0, 1.0)
}
pub fn wavy_stray() -> Tile {
    tile(11.0, 1.0, 0.0, 1.0)
}
pub fn crop(k: usize) -> Tile {
    let r = (k % 4) as f32 * 0.25;
    tile(12.0, 1.0, r, r + 0.25)
}
/// A close nap of short hairs, dense in the middle and thin at its edges: laid like shingles it covers a scalp.
pub fn nap() -> Tile {
    tile(13.0, 1.0, 0.0, 0.25)
}
pub fn coarse() -> Tile {
    tile(13.0, 1.0, 0.25, 0.5)
}
pub fn lash() -> Tile {
    tile(13.0, 1.0, 0.5, 0.75)
}
/// Brow hairs: `few` of them, to be seen one by one, or as many as a pixel holds from afar.
pub fn brow(few: bool) -> Tile {
    if few { tile(13.0, 1.0, 0.875, 1.0) } else { tile(13.0, 1.0, 0.75, 0.875) }
}
pub fn coil(k: usize) -> Tile {
    let r = (k % 4) as f32 * 0.25;
    tile(14.0, 2.0, r, r + 0.25)
}

struct Sheet {
    /// lightness, number, depth (each times the cover), cover
    px: Vec<[f32; 4]>,
}

/// One strand: where it starts and ends (v in texels), its middle line, half width (texels), and what it carries.
struct Strand<'a> {
    y: [f32; 2],
    x: &'a dyn Fn(f32) -> f32,
    half: f32,
    /// share of its length over which the tip narrows to nothing, and the root
    tip: f32,
    root: f32,
    tone: f32,
    id: f32,
    depth: f32,
}

impl Sheet {
    fn put(&mut self, x: usize, y: usize, a: f32, s: [f32; 3]) {
        let p = &mut self.px[y * W + x];
        for i in 0..3 {
            p[i] = p[i] * (1.0 - a) + s[i] * a;
        }
        p[3] = p[3] * (1.0 - a) + a;
    }

    /// Draw a strand inside the columns `x0..x1`.
    fn strand(&mut self, x0: usize, x1: usize, s: &Strand) {
        let (a, b) = (s.y[0].max(0.0), s.y[1]);
        for y in a as usize..(b as usize).min(H - 1) + 1 {
            let t = ((y as f32 + 0.5 - s.y[0]) / (s.y[1] - s.y[0])).clamp(0.0, 1.0);
            let cx = (s.x)(t);
            // (a leaning strand covers more of a row)
            let lean = ((s.x)((t + 0.01).min(1.0)) - (s.x)((t - 0.01).max(0.0))) / (0.02 * (s.y[1] - s.y[0]));
            let k = (1.0 + lean * lean).sqrt().min(4.0);
            let w = s.half * ((1.0 - t) / s.tip.max(1e-3)).clamp(0.0, 1.0).powf(0.7) * (0.35 + 0.65 * (t / s.root.max(1e-3)).clamp(0.0, 1.0));
            // (narrower than a texel: fainter instead)
            let (hw, dim) = if w < 0.5 { (0.5, w / 0.5) } else { (w, 1.0) };
            let hw = hw * k;
            let (l, r) = ((cx - hw - 1.0).floor().max(x0 as f32 + 1.0), (cx + hw + 1.0).ceil().min(x1 as f32 - 2.0));
            if l > r {
                continue;
            }
            for x in l as usize..=r as usize {
                let d = (x as f32 + 0.5 - cx).abs();
                let c = (hw + 0.5 - d).clamp(0.0, 1.0) * dim;
                if c > 0.003 {
                    // a hair is round: its middle catches the light
                    let round = 1.0 + 0.16 * (1.0 - 2.0 * (d / hw).min(1.0).powi(2));
                    self.put(x, y, c, [(s.tone * round).clamp(0.0, 1.0), s.id, s.depth]);
                }
            }
        }
    }
}

/// How a lock's strands lie.
struct Lock {
    n: usize,
    /// strands' half width in texels, least and most
    half: [f32; 2],
    /// small bundles the strands gather in, and how closely at the tip
    bundles: usize,
    gather: f32,
    /// waves along the length, and how far they swing (texels)
    waves: f32,
    swing: f32,
    /// how early strands may end (share of the length)
    short: f32,
    /// strands start within this share of the length
    late: f32,
    /// how far the strands spread over the ribbon: over about 0.64 the outermost lie on its rim, one over another
    spread: f32,
    /// how much lighter or darker one bundle is than the next
    streak: f32,
}

fn lock(s: &mut Sheet, x0: usize, wide: usize, y0: usize, tall: usize, seed: u64, l: &Lock) {
    let mut r = Rng::new(seed);
    let (w, h) = (wide as f32, tall as f32);
    let b: Vec<(f32, f32, f32, f32)> = (0..l.bundles).map(|k| ((k as f32 + 0.2 + 0.6 * r.f()) / l.bundles as f32, r.f() * 6.28, r.normal(0.06), r.f())).collect();
    let phase = r.f() * 6.28;
    for i in 0..l.n {
        let depth = i as f32 / l.n.max(2) as f32;
        // (evenly over the width, thinning towards the ribbon's edges so that no straight edge shows)
        let u = 0.5 + (r.f() + r.f() * 0.55 - 0.775) * l.spread;
        let near = b.iter().min_by(|p, q| (p.0 - u).abs().total_cmp(&(q.0 - u).abs())).copied().unwrap_or((0.5, 0.0, 0.0, 0.5));
        let edge = 1.0 - (2.0 * (u - 0.5).abs()).powi(4);
        let keep = l.gather * (0.6 + 0.8 * r.f());
        let (p1, p2, a1, a2, f1) = (r.f() * 6.28, r.f() * 6.28, r.normal(0.02), r.normal(0.012), 0.6 + r.f() * 0.9);
        let sw = l.swing * (0.75 + 0.5 * r.f());
        let ph = phase + near.1 * 0.35 + r.normal(0.35);
        let x = |t: f32| {
            let to = near.0 + near.2 * t;
            let base = u + (to - u) * (keep * t.powf(1.4)).min(0.92) + a1 * (f1 * 4.0 * t + p1).sin() + a2 * (f1 * 11.0 * t + p2).sin();
            let wave = sw * ((l.waves * 6.283 * t + ph).sin() - ph.sin() * (1.0 - t).powi(3)) * (t * 5.0).min(1.0);
            // (inside the ribbon's own width whatever it does)
            x0 as f32 + (0.04 + 0.92 * base.clamp(0.0, 1.0)) * w + wave
        };
        // (and later towards the ribbon's edges: the roots of a lock end in a point, or one that starts by itself at a
        // temple shows a cut end with two hard corners. Cropped hair has a root for every hair already)
        let point = if l.late < 0.5 { (0.032f32).max(l.late * 0.6) * (2.0 * (u - 0.5).abs()).min(1.0).powf(1.5) } else { 0.0 };
        let from = (l.late * r.f().powf(1.5) + point) * h;
        // (a lock runs out in a point: cut off square, the ends of long hair on a shoulder were strips of felt)
        let to = h * (1.0 - l.short * r.f().powf(1.6) - 0.25 * (1.0 - edge) * r.f() - 0.14 * (2.0 * (u - 0.5).abs()).min(1.0) * r.f().sqrt()).max(0.2);
        let tone = 0.5 * (0.62 + 0.42 * depth + r.normal(0.13) + (near.3 - 0.5) * l.streak);
        s.strand(
            x0,
            x0 + wide,
            &Strand {
                y: [y0 as f32 + from, y0 as f32 + to.max(from + 8.0) - 1.0],
                x: &x,
                half: l.half[0] + (l.half[1] - l.half[0]) * r.f(),
                tip: 0.25 + 0.35 * r.f(),
                root: if l.late > 0.0 { 0.06 } else { 0.0 },
                tone: tone.clamp(0.1, 0.95),
                id: r.f(),
                depth,
            },
        );
    }
}

/// Short hairs strewn over a tile, each `len` of it long, as many at a height v as `keep` says.
#[allow(clippy::too_many_arguments)]
fn scatter(s: &mut Sheet, x0: usize, y0: usize, tall: usize, seed: u64, n: usize, len: f32, half: [f32; 2], keep: impl Fn(f32) -> f32) {
    let mut r = Rng::new(seed);
    for i in 0..n {
        let (v, u) = (r.f(), r.f());
        let (l, lean, bow, a, b, id) = (len * (0.6 + 0.8 * r.f()), r.normal(0.10), r.normal(0.05), r.f(), r.normal(0.14), r.f());
        if a > keep(v) {
            continue;
        }
        let w = COL as f32;
        let from = v * (1.0 - l);
        let x = |t: f32| x0 as f32 + (3.0 + (w - 6.0) * u) + (lean * t + bow * (t * 3.14).sin()) * w * (l / 0.17).min(1.0);
        let y = [y0 as f32 + from * tall as f32, y0 as f32 + (from + l) * tall as f32];
        s.strand(x0, x0 + COL, &Strand { y, x: &x, half: half[0] + (half[1] - half[0]) * a.min(1.0), tip: 0.4, root: 0.1, tone: (0.5 * (0.8 + 0.2 * i as f32 / n as f32 + b)).clamp(0.1, 0.9), id, depth: 0.5 });
    }
}

/// Short hairs one over another, none starting or ending on a line.
fn nap_of(s: &mut Sheet, x0: usize, y0: usize, tall: usize, seed: u64, n: usize) {
    let mut r = Rng::new(seed);
    let (w, h) = (COL as f32, tall as f32);
    for _ in 0..n {
        // (as light and as high at its rim as in its middle: only the topmost hairs lie there, and the later ones being
        // lighter gave every patch a dark rim, so that a scalp of them had scales)
        let depth = 0.62 + 0.2 * r.f();
        let (u, len) = (r.f(), 0.26 + 0.20 * r.f());
        let from = r.f() * (1.0 - len);
        let (lean, bow, half, id) = (r.normal(0.09), r.normal(0.035), 0.75 + 0.55 * r.f(), r.f());
        // (thinning out over all of its outer half: where patches lie over one another no edge may show)
        let edge = 1.0 - (1.0 - (2.0 * (u - 0.5).abs()).powf(1.8)) * (1.0 - (2.0 * (from + len * 0.5 - 0.5).abs() / 0.8).min(1.0).powf(1.8));
        if r.f() < edge {
            continue;
        }
        let x = |t: f32| x0 as f32 + (0.06 + 0.88 * u) * w + (lean * t + bow * (t * 3.14).sin()) * w;
        let tone = (0.5 * (0.88 + r.normal(0.17))).clamp(0.1, 0.95);
        s.strand(x0, x0 + COL, &Strand { y: [y0 as f32 + from * h, y0 as f32 + (from + len) * h], x: &x, half, tip: 0.5, root: 0.15, tone, id, depth });
    }
}

/// Coiled hair: small loops thrown over a tile, thick in the middle and thin at the edges.
fn coils(s: &mut Sheet, x0: usize, y0: usize, size: usize, seed: u64, n: usize) {
    let mut r = Rng::new(seed);
    let c = size as f32 * 0.5;
    for i in 0..n {
        let depth = i as f32 / n as f32;
        let (a, far) = (r.f() * 6.283, r.f().powf(0.62) * 0.96);
        let (mut px, mut py) = (c + a.cos() * far * c, c + a.sin() * far * c);
        let (rad, tone, id) = (6.0 + 11.0 * r.f(), 0.5 * (0.6 + 0.45 * depth + r.normal(0.14)), r.f());
        let (mut th, turn, half) = (r.f() * 6.283, if r.f() < 0.5 { 1.0 } else { -1.0 }, 0.9 + 0.9 * r.f());
        let drift = r.f() * 6.283;
        let steps = 60 + (r.f() * 110.0) as usize;
        for k in 0..steps {
            th += turn / rad;
            px += th.cos() + drift.cos() * 0.28;
            py += th.sin() + drift.sin() * 0.28;
            let end = ((steps - k) as f32 / 12.0).min(1.0) * (k as f32 / 6.0).min(1.0);
            let hw = half * (0.4 + 0.6 * end);
            for y in (py - hw - 1.0) as i32..=(py + hw + 1.0) as i32 {
                for x in (px - hw - 1.0) as i32..=(px + hw + 1.0) as i32 {
                    if x < 2 || y < 2 || x as usize >= size - 2 || y as usize >= size - 2 {
                        continue;
                    }
                    let d = ((x as f32 + 0.5 - px).powi(2) + (y as f32 + 0.5 - py).powi(2)).sqrt();
                    let a = (hw + 0.5 - d).clamp(0.0, 1.0) * 0.8;
                    if a > 0.01 {
                        s.put(x0 + x as usize, y0 + y as usize, a, [tone.clamp(0.1, 0.95), id, depth]);
                    }
                }
            }
        }
    }
}

/// The atlas, as pack.rs hands it to the texture library.
pub fn atlas() -> image::RgbaImage {
    let mut s = Sheet { px: vec![[0.0; 4]; W * H] };
    let q = H / 4;
    // (the hairs of a ribbon do not all start at once: a straight row of roots would show as the ribbon's cut end)
    for k in 0..4 {
        lock(&mut s, k * COL, COL, 0, H, 11 + k as u64, &Lock { n: 240, half: [0.8, 1.5], bundles: 9, gather: 0.24, waves: 0.0, swing: 0.0, short: 0.52, late: 0.11, spread: 0.70, streak: 0.55 });
    }
    for k in 0..3 {
        lock(&mut s, (4 + k) * COL, COL, 0, H, 31 + k as u64, &Lock { n: 105, half: [0.7, 1.3], bundles: 8, gather: 0.35, waves: 0.0, swing: 0.0, short: 0.5, late: 0.13, spread: 0.70, streak: 0.50 });
    }
    for k in 0..2 {
        lock(&mut s, 7 * COL, COL, k * H / 2, H / 2, 41 + k as u64, &Lock { n: 11, half: [0.8, 1.2], bundles: 5, gather: 0.3, waves: 0.6, swing: 4.0, short: 0.7, late: 0.1, spread: 1.16, streak: 0.24 });
    }
    for k in 0..2 {
        lock(&mut s, (9 + k) * COL, COL, 0, H, 51 + k as u64, &Lock { n: 125, half: [0.8, 1.5], bundles: 7, gather: 0.42, waves: 3.5, swing: 9.0, short: 0.5, late: 0.16, spread: 0.84, streak: 0.62 });
    }
    lock(&mut s, 11 * COL, COL, 0, H, 61, &Lock { n: 14, half: [0.8, 1.2], bundles: 5, gather: 0.3, waves: 4.0, swing: 11.0, short: 0.6, late: 0.1, spread: 1.16, streak: 0.24 });
    // cropped hair: each hair with its own root, so that a small card is a patch of them
    for k in 0..4 {
        // (the last two for the hairline, whose hairs are the finest: thick ones there are a row of spikes)
        let half = [[0.8, 1.3], [0.8, 1.3], [0.25, 0.48], [0.20, 0.42]][k];
        lock(&mut s, 12 * COL, COL, k * q, q, 71 + k as u64, &Lock { n: [30, 25, 70, 45][k], half, bundles: 9, gather: if k < 2 { 0.10 } else { 0.03 }, waves: 0.0, swing: 0.0, short: 0.85, late: 0.75, spread: 1.16, streak: 0.24 });
    }
    for y in 0..2 * q {
        // (an even shade, no strands: the scalp's triangles spread a few texels over centimetres, and any strand here
        // becomes a line drawn round the hairline; the strands that show there are the ribbons over it. Solid from
        // seven eighths on: nothing shines through the hair of the crown)
        let k = (y as f32 / (2.0 * q as f32) / 0.875).clamp(0.0, 1.0).powf(1.5);
        for x in 8 * COL + 1..9 * COL - 1 {
            let p = &mut s.px[y * W + x];
            // (no depth: that marks what is no strand but the shade between them, and takes grey as a mixture. The
            // premultiplied, as everything here)
            *p = [0.40 * k, 0.5 * k, 0.0, k];
        }
    }
    for k in 0..2 {
        scatter(&mut s, 8 * COL, (2 + k) * q, q, 85 + k as u64, 30, 0.10, [0.55, 0.95], |_| 1.0);
    }
    nap_of(&mut s, 13 * COL, 0, q, 81, 900);
    lock(&mut s, 13 * COL, COL, q, q, 82, &Lock { n: 24, half: [1.1, 1.9], bundles: 8, gather: 0.12, waves: 1.1, swing: 3.5, short: 0.6, late: 0.6, spread: 1.16, streak: 0.24 });
    lock(&mut s, 13 * COL, COL, 2 * q, q, 83, &Lock { n: 7, half: [2.6, 3.6], bundles: 3, gather: 0.75, waves: 0.0, swing: 0.0, short: 0.3, late: 0.0, spread: 1.16, streak: 0.24 });
    lock(&mut s, 13 * COL, COL, 3 * q, q / 2, 84, &Lock { n: 9, half: [0.75, 1.35], bundles: 6, gather: 0.15, waves: 0.0, swing: 0.0, short: 0.45, late: 0.4, spread: 1.16, streak: 0.24 });
    // (four to a ribbon, as thick as brow hairs are: nine fine ones ran together into a smudge)
    lock(&mut s, 13 * COL, COL, 3 * q + q / 2, q / 2, 86, &Lock { n: 4, half: [2.6, 4.2], bundles: 4, gather: 0.0, waves: 0.0, swing: 0.0, short: 0.35, late: 0.3, spread: 1.16, streak: 0.24 });
    for k in 0..4 {
        coils(&mut s, 14 * COL, k * q, q, 91 + k as u64, [290, 260, 160, 75][k]);
    }
    image::RgbaImage::from_fn(W as u32, H as u32, |x, y| {
        let p = s.px[y as usize * W + x as usize];
        // (clear texels keep a strand's middle values: the smaller copies of the picture blend them in)
        let a = p[3];
        let c = [0.45, 0.5, 0.4];
        let v = [0, 1, 2].map(|i| if a > 0.01 { p[i] / a } else { c[i] });
        // hair is darker at the root than where the sun has been at it for months
        let (col, t) = (x as usize / COL, y as f32 / H as f32);
        let root = if col < 7 || (9..12).contains(&col) { 0.66 + 0.34 * (t / 0.38).min(1.0) } else { 1.0 };
        let v = [v[0] * root, v[1], v[2]];
        // (the texture library reads colour pictures as sRGB)
        let e = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8;
        image::Rgba([e(v[0]), e(v[1]), e(v[2]), (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8])
    })
}
