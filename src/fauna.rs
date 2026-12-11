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
/// The large animals are all species `DEER` (one rig of moving parts, drawn with one of three builds: the deer's,
/// the bison's or the hunter's); which kind is in four more instance bits, and the census counts them under these
/// codes (8 + kind; kind 0 is the deer itself, counted as `DEER`).
pub const ANTELOPE: u32 = 9;
pub const BISON: u32 = 10;
/// red deer and elk of the northern woods: big, dark-necked, with wide antlers
pub const ELK: u32 = 11;
/// small deer of tropical forest, with spike antlers
pub const SMALL_DEER: u32 = 12;
/// striped grazers of the savanna (the horse build)
pub const ZEBRA: u32 = 13;
/// the savanna's bearded, cow-horned herds (the bison build, slimmer and long-legged)
pub const WILDEBEEST: u32 = 14;
/// wild asses of the deserts (the horse build, dun)
pub const WILD_ASS: u32 = 15;
/// musk-oxen of the tundra (the bison build, low, all skirt of wool, horns hooked down)
pub const MUSK_OX: u32 = 16;
/// caribou of tundra and taiga: antlers on most, pale neck
pub const CARIBOU: u32 = 17;
/// mountain goats on steep alpine slopes: stocky, white, short black horns
pub const MOUNTAIN_GOAT: u32 = 18;
/// wolves: packs in temperate woods, taiga, tundra and on the steppe, near the herds they hunt
pub const WOLF: u32 = 19;
/// big cats of the savanna, near the herds they hunt
pub const BIG_CAT: u32 = 20;
/// How many census codes there are (the arrays a census counts into; 8 is not used).
pub const CODES: usize = 21;
/// (census code, name) of every animal there is
pub const SPECIES: [(u32, &str); 20] = [
    (BUTTERFLY, "butterfly"),
    (DRAGONFLY, "dragonfly"),
    (FIREFLY, "firefly"),
    (FISH, "fish"),
    (BIRD, "ground_bird"),
    (DUCK, "duck"),
    (HERON, "heron"),
    (DEER, "deer"),
    (ANTELOPE, "antelope"),
    (BISON, "bison"),
    (ELK, "elk"),
    (SMALL_DEER, "small_deer"),
    (ZEBRA, "zebra"),
    (WILDEBEEST, "wildebeest"),
    (WILD_ASS, "wild_ass"),
    (MUSK_OX, "musk_ox"),
    (CARIBOU, "caribou"),
    (MOUNTAIN_GOAT, "mountain_goat"),
    (WOLF, "wolf"),
    (BIG_CAT, "big_cat"),
];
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

/// A large animal of census code `code` (`DEER`, `ANTELOPE` ... `BIG_CAT`): the deer rig with the kind in bits 15-18.
pub fn grazer(pos: Vec3, code: u32, yaw01: f32, scale: f32) -> Instance {
    let mut i = instance(pos, DEER, yaw01, scale);
    i.packed |= (code.saturating_sub(8) & 15) << 15;
    // (not a young one unless marked so: see `young`)
    i.pos[1] = f32::from_bits(i.pos[1].to_bits() & !1);
    i
}

/// Ties a herd and the hunters that stalk it together: both carry where the hunters lie up from the middle of the
/// herd, in bits 19-25 (`hunt_bits`; 0 = no hunt). The shader times the stalks and chases from these bits, so the
/// herd bolts when its hunters charge. `rise`: how far (m) the ground climbs along the way this one goes in the
/// hunt (a hunter from where it lies up to the middle of the herd, one of the herd over its 45 m flight), which the
/// shader follows in a straight line; it rides in the yaw bits (6-11, in quarter metres), which a large animal does
/// not use (it faces the way it walks).
pub fn hunted(mut i: Instance, bits: u32, rise: f32) -> Instance {
    i.packed |= (bits & 127) << 19;
    if bits != 0 {
        let r = ((rise * 4.0).round() + 32.0).clamp(0.0, 63.0) as u32;
        i.packed = (i.packed & !(63 << 6)) | (r << 6);
    }
    i
}

/// Marks a hunted herd's animal as its straggler or not, in the lowest bit of its position's x (a ten-millionth of
/// a metre or so): one chase in five ends in a kill (veg.wgsl gz_kill) and the straggler is the one run down.
/// Every member of a hunted herd is marked one way or the other, so a stray bit never makes a second prey.
pub fn prey(mut i: Instance, straggler: bool) -> Instance {
    let b = i.pos[0].to_bits();
    i.pos[0] = f32::from_bits(if straggler { b | 1 } else { b & !1 });
    i
}

/// Where an animal of the savanna's herds goes in the tropical dry season, in the two lowest bits of its position's z
/// (as `prey`): `AWAY` from water its herd leaves as the dry season comes, `BY_WATER` it stays, `DRY_ONLY` it has
/// come in to the water for the dry season and is only there then (veg.wgsl fauna_pose).
pub const AWAY: u32 = 0;
pub const BY_WATER: u32 = 1;
pub const DRY_ONLY: u32 = 2;
pub fn water_mark(mut i: Instance, m: u32) -> Instance {
    let b = i.pos[2].to_bits();
    i.pos[2] = f32::from_bits((b & !3) | (m & 3));
    i
}

/// Marks an animal as this year's young (the lowest bit of its position's y): it is placed at an adult's side and
/// the shader draws it small, growing through the year, and only from the spring's births (veg.wgsl fauna_pose).
pub fn young(mut i: Instance) -> Instance {
    i.pos[1] = f32::from_bits(i.pos[1].to_bits() | 1);
    i
}

/// Whether an animal is a young one (see `young`).
#[cfg(test)]
pub fn is_young(i: &Instance) -> bool {
    i.pos[1].to_bits() & 1 == 1
}

/// Young at heel: in three herds in five, one adult in four has a young one at its side, `rnd` deciding.
const YOUNG_HERDS: f32 = 0.6;
const YOUNG_SHARE: f32 = 0.25;

/// An animal's `water_mark`.
#[cfg(test)]
pub fn water_mark_of(i: &Instance) -> u32 {
    i.pos[2].to_bits() & 3
}

/// Whether an animal is its herd's straggler (see `prey`).
#[cfg(test)]
pub fn is_prey(i: &Instance) -> bool {
    i.pos[0].to_bits() & 1 == 1
}

/// The hunt bits for hunters lying up `dist` metres (40 to 100, in steps of 20) from a herd's middle, towards
/// `angle01` (0..1 of a turn from +x towards +z, in 32 steps). Never 0.
pub fn hunt_bits(angle01: f32, dist: f32) -> (u32, Vec2) {
    let ai = ((angle01.rem_euclid(1.0) * 32.0) as u32).min(31);
    let mut di = (((dist - 40.0) / 20.0).ceil().max(0.0) as u32).min(3);
    // (0 means no hunt)
    if ai == 0 && di == 0 {
        di = 1;
    }
    let a = ai as f32 / 32.0 * std::f32::consts::TAU;
    (ai << 2 | di, Vec2::new(a.cos(), a.sin()) * (40.0 + 20.0 * di as f32))
}

/// Which build a kind of large animal is drawn with: 1 the deer's, 2 the bison's, 3 the hunter's.
pub fn build_of(code: u32) -> u32 {
    match code {
        BISON | WILDEBEEST | MUSK_OX => 2,
        WOLF | BIG_CAT => 3,
        _ => 1,
    }
}

/// How many leaves one tree's `leaf` instance lets fall (the shader moves each on its own).
pub const LEAVES: u32 = 12;

/// The falling leaves of one broadleaf tree at `pos` (tile frame, the foot of its trunk) whose autumn colour is
/// `hue` (`treegen::season_traits`: 0 yellow .. 1 russet). It rides on the butterfly's instance with bit 15 set and
/// the hue in bits 16-23; the shader says when each of its `LEAVES` is in the air (`leaf_cycle` in common.wgsl).
pub fn leaf(pos: Vec3, hue: f32, yaw01: f32) -> Instance {
    let mut i = instance(pos, BUTTERFLY, yaw01, 1.0);
    i.packed |= (1 << 15) | (((hue.clamp(0.0, 1.0) * 255.0) as u32) << 16);
    i
}

