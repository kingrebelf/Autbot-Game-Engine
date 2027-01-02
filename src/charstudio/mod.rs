//! Autbot Character Studio: rigged, animatable people made from a profile, shaped from the CC0 MakeHuman base mesh.
//!
//! [`human`] does the work (body, face, skin, hair, clothes, skeleton, weights, blend shapes, clips, glb).
//! This module is the engine side: a cache of generated `.glb` files keyed by the profile's hash
//! (`characters/cache/<hash>.glb`), a registry of named characters (`character:<name>` for
//! `set_player_character`), the pool population residents draw from, and the tools.
//! Guide: docs/CHARACTER_STUDIO.md.

pub mod human;
#[cfg(test)]
mod hems;
#[cfg(test)]
mod tests;

use crate::engine::Engine;
use crate::scene::Entity;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Where generated characters are kept (one file per profile hash).
pub const CACHE_DIR: &str = "characters/cache";

/// A generated (or cached) character file.
#[derive(Clone, Debug)]
pub struct Made {
    pub name: String,
    pub path: String,
    pub hash: u64,
    /// the profile as given (what `edit_character` changes)
    pub input: Value,
    pub resolved: Value,
    /// generation numbers, when it was made now (None: taken from the cache)
    pub stats: Option<human::Stats>,
    pub ms: f32,
}

impl Made {
    pub fn to_json(&self) -> Value {
        let mut v = json!({
            "name": self.name,
            "path": self.path,
            "model": format!("character:{}", self.name),
            "hash": format!("{:016x}", self.hash),
            "cached": self.stats.is_none(),
            "ms": (self.ms * 10.0).round() / 10.0,
            "profile": self.resolved,
        });
        if let Some(s) = &self.stats {
            v["stats"] = json!({
                "ms_total": (s.ms_total * 10.0).round() / 10.0,
                "vertices": s.vertices,
                "triangles": s.triangles,
                "body_vertices": s.body_vertices,
                "textures": s.textures,
                "ms_steps": s.stages.iter().map(|(k, v)| (k.to_string(), json!((v * 10.0).round() / 10.0))).collect::<Map<String, Value>>(),
            });
        }
        v
    }
}

/// Named characters made this session: name -> (input profile, file).
fn registry() -> &'static Mutex<BTreeMap<String, (Value, String)>> {
    static R: OnceLock<Mutex<BTreeMap<String, (Value, String)>>> = OnceLock::new();
    R.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// The cache file of a resolved profile.
pub fn cache_path(r: &human::profile::Resolved) -> String {
    format!("{CACHE_DIR}/{:016x}.glb", r.hash())
}

/// Resolve a profile and make sure its `.glb` exists (made now, or found in the cache). `out` also copies it there.
pub fn make(input: &Value, out: Option<&str>) -> Result<Made, String> {
    let made = build(input, out)?;
    register(&made);
    Ok(made)
}

fn register(made: &Made) {
    registry().lock().unwrap_or_else(|e| e.into_inner()).insert(made.name.clone(), (made.input.clone(), made.path.clone()));
}

fn key(name: &str) -> String {
    name.trim().to_lowercase().replace(' ', "_")
}

fn build(input: &Value, out: Option<&str>) -> Result<Made, String> {
    let t0 = std::time::Instant::now();
    let r = human::profile::resolve(input)?;
    let path = cache_path(&r);
    let mut stats = None;
    if !std::path::Path::new(&path).exists() {
        let c = human::generate(&r);
        let bytes = human::glb::write(&c);
        // (written aside, then moved: a reader never sees half a file. Two threads may make the same person at once:
        // each has its own file aside, and whoever comes second leaves the first one's, which is the same)
        let there = || std::path::Path::new(&path).exists();
        if !there() {
            crate::robust::write_atomic(std::path::Path::new(&path), &bytes).or_else(|e| if there() { Ok(()) } else { Err(e) })?;
        }
        stats = Some(c.stats);
    }
    if let Some(o) = out {
        crate::agent::check_path(o, Some(&["glb"]))?;
        if let Some(dir) = std::path::Path::new(o).parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        }
        // (the cached file carries no clips, the engine has them; a copy for elsewhere takes a core set along)
        human::clips::export(&path, o)?;
    }
    let name = if r.name.is_empty() { format!("character_{}", r.seed) } else { key(&r.name) };
    Ok(Made { name, path, hash: r.hash(), input: input.clone(), resolved: r.to_json(), stats, ms: t0.elapsed().as_secs_f32() * 1000.0 })
}

/// `character:<name>` as a model path: a character made this session, or a preset (made now if needed).
/// Anything else is returned as it is.
pub fn model_path(m: &str) -> Result<String, String> {
    let Some(name) = m.strip_prefix("character:") else { return Ok(m.to_string()) };
    let key = key(name);
    if let Some((_, path)) = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&key)
        && std::path::Path::new(path).exists()
    {
        return Ok(path.clone());
    }
    let input = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&key).map(|x| x.0.clone());
    let input = match input {
        Some(i) => i,
        None if human::profile::presets().iter().any(|p| p.0 == key) => json!({"preset": key}),
        None => {
            let known: Vec<String> = registry().lock().unwrap_or_else(|e| e.into_inner()).keys().cloned().chain(human::profile::presets().iter().map(|p| p.0.to_string())).collect();
            return Err(format!("no character '{name}': make it with create_character first, or use a preset ({})", known.join(", ")));
        }
    };
    Ok(make(&input, None)?.path)
}

/// How many different resident bodies there are at a time at most: about 4 MB each of vertices, clips and textures, so the
/// crowd's models stay under 200 MB however many people live in the city.
pub const RESIDENT_MODELS: usize = 48;

