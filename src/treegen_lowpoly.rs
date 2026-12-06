//! Meshes of the low-poly art style (`style lowpoly`).
//!
//! Every archetype gets a second, purpose-built set of meshes, one per LOD slot, that the renderer
//! draws instead of the photoreal ones while the style is on (see `Renderer::args_template_lp`).
//! They are made of a few dozen to a few hundred flat-shaded triangles in plain vertex colours:
//! no textures, no cut-outs. Trees are derived from the same skeleton as the photoreal mesh, so a
//! species keeps its trunk, its height and the outline of its crown: broadleaf crowns become a
//! handful of faceted lumps placed where the foliage really is, conifers a stack of cones fitted
//! to the crown's profile, palms a fan of folded blades along the real fronds.
//!
//! Material: `MAT_CAP` (plain vertex colour) with texture layer `LP_SOLID` or `LP_LEAF`; veg.wgsl
//! gives both the open sky and the second one the per-tree foliage tint.

use super::*;

/// `MAT_CAP` layer of low-poly wood, rock and other solids.
pub const LP_SOLID: u32 = 2;
/// `MAT_CAP` layer of low-poly foliage (takes the per-tree leaf tint in veg.wgsl).
pub const LP_LEAF: u32 = 3;
/// `MAT_CAP` layer of low-poly stones (take the hue of the country they lie in, in veg.wgsl).
pub const LP_STONE: u32 = 4;

struct Lp {
    m: Mesh,
    lod: u32,
    /// height at which the wind weight reaches `wind`
    top: f32,
    wind: f32,
    rng: Rng,
}