/// A mote of pollen, seed fluff or dust drifting near `pos` (the firefly's instance with bit 15 set).
pub fn mote(pos: Vec3, yaw01: f32) -> Instance {
    let mut i = instance(pos, FIREFLY, yaw01, 1.0);
    i.packed |= 1 << 15;
    i
}

/// Whether an instance is a falling leaf or a mote rather than an animal.
pub fn is_tiny(i: &Instance) -> bool {
    i.arch() == ARCH_FAUNA && (i.packed >> 15) & 1 == 1 && matches!((i.packed >> 12) & 7, BUTTERFLY | FIREFLY)
}

/// Which animal an instance is, if it is one (the species, which says the mesh).
pub fn species_of(i: &Instance) -> Option<u32> {
    (i.arch() == ARCH_FAUNA).then_some((i.packed >> 12) & 7)
}

/// The census code of an instance: its species, or for a grazer other than a deer 8 + its kind (leaves and motes
/// are not animals: None).
pub fn kind_of(i: &Instance) -> Option<u32> {
    if is_tiny(i) {
        return None;
    }
    let sp = species_of(i)?;
    let k = (i.packed >> 15) & 15;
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

    /// A tube whose colour changes along it: (centre, radius, colour).
    fn tube_col(&mut self, pts: &[(Vec3, f32, Vec3)], sides: u32) {
        let base = self.m.vertices.len() as u32;
        for (k, (p, r, c)) in pts.iter().enumerate() {
            let t = (pts[(k + 1).min(pts.len() - 1)].0 - pts[k.saturating_sub(1)].0).normalize_or_zero();
            let a = if t.x.abs() < 0.9 { t.cross(Vec3::X).normalize() } else { t.cross(Vec3::Z).normalize() };
            let b = t.cross(a);
            for i in 0..sides {
                let ph = std::f32::consts::TAU * i as f32 / sides as f32;
                let n = a * ph.cos() + b * ph.sin();
                self.v(*p + n * *r, n, *c);
            }
        }
        for k in 0..pts.len() as u32 - 1 {
            for i in 0..sides {
                let (a, b) = (base + k * sides + i, base + k * sides + (i + 1) % sides);
                self.m.quad(a, b, b + sides, a + sides);
            }
        }
    }

    /// A body through cross-sections `prof` (z, underside, back, half width), smoothed into `rings` x `around`
    /// vertices; `pow` below 1 flattens the flanks. `col` gets (z, height around the section -1..1).
    fn loft(&mut self, prof: &[[f32; 4]], res: (usize, u32), pow: f32, col: &dyn Fn(f32, f32) -> Vec3) {
        self.loft_in(prof, res, pow, col, (Vec3::ZERO, Vec3::Y, Vec3::Z));
    }

    /// `loft` in a frame of its own (origin, up, along): a section's heights are measured along `up` and its z along
    /// `along`, so a head can be lofted down its own slanting axis. Normals come from the surface itself (across
    /// the section and along the body), so the ends round off smoothly instead of showing flat facets.
    fn loft_in(&mut self, prof: &[[f32; 4]], (rings, around): (usize, u32), pow: f32, col: &dyn Fn(f32, f32) -> Vec3, (o, up, along): (Vec3, Vec3, Vec3)) {
        let ctrl: Vec<Vec3> = prof.iter().map(|r| Vec3::new(r[0], r[1], r[2])).collect();
        let wid: Vec<Vec3> = prof.iter().map(|r| Vec3::new(r[3], 0.0, 0.0)).collect();
        let zs = spline(&ctrl, rings);
        let ws = spline(&wid, rings);
        let side = up.cross(along).normalize();
        let n_ring = zs.len();
        let mut pts: Vec<(Vec3, Vec3, f32, f32)> = Vec::with_capacity(n_ring * around as usize);
        for (s, w) in zs.iter().zip(&ws) {
            let (z, lo, hi, w) = (s.x, s.y, s.z, w.x.max(0.005));
            let (mid, half) = ((lo + hi) * 0.5, ((hi - lo) * 0.5).max(0.005));
            for i in 0..around {
                let ph = std::f32::consts::TAU * i as f32 / around as f32;
                let (c, sn) = (ph.cos(), ph.sin());
                let cx = c.signum() * c.abs().powf(pow);
                let l = Vec3::new(w * cx, mid + half * sn, z);
                let ln = Vec3::new(c / w, sn / half, 0.0).normalize();
                pts.push((o + side * l.x + up * l.y + along * l.z, side * ln.x + up * ln.y + along * ln.z, z, sn));
            }
        }
        let at = |k: usize, i: u32| pts[k * around as usize + (i % around) as usize].0;
        let base = self.m.vertices.len() as u32;
        for k in 0..n_ring {
            for i in 0..around {
                let (p, guess, z, sn) = pts[k * around as usize + i as usize];
                let dz = at((k + 1).min(n_ring - 1), i) - at(k.saturating_sub(1), i);
                let di = at(k, i + 1) - at(k, i + around - 1);
                let mut n = di.cross(dz).normalize_or_zero();
                if n.dot(guess) < 0.0 {
                    n = -n;
                }
                // (at a closed end the ring has no width left to measure across: lean on the section's own normal)
                if n == Vec3::ZERO || di.length() < 1e-3 {
                    n = guess;
                }
                self.v(p, n, col(z, sn));
            }
        }
        for k in 0..rings as u32 - 1 {
            for i in 0..around {
                let (a, c) = (base + k * around + i, base + k * around + (i + 1) % around);
                self.m.quad(a, c, c + around, a + around);
            }
        }
        // close both ends (each a fan round its ring's centre, facing out along the axis)
        for (k, out) in [(0usize, -along), (n_ring - 1, along)] {
            let ring = &pts[k * around as usize..(k + 1) * around as usize];
            let c = ring.iter().map(|p| p.0).sum::<Vec3>() / around as f32;
            let hub = self.v(c, out, col(ring[0].2, 0.0));
            let r0 = base + (k as u32) * around;
            for i in 0..around {
                let (a, b2) = (r0 + i, r0 + (i + 1) % around);
                if k == 0 { self.m.tri(hub, b2, a) } else { self.m.tri(hub, a, b2) }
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
        // the small mesh holds the falling leaves of one tree instead (part 15, see `leaf`): LEAVES oval blades,
        // each told apart by its uv.x (the shader moves each on its own)
        let c = Vec3::splat(1.0);
        let pts: Vec<(Vec3, Vec3)> = [(0.0, -0.034), (0.013, -0.02), (0.019, 0.0), (0.015, 0.02), (0.006, 0.033), (0.0, 0.040), (-0.006, 0.033), (-0.015, 0.02), (-0.019, 0.0), (-0.013, -0.02)]
            .iter()
            .map(|&(x, z)| (Vec3::new(x, 0.004 * (z * 40.0f32).sin(), z), c * (0.85 + 4.0 * x.abs())))
            .collect();
        for k in 0..LEAVES {
            let mut b = Build { m: &mut *m, lod, layer: code(BUTTERFLY, false, 15), uv: [k as f32, 0.0] };
            b.fan(&pts, Vec3::Y);
        }
        return;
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
        // the small mesh holds a mote of pollen, seed fluff or dust instead (part 15, see `mote`)
        let mut b = Build { m, lod, layer: code(FIREFLY, false, 15), uv: [0.0; 2] };
        b.ellipsoid(Vec3::ZERO, Vec3::splat(0.0025), 0.0, 4, 3, &|_| Vec3::ONE);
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
/// Which grazers draw a piece of the rig (kept in the vertex's pivot: veg.wgsl reads `uv.x` as pivot height +
/// 10 x this; 0 = all of them). Deer and antelope share the deer's build; a bison has its own.
const NOT_BISON: f32 = 1.0;
const BISON_ONLY: f32 = 2.0;
/// (the hunters' build: wolf and big cat)
const HUNTER_ONLY: f32 = 3.0;

/// Catmull-Rom through `c` (at least two points), `n` samples from the first point to the last.
fn spline(c: &[Vec3], n: usize) -> Vec<Vec3> {
    let m = c.len() - 1;
    (0..n)
        .map(|i| {
            let t = i as f32 / (n - 1) as f32 * m as f32;
            let k = (t.floor() as usize).min(m - 1);
            let f = t - k as f32;
            let p0 = c[k.saturating_sub(1)];
            let (p1, p2) = (c[k], c[k + 1]);
            let p3 = c[(k + 2).min(m)];
            let (f2, f3) = (f * f, f * f * f);
            0.5 * (2.0 * p1 + (p2 - p0) * f + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * f2 + (3.0 * p1 - p0 - 3.0 * p2 + p3) * f3)
        })
        .collect()
}

fn deer(m: &mut Mesh, lod: u32) {
    let sides = if lod == 0 { 6 } else { 4 };
    let coat = Vec3::ZERO;
    let pale = Vec3::X;
    let white = Vec3::Y;
    let dark = Vec3::Z;
    let mut b = Build { m, lod, layer: code(DEER, true, 0), uv: [10.0 * NOT_BISON, 0.0] };
    // trunk, one smooth barrel from the haunch to the chest: pale beneath, the white rump patch behind
    let prof: [[f32; 4]; 11] = [
        [-0.60, 0.79, 0.93, 0.05],
        [-0.575, 0.70, 1.005, 0.125],
        [-0.50, 0.665, 1.05, 0.162],
        [-0.42, 0.66, 1.065, 0.172],
        [-0.30, 0.655, 1.075, 0.175],
        [-0.10, 0.65, 1.07, 0.172],
        [0.10, 0.635, 1.055, 0.17],
        [0.30, 0.64, 1.06, 0.165],
        [0.44, 0.67, 1.08, 0.14],
        [0.52, 0.74, 1.05, 0.10],
        [0.57, 0.83, 0.99, 0.04],
    ];
    b.loft(&prof, if lod == 0 { (16, 12) } else { (7, 6) }, 1.0, &|z, sn| coat.lerp(pale, smoothstep(-0.45, -0.9, sn)).lerp(white, smoothstep(-0.40, -0.52, z) * smoothstep(0.75, 0.1, sn.abs())));
    // legs (one part each, swung at the hip), jointed: the foreleg's elbow, knee and fetlock, the hind leg's stifle
    // forward and its hock back, slim cannons and small dark hooves
    for (k, (x, z, hind)) in [(-0.10f32, 0.36f32, false), (0.10, 0.36, false), (-0.11, -0.40, true), (0.11, -0.40, true)].into_iter().enumerate() {
        let lower = dark * 0.35;
        let p = |y: f32, dz: f32| Vec3::new(x, y, z + dz);
        let pts: Vec<(Vec3, f32, Vec3)> = if hind {
            vec![(p(0.80, 0.04), 0.090, coat), (p(0.64, 0.07), 0.066, coat), (p(0.53, -0.01), 0.040, coat), (p(0.445, -0.095), 0.027, coat), (p(0.40, -0.10), 0.022, lower), (p(0.26, -0.075), 0.018, lower), (p(0.09, -0.045), 0.018, lower), (p(0.065, -0.04), 0.022, lower), (p(0.025, -0.02), 0.018, dark), (p(0.0, 0.005), 0.022, dark)]
        } else {
            vec![(p(0.74, 0.0), 0.066, coat), (p(0.60, -0.03), 0.050, coat), (p(0.48, -0.005), 0.034, coat), (p(0.385, 0.005), 0.029, lower), (p(0.33, 0.006), 0.020, lower), (p(0.10, 0.0), 0.018, lower), (p(0.068, 0.005), 0.022, lower), (p(0.03, 0.02), 0.018, dark), (p(0.0, 0.035), 0.022, dark)]
        };
        let (top, keep) = (pts[0].0, if lod == 0 { pts } else { vec![pts[0], pts[2], pts[3], pts[pts.len() - 3], pts[pts.len() - 1]] });
        b.layer = code(DEER, true, 4 + k as u32);
        b.uv = [top.y + 10.0 * NOT_BISON, top.z];
        b.tube_col(&keep, sides.min(5));
    }
    // tail: brown above, white below
    b.layer = code(DEER, true, 3);
    b.uv = [0.95 + 10.0 * NOT_BISON, -0.56];
    b.tube(&[(Vec3::new(0.0, 0.95, -0.55), 0.030), (Vec3::new(0.0, 0.88, -0.60), 0.024), (Vec3::new(0.0, 0.81, -0.61), 0.008)], 4, white * 0.5);
    // neck and head hinge at the shoulders (the pose is the head-up one; grazing swings it down)
    b.layer = code(DEER, true, 1);
    b.uv = [0.93 + 10.0 * NOT_BISON, 0.44];
    // A smooth loft up the neck's own axis: deep from throat to mane and narrower across, as a deer's neck is,
    // its foot sunk into the shoulders and no wider than the chest there, so it grows out of them without a ledge.
    // (z up the neck from its foot, heights across it: + the throat side, - the mane side)
    let np: [[f32; 4]; 6] = [
        [0.0, -0.13, 0.12, 0.13],
        [0.105, -0.11, 0.16, 0.115],
        [0.22, -0.09, 0.125, 0.088],
        [0.335, -0.072, 0.083, 0.066],
        [0.44, -0.06, 0.06, 0.055],
        [0.52, -0.05, 0.05, 0.05],
    ];
    let along = Vec3::new(0.0, 0.764, 0.645);
    b.loft_in(&np, if lod == 0 { (9, 12) } else { (4, 6) }, 1.0, &|_, _| coat, (Vec3::new(0.0, 0.86, 0.34), Vec3::new(0.0, -0.645, 0.764), along));
    // the head hinges again at the poll, so a grazing muzzle reaches the ground and an alert head is level
    b.layer = code(DEER, true, 2);
    // one smooth head down its own axis, from the back of the skull to the tip of the slim muzzle
    // (z along the axis, heights across it: throat below, forehead and nose above)
    let hp: [[f32; 4]; 9] = [
        [0.0, -0.022, 0.028, 0.018],
        [0.02, -0.055, 0.058, 0.048],
        [0.06, -0.068, 0.072, 0.060],
        [0.11, -0.066, 0.066, 0.058],
        [0.16, -0.056, 0.046, 0.042],
        [0.22, -0.046, 0.033, 0.032],
        [0.27, -0.040, 0.026, 0.027],
        [0.305, -0.028, 0.017, 0.019],
        [0.325, -0.006, 0.003, 0.005],
    ];
    let along = Vec3::new(0.0, -0.293, 0.956);
    let up = Vec3::new(0.0, 0.956, 0.293);
    b.loft_in(&hp, if lod == 0 { (12, 10) } else { (6, 6) }, 1.0, &|z, _| coat.lerp(dark, smoothstep(0.27, 0.31, z)), (Vec3::new(0.0, 1.305, 0.63), up, along));
    for side in [-1.0f32, 1.0] {
        b.fan(&[(Vec3::new(0.05 * side, 1.33, 0.68), coat), (Vec3::new(0.075 * side, 1.36, 0.64), coat), (Vec3::new(0.135 * side, 1.45, 0.63), dark * 0.5), (Vec3::new(0.085 * side, 1.38, 0.69), pale)], Vec3::new(0.0, 0.3, 1.0));
    }
    // What only some wear, riding on the head (the shader shows each on its own kind): a stag's antlers and a
    // gazelle's lyre horns, ringed for most of their length (col.r marks the ridges).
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
        b.layer = code(DEER, true, 10);
        // from above the eye, up and back, out a little, the tips turning up and forward and in again: the lyre
        let ctrl = [v(0.026, 1.335, 0.715), v(0.036, 1.42, 0.69), v(0.052, 1.50, 0.645), v(0.066, 1.57, 0.615), v(0.064, 1.635, 0.625), v(0.046, 1.675, 0.655)];
        let n = if lod == 0 { 17 } else { 5 };
        let path = spline(&ctrl, n);
        let pts: Vec<(Vec3, f32, Vec3)> = path
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let t = i as f32 / (n - 1) as f32;
                let ridge = if lod == 0 && i % 2 == 1 && t < 0.78 { 1.0 } else { 0.0 };
                (p, (0.0155 * (1.0 - t) + 0.0025) * (1.0 + 0.22 * ridge), Vec3::X * ridge)
            })
            .collect();
        b.tube_col(&pts, if lod == 0 { 4 } else { 3 });
    }
    bison(b.m, lod);
    hunter(b.m, lod);
}

/// A wolf, on the deer's moving parts: a lean barrel deep at the chest and tucked up at the loin, a neck carried
/// forward, the wedge of a head with its long muzzle and upright pointed ears, straight forelegs and hind legs with
/// the hock well back, and the bushy tail hanging behind. The big cat is the same build drawn longer and lower,
/// with a short round head and a long thin tail (`gz_shape` in veg.wgsl).
fn hunter(m: &mut Mesh, lod: u32) {
    let sides = if lod == 0 { 6 } else { 4 };
    let (pale, white, dark) = (Vec3::X, Vec3::Y, Vec3::Z);
    let km = 10.0 * HUNTER_ONLY;
    let mut b = Build { m, lod, layer: code(DEER, true, 0), uv: [km, 0.0] };
    // the trunk: (z, belly, back, half width)
    let prof: [[f32; 4]; 11] = [
        [-0.56, 0.63, 0.70, 0.04],
        [-0.53, 0.55, 0.76, 0.095],
        [-0.44, 0.52, 0.775, 0.12],
        [-0.28, 0.55, 0.765, 0.112],
        [-0.08, 0.50, 0.775, 0.12],
        [0.12, 0.42, 0.795, 0.135],
        [0.28, 0.41, 0.815, 0.14],
        [0.40, 0.46, 0.83, 0.125],
        [0.48, 0.56, 0.82, 0.095],
        [0.53, 0.66, 0.79, 0.05],
        [0.55, 0.72, 0.76, 0.02],
    ];
    // (finer than the deer's: the big cat is this drawn half as broad again, and its round chest, shoulders and
    // haunches are what you see of it)
    b.loft(&prof, if lod == 0 { (20, 16) } else { (7, 6) }, 0.9, &|z, sn| Vec3::ZERO.lerp(pale, smoothstep(-0.35, -0.85, sn) * smoothstep(-0.45, -0.2, z)).lerp(dark * 0.6, smoothstep(0.55, 0.95, sn) * smoothstep(-0.45, -0.15, z) * smoothstep(0.35, 0.05, z)));
    // legs: (y, z offset, radius, how dark), from the top down
    for (k, (x, z, hind)) in [(-0.085f32, 0.33f32, false), (0.085, 0.33, false), (-0.09, -0.40, true), (0.09, -0.40, true)].into_iter().enumerate() {
        let raw: &[[f32; 4]] = if hind {
            &[[0.74, 0.02, 0.085, 0.0], [0.56, 0.08, 0.07, 0.0], [0.45, 0.02, 0.045, 0.0], [0.27, -0.08, 0.030, 0.1], [0.20, -0.07, 0.024, 0.2], [0.06, -0.02, 0.022, 0.3], [0.02, 0.02, 0.026, 0.6], [0.0, 0.05, 0.022, 0.8]]
        } else {
            &[[0.72, 0.0, 0.075, 0.0], [0.55, -0.02, 0.055, 0.0], [0.40, 0.0, 0.034, 0.0], [0.30, 0.005, 0.028, 0.1], [0.06, 0.0, 0.022, 0.3], [0.02, 0.025, 0.026, 0.6], [0.0, 0.055, 0.022, 0.8]]
        };
        let pts: Vec<(Vec3, f32, Vec3)> = raw.iter().map(|r| (Vec3::new(x, r[0], z + r[1]), r[2], pale * 0.5 + dark * r[3])).collect();
        let pts = if lod == 0 { pts } else { vec![pts[0], pts[2], pts[3], pts[pts.len() - 1]] };
        b.layer = code(DEER, true, 4 + k as u32);
        b.uv = [pts[0].0.y + km, pts[0].0.z];
        b.tube_col(&pts, if lod == 0 { 7 } else { sides.min(5) });
    }
    // the tail: thick with fur from the root, hanging, its tip dark
    b.layer = code(DEER, true, 3);
    b.uv = [0.72 + km, -0.53];
    let tail = [(Vec3::new(0.0, 0.73, -0.53), 0.035, Vec3::ZERO), (Vec3::new(0.0, 0.66, -0.62), 0.055, Vec3::ZERO), (Vec3::new(0.0, 0.55, -0.71), 0.062, Vec3::ZERO), (Vec3::new(0.0, 0.44, -0.77), 0.052, dark * 0.5), (Vec3::new(0.0, 0.35, -0.80), 0.030, dark), (Vec3::new(0.0, 0.31, -0.81), 0.008, dark)];
    b.tube_col(&if lod == 0 { tail.to_vec() } else { vec![tail[0], tail[2], tail[4], tail[5]] }, sides);
    // the neck, carried forward and up from the shoulders, hinged there (and the head again at the poll)
    b.layer = code(DEER, true, 1);
    b.uv = [0.80 + km, 0.42];
    let np: [[f32; 4]; 5] = [[0.0, -0.13, 0.11, 0.11], [0.08, -0.115, 0.115, 0.105], [0.17, -0.09, 0.095, 0.09], [0.25, -0.075, 0.075, 0.075], [0.31, -0.06, 0.06, 0.06]];
    b.loft_in(&np, if lod == 0 { (8, 14) } else { (4, 6) }, 1.0, &|_, sn| Vec3::ZERO.lerp(pale, smoothstep(0.3, 0.9, sn)), (Vec3::new(0.0, 0.74, 0.40), Vec3::new(0.0, -0.6, 0.8), Vec3::new(0.0, 0.8, 0.6)));
    b.layer = code(DEER, true, 2);
    // the head down its own axis: the broad skull, the stop, the long narrowing muzzle to the dark nose
    let hp: [[f32; 4]; 9] = [
        [0.0, -0.03, 0.04, 0.03],
        [0.025, -0.07, 0.075, 0.075],
        [0.07, -0.08, 0.085, 0.085],
        [0.12, -0.072, 0.07, 0.072],
        [0.16, -0.06, 0.035, 0.05],
        [0.22, -0.05, 0.022, 0.038],
        [0.27, -0.042, 0.015, 0.030],
        [0.295, -0.032, 0.010, 0.022],
        [0.31, -0.012, 0.0, 0.008],
    ];
    b.loft_in(&hp, if lod == 0 { (14, 14) } else { (6, 6) }, 1.0, &|z, sn| Vec3::ZERO.lerp(pale, smoothstep(-0.2, -0.8, sn) * smoothstep(0.08, 0.16, z)).lerp(dark, smoothstep(0.27, 0.30, z)), (Vec3::new(0.0, 0.93, 0.55), Vec3::new(0.0, 0.97, 0.24), Vec3::new(0.0, -0.24, 0.97)));
    for side in [-1.0f32, 1.0] {
        // the ears: upright, pointed, a little apart
        b.fan(&[(Vec3::new(0.045 * side, 0.99, 0.58), Vec3::ZERO), (Vec3::new(0.085 * side, 0.985, 0.565), Vec3::ZERO), (Vec3::new(0.068 * side, 1.09, 0.55), dark * 0.6), (Vec3::new(0.032 * side, 1.0, 0.585), white * 0.3)], Vec3::new(0.0, 0.1, 1.0));
    }
}

/// A bison, on the deer's moving parts (the same part numbers, so it moves the same way) but built for itself:
/// one trunk from a small rump to the deep chest with the hump over the shoulders in one line, the massive head
/// carried low on a short thick neck, short black horns out from the sides of the broad skull and then up, the
/// beard, heavy hind legs with the hock behind, and forelegs in woolly chaps to the knee. The wool's shag is the
/// shader's: it lifts each vertex of the forehand by its own amount along the normal.
fn bison(m: &mut Mesh, lod: u32) {
    let sides = if lod == 0 { 6 } else { 4 };
    let dark = Vec3::Z;
    let mut b = Build { m, lod, layer: code(DEER, true, 12), uv: [10.0 * BISON_ONLY, 0.0] };
    // the trunk: (z, belly, back, half width)
    let prof: [[f32; 4]; 13] = [
        [-0.97, 0.88, 0.97, 0.05],
        [-0.92, 0.71, 1.035, 0.17],
        [-0.82, 0.62, 1.09, 0.25],
        [-0.62, 0.57, 1.11, 0.29],
        [-0.38, 0.56, 1.12, 0.29],
        [-0.12, 0.53, 1.17, 0.30],
        [0.12, 0.50, 1.29, 0.32],
        [0.32, 0.48, 1.39, 0.33],
        [0.48, 0.48, 1.40, 0.32],
        [0.62, 0.50, 1.31, 0.29],
        [0.74, 0.55, 1.18, 0.25],
        [0.84, 0.63, 1.06, 0.19],
        [0.90, 0.72, 0.98, 0.10],
    ];
    b.loft(&prof, if lod == 0 { (20, 16) } else { (9, 7) }, 0.85, &|_, _| Vec3::ZERO);
    // legs: top, joints down to the hoof (x, y, z, radius, how dark)
    for (k, hind) in [false, false, true, true].into_iter().enumerate() {
        let s = if k % 2 == 0 { -1.0 } else { 1.0 };
        let raw: &[[f32; 5]] = if hind {
            &[[0.13, 0.84, -0.58, 0.15, 0.0], [0.15, 0.64, -0.51, 0.125, 0.0], [0.15, 0.47, -0.61, 0.09, 0.2], [0.15, 0.34, -0.68, 0.06, 0.5], [0.15, 0.12, -0.66, 0.046, 0.7], [0.15, 0.06, -0.65, 0.048, 0.8], [0.15, 0.0, -0.62, 0.052, 1.0]]
        } else {
            &[[0.17, 0.78, 0.50, 0.14, 0.0], [0.17, 0.58, 0.51, 0.125, 0.0], [0.17, 0.43, 0.52, 0.09, 0.0], [0.17, 0.34, 0.52, 0.055, 0.5], [0.17, 0.12, 0.52, 0.045, 0.7], [0.17, 0.06, 0.53, 0.048, 0.8], [0.17, 0.0, 0.55, 0.052, 1.0]]
        };
        let pts: Vec<(Vec3, f32, Vec3)> = raw.iter().map(|r| (Vec3::new(r[0] * s, r[1], r[2]), r[3], dark * r[4])).collect();
        let pts = if lod == 0 { pts } else { vec![pts[0], pts[2], pts[3], pts[6]] };
        b.layer = code(DEER, true, 4 + k as u32);
        b.uv = [pts[0].0.y + 10.0 * BISON_ONLY, pts[0].0.z];
        b.tube_col(&pts, sides);
    }
    // the tail: a thin rope of a tail hanging from the rump, and its long-haired tuft (shagged by the shader)
    b.layer = code(DEER, true, 3);
    b.uv = [1.04 + 10.0 * BISON_ONLY, -0.94];
    b.tube(&[(Vec3::new(0.0, 1.04, -0.94), 0.032), (Vec3::new(0.0, 0.95, -0.99), 0.022), (Vec3::new(0.0, 0.82, -1.005), 0.017), (Vec3::new(0.0, 0.72, -1.005), 0.018)], 4, Vec3::ZERO);
    let (tu, tv) = if lod == 0 { (8, 5) } else { (4, 2) };
    b.ellipsoid(Vec3::new(0.0, 0.64, -1.0), Vec3::new(0.042, 0.04, 0.11), -std::f32::consts::FRAC_PI_2, tu, tv, &|_| Vec3::ZERO);
    if lod == 0 {
        for (dx, dz) in [(-0.025f32, 0.01f32), (0.02, -0.015), (0.005, 0.02)] {
            b.tube(&[(Vec3::new(dx * 0.5, 0.62, -1.0 + dz * 0.5), 0.016), (Vec3::new(dx * 1.6, 0.47, -1.0 + dz * 1.4), 0.004)], 3, Vec3::ZERO);
        }
    }
    // neck, head, horns and beard hinge where the neck leaves the hump (and the head again at the poll, 0.90 / 1.00)
    b.uv = [0.85 + 10.0 * BISON_ONLY, 0.66];
    b.layer = code(DEER, true, 1);
    let neck = spline(&[Vec3::new(0.0, 0.93, 0.60), Vec3::new(0.0, 0.88, 0.82), Vec3::new(0.0, 0.87, 0.95)], if lod == 0 { 5 } else { 3 });
    let nr = spline(&[Vec3::new(0.27, 0.0, 0.0), Vec3::new(0.24, 0.0, 0.0), Vec3::new(0.12, 0.0, 0.0)], neck.len());
    let pts: Vec<(Vec3, f32)> = neck.iter().zip(&nr).map(|(&p, r)| (p, r.x)).collect();
    b.tube(&pts, if lod == 0 { 12 } else { 6 }, Vec3::ZERO);
    b.layer = code(DEER, true, 2);
    let (nu, nv) = if lod == 0 { (10, 7) } else { (6, 4) };
    // One smooth head lofted down its own axis (BISON_HEAD in veg.wgsl): from the poll, where the wool of the hump runs
    // on into it, over the broad woolly forehead and the eyes, down the long face to the broad, bare, dark muzzle.
    // (z along the axis, heights across it: the throat side below, the forehead above.) The ears are lost in the wool.
    let hp: [[f32; 4]; 12] = [
        [-0.13, -0.07, 0.0, 0.03],
        [-0.09, -0.11, 0.05, 0.09],
        [-0.03, -0.135, 0.085, 0.13],
        [0.05, -0.155, 0.14, 0.185],
        [0.13, -0.165, 0.165, 0.195],
        [0.22, -0.145, 0.135, 0.155],
        [0.31, -0.118, 0.100, 0.112],
        [0.40, -0.095, 0.085, 0.092],
        [0.48, -0.080, 0.080, 0.088],
        [0.53, -0.068, 0.070, 0.082],
        [0.56, -0.040, 0.045, 0.055],
        [0.578, -0.008, 0.008, 0.012],
    ];
    b.loft_in(&hp, if lod == 0 { (14, 12) } else { (7, 6) }, 0.9, &|z, _| dark * (0.6 * smoothstep(0.42, 0.50, z)), (Vec3::new(0.0, 0.98, 1.0), Vec3::new(0.0, 0.359, 0.933), Vec3::new(0.0, -0.933, 0.359)));
    for side in [-1.0f32, 1.0] {
        // horns: out of the skull's sides, out, then up and a little in, black, thick at the root
        b.layer = code(DEER, true, 9);
        let v = |x: f32, y: f32, z: f32| Vec3::new(x * side, y, z);
        let path = spline(&[v(0.12, 0.925, 1.02), v(0.19, 0.935, 1.02), v(0.235, 0.975, 1.03), v(0.25, 1.04, 1.045), v(0.23, 1.10, 1.065)], if lod == 0 { 9 } else { 4 });
        let n = path.len();
        let pts: Vec<(Vec3, f32)> = path.iter().enumerate().map(|(i, &p)| (p, 0.036 * (1.0 - i as f32 / (n - 1) as f32).powf(0.8) + 0.004)).collect();
        b.tube(&pts, if lod == 0 { 6 } else { 4 }, Vec3::ZERO);
        b.layer = code(DEER, true, 2);
    }
    // the beard under the chin
    b.layer = code(DEER, true, 11);
    b.ellipsoid(Vec3::new(0.0, 0.47, 1.05), Vec3::new(0.045, 0.14, 0.05), 0.35, nu.min(7), nv.min(5), &|_| Vec3::ZERO);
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
    /// which grazer those herds are (`ANTELOPE`, `BISON`, `WILD_ASS`, or `SAVANNA_MIX`/`TUNDRA_MIX`: one kind per
    /// herd picked from the country's; 0 = none here)
    pub grazer: u32,
    /// which deer the woods hold (`DEER`, `ELK`, `SMALL_DEER`, `CARIBOU`, `TAIGA_MIX`)
    pub woods: u32,
    /// the hunters of this country (`WOLF`, `BIG_CAT`; 0 = none)
    pub hunter: u32,
    /// motes in the air (pollen, seed fluff, dust): some everywhere plants grow, most over dry open grassland
    pub motes: f32,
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
        return Habitat { insects: low * (0.2 + 0.8 * open), dragonflies: low, fish: low, ground_birds: low * open, waterfowl: low, waders: low, herds: low * smoothstep(0.1, 0.3, dens) * (1.0 - smoothstep(0.7, 0.95, dens)), motes: low * 0.5, woods: DEER, ..Default::default() };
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
    let name = crate::biomes::BIOMES[zw.0].name;
    // (the open country of the cold and the dry: no grass to speak of, but herds all the same)
    let bare_open = low * thaw * (1.0 - smoothstep(0.08, 0.25, dens)) * (1.0 - smoothstep(0.3, 0.6, wet));
    let (grazer, plains) = match name {
        // (the open dry woodland of the tropics is the impala's country as much as the grass savanna)
        "savanna" | "tropical_dry_forest" => (SAVANNA_MIX, 1.0),
        "semi_arid_shrubland" => (ANTELOPE, 1.0),
        "prairie" | "steppe" => (BISON, 1.0),
        "tundra" => (TUNDRA_MIX, 0.0),
        "hot_desert" | "rocky_desert" | "canyonlands" => (WILD_ASS, 0.0),
        _ => (0, 1.0),
    };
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
        // (the deer of the northern woods stand the cold, and graze moss and shrubs as much as grass)
        herds: low * if matches!(name, "taiga" | "montane_conifer_forest") { thaw * green.max(0.6) } else { mild * green } * smoothstep(0.1, 0.3, dens) * (1.0 - smoothstep(0.7, 0.95, dens)) * (1.0 - smoothstep(0.3, 0.6, wet)),
        // (savanna grass may be cured straw: these herds want cover of grass, green or not)
        // (tundra and desert herds go by the open land alone: a third as many to the desert, where they are few)
        grassland: plains * low * mild * smoothstep(0.3, 0.6, bs.grass_cover) * (1.0 - smoothstep(0.08, 0.25, dens)) * (1.0 - smoothstep(0.3, 0.6, wet)) * (1.0 - smoothstep(0.8, 1.0, bs.arid))
            + (1.0 - plains) * bare_open * if grazer == WILD_ASS { 0.35 * (1.0 - 0.7 * smoothstep(0.6, 0.95, bs.sand)) } else { 2.0 },
        motes: low * thaw * (0.25 + 0.45 * smoothstep(0.2, 0.6, bs.grass_cover) * open + 0.5 * smoothstep(0.25, 0.7, bs.arid) * (0.3 + 0.7 * open)).min(1.0),
        grazer,
        woods: match name {
                "taiga" => TAIGA_MIX,
            "montane_conifer_forest" => ELK,
            "tropical_rainforest" | "tropical_dry_forest" | "mangrove" => SMALL_DEER,
            "tundra" => CARIBOU,
            _ => DEER,
        },
        hunter: match name {
            "savanna" | "tropical_dry_forest" | "semi_arid_shrubland" => BIG_CAT,
            "temperate_broadleaf_forest" | "temperate_mixed_forest" | "taiga" | "montane_conifer_forest" | "tundra" | "steppe" | "prairie" => WOLF,
            _ => 0,
        },
    }
}

