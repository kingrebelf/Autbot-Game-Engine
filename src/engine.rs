//! The engine core: owns the universe, renderer, player and scripts, and runs
//! the command language shared by the in-game console, JSON-RPC and MCP.
//!
//! Coordinates. The simulation runs in f64. The player lives in the
//! body-fixed frame of the body whose sphere of influence it is in (the
//! "frame body"). Everything handed to the GPU is camera-relative f32 in the
//! "render frame": a tangent frame of the frame body near the camera (X east,
//! Y up, Z south at an anchor point that follows the camera in steps), so
//! shaders can keep treating +Y as up. Agents and scenes use each body's
//! "site frame": local x/z metres along the surface from the body's spawn
//! site (x east, z south) and y metres above the datum radius, which is what
//! the flat world's coordinates turned into.

use crate::api::ApiRequest;
use crate::forest::{Forest, TileXf};
use crate::noise;
use crate::player::{Env, Input, Mode, Player};
use crate::procgen::{self, BodyData, GpuStamp, ScatterRule, Stamp, Stamps, WPos};
use crate::renderer::{self, EntGpu, EntityDraw, FrameData, Globals, Glyph, Renderer, NUM_VIEWS};
use crate::scene::{self, Entity};
use crate::script::Scripts;
use crate::settings::Settings;
use crate::terrain::{cube_dir, dir_to_face_uv, BodyView, Node, Terrain};
use crate::treegen::{self, Archetype};
use crate::universe::{self, BodyKind, Cosmos, Site, Universe};
use bytemuck::{Pod, Zeroable};
use glam::{DMat3, DVec3, Mat4, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Smallest thing (metres across) that casts a shadow into the far cascade.
const FAR_CASTER_SIZE: f32 = 6.0;
const MAX_GPU_BODIES: usize = 8;
const GRASS_SPACING: f64 = 0.42;
/// The grass grid is 600 cells across at most (`grass_side` in grass.wgsl); this is its half width in metres.
const GRASS_MAX: f32 = 126.0;
/// How long the air stays wet after rain (s, the time constant of `Engine::rain_after`).
pub const RAIN_AFTER_S: f32 = 240.0;
/// The light of a clear night with no moon, as a share of a full moon's. (Really about 1/100; the eye adapts to it.)
const STARLIGHT: f32 = 0.06;

pub struct Console {
    pub open: bool,
    pub input: String,
    pub log: Vec<String>,
    pub history: Vec<String>,
    pub history_pos: usize,
    /// Lines ever printed (the log itself is trimmed); gives every line a sequence number.
    pub total: u64,
}

impl Console {
    pub fn print(&mut self, s: impl Into<String>) {
        for line in s.into().lines() {
            log::info!("{line}");
            self.log.push(line.to_string());
            self.total += 1;
        }
        if self.log.len() > 400 {
            self.log.drain(0..100);
        }
        if self.history.len() > 200 {
            self.history.drain(0..100);
            self.history_pos = self.history.len();
        }
    }
}

/// A terrain edit as agents and scenes write it: a circle at local (x, z) of a
/// body's site frame. kind 0 = flatten to `height`, 1 = raise/lower by
/// `height`, 2 = clear vegetation only.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StampDef {
    /// Other end [x,y,z] of a graded road segment (kind 3), or a point up the slope of a disc of sloping ground (kind 4),
    /// or the far end of the axis of a rectangular pad (kinds 5 and 6, `procgen::Stamp`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub road_end: Option<[f32; 3]>,
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub height: f32,
    pub kind: f32,
    pub falloff: f32,
    /// "" = the home planet
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}

/// One entry of the `Planets` uniform block (see shaders/planet.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BodyGpu {
    center: [f32; 4],
    rot0: [f32; 4],
    rot1: [f32; 4],
    rot2: [f32; 4],
    cam_i: [i32; 4],
    cam_f: [f32; 4],
    layers: [u32; 4],
    biome0: [f32; 4],
    biome1: [f32; 4],
    tint_a: [f32; 4],
    tint_b: [f32; 4],
    clim: [f32; 4],
    az: [f32; 12],
    /// (ground agent) terrain shape field, see Shape::gpu
    shape: [f32; 8],
}

pub struct Engine {
    pub settings: Settings,
    pub cosmos: Cosmos,
    /// the local site frame of every body (at its spawn latitude/longitude)
    pub sites: Vec<Site>,
    pub stamps: Vec<StampDef>,
    pub(crate) body_stamps: Vec<Arc<Stamps>>,
    /// (GPU body, `Stamps::generation`) of the edits last handed to the renderer
    gpu_edits_key: Vec<(u32, u64)>,
    /// what the buffer holds, as (GPU body, `Stamps::root`, how many), and where further edits go in it
    gpu_edits_tail: Option<(Vec<(u32, u64, usize)>, crate::stamp_grid::GpuTail)>,
    /// Ground normal (body frame) under each `tree:*` entity, cached with the position it was
    /// taken at: such entities lean with the slope like scattered vegetation does.
    tree_normals: std::collections::HashMap<u32, ([f32; 3], Vec3)>,
    /// Where each entity that rests on the ground stands (body frame), with the position, body and ground it was
    /// worked out for: a town is thousands of them, and the ground's height under each was most of a frame's CPU
    /// time there. Emptied when the ground changes (`compile_stamps`).
    snap_pos: SnapPos,
    /// where each entity stood in the last frame, in the order of the list (build_frame), and the site frames that was in
    /// what moves by itself, for the temporal smoothing
    pub movers: crate::movers::Tracker,
    ent_places: (crate::follow::Kept<EntPlace>, Vec<universe::Site>),
    /// how many things of the entity kind the last frame drew, to make room for this one's at once
    ents_drawn: usize,
    /// terrain edits made one by one in this frame: (`time`, how many)
    edits_in_frame: (f64, u32),
    /// parts of the frame that failed and were caught (robust.rs)
    pub faults: crate::robust::Faults,
    /// What the plants of each vegetation tile slot read of the climate there (dryness, stone colour),
    /// with the tile origin it was worked out for; `tile_aux_key` = (forest version, frame body, frames since sent).
    tile_aux: Vec<(DVec3, [f32; 16])>,
    tile_aux_key: (u64, usize, u32),
    /// the body whose frame the player is in
    pub frame_body: usize,
    /// render-frame anchor on the frame body: (up, east)
    anchor: Option<(DVec3, DVec3)>,
    /// (ground agent) the camera is near the ground: the terrain is drawn with its lean pipelines (see
    /// `Terrain::group_by_variant`); above that with one pipeline. On under 8 m, off over 15 m.
    lean_terrain: bool,
    prev_eye: DVec3,
    /// whole days of the home planet elapsed on the simulation clock (see `utime`)
    pub day: f64,
    /// The hour of the day in full precision. `settings.time_of_day` is its f32 copy;
    /// when someone sets that to another value, the clock follows (see `tod`).
    pub tod_exact: f64,
    tod_synced: f32,
    /// Sleep state and sub-millimetre positions of dynamic entities (see `step_entities`).
    pub(crate) rigid: HashMap<u32, RigidState>,
    /// One rigid-body simulation per body that has dynamic entities.
    pub(crate) sims: HashMap<usize, crate::rigid::Sim>,
    /// What can be hit: static colliders by place, and the list of dynamic entities (solids.rs).
    pub(crate) solids: crate::solids::Index,
    /// the stones and dead trunks of the plant generator, as shapes
    pub(crate) stones: crate::stones::Stones,
    pub archetypes: Vec<Archetype>,
    pub forest: Forest,
    /// sandstone arches in canyon country round the camera (AUDIT W11)
    pub arches: crate::arches::Arches,
    pub terrain: Terrain,
    /// (drawing on its own thread for part of a frame: see render_ahead.rs before using it in `update`)
    pub renderer: crate::render_ahead::Lent<Renderer>,
    /// what new poses change in the renderer's skinner, until the next frame is made (skin.rs)
    pub skin: crate::skin::Desk,
    /// how long the frame's steps take
    pub perf: crate::perf::CpuTimes,
    pub player: Player,
    pub scripts: Scripts,
    pub(crate) script_inited: HashSet<String>,
    pub console: Console,
    pub admin: bool,
    pub time: f64,
    pub frame_ms: f32,
    pub fps: f32,
    frame_times: Vec<f32>,
    pub input: Input,
    pub exposure_adapt: f32,
    /// Duration of the last simulated frame (drives exposure adaptation).
    pub frame_dt: f32,
    /// Kit meshes being made for what came near (townmesh.rs).
    pub town_meshes: crate::townmesh::TownMeshes,
    /// The roof over the camera, for rain and snow (shelter.rs).
    pub shelter: crate::shelter::Shelter,
    /// The rain now or lately: follows `rain` up at once and fades over some minutes after it stops (the air stays
    /// wet: the rainbow after a shower).
    pub rain_after: f32,
    /// How wet open surfaces are and how full the puddles (weather.rs `Wetness`), following the rain; None until
    /// the first frame, which starts soaked if it is already raining.
    pub wetness: Option<crate::weather::Wetness>,
    /// The snow that has fallen and lies (weather.rs `Snowpack`); None until the first frame of a world.
    pub snowpack: Option<crate::weather::Snowpack>,
    /// The `snow_cover` setting and the camera's place (unit, body frame) as `step_snow` last saw them.
    snow_seen: (f32, Option<Vec3>),
    /// The camera's place for the weather by place (`weather.rs`), from the last frame: (unit direction in the
    /// body frame, the sun's direction there, climate moisture, temperature, winter snow). None off the home planet.
    pub wx_place: Option<(Vec3, Vec3, f32, f32, f32)>,
    pub shadow_sched: crate::shadows::ShadowScheduler,
    shadow_force: bool,
    mesh_failures: HashMap<String, String>,
    /// Agent tooling state: events, waits, recording, snapshots (see agent.rs).
    pub agent: crate::agent::AgentState,
    /// The change journal: undo, redo, transactions, workspaces (editor/mod.rs).
    pub editor: crate::editor::Editor,
    /// Help overlay and pause menu (see ui.rs).
    pub ui: crate::ui::Ui,
    /// Navigation (roads, buildings, NPC agents) and the minimap (see navmap_api.rs).
    pub nav: crate::navmap_api::NavState,
    /// Residents of towns and cities: identities, routines, simulation tiers (see population/).
    pub population: crate::population::PopState,
    pub city_life: crate::city_life::CityLife,
    /// Destructible world: profile, felled-tree records, falling trees (see destruction.rs).
    pub destroy: crate::destruction::Destruction,
    pub breakables: crate::breakables::Breakables,
    /// Save slots, play time and autosave (see savegame.rs).
    pub saves: crate::savegame::SaveState,
    /// Text, panels, bars and toasts a game shows on screen.
    pub game_ui: crate::game_ui::GameUi,
    /// Gamepad rumble: what the player should feel now (rumble.rs).
    pub rumble: crate::rumble::Rumble,
    /// Missions and gameplay systems (gameplay_api.rs).
    pub gameplay: crate::gameplay_api::GameplayHost,
    /// Autbot Studio, the visual editor (see studio/mod.rs).
    pub studio: crate::studio::Studio,
    /// Animated glTF entities and their models.
    pub anims: crate::anim::Anims,
    /// blinks, looks, breath and speech of people near the camera (charlife/)
    pub charlife: crate::charlife::World,
    /// umbrellas, bags and phones people have with them (carry/)
    pub carry: crate::carry::World,
    /// hierarchy, selection, prefabs and hot reload (sceneedit/)
    pub sceneedit: crate::sceneedit::SceneEdit,
    /// BeamNG vehicles: mods, the soft-body simulation, driving (vehicle/world.rs)
    pub vehicles: crate::vehicle::world::Vehicles,
    /// Cutscenes and the voice director (cinematic/).
    pub cinematic: crate::cinematic::Cinematic,
    /// The player's character in third person: body, facing, spring-arm camera (character/mod.rs)
    pub character: crate::character::Character,
    /// a picture is being taken from here (eye and look, body frame), whatever the view is
    pub photo: Option<(DVec3, DVec3)>,
    /// contextual interactions: doors, seats, vehicles, pickups, stepping over, looking at people (interact/)
    pub interact: crate::interact::Interact,
    /// Smoke, fire, sparks, dust and other particle effects.
    pub particles: crate::particles::Particles,
    /// the waterfalls near the player and the mist at their feet (swell::falls_tick)
    pub falls: crate::swell::Falls,
    /// How many local lights shaded the last frame.
    pub lights_drawn: usize,
    /// Input actions and their bindings (see input.rs); `input_raw` is what is physically held.
    pub input_map: crate::input::InputMap,
    pub input_raw: crate::input::Raw,
    /// Sound (see audio.rs); off until main.rs starts it.
    pub audio: crate::audio::AudioState,
    pub quit: bool,
    /// tool calls from a scene's `build` list still to run (see `load_scene`)
    pub pending_builds: std::collections::VecDeque<(usize, String, Value)>,
    /// run a scene's `build` list over the first frames instead of while loading (the windowed game)
    pub defer_builds: bool,
    pub screenshot_dir: std::path::PathBuf,
    /// World streaming: cells, the store of unloaded entities, what is wanted live (see world/mod.rs).
    pub world: crate::world::World,
    started: Instant,
}

#[derive(Default, Clone)]
pub(crate) struct RigidState {
    pub(crate) pos: [f32; 3],
    pub(crate) still: f64,
    pub(crate) asleep: bool,
    pub(crate) contact: crate::physics::Contact,
}

/// Compile a universe and choose a site for every body.
fn build_cosmos(universe: Universe, s: &Settings) -> Result<(Cosmos, Vec<Site>), String> {
    let mut cosmos = Cosmos::build(universe, s.seed, s.water_level)?;
    let mut sites = vec![];
    for i in 0..cosmos.bodies.len() {
        let sp = match cosmos.bodies[i].def.spawn {
            Some(sp) => sp,
            None => {
                let sp = cosmos.pick_spawn(i);
                cosmos.bodies[i].def.spawn = Some(sp);
                if let Some(b) = cosmos.universe.system_mut().and_then(|sys| sys.bodies.get_mut(i)) {
                    b.spawn = Some(sp);
                }
                // (a showcase climate keeps to the land round the spawn: it is known only now)
                if cosmos.bodies[i].data.climate.as_ref().is_some_and(|c| c.showcase > 0.0 || c.rules.home_forest) {
                    cosmos.bodies[i].data = std::sync::Arc::new((*cosmos.bodies[i].data).clone().with_climate_home(sp[0], sp[1]));
                }
                sp
            }
        };
        sites.push(cosmos.site(i, sp[0], sp[1]));
    }
    let lon = sites[cosmos.home].latlon().1;
    cosmos.calibrate_home(lon);
    Ok((cosmos, sites))
}

fn v3(v: DVec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn round3(v: DVec3) -> [f64; 3] {
    [(v.x * 1000.0).round() / 1000.0, (v.y * 1000.0).round() / 1000.0, (v.z * 1000.0).round() / 1000.0]
}

/// Where an entity on the ground stands: the position, body and ground (`Engine::ground_id`) it was worked out for, and
/// the place in the body's frame.
type Snapped = ([f32; 3], usize, usize, DVec3);

/// An entity's place on its body, kept from frame to frame: most of a town never moves, and the turns and the curve of
/// the planet under it cost more than all the rest of placing it. Good for as long as what it was made from is the same.
#[derive(Clone, Copy)]
struct EntPlace {
    position: [f32; 3],
    rotation: [f32; 3],
    scale: [f32; 3],
    body: usize,
    /// `Engine::ground_id` where the entity rests on the ground, else 0
    ground: usize,
    wp: DVec3,
    /// east, up and south there, body-fixed
    axes: DMat3,
    /// its own turn and size
    local: Mat4,
}

type SnapPos = std::sync::RwLock<rustc_hash::FxHashMap<u32, Snapped>>;

/// The frame's own worker threads. Work the frame waits for runs here and not on rayon's shared pool: a thread that
/// waits there takes other queued jobs meanwhile (a forest tile, a town's ground: tens of milliseconds), and the frame
/// stops for as long as that job takes.
pub(crate) fn frame_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(2, 8);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("frame {i}")).start_handler(|_| crate::robust::step_forward()).build().expect("frame thread pool")
    })
}

/// A few threads for work in play that nobody waits for and that shares itself out (the minimap).
pub(crate) fn side_pool() -> &'static rayon::ThreadPool {
    static POOL: std::sync::OnceLock<rayon::ThreadPool> = std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get() / 4).clamp(1, 4);
        rayon::ThreadPoolBuilder::new().num_threads(n).thread_name(|i| format!("side {i}")).start_handler(|_| crate::robust::step_back()).build().expect("side thread pool")
    })
}

/// The meshes of the sandstone arches, sea arches, sea stacks and their fallen blocks: every variant at both levels
/// of detail. Making them takes over a second on one core, and it used to happen in the frame that first came near
/// one (a 1.2 s stop in a fast flight). They are made once per process, on all cores, on a thread started with the
/// engine; a frame that needs them before they are done waits for that thread.
fn rock_meshes() -> &'static Vec<(String, crate::treegen::Mesh)> {
    static MESHES: std::sync::OnceLock<Vec<(String, crate::treegen::Mesh)>> = std::sync::OnceLock::new();
    MESHES.get_or_init(|| {
        use rayon::prelude::*;
        type Job = Box<dyn Fn() -> (String, crate::treegen::Mesh) + Send + Sync>;
        let mut jobs: Vec<Job> = vec![];
        for l in 0..2 {
            for v in 0..crate::arches::VARIANTS {
                jobs.push(Box::new(move || (crate::arches::mesh_name(v, l, false), crate::arches::mesh(v, l, false))));
            }
            for v in crate::arches::SEA_VARIANTS {
                jobs.push(Box::new(move || (crate::arches::mesh_name(v, l, true), crate::arches::mesh(v, l, true))));
            }
            for v in 0..crate::seastacks::VARIANTS {
                jobs.push(Box::new(move || (crate::seastacks::mesh_name(v, l), crate::seastacks::mesh(v, l))));
                jobs.push(Box::new(move || (crate::seastacks::foam_name(v, l), crate::seastacks::foam_mesh(v, l))));
            }
        }
        for v in 0..crate::seastacks::BLOCKS {
            jobs.push(Box::new(move || (crate::seastacks::block_name(v), crate::seastacks::block_mesh(v))));
        }
        jobs.par_iter().map(|j| j()).collect()
    })
}

/// Entity ids stay below this, so that there is always room for new ones.
const MAX_ENTITY_ID: u32 = 1 << 31;

/// The entities of a scene, one by one: an entry that cannot be read costs a warning, not the scene.
fn read_entities(list: &Value) -> Result<(Vec<Entity>, Vec<String>), String> {
    let list = list.as_array().ok_or("entities: must be a list")?;
    let mut out = Vec::with_capacity(list.len());
    let mut warnings = vec![];
    let mut bad = 0;
    for (i, v) in list.iter().enumerate() {
        match <Entity as serde::Deserialize>::deserialize(v) {
            Ok(e) => out.push(e),
            Err(e) => {
                bad += 1;
                if bad <= 5 {
                    warnings.push(format!("entities[{i}]: skipped, {e}"));
                }
            }
        }
    }
    if bad > 5 {
        warnings.push(format!("entities: skipped {bad} entries that cannot be read"));
    }
    Ok((out, warnings))
}

/// Ids must be unique, non-zero and leave room above them: scripts and the API address entities by id. Returns
/// how many got a new one; children follow a parent whose id changed.
fn settle_ids(ents: &mut [Entity]) -> usize {
    let mut seen: HashSet<u32> = HashSet::with_capacity(ents.len());
    let mut next = ents.iter().map(|e| e.id).filter(|id| *id < MAX_ENTITY_ID).max().unwrap_or(0);
    let mut moved: HashMap<u32, u32> = HashMap::new();
    let mut n = 0;
    for e in ents.iter_mut() {
        if e.id == 0 || e.id >= MAX_ENTITY_ID || !seen.insert(e.id) {
            next += 1;
            if e.id >= MAX_ENTITY_ID {
                moved.entry(e.id).or_insert(next);
            }
            e.id = next;
            seen.insert(next);
            n += 1;
        }
    }
    if !moved.is_empty() {
        for e in ents.iter_mut() {
            if let Some(p) = moved.get(&e.parent) {
                e.parent = *p;
            }
        }
    }
    n
}

/// One stroke of lightning, at the moment it is looked at (`Engine::strike`).
#[derive(Clone, Copy, Debug, Default)]
pub struct Strike {
    /// how bright its flash is, 0..1
    pub flash: f32,
    /// compass direction (radians) and distance (m) from the camera
    pub azimuth: f32,
    pub distance: f32,
    /// it runs inside the cloud: the cloud lights up and no channel shows
    pub in_cloud: bool,
    /// its shape (whole, 0..1000)
    pub seed: f32,
    /// seconds since its first stroke
    pub age: f32,
}

/// Density (per metre) of the fog at the ground, thickened by rain and snow.
fn fog_ground(s: &crate::settings::Settings) -> f32 {
    s.fog_density * (1.0 + 4.0 * s.rain + 3.0 * s.snow)
}

fn fog_is_thick(s: &crate::settings::Settings) -> bool {
    fog_ground(s) > 0.0012 && s.rain < 0.2 && s.snow < 0.2
}

/// The height fog as the shaders get it: density at sea level (per metre), falloff (per metre of height), and how much
/// of the sun's beam comes through to the camera, `above` metres over the sea. Thick fog lies low, some 150 m deep over
/// the ground under the camera (`foot` metres over the sea): the sun is a pale disc in it and hills stand out of it.
fn fog_of(s: &crate::settings::Settings, foot: f32, above: f32, sin_el: f32) -> (f32, f32, f32) {
    let d = fog_ground(s);
    if !fog_is_thick(s) {
        return (d, s.fog_falloff, 1.0);
    }
    let falloff = s.fog_falloff * (1.0 + 2.8 * noise::smoothstep(0.0012, 0.006, d));
    let d = d * ((falloff - s.fog_falloff) * foot).exp();
    let tau = (d * (-above * falloff).exp() - 0.0012).max(0.0) / falloff.max(1e-5) / sin_el.max(0.12);
    (d, falloff, 0.10 + 0.90 * (-0.6 * tau).exp())
}

impl Engine {
    /// `plain`: start on `Universe::default_system` (the forest planet), for a start scene that replaces the world
    /// anyway; otherwise the default world (`Universe::new_world`).
    pub fn new(renderer: Renderer, settings: Settings, archetypes: Vec<Archetype>, forest: Forest, plain: bool) -> Self {
        {
            // (the rock meshes, see rock_meshes: started here, before the start scene is built, so that they are
            // ready long before the first flight reaches an arch)
            static START: std::sync::Once = std::sync::Once::new();
            START.call_once(|| {
                let _ = std::thread::Builder::new().name("rock meshes".into()).spawn(|| {
                    crate::robust::step_back();
                    drop(rock_meshes())
                });
            });
        }
        let (r, s) = (settings.planet_radius as f64, settings.seed);
        let universe = if plain { Universe::default_system(s, r) } else { Universe::new_world(s, r, settings.water_level) };
        let (cosmos, sites) = build_cosmos(universe, &settings).expect("default universe");
        let n = cosmos.bodies.len();
        let home = cosmos.home;
        crate::vehicle::procedural::warm_up();
        let mut e = Engine {
            cosmos,
            sites,
            stamps: vec![],
            body_stamps: vec![Arc::new(Stamps::default()); n],
            gpu_edits_key: vec![(u32::MAX, 0)],
            gpu_edits_tail: None,
            tree_normals: Default::default(),
            snap_pos: Default::default(),
            ent_places: Default::default(),
            ents_drawn: 0,
            edits_in_frame: (0.0, 0),
            faults: Default::default(),
            tile_aux: vec![],
            tile_aux_key: (u64::MAX, 0, 0),
            frame_body: home,
            anchor: None,
            lean_terrain: true,
            prev_eye: DVec3::ZERO,
            day: 0.0,
            tod_exact: 0.0,
            tod_synced: f32::NAN,
            rigid: HashMap::new(),
            sims: HashMap::new(),
            solids: Default::default(),
            stones: Default::default(),
            archetypes,
            forest,
            arches: Default::default(),
            terrain: Terrain::new(),
            perf: renderer.perf.cpu_times(),
            skin: Default::default(),
            renderer: crate::render_ahead::Lent::new(renderer),
            player: Player::new(DVec3::Y),
            scripts: Scripts::new(),
            script_inited: HashSet::new(),
            console: Console { open: false, input: String::new(), log: vec![], history: vec![], history_pos: 0, total: 0 },
            admin: true,
            time: 0.0,
            frame_ms: 0.0,
            fps: 0.0,
            frame_times: vec![],
            input: Input::default(),
            exposure_adapt: 1.0,
            frame_dt: 0.016,
            rain_after: 0.0,
            movers: Default::default(),
            town_meshes: Default::default(),
            shelter: Default::default(),
            wetness: None,
            snowpack: None,
            snow_seen: (0.0, None),
            wx_place: None,
            shadow_sched: crate::shadows::ShadowScheduler::new(),
            shadow_force: false,
            mesh_failures: HashMap::new(),
            agent: Default::default(),
            ui: Default::default(),
            nav: Default::default(),
            population: Default::default(),
            city_life: Default::default(),
            destroy: Default::default(),
            breakables: Default::default(),
            saves: Default::default(),
            game_ui: Default::default(),
            rumble: Default::default(),
            gameplay: Default::default(),
            editor: Default::default(),
            studio: Default::default(),
            cinematic: Default::default(),
            anims: Default::default(),
            charlife: Default::default(),
            carry: Default::default(),
            sceneedit: Default::default(),
            vehicles: Default::default(),
            character: Default::default(),
            photo: None,
            interact: Default::default(),
            particles: Default::default(),
            falls: Default::default(),
            lights_drawn: 0,
            input_map: Default::default(),
            input_raw: Default::default(),
            audio: Default::default(),
            quit: false,
            pending_builds: Default::default(),
            defer_builds: false,
            screenshot_dir: std::path::PathBuf::from("screenshots"),
            world: Default::default(),
            settings,
            started: Instant::now(),
        };
        e.configure_forest();
        e.renderer.set_render_scale(e.settings.render_scale);
        e.renderer.set_upscaler(&e.settings.upscaler);
        e.spawn_player_default();
        e.console.print(format!("Autbot Engine {VERSION} on {}", e.renderer.adapter_name));
        e.console.print("H: controls   F1: Autbot Studio   Esc: menu   ` (backtick) or T: console, type 'help' for commands.");
        e
    }

    // ------------------------------------------------------------------ universe

    /// Replace the universe (new scene, new seed, edited bodies).
    pub fn set_universe(&mut self, universe: Universe) -> Result<(), String> {
        let (cosmos, sites) = build_cosmos(universe, &self.settings)?;
        self.cosmos = cosmos;
        self.sites = sites;
        self.frame_body = self.cosmos.home;
        self.anchor = None;
        self.compile_stamps();
        self.configure_forest();
        Ok(())
    }

    /// The hour of the home planet's day, 0 to 24, in full precision.
    fn tod(&self) -> f64 {
        if self.settings.time_of_day.to_bits() == self.tod_synced.to_bits() { self.tod_exact } else { self.settings.time_of_day as f64 }
    }

    /// The simulation clock: universe time in seconds. Every body's spin and place
    /// in its orbit, and so the sun, the seasons and the moon, are functions of it.
    /// `day` and `time_of_day` are this clock read in days of the home planet
    /// (noon to noon), which is also how it is set.
    pub fn utime(&self) -> f64 {
        (self.day + self.tod() / 24.0) * self.cosmos.clock_day()
    }

    /// Clock seconds that pass per real second: `time_scale`, times the factor that
    /// makes a day of the home planet last `day_length_minutes`.
    pub fn clock_rate(&self) -> f64 {
        let s = &self.settings;
        let day = if s.day_length_minutes > 0.0 { self.cosmos.clock_day() / (s.day_length_minutes as f64 * 60.0) } else { 1.0 };
        s.time_scale as f64 * day
    }

    fn advance_clock(&mut self, dt: f64) {
        let tod = self.tod() + dt * self.clock_rate() / self.cosmos.clock_day() * 24.0;
        self.set_clock_hours(tod);
    }

    /// Move the simulation clock on by `days` of the home planet at once (`skip_time`): the sky, orbits and
    /// seasons follow, and lifecycles catch up (live ones on the next pass, stored cells as they load).
    pub fn skip_days(&mut self, days: f64) {
        if let Some(p) = self.snowpack {
            // (the weather of now for the time skipped, half of it in what sun there is)
            let [snow, rain, warm, sun, wind] = self.snow_weather();
            let s = (days.max(0.0) * 24.0) as f32 * crate::weather::SNOW_HOUR_S * self.settings.snow_speed.min(1.0);
            self.snowpack = Some(p.pass(snow, rain, warm, sun.max(0.15), wind, s.min(36_000.0)));
        }
        let tod = self.tod() + days * 24.0;
        self.set_clock_hours(tod);
    }

    /// The hour of the home planet's day in full precision (`time_of_day` is its f32 copy).
    pub fn clock_hours(&self) -> f64 {
        self.tod()
    }

    /// Set the clock from hours past the start of the current day (may run past 24 or below 0).
    fn set_clock_hours(&mut self, tod: f64) {
        self.day += (tod / 24.0).floor();
        self.tod_exact = tod.rem_euclid(24.0);
        self.tod_synced = (self.tod_exact as f32).min(23.999_998);
        self.settings.time_of_day = self.tod_synced;
        let days = self.day + self.tod() / 24.0;
        self.settings.apply_weather_clock(days, 0x7ea7);
        self.settings.apply_season_clock(self.utime(), self.cosmos.year(self.cosmos.home));
    }

    /// Lightning for this moment: how bright the flash is (0..1) and the compass direction of the strike.
    /// Heavy rain brings a strike every several seconds; each is a sharp flash with one or two restrikes
    /// within a third of a second, the way real lightning flickers.
    pub fn lightning(time: f64, rain: f32, amount: f32) -> (f32, f32) {
        let s = Self::strike(time, rain, amount);
        (s.flash, s.azimuth)
    }

    /// The strike whose flash is seen at this moment (`Strike::default()`: none), for the sky, which draws its channel,
    /// and for the thunder.
    pub fn strike(time: f64, rain: f32, amount: f32) -> Strike {
        if amount >= 1.999 {
            return Strike { flash: 1.0, azimuth: 2.2, distance: 2600.0, ..Default::default() };
        }
        let storm = noise::smoothstep(0.7, 1.0, rain) * amount.min(1.0);
        let mut best = Strike::default();
        if storm <= 0.0 {
            return best;
        }
        let slot = time.floor() as i64;
        for k in [slot - 1, slot] {
            let i = (k & 0x7fff_ffff) as i32;
            if noise::hashf(i, 11, 0x1f1a) > 0.16 * storm {
                continue;
            }
            let age = (time - (k as f64 + noise::hashf(i, 12, 0x1f1a) as f64)) as f32;
            if !(0.0..0.7).contains(&age) {
                continue;
            }
            let pulse = |t0: f32, k: f32, a: f32| if age >= t0 { a * (-(age - t0) * k).exp() } else { 0.0 };
            let restrike = noise::hashf(i, 13, 0x1f1a);
            let f = pulse(0.0, 16.0, 1.0) + pulse(0.11, 22.0, 0.75) + if restrike > 0.4 { pulse(0.27, 26.0, 0.55) } else { 0.0 };
            if f > best.flash {
                let u = noise::hashf(i, 15, 0x1f1a);
                let distance = 350.0 + 8500.0 * u * u;
                best = Strike {
                    flash: f.min(1.0),
                    azimuth: noise::hashf(i, 14, 0x1f1a) * std::f32::consts::TAU,
                    distance,
                    // more than half of all lightning never leaves the cloud (what does is counted near by, where it is heard)
                    in_cloud: noise::hashf(i, 16, 0x1f1a) < 0.25 + 0.4 * noise::smoothstep(1500.0, 5000.0, distance),
                    seed: (noise::hashf(i, 17, 0x1f1a) * 1000.0).floor(),
                    age,
                };
            }
        }
        best
    }

    /// Gravity felt at a point in the frame of body `b`: the pull of every body's mass
    /// (m/s^2, body frame), times the `gravity_scale` setting.
    pub fn gravity_vec(&self, b: usize, p: DVec3) -> DVec3 {
        let t = self.utime();
        let pos = self.cosmos.positions(t);
        let rot = self.cosmos.orientation(b, t);
        let sys = pos[b] + rot * p;
        rot.transpose() * (self.cosmos.pull(b, pos[b], sys) + self.cosmos.tide(&pos, b, sys)) * self.settings.gravity_scale as f64
    }

    /// Metres of water above the camera: positive when the eye is under the surface of
    /// a sea or lake, negative above it, None where there is no water under the camera.
    pub fn camera_water_depth(&self) -> Option<f64> {
        let d = self.body();
        // (in third person the camera stands behind the character)
        let eye = crate::character::camera(self).map_or(self.player.eye(), |c| c.0);
        if !d.has_water || eye.length_squared() < 1.0 {
            return None;
        }
        let dir = eye.normalize();
        let (ground, wl) = d.height_water_dir(dir, &self.body_stamps[self.frame_body]);
        if ground >= wl {
            return None;
        }
        // (the swell and the surf move the surface: the camera dips in and out of them)
        let lift = crate::swell::lift(d, &self.body_stamps[self.frame_body], dir, wl - ground, wl, self.time, self.settings.wind);
        Some((wl + lift) as f64 - (eye.length() - d.radius))
    }

    /// True when the camera is under water (any mode).
    pub fn camera_underwater(&self) -> bool {
        self.camera_water_depth().is_some_and(|d| d > 0.0)
    }

    /// Index of a body by name ("" = the home planet).
    pub fn body_index(&self, name: &str) -> Result<usize, String> {
        if name.is_empty() {
            return Ok(self.cosmos.home);
        }
        self.cosmos.find(name).ok_or_else(|| format!("no body called '{name}' (bodies: {})", self.cosmos.bodies.iter().map(|b| b.def.name.clone()).collect::<Vec<_>>().join(", ")))
    }

    pub(crate) fn body_or_home(&self, name: &str) -> usize {
        self.body_index(name).unwrap_or(self.cosmos.home)
    }

    pub fn body(&self) -> &Arc<BodyData> {
        &self.cosmos.bodies[self.frame_body].data
    }

    /// The local site frame of the body the player is on.
    pub fn site(&self) -> Site {
        self.sites[self.frame_body]
    }

    pub(crate) fn compile_stamps(&mut self) {
        let mut per: Vec<Vec<Stamp>> = vec![vec![]; self.cosmos.bodies.len()];
        for st in &self.stamps {
            let (b, s) = self.resolve_stamp(st);
            per[b].push(s);
        }
        // (each body's list is indexed once here, however many edits it has: see stamp_grid.rs)
        self.body_stamps = per.into_iter().map(|v| Arc::new(Stamps::new(v))).collect();
        self.ground_changed();
    }

    /// The terrain edits of the body the player is on with more after them, without making them.
    pub(crate) fn stamps_with(&self, more: &[StampDef]) -> Stamps {
        let here = |s: &&StampDef| self.body_or_home(&s.body) == self.frame_body;
        Stamps::new(self.stamps.iter().chain(more).filter(here).map(|s| self.resolve_stamp(s).1).collect())
    }

    /// The body an edit is on and the edit placed on it.
    fn resolve_stamp(&self, st: &StampDef) -> (usize, Stamp) {
        let b = self.body_or_home(&st.body);
        let site = &self.sites[b];
        let center = WPos::from_d(site.dir(st.x as f64, st.z as f64) * site.radius);
        let road = st.road_end.map(|[x, y, z]| {
            let end = WPos::from_d(site.dir(x as f64, z as f64) * site.radius);
            end.delta(center).extend(y - st.height).to_array()
        });
        (b, Stamp { road, center, radius: st.radius, height: st.height, kind: st.kind, falloff: if (st.kind - procgen::GLADE).abs() < 0.1 { st.falloff.max(st.radius * 0.65) } else { st.falloff } })
    }

    /// Drop what was worked out from the old ground.
    fn ground_changed(&mut self) {
        self.tree_normals.clear(); // the ground may have changed under them
        self.snap_pos.write().unwrap_or_else(|e| e.into_inner()).clear();
        self.terrain.clear_cache();
        self.forest.invalidate();
    }

    fn configure_forest(&mut self) {
        let before = self.forest.total_slots;
        let r = self.cosmos.bodies[self.frame_body].def.radius;
        self.forest.configure(self.settings.tree_distance, self.settings.ground_distance, r);
        if self.forest.total_slots != before {
            self.renderer.resize_pool(self.forest.total_slots);
            self.forest.cleared_slots.clear();
        }
        self.forest.forget_extra(); // re-uploaded next frame
    }

    /// Terrain edits of body `b`, compiled.
    pub fn body_stamps_of(&self, b: usize) -> Arc<Stamps> {
        self.body_stamps[b].clone()
    }

    /// Surface queries for navigation and maps on body `b` (cheap to clone, thread-safe).
    pub fn probe(&self, b: usize) -> crate::nav::BodyProbe {
        crate::nav::BodyProbe { data: self.cosmos.bodies[b].data.clone(), stamps: self.body_stamps[b].clone(), site: self.sites[b] }
    }

    /// Height of the ground above the datum at site-local (x, z) of body `b`.
    pub fn ground_on(&self, b: usize, x: f64, z: f64) -> f32 {
        self.cosmos.bodies[b].data.height_dir(self.sites[b].dir(x, z), &self.body_stamps[b])
    }

    /// Height of the ground at site-local (x, z) on the body the player is on.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        self.ground_on(self.frame_body, x as f64, z as f64)
    }

    /// `ground` as a function that several threads can call at once (the engine itself cannot be shared between them).
    pub(crate) fn ground_fn(&self) -> impl Fn(f32, f32) -> f32 + Sync + '_ {
        let b = self.frame_body;
        let (d, site, stamps) = (&*self.cosmos.bodies[b].data, &self.sites[b], &*self.body_stamps[b]);
        move |x, z| d.height_dir(site.dir(x as f64, z as f64), stamps)
    }

    /// How far the road drawn at (x, z) lies above the ground `g` there (0 where none is, or only a bridge overhead):
    /// roads are drawn on a bed a few centimetres up, and feet belong on top of it. On the body the player is on.
    pub fn road_lift(&self, x: f64, z: f64, g: f64) -> f64 {
        crate::vehicle::decks::from_height(g, || self.vehicles.decks.stand(x, z, g)).map(|h| h - g).filter(|l| (0.0..0.5).contains(l)).unwrap_or(0.0)
    }

    /// Level of the water at site-local (x, z) on the body the player is on: the sea, or the river
    /// that runs there (far below everything on a body without water).
    pub fn water_level_at(&self, x: f32, z: f32) -> f32 {
        let d = self.body();
        if d.has_water { d.water_level_dir(self.sites[self.frame_body].dir(x as f64, z as f64)) } else { -1.0e9 }
    }

    /// Strength of gravity where the player is, m/s^2 (with the gravity setting).
    pub fn gravity_here(&self) -> f64 {
        self.gravity_vec(self.frame_body, self.player.pos).length()
    }

    /// Player feet in the site frame of the body the player is on.
    pub fn player_local(&self) -> DVec3 {
        self.site().to_local(self.player.pos)
    }

    pub fn yaw_deg(&self) -> f32 {
        let (ex, _, ez) = self.site().axes_at(self.player.pos);
        self.player.yaw(ex, ez).to_degrees()
    }

    pub fn set_yaw_deg(&mut self, yaw: f32) {
        let (ex, _, ez) = self.site().axes_at(self.player.pos);
        self.player.set_yaw(yaw.to_radians(), ex, ez);
    }

    /// Move the player to a body-frame position, keeping the compass heading.
    fn set_player_body_pos(&mut self, p: DVec3) {
        let yaw = self.yaw_deg();
        self.player.pos = p;
        self.player.vel = DVec3::ZERO;
        // (a jump lands at once: "up" is the new place's, not one eased over from where the player was in space;
        // the next update lets go of the body again if this is high above it)
        self.player.free = 0.0;
        self.player.reorient();
        self.set_yaw_deg(yaw);
    }

    /// Move the player (feet) to site-local coordinates.
    pub fn set_player_local(&mut self, x: f64, y: f64, z: f64) {
        let p = self.site().to_body(DVec3::new(x, y, z));
        self.set_player_body_pos(p);
    }

    /// Put the camera at local (x, z), `height` metres above the ground, looking along yaw/pitch (degrees).
    pub fn place_camera(&mut self, x: f32, z: f32, height: f32, yaw: f32, pitch: f32) {
        let g = self.ground(x, z);
        self.set_player_local(x as f64, (g + height) as f64, z as f64);
        self.set_yaw_deg(yaw);
        self.player.pitch = pitch.to_radians();
        // a negative height is below the water surface: fly, so buoyancy does not lift the camera back out
        if height > 2.0 || height < 0.0 {
            self.player.mode = Mode::Fly;
        }
    }

    /// Put the player at latitude/longitude (degrees) on the current body, `alt` metres above the ground.
    pub fn place_latlon(&mut self, lat: f64, lon: f64, alt: Option<f64>) {
        let dir = universe::dir_from_latlon(lat, lon);
        let b = self.frame_body;
        let g = self.cosmos.bodies[b].data.height_dir(dir, &self.body_stamps[b]) as f64;
        let r = self.cosmos.bodies[b].def.radius;
        self.set_player_body_pos(dir * (r + g + alt.unwrap_or(0.0)));
        if alt.unwrap_or(0.0) > 2.0 && self.player.mode == Mode::Walk {
            self.player.mode = Mode::Fly;
        }
    }

    /// Teleport to another body's spawn site.
    pub fn goto_body(&mut self, b: usize) {
        if b != self.frame_body {
            self.frame_body = b;
            self.anchor = None;
            self.configure_forest();
        }
        let site = self.sites[b];
        let g = self.ground_on(b, 0.0, 0.0) as f64;
        self.player.pos = site.to_body(DVec3::new(0.0, g + 0.5, 0.0));
        self.player.vel = DVec3::ZERO;
        self.player.heading = -site.south;
        self.player.pitch = 0.0;
        self.player.reorient();
        if self.player.mode == Mode::Orbit {
            self.player.mode = Mode::Walk;
        }
    }

    /// Follow the player into another body's sphere of influence.
    fn switch_frame(&mut self, to: usize, pos: &[DVec3], t: f64) {
        let from = self.frame_body;
        let rf = self.cosmos.orientation(from, t);
        let rt = self.cosmos.orientation(to, t).transpose();
        let sys = pos[from] + rf * self.player.pos;
        // carry the velocity over as it is seen from outside: each body moves and turns
        let vel = self.cosmos.velocities(t);
        let v_sys = vel[from] + rf * (self.player.vel + self.cosmos.spin(from).cross(self.player.pos));
        self.player.pos = rt * (sys - pos[to]);
        self.player.vel = rt * (v_sys - vel[to]) - self.cosmos.spin(to).cross(self.player.pos);
        self.player.heading = rt * (rf * self.player.heading);
        self.player.up = rt * (rf * self.player.up);
        self.player.reorient();
        self.frame_body = to;
        self.anchor = None;
        self.configure_forest();
        self.console.print(format!("entered the sphere of influence of {}", self.cosmos.bodies[to].def.name));
    }

    /// Put the player on dry, forested ground at the home planet's spawn site.
    /// Go to a major city of the Earth body the player is on and build it: the body's site moves to the city (so
    /// the city is laid out without the stretch of a site frame thousands of km away), the city built before is
    /// cleared (one at a time: a big city takes thousands of entities), and the player lands in its centre.
    pub fn goto_city(&mut self, c: &crate::earth::City) -> Result<String, String> {
        let t0 = Instant::now();
        let fb = self.frame_body;
        let name = self.cosmos.bodies[fb].def.name.clone();
        for o in &crate::earth::CITIES {
            // (a city that was never built has no plan: nothing to clear)
            let _ = crate::tools::call(self, "clear_settlement", &json!({"name": o.key})).map_err(|er| er.message);
        }
        crate::tools::call(self, "define_body", &json!({"name": name, "spawn": [c.lat, c.lon]})).map_err(|er| er.message)?;
        if self.cosmos.home == fb {
            self.spawn_player_default();
        } else {
            self.place_latlon(c.lat, c.lon, Some(2.0));
        }
        let plan = crate::tools::call(self, "plan_settlement", &crate::earth::city_plan(c)).map_err(|er| er.message)?;
        let ctr = plan.get("centre").and_then(|v| serde_json::from_value::<[f32; 2]>(v.clone()).ok()).unwrap_or([0.0, 0.0]);
        let h = self.ground(ctr[0], ctr[1]);
        self.player.pos = self.sites[fb].to_body(DVec3::new(ctr[0] as f64, h as f64 + 1.0, ctr[1] as f64));
        self.player.vel = DVec3::ZERO;
        self.player.reorient();
        let built = plan.get("built").and_then(|b| b.get("entities")).and_then(|n| n.as_u64()).unwrap_or(0);
        Ok(format!("{}, {}: {:.2}, {:.2}. Built {} entities in {:.1} s", c.name, c.country, c.lat, c.lon, built, t0.elapsed().as_secs_f32()))
    }

    /// Put the player at the start: in the glade a scene cleared at the spawn site, else in dry, level, open woodland
    /// near it (not in the thick of a wood, where the first view would be the inside of a bush).
    pub fn spawn_player_default(&mut self) {
        let home = self.cosmos.home;
        if self.frame_body != home {
            self.frame_body = home;
            self.anchor = None;
            self.configure_forest();
        }
        let data = self.cosmos.bodies[home].data.clone();
        let site = self.sites[home];
        let mut best = (f32::MIN, Vec2::ZERO);
        for i in 0..400 {
            let a = i as f32 * 2.399;
            let r = 60.0 * (i as f32).sqrt();
            let p = Vec2::new(a.cos() * r, a.sin() * r);
            let dir = site.dir(p.x as f64, p.y as f64);
            let up = dir.as_vec3();
            let h = data.height_dir(dir, &self.body_stamps[home]);
            let n = data.normal_dir(dir, &self.body_stamps[home], 1.0);
            let d = data.forest_density(WPos::from_d(dir * data.radius), up, h, 1.0 - n.dot(up));
            let dry = h >= data.sea_level + 3.0;
            let here = WPos::from_d(dir * data.radius);
            if i == 0 && dry && (procgen::cleared(here, &self.body_stamps[home]) || procgen::glade(here, &self.body_stamps[home]).is_some_and(|t| t < 1.0)) {
                best.1 = p;
                break;
            }
            let score = -2.0 * (d - 0.3).abs() + n.dot(up) - if dry { 0.0 } else { 10.0 } - r * 0.0005;
            if score > best.0 {
                best = (score, p);
            }
        }
        let p = best.1;
        let h = self.ground(p.x, p.y);
        self.player.pos = site.to_body(DVec3::new(p.x as f64, h as f64, p.y as f64));
        self.player.vel = DVec3::ZERO;
        self.player.heading = -site.south;
        self.player.reorient();
    }

    // ------------------------------------------------------------------ update

    /// Weather by place (`Settings::weather_regional`): the camera's place sets cloud cover, rain and snow.
    fn apply_place_weather(&mut self) {
        let s = &self.settings;
        let Some((u, sun_b, moist, temp, wsnow)) = self.wx_place else { return };
        if !s.weather_regional || s.weather_auto {
            return;
        }
        let radius = self.cosmos.bodies[self.cosmos.home].data.radius;
        let (t, ang) = crate::weather::clock(self.day + self.tod() / 24.0, radius);
        let st = crate::weather::state(u, radius as f32, t, ang, moist, crate::weather::coldness(temp, wsnow), sun_b);
        let p = crate::weather::precip_of(st);
        let snow = crate::weather::snow_share(temp, wsnow);
        let s = &mut self.settings;
        s.cloud_cover = crate::weather::cover_of(st);
        s.rain = p * (1.0 - snow);
        s.snow = p * snow;
    }

    /// Snowfall, rain, warmth, sun and wind as `Snowpack::step` takes them, at the camera.
    fn snow_weather(&self) -> [f32; 5] {
        let s = &self.settings;
        let day = ((self.tod() as f32 - 6.0) / 12.0 * std::f32::consts::PI).sin().max(0.0);
        let cold = self.wx_place.map_or(0.0, |(_, _, _, temp, wsnow)| crate::weather::snow_share(temp, wsnow));
        [s.snow, s.rain, 1.0 - cold, day * (1.0 - s.cloud_cover), s.wind]
    }

    /// Snow builds up and melts (weather.rs `Snowpack`).
    fn step_snow(&mut self, dt: f32) {
        use crate::weather::Snowpack;
        let cover = self.settings.snow_cover;
        let here = self.wx_place.map(|w| w.0);
        let [snow, rain, warm, sun, wind] = self.snow_weather();
        self.snowpack = Some(match self.snowpack {
            None => {
                let (a, b) = (Snowpack::start(snow), Snowpack::laid(cover));
                if a.depth > b.depth { a } else { b }
            }
            // (set by hand: that is what lies now)
            Some(_) if cover != self.snow_seen.0 => Snowpack::laid(cover),
            Some(mut p) => {
                // Where every place has its own weather, what fell here does not lie fifty kilometres on.
                if let (Some(a), Some(b), true) = (self.snow_seen.1, here, self.settings.weather_regional && !self.settings.weather_auto) {
                    let gone = a.distance(b) * self.cosmos.bodies[self.cosmos.home].data.radius as f32;
                    // (an f32 direction is good to some centimetres)
                    if gone > 0.5 {
                        let k = (-gone / 15_000.0).exp();
                        p = if gone > 20_000.0 { Snowpack::start(snow) } else { Snowpack { depth: p.depth * k, road: p.road * k, ..p } };
                    }
                }
                p.step(snow, rain, warm, sun, wind, dt * self.settings.snow_speed)
            }
        });
        let near = |a: Vec3, b: Vec3| a.distance(b) * self.cosmos.bodies[self.cosmos.home].data.radius as f32 <= 0.5;
        // (a slow walk adds up all the same)
        let at = match (self.snow_seen.1, here) {
            (Some(a), Some(b)) if near(a, b) => Some(a),
            _ => here,
        };
        self.snow_seen = (cover, at);
    }

    /// How white fallen snow, or the `snow_cover` setting, makes open level ground at the camera, 0..1.
    pub fn snow_on_ground(&self) -> f32 {
        self.settings.snow_cover.max(crate::weather::Snowpack::cover_of(self.snowpack.unwrap_or_default().depth)).clamp(0.0, 1.0)
    }

    /// The same for streets, which tyres and salt clear.
    pub fn snow_on_roads(&self) -> f32 {
        let set = crate::weather::Snowpack::laid(self.settings.snow_cover).road;
        crate::weather::Snowpack::cover_of(self.snowpack.unwrap_or_default().road.max(set))
    }

    /// Run one part of the frame. If it panics the engine goes on: the fault is counted and shown in the console, the
    /// game is saved to the slot `recovered` the first time, and a part that keeps failing is switched off.
    pub(crate) fn guarded(&mut self, part: &'static str, f: impl FnOnce(&mut Engine)) {
        if self.faults.off(part) {
            return;
        }
        let Err(msg) = crate::robust::guard(part, || f(self)) else { return };
        let off = self.faults.add(part, msg.clone());
        self.console.print(format!("error: {msg}{}", if off { " (it keeps failing and is off until a world is loaded)" } else { "" }));
        if !self.faults.saved {
            self.faults.saved = true;
            let saved = crate::robust::guard("the emergency save", || crate::savegame::save(self, "recovered", "saved after an internal error"));
            self.console.print(match saved {
                Ok(Ok(_)) => "the game was saved to the slot 'recovered'".to_string(),
                Ok(Err(e)) | Err(e) => format!("the emergency save failed: {e}"),
            });
        }
    }

    pub fn update(&mut self, dt: f32) {
        if !self.pending_builds.is_empty() {
            // a start scene's towns go up one per frame, after the world is already on screen
            self.run_pending_builds(1);
        }
        let dt = if dt.is_finite() { dt.clamp(0.0, 0.1) } else { 0.0 };
        self.frame_dt = dt;
        // model textures: size limit, budget, compression and streaming (pbr.rs; here as well as when a frame is
        // drawn, so textures registered before the first frame load at the right size)
        {
            let s = &self.settings;
            crate::pbr::lib().configure(s.texture_size as u32, s.texture_budget as u32, s.texture_compression, s.texture_streaming);
        }
        crate::audio::menu_tick(self);
        self.apply_place_weather();
        self.rain_after = self.settings.rain.max(self.rain_after * (-dt / RAIN_AFTER_S).exp());
        self.wetness = Some(match self.wetness {
            None => crate::weather::Wetness::soaked(self.settings.rain),
            Some(w) => {
                // (the sun dries: strong by day under a clear sky)
                let day = ((self.tod() as f32 - 6.0) / 12.0 * std::f32::consts::PI).sin().max(0.0);
                // (thawing snow keeps what it lies on wet)
                let rain = self.settings.rain.max(if self.snowpack.is_some_and(|p| p.thawing()) { 0.08 } else { 0.0 });
                w.step(rain, dt, day * (1.0 - self.settings.cloud_cover), self.settings.wind)
            }
        });
        self.step_snow(dt);
        if !self.ui.windowed {
            // without a window nobody else reads the actions: run press-once actions here
            let (pressed, _) = self.poll_actions();
            for a in pressed {
                let r = if a == "primary" { self.exec("swing") } else if let Some(c) = crate::input::builtin_command(&a) { self.exec(c) } else { continue };
                match r {
                    Ok(s) if !s.is_empty() => self.console.print(s),
                    Err(e) => self.console.print(format!("error: {e}")),
                    _ => {}
                }
            }
        }
        // world streaming first: cells that finished loading join this frame, far ones leave (world/mod.rs)
        let t = crate::perf::Stopwatch::new();
        self.guarded("world streaming", |e| crate::world::tick(e, dt));
        self.perf.cpu("world stream", t.ms());
        if self.agent.paused {
            // paused: keep streaming and answering agents, but freeze the simulation
            self.stream(48);
            crate::agent::tick(self, dt);
            return;
        }
        self.time += dt as f64;
        self.advance_clock(dt as f64);
        // building distance tiers: block proxies far away, furnished interiors close by
        self.guarded("building tiers", |e| crate::architect::lod::tick(e, dt));
        self.frame_times.push(dt);
        if self.frame_times.len() > 60 {
            self.frame_times.remove(0);
        }
        let avg = self.frame_times.iter().sum::<f32>() / self.frame_times.len() as f32;
        self.frame_ms = avg * 1000.0;
        self.fps = 1.0 / avg.max(1e-5);

        // which body are we on?
        let t = self.utime();
        let pos = self.cosmos.positions(t);
        let sys = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
        let dom = self.cosmos.dominant(&pos, sys);
        if dom != self.frame_body {
            self.switch_frame(dom, &pos, t);
        }
        let fb = self.frame_body;
        let data = self.cosmos.bodies[fb].data.clone();
        let stamps = self.body_stamps[fb].clone();

        // player
        let tc = crate::perf::Stopwatch::new();
        crate::vehicle::world::refresh_decks(self);
        crate::worldphys::refresh_index(self);
        let mut things = crate::worldphys::things_near(self);
        things.extend(self.bridge_solid(self.player.pos).map(|solid| crate::player::Thing { id: 0, solid, vel: DVec3::ZERO, spin: DVec3::ZERO, com: DVec3::ZERO, firm: 1.0 }));
        // (ground agent: and the rock of the cave mouths, which nobody walks into yet)
        let colliders: Vec<(DVec3, f32)> = self.arches.near_caves(self.player.pos, 60.0).iter().map(|c| c.collider()).collect();
        let current = if self.player.water_depth > 0.2 {
            let (site, p) = (self.sites[fb], self.player.pos);
            let l = site.to_local(p);
            let (ex, eu, ez) = site.axes_at(p);
            DMat3::from_cols(ex, eu, ez) * crate::worldphys::current(&data, &stamps, &site, l.x, l.z)
        } else {
            DVec3::ZERO
        };
        self.perf.cpu("sim colliders", tc.ms());
        let input = if self.console.open || self.cinematic.takes_input() { Input::default() } else { self.input };
        // third person: the motor, the stance and the camera's pitch limits (character/mod.rs)
        let input = crate::character::merge_actions(self, input);
        crate::character::pre_update(self, &input);
        let env_gm = universe::G_CONST * self.cosmos.bodies[fb].mass;
        let rot = self.cosmos.orientation(fb, t);
        let tide = rot.transpose() * self.cosmos.tide(&pos, fb, pos[fb] + rot * self.player.pos);
        let arches = self.arches.near(self.player.pos, 150.0);
        let stacks = self.arches.near_stacks(self.player.pos, 150.0);
        let blocks = self.arches.near_blocks(self.player.pos, 150.0);
        let env = Env {
            body: &data,
            stamps: &stamps,
            gm: universe::G_CONST * self.cosmos.bodies[fb].mass,
            forest: Some(&self.forest),
            colliders: &colliders,
            things: &things,
            current,
            arches: &arches,
            stacks: &stacks,
            blocks: &blocks,
            tide,
            spin: self.cosmos.spin(fb),
            gravity_scale: self.settings.gravity_scale as f64,
            air: crate::physics::AIR_DENSITY * self.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0) as f64,
            air_drag: self.settings.air_drag,
            time: self.time,
            wind: self.settings.wind,
        };
        self.player.gravity_mult = self.settings.player_gravity_scale;
        let t = crate::perf::Stopwatch::new();
        if !self.in_a_vehicle() && !crate::ragdoll::player_locked(self) && !crate::interact::player_locked(self) {
            self.player.update(dt, input, &env);
        }
        self.perf.cpu("sim player", t.ms());
        self.guarded("rigid bodies", |e| crate::worldphys::step_entities(e, dt as f64));
        // (the chase camera moves the player, so this comes after the player's own update)
        self.guarded("vehicles", |e| crate::vehicle::world::step(e, dt as f64));
        self.guarded("city life", |e| crate::city_life::tick(e, dt));
        self.guarded("road network", |e| crate::roadnet::tools::step(e));
        self.guarded("traffic", |e| crate::traffic::world::step(e, dt as f64));
        // contextual interactions move the actors (interact/), then every rag doll takes a physics step (ragdoll.rs)
        self.guarded("interactions", |e| crate::interact::tick(e, dt, &input));
        self.guarded("rag dolls", |e| crate::ragdoll::step_all(e, dt));
        // the character's facing, state, camera and body (after the chase camera, which moves the player)
        self.guarded("player character", |e| crate::character::tick(e, dt, &input));

        // scripts
        {
            let local = self.player_local();
            let mut c = self.scripts.ctx.borrow_mut();
            c.player_pos = [local.x as f32, local.y as f32, local.z as f32];
            c.time = self.time;
            c.world = Some((data.clone(), self.sites[fb], stamps.clone()));
            let star_dir = self.cosmos.star().filter(|s| *s != fb).map(|s| (rot.transpose() * (pos[s] - pos[fb] - rot * self.player.pos)).normalize_or_zero());
            c.phys = crate::script::ScriptPhys {
                gm: env_gm * self.settings.gravity_scale as f64,
                radius: data.radius,
                air: crate::physics::AIR_DENSITY * self.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0) as f64,
                time_of_day: self.tod_exact,
                day: self.day,
                sun_elevation: star_dir.map(|d| d.dot(self.player.up).clamp(-1.0, 1.0).asin().to_degrees()).unwrap_or(90.0),
                player_in_water: self.player.in_water,
                player_underwater: self.player.head_under_water,
            };
            c.home_body = fb == self.cosmos.home;
            // (ids stay unique with the highest ones unloaded: the world store remembers its highest)
            // (`agent::tick` has seen to it for the list as it was at the end of the last update)
            if !self.agent.knows_list(c.entities.len(), c.entities.last().map(|e| e.id)) {
                c.next_id = c.next_id.max(c.entities.iter().map(|e| e.id).max().unwrap_or(0));
            }
            c.next_id = c.next_id.max(self.world.store.max_id);
        }
        let t = crate::perf::Stopwatch::new();
        self.guarded("scripts", |e| e.scripts.update(dt as f64, &mut e.script_inited));
        self.perf.cpu("sim scripts", t.ms());
        let (cmds, logs) = {
            let mut c = self.scripts.ctx.borrow_mut();
            (std::mem::take(&mut c.commands), std::mem::take(&mut c.logs))
        };
        for l in logs {
            self.console.print(format!("[script] {l}"));
        }
        for cmd in cmds {
            match self.exec(&cmd) {
                Ok(s) if !s.is_empty() => self.console.print(s),
                Err(e) => self.console.print(format!("error: {e}")),
                _ => {}
            }
        }
        // NPCs walk their routes; the minimap follows the player
        let t = crate::perf::Stopwatch::new();
        self.guarded("site traffic", |e| crate::architect::site_traffic::tick(e, dt));
        let trains = crate::perf::Stopwatch::new();
        self.guarded("trains", crate::architect::railways::running::tick);
        self.perf.cpu("sim trains", trains.ms());
        self.guarded("population", |e| crate::population::tick(e, dt));
        self.guarded("npcs and maps", |e| crate::navmap_api::tick(e, dt));
        self.perf.cpu("sim npcs", t.ms());
        // felled trees fall and lie; stumps rot, trees grow back
        let t = crate::perf::Stopwatch::new();
        self.guarded("destruction", |e| crate::destruction::tick(e, dt));
        self.guarded("breakables", |e| crate::breakables::tick(e, dt));
        self.perf.cpu("sim destruction", t.ms());
        // play time and autosave
        self.guarded("autosave", |e| crate::savegame::tick(e, dt));
        // game UI: what scripts asked for, and toasts running out
        crate::game_ui::script_requests(self);
        // missions and gameplay systems: what scripts asked for, then one step of the rules
        self.guarded("gameplay requests", |e| crate::gameplay_api::script_requests(e));
        let t = crate::perf::Stopwatch::new();
        self.guarded("gameplay", |e| crate::gameplay_api::tick(e, dt));
        self.perf.cpu("sim gameplay", t.ms());
        // skeletons and moving parts of glTF models
        let t = crate::perf::Stopwatch::new();
        self.guarded("animation", |e| crate::anim::tick(e, dt));
        self.perf.cpu("sim animation", t.ms());
        let t = crate::perf::Stopwatch::new();
        crate::particles::script_requests(self);
        crate::swell::falls_tick(self);
        self.guarded("particles", |e| crate::particles::tick(e, dt));
        self.perf.cpu("sim particles", t.ms());
        // cutscenes: camera, actors, lights, dialogue, subtitles
        self.guarded("cutscenes", |e| crate::cinematic::tick(e, dt));
        self.game_ui.tick(dt);
        crate::rumble::tick(self, dt);
        // what the player hears
        let t = crate::perf::Stopwatch::new();
        self.guarded("audio", |e| crate::audio::tick(e, dt));
        self.perf.cpu("sim audio", t.ms());
        // eye adaptation: open up the exposure under the forest canopy
        let eye = self.player.eye();
        let dir = eye.normalize_or_zero();
        let mut target = 1.0;
        if data.biome.vegetation && dir.length_squared() > 0.5 {
            let above = (eye.length() - data.radius) as f32;
            if above < data.max_height + 100.0 {
                let up = dir.as_vec3();
                let gh = data.height_dir(dir, &stamps);
                let n = data.normal_dir(dir, &stamps, 1.0);
                let dens = data.forest_density(WPos::from_d(dir * data.radius), up, gh, 1.0 - n.dot(up));
                target = 1.0 + 1.3 * dens * (1.0 - noise::smoothstep(8.0, 30.0, above - gh));
            }
        }
        self.exposure_adapt += (target - self.exposure_adapt) * (dt * 1.5).min(1.0);
        let t = crate::perf::Stopwatch::new();
        self.stream(48);
        self.perf.cpu("stream", t.ms());
        // events, deferred API replies (wait, poll_events), recorder
        crate::agent::tick(self, dt);
    }

    /// Mass, weight and what the physics is doing with an entity, for `get_entity` and scripts.
    fn entity_physics(&self, e: &Entity) -> Value {
        let b = self.body_or_home(&e.body);
        let rt = &self.cosmos.bodies[b];
        let p = crate::physics::mass_props(e);
        let y = if e.snap_to_ground { self.ground_on(b, e.position[0] as f64, e.position[2] as f64) as f64 + e.position[1] as f64 } else { e.position[1] as f64 };
        let g = self.cosmos.gravity(b, (rt.def.radius + y).max(1.0)) * self.settings.gravity_scale as f64;
        let st = self.rigid.get(&e.id);
        let m = crate::physics::material(p.material).unwrap();
        json!({
            "dynamic": e.dynamic, "material": p.material, "mass": p.mass, "volume": p.volume, "density": p.density,
            "gravity": g, "weight": p.mass * g, "floats_in_water": p.mass / crate::physics::Rigid::from_entity(e).volume < crate::physics::WATER_DENSITY,
            "restitution": e.restitution.map(|x| x as f64).unwrap_or(m.restitution), "friction": e.friction.map(|x| x as f64).unwrap_or(m.friction),
            "on_ground": st.map(|s| s.contact.on_ground), "submerged": st.map(|s| s.contact.submerged), "asleep": st.map(|s| s.asleep),
        })
    }

    pub fn stream(&mut self, max_uploads: usize) {
        let cam = self.player.eye();
        let fb = self.frame_body;
        let uploads = self.forest.update(cam, &self.cosmos.bodies[fb].data, &self.body_stamps[fb], max_uploads);
        let t = crate::perf::Stopwatch::new();
        self.arches.update(cam, &self.cosmos.bodies[fb].data, &self.body_stamps[fb]);
        self.perf.cpu("arches", t.ms());
        let cleared = std::mem::take(&mut self.forest.cleared_slots);
        let t = crate::perf::Stopwatch::new();
        self.renderer.upload_tiles(&uploads, &cleared);
        self.perf.cpu("tile upload", t.ms());
        self.renderer.stats.tiles_uploaded = uploads.len() as u32;
    }

    /// Stream until every tile in view distance is resident (for screenshots/headless).
    pub fn settle(&mut self, max_secs: f32) {
        let t0 = Instant::now();
        loop {
            self.stream(512);
            let before = self.forest.resident_tiles();
            std::thread::sleep(std::time::Duration::from_millis(8));
            self.stream(512);
            // and the world cells being loaded around the camera (they arrive from the store's thread)
            crate::world::tick(self, 0.0);
            if self.forest.pending_count() == 0 && self.forest.resident_tiles() == before && crate::world::pending_loads(self) == 0 {
                break;
            }
            if t0.elapsed().as_secs_f32() > max_secs {
                break;
            }
        }
        // buildings in the detail this place wants, and the town meshes that were let go while nobody was near
        self.guarded("building tiers", crate::architect::lod::refresh);
        self.guarded("population", crate::population::arrive);
        self.make_town_meshes();
        self.guarded("car models", crate::vehicle::world::finish_models);
    }

    /// Make the generated meshes that live entities name and the renderer no longer has, all at once (the frame loop
    /// makes them as they come into view, a frame late).
    fn make_town_meshes(&mut self) {
        let missing: Vec<(String, Value)> = {
            let ctx = self.scripts.ctx.borrow();
            let mut seen = std::collections::HashSet::new();
            let used: Vec<&Entity> = ctx.entities.iter().filter(|e| !e.hidden && e.mesh.starts_with("arch:") && seen.insert(e.mesh.as_str())).collect();
            // (a library prop has a second mesh, for afar, and so has a patch of gardens)
            let far = used.iter().filter(|e| e.mesh.starts_with(crate::architect::props::MESH) || e.mesh.starts_with(crate::architect::yards::GARDEN)).map(|e| (format!("{}{}", e.mesh, crate::architect::props::FAR), crate::architect::props::far_recipe(&e.data)));
            used.iter().map(|e| (e.mesh.clone(), e.data.clone())).chain(far).filter(|m| !self.renderer.ent_meshes.contains_key(&m.0)).collect()
        };
        if missing.is_empty() {
            return;
        }
        let made: Vec<(String, crate::treegen::Mesh)> = {
            use rayon::prelude::*;
            missing.into_par_iter().filter_map(|(name, data)| crate::architect::kit::from_data(&data).map(|m| (name, m))).collect()
        };
        self.add_town_meshes(&made);
    }

    /// Position of an entity in the frame of body `b` (the body it is on).
    pub(crate) fn entity_body_pos(&self, e: &Entity, b: usize) -> DVec3 {
        Self::body_pos(&self.sites, &self.cosmos, &self.body_stamps, &self.snap_pos, e, b)
    }

    /// The deck of a highway bridge under a walker whose feet are at `p` (body frame): a slab as high as the deck is there.
    pub(crate) fn bridge_solid(&self, p: DVec3) -> Option<crate::solids::Solid> {
        let site = &self.sites[self.frame_body];
        let l = site.to_local(p);
        let y = crate::vehicle::world::bridge_under(self, l)?;
        let c = site.to_body(DVec3::new(l.x, y - 0.25, l.z));
        let (ex, up, ez) = site.axes_at(c);
        Some(crate::solids::Solid::new(crate::solids::Kind::Box, c, DMat3::from_cols(ex, up, ez), DVec3::new(1.5, 0.25, 1.5)))
    }

    /// Push a dynamic entity with an impulse (N s) at a point (site frame). False: the physics does not have it yet.
    pub(crate) fn kick_body(&mut self, id: u32, j: DVec3, at: DVec3) -> bool {
        self.sims.values_mut().any(|s| s.push(id, j, at))
    }

    /// Forget a dynamic entity's resting state so the physics picks up a position written directly (Studio).
    pub(crate) fn wake_entity(&mut self, id: u32) {
        self.rigid.remove(&id);
    }

    /// (the same from the parts it reads, for the frame's entity loop, which runs on all cores)
    fn body_pos(sites: &[universe::Site], cosmos: &universe::Cosmos, stamps: &[Arc<Stamps>], snap_pos: &SnapPos, e: &Entity, b: usize) -> DVec3 {
        let (p, new) = Self::body_pos_from(sites, cosmos, stamps, &snap_pos.read().unwrap_or_else(|e| e.into_inner()), e, b);
        if let Some(new) = new {
            Self::keep_snapped(snap_pos, [(e.id, new)]);
        }
        p
    }

    /// Keep where entities on the ground stand.
    fn keep_snapped(snap_pos: &SnapPos, new: impl IntoIterator<Item = (u32, Snapped)>) {
        let mut kept = snap_pos.write().unwrap_or_else(|e| e.into_inner());
        // (entities come and go: start again rather than keep the places of those that are gone)
        if kept.len() > 200_000 {
            kept.clear();
        }
        kept.extend(new);
    }

    /// `body_pos` from the places already known, and what to keep if it had to be worked out. (Many threads placing
    /// entities hold the one map open for reading together: taking the lock for each entity, and writing to it
    /// between, had them all wait for each other.)
    fn body_pos_from(sites: &[universe::Site], cosmos: &universe::Cosmos, stamps: &[Arc<Stamps>], known: &rustc_hash::FxHashMap<u32, Snapped>, e: &Entity, b: usize) -> (DVec3, Option<Snapped>) {
        let site = &sites[b];
        let (x, y, z) = (e.position[0] as f64, e.position[1] as f64, e.position[2] as f64);
        if !e.snap_to_ground {
            return (site.to_body(DVec3::new(x, y, z)), None);
        }
        let ground = Self::ground_id(cosmos, stamps, b); // (kept per entity)
        if let Some((at, body, g, p)) = known.get(&e.id)
            && *at == e.position && *body == b && *g == ground {
                return (*p, None);
            }
        let dir = site.dir(x, z);
        let h = cosmos.bodies[b].data.height_dir(dir, &stamps[b]) as f64;
        let p = dir * (site.radius + h + y);
        (p, Some((e.position, b, ground, p)))
    }

    // ------------------------------------------------------------------ render

    /// Sun (or moonlight) for the camera: direction, colour, intensity, ambient, night factor.
    /// `sin_el` is the sine of the sun's elevation above the local horizontal, `moon` where the night's light comes
    /// from and how strong it is (`moonlight`).
    fn sun_light(sun: Vec3, sin_el: f32, alt: f64, radius: f64, air: f32, moon: (Vec3, f32)) -> (Vec3, Vec3, f32, f32, f32) {
        // from high up the horizon dips, so the sun stays visible for longer
        let dip = (radius / (radius + alt.max(0.0))).clamp(-1.0, 1.0).acos() as f32;
        let el = (sin_el.clamp(-1.0, 1.0).asin() + dip).min(std::f32::consts::FRAC_PI_2);
        let elev = el.sin();
        // the same air the sky is made of (skyatmo.rs)
        let trans = Vec3::ONE.lerp(crate::skyatmo::sun_transmittance(alt, elev.max(-0.012) as f64), air);
        // (on the ground the last sun is lost behind trees and hills; the clouds keep it until it is well down)
        let day = noise::smoothstep(-0.012, 0.09, elev);
        let night = 1.0 - noise::smoothstep(-0.12, 0.12, elev);
        if elev > -0.034 {
            (sun, trans, 3.0 * day, 0.75, night)
        } else {
            (moon.0, Vec3::new(0.55, 0.65, 1.0), 0.36 * moon.1, 1.0, night)
        }
    }

    /// The light of the night at a place with this sky: the direction (body frame) and strength (1 = a full moon as big
    /// as ours, high up) of the brightest moon or planet above the horizon, by its phase, its size in the sky and the
    /// eclipse it may be in. With none up, the faint light of the stars from overhead.
    fn moonlight(sky: &universe::Sky, up: DVec3) -> (DVec3, f32) {
        let mut best = (up, 0.0f32);
        for b in sky.bodies.iter().filter(|b| b.kind != BodyKind::Star) {
            let size = b.angular_diameter / 0.5;
            let size = if size < 1.0 { size * size } else { (1.0 + 0.3 * size.ln()).min(1.5) };
            let up_there = noise::smoothstep(-0.01, 0.12, b.dir.dot(up) as f32);
            let s = (b.phase.clamp(0.0, 1.0).powf(1.3) * (1.0 - 0.97 * b.in_shadow.clamp(0.0, 1.0)) * size) as f32 * up_there;
            if s > best.1 {
                best = (b.dir, s);
            }
        }
        if best.1 > STARLIGHT { best } else { (up, STARLIGHT) }
    }

    /// Where the camera is and where it looks (body frame), and a field of view in degrees
    /// when the rig sets its own. "first" is the player's eyes; the other views stand back
    /// from the player with a long lens, which is what gives 2.5D its flat look.
    fn camera_rig(&self) -> (DVec3, DVec3, Option<f32>) {
        if let Some(c) = crate::cinematic::camera_override(self) {
            return c;
        }
        if let Some((eye, look)) = self.photo {
            return (eye, look, None);
        }
        if let Some(c) = crate::character::camera(self) {
            return c;
        }
        let p = &self.player;
        let look = match self.settings.view.as_str() {
            "iso" => p.heading * 0.777 - p.up * 0.629,   // 39 degrees down
            "top" => p.heading * 0.035 - p.up * 0.9994,
            "side" => -p.right() * 0.951 - p.up * 0.309, // from the player's right, 18 degrees down
            _ => return (p.eye(), p.forward(), None),
        };
        let look = look.normalize();
        let dist = self.settings.view_distance as f64;
        let eye = p.eye();
        // Raise the camera over ground between it and the player (W12): a slope or ridge behind the player
        // hid them in side and iso views. The camera keeps its bearing and distance and looks down more
        // steeply, as little as clears every sample of the ground under the line of sight by 2.5 m.
        let fb = self.frame_body;
        let (r, up) = (self.cosmos.bodies[fb].def.radius, eye.normalize_or_zero());
        let flat = -(look - up * look.dot(up));
        let back = flat.normalize_or_zero();
        if back == DVec3::ZERO || self.settings.view == "top" {
            return (eye - look * dist, look, Some(24.0));
        }
        let data = &self.cosmos.bodies[fb].data;
        let stamps = &self.body_stamps[fb];
        let eye_h = eye.length() - r;
        let base = (-look.dot(up)).clamp(-1.0, 1.0).asin();
        let mut el = base;
        for i in 1..=12 {
            let x = dist * i as f64 / 12.0 * base.cos();
            let q = eye + back * x;
            let g = data.height_dir(q.normalize(), stamps) as f64;
            el = el.max(((g + 2.5 - eye_h) / x).atan());
        }
        let el = el.min(80f64.to_radians());
        if el <= base + 1e-4 {
            return (eye - look * dist, look, Some(24.0));
        }
        let look = (-back * el.cos() - up * el.sin()).normalize();
        (eye - look * dist, look, Some(24.0))
    }

    pub fn build_frame(&mut self, width: u32, height: u32, with_hud: bool) -> FrameOwned {
        let mut f = self.frame_parts(width, height, with_hud);
        let ms = f.select_entities();
        self.perf.cpu("bf ent select", ms);
        f
    }

    /// `build_frame` without the choice of the entities to draw, which needs nothing of the engine
    /// (`FrameOwned::select_entities`).
    fn frame_parts(&mut self, width: u32, height: u32, with_hud: bool) -> FrameOwned {
        // (the first thing in a frame that needs the renderer: from here on it has to be done with the last one)
        self.renderer.wait();
        crate::gpulost::drawing(crate::gpulost::Scene { eye: self.player_local().as_vec3().to_array(), yaw: self.yaw_deg(), hour: self.settings.time_of_day });
        self.skin.catch_up(&mut self.renderer.skin);
        self.skin.look(&self.renderer);
        let fb = self.frame_body;
        let t = self.utime();
        let pos = self.cosmos.positions(t);
        let rots: Vec<DMat3> = (0..pos.len()).map(|i| self.cosmos.orientation(i, t)).collect();
        self.cinematic.aspect = width as f32 / height.max(1) as f32;
        let (eye, look, rig_fov) = self.camera_rig();
        let radius = self.cosmos.bodies[fb].def.radius;
        let cam_dir = if eye.length_squared() > 1.0 { eye.normalize() } else { DVec3::Y };
        {
            // (ground agent) near the ground the lean terrain pipelines pay (the walk bench); higher up, drawing the
            // nodes in groups by pipeline cost more than it saved (the cruise bench, 35 m up): one pipeline there
            let agl = eye.length() - radius - self.cosmos.bodies[fb].data.height_dir(cam_dir, &self.body_stamps[fb]) as f64;
            self.lean_terrain = if self.lean_terrain { agl < 15.0 } else { agl < 8.0 };
        }
        // the render frame follows the camera in steps (a tangent frame at an anchor point)
        let (aup, aeast) = match self.anchor {
            Some((u, e)) if u.dot(cam_dir) > 0.999_987_5 => (u, e),
            Some((_, e)) => {
                let t = e - cam_dir * e.dot(cam_dir);
                (cam_dir, if t.length_squared() > 1e-12 { t.normalize() } else { universe::east_north(cam_dir).0 })
            }
            None => (cam_dir, universe::east_north(cam_dir).0),
        };
        let a = DMat3::from_cols(aeast, aup, aeast.cross(aup)).transpose(); // frame body -> render
        // when the anchor steps, last frame's history (TAA, Hi-Z, shadow cache) is in the old axes
        let mut rebase = None;
        let mut reanchored = self.anchor.is_none();
        if let Some((u0, e0)) = self.anchor
            && (u0 != aup || e0 != aeast) {
                let a0 = DMat3::from_cols(e0, u0, e0.cross(u0)).transpose();
                let rot = (a0 * a.transpose()).as_mat3(); // new render axes -> old
                rebase = Some((Mat4::from_mat3(rot), (a * (self.prev_eye - aup * radius)).as_vec3()));
                reanchored = true;
            }
        self.anchor = Some((aup, aeast));
        self.prev_eye = eye;
        let cam_sys = pos[fb] + rots[fb] * eye;
        let alt = eye.length() - radius;

        let s = &self.settings;
        let fwd = (a * look).as_vec3().normalize();
        let cam_up = self.cinematic.roll_up(fwd, (a * self.player.up).as_vec3());
        let aspect = width as f32 / height.max(1) as f32;
        let fov = rig_fov.unwrap_or(s.fov).to_radians();
        let proj = glam::camera::rh::proj::directx::perspective_infinite_reverse(fov, aspect, 0.1);
        let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, fwd, cam_up);
        let vp = proj * view;

        // light
        let atmosphere = self.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0);
        let in_space = if atmosphere < 0.01 { 1.0 } else { noise::smoothstep(12_000.0, 60_000.0, alt as f32) };
        let (sun_r, sin_el) = match self.cosmos.star() {
            Some(st) if st != fb => {
                let d = rots[fb].transpose() * (pos[st] - cam_sys).normalize_or_zero();
                ((a * d).as_vec3(), d.dot(cam_dir) as f32)
            }
            _ => (Vec3::new(0.3, 0.9, 0.3).normalize(), 0.9),
        };
        let moon = if sin_el < 0.05 { Self::moonlight(&self.cosmos.sky(t, fb, eye), cam_dir) } else { (cam_dir, STARLIGHT) };
        let (sun_dir, sun_col, sun_int, amb, night) = Self::sun_light(sun_r, sin_el, alt, radius, atmosphere * (1.0 - in_space), ((a * moon.0).as_vec3(), moon.1));
        let sun_body = (a.transpose() * sun_r.as_dvec3()).as_vec3();
        // How dark the night is: 0 by day and through civil twilight, 1 once the sun is well under the
        // horizon. Night stays dark instead of being exposed up to look like day.
        let dark = noise::smoothstep(0.01, 0.22, -sin_el) * (1.0 - in_space);
        // Under an overcast sky little direct sun gets through; above the cloud it shines as ever.
        let overcast = noise::smoothstep(0.55, 0.95, s.cloud_cover) * atmosphere;
        let sun_int = sun_int * (1.0 - 0.97 * overcast * (1.0 - noise::smoothstep(1900.0, 4300.0, alt as f32)));
        // Thick fog takes the sun's beam apart: no hard shadows under it, and only a pale disc in the sky.
        let fog = {
            let d = &self.cosmos.bodies[fb].data;
            let sea = if d.has_water { d.sea_level as f64 } else { 0.0 };
            let foot = if fog_is_thick(s) { (d.height_dir(cam_dir, &self.body_stamps[fb]) as f64 - sea).clamp(0.0, 1500.0) } else { 0.0 };
            fog_of(s, foot as f32, (alt - sea).max(0.0) as f32, (sin_el * atmosphere).max(0.0))
        };
        let sun_int = sun_int * fog.2;
        // moonlight comes up as the twilight goes, and is far weaker than the afterglow
        // the town round the camera (what its cars mirror), and how it is lit, for the colour of its night
        let at = self.sites[fb].to_local(cam_dir * self.cosmos.bodies[fb].data.radius);
        let built_up = crate::architect::agent::built_up(at.x as f32, at.z as f32);
        let city_light = if night > 0.0 || dark > 0.0 {
            crate::architect::agent::city_light(at.x as f32, at.z as f32) * atmosphere
        } else {
            0.0
        };
        // (a town's lamps drown the moon: the eye sets itself by them)
        let sun_int = if sun_dir.dot(sun_r) < 0.9 { sun_int * 0.8 * (0.05 + 0.95 * dark) * (1.0 - 0.7 * city_light) } else { sun_int };
        // the same light as it reaches the clouds: no cloud in its way, and the air above them alone
        let by_sun = sun_dir.dot(sun_r) >= 0.9;
        let high_sun = |h: f64| {
            let c = if by_sun {
                Vec3::ONE.lerp(crate::skyatmo::sun_transmittance((alt + 1.0).max(h), sin_el as f64), atmosphere) * 3.0
            } else {
                sun_col * sun_int * 0.45
            };
            [c.x, c.y, c.z, 0.0]
        };
        let sd = s.shadow_distance;
        let splits = [0.1, sd * 0.035, sd * 0.11, sd * 0.32, sd];
        // camera position relative to the anchor point (y = height above the datum)
        let cam_anchor = (a * (eye - aup * radius)).as_vec3();
        let force_shadows = std::mem::take(&mut self.shadow_force) || reanchored;
        let shadow_plan = self.shadow_sched.plan(cam_anchor, crate::shadows::Look { dir: fwd, up: cam_up, zoom: [proj.x_axis.x, proj.y_axis.y] }, sun_dir, &splits, self.renderer.shadow_res, [1, s.shadow_update_near, s.shadow_update_mid, s.shadow_update_far], force_shadows);
        let cascades = shadow_plan.vp;
        let main_planes = renderer::frustum_planes(&vp, false, true);
        let mut cull_planes = [[Vec4::ZERO; 6]; NUM_VIEWS];
        cull_planes[0] = main_planes;
        for c in 0..4 {
            cull_planes[c + 1] = renderer::frustum_planes(&cascades[c], true, false);
        }

        // bodies handed to the GPU: the frame body first, then the nearest others
        let mut order: Vec<usize> = (0..pos.len()).filter(|&i| i != fb && self.cosmos.bodies[i].def.kind != BodyKind::Star).collect();
        order.sort_by(|&x, &y| (pos[x] - cam_sys).length_squared().total_cmp(&(pos[y] - cam_sys).length_squared()));
        order.insert(0, fb);
        order.truncate(MAX_GPU_BODIES);
        let mut planets: Vec<u8> = Vec::with_capacity(renderer::PLANETS_SIZE as usize);
        let part = crate::perf::Stopwatch::new();
        let mut biome_lut = vec![[0.0f32; 4]; 8 * crate::biomes::LUT_CELLS * crate::biomes::LUT_VEC4];
        let mut biome_vary = vec![[0.0f32; 4]; 8 * crate::biomes::LUT_CELLS * crate::biomes::VARY_VEC4];
        let mut layers = vec![procgen::GpuLayer::zeroed(); MAX_GPU_BODIES * procgen::MAX_LAYERS];
        let mut shape_lut = vec![[0u32; 4]; crate::biomes::GRID * crate::biomes::GRID];
        let mut map: Option<crate::geomap::MapSrc> = None; // the nearest body that is drawn from a map: its map
        let mut shaped = false; // a body needs the shape field: this frame is drawn with the pipelines that have it
        let mut edit_bodies: Vec<(u32, usize)> = vec![]; // (GPU body, body) of the bodies drawn, for their terrain edits
        let mut nodes: Vec<Node> = vec![];
        let mut shadow_nodes: Vec<Node> = vec![];
        let mut casters = crate::shadows::CasterCull::OFF;
        let mut shadow_node_counts = [0u32; 4];
        let mut shadow_node_first = [0u32; 4];
        let mut frames: Vec<(usize, DMat3, DVec3)> = vec![]; // body, body -> render, centre
        for gi in 0..MAX_GPU_BODIES {
            let Some(&i) = order.get(gi) else {
                planets.extend_from_slice(bytemuck::bytes_of(&BodyGpu::zeroed()));
                continue;
            };
            let (b2r, cam_i) = if i == fb { (a, eye) } else { (a * (rots[fb].transpose() * rots[i]), rots[i].transpose() * (cam_sys - pos[i])) };
            let center = -(b2r * cam_i);
            frames.push((i, b2r, center));
            let d = &self.cosmos.bodies[i].data;
            let def = &self.cosmos.bodies[i].def;
            let cw = WPos::from_d(cam_i);
            let col = |k: usize, w: f32| {
                let c = b2r.col(k);
                [c.x as f32, c.y as f32, c.z as f32, w]
            };
            let flags = d.has_water as i32 | (d.biome.vegetation as i32) << 1 | ((def.atmosphere > 0.01) as i32) << 2 | (d.earth as i32) << 3 | (d.geo.is_some() as i32) << 4 | ((d.crest * 256.0) as i32) << 8;
            if map.is_none() {
                map = if d.earth { Some(crate::geomap::MapSrc::Earth) } else { d.geo.clone().map(crate::geomap::MapSrc::Simulated) };
            }
            let bi = &d.biome;
            planets.extend_from_slice(bytemuck::bytes_of(&BodyGpu {
                center: [center.x as f32, center.y as f32, center.z as f32, d.radius as f32],
                rot0: col(0, d.sea_level),
                rot1: col(1, f32::from_bits(d.seed)),
                rot2: col(2, bi.polar),
                cam_i: [cw.i.x, cw.i.y, cw.i.z, flags],
                cam_f: [cw.f.x, cw.f.y, cw.f.z, d.base],
                layers: [(gi * procgen::MAX_LAYERS) as u32, d.layers.len() as u32, d.forest_kn.0 as u32 | d.forest_kn.1 << 16, d.conifer_kn.0 as u32 | d.conifer_kn.1 << 16],
                biome0: [bi.forest_lo, bi.forest_hi, bi.treeline[0], bi.treeline[1]],
                biome1: [bi.conifer_line[0], bi.conifer_line[1], bi.snow_line[0], bi.snow_line[1]],
                tint_a: match &d.climate {
                    Some(c) if c.home.is_some() => {
                        let r = c.gpu_far_remap();
                        [f32::from_bits(r[0]), f32::from_bits(r[1]), f32::from_bits(r[2]), d.flora.as_ref().map(|f| f.base.grass_height).unwrap_or(1.0)]
                    }
                    _ => [bi.tint_a[0], bi.tint_a[1], bi.tint_a[2], d.flora.as_ref().map(|f| f.base.grass_height).unwrap_or(1.0)],
                },
                // (a body with a climate always has plants, so its own colours are free for the showcase's home site)
                tint_b: match &d.climate {
                    Some(c) if c.showcase > 0.0 || c.home_tm.is_some() => c.gpu_showcase(),
                    _ => [bi.tint_b[0], bi.tint_b[1], bi.tint_b[2], 0.0],
                },
                clim: match &d.climate {
                    Some(c) => [1.0 + c.grad, c.lapse, f32::from_bits(c.temp_kn.0 as u32 | c.temp_kn.1 << 16), f32::from_bits(c.moist_kn.0 as u32 | c.moist_kn.1 << 16)],
                    None => [0.0; 4],
                },
                az: {
                    let mut a = [0.0f32; 12];
                    if let Some(c) = &d.climate {
                        a[..crate::biomes::AZONAL.len()].copy_from_slice(&c.azonal);
                        a[9] = c.shadow_d; // (ground agent) az2.y: reach of the rain shadow; z, w: the planet's temperature and wetness offsets
                        a[10] = c.t0;
                        a[11] = c.wet0;

                    }
                    a
                },
                // (ground agent) the per-biome shape table only fits once: the body the camera is on has it
                // (shape1.w carries the last word of the showcase's far_remap, see tint_a)
                shape: {
                    let mut s = d.shape.as_ref().map(|s| s.gpu(gi == 0)).unwrap_or([0.0; 8]);
                    if let Some(c) = d.climate.as_ref().filter(|c| c.home.is_some()) {
                        s[7] = f32::from_bits(c.gpu_far_remap()[3]);
                    }
                    s
                },
            }));
            // (and a simulated planet: GEO_CODE in planet.wgsl)
            shaped |= d.shape.as_ref().is_some_and(|s| s.field) || d.geo.is_some();
            if let (0, Some(l)) = (gi, d.shape.as_ref().and_then(|s| s.lut_gpu())) {
                shape_lut.copy_from_slice(&l);
            }
            if let Some(c) = &d.climate {
                let n = crate::biomes::LUT_CELLS * crate::biomes::LUT_VEC4;
                for (k, v) in c.lut.iter().enumerate() {
                    biome_lut[gi * n + k] = v.to_array();
                }
                let n = crate::biomes::LUT_CELLS * crate::biomes::VARY_VEC4;
                for (k, v) in c.vary.iter().enumerate() {
                    biome_vary[gi * n + k] = v.to_array();
                }
            }
            for (k, l) in d.layers.iter().enumerate() {
                layers[gi * procgen::MAX_LAYERS + k] = *l;
            }
            edit_bodies.push((gi as u32, i));
            let mut view = BodyView { index: gi as u32, id: i as u32, data: d, stamps: &self.body_stamps[i], cam: cam_i, center_rel: center, b2r, planes: Some(main_planes.map(|p| p.as_dvec4())), max_dist: f64::INFINITY };
            if i == fb {
                self.terrain.look_ahead(i as u32, &self.cosmos.bodies[i].data, &self.body_stamps[i], cam_i);
            }
            self.terrain.select(&view, &mut nodes, 8192);
            if i == fb {
                // shadow casters: everything near the camera, sorted so each cascade draws a prefix
                view.max_dist = sd as f64 * 1.1;
                view.planes = None;
                self.terrain.sphere_log = Some(vec![]);
                self.terrain.ground_log.clear();
                self.terrain.select(&view, &mut shadow_nodes, 8192);
                let spheres = self.terrain.sphere_log.take().unwrap_or_default();
                let shadow_planes = [cull_planes[1], cull_planes[2], cull_planes[3], cull_planes[4]];
                // (ground agent) each node travels with its bounding sphere, so that every cascade can
                // then drop the nodes whose shadow cannot reach anything the camera sees
                let mut keyed: Vec<(Node, Vec4)> = shadow_nodes.iter().copied().zip(spheres.iter().copied()).collect();
                let counts = crate::shadows::sort_casters(&mut keyed, &spheres, &shadow_planes);
                let intervals = [1, s.shadow_update_near, s.shadow_update_mid, s.shadow_update_far];
                casters = crate::shadows::CasterCull::new(&main_planes, sun_dir, &splits, intervals, &self.terrain.ground_log);
                (shadow_nodes, shadow_node_first, shadow_node_counts) = Terrain::cull_shadow_casters(&keyed, counts, &main_planes, sun_dir, &splits, intervals, 8192);
            }
        }
        self.perf.cpu("bf bodies", part.ms()); // (the parts of "build frame")
        planets.extend_from_slice(bytemuck::cast_slice(&layers));
        // The terrain edits of the bodies drawn, with their hash grid (stamp_grid.rs), go to the GPU only when they
        // change: thousands of them are megabytes.
        let key: Vec<(u32, u64)> = edit_bodies.iter().map(|&(gi, i)| (gi, self.body_stamps[i].generation())).collect();
        if key != self.gpu_edits_key {
            let t = crate::perf::Stopwatch::new();
            let bodies: Vec<(u32, &Stamps)> = edit_bodies.iter().map(|&(gi, i)| (gi, &*self.body_stamps[i])).collect();
            let ver = key.iter().fold(0u64, |h, (gi, g)| (h ^ g ^ (*gi as u64) << 56).wrapping_mul(0x100_0000_01b3));
            let lists: Vec<(u32, u64, usize)> = bodies.iter().map(|(gi, s)| (*gi, s.root(), s.len())).collect();
            // a few edits after those the buffer has are written behind them; anything else makes it again
            let added: Option<Vec<(u32, Stamp)>> = self.gpu_edits_tail.as_ref().filter(|(had, _)| had.len() == lists.len()).and_then(|(had, tail)| {
                let mut out = vec![];
                for ((gi, s), (had_gi, root, len)) in bodies.iter().zip(had) {
                    out.extend(s.added_since(*root, *len).filter(|_| gi == had_gi)?.iter().take(tail.room() + 1).map(|s| (*gi, *s)));
                }
                (out.len() <= tail.room()).then_some(out)
            });
            match (added, &mut self.gpu_edits_tail) {
                (Some(added), Some((had, tail))) => {
                    for (gi, s) in &added {
                        if let Some(writes) = tail.add(*gi, s) {
                            self.renderer.add_stamp_edit(&writes, tail.counts(), ver);
                        }
                    }
                    self.renderer.stamp_edits_ver = ver;
                    *had = lists;
                }
                _ => {
                    let edits = crate::stamp_grid::GpuEdits::build_within(&bodies, self.renderer.stamp_bytes_limit());
                    self.renderer.write_stamp_edits(&edits, ver);
                    // (not if some had to be left out)
                    let all = edits.edits.len() == lists.iter().map(|l| l.2).sum::<usize>();
                    self.gpu_edits_tail = all.then(|| (lists, edits.tail()));
                }
            }
            self.gpu_edits_key = key;
            self.perf.cpu("bf ground edits", t.ms());
        }
        // (ground agent) then the cirque lakes near the camera, kind 3 (the frame body is GPU body 0): see
        // Terrain::tarns_near and tarn_find in planet.wgsl, and its volcanoes (see procgen::Volcano, volc_get in
        // planet.wgsl). Each has its own 256 places in the stamps buffer, whatever the number of edits.
        let (mut tarns, mut volcs) = (vec![], vec![]);
        {
            let d = &self.cosmos.bodies[fb].data;
            // (only those whose summit can be above the camera's horizon: the rest cost every height on the GPU
            // for nothing; they come in out of sight, beyond the horizon of a smooth sphere)
            let ra = radius as f64;
            let hz = |h: f64| (ra / (ra + h.max(0.0) + 100.0)).acos();
            let near_v: Vec<&procgen::Volcano> = d.volcanoes.iter().filter(|v| {
                let reach = hz(alt) + hz((v.base + v.h * 1.1) as f64) + 1.3 * v.r as f64 / ra;
                cam_dir.dot(v.up.as_dvec3()).clamp(-1.0, 1.0).acos() < reach * 1.1 + 0.002
            }).collect();
            for (t, l) in self.terrain.tarns_near(fb as u32, d, cam_dir).iter().take(crate::stamp_grid::GPU_VOLC0) {
                tarns.push(GpuStamp { ci: [t.c.i.x, t.c.i.y, t.c.i.z, 0], cf: [t.c.f.x, t.c.f.y, t.c.f.z, t.r0], p: [*l, 3.0, 0.0, 0.0] });
            }
            for v in near_v.iter().take(crate::stamp_grid::GPU_VOLC0) {
                volcs.push(GpuStamp { ci: [v.c.i.x, v.c.i.y, v.c.i.z, 0], cf: [v.c.f.x, v.c.f.y, v.c.f.z, v.r], p: [v.base, v.h, v.kind as f32 + if v.active { 2.0 } else { 0.0 }, v.crater] });
            }
        }
        self.renderer.write_stamp_specials(&tarns, &volcs);
        let water_nodes: Vec<Node> = nodes.iter().filter(|n| n.info >> 31 == 1).copied().collect();
        crate::terrain::Terrain::sort_front_to_back(&mut nodes); // (ground agent) nearest first: hidden ground is rejected before it is shaded

        // the grass lattice: cells on the camera's cube face, origin snapped so it rarely moves
        let data = self.cosmos.bodies[fb].data.clone();
        let mut grass = Node::zeroed();
        let mut grass_cell = [0i32; 4];
        if data.biome.vegetation {
            let (face, u, v) = dir_to_face_uv(cam_dir);
            let duv = GRASS_SPACING / (radius * std::f64::consts::FRAC_PI_4);
            let (cx, cy) = (((u + 1.0) / duv).floor() as i64, ((v + 1.0) / duv).floor() as i64);
            let (ox, oy) = (cx.div_euclid(64) * 64, cy.div_euclid(64) * 64);
            let uv0 = [(-1.0 + ox as f64 * duv) as f32, (-1.0 + oy as f64 * duv) as f32];
            let origin = cube_dir(face, uv0[0] as f64, uv0[1] as f64) * radius;
            let wp = WPos::from_d(origin);
            grass = Node {
                center_rel: (a * (origin - eye)).as_vec3().to_array(),
                half: duv as f32,
                uv0,
                morph_start: (cx - ox) as f32,
                morph_end: (cy - oy) as f32,
                pos_i: wp.i.to_array(),
                // (bit 13: no alpine range or crag within 160 m, see BodyData::mountain_clear)
                info: face as u32 | (data.mountain_clear(&[cam_dir], 400.0) as u32) << 13,
                pos_f: wp.f.to_array(),
                cell: GRASS_SPACING as f32,
            };
            grass_cell = [ox as i32, oy as i32, 0, face as i32];
        }
        planets.extend_from_slice(bytemuck::bytes_of(&grass));
        planets.extend_from_slice(bytemuck::cast_slice(&grass_cell));
        planets.extend_from_slice(bytemuck::cast_slice(&biome_lut));
        planets.extend_from_slice(bytemuck::cast_slice(&shape_lut));

        let part = crate::perf::Stopwatch::new();
        // what each tile's plants read of the climate: worked out once per tile, sent when any changed
        // (and now and then regardless: the renderer's buffer is rebuilt empty when the slot count changes)
        let slots = self.forest.total_slots as usize;
        let mut aux_dirty = self.tile_aux.len() != slots || self.tile_aux_key.0 != self.forest.version || self.tile_aux_key.1 != fb;
        if aux_dirty {
            self.tile_aux = vec![(DVec3::NAN, [0.0; 16]); slots];
        }
        self.tile_aux_key = (self.forest.version, fb, self.tile_aux_key.2 + 1);
        // (it comes with the tile, from the job that made it)
        for (slot, origin, climate) in self.forest.climates.drain(..) {
            if let Some(x) = self.tile_aux.get_mut(slot as usize) {
                *x = (origin, climate);
                aux_dirty = true;
            }
        }
        // vegetation tiles: one camera-relative transform per slot
        let mut tile_xf = vec![TileXf::zeroed(); slots];
        {
            let (body, stamps) = (&self.cosmos.bodies[fb].data, &self.body_stamps[fb]);
            for (slot, geo) in self.forest.tiles() {
                if let (Some(xf), Some(x)) = (tile_xf.get_mut(slot as usize), self.tile_aux.get_mut(slot as usize)) {
                    *xf = TileXf::new(a * geo.frame, a * (geo.origin - eye));
                    if x.0 != geo.origin {
                        *x = (geo.origin, tile_climate(body, stamps, geo));
                        aux_dirty = true;
                    }
                }
            }
        }
        // agent-placed trees live in the site frame of the frame body
        let site = self.sites[fb];
        let site_frame = DMat3::from_cols(site.east, site.up, site.south);
        let site_origin = site.up * site.radius;
        let planted = self.forest.extra_slot as usize..(self.forest.extra_slot + crate::forest::EXTRA_SLOTS) as usize;
        if let Some(x) = tile_xf.get_mut(planted.clone()) {
            x.fill(TileXf::new(a * site_frame, a * (site_origin - eye)));
        }
        // felled trees: each in a loose slot with its own turned frame
        crate::destruction::write_xf(self, &mut tile_xf, a, eye);
        // felled trees and agent-placed ones are as dry as the country they stand in: each loose slot by
        // where its frame sits, the entities' slot by the site (with the slope of the dryness across it)
        {
            let (body, stamps) = (&self.cosmos.bodies[fb].data, &self.body_stamps[fb]);
            let mut put = |slot: usize, origin: DVec3, frame: Option<DMat3>, aux: &mut Vec<(DVec3, [f32; 16])>| {
                let key = (origin * 0.5).round();
                if let Some(x) = aux.get_mut(slot)
                    && x.0 != key {
                        let mut c = tile_climate(body, stamps, &crate::forest::TileGeo { origin, frame: frame.unwrap_or(DMat3::IDENTITY), water: f64::NAN });
                        if frame.is_none() {
                            (c[1], c[2]) = (0.0, 0.0);
                        }
                        *x = (key, c);
                        aux_dirty = true;
                    }
            };
            for slot in self.forest.loose_base as usize..(self.forest.loose_base + crate::forest::LOOSE_SLOTS) as usize {
                if let Some(x) = tile_xf.get(slot)
                    && x.r != [[0.0; 4]; 3] {
                        let rel = DVec3::new(x.r[0][3] as f64, x.r[1][3] as f64, x.r[2][3] as f64);
                        put(slot, eye + a.transpose() * rel, None, &mut self.tile_aux);
                    }
            }
            for slot in planted {
                put(slot, site_origin, Some(site_frame), &mut self.tile_aux);
            }
        }
        let tile_aux: Vec<[f32; 16]> = if aux_dirty || self.tile_aux_key.2 >= 90 {
            self.tile_aux_key.2 = 0;
            self.tile_aux.iter().map(|x| x.1).collect()
        } else {
            vec![]
        };

        self.perf.cpu("bf tiles", part.ms());
        let part = crate::perf::Stopwatch::new();
        // entities
        let mut ents = vec![];
        let mut lights = vec![];
        let mut rooms = vec![];
        // (taken out for the loop and put back after it, instead of copying thousands of entities every frame)
        let list: Vec<Entity> = std::mem::take(&mut self.scripts.ctx.borrow_mut().entities);
        let mut extra = vec![];
        // Most entities are plain placed meshes (a town is tens of thousands of building parts): where each stands
        // and its matrix are worked out on all cores; the others (trees, meshes not made yet) one by one after.
        #[derive(Default)]
        struct Placed {
            ents: Vec<EntityDraw>,
            lights: Vec<renderer::LightGpu>,
            rooms: Vec<crate::roomlight::RoomGpu>,
            /// places in the list of those that go one by one
            slow: Vec<usize>,
            /// parts of a town and props whose mesh is not made yet, and whether it is the one for afar
            asks: Vec<(usize, bool)>,
            /// cars parked by a plan
            cars: Vec<crate::vehicle::procedural::models::Standing>,
            /// places worked out anew
            places: Vec<crate::follow::New<EntPlace>>,
            /// those that moved since the last frame
            movers: Vec<crate::movers::Mover>,
            /// some entity is not where it was in the list
            moved: bool,
        }
        let (mut quick, fresh): (Vec<Placed>, Vec<(u32, Snapped)>) = {
            use rayon::prelude::*;
            let (sites, cosmos, stamps, meshes, anim, time) = (&self.sites, &self.cosmos, &self.body_stamps, &self.renderer.ent_meshes, &self.anims.inst, self.time);
            let town = &self.town_meshes;
            let frames = &frames;
            let known = self.snap_pos.read().unwrap_or_else(|e| e.into_inner());
            let known: &rustc_hash::FxHashMap<u32, Snapped> = &known;
            // (each new one took some 50 us to work out, so this lock is hardly ever waited for)
            let fresh: std::sync::Mutex<Vec<(u32, Snapped)>> = Default::default();
            let (places, places_sites) = &mut self.ent_places;
            if *places_sites != *sites {
                places.clear();
                places_sites.clone_from(sites);
            }
            let places = &*places;
            let mpp = (fov * 0.5).tan() * 2.0 / height as f32;
            let grounds: Vec<usize> = (0..cosmos.bodies.len().min(stamps.len())).map(|b| Self::ground_id(cosmos, stamps, b)).collect();
            let place = |out: &mut Placed, i: usize, e: &Entity, off: &mut isize| {
                if e.hidden {
                    return;
                }
                if e.mesh.starts_with("tree:") {
                    out.slow.push(i);
                    return;
                }
                let prop = e.mesh.starts_with(crate::architect::props::MESH);
                let mut mesh = match anim.get(&e.id) {
                    Some(i) if i.mesh == e.mesh => Some(i.range),
                    _ => meshes.get(&e.mesh).copied(),
                };
                let kit = prop || e.mesh.starts_with("arch:");
                let car = if kit { e.mesh.strip_prefix(crate::vehicle::procedural::models::PARKED) } else { None };
                if mesh.is_none() && !kit {
                    out.slow.push(i);
                    return;
                }
                let bi = if e.body.is_empty() { cosmos.home } else { cosmos.find(&e.body).unwrap_or(cosmos.home) };
                let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == bi) else { return };
                let ground = if e.snap_to_ground { grounds.get(bi).copied().unwrap_or(0) } else { 0 };
                let same = |k: &&EntPlace| k.body == bi && k.ground == ground && k.position == e.position && k.rotation == e.rotation && k.scale == e.scale;
                let kept = places.get(i, e.id, off);
                out.moved |= *off != 0;
                let made;
                let mut was = None;
                let kept = if let Some(k) = kept.filter(same) {
                    k
                } else {
                    let (wp, new) = Self::body_pos_from(sites, cosmos, stamps, known, e, bi);
                    if let Some(new) = new {
                        fresh.lock().unwrap_or_else(|e| e.into_inner()).push((e.id, new));
                    }
                    let (ex, eu, ez) = sites[bi].axes_at(wp);
                    made = EntPlace {
                        position: e.position,
                        rotation: e.rotation,
                        scale: e.scale,
                        body: bi,
                        ground,
                        wp,
                        axes: DMat3::from_cols(ex, eu, ez),
                        local: Mat4::from_scale_rotation_translation(Vec3::from(e.scale), e.rotation_quat(), Vec3::ZERO),
                    };
                    out.places.push((i, made));
                    was = kept.filter(|k| k.body == bi);
                    &made
                };
                let wp = kept.wp;
                let rel = (b2r * wp + center).as_vec3();
                if crate::architect::signs::too_far(&e.mesh, e.scale, rel.length(), mpp) {
                    return;
                }
                if let Some(kind) = car {
                    if !e.unseen && rel.length() < 2000.0 {
                        let m = Mat4::from_translation(rel) * Mat4::from_mat3((b2r * kept.axes).as_mat3()) * Mat4::from_quat(e.rotation_quat());
                        out.cars.push(crate::vehicle::procedural::models::Standing::new(kind, m, e.scale[1], e.color, e.data.get("car").and_then(|v| v.as_u64()).unwrap_or(e.id as u64)));
                    }
                    return;
                }
                // Meshes of a town are made on other cores when first wanted. A library prop and a garden have a lighter one for afar;
                // until the right one is there the other stands in for it. (Without a stand-in the part is drawn some
                // frames from now.)
                let garden = e.mesh.starts_with(crate::architect::yards::GARDEN);
                let far = prop && rel.length() > crate::propmesh::far_from(e.scale) || garden && rel.length() > crate::architect::yards::FAR_FROM;
                if (prop || garden) && (far || mesh.is_none()) {
                    let name = format!("{}{}", e.mesh, crate::architect::props::FAR);
                    let light = meshes.get(&name).copied();
                    if if far { light.is_none() && town.wants(&name) } else { town.wants(&e.mesh) } {
                        out.asks.push((i, far));
                    }
                    mesh = light.or(mesh);
                } else if kit && mesh.is_none() && town.wants(&e.mesh) {
                    out.asks.push((i, false));
                }
                if let Some(l) = e.light.as_ref().filter(|l| l.shines(dark) || l.room.is_some()) {
                    let axes = crate::lights::entity_axes(b2r * kept.axes, e.rotation_quat().as_dquat());
                    let off = axes * (glam::Vec3::from(l.offset) * Vec3::from(e.scale).signum()).as_dvec3();
                    let at = b2r * wp + center;
                    let g = crate::lights::gpu(l, at + off, axes, time, e.id);
                    match &l.room {
                        Some(r) if at.length() < (crate::roomlight::REACH + Vec3::from(r.half).length()) as f64 => out.rooms.push(crate::roomlight::gpu(r, at, axes, g, l.shines(dark))),
                        _ if l.shines(dark) => out.lights.push(g),
                        _ => {}
                    }
                }
                let Some(mesh) = mesh else { return };
                if e.unseen || rel.length() > 400_000.0 {
                    return; // (not to be drawn; its light still counts)
                }
                let frame = (b2r * kept.axes).as_mat3();
                let model = Mat4::from_translation(rel) * Mat4::from_mat3(frame) * kept.local;
                if let Some(k) = was {
                    let old = Mat4::from_translation((b2r * k.wp + center).as_vec3()) * Mat4::from_mat3((b2r * k.axes).as_mat3()) * k.local;
                    out.movers.extend(crate::movers::Mover::new(mesh, model, old));
                }
                out.ents.push(EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [e.color[0], e.color[1], e.color[2], e.snow_off()], params: [e.emissive, 0.0, e.dye(), e.foot()], shade: e.shade() } })
            };
            // Waking the other threads takes longer than a few hundred entities do, except when many of them need the
            // ground's height under them (they just streamed in, all together at the end of the list: hence pieces
            // small enough to be shared out).
            let some = |(part, list): (usize, &[Entity])| {
                let mut out = Placed { ents: Vec::with_capacity(list.len()), ..Default::default() };
                let mut off = 0;
                for (i, e) in list.iter().enumerate() {
                    place(&mut out, part * PART + i, e, &mut off);
                }
                out
            };
            const PART: usize = 64;
            let quick = if list.len() < 512 && list.len() < known.len() + 32 { list.chunks(PART).enumerate().map(some).collect() } else { frame_pool().install(|| list.par_chunks(PART).enumerate().map(some).collect()) };
            (quick, fresh.into_inner().unwrap_or_else(|e| e.into_inner()))
        };
        if !fresh.is_empty() {
            Self::keep_snapped(&self.snap_pos, fresh);
        }
        let moved = quick.iter().any(|q| q.moved);
        self.ent_places.0.update(list.len(), |i| list[i].id, moved, quick.iter_mut().flat_map(|q| std::mem::take(&mut q.places)));
        self.perf.cpu("bf ent place", part.ms());
        let slow = crate::perf::Stopwatch::new();
        // (with room for the people and cars that follow: growing would copy megabytes)
        ents.reserve_exact(self.ents_drawn.max(quick.iter().map(|q| q.ents.len()).sum()) + 1024);
        let mut parked = vec![];
        for mut q in quick {
            parked.append(&mut q.cars);
            for (i, far) in q.asks {
                self.ask_town_mesh(&list[i], far);
            }
            ents.append(&mut q.ents);
            self.movers.found.append(&mut q.movers);
            lights.append(&mut q.lights);
            rooms.append(&mut q.rooms);
            for i in q.slow {
                let e = &list[i];
                let bi = self.body_or_home(&e.body);
                let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == bi) else { continue };
                let wp = self.entity_body_pos(e, bi);
                if let Some(l) = e.light.as_ref().filter(|l| l.shines(dark)) {
                    let (ex, eu, ez) = self.sites[bi].axes_at(wp);
                    let axes = crate::lights::entity_axes(b2r * DMat3::from_cols(ex, eu, ez), e.rotation_quat().as_dquat());
                    let off = axes * (glam::Vec3::from(l.offset) * Vec3::from(e.scale).signum()).as_dvec3();
                    lights.push(crate::lights::gpu(l, b2r * wp + center + off, axes, self.time, e.id));
                }
                if e.unseen {
                    continue;
                }
                if let Some(sp) = e.mesh.strip_prefix("tree:") {
                    if let Some(ai) = self.archetypes.iter().position(|a| a.species.name == sp) {
                        if bi == fb {
                            let lp = (site_frame.transpose() * (wp - site_origin)).as_vec3();
                            // Entities resting on the ground follow its slope (cached: recomputed only when moved).
                            let mut tilt = glam::Vec2::ZERO;
                            if e.snap_to_ground {
                                let n = match self.tree_normals.get(&e.id) {
                                    Some((at, n)) if *at == e.position => *n,
                                    _ => {
                                        let n = self.cosmos.bodies[bi].data.normal_dir(wp.normalize(), &self.body_stamps[bi], 1.0);
                                        self.tree_normals.insert(e.id, (e.position, n));
                                        n
                                    }
                                };
                                let nl = (site_frame.transpose() * n.as_dvec3()).as_vec3();
                                tilt = glam::Vec2::new(nl.x, nl.z) / nl.y.max(0.3);
                            }
                            extra.push(crate::forest::Instance::tilted(lp, ai as u32, (e.rotation[0] / 360.0).rem_euclid(1.0), e.scale[1], tilt));
                        }
                        continue;
                    }
                }
                let rel = (b2r * wp + center).as_vec3();
                let mesh = match self.anims.inst.get(&e.id) {
                    Some(i) if i.mesh == e.mesh => i.range,
                    _ => {
                        let Some(m) = self.mesh_for(&e.mesh) else { continue };
                        m
                    }
                };
                if rel.length() > 400_000.0 {
                    continue;
                }
                let (ex, eu, ez) = self.sites[bi].axes_at(wp);
                let frame = (b2r * DMat3::from_cols(ex, eu, ez)).as_mat3();
                let model = Mat4::from_translation(rel) * Mat4::from_mat3(frame) * Mat4::from_scale_rotation_translation(Vec3::from(e.scale), e.rotation_quat(), Vec3::ZERO);
                ents.push(EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [e.color[0], e.color[1], e.color[2], e.snow_off()], params: [e.emissive, 0.0, e.dye(), e.foot()], shade: e.shade() } });
            }
        }
        crate::vehicle::procedural::models::Standing::draw(parked, &mut self.renderer, &mut ents);
        if let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == fb) {
            crate::vehicle::world::draw(self, b2r, center, &mut ents);
            crate::vehicle::editor::lights(self, b2r, center, &mut lights);
            crate::traffic::world::draw_far(self, b2r, center, &mut ents);
            crate::population::figures::draw(self, b2r, center, &mut ents);
            crate::carry::draw(self, &list, b2r, center, &mut ents);
        }
        self.ents_drawn = ents.len();
        self.perf.cpu("bf ent list", slow.ms());
        {
            // put the entities back, keeping any a script or tool added meanwhile (none should)
            let mut ctx = self.scripts.ctx.borrow_mut();
            let added = std::mem::replace(&mut ctx.entities, list);
            ctx.entities.extend(added);
        }
        {
            let t = crate::perf::Stopwatch::new();
            crate::townmesh::collect(self);
            self.perf.cpu("bf ent new meshes", t.ms());
            crate::shelter::update(self, eye);
        }
        self.perf.cpu("bf entities", part.ms());
        let part = crate::perf::Stopwatch::new();
        // particles live on the body the player is on
        let particles = match frames.iter().find(|f| f.0 == fb) {
            Some(&(_, b2r, center)) if !self.particles.emitters.is_empty() => {
                let site = self.sites[fb];
                let place = |p: [f64; 3]| {
                    let wp = site.to_body(DVec3::from(p));
                    let rel = b2r * wp + center;
                    if rel.length() > 50_000.0 {
                        return None;
                    }
                    let (ex, eu, ez) = site.axes_at(wp);
                    Some((rel, b2r * DMat3::from_cols(ex, eu, ez)))
                };
                for em in self.particles.emitters.values() {
                    if em.style.light > 0.0 && (em.running || em.alive() > 0)
                        && let Some((rel, axes)) = place(em.position) {
                            let fade = em.burning();
                            // (a fireball's colour is that of its smoke; its light is fire's)
                            let c = if em.style.heat > 0.0 { [1.0, 0.50, 0.18, 1.0] } else { crate::particles::rgba(&em.style.color[0]).unwrap_or([1.0; 4]) };
                            let l = crate::lights::EntityLight { color: String::new(), brightness: em.style.light * fade, range: 6.0 + em.style.light.sqrt() * 8.0, flicker: 0.6, ..Default::default() };
                            let mut g = crate::lights::gpu(&l, rel + axes * DVec3::Y * 0.6, axes, self.time, em.seed_id());
                            let k = em.style.light * fade * 3.0 * crate::lights::flicker_now(self.time, em.seed_id(), 0.6);
                            g.color = [c[0] * k, c[1] * k, c[2] * k, -2.0];
                            lights.push(g);
                        }
                }
                crate::particles::draw(&mut self.particles, &place)
            }
            _ => vec![],
        };
        // how far the camera is inside a room (all the way at its walls, not at all 0.8 m before them)
        let indoors = 1.0 - noise::smoothstep(0.0, 0.8, rooms.iter().map(|r| r.dist).fold(1.0, f32::min));
        // A picture of a room is exposed for its walls: brighter than the land outside, which keeps its middle grey,
        // and at night for the lamps, not the dark (undoing the low key of a night, postfx.wgsl `exposure_scale`).
        let seen = {
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let outside = 1.0 - (0.58 + 0.12 * (1.0 - moon.1.min(1.0))) * dark;
            // (a room lit by its hearth is a dim one: metered like any other, its far corner was as light as the fireside)
            let hearth = rooms.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)).is_some_and(|r| r.by_fire());
            mix(outside, mix(1.8, 0.33 / mix(0.15, 0.24, city_light) * if hearth { 0.5 } else { 1.0 }, dark), indoors)
        };
        // (an eye used to lamps sees next to nothing of a moonlit field through the window: what the exposure of the room
        // adds to the moon and the night sky is taken from them again, `night_seen` in common.wgsl. Street lamps stay.)
        let night_lost = indoors * dark * if rooms.iter().min_by(|a, b| a.dist.total_cmp(&b.dist)).is_some_and(|r| r.by_fire()) { 0.97 } else { 0.8 };
        let (room_heads, room_data, plain) = crate::roomlight::pick(rooms);
        lights.extend(plain);
        let most = (self.settings.max_lights as usize).min(renderer::MAX_LIGHTS - room_heads.len() - room_data.len());
        let mut lights: Vec<_> = room_heads.iter().copied().chain(crate::lights::pick(lights, most)).collect();
        crate::lights::cars_in_beams(&mut lights, &crate::vehicle::procedural::models::Shade::cars(&self.renderer, &ents));
        self.lights_drawn = lights.len() - room_heads.len();
        let rooms_lit = room_heads.len();
        // sandstone arches and sea stacks (AUDIT W11): placed rock, drawn with the entities, the near meshes within 700 m
        let mut stack_fx = [[0.0f32; 4]; 2 * crate::renderer::STACK_SLOTS];
        if let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == fb) {
            let cam = self.player.eye();
            let list = self.arches.near(cam, self.arches.reach);
            let stacks = self.arches.near_stacks(cam, self.arches.reach);
            // (ground agent) cave mouths, the near meshes within 400 m, none past 4 km
            let caves = self.arches.near_caves(cam, 4000.0);
            if !self.renderer.ent_meshes.contains_key(&crate::caves::mesh_name(0, 0)) {
                let meshes: Vec<(String, crate::treegen::Mesh)> = (0..2).flat_map(|l| (0..crate::caves::VARIANTS).map(move |v| (crate::caves::mesh_name(v, l), crate::caves::mesh(v, l)))).collect();
                self.renderer.add_entity_meshes(&meshes);
            }
            // (handed to the renderer with the first frame, whether or not any rock is near: adding meshes writes the
            // whole entity mesh buffer again, a third of a second with towns loaded, which is a stop in mid flight
            // and nothing while the world is still loading; made on a thread of their own, see rock_meshes)
            if !self.renderer.ent_meshes.contains_key(&crate::arches::mesh_name(0, 0, false)) {
                let meshes = rock_meshes();
                self.renderer.add_entity_meshes(meshes);
            }
            // (the surf round the stacks, water.wgsl: the nearest, with the piers of the sea arches; and how high the
            // spray wets the rock, with the wind that raises the swell)
            let wind = self.settings.wind.clamp(0.0, 4.0);
            // (the stacks out to here have the water's surf; any further off keep the mesh collar)
            let surf_reach: f64;
            {
                let mut feet: Vec<(f64, DVec3, f32, DVec3, f32)> = stacks.iter().map(|s| (s.base.distance(cam), s.base, s.radius, s.sea, s.height)).collect();
                for a in list.iter().filter(|a| a.sea) {
                    let (hl, h, t) = a.dims();
                    let half_open = 0.5 * a.span;
                    let r = (0.5 * (hl - half_open)).max(0.5 * t);
                    for sg in [-1.0f64, 1.0] {
                        let foot = a.base + a.up * 0.3 + a.ex * (sg * (half_open + r) as f64);
                        feet.push((foot.distance(cam), foot, r, DVec3::ZERO, h));
                    }
                }
                feet.sort_by(|a, b| a.0.total_cmp(&b.0));
                surf_reach = feet.get(crate::renderer::STACK_SLOTS - 1).map_or(f64::MAX, |f| f.0);
                for (k, f) in feet.iter().take(crate::renderer::STACK_SLOTS).enumerate() {
                    let rel = (b2r * f.1 + center).as_vec3();
                    let sea = (b2r * f.3).as_vec3();
                    stack_fx[2 * k] = [rel.x, rel.y, rel.z, f.2];
                    stack_fx[2 * k + 1] = [sea.x, sea.y, sea.z, f.4.max(0.1)];
                }
            }
            // (`rock`: for sea rock, entity.wgsl sea_rock: how high the spray wets it in metres, from 1.5 m in a calm
            // to about 8 m in a gale, and how much the sea birds whiten it; zero for anything else)
            let splash = 1.5 + 1.6 * wind;
            // (and the place's temperature for the turf on the flats: a stack's own; a sea arch takes the nearest
            // stack's within 2 km, else below 0: the camera's)
            // (`above`: how far the mesh's origin stands over the water line, for sea_rock; 0 for a stack or an arch,
            // whose origin is on it)
            let mut draw = |name: String, base: DVec3, rot: DMat3, scale: Vec3, color: [f32; 3], rock: [f32; 3], above: f32| {
                let Some(&mesh) = self.renderer.ent_meshes.get(&name) else { return };
                let rel = (b2r * base + center).as_vec3();
                let model = Mat4::from_translation(rel) * Mat4::from_mat3((b2r * rot).as_mat3()) * Mat4::from_scale(scale);
                ents.push(EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [color[0], color[1], color[2], 1.0 + above], params: [0.0, rock[0], rock[1], rock[2]], shade: [0.0; 4] } });
            };
            for a in &list {
                let lod = if a.base.distance(cam) < 700.0 { 0 } else { 1 };
                let (rot, scale) = a.frame();
                let temp = stacks.iter().map(|s| (s.base.distance(a.base), s.temp)).filter(|s| s.0 < 2000.0).min_by(|x, y| x.0.total_cmp(&y.0)).map_or(-1.0, |s| s.1);
                draw(crate::arches::mesh_name(a.variant as usize, lod, a.sea), a.base, rot, scale, a.tint, if a.sea { [splash, 0.35, temp] } else { [0.0; 3] }, 0.0);
            }
            // (drawn as sea rock high and dry: its beds, joints and lichen, entity.wgsl sea_rock; the origin 4 m over a
            // water line that is not there, so no weed or spray)
            for c in &caves {
                let lod = if c.base.distance(cam) < 400.0 { 0 } else { 1 };
                let (rot, scale) = c.frame();
                draw(crate::caves::mesh_name(c.variant as usize, lod), c.base, rot, scale, c.tint(), [-1.0, if c.lime { 0.9 } else { 0.15 }, 0.0], 0.0);
            }
            for s in &stacks {
                let d = s.base.distance(cam);
                let lod = if d < 700.0 { 0 } else { 1 };
                let (rot, scale) = s.frame();
                draw(crate::seastacks::mesh_name(s.variant as usize, lod), s.base, rot, scale, s.tint, [splash, s.guano(), s.temp], 0.0);
                // a thin rim of white water round its foot where the water shader has no surf for it
                if d < 4000.0 && d > surf_reach {
                    draw(crate::seastacks::foam_name(s.variant as usize, lod), s.base, rot, Vec3::new(s.radius, 1.0, s.radius), [1.0; 3], [0.0; 3], 0.0);
                }
            }
            // the blocks fallen into the shallows at their feet (too small to see past a kilometre and a half)
            for b in self.arches.near_blocks(cam, self.arches.reach.min(1500.0)) {
                let (rot, scale) = b.frame();
                draw(crate::seastacks::block_name(b.variant as usize), b.centre, rot, scale, b.tint, [splash, 0.0, b.temp], b.above);
            }
        }
        // Seen from outside (third person and the 2.5D views) the player has a body: the built-in mannequin
        // (a glTF body set with set_player_character is an entity, drawn with the others)
        if let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == fb) {
            crate::character::draw(self, b2r, center, &mut ents);
        }
        let planted = self.forest.set_extra(extra, self.player_local().as_vec3());
        if !planted.is_empty() {
            self.renderer.upload_tiles(&planted, &[]);
        }
        self.perf.cpu("bf particles, rocks", part.ms());
        let s = &self.settings;
        // How dark the night is: 0 by day and through civil twilight, 1 once the sun is well under the
        // horizon. Night stays dark instead of being exposed up to look like day.
        let exposure = s.exposure * (1.0 + 5.0 * night) * self.exposure_adapt;
        let tree_max = self.forest.layer_radius(0);
        let planet_c = -(a * eye);
        let inertial = rots[fb] * a.transpose(); // render -> star system
        let air = atmosphere * (1.0 - in_space);
        let snow_pack = (self.snow_on_ground() * 100.0 * air).round() + s.snow.clamp(0.0, 1.0) * 0.9 * air;
        let mut strike = Self::strike(self.time, s.rain * atmosphere * (1.0 - in_space), s.lightning);
        if s.lightning >= 1.999 {
            // (held for a picture: another time of day shows another strike)
            strike.seed = (self.tod() * 977.0).rem_euclid(1000.0).floor() as f32;
        }
        let (flash, flash_az) = (strike.flash, strike.azimuth);
        let row = |k: usize| {
            let r = inertial.row(k);
            [r.x as f32, r.y as f32, r.z as f32, [flash, flash_az, snow_pack][k]]
        };
        let ground_h = cam_anchor.y - (alt as f32 - self.cosmos.bodies[fb].data.height_dir(cam_dir, &self.body_stamps[fb]));
        // (ground agent) no forest mist over a volcano's bare cone: in a crater seen from its rim it was a flat blue fog
        let fbd = &self.cosmos.bodies[fb].data;
        let volc_mist = fbd.volcano_at(WPos::from_d(cam_dir * fbd.radius)).map_or(1.0, |(_, x)| noise::smoothstep(0.6, 0.9, x));
        let dt_adapt = 1.0 - (-self.frame_dt.max(0.0)).exp();
        // The season where the camera is (the plants, grass and animals near it follow it; the terrain works out
        // every place's own from the two hemispheres'): only the home planet has seasons.
        let mut wx_place = None;
        let (season_cam, season_c) = if fb == self.cosmos.home {
            let d = &self.cosmos.bodies[fb].data;
            let sin_lat = cam_dir.y as f32;
            let (moist, ctemp) = match d.climate.as_ref() {
                Some(c) => {
                    let h = d.height_dir(cam_dir, &self.body_stamps[fb]);
                    let cp = c.point(d, WPos::from_d(cam_dir * d.radius), cam_dir.as_vec3(), h);
                    (cp.moist, Some(cp.temp))
                }
                // (a planet without climates: no dry season; terrain.wgsl does the same)
                None => (1.0, None),
            };
            let temp = crate::settings::place_temp(ctemp, sin_lat);
            let (mut u, temper, dry, winter) = crate::settings::season_place(s.season, sin_lat, temp);
            if ctemp.is_some() {
                wx_place = Some((cam_dir.as_vec3(), sun_body, moist, temp, crate::settings::winter_snow(winter, temp, moist)));
            }
            let tdry = dry * crate::settings::tropical_dry_share(moist);
            u[2] = u[2].max(0.85 * tdry);
            u[3] = u[3].min(1.0 - 0.25 * tdry);
            (u, [tdry, crate::settings::winter_snow(winter, temp, moist), temper, temp])
        } else {
            // (w: a mild place, so nothing is taken for cold country)
            (crate::settings::season_uniform(s.season), [0.0, 0.0, 0.0, 0.5])
        };
        let globals = Globals {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cascade_vp: [cascades[0].to_cols_array_2d(), cascades[1].to_cols_array_2d(), cascades[2].to_cols_array_2d(), cascades[3].to_cols_array_2d()],
            cam_pos: [cam_anchor.x, cam_anchor.y, cam_anchor.z, self.time as f32],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_int * (1.0 - night_lost)],
            sun_color: [sun_col.x, sun_col.y, sun_col.z, amb],
            fog: [fog.0, fog.1, exposure, s.wind],
            screen: [width as f32, height as f32, 1.0 / width as f32, (fov * 0.5).tan() * 2.0 / height as f32],
            lod: [s.lod0, s.lod1, s.lod2, tree_max],
            world: [radius as f32, if data.has_water { data.sea_level } else { 0.0 }, f32::from_bits(data.seed), built_up],
            cascade_splits: [splits[1], splits[2], splits[3], splits[4]],
            misc: [s.canopy_height, s.grass_distance.min(GRASS_MAX), s.shadow_strength, self.camera_water_depth().map_or(0.0, |d| d.max(0.0) as f32)],
            frustum: main_planes.map(|p| p.to_array()),
            planet: [planet_c.x as f32, planet_c.y as f32, planet_c.z as f32, radius as f32],
            space: [alt as f32, atmosphere, frames.len() as f32, in_space],
            inertial: [row(0), row(1), row(2)],
            style: [crate::settings::style_id(&s.style) as f32, dark, s.cloud_cover, s.rain * atmosphere],
            season: season_cam,
            season_n: crate::settings::season_uniform(s.season),
            season_s: crate::settings::season_uniform(s.season + 2.0),
            season_c,
            season_x: {
                let n = crate::settings::season_hemisphere(crate::settings::season_uniform(s.season)[0]);
                let so = crate::settings::season_hemisphere(crate::settings::season_uniform(s.season + 2.0)[0]);
                [n.0, so.0, n.1, so.1]
            },
            swell: crate::swell::phases(self.time),
            swell2: [crate::swell::surf_phase(self.time), s.wind, city_light, strike.seed + strike.age.clamp(0.0, 0.99)],
            scare: [[0.0, 0.0, 0.0, 1e9]; crate::renderer::SCARE_POINTS],
            sky_fx: {
                let (t, ang) = crate::weather::clock(self.day + self.tod() / 24.0, radius);
                [self.rain_after * atmosphere, t, ang, moon.1.min(1.0)]
            },
            stacks: stack_fx,
            weather: match wx_place {
                Some((_, _, moist, temp, wsnow)) if s.weather_regional && !s.weather_auto => [1.0, moist, crate::weather::coldness(temp, wsnow), 0.0],
                // (the moisture all the same: dust blows where the land is dry, postfx.wgsl)
                Some((_, _, moist, ..)) => [0.0, moist, 0.0, 0.0],
                None => [0.0, 0.5, 0.0, 0.0],
            },
            wet: {
                let w = if s.wetness >= 0.0 {
                    crate::weather::Wetness { surface: s.wetness, puddles: s.wetness }
                } else {
                    self.wetness.unwrap_or_default()
                };
                // (no water lies on an airless body; the renderer turns glass off where it has no pass for it)
                [w.surface * atmosphere.min(1.0), if s.puddles { w.puddles * atmosphere.min(1.0) } else { 0.0 }, s.rain * atmosphere, if s.glass_refraction { 1.0 } else { 0.0 }]
            },
            cloud_sun: high_sun(3000.0),
            cirrus_sun: high_sun(9000.0),
            dry: self.shelter.dry.map_or(crate::shelter::OPEN, |b| b.rows(a, -(a * eye))),
            place: self.sites[fb].place_rows(a, eye),
            snowpack: {
                let p = self.snowpack.unwrap_or_default();
                let set = crate::weather::Snowpack::depth_of(s.snow_cover);
                [p.depth.max(set) * air, self.snow_on_roads() * air, p.slush, 0.0]
            },
            rtr: [if s.raytracing && s.rt_reflections { 1.0 } else { 0.0 }, s.rt_reflection_roughness.clamp(0.0, 1.0), s.rt_reflection_distance.clamp(0.0, 2000.0), if s.rt_reflection_plants { 1.0 } else { 0.0 }],
            shade: [if s.skin_sss { 1.0 } else { 0.0 }, if s.hair_shading { 1.0 } else { 0.0 }, if s.material_layers { 1.0 } else { 0.0 }, if strike.in_cloud { -strike.distance } else { strike.distance }],
            // (the renderer chooses rays or maps, see local_shadows.rs)
            lshadow: [if s.local_shadows { 1.0 } else { 0.0 }, s.local_shadow_lights.clamp(0.0, 8.0).floor(), s.local_shadow_maps.clamp(0.0, 8.0).floor(), night_lost],
            sun_true: [sun_r.x, sun_r.y, sun_r.z, if self.cosmos.star().is_some_and(|st| st != fb) { 3.0 } else { sun_int }],
            post: [s.exposure * seen, s.saturation, s.vignette, if self.renderer.out_format.is_srgb() { 1.0 } else { 0.0 }],
            // the air near the ground is thickest when the sun is low (cool, damp mornings and evenings) and in
            // rain: that is when shafts of light show between the trees
            light: [s.ao, s.bounce, air * volc_mist * s.mist * (1.0 - night) * (0.35 + 0.65 * (1.0 - noise::smoothstep(0.10, 0.60, sin_el)) + 1.5 * s.rain), 0.0],
            light2: [s.bloom, s.contrast, s.sharpen, (dt_adapt * s.exposure_speed).clamp(0.0, 1.0)],
            light3: [ground_h, if s.tonemap == "aces" { 0.0 } else { 1.0 }, if s.taa { 1.0 } else { 0.0 }, s.white_balance],
            sky_occ: [0.0, 0.0, 0.0, s.sky_occlusion],
            // (the renderer turns it off where the GPU cannot ray trace, and fills in rt_off)
            rt: [if s.raytracing && (s.shadow_strength > 0.0 || s.gi || s.rt_reflections) { 1.0 } else { 0.0 }, s.rt_distance, (s.sun_angle.clamp(0.0, 10.0).to_radians() * 0.5).tan(), 20_000.0],
            // (the renderer fills in w, the first probe to refresh)
            // (w: the probes to refresh a frame, for the renderer, which puts the first one's number there)
            gi: [if s.raytracing && s.gi { 1.0 } else { 0.0 }, s.gi_bounce.clamp(0.0, 4.0), 2.5, s.gi_probes.clamp(64.0, 49152.0)],
            // (the renderer fills in x and z, where the GPU ray traces and the history is good)
            denoise: [0.0, 0.1, if s.raytracing && s.rt_denoise { 1.0 } else { 0.0 }, 0.0],
            // (the renderer bakes the map at this size, or none when the strength is 0)
            cshadow: crate::cloudshadow::uniform(s.cloud_shadows, s.cloud_shadow_resolution, overcast, atmosphere),
            ..bytemuck::Zeroable::zeroed()
        };
        self.wx_place = wx_place;
        // model textures: their size limit and budget (pbr.rs; a new size reloads them)
        crate::pbr::lib().configure(s.texture_size as u32, s.texture_budget as u32, s.texture_compression, s.texture_streaming);
        let grass_radius = if data.biome.vegetation && (alt as f32) < data.max_height + 200.0 { s.grass_distance.min(GRASS_MAX) } else { 0.0 };
        // (from this far above the ground there is none in reach, and working the tufts out is wasted)
        let above = cam_anchor.y - ground_h;
        let grass_radius = if s.style == "lowpoly" || above > 2.5 * grass_radius { 0.0 } else { grass_radius };
        let t_ui = crate::perf::Stopwatch::new();
        let mut glyphs = vec![];
        // the game's own widgets, under the engine HUD and in screenshots too
        (self.game_ui.scale, self.game_ui.subtitle_scale) = (self.settings.hud_scale, self.settings.subtitle_scale);
        let mut ui = std::mem::take(&mut self.game_ui);
        ui.project(|p, on_ground| {
            // a place in the site frame -> clip space (the camera is the origin of the render frame)
            let y = if on_ground { self.ground(p[0] as f32, p[2] as f32) as f64 + p[1] } else { p[1] };
            let rel = (a * (self.site().to_body(DVec3::new(p[0], y, p[2])) - eye)).as_vec3();
            let q = vp * rel.extend(1.0);
            [q.x, q.y, q.w, rel.length()]
        });
        self.game_ui = ui;
        self.game_ui.glyphs(width, height, &self.input_map, &mut glyphs);
        let mut minimap = None;
        if with_hud {
            minimap = crate::navmap_api::minimap_glyphs(self, width, height, &mut glyphs);
            glyphs.extend(self.hud_glyphs(width, height));
        } else if !self.nav.capturing && !crate::studio::active(self) {
            // the statistics are off; the map, a menu and the console are part of the game
            if !self.cinematic.takes_input() {
                minimap = crate::navmap_api::minimap_glyphs(self, width, height, &mut glyphs);
            }
            glyphs.extend(self.overlay_glyphs(width, height));
        } else if !self.nav.capturing && (self.console.open || self.ui.captures_input()) {
            // the statistics HUD is off, but a menu or the console must still be seen
            glyphs.extend(self.overlay_glyphs(width, height));
        }
        self.perf.cpu("bf interface", t_ui.ms());
        let srgb = self.renderer.out_format.is_srgb();
        let s = &self.settings;
        let cull = crate::culling::CullFrame::new(s, &shadow_plan, casters);
        // which entities to draw: big enough on screen, the largest first within the budget (src/ent_draw.rs)
        let select = crate::ent_draw::Select {
            mpp: globals.screen[3],
            min_pixels: s.entity_min_pixels,
            budget: s.entity_budget as usize,
            shadow_texel: std::array::from_fn(|c| cull.views[c + 1].mpp_const),
            // (into the far cascade only buildings and the like: small things' shadows cannot be seen that far off)
            shadow_min_texels: std::array::from_fn(|c| {
                let v = &cull.views[c + 1];
                if c == 3 { v.min_pixels.max(FAR_CASTER_SIZE / v.mpp_const.max(1e-6)) } else { v.min_pixels }
            }),
            shadow_min_pixels: s.entity_shadow_pixels,
        };
        FrameOwned {
            globals,
            main_vp: vp,
            cascade_vp: cascades,
            cull_planes,
            nodes,
            shadow_nodes,
            water_nodes,
            planets,
            biome_vary: bytemuck::cast_slice(&biome_vary).to_vec(),
            shaped,
            lean_terrain: self.lean_terrain,
            map,
            tile_xf,
            tile_aux,
            entities: ents,
            entity_bounds: vec![],
            entity_stats: Default::default(),
            select: Some(select),
            movers: self.movers.finish(),
            particles,
            lights,
            lights_clustered: self.settings.clustered_lights,
            rooms_lit,
            room_data,
            glyphs,
            minimap,
            post: [exposure, s.saturation, 0.35, if srgb { 1.0 } else { 0.0 }],
            grass_radius,
            lod_d: [s.lod0, s.lod1, s.lod2, tree_max],
            ground_d: self.forest.layer_radius(1),
            cull,
            shadow_node_counts,
            shadow_node_first,
            rebase,
            reanchored,
        }
    }

    fn mesh_for(&mut self, name: &str) -> Option<renderer::MeshRange> {
        // (tree entities on the body in view are drawn as vegetation instances; this is the mesh for the rest)
        if name.starts_with("tree:") && self.settings.style == "lowpoly" {
            let key = format!("{name}#lowpoly");
            if let Some(m) = self.renderer.ent_meshes.get(&key) {
                return Some(*m);
            }
            if let Some(a) = self.archetypes.iter().find(|a| Some(a.species.name) == name.strip_prefix("tree:")) {
                let m = a.lowpoly[0].clone();
                return Some(self.renderer.add_entity_mesh(&key, &m));
            }
        }
        if let Some(m) = self.renderer.ent_meshes.get(name) {
            return Some(*m);
        }
        if name.starts_with("arch:") {
            // building-kit meshes are made by the architect (or rebuilt from the entity's data.kit)
            return None;
        }
        if self.mesh_failures.contains_key(name) {
            return None;
        }
        if let Some(sp) = name.strip_prefix("tree:")
            && let Some(a) = self.archetypes.iter().find(|a| a.species.name == sp) {
                let m = a.lods[0].clone();
                return Some(self.renderer.add_entity_mesh(name, &m));
            }
        if let Err(e) = crate::agent::check_path(name, None) {
            self.console.print(format!("mesh '{name}' refused: {e}"));
            self.mesh_failures.insert(name.to_string(), e);
            return None;
        }
        match scene::load_gltf(name) {
            Ok(m) => {
                self.console.print(format!("loaded mesh {name}: {} triangles", m.triangles()));
                Some(self.renderer.add_entity_mesh(name, &m))
            }
            Err(e) => {
                self.console.print(format!("mesh '{name}' failed: {e}"));
                self.mesh_failures.insert(name.to_string(), e.to_string());
                None
            }
        }
    }

    /// Have the mesh of a part of a town made on another core, unless it is on its way. `far`: the lighter one of a
    /// library prop, for where it is a few dozen pixels high.
    fn ask_town_mesh(&mut self, e: &Entity, far: bool) {
        use crate::architect::props;
        if far {
            let name = format!("{}{}", e.mesh, props::FAR);
            if self.town_meshes.wants(&name) {
                self.town_meshes.ask(&name, &props::far_recipe(&e.data));
            }
        } else if self.town_meshes.wants(&e.mesh) {
            self.town_meshes.ask(&e.mesh, &e.data);
        }
    }

    /// Upload generated meshes (building kit) in one go.
    pub fn add_generated_meshes(&mut self, list: &[(String, crate::treegen::Mesh)]) {
        self.renderer.add_entity_meshes(list);
    }

    /// Free building-kit meshes that no entity uses any more.
    pub fn gc_generated_meshes(&mut self) {
        let used: std::collections::HashSet<String> = self.scripts.ctx.borrow().entities.iter().filter(|e| e.mesh.starts_with("arch:")).map(|e| e.mesh.clone()).collect();
        let gone: std::collections::HashSet<String> = self.renderer.ent_meshes.keys().filter(|k| k.starts_with("arch:") && !used.contains(k.strip_suffix(crate::architect::props::FAR).unwrap_or(k))).cloned().collect();
        if gone.is_empty() {
            return;
        }
        self.town_meshes.forgive();
        let moved = self.renderer.remove_entity_meshes(&gone);
        self.anims.remap(&moved);
        crate::vehicle::world::remap(&mut self.vehicles, &moved);
    }

    /// Forget a glTF model nobody uses any more and give its place on the GPU back.
    pub fn drop_model(&mut self, name: &str) {
        if self.anims.uses(name) || self.scripts.ctx.borrow().entities.iter().any(|x| x.mesh == name) {
            return;
        }
        let prefix = format!("{name}#");
        let gone: std::collections::HashSet<String> = self.renderer.ent_meshes.keys().filter(|k| *k == name || k.starts_with(&prefix)).cloned().collect();
        self.anims.forget(name);
        let moved = self.renderer.remove_entity_meshes(&gone);
        crate::pbr::lib().release(name);
        self.anims.remap(&moved);
        crate::vehicle::world::remap(&mut self.vehicles, &moved);
    }

    /// Forget a glTF model and load it again from disk (hot reload, sceneedit/). Animated copies follow.
    pub fn reload_mesh(&mut self, name: &str) -> Result<(), String> {
        self.mesh_failures.remove(name);
        crate::pbr::lib().outdate(name);
        crate::placement::forget_bounds(name);
        let prefix = format!("{name}#");
        let gone: std::collections::HashSet<String> = self.renderer.ent_meshes.keys().filter(|k| *k == name || k.starts_with(&prefix)).cloned().collect();
        self.anims.forget(name);
        let moved = self.renderer.remove_entity_meshes(&gone);
        crate::pbr::lib().release(name);
        self.anims.remap(&moved);
        crate::vehicle::world::remap(&mut self.vehicles, &moved);
        self.check_mesh(name)
    }

    /// Check that a mesh name can be drawn, so a spawn with a bad mesh fails
    /// loudly instead of creating an invisible entity.
    pub(crate) fn check_mesh(&mut self, name: &str) -> Result<(), String> {
        if name.strip_prefix(crate::architect::props::MESH).is_some_and(crate::architect::props::has) {
            return Ok(());
        }
        self.mesh_failures.remove(name); // the file may have been written since the last try
        if self.mesh_for(name).is_some() {
            return Ok(());
        }
        let why = self.mesh_failures.get(name).cloned().unwrap_or_else(|| "unknown mesh".into());
        Err(format!(
            "mesh '{name}' cannot be used: {why}. Use cube, sphere, cylinder, cone, plane, tree:<species> or a .gltf/.glb path"
        ))
    }

    /// Draw a frame into the window's surface texture (in HDR when the window is: `Renderer::set_hdr`) and do `after`
    /// (show it), both beside the next `update` (render_ahead.rs).
    /// The bodies are known: start on the shaders of their ground, before the towns are built (the first call counts).
    pub fn start_ground_pipelines(&self) {
        let shaped = self.cosmos.bodies.iter().any(|b| b.data.shape.as_ref().is_some_and(|s| s.field) || b.data.geo.is_some());
        self.renderer.start_pipelines(shaped, self.settings.ground_cache);
    }

    pub fn render_window(&mut self, out: wgpu::TextureView, w: u32, h: u32, after: crate::render_ahead::After) {
        // (the stats HUD would draw under the Studio's panels; the Studio shows FPS in its own toolbar)
        let hud = self.settings.hud && !crate::studio::active(self);
        let t = crate::perf::Stopwatch::new();
        let mut f = self.frame_parts(w, h, hud);
        self.perf.cpu("build frame", t.ms());
        self.renderer.stats.resident_tiles = self.forest.resident_tiles() as u32;
        self.renderer.stats.resident_instances = self.forest.instance_count() as u32;
        self.renderer.perf.follow_tag();
        let beside = self.settings.render_thread;
        self.renderer.run(beside, move |r| {
            let ms = f.select_entities();
            r.perf.cpu("bf ent select", ms);
            let t = crate::perf::Stopwatch::new();
            r.render_window(&f.as_frame(), &out);
            r.perf.cpu("render encode", t.ms());
            let t = crate::perf::Stopwatch::new();
            after(r);
            drop(f);
            r.perf.cpu("render show", t.ms());
        });
    }

    pub fn render_to(&mut self, out: &wgpu::TextureView, w: u32, h: u32) {
        let hud = self.settings.hud && !crate::studio::active(self);
        let t = crate::perf::Stopwatch::new();
        let f = self.build_frame(w, h, hud);
        self.perf.cpu("build frame", t.ms());
        self.renderer.stats.resident_tiles = self.forest.resident_tiles() as u32;
        self.renderer.stats.resident_instances = self.forest.instance_count() as u32;
        self.renderer.perf.follow_tag();
        let t = crate::perf::Stopwatch::new();
        self.renderer.render(&f.as_frame(), out);
        self.perf.cpu("render encode", t.ms());
    }

    pub fn screenshot(&mut self, w: u32, h: u32, hud: bool) -> image::RgbaImage {
        let (ow, oh) = (self.renderer.width, self.renderer.height);
        if (w, h) != (ow, oh) {
            self.renderer.resize(w, h);
        }
        self.shadow_force = true; // stills never reuse a stale cascade
        if hud {
            // The HUD shows numbers from the previous frame. A capture has no previous
            // frame, so render a few first: that fills the render stats and gives a
            // measured frame time (instead of zeros and the simulation tick rate).
            let t = crate::agent::time_frames(self, w, h, 4);
            self.agent.capture_ms = Some(t[1..].iter().sum::<f32>() / (t.len() - 1) as f32);
        }
        self.nav.capturing = true;
        let f = self.build_frame(w, h, hud);
        self.nav.capturing = false;
        self.agent.capture_ms = None;
        if f.cull.occlusion {
            // occlusion culling tests against the previous frame; a still starts clean
            // and the capture loop in render_to_image supplies the previous frames
            self.renderer.hiz.invalidate();
        }
        let img = self.renderer.render_to_image(&f.as_frame());
        if (w, h) != (ow, oh) {
            self.renderer.resize(ow, oh);
        }
        img
    }

    fn save_screenshot(&mut self, path: Option<String>, w: u32, h: u32, hud: bool) -> Result<String, String> {
        // check the path before spending time on the render
        if let Some(p) = &path {
            crate::agent::check_path(p, Some(&["png", "jpg", "jpeg"]))?;
        }
        let img = self.screenshot(w, h, hud);
        let path = match path {
            Some(p) => crate::agent::check_path(&p, Some(&["png", "jpg", "jpeg"]))?,
            None => {
                std::fs::create_dir_all(&self.screenshot_dir).map_err(|e| e.to_string())?;
                self.screenshot_dir.join(format!("shot_{}.png", self.started.elapsed().as_millis()))
            }
        };
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        crate::agent::save_image(&img, &path).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
        let full = std::fs::canonicalize(&path).unwrap_or(path).display().to_string();
        Ok(full.strip_prefix(r"\\?\").map(String::from).unwrap_or(full))
    }

    // ------------------------------------------------------------------ HUD

    /// The console: the last lines of its log and the input line, along the bottom of the window.
    fn console_glyphs(&self, w: u32, h: u32, g: &mut Vec<Glyph>) {
        use crate::uikit::{self, Font, Style, theme};
        let k = uikit::ui_scale(h);
        let mono = |color: u32| Style::new(Font::Mono, 15.0 * k, color);
        let lh = (21.0 * k).round();
        let rows = 14usize;
        let ch = lh * (rows as f32 + 1.0) + 30.0 * k;
        let top = h as f32 - ch;
        uikit::gradient(g, 0.0, top, w as f32, ch, 0.0, theme::alpha(theme::SURFACE_TOP, 0xe0), theme::alpha(theme::SURFACE, 0xf2));
        uikit::rect(g, 0.0, top, w as f32, (2.0 * k).max(1.0), 0.0, theme::alpha(theme::ACCENT, 0xa0));
        let start = self.console.log.len().saturating_sub(rows);
        for (i, l) in self.console.log[start..].iter().enumerate() {
            let l = uikit::fit(l, Font::Mono, 15.0 * k, w as f32 - 32.0 * k);
            uikit::text(g, 16.0 * k, top + 10.0 * k + i as f32 * lh, &l, mono(theme::TEXT_DIM));
        }
        // the input line: a prompt mark, the text and a blinking caret
        let iy = h as f32 - lh - 12.0 * k;
        uikit::rect(g, 8.0 * k, iy - 5.0 * k, w as f32 - 16.0 * k, lh + 8.0 * k, 7.0 * k, theme::RAISED);
        uikit::icon(g, 16.0 * k, iy + (lh - 12.0 * k) * 0.5 - 1.0 * k, 12.0 * k, 12.0 * k, uikit::IC_CHEVRON_RIGHT, 0, theme::ACCENT);
        let tx = 36.0 * k;
        let tw = uikit::text(g, tx, iy + (lh - 15.0 * k) * 0.5 - 1.0 * k, &self.console.input, mono(theme::TEXT));
        if (self.time * 2.0) as i64 % 2 == 0 {
            uikit::rect(g, tx + tw + 2.0 * k, iy + 1.0 * k, (2.0 * k).max(1.0), lh - 4.0 * k, 0.0, theme::ACCENT);
        }
    }

    /// What must show even with the statistics HUD off: the console, the pause menu and the controls screen.
    fn overlay_glyphs(&self, w: u32, h: u32) -> Vec<Glyph> {
        let mut g = vec![];
        if self.console.open {
            self.console_glyphs(w, h, &mut g);
        }
        crate::ui::draw(self, w, h, &mut g);
        g
    }

    fn hud_glyphs(&self, w: u32, h: u32) -> Vec<Glyph> {
        use crate::uikit::{self, Font, Style, theme};
        let mut g = vec![];
        let k = uikit::ui_scale(h);
        let mono = |color: u32| Style::new(Font::Mono, 15.0 * k, color);
        let lh = (21.0 * k).round();
        let p = self.player_local();
        let (lat, lon) = universe::latlon_from_dir(self.player.pos);
        let mode = match self.player.mode {
            Mode::Walk => {
                if self.input.run {
                    "RUN"
                } else {
                    "WALK"
                }
            }
            Mode::Fly => "FLY",
            Mode::Noclip => "NOCLIP",
            Mode::Orbit => "ORBIT",
        };
        let tod = self.settings.time_of_day;
        // in a capture, show the frame time measured for this view (see `screenshot`)
        let (fps, frame_ms) = match self.agent.capture_ms {
            Some(ms) => (1000.0 / ms.max(1e-3), ms),
            None => (self.fps, self.frame_ms),
        };
        let mut lines = vec![
            String::new(),
            format!("pos {:.0} {:.0} {:.0}  {}  speed {:.1} m/s", p.x, p.y, p.z, mode, self.player.vel.length()),
            format!("{}  lat {:.3} lon {:.3}  alt {:.0} m  time {:02}:{:02}  trees to {:.1} km", self.cosmos.bodies[self.frame_body].def.name, lat, lon, p.y, tod as u32, ((tod.fract()) * 60.0) as u32, self.forest.layer_radius(0) / 1000.0),
            format!("tiles {}  instances {}  nodes {}  draws {}", self.forest.resident_tiles(), self.forest.instance_count(), self.renderer.stats.terrain_nodes, self.renderer.stats.draw_calls),
        ];
        let st = &self.renderer.stats;
        lines.push(format!("drawn {}k inst {:.1}M tris  lods {:?}", st.veg_instances[0] / 1000, st.veg_triangles[0] as f32 / 1e6, st.tree_lod_instances.map(|n| n / 1000)));
        lines.push(format!("shadows {:?}k inst {:?}k tris", [1, 2, 3, 4].map(|v| st.veg_instances[v] / 1000), [1, 2, 3, 4].map(|v| st.veg_triangles[v] / 1000)));
        if !self.anims.inst.is_empty() {
            let gpu = self.renderer.skin.len() > 0;
            lines.push(format!("animated {}  posed {}  {}k verts  {} skinning", self.anims.inst.len(), self.anims.posed, self.anims.total_vertices / 1000, if gpu { "gpu" } else { "cpu" }));
        }
        let es = &st.entities;
        if es.select.submitted > 0 {
            lines.push(format!("entities {} of {} kept ({} small, {} over budget)  drawn {} in {} draws  shadows {:?}", es.select.selected, es.select.submitted, es.select.too_small, es.select.over_budget, es.drawn, es.draws, es.drawn_shadow));
        }
        // per-stage timings, wrapped to the panel width
        for (tag, list) in [("gpu", self.renderer.perf.gpu_ms()), ("cpu", self.renderer.perf.cpu_ms())] {
            let mut line = String::from(tag);
            for (k, ms) in list {
                let item = format!("  {k} {ms:.2}");
                if line.len() + item.len() > 72 {
                    lines.push(std::mem::replace(&mut line, String::from("   ")));
                }
                line.push_str(&item);
            }
            if line.trim().len() > 3 {
                lines.push(line);
            }
        }
        // statistics: a plate in the top-left corner, the frame rate large and coloured by how smooth it is
        let pad = 14.0 * k;
        let head_h = 34.0 * k;
        let body_w = lines[1..].iter().map(|l| uikit::width(l, Font::Mono, 15.0 * k)).fold(0.0f32, f32::max);
        let pw = (body_w + pad * 2.0).max(420.0 * k).min(w as f32 - 24.0 * k);
        let (px, py) = (12.0 * k, 12.0 * k);
        uikit::plate(&mut g, px, py, pw, head_h + lh * (lines.len() - 1) as f32 + pad * 1.4, 12.0 * k, k);
        let fps_col = if fps >= 55.0 { theme::ACCENT } else if fps >= 30.0 { theme::WARN } else { theme::BAD };
        let mid = py + pad + 11.0 * k;
        let mut x = px + pad;
        x += uikit::text_mid(&mut g, x, mid, &format!("{fps:.0}"), Style::new(Font::Mono, 24.0 * k, fps_col).bold(0.5));
        x += uikit::text_mid(&mut g, x + 5.0 * k, mid + 3.0 * k, "FPS", Style::new(Font::Sans, 12.0 * k, fps_col).bold(0.6)) + 16.0 * k;
        x += uikit::text_mid(&mut g, x, mid + 2.0 * k, &format!("{frame_ms:.2} ms"), mono(theme::TEXT_DIM)) + 14.0 * k;
        if self.agent.paused {
            let tw = uikit::width("PAUSED", Font::Sans, 12.0 * k);
            uikit::rect(&mut g, x, mid - 9.0 * k, tw + 14.0 * k, 20.0 * k, 10.0 * k, theme::alpha(theme::WARN, 0x38));
            uikit::text_mid(&mut g, x + 7.0 * k, mid + 1.0 * k, "PAUSED", Style::new(Font::Sans, 12.0 * k, theme::WARN).bold(0.6));
        }
        uikit::text_right(&mut g, px + pw - pad, mid + 1.0 * k, &format!("AUTBOT ENGINE {VERSION}"), Style::new(Font::Sans, 12.0 * k, theme::TEXT_FAINT).bold(0.5));
        uikit::rect(&mut g, px + pad, py + head_h + 4.0 * k, pw - pad * 2.0, k.max(1.0), 0.0, theme::HAIRLINE);
        for (i, l) in lines.iter().enumerate().skip(1) {
            let l = uikit::fit(l, Font::Mono, 15.0 * k, pw - pad * 2.0);
            uikit::text(&mut g, px + pad, py + head_h + pad * 0.7 + (i - 1) as f32 * lh, &l, mono(if i <= 2 { theme::TEXT } else { theme::TEXT_DIM }));
        }
        if !self.console.open {
            // the keys worth knowing, as key caps along the bottom edge
            let fam = self.input_map.prompt_family();
            let segs = crate::prompts::parse("{help} help   {menu} menu   {console} console   {fly} fly   {screenshot} screenshot   {hud} stats", &self.input_map, fam);
            crate::prompts::draw(&segs, 16.0 * k, h as f32 - 44.0 * k, 32.0 * k, 11.0 * k, theme::TEXT, false, Some(theme::HALO), &mut g);
        } else {
            self.console_glyphs(w, h, &mut g);
        }
        // crosshair: a small dot with a dark rim, readable on any background
        let (cx, cy, r) = (w as f32 * 0.5, h as f32 * 0.5, (2.5 * k).max(1.5));
        uikit::rect(&mut g, cx - r - 1.5, cy - r - 1.5, (r + 1.5) * 2.0, (r + 1.5) * 2.0, r + 1.5, 0x7000_0000);
        uikit::rect(&mut g, cx - r, cy - r, r * 2.0, r * 2.0, r, 0xe0ff_ffff);
        // help overlay and pause menu
        crate::ui::draw(self, w, h, &mut g);
        g
    }

    // ------------------------------------------------------------------ commands

    fn need_admin(&self) -> Result<(), String> {
        if self.admin {
            Ok(())
        } else {
            Err("admin commands are disabled (use 'admin on')".into())
        }
    }

    /// A sanity cap on terrain edits, not a budget: queries on the CPU and the GPU only visit the edits near the
    /// point (stamp_grid.rs), so a city's thousands of plot and road edits cost about what a few cost. A city of
    /// 300,000 people takes some 65,000. The GPU buffer (edits, hash table, index lists) stays under the 128 MB a
    /// storage buffer may hold; past that `GpuEdits::build_within` leaves out the last ones.
    pub const MAX_TERRAIN_EDITS: usize = 262_144;

    fn stamp_room(&self) -> Result<(), String> {
        if self.stamps.len() >= Self::MAX_TERRAIN_EDITS {
            return Err(format!("terrain edit limit reached ({}). Use undo_terrain, or cover the area with fewer, larger edits.", Self::MAX_TERRAIN_EDITS));
        }
        Ok(())
    }

    /// Add one edit. Only its body's list changes, and the new edit waits in that list's short tail rather than
    /// re-indexing all of them (`Stamps::pushed`), so a `batch` of thousands of edits stays fast.
    pub fn add_stamp(&mut self, st: StampDef) {
        let (b, s) = self.resolve_stamp(&st);
        self.stamps.push(st);
        if b >= self.body_stamps.len() {
            return self.compile_stamps(); // (a body added since the last compile)
        }
        let stamps = self.body_stamps[b].pushed(s);
        self.ground_edited(b, &s, stamps);
    }

    /// The edits of body `b` are now `stamps`: they were the same but for `s`, just added or taken away.
    fn ground_edited(&mut self, b: usize, s: &Stamp, stamps: Stamps) {
        // A batch changes the ground hundreds of times in one frame: after a few it is cheaper to start afresh.
        self.edits_in_frame = if self.edits_in_frame.0 == self.time { (self.time, self.edits_in_frame.1 + 1) } else { (self.time, 1) };
        if self.edits_in_frame.1 > 16 {
            self.body_stamps[b] = Arc::new(stamps);
            return self.ground_changed();
        }
        // One edit: only what lies in its reach is worked out again. The town and the woods around a crater stand
        // where they stood.
        let old = Self::ground_id(&self.cosmos, &self.body_stamps, b);
        let (reach, radius) = (crate::stamp_grid::reach(s), self.sites[b].radius);
        // (the old list is held to the end, so the two cannot have the same address)
        let _before = std::mem::replace(&mut self.body_stamps[b], Arc::new(stamps));
        let new = Self::ground_id(&self.cosmos, &self.body_stamps, b);
        self.snap_pos.write().unwrap_or_else(|e| e.into_inner()).retain(|_, (_, body, ground, p)| {
            if *body != b {
                return true;
            }
            let keep = *ground == old && WPos::from_d(p.normalize() * radius).delta(s.center).length() as f64 > reach + 1.0;
            *ground = new;
            keep
        });
        self.tree_normals.clear();
        let at = s.center.to_d();
        self.terrain.edited(b as u32, at, reach);
        if b == self.frame_body {
            self.forest.edited(at, reach);
        }
    }

    /// Tells one state of a body's ground from another: the same while its data and edits are the same allocations.
    fn ground_id(cosmos: &universe::Cosmos, stamps: &[Arc<Stamps>], b: usize) -> usize {
        Arc::as_ptr(&cosmos.bodies[b].data) as usize ^ (Arc::as_ptr(&stamps[b]) as usize).rotate_left(17)
    }

    /// Remove the most recent edit; false if there is none.
    pub fn pop_stamp(&mut self) -> bool {
        let Some(st) = self.stamps.pop() else { return false };
        let (b, s) = self.resolve_stamp(&st);
        // (the compiled list ends with this edit unless the bodies changed since: then compile them all)
        match self.body_stamps.get(b).and_then(|l| l.last()) {
            Some(l) if l.center.i == s.center.i && l.radius == s.radius && l.height == s.height => {
                let stamps = self.body_stamps[b].popped();
                self.ground_edited(b, &s, stamps);
            }
            _ => self.compile_stamps(),
        }
        true
    }

    /// Name to store on things placed on the body the player is on ("" for the home planet).
    pub(crate) fn frame_body_name(&self) -> String {
        if self.frame_body == self.cosmos.home {
            String::new()
        } else {
            self.cosmos.bodies[self.frame_body].def.name.clone()
        }
    }

    pub fn apply_settings_change(&mut self, old: &Settings) {
        let s = self.settings.clone();
        if s.planet_radius != old.planet_radius {
            if let Err(e) = self.set_universe(Universe::new_world(s.seed, s.planet_radius.max(2000.0) as f64, s.water_level)) {
                self.console.print(format!("planet_radius: {e}"));
            }
            self.spawn_player_default();
        } else if s.seed != old.seed || s.water_level != old.water_level {
            let mut u = self.cosmos.universe.clone();
            if s.seed != old.seed {
                // a new world: choose a new spawn site
                let home = self.cosmos.home;
                if self.cosmos.bodies[home].data.climate.as_ref().is_some_and(|c| c.rules.home_forest) {
                    // (the default world: its seas and spawn are fitted to each other)
                    u.fit_home_world(s.seed, s.water_level);
                } else if let Some(b) = u.system_mut().and_then(|sys| sys.bodies.get_mut(home)) {
                    b.spawn = None;
                }
            }
            let local = self.player_local();
            let on_home = self.frame_body == self.cosmos.home;
            if let Err(e) = self.set_universe(u) {
                self.console.print(format!("universe: {e}"));
            }
            if on_home {
                self.set_player_local(local.x, local.y, local.z);
            } else {
                self.spawn_player_default();
            }
        } else if s.tree_distance != old.tree_distance || s.ground_distance != old.ground_distance {
            self.configure_forest();
        }
        self.renderer.set_render_scale(s.render_scale);
        self.renderer.set_upscaler(&s.upscaler);
        if s.shadow_resolution != old.shadow_resolution {
            self.renderer.set_shadow_resolution(s.shadow_resolution);
        }
        if s.msaa != old.msaa {
            self.console.print("msaa change takes effect after restart (saved in settings)");
        }
    }

    pub fn exec(&mut self, line: &str) -> Result<String, String> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(String::new());
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let cmd = parts[0].trim_start_matches('/').to_lowercase();
        let args = &parts[1..];
        let f = |i: usize| -> Result<f32, String> {
            let a = args.get(i).ok_or(format!("missing argument {} (try 'help')", i + 1))?;
            a.parse::<f32>().ok().filter(|v| v.is_finite()).ok_or(format!("'{a}' is not a number"))
        };
        let p = self.player_local();
        let (px, pz) = (p.x as f32, p.z as f32);
        match cmd.as_str() {
            "help" => Ok(HELP.to_string()),
            "studio" => crate::studio::console(self, args),
            "fly" => {
                self.need_admin()?;
                self.player.mode = if self.player.mode == Mode::Fly { Mode::Walk } else { Mode::Fly };
                Ok(format!("mode: {:?}", self.player.mode))
            }
            "noclip" => {
                self.need_admin()?;
                self.player.mode = if self.player.mode == Mode::Noclip { Mode::Walk } else { Mode::Noclip };
                Ok(format!("mode: {:?}", self.player.mode))
            }
            "walk" => {
                self.player.mode = Mode::Walk;
                Ok("mode: Walk".into())
            }
            "speed" => {
                self.need_admin()?;
                match args.first() {
                    Some(&"walk") => self.player.walk_speed = f(1)?,
                    Some(&"run") => self.player.run_speed = f(1)?,
                    Some(&"jump") => self.player.jump_speed = f(1)?,
                    _ => self.player.fly_speed = f(0)?,
                }
                Ok(format!("walk {:.1}  run {:.1}  fly {:.1}  jump {:.1}", self.player.walk_speed, self.player.run_speed, self.player.fly_speed, self.player.jump_speed))
            }
            "tp" | "teleport" => {
                self.need_admin()?;
                if matches!(args.first(), Some(&"ll") | Some(&"latlon")) {
                    let (lat, lon) = (f(1)? as f64, f(2)? as f64);
                    let alt = args.get(3).and_then(|v| v.parse::<f64>().ok()).filter(|a| a.is_finite()).map(|a| a.clamp(-1.0e5, 1.0e10));
                    self.place_latlon(lat, lon, Some(alt.unwrap_or(1.0)));
                    return Ok(format!("teleported to lat {lat:.3} lon {lon:.3}, {:.0} m above the ground", alt.unwrap_or(1.0)));
                }
                let x = f(0)?;
                let z = f(1)?;
                let y = if args.len() > 2 { f(2)? } else { self.ground(x, z) + 1.0 };
                self.set_player_local(x as f64, y as f64, z as f64);
                Ok(format!("teleported to {x:.0} {y:.0} {z:.0}"))
            }
            "planet" => {
                self.need_admin()?;
                let usage = "usage: planet new <seed> [biome[:weight] ...] [tilt:23 temp:1 contrast:1 wet:1 showcase:2.5]   e.g. planet new 42 forest:3 tundra:1 desert:1 tilt:35 temp:0.8   |   planet climate [tilt:23 temp:1 contrast:1 wet:1]   |   planet flora [preset] [tree_scale:2 biome.knob:value plant:weight] (also: planet new ... flora:jurassic)   |   planet shape [preset] [relief:0.5 biome.knob:value] (also: planet new ... shape:gentle)   |   planet biomes";
                // (ground agent) words such as tilt:35 temp:0.8 are the planet's climate rules, the rest are biomes
                let is_rule = |w: &str| ["tilt:", "temp:", "temperature:", "contrast:", "wet:", "wetness:", "showcase:", "showcase_km:", "flora:", "shape:"].iter().any(|k| w.starts_with(k));
                let rules_of = |words: &[&str]| -> Result<serde_json::Map<String, Value>, String> {
                    let mut m = serde_json::Map::new();
                    for w in words.iter().filter(|w| is_rule(w)) {
                        let (k, v) = w.split_once(':').unwrap();
                        if k == "flora" || k == "shape" {
                            continue; // a flora or shape preset name, read by `planet new`
                        }
                        m.insert(k.to_string(), json!(v.parse::<f64>().map_err(|_| format!("'{w}': expected a number after ':'"))?));
                    }
                    Ok(m)
                };
                match args.first().copied() {
                    Some("climate") => {
                        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
                        let m = rules_of(&args[1..])?;
                        if args.len() > 1 && m.len() != args.len() - 1 {
                            return Err(usage.into());
                        }
                        if !m.is_empty() {
                            self.api("set_terrain", &json!({"body": name, "climate": m}))?;
                        }
                        match &self.cosmos.bodies[self.frame_body].data.climate {
                            Some(c) => Ok(format!("{name}: {}", c.describe()["summary"].as_str().unwrap_or(""))),
                            None => Ok(format!("{name} has no biome mix, so no climate rules are in use (start with: planet new <seed> all)")),
                        }
                    }
                    Some("flora") => {
                        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
                        if args.len() > 1 {
                            let patch = if args[1] == "off" || args[1] == "none" { Value::Null } else { crate::biomes::FloraRules::words_to_patch(&args[1..])? };
                            self.api("set_terrain", &json!({"body": name, "flora": patch}))?;
                        }
                        let v = self.api("get_body", &json!({"body": name}))?;
                        Ok(format!("{name} flora: {}   (presets: {})", v["flora_in_effect"], crate::biomes::FLORA_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))
                    }
                    // (ground agent) terrain shape knobs: planet shape gentle | planet shape relief:0.5 taiga.ruggedness:2 | planet shape off
                    Some("shape") => {
                        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
                        if args.len() > 1 {
                            let patch = if args[1] == "off" || args[1] == "none" { Value::Null } else { crate::shape::ShapeRules::words_to_patch(&args[1..])? };
                            self.api("set_terrain", &json!({"body": name, "shape": patch}))?;
                        }
                        let v = self.api("get_body", &json!({"body": name}))?;
                        Ok(format!("{name} shape: {}   walkable (under 30 degrees): {:.0}% of the land   (presets: {})", v["shape_in_effect"], v["walkability"].as_f64().unwrap_or(0.0) * 100.0, crate::shape::SHAPE_PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")))
                    }
                    // a planet simulated from its seed: planet simulate 42 ocean:0.7 age:2 | planet report | planet find harbour
                    Some("simulate") => {
                        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
                        let mut call = json!({"body": name, "geology": {}});
                        for (i, w) in args[1..].iter().enumerate() {
                            match w.split_once(':') {
                                Some((k, v)) => call["geology"][k] = json!(v.parse::<f64>().map_err(|_| format!("'{w}': expected a number after ':'"))?),
                                None if i == 0 => {
                                    call["seed"] = json!(w.parse::<u32>().map_err(|_| format!("'{w}': expected a seed (a whole number)"))?);
                                    call["biomes"] = json!("all");
                                }
                                None => return Err("usage: planet simulate [seed] [ocean:0.62 plates:14 uplift:1 age:1 rain:1 warmth:0 contrast:1 lakes:1]".into()),
                            }
                        }
                        let t0 = std::time::Instant::now();
                        self.api("set_terrain", &call)?;
                        Ok(format!("{name}: simulated in {:.0} s   (planet report, planet find river_mouth)", t0.elapsed().as_secs_f32()))
                    }
                    Some("report") => {
                        let v = self.api("planet_report", &json!({"count": 1}))?;
                        Ok(format!("{}: {:.0}% land, highest {} m at {}, longest river {} km (mouth {}), {} lakes, biggest {} km2 at {}", v["body"].as_str().unwrap_or(""), v["land_share"].as_f64().unwrap_or(0.0) * 100.0, v["highest"]["height_m"], v["highest"]["at"], v["rivers"][0]["length_km"], v["rivers"][0]["mouth"], v["lake_count"], v["lakes"][0]["area_km2"], v["lakes"][0]["at"]))
                    }
                    Some("find") => {
                        let v = self.api("find_places", &json!({"kind": args.get(1).copied().unwrap_or(""), "count": 5}))?;
                        Ok(v["places"].as_array().unwrap().iter().map(|p| format!("{} {} ({} m)", p["lat"], p["lon"], p["height_m"])).collect::<Vec<_>>().join("   "))
                    }
                    Some("biomes") => Ok(crate::biomes::BIOMES.iter().map(|b| b.name).collect::<Vec<_>>().join(", ")),
                    Some("new") => {
                        let seed: u64 = args.get(1).ok_or(usage)?.parse().map_err(|_| usage.to_string())?;
                        let rules = rules_of(&args[2..])?;
                        let words: Vec<&str> = args[2..].iter().copied().filter(|w| !is_rule(w)).collect();
                        let sel = if words.is_empty() { crate::biomes::BiomeSel::Name("all".into()) } else { crate::biomes::BiomeSel::parse_words(&words)? };
                        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
                        let t0 = std::time::Instant::now();
                        let mut call = json!({"body": name, "seed": seed, "biomes": sel});
                        if !rules.is_empty() {
                            call["climate"] = Value::Object(rules);
                        }
                        if let Some(f) = args[2..].iter().find_map(|w| w.strip_prefix("flora:")) {
                            call["flora"] = json!(f);
                        }
                        if let Some(f) = args[2..].iter().find_map(|w| w.strip_prefix("shape:")) {
                            call["shape"] = json!(f);
                        }
                        self.api("set_terrain", &call)?;
                        Ok(format!("{name}: new planet from seed {seed} in {:.2} s, biomes {}", t0.elapsed().as_secs_f32(), serde_json::to_string(&sel).unwrap_or_default()))
                    }
                    _ => Err(usage.into()),
                }
            }
            "goto" => {
                self.need_admin()?;
                let name = args.first().ok_or("usage: goto <body>   (see 'bodies')")?;
                let b = self.body_index(name)?;
                if self.cosmos.bodies[b].def.kind == BodyKind::Star {
                    return Err("that is a star; pick a planet or moon".into());
                }
                self.goto_body(b);
                if let (Ok(lat), Ok(lon)) = (f(1), f(2)) {
                    self.place_latlon(lat as f64, lon as f64, Some(f(3).unwrap_or(1.0) as f64));
                }
                Ok(format!("now on {}", self.cosmos.bodies[b].def.name))
            }
            "city" | "cities" => {
                // the major cities of an Earth body (earth.rs): move the site there and build the city
                let fb = self.frame_body;
                if !self.cosmos.bodies[fb].data.earth {
                    return Err("cities are on Earth bodies only: load scenes/earth.json, or 'planet preset earth'".into());
                }
                if args.is_empty() || cmd == "cities" {
                    let list: Vec<String> = crate::earth::CITIES.iter().map(|c| format!("{} ({}, {:.2} {:.2})", c.name, c.country, c.lat, c.lon)).collect();
                    return Ok(format!("cities: {}. 'city <name>' takes you there and builds it", list.join(", ")));
                }
                self.need_admin()?;
                let c = crate::earth::find_city(&args.join(" ")).ok_or_else(|| format!("no city '{}' (type 'cities' for the list)", args.join(" ")))?;
                self.goto_city(c)
            }
            "orbit" => {
                self.need_admin()?;
                let b = &self.cosmos.bodies[self.frame_body];
                let name = b.def.name.clone();
                let r0 = b.def.radius;
                let alt = args.first().and_then(|v| v.parse::<f64>().ok()).filter(|a| a.is_finite()).unwrap_or(r0 * 0.25).min(1.0e10).max(b.data.max_height as f64 + 500.0);
                let r = r0 + alt;
                let v = (universe::G_CONST * b.mass * self.settings.gravity_scale as f64 / r).sqrt();
                let thin_air = self.settings.air_drag && crate::physics::air_density(b.def.atmosphere as f64, alt) > 0.0;
                let period = std::f64::consts::TAU * r / v.max(1e-6);
                let dir = self.player.up;
                self.set_player_body_pos(dir * r);
                // the speed is against the stars; the player's frame turns with the body
                self.player.vel = self.player.heading * v - self.cosmos.spin(self.frame_body).cross(self.player.pos);
                self.player.mode = Mode::Orbit;
                Ok(format!(
                    "circular orbit {:.1} km above {}: {:.0} m/s, one lap every {:.1} min (movement keys are thrusters; 'fly' to leave){}",
                    alt / 1000.0,
                    name,
                    v,
                    period / 60.0,
                    if thin_air { ". There is still air at this height: drag will bring you down (orbit above 60 km, or 'set air_drag false')" } else { "" }
                ))
            }
            "bodies" => {
                let t = self.utime();
                let pos = self.cosmos.positions(t);
                let me = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
                Ok(self
                    .cosmos
                    .bodies
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        format!(
                            "{}{}  {:?}  radius {:.0} km  g {:.2}  {}  {:.0} km away",
                            if i == self.frame_body { "* " } else { "  " },
                            b.def.name,
                            b.def.kind,
                            b.def.radius / 1000.0,
                            self.cosmos.gravity(i, b.def.radius),
                            if b.def.preset.is_empty() || b.def.terrain.is_some() { "custom" } else { b.def.preset.as_str() },
                            (pos[i] - me).length() / 1000.0
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "up" => {
                self.need_admin()?;
                let d = f(0).unwrap_or(100.0);
                self.player.pos += self.player.up * d as f64;
                if self.player.mode == Mode::Walk {
                    self.player.mode = Mode::Fly;
                }
                Ok(format!("now at height {:.0}", self.player_local().y))
            }
            "look" => {
                self.set_yaw_deg(f(0)?);
                self.player.pitch = f(1).unwrap_or(0.0).to_radians().clamp(-1.55, 1.55);
                Ok(String::new())
            }
            "pos" => {
                let (lat, lon) = universe::latlon_from_dir(self.player.pos);
                Ok(format!(
                    "{:.1} {:.1} {:.1}  yaw {:.0} pitch {:.0}  ground {:.1}  |  {} lat {:.4} lon {:.4} alt {:.1}",
                    p.x,
                    p.y,
                    p.z,
                    self.yaw_deg(),
                    self.player.pitch.to_degrees(),
                    self.ground(px, pz),
                    self.cosmos.bodies[self.frame_body].def.name,
                    lat,
                    lon,
                    p.y
                ))
            }
            "time" => {
                if let Ok(t) = f(0) {
                    self.settings.time_of_day = t.rem_euclid(24.0);
                }
                Ok(format!("day {:.0}, time of day {:.2} (clock runs at {}x)", self.day, self.settings.time_of_day, self.clock_rate()))
            }
            "timescale" => {
                self.settings.set_checked("time_scale", json!(f(0)?))?;
                Ok(format!("time scale {} (the clock runs at {}x real time; 0 freezes the sky)", self.settings.time_scale, self.clock_rate()))
            }
            "daylength" => {
                self.settings.set_checked("day_length_minutes", json!(f(0)?))?;
                let m = self.settings.day_length_minutes;
                Ok(if m > 0.0 { format!("a day on {} now takes {m} real minutes (the clock runs at {:.1}x)", self.cosmos.bodies[self.cosmos.home].def.name, self.clock_rate()) } else { format!("real time: a day takes {:.2} hours", self.cosmos.clock_day() / 3600.0) })
            }
            "style" => {
                let Some(name) = args.first().copied() else {
                    return Ok(format!("style {} (choices: {})", self.settings.style, crate::settings::STYLES.join(", ")));
                };
                if !crate::settings::STYLES.contains(&name) {
                    return Err(format!("no style called '{name}' (choices: {})", crate::settings::STYLES.join(", ")));
                }
                self.settings.style = name.to_string();
                Ok(format!("style {name}"))
            }
            "view" => {
                // ("view toggle" is the toggle_view action: first <-> third person; from the 2.5D views back to first)
                let toggled;
                let args: Vec<&str> = match args.first().copied() {
                    Some("toggle") => {
                        toggled = if self.settings.view == "first" { "third" } else { "first" };
                        vec![toggled]
                    }
                    Some(a) => std::iter::once(crate::settings::view_alias(a)).chain(args.iter().skip(1).copied()).collect(),
                    None => vec![],
                };
                let Some(name) = args.first().copied() else {
                    return Ok(format!("view {} at {} m (choices: {})", self.settings.view, self.settings.view_distance, crate::settings::VIEWS.join(", ")));
                };
                if !crate::settings::VIEWS.contains(&name) {
                    return Err(format!("no view called '{name}' (choices: {})   usage: view iso [distance]", crate::settings::VIEWS.join(", ")));
                }
                if let Some(d) = args.get(1) {
                    self.settings.view_distance = d.parse::<f32>().map_err(|_| "the distance must be a number of metres".to_string())?.clamp(5.0, 2000.0);
                }
                self.settings.view = name.to_string();
                self.character.cam.reset();
                Ok(format!("view {name}"))
            }
            "physics" => {
                let name = args.first().copied().unwrap_or("");
                if !self.settings.apply_physics_preset(name) {
                    return Err("usage: physics realistic|arcade   (sets gravity_scale, player_gravity_scale, air_drag, time_scale, day_length_minutes)".into());
                }
                Ok(format!("physics {name}: player gravity x{}, air drag {}, day length {}", self.settings.player_gravity_scale, if self.settings.air_drag { "on" } else { "off" }, if self.settings.day_length_minutes > 0.0 { format!("{} min", self.settings.day_length_minutes) } else { "real".into() }))
            }
            "weather" => {
                let name = args.first().copied().unwrap_or("");
                let old = self.settings.clone();
                if !self.settings.apply_weather_preset(name) {
                    return Err(format!("usage: weather {}   (sets cloud_cover, rain, fog_density, wind; 'changing' lets the clock drive them)", crate::settings::WEATHER_PRESETS.join("|")));
                }
                self.apply_settings_change(&old);
                Ok(format!("weather {name}: cloud cover {}, rain {}", self.settings.cloud_cover, self.settings.rain))
            }
            "season" => {
                let name = args.first().copied().unwrap_or("");
                let old = self.settings.clone();
                if !self.settings.apply_season(name) {
                    return Err(format!("usage: season {}|auto|<number>   (0 spring, 1 summer, 2 autumn, 3 winter; fractions blend; 'auto' follows the planet's orbit)", crate::settings::SEASONS.join("|")));
                }
                self.settings.apply_season_clock(self.utime(), self.cosmos.year(self.cosmos.home));
                self.apply_settings_change(&old);
                Ok(format!("season {name}: {:.2}{}", self.settings.season, if self.settings.season_auto { " (following the orbit)" } else { "" }))
            }
            "set" => {
                let key = args.first().ok_or("usage: set <key> <value>")?;
                let raw = args[1..].join(" ");
                if raw.is_empty() {
                    return Err(format!("usage: set <key> <value>   ('get {key}' shows the current value)"));
                }
                let v: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw.clone()));
                let old = self.settings.clone();
                self.settings.set_checked(key, v)?;
                self.apply_settings_change(&old);
                Ok(format!("{key} = {}", serde_json::to_value(&self.settings).unwrap()[*key]))
            }
            "get" => {
                let key = args.first().ok_or("usage: get <key>")?;
                Ok(serde_json::to_value(&self.settings).unwrap().get(*key).map(|v| format!("{key} = {v}")).unwrap_or(format!("unknown setting {key}")))
            }
            "settings" => Ok(serde_json::to_string_pretty(&self.settings).unwrap()),
            "preset" => {
                let old = self.settings.clone();
                if !self.settings.apply_preset(args.first().copied().unwrap_or("")) {
                    return Err("presets: low medium high ultra extreme".into());
                }
                self.apply_settings_change(&old);
                Ok(format!("preset {}", args[0]))
            }
            "seed" => {
                let old = self.settings.clone();
                self.settings.seed = args.first().and_then(|a| a.parse::<u32>().ok()).ok_or("usage: seed <whole number 0..4294967295>")?;
                self.apply_settings_change(&old);
                self.spawn_player_default();
                Ok(format!("world seed {}", self.settings.seed))
            }
            "respawn" => {
                self.spawn_player_default();
                Ok("respawned".into())
            }
            "spawn" => {
                let mesh = args.first().ok_or("usage: spawn <mesh> [x y z]")?.to_string();
                let pos = if args.len() >= 4 {
                    [f(1)?, f(2)?, f(3)?]
                } else {
                    let q = self.site().to_local(self.player.pos + self.player.heading * 5.0);
                    [q.x as f32, self.ground(q.x as f32, q.z as f32) + 0.5, q.z as f32]
                };
                let id = self.spawn_entity(Entity { mesh: mesh.clone(), position: pos, body: self.frame_body_name(), ..Default::default() });
                Ok(format!("spawned {mesh} id {id}"))
            }
            "delete" | "despawn" => {
                let id = f(0)? as u32;
                self.api("delete_entity", &json!({"id": id})).map(|_| format!("deleted {id}"))
            }
            "entities" => {
                let c = self.scripts.ctx.borrow();
                Ok(c.entities.iter().map(|e| format!("{} {} {} at {:.0} {:.0} {:.0}", e.id, e.name, e.mesh, e.position[0], e.position[1], e.position[2])).collect::<Vec<_>>().join("\n"))
            }
            "flatten" | "raise" | "clear" => {
                self.need_admin()?;
                self.stamp_room()?;
                let radius = f(0).unwrap_or(20.0).clamp(0.1, 5000.0);
                let (kind, height) = match cmd.as_str() {
                    "flatten" => (0.0, f(1).unwrap_or(self.ground(px, pz))),
                    "raise" => (1.0, f(1).unwrap_or(5.0)),
                    _ => (2.0, 0.0),
                };
                self.add_stamp(StampDef { road_end: None, x: px, z: pz, radius, height, kind, falloff: radius * 0.5, body: self.frame_body_name() });
                Ok(format!("{cmd} r={radius} at {:.0} {:.0}", p.x, p.z))
            }
            "undo_terrain" => {
                if !self.pop_stamp() {
                    return Ok("no terrain edits to undo".into());
                }
                Ok(format!("removed last terrain edit ({} left)", self.stamps.len()))
            }
            "census" => {
                let r = f(0).unwrap_or(100.0).max(0.0);
                let c = self.forest.census(self.player.up * self.body().radius, r);
                let names: Vec<String> = self.archetypes.iter().enumerate().map(|(i, a)| format!("{} {}", a.species.name, c[i])).collect();
                Ok(format!("within {r} m: {}", names.join(", ")))
            }
            "screenshot" | "shot" => {
                let (w, h) = (self.renderer.width, self.renderer.height);
                self.save_screenshot(args.first().map(|s| s.to_string()), w, h, false).map(|p| format!("saved {p}"))
            }
            "script" | "eval" => {
                let src = line[parts[0].len()..].trim();
                self.scripts.eval(src)
            }
            "save" => {
                let path = args.first().ok_or("usage: save <path.json>")?;
                self.save_scene_file(path)?;
                Ok(format!("saved scene to {path}"))
            }
            "load" => {
                let path = args.first().ok_or("usage: load <path.json>")?;
                let warnings = self.load_scene_file(path)?;
                Ok(std::iter::once(format!("loaded {path}")).chain(warnings.into_iter().map(|w| format!("warning: {w}"))).collect::<Vec<_>>().join("\n"))
            }
            "admin" => {
                self.admin = !matches!(args.first(), Some(&"off") | Some(&"0") | Some(&"false"));
                Ok(format!("admin {}", if self.admin { "on" } else { "off" }))
            }
            "hud" => {
                self.settings.hud = !self.settings.hud;
                Ok(String::new())
            }
            "controls" | "keys" => {
                self.ui.help_open = true;
                Ok(String::new())
            }
            "menu" => {
                self.ui.open_menu(&mut self.agent);
                Ok(String::new())
            }
            "pause" | "resume" => {
                self.agent.paused = cmd == "pause";
                Ok(if self.agent.paused { "paused".into() } else { "resumed".into() })
            }
            "version" => Ok(format!("Autbot Engine {VERSION} on {}", self.renderer.adapter_name)),
            "clearlog" | "cls" => {
                self.console.log.clear();
                Ok(String::new())
            }
            "quit" | "exit" => {
                self.quit = true;
                Ok("bye".into())
            }
            "minimap" | "map" | "npc" => crate::navmap_api::console(self, &cmd, args),
            "destroy" | "destruction" | "swing" | "chop" | "fell" => crate::destruction::console(self, &cmd, args),
            "explode" | "smash" => crate::breakables::console(self, &cmd, args),
            "shoulder" | "character" => crate::character::console(self, &cmd, args),
            "vehicles" | "cars" | "car" | "spawncar" | "drive" | "vehicle" | "exitcar" | "carreset" | "resetcar" | "carphysics" => crate::vehicle::world::console(self, &cmd, args),
            "world" => crate::world::console(self, args),
            "carlights" | "carleft" | "carright" | "carhazards" | "tune" => crate::vehicle::editor::console(self, &cmd, args),
            "carlevels" | "carlevel" | "trafficloop" => crate::vehicle::fleet::console(self, &cmd, args),
            "traffic" => crate::traffic::tools::console(self, args),
            "quicksave" | "quickload" | "savegame" | "loadgame" | "saves" | "autosave" => crate::savegame::console(self, &cmd, args),
            "volume" | "mute" | "sound" | "audio" | "music" | "mix" | "shoe" => crate::audio::console(self, &cmd, args),
            "bind" | "unbind" | "bindings" | "binds" | "resetbinds" | "sensitivity" | "invert" | "prompts" | "pads" | "gamepads" | "padtest" => crate::input::console(self, &cmd, args),
            "cutscene" => crate::cinematic::console(self, args),
            _ => Err(format!("unknown command '{cmd}' (try 'help')")),
        }
    }

    /// Add an entity with a new id. One whose cell is far from the camera goes straight to the world store.
    pub fn spawn_entity(&mut self, mut e: Entity) -> u32 {
        let id = {
            let mut c = self.scripts.ctx.borrow_mut();
            // (whatever adds entities with ids of its own keeps next_id at the highest, and every frame checks it:
            // a search here would make building a town quadratic)
            let id = c.next_id.max(self.world.store.max_id) + 1;
            c.next_id = id;
            id
        };
        e.id = id;
        if e.name.is_empty() {
            e.name = format!("{}_{}", e.mesh.rsplit(['/', '\\']).next().unwrap_or("entity"), id);
        }
        crate::world::place(self, e);
        id
    }

    /// Ids of the dynamic entities the physics has put to sleep (they may stream, see world/mod.rs).
    pub(crate) fn asleep_ids(&self) -> HashSet<u32> {
        self.rigid.iter().filter(|(_, s)| s.asleep).map(|(id, _)| *id).collect()
    }

    fn player_json(&self) -> Value {
        let site = self.site();
        let p = self.player.pos;
        let local = site.to_local(p);
        let eye = site.to_local(self.player.eye());
        let (ex, up, ez) = site.axes_at(p);
        let v = self.player.vel;
        let (lat, lon) = universe::latlon_from_dir(p);
        let g = self.body().height_dir(p.normalize_or_zero(), &self.body_stamps[self.frame_body]) as f64;
        json!({
            "position": round3(local), "eye": round3(eye), "yaw_deg": self.yaw_deg(), "pitch_deg": self.player.pitch.to_degrees(),
            "mode": self.player.mode, "on_ground": self.player.on_ground, "velocity": round3(DVec3::new(v.dot(ex), v.dot(up), v.dot(ez))),
            "body": self.cosmos.bodies[self.frame_body].def.name, "lat": lat, "lon": lon, "altitude": local.y, "height_above_ground": local.y - g,
            "body_position": round3(p),
            "in_water": self.player.in_water, "swimming": self.player.swimming, "head_under_water": self.player.head_under_water,
            "water_depth": self.player.water_depth, "depth": self.player.eye_depth.max(0.0),
        })
    }

    /// The whole world as a scene. Fails when a part of it cannot be read back from the world store's files.
    pub fn scene_json(&self) -> Result<Value, String> {
        let entities = crate::world::scene_entities(self)?;
        Ok(self.scene_with(serde_json::to_value(entities).map_err(|e| e.to_string())?))
    }

    /// The scene with this for its `entities`.
    pub(crate) fn scene_with(&self, entities: Value) -> Value {
        let pj = self.player_json();
        json!({
            "engine": "autbot",
            "version": VERSION,
            "settings": self.settings,
            "universe": self.cosmos.universe,
            "day": self.day,
            "terrain_edits": self.stamps,
            // every entity, live or unloaded in the world store, by id (the architect's distance-tier proxies and
            // streamed interiors, and the population's resident bodies, are rebuilt at run time, not saved)
            "entities": entities,
            "world": crate::world::save_json(self),
            "character": crate::character::save(self),
            "scripts": self.scripts.globals.iter().map(|(n, s)| json!({"name": n, "source": s})).collect::<Vec<_>>(),
            "player": {"body": pj["body"], "position": pj["position"], "yaw": pj["yaw_deg"], "pitch": pj["pitch_deg"], "mode": self.player.mode},
            "plans": crate::architect::agent::save(self),
            "nav": crate::navmap_api::save(self),
            "population": crate::population::save(self),
            "city_life": crate::city_life::save(self),
            "destruction": crate::destruction::save(self),
            "snowpack": self.snowpack,
            "breakables": crate::breakables::save(self),
            "vehicles": crate::vehicle::world::save(self),
            "gameplay": crate::gameplay_api::save(self),
            "roads": crate::roadnet::tools::save(self),
            "world_plan": crate::architect::highways::globe::save(),
            "lore": crate::architect::names::lore(),
            "sites": crate::architect::site_tools::save(self),
            "traffic": crate::traffic::world::save(self),
            "acoustics": crate::audio::save(self),
            "cinematics": crate::cinematic::save_scene(self),
        })
    }

    /// Does something carry the player: a car being driven, or a train?
    pub fn in_a_vehicle(&self) -> bool {
        self.vehicles.driving.is_some() || crate::architect::railways::riding::aboard()
    }

    /// Tools a scene's `build` list may call when it loads.
    pub const SCENE_BUILD_TOOLS: [&'static str; 14] = ["plan_settlement", "plan_city", "plan_site", "plan_sites", "plan_building", "plan_road", "plan_highways", "plan_railways", "plan_world", "build_world_area", "nav_add", "spawn_npc", "edit_terrain", "road_network_build"];

    /// Run up to `n` of the scene's pending `build` calls; returns their errors.
    pub fn run_pending_builds(&mut self, n: usize) -> Vec<String> {
        let mut errs = vec![];
        let seq = self.editor.last_seq();
        let t0 = std::time::Instant::now();
        let mut done = 0;
        while done < n {
            let Some((i, method, params)) = self.pending_builds.pop_front() else { break };
            match crate::tools::call(self, &method, &params) {
                Ok(r) => {
                    let what = r.get("label").or_else(|| r.get("name")).and_then(|l| l.as_str()).unwrap_or(&method).to_string();
                    self.console.print(format!("built {what}"));
                }
                Err(e) => {
                    let w = format!("build[{i}] {method}: {e}");
                    self.console.print(format!("scene warning: {w}"));
                    errs.push(w);
                }
            }
            done += 1;
        }
        // what the scene builds for itself is not a change to it
        self.studio.saved_seq = self.studio.saved_seq.saturating_add(self.editor.last_seq() - seq);
        if done > 0 {
            log::info!("scene build: {done} call(s) in {:.1}s, {} left", t0.elapsed().as_secs_f32(), self.pending_builds.len());
        }
        errs
    }

    /// Does this scene say what the whole world is? One with a `universe` does, and so do the older ones without that
    /// list both the entities and the terrain edits. Anything else is a part, put into the world there is.
    fn replaces_world(v: &Value) -> bool {
        v.get("universe").is_some() || v.get("entities").is_some() && v.get("terrain_edits").is_some()
    }

    /// Before another world is loaded: end or forget what belongs to this one and has no section of its own in a scene,
    /// or one that only adds.
    fn leave_world(&mut self) {
        crate::cinematic::stop(self, true, false);
        self.cinematic.sequences.clear();
        self.pending_builds.clear();
        self.particles.emitters.clear();
        self.game_ui.widgets.clear();
        self.interact.vault = None;
        self.vehicles.cfg = Default::default();
        self.vehicles.left.clear();
        if let Err(e) = crate::tools::call(self, "stop_sounds", &json!({})) {
            log::warn!("sounds of the old world: {}", e.message);
        }
        (self.rain_after, self.wetness, self.snowpack) = (0.0, None, None);
        let mut c = self.scripts.ctx.borrow_mut();
        c.commands.clear();
        c.emitted.clear();
        c.nav_requests.clear();
        c.destroy_requests.clear();
        c.sound_requests.clear();
        c.ui_requests.clear();
        c.particle_requests.clear();
        c.ragdoll_requests.clear();
        c.interact_requests.clear();
        c.game_requests.clear();
    }

    /// Load a scene. One that says what the world is (`replaces_world`) leaves nothing of the world before; any other
    /// changes only the parts it lists. Scenes written for the flat world (no `universe` key) are
    /// placed at the home planet's spawn site: their heights are re-based from
    /// the old terrain to the planet's, so things stay on the ground.
    /// A `build` list of tool calls ({method, params}) is run after the rest has loaded.
    pub fn load_scene(&mut self, v: &Value) -> Result<Vec<String>, String> {
        if !v.is_object() {
            return Err("a scene must be a JSON object with any of: settings, universe, terrain_edits, entities, scripts, player".into());
        }
        let legacy = v.get("universe").is_none();
        // the drawn road surfaces vehicles drive on are read again from the entities the scene brings
        crate::vehicle::decks::scene_loaded();
        let mut warnings = vec![];
        // everything is parsed and checked first, so a bad scene leaves the world untouched
        let new_settings = match v.get("settings") {
            Some(s) => {
                // start from defaults so a scene always looks the same, whatever was set before
                let mut st = Settings::default();
                warnings.extend(st.merge_lenient(s, None).into_iter().map(|w| format!("settings: {w}")));
                Some(st)
            }
            None => None,
        };
        let new_universe: Option<Universe> = match v.get("universe") {
            Some(u) => Some(serde_json::from_value(u.clone()).map_err(|e| format!("universe: {e}"))?),
            None => None,
        };
        // a scene that says what the world is replaces all of it: what it does not list is not there
        let whole = Self::replaces_world(v);
        let nothing = json!({});
        let part = |k: &str| v.get(k).or(whole.then_some(&nothing));
        let new_stamps = match v.get("terrain_edits") {
            Some(st) => {
                let mut stamps: Vec<StampDef> = serde_json::from_value(st.clone()).map_err(|e| format!("terrain_edits: {e}"))?;
                let before = stamps.len();
                stamps.retain(|s| [s.x, s.z, s.radius, s.height, s.kind, s.falloff].iter().all(|f| f.is_finite()) && s.radius > 0.0 && s.road_end.is_none_or(|p| p.iter().all(|v| v.is_finite())));
                if stamps.len() != before {
                    warnings.push(format!("terrain_edits: skipped {} edit(s) with missing or non-finite numbers", before - stamps.len()));
                }
                if stamps.len() > Self::MAX_TERRAIN_EDITS {
                    warnings.push(format!("terrain_edits: only the first {} of {} edits were loaded", Self::MAX_TERRAIN_EDITS, stamps.len()));
                    stamps.truncate(Self::MAX_TERRAIN_EDITS);
                }
                Some(stamps)
            }
            None => whole.then(Vec::new),
        };
        let new_ents = match v.get("entities") {
            Some(es) => {
                let (mut ents, bad) = read_entities(es)?;
                // (the player's body is made at run time: saves of some versions hold thousands of lost ones)
                ents.retain(|x| !crate::character::is_body(x));
                warnings.extend(bad);
                let renumbered = settle_ids(&mut ents);
                ents.iter_mut().for_each(|e| e.sanitize());
                if renumbered > 0 {
                    warnings.push(format!("entities: gave new ids to {renumbered} entities with missing or duplicate ids"));
                }
                Some(ents)
            }
            None => whole.then(Vec::new),
        };
        if let Some(u) = &new_universe {
            build_cosmos(u.clone(), &self.settings).map_err(|e| format!("universe: {e}"))?;
        }
        if whole {
            self.leave_world();
        }
        if let Some(st) = new_settings {
            let old = self.settings.clone();
            self.settings = st;
            self.apply_settings_change(&old);
        }
        // a new world gives parts that were switched off after errors another chance
        self.faults.reset();
        let universe = new_universe.unwrap_or_else(|| Universe::default_system(self.settings.seed, self.settings.planet_radius.max(2000.0) as f64));
        self.day = v.get("day").and_then(|d| d.as_f64()).filter(|d| d.is_finite()).unwrap_or(0.0);
        if let Some(st) = new_stamps {
            self.stamps = st;
        }
        if legacy {
            // flatten heights are re-based before the stamps apply
            self.stamps.iter_mut().for_each(|s| s.height += 1.0e7 * (s.kind < 0.5) as i32 as f32);
        }
        self.set_universe(universe)?;
        self.start_ground_pipelines();
        let old_world = noise::WorldParams { seed: self.settings.seed, size: self.settings.world_size, water_level: self.settings.water_level };
        let old_ground = |x: f32, z: f32, stamps: &[noise::Stamp]| noise::terrain_height(Vec2::new(x, z), &old_world, stamps);
        let mut old_stamps: Vec<noise::Stamp> = vec![];
        if legacy {
            let home = self.cosmos.home;
            let stamps = std::mem::take(&mut self.stamps);
            self.compile_stamps();
            // (the edits go back one at a time, each onto the ground the earlier ones made: add_stamp keeps that cheap)
            for mut st in stamps {
                if st.kind < 0.5 {
                    st.height -= 1.0e7;
                    let old_h = st.height;
                    // the ground under the edit on the planet, with the earlier edits applied
                    st.height = self.ground_on(home, st.x as f64, st.z as f64) + (old_h - old_ground(st.x, st.z, &old_stamps));
                    old_stamps.push(noise::Stamp { x: st.x, z: st.z, radius: st.radius, height: old_h, kind: st.kind, falloff: st.falloff, _pad0: 0.0, _pad1: 0.0 });
                } else if st.kind < 1.5 {
                    old_stamps.push(noise::Stamp { x: st.x, z: st.z, radius: st.radius, height: st.height, kind: st.kind, falloff: st.falloff, _pad0: 0.0, _pad1: 0.0 });
                }
                self.add_stamp(st);
            }
        }
        let entities_replaced = new_ents.is_some();
        if let Some(mut ents) = new_ents {
            if legacy {
                let home = self.cosmos.home;
                for e in ents.iter_mut().filter(|e| !e.snap_to_ground) {
                    e.position[1] += self.ground_on(home, e.position[0] as f64, e.position[2] as f64) - old_ground(e.position[0], e.position[2], &old_stamps);
                }
            }
            self.scripts.ctx.borrow_mut().entities = ents;
            self.script_inited.clear();
            // what other systems remember by entity id is about the old world: the same ids are other things now
            self.population.bodies.clear();
            self.character.body_entity = None;
            self.nav.agents.clear();
            self.sceneedit.links = Default::default();
            self.rigid.clear();
            self.sims.clear();
            self.sceneedit.selection.clear();
            self.anims.ik.ents.clear();
            self.anims.ragdolls.ents.clear();
            self.interact.sessions.clear();
            crate::architect::lod::world_replaced();
        }
        if whole {
            self.scripts.globals.clear();
        }
        if let Some(sc) = v.get("scripts").and_then(|s| s.as_array()) {
            self.scripts.globals = sc.iter().filter_map(|s| Some((s["name"].as_str()?.to_string(), s["source"].as_str()?.to_string()))).collect();
        }
        self.spawn_player_default();
        if let Some(pl) = v.get("player") {
            if let Some(b) = pl.get("body").and_then(|b| b.as_str()) {
                match self.body_index(b) {
                    Ok(b) => self.goto_body(b),
                    Err(e) => warnings.push(format!("player: {e}; placed on the home planet")),
                }
            }
            let fin = |k: &str| pl.get(k).and_then(|v| v.as_f64()).filter(|v| v.is_finite());
            match pl.get("position").map(|p| serde_json::from_value::<[f64; 3]>(p.clone())) {
                Some(Ok(p)) if p.iter().all(|c| c.is_finite()) => {
                    let mut y = p[1];
                    if legacy {
                        y += (self.ground(p[0] as f32, p[2] as f32) - old_ground(p[0] as f32, p[2] as f32, &old_stamps)) as f64;
                    }
                    self.set_player_local(p[0], y, p[2]);
                }
                Some(_) => warnings.push("player: position was not three finite numbers; respawned".into()),
                None => {}
            }
            if let Some(y) = fin("yaw") {
                self.set_yaw_deg(y as f32);
            }
            if let Some(y) = fin("pitch") {
                self.player.pitch = (y as f32).to_radians().clamp(-1.55, 1.55);
            }
            if let Some(m) = pl.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
                self.player.mode = m;
            }
            self.player.vel = DVec3::ZERO;
        }
        for w in &warnings {
            self.console.print(format!("scene warning: {w}"));
        }
        if let Some(n) = part("nav") {
            if let Err(e) = crate::navmap_api::load(self, n) {
                warnings.push(e);
            }
        }
        if let Some(d) = part("city_life") {
            crate::city_life::load(self, d);
        }
        if let Some(d) = part("population") {
            if let Err(e) = crate::population::load(self, d) {
                warnings.push(e);
            }
        }
        if let Some(d) = part("destruction") {
            if let Err(e) = crate::destruction::load(self, d) {
                warnings.push(e);
            }
        }
        if let Err(e) = crate::breakables::load(self, v.get("breakables")) {
            warnings.push(e);
        }
        if let Some(d) = part("vehicles") {
            if let Err(e) = crate::vehicle::world::load(self, d) {
                warnings.push(e);
            }
        }
        if whole && v.get("gameplay").is_none_or(|g| g.is_null()) {
            crate::gameplay_api::reset(self);
        }
        if let Some(d) = v.get("gameplay") {
            if let Err(e) = crate::gameplay_api::load(self, d) {
                warnings.push(e);
            }
        }
        crate::architect::highways::globe::load(self, v.get("world_plan").unwrap_or(&Value::Null));
        if let Some(d) = v.get("snowpack").filter(|d| d.is_object()) {
            match serde_json::from_value::<crate::weather::Snowpack>(d.clone()) {
                Ok(p) => {
                    let fit = |x: f32, hi: f32| if x.is_finite() { x.clamp(0.0, hi) } else { 0.0 };
                    self.snowpack = Some(crate::weather::Snowpack { depth: fit(p.depth, crate::weather::SNOW_MOST), road: fit(p.road, crate::weather::SNOW_ROAD_MOST), slush: fit(p.slush, 1.0) });
                    self.snow_seen = (self.settings.snow_cover, None);
                }
                Err(e) => warnings.push(format!("snowpack: {e}")),
            }
        }
        if let Some(d) = part("lore") {
            crate::architect::names::set_lore(d);
        }
        // plans hold the ids of what they built, so they are always those of the entities
        if entities_replaced && let Err(e) = crate::architect::agent::load(self, v.get("plans").unwrap_or(&Value::Null)) {
            warnings.push(e);
        }
        // (a scene that says nothing of sites but brings its own entities has none)
        if v.get("sites").is_some() || entities_replaced {
            if let Err(e) = crate::architect::site_tools::load(self, v.get("sites").unwrap_or(&Value::Null)) {
                warnings.push(e);
            }
        }
        if let Some(d) = part("roads") {
            if let Err(e) = crate::roadnet::tools::load(self, d) {
                warnings.push(e);
            }
        }
        if let Some(d) = part("traffic") {
            if let Err(e) = crate::traffic::world::load(self, d) {
                warnings.push(e);
            }
        }
        if let Some(d) = part("acoustics")
            && let Err(e) = crate::audio::load(self, d)
        {
            warnings.push(e);
        }
        if let Some(d) = v.get("cinematics")
            && let Err(e) = crate::cinematic::load_scene(self, d) {
                warnings.push(e);
            }
        // a new world store for the scene's entities (the far ones go to it now), and the cells' last visits
        crate::world::after_load(self, v.get("world"), entities_replaced);
        let same = Value::Null;
        if let Some(d) = v.get("character").or(whole.then_some(&same)) {
            if let Err(e) = crate::character::load(self, d) {
                warnings.push(format!("character: {e}"));
            }
        }
        self.character.cam.reset();
        // things the scene asks to have built when it loads (towns, buildings, roads by rule), so a start
        // scene can say "a medieval village here" instead of carrying thousands of entities
        if let Some(calls) = v.get("build").and_then(|b| b.as_array()) {
            self.pending_builds.clear();
            for (i, c) in calls.iter().enumerate() {
                let method = c.get("method").and_then(|m| m.as_str()).unwrap_or("");
                if !Self::SCENE_BUILD_TOOLS.contains(&method) {
                    warnings.push(format!("build[{i}]: '{method}' is not allowed here (use one of {})", Self::SCENE_BUILD_TOOLS.join(", ")));
                    continue;
                }
                self.pending_builds.push_back((i, method.to_string(), c.get("params").cloned().unwrap_or_else(|| json!({}))));
            }
            if self.defer_builds {
                self.console.print(format!("building {} place(s) from the scene...", self.pending_builds.len()));
            } else {
                warnings.extend(self.run_pending_builds(usize::MAX));
            }
        }
        for w in warnings.iter().filter(|w| w.starts_with("build[")) {
            self.console.print(format!("scene warning: {w}"));
        }
        Ok(warnings)
    }

    /// Work out the input actions from what is held. Game-defined actions raise
    /// `action` events; scripts see every action. Returns (pressed, released).
    pub fn poll_actions(&mut self) -> (Vec<String>, Vec<String>) {
        let (pressed, released) = self.input_map.update(&mut self.input_raw);
        let t = self.time;
        if std::mem::take(&mut self.input_map.device_changed) {
            self.agent.emit(t, "input_device", json!({"device": self.input_map.device.name(), "prompt_style": self.input_map.prompt_family().name()}));
        }
        for (list, down) in [(&pressed, true), (&released, false)] {
            for a in list.iter().filter(|a| self.input_map.custom.contains_key(*a)) {
                self.agent.emit(t, "action", json!({"action": a, "pressed": down}));
            }
        }
        let mut ctx = self.scripts.ctx.borrow_mut();
        ctx.actions = self.input_map.now.clone();
        ctx.game = crate::gameplay_api::script_mirror(self);
        let fam = self.input_map.prompt_family();
        if ctx.input_device != fam.name() || ctx.action_labels.len() != self.input_map.actions().len() || self.input_map.dirty {
            ctx.input_device = fam.name().to_string();
            ctx.action_labels = self.input_map.actions().into_iter().map(|a| {
                let l = crate::prompts::action_label(&self.input_map, &a, fam);
                (a, l)
            }).collect();
        }
        drop(ctx);
        (pressed, released)
    }

    /// Write the scene to a .json file (temp file first, so a failure cannot truncate an existing scene).
    /// Scene files larger than this are neither written nor read.
    pub const MAX_SCENE_BYTES: u64 = 1 << 30;

    pub fn save_scene_file(&mut self, path: &str) -> Result<String, String> {
        let pb = crate::agent::check_path(path, Some(&["json"]))?;
        let text = crate::studio::files::as_game(self, |e| crate::world::snapshot::Snapshot::take(e, |scene| scene))?.text()?;
        if text.len() as u64 > Self::MAX_SCENE_BYTES {
            return Err(format!("not saved: the scene takes {} MB and scene files are limited to {} MB", text.len() >> 20, Self::MAX_SCENE_BYTES >> 20));
        }
        crate::robust::write_atomic(&pb, text)?;
        crate::studio::files::mark(self, Some(path), 0);
        Ok(pb.display().to_string())
    }

    /// Read and load a scene file. Returns warnings about things that were adjusted.
    pub fn load_scene_file(&mut self, path: &str) -> Result<Vec<String>, String> {
        let pb = crate::agent::check_path(path, None)?;
        let meta = std::fs::metadata(&pb).map_err(|e| format!("cannot open scene '{path}': {e}"))?;
        if meta.len() > Self::MAX_SCENE_BYTES {
            return Err(format!("scene '{path}' is too large ({} MB; limit {} MB)", meta.len() >> 20, Self::MAX_SCENE_BYTES >> 20));
        }
        let text = std::fs::read_to_string(&pb).map_err(|e| format!("cannot read scene '{path}': {e}"))?;
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("scene '{path}' is not valid JSON: {e}"))?;
        let warnings = self.load_scene(&v)?;
        crate::studio::files::mark(self, Some(path), 1);
        Ok(warnings)
    }

    // ------------------------------------------------------------------ local-frame helpers (agent tools)

    /// Sea level of the body the player is on (far below everything when it has no sea).
    pub fn water_level(&self) -> f32 {
        let d = self.body();
        if d.has_water { d.sea_level } else { -1.0e9 }
    }

    /// Terrain normal at site-local (x, z), expressed in the local axes there (y = up).
    pub fn local_normal(&self, x: f32, z: f32, eps: f32) -> Vec3 {
        let site = self.site();
        let dir = site.dir(x as f64, z as f64);
        let n = self.body().normal_dir(dir, &self.body_stamps[self.frame_body], eps).as_dvec3();
        let (ex, up, ez) = site.axes_at(dir);
        Vec3::new(n.dot(ex) as f32, n.dot(up) as f32, n.dot(ez) as f32)
    }

    /// Height, slope, forest density, biome and water at site-local (x, z) on the body the player is on.
    pub fn query_point(&self, x: f32, z: f32) -> Value {
        let dir = self.site().dir(x as f64, z as f64);
        self.terrain_info(self.frame_body, dir)
    }

    /// Forest density (0..1) at site-local (x, z).
    pub fn local_forest_density(&self, x: f32, z: f32) -> f32 {
        let dir = self.site().dir(x as f64, z as f64);
        self.terrain_info(self.frame_body, dir)["forest_density"].as_f64().unwrap_or(0.0) as f32
    }

    /// Changes whenever the terrain edits are recompiled.
    pub fn stamps_rev(&self) -> usize {
        Arc::as_ptr(&self.body_stamps[self.frame_body]) as usize
    }

    // ------------------------------------------------------------------ API

    pub fn state_json(&self) -> Value {
        let fb = self.frame_body;
        let data = self.body();
        let dir = self.player.pos.normalize_or_zero();
        let up = dir.as_vec3();
        let h = data.height_dir(dir, &self.body_stamps[fb]);
        let n = data.normal_dir(dir, &self.body_stamps[fb], 1.0);
        let sky = self.cosmos.sky(self.utime(), fb, self.player.eye());
        json!({
            "player": self.player_json(),
            "ground_height": h,
            "forest_density_here": data.forest_density(WPos::from_d(dir * data.radius), up, h, 1.0 - n.dot(up)),
            "body": {"name": data.name, "radius": data.radius, "gravity": self.gravity_vec(fb, self.player.pos).length(), "sea_level": if data.has_water { json!(data.sea_level) } else { Value::Null },
                     "air_density": crate::physics::air_density(crate::physics::AIR_DENSITY * self.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0) as f64, self.player.pos.length() - data.radius)},
            "camera": {"underwater": self.camera_underwater(), "water_depth": self.camera_water_depth(), "view": self.settings.view},
            "character": crate::character::state_json(self)["character"],
            "sun": {"elevation_deg": sky.sun_dir.dot(dir).clamp(-1.0, 1.0).asin().to_degrees(), "eclipse": sky.eclipse, "eclipsed_by": sky.eclipsed_by},
            "clock": {"universe_time": self.utime(), "rate": self.clock_rate(), "running": self.clock_rate() != 0.0 && !self.agent.paused,
                      "day_length_s": self.cosmos.clock_day(), "year_s": self.cosmos.year(self.cosmos.home)},
            "time_of_day": self.settings.time_of_day,
            "day": self.day,
            "sim_time": self.time,
            "fps": self.fps,
            "frame_ms": self.frame_ms,
            "gpu": self.renderer.adapter_name,
            "resolution": [self.renderer.width, self.renderer.height],
            "display": self.renderer.hdr_status.json(&self.settings.hdr_output, self.renderer.hdr.as_ref().map(|h| (h.mode, h.uniform))),
            "cloud_shadows": {"on": self.renderer.cloud_shadow_resolution() > 0, "resolution": self.renderer.cloud_shadow_resolution(), "area_m": 2.0 * crate::cloudshadow::HALF_SIDE},
            "upscaling": {"render_resolution": self.renderer.internal_size(), "upscaler": self.renderer.upscaler_active, "asked": self.settings.upscaler, "dlss": self.renderer.dlss_status()},
            "streaming": {"resident_tiles": self.forest.resident_tiles(), "pending_tiles": self.forest.pending_count(), "instances": self.forest.instance_count()},
            "render": self.renderer.stats,
            "perf": self.renderer.perf.json(),
            "entities": self.scripts.ctx.borrow().entities.len() + self.world.store.stored_entities(),
            "world": crate::world::stats_json(self),
            "terrain_edits": self.stamps.len(),
            "admin": self.admin,
            "paused": self.agent.paused,
            "faults": self.faults.json(),
            "console_seq": self.console.total,
        })
    }

    /// Handle an API request: validated and dispatched through the tool registry
    /// (tools.rs). Some tools (wait, poll_events) reply later.
    pub fn handle_api(&mut self, req: ApiRequest) {
        crate::tools::handle(self, req);
    }

    /// Shared camera placement of `screenshot` and `set_camera`.
    /// Local: x, z, y. Planet-aware: body, lat, lon, alt (metres above the ground).
    fn api_camera(&mut self, p: &Value, eye: bool) -> Result<(), String> {
        let num = |k: &str| p.get(k).and_then(|v| v.as_f64());
        if let Some(name) = p.get("body").and_then(|b| b.as_str()) {
            let b = self.body_index(name)?;
            if b != self.frame_body {
                self.goto_body(b);
            }
        }
        if num("lat").is_some() || num("lon").is_some() {
            let (lat0, lon0) = universe::latlon_from_dir(self.player.pos);
            self.place_latlon(num("lat").unwrap_or(lat0), num("lon").unwrap_or(lon0), Some(num("alt").unwrap_or(if eye { 0.0 } else { 0.0 })));
            if num("alt").is_some() && self.player.mode == Mode::Walk {
                self.player.mode = Mode::Fly;
            }
        } else if num("x").is_some() || num("z").is_some() || num("y").is_some() {
            let cur = self.player_local();
            let x = num("x").unwrap_or(cur.x);
            let z = num("z").unwrap_or(cur.z);
            let g = self.ground(x as f32, z as f32) as f64;
            let y = match (num("y"), eye) {
                (Some(y), true) => y - self.player.eye_height as f64,
                (Some(y), false) => y,
                (None, _) => g,
            };
            self.set_player_local(x, y, z);
            if eye && num("y").is_some() && self.player.mode == Mode::Walk {
                self.player.mode = Mode::Fly;
            }
        } else if let Some(alt) = num("alt") {
            let (lat, lon) = universe::latlon_from_dir(self.player.pos);
            self.place_latlon(lat, lon, Some(alt));
        }
        if let Some(yaw) = num("yaw") {
            self.set_yaw_deg(yaw as f32);
        }
        if let Some(pitch) = num("pitch") {
            self.player.pitch = (pitch as f32).to_radians().clamp(-1.55, 1.55);
        }
        if let Some(t) = p.get("look_at").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok()) {
            let target = self.site().to_body(DVec3::from(t));
            self.player.look_at(target);
        }
        if let Some(m) = p.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
            self.player.mode = m;
        }
        Ok(())
    }

    /// Body named by `params.body`, or the one the player is on.
    fn api_body(&self, p: &Value) -> Result<usize, String> {
        match p.get("body").and_then(|b| b.as_str()) {
            Some(name) => self.body_index(name),
            None => Ok(self.frame_body),
        }
    }

    fn body_name_for(&self, b: usize) -> String {
        if b == self.cosmos.home {
            String::new()
        } else {
            self.cosmos.bodies[b].def.name.clone()
        }
    }

    /// (ground agent) The cave mouths within a kilometre of a place: the middle of each sill, which way it faces
    /// (degrees from north, east 90), its width and height and its rock; nearest first (see caves.rs). For
    /// `query_terrain` of up to 16 points.
    fn cave_mouths_near(&self, b: usize, dir: DVec3) -> Value {
        let d = &self.cosmos.bodies[b].data;
        let st = &self.body_stamps[b];
        let up = dir.as_vec3();
        let depth = crate::arches::depth_for(d.radius);
        let mut keys = vec![];
        let e = up.as_dvec3().any_orthonormal_vector();
        let s = up.as_dvec3().cross(e);
        for j in -3..=3 {
            for i in -3..=3 {
                let k = crate::arches::cell_of(dir * d.radius + e * (i as f64 * 350.0) + s * (j as f64 * 350.0), depth);
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        let mut all = vec![];
        for k in keys {
            crate::caves::cell_caves(k, depth, d, st, &mut all);
        }
        let me = dir * d.radius;
        let at = |c: &crate::caves::Cave| (c.base.normalize() * d.radius).distance(me);
        all.retain(|c| at(c) < 1000.0);
        all.sort_by(|a, b| at(a).total_cmp(&at(b)));
        Value::Array(
            all.iter()
                .map(|c| {
                    let l = self.sites[b].to_local(c.base);
                    let ahead = self.sites[b].to_local(c.base + c.ez * 10.0);
                    let (h, _, _) = c.dims();
                    json!({"x": l.x, "z": l.z, "y": c.base.length() - d.radius, "facing_deg": (ahead.x - l.x).atan2(-(ahead.z - l.z)).to_degrees().rem_euclid(360.0), "width": c.w, "height": h, "rock": if c.lime { "limestone" } else { "sandstone" }})
                })
                .collect(),
        )
    }

    /// Biome, slope (degrees) and forest density at a place: the part of `terrain_info` that is cheap to ask often.
    pub fn ground_cover(&self, b: usize, dir: DVec3) -> (&'static str, f64, f64) {
        let (d, st, up) = (&self.cosmos.bodies[b].data, &self.body_stamps[b], dir.as_vec3());
        let (h, wl) = d.height_water_dir(dir, st);
        let n = d.normal_dir(dir, st, 1.0);
        let slope = 1.0 - n.dot(up);
        let wp = WPos::from_d(dir * d.radius);
        let forest = d.forest_density(wp, up, h, slope) * if procgen::cleared(wp, st) || procgen::glade(wp, st).is_some_and(|t| t < 1.0) { 0.0 } else { 1.0 };
        let biome = if d.has_water && h < wl { "water" } else { d.biome_name(wp, up, h, slope) };
        (biome, n.dot(up).clamp(-1.0, 1.0).acos().to_degrees() as f64, forest as f64)
    }

    fn terrain_info(&self, b: usize, dir: DVec3) -> Value {
        let d = &self.cosmos.bodies[b].data;
        let st = &self.body_stamps[b];
        let up = dir.as_vec3();
        let (h, wl) = d.height_water_dir(dir, st);
        let underwater = d.has_water && h < wl;
        let n = d.normal_dir(dir, st, 1.0);
        let slope = 1.0 - n.dot(up);
        let wp = WPos::from_d(dir * d.radius);
        let dens = d.forest_density(wp, up, h, slope) * if procgen::cleared(wp, st) || procgen::glade(wp, st).is_some_and(|t| t < 1.0) { 0.0 } else { 1.0 };
        let l = self.sites[b].to_local(dir * d.radius);
        let (lat, lon) = universe::latlon_from_dir(dir);
        // (on a volcano: which, how far out on it, and its summit; see procgen::Volcano)
        let volcano = d.volcano_at(wp).map(|(v, x)| {
            let c = self.sites[b].to_local(v.c.to_d());
            json!({"kind": if v.kind == 0 { "stratovolcano" } else { "shield" }, "active": v.active, "x": c.x, "z": c.z, "radius": v.r,
                   "summit": v.base + procgen::volcano_profile(v.crater / v.r, v.kind, v.h, v.crater / v.r), "crater_radius": v.crater,
                   "out": x, "rock": "basalt"})
        });
        // (in a dune sea: its share of dunes, their kind and the sand supply; see Shape::field_extra)
        let erg = d.erg_at(wp, up).map(|(e, k, s, dh)| json!({"share": e, "kind": k, "supply": s, "dunes": dh}));
        // (in karst: its share, how much is tower karst, the feature here and its height; see Shape::field_extra)
        let karst = d.karst_at(wp, up).map(|(k, t, f, dh)| json!({"share": k, "towers": t, "feature": f, "relief": dh}));
        json!({"x": l.x, "z": l.z, "lat": lat, "lon": lon, "height": h, "slope_deg": n.dot(up).clamp(-1.0, 1.0).acos().to_degrees(), "forest_density": dens,
               "biome": if underwater { "water" } else { d.biome_name(wp, up, h, slope) }, "rock": d.rock_name(wp, up), "underwater": underwater, "body": d.name,
               "volcano": volcano, "erg": erg, "karst": karst})
    }

    /// Replace or add a body definition and rebuild the universe, keeping the player in place when possible.
    fn edit_bodies(&mut self, edit: impl FnOnce(&mut Vec<universe::Body>) -> Result<(), String>) -> Result<(), String> {
        let mut u = self.cosmos.universe.clone();
        let sys = u.system_mut().ok_or("no active star system")?;
        edit(&mut sys.bodies)?;
        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
        let local = self.player_local();
        let yaw = self.yaw_deg();
        let mode = self.player.mode;
        self.set_universe(u)?;
        match self.cosmos.find(&name) {
            Some(b) if self.cosmos.bodies[b].def.kind != BodyKind::Star => {
                self.goto_body(b);
                let g = self.ground(local.x as f32, local.z as f32) as f64;
                self.set_player_local(local.x, local.y.max(g), local.z);
                self.set_yaw_deg(yaw);
                self.player.mode = mode;
            }
            _ => self.spawn_player_default(),
        }
        Ok(())
    }

    /// A point for `gravity_at` / `get_sky`: body + lat/lon/alt, or site-local x/y/z,
    /// or (with neither) where the player is. Returns the body and the point in its frame.
    fn api_point(&self, p: &Value) -> Result<(usize, DVec3), String> {
        let b = self.api_body(p)?;
        if self.cosmos.bodies[b].def.kind == BodyKind::Star {
            return Err("that is a star; pick a planet or moon".into());
        }
        let num = |k: &str| p.get(k).and_then(|v| v.as_f64());
        let r = self.cosmos.bodies[b].def.radius;
        let on_ground = |dir: DVec3, alt: f64| dir * (r + self.cosmos.bodies[b].data.height_dir(dir, &self.body_stamps[b]) as f64 + alt);
        if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
            return Ok((b, on_ground(universe::dir_from_latlon(lat, lon), num("alt").unwrap_or(0.0))));
        }
        if let (Some(x), Some(z)) = (num("x"), num("z")) {
            let dir = self.sites[b].dir(x, z);
            return Ok((b, match num("y") {
                Some(y) => dir * (r + y),
                None => on_ground(dir, num("alt").unwrap_or(0.0)),
            }));
        }
        if b == self.frame_body {
            let pp = self.player.pos;
            return Ok((b, pp + pp.normalize_or_zero() * num("alt").unwrap_or(0.0)));
        }
        Ok((b, on_ground(self.sites[b].up, num("alt").unwrap_or(0.0))))
    }

    /// Turn what `define_body` was given into a consistent definition: the bulk properties
    /// from any sufficient subset, the orbit from its size or its period, the spin from a
    /// sidereal period or a day length. Contradictions are refused with the numbers.
    fn resolve_body_patch(&self, name: &str, patch: &mut Value) -> Result<(), String> {
        use universe::{Physical, PhysicalInput};
        let existing = self.cosmos.find(name).map(|i| self.cosmos.bodies[i].def.clone());
        let star = self.cosmos.star().map(|s| self.cosmos.bodies[s].def.name.clone()).unwrap_or_default();
        let m = patch.as_object_mut().ok_or("params must be an object")?;
        m.remove("physical");
        m.remove("sea_level_in_effect");
        // 0 means "derive it", like in scene files
        let pos = |m: &serde_json::Map<String, Value>, k: &str| m.get(k).and_then(|v| v.as_f64()).filter(|v| *v != 0.0);
        let mut inp = PhysicalInput { radius: pos(m, "radius"), mass: pos(m, "mass"), density: pos(m, "density"), surface_gravity: pos(m, "surface_gravity"), escape_velocity: pos(m, "escape_velocity") };
        let n = [inp.radius, inp.mass, inp.density, inp.surface_gravity, inp.escape_velocity].iter().flatten().count();
        if n > 0 || existing.is_none() {
            if n < 2 {
                // one value: keep the size, or (for a new size) the surface gravity, of what is there
                let (r0, g0) = existing.as_ref().map(|b| (b.radius, b.physical().surface_gravity)).unwrap_or((universe::Body::default().radius, 9.81));
                if inp.radius.is_some() {
                    inp.surface_gravity = Some(g0);
                } else {
                    inp.radius = Some(r0);
                    if n == 0 {
                        inp.surface_gravity = Some(g0);
                    }
                }
            }
            let ph = Physical::solve(inp).map_err(|e| format!("define_body: {e}"))?;
            if !(1000.0..=1.0e8).contains(&ph.radius) {
                return Err(format!("define_body: these values give a radius of {:.4e} m; it must be between 1 km and 100,000 km", ph.radius));
            }
            m.insert("radius".into(), json!(ph.radius));
            m.insert("mass".into(), json!(ph.mass));
            m.insert("surface_gravity".into(), json!(ph.surface_gravity));
            m.remove("density");
            m.remove("escape_velocity");
        }
        // orbit: only the fields that are passed change; the period follows from the size (or the size from a period)
        let is_star = m.get("kind").and_then(|k| k.as_str()).map(|k| k == "star").unwrap_or(existing.as_ref().is_some_and(|b| b.kind == BodyKind::Star));
        let parent_name = m.get("parent").and_then(|v| v.as_str()).map(String::from).or(existing.as_ref().map(|b| b.parent.clone())).unwrap_or(if is_star { String::new() } else { star });
        let parent = if parent_name.is_empty() { None } else { Some(self.body_index(&parent_name).map_err(|e| format!("define_body: parent: {e}"))?) };
        if let Some(o) = m.get("orbit").cloned() {
            let given = o.as_object().ok_or("define_body: orbit must be an object, for example {\"semi_major_axis\": 2500000}")?;
            let mut orbit = existing.as_ref().map(|b| serde_json::to_value(&b.orbit).unwrap()).unwrap_or(json!({}));
            for (k, v) in given {
                orbit[k] = v.clone();
            }
            let period = pos(given, "period");
            if let Some(period) = period {
                let pi = parent.ok_or("define_body: orbit.period needs a parent to orbit")?;
                let pm = self.cosmos.bodies[pi].mass;
                if period < 0.0 {
                    return Err("define_body: orbit.period must be positive".into());
                }
                match pos(given, "semi_major_axis") {
                    Some(a) => {
                        let derived = universe::kepler_period(a, pm);
                        if (derived - period).abs() > 0.01 * derived {
                            return Err(format!(
                                "define_body: orbit.period is not a free choice. Around {} (mass {:.4e} kg) an orbit with semi_major_axis {} m takes {:.0} s (Kepler's third law), not {}. Pass only one of them (period alone gives semi_major_axis {:.0} m), or change the parent's mass.",
                                self.cosmos.bodies[pi].def.name, pm, a, derived, period, universe::kepler_axis(period, pm)
                            ));
                        }
                    }
                    None => orbit["semi_major_axis"] = json!(universe::kepler_axis(period, pm)),
                }
            }
            orbit["period"] = json!(0.0);
            m.insert("orbit".into(), orbit);
        }
        let axis = m.get("orbit").and_then(|o| o["semi_major_axis"].as_f64()).or(existing.as_ref().map(|b| b.orbit.semi_major_axis)).unwrap_or(0.0);
        if existing.is_none() && !is_star && axis <= 0.0 {
            return Err("define_body: a new planet or moon needs an orbit: pass orbit.semi_major_axis (metres from the parent's centre) or orbit.period (seconds)".into());
        }
        // spin: day_length is noon to noon, rotation_period is against the stars
        if let Some(day) = m.remove("day_length").and_then(|v| v.as_f64()) {
            if !(day.is_finite() && day > 0.0) {
                return Err("define_body: day_length must be a positive number of seconds".into());
            }
            let year = match parent {
                Some(pi) if self.cosmos.bodies[pi].def.kind == BodyKind::Star || self.cosmos.bodies[pi].parent.is_none() => if axis > 0.0 { universe::kepler_period(axis, self.cosmos.bodies[pi].mass) } else { 0.0 },
                Some(pi) => self.cosmos.year(pi),
                None => 0.0,
            };
            let sidereal = universe::sidereal_from_solar(day, year);
            if let Some(rp) = pos(m, "rotation_period")
                && (rp - sidereal).abs() > 0.01 * sidereal {
                    return Err(format!("define_body: rotation_period {rp} s (one turn against the stars) and day_length {day} s (noon to noon) contradict each other: with a year of {year:.0} s that day needs a rotation_period of {sidereal:.1} s. Pass only one."));
                }
            m.insert("rotation_period".into(), json!(sidereal));
        }
        Ok(())
    }

    /// The core methods. Call through `tools::call`, which validates the
    /// parameters first; this function assumes `p` is a JSON object.
    pub fn api(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        let num = |k: &str| p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        match method {
            "describe" => Ok(self.describe()),
            "command" => {
                let line = p["line"].as_str().ok_or("params.line required")?;
                self.exec(line).map(Value::String)
            }
            "get_state" => Ok(self.state_json()),
            "screenshot" => {
                // in third person a placed picture leaves the character where it is and shows it from there
                let placed = ["x", "y", "z", "lat", "lon", "alt", "body", "look_at"].iter().any(|k| p.get(*k).is_some_and(|v| !v.is_null()));
                let third = self.settings.view == "third" && !self.in_a_vehicle();
                let same_body = p.get("body").and_then(|b| b.as_str()).is_none_or(|b| self.body_index(b).is_ok_and(|b| b == self.frame_body));
                let back = (third && placed && same_body).then(|| crate::agent::cam_save(self));
                self.api_camera(p, true)?;
                if back.is_some() {
                    self.photo = Some((self.player.eye(), self.player.forward()));
                } else if third {
                    // (it may have been moved or turned since the last frame)
                    crate::character::follow(self);
                }
                if let Some(t) = num("time_of_day") {
                    self.settings.time_of_day = t.rem_euclid(24.0);
                }
                let w = p["width"].as_u64().unwrap_or(1280).clamp(64, 7680) as u32;
                let h = p["height"].as_u64().unwrap_or(720).clamp(64, 4320) as u32;
                if p["settle"].as_bool().unwrap_or(true) {
                    self.settle(p["settle_seconds"].as_f64().unwrap_or(20.0) as f32);
                }
                let path = self.save_screenshot(p["path"].as_str().map(String::from), w, h, p["hud"].as_bool().unwrap_or(false));
                let pj = self.player_json();
                // (where the picture was taken from: in third person and the 2.5D views that is not the player's eyes)
                let (eye, look, _) = self.camera_rig();
                self.photo = None;
                if let Some(b) = back {
                    crate::agent::cam_restore(self, &b, false);
                }
                let path = path?;
                let (ex, up, ez) = self.site().axes_at(eye);
                let (yaw, pitch) = (look.dot(ex).atan2(-look.dot(ez)).to_degrees(), look.dot(up).clamp(-1.0, 1.0).asin().to_degrees());
                Ok(json!({"path": path, "width": w, "height": h, "camera": {"eye": round3(self.site().to_local(eye)), "yaw_deg": yaw as f32, "pitch_deg": pitch as f32, "body": pj["body"], "lat": pj["lat"], "lon": pj["lon"], "altitude": pj["altitude"]}}))
            }
            "set_camera" | "teleport" => {
                self.api_camera(p, false)?;
                Ok(self.player_json())
            }
            "query_terrain" => {
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let dirs: Vec<DVec3> = if let Some(a) = p.get("points") {
                    let pts: Vec<[f64; 2]> = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
                    pts.iter().map(|q| site.dir(q[0], q[1])).collect()
                } else if let Some(a) = p.get("latlon") {
                    let pts: Vec<[f64; 2]> = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
                    pts.iter().map(|q| universe::dir_from_latlon(q[0], q[1])).collect()
                } else if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    vec![universe::dir_from_latlon(lat as f64, lon as f64)]
                } else {
                    vec![site.dir(num("x").ok_or("x/z, lat/lon, points or latlon required")? as f64, num("z").ok_or("z required")? as f64)]
                };
                // (ground agent: and the cave mouths near each, when there are few points: finding them takes a while)
                let few = dirs.len() <= 16;
                Ok(Value::Array(
                    dirs.into_iter()
                        .map(|d| {
                            let mut v = self.terrain_info(b, d);
                            if few {
                                v["cave_mouths"] = self.cave_mouths_near(b, d);
                            }
                            v
                        })
                        .collect(),
                ))
            }
            "edit_terrain" => {
                let kind = match p["kind"].as_str().unwrap_or("flatten") {
                    "flatten" => 0.0,
                    "raise" => 1.0,
                    "clear" => 2.0,
                    "glade" => procgen::GLADE,
                    k => return Err(format!("unknown kind {k} (flatten|raise|clear|glade)")),
                };
                let b = self.api_body(p)?;
                let (x, z) = if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    let l = self.sites[b].to_local(universe::dir_from_latlon(lat as f64, lon as f64) * self.sites[b].radius);
                    (l.x as f32, l.z as f32)
                } else {
                    (num("x").ok_or("x (or lat/lon) required")?, num("z").ok_or("z required")?)
                };
                let radius = num("radius").unwrap_or(20.0);
                let height = num("height").unwrap_or_else(|| if kind == 0.0 { self.ground_on(b, x as f64, z as f64) } else { 0.0 });
                let falloff = num("falloff").unwrap_or(radius * 0.5);
                self.stamp_room()?;
                self.add_stamp(StampDef { road_end: None, x, z, radius, height, kind, falloff, body: self.body_name_for(b) });
                Ok(json!({"edits": self.stamps.len()}))
            }
            "undo_terrain" => self.exec("undo_terrain").map(Value::String),
            "spawn" => {
                let mut e: Entity = serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                e.sanitize();
                let prop = e.mesh.starts_with("prop:");
                if !prop {
                    self.check_mesh(&e.mesh)?;
                }
                crate::physics::check_material(&e.material)?;
                if p.get("body").is_none() {
                    e.body = self.frame_body_name();
                } else {
                    let b = self.body_index(&e.body)?;
                    e.body = self.body_name_for(b);
                }
                if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    let b = self.body_or_home(&e.body);
                    let l = self.sites[b].to_local(universe::dir_from_latlon(lat as f64, lon as f64) * self.sites[b].radius);
                    e.position = [l.x as f32, num("height").unwrap_or(0.0), l.z as f32];
                    e.snap_to_ground = true;
                } else if p.get("position").is_none() {
                    let q = self.site().to_local(self.player.pos + self.player.heading * 6.0);
                    e.position = [q.x as f32, if prop { 0.0 } else { 0.5 }, q.z as f32];
                    e.snap_to_ground = true;
                }
                if prop {
                    crate::architect::props::by_hand(&mut e)?;
                }
                // (the limit is on the live list: an entity far away goes to the world store)
                if self.scripts.ctx.borrow().entities.len() >= crate::script::MAX_SCRIPT_ENTITIES && !crate::world::would_store(self, &e) {
                    return Err(format!("entity limit reached ({} live); delete some first, or build farther from the camera", crate::script::MAX_SCRIPT_ENTITIES));
                }
                let id = self.spawn_entity(e);
                Ok(json!({"id": id}))
            }
            "update_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                if let Some(m) = p.get("mesh").and_then(|m| m.as_str()) {
                    self.check_mesh(m)?;
                }
                if let Some(b) = p.get("body").and_then(|b| b.as_str()) {
                    self.body_index(b)?;
                }
                if let Some(m) = p.get("material").and_then(|m| m.as_str()) {
                    crate::physics::check_material(m)?;
                }
                // any change wakes a resting body
                self.rigid.remove(&id);
                if self.world.store.contains(id) && !self.scripts.ctx.borrow().entities.iter().any(|e| e.id == id) {
                    // unloaded: changed where it is kept, and placed again (it may have moved to another cell)
                    let mut ent = crate::world::get(self, id).ok_or(format!("no entity {id}"))?;
                    let mut v = serde_json::to_value(&ent).map_err(|e| e.to_string())?;
                    for (k, val) in p.as_object().ok_or("params must be an object")? {
                        if k != "id" {
                            v[k] = val.clone();
                        }
                    }
                    ent = serde_json::from_value(v).map_err(|e| e.to_string())?;
                    ent.sanitize();
                    crate::world::take(self, id);
                    crate::world::place(self, ent);
                    return Ok(json!({"id": id, "unloaded": self.world.store.contains(id)}));
                }
                let mut c = self.scripts.ctx.borrow_mut();
                let e = c.entities.iter_mut().find(|e| e.id == id).ok_or(format!("no entity {id}"))?;
                let mut v = serde_json::to_value(&*e).map_err(|e| e.to_string())?;
                for (k, val) in p.as_object().ok_or("params must be an object")? {
                    if k != "id" {
                        v[k] = val.clone();
                    }
                }
                *e = serde_json::from_value(v).map_err(|e| e.to_string())?;
                e.sanitize();
                let key = format!("entity:{id}");
                drop(c);
                if p.get("script").is_some() {
                    self.script_inited.remove(&key);
                }
                Ok(json!({"id": id}))
            }
            "delete_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let mut c = self.scripts.ctx.borrow_mut();
                if !c.entities.iter().any(|e| e.id == id) {
                    drop(c);
                    return if crate::world::take(self, id).is_some() { Ok(json!(format!("deleted {id}"))) } else { Err(format!("no entity {id}")) };
                }
                let gone = crate::sceneedit::delete_with_children(&mut c.entities, &[id].into_iter().collect(), p["children"].as_str() == Some("delete"));
                Ok(json!(if gone.len() > 1 { format!("deleted {id} and {} descendants", gone.len() - 1) } else { format!("deleted {id}") }))
            }
            "get_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let c = self.scripts.ctx.borrow();
                let (e, unloaded) = match c.entities.iter().find(|e| e.id == id) {
                    Some(e) => (e.clone(), false),
                    None => (crate::world::get(self, id).ok_or(format!("no entity {id}"))?, true),
                };
                drop(c);
                // a lifecycle is reported as it stands now (an unloaded entity's is computed on read)
                let mut e = e;
                let caught = crate::world::catchup::read_view(self, &mut e);
                let mut v = serde_json::to_value(&e).unwrap();
                v["physics"] = self.entity_physics(&e);
                if let Some(c) = caught {
                    v["lifecycle_caught_up"] = c;
                }
                if unloaded {
                    // kept in the world store: its cell is far from the camera
                    v["unloaded"] = json!(true);
                    v["cell"] = json!(self.world.store.cell_of(id).map(|k| k.to_string()));
                }
                Ok(v)
            }
            "apply_impulse" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let vec = |k: &str| p.get(k).map(|v| serde_json::from_value::<[f64; 3]>(v.clone()).map_err(|_| format!("{k} must be [x, y, z]"))).transpose();
                let (impulse, dv) = (vec("impulse")?, vec("velocity")?);
                if impulse.is_none() && dv.is_none() {
                    return Err("apply_impulse: pass impulse [x,y,z] in newton seconds (kg m/s) and/or velocity [x,y,z] in m/s to add".into());
                }
                if self.world.store.contains(id) && !self.scripts.ctx.borrow().entities.iter().any(|e| e.id == id) {
                    // a push brings an unloaded entity back to life (the streamer puts it away again once it rests)
                    if let Some(ent) = crate::world::take(self, id) {
                        self.scripts.ctx.borrow_mut().entities.push(ent);
                    }
                }
                let mut c = self.scripts.ctx.borrow_mut();
                let e = c.entities.iter_mut().find(|e| e.id == id).ok_or(format!("no entity {id}"))?;
                if !e.dynamic {
                    return Err(format!("entity {id} is static, so nothing can push it. Make it dynamic first: update_entity {{id: {id}, dynamic: true}}"));
                }
                let mass = crate::physics::mass_props(e).mass.max(1e-9);
                for k in 0..3 {
                    e.velocity[k] += (impulse.map(|i| i[k] / mass).unwrap_or(0.0) + dv.map(|v| v[k]).unwrap_or(0.0)) as f32;
                }
                e.sanitize();
                Ok(json!({"id": id, "velocity": e.velocity, "mass": mass}))
            }
            "list_materials" => Ok(json!({
                "materials": crate::physics::MATERIALS.iter().map(|m| json!({"name": m.name, "density": m.density, "restitution": m.restitution, "friction": m.friction, "floats_in_water": m.density < crate::physics::WATER_DENSITY})).collect::<Vec<_>>(),
                "note": "density in kg/m^3. An entity's mass is density times the volume of its shape unless it has a mass or density of its own.",
            })),
            "gravity_at" => {
                let (b, pt) = self.api_point(p)?;
                let rt = &self.cosmos.bodies[b];
                let t = self.utime();
                let pos = self.cosmos.positions(t);
                let rot = self.cosmos.orientation(b, t);
                let sys = pos[b] + rot * pt;
                let scale = self.settings.gravity_scale as f64;
                let total = self.gravity_vec(b, pt);
                let r = pt.length().max(1.0);
                let up = pt / r;
                let alt = r - rt.def.radius;
                let gm = universe::G_CONST * rt.mass * scale;
                let spin = self.cosmos.spin(b);
                Ok(json!({
                    "body": rt.def.name, "altitude": alt, "distance_from_centre": r,
                    "gravity": total.length(), "down": -total.dot(up),
                    "by_body": self.cosmos.bodies.iter().enumerate().map(|(j, o)| json!({"name": o.def.name, "acceleration": self.cosmos.pull(j, pos[j], sys).length() * scale})).collect::<Vec<_>>(),
                    "tide": (self.cosmos.tide(&pos, b, sys) * scale).length(),
                    "centrifugal": spin.cross(spin.cross(pt)).length(),
                    "weight_of_1kg": total.length(),
                    "air_density": crate::physics::air_density(crate::physics::AIR_DENSITY * rt.def.atmosphere.clamp(0.0, 1.0) as f64, alt),
                    "escape_velocity": (2.0 * gm / r).sqrt(), "circular_orbit_speed": (gm / r).sqrt(), "circular_orbit_period": std::f64::consts::TAU * (r * r * r / gm.max(1e-30)).sqrt(),
                    "gravity_scale": scale,
                }))
            }
            "get_sky" => {
                let (b, pt) = self.api_point(p)?;
                let t = self.utime();
                let sky = self.cosmos.sky(t, b, pt);
                let up = pt.normalize_or(DVec3::Y);
                let (east, north) = universe::east_north(up);
                let look = |d: DVec3| (d.dot(up).clamp(-1.0, 1.0).asin().to_degrees(), d.dot(east).atan2(d.dot(north)).to_degrees().rem_euclid(360.0));
                let (el, az) = look(sky.sun_dir);
                let star = self.cosmos.star().map(|s| &self.cosmos.bodies[s]);
                let (lat, lon) = universe::latlon_from_dir(up);
                let year = self.cosmos.year(b);
                Ok(json!({
                    "body": self.cosmos.bodies[b].def.name, "lat": lat, "lon": lon,
                    "clock": {"universe_time": t, "day": self.day, "time_of_day": self.settings.time_of_day, "rate": self.clock_rate(),
                              "day_length_s": self.cosmos.solar_day(b), "year_s": year, "year_fraction": if year > 0.0 { json!((t / year).rem_euclid(1.0)) } else { Value::Null }},
                    // (the weather where the camera is: by place, from its climate, unless set by hand)
                    "weather": {"by_place": self.settings.weather_regional && !self.settings.weather_auto, "cloud_cover": self.settings.cloud_cover, "rain": self.settings.rain, "snow": self.settings.snow,
                                "climate_moisture": self.wx_place.map(|w| w.2), "climate_temperature": self.wx_place.map(|w| w.3),
                                // (how wet the surfaces are and how full the puddles, following the rain: weather.rs Wetness)
                                "wetness": self.wetness.unwrap_or_default().surface, "puddles": self.wetness.unwrap_or_default().puddles,
                                // (what has fallen and lies: weather.rs Snowpack)
                                "snow_lying": {"depth_cm": (self.snowpack.unwrap_or_default().depth * 1000.0).round() / 10.0, "roads_cm": (self.snowpack.unwrap_or_default().road * 1000.0).round() / 10.0,
                                               "cover": self.snow_on_ground(), "thawing": self.snowpack.is_some_and(|p| p.thawing())}},
                    "sun": {"name": star.map(|s| s.def.name.clone()), "elevation_deg": el, "azimuth_deg": az, "up": el > 0.0, "distance": sky.sun_distance,
                            "angular_diameter": star.map(|s| 2.0 * (s.def.radius / sky.sun_distance.max(1.0)).min(1.0).asin().to_degrees()),
                            "eclipse": sky.eclipse, "eclipsed_by": sky.eclipsed_by},
                    "bodies": sky.bodies.iter().filter(|o| o.kind != BodyKind::Star).map(|o| {
                        let (el, az) = look(o.dir);
                        let mut v = serde_json::to_value(o).unwrap();
                        v["elevation_deg"] = json!(el);
                        v["azimuth_deg"] = json!(az);
                        v["up"] = json!(el > 0.0);
                        v
                    }).collect::<Vec<_>>(),
                    "note": "azimuth: 0 north, 90 east. phase: lit fraction of the disc. eclipse / in_shadow: fraction of the star's disc hidden by another body.",
                }))
            }
            "list_entities" => {
                let c = self.scripts.ctx.borrow();
                let tag = p["tag"].as_str();
                Ok(Value::Array(
                    c.entities
                        .iter()
                        .filter(|e| tag.map(|t| e.tags.iter().any(|x| x == t)).unwrap_or(true))
                        .map(|e| json!({"id": e.id, "name": e.name, "mesh": e.mesh, "position": e.position, "tags": e.tags, "has_script": !e.script.is_empty()}))
                        .collect(),
                ))
            }
            "run_script" => {
                let src = p["source"].as_str().ok_or("source required")?;
                self.scripts.eval(src).map(Value::String)
            }
            "set_script" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let src = p["source"].as_str().unwrap_or("").to_string();
                if !src.is_empty() {
                    // refuse a script that cannot compile instead of failing every frame
                    self.scripts.rhai.compile(&src).map_err(|e| format!("script '{name}' does not compile: {e}"))?;
                }
                self.scripts.globals.retain(|(n, _)| n != &name);
                self.script_inited.remove(&format!("global:{name}"));
                if !src.is_empty() {
                    self.scripts.globals.push((name.clone(), src));
                }
                Ok(json!({"scripts": self.scripts.globals.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()}))
            }
            "get_settings" => Ok(serde_json::to_value(&self.settings).unwrap()),
            "set_settings" => {
                let old = self.settings.clone();
                // work on a copy: if any value is bad, nothing changes
                let mut next = self.settings.clone();
                if let Some(preset) = p.get("preset").and_then(|v| v.as_str())
                    && !next.apply_preset(preset) {
                        return Err(format!("unknown preset '{preset}' (low, medium, high, ultra, extreme)"));
                    }
                if let Some(preset) = p.get("physics").and_then(|v| v.as_str())
                    && !next.apply_physics_preset(preset) {
                        return Err(format!("unknown physics preset '{preset}' (realistic, arcade)"));
                    }
                if let Some(preset) = p.get("weather").and_then(|v| v.as_str())
                    && !next.apply_weather_preset(preset) {
                        return Err(format!("unknown weather '{preset}' ({})", crate::settings::WEATHER_PRESETS.join(", ")));
                    }
                for (k, v) in p.as_object().ok_or("object expected")? {
                    if k != "preset" && k != "physics" && k != "weather" {
                        next.set_checked(k, v.clone())?;
                    }
                }
                if let Some(on) = p.get("city_life") {
                    self.city_life.off = *on == json!(false) || *on == json!(0);
                }
                self.settings = next;
                if p.get("snow_cover").is_some() {
                    // (asked for by hand: that is what lies now, also when the setting was the same before. 0 clears it)
                    self.snowpack = Some(crate::weather::Snowpack::laid(self.settings.snow_cover));
                }
                self.apply_settings_change(&old);
                Ok(serde_json::to_value(&self.settings).unwrap())
            }
            "census" => {
                let cur = self.player_local();
                let x = num("x").map(|v| v as f64).unwrap_or(cur.x);
                let z = num("z").map(|v| v as f64).unwrap_or(cur.z);
                let r = num("radius").unwrap_or(100.0).max(0.0);
                let site = self.site();
                let c = self.forest.census(site.dir(x, z) * site.radius, r);
                let mut m = serde_json::Map::new();
                for (i, a) in self.archetypes.iter().enumerate() {
                    m.insert(a.species.name.to_string(), json!(c[i]));
                }
                // the animals share one archetype ("fauna" above is their sum): here by kind
                let fc = self.forest.fauna_census(site.dir(x, z) * site.radius, r);
                let fauna: serde_json::Map<String, Value> = crate::fauna::SPECIES.iter().map(|(sp, name)| (name.to_string(), json!(fc[*sp as usize].0))).collect();
                let nearest: serde_json::Map<String, Value> = crate::fauna::SPECIES
                    .iter()
                    .filter(|(sp, _)| fc[*sp as usize].0 > 0)
                    .map(|(sp, name)| {
                        let l = site.to_local(fc[*sp as usize].1);
                        (name.to_string(), json!([(l.x * 10.0).round() / 10.0, (l.z * 10.0).round() / 10.0]))
                    })
                    .collect();
                Ok(json!({"radius": r, "counts": m, "fauna": fauna, "nearest": nearest, "note": "only tiles currently streamed in are counted; insects stream within about 35 m, ground birds within the ground-cover distance"}))
            }
            "save_scene" => {
                let path = p["path"].as_str().ok_or("path required")?;
                let saved = self.save_scene_file(path)?;
                Ok(json!({"path": saved, "entities": self.scripts.ctx.borrow().entities.len() + self.world.store.stored_entities()}))
            }
            "load_scene" => {
                let warnings = if let Some(path) = p["path"].as_str() {
                    self.load_scene_file(path)?
                } else {
                    self.load_scene(p.get("scene").ok_or("path or scene required")?)?
                };
                Ok(json!({"entities": self.scripts.ctx.borrow().entities.len() + self.world.store.stored_entities(), "warnings": warnings}))
            }
            "get_scene" => self.scene_json(),
            "set_input" => {
                // drive the player like a human would (for agent play-testing)
                self.input.forward = num("forward").unwrap_or(0.0);
                self.input.right = num("right").unwrap_or(0.0);
                self.input.up = num("up").unwrap_or(0.0);
                self.input.run = p["run"].as_bool().unwrap_or(false);
                self.input.jump = p["jump"].as_bool().unwrap_or(false);
                self.input.crouch = p["crouch"].as_bool().unwrap_or(false);
                self.input.sprint = p["sprint"].as_bool().unwrap_or(false);
                self.input.walk = p["walk"].as_bool().unwrap_or(false);
                self.input.aim = p["aim"].as_bool().unwrap_or(false);
                let mut held = std::collections::HashSet::new();
                if let Some(list) = p["actions"].as_array() {
                    for a in list {
                        let a = a.as_str().ok_or("actions must be action names")?;
                        if !self.input_map.is_action(a) {
                            return Err(format!("unknown action '{a}' (get_bindings lists them)"));
                        }
                        held.insert(a.to_string());
                    }
                }
                self.input_map.agent_held = held;
                Ok(json!({"ok": true}))
            }
            // ---- universe and procedural generation
            "list_bodies" => {
                let t = self.utime();
                let pos = self.cosmos.positions(t);
                let me = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
                Ok(Value::Array(
                    self.cosmos
                        .bodies
                        .iter()
                        .enumerate()
                        .map(|(i, b)| {
                            json!({"name": b.def.name, "kind": b.def.kind, "parent": b.def.parent, "radius": b.def.radius, "surface_gravity": self.cosmos.gravity(i, b.def.radius),
                                   "mass": b.mass, "density": b.def.physical().density, "escape_velocity": b.def.physical().escape_velocity,
                                   "rotation_period": b.def.rotation_period, "day_length": self.cosmos.solar_day(i),
                                   "atmosphere": b.def.atmosphere, "preset": b.def.preset, "custom_terrain": b.def.terrain.is_some(), "has_water": b.data.has_water,
                                   "sea_level": if b.data.has_water { json!(b.data.sea_level) } else { Value::Null }, "vegetation": b.data.biome.vegetation,
                                   "height_range": [b.data.min_height, b.data.max_height], "spawn": b.def.spawn, "sphere_of_influence": if b.soi.is_finite() { json!(b.soi) } else { Value::Null },
                                   "orbit_period_s": b.period, "system_position": v3(pos[i]), "distance": (pos[i] - me).length(), "home": i == self.cosmos.home, "player_here": i == self.frame_body})
                        })
                        .collect(),
                ))
            }
            "get_body" => {
                let b = self.api_body(p)?;
                let rt = &self.cosmos.bodies[b];
                let mut v = serde_json::to_value(&rt.def).unwrap();
                // show the recipe in effect, also when it comes from a preset
                if rt.def.terrain.is_none() {
                    if let Some((t, bi)) = procgen::preset(&rt.def.preset, rt.def.radius) {
                        v["terrain"] = serde_json::to_value(&t).unwrap();
                        if rt.def.biome.is_none() {
                            v["biome"] = serde_json::to_value(&bi).unwrap();
                        }
                    }
                }
                v["sea_level_in_effect"] = if rt.data.has_water { json!(rt.data.sea_level) } else { Value::Null };
                // (ground agent) the climate rules in effect on a body with biomes
                if let Some(c) = &rt.data.climate {
                    v["climate_in_effect"] = c.describe();
                }
                // (ground agent) the flora dials in effect (all 1 without a flora block)
                v["flora_in_effect"] = match &rt.data.flora {
                    Some(f) => f.describe(),
                    None => crate::biomes::Flora::build(&Default::default()).unwrap().describe(),
                };
                // (ground agent) the terrain shape knobs in effect (all 1 without a shape block), and how walkable the land is
                v["shape_in_effect"] = match &rt.data.shape {
                    Some(s) => s.describe(),
                    None => crate::shape::Shape::build(&Default::default(), rt.def.radius).unwrap().describe(),
                };
                if rt.def.kind != BodyKind::Star {
                    v["walkability"] = json!((*rt.data.walk30.get_or_init(|| rt.data.walkability(30.0)) * 1000.0).round() / 1000.0);
                }
                // everything that follows from the definition (read-only; define_body ignores it)
                let ph = rt.def.physical();
                let gm = universe::G_CONST * rt.mass;
                let sid = rt.def.rotation_period;
                let a = rt.def.orbit.semi_major_axis;
                v["physical"] = json!({
                    "mass": ph.mass, "radius": ph.radius, "density": ph.density, "surface_gravity": ph.surface_gravity, "escape_velocity": ph.escape_velocity,
                    "low_orbit_speed": (gm / ph.radius).sqrt(),
                    "rotation_period": sid, "day_length": self.cosmos.solar_day(b),
                    "synchronous_orbit_radius": if sid.abs() > 1e-9 { json!((gm * (sid / std::f64::consts::TAU).powi(2)).cbrt()) } else { Value::Null },
                    "orbit_period": rt.period, "orbital_speed": if rt.period > 0.0 { json!(std::f64::consts::TAU * a / rt.period) } else { Value::Null },
                    "year": self.cosmos.year(b),
                    "sphere_of_influence": if rt.soi.is_finite() { json!(rt.soi) } else { Value::Null },
                    "air_density": crate::physics::AIR_DENSITY * rt.def.atmosphere.clamp(0.0, 1.0) as f64,
                });
                Ok(v)
            }
            "define_body" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let mut patch = p.clone();
                self.resolve_body_patch(&name, &mut patch)?;
                self.edit_bodies(move |bodies| {
                    match bodies.iter_mut().find(|b| b.name.eq_ignore_ascii_case(&name)) {
                        Some(b) => {
                            let mut v = serde_json::to_value(&*b).unwrap();
                            for (k, val) in patch.as_object().unwrap() {
                                v[k] = if k == "geology" && val.is_object() { json!(crate::geology::GeoRules::patched(b.geology.as_ref(), val)?) } else { val.clone() };
                            }
                            *b = serde_json::from_value(v).map_err(|e| e.to_string())?;
                        }
                        None => {
                            let mut b: universe::Body = serde_json::from_value(patch).map_err(|e| e.to_string())?;
                            if b.parent.is_empty() && b.kind != BodyKind::Star {
                                b.parent = bodies.iter().find(|x| x.kind == BodyKind::Star).map(|x| x.name.clone()).unwrap_or_default();
                            }
                            bodies.push(b);
                        }
                    }
                    Ok(())
                })?;
                self.api("get_body", &json!({"body": p["name"]}))
            }
            "remove_body" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let b = self.body_index(&name)?;
                if b == self.cosmos.home {
                    return Err("cannot remove the home body".into());
                }
                self.edit_bodies(move |bodies| {
                    if bodies.iter().any(|x| x.parent.eq_ignore_ascii_case(&name)) {
                        return Err(format!("other bodies orbit {name}; remove them first"));
                    }
                    bodies.retain(|x| !x.name.eq_ignore_ascii_case(&name));
                    Ok(())
                })?;
                Ok(json!({"bodies": self.cosmos.bodies.len()}))
            }
            "set_terrain" => {
                let b = self.api_body(p)?;
                let name = self.cosmos.bodies[b].def.name.clone();
                let target = name.clone();
                let patch = p.clone();
                // (ground agent) a new seed is a new planet: the home body takes its seed from the
                // settings, and the old spawn site means nothing on the new surface
                let reseed = p.get("seed").and_then(|v| v.as_u64()).map(|s| s as u32);
                let on_it = self.frame_body == b;
                if let (Some(s), true) = (reseed, b == self.cosmos.home) {
                    self.settings.seed = s;
                }
                self.edit_bodies(move |bodies| {
                    let body = bodies.iter_mut().find(|x| x.name == target).ok_or("body not found")?;
                    if reseed.is_some() {
                        body.spawn = None;
                    }
                    if let Some(preset) = patch.get("preset").and_then(|v| v.as_str()) {
                        procgen::preset(preset, body.radius).ok_or(format!("unknown preset '{preset}' (try one of {:?})", procgen::PRESETS))?;
                        body.preset = preset.to_string();
                        body.terrain = None;
                        body.biome = None;
                    }
                    if let Some(t) = patch.get("terrain") {
                        body.terrain = if t.is_null() { None } else { Some(serde_json::from_value(t.clone()).map_err(|e| format!("terrain: {e}"))?) };
                    }
                    if let Some(t) = patch.get("biome") {
                        body.biome = if t.is_null() { None } else { Some(serde_json::from_value(t.clone()).map_err(|e| format!("biome: {e}"))?) };
                    }
                    if let Some(s) = patch.get("seed").and_then(|v| v.as_u64()) {
                        body.seed = s as u32;
                    }
                    if let Some(t) = patch.get("biomes") {
                        body.biomes = if t.is_null() {
                            None
                        } else {
                            let sel: crate::biomes::BiomeSel = serde_json::from_value(t.clone()).map_err(|_| "biomes: expected \"all\", a biome name, a list of names, or {name: weight, ...}".to_string())?;
                            sel.weights()?;
                            Some(sel)
                        };
                    }
                    // (ground agent) the planet's own climate rules: {tilt, temperature, contrast, wetness}, each optional
                    if let Some(t) = patch.get("climate") {
                        if t.is_null() {
                            body.climate = None;
                        } else {
                            let o = t.as_object().ok_or("climate: expected {tilt, temperature, contrast, wetness} (each optional) or null")?;
                            let mut r = body.climate.unwrap_or_default();
                            for (k, v) in o {
                                let x = v.as_f64().ok_or(format!("climate.{k}: expected a number"))?;
                                match k.as_str() {
                                    "tilt" | "axial_tilt" => {
                                        if !(0.0..=90.0).contains(&x) {
                                            return Err(format!("climate.tilt must be 0 to 90 degrees, got {x}"));
                                        }
                                        body.axial_tilt = x
                                    }
                                    "temperature" | "temp" => r.temperature = x as f32,
                                    "contrast" => r.contrast = x as f32,
                                    "wetness" | "wet" => r.wetness = x as f32,
                                    "showcase_km" | "showcase" => r.showcase_km = x as f32,
                                    _ => return Err(format!("climate: unknown field '{k}' (use tilt, temperature, contrast, wetness, showcase_km)")),
                                }
                            }
                            r.check()?;
                            body.climate = Some(r);
                        }
                    }
                    // (ground agent) dials for plant and stone size and density: a preset name, or {preset, knobs, species, biomes}
                    if let Some(t) = patch.get("flora") {
                        if t.is_null() {
                            body.flora = None;
                        } else {
                            let mut r = body.flora.clone().unwrap_or_default();
                            r.patch(t)?;
                            crate::biomes::Flora::build(&r)?;
                            body.flora = Some(r);
                        }
                    }
                    // (ground agent) terrain shape knobs: a preset name, or {preset, knobs, biomes}
                    if let Some(t) = patch.get("shape") {
                        if t.is_null() {
                            body.shape = None;
                        } else {
                            let mut r = body.shape.clone().unwrap_or_default();
                            r.patch(t)?;
                            crate::shape::Shape::build(&r, body.radius)?;
                            body.shape = Some(r);
                        }
                    }
                    // how a simulated planet was made; asking for it on another planet makes it a simulated one
                    if let Some(t) = patch.get("geology") {
                        if t.is_null() {
                            body.geology = None;
                        } else {
                            body.geology = Some(crate::geology::GeoRules::patched(body.geology.as_ref(), t)?);
                            if body.terrain.as_ref().is_some_and(|t| t.geology.is_none()) || body.terrain.is_none() && body.preset != "simulated" {
                                body.preset = "simulated".into();
                                body.terrain = None;
                                body.biome = None;
                            }
                        }
                    }
                    Ok(())
                })?;
                if reseed.is_some() && on_it {
                    self.spawn_player_default();
                }
                self.api("get_body", &json!({"body": name}))
            }
            "planet_report" => {
                let b = self.api_body(p)?;
                crate::planet_tools::planet_report(self, b, p)
            }
            "find_places" => {
                let b = self.api_body(p)?;
                crate::planet_tools::find_places(self, b, p)
            }
            "list_biomes" => Ok(json!({"biomes": crate::biomes::catalogue(), "flora": crate::biomes::flora_help(), "shape": crate::shape::shape_help(), "usage": "set_terrain {body, seed, biomes: {name: weight, ...} | \"all\" | \"name\"}; console: planet new <seed> forest:3 tundra:1 desert:1"})),
            "procgen_presets" => {
                let r = num("radius").map(|v| v as f64).unwrap_or(self.body().radius);
                let mut m = serde_json::Map::new();
                for name in procgen::PRESETS {
                    if let Some((t, b)) = procgen::preset(name, r) {
                        m.insert(name.to_string(), json!({"terrain": t, "biome": b}));
                    }
                }
                Ok(json!({"radius": r, "presets": m, "noise_kinds": ["fbm", "erosion", "ridged", "craters", "alpine", "crag"], "remaps": ["none", "smoothstep", "unit", "valley"], "ops": ["add", "mask", "blend", "river"], "max_layers": procgen::MAX_LAYERS}))
            }
            "sample_noise" => {
                let kind = p["noise"].as_str().unwrap_or("fbm");
                let (k, n) = procgen::wavelength_to_kn(num("wavelength").unwrap_or(100.0));
                let oct = p["octaves"].as_u64().unwrap_or(4).clamp(1, 12) as u32;
                let seed = p["seed"].as_u64().unwrap_or(1) as u32;
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let pts: Vec<[f64; 2]> = serde_json::from_value(p.get("points").cloned().ok_or("points [[x,z],...] required")?).map_err(|e| e.to_string())?;
                Ok(Value::Array(
                    pts.iter()
                        .map(|q| {
                            let dir = site.dir(q[0], q[1]);
                            let wp = WPos::from_d(dir * site.radius);
                            json!(match kind {
                                "erosion" => procgen::erosion3(wp, k, n, oct, seed, dir.as_vec3()),
                                "ridged" => procgen::ridged3(wp, k, n, oct, seed),
                                "craters" => procgen::craters3(wp, k, n, oct, seed),
                                _ => procgen::fbm3(wp, k, n, oct, seed),
                            })
                        })
                        .collect(),
                ))
            }
            "scatter" => {
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let count = p["count"].as_u64().unwrap_or(10).min(5000) as usize;
                let radius = num("radius").unwrap_or(100.0) as f64;
                let center = if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    universe::dir_from_latlon(lat as f64, lon as f64)
                } else {
                    let cur = if b == self.frame_body { self.player_local() } else { DVec3::ZERO };
                    site.dir(num("x").map(|v| v as f64).unwrap_or(cur.x), num("z").map(|v| v as f64).unwrap_or(cur.z))
                };
                let rule: ScatterRule = match p.get("rule") {
                    Some(r) => serde_json::from_value(r.clone()).map_err(|e| format!("rule: {e}"))?,
                    None => ScatterRule::default(),
                };
                let seed = p["seed"].as_u64().unwrap_or(1);
                let pts = procgen::scatter(&self.cosmos.bodies[b].data, &self.body_stamps[b], center, radius, count, &rule, seed);
                let dry = p["dry_run"].as_bool().unwrap_or(false) || p.get("mesh").is_none();
                let template: Entity = serde_json::from_value(p.get("entity").cloned().unwrap_or(json!({}))).map_err(|e| format!("entity: {e}"))?;
                let mesh = p["mesh"].as_str().unwrap_or("cube").to_string();
                let offset = num("height").unwrap_or(0.0);
                let body_name = self.body_name_for(b);
                let mut out = vec![];
                for q in &pts {
                    let l = site.to_local(q.dir * site.radius);
                    let mut item = json!({"x": l.x, "z": l.z, "height": q.height, "yaw": q.yaw_deg, "scale": q.scale});
                    if !dry {
                        let mut e = template.clone();
                        e.id = 0;
                        e.name = String::new();
                        e.mesh = mesh.clone();
                        e.body = body_name.clone();
                        e.position = [l.x as f32, offset, l.z as f32];
                        e.snap_to_ground = true;
                        e.rotation[0] += q.yaw_deg;
                        if rule.align == "normal" {
                            let (ex, up, ez) = site.axes_at(q.dir);
                            let n = q.normal.as_dvec3();
                            let (nx, ny, nz) = (n.dot(ex), n.dot(up), n.dot(ez));
                            // tilt about the local x and z axes; exact for a yaw of 0
                            e.rotation[1] += (nz.atan2(ny)).to_degrees() as f32;
                            e.rotation[2] += (-nx.atan2(ny)).to_degrees() as f32;
                        }
                        e.scale = [e.scale[0] * q.scale, e.scale[1] * q.scale, e.scale[2] * q.scale];
                        item["id"] = json!(self.spawn_entity(e));
                    }
                    out.push(item);
                }
                Ok(json!({"placed": out.len(), "requested": count, "spawned": !dry, "points": out}))
            }
            _ => Err(format!("unknown method '{method}'. Call 'describe' for the list.")),
        }
    }

    pub fn describe(&self) -> Value {
        json!({
            "engine": "Autbot Engine",
            "version": VERSION,
            "summary": "Agent-native open-world engine. The world is a procedural universe: star systems of spherical planets and moons you can walk around, fly over and orbit (no stored heightmaps; terrain comes from layered noise recipes). GPU-driven vegetation with 4 LODs, impostors and a far canopy layer, cube-sphere CDLOD terrain, cascaded shadows, physical sky, water, Rhai scripting.",
            "coordinates": "metres. Every body has a local 'site frame' at its spawn site: x east, z south, both measured along the surface, y = height above the body's datum radius (sea level is settings.water_level on the home planet). Entities, terrain edits and the camera use it, so a site behaves like a flat world with +Y up; far from the site the frame follows the curve of the planet. Yaw 0 looks towards -Z (north), 90 towards +X (east). Planet-aware variants take body + lat/lon (degrees) + alt (metres above the ground).",
            "tools": crate::tools::summary(),
            "tool_help": "Every tool checks its parameters and explains what is wrong. describe_tool {name} gives the full schema of one tool; describe_settings gives ranges and docs for every setting.",
            "console_commands": HELP,
            "settings": self.settings,
            "species": self.archetypes.iter().map(|a| a.species.name).collect::<Vec<_>>(),
            "primitives": ["cube", "sphere", "cylinder", "cone", "plane", "tree:<species>", "<path to .gltf/.glb>"],
            "flora": crate::biomes::flora_help(),
            "shape": crate::shape::shape_help(),
            "scripting": SCRIPT_DOC,
            "procgen": PROCGEN_DOC,
            "bodies": self.cosmos.bodies.iter().map(|b| json!({"name": b.def.name, "kind": b.def.kind, "radius": b.def.radius, "preset": b.def.preset})).collect::<Vec<_>>(),
            "state": self.state_json(),
        })
    }
}

pub struct FrameOwned {
    pub globals: Globals,
    pub main_vp: Mat4,
    pub cascade_vp: [Mat4; 4],
    pub cull_planes: [[Vec4; 6]; NUM_VIEWS],
    pub nodes: Vec<Node>,
    pub shadow_nodes: Vec<Node>,
    pub water_nodes: Vec<Node>,
    pub planets: Vec<u8>,
    pub biome_vary: Vec<u8>,
    pub shaped: bool,
    pub lean_terrain: bool,
    pub map: Option<crate::geomap::MapSrc>,
    pub tile_xf: Vec<TileXf>,
    pub tile_aux: Vec<[f32; 16]>,
    pub entities: Vec<EntityDraw>,
    pub entity_bounds: Vec<crate::ent_draw::EntBound>,
    pub entity_stats: crate::ent_draw::SelectStats,
    /// what to choose the entities by, until `select_entities` has
    pub select: Option<crate::ent_draw::Select>,
    pub movers: Vec<crate::movers::Mover>,
    pub particles: Vec<renderer::ParticleGpu>,
    pub lights: Vec<renderer::LightGpu>,
    pub lights_clustered: bool,
    /// the first of `lights` that are headers of rooms, and what they point at (roomlight.rs)
    pub rooms_lit: usize,
    pub room_data: Vec<renderer::LightGpu>,
    pub glyphs: Vec<Glyph>,
    pub minimap: Option<(u64, u32, std::sync::Arc<Vec<u32>>, [f32; 4])>,
    pub post: [f32; 4],
    pub grass_radius: f32,
    pub lod_d: [f32; 4],
    pub ground_d: f32,
    pub cull: crate::culling::CullFrame,
    pub shadow_node_counts: [u32; 4],
    pub shadow_node_first: [u32; 4],
    pub rebase: Option<(Mat4, Vec3)>,
    /// the render frame has new axes (also when there was none before, which leaves `rebase` empty)
    pub reanchored: bool,
}

impl FrameOwned {
    /// Of all entities, those to draw: big enough on screen, the largest first within the budget (src/ent_draw.rs).
    /// Gives the milliseconds it took.
    pub fn select_entities(&mut self) -> f32 {
        let Some(by) = self.select.take() else { return 0.0 };
        let t = crate::perf::Stopwatch::new();
        let e = crate::ent_draw::select(std::mem::take(&mut self.entities), &by);
        (self.entities, self.entity_bounds, self.entity_stats) = (e.ents, e.bounds, e.stats);
        t.ms()
    }

    pub fn as_frame(&self) -> FrameData<'_> {
        FrameData {
            globals: self.globals,
            main_vp: self.main_vp,
            cascade_vp: self.cascade_vp,
            cull_planes: self.cull_planes,
            nodes: &self.nodes,
            shadow_nodes: &self.shadow_nodes,
            water_nodes: &self.water_nodes,
            planets: &self.planets,
            biome_vary: &self.biome_vary,
            shaped: self.shaped,
            lean_terrain: self.lean_terrain,
            map: self.map.as_ref(),
            tile_xf: &self.tile_xf,
            tile_aux: &self.tile_aux,
            entities: &self.entities,
            entity_bounds: &self.entity_bounds,
            entity_stats: self.entity_stats,
            movers: &self.movers,
            particles: &self.particles,
            lights: &self.lights,
            lights_clustered: self.lights_clustered,
            rooms_lit: self.rooms_lit,
            room_data: &self.room_data,
            glyphs: &self.glyphs,
            minimap: self.minimap.as_ref().map(|(v, n, px, view)| (*v, *n, px.as_slice(), *view)),
            post: self.post,
            grass_radius: self.grass_radius,
            lod_d: self.lod_d,
            ground_d: self.ground_d,
            cull: self.cull,
            shadow_node_counts: self.shadow_node_counts,
            shadow_node_first: self.shadow_node_first,
            rebase: self.rebase,
            reanchored: self.reanchored,
        }
    }
}

pub fn build_world(settings: &Settings) -> (Vec<Archetype>, Forest) {
    let archs = treegen::build_archetypes();
    for a in &archs {
        log::info!("{}: LOD tris {:?}", a.species.name, a.lods.iter().map(|m| m.triangles()).collect::<Vec<_>>());
    }
    let forest = Forest::new(settings.tree_distance, settings.ground_distance, settings.planet_radius as f64, &archs);
    (archs, forest)
}

pub const HELP: &str = "\
movement   WASD move, Shift run, Space jump (fly: up), Ctrl/C down, mouse look, wheel = fly speed
toggles    F fly, N noclip, F1 Autbot Studio (editor), H controls, Esc menu, F2 screenshot, F3 hud, F5 quicksave, F9 quickload, F11 fullscreen, ` or T console
studio [on|off|play|state]     open or close Autbot Studio, the visual editor (also F1)
fly | noclip | walk            change movement mode (admin); flying speeds up with height, all the way to orbit
speed <m/s> | speed walk|run|jump <v>
tp <x> <z> [y]                 teleport in local site coordinates (x east, z south, y above the datum)
tp ll <lat> <lon> [alt]        teleport to latitude/longitude in degrees, alt metres above the ground
goto <body> [lat lon [alt]]    travel to a planet or moon (its spawn site by default)
city <name> | cities          on Earth: go to one of ten major cities and build it there (the last one is cleared)
orbit [alt]                    free-fall in a circular orbit alt metres up (default a quarter radius)
bodies                         list the bodies of the star system
up [metres] | pos | look <yaw> <pitch> | respawn
time <hours> | timescale <x> | daylength <minutes>   set the clock / its speed / real minutes per day (0 = real time)
physics realistic|arcade       gravity, drag and day length presets
weather clear|fair|cloudy|overcast|drizzle|rain|storm|fog   sky, rain, fog and wind together
season spring|summer|autumn|winter|auto|<number>   leaves, leaf fall and grass by season (0 spring .. 3 winter; auto follows the orbit)
style photoreal|toon|lowpoly|pixel|sketch|painterly   how the world is drawn
view first|iso|top|side [metres]   camera rig: own eyes, 2.5D from above, straight down, side-scroller
preset low|medium|high|ultra|extreme   quality presets
set <key> <value> | get <key> | settings     e.g. set tree_distance 5000, set planet_radius 600000
seed <n>                       new world
planet flora [preset] [tree_scale:2 savanna.tree_density:0.3 fern:3 ...] | planet flora off   size and density of plants (presets: earth jurassic carboniferous ice_age miniature overgrown)
planet simulate [seed] [ocean:0.62 plates:14 uplift:1 age:1 rain:1 warmth:0 contrast:1 lakes:1] | planet report | planet find <harbour|river_mouth|confluence|waterfall|pass|peak|lake|valley|plain|island>   a planet made by plates, rain and rivers (docs/PLANETS.md); what is on it; fly to a place
planet shape [preset] [relief:0.5 ruggedness:1 mountain_height:1 valley_depth:1 flatness:1 cliffiness:1 max_slope:0 valley_width:1 taiga.ruggedness:2 ...] | planet shape off   how drastic or level the terrain is (presets: default gentle flat dramatic plateau playable)
planet new <seed> [biome[:weight] ...] [tilt:23 temp:1 wet:1 showcase:2.5] [flora:jurassic] [shape:gentle] | planet climate [tilt:.. temp:.. contrast:.. wet:.. showcase:..] | planet biomes   new planet with a biome mix, e.g. planet new 42 forest:3 tundra:1 desert:1 (showcase:2.5 = every biome in equal 2.5 km patches); its climate rules
spawn <mesh> [x y z] | delete <id> | entities
world | world on | world off    world streaming: live and stored entities, cells, memory, radius
flatten [r] [h] | raise [r] [h] | clear [r] | undo_terrain   terrain edits at your feet
undo [n] | redo [n] | history [n]   take back or redo changes to the world (Ctrl+Z / Ctrl+Y), list the journal
census [r]                     count vegetation around you
script <rhai code>             evaluate a script
save <file.json> | load <file.json>   write or read a scene file
quicksave | quickload          F5 / F9: the quicksave slot
savegame [slot] [note] | loadgame [slot] | saves | autosave [minutes|off]   save slots in saves/ (loadgame alone loads the newest)
volume [0-1] | mute | sound <chop|thud|creak|crash|splash|tone|footstep|file.wav> [surface] [shoe] | audio   sound
music [state|off] [intensity] | mix [bus volume|mute|solo] | shoe <barefoot|sneaker|boot|heel|dress_shoe>   music, the mix, the player's shoes
bindings | bind <action> <key:..|mouse:..|pad:..> ... | unbind <action> | resetbinds [action] | sensitivity <x> | invert   controls, e.g. bind jump key:space pad:south
prompts auto|keyboard|xbox|playstation|nintendo | pads | padtest   button prompt style, connected gamepads, print every gamepad button and stick
minimap [on|off|in|out|zoom <m>|rotate|round|style <name>]   the minimap (M toggles it)
destroy [static|light|survival|sandbox|warfare|arcade]  what can break (shows the profile without a name)
explode [kg] [metres]  set off that much TNT where you look; smash  break what you look at
swing                         swing the axe at the tree in front (left mouse button); a lying tree is cut into logs
fell                          fell the tree in front of you at once, away from you
map [area|world|system|galaxy] [style] [size_m]   save a map image (styles: modern dark satellite topo scroll blueprint hologram pixel minimal sketch)
npc spawn [n] [profile] | npc wander [r] | npc follow | npc goto <place | x z> | npc stop   quick NPC tests
screenshot [path.png] | admin on|off | hud | cls | quit
controls | menu | pause | resume | version   overlays and pausing";

pub const SCRIPT_DOC: &str = "\
Rhai scripts. Entity scripts: define fn init() and/or fn update(dt); the constant ID is the entity id.
Functions: get_pos(id)->[x,y,z], set_pos(id,x,y,z), move_by(id,dx,dy,dz), get_rot(id), set_rot(id,yaw,pitch,roll),
set_scale(id,x,y,z), set_color(id,r,g,b), player_pos(), distance_to_player(id), terrain_height(x,z), time(), rand(),
spawn(mesh,x,y,z)->id (also spawn_entity(...)), despawn(id), exists(id), find(name)->id, tagged(tag)->[ids], has_tag(id,tag), add_tag(id,tag),
get_data(id,key), set_data(id,key,value), get_scale(id), set_emissive(id,strength), log(text), print(value),
cmd(console_command), emit(name,data) (raises a script_event that agents read with poll_events).
Physics: get_mass(id) kg, get_weight(id) newtons where it is, set_dynamic(id,true) makes it fall, bounce, float or sink,
set_material(id,\"wood\"), get_velocity(id), set_velocity(id,x,y,z), apply_impulse(id,x,y,z) (newton seconds), gravity_at(y) m/s^2,
air_density(y) kg/m^3. Clock and sky: time_of_day() hours, day(), sun_elevation() degrees, player_in_water(), player_underwater().\nSound: play_sound(name), play_sound_at(name,x,y,z) (chop thud creak crash splash tone footstep or a .wav path).\nLights: light_on(id,bool), set_light(id,brightness,range), set_light_color(id,r,g,b).\nParticles: particles(preset,x,y,z), particles_on(preset,id), stop_particles(emitter).\nCutscenes: play_cutscene(name), cutscene_playing() -> bool.\nAnimation: play_anim(id,clip), play_anim_once(id,clip), ragdoll(id,mode) (full|powered|off; -1 the player), interact(actor,target) (doors, seats, vehicles, pickups; -1 the player), stop_anim(id), set_anim_speed(id,speed), get_anim(id); graphs: set_anim_param(id,name,value), anim_trigger(id,name), get_anim_param(id,name), anim_state(id), anim_events(id), anim_root_motion(id).\nGameplay (missions, money, items, police; changes run after the scripts): game(op, #{...}) runs any gameplay tool, game_var(name), set_game_var(name,value), game_flag(name), money(), add_money(n), wanted_level(), item_count(item), give_item(item,n), take_item(item,n), report_crime(crime), mission_start(id), mission_state(id), mission_choose(index), player_level(), player_health().\nGame UI: ui_text(id,text), ui_bar(id,label,value,max), ui_remove(id), ui_toast(text,seconds), ui_notify(title,text,icon) (a notice at the left edge), ui_prompt(id,action,text) (a button prompt; any UI text may hold {action} tokens that draw the key or pad button).\nInput: action_down(name) -> bool, action_value(name) -> 0..1 (built-in actions such as \"jump\" or \"primary\", and game actions added with define_action), action_label(name) -> \"E\" / \"A\" / \"Cross\" for the device in use, input_device() -> keyboard|xbox|playstation|nintendo, rumble(strength,seconds) (shakes the gamepad).
Limits: 2,000,000 operations per call, 262,144 entities, 200 log lines per frame. lint_script checks a script without running it.
Procgen: noise(x,z,wavelength,octaves,seed)->-1..1 (world-anchored fBm), slope_deg(x,z), forest_density(x,z), biome(x,z),
is_water(x,z), scatter(mesh,count,x,z,radius,seed)->[ids] (on dry ground, random yaw; use the scatter API method for rules).
NPCs: npc_goto(id,x,z), npc_goto_place(id,name) (a place, building, \"Inn/kitchen\" or \"player\"), npc_wander(id,radius),
npc_follow(id,target_id,distance) (-1 = the player), npc_patrol(id,[[x,z],...] or [names]), npc_stop(id), npc_state(id)->state,
find_path(x0,z0,x1,z1)->[[x,y,z],...] (a walker's route through roads, doors and terrain; [] if there is no way).
Destruction: hit_entity(id,joules) (breaks objects and building parts), explode(x,y,z,kg), damage_tree(x,z,joules) (into the cut of the nearest tree; it falls when the cut is through), fell_tree(x,z,yaw),
clear_trees(x,z,radius) (leaves stumps), destruction_profile()->name. Events tree_damaged, tree_felled, tree_landed, tree_limbed.
Positions are in the local site frame of the body the player is on (x east, z south, y above the datum).
Example (bobbing, spinning cube): fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], terrain_height(p[0],p[2]) + 1.5 + sin(time()*2.0)*0.3, p[2]); let r = get_rot(ID); set_rot(ID, r[0] + dt*90.0, 0.0, 0.0); }";

pub const PROCGEN_DOC: &str = "\
Terrain is a recipe: a base height plus up to 12 layers evaluated in order, identically on the CPU and GPU.
recipe = {base, sea_level? (omit for a dry body), layers: [layer...]}
layer = {name, noise: fbm|erosion|ridged|craters, wavelength (m), octaves, seed, amplitude (m), bias,
         remap: none|smoothstep|unit|valley, lo, hi, power, mask: <earlier layer name>, mask_bias, mask_scale,
         op: add|mask|blend|river, target, blend_lo, blend_hi}
  add:   height += amplitude * (value + bias) * mask
  mask:  contributes no height; later layers use it through `mask` (factor = mask_bias + mask_scale * value)
  blend: height = mix(height, sea_level + target, value * mask), faded in between sea_level+blend_lo and +blend_hi (valleys, shelves; blend_hi below blend_lo fades it out upwards instead: basins filled)
  river: rivers with water along the zero lines of the noise; lo = half width of the water (m), hi = half width of the
         valley, target = level against the broad land (m), bias = depth (m). See docs/PROCGEN.md
  remap smoothstep(lo,hi) and valley (1 - smoothstep(lo,hi,|v|)) shape the raw noise; power sharpens it.
shape = \"gentle\" | {preset?, relief, ruggedness, mountain_height, valley_depth, valley_width, flatness, cliffiness, max_slope (degrees, 0 = off),
         biomes: {<climate biome>: {knobs}}}: how drastic or level the land is, without touching the recipe. Every knob is 1 by default.
         Presets: default, gentle, flat, dramatic, plateau, playable. set_terrain {body, shape}; get_body shows shape_in_effect and walkability.
biome = {vegetation, forest_wavelength, forest_lo, forest_hi, treeline:[lo,hi], conifer_wavelength, conifer_line:[lo,hi],
         snow_line:[lo,hi], polar (m of extra 'height' at the poles), tint_a, tint_b (ground colours of barren bodies)}
Scatter rule = {min_height, max_height, max_slope_deg, min_forest, max_forest, spacing, allow_water,
         noise_wavelength, noise_threshold (clumping), scale:[min,max], align: up|normal, random_yaw}
Everything is deterministic: same seed and recipe, same world. Workflow: procgen_presets -> edit JSON -> set_terrain or define_body
-> screenshot from orbit (alt) and on the ground; query_terrain / scatter dry_run to pick sites.";

// What each rock does to a grey rock texture's colour (the same numbers as in terrain.wgsl; a test checks it).
const ROCK_GRANITE: Vec3 = Vec3::new(1.20, 1.12, 1.12);
const ROCK_LIME: Vec3 = Vec3::new(1.42, 1.37, 1.22);
const ROCK_SAND_BUFF: Vec3 = Vec3::new(1.42, 1.02, 0.62);
const ROCK_SAND_RED: Vec3 = Vec3::new(1.12, 0.68, 0.47);
const ROCK_BASALT: Vec3 = Vec3::new(0.17, 0.18, 0.21);
/// how much of the rock's lightness or darkness a loose stone keeps (its hue it keeps in full)
const STONE_TONE: f32 = 0.6;

/// The climate a vegetation tile's plants are drawn by (TileAux in veg.wgsl): dryness at the tile's centre
/// and its slope across the tile, and the colour loose stones take from the country they lie in
/// (as an offset from white, so an unset slot changes nothing).
pub(crate) fn tile_climate(body: &BodyData, stamps: &Stamps, geo: &crate::forest::TileGeo) -> [f32; 16] {
    const STEP: f64 = 60.0;
    let at = |x: f64, z: f64| {
        let dir = (geo.origin + geo.frame * DVec3::new(x, 0.0, z)).normalize();
        let (p, up) = (WPos::from_d(dir * body.radius), dir.as_vec3());
        body.biome_at(p, up, body.height(p, up, stamps), 0.0)
    };
    // the rock of the region (rock_kind, rock_tint and the red of sandstone as in terrain.wgsl): loose stones and
    // boulders are pieces of it. They are weathered and lichened, so they take its hue and most of its tone.
    let p0 = WPos::from_d(geo.origin.normalize() * body.radius);
    let w = body.rock_at(p0, geo.origin.normalize().as_vec3());
    let here = at(0.0, 0.0);
    // (under rain and plants red stone weathers to buff and grey, as in terrain.wgsl; it keeps its red in the dry)
    let mesa = body.mesa_at(p0, geo.origin.normalize().as_vec3());
    // (a wall's own dry air counts at its foot too: grey blocks lay in the meadow under a red wall they had fallen from)
    let round = [at(STEP, 0.0), at(-STEP, 0.0), at(0.0, STEP), at(0.0, -STEP)];
    let arid = round.iter().flatten().fold(here.as_ref().map_or(1.0, |c| c.arid), |m, c| m.max(c.arid));
    let dry = procgen::smoothstep(0.25, 0.65, arid).max(mesa);
    let red = procgen::smoothstep(-0.30, 0.30, procgen::vnoise3(p0, 1, 12, body.seed ^ 0x55).x).max(0.6 * mesa) * (0.15 + 0.85 * dry);
    let rk = ROCK_GRANITE * w[0] + ROCK_LIME * w[1] + ROCK_SAND_BUFF.lerp(ROCK_SAND_RED, red) * w[2] + ROCK_BASALT * w[3];
    let lum = rk.dot(Vec3::new(0.3, 0.6, 0.1)).max(0.05);
    let rk = rk.lerp(Vec3::new(1.04, 1.0, 0.93) * lum, 0.45 * w[2] * (1.0 - dry));
    let rk = rk / lum * (1.0 + (lum - 1.0) * STONE_TONE);
    // (the weights of the four rocks, two to a float in 8-bit steps: veg.wgsl rock_pick gives each loose stone the
    // shape of one of them)
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round();
    let (wa, wb) = (q(w[0]) + 256.0 * q(w[1]), q(w[2]) + 256.0 * q(w[3]));
    // (the place's temperature for its winter snow, as terrain.wgsl works it out per pixel: at the ground under the
    // origin and 200 m up, so a plant at any height in the tile gets its own, colder up the mountain; in the tile's
    // local frame, where +Y is up and the origin may sit off the datum sphere (loose slots))
    let up0 = geo.origin.normalize();
    let snow = match body.climate.as_ref() {
        Some(cl) => {
            let (p, up) = (WPos::from_d(up0 * body.radius), up0.as_vec3());
            let h0 = body.height(p, up, stamps);
            let (c0, c1) = (cl.point(body, p, up, h0), cl.point(body, p, up, h0 + 200.0));
            let dt = (c1.temp - c0.temp) / 200.0;
            let y0 = (body.radius + h0 as f64 - geo.origin.length()) as f32;
            [c0.temp - dt * y0, dt, 1.0 + c0.moist, up0.y as f32]
        }
        // (no climate: the plants take the camera's snow)
        None => [0.0; 4],
    };
    // (the water in the tile, as high as it comes: no shed leaf lies below it; y 0 marks none)
    let wat = if geo.water.is_finite() { [geo.water as f32, 1.0] } else { [0.0, 0.0] };
    let Some(c) = here else { let t = rk - Vec3::ONE; return [0.0, 0.0, 0.0, wa, t.x, t.y, t.z, wb, snow[0], snow[1], snow[2], snow[3], wat[0], wat[1], 0.0, 0.0] };
    let ax = round[0].as_ref().map_or(c.arid, |b| b.arid);
    let az = round[2].as_ref().map_or(c.arid, |b| b.arid);
    let k = procgen::smoothstep(0.3, 0.7, c.arid);
    let hue = c.rock_tint.lerp(c.bare / c.bare.max_element().max(0.05) * 1.25, 0.5);
    // (the stone texture is a cool grey: warmed past the plain hue, or it turns mustard)
    let t = (hue * Vec3::new(0.92, 0.72, 0.78) - Vec3::ONE) * k * 0.8;
    // (and the biome's own tint of its rock, as the ground has it: pale boulders lay on black lava)
    let t = (Vec3::ONE + t) * rk * Vec3::ONE.lerp(c.rock_tint, 1.0 - k) - Vec3::ONE;
    [c.arid, (ax - c.arid) / STEP as f32, (az - c.arid) / STEP as f32, wa, t.x, t.y, t.z, wb, snow[0], snow[1], snow[2], snow[3], wat[0], wat[1], 0.0, 0.0]
}

#[cfg(test)]
mod rock_tests {
    use super::*;

    #[test]
    fn moonlight_follows_the_moon() {
        use crate::universe::{Sky, SkyBody};
        let body = |kind, dir: DVec3, phase, in_shadow, angular_diameter| SkyBody { name: "b".into(), kind, dir: dir.normalize(), distance: 1.0e6, angular_diameter, phase, in_shadow };
        let light = |b: SkyBody| Engine::moonlight(&Sky { sun_dir: -DVec3::Y, sun_distance: 1.0e11, eclipse: 0.0, eclipsed_by: None, bodies: vec![b] }, DVec3::Y);
        let high = DVec3::new(0.5, 1.0, 0.0);
        let full = light(body(BodyKind::Moon, high, 1.0, 0.0, 0.5));
        assert!((full.1 - 1.0).abs() < 1e-3 && full.0.dot(high.normalize()) > 0.999, "{full:?}");
        let half = light(body(BodyKind::Moon, high, 0.5, 0.0, 0.5)).1;
        assert!(half < 0.6 && half > STARLIGHT);
        // nothing but starlight, from overhead: a new moon, one below the horizon, an eclipsed one, a planet that is a
        // point of light, a star
        for b in [
            body(BodyKind::Moon, high, 0.01, 0.0, 0.5),
            body(BodyKind::Moon, DVec3::new(1.0, -0.3, 0.0), 1.0, 0.0, 0.5),
            body(BodyKind::Moon, high, 1.0, 1.0, 0.5),
            body(BodyKind::Planet, high, 1.0, 0.0, 0.001),
            body(BodyKind::Star, high, 1.0, 0.0, 0.5),
        ] {
            assert_eq!(light(b), (DVec3::Y, STARLIGHT));
        }
    }

    /// Prints where each kind of mountain is on the default planet, in site coordinates, with cameras:
    /// No cirque lake near home is perched: at every detail the water stands at most a little over the ground at its
    /// middle (a lake judged on coarse octaves alone was drawn as a column of water over a valley the finer layers cut).
    #[test]
    fn tarns_not_perched() {
        let s = Settings::default();
        let (cosmos, sites) = build_cosmos(Universe::default_system(s.seed, s.planet_radius as f64), &s).unwrap();
        let b = cosmos.home;
        let d = &cosmos.bodies[b].data;
        if !d.tarns_on() {
            return;
        }
        let cell = (1u32 << procgen::TARN_N) as f64;
        let mut cells = std::collections::HashSet::new();
        // (a square 500 km across round home, every kilometre: the cells the sphere passes through there)
        for i in 0..=500 {
            for j in 0..=500 {
                let q = sites[b].dir((i as f64 - 250.0) * 1000.0, (j as f64 - 250.0) * 1000.0) * d.radius;
                cells.insert(glam::IVec3::new((q.x / cell).floor() as i32, (q.y / cell).floor() as i32, (q.z / cell).floor() as i32));
            }
        }
        let mut n = 0;
        for c in cells {
            let Some(t) = procgen::tarn_cell(c, d.seed, d.radius as f32) else { continue };
            let Some(level) = d.tarn_level(&t) else { continue };
            n += 1;
            // (the water at each detail the shaders read it at, over the ground at full detail)
            let ground = d.height_layers_river(t.c, t.up, u32::MAX).0.h;
            for cap in [3u32, 4, 5, 6, 8, u32::MAX] {
                let wl = d.height_layers_river(t.c, t.up, cap).1.wl;
                // (only the lake's own water: the sea or a river may stand there too)
                if (wl - level).abs() > 0.5 {
                    continue;
                }
                assert!(wl - ground <= 6.0 + 0.2 * t.r0 + procgen::TARN_PERCH + 2.0, "tarn at site {:?} cap {cap}: level {level}, water {wl} over ground {ground}", sites[b].to_local(t.c.to_d()));
            }
        }
        println!("tarns checked: {n}");
        assert!(n > 0);
    }

    /// A shaded height map of a square of the default planet, to judge the shape of ranges without rendering:
    /// `MAP=x,z,size_m,pixels,out.png cargo test --release dump_height_map -- --ignored`
    #[test]
    #[ignore]
    fn dump_height_map() {
        let Ok(spec) = std::env::var("MAP") else { return };
        let f: Vec<&str> = spec.split(',').collect();
        let (cx, cz, size, n): (f64, f64, f64, usize) = (f[0].parse().unwrap(), f[1].parse().unwrap(), f[2].parse().unwrap(), f[3].parse().unwrap());
        let s = Settings::default();
        let (cosmos, sites) = build_cosmos(Universe::default_system(s.seed, s.planet_radius as f64), &s).unwrap();
        let b = cosmos.home;
        let d = &cosmos.bodies[b].data;
        let step = size / n as f64;
        let hs: Vec<f32> = (0..n * n).map(|i| d.height_dir(sites[b].dir(cx + ((i % n) as f64 - n as f64 * 0.5) * step, cz + ((i / n) as f64 - n as f64 * 0.5) * step), crate::procgen::Stamps::none())).collect();
        let mut img = image::RgbImage::new(n as u32, n as u32);
        let mut top = 0.0f32;
        for z in 0..n { for x in 0..n {
            let h = hs[z * n + x];
            top = top.max(h);
            let (hx, hz) = (hs[z * n + (x + 1).min(n - 1)] - hs[z * n + x.saturating_sub(1)], hs[(z + 1).min(n - 1) * n + x] - hs[z.saturating_sub(1) * n + x]);
            let nrm = glam::Vec3::new(-hx, 2.0 * step as f32, -hz).normalize();
            let sh = (0.25 + 0.75 * nrm.dot(glam::Vec3::new(-0.6, 0.6, -0.5).normalize()).max(0.0)).min(1.0);
            let rel = h - d.sea_level;
            let c = if rel < 0.0 { [40.0, 70.0, 140.0] } else if rel > 1250.0 { [245.0, 245.0, 250.0] } else if rel > 800.0 { [150.0, 140.0, 130.0] } else { [70.0 + rel * 0.12, 130.0 + rel * 0.03, 60.0 + rel * 0.06] };
            img.put_pixel(x as u32, z as u32, image::Rgb([(c[0] * sh) as u8, (c[1] * sh) as u8, (c[2] * sh) as u8]));
        } }
        if let Ok(t) = std::env::var("TRANSECT") {
            let t: Vec<f64> = t.split(',').map(|v| v.parse().unwrap()).collect();
            for i in 0..=40 {
                let (x, z) = (t[0] + (t[2] - t[0]) * i as f64 / 40.0, t[1] + (t[3] - t[1]) * i as f64 / 40.0);
                let dir = sites[b].dir(x, z);
                let mut r = [0.0f32; procgen::MAX_LAYERS];
                d.height_layers_reg(WPos::from_d(dir * d.radius), dir.as_vec3(), u32::MAX, Some(&mut r));
                println!("x {x:.0} z {z:.0} h {:.0} rugged {:.3} regs {:?}", d.height_dir(dir, crate::procgen::Stamps::none()), procgen::rugged_region(WPos::from_d(dir * d.radius), d.seed), r.iter().take(d.layers.len()).map(|v| (v * 100.0).round() / 100.0).collect::<Vec<_>>());
            }
        }
        img.save(f[4]).unwrap();
        println!("highest {top:.0}");
    }

    /// `cargo test --release find_mountain_sites -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn find_mountain_sites() {
        let s = Settings::default();
        let (cosmos, sites) = build_cosmos(Universe::default_system(s.seed, s.planet_radius as f64), &s).unwrap();
        let b = cosmos.home;
        let d = &cosmos.bodies[b].data;
        let li = |name: &str| ["continents", "continental", "highlands", "mountain_mask", "mountains", "hills", "mid", "detail", "rivers", "alpine", "crags"].iter().position(|n| *n == name).unwrap();
        let regs = |x: f64, z: f64| {
            let dir = sites[b].dir(x, z);
            let mut r = [0.0f32; procgen::MAX_LAYERS];
            d.height_layers_reg(WPos::from_d(dir * d.radius), dir.as_vec3(), u32::MAX, Some(&mut r));
            (r, d.height_dir(dir, crate::procgen::Stamps::none()))
        };
        let (r0, h0) = regs(34726.0, -13853.0);
        println!("layers {}; spawn: h {h0:.0} mountain_mask {:.2} alpine_mask {:.2} crags {:.2}", d.layers.len(), r0[li("mountain_mask")], r0[li("alpine")], r0[li("crags")]);
        // (the site's origin: the vertical slice scene and the benchmarks are there)
        let mut live = [0; 3];
        for iz in -10..10 { for ix in -10..10 { let (r, _) = regs(ix as f64 * 300.0, iz as f64 * 300.0); if r[li("mountain_mask")] > 0.45 { live[0] += 1; } if r[li("alpine")] > 0.0 { live[1] += 1; } if r[li("crags")] > 0.0 { live[2] += 1; } } }
        let (r1, h1) = regs(28.0, -24.0);
        println!("origin: h {h1:.0} mountain_mask {:.2} alpine {:.2} crags {:.2}; within 3 km, of 400: mountain {} alpine {} crag {}", r1[li("mountain_mask")], r1[li("alpine")], r1[li("crags")], live[0], live[1], live[2]);
        let mut near_crag = 0;
        for iz in -8..8 { for ix in -8..8 { if regs(34726.0 + ix as f64 * 100.0, -13853.0 + iz as f64 * 100.0).0[li("crags")] > 0.0 { near_crag += 1; } } }
        println!("crag points within 800 m of the spawn: {near_crag} of 256");
        let mut best: std::collections::BTreeMap<&str, Vec<(f32, f64, f64, f32)>> = Default::default();
        let mut share: std::collections::BTreeMap<&str, u32> = Default::default();
        for iz in -200..200 {
            for ix in -200..200 {
                let (x, z) = (ix as f64 * 400.0, iz as f64 * 400.0);
                let (r, h) = regs(x, z);
                if h < d.sea_level { continue; }
                *share.entry("land").or_default() += 1;
                let (mm, am, cr) = (r[li("mountain_mask")], r[li("alpine")], r[li("crags")]);
                if am > 0.0 { *share.entry("alpine").or_default() += 1; }
                if mm > 0.5 && am <= 0.0 { *share.entry("rounded").or_default() += 1; }
                if cr > 0.0 { *share.entry("crag").or_default() += 1; }
                if am > 0.5 { best.entry("alpine").or_default().push((h, x, z, am)); }
                if mm > 0.8 && am <= 0.0 { best.entry("rounded").or_default().push((h, x, z, mm)); }
                if cr > 0.5 && procgen::crag_region(procgen::rugged_region(WPos::from_d(sites[b].dir(x, z) * d.radius), d.seed)) > 0.9 && r[li("rivers")] <= 0.0 && h > d.sea_level + 20.0 && r[li("mountain_mask")] < 0.3 { best.entry("crag").or_default().push((h, x, z, cr)); }
            }
        }
        println!("points of the 160 km square: {share:?}");
        for (k, v) in best.iter_mut() {
            v.sort_by(|a, b| ((a.1 - 34726.0).powi(2) + (a.2 + 13853.0).powi(2)).total_cmp(&((b.1 - 34726.0).powi(2) + (b.2 + 13853.0).powi(2))));
            println!("{k}: {} points; nearest to the spawn, and the highest:", v.len());
            for p in v.iter().take(6) { println!("   x {:.0} z {:.0} h {:.0} ({:.2})", p.1, p.2, p.0, p.3); }
            v.sort_by(|a, b| b.0.total_cmp(&a.0));
            for p in v.iter().take(4) { println!("   high: x {:.0} z {:.0} h {:.0} ({:.2})", p.1, p.2, p.0, p.3); }
        }
    }

    /// Prints steep ground of each rock type near the spawn site, in site coordinates (for screenshots):
    /// `cargo test --release find_rock_sites -- --ignored --nocapture`
    /// Loose stones take the tint the terrain gives its bedrock: the numbers must stay the same.
    #[test]
    fn stone_tints_match_the_terrain_shader() {
        let wgsl = include_str!("../shaders/terrain.wgsl");
        for (n, c) in [("ROCK_GRANITE", ROCK_GRANITE), ("ROCK_LIME", ROCK_LIME), ("ROCK_SAND_BUFF", ROCK_SAND_BUFF), ("ROCK_SAND_RED", ROCK_SAND_RED), ("ROCK_BASALT", ROCK_BASALT)] {
            let s = format!("const {n}: vec3f = vec3f({:.2}, {:.2}, {:.2});", c.x, c.y, c.z);
            assert!(wgsl.contains(&s), "terrain.wgsl no longer has {s}");
        }
        assert!(wgsl.contains("smoothstep(-0.30, 0.30, vnoise3(dp, 1, 12u, body_seed(b) ^ 0x55u).x)"));
    }

    /// The loose stones that take the habit of their rock (veg.wgsl rock_shape) are named there by number, and the
    /// rock weights ride in the tile record two to a float.
    #[test]
    fn stones_take_their_rock() {
        use crate::treegen::{ARCH_BOULDER, ARCH_DRYBOULDER, ARCH_DRYSTONE, ARCH_ROCK};
        let wgsl = include_str!("../shaders/veg.wgsl");
        let s = format!("(ai == {ARCH_ROCK}u || ai == {ARCH_BOULDER}u || ai == {ARCH_DRYSTONE}u || ai == {ARCH_DRYBOULDER}u)");
        assert!(wgsl.contains(&s), "veg.wgsl no longer has {s}");
        // (stone_rk in veg.wgsl repeats the rock colours and tone)
        let v = |c: Vec3| format!("vec3f({:.2}, {:.2}, {:.2})", c.x, c.y, c.z);
        let sand = (ROCK_SAND_BUFF + ROCK_SAND_RED) * 0.5;
        let s = format!("{} * w.x + {} * w.y + {} * w.z + {} * w.w", v(ROCK_GRANITE), v(ROCK_LIME), v(sand), v(ROCK_BASALT));
        assert!(wgsl.contains(&s), "veg.wgsl stone_rk is not {s}");
        assert!(wgsl.contains(&format!("(lum - 1.0) * {STONE_TONE:.1})")), "veg.wgsl stone_rk tone");
        let s = Settings::default();
        let (cosmos, sites) = build_cosmos(Universe::default_system(s.seed, s.planet_radius as f64), &s).unwrap();
        let b = cosmos.home;
        let d = &cosmos.bodies[b].data;
        for (x, z) in [(0.0, 0.0), (40_000.0, -25_000.0), (-60_000.0, 70_000.0)] {
            let dir = sites[b].dir(x, z);
            let geo = crate::forest::TileGeo { origin: dir * d.radius, frame: glam::DMat3::IDENTITY, water: f64::NAN };
            let c = tile_climate(d, crate::procgen::Stamps::none(), &geo);
            let w = d.rock_at(WPos::from_d(dir * d.radius), dir.as_vec3());
            // (the place's temperature for the plants' snow: a record, and colder up the mountain)
            assert!(c[12..] == [0.0; 4] && (d.climate.is_none() && c[8..12] == [0.0; 4] || c[10] >= 1.0 && c[9] < 0.0 && (c[11] - dir.y as f32).abs() < 1e-4), "{c:?}");
            let back = [c[3] % 256.0, (c[3] / 256.0).floor(), c[7] % 256.0, (c[7] / 256.0).floor()];
            for k in 0..4 {
                assert!((back[k] / 255.0 - w[k]).abs() < 0.003, "{k}: {back:?} {w:?}");
            }
        }
    }

    #[test]
    #[ignore]
    fn find_rock_sites() {
        let s = Settings::default();
        let (cosmos, sites) = build_cosmos(Universe::default_system(s.seed, s.planet_radius as f64), &s).unwrap();
        let b = cosmos.home;
        let d = &cosmos.bodies[b].data;
        let mut best: std::collections::HashMap<&str, Vec<(f32, f64, f64, f32, String)>> = Default::default();
        let mut share: std::collections::HashMap<&str, u32> = Default::default();
        for iz in -160..160 {
            for ix in -160..160 {
                let (x, z) = (ix as f64 * 500.0, iz as f64 * 500.0);
                let dir = sites[b].dir(x, z);
                let (h, wl) = d.height_water_dir(dir, crate::procgen::Stamps::none());
                let rock = d.rock_name(WPos::from_d(dir * d.radius), dir.as_vec3());
                *share.entry(rock).or_default() += 1;
                if d.has_water && h < wl + 2.0 { continue; }
                let n = d.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                let deg = n.dot(dir.as_vec3()).clamp(-1.0, 1.0).acos().to_degrees();
                let top = d.rock_kind(WPos::from_d(dir * d.radius)).iter().fold(0.0f32, |a, w| a.max(*w));
                if deg > 33.0 && top > 0.45 && top < 0.60 {
                    best.entry("border").or_default().push((deg, x, z, h, format!("between rocks, top weight {top:.2}")));
                }
                if deg > 33.0 && top > 0.97 {
                    // a camera 90 m out from the face, looking back at it
                    let (e, s) = (n.dot(sites[b].east.as_vec3()) as f64, n.dot(sites[b].south.as_vec3()) as f64);
                    let l = (e * e + s * s).sqrt().max(1e-6);
                    let cam = format!("--cam {:.0},{:.0},30,{:.0},0", x + e / l * 150.0, z + s / l * 150.0, (-e).atan2(s).to_degrees());
                    best.entry(rock).or_default().push((deg, x, z, h, cam));
                }
            }
        }
        println!("share of the 160 km square: {share:?}");
        for (k, v) in best.iter_mut() {
            v.sort_by(|a, b| (a.1 * a.1 + a.2 * a.2).total_cmp(&(b.1 * b.1 + b.2 * b.2)));
            println!("{k}: {} steep points; nearest:", v.len());
            for p in v.iter().filter(|p| p.0 > 42.0).take(8) { println!("   x {:.0} z {:.0} h {:.0} slope {:.0}   {}", p.1, p.2, p.3, p.0, p.4); }
        }
    }
}

#[cfg(test)]
mod scene_entity_tests {
    use super::*;

    #[test]
    fn a_scene_is_a_world_or_a_part_of_one() {
        for whole in [json!({"universe": {}}), json!({"universe": {}, "build": []}), json!({"entities": [], "terrain_edits": []})] {
            assert!(Engine::replaces_world(&whole), "{whole}");
        }
        for part in [json!({}), json!({"scripts": []}), json!({"entities": []}), json!({"terrain_edits": []}), json!({"settings": {}, "build": []})] {
            assert!(!Engine::replaces_world(&part), "{part}");
        }
    }

    #[test]
    fn one_bad_entity_does_not_cost_the_scene() {
        let good = serde_json::to_value(Entity { id: 5, name: "ok".into(), ..Default::default() }).unwrap();
        let mut bad = good.clone();
        bad["position"] = json!([null, 0, 0]);
        let mut list = vec![json!("nonsense"), good.clone(), bad.clone()];
        list.extend(std::iter::repeat_n(bad, 20));
        let (v, w) = read_entities(&json!(list)).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(w.len(), 6, "five details and a count: {w:?}");
        assert!(read_entities(&json!({"a": 1})).is_err());
    }

    #[test]
    fn ids_are_unique_and_leave_room() {
        let e = |id: u32, parent: u32| Entity { id, parent, ..Default::default() };
        let mut v = vec![e(7, 0), e(0, 7), e(7, 0), e(u32::MAX, 0), e(3, u32::MAX)];
        assert_eq!(settle_ids(&mut v), 3);
        let ids: HashSet<u32> = v.iter().map(|x| x.id).collect();
        assert_eq!(ids.len(), 5);
        assert!(ids.iter().all(|id| *id > 0 && *id < 100));
        assert_eq!(v[4].parent, v[3].id, "the child follows its parent's new id");
        assert_eq!((v[0].id, v[4].id), (7, 3), "good ids stay");
    }
}
