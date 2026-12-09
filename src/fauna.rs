//! Small animals as decoration: butterflies, dragonflies, ground birds, waterfowl and wading birds.
//!
//! They ride on the instanced vegetation path. All of them share ONE archetype (`ARCH_FAUNA`: the
//! archetype list is full), whose mesh holds every animal; an instance says which one it is in the
//! bits a plant uses for its ground tilt, and `veg.wgsl` collapses the others (`fauna_pose` there).
//! All motion is worked out in the vertex shader from the time and the instance's own seed: flight
//! paths, wing beats, pecking, drifting on the water. Nothing is simulated, nothing collides.
//!
//! Where they are (this file, `place`): streamed per tile like plants. Insects with the litter tiles
//! around the camera, bird flocks with the ground-cover tiles, waterfowl and waders with the tree tiles.
//! How many follows the climate, the biome's ground, the variant of the biome and the `fauna_scale`
//! dial of the body's flora (0 = none). When they show (the shader): insects by day, in the warm
//! seasons, not in rain; ground birds by day and not on snow; water birds leave frozen country.

use crate::forest::{tile_geo, Instance, TileKey, TILE_CAP};
use crate::procgen::{self, smoothstep, BodyData, Stamp, WPos};
use crate::treegen::{Mesh, ARCH_FAUNA, MAT_FAUNA};
use glam::{Mat3, Vec2, Vec3};

pub const BUTTERFLY: u32 = 0;
pub const DRAGONFLY: u32 = 1;
pub const FIREFLY: u32 = 2;
pub const BIRD: u32 = 3;
pub const DUCK: u32 = 4;
pub const HERON: u32 = 5;
pub const DEER: u32 = 6;
pub const FISH: u32 = 7;
/// Grazers are all the deer rig (species `DEER`); which kind is in two more instance bits, and the census counts
/// them under these codes (8 + kind).
pub const ANTELOPE: u32 = 9;
pub const BISON: u32 = 10;
/// (census code, name) of every animal there is
pub const SPECIES: [(u32, &str); 10] = [(BUTTERFLY, "butterfly"), (DRAGONFLY, "dragonfly"), (FIREFLY, "firefly"), (FISH, "fish"), (BIRD, "ground_bird"), (DUCK, "duck"), (HERON, "heron"), (DEER, "deer"), (ANTELOPE, "antelope"), (BISON, "bison")];
/// The species (mesh) a census code is drawn with.
#[cfg(test)]
pub fn mesh_species(code: u32) -> u32 {
    if code >= 8 { DEER } else { code }
}

/// How far the culler must reach around an instance (metres at scale 1): the animals move about their place.
pub const BOUND_RADIUS: f32 = 4.0;
pub const BOUND_CENTER_Y: f32 = 0.8;
/// Draw distance as a multiple of the ground-cover radius (220 m on `high`: waterfowl and herds to 660 m).
/// The shader ends each kind sooner (`fauna_pose`: far).
pub const DRAW_DIST: f32 = 3.0;

/// An animal of `species` at `pos` (tile frame), heading `yaw01` (0..1 of a turn).
pub fn instance(pos: Vec3, species: u32, yaw01: f32, scale: f32) -> Instance {
    let mut i = Instance::new(pos, ARCH_FAUNA, yaw01, scale);
    // (the 14 bits of the ground tilt: species in the low three, the rest free)
    i.packed = (i.packed & !(0x3fff << 12)) | ((species & 7) << 12);
    i
}

/// A grazer of census code `code` (`DEER`, `ANTELOPE`, `BISON`): the deer rig with the kind in bits 15-16.
pub fn grazer(pos: Vec3, code: u32, yaw01: f32, scale: f32) -> Instance {
    let mut i = instance(pos, DEER, yaw01, scale);
    i.packed |= (code.saturating_sub(8) & 3) << 15;
    i
}

/// Which animal an instance is, if it is one (the species, which says the mesh).
pub fn species_of(i: &Instance) -> Option<u32> {
    (i.arch() == ARCH_FAUNA).then_some((i.packed >> 12) & 7)
}

/// The census code of an instance: its species, or for a grazer other than a deer 8 + its kind.
pub fn kind_of(i: &Instance) -> Option<u32> {
    let sp = species_of(i)?;
    let k = (i.packed >> 15) & 3;
    Some(if sp == DEER && k > 0 { 8 + k } else { sp })
}

// ---------------------------------------------------------------- meshes

/// Vertex layer code: species, whether the shader may recolour the part (hen and drake, white egret, the
/// butterfly's wing colour), and which moving part it belongs to (0 = moves with the body only).
fn code(species: u32, tint: bool, part: u32) -> u32 {
    (species << 5) | ((tint as u32) << 4) | (part & 15)
}

struct Build<'a> {
    m: &'a mut Mesh,
    lod: u32,
    layer: u32,
    /// what the shader needs for the part (a pivot, a phase)
    uv: [f32; 2],
}

impl Build<'_> {
    fn v(&mut self, p: Vec3, n: Vec3, col: Vec3) -> u32 {
        self.m.vert_ex(p, n, col, 0.0, self.uv, MAT_FAUNA, 1.0, self.lod, self.layer)
    }

    /// An ellipsoid with its poles on the body axis (z), pitched about x (negative lifts the front).
    /// `col` gets the point on the unit sphere (x right, y up, z forward).
    fn ellipsoid(&mut self, c: Vec3, r: Vec3, pitch: f32, nu: u32, nv: u32, col: &dyn Fn(Vec3) -> Vec3) {
        let rot = Mat3::from_rotation_x(pitch);
        let base = self.m.vertices.len() as u32;
        for j in 0..=nv {
            let th = std::f32::consts::PI * j as f32 / nv as f32;
            for i in 0..nu {
                let ph = std::f32::consts::TAU * i as f32 / nu as f32;
                let u = Vec3::new(th.sin() * ph.cos(), th.sin() * ph.sin(), th.cos());
                self.v(c + rot * (u * r), rot * (u / r), col(u));
            }
        }
        for j in 0..nv {
            for i in 0..nu {
                let (a, b) = (base + j * nu + i, base + j * nu + (i + 1) % nu);
                self.m.quad(a, b, b + nu, a + nu);
            }
        }
    }

    /// A tube through `pts` (centre, radius), `sides` around.
    fn tube(&mut self, pts: &[(Vec3, f32)], sides: u32, col: Vec3) {
        let base = self.m.vertices.len() as u32;
        for (k, (p, r)) in pts.iter().enumerate() {
            let t = (pts[(k + 1).min(pts.len() - 1)].0 - pts[k.saturating_sub(1)].0).normalize_or_zero();
            let a = if t.x.abs() < 0.9 { t.cross(Vec3::X).normalize() } else { t.cross(Vec3::Z).normalize() };
            let b = t.cross(a);
            for i in 0..sides {
                let ph = std::f32::consts::TAU * i as f32 / sides as f32;
                let n = a * ph.cos() + b * ph.sin();
                self.v(*p + n * *r, n, col);
            }
        }
        for k in 0..pts.len() as u32 - 1 {
            for i in 0..sides {
                let (a, b) = (base + k * sides + i, base + k * sides + (i + 1) % sides);
                self.m.quad(a, b, b + sides, a + sides);
            }
        }
    }

    /// A flat fan: `pts[0]` is the hub. Seen from both sides (the vegetation pass does not cull).
    fn fan(&mut self, pts: &[(Vec3, Vec3)], n: Vec3) {
        let base = self.m.vertices.len() as u32;
        for (p, c) in pts {
            self.v(*p, n, *c);
        }
        for i in 1..pts.len() as u32 - 1 {
            self.m.tri(base, base + i, base + i + 1);
        }
    }
}

