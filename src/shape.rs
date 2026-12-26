//! Terrain shape knobs: how drastic or how level a planet (or one of its biomes) is.
//!
//! A body can carry a `shape` block, saved with it like `climate` and `flora`. Every knob is 1
//! by default (and `max_slope` 0), and a body without the block is generated exactly as before.
//!
//! How it works, in two parts:
//!
//! 1. **Folded into the recipe.** `relief`, `ruggedness`, `mountain_height`, `valley_depth` and
//!    `valley_width` only rescale layers, so `BodyData::compile_shaped` writes them straight into
//!    the compiled layers. CPU and GPU read the same layers: nothing to keep in step, no cost.
//! 2. **The field.** `flatness`, `cliffiness`, `max_slope` and the per-biome overrides change from
//!    place to place. The layer loop keeps the share of the height that came from the mountain,
//!    rugged and valley layers (`Sums`); `field_q` works out the multipliers of a place and
//!    `field_apply` applies them. Both have a twin in shaders/planet.wgsl (`shape_q`,
//!    `shape_apply`); a test compares the numbers.
//!
//! Per-biome overrides take their biome from the climate of the *broad land* (`Sums::land`: the
//! layers 12 km and wider, which no per-biome knob changes except by relief), not from the finished
//! height. So the shape of a place never depends on itself, the multipliers change over kilometres
//! and not with every rock, and because they are blended across the climate table there is no
//! step in the ground at a biome border. A mountain therefore takes the shape of the biome at its foot.

use crate::biomes::{self, BIOMES, GRID};
use crate::procgen::{fbm3, lattice, smoothstep, vnoise3, wavelength_to_kn, BodyData, WPos};
use glam::{DVec3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The knobs of a `shape` block: (name, min, max, default, about). Add a row here and to `K_*`.
pub const SHAPE_KNOBS: [(&str, f32, f32, f32, &str); 8] = [
    ("relief", 0.0, 3.0, 1.0, "overall height range: every height is scaled about sea level (0 = a billiard ball, 2 = twice as high and twice as deep)"),
    ("ruggedness", 0.0, 4.0, 1.0, "amplitude of the mid and small scale layers: hills, hummocks, dunes, small craters"),
    ("mountain_height", 0.0, 3.0, 1.0, "amplitude of the mountain layers"),
    ("valley_depth", 0.0, 3.0, 1.0, "how deep rivers, canyons and cracks cut (0 = none)"),
    ("flatness", 0.0, 4.0, 1.0, "share of the land that is near level: 2 levels about a third of it, 4 nearly all; below 1 the calm ground gets rougher"),
    ("cliffiness", 0.0, 4.0, 1.0, "0 gives walkable slopes everywhere (steep ground is softened to 40 degrees), 1 is the natural terrain, above 1 the land breaks into terraces and mesas with cliffs between"),
    ("max_slope", 0.0, 80.0, 0.0, "gameplay cap in degrees, 0 = off: mountains and hills are lowered where they would be steeper (at least 99% of the land ends up under the cap)"),
    ("valley_width", 0.3, 4.0, 1.0, "width of river valleys and canyons; wider floors are easier to walk out of (whole body only, not per biome)"),
];
pub const NK: usize = SHAPE_KNOBS.len();
const K_RELIEF: usize = 0;
const K_RUG: usize = 1;
const K_MTN: usize = 2;
const K_VAL: usize = 3;
const K_FLAT: usize = 4;
const K_CLIFF: usize = 5;
const K_SLOPE: usize = 6;
const K_VWIDTH: usize = 7;

/// Named sets of knobs: (name, aliases, about, knobs). Add a row to add a preset.
#[allow(clippy::type_complexity)]
pub const SHAPE_PRESETS: &[(&str, &[&str], &str, &[(&str, f32)])] = &[
    ("default", &["natural", "normal", "earth"], "the terrain as the recipe makes it", &[]),
    ("gentle", &["rolling", "soft"], "rolling country: low rounded mountains, shallow wide valleys, no cliffs, fully walkable",
        &[("ruggedness", 0.65), ("mountain_height", 0.5), ("valley_depth", 0.5), ("valley_width", 1.6), ("flatness", 1.3), ("cliffiness", 0.0)]),
    ("flat", &["plains", "level"], "plains with low hills, hardly any mountains or valleys",
        &[("relief", 0.5), ("ruggedness", 0.45), ("mountain_height", 0.12), ("valley_depth", 0.4), ("flatness", 3.0), ("cliffiness", 0.0)]),
    ("dramatic", &["epic", "alpine", "extreme"], "taller peaks, rougher ground, deeper canyons",
        &[("relief", 1.15), ("ruggedness", 1.35), ("mountain_height", 1.6), ("valley_depth", 1.8)]),
    ("plateau", &["mesa", "mesas", "tableland"], "tablelands: level tops and benches with cliffs between them",
        &[("cliffiness", 3.0), ("flatness", 1.4), ("ruggedness", 0.8), ("mountain_height", 0.8), ("valley_depth", 1.4)]),
    ("playable", &["gameplay", "walkable"], "the default look with slopes capped at 32 degrees and valley floors widened, so nothing traps a player",
        &[("max_slope", 32.0), ("valley_width", 2.2), ("valley_depth", 0.8)]),
];

/// A body's `shape` block as written in scenes and tool calls: `{preset?, knob?..., biomes?: {biome: {knob...}}}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value", into = "serde_json::Value")]
pub struct ShapeRules {
    pub preset: Option<String>,
    pub knobs: BTreeMap<String, f32>,
    /// overrides by biome name (climate biomes only): a knob given here replaces the body's value in that biome
    pub biomes: BTreeMap<String, BTreeMap<String, f32>>,
}

impl TryFrom<serde_json::Value> for ShapeRules {
    type Error = String;
    fn try_from(v: serde_json::Value) -> Result<Self, String> {
        let mut r = ShapeRules::default();
        r.patch(&v)?;
        Ok(r)
    }
}

impl From<ShapeRules> for serde_json::Value {
    fn from(r: ShapeRules) -> Self {
        let mut m: serde_json::Map<String, serde_json::Value> = r.knobs.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect();
        if let Some(p) = &r.preset {
            m.insert("preset".into(), serde_json::json!(p));
        }
        if !r.biomes.is_empty() {
            m.insert("biomes".into(), serde_json::json!(r.biomes));
        }
        serde_json::Value::Object(m)
    }
}

fn knob_names() -> String {
    SHAPE_KNOBS.iter().map(|d| d.0).collect::<Vec<_>>().join(", ")
}

fn merge_knobs(into: &mut BTreeMap<String, f32>, v: &serde_json::Map<String, serde_json::Value>, what: &str, skip: &[&str], per_biome: bool) -> Result<(), String> {
    for (k, x) in v {
        if skip.contains(&k.as_str()) {
            continue;
        }
        let key = match k.as_str() {
            "max_slope_deg" => "max_slope",
            "mountains" => "mountain_height",
            "valleys" => "valley_depth",
            k => k,
        };
        let (name, lo, hi, _, _) = SHAPE_KNOBS.iter().find(|d| d.0 == key).ok_or(format!("{what}: unknown field '{k}' (use {}{})", if per_biome { "" } else { "preset, biomes, " }, knob_names()))?;
        if per_biome && *name == "valley_width" {
            return Err(format!("{what}.valley_width: the valley width is set for the whole body, not per biome"));
        }
        if x.is_null() {
            into.remove(*name);
            continue;
        }
        let x = x.as_f64().ok_or(format!("{what}.{k}: expected a number"))? as f32;
        if !(*lo..=*hi).contains(&x) || (*name == "max_slope" && x != 0.0 && x < 5.0) {
            return Err(if *name == "max_slope" { format!("{what}.max_slope must be 0 (off) or 5 to {hi} degrees, got {x}") } else { format!("{what}.{name} must be {lo} to {hi}, got {x}") });
        }
        into.insert(name.to_string(), x);
    }
    Ok(())
}

impl ShapeRules {
    pub fn preset_row(name: &str) -> Option<usize> {
        let n = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
        SHAPE_PRESETS.iter().position(|p| p.0 == n || p.1.contains(&n.as_str()))
    }

    /// Applies a tool call's `shape` value on top of these rules: a preset name, or an object.
    /// Naming a preset starts again from that preset; other fields change only what they name.
    pub fn patch(&mut self, v: &serde_json::Value) -> Result<(), String> {
        let named = |n: &str| -> Result<String, String> {
            Self::preset_row(n).map(|i| SHAPE_PRESETS[i].0.to_string()).ok_or(format!("shape: unknown preset '{n}' (presets: {})", SHAPE_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))
        };
        if let Some(n) = v.as_str() {
            *self = ShapeRules { preset: Some(named(n)?), ..Default::default() };
            return Ok(());
        }
        let o = v.as_object().ok_or(format!("shape: expected a preset name or {{preset, {}, biomes: {{biome: {{knobs}}}}}} (each optional), or null", knob_names()))?;
        if let Some(p) = o.get("preset") {
            *self = ShapeRules { preset: if p.is_null() { None } else { Some(named(p.as_str().ok_or("shape.preset: expected a name")?)?) }, ..Default::default() };
        }
        merge_knobs(&mut self.knobs, o, "shape", &["preset", "biomes"], false)?;
        if let Some(b) = o.get("biomes") {
            if b.is_null() {
                self.biomes.clear();
            } else {
                for (name, s) in b.as_object().ok_or("shape.biomes: expected {biome: {knobs}, ...}")? {
                    let i = biomes::find(name).ok_or(format!("shape.biomes: unknown biome '{name}' (see list_biomes)"))?;
                    let key = BIOMES[i].name.to_string();
                    if i >= biomes::zonal_count() {
                        return Err(format!("shape.biomes.{key}: this biome is placed by the lie of the land (shores, wetlands, summits), so it cannot shape the land; use one of the climate biomes"));
                    }
                    if s.is_null() {
                        self.biomes.remove(&key);
                        continue;
                    }
                    let what = format!("shape.biomes.{key}");
                    merge_knobs(self.biomes.entry(key).or_default(), s.as_object().ok_or(format!("{what}: expected an object"))?, &what, &[], true)?;
                }
                self.biomes.retain(|_, s| !s.is_empty());
            }
        }
        Ok(())
    }

    /// Console words such as `gentle relief:0.5 taiga.ruggedness:2` as a patch.
    pub fn words_to_patch(words: &[&str]) -> Result<serde_json::Value, String> {
        let mut m = serde_json::Map::new();
        for w in words {
            let Some((k, v)) = w.split_once(':') else {
                m.insert("preset".into(), serde_json::json!(w));
                continue;
            };
            let x: f64 = v.parse().map_err(|_| format!("'{w}': expected a number after ':'"))?;
            match k.split_once('.') {
                Some((b, k)) => {
                    m.entry("biomes").or_insert_with(|| serde_json::json!({})).as_object_mut().unwrap().entry(b).or_insert_with(|| serde_json::json!({})).as_object_mut().unwrap().insert(k.to_string(), serde_json::json!(x));
                }
                None => {
                    m.insert(k.to_string(), serde_json::json!(x));
                }
            }
        }
        Ok(serde_json::Value::Object(m))
    }

    /// The knob values of the body (`biome` None) or of one biome, in `SHAPE_KNOBS` order.
    fn values(&self, biome: Option<&BTreeMap<String, f32>>) -> Result<[f32; NK], String> {
        let mut v: [f32; NK] = std::array::from_fn(|i| SHAPE_KNOBS[i].3);
        let mut set = |name: &str, x: f32| {
            if let Some(i) = SHAPE_KNOBS.iter().position(|d| d.0 == name) {
                v[i] = x;
            }
        };
        if let Some(n) = &self.preset {
            let row = Self::preset_row(n).ok_or(format!("shape: unknown preset '{n}'"))?;
            for (k, x) in SHAPE_PRESETS[row].3 {
                set(k, *x);
            }
        }
        for (k, x) in &self.knobs {
            set(k, *x);
        }
        for (k, x) in biome.into_iter().flatten() {
            set(k, *x);
        }
        Ok(v)
    }
}

/// Steepest slope (as a tangent) a set of knobs allows; `TCAP_OFF` and above = no cap.
pub const TCAP_OFF: f32 = 15.9;
fn tcap_of(v: &[f32; NK]) -> f32 {
    let mut deg = if v[K_SLOPE] > 0.0 { v[K_SLOPE] } else { 90.0 };
    if v[K_CLIFF] < 1.0 {
        deg = deg.min(40.0 + 50.0 * v[K_CLIFF]);
    }
    if deg >= 86.0 { 15.99 } else { deg.to_radians().tan().min(15.99) }
}

/// The table entries are 16-bit fixed point (4096 = 1), so the CPU and the GPU read the same numbers.
fn quant(x: f32) -> u16 {
    (x * 4096.0).round().clamp(0.0, 65535.0) as u16
}

/// What the layer loop hands to the field. Twin of `LayerSums` in planet.wgsl.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sums {
    /// the height, and the height the land would have without its blend layers (river cuts)
    pub h: f32,
    pub hr: f32,
    /// what the mountain, rugged and carved-valley layers added: what is left of it in `h` after the river cuts ...
    pub mtn: f32,
    pub rug: f32,
    pub carve: f32,
    /// ... and in full, as in `hr`
    pub mtn_r: f32,
    pub rug_r: f32,
    pub carve_r: f32,
    /// the share of `h` that is the river cuts' target level
    pub tc: f32,
    /// "slope potential" of the mountain and rugged layers here: amplitude over wavelength
    pub pm: f32,
    pub pr: f32,
    /// the same for the river cuts (per metre of depth: `pbw` times the land's height, less `pbt`) and the carved valleys
    pub pbw: f32,
    pub pbt: f32,
    pub pc: f32,
}

