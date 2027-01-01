//! The biome library and the climate model that places biomes on a planet.
//!
//! One table (`BIOMES`) describes every Earth biome the engine knows: where it lives (its climate
//! envelope), what the ground is made of, how the grass grows and which plants belong to it.
//! A planet picks any subset with weights (`BiomeSel`); `Climate::build` turns that choice into a
//! small lookup table over (temperature, moisture) plus a few rows for biomes that follow the
//! lie of the land instead of the climate (shores, wetlands, salt pans, lava, high mountains).
//! The CPU (`Climate::sample`, used by physics, placement and queries) and the GPU
//! (`biome_sample` in shaders/planet.wgsl, used by terrain, grass and far canopy) read the same
//! table with the same few lines of arithmetic, so they agree on what grows where.
//!
//! SPECIES NAMES (for the trees agent). `vegetation` lists plants by name with a relative density.
//! Every name is either a tree or tall plant the tree layer plants (the old six, oak, beech, maple,
//! birch, spruce, pine, plus `LIBRARY_TREES` in forest.rs) or a kind of ground cover or litter (fern,
//! bush, sapling, tallgrass, flower, flower2, herb, mushroom, leaflitter, twigs, cones, mosspad,
//! pebbles, turf). The test `every_listed_species_exists` in forest.rs prints any name that is neither.
//! Plants without a model yet stand in as their nearest relative (teak as mahogany, cork oak as oak,
//! stone pine as scots_pine, alder and poplar as birch and willow).

use crate::procgen::{self, fbm3, smoothstep, wavelength_to_kn, BodyData, WPos};
use glam::{DVec3, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Climate cells per axis of the lookup table (temperature x moisture).
pub const GRID: usize = 8;
/// Rows after the climate cells: biomes placed by the lie of the land. Order = order of blending.
pub const AZONAL: [&str; 9] = ["river_floodplain", "marsh", "bog", "sandy_beach", "mangrove", "rocky_coast", "salt_flat", "alpine", "lava_field"];
/// Entries per body (climate cells + azonal rows) and values per entry.
pub const LUT_CELLS: usize = GRID * GRID + AZONAL.len();
pub const LUT_VEC4: usize = 6;

/// The showcase climate (`ClimateRules::showcase_km`): the planet-wide bands (latitude, rain belts, rain
/// shadow) are set aside; temperature and moisture come from two noises about `showcase_km` x 6 and x 4.5
/// across, spread evenly over 0..1 so every climate cell gets its share, frayed by the border noises.
/// High ground is colder (`SHOWCASE_LAPSE`) and low ground by the water wetter, so the biomes follow the
/// land: tundra and taiga on the hills, floodplain and marsh in the valleys. Twin of `showcase_tm` in planet.wgsl.
pub fn showcase_tm(nt: f32, nm: f32, d1: f32, d2: f32, d3: f32, alt: f32, lapse: f32) -> (f32, f32) {
    let t = 0.5 + 0.5 * (3.2 * (nt + 0.30 * d1 + 0.15 * d3)).tanh() - alt * lapse;
    let m = 0.5 + 0.5 * (3.2 * (nm + 0.30 * d2 - 0.15 * d3)).tanh() + 0.10 * (1.0 - smoothstep(0.0, 40.0, alt));
    (t, m)
}

/// The spawn of `scenes/flora_test.json` (preset `showcase`, seed 244, `showcase_km` 2.5; the start world until December 2026): latitude and longitude of a
/// place where every biome is within about 5 km (found with the ignored test `showcase_spawns`).
pub const SHOWCASE_SPAWN: [f64; 2] = [-5.2210, -142.5125];

/// Temperature lost per metre of height in the showcase climate (the full scale over 1.6 km).
pub const SHOWCASE_LAPSE: f32 = 1.0 / 1600.0;
/// Temperature lost per metre of height beyond the showcase (`far_tm`).
pub const FAR_LAPSE: f32 = 1.0 / 5500.0;

/// The climate beyond the showcase, drawn after Earth's: temperature by the angle of latitude (`phi` 0 at the
/// equator, 1 at the pole), so the tropics run to about 20 degrees, deserts to 35, temperate land to 50, boreal
/// forest to 62, tundra to 70 and ice beyond; rain belts wet at the equator, dry near 25 degrees (the desert
/// belts), wet near 50 and dry at the poles; uplands drier than the coast (the continental interiors). `nt`, `nm`
/// are the planet's own temperature and moisture noises (128 and 192 km on Terra), `d1..d3` the border noises,
/// `lee` and `lift` the rain shadow and the windward rise, `t0`, `grad` and `wet0` the planet's climate rules.
/// Twin of `far_tm` in planet.wgsl.
#[allow(clippy::too_many_arguments)]
pub fn far_tm(phi: f32, alt: f32, nt: f32, nm: f32, _d1: f32, _d2: f32, d3: f32, lee: f32, lift: f32, t0: f32, grad: f32, wet0: f32) -> (f32, f32) {
    // (no noise finer than the 32 km of d3, and the lowlands wetter over 300 m, not 80: the regions flow from orbit
    // instead of breaking into patches with every hill; d1 and d2 stay in the call for the twin's sake)
    let m0 = 0.45 + wet0 + 0.40 * nm + 0.38 * (phi * 11.31).cos() - 0.18 * smoothstep(0.05, 0.16, phi) * (1.0 - smoothstep(0.26, 0.40, phi)) + 0.06 * (1.0 - smoothstep(0.0, 300.0, alt)) - 0.10 * smoothstep(300.0, 1200.0, alt) - 0.10 * d3 - 0.30 * lee + 0.10 * lift;
    // (the wet tropics are a mosaic, not one rainforest: drier woodland and savanna between the wet cores, by the 32 km
    // noise and the drier side of the continent noise; never so dry as desert)
    let m = m0 - (1.0 - smoothstep(0.10, 0.22, phi)) * 0.6 * (m0 - 0.45).clamp(0.0, 0.5) * smoothstep(-0.25, 0.25, d3 - 0.5 * nm);
    // (dry land heats most: the desert belts are hot sand seas more than cooler stony ground)
    let t = 1.0 + t0 - 1.1 * phi.powf(1.35) * grad - alt * FAR_LAPSE - 0.22 * smoothstep(1800.0, 2800.0, alt) + 0.05 * nt + 0.06 * d3 + 0.07 * (1.0 - smoothstep(0.06, 0.24, m));
    // (where it is coldest the land lies under ice whatever falls: the moisture of the ice sheet's cells)
    (t, m + (0.5 - m) * (1.0 - smoothstep(0.02, 0.12, t)))
}

/// The showcase climate round a home site (`Climate::home`): the showcase holds within this many metres
/// of the site (measured after the border warp, `SHOWCASE_WARP`; so at least 7 km everywhere) and gives way to
/// the planet's own climate (latitude bands, rain belts, rain shadows) over the next `SHOWCASE_SPAN` metres.
pub const SHOWCASE_KEEP: f32 = 12_000.0;
pub const SHOWCASE_SPAN: f32 = 12_000.0;
/// Most the border of the showcase region is pushed in or out by the showcase's own climate noises.
pub const SHOWCASE_WARP: f32 = 5_000.0;
/// Most cells moved beyond the showcase (`Climate::far_remap`; they fit in four spare words of the GPU body block).
pub const FAR_REMAP: usize = 8;
/// Lava fields are rare beyond the showcase: the lava noise is lowered by this much there (none at all once the
/// planet's climate has fully taken over).
pub const FAR_LAVA: f32 = 1.2;
/// Beyond the showcase the local noise (`ClimatePoint::local`) is lowered by this much: salt pans, which it places
/// in dry basins, are rare on Earth, not the white crust of every flat desert.
pub const FAR_LOCAL: f32 = 0.8;

/// Move a climate of the planet's own (temperature, moisture) out of a showcase cell that holds another biome
/// (`Climate::far_remap`), keeping its place inside the cell. Twin of `far_remap` in planet.wgsl.
pub fn far_remap((t, m): (f32, f32), remap: &[(u8, u8)]) -> (f32, f32) {
    let g = GRID as f32;
    let (t, m) = (t.clamp(0.0, 0.99999), m.clamp(0.0, 0.99999));
    let (ix, iy) = ((t * g).floor(), (m * g).floor());
    let j = (iy * g + ix) as u8;
    for &(a, b) in remap {
        if a == j && a != b {
            return (t + ((b % GRID as u8) as f32 - ix) / g, m + ((b / GRID as u8) as f32 - iy) / g);
        }
    }
    (t, m)
}

/// How much of the planet's own climate rules at a place round a home site: 0 inside the showcase, 1 beyond
/// it. `chord` = distance from the home site in metres (straight line); `nt`, `d1` = the showcase's temperature
/// noise and the border noise, which bend the border into lobes and bays that follow the showcase's regions.
/// Twin of `showcase_far` in planet.wgsl.
pub fn showcase_far(chord: f32, nt: f32, d1: f32) -> f32 {
    let e = chord + (9000.0 * nt + 3000.0 * d1).clamp(-SHOWCASE_WARP, SHOWCASE_WARP);
    smoothstep(SHOWCASE_KEEP, SHOWCASE_KEEP + SHOWCASE_SPAN, e)
}

/// One biome of the library.
pub struct BiomeDef {
    pub name: &'static str,
    /// other names accepted when choosing biomes
    pub aliases: &'static [&'static str],
    pub about: &'static str,
    /// Climate envelope: centre and half-width. Temperature runs from 0 (polar) to 1 (equatorial),
    /// moisture from 0 (arid) to 1 (drenched). Azonal biomes use it as a condition, not a place.
    pub temp: (f32, f32),
    pub moist: (f32, f32),
    /// metres above sea level where it occurs
    pub altitude: (f32, f32),
    /// ground slope in degrees where it occurs
    pub slope: (f32, f32),
    /// 0 = anywhere, otherwise it keeps within this many metres (height) of the sea
    pub coast: f32,
    // ---- ground
    /// colour of living grass and herbs, as a multiplier on the temperate turf (1,1,1 = today's meadow)
    pub grass_tint: [f32; 3],
    /// how much of the open ground carries turf (the rest is bare)
    pub grass_cover: f32,
    /// blade height relative to the temperate meadow
    pub grass_height: f32,
    /// albedo of the bare ground
    pub bare: [f32; 3],
    /// the bare ground is sand (1) or soil (0)
    pub sand: f32,
    /// loose stones and gravel on the ground
    pub stones: f32,
    /// rock pavement on level ground (lava, frost-shattered summits, desert bedrock)
    pub bare_rock: f32,
    /// multiplier on the rock colour
    pub rock_tint: [f32; 3],
    /// lying snow or ice (0 none, 1 all year)
    pub snow: f32,
    /// standing wetness: darker, glossier ground
    pub wet: f32,
    /// standing shallow water: the share of level ground that lies under pools (marsh, bog, tidal mud)
    pub pools: f32,
    /// dryness of the air: no moss on stones, sun-cracked mud, bleached grass (0 humid, 1 desert)
    pub arid: f32,
    /// low woody cover between the grass (heather, sage, maquis, dwarf shrubs): share of the ground and its colour
    pub scrub: f32,
    pub scrub_tint: [f32; 3],
    /// dune fields: 1 = the ground is raised into dunes 5 to 30 m high (a height contribution, see `Shape::field_extra`)
    pub dunes: f32,
    /// canyon country: 1 = the land is cut into tablelands, mesas, buttes and stepped canyons, as `cliffiness` 3 does
    /// for a whole planet (0.5 = benches only); a `cliffiness` given in a shape block wins (see `Shape::with_cells`)
    pub mesas: f32,
    // ---- vegetation
    /// tree cover (0 none, 0.5 woods and clearings as in the temperate default, 1 closed forest)
    pub forest: f32,
    /// share of conifers among the trees
    pub conifer: f32,
    /// how closed the woods are where they stand (1 = full stands, 0 = no woods at all)
    pub stand: f32,
    /// chance per tree cell (about 4 m) of a lone tree, cactus or shrub outside the woods
    pub open: f32,
    /// plants by species name with relative density; unknown names are skipped
    pub vegetation: &'static [(&'static str, f32)],
    // ---- variants: the different country inside one biome (see `Pole`)
    /// the dense, lush or wet end: closed forest and thicket, tall grass, shrub tundra, cactus and shrub desert
    pub lush: Pole,
    /// the thin, dry or stony end: open woodland, short grass with bare soil, fellfield, stone pavement
    pub sparse: Pole,
    /// country of another kind that lies in patches of its own: meadows in a forest, the dune sea, groves on a prairie, pools
    pub other: Pole,
    /// old stands (plants only): few big trees, little under them
    pub old: Pole,
}

/// One variant of a biome: what a region of it differs by from the biome's own row. A biome has four
/// (`lush`, `sparse`, `other`, `old`); slow fields of the seed (`Climate::variant`) say how much of each
/// rules a place, so one biome holds regions a few hundred metres to a few kilometres across that look
/// different, with soft borders. The ground values are added to the row (the terrain and grass shaders
/// read the sum); the plant values change what forest.rs places. `AUTO` derives a mild variant from the row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pole {
    /// true = derive this variant from the biome's row (`auto_pole`); the other fields are ignored
    pub auto: bool,
    // ---- ground: added to the row's value of the same name
    pub grass_cover: f32,
    pub grass_height: f32,
    pub forest: f32,
    pub scrub: f32,
    pub sand: f32,
    pub stones: f32,
    pub bare_rock: f32,
    pub pools: f32,
    pub wet: f32,
    // ---- plants
    /// multiplier on how closely the trees of the woods stand
    pub stand: f32,
    /// added to the chance per tree cell of a lone tree, cactus or shrub outside the woods (-1 = none at all)
    pub open: f32,
    /// multiplier on the undergrowth (ferns, bushes, herbs, flowers, tall grass, low shrubs)
    pub under: f32,
    /// multiplier on loose stones
    pub rocks: f32,
    /// multiplier on the size of the trees
    pub size: f32,
    /// species favoured or held back here: multipliers on their weight
    pub species: &'static [(&'static str, f32)],
}

/// A variant that changes nothing; write `Pole { forest: 0.3, ..NP }`.
pub const NP: Pole = Pole { auto: false, grass_cover: 0.0, grass_height: 0.0, forest: 0.0, scrub: 0.0, sand: 0.0, stones: 0.0, bare_rock: 0.0, pools: 0.0, wet: 0.0, stand: 1.0, open: 0.0, under: 1.0, rocks: 1.0, size: 1.0, species: &[] };
/// A variant derived from the biome's own row (the default of every row).
pub const AUTO: Pole = Pole { auto: true, ..NP };

/// The four variants every forest biome shares: closed young forest, open woodland with grass between
/// the trees, meadow clearings, old growth.
const WOODS: [Pole; 4] = [
    Pole { forest: 0.35, grass_cover: -0.10, stand: 1.5, under: 1.5, size: 0.86, species: &[("birch", 1.8), ("birch2", 1.8), ("sapling", 1.6), ("larch", 1.5), ("bamboo", 2.5), ("banana", 1.6), ("tree_fern", 1.6), ("fern", 1.4)], ..NP },
    Pole { forest: -0.30, grass_height: 0.15, stones: 0.08, stand: 0.55, open: 0.012, under: 0.8, species: &[("oak", 1.5), ("pine", 1.6), ("scots_pine", 1.8), ("acacia", 1.5), ("baobab", 2.0), ("fern", 0.5), ("mushroom", 0.5), ("tallgrass", 1.6), ("flower", 1.5)], ..NP },
    Pole { forest: -0.52, grass_cover: 0.15, grass_height: 0.30, stand: 0.6, open: 0.003, under: 1.3, species: &[("tallgrass", 2.0), ("flower", 2.0), ("flower2", 2.0), ("bush", 1.5), ("fern", 0.4)], ..NP },
    Pole { stand: 0.5, under: 0.6, size: 1.38, species: &[("beech", 1.8), ("fir", 1.6), ("spruce", 1.3), ("kapok", 2.5), ("fig", 1.6), ("mahogany", 1.4), ("birch", 0.4), ("birch2", 0.4), ("sapling", 0.4), ("snag", 2.0), ("mosspad", 1.6), ("mushroom", 1.6)], ..NP },
];

/// The mild variants of a row that names none: thicker and thinner cover, bare patches, older trees.
pub fn auto_pole(d: &BiomeDef, k: usize) -> Pole {
    let wooded = if d.forest > 0.1 { 1.0 } else { 0.0 };
    match k {
        0 => Pole { grass_cover: 0.3 * d.grass_cover * (1.0 - d.grass_cover), grass_height: 0.2 * d.grass_height, forest: 0.2 * wooded, scrub: 0.5 * d.scrub * (1.0 - d.scrub), stones: -0.4 * d.stones, stand: 1.25, open: d.open, under: 1.6, rocks: 0.7, ..NP },
        1 => Pole { grass_cover: -0.3 * d.grass_cover, grass_height: -0.25 * d.grass_height, forest: -0.25 * wooded * d.forest, scrub: -0.4 * d.scrub, stones: 0.3 * d.stones * (1.0 - d.stones) + 0.05 * (1.0 - d.sand) * (1.0 - d.snow), stand: 0.6, open: -0.6 * d.open, under: 0.5, rocks: 1.4, ..NP },
        2 => Pole { grass_cover: -0.7 * d.grass_cover, forest: -0.6 * d.forest, scrub: -0.7 * d.scrub, stand: 0.3, open: -0.8 * d.open, under: 0.3, ..NP },
        _ => Pole { stand: 0.55, under: 0.7, size: 1.3, ..NP },
    }
}

/// The variants of a biome in the order lush, sparse, other, old, with `AUTO` resolved.
pub fn poles_of(d: &BiomeDef) -> [Pole; 4] {
    let p = [d.lush, d.sparse, d.other, d.old];
    std::array::from_fn(|k| if p[k].auto { auto_pole(d, k) } else { p[k] })
}

/// Names of the variants, in the order of `poles_of`.
pub const POLES: [&str; 4] = ["lush", "sparse", "other", "old"];
/// Values per climate cell that the shaders read for the variants (`vary_rows`), in vec4s.
pub const VARY_VEC4: usize = 7;

/// The ground part of a biome's variants as the shaders read it, scaled by the `variation` dial `k`:
/// per variant (lush, sparse, other) two rows (grass cover, grass height, forest, scrub) and
/// (sand, stones, bare rock, pools), then one row with the wetness of the three and the dial itself.
fn vary_rows(d: &BiomeDef, k: f32) -> [Vec4; VARY_VEC4] {
    let p = poles_of(d);
    let mut o = [Vec4::ZERO; VARY_VEC4];
    for i in 0..3 {
        o[i * 2] = Vec4::new(p[i].grass_cover, p[i].grass_height, p[i].forest, p[i].scrub) * k;
        o[i * 2 + 1] = Vec4::new(p[i].sand, p[i].stones, p[i].bare_rock, p[i].pools) * k;
    }
    o[6] = Vec4::new(p[0].wet * k, p[1].wet * k, p[2].wet * k, k);
    o
}

/// The plants of a variant blend at one place (see `Climate::vary_at`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VaryAt {
    pub stand: f32,
    pub open: f32,
    pub under: f32,
    pub rocks: f32,
    pub size: f32,
    /// biome whose variants rule here, and how much of each (already times the dial)
    biome: usize,
    w: [f32; 4],
}

impl VaryAt {
    pub const NONE: VaryAt = VaryAt { stand: 1.0, open: 0.0, under: 1.0, rocks: 1.0, size: 1.0, biome: 0, w: [0.0; 4] };
    /// Multiplier on the weight of a species or undergrowth kind here.
    pub fn sp(&self, name: &str) -> f32 {
        if self.w == [0.0; 4] {
            return 1.0;
        }
        let p = poles_of(&BIOMES[self.biome]);
        let mut m = 1.0;
        for k in 0..4 {
            if self.w[k] > 0.0 {
                if let Some((_, x)) = p[k].species.iter().find(|(n, _)| *n == name) {
                    m *= (1.0 + (x - 1.0) * self.w[k]).max(0.0);
                }
            }
        }
        m
    }
}

