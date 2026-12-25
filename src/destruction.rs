//! Destructible world, phase 1: trees you can chop, fell and clear.
//!
//! A game picks a destruction profile (static, light, survival, sandbox, warfare, arcade)
//! and may override any of its fields. Damage is energy in joules; a tree breaks when the
//! energy put into its cut reaches the energy it takes to cut through its trunk (cut area x
//! the toughness of wood x the species' hardness x the profile's `effort`).
//!
//! The forest is regenerated from the seed whenever a tile streams in, so what was cut is
//! kept as a change record per tree (body, tile, position in the tile). `Forest` applies
//! the records to every tile it generates: a felled tree comes back as a stump (and logs),
//! a cleared one as nothing. Records are saved with scenes.
//!
//! A felled tree falls as a hinged rod about its stump (angular acceleration 3 g sin(theta)
//! / 2 L), bounces once, and lies whole for a while in a loose vegetation slot of its own
//! (its own transform, so the photoreal tree renderer draws it at any angle). Then it is
//! cut into logs, which become part of the tile's record.

use crate::engine::Engine;
use crate::forest::{qpos, InstEdit, Instance, TileKey, LOOSE_SLOTS};
use crate::treegen::{Form, ARCH_LOG, ARCH_STUMP};
use glam::{DMat3, DVec3, Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

// ------------------------------------------------------------------ profiles

pub const PROFILES: &[&str] = &["static", "light", "survival", "sandbox", "warfare", "arcade"];
pub const CAUSES: &[&str] = &["tool", "melee", "projectile", "blast", "vehicle", "fire", "script"];

/// What a game lets break, and how. `set_destruction` picks a profile and overrides fields.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DestructionCfg {
    pub profile: String,
    /// trees can be damaged and felled
    pub trees: bool,
    /// objects can be broken: crates, windows, fences, lamp posts, signs (src/breakables)
    pub props: bool,
    /// buildings and their parts can be broken, and come down when what held them up is gone
    pub buildings: bool,
    /// what may break things
    pub causes: Vec<String>,
    /// multiplier on the real energy it takes to cut through a trunk: 1 = realistic, 0 = one hit
    pub effort: f32,
    /// multiplier on the real energy it takes to break an object, and a part of a building
    pub prop_effort: f32,
    pub building_effort: f32,
    /// most pieces of broken things lying about at once; the oldest sink away past it (0 = only dust)
    pub debris_max: u32,
    /// how the effort grows with trunk size: 2 = with the cut area (realistic), 1 = with the
    /// diameter, 0.5 = gently (big trees still take longer, but not ten times longer)
    pub size_exponent: f32,
    /// joules one swing of the player's axe puts into a cut
    pub swing_energy: f32,
    /// metres the player can reach with a swing
    pub swing_reach: f32,
    /// seconds a felled tree lies whole before it is cut into logs (0 = until its slot is needed), and pieces of
    /// broken things lie about (0 = until there are too many)
    pub debris_seconds: f32,
    /// a felled tree leaves logs (otherwise it is gone once it has lain its time)
    pub logs: bool,
    /// game days until stumps and logs rot away (0 = never)
    pub stump_days: f32,
    /// game days until a felled tree has grown back (0 = never)
    pub regrow_days: f32,
}

impl Default for DestructionCfg {
    fn default() -> Self {
        profile("light").unwrap()
    }
}

pub fn profile_about(name: &str) -> &'static str {
    match name {
        "static" => "nothing breaks (exploration, flight, walking games)",
        "light" => "trees can be chopped and felled with some effort; stumps and logs rot away after a day; nothing grows back; crates, windows, fences and lamp posts break a little easier than real ones, buildings as they would (RPG, adventure). The default.",
        "survival" => "every tree can be chopped; logs stay as resources, stumps stay, trees grow back after a week of game days (survival, crafting, colony)",
        "sandbox" => "realistic effort: cutting through a trunk takes the energy real wood needs; everything stays (physics sandbox, simulation)",
        "warfare" => "blasts and projectiles fell trees and breach walls, buildings come down, debris clears after five minutes (shooters, tanks, artillery)",
        "arcade" => "one hit fells a tree or smashes a crate; debris goes quickly and trees grow back within a day (casual, kids)",
        _ => "",
    }
}

pub fn profile(name: &str) -> Option<DestructionCfg> {
    let all = || CAUSES.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let some = |c: &[&str]| c.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let base = DestructionCfg {
        profile: name.into(),
        trees: true,
        props: true,
        buildings: true,
        causes: all(),
        effort: 1.0,
        prop_effort: 1.0,
        building_effort: 1.0,
        debris_max: 300,
        size_exponent: 2.0,
        swing_energy: 120.0,
        swing_reach: 2.6,
        debris_seconds: 60.0,
        logs: true,
        stump_days: 0.0,
        regrow_days: 0.0,
    };
    Some(match name {
        "static" => DestructionCfg { trees: false, props: false, buildings: false, causes: vec![], debris_max: 0, ..base },
        "light" => DestructionCfg { causes: some(&["tool", "melee", "blast", "vehicle", "script"]), effort: 0.035, prop_effort: 0.6, debris_max: 150, size_exponent: 0.5, debris_seconds: 45.0, stump_days: 1.0, ..base },
        "survival" => DestructionCfg { effort: 0.06, prop_effort: 0.8, debris_max: 200, size_exponent: 1.0, debris_seconds: 120.0, regrow_days: 7.0, ..base },
        "sandbox" => DestructionCfg { effort: 1.0, debris_max: 400, debris_seconds: 600.0, ..base },
        "warfare" => DestructionCfg { effort: 0.5, prop_effort: 0.8, building_effort: 0.7, debris_max: 500, debris_seconds: 300.0, stump_days: 0.0, ..base },
        "arcade" => DestructionCfg { effort: 0.0, prop_effort: 0.0, building_effort: 0.25, debris_max: 80, debris_seconds: 5.0, logs: false, stump_days: 0.05, regrow_days: 1.0, ..base },
        _ => return None,
    })
}

// ------------------------------------------------------------------ wood

/// Energy per square metre of cut section that it takes to chop through softwood across the
/// grain with an axe, J/m^2. Calibrated on felling times: a practised axeman needs about a
/// hundred 120 J swings for a 30 cm pine, and the felling notch and back cut together cut
/// through about `CUT_FRACTION` of the section (the rest is the hinge that breaks).
pub const WOOD_TOUGHNESS: f64 = 250_000.0;
pub const CUT_FRACTION: f64 = 0.7;

/// How hard a species' wood is to cut, relative to pine (after Janka hardness, with dead
/// and pithy stems softer).
pub fn hardness(species: &str) -> f32 {
    match species {
        "oak" => 1.6,
        "beech" => 1.6,
        "maple" => 1.5,
        "birch" => 1.3,
        "larch" => 1.2,
        "pine" | "scots_pine" => 1.0,
        "spruce" | "fir" => 0.8,
        "snag" | "snag2" => 0.7,
        "acacia" => 2.0,
        "mahogany" => 1.4,
        "mangrove" => 1.5,
        "bamboo" => 1.1,
        "fig" => 0.9,
        "willow" => 0.7,
        "kapok" => 0.5,
        "baobab" => 0.35,
        "coconut_palm" | "date_palm" | "fan_palm" => 0.7,
        "tree_fern" => 0.4,
        "saguaro" | "joshua_tree" => 0.4,
        "yucca" => 0.3,
        "banana" => 0.15,
        _ => 1.0,
    }
}

/// Trunk radius the size scaling is anchored at (a 30 cm trunk costs the same whatever the exponent).
pub const REF_RADIUS: f64 = 0.15;

/// Joules it takes to fell a tree with a trunk of radius `r` metres.
pub fn fell_energy(species: &str, r: f32, effort: f32, size_exponent: f32) -> f32 {
    if effort <= 0.0 {
        return 1.0;
    }
    let reference = std::f64::consts::PI * REF_RADIUS * REF_RADIUS * CUT_FRACTION * WOOD_TOUGHNESS;
    let size = (r as f64 / REF_RADIUS).max(0.05).powf(size_exponent as f64);
    (reference * size * hardness(species) as f64 * effort as f64).max(1.0) as f32
}

// ------------------------------------------------------------------ records

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TreeState {
    /// standing, with part of a cut in it
    Damaged,
    /// felled: a stump (and logs once the trunk is cut up)
    Felled,
    /// nothing left
    Gone,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct SavedInst {
    pub pos: [f32; 3],
    pub packed: u32,
}

impl SavedInst {
    fn of(i: Instance) -> Self {
        SavedInst { pos: i.pos, packed: i.packed }
    }
    pub fn inst(self) -> Instance {
        Instance { pos: self.pos, packed: self.packed }
    }
}

/// What happened to one generated tree.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub body: String,
    /// layer, face, x, y of the tile
    pub tile: [u32; 4],
    /// position in the tile, in 5 cm steps (see forest::qpos)
    pub q: [i32; 2],
    pub arch: u32,
    pub species: String,
    pub state: TreeState,
    /// joules put into the cut so far, and the joules it takes
    pub damage: f32,
    pub hp: f32,
    /// universe time (seconds) of the last change of state
    pub time: f64,
    pub cause: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stump: Option<SavedInst>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<SavedInst>,
}

