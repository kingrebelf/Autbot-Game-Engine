//! Vehicles in the running engine: finding mods, spawning, stepping the soft-body simulation against the
//! world (ground, water, tree trunks, collider entities), driving with the player's controls, the chase
//! camera, drawing, events, and the tools and console commands.

use super::assemble::{self, Options};
use super::def::VehicleDef;
use super::flex::{self, Visual};
use super::procedural::{debris, drivers, models};
use super::sim::{Controls, Ground, PhysicsCfg, Sim, Trunk, PROFILES};
use super::vfs::Vfs;
use crate::engine::Engine;
use crate::movers::Key;
use crate::renderer::{EntityDraw, MeshRange};
use glam::{DMat3, DVec3, Mat4, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Vehicle {
    pub id: u32,
    pub name: String,
    pub model: String,
    pub config: String,
    pub body: usize,
    pub def: Arc<VehicleDef>,
    pub sim: Sim,
    pub vis: Visual,
    pub mesh_name: String,
    /// its own mesh: always there for a mod's car, for a built-in one once it is bent
    pub range: Option<MeshRange>,
    /// a built-in car: how the meshes its kind shares go on it, and which level of detail its own mesh has
    pub fit: Option<Box<models::Fit>>,
    own: usize,
    /// deform groups that have fired so far (what fell out of it lies on the road)
    fired: Vec<String>,
    pub spawn_at: DVec3,
    pub spawn_yaw: f64,
    /// trees near the vehicle (the sim's trunks are these, in order)
    trees: Vec<crate::destruction::Found>,
    tree_age: f64,
    ground_version: usize,
    last_energy: f64,
    /// the deform state already drawn, and what broke lately
    drawn_damage: u32,
    log: Vec<String>,
    pub paints: Vec<[f32; 4]>,
    /// tuning, lights, dashboard, profiles (editor.rs)
    pub extra: Box<super::editor::Extra>,
    /// simulation level and what the levels keep (levels.rs)
    pub lv: super::levels::LevelState,
    /// a traffic car that stands parked: nobody sits in it
    pub empty: bool,
    /// how much of the fallen snow is off it: 0 as on anything that stands .. 1 clean (`models::Paint::snow_off`)
    pub snow_off: f32,
}

pub struct Vehicles {
    pub list: Vec<Vehicle>,
    pub cfg: PhysicsCfg,
    pub vfs: Vfs,
    pub mounted: Vec<String>,
    scanned: bool,
    pub next_id: u32,
    pub driving: Option<u32>,
    cam_yaw: Option<DVec3>,
    defs: HashMap<String, Arc<VehicleDef>>,
    /// steps all vehicles together (collisions, levels policy, timings)
    pub fleet: super::levels::Fleet,
    /// the drawn road surfaces of the body in view (decks.rs), part of the ground vehicles stand on
    pub decks: Arc<super::decks::Decks>,
    /// what crashes left on the road
    pub left: std::collections::VecDeque<debris::Heap>,
    /// the next frame is a picture: bent cars get their own meshes in it, however many there are
    pub picture: bool,
    /// smoke, dust and spray from the wheels
    pub sprays: super::spray::Sprays,
}

impl Default for Vehicles {
    fn default() -> Self {
        Vehicles { list: vec![], cfg: PhysicsCfg::default(), vfs: Vfs::default(), mounted: vec![], scanned: false, next_id: 1, driving: None, cam_yaw: None, defs: HashMap::new(), fleet: Default::default(), decks: Arc::new(Default::default()), sprays: Default::default(), left: Default::default(), picture: false }
    }
}

impl Vehicles {
    pub fn get(&self, id: u32) -> Option<&Vehicle> {
        self.list.iter().find(|v| v.id == id)
    }
    pub fn get_mut(&mut self, id: u32) -> Option<&mut Vehicle> {
        self.list.iter_mut().find(|v| v.id == id)
    }

    /// Mount a mod zip, a vehicle folder, a folder of mods (BeamNG's `mods` folder) or a BeamNG installation.
    pub fn mount(&mut self, path: &Path) -> Result<usize, String> {
        let label = path.display().to_string();
        if self.mounted.contains(&label) {
            return Ok(0);
        }
        let mut added = 0;
        if path.is_dir() && !path.join("vehicles").is_dir() && !looks_like_vehicle_dir(path) {
            // a folder of mods, or a BeamNG installation (content/vehicles/*.zip), or a mods folder with
            // repo/ and unpacked/
            let mut dirs = vec![path.to_path_buf()];
            for sub in ["content/vehicles", "repo", "unpacked"] {
                if path.join(sub).is_dir() {
                    dirs.push(path.join(sub));
                }
            }
            for d in dirs {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
                entries.sort();
                for p in entries {
                    let is_zip = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip"));
                    let is_mod_dir = p.is_dir() && (p.join("vehicles").is_dir() || looks_like_vehicle_dir(&p));
                    if is_zip || is_mod_dir {
                        match self.vfs.mount(&p) {
                            Ok(n) => added += n,
                            Err(e) => log::warn!("vehicle mod {}: {e}", p.display()),
                        }
                    }
                }
            }
        } else {
            added += self.vfs.mount(path)?;
        }
        self.mounted.push(label);
        self.defs.clear();
        Ok(added)
    }

    /// Mount the places mods are kept, once: `mods/` and `vehicles/` beside the engine, the paths in
    /// `AUTBOT_VEHICLE_MODS` (separated like PATH), and BeamNG's own mods folder and installation if found.
    pub fn scan(&mut self) {
        if self.scanned {
            return;
        }
        self.scanned = true;
        let mut places: Vec<PathBuf> = vec![PathBuf::from("mods"), PathBuf::from("vehicles")];
        if let Ok(v) = std::env::var("AUTBOT_VEHICLE_MODS") {
            places.extend(std::env::split_paths(&v));
        }
        places.extend(beamng_places());
        for p in places {
            if p.exists() {
                if let Err(e) = self.mount(&p) {
                    log::warn!("vehicle mods at {}: {e}", p.display());
                }
            }
        }
    }

    /// `def` with jbeam variables set (a tuning's `vars`).
    pub fn def_with(&mut self, model: &str, config: &str, vars: &std::collections::BTreeMap<String, f64>) -> Result<Arc<VehicleDef>, String> {
        if vars.is_empty() {
            return self.def(model, config);
        }
        let key = format!("{model}|{config}|{vars:?}");
        if let Some(d) = self.defs.get(&key) {
            return Ok(d.clone());
        }
        let opts = Options { config: (!config.is_empty()).then(|| config.to_string()), vars: vars.iter().map(|(k, v)| (k.clone(), *v)).collect(), ..Default::default() };
        let d = Arc::new(assemble::assemble(&self.vfs, model, &opts)?);
        self.defs.insert(key, d.clone());
        Ok(d)
    }

    fn def(&mut self, model: &str, config: &str) -> Result<Arc<VehicleDef>, String> {
        let key = format!("{model}|{config}");
        if let Some(d) = self.defs.get(&key) {
            return Ok(d.clone());
        }
        let opts = Options { config: (!config.is_empty()).then(|| config.to_string()), ..Default::default() };
        let d = Arc::new(assemble::assemble(&self.vfs, model, &opts)?);
        self.defs.insert(key, d.clone());
        Ok(d)
    }
}

fn looks_like_vehicle_dir(p: &Path) -> bool {
    std::fs::read_dir(p).map(|rd| rd.flatten().any(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("jbeam")))).unwrap_or(false)
}

/// Where BeamNG keeps mods and its own vehicles on this machine.
fn beamng_places() -> Vec<PathBuf> {
    let mut out = vec![];
    let mut user_roots: Vec<PathBuf> = vec![];
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        user_roots.push(PathBuf::from(&l).join("BeamNG").join("BeamNG.drive"));
        user_roots.push(PathBuf::from(l).join("BeamNG.drive"));
    }
    if let Some(h) = std::env::var_os("HOME") {
        let h = PathBuf::from(h);
        user_roots.push(h.join(".local/share/BeamNG/BeamNG.drive"));
        user_roots.push(h.join(".local/share/BeamNG.drive"));
        user_roots.push(h.join("Library/Application Support/BeamNG.drive"));
    }
    for r in user_roots {
        // versioned folders (0.32, 0.33...) and "current"
        if r.join("mods").is_dir() {
            out.push(r.join("mods"));
        }
        if let Ok(rd) = std::fs::read_dir(&r) {
            let mut v: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join("mods").is_dir()).map(|p| p.join("mods")).collect();
            v.sort();
            // the newest version's mods only
            if let Some(last) = v.pop() {
                out.push(last);
            }
        }
    }
    let mut installs: Vec<PathBuf> = vec![];
    if let Ok(p) = std::env::var("BEAMNG_HOME") {
        installs.push(PathBuf::from(p));
    }
    for steam in ["C:/Program Files (x86)/Steam/steamapps/common/BeamNG.drive", "C:/Program Files/Steam/steamapps/common/BeamNG.drive", "D:/SteamLibrary/steamapps/common/BeamNG.drive", "E:/SteamLibrary/steamapps/common/BeamNG.drive"] {
        installs.push(PathBuf::from(steam));
    }
    if let Some(h) = std::env::var_os("HOME") {
        installs.push(PathBuf::from(h).join(".steam/steam/steamapps/common/BeamNG.drive"));
    }
    for i in installs {
        if i.join("content/vehicles").is_dir() {
            out.push(i);
        }
    }
    out
}

// ------------------------------------------------------------------ spawning

fn parse_paint(v: &Value) -> Option<[f32; 4]> {
    if let Some(s) = v.as_str() {
        let s = s.trim_start_matches('#');
        if s.len() == 6 {
            let c = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|x| srgb(x as f32 / 255.0));
            return Some([c(0)?, c(2)?, c(4)?, 1.0]);
        }
        return named_paint(s);
    }
    let a = v.as_array()?;
    (a.len() >= 3).then(|| [a[0].as_f64().unwrap_or(0.5) as f32, a[1].as_f64().unwrap_or(0.5) as f32, a[2].as_f64().unwrap_or(0.5) as f32, 1.0])
}