/// What decides how a resident looks from across the street: two people with the same look share a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Look {
    pub female: bool,
    /// 0 child, 1 young, 2 middle-aged, 3 old
    pub band: u8,
    /// 0..5, light to dark
    pub tone: u8,
    /// index into OUTFITS
    pub outfit: u8,
    pub variant: u8,
    /// the time and part of the world whose clothes they wear (a year out of ERAS and an index into
    /// `human::outfit::REGIONS`; 0: today, anywhere)
    pub era: i16,
    pub region: u8,
    /// a cloak, shawl or coat over it
    pub wrapped: bool,
}

/// The times that residents' clothes tell apart: (until this year, the year their clothes are drawn for).
const ERAS: [(i32, i16); 10] = [(-3000, -8000), (500, 100), (1500, 1300), (1660, 1580), (1795, 1760), (1830, 1815), (1900, 1870), (1915, 1905), (1938, 1926), (DRESS_AS_TODAY, 1950)];

/// Clothes by what people do: (name, garments as (kind, colour, pattern)). The first ones are everyday clothes.
type Outfit = (&'static str, &'static [(&'static str, [f32; 3], &'static str)]);
const OUTFITS: &[Outfit] = &[
    ("casual", &[]),
    ("smart", &[("shirt", [0.72, 0.74, 0.78], "plain"), ("suit", [0.05, 0.06, 0.09], "plain"), ("trousers", [0.05, 0.055, 0.075], "plain"), ("shoes", [0.02, 0.015, 0.012], "plain")]),
    ("office", &[("shirt", [0.45, 0.58, 0.75], "stripes"), ("trousers", [0.09, 0.09, 0.10], "plain"), ("shoes", [0.06, 0.03, 0.015], "plain")]),
    ("police", &[("shirt", [0.02, 0.035, 0.09], "plain"), ("trousers", [0.012, 0.015, 0.03], "plain"), ("boots", [0.01, 0.01, 0.01], "plain"), ("hat", [0.012, 0.018, 0.045], "plain")]),
    ("nurse", &[("tshirt", [0.10, 0.38, 0.45], "plain"), ("trousers", [0.09, 0.34, 0.41], "plain"), ("shoes", [0.75, 0.75, 0.73], "plain")]),
    ("builder", &[("tshirt", [0.10, 0.11, 0.13], "plain"), ("jacket", [0.85, 0.30, 0.02], "plain"), ("jeans", [0.07, 0.11, 0.2], "denim"), ("boots", [0.16, 0.09, 0.04], "plain"), ("hat", [0.85, 0.62, 0.03], "plain")]),
    ("kitchen", &[("shirt", [0.78, 0.78, 0.76], "plain"), ("trousers", [0.03, 0.03, 0.03], "check"), ("shoes", [0.02, 0.02, 0.02], "plain")]),
    ("shop", &[("tshirt", [0.05, 0.28, 0.13], "plain"), ("trousers", [0.11, 0.09, 0.07], "plain"), ("shoes", [0.03, 0.03, 0.03], "plain")]),
    ("farm", &[("shirt", [0.42, 0.10, 0.07], "check"), ("jeans", [0.09, 0.14, 0.24], "denim"), ("boots", [0.10, 0.06, 0.03], "plain"), ("hat", [0.50, 0.38, 0.18], "plain")]),
    ("overalls", &[("shirt", [0.07, 0.13, 0.26], "plain"), ("trousers", [0.06, 0.11, 0.22], "plain"), ("boots", [0.03, 0.025, 0.02], "plain")]),
    ("winter", &[("shirt", [0.30, 0.09, 0.08], "knit"), ("coat", [0.07, 0.065, 0.06], "plain"), ("jeans", [0.05, 0.08, 0.15], "denim"), ("boots", [0.06, 0.04, 0.025], "plain")]),
    ("fire", &[("tshirt", [0.02, 0.025, 0.05], "plain"), ("jacket", [0.32, 0.25, 0.10], "plain"), ("trousers", [0.30, 0.24, 0.10], "plain"), ("boots", [0.012, 0.012, 0.012], "plain")]),
];
/// From when people wear what they buy ready-made, and from when they dress as today.
const READY_MADE: i32 = 1900;
const DRESS_AS_TODAY: i32 = 1960;

/// How bad a stand-in somebody else's uniform is: worse than any number of doubles.
const UNIFORM: u32 = 10_000;

fn outfit(occupation: &str, wealth: &str, age: f32, working: bool, cold: bool, roll: f32) -> usize {
    let by = |n: &str| OUTFITS.iter().position(|o| o.0 == n).unwrap_or(0);
    if working {
        let u = match occupation {
            "police officer" | "security guard" | "guard" | "dispatcher" => "police",
            "nurse" | "doctor" | "orderly" => "nurse",
            "builder" | "foreman" => "builder",
            "cook" | "waiter" | "bartender" | "baker" => "kitchen",
            "shop assistant" | "cashier" | "attendant" => "shop",
            "farmer" | "farmhand" | "groundskeeper" => "farm",
            "mechanic" | "factory worker" | "warehouse worker" | "transport worker" | "airport worker" | "driver" | "janitor" | "caretaker" | "worker" => "overalls",
            "firefighter" => "fire",
            "manager" | "accountant" | "priest" | "pilot" => "smart",
            "office worker" | "clerk" | "administrator" | "receptionist" | "teacher" | "coach" => "office",
            _ => "",
        };
        if !u.is_empty() {
            return by(u);
        }
    }
    if age < 13.0 {
        return 0;
    }
    if cold && roll < 0.7 {
        by("winter")
    } else if matches!(wealth, "affluent" | "elite") && roll < 0.6 {
        by("smart")
    } else {
        0
    }
}