impl Change {
    fn key(&self) -> (TileKey, [i32; 2]) {
        (TileKey { layer: self.tile[0] as u8, face: self.tile[1] as u8, x: self.tile[2], y: self.tile[3] }, self.q)
    }
    fn edit(&self) -> Option<InstEdit> {
        match self.state {
            TreeState::Damaged => None,
            TreeState::Felled => Some(InstEdit { arch: self.arch, replace: self.stump.map(SavedInst::inst), adds: self.logs.iter().map(|l| l.inst()).collect() }),
            TreeState::Gone => Some(InstEdit { arch: self.arch, replace: None, adds: vec![] }),
        }
    }
}

pub type ChangeKey = (String, TileKey, [i32; 2]);

fn ckey(body: &str, key: TileKey, q: [i32; 2]) -> ChangeKey {
    (body.to_string(), key, q)
}

/// What happened to the generated trees, by tree. Read it like a map; it changes only through the methods here, which
/// keep the list of the records that have logs: a town clears tens of thousands of trees and leaves none, and what
/// lies about is looked up every second.
#[derive(Default)]
pub struct Changes {
    map: HashMap<ChangeKey, Change>,
    logged: std::collections::HashSet<ChangeKey>,
}

impl std::ops::Deref for Changes {
    type Target = HashMap<ChangeKey, Change>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl Extend<(ChangeKey, Change)> for Changes {
    fn extend<T: IntoIterator<Item = (ChangeKey, Change)>>(&mut self, list: T) {
        for (k, c) in list {
            self.insert(k, c);
        }
    }
}

impl FromIterator<(ChangeKey, Change)> for Changes {
    fn from_iter<T: IntoIterator<Item = (ChangeKey, Change)>>(list: T) -> Self {
        let mut out = Changes::default();
        out.extend(list);
        out
    }
}

impl Changes {
    pub fn insert(&mut self, k: ChangeKey, c: Change) {
        self.list(&k, !c.logs.is_empty());
        self.map.insert(k, c);
    }

    pub fn remove(&mut self, k: &ChangeKey) -> Option<Change> {
        self.logged.remove(k);
        self.map.remove(k)
    }

    pub fn clear(&mut self) {
        self.logged.clear();
        self.map.clear();
    }

    /// Change one record; None if there is none.
    pub fn edit<R>(&mut self, k: &ChangeKey, f: impl FnOnce(&mut Change) -> R) -> Option<R> {
        let c = self.map.get_mut(k)?;
        let out = f(c);
        let logs = !c.logs.is_empty();
        self.list(k, logs);
        Some(out)
    }

    /// The records that have logs.
    pub fn with_logs(&self) -> impl Iterator<Item = (&ChangeKey, &Change)> {
        self.logged.iter().filter_map(|k| self.map.get_key_value(k))
    }

