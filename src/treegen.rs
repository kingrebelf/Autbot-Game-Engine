//! Procedural vegetation and rock meshes with a full LOD chain.
//!
//! LOD0  full geometry: tapered branch cylinders + alpha-cut leaf cards
//! LOD1  reduced branches, fewer and larger cards
//! LOD2  voxel crown: LOD0 foliage voxelised into a coarse grid, surface cubes only
//! LOD3  a 12-triangle crown spindle for kilometres-away forest
//! Beyond LOD3 the forest is drawn as a canopy layer inside the terrain shader.

use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Quat, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: u32, // snorm8x4
    pub color: u32,  // unorm8x4, a = wind weight
    pub uv: [f32; 2],
    pub flags: u32, // bits 0-7 material, 8-15 ambient occlusion
}

pub const MAT_BARK: u32 = 0;
pub const MAT_LEAF: u32 = 1;
pub const MAT_NEEDLE: u32 = 2;
pub const MAT_VOXEL: u32 = 3;
pub const MAT_FERN: u32 = 4;
pub const MAT_ROCK: u32 = 5;
pub const MAT_SOLID: u32 = 6;

fn pack_snorm(v: Vec3) -> u32 {
    let f = |x: f32| ((x.clamp(-1.0, 1.0) * 127.0).round() as i8) as u8 as u32;
    f(v.x) | (f(v.y) << 8) | (f(v.z) << 16)
}

fn pack_unorm(c: [f32; 4]) -> u32 {
    let f = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    f(c[0]) | (f(c[1]) << 8) | (f(c[2]) << 16) | (f(c[3]) << 24)
}

#[derive(Default, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    pub fn vert(&mut self, p: Vec3, n: Vec3, col: Vec3, wind: f32, uv: [f32; 2], mat: u32, ao: f32) -> u32 {
        self.vertices.push(Vertex {
            pos: p.to_array(),
            normal: pack_snorm(n.normalize_or_zero()),
            color: pack_unorm([col.x, col.y, col.z, wind]),
            uv,
            flags: mat | (((ao.clamp(0.0, 1.0) * 255.0) as u32) << 8),
        });
        (self.vertices.len() - 1) as u32
    }
    pub fn tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }
    pub fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend_from_slice(&[a, b, c, a, c, d]);
    }
    pub fn triangles(&self) -> usize {
        self.indices.len() / 3
    }
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for v in &self.vertices {
            let p = Vec3::from(v.pos);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        (lo, hi)
    }
}