/// Clothes people choose themselves (in colours of their own), not a uniform.
fn own_clothes(outfit: u8) -> bool {
    matches!(OUTFITS[outfit as usize].0, "casual" | "smart" | "office" | "winter")
}

/// Colours of what people wear to an office or in winter: (garment slot, colour, pattern) by a number of the look, so
/// a pavement at half past eight is not a parade.
fn own_colour(garment: &str, n: usize) -> Option<([f32; 3], &'static str)> {
    const SHIRTS: [([f32; 3], &str); 7] = [
        ([0.45, 0.58, 0.75], "stripes"),
        ([0.78, 0.78, 0.76], "plain"),
        ([0.62, 0.42, 0.44], "plain"),
        ([0.50, 0.52, 0.55], "check"),
        ([0.42, 0.52, 0.42], "plain"),
        ([0.26, 0.05, 0.08], "knit"),
        ([0.10, 0.14, 0.24], "plain"),
    ];
    const LEGS: [([f32; 3], &str); 5] = [([0.09, 0.09, 0.10], "plain"), ([0.035, 0.045, 0.09], "plain"), ([0.33, 0.26, 0.17], "plain"), ([0.10, 0.065, 0.045], "plain"), ([0.16, 0.16, 0.17], "check")];
    const SUITS: [([f32; 3], &str); 5] = [([0.05, 0.06, 0.09], "plain"), ([0.10, 0.10, 0.11], "plain"), ([0.02, 0.02, 0.022], "plain"), ([0.12, 0.075, 0.045], "plain"), ([0.17, 0.18, 0.20], "plain")];
    const COATS: [([f32; 3], &str); 6] = [([0.07, 0.065, 0.06], "plain"), ([0.30, 0.21, 0.12], "plain"), ([0.04, 0.055, 0.11], "plain"), ([0.22, 0.03, 0.035], "plain"), ([0.15, 0.16, 0.17], "plain"), ([0.08, 0.12, 0.07], "plain")];
    let of = |l: &[([f32; 3], &'static str)], k: usize| Some(l[k % l.len()]);
    match garment {
        "shirt" => of(&SHIRTS, n),
        "trousers" | "skirt" => of(&LEGS, n / 2 + n % 3),
        "suit" => of(&SUITS, n),
        "coat" => of(&COATS, n),
        _ => None,
    }
}

/// A person's own dyes for `data.dye` (entity.wgsl `redye`): other colours of clothes and hair on a body that several
/// wear. `own`: their clothes are their own, not a uniform. `old`: from before bought dyes.
pub fn dye(id: u32, own: bool, old: bool) -> u32 {
    let h = id.wrapping_mul(0x85eb_ca6b) >> 14;
    (h << 2) | if !own { 1 } else if old { 3 } else { 2 }
}

/// Whether someone puts these work clothes on at home. The rest change at work: a street at half past eight is
/// not full of guards and cooks.
pub fn commutes_in(occupation: &str) -> bool {
    !matches!(occupation, "security guard" | "dispatcher" | "nurse" | "doctor" | "orderly" | "cook" | "waiter" | "bartender" | "baker" | "shop assistant" | "cashier" | "attendant")
}

/// The look of a resident. `working`: dressed for their job (on shift or on the way there or back).
#[allow(clippy::too_many_arguments)]
pub fn resident_look(female: bool, age: f32, skin: f32, id: u32, occupation: &str, wealth: &str, working: bool, cold: bool) -> Look {
    let h = id.wrapping_mul(0x9e37_79b1) >> 8;
    let outfit = outfit(occupation, wealth, age, working, cold, (h & 0xff) as f32 / 256.0) as u8;
    Look {
        female,
        band: if age < 13.0 { 0 } else if age < 32.0 { 1 } else if age < 60.0 { 2 } else { 3 },
        tone: (skin.clamp(0.0, 0.999) * 6.0) as u8,
        outfit,
        era: 0,
        region: 0,
        wrapped: false,
        // people's own clothes come in more kinds than uniforms do
        variant: ((h >> 8) % if own_clothes(outfit) { 4 } else { 2 }) as u8,
    }
}

/// A dozen people of today in their own clothes, of both sexes, every age and many skins: made while a world loads, so
/// that whoever walks before the camera when it is first seen has a body.
fn everyday() -> impl Iterator<Item = Look> {
    [(1, 1, 0), (2, 0, 1), (1, 3, 2), (2, 2, 3), (0, 1, 1), (3, 1, 0)].into_iter().flat_map(|(band, tone, variant)| [false, true].map(|female| Look { female, band, tone, outfit: 0, variant, era: 0, region: 0, wrapped: false }))
}

/// The height each age band's model is made at, metres (a resident's entity is scaled to their own height).
pub fn look_height(l: &Look) -> f32 {
    match (l.band, l.female) {
        (0, _) => 1.34,
        (3, true) => 1.60,
        (3, false) => 1.72,
        (_, true) => 1.65,
        (_, false) => 1.77,
    }
}

/// The body of a look: its file, made now if need be (a second or so: not on the frame's thread), and its model.
pub fn body_of(l: &Look) -> Result<(String, crate::anim::Model), String> {
    body_in(l, "crowd")
}

/// The same in a level of detail of its own.
fn body_in(l: &Look, detail: &str) -> Result<(String, crate::anim::Model), String> {
    let mut p = l.profile();
    p["detail"] = json!(detail);
    let m = build(&p, None)?;
    let model = crate::anim::load(&m.path).map_err(|e| e.to_string())?;
    Ok((m.path, model))
}

impl Look {
    /// Dressed as they like, not for a job?
    pub fn own_clothes(&self) -> bool {
        own_clothes(self.outfit)
    }

    /// What the same person wears in another year, in a region of the architect's rules ("" or unknown: anywhere).
    pub fn in_year(mut self, year: i32, region: &str, cold: bool) -> Look {
        let Some(era) = ERAS.iter().find(|e| year < e.0) else { return self };
        // (uniforms and overalls are as old as ready-made clothes; what was one's own is drawn for the time)
        if year >= READY_MADE && !own_clothes(self.outfit) && !matches!(OUTFITS[self.outfit as usize].0, "shop" | "builder" | "nurse" | "fire") {
            return self;
        }
        let words = [("asia", "east_asia"), ("china", "east_asia"), ("japan", "east_asia"), ("middle_east", "middle_east"), ("arab", "middle_east"), ("africa", "africa"), ("america", "americas")];
        let key = if region.contains("south_asia") { "middle_east" } else { words.iter().find(|w| region.contains(w.0)).map_or("europe", |w| w.1) };
        Look { outfit: 0, era: era.1, region: human::outfit::REGIONS.iter().position(|r| *r == key).unwrap_or(0) as u8, wrapped: cold, ..self }
    }

    /// How badly `o` stands in for this look: a uniform only where there is nothing else (None: not at all; a child is no stand-in for a grown-up).
    pub fn distance(&self, o: &Look) -> Option<u32> {
        if (self.band == 0) != (o.band == 0) || self.female != o.female || (self.era, self.region) != (o.era, o.region) {
            return None;
        }
        // (a neighbouring age passes, the old do not stand in for the young: a manager of 24 had the face of 67)
        let age = [0, 4, 24, 40][self.band.abs_diff(o.band).min(3) as usize];
        Some(age + self.tone.abs_diff(o.tone) as u32 * 3 + if self.outfit != o.outfit { 8 + if !own_clothes(o.outfit) { UNIFORM } else if o.outfit != 0 && o.outfit != 10 { 6 } else { 0 } } else { 0 } + (self.wrapped != o.wrapped) as u32 * 6 + (self.variant != o.variant) as u32)
    }

    /// 0 thin, 0.5 average, 1 obese: next to nobody who shares a street with them is built the same.
    fn weight(&self) -> f32 {
        const BUILDS: [f32; 8] = [0.34, 0.62, 0.46, 0.82, 0.38, 0.56, 0.72, 0.50];
        if self.band == 0 {
            return [0.32, 0.44, 0.38, 0.58][self.variant as usize % 4];
        }
        let w = BUILDS[(self.variant as usize * 3 + self.tone as usize * 5 + self.band as usize + self.female as usize * 2 + self.outfit as usize) % 8];
        w - if self.band == 1 { 0.06 } else { 0.0 }
    }

    pub fn profile(&self) -> Value {
        let seed = 7000 + self.female as u64 * 10000 + self.band as u64 * 1000 + self.tone as u64 * 100 + self.outfit as u64 * 10 + self.variant as u64 * 7;
        let ages = [[8.0, 11.0], [21.0, 28.0], [38.0, 52.0], [67.0, 77.0]][self.band as usize];
        const TONES: [&str; 6] = ["fair", "light", "medium", "tan", "brown", "dark"];
        let mut p = json!({
            "seed": seed,
            "sex": if self.female { "female" } else { "male" },
            "age": ages[(self.variant % 2) as usize],
            "height": look_height(self),
            "weight": self.weight(),
            "skin": {"tone": TONES[self.tone.min(5) as usize]},
            "detail": "crowd",
        });
        // (one body is many people: drawn by the seed, thirteen of the twenty-four old men were bald, and so was
        // half a street)
        if !self.female && self.band >= 2 {
            let style = match (self.band, self.variant) {
                (3, 3) if self.tone % 2 == 1 => "bald",
                (_, v) => ["short", "buzz", "short", "short"][(v as usize + self.tone as usize) % 4],
            };
            p["hair"] = json!({"style": style});
        }
        if self.era != 0 {
            p["year"] = json!(self.era);
            p["region"] = json!(human::outfit::REGIONS[self.region as usize]);
            p["cold"] = json!(self.wrapped);
            return p;
        }
        let clothes = OUTFITS[self.outfit as usize].1;
        if !clothes.is_empty() {
            let n = self.variant as usize * 5 + self.band as usize * 3 + self.tone as usize * 2 + self.female as usize;
            let own = own_clothes(self.outfit);
            let suit = clothes.iter().any(|g| g.0 == "suit") && self.variant % 2 == 0;
            p["clothing"] = json!(clothes
                .iter()
                .map(|(g, c, pat)| {
                    // (a suit's trousers match its jacket; every other jacket is worn with trousers of another cloth)
                    let by = if suit && *g == "trousers" { "suit" } else { g };
                    let (c, pat) = if own { own_colour(by, n).unwrap_or((*c, *pat)) } else { (*c, *pat) };
                    let g = if self.female && self.variant == 1 && (self.tone + self.band) % 2 == 0 && *g == "trousers" && own { "skirt" } else { g };
                    // (knitting is a sweater's: a shirt of it had buttons and a collar in stitches, under a suit too)
                    let (g, pat) = match (g, pat) {
                        ("shirt", "knit") if clothes.iter().any(|x| x.0 == "suit") => ("shirt", "plain"),
                        ("shirt", "knit") => ("sweater", "plain"),
                        x => x,
                    };
                    json!({"garment": g, "color": c, "pattern": pat})
                })
                .collect::<Vec<_>>());
        }
        p
    }
}

/// A body file made or loaded away from the frame.
type Tailored = (Look, Result<Sewn, String>);

/// A body with all that the frame needs of it.
struct Sewn {
    path: String,
    model: std::sync::Arc<crate::anim::Model>,
    skin: crate::skin::Source,
    cloth: Option<std::sync::Arc<crate::cloth::sim::ClothModel>>,
}

/// The bodies of the residents near the player: made one after another on the character generator's threads (and
/// read back there, so the frame that first shows one only uploads it), never while a frame waits.
#[derive(Default)]
pub struct Wardrobe {
    ready: Vec<(Look, String)>,
    failed: Vec<Look>,
    jobs: Vec<(Look, std::sync::mpsc::Receiver<Tailored>)>,
    /// the full bodies of those right in front of the camera, by the file of the crowd's body they stand in for:
    /// the file, and when somebody last wore it
    close: std::collections::HashMap<String, (String, f64)>,
    close_failed: std::collections::HashSet<String>,
    close_job: Option<(String, std::sync::mpsc::Receiver<Tailored>)>,
    /// the last error, for population_info
    pub error: Option<String>,
}

/// How many bodies are made at a time, so a crowd is soon more than the same few people.
const TAILORS: usize = 3;
/// How many full bodies are kept (each about 10 MB on the graphics card and as much beside it).
const CLOSE_MODELS: usize = 16;

/// Make a body away from the frame, with all that the first frame to show it needs.
fn sew(l: Look, detail: &'static str) -> std::sync::mpsc::Receiver<Tailored> {
    let (tx, rx) = std::sync::mpsc::channel();
    human::pool().spawn(move || {
        let r = std::panic::catch_unwind(|| {
            let (path, model) = body_in(&l, detail)?;
            let cloth = crate::cloth::build(&path, &model, &Value::Null, &mut vec![]);
            Ok(Sewn { skin: model.gpu_source(), model: std::sync::Arc::new(model), cloth, path })
        })
        .unwrap_or_else(|_| Err("making a resident's body failed".into()));
        let _ = tx.send((l, r));
    });
    rx
}

/// Hand a finished body to the frame.
fn hang_up(m: Sewn, anims: &mut crate::anim::Anims) -> String {
    anims.cloth.models.entry(m.path.clone()).or_insert(m.cloth);
    anims.sources.insert(m.path.clone(), m.skin);
    anims.models.entry(m.path.clone()).or_insert(Ok(m.model));
    m.path
}

impl Wardrobe {
    pub fn len(&self) -> usize {
        self.ready.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }

    pub fn busy(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// Whether a model wears its own choice of clothes (so its colours may be changed).
    pub fn own_clothes(&self, path: &str) -> bool {
        self.ready.iter().any(|(l, p)| p == path && l.own_clothes())
    }

    /// Whether there are models still to come before the first few are worn by everybody.
    pub fn filling(&self) -> bool {
        self.busy() && self.ready.len() + self.failed.len() < RESIDENT_MODELS
    }

    /// The model that fits a look best among those ready: (path, is it exactly that look).
    pub fn fitting(&self, l: &Look) -> Option<(&str, bool)> {
        self.pick(l, &Default::default())
    }

    /// Like `fitting`, but rather a slightly different body than one that many already wear (`worn`: how many by
    /// path), so the people waiting for one bus are not the same man five times. The flag says that the exact
    /// look is there, whether or not it was the one taken.
    pub fn pick(&self, l: &Look, worn: &std::collections::HashMap<String, u32>) -> Option<(&str, bool)> {
        let score = |d: u32, p: &String| d + 3 * worn.get(p).copied().unwrap_or(0);
        let best = self.ready.iter().filter_map(|(o, p)| l.distance(o).map(|d| (score(d, p), p))).min_by_key(|x| x.0)?;
        Some((best.1.as_str(), self.ready.iter().any(|(o, _)| o == l)))
    }

    /// With every place taken and someone near without a body of their own: a body nobody wears makes room.
    /// Returns the file whose model can be dropped.
    pub fn make_room(&mut self, wanted: &[Look], worn: &std::collections::HashMap<String, u32>) -> Option<String> {
        if self.ready.len() + self.failed.len() < RESIDENT_MODELS || wanted.iter().all(|l| self.failed.contains(l) || self.ready.iter().any(|(o, _)| o == l)) {
            return None;
        }
        let k = self.ready.iter().position(|(o, p)| !worn.contains_key(p) && !wanted.contains(o))?;
        Some(self.ready.remove(k).1)
    }

    /// Collect a finished body, and start on the first of `wanted` (nearest first) that is not there yet.
    pub fn tick(&mut self, wanted: impl Iterator<Item = Look>, anims: &mut crate::anim::Anims) {
        for (look, rx) in std::mem::take(&mut self.jobs) {
            match rx.try_recv() {
                Ok((l, Ok(m))) => {
                    let path = hang_up(m, anims);
                    self.ready.push((l, path));
                }
                Ok((l, Err(e))) => {
                    self.error = Some(e);
                    self.failed.push(l);
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => self.jobs.push((look, rx)),
                Err(_) => self.failed.push(look),
            }
        }
        if self.jobs.len() >= TAILORS || self.ready.len() + self.failed.len() + self.jobs.len() >= RESIDENT_MODELS {
            return;
        }
        // someone with no stand-in at all comes before someone who only lacks the right clothes
        let mut next: Option<Look> = None;
        for l in wanted {
            if self.failed.contains(&l) || self.ready.iter().any(|(o, _)| *o == l) || self.jobs.iter().any(|(o, _)| *o == l) {
                continue;
            }
            if self.fitting(&l).is_none() {
                next = Some(l);
                break;
            }
            next = next.or(Some(l));
        }
        if let Some(l) = next {
            self.jobs.push((l, sew(l, "crowd")));
        }
    }

    /// Have the first bodies made before anybody is there to wear them.
    pub fn open(&mut self, anims: &mut crate::anim::Anims) {
        self.tick(everyday(), anims);
    }

    /// The full body that stands in for the crowd's body `path` close by, if it is made (`now`: engine seconds).
    pub fn close(&mut self, path: &str, now: f64) -> Option<&str> {
        let c = self.close.get_mut(path)?;
        c.1 = now;
        Some(&c.0)
    }

    /// Whether a full body that somebody close by waits for is still being made.
    pub fn sewing_close(&self) -> bool {
        self.close_job.is_some()
    }

    /// Collect a finished full body, and start on the first of `wanted` (crowd bodies, the nearest wearer first) that has
    /// none. Returns the file of one that nobody has worn for longest and that makes room.
    pub fn tick_close<'a>(&mut self, mut wanted: impl Iterator<Item = &'a str>, anims: &mut crate::anim::Anims, now: f64) -> Option<String> {
        if let Some((of, rx)) = self.close_job.take() {
            match rx.try_recv() {
                Ok((_, Ok(m))) => {
                    self.close.insert(of, (hang_up(m, anims), now));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.close_job = Some((of, rx));
                    return None;
                }
                Ok((_, Err(e))) => {
                    self.error = Some(e);
                    self.close_failed.insert(of);
                }
                Err(_) => {
                    self.close_failed.insert(of);
                }
            }
        }
        // (beside the crowd's own bodies, which take minutes in a new town: whoever is close by does not wait for all of them)
        if let Some((l, p)) = wanted.find(|p| !self.close.contains_key(*p) && !self.close_failed.contains(*p)).and_then(|p| self.ready.iter().find(|r| r.1 == p))
        {
            self.close_job = Some((p.clone(), sew(*l, "standard")));
        }
        if self.close.len() <= CLOSE_MODELS {
            return None;
        }
        let old = self.close.iter().filter(|(_, c)| c.1 < now - 5.0).min_by(|a, b| a.1.1.total_cmp(&b.1.1).then_with(|| a.0.cmp(b.0))).map(|(k, _)| k.clone())?;
        self.close.remove(&old).map(|c| c.0)
    }
}

fn input_of(p: &Value) -> Result<Value, String> {
    let mut o: Map<String, Value> = match p.get("profile") {
        Some(Value::Object(m)) => m.clone(),
        Some(Value::Null) | None => Map::new(),
        Some(_) => return Err("profile must be an object, e.g. {\"age\": 40, \"hair\": {\"style\": \"short\"}}".into()),
    };
    for k in ["preset", "seed", "name", "describe", "detail"] {
        if let Some(v) = p.get(k) {
            o.insert(k.into(), v.clone());
        }
    }
    if o.is_empty() {
        return Err("give a profile, a preset or a seed, e.g. {\"seed\": 7} or {\"preset\": \"ruth\"}".into());
    }
    Ok(Value::Object(o))
}

fn create(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let input = input_of(p)?;
    let made = make(&input, p.get("out").and_then(Value::as_str))?;
    let mut out = made.to_json();
    if let Some(s) = p.get("spawn") {
        let s = s.as_object().ok_or("spawn must be an object like {\"position\": [0, 0, 5]}")?;
        let mut pos = s.get("position").cloned().unwrap_or(json!([0.0, 0.0, 0.0]));
        let snap = s.get("snap_to_ground").and_then(Value::as_bool).unwrap_or(true);
        // (a street is drawn on a bed over the ground: shoes stand on it, not in it)
        if snap
            && !["body", "lat", "lon", "height"].iter().any(|k| s.contains_key(*k))
            && let Some(q) = pos.as_array().filter(|a| a.len() == 3).and_then(|a| Some([a[0].as_f64()?, a[1].as_f64()?, a[2].as_f64()?]))
        {
            let lift = e.road_lift(q[0], q[2], e.ground_on(e.frame_body, q[0], q[2]) as f64);
            pos = json!([q[0], q[1] + lift, q[2]]);
        }
        let yaw = s.get("yaw").and_then(Value::as_f64).unwrap_or(0.0);
        let anim = s.get("animation").and_then(Value::as_str).unwrap_or("idle");
        let mut sp = json!({
            "mesh": made.path,
            "name": made.resolved["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(&made.name),
            "position": pos,
            "rotation": [yaw, 0.0, 0.0],
            "snap_to_ground": snap,
            // (the model's own colours: an entity's colour multiplies its textures, and the default is 0.8)
            "color": [1.0, 1.0, 1.0],
            "animation": anim,
            "tags": ["character", format!("character:{}", made.name)],
            "data": {"character": made.name, "character_profile": made.input},
        });
        for k in ["body", "lat", "lon", "height"] {
            if let Some(v) = s.get(k) {
                sp[k] = v.clone();
            }
        }
        let r = crate::tools::call(e, "spawn_entity", &sp).map_err(|er| er.message)?;
        out["entity"] = r.get("id").cloned().unwrap_or(r);
    }
    Ok(out)
}

/// The input profile and name behind an entity or a name.
fn find(e: &mut Engine, p: &Value) -> Result<(Option<u64>, String, Value), String> {
    if let Some(id) = p.get("id").and_then(Value::as_u64) {
        let ent = crate::tools::call(e, "get_entity", &json!({"id": id})).map_err(|er| er.message)?;
        let d = &ent["data"];
        let prof = d.get("character_profile").cloned().ok_or(format!("entity {id} is not a generated character (no data.character_profile)"))?;
        return Ok((Some(id), d["character"].as_str().unwrap_or("").to_string(), prof));
    }
    let name = key(p.get("name").and_then(Value::as_str).ok_or("give id (an entity) or name (a character)")?);
    if let Some((input, _)) = registry().lock().unwrap_or_else(|e| e.into_inner()).get(&name) {
        return Ok((None, name, input.clone()));
    }
    // After a restart the session registry is empty, but scenes keep the input on each copy.
    if let Some(input) = find_copy(e, |ent| {
        (ent.data["character"] == name).then(|| ent.data.get("character_profile").cloned()).flatten()
    })? {
        return Ok((None, name, input));
    }
    if human::profile::presets().iter().any(|x| x.0 == name) {
        return Ok((None, name.clone(), json!({"preset": name})));
    }
    Err(format!("no character named '{name}'"))
}

// Visit stored cells one at a time. Never bring a distant character back into the live scene to edit it.
fn find_copy<T>(e: &Engine, mut visit: impl FnMut(&Entity) -> Option<T>) -> Result<Option<T>, String> {
    if let Some(v) = e.scripts.ctx.borrow().entities.iter().find_map(&mut visit) {
        return Ok(Some(v));
    }
    for (&cell, state) in &e.world.store.cells {
        if !state.live && state.count > 0
            && let Some(v) = e.world.store.read(cell)?.iter().find_map(&mut visit) {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

fn linked(ent: &Entity, name: &str, old: &str) -> bool {
    if let Some(k) = ent.data["character"].as_str() {
        return k == name && ent.data.get("character_profile").is_some();
    }
    // A caller can also spawn the returned cache path directly.
    ent.mesh == old && (ent.data.is_null() || ent.data.is_object()) && !ent.tags.iter().any(|t| t == crate::character::BODY_TAG)
}

fn replace_body(ent: &mut Entity, name: &str, made: &Made) {
    ent.mesh.clone_from(&made.path);
    ent.data["character"] = json!(made.name);
    ent.data["character_profile"] = made.input.clone();
    if name != made.name {
        let tag = format!("character:{name}");
        for t in &mut ent.tags {
            if *t == tag {
                *t = format!("character:{}", made.name);
            }
        }
    }
}

fn edit(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (id, name, input) = find(e, p)?;
    let changes = p.get("changes").and_then(Value::as_object).ok_or("changes must be an object of profile fields, e.g. {\"age\": 60, \"hair\": {\"color\": \"grey\"}}")?;
    let mut o = input.as_object().cloned().unwrap_or_default();
    human::profile::merge(&mut o, changes);
    let old = cache_path(&human::profile::resolve(&input)?);
    let made = build(&Value::Object(o), None)?;
    let mut out = made.to_json();
    let mut ids = std::collections::HashSet::new();
    if let Some(id) = id {
        ids.insert(id as u32);
        out["entity"] = json!(id);
    } else {
        find_copy::<()>(e, |ent| {
            if linked(ent, &name, &old) {
                ids.insert(ent.id);
            }
            None
        })?;
    }
    if !ids.is_empty() {
        e.check_mesh(&made.path)?;
        crate::world::edit_stored(e, &ids, |ent| {
            replace_body(ent, &name, &made);
            Ok(true)
        })?;
        for ent in &mut e.scripts.ctx.borrow_mut().entities {
            if ids.contains(&ent.id) {
                replace_body(ent, &name, &made);
            }
        }
    }
    out["updated"] = json!(ids.len());
    if id.is_none() {
        if old == e.character.cfg.model && old != made.path {
            crate::tools::call(e, "set_player_character", &json!({"model": made.path})).map_err(|er| er.message)?;
            out["player"] = json!(true);
        }
        register(&made);
    }
    Ok(out)
}

fn profile_tool(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let (id, name, input) = find(e, p)?;
    let r = human::profile::resolve(&input)?;
    Ok(json!({"id": id, "name": name, "input": input, "profile": r.to_json(), "path": cache_path(&r), "hash": format!("{:016x}", r.hash())}))
}

pub const DETAIL_CHANNELS: [&str; 4] = ["dirt", "sweat", "blood", "injury"];

/// Four six-bit weights fit exactly in the unused float of Ent.shade (entity.wgsl).
pub fn pack_detail(detail: &Value) -> f32 {
    let mut bits = 0u32;
    for (i, k) in DETAIL_CHANNELS.iter().enumerate() {
        let amount = detail[k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0);
        bits |= ((amount * 63.0).round() as u32) << (i * 6);
    }
    bits as f32
}

fn patch_detail(data: &mut Value, p: &Value) -> Result<(), String> {
    if !(data.is_object() || data.is_null()) || !(data["character_detail"].is_object() || data["character_detail"].is_null()) {
        return Err("data and data.character_detail must be objects".into());
    }
    for k in DETAIL_CHANNELS {
        if let Some(v) = p.get(k) {
            data["character_detail"][k] = v.clone();
        }
    }
    Ok(())
}

fn set_detail(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = &p["id"];
    let entity = crate::tools::call(e, "get_entity", &json!({"id": id})).map_err(|er| er.message)?;
    let mut data = entity["data"].clone();
    patch_detail(&mut data, p)?;
    if data != entity["data"] {
        crate::tools::call(e, "update_entity", &json!({"id": id, "data": data})).map_err(|er| er.message)?;
    }
    let mut out = json!({"id": id});
    for k in DETAIL_CHANNELS {
        out[k] = json!(data["character_detail"][k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0));
    }
    Ok(out)
}

fn presets_tool(_e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let list: Vec<Value> = human::profile::presets().into_iter().map(|(n, d, v)| json!({"name": n, "description": d, "profile": v})).collect();
    Ok(json!({
        "presets": list,
        "sliders": {
            "body": human::profile::BODY,
            "face": human::profile::FACE,
        },
        "hair_styles": human::profile::HAIR_STYLES,
        "facial_hair": human::profile::FACIAL_HAIR,
        "garments": human::profile::GARMENTS,
        "patterns": human::profile::PATTERNS,
        "fabrics": human::profile::FABRICS,
        "periods": human::outfit::PERIODS.iter().map(|p| json!({"name": p.0, "year": p.1})).collect::<Vec<_>>(),
        "regions": human::outfit::REGIONS,
        "skin_tones": human::profile::TONES.iter().map(|t| t.0).collect::<Vec<_>>(),
        "colors": human::profile::COLORS.iter().map(|c| c.0).collect::<Vec<_>>(),
        "details": human::profile::DETAILS,
        "blend_shapes": human::face::morph_names(),
    }))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{int, num, obj, string, Tool};
    vec![
        Tool::new("create_character", "character", "Make a rigged, animated person from a profile (Character Studio): body, face with eyes, teeth and 28 blend shapes (blinks, brows, smile, frown, jaw, 14 visemes), skin, hair, facial hair and clothes, on a UE-style humanoid skeleton. In the engine it has the whole library of about ninety human motions, fitted to its body, age and build (docs/CHARACTER_STUDIO.md, Animation); a copy written with out carries a core set of 26 for other programs. Written as a .glb (cached by the profile's hash in characters/cache/). Anything the profile leaves out is drawn from its seed. Use the result's model (character:<name>) with set_player_character, its path as a mesh, or pass spawn to place it. Profile fields: docs/CHARACTER_STUDIO.md and character_presets.")
            .param(obj("profile", "The person: {name, seed, describe, sex, age, height, weight, muscle, posture, body: {sliders}, face: {sliders}, skin: {tone, melanin, redness, freckles, weathering}, eyes: {color}, hair: {style, color}, facial_hair, clothing: [{garment, color, pattern, fabric}], year (what people of that time wear), region, cold (something warm over it), detail}. All optional."))
            .param(string("preset", "Start from a preset (character_presets), e.g. ruth, marcus; profile fields go over it."))
            .param(int("seed", "Seed for everything the profile leaves out (same seed, same person).").min(0.0))
            .param(string("name", "Name (also the registry key for character:<name>)."))
            .param(string("describe", "The person in words, e.g. \"a tall weathered old man with a grey beard in a jacket\"."))
            .param(string("detail", "crowd (about 9k vertices), standard (default, about 20k) or hero (about 50k).").choices(&["crowd", "standard", "hero"]))
            .param(string("out", "Also copy the .glb to this path."))
            .param(obj("spawn", "Place it in the world: {position: [x, y, z], yaw?, animation? (idle, walk, run; default idle), snap_to_ground? (default true), body?, lat?, lon?}."))
            .returns("{name, model, path, hash, cached, ms, profile, stats?, entity?}")
            .run(create),
        Tool::new("character_presets", "character", "The Character Studio presets (example people such as Ruth, 72, warm and weathered) with their profiles, and every choice a profile can make: body and face sliders, hair styles, facial hair, garments, patterns, skin tones, colours, detail levels and the blend shape names.")
            .returns("{presets: [{name, description, profile}], sliders, hair_styles, facial_hair, garments, patterns, fabrics, periods, regions, skin_tones, colors, details, blend_shapes}")
            .run(presets_tool),
        Tool::new("edit_character", "character", "Change a generated character: changes are merged into its profile (objects key by key) and it is made again. An id changes one entity. A name updates all linked copies (including unloaded ones) and the player if wearing it. Copies keep their position and animation.")
            .param(int("id", "A character entity (made with create_character spawn).").min(0.0))
            .param(string("name", "A character's name (or a preset)."))
            .param(obj("changes", "Profile fields to change, e.g. {\"age\": 70, \"hair\": {\"color\": \"grey\"}, \"face\": {\"jaw_width\": 0.5}}.").req())
            .returns("{name, model, path, hash, cached, ms, profile, updated, entity?, player?}")
            .run(edit),
        Tool::new("set_character_detail", "character", "Change one entity's skin without regenerating the model. Omitted channels keep their values. Pass id alone to read all four. Saved in data.character_detail.")
            .param(int("id", "Entity with a skin material.").range(0.0, u32::MAX as f64).req())
            .param(num("dirt", "Rough patches of grime.").range(0.0, 1.0))
            .param(num("sweat", "Damp sheen and beads.").range(0.0, 1.0))
            .param(num("blood", "Fresh blood spatters.").range(0.0, 1.0))
            .param(num("injury", "Bruising and abrasions.").range(0.0, 1.0))
            .returns("{id, dirt, sweat, blood, injury}")
            .run(set_detail),
        Tool::new("character_profile", "character", "The profile of a generated character: the input as given, and every value resolved (seeded choices filled in).")
            .param(int("id", "A character entity.").min(0.0))
            .param(string("name", "A character's name (or a preset)."))
            .returns("{id, name, input, profile, path, hash}")
            .run(profile_tool),
    ]
}