const ICO_F: [[usize; 3]; 20] = [
    [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
    [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
];

fn ico_verts() -> Vec<Vec3> {
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    [(-1., t, 0.), (1., t, 0.), (-1., -t, 0.), (1., -t, 0.), (0., -1., t), (0., 1., t), (0., -1., -t), (0., 1., -t), (t, 0., -1.), (t, 0., 1.), (-t, 0., -1.), (-t, 0., 1.)]
        .iter()
        .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
        .collect()
}

/// Unit sphere as triangles: 0 = octahedron (8), 1 = icosahedron (20), 2 = subdivided icosahedron (80).
fn sphere(kind: u32) -> (Vec<Vec3>, Vec<[usize; 3]>) {
    if kind == 0 {
        let v = vec![Vec3::Y, Vec3::X, Vec3::Z, -Vec3::X, -Vec3::Z, -Vec3::Y];
        let f = vec![[0, 1, 2], [0, 2, 3], [0, 3, 4], [0, 4, 1], [5, 2, 1], [5, 3, 2], [5, 4, 3], [5, 1, 4]];
        return (v, f);
    }
    let mut v = ico_verts();
    let mut f: Vec<[usize; 3]> = ICO_F.to_vec();
    if kind >= 2 {
        let mut mid = std::collections::HashMap::new();
        let mut out = vec![];
        for t in &f {
            let mut m = [0usize; 3];
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                let key = (a.min(b), a.max(b));
                m[k] = *mid.entry(key).or_insert_with(|| {
                    v.push(((v[a] + v[b]) * 0.5).normalize());
                    v.len() - 1
                });
            }
            out.extend_from_slice(&[[t[0], m[0], m[2]], [t[1], m[1], m[0]], [t[2], m[2], m[1]], [m[0], m[1], m[2]]]);
        }
        f = out;
    }
    (v, f)
}

impl Lp {
    fn new(lod: u32, seed: u64, top: f32, wind: f32) -> Lp {
        Lp { m: Mesh::default(), lod, top: top.max(0.05), wind, rng: Rng::new(seed ^ 0x10_90_17) }
    }

    /// One flat triangle; its normal points away from `inside`.
    fn tri(&mut self, a: Vec3, b: Vec3, c: Vec3, col: Vec3, layer: u32, inside: Vec3) {
        let mut n = (b - a).cross(c - a);
        if n.length_squared() < 1e-12 {
            return;
        }
        n = n.normalize();
        if n.dot((a + b + c) / 3.0 - inside) < 0.0 {
            n = -n;
        }
        for p in [a, b, c] {
            let h = (p.y / self.top).clamp(0.0, 1.0);
            let i = self.m.vert_ex(p, n, col, self.wind * h * h, [0.0, 0.0], MAT_CAP, 1.0, self.lod, layer);
            self.m.indices.push(i);
        }
    }

    /// A slightly different tone for every facet, so that neighbouring faces separate even in flat light.
    fn tone(&self, col: Vec3, k: f32) -> Vec3 {
        col * (1.0 + k * (self.rng.next() * 2.0 - 1.0))
    }

    /// A faceted tube along `pts` (position, radius). `caps`: colours of the end faces.
    fn tube(&mut self, pts: &[(Vec3, f32)], sides: usize, col: Vec3, layer: u32, caps: [Option<Vec3>; 2]) {
        if pts.len() < 2 {
            return;
        }
        let axis = (pts[pts.len() - 1].0 - pts[0].0).normalize_or_zero();
        let r0 = if axis.x.abs() < 0.7 { Vec3::X } else { Vec3::Z };
        let phase = self.rng.range(0.0, 6.28);
        let ring = |i: usize| -> Vec<Vec3> {
            let d = (pts[(i + 1).min(pts.len() - 1)].0 - pts[i.saturating_sub(1)].0).normalize_or_zero();
            let a = (r0 - d * r0.dot(d)).normalize_or_zero();
            let b = d.cross(a);
            (0..sides)
                .map(|s| {
                    let an = phase + s as f32 / sides as f32 * std::f32::consts::TAU;
                    pts[i].0 + (a * an.cos() + b * an.sin()) * pts[i].1
                })
                .collect()
        };
        let mut prev = ring(0);
        if let Some(c) = caps[0] {
            for s in 0..sides {
                self.tri(pts[0].0, prev[s], prev[(s + 1) % sides], c, layer, pts[1].0);
            }
        }
        for i in 1..pts.len() {
            let cur = ring(i);
            let mid = (pts[i - 1].0 + pts[i].0) * 0.5;
            for s in 0..sides {
                let t = (s + 1) % sides;
                let c = self.tone(col, 0.07);
                self.tri(prev[s], prev[t], cur[t], c, layer, mid);
                self.tri(prev[s], cur[t], cur[s], c, layer, mid);
            }
            prev = cur;
        }
        if let Some(c) = caps[1] {
            let e = pts[pts.len() - 1].0;
            for s in 0..sides {
                self.tri(e, prev[s], prev[(s + 1) % sides], c, layer, pts[pts.len() - 2].0);
            }
        }
    }

    /// A faceted lump: a jittered sphere of the given radii. Foliage lumps are flatter below and
    /// darker on their underside.
    fn blob(&mut self, c: Vec3, rad: Vec3, kind: u32, jitter: f32, col: Vec3, layer: u32) {
        let (v, f) = sphere(kind);
        let q = Quat::from_rotation_y(self.rng.range(0.0, 6.28)) * Quat::from_rotation_x(self.rng.range(-0.5, 0.5));
        let leafy = layer == LP_LEAF;
        let p: Vec<Vec3> = v
            .iter()
            .map(|&d| {
                let mut d = q * d * (1.0 + jitter * (self.rng.next() * 2.0 - 1.0));
                if leafy && d.y < 0.0 {
                    d.y *= 0.72;
                }
                c + d * rad
            })
            .collect();
        for t in &f {
            let n = (p[t[1]] - p[t[0]]).cross(p[t[2]] - p[t[0]]).normalize_or_zero();
            let n = if n.dot((p[t[0]] + p[t[1]] + p[t[2]]) / 3.0 - c) < 0.0 { -n } else { n };
            let mut k = self.tone(col, 0.07);
            if leafy {
                k *= 0.80 + 0.20 * (n.y * 1.6 + 0.6).clamp(0.0, 1.0);
            }
            self.tri(p[t[0]], p[t[1]], p[t[2]], k, layer, c);
        }
    }

    /// A crown as one "gem": a point above, a ring low down, a shallow point below (2 * sides triangles).
    fn gem(&mut self, c: Vec3, rad: Vec3, sides: usize, col: Vec3, layer: u32) {
        let ph = self.rng.range(0.0, 6.28);
        let ring: Vec<Vec3> = (0..sides)
            .map(|s| {
                let a = ph + s as f32 / sides as f32 * std::f32::consts::TAU;
                c + Vec3::new(a.cos() * rad.x, -0.22 * rad.y, a.sin() * rad.z) * self.rng.range(0.9, 1.08)
            })
            .collect();
        let (top, bot) = (c + Vec3::Y * rad.y, c - Vec3::Y * rad.y * 0.75);
        for s in 0..sides {
            let t = (s + 1) % sides;
            let k = self.tone(col, 0.08);
            self.tri(ring[s], ring[t], top, k, layer, c);
            self.tri(ring[t], ring[s], bot, k * 0.8, layer, c);
        }
    }

    /// A cone with a ragged skirt: the rim alternates up and down by `droop`.
    #[allow(clippy::too_many_arguments)]
    fn cone(&mut self, base: Vec3, r: f32, apex: Vec3, sides: usize, droop: f32, col: Vec3, layer: u32, floor: bool) {
        let ph = self.rng.range(0.0, 6.28);
        let ring: Vec<Vec3> = (0..sides)
            .map(|s| {
                let a = ph + s as f32 / sides as f32 * std::f32::consts::TAU;
                let rr = r * self.rng.range(0.88, 1.08);
                base + Vec3::new(a.cos() * rr, if s % 2 == 0 { -droop } else { droop * 0.4 }, a.sin() * rr)
            })
            .collect();
        let inside = base.lerp(apex, 0.3);
        let under = base.lerp(apex, 0.12);
        for s in 0..sides {
            let t = (s + 1) % sides;
            let k = self.tone(col, 0.08);
            self.tri(ring[s], ring[t], apex, k, layer, inside);
            if floor {
                self.tri(ring[t], ring[s], under, col * 0.62, layer, inside);
            }
        }
    }

    /// A folded blade along a midrib: wide near the base, a point at the tip.
    fn frond(&mut self, pts: &[Vec3], side: Vec3, width: f32, fold: f32, col: Vec3) {
        let n = pts.len();
        if n < 2 {
            return;
        }
        let (cf, sf) = (fold.cos(), fold.sin());
        let st: Vec<(Vec3, Vec3, Vec3)> = (0..n)
            .map(|i| {
                let t = i as f32 / (n - 1) as f32;
                let w = width * 0.5 * if i == n - 1 { 0.0 } else { 0.45 + 0.55 * (t * 2.2).min(1.0) } * (1.0 - 0.5 * t * t);
                (pts[i], pts[i] - side * w * cf - Vec3::Y * w * sf, pts[i] + side * w * cf - Vec3::Y * w * sf)
            })
            .collect();
        for i in 1..n {
            let (a, b) = (st[i - 1], st[i]);
            let below = (a.0 + b.0) * 0.5 - Vec3::Y * width.max(0.05);
            let k = self.tone(col, 0.08);
            self.tri(a.0, a.1, b.1, k, LP_LEAF, below);
            self.tri(a.0, b.1, b.0, k, LP_LEAF, below);
            let k = self.tone(col * 0.86, 0.08);
            self.tri(a.0, b.2, a.2, k, LP_LEAF, below);
            self.tri(a.0, b.0, b.2, k, LP_LEAF, below);
        }
    }

    /// A fan blade: a pleated half-disc opening along `along`.
    fn fan(&mut self, base: Vec3, along: Vec3, side: Vec3, len: f32, col: Vec3, ribs: usize) {
        let nrm = along.cross(side).normalize_or_zero();
        let rim: Vec<Vec3> = (0..=ribs)
            .map(|i| {
                let a = (i as f32 / ribs as f32 - 0.5) * 2.5;
                base + (along * a.cos() + side * a.sin()) * len + nrm * len * if i % 2 == 0 { 0.10 } else { -0.10 }
            })
            .collect();
        for i in 0..ribs {
            let k = self.tone(col, 0.10);
            self.tri(base, rim[i], rim[i + 1], k, LP_LEAF, base - nrm);
        }
    }

    /// A rosette of sword leaves: `n` thin spikes pointing away from `c` around `axis`.
    fn spikes(&mut self, c: Vec3, axis: Vec3, r: f32, n: usize, col: Vec3) {
        for k in 0..n {
            let t = (k as f32 + 0.5) / n as f32;
            let el = 1.45 - 2.3 * t; // from along the axis to hanging back
            let d = (axis * el.sin() + perp_to(axis, k as f32 * 2.39996) * el.cos()).normalize();
            let s1 = perp_to(d, 0.0) * r * 0.10;
            let s2 = d.cross(s1.normalize_or_zero()) * r * 0.10;
            let b = c + d * r * 0.08;
            let tip = c + d * r * self.rng.range(0.85, 1.1);
            let k = self.tone(if el < -0.3 { col * Vec3::new(1.5, 1.1, 0.7) } else { col }, 0.08);
            self.tri(b + s1, b - s1 * 0.5 + s2, tip, k, LP_LEAF, c);
            self.tri(b - s1 * 0.5 + s2, b - s1 * 0.5 - s2, tip, k * 0.85, LP_LEAF, c);
            self.tri(b - s1 * 0.5 - s2, b + s1, tip, k * 0.92, LP_LEAF, c);
        }
    }
}

// ------------------------------------------------------------------ colours

fn leaf_col(sp: &Species) -> Vec3 {
    let c = match sp.leaf {
        LEAF_OAK => [0.075, 0.170, 0.035],
        LEAF_BIRCH => [0.150, 0.250, 0.045],
        LEAF_BEECH => [0.085, 0.200, 0.045],
        LEAF_MAPLE => [0.120, 0.190, 0.035],
        LEAF_PINE => [0.045, 0.115, 0.050],
        LEAF_SPRUCE => [0.030, 0.085, 0.042],
        LEAF_FIR => [0.034, 0.100, 0.055],
        LEAF_LARCH => [0.125, 0.210, 0.050],
        LEAF_FERN => [0.070, 0.190, 0.040],
        LEAF_GRASS => [0.130, 0.230, 0.050],
        LEAF_HERB => [0.080, 0.190, 0.050],
        LEAF_PALM => [0.080, 0.190, 0.040],
        LEAF_FAN => [0.090, 0.185, 0.055],
        LEAF_ACACIA => [0.110, 0.180, 0.040],
        LEAF_BAMBOO => [0.120, 0.230, 0.050],
        LEAF_HEATHER => [0.150, 0.105, 0.120],
        LEAF_WILLOW => [0.135, 0.220, 0.050],
        LEAF_YUCCA => [0.095, 0.170, 0.085],
        LEAF_BANANA => [0.100, 0.240, 0.040],
        _ => [0.080, 0.180, 0.040],
    };
    let k = match sp.name {
        "mahogany" => 0.78,
        "kapok" => 0.90,
        "fig" => 0.84,
        "baobab" => 1.10,
        "oak2" | "birch2" | "pine2" | "spruce2" => 0.92,
        _ => 1.0,
    };
    Vec3::from(c) * Vec3::from(sp.tint) * k
}

fn bark_col(sp: &Species) -> Vec3 {
    Vec3::from(match sp.bark {
        SURF_BIRCH => [0.50, 0.49, 0.45],
        SURF_BEECH => [0.17, 0.165, 0.15],
        SURF_MAPLE => [0.17, 0.13, 0.09],
        SURF_PINE => [0.21, 0.115, 0.065],
        SURF_SPRUCE => [0.13, 0.09, 0.065],
        SURF_DEAD => [0.27, 0.25, 0.21],
        SURF_PALM => [0.23, 0.17, 0.11],
        SURF_CACTUS => [0.075, 0.185, 0.070],
        SURF_BAMBOO => [0.22, 0.30, 0.08],
        SURF_BAOBAB => [0.30, 0.24, 0.21],
        SURF_KAPOK => [0.24, 0.24, 0.19],
        SURF_FIG => [0.24, 0.23, 0.20],
        _ => [0.145, 0.095, 0.058],
    })
}

const ROCK: Vec3 = Vec3::new(0.25, 0.245, 0.23);
const DRY_ROCK: Vec3 = Vec3::new(0.36, 0.31, 0.25);
const CUT_WOOD: Vec3 = Vec3::new(0.50, 0.37, 0.20);

// ------------------------------------------------------------------ trees

/// `n` evenly spaced stations of a skeleton path.
fn stations(pts: &[(Vec3, f32)], n: usize) -> Vec<(Vec3, f32)> {
    (0..n).map(|i| { let (p, r, _) = sample_path(pts, i as f32 / (n - 1) as f32); (p, r) }).collect()
}

/// Where the trunk is at height `y`.
fn axis_at(trunk: Option<&Br>, y: f32) -> Vec3 {
    let Some(t) = trunk else { return Vec3::new(0.0, y, 0.0) };
    let p = &t.pts;
    for i in 1..p.len() {
        if p[i].0.y >= y && p[i].0.y > p[i - 1].0.y {
            let k = ((y - p[i - 1].0.y) / (p[i].0.y - p[i - 1].0.y)).clamp(0.0, 1.0);
            return p[i - 1].0.lerp(p[i].0, k);
        }
    }
    let e = p[p.len() - 1].0;
    Vec3::new(e.x, y, e.z)
}

struct Lump {
    c: Vec3,
    rad: Vec3,
}

/// Group the foliage into `n` lumps (k-means from farthest-point seeds, deterministic).
fn lumps(fol: &[(Vec3, f32)], n: usize) -> Vec<Lump> {
    if fol.is_empty() {
        return vec![];
    }
    let n = n.min(fol.len()).max(1);
    let mean = fol.iter().map(|f| f.0).sum::<Vec3>() / fol.len() as f32;
    let mut cs: Vec<Vec3> = vec![];
    // the first seed is the highest point: crowns are read from their top
    cs.push(if n == 1 { mean } else { fol.iter().map(|f| f.0).fold(fol[0].0, |a, b| if b.y > a.y { b } else { a }) });
    while cs.len() < n {
        let far = fol.iter().map(|f| f.0).fold((fol[0].0, -1.0f32), |best, p| {
            let d = cs.iter().map(|c| c.distance_squared(p)).fold(f32::MAX, f32::min);
            if d > best.1 { (p, d) } else { best }
        });
        cs.push(far.0);
    }
    let mut own = vec![0usize; fol.len()];
    for _ in 0..10 {
        for (i, f) in fol.iter().enumerate() {
            own[i] = (0..cs.len()).min_by(|&a, &b| cs[a].distance_squared(f.0).partial_cmp(&cs[b].distance_squared(f.0)).unwrap()).unwrap();
        }
        for (k, c) in cs.iter_mut().enumerate() {
            let (s, m) = fol.iter().zip(&own).filter(|(_, o)| **o == k).fold((Vec3::ZERO, 0.0f32), |a, (f, _)| (a.0 + f.0, a.1 + 1.0));
            if m > 0.0 {
                *c = s / m;
            }
        }
    }
    let size = fol.iter().map(|f| f.1).sum::<f32>() / fol.len() as f32;
    let spread = (fol.iter().map(|f| (f.0 - mean).length_squared()).sum::<f32>() / fol.len() as f32).sqrt();
    cs.iter()
        .enumerate()
        .filter_map(|(k, &c)| {
            let (v, m) = fol.iter().zip(&own).filter(|(_, o)| **o == k).fold((Vec3::ZERO, 0.0f32), |a, (f, _)| (a.0 + (f.0 - c) * (f.0 - c), a.1 + 1.0));
            if m < 1.0 {
                return None;
            }
            let sd = Vec3::new((v.x / m).sqrt(), (v.y / m).sqrt(), (v.z / m).sqrt());
            let h = (sd.x + sd.z) * 0.5;
            // round in plan, never thinner than a fifth of the crown, never a pancake
            let floor = spread * 0.22 + size * 0.2;
            let rh = (h * 1.85 + size * 0.35).max(floor);
            Some(Lump { c, rad: Vec3::new(rh, (sd.y * 1.85 + size * 0.35).max(floor).max(rh * 0.45), rh) })
        })
        .collect()
}

/// How many lumps a crown is made of at full detail.
fn lump_count(sp: &Species) -> usize {
    match sp.name {
        "oak" | "oak2" | "beech" | "mahogany" | "kapok" | "baobab" | "willow" => 6,
        "fig" => 7,
        "birch" | "birch2" | "maple" => 5,
        "pine" | "pine2" | "scots_pine" | "acacia" | "mangrove" => 4,
        "bamboo" => 7,
        "bush" => 2,
        "sapling" => 2,
        _ => 2,
    }
}

/// The wood of a skeleton as faceted tubes: the trunk(s), and at full detail the main limbs.
fn wood(b: &mut Lp, sp: &Species, sk: &Skel, limbs: usize, col: Vec3, min_r: f32) {
    let lod = b.lod;
    let sides = [6, 6, 4, 3][lod as usize];
    let segs = [5, 5, 3, 2][lod as usize];
    for br in sk.brs.iter().filter(|b| b.level == 0) {
        let mut pts = stations(&br.pts, segs);
        for p in pts.iter_mut() {
            p.1 = (p.1 * 1.08).max(min_r);
        }
        // a root flare: the foot is the widest ring
        pts[0].1 *= 1.0 + 0.55 * br.flare;
        if lod < 2 && br.flare > 0.0 {
            let (p, r, _) = sample_path(&br.pts, 0.07);
            pts.insert(1, (p, (r * 1.08).max(min_r) * (1.0 + 0.12 * br.flare)));
        }
        b.tube(&pts, sides, col, LP_SOLID, [None, Some(col * 0.9)]);
        // plank buttresses: a few triangular fins
        if sp.plank > 0.0 && lod < 2 {
            let r = sp.trunk_radius;
            for k in 0..4 {
                let a = k as f32 * 1.571 + 0.4 + b.rng.range(-0.25, 0.25);
                let hz = Vec3::new(a.cos(), 0.0, a.sin());
                let sd = Vec3::new(-hz.z, 0.0, hz.x) * r * 0.18;
                let foot = hz * r * (1.0 + sp.plank * 0.85) - Vec3::Y * 0.3;
                let up = hz * r * 0.7 + Vec3::Y * r * sp.plank * 2.2;
                let c = b.tone(col, 0.08);
                b.tri(foot, up, sd - Vec3::Y * 0.3, c, LP_SOLID, -sd);
                b.tri(foot, up, -sd - Vec3::Y * 0.3, c * 0.88, LP_SOLID, sd);
            }
        }
    }
    if lod >= 2 || limbs == 0 {
        return;
    }
    let mut ls: Vec<&Br> = sk.brs.iter().filter(|b| b.level == 1 && b.pts.len() >= 2).collect();
    ls.sort_by(|a, b| (b.pts[0].1).partial_cmp(&a.pts[0].1).unwrap());
    for br in ls.into_iter().take(limbs) {
        let mut pts = stations(&br.pts, 3);
        for p in pts.iter_mut() {
            p.1 = (p.1 * 1.1).max(min_r * 0.8);
        }
        b.tube(&pts, 5, col * 0.94, LP_SOLID, [None, Some(col * 0.85)]);
    }
}

/// The living foliage of a skeleton: the middle of every green card and frond, with its size.
fn foliage(sk: &Skel) -> Vec<(Vec3, f32)> {
    let mut v: Vec<(Vec3, f32)> = sk.cards.iter().filter(|c| c.tint >= 0.0).map(|c| (c.base + c.along * c.len * 0.5, c.len)).collect();
    for f in &sk.fronds {
        v.push((f.pts[f.pts.len() / 2], f.width));
        v.push((f.pts[f.pts.len() - 1], f.width));
    }
    v
}

fn tree(sp: &Species, sk: &Skel, lod: u32, top: f32) -> Mesh {
    let stiff = matches!(sp.form, Form::Cactus | Form::Pads | Form::Snag | Form::Barrel);
    let mut b = Lp::new(lod, sp.seed, top, if stiff { 0.0 } else if sp.form == Form::Bush { 0.25 } else { 0.4 });
    let (leaf, bark) = (leaf_col(sp), bark_col(sp));
    let fol = foliage(sk);
    let trunk = sk.brs.iter().find(|b| b.level == 0);
    let stacked = matches!(sp.form, Form::Conifer | Form::Whorled) && sp.crown_start < 0.4;
    match sp.form {
        _ if stacked => {
            wood(&mut b, sp, sk, 0, bark, 0.04);
            if fol.is_empty() {
                return b.m;
            }
            // tiers of cones fitted to the crown's profile
            let mut ys: Vec<f32> = fol.iter().map(|f| f.0.y).collect();
            ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let y0 = ys[(ys.len() as f32 * 0.03) as usize];
            let n = [4usize, 4, 2, 1][lod as usize];
            let sides = [7usize, 7, 5, 5][lod as usize];
            let dy = (top - y0) / (n as f32 + 0.35);
            let mut last_r = f32::MAX;
            for i in 0..n {
                let yb = y0 + dy * i as f32;
                let mut rs: Vec<f32> = fol.iter().filter(|f| f.0.y >= yb - dy * 0.15 && f.0.y < yb + dy * 0.9).map(|f| { let a = axis_at(trunk, f.0.y); ((f.0.x - a.x).powi(2) + (f.0.z - a.z).powi(2)).sqrt() + f.1 * 0.45 }).collect();
                rs.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let mut r = if rs.is_empty() { last_r.min(top * 0.2) * 0.8 } else { rs[((rs.len() - 1) as f32 * 0.9) as usize] };
                r = r.min(last_r * 0.92).max(top * 0.035);
                last_r = r;
                let apex_y = if i + 1 == n { top } else { yb + dy * 1.75 };
                let droop = if lod < 2 { r * 0.16 * (1.0 + sp.droop) } else { 0.0 };
                let k = b.tone(leaf * (0.90 + 0.10 * i as f32 / n as f32), 0.04);
                b.cone(axis_at(trunk, yb), r, axis_at(trunk, apex_y), sides, droop, k, LP_LEAF, lod < 2);
            }
        }
        Form::Palm => {
            wood(&mut b, sp, sk, 0, bark, 0.07);
            let fan = sp.leaf == LEAF_FAN;
            let want = [9usize, 9, 6, 4][lod as usize];
            if fan {
                let live: Vec<&LeafCard> = sk.cards.iter().filter(|c| c.tint >= 0.0).collect();
                let step = (live.len() as f32 / want as f32).max(1.0);
                let stalks: Vec<&Br> = sk.brs.iter().filter(|b| b.level == 2).collect();
                for k in 0..want.min(live.len()) {
                    let i = (k as f32 * step) as usize;
                    let c = live[i];
                    if lod < 2 && let Some(s) = stalks.get(i) {
                        b.tube(&[(s.pts[0].0, 0.035), (s.pts[s.pts.len() - 1].0, 0.025)], 3, leaf * 0.8, LP_LEAF, [None, None]);
                    }
                    b.fan(c.base, c.along, c.side, c.len * 1.15, leaf, if lod < 2 { 5 } else { 3 });
                }
                // the skirt of dead blades under the crown
                if lod < 3 {
                    let dead: Vec<&LeafCard> = sk.cards.iter().filter(|c| c.tint < 0.0).collect();
                    for c in dead.iter().step_by(3) {
                        b.fan(c.base, c.along, c.side, c.len, Vec3::new(0.26, 0.19, 0.10), 3);
                    }
                }
            } else {
                let step = (sk.fronds.len() as f32 / want as f32).max(1.0);
                for k in 0..want.min(sk.fronds.len()) {
                    let f = &sk.fronds[(k as f32 * step) as usize];
                    let n = [4usize, 4, 3, 2][lod as usize];
                    let pts: Vec<Vec3> = (0..n).map(|i| { let t = i as f32 / (n - 1) as f32 * (f.pts.len() - 1) as f32; let j = (t as usize).min(f.pts.len() - 2); f.pts[j].lerp(f.pts[j + 1], t - j as f32) }).collect();
                    // fewer fronds than the real crown: each one broader
                    let w = (f.width * 1.7).max((pts[n - 1] - pts[0]).length() * 0.22);
                    b.frond(&pts, f.side, w, 0.45, leaf * f.tint.min(Vec3::splat(1.25)) / Vec3::from(sp.tint).max(Vec3::splat(0.5)));
                }
            }
        }
        Form::Cactus | Form::Barrel => {
            let sides = [6usize, 6, 5, 4][lod as usize];
            for (i, rb) in sk.ribbed.iter().enumerate() {
                if lod == 3 && i > 0 && sp.form == Form::Cactus {
                    break;
                }
                // the stem as the skeleton has it up to its dome, which becomes one blunt cap
                let body = rb.pts.len().saturating_sub(4).max(2);
                let n = if sp.form == Form::Barrel { 3 } else if i == 0 { [4, 4, 3, 2][lod as usize] } else { [5, 5, 3, 2][lod as usize] };
                let mut pts = stations(&rb.pts[..body], n);
                if sp.form == Form::Cactus {
                    // a saguaro reads by its fat columns
                    for p in pts.iter_mut() { p.1 *= 1.45; }
                }
                let (e, er) = pts[pts.len() - 1];
                let d = (e - pts[pts.len() - 2].0).normalize_or_zero();
                pts.push((e + d * er * 0.55, er * 0.55));
                b.tube(&pts, sides, bark, LP_SOLID, [None, Some(bark * 1.12)]);
            }
        }
        Form::Pads => {
            let mut ps: Vec<&Pad> = sk.pads.iter().collect();
            ps.sort_by(|a, b| (b.w * b.h).partial_cmp(&(a.w * a.h)).unwrap());
            let want = [16usize, 16, 7, 3][lod as usize];
            for p in ps.into_iter().take(want) {
                // a pad is a flat hexagonal slab standing on its base
                let side = p.up.cross(p.nrm).normalize_or_zero();
                let c = p.base + p.up * p.h * 0.5;
                let th = p.nrm * p.thick * 1.6;
                let rim: Vec<Vec3> = (0..6).map(|k| { let a = k as f32 * 1.0472 + 0.5236; c + side * a.cos() * p.w * 0.56 + p.up * a.sin() * p.h * 0.56 }).collect();
                let col = b.tone(bark * (0.9 + 0.25 * p.tint), 0.05);
                for k in 0..6 {
                    let t = (k + 1) % 6;
                    b.tri(c + th, rim[k], rim[t], col, LP_SOLID, c);
                    b.tri(c - th, rim[t], rim[k], col * 0.86, LP_SOLID, c);
                }
            }
        }
        Form::Rosette => {
            wood(&mut b, sp, sk, 7, bark, 0.05);
            // one rosette at the end of every last arm
            let ends = (sk.cards.len() / 8).clamp(1, 8);
            let ls = lumps(&fol, if lod == 3 { 1 } else { ends });
            for l in &ls {
                let a = axis_at(trunk, l.c.y);
                let ax = (Vec3::Y + (l.c - a) * 0.25).normalize();
                let r = sp.card * 0.78;
                if lod >= 2 {
                    b.gem(l.c, if lod == 3 { l.rad.max(Vec3::splat(r)) } else { Vec3::splat(r) }, 5, leaf, LP_LEAF);
                } else {
                    b.spikes(l.c - ax * r * 0.25, ax, r, 9, leaf);
                }
            }
        }
        Form::Snag => {
            wood(&mut b, sp, sk, 4, bark, 0.05);
        }
        _ => {
            // broadleaves, flat-topped and stilt-rooted trees, pines, bamboo, shrubs
            let shrub = matches!(sp.form, Form::Bush | Form::Sapling);
            let limbs = if sp.form == Form::Bamboo { 9 } else if sp.form == Form::Bush { 0 } else if sp.form == Form::Sapling { 0 } else { 5 };
            if sp.form != Form::Bush {
                wood(&mut b, sp, sk, limbs, bark, if sp.form == Form::Bamboo { 0.06 } else if shrub { 0.03 } else { 0.05 });
            }
            if sp.form == Form::Bamboo && lod >= 2 {
                // the clump's culms beyond the limb range
                let mut cs: Vec<&Br> = sk.brs.iter().filter(|b| b.level == 1).collect();
                cs.sort_by(|a, b| (b.pts[0].1).partial_cmp(&a.pts[0].1).unwrap());
                for br in cs.into_iter().take(if lod == 2 { 5 } else { 2 }) {
                    let pts: Vec<(Vec3, f32)> = stations(&br.pts, 2).into_iter().map(|p| (p.0, (p.1 * 1.5).max(0.08))).collect();
                    b.tube(&pts, 3, bark, LP_SOLID, [None, None]);
                }
            }
            if sp.form == Form::Bamboo && lod < 2 {
                // culms are level-1 stems: `wood` drew the stoutest as limbs; thicken what is left of the clump
                for br in sk.brs.iter().filter(|b| b.level == 1).skip(9).step_by(2) {
                    let pts: Vec<(Vec3, f32)> = stations(&br.pts, 3).into_iter().map(|p| (p.0, (p.1 * 1.1).max(0.05))).collect();
                    b.tube(&pts, 4, bark * 0.92, LP_SOLID, [None, None]);
                }
            }
            let full = lump_count(sp);
            let n = match lod { 0 | 1 => full, 2 => full.min(3), _ => 1 };
            let ls = lumps(&fol, n);
            for (i, l) in ls.iter().enumerate() {
                let k = b.tone(leaf, 0.05) * (0.94 + 0.12 * (i % 3) as f32 / 2.0);
                let mut rad = l.rad;
                let mut c = l.c;
                let mut k = k;
                if shrub {
                    // the understorey stays airy and a shade darker than the canopy: one walks through it
                    rad *= if sp.form == Form::Bush { 0.50 } else { 0.60 };
                    k *= 0.82;
                    if sp.name.starts_with("dwarf") {
                        // tundra scrub is dull and dark against the tawny ground, not spring green
                        k = k.lerp(Vec3::splat(k.dot(Vec3::new(0.3, 0.5, 0.2))), 0.45) * 0.7;
                    }
                }
                if sp.name == "baobab" {
                    // a bottle trunk with a small flat crown on top of it, nothing hanging down its sides
                    c.y = c.y.max(top * 0.80);
                    rad.y = rad.y.min(top * 0.13);
                }
                if sp.name == "willow" && lod < 3 {
                    // a weeping crown hangs: the side lumps are drawn out downwards
                    rad.y *= 1.35;
                    c.y -= rad.y * 0.15;
                }
                if lod == 3 {
                    b.gem(c, rad, 5, k, LP_LEAF);
                } else {
                    b.blob(c, rad, 1, 0.14, k, LP_LEAF);
                }
            }
            if sp.form == Form::Mangrove && lod < 2 && let Some(t) = trunk {
                // stilt roots: arching legs from the stem down into the mud
                let (p, r, _) = sample_path(&t.pts, 0.28);
                for k in 0..5 {
                    let a = k as f32 * 1.2566 + 0.3;
                    let hz = Vec3::new(a.cos(), 0.0, a.sin());
                    let reach = b.rng.range(0.9, 1.5);
                    b.tube(&[(p, r * 0.55), (p + hz * reach * 0.6 - Vec3::Y * p.y * 0.3, r * 0.5), (Vec3::new(p.x, -0.3, p.z) + hz * reach, r * 0.4)], 4, bark * 0.9, LP_SOLID, [None, None]);
                }
            }
        }
    }
    b.m
}

// ------------------------------------------------------------------ ground cover, deadwood, stones

fn stone(b: &mut Lp, c: Vec3, size: Vec3, kind: u32, col: Vec3) {
    b.blob(c, size, kind, 0.22, col, LP_STONE);
}

fn ground(sp: &Species, lod: u32, lo: Vec3, hi: Vec3) -> Mesh {
    let h = sp.height;
    let mut b = Lp::new(lod, sp.seed, hi.y.max(0.05), 0.0);
    let leaf = leaf_col(sp);
    let ext = (hi - lo) * 0.5;
    match (sp.form, sp.name) {
        (Form::Fern, _) => {
            b.wind = 0.3;
            let n = if lod == 0 { 7 } else { 5 };
            for k in 0..n {
                let a = k as f32 / n as f32 * 6.2832 + b.rng.range(-0.25, 0.25);
                let hz = Vec3::new(a.cos(), 0.0, a.sin());
                let len = h * b.rng.range(0.95, 1.35);
                let pts = [Vec3::ZERO, hz * len * 0.42 + Vec3::Y * h * 0.72, hz * len + Vec3::Y * h * b.rng.range(0.25, 0.5)];
                b.frond(&pts, Vec3::new(-hz.z, 0.0, hz.x), len * 0.36, 0.35, leaf);
            }
        }
        (Form::Card, _) if sp.leaf == LEAF_HERB => {} // a carpet of leaves a hand across: the flat ground is that carpet
        (Form::Card, _) => {
            b.wind = 0.5;
            let flower = sp.leaf == LEAF_FLOWER_W || sp.leaf == LEAF_FLOWER_Y;
            let green = if flower { Vec3::new(0.08, 0.19, 0.045) } else { leaf };
            let n = if sp.leaf == LEAF_GRASS { 8 } else { 5 };
            for k in 0..n {
                let a = k as f32 / n as f32 * 6.2832 + b.rng.range(-0.3, 0.3);
                let hz = Vec3::new(a.cos(), 0.0, a.sin());
                let sd = Vec3::new(-hz.z, 0.0, hz.x);
                let col = b.tone(green, 0.12);
                if sp.leaf == LEAF_GRASS {
                    // a tussock: tall blades leaning out
                    let (hh, w) = (h * b.rng.range(0.6, 1.1), h * 0.11);
                    let foot = hz * h * 0.06;
                    b.tri(foot - sd * w, foot + sd * w, foot + hz * hh * 0.45 + Vec3::Y * hh, col, LP_LEAF, foot - hz);
                } else {
                    // a low rosette of leaves
                    let (len, w) = (h.max(0.12) * b.rng.range(0.7, 1.0) * if flower { 0.55 } else { 1.3 }, h.max(0.12) * 0.30);
                    let mid = hz * len * 0.55 + Vec3::Y * len * 0.30;
                    b.tri(Vec3::ZERO, mid - sd * w, hz * len + Vec3::Y * len * 0.12, col, LP_LEAF, -Vec3::Y);
                    b.tri(Vec3::ZERO, hz * len + Vec3::Y * len * 0.12, mid + sd * w, col * 0.88, LP_LEAF, -Vec3::Y);
                }
            }
            if flower {
                let petal = if sp.leaf == LEAF_FLOWER_W { Vec3::new(0.80, 0.80, 0.74) } else { Vec3::new(0.85, 0.60, 0.06) };
                for k in 0..if lod == 0 { 3 } else { 2 } {
                    let a = k as f32 * 2.2 + 0.4;
                    let foot = Vec3::new(a.cos(), 0.0, a.sin()) * h * 0.22 * k as f32;
                    let head = foot + Vec3::new(a.sin() * 0.03, h * b.rng.range(0.8, 1.15), a.cos() * 0.03);
                    let sd = Vec3::new(a.sin(), 0.0, -a.cos()) * 0.012;
                    b.tri(foot - sd, foot + sd, head, green * 0.8, LP_LEAF, foot + Vec3::X);
                    b.blob(head, Vec3::new(0.055, 0.035, 0.055), 0, 0.1, petal, LP_SOLID);
                }
            }
        }
        (Form::Rock, _) | (_, "drystone") | (_, "dryboulder") | (_, "frostblock") => {
            let col = if sp.form == Form::Rock { ROCK } else { DRY_ROCK };
            let big = h > 1.0;
            // a faceted hull of the same size as the photoreal stone, a third of it in the ground
            let size = Vec3::new(ext.x.min(ext.z * 1.3), (hi.y - lo.y) * 0.5, ext.z.min(ext.x * 1.3)) * 0.92;
            stone(&mut b, Vec3::new(0.0, (lo.y + hi.y) * 0.5, 0.0), size, if big && lod == 0 { 2 } else { 1 }, col);
        }
        (_, "outcrop") => {
            // three stepped slabs standing out of the slope
            let mut y = lo.y * 0.75;
            for k in 0..3 {
                let f = k as f32 / 2.0;
                let th = (hi.y - lo.y) * 0.14;
                let w = ext.x.min(ext.z) * (0.9 - 0.35 * f);
                let off = Vec3::new(b.rng.range(-0.2, 0.2) * h, y + th, b.rng.range(-0.2, 0.2) * h);
                let d = w * b.rng.range(0.75, 1.0);
                stone(&mut b, off, Vec3::new(w, th, d), 1, ROCK * (0.92 + 0.1 * f));
                y += th * 1.25;
            }
        }
        (_, "pebbles") => {
            for _ in 0..if lod == 0 { 5 } else { 3 } {
                let c = Vec3::new(b.rng.range(-0.3, 0.3), 0.01, b.rng.range(-0.3, 0.3));
                let s = b.rng.range(0.04, 0.085);
                let k = b.tone(ROCK * 1.15, 0.15);
                b.blob(c, Vec3::new(s, s * 0.6, s * b.rng.range(0.7, 1.0)), 0, 0.2, k, LP_SOLID);
            }
        }
        (_, "turf") => {
            b.wind = 0.5;
            let n = if lod == 0 { 9 } else { 6 };
            let green = Vec3::new(0.115, 0.215, 0.05);
            for k in 0..n {
                let a = k as f32 / n as f32 * 6.2832 + b.rng.range(-0.3, 0.3);
                let hz = Vec3::new(a.cos(), 0.0, a.sin());
                let sd = Vec3::new(-hz.z, 0.0, hz.x);
                let (hh, w) = (h * b.rng.range(0.7, 1.25), h * 0.16);
                let foot = hz * h * 0.12;
                let col = b.tone(green, 0.14);
                b.tri(foot - sd * w, foot + sd * w, foot + hz * hh * 0.5 + Vec3::Y * hh, col, LP_LEAF, foot - hz);
            }
        }
        (Form::Log, _) | (Form::Fallen, _) | (Form::Windthrow, _) => {
            let bark = if sp.form == Form::Log { bark_col(sp) } else { Vec3::new(0.21, 0.185, 0.15) };
            let r = sp.trunk_radius;
            let (x0, x1, r1, sink) = match sp.form {
                Form::Log => (LOG_SPAN.0, LOG_SPAN.1, 0.74, 0.38),
                Form::Fallen => (FALLEN_SPAN.0, FALLEN_SPAN.1, 0.32, 0.12),
                _ => (0.15, WINDTHROW_SPAN.1, 0.28, 0.05),
            };
            let y = |t: f32| r * (1.0 - 2.0 * sink) * (1.0 - 0.5 * t);
            let n = if sp.form == Form::Log || lod > 0 { 2 } else { 4 };
            let pts: Vec<(Vec3, f32)> = (0..n).map(|i| { let t = i as f32 / (n - 1) as f32; (Vec3::new(x0 + (x1 - x0) * t, y(t), 0.0), r * (1.0 + (r1 - 1.0) * t)) }).collect();
            b.tube(&pts, 6, bark, LP_SOLID, [Some(CUT_WOOD), Some(CUT_WOOD * 0.9)]);
            if sp.form != Form::Log {
                // a few broken limbs
                for k in 0..if lod == 0 { 4 } else { 2 } {
                    let t = 0.3 + 0.16 * k as f32;
                    let p = Vec3::new(x0 + (x1 - x0) * t, y(t), 0.0);
                    let a = 0.7 + k as f32 * 2.1;
                    let d = Vec3::new(0.35, a.sin().abs() * 0.8 + 0.25, a.cos()).normalize();
                    let rr = r * (1.0 + (r1 - 1.0) * t) * 0.35;
                    b.tube(&[(p, rr), (p + d * b.rng.range(0.7, 1.5), rr * 0.5)], 4, bark * 0.92, LP_SOLID, [None, Some(CUT_WOOD * 0.8)]);
                }
            }
            if sp.form == Form::Windthrow {
                // the root plate: a faceted disc of soil on edge
                let rp = ext.z.min(hi.y).max(r * 2.5) * 0.9;
                b.blob(Vec3::new(0.2, rp * 0.55, 0.0), Vec3::new(rp * 0.22, rp, rp), 1, 0.18, Vec3::new(0.16, 0.115, 0.07), LP_SOLID);
            }
        }
        (Form::Stump, _) => {
            let (r, bark) = (sp.trunk_radius, bark_col(sp));
            let pts = [(Vec3::new(0.0, -0.7, 0.0), r * 1.7), (Vec3::new(0.0, 0.25, 0.0), r * 1.12), (Vec3::new(0.02, h, 0.01), r * 0.92)];
            b.tube(&pts, 7, bark, LP_SOLID, [None, Some(CUT_WOOD)]);
        }
        _ => {} // leaf litter, cones, twigs, moss pads, drifts: nothing; the flat ground carries the look
    }
    b.m
}

// ------------------------------------------------------------------ entry

/// Keep a low-poly mesh inside the bounds its archetype is culled by.
fn fit(m: &mut Mesh, lo: Vec3, hi: Vec3) {
    if m.vertices.is_empty() {
        return;
    }
    let (l, h) = m.bounds();
    let mut s = Vec3::ONE;
    for a in 0..3 {
        if h[a] > hi[a] && hi[a] > 0.0 {
            s[a] = s[a].min(hi[a] / h[a]);
        }
        if a != 1 && l[a] < lo[a] && lo[a] < 0.0 {
            s[a] = s[a].min(lo[a] / l[a]);
        }
    }
    if h.y > hi.y && hi.y <= 0.0 {
        // a mesh that lives below its origin (outcrops are sunk into the slope): move it down
        for v in &mut m.vertices {
            v.pos[1] -= h.y - hi.y;
        }
    }
    if s != Vec3::ONE {
        for v in &mut m.vertices {
            v.pos = (Vec3::from(v.pos) * s).to_array();
        }
    }
}

/// The low-poly meshes of one archetype, one per LOD slot (`slots` of them). `lods` are its
/// photoreal meshes (the first two), `sk` the skeleton they were made from, if it has one.
pub(super) fn build(sp: &Species, sk: Option<&Skel>, lods: &[Mesh], slots: usize) -> Vec<Mesh> {
    let (lo, hi) = lods[0].bounds();
    let lies = lods[0].vertices.first().is_some_and(|v| v.flags & FLAG_LIES != 0);
    (0..slots as u32)
        .map(|lod| {
            let mut m = match (sp.form, sk) {
                (Form::Mushroom, _) => {
                    // already plain-coloured solids: the reduced mesh serves every slot
                    let mut m = lods[1].clone();
                    for v in &mut m.vertices {
                        v.flags = (v.flags & !(15 << 16) & !(255 << 20)) | (lod << 16) | (LP_SOLID << 20);
                    }
                    m
                }
                (f, Some(sk)) if f.is_tree() || matches!(f, Form::Bush | Form::Sapling | Form::Barrel) => tree(sp, sk, lod, hi.y),
                _ => ground(sp, lod, lo, hi),
            };
            fit(&mut m, lo, hi);
            if lies { m.lies() } else { m }
        })
        .collect()
}