pub struct Rng(u64);
impl Rng {
    pub fn new(s: u64) -> Self {
        Rng(s.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) / ((1u64 << 24) as f32)
    }
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    pub fn unit(&mut self) -> Vec3 {
        loop {
            let v = Vec3::new(self.range(-1., 1.), self.range(-1., 1.), self.range(-1., 1.));
            let l = v.length_squared();
            if l > 0.01 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Form {
    Broadleaf,
    Conifer,
    Bush,
    Fern,
    Rock,
}

#[derive(Clone)]
pub struct Species {
    pub name: &'static str,
    pub form: Form,
    pub height: f32,
    pub trunk_radius: f32,
    pub bark: Vec3,
    pub leaf: Vec3,
    pub leaf_size: f32,
    pub crown_start: f32, // fraction of height where branches start
    pub branches: u32,
    pub leaf_mat: u32,
}

pub fn species_catalog() -> Vec<Species> {
    vec![
        Species { name: "oak", form: Form::Broadleaf, height: 19.0, trunk_radius: 0.42, bark: Vec3::new(0.30, 0.22, 0.15), leaf: Vec3::new(0.06, 0.125, 0.035), leaf_size: 0.62, crown_start: 0.32, branches: 7, leaf_mat: MAT_LEAF },
        Species { name: "birch", form: Form::Broadleaf, height: 17.0, trunk_radius: 0.22, bark: Vec3::new(0.52, 0.50, 0.45), leaf: Vec3::new(0.10, 0.17, 0.045), leaf_size: 0.5, crown_start: 0.45, branches: 9, leaf_mat: MAT_LEAF },
        Species { name: "pine", form: Form::Conifer, height: 26.0, trunk_radius: 0.36, bark: Vec3::new(0.36, 0.22, 0.14), leaf: Vec3::new(0.055, 0.10, 0.045), leaf_size: 1.1, crown_start: 0.55, branches: 26, leaf_mat: MAT_NEEDLE },
        Species { name: "spruce", form: Form::Conifer, height: 22.0, trunk_radius: 0.32, bark: Vec3::new(0.28, 0.19, 0.12), leaf: Vec3::new(0.035, 0.085, 0.04), leaf_size: 1.0, crown_start: 0.12, branches: 40, leaf_mat: MAT_NEEDLE },
        Species { name: "bush", form: Form::Bush, height: 1.6, trunk_radius: 0.04, bark: Vec3::new(0.25, 0.2, 0.15), leaf: Vec3::new(0.08, 0.14, 0.035), leaf_size: 0.45, crown_start: 0.0, branches: 6, leaf_mat: MAT_LEAF },
        Species { name: "fern", form: Form::Fern, height: 0.9, trunk_radius: 0.0, bark: Vec3::ZERO, leaf: Vec3::new(0.08, 0.16, 0.035), leaf_size: 1.0, crown_start: 0.0, branches: 11, leaf_mat: MAT_FERN },
        Species { name: "rock", form: Form::Rock, height: 1.4, trunk_radius: 0.0, bark: Vec3::new(0.42, 0.40, 0.37), leaf: Vec3::ZERO, leaf_size: 0.0, crown_start: 0.0, branches: 0, leaf_mat: MAT_ROCK },
    ]
}

#[derive(Clone, Copy)]
struct Detail {
    trunk_sides: u32,
    branch_sides: u32,
    levels: u32,
    leaf_mult: f32,
    leaf_scale: f32,
}

const LOD0: Detail = Detail { trunk_sides: 9, branch_sides: 5, levels: 3, leaf_mult: 1.0, leaf_scale: 1.0 };
const LOD1: Detail = Detail { trunk_sides: 5, branch_sides: 3, levels: 2, leaf_mult: 0.22, leaf_scale: 2.1 };

struct LeafCard {
    center: Vec3,
    axis_u: Vec3,
    axis_v: Vec3,
}

struct TreeBuilder<'a> {
    sp: &'a Species,
    d: Detail,
    mesh: Mesh,
    leaves: Vec<LeafCard>,
    rng: Rng,
    crown_center: Vec3,
    crown_radius: f32,
}

impl<'a> TreeBuilder<'a> {
    fn tube(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, sides: u32, wind_a: f32, wind_b: f32, v0: f32) {
        let axis = (b - a).normalize();
        let side = if axis.y.abs() < 0.95 { Vec3::Y } else { Vec3::X };
        let t1 = axis.cross(side).normalize();
        let t2 = axis.cross(t1);
        let len = (b - a).length();
        let base = self.mesh.vertices.len() as u32;
        for ring in 0..2 {
            let (c, r, w) = if ring == 0 { (a, ra, wind_a) } else { (b, rb, wind_b) };
            for s in 0..=sides {
                let ang = s as f32 / sides as f32 * std::f32::consts::TAU;
                let n = t1 * ang.cos() + t2 * ang.sin();
                let ao = (0.55 + 0.45 * (c.y / self.sp.height)).min(1.0);
                self.mesh.vert(c + n * r, n, self.sp.bark, w, [s as f32 / sides as f32, v0 + ring as f32 * len / (r.max(0.05) * 6.0)], MAT_BARK, ao);
            }
        }
        let stride = sides + 1;
        for s in 0..sides {
            self.mesh.quad(base + s, base + s + 1, base + stride + s + 1, base + stride + s);
        }
    }

    fn wind_at(&self, p: Vec3) -> f32 {
        (p.y / self.sp.height).clamp(0.0, 1.0).powf(1.5) * 0.6 + (p - Vec3::new(0.0, p.y, 0.0)).length() / (self.crown_radius + 0.1) * 0.4
    }

    fn branch(&mut self, start: Vec3, dir: Vec3, length: f32, radius: f32, level: u32) {
        let segs = if level == 0 { 4 } else { 2 };
        let mut p = start;
        let mut d = dir;
        let mut r = radius;
        let mut pts = vec![(p, r)];
        for i in 0..segs {
            let seg_len = length / segs as f32;
            let jitter = self.rng.unit() * if level == 0 { 0.06 } else { 0.25 };
            d = (d + jitter + Vec3::Y * if level == 0 { 0.05 } else { 0.08 }).normalize();
            if self.sp.form == Form::Conifer && level > 0 {
                d = (d - Vec3::Y * 0.12).normalize(); // droop
            }
            p += d * seg_len;
            r = radius * (1.0 - (i + 1) as f32 / segs as f32 * 0.75);
            pts.push((p, r));
        }
        let sides = if level == 0 { self.d.trunk_sides } else { self.d.branch_sides };
        for w in pts.windows(2) {
            let (a, ra) = w[0];
            let (b, rb) = w[1];
            if ra > 0.012 {
                let (wa, wb) = (self.wind_at(a) * 0.4, self.wind_at(b) * 0.4);
                self.tube(a, b, ra, rb.max(0.006), sides, wa, wb, 0.0);
            }
        }
        // Children
        let is_last = level + 1 >= self.d.levels;
        let n_children = match (self.sp.form, level) {
            (Form::Conifer, 0) => (self.sp.branches as f32 * if self.d.leaf_mult < 0.5 { 0.45 } else { 1.0 }) as u32,
            (Form::Conifer, _) => 3,
            (_, 0) => self.sp.branches,
            (_, _) => 4,
        };
        if !is_last {
            for k in 0..n_children {
                let t = match self.sp.form {
                    Form::Conifer if level == 0 => self.sp.crown_start + (1.0 - self.sp.crown_start) * (k as f32 + self.rng.next()) / n_children as f32 * 0.95,
                    _ => if level == 0 { self.sp.crown_start + (1.0 - self.sp.crown_start) * self.rng.range(0.0, 0.85) } else { self.rng.range(0.3, 0.95) },
                };
                let (bp, br) = sample_polyline(&pts, t);
                let around = k as f32 * 2.39996 + self.rng.range(-0.3, 0.3);
                let perp = Vec3::new(around.cos(), 0.0, around.sin());
                let (child_dir, child_len) = match self.sp.form {
                    Form::Conifer if level == 0 => {
                        let h01 = t;
                        let len = self.sp.height * 0.32 * (1.0 - h01).powf(0.9) + 0.4;
                        ((perp + Vec3::Y * 0.05).normalize(), len)
                    }
                    Form::Conifer => ((d * 0.6 + self.rng.unit() * 0.6).normalize(), length * 0.4),
                    Form::Bush => ((perp * 0.6 + Vec3::Y).normalize(), length * 0.8),
                    _ => {
                        let up = if level == 0 { 0.9 } else { 0.35 };
                        ((perp * 0.9 + d * 0.3 + Vec3::Y * up).normalize(), length * if level == 0 { self.rng.range(0.45, 0.6) } else { self.rng.range(0.5, 0.7) })
                    }
                };
                self.branch(bp, child_dir, child_len, br * if level == 0 { 0.5 } else { 0.6 }, level + 1);
            }
        }
        // Leaves at terminal branches (and along conifer branches)
        if is_last || (self.sp.form == Form::Conifer && level >= 1) {
            let base_count = match self.sp.form {
                Form::Conifer => 7.0,
                Form::Bush => 10.0,
                _ => 26.0,
            };
            let count = ((base_count * self.d.leaf_mult).ceil() as u32).max(1);
            for _ in 0..count {
                let t = self.rng.range(0.25, 1.0);
                let (lp, _) = sample_polyline(&pts, t);
                let spread = self.sp.leaf_size * self.d.leaf_scale * 0.6;
                let c = lp + self.rng.unit() * spread;
                let size = self.sp.leaf_size * self.d.leaf_scale * self.rng.range(0.75, 1.25);
                let outward = (c - self.crown_center).normalize_or_zero();
                let n = (outward + self.rng.unit() * 0.7).normalize_or_zero();
                let tangent = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
                let u = n.cross(tangent).normalize() * size;
                let v = n.cross(u).normalize() * size;
                let rot = Quat::from_axis_angle(n, self.rng.range(0.0, 6.28));
                self.leaves.push(LeafCard { center: c, axis_u: rot * u, axis_v: rot * v });
            }
        }
    }

    fn emit_leaves(&mut self) {
        let mat = self.sp.leaf_mat;
        let cards = std::mem::take(&mut self.leaves);
        for lc in &cards {
            let rel = lc.center - self.crown_center;
            let depth = (rel.length() / self.crown_radius.max(0.1)).clamp(0.0, 1.0);
            let lod_dim = 1.0;
            let ao = (0.35 + 0.65 * depth.powf(0.8) * (0.7 + 0.3 * (lc.center.y / self.sp.height).clamp(0.0, 1.0))) * lod_dim;
            let n = rel.normalize_or_zero();
            let n = if n == Vec3::ZERO { Vec3::Y } else { (n + Vec3::Y * 0.3).normalize() };
            let tint = 0.85 + 0.3 * (lc.center.x * 3.1 + lc.center.z * 1.7).sin().abs();
            let col = self.sp.leaf * tint;
            let w = self.wind_at(lc.center).max(0.35);
            let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
            let mut ids = [0u32; 4];
            for (i, (a, b)) in corners.iter().enumerate() {
                let p = lc.center + lc.axis_u * *a * 0.5 + lc.axis_v * *b * 0.5;
                ids[i] = self.mesh.vert(p, n, col, w, [(*a + 1.0) * 0.5, (*b + 1.0) * 0.5], mat, ao);
            }
            self.mesh.quad(ids[0], ids[1], ids[2], ids[3]);
        }
        self.leaves = cards;
    }
}

fn sample_polyline(pts: &[(Vec3, f32)], t: f32) -> (Vec3, f32) {
    let f = t.clamp(0.0, 1.0) * (pts.len() - 1) as f32;
    let i = (f.floor() as usize).min(pts.len() - 2);
    let k = f - i as f32;
    (pts[i].0.lerp(pts[i + 1].0, k), pts[i].1 + (pts[i + 1].1 - pts[i].1) * k)
}

fn build_tree(sp: &Species, d: Detail, seed: u64) -> (Mesh, Vec<Vec3>) {
    let crown_center = match sp.form {
        Form::Conifer => Vec3::new(0.0, sp.height * (sp.crown_start + (1.0 - sp.crown_start) * 0.38), 0.0),
        Form::Bush => Vec3::new(0.0, sp.height * 0.5, 0.0),
        _ => Vec3::new(0.0, sp.height * 0.7, 0.0),
    };
    let crown_radius = match sp.form {
        Form::Conifer => sp.height * 0.3,
        Form::Bush => sp.height * 0.7,
        _ => sp.height * 0.4,
    };
    let mut tb = TreeBuilder { sp, d, mesh: Mesh::default(), leaves: vec![], rng: Rng::new(seed), crown_center, crown_radius };
    match sp.form {
        Form::Bush => {
            for k in 0..sp.branches {
                let a = k as f32 * 2.4;
                let dir = Vec3::new(a.cos() * 0.5, 1.0, a.sin() * 0.5).normalize();
                tb.branch(Vec3::ZERO, dir, sp.height * 0.8, sp.trunk_radius, 1);
            }
        }
        _ => {
            let trunk_len = if sp.form == Form::Conifer { sp.height * 0.98 } else { sp.height * 0.62 };
            tb.branch(Vec3::new(0.0, -0.5, 0.0), Vec3::Y, trunk_len + 0.5, sp.trunk_radius, 0);
            if sp.form == Form::Conifer {
                // top tuft
                for _ in 0..(6.0 * d.leaf_mult).ceil() as u32 {
                    let c = Vec3::new(0.0, sp.height * tb.rng.range(0.9, 1.0), 0.0) + tb.rng.unit() * 0.5;
                    let n = (tb.rng.unit() + Vec3::Y).normalize();
                    let u = n.cross(Vec3::X).normalize() * sp.leaf_size * d.leaf_scale;
                    let v = n.cross(u).normalize() * sp.leaf_size * d.leaf_scale;
                    tb.leaves.push(LeafCard { center: c, axis_u: u, axis_v: v });
                }
            }
        }
    }
    let centers: Vec<Vec3> = tb.leaves.iter().map(|l| l.center).collect();
    tb.emit_leaves();
    (tb.mesh, centers)
}

/// Voxelise foliage centres into a coarse grid and emit only exposed cube faces.
fn voxel_crown(sp: &Species, leaf_centers: &[Vec3], res: usize, seed: u64) -> Mesh {
    let mut mesh = Mesh::default();
    if leaf_centers.is_empty() {
        return mesh;
    }
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for c in leaf_centers {
        lo = lo.min(*c);
        hi = hi.max(*c);
    }
    let pad = sp.leaf_size * 0.5;
    lo -= Vec3::splat(pad);
    hi += Vec3::splat(pad);
    let ext = hi - lo;
    let ry = ((res as f32) * ext.y / ext.x.max(ext.z)).round().clamp(2.0, res as f32 * 2.0) as usize;
    let dims = [res, ry, res];
    let cell = ext / Vec3::new(dims[0] as f32, dims[1] as f32, dims[2] as f32);
    let mut grid = vec![0u32; dims[0] * dims[1] * dims[2]];
    let idx = |x: usize, y: usize, z: usize| x + dims[0] * (y + dims[1] * z);
    for c in leaf_centers {
        let g = ((*c - lo) / cell).floor();
        let (x, y, z) = (g.x as usize, g.y as usize, g.z as usize);
        if x < dims[0] && y < dims[1] && z < dims[2] {
            grid[idx(x, y, z)] += 1;
        }
    }
    let total: u32 = grid.iter().sum();
    let occupied = grid.iter().filter(|&&c| c > 0).count().max(1) as u32;
    let thresh = ((total / occupied) as f32 * 0.35).max(1.0) as u32;
    let solid = |x: i32, y: i32, z: i32| -> bool {
        if x < 0 || y < 0 || z < 0 || x >= dims[0] as i32 || y >= dims[1] as i32 || z >= dims[2] as i32 {
            return false;
        }
        grid[idx(x as usize, y as usize, z as usize)] >= thresh
    };
    let center = (lo + hi) * 0.5;
    let mut rng = Rng::new(seed ^ 0x5157);
    let faces: [(Vec3, [i32; 3], [Vec3; 4]); 6] = [
        (Vec3::X, [1, 0, 0], [Vec3::new(1., 0., 0.), Vec3::new(1., 1., 0.), Vec3::new(1., 1., 1.), Vec3::new(1., 0., 1.)]),
        (-Vec3::X, [-1, 0, 0], [Vec3::new(0., 0., 1.), Vec3::new(0., 1., 1.), Vec3::new(0., 1., 0.), Vec3::new(0., 0., 0.)]),
        (Vec3::Y, [0, 1, 0], [Vec3::new(0., 1., 0.), Vec3::new(0., 1., 1.), Vec3::new(1., 1., 1.), Vec3::new(1., 1., 0.)]),
        (-Vec3::Y, [0, -1, 0], [Vec3::new(0., 0., 0.), Vec3::new(1., 0., 0.), Vec3::new(1., 0., 1.), Vec3::new(0., 0., 1.)]),
        (Vec3::Z, [0, 0, 1], [Vec3::new(1., 0., 1.), Vec3::new(1., 1., 1.), Vec3::new(0., 1., 1.), Vec3::new(0., 0., 1.)]),
        (-Vec3::Z, [0, 0, -1], [Vec3::new(0., 0., 0.), Vec3::new(0., 1., 0.), Vec3::new(1., 1., 0.), Vec3::new(1., 0., 0.)]),
    ];
    for z in 0..dims[2] as i32 {
        for y in 0..dims[1] as i32 {
            for x in 0..dims[0] as i32 {
                if !solid(x, y, z) {
                    continue;
                }
                let base = lo + Vec3::new(x as f32, y as f32, z as f32) * cell;
                let tint = 0.85 + 0.3 * rng.next();
                for (fnorm, off, corners) in faces.iter() {
                    if solid(x + off[0], y + off[1], z + off[2]) {
                        continue;
                    }
                    let mut ids = [0u32; 4];
                    for (i, c) in corners.iter().enumerate() {
                        let p = base + *c * cell;
                        let crown_n = (p - center).normalize_or_zero();
                        let n = (*fnorm * 0.35 + crown_n * 0.65).normalize();
                        let depth = ((p - center).length() / (ext.length() * 0.5)).clamp(0.0, 1.0);
                        ids[i] = mesh.vert(p, n, sp.leaf * tint, 0.5, [c.x, c.z], MAT_VOXEL, 0.2 + 0.4 * depth);
                    }
                    mesh.quad(ids[0], ids[1], ids[2], ids[3]);
                }
            }
        }
    }
    // Trunk box below the crown
    let tr = sp.trunk_radius * 1.6;
    let top = lo.y + ext.y * 0.25;
    for k in 0..4 {
        let a0 = k as f32 * std::f32::consts::FRAC_PI_2;
        let a1 = a0 + std::f32::consts::FRAC_PI_2;
        let p0 = Vec3::new(a0.cos() * tr, -0.5, a0.sin() * tr);
        let p1 = Vec3::new(a1.cos() * tr, -0.5, a1.sin() * tr);
        let n = ((p0 + p1) * 0.5).normalize();
        let i0 = mesh.vert(p0, n, sp.bark, 0.0, [0., 0.], MAT_BARK, 0.6);
        let i1 = mesh.vert(p1, n, sp.bark, 0.0, [1., 0.], MAT_BARK, 0.6);
        let i2 = mesh.vert(p1 + Vec3::Y * (top + 0.5), n, sp.bark, 0.1, [1., 1.], MAT_BARK, 0.6);
        let i3 = mesh.vert(p0 + Vec3::Y * (top + 0.5), n, sp.bark, 0.1, [0., 1.], MAT_BARK, 0.6);
        mesh.quad(i0, i3, i2, i1);
    }
    mesh
}

/// 12-triangle crown "spindle" for far LOD.
fn spindle(sp: &Species, leaf_centers: &[Vec3]) -> Mesh {
    let mut mesh = Mesh::default();
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    for c in leaf_centers {
        lo = lo.min(*c);
        hi = hi.max(*c);
    }
    let r = ((hi.x - lo.x).max(hi.z - lo.z)) * 0.5 + sp.leaf_size * 0.3;
    let widest = if sp.form == Form::Conifer { lo.y + (hi.y - lo.y) * 0.18 } else { lo.y + (hi.y - lo.y) * 0.5 };
    let top = hi.y + sp.leaf_size * 0.3;
    let bottom = (lo.y - sp.leaf_size * 0.3).max(0.0);
    let col = sp.leaf * 0.95;
    let apex = mesh.vert(Vec3::new(0., top, 0.), Vec3::Y, col, 0.3, [0.5, 1.0], MAT_SOLID, 0.6);
    let foot = mesh.vert(Vec3::new(0., bottom, 0.), -Vec3::Y, col * 0.7, 0.1, [0.5, 0.0], MAT_SOLID, 0.4);
    let mut ring = vec![];
    for k in 0..6 {
        let a = k as f32 / 6.0 * std::f32::consts::TAU;
        let d = Vec3::new(a.cos(), 0.0, a.sin());
        ring.push(mesh.vert(Vec3::new(0., widest, 0.) + d * r, (d + Vec3::Y * 0.4).normalize(), col, 0.3, [k as f32 / 6.0, 0.5], MAT_SOLID, 0.4));
    }
    for k in 0..6 {
        let a = ring[k];
        let b = ring[(k + 1) % 6];
        mesh.tri(apex, b, a);
        mesh.tri(foot, a, b);
    }
    mesh
}

fn fern(sp: &Species, detail: u32, seed: u64) -> Mesh {
    let mut mesh = Mesh::default();
    let mut rng = Rng::new(seed);
    let fronds = if detail == 0 { sp.branches } else { 5 };
    for k in 0..fronds {
        let a = k as f32 / fronds as f32 * std::f32::consts::TAU + rng.range(-0.2, 0.2);
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-dir.z, 0.0, dir.x);
        let len = sp.height * rng.range(0.9, 1.3);
        let segs = if detail == 0 { 4 } else { 2 };
        let mut prev: Option<(u32, u32)> = None;
        for s in 0..=segs {
            let t = s as f32 / segs as f32;
            let p = dir * len * t + Vec3::Y * (len * 0.8 * (t * 2.2).sin().max(0.0) * (1.0 - t * 0.4));
            let w = 0.28 * len * (1.0 - t * 0.85);
            let n = (Vec3::Y + dir * 0.2).normalize();
            let l = mesh.vert(p - side * w, n, sp.leaf, t, [0.0, t], MAT_FERN, 0.5 + 0.5 * t);
            let r = mesh.vert(p + side * w, n, sp.leaf, t, [1.0, t], MAT_FERN, 0.5 + 0.5 * t);
            if let Some((pl, pr)) = prev {
                mesh.quad(pl, pr, r, l);
            }
            prev = Some((l, r));
        }
    }
    mesh
}

fn rock(sp: &Species, subdiv: u32, seed: u64) -> Mesh {
    // icosphere
    let t = (1.0 + 5f32.sqrt()) / 2.0;
    let mut verts: Vec<Vec3> = [
        (-1., t, 0.), (1., t, 0.), (-1., -t, 0.), (1., -t, 0.), (0., -1., t), (0., 1., t), (0., -1., -t), (0., 1., -t), (t, 0., -1.), (t, 0., 1.), (-t, 0., -1.), (-t, 0., 1.),
    ]
    .iter()
    .map(|&(x, y, z)| Vec3::new(x, y, z).normalize())
    .collect();
    let mut faces: Vec<[usize; 3]> = vec![
        [0, 11, 5], [0, 5, 1], [0, 1, 7], [0, 7, 10], [0, 10, 11], [1, 5, 9], [5, 11, 4], [11, 10, 2], [10, 7, 6], [7, 1, 8],
        [3, 9, 4], [3, 4, 2], [3, 2, 6], [3, 6, 8], [3, 8, 9], [4, 9, 5], [2, 4, 11], [6, 2, 10], [8, 6, 7], [9, 8, 1],
    ];
    for _ in 0..subdiv {
        let mut cache = std::collections::HashMap::new();
        let mut mid = |a: usize, b: usize, verts: &mut Vec<Vec3>| -> usize {
            let key = (a.min(b), a.max(b));
            *cache.entry(key).or_insert_with(|| {
                verts.push(((verts[a] + verts[b]) * 0.5).normalize());
                verts.len() - 1
            })
        };
        let mut nf = vec![];
        for f in &faces {
            let ab = mid(f[0], f[1], &mut verts);
            let bc = mid(f[1], f[2], &mut verts);
            let ca = mid(f[2], f[0], &mut verts);
            nf.extend_from_slice(&[[f[0], ab, ca], [f[1], bc, ab], [f[2], ca, bc], [ab, bc, ca]]);
        }
        faces = nf;
    }
    let s = seed as u32;
    let disp: Vec<Vec3> = verts
        .iter()
        .map(|v| {
            let n = crate::noise::fbm(glam::Vec2::new(v.x * 1.7 + v.y * 0.6, v.z * 1.7 - v.y * 0.9), 3, s) * 0.22;
            let p = *v * (1.0 + n);
            Vec3::new(p.x * 1.2, p.y * 0.62 + 0.25, p.z) * sp.height * 0.6
        })
        .collect();
    let mut mesh = Mesh::default();
    let mut normals = vec![Vec3::ZERO; disp.len()];
    for f in &faces {
        let n = (disp[f[1]] - disp[f[0]]).cross(disp[f[2]] - disp[f[0]]);
        for &i in f {
            normals[i] += n;
        }
    }
    for (i, p) in disp.iter().enumerate() {
        let ao = (0.45 + 0.55 * (p.y / (sp.height * 0.8)).clamp(0.0, 1.0)).min(1.0);
        mesh.vert(*p, normals[i].normalize_or_zero(), sp.bark, 0.0, [p.x, p.z], MAT_ROCK, ao);
    }
    for f in &faces {
        mesh.tri(f[0] as u32, f[1] as u32, f[2] as u32);
    }
    mesh
}

pub struct Archetype {
    pub species: Species,
    pub lods: Vec<Mesh>, // 2 or 4
    pub bound_center_y: f32,
    pub bound_radius: f32,
    pub collision_radius: f32,
}

pub fn build_archetypes() -> Vec<Archetype> {
    species_catalog()
        .into_iter()
        .enumerate()
        .map(|(i, sp)| {
            let seed = 1000 + i as u64 * 77;
            let lods = match sp.form {
                Form::Broadleaf | Form::Conifer => {
                    let (l0, centers) = build_tree(&sp, LOD0, seed);
                    let (l1, _) = build_tree(&sp, LOD1, seed);
                    let res = if sp.form == Form::Conifer { 5 } else { 7 };
                    let l2 = voxel_crown(&sp, &centers, res, seed);
                    let l3 = spindle(&sp, &centers);
                    vec![l0, l1, l2, l3]
                }
                Form::Bush => {
                    let (l0, centers) = build_tree(&sp, LOD0, seed);
                    let l1 = voxel_crown(&sp, &centers, 3, seed);
                    vec![l0, l1]
                }
                Form::Fern => vec![fern(&sp, 0, seed), fern(&sp, 1, seed)],
                Form::Rock => vec![rock(&sp, 2, seed), rock(&sp, 1, seed)],
            };
            let (lo, hi) = lods[0].bounds();
            let c = (lo + hi) * 0.5;
            let r = ((hi - lo) * 0.5).length();
            let collision_radius = match sp.form {
                Form::Rock => sp.height * 0.55,
                Form::Fern | Form::Bush => 0.0,
                _ => sp.trunk_radius,
            };
            Archetype { bound_center_y: c.y, bound_radius: r, collision_radius, species: sp, lods }
        })
        .collect()
}

#[allow(dead_code)]
pub fn rotate_y(m: &mut Mesh, ang: f32) {
    let r = Mat3::from_rotation_y(ang);
    for v in &mut m.vertices {
        v.pos = (r * Vec3::from(v.pos)).to_array();
    }
}