fn butterfly(m: &mut Mesh, lod: u32) {
    if lod > 0 {
        return; // (never seen that far off)
    }
    let mut b = Build { m, lod, layer: code(BUTTERFLY, false, 0), uv: [0.0; 2] };
    b.tube(&[(Vec3::new(0.0, 0.0, -0.018), 0.0015), (Vec3::new(0.0, 0.0, -0.006), 0.004), (Vec3::new(0.0, 0.0, 0.012), 0.0045), (Vec3::new(0.0, 0.0, 0.02), 0.002)], 4, Vec3::splat(0.05));
    for side in [-1.0f32, 1.0] {
        b.layer = code(BUTTERFLY, true, if side < 0.0 { 1 } else { 2 });
        // fore and hind wing as one outline; the grey is a pattern the shader colours (dark margins and tips)
        let o = [(0.020, 0.000, 1.0), (0.0, 0.016, 0.9), (0.030, 0.034, 0.55), (0.056, 0.030, 0.22), (0.058, 0.008, 0.30), (0.044, -0.008, 0.6), (0.046, -0.026, 0.35), (0.030, -0.040, 0.30), (0.010, -0.032, 0.7), (0.0, -0.014, 0.9)];
        let pts: Vec<(Vec3, Vec3)> = o.iter().map(|(x, z, g)| (Vec3::new(x * side, 0.0, *z), Vec3::splat(*g))).collect();
        let mut loop_ = pts.clone();
        loop_.push(pts[1]);
        b.fan(&loop_, Vec3::Y);
    }
}

fn dragonfly(m: &mut Mesh, lod: u32) {
    if lod > 0 {
        return;
    }
    let mut b = Build { m, lod, layer: code(DRAGONFLY, true, 0), uv: [0.0; 2] };
    b.tube(&[(Vec3::new(0.0, 0.0, 0.040), 0.003), (Vec3::new(0.0, 0.0, 0.034), 0.0065), (Vec3::new(0.0, 0.0, 0.024), 0.0075), (Vec3::new(0.0, 0.0, 0.010), 0.0065), (Vec3::new(0.0, 0.0, -0.002), 0.0035), (Vec3::new(0.0, 0.0, -0.060), 0.0028), (Vec3::new(0.0, 0.0, -0.066), 0.001)], 5, Vec3::new(0.10, 0.42, 0.62));
    let glass = Vec3::new(0.70, 0.76, 0.80);
    for side in [-1.0f32, 1.0] {
        b.layer = code(DRAGONFLY, false, if side < 0.0 { 1 } else { 2 });
        for (k, z) in [0.026f32, 0.012].iter().enumerate() {
            b.uv = [k as f32, 0.0];
            let (x0, x1, w) = (0.004 * side, 0.060 * side, 0.0075);
            b.fan(&[(Vec3::new(x0, 0.007, *z), glass), (Vec3::new(x0, 0.007, z - w * 0.6), glass), (Vec3::new(x1 * 0.6, 0.007, z - w * 1.3), glass), (Vec3::new(x1, 0.007, z - w * 0.6), glass * 0.8), (Vec3::new(x1, 0.007, z + w * 0.3), glass * 0.8), (Vec3::new(x1 * 0.5, 0.007, z + w * 0.5), glass)], Vec3::Y);
        }
    }
}

/// A firefly: a dark beetle whose tail end (part 1) the shader lights.
fn firefly(m: &mut Mesh, lod: u32) {
    if lod > 0 {
        return;
    }
    let mut b = Build { m, lod, layer: code(FIREFLY, false, 0), uv: [0.0; 2] };
    b.ellipsoid(Vec3::new(0.0, 0.0, 0.004), Vec3::new(0.0035, 0.003, 0.008), 0.0, 4, 3, &|_| Vec3::new(0.12, 0.10, 0.06));
    // (the lantern is drawn larger than the insect's own: a lit point blooms past its edge in the eye too)
    b.layer = code(FIREFLY, false, 1);
    b.ellipsoid(Vec3::new(0.0, -0.002, -0.006), Vec3::new(0.007, 0.006, 0.009), 0.0, 5, 3, &|_| Vec3::new(0.80, 1.0, 0.35));
}

/// A small fish of a shoal (roach, minnow): dark back, silver flank, the tail (part 1) beats.
fn fish(m: &mut Mesh, lod: u32) {
    if lod > 0 {
        return;
    }
    let back = Vec3::new(0.05, 0.06, 0.05);
    let side = Vec3::new(0.30, 0.31, 0.29);
    let mut b = Build { m, lod, layer: code(FISH, true, 0), uv: [0.0; 2] };
    b.ellipsoid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.011, 0.020, 0.062), 0.0, 6, 5, &|u| side.lerp(back, smoothstep(-0.1, 0.5, u.y)));
    b.fan(&[(Vec3::new(0.0, 0.016, 0.004), back), (Vec3::new(0.0, 0.020, 0.018), back), (Vec3::new(0.0, 0.034, -0.012), back), (Vec3::new(0.0, 0.017, -0.020), back)], Vec3::X);
    b.layer = code(FISH, true, 1);
    b.uv = [0.0, -0.045];
    b.fan(&[(Vec3::new(0.0, 0.0, -0.052), back), (Vec3::new(0.0, 0.020, -0.085), back), (Vec3::new(0.0, 0.002, -0.074), back), (Vec3::new(0.0, -0.016, -0.085), back)], Vec3::X);
}