impl Sums {
    /// The broad land without mountains, hills and river cuts. Twin of `shape_land` in planet.wgsl.
    pub fn land(&self) -> f32 {
        self.hr - self.mtn_r - self.rug_r - self.carve_r
    }
}

/// The multipliers of one place. Twin of `ShapeQ` in planet.wgsl.
#[derive(Clone, Copy, Debug)]
pub struct FieldQ {
    pub rel: f32,
    pub rug: f32,
    pub mtn: f32,
    pub val: f32,
    pub cliff: f32,
    pub tcap: f32,
    pub f: f32,
    /// share of dune country here (the biomes' `dunes`, blended like the rest)
    pub dune: f32,
    /// (ground agent) how much the climate here dissolves limestone into karst (wet and not frozen), and how much of
    /// that is tower karst (warm and wet); 0 on a body without per-biome rules
    pub karst: f32,
    pub tower: f32,
}

/// A body's compiled shape (see `ShapeRules`).
#[derive(Clone, Debug)]
pub struct Shape {
    pub rules: ShapeRules,
    /// knob values of the body, in `SHAPE_KNOBS` order
    pub base: [f32; NK],
    /// per row of `BIOMES`: the values of a biome that has overrides
    pub per: Vec<Option<[f32; NK]>>,
    /// what is folded into the layers: relief, ruggedness, mountain_height, valley_depth, valley_width
    pub fold: [f32; 5],
    /// anything left to do per point (flatness, terraces, slope cap, per-biome overrides)
    pub field: bool,
    pub flat: f32,
    pub cliff: f32,
    pub tcap: f32,
    /// how much steeper than its "slope potential" this body's ground gets; 0 = no slope cap anywhere
    pub kappa: f32,
    pub flat_kn: (i32, u32),
    /// per climate cell: relief, ruggedness, mountains, valleys (as ratios to the folded values), flatness, cliffiness, slope cap, dunes
    pub lut: Option<Vec<[u16; 8]>>,
    /// (ground agent) the home site of a showcase or home-forest climate (unit vector) and the body's radius; radius 0
    /// without one. Karst keeps out of the land round it (`karst_home`).
    pub home: [f32; 4],
}

impl Shape {
    pub fn build(rules: &ShapeRules, radius: f64) -> Result<Shape, String> {
        let base = rules.values(None)?;
        let mut per = vec![None; BIOMES.len()];
        for (name, s) in &rules.biomes {
            let i = biomes::find(name).ok_or(format!("shape.biomes: unknown biome '{name}'"))?;
            per[i] = Some(rules.values(Some(s))?);
        }
        // a class the body switches off (0) can still be switched on by a biome: fold the largest value then
        let fold_of = |k: usize| if base[k] > 0.0 { base[k] } else { per.iter().flatten().map(|v| v[k]).fold(0.0f32, f32::max) };
        let fold = [fold_of(K_RELIEF), fold_of(K_RUG), fold_of(K_MTN), fold_of(K_VAL), base[K_VWIDTH]];
        let mut s = Shape { rules: rules.clone(), base, per, fold, field: false, flat: base[K_FLAT], cliff: base[K_CLIFF], tcap: tcap_of(&base), kappa: 0.0, flat_kn: wavelength_to_kn((radius as f32 * 0.025).max(3000.0)), lut: None, home: [0.0; 4] };
        s.field = s.needs_field();
        Ok(s)
    }

    fn needs_field(&self) -> bool {
        self.flat != 1.0 || self.cliff > 1.0 || self.tcap < TCAP_OFF || self.lut.is_some()
    }

    fn capped(&self) -> bool {
        self.tcap < TCAP_OFF || self.lut.as_ref().is_some_and(|l| l.iter().any(|c| c[6] < quant(TCAP_OFF)))
    }

    /// The most any per-biome override can enlarge the heights (for the body's height bounds).
    pub fn max_gain(&self) -> f32 {
        let r = |k: usize, f: f32| self.per.iter().flatten().map(|v| if f > 0.0 { v[k] / f } else { 1.0 }).fold(1.0f32, f32::max);
        r(K_RELIEF, self.fold[0]) * r(K_RUG, self.fold[1]).max(r(K_MTN, self.fold[2])).max(r(K_VAL, self.fold[3])) * if self.flat < 1.0 || self.per.iter().flatten().any(|v| v[K_FLAT] < 1.0) { 1.8 } else { 1.0 }
    }

    /// The per-biome table, once the body's climate has put a biome in every climate cell.
    fn with_cells(mut self, cell_biome: &[u8; GRID * GRID]) -> Shape {
        // (a biome with dunes or canyon country needs the table too, shape block or not)
        if self.per.iter().all(|p| p.is_none()) && cell_biome.iter().all(|b| BIOMES[*b as usize].dunes <= 0.0 && BIOMES[*b as usize].mesas <= 0.0) {
            return self;
        }
        let ratio = |x: f32, f: f32| if f > 0.0 { x / f } else { 1.0 };
        let lut = cell_biome
            .iter()
            .map(|b| {
                let mut v = self.per[*b as usize].unwrap_or(self.base);
                // canyon country is the biome's own cliffiness, unless the shape block gives one
                if v[K_CLIFF] == 1.0 {
                    v[K_CLIFF] = 1.0 + 2.0 * BIOMES[*b as usize].mesas;
                }
                [quant(ratio(v[K_RELIEF], self.fold[0])), quant(ratio(v[K_RUG], self.fold[1])), quant(ratio(v[K_MTN], self.fold[2])), quant(ratio(v[K_VAL], self.fold[3])), quant(v[K_FLAT]), quant(v[K_CLIFF]), quant(tcap_of(&v)), quant(BIOMES[*b as usize].dunes)]
            })
            .collect();
        self.lut = Some(lut);
        self.field = self.needs_field();
        self
    }

    fn cell_a(&self, c: usize) -> [f32; 4] {
        let u = &self.lut.as_ref().unwrap()[c];
        [u[0] as f32 * (1.0 / 4096.0), u[1] as f32 * (1.0 / 4096.0), u[2] as f32 * (1.0 / 4096.0), u[3] as f32 * (1.0 / 4096.0)]
    }

    fn cell_b(&self, c: usize) -> [f32; 4] {
        let u = &self.lut.as_ref().unwrap()[c];
        [u[4] as f32 * (1.0 / 4096.0), u[5] as f32 * (1.0 / 4096.0), u[6] as f32 * (1.0 / 4096.0), u[7] as f32 * (1.0 / 4096.0)]
    }

    /// The table as the GPU reads it: two 16-bit values per u32.
    pub fn lut_gpu(&self) -> Option<Vec<[u32; 4]>> {
        self.lut.as_ref().map(|l| l.iter().map(|u| [u[0] as u32 | (u[1] as u32) << 16, u[2] as u32 | (u[3] as u32) << 16, u[4] as u32 | (u[5] as u32) << 16, u[6] as u32 | (u[7] as u32) << 16]).collect())
    }

    /// What the body's uniform block carries: (field on, flatness, cliffiness, slope cap), (kappa, flat noise k | n << 16, table present, unused).
    pub fn gpu(&self, with_lut: bool) -> [f32; 8] {
        if !self.field {
            return [0.0; 8];
        }
        [1.0, self.flat, self.cliff, self.tcap, self.kappa, f32::from_bits(self.flat_kn.0 as u32 | self.flat_kn.1 << 16), if with_lut && self.lut.is_some() { 1.0 } else { 0.0 }, 0.0]
    }

    /// Share of the rugged and mountain layers left at a place by the flatness knob: `f` is the
    /// planet's "level country" noise (0..1). Twin of `flat_mul` in planet.wgsl.
    pub fn flat_mul(f: f32, flat: f32) -> f32 {
        if flat >= 1.0 {
            let x = 1.0 - 2.0 * ((flat - 1.0) / 3.0).min(1.0);
            let th = 0.5 + 0.6 * x * x.abs();
            // (at 1 itself nothing: the noise goes a little past 1, where the old band from 1.02 lowered the hills)
            return 1.0 - 0.88 * smoothstep(th - 0.08, th + 0.08, f) * ((flat - 1.0) * 8.0).min(1.0);
        }
        1.0 + 0.8 * (1.0 - flat) * (1.0 - smoothstep(0.42, 0.58, f))
    }

    /// What the multipliers of the place `p` are read from: (temperature, moisture, the "level country"
    /// noise 0..1); the temperature is -1 on a body without per-biome rules. `h` is the height of the broad
    /// land there (`Sums::land`): that, not the finished height, places the biomes for the shape.
    /// These three change smoothly from place to place, which is why the renderer keeps them per terrain
    /// node (see `BakeSlots`) and not the multipliers. Twin of `shape_cf` in planet.wgsl.
    pub fn field_cf(&self, body: &BodyData, p: WPos, up: Vec3, h: f32) -> [f32; 3] {
        let mut cf = [-1.0, 0.0, 0.5];
        if let (Some(_), Some(cl)) = (&self.lut, &body.climate) {
            let cp = cl.point(body, p, up, h);
            cf[0] = cp.temp;
            cf[1] = cp.moist;
        }
        if self.lut.is_some() || self.flat != 1.0 || self.cliff > 1.0 {
            cf[2] = fbm3(p, self.flat_kn.0, self.flat_kn.1, 3, body.seed ^ 0xf1a7) * 0.5 + 0.5;
        }
        cf
    }

    /// The multipliers of a place from its `field_cf`. Twin of `shape_q` in planet.wgsl.
    pub fn field_q(&self, cf: [f32; 3]) -> FieldQ {
        let mut a = [1.0f32; 4];
        let mut c = [self.flat, self.cliff, self.tcap, 0.0];
        if cf[0] >= 0.0 {
            let g = GRID as f32;
            let x = (cf[0] * g - 0.5).clamp(0.0, g - 1.0);
            let y = (cf[1] * g - 0.5).clamp(0.0, g - 1.0);
            let x0 = (x.floor() as usize).min(GRID - 2);
            let y0 = (y.floor() as usize).min(GRID - 2);
            // (the same ecotone as the biome table: the ground changes where the plants and colours do, and never in a step)
            let fx = smoothstep(0.25, 0.75, x - x0 as f32);
            let fy = smoothstep(0.25, 0.75, y - y0 as f32);
            let i = y0 * GRID + x0;
            let lerp4 = |f: &dyn Fn(usize) -> [f32; 4]| -> [f32; 4] {
                let (c00, c10, c01, c11) = (f(i), f(i + 1), f(i + GRID), f(i + GRID + 1));
                std::array::from_fn(|k| {
                    let (lo, hi) = (c00[k] + (c10[k] - c00[k]) * fx, c01[k] + (c11[k] - c01[k]) * fx);
                    lo + (hi - lo) * fy
                })
            };
            a = lerp4(&|j| self.cell_a(j));
            c = lerp4(&|j| self.cell_b(j));
        }
        let f = cf[2];
        let fm = Self::flat_mul(f, c[0]);
        // (karst: rain soaks into limestone and dissolves it where the ground is not frozen; towers where it is warm too)
        let mut karst = 0.0;
        let mut tower = 0.0;
        if cf[0] >= 0.0 {
            karst = smoothstep(0.30, 0.50, cf[1]) * smoothstep(0.12, 0.25, cf[0]);
            tower = karst * smoothstep(0.62, 0.78, cf[0]) * smoothstep(0.50, 0.70, cf[1]);
        }
        // (a sand sea is smooth between its dunes: most of the hummocks go where the dunes are)
        FieldQ { rel: a[0], rug: a[1] * fm * (1.0 - 0.85 * c[3]), mtn: a[2] * fm, val: a[3], cliff: c[1], tcap: c[2], f, dune: c[3], karst, tower }
    }