const fn b(name: &'static str, aliases: &'static [&'static str], about: &'static str) -> BiomeDef {
    BiomeDef {
        name,
        aliases,
        about,
        temp: (0.5, 0.2),
        moist: (0.5, 0.2),
        altitude: (0.0, 9000.0),
        slope: (0.0, 90.0),
        coast: 0.0,
        grass_tint: [1.0, 1.0, 1.0],
        grass_cover: 1.0,
        grass_height: 1.0,
        bare: [0.20, 0.15, 0.10],
        sand: 0.0,
        stones: 0.0,
        bare_rock: 0.0,
        rock_tint: [1.0, 1.0, 1.0],
        snow: 0.0,
        wet: 0.0,
        pools: 0.0,
        arid: 0.0,
        scrub: 0.0,
        scrub_tint: [0.05, 0.06, 0.03],
        dunes: 0.0,
        mesas: 0.0,
        forest: 0.0,
        conifer: 0.0,
        stand: 1.0,
        open: 0.0,
        vegetation: &[],
        lush: AUTO,
        sparse: AUTO,
        other: AUTO,
        old: AUTO,
    }
}

/// Names in `vegetation` that are ground cover and litter rather than trees and tall plants.
pub const COVER_KINDS: [&str; 16] = ["fern", "bush", "sapling", "tallgrass", "flower", "flower2", "herb", "mushroom", "leaflitter", "twigs", "cones", "mosspad", "pebbles", "turf", "sagebrush", "bunchgrass"];

/// The library. Zonal biomes first (placed by climate), then the azonal ones in `AZONAL` order.
pub static BIOMES: &[BiomeDef] = &[
    // ------------------------------------------------------------ cold
    BiomeDef { temp: (0.03, 0.07), moist: (0.5, 0.5), grass_cover: 0.0, bare: [0.55, 0.60, 0.66], stones: 0.1, snow: 1.0, rock_tint: [0.9, 0.95, 1.05],
        stand: 0.0, open: 0.0, ..b("ice_sheet", &["ice", "ice_cap", "glacier", "polar"], "permanent ice and snow") },
    BiomeDef { temp: (0.14, 0.07), moist: (0.45, 0.35), grass_tint: [1.0, 0.77, 0.46], grass_cover: 0.56, grass_height: 0.35, bare: [0.30, 0.29, 0.25], stones: 0.45, snow: 0.28, wet: 0.25, pools: 0.07, scrub: 0.55, scrub_tint: [0.088, 0.050, 0.030], forest: 0.02, conifer: 0.5,
        vegetation: &[("dwarf_birch", 2.5), ("dwarf_willow", 2.5), ("heather", 0.8), ("mosspad", 3.0), ("pebbles", 1.5), ("herb", 0.2)],
        stand: 0.0, open: 0.1, lush: Pole { grass_cover: 0.25, grass_height: 0.15, scrub: 0.30, stones: -0.25, under: 1.7, open: 0.10, rocks: 0.6, ..NP },
        sparse: Pole { grass_cover: -0.38, scrub: -0.38, stones: 0.40, bare_rock: 0.18, under: 0.35, open: -0.08, rocks: 1.6, species: &[("mosspad", 0.6)], ..NP },
        other: Pole { grass_cover: 0.25, grass_height: 0.25, scrub: -0.35, stones: -0.30, pools: 0.22, wet: 0.45, under: 0.5, rocks: 0.4, ..NP }, old: NP,
        ..b("tundra", &["arctic_tundra"], "treeless cold plains: sedge, moss, lichen, frost-heaved stones, snow patches") },
    BiomeDef { temp: (0.27, 0.07), moist: (0.55, 0.3), grass_tint: [0.74, 0.80, 0.62], grass_cover: 0.8, grass_height: 0.6, bare: [0.13, 0.10, 0.07], stones: 0.2, snow: 0.08, wet: 0.2, scrub: 0.3, scrub_tint: [0.034, 0.048, 0.027], forest: 0.82, conifer: 0.92,
        vegetation: &[("spruce", 1.0), ("spruce2", 0.8), ("pine", 0.6), ("larch", 0.6), ("fir", 0.5), ("scots_pine", 0.3), ("birch", 0.3), ("cones", 2.0), ("twigs", 1.2), ("mosspad", 2.0), ("mushroom", 1.5), ("fern", 0.5), ("sapling", 0.6), ("herb", 0.5), ("leaflitter", 0.5)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("taiga", &["boreal_forest", "boreal"], "boreal conifer forest: spruce, pine, larch, moss and bilberry floor") },
    // ------------------------------------------------------------ cool and temperate
    BiomeDef { temp: (0.38, 0.06), moist: (0.62, 0.2), grass_tint: [0.86, 0.92, 0.80], grass_height: 0.8, stones: 0.25, forest: 0.78, conifer: 0.85,
        vegetation: &[("spruce", 0.8), ("fir", 1.0), ("pine2", 0.6), ("scots_pine", 0.3), ("larch", 0.4), ("birch", 0.1), ("cones", 1.6), ("twigs", 1.0), ("mosspad", 1.0), ("fern", 0.7), ("herb", 0.8), ("mushroom", 1.0), ("sapling", 0.8), ("tallgrass", 0.6), ("flower", 0.8), ("pebbles", 1.3)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("montane_conifer_forest", &["montane_forest", "montane"], "mountain conifer forest below the tree line") },
    BiomeDef { temp: (0.50, 0.07), moist: (0.62, 0.12), forest: 0.62, conifer: 0.08,
        vegetation: &[("oak", 1.0), ("oak2", 0.7), ("beech", 1.0), ("maple", 0.7), ("birch", 0.5), ("fern", 1.0), ("bush", 1.0), ("sapling", 1.0), ("tallgrass", 1.0), ("flower", 1.0), ("flower2", 1.0), ("herb", 1.0), ("mushroom", 1.0), ("leaflitter", 1.0), ("twigs", 1.0), ("mosspad", 1.0), ("cones", 1.0), ("turf", 1.0)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("temperate_broadleaf_forest", &["temperate_forest", "forest", "broadleaf_forest", "deciduous_forest"], "oak, beech and maple woods with meadows and glades (the engine's home look)") },
    BiomeDef { temp: (0.42, 0.06), moist: (0.50, 0.12), grass_tint: [0.94, 0.97, 0.90], forest: 0.66, conifer: 0.5,
        vegetation: &[("oak", 0.6), ("beech", 0.6), ("birch", 0.8), ("birch2", 0.5), ("pine", 0.8), ("spruce", 0.7), ("maple", 0.4), ("fir", 0.3), ("fern", 0.8), ("bush", 0.8), ("sapling", 1.0), ("tallgrass", 0.9), ("flower", 0.8), ("flower2", 0.8), ("herb", 1.0), ("mushroom", 1.2), ("leaflitter", 1.0), ("twigs", 1.0), ("mosspad", 1.2), ("cones", 1.0), ("turf", 1.0)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("temperate_mixed_forest", &["mixed_forest"], "broadleaves and conifers together") },
    BiomeDef { temp: (0.48, 0.08), moist: (0.92, 0.10), grass_tint: [0.72, 0.98, 0.70], grass_height: 1.2, bare: [0.10, 0.08, 0.05], wet: 0.45, scrub: 0.35, scrub_tint: [0.022, 0.050, 0.018], forest: 0.95, conifer: 0.7,
        vegetation: &[("fir", 1.0), ("spruce", 0.8), ("spruce2", 0.6), ("larch", 0.2), ("maple", 0.4), ("tree_fern", 0.2), ("fern", 2.5), ("mosspad", 3.0), ("mushroom", 2.0), ("twigs", 1.2), ("cones", 1.0), ("leaflitter", 0.6), ("sapling", 0.8), ("herb", 1.2), ("bush", 0.6), ("turf", 0.6)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("temperate_rainforest", &[], "giant conifers, ferns and moss on everything") },
    BiomeDef { temp: (0.52, 0.09), moist: (0.36, 0.08), grass_tint: [1.13, 1.03, 0.66], grass_height: 1.35, bare: [0.22, 0.17, 0.11], forest: 0.05, conifer: 0.0,
        vegetation: &[("oak", 0.3), ("willow", 0.2), ("tallgrass", 2.0), ("flower", 1.4), ("flower2", 1.2), ("herb", 0.8), ("turf", 0.5)],
        stand: 0.5, open: 0.002, lush: Pole { grass_height: 0.35, under: 1.8, species: &[("tallgrass", 1.6), ("flower", 1.5), ("flower2", 1.5)], ..NP },
        sparse: Pole { grass_cover: -0.15, grass_height: -0.50, stones: 0.12, under: 0.35, open: -1.0, ..NP },
        other: Pole { forest: 0.30, scrub: 0.08, grass_height: -0.2, open: 0.02, under: 1.2, species: &[("bush", 3.0), ("oak", 1.5)], ..NP }, old: NP,
        ..b("prairie", &["temperate_grassland", "grassland", "prairies"], "tall grass and wildflowers to the horizon, trees only along water") },
    BiomeDef { temp: (0.44, 0.10), moist: (0.22, 0.08), grass_tint: [1.40, 1.18, 0.80], grass_cover: 0.62, grass_height: 0.75, bare: [0.33, 0.27, 0.18], stones: 0.25, arid: 0.55, scrub: 0.16, scrub_tint: [0.128, 0.118, 0.084], forest: 0.01,
        vegetation: &[("pebbles", 1.6), ("bunchgrass", 2.8), ("tallgrass", 0.5), ("sagebrush", 0.5), ("herb", 0.2), ("flower", 0.6), ("flower2", 0.5)],
        stand: 0.0, open: 0.0, lush: Pole { grass_cover: 0.27, grass_height: 0.35, stones: -0.15, under: 1.5, species: &[("tallgrass", 2.0), ("flower", 1.5), ("flower2", 1.5)], ..NP },
        sparse: Pole { grass_cover: -0.32, grass_height: -0.25, stones: 0.25, bare_rock: 0.08, under: 0.6, rocks: 1.5, ..NP },
        other: Pole { scrub: 0.40, grass_cover: -0.10, under: 1.5, species: &[("sagebrush", 4.0), ("bunchgrass", 0.7)], ..NP }, old: NP,
        ..b("steppe", &["cold_steppe", "shortgrass"], "dry plains of feather grass and fescue in tussocks, bare soil between them, sage and spring flowers") },
    BiomeDef { temp: (0.36, 0.07), moist: (0.78, 0.10), grass_tint: [1.05, 0.80, 0.60], grass_cover: 0.92, grass_height: 0.45, bare: [0.07, 0.055, 0.05], stones: 0.25, wet: 0.3, pools: 0.04, scrub: 0.62, scrub_tint: [0.062, 0.040, 0.048], forest: 0.03, conifer: 0.6,
        vegetation: &[("heather", 2.0), ("birch", 0.02), ("scots_pine", 0.01), ("fern", 0.5), ("mosspad", 1.5), ("pebbles", 1.2)],
        stand: 0.05, open: 0.5, lush: Pole { scrub: 0.30, grass_height: 0.20, stones: -0.10, under: 1.4, species: &[("fern", 2.0)], ..NP },
        sparse: Pole { scrub: -0.48, grass_height: -0.10, stones: 0.25, bare_rock: 0.10, under: 0.4, open: -0.3, species: &[("heather", 0.25)], ..NP },
        other: Pole { scrub: -0.35, grass_cover: -0.30, pools: 0.14, wet: 0.45, under: 0.5, open: -0.4, species: &[("heather", 0.4), ("mosspad", 1.8)], ..NP }, old: NP,
        ..b("heath", &["moorland", "moor", "heathland"], "windswept heather and coarse grass on peat, with rock showing through") },
    // ------------------------------------------------------------ warm and dry
    BiomeDef { temp: (0.66, 0.06), moist: (0.36, 0.08), grass_tint: [1.45, 1.18, 0.66], grass_cover: 0.5, grass_height: 0.55, bare: [0.36, 0.29, 0.20], stones: 0.45, bare_rock: 0.14, rock_tint: [1.22, 1.14, 1.0], arid: 0.6, scrub: 0.42, scrub_tint: [0.034, 0.046, 0.026], forest: 0.15, conifer: 0.25,
        vegetation: &[("oak", 0.7), ("scots_pine", 0.6), ("pine", 0.3), ("fan_palm", 0.08), ("yucca", 0.1), ("bush", 1.6), ("pebbles", 2.0), ("twigs", 0.6), ("herb", 0.4)],
        stand: 0.6, open: 0.05, lush: Pole { scrub: 0.42, forest: 0.32, stones: -0.15, stand: 1.3, under: 1.6, open: 0.03, ..NP },
        sparse: Pole { scrub: -0.22, forest: -0.15, grass_cover: -0.20, stones: 0.30, bare_rock: 0.22, under: 0.5, rocks: 1.5, ..NP },
        other: Pole { scrub: -0.36, forest: -0.15, grass_cover: 0.35, grass_height: 0.25, stones: -0.20, under: 0.6, open: -0.03, ..NP }, old: NP,
        ..b("mediterranean_scrub", &["mediterranean", "chaparral", "maquis"], "evergreen scrub, dry grass, pale stony soil, scattered oaks and pines") },
    BiomeDef { temp: (0.84, 0.08), moist: (0.42, 0.08), grass_tint: [1.32, 1.06, 0.60], grass_cover: 0.85, grass_height: 1.5, bare: [0.36, 0.22, 0.12], arid: 0.35, forest: 0.06, conifer: 0.0,
        vegetation: &[("acacia", 1.0), ("baobab", 0.08), ("tallgrass", 1.5), ("pebbles", 1.0), ("twigs", 0.5)],
        stand: 0.35, open: 0.012, lush: Pole { grass_cover: 0.12, grass_height: 0.20, under: 1.6, open: -0.006, ..NP },
        sparse: Pole { grass_cover: -0.40, grass_height: -0.85, stones: 0.15, under: 0.4, open: -0.008, ..NP },
        other: Pole { forest: 0.22, scrub: 0.25, grass_height: -0.3, stand: 1.3, open: 0.035, under: 1.3, species: &[("acacia", 1.4), ("baobab", 1.8)], ..NP }, old: NP,
        ..b("savanna", &["savannah", "tropical_grassland"], "golden tall grass with flat-topped trees far apart, red earth") },
    BiomeDef { temp: (0.84, 0.08), moist: (0.60, 0.07), grass_tint: [1.26, 1.06, 0.64], grass_cover: 0.62, grass_height: 0.8, bare: [0.37, 0.27, 0.17], stones: 0.05, arid: 0.45, scrub: 0.14, scrub_tint: [0.078, 0.062, 0.042], forest: 0.5, conifer: 0.0,
        vegetation: &[("mahogany", 0.5), ("acacia", 1.0), ("fig", 0.15), ("baobab", 0.12), ("snag", 0.32), ("bush", 1.7), ("leaflitter", 2.6), ("twigs", 2.2), ("sapling", 1.6), ("herb", 0.4), ("tallgrass", 1.2), ("bunchgrass", 1.5), ("pebbles", 1.0)],
        stand: 0.72, open: 0.02, lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("tropical_dry_forest", &["monsoon_forest", "dry_forest"], "seasonal forest of low spreading trees over thorny thickets, leafless in the dry months") },
    BiomeDef { temp: (0.90, 0.10), moist: (0.88, 0.14), grass_tint: [0.55, 0.95, 0.50], grass_cover: 0.42, grass_height: 1.5, bare: [0.085, 0.055, 0.038], wet: 0.6, scrub: 0.5, scrub_tint: [0.018, 0.044, 0.015], forest: 1.0, conifer: 0.0,
        vegetation: &[("kapok", 0.5), ("mahogany", 1.2), ("fig", 0.8), ("fan_palm", 0.3), ("coconut_palm", 0.2), ("banana", 0.5), ("tree_fern", 0.6), ("bamboo", 0.4), ("fern", 3.0), ("bush", 2.0), ("sapling", 2.0), ("leaflitter", 1.6), ("twigs", 1.5), ("mushroom", 1.5), ("mosspad", 1.5), ("herb", 1.5)],
        lush: WOODS[0], sparse: WOODS[1], other: WOODS[2], old: WOODS[3],
        ..b("tropical_rainforest", &["rainforest", "jungle", "tropical"], "closed evergreen jungle on red clay, dripping wet") },
    BiomeDef { temp: (0.80, 0.14), moist: (0.06, 0.07), grass_cover: 0.02, grass_tint: [1.4, 1.0, 0.5], grass_height: 0.4, bare: [0.52, 0.36, 0.20], sand: 1.0, rock_tint: [1.35, 1.0, 0.72], arid: 1.0,
        vegetation: &[("date_palm", 0.04), ("acacia", 0.10), ("barrel_cactus", 0.4), ("prickly_pear", 0.3), ("yucca", 0.2), ("pebbles", 0.6)],
        stand: 0.0, open: 0.002, dunes: 1.0,
        lush: Pole { grass_cover: 0.10, scrub: 0.20, sand: -0.30, stones: 0.15, open: 0.045, under: 3.0, species: &[("acacia", 2.5), ("date_palm", 2.0)], ..NP },
        sparse: Pole { sand: -0.78, stones: 0.78, bare_rock: 0.22, scrub: 0.05, open: 0.006, rocks: 2.5, species: &[("date_palm", 0.0), ("acacia", 0.3)], ..NP },
        other: Pole { grass_cover: -0.02, open: -1.0, under: 0.0, rocks: 0.0, ..NP }, old: NP,
        ..b("hot_desert", &["desert", "sand_desert", "dunes", "erg"], "sand seas: dunes and rippled sand, almost nothing grows") },
    BiomeDef { temp: (0.70, 0.12), moist: (0.13, 0.06), grass_cover: 0.05, grass_tint: [1.4, 1.0, 0.5], grass_height: 0.4, bare: [0.40, 0.24, 0.15], sand: 0.35, stones: 0.8, bare_rock: 0.5, rock_tint: [1.45, 0.88, 0.62], arid: 1.0,
        vegetation: &[("saguaro", 0.3), ("barrel_cactus", 0.5), ("prickly_pear", 0.5), ("yucca", 0.3), ("pebbles", 4.0), ("sagebrush", 0.5), ("bunchgrass", 0.6)],
        stand: 0.0, open: 0.03, mesas: 0.75, lush: Pole { grass_cover: 0.12, scrub: 0.28, stones: -0.15, bare_rock: -0.25, open: 0.06, under: 2.0, ..NP },
        sparse: Pole { stones: -0.25, bare_rock: 0.42, sand: -0.20, open: -0.025, under: 0.3, ..NP },
        other: Pole { sand: 0.55, stones: -0.55, bare_rock: -0.42, open: -0.022, under: 0.4, rocks: 0.3, ..NP }, old: NP,
        ..b("rocky_desert", &["badlands", "hamada", "stone_desert"], "bare red rock, gravel plains and banded badlands") },
    BiomeDef { temp: (0.68, 0.10), moist: (0.24, 0.06), grass_tint: [1.40, 1.02, 0.56], grass_cover: 0.30, grass_height: 0.5, bare: [0.38, 0.27, 0.17], sand: 0.4, stones: 0.35, rock_tint: [1.25, 0.98, 0.78], arid: 0.85, scrub: 0.3, scrub_tint: [0.080, 0.082, 0.060], forest: 0.03,
        vegetation: &[("joshua_tree", 0.2), ("yucca", 0.7), ("prickly_pear", 0.5), ("acacia", 0.05), ("barrel_cactus", 0.2), ("pebbles", 3.0), ("twigs", 1.5), ("sagebrush", 2.0), ("bunchgrass", 2.0)],
        stand: 0.0, open: 0.07, mesas: 0.5, lush: Pole { grass_cover: 0.25, grass_height: 0.15, scrub: 0.30, stones: -0.10, open: 0.10, under: 1.8, species: &[("joshua_tree", 2.0), ("acacia", 3.0)], ..NP },
        sparse: Pole { grass_cover: -0.20, scrub: -0.20, stones: 0.32, bare_rock: 0.12, open: -0.04, under: 0.45, rocks: 1.6, ..NP },
        other: Pole { grass_cover: -0.28, scrub: -0.28, sand: 0.45, stones: -0.30, open: -0.065, under: 0.12, rocks: 0.3, ..NP }, old: NP,
        ..b("semi_arid_shrubland", &["shrubland", "scrub", "semi_desert", "outback"], "widely spaced shrubs and bunch grass on dusty ground") },
    BiomeDef { temp: (0.62, 0.07), moist: (0.20, 0.05), grass_tint: [1.40, 1.04, 0.58], grass_cover: 0.12, grass_height: 0.45, bare: [0.43, 0.23, 0.13], sand: 0.0, stones: 0.6, bare_rock: 0.45, rock_tint: [1.55, 0.84, 0.54], arid: 0.95, scrub: 0.18, scrub_tint: [0.076, 0.080, 0.058], forest: 0.02, conifer: 1.0,
        vegetation: &[("scots_pine", 0.15), ("yucca", 0.4), ("prickly_pear", 0.3), ("pebbles", 3.0), ("sagebrush", 2.0), ("bunchgrass", 1.2)],
        stand: 0.0, open: 0.04, mesas: 1.0, ..b("canyonlands", &["canyon_country", "mesa_country", "red_rock", "plateau_desert"], "red sandstone tablelands: mesas, buttes and stepped canyons, sagebrush and a few pines") },
    // ------------------------------------------------------------ azonal (see AZONAL for the order)
    BiomeDef { temp: (0.6, 0.45), moist: (0.6, 0.45), altitude: (0.0, 12.0), slope: (0.0, 5.0), coast: 12.0, grass_tint: [0.85, 1.08, 0.72], grass_cover: 0.9, grass_height: 1.3, bare: [0.19, 0.16, 0.11], wet: 0.4, pools: 0.10, forest: 0.4,
        vegetation: &[("willow", 1.0), ("birch", 0.3), ("maple", 0.2), ("tallgrass", 2.0), ("fern", 0.6), ("bush", 0.8), ("herb", 1.0), ("flower", 0.8), ("flower2", 0.8), ("pebbles", 1.5), ("twigs", 0.8), ("leaflitter", 0.8), ("sapling", 0.6)],
        stand: 1.0, open: 0.06, lush: Pole { forest: 0.45, stand: 1.3, under: 1.4, ..NP },
        sparse: Pole { forest: -0.35, grass_cover: -0.50, stones: 0.50, sand: 0.3, under: 0.4, open: -0.04, rocks: 1.8, ..NP },
        other: Pole { forest: -0.35, grass_height: 0.30, pools: 0.10, wet: 0.3, under: 1.3, open: -0.03, ..NP }, old: NP,
        ..b("river_floodplain", &["floodplain", "riparian"], "level ground along rivers and lakes: lush grass, willows, silt") },
    BiomeDef { temp: (0.65, 0.35), moist: (0.75, 0.3), altitude: (0.0, 6.0), slope: (0.0, 3.0), coast: 6.0, grass_tint: [0.82, 0.96, 0.50], grass_cover: 0.9, grass_height: 1.7, bare: [0.07, 0.065, 0.045], wet: 0.9, pools: 0.5, forest: 0.04,
        vegetation: &[("willow", 0.3), ("tallgrass", 3.0), ("turf", 1.0)],
        stand: 0.5, open: 0.01, lush: Pole { forest: 0.35, pools: -0.30, open: 0.05, under: 1.3, ..NP },
        sparse: Pole { pools: 0.35, grass_cover: -0.30, under: 0.5, open: -1.0, ..NP },
        other: Pole { grass_cover: -0.60, grass_height: -0.8, pools: 0.10, under: 0.2, open: -1.0, ..NP }, old: NP,
        ..b("marsh", &["wetland", "swamp", "fen"], "reeds and sedge standing in dark water and mud") },
    BiomeDef { temp: (0.25, 0.15), moist: (0.75, 0.3), altitude: (0.0, 6.0), slope: (0.0, 3.0), coast: 6.0, grass_tint: [1.0, 0.80, 0.46], grass_cover: 0.9, grass_height: 0.85, bare: [0.05, 0.04, 0.035], wet: 0.8, pools: 0.3, scrub: 0.4, scrub_tint: [0.058, 0.040, 0.028], forest: 0.02, conifer: 0.9,
        vegetation: &[("dwarf_birch", 0.3), ("scots_pine", 0.1), ("heather", 0.2), ("bunchgrass", 3.0), ("mosspad", 4.0)],
        stand: 0.3, open: 0.04, lush: Pole { scrub: 0.32, pools: -0.20, grass_height: 0.15, open: 0.10, under: 1.5, ..NP },
        sparse: Pole { pools: 0.32, scrub: -0.30, under: 0.5, open: -1.0, ..NP },
        other: Pole { scrub: -0.38, pools: -0.14, grass_cover: 0.10, under: 0.6, open: -0.03, species: &[("mosspad", 1.5)], ..NP }, old: NP,
        ..b("bog", &["peat_bog", "muskeg", "mire"], "cold waterlogged peat: sphagnum, cotton grass, black pools") },
    BiomeDef { temp: (0.6, 0.5), moist: (0.5, 0.5), altitude: (0.0, 3.5), slope: (0.0, 10.0), coast: 3.5, grass_cover: 0.05, grass_tint: [1.0, 1.0, 0.7], grass_height: 0.7, bare: [0.60, 0.52, 0.38], sand: 1.0,
        vegetation: &[("coconut_palm", 1.0), ("fan_palm", 0.15), ("pebbles", 2.5), ("twigs", 0.4)],
        stand: 0.0, open: 0.035, ..b("sandy_beach", &["beach", "shore"], "pale sand above the waterline") },
    BiomeDef { temp: (0.88, 0.14), moist: (0.6, 0.5), altitude: (0.0, 3.0), slope: (0.0, 6.0), coast: 3.0, grass_cover: 0.1, grass_tint: [0.7, 1.0, 0.6], bare: [0.10, 0.085, 0.06], wet: 1.0, pools: 0.8, forest: 0.9,
        vegetation: &[("mangrove", 2.0)],
        stand: 1.0, open: 0.45, ..b("mangrove", &["mangrove_coast", "swamp_coast"], "tropical tidal mud with stilt-rooted trees") },
    BiomeDef { temp: (0.4, 0.4), moist: (0.5, 0.5), altitude: (0.0, 6.0), slope: (0.0, 90.0), coast: 6.0, grass_cover: 0.25, grass_height: 0.5, bare: [0.20, 0.19, 0.17], stones: 1.0, bare_rock: 0.75, rock_tint: [0.85, 0.87, 0.90], wet: 0.3,
        vegetation: &[("pebbles", 5.0)],
        stand: 0.0, open: 0.0, ..b("rocky_coast", &["rocky_shore", "cliff_coast"], "wave-washed bedrock, boulders and shingle") },
    BiomeDef { temp: (0.7, 0.3), moist: (0.08, 0.10), altitude: (0.0, 600.0), slope: (0.0, 1.5), grass_cover: 0.0, bare: [0.78, 0.76, 0.72], sand: 1.0, rock_tint: [1.3, 1.25, 1.2], arid: 1.0,
        stand: 0.0, open: 0.0, ..b("salt_flat", &["salt_pan", "playa", "salar"], "dead-level white salt crust in desert basins") },
    BiomeDef { temp: (0.15, 0.2), moist: (0.5, 0.5), altitude: (900.0, 9000.0), grass_tint: [0.85, 0.80, 0.55], grass_cover: 0.3, grass_height: 0.3, bare: [0.20, 0.19, 0.18], stones: 0.9, bare_rock: 0.6, snow: 0.62, rock_tint: [0.95, 0.97, 1.02],
        vegetation: &[("dwarf_willow", 0.3), ("scots_pine", 0.05), ("pebbles", 4.0), ("mosspad", 1.0), ("herb", 0.3)],
        stand: 0.0, open: 0.01, lush: Pole { grass_cover: 0.45, grass_height: 0.20, stones: -0.45, bare_rock: -0.32, scrub: 0.12, under: 2.0, rocks: 0.5, ..NP },
        sparse: Pole { grass_cover: -0.22, stones: 0.10, bare_rock: -0.25, under: 0.3, rocks: 1.6, ..NP },
        other: Pole { grass_cover: -0.26, stones: -0.40, bare_rock: 0.36, under: 0.3, rocks: 0.5, ..NP }, old: NP,
        ..b("alpine", &["alpine_rock_and_snow", "alpine_rock", "mountain", "high_mountain"], "above the tree line: scree, bare rock, snowfields, thin turf") },
    BiomeDef { temp: (0.5, 0.5), moist: (0.5, 0.5), grass_cover: 0.03, grass_tint: [0.8, 1.0, 0.7], grass_height: 0.4, bare: [0.045, 0.040, 0.040], stones: 0.7, bare_rock: 1.0, rock_tint: [1.30, 1.20, 1.15], arid: 0.5, forest: 0.02,
        vegetation: &[("fern", 0.1), ("pebbles", 3.0)],
        stand: 0.0, open: 0.0, ..b("lava_field", &["lava", "volcanic", "volcanic_lava_field", "basalt"], "black basalt flows and cinders, the first ferns in the cracks") },
];

/// A planet's own climate rules. The poles are the ends of its spin axis, so the sun stands
/// overhead in a band round the equator; the tilt of that axis (the body's `axial_tilt`) decides how
/// much warmer the equator is than the poles. JSON: `{"temperature": 1, "contrast": 1, "wetness": 1}`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct ClimateRules {
    /// how warm the planet is as a whole: 1 = Earth-like, 0.8 an ice-age world, 1.3 a hothouse (0 to 2)
    pub temperature: f32,
    /// how much colder the poles are than the equator: 1 = Earth-like, 0 = the same everywhere (0 to 2)
    pub contrast: f32,
    /// how much rain falls: 1 = Earth-like, 0.5 a dry world, 1.5 a drenched one (0 to 2)
    pub wetness: f32,
    /// Showcase climate: 0 = biomes follow the planet's climate (the default). Above 0, the planet-wide
    /// bands are set aside and the climate varies over regions of about this many kilometres (from a
    /// fraction of it to several times it), every chosen biome getting a fair share of the land, so all of
    /// them are a short flight from anywhere. See `showcase_tm`.
    pub showcase_km: f32,
    /// Keep the engine's home look round the spawn: the climate there is that of the temperate broadleaf
    /// forest (cooler up the hills at half the usual rate, so the conifers come in from about 320 to 650 m, as on
    /// the forest planet), and gives way to the planet's own climate (latitude bands,
    /// rain belts, rain shadows) over the same border as a showcase (`showcase_far`, about 7 to 29 km out).
    /// For planets whose biomes follow their climate (`showcase_km` 0); the default world's Terra has it.
    pub home_forest: bool,
}

impl Default for ClimateRules {
    fn default() -> Self {
        ClimateRules { temperature: 1.0, contrast: 1.0, wetness: 1.0, showcase_km: 0.0, home_forest: false }
    }
}

impl ClimateRules {
    pub fn check(&self) -> Result<(), String> {
        for (n, v) in [("temperature", self.temperature), ("contrast", self.contrast), ("wetness", self.wetness)] {
            if !(v.is_finite() && (0.0..=2.0).contains(&v)) {
                return Err(format!("climate.{n} must be a number from 0 to 2 (1 = Earth-like), got {v}"));
            }
        }
        if !(self.showcase_km.is_finite() && (self.showcase_km == 0.0 || (0.5..=50.0).contains(&self.showcase_km))) {
            return Err(format!("climate.showcase_km must be 0 (biomes by climate) or 0.5 to 50 km, got {}", self.showcase_km));
        }
        Ok(())
    }
    /// Offset of the temperature scale (0 polar .. 1 equatorial).
    pub fn temp_offset(&self) -> f32 {
        (self.temperature - 1.0) * 0.5
    }
    /// Temperature lost from the equator to the pole. A planet standing upright has the steepest
    /// fall; the more its axis is tilted the more summer sun the poles get, and near 54 degrees
    /// the poles receive as much over a year as the equator.
    pub fn gradient(&self, tilt_deg: f32) -> f32 {
        self.contrast * (1.0 - (tilt_deg.abs().min(90.0) - 23.0) / 70.0).clamp(0.2, 1.35)
    }
    pub fn wet_offset(&self) -> f32 {
        (self.wetness - 1.0) * 0.35
    }
}

/// Number of zonal biomes at the head of `BIOMES`.
pub fn zonal_count() -> usize {
    BIOMES.len() - AZONAL.len()
}

/// Index of a biome by name or alias (case, spaces and dashes do not matter).
pub fn find(name: &str) -> Option<usize> {
    let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    BIOMES.iter().position(|b| b.name == n || b.aliases.contains(&n.as_str()))
}

/// The closest names to a misspelled one, for error messages.
fn suggest(name: &str) -> String {
    let n = name.to_ascii_lowercase();
    let mut hits: Vec<&str> = BIOMES.iter().filter(|b| b.name.contains(&n) || n.contains(b.name) || b.name.split('_').any(|w| n.contains(w) && w.len() > 3)).map(|b| b.name).collect();
    if hits.is_empty() {
        hits = BIOMES.iter().map(|b| b.name).collect();
    }
    hits.join(", ")
}

/// Which biomes a planet uses. JSON: `"all"`, one name, a list of names, or `{name: weight, ...}`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum BiomeSel {
    Name(String),
    List(Vec<String>),
    Weights(BTreeMap<String, f32>),
}

impl BiomeSel {
    /// Weight per entry of `BIOMES` (0 = not on this planet).
    pub fn weights(&self) -> Result<Vec<f32>, String> {
        let mut w = vec![0.0f32; BIOMES.len()];
        let mut set = |name: &str, v: f32| -> Result<(), String> {
            if name.eq_ignore_ascii_case("all") || name.eq_ignore_ascii_case("earth") {
                for x in w.iter_mut() {
                    *x = x.max(v);
                }
                return Ok(());
            }
            let i = find(name).ok_or_else(|| format!("unknown biome '{name}' (did you mean: {}?)", suggest(name)))?;
            if !(v.is_finite() && v >= 0.0) {
                return Err(format!("biome '{name}': the weight must be a number >= 0"));
            }
            w[i] += v;
            Ok(())
        };
        match self {
            BiomeSel::Name(n) => set(n, 1.0)?,
            BiomeSel::List(l) => {
                for n in l {
                    set(n, 1.0)?;
                }
            }
            BiomeSel::Weights(m) => {
                for (n, v) in m {
                    set(n, *v)?;
                }
            }
        }
        if w.iter().all(|x| *x <= 0.0) {
            return Err("no biome selected (give at least one name with a weight above 0, or \"all\")".into());
        }
        Ok(w)
    }

    /// Parse the console form: `forest:3 tundra:1 desert` or `all`.
    pub fn parse_words(words: &[&str]) -> Result<BiomeSel, String> {
        let mut m = BTreeMap::new();
        for w in words {
            let (n, v) = match w.split_once(':') {
                Some((n, v)) => (n, v.parse::<f32>().map_err(|_| format!("'{w}': the weight after ':' must be a number"))?),
                None => (*w, 1.0),
            };
            *m.entry(n.to_string()).or_insert(0.0) += v;
        }
        let sel = BiomeSel::Weights(m);
        sel.weights()?;
        Ok(sel)
    }
}

/// Species of a biome that the catalogue knows: (index into `known`, density). Unknown names are skipped.
pub fn resolve_species(biome: usize, known: &[&str]) -> Vec<(usize, f32)> {
    BIOMES[biome].vegetation.iter().filter_map(|(n, d)| known.iter().position(|k| k == n).map(|i| (i, *d))).collect()
}

/// What the ground and the plants are like at one place: a blend of biome rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiomeSample {
    pub grass_tint: Vec3,
    pub grass_cover: f32,
    pub bare: Vec3,
    pub sand: f32,
    pub rock_tint: Vec3,
    pub grass_height: f32,
    pub forest: f32,
    pub conifer: f32,
    pub snow: f32,
    pub wet: f32,
    pub stones: f32,
    pub bare_rock: f32,
    pub pools: f32,
    pub arid: f32,
    pub scrub_tint: Vec3,
    pub scrub: f32,
    /// `bare_rock` before a rocky coast's level land is given its turf (see `Climate::sample`): what a planet's towns
    /// are sited by, so that the look of the ground does not move them
    pub rock_share: f32,
}

impl BiomeSample {
    fn from_rows(v: &[Vec4]) -> Self {
        BiomeSample {
            grass_tint: v[0].truncate(),
            grass_cover: v[0].w,
            bare: v[1].truncate(),
            sand: v[1].w,
            rock_tint: v[2].truncate(),
            grass_height: v[2].w,
            forest: v[3].x,
            conifer: v[3].y,
            snow: v[3].z,
            wet: v[3].w,
            stones: v[4].x,
            bare_rock: v[4].y,
            pools: v[4].z,
            arid: v[4].w,
            scrub_tint: v[5].truncate(),
            scrub: v[5].w,
            rock_share: v[4].y,
        }
    }
}

fn rows_of(d: &BiomeDef) -> [Vec4; LUT_VEC4] {
    [
        Vec4::new(d.grass_tint[0], d.grass_tint[1], d.grass_tint[2], d.grass_cover),
        Vec4::new(d.bare[0], d.bare[1], d.bare[2], d.sand),
        Vec4::new(d.rock_tint[0], d.rock_tint[1], d.rock_tint[2], d.grass_height),
        Vec4::new(d.forest, d.conifer, d.snow, d.wet),
        Vec4::new(d.stones, d.bare_rock, d.pools, d.arid),
        Vec4::new(d.scrub_tint[0], d.scrub_tint[1], d.scrub_tint[2], d.scrub),
    ]
}

/// The climate fields at a point: temperature, moisture, and two masks for the azonal biomes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClimatePoint {
    /// 0 polar .. 1 equatorial, colder with height
    pub temp: f32,
    /// 0 arid .. 1 drenched
    pub moist: f32,
    /// patches where lava fields lie (noise, -1..1)
    pub lava: f32,
    /// local variation used by shores, basins and wetlands (noise, -1..1)
    pub local: f32,
    /// how much of a river delta's fan the place is, 0..1 (`River::delta`; 0 where the caller does not know it).
    /// On the GPU it is g_delta, which the terrain sets.
    pub delta: f32,
}

/// A planet's compiled biome placement. Twin of the `clim*`/`lut` data in shaders/planet.wgsl.
#[derive(Clone, Debug)]
pub struct Climate {
    pub sel: BiomeSel,
    /// weight per entry of `BIOMES`
    pub weights: Vec<f32>,
    /// temperature lost per metre above the sea
    pub lapse: f32,
    pub temp_kn: (i32, u32),
    pub moist_kn: (i32, u32),
    /// how far upwind (metres) the ground is looked at for the rain shadow
    pub shadow_d: f32,
    /// the planet's own rules and what follows from them (see `ClimateRules`)
    pub rules: ClimateRules,
    pub tilt: f32,
    pub t0: f32,
    pub grad: f32,
    pub wet0: f32,
    /// 1 where the azonal biome of that row is on this planet
    pub azonal: [f32; AZONAL.len()],
    /// 1 = the showcase climate (`ClimateRules::showcase_km`), 0 = the planet's own climate
    pub showcase: f32,
    /// the showcase only round this site (body-space unit vector, the body's spawn): beyond about 25 to 65 km
    /// the planet's own climate takes over (`showcase_far`). None = the showcase covers the planet.
    pub home: Option<Vec3>,
    /// With `ClimateRules::home_forest`: the (temperature at sea level, moisture) held round `home`, in steps of
    /// 1/255 (they travel to the GPU as two bytes, see `gpu_showcase`)
    pub home_tm: Option<(f32, f32)>,
    /// noise wavelengths of the planet's own climate (temperature, moisture), for the land beyond the showcase
    pub far_temp_kn: (i32, u32),
    pub far_moist_kn: (i32, u32),
    /// The showcase's table is shared out evenly, so a few of its cells hold other biomes than the planet's
    /// own climate puts there (alpine rock in the boreal cells, prairie in the polar desert). Beyond the
    /// showcase, a climate falling in such a cell is moved to the nearest cell of the biome the planet's own
    /// table has there: (from cell, to cell), the cells with the most land first, at most `FAR_REMAP`.
    pub far_remap: [(u8, u8); FAR_REMAP],
    /// zonal biome of each climate cell (index into `BIOMES`)
    pub cell_biome: [u8; GRID * GRID],
    /// `LUT_CELLS` x `LUT_VEC4` values: the climate cells row by row (moisture major), then the azonal rows
    pub lut: Vec<Vec4>,
    /// `LUT_CELLS` x `VARY_VEC4` values: the variants of each cell's biome (`vary_rows`), times the `variation` dial
    pub vary: Vec<Vec4>,
}

/// A sine drawn with two parabolas (the shader pays for the variant fields at every pixel). Twin of vary_wave
/// in planet.wgsl.
fn vary_wave(x: f32) -> f32 {
    let t = x * 0.15915494;
    let u = 2.0 * (t - t.floor()) - 1.0;
    -4.0 * u * (1.0 - u.abs())
}

/// The body whose heights are counted when the biomes are shared out. On a simulated planet that is the land as its map
/// lifts it, without the crests: a new shape of a summit must not move a forest on the other side of the world.
fn census_body(body: &BodyData) -> std::borrow::Cow<'_, BodyData> {
    if body.geo.is_none() || body.crest == 0.0 {
        return std::borrow::Cow::Borrowed(body);
    }
    let mut plain = body.clone();
    plain.crest = 0.0;
    std::borrow::Cow::Owned(plain)
}

impl Climate {
    /// Compile a selection for `body` (whose terrain must already be compiled: the placement is
    /// balanced against the land this planet really has).
    pub fn build(body: &BodyData, sel: &BiomeSel, rules: &ClimateRules, tilt: f32) -> Result<Climate, String> {
        let weights = sel.weights()?;
        rules.check()?;
        let nz = zonal_count();
        let r = body.radius as f32;
        let mut c = Climate {
            sel: sel.clone(),
            weights: weights.clone(),
            lapse: 1.0 / 2600.0,
            temp_kn: wavelength_to_kn((r * 0.40).max(4000.0)),
            moist_kn: wavelength_to_kn((r * 0.60).max(6000.0)),
            shadow_d: (r * 0.03).max(2500.0),
            rules: *rules,
            tilt,
            t0: rules.temp_offset(),
            grad: rules.gradient(tilt),
            wet0: rules.wet_offset(),
            azonal: [0.0; AZONAL.len()],
            showcase: if rules.showcase_km > 0.0 { 1.0 } else { 0.0 },
            home: None,
            home_tm: None,
            far_temp_kn: wavelength_to_kn((r * 0.40).max(4000.0)),
            far_moist_kn: wavelength_to_kn((r * 0.60).max(6000.0)),
            far_remap: [(0, 0); FAR_REMAP],
            cell_biome: [0; GRID * GRID],
            lut: vec![Vec4::ZERO; LUT_CELLS * LUT_VEC4],
            vary: vec![Vec4::ZERO; LUT_CELLS * VARY_VEC4],
        };
        if c.showcase > 0.0 {
            let km = rules.showcase_km * 1000.0;
            c.temp_kn = wavelength_to_kn(km * 6.0);
            c.moist_kn = wavelength_to_kn(km * 4.5);
            c.lapse = SHOWCASE_LAPSE;
        }
        if body.earth || body.geo.is_some() {
            // the Earth map's biomes already know the mountains: only the height above the map's own is colder
            c.lapse = crate::earth::LAPSE;
        }
        for (k, name) in AZONAL.iter().enumerate() {
            let i = find(name).expect("azonal biome in the table");
            c.azonal[k] = if weights[i] > 0.0 { 1.0 } else { 0.0 };
        }
        let mut zonal: Vec<usize> = (0..nz).filter(|i| weights[*i] > 0.0).collect();
        // the showcase world has few mountains high enough for the alpine rule, so alpine rock and snow
        // also takes its share of the cold climates (which the cold of the hills reaches first)
        if c.showcase > 0.0 && !zonal.is_empty() && let Some(a) = find("alpine").filter(|a| weights[*a] > 0.0) {
            zonal.push(a);
        }
        // A planet of azonal biomes only (a lava world, a salt world) still needs something under them.
        let zonal: Vec<usize> = if zonal.is_empty() {
            let first = (nz..BIOMES.len()).find(|i| weights[*i] > 0.0).unwrap();
            for k in 0..AZONAL.len() {
                if find(AZONAL[k]) == Some(first) {
                    c.azonal[k] = 2.0; // everywhere
                }
            }
            vec![find("rocky_desert").unwrap()]
        } else {
            zonal
        };
        // How much land each climate cell holds on this planet.
        let census = census_body(body);
        let mut land = [0.0f32; GRID * GRID];
        let mut rng = procgen::Rng::new(body.seed as u64 ^ 0xb10e);
        let mut total = 0.0;
        for _ in 0..4000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            let dir = DVec3::new(s * a.cos(), z, s * a.sin());
            let p = WPos::from_d(dir * body.radius);
            let h = census.height_base(p, dir.as_vec3());
            if body.has_water && h < body.sea_level {
                continue;
            }
            let cp = c.point(body, p, dir.as_vec3(), h);
            let ix = ((cp.temp * GRID as f32) as usize).min(GRID - 1);
            let iy = ((cp.moist * GRID as f32) as usize).min(GRID - 1);
            land[iy * GRID + ix] += 1.0;
            total += 1.0;
        }
        if total < 1.0 {
            land = [1.0; GRID * GRID];
            total = (GRID * GRID) as f32;
        }
        // Each cell goes to the selected biome whose climate is nearest; a bias per biome is then
        // adjusted until the land areas follow the weights (a biome that is not selected simply
        // never wins, so its climate is taken over by the nearest one that is).
        let wsum: f32 = zonal.iter().map(|i| weights[*i]).sum();
        let mut bias = vec![0.0f32; zonal.len()];
        let assign = |bias: &[f32], cells: &mut [u8; GRID * GRID]| {
            for iy in 0..GRID {
                for ix in 0..GRID {
                    let (t, m) = ((ix as f32 + 0.5) / GRID as f32, (iy as f32 + 0.5) / GRID as f32);
                    let mut best = (f32::MAX, 0usize);
                    for (k, i) in zonal.iter().enumerate() {
                        let d = &BIOMES[*i];
                        let (dt, dm) = ((t - d.temp.0) / 0.25, (m - d.moist.0) / 0.25);
                        let s = dt * dt + dm * dm - bias[k];
                        if s < best.0 {
                            best = (s, *i);
                        }
                    }
                    cells[iy * GRID + ix] = best.1 as u8;
                }
            }
        };
        // "all" keeps every biome in its natural climate; a chosen mix is balanced to its weights,
        // but a biome is never pushed far outside its own climate (the bias is limited)
        // (the showcase climate always balances: its point is to show every biome as much as the others)
        let natural = c.showcase == 0.0 && matches!(sel, BiomeSel::Name(n) if n.eq_ignore_ascii_case("all"));
        for it in 0..if natural { 0 } else { 60 } {
            assign(&bias, &mut c.cell_biome);
            let rate = 0.6 / (1.0 + it as f32 * 0.08);
            for (k, i) in zonal.iter().enumerate() {
                let area: f32 = (0..GRID * GRID).filter(|j| c.cell_biome[*j] as usize == *i).map(|j| land[j]).sum::<f32>() / total;
                bias[k] = (bias[k] + rate * (weights[*i] / wsum - area)).clamp(-1.0, 1.0);
            }
        }
        assign(&bias, &mut c.cell_biome);
        if c.showcase > 0.0 {
            c.share_cells(&zonal, &weights, &land);
        }
        for j in 0..GRID * GRID {
            let rows = rows_of(&BIOMES[c.cell_biome[j] as usize]);
            c.lut[j * LUT_VEC4..(j + 1) * LUT_VEC4].copy_from_slice(&rows);
        }
        for (k, name) in AZONAL.iter().enumerate() {
            let rows = rows_of(&BIOMES[find(name).unwrap()]);
            let j = GRID * GRID + k;
            c.lut[j * LUT_VEC4..(j + 1) * LUT_VEC4].copy_from_slice(&rows);
        }
        c.set_variation(None);
        Ok(c)
    }

    /// Plan `far_remap` for `body` (whose climate this is): the cells where the planet's own table differs
    /// from the showcase's, the ones with the most land under the planet's own climate first.
    pub fn plan_far_remap(&self, body: &BodyData) -> [(u8, u8); FAR_REMAP] {
        let mut out = [(0u8, 0u8); FAR_REMAP];
        let Ok(nat) = Climate::build(body, &self.sel, &ClimateRules { showcase_km: 0.0, ..self.rules }, self.tilt) else { return out };
        let census = census_body(body);
        let mut land = [0.0f32; GRID * GRID];
        let mut rng = procgen::Rng::new(body.seed as u64 ^ 0xfa2);
        for _ in 0..4000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            let dir = DVec3::new(s * a.cos(), z, s * a.sin());
            let p = WPos::from_d(dir * body.radius);
            let h = census.height_base(p, dir.as_vec3());
            if body.has_water && h < body.sea_level {
                continue;
            }
            // (this climate with its home but no moves yet: the planet's own climate beyond the showcase)
            let cp = self.point(body, p, dir.as_vec3(), h);
            let ix = ((cp.temp * GRID as f32) as usize).min(GRID - 1);
            let iy = ((cp.moist * GRID as f32) as usize).min(GRID - 1);
            land[iy * GRID + ix] += 1.0;
        }
        let mut diff: Vec<usize> = (0..GRID * GRID).filter(|j| land[*j] > 0.0 && nat.cell_biome[*j] != self.cell_biome[*j]).collect();
        diff.sort_by(|a, b| land[*b].total_cmp(&land[*a]));
        let mut n = 0;
        for j in diff {
            let (x, y) = ((j % GRID) as i32, (j / GRID) as i32);
            let to = (0..GRID * GRID).filter(|k| self.cell_biome[*k] == nat.cell_biome[j]).min_by_key(|k| ((*k % GRID) as i32 - x).pow(2) + ((*k / GRID) as i32 - y).pow(2));
            if let (Some(k), true) = (to, n < FAR_REMAP) {
                out[n] = (j as u8, k as u8);
                n += 1;
            }
        }
        out
    }

    /// The climate held round the home site with `ClimateRules::home_forest`, in the temperate broadleaf forest's cell
    /// of this planet's table nearest the middle of that biome's own envelope (None if the planet has no such
    /// cell): at the warm end of the part of the cell that is the forest alone (`sample` blends over the middle
    /// half between cells), so that the hills round the spawn stay broadleaf woods to about 320 m above the sea and
    /// mix with the conifers of the next cell to about 650 m (the home forest cools at half the lapse); and between two such cells if the wetter one is
    /// forest too.
    pub fn plan_home_tm(&self) -> Option<(f32, f32)> {
        let f = find("temperate_broadleaf_forest")?;
        let d = &BIOMES[f];
        let g = GRID as f32;
        let j = (0..GRID * GRID).filter(|j| self.cell_biome[*j] as usize == f).min_by(|a, b| {
            let e = |j: usize| ((j % GRID) as f32 + 0.5 - d.temp.0 * g).powi(2) + ((j / GRID) as f32 + 0.5 - d.moist.0 * g).powi(2);
            e(*a).total_cmp(&e(*b))
        })?;
        let q = |v: f32| (v * 255.0).round() / 255.0;
        let up = j / GRID + 1 < GRID && self.cell_biome[j + GRID] as usize == f;
        Some((q(((j % GRID) as f32 + 0.75) / g), q(((j / GRID) as f32 + if up { 1.0 } else { 0.5 }) / g)))
    }

    /// The four spare words of the GPU body block that carry `far_remap` (two moves of 12 bits per word).
    pub fn gpu_far_remap(&self) -> [u32; 4] {
        let e = |i: usize| self.far_remap[i].0 as u32 | (self.far_remap[i].1 as u32) << 6;
        std::array::from_fn(|w| e(2 * w) | e(2 * w + 1) << 16)
    }

    /// The showcase climate's lane of the GPU body block (`tint_b`, which only bodies without plants use
    /// for their colours): xyz the home site, w = mode (0 the planet's climate, 1 showcase everywhere,
    /// 2 showcase round the home site) + 4 x the far noise wavelengths (k index | n << 2, temperature then
    /// moisture, 7 bits each), an integer that a float holds exactly.
    /// Mode 3 is the home forest (`ClimateRules::home_forest`): + 4 x (temperature | moisture << 8) in 255ths.
    pub fn gpu_showcase(&self) -> [f32; 4] {
        if self.showcase == 0.0 {
            return match (self.home, self.home_tm) {
                (Some(h), Some((t, m))) => [h.x, h.y, h.z, (3 + 4 * ((t * 255.0).round() as u32 | ((m * 255.0).round() as u32) << 8)) as f32],
                _ => [0.0; 4],
            };
        }
        let Some(h) = self.home else { return [0.0, 0.0, 0.0, 1.0] };
        let kn = |(k, n): (i32, u32)| ((k as u32 - 1) / 2) | n.min(31) << 2;
        [h.x, h.y, h.z, (2 + 4 * (kn(self.far_temp_kn) | kn(self.far_moist_kn) << 7)) as f32]
    }

    /// Index into `BIOMES` of the biome whose row a table cell holds.
    fn biome_of_cell(&self, j: usize) -> usize {
        let nz = GRID * GRID;
        if j < nz { self.cell_biome[j] as usize } else { find(AZONAL[j - nz]).unwrap() }
    }

    /// Fills the variant table for a `flora` block's `variation` dial (1 without one, 0 = one look per biome).
    pub fn set_variation(&mut self, f: Option<&Flora>) {
        for j in 0..LUT_CELLS {
            let i = self.biome_of_cell(j);
            let k = f.map(|f| f.per[i].as_ref().unwrap_or(&f.base).variation).unwrap_or(1.0);
            self.vary[j * VARY_VEC4..(j + 1) * VARY_VEC4].copy_from_slice(&vary_rows(&BIOMES[i], k));
        }
    }

    /// How much of each variant of the biome rules a place: (lush, sparse, other, old), each 0 to 1.
    /// Two slow fields the climate already carries (the local variation, 2.7 km and finer, and the
    /// lava fields' noise, 4.7 km and finer) span a warped map of the land; two wave patterns laid over
    /// that map cut it into irregular patches some 400 m to 1.5 km across. The first runs from sparse
    /// to lush, the second from old stands to country of the other kind, which takes the place over.
    /// About a fifth of the land goes to each of lush, sparse and other, a quarter stays the plain biome.
    /// Twin of `variant_weights` in planet.wgsl (which has no use for the fourth).
    pub fn variant(cp: ClimatePoint) -> [f32; 4] {
        // (the lava noise also places the lava fields, where it is high: it is folded often enough here that every
        // variant has its share of the land around a lava field and inside it. The numbers were searched for that.)
        let s1 = vary_wave(cp.local * 4.0 + 1.4) * vary_wave(cp.lava * 7.0 + 7.07);
        let s2 = vary_wave(cp.lava * 7.0 + 0.9) * vary_wave(cp.local * 3.2 + 3.0);
        let other = smoothstep(0.30, 0.50, s2);
        let lush = smoothstep(0.12, 0.32, s1) * (1.0 - other);
        let sparse = smoothstep(0.22, 0.42, -s1) * (1.0 - other);
        [lush, sparse, other, smoothstep(0.25, 0.45, -s2)]
    }

    fn vary_cell(&self, j: usize) -> [Vec4; VARY_VEC4] {
        let mut o = [Vec4::ZERO; VARY_VEC4];
        o.copy_from_slice(&self.vary[j * VARY_VEC4..(j + 1) * VARY_VEC4]);
        o
    }

    /// What the variants add to the ground of table cell `j` for the weights `vw`: (grass cover, grass
    /// height, forest, scrub), (sand, stones, bare rock, pools) and the wetness.
    fn vary_add(&self, j: usize, vw: [f32; 4]) -> (Vec4, Vec4, Vec2) {
        let r = self.vary_cell(j);
        let (side, ws) = if vw[1] > 0.0 { (2, vw[1]) } else { (0, vw[0]) };
        (r[side] * ws + r[4] * vw[2], r[side + 1] * ws + r[5] * vw[2], Vec2::new(r[6].x * vw[0] + r[6].y * vw[1] + r[6].z * vw[2], r[6].w))
    }

    /// The plants of the variants at a place: `zonal` and `w` as for `stand`, `vw` from `variant`,
    /// `k` the `variation` dial there.
    pub fn vary_at(&self, zonal: usize, w: &[f32; AZONAL.len()], vw: [f32; 4], k: f32) -> VaryAt {
        // (the azonal biome that rules the spot has its own variants; elsewhere the zonal one's)
        let nz = zonal_count();
        let biome = w.iter().enumerate().filter(|(_, x)| **x > 0.5).max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, _)| nz + i).unwrap_or(zonal);
        let p = poles_of(&BIOMES[biome]);
        let mut v = VaryAt { biome, w: vw.map(|x| x * k), ..VaryAt::NONE };
        for i in 0..4 {
            let x = v.w[i];
            if x > 0.0 {
                v.stand *= (1.0 + (p[i].stand - 1.0) * x).max(0.0);
                v.under *= (1.0 + (p[i].under - 1.0) * x).max(0.0);
                v.rocks *= (1.0 + (p[i].rocks - 1.0) * x).max(0.0);
                v.size *= (1.0 + (p[i].size - 1.0) * x).max(0.3);
                v.open += p[i].open * x;
            }
        }
        v
    }

    /// Share of a species among the trees and tall plants a biome lists (for lone plants a variant adds).
    pub fn lone_share(biome: usize, species: &str) -> f32 {
        let d = &BIOMES[biome];
        let all: f32 = d.vegetation.iter().filter(|(n, _)| !COVER_KINDS.contains(n)).map(|(_, x)| *x).sum();
        let own = d.vegetation.iter().find(|(n, _)| *n == species).map(|(_, x)| *x).unwrap_or(0.0);
        if all > 0.0 { own / all } else { 0.0 }
    }

    /// The showcase climate's table: every chosen biome gets about its share of the land (by weight),
    /// in the cells nearest its own climate, so neighbouring regions are still climates that meet on
    /// Earth. Cells are handed out nearest pair first while a biome is under its share; cells left over
    /// go to the nearest biome that is furthest under it.
    fn share_cells(&mut self, zonal: &[usize], weights: &[f32], land: &[f32; GRID * GRID]) {
        let total: f32 = land.iter().sum::<f32>().max(1e-6);
        let wsum: f32 = zonal.iter().map(|i| weights[*i]).sum::<f32>().max(1e-6);
        let quota: Vec<f32> = zonal.iter().map(|i| weights[*i] / wsum * total).collect();
        let dist = |j: usize, i: usize| {
            let (t, m) = (((j % GRID) as f32 + 0.5) / GRID as f32, ((j / GRID) as f32 + 0.5) / GRID as f32);
            let d = &BIOMES[i];
            ((t - d.temp.0) / 0.25).powi(2) + ((m - d.moist.0) / 0.25).powi(2)
        };
        let mut pairs: Vec<(f32, usize, usize)> = vec![];
        for j in 0..GRID * GRID {
            for (k, i) in zonal.iter().enumerate() {
                pairs.push((dist(j, *i), j, k));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut got = vec![0.0f32; zonal.len()];
        let mut owner: [Option<usize>; GRID * GRID] = [None; GRID * GRID];
        // a biome first claims the one cell nearest its climate that has land, so none is left out
        for (k, i) in zonal.iter().enumerate() {
            if let Some(j) = (0..GRID * GRID).filter(|j| owner[*j].is_none() && land[*j] > 0.0).min_by(|a, b| dist(*a, *i).total_cmp(&dist(*b, *i))) {
                owner[j] = Some(k);
                got[k] += land[j];
            }
        }
        for (_, j, k) in &pairs {
            if owner[*j].is_none() && land[*j] > 0.0 && got[*k] + land[*j] * 0.5 <= quota[*k] {
                owner[*j] = Some(*k);
                got[*k] += land[*j];
            }
        }
        for j in 0..GRID * GRID {
            if owner[j].is_none() {
                let k = (0..zonal.len()).min_by(|a, b| (dist(j, zonal[*a]) + 4.0 * got[*a] / quota[*a].max(1e-6)).total_cmp(&(dist(j, zonal[*b]) + 4.0 * got[*b] / quota[*b].max(1e-6)))).unwrap();
                owner[j] = Some(k);
                got[k] += land[j];
            }
            self.cell_biome[j] = zonal[owner[j].unwrap()] as u8;
        }
    }

    /// Climate at `p` (a point on the datum sphere of `body`, `up` = its direction, `h` = terrain height).
    /// Twin of `climate_point` in planet.wgsl.
    ///
    /// Temperature falls with latitude and height. Moisture follows the planet's rain belts (wet
    /// equator, dry subtropics, wet mid-latitudes, dry poles), one continent-sized noise, the
    /// lowlands by the sea, and the wind: where the ground upwind stands higher than here the air
    /// has lost its rain (rain shadow), where the ground rises towards the wind it rains more.
    /// The wind blows along the latitude: from the east in the tropics and at the poles, from the
    /// west between. Noise from 32 km down to 400 m then frays every border.
    pub fn point(&self, body: &BodyData, p: WPos, up: Vec3, h: f32) -> ClimatePoint {
        let seed = body.seed;
        let alt = (h - body.zero_level()).max(0.0);
        let lat = up.y.abs();
        let d1 = fbm3(p, 5, 14, 3, seed ^ 0xc3);
        let d2 = fbm3(p, 3, 13, 3, seed ^ 0xc4);
        let d3 = fbm3(p, 1, 15, 4, seed ^ 0xc6);
        let cl = (1.0 - lat * lat).max(0.0).sqrt();
        let wind = 3.0 * cl - 4.0 * cl * cl * cl;
        let east = Vec3::new(up.z, 0.0, -up.x);
        // (a simulated planet's rain has met its mountains already)
        let hu = if body.geo.is_some() { h } else { body.height_macro(p.add(east * (-wind * self.shadow_d)), up) }.max(body.zero_level());
        let hh = h.max(body.zero_level());
        let lee = smoothstep(120.0, 600.0, hu - hh) * (wind.abs() * 2.0).min(1.0);
        let lift = smoothstep(100.0, 500.0, hh - hu) * (wind.abs() * 2.0).min(1.0);
        let nt = fbm3(p, self.temp_kn.0, self.temp_kn.1, 3, seed ^ 0xc1);
        let nm = fbm3(p, self.moist_kn.0, self.moist_kn.1, 4, seed ^ 0xc2);
        let mut far = 0.0;
        let (temp, moist) = if self.showcase > 0.0 {
            // (a simulated planet keeps Earth's lapse for its alpine rule; its showcase cools as fast as any)
            let mut tm = showcase_tm(nt, nm, d1, d2, d3, alt, if body.geo.is_some() { SHOWCASE_LAPSE } else { self.lapse });
            if let Some(h) = self.home {
                let w = showcase_far((up - h).length() * body.radius as f32, nt, d1);
                far = w;
                if w > 0.0 && body.geo.is_none() {
                    let ntf = fbm3(p, self.far_temp_kn.0, self.far_temp_kn.1, 3, seed ^ 0xc1);
                    let nmf = fbm3(p, self.far_moist_kn.0, self.far_moist_kn.1, 4, seed ^ 0xc2);
                    let f = far_remap(far_tm(lat.min(1.0).asin() * 0.63661977, alt, ntf, nmf, d1, d2, d3, lee, lift, self.t0, self.grad, self.wet0), &self.far_remap);
                    // (the temperature turns first: no ice and snow from a cold showcase region left in a hot land)
                    tm = (tm.0 + (f.0 - tm.0) * w.sqrt(), tm.1 + (f.1 - tm.1) * w);
                }
            }
            tm
        } else {
            let tm = self.planet_tm(lat, alt, nt, nm, [d1, d2, d3], lee, lift);
            // (the home forest: its climate round the spawn, the planet's own beyond)
            match (self.home, self.home_tm) {
                (Some(h), Some(hm)) => {
                    let w = showcase_far((up - h).length() * body.radius as f32, nt, d1);
                    let hm = (hm.0 - alt * self.lapse * 0.5, hm.1);
                    // (and lava fields and salt pans as rare as beyond a showcase: this is an Earth)
                    far = 1.0;
                    (hm.0 + (tm.0 - hm.0) * w.sqrt(), hm.1 + (tm.1 - hm.1) * w)
                }
                _ => tm,
            }
        };
        // (a body drawn from the Earth map takes its climate from the map's biomes, see earth.rs)
        // (and a simulated planet's from its own winds and rain, see geology.rs; lava fields and salt pans are as rare as on Earth)
        let (temp, moist) = if let Some(m) = &body.geo {
            let g = m.at(p, up, true);
            let (t, m) = crate::earth::earth_tm(g.e, alt, d1, d2, d3);
            let f = (t + self.t0, crate::geomap::damp(&g, m + self.wet0));
            if self.showcase > 0.0 {
                // (the showcase round the spawn, greener by its rivers too; the planet's own climate beyond)
                let f = if far > 0.0 { far_remap(f, &self.far_remap) } else { f };
                let moist = crate::geomap::damp(&g, moist);
                (temp + (f.0 - temp) * far.sqrt(), moist + (f.1 - moist) * far)
            } else {
                far = 1.0;
                f
            }
        } else if body.earth { far = 0.0; crate::earth::earth_tm(crate::earth::sample(up), alt, d1, d2, d3) } else { (temp, moist) };
        ClimatePoint { temp: temp.clamp(0.0, 1.0), moist: moist.clamp(0.0, 1.0), lava: fbm3(p, 7, 15, 3, seed ^ 0xc5) - FAR_LAVA * far + body.volcano_lava(p), local: d2 - FAR_LOCAL * far, delta: Default::default() }
    }

    /// The planet's own climate: latitude bands, rain belts, the lowlands and the rain shadow (see `point`).
    /// Twin of `planet_tm` in planet.wgsl.
    #[allow(clippy::too_many_arguments)]
    fn planet_tm(&self, lat: f32, alt: f32, nt: f32, nm: f32, [d1, d2, d3]: [f32; 3], lee: f32, lift: f32) -> (f32, f32) {
        let temp = 1.0 + self.t0 - lat.powf(1.4) * 1.02 * self.grad - alt * self.lapse + 0.05 * nt + 0.04 * d3 + 0.035 * d1;
        let moist = 0.5 + self.wet0 + 0.36 * nm + 0.26 * (lat * 8.6).cos() + 0.08 * (1.0 - smoothstep(0.0, 80.0, alt)) - 0.07 * d3 - 0.30 * lee + 0.10 * lift + 0.04 * d2;
        (temp, moist)
    }

    /// Latitude (degrees) at sea level where the mean temperature falls to `t`; None if it never does.
    pub fn latitude_of(&self, t: f32) -> Option<f32> {
        let s = ((1.0 + self.t0 - t) / (1.02 * self.grad.max(1e-4))).max(0.0).powf(1.0 / 1.4);
        (s <= 1.0).then(|| s.asin().to_degrees())
    }

    /// The rules and what they mean, for `get_body` and the `planet climate` command.
    pub fn describe(&self) -> serde_json::Value {
        let band = |t: f32| self.latitude_of(t).map(|l| serde_json::json!((l * 10.0).round() / 10.0)).unwrap_or(serde_json::Value::Null);
        let txt = |t: f32| self.latitude_of(t).map(|l| format!("{l:.0}")).unwrap_or_else(|| "-".into());
        serde_json::json!({
            "tilt": self.tilt, "temperature": self.rules.temperature, "contrast": self.rules.contrast, "wetness": self.rules.wetness, "showcase_km": self.rules.showcase_km,
            "equator_to_pole_gradient": self.grad,
            "poles": "the ends of the spin axis (body +Y and -Y); latitude is measured from the equator between them",
            "bands_deg_latitude_at_sea_level": {"tropics_end": band(0.75), "temperate_begins": band(0.60), "boreal_begins": band(0.33), "tundra_begins": band(0.20), "ice_begins": band(0.08)},
            "rain_belts": "wet at the equator, dry near 21 degrees, wet near 47, dry at the poles; mountains throw a rain shadow downwind (trade winds from the east below 30 degrees, westerlies to 60)",
            "summary": format!("tilt {:.1} deg, temperature {:.2}, contrast {:.2}, wetness {:.2}: tropics to {} deg, temperate from {} deg, boreal from {} deg, tundra from {} deg, ice from {} deg (sea level, both hemispheres)",
                self.tilt, self.rules.temperature, self.rules.contrast, self.rules.wetness, txt(0.75), txt(0.60), txt(0.33), txt(0.20), txt(0.08)),
        })
    }

    fn cell(&self, j: usize) -> [Vec4; LUT_VEC4] {
        let mut o = [Vec4::ZERO; LUT_VEC4];
        o.copy_from_slice(&self.lut[j * LUT_VEC4..(j + 1) * LUT_VEC4]);
        o
    }

    /// Weights of the azonal rows at a place, in `AZONAL` order. Twin of `azonal_weights` in planet.wgsl.
    pub fn azonal_weights(&self, cp: ClimatePoint, alt: f32, slope: f32) -> [f32; AZONAL.len()] {
        let flat = 1.0 - smoothstep(0.012, 0.045, slope);
        let low = alt + cp.local * 2.0;
        // wetlands: level ground just above the water table, or level hollows where it rains nearly every day
        let mire = (1.0 - smoothstep(3.5, 8.0, low)).max(smoothstep(0.80, 0.92, cp.moist) * smoothstep(0.10, 0.40, cp.local)) * flat * smoothstep(0.38, 0.52, cp.moist);
        // a river delta (cp.delta): reed marsh in temperate places, mangroves in warm wet ones, and in the cold or
        // the dry neither (the ground is bare mud, see `sample`); no beach, willows, peat, rocky shore or lava on it
        let dl = cp.delta;
        let r = [
            (1.0 - smoothstep(7.0, 14.0, low)) * flat * smoothstep(0.25, 0.35, cp.temp) * (1.0 - dl),
            (mire * smoothstep(0.32, 0.42, cp.temp)).max(dl * smoothstep(0.32, 0.42, cp.temp) * smoothstep(0.30, 0.42, cp.moist) * (1.0 - smoothstep(0.74, 0.82, cp.temp))),
            mire * (1.0 - smoothstep(0.32, 0.42, cp.temp)) * smoothstep(0.08, 0.14, cp.temp) * (1.0 - dl),
            (1.0 - smoothstep(1.6, 3.4, alt + cp.local * 1.2)) * (1.0 - smoothstep(0.06, 0.16, slope)) * (1.0 - dl),
            ((1.0 - smoothstep(1.8, 4.0, alt)) * (1.0 - smoothstep(0.04, 0.10, slope)) * smoothstep(0.74, 0.82, cp.temp) * smoothstep(0.35, 0.5, cp.moist)).max(dl * smoothstep(0.74, 0.82, cp.temp) * smoothstep(0.35, 0.5, cp.moist)),
            (1.0 - smoothstep(2.5, 6.0, alt)) * smoothstep(0.10, 0.30, cp.local + slope * 2.0) * (1.0 - dl),
            // (salt gathers in basins: on the ledges and tops of high rock it looked like snow)
            (1.0 - smoothstep(0.14, 0.22, cp.moist)) * (1.0 - smoothstep(0.004, 0.012, slope)) * smoothstep(0.05, 0.25, cp.local) * smoothstep(3.0, 8.0, alt) * (1.0 - smoothstep(160.0, 320.0, alt)),
            smoothstep(0.26, 0.40, alt * self.lapse) * (1.0 - smoothstep(0.24, 0.34, cp.temp)),
            smoothstep(0.30, 0.38, cp.lava) * (1.0 - dl),
        ];
        std::array::from_fn(|k| if self.azonal[k] > 1.5 { 1.0 } else { self.azonal[k] * r[k] })
    }

    /// The blend of biome rows at a place. Twin of `biome_sample` in planet.wgsl.
    pub fn sample(&self, cp: ClimatePoint, alt: f32, slope: f32) -> BiomeSample {
        let g = GRID as f32;
        let (x, y) = ((cp.temp * g - 0.5).clamp(0.0, g - 1.0), (cp.moist * g - 0.5).clamp(0.0, g - 1.0));
        let (x0, y0) = ((x.floor() as usize).min(GRID - 2), (y.floor() as usize).min(GRID - 2));
        // a narrow ecotone: the blend runs over the middle half of the way between two cells
        let (fx, fy) = (smoothstep(0.25, 0.75, x - x0 as f32), smoothstep(0.25, 0.75, y - y0 as f32));
        let (c00, c10, c01, c11) = (self.cell(y0 * GRID + x0), self.cell(y0 * GRID + x0 + 1), self.cell((y0 + 1) * GRID + x0), self.cell((y0 + 1) * GRID + x0 + 1));
        let mut v = [Vec4::ZERO; LUT_VEC4];
        for k in 0..LUT_VEC4 {
            v[k] = c00[k].lerp(c10[k], fx).lerp(c01[k].lerp(c11[k], fx), fy);
        }
        // the variants of the biome here: of the nearest cell alone (four cells cost the terrain pass 0.6 ms),
        // so they fade out towards the middle of an ecotone, where the nearest cell changes
        let vw = Self::variant(cp);
        let varied = vw[0] + vw[1] + vw[2] + vw[3] > 0.0;
        let mut add = (Vec4::ZERO, Vec4::ZERO, Vec2::ZERO);
        if varied {
            let near = y0 * GRID + x0 + if fx > 0.5 { 1 } else { 0 } + if fy > 0.5 { GRID } else { 0 };
            let m = smoothstep(0.0, 0.25, (fx - 0.5).abs()) * smoothstep(0.0, 0.25, (fy - 0.5).abs());
            let q = self.vary_add(near, vw);
            add = (q.0 * m, q.1 * m, q.2 * m);
        }
        // inside one biome the forest still follows the temperature: more conifers towards the cold
        v[3].y = (v[3].y + ((0.36 - cp.temp) * 1.5).clamp(-0.15, 0.6)).clamp(0.0, 1.0);
        let w = self.azonal_weights(cp, alt, slope);
        for (k, wk) in w.iter().enumerate() {
            if *wk > 0.0 {
                let row = self.cell(GRID * GRID + k);
                for i in 0..LUT_VEC4 {
                    v[i] = v[i].lerp(row[i], *wk);
                }
                if varied {
                    let a = self.vary_add(GRID * GRID + k, vw);
                    add = (add.0.lerp(a.0, *wk), add.1.lerp(a.1, *wk), add.2.lerp(a.2, *wk));
                }
            }
        }
        if varied {
            v[0].w = (v[0].w + add.0.x).clamp(0.0, 1.0);
            v[2].w = (v[2].w + add.0.y).clamp(0.1, 2.0);
            v[3].x = (v[3].x + add.0.z).clamp(0.0, 1.0);
            v[5].w = (v[5].w + add.0.w).clamp(0.0, 1.0);
            v[1].w = (v[1].w + add.1.x).clamp(0.0, 1.0);
            v[4].x = (v[4].x + add.1.y).clamp(0.0, 1.0);
            v[4].y = (v[4].y + add.1.z).clamp(0.0, 1.0);
            v[4].z = (v[4].z + add.1.w).clamp(0.0, 1.0);
            v[3].w = (v[3].w + add.2.x).clamp(0.0, 1.0);
            // colour, so that the regions read from the air: lush country greener and darker, sparse paler
            // and drier, old stands darker, gravel pavement darker than the sand or soil it lies on
            // (old stands are darker where there are woods to be old)
            let (tl, ts, to, td) = (vw[0] * add.2.y, vw[1] * add.2.y, vw[2] * add.2.y, vw[3] * v[3].x * add.2.y);
            let grass = Vec3::splat(1.0) + tl * Vec3::new(-0.24, -0.10, -0.28) + ts * Vec3::new(0.16, 0.07, -0.12) + to * Vec3::new(0.06, 0.05, -0.08) + td * Vec3::new(-0.28, -0.20, -0.28);
            let g = v[0].truncate() * grass;
            v[0] = g.extend(v[0].w);
            let s = v[5].truncate() * (1.0 - 0.18 * tl + 0.14 * ts - 0.15 * td);
            v[5] = s.extend(v[5].w);
            let e = v[1].truncate() * ((1.0 + 0.10 * ts - 0.08 * tl) * (1.0 - 0.45 * add.1.y.max(0.0)));
            v[1] = e.extend(v[1].w);
        }
        // a rocky coast is rock on its slopes and its rim. The level land behind is coastal turf: that biome goes by the
        // height over the sea alone, and a low plain was laid with rock and shingle for kilometres
        let rock = v[4].y;
        let turf = w[5] * (1.0 - smoothstep(0.004, 0.020, slope)) * smoothstep(0.8, 2.0, alt);
        if turf > 0.0 {
            v[0] = v[0].lerp(Vec4::new(0.98, 1.0, 0.72, 0.88), turf);
            v[1] = v[1].truncate().lerp(Vec3::new(0.17, 0.135, 0.09), turf).extend(v[1].w);
            v[2].w += (0.7 - v[2].w) * turf;
            v[4].x *= 1.0 - 0.92 * turf;
            v[4].y *= 1.0 - turf;
        }
        // a river delta's ground is wet mud, and where neither reeds nor mangroves stand on it (the cold, the dry)
        // nothing grows on it: the mud flats
        if cp.delta > 0.0 {
            let mud = cp.delta * (1.0 - w[1].max(w[4]));
            v[0].w *= 1.0 - mud;
            v[3].x *= 1.0 - mud;
            v[5].w *= 1.0 - mud;
            v[4].x *= 1.0 - cp.delta;
            v[4].y *= 1.0 - cp.delta;
            // (the fan's own water is its channels and lagoons: few pools, a mangrove's or a marsh's many of them
            // read from a few km up as a grey speckle of mirrored sky)
            v[4].z = v[4].z + (0.12 + 0.3 * mud - v[4].z) * cp.delta;
            v[3].w = v[3].w.max(cp.delta);
            v[1] = v[1].truncate().lerp(Vec3::new(0.085, 0.072, 0.055), 0.8 * cp.delta).extend(v[1].w * (1.0 - cp.delta));
        }
        let s = BiomeSample::from_rows(&v);
        BiomeSample { rock_share: rock * (1.0 - cp.delta.max(0.0)), ..s }
    }

    /// Name of the biome that rules at a place.
    pub fn name(&self, cp: ClimatePoint, alt: f32, slope: f32) -> &'static str {
        let w = self.azonal_weights(cp, alt, slope);
        for k in (0..AZONAL.len()).rev() {
            if w[k] > 0.5 {
                return AZONAL[k];
            }
        }
        let ix = ((cp.temp * GRID as f32) as usize).min(GRID - 1);
        let iy = ((cp.moist * GRID as f32) as usize).min(GRID - 1);
        BIOMES[self.cell_biome[iy * GRID + ix] as usize].name
    }

    /// How common a species is in the biome whose climate holds this point: its listed density,
    /// or a trace where the biome does not list it. Names the library never mentions count fully.
    pub fn species_weight(&self, cp: ClimatePoint, species: &str) -> f32 {
        if species.is_empty() {
            return 1.0;
        }
        let d = &BIOMES[self.zonal_at(cp)];
        // a stray of the temperate and boreal trees turns up only in biomes that grow such trees at all:
        // none in the tropics, the deserts and the savanna
        let home = d.vegetation.iter().any(|(n, _)| matches!(*n, "oak" | "beech" | "maple" | "birch" | "spruce" | "pine"));
        let base = d.vegetation.iter().find(|(n, _)| *n == species).map(|(_, w)| *w).unwrap_or(if home { 0.03 } else { 0.0 });
        // whatever the biome is called, the cold end of it is conifer and birch, not oak and beech
        let cold = 1.0 - smoothstep(0.26, 0.38, cp.temp);
        match species {
            "spruce" | "pine" | "larch" | "fir" | "scots_pine" => base.max(cold),
            "birch" | "aspen" | "dwarf_birch" | "rowan" => base.max(0.3 * cold),
            "oak" | "beech" | "maple" | "ash" | "lime" | "hornbeam" | "chestnut" => base * (1.0 - 0.9 * cold),
            _ => base,
        }
    }

    /// How closed the woods are and how often a lone tree or shrub stands outside them, for the
    /// blend of biomes that rules a place (`stand` and `open` of the table).
    pub fn stand(&self, zonal: usize, w: &[f32; AZONAL.len()]) -> (f32, f32) {
        let mut v = (BIOMES[zonal].stand, BIOMES[zonal].open);
        let nz = zonal_count();
        for (k, wk) in w.iter().enumerate() {
            if *wk > 0.0 {
                let (d, wk) = (&BIOMES[nz + k], wk.clamp(0.0, 1.0));
                v = (v.0 + (d.stand - v.0) * wk, v.1 + (d.open - v.1) * wk);
            }
        }
        v
    }

    /// Chance per tree cell that this species stands alone at a place outside the woods: each biome
    /// that rules there hands its `open` rate to the trees and shrubs on its list, by their share.
    pub fn lone_weight(&self, zonal: usize, w: &[f32; AZONAL.len()], species: &str) -> f32 {
        let of = |i: usize| {
            let d = &BIOMES[i];
            let all: f32 = d.vegetation.iter().filter(|(n, _)| !COVER_KINDS.contains(n)).map(|(_, x)| *x).sum();
            let own = d.vegetation.iter().find(|(n, _)| *n == species).map(|(_, x)| *x).unwrap_or(0.0);
            if all > 0.0 { d.open * own / all } else { 0.0 }
        };
        let mut v = of(zonal);
        let nz = zonal_count();
        for (k, wk) in w.iter().enumerate() {
            if *wk > 0.0 {
                v += (of(nz + k) - v) * wk.clamp(0.0, 1.0);
            }
        }
        v
    }

    /// Per-biome grass heights of a `flora` block, relative to the body's own (which the shader applies everywhere).
    pub fn scale_grass(&mut self, f: &Flora) {
        self.set_variation(Some(f));
        for j in 0..LUT_CELLS {
            let i = self.biome_of_cell(j);
            if let Some(p) = &f.per[i] {
                let v = &mut self.lut[j * LUT_VEC4 + 2];
                v.w = (v.w * p.grass_height / f.base.grass_height).clamp(0.3, 1.7);
            }
        }
    }

    /// Density a species has in the biome whose climate holds this point; 0 where it is not listed.
    pub fn listed_density(&self, cp: ClimatePoint, species: &str) -> f32 {
        BIOMES[self.zonal_at(cp)].vegetation.iter().find(|(n, _)| *n == species).map(|(_, w)| *w).unwrap_or(0.0)
    }

    /// How common a kind of ground cover or litter (fern, bush, tallgrass, pebbles, cones, ...) is
    /// at a place, relative to the temperate forest (1). `zonal` from `zonal_at`, `w` from
    /// `azonal_weights`: the biomes that rule there are blended by their weights; a biome that
    /// does not list the kind has none of it.
    pub fn cover_weight(&self, zonal: usize, w: &[f32; AZONAL.len()], kind: &str) -> f32 {
        let of = |i: usize| BIOMES[i].vegetation.iter().find(|(n, _)| *n == kind).map(|(_, w)| *w).unwrap_or(0.0);
        let mut v = of(zonal);
        let nz = zonal_count();
        for (k, wk) in w.iter().enumerate() {
            if *wk > 0.0 {
                v += (of(nz + k) - v) * wk.clamp(0.0, 1.0);
            }
        }
        v
    }

    /// Index into `BIOMES` of the zonal biome whose climate cell holds this point.
    pub fn zonal_at(&self, cp: ClimatePoint) -> usize {
        let ix = ((cp.temp * GRID as f32) as usize).min(GRID - 1);
        let iy = ((cp.moist * GRID as f32) as usize).min(GRID - 1);
        self.cell_biome[iy * GRID + ix] as usize
    }
}