/// Where mountain goats are, 0..1: steep ground (20 to 60 degrees or so) about and above the tree line or in
/// mountain and moor country, below the snow, in country with seasons.
pub fn crags(body: &BodyData, p: WPos, up: Vec3, h: f32, slope: f32) -> f32 {
    if !body.biome.vegetation {
        return 0.0;
    }
    let ch = body.climate_height(h, up);
    let [t0, t1] = body.biome.treeline;
    let band = smoothstep(t0 - 250.0, t0, ch) * (1.0 - smoothstep(t1 + 350.0, t1 + 700.0, ch));
    let steep = smoothstep(0.06, 0.14, slope) * (1.0 - smoothstep(0.5, 0.7, slope));
    let (thaw, mountain) = match body.climate.as_ref() {
        Some(c) => {
            let cp = c.point(body, p, up, h);
            let alt = (h - body.zero_level()).max(0.0);
            let bs = c.sample(cp, alt, slope);
            // (in mountain country, by its biome, wherever the tree line is)
            let name = crate::biomes::BIOMES[c.zonal_at(cp)].name;
            let m = if matches!(name, "alpine" | "montane_conifer_forest" | "tundra" | "taiga" | "heath") { 1.0 } else { 0.0 };
            // (not the hot mountains: these are goats of the cold)
            ((1.0 - bs.snow).clamp(0.0, 1.0) * (1.0 - smoothstep(0.45, 0.6, cp.temp)), m)
        }
        None => (1.0, 0.0),
    };
    band.max(mountain) * steep * thaw
}