    fn list(&mut self, k: &ChangeKey, logs: bool) {
        if !logs {
            self.logged.remove(k);
        } else if !self.logged.contains(k) {
            self.logged.insert(k.clone());
        }
    }
}

/// A felled tree on its way down, or lying whole.
#[derive(Clone, Debug)]
pub struct Faller {
    pub change: ChangeKey,
    pub body: usize,
    /// loose slot index, 0..LOOSE_SLOTS
    pub slot: u32,
    /// the hinge (top of the stump), body frame
    pub base: DVec3,
    /// the tile frame the tree stood in (columns: x, up, z)
    pub frame: DMat3,
    /// unit tangent the tree falls towards
    pub dir: DVec3,
    /// the tree as drawn in its slot (positioned relative to the hinge)
    pub inst: Instance,
    pub species: String,
    pub height: f32,
    pub trunk_r: f32,
    pub theta: f64,
    pub omega: f64,
    pub bounced: bool,
    pub landed: bool,
    pub lying: f32,
    /// forest version the slot was last uploaded for
    pub uploaded: u64,
    // what it meets (treefall.rs):
    /// the standing trees in its way, once looked up
    pub near: Option<Vec<Found>>,
    /// how many trees before it fell one by the other
    pub chain: u8,
    /// seconds it has hung on something
    pub held: f32,
}

#[derive(Default)]
pub struct Destruction {
    pub cfg: DestructionCfg,
    pub changes: Changes,
    pub fallers: Vec<Faller>,
    /// the body whose records the forest holds (None = not given yet)
    edits_body: Option<String>,
    sweep: f32,
    /// What the last sweep looked at (number of records, the profile's days, the length of a day, when), and the
    /// time before which no record can come due: until then, with these unchanged, there is nothing to look for.
    sweep_seen: (usize, f32, f32, f64, f64),
    sweep_due: f64,
    pub cool: f32,
    /// logs and whole trunks on the ground near the player (treefall.rs)
    pub lying: crate::treefall::LyingList,
}

// ------------------------------------------------------------------ finding trees

/// A tree that stands now.
#[derive(Clone, Debug)]
pub struct Found {
    pub key: TileKey,
    pub q: [i32; 2],
    pub inst: Instance,
    /// foot of the trunk, body frame
    pub pos: DVec3,
    /// distance along the ground from the search centre, m
    pub dist: f64,
    pub species: String,
    pub trunk_r: f32,
    pub height: f32,
}

pub fn choppable(e: &Engine, arch: u32) -> bool {
    e.archetypes.get(arch as usize).is_some_and(|a| a.species.form.is_tree() && a.species.form != Form::Pads)
}

fn body_name(e: &Engine) -> String {
    e.cosmos.bodies[e.frame_body].def.name.clone()
}

fn tangent_basis(up: DVec3) -> (DVec3, DVec3) {
    let a = if up.y.abs() < 0.9 { DVec3::Y } else { DVec3::X };
    let t1 = up.cross(a).normalize();
    (t1, up.cross(t1))
}

/// Standing choppable trees within `radius` m of the body-frame point `center`, nearest first.
/// Remove the standing trees within each `(x, z, radius)` circle (site frame, metres), as
/// builders do to make room for roads and buildings. Nothing is left behind. Returns the
/// change keys made, so the caller can put the trees back with [`forget_changes`].
pub fn remove_trees_near(e: &mut Engine, circles: &[(f32, f32, f32)], cause: &str) -> Vec<ChangeKey> {
    let body = body_name(e);
    let now = e.utime();
    let site = e.site();
    let mut made = vec![];
    let centres: Vec<(DVec3, f64)> = circles
        .iter()
        .map(|&(x, z, r)| {
            let h = e.ground(x, z) as f64;
            (site.to_body(DVec3::new(x as f64, h, z as f64)), r as f64)
        })
        .collect();
    for f in find_trees_in(e, &centres) {
        let k = ckey(&body, f.key, f.q);
        if e.destroy.changes.contains_key(&k) {
            continue;
        }
        let ch = Change {
            body: body.clone(),
            tile: [f.key.layer as u32, f.key.face as u32, f.key.x, f.key.y],
            q: f.q,
            arch: f.inst.arch(),
            species: f.species.clone(),
            state: TreeState::Gone,
            damage: 0.0,
            hp: 0.0,
            time: now,
            cause: cause.into(),
            stump: None,
            logs: vec![],
        };
        e.destroy.changes.insert(k.clone(), ch);
        made.push(k);
    }
    if !made.is_empty() {
        rebuild_edits(e);
    }
    made
}

/// Undo changes made by [`remove_trees_near`] (or any others): the trees stand again.
/// The recorded changes behind these keys, to put back later (undo).
pub fn changes_of(e: &Engine, keys: &[ChangeKey]) -> Vec<(ChangeKey, Change)> {
    keys.iter().filter_map(|k| e.destroy.changes.get(k).map(|c| (k.clone(), c.clone()))).collect()
}

pub fn put_changes(e: &mut Engine, list: &[(ChangeKey, Change)]) {
    if !list.is_empty() {
        e.destroy.changes.extend(list.iter().cloned());
        rebuild_edits(e);
    }
}

pub fn forget_changes(e: &mut Engine, keys: &[ChangeKey]) -> usize {
    let n = keys.iter().filter(|k| e.destroy.changes.remove(*k).is_some()).count();
    if n > 0 {
        rebuild_edits(e);
    }
    n
}

/// Every choppable tree inside any of the circles (body-space centre, radius in metres). Each forest
/// tile is generated once however many circles touch it, so clearing a town's roads (hundreds of
/// circles) costs about as much as one big circle.
pub fn find_trees_in(e: &Engine, circles: &[(DVec3, f64)]) -> Vec<Found> {
    let fb = e.frame_body;
    let data = e.cosmos.bodies[fb].data.clone();
    if !data.biome.vegetation || circles.is_empty() {
        return vec![];
    }
    let stamps = e.body_stamps_of(fb);
    let (_, _, arc) = e.forest.layer_grid(0);
    let step = (arc * 0.5).max(1.0);
    // tiles touched, each with the circles that touch it
    let mut tiles: HashMap<TileKey, Vec<usize>> = HashMap::new();
    for (ci, &(center, radius)) in circles.iter().enumerate() {
        let (t1, t2) = tangent_basis(center.normalize_or_zero());
        let n = ((radius + arc) / step).ceil() as i64;
        for i in -n..=n {
            for j in -n..=n {
                let off = t1 * (i as f64 * step) + t2 * (j as f64 * step);
                if off.length() > radius + arc {
                    continue;
                }
                let list = tiles.entry(e.forest.tile_at(0, center + off)).or_default();
                if list.last() != Some(&ci) {
                    list.push(ci);
                }
            }
        }
    }
    // (each tile is generated from the terrain: the tiles are independent, so they go over all cores.
    // Clearing the ground of a town touches thousands of them and was most of the time to build one.)
    use rayon::prelude::*;
    let (forest, archs) = (&e.forest, &e.archetypes);
    let tiles: Vec<(TileKey, Vec<usize>)> = tiles.into_iter().collect();
    let per_tile: Vec<Vec<Found>> = tiles
        .par_iter()
        .map(|(key, near)| {
            let key = *key;
            let geo = forest.geo_of(key);
            let tile = forest.tile_now(key, &data, &stamps);
            let mut out = vec![];
            for inst in tile.iter() {
                let arch = inst.arch();
                let Some(sp) = archs.get(arch as usize).map(|a| &a.species).filter(|sp| sp.form.is_tree() && sp.form != Form::Pads) else { continue };
                let pos = geo.origin + geo.frame * Vec3::from(inst.pos).as_dvec3();
                let hit = near.iter().map(|ci| circles[*ci]).find_map(|(center, radius)| {
                    let up = center.normalize_or_zero();
                    let d = pos - center;
                    let dist = (d - up * d.dot(up)).length();
                    (dist <= radius).then_some(dist)
                });
                let Some(dist) = hit else { continue };
                out.push(Found { key, q: qpos(inst.pos), inst: *inst, pos, dist, species: sp.name.to_string(), trunk_r: sp.trunk_radius * inst.scale(), height: sp.height * inst.scale() });
            }
            out
        })
        .collect();
    per_tile.into_iter().flatten().collect()
}

/// Can `find_trees` answer at once? If not, the tiles that are missing are made on other threads: ask again in the
/// next frame.
pub fn trees_soon(e: &Engine, center: DVec3, radius: f64) -> bool {
    let data = &e.cosmos.bodies[e.frame_body].data;
    if !data.biome.vegetation || !center.is_finite() || !radius.is_finite() {
        return true;
    }
    let stamps = e.body_stamps_of(e.frame_body);
    // (all of them are asked for, not only the first that is missing)
    e.forest.tiles_near(0, center, radius).into_iter().fold(true, |all, k| e.forest.tile_soon(k, data, &stamps) && all)
}

pub fn find_trees(e: &Engine, center: DVec3, radius: f64, limit: usize) -> Vec<Found> {
    let fb = e.frame_body;
    let data = e.cosmos.bodies[fb].data.clone();
    if !data.biome.vegetation || !center.is_finite() || !radius.is_finite() {
        return vec![];
    }
    let stamps = e.body_stamps_of(fb);
    let up = center.normalize_or_zero();
    let keys = e.forest.tiles_near(0, center, radius);
    // (tiles that are not loaded are made on all cores, and remembered)
    if keys.len() > 1 {
        use rayon::prelude::*;
        let forest = &e.forest;
        let new: Vec<TileKey> = keys.iter().copied().filter(|k| !forest.tile_known(*k, &stamps)).collect();
        if new.len() > 1 {
            crate::engine::frame_pool().install(|| new.par_iter().for_each(|k| drop(forest.tile_now(*k, &data, &stamps))));
        }
    }
    let mut out = vec![];
    for key in keys {
        let geo = e.forest.geo_of(key);
        let tile = e.forest.tile_now(key, &data, &stamps);
        for inst in tile.iter() {
            let arch = inst.arch();
            if !choppable(e, arch) {
                continue;
            }
            let pos = geo.origin + geo.frame * Vec3::from(inst.pos).as_dvec3();
            let d = pos - center;
            let dist = (d - up * d.dot(up)).length();
            if dist > radius {
                continue;
            }
            let sp = &e.archetypes[arch as usize].species;
            out.push(Found { key, q: qpos(inst.pos), inst: *inst, pos, dist, species: sp.name.to_string(), trunk_r: sp.trunk_radius * inst.scale(), height: sp.height * inst.scale() });
        }
    }
    out.sort_by(|a, b| a.dist.total_cmp(&b.dist));
    out.truncate(limit);
    out
}

// ------------------------------------------------------------------ damage and felling

/// Put `energy` joules into a tree's cut. Fells it when the cut is through.
/// `dir`: tangent the tree should fall towards (None: away from the cut's usual side).
pub fn hit_tree(e: &mut Engine, f: &Found, energy: f32, cause: &str, dir: Option<DVec3>, force: bool) -> Result<Value, String> {
    if !force {
        if !e.destroy.cfg.trees {
            return Err(format!("the '{}' destruction profile does not let trees break (set_destruction)", e.destroy.cfg.profile));
        }
        if !e.destroy.cfg.causes.iter().any(|c| c == cause) {
            return Err(format!("the '{}' destruction profile does not let '{cause}' damage trees (causes: {})", e.destroy.cfg.profile, e.destroy.cfg.causes.join(", ")));
        }
    }
    let body = body_name(e);
    let k = ckey(&body, f.key, f.q);
    let now = e.utime();
    let hp = fell_energy(&f.species, f.trunk_r, if force { 0.0 } else { e.destroy.cfg.effort }, e.destroy.cfg.size_exponent);
    let new = || Change {
        body: body.clone(),
        tile: [f.key.layer as u32, f.key.face as u32, f.key.x, f.key.y],
        q: f.q,
        arch: f.inst.arch(),
        species: f.species.clone(),
        state: TreeState::Damaged,
        damage: 0.0,
        hp,
        time: now,
        cause: cause.to_string(),
        stump: None,
        logs: vec![],
    };
    if !e.destroy.changes.contains_key(&k) {
        e.destroy.changes.insert(k.clone(), new());
    }
    let cut = e.destroy.changes.edit(&k, |ch| {
        if ch.state != TreeState::Damaged {
            return None;
        }
        ch.damage += energy.max(0.0);
        ch.cause = cause.to_string();
        if force {
            ch.damage = ch.damage.max(ch.hp);
        }
        Some((ch.damage, ch.hp))
    });
    let Some((damage, hp)) = cut.flatten() else { return Err("that tree has already been felled".into()) };
    let local = e.site().to_local(f.pos);
    let pos = [local.x as f32, local.y as f32, local.z as f32];
    let t = e.time;
    if damage < hp {
        e.agent.emit(t, "tree_damaged", json!({"species": f.species, "position": pos, "cut": damage / hp, "cause": cause}));
        return Ok(json!({"species": f.species, "position": pos, "felled": false, "cut": damage / hp, "energy_needed": hp - damage}));
    }
    let dir = fell(e, f, dir, &k);
    let yaw = {
        let (ex, _, ez) = e.site().axes_at(f.pos);
        dir.dot(ex).atan2(-dir.dot(ez)).to_degrees().rem_euclid(360.0)
    };
    e.agent.emit(t, "tree_felled", json!({"species": f.species, "position": pos, "direction": yaw, "height": f.height, "cause": cause}));
    Ok(json!({"species": f.species, "position": pos, "felled": true, "direction": yaw, "height": f.height, "trunk_diameter": f.trunk_r * 2.0}))
}

/// Cut height and the stump left by a tree.
fn stump_for(e: &Engine, f: &Found) -> (f32, Option<Instance>) {
    let form = e.archetypes[f.inst.arch() as usize].species.form;
    let cut = (0.35 + f.trunk_r * 0.8).clamp(0.4, 1.0);
    if f.trunk_r < 0.06 || matches!(form, Form::Cactus | Form::Rosette | Form::Bamboo) {
        return (cut.min(0.3), None);
    }
    let st = &e.archetypes[ARCH_STUMP as usize].species;
    let s = Instance::quantize_scale((f.trunk_r / st.trunk_radius * 1.05).clamp(0.25, 4.0));
    // the stump mesh is taller than a cut: sink it so its top is at the cut
    let sink = (st.height * s - cut).max(0.0);
    let p = Vec3::from(f.inst.pos) - Vec3::Y * sink;
    (cut, Some(Instance::tilted(p, ARCH_STUMP, f.inst.yaw() / std::f32::consts::TAU, s, f.inst.tilt())))
}

/// Replace a tree with its stump and start it falling. Returns the fall direction.
fn fell(e: &mut Engine, f: &Found, dir: Option<DVec3>, k: &ChangeKey) -> DVec3 {
    let (cut, stump) = stump_for(e, f);
    let now = e.utime();
    e.destroy.changes.edit(k, |ch| {
        ch.state = TreeState::Felled;
        ch.time = now;
        ch.stump = stump.map(SavedInst::of);
        ch.logs.clear();
    });
    e.forest.put_edit(f.key, f.q, InstEdit { arch: f.inst.arch(), replace: stump, adds: vec![] });
    let geo = e.forest.geo_of(f.key);
    let up = geo.frame.col(1);
    let dir = dir.map(|d| d - up * d.dot(up)).filter(|d| d.length_squared() > 1e-8).map(|d| d.normalize()).unwrap_or_else(|| {
        // no direction given: trees lean downhill, so they fall that way
        let t = f.inst.tilt();
        let mut d = geo.frame.col(0) * t.x as f64 + geo.frame.col(2) * t.y as f64;
        if d.length_squared() < 1e-6 {
            let a = (f.q[0].wrapping_mul(73_856_093) ^ f.q[1].wrapping_mul(19_349_663)) as f64 * 0.001;
            d = geo.frame.col(0) * a.cos() + geo.frame.col(2) * a.sin();
        }
        d.normalize()
    });
    // the drawn tree keeps its yaw and size; its foot sits a cut height below the hinge
    let inst = Instance::tilted(Vec3::new(0.0, -cut, 0.0), f.inst.arch(), f.inst.yaw() / std::f32::consts::TAU, f.inst.scale(), Vec2::ZERO);
    let base = geo.origin + geo.frame * (Vec3::from(f.inst.pos) + Vec3::Y * cut).as_dvec3();
    // a free loose slot, or the oldest lying tree is cut up to make room
    let used: Vec<u32> = e.destroy.fallers.iter().map(|x| x.slot).collect();
    let slot = match (0..LOOSE_SLOTS).find(|s| !used.contains(s)) {
        Some(s) => s,
        None => {
            let oldest = e.destroy.fallers.iter().enumerate().max_by(|a, b| (a.1.landed, a.1.lying).partial_cmp(&(b.1.landed, b.1.lying)).unwrap()).map(|x| x.0).unwrap();
            let s = e.destroy.fallers[oldest].slot;
            limb(e, oldest);
            s
        }
    };
    e.destroy.fallers.push(Faller {
        change: k.clone(),
        body: e.frame_body,
        slot,
        base,
        frame: geo.frame,
        dir,
        inst,
        species: f.species.clone(),
        height: f.height,
        trunk_r: f.trunk_r,
        theta: 0.02,
        omega: 0.04,
        bounced: false,
        landed: false,
        lying: 0.0,
        uploaded: 0,
        near: None,
        chain: 0,
        held: 0.0,
    });
    dir
}

/// Logs a lying tree is cut into (in its tile's frame).
fn logs_for(e: &Engine, fl: &Faller, tile: TileKey) -> Vec<Instance> {
    if !e.destroy.cfg.logs || fl.trunk_r < 0.08 {
        return vec![];
    }
    let form = e.archetypes[fl.inst.arch() as usize].species.form;
    if matches!(form, Form::Cactus | Form::Rosette | Form::Bamboo | Form::Palm) && fl.trunk_r < 0.15 {
        return vec![];
    }
    let data = &e.cosmos.bodies[fl.body].data;
    let stamps = e.body_stamps_of(fl.body);
    let geo = e.forest.geo_of(tile);
    let inv = geo.frame.transpose();
    let lr = e.archetypes[ARCH_LOG as usize].species.trunk_radius;
    let s = Instance::quantize_scale((fl.trunk_r * 0.85 / lr).clamp(0.4, 3.0));
    let len = (crate::treegen::LOG_SPAN.1 - crate::treegen::LOG_SPAN.0) * s;
    // the clear trunk below the crown
    let usable = fl.height * if matches!(form, Form::Conifer | Form::Whorled) { 0.6 } else { 0.45 };
    let n = ((usable / (len + 0.3)).floor() as usize).clamp(1, 4);
    let axis_l = (inv * fl.dir).as_vec3();
    let yaw = axis_l.z.atan2(axis_l.x) / std::f32::consts::TAU;
    let mut out = vec![];
    for k in 0..n {
        let d = 0.4 + (k as f64 + 0.5) * (len as f64 + 0.3);
        let p = fl.base + fl.dir * d;
        let dir_g = p.normalize();
        let h = data.height_dir(dir_g, &stamps);
        if h < data.sea_level {
            continue; // the water took it
        }
        let lp = (inv * (dir_g * (data.radius + h as f64) - geo.origin)).as_vec3();
        let nl = (inv * data.normal_dir(dir_g, &stamps, 1.0).as_dvec3()).as_vec3();
        let tilt = Vec2::new(nl.x, nl.z) / nl.y.max(0.3);
        out.push(Instance::tilted(lp, ARCH_LOG, yaw, s, tilt));
    }
    out
}

/// Cut a lying (or falling) tree up: logs into its record, its loose slot freed.
fn limb(e: &mut Engine, i: usize) {
    let fl = e.destroy.fallers.remove(i);
    e.forest.cleared_slots.push(e.forest.loose_base + fl.slot);
    let Some(ch) = e.destroy.changes.get(&fl.change).cloned() else { return };
    if ch.state != TreeState::Felled {
        return;
    }
    let (tile, q) = ch.key();
    let logs = if fl.body == e.frame_body { logs_for(e, &fl, tile) } else { vec![] };
    e.destroy.changes.edit(&fl.change, |c| c.logs = logs.iter().copied().map(SavedInst::of).collect());
    if fl.body == e.frame_body && e.destroy.edits_body.as_deref() == Some(ch.body.as_str()) {
        e.forest.put_edit(tile, q, InstEdit { arch: ch.arch, replace: ch.stump.map(SavedInst::inst), adds: logs });
    }
    let local = e.site().to_local(fl.base);
    let t = e.time;
    e.agent.emit(t, "tree_limbed", json!({"species": fl.species, "position": [local.x as f32, local.y as f32, local.z as f32], "logs": ch.logs.len().max(e.destroy.changes.get(&fl.change).map(|c| c.logs.len()).unwrap_or(0))}));
}

/// Take one log off the ground (it goes on as a loose body). None if it is not there.
pub fn take_log(e: &mut Engine, key: &ChangeKey, k: usize) -> Option<()> {
    e.destroy.changes.edit(key, |c| (k < c.logs.len()).then(|| c.logs.remove(k)))??;
    let c = e.destroy.changes.get(key)?;
    let (tile, q) = c.key();
    let (ed, here) = (c.edit()?, e.destroy.edits_body.as_deref() == Some(key.0.as_str()));
    if here {
        e.forest.put_edit(tile, q, ed);
    }
    Some(())
}

// ------------------------------------------------------------------ per frame

pub fn tick(e: &mut Engine, dt: f32) {
    let fb = e.frame_body;
    let name = body_name(e);
    // the forest holds the records of the body it is drawing
    if e.destroy.edits_body.as_deref() != Some(name.as_str()) {
        rebuild_edits(e);
    }
    e.destroy.cool = (e.destroy.cool - dt).max(0.0);
    {
        let mut c = e.scripts.ctx.borrow_mut();
        c.destroy_profile = e.destroy.cfg.profile.clone();
    }
    script_requests(e);
    // fallers: what they run into (treefall.rs), then their swing
    crate::treefall::meet(e, dt as f64);
    let g = e.cosmos.gravity(fb, e.cosmos.bodies[fb].def.radius.max(1.0)) * e.settings.gravity_scale as f64;
    let data = e.cosmos.bodies[fb].data.clone();
    let stamps = e.body_stamps_of(fb);
    let mut done = vec![];
    let debris = e.destroy.cfg.debris_seconds;
    let mut landed_events = vec![];
    for (i, fl) in e.destroy.fallers.iter_mut().enumerate() {
        if fl.body != fb {
            done.push(i);
            continue;
        }
        if fl.landed {
            fl.lying += dt;
            if debris > 0.0 && fl.lying > debris {
                done.push(i);
            }
            continue;
        }
        // hung up on a house, a car or another tree: it stays there until it is cut up
        if fl.held > 1.0 {
            fl.lying += dt;
            if debris > 0.0 && fl.lying > debris {
                done.push(i);
                continue;
            }
        }
        let up = fl.frame.col(1);
        let len = fl.height.max(1.0) as f64;
        let steps = 4;
        let h = dt as f64 / steps as f64;
        for _ in 0..steps {
            // a uniform rod hinged at its foot
            let alpha = 1.5 * g / len * fl.theta.sin();
            fl.omega += alpha * h;
            fl.theta += fl.omega * h;
            // ground (or water, which a tree floats on) under points along the trunk and crown
            let axis = up * fl.theta.cos() + fl.dir * fl.theta.sin();
            let mut contact = fl.theta > std::f64::consts::FRAC_PI_2 + 0.5;
            for s in [0.3, 0.55, 0.8, 1.0] {
                let p = fl.base + axis * (s * len);
                let dir = p.normalize();
                let ground = (data.height_dir(dir, &stamps)).max(data.sea_level) as f64 + data.radius;
                let clear = fl.trunk_r as f64 + s * s * 0.12 * len;
                if p.length() - ground < clear {
                    contact = true;
                    break;
                }
            }
            if contact {
                if !fl.bounced && fl.omega > 0.4 {
                    fl.bounced = true;
                    let speed = fl.omega * len;
                    fl.omega = -0.12 * fl.omega;
                    landed_events.push((fl.species.clone(), fl.base, speed));
                } else if fl.omega > 0.0 || fl.bounced {
                    fl.omega = 0.0;
                    fl.landed = true;
                    if !fl.bounced {
                        landed_events.push((fl.species.clone(), fl.base, 0.0));
                    }
                    break;
                }
            }
        }
    }
    for (sp, base, speed) in landed_events {
        let local = e.site().to_local(base);
        let t = e.time;
        e.agent.emit(t, "tree_landed", json!({"species": sp, "position": [local.x as f32, local.y as f32, local.z as f32], "crown_speed": speed}));
    }
    for i in done.into_iter().rev() {
        limb(e, i);
    }
    // uploads of loose slots (after a forest reconfiguration too)
    let ver = e.forest.version;
    for fl in e.destroy.fallers.iter_mut() {
        if fl.uploaded != ver {
            fl.uploaded = ver;
            e.forest.queued.push(crate::forest::Upload { slot: e.forest.loose_base + fl.slot, instances: std::sync::Arc::new(vec![fl.inst]) });
        }
    }
    // stumps rot away, trees grow back
    e.destroy.sweep -= dt;
    if e.destroy.sweep <= 0.0 {
        e.destroy.sweep = 2.0;
        sweep(e);
    }
}

fn sweep(e: &mut Engine) {
    let now = e.utime();
    let day = e.cosmos.clock_day().max(1.0);
    let cfg = e.destroy.cfg.clone();
    // A town clears tens of thousands of trees, and every one is a record: going through them all took 11 ms every
    // two seconds. Nothing can have come due before the earliest time the last pass found, as long as no record
    // came or went, the profile's days and the day's length are the same and the clock has not been set back.
    // (a record that changes without the count changing is a damaged or lying tree: while there is one, every
    // sweep looks, as before)
    let seen = (e.destroy.changes.len(), cfg.regrow_days, cfg.stump_days, day, now);
    let last = e.destroy.sweep_seen;
    if (seen.0, seen.1, seen.2, seen.3) == (last.0, last.1, last.2, last.3) && now >= last.4 && now < e.destroy.sweep_due {
        return;
    }
    let lying: Vec<ChangeKey> = e.destroy.fallers.iter().map(|f| f.change.clone()).collect();
    let mut regrow = vec![];
    let mut rot = vec![];
    let mut due = f64::INFINITY;
    for (k, c) in e.destroy.changes.iter() {
        if c.state == TreeState::Damaged || lying.contains(k) {
            due = now;
            continue;
        }
        let age = (now - c.time) / day;
        if cfg.regrow_days > 0.0 && age > cfg.regrow_days as f64 {
            regrow.push(k.clone());
        } else if c.state == TreeState::Felled && cfg.stump_days > 0.0 && age > cfg.stump_days as f64 {
            rot.push(k.clone());
        } else {
            if cfg.regrow_days > 0.0 {
                due = due.min(c.time + cfg.regrow_days as f64 * day);
            }
            if c.state == TreeState::Felled && cfg.stump_days > 0.0 {
                due = due.min(c.time + cfg.stump_days as f64 * day);
            }
        }
    }
    // (what this pass changes is looked at again by the next)
    if !regrow.is_empty() || !rot.is_empty() {
        due = now;
    }
    e.destroy.sweep_seen = seen;
    e.destroy.sweep_due = due;
    let name = body_name(e);
    let mut rebuild = false;
    for k in rot {
        let gone = e.destroy.changes.edit(&k, |c| {
            c.state = TreeState::Gone;
            c.stump = None;
            c.logs.clear();
            (c.body == name).then(|| (c.key(), c.edit().unwrap()))
        });
        if let Some(((tile, q), ed)) = gone.flatten() {
            e.forest.put_edit(tile, q, ed);
        }
    }
    for k in regrow {
        if let Some(c) = e.destroy.changes.remove(&k) {
            rebuild |= c.body == name;
            let t = e.time;
            e.agent.emit(t, "tree_regrown", json!({"species": c.species, "body": c.body}));
        }
    }
    if rebuild {
        rebuild_edits(e);
    }
}

/// Give the forest every record of the body it draws (regenerating the tiles they touch).
fn rebuild_edits(e: &mut Engine) {
    let name = body_name(e);
    let mut m: HashMap<TileKey, HashMap<[i32; 2], InstEdit>> = HashMap::new();
    for c in e.destroy.changes.values().filter(|c| c.body == name) {
        if let Some(ed) = c.edit() {
            let (tile, q) = c.key();
            m.entry(tile).or_default().insert(q, ed);
        }
    }
    let fb = e.frame_body;
    let data = e.cosmos.bodies[fb].data.clone();
    let stamps = e.body_stamps_of(fb);
    e.forest.set_edits(m, &data, &stamps);
    e.destroy.edits_body = Some(name);
}

/// Camera-relative transforms of the loose slots (`a`: frame body -> render, `eye`: body frame).
pub fn write_xf(e: &Engine, xf: &mut [crate::forest::TileXf], a: DMat3, eye: DVec3) {
    for fl in &e.destroy.fallers {
        if fl.body != e.frame_body {
            continue;
        }
        let up = fl.frame.col(1);
        let axis = up.cross(fl.dir).normalize_or_zero();
        let r = glam::DQuat::from_axis_angle(axis, fl.theta);
        let frame = DMat3::from_quat(r) * fl.frame;
        if let Some(x) = xf.get_mut((e.forest.loose_base + fl.slot) as usize) {
            *x = crate::forest::TileXf::new(a * frame, a * (fl.base - eye));
        }
    }
}

// ------------------------------------------------------------------ the player's axe

/// One swing of the player's axe at what is in front of them.
pub fn player_swing(e: &mut Engine) -> Result<String, String> {
    if e.destroy.cool > 0.0 {
        return Ok(String::new());
    }
    e.destroy.cool = 0.6;
    let reach = e.destroy.cfg.swing_reach as f64;
    let up = e.player.up;
    let fwd = e.player.forward();
    let fh = (fwd - up * fwd.dot(up)).normalize_or_zero();
    let foot = e.player.pos;
    // a tree lying whole in reach is cut into logs
    let lying = e.destroy.fallers.iter().position(|fl| {
        if !fl.landed || fl.body != e.frame_body {
            return false;
        }
        let v = foot - fl.base;
        let along = v.dot(fl.dir).clamp(0.0, fl.height as f64 * 0.6);
        let p = fl.base + fl.dir * along;
        let d = foot - p;
        (d - up * d.dot(up)).length() < reach + fl.trunk_r as f64 + 0.4
    });
    let trees = find_trees(e, foot, reach + 2.5, 32);
    let target = trees.into_iter().filter_map(|f| {
        let v = f.pos - foot;
        let vh = v - up * v.dot(up);
        let gap = vh.length() - f.trunk_r as f64;
        let facing = vh.normalize_or_zero().dot(fh);
        (gap <= reach && (facing > 0.6 || gap < 0.3)).then_some((gap, f, vh.normalize_or_zero()))
    }).min_by(|a, b| a.0.total_cmp(&b.0));
    // something breakable nearer than the tree takes the blow
    let gap = target.as_ref().map(|t| t.0.max(0.3)).unwrap_or(reach) + 0.4;
    if let Some(s) = crate::breakables::swing(e, gap.min(reach)) {
        return Ok(s);
    }
    match (target, lying) {
        (Some((_, f, away)), _) => {
            let energy = e.destroy.cfg.swing_energy;
            let r = hit_tree(e, &f, energy, "tool", Some(away), false)?;
            if r["felled"].as_bool() == Some(true) {
                Ok(format!("Timber! The {} falls.", f.species.replace('_', " ")))
            } else {
                Ok(format!("chop: {} {:.0}% cut", f.species.replace('_', " "), r["cut"].as_f64().unwrap_or(0.0) * 100.0))
            }
        }
        (None, Some(i)) => {
            let sp = e.destroy.fallers[i].species.clone();
            limb(e, i);
            Ok(format!("you cut the {} into logs", sp.replace('_', " ")))
        }
        (None, None) => Ok("nothing to chop here".into()),
    }
}

// ------------------------------------------------------------------ saving

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Save {
    cfg: DestructionCfg,
    changes: Vec<Change>,
}

pub fn save(e: &Engine) -> Value {
    let mut changes: Vec<Change> = e.destroy.changes.values().cloned().collect();
    // trees still falling or lying whole are saved as the logs they will become
    for fl in &e.destroy.fallers {
        if let Some(c) = changes.iter_mut().find(|c| (c.body.clone(), c.key().0, c.q) == fl.change)
            && fl.body == e.frame_body {
                let tile = c.key().0;
                c.logs = logs_for(e, fl, tile).into_iter().map(SavedInst::of).collect();
            }
    }
    changes.sort_by(|a, b| (&a.body, a.tile, a.q).cmp(&(&b.body, b.tile, b.q)));
    serde_json::to_value(Save { cfg: e.destroy.cfg.clone(), changes }).unwrap_or(Value::Null)
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let s: Save = serde_json::from_value(v.clone()).map_err(|er| format!("destruction: {er}"))?;
    for fl in std::mem::take(&mut e.destroy.fallers) {
        e.forest.cleared_slots.push(e.forest.loose_base + fl.slot);
    }
    e.destroy.cfg = s.cfg;
    e.destroy.changes = s.changes.into_iter().map(|c| (ckey(&c.body, c.key().0, c.q), c)).collect();
    rebuild_edits(e);
    Ok(())
}

// ------------------------------------------------------------------ tools

fn here(e: &Engine, p: &Value) -> Result<DVec3, String> {
    let site = e.site();
    let (x, z) = match (p.get("x").and_then(Value::as_f64), p.get("z").and_then(Value::as_f64)) {
        (Some(x), Some(z)) => (x, z),
        (None, None) => {
            let l = e.player_local();
            (l.x, l.z)
        }
        _ => return Err("give both x and z (or neither, for where the player stands)".into()),
    };
    let h = e.ground(x as f32, z as f32) as f64;
    Ok(site.to_body(DVec3::new(x, h, z)))
}

/// A yaw in degrees (0 = north, 90 = east) as a tangent at `p`.
fn yaw_dir(e: &Engine, p: DVec3, yaw: f64) -> DVec3 {
    let (ex, _, ez) = e.site().axes_at(p);
    let a = yaw.to_radians();
    ex * a.sin() - ez * a.cos()
}

fn local3(e: &Engine, p: DVec3) -> [f32; 3] {
    let l = e.site().to_local(p);
    [l.x as f32, l.y as f32, l.z as f32]
}

fn cfg_json(e: &Engine) -> Value {
    let mut v = serde_json::to_value(&e.destroy.cfg).unwrap();
    // f32 settings read back as f32 (0.035, not 0.03500000014901161)
    for (_, x) in v.as_object_mut().into_iter().flatten() {
        if let Some(f) = x.as_f64().filter(|_| x.is_f64()) {
            *x = json!((f as f32).to_string().parse::<f64>().unwrap_or(f));
        }
    }
    v["about"] = json!(profile_about(&e.destroy.cfg.profile));
    v
}

pub fn set_destruction(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut cfg = e.destroy.cfg.clone();
    if let Some(name) = p.get("profile").and_then(Value::as_str) {
        cfg = profile(name).ok_or_else(|| format!("unknown profile '{name}' (one of {})", PROFILES.join(", ")))?;
    }
    let mut v = serde_json::to_value(&cfg).unwrap();
    for (k, val) in p.as_object().into_iter().flatten() {
        if k == "profile" {
            continue;
        }
        if v.get(k).is_none() {
            return Err(format!("unknown field '{k}'"));
        }
        v[k] = val.clone();
    }
    let mut new: DestructionCfg = serde_json::from_value(v).map_err(|er| er.to_string())?;
    if let Some(bad) = new.causes.iter().find(|c| !CAUSES.contains(&c.as_str())) {
        return Err(format!("unknown cause '{bad}' (causes: {})", CAUSES.join(", ")));
    }
    new.effort = new.effort.clamp(0.0, 100.0);
    new.prop_effort = new.prop_effort.clamp(0.0, 100.0);
    new.building_effort = new.building_effort.clamp(0.0, 100.0);
    new.debris_max = new.debris_max.min(1000);
    new.size_exponent = new.size_exponent.clamp(0.0, 3.0);
    new.swing_energy = new.swing_energy.clamp(0.0, 1.0e7);
    new.swing_reach = new.swing_reach.clamp(0.5, 20.0);
    new.debris_seconds = new.debris_seconds.clamp(0.0, 1.0e6);
    new.stump_days = new.stump_days.clamp(0.0, 1.0e5);
    new.regrow_days = new.regrow_days.clamp(0.0, 1.0e5);
    e.destroy.cfg = new;
    let t = e.time;
    e.agent.emit(t, "destruction_changed", json!({"profile": e.destroy.cfg.profile}));
    Ok(cfg_json(e))
}

pub fn describe_destruction(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let mut woods: Vec<(String, f32)> = e.archetypes.iter().enumerate().filter(|(i, _)| choppable(e, *i as u32)).map(|(_, a)| (a.species.name.to_string(), hardness(a.species.name))).collect();
    woods.dedup();
    let felled = e.destroy.changes.values().filter(|c| c.state == TreeState::Felled).count();
    let gone = e.destroy.changes.values().filter(|c| c.state == TreeState::Gone).count();
    let damaged = e.destroy.changes.values().filter(|c| c.state == TreeState::Damaged).count();
    Ok(json!({
        "active": cfg_json(e),
        "profiles": PROFILES.iter().map(|n| json!({"name": n, "about": profile_about(n), "settings": profile(n)})).collect::<Vec<_>>(),
        "causes": CAUSES,
        "breakable": {"trees": "every tree species (choppable, felled with a stump and logs)", "objects_and_buildings": crate::breakables::material::describe(), "later": "rocks, deadwood, terrain (see docs/DESTRUCTION.md)"},
        "wood": {
            "toughness_j_per_m2": WOOD_TOUGHNESS, "cut_fraction": CUT_FRACTION,
            "reference_radius_m": REF_RADIUS,
            "formula": "energy to fell = pi r_ref^2 x cut_fraction x toughness x (r / r_ref)^size_exponent x hardness(species) x effort (size_exponent 2 is the real cut area)",
            "hardness": woods.into_iter().map(|(n, h)| json!({"species": n, "hardness": h})).collect::<Vec<_>>(),
        },
        "state": {"damaged": damaged, "felled": felled, "gone": gone, "falling_or_lying": e.destroy.fallers.len(), "things": crate::breakables::state_json(e)},
    }))
}

fn target(e: &Engine, p: &Value) -> Result<Found, String> {
    let c = here(e, p)?;
    let r = p.get("radius").and_then(Value::as_f64).unwrap_or(4.0);
    find_trees(e, c, r, 1).into_iter().next().ok_or_else(|| format!("no standing tree within {r} m of there"))
}

pub fn damage(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let f = target(e, p)?;
    let energy = p.get("energy").and_then(Value::as_f64).unwrap_or(e.destroy.cfg.swing_energy as f64) as f32;
    let cause = p.get("cause").and_then(Value::as_str).unwrap_or("script").to_string();
    if !CAUSES.contains(&cause.as_str()) {
        return Err(format!("unknown cause '{cause}' (causes: {})", CAUSES.join(", ")));
    }
    let dir = p.get("direction").and_then(Value::as_f64).map(|y| yaw_dir(e, f.pos, y));
    hit_tree(e, &f, energy, &cause, dir, false)
}

pub fn fell_tree(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let f = target(e, p)?;
    let dir = p.get("direction").and_then(Value::as_f64).map(|y| yaw_dir(e, f.pos, y));
    hit_tree(e, &f, 0.0, "script", dir, true)
}

pub fn clear_area(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let c = here(e, p)?;
    let r = p.get("radius").and_then(Value::as_f64).unwrap_or(20.0);
    let leave = p.get("leave").and_then(Value::as_str).unwrap_or("stumps");
    let trees = find_trees(e, c, r, 50_000);
    let body = body_name(e);
    let now = e.utime();
    let n = trees.len();
    for f in &trees {
        let k = ckey(&body, f.key, f.q);
        let (_, stump) = stump_for(e, f);
        let mut logs = vec![];
        if leave == "logs" {
            let geo = e.forest.geo_of(f.key);
            let a = (f.q[0].wrapping_mul(73_856_093) ^ f.q[1].wrapping_mul(19_349_663)) as f64 * 0.001;
            let dir = geo.frame.col(0) * a.cos() + geo.frame.col(2) * a.sin();
            let fl = Faller { near: None, chain: 0, held: 0.0, change: k.clone(), body: e.frame_body, slot: 0, base: f.pos, frame: geo.frame, dir, inst: f.inst, species: f.species.clone(), height: f.height, trunk_r: f.trunk_r, theta: 1.5, omega: 0.0, bounced: true, landed: true, lying: 0.0, uploaded: 0 };
            logs = logs_for(e, &fl, f.key);
        }
        let state = if leave == "nothing" { TreeState::Gone } else { TreeState::Felled };
        let ch = Change {
            body: body.clone(),
            tile: [f.key.layer as u32, f.key.face as u32, f.key.x, f.key.y],
            q: f.q,
            arch: f.inst.arch(),
            species: f.species.clone(),
            state,
            damage: 0.0,
            hp: 0.0,
            time: now,
            cause: "script".into(),
            stump: if state == TreeState::Felled { stump.map(SavedInst::of) } else { None },
            logs: logs.into_iter().map(SavedInst::of).collect(),
        };
        e.destroy.changes.insert(k, ch);
    }
    rebuild_edits(e);
    let t = e.time;
    e.agent.emit(t, "area_cleared", json!({"center": local3(e, c), "radius": r, "trees": n, "leave": leave}));
    Ok(json!({"trees": n, "leave": leave, "center": local3(e, c), "radius": r}))
}

pub fn query_damage(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let c = here(e, p)?;
    let r = p.get("radius").and_then(Value::as_f64).unwrap_or(100.0);
    let body = body_name(e);
    let mut out = vec![];
    for ch in e.destroy.changes.values().filter(|c| c.body == body) {
        let (tile, _) = ch.key();
        if tile.layer as usize >= 1 {
            continue;
        }
        let geo = e.forest.geo_of(tile);
        let pos = geo.origin + geo.frame * DVec3::new(ch.q[0] as f64 / 20.0, 0.0, ch.q[1] as f64 / 20.0);
        let d = pos - c;
        let up = c.normalize();
        if (d - up * d.dot(up)).length() > r {
            continue;
        }
        let lying = e.destroy.fallers.iter().find(|f| f.change.1 == tile && f.change.2 == ch.q).map(|f| if f.landed { "lying" } else { "falling" });
        out.push(json!({"species": ch.species, "position": local3(e, pos), "state": lying.unwrap_or(match ch.state { TreeState::Damaged => "damaged", TreeState::Felled => "felled", TreeState::Gone => "gone" }), "cut": if ch.hp > 0.0 { (ch.damage / ch.hp).min(1.0) } else { 1.0 }, "logs": ch.logs.len(), "stump": ch.stump.is_some(), "cause": ch.cause}));
    }
    let total = e.destroy.changes.len();
    let things = crate::breakables::query(e, e.site().to_local(c), r);
    Ok(json!({"count": out.len(), "total_on_all_bodies": total, "trees": out, "things": things}))
}

pub fn restore(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let all = p.get("all").and_then(Value::as_bool).unwrap_or(false);
    let before = e.destroy.changes.len();
    for fl in std::mem::take(&mut e.destroy.fallers) {
        e.forest.cleared_slots.push(e.forest.loose_base + fl.slot);
    }
    if all {
        e.destroy.changes.clear();
    } else {
        let c = here(e, p)?;
        let r = p.get("radius").and_then(Value::as_f64).unwrap_or(50.0);
        let body = body_name(e);
        let up = c.normalize();
        let keys: Vec<ChangeKey> = e.destroy.changes.iter().filter(|(_, ch)| ch.body == body).filter(|(_, ch)| {
            let geo = e.forest.geo_of(ch.key().0);
            let pos = geo.origin + geo.frame * DVec3::new(ch.q[0] as f64 / 20.0, 0.0, ch.q[1] as f64 / 20.0);
            let d = pos - c;
            (d - up * d.dot(up)).length() <= r
        }).map(|(k, _)| k.clone()).collect();
        for k in keys {
            e.destroy.changes.remove(&k);
        }
    }
    rebuild_edits(e);
    let (at, r) = if all { (DVec3::ZERO, 0.0) } else { (e.site().to_local(here(e, p)?), p.get("radius").and_then(Value::as_f64).unwrap_or(50.0)) };
    let things = crate::breakables::restore(e, all, at, r);
    Ok(json!({"restored": before - e.destroy.changes.len(), "remaining": e.destroy.changes.len(), "things": things, "things_remaining": e.breakables.records.len()}))
}

pub fn swing(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    e.destroy.cool = 0.0;
    let msg = player_swing(e)?;
    Ok(json!({"result": msg}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, string, Tool};
    const XZ: &str = "Site-frame X of the spot (with z). Default: where the player stands.";
    vec![
        Tool::new("set_destruction", "destruction", "Choose what can break in this game: a destruction profile (static, light, survival, sandbox, warfare, arcade) and/or override any of its fields. Light is the default. It covers trees (chopping, felling, stumps, logs, rot and regrowth), objects (crates, windows, fences, lamp posts, signs, anything of a known material) and buildings (walls, floors and roofs that come down when their support goes).")
            .param(string("profile", "static, light, survival, sandbox, warfare or arcade.").choices(PROFILES))
            .param(boolean("trees", "Trees can be damaged and felled."))
            .param(boolean("props", "Objects can be broken: crates, windows, fences, street furniture."))
            .param(boolean("buildings", "Buildings can be broken and collapse."))
            .param(arr("causes", "What may break things: tool, melee, projectile, blast, vehicle, fire, script."))
            .param(num("effort", "Multiplier on the real energy it takes to cut through a trunk: 1 = realistic, 0.1 = ten times easier, 0 = one hit.").range(0.0, 100.0))
            .param(num("prop_effort", "Multiplier on the real energy it takes to break an object (0 = any touch).").range(0.0, 100.0))
            .param(num("building_effort", "Multiplier on the real energy it takes to break a part of a building.").range(0.0, 100.0))
            .param(int("debris_max", "Most pieces of broken things lying about at once; the oldest sink away past it (0 = only dust).").range(0.0, 1000.0))
            .param(num("size_exponent", "How effort grows with trunk size: 2 = with the cut area (realistic), 1 = with the diameter, 0.5 = gently, 0 = every tree the same.").range(0.0, 3.0))
            .param(num("swing_energy", "Joules one swing of the player's axe puts into a cut (a strong swing is about 120).").range(0.0, 1.0e7))
            .param(num("swing_reach", "Metres the player can reach with a swing.").range(0.5, 20.0))
            .param(num("debris_seconds", "Seconds a felled tree lies whole before it is cut into logs (0 = until its slot is needed; 32 can lie whole at once), and pieces of broken things lie about (0 = until there are more than debris_max).").range(0.0, 1.0e6))
            .param(boolean("logs", "Felled trees leave logs."))
            .param(num("stump_days", "Game days until stumps and logs rot away (0 = never).").range(0.0, 1.0e5))
            .param(num("regrow_days", "Game days until a felled or cleared tree has grown back (0 = never).").range(0.0, 1.0e5))
            .returns("{profile, trees, props, buildings, causes, effort, prop_effort, building_effort, debris_max, size_exponent, swing_energy, swing_reach, debris_seconds, logs, stump_days, regrow_days, about}")
            .run(set_destruction),
        Tool::new("describe_destruction", "destruction", "The active destruction profile, every profile with its settings, the causes of damage, the wood toughness model with each species' hardness, the materials things break by, how many trees are damaged, felled, gone, falling or lying, and what is broken, collapsing and lying about.")
            .returns("{active, profiles, causes, breakable, wood: {toughness_j_per_m2, cut_fraction, formula, hardness}, state}")
            .run(describe_destruction),
        Tool::new("damage", "destruction", "Put energy into the nearest standing tree's cut (like an axe swing, a shot or a blast would). It falls when the cut is through. Obeys the destruction profile.")
            .param(num("x", XZ))
            .param(num("z", "Site-frame Z of the spot."))
            .param(num("radius", "How far from the spot to look for a tree, m (default 4).").range(0.1, 100.0))
            .param(num("energy", "Joules (default: one axe swing, swing_energy).").range(0.0, 1.0e9))
            .param(string("cause", "tool, melee, projectile, blast, vehicle, fire or script (default script).").choices(CAUSES))
            .param(num("direction", "If it falls: the way it falls, yaw in degrees (0 north, 90 east). Default: downhill.").range(-360.0, 360.0))
            .returns("{species, position, felled, cut (0-1), energy_needed | direction, height, trunk_diameter}")
            .run(damage),
        Tool::new("fell_tree", "destruction", "Fell the nearest standing tree now, the way you choose. It falls about its stump, lands, lies whole for debris_seconds and is then cut into logs. Works whatever the profile (an author's action).")
            .param(num("x", XZ))
            .param(num("z", "Site-frame Z of the spot."))
            .param(num("radius", "How far from the spot to look for a tree, m (default 4).").range(0.1, 100.0))
            .param(num("direction", "Yaw in degrees the tree falls towards (0 north, 90 east). Default: downhill.").range(-360.0, 360.0))
            .returns("{species, position, felled, direction, height, trunk_diameter}")
            .run(fell_tree),
        Tool::new("clear_area", "destruction", "Logging in bulk: remove every standing tree within a radius at once (no falling), leaving stumps, stumps and logs, or nothing. Works whatever the profile. Undo with restore.")
            .param(num("x", XZ))
            .param(num("z", "Site-frame Z of the centre."))
            .param(num("radius", "Metres (default 20).").range(0.5, 2000.0))
            .param(string("leave", "stumps (default), logs (stumps and logs) or nothing.").choices(&["stumps", "logs", "nothing"]))
            .returns("{trees, leave, center, radius}")
            .run(clear_area),
        Tool::new("query_damage", "destruction", "What has been damaged near a spot on the body the player is on. Trees: species, position, state (damaged, falling, lying, felled, gone), how far the cut is, logs and stump. Things: objects and building parts that are damaged (0-1), broken, fallen, opened (a building cut into parts), cut (a fence with a gap) or have their windows out.")
            .param(num("x", XZ))
            .param(num("z", "Site-frame Z of the centre."))
            .param(num("radius", "Metres (default 100).").range(0.1, 1.0e6))
            .returns("{count, total_on_all_bodies, trees: [{species, position, state, cut, logs, stump, cause}], things: [{id, name, state, position, damage | cause}]}")
            .run(query_damage),
        Tool::new("restore", "destruction", "Undo destruction: trees near a spot (or everywhere with all) stand again as generated, broken objects and buildings are whole again, and their pieces are gone.")
            .param(num("x", XZ))
            .param(num("z", "Site-frame Z of the centre."))
            .param(num("radius", "Metres (default 50).").range(0.1, 1.0e7))
            .param(boolean("all", "Every record on every body."))
            .returns("{restored, remaining, things, things_remaining}")
            .run(restore),
        Tool::new("swing", "destruction", "The player swings their axe at what is in front of them (the left mouse button): a standing tree takes swing_energy into its cut, a tree lying whole is cut into logs, a breakable object or part of a building is damaged by it.")
            .returns("{result}")
            .run(swing),
    ]
}

// ------------------------------------------------------------------ console and scripts

pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "destroy" | "destruction" => {
            if let Some(name) = args.first() {
                set_destruction(e, &json!({"profile": name}))?;
            }
            Ok(format!("destruction profile: {} ({})", e.destroy.cfg.profile, profile_about(&e.destroy.cfg.profile)))
        }
        "swing" | "chop" => {
            e.destroy.cool = 0.0;
            player_swing(e)
        }
        "fell" => {
            // the tree in front of the player, falling away from them
            let foot = e.player.pos;
            let up = e.player.up;
            let fwd = e.player.forward();
            let fh = (fwd - up * fwd.dot(up)).normalize_or_zero();
            let f = find_trees(e, foot + fh * 3.0, 6.0, 1).into_iter().next().ok_or("no tree in front of you")?;
            let away = (f.pos - foot) - up * (f.pos - foot).dot(up);
            let r = hit_tree(e, &f, 0.0, "script", Some(away), true)?;
            Ok(format!("felled a {} ({:.0} m)", f.species.replace('_', " "), r["height"].as_f64().unwrap_or(0.0)))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().destroy_requests);
    for (what, p) in reqs {
        let r = match what.as_str() {
            "damage" => damage(e, &p).map(|_| ()),
            "fell" => fell_tree(e, &p).map(|_| ()),
            "clear" => clear_area(e, &p).map(|_| ()),
            "profile" => set_destruction(e, &p).map(|_| ()),
            "hit" | "explode" => crate::breakables::request(e, &what, &p),
            _ => Ok(()),
        };
        if let Err(er) = r {
            e.console.print(format!("[script] {what}: {er}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_logs_follows_the_records() {
        let log = SavedInst { pos: [0.0; 3], packed: 0 };
        let rec = |x: u32, logs: usize| {
            let c = Change { body: "Terra".into(), tile: [0, 0, x, 0], q: [1, 2], arch: 0, species: "oak".into(), state: TreeState::Felled, damage: 0.0, hp: 0.0, time: 0.0, cause: "axe".into(), stump: None, logs: vec![log; logs] };
            (ckey(&c.body, c.key().0, c.q), c)
        };
        let right = |all: &Changes| {
            let mut a: Vec<u32> = all.with_logs().map(|(k, _)| k.1.x).collect();
            let mut b: Vec<u32> = all.values().filter(|c| !c.logs.is_empty()).map(|c| c.tile[2]).collect();
            a.sort();
            b.sort();
            assert_eq!(a, b);
            a.len()
        };
        let mut all: Changes = (0..100).map(|x| rec(x, (x % 10 == 0) as usize * 2)).collect();
        assert_eq!(right(&all), 10);
        // one log taken leaves one, the second takes the record off the list; a tree cut up comes onto it
        let k = |x| rec(x, 0).0;
        all.edit(&k(10), |c| c.logs.pop());
        assert_eq!(right(&all), 10);
        all.edit(&k(10), |c| c.logs.pop());
        assert_eq!(right(&all), 9);
        all.edit(&k(11), |c| c.logs.push(log));
        assert_eq!(right(&all), 10);
        assert!(all.edit(&k(1000), |_| ()).is_none());
        // written over, removed, put back, cleared
        all.extend([rec(20, 0), rec(21, 3)]);
        assert_eq!(right(&all), 10);
        let had = all.remove(&k(30)).unwrap();
        assert_eq!(right(&all), 9);
        all.insert(k(30), had);
        assert_eq!(right(&all), 10);
        all.clear();
        assert_eq!((right(&all), all.len()), (0, 0));
    }

    #[test]
    fn profiles_are_complete() {
        for n in PROFILES {
            let p = profile(n).unwrap();
            assert_eq!(p.profile, *n);
            assert!(!profile_about(n).is_empty());
            assert!(p.causes.iter().all(|c| CAUSES.contains(&c.as_str())));
        }
        assert!(profile("nope").is_none());
        assert_eq!(DestructionCfg::default().profile, "light");
        assert!(!profile("static").unwrap().trees);
    }

    #[test]
    fn felling_energy_is_plausible() {
        // a 30 cm pine with realistic effort: about a hundred 120 J swings
        let swings = fell_energy("pine", 0.15, 1.0, 2.0) / 120.0;
        assert!((80.0..140.0).contains(&swings), "{swings}");
        // realistic: twice the diameter, four times the work
        let big = fell_energy("pine", 0.30, 1.0, 2.0) / 120.0;
        assert!((big / swings - 4.0).abs() < 0.01);
        // light profile: a handful of swings for a pine, a dozen or so for a big oak
        let l = profile("light").unwrap();
        let pine = fell_energy("pine", 0.15, l.effort, l.size_exponent) / l.swing_energy;
        let oak = fell_energy("oak", 0.6, l.effort, l.size_exponent) / l.swing_energy;
        assert!((2.0..6.0).contains(&pine), "{pine}");
        assert!((8.0..16.0).contains(&oak), "{oak}");
        // survival: a big oak is real work, but not a hundred swings
        let s = profile("survival").unwrap();
        let oak = fell_energy("oak", 0.6, s.effort, s.size_exponent) / s.swing_energy;
        assert!((25.0..50.0).contains(&oak), "{oak}");
        // oak is harder than spruce of the same size; one hit in arcade
        assert!(fell_energy("oak", 0.3, 1.0, 2.0) > fell_energy("spruce", 0.3, 1.0, 2.0) * 1.8);
        assert!(fell_energy("oak", 0.5, 0.0, 2.0) <= 1.0);
    }

    #[test]
    fn change_records_round_trip() {
        let c = Change {
            body: "Terra".into(),
            tile: [0, 2, 10, 11],
            q: [5, -7],
            arch: 6,
            species: "pine".into(),
            state: TreeState::Felled,
            damage: 10.0,
            hp: 10.0,
            time: 5.0,
            cause: "tool".into(),
            stump: Some(SavedInst { pos: [0.25, -0.5, -0.35], packed: 22 }),
            logs: vec![SavedInst { pos: [1.0, 0.0, 2.0], packed: 21 }],
        };
        let v = serde_json::to_value(Save { cfg: profile("survival").unwrap(), changes: vec![c.clone()] }).unwrap();
        let back: Save = serde_json::from_value(v).unwrap();
        assert_eq!(back.cfg.profile, "survival");
        let ed = back.changes[0].edit().unwrap();
        assert_eq!(ed.arch, 6);
        assert_eq!(ed.replace.unwrap().packed, 22);
        assert_eq!(ed.adds.len(), 1);
        let gone = Change { state: TreeState::Gone, ..c.clone() }.edit().unwrap();
        assert!(gone.replace.is_none() && gone.adds.is_empty());
        assert!(Change { state: TreeState::Damaged, ..c }.edit().is_none());
    }

    #[test]
    fn edits_apply_to_generated_tiles() {
        let tree = Instance::new(Vec3::new(3.0, 0.1, -4.0), 6, 0.25, 1.0);
        let other = Instance::new(Vec3::new(8.0, 0.1, 1.0), 0, 0.5, 1.0);
        let stump = Instance::new(Vec3::new(3.0, -0.4, -4.0), ARCH_STUMP, 0.25, 1.2);
        let log = Instance::new(Vec3::new(6.0, 0.0, -4.0), ARCH_LOG, 0.0, 1.0);
        let mut m = HashMap::new();
        m.insert(qpos(tree.pos), InstEdit { arch: 6, replace: Some(stump), adds: vec![log] });
        let mut v = vec![tree, other];
        crate::forest::apply_edits(Some(&m), &mut v);
        assert_eq!(v.len(), 3);
        assert!(v.iter().any(|i| i.arch() == ARCH_STUMP));
        assert!(v.iter().any(|i| i.arch() == ARCH_LOG));
        assert!(!v.iter().any(|i| i.arch() == 6));
        // something else standing at that spot (the world was regenerated differently) is left alone
        let mut w = vec![Instance::new(Vec3::new(3.0, 0.1, -4.0), 0, 0.0, 1.0)];
        crate::forest::apply_edits(Some(&m), &mut w);
        assert!(w.iter().any(|i| i.arch() == 0));
    }

    #[test]
    fn a_hinged_trunk_falls_in_seconds() {
        // 25 m tree on Earth: from a 0.02 rad lean to the ground in about 4 to 7 s
        let (g, l) = (9.81, 25.0);
        let (mut th, mut om, mut t) = (0.02f64, 0.04f64, 0.0);
        let h = 1.0 / 240.0;
        while th < std::f64::consts::FRAC_PI_2 {
            om += 1.5 * g / l * th.sin() * h;
            th += om * h;
            t += h;
        }
        assert!((3.0..8.0).contains(&t), "{t}");
        // the crown hits the ground at about sqrt(3 g L)
        let v = om * l;
        assert!((v - (3.0 * g * l).sqrt()).abs() < 2.0, "{v}");
    }
}