    /// The shaped height of a place. `zl` = the body's zero level. Twin of `shape_apply` in planet.wgsl.
    pub fn field_apply(&self, zl: f32, s: &Sums, q: &FieldQ) -> f32 {
        let mut mm = q.mtn;
        let mut mr = q.rug;
        let mut mv = 1.0;
        let land = s.land();
        if self.kappa > 0.0 {
            // slope cap: lower the mountain and rugged layers where they could be steeper than allowed,
            // then make the valley cuts shallower where their walls would still be
            let sc = (q.tcap / (self.kappa * q.rel * (mm * s.pm + mr * s.pr)).max(0.000001)).min(1.0);
            mm *= sc;
            mr *= sc;
            let h0 = land + mm * s.mtn_r + mr * s.rug_r + q.val * s.carve_r;
            mv = (q.tcap / (self.kappa * q.rel * q.val * ((h0 * s.pbw - s.pbt).abs() + s.pc)).max(0.000001)).min(1.0);
        }
        let mc = q.val * mv;
        // u: the share of the river cuts that is taken back (a biome's valley_depth below 1, or the slope cap)
        let u = 1.0 - q.val.min(1.0) * mv;
        let mut h = s.h + u * (land - (s.h - s.mtn - s.rug - s.carve - s.tc)) - u * s.tc;
        h += mm * (s.mtn + u * (s.mtn_r - s.mtn)) - s.mtn;
        h += mr * (s.rug + u * (s.rug_r - s.rug)) - s.rug;
        h += mc * (s.carve + u * (s.carve_r - s.carve)) - s.carve;
        h += (q.rel - 1.0) * (h - zl);
        let a0 = h - zl;
        if q.cliff > 1.0 && a0 > 0.0 {
            // terraces: level benches 70 m apart with a steep riser between; the levels drift with the flatness noise.
            // From 2 to 3 the benches turn into tablelands: the riser narrows to a scarp (a cliff above, a
            // talus apron at its foot), the tops keep a twelfth of their fall so they drain and are not dead level,
            // and the flatness noise itself lifts the land through the levels, so that plains break into mesas
            // some kilometres across too (low ground stays a broad floor above the sea).
            let k = ((q.cliff - 1.0) * 0.5).min(1.0) * smoothstep(4.0, 30.0, a0);
            let m = (q.cliff - 2.0).clamp(0.0, 1.0);
            let wob = (q.f - 0.5) * 60.0;
            let u = (a0 + wob + (q.f - 0.5) * 300.0 * m) * (1.0 / 70.0);
            let fl = u.floor();
            let t = u - fl;
            let r = ((t - (0.3 + 0.11 * m)) / (0.4 - 0.22 * m)).clamp(0.0, 1.0);
            let r = r * (1.0 + m * (r - 1.0));
            let at = (fl + (r * r * (3.0 - 2.0 * r)) * (1.0 - 0.08 * m) + t * (0.08 * m)) * 70.0 - wob;
            h += (at + m * (a0 * 0.25 - at).max(0.0) - a0) * k;
        }
        h
    }

    /// What the field adds that depends on the place itself and not only on the layers' sums: the buttes of
    /// mesa country (cliffiness above 2) and the dunes of the biomes that have them. `cut` = how far the river
    /// cuts lowered the land here (`hr - h` of the sums: none of either in a river's bed), `h` = the height from
    /// `field_apply`. Twin of `shape_extra` in planet.wgsl.
    pub fn field_extra(&self, seed: u32, zl: f32, p: WPos, q: &FieldQ, cut: f32, h: f32) -> f32 {
        let mut o = h;
        let a0 = h - zl;
        if q.cliff > 2.0 {
            // The edge of canyon country and of each butte is a wall some hundreds of metres high within fifty: from the
            // fields alone it was a smooth cone. Bays and buttresses (64 m and 27 m) move the wall in and out, and it goes
            // up in four steps, each a cliff with a ledge on top. Only on high ground: the low country, where people
            // build, keeps its gentle edge.
            let e1 = vnoise3(p, 1, 6, seed ^ 0xb078).x;
            let e2 = vnoise3(p, 3, 6, seed ^ 0xb079).x;
            let brk = 0.6 * e1 + 0.4 * e2;
            let m0 = (q.cliff - 2.0).min(1.0);
            let m4 = (m0 + 1.2 * m0 * (1.0 - m0) * brk).clamp(0.0, 1.0) * 4.0;
            let m = m0 + ((m4.floor() + smoothstep(0.30, 0.70, m4 - m4.floor())) * 0.25 - m0) * smoothstep(80.0, 160.0, a0);
            // buttes and mesas standing on the plains: where a 2 km noise is over a threshold the ground
            // steps up 80 m behind a cliff (a talus apron at its foot), and the largest carry a second tier
            let open = smoothstep(4.0, 30.0, a0) * (1.0 - smoothstep(2.0, 12.0, cut));
            let n = fbm3(p, 1, 11, 3, seed ^ 0xb077);
            o += m * open * (18.0 * smoothstep(-0.06, 0.04, n) + 80.0 * smoothstep(0.04, 0.07, n) + 60.0 * smoothstep(0.20, 0.23, n));
            // canyons: trunk canyons run along the zero lines of an 8 km noise, side canyons along those of a 2 km
            // noise where a trunk is near, so they branch off it. Two cliffs with a bench between (a rim wall of
            // 70 m, an inner gorge of 70 m), only where the tableland stands high enough to be cut, and not with a slope cap.
            // The tableland itself stands 120 m above the country round it and above its rivers, whose valleys
            // stay where they were and so become canyons with the river on the floor.
            if q.tcap >= 15.9 {
                o += m * 120.0 * smoothstep(4.0, 60.0, a0) * (1.0 - smoothstep(2.0, 12.0, cut));
            }
            let deep = m * smoothstep(60.0, 150.0, o - zl);
            let mut wv = 0.0;
            if deep > 0.0 && q.tcap >= 15.9 {
                let c1 = fbm3(p, 1, 13, 3, seed ^ 0xca70).abs();
                let c2 = fbm3(p, 1, 11, 2, seed ^ 0xca71).abs();
                // The walls are not clean ribbons. Alcoves a hundred metres across move the line of a wall (w1),
                // gullies cut back into it along the zero lines of a 30 m noise (w2), and the lower two fifths of
                // each cliff is a talus slope at its foot, which reaches out in cones where that noise is high.
                let w1 = vnoise3(p, 1, 7, seed ^ 0xca72).x;
                let w2 = vnoise3(p, 1, 5, seed ^ 0xca73).x;
                let d = ((1.0 - c1 * (1.0 / 0.13)).max(0.8 * (1.0 - c2 * (1.0 / 0.16)) * (1.0 - smoothstep(0.12, 0.36, c1))) + 0.05 * w1 + 0.06 * (1.0 - w2.abs() * (1.0 / 0.10)).max(0.0)).max(0.0);
                let tl = 0.03 + 0.09 * smoothstep(-0.3, 0.5, w2);
                let k1 = smoothstep(0.12, 0.20, d);
                let k2 = smoothstep(0.19, 0.26 + tl, d);
                let k3 = smoothstep(0.50, 0.57, d);
                let k4 = smoothstep(0.56, 0.62 + tl, d);
                o -= deep * (42.0 * k1 + 28.0 * k2 + 42.0 * k3 + 28.0 * k4);
                wv = w1;
            }
            // beds: the walls of canyon country are stepped. The beds are 10 to 24 m thick and level, but their
            // ledges rise and fall a few metres along a wall; two in three are hard and stand as a cliff with a
            // ledge on top, the others weather back to a plain slope (on gentle ground the hard ones are low benches)
            let ub = o + 7.0 * (o * 0.031).sin() + 4.0 * (o * 0.083 + 1.7).sin() + 3.0 * wv;
            let u = ub * (1.0 / 16.0);
            let hard = smoothstep(-0.5, 0.1, (u.floor() * 2.399 + 0.5).sin());
            o += m * 0.7 * hard * ((u.floor() + smoothstep(0.30, 0.70, u - u.floor())) * 16.0 - ub);
        }
        if q.dune > 0.0 {
            // Dune seas (ergs) lie in regions of their own, tens of kilometres across (`ergn`, a 65 km noise): the
            // rest of the desert is stony plain and sand sheet without dunes. Inside, the wind of the region decides
            // the dunes (two noises of 16 and 32 km): transverse ridges and crescents everywhere, alone where it blows one
            // way, riding long linear (seif) megadunes where two winds meet and star megadunes where it turns all round. `ea` is the sand
            // supply, low at an erg's margin, where the dunes thin out into lone crescents (barchans).
            // (the wind blows from the equator: slip faces look to the pole, away from the sun, on both halves
            // of the planet, and a belt along the equator has no dunes, so that the two halves never meet)
            let open = smoothstep(3.0, 14.0, a0) * (1.0 - smoothstep(0.5, 5.0, cut)) * smoothstep(1000.0, 5000.0, (p.i.y as f32).abs());
            let ergn = fbm3(p, 1, 16, 2, seed ^ 0xe760);
            let d = q.dune * open * smoothstep(-0.05, 0.1, ergn);
            if d > 0.0 {
                let ea = smoothstep(-0.05, 0.45, ergn);
                let star_w = smoothstep(0.2, 0.5, vnoise3(p, 1, 15, seed ^ 0xe761).x);
                let lin_w = (1.0 - star_w) * smoothstep(-0.05, 0.25, vnoise3(p, 1, 14, seed ^ 0xe762).x);
                let mut add = 0.0;
                {
                    // transverse dunes about 256 m apart, crests across the wind: a long windward slope, a sharp
                    // crest, a slip face near the angle of repose. `amp` gathers them into dune fields with flats
                    // between, where only the crests are left as lone crescents. `w1` crowds the crests together and
                    // spreads them (they are 160 to 370 m apart), `cr` makes each rise, fall and end along its length,
                    // `n3` bends it and `n4` makes neighbours merge and fork; where a crest is low it has run ahead,
                    // downwind, so its ends are horns: crescents. `g` is how crowded the crests are here: crowded
                    // dunes are lower, and all keep the same slip face.
                    let amp = smoothstep(-0.45, 0.15, fbm3(p, 1, 11, 2, seed ^ 0xd00e)) * ea;
                    let w1 = vnoise3(p, 3, 12, seed ^ 0xd11e);
                    let cr = vnoise3(p, 3, 11, seed ^ 0xd22e);
                    let n3 = vnoise3(p, 3, 10, seed ^ 0xd33e);
                    let n4 = vnoise3(p, 1, 9, seed ^ 0xd44e);
                    let crest = 0.3 + 0.7 * smoothstep(-0.6, 0.5, cr.x);
                    let mut south = 1.0;
                    if p.i.y < 0 {
                        south = -1.0;
                    }
                    let u = south * (lattice(p, 4, 10, glam::IVec3::ZERO).1.y + 1.3 * w1.x) - 0.35 * (1.0 - crest) - 0.35 * n3.x - 0.6 * n4.x;
                    let t = u - u.floor();
                    let g = (south * (1.0 + 0.244 * w1.z) + 0.08 * cr.z - 0.26 * n3.z - 0.15 * n4.z).abs().clamp(0.7, 2.5);
                    // (the slip face is as wide as the dune's height asks for at the angle of repose)
                    let hh = d * (10.0 + 26.0 * amp) * crest / g;
                    let sf = (hh * g * 0.0068).clamp(0.03, 0.4);
                    let mut x = (1.0 - t) / sf;
                    if t < 1.0 - sf {
                        x = t / (1.0 - sf);
                    }
                    let prof = (x * x * (2.0 - x) - 0.35 * (1.0 - amp)).max(0.0);
                    // (on linear and star dunes they ride the big dune's flanks: compound dunes)
                    add += hh * prof;
                }
                if lin_w > 0.0 {
                    // linear dunes: sharp, sinuous crests along the wind, one to four kilometres apart and 40 to 110 m high, near the angle of repose by the crest, that rise and
                    // fall over kilometres and end or join their neighbours (the zero lines of a noise stretched
                    // eightfold along the meridian, bent by a finer one)
                    let ps = wind_stretch(p);
                    let l1 = vnoise3(ps, 1, 11, seed ^ 0xe763).x + 0.35 * vnoise3(ps, 1, 10, seed ^ 0xe764).x + 0.12 * vnoise3(p, 1, 9, seed ^ 0xe765).x;
                    let hl = d * (40.0 + 70.0 * ea) * smoothstep(-0.7, 0.4, vnoise3(ps, 1, 13, seed ^ 0xe766).x);
                    // (vegetation) a slip face: one side of the crest is drawn in to under half the width of the other,
                    // so the crest stands over a steep lee face (the side changes from dune to dune, as on seifs)
                    let mut la = l1 * 0.8;
                    if l1 > 0.0 {
                        la = l1 * 1.8;
                    }
                    let sl = 1.0 - (la.abs() * (1.0 / 0.25)).min(1.0);
                    add += lin_w * hl * sl * sl;
                }
                if star_w > 0.0 {
                    // star dunes: steep sharp arms (the zero lines of two 2 km noises, which cross) on broad mounds some four kilometres
                    // apart, up to 250 m high: where arms cross on a mound they rise to a peak, and they wander out to the next.
                    // (vegetation) Each arm is a ridge with a slip face, as the linear dunes have: one side drawn in to under half
                    // the width of the other, so the crest is sharp and stands over a steep lee face
                    let sa = vnoise3(p, 1, 12, seed ^ 0xe767).x;
                    let sb = vnoise3(p, 1, 11, seed ^ 0xe768).x + 0.4 * vnoise3(p, 1, 10, seed ^ 0xe769).x;
                    let sc = vnoise3(p, 1, 11, seed ^ 0xe76a).x;
                    let mound = smoothstep(-0.3, 0.6, sa);
                    let mut ab = sb * 0.8;
                    if sb > 0.0 {
                        ab = sb * 1.8;
                    }
                    let mut ac = sc * 0.8;
                    if sc < 0.0 {
                        ac = sc * 1.8;
                    }
                    let a1 = 1.0 - (ab.abs() * (1.0 / 0.3)).min(1.0);
                    let a3 = 1.0 - (ac.abs() * (1.0 / 0.3)).min(1.0);
                    let arm = a1.max(0.85 * a3);
                    // (the arms carry the height out down the mound's flanks, so the dune is a peaked star and not a dome)
                    add += star_w * d * (60.0 + 190.0 * ea) * mound * (2.0 - mound) * (0.15 + 0.85 * arm * arm);
                }
                o += add;
            }
        }
        if q.karst > 0.0 {
            // (ground agent) Karst: where rain soaks into limestone (`limestone`, the rock map of `BodyData::rock_kind`)
            // it dissolves the rock from below. In regions of it (a 16 km noise), away from the rivers, the ground is
            // pitted with dolines, smooth bowls 30 to 80 m across and a third as deep, in most 128 m cells; one in eight
            // is a collapse sinkhole instead, its walls sheer from the rim, and where it is warm that one is a cenote, its
            // floor flooded (the water is the ground's colour, terrain.wgsl). Where it is warm and wet as well, groups of
            // limestone towers stand on the plain (a 4 km noise): one in most 256 m cells, 80 to 150 m across and 70 to
            // 220 m high, near-sheer sides under a domed top, frayed in plan, a scree toe at the foot.
            let open = smoothstep(2.0, 10.0, a0) * (1.0 - smoothstep(1.0, 6.0, cut));
            // (the region first: the rock map's four noises only inside one)
            let reg = q.karst * open * smoothstep(0.15, 0.4, vnoise3(p, 1, 14, seed ^ 0xca51).x) * self.karst_home(p);
            let mut k = 0.0;
            if reg > 0.0 {
                k = reg * smoothstep(0.35, 0.75, limestone(p, seed));
            }
            if k > 0.0 {
                let mut add = 0.0;
                let dc = karst_cell(p, 7, seed ^ 0xca55);
                if dc.y < 0.8 * k {
                    let r = 0.12 + 0.2 * dc.z;
                    let x = dc.x / r;
                    let mut pit = 40.0 * r * (1.0 - x * x).max(0.0) * (1.0 - x * x).max(0.0);
                    if dc.w < 0.125 {
                        // (a collapse sinkhole: 14 to 26 m deep)
                        pit = (6.0 + 64.0 * r) * (1.0 - smoothstep(0.82, 1.0, x));
                    }
                    add -= pit;
                }
                let tw = q.tower * k * smoothstep(-0.2, 0.25, vnoise3(p, 1, 12, seed ^ 0xca52).x);
                if tw > 0.0 {
                    let tc = karst_cell(p, 8, seed ^ 0xca53);
                    if tc.y < 0.85 {
                        let r = 0.16 + 0.14 * tc.z;
                        let x = tc.x / r * (1.0 + 0.12 * vnoise3(p, 1, 5, seed ^ 0xca54).x);
                        let x2 = x * x;
                        let hh = tw * (70.0 + 150.0 * tc.w) * (1.0 + 0.1 * vnoise3(p, 1, 6, seed ^ 0xca56).x);
                        let tp = (1.0 - x2 * x2).max(0.0).powf(0.5) + 0.1 * (1.0 - smoothstep(0.9, 1.5, x));
                        add += hh * tp;
                    }
                }
                o += add;
            }
        }
        o
    }