/// `Habitat::grazer` for country whose herds are of several kinds, one kind to a herd: antelope, zebra or
/// wildebeest on the savanna; caribou or musk-oxen on the tundra.
pub const SAVANNA_MIX: u32 = 100;
pub const TUNDRA_MIX: u32 = 101;
/// `Habitat::woods` of the taiga: elk, or now and then caribou
pub const TAIGA_MIX: u32 = 102;

/// Share of the tree-layer cells that may hold a group of deer (times the woods there).
const DEER_CHANCE: f32 = 0.1;
/// Share of the tree-layer cells that may hold a herd of grazers (times the grassland there).
const HERD_CHANCE: f32 = 0.01;
/// Share of the tree-layer cells that may hold a band of mountain goats (times the crags there).
const GOAT_CHANCE: f32 = 0.03;
/// How often a herd has hunters lying up near it: (big cats by a savanna herd, wolves by any other, wolves by a
/// group of deer in the woods).
const PRIDE_CHANCE: f32 = 0.4;
const PACK_CHANCE: f32 = 0.3;
const WOODS_PACK_CHANCE: f32 = 0.08;
/// How far (m) the ground along a hunt's line may stray from a straight climb before the hunters are left out (the
/// shader moves them in a straight line; of eight ways round the herd the closest is taken)
const HUNT_LINE_BUMP: f32 = 1.0;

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
                        // motes, now and then (the shader says how many are about: by day, more in the wind)
                        if rnd(11) < 0.9 * hab.motes {
                            for b in 0..10 + (rnd(12) * 14.0) as u32 {
                                push(mote(local(h) + Vec3::new(rnd(200 + b) * 4.0 - 2.0, 0.0, rnd(300 + b) * 4.0 - 2.0), rnd(400 + b)), out);
                            }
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
                        // an animal at `lp` (tile frame, ground height taken there) unless that is under water or cleared
                        let ground = |lp: Vec3| -> Option<Vec3> {
                            let wd = (geo.origin + geo.frame * lp.as_dvec3()).normalize();
                            let (hm, rm) = body.height_river(WPos::from_d(wd * radius), wd.as_vec3(), stamps);
                            if hm < rm.wl + 0.3 || procgen::cleared(WPos::from_d(wd * radius), stamps) {
                                return None;
                            }
                            Some((inv * (wd * (radius + hm as f64) - geo.origin)).as_vec3())
                        };
                        // hunters lying up near a herd of `spread` metres round `c`: (the hunt bits the herd carries too)
                        let hunters = |c: Vec3, spread: f32, kind: u32, out: &mut Vec<Instance>| -> (u32, f32) {
                            // the shader moves the hunters (and the herd's flight) in a straight line from the height
                            // each stands at, climbing by the rise it is given: so of eight ways round the herd the
                            // one whose ground keeps nearest such a line (a bump on it would bury them, a hollow
                            // leave them in the air), and no hunt if none does
                            let a0 = rnd(700);
                            let (mut best, mut bits, mut off, mut rise, mut bolt) = (f32::MAX, 0, Vec2::ZERO, 0.0, 0.0);
                            for k in 0..8 {
                                let (b, o) = hunt_bits(a0 + k as f32 / 8.0, spread + 25.0);
                                let at = |s: f32| ground(c + Vec3::new(o.x * (1.0 - s), 0.0, o.y * (1.0 - s))).map(|g| g.y);
                                let (Some(g0), Some(g1)) = (at(0.0), at(1.0)) else { continue };
                                let mut cost = 0.0f32;
                                for s in [0.2f32, 0.4, 0.6, 0.8, 1.15, 1.3] {
                                    let Some(g) = at(s) else { cost = f32::MAX; break };
                                    cost = cost.max((g - g0 - (g1 - g0) * s).abs());
                                }
                                // (the herd bolts 45 m straight away from them)
                                let fl = -o.normalize_or_zero() * 45.0;
                                let away = |s: f32| ground(c + Vec3::new(fl.x * s, 0.0, fl.y * s)).map(|g| g.y);
                                let (Some(h1), Some(h5)) = (away(1.0), away(0.5)) else { continue };
                                cost = cost.max(0.5 * (h5 - (c.y + h1) * 0.5).abs());
                                if (g1 - g0).abs() > 7.5 || (h1 - c.y).abs() > 7.5 {
                                    continue;
                                }
                                if cost < best {
                                    (best, bits, off, rise, bolt) = (cost, b, o, g1 - g0, h1 - c.y);
                                }
                            }
                            if best > HUNT_LINE_BUMP {
                                return (0, 0.0);
                            }
                            let n = if kind == WOLF { 3 + (rnd(701) * 4.0) as u32 } else { 1 + (rnd(701) * 2.5) as u32 };
                            let mut placed = 0;
                            for b in 0..n {
                                let (a, d) = (rnd(710 + b) * std::f32::consts::TAU, 1.0 + 5.0 * rnd(720 + b).sqrt());
                                if let Some(lm) = ground(c + Vec3::new(off.x + a.cos() * d, 0.0, off.y + a.sin() * d)) {
                                    let size = if kind == WOLF { 0.95 + 0.15 * rnd(730 + b) } else { 1.25 + 0.2 * rnd(730 + b) };
                                    push(hunted(grazer(lm, kind, rnd(740 + b), size), bits, rise), out);
                                    placed += 1;
                                }
                            }
                            if placed > 0 { (bits, bolt) } else { (0, 0.0) }
                        };
                        let (herd_lo, goat_lo) = (gate * DEER_CHANCE, gate * (DEER_CHANCE + HERD_CHANCE));
                        if r0 >= goat_lo && r0 < goat_lo + gate * GOAT_CHANCE {
                            // a band of mountain goats on a steep slope, each where it stands on it
                            let nrm = body.normal_dir(dir, stamps, 2.0);
                            let slope = 1.0 - nrm.dot(up);
                            if r0 - goat_lo >= gate * GOAT_CHANCE * crags(body, p, up, h, slope) {
                                continue;
                            }
                            let c = local(h);
                            let facing = rnd(8);
                            for b in 0..2 + (rnd(6) * 5.0) as u32 {
                                let (a, d) = (rnd(200 + b) * std::f32::consts::TAU, 1.0 + 9.0 * rnd(300 + b).sqrt());
                                if let Some(lm) = ground(c + Vec3::new(a.cos() * d, 0.0, a.sin() * d)) {
                                    push(grazer(lm, MOUNTAIN_GOAT, facing + (rnd(500 + b) - 0.5) * 0.6, 0.78 + 0.18 * rnd(400 + b)), out);
                                }
                            }
                            continue;
                        }
                        if r0 >= herd_lo && r0 < goat_lo {
                            // a herd on open country: antelope, zebra or wildebeest on the savanna, bison on prairie
                            // and steppe, caribou or musk-oxen on the tundra (10 to 40), wild asses in the desert (a
                            // few); each on the ground where it stands, and sometimes hunters lying up near it
                            let nrm = body.normal_dir(dir, stamps, 2.0);
                            let slope = 1.0 - nrm.dot(up);
                            let hab = land(slope);
                            if slope > 0.07 || hab.grazer == 0 || (r0 - herd_lo) >= gate * HERD_CHANCE * hab.grassland {
                                continue;
                            }
                            let kind = match hab.grazer {
                                SAVANNA_MIX => [ANTELOPE, ANTELOPE, ZEBRA, ZEBRA, WILDEBEEST][(rnd(9) * 5.0) as usize % 5],
                                TUNDRA_MIX => if rnd(9) < 0.65 { CARIBOU } else { MUSK_OX },
                                k => k,
                            };
                            let count = match kind {
                                WILD_ASS => 3 + (rnd(6) * 6.0) as u32,
                                MUSK_OX => 6 + (rnd(6) * 12.0) as u32,
                                _ => 10 + (rnd(6) * rnd(7) * 31.0) as u32,
                            };
                            let spread = 7.0 + 0.9 * count as f32;
                            let facing = rnd(8);
                            let c = local(h);
                            // (the savanna's herds: is there water within a few hundred metres, which they draw in to
                            // in the dry season? the nearest of sixteen looks round, as a way and a distance)
                            let mut to_water = None;
                            if matches!(hab.grazer, SAVANNA_MIX | ANTELOPE) && body.has_water {
                                'look: for r in [120.0f32, 240.0] {
                                    for k in 0..8 {
                                        let a = (k as f32 + rnd(800)) / 8.0 * std::f32::consts::TAU;
                                        let o = Vec2::new(a.cos(), a.sin());
                                        let wd = (geo.origin + geo.frame * (c + Vec3::new(o.x * r, 0.0, o.y * r)).as_dvec3()).normalize();
                                        let (hm, rm) = body.height_river(WPos::from_d(wd * radius), wd.as_vec3(), stamps);
                                        if hm < rm.wl {
                                            to_water = Some((o, r));
                                            break 'look;
                                        }
                                    }
                                }
                            }
                            let mark = if to_water.is_some() { BY_WATER } else { AWAY };
                            let (hunt, bolt) = if hab.hunter != 0 && rnd(10) < if hab.hunter == BIG_CAT { PRIDE_CHANCE } else { PACK_CHANCE } { hunters(c, spread, hab.hunter, out) } else { (0, 0.0) };
                            for b in 0..count {
                                // (with hunters about, the first stands in the herd's middle: its straggler, the one
                                // a chase that ends in a kill runs down; see `prey`)
                                let straggler = hunt != 0 && b == 0;
                                let (a, d) = (rnd(200 + b) * std::f32::consts::TAU, if straggler { 0.0 } else { spread * rnd(300 + b).sqrt() });
                                let Some(lm) = ground(c + Vec3::new(a.cos() * d, 0.0, a.sin() * d)) else { continue };
                                let size = match kind {
                                    BISON => 1.12 + 0.22 * rnd(400 + b),
                                    WILDEBEEST => 0.86 + 0.12 * rnd(400 + b),
                                    MUSK_OX => 0.80 + 0.12 * rnd(400 + b),
                                    ZEBRA | WILD_ASS => 1.0 + 0.12 * rnd(400 + b),
                                    CARIBOU => 0.95 + 0.2 * rnd(400 + b),
                                    _ => 0.74 + 0.16 * rnd(400 + b),
                                };
                                let g = water_mark(hunted(grazer(lm, kind, facing + (rnd(500 + b) - 0.5) * 0.4, size), hunt, bolt), mark);
                                push(if hunt != 0 { prey(g, straggler) } else { g }, out);
                                // (a young one at its side, a metre and a half off, on its own ground: it follows the
                                // herd's flight as the herd does; never the straggler's)
                                if !straggler && rnd(15) < YOUNG_HERDS && rnd(600 + b) < YOUNG_SHARE {
                                    let ya = rnd(650 + b) * std::f32::consts::TAU;
                                    if let Some(ly) = ground(lm + Vec3::new(ya.cos() * 1.6, 0.0, ya.sin() * 1.6)) {
                                        let y = young(water_mark(hunted(grazer(ly, kind, facing, size), hunt, bolt), mark));
                                        push(if hunt != 0 { prey(y, false) } else { y }, out);
                                    }
                                }
                            }
                            // (and a second herd that comes in to the same water for the dry season only, close packed
                            // on the land short of it)
                            if let Some((o, r)) = to_water {
                                let kind = if hab.grazer == ANTELOPE { ANTELOPE } else { [ANTELOPE, ANTELOPE, ZEBRA, ZEBRA, WILDEBEEST][(rnd(13) * 5.0) as usize % 5] };
                                let n2 = 8 + (rnd(14) * 18.0) as u32;
                                let sp2 = 4.0 + 0.6 * n2 as f32;
                                let c2 = c + Vec3::new(o.x, 0.0, o.y) * (r - 30.0 - sp2).max(0.0);
                                for b in 0..n2 {
                                    let (a, d) = (rnd(900 + b) * std::f32::consts::TAU, sp2 * rnd(950 + b).sqrt());
                                    let Some(lm) = ground(c2 + Vec3::new(a.cos() * d, 0.0, a.sin() * d)) else { continue };
                                    let size = match kind {
                                        WILDEBEEST => 0.86 + 0.12 * rnd(980 + b),
                                        ZEBRA => 1.0 + 0.12 * rnd(980 + b),
                                        _ => 0.74 + 0.16 * rnd(980 + b),
                                    };
                                    push(water_mark(grazer(lm, kind, rnd(990 + b), size), DRY_ONLY), out);
                                }
                            }
                            continue;
                        }
                        // deer: a few together, in open woods and at the edge of the trees (red deer and elk in the
                        // northern woods, small deer in the tropical forest)
                        if r0 >= herd_lo {
                            continue;
                        }
                        let nrm = body.normal_dir(dir, stamps, 2.0);
                        let slope = 1.0 - nrm.dot(up);
                        let hab = land(slope);
                        if slope > 0.05 || r0 >= herd_lo * hab.herds {
                            continue;
                        }
                        let nl = (inv * nrm.as_dvec3()).as_vec3();
                        let c = local(h);
                        let count = 2 + (rnd(6) * 5.0) as u32;
                        let facing = rnd(8);
                        let (hunt, bolt) = if hab.hunter == WOLF && rnd(10) < WOODS_PACK_CHANCE { hunters(c, 12.0, WOLF, out) } else { (0, 0.0) };
                        let (kind, size) = match hab.woods {
                            ELK => (ELK, 1.15),
                            TAIGA_MIX => if rnd(11) < 0.35 { (CARIBOU, 0.95) } else { (ELK, 1.15) },
                            SMALL_DEER => (SMALL_DEER, 0.52),
                            k => (k, 0.78),
                        };
                        for b in 0..count {
                            let (a, d) = (rnd(16 + b) * std::f32::consts::TAU, 1.5 + 7.0 * rnd(40 + b).sqrt());
                            let o = Vec2::new(a.cos(), a.sin()) * d;
                            // (a herd mostly faces one way; hinds and young are smaller)
                            push(hunted(grazer(c + Vec3::new(o.x, -(nl.x * o.x + nl.z * o.y) / nl.y.max(0.5), o.y), kind, facing + (rnd(64 + b) - 0.5) * 0.35, size * (1.0 + 0.38 * rnd(90 + b))), hunt, bolt), out);
                            if rnd(15) < YOUNG_HERDS && rnd(600 + b) < YOUNG_SHARE {
                                let ya = rnd(650 + b) * std::f32::consts::TAU;
                                let o = o + Vec2::new(ya.cos(), ya.sin()) * 1.4;
                                push(young(hunted(grazer(c + Vec3::new(o.x, -(nl.x * o.x + nl.z * o.y) / nl.y.max(0.5), o.y), kind, facing, size * 1.2), hunt, bolt)), out);
                            }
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
        // leaves and motes are not animals, and a leaf keeps its tree's autumn hue
        let l = leaf(Vec3::ONE, 0.7, 0.2);
        assert!(is_tiny(&l) && is_tiny(&mote(Vec3::ONE, 0.5)) && kind_of(&l).is_none());
        assert_eq!((l.packed >> 16) & 255, 178);
        assert!(SPECIES.iter().all(|(c, _)| !is_tiny(&if *c >= 8 { grazer(Vec3::ONE, *c, 0.0, 1.0) } else { instance(Vec3::ONE, *c, 0.0, 1.0) })));
    }

    /// A hunted herd's straggler is marked in the last bit of its position, which hardly moves it.
    #[test]
    fn a_straggler_is_marked_in_its_position() {
        let g = grazer(Vec3::new(12.345, 1.0, -3.0), ANTELOPE, 0.3, 1.0);
        let (a, b) = (prey(g, true), prey(g, false));
        assert!(is_prey(&a) && !is_prey(&b));
        assert!((a.pos[0] - 12.345).abs() < 1e-5 && (b.pos[0] - 12.345).abs() < 1e-5);
        assert_eq!(a.packed, g.packed);
    }

    /// The dry-season mark rides in the last two bits of the position's z, apart from the straggler's in x.
    #[test]
    fn the_water_mark_is_in_the_position() {
        let g = prey(grazer(Vec3::new(12.345, 1.0, -301.7), ZEBRA, 0.3, 1.0), true);
        for m in [AWAY, BY_WATER, DRY_ONLY] {
            let w = water_mark(g, m);
            assert_eq!(water_mark_of(&w), m);
            assert!(is_prey(&w) && (w.pos[2] + 301.7).abs() < 1e-3 && w.packed == g.packed);
            let y = young(w);
            assert!(is_young(&y) && !is_young(&w) && is_prey(&y) && water_mark_of(&y) == m && (y.pos[1] - 1.0).abs() < 1e-6);
        }
    }

    /// A herd and its hunters carry the same hunt bits, which say where the hunters lie up (as the shader reads
    /// them, gz_hunt_off), and a hunt is never 0.
    #[test]
    fn hunts_tie_herd_and_hunters() {
        for k in 0..64 {
            let (a, d) = (k as f32 / 64.0, 30.0 + k as f32 * 1.3);
            let (bits, off) = hunt_bits(a, d);
            assert!(bits > 0 && bits < 128);
            let ang = (bits >> 2) as f32 / 32.0 * std::f32::consts::TAU;
            let shader = Vec2::new(ang.cos(), ang.sin()) * (40.0 + 20.0 * (bits & 3) as f32);
            assert!((shader - off).length() < 1e-3, "{bits}");
            assert!(off.length() >= d.min(100.0) - 1e-3 && off.length() <= 100.0 + 1e-3, "{d} {}", off.length());
            let wolf = hunted(grazer(Vec3::ONE, WOLF, 0.2, 1.0), bits, 2.0);
            let elk = hunted(grazer(Vec3::ONE, ELK, 0.6, 1.2), bits, -1.5);
            assert_eq!((wolf.packed >> 19) & 127, (elk.packed >> 19) & 127);
            assert_eq!((kind_of(&wolf), kind_of(&elk)), (Some(WOLF), Some(ELK)));
            // (the rise along the hunt, as the shader reads it: gz_rise)
            let rise = |i: &Instance| (((i.packed >> 6) & 63) as f32 - 32.0) * 0.25;
            assert_eq!((rise(&wolf), rise(&elk)), (2.0, -1.5));
        }
        assert_eq!([build_of(DEER), build_of(MUSK_OX), build_of(BIG_CAT), build_of(ZEBRA)], [1, 2, 3, 1]);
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
                // (the small mesh has a falling leaf and a mote in the butterfly's and firefly's places)
                let need = lod == 0 || !matches!(sp, DRAGONFLY | FISH);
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