fn bird(m: &mut Mesh, lod: u32) {
    let (nu, nv) = if lod == 0 { (8, 6) } else { (5, 3) };
    let back = Vec3::new(0.30, 0.23, 0.15);
    let belly = Vec3::new(0.58, 0.50, 0.40);
    // the whole bird tips forward to peck, about its hips: the pivot rides in the uv
    let mut b = Build { m, lod, layer: code(BIRD, true, 1), uv: [0.05, 0.0] };
    b.ellipsoid(Vec3::new(0.0, 0.078, 0.0), Vec3::new(0.036, 0.034, 0.062), -0.35, nu, nv, &|u| belly.lerp(back, smoothstep(-0.3, 0.4, u.y)));
    b.ellipsoid(Vec3::new(0.0, 0.122, 0.052), Vec3::splat(0.026), 0.0, nu.min(6), nv.min(4), &|u| belly.lerp(back * 0.8, smoothstep(-0.5, 0.1, u.y)));
    // tail
    b.fan(&[(Vec3::new(0.0, 0.068, -0.045), back * 0.7), (Vec3::new(-0.016, 0.066, -0.05), back * 0.7), (Vec3::new(-0.022, 0.060, -0.125), back * 0.5), (Vec3::new(0.022, 0.060, -0.125), back * 0.5), (Vec3::new(0.016, 0.066, -0.05), back * 0.7)], Vec3::Y);
    // wings, folded away into the body until the bird flies (the shader opens and beats them)
    for (side, part) in [(-1.0f32, 2), (1.0, 3)] {
        b.layer = code(BIRD, true, part);
        let w = |x: f32, z: f32| Vec3::new(x * side, 0.095, z);
        b.fan(&[(w(0.02, 0.0), back), (w(0.02, 0.03), back), (w(0.10, 0.025), back * 0.8), (w(0.15, -0.015), back * 0.45), (w(0.10, -0.05), back * 0.6), (w(0.02, -0.04), back)], Vec3::Y);
    }
    if lod == 0 {
        b.layer = code(BIRD, false, 1);
        b.tube(&[(Vec3::new(0.0, 0.120, 0.074), 0.008), (Vec3::new(0.0, 0.116, 0.102), 0.001)], 4, Vec3::new(0.70, 0.56, 0.18));
        b.layer = code(BIRD, false, 0);
        for x in [-0.014f32, 0.014] {
            b.tube(&[(Vec3::new(x, 0.055, 0.0), 0.003), (Vec3::new(x, 0.0, 0.006), 0.003)], 3, Vec3::new(0.45, 0.32, 0.24));
        }
    }
}

fn duck(m: &mut Mesh, lod: u32) {
    let (nu, nv) = if lod == 0 { (10, 8) } else { (6, 4) };
    let grey = Vec3::new(0.62, 0.60, 0.57);
    let green = Vec3::new(0.04, 0.20, 0.11);
    let mut b = Build { m, lod, layer: code(DUCK, true, 0), uv: [0.0; 2] };
    // a drake: chestnut breast, grey flanks, darker back, black stern (the shader turns half of them into hens)
    b.ellipsoid(Vec3::new(0.0, 0.035, -0.02), Vec3::new(0.105, 0.085, 0.21), -0.06, nu, nv, &|u| {
        let c = grey.lerp(Vec3::new(0.40, 0.36, 0.31), smoothstep(0.35, 0.8, u.y));
        let c = c.lerp(Vec3::new(0.27, 0.14, 0.08), smoothstep(0.45, 0.75, u.z));
        c.lerp(Vec3::splat(0.05), smoothstep(-0.70, -0.88, u.z))
    });
    b.fan(&[(Vec3::new(0.0, 0.115, -0.275), Vec3::splat(0.85)), (Vec3::new(-0.05, 0.075, -0.19), Vec3::splat(0.7)), (Vec3::new(0.0, 0.085, -0.17), Vec3::splat(0.3)), (Vec3::new(0.05, 0.075, -0.19), Vec3::splat(0.7))], Vec3::Y);
    // neck and head turn about the foot of the neck
    b.layer = code(DUCK, true, 1);
    b.uv = [0.08, 0.13];
    let sides = if lod == 0 { 6 } else { 4 };
    b.tube(&[(Vec3::new(0.0, 0.065, 0.120), 0.050), (Vec3::new(0.0, 0.104, 0.142), 0.038)], sides, Vec3::new(0.27, 0.14, 0.08));
    if lod == 0 {
        // the white collar
        b.tube(&[(Vec3::new(0.0, 0.102, 0.141), 0.0385), (Vec3::new(0.0, 0.114, 0.146), 0.036)], sides, Vec3::splat(0.85));
    }
    b.tube(&[(Vec3::new(0.0, 0.112, 0.145), 0.035), (Vec3::new(0.0, 0.140, 0.156), 0.031), (Vec3::new(0.0, 0.168, 0.166), 0.030)], sides, green);
    b.ellipsoid(Vec3::new(0.0, 0.190, 0.182), Vec3::new(0.037, 0.037, 0.051), 0.0, nu.min(8), nv.min(6), &|_| green);
    // (the bill is recoloured on a hen too)
    b.ellipsoid(Vec3::new(0.0, 0.176, 0.246), Vec3::new(0.021, 0.009, 0.034), 0.12, if lod == 0 { 6 } else { 4 }, if lod == 0 { 4 } else { 2 }, &|_| Vec3::new(0.74, 0.60, 0.12));
    // wings, folded away until a duck flushes: grey-brown with the blue speculum and white bars
    let wing = Vec3::new(0.42, 0.39, 0.35);
    let spec = Vec3::new(0.12, 0.18, 0.55);
    for (side, part) in [(-1.0f32, 2), (1.0, 3)] {
        b.layer = code(DUCK, false, part);
        let w = |x: f32, z: f32| Vec3::new(x * side, 0.10, z);
        b.fan(&[(w(0.07, 0.0), wing), (w(0.07, 0.06), wing), (w(0.22, 0.07), wing), (w(0.40, 0.0), wing * 0.7), (w(0.30, -0.08), spec), (w(0.16, -0.09), spec), (w(0.07, -0.06), wing)], Vec3::Y);
    }
}