    /// (ground agent) Karst keeps out of the land round a showcase's or a home forest's home site, which stays as it
    /// was (`universe::HOME_KEEP`): 0 there, 1 from 17 km out. Twin of karst_home in planet.wgsl.
    pub fn karst_home(&self, p: WPos) -> f32 {
        if self.home[3] <= 0.0 {
            return 1.0;
        }
        let d = p.to_d();
        let up = (d / d.length()).as_vec3();
        smoothstep(14000.0, 17000.0, (up - Vec3::new(self.home[0], self.home[1], self.home[2])).length() * self.home[3])
    }

    /// The knobs in effect, for `get_body` and the `planet shape` command.
    pub fn describe(&self) -> serde_json::Value {
        let json = |v: &[f32; NK]| serde_json::Value::Object(SHAPE_KNOBS.iter().enumerate().filter(|(i, _)| *i != K_VWIDTH || std::ptr::eq(v, &self.base)).map(|(i, d)| (d.0.to_string(), serde_json::json!(v[i]))).collect());
        let mut v = json(&self.base);
        v["preset"] = serde_json::json!(self.rules.preset);
        v["biomes"] = serde_json::Value::Object(self.per.iter().enumerate().filter_map(|(i, f)| f.as_ref().map(|f| (BIOMES[i].name.to_string(), json(f)))).collect());
        v
    }
}

/// (ground agent) The limestone share of the rock map at a place (the second weight of `BodyData::rock_kind`).
/// Twin of limestone in planet.wgsl.
pub fn limestone(p: WPos, seed: u32) -> f32 {
    let u = vnoise3(p, 1, 15, seed ^ 0x51).x + 0.35 * vnoise3(p, 1, 13, seed ^ 0x52).x;
    let v = vnoise3(p, 1, 15, seed ^ 0x53).x + 0.35 * vnoise3(p, 1, 13, seed ^ 0x54).x;
    smoothstep(-0.05, 0.05, u) * (1.0 - smoothstep(-0.05, 0.05, v))
}

/// (ground agent) The nearest karst feature (a doline, a tower) on a lattice of 2^n m cells with one in each cell:
/// (its distance in cells, three numbers 0..1 of it). Twin of karst_cell in planet.wgsl.
pub fn karst_cell(p: WPos, n: u32, seed: u32) -> glam::Vec4 {
    let (c, f) = lattice(p, 1, n, glam::IVec3::ZERO);
    let base = glam::IVec3::new(if f.x < 0.5 { -1 } else { 0 }, if f.y < 0.5 { -1 } else { 0 }, if f.z < 0.5 { -1 } else { 0 });
    let mut best = 9.0;
    let mut bc = c;
    for dz in [0, 1] {
        for dy in [0, 1] {
            for dx in [0, 1] {
                let off = base + glam::IVec3::new(dx, dy, dz);
                let cc = c + off;
                let h = crate::procgen::hash3(cc.x, cc.y, cc.z, seed);
                let jit = Vec3::new((h & 0x3ff) as f32, ((h >> 10) & 0x3ff) as f32, ((h >> 20) & 0x3ff) as f32) * (0.5 / 1023.0) + 0.25;
                let d = (off.as_vec3() + jit - f).length();
                if d < best {
                    best = d;
                    bc = cc;
                }
            }
        }
    }
    let h = crate::procgen::hash3(bc.x, bc.y, bc.z, seed ^ 0x6b1d);
    glam::Vec4::new(best, (h & 255) as f32 * (1.0 / 255.0), ((h >> 8) & 255) as f32 * (1.0 / 255.0), ((h >> 16) & 255) as f32 * (1.0 / 255.0))
}

/// A point with its distance along the polar axis shrunk eightfold, for noises stretched along the meridian (the
/// linear dunes, see `Shape::field_extra`). Twin of `wind_stretch` in planet.wgsl.
pub fn wind_stretch(p: WPos) -> WPos {
    WPos { i: glam::IVec3::new(p.i.x, p.i.y >> 3, p.i.z), f: Vec3::new(p.f.x, ((p.i.y & 7) as f32 + p.f.y) * 0.125, p.f.z) }
}

impl BodyData {
    /// (ground agent) The erg at a place, if any (see `Shape::field_extra`): (its dune share 0..1, the kind of its
    /// dunes, the sand supply 0..1, low at its margin, the height the dunes add here). For `query_terrain`.
    pub fn erg_at(&self, p: WPos, up: Vec3) -> Option<(f32, &'static str, f32, f32)> {
        let sh = self.shape.as_ref().filter(|s| s.field)?;
        let s = self.height_layers(p, up, u32::MAX);
        let q = sh.field_q(sh.field_cf(self, p, up, s.land()));
        let ergn = fbm3(p, 1, 16, 2, self.seed ^ 0xe760);
        let e = q.dune * smoothstep(-0.05, 0.1, ergn);
        if e <= 0.0 {
            return None;
        }
        let star = smoothstep(0.2, 0.5, vnoise3(p, 1, 15, self.seed ^ 0xe761).x);
        let lin = (1.0 - star) * smoothstep(-0.05, 0.25, vnoise3(p, 1, 14, self.seed ^ 0xe762).x);
        let kind = if star >= lin.max(1.0 - star - lin) { "star" } else if lin >= 1.0 - star - lin { "linear" } else { "transverse" };
        let h0 = sh.field_apply(self.zero_level(), &s, &q);
        let dh = sh.field_extra(self.seed, self.zero_level(), p, &q, s.hr - s.h, h0) - sh.field_extra(self.seed, self.zero_level(), p, &FieldQ { dune: 0.0, ..q }, s.hr - s.h, h0);
        Some((e, kind, smoothstep(-0.05, 0.45, ergn), dh))
    }

    /// (ground agent) Whether the dunes of an erg may reach a terrain node (its nine points `dirs` and their heights
    /// `hs`, `arc` its width in metres): the biome table has dunes within a cell of the climate at one of the points,
    /// and the erg noise of `Shape::field_extra` comes within reach of its threshold. The nodes no erg reaches are
    /// drawn by the pipelines without that code (VOLC_CODE off, see `Terrain::node_bounds`).
    pub fn erg_near(&self, dirs: &[DVec3; 9], hs: &[f32; 9], arc: f64) -> bool {
        let Some(sh) = &self.shape else { return false };
        let Some(lut) = &sh.lut else { return false };
        if !sh.field || !lut.iter().any(|c| c[7] > 0) {
            return false;
        }
        if arc > 20000.0 {
            return true;
        }
        let slack = 0.05 + 3.0 * arc as f32 / 65536.0;
        let (mut dune, mut erg) = (false, false);
        let g = GRID as i32;
        for (i, d) in dirs.iter().enumerate() {
            let p = WPos::from_d(*d * self.radius);
            erg = erg || fbm3(p, 1, 16, 2, self.seed ^ 0xe760) > -0.05 - slack;
            if !dune {
                let cf = sh.field_cf(self, p, d.as_vec3(), hs[i]);
                if cf[0] < 0.0 {
                    return true;
                }
                let x0 = (cf[0] * GRID as f32 - 0.5).clamp(0.0, (GRID - 1) as f32).floor() as i32;
                let y0 = (cf[1] * GRID as f32 - 0.5).clamp(0.0, (GRID - 1) as f32).floor() as i32;
                for y in (y0 - 1).max(0)..=(y0 + 2).min(g - 1) {
                    for x in (x0 - 1).max(0)..=(x0 + 2).min(g - 1) {
                        dune = dune || lut[(y * g + x) as usize][7] > 0;
                    }
                }
            }
            if dune && erg {
                return true;
            }
        }
        false
    }

    /// (ground agent) The karst at a place, if any (see `Shape::field_extra`): (its share 0..1, how much of it is warm
    /// tower karst 0..1, the feature the place is on: "tower", "cenote", "sinkhole", "doline" or "", the height they add
    /// here, negative in a pit). For `query_terrain`.
    pub fn karst_at(&self, p: WPos, up: Vec3) -> Option<(f32, f32, &'static str, f32)> {
        let sh = self.shape.as_ref().filter(|s| s.field)?;
        let s = self.height_layers(p, up, u32::MAX);
        let q = sh.field_q(sh.field_cf(self, p, up, s.land()));
        if q.karst <= 0.0 {
            return None;
        }
        let a0 = sh.field_apply(self.zero_level(), &s, &q) - self.zero_level();
        let open = smoothstep(2.0, 10.0, a0) * (1.0 - smoothstep(1.0, 6.0, s.hr - s.h));
        let k = q.karst * open * smoothstep(0.35, 0.75, limestone(p, self.seed)) * smoothstep(0.15, 0.4, vnoise3(p, 1, 14, self.seed ^ 0xca51).x) * sh.karst_home(p);
        if k <= 0.0 {
            return None;
        }
        let mut what = "";
        let dc = karst_cell(p, 7, self.seed ^ 0xca55);
        if dc.y < 0.8 * k && dc.x < 0.12 + 0.2 * dc.z {
            what = if dc.w >= 0.125 { "doline" } else if q.tower > 0.1 { "cenote" } else { "sinkhole" };
        }
        let tw = q.tower * k * smoothstep(-0.2, 0.25, vnoise3(p, 1, 12, self.seed ^ 0xca52).x);
        let tc = karst_cell(p, 8, self.seed ^ 0xca53);
        if tw > 0.0 && tc.y < 0.85 && tc.x < (0.16 + 0.14 * tc.z) * 1.1 {
            what = "tower";
        }
        let h0 = sh.field_apply(self.zero_level(), &s, &q);
        let dh = sh.field_extra(self.seed, self.zero_level(), p, &q, s.hr - s.h, h0) - sh.field_extra(self.seed, self.zero_level(), p, &FieldQ { karst: 0.0, ..q }, s.hr - s.h, h0);
        Some((k, q.tower, what, dh))
    }