fn srgb(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn named_paint(s: &str) -> Option<[f32; 4]> {
    let c = match s.to_lowercase().as_str() {
        "red" => [0.55, 0.02, 0.02],
        "blue" => [0.02, 0.08, 0.45],
        "bayside blue" => [0.03, 0.12, 0.55],
        "black" => [0.012, 0.012, 0.014],
        "white" => [0.8, 0.8, 0.8],
        "silver" => [0.45, 0.46, 0.48],
        "grey" | "gray" => [0.18, 0.18, 0.19],
        "yellow" => [0.75, 0.55, 0.02],
        "green" => [0.03, 0.25, 0.05],
        "orange" => [0.8, 0.2, 0.01],
        "purple" => [0.2, 0.03, 0.35],
        _ => return None,
    };
    Some([c[0], c[1], c[2], 1.0])
}

/// The models the mounted mods offer: {model, name, configs, source}.
pub fn list_models(e: &mut Engine) -> Vec<Value> {
    e.vehicles.scan();
    let vfs = &e.vehicles.vfs;
    vfs.models()
        .into_iter()
        .filter(|m| m != "common")
        .filter(|m| !assemble::configs(vfs, m).is_empty() || vfs.list(&format!("vehicles/{m}")).iter().any(|f| f.ends_with(".jbeam")))
        .map(|m| {
            let info = vfs.read_text(&format!("vehicles/{m}/info.json")).ok().and_then(|t| super::jbeam::parse(&t).ok()).unwrap_or(Value::Null);
            let name = info.get("Name").and_then(|x| x.as_str()).unwrap_or(&m).to_string();
            json!({"model": m, "name": name, "brand": info.get("Brand"), "type": info.get("Type"), "configs": assemble::configs(vfs, &m), "default_config": info.get("default_pc")})
        })
        .collect()
}

/// The ground vehicles stand on: the terrain, or a drawn road where one stands above it (decks.rs).
pub(crate) fn site_ground(e: &Engine, b: usize) -> impl Fn(f64, f64) -> f64 + use<> {
    let rt = &e.cosmos.bodies[b];
    let (site, data, stamps) = (e.sites[b], rt.data.clone(), e.body_stamps[b].clone());
    let decks = (e.vehicles.decks.key.0 == b && !e.vehicles.decks.is_empty()).then(|| e.vehicles.decks.clone());
    move |x: f64, z: f64| {
        let g = data.height_dir(site.dir(x, z), &stamps) as f64;
        match decks.as_ref().and_then(|d| d.height(x, z)) {
            Some(h) => g.max(h),
            None => g,
        }
    }
}

/// Highway bridges under or near a walker at `p` (site frame): the height of the deck at that spot, if it is not overhead.
pub(crate) fn bridge_under(e: &Engine, p: DVec3) -> Option<f64> {
    let d = &e.vehicles.decks;
    (d.key.0 == e.frame_body).then(|| super::decks::from_height(p.y, || d.bridge(p.x, p.z))).flatten()
}

/// The height a car at `com` looks at (x, z) from: a bridge ahead may climb a tenth; one higher than that is overhead
/// (the car's grid is made anew every 28 m).
fn seen_from(com: DVec3, x: f64, z: f64) -> f64 {
    com.y + 0.1 * (x - com.x).hypot(z - com.z)
}

/// What the ground of a car's grid is made of: the drawn roads to the metre, open ground (the biome, the slope, the
/// wood and the snow on it) every eight.
fn under_grid(e: &Engine, b: usize, g: &Ground, com: DVec3) -> Vec<super::grip::Under> {
    use super::grip::Under;
    const STEP: usize = 8;
    let (site, set, snow) = (e.sites[b], &e.settings, e.snow_on_ground());
    let m = g.n / STEP + 1;
    let open: Vec<Under> = (0..m * m)
        .map(|k| {
            let (x, z) = (g.x0 + ((k % m) * STEP) as f64 * g.cell, g.z0 + ((k / m) * STEP) as f64 * g.cell);
            let (biome, slope, forest) = e.ground_cover(b, site.dir(x, z));
            Under::of_ground(biome, slope, forest, set.season, snow)
        })
        .collect();
    let decks = (e.vehicles.decks.key.0 == b && !e.vehicles.decks.is_empty()).then(|| &e.vehicles.decks);
    (0..g.n * g.n)
        .map(|k| {
            let (i, j) = (k % g.n, k / g.n);
            let (x, z) = (g.x0 + i as f64 * g.cell, g.z0 + j as f64 * g.cell);
            let on = |d: &super::decks::Decks| super::decks::from_height(seen_from(com, x, z), || d.height(x, z).map(|_| d.under(x, z)));
            match decks.and_then(|d| on(d)) {
                Some(u) => u,
                None => open[((j + STEP / 2) / STEP).min(m - 1) * m + ((i + STEP / 2) / STEP).min(m - 1)],
            }
        })
        .collect()
}

/// Rebuild the drawn road surfaces when the settlements change, a scene is loaded or the body in view changes.
pub fn refresh_decks(e: &mut Engine) {
    if e.vehicles.decks.key != super::decks::wanted_key(e) {
        e.vehicles.decks = Arc::new(super::decks::build(e));
    }
}

/// How much higher a car set on the ground has to go to stand on what lies there: a slab, a ramp's foot, a deck of
/// planks (a thing with a collider whose top is no more than a step up; it would start inside of it).
fn on_top(e: &Engine, fb: usize, sim: &Sim) -> f64 {
    const STEP: f64 = 0.6;
    let things = super::bodies::scenery(e, fb, sim, 0.0);
    let over = |at: DVec3, foot: f64| things.iter().filter(|t| matches!(t.what, crate::coupling::What::Entity(_))).flat_map(|t| &t.solids).filter_map(|s| s.top_at(at.x, at.z, foot + STEP)).filter(|(y, n)| n.y > 0.5 && *y < foot + STEP - 0.01).map(|(y, _)| y - foot).fold(0.0, f64::max);
    sim.wheels.iter().filter_map(|w| Some((*sim.x.get(w.def.node1)?, w.def.radius))).map(|(hub, r)| over(hub, hub.y - r)).fold(0.0, f64::max)
}

pub fn spawn(e: &mut Engine, p: &Value) -> Result<Value, String> {
    e.vehicles.scan();
    refresh_decks(e);
    let want = p.get("model").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let procedural = want == "procedural";
    let models: Vec<String> = e.vehicles.vfs.models().into_iter().filter(|m| m != "common").collect();
    if models.is_empty() && !procedural {
        return Err("no vehicle mods are mounted: put BeamNG mod zips in the engine's mods/ folder or call vehicle_mount {path}, or spawn a built-in car with model 'procedural'".into());
    }
    let model = if procedural {
        want.clone()
    } else if want.is_empty() {
        models[0].clone()
    } else {
        models.iter().find(|m| **m == want).or_else(|| models.iter().find(|m| m.contains(&want))).cloned().ok_or_else(|| format!("no vehicle model '{want}' (mounted: {})", models.join(", ")))?
    };
    let config = p.get("config").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let config = if procedural {
        if config.is_empty() { "sedan".to_string() } else { config }
    } else if config.is_empty() {
        String::new()
    } else {
        let cs = assemble::configs(&e.vehicles.vfs, &model);
        cs.iter().find(|c| **c == config).or_else(|| cs.iter().find(|c| c.contains(&config))).cloned().ok_or_else(|| format!("model '{model}' has no configuration '{config}' (configurations: {})", cs.join(", ")))?
    };
    let tuning = super::editor::spawn_tuning(p)?;
    let def = if procedural {
        let key = format!("procedural|{config}");
        match e.vehicles.defs.get(&key) {
            Some(d) => d.clone(),
            None => {
                let d = Arc::new(super::procedural::def(&config).ok_or_else(|| format!("no procedural car '{config}' (kinds: {})", super::procedural::KINDS.join(", ")))?);
                e.vehicles.defs.insert(key, d.clone());
                d
            }
        }
    } else {
        e.vehicles.def_with(&model, &config, &super::editor::spawn_vars(tuning.as_ref()))?
    };
    let fb = e.frame_body;
    let site = e.sites[fb];
    // where: [x, z] or in front of the player
    let (x, z, yaw) = match p.get("position").and_then(Value::as_array) {
        Some(a) if a.len() >= 2 => {
            let x = a[0].as_f64().unwrap_or(0.0);
            let z = if a.len() >= 3 { a[2].as_f64().unwrap_or(0.0) } else { a[1].as_f64().unwrap_or(0.0) };
            (x, z, p.get("yaw").and_then(Value::as_f64).unwrap_or(0.0))
        }
        _ => {
            let feet = site.to_local(e.player.pos);
            let (ex, _, ez) = site.axes_at(e.player.pos);
            let h = e.player.heading;
            let (hx, hz) = (h.dot(ex), h.dot(ez));
            let yaw_p = hx.atan2(-hz).to_degrees();
            (feet.x + hx * 7.0, feet.z + hz * 7.0, p.get("yaw").and_then(Value::as_f64).unwrap_or(yaw_p + 90.0))
        }
    };
    let mut paints = def.paints.clone();
    if let Some(pv) = p.get("paint") {
        let list: Vec<Value> = match pv {
            Value::Array(a) if a.first().is_some_and(|x| !x.is_number()) => a.clone(),
            other => vec![other.clone()],
        };
        let ps: Vec<[f32; 4]> = list.iter().filter_map(parse_paint).collect();
        if ps.is_empty() {
            return Err("paint: give '#rrggbb', a colour name (red, bayside blue, black, white, silver...), [r, g, b] in 0-1, or a list of those".into());
        }
        paints = ps;
    }
    if paints.is_empty() {
        paints = vec![[0.03, 0.12, 0.55, 1.0]];
    }
    let t = std::time::Instant::now();
    let (paints, finish) = super::editor::spawn_paints(tuning.as_ref(), paints);
    // (a built-in car is drawn with the meshes its kind shares until it is bent)
    let vis = if procedural { Visual::none() } else { flex::build_with(&e.vehicles.vfs, &def, &paints, &finish) };
    let build_ms = t.elapsed().as_secs_f64() * 1000.0;
    let cfg = e.vehicles.cfg.clone();
    let yaw_r = yaw.to_radians();
    let mut sim = Sim::new(&def, DVec3::new(x, 0.0, z), yaw_r, &cfg);
    // stand it on the ground (lowest node 5 cm up)
    let exact = site_ground(e, fb);
    // Traffic is put on its wheels again in the next step: for it a grid of heights under the car will do, instead of one
    // under each of its hundreds of nodes, twice (that was most of the time a new car took).
    let light = p.get("level").and_then(Value::as_str) == Some(super::levels::Level::Light.name());
    let grid = std::cell::RefCell::new(rustc_hash::FxHashMap::<(i32, i32), f64>::default());
    let ground = |x: f64, z: f64| {
        if !light {
            return exact(x, z);
        }
        const CELL: f64 = 0.75;
        let (u, v) = (x / CELL, z / CELL);
        let (i, j) = (u.floor(), v.floor());
        let at = |i: i32, j: i32| *grid.borrow_mut().entry((i, j)).or_insert_with(|| exact(i as f64 * CELL, j as f64 * CELL));
        let row = |k: i32| at(i as i32, k) * (1.0 - (u - i)) + at(i as i32 + 1, k) * (u - i);
        row(j as i32) * (1.0 - (v - j)) + row(j as i32 + 1) * (v - j)
    };
    let gap = sim.x.iter().map(|q| q.y - ground(q.x, q.z)).fold(f64::MAX, f64::min);
    sim.translate(DVec3::new(0.0, 0.05 - gap, 0.0));
    let up = on_top(e, fb, &sim);
    sim.translate(DVec3::new(0.0, up, 0.0));
    // parked: handbrake on until someone drives it
    sim.controls.handbrake = 1.0;
    let spawn_at = DVec3::new(x, 0.05 - gap + up, z);
    let id = e.vehicles.next_id;
    e.vehicles.next_id += 1;
    let mesh_name = format!("vehicle:{id}");
    let range = (!procedural).then(|| e.renderer.add_entity_mesh(&mesh_name, &vis.mesh));
    let fit = procedural.then(|| Box::new(models::Fit::new(&def)));
    let name = p.get("name").and_then(Value::as_str).map(String::from).unwrap_or_else(|| format!("{} {id}", def.name));
    let mut lv = super::levels::LevelState::new(&sim, &def, super::levels::Level::Full);
    let level = match p.get("level").and_then(Value::as_str) {
        Some(l) => Some(super::levels::Level::parse(l).ok_or_else(|| format!("level: one of {}", super::levels::LEVEL_NAMES.join(", ")))?),
        None => None,
    };
    if p.get("pin_level").and_then(Value::as_bool).unwrap_or(false) {
        lv.pinned = level;
    }
    let want_level = level.unwrap_or(super::levels::Level::Full).min(lv.max_level).max(super::levels::Level::Light);
    let _ = super::levels::transition(&mut sim, &mut lv, &def, want_level, &ground);
    let extra = Box::new(super::editor::Extra::new(&def, &sim, &vis));
    let mut out = json!({
        "id": id, "name": name, "model": model, "config": def.config, "title": def.name,
        "position": [x, spawn_at.y, z], "yaw": yaw,
        "mass_kg": def.mass().round(), "nodes": def.nodes.len(), "beams": def.beams.len(), "wheels": def.wheels.len(),
        "triangles_drawn": vis.triangles, "parts_drawn": vis.chunks.len(), "shared_model": procedural, "build_ms": build_ms.round(),
        "missing_parts": def.missing, "stand_ins": def.substitutes, "latches": def.latches, "missing_meshes": vis.missing_meshes, "missing_textures": vis.missing_textures.len(), "flexbodies_replaced": vis.placement.iter().filter(|p| p.used != "raw vertices (as BeamNG)").count(), "flexbodies_off_their_nodes": vis.placement.iter().filter(|p| p.outside_used > 0.25 || p.rebound > 0).count(),
        "level": want_level.name(),
    });
    e.vehicles.list.push(Vehicle {
        id, name, model, config: def.config.clone(), body: fb, def, sim, vis, mesh_name, range, fit, own: 0, empty: false, snow_off: 0.0, fired: vec![], spawn_at, spawn_yaw: yaw_r,
        trees: vec![], tree_age: 1e9, ground_version: 0, last_energy: 0.0, drawn_damage: 0, log: vec![], paints, extra, lv,
    });
    out["tuning"] = super::editor::on_spawn(e, id, tuning, p);
    let now = e.time;
    e.agent.emit(now, "vehicle_spawned", json!({"id": id, "model": out["model"], "config": out["config"]}));
    Ok(out)
}

pub fn remove(e: &mut Engine, id: u32) -> Result<(), String> {
    let i = e.vehicles.list.iter().position(|v| v.id == id).ok_or_else(|| format!("no vehicle {id}"))?;
    let v = e.vehicles.list.remove(i);
    if e.vehicles.driving == Some(id) {
        exit(e);
    }
    let gone: std::collections::HashSet<String> = [v.mesh_name].into_iter().collect();
    let moved = e.renderer.remove_entity_meshes(&gone);
    e.anims.remap(&moved);
    remap(&mut e.vehicles, &moved);
    Ok(())
}

/// Entity meshes were compacted: follow the ranges.
pub fn remap(vs: &mut Vehicles, moved: &HashMap<u32, MeshRange>) {
    for v in vs.list.iter_mut() {
        if let Some(r) = v.range.as_mut() {
            if let Some(n) = moved.get(&r.first_index) {
                *r = *n;
            }
        }
    }
}

// ------------------------------------------------------------------ the simulation each frame

pub fn step(e: &mut Engine, dt: f64) {
    if e.vehicles.list.is_empty() || dt <= 0.0 {
        if dt > 0.0 && crate::traffic::world::running(e) {
            refresh_decks(e);
        }
        return;
    }
    let cfg = e.vehicles.cfg.clone();
    if cfg.profile == "off" {
        return;
    }
    let t0 = std::time::Instant::now();
    refresh_decks(e);
    let fb = e.frame_body;
    let driving = e.vehicles.driving;
    let input = if e.console.open { crate::player::Input::default() } else { e.input };
    let mut list = std::mem::take(&mut e.vehicles.list);
    let mut fleet = std::mem::take(&mut e.vehicles.fleet);
    let mut events: Vec<(&'static str, Value)> = vec![];
    let mut splashes: Vec<(DVec3, f64)> = vec![];
    let mut logs: Vec<(usize, DVec3)> = vec![];
    let mut tree_hits: Vec<(crate::destruction::Found, f64, DVec3)> = vec![];
    let mut vcfgs: HashMap<u32, PhysicsCfg> = HashMap::new();
    let ground_fn = site_ground(e, fb);
    let now = e.time;
    // simulation levels: who is Full, Rigid, Light or Abstract this frame
    {
        let viewer = e.sites[fb].to_local(e.player.pos);
        // a car about to run into something that stands there: a soft body before it hits, so that it dents
        for v in list.iter_mut().filter(|v| v.body == fb && matches!(v.lv.level, super::levels::Level::Rigid | super::levels::Level::Light) && !v.lv.interact_only) {
            let (at, vel) = (v.sim.com, v.sim.com_v);
            if vel.length() > 4.0 && super::bodies::in_the_way(e, fb, at, vel, v.lv.shape.half_len(), cfg.levels.near_time) {
                v.lv.last_contact = now;
            }
        }
        let mut cars: Vec<super::levels::CarMut> = list.iter_mut().filter(|v| v.body == fb).map(|v| super::levels::CarMut { id: v.id, sim: &mut v.sim, st: &mut v.lv, def: &v.def, driven: driving == Some(v.id), cfg: None }).collect();
        for c in fleet.policy(&mut cars, viewer, &cfg.levels, &ground_fn, now) {
            events.push(("vehicle_level", json!({"id": c.id, "from": c.from.name(), "to": c.to.name(), "reason": c.reason})));
        }
    }
    for v in list.iter_mut().filter(|v| v.body == fb && v.lv.level.physical()) {
        let rt = &e.cosmos.bodies[fb];
        let site = e.sites[fb];
        let com = v.sim.com;
        // the ground under it: a grid of heights, rebuilt when the car nears its edge or the terrain changes
        let version = Arc::as_ptr(&e.body_stamps[fb]) as usize ^ (Arc::as_ptr(&e.vehicles.decks) as usize).rotate_left(17);
        if !v.sim.ground.covers(com.x, com.z, 20.0) || v.ground_version != version {
            let seen = |x: f64, z: f64| super::decks::from_height(seen_from(com, x, z), || ground_fn(x, z));
            let mut g = Ground::build(com.x, com.z, 1.0, 97, &seen);
            g.sea = rt.data.has_water.then_some(rt.data.sea_level as f64);
            g.under = under_grid(e, fb, &g, com);
            v.sim.ground = g;
            v.ground_version = version;
        }
        let wet = if e.settings.wetness >= 0.0 { crate::weather::Wetness { surface: e.settings.wetness, puddles: e.settings.wetness } } else { e.wetness.unwrap_or_default() };
        v.sim.ground.grips = super::grip::Grips::now(wet.surface as f64, wet.puddles as f64, v.sim.com_v.length()).snowed(e.snow_on_roads() as f64);
        // (what lay on it blows off a car that drives, and builds up again on one that stands)
        let quick = v.sim.com_v.length() > 3.0;
        v.snow_off += ((quick as i32 as f32) - v.snow_off) * (1.0 - (-dt as f32 / if quick { 25.0 } else { 150.0 }).exp());
        // gravity from the body's mass, and its air
        let r = rt.def.radius + com.y;
        v.sim.gravity = crate::universe::G_CONST * rt.mass * e.settings.gravity_scale as f64 / (r * r);
        v.sim.air_density = crate::physics::AIR_DENSITY * rt.def.atmosphere.clamp(0.0, 1.0) as f64 * (-(com.y.max(0.0)) / 8500.0).exp();
        // trees and collider entities nearby, refreshed a few times a second
        let speed = v.sim.com_v.length();
        v.tree_age += dt;
        let reach = 8.0 + speed * 0.5;
        if v.tree_age > 0.2 && crate::destruction::trees_soon(e, site.to_body(com), reach) {
            v.tree_age = 0.0;
            v.trees = crate::destruction::find_trees(e, site.to_body(com), reach, 48);
            v.sim.trunks = v
                .trees
                .iter()
                .enumerate()
                .map(|(i, f)| {
                    let l = site.to_local(f.pos);
                    Trunk { x: l.x, z: l.z, base: l.y, radius: f.trunk_r as f64, height: f.height as f64, id: i as u64 }
                })
                .collect();
            v.sim.trunk_hits = vec![0.0; v.sim.trunks.len()];
        }
        // entities with colliders in reach, by their real shapes, and the water here
        v.sim.near.things = super::bodies::scenery(e, fb, &v.sim, dt);
        v.sim.flood.boat = v.extra.live.tuning.water.is_some();
        v.sim.flood.water = crate::worldphys::water_at(e, fb, com, v.sim.flood.wet > 0.0);
        if driving == Some(v.id) {
            v.sim.controls = Controls {
                throttle: input.forward.max(0.0) as f64,
                brake: (-input.forward).max(0.0) as f64,
                steer: input.right.clamp(-1.0, 1.0) as f64,
                handbrake: if input.jump { 1.0 } else { 0.0 },
                clutch: 0.0,
            };
        }
        vcfgs.insert(v.id, super::editor::pre_step(v, &cfg));
    }
    // what moves by itself and is in reach: bodies (rigid.rs) and falling trees
    {
        let reach: Vec<(DVec3, DVec3, DVec3)> = list
            .iter()
            .filter(|v| v.body == fb && v.lv.level.physical())
            .map(|v| {
                let (lo, hi) = super::bodies::reach_of(&v.sim);
                (lo, hi, v.sim.com_v)
            })
            .collect();
        fleet.bodies = super::bodies::moving(e, fb, dt, &reach);
    }
    // every vehicle advances together: soft and rigid ones sub-stepped with collisions between them
    {
        let mut cars: Vec<super::levels::CarMut> = list.iter_mut().filter(|v| v.body == fb).map(|v| super::levels::CarMut { id: v.id, sim: &mut v.sim, st: &mut v.lv, def: &v.def, driven: driving == Some(v.id), cfg: vcfgs.get(&v.id) }).collect();
        for c in fleet.step(&mut cars, dt, &cfg, &ground_fn, now) {
            events.push(("vehicle_collision", json!({"a": c.a, "b": c.b, "impulse_ns": c.impulse.round(), "closing_speed_ms": (c.closing_speed * 100.0).round() / 100.0, "closing_speed_kmh": (c.closing_speed * 36.0).round() / 10.0, "position": c.position.map(|x| (x * 100.0).round() / 100.0)})));
        }
    }
    // what they hit: moving things get their share, and every entity learns how hard it was
    let mut bodies = std::mem::take(&mut fleet.bodies);
    let mut hits = super::bodies::give_back(e, fb, &mut bodies);
    crate::treefall::after_cars(e, &bodies);
    // lights, dashboard and props follow every car (editor.rs)
    for v in list.iter_mut().filter(|v| v.body == fb) {
        let vcfg = vcfgs.remove(&v.id).unwrap_or_else(|| cfg.clone());
        super::editor::post_step(v, dt, &vcfg);
    }
    for v in list.iter_mut().filter(|v| v.body == fb && v.lv.level.physical()) {
        let site = e.sites[fb];
        let com = v.sim.com;
        let speed = v.sim.com_v.length();
        hits.extend(super::bodies::static_hits(&mut v.sim, &mut logs));
        if v.sim.flood.splash > 1.5 {
            splashes.push((com, v.sim.flood.splash));
        }
        // trunks it hit hard enough: the energy goes into the tree's cut
        for (i, &j) in v.sim.trunk_hits.iter().enumerate() {
            if j > 500.0 {
                if let Some(f) = v.trees.get(i) {
                    let dir = site.to_body(com + v.sim.com_v.normalize_or_zero()) - site.to_body(com);
                    tree_hits.push((f.clone(), j, dir));
                }
            }
        }
        for h in v.sim.trunk_hits.iter_mut() {
            *h = 0.0;
        }
        for n in std::mem::take(&mut v.sim.news) {
            events.push(("vehicle_part_broken", json!({"id": v.id, "what": n})));
            if v.log.len() >= 40 {
                v.log.remove(0);
            }
            v.log.push(n);
        }
        let energy = v.sim.damage.energy;
        if energy - v.last_energy > 2000.0 {
            events.push(("vehicle_damage", json!({"id": v.id, "energy_j": (energy - v.last_energy).round(), "total_j": energy.round(), "broken_beams": v.sim.damage.broken, "deformed_beams": v.sim.deformed(), "speed": (speed * 10.0).round() / 10.0})));
            v.last_energy = energy;
        }
    }
    e.vehicles.list = list;
    e.vehicles.fleet = fleet;
    for (f, j, dir) in tree_hits {
        let _ = crate::destruction::hit_tree(e, &f, j as f32, "vehicle", Some(dir), false);
    }
    crate::worldphys::report_hits(e, hits, "vehicle");
    // (one at a time: the list of logs changes with each)
    if let Some((k, j)) = logs.into_iter().max_by(|a, b| a.1.length().total_cmp(&b.1.length())) {
        crate::treefall::loosen(e, k, j);
    }
    for (p, speed) in splashes {
        crate::worldphys::splash(e, p, speed, 3.0);
        e.agent.emit(now, "entity_splash", json!({"id": Value::Null, "speed": speed, "size": 3.0, "position": p.to_array()}));
    }
    for (k, d) in events {
        e.agent.emit(now, k, d);
    }
    super::spray::tick(e, dt);
    if let Some(id) = driving {
        chase_camera(e, id, dt);
    }
    let tm = &e.vehicles.fleet.timings;
    let (pf, pr, pc) = (tm.level_ms[0] as f32, tm.level_ms[1] as f32 + tm.level_ms[2] as f32 + tm.level_ms[3] as f32, tm.collision_ms as f32);
    e.perf.cpu("sim vehicles", t0.elapsed().as_secs_f32() * 1000.0);
    e.perf.cpu("sim vehicles soft", pf);
    e.perf.cpu("sim vehicles rigid+light", pr);
    e.perf.cpu("sim vehicle contacts", pc);
}

/// The car's frame: right, up, back (columns) and its origin, in the site frame.
fn car_frame(s: &Sim) -> (DMat3, DVec3) {
    let (fwd, up, left) = s.axes();
    (DMat3::from_cols(-left, up, -fwd), s.x[s.refn[0]])
}

fn chase_camera(e: &mut Engine, id: u32, dt: f64) {
    let Some(v) = e.vehicles.get(id) else { return };
    let site = e.sites[v.body];
    let (fwd, up, _) = v.sim.axes();
    let com = v.sim.com;
    // the camera swings round behind the car, a little behind its turning
    let flat = DVec3::new(fwd.x, 0.0, fwd.z).normalize_or(DVec3::NEG_Z);
    let moving_back = v.sim.speed() < -2.0;
    let want = if moving_back { -flat } else { flat };
    let cur = e.vehicles.cam_yaw.unwrap_or(want);
    let k = 1.0 - (-dt * 3.0).exp();
    let dir = (cur + (want - cur) * k).normalize_or(want);
    let dist = v.def.camera.get("distance").and_then(Value::as_f64).unwrap_or(5.2).clamp(2.0, 30.0);
    let height = v.def.camera.get("offset").and_then(|o| o.get("z")).and_then(Value::as_f64).unwrap_or(0.8) + 0.9;
    let body = v.body;
    e.vehicles.cam_yaw = Some(dir);
    let target = com + up * 0.6;
    let mut cam = target - dir * dist + DVec3::Y * height;
    // never under the ground
    let g = site_ground(e, body)(cam.x, cam.z);
    cam.y = cam.y.max(g + 0.5);
    let eye_h = e.player.eye_height as f64;
    let cam_b = site.to_body(cam);
    let (ex, eu, ez) = site.axes_at(cam_b);
    let to = target - cam;
    let h = DVec3::new(to.x, 0.0, to.z);
    let heading = (ex * h.x + ez * h.z).normalize_or(ex);
    e.player.up = eu;
    e.player.pos = cam_b - eu * eye_h;
    e.player.heading = heading;
    e.player.pitch = (to.y.atan2(h.length())) as f32;
    e.player.vel = DVec3::ZERO;
}

// ------------------------------------------------------------------ drawing

/// Give a built-in car a mesh of its own once it is bent (and a coarser or finer one as the viewer moves). `sent`: how
/// many of these have gone to the graphics card this frame; one is enough, unless the frame is a picture (`now`).
fn own_mesh(r: &mut crate::renderer::Renderer, v: &mut Vehicle, dent: f32, dist: f32, sent: &mut usize, now: bool) {
    let flat = v.sim.wheels.iter().any(|w| w.punctured);
    let glass = v.sim.deform.version != 0 && !v.sim.deform.fired_list().is_empty();
    if v.range.is_none() && !flat && !glass && !models::shows(&v.sim, dent) {
        return;
    }
    let want = if dist < 16.0 { 0 } else if dist > 22.0 || v.range.is_none() { 1 } else { v.own };
    if v.range.is_some() && want == v.own {
        return;
    }
    if *sent > 0 && !now {
        return;
    }
    let Some(copy) = models::copy(&v.config, want, now) else { return };
    *sent += 1;
    drop_own_mesh(r, v);
    v.vis = copy;
    v.range = Some(r.add_entity_mesh(&v.mesh_name, &v.vis.mesh));
    v.own = want;
    let s = &v.sim;
    flex::show_damage(&mut v.vis, |g| s.deform.fired(g));
}

/// Back to the meshes its kind shares.
pub fn drop_own_mesh(r: &mut crate::renderer::Renderer, v: &mut Vehicle) {
    if v.range.take().is_some() {
        // (freed ranges do not move the others)
        r.remove_entity_meshes(&std::iter::once(v.mesh_name.clone()).collect());
    }
    v.vis = Visual::none();
}

/// Put down what fell out of cars since the last frame, and draw what lies about.
fn draw_left(e: &mut Engine, b2r: DMat3, center: DVec3, fallen: Vec<(debris::Left, DVec3)>, ents: &mut Vec<EntityDraw>) {
    let fb = e.frame_body;
    if !fallen.is_empty() {
        let ground = site_ground(e, fb);
        let new: Vec<debris::Heap> = fallen.iter().map(|&(what, at)| debris::Heap { what, at: DVec3::new(at.x, ground(at.x, at.z), at.z), yaw: at.x * 7.0, body: fb, since: e.time }).collect();
        drop(ground);
        e.vehicles.left.extend(new);
        while e.vehicles.left.len() > debris::MOST {
            e.vehicles.left.pop_front();
        }
    }
    let site = e.sites[fb];
    for h in e.vehicles.left.iter().filter(|h| h.body == fb) {
        let wp = site.to_body(h.at);
        let rel = b2r * wp + center;
        if rel.length() > 70.0 {
            continue;
        }
        let (ex, eu, ez) = site.axes_at(wp);
        let rot = b2r * DMat3::from_cols(ex, eu, ez) * DMat3::from_rotation_y(h.yaw);
        let model = Mat4::from_translation(rel.as_vec3()) * Mat4::from_mat3(rot.as_mat3());
        ents.push(debris::draw(&mut e.renderer, h.what, model, e.time - h.since));
    }
}

/// Make the models of the cars that are about, and their drivers, here and now: a picture has no later frame that
/// would show them instead of their stand-ins.
pub fn finish_models(e: &mut Engine) {
    let mut kinds: Vec<usize> = e.vehicles.list.iter().filter(|v| v.fit.is_some()).map(|v| models::index(&v.config)).collect();
    kinds.extend(crate::traffic::world::kinds(e));
    kinds.extend(e.scripts.ctx.borrow().entities.iter().filter(|x| !x.hidden).filter_map(|x| x.mesh.strip_prefix(models::PARKED)).map(models::index));
    kinds.sort_unstable();
    kinds.dedup();
    if kinds.is_empty() {
        return;
    }
    models::finish(&mut e.renderer, &kinds);
    drivers::finish(&mut e.renderer);
    e.vehicles.picture = true;
}

/// Rewrite the parts that moved and add a draw for every vehicle on the body in view.
pub fn draw(e: &mut Engine, b2r: DMat3, center: DVec3, ents: &mut Vec<EntityDraw>) {
    let fb = e.frame_body;
    let site = e.sites[fb];
    let t0 = crate::perf::Stopwatch::new();
    let mut list = std::mem::take(&mut e.vehicles.list);
    let mut shared = models::Shared::now(&e.renderer);
    let under = models::Shade::now(&mut e.renderer);
    let people = drivers::People::now(&mut e.renderer);
    let mut sent = 0;
    let now = std::mem::take(&mut e.vehicles.picture);
    e.perf.cpu("cars: models", t0.ms());
    let t1 = crate::perf::Stopwatch::new();
    let mut own_ms = 0.0;
    let mut fallen = vec![];
    for v in list.iter_mut().filter(|v| v.body == fb && v.lv.level != super::levels::Level::Abstract) {
        let (f, o) = car_frame(&v.sim);
        let wp = site.to_body(o);
        let rel = (b2r * wp + center).as_vec3();
        if v.drawn_damage != v.sim.deform.version {
            v.drawn_damage = v.sim.deform.version;
            let s = &v.sim;
            flex::show_damage(&mut v.vis, |g| s.deform.fired(g));
            let fired = s.deform.fired_list();
            if let Some(fit) = &v.fit {
                let q = fit.pose(s);
                for g in fired.iter().filter(|g| !v.fired.contains(g)) {
                    fallen.extend(debris::of(&v.config, g).into_iter().map(|(what, at)| (what, q.p + q.m * at)));
                }
                v.fired = fired.clone();
            }
            v.extra.lamps.iter_mut().for_each(|l| l.broken = !l.group.is_empty() && fired.iter().any(|f| l.group.split(',').any(|g| g == f)));
        }
        let (ex, eu, ez) = site.axes_at(wp);
        let to_view = b2r * DMat3::from_cols(ex, eu, ez);
        let place = |m: DMat3, p: DVec3| Mat4::from_translation((to_view * (p - o)).as_vec3() + rel) * Mat4::from_mat3((to_view * m).as_mat3());
        let pose = v.fit.as_ref().map(|fit| fit.pose(&v.sim));
        if let Some(q) = &pose {
            let t = crate::perf::Stopwatch::new();
            own_mesh(&mut e.renderer, v, q.dent, rel.length(), &mut sent, now);
            own_ms += t.ms();
            if f.y_axis.y > 0.8 && v.sim.wheels.iter().any(|w| w.contacts > 0) {
                let (m, p) = models::standing(&v.sim, q);
                ents.extend(under.draw(models::index(&v.config), place(m, p), rel.length()));
            }
        }
        // a traffic car's driver (a wreck stands empty, and so does a parked car)
        if let (Some(q), Some(id), true) = (&pose, v.name.strip_prefix("traffic:").and_then(|n| n.parse::<u64>().ok()), models::seen_into(models::index(&v.config), models::level(rel.length()))) {
            if v.range.is_none() && !v.empty {
                if let Some(d) = people.draw(models::index(&v.config), id, place(q.m, q.p)) {
                    e.movers.track(Key::Part(v.id, u8::MAX), &d, b2r, center);
                    ents.push(d);
                }
            }
        }
        let paint = paint_of(v);
        if v.range.is_none() {
            let (Some(q), true) = (&pose, rel.length() < 5000.0) else { continue };
            let (kind, lod) = (models::index(&v.config), models::level(rel.length()));
            // (far off the wheels go with the body)
            let part = if lod + 1 < models::LEVELS { models::Part::Body } else { models::Part::Whole };
            if let Some(mesh) = shared.get(&mut e.renderer, kind, part, lod) {
                let d = paint.draw(mesh, place(q.m, q.p));
                e.movers.track(Key::Vehicle(v.id), &d, b2r, center);
                ents.push(d);
            }
            if part == models::Part::Body {
                if let Some(mesh) = shared.get(&mut e.renderer, kind, models::Part::Wheel, lod) {
                    for (i, (m, p)) in v.sim.wheels.iter().filter_map(|w| models::wheel(&v.sim, &w.def)).enumerate() {
                        let d = paint.draw(mesh, place(m, p));
                        e.movers.track(Key::Part(v.id, i as u8), &d, b2r, center);
                        ents.push(d);
                    }
                }
            }
        }
    }
    e.perf.cpu("cars: list", t1.ms() - own_ms);
    e.perf.cpu("cars: bent ones", own_ms);
    let t1 = crate::perf::Stopwatch::new();
    // the shapes of the cars with a mesh of their own, on the frame's own threads (never rayon's shared ones, see
    // `frame_pool`)
    type Shown = (Vec<(u32, Vec<crate::treegen::Vertex>)>, Option<EntityDraw>);
    let one = |v: &mut Vehicle| -> Option<Shown> {
        let range = v.range.filter(|_| v.body == fb && v.lv.level != super::levels::Level::Abstract)?;
        let (f, o) = car_frame(&v.sim);
        let ft = f.transpose();
        let wp = site.to_body(o);
        let rel = (b2r * wp + center).as_vec3();
        let local: Vec<Vec3> = v.sim.x.iter().map(|x| (ft * (*x - o)).as_vec3()).collect();
        // (turning wheels of a car that is only rolling along are not worth a buffer write once they are a few pixels
        // across)
        let wheels = rel.length() < 70.0 || v.lv.level == super::levels::Level::Full;
        let changed = flex::update_of(&mut v.vis, &local, 0.0008, |n| wheels || !n.starts_with("wheel "));
        if rel.length() > 5000.0 {
            return Some((changed, None));
        }
        let (ex, eu, ez) = site.axes_at(wp);
        let model = Mat4::from_translation(rel) * Mat4::from_mat3((b2r * DMat3::from_cols(ex, eu, ez) * f).as_mat3());
        let mut d = paint_of(v).draw(range, model);
        if v.fit.is_none() {
            // (a mod's materials carry their own colours)
            d.gpu.color = [1.0, 1.0, 1.0, d.gpu.color[3]];
            d.gpu.shade = [0.0; 4];
        }
        Some((changed, Some(d)))
    };
    let shown: Vec<Option<Shown>> = if list.iter().all(|v| v.range.is_none()) {
        vec![]
    } else {
        crate::engine::frame_pool().install(|| {
            use rayon::prelude::*;
            list.par_iter_mut().map(one).collect()
        })
    };
    for (v, shown) in list.iter().zip(shown) {
        let (Some(range), Some((changed, draw))) = (v.range, shown) else { continue };
        for (first, verts) in changed {
            let r = MeshRange { first_index: range.first_index, index_count: 0, base_vertex: range.base_vertex + first as i32, radius: range.radius };
            e.renderer.write_entity_vertices(r, &verts);
        }
        if let Some(d) = draw {
            e.movers.track(Key::Vehicle(v.id), &d, b2r, center);
            ents.push(d);
        }
    }
    e.perf.cpu("cars: shapes", t1.ms());
    e.vehicles.list = list;
    draw_left(e, b2r, center, fallen, ents);
    e.perf.cpu("bf cars", t0.ms());
}

fn paint_of(v: &Vehicle) -> models::Paint {
    let who = v.name.strip_prefix("traffic:").and_then(|n| n.parse().ok()).unwrap_or(v.id as u64 + 7);
    // (a traffic car with somebody in it was on the road before it came into view)
    let off = if v.name.starts_with("traffic:") && !v.empty { 1.0 } else { v.snow_off };
    models::Paint { snow_off: off, ..models::Paint::of([v.paints[0][0], v.paints[0][1], v.paints[0][2]], super::editor::lamp_mask(v), who) }
}

// ------------------------------------------------------------------ driving

pub fn enter(e: &mut Engine, id: Option<u32>) -> Result<u32, String> {
    let id = match id {
        Some(i) => i,
        None => {
            let site = e.sites[e.frame_body];
            let me = site.to_local(e.player.pos);
            e.vehicles
                .list
                .iter()
                .filter(|v| v.body == e.frame_body)
                .min_by(|a, b| a.sim.com.distance(me).total_cmp(&b.sim.com.distance(me)))
                .filter(|v| v.sim.com.distance(me) < 12.0)
                .map(|v| v.id)
                .ok_or("no vehicle within 12 m: spawn one with vehicle_spawn, or pass its id")?
        }
    };
    if e.vehicles.get(id).is_none() {
        return Err(format!("no vehicle {id}"));
    }
    e.vehicles.driving = Some(id);
    e.vehicles.cam_yaw = None;
    e.player.mode = crate::player::Mode::Walk;
    Ok(id)
}

pub fn exit(e: &mut Engine) {
    let Some(id) = e.vehicles.driving.take() else { return };
    if let Some(v) = e.vehicles.get(id) {
        // step out on the driver's side
        let (_, _, left) = v.sim.axes();
        let mut p = v.sim.com + DVec3::new(left.x, 0.0, left.z).normalize_or(DVec3::X) * 1.8;
        let b = v.body;
        p.y = site_ground(e, b)(p.x, p.z) + 0.05;
        let site = e.sites[b];
        let pb = site.to_body(p);
        e.player.pos = pb;
        e.player.up = site.axes_at(pb).1;
        e.player.pitch = 0.0;
    }
    if let Some(v) = e.vehicles.get_mut(id) {
        v.sim.controls = Controls { brake: 0.0, handbrake: 1.0, ..Default::default() };
    }
}

// ------------------------------------------------------------------ state

pub fn state(v: &Vehicle) -> Value {
    let s = &v.sim;
    let a = &s.drivetrain.applied;
    let (fwd, up, _) = s.axes();
    let heading = fwd.x.atan2(-fwd.z).to_degrees().rem_euclid(360.0);
    let pitch = fwd.y.clamp(-1.0, 1.0).asin().to_degrees();
    let roll = (-s.axes().2.y).clamp(-1.0, 1.0).asin().to_degrees();
    let mut out = json!({
        "id": v.id, "name": v.name, "model": v.model, "config": v.config,
        "position": ([s.com.x, s.com.y, s.com.z].map(|x| (x * 100.0).round() / 100.0)),
        "heading": heading.round(), "pitch": pitch.round(), "roll": roll.round(), "upside_down": up.y < 0.0,
        "speed_ms": (s.speed() * 100.0).round() / 100.0, "speed_kmh": (s.speed() * 3.6 * 10.0).round() / 10.0,
        // (along the nose and over the ground: a car that slides or rolls sideways has little of the first)
        "ground_speed_kmh": (s.com_v.x.hypot(s.com_v.z) * 36.0).round() / 10.0, "reversing": a.gear < 0 && s.speed() < -0.5,
        "gear": a.gear, "rpm": a.rpm.round(), "throttle": a.throttle, "brake": a.brake, "clutch": (a.clutch * 100.0).round() / 100.0,
        "steering": (s.steer_now * 100.0).round() / 100.0, "tcs_active": a.tcs,
        "controls": s.controls,
        "wheels": s.wheels.iter().map(|w| json!({"name": w.def.name, "on_ground": w.contacts > 0, "load_n": w.load.round(), "slip": (w.slip * 100.0).round() / 100.0, "surface": s.ground.under(s.x[w.def.node1].x, s.x[w.def.node1].z).name(), "rpm": (w.omega * 60.0 / std::f64::consts::TAU).round(), "punctured": w.punctured, "axle_broken": w.broken_axle, "brake_temp_c": w.aid.temp.round(), "abs_active": w.aid.abs_active})).collect::<Vec<_>>(),
        "damage": {"energy_j": s.damage.energy.round(), "broken_beams": s.damage.broken, "deformed_beams": s.deformed(), "broken_groups": s.damage.groups, "punctured": s.damage.punctured},
        "events": v.log, "powertrain": s.drivetrain.report(), "esc_active": s.aids.esc_active, "deform_groups_fired": s.deform.fired_list(),
        "in_water": s.flood.wet > 0.3 || s.flood.boat && s.ground.sea.is_some_and(|sea| s.com.y < sea),
        "water": {"submerged": (s.flood.wet * 100.0).round() / 100.0, "flooded": (s.flood.flooded() * 100.0).round() / 100.0, "engine_drowned": s.flood.stalled},
        "level": v.lv.level.name(), "level_reason": v.lv.reason, "level_pinned": v.lv.pinned.map(|l| l.name()),
        "path": v.lv.path.as_ref().map(|p| json!({"points": p.points.len(), "length_m": p.length().round(), "progress_m": v.lv.progress.round(), "target_speed_ms": v.lv.target_speed, "autopilot": v.lv.autopilot})),
    });
    super::editor::extend_state(v, &mut out);
    out
}

fn id_of(e: &Engine, p: &Value) -> Result<u32, String> {
    if let Some(i) = p.get("id").and_then(Value::as_u64) {
        return Ok(i as u32);
    }
    if let Some(d) = e.vehicles.driving {
        return Ok(d);
    }
    match e.vehicles.list.len() {
        0 => Err("no vehicles: spawn one with vehicle_spawn".into()),
        1 => Ok(e.vehicles.list[0].id),
        _ => Err(format!("several vehicles: pass id ({})", e.vehicles.list.iter().map(|v| v.id.to_string()).collect::<Vec<_>>().join(", "))),
    }
}

// ------------------------------------------------------------------ tools

fn t_list(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    let models = list_models(e);
    Ok(json!({"models": models, "mounted": e.vehicles.mounted, "spawned": e.vehicles.list.iter().map(|v| json!({"id": v.id, "name": v.name, "model": v.model, "config": v.config})).collect::<Vec<_>>(), "driving": e.vehicles.driving}))
}

fn t_mount(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let path = p.get("path").and_then(Value::as_str).ok_or("path is required")?;
    let path = crate::agent::check_path(path, None).map_err(|m| format!("vehicle_mount: {m}"))?;
    e.vehicles.scan();
    let n = e.vehicles.mount(&path)?;
    let models = list_models(e);
    Ok(json!({"files_added": n, "models": models}))
}

fn t_spawn(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let out = spawn(e, p)?;
    if p.get("drive").and_then(Value::as_bool).unwrap_or(false) {
        enter(e, out["id"].as_u64().map(|x| x as u32))?;
    }
    Ok(out)
}

fn t_info(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let v = e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let d = &v.def;
    let [p, t] = v.sim.drivetrain.peaks();
    let power = json!({"kw": (p.0 / 1000.0).round(), "ps": (p.0 / 735.5).round(), "rpm": p.1.round()});
    let torque = json!({"nm": t.0.round(), "rpm": t.1.round()});
    Ok(json!({
        "id": id, "title": d.name, "model": d.model, "config": d.config, "mass_kg": d.mass().round(),
        "nodes": d.nodes.len(), "beams": d.beams.len(), "hydros": d.hydros.len(), "torsion_bars": d.torsion.len(), "triangles": d.triangles.len(),
        "wheels": d.wheels.iter().map(|w| json!({"name": w.name, "radius": w.radius, "width": w.width, "pressure_psi": w.pressure_psi, "brake_torque": w.brake_torque})).collect::<Vec<_>>(),
        "powertrain": d.devices.iter().map(|x| format!("{} {} <- {}", x.kind, x.name, x.input)).collect::<Vec<_>>(),
        "engine": {"idle_rpm": v.sim.drivetrain.idle_rpm, "max_rpm": v.sim.drivetrain.max_rpm, "gears": v.sim.drivetrain.top_gear(),
            "peak_power": power, "peak_torque": torque, "boost_limit_psi": v.sim.drivetrain.boost_limit()},
        "parts": d.parts.iter().map(|(s, p)| format!("{s}: {p}")).collect::<Vec<_>>(),
        "ignored_sections": d.ignored.iter().map(|(k, n)| json!({"section": k, "parts": n})).collect::<Vec<_>>(), "suspension": v.lv.rig.as_deref(),
        "missing_parts": d.missing, "stand_ins": d.substitutes, "warnings": d.warnings.iter().take(40).collect::<Vec<_>>(),
        "drawn": {"triangles": v.vis.triangles, "parts": v.vis.chunks.len(), "missing_meshes": v.vis.missing_meshes, "missing_textures": v.vis.missing_textures,
            // flexbodies whose vertices did not sit among their nodes as BeamNG reads them (flex::place_flexbody)
            "flexbody_placement": v.vis.placement, "flexbodies_off_their_nodes": v.vis.placement.iter().filter(|p| p.outside_used > 0.25 || p.rebound > 0).map(|p| format!("{} ({}): {:.0}% of its vertices outside its nodes' box, {} of {} bound to other nodes (none of its groups' nodes near), largest bind coefficient {:.1}", p.mesh, p.part, p.outside_used * 100.0, p.rebound, p.vertices, p.max_coefficient)).collect::<Vec<_>>()},
        "solver": v.sim.report(),
    }))
}

fn t_state(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if p.get("id").is_none() && e.vehicles.driving.is_none() && e.vehicles.list.len() != 1 {
        return Ok(json!({"vehicles": e.vehicles.list.iter().map(state).collect::<Vec<_>>(), "driving": e.vehicles.driving}));
    }
    let id = id_of(e, p)?;
    let v = e.vehicles.get(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let mut s = state(v);
    s["driven_by_player"] = json!(e.vehicles.driving == Some(id));
    Ok(s)
}

fn t_control(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    if e.vehicles.driving == Some(id) && p.get("id").is_some() {
        // an agent steering the player's car takes it over
        e.vehicles.driving = None;
    }
    let v = e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let c = &mut v.sim.controls;
    let g = |k: &str| p.get(k).and_then(Value::as_f64);
    if let Some(x) = g("throttle") { c.throttle = x.clamp(0.0, 1.0); }
    if let Some(x) = g("brake") { c.brake = x.clamp(0.0, 1.0); }
    if let Some(x) = g("steer") { c.steer = x.clamp(-1.0, 1.0); }
    if let Some(x) = g("handbrake") {
        c.handbrake = x.clamp(0.0, 1.0);
    } else if g("throttle").is_some_and(|t| t > 0.0) {
        // driving off releases the parking brake
        c.handbrake = 0.0;
    }
    if let Some(x) = g("clutch") { c.clutch = x.clamp(0.0, 1.0); }
    super::editor::control(v, p)?;
    if let Some(on) = p.get("ignition").and_then(Value::as_bool) {
        if let Some(e) = v.sim.drivetrain.engine.as_mut() {
            e.key(on);
        }
    }
    if let Some(on) = p.get("nitrous").and_then(Value::as_bool) {
        match v.sim.drivetrain.engine.as_mut().and_then(|e| e.n2o.as_mut()) {
            Some(n) => n.armed = on,
            None => return Err("this vehicle has no nitrous system".into()),
        }
    }
    if let Some(r) = p.get("range").and_then(Value::as_str) {
        if !v.sim.drivetrain.set_range(r == "low") {
            return Err("this vehicle has no range box".into());
        }
    }
    if let Some(gear) = p.get("gear") {
        match gear {
            Value::String(s) if s == "auto" => v.sim.drivetrain.shift(None),
            Value::String(s) if s == "R" || s == "r" => v.sim.drivetrain.shift(Some(-1)),
            Value::String(s) if s == "N" || s == "n" => v.sim.drivetrain.shift(Some(0)),
            Value::Number(n) => v.sim.drivetrain.shift(Some(n.as_i64().unwrap_or(0) as i32)),
            _ => return Err("gear: a number (-1 reverse, 0 neutral, 1..), 'R', 'N' or 'auto'".into()),
        }
    }
    Ok(json!({"id": id, "controls": v.sim.controls}))
}

fn t_drive(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if p.get("exit").and_then(Value::as_bool).unwrap_or(false) {
        exit(e);
        return Ok(json!({"driving": null}));
    }
    let id = enter(e, p.get("id").and_then(Value::as_u64).map(|x| x as u32))?;
    Ok(json!({"driving": id, "controls": "W/S throttle and brake (S at a standstill reverses), A/D steer, Space handbrake, V get out, R reset"}))
}

fn t_reset(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let fb = e.frame_body;
    let ground = site_ground(e, fb);
    let here = p.get("here").and_then(Value::as_bool).unwrap_or(true);
    let v = e.vehicles.list.iter_mut().find(|v| v.id == id).ok_or_else(|| format!("no vehicle {id}"))?;
    // repaired, upright, where it is now (or where it was spawned)
    let (at, yaw) = if here {
        let (fwd, _, _) = v.sim.axes();
        (DVec3::new(v.sim.com.x, 0.0, v.sim.com.z), fwd.x.atan2(-fwd.z))
    } else {
        (v.spawn_at, v.spawn_yaw)
    };
    v.sim.repair(DVec3::new(at.x, 0.0, at.z), yaw);
    let gap = v.sim.x.iter().map(|q| q.y - ground(q.x, q.z)).fold(f64::MAX, f64::min);
    v.sim.translate(DVec3::new(0.0, 0.05 - gap, 0.0));
    v.sim.drivetrain.shift(None);
    v.last_energy = 0.0;
    v.sim.news.clear();
    v.log.clear();
    super::levels::resync(&mut v.sim, &mut v.lv, &v.def, &ground);
    for c in v.vis.chunks.iter_mut() {
        c.dirty = true;
    }
    v.fired.clear();
    if v.fit.is_some() {
        drop_own_mesh(&mut e.renderer, v);
    }
    Ok(json!({"id": id, "repaired": true}))
}

fn t_remove(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if p.get("all").and_then(Value::as_bool).unwrap_or(false) {
        let ids: Vec<u32> = e.vehicles.list.iter().map(|v| v.id).collect();
        for id in &ids {
            remove(e, *id)?;
        }
        return Ok(json!({"removed": ids}));
    }
    let id = id_of(e, p)?;
    remove(e, id)?;
    Ok(json!({"removed": [id]}))
}

pub fn describe_physics(e: &Engine) -> Value {
    let profiles: Vec<Value> = PROFILES.iter().map(|n| json!({"name": n, "settings": PhysicsCfg::profile(n), "about": profile_about(n)})).collect();
    json!({"active": e.vehicles.cfg, "about": profile_about(&e.vehicles.cfg.profile), "profiles": profiles})
}

pub fn profile_about(n: &str) -> &'static str {
    match n {
        "softbody" => "BeamNG-style: every node and beam simulated at 2000 Hz, panels dent, parts bend and snap off, tyres can burst",
        "durable" => "the same handling and suspension, but nothing dents or breaks",
        "arcade" => "no damage, more grip, traction control and ABS",
        "off" => "vehicles are not simulated (they stay where they are)",
        _ => "",
    }
}

fn t_physics(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut cfg = match p.get("profile").and_then(Value::as_str) {
        Some(n) => PhysicsCfg::profile(n).ok_or_else(|| format!("unknown profile '{n}' (profiles: {})", PROFILES.join(", ")))?,
        None => e.vehicles.cfg.clone(),
    };
    let b = |k: &str| p.get(k).and_then(Value::as_bool);
    let f = |k: &str| p.get(k).and_then(Value::as_f64);
    if let Some(x) = b("damage") { cfg.damage = x; }
    if let Some(x) = b("breaking") { cfg.breaking = x; }
    for (k, v) in [("esc", &mut cfg.esc), ("mod_aids", &mut cfg.mod_aids), ("brake_fade", &mut cfg.brake_fade), ("engine_damage", &mut cfg.engine_damage), ("engine_stall", &mut cfg.engine_stall), ("fuel_use", &mut cfg.fuel_use)] {
        if let Some(x) = b(k) {
            *v = x;
        }
    }
    if let Some(x) = f("damage_scale") { cfg.damage_scale = x; }
    if let Some(x) = f("grip") { cfg.grip = x; }
    if let Some(x) = b("abs") { cfg.abs = x; }
    if let Some(x) = b("tcs") { cfg.tcs = x; }
    if let Some(x) = b("auto_gearbox") { cfg.auto_gearbox = x; }
    if let Some(x) = b("steering_assist") { cfg.steering_assist = x; }
    if let Some(x) = f("ground_friction") { cfg.ground_friction = x; }
    if let Some(x) = f("aero") { cfg.aero = x; }
    if let Some(x) = f("rate") { cfg.rate = x; }
    e.vehicles.cfg = cfg;
    Ok(describe_physics(e))
}

fn t_describe_physics(e: &mut Engine, _p: &Value) -> Result<Value, String> {
    Ok(describe_physics(e))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, boolean, int, num, obj, string, vec2, Tool};
    vec![
        Tool::new("vehicle_list", "vehicles", "Vehicle models the mounted BeamNG mods offer (with their configurations) and the vehicles spawned. Mods are found in mods/ and vehicles/ beside the engine, BeamNG's own mods folder and a BeamNG installation (for the stock parts mods use).")
            .returns("{models: [{model, name, brand, type, configs, default_config}], mounted, spawned, driving}")
            .run(t_list),
        Tool::new("vehicle_mount", "vehicles", "Mount BeamNG content: a mod .zip, an unpacked vehicle folder, a folder of mods, or a BeamNG installation folder (its content/vehicles supplies the stock parts, tyres and textures mods rely on).")
            .param(string("path", "File or folder on this machine.").req())
            .returns("{files_added, models}")
            .run(t_mount),
        Tool::new("vehicle_spawn", "vehicles", "Spawn a BeamNG vehicle from a mounted mod, assembled from its parts and configuration and simulated as a soft body (nodes and beams) under the vehicle physics profile. Default: the first model, its default configuration, 7 m in front of the player.")
            .param(string("model", "Model folder name (e.g. r34kovl); a part of the name is enough. 'procedural' spawns a built-in car (config sedan, estate, hatch, suv, pickup, classic, vintage, delivery, van, bus or omnibus; no mod needed; a soft body like the mods, with crash damage)."))
            .param(string("config", "Configuration (.pc) name; a part is enough. Default: the model's default. For model 'procedural': sedan, estate, hatch, suv, pickup, classic, vintage, delivery, van, bus or omnibus."))
            .param(vec2("position", "[x, z] in the site frame (height comes from the ground)."))
            .param(num("yaw", "Heading in degrees (0 north, 90 east).").range(-720.0, 720.0))
            .param(any("paint", "'#rrggbb', a colour name, [r, g, b] (0-1, linear) or a list of up to three of those (paints 1-3). Default: the configuration's."))
            .param(string("name", "A name for it."))
            .param(boolean("drive", "Put the player in the driver's seat."))
            .param(any("tuning", "A saved tuning's name (tunings/<name>.json) or a tuning object (see vehicle_tune)."))
            .param(obj("lights", "Light switches to start with: {headlights, indicator, hazards, fog}."))
            .param(string("level", "Simulation level to start at: full (soft body), rigid or light (abstract needs a path: use set_vehicle_level after vehicle_path). The level policy may change it unless pin_level.").choices(&["full", "rigid", "light"]))
            .param(boolean("pin_level", "Keep the given level: the level policy leaves this vehicle alone."))
            .returns("{id, name, model, config, title, position, yaw, mass_kg, nodes, beams, wheels, triangles_drawn, parts_drawn, build_ms, missing_parts, stand_ins, latches, missing_meshes, missing_textures, flexbodies_replaced, flexbodies_off_their_nodes, level}")
            .run(t_spawn),
        Tool::new("vehicle_info", "vehicles", "What a spawned vehicle is made of: nodes, beams, wheels, powertrain, parts, which stock parts were missing and what stood in for them, what could not be drawn, and flexbodies whose meshes did not sit among their nodes as read (drawn.flexbody_placement: the share of vertices outside, the reading used, the jbeam placement, the Collada file).")
            .param(int("id", "Vehicle id (default: the one driven, or the only one)."))
            .run(t_info),
        Tool::new("vehicle_state", "vehicles", "Speed, gear, rpm, controls, wheels (load, slip, on the ground), orientation, damage (energy absorbed, beams bent and broken, parts fallen off, flat tyres), simulation level (and why) and path progress.")
            .param(int("id", "Vehicle id (default: the one driven, or the only one; with several and none driven, all of them)."))
            .run(t_state),
        Tool::new("vehicle_control", "vehicles", "Drive a vehicle as an agent: pedals, steering and gear. Values stay until changed. Controlling the player's car takes it over.")
            .param(int("id", "Vehicle id."))
            .param(num("throttle", "0-1.").range(0.0, 1.0))
            .param(num("brake", "0-1. Held at a standstill with automatic gears, it selects reverse and the car backs away: to keep it standing use handbrake 1. Time also runs between calls unless the engine is paused.").range(0.0, 1.0))
            .param(num("steer", "-1 (left) to 1 (right).").range(-1.0, 1.0))
            .param(num("handbrake", "0-1.").range(0.0, 1.0))
            .param(num("clutch", "0-1 (1 = pedal down); 0 lets the automatic clutch work.").range(0.0, 1.0))
            .param(any("gear", "-1 / 'R' reverse, 0 / 'N' neutral, 1.. a gear (manual from then on), 'auto' automatic."))
            .param(boolean("ignition", "false switches the engine off; true starts it (the starter runs for a second)."))
            .param(boolean("nitrous", "Arm the nitrous (if fitted): it sprays at full throttle."))
            .param(string("range", "Range box: high or low.").choices(&["high", "low"]))
            .param(any("headlights", "off, parking, low, high, or true/false (see vehicle_lights)."))
            .param(boolean("high_beam", "High beam on or off."))
            .param(any("indicator", "left, right or off."))
            .param(boolean("hazards", "Hazard lights."))
            .param(boolean("fog_lights", "Fog lights."))
            .param(num("pitch", "Aircraft profile: elevator, -1 (nose down) to 1 (nose up).").range(-1.0, 1.0))
            .param(num("roll", "Aircraft profile: ailerons, -1 (roll left) to 1 (roll right).").range(-1.0, 1.0))
            .param(num("yaw", "Aircraft profile: rudder, -1 (left) to 1 (right).").range(-1.0, 1.0))
            .returns("{id, controls}")
            .run(t_control),
        Tool::new("vehicle_drive", "vehicles", "Put the player in the driver's seat of a vehicle (the nearest within 12 m by default) with a chase camera, or get out with exit. Keys: W/S throttle and brake, A/D steer, Space handbrake, V in and out, R reset.")
            .param(int("id", "Vehicle id."))
            .param(boolean("exit", "Get out."))
            .run(t_drive),
        Tool::new("vehicle_reset", "vehicles", "Repair a vehicle (every dent and break undone) and stand it upright where it is, or where it was spawned with here: false.")
            .param(int("id", "Vehicle id."))
            .param(boolean("here", "true (default): where it is; false: where it was spawned."))
            .run(t_reset),
        Tool::new("vehicle_remove", "vehicles", "Remove a vehicle, or all of them.")
            .param(int("id", "Vehicle id."))
            .param(boolean("all", "Every vehicle."))
            .run(t_remove),
        Tool::new("set_vehicle_physics", "vehicles", "Choose how vehicles behave in this game: profile softbody (BeamNG-like: dents, bending, parts breaking off, burst tyres), durable (same handling, no damage), arcade (no damage, more grip, assists) or off; and/or change any field.")
            .param(string("profile", "softbody, durable, arcade or off.").choices(PROFILES))
            .param(boolean("damage", "Beams bend for good when pushed past their limit (dents)."))
            .param(boolean("breaking", "Beams snap (parts come off, wheels break away)."))
            .param(num("damage_scale", "Multiplies the force it takes to dent and to break: 2 = twice as tough.").range(0.01, 100.0))
            .param(num("grip", "Multiplies tyre friction.").range(0.1, 5.0))
            .param(boolean("abs", "Anti-lock brakes."))
            .param(boolean("tcs", "Traction control."))
            .param(boolean("esc", "Stability control: brakes single wheels to hold the yaw rate the steering asks for."))
            .param(boolean("mod_aids", "Anti-lock only on wheels the mod gives it to (enableABS); false: abs counts for every wheel."))
            .param(boolean("brake_fade", "Brakes heat up and fade, where the mod has brake thermals."))
            .param(boolean("engine_damage", "Engine, turbo, radiator and shafts can be damaged by over-revving, too much torque, heat and crashes."))
            .param(boolean("engine_stall", "An engine dragged below its idle stalls."))
            .param(boolean("fuel_use", "Fuel is burnt and runs out."))
            .param(boolean("auto_gearbox", "Automatic gear changes."))
            .param(boolean("steering_assist", "Less steering lock and slower steering at speed (as BeamNG does for keyboards)."))
            .param(num("ground_friction", "Multiplies the grip of every surface (asphalt, gravel, grass, snow, wet roads... each have their own; 1 = realistic).").range(0.01, 3.0))
            .param(num("aero", "Multiplies air drag and lift.").range(0.0, 10.0))
            .param(num("rate", "Simulation steps per second (2000 like BeamNG).").range(500.0, 8000.0))
            .run(t_physics),
        Tool::new("describe_vehicle_physics", "vehicles", "The active vehicle physics profile and every profile with its settings.")
            .run(t_describe_physics),
    ]
    .into_iter()
    .chain(super::editor::tools())
    .chain(super::fleet::tools())
    .collect()
}

/// Console: `vehicles`, `car [model] [config]`, `drive`, `exitcar`, `carreset`, `carphysics <profile>`.
pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "vehicles" | "cars" => {
            let m = list_models(e);
            Ok(m.iter().map(|x| format!("{} ({}): {}", x["model"].as_str().unwrap_or(""), x["name"].as_str().unwrap_or(""), x["configs"].as_array().map(|a| a.len()).unwrap_or(0))).collect::<Vec<_>>().join("\n") + format!("\nspawned: {}", e.vehicles.list.len()).as_str())
        }
        "car" | "spawncar" => {
            let mut p = json!({"drive": true});
            if let Some(m) = args.first() {
                p["model"] = json!(m);
            }
            if args.len() > 1 {
                p["config"] = json!(args[1..].join(" "));
            }
            let r = spawn(e, &p)?;
            let id = r["id"].as_u64().unwrap_or(0) as u32;
            enter(e, Some(id))?;
            Ok(format!("{} ({} kg, {} nodes, {} beams): you are driving it. W/S, A/D, Space handbrake, V out, R reset", r["title"].as_str().unwrap_or(""), r["mass_kg"], r["nodes"], r["beams"]))
        }
        "drive" | "vehicle" => {
            // in third person the character walks to the door, gets in and out (src/interact/)
            if e.vehicles.driving.is_some() && crate::interact::vehicle_exit(e) {
                return Ok("getting out".into());
            }
            if e.vehicles.driving.is_none()
                && let Some(r) = crate::interact::vehicle_enter(e) {
                    return r;
                }
            if e.vehicles.driving.is_some() {
                exit(e);
                Ok("out of the vehicle".into())
            } else {
                let id = enter(e, None)?;
                Ok(format!("driving vehicle {id}"))
            }
        }
        "exitcar" => {
            exit(e);
            Ok("out of the vehicle".into())
        }
        "carreset" | "resetcar" => {
            let r = t_reset(e, &json!({}))?;
            Ok(format!("vehicle {} repaired", r["id"]))
        }
        "carphysics" => {
            let mut p = json!({});
            if let Some(n) = args.first() {
                p["profile"] = json!(n);
            }
            let r = t_physics(e, &p)?;
            Ok(format!("vehicle physics: {} ({})", r["active"]["profile"].as_str().unwrap_or(""), r["about"].as_str().unwrap_or("")))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

/// Saved with scenes: the profile and the vehicles (model, config, paint, where they are).
pub fn save(e: &Engine) -> Value {
    json!({
        "physics": e.vehicles.cfg,
        "mounted": e.vehicles.mounted,
        // traffic cars are not saved: the traffic manager (src/traffic/) makes its own again
        "list": e.vehicles.list.iter().filter(|v| !v.name.starts_with("traffic:")).map(|v| {
            let (fwd, _, _) = v.sim.axes();
            let mut o = json!({"model": v.model, "config": v.config, "name": v.name, "paint": v.paints.iter().map(|p| [p[0], p[1], p[2]]).collect::<Vec<_>>(), "position": [v.sim.com.x, v.sim.com.z], "yaw": fwd.x.atan2(-fwd.z).to_degrees(), "level": v.lv.pinned.map(|l| l.name()), "pin_level": v.lv.pinned.is_some()});
            super::editor::save_vehicle(v, &mut o);
            o
        }).collect::<Vec<_>>(),
    })
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    if let Some(c) = v.get("physics") {
        if let Ok(cfg) = serde_json::from_value::<PhysicsCfg>(c.clone()) {
            e.vehicles.cfg = cfg;
        }
    }
    if let Some(m) = v.get("mounted").and_then(Value::as_array) {
        for p in m.iter().filter_map(Value::as_str) {
            let _ = e.vehicles.mount(Path::new(p));
        }
    }
    let ids: Vec<u32> = e.vehicles.list.iter().map(|v| v.id).collect();
    for id in ids {
        remove(e, id)?;
    }
    if let Some(list) = v.get("list").and_then(Value::as_array) {
        for item in list {
            if let Err(err) = spawn(e, item) {
                e.console.print(format!("vehicle not restored: {err}"));
            }
        }
    }
    Ok(())
}