fn heron(m: &mut Mesh, lod: u32) {
    let (nu, nv) = if lod == 0 { (9, 7) } else { (5, 4) };
    let sides = if lod == 0 { 5 } else { 3 };
    let grey = Vec3::new(0.52, 0.56, 0.62);
    let mut b = Build { m, lod, layer: code(HERON, false, 0), uv: [0.0; 2] };
    for x in [-0.03f32, 0.03] {
        b.tube(&[(Vec3::new(x, -0.05, 0.0), 0.008), (Vec3::new(x, 0.24, -0.012), 0.008), (Vec3::new(x * 1.2, 0.46, -0.03), 0.014)], sides.min(4), Vec3::new(0.42, 0.40, 0.24));
    }
    b.layer = code(HERON, true, 0);
    b.ellipsoid(Vec3::new(0.0, 0.56, -0.04), Vec3::new(0.085, 0.10, 0.215), -0.5, nu, nv, &|u| {
        let c = grey.lerp(Vec3::new(0.80, 0.80, 0.78), smoothstep(0.1, -0.6, u.y));
        c.lerp(Vec3::new(0.18, 0.20, 0.25), smoothstep(-0.55, -0.85, u.z))
    });
    // the neck, an S, sways about its foot
    b.layer = code(HERON, true, 1);
    b.uv = [0.64, 0.10];
    let white = Vec3::new(0.84, 0.84, 0.82);
    b.tube(&[(Vec3::new(0.0, 0.62, 0.10), 0.036), (Vec3::new(0.0, 0.72, 0.065), 0.026), (Vec3::new(0.0, 0.82, 0.085), 0.021), (Vec3::new(0.0, 0.90, 0.125), 0.021), (Vec3::new(0.0, 0.935, 0.145), 0.022)], sides, white);
    b.ellipsoid(Vec3::new(0.0, 0.945, 0.158), Vec3::new(0.023, 0.025, 0.044), 0.1, nu.min(7), nv.min(5), &|u| white.lerp(Vec3::splat(0.08), smoothstep(0.25, 0.5, u.y) * smoothstep(0.5, 0.0, u.z)));
    b.layer = code(HERON, false, 1);
    b.tube(&[(Vec3::new(0.0, 0.942, 0.19), 0.012), (Vec3::new(0.0, 0.925, 0.33), 0.001)], sides.min(4), Vec3::new(0.80, 0.60, 0.14));
}