    /// (ground agent) Whether karst may reach a terrain node (its nine points `dirs` and their heights `hs`, `arc` its
    /// width in metres): (karst, towers). Karst where the climate at one of the points comes within reach of wet
    /// ground and the limestone and karst-region noises of `Shape::field_extra` come within reach of their thresholds
    /// there; towers where it is warm and wet too. None in nodes over 10 km wide (the shader fades karst out by then).
    /// The nodes no karst reaches are drawn by the pipelines without that
    /// code (VOLC_CODE off, see `Terrain::node_bounds`).
    pub fn karst_near(&self, dirs: &[DVec3; 9], hs: &[f32; 9], arc: f64) -> (bool, bool) {
        let Some(sh) = &self.shape else { return (false, false) };
        if !sh.field || sh.lut.is_none() {
            return (false, false);
        }
        // (a node this wide is some 10 km off or more, where the shader has faded the towers and pits out: it keeps the
        // lean pipelines)
        if arc > 2500.0 {
            return (false, false);
        }
        // (the 8 and 32 km noises of the rock map and the 16 km one of the regions change by at most this much over the node)
        let sl = 0.02 + arc as f32 / 12000.0;
        let (mut karst, mut tower) = (false, false);
        for (i, d) in dirs.iter().enumerate() {
            let p = WPos::from_d(*d * self.radius);
            let cf = sh.field_cf(self, p, d.as_vec3(), hs[i]);
            if cf[0] < 0.0 || cf[1] < 0.27 || cf[0] < 0.10 {
                continue;
            }
            // (none round the home forest, see `Shape::karst_home`)
            if sh.home[3] > 0.0 && (d.as_vec3() - Vec3::new(sh.home[0], sh.home[1], sh.home[2])).length() * sh.home[3] < 14000.0 - arc as f32 {
                continue;
            }
            let s = self.seed;
            let u = vnoise3(p, 1, 15, s ^ 0x51).x + 0.35 * vnoise3(p, 1, 13, s ^ 0x52).x;
            let v = vnoise3(p, 1, 15, s ^ 0x53).x + 0.35 * vnoise3(p, 1, 13, s ^ 0x54).x;
            if u < -0.05 - sl || v > 0.05 + sl || vnoise3(p, 1, 14, s ^ 0xca51).x < 0.15 - sl {
                continue;
            }
            karst = true;
            tower = tower || (cf[0] > 0.59 && cf[1] > 0.47);
        }
        (karst, tower)
    }

    /// Second step of a `shape` block, after `with_biomes`: the per-biome table (it needs to know
    /// which biome holds which climate cell) and the strength of the slope cap, measured on this planet.
    pub fn finish_shape(mut self) -> BodyData {
        // (a planet whose biomes have dunes or canyon country needs the field for them even without a shape block)
        if self.shape.is_none() && self.climate.as_ref().is_some_and(|c| c.cell_biome.iter().any(|b| BIOMES[*b as usize].dunes > 0.0 || BIOMES[*b as usize].mesas > 0.0)) {
            self.shape = Shape::build(&ShapeRules::default(), self.radius).ok().map(std::sync::Arc::new);
        }
        let Some(sh) = self.shape.clone() else { return self };
        let mut sh = (*sh).clone();
        sh.kappa = 0.0;
        sh.lut = None;
        sh.home = [0.0; 4];
        if let Some(c) = &self.climate {
            // (as the GPU has it: Climate::gpu_showcase)
            let g = c.gpu_showcase();
            if g[3] > 0.0 {
                sh.home = [g[0], g[1], g[2], self.radius as f32];
            }
        }
        if let Some(c) = &self.climate {
            sh = sh.with_cells(&c.cell_biome);
        }
        sh.field = sh.needs_field();
        if sh.lut.as_ref().is_some_and(|l| l.iter().any(|c| c[7] > 0)) {
            self.max_height += 220.0;
        }
        // (karst towers and pits, where the climate dissolves limestone: anywhere on a body with the table)
        if sh.lut.is_some() {
            self.max_height += 270.0;
            self.min_height -= 30.0;
        }
        // (buttes on the tablelands of a canyon biome)
        if sh.cliff <= 2.0 && sh.lut.as_ref().is_some_and(|l| l.iter().any(|c| c[5] > quant(2.0))) {
            self.max_height += 280.0;
        }
        if !sh.capped() {
            self.shape = Some(std::sync::Arc::new(sh));
            return self;
        }
        // Slope cap. Every place has a "slope potential" (amplitude over wavelength of the layers
        // that are live there); the cap scales those layers by tcap / (kappa * potential). kappa is
        // how much steeper than its potential this planet's ground really gets: measured here on
        // found here by bisection: the smallest value that leaves at most 0.4% of the sampled land over its cap.
        self.shape = Some(std::sync::Arc::new(sh.clone()));
        let dirs = land_sample(&self, 5000, 0x51a9e);
        let over = |body: &mut BodyData, sh: &Shape| -> bool {
            body.shape = Some(std::sync::Arc::new(sh.clone()));
            let (mut over, mut n) = (0, 0);
            for d in &dirs {
                let (p, up) = (WPos::from_d(*d * body.radius), d.as_vec3());
                let s = body.height_layers(p, up, u32::MAX);
                let q = sh.field_q(sh.field_cf(body, p, up, s.land()));
                if q.tcap < TCAP_OFF {
                    n += 1;
                    over += (slope_tan(body, *d) > q.tcap) as usize;
                }
            }
            over * 250 > n
        };
        // (log2 of kappa between -3 and 9)
        let (mut lo, mut hi) = (-3.0f32, 9.0f32);
        for _ in 0..9 {
            let mid = (lo + hi) * 0.5;
            sh.kappa = mid.exp2();
            if over(&mut self, &sh) { lo = mid } else { hi = mid }
        }
        sh.kappa = hi.exp2();
        self.shape = Some(std::sync::Arc::new(sh));
        self
    }

    /// Share of the land (0..1) whose slope is under `deg` degrees, from 3000 sampled directions.
    pub fn walkability(&self, deg: f32) -> f32 {
        let dirs = land_sample(self, 3000, 0x3a1c);
        if dirs.is_empty() {
            return 1.0;
        }
        let t = deg.to_radians().tan();
        dirs.iter().filter(|d| slope_tan(self, **d) <= t).count() as f32 / dirs.len() as f32
    }
}

/// `n` random directions, those on land (all of them on a dry body).
pub fn land_sample(body: &BodyData, n: usize, seed: u64) -> Vec<DVec3> {
    let mut rng = crate::procgen::Rng::new(body.seed as u64 ^ seed);
    let mut out = vec![];
    for _ in 0..n {
        let z = rng.next() * 2.0 - 1.0;
        let a = rng.next() * std::f64::consts::TAU;
        let s = (1.0 - z * z).sqrt();
        let dir = DVec3::new(s * a.cos(), z, s * a.sin());
        if !body.has_water || body.height_dir(dir, crate::procgen::Stamps::none()) >= body.sea_level {
            out.push(dir);
        }
    }
    out
}

/// Slope of the ground as a tangent (rise over run), measured over 1 m like `query_terrain`.
pub fn slope_tan(body: &BodyData, dir: DVec3) -> f32 {
    let c = body.normal_dir(dir, crate::procgen::Stamps::none(), 1.0).dot(dir.as_vec3()).clamp(1.0e-4, 1.0);
    (1.0 - c * c).sqrt() / c
}

/// What `describe_engine`, `list_biomes` and the docs say about the shape knobs.
pub fn shape_help() -> serde_json::Value {
    serde_json::json!({
        "usage": "set_terrain {body, shape: \"gentle\"} or {shape: {preset?, relief?, ruggedness?, mountain_height?, valley_depth?, flatness?, cliffiness?, max_slope?, valley_width?, biomes?: {taiga: {ruggedness: 2}}}}; null removes it. Console: planet shape gentle | planet shape relief:0.5 taiga.ruggedness:2 | planet new 42 all shape:gentle",
        "knobs": SHAPE_KNOBS.iter().map(|(n, lo, hi, def, about)| serde_json::json!({"name": n, "min": lo, "max": hi, "default": def, "about": about})).collect::<Vec<_>>(),
        "presets": SHAPE_PRESETS.iter().map(|p| serde_json::json!({"name": p.0, "aliases": p.1, "about": p.2, "knobs": p.3.iter().map(|(k, v)| (k.to_string(), serde_json::json!(v))).collect::<serde_json::Map<_, _>>()})).collect::<Vec<_>>(),
        "biomes": "the same knobs (not valley_width) for one climate biome by name; they blend smoothly into the neighbours. Needs a body with a biome mix (set_terrain {biomes}).",
        "check": "get_body returns shape_in_effect and walkability (share of the land under 30 degrees)",
    })
}

// ----------------------------------------------------------------- multipliers baked per terrain node
// The renderer does not look the multipliers up at every vertex (the climate behind them costs more than
// the terrain): each terrain node gets them once, on a grid of BAKE_ROW x BAKE_ROW points, and its
// vertices read between those. See "shape multipliers, baked" in planet.wgsl. The CPU (collision,
// placement, queries) keeps the exact field; the test `baked_multipliers_stay_close` measures the gap.

/// Grid points along one side of a node's baked multipliers (every second vertex of the 33).
pub const BAKE_ROW: usize = 17;
/// Nodes whose multipliers are kept at a time.
pub const BAKE_SLOTS: usize = 4096;
/// Marks a node without a place in the table (bits 17..29 of `Node::info`; bit 16 is the river deltas', bit 30 karst's,
/// see `Terrain::node_bounds`). BAKE_SLOTS must stay under it (test `bake_slots_fit_their_bits`).
pub const BAKE_NO_SLOT: u32 = 0x1fff;

/// Which place in the table each terrain node has. A node keeps its place while it is drawn; places not
/// used in the current frame are handed on, the longest unused first to be met.
pub struct BakeSlots {
    map: std::collections::HashMap<[u32; 4], u32>,
    key: Vec<Option<[u32; 4]>>,
    used: Vec<u64>,
    frame: u64,
    hand: usize,
    state: u64,
}

impl BakeSlots {
    pub fn new(slots: usize) -> Self {
        BakeSlots { map: Default::default(), key: vec![None; slots], used: vec![0; slots], frame: 0, hand: 0, state: 0 }
    }

    /// Start a frame. `state` identifies everything the multipliers depend on (the bodies' recipes and
    /// shape tables): when it changes, every node is baked again.
    pub fn begin_frame(&mut self, state: u64) {
        self.frame += 1;
        if state != self.state {
            self.state = state;
            self.map.clear();
            self.key.iter_mut().for_each(|k| *k = None);
        }
    }

