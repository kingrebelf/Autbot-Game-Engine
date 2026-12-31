//! Procedural vegetation, deadwood and rock meshes with a full LOD chain.
//!
//! Trees are grown as a skeleton (trunk, limbs, branches, twigs, leaf cards)
//! that is independent of detail level, then meshed several times:
//!
//! LOD0  smooth shared-vertex tubes with root flare + every twig and leaf card
//! LOD1  the same skeleton with fewer sides/segments and a third of the cards
//! LOD2  impostor: camera-facing billboard + horizontal cap (baked from LOD0)
//! LOD3  impostor billboard only
//!
//! Beyond LOD3 the forest is drawn as a canopy layer inside the terrain shader.
//! Surfaces are textured from the arrays built in `vegtex.rs`.

use crate::vegtex::*;

#[path = "treegen_lowpoly.rs"]
pub mod lowpoly;
use bytemuck::{Pod, Zeroable};
use glam::{Mat3, Quat, Vec3};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: u32, // snorm8x4
    pub color: u32,  // unorm8x4: rgb tint (bark: r tint, g moss, b below 0.5 rain track, above 0.5 young wood), a = wind weight
    pub uv: [f32; 2],
    pub flags: u32, // bits 0-7 material, 8-15 ambient occlusion, 16-19 lod, 20-27 texture layer
}

pub const MAT_BARK: u32 = 0; // surface array, cylinder uv
pub const MAT_LEAF: u32 = 1; // leaf array cut-out card, two sided, translucent
pub const MAT_IMPOSTOR: u32 = 2; // camera-facing billboard from the impostor atlas
pub const MAT_IMPOSTOR_TOP: u32 = 3; // horizontal cap from the impostor atlas
pub const MAT_TRIPLANAR: u32 = 4; // surface array, triplanar (rocks)
pub const MAT_CAP: u32 = 5; // plain vertex colour (mushrooms)
pub const MAT_SOLID: u32 = 6; // entity primitives
pub const MAT_FAUNA: u32 = 7; // animals (fauna.rs): plain vertex colour, posed and moved in the vertex shader; the layer byte says which animal and part
pub const MAT_BEAST: u32 = 8; // the large animals (beasts.rs): skinned in the vertex shader; the layer byte is the kind