/// The library as JSON, for `list_biomes` and the docs.
pub fn catalogue() -> serde_json::Value {
    let nz = zonal_count();
    serde_json::Value::Array(
        BIOMES
            .iter()
            .enumerate()
            .map(|(i, d)| {
                serde_json::json!({
                    "name": d.name, "aliases": d.aliases, "about": d.about, "placed_by": if i < nz { "climate" } else { "terrain" },
                    "climate": {"temperature": [d.temp.0 - d.temp.1, d.temp.0 + d.temp.1], "moisture": [d.moist.0 - d.moist.1, d.moist.0 + d.moist.1],
                                "altitude_m": [d.altitude.0, d.altitude.1], "slope_deg": [d.slope.0, d.slope.1], "within_m_of_sea_level": d.coast},
                    "ground": {"grass_tint": d.grass_tint, "grass_cover": d.grass_cover, "grass_height": d.grass_height, "bare_colour": d.bare, "sand": d.sand,
                               "stones": d.stones, "bare_rock": d.bare_rock, "rock_tint": d.rock_tint, "snow": d.snow, "wetness": d.wet,
                               "pools": d.pools, "aridity": d.arid, "scrub": d.scrub, "scrub_colour": d.scrub_tint},
                    "forest": d.forest, "conifer_share": d.conifer,
                    "variants": poles_of(d).iter().zip(POLES).map(|(p, n)| serde_json::json!({"name": n, "ground_added": {"grass_cover": p.grass_cover, "grass_height": p.grass_height, "forest": p.forest, "scrub": p.scrub, "sand": p.sand, "stones": p.stones, "bare_rock": p.bare_rock, "pools": p.pools, "wetness": p.wet},
                        "plants": {"stand": p.stand, "lone_plants_added": p.open, "undergrowth": p.under, "loose_stones": p.rocks, "tree_size": p.size, "species": p.species.iter().map(|(s, w)| serde_json::json!({"species": s, "times": w})).collect::<Vec<_>>()}})).collect::<Vec<_>>(),
                    "vegetation": d.vegetation.iter().map(|(n, w)| serde_json::json!({"species": n, "density": w})).collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// Flora knobs: how big and how dense the plants of a body are, outside what the biomes say.
// ---------------------------------------------------------------------------------------------

/// The dials of a `flora` block with their allowed range. All default to 1 (no change).
pub const FLORA_KNOBS: [(&str, f32, f32, &str); 9] = [
    ("tree_scale", 0.2, 6.0, "size of trees and tall plants (an instance can be at most 4 times its model, so big values level off)"),
    ("tree_density", 0.0, 4.0, "how many trees stand per area"),
    ("size_variance", 0.0, 3.0, "spread between small and veteran trees (0 = all the same size)"),
    ("undergrowth_scale", 0.2, 6.0, "size of ferns, bushes, saplings, herbs, flowers, tall grass tufts and low shrubs"),
    ("undergrowth_density", 0.0, 5.0, "how much of that undergrowth there is"),
    ("grass_height", 0.2, 3.0, "height of the grass blades"),
    ("rock_scale", 0.2, 6.0, "size of loose stones and boulders"),
    ("rock_density", 0.0, 5.0, "how many loose stones lie about"),
    ("variation", 0.0, 2.0, "how different the regions inside one biome are (dense and open woods, meadows, dune sea and cactus desert...): 0 = every biome looks the same all over, 1 = as the biome library says"),
];

/// Named sets of dials: (name, aliases, about, knobs, species weights). Add a row to add a preset.
#[allow(clippy::type_complexity)]
pub const FLORA_PRESETS: &[(&str, &[&str], &str, &[(&str, f32)], &[(&str, f32)])] = &[
    ("earth", &["default", "normal"], "everything as the biomes say", &[], &[]),
    ("jurassic", &["mesozoic", "dinosaur"], "trees and ferns about twice the size; tree ferns, conifers and palms favoured, flowering broadleaves and grass held back, no flowers",
        &[("tree_scale", 2.0), ("undergrowth_scale", 2.0), ("size_variance", 1.3), ("grass_height", 0.5)],
        &[("tree_fern", 6.0), ("fern", 3.0), ("fan_palm", 3.0), ("coconut_palm", 2.0), ("date_palm", 2.0), ("spruce", 2.0), ("pine", 2.0), ("fir", 2.0), ("larch", 1.5), ("scots_pine", 2.0),
          ("oak", 0.25), ("beech", 0.2), ("maple", 0.2), ("birch", 0.2), ("willow", 0.3), ("mahogany", 0.4), ("fig", 0.4), ("kapok", 0.5), ("acacia", 0.4), ("banana", 0.0),
          ("flower", 0.0), ("flower2", 0.0), ("tallgrass", 0.4), ("heather", 0.0)]),
    ("carboniferous", &["coal_forest"], "giant ferns, tree ferns and cane thickets (the nearest thing to horsetails), few other trees, no grass to speak of; pair it with a wet climate for the swamp",
        &[("tree_scale", 1.6), ("undergrowth_scale", 3.0), ("undergrowth_density", 2.0), ("grass_height", 0.3)],
        &[("tree_fern", 10.0), ("bamboo", 6.0), ("fern", 5.0), ("spruce", 0.5), ("pine", 0.5), ("fir", 0.5), ("larch", 0.5), ("scots_pine", 0.5),
          ("oak", 0.1), ("beech", 0.1), ("maple", 0.1), ("birch", 0.1), ("willow", 0.1), ("mahogany", 0.1), ("fig", 0.1), ("kapok", 0.1), ("acacia", 0.1), ("baobab", 0.0), ("banana", 0.0),
          ("coconut_palm", 0.0), ("date_palm", 0.0), ("fan_palm", 0.0), ("flower", 0.0), ("flower2", 0.0), ("tallgrass", 0.2), ("bush", 0.3), ("heather", 0.0)]),
    ("ice_age", &["glacial", "stunted"], "stunted and sparse, cold species favoured",
        &[("tree_scale", 0.6), ("tree_density", 0.5), ("size_variance", 0.6), ("undergrowth_scale", 0.7), ("undergrowth_density", 0.6), ("grass_height", 0.6), ("rock_density", 1.6)],
        &[("spruce", 2.0), ("pine", 2.0), ("larch", 2.0), ("scots_pine", 2.0), ("birch", 1.5), ("dwarf_birch", 3.0), ("dwarf_willow", 3.0), ("oak", 0.2), ("beech", 0.1), ("maple", 0.2),
          ("coconut_palm", 0.0), ("date_palm", 0.0), ("fan_palm", 0.0), ("banana", 0.0), ("kapok", 0.2), ("mahogany", 0.2), ("fig", 0.2), ("tree_fern", 0.0)]),
    ("miniature", &["bonsai", "mini"], "everything at 0.4 of its size",
        &[("tree_scale", 0.4), ("undergrowth_scale", 0.4), ("grass_height", 0.4), ("rock_scale", 0.4)], &[]),
    ("overgrown", &["lush", "jungle_gym"], "much denser trees and undergrowth, taller grass",
        &[("tree_density", 2.0), ("undergrowth_density", 3.0), ("undergrowth_scale", 1.3), ("grass_height", 1.5)], &[("fern", 2.0), ("bush", 2.0), ("sapling", 2.0)]),
];

/// The six trees the engine began with (the others are `LIBRARY_TREES` in forest.rs).
pub const OLD_TREES: [&str; 6] = ["oak", "beech", "maple", "birch", "spruce", "pine"];

fn flora_species_known(n: &str) -> bool {
    OLD_TREES.contains(&n) || COVER_KINDS.contains(&n) || crate::forest::LIBRARY_TREES.iter().any(|(_, k)| *k == n)
}

/// Some dials and species weights: the body's own, or one biome's overrides.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FloraSet {
    pub knobs: BTreeMap<String, f32>,
    pub species: BTreeMap<String, f32>,
}

impl FloraSet {
    /// Reads `{knob: number, ..., species: {name: weight}}`; `extra` names keys the caller handles itself.
    fn merge(&mut self, v: &serde_json::Map<String, serde_json::Value>, what: &str, extra: &[&str]) -> Result<(), String> {
        for (k, x) in v {
            if extra.contains(&k.as_str()) {
                continue;
            }
            if k == "species" {
                if x.is_null() {
                    self.species.clear();
                    continue;
                }
                for (n, w) in x.as_object().ok_or(format!("{what}.species: expected {{name: weight, ...}}"))? {
                    let n = n.trim().to_ascii_lowercase();
                    if !flora_species_known(&n) {
                        return Err(format!("{what}.species: unknown plant '{n}' (trees: {}, {}; undergrowth: {})", OLD_TREES.join(", "), crate::forest::LIBRARY_TREES.iter().map(|x| x.1).collect::<Vec<_>>().join(", "), COVER_KINDS.join(", ")));
                    }
                    let w = w.as_f64().ok_or(format!("{what}.species.{n}: expected a number"))? as f32;
                    if !(0.0..=20.0).contains(&w) {
                        return Err(format!("{what}.species.{n} must be 0 to 20 (0 removes it, 1 leaves it alone), got {w}"));
                    }
                    self.species.insert(n, w);
                }
                continue;
            }
            let (name, lo, hi, _) = FLORA_KNOBS.iter().find(|d| d.0 == k).ok_or(format!("{what}: unknown field '{k}' (use preset, {}, species, biomes, fauna_scale)", FLORA_KNOBS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")))?;
            let x = x.as_f64().ok_or(format!("{what}.{k}: expected a number"))? as f32;
            if !(*lo..=*hi).contains(&x) {
                return Err(format!("{what}.{name} must be {lo} to {hi}, got {x}"));
            }
            self.knobs.insert(k.clone(), x);
        }
        Ok(())
    }

    fn to_map(&self) -> serde_json::Map<String, serde_json::Value> {
        let mut m = serde_json::Map::new();
        for (k, v) in &self.knobs {
            m.insert(k.clone(), serde_json::json!(v));
        }
        if !self.species.is_empty() {
            m.insert("species".into(), serde_json::json!(self.species));
        }
        m
    }
}

/// A body's `flora` block as it is written in scenes and tool calls:
/// `{preset?, tree_scale?, ..., species?: {name: weight}, biomes?: {biome: {...}}, fauna_scale?}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value", into = "serde_json::Value")]
pub struct FloraRules {
    pub preset: Option<String>,
    pub set: FloraSet,
    /// overrides by biome name: a dial given here replaces the body's value in that biome
    pub biomes: BTreeMap<String, FloraSet>,
    /// reserved: the engine has no animals yet; stored and returned, nothing reads it
    pub fauna_scale: f32,
}

impl Default for FloraRules {
    fn default() -> Self {
        FloraRules { preset: None, set: FloraSet::default(), biomes: BTreeMap::new(), fauna_scale: 1.0 }
    }
}

impl TryFrom<serde_json::Value> for FloraRules {
    type Error = String;
    fn try_from(v: serde_json::Value) -> Result<Self, String> {
        let mut r = FloraRules::default();
        r.patch(&v)?;
        Ok(r)
    }
}

impl From<FloraRules> for serde_json::Value {
    fn from(r: FloraRules) -> Self {
        let mut m = r.set.to_map();
        if let Some(p) = &r.preset {
            m.insert("preset".into(), serde_json::json!(p));
        }
        if !r.biomes.is_empty() {
            m.insert("biomes".into(), serde_json::Value::Object(r.biomes.iter().map(|(k, s)| (k.clone(), serde_json::Value::Object(s.to_map()))).collect()));
        }
        if r.fauna_scale != 1.0 {
            m.insert("fauna_scale".into(), serde_json::json!(r.fauna_scale));
        }
        serde_json::Value::Object(m)
    }
}

impl FloraRules {
    pub fn preset_row(name: &str) -> Option<usize> {
        let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        FLORA_PRESETS.iter().position(|p| p.0 == n || p.1.contains(&n.as_str()))
    }

    /// Applies a tool call's `flora` value on top of these rules: a preset name, or an object.
    /// Naming a preset starts again from that preset; other fields change only what they name.
    pub fn patch(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let named = |n: &str| -> Result<String, String> {
            Self::preset_row(n).map(|i| FLORA_PRESETS[i].0.to_string()).ok_or(format!("flora: unknown preset '{n}' (presets: {})", FLORA_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))
        };
        if let Some(n) = v.as_str() {
            *self = FloraRules { preset: Some(named(n)?), ..Default::default() };
            return Ok(());
        }
        let o = v.as_object().ok_or("flora: expected a preset name or {preset, tree_scale, tree_density, size_variance, undergrowth_scale, undergrowth_density, grass_height, rock_scale, rock_density, variation, species, biomes, fauna_scale} (each optional), or null")?;
        if let Some(p) = o.get("preset") {
            *self = FloraRules { preset: if p.is_null() { None } else { Some(named(p.as_str().ok_or("flora.preset: expected a name")?)?) }, ..Default::default() };
        }
        self.set.merge(o, "flora", &["preset", "biomes", "fauna_scale"])?;
        if let Some(f) = o.get("fauna_scale") {
            let x = f.as_f64().ok_or("flora.fauna_scale: expected a number")? as f32;
            if !(0.0..=10.0).contains(&x) {
                return Err(format!("flora.fauna_scale must be 0 to 10, got {x}"));
            }
            self.fauna_scale = x;
        }
        if let Some(b) = o.get("biomes") {
            if b.is_null() {
                self.biomes.clear();
            } else {
                for (name, s) in b.as_object().ok_or("flora.biomes: expected {biome: {knobs}, ...}")? {
                    let i = find(name).ok_or(format!("flora.biomes: unknown biome '{name}' (see list_biomes)"))?;
                    let key = BIOMES[i].name.to_string();
                    if s.is_null() {
                        self.biomes.remove(&key);
                        continue;
                    }
                    let what = format!("flora.biomes.{key}");
                    self.biomes.entry(key).or_default().merge(s.as_object().ok_or(format!("{what}: expected an object"))?, &what, &[])?;
                }
            }
        }
        Ok(())
    }

    /// Console words such as `jurassic tree_scale:2 savanna.tree_density:0.3 fern:3` as a patch.
    pub fn words_to_patch(words: &[&str]) -> Result<serde_json::Value, String> {
        let mut m = serde_json::Map::new();
        for w in words {
            let Some((k, v)) = w.split_once(':') else {
                m.insert("preset".into(), serde_json::json!(w));
                continue;
            };
            let x: f64 = v.parse().map_err(|_| format!("'{w}': expected a number after ':'"))?;
            let (biome, k) = match k.split_once('.') {
                Some((b, k)) => (Some(b), k),
                None => (None, k),
            };
            let target = match biome {
                Some(b) => m.entry("biomes").or_insert_with(|| serde_json::json!({})).as_object_mut().unwrap().entry(b).or_insert_with(|| serde_json::json!({})).as_object_mut().unwrap(),
                None => &mut m,
            };
            if FLORA_KNOBS.iter().any(|d| d.0 == k) || (k == "fauna_scale" && biome.is_none()) {
                target.insert(k.to_string(), serde_json::json!(x));
            } else {
                target.entry("species").or_insert_with(|| serde_json::json!({})).as_object_mut().unwrap().insert(k.to_string(), serde_json::json!(x));
            }
        }
        Ok(serde_json::Value::Object(m))
    }
}

/// The dials in effect at one place.
#[derive(Clone, Debug, PartialEq)]
pub struct FloraAt {
    pub tree_scale: f32,
    pub tree_density: f32,
    pub size_variance: f32,
    pub undergrowth_scale: f32,
    pub undergrowth_density: f32,
    pub grass_height: f32,
    pub rock_scale: f32,
    pub rock_density: f32,
    /// how different the regions inside one biome are (0 = none, see `Pole`)
    pub variation: f32,
    pub species: BTreeMap<String, f32>,
}

impl FloraAt {
    fn of(sets: &[&FloraSet], preset: Option<usize>) -> FloraAt {
        let mut knobs: BTreeMap<String, f32> = BTreeMap::new();
        let mut species: BTreeMap<String, f32> = BTreeMap::new();
        if let Some(p) = preset {
            knobs.extend(FLORA_PRESETS[p].3.iter().map(|(k, v)| (k.to_string(), *v)));
            species.extend(FLORA_PRESETS[p].4.iter().map(|(k, v)| (k.to_string(), *v)));
        }
        for s in sets {
            knobs.extend(s.knobs.iter().map(|(k, v)| (k.clone(), *v)));
            species.extend(s.species.iter().map(|(k, v)| (k.clone(), *v)));
        }
        let k = |n: &str| knobs.get(n).copied().unwrap_or(1.0);
        species.retain(|_, v| *v != 1.0);
        FloraAt { tree_scale: k("tree_scale"), tree_density: k("tree_density"), size_variance: k("size_variance"), undergrowth_scale: k("undergrowth_scale"), undergrowth_density: k("undergrowth_density"), grass_height: k("grass_height"), rock_scale: k("rock_scale"), rock_density: k("rock_density"), variation: k("variation"), species }
    }

    /// Weight of a plant by name (1 where the block does not mention it).
    pub fn sp(&self, name: &str) -> f32 {
        if self.species.is_empty() {
            return 1.0;
        }
        self.species.get(name).copied().unwrap_or(1.0)
    }

    fn json(&self) -> serde_json::Value {
        serde_json::json!({"tree_scale": self.tree_scale, "tree_density": self.tree_density, "size_variance": self.size_variance, "undergrowth_scale": self.undergrowth_scale, "undergrowth_density": self.undergrowth_density,
            "grass_height": self.grass_height, "rock_scale": self.rock_scale, "rock_density": self.rock_density, "variation": self.variation, "species": self.species})
    }
}

/// A body's compiled flora dials (see `FloraRules`).
#[derive(Clone, Debug, PartialEq)]
pub struct Flora {
    pub rules: FloraRules,
    pub base: FloraAt,
    /// per row of `BIOMES`: the dials of a biome that has overrides
    pub per: Vec<Option<FloraAt>>,
}

impl Flora {
    pub fn build(rules: &FloraRules) -> Result<Flora, String> {
        let preset = match &rules.preset {
            Some(n) => Some(FloraRules::preset_row(n).ok_or(format!("flora: unknown preset '{n}'"))?),
            None => None,
        };
        let mut per = vec![None; BIOMES.len()];
        for (name, s) in &rules.biomes {
            per[find(name).ok_or(format!("flora.biomes: unknown biome '{name}'"))?] = Some(FloraAt::of(&[&rules.set, s], preset));
        }
        Ok(Flora { rules: rules.clone(), base: FloraAt::of(&[&rules.set], preset), per })
    }

    /// The dials at a place: those of the azonal biome that rules it, else of its zonal biome, else the body's.
    pub fn at(&self, zw: Option<&(usize, [f32; AZONAL.len()])>) -> &FloraAt {
        if let Some((z, w)) = zw {
            let nz = zonal_count();
            if let Some((k, _)) = w.iter().enumerate().filter(|(_, x)| **x > 0.5).max_by(|a, b| a.1.total_cmp(b.1)) {
                if let Some(f) = &self.per[nz + k] {
                    return f;
                }
            }
            if let Some(f) = &self.per[*z] {
                return f;
            }
        }
        &self.base
    }

    pub fn describe(&self) -> serde_json::Value {
        let mut v = self.base.json();
        v["preset"] = serde_json::json!(self.rules.preset);
        v["fauna_scale"] = serde_json::json!(self.rules.fauna_scale);
        v["fauna_note"] = serde_json::json!("reserved: the engine has no animals yet");
        v["biomes"] = serde_json::Value::Object(self.per.iter().enumerate().filter_map(|(i, f)| f.as_ref().map(|f| (BIOMES[i].name.to_string(), f.json()))).collect());
        v
    }
}

/// What `list_biomes` and `describe_engine` say about the flora dials.
pub fn flora_help() -> serde_json::Value {
    serde_json::json!({
        "usage": "set_terrain {body, flora: \"jurassic\"} or {flora: {preset?, tree_scale?, ..., species?: {tree_fern: 5, oak: 0}, biomes?: {savanna: {tree_density: 0.3}}}}; null removes it. Console: planet flora jurassic | planet flora tree_scale:2 savanna.tree_density:0.3 fern:3",
        "knobs": FLORA_KNOBS.iter().map(|(n, lo, hi, about)| serde_json::json!({"name": n, "min": lo, "max": hi, "default": 1.0, "about": about})).collect::<Vec<_>>(),
        "species": "weight per plant name: 0 removes it, 1 leaves it alone, more favours it; a tree weighted above 1 also turns up in woods whose biome does not list it",
        "presets": FLORA_PRESETS.iter().map(|p| serde_json::json!({"name": p.0, "aliases": p.1, "about": p.2})).collect::<Vec<_>>(),
        "fauna_scale": "how many small animals there are (butterflies, dragonflies, fireflies, fish, ground birds, waterfowl, herons, deer, antelope, bison): 0 = none, 1 = default, up to 10",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn planet(seed: u32, sel: &BiomeSel) -> BodyData {
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        BodyData::compile("t", 320_000.0, seed, &t, &bi).unwrap().with_biomes(sel, &ClimateRules::default(), 20.8).unwrap()
    }

    fn mix(pairs: &[(&str, f32)]) -> BiomeSel {
        BiomeSel::Weights(pairs.iter().map(|(n, w)| (n.to_string(), *w)).collect())
    }

    /// Land area fraction per biome name over the whole planet.
    fn areas(body: &BodyData, n: usize) -> BTreeMap<&'static str, f32> {
        let mut rng = procgen::Rng::new(99);
        let mut m: BTreeMap<&'static str, f32> = BTreeMap::new();
        let mut total = 0.0;
        for _ in 0..n {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            let dir = DVec3::new(s * a.cos(), z, s * a.sin());
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            if h < body.sea_level {
                continue;
            }
            let c = body.climate.as_ref().unwrap();
            let cp = c.point(body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
            *m.entry(BIOMES[c.zonal_at(cp)].name).or_insert(0.0) += 1.0;
            total += 1.0;
        }
        for v in m.values_mut() {
            *v /= total;
        }
        m
    }

    #[test]
    fn the_library_is_complete_and_consistent() {
        let wanted = ["temperate_broadleaf_forest", "temperate_mixed_forest", "temperate_rainforest", "taiga", "montane_conifer_forest", "tundra", "alpine", "ice_sheet", "prairie", "steppe", "heath",
            "mediterranean_scrub", "savanna", "tropical_rainforest", "tropical_dry_forest", "hot_desert", "rocky_desert", "semi_arid_shrubland", "canyonlands", "salt_flat", "marsh", "bog", "mangrove", "sandy_beach",
            "rocky_coast", "river_floodplain", "lava_field"];
        for n in wanted {
            assert!(find(n).is_some(), "biome '{n}' is missing");
        }
        // the azonal rows sit at the end, in blending order
        for (k, n) in AZONAL.iter().enumerate() {
            assert_eq!(find(n), Some(zonal_count() + k), "{n}");
        }
        for (i, d) in BIOMES.iter().enumerate() {
            assert_eq!(find(d.name), Some(i), "name '{}' is taken twice", d.name);
            for a in d.aliases {
                assert_eq!(find(a), Some(i), "alias '{a}' of {} is ambiguous", d.name);
            }
            assert!(d.grass_cover >= 0.0 && d.grass_cover <= 1.0 && d.forest >= 0.0 && d.forest <= 1.0 && d.snow <= 1.0 && d.wet <= 1.0, "{}", d.name);
            assert!(!d.about.is_empty());
        }
        assert_eq!(find("Tropical Rainforest"), find("jungle"));
    }

    #[test]
    fn placement_is_deterministic() {
        let sel = mix(&[("forest", 3.0), ("tundra", 1.0), ("hot_desert", 1.0), ("tropical_rainforest", 1.0)]);
        let (a, b2) = (planet(7, &sel), planet(7, &sel));
        let (ca, cb) = (a.climate.as_ref().unwrap(), b2.climate.as_ref().unwrap());
        assert_eq!(ca.cell_biome, cb.cell_biome);
        assert_eq!(ca.lut, cb.lut);
        let dir = DVec3::new(0.3, 0.5, -0.8).normalize();
        let p = WPos::from_d(dir * a.radius);
        let h = a.height_dir(dir, crate::procgen::Stamps::none());
        assert_eq!(ca.point(&a, p, dir.as_vec3(), h), cb.point(&b2, p, dir.as_vec3(), h));
        assert_eq!(a.biome_name(p, dir.as_vec3(), h, 0.0), b2.biome_name(p, dir.as_vec3(), h, 0.0));
        // another seed gives another planet
        let c = planet(8, &sel);
        let mut differ = 0;
        let mut rng = procgen::Rng::new(5);
        for _ in 0..200 {
            let d = DVec3::new(rng.next() - 0.5, rng.next() - 0.5, rng.next() - 0.5).normalize();
            let p = WPos::from_d(d * a.radius);
            if a.biome_name(p, d.as_vec3(), a.height_dir(d, crate::procgen::Stamps::none()), 0.0) != c.biome_name(p, d.as_vec3(), c.height_dir(d, crate::procgen::Stamps::none()), 0.0) {
                differ += 1;
            }
        }
        assert!(differ > 20, "seeds 7 and 8 gave nearly the same biome map ({differ} of 200 points differ)");
    }

    #[test]
    fn area_follows_the_weights() {
        let sel = mix(&[("forest", 3.0), ("tundra", 1.0), ("hot_desert", 1.0), ("tropical_rainforest", 1.0)]);
        let body = planet(1337, &sel);
        let a = areas(&body, 6000);
        let get = |n: &str| a.get(n).copied().unwrap_or(0.0);
        let (f, t, d, r) = (get("temperate_broadleaf_forest"), get("tundra"), get("hot_desert"), get("tropical_rainforest"));
        assert!((f + t + d + r - 1.0).abs() < 1e-3, "only the selected biomes appear: {a:?}");
        assert!(f > 0.30 && f < 0.70, "forest should cover about half the land: {a:?}");
        for (n, v) in [("tundra", t), ("hot_desert", d), ("tropical_rainforest", r)] {
            assert!(v > 0.05 && v < 0.32, "{n} should cover about a sixth of the land: {a:?}");
            assert!(v < f, "{n} must be rarer than forest: {a:?}");
        }
    }

    #[test]
    fn a_single_biome_covers_the_planet() {
        for name in ["hot_desert", "tundra", "tropical_rainforest"] {
            let body = planet(3, &BiomeSel::Name(name.into()));
            let a = areas(&body, 1500);
            assert_eq!(a.len(), 1, "{a:?}");
            assert!(a.contains_key(name));
        }
        // an azonal biome alone covers everything too
        let lava = planet(3, &BiomeSel::Name("lava_field".into()));
        let c = lava.climate.as_ref().unwrap();
        let s = c.sample(ClimatePoint { temp: 0.5, moist: 0.5, lava: -1.0, local: 0.0, delta: 0.0 }, 300.0, 0.0);
        assert!(s.bare_rock > 0.99 && s.grass_cover < 0.05);
    }

    /// What the showcase climate gives round a site: land share and nearest distance per biome name.
    pub(crate) fn showcase_survey(body: &BodyData, lat: f64, lon: f64, half: f64, step: f64) -> (BTreeMap<&'static str, f32>, BTreeMap<&'static str, f64>) {
        let c = body.climate.as_ref().unwrap();
        let site = crate::universe::Site::new(0, body.radius, lat, lon);
        let (mut share, mut near) = (BTreeMap::new(), BTreeMap::new());
        let n = (half / step) as i64;
        let mut land = 0.0;
        for iz in -n..=n {
            for ix in -n..=n {
                let (x, z) = (ix as f64 * step, iz as f64 * step);
                let dir = site.dir(x, z);
                let h = body.height_dir(dir, crate::procgen::Stamps::none());
                if body.has_water && h < body.sea_level {
                    continue;
                }
                let name = body.biome_name(WPos::from_d(dir * body.radius), dir.as_vec3(), h, 0.0);
                let cp = c.point(body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
                *share.entry(BIOMES[c.zonal_at(cp)].name).or_insert(0.0) += 1.0;
                land += 1.0;
                let d = x.hypot(z);
                let e = near.entry(name).or_insert(f64::MAX);
                *e = e.min(d);
            }
        }
        for v in share.values_mut() {
            *v /= land;
        }
        (share, near)
    }

    /// The showcase climate gives every zonal biome a fair share of the land, all of them within a short
    /// flight of the spawn, and the shader computes the same climate.
    #[test]
    fn showcase_gives_every_biome_a_fair_share() {
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: 2.5, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, 244, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap();
        let (share, _) = showcase_survey(&body, 10.0, 30.0, 40_000.0, 400.0);
        // (alpine takes a share of the cold climates as well as the high ground)
        let mean = 1.0 / (zonal_count() + 1) as f32;
        assert_eq!(share.len(), zonal_count() + 1, "every zonal biome and alpine has land: {share:?}");
        for (name, v) in &share {
            assert!(*v > mean * 0.12 && *v < mean * 2.5, "{name}: {v:.3} of the land (fair share {mean:.3}); {share:?}");
        }
        // the spawn of scenes/flora_test.json: every biome, the azonal ones too, within 8 km
        let (_, near) = showcase_survey(&body, SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1], 9_000.0, 150.0);
        let missing: Vec<&str> = BIOMES.iter().map(|b| b.name).filter(|n| !near.get(n).is_some_and(|d| *d <= 8_000.0)).collect();
        assert!(missing.is_empty(), "not within 8 km of the showcase spawn: {missing:?} ({near:?})");
        // the shader twin uses the same numbers
        let src = include_str!("../shaders/planet.wgsl");
        let cpu = include_str!("biomes.rs");
        let nums = |s: &str| -> Vec<String> { s.split(|ch: char| !(ch.is_ascii_digit() || ch == '.')).filter(|t| t.contains('.') && t.len() > 2).map(|t| t.to_string()).collect() };
        let cut = |s: &str, a: &str| -> String {
            let i = s.find(a).unwrap_or_else(|| panic!("'{a}' not found"));
            s[i..i + s[i..].find("\n}\n").unwrap()].to_string()
        };
        assert_eq!(nums(&cut(cpu, "pub fn showcase_tm")), nums(&cut(src, "fn showcase_tm")), "showcase climate differs between biomes.rs and planet.wgsl");
    }

    /// The biomes of a simulated planet are shared out by its map, not by the shape of its crests: with or without
    /// them the table is the same, and the meadow the start world begins on lies in broadleaf woods.
    #[test]
    fn crests_do_not_move_the_biomes() {
        use crate::universe::Cosmos;
        let scene: serde_json::Value = serde_json::from_str(include_str!("../scenes/showcase.json")).unwrap();
        let u: crate::universe::Universe = serde_json::from_value(scene["universe"].clone()).unwrap();
        let cosmos = Cosmos::build(u, 3, 40.0).unwrap();
        let home = &cosmos.bodies[cosmos.home];
        let sp = home.def.spawn.unwrap();
        let body = &home.data;
        assert!(body.geo.is_some() && body.crest > 0.0);
        let c = body.climate.as_ref().unwrap();
        let mut flat = (**body).clone();
        flat.crest = 0.0;
        let without = Climate::build(&flat, &c.sel, &c.rules, c.tilt).unwrap();
        let with = Climate::build(body, &c.sel, &c.rules, c.tilt).unwrap();
        assert!(with.cell_biome == without.cell_biome, "the crests changed which biome a climate gets");
        let d = cosmos.site(cosmos.home, sp[0], sp[1]).dir(0.0, 0.0);
        let p = WPos::from_d(d * body.radius);
        assert_eq!(body.biome_name(p, d.as_vec3(), body.height(p, d.as_vec3(), procgen::Stamps::none()), 0.0), "temperate_broadleaf_forest");
    }

    /// The modern world (scenes/modern_world.json): present-day places alone, on dry and level ground, far enough apart
    /// that each is a place of its own, and joined by highways and a railway that are planned after all of them.
    #[test]
    fn modern_world_has_room_for_its_towns() {
        let scene: serde_json::Value = serde_json::from_str(include_str!("../scenes/modern_world.json")).unwrap();
        let terra = scene["universe"]["galaxies"][0]["systems"][0]["bodies"].as_array().unwrap().iter().find(|b| b["name"] == "Terra").unwrap();
        let (seed, radius) = (terra["seed"].as_u64().unwrap() as u32, terra["radius"].as_f64().unwrap());
        let [lat, lon] = [0, 1].map(|i| terra["spawn"][i].as_f64().unwrap());
        let rules: ClimateRules = serde_json::from_value(terra["climate"].clone()).unwrap();
        let (t, bi) = procgen::preset(terra["preset"].as_str().unwrap(), radius).unwrap();
        let body = BodyData::compile("t", radius, seed, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap().with_climate_home(lat, lon);
        let site = crate::universe::Site::new(0, radius, lat, lon);
        let h = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none()) - body.sea_level;
        let build = scene["build"].as_array().unwrap();
        let mut places: Vec<(&str, f64, f64)> = vec![];
        let mut links = vec![];
        for call in build {
            let (method, p) = (call["method"].as_str().unwrap(), &call["params"]);
            assert!(crate::engine::Engine::SCENE_BUILD_TOOLS.contains(&method), "{method}");
            assert!(p["build"].as_bool().unwrap(), "{method} only plans");
            match method {
                "plan_city" | "plan_settlement" => {
                    let name = p["name"].as_str().unwrap();
                    assert!(links.is_empty(), "{name} comes after the roads");
                    assert_eq!(p["era"], "modern", "{name}");
                    let (x, z) = (p["x"].as_f64().unwrap(), p["z"].as_f64().unwrap());
                    let hs: Vec<f64> = (0..200).map(|i| (i as f64 * 2.399, 200.0 * ((i as f64 + 0.5) / 200.0).sqrt())).map(|(a, r)| h(x + r * a.cos(), z + r * a.sin()) as f64).collect();
                    let (lo, hi) = hs.iter().fold((f64::MAX, f64::MIN), |(l, u), h| (l.min(*h), u.max(*h)));
                    assert!(lo > 1.0 && hi - lo < 40.0, "{name} stands on ground from {lo:.0} to {hi:.0} m");
                    for (other, a, b) in &places {
                        assert!((x - a).hypot(z - b) > 3000.0, "{name} and {other} are too close");
                    }
                    places.push((name, x, z));
                }
                "plan_highways" | "plan_railways" => links.push(method),
                _ => {}
            }
        }
        assert_eq!(build.iter().filter(|c| c["method"] == "plan_city").count(), 3);
        assert_eq!(places.len(), 8);
        assert_eq!(links, ["plan_highways", "plan_railways", "plan_railways", "plan_railways", "plan_railways"]);
    }

    /// The start world (scenes/showcase.json) on simulated land: every biome close to the start, mountains, the sea
    /// and a river near it, and each of its towns on dry, level ground clear of the others.
    #[test]
    fn start_world_has_everything_near() {
        let scene: serde_json::Value = serde_json::from_str(include_str!("../scenes/showcase.json")).unwrap();
        let terra = scene["universe"]["galaxies"][0]["systems"][0]["bodies"].as_array().unwrap().iter().find(|b| b["name"] == "Terra").unwrap();
        let (seed, radius) = (terra["seed"].as_u64().unwrap() as u32, terra["radius"].as_f64().unwrap());
        let [lat, lon] = [0, 1].map(|i| terra["spawn"][i].as_f64().unwrap());
        let rules: ClimateRules = serde_json::from_value(terra["climate"].clone()).unwrap();
        let (t, bi) = procgen::preset(terra["preset"].as_str().unwrap(), radius).unwrap();
        let body = BodyData::compile("t", radius, seed, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap().with_climate_home(lat, lon);
        let (_, near) = showcase_survey(&body, lat, lon, 9_000.0, 100.0);
        let missing: Vec<&str> = BIOMES.iter().map(|b| b.name).filter(|n| !near.get(n).is_some_and(|d| *d <= 8_000.0)).collect();
        assert!(include_str!("../shaders/planet.wgsl").contains("const SHOWCASE_LAPSE: f32 = 0.000625;") && SHOWCASE_LAPSE == 0.000625);
        assert!(missing.is_empty(), "not within 8 km of the start: {missing:?} ({near:?})");
        let site = crate::universe::Site::new(0, radius, lat, lon);
        let h = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none()) - body.sea_level;
        let ring = |r: f64, n: usize| (0..n).map(move |i| (i as f64 * 2.399, r * ((i as f64 + 0.5) / n as f64).sqrt())).map(|(a, r)| (r * a.cos(), r * a.sin()));
        assert!(ring(30.0, 40).all(|(x, z)| h(x, z) > 5.0), "the start is dry");
        assert!(ring(12_000.0, 4000).any(|(x, z)| h(x, z) > 1200.0), "mountains near the start");
        assert!(ring(6_000.0, 1000).any(|(x, z)| h(x, z) < -5.0), "the sea near the start");
        assert!(ring(1_000.0, 4000).any(|(x, z)| body.height_water_dir(site.dir(x, z), crate::procgen::Stamps::none()).1 > body.sea_level + 0.5), "a river near the start");
        let towns: Vec<(String, f64, f64)> = scene["build"].as_array().unwrap().iter().filter(|b| b["method"] == "plan_settlement").map(|b| &b["params"]).map(|p| (p["name"].as_str().unwrap().into(), p["x"].as_f64().unwrap(), p["z"].as_f64().unwrap())).collect();
        assert_eq!(towns.len(), 7);
        for (i, (name, x, z)) in towns.iter().enumerate() {
            let hs: Vec<f32> = ring(150.0, 200).map(|(a, b)| h(x + a, z + b)).collect();
            let (lo, hi) = hs.iter().fold((f32::MAX, f32::MIN), |(l, u), h| (l.min(*h), u.max(*h)));
            assert!(lo > 1.0 && hi - lo < 25.0, "{name} stands on ground from {lo} to {hi} m");
            assert!(x.hypot(*z) > 700.0, "{name} is too near the start");
            for (other, a, b) in &towns[..i] {
                assert!((x - a).hypot(z - b) > 900.0, "{name} and {other} are too close");
            }
        }
    }

    /// Round its home site the showcase is exactly as without one; far away the planet's own climate rules,
    /// with deserts in the subtropics, boreal forest and tundra in the north and ice at the poles.
    #[test]
    fn showcase_holds_round_its_home() {
        let (t, bi) = procgen::preset("showcase", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: 2.5, ..Default::default() };
        let all = BodyData::compile("t", 320_000.0, 244, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap();
        let home = all.clone().with_climate_home(SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        let (c0, c1) = (all.climate.as_ref().unwrap(), home.climate.as_ref().unwrap());
        assert_eq!(c0.cell_biome, c1.cell_biome, "the showcase's table is kept");
        let site = crate::universe::Site::new(0, 320_000.0, SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        let at = |c: &Climate, body: &BodyData, x: f64, z: f64| {
            let dir = site.dir(x, z);
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            c.point(body, WPos::from_d(dir * body.radius), dir.as_vec3(), h)
        };
        for i in 0..400 {
            let (a, r) = (i as f64 * 2.399, 7_000.0 * ((i as f64 + 0.5) / 400.0).sqrt());
            let (x, z) = (r * a.cos(), r * a.sin());
            assert_eq!(at(c0, &all, x, z), at(c1, &home, x, z), "changed {r:.0} m from the spawn");
        }
        // far away: the planet's bands
        let mut by_band: BTreeMap<i32, BTreeMap<&str, f32>> = BTreeMap::new();
        let mut rng = procgen::Rng::new(9);
        for _ in 0..6000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            let dir = DVec3::new(s * a.cos(), z, s * a.sin());
            if dir.dot(site.up) > (90_000.0f64 / 320_000.0).cos() {
                continue;
            }
            let h = home.height_dir(dir, crate::procgen::Stamps::none());
            if h < home.sea_level {
                continue;
            }
            let cp = c1.point(&home, WPos::from_d(dir * home.radius), dir.as_vec3(), h);
            *by_band.entry((z.asin().to_degrees().abs() / 30.0) as i32).or_default().entry(BIOMES[c1.zonal_at(cp)].name).or_insert(0.0) += 1.0;
        }
        let share = |b: i32, names: &[&str]| {
            let m = &by_band[&b];
            names.iter().map(|n| m.get(n).copied().unwrap_or(0.0)).sum::<f32>() / m.values().sum::<f32>()
        };
        assert!(share(0, &["tropical_rainforest", "tropical_dry_forest", "savanna", "hot_desert", "rocky_desert", "semi_arid_shrubland"]) > 0.6, "{by_band:?}");
        assert!(share(0, &["hot_desert", "rocky_desert", "semi_arid_shrubland", "canyonlands"]) > 0.08, "deserts: {by_band:?}");
        assert!(share(1, &["taiga", "temperate_mixed_forest", "temperate_broadleaf_forest", "montane_conifer_forest", "steppe", "prairie", "heath", "mediterranean_scrub"]) > 0.5, "{by_band:?}");
        assert!(share(2, &["ice_sheet", "tundra", "taiga", "steppe"]) > 0.6, "{by_band:?}");
        assert!(share(0, &["alpine", "ice_sheet", "tundra"]) + share(1, &["alpine"]) < 0.05, "{by_band:?}");
        // the moves reach the shader as they are
        let w = c1.gpu_far_remap();
        for (e, (a, b)) in c1.far_remap.iter().enumerate() {
            let v = (w[e / 2] >> (16 * (e % 2))) & 0xfff;
            assert_eq!((v & 63, v >> 6), (*a as u32, *b as u32));
        }
    }

    /// The showcase planet's own terrain (preset `showcase`): the land round the spawn is earthlike's to the
    /// metre, about 30% of the planet is land, and lakes are few.
    #[test]
    fn showcase_terrain_keeps_the_spawn() {
        let (t0, b0) = procgen::preset("earthlike", 320_000.0).unwrap();
        let (t1, b1) = procgen::preset("showcase", 320_000.0).unwrap();
        let a = BodyData::compile("t", 320_000.0, 244, &t0, &b0).unwrap();
        let b = BodyData::compile("t", 320_000.0, 244, &t1, &b1).unwrap();
        let site = crate::universe::Site::new(0, 320_000.0, SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        for i in 0..3000 {
            let (ang, r) = (i as f64 * 2.399, 5_500.0 * ((i as f64 + 0.5) / 3000.0).sqrt());
            let dir = site.dir(r * ang.cos(), r * ang.sin());
            assert_eq!(a.height_water_dir(dir, crate::procgen::Stamps::none()), b.height_water_dir(dir, crate::procgen::Stamps::none()), "changed {r:.0} m from the spawn");
        }
        let (mut land, mut n) = (0.0, 0.0);
        let mut rng = procgen::Rng::new(3);
        for _ in 0..20000 {
            let z = rng.next() * 2.0 - 1.0;
            let ang = rng.next() * std::f64::consts::TAU;
            let s = (1.0 - z * z).sqrt();
            n += 1.0;
            if b.height_dir(DVec3::new(s * ang.cos(), z, s * ang.sin()), crate::procgen::Stamps::none()) >= b.sea_level { land += 1.0; }
        }
        assert!((0.26..0.36).contains(&(land / n)), "land {:.3}", land / n);
    }

    #[test]
    fn all_biomes_appear_on_an_all_planet() {
        let body = planet(11, &BiomeSel::Name("all".into()));
        let a = areas(&body, 8000);
        assert!(a.len() >= zonal_count() - 3, "an 'all' planet shows only {} zonal biomes: {a:?}", a.len());
    }

    #[test]
    fn unknown_names_are_refused_and_unknown_species_skipped() {
        let e = BiomeSel::Name("forrest".into()).weights().unwrap_err();
        assert!(e.contains("unknown biome"), "{e}");
        assert!(BiomeSel::parse_words(&["forest:3", "tundra:1", "desert"]).is_ok());
        assert!(BiomeSel::parse_words(&["forest:x"]).is_err());
        assert!(mix(&[("forest", 0.0)]).weights().is_err());
        let known = ["oak", "beech", "pine"];
        let i = find("temperate_broadleaf_forest").unwrap();
        let sp = resolve_species(i, &known);
        assert_eq!(sp.len(), 2, "oak and beech are known, the rest of the list is skipped: {sp:?}");
        assert!(resolve_species(find("hot_desert").unwrap(), &known).is_empty());
    }

    #[test]
    fn biomes_blend_smoothly() {
        let body = planet(5, &BiomeSel::Name("all".into()));
        let c = body.climate.as_ref().unwrap();
        let mut prev = c.sample(ClimatePoint { temp: 0.0, moist: 0.3, lava: -1.0, local: 0.0, delta: 0.0 }, 100.0, 0.0);
        for i in 1..2000 {
            let t = i as f32 / 2000.0;
            let s = c.sample(ClimatePoint { temp: t, moist: 0.3 + 0.4 * t, lava: -1.0, local: 0.0, delta: 0.0 }, 100.0, 0.0);
            assert!((s.grass_cover - prev.grass_cover).abs() < 0.02 && (s.forest - prev.forest).abs() < 0.02 && (s.bare - prev.bare).length() < 0.02, "hard switch at temperature {t}");
            prev = s;
        }
    }

    /// Latitude rules the climate: both hemispheres, on the default planet and on planets with other rules.
    #[test]
    fn latitude_rules_the_climate() {
        let all = BiomeSel::Name("all".into());
        let body = planet(7, &all);
        let c = body.climate.as_ref().unwrap();
        let mut rng = procgen::Rng::new(77);
        let mean_temp = |c: &Climate, body: &BodyData, lat_deg: f64, rng: &mut procgen::Rng| -> f32 {
            let mut sum = 0.0;
            for _ in 0..300 {
                let lon = rng.next() * std::f64::consts::TAU;
                let (sl, cl) = lat_deg.to_radians().sin_cos();
                let dir = DVec3::new(cl * lon.cos(), sl, cl * lon.sin());
                // sea-level climate: the height only cools
                sum += c.point(body, WPos::from_d(dir * body.radius), dir.as_vec3(), body.sea_level).temp;
            }
            sum / 300.0
        };
        for sign in [1.0, -1.0] {
            let (e, m, p) = (mean_temp(c, &body, 2.0 * sign, &mut rng), mean_temp(c, &body, 60.0 * sign, &mut rng), mean_temp(c, &body, 88.0 * sign, &mut rng));
            assert!(e > m + 0.3 && m > p + 0.1, "equator {e}, 60 degrees {m}, pole {p}");
        }
        // no rainforest beyond the tropics, no ice sheet in them
        let mut rain = 0;
        for _ in 0..40_000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let sn = (1.0 - z * z).sqrt();
            let dir = DVec3::new(sn * a.cos(), z, sn * a.sin());
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            if h < body.sea_level {
                continue;
            }
            let lat = z.asin().to_degrees().abs();
            let name = BIOMES[c.zonal_at(c.point(&body, WPos::from_d(dir * body.radius), dir.as_vec3(), h))].name;
            if name == "tropical_rainforest" {
                rain += 1;
                assert!(lat < 35.0, "tropical rainforest at {lat} degrees");
            }
            assert!(!(name == "ice_sheet" && lat < 35.0 && h < body.sea_level + 300.0), "ice sheet at {lat} degrees, {h} m");
        }
        assert!(rain > 100, "the default planet has a rainforest belt ({rain} samples)");
        // weights work inside the rules: a planet asked for mostly rainforest still has none near the poles
        let jungle = planet(7, &mix(&[("tropical_rainforest", 6.0), ("taiga", 1.0), ("tundra", 1.0)]));
        let cj = jungle.climate.as_ref().unwrap();
        for lat in [70.0f64, -70.0] {
            let (sl, cl) = lat.to_radians().sin_cos();
            for k in 0..60 {
                let lon = k as f64 * 0.1;
                let dir = DVec3::new(cl * lon.cos(), sl, cl * lon.sin());
                let cp = cj.point(&jungle, WPos::from_d(dir * jungle.radius), dir.as_vec3(), jungle.sea_level + 50.0);
                assert_ne!(BIOMES[cj.zonal_at(cp)].name, "tropical_rainforest", "rainforest at {lat} degrees");
            }
        }
        // the rules move the bands: a cold planet has its ice further from the pole, a tilted one a weaker gradient
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let cold = BodyData::compile("t", 320_000.0, 7, &t, &bi).unwrap().with_biomes(&all, &ClimateRules { temperature: 0.8, ..Default::default() }, 20.8).unwrap();
        let tilted = BodyData::compile("t", 320_000.0, 7, &t, &bi).unwrap().with_biomes(&all, &ClimateRules::default(), 45.0).unwrap();
        let (cc, ct) = (cold.climate.as_ref().unwrap(), tilted.climate.as_ref().unwrap());
        assert!(cc.latitude_of(0.08).unwrap() < c.latitude_of(0.08).unwrap() - 3.0);
        assert!(ct.grad < c.grad * 0.8);
        assert!(ClimateRules { wetness: 3.0, ..Default::default() }.check().is_err());
    }

    /// A scene keeps the biome mix of a body; a body without one keeps the old single-biome rules.
    #[test]
    fn scenes_keep_the_mix_and_old_scenes_load() {
        use crate::universe::{Cosmos, Universe};
        let mut u = Universe::default_system(42, 320_000.0);
        let old = serde_json::to_string(&u).unwrap();
        assert!(!old.contains("\"biomes\""), "a body without a mix writes no biomes field");
        let legacy = Cosmos::build(serde_json::from_str(&old).unwrap(), 42, 40.0).unwrap();
        assert!(legacy.bodies[legacy.home].data.climate.is_none());
        u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap().biomes = Some(mix(&[("forest", 3.0), ("tundra", 1.0), ("desert", 1.0)]));
        let a = Cosmos::build(u.clone(), 42, 40.0).unwrap();
        let back: Universe = serde_json::from_str(&serde_json::to_string(&u).unwrap()).unwrap();
        let b = Cosmos::build(back, 42, 40.0).unwrap();
        let (ca, cb) = (a.bodies[a.home].data.climate.clone().unwrap(), b.bodies[b.home].data.climate.clone().unwrap());
        assert_eq!(ca.cell_biome, cb.cell_biome);
        assert_eq!(ca.lut, cb.lut);
    }

    /// Writes scenes/biomes/*.json: test planets, and for every biome a scene whose spawn site
    /// lies in the middle of that biome (for the standard shots). Run with --ignored --nocapture.
    #[test]
    #[ignore]
    fn write_biome_test_scenes() {
        use crate::universe::{latlon_from_dir, Universe};
        let dir_out = concat!(env!("CARGO_MANIFEST_DIR"), "/scenes/biomes");
        std::fs::create_dir_all(dir_out).unwrap();
        let write = |file: &str, seed: u32, sel: &BiomeSel, spawn: Option<[f64; 2]>| {
            let mut u = Universe::default_system(seed, 320_000.0);
            let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
            terra.biomes = Some(sel.clone());
            terra.spawn = spawn;
            // the home planet takes its seed from the settings
            let scene = serde_json::json!({"settings": {"seed": seed}, "universe": u, "entities": [], "terrain_edits": [], "scripts": []});
            std::fs::write(format!("{dir_out}/{file}.json"), serde_json::to_string_pretty(&scene).unwrap()).unwrap();
        };
        let mixed = mix(&[("forest", 3.0), ("tundra", 1.0), ("hot_desert", 1.0), ("tropical_rainforest", 1.0), ("prairie", 1.0)]);
        write("planet_mix", 42, &mixed, None);
        let all = BiomeSel::Name("all".into());
        write("planet_all", 7, &all, None);
        // (a whole planet of canyon country, for looking at its landforms)
        write("planet_canyonlands", 7, &BiomeSel::Name("canyonlands".into()), None);
        // exactly the body the engine builds from these scenes (home seed and sea level included)
        let mut u = Universe::default_system(7, 320_000.0);
        u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap().biomes = Some(all.clone());
        let cosmos = crate::universe::Cosmos::build(u, 7, 40.0).unwrap();
        let body = cosmos.bodies[cosmos.home].data.clone();
        let c = body.climate.as_ref().unwrap();
        println!("areas on the 'all' planet: {:?}", areas(&body, 8000));
        println!("areas on the mix planet: {:?}", areas(&planet(42, &mixed), 8000));
        let mut rng = procgen::Rng::new(4242);
        // the site whose climate is most typical of the biome (not the first outlier found)
        let mut found: BTreeMap<&'static str, (f64, f64, f32)> = BTreeMap::new();
        let mut typical: BTreeMap<&'static str, f32> = BTreeMap::new();
        for _ in 0..300_000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let sn = (1.0 - z * z).sqrt();
            let dir = DVec3::new(sn * a.cos(), z, sn * a.sin());
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            if h < body.sea_level + 0.6 {
                continue;
            }
            let nrm = body.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
            let slope = 1.0 - nrm.dot(dir.as_vec3());
            let name = body.biome_name(WPos::from_d(dir * body.radius), dir.as_vec3(), h, slope);
            if slope > 0.03 {
                continue;
            }
            let def = &BIOMES[find(name).unwrap()];
            let cp = c.point(&body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
            // zonal: the most typical climate; azonal: where its rule holds most fully (and, for the
            // wetlands, not under the snow of a polar neighbour)
            let alt = (h - body.zero_level()).max(0.0);
            let odd = match AZONAL.iter().position(|a| *a == name) {
                Some(k) => 1.0 - c.azonal_weights(cp, alt, slope)[k] + c.sample(cp, alt, slope).snow,
                None => (cp.temp - def.temp.0).abs() + (cp.moist - def.moist.0).abs(),
            };
            if typical.get(name).is_some_and(|t| *t <= odd) {
                continue;
            }
            // well inside the biome: the same name 250 m away on four sides (coastal strips are narrow: 15 m)
            let wetland = matches!(name, "marsh" | "bog" | "river_floodplain");
            let coastal = BIOMES[find(name).unwrap()].coast > 0.0 && !wetland;
            let (t1, t2) = procgen::tangent_basis(dir.as_vec3());
            let zonal = find(name).unwrap() < zonal_count();
            let r = if coastal { 15.0 } else if wetland { 40.0 } else { 250.0 };
            let same = [(t1, 1.0), (-t1, 1.0), (t2, 1.0), (-t2, 1.0), (t1, 6.0), (-t1, 6.0), (t2, 6.0), (-t2, 6.0)].iter().all(|(t, far)| {
                if *far > 1.0 && !zonal {
                    return true;
                }
                let d2 = (dir + t.as_dvec3() * (r * far / body.radius)).normalize();
                let h2 = body.height_dir(d2, crate::procgen::Stamps::none());
                h2 > body.sea_level - if coastal { 3.0 } else { 0.0 } && (coastal || body.biome_name(WPos::from_d(d2 * body.radius), d2.as_vec3(), h2, 0.0) == name)
            });
            if same {
                let (lat, lon) = latlon_from_dir(dir);
                found.insert(name, (lat, lon, h));
                typical.insert(name, odd);
            }
        }
        for (name, (lat, lon, h)) in &found {
            println!("{name:28} lat {lat:8.3} lon {lon:8.3} height {h:7.1}");
            write(&format!("site_{name}"), 7, &all, Some([*lat, *lon]));
        }
        for d in BIOMES {
            if !found.contains_key(d.name) {
                println!("{:28} NOT FOUND on this planet", d.name);
            }
        }
        let _ = c;
    }

    /// The shader reads the table with the same layout and the same constants as `Climate::sample`.
    #[test]
    fn shader_twin_matches() {
        let src = include_str!("../shaders/planet.wgsl");
        assert!(src.contains(&format!("const BIOME_GRID: i32 = {GRID};")));
        assert!(src.contains(&format!("const BIOME_AZONAL: i32 = {};", AZONAL.len())));
        assert!(src.contains(&format!("const BIOME_VEC4: i32 = {LUT_VEC4};")));
        assert!(src.contains(&format!("lut: array<vec4f, {}>", 8 * LUT_CELLS * LUT_VEC4)));
        // every number of the CPU twin appears in the shader twin, in the same order
        let cpu = include_str!("biomes.rs");
        let body_of = |s: &str, start: &str, end: &str| -> Vec<String> {
            let a = s.find(start).unwrap_or_else(|| panic!("'{start}' not found"));
            let e = a + s[a..].find(end).unwrap();
            let mut out = vec![];
            let mut cur = String::new();
            for ch in s[a..e].chars() {
                if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty()) {
                    cur.push(ch);
                } else {
                    if cur.contains('.') && cur.len() > 2 {
                        out.push(cur.trim_end_matches('0').trim_end_matches('.').to_string());
                    }
                    cur.clear();
                }
            }
            out
        };
        assert_eq!(body_of(cpu, "pub fn azonal_weights", "\n    }\n"), body_of(src, "fn azonal_weights", "\n}\n"), "azonal rules differ between biomes.rs and planet.wgsl");
        assert_eq!(body_of(cpu, "pub fn point(&self", "\n    }\n"), body_of(src, "fn climate_point", "\n}\n"), "climate model differs between biomes.rs and planet.wgsl");
        assert_eq!(body_of(cpu, "fn planet_tm(&self", "\n    }\n"), body_of(src, "fn planet_tm", "\n}\n"), "planet climate differs between biomes.rs and planet.wgsl");
        assert_eq!(body_of(cpu, "pub fn far_tm(", "\n}\n"), body_of(src, "fn far_tm", "\n}\n"), "far climate differs between biomes.rs and planet.wgsl");
        assert!(src.contains(&format!("smoothstep({:.1}, {:.1}, e)", SHOWCASE_KEEP, SHOWCASE_KEEP + SHOWCASE_SPAN)) && src.contains(&format!("-{SHOWCASE_WARP:.1}, {SHOWCASE_WARP:.1})")), "showcase border differs");
        assert!(src.contains(&format!("const FAR_LAVA: f32 = {FAR_LAVA:?};")) && src.contains(&format!("const FAR_LOCAL: f32 = {FAR_LOCAL:?};")) && src.contains("const FAR_LAPSE: f32 = 1.0 / 5500.0;"));
        assert!(src.contains(&format!("e < {FAR_REMAP}u")));
        // a blend layer's band upside down (the showcase's lakes): the same on both sides
        let pg = include_str!("procgen.rs");
        assert!(pg.contains("} else if l.x[1] < l.x[0] {") && pg.contains("t *= 1.0 - smoothstep(self.sea_level + l.x[1], self.sea_level + l.x[0], h);"));
        assert!(src.contains("else if (l.x.y < l.x.x) { t *= 1.0 - smoothstep(sea + l.x.y, sea + l.x.x, h); }"), "blend band differs between procgen.rs and planet.wgsl");
        // the variants inside a biome: the same fields, thresholds and limits on both sides
        assert!(src.contains(&format!("const VARY_VEC4: i32 = {VARY_VEC4};")));
        assert!(src.contains(&format!("rows: array<vec4f, {}>", 8 * LUT_CELLS * VARY_VEC4)));
        assert_eq!(body_of(cpu, "pub fn variant(cp", "\n    }\n")[..], body_of(src, "fn variant_weights", "\n}\n")[..], "variant fields differ between biomes.rs and planet.wgsl");
        let clamps = |s: &str, a: &str, e: &str| body_of(s, a, e);
        assert_eq!(clamps(cpu, "v[0].w = (v[0].w + add.0.x)", "BiomeSample::from_rows"), clamps(src, "v.a.w = clamp(v.a.w + add.a.x", "return v;"), "variant limits differ between biomes.rs and planet.wgsl");
    }

    /// Every biome has regions that differ, the `variation` dial scales them and 0 gives the plain rows back.
    #[test]
    fn variants_inside_a_biome() {
        let body = planet(11, &BiomeSel::Name("all".into()));
        let c = body.climate.as_ref().unwrap();
        let flat = body.clone().with_flora(&FloraRules::try_from(serde_json::json!({"variation": 0.0})).unwrap()).unwrap();
        let c0 = flat.climate.as_ref().unwrap();
        assert!(c0.vary.iter().all(|v| *v == Vec4::ZERO) && c.vary.iter().any(|v| *v != Vec4::ZERO));
        assert_eq!(c.lut, c0.lut);
        // with the dial at 0 a sample is the blend of the rows alone, whatever the fields say
        let mut plain = (**c).clone();
        plain.vary.iter_mut().for_each(|v| *v = Vec4::ZERO);
        let mut rng = procgen::Rng::new(5);
        let (mut differ, mut n) = (0, 0);
        let mut share = [0.0f32; 5];
        for _ in 0..4000 {
            let cp = ClimatePoint { temp: rng.next() as f32, moist: rng.next() as f32, lava: (rng.next() * 2.0 - 1.0) as f32, local: (rng.next() * 2.0 - 1.0) as f32, delta: 0.0 };
            let (alt, slope) = (rng.next() as f32 * 60.0, rng.next() as f32 * 0.1);
            let (a, b0, b1) = (plain.sample(cp, alt, slope), c0.sample(cp, alt, slope), c.sample(cp, alt, slope));
            assert_eq!(a, b0);
            let vw = Climate::variant(cp);
            assert!(vw.iter().all(|x| (0.0..=1.0).contains(x)) && vw[0] * vw[1] == 0.0 && vw[2] * vw[3] == 0.0);
            if vw[0] + vw[1] + vw[2] + vw[3] == 0.0 {
                assert_eq!(a, b1);
            }
            for v in [b1.grass_cover, b1.forest, b1.scrub, b1.sand, b1.stones, b1.bare_rock, b1.pools, b1.wet] {
                assert!((0.0..=1.0).contains(&v));
            }
            // colours, snow and the conifer share are the biome's own everywhere
            assert!(a.rock_tint == b1.rock_tint && a.snow == b1.snow && a.conifer == b1.conifer && a.arid == b1.arid);
            n += 1;
            differ += (a != b1) as i32;
        }
        assert!(differ * 3 > n, "only {differ} of {n} places differ from the plain biome");
        // the fields as the planet really has them: every variant holds a fair share of the land
        let mut land = 0.0;
        let mut rim = [0.0f32; 5];
        for _ in 0..6000 {
            let z = rng.next() * 2.0 - 1.0;
            let a = rng.next() * std::f64::consts::TAU;
            let dir = DVec3::new((1.0 - z * z).sqrt() * a.cos(), z, (1.0 - z * z).sqrt() * a.sin());
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            if h < body.sea_level {
                continue;
            }
            let cp = c.point(&body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
            let vw = Climate::variant(cp);
            land += 1.0;
            // (the land around the lava fields and in them: they follow the same noise)
            if cp.lava > 0.12 {
                rim[4] += 1.0;
                for k in 0..4 {
                    rim[k] += (vw[k] > 0.5) as i32 as f32;
                }
            }
            for k in 0..4 {
                share[k] += (vw[k] > 0.5) as i32 as f32;
            }
            share[4] += (vw[0] + vw[1] + vw[2] < 0.1) as i32 as f32;
        }
        let share = share.map(|x| x / land);
        println!("land where a variant rules: lush {:.2} sparse {:.2} other {:.2} old {:.2}, plain {:.2}", share[0], share[1], share[2], share[3], share[4]);
        assert!(share.iter().all(|x| *x > 0.08 && *x < 0.5), "{share:?}");
        // no variant keeps to the lava fields or away from them
        let rim: Vec<f32> = (0..4).map(|k| rim[k] / rim[4]).collect();
        println!("around and in the lava fields: {rim:.2?}");
        assert!((0..4).all(|k| rim[k] > share[k] * 0.6 && rim[k] < share[k] * 1.5), "{rim:?} against {share:?}");
        // the desert's variants are what they are meant to be: a dune sea without plants, stone pavement, cactus country
        let d = find("hot_desert").unwrap();
        let one = planet(11, &BiomeSel::Name("hot_desert".into()));
        let c1 = one.climate.as_ref().unwrap();
        // (a place in the fields where variant `k` rules alone; 4 = none does)
        let field = |k: usize| {
            let mut r = procgen::Rng::new(3);
            loop {
                let (lava, local) = ((r.next() * 2.0 - 1.0) as f32, (r.next() * 2.0 - 1.0) as f32);
                let vw = Climate::variant(ClimatePoint { temp: 0.5, moist: 0.5, lava, local, delta: 0.0 });
                if lava < 0.2 && (0..4).all(|i| vw[i] == if i == k { 1.0 } else { 0.0 }) {
                    return (lava, local);
                }
            }
        };
        let at = |k: usize| {
            let (lava, local) = field(k);
            let cp = ClimatePoint { temp: 0.8, moist: 0.06, lava, local, delta: 0.0 };
            (c1.sample(cp, 50.0, 0.0), c1.vary_at(d, &[0.0; AZONAL.len()], Climate::variant(cp), 1.0))
        };
        let (dune, reg, cactus, plain) = (at(2), at(1), at(0), at(4));
        assert!(dune.0.sand == 1.0 && dune.0.grass_cover == 0.0 && dune.0.scrub == 0.0 && BIOMES[d].open + dune.1.open <= 0.0 && dune.1.under == 0.0 && dune.1.rocks == 0.0);
        assert!(reg.0.bare.x < plain.0.bare.x * 0.8 && reg.0.stones > 0.7 && reg.0.sand < 0.3 && cactus.0.scrub > 0.15 && cactus.1.open > 0.03 && cactus.1.sp("acacia") > 2.0);
        assert!(plain.0 == BiomeSample::from_rows(&rows_of(&BIOMES[d])) && plain.1.open == 0.0 && plain.1.stand == 1.0 && plain.1.sp("acacia") == 1.0);
        // a forest: closed, open, meadow, old growth
        let f = find("temperate_broadleaf_forest").unwrap();
        let w = planet(11, &BiomeSel::Name("forest".into()));
        let cw = w.climate.as_ref().unwrap();
        let at = |k: usize| {
            let (lava, local) = field(k);
            // (the middle of a table cell: between two the variants fade)
            let cp = ClimatePoint { temp: 0.5625, moist: 0.6875, lava, local, delta: 0.0 };
            (cw.sample(cp, 50.0, 0.0), cw.vary_at(f, &[0.0; AZONAL.len()], Climate::variant(cp), 1.0))
        };
        let (dense, open, meadow, old) = (at(0), at(1), at(2), at(3));
        assert!(dense.0.forest > 0.9 && open.0.forest < 0.4 && meadow.0.forest < 0.2 && old.0.forest == BIOMES[f].forest && old.0.grass_tint.y < BIOMES[f].grass_tint[1] && dense.0.grass_tint.x < open.0.grass_tint.x);
        assert!(dense.1.stand > 1.3 && dense.1.size < 0.9 && open.1.stand < 0.7 && old.1.size > 1.3 && old.1.sp("beech") > 1.5);
        // the catalogue names them
        assert_eq!(catalogue()[0]["variants"].as_array().unwrap().len(), 4);
    }
}

#[cfg(test)]
mod showcase_probe {
    use super::*;
    use crate::procgen::BodyData;

    /// Survey of the showcase climate round lat 0 lon 0 for a seed: `SEED=244 cargo test --release showcase_survey_print -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn showcase_survey_print() {
        let seed: u32 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(244);
        let km: f32 = std::env::var("KM").ok().and_then(|s| s.parse().ok()).unwrap_or(2.5);
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: km, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, seed, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap();
        let (share, _) = super::tests::showcase_survey(&body, 10.0, 30.0, 40_000.0, 400.0);
        let lat: f64 = std::env::var("LAT").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let lon: f64 = std::env::var("LON").ok().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let (_, near) = super::tests::showcase_survey(&body, lat, lon, 15_000.0, 150.0);
        // nearest flat dry spot of each biome round the site, for placing towns (x east, z south, metres)
        let c = body.climate.as_ref().unwrap();
        let site = crate::universe::Site::new(0, body.radius, lat, lon);
        let mut spots: BTreeMap<&str, (f64, f64, f64)> = BTreeMap::new();
        for iz in -40..=40 {
            for ix in -40..=40 {
                let (x, z) = (ix as f64 * 150.0, iz as f64 * 150.0);
                let dir = site.dir(x, z);
                let h = body.height_dir(dir, crate::procgen::Stamps::none());
                if h < body.sea_level + 4.0 || x.hypot(z) < 500.0 {
                    continue;
                }
                // the same biome all round (300 m) and gentle ground
                let cp = c.point(&body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
                let name = BIOMES[c.zonal_at(cp)].name;
                let ok = [(300.0, 0.0), (-300.0, 0.0), (0.0, 300.0), (0.0, -300.0)].iter().all(|(dx, dz)| {
                    let d2 = site.dir(x + dx, z + dz);
                    let h2 = body.height_dir(d2, crate::procgen::Stamps::none());
                    h2 > body.sea_level + 2.0 && (h2 - h).abs() < 25.0 && BIOMES[c.zonal_at(c.point(&body, WPos::from_d(d2 * body.radius), d2.as_vec3(), h2))].name == name
                });
                if ok {
                    let d = x.hypot(z);
                    let e = spots.entry(name).or_insert((f64::MAX, 0.0, 0.0));
                    if d < e.0 {
                        *e = (d, x, z);
                    }
                }
            }
        }
        for (n, (d, x, z)) in &spots {
            println!("spot {n:28} x {x:7.0} z {z:7.0}  ({d:.0} m)");
        }
        for b in BIOMES {
            println!("{:28} share {:6.3}  nearest {:8.0} m", b.name, share.get(b.name).copied().unwrap_or(0.0), near.get(b.name).copied().unwrap_or(f64::NAN));
        }
    }

    /// Sites where the most biomes are close: `SEED=244 cargo test --release showcase_spawns -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn showcase_spawns() {
        let seed: u32 = std::env::var("SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(244);
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: 2.5, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, seed, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap();
        let mut best = vec![];
        let mut rng = procgen::Rng::new(7);
        for _ in 0..160 {
            let (lat, lon) = (rng.next() * 30.0 - 15.0, rng.next() * 360.0 - 180.0);
            let site = crate::universe::Site::new(0, body.radius, lat, lon);
            let d0 = site.dir(0.0, 0.0);
            let h0 = body.height_dir(d0, crate::procgen::Stamps::none());
            if h0 < body.sea_level + 15.0 {
                continue;
            }
            let (_, near) = super::tests::showcase_survey(&body, lat, lon, 9_000.0, 250.0);
            let within: Vec<f64> = BIOMES.iter().map(|b| near.get(b.name).copied().unwrap_or(1e6)).collect();
            let n8 = within.iter().filter(|d| **d <= 8_000.0).count();
            let worst = within.iter().cloned().filter(|d| *d < 1e6).fold(0.0, f64::max);
            let spawn = body.biome_name(WPos::from_d(d0 * body.radius), d0.as_vec3(), h0, 0.0);
            best.push((n8, -(worst as i64), lat, lon, spawn, h0));
        }
        best.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        for b in best.iter().take(10) {
            println!("{:2} biomes within 8 km, farthest {:6} m: lat {:.4} lon {:.4}  spawn {} at {:.0} m", b.0, -b.1, b.2, b.3, b.4, b.5);
        }
    }

    /// Start places on simulated land, where the most biomes, a coast, a river and mountains are close:
    /// `SEED=244 KM=2.5 cargo test --release start_places -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn start_places() {
        use rayon::prelude::*;
        let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
        let (t, bi) = procgen::preset("simulated", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: env("KM", 2.5) as f32, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, env("SEED", 244.0) as u32, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap();
        let mut rng = procgen::Rng::new(7);
        let (reach, step) = (8_000.0, 250.0);
        let sites: Vec<(f64, f64)> = (0..env("TRIES", 3000.0) as usize).map(|_| (env("LAT", 0.0) + (rng.next() * 2.0 - 1.0) * env("SPAN", 38.0), env("LON", 0.0) + (rng.next() * 2.0 - 1.0) * env("SPAN", 180.0))).collect();
        let mut best: Vec<_> = sites
            .into_par_iter()
            .filter_map(|(lat, lon)| {
                let site = crate::universe::Site::new(0, body.radius, lat, lon);
                let h = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none()) - body.sea_level;
                // a coarse look first: land here, some sea and some high ground about
                let ring: Vec<f32> = (0..90).map(|i| (i as f64 * 2.399, 9_000.0 * ((i as f64 + 0.5) / 90.0).sqrt())).map(|(a, r)| h(r * a.cos(), r * a.sin())).collect();
                let sea = ring.iter().filter(|h| **h < 0.0).count() as f32 / 90.0;
                let top = ring.iter().cloned().fold(0.0, f32::max);
                if !(0.06..0.45).contains(&sea) || top < 350.0 {
                    return None;
                }
                let n = (reach / step) as i64;
                let mut near: BTreeMap<&str, f64> = BTreeMap::new();
                let (mut flat, mut land) = (0.0, 0.0f32);
                let mut home: Option<(f64, f64, f64)> = None;
                for iz in -n..=n {
                    for ix in -n..=n {
                        let (x, z) = (ix as f64 * step, iz as f64 * step);
                        let d = x.hypot(z);
                        let a = h(x, z);
                        if d > reach || a < 0.0 {
                            continue;
                        }
                        let slope = (h(x + 40.0, z) - a).hypot(h(x, z + 40.0) - a) / 40.0;
                        let dir = site.dir(x, z);
                        let name = body.biome_name(WPos::from_d(dir * body.radius), dir.as_vec3(), a + body.sea_level, slope);
                        land += 1.0;
                        flat += (slope < 0.08) as u32 as f32;
                        let e = near.entry(name).or_insert(f64::MAX);
                        *e = e.min(d);
                        if d < 2_500.0 && slope < 0.05 && (12.0..160.0).contains(&a) && name == "temperate_broadleaf_forest" && home.is_none_or(|h| d < h.2) {
                            home = Some((x, z, d));
                        }
                    }
                }
                let g = body.geo.as_ref().unwrap();
                let river = (0..1200).map(|i| (i as f64 * 2.399, 5_000.0 * ((i as f64 + 0.5) / 1200.0).sqrt())).map(|(a, r)| (r, g.at(WPos::from_d(site.dir(r * a.cos(), r * a.sin()) * body.radius), site.dir(r * a.cos(), r * a.sin()).as_vec3(), true))).filter(|(_, g)| g.d < g.hw * 3.0).map(|(r, _)| r).fold(1e9, f64::min);
                let (hx, hz, _) = home?;
                let (hlat, hlon) = crate::universe::latlon_from_dir(site.dir(hx, hz) * body.radius);
                let missing: Vec<&str> = BIOMES.iter().map(|b| b.name).filter(|n| !near.contains_key(n)).collect();
                Some((near.len(), flat / land, hlat, hlon, sea, top, river, missing))
            })
            .collect();
        best.sort_by(|a, b| (b.0 as f32 + b.1 * 4.0 - (b.6 > 4000.0) as u32 as f32 * 1.5).total_cmp(&(a.0 as f32 + a.1 * 4.0 - (a.6 > 4000.0) as u32 as f32 * 1.5)));
        println!("{} places", best.len());
        for b in best.iter().take(14) {
            println!("{:2} biomes within 8 km, level {:.2}, lat {:.4} lon {:.4}, sea {:.2}, top {:4.0} m, river {:5.0} m, without {:?}", b.0, b.1, b.2, b.3, b.4, b.5, b.6, b.7);
        }
    }

    /// The land round a start place as numbers, for choosing where the towns go: `OUT` gets a square of
    /// 2 x `HALF` m in steps of `STEP` m, row by row from the north-west, five 32-bit floats a point: height above
    /// the sea, slope (rise over run), biome (index in `BIOMES`), metres to the nearest river, share of a lake.
    #[test]
    #[ignore]
    fn start_land() {
        use rayon::prelude::*;
        let env = |k: &str, d: f64| std::env::var(k).ok().and_then(|s| s.parse().ok()).unwrap_or(d);
        let (t, bi) = procgen::preset("simulated", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: env("KM", 2.5) as f32, ..Default::default() };
        let (lat, lon) = (env("LAT", SHOWCASE_SPAWN[0]), env("LON", SHOWCASE_SPAWN[1]));
        let body = BodyData::compile("t", 320_000.0, env("SEED", 244.0) as u32, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap().with_climate_home(lat, lon);
        let site = crate::universe::Site::new(0, body.radius, lat, lon);
        let (half, step) = (env("HALF", 9_000.0), env("STEP", 50.0));
        let n = (2.0 * half / step) as usize + 1;
        let h = |x: f64, z: f64| body.height_dir(site.dir(x, z), crate::procgen::Stamps::none()) - body.sea_level;
        let out: Vec<u8> = (0..n * n)
            .into_par_iter()
            .flat_map_iter(|i| {
                let (x, z) = ((i % n) as f64 * step - half, (i / n) as f64 * step - half);
                let a = h(x, z);
                let slope = (h(x + 20.0, z) - a).hypot(h(x, z + 20.0) - a) / 20.0;
                let dir = site.dir(x, z);
                let p = WPos::from_d(dir * body.radius);
                let name = body.biome_name(p, dir.as_vec3(), a + body.sea_level, slope);
                let g = body.geo.as_ref().unwrap().at(p, dir.as_vec3(), true);
                [a, slope, BIOMES.iter().position(|b| b.name == name).map_or(-1.0, |i| i as f32), g.d - g.hw, g.lake].into_iter().flat_map(|v| v.to_le_bytes())
            })
            .collect();
        std::fs::write(std::env::var("OUT").unwrap_or("/tmp/start_land.bin".into()), out).unwrap();
        println!("{n} x {n}; {}", BIOMES.iter().map(|b| b.name).collect::<Vec<_>>().join(" "));
        println!("cells moved beyond the showcase: {:?}", body.climate.as_ref().unwrap().far_remap);
    }

    /// (a map of the showcase world's biomes round the spawn, 2 x `MAP_KM` across: `cargo test --release biome_map -- --ignored`)
    #[test]
    #[ignore]
    fn biome_map() {
        let km: f64 = std::env::var("MAP_KM").ok().and_then(|v| v.parse().ok()).unwrap_or(80.0);
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: 2.5, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, 244, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap().with_climate_home(SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        let c = body.climate.as_ref().unwrap();
        let site = crate::universe::Site::new(0, 320_000.0, SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        let n = 400u32;
        let mut img = image::RgbImage::new(n, n);
        let mut count: BTreeMap<&str, [u32; 3]> = BTreeMap::new();
        for j in 0..n {
            for i in 0..n {
                let x = (i as f64 / n as f64 * 2.0 - 1.0) * km * 1000.0;
                let z = (j as f64 / n as f64 * 2.0 - 1.0) * km * 1000.0;
                let dir = site.dir(x, z);
                let h = body.height_dir(dir, crate::procgen::Stamps::none());
                let col = if h < body.sea_level {
                    [30u8, 60, 120]
                } else {
                    let up = dir.as_vec3();
                    let nrm = body.normal_dir(dir, crate::procgen::Stamps::none(), 30.0);
                    let slope = 1.0 - nrm.dot(up);
                    let cp = c.point(&body, WPos::from_d(dir * body.radius), up, h);
                    let alt = (h - body.sea_level).max(0.0);
                    let name = c.name(cp, alt, slope);
                    let r = (x * x + z * z).sqrt();
                    count.entry(name).or_default()[if r < 25_000.0 { 0 } else if r < 60_000.0 { 1 } else { 2 }] += 1;
                    let hsh = name.bytes().fold(2166136261u32, |a, b| (a ^ b as u32).wrapping_mul(16777619));
                    [(hsh & 255) as u8, (hsh >> 8 & 255) as u8, (hsh >> 16 & 255) as u8]
                };
                img.put_pixel(i, j, image::Rgb(col));
            }
        }
        img.save("target/biome_map.png").unwrap();
        for y in (0..GRID).rev() {
            println!("m{y}: {}", (0..GRID).map(|x| format!("{:>14}", &BIOMES[c.cell_biome[y * GRID + x] as usize].name[..BIOMES[c.cell_biome[y * GRID + x] as usize].name.len().min(14)])).collect::<Vec<_>>().join(""));
        }
        println!("far remap {:?}", c.far_remap);
        // the far desert belt: which cells its land falls in
        let mut hist = [[0u32; GRID]; GRID];
        let mut names: BTreeMap<&str, u32> = BTreeMap::new();
        let mut rng = procgen::Rng::new(5);
        for _ in 0..40000 {
            let z = rng.next() * 2.0 - 1.0;
            let lat = z.asin().to_degrees().abs();
            if !(12.0..34.0).contains(&lat) { continue; }
            let a = rng.next() * std::f64::consts::TAU;
            let r = (1.0 - z * z).sqrt();
            let dir = DVec3::new(r * a.cos(), z, r * a.sin());
            if dir.dot(site.up) > (90_000.0f64 / 320_000.0).cos() { continue; }
            let h = body.height_dir(dir, crate::procgen::Stamps::none());
            if h < body.sea_level { continue; }
            let cp = c.point(&body, WPos::from_d(dir * body.radius), dir.as_vec3(), h);
            hist[((cp.moist * 8.0) as usize).min(7)][((cp.temp * 8.0) as usize).min(7)] += 1;
            *names.entry(c.name(cp, (h - body.sea_level).max(0.0), 0.0)).or_default() += 1;
        }
        for y in (0..GRID).rev() { println!("h{y}: {:?}", hist[y]); }
        println!("{names:?}");
        for (k, v) in &count {
            let hsh = k.bytes().fold(2166136261u32, |a, b| (a ^ b as u32).wrapping_mul(16777619));
            println!("{k:28} #{:02x}{:02x}{:02x}  <25km {:6}  25-60 {:6}  >60 {:6}", hsh & 255, hsh >> 8 & 255, hsh >> 16 & 255, v[0], v[1], v[2]);
        }
    }

    /// The whole showcase planet as a map (equirectangular, target/globe_map.png): sea, lakes (water not joined to the
    /// largest sea), biomes; prints the land share and the lakes. `cargo test --release globe_map -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn globe_map() {
        let w: usize = std::env::var("MAP_W").ok().and_then(|v| v.parse().ok()).unwrap_or(720);
        let h = w / 2;
        let (t, bi) = procgen::preset(&std::env::var("PRESET").unwrap_or("showcase".into()), 320_000.0).unwrap();
        let rules = ClimateRules { showcase_km: 2.5, ..Default::default() };
        let body = BodyData::compile("t", 320_000.0, 244, &t, &bi).unwrap().with_biomes(&BiomeSel::Name("all".into()), &rules, 20.8).unwrap().with_climate_home(SHOWCASE_SPAWN[0], SHOWCASE_SPAWN[1]);
        let c = body.climate.as_ref().unwrap();
        let dir_of = |i: usize, j: usize| {
            let lat = (0.5 - (j as f64 + 0.5) / h as f64) * std::f64::consts::PI;
            let lon = ((i as f64 + 0.5) / w as f64 - 0.5) * std::f64::consts::TAU;
            DVec3::new(lat.cos() * lon.cos(), lat.sin(), lat.cos() * lon.sin())
        };
        let mut hts = vec![0.0f32; w * h];
        for j in 0..h { for i in 0..w { hts[j * w + i] = body.height_dir(dir_of(i, j), crate::procgen::Stamps::none()); } }
        let wet: Vec<bool> = hts.iter().map(|&v| v < body.sea_level).collect();
        // water components (4-neighbour, wrapping in longitude)
        let mut comp = vec![usize::MAX; w * h];
        let mut sizes = Vec::new();
        for s0 in 0..w * h {
            if !wet[s0] || comp[s0] != usize::MAX { continue; }
            let id = sizes.len();
            let mut stack = vec![s0];
            comp[s0] = id;
            let mut n = 0.0f64;
            while let Some(k) = stack.pop() {
                let (i, j) = (k % w, k / w);
                let lat = (0.5 - (j as f64 + 0.5) / h as f64) * std::f64::consts::PI;
                n += lat.cos();
                let mut nb = vec![j * w + (i + 1) % w, j * w + (i + w - 1) % w];
                if j > 0 { nb.push(k - w); }
                if j + 1 < h { nb.push(k + w); }
                for q in nb { if wet[q] && comp[q] == usize::MAX { comp[q] = id; stack.push(q); } }
            }
            sizes.push(n);
        }
        let total: f64 = (0..h).map(|j| ((0.5 - (j as f64 + 0.5) / h as f64) * std::f64::consts::PI).cos() * w as f64).sum();
        let big = sizes.iter().cloned().fold(0.0, f64::max);
        let water: f64 = sizes.iter().sum();
        let px_km2 = 4.0 * std::f64::consts::PI * 320.0f64.powi(2) / total;
        let mut lakes: Vec<f64> = sizes.iter().filter(|&&s| s < big * 0.05).map(|&s| s * px_km2).collect();
        lakes.sort_by(|a, b| b.partial_cmp(a).unwrap());
        println!("land {:.1}%  largest sea {:.1}%  seas+lakes {}  lakes(<5% of largest) {} totalling {:.0} km2; largest {:?}",
            100.0 * (1.0 - water / total), 100.0 * big / total, sizes.len(), lakes.len(), lakes.iter().sum::<f64>(), &lakes[..lakes.len().min(8)]);
        let mut img = image::RgbImage::new(w as u32, h as u32);
        let mut white: BTreeMap<&str, u32> = BTreeMap::new();
        let mut bands = [(0u32, 0u32, 0u32); 6];
        let mut trop: BTreeMap<&str, u32> = BTreeMap::new();
        let (mut mid_alt, mut mid_snow) = (Vec::new(), Vec::new());
        for j in 0..h { for i in 0..w {
            let k = j * w + i;
            let col = if wet[k] {
                if sizes[comp[k]] < big * 0.05 { [240u8, 40, 40] } else { let d = ((body.sea_level - hts[k]) / 600.0).clamp(0.0, 1.0); [(20.0 + 30.0 * (1.0 - d)) as u8, (50.0 + 80.0 * (1.0 - d)) as u8, (110.0 + 40.0 * (1.0 - d)) as u8] }
            } else {
                let dir = dir_of(i, j);
                let up = dir.as_vec3();
                let cp = c.point(&body, WPos::from_d(dir * body.radius), up, hts[k]);
                let alt = (hts[k] - body.sea_level).max(0.0);
                let s = c.sample(cp, alt, 0.0);
                if (s.snow > 0.3 || s.bare.x > 0.6) && dir.y.abs() < 0.75 { *white.entry(c.name(cp, alt, 0.0)).or_default() += 1; }
                let band = (dir.y.abs().asin().to_degrees() / 15.0) as usize;
                let nm = BIOMES[c.zonal_at(cp)].name;
                bands[band.min(5)].1 += 1;
                if band == 0 { *trop.entry(nm).or_default() += 1; }
                if (2..4).contains(&band) { mid_alt.push(alt); if s.snow > 0.3 { mid_snow.push(alt); } }
                if matches!(nm, "hot_desert" | "rocky_desert" | "semi_arid_shrubland" | "canyonlands") { bands[band.min(5)].0 += 1; }
                if matches!(nm, "tropical_rainforest" | "temperate_rainforest" | "temperate_broadleaf_forest" | "temperate_mixed_forest" | "taiga" | "tropical_dry_forest" | "montane_conifer_forest") { bands[band.min(5)].2 += 1; }
                let mut g = s.bare.lerp(s.grass_tint * Vec3::new(0.35, 0.5, 0.2), s.grass_cover.clamp(0.0, 1.0));
                g = g.lerp(Vec3::new(0.05, 0.14, 0.04), (s.forest * 0.9).clamp(0.0, 1.0));
                g = g.lerp(Vec3::splat(0.9), s.snow.clamp(0.0, 1.0));
                [(g[0].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8, (g[1].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8, (g[2].clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8]
            };
            img.put_pixel(i as u32, j as u32, image::Rgb(col));
        } }
        img.save("target/globe_map.png").unwrap();
        println!("white land below 49 degrees: {white:?}");
        println!("0-15: {trop:?}");
        let pct = |v: &mut Vec<f32>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); [0.5, 0.9, 0.99, 0.999].map(|q| v.get((v.len() as f32 * q) as usize).copied().unwrap_or(0.0).round()) };
        println!("30-60: land height percentiles 50/90/99/99.9 {:?}; snow-covered {} of {} px, their heights {:?}", pct(&mut mid_alt), mid_snow.len(), mid_alt.len(), pct(&mut mid_snow));
        for (k, b) in bands.iter().enumerate() { println!("lat {:2}-{:2}: land {:6} desert {:.2} forest {:.2}", k * 15, k * 15 + 15, b.1, b.0 as f32 / b.1.max(1) as f32, b.2 as f32 / b.1.max(1) as f32); }
    }
}

#[cfg(test)]
mod new_world_tests {
    use super::*;
    use crate::universe::{Cosmos, HOME_KEEP, Site, Universe};

    /// The default world (`Universe::new_world`): the forest planet's spawn and land round it, the home forest
    /// there, and beyond it an Earth of climate bands with more sea.
    #[test]
    fn new_world_keeps_the_forest_planet_round_its_spawn() {
        for seed in [1337u32, 42, 7] {
            let old = Cosmos::build(Universe::default_system(seed, 320_000.0), seed, 40.0).unwrap();
            let sp = old.pick_spawn(old.home);
            let new = Cosmos::build(Universe::new_world(seed, 320_000.0, 40.0), seed, 40.0).unwrap();
            let (a, b) = (&old.bodies[old.home].data, &new.bodies[new.home].data);
            assert_eq!(new.bodies[new.home].def.spawn, Some(sp), "seed {seed}: the spawn moved");
            // (a home forest looks for the site the forest planet would choose)
            assert_eq!(new.pick_spawn(new.home), sp);
            let site = Site::new(0, 320_000.0, sp[0], sp[1]);
            let mut near: BTreeMap<&str, f32> = BTreeMap::new();
            for i in 0..3000 {
                let (ang, r) = (i as f64 * 2.399, HOME_KEEP * ((i as f64 + 0.5) / 3000.0).sqrt());
                let dir = site.dir(r * ang.cos(), r * ang.sin());
                let (h, wl) = b.height_water_dir(dir, crate::procgen::Stamps::none());
                assert_eq!((h, wl), a.height_water_dir(dir, crate::procgen::Stamps::none()), "seed {seed}: the land changed {r:.0} m from the spawn");
                if r < 6000.0 && h > b.sea_level + 3.0 {
                    *near.entry(b.biome_name(procgen::WPos::from_d(dir * b.radius), dir.as_vec3(), h, 0.0)).or_default() += 1.0;
                }
            }
            let n: f32 = near.values().sum();
            let get = |m: &BTreeMap<&str, f32>, k: &str| m.get(k).copied().unwrap_or(0.0);
            let (broad, mixed) = (get(&near, "temperate_broadleaf_forest") / n, get(&near, "temperate_mixed_forest") / n);
            assert!(broad > 0.45 && broad + mixed > 0.85, "seed {seed}: round the spawn {near:?}");
            let (mut land, mut land_old, mut far) = (0.0f32, 0.0f32, BTreeMap::<&str, f32>::new());
            let mut rng = procgen::Rng::new(3);
            for _ in 0..20000 {
                let z = rng.next() * 2.0 - 1.0;
                let ang = rng.next() * std::f64::consts::TAU;
                let s = (1.0 - z * z).sqrt();
                let dir = DVec3::new(s * ang.cos(), z, s * ang.sin());
                let h = b.height_dir(dir, crate::procgen::Stamps::none());
                land_old += (a.height_dir(dir, crate::procgen::Stamps::none()) >= a.sea_level) as i32 as f32;
                if h >= b.sea_level {
                    land += 1.0;
                    *far.entry(b.biome_name(procgen::WPos::from_d(dir * b.radius), dir.as_vec3(), h, 0.0)).or_default() += 1.0;
                }
            }
            assert!(land < land_old && (0.15..0.5).contains(&(land / 20000.0)), "seed {seed}: land {} (was {})", land / 20000.0, land_old / 20000.0);
            assert!(far.len() >= zonal_count() - 4, "seed {seed}: only {} biomes: {far:?}", far.len());
            for k in ["ice_sheet", "tundra", "taiga", "tropical_rainforest", "savanna", "temperate_broadleaf_forest"] {
                assert!(get(&far, k) > 0.005 * land, "seed {seed}: little {k}: {far:?}");
            }
            assert!(get(&far, "lava_field") < 0.005 * land, "seed {seed}: lava fields {far:?}");
            // the GPU's copy of the home climate is the same climate
            let c = b.climate.as_ref().unwrap();
            let g = c.gpu_showcase();
            let (mode, (t, m)) = (g[3] as u32, c.home_tm.unwrap());
            assert_eq!((mode & 3, ((mode >> 2) & 255) as f32 / 255.0, ((mode >> 10) & 255) as f32 / 255.0), (3, t, m));
        }
    }
}