    /// The place of a node (`key`: body, face, level and position) and whether it is new and has to be
    /// baked. None when every place is taken by a node of this frame.
    pub fn slot(&mut self, key: [u32; 4]) -> Option<(u32, bool)> {
        if let Some(&s) = self.map.get(&key) {
            self.used[s as usize] = self.frame;
            return Some((s, false));
        }
        let n = self.key.len();
        for _ in 0..n {
            let s = self.hand;
            self.hand = (self.hand + 1) % n;
            if self.key[s].is_none() || self.used[s] != self.frame {
                if let Some(old) = self.key[s].take() {
                    self.map.remove(&old);
                }
                self.key[s] = Some(key);
                self.used[s] = self.frame;
                self.map.insert(key, s as u32);
                return Some((s as u32, true));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::procgen;
    use serde_json::json;

    #[test]
    fn bake_slots_keep_and_hand_on() {
        let mut t = BakeSlots::new(3);
        t.begin_frame(1);
        let k = |i: u32| [i, 0, 0, 0];
        assert_eq!(t.slot(k(1)), Some((0, true)));
        assert_eq!(t.slot(k(2)), Some((1, true)));
        assert_eq!(t.slot(k(1)), Some((0, false)), "a node met twice in a frame keeps its place");
        assert_eq!(t.slot(k(3)), Some((2, true)));
        assert_eq!(t.slot(k(4)), None, "all three places are in use this frame");
        t.begin_frame(1);
        assert_eq!(t.slot(k(2)), Some((1, false)), "a node keeps its place from frame to frame");
        assert_eq!(t.slot(k(4)), Some((0, true)), "a place not used this frame is handed on");
        assert_eq!(t.slot(k(1)), Some((2, true)), "the node that lost its place is baked again");
        assert_eq!(t.slot(k(3)), None);
        t.begin_frame(2);
        assert_eq!(t.slot(k(2)).map(|s| s.1), Some(true), "a changed planet bakes everything again");
    }

    /// (ground agent) The bake slots live in bits 17..29 of a node's info (bit 30 is karst's): every slot and the
    /// no-slot mark must fit 13 bits, with the mark above every real slot, and the renderer's node list can never
    /// need more slots than there are (three lists of at most MAX_NODES each share them, but a node keeps its slot).
    #[test]
    fn bake_slots_fit_their_bits() {
        assert!(BAKE_NO_SLOT < 1 << 13, "the no-slot mark must fit bits 17..29");
        assert!((BAKE_SLOTS as u32) <= BAKE_NO_SLOT, "every slot must be under the no-slot mark");
        assert!(BAKE_SLOTS as u32 + (BAKE_SLOTS as u32) / 2 < 1 << 13, "keep room to grow the table within 13 bits");
        let mut t = BakeSlots::new(BAKE_SLOTS);
        t.begin_frame(1);
        let mut max = 0;
        for i in 0..BAKE_SLOTS as u32 + 10 {
            if let Some((s, _)) = t.slot([i, 0, 0, 0]) {
                max = max.max(s);
            }
        }
        assert!(max < BAKE_NO_SLOT, "slot {max} does not fit");
    }

    /// The ground the renderer draws from baked multipliers against the exact field the CPU uses.
    /// Near the camera (nodes up to 64 m across, points 4 m apart at most) they must agree to a few
    /// centimetres even where a biome border crosses mountains; the limits further out are what was
    /// measured, with some room, so that a change that makes them worse is noticed.
    #[test]
    fn baked_multipliers_stay_close() {
        let body = earth(Some(json!({"ruggedness": 1.5, "mountain_height": 1.2, "biomes": {"prairie": {"flatness": 4.0, "mountain_height": 0.1, "ruggedness": 0.35, "valley_depth": 0.3}}})), true);
        let sh = body.shape.as_ref().unwrap();
        let zl = body.zero_level();
        let exact = |p: WPos, up: Vec3| {
            let s = body.height_layers(p, up, u32::MAX);
            let cf = sh.field_cf(&body, p, up, s.land());
            (s, cf)
        };
        let lerp = |a: &[f32; 3], b: &[f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
        // (node size in metres, allowed worst difference in metres)
        for (size, limit) in [(32.0f32, 0.03f32), (64.0, 0.06), (512.0, 3.5), (4096.0, 80.0)] {
            let step = size / (BAKE_ROW - 1) as f32;
            let (mut worst, mut sum, mut n) = (0.0f32, 0.0f64, 0u32);
            for dir in land_sample(&body, 2000, 77) {
                let up = dir.as_vec3();
                let p0 = WPos::from_d(dir * body.radius);
                let t1 = up.cross(Vec3::Y).normalize_or_zero();
                if t1 == Vec3::ZERO {
                    continue;
                }
                let t2 = up.cross(t1);
                // one cell of the node's grid, and the points a vertex can be at inside it
                let c = [exact(p0, up).1, exact(p0.add(t1 * step), up).1, exact(p0.add(t2 * step), up).1, exact(p0.add((t1 + t2) * step), up).1];
                for (fx, fy) in [(0.5f32, 0.5f32), (0.5, 0.0), (0.25, 0.75)] {
                    let p = p0.add((t1 * fx + t2 * fy) * step);
                    let (s, cf) = exact(p, up);
                    let ci = lerp(&lerp(&c[0], &c[1], fx), &lerp(&c[2], &c[3], fx), fy);
                    let d = (sh.field_apply(zl, &s, &sh.field_q(ci)) - sh.field_apply(zl, &s, &sh.field_q(cf))).abs();
                    worst = worst.max(d);
                    sum += d as f64;
                    n += 1;
                }
            }
            println!("baked multipliers, node {size} m: worst {worst:.4} m, mean {:.5} m over {n} points", sum / n as f64);
            assert!(worst <= limit, "node {size} m: baked multipliers move the ground by {worst} m (limit {limit})");
        }
    }

    fn rules(v: serde_json::Value) -> ShapeRules {
        ShapeRules::try_from(v).unwrap()
    }

    fn planet(preset: &str, seed: u32, shape: Option<serde_json::Value>, biomes: bool) -> BodyData {
        let (t, bi) = procgen::preset(preset, 320_000.0).unwrap();
        let r = shape.map(rules);
        let mut b = BodyData::compile_shaped("t", 320_000.0, seed, &t, &bi, r.as_ref()).unwrap();
        if biomes {
            b = b.with_biomes(&biomes::BiomeSel::Name("all".into()), &Default::default(), 20.8).unwrap();
        }
        b.finish_shape()
    }

    /// The earthlike planet with a shape block; `biomes` adds the whole biome library.
    fn earth(shape: Option<serde_json::Value>, biomes: bool) -> BodyData {
        planet("earthlike", 1337, shape, biomes)
    }

    /// Slopes in degrees at sampled land points, sorted.
    fn slopes(body: &BodyData, n: usize, seed: u64) -> Vec<f32> {
        let mut v: Vec<f32> = land_sample(body, n, seed).iter().map(|d| slope_tan(body, *d).atan().to_degrees()).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        v
    }

    fn pct(v: &[f32], p: f32) -> f32 {
        v[((v.len() - 1) as f32 * p) as usize]
    }

    fn dirs(n: usize, seed: u64) -> Vec<DVec3> {
        let mut rng = procgen::Rng::new(seed);
        (0..n)
            .map(|_| {
                let z = rng.next() * 2.0 - 1.0;
                let a = rng.next() * std::f64::consts::TAU;
                let s = (1.0 - z * z).sqrt();
                DVec3::new(s * a.cos(), z, s * a.sin())
            })
            .collect()
    }

    /// The same hash the terrain had before the shape knobs existed (see `defaults_change_nothing`).
    fn height_hash(body: &BodyData, n: usize) -> u64 {
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for d in dirs(n, 0x60_1d) {
            hash = (hash ^ body.height_dir(d, crate::procgen::Stamps::none()).to_bits() as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Without a shape block, with the `default` preset and with every knob written out at its
    /// default, a planet has bit for bit the heights it had before the knobs existed.
    #[test]
    fn defaults_change_nothing() {
        let ones = json!({"relief": 1, "ruggedness": 1, "mountain_height": 1, "valley_depth": 1, "flatness": 1, "cliffiness": 1, "max_slope": 0, "valley_width": 1});
        for name in procgen::PRESETS {
            let plain = planet(name, 1337, None, false);
            for shape in [json!("default"), ones.clone(), json!({})] {
                let b = planet(name, 1337, Some(shape), false);
                assert!(!b.shape.as_ref().unwrap().field, "{name}: the default shape needs no field");
                assert_eq!((b.min_height, b.max_height), (plain.min_height, plain.max_height));
                for d in dirs(400, 5) {
                    assert_eq!(b.height_dir(d, crate::procgen::Stamps::none()).to_bits(), plain.height_dir(d, crate::procgen::Stamps::none()).to_bits(), "{name}");
                }
            }
        }
        let (plain, b) = (planet("earthlike", 42, None, true), planet("earthlike", 42, Some(json!("default")), true));
        for d in dirs(400, 6) {
            assert_eq!(b.height_dir(d, crate::procgen::Stamps::none()).to_bits(), plain.height_dir(d, crate::procgen::Stamps::none()).to_bits());
        }
        // Hashes of 3000 heights per planet, printed by the same function built into the code as it
        // was before the shape knobs (commit 6e6ba44). Bit-exact, so only checked where they were
        // made: powf differs in the last bit between platforms. A deliberate change to a preset's
        // terrain has to update its row.
        if cfg!(all(windows, target_arch = "x86_64")) {
            // (every row that differs is named at once, with its new hash)
            let differ: Vec<String> = GOLDEN
                .iter()
                .filter_map(|(name, want)| {
                    let body = if *name == "biomes" { planet("earthlike", 42, None, true) } else { planet(name, 1337, None, false) };
                    let got = height_hash(&body, 3000);
                    (got != *want).then(|| format!("{name}: {got:#018x}"))
                })
                .collect();
            assert!(differ.is_empty(), "heights differ from the terrain before the shape knobs: {}", differ.join(", "));
        }
    }

    const GOLDEN: &[(&str, u64)] = &[
        ("earthlike", 0xc6616dfbc6b7f1f5), // (changed when high faces kept their ribs and clefts: alpine3; when the rivers became carved channels: op river; with the mountain types: alpine ranges and crags; when rivers began to rise in the ranges: belt_source; with waterfalls and tributaries; with the broken crests; and with the river deltas' fans and their frayed sides; and with the gully networks; and with the wider sea fans; and with the horns and the canyon walls' buttresses; and with the horns of the lower ranges)
        ("moon", 0x3a175923346f96a8),
        ("desert", 0x6c542fa5d1227c94),
        ("archipelago", 0x41ce79c4af072c33),
        ("ice", 0x3ba96c310985d4c8),
        ("biomes", 0x802cff1a227c3502), // (changed when high faces kept their ribs and clefts: alpine3; when the hot desert got its dunes: field_extra; with the carved rivers; with the mountain types; with belt_source; when flatness 1 stopped lowering the hills where the level-country noise passes 1.02; with waterfalls and tributaries; and with the broken crests; and with the river deltas' fans; and with the ergs; and with the gully networks; and with the wider sea fans and the linear dunes' slip faces; and with the star dunes' arms and the bigger lake fans; and with the horns and the canyon walls' buttresses; and with the horns of the lower ranges)
    ];

    #[test]
    fn whole_body_knobs_do_what_they_say() {
        let plain = earth(None, false);
        let sea = plain.sea_level;
        // relief scales every height about sea level
        let half = earth(Some(json!({"relief": 0.5})), false);
        for d in dirs(300, 7) {
            let (a, b) = (plain.height_dir(d, crate::procgen::Stamps::none()), half.height_dir(d, crate::procgen::Stamps::none()));
            assert!((b - (sea + 0.5 * (a - sea))).abs() < 0.02, "relief 0.5: {a} -> {b}");
        }
        let (def, gentle, dramatic, flat) = (slopes(&plain, 3000, 11), slopes(&earth(Some(json!("gentle")), false), 3000, 11), slopes(&earth(Some(json!("dramatic")), false), 3000, 11), slopes(&earth(Some(json!("flat")), false), 3000, 11));
        println!("p95 slope: default {:.1}, gentle {:.1}, dramatic {:.1}, flat {:.1}", pct(&def, 0.95), pct(&gentle, 0.95), pct(&dramatic, 0.95), pct(&flat, 0.95));
        assert!(pct(&gentle, 0.95) < pct(&def, 0.95) * 0.6, "gentle lowers the 95th percentile slope");
        assert!(pct(&flat, 0.95) < pct(&gentle, 0.95));
        // (in rise over run: degrees run out near 90, and the default ranges are steep themselves)
        let rise = |v: &[f32]| pct(v, 0.95).to_radians().tan();
        assert!(rise(&dramatic) > rise(&def) * 1.5, "dramatic: rise over run {:.2} against {:.2}", rise(&dramatic), rise(&def));
        // gentle is walkable, the default is not everywhere
        assert!(earth(Some(json!("gentle")), false).walkability(30.0) > 0.97);
        assert!(plain.walkability(30.0) < 0.92);
        // flatness: more of the land is near level, the mountains that remain are as high as before
        let level = |v: &[f32]| v.iter().filter(|x| **x < 5.0).count() as f32 / v.len() as f32;
        let f2 = slopes(&earth(Some(json!({"flatness": 2})), false), 3000, 11);
        assert!(level(&f2) > level(&def) + 0.15, "flatness 2: level share {} -> {}", level(&def), level(&f2));
        // valley_depth 0 leaves no river cut: no land point is lower than without rivers (but for a river delta's
        // fan, which raises the sea bed off a river's mouth, see delta.rs)
        let dry = earth(Some(json!({"valley_depth": 0})), false);
        assert!(dirs(300, 8).iter().all(|d| dry.height_dir(*d, crate::procgen::Stamps::none()) >= plain.height_dir(*d, crate::procgen::Stamps::none()) - 0.01 || plain.height_river(WPos::from_d(*d * plain.radius), d.as_vec3(), crate::procgen::Stamps::none()).1.delta > 0.0));
        // terraces: a plateau world has both more level ground and more cliffs than the default
        let mesa = slopes(&earth(Some(json!("plateau")), false), 3000, 11);
        assert!(level(&mesa) > 0.5 && pct(&mesa, 0.97) > 45.0, "plateau: level {} p97 {}", level(&mesa), pct(&mesa, 0.97));
    }

    /// The slope cap is statistical: it is tuned on one set of points, and holds on another.
    #[test]
    fn max_slope_is_respected() {
        for cap in [20.0f32, 30.0, 40.0] {
            let b = earth(Some(json!({"max_slope": cap})), false);
            assert!(b.shape.as_ref().unwrap().kappa > 0.0);
            let s = slopes(&b, 6000, 99);
            let over = s.iter().filter(|x| **x > cap).count() as f32 / s.len() as f32;
            println!("max_slope {cap}: p50 {:.1} p99 {:.1} max {:.1}, {:.2}% over", pct(&s, 0.5), pct(&s, 0.99), pct(&s, 1.0), over * 100.0);
            assert!(over < 0.01, "max_slope {cap}: {:.2}% of the land is steeper", over * 100.0);
            assert!(pct(&s, 1.0) < cap + 20.0, "max_slope {cap}: steepest sampled point {:.1}", pct(&s, 1.0));
            // and the land is not simply flattened: the median slope keeps a third of the cap's room
            assert!(pct(&s, 0.5) > 3.0);
        }
        // cliffiness 0 = walkable everywhere (softened to 40 degrees)
        let s = slopes(&earth(Some(json!({"cliffiness": 0})), false), 6000, 99);
        assert!(s.iter().filter(|x| **x > 40.0).count() as f32 / (s.len() as f32) < 0.01);
        // on a dry preset too
        let s = slopes(&planet("desert", 7, Some(json!({"max_slope": 25})), false), 4000, 99);
        assert!(s.iter().filter(|x| **x > 25.0).count() as f32 / (s.len() as f32) < 0.01);
    }

    #[test]
    fn a_biome_override_leaves_the_other_biomes_alone() {
        let plain = earth(None, true);
        let over = earth(Some(json!({"biomes": {"taiga": {"ruggedness": 3, "mountain_height": 0.2}, "hot_desert": {"flatness": 4, "valley_depth": 0}}})), true);
        let sh = over.shape.as_ref().unwrap();
        assert!(sh.field && sh.lut.is_some());
        let (mut same, mut inside, mut changed) = (0, 0, 0);
        for d in dirs(3000, 21) {
            let (p, up) = (WPos::from_d(d * over.radius), d.as_vec3());
            let s = over.height_layers(p, up, u32::MAX);
            let q = sh.field_q(sh.field_cf(&over, p, up, s.land()));
            let (a, b) = (plain.height_dir(d, crate::procgen::Stamps::none()), over.height_dir(d, crate::procgen::Stamps::none()));
            if q.rug == 1.0 && q.mtn == 1.0 && q.val == 1.0 && q.rel == 1.0 {
                // away from the borders of the two biomes: not one bit of difference
                assert_eq!(a.to_bits(), b.to_bits());
                same += 1;
            } else if q.rug > 2.0 {
                inside += 1;
                changed += ((a - b).abs() > 0.5) as usize;
            }
        }
        println!("{same} points untouched, {inside} well inside the taiga of which {changed} moved");
        assert!(same > 1500 && inside > 30 && changed * 2 > inside);
        // No seam: walk from the untouched land into the taiga and watch the difference to the
        // plain planet. It may only grow as fast as the ground itself can change (no step).
        let meridian = |lat: f64| DVec3::new(lat.to_radians().cos() * 0.6, lat.to_radians().sin(), lat.to_radians().cos() * 0.8);
        let rug_at = |lat: f64| {
            let d = meridian(lat);
            let (p, up) = (WPos::from_d(d * over.radius), d.as_vec3());
            sh.field_q(sh.field_cf(&over, p, up, over.height_layers(p, up, u32::MAX).land())).rug
        };
        let mut crossings = 0;
        let mut lat = 20.0;
        while lat < 80.0 && crossings < 3 {
            if rug_at(lat) < 1.2 && rug_at(lat + 0.5) > 1.8 {
                crossings += 1;
                // 0.5 degrees are 2.8 km here: steps of about 2 m. The multipliers change slowly ...
                let at = |i: f64| meridian(lat + 0.5 * i / 1400.0);
                let h: Vec<f32> = (0..=1400).map(|i| over.height_dir(at(i as f64), crate::procgen::Stamps::none())).collect();
                let r: Vec<f32> = (0..=1400).map(|i| rug_at(lat + 0.5 * i as f64 / 1400.0)).collect();
                assert!(r.windows(2).all(|w| (w[1] - w[0]).abs() < 0.02), "the ruggedness multiplier steps");
                // ... and the ground has no step: across the biggest 2 m rise of the walk, eight
                // quarter-metre steps each rise a fraction of it
                let worst = (0..1400).max_by(|a, b| (h[a + 1] - h[*a]).abs().total_cmp(&(h[b + 1] - h[*b]).abs())).unwrap();
                let rise = (h[worst + 1] - h[worst]).abs();
                let fine: Vec<f32> = (0..=8).map(|k| over.height_dir(at(worst as f64 + k as f64 / 8.0), crate::procgen::Stamps::none())).collect();
                let step = fine.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0f32, f32::max);
                println!("border at latitude {lat}: steepest 2 m rise {rise:.2} m, steepest 0.25 m rise inside it {step:.2} m");
                assert!(step < rise * 0.3 + 0.05, "a step of {step} m in the ground at the biome border (latitude {lat})");
            }
            lat += 0.5;
        }
        assert!(crossings > 0, "no border between the taiga and its neighbours on the test meridian");
    }

    #[test]
    fn rules_parse_and_refuse() {
        let mut r = rules(json!("rolling"));
        assert_eq!(r.preset.as_deref(), Some("gentle"));
        r.patch(&json!({"relief": 0.5, "biomes": {"forest": {"ruggedness": 2}}})).unwrap();
        assert_eq!((r.preset.as_deref(), r.knobs["relief"]), (Some("gentle"), 0.5));
        assert!(r.biomes.contains_key("temperate_broadleaf_forest"), "aliases resolve to the biome's name: {:?}", r.biomes);
        // a scene keeps the block as written
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(serde_json::from_value::<ShapeRules>(v).unwrap(), r);
        // naming a preset starts again
        r.patch(&json!({"preset": "flat"})).unwrap();
        assert!(r.knobs.is_empty() && r.biomes.is_empty());
        for bad in [json!("bumpy"), json!({"releif": 1}), json!({"relief": 9}), json!({"max_slope": 2}), json!({"biomes": {"marsh": {"relief": 2}}}), json!({"biomes": {"taiga": {"valley_width": 2}}}), json!({"biomes": {"narnia": {}}}), json!(3)] {
            assert!(ShapeRules::try_from(bad.clone()).is_err(), "{bad} should be refused");
        }
        let p = ShapeRules::words_to_patch(&["gentle", "relief:0.5", "taiga.ruggedness:2"]).unwrap();
        assert_eq!(p, json!({"preset": "gentle", "relief": 0.5, "biomes": {"taiga": {"ruggedness": 2.0}}}));
        // every preset builds, and its knobs are in range
        for p in SHAPE_PRESETS {
            let s = Shape::build(&rules(json!(p.0)), 320_000.0).unwrap();
            for (i, d) in SHAPE_KNOBS.iter().enumerate() {
                assert!((d.1..=d.2).contains(&s.base[i]), "{}.{}", p.0, d.0);
            }
            assert!(p.3.iter().all(|(k, _)| SHAPE_KNOBS.iter().any(|d| d.0 == *k)), "{}: unknown knob", p.0);
        }
        // the describe output names every knob
        let d = earth(Some(json!({"preset": "playable", "biomes": {"taiga": {"relief": 2}}})), true).shape.as_ref().unwrap().describe();
        assert_eq!((d["max_slope"].as_f64(), d["preset"].as_str(), d["biomes"]["taiga"]["relief"].as_f64()), (Some(32.0), Some("playable"), Some(2.0)));
    }

    /// The shader works the field out with the same numbers, in the same order, as the code here,
    /// and reads the same layout.
    #[test]
    fn shader_twin_matches() {
        let wgsl = include_str!("../shaders/planet.wgsl");
        let terrain = include_str!("../shaders/terrain.wgsl");
        let cpu = include_str!("shape.rs");
        let layers = include_str!("procgen.rs");
        let numbers = |s: &str, start: &str, end: &str| -> Vec<String> {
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
        for (rust, shader) in [("pub fn limestone(", "fn limestone("), ("pub fn karst_cell(", "fn karst_cell(")] {
            let (a, b) = (numbers(cpu, rust, "\n}\n"), numbers(wgsl, shader, "\n}\n"));
            assert!(a.len() > 5 && a == b, "{rust} in shape.rs and {shader} in planet.wgsl differ:\n{a:?}\n{b:?}");
        }
        for (rust, shader) in [("pub fn flat_mul(", "fn flat_mul("), ("pub fn field_q(", "fn shape_q("), ("pub fn field_apply(", "fn shape_apply("), ("pub fn field_extra(", "fn shape_extra(")] {
            let (a, b) = (numbers(cpu, rust, "\n    }\n"), numbers(wgsl, shader, "\n}\n"));
            assert!(a.len() > 5 && a == b, "{rust} in shape.rs and {shader} in planet.wgsl differ:\n{a:?}\n{b:?}");
        }
        // the same words, too: every line of arithmetic of field_apply has its line in shape_apply
        let squash = |s: &str| s.replace([' ', '\n', ';'], "").replace("self.kappa", "kappa").replace("letmut", "var").replace("let", "var");
        let body = |s: &str, start: &str, end: &str| {
            let a = s.find(start).unwrap();
            squash(&s[a..a + s[a..].find(end).unwrap()])
        };
        let (rs, sh) = (body(cpu, "pub fn field_apply(", "\n    }\n"), body(wgsl, "fn shape_apply(", "\n}\n"));
        for line in ["varh0=land+mm*s.mtn_r+mr*s.rug_r+q.val*s.carve_r", "varmc=q.val*mv", "varh=s.h+u*(land-(s.h-s.mtn-s.rug-s.carve-s.tc))-u*s.tc",
            "h+=mm*(s.mtn+u*(s.mtn_r-s.mtn))-s.mtn", "h+=mr*(s.rug+u*(s.rug_r-s.rug))-s.rug", "h+=mc*(s.carve+u*(s.carve_r-s.carve))-s.carve", "h+=(q.rel-1.0)*(h-zl)", "varwob=(q.f-0.5)*60.0", "varu=(a0+wob+(q.f-0.5)*300.0*m)*(1.0/70.0)", "r=r*(1.0+m*(r-1.0))", "varat=(fl+(r*r*(3.0-2.0*r))*(1.0-0.08*m)+t*(0.08*m))*70.0-wob"] {
            assert!(rs.contains(line), "field_apply lost the line {line}");
            assert!(sh.contains(line), "shape_apply (planet.wgsl) lost the line {line}");
        }
        // the layer loop keeps the same sums on both sides, and terrain.wgsl's three-point copy too
        let (rs, sh, t3) = (body(layers, "fn height_layers_raw(", "\n    }\n"), body(wgsl, "fn terrain_layers_raw(", "\n}\n"), squash(terrain));
        for line in ["s.tc=s.tc*keep+t*tgt", "s.pbw+=reach", "s.pbt+=reach*tgt", "s.hr+=d", "s.mtn_r+=d", "s.rug_r+=d", "s.carve_r+=d", "s.mtn*=keep", "s.rug*=keep", "s.carve*=keep"] {
            assert!(rs.contains(line), "height_layers lost the line {line}");
            assert!(sh.contains(line), "terrain_layers (planet.wgsl) lost the line {line}");
            assert!(t3.contains(&line.replace("s.", "s_")), "terrain_height3 (terrain.wgsl) lost the line {line}");
        }
        for (line, wl, tl) in [("s.pm+=(l.v[0]*mf).abs()*l.x[3]", "s.pm+=abs(l.v.x*mf)*l.x.w", "s_pm+=abs(l.v.x*mf)*l.x.w"), ("s.pr+=(l.v[0]*mf).abs()*l.x[3]", "s.pr+=abs(l.v.x*mf)*l.x.w", "s_pr+=abs(l.v.x*mf)*l.x.w"),
            ("s.pc+=(l.v[0]*mf).abs()*l.x[3]", "s.pc+=abs(l.v.x*mf)*l.x.w", "s_pc+=abs(l.v.x*mf)*l.x.w"), ("varreach=t/v.max(0.000001)*l.x[3]", "varreach=t/max(v,0.000001)*l.x.w", "varreach=t/max(v,vec3f(0.000001))*l.x.w"),
            ("varmutt=v*mf*l.v[0]", "vart=v*mf*l.v.x", "vart=v*mf*l.v.x"), ("varmask=(l.u[0]>>24)&0xf", "varmask=(l.u.x>>24u)&0xfu", "varmask=(l.u.x>>24u)&0xfu"), ("varclass=l.u[0]>>28", "varlclass=l.u.x>>28u", "varlclass=l.u.x>>28u")] {
            assert!(layers.replace([' ', '\n', ';'], "").replace("let", "var").contains(line), "height_layers lost the line {line}");
            assert!(sh.contains(wl), "terrain_layers (planet.wgsl) lost the line {wl}");
            assert!(t3.contains(tl), "terrain_height3 (terrain.wgsl) lost the line {tl}");
        }
        // layout: the field of a body, the per-biome table and the order of the sums
        assert!(wgsl.contains(&format!("shape_lut: array<vec4u, {}>", GRID * GRID)));
        assert!(wgsl.contains("* (1.0 / 4096.0)") && cpu.contains("* (1.0 / 4096.0)"));
        let fields = |s: &str, start: &str| -> Vec<String> {
            let a = s.find(start).unwrap();
            let b = &s[a..a + s[a..].find("\n}").unwrap()];
            b.lines().filter(|l| !l.trim_start().starts_with("//")).flat_map(|l| l.split("//").next().unwrap().split(',').map(|x| x.to_string()).collect::<Vec<_>>()).filter_map(|x| x.split(':').next().map(|n| n.trim().trim_start_matches("pub ").to_string()).filter(|n| !n.is_empty() && !n.contains('{') && x.contains(':'))).collect()
        };
        assert_eq!(fields(cpu, "pub struct Sums {"), fields(wgsl, "struct LayerSums {"));
        assert_eq!(fields(cpu, "pub struct FieldQ {"), ["rel", "rug", "mtn", "val", "cliff", "tcap", "f", "dune", "karst", "tower"]);
        // (the GPU keeps karst and tower out of ShapeQ, in g_kq)
        assert!(wgsl.contains("struct ShapeQ { rel: f32, rug: f32, mtn: f32, val: f32, cliff: f32, tcap: f32, f: f32, dune: f32 };"));
        assert!(terrain.contains("shape_apply(b, LayerSums(h.x, s_hr.x, s_mtn.x, s_rug.x, s_carve.x, s_mtn_r.x, s_rug_r.x, s_carve_r.x, s_tc.x, s_pm.x, s_pr.x, s_pbw.x, s_pbt.x, s_pc.x), q)"));
        assert_eq!(crate::renderer::PLANETS_SIZE % 16, 0);
        assert!(crate::renderer::PLANETS_SIZE <= 65536, "the planets block must stay within the smallest uniform buffer limit");
    }

    /// Prints the dunes along a meridian through a place: `SITE=lat,lon cargo test --release dune_profile -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn dune_profile() {
        let v: Vec<f64> = std::env::var("SITE").unwrap_or("20,0".into()).split(',').map(|x| x.parse().unwrap()).collect();
        let b = planet("earthlike", 7, None, true);
        let sh = b.shape.as_ref().expect("a planet with a hot desert has the field");
        for i in 0..60 {
            let d = crate::universe::Site::new(0, b.radius, v[0], v[1]).dir(if std::env::var("EAST").is_ok() { i as f64 * 10.0 } else { 0.0 }, if std::env::var("EAST").is_ok() { 0.0 } else { i as f64 * 10.0 });
            let (p, up) = (WPos::from_d(d * b.radius), d.as_vec3());
            let s = b.height_layers(p, up, u32::MAX);
            let q = sh.field_q(sh.field_cf(&b, p, up, s.land()));
            let h0 = sh.field_apply(b.zero_level(), &s, &q);
            println!("{:4} m: dune {:.2} cut {:.1} above sea {:.1} dunes add {:.2}", i * 10, q.dune, s.hr - s.h, h0 - b.zero_level(), sh.field_extra(b.seed, b.zero_level(), p, &q, s.hr - s.h, h0) - h0);
        }
    }

    /// Prints what every preset does to the home planet (run with --ignored --nocapture).
    #[test]
    #[ignore]
    fn shape_report() {
        let mut names: Vec<serde_json::Value> = SHAPE_PRESETS.iter().map(|p| json!(p.0)).collect();
        names.extend([json!({"max_slope": 20}), json!({"max_slope": 30}), json!({"cliffiness": 0}), json!({"flatness": 2}), json!({"flatness": 4}), json!({"valley_depth": 0})]);
        for n in names {
            let t0 = std::time::Instant::now();
            let b = earth(Some(n.clone()), false);
            let dt = t0.elapsed().as_secs_f32();
            let s = slopes(&b, 6000, 77);
            let hs: Vec<f32> = land_sample(&b, 6000, 77).iter().map(|d| b.height_dir(*d, crate::procgen::Stamps::none()) - b.sea_level).collect();
            let mean = hs.iter().sum::<f32>() / hs.len() as f32;
            let top = hs.iter().cloned().fold(0.0f32, f32::max);
            println!("{:28} build {dt:.2}s kappa {:.2} | slope p50 {:.1} p95 {:.1} p99 {:.1} p99.9 {:.1} max {:.1} | walk30 {:.3} | land {} mean {mean:.0} m top {top:.0} m | level(<5deg) {:.2}",
                n.to_string(), b.shape.as_ref().unwrap().kappa, pct(&s, 0.5), pct(&s, 0.95), pct(&s, 0.99), pct(&s, 0.999), pct(&s, 1.0), b.walkability(30.0), hs.len(), s.iter().filter(|x| **x < 5.0).count() as f32 / s.len() as f32);
        }
    }

    /// Writes scenes/shape/*.json for the proof pictures: the demo planet with each preset at one
    /// site (lowland with mountains 5 km to the north), and a biome planet where the prairie is
    /// level and everything else is rough, with the site on that border.
    #[test]
    #[ignore]
    fn write_shape_test_scenes() {
        use crate::universe::{east_north, latlon_from_dir, Cosmos, Universe};
        let dir_out = concat!(env!("CARGO_MANIFEST_DIR"), "/scenes/shape");
        std::fs::create_dir_all(dir_out).unwrap();
        let system = |seed: u32, shape: Option<serde_json::Value>, sel: Option<&str>, spawn: Option<[f64; 2]>| {
            let mut u = Universe::default_system(seed, 320_000.0);
            let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
            terra.shape = shape.map(rules);
            terra.biomes = sel.map(|n| biomes::BiomeSel::Name(n.into()));
            terra.spawn = spawn;
            u
        };
        let body_of = |u: &Universe, seed: u32| {
            let c = Cosmos::build(u.clone(), seed, 40.0).unwrap();
            c.bodies[c.home].data.clone()
        };
        let write = |file: &str, seed: u32, u: &Universe| {
            let scene = json!({"settings": {"seed": seed}, "universe": u, "entities": [], "terrain_edits": [], "scripts": []});
            std::fs::write(format!("{dir_out}/{file}.json"), serde_json::to_string_pretty(&scene).unwrap()).unwrap();
        };
        let step = |d: DVec3, east_m: f64, north_m: f64, r: f64| {
            let (e, n) = east_north(d);
            (d + e * (east_m / r) + n * (north_m / r)).normalize()
        };
        // 1. the demo planet: a dry lowland site with real mountains 4 to 7 km north and a river valley in view
        let plain = body_of(&system(1337, None, None, None), 1337);
        let mut best = (f32::MIN, DVec3::X);
        for d in dirs(40_000, 0xa11) {
            if d.y.abs() > 0.6 {
                continue;
            }
            let h = plain.height_dir(d, crate::procgen::Stamps::none());
            if !(55.0..140.0).contains(&h) {
                continue;
            }
            let sums = |e: f64, n: f64| {
                let q = step(d, e, n, plain.radius);
                plain.height_layers(WPos::from_d(q * plain.radius), q.as_vec3(), u32::MAX)
            };
            let (a, b, c) = (sums(0.0, 4000.0), sums(-1500.0, 6000.0), sums(1500.0, 7000.0));
            let river = [sums(-800.0, 1500.0), sums(0.0, 2200.0), sums(800.0, 3000.0), sums(0.0, 3500.0)].iter().map(|s| s.pbw).fold(0.0f32, f32::max);
            let score = a.mtn_r.min(900.0) + b.mtn_r.min(900.0) + c.mtn_r.min(900.0) + if river > 0.0 { 600.0 } else { 0.0 } - (sums(0.0, 800.0).mtn_r - 60.0).max(0.0) * 3.0;
            if score > best.0 {
                best = (score, d);
            }
        }
        let (lat, lon) = latlon_from_dir(best.1);
        println!("preset site: lat {lat:.3} lon {lon:.3} (score {:.0})", best.0);
        for p in SHAPE_PRESETS {
            let u = system(1337, Some(json!(p.0)), None, Some([lat, lon]));
            let b = body_of(&u, 1337);
            println!("{:10} walkability {:.3}, ground at the site {:.0} m", p.0, b.walkability(30.0), b.height_dir(best.1, crate::procgen::Stamps::none()));
            write(p.0, 1337, &u);
        }
        // 2. a border: the prairie level, the rest of the planet rougher than usual
        let shape = json!({"ruggedness": 1.5, "mountain_height": 1.2, "biomes": {"prairie": {"flatness": 4, "ruggedness": 0.35, "mountain_height": 0.1, "valley_depth": 0.3}}});
        let b = body_of(&system(7, Some(shape.clone()), Some("all"), None), 7);
        let sh = b.shape.as_ref().unwrap();
        let rug = |d: DVec3| {
            let (p, up) = (WPos::from_d(d * b.radius), d.as_vec3());
            let s = b.height_layers(p, up, u32::MAX);
            (sh.field_q(sh.field_cf(&b, p, up, s.land())).rug, s)
        };
        let mut best = (f32::MIN, DVec3::X, 0.0f64);
        for d in dirs(60_000, 0xb0d) {
            let (r0, s0) = rug(d);
            if r0 > 0.45 || s0.h < 50.0 {
                continue;
            }
            // the levelled prairie must still be dry land, here and 1.2 km around
            let dry = |q: DVec3| b.height_dir(q, crate::procgen::Stamps::none()) > b.zero_level() + 20.0;
            if !dry(d) || ![(1200.0, 0.0), (-1200.0, 0.0), (0.0, 1200.0), (0.0, -1200.0)].iter().all(|(e, n)| dry(step(d, *e, *n, b.radius))) {
                continue;
            }
            // which way out of the prairie: the rough land must begin within 2 to 4 km and carry mountains
            for k in 0..8 {
                let yaw = k as f64 * 45.0;
                let (e, n) = (yaw.to_radians().sin(), yaw.to_radians().cos());
                let (r1, s1) = rug(step(d, e * 4000.0, n * 4000.0, b.radius));
                let (r2, s2) = rug(step(d, e * 8000.0, n * 8000.0, b.radius));
                let (_, sn) = rug(step(d, e * 1500.0, n * 1500.0, b.radius));
                if s1.h > 45.0 && s2.h > 45.0 && sn.h > 45.0 && dry(step(d, e * 4000.0, n * 4000.0, b.radius)) && dry(step(d, e * 2500.0, n * 2500.0, b.radius)) {
                    let score = r1.min(1.2) * 2.0 + r2.min(1.5) - r0 * 2.0 + (s1.mtn_r.min(700.0) + s2.mtn_r.min(700.0)) / 1400.0;
                    if score > best.0 {
                        best = (score, d, yaw);
                    }
                }
            }
        }
        let (lat, lon) = latlon_from_dir(best.1);
        println!("border site: lat {lat:.3} lon {lon:.3}, look towards yaw {} (score {:.0})", best.2, best.0);
        write("border", 7, &system(7, Some(shape), Some("all"), Some([lat, lon])));
        write("border_plain", 7, &system(7, None, Some("all"), Some([lat, lon])));
    }
}

#[cfg(test)]
mod steep_probe {
    use super::*;
    use crate::procgen;
    /// `cargo test --release steepest_capped_points -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn steepest_capped_points() {
        let (t, bi) = procgen::preset("earthlike", 320_000.0).unwrap();
        let r = ShapeRules::try_from(serde_json::json!({"max_slope": 20})).unwrap();
        let b = BodyData::compile_shaped("t", 320_000.0, 1337, &t, &bi, Some(&r)).unwrap().finish_shape();
        let sh = b.shape.as_ref().unwrap();
        println!("kappa {}", sh.kappa);
        let mut v: Vec<(f32, DVec3)> = land_sample(&b, 6000, 99).iter().map(|d| (slope_tan(&b, *d).atan().to_degrees(), *d)).collect();
        v.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (deg, d) in v.iter().take(8) {
            let (p, up) = (WPos::from_d(*d * b.radius), d.as_vec3());
            let mut reg = [0.0f32; procgen::MAX_LAYERS];
            let (s, _) = b.height_layers_reg(p, up, u32::MAX, Some(&mut reg));
            let q = sh.field_q(sh.field_cf(&b, p, up, s.land()));
            let sc = (q.tcap / (sh.kappa * q.rel * (q.mtn * s.pm + q.rug * s.pr)).max(0.000001)).min(1.0);
            println!("{deg:.1} deg: h {:.0} mtn {:.0} rug {:.1} pm {:.3} pr {:.3} sc {sc:.4} alpine {:.2} crag {:.2} river {:.2}", b.height_dir(*d, crate::procgen::Stamps::none()), s.mtn_r, s.rug_r, s.pm, s.pr, reg[9], reg[10], reg[8]);
        }
    }
}