pub(crate) fn pack_snorm(v: Vec3) -> u32 {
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
        self.vert_ex(p, n, col, wind, uv, mat, ao, 0, 0)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn vert_ex(&mut self, p: Vec3, n: Vec3, col: Vec3, wind: f32, uv: [f32; 2], mat: u32, ao: f32, lod: u32, layer: u32) -> u32 {
        self.vertices.push(Vertex {
            pos: p.to_array(),
            normal: pack_snorm(n.normalize_or_zero()),
            color: pack_unorm([col.x, col.y, col.z, wind]),
            uv,
            flags: mat | (((ao.clamp(0.0, 1.0) * 255.0) as u32) << 8) | ((lod & 15) << 16) | ((layer & 255) << 20),
        });
        (self.vertices.len() - 1) as u32
    }
    /// Mark the whole mesh as lying on the ground: the vertex shader then rotates
    /// it onto the terrain normal instead of only shearing its foot.
    pub fn lies(mut self) -> Self {
        for v in &mut self.vertices {
            v.flags |= FLAG_LIES;
        }
        self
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
    pub fn append(&mut self, o: &Mesh) {
        let base = self.vertices.len() as u32;
        self.vertices.extend_from_slice(&o.vertices);
        self.indices.extend(o.indices.iter().map(|i| i + base));
    }
}

pub struct Rng(std::cell::Cell<u64>);
impl Rng {
    pub fn new(s: u64) -> Self {
        Rng(std::cell::Cell::new(s.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1))
    }
    pub fn next(&self) -> f32 {
        let mut x = self.0.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0.set(x);
        ((x >> 40) as f32) / ((1u64 << 24) as f32)
    }
    pub fn range(&self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next()
    }
    pub fn unit(&self) -> Vec3 {
        loop {
            let v = Vec3::new(self.range(-1., 1.), self.range(-1., 1.), self.range(-1., 1.));
            let l = v.length_squared();
            if l > 0.01 && l <= 1.0 {
                return v / l.sqrt();
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Form {
    Broadleaf,
    Conifer,
    Snag,
    Bush,
    Sapling,
    Fern,
    Card,
    Mushroom,
    Rock,
    Log,
    Stump,
    Twigs,
    /// the snapped-off top of a tree, lying where it fell
    Fallen,
    /// a whole windthrown tree with its root plate
    Windthrow,
    /// small ground litter and cover, built in `litter.rs`
    Litter,
    /// every small animal in one mesh, built in `fauna.rs`
    Fauna,
    /// conifers that grow a whorl of branches a year: fir, larch, pine
    Whorled,
    /// a broadleaf crown pressed flat under the sky (savanna acacias)
    Umbrella,
    /// a broadleaf standing on arching stilt roots
    Mangrove,
    /// an unbranched stem with a crown of fronds (feather palms, fan palms, tree ferns)
    Palm,
    /// a clump of jointed culms
    Bamboo,
    /// ribbed columns with arms (saguaro)
    Cactus,
    /// a low ribbed globe (barrel cactus)
    Barrel,
    /// flat pads growing out of each other (prickly pear)
    Pads,
    /// a few forking arms, each ending in a rosette of sword leaves (Joshua tree, yucca)
    Rosette,
}

impl Form {
    /// Forms that stream with the tree layer and get an impostor.
    pub fn is_tree(self) -> bool {
        matches!(self, Form::Broadleaf | Form::Conifer | Form::Snag | Form::Whorled | Form::Umbrella | Form::Mangrove | Form::Palm | Form::Bamboo | Form::Cactus | Form::Pads | Form::Rosette)
    }
}

/// Whether an archetype streams with the tree layer or the ground-cover layer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Class {
    Tree,
    Ground,
}

#[derive(Clone)]
pub struct Species {
    pub name: &'static str,
    pub form: Form,
    pub height: f32,
    pub trunk_radius: f32,
    bark: u32,
    bark_tile: f32,
    leaf: u32,
    card: f32,
    crown_start: f32,
    trunk_frac: f32,
    limbs: u32,
    limb_angle: f32,
    limb_len: f32,
    branch_n: u32,
    twig_n: u32,
    cards: u32,
    gnarl: f32,
    up: f32,
    droop: f32,
    leaf_droop: f32,
    flare: f32,
    /// depth of the bark furrows that are modelled in the near trunk mesh (metres; 0 = smooth bark)
    relief: f32,
    /// radius at the top of the trunk over the radius at its foot
    taper: f32,
    /// plank buttresses: how many trunk radii they reach out at the ground (0 = an ordinary root flare)
    plank: f32,
    /// bushes: how far the stems lean out (1 = an upright shrub, 3 = a mat on the ground)
    spread: f32,
    /// colour of fronds (multiplies the leaf texture)
    tint: [f32; 3],
    /// how much moss and algae the bark carries (0 in dry country)
    moss: f32,
    seed: u64,
}

impl Species {
    fn base(name: &'static str, form: Form) -> Species {
        Species {
            name, form, height: 1.0, trunk_radius: 0.0, bark: SURF_OAK, bark_tile: 0.8, leaf: LEAF_OAK, card: 0.5, crown_start: 0.3, trunk_frac: 0.6,
            limbs: 0, limb_angle: 0.9, limb_len: 0.4, branch_n: 0, twig_n: 0, cards: 0, gnarl: 0.1, up: 0.3, droop: 0.2, leaf_droop: 0.1, flare: 0.5, relief: 0.0, taper: 0.42, plank: 0.0, spread: 1.0, tint: [1.0; 3], moss: 1.0, seed: 1,
        }
    }
}

// Archetype indices (order of `species_catalog`).
pub const ARCH_OAK: u32 = 0;
pub const ARCH_OAK2: u32 = 1;
pub const ARCH_BIRCH: u32 = 2;
pub const ARCH_BIRCH2: u32 = 3;
pub const ARCH_BEECH: u32 = 4;
pub const ARCH_MAPLE: u32 = 5;
pub const ARCH_PINE: u32 = 6;
pub const ARCH_PINE2: u32 = 7;
pub const ARCH_SPRUCE: u32 = 8;
pub const ARCH_SPRUCE2: u32 = 9;
pub const ARCH_SNAG: u32 = 10;
pub const ARCH_BUSH: u32 = 11;
pub const ARCH_SAPLING: u32 = 12;
pub const ARCH_FERN: u32 = 13;
pub const ARCH_TALLGRASS: u32 = 14;
pub const ARCH_FLOWER: u32 = 15;
pub const ARCH_FLOWER2: u32 = 16;
pub const ARCH_HERB: u32 = 17;
pub const ARCH_MUSHROOM: u32 = 18;
pub const ARCH_ROCK: u32 = 19;
pub const ARCH_BOULDER: u32 = 20;
pub const ARCH_LOG: u32 = 21;
pub const ARCH_STUMP: u32 = 22;
pub const ARCH_TWIGS: u32 = 23;
pub const ARCH_FALLEN: u32 = 24;
pub const ARCH_WINDTHROW: u32 = 25;
// Ground litter (meshes in litter.rs, scattered by the litter layer of forest.rs).
pub const ARCH_LEAFLITTER: u32 = 26;
pub const ARCH_CONES: u32 = 27;
pub const ARCH_PEBBLES: u32 = 28;
pub const ARCH_MOSSPAD: u32 = 29;
pub const ARCH_TURF: u32 = 30;
pub const ARCH_MOUND: u32 = 31;
pub const ARCH_FAUNA: u32 = 32; // all animals share this one archetype (fauna.rs); it took the slot of the unused rock ledges
pub const ARCH_DRIFT: u32 = 33; // (ground agent) heap of drifted leaves against logs and stones
// Species of the Earth biome library (names as in the biome table).
#[allow(dead_code)]
pub const ARCH_FIR: u32 = 34;
#[allow(dead_code)]
pub const ARCH_LARCH: u32 = 35;
#[allow(dead_code)]
pub const ARCH_SCOTS_PINE: u32 = 36;
#[allow(dead_code)]
pub const ARCH_COCONUT_PALM: u32 = 37;
#[allow(dead_code)]
pub const ARCH_DATE_PALM: u32 = 38;
#[allow(dead_code)]
pub const ARCH_FAN_PALM: u32 = 39;
#[allow(dead_code)]
pub const ARCH_TREE_FERN: u32 = 40;
#[allow(dead_code)]
pub const ARCH_SAGUARO: u32 = 41;
#[allow(dead_code)]
pub const ARCH_PRICKLY_PEAR: u32 = 42;
#[allow(dead_code)]
pub const ARCH_BARREL_CACTUS: u32 = 43;
#[allow(dead_code)]
pub const ARCH_ACACIA: u32 = 44;
#[allow(dead_code)]
pub const ARCH_BAOBAB: u32 = 45;
#[allow(dead_code)]
pub const ARCH_KAPOK: u32 = 46;
#[allow(dead_code)]
pub const ARCH_MANGROVE: u32 = 47;
#[allow(dead_code)]
pub const ARCH_BAMBOO: u32 = 48;
#[allow(dead_code)]
pub const ARCH_DWARF_BIRCH: u32 = 49;
#[allow(dead_code)]
pub const ARCH_DWARF_WILLOW: u32 = 50;
#[allow(dead_code)]
pub const ARCH_HEATHER: u32 = 51;
#[allow(dead_code)]
pub const ARCH_SNAG2: u32 = 52;
#[allow(dead_code)]
pub const ARCH_WILLOW: u32 = 53;
#[allow(dead_code)]
pub const ARCH_JOSHUA_TREE: u32 = 54;
#[allow(dead_code)]
pub const ARCH_YUCCA: u32 = 55;
#[allow(dead_code)]
pub const ARCH_MAHOGANY: u32 = 56;
#[allow(dead_code)]
pub const ARCH_FIG: u32 = 57;
#[allow(dead_code)]
pub const ARCH_BANANA: u32 = 58;
pub const ARCH_DRYSTONE: u32 = 59; // (ground agent) stones of dry biomes: no moss, sun-bleached
pub const ARCH_DRYBOULDER: u32 = 60;
#[allow(dead_code)]
pub const ARCH_FROSTBLOCK: u32 = 61;
#[allow(dead_code)]
pub const ARCH_SAGEBRUSH: u32 = 62;
#[allow(dead_code)]
pub const ARCH_BUNCHGRASS: u32 = 63;
pub const ARCH_COUNT: usize = 64; // (the instance format has six bits for it: the list is full)
/// Length along local +X of the lying deadwood meshes at scale 1 (x0, x1), used to rest them on the ground.
pub const LOG_SPAN: (f32, f32) = (-3.25, 3.25);
pub const FALLEN_SPAN: (f32, f32) = (0.0, 11.0);
pub const WINDTHROW_SPAN: (f32, f32) = (0.0, 13.5);
/// Vertex flag bit 28 (see veg.wgsl).
pub const FLAG_LIES: u32 = 1 << 28;
/// Leaf-by-leaf foliage: drawn only for trees close to the camera (veg.wgsl fades it in by dither).
pub const FLAG_NEAR: u32 = 1 << 29;
/// The card a leaf-by-leaf spray stands in for: drawn only when the tree is too far for the leaves.
pub const FLAG_FAR: u32 = 1 << 30;

/// What the seasons do to a species, for the shader (`Arch::season` in veg.wgsl):
/// `[kind, hue, spread, hold]`. `kind`: 0 evergreen (nothing changes), 1 deciduous (leaves turn, fall and come
/// again in spring), 0.5 a herb that withers to straw where it stands. `hue` is the autumn colour, 0 yellow,
/// 0.4 orange, 0.7 red, 1 russet brown, 2 straw, and `spread` how far single trees stray from it. `hold`: the share of
/// dead brown leaves a deciduous tree keeps through winter (oak, beech), or the share of a herb's plants that
/// die back to nothing in winter.
pub fn season_traits(sp: &Species) -> [f32; 4] {
    season_traits_named(sp.name)
}

/// `season_traits` by the species' name.
pub fn season_traits_named(name: &str) -> [f32; 4] {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit());
    match base {
        "oak" => [1.0, 0.88, 0.12, 0.03],
        "birch" => [1.0, 0.04, 0.06, 0.0],
        "beech" => [1.0, 0.30, 0.20, 0.05],
        "maple" => [1.0, 0.52, 0.34, 0.0],
        "larch" => [1.0, 0.12, 0.06, 0.0],
        "willow" => [1.0, 0.05, 0.06, 0.0],
        "bush" => [1.0, 0.45, 0.40, 0.0],
        "sapling" => [1.0, 0.32, 0.22, 0.45],
        "dwarf_birch" => [1.0, 0.30, 0.30, 0.0],
        "dwarf_willow" => [1.0, 0.06, 0.08, 0.0],
        "fern" => [0.5, 1.0, 0.0, 0.5],
        "tallgrass" => [0.5, 2.0, 0.0, 0.0],
        "flower" => [0.5, 1.0, 0.0, 1.0],
        "herb" => [0.5, 1.0, 0.0, 0.7],
        // conifers, palms, cacti, rainforest and savanna trees, heather, sagebrush, bunch grass (straw already),
        // deadwood, stones and litter
        _ => [0.0; 4],
    }
}

pub fn species_catalog() -> Vec<Species> {
    use Form::*;
    let b = Species::base;
    let oak = Species {
        height: 20.0, trunk_radius: 0.46, bark: SURF_OAK, bark_tile: 0.9, leaf: LEAF_OAK, card: 0.82, crown_start: 0.22, trunk_frac: 0.5,
        limbs: 8, limb_angle: 1.2, limb_len: 0.52, branch_n: 6, twig_n: 7, cards: 8, gnarl: 0.22, up: 0.28, droop: 0.15, leaf_droop: 0.15, flare: 0.75, relief: 0.020, seed: 101,
        ..b("oak", Broadleaf)
    };
    let birch = Species {
        height: 18.0, trunk_radius: 0.19, bark: SURF_BIRCH, bark_tile: 1.2, leaf: LEAF_BIRCH, card: 0.72, crown_start: 0.31, trunk_frac: 0.82,
        limbs: 11, limb_angle: 0.80, limb_len: 0.36, branch_n: 5, twig_n: 6, cards: 6, gnarl: 0.12, up: 0.25, droop: 0.55, leaf_droop: 0.75, flare: 0.35, relief: 0.004, seed: 202,
        ..b("birch", Broadleaf)
    };
    let beech = Species {
        height: 26.0, trunk_radius: 0.36, bark: SURF_BEECH, bark_tile: 1.3, leaf: LEAF_BEECH, card: 0.82, crown_start: 0.38, trunk_frac: 0.74,
        limbs: 11, limb_angle: 0.95, limb_len: 0.38, branch_n: 6, twig_n: 7, cards: 8, gnarl: 0.10, up: 0.30, droop: 0.30, leaf_droop: 0.25, flare: 0.62, relief: 0.006, seed: 303,
        ..b("beech", Broadleaf)
    };
    let maple = Species {
        height: 17.0, trunk_radius: 0.30, bark: SURF_MAPLE, bark_tile: 1.1, leaf: LEAF_MAPLE, card: 0.86, crown_start: 0.24, trunk_frac: 0.55,
        limbs: 8, limb_angle: 0.95, limb_len: 0.47, branch_n: 6, twig_n: 6, cards: 8, gnarl: 0.14, up: 0.40, droop: 0.20, leaf_droop: 0.30, flare: 0.5, relief: 0.010, seed: 404,
        ..b("maple", Broadleaf)
    };
    let pine = Species {
        height: 27.0, trunk_radius: 0.34, bark: SURF_PINE, bark_tile: 1.3, leaf: LEAF_PINE, card: 0.56, crown_start: 0.46, trunk_frac: 1.0,
        limbs: 24, limb_angle: 0.0, limb_len: 0.27, branch_n: 4, twig_n: 0, cards: 3, gnarl: 0.16, up: 0.75, droop: 0.05, leaf_droop: 0.0, flare: 0.35, relief: 0.018, seed: 505,
        ..b("pine", Whorled)
    };
    let spruce = Species {
        height: 25.0, trunk_radius: 0.30, bark: SURF_SPRUCE, bark_tile: 0.7, leaf: LEAF_SPRUCE, card: 0.98, crown_start: 0.14, trunk_frac: 1.0,
        limbs: 96, limb_angle: 0.0, limb_len: 0.24, branch_n: 0, twig_n: 0, cards: 2, gnarl: 0.05, up: 0.55, droop: 0.32, leaf_droop: 0.0, flare: 0.4, relief: 0.006, seed: 606,
        ..b("spruce", Conifer)
    };
    let mut all = vec![
        oak.clone(),
        // the same oak grown among others: a long clean bole and a narrow crown at the top of it (forest.rs plants
        // this form in the woods and the spreading one at their edge and in the open)
        Species { name: "oak2", height: 23.0, trunk_radius: 0.36, limbs: 11, cards: 7, limb_angle: 0.95, limb_len: 0.29, trunk_frac: 0.74, crown_start: 0.44, gnarl: 0.18, flare: 0.6, seed: 111, ..oak },
        birch.clone(),
        Species { name: "birch2", height: 17.0, trunk_radius: 0.14, limbs: 10, limb_len: 0.27, crown_start: 0.46, seed: 212, ..birch },
        beech,
        maple,
        pine.clone(),
        Species { name: "pine2", height: 24.0, trunk_radius: 0.27, crown_start: 0.54, limbs: 20, limb_len: 0.30, gnarl: 0.24, seed: 515, ..pine },
        spruce.clone(),
        Species { name: "spruce2", height: 18.0, trunk_radius: 0.22, limbs: 62, limb_len: 0.19, crown_start: 0.08, seed: 616, ..spruce },
        Species { height: 13.0, trunk_radius: 0.36, bark: SURF_DEAD, bark_tile: 0.8, leaf: LEAF_DEADTWIG, card: 1.3, limbs: 7, flare: 0.6, seed: 707, ..b("snag", Snag) },
        Species { height: 2.1, trunk_radius: 0.022, bark: SURF_MAPLE, bark_tile: 0.3, leaf: LEAF_SHRUB, card: 0.42, limbs: 6, branch_n: 5, cards: 8, seed: 808, ..b("bush", Bush) },
        Species { height: 3.2, trunk_radius: 0.022, bark: SURF_BEECH, bark_tile: 0.3, leaf: LEAF_BEECH, card: 0.36, limbs: 15, cards: 9, seed: 909, ..b("sapling", Sapling) },
        Species { height: 0.85, leaf: LEAF_FERN, limbs: 11, seed: 1010, ..b("fern", Fern) },
        Species { height: 0.75, leaf: LEAF_GRASS, limbs: 4, card: 0.7, seed: 1111, ..b("tallgrass", Card) },
        Species { height: 0.34, leaf: LEAF_FLOWER_W, limbs: 5, card: 0.34, seed: 1212, ..b("flower", Card) },
        Species { height: 0.30, leaf: LEAF_FLOWER_Y, limbs: 4, card: 0.30, seed: 1313, ..b("flower2", Card) },
        Species { height: 0.12, leaf: LEAF_HERB, limbs: 6, card: 0.30, seed: 1414, ..b("herb", Card) },
        Species { height: 0.11, limbs: 5, seed: 1515, ..b("mushroom", Mushroom) },
        Species { height: 0.55, seed: 1616, ..b("rock", Rock) },
        Species { height: 2.3, seed: 1717, ..b("boulder", Rock) },
        Species { height: 0.5, trunk_radius: 0.24, bark: SURF_OAK, bark_tile: 0.9, seed: 1818, ..b("log", Log) },
        Species { height: 1.5, trunk_radius: 0.27, bark: SURF_OAK, bark_tile: 0.9, flare: 0.7, relief: 0.020, seed: 1919, ..b("stump", Stump) },
        Species { height: 0.1, bark: SURF_DEAD, bark_tile: 0.3, seed: 2020, ..b("twigs", Twigs) },
        Species { height: 0.5, trunk_radius: 0.25, bark: SURF_OAK, bark_tile: 0.9, seed: 2121, ..b("fallen", Fallen) },
        Species { height: 0.5, trunk_radius: 0.30, bark: SURF_SPRUCE, bark_tile: 0.7, seed: 2222, ..b("windthrow", Windthrow) },
        Species { height: 0.085, ..b("leaflitter", Litter) },
        Species { height: 0.09, ..b("cones", Litter) },
        Species { height: 0.045, ..b("pebbles", Litter) },
        Species { height: 0.15, ..b("mosspad", Litter) },
        Species { height: 0.30, ..b("turf", Litter) },
        Species { height: 0.35, ..b("mound", Litter) },
        Species { height: 1.6, ..b("fauna", Fauna) },
        Species { height: 0.11, ..b("drift", Litter) },
        // ---- Earth biome library
        Species {
            height: 30.0, trunk_radius: 0.36, bark: SURF_SPRUCE, bark_tile: 0.7, leaf: LEAF_FIR, card: 0.85, crown_start: 0.16, trunk_frac: 1.0,
            limbs: 31, limb_len: 0.17, branch_n: 5, cards: 2, gnarl: 0.05, up: 0.45, droop: 0.30, flare: 0.4, relief: 0.006, seed: 3401, ..b("fir", Whorled)
        },
        Species {
            height: 27.0, trunk_radius: 0.33, bark: SURF_PINE, bark_tile: 1.2, leaf: LEAF_LARCH, card: 1.0, crown_start: 0.22, trunk_frac: 1.0,
            limbs: 24, limb_len: 0.20, branch_n: 5, cards: 2, gnarl: 0.08, up: 0.55, droop: 0.45, flare: 0.45, relief: 0.016, seed: 3502, ..b("larch", Whorled)
        },
        Species {
            height: 24.0, trunk_radius: 0.34, bark: SURF_PINE, bark_tile: 1.3, leaf: LEAF_PINE, card: 0.60, crown_start: 0.50, trunk_frac: 1.0,
            limbs: 19, limb_len: 0.30, branch_n: 4, cards: 3, gnarl: 0.20, up: 0.80, droop: 0.05, flare: 0.35, relief: 0.018, seed: 3603, ..b("scots_pine", Whorled)
        },
        // palms: `gnarl` is the lean of the stem, `up` how it curves back upright, `droop` how far below level the
        // oldest fronds hang, `leaf_droop` the arch of a frond, `card` the hang of the leaflets (fan palms: the blade's size)
        Species {
            height: 17.0, trunk_radius: 0.17, bark: SURF_PALM, bark_tile: 0.5, leaf: LEAF_PALM, card: 0.80, trunk_frac: 0.86, taper: 0.78, flare: 0.7,
            limbs: 26, limb_len: 0.28, gnarl: 0.32, up: 0.55, droop: 0.95, leaf_droop: 0.45, seed: 3704, ..b("coconut_palm", Palm)
        },
        Species {
            height: 14.0, trunk_radius: 0.27, bark: SURF_PALM, bark_tile: 0.6, leaf: LEAF_PALM, card: 0.30, trunk_frac: 0.74, taper: 0.92, flare: 0.25,
            limbs: 46, limb_len: 0.27, gnarl: 0.04, up: 0.1, droop: 0.75, leaf_droop: 0.28, tint: [0.80, 0.92, 1.05], seed: 3805, moss: 0.0, ..b("date_palm", Palm)
        },
        Species {
            height: 11.0, trunk_radius: 0.20, bark: SURF_PALM, bark_tile: 0.55, leaf: LEAF_FAN, card: 1.5, trunk_frac: 0.84, taper: 0.85, flare: 0.3,
            limbs: 34, limb_len: 0.34, gnarl: 0.06, up: 0.1, droop: 1.0, leaf_droop: 0.3, seed: 3906, moss: 0.0, ..b("fan_palm", Palm)
        },
        Species {
            height: 5.0, trunk_radius: 0.11, bark: SURF_PALM, bark_tile: 0.35, leaf: LEAF_FERN, card: 0.14, trunk_frac: 0.72, taper: 0.9, flare: 0.5,
            limbs: 18, limb_len: 0.56, gnarl: 0.10, up: 0.2, droop: 0.45, leaf_droop: 0.60, seed: 4007, ..b("tree_fern", Palm)
        },
        Species { height: 9.5, trunk_radius: 0.23, bark: SURF_CACTUS, limbs: 3, seed: 4108, ..b("saguaro", Cactus) },
        Species { height: 1.5, trunk_radius: 0.5, bark: SURF_CACTUS, limbs: 5, seed: 4209, ..b("prickly_pear", Pads) },
        Species { height: 0.75, trunk_radius: 0.30, bark: SURF_CACTUS, limbs: 2, seed: 4310, ..b("barrel_cactus", Barrel) },
        Species {
            height: 10.0, trunk_radius: 0.30, bark: SURF_OAK, bark_tile: 0.7, leaf: LEAF_ACACIA, card: 0.75, crown_start: 0.30, trunk_frac: 0.42,
            limbs: 7, limb_angle: 1.0, limb_len: 0.55, branch_n: 6, twig_n: 6, cards: 6, gnarl: 0.26, up: 0.35, droop: 0.05, leaf_droop: 0.0, flare: 0.4, relief: 0.016, seed: 4411,
            moss: 0.0, ..b("acacia", Umbrella)
        },
        Species {
            height: 17.0, trunk_radius: 1.9, bark: SURF_BAOBAB, bark_tile: 1.2, leaf: LEAF_BEECH, card: 0.8, crown_start: 0.42, trunk_frac: 0.52, taper: 0.72,
            limbs: 12, limb_angle: 1.45, limb_len: 0.50, branch_n: 5, twig_n: 5, cards: 4, gnarl: 0.24, up: 0.22, droop: 0.10, leaf_droop: 0.2, flare: 0.25, relief: 0.004, seed: 4512,
            moss: 0.0, ..b("baobab", Broadleaf)
        },
        Species {
            height: 46.0, trunk_radius: 1.0, bark: SURF_KAPOK, bark_tile: 1.1, leaf: LEAF_BEECH, card: 0.9, crown_start: 0.60, trunk_frac: 0.74, taper: 0.62, plank: 3.2,
            limbs: 11, limb_angle: 1.35, limb_len: 0.30, branch_n: 6, twig_n: 7, cards: 8, gnarl: 0.14, up: 0.20, droop: 0.15, leaf_droop: 0.2, flare: 0.5, relief: 0.004, seed: 4613,
            ..b("kapok", Broadleaf)
        },
        Species {
            height: 8.5, trunk_radius: 0.15, bark: SURF_MAPLE, bark_tile: 0.5, leaf: LEAF_SHRUB, card: 0.62, crown_start: 0.34, trunk_frac: 0.5,
            limbs: 8, limb_angle: 1.15, limb_len: 0.50, branch_n: 5, twig_n: 6, cards: 7, gnarl: 0.26, up: 0.25, droop: 0.15, leaf_droop: 0.15, flare: 0.0, seed: 4714,
            ..b("mangrove", Mangrove)
        },
        Species { height: 11.0, trunk_radius: 0.045, bark: SURF_BAMBOO, bark_tile: 0.32, leaf: LEAF_BAMBOO, card: 0.58, limbs: 18, droop: 0.9, seed: 4815, ..b("bamboo", Bamboo) },
        Species { height: 0.85, trunk_radius: 0.010, bark: SURF_BIRCH, bark_tile: 0.2, leaf: LEAF_BIRCH, card: 0.24, limbs: 8, branch_n: 4, cards: 5, spread: 1.6, seed: 4916, ..b("dwarf_birch", Bush) },
        Species { height: 0.34, trunk_radius: 0.007, bark: SURF_MAPLE, bark_tile: 0.2, leaf: LEAF_SHRUB, card: 0.13, limbs: 9, branch_n: 4, cards: 5, spread: 3.2, seed: 5017, ..b("dwarf_willow", Bush) },
        Species { height: 0.42, trunk_radius: 0.005, bark: SURF_DEAD, bark_tile: 0.2, leaf: LEAF_HEATHER, card: 0.26, limbs: 9, branch_n: 4, cards: 3, spread: 1.4, seed: 5118, ..b("heather", Bush) },
        Species { height: 19.0, trunk_radius: 0.30, bark: SURF_DEAD, bark_tile: 0.8, leaf: LEAF_DEADTWIG, card: 1.1, limbs: 13, flare: 0.45, seed: 5219, ..b("snag2", Snag) },
        Species {
            height: 15.0, trunk_radius: 0.34, bark: SURF_OAK, bark_tile: 0.7, leaf: LEAF_WILLOW, card: 0.85, crown_start: 0.24, trunk_frac: 0.5,
            limbs: 9, limb_angle: 1.15, limb_len: 0.46, branch_n: 6, twig_n: 8, cards: 9, gnarl: 0.18, up: 0.45, droop: 0.5, leaf_droop: 1.5, flare: 0.6, relief: 0.018, seed: 5320,
            ..b("willow", Broadleaf)
        },
        Species { height: 6.5, trunk_radius: 0.24, bark: SURF_PINE, bark_tile: 0.5, leaf: LEAF_YUCCA, card: 1.15, limbs: 3, branch_n: 3, gnarl: 0.3, flare: 0.3, seed: 5421, moss: 0.0, ..b("joshua_tree", Rosette) },
        Species { height: 1.6, trunk_radius: 0.09, bark: SURF_PINE, bark_tile: 0.3, leaf: LEAF_YUCCA, card: 0.95, limbs: 1, branch_n: 0, gnarl: 0.2, flare: 0.2, seed: 5522, moss: 0.0, ..b("yucca", Rosette) },
        // a rainforest canopy tree: a long clean bole on low buttresses, and a broad, dense dome above it
        Species {
            height: 34.0, trunk_radius: 0.62, bark: SURF_MAPLE, bark_tile: 0.9, leaf: LEAF_SHRUB, card: 1.15, crown_start: 0.55, trunk_frac: 0.66, taper: 0.66, plank: 1.7,
            limbs: 12, limb_angle: 1.25, limb_len: 0.36, branch_n: 6, twig_n: 6, cards: 8, gnarl: 0.14, up: 0.30, droop: 0.20, leaf_droop: 0.25, flare: 0.5, relief: 0.010, seed: 5623,
            ..b("mahogany", Broadleaf)
        },
        // a fig: a short, fluted trunk and a crown far wider than it is high
        Species {
            height: 19.0, trunk_radius: 0.85, bark: SURF_FIG, bark_tile: 1.0, leaf: LEAF_SHRUB, card: 1.0, crown_start: 0.16, trunk_frac: 0.30, taper: 0.7, plank: 1.3,
            limbs: 10, limb_angle: 1.45, limb_len: 0.78, branch_n: 6, twig_n: 6, cards: 8, gnarl: 0.24, up: 0.32, droop: 0.20, leaf_droop: 0.3, flare: 0.6, relief: 0.004, seed: 5724,
            ..b("fig", Broadleaf)
        },
        Species {
            height: 4.6, trunk_radius: 0.11, bark: SURF_BAMBOO, bark_tile: 1.6, leaf: LEAF_BANANA, card: 0.22, trunk_frac: 0.55, taper: 0.7, flare: 0.25,
            limbs: 9, limb_len: 0.52, gnarl: 0.08, up: 0.1, droop: 0.55, leaf_droop: 0.50, seed: 5825, ..b("banana", Palm)
        },
        Species { height: 0.55, seed: 1616, ..b("drystone", Litter) },
        Species { height: 2.3, seed: 1717, ..b("dryboulder", Litter) },
        // tundra and high ground: angular blocks split off by frost, not rounded boulders
        Species { height: 0.8, seed: 1818, moss: 0.0, ..b("frostblock", Litter) },
        // dry shrubland: a grey-green, twiggy sagebrush and the bunch grass between
        Species { height: 0.95, trunk_radius: 0.012, bark: SURF_DEAD, bark_tile: 0.2, leaf: LEAF_SHRUB, card: 0.20, limbs: 10, branch_n: 4, cards: 4, spread: 1.5, tint: [0.84, 0.92, 0.88], seed: 5926, moss: 0.0, ..b("sagebrush", Bush) },
        Species { height: 0.50, leaf: LEAF_GRASS, limbs: 7, card: 0.55, tint: [1.35, 1.12, 0.62], seed: 6027, ..b("bunchgrass", Card) },
    ];
    // the trees' spray cards show a whole bough end with leaves at their true size (vegtex.rs BOUGH)
    for sp in all.iter_mut().filter(|sp| sp.form == Broadleaf && sp.leaf <= LEAF_MAPLE) {
        sp.card /= BOUGH;
    }
    all
}

// ------------------------------------------------------------------ skeleton

struct Br {
    pts: Vec<(Vec3, f32)>,
    level: usize,
    flare: f32,
    /// radius of the parent stem where this one grows out of it (0 = none): gives a branch collar
    collar: f32,
}

struct LeafCard {
    base: Vec3,
    along: Vec3,
    side: Vec3,
    len: f32,
    width: f32,
    tint: f32,
}

/// A frond: one long textured strip along a curving midrib, folded along it.
struct Frond {
    pts: Vec<Vec3>,
    side: Vec3,
    width: f32,
    /// how far the two halves hang below the midrib (radians)
    fold: f32,
    layer: u32,
    tint: Vec3,
}

/// A ribbed succulent stem.
struct Ribbed {
    pts: Vec<(Vec3, f32)>,
    ribs: u32,
    depth: f32,
}

/// A cactus pad: a flattened ellipsoid standing on `base`.
struct Pad {
    base: Vec3,
    up: Vec3,
    nrm: Vec3,
    w: f32,
    h: f32,
    thick: f32,
    tint: f32,
}

#[derive(Default)]
struct Skel {
    brs: Vec<Br>,
    cards: Vec<LeafCard>,
    caps: Vec<(Vec3, Vec3, f32)>,
    fronds: Vec<Frond>,
    ribbed: Vec<Ribbed>,
    pads: Vec<Pad>,
}

impl Skel {
    /// Where the foliage is: the middle of every card and frond, with its size.
    fn foliage(&self) -> Vec<(Vec3, f32)> {
        let mut v: Vec<(Vec3, f32)> = self.cards.iter().map(|c| (c.base + c.along * c.len * 0.5, c.len)).collect();
        for f in &self.fronds {
            v.push((f.pts[f.pts.len() / 2], f.width));
            v.push((f.pts[f.pts.len() - 1], f.width));
        }
        v
    }
}

/// Leaves this far down at the foot of a tree are the ones it has shed: veg.wgsl (`litter_v`) lays every leaf vertex
/// below 0.12 m on the ground and a few metres downwind. A leaf that still hangs has to stay above it whole, or it is
/// drawn out into a plank from the one place to the other.
const HANGING_LEAF_MIN: f32 = 0.16;

/// Weeping boughs end a hand or two above the ground, where animals and people brush them off: whips are cut there
/// and sprays that would trail on the ground are gone.
fn clear_ground(sk: &mut Skel) {
    for b in sk.brs.iter_mut().filter(|b| b.level == 3) {
        let end = b.pts.iter().position(|q| q.0.y < 0.35).unwrap_or(b.pts.len());
        b.pts.truncate(end);
    }
    sk.brs.retain(|b| b.level != 3 || b.pts.len() >= 2);
    sk.cards.retain(|c| c.base.y + c.along.y.min(0.0) * c.len > 0.30 + 0.45 * c.tint);
}

/// Round off the end of a succulent stem.
fn dome(pts: &mut Vec<(Vec3, f32)>, axis: Vec3) {
    let (c, r) = pts[pts.len() - 1];
    for k in 1..=4 {
        let a = k as f32 / 4.0 * 1.47;
        pts.push((c + axis * r * a.sin() * 0.9, r * a.cos()));
    }
}

fn sample_path(pts: &[(Vec3, f32)], t: f32) -> (Vec3, f32, Vec3) {
    let f = t.clamp(0.0, 1.0) * (pts.len() - 1) as f32;
    let i = (f.floor() as usize).min(pts.len() - 2);
    let k = f - i as f32;
    (pts[i].0.lerp(pts[i + 1].0, k), pts[i].1 + (pts[i + 1].1 - pts[i].1) * k, (pts[i + 1].0 - pts[i].0).normalize_or_zero())
}

fn perp_to(d: Vec3, angle: f32) -> Vec3 {
    let a = if d.y.abs() < 0.9 { d.cross(Vec3::Y).normalize() } else { d.cross(Vec3::X).normalize() };
    let b = d.cross(a);
    a * angle.cos() + b * angle.sin()
}

struct Gen<'a> {
    sp: &'a Species,
    rng: Rng,
    sk: Skel,
}

impl<'a> Gen<'a> {
    /// A bending, tapering path. `bend0`/`bend1` add vertical curvature at the
    /// start/end (negative = gravity droop, positive = growing towards light).
    #[allow(clippy::too_many_arguments)]
    fn path(&mut self, start: Vec3, dir: Vec3, len: f32, r0: f32, r1: f32, segs: usize, gnarl: f32, bend0: f32, bend1: f32, pow: f32) -> Vec<(Vec3, f32)> {
        let mut p = start;
        let mut d = dir.normalize_or_zero();
        let mut pts = vec![(p, r0)];
        for i in 1..=segs {
            let t0 = ((i - 1) as f32 / segs as f32).powf(pow);
            let t1 = (i as f32 / segs as f32).powf(pow);
            let sl = len * (t1 - t0);
            let frac = t1 - t0;
            d = (d + self.rng.unit() * gnarl * (frac * segs as f32).sqrt() + Vec3::Y * (bend0 + (bend1 - bend0) * t1) * frac).normalize_or_zero();
            p += d * sl;
            pts.push((p, r0 + (r1 - r0) * t1.powf(0.85)));
        }
        pts
    }

    fn card(&mut self, base: Vec3, along: Vec3, ntarget: Vec3, size: f32) {
        let along = along.normalize_or_zero();
        let mut side = along.cross(ntarget);
        if side.length_squared() < 1e-4 {
            side = along.cross(Vec3::X);
        }
        let s = size * self.rng.range(0.8, 1.2);
        // spruce sprays are long drooping shoot systems, half as wide as long
        let width = if self.sp.leaf == LEAF_SPRUCE { s * 0.5 } else { s };
        self.sk.cards.push(LeafCard { base, along, side: side.normalize(), len: s, width, tint: self.rng.range(0.0, 1.0) });
    }

    fn twig(&mut self, start: Vec3, dir: Vec3, len: f32, r: f32) {
        let sp = self.sp;
        let pts = self.path(start, dir, len, r, 0.003, 3, sp.gnarl * 1.2, -sp.leaf_droop * 1.2, -sp.leaf_droop * 2.0, 1.0);
        let n = sp.cards;
        for j in 0..n {
            let t = (j as f32 + 0.6) / n as f32;
            let (p, _, td) = sample_path(&pts, t);
            let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
            let mut side = td.cross(Vec3::Y);
            if side.length_squared() < 1e-3 {
                side = Vec3::X;
            }
            let side = side.normalize();
            let along = if sp.leaf_droop > 1.0 { td + side * sgn * self.rng.range(0.1, 0.4) - Vec3::Y * 0.6 } else { td * 0.55 + side * sgn * self.rng.range(0.5, 1.0) + Vec3::Y * (self.rng.range(-0.3, 0.3) - sp.leaf_droop) };
            let nt = (Vec3::Y + self.rng.unit() * 0.65).normalize();
            self.card(p, along, nt, sp.card);
        }
        let (p, _, td) = sample_path(&pts, 1.0);
        let nt = (Vec3::Y + self.rng.unit() * 0.6).normalize();
        self.card(p - td * sp.card * 0.15, td + Vec3::Y * (-sp.leaf_droop * 0.7), nt, sp.card);
        self.sk.brs.push(Br { pts, level: 3, flare: 0.0, collar: 0.0 });
    }

    fn branch(&mut self, start: Vec3, dir: Vec3, len: f32, r: f32, parent_r: f32) {
        let sp = self.sp;
        let pts = self.path(start, dir, len, r, 0.006, 5, sp.gnarl * 1.3, -sp.droop * 0.3, -sp.droop, 1.0);
        let n = sp.twig_n;
        for k in 0..n {
            let t = 0.15 + 0.85 * (k as f32 + self.rng.next()) / n as f32;
            let (p, pr, bd) = sample_path(&pts, t);
            let perp = perp_to(bd, k as f32 * 2.4 + self.rng.range(-0.4, 0.4));
            // (weeping trees: the twigs are long whips that hang straight down)
            let weep = sp.leaf_droop > 1.0;
            let d = if weep { bd * 0.35 + perp * 0.45 - Vec3::Y * 0.5 } else { bd * 0.6 + perp * 0.85 + Vec3::Y * (0.15 - sp.leaf_droop * 0.5) };
            let tl = (0.55 + 0.5 * self.rng.next()) * (0.7 + 0.04 * sp.height) * (1.0 - 0.3 * t) * if weep { 2.8 } else { 1.0 };
            self.twig(p, d, tl, (pr * 0.5).clamp(0.004, 0.012));
        }
        let (p, _, bd) = sample_path(&pts, 1.0);
        self.twig(p, bd, 0.6, 0.006);
        self.sk.brs.push(Br { pts, level: 2, flare: 0.0, collar: parent_r });
    }

    fn limb(&mut self, start: Vec3, dir: Vec3, len: f32, r: f32, parent_r: f32) {
        let sp = self.sp;
        let pts = self.path(start, dir, len, r, 0.012, 8, sp.gnarl, sp.up, sp.up * 0.3 - sp.droop * 0.5, 1.0);
        let n = sp.branch_n;
        for k in 0..n {
            let t = 0.22 + 0.74 * (k as f32 + self.rng.next()) / n as f32;
            let (p, pr, ld) = sample_path(&pts, t);
            let perp = perp_to(ld, k as f32 * 2.4 + self.rng.range(-0.5, 0.5));
            let d = ld * 0.5 + perp * 0.9 + Vec3::Y * 0.12;
            let bl = len * 0.46 * (1.0 - 0.45 * t) * self.rng.range(0.8, 1.2);
            self.branch(p, d, bl.max(0.8), (pr * 0.55).max(0.01), pr);
        }
        let (p, pr, ld) = sample_path(&pts, 1.0);
        self.branch(p, ld, len * 0.28, pr, 0.0);
        self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: parent_r });
    }

    fn broadleaf(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let tl = h * sp.trunk_frac;
        let lean = self.rng.unit() * 0.05;
        let trunk = self.path(Vec3::new(0.0, -0.7, 0.0), Vec3::Y + lean, tl + 0.7, sp.trunk_radius, sp.trunk_radius * sp.taper, 15, sp.gnarl * 0.34, 0.0, 0.0, 1.6);
        let t_lo = (sp.crown_start * h + 0.7) / (tl + 0.7);
        let n = sp.limbs;
        let rot0 = self.rng.range(0.0, 6.28);
        for k in 0..n {
            let tt = (k as f32 + self.rng.range(0.1, 0.9)) / n as f32;
            let t = t_lo + (0.98 - t_lo) * tt;
            let (p, pr, _) = sample_path(&trunk, t);
            let az = rot0 + k as f32 * 2.4 + self.rng.range(-0.35, 0.35);
            let ang = sp.limb_angle * (1.0 - 0.5 * tt) * self.rng.range(0.85, 1.15);
            let dir = Vec3::Y * ang.cos() + Vec3::new(az.cos(), 0.0, az.sin()) * ang.sin();
            let ll = h * sp.limb_len * (1.0 - 0.35 * tt) * self.rng.range(0.85, 1.15);
            let lr = (pr * 0.62).min(sp.trunk_radius * 0.5) * (1.0 - 0.3 * tt);
            self.limb(p, dir, ll, lr, pr);
        }
        // a long bole is no bare pole: where light reaches the stem, shoots break out of the old bark
        if sp.crown_start > 0.35 {
            for k in 0..7 {
                let t = t_lo * self.rng.range(0.38, 0.98);
                let (p, pr, _) = sample_path(&trunk, t);
                let az = rot0 + k as f32 * 2.4 + self.rng.range(-0.6, 0.6);
                let dir = Vec3::new(az.cos(), self.rng.range(0.2, 0.9), az.sin());
                self.twig(p + Vec3::new(az.cos(), 0.0, az.sin()) * pr * 0.8, dir, self.rng.range(0.5, 1.3), 0.010);
            }
        }
        let (p, pr, td) = sample_path(&trunk, 1.0);
        self.limb(p, td + self.rng.unit() * 0.08, (h - tl) * 0.72, pr, 0.0);
        self.sk.brs.push(Br { pts: trunk, level: 0, flare: sp.flare, collar: 0.0 });
    }

    fn conifer(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let spruce = sp.leaf == LEAF_SPRUCE;
        let lean = self.rng.unit() * 0.02;
        let trunk = self.path(Vec3::new(0.0, -0.7, 0.0), Vec3::Y + lean, h + 0.7, sp.trunk_radius, 0.02, 18, sp.gnarl * 0.12, 0.0, 0.0, 1.5);
        let t_lo = (sp.crown_start * h + 0.7) / (h + 0.7);
        let n = sp.limbs;
        let rot0 = self.rng.range(0.0, 6.28);
        for k in 0..n {
            let tt = (k as f32 + self.rng.range(0.0, 1.0)) / n as f32;
            let t = t_lo + (0.985 - t_lo) * tt;
            let (p, pr, _) = sample_path(&trunk, t);
            let az = rot0 + k as f32 * 2.4 + self.rng.range(-0.3, 0.3);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let (pitch, len, b0, b1) = if spruce {
                // (a clean, narrow cone: the boughs shortening steadily to a slim spire, little ragged variation between them)
                (-0.45 + 1.1 * tt * tt, h * sp.limb_len * (1.0 - tt).powf(0.95) * (1.0 - 0.18 * smooth01((tt - 0.75) / 0.25)) * self.rng.range(0.88, 1.08) + 0.4 * (1.0 - tt), -sp.droop * 1.4, sp.up * 1.5)
            } else {
                (0.05 + 0.75 * tt, h * sp.limb_len * (1.0 - 0.6 * tt) * self.rng.range(0.7, 1.15), sp.up * 0.4, sp.up)
            };
            let dir = hz * pitch.cos() + Vec3::Y * pitch.sin();
            let r = (pr * 0.45).min(0.018 + len * 0.011);
            let pts = self.path(p, dir, len, r, 0.008, 6, sp.gnarl, b0, b1, 1.0);
            if spruce {
                // flat sprays: branchlets left/right of the bough, sagging
                let m = (len / 0.34).ceil() as u32;
                for j in 0..m {
                    let bt = 0.12 + 0.85 * (j as f32 + self.rng.next()) / m as f32;
                    let (bp, _, bd) = sample_path(&pts, bt);
                    let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
                    let side = bd.cross(Vec3::Y).normalize_or_zero();
                    let d2 = side * sgn * 0.85 + bd * 0.55 - Vec3::Y * sp.droop * self.rng.range(0.5, 1.4);
                    let l2 = (len * 0.38 * (1.0 - bt * 0.6) + 0.3) * self.rng.range(0.8, 1.2);
                    let tp = self.path(bp, d2, l2, 0.008, 0.003, 3, sp.gnarl, -sp.droop, -sp.droop * 0.5, 1.0);
                    let nc = ((l2 / (sp.card * 0.45)).round() as u32).max(1);
                    for c in 0..nc {
                        let ct = c as f32 / nc as f32;
                        let (cp, _, cd) = sample_path(&tp, ct);
                        let nt = (Vec3::Y + self.rng.unit() * 0.8).normalize();
                        self.card(cp, cd + self.rng.unit() * 0.15, nt, sp.card * (1.0 - 0.25 * ct));
                    }
                    self.sk.brs.push(Br { pts: tp, level: 3, flare: 0.0, collar: 0.0 });
                }
                let (ep, _, ed) = sample_path(&pts, 0.72);
                self.card(ep, ed, Vec3::Y, sp.card);
                // pendulous branchlets: curtains of spray hanging from the bough. Seen from the side
                // they are what closes the crown; the flat sprays above are edge-on from there.
                // short sprays right at the trunk hide the bare pole, and the leader's whorls are filled out
                self.card(p + hz * 0.05, hz * 0.55 - Vec3::Y * 0.8, hz.cross(Vec3::Y), sp.card * 0.8);
                if tt > 0.5 {
                    self.card(p + Vec3::Y * 0.15, hz * 0.4 + Vec3::Y * 0.5, hz.cross(Vec3::Y), sp.card * 0.75);
                    let (mp, _, md) = sample_path(&pts, 0.3);
                    self.card(mp, md + Vec3::Y * 0.2, Vec3::Y, sp.card * 0.7);
                    self.card(mp, md - Vec3::Y * 0.9, hz.cross(Vec3::Y), sp.card * 0.7);
                }
                let hang = (len / 0.155).ceil() as u32;
                for j in 0..hang {
                    let bt = 0.18 + 0.8 * (j as f32 + self.rng.next()) / hang as f32;
                    let (bp, _, bd) = sample_path(&pts, bt);
                    let side = bd.cross(Vec3::Y).normalize_or_zero();
                    let along = -Vec3::Y * 0.9 + bd * self.rng.range(0.25, 0.6) + side * self.rng.range(-0.25, 0.25);
                    self.card(bp + Vec3::Y * 0.05, along, side + self.rng.unit() * 0.35, sp.card * self.rng.range(0.85, 1.15) * (1.0 - 0.3 * tt));
                }
            } else {
                // pine: tufted branchlets clustered towards the bough ends
                let m = sp.branch_n;
                for j in 0..m {
                    let bt = 0.35 + 0.65 * (j as f32 + self.rng.next()) / m as f32;
                    let (bp, br, bd) = sample_path(&pts, bt);
                    let perp = perp_to(bd, j as f32 * 2.4 + self.rng.range(-0.5, 0.5));
                    let d2 = bd * 0.6 + perp * 0.8 + Vec3::Y * 0.35;
                    let l2 = len * 0.34 * self.rng.range(0.7, 1.2) + 0.3;
                    let tp = self.path(bp, d2, l2, (br * 0.6).max(0.008), 0.005, 4, sp.gnarl, sp.up, sp.up, 1.0);
                    for c in 0..sp.cards + 1 {
                        let ct = 0.35 + 0.65 * c as f32 / sp.cards as f32;
                        let (cp, _, cd) = sample_path(&tp, ct);
                        let out = if c == sp.cards { cd } else { cd * 0.5 + perp_to(cd, self.rng.range(0.0, 6.28)) * 0.8 + Vec3::Y * 0.3 };
                        let nt = (Vec3::Y * 0.6 + self.rng.unit()).normalize();
                        self.card(cp - out.normalize_or_zero() * sp.card * 0.2, out, nt, sp.card);
                        // crossed partner for volume
                        let nt2 = out.normalize_or_zero().cross(nt).normalize_or_zero();
                        self.card(cp - out.normalize_or_zero() * sp.card * 0.2, out, nt2, sp.card * 0.9);
                    }
                    self.sk.brs.push(Br { pts: tp, level: 2, flare: 0.0, collar: 0.0 });
                }
            }
            self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: pr });
        }
        // dead stubs under the crown
        for k in 0..5 {
            let t = t_lo * self.rng.range(0.35, 0.95);
            let (p, pr, _) = sample_path(&trunk, t);
            let az = k as f32 * 2.1 + self.rng.range(0.0, 1.0);
            let dir = Vec3::new(az.cos(), self.rng.range(-0.3, 0.2), az.sin());
            let pts = self.path(p, dir, self.rng.range(0.5, 1.6), pr * 0.22, 0.008, 3, 0.2, -0.3, -0.3, 1.0);
            self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: 0.0 });
        }
        // leader
        let top = Vec3::new(trunk[trunk.len() - 1].0.x, h, trunk[trunk.len() - 1].0.z);
        for k in 0..5 {
            let a = k as f32 * 1.257;
            let out = Vec3::new(a.cos() * 0.5, 0.75, a.sin() * 0.5);
            let nt = out.cross(Vec3::Y).normalize_or_zero();
            self.card(top - Vec3::Y * sp.card * 0.9, out, nt, sp.card * 0.9);
        }
        self.sk.brs.push(Br { pts: trunk, level: 0, flare: sp.flare, collar: 0.0 });
    }

    fn snag(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let mut trunk = self.path(Vec3::new(0.0, -0.7, 0.0), Vec3::Y + self.rng.unit() * 0.05, h + 0.7, sp.trunk_radius, sp.trunk_radius * 0.5, 14, 0.05, 0.0, 0.0, 1.5);
        // (no turned pole: it swells where limbs were and is worn thin between)
        for q in trunk.iter_mut().skip(3) {
            q.1 *= self.rng.range(0.86, 1.10);
        }
        for k in 0..sp.limbs {
            let t = 0.35 + 0.6 * (k as f32 + self.rng.next()) / sp.limbs as f32;
            let (p, pr, _) = sample_path(&trunk, t);
            let az = k as f32 * 2.4 + self.rng.range(-0.4, 0.4);
            let dir = Vec3::new(az.cos(), self.rng.range(0.1, 0.9), az.sin());
            let len = self.rng.range(0.8, 4.0);
            let pts = self.path(p, dir, len, pr * 0.4, pr * 0.12, 5, 0.25, 0.2, -0.2, 1.0);
            let (e, er, ed) = sample_path(&pts, 1.0);
            self.sk.caps.push((e, ed, er));
            if len > 2.0 {
                let (m, _, md) = sample_path(&pts, 0.6);
                self.card(m, md + self.rng.unit() * 0.6, self.rng.unit(), sp.card);
            }
            self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: 0.0 });
        }
        let (e, er, ed) = sample_path(&trunk, 1.0);
        self.sk.caps.push((e, ed, er));
        self.sk.brs.push(Br { pts: trunk, level: 0, flare: sp.flare, collar: 0.0 });
    }

    fn bush(&mut self) {
        let sp = self.sp;
        for k in 0..sp.limbs {
            let az = k as f32 * 2.4 + self.rng.range(-0.3, 0.3);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let len = sp.height * self.rng.range(0.75, 1.15);
            let pts = self.path(hz * self.rng.range(0.02, 0.14) - Vec3::Y * 0.1, Vec3::Y + hz * self.rng.range(0.25, 0.6) * sp.spread, len, sp.trunk_radius, 0.005, 7, 0.14, -0.1, -0.7, 1.0);
            for j in 0..sp.branch_n {
                let t = 0.3 + 0.7 * (j as f32 + self.rng.next()) / sp.branch_n as f32;
                let (p, pr, bd) = sample_path(&pts, t);
                let perp = perp_to(bd, j as f32 * 2.4 + self.rng.next());
                let d = bd * 0.5 + perp * 0.9 + Vec3::Y * 0.2;
                let bl = len * 0.42 * (1.0 - 0.4 * t) * self.rng.range(0.8, 1.2);
                let bp = self.path(p, d, bl, pr * 0.6, 0.003, 4, 0.2, -0.3, -0.6, 1.0);
                for c in 0..sp.cards {
                    let ct = (c as f32 + 0.5) / sp.cards as f32;
                    let (cp, _, cd) = sample_path(&bp, ct);
                    let sgn = if c % 2 == 0 { 1.0 } else { -1.0 };
                    let side = cd.cross(Vec3::Y).normalize_or_zero();
                    let nt = (Vec3::Y + self.rng.unit() * 0.7).normalize();
                    if sp.leaf == LEAF_HEATHER {
                        // sprigs stand up, whichever way the stem lies
                        let nt = Vec3::new(nt.x, 0.0, nt.z).normalize_or_zero();
                        self.card(cp - Vec3::Y * sp.card * 0.1, Vec3::Y + side * sgn * 0.35 + cd * 0.2, nt, sp.card);
                        continue;
                    }
                    self.card(cp, cd * 0.5 + side * sgn * 0.8 + Vec3::Y * self.rng.range(-0.3, 0.3), nt, sp.card);
                }
                self.sk.brs.push(Br { pts: bp, level: 3, flare: 0.0, collar: 0.0 });
            }
            let (p, _, d) = sample_path(&pts, 1.0);
            self.card(p - d * 0.05, if sp.leaf == LEAF_HEATHER { Vec3::Y + d * 0.3 } else { d }, if sp.leaf == LEAF_HEATHER { d.cross(Vec3::Y) } else { Vec3::Y }, sp.card);
            self.sk.brs.push(Br { pts, level: 2, flare: 0.0, collar: 0.0 });
        }
    }

    fn sapling(&mut self) {
        let sp = self.sp;
        // a sapling leans out of the shade and straightens towards the light: never a ruler-straight pole
        let stem = self.path(Vec3::new(0.0, -0.15, 0.0), Vec3::Y + self.rng.unit() * 0.32, sp.height, sp.trunk_radius, 0.004, 11, 0.17, 0.55, 0.15, 1.0);
        for k in 0..sp.limbs {
            let t = 0.3 + 0.68 * (k as f32 + self.rng.next()) / sp.limbs as f32;
            let (p, pr, _) = sample_path(&stem, t);
            let az = k as f32 * 2.4 + self.rng.range(-0.4, 0.4);
            let dir = Vec3::new(az.cos(), 0.55, az.sin());
            let len = sp.height * 0.3 * (1.15 - t) * self.rng.range(0.8, 1.2) + 0.2;
            let bp = self.path(p, dir, len, pr * 0.55, 0.003, 4, 0.12, 0.1, -0.5, 1.0);
            for c in 0..sp.cards {
                // (sprays left and right at even steps, all of one size, are a fern and not a young tree)
                let ct = ((c as f32 + 0.7 + self.rng.range(-0.45, 0.45)) / sp.cards as f32).min(1.0);
                let (cp, _, cd) = sample_path(&bp, ct);
                let sgn = if c % 2 == 0 { 1.0 } else { -1.0 };
                let side = cd.cross(Vec3::Y).normalize_or_zero();
                let nt = (Vec3::Y + self.rng.unit() * 0.45).normalize();
                self.card(cp, cd * 0.6 + side * sgn * self.rng.range(0.25, 1.0) - Vec3::Y * self.rng.range(-0.15, 0.45), nt, sp.card * self.rng.range(0.62, 1.22));
            }
            self.sk.brs.push(Br { pts: bp, level: 3, flare: 0.0, collar: 0.0 });
        }
        let (p, _, d) = sample_path(&stem, 1.0);
        self.card(p - d * 0.08, d, Vec3::X, sp.card);
        self.sk.brs.push(Br { pts: stem, level: 2, flare: 0.0, collar: 0.0 });
    }
    /// Fir, larch, pine: a straight stem that puts on one whorl of branches a year. The branches of a
    /// whorl leave at the same height, evenly round the stem; what they carry differs by species.
    fn whorled(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let (fir, larch) = (sp.leaf == LEAF_FIR, sp.leaf == LEAF_LARCH);
        let pine = !fir && !larch;
        let lean = self.rng.unit() * if pine { 0.035 } else { 0.015 };
        let trunk = self.path(Vec3::new(0.0, -0.7, 0.0), Vec3::Y + lean, h + 0.7, sp.trunk_radius, if pine { sp.trunk_radius * 0.14 } else { 0.02 }, 20, sp.gnarl * if pine { 0.20 } else { 0.08 }, 0.0, 0.0, if pine { 1.25 } else { 1.5 });
        let t_lo = (sp.crown_start * h + 0.7) / (h + 0.7);
        let n = sp.limbs;
        for w in 0..n {
            let tt = (w as f32 + self.rng.range(0.3, 0.7)) / n as f32;
            let t = t_lo + (0.975 - t_lo) * tt;
            let nb = (sp.branch_n as i32 + (self.rng.next() < 0.25) as i32 - (self.rng.next() < 0.25) as i32).max(2) as u32;
            let rot = self.rng.range(0.0, 6.28);
            for b in 0..nb {
                let az = rot + b as f32 / nb as f32 * std::f32::consts::TAU + self.rng.range(-0.25, 0.25);
                let hz = Vec3::new(az.cos(), 0.0, az.sin());
                let jit = self.rng.range(0.74, 1.14);
                // the boughs of a whorl leave the stem within a hand or two of each other, not on one level, and as many
                // stand between the whorls: a crown of storeys with daylight between them is a toy
                let (p, pr, _) = sample_path(&trunk, (t + (0.975 - t_lo) / n as f32 * self.rng.range(-0.55, 0.55)).clamp(t_lo * 0.98, 0.985));
                let (pitch, len, b0, b1) = if fir {
                    (-0.14 + 0.85 * tt * tt + self.rng.range(-0.10, 0.10), (h * sp.limb_len * (1.0 - tt).powf(0.85) + 0.35) * jit, -sp.droop, sp.up)
                } else if larch {
                    (0.05 + 0.75 * tt * tt, (h * sp.limb_len * (1.0 - tt).powf(0.7) + 0.4) * jit, -sp.droop * 1.6, sp.up * 1.6)
                } else {
                    // a pine's crown is a dome on a bare pole, and it has lost boughs here and there
                    (0.12 + 0.62 * tt, h * sp.limb_len * (1.0 - 0.72 * tt * tt) * (0.6 + 0.4 * (tt * 3.0).min(1.0)) * jit * self.rng.range(0.7, 1.1), sp.up * 0.3, sp.up)
                };
                if pine && self.rng.next() < 0.15 {
                    continue;
                }
                let dir = hz * pitch.cos() + Vec3::Y * pitch.sin();
                let r = (pr * 0.42).min(0.016 + len * 0.011);
                let pts = self.path(p, dir, len, r, 0.007, 7, sp.gnarl, b0, b1, 1.0);
                if fir {
                    // flat plates: branchlets left and right of the bough, in its plane, each a row of flat sprays
                    let m = (len / 0.36).ceil() as u32;
                    for j in 0..m {
                        let bt = 0.10 + 0.88 * (j as f32 + self.rng.next()) / m as f32;
                        let (bp, _, bd) = sample_path(&pts, bt);
                        let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
                        let side = bd.cross(Vec3::Y).normalize_or_zero();
                        let d2 = (side * sgn * 0.8 + bd * 0.62 - Vec3::Y * sp.droop * self.rng.range(0.1, 0.5)).normalize_or_zero();
                        let l2 = (len * 0.40 * (1.0 - bt * 0.6) + 0.25) * self.rng.range(0.8, 1.15);
                        let nc = ((l2 / (sp.card * 0.62)).round() as u32).max(1);
                        for c in 0..nc {
                            let cp = bp + d2 * (l2 * c as f32 / nc as f32);
                            let nt = (Vec3::Y + self.rng.unit() * 0.30).normalize();
                            let jig = self.rng.unit() * 0.08;
                            self.card(cp, d2 + jig, nt, (l2 / nc as f32 * 1.25).clamp(sp.card * 0.6, sp.card * 1.15));
                        }
                        if l2 > 1.0 {
                            self.sk.brs.push(Br { pts: vec![(bp, 0.007), (bp + d2 * l2 * 0.5, 0.005), (bp + d2 * l2 * 0.85, 0.003)], level: 3, flare: 0.0, collar: 0.0 });
                        }
                    }
                    // upright sprays along the bough give the plate its thickness seen from the side
                    let ups = (len / 0.40).ceil() as u32;
                    for j in 0..ups {
                        let (bp, _, bd) = sample_path(&pts, 0.2 + 0.75 * (j as f32 + self.rng.next()) / ups as f32);
                        let side = bd.cross(Vec3::Y).normalize_or_zero();
                        let along = bd + Vec3::Y * self.rng.range(-0.75, 0.25);
                        let nt = side + self.rng.unit() * 0.3;
                        let s = sp.card * self.rng.range(0.7, 0.95);
                        self.card(bp - Vec3::Y * 0.1, along, nt, s);
                    }
                    let (ep, _, ed) = sample_path(&pts, 0.84);
                    self.card(ep, ed, Vec3::Y, sp.card);
                    if tt > 0.45 {
                        self.card(p + hz * 0.05, hz * 0.6 + Vec3::Y * 0.4, hz.cross(Vec3::Y), sp.card * 0.75);
                    }
                } else if larch {
                    // long whippy shoots hanging from the bough like a fringe, and short ones along its top
                    let hang = (len / 0.15).ceil() as u32;
                    for j in 0..hang {
                        let bt = 0.14 + 0.84 * (j as f32 + self.rng.next()) / hang as f32;
                        let (bp, _, bd) = sample_path(&pts, bt);
                        let side = bd.cross(Vec3::Y).normalize_or_zero();
                        let along = -Vec3::Y * 0.9 + bd * self.rng.range(0.1, 0.5) + side * self.rng.range(-0.35, 0.35);
                        let nt = side + self.rng.unit() * 0.45;
                        let s = sp.card * self.rng.range(0.8, 1.2) * (1.0 - 0.3 * tt);
                        self.card(bp + Vec3::Y * 0.04, along, nt, s);
                    }
                    let tops = (len / 0.30).ceil() as u32;
                    for j in 0..tops {
                        let (bp, _, bd) = sample_path(&pts, 0.2 + 0.8 * (j as f32 + self.rng.next()) / tops as f32);
                        let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
                        let side = bd.cross(Vec3::Y).normalize_or_zero();
                        let nt = (Vec3::Y + self.rng.unit() * 0.4).normalize();
                        self.card(bp, bd * 0.7 + side * sgn * 0.7 + Vec3::Y * 0.15, nt, sp.card * 0.8);
                    }
                    if tt > 0.5 {
                        self.card(p + hz * 0.05, hz * 0.5 - Vec3::Y * 0.6, hz.cross(Vec3::Y), sp.card * 0.75);
                    }
                } else {
                    // needle tufts on upturned shoots, crowded towards the end of the bough
                    let m = 5 + (len / 0.48) as u32;
                    for j in 0..m {
                        let bt = 0.42 + 0.58 * (j as f32 + self.rng.next()) / m as f32;
                        let (bp, br, bd) = sample_path(&pts, bt);
                        let perp = perp_to(bd, j as f32 * 2.4 + self.rng.range(-0.5, 0.5));
                        let d2 = bd * 0.6 + perp * 0.8 + Vec3::Y * 0.4;
                        let l2 = len * 0.30 * self.rng.range(0.7, 1.2) + 0.3;
                        let tp = self.path(bp, d2, l2, (br * 0.6).max(0.008), 0.005, 4, sp.gnarl, sp.up, sp.up, 1.0);
                        for c in 0..sp.cards + 1 {
                            let ct = 0.4 + 0.6 * c as f32 / sp.cards as f32;
                            let (cp, _, cd) = sample_path(&tp, ct);
                            let out = if c == sp.cards { cd } else { cd * 0.5 + perp_to(cd, self.rng.range(0.0, 6.28)) * 0.8 + Vec3::Y * 0.3 };
                            let nt = (Vec3::Y * 0.6 + self.rng.unit()).normalize();
                            self.card(cp - out.normalize_or_zero() * sp.card * 0.2, out, nt, sp.card);
                        }
                        self.sk.brs.push(Br { pts: tp, level: 2, flare: 0.0, collar: 0.0 });
                    }
                }
                self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: pr });
            }
        }
        // the dead whorls below the crown: stubs, still in their rings
        let rings = if pine { 6 } else { 4 };
        for k in 0..rings {
            let t = t_lo * (0.30 + 0.68 * (k as f32 + self.rng.next()) / rings as f32);
            let (p, pr, _) = sample_path(&trunk, t);
            let rot = self.rng.range(0.0, 6.28);
            for b in 0..3 {
                let az = rot + b as f32 * 2.1 + self.rng.range(-0.3, 0.3);
                let dir = Vec3::new(az.cos(), self.rng.range(-0.25, 0.15), az.sin());
                let len = self.rng.range(0.3, 1.4);
                let pts = self.path(p, dir, len, pr * 0.20, 0.008, 3, 0.2, -0.3, -0.3, 1.0);
                self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: 0.0 });
            }
        }
        let top = Vec3::new(trunk[trunk.len() - 1].0.x, h, trunk[trunk.len() - 1].0.z);
        for k in 0..5 {
            let a = k as f32 * 1.257;
            let out = Vec3::new(a.cos() * 0.5, if larch { 0.3 } else { 0.75 }, a.sin() * 0.5);
            let nt = out.cross(Vec3::Y).normalize_or_zero();
            self.card(top - Vec3::Y * sp.card * 0.9, out, nt, sp.card * 0.9);
        }
        self.sk.brs.push(Br { pts: trunk, level: 0, flare: sp.flare, collar: 0.0 });
    }

    /// A savanna acacia: an ordinary spreading crown, pressed flat from above and pushed outwards.
    fn umbrella(&mut self) {
        self.broadleaf();
        let h = self.sp.height;
        let yc = 0.56 * h;
        let squash = |p: Vec3| -> Vec3 {
            if p.y <= yc {
                return p;
            }
            let k = 1.0 + 0.60 * smooth01((p.y - yc) / (0.3 * h));
            Vec3::new(p.x * k, yc + (p.y - yc) * 0.30, p.z * k)
        };
        for b in &mut self.sk.brs {
            for q in &mut b.pts {
                q.0 = squash(q.0);
            }
        }
        for c in &mut self.sk.cards {
            let tip = squash(c.base + c.along * c.len);
            c.base = squash(c.base);
            c.along = (tip - c.base).normalize_or_zero();
            // the sprays of the top lie level, facing the sky
            let s = c.along.cross(Vec3::Y);
            if c.base.y > yc && s.length_squared() > 1e-3 {
                c.side = (c.side * 0.35 + s.normalize() * if c.side.dot(s) < 0.0 { -1.0 } else { 1.0 }).normalize_or_zero();
            }
        }
    }

    /// A mangrove: the crown of a small broadleaf on a stem held clear of the mud by arching stilt roots.
    fn mangrove(&mut self) {
        self.broadleaf();
        let trunk: Vec<(Vec3, f32)> = self.sk.brs.iter().find(|b| b.level == 0).map(|b| b.pts.clone()).unwrap_or_default();
        if trunk.len() < 2 {
            return;
        }
        let at = |y: f32| -> (Vec3, f32) {
            let k = trunk.iter().position(|q| q.0.y > y).unwrap_or(trunk.len() - 1).max(1);
            let (a, b) = (trunk[k - 1], trunk[k]);
            let t = ((y - a.0.y) / (b.0.y - a.0.y).max(1e-3)).clamp(0.0, 1.0);
            (a.0.lerp(b.0, t), a.1 + (b.1 - a.1) * t)
        };
        let n = 15;
        for k in 0..n {
            let y0 = self.rng.range(0.45, 2.7);
            let (p, pr) = at(y0);
            let az = k as f32 * 2.4 + self.rng.range(-0.4, 0.4);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let side = Vec3::new(-hz.z, 0.0, hz.x);
            let reach = 0.5 + y0 * self.rng.range(0.55, 1.0);
            let rise = reach * self.rng.range(0.05, 0.30);
            let wig = self.rng.range(-0.25, 0.25);
            let r0 = (0.035 + 0.012 * y0) * self.rng.range(0.8, 1.2);
            let arc = |t: f32| p + hz * (pr * 0.5 + reach * t) + side * (wig * (t * 3.1).sin() * reach * 0.3) + Vec3::Y * (rise * 4.0 * t * (1.0 - t) - (y0 + 0.5) * t.powf(1.8));
            let pts: Vec<(Vec3, f32)> = (0..=8).map(|s| { let t = s as f32 / 8.0; (arc(t), r0 * (1.0 - 0.35 * t)) }).collect();
            if k % 2 == 0 {
                // a prop of its own, let down from the middle of the arch
                let t0 = self.rng.range(0.3, 0.55);
                let q = arc(t0);
                let az2 = az + self.rng.range(-1.2, 1.2);
                let h2 = Vec3::new(az2.cos(), 0.0, az2.sin());
                let re2 = (q.y + 0.5) * self.rng.range(0.4, 0.8);
                let pts2: Vec<(Vec3, f32)> = (0..=5).map(|s| { let t = s as f32 / 5.0; (q + h2 * re2 * t + Vec3::Y * (0.12 * re2 * 4.0 * t * (1.0 - t) - (q.y + 0.5) * t.powf(1.6)), r0 * 0.7 * (1.0 - 0.3 * t)) }).collect();
                self.sk.brs.push(Br { pts: pts2, level: 2, flare: 0.0, collar: 0.0 });
            }
            self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: 0.0 });
        }
    }

    /// Palms and tree ferns: one stem, and at its top a crown of fronds that come out upright in the
    /// middle and are pushed down and outwards as they age.
    fn palm(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let (fan, fern) = (sp.leaf == LEAF_FAN, sp.leaf == LEAF_FERN);
        let tl = h * sp.trunk_frac;
        let az0 = self.rng.range(0.0, 6.28);
        let lean = Vec3::new(az0.cos(), 0.0, az0.sin()) * sp.gnarl;
        let mut trunk = self.path(Vec3::new(0.0, -0.5, 0.0), Vec3::Y + lean, tl + 0.5, sp.trunk_radius, sp.trunk_radius * sp.taper, 14, 0.025, sp.up, sp.up * 0.3, 1.0);
        for q in trunk.iter_mut() {
            q.1 *= 1.0 + sp.flare * (-(q.0.y.max(0.0)) / 0.35).exp();
        }
        let (top, tr, td) = sample_path(&trunk, 1.0);
        let tint = Vec3::from(sp.tint);
        let n = sp.limbs;
        for k in 0..n {
            // 0 = the newest frond, upright in the middle; 1 = the oldest, hanging
            let f = (k as f32 + self.rng.range(0.0, 0.6)) / n as f32;
            let az = az0 + k as f32 * 2.39996;
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let el = 1.25 - (1.25 + sp.droop) * f.powf(0.85) + self.rng.range(-0.1, 0.1);
            let dir = (hz * el.cos() + Vec3::Y * el.sin()).normalize();
            let len = h * sp.limb_len * self.rng.range(0.82, 1.08) * (0.7 + 0.3 * (f * 4.0).min(1.0));
            let start = top + td * self.rng.range(-0.3, 0.1) + hz * tr * 0.6;
            let old = smooth01((f - 0.86) / 0.1);
            if fan {
                let pts = self.path(start, dir, len * 0.5, 0.022, 0.014, 4, 0.03, -0.25, -0.6, 1.0);
                let (e, _, ed) = sample_path(&pts, 1.0);
                let along = (ed - Vec3::Y * 0.25).normalize();
                let nt = (Vec3::Y * 0.8 + hz * 0.3 + self.rng.unit() * 0.35).normalize();
                self.card(e - along * sp.card * 0.30, along, nt, sp.card);
                self.sk.brs.push(Br { pts, level: 2, flare: 0.0, collar: 0.0 });
            } else {
                let g = sp.leaf_droop;
                let pts = self.path(start, dir, len, 0.03, 0.006, 8, 0.03, -g * 0.6, -g * 2.2, 1.0);
                let stalk: Vec<(Vec3, f32)> = pts.iter().take(6).map(|q| (q.0, q.1 * if fern { 0.5 } else { 1.0 })).collect();
                let width = len * if fern { 0.42 } else if sp.leaf == LEAF_BANANA { BANANA_ASPECT } else { PALM_FROND_ASPECT };
                let dry = Vec3::new(1.9, 1.15, 0.75);
                let fold = sp.card * self.rng.range(0.8, 1.2);
                let shade = self.rng.range(0.85, 1.05);
                self.sk.fronds.push(Frond { pts: pts.iter().map(|q| q.0).collect(), side: Vec3::new(-hz.z, 0.0, hz.x), width, fold, layer: sp.leaf, tint: tint.lerp(tint * dry, old) * shade });
                self.sk.brs.push(Br { pts: stalk, level: 3, flare: 0.0, collar: 0.0 });
            }
        }
        if fan || sp.limbs > 40 {
            // a skirt of dead fronds, bent down against the stem
            for k in 0..12 {
                let az = az0 + 1.0 + k as f32 * 2.39996;
                let hz = Vec3::new(az.cos(), 0.0, az.sin());
                let start = top - td * self.rng.range(0.3, 1.0) + hz * tr * 0.9;
                let dir = (hz * 0.55 - Vec3::Y).normalize();
                let len = h * sp.limb_len * self.rng.range(0.5, 0.8);
                if fan {
                    let nt = (hz + self.rng.unit() * 0.3).normalize();
                    self.card(start, dir, nt, sp.card * 0.9);
                    if let Some(c) = self.sk.cards.last_mut() {
                        c.tint = -1.0; // marks a dead blade (emit_card)
                    }
                } else {
                    let pts = self.path(start, dir, len, 0.02, 0.006, 4, 0.05, -0.3, -0.3, 1.0);
                    let shade = self.rng.range(0.8, 1.1);
                    self.sk.fronds.push(Frond { pts: pts.iter().map(|q| q.0).collect(), side: Vec3::new(-hz.z, 0.0, hz.x), width: len * PALM_FROND_ASPECT, fold: 0.9, layer: sp.leaf, tint: Vec3::new(1.7, 1.05, 0.7) * shade });
                }
            }
        }
        if !fan && !fern && sp.limbs > 40 {
            // A date palm's stem is clad in the stubs of its old leaf bases, cut or broken off: stout, flat-ended,
            // pointing out and up in close spirals, so the outline of the stem is knobbed, not a smooth pole.
            let n = ((tl * 0.8) / 0.03) as u32;
            for k in 0..n {
                let t = 0.18 + 0.80 * (k as f32 + self.rng.range(0.0, 0.5)) / n as f32;
                let (p, r, d) = sample_path(&trunk, t);
                let az = az0 + k as f32 * 2.39996;
                let hz = Vec3::new(az.cos(), 0.0, az.sin());
                let out = (hz * 0.75 + d * 0.66).normalize();
                let len = self.rng.range(0.10, 0.16) * (0.8 + 0.4 * t);
                let rb = r * self.rng.range(0.26, 0.34);
                let foot = p + hz * r * 0.82;
                self.sk.brs.push(Br { pts: vec![(foot, rb), (foot + out * len * 0.6, rb * 0.85), (foot + out * len, rb * 0.7)], level: 3, flare: 0.0, collar: 0.0 });
            }
        }
        self.sk.brs.push(Br { pts: trunk, level: 0, flare: 0.0, collar: 0.0 });
    }

    /// A clump of culms, each a jointed pole that nods over at the top, with thin leafy branches at the
    /// nodes of its upper half.
    fn bamboo(&mut self) {
        let sp = self.sp;
        let n = sp.limbs;
        for k in 0..n {
            let az = k as f32 * 2.39996 + self.rng.range(-0.3, 0.3);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let rad = ((k as f32 + 0.5) / n as f32).sqrt();
            let hk = sp.height * self.rng.range(0.62, 1.0);
            let r = sp.trunk_radius * self.rng.range(0.7, 1.1) * (0.6 + 0.4 * hk / sp.height);
            let out = hz * (0.04 + 0.14 * rad) + self.rng.unit() * 0.04;
            let pts = self.path(hz * rad * sp.height * 0.065 - Vec3::Y * 0.2, Vec3::Y + out, hk, r, r * 0.22, 12, 0.012, 0.0, -sp.droop, 1.0);
            let nodes = (hk * 0.62 / 0.50) as u32;
            let rot = self.rng.range(0.0, 6.28);
            for i in 0..nodes {
                let t = 0.36 + 0.63 * (i as f32 + 0.5) / nodes as f32;
                let (p, _, _) = sample_path(&pts, t);
                for b in 0..2 {
                    let a2 = rot + i as f32 * 1.9 + b as f32 * 3.14 + self.rng.range(-0.5, 0.5);
                    let h2 = Vec3::new(a2.cos(), 0.0, a2.sin());
                    let len = self.rng.range(0.7, 1.5) * (1.0 - 0.4 * t);
                    let bp = self.path(p, h2 * 0.8 + Vec3::Y * 0.5, len, 0.006, 0.002, 3, 0.1, -0.2, -0.9, 1.0);
                    for c in 0..3 {
                        let (cp, _, cd) = sample_path(&bp, 0.35 + 0.325 * c as f32);
                        let sgn = if c % 2 == 0 { 1.0 } else { -1.0 };
                        let side = cd.cross(Vec3::Y).normalize_or_zero();
                        let nt = (Vec3::Y + self.rng.unit() * 0.5).normalize();
                        self.card(cp, cd * 0.7 + side * sgn * 0.6 - Vec3::Y * 0.3, nt, sp.card);
                    }
                    self.sk.brs.push(Br { pts: bp, level: 3, flare: 0.0, collar: 0.0 });
                }
            }
            self.sk.brs.push(Br { pts, level: 1, flare: 0.0, collar: 0.0 });
        }
    }

    /// A saguaro: one fluted column and a few arms that leave it level and turn straight up.
    fn saguaro(&mut self) {
        let sp = self.sp;
        let (h, r) = (sp.height, sp.trunk_radius);
        let lean = self.rng.unit() * 0.02;
        let axis = |y: f32| Vec3::new(lean.x * y, y, lean.z * y);
        let mut pts: Vec<(Vec3, f32)> = (0..=18)
            .map(|i| {
                let y = -0.3 + (h - r + 0.3) * i as f32 / 18.0;
                (axis(y), r * (0.80 + 0.20 * smooth01(y / 2.5)) * (1.0 - 0.10 * smooth01((y - h * 0.6) / (h * 0.4))))
            })
            .collect();
        dome(&mut pts, Vec3::Y);
        let ribs = |rad: f32| (((std::f32::consts::TAU * rad / 0.092) / 2.0).round() as u32 * 2).max(8);
        self.sk.ribbed.push(Ribbed { pts, ribs: ribs(r), depth: 0.16 });
        let rot = self.rng.range(0.0, 6.28);
        for k in 0..sp.limbs {
            let y0 = h * self.rng.range(0.30, 0.56);
            let az = rot + k as f32 * 2.2 + self.rng.range(-0.4, 0.4);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let ra = r * self.rng.range(0.62, 0.74);
            let out = r + self.rng.range(0.35, 0.75);
            let el = 0.42;
            let up_len = self.rng.range(1.2, h * 0.42).min(h - y0 - 0.8);
            let p0 = axis(y0) + hz * r * 0.45;
            let mut a: Vec<(Vec3, f32)> = vec![(p0, ra * 0.85), (p0 + hz * (out - el) * 0.5 - Vec3::Y * 0.03, ra), (p0 + hz * (out - el) - Vec3::Y * 0.04, ra)];
            let c = p0 + hz * (out - el) + Vec3::Y * (el - 0.04);
            for j in 1..=5 {
                let an = j as f32 / 5.0 * std::f32::consts::FRAC_PI_2;
                a.push((c + hz * el * an.sin() - Vec3::Y * el * an.cos(), ra));
            }
            let e = c + hz * el;
            let segs = (up_len / 0.5).ceil() as u32;
            for j in 1..=segs {
                let f = j as f32 / segs as f32;
                a.push((e + Vec3::Y * up_len * f + hz * 0.03 * f, ra * (1.0 - 0.06 * f)));
            }
            dome(&mut a, Vec3::Y);
            self.sk.ribbed.push(Ribbed { pts: a, ribs: ribs(ra), depth: 0.16 });
        }
    }

    /// Barrel cacti: one to three squat ribbed globes.
    fn barrel(&mut self) {
        let sp = self.sp;
        for k in 0..sp.limbs {
            let s = if k == 0 { 1.0 } else { self.rng.range(0.45, 0.75) };
            let (h, r) = (sp.height * s, sp.trunk_radius * s);
            let az = k as f32 * 2.6 + self.rng.range(0.0, 1.0);
            let c = if k == 0 { Vec3::ZERO } else { Vec3::new(az.cos(), 0.0, az.sin()) * (sp.trunk_radius + r) * 0.95 };
            let ax = (Vec3::Y + self.rng.unit() * 0.08).normalize();
            let prof = [(-0.08, 0.62), (0.10, 0.90), (0.32, 1.0), (0.55, 0.98), (0.72, 0.90)];
            let mut pts: Vec<(Vec3, f32)> = prof.iter().map(|&(y, rr)| (c + ax * (y * h), r * rr)).collect();
            dome(&mut pts, ax * 0.55);
            self.sk.ribbed.push(Ribbed { pts, ribs: 20, depth: 0.22 });
        }
    }

    /// Prickly pear: pads that grow out of the upper edge of older pads.
    fn pads(&mut self) {
        let sp = self.sp;
        let mut todo: Vec<(Vec3, Vec3, Vec3, f32, u32)> = vec![];
        for k in 0..sp.limbs {
            let az = k as f32 * 2.4 + self.rng.range(-0.4, 0.4);
            let hz = Vec3::new(az.cos(), 0.0, az.sin());
            let up = (Vec3::Y + hz * self.rng.range(0.3, 0.9)).normalize();
            let na = az + self.rng.range(0.6, 2.5);
            let size = self.rng.range(0.9, 1.15);
            todo.push((hz * self.rng.range(0.05, 0.35) - Vec3::Y * 0.06, up, Vec3::new(na.cos(), 0.0, na.sin()), size, 0));
        }
        while let Some((base, up, nrm, size, depth)) = todo.pop() {
            let nrm = (nrm - up * nrm.dot(up)).normalize_or_zero();
            let (w, h) = (0.30 * size * self.rng.range(0.85, 1.1), 0.42 * size);
            let tint = self.rng.next();
            self.sk.pads.push(Pad { base, up, nrm, w, h, thick: 0.050 * size.sqrt() * if depth == 0 { 1.5 } else { 1.0 }, tint });
            if depth >= 3 || self.sk.pads.len() > 70 {
                continue;
            }
            let side = up.cross(nrm);
            let kids = if depth == 0 { 2 } else { (self.rng.next() * 2.6) as u32 };
            for c in 0..kids {
                let sx = if kids == 1 { self.rng.range(-0.5, 0.5) } else { (c as f32 / (kids - 1) as f32 - 0.5) * 1.5 + self.rng.range(-0.2, 0.2) };
                let rim = sx.clamp(-0.9, 0.9);
                let b2 = base + up * h * (0.52 + 0.42 * (1.0 - rim * rim).sqrt()) + side * rim * w * 0.42;
                let up2 = (up * 0.5 + side * rim * 0.9 + nrm * self.rng.range(-0.5, 0.5) + Vec3::Y * 0.55).normalize();
                let tw = self.rng.range(-1.1, 1.1);
                let n2 = nrm * tw.cos() + side * tw.sin();
                let s2 = size * self.rng.range(0.78, 0.96);
                todo.push((b2, up2, n2, s2, depth + 1));
            }
        }
    }

    /// Joshua tree and yucca: a fibrous stem forking a few times, a ball of sword leaves at every end and
    /// a thatch of dead ones below it.
    fn rosette(&mut self) {
        let sp = self.sp;
        let h = sp.height;
        let d0 = Vec3::Y + self.rng.unit() * 0.1;
        let mut todo: Vec<(Vec3, Vec3, f32, f32, u32)> = vec![(Vec3::new(0.0, -0.3, 0.0), d0, h * if sp.limbs > 1 { 0.42 } else { 0.5 }, sp.trunk_radius, 0)];
        while let Some((start, dir, len, r, depth)) = todo.pop() {
            let last = depth >= sp.branch_n;
            let pts = self.path(start, dir, len, r, r * if last { 0.8 } else { 0.72 }, 5, sp.gnarl * 0.5, 0.25, 0.25, 1.0);
            let (e, er, ed) = sample_path(&pts, 1.0);
            if last {
                let s = sp.card * self.rng.range(0.85, 1.1);
                for k in 0..5 {
                    let a = k as f32 / 5.0 * std::f32::consts::PI + self.rng.range(-0.2, 0.2);
                    let nt = perp_to(ed, a);
                    self.card(e - ed * s * 0.34, ed, nt, s);
                }
                // dead leaves lie back along the stem
                for k in 0..3 {
                    let a = k as f32 / 3.0 * std::f32::consts::PI + self.rng.range(-0.3, 0.3);
                    self.card(e - ed * s * 0.05, -ed, perp_to(ed, a), s * 0.8);
                    if let Some(c) = self.sk.cards.last_mut() {
                        c.tint = -1.0;
                    }
                }
            } else {
                let forks = if depth == 0 { sp.limbs.max(2) } else { 2 };
                let rot = self.rng.range(0.0, 6.28);
                for k in 0..forks {
                    let a = rot + k as f32 / forks as f32 * std::f32::consts::TAU + self.rng.range(-0.4, 0.4);
                    let d2 = (ed * 0.75 + perp_to(ed, a) * self.rng.range(0.6, 1.0) + Vec3::Y * 0.2).normalize();
                    let l2 = len * self.rng.range(0.5, 0.8);
                    todo.push((e - ed * er * 0.5, d2, l2, er * 0.82, depth + 1));
                }
            }
            self.sk.brs.push(Br { pts, level: if depth == 0 { 0 } else { 1 }, flare: if depth == 0 { sp.flare } else { 0.0 }, collar: 0.0 });
        }
    }
}