/// A deer, grazing or with its head up (the shader moves neck, head, ears, tail and legs). The same rig is every
/// grazer: the shader stretches it into an antelope or a bison and paints the coat. The vertex colour is not a
/// colour here but a pattern: r = the pale underside, g = the white of rump and tail, b = the dark of muzzle,
/// hooves and lower legs; the coat itself comes from the kind (`fauna_pose`, sp 6).
fn deer(m: &mut Mesh, lod: u32) {
    let (nu, nv) = if lod == 0 { (10, 8) } else { (6, 4) };
    let sides = if lod == 0 { 6 } else { 4 };
    let coat = Vec3::ZERO;
    let pale = Vec3::X;
    let white = Vec3::Y;
    let dark = Vec3::Z;
    let mut b = Build { m, lod, layer: code(DEER, true, 0), uv: [0.0; 2] };
    // trunk: ribcage and haunch
    b.ellipsoid(Vec3::new(0.0, 0.84, 0.17), Vec3::new(0.17, 0.21, 0.37), 0.0, nu, nv, &|u| coat.lerp(pale, smoothstep(-0.45, -0.9, u.y)));
    b.ellipsoid(Vec3::new(0.0, 0.86, -0.25), Vec3::new(0.175, 0.215, 0.31), 0.0, nu, nv, &|u| coat.lerp(pale, smoothstep(-0.45, -0.9, u.y)).lerp(white, smoothstep(-0.62, -0.86, u.z) * smoothstep(0.75, 0.1, u.y.abs())));
    // legs (one part each, swung at the hip): upper limb, cannon, hoof
    for (k, (x, z, hind)) in [(-0.10f32, 0.36f32, false), (0.10, 0.36, false), (-0.11, -0.40, true), (0.11, -0.40, true)].into_iter().enumerate() {
        let knee = if hind { Vec3::new(x, 0.42, z - 0.10) } else { Vec3::new(x, 0.42, z + 0.01) };
        let top = if hind { Vec3::new(x, 0.78, z + 0.04) } else { Vec3::new(x, 0.74, z) };
        b.layer = code(DEER, true, 4 + k as u32);
        b.uv = [top.y, top.z];
        let lower = dark * 0.35;
        b.tube(&[(top, if hind { 0.085 } else { 0.065 }), ((top + knee) * 0.5 + Vec3::new(0.0, 0.0, if hind { 0.02 } else { 0.0 }), if hind { 0.050 } else { 0.042 }), (knee, 0.028)], sides.min(5), Vec3::ZERO);
        b.tube(&[(knee, 0.028), (Vec3::new(x, 0.07, z - if hind { 0.03 } else { 0.0 }), 0.020), (Vec3::new(x, 0.0, z - if hind { 0.02 } else { -0.01 }), 0.024)], sides.min(5), lower);
        if lod == 0 {
            b.tube(&[(Vec3::new(x, 0.075, z - if hind { 0.03 } else { 0.0 }), 0.022), (Vec3::new(x, 0.0, z - if hind { 0.02 } else { -0.01 }), 0.025)], 4, dark);
        }
    }
    // tail: brown above, white below
    b.layer = code(DEER, true, 3);
    b.uv = [0.95, -0.56];
    b.tube(&[(Vec3::new(0.0, 0.95, -0.55), 0.030), (Vec3::new(0.0, 0.88, -0.60), 0.024), (Vec3::new(0.0, 0.81, -0.61), 0.008)], 4, white * 0.5);
    // neck and head hinge at the shoulders (the pose is the head-up one; grazing swings it down)
    b.layer = code(DEER, true, 1);
    b.uv = [0.93, 0.44];
    b.tube(&[(Vec3::new(0.0, 0.88, 0.40), 0.145), (Vec3::new(0.0, 1.02, 0.54), 0.105), (Vec3::new(0.0, 1.15, 0.63), 0.080), (Vec3::new(0.0, 1.24, 0.67), 0.070)], sides, coat);
    // the head hinges again at the poll, so a grazing muzzle reaches the ground and an alert head is level
    b.layer = code(DEER, true, 2);
    b.ellipsoid(Vec3::new(0.0, 1.28, 0.73), Vec3::new(0.065, 0.075, 0.105), 0.25, nu.min(8), nv.min(6), &|_| coat);
    b.ellipsoid(Vec3::new(0.0, 1.235, 0.85), Vec3::new(0.040, 0.045, 0.085), 0.30, nu.min(6), nv.min(4), &|u| coat.lerp(dark, smoothstep(0.55, 0.9, u.z)));
    for side in [-1.0f32, 1.0] {
        b.fan(&[(Vec3::new(0.05 * side, 1.33, 0.68), coat), (Vec3::new(0.075 * side, 1.36, 0.64), coat), (Vec3::new(0.135 * side, 1.45, 0.63), dark * 0.5), (Vec3::new(0.085 * side, 1.38, 0.69), pale)], Vec3::new(0.0, 0.3, 1.0));
    }
    // What only some grazers wear, all riding on the head (the shader shows each on its own kind):
    // a stag's antlers, a bison's short curved horns and beard, a gazelle's ringed lyre horns.
    for side in [-1.0f32, 1.0] {
        let v = |x: f32, y: f32, z: f32| Vec3::new(x * side, y, z);
        b.layer = code(DEER, true, 8);
        if lod == 0 {
            b.tube(&[(v(0.035, 1.345, 0.685), 0.014), (v(0.09, 1.44, 0.64), 0.012), (v(0.15, 1.54, 0.66), 0.010), (v(0.16, 1.63, 0.72), 0.008), (v(0.13, 1.70, 0.78), 0.004)], 3, Vec3::ZERO);
            b.tube(&[(v(0.075, 1.41, 0.648), 0.008), (v(0.08, 1.45, 0.76), 0.003)], 3, Vec3::ZERO);
            b.tube(&[(v(0.15, 1.55, 0.665), 0.007), (v(0.155, 1.67, 0.625), 0.003)], 3, Vec3::ZERO);
        } else {
            b.tube(&[(v(0.035, 1.345, 0.685), 0.016), (v(0.15, 1.54, 0.66), 0.012), (v(0.13, 1.70, 0.78), 0.005)], 3, Vec3::ZERO);
        }
        b.layer = code(DEER, true, 9);
        b.tube(&[(v(0.05, 1.32, 0.70), 0.018), (v(0.11, 1.32, 0.70), 0.014), (v(0.15, 1.36, 0.71), 0.009), (v(0.14, 1.41, 0.73), 0.003)], if lod == 0 { 4 } else { 3 }, Vec3::ZERO);
        b.layer = code(DEER, true, 10);
        if lod == 0 {
            b.tube(&[(v(0.025, 1.345, 0.69), 0.014), (v(0.04, 1.42, 0.655), 0.012), (v(0.05, 1.50, 0.64), 0.009), (v(0.04, 1.57, 0.65), 0.006), (v(0.03, 1.61, 0.675), 0.002)], 3, Vec3::ZERO);
        } else {
            b.tube(&[(v(0.025, 1.345, 0.69), 0.016), (v(0.05, 1.50, 0.64), 0.011), (v(0.03, 1.61, 0.675), 0.003)], 3, Vec3::ZERO);
        }
    }
    b.layer = code(DEER, true, 11);
    b.ellipsoid(Vec3::new(0.0, 1.17, 0.75), Vec3::new(0.035, 0.07, 0.04), 0.0, nu.min(6), nv.min(4), &|_| dark);
    // A bison's own trunk (in place of the deer's two ellipsoids, which no stretching makes into one): deepening
    // from a small rump to a deep chest, the back rising in one line to the hump over the shoulders.
    b.layer = code(DEER, true, 12);
    b.uv = [0.0; 2];
    let ring: [(f32, f32, f32); 10] = [(-0.90, 0.86, 0.03), (-0.86, 0.85, 0.17), (-0.74, 0.83, 0.25), (-0.50, 0.81, 0.29), (-0.20, 0.80, 0.33), (0.12, 0.80, 0.38), (0.42, 0.79, 0.39), (0.66, 0.77, 0.33), (0.80, 0.76, 0.20), (0.86, 0.76, 0.03)];
    let pts: Vec<(Vec3, f32)> = ring.iter().map(|&(z, y, r)| (Vec3::new(0.0, y, z), r)).collect();
    b.tube(&pts, if lod == 0 { 9 } else { 6 }, Vec3::ZERO);
    b.ellipsoid(Vec3::new(0.0, 0.95, 0.30), Vec3::new(0.23, 0.41, 0.55), 0.0, nu.min(8), nv.min(6), &|_| Vec3::ZERO);
}

/// The two meshes of the archetype (near, far): every animal in one, told apart by the vertex layer.
pub fn meshes() -> Vec<Mesh> {
    (0..2)
        .map(|lod| {
            let mut m = Mesh::default();
            butterfly(&mut m, lod);
            dragonfly(&mut m, lod);
            firefly(&mut m, lod);
            fish(&mut m, lod);
            bird(&mut m, lod);
            duck(&mut m, lod);
            heron(&mut m, lod);
            deer(&mut m, lod);
            m
        })
        .collect()
}

// ---------------------------------------------------------------- where they are

/// The `fauna_scale` dial of the body (1 without a flora block, 0 = no animals).
pub fn scale_of(body: &BodyData) -> f32 {
    body.flora.as_ref().map(|f| f.rules.fauna_scale).unwrap_or(1.0)
}

/// What a place offers the animals, each 0..1 (or a little more in a lush variant).
#[derive(Clone, Copy, Debug, Default)]
pub struct Habitat {
    /// butterflies and other day-flying insects: warm, green, open or a glade, most among flowers
    pub insects: f32,
    /// dragonflies: warm water margins
    pub dragonflies: f32,
    /// fireflies: warm, humid meadows and the edges of woods
    pub fireflies: f32,
    /// shoals of small fish in shallow clear water
    pub fish: f32,
    /// flocks of small birds on open ground
    pub ground_birds: f32,
    /// ducks on calm water
    pub waterfowl: f32,
    /// herons and egrets on the shore
    pub waders: f32,
    /// deer: open woods and the forest edge
    pub herds: f32,
    /// herds of 10 to 40 on open grassland: antelope on savanna, bison on prairie and steppe
    pub grassland: f32,
    /// which grazer those herds are (`ANTELOPE`, `BISON`; 0 = none here)
    pub grazer: u32,
}