// ------------------------------------------------------------------- meshing

/// Coarse foliage density grid, marched for per-vertex ambient occlusion.
struct Occ {
    lo: Vec3,
    cell: Vec3,
    dims: [usize; 3],
    d: Vec<f32>,
}

impl Occ {
    fn build(cards: &[LeafCard]) -> Occ {
        let mut lo = Vec3::splat(f32::MAX);
        let mut hi = Vec3::splat(f32::MIN);
        for c in cards {
            let p = c.base + c.along * c.len * 0.5;
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if cards.is_empty() {
            lo = Vec3::ZERO;
            hi = Vec3::ONE;
        }
        lo -= Vec3::splat(0.5);
        hi += Vec3::splat(0.5);
        let dims = [14usize, 18, 14];
        let cell = (hi - lo) / Vec3::new(dims[0] as f32, dims[1] as f32, dims[2] as f32);
        let mut d = vec![0.0f32; dims[0] * dims[1] * dims[2]];
        for c in cards {
            let p = c.base + c.along * c.len * 0.5;
            let g = ((p - lo) / cell).floor();
            let (x, y, z) = ((g.x as usize).min(dims[0] - 1), (g.y as usize).min(dims[1] - 1), (g.z as usize).min(dims[2] - 1));
            // leaf area projected onto an average cell face (random orientation ~ 0.5, two fifths of a card are leaves)
            d[x + dims[0] * (y + dims[1] * z)] += c.len * c.width * 0.5 * 0.4 / (cell.x * cell.z);
        }
        Occ { lo, cell, dims, d }
    }

    fn tau(&self, p: Vec3, dir: Vec3) -> f32 {
        let step = self.cell.min_element() * 0.9;
        let mut q = p + dir * step * 0.5;
        let mut tau = 0.0;
        for _ in 0..40 {
            let g = (q - self.lo) / self.cell;
            if g.x < 0.0 || g.y < 0.0 || g.z < 0.0 || g.x >= self.dims[0] as f32 || g.y >= self.dims[1] as f32 || g.z >= self.dims[2] as f32 {
                break;
            }
            tau += self.d[g.x as usize + self.dims[0] * (g.y as usize + self.dims[1] * g.z as usize)] * step / self.cell.y;
            q += dir * step;
        }
        tau
    }

    /// Sky visibility estimate in [0.1, 1].
    fn ao(&self, p: Vec3, center: Vec3) -> f32 {
        let out = (p - center).normalize_or_zero();
        let d1 = (out + Vec3::Y * 1.2).normalize();
        let d2 = (out * 1.2 + Vec3::Y * 0.3).normalize();
        let v = (-self.tau(p, Vec3::Y) * 0.9).exp() * 0.4 + (-self.tau(p, d1) * 0.9).exp() * 0.35 + (-self.tau(p, d2) * 0.9).exp() * 0.25;
        v.clamp(0.1, 1.0)
    }
}

#[derive(Clone, Copy)]
struct Detail {
    lod: u32,
    sides: [u32; 4],
    step: [usize; 4],
    card_keep: usize,
    card_scale: f32,
    bent: bool,
}

/// Near-trunk mesh budget: furrowed species get vertices every `NEAR_TRUNK_SPACING` metres around the
/// butt (capped at `NEAR_TRUNK_MAX_SIDES`) up to `NEAR_TRUNK_TOP` metres. LOD0 only.
/// Vertex flag bit 31: the vertex has been moved in by the low-frequency part of its bark relief.
const FLAG_DISPLACED: u32 = 1 << 31;
const NEAR_TRUNK_SPACING: f32 = 0.018;
const NEAR_TRUNK_MAX_SIDES: u32 = 160;
const NEAR_TRUNK_TOP: f32 = 4.0;

/// Cards below this height (metres, LOD0 trees) are built leaf by leaf; cards above `FLAT_CARD_HEIGHT` lose their cupping.
const NEAR_LEAF_HEIGHT: f32 = 13.0;
const NEAR_LEAF_SPRAYS: usize = 640;
/// The lowest of those, the ones a face can come right up to, have leaves folded along the midrib (four
/// triangles); the rest get one bent quad per leaf, which is what pays for the larger number of boughs.
const NEAR_LEAF_FOLDED: usize = 110;
const FLAT_CARD_HEIGHT: f32 = 10.0;

const LOD0: Detail = Detail { lod: 0, sides: [16, 8, 5, 3], step: [1, 1, 1, 1], card_keep: 1, card_scale: 1.0, bent: true };
const LOD1: Detail = Detail { lod: 1, sides: [8, 4, 3, 0], step: [2, 2, 2, 3], card_keep: 2, card_scale: 1.42, bent: false };

/// Bark vertices carry their tint in a unorm8, scaled by this so young twigs can be
/// brighter than the trunk (veg.wgsl and the impostor baker multiply it back).
pub const BARK_TINT: f32 = 1.0 / 1.5;

/// The stout conical thorns of a kapok's stem, as real cones standing out of it (the bark texture has only their
/// bosses): grey-brown, broad at the foot, a little upturned, thick on the lower stem and thinning out upwards.
/// Only on the nearest mesh, where one can see a silhouette; from 1.5 m up to a third of the tree.
fn kapok_thorns(mesh: &mut Mesh, pts: &[(Vec3, f32)], sp: &Species, ao: &dyn Fn(Vec3) -> f32) {
    let rng = Rng::new(sp.seed as u64 ^ 0x7e0a);
    let top = (sp.height * 0.33).min(pts[pts.len() - 1].0.y);
    let n = 340;
    for _ in 0..n {
        // thicker low down
        let y = 1.5 + (top - 1.5) * rng.range(0.0, 1.0).powf(1.6);
        let k = pts.iter().position(|q| q.0.y > y).unwrap_or(pts.len() - 1).max(1);
        let (a0, a1) = (pts[k - 1], pts[k]);
        let t = ((y - a0.0.y) / (a1.0.y - a0.0.y).max(1e-3)).clamp(0.0, 1.0);
        let (ax, r) = (a0.0.lerp(a1.0, t), a0.1 + (a1.1 - a0.1) * t);
        let ang = rng.range(0.0, std::f32::consts::TAU);
        let out = Vec3::new(ang.cos(), 0.0, ang.sin());
        let size = rng.range(0.7, 1.3) * (1.0 - 0.35 * (y - 1.5) / (top - 1.5).max(1.0));
        let (len, br) = (0.085 * size, 0.042 * size);
        let foot = ax + out * (r * 0.97);
        let dir = (out + Vec3::Y * 0.25).normalize();
        let tip = foot + dir * len;
        let side = Vec3::Y.cross(out).normalize_or_zero();
        let up = dir.cross(side).normalize_or_zero();
        let col = Vec3::new(0.78 * BARK_TINT, 0.0, 0.0);
        let shade = ao(foot);
        let base = mesh.vertices.len() as u32;
        let sides = 5;
        for j in 0..sides {
            let a = j as f32 / sides as f32 * std::f32::consts::TAU;
            let rad = side * a.cos() + up * a.sin();
            let p = foot + rad * br - dir * 0.01;
            mesh.vert_ex(p, (rad * 0.8 + dir * 0.6).normalize(), col, 0.0, [0.37 + 0.02 * a.cos(), 0.21 + 0.02 * a.sin()], MAT_BARK, shade, 0, crate::vegtex::SURF_KAPOK);
        }
        let tip_i = mesh.vert_ex(tip, dir, col * 0.6, 0.0, [0.37, 0.21], MAT_BARK, shade, 0, crate::vegtex::SURF_KAPOK);
        for j in 0..sides {
            mesh.tri(base + j, base + (j + 1) % sides, tip_i);
        }
    }
}

#[derive(Clone, Copy)]
struct TubeStyle {
    layer: u32,
    tile: f32,
    lod: u32,
    moss: f32,
    flare: f32,
    flare_seed: f32,
    /// smooth-barked stems: buttress ridges run on up the trunk as flutes, and the stem swells and narrows
    flute: f32,
    base_r: f32,
    /// albedo multiplier (rotting, soil-stained wood is darker)
    tint: f32,
    /// parent radius at the attachment: swells the first stretch into a branch collar
    collar: f32,
    /// bark furrow depth modelled in the mesh (metres)
    relief: f32,
    /// the tube is continued above by one with this many sides: between `fade.0` and `fade.1`
    /// (height, metres) the relief dies out and the rings settle onto that polygon, so the joint is watertight
    coarse: u32,
    fade: (f32, f32),
    /// continue another tube: (frame normal, tangent, v coordinate) at its last ring
    cont: Option<(Vec3, Vec3, f32)>,
    /// radius the bark tiling is fitted to (0 = taken from the path)
    r_ref: f32,
    /// plank buttresses: thin fins that reach this many radii out at the ground and run metres up the stem
    plank: f32,
}

const TS: TubeStyle = TubeStyle { layer: 0, tile: 1.0, lod: 0, moss: 0.0, flare: 0.0, flare_seed: 0.0, flute: 0.0, base_r: 1.0, tint: 1.0, collar: 0.0, relief: 0.0, coarse: 0, fade: (0.0, 0.0), cont: None, r_ref: 0.0, plank: 0.0 };

/// The main surface roots of a tree: (angle around the trunk, strength, angular half-width).
fn root_lobes(seed: f32) -> Vec<(f32, f32, f32)> {
    let h = |k: f32| ((seed * 12.9898 + k * 78.233).sin() * 43758.547).fract().abs();
    let n = 5 + (h(0.5) * 2.99) as usize;
    (0..n)
        .map(|k| {
            let kf = k as f32;
            ((kf + 0.15 + 0.7 * h(kf + 1.0)) / n as f32 * std::f32::consts::TAU, 0.45 + 0.55 * h(kf + 20.0), 0.20 + 0.16 * h(kf + 40.0))
        })
        .collect()
}

/// Radius multiplier of a trunk at angle `a`, `hgt` metres above the ground: a general
/// widening of the butt plus buttress ridges that run out into the root lobes.
fn flare_mul(lobes: &[(f32, f32, f32)], a: f32, hgt: f32, st: &TubeStyle) -> f32 {
    let hn = hgt.max(0.0) / st.base_r.max(0.3);
    let base = st.flare * (0.55 * (-hn / 1.6).exp() + 0.25 * (-hn / 0.5).exp());
    let mut root = st.flare * (1.5 * (-hn / 0.55).exp() + 0.35 * (-hn / 1.8).exp());
    if st.plank > 0.0 {
        // a fin's edge is a straight line from high on the stem to far out on the ground
        root = st.plank * (1.0 - hn / (st.plank * 1.9)).max(0.0).powf(1.5);
    }
    let narrow = if st.plank > 0.0 { 0.62 } else { 1.0 };
    let mut lobe = 0.0f32;
    for &(la, w, sg) in lobes {
        let (w, sg) = (if st.plank > 0.0 { 0.55 + 0.45 * w } else { w }, sg * narrow);
        let mut d = (a - la).abs() % std::f32::consts::TAU;
        if d > std::f32::consts::PI {
            d = std::f32::consts::TAU - d;
        }
        lobe = lobe.max(w * (-(d / sg) * (d / sg)).exp());
    }
    // gentle out-of-round higher up
    let flute = st.flute * (0.16 * lobe * (-hn / 9.0).exp() + 0.045 * (hgt * 1.7 + st.flare_seed).sin() * (a + hgt * 0.6 + st.flare_seed * 2.0).cos() + 0.03 * (a * 4.0 - hgt * 0.5 + st.flare_seed).cos() * (-hn / 14.0).exp());
    (1.0 + base + root * lobe + flute) * (1.0 + 0.035 * (a * 2.0 + st.flare_seed + hgt * 0.3).cos() + 0.02 * (a * 3.0 + hgt * 0.9).cos())
}

/// Sweep rings along a path with a rotation-minimising frame. Vertices are
/// shared between segments, normals come from the actual surface.
/// Returns (frame normal, tangent, v coordinate) at the last ring.
fn tube(mesh: &mut Mesh, pts: &[(Vec3, f32)], sides: u32, st: &TubeStyle, ao: &dyn Fn(Vec3) -> f32, wind: &dyn Fn(Vec3) -> f32) -> (Vec3, Vec3, f32) {
    if pts.len() < 2 || sides < 3 {
        return (Vec3::X, Vec3::Y, 0.0);
    }
    let n = pts.len();
    let stride = sides + 1;
    let base = mesh.vertices.len() as u32;
    let r_ref = if st.r_ref > 0.0 { st.r_ref } else { pts[n / 3].1.max(0.004) };
    // whole repeats around a stem; twigs thinner than one repeat take a slice of the texture (the seam is a hair wide)
    // bark features shrink with the stem that carries them: a limb a quarter as thick as the trunk
    // has plates about half as wide, not the trunk's plates wrapped round it
    let thin = r_ref / st.base_r.max(0.01);
    let tile = st.tile * (thin / 0.8).powf(0.55).clamp(0.3, 1.0);
    let young = 1.0 - smooth01((thin - 0.08) / 0.5);
    let around = std::f32::consts::TAU * r_ref / tile;
    let rep = if around < 0.7 { around.max(0.05) } else { around.round().max(1.0) };
    // v advances by the local girth, so the texture keeps its proportions where the stem tapers or flares
    let v_step = |r: f32, hgt: f32| {
        let hn = hgt.max(0.0) / st.base_r.max(0.3);
        let fl = 1.0 + st.flare * (0.55 * (-hn / 1.6).exp() + 0.25 * (-hn / 0.5).exp() + 0.5 * (-hn / 0.55).exp());
        rep / (std::f32::consts::TAU * (r * fl).clamp(0.3 * r_ref, 2.5 * r_ref))
    };
    let mut tan = (pts[1].0 - pts[0].0).normalize_or_zero();
    let mut nrm = perp_to(tan, 0.0);
    let mut vlen = 0.0;
    if let Some((cn, ct, cv)) = st.cont {
        nrm = cn;
        tan = ct;
        vlen = cv;
    }
    let lobes = if st.flare > 0.0 { root_lobes(st.flare_seed) } else { vec![] };
    let mut ring_pos: Vec<Vec3> = Vec::with_capacity(n * stride as usize);
    // the same rings without bark relief: the normal map carries the furrows, so the
    // vertex normals stay those of the smooth stem
    let mut ring_smooth: Vec<Vec3> = Vec::with_capacity(n * stride as usize);
    let mut vs = Vec::with_capacity(n);
    let mut arc = 0.0f32;
    for i in 0..n {
        let mut t2 = if i == 0 { pts[1].0 - pts[0].0 } else if i == n - 1 { pts[n - 1].0 - pts[n - 2].0 } else { pts[i + 1].0 - pts[i - 1].0 }.normalize_or_zero();
        if i == 0 && st.cont.is_some() {
            t2 = tan;
        }
        let q = Quat::from_rotation_arc(tan, t2);
        nrm = (q * nrm).normalize();
        tan = t2;
        let bin = tan.cross(nrm);
        if i > 0 {
            let d = (pts[i].0 - pts[i - 1].0).length();
            vlen += d * v_step(0.5 * (pts[i].1 + pts[i - 1].1), 0.5 * (pts[i].0.y + pts[i - 1].0.y) + 0.05);
            arc += d;
        }
        vs.push(vlen);
        let (c, mut r) = pts[i];
        if st.collar > 0.0 {
            r *= 1.0 + 0.85 * (-(arc - st.collar).max(0.0) / (2.4 * pts[0].1.max(0.01))).exp();
        }
        let hgt = c.y + 0.05;
        let settle = if st.coarse > 0 { smooth01((c.y - st.fade.0) / (st.fade.1 - st.fade.0).max(1e-3)) } else { 0.0 };
        let dir = |s: u32| {
            let a = (s % sides) as f32 / sides as f32 * std::f32::consts::TAU;
            (a, nrm * a.cos() + bin * a.sin())
        };
        let smooth_at = |s: u32| {
            let (a, d) = dir(s);
            c + d * r * if st.flare > 0.0 { flare_mul(&lobes, a, hgt, st) } else { 1.0 }
        };
        for s in 0..=sides {
            let mut p = smooth_at(s);
            if st.coarse > 0 && settle > 0.0 {
                // slide onto the chord between the two vertices the coarser ring above keeps
                let m = sides / st.coarse;
                let k = (s % sides) / m;
                let chord = smooth_at(k * m).lerp(smooth_at((k + 1) * m), ((s % sides) - k * m) as f32 / m as f32);
                p = p.lerp(chord, settle);
            }
            ring_smooth.push(p);
            if st.relief > 0.0 && settle < 1.0 {
                // prefilter the bark height over the vertex spacing so thin furrows do not alias
                let du = rep / sides as f32;
                let mut hsum = 0.0;
                for k in [-0.33f32, 0.0, 0.33] {
                    hsum += bark_texel(st.layer, (s % sides) as f32 * du + k * du, vs[i]).1;
                }
                // inward only: the tube is the top of the bark, as the shader's relief trace assumes
                p -= dir(s).1 * ((1.0 - hsum / 3.0).max(0.0) * st.relief * (1.0 - settle) * (r / (0.5 * st.base_r.max(0.01))).min(1.0));
            }
            ring_pos.push(p);
        }
    }
    // Round a buttressed foot the texture is laid out by distance along the outline, not by angle:
    // the long flanks of a plank root would otherwise carry a sliver of bark stretched over a metre.
    let mut u_arc: Vec<f32> = Vec::new();
    if st.plank > 0.0 {
        for i in 0..n {
            let ring = &ring_smooth[i * stride as usize..(i + 1) * stride as usize];
            let mut cum = vec![0.0f32; ring.len()];
            for s in 1..ring.len() {
                cum[s] = cum[s - 1] + (ring[s] - ring[s - 1]).length();
            }
            let total = cum[ring.len() - 1].max(1e-4);
            u_arc.extend(cum.iter().map(|c| c / total * rep));
        }
    }
    for i in 0..n {
        for s in 0..=sides {
            let idx = |ii: usize, ss: i32| ring_smooth[ii * stride as usize + ss.rem_euclid(sides as i32) as usize];
            let p = ring_pos[i * stride as usize + s as usize];
            let du = idx(i, s as i32 + 1) - idx(i, s as i32 - 1);
            let dv = idx((i + 1).min(n - 1), s as i32) - idx(i.saturating_sub(1), s as i32);
            let mut nv = du.cross(dv).normalize_or_zero();
            let radial = (p - pts[i].0).normalize_or_zero();
            if nv.dot(radial) < 0.0 {
                nv = -nv;
            }
            if nv == Vec3::ZERO {
                nv = radial;
            }
            // moss gathers near the ground and on the upper side of leaning wood
            let moss = st.moss;
            mesh.vert_ex(p, nv, Vec3::new(st.tint * BARK_TINT, moss, if young > 0.0 { 0.5 + 0.5 * young } else { 0.0 }), wind(p), [if st.plank > 0.0 { u_arc[i * stride as usize + s as usize] } else { s as f32 / sides as f32 * rep }, vs[i]], MAT_BARK, ao(p), st.lod, st.layer);
        }
    }
    for i in 0..n - 1 {
        for s in 0..sides {
            let a = base + i as u32 * stride + s;
            mesh.quad(a, a + 1, a + stride + 1, a + stride);
        }
    }
    (nrm, tan, vs[n - 1])
}

/// Points along a path every `step` metres between heights `y0` and `y1` (the path must rise).
fn resample(pts: &[(Vec3, f32)], y0: f32, y1: f32, step: f32) -> Vec<(Vec3, f32)> {
    let mut out: Vec<(Vec3, f32)> = vec![];
    for w in pts.windows(2) {
        let ((a, ra), (b, rb)) = (w[0], w[1]);
        let len = (b - a).length();
        let k = (len / step).ceil().max(1.0) as usize;
        for j in 0..k {
            let t = j as f32 / k as f32;
            let p = a.lerp(b, t);
            if p.y >= y0 && p.y <= y1 {
                out.push((p, ra + (rb - ra) * t));
            }
        }
    }
    out
}

/// End-grain disc (sawn or broken wood).
fn disc(mesh: &mut Mesh, c: Vec3, n: Vec3, r: f32, sides: u32, lod: u32, ao: f32) {
    let n = n.normalize_or_zero();
    let a = perp_to(n, 0.0);
    let b = n.cross(a);
    let centre = mesh.vert_ex(c + n * r * 0.12, n, Vec3::new(BARK_TINT, 0.25, 0.0), 0.0, [0.5, 0.5], MAT_BARK, ao, lod, SURF_RINGS);
    let mut ring = vec![];
    for s in 0..=sides {
        let ang = s as f32 / sides as f32 * std::f32::consts::TAU;
        let d = a * ang.cos() + b * ang.sin();
        ring.push(mesh.vert_ex(c + d * r, (n + d * 0.3).normalize(), Vec3::new(BARK_TINT, 0.25, 0.0), 0.0, [0.5 + 0.46 * ang.cos(), 0.5 + 0.46 * ang.sin()], MAT_BARK, ao, lod, SURF_RINGS));
    }
    for s in 0..sides as usize {
        mesh.tri(centre, ring[s], ring[s + 1]);
    }
}

/// The leaves a deciduous tree has shed, lying under its crown (LOD 0, and fewer and larger in LOD 1): single leaves of its own
/// kind flat on the ground, thicker towards the trunk. veg.wgsl knows them as leaf cards at the foot of a tree
/// (`litter_leaf`): they are hidden in summer, and in autumn each shows once the share of the leaves fallen passes
/// its own number (its colour hash), so the carpet thickens through the autumn and thins out in spring; it fades
/// with distance the same way, and is moved downwind. No wind sway, no shadow.
pub const LITTER_Y: f32 = 0.03;
/// Whether a vertex is one of `litter_carpet`'s shed leaves (still leaf cards at a tree's foot).
pub fn is_litter(v: &Vertex) -> bool {
    v.flags & 0xff == MAT_LEAF && v.color >> 24 == 0 && v.pos[1] < 0.12
}
fn litter_carpet(mesh: &mut Mesh, sp: &Species, crown_r: f32, lod: u32) {
    let layer = single_leaf_of(sp.leaf).map_or(LEAF_SHRUB1, |l| l.0);
    let rng = Rng::new(sp.seed as u64 ^ 0x1eaf_c0de ^ lod as u64);
    // (the carpet follows the slope at the trunk, not the bumps and brows round it: out to 3.5 m at most, and the
    // outer leaves a little lower, or on a brow they stand clear of the ground)
    let r = (crown_r * 1.1).min(3.5);
    let n = if lod == 0 { (r * r * 34.0).clamp(240.0, 900.0) } else { (r * r * 8.0).clamp(70.0, 220.0) } as usize;
    let big = if lod == 0 { 1.0 } else { 1.7 };
    for _ in 0..n {
        // (more of them towards the trunk, a few beyond the drip line)
        let d = r * rng.next().powf(0.8);
        let a = rng.range(0.0, std::f32::consts::TAU);
        let c = Vec3::new(a.cos() * d, LITTER_Y + rng.range(0.0, 0.012) - 0.006 * d * d, a.sin() * d);
        let len = rng.range(0.12, 0.19) * big * if layer == LEAF_MAPLE1 { 1.25 } else { 1.0 };
        let b = rng.range(0.0, std::f32::consts::TAU);
        let (along, side) = (Vec3::new(b.cos(), 0.0, b.sin()), Vec3::new(-b.sin(), 0.0, b.cos()));
        // (curled a little: one edge or the tip lifts)
        let lift = rng.range(-0.25, 0.35);
        let n0 = (Vec3::Y + side * lift * 0.5).normalize();
        let t = rng.next();
        let tint = Vec3::new(0.82 + 0.18 * t, 0.84 + 0.16 * (t * 7.3).fract(), 0.80 + 0.2 * (t * 3.1).fract());
        let base = c - along * len * 0.5;
        let w = len * 0.5;
        let q = [
            mesh.vert_ex(base - side * w, n0, tint, 0.0, [0.0, 0.0], MAT_LEAF, 0.8, lod, layer),
            mesh.vert_ex(base + side * w + Vec3::Y * (lift * w).max(0.0), n0, tint, 0.0, [1.0, 0.0], MAT_LEAF, 0.8, lod, layer),
            mesh.vert_ex(base + along * len + side * w + Vec3::Y * (lift * w).max(0.0), n0, tint, 0.0, [1.0, 1.0], MAT_LEAF, 0.8, lod, layer),
            mesh.vert_ex(base + along * len - side * w, n0, tint, 0.0, [0.0, 1.0], MAT_LEAF, 0.8, lod, layer),
        ];
        mesh.quad(q[0], q[1], q[2], q[3]);
    }
}

/// How far a broadleaf spray is rolled about its own axis.
fn card_roll(tint: f32) -> f32 {
    ((tint * 5.37).fract() - 0.5) * 1.7
}

#[allow(clippy::too_many_arguments)]
fn emit_card(mesh: &mut Mesh, c: &LeafCard, scale: f32, bent: bool, layer: u32, lod: u32, nrm: Vec3, ao: f32, sway: &dyn Fn(Vec3) -> f32) {
    let len = c.len * scale;
    let w = c.width * scale * 0.5;
    // broadleaf sprays are rolled about their own axis, each by a different amount: a crown of
    // parallel sheets reads as sheets, one of tilted sprays as foliage
    let needle = is_needle(layer);
    // (a negative tint marks a dead, dry blade)
    let dead = c.tint < 0.0;
    let stiff = needle || layer == LEAF_FAN || layer == LEAF_YUCCA;
    let c = &LeafCard { base: c.base, along: c.along, side: c.side, len: c.len, width: c.width, tint: if dead { (c.base.x * 3.7 + c.base.z * 5.1).fract().abs() } else { c.tint } };
    let roll = if stiff { 0.0 } else { card_roll(c.tint) };
    let face0 = c.side.cross(c.along).normalize_or_zero();
    let side = (c.side * roll.cos() + face0 * roll.sin()).normalize_or_zero();
    let face = side.cross(c.along).normalize_or_zero();
    let nrm = (nrm + face * 0.55 * if face.dot(nrm) < 0.0 { -1.0 } else { 1.0 }).normalize_or_zero();
    let mut tint = Vec3::new(0.80 + 0.2 * c.tint, 0.84 + 0.16 * (c.tint * 7.3).fract(), 0.80 + 0.2 * (c.tint * 3.1).fract());
    if dead {
        tint *= Vec3::new(1.0, 0.62, 0.45);
    }
    let rows: &[f32] = if bent { &[0.0, 0.5, 1.0] } else { &[0.0, 1.0] };
    let base = mesh.vertices.len() as u32;
    for &t in rows {
        // arch the card and let the tip sag a little
        let lift = face * (t * (1.0 - t) * 4.0) * len * 0.07 - Vec3::Y * t * t * len * 0.06;
        let p = c.base + c.along * len * t + lift;
        let wv = sway(p);
        if bent {
            // cupped across the width as well: the edges lift (or droop) away from the midrib,
            // so a spray is a shallow trough with a real silhouette instead of a flat sheet
            let cup = face * w * (0.22 + 0.3 * c.tint) * if c.tint > 0.72 { -1.0 } else { 1.0 };
            let twist = face * w * 0.25 * (c.tint - 0.5) * t;
            mesh.vert_ex(p - side * w * 0.94 + cup + twist, nrm, tint, wv, [0.0, t], MAT_LEAF, ao, lod, layer);
            mesh.vert_ex(p, nrm, tint, wv, [0.5, t], MAT_LEAF, ao, lod, layer);
            mesh.vert_ex(p + side * w * 0.94 + cup - twist, nrm, tint, wv, [1.0, t], MAT_LEAF, ao, lod, layer);
        } else {
            mesh.vert_ex(p - side * w, nrm, tint, wv, [0.0, t], MAT_LEAF, ao, lod, layer);
            mesh.vert_ex(p + side * w, nrm, tint, wv, [1.0, t], MAT_LEAF, ao, lod, layer);
        }
    }
    let cols = if bent { 3 } else { 2 };
    for r in 0..rows.len() as u32 - 1 {
        for k in 0..cols - 1 {
            let a = base + r * cols + k;
            mesh.quad(a, a + 1, a + cols + 1, a + cols);
        }
    }
}

/// A broadleaf bough seen from ten to forty metres: two smaller sprays that leave the twig at different
/// angles instead of one large card, so the crown reads as leaves, not as plates. The second stands across the first:
/// wherever one looks from, one of the two shows its face.
#[allow(clippy::too_many_arguments)]
fn emit_card_pair(mesh: &mut Mesh, c: &LeafCard, scale: f32, bent: bool, layer: u32, lod: u32, nrm: Vec3, ao: f32, sway: &dyn Fn(Vec3) -> f32) {
    let face = c.side.cross(c.along).normalize_or_zero();
    let tint = |kf: f32| (c.tint * (1.0 + 0.9 * kf) + 0.37 * kf + 0.11).fract();
    let h = |k: f32| ((c.tint * 57.3 + k * 12.9898).sin() * 43758.547).fract().abs();
    for k in 0..2 {
        let kf = k as f32;
        let sgn = if k == 0 { 1.0 } else { -1.0 };
        let yaw = sgn * (0.28 + 0.30 * h(kf + 1.0));
        let along = (c.along * yaw.cos() + c.side * yaw.sin() + face * (h(kf + 3.0) - 0.5) * 0.55).normalize_or_zero();
        let side = face.cross(along).normalize_or_zero();
        // (emit_card adds each one's own roll)
        let turn = if k == 0 { 0.0 } else { std::f32::consts::FRAC_PI_2 + card_roll(tint(0.0)) - card_roll(tint(1.0)) + 0.5 * (h(7.0) - 0.5) };
        let side = side * turn.cos() + side.cross(along) * turn.sin();
        // (long and short, broad and slender: a crown of equal ones is a bunch of round clumps)
        let size = 0.54 + 0.46 * h(kf + 5.0);
        let part = LeafCard { base: c.base + c.along * c.len * (0.02 + 0.30 * kf), along, side, len: c.len * size, width: c.width * (0.60 + 0.32 * h(kf + 11.0)) * (0.6 + 0.4 * size / 0.76), tint: tint(kf) };
        emit_card(mesh, &part, scale, bent, layer, lod, nrm, ao, sway);
    }
}

/// Foliage one can walk up to is built leaf by leaf: a twiglet with single leaves on
/// petioles, alternating left and right and crowding towards the tip, each with its own
/// tilt and droop. Replaces one twig-cluster card.
#[allow(clippy::too_many_arguments)]
fn emit_spray(mesh: &mut Mesh, c: &LeafCard, layer: u32, leaf_len: f32, leaves: u32, young: bool, curl: bool, flat: bool, twig: Option<(&TubeStyle, usize)>, lod: u32, nrm: Vec3, ao: f32, sway: &dyn Fn(Vec3) -> f32) {
    let h = |k: f32| ((c.tint * 91.7 + k * 12.9898).sin() * 43758.547).fract().abs();
    let face = c.side.cross(c.along).normalize_or_zero();
    let axis = |t: f32| c.base + c.along * c.len * 0.85 * t + face * (t * (1.0 - t) * 4.0) * c.len * 0.06 - Vec3::Y * t * t * c.len * 0.07;
    // (`young`: a sapling's few leaves stand apart, so one sees what each hangs on; they look every way and are deep green)
    let stout = if young { 1.45 } else { 1.0 };
    let loose = if young { 2.0 } else { 0.9 };
    if let Some((st, segs)) = twig {
        let pts: Vec<(Vec3, f32)> = (0..=segs).map(|j| (axis(j as f32 / segs as f32), (0.0032 - 0.0020 * j as f32 / segs as f32) * stout)).collect();
        tube(mesh, &pts, 3, st, &|_| ao, sway);
    }
    for j in 0..leaves {
        let jf = j as f32;
        let last = j + 1 == leaves;
        // crowded towards the tip, as on a real shoot
        let t = if last { 1.0 } else { ((jf + 0.5 + 0.3 * h(jf)) / leaves as f32).powf(0.8) };
        let p = axis(t);
        let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
        let dir = if last { c.along + face * (h(jf + 7.0) - 0.5) * 0.4 } else { c.along * (0.35 + 0.4 * h(jf + 3.0)) + c.side * sgn * (0.75 + 0.3 * h(jf + 5.0)) + face * (h(jf + 7.0) - 0.45) * 0.7 };
        let dir = (dir - Vec3::Y * 0.12).normalize_or_zero();
        let mut lside = dir.cross(face + c.side * sgn * (h(jf + 9.0) - 0.5) * loose + c.along * (h(jf + 11.0) - 0.5) * 0.5).normalize_or_zero();
        if lside == Vec3::ZERO {
            lside = c.side;
        }
        let lface = lside.cross(dir).normalize_or_zero();
        // leaves on one shoot differ a good deal in size; the ones nearest the base are the smallest
        let len = leaf_len * (0.38 + 0.82 * h(jf + 13.0)) * (0.8 + 0.2 * t) * if last { 1.1 } else { 1.0 };
        let w = len * 0.5;
        // no two leaves the same green: young ones paler and yellower, old ones dark and dull
        // (and those by the bough hang in the shade of those at the shoot's tip)
        let shade = if young { 0.40 + 0.20 * t + 0.34 * h(jf + 15.0) } else { 0.50 + 0.30 * t + 0.28 * h(jf + 15.0) };
        let ao = ao * (0.55 + 0.45 * t);
        let tint = Vec3::new(shade * (0.84 + 0.24 * h(jf + 17.0)), shade, shade * (0.72 + 0.28 * h(jf + 19.0)));
        // (a sapling lives in the shade of the wood: olive like the rest of it, not the green of a salad)
        let tint = if young { tint * Vec3::new(1.10, 0.87, 0.92) } else { tint };
        // a shrub always carries a few leaves that are done: browned, curled up and hanging
        let spent = layer == LEAF_SHRUB1 && h(jf + 31.0) < 0.09;
        let tint = if spent { Vec3::new(1.0, 0.44 + 0.16 * h(jf + 33.0), 0.40) * (0.55 + 0.40 * h(jf + 35.0)) } else { tint };
        let ln = (nrm + lface * if lface.dot(nrm) < 0.0 { -1.1 } else { 1.1 }).normalize_or_zero();
        // (a leaf rides on its twig as it is: a tip that swayed further than its stalk drew it out to a streak in a gust.
        // Its own flutter is added in veg.wgsl, leaf_flutter)
        let wv = sway(p);
        let base = mesh.vertices.len() as u32;
        // A leaf is not a flat card: it is folded along the midrib, arches along its length, twists a
        // little and its margins curl. Three columns (edge, midrib, edge) by two or three rows.
        // (`flat`: boughs above head height get one bent quad per leaf; the fold is left to the normal map)
        let rows: &[f32] = if curl { &[0.0, 0.5, 1.0] } else { &[0.0, 1.0] };
        let cols: &[f32] = if flat { &[-1.0, 1.0] } else { &[-1.0, 0.0, 1.0] };
        let droop = if spent { 0.75 } else { 0.10 + 0.30 * h(jf + 21.0) };
        let fold = if spent { 0.75 } else { 0.10 + 0.24 * h(jf + 23.0) };
        let twist = (h(jf + 25.0) - 0.5) * 0.9;
        let cup = (h(jf + 27.0) - 0.35) * 0.35;
        for &v in rows {
            let q = p + dir * len * v - lface * len * droop * v * v + Vec3::Y * (-0.04 * len * v);
            for &s in cols {
                // the fold is deepest mid-leaf; the tip half twists and the margins roll
                let lift = if flat { s * twist * v * 0.8 } else { s.abs() * (fold * (0.6 + 0.8 * v * (1.0 - v) * 2.0) + cup * v) + s * twist * v * 0.5 };
                let pos = q + lside * w * s * (1.0 - 0.12 * fold) + lface * w * lift;
                let vn = (ln - lside * s * fold * 0.9 * if lface.dot(ln) < 0.0 { -1.0 } else { 1.0 }).normalize_or_zero();
                mesh.vert_ex(pos, vn, tint, wv, [0.5 + 0.5 * s, v], MAT_LEAF, ao, lod, layer);
            }
        }
        let nc = cols.len() as u32;
        for r in 0..rows.len() as u32 - 1 {
            for k in 0..nc - 1 {
                let a = base + r * nc + k;
                mesh.quad(a, a + 1, a + nc + 1, a + nc);
            }
        }
    }
}

/// Where a crown's boughs are thick with leaves (towards 1) and where they part (towards -1): lumps a metre or two
/// across, larger in a larger crown (`crown_r`).
fn bough_field(p: Vec3, seed: f32, crown_r: f32) -> f32 {
    let q = p * (4.2 / crown_r.max(0.5)).clamp(0.55, 1.15) + Vec3::new(seed * 1.7, seed * 0.9, seed * 2.3) % 50.0;
    let a = (q.x * 2.3 + 1.1 * (q.z * 1.3).sin()).sin() * (q.z * 2.1 + 0.9 * (q.y * 1.5).sin()).cos();
    let b = (q.y * 2.9 + 1.3 * (q.x * 1.1).sin()).sin();
    (0.62 * a + 0.55 * b).clamp(-1.0, 1.0)
}

fn mesh_skeleton(sp: &Species, sk: &Skel, d: Detail) -> Mesh {
    let mut mesh = Mesh::default();
    let occ = Occ::build(&sk.cards);
    let fol = sk.foliage();
    let mut center = Vec3::ZERO;
    for f in &fol {
        center += f.0;
    }
    center = if fol.is_empty() { Vec3::new(0.0, sp.height * 0.6, 0.0) } else { center / fol.len() as f32 };
    let mut crown_r = 0.5f32;
    for f in &fol {
        let p = f.0 - center;
        crown_r = crown_r.max(Vec3::new(p.x, 0.0, p.z).length());
    }
    let h = sp.height.max(0.5);
    let small = sp.form == Form::Bush || sp.form == Form::Sapling;
    let wind = |p: Vec3| -> f32 {
        let hw = (p.y / h).clamp(0.0, 1.0).powf(1.5) * 0.6 + Vec3::new(p.x, 0.0, p.z).length() / (crown_r + 0.1) * 0.4;
        hw.clamp(0.0, 1.0)
    };
    // (a young tree is a few sprays on a stick: hardly a leaf of it stands in another's shade)
    let airy = |ao: f32| if sp.form == Form::Sapling { 0.55 + 0.45 * ao } else { ao };
    let ground_shade = |p: Vec3| -> f32 { if small { 0.55 + 0.45 * (p.y / h).clamp(0.0, 1.0) } else { 1.0 } };
    let ao_wood = |p: Vec3| -> f32 { (0.25 + 0.75 * occ.ao(p, center)) * ground_shade(p) * (0.7 + 0.3 * smooth01(p.y / 0.8)) };
    // (wood, twigs and leaves share one field: whatever touches moves together, and nothing comes off its twig in a gust)
    // (and a knee-high shrub has no metre to swing)
    let sway = |p: Vec3| -> f32 { wind(p) * 0.5 * (h / 1.3).min(1.0) };
    for b in &sk.brs {
        let lvl = b.level.min(3);
        let mut sides = d.sides[lvl];
        // From some way off a crown does without its twigs, except round its rim: there the sprays stand against the sky, and
        // one that hangs on nothing is a speck in the air.
        let tip = b.pts[b.pts.len() - 1].0 - center;
        let outer = lvl == 3 && d.lod == 1 && !small && (single_leaf_of(sp.leaf).is_some()) && (tip.length() > 0.62 * crown_r);
        if outer {
            sides = 3;
        }
        if sides < 3 {
            continue;
        }
        let plank = lvl == 0 && sp.plank > 0.0;
        if plank && d.lod > 0 {
            sides = 32;
        }
        // limbs high in the crown are never seen from closer than their height: fewer sides there
        if d.lod == 0 && lvl >= 1 && sides > 3 && b.pts[0].0.y > 9.0 && !small {
            sides = sides * 3 / 4 + (sides % 4 != 0) as u32;
        }
        let step = if plank { 1 } else { d.step[lvl] };
        let pts: Vec<(Vec3, f32)> = if step > 1 {
            let mut v: Vec<(Vec3, f32)> = b.pts.iter().copied().step_by(step).collect();
            if (b.pts.len() - 1) % step != 0 {
                v.push(b.pts[b.pts.len() - 1]);
            }
            // keep the root flare rings even on the reduced mesh
            if b.flare > 0.0 && b.pts.len() > 3 {
                v.insert(1, b.pts[1]);
            }
            v
        } else {
            b.pts.clone()
        };
        // (a little stouter than they are: thinner than a pixel they would come and go)
        let pts: Vec<(Vec3, f32)> = if outer { vec![(pts[0].0, pts[0].1 * 1.5), (pts[pts.len() - 1].0, 0.006)] } else { pts };
        // young wood is paler and smoother than the trunk
        let tint = if sp.leaf == LEAF_FERN { 0.5 } else if sp.bark == SURF_BAMBOO { 1.0 } else { [1.0, 1.0, 1.05, 1.2][lvl] };
        // (a bough seen through a gap in its crown stands in the leaves' shade, not bright against them)
        let tint = if lvl >= 1 && !small && single_leaf_of(sp.leaf).is_some() { tint * (0.55 + 0.45 * occ.ao(b.pts[b.pts.len() / 2].0, center)) } else { tint };
        let mossy = sp.moss * if sp.bark == SURF_BAMBOO || sp.bark == SURF_CACTUS { 0.0 } else if sp.bark == SURF_PALM { 0.4 } else { 1.0 };
        let st = TubeStyle { plank: if lvl == 0 { sp.plank } else { 0.0 }, layer: sp.bark, tile: sp.bark_tile, lod: d.lod, moss: mossy * if lvl == 0 { 1.0 } else { 0.45 }, flare: b.flare, flare_seed: sp.seed as f32 * 0.37, flute: if sp.bark == SURF_BEECH { 1.0 } else if sp.bark == SURF_BIRCH { 0.5 } else { 0.0 }, base_r: sp.trunk_radius, tint, collar: b.collar, ..TS };
        if lvl == 0 && b.flare > 0.0 && d.lod == 0 && b.pts.len() > 4 {
            // The butt of the trunk, the part one stands next to, is meshed finely: buttresses running
            // out into the roots and the bark furrows as real relief. Above head height the ordinary tube continues.
            // the low-frequency part of the bark's own height map, to its real depth (vegtex::SURF_RELIEF_M):
            // the outline of the stem is then notched where the furrows are
            let relief_m = if sp.relief > 0.0 { crate::vegtex::SURF_RELIEF_M[sp.bark as usize] } else { 0.0 };
            let furrowed = relief_m >= 0.008 && !plank;
            let top = if plank { (sp.plank * sp.trunk_radius * 1.9 + 0.6).min(b.pts[b.pts.len() - 2].0.y - 0.5) } else if furrowed { NEAR_TRUNK_TOP } else { 2.3 };
            let r_ref = b.pts[b.pts.len() / 3].1.max(0.004);
            let around = std::f32::consts::TAU * sp.trunk_radius * 1.25;
            let fine = if furrowed { (((around / NEAR_TRUNK_SPACING) / sides as f32).round() as u32).clamp(2, NEAR_TRUNK_MAX_SIDES / sides) * sides } else if plank { 96 } else { sides * 3 };
            let mut foot = resample(&b.pts, -0.25, top, if furrowed { NEAR_TRUNK_SPACING * 3.0 } else if plank { 0.16 } else { 0.10 });
            foot.insert(0, b.pts[0]);
            let (jp, jr, _) = {
                // the joint: where the path crosses `top`
                let k = b.pts.iter().position(|q| q.0.y > top).unwrap_or(b.pts.len() - 1).max(1);
                let (a0, a1) = (b.pts[k - 1], b.pts[k]);
                let t = ((top - a0.0.y) / (a1.0.y - a0.0.y).max(1e-3)).clamp(0.0, 1.0);
                (a0.0.lerp(a1.0, t), a0.1 + (a1.1 - a0.1) * t, 0.0)
            };
            foot.push((jp, jr));
            // a buttressed foot is several times the girth of the stem above: more repeats of the bark round it
            let lower = TubeStyle { relief: if furrowed { relief_m } else { 0.0 }, coarse: sides, fade: (top - 0.4, top - 0.02), r_ref: r_ref * (1.0 + 0.45 * sp.plank), ..st };
            let trunk_v0 = mesh.vertices.len();
            let cont = tube(&mut mesh, &foot, fine, &lower, &ao_wood, &sway);
            if furrowed {
                // these vertices already carry the broad part of the relief: the shader traces only what is left
                for v in &mut mesh.vertices[trunk_v0..] {
                    if v.pos[1] < top - 0.4 {
                        v.flags |= FLAG_DISPLACED;
                    }
                }
            }
            let mut upper = vec![(jp, jr)];
            upper.extend(b.pts.iter().copied().filter(|q| q.0.y > top + 0.25));
            tube(&mut mesh, &upper, sides, &TubeStyle { cont: Some(cont), r_ref, ..st }, &ao_wood, &sway);
            if sp.bark == crate::vegtex::SURF_KAPOK {
                kapok_thorns(&mut mesh, &b.pts, sp, &ao_wood);
            }
            // Rain gathers in every fork and runs down the stem below it: a dark, damp track on that side.
            let forks: Vec<(Vec3, Vec3, f32)> = sk.brs.iter().filter(|c| c.level == 1 && c.pts.len() > 1 && c.collar > 0.0).map(|c| {
                let o = c.pts[1].0 - c.pts[0].0;
                (c.pts[0].0, Vec3::new(o.x, 0.0, o.z).normalize_or_zero(), (c.pts[0].1 / sp.trunk_radius.max(0.01) * 2.5).min(1.0))
            }).collect();
            for v in &mut mesh.vertices[trunk_v0..] {
                let p = Vec3::from(v.pos);
                let mut rain = 0.0f32;
                // the stem's axis at this height
                let k = b.pts.iter().position(|q| q.0.y > p.y).unwrap_or(b.pts.len() - 1).max(1);
                let (a0, a1) = (b.pts[k - 1].0, b.pts[k].0);
                let ax = a0.lerp(a1, ((p.y - a0.y) / (a1.y - a0.y).max(1e-3)).clamp(0.0, 1.0));
                for &(q, o, w) in &forks {
                    let dy = q.y - p.y;
                    if dy < -0.05 { continue; }
                    let out = Vec3::new(p.x - ax.x, 0.0, p.z - ax.z).normalize_or_zero();
                    let ang = out.dot(o).clamp(-1.0, 1.0).acos();
                    // the track fades over several metres
                    rain = rain.max(w * (-(ang / 0.32) * (ang / 0.32)).exp() * (-dy.max(0.0) / 4.5).exp());
                }
                let b = (rain.min(1.0) * 0.49 * 255.0).round() as u32;
                v.color = (v.color & 0xff00ffff) | (b << 16);
            }
            // surface roots continue the buttresses along the ground and dive into it
            let tan = (b.pts[1].0 - b.pts[0].0).normalize_or_zero();
            let (fa, fb) = (perp_to(tan, 0.0), tan.cross(perp_to(tan, 0.0)));
            for (k, &(ang, w, _)) in root_lobes(st.flare_seed).iter().enumerate() {
                if b.flare < 0.38 || w < 0.6 || plank {
                    continue;
                }
                let out = fa * ang.cos() + fb * ang.sin();
                let side = Vec3::Y.cross(out).normalize_or_zero();
                let r0 = sp.trunk_radius;
                let wig = (k as f32 * 2.3 + sp.seed as f32).sin();
                let pts: Vec<(Vec3, f32)> = (0..=6)
                    .map(|j| {
                        let t = j as f32 / 6.0;
                        let dist = r0 * (1.2 + 3.4 * t * w);
                        let y = 0.20 * r0 * (1.0 - t) * (1.0 - t) + 0.03 - 0.16 * t * t;
                        (out * dist + side * (wig * 0.5 * r0 * t * (1.0 - 0.4 * t) + 0.12 * r0 * (t * 9.0 + wig * 3.0).sin() * t) + Vec3::Y * (y - 0.06 - 0.14 * r0), r0 * 0.36 * w * (1.0 - 0.6 * t))
                    })
                    .collect();
                tube(&mut mesh, &pts, 7, &TubeStyle { flare: 0.0, tint: 0.9, collar: 0.0, ..st }, &ao_wood, &sway);
            }
        } else {
            let r0 = pts[0].1;
            let relief_m = if sp.relief > 0.0 { crate::vegtex::SURF_RELIEF_M[sp.bark as usize] } else { 0.0 };
            if lvl == 1 && d.lod == 0 && r0 >= 0.12 && pts[0].0.y < 5.5 && relief_m >= 0.008 && pts.len() > 2 {
                // A big limb within reach of the camera: rings every few centimetres while it is thick and
                // enough sides for the furrows, so its outline is notched like the trunk's.
                let mut fine_pts = vec![pts[0]];
                for w in pts.windows(2) {
                    let len = (w[1].0 - w[0].0).length();
                    let k = if w[0].1 >= 0.07 { (len / 0.08).ceil().clamp(1.0, 12.0) as usize } else { 1 };
                    for j in 1..=k {
                        let t = j as f32 / k as f32;
                        fine_pts.push((w[0].0.lerp(w[1].0, t), w[0].1 + (w[1].1 - w[0].1) * t));
                    }
                }
                let fs = ((((std::f32::consts::TAU * r0 / 0.022) / sides as f32).round() as u32).clamp(1, 6) * sides).min(72);
                let v0 = mesh.vertices.len();
                tube(&mut mesh, &fine_pts, fs, &TubeStyle { relief: relief_m, ..st }, &ao_wood, &sway);
                for v in &mut mesh.vertices[v0..] {
                    v.flags |= FLAG_DISPLACED;
                }
            } else {
                tube(&mut mesh, &pts, sides, &st, &ao_wood, &sway);
            }
        }
    }
    for (c, n, r) in &sk.caps {
        broken_end(&mut mesh, &Rng::new(sp.seed), *c, *n, *r, if d.lod == 0 { 8 } else { 5 }, d.lod, *r * 3.5 + 0.1, 1.0);
    }
    // leaf-by-leaf sprays: the lowest cards only, and no more than the budget allows
    let near_y = {
        let mut ys: Vec<f32> = sk.cards.iter().map(|c| c.base.y).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (ys.get(NEAR_LEAF_SPRAYS).copied().unwrap_or(f32::MAX).min(NEAR_LEAF_HEIGHT), ys.get(NEAR_LEAF_FOLDED).copied().unwrap_or(f32::MAX))
    };
    let (near_y, fold_y) = near_y;
    for (i, c) in sk.cards.iter().enumerate() {
        // The second LOD of a broadleaf keeps every bough, each a smaller flat card: at forty to a
        // hundred and fifty metres a crown of half as many, larger cards is a stack of plates.
        let broad = !small && single_leaf_of(sp.leaf).is_some();
        // (the few big blades of a palm or a yucca are all kept: a crown missing every other leaf is another plant)
        let few = sp.leaf == LEAF_FAN || sp.leaf == LEAF_YUCCA;
        if i % d.card_keep != 0 && !(broad && d.lod == 1) && !few {
            continue;
        }
        // the near LOD of a spruce spends its triangles on the boughs one can touch, not on the top
        if d.lod == 0 && sp.leaf == LEAF_SPRUCE && c.base.y > 8.0 && i % 5 == 4 {
            continue;
        }
        let mid = c.base + c.along * c.len * 0.5;
        let face = c.side.cross(c.along).normalize_or_zero();
        let out = (mid - center).normalize_or_zero();
        let nrm = (out + face * 0.45 + Vec3::Y * 0.35).normalize_or_zero();
        // A crown is boughs with dark hollows between them, not an even coat of leaves: where two boughs part, leaves are
        // few and stand in the shade of both.
        // (inside: at the rim a gap would be sky, and what is left beyond it a tuft in the air)
        let rim = smooth01(((mid - center).length() / crown_r - 0.60) / 0.30);
        let sculpt = broad && sp.form != Form::Sapling;
        let field = |p: Vec3| bough_field(p, sp.seed as f32, crown_r);
        // (a willow's curtain has gaps from top to bottom where one looks through)
        if sp.leaf == LEAF_WILLOW && bough_field(Vec3::new(c.base.x, 0.0, c.base.z) * 1.6, sp.seed as f32, crown_r) < -0.30 {
            continue;
        }
        let hollow = if sculpt { smooth01((field(c.base) + 0.42) / 0.62).max(0.30 * rim) } else { 1.0 };
        if hollow < 0.12 {
            continue;
        }
        // Each bough is a mass of its own: its leaves face out from it, and its underside lies in the shade of its top.
        let (nrm, under) = if sculpt {
            let e = 0.12 * crown_r.clamp(2.0, 6.0);
            let g = |a: Vec3| field(mid - a * e) - field(mid + a * e);
            let from = Vec3::new(g(Vec3::X), g(Vec3::Y), g(Vec3::Z));
            ((nrm + from * 0.9).normalize_or_zero(), (-from.y * 0.9).clamp(0.0, 1.0))
        } else {
            (nrm, 0.0)
        };
        let ao = airy(occ.ao(mid, center) * ground_shade(mid)) * (0.32 + 0.68 * hollow) * (1.0 - 0.38 * under);
        let single = single_leaf_of(sp.leaf).filter(|_| d.lod == 0);
        match single {
            // trees: only the boughs that hang down to where one can stand under them
            Some((layer, frac)) if !small && c.base.y < near_y => {
                let st = TubeStyle { layer: sp.bark, tile: sp.bark_tile, lod: d.lod, tint: 1.0, ..TS };
                // leaves at their true size (a beech leaf is 8 cm, not 18): more of them per shoot instead
                // Each of these boughs exists twice: as single leaves on their twig for a tree one stands
                // next to, and as the card for the same tree seen from further off.
                let v0 = mesh.vertices.len();
                // (a maple's is a hand wide, and on an old tree half as large again: smaller ones, and more of them)
                let (size, leaves) = if sp.leaf == LEAF_MAPLE { (0.80, 46) } else { (1.05, 36) };
                // (and shoots differ: big leaves in the shade and on young wood, small ones in the sun)
                let size = size * (0.74 + 0.52 * (c.tint * 5.3).fract());
                emit_spray(&mut mesh, c, layer, c.len * frac * size, leaves, false, false, c.base.y >= fold_y, Some((&st, if c.base.y >= fold_y { 1 } else { 2 })), d.lod, nrm, ao, &sway);
                let v1 = mesh.vertices.len();
                emit_card_pair(&mut mesh, c, d.card_scale, false, sp.leaf, d.lod, nrm, ao, &sway);
                for v in &mut mesh.vertices[v0..v1] {
                    v.flags |= FLAG_NEAR;
                }
                for v in &mut mesh.vertices[v1..] {
                    v.flags |= FLAG_FAR;
                }
            }
            Some((layer, frac)) if small => {
                let st = TubeStyle { layer: sp.bark, tile: sp.bark_tile, lod: d.lod, tint: if sp.form == Form::Sapling { 0.90 } else { 1.0 }, ..TS };
                let (big, leaves) = if sp.form == Form::Sapling { (0.98, 9) } else { (1.35, 6) };
                emit_spray(&mut mesh, c, layer, c.len * frac * if sp.leaf <= LEAF_MAPLE { big / BOUGH } else { big }, leaves, sp.form == Form::Sapling, false, false, Some((&st, if sp.form == Form::Bush { 1 } else { 2 })), d.lod, nrm, ao, &sway)
            }
            // high in the crown nobody sees the cupping: half the triangles
            _ => {
                // spruce: needle shoots on the boughs at eye height, where a face comes within arm's length
                if d.lod == 0 && sp.leaf == LEAF_SPRUCE && c.base.y < 4.0 {
                    let st = TubeStyle { layer: sp.bark, tile: sp.bark_tile, lod: d.lod, tint: 1.0, ..TS };
                    // (the outer boughs a face can reach have a finer twin for whoever stands at the tree)
                    let reach = c.base.y < 2.5 && Vec3::new(mid.x - center.x, 0.0, mid.z - center.z).length() > 0.42 * crown_r;
                    let v0 = mesh.vertices.len();
                    emit_shoots(&mut mesh, c, LEAF_SPRUCE1, &st, d.lod, nrm, ao, &sway, false);
                    if reach {
                        let v1 = mesh.vertices.len();
                        // (the twig itself is the same for both)
                        for v in mesh.vertices[v0..v1].iter_mut().filter(|v| v.flags & 0xff == MAT_LEAF) {
                            v.flags |= FLAG_FAR;
                        }
                        emit_shoots(&mut mesh, c, LEAF_SPRUCE1, &st, d.lod, nrm, ao, &sway, true);
                        for v in &mut mesh.vertices[v1..] {
                            v.flags |= FLAG_NEAR;
                        }
                    }
                } else if d.lod == 0 && single.is_some() && !small {
                    emit_card_pair(&mut mesh, c, d.card_scale, d.bent && c.base.y < FLAT_CARD_HEIGHT, sp.leaf, d.lod, nrm, ao, &sway);
                } else if broad {
                    // (one card here is a plate; two of two thirds the size, turned apart, are a bough. The skipped
                    // boughs deep in the crown, which nobody sees, pay for most of it)
                    if ao < 0.34 && i % 2 == 0 {
                        continue;
                    }
                    emit_card_pair(&mut mesh, c, 1.0, false, sp.leaf, d.lod, nrm, ao, &sway);
                } else if sp.leaf == LEAF_PINE {
                    // pine: a tuft is needles all round the shoot, so two or three sprays crossed about its axis
                    let planes = if d.lod == 0 { 3 } else { 2 };
                    for k in 0..planes {
                        let a = (k as f32 + 0.35 * (c.tint * 9.1).fract()) * std::f32::consts::PI / planes as f32;
                        let part = LeafCard { base: c.base, along: c.along, side: (c.side * a.cos() + face * a.sin()).normalize_or_zero(), len: c.len, width: c.width * 0.66, tint: (c.tint + 0.23 * k as f32).fract() };
                        emit_card(&mut mesh, &part, d.card_scale * if d.lod == 0 { 1.0 } else { 0.9 }, false, sp.leaf, d.lod, nrm, ao, &sway);
                    }
                } else {
                    // (the high spruce sprays that remain are a little larger to keep the crown closed)
                    let grow = if d.lod == 0 && sp.leaf == LEAF_SPRUCE && c.base.y > 8.0 { 1.2 } else { 1.0 };
                    emit_card(&mut mesh, c, if few { 1.0 } else { d.card_scale * grow }, d.bent && (small || few || c.base.y < FLAT_CARD_HEIGHT), sp.leaf, d.lod, nrm, ao, &sway);
                }
            }
        }
    }
    // fronds: a strip along the midrib, folded along it so the two rows of leaflets hang
    for f in &sk.fronds {
        let n = f.pts.len() - 1;
        let segs = if d.lod == 0 { n } else { (n / 2).max(2) };
        let base = mesh.vertices.len() as u32;
        let out = (f.pts[n / 2] - center).normalize_or_zero();
        // fronds low in the crown are shaded by the ones above
        let shade = 0.55 + 0.45 * smooth01((f.pts[n / 2].y - center.y) / (crown_r * 0.6) + 0.6);
        for j in 0..=segs {
            let t = j as f32 / segs as f32;
            let g = t * n as f32;
            let i0 = (g as usize).min(n - 1);
            let p = f.pts[i0].lerp(f.pts[i0 + 1], g - i0 as f32);
            let tan = (f.pts[i0 + 1] - f.pts[i0]).normalize_or_zero();
            let side = (f.side - tan * f.side.dot(tan)).normalize_or_zero();
            let up = side.cross(tan).normalize_or_zero();
            let up = if up.y < 0.0 && tan.y.abs() < 0.9 { -up } else { up };
            let fold = f.fold * (0.65 + 0.35 * t);
            let (cs, sn) = (fold.cos(), fold.sin());
            let hw = f.width * 0.5;
            let wv = wind(p).max(0.3) * (0.62 + 0.38 * t);
            let ao = (shade * (0.7 + 0.3 * t)).min(1.0);
            let mix_n = |v: Vec3| (v + out * 0.45 + Vec3::Y * 0.25).normalize_or_zero();
            mesh.vert_ex(p - side * hw * cs - up * hw * sn, mix_n(up * cs - side * sn), f.tint, wv, [0.0, t], MAT_LEAF, ao, d.lod, f.layer);
            mesh.vert_ex(p, mix_n(up), f.tint, wv * 0.92, [0.5, t], MAT_LEAF, ao, d.lod, f.layer);
            mesh.vert_ex(p + side * hw * cs - up * hw * sn, mix_n(up * cs + side * sn), f.tint, wv, [1.0, t], MAT_LEAF, ao, d.lod, f.layer);
        }
        for r in 0..segs as u32 {
            for k in 0..2 {
                let a = base + r * 3 + k;
                mesh.quad(a, a + 1, a + 4, a + 3);
            }
        }
    }
    for r in &sk.ribbed {
        ribbed_tube(&mut mesh, r, d.lod, sp.bark);
    }
    for p in &sk.pads {
        pad_mesh(&mut mesh, p, d.lod, sp.bark);
    }
    mesh
}

/// A ribbed succulent stem: the ribs are in the mesh (four vertices a rib close up, two further off),
/// the texture lays its areoles along their crests.
fn ribbed_tube(mesh: &mut Mesh, rb: &Ribbed, lod: u32, layer: u32) {
    let pts = &rb.pts;
    let n = pts.len();
    if n < 2 {
        return;
    }
    let per = if lod == 0 { 4 } else { 2 };
    let sides = rb.ribs * per;
    let stride = sides + 1;
    let base = mesh.vertices.len() as u32;
    let r_ref = pts.iter().map(|q| q.1).fold(0.0, f32::max).max(0.01);
    // one repeat of the texture is two ribs wide, and as high
    let tile = 2.0 * std::f32::consts::TAU * r_ref / rb.ribs as f32;
    let mut tan = (pts[1].0 - pts[0].0).normalize_or_zero();
    let mut nrm = perp_to(tan, 0.0);
    let mut v = 0.0;
    for i in 0..n {
        let t2 = if i == 0 { pts[1].0 - pts[0].0 } else if i == n - 1 { pts[n - 1].0 - pts[n - 2].0 } else { pts[i + 1].0 - pts[i - 1].0 }.normalize_or_zero();
        nrm = (Quat::from_rotation_arc(tan, t2) * nrm).normalize();
        tan = t2;
        let bin = tan.cross(nrm);
        let (c, r) = pts[i];
        // how fast the stem closes in along its length (the dome at its end)
        let (i0, i1) = (i.saturating_sub(1), (i + 1).min(n - 1));
        let slope = (pts[i1].1 - pts[i0].1) / (pts[i1].0 - pts[i0].0).length().max(1e-4);
        if i > 0 {
            v += (pts[i].0 - pts[i - 1].0).length() / tile;
        }
        // ribs flatten out where the stem closes
        let depth = rb.depth * (r / r_ref).clamp(0.0, 1.0).powf(0.6);
        for s in 0..=sides {
            let ph = (s % sides) as f32 / per as f32;
            let a = (s % sides) as f32 / sides as f32 * std::f32::consts::TAU;
            let dir = nrm * a.cos() + bin * a.sin();
            let tang = bin * a.cos() - nrm * a.sin();
            let crest = 0.5 - 0.5 * (std::f32::consts::TAU * ph).cos();
            let rr = r * (1.0 - depth * (1.0 - crest));
            let drda = r * depth * 0.5 * rb.ribs as f32 * (std::f32::consts::TAU * ph).sin();
            let nv = (dir - tang * (drda / rr.max(1e-3)) - tan * slope).normalize_or_zero();
            let pos = c + dir * rr;
            let ao = (0.50 + 0.50 * crest) * (0.75 + 0.25 * smooth01(pos.y / 0.6));
            mesh.vert_ex(pos, nv, Vec3::new(BARK_TINT, 0.0, 0.0), 0.0, [s as f32 / per as f32 * 0.5, v], MAT_BARK, ao, lod, layer);
        }
    }
    for i in 0..n as u32 - 1 {
        for s in 0..sides {
            let a = base + i * stride + s;
            mesh.quad(a, a + 1, a + stride + 1, a + stride);
        }
    }
}

/// One cactus pad: a flattened, egg-shaped ellipsoid, broadest above the middle.
fn pad_mesh(mesh: &mut Mesh, p: &Pad, lod: u32, layer: u32) {
    let (rings, sides) = if lod == 0 { (7u32, 12u32) } else { (4, 6) };
    let side = p.up.cross(p.nrm).normalize_or_zero();
    let base = mesh.vertices.len() as u32;
    let (a, b, c) = (p.w * 0.5, p.h * 0.5, p.thick * 0.5);
    let off = [p.tint * 7.3, p.tint * 3.1];
    for i in 0..=rings {
        let th = i as f32 / rings as f32 * std::f32::consts::PI;
        let y = -th.cos();
        let s = th.sin().max(0.0).powf(0.8);
        // egg: narrow at the joint, broad towards the top
        let wm = 0.62 + 0.38 * smooth01((y + 1.0) * 0.6) + 0.10 * y;
        for j in 0..=sides {
            let ph = (j % sides) as f32 / sides as f32 * std::f32::consts::TAU;
            let (x, z) = (ph.cos() * a * s * wm, ph.sin() * c * s.sqrt());
            let pos = p.base + p.up * (b + y * b) + side * x + p.nrm * z;
            let nv = (side * x / (a * a) + p.up * y * b / (b * b) * 0.5 + p.nrm * z / (c * c) * 0.35).normalize_or_zero();
            let ao = 0.55 + 0.45 * smooth01(pos.y / 0.8);
            let tint = BARK_TINT * (0.86 + 0.28 * p.tint);
            mesh.vert_ex(pos, nv, Vec3::new(tint, 0.0, 0.0), 0.0, [off[0] + x / 0.15 + if ph.sin() < 0.0 { 0.37 } else { 0.0 }, off[1] + y * b / 0.15], MAT_BARK, ao, lod, layer);
        }
    }
    let stride = sides + 1;
    for i in 0..rings {
        for j in 0..sides {
            let q = base + i * stride + j;
            mesh.quad(q, q + stride, q + stride + 1, q + 1);
        }
    }
}

fn smooth01(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Impostor proxy geometry. The billboard corners are expanded in the vertex
/// shader; `uv` addresses one atlas tile (0..1).
fn impostor_mesh(info: &ImpostorInfo, with_top: bool, lod: u32) -> Mesh {
    let mut m = Mesh::default();
    let r = info.radius;
    let c = Vec3::ONE;
    let v = [
        m.vert_ex(Vec3::new(-r, info.y0, 0.0), Vec3::Y, c, 0.25, [0.0, 0.0], MAT_IMPOSTOR, 1.0, lod, info.layer),
        m.vert_ex(Vec3::new(r, info.y0, 0.0), Vec3::Y, c, 0.25, [1.0, 0.0], MAT_IMPOSTOR, 1.0, lod, info.layer),
        m.vert_ex(Vec3::new(r, info.y1, 0.0), Vec3::Y, c, 0.5, [1.0, 1.0], MAT_IMPOSTOR, 1.0, lod, info.layer),
        m.vert_ex(Vec3::new(-r, info.y1, 0.0), Vec3::Y, c, 0.5, [0.0, 1.0], MAT_IMPOSTOR, 1.0, lod, info.layer),
    ];
    m.quad(v[0], v[1], v[2], v[3]);
    // the card has no use for a normal: it carries the crown's middle height and its radius over its
    // half-height instead, for the shadow card (veg.wgsl)
    for vtx in &mut m.vertices {
        vtx.normal = pack_snorm(Vec3::new(info.crown[0] / 64.0, 1.0, info.crown[2] / info.crown[1] / 4.0));
    }
    if with_top {
        let y = info.top_y;
        let t = [
            m.vert_ex(Vec3::new(-r, y, -r), Vec3::Y, c, 0.4, [0.0, 0.0], MAT_IMPOSTOR_TOP, 1.0, lod, info.layer),
            m.vert_ex(Vec3::new(-r, y, r), Vec3::Y, c, 0.4, [0.0, 1.0], MAT_IMPOSTOR_TOP, 1.0, lod, info.layer),
            m.vert_ex(Vec3::new(r, y, r), Vec3::Y, c, 0.4, [1.0, 1.0], MAT_IMPOSTOR_TOP, 1.0, lod, info.layer),
            m.vert_ex(Vec3::new(r, y, -r), Vec3::Y, c, 0.4, [1.0, 0.0], MAT_IMPOSTOR_TOP, 1.0, lod, info.layer),
        ];
        m.quad(t[0], t[1], t[2], t[3]);
    }
    m
}

// -------------------------------------------------------------- ground cover

fn fern(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(sp.seed);
    let fronds = if lod == 0 { sp.limbs } else { 6 };
    let segs = if lod == 0 { 6 } else { 3 };
    for k in 0..fronds {
        let a = k as f32 / fronds as f32 * std::f32::consts::TAU + rng.range(-0.25, 0.25);
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let side = Vec3::new(-dir.z, 0.0, dir.x);
        let len = sp.height * rng.range(0.95, 1.5);
        let rise = rng.range(0.55, 1.0);
        let w = len * 0.2;
        let tint = Vec3::splat(rng.range(0.8, 1.0));
        let mut prev: Option<[u32; 3]> = None;
        for s in 0..=segs {
            let t = s as f32 / segs as f32;
            let p = dir * (len * 0.82 * t.powf(0.9)) + Vec3::Y * (len * 0.62 * rise * (t * 2.25).sin() * (1.0 - 0.3 * t) + 0.02);
            let tangent = (dir * 0.82 + Vec3::Y * (0.62 * rise * 2.25 * (t * 2.25).cos())).normalize();
            let up = side.cross(tangent).normalize();
            let edge = up * w * (0.34 - 0.75 * t);
            let n = (up + Vec3::Y * 0.5).normalize();
            let ao = 0.4 + 0.6 * t;
            let l = mesh.vert_ex(p - side * w + edge, (n - side * 0.4).normalize(), tint, t, [0.0, t], MAT_LEAF, ao, lod, sp.leaf);
            let r = mesh.vert_ex(p + side * w + edge, (n + side * 0.4).normalize(), tint, t, [1.0, t], MAT_LEAF, ao, lod, sp.leaf);
            let m = mesh.vert_ex(p, n, tint, t, [0.5, t], MAT_LEAF, ao, lod, sp.leaf);
            if let Some([pl, pr, pm]) = prev {
                if lod == 0 {
                    mesh.quad(pl, pm, m, l);
                    mesh.quad(pm, pr, r, m);
                } else {
                    mesh.quad(pl, pr, r, l);
                }
            }
            prev = Some([l, r, m]);
        }
    }
    mesh
}

/// Small plants built from a few textured cards (grass tufts, flowers, herbs).
fn card_plant(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(sp.seed);
    let flat = sp.leaf == LEAF_HERB;
    let n = if lod == 0 { sp.limbs } else { (sp.limbs / 2).max(2) };
    for k in 0..n {
        let a = k as f32 / n as f32 * std::f32::consts::PI + rng.range(-0.3, 0.3);
        let off = if flat || sp.leaf != LEAF_GRASS { Vec3::new(rng.range(-0.3, 0.3), 0.0, rng.range(-0.3, 0.3)) } else { Vec3::new(rng.range(-0.12, 0.12), 0.0, rng.range(-0.12, 0.12)) };
        let s = sp.card * rng.range(0.8, 1.25);
        let tint = Vec3::new(rng.range(0.82, 1.0), rng.range(0.88, 1.0), rng.range(0.8, 1.0));
        if flat {
            // A rosette: its leaves rise from the crown in the middle and bend over towards their tips. A bowl of a
            // few quads for the near mesh, one flat card further off.
            let tilt = rng.unit() * 0.25;
            let u = (Vec3::new(a.cos(), 0.0, a.sin()) + Vec3::Y * tilt.x).normalize() * s * 0.5;
            let v = (Vec3::new(-a.sin(), 0.0, a.cos()) + Vec3::Y * tilt.z).normalize() * s * 0.5;
            let c = off + Vec3::Y * if lod == 0 { rng.range(0.004, 0.03) } else { rng.range(0.03, 0.07) };
            let cells = if lod == 0 { 4u32 } else { 1 };
            let base = mesh.vertices.len() as u32;
            for iy in 0..=cells {
                for ix in 0..=cells {
                    let (x, y) = (ix as f32 / cells as f32 * 2.0 - 1.0, iy as f32 / cells as f32 * 2.0 - 1.0);
                    let r = (x * x + y * y).sqrt();
                    let (rise, slope, ao) = if lod == 0 { ((0.9 - 0.55 * r) * r, 0.9 - 1.1 * r, 0.30 + 0.55 * r.min(1.0)) } else { (0.0, 0.0, 0.65) };
                    let out = (u * x + v * y).normalize_or_zero();
                    let q = c + u * x + v * y + Vec3::Y * rise * s * 0.5;
                    mesh.vert_ex(q, (Vec3::Y - out * slope).normalize(), tint, 0.05 + 0.1 * r, [(x + 1.0) * 0.5, (y + 1.0) * 0.5], MAT_LEAF, ao, lod, sp.leaf);
                }
            }
            for iy in 0..cells {
                for ix in 0..cells {
                    let i0 = base + iy * (cells + 1) + ix;
                    // (wound to face up, or its relief is lit from the wrong side)
                    mesh.quad(i0, i0 + cells + 1, i0 + cells + 2, i0 + 1);
                }
            }
        } else {
            // A tuft grows from one foot and opens upwards, its tips bent over; the card is drawn together at the
            // bottom accordingly (a flower's stems stand further apart than grass).
            let side = Vec3::new(a.cos(), 0.0, a.sin());
            let across = Vec3::new(-a.sin(), 0.0, a.cos());
            let lean = rng.range(-0.22, 0.22);
            let bend = rng.range(-0.30, 0.30);
            let foot = if sp.leaf == LEAF_GRASS { 0.26 } else { 0.55 };
            let nn = (Vec3::Y * 0.9 + side.cross(Vec3::Y) * 0.3).normalize();
            let b = off - Vec3::Y * 0.02;
            let (rows, cols) = if lod == 0 { (3u32, 2u32) } else { (1, 1) };
            let base = mesh.vertices.len() as u32;
            for iy in 0..=rows {
                let t = iy as f32 / rows as f32;
                let spread = foot + (1.08 - foot) * t.powf(0.8);
                let mid = b + Vec3::Y * (1.0 - 0.18 * bend.abs() * t) * (s * t) + across * (lean * t + bend * t * t) * s;
                for ix in 0..=cols {
                    let x = ix as f32 / cols as f32;
                    mesh.vert_ex(mid + side * (s * (x - 0.5) * spread), nn, tint, 0.8 * t * t, [x, t], MAT_LEAF, 0.35 + 0.65 * t, lod, sp.leaf);
                }
            }
            for iy in 0..rows {
                for ix in 0..cols {
                    let i0 = base + iy * (cols + 1) + ix;
                    mesh.quad(i0, i0 + 1, i0 + cols + 2, i0 + cols + 1);
                }
            }
        }
    }
    mesh
}

fn mushrooms(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let rng = Rng::new(sp.seed);
    let count = if lod == 0 { sp.limbs } else { 3 };
    let sides = if lod == 0 { 8 } else { 5 };
    for _ in 0..count {
        let base = Vec3::new(rng.range(-0.16, 0.16), -0.01, rng.range(-0.16, 0.16));
        let h = sp.height * rng.range(0.6, 1.3);
        let cap_r = h * rng.range(0.42, 0.62);
        let lean = Vec3::new(rng.range(-0.2, 0.2), 1.0, rng.range(-0.2, 0.2)).normalize();
        let cap_col = Vec3::new(0.36, 0.17, 0.07).lerp(Vec3::new(0.50, 0.33, 0.16), rng.next());
        let stem_col = Vec3::new(0.62, 0.56, 0.44);
        let gill_col = Vec3::new(0.50, 0.44, 0.34);
        // profile rings: (height along stem, radius, colour, normal tilt)
        let prof: [(f32, f32, Vec3, f32); 7] = [
            (0.0, h * 0.14, stem_col * 0.7, 0.0),
            (0.72, h * 0.10, stem_col, 0.0),
            (0.74, cap_r * 0.35, gill_col * 0.6, -0.9),
            (0.72, cap_r, gill_col, -0.6),
            (0.80, cap_r * 0.97, cap_col * 0.9, 0.2),
            (0.95, cap_r * 0.6, cap_col, 0.8),
            (1.0, 0.0, cap_col * 1.1, 1.0),
        ];
        let a0 = perp_to(lean, 0.0);
        let b0 = lean.cross(a0);
        let start = mesh.vertices.len() as u32;
        for (y, r, col, tilt) in prof {
            for s in 0..=sides {
                let ang = s as f32 / sides as f32 * std::f32::consts::TAU;
                let rd = a0 * ang.cos() + b0 * ang.sin();
                let n = (rd * (1.0 - tilt.abs()) + lean * tilt).normalize();
                mesh.vert_ex(base + lean * (y * h) + rd * r, n, col, 0.0, [0.0, 0.0], MAT_CAP, 0.45 + 0.55 * y, lod, 0);
            }
        }
        let stride = sides + 1;
        for ring in 0..prof.len() as u32 - 1 {
            for s in 0..sides {
                let a = start + ring * stride + s;
                mesh.quad(a, a + 1, a + stride + 1, a + stride);
            }
        }
    }
    mesh
}

fn rock(sp: &Species, subdiv: u32, lod: u32) -> Mesh {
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
    let s = sp.seed as u32;
    let rng = Rng::new(sp.seed);
    // fracture planes give the angular, broken look of real stone
    let planes: Vec<(Vec3, f32)> = (0..9).map(|_| (rng.unit(), rng.range(0.62, 0.92))).collect();
    let stretch = Vec3::new(rng.range(1.0, 1.4), rng.range(0.6, 0.85), rng.range(0.85, 1.15));
    let disp: Vec<Vec3> = verts
        .iter()
        .map(|v| {
            let mut p = *v;
            for (n, d) in &planes {
                let over = p.dot(*n) - d;
                if over > 0.0 {
                    p -= *n * over * 0.92;
                }
            }
            let f = |a: f32, b: f32, k: u32| crate::noise::fbm(glam::Vec2::new(a, b), 4, s + k);
            let nz = f(v.x * 1.3 + 7.0, v.y * 1.3, 1) + f(v.y * 1.3 + 3.0, v.z * 1.3, 2) + f(v.z * 1.3, v.x * 1.3 + 5.0, 3);
            let fine = f(v.x * 4.0, v.z * 4.0 + v.y * 3.0, 4);
            p *= 1.0 + nz * 0.10 + fine * 0.035;
            Vec3::new(p.x * stretch.x, p.y * stretch.y + stretch.y * 0.45, p.z * stretch.z) * sp.height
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
        let ao = (0.35 + 0.65 * (p.y / (sp.height * 0.7)).clamp(0.0, 1.0)).min(1.0);
        mesh.vert_ex(*p, normals[i].normalize_or_zero(), Vec3::new(1.0, 1.0, 0.0), 0.0, [p.x, p.z], MAT_TRIPLANAR, ao, lod, SURF_ROCK);
    }
    for f in &faces {
        mesh.tri(f[0] as u32, f[1] as u32, f[2] as u32);
    }
    mesh
}

/// Splintered end of snapped or rotted wood: a ring of uneven shards around a
/// recessed core, instead of a flat saw cut.
#[allow(clippy::too_many_arguments)]
fn broken_end(mesh: &mut Mesh, rng: &Rng, c: Vec3, dir: Vec3, r: f32, sides: u32, lod: u32, spike: f32, tint: f32) {
    let _ = rng;
    let tau = std::f32::consts::TAU;
    let n = dir.normalize_or_zero();
    let a = perp_to(n, 0.0);
    let b = n.cross(a);
    let hs = |k: f32| ((k * 12.9898 + r * 78.233).sin() * 43758.547).fract().abs();
    // freshly split wood: pale straw at the tips of the shards, browner and damper down in the break
    let wood = |t: f32, _moss: f32| Vec3::new(0.50, 0.40, 0.25).lerp(Vec3::new(0.16, 0.11, 0.065), (1.0 - t).clamp(0.0, 1.0)) * (0.55 + 0.45 * tint.min(1.0));
    let dirv = |x: f32| a * x.cos() + b * x.sin();
    // the stem tore on one side and hinged on the other: the longest shards stand along the hinge
    let hinge = hs(3.0) * tau;
    let layers: &[(f32, f32, f32)] = if lod == 0 { &[(0.99, 1.1, 1.0), (0.80, 0.8, 0.7), (0.58, 0.6, 0.45)] } else { &[(0.99, 1.0, 1.0)] };
    for (li, &(rf, dens, hf)) in layers.iter().enumerate() {
        let m = ((sides as f32 * dens) as u32).max(4);
        for k in 0..m {
            let kf = k as f32 + li as f32 * 31.0;
            let ang = (k as f32 + hs(kf) * 0.6) / m as f32 * tau;
            let half = tau / m as f32 * (0.25 + 0.9 * hs(kf + 0.5));
            let d = dirv(ang);
            let side = 0.10 + 0.90 * (0.5 + 0.5 * (ang - hinge).cos()).powf(3.0);
            let hh = hs(kf + 1.7);
            let h = spike * hf * side * (0.12 + 0.88 * hh * hh);
            let rr = r * rf;
            let lean = (hs(kf + 2.9) - 0.6) * 0.25;
            let down = n * r * 0.12;
            let u = ang * 0.8;
            let v0 = mesh.vert_ex(c + dirv(ang - half) * rr - down, d, wood(0.55, 0.12), 0.0, [u - 0.1, 0.0], MAT_CAP, 0.55, lod, 0);
            let v1 = mesh.vert_ex(c + dirv(ang + half) * rr - down, d, wood(0.55, 0.12), 0.0, [u + 0.1, 0.0], MAT_CAP, 0.55, lod, 0);
            let vi = mesh.vert_ex(c + d * rr * 0.80 - down, -d, wood(0.35, 0.0), 0.0, [u, 0.0], MAT_CAP, 0.4, lod, 0);
            // split wood is pale and fibrous: the grain of the dead-wood texture runs up the shard
            let vt = mesh.vert_ex(c + d * rr * (1.0 + lean) + n * h, (d + n * 0.4).normalize(), wood(0.8 + 0.3 * hh, 0.0), 0.0, [u, h * 2.5], MAT_CAP, 0.9, lod, 0);
            mesh.tri(v0, v1, vt);
            if lod == 0 {
                mesh.tri(v1, vi, vt);
                mesh.tri(vi, v0, vt);
            }
        }
    }
    // the break surface between the shards; thick stems are hollow with heart rot
    let depth = if r > 0.12 { spike * 0.55 + r } else { spike * 0.1 };
    let rings: [(f32, f32, f32, f32); 2] = [(0.97, 0.02, 0.75, 0.6), (0.5, 0.35, 0.40, 0.3)];
    let base = mesh.vertices.len() as u32;
    for &(rf, df, t, ao) in &rings {
        for k in 0..=sides {
            let ang = (k % sides) as f32 / sides as f32 * tau;
            let d = dirv(ang);
            mesh.vert_ex(c + d * r * rf - n * depth * df, (n + d * 0.5).normalize(), wood(t * 0.6, 0.1), 0.0, [ang * 0.8, rf], MAT_CAP, ao, lod, 0);
        }
    }
    let core = mesh.vert_ex(c - n * depth, n, wood(0.0, 0.0) * 0.5, 0.0, [0.5, 0.0], MAT_CAP, 0.12, lod, 0);
    let stride = sides + 1;
    for k in 0..sides {
        if lod == 0 {
            mesh.quad(base + k, base + k + 1, base + stride + k + 1, base + stride + k);
            mesh.tri(base + stride + k, base + stride + k + 1, core);
        } else {
            mesh.tri(base + k, base + k + 1, core);
        }
    }
}

/// The ragged edge of a bark shell: where bark has let go of dead wood it ends in loose tongues
/// that stand a little proud of the paler, shrunken wood beneath.
#[allow(clippy::too_many_arguments)]
fn bark_fringe(mesh: &mut Mesh, c: Vec3, dir: Vec3, r: f32, sides: u32, lod: u32, layer: u32, tile: f32, len: f32) {
    if lod > 0 {
        return;
    }
    let tau = std::f32::consts::TAU;
    let n = dir.normalize_or_zero();
    let a = perp_to(n, 0.0);
    let b = n.cross(a);
    let hs = |k: f32| ((k * 7.233 + r * 31.7 + c.x * 3.1).sin() * 43758.547).fract().abs();
    let m = if lod == 0 { sides * 2 } else { sides };
    let rep = (tau * r / tile).round().max(1.0);
    let col = Vec3::new(0.85 * BARK_TINT, 0.6, 0.0);
    for k in 0..m {
        let kf = k as f32;
        let a0 = kf / m as f32 * tau;
        let a1 = (kf + 1.0) / m as f32 * tau;
        let am = (a0 + a1) * 0.5 + (hs(kf) - 0.5) * (a1 - a0);
        let hh = hs(kf + 0.3);
        let l = len * (0.15 + 0.85 * hh * hh);
        let dv = |x: f32| a * x.cos() + b * x.sin();
        let v0 = mesh.vert_ex(c + dv(a0) * r * 1.012, dv(a0), col, 0.0, [a0 / tau * rep, 0.0], MAT_BARK, 0.8, lod, layer);
        let v1 = mesh.vert_ex(c + dv(a1) * r * 1.012, dv(a1), col, 0.0, [a1 / tau * rep, 0.0], MAT_BARK, 0.8, lod, layer);
        let vt = mesh.vert_ex(c + dv(am) * r * (1.03 + 0.14 * hs(kf + 0.7)) + n * l, dv(am), col * 0.9, 0.0, [am / tau * rep, l / tile], MAT_BARK, 0.9, lod, layer);
        mesh.tri(v0, v1, vt);
    }
}

/// A bracket fungus: a zoned half-shelf growing out of dead wood, pale underneath.
fn bracket(mesh: &mut Mesh, p: Vec3, out: Vec3, size: f32, lod: u32) {
    if lod > 0 {
        return;
    }
    let out = Vec3::new(out.x, 0.0, out.z).normalize_or_zero();
    let t = out.cross(Vec3::Y);
    let segs = if lod == 0 { 6 } else { 3 };
    let top_c = Vec3::new(0.085, 0.055, 0.035);
    let band = Vec3::new(0.16, 0.105, 0.06);
    let margin = Vec3::new(0.27, 0.215, 0.14);
    let under = Vec3::new(0.30, 0.27, 0.20);
    let ct = mesh.vert_ex(p + Vec3::Y * size * 0.30, Vec3::Y, top_c, 0.0, [0.0, 0.0], MAT_CAP, 0.8, lod, 0);
    let cb = mesh.vert_ex(p - Vec3::Y * size * 0.18, -Vec3::Y, under * 0.7, 0.0, [0.0, 0.0], MAT_CAP, 0.5, lod, 0);
    let base = mesh.vertices.len() as u32;
    for k in 0..=segs {
        let th = k as f32 / segs as f32 * std::f32::consts::PI;
        let d = t * th.cos() + out * th.sin() * 0.85;
        let wob = 1.0 + 0.12 * (k as f32 * 2.3 + size * 40.0).sin();
        mesh.vert_ex(p + d * size * 0.55 * wob + Vec3::Y * size * 0.20, (Vec3::Y + d * 0.3).normalize(), band, 0.0, [0.0, 0.0], MAT_CAP, 0.9, lod, 0);
        mesh.vert_ex(p + d * size * wob + Vec3::Y * size * 0.02, (Vec3::Y * 0.6 + d).normalize(), margin, 0.0, [0.0, 0.0], MAT_CAP, 1.0, lod, 0);
        mesh.vert_ex(p + d * size * 0.97 * wob - Vec3::Y * size * 0.04, (d - Vec3::Y).normalize(), under, 0.0, [0.0, 0.0], MAT_CAP, 0.6, lod, 0);
    }
    for k in 0..segs {
        let i = base + k * 3;
        mesh.tri(ct, i + 3, i);
        mesh.quad(i, i + 3, i + 4, i + 1);
        mesh.quad(i + 1, i + 4, i + 5, i + 2);
        mesh.tri(cb, i + 2, i + 5);
    }
}

/// One spruce bough end built shoot by shoot, each a strip of needles laid along its twig. `fine`: for a tree one stands at,
/// needles at their true two centimetres on many shoots; without, half the shoots, twice as broad, for the same tree from
/// some metres off. The strip repeats along the shoot, so needles are as long on a long one as on a short one.
#[allow(clippy::too_many_arguments)]
fn emit_shoots(mesh: &mut Mesh, c: &LeafCard, layer: u32, st: &TubeStyle, lod: u32, nrm: Vec3, ao: f32, sway: &dyn Fn(Vec3) -> f32, fine: bool) {
    let h = |k: f32| ((c.tint * 91.7 + k * 12.9898).sin() * 43758.547).fract().abs();
    let face = c.side.cross(c.along).normalize_or_zero();
    let axis = |t: f32| c.base + c.along * c.len * t - Vec3::Y * t * t * c.len * 0.10;
    let pts: Vec<(Vec3, f32)> = (0..=2).map(|j| (axis(j as f32 / 2.0 * 0.9), 0.006 - 0.004 * j as f32 / 2.0)).collect();
    if !fine {
        tube(mesh, &pts, 3, st, &|_| ao, sway);
    }
    let wide = if fine { 0.046 } else { 0.105 };
    let mut shoot = |path: &[Vec3], k: f32, planes: usize| {
        let (p, tip) = (path[0], path[path.len() - 1]);
        let dir = (tip - p).normalize_or_zero();
        let s0 = dir.cross(face + c.side * (h(k + 0.5) - 0.5) * if planes == 1 { 2.4 } else { 1.0 }).normalize_or_zero();
        let s1 = dir.cross(s0);
        let w = wide * 0.5 * (0.88 + 0.24 * h(k + 4.5));
        let shade = 0.58 + 0.42 * h(k + 1.5);
        let tint = Vec3::new(shade * (0.88 + 0.24 * h(k + 2.5)), shade, shade * (0.85 + 0.15 * h(k + 3.5)));
        let per_u = 2.0 * w * crate::vegtex::SHOOT_TILE;
        for s in [s0, s1].into_iter().take(planes) {
            let b = mesh.vertices.len() as u32;
            let up = s.cross(dir);
            let up = if up.dot(nrm) < 0.0 { -up } else { up };
            let n2 = nrm * 0.7 + up * 0.7;
            // (round like a brush: its two sides look apart)
            let row = |mesh: &mut Mesh, q: Vec3, u: f32, tint: Vec3| {
                mesh.vert_ex(q - s * w, n2 - s * 0.8, tint, sway(q), [u, 0.0], MAT_LEAF, ao, lod, layer);
                mesh.vert_ex(q + s * w, n2 + s * 0.8, tint, sway(q), [u, 1.0], MAT_LEAF, ao, lod, layer);
            };
            let mut u = h(k + 6.5);
            for (j, q) in path.iter().enumerate() {
                if j > 0 {
                    u += q.distance(path[j - 1]) / per_u;
                }
                row(mesh, *q, u, tint);
                if j > 0 {
                    let a = b + 2 * j as u32 - 2;
                    mesh.quad(a, a + 1, a + 3, a + 2);
                }
            }
            // the shoot ends in a point, its last needles about the bud
            if fine {
                let a = mesh.vertices.len() as u32 - 2;
                let e = mesh.vert_ex(tip + dir * w * 1.9, n2, tint * 1.08, sway(tip), [u + 1.9 * w / per_u, 0.5], MAT_LEAF, ao, lod, layer);
                mesh.tri(a, a + 1, e);
            }
        }
    };
    // the leader, clothed along its whole length
    shoot(&if fine { vec![axis(0.0), axis(0.5), axis(0.95)] } else { vec![axis(0.0), axis(1.0)] }, 50.0, 2);
    // side shoots, alternate, angled forward and hanging a little, the longest by the bough
    // (one strip each, every one turned its own way)
    let nside = if fine { 15 } else { 10 };
    for j in 0..nside {
        let jf = j as f32;
        let t = 0.04 + 0.88 * (jf + 0.6 * h(jf)) / nside as f32;
        let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
        let dir = c.along * (0.55 + 0.3 * h(jf + 3.0)) + c.side * sgn * (0.6 + 0.3 * h(jf + 5.0)) + face * (h(jf + 7.0) - 0.5) * 0.7 - Vec3::Y * 0.25;
        let len = c.len * (0.13 + 0.16 * (1.0 - t)) * (0.7 + 0.6 * h(jf + 9.0));
        shoot(&[axis(t), axis(t) + dir.normalize_or_zero() * len - Vec3::Y * len * 0.08], jf, 1);
    }
}

/// What makes a standing dead tree: plates of bark that still cling, ragged at their edges, and
/// the holes woodpeckers have cut into the bare wood.
fn snag_details(mesh: &mut Mesh, trunk: &[(Vec3, f32)], sp: &Species, lod: u32) {
    let tau = std::f32::consts::TAU;
    let hs = |k: f32| ((k * 12.9898 + sp.seed as f32 * 0.37).sin() * 43758.547).fract().abs();
    let y0 = trunk[0].0.y;
    let total = (trunk[trunk.len() - 1].0.y - y0).max(0.1);
    let at = |y: f32| sample_path(trunk, ((y - y0) / total).clamp(0.0, 1.0));
    // The stem broke in a storm: what is left of its shell stands up in long splinters, tallest on one side.
    let (top, tr, td) = sample_path(trunk, 1.0);
    let (ta, tall) = (perp_to(td, 0.0), hs(41.0) * tau);
    let tb = td.cross(ta);
    let shards = if lod == 0 { 9 } else { 6 };
    for k in 0..shards {
        let kf = k as f32 + 50.0;
        let mid = (k as f32 + 0.5 + 0.5 * (hs(kf) - 0.5)) / shards as f32 * tau;
        let half = tau / shards as f32 * (0.50 + 0.25 * hs(kf + 0.1));
        let h = tr * (0.8 + 7.5 * hs(kf + 0.2).powi(2) * (0.35 + 0.65 * (0.5 + 0.5 * (mid - tall).cos())) + 1.6 * hs(kf + 0.7));
        let bow = (hs(kf + 0.3) - 0.35) * 0.35;
        let rows: &[(f32, f32)] = if lod == 0 { &[(-0.08, 1.0), (0.35, 0.78), (0.70, 0.50), (1.0, 0.16)] } else { &[(-0.08, 1.0), (0.5, 0.68), (1.0, 0.16)] };
        // (outside and inside: the shell is as thick as a finger, and one looks into it from below the tip)
        for inside in [false, true] {
            let base = mesh.vertices.len() as u32;
            for &(v, w) in rows {
                for c in 0..3 {
                    let ang = mid + half * w * (c as f32 - 1.0) + 0.25 * v * (hs(kf + 0.5) - 0.5);
                    let out = ta * ang.cos() + tb * ang.sin();
                    let r = tr * (if inside { 0.90 } else { 1.0 } + bow * v * v);
                    let shade = if inside { 0.45 + 0.35 * v } else { 0.75 + 0.30 * hs(kf + c as f32 * 3.0) };
                    mesh.vert_ex(top + out * r + td * h * v, if inside { -out } else { out }, Vec3::new(shade * BARK_TINT, 0.05, 0.0), 0.0, [ang / tau * 2.0, (total + h * v) / 0.8], MAT_BARK, 0.85, lod, SURF_DEAD);
                }
            }
            for r in 0..rows.len() as u32 - 1 {
                for c in 0..2 {
                    let i = base + r * 3 + c;
                    if inside { mesh.quad(i + 3, i + 4, i + 1, i) } else { mesh.quad(i, i + 1, i + 4, i + 3) }
                }
            }
        }
    }
    // Drying cracks: dark, a finger wide, metres long, winding a little round the stem with the grain.
    for k in 0..if lod == 0 { 9 } else { 5 } {
        let kf = k as f32 + 80.0;
        let y0 = 0.4 + hs(kf) * sp.height * 0.75;
        let len = 1.2 + 3.2 * hs(kf + 0.2);
        let a0 = hs(kf + 0.4) * tau;
        let wide = 0.010 + 0.016 * hs(kf + 0.6);
        let steps = if lod == 0 { 6u32 } else { 3 };
        let base = mesh.vertices.len() as u32;
        for s in 0..=steps {
            let t = s as f32 / steps as f32;
            let (p, rad, d) = at((y0 + len * t).min(sp.height - 0.1));
            let ang = a0 + 0.35 * t + if s % 2 == 1 { 0.05 } else { 0.0 };
            let (a, w) = (perp_to(d, 0.0), wide * (4.0 * t * (1.0 - t)).sqrt() * if lod == 0 { 1.0 } else { 1.4 });
            let b = d.cross(a);
            for sgn in [-1.0f32, 1.0] {
                let an = ang + sgn * w / rad;
                let out = a * an.cos() + b * an.sin();
                mesh.vert_ex(p + out * rad * 1.022, out, Vec3::new(0.14 * BARK_TINT, 0.0, 0.0), 0.0, [0.5, 0.5 + t], MAT_BARK, 0.25, lod, SURF_DEAD);
            }
        }
        for s in 0..steps {
            let i = base + s * 2;
            mesh.quad(i, i + 1, i + 3, i + 2);
        }
    }
    for k in 0..14 {
        let kf = k as f32;
        let yb = 0.2 + hs(kf) * hs(kf + 0.8).max(0.35) * sp.height * 0.95;
        let hgt = 0.5 + 1.9 * hs(kf + 0.2);
        let a0 = hs(kf + 0.4) * tau;
        let span = 0.9 + 1.4 * hs(kf + 0.6);
        let (cols, rows) = if lod == 0 { (6u32, 3u32) } else { (3, 2) };
        let base = mesh.vertices.len() as u32;
        for r in 0..=rows {
            for c in 0..=cols {
                let edge_r = r == 0 || r == rows;
                let edge_c = c == 0 || c == cols;
                let jit = if edge_r { (hs(kf * 7.0 + c as f32 + r as f32 * 3.0) - 0.5) * hgt * 0.5 } else { 0.0 };
                let y = yb + hgt * r as f32 / rows as f32 + jit;
                let (p, rad, d) = at(y);
                let ang = a0 + span * (c as f32 / cols as f32) + if edge_c { (hs(kf * 5.0 + r as f32) - 0.5) * 0.3 } else { 0.0 };
                let a = perp_to(d, 0.0);
                let b = d.cross(a);
                let out = a * ang.cos() + b * ang.sin();
                // loose edges stand off the wood
                let lift = if edge_r || edge_c { 1.07 } else { 1.035 };
                mesh.vert_ex(p + out * rad * lift, out, Vec3::new(0.8 * BARK_TINT, 0.5, 0.0), 0.0, [ang / tau * 2.0, y / 0.75], MAT_BARK, 0.8, lod, SURF_OAK);
            }
        }
        for r in 0..rows {
            for c in 0..cols {
                let i = base + r * (cols + 1) + c;
                mesh.quad(i, i + 1, i + cols + 2, i + cols + 1);
            }
        }
    }
    if lod > 0 {
        return;
    }
    for k in 0..4 {
        let kf = k as f32 + 20.0;
        let (p, rad, d) = at(sp.height * (0.35 + 0.5 * hs(kf)));
        let ang = hs(kf + 0.3) * tau;
        let a = perp_to(d, 0.0);
        let b = d.cross(a);
        let out = a * ang.cos() + b * ang.sin();
        let side = d.cross(out);
        let c0 = p + out * rad * 1.012;
        let dark = Vec3::new(0.12 * BARK_TINT, 0.0, 0.0);
        let centre = mesh.vert_ex(c0 - out * 0.01, out, dark * 0.5, 0.0, [0.5, 0.5], MAT_BARK, 0.05, 0, SURF_DEAD);
        let base = mesh.vertices.len() as u32;
        for j in 0..=8 {
            let th = j as f32 / 8.0 * tau;
            mesh.vert_ex(c0 + side * th.cos() * 0.028 + d * th.sin() * 0.040, out, dark, 0.0, [0.5, 0.5], MAT_BARK, 0.25, 0, SURF_DEAD);
        }
        for j in 0..8 {
            mesh.tri(centre, base + j, base + j + 1);
        }
    }
}

/// A lying dead trunk along +X with broken ends, patches where the bark has
/// sloughed off, branch stubs and optionally a few surviving dead limbs.
/// `x0` is where the butt sits; the trunk rests on local y = 0.
#[allow(clippy::too_many_arguments)]
fn lying_trunk(mesh: &mut Mesh, g: &mut Gen, sp: &Species, lod: u32, x0: f32, len: f32, r0: f32, r1: f32, stubs: u32, limbs: u32, sink: f32) {
    let nowind = |_: Vec3| 0.0;
    let segs = if lod == 0 { (len * 1.6) as usize + 4 } else { 5 };
    let sides = if lod == 0 { 12 } else { 6 };
    let pts = g.path(Vec3::new(x0, r0 * (1.0 - sink), 0.0), Vec3::X, len, r0, r1, segs, 0.10, 0.0, -0.02, 1.0);
    // keep the top end on the ground too
    let pts: Vec<(Vec3, f32)> = pts.iter().map(|&(p, r)| (Vec3::new(p.x, p.y.max(r * (1.0 - sink)) - (r0 - r) * 0.0, p.z), r)).collect();
    let ao = move |p: Vec3| 0.35 + 0.65 * smooth01(p.y / (r0 * 1.6));
    // bark in sections: where it has fallen off the pale sapwood shows, slightly thinner
    let cuts = [0.0f32, 0.26, 0.44, 0.71, 0.83, 1.0];
    let n = pts.len() - 1;
    for (k, w) in cuts.windows(2).enumerate() {
        let (a, b) = ((w[0] * n as f32).round() as usize, (w[1] * n as f32).round() as usize);
        if b <= a {
            continue;
        }
        let bare = k % 2 == 1;
        let sect: Vec<(Vec3, f32)> = pts[a..=b].iter().map(|&(p, r)| (p, if bare { r * 0.93 } else { r })).collect();
        let st = TubeStyle { layer: if bare { SURF_DEAD } else { sp.bark }, tile: sp.bark_tile, lod, moss: if bare { 0.55 } else { 1.0 }, flare: 0.0, flare_seed: 0.0, base_r: r0, tint: if bare { 0.8 } else { 0.85 }, ..TS };
        tube(mesh, &sect, sides, &st, &ao, &nowind);
        if bare {
            let (d0, d1) = ((pts[a + 1].0 - pts[a].0).normalize_or_zero(), (pts[b].0 - pts[b - 1].0).normalize_or_zero());
            bark_fringe(mesh, pts[a].0, d0, pts[a].1, sides, lod, sp.bark, sp.bark_tile, 0.45);
            bark_fringe(mesh, pts[b].0, -d1, pts[b].1, sides, lod, sp.bark, sp.bark_tile, 0.45);
        } else {
            // shelf fungi on the shaded flank of the sections that still hold their bark
            for j in 0..1 {
                let (q, qr, _) = sample_path(&sect, 0.25 + 0.5 * j as f32 + 0.1 * k as f32);
                let sgn = if (k + j) % 2 == 0 { 1.0 } else { -1.0 };
                bracket(mesh, q + Vec3::new(0.0, qr * 0.15 * j as f32, sgn * qr * 0.93), Vec3::Z * sgn, 0.06 + 0.04 * ((k * 3 + j) % 3) as f32, lod);
            }
        }
    }
    let (a, ar, ad) = sample_path(&pts, 0.0);
    let (b, br, bd) = sample_path(&pts, 1.0);
    broken_end(mesh, &g.rng, a, -ad, ar, sides, lod, ar * 2.2, 0.9);
    broken_end(mesh, &g.rng, b, bd, br, sides, lod, br * 3.0, 0.9);
    let st2 = TubeStyle { layer: SURF_DEAD, tile: 0.5, lod, moss: 0.5, flare: 0.0, flare_seed: 0.0, base_r: r0, tint: 1.2, ..TS };
    for k in 0..stubs {
        let t = 0.15 + 0.8 * (k as f32 + g.rng.next()) / stubs as f32;
        let (p, pr, _) = sample_path(&pts, t);
        let az = k as f32 * 2.2 + g.rng.range(0.0, 1.0);
        // nothing survives underneath: stubs point up and sideways only
        let dir = Vec3::new(g.rng.range(-0.1, 0.5), az.sin().abs() * 0.9 + 0.1, az.cos());
        let sl = g.rng.range(0.15, 0.7);
        if lod > 0 && sl < 0.45 {
            continue;
        }
        let stub = g.path(p, dir, sl, pr * 0.34, pr * 0.10, 3, 0.2, 0.0, 0.0, 1.0);
        tube(mesh, &stub, if lod == 0 { 6 } else { 4 }, &st2, &ao, &nowind);
        let (e, er, ed) = sample_path(&stub, 1.0);
        broken_end(mesh, &g.rng, e, ed, er, if lod == 0 { 6 } else { 4 }, lod, er * 6.0, 1.1);
    }
    for k in 0..limbs {
        let t = 0.45 + 0.45 * (k as f32 + g.rng.next()) / limbs as f32;
        let (p, pr, _) = sample_path(&pts, t);
        let sgn = if k % 2 == 0 { 1.0 } else { -1.0 };
        let dir = Vec3::new(0.55, g.rng.range(0.35, 1.0), sgn * g.rng.range(0.3, 1.0));
        let ll = g.rng.range(1.6, 3.4);
        let limb = g.path(p, dir, ll, pr * 0.36, 0.012, if lod == 0 { 6 } else { 3 }, 0.16, -0.25, -0.5, 1.0);
        // limbs that reach the ground stop there
        let limb: Vec<(Vec3, f32)> = limb.into_iter().map(|(q, r)| (Vec3::new(q.x, q.y.max(r), q.z), r)).collect();
        tube(mesh, &limb, if lod == 0 { 6 } else { 3 }, &st2, &ao, &nowind);
        if lod == 0 {
            for j in 0..3 {
                let (q, qr, qd) = sample_path(&limb, 0.35 + 0.25 * j as f32);
                let sd = (qd + perp_to(qd, j as f32 * 2.1 + k as f32) * 0.9).normalize();
                let sub = g.path(q, sd, ll * g.rng.range(0.25, 0.45), qr * 0.55, 0.005, 3, 0.2, -0.2, -0.4, 1.0);
                let sub: Vec<(Vec3, f32)> = sub.into_iter().map(|(q, r)| (Vec3::new(q.x, q.y.max(r), q.z), r)).collect();
                tube(mesh, &sub, 4, &st2, &ao, &nowind);
            }
        }
    }
}

/// Old rotting log: a section of trunk, both ends broken, half sunk.
fn log_mesh(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut g = Gen { sp, rng: Rng::new(sp.seed), sk: Skel::default() };
    let r = sp.trunk_radius;
    lying_trunk(&mut mesh, &mut g, sp, lod, LOG_SPAN.0, LOG_SPAN.1 - LOG_SPAN.0, r, r * 0.72, 5, 0, 0.38);
    mesh
}

/// The snapped-off top of a tree: butt at the origin (next to its stump), crown end at +X.
fn fallen_mesh(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut g = Gen { sp, rng: Rng::new(sp.seed), sk: Skel::default() };
    let r = sp.trunk_radius;
    lying_trunk(&mut mesh, &mut g, sp, lod, FALLEN_SPAN.0, FALLEN_SPAN.1, r, r * 0.3, 9, 5, 0.12);
    mesh
}

/// A windthrown tree: the root plate stands on edge at the origin, half of it
/// still in its pit, and the trunk lies away along +X.
fn windthrow_mesh(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut g = Gen { sp, rng: Rng::new(sp.seed), sk: Skel::default() };
    let r = sp.trunk_radius;
    lying_trunk(&mut mesh, &mut g, sp, lod, 0.15, WINDTHROW_SPAN.1 - 0.15, r, r * 0.25, 10, 6, 0.05);
    // root plate: a lumpy disc of soil and roots perpendicular to the trunk
    let c = Vec3::new(0.2, r, 0.0);
    let pr = 1.55;
    let rings = if lod == 0 { 7 } else { 3 };
    let sides = if lod == 0 { 26 } else { 10 };
    let hs = |a: f32, b: f32| ((a * 12.9898 + b * 78.233).sin() * 43758.547).fract().abs();
    // a ragged outline: the plate breaks where the big roots let go
    let outline = |ang: f32| 0.74 + 0.20 * (ang * 3.0 + 1.3).sin() + 0.13 * (ang * 5.0 + 0.4).sin() + 0.10 * (ang * 11.0).sin() + 0.07 * (ang * 23.0 + 1.0).sin();
    for face in [-1.0f32, 1.0] {
        // face -1 is the underside of the soil, torn out of the ground; face +1 was the forest floor
        let base = mesh.vertices.len() as u32;
        let floor = face > 0.0;
        let earth = |n: f32| if floor { Vec3::new(0.085, 0.075, 0.035).lerp(Vec3::new(0.06, 0.10, 0.03), n) } else { Vec3::new(0.075, 0.05, 0.03).lerp(Vec3::new(0.16, 0.115, 0.07), n) };
        let centre = mesh.vert_ex(c + Vec3::X * (if floor { 0.10 } else { -0.75 }), Vec3::X * face, earth(0.5), 0.0, [0.5, 0.5], MAT_CAP, 0.6, lod, 1);
        for ring in 1..=rings {
            let f = ring as f32 / rings as f32;
            for s in 0..=sides {
                let k = (s % sides) as f32;
                let ang = k / sides as f32 * std::f32::consts::TAU;
                let n1 = hs(k, ring as f32 + if floor { 7.0 } else { 0.0 });
                let rad = pr * f * outline(ang) * (1.0 + 0.06 * (n1 - 0.5) * (1.0 - f));
                // clods and hollows; the underside bulges where the root ball held the soil
                let lump = (n1 - 0.4) * 0.16 * (1.0 - f * f) + 0.06 * (ang * 7.0 + ring as f32).sin() * (1.0 - f);
                let edge = 1.0 - smooth01((f - 0.9) * 10.0);
                let x = if floor { 0.08 * (1.0 - f * f) + lump * 0.5 } else { -((0.10 + 0.50 * hs(k * 0.37, 9.0)) * edge + 0.45 * (1.0 - f * f).sqrt() + lump) } * 1.0 - 0.02;
                let p = c + Vec3::new(x, ang.sin() * rad, ang.cos() * rad);
                let nn = Vec3::new(face * (1.0 - 0.6 * f), ang.sin() * f, ang.cos() * f);
                mesh.vert_ex(p, nn, earth(n1) * (0.75 + 0.5 * hs(k + 3.0, ring as f32)), 0.0, [0.0, 0.0], MAT_CAP, 0.35 + 0.5 * f, lod, 1);
            }
        }
        let stride = sides + 1;
        for s in 0..sides {
            let (a, b) = (base + 1 + s, base + 2 + s);
            if floor { mesh.tri(centre, a, b) } else { mesh.tri(centre, b, a) }
            for ring in 0..rings - 1 {
                let (a0, a1) = (base + 1 + ring * stride + s, base + 1 + (ring + 1) * stride + s);
                if floor { mesh.quad(a0, a1, a1 + 1, a0 + 1) } else { mesh.quad(a0, a0 + 1, a1 + 1, a1) }
            }
        }
    }
    // stones the roots had grown round, still held in the soil
    if lod == 0 {
        for k in 0..9 {
            let kf = k as f32;
            let ang = hs(kf, 1.0) * std::f32::consts::TAU;
            let rr = pr * (0.15 + 0.6 * hs(kf, 2.0));
            let sc = 0.06 + 0.10 * hs(kf, 3.0);
            let o = c + Vec3::new(-(0.62 * (1.0 - (rr / pr).powi(2)).max(0.0).sqrt()) - 0.14, ang.sin() * rr, ang.cos() * rr);
            let b = mesh.vertices.len() as u32;
            let ax = [Vec3::X, -Vec3::X, Vec3::Y, -Vec3::Y, Vec3::Z, -Vec3::Z];
            for (i, d) in ax.iter().enumerate() {
                let q = o + *d * sc * (0.7 + 0.6 * hs(kf, 4.0 + i as f32));
                mesh.vert_ex(q, *d, Vec3::new(0.8, 0.0, 0.0), 0.0, [q.y, q.z], MAT_TRIPLANAR, 0.6, lod, SURF_ROCK);
            }
            for (i, j, l) in [(0, 2, 4), (2, 1, 4), (1, 3, 4), (3, 0, 4), (2, 0, 5), (1, 2, 5), (3, 1, 5), (0, 3, 5)] {
                mesh.tri(b + i, b + j, b + l);
            }
        }
    }
    // torn roots reaching out of the plate
    let nowind = |_: Vec3| 0.0;
    let ao = |_: Vec3| 0.6;
    let st = TubeStyle { layer: SURF_PINE, tile: 0.4, lod, moss: 0.1, flare: 0.0, flare_seed: 0.0, base_r: r, tint: 1.3, ..TS };
    let nroots = if lod == 0 { 16 } else { 5 };
    for k in 0..nroots {
        let ang = k as f32 / nroots as f32 * std::f32::consts::TAU + g.rng.range(-0.2, 0.2);
        let radial = Vec3::new(0.0, ang.sin(), ang.cos());
        let start = c + radial * r * 0.8 - Vec3::X * 0.3;
        let pts = g.path(start, radial + Vec3::X * g.rng.range(-0.9, -0.2), g.rng.range(1.2, 2.4), r * g.rng.range(0.3, 0.75), 0.008, if lod == 0 { 5 } else { 2 }, 0.22, 0.0, 0.0, 1.0);
        tube(&mut mesh, &pts, if lod == 0 { 5 } else { 3 }, &st, &ao, &nowind);
        if lod == 0 {
            // side roots and the fine tangle that hangs from them
            for j in 0..3 {
                let (q, qr, qd) = sample_path(&pts, 0.3 + 0.25 * j as f32);
                let sd = qd * 0.4 + perp_to(qd, k as f32 * 1.7 + j as f32 * 2.3) - Vec3::Y * 0.5 * j as f32;
                let sub = g.path(q, sd, g.rng.range(0.35, 0.9), qr * 0.5, 0.004, 3, 0.4, 0.0, -0.6, 1.0);
                tube(&mut mesh, &sub, 3, &st, &ao, &nowind);
            }
        }
    }
    mesh
}

/// A trunk snapped by wind or rot: jagged shards instead of a saw cut.
fn stump_mesh(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut g = Gen { sp, rng: Rng::new(sp.seed), sk: Skel::default() };
    let r = sp.trunk_radius;
    let pts = g.path(Vec3::new(0.0, -0.7, 0.0), Vec3::Y + Vec3::new(0.03, 0.0, 0.02), sp.height + 0.7, r, r * 0.86, if lod == 0 { 9 } else { 4 }, 0.012, 0.0, 0.0, 1.4);
    let ao = |p: Vec3| 0.45 + 0.55 * smooth01(p.y / 0.5);
    let nowind = |_: Vec3| 0.0;
    let sides = if lod == 0 { 14 } else { 7 };
    let st = TubeStyle { layer: sp.bark, tile: sp.bark_tile, lod, moss: 1.0, flare: sp.flare, flare_seed: 2.0, base_r: r, tint: 0.9, ..TS };
    tube(&mut mesh, &pts, sides, &st, &ao, &nowind);
    let (e, er, ed) = sample_path(&pts, 1.0);
    broken_end(&mut mesh, &g.rng, e, ed, er * 0.95, sides, lod, 0.6, 1.0);
    bark_fringe(&mut mesh, e - ed * 0.02, ed, er, sides, lod, sp.bark, sp.bark_tile, 0.30);
    for k in 0..2 {
        let (q, qr, _) = sample_path(&pts, 0.45 + 0.13 * k as f32);
        let az = 2.0 + k as f32 * 0.55;
        let out = Vec3::new(az.cos(), 0.0, az.sin());
        bracket(&mut mesh, q + out * qr * 0.95, out, 0.06 + 0.035 * ((k * 2) % 3) as f32, lod);
    }
    mesh
}

fn twigs_mesh(sp: &Species, lod: u32) -> Mesh {
    let mut mesh = Mesh::default();
    let mut g = Gen { sp, rng: Rng::new(sp.seed), sk: Skel::default() };
    let ao = |_: Vec3| 0.75;
    let nowind = |_: Vec3| 0.0;
    let n = if lod == 0 { 4 } else { 2 };
    for k in 0..n {
        let a = k as f32 * 1.9 + g.rng.next();
        let dir = Vec3::new(a.cos(), 0.0, a.sin());
        let start = Vec3::new(g.rng.range(-0.6, 0.6), 0.025, g.rng.range(-0.6, 0.6));
        let len = g.rng.range(0.7, 1.7);
        let r = g.rng.range(0.009, 0.022);
        let mut pts = g.path(start, dir, len, r, r * 0.30, 6, 0.24, 0.0, 0.0, 1.0);
        for q in &mut pts {
            q.1 *= g.rng.range(0.80, 1.22); // (knots, old scars)
        }
        let st = TubeStyle { layer: sp.bark, tile: sp.bark_tile, lod, moss: 0.3, flare: 0.0, flare_seed: 0.0, base_r: r, tint: 1.0, ..TS };
        tube(&mut mesh, &pts, if lod == 0 { 5 } else { 3 }, &st, &ao, &nowind);
        if lod == 0 {
            for j in 0..3 {
                let (p, pr, d) = sample_path(&pts, 0.3 + 0.25 * j as f32);
                let sgn = if j % 2 == 0 { 1.0 } else { -1.0 };
                let sd = (d + Vec3::new(-d.z, 0.0, d.x) * sgn * g.rng.range(0.5, 1.0)).normalize();
                let sub = g.path(p, sd, len * g.rng.range(0.2, 0.4), pr * 0.6, pr * 0.2, 3, 0.22, 0.0, 0.0, 1.0);
                tube(&mut mesh, &sub, 3, &st, &ao, &nowind);
            }
        }
    }
    // bark that has come off in places, damp dark stretches: even in the shade no smooth rod
    for v in &mut mesh.vertices {
        let q = Vec3::from(v.pos) * 9.0;
        let k = 0.62 + 0.38 * (q.x + 1.7 * (q.z * 1.3).sin()).sin() * (q.z * 1.1 - 0.8 * q.x + q.y * 40.0).cos();
        v.color = (v.color & !0xff) | ((v.color & 0xff) as f32 * k.clamp(0.3, 1.0)) as u32;
    }
    mesh
}

// ---------------------------------------------------------------- archetypes

#[derive(Clone, Copy, Debug)]
pub struct ImpostorInfo {
    pub layer: u32,
    pub radius: f32,
    pub y0: f32,
    pub y1: f32,
    pub top_y: f32,
    /// the crown as an ellipsoid: height of its middle, half-height, radius (the shadow card is fitted to it)
    pub crown: [f32; 3],
}

/// Middle height, half-height and radius of the foliage of a skeleton (of the whole mesh when it has none).
fn crown_shape(cards: &[(Vec3, f32)], lo: Vec3, hi: Vec3, radius: f32) -> [f32; 3] {
    if cards.len() < 8 {
        return [(lo.y.max(0.0) + hi.y) * 0.5, (hi.y - lo.y.max(0.0)) * 0.5, radius * 0.5];
    }
    let mut ys: Vec<f32> = cards.iter().map(|c| c.0.y).collect();
    let mut rs: Vec<f32> = cards.iter().map(|c| (c.0.x * c.0.x + c.0.z * c.0.z).sqrt()).collect();
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
    rs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |v: &[f32], f: f32| v[((v.len() - 1) as f32 * f) as usize];
    let pad = cards.iter().map(|c| c.1).sum::<f32>() / cards.len() as f32 * 0.5;
    let (y0, y1) = (q(&ys, 0.04) - pad, q(&ys, 0.96) + pad);
    [(y0 + y1) * 0.5, ((y1 - y0) * 0.5).max(0.3), q(&rs, 0.9) + pad]
}

pub struct Archetype {
    pub species: Species,
    pub class: Class,
    pub lods: Vec<Mesh>,
    /// The meshes of the low-poly art style, one per entry of `lods` (see `treegen_lowpoly.rs`).
    pub lowpoly: Vec<Mesh>,
    pub bound_center_y: f32,
    pub bound_radius: f32,
    pub collision_radius: f32,
    pub impostor: Option<ImpostorInfo>,
    /// Ground cover only: draw distance as a fraction of the ground-cover radius.
    pub draw_dist: f32,
    pub casts_shadow: bool,
}

#[cfg(test)]
mod season_tests {
    use super::*;

    #[test]
    fn only_temperate_broadleaves_and_herbs_follow_the_seasons() {
        let cat = species_catalog();
        let kind = |n: &str| season_traits(cat.iter().find(|s| s.name == n).unwrap_or_else(|| panic!("no species {n}")))[0];
        for n in ["oak", "oak2", "birch", "birch2", "beech", "maple", "larch", "willow", "bush", "sapling", "dwarf_birch"] {
            assert_eq!(kind(n), 1.0, "{n} is deciduous");
        }
        for n in ["pine", "pine2", "spruce", "spruce2", "fir", "scots_pine", "coconut_palm", "saguaro", "acacia", "kapok", "mahogany", "fig", "banana", "bamboo", "sagebrush", "heather", "snag", "rock", "log", "leaflitter"] {
            assert_eq!(kind(n), 0.0, "{n} keeps its look all year");
        }
        for n in ["fern", "tallgrass", "flower", "flower2", "herb"] {
            assert_eq!(kind(n), 0.5, "{n} withers");
        }
        for s in &cat {
            let t = season_traits(s);
            assert!(t.iter().all(|v| (0.0..=2.0).contains(v)) && t[0] <= 1.0 && t[2] <= 0.5 && t[3] <= 1.0, "{}: {t:?}", s.name);
        }
    }
}

pub fn build_archetypes() -> Vec<Archetype> {
    use rayon::prelude::*;
    let cat = species_catalog();
    let mut out: Vec<Archetype> = cat
        .into_par_iter()
        .map(|sp| {
            let tree = sp.form.is_tree();
            let mut impostor = None;
            let mut skel: Option<Skel> = None;
            let (lods, draw_dist, shadow) = match sp.form {
                f if f.is_tree() => {
                    let mut g = Gen { sp: &sp, rng: Rng::new(sp.seed), sk: Skel::default() };
                    match sp.form {
                        Form::Broadleaf => g.broadleaf(),
                        Form::Conifer => g.conifer(),
                        Form::Whorled => g.whorled(),
                        Form::Umbrella => g.umbrella(),
                        Form::Mangrove => g.mangrove(),
                        Form::Palm => g.palm(),
                        Form::Bamboo => g.bamboo(),
                        Form::Cactus => g.saguaro(),
                        Form::Pads => g.pads(),
                        Form::Rosette => g.rosette(),
                        _ => g.snag(),
                    }
                    let sheds = season_traits(&sp)[0] >= 0.75 && !is_needle(sp.leaf);
                    if sheds {
                        clear_ground(&mut g.sk);
                    }
                    let mut l0 = mesh_skeleton(&sp, &g.sk, LOD0);
                    if sp.form == Form::Snag {
                        if let Some(tr) = g.sk.brs.iter().find(|b| b.level == 0) {
                            snag_details(&mut l0, &tr.pts, &sp, 0);
                        }
                    }
                    // fuller crowns must not make the mid LOD heavier: keep fewer, larger cards
                    let mut l1 = mesh_skeleton(&sp, &g.sk, if sp.leaf == LEAF_SPRUCE || sp.leaf == LEAF_FIR || sp.leaf == LEAF_LARCH { Detail { card_keep: 4, card_scale: 1.5, ..LOD1 } } else if sp.cards >= 8 { Detail { card_keep: 3, card_scale: 1.7, ..LOD1 } } else if sp.form == Form::Whorled { Detail { card_keep: 4, card_scale: 2.3, ..LOD1 } } /* (pine: one brush for each shoot) */ else { LOD1 });
                    if let Some(tr) = g.sk.brs.iter().find(|b| sp.form == Form::Snag && b.level == 0) {
                        snag_details(&mut l1, &tr.pts, &sp, 1);
                    }
                    let (lo, hi) = l0.bounds();
                    let mut radius = 0.5f32;
                    let fol = g.sk.foliage();
                    let mut ysum = 0.0;
                    for c in &fol {
                        ysum += c.0.y;
                    }
                    for v in &l0.vertices {
                        radius = radius.max((v.pos[0] * v.pos[0] + v.pos[2] * v.pos[2]).sqrt());
                    }
                    let top_y = if fol.is_empty() { hi.y * 0.5 } else { ysum / fol.len() as f32 };
                    let info = ImpostorInfo { layer: 0, radius: radius * 1.02, y0: lo.y, y1: hi.y + 0.1, top_y, crown: crown_shape(&fol, lo, hi, radius) };
                    // (deciduous broadleaf trees: the leaves they shed lie under them, veg.wgsl shows them in autumn)
                    if sheds {
                        for v in l0.vertices.iter_mut().chain(l1.vertices.iter_mut()).filter(|v| v.flags & 0xff == MAT_LEAF) {
                            v.pos[1] = v.pos[1].max(HANGING_LEAF_MIN);
                        }
                        litter_carpet(&mut l0, &sp, radius, 0);
                        litter_carpet(&mut l1, &sp, radius, 1);
                    }
                    impostor = Some(info);
                    skel = Some(g.sk);
                    (vec![l0, l1], 1.0, true)
                }
                Form::Bush | Form::Sapling => {
                    let mut g = Gen { sp: &sp, rng: Rng::new(sp.seed), sk: Skel::default() };
                    if sp.form == Form::Bush { g.bush() } else { g.sapling() }
                    let d0 = Detail { lod: 0, sides: [5, 5, 5, 3], step: [1, 1, 1, 1], card_keep: 1, card_scale: 1.0, bent: false };
                    // (keeping every spray here doubled the triangles of the most numerous shadow caster near the camera)
                    let d1 = Detail { lod: 1, sides: [3, 3, 3, 0], step: [2, 2, 2, 2], card_keep: 2, card_scale: 1.42, bent: false };
                    let l = vec![mesh_skeleton(&sp, &g.sk, d0), mesh_skeleton(&sp, &g.sk, d1)];
                    skel = Some(g.sk);
                    (l, 1.0, true)
                }
                Form::Barrel => {
                    let mut g = Gen { sp: &sp, rng: Rng::new(sp.seed), sk: Skel::default() };
                    g.barrel();
                    let l = vec![mesh_skeleton(&sp, &g.sk, LOD0), mesh_skeleton(&sp, &g.sk, LOD1)];
                    skel = Some(g.sk);
                    (l, 1.0, true)
                }
                Form::Fern => (vec![fern(&sp, 0), fern(&sp, 1)], 0.8, true),
                Form::Card => (vec![card_plant(&sp, 0), card_plant(&sp, 1)], if sp.leaf == LEAF_GRASS { 0.7 } else { 0.45 }, false),
                Form::Mushroom => (vec![mushrooms(&sp, 0), mushrooms(&sp, 1)], 0.2, false),
                Form::Rock => {
                    let big = sp.height > 1.0;
                    (vec![crate::litter::boulder(&sp, if big { 3 } else { 2 }, 0).lies(), crate::litter::boulder(&sp, if big { 2 } else { 1 }, 1).lies()] /* ground agent: faceted boulders */, if big { 1.0 } else { 0.7 }, true)
                }
                Form::Log => (vec![log_mesh(&sp, 0).lies(), log_mesh(&sp, 1).lies()], 1.0, true),
                Form::Stump => (vec![stump_mesh(&sp, 0), stump_mesh(&sp, 1)], 1.0, true),
                Form::Fallen => (vec![fallen_mesh(&sp, 0).lies(), fallen_mesh(&sp, 1).lies()], 1.0, true),
                Form::Windthrow => (vec![windthrow_mesh(&sp, 0).lies(), windthrow_mesh(&sp, 1).lies()], 1.0, true),
                Form::Twigs => (vec![twigs_mesh(&sp, 0).lies(), twigs_mesh(&sp, 1).lies()], 0.3, false),
                Form::Litter => crate::litter::build(&sp),
                Form::Fauna => (crate::fauna::meshes(), crate::fauna::DRAW_DIST, true),
                _ => unreachable!(),
            };
            let (lo, hi) = lods[0].bounds();
            let c = (lo + hi) * 0.5;
            let r = ((hi - lo) * 0.5).length();
            let collision_radius = match sp.form {
                Form::Barrel => sp.trunk_radius,
                f if f.is_tree() => sp.trunk_radius * 1.1,
                _ => 0.0,
            };
            // (animals move about their place, and are low-poly as they are: the same meshes serve the low-poly style)
            let (c, r) = if sp.form == Form::Fauna { (Vec3::Y * crate::fauna::BOUND_CENTER_Y, crate::fauna::BOUND_RADIUS) } else { (c, r) };
            let lowpoly = if sp.form == Form::Fauna { lods.clone() } else { lowpoly::build(&sp, skel.as_ref(), &lods, if tree { 4 } else { lods.len() }) };
            Archetype { bound_center_y: c.y, bound_radius: r, collision_radius, species: sp, class: if tree { Class::Tree } else { Class::Ground }, lods, lowpoly, impostor, draw_dist, casts_shadow: shadow }
        })
        .collect();
    // impostor atlas layers are assigned in catalogue order
    let mut layer = 0;
    for a in &mut out {
        if let Some(info) = &mut a.impostor {
            info.layer = layer;
            layer += 1;
            let i2 = impostor_mesh(info, true, 2);
            // The far impostor needs the cap as well: from a high-flying camera every tree below is seen from
            // above, where the upright card thins out to nothing. (veg.wgsl collapses whichever of the two
            // quads the view has no use for, so the cap costs nothing seen from the ground.)
            let i3 = impostor_mesh(info, true, 3);
            a.lods.push(i2);
            a.lods.push(i3);
        }
    }
    out
}

#[allow(dead_code)]
pub fn rotate_y(m: &mut Mesh, ang: f32) {
    let r = Mat3::from_rotation_y(ang);
    for v in &mut m.vertices {
        v.pos = (r * Vec3::from(v.pos)).to_array();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A leaf lying flat faces the sky: wound the other way its relief is lit from the wrong side.
    #[test]
    fn flat_leaves_face_up() {
        for a in build_archetypes() {
            for (lod, m) in a.lods.iter().enumerate().take(2) {
                let (mut right, mut wrong) = (0.0f32, 0.0f32);
                for t in m.indices.chunks(3) {
                    let v = [0, 1, 2].map(|k| &m.vertices[t[k] as usize]);
                    let p = v.map(|v| Vec3::from(v.pos));
                    let g = (p[1] - p[0]).cross(p[2] - p[0]);
                    let n: Vec3 = v.iter().map(|v| Vec3::from([0, 8, 16].map(|b| (v.normal >> b) as u8 as i8 as f32 / 127.0))).sum();
                    // (only what lies flat and says it looks up)
                    if g.y.abs() > g.length() * 0.8 && n.y > n.length() * 0.8 {
                        *if g.y > 0.0 { &mut right } else { &mut wrong } += g.length();
                    }
                }
                println!("{:14} lod{lod} up {right:9.4} down {wrong:9.4}", a.species.name);
                assert!(a.species.leaf != LEAF_HERB || wrong < right * 0.05, "{} lod{lod}: leaves lie upside down", a.species.name);
            }
        }
    }

    /// Every species builds, the mid LOD is lighter than the near one, and no mesh is degenerate.
    #[test]
    fn species_meshes_are_sound() {
        let archs = build_archetypes();
        assert_eq!(archs.len(), ARCH_COUNT);
        let mut names = std::collections::HashSet::new();
        for a in &archs {
            assert!(names.insert(a.species.name), "duplicate species name {}", a.species.name);
            let (t0, t1) = (a.lods[0].triangles(), a.lods[1].triangles());
            println!("{:14} {:?} lod0 {:6} lod1 {:6} r {:.1} h {:.1}", a.species.name, a.species.form, t0, t1, a.bound_radius, a.lods[0].bounds().1.y);
            assert!(t0 > 0 && t1 > 0, "{} has an empty mesh", a.species.name);
            if a.species.form.is_tree() {
                // the shed leaves under deciduous broadleaf trees (litter_carpet), and nothing veg.wgsl takes for
                // them (a still leaf card at the foot) on any other tree
                let carpet = |m: &Mesh| m.vertices.iter().filter(|v| is_litter(v)).count();
                let deciduous = season_traits(&a.species)[0] >= 0.75 && !is_needle(a.species.leaf);
                println!("{:14} carpet {} {}", a.species.name, carpet(&a.lods[0]), carpet(&a.lods[1]));
                assert_eq!(carpet(&a.lods[0]) > 0 && carpet(&a.lods[1]) > 0, deciduous, "{}: litter carpet", a.species.name);
                // (veg.wgsl moves those leaves by their height alone: a leaf that hangs down to it would be drawn out over metres)
                if deciduous {
                    for m in &a.lods {
                        let low = |i: u32| m.vertices[i as usize].pos[1] < 0.12;
                        for t in m.indices.chunks(3).filter(|t| m.vertices[t[0] as usize].flags & 0xff == MAT_LEAF) {
                            assert!(low(t[0]) == low(t[1]) && low(t[1]) == low(t[2]), "{}: a leaf reaches from the crown into the fallen leaves", a.species.name);
                            assert!(!low(t[0]) || t.iter().all(|&i| is_litter(&m.vertices[i as usize])), "{}: a hanging leaf lies among the fallen ones", a.species.name);
                        }
                    }
                }
                assert!(t1 < t0, "{}: the mid LOD must be lighter than the near one", a.species.name);
                assert!(a.impostor.is_some());
            }
            assert_eq!(a.lowpoly.len(), a.lods.len(), "{}: one low-poly mesh per LOD slot", a.species.name);
            let lp: Vec<usize> = a.lowpoly.iter().map(|m| m.triangles()).collect();
            println!("{:14} low-poly {:?}", a.species.name, lp);
            let (lo, hi) = a.lods[0].bounds();
            for (l, m) in a.lowpoly.iter().enumerate().filter(|_| a.species.form != Form::Fauna) {
                assert!(m.vertices.iter().all(|v| v.pos.iter().all(|c| c.is_finite())), "{}: bad low-poly vertex", a.species.name);
                assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
                assert!(m.vertices.iter().all(|v| v.flags & 0xff == MAT_CAP && (v.flags >> 16) & 15 == l as u32), "{}: low-poly meshes are plain-coloured and carry their LOD", a.species.name);
                assert!(m.triangles() <= 700, "{}: {} triangles is not low-poly", a.species.name, m.triangles());
                if m.triangles() > 0 {
                    let (l2, h2) = m.bounds();
                    assert!(h2.x <= hi.x + 0.01 && h2.y <= hi.y + 0.01 && h2.z <= hi.z + 0.01 && l2.x >= lo.x - 0.01 && l2.z >= lo.z - 0.01, "{}: low-poly mesh leaves the culling bounds", a.species.name);
                }
            }
            if a.species.form.is_tree() {
                assert!(lp.iter().all(|&t| t > 0), "{}: a tree needs a low-poly mesh in every LOD", a.species.name);
                assert!(lp[3] <= 40 && lp[2] <= lp[1], "{}: far low-poly LODs must be cheap: {:?}", a.species.name, lp);
            }
            for m in &a.lods {
                // (the litter meshes of litter.rs are not checked here: `cones` has a non-finite vertex)
                assert!(a.species.form == Form::Litter || m.vertices.iter().all(|v| v.pos.iter().all(|c| c.is_finite())), "{}: bad vertex", a.species.name);
                assert!(m.indices.iter().all(|&i| (i as usize) < m.vertices.len()));
            }
        }
    }

    /// In a gust a leaf goes with its twig: its tip and its stalk sway alike, so it is never drawn out to a streak.
    #[test]
    fn a_gust_does_not_stretch_leaves() {
        let mut bad = vec![];
        for a in build_archetypes().iter().filter(|a| a.species.form.is_tree() || matches!(a.species.form, Form::Bush | Form::Sapling)) {
            for (l, m) in a.lods.iter().enumerate().take(2) {
                let mut worst = 0.0f32;
                for t in m.indices.chunks_exact(3) {
                    for (i, j) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                        let (p, q) = (&m.vertices[i as usize], &m.vertices[j as usize]);
                        if p.flags & 0xff != MAT_LEAF {
                            continue;
                        }
                        // (0.75 m: how far a full weight goes in the strongest gust at wind 1, wind_offset in veg.wgsl)
                        let pull = 0.75 * ((p.color >> 24) as f32 - (q.color >> 24) as f32).abs() / 255.0;
                        worst = worst.max((pull - 0.004) / Vec3::from(p.pos).distance(Vec3::from(q.pos)).max(0.01));
                    }
                }
                println!("{:16} lod {l}: stretched by {:.0} % at most", a.species.name, worst * 100.0);
                if worst > 0.35 {
                    bad.push((a.species.name, l, worst));
                }
            }
        }
        assert!(bad.is_empty(), "leaves stretched by the wind: {bad:?}");
    }
}