/// The habitat at a land or water point. `dens` is the forest density there.
pub fn habitat(body: &BodyData, p: WPos, up: Vec3, h: f32, slope: f32, dens: f32) -> Habitat {
    let ch = body.climate_height(h, up);
    let low = 1.0 - smoothstep(body.biome.treeline[0], body.biome.treeline[1], ch);
    if !body.biome.vegetation || low <= 0.0 {
        return Habitat::default();
    }
    let open = 1.0 - smoothstep(0.25, 0.6, dens);
    let Some(c) = body.climate.as_ref() else {
        // a body without biomes: temperate forest and meadow everywhere below the tree line
        return Habitat { insects: low * (0.2 + 0.8 * open), dragonflies: low, fish: low, ground_birds: low * open, waterfowl: low, waders: low, herds: low * smoothstep(0.1, 0.3, dens) * (1.0 - smoothstep(0.7, 0.95, dens)), ..Default::default() };
    };
    let cp = c.point(body, p, up, h);
    let alt = (h - body.zero_level()).max(0.0);
    let bs = c.sample(cp, alt, slope);
    let zw = (c.zonal_at(cp), c.azonal_weights(cp, alt, slope));
    let k = body.flora.as_ref().map(|f| f.at(Some(&zw)).variation).unwrap_or(1.0);
    let va = c.vary_at(zw.0, &zw.1, crate::biomes::Climate::variant(cp), k);
    // (lusher regions of a biome hum, sparse ones are quiet)
    let lush = va.under.clamp(0.3, 1.8);
    let thaw = (1.0 - bs.snow).clamp(0.0, 1.0);
    let warm = smoothstep(0.26, 0.42, cp.temp) * thaw;
    let mild = smoothstep(0.14, 0.28, cp.temp) * thaw;
    let green = smoothstep(0.2, 0.55, bs.grass_cover) * (1.0 - smoothstep(0.55, 0.85, bs.arid));
    let wet = bs.wet.max(bs.pools);
    Habitat {
        insects: low * warm * green * (0.2 + 0.8 * open) * lush,
        dragonflies: low * warm * (1.0 - 0.6 * smoothstep(0.5, 0.9, bs.arid)),
        fireflies: low * warm * smoothstep(0.45, 0.7, cp.moist) * (1.0 - smoothstep(0.3, 0.6, bs.arid)) * smoothstep(0.2, 0.5, bs.grass_cover) * (1.0 - smoothstep(0.55, 0.85, dens)) * lush.min(1.2),
        // (not in the brown water of bogs and marsh pools)
        fish: low * thaw * (1.0 - 0.85 * smoothstep(0.2, 0.6, bs.pools)) * (1.0 - 0.5 * smoothstep(0.4, 0.8, bs.wet)),
        // (they are seen where the sward is thin: a flock in deep grass is not there for the eye)
        ground_birds: low * mild * open * (0.35 + 0.65 * smoothstep(0.1, 0.4, bs.grass_cover + bs.scrub)) * (1.0 - 0.75 * smoothstep(0.55, 0.9, bs.grass_cover)) * (1.0 - 0.7 * smoothstep(0.7, 1.0, bs.sand)),
        waterfowl: low * mild * (1.0 - 0.6 * smoothstep(0.6, 0.9, bs.arid)),
        waders: low * warm * (0.6 + 0.4 * smoothstep(0.2, 0.6, wet)),
        // (deer keep to the woods: open stands, glades and the edge, not the bare plain nor the dark of a dense wood)
        herds: low * mild * green * smoothstep(0.1, 0.3, dens) * (1.0 - smoothstep(0.7, 0.95, dens)) * (1.0 - smoothstep(0.3, 0.6, wet)),
        // (savanna grass may be cured straw: these herds want cover of grass, green or not)
        grassland: low * mild * smoothstep(0.3, 0.6, bs.grass_cover) * (1.0 - smoothstep(0.08, 0.25, dens)) * (1.0 - smoothstep(0.3, 0.6, wet)) * (1.0 - smoothstep(0.8, 1.0, bs.arid)),
        grazer: match crate::biomes::BIOMES[zw.0].name {
            // (the open dry woodland of the tropics is the impala's country as much as the grass savanna)
            "savanna" | "semi_arid_shrubland" | "tropical_dry_forest" => ANTELOPE,
            "prairie" | "steppe" => BISON,
            _ => 0,
        },
    }
}

/// Share of the tree-layer cells that may hold a group of deer (times the woods there).
const DEER_CHANCE: f32 = 0.1;
/// Share of the tree-layer cells that may hold a herd of grazers (times the grassland there).
const HERD_CHANCE: f32 = 0.01;

/// Whether water at `w` (body frame) is sheltered: land within 200 m in at least six of eight directions, as
/// round a lake, a lagoon or a narrow bay; a straight open coast has it in four or five.
fn sheltered(body: &BodyData, w: glam::DVec3, frame: &glam::DMat3, stamps: &[Stamp]) -> bool {
    let (ex, ez) = (*frame * glam::DVec3::X, *frame * glam::DVec3::Z);
    let mut land = 0;
    for k in 0..8 {
        let a = k as f64 * std::f64::consts::TAU / 8.0;
        let o = ex * a.cos() + ez * a.sin();
        if [50.0, 110.0, 200.0].iter().any(|r| {
            let d = (w + o * *r).normalize();
            let (h, rv) = body.height_river(WPos::from_d(d * body.radius), d.as_vec3(), stamps);
            h > rv.wl
        }) {
            land += 1;
        }
        // (stop as soon as the answer is known)
        if land >= 6 {
            return true;
        }
        if land + (7 - k) < 6 {
            return false;
        }
    }
    false
}

/// Lattice of a tile layer for the animals: (cells per tile edge, chance that a cell is looked at, at scale 1).
fn lattice(layer: u8) -> (i32, f32) {
    match layer {
        0 => (8, 0.16),  // 16 m cells: a group of ducks, a heron, a few deer
        1 => (4, 0.09),  // 16 m cells: a flock of ground birds
        _ => (4, 0.32),  // 4 m cells: one butterfly or dragonfly
    }
}

/// The animals of one tile, added to `out` (same tile frame as the plants).
pub fn place(key: TileKey, depth: u32, body: &BodyData, stamps: &[Stamp], out: &mut Vec<Instance>) {
    let k = scale_of(body);
    if k <= 0.0 || key.layer > 2 || !body.biome.vegetation {
        return;
    }
    let (n, gate) = lattice(key.layer);
    let gate = (gate * k).min(1.0);
    let face = key.face as usize;
    let radius = body.radius;
    let geo = tile_geo(face, depth, key.x, key.y, radius);
    let inv = geo.frame.transpose();
    let s = 2.0 / (1u64 << depth) as f64;
    let cell_uv = s / n as f64;
    let (u_lo, v_lo) = (-1.0 + key.x as f64 * s, -1.0 + key.y as f64 * s);
    let seed = body.seed ^ 0xfa00_17a5 ^ (key.layer as u32).wrapping_mul(0x9e37) ^ (face as u32 + 1).wrapping_mul(0x85eb_ca6b);
    let (gx0, gy0) = (key.x as i64 * n as i64, key.y as i64 * n as i64);
    for j in 0..n {
        for i in 0..n {
            let (gx, gy) = ((gx0 + i as i64) as i32, (gy0 + j as i64) as i32);
            let rnd = |q: u32| (procgen::hash3(gx, gy, key.layer as i32, seed ^ q) >> 8) as f32 * (1.0 / 16_777_216.0);
            // (one number decides: first against the most any place could hold, then against what this one does)
            let r0 = rnd(1);
            if r0 >= gate {
                continue;
            }
            let dir = crate::terrain::cube_dir(face, u_lo + (i as f64 + rnd(2) as f64) * cell_uv, v_lo + (j as f64 + rnd(3) as f64) * cell_uv);
            let up = dir.as_vec3();
            let p = WPos::from_d(dir * radius);
            let (h, river) = body.height_river(p, up, stamps);
            let wl = river.wl;
            if procgen::cleared(p, stamps) {
                continue;
            }
            let water = body.has_water && h < wl;
            let depth_m = wl - h;
            let local = |hh: f32| (inv * (dir * (radius + hh as f64) - geo.origin)).as_vec3();
            let push = |inst: Instance, out: &mut Vec<Instance>| {
                if out.len() < TILE_CAP {
                    out.push(inst);
                }
            };
            // (slope and forest only where they are needed: each costs heights)
            let land = |slope: f32| {
                let dens = body.forest_density_wl(p, up, h, slope, body.biome_at(p, up, h, slope).as_ref(), wl);
                habitat(body, p, up, h, slope, dens)
            };
            match key.layer {
                2 => {
                    if water && depth_m > 0.4 && depth_m < 2.5 {
                        // a shoal of small fish in the shallows (deeper than wading depth, clear of the weed)
                        let hab = habitat(body, p, up, h, 0.0, 0.0);
                        if r0 < gate * 0.45 * hab.fish * smoothstep(0.4, 0.8, depth_m) {
                            let c = local(wl - (depth_m * 0.3).clamp(0.15, 0.35));
                            let count = 4 + (rnd(6) * 9.0) as u32;
                            for b in 0..count {
                                let (a, d) = (rnd(16 + b) * std::f32::consts::TAU, 0.15 + 0.7 * rnd(40 + b).sqrt());
                                push(instance(c + Vec3::new(a.cos() * d, -0.06 * rnd(90 + b), a.sin() * d), FISH, rnd(8), 1.1 + 0.7 * rnd(64 + b)), out);
                            }
                        }
                    } else if body.has_water && depth_m > -0.6 && depth_m < 0.5 {
                        // the water's edge: a dragonfly patrols it
                        let hab = habitat(body, p, up, h, 0.0, 0.0);
                        if r0 < gate * 0.6 * hab.dragonflies {
                            push(instance(local(h.max(wl)), DRAGONFLY, rnd(4), 0.9 + 0.3 * rnd(5)), out);
                        }
                    } else if !water && h > wl + 0.6 {
                        let hab = land(0.0);
                        // most among the flowers (the same patches the flowers grow in, see forest.rs)
                        let flowers = smoothstep(0.50, 0.68, procgen::fbm3(p, 15, 8, 2, body.seed ^ 0xe2) * 0.5 + 0.5);
                        if r0 < gate * hab.insects * (0.22 + 0.78 * flowers) {
                            push(instance(local(h), BUTTERFLY, rnd(4), 1.0 + 0.4 * rnd(5)), out);
                        }
                        // fireflies, a few to a cell (they only light up at dusk and at night: see the shader)
                        if rnd(9) < 0.9 * hab.fireflies {
                            for b in 0..3 + (rnd(10) * 5.0) as u32 {
                                push(instance(local(h) + Vec3::new(rnd(16 + b) * 3.0 - 1.5, 0.0, rnd(40 + b) * 3.0 - 1.5), FIREFLY, rnd(64 + b), 1.0), out);
                            }
                        }
                    }
                }
                1 => {
                    if water || h < wl + 0.4 {
                        continue;
                    }
                    let nrm = body.normal_dir(dir, stamps, 1.0);
                    let slope = 1.0 - nrm.dot(up);
                    if slope > 0.06 {
                        continue;
                    }
                    if r0 >= gate * land(slope).ground_birds {
                        continue;
                    }
                    let nl = (inv * nrm.as_dvec3()).as_vec3();
                    let c = local(h);
                    let count = 4 + (rnd(6) * 6.0) as u32;
                    for b in 0..count {
                        let (a, d) = (rnd(16 + b) * std::f32::consts::TAU, 0.4 + 2.4 * rnd(40 + b).sqrt());
                        let o = Vec2::new(a.cos(), a.sin()) * d;
                        // (the ground under the flock is taken as the plane at its middle)
                        push(instance(c + Vec3::new(o.x, -(nl.x * o.x + nl.z * o.y) / nl.y.max(0.5), o.y), BIRD, rnd(64 + b), 1.45 + 0.35 * rnd(90 + b)), out);
                    }
                }
                _ => {
                    if water && depth_m > 0.3 && depth_m < 5.0 {
                        // calm water: lakes, rivers where they have reached the lowland, and sheltered bays and
                        // lagoons; not the open sea
                        if river.wl > body.sea_level + 6.0 {
                            continue;
                        }
                        let hab = habitat(body, p, up, h, 0.0, 0.0);
                        if r0 >= gate * 0.7 * hab.waterfowl {
                            continue;
                        }
                        let on_river = river.d < 60.0 && river.wl > body.sea_level + 0.05;
                        if !on_river && !sheltered(body, dir * radius, &geo.frame, stamps) {
                            continue;
                        }
                        let c = local(wl);
                        let count = 2 + (rnd(6) * rnd(7) * 7.0) as u32;
                        for b in 0..count {
                            let (a, d) = (rnd(16 + b) * std::f32::consts::TAU, 0.6 + 4.5 * rnd(40 + b).sqrt());
                            push(instance(c + Vec3::new(a.cos() * d, 0.0, a.sin() * d), DUCK, rnd(64 + b), 0.92 + 0.16 * rnd(90 + b)), out);
                        }
                    } else if body.has_water && depth_m > -0.35 && depth_m < 0.25 {
                        // the shore itself, or ankle-deep: a heron stands and waits
                        let hab = habitat(body, p, up, h, 0.0, 0.0);
                        if r0 < gate * hab.waders {
                            push(instance(local(h), HERON, rnd(4), 0.9 + 0.25 * rnd(5)), out);
                        }
                    } else if !water && h > wl + 1.0 {
                        if r0 >= gate * DEER_CHANCE && r0 < gate * (DEER_CHANCE + HERD_CHANCE) {
                            // a herd on open grassland: antelope or bison, 10 to 40, each on the ground where it stands
                            let nrm = body.normal_dir(dir, stamps, 2.0);
                            let slope = 1.0 - nrm.dot(up);
                            let hab = land(slope);
                            if slope > 0.07 || hab.grazer == 0 || (r0 - gate * DEER_CHANCE) >= gate * HERD_CHANCE * hab.grassland {
                                continue;
                            }
                            let count = 10 + (rnd(6) * rnd(7) * 31.0) as u32;
                            let spread = 7.0 + 0.9 * count as f32;
                            let facing = rnd(8);
                            let c = local(h);
                            for b in 0..count {
                                let (a, d) = (rnd(200 + b) * std::f32::consts::TAU, spread * rnd(300 + b).sqrt());
                                let lp = c + Vec3::new(a.cos() * d, 0.0, a.sin() * d);
                                let wd = (geo.origin + geo.frame * lp.as_dvec3()).normalize();
                                let (hm, rm) = body.height_river(WPos::from_d(wd * radius), wd.as_vec3(), stamps);
                                if hm < rm.wl + 0.3 || procgen::cleared(WPos::from_d(wd * radius), stamps) {
                                    continue;
                                }
                                let lm = (inv * (wd * (radius + hm as f64) - geo.origin)).as_vec3();
                                let size = if hab.grazer == BISON { 1.12 + 0.22 * rnd(400 + b) } else { 0.74 + 0.16 * rnd(400 + b) };
                                push(grazer(lm, hab.grazer, facing + (rnd(500 + b) - 0.5) * 0.4, size), out);
                            }
                            continue;
                        }
                        // deer: a few together, in open woods and at the edge of the trees
                        if r0 >= gate * DEER_CHANCE {
                            continue;
                        }
                        let nrm = body.normal_dir(dir, stamps, 2.0);
                        let slope = 1.0 - nrm.dot(up);
                        if slope > 0.05 || r0 >= gate * DEER_CHANCE * land(slope).herds {
                            continue;
                        }
                        let nl = (inv * nrm.as_dvec3()).as_vec3();
                        let c = local(h);
                        let count = 2 + (rnd(6) * 5.0) as u32;
                        let facing = rnd(8);
                        for b in 0..count {
                            let (a, d) = (rnd(16 + b) * std::f32::consts::TAU, 1.5 + 7.0 * rnd(40 + b).sqrt());
                            let o = Vec2::new(a.cos(), a.sin()) * d;
                            // (a herd mostly faces one way; hinds and young are smaller)
                            push(instance(c + Vec3::new(o.x, -(nl.x * o.x + nl.z * o.y) / nl.y.max(0.5), o.y), DEER, facing + (rnd(64 + b) - 0.5) * 0.35, 0.78 + 0.3 * rnd(90 + b)), out);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instances_carry_their_species() {
        for (code, _) in SPECIES {
            let sp = mesh_species(code);
            let i = if sp == DEER { grazer(Vec3::new(1.0, 2.0, 3.0), code, 0.37, 1.1) } else { instance(Vec3::new(1.0, 2.0, 3.0), sp, 0.37, 1.1) };
            assert_eq!(species_of(&i), Some(sp));
            assert_eq!(kind_of(&i), Some(code));
            assert_eq!(i.arch(), ARCH_FAUNA);
            assert!((i.scale() - 1.1).abs() < 0.06 && (i.yaw() - 0.37 * std::f32::consts::TAU).abs() < 0.11);
        }
        assert_eq!(species_of(&Instance::new(Vec3::ZERO, 0, 0.0, 1.0)), None);
    }

    /// Every animal is in both meshes that need it, and every vertex says whose it is.
    #[test]
    fn meshes_hold_every_animal() {
        let m = meshes();
        assert_eq!(m.len(), 2);
        for (lod, mesh) in m.iter().enumerate() {
            let mut seen = [0usize; 8];
            for v in &mesh.vertices {
                assert_eq!(v.flags & 0xff, MAT_FAUNA);
                assert_eq!((v.flags >> 16) & 15, lod as u32);
                assert!(v.pos.iter().all(|c| c.is_finite()));
                assert!(v.color >> 24 == 0, "no wind on animals");
                seen[((v.flags >> 25) & 7) as usize] += 1;
            }
            assert!(mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
            for (code, name) in SPECIES {
                let sp = mesh_species(code);
                let need = lod == 0 || !matches!(sp, BUTTERFLY | DRAGONFLY | FIREFLY | FISH);
                assert_eq!(seen[sp as usize] > 0, need, "{name} in LOD {lod}");
            }
            println!("fauna LOD {lod}: {} vertices, {} triangles, per animal {:?}", mesh.vertices.len(), mesh.triangles(), seen);
        }
        assert!(m[1].triangles() * 2 < m[0].triangles());
        // nothing reaches past the culling sphere when it stands still
        let (lo, hi) = m[0].bounds();
        assert!(lo.min_element() > -BOUND_RADIUS * 0.5 && hi.max_element() < BOUND_RADIUS * 0.5);
    }
}
