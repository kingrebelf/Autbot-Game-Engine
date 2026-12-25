//! Rhai scripting. Agents write gameplay as plain-text scripts attached to
//! entities (`fn update(dt)` runs every frame, `ID` is the entity id) or as
//! named global scripts. Scripts talk to the world through the functions below.

use crate::procgen::{self, BodyData, Stamps};
use crate::scene::Entity;
use crate::universe::Site;
use std::sync::Arc;
use rhai::{Array, Dynamic, Engine as Rhai, Scope, AST};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ScriptCtx {
    pub entities: Vec<Entity>,
    pub player_pos: [f32; 3],
    pub time: f64,
    /// the body the player is on: surface data, local site frame, terrain edits
    pub world: Option<(Arc<BodyData>, Site, Arc<Stamps>)>,
    /// true while the player is on the home planet (entities spawned there need no body name)
    pub home_body: bool,
    pub commands: Vec<String>,
    pub logs: Vec<String>,
    pub next_id: u32,
    pub despawned: Vec<u32>,
    pub rng: u64,
    /// Events raised with `emit(name, data)`, drained by the engine each frame.
    pub emitted: Vec<(String, serde_json::Value)>,
    /// The physical world of the body the player is on, refreshed every frame.
    pub phys: ScriptPhys,
    /// NPC requests from scripts (npc_goto, npc_wander...), carried out after the scripts run.
    pub nav_requests: Vec<(String, serde_json::Value)>,
    /// Each NPC's state (idle, planning, moving, waiting, arrived, failed), refreshed every frame.
    pub nav_status: HashMap<u32, &'static str>,
    /// Roads, buildings and places on the body the player is on (for find_path).
    pub nav_world: Option<Arc<crate::nav::NavWorld>>,
    /// Destruction requests from scripts (damage_tree, fell_tree, clear_trees), carried out after the scripts run.
    pub destroy_requests: Vec<(String, serde_json::Value)>,
    /// The active destruction profile.
    pub destroy_profile: String,
    /// Input actions held this frame and how far (sticks), from the input map.
    pub actions: std::collections::BTreeMap<String, f32>,
    /// The style of button prompts in use (keyboard, xbox, playstation, nintendo) and each action's prompt.
    pub input_device: String,
    pub action_labels: std::collections::BTreeMap<String, String>,
    /// Sounds scripts asked for: name and an optional site-frame position.
    pub sound_requests: Vec<(String, Option<[f64; 3]>)>,
    /// Game UI requests from scripts: (show|update|remove|toast, id, fields).
    pub ui_requests: Vec<(String, String, serde_json::Value)>,
    /// Particle requests from scripts: (preset, site position, entity to follow, emitter to stop).
    pub particle_requests: Vec<(String, [f64; 3], Option<u32>, Option<u32>)>,
    /// Rag doll requests from scripts: (entity id or -1 for the player, mode).
    pub ragdoll_requests: Vec<(i64, String)>,
    /// Interaction requests from scripts: (actor id or -1 for the player, target entity, point id or "").
    pub interact_requests: Vec<(i64, i64, String)>,
    /// Each animation graph's state, events and root motion of the last frame (see animgraph).
    pub anim_out: HashMap<u32, crate::animgraph::AnimView>,
    /// The gameplay state scripts may read (vars, money, wanted, items, missions), refreshed every frame.
    pub game: serde_json::Value,
    /// Gameplay operations scripts asked for: (op, params), carried out after the scripts run.
    pub game_requests: Vec<(String, serde_json::Value)>,
    /// A cutscene holds the camera (set by cinematic::tick).
    pub cutscene_playing: bool,
    /// Where each entity was last found in `entities` (a hint, checked on use).
    hints: RefCell<HashMap<u32, usize>>,
}

#[derive(Default, Clone, Copy)]
pub struct ScriptPhys {
    /// G * mass of the body, times the gravity_scale setting
    pub gm: f64,
    pub radius: f64,
    /// air density at the datum, kg/m^3
    pub air: f64,
    pub time_of_day: f64,
    pub day: f64,
    /// degrees above the horizon at the player
    pub sun_elevation: f64,
    pub player_in_water: bool,
    pub player_underwater: bool,
}

impl ScriptPhys {
    pub fn gravity(&self, y: f64) -> f64 {
        if self.radius <= 0.0 { 0.0 } else { self.gm / (self.radius + y).max(self.radius * 0.5).powi(2) }
    }
}

/// The world holds at most this many entities: scripts, `spawn_entity` and the architect stop there (a runaway
/// `spawn` in `update` would otherwise grow without bound). It is a memory limit, not a drawing one: the renderer
/// draws what is big enough on screen, within `entity_budget` (src/ent_draw.rs). An entity is about half a
/// kilobyte on the CPU, so this is some 130 MB.
pub const MAX_SCRIPT_ENTITIES: usize = 262_144;
/// Log lines a script may queue per frame before the rest are dropped.
const MAX_LOGS_PER_FRAME: usize = 200;
/// Requests of one kind (NPC orders, tree cuts) scripts may queue per frame.
const MAX_REQUESTS: usize = 4096;
/// Console commands scripts may queue per frame.
const MAX_COMMANDS: usize = 256;
/// How deep arrays and maps convert to JSON.
const MAX_DATA_DEPTH: u32 = 64;
/// How long one call into a script may run: every frame, and once (init, run_script).
const UPDATE_MS: u64 = if cfg!(debug_assertions) { 5_000 } else { 250 };
const ONCE_MS: u64 = 10_000;

/// Every function scripts can call: (name, argument count, signature shown to agents).
/// `lint` and the tests read this list, so add new functions here too.
pub const API_FUNCS: &[(&str, usize, &str)] = &[
    ("get_pos", 1, "get_pos(id) -> [x,y,z]"),
    ("set_pos", 4, "set_pos(id, x, y, z)"),
    ("move_by", 4, "move_by(id, dx, dy, dz)"),
    ("get_rot", 1, "get_rot(id) -> [yaw,pitch,roll]"),
    ("set_rot", 4, "set_rot(id, yaw, pitch, roll)"),
    ("get_scale", 1, "get_scale(id) -> [x,y,z]"),
    ("set_scale", 4, "set_scale(id, x, y, z)"),
    ("set_color", 4, "set_color(id, r, g, b)"),
    ("set_emissive", 2, "set_emissive(id, strength)"),
    ("light_on", 2, "light_on(id, bool): switch an entity's light on or off (on gives it a lamp if it has none)"),
    ("set_light", 3, "set_light(id, brightness, range): 1 = noon sun at 1 m; range in metres"),
    ("set_light_color", 4, "set_light_color(id, r, g, b): 0..1 each"),
    ("particles", 4, "particles(preset, x, y, z): start a particle effect (smoke, fire, campfire, sparks, dust, steam, splash, explosion, magic, fireflies, leaves, snow, waterfall_mist, blood)"),
    ("particles_on", 2, "particles_on(preset, id): a particle effect that follows an entity"),
    ("stop_particles", 1, "stop_particles(emitter_id): stop an emitter (ids from the spawn_particles tool or list_particles)"),
    ("ragdoll", 2, "ragdoll(id, mode): \"full\" (limp, gets up when still), \"powered\" (follows the animation, staggers when pushed) or \"off\" (get up); id -1 is the player"),
    ("interact", 2, "interact(actor, target): an actor (entity id, -1 the player) uses a door, seat, vehicle, pickup or person (entity id; walks there first)"),
    ("play_anim", 2, "play_anim(id, clip): loop a clip of the entity's glTF model (blends from the last one)"),
    ("play_anim_once", 2, "play_anim_once(id, clip): play a clip once and hold its last pose"),
    ("stop_anim", 1, "stop_anim(id): back to the rest pose"),
    ("set_anim_speed", 2, "set_anim_speed(id, speed): 1 as authored, negative backwards"),
    ("get_anim", 1, "get_anim(id) -> the clip playing, or \"\""),
    ("set_anim_param", 3, "set_anim_param(id, name, value): set a parameter of the entity's animation graph (number or bool)"),
    ("anim_trigger", 2, "anim_trigger(id, name): fire a trigger parameter (used up by the transition it fires)"),
    ("get_anim_param", 2, "get_anim_param(id, name) -> the parameter's value, or () when it was never set"),
    ("anim_state", 1, "anim_state(id) -> the graph's current state (\"locomotion\", \"air/fall\" when nested), or \"\""),
    ("anim_events", 1, "anim_events(id) -> names of the animation events of the last frame, e.g. [\"foot_l\"]"),
    ("anim_root_motion", 1, "anim_root_motion(id) -> [dx, dy, dz, yaw_deg]: the graph's root motion of the last frame"),
    ("play_cutscene", 1, "play_cutscene(name): play a cutscene (cinematics/<name>.json); it takes the camera until it ends"),
    ("cutscene_playing", 0, "cutscene_playing() -> bool: a cutscene holds the camera"),
    ("player_pos", 0, "player_pos() -> [x,y,z]"),
    ("distance_to_player", 1, "distance_to_player(id) -> metres, or -1 if the entity is gone"),
    ("terrain_height", 2, "terrain_height(x, z) -> metres"),
    ("time", 0, "time() -> seconds since start"),
    ("rand", 0, "rand() -> 0..1"),
    ("log", 1, "log(text)"),
    ("cmd", 1, "cmd(console_command)"),
    ("emit", 2, "emit(name, data) raises a script_event for poll_events"),
    ("spawn", 4, "spawn(mesh, x, y, z) -> id, or -1 at the entity limit"),
    ("spawn_entity", 4, "spawn_entity(mesh, x, y, z) -> id (same as spawn)"),
    ("despawn", 1, "despawn(id)"),
    ("exists", 1, "exists(id) -> bool"),
    ("find", 1, "find(name) -> id, or -1"),
    ("tagged", 1, "tagged(tag) -> [ids]"),
    ("has_tag", 2, "has_tag(id, tag) -> bool"),
    ("add_tag", 2, "add_tag(id, tag)"),
    ("get_data", 2, "get_data(id, key)"),
    ("set_data", 3, "set_data(id, key, value)"),
    ("get_mass", 1, "get_mass(id) -> kg (density of the material times the volume of the shape, unless set)"),
    ("get_weight", 1, "get_weight(id) -> newtons: mass times gravity where the entity is"),
    ("get_velocity", 1, "get_velocity(id) -> [x,y,z] m/s"),
    ("set_velocity", 4, "set_velocity(id, x, y, z) for a dynamic entity"),
    ("apply_impulse", 4, "apply_impulse(id, x, y, z) in newton seconds: velocity changes by impulse / mass"),
    ("set_dynamic", 2, "set_dynamic(id, true/false): simulate the entity as a rigid body"),
    ("set_material", 2, "set_material(id, name), for example \"wood\"; false if there is no such material"),
    ("gravity_at", 1, "gravity_at(y) -> m/s^2 at height y above the datum"),
    ("air_density", 1, "air_density(y) -> kg/m^3 at height y"),
    ("time_of_day", 0, "time_of_day() -> hours, 0..24, at the home site"),
    ("day", 0, "day() -> whole days since the start of the clock"),
    ("sun_elevation", 0, "sun_elevation() -> degrees above the horizon at the player (negative at night)"),
    ("player_in_water", 0, "player_in_water() -> bool"),
    ("player_underwater", 0, "player_underwater() -> bool: the camera is below the surface"),
    ("play_sound", 1, "play_sound(name): a sound at the player (chop, thud, splash, creak, crash, tone, footstep, or a .wav path)"),
    ("ui_text", 2, "ui_text(id, text): show or change a line of text on screen (place and style it with the ui_show tool)"),
    ("ui_bar", 4, "ui_bar(id, label, value, max): show or change a bar such as health or stamina"),
    ("ui_remove", 1, "ui_remove(id): take a widget off the screen"),
    ("ui_toast", 2, "ui_toast(text, seconds): a short message that fades"),
    ("ui_notify", 3, "ui_notify(title, text, icon): a notice in the feed at the left edge; icon is a picture name such as \"bag\", \"chat\" or \"star\""),
    ("rumble", 2, "rumble(strength, seconds): shake the player's gamepad, strength 0..1 (nothing happens without one)"),
    ("ui_prompt", 3, "ui_prompt(id, action, text): a button prompt at the bottom of the screen, e.g. ui_prompt(\"door\", \"interact\", \"Open\") shows [E] Open, or [Square] Open on a PlayStation pad"),
    ("game", 2, "game(op, #{...}): run a gameplay operation (shop_buy, wanted_set, combat_fire, activity_start... any gameplay tool) after the scripts ran"),
    ("game_var", 1, "game_var(name) -> a world-state variable shared with missions (() if unset)"),
    ("set_game_var", 2, "set_game_var(name, value): set a world-state variable (missions and conditions see it)"),
    ("game_flag", 1, "game_flag(name) -> true when the variable is set (not false, 0 or empty)"),
    ("money", 0, "money() -> the player's money"),
    ("add_money", 1, "add_money(amount): give (or with a negative amount take) money"),
    ("wanted_level", 0, "wanted_level() -> 0..5 stars"),
    ("item_count", 1, "item_count(item) -> how many the player carries"),
    ("give_item", 2, "give_item(item, count)"),
    ("take_item", 2, "take_item(item, count)"),
    ("report_crime", 1, "report_crime(crime): the player committed a crime here (witnesses may call the police)"),
    ("mission_start", 1, "mission_start(id): start a mission"),
    ("mission_state", 1, "mission_state(id) -> available, locked, active, done or failed"),
    ("mission_choose", 1, "mission_choose(index): pick a dialogue choice in the mission waiting for one"),
    ("player_level", 0, "player_level() -> the player's level"),
    ("player_health", 0, "player_health() -> the player's health"),
    ("action_label", 1, "action_label(name) -> the key or button for an action on the device in use: \"E\", \"A\", \"Cross\"..."),
    ("input_device", 0, "input_device() -> \"keyboard\", \"xbox\", \"playstation\" or \"nintendo\": what the player is using (button prompts follow it)"),
    ("play_sound_at", 4, "play_sound_at(name, x, y, z): a sound at a place; it is panned and fades with distance"),
    ("action_down", 1, "action_down(name) -> bool: an input action (\"jump\", or one added with define_action) is held"),
    ("action_value", 1, "action_value(name) -> 0..1: how far an action is held (gamepad sticks give fractions)"),
    ("npc_goto", 3, "npc_goto(id, x, z): walk there along a planned path"),
    ("npc_goto_place", 2, "npc_goto_place(id, name): walk to a named place, building or room (\"tavern\", \"Inn/kitchen\") or \"player\""),
    ("npc_wander", 2, "npc_wander(id, radius): wander around where it stands"),
    ("npc_follow", 3, "npc_follow(id, target_id, distance): follow an entity (-1 = the player)"),
    ("npc_patrol", 2, "npc_patrol(id, [[x,z], ...] or [\"place\", ...]): walk between points in a loop"),
    ("npc_stop", 1, "npc_stop(id)"),
    ("npc_state", 1, "npc_state(id) -> \"idle\", \"planning\", \"moving\", \"waiting\", \"arrived\", \"failed\" or \"\" (not an NPC)"),
    ("find_path", 4, "find_path(x0, z0, x1, z1) -> [[x,y,z], ...] for a walker, or [] if there is no way"),
    ("damage_tree", 3, "damage_tree(x, z, joules): put energy into the cut of the nearest standing tree (within 4 m); it falls when the cut is through"),
    ("fell_tree", 3, "fell_tree(x, z, yaw): fell the nearest standing tree towards yaw degrees (0 north, 90 east)"),
    ("clear_trees", 3, "clear_trees(x, z, radius): remove every standing tree in the circle, leaving stumps"),
    ("hit_entity", 2, "hit_entity(id, joules): strike an entity; it breaks when it has taken enough (glass, crates, fences, lamp posts, parts of buildings)"),
    ("explode", 4, "explode(x, y, z, kg): set off kg kilograms of TNT there (0.2 is a hand grenade)"),
    ("destruction_profile", 0, "destruction_profile() -> \"static\", \"light\", \"survival\", \"sandbox\", \"warfare\" or \"arcade\""),
];

/// Are these numbers usable? A setter called with a NaN or an infinity (a division by zero, say) does nothing:
/// the entity stays as it was.
fn finite(v: [f64; 3]) -> bool {
    v.iter().all(|x| (*x as f32).is_finite())
}

impl ScriptCtx {
    /// An entity by its id.
    pub fn entity(&self, id: u32) -> Option<&Entity> {
        self.find(id as i64).map(|i| &self.entities[i])
    }

    /// Index of an entity. Scripts ask for the same few again and again, so the last place is remembered; entities
    /// removed before it shift it back a little, which is looked at next.
    pub fn find(&self, id: i64) -> Option<usize> {
        let id = u32::try_from(id).ok()?;
        let mut hints = self.hints.borrow_mut();
        if let Some(&h) = hints.get(&id) {
            let hi = (h + 1).min(self.entities.len());
            if let Some(k) = self.entities[h.saturating_sub(32).min(hi)..hi].iter().rposition(|e| e.id == id) {
                let i = h.saturating_sub(32).min(hi) + k;
                if i != h {
                    hints.insert(id, i);
                }
                return Some(i);
            }
        }
        // (the newest are at the end, and they are the ones not asked for yet)
        let i = self.entities.iter().rposition(|e| e.id == id)?;
        if hints.len() > self.entities.len() * 2 + 1024 {
            hints.clear();
        }
        hints.insert(id, i);
        Some(i)
    }

    /// Queue a request for after the scripts, unless a runaway script has filled the queue.
    fn ask(list: &mut Vec<(String, serde_json::Value)>, logs: &mut Vec<String>, op: &str, p: serde_json::Value) {
        if list.len() < MAX_REQUESTS {
            list.push((op.to_string(), p));
        } else if logs.len() < MAX_LOGS_PER_FRAME {
            logs.push(format!("{op}: more than {MAX_REQUESTS} requests in one frame, dropped"));
        }
    }
}

pub struct Scripts {
    pub rhai: Rhai,
    pub ctx: Rc<RefCell<ScriptCtx>>,
    cache: HashMap<String, (String, Option<AST>)>,
    pub globals: Vec<(String, String)>,
    errors: HashMap<String, String>,
    /// when the call in progress must end
    deadline: Rc<Cell<Option<Instant>>>,
}

fn arr3(v: [f32; 3]) -> Array {
    vec![Dynamic::from_float(v[0] as f64), Dynamic::from_float(v[1] as f64), Dynamic::from_float(v[2] as f64)]
}

fn json_to_dyn(v: &serde_json::Value) -> Dynamic {
    match v {
        serde_json::Value::Bool(b) => Dynamic::from_bool(*b),
        serde_json::Value::Number(n) => n.as_i64().map(Dynamic::from_int).unwrap_or_else(|| Dynamic::from_float(n.as_f64().unwrap_or(0.0))),
        serde_json::Value::String(s) => Dynamic::from(s.clone()),
        serde_json::Value::Array(a) => Dynamic::from_array(a.iter().map(json_to_dyn).collect()),
        _ => Dynamic::UNIT,
    }
}

/// Like dyn_to_json but keeps object maps (for gameplay operations).
fn dyn_to_json_deep(d: &Dynamic) -> serde_json::Value {
    to_json(d, true, 0)
}

fn dyn_to_json(d: &Dynamic) -> serde_json::Value {
    to_json(d, false, 0)
}

fn to_json(d: &Dynamic, maps: bool, depth: u32) -> serde_json::Value {
    if depth > MAX_DATA_DEPTH {
        return serde_json::Value::Null;
    }
    if maps && let Some(m) = d.read_lock::<rhai::Map>() {
        return serde_json::Value::Object(m.iter().map(|(k, v)| (k.to_string(), to_json(v, maps, depth + 1))).collect());
    }
    if let Some(a) = d.read_lock::<Array>() {
        return serde_json::Value::Array(a.iter().map(|v| to_json(v, maps, depth + 1)).collect());
    }
    if let Ok(b) = d.as_bool() {
        return b.into();
    }
    if let Ok(i) = d.as_int() {
        return i.into();
    }
    if let Ok(f) = d.as_float() {
        return f.into();
    }
    if d.is_string() {
        return d.clone().into_string().unwrap_or_default().into();
    }
    serde_json::Value::Null
}

impl Scripts {
    pub fn new() -> Self {
        let ctx = Rc::new(RefCell::new(ScriptCtx { rng: 0x1234_5678, ..Default::default() }));
        let mut r = Rhai::new();
        // limits: a bad script must not hang the frame or eat all memory
        r.set_max_operations(2_000_000);
        r.set_max_call_levels(64);
        r.set_max_expr_depths(128, 64);
        r.set_max_string_size(1 << 20);
        r.set_max_array_size(100_000);
        r.set_max_map_size(100_000);
        // (operations are not time: a loop over find_path or scatter is short to count and long to run)
        let deadline: Rc<Cell<Option<Instant>>> = Default::default();
        let dl = deadline.clone();
        r.on_progress(move |ops| (ops % 32 == 0 && dl.get().is_some_and(|t| Instant::now() > t)).then(|| Dynamic::from("the script ran too long in one frame and was stopped")));

        let c = ctx.clone();
        r.register_fn("get_pos", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].position)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_pos", move |id: i64, x: f64, y: f64, z: f64| {
            if !finite([x, y, z]) {
                return;
            }
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].position = [x as f32, y as f32, z as f32];
                c.entities[i].sanitize_transform();
            }
        });
        let c = ctx.clone();
        r.register_fn("move_by", move |id: i64, x: f64, y: f64, z: f64| {
            if !finite([x, y, z]) {
                return;
            }
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let p = &mut c.entities[i].position;
                p[0] += x as f32;
                p[1] += y as f32;
                p[2] += z as f32;
                c.entities[i].sanitize_transform();
            }
        });
        let c = ctx.clone();
        r.register_fn("get_rot", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].rotation)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_rot", move |id: i64, yaw: f64, pitch: f64, roll: f64| {
            if !finite([yaw, pitch, roll]) {
                return;
            }
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].rotation = [yaw as f32, pitch as f32, roll as f32];
                c.entities[i].sanitize_transform();
            }
        });
        let c = ctx.clone();
        r.register_fn("set_scale", move |id: i64, x: f64, y: f64, z: f64| {
            if !finite([x, y, z]) {
                return;
            }
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].scale = [x as f32, y as f32, z as f32];
                c.entities[i].sanitize_transform();
            }
        });
        let c = ctx.clone();
        r.register_fn("set_color", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].color = [x as f32, y as f32, z as f32];
                c.entities[i].sanitize_transform();
            }
        });
        let c = ctx.clone();
        r.register_fn("player_pos", move || -> Array { arr3(c.borrow().player_pos) });
        let c = ctx.clone();
        r.register_fn("distance_to_player", move |id: i64| -> f64 {
            let c = c.borrow();
            c.find(id)
                .map(|i| {
                    let p = c.entities[i].position;
                    let q = c.player_pos;
                    (((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)) as f64).sqrt()
                })
                .unwrap_or(-1.0)
        });
        let c = ctx.clone();
        r.register_fn("terrain_height", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => body.height_dir(site.dir(x, z), stamps) as f64,
                None => 0.0,
            }
        });
        // ---- procedural generation helpers (site-local x, z on the body the player is on)
        let c = ctx.clone();
        r.register_fn("noise", move |x: f64, z: f64, wavelength: f64, octaves: i64, seed: i64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((_, site, _)) => {
                    let (k, n) = procgen::wavelength_to_kn(wavelength as f32);
                    procgen::fbm3(procgen::WPos::from_d(site.dir(x, z) * site.radius), k, n, octaves.clamp(1, 12) as u32, seed as u32) as f64
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("slope_deg", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    (body.normal_dir(dir, stamps, 1.0).dot(dir.as_vec3()).clamp(-1.0, 1.0).acos() as f64).to_degrees()
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("forest_density", move |x: f64, z: f64| -> f64 {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, stamps);
                    body.forest_density(procgen::WPos::from_d(dir * body.radius), up, h, 1.0 - body.normal_dir(dir, stamps, 1.0).dot(up)) as f64
                }
                None => 0.0,
            }
        });
        let c = ctx.clone();
        r.register_fn("biome", move |x: f64, z: f64| -> String {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let dir = site.dir(x, z);
                    let up = dir.as_vec3();
                    let h = body.height_dir(dir, stamps);
                    body.biome_name(procgen::WPos::from_d(dir * body.radius), up, h, 1.0 - body.normal_dir(dir, stamps, 1.0).dot(up)).to_string()
                }
                None => String::new(),
            }
        });
        let c = ctx.clone();
        r.register_fn("is_water", move |x: f64, z: f64| -> bool {
            let c = c.borrow();
            match &c.world {
                Some((body, site, stamps)) => {
                    let (h, wl) = body.height_water_dir(site.dir(x, z), stamps);
                    body.has_water && h < wl
                }
                None => false,
            }
        });
        let c = ctx.clone();
        r.register_fn("scatter", move |mesh: &str, count: i64, x: f64, z: f64, radius: f64, seed: i64| -> Array {
            let mut c = c.borrow_mut();
            let Some((body, site, stamps)) = c.world.clone() else { return Array::new() };
            let pts = procgen::scatter(&body, &stamps, site.dir(x, z), radius, count.clamp(0, 2000) as usize, &procgen::ScatterRule::default(), seed as u64);
            let home = c.home_body;
            let mut ids = Array::new();
            for q in pts {
                if c.entities.len() >= MAX_SCRIPT_ENTITIES {
                    if c.logs.len() < MAX_LOGS_PER_FRAME {
                        c.logs.push(format!("scatter: entity limit ({MAX_SCRIPT_ENTITIES}) reached"));
                    }
                    break;
                }
                let l = site.to_local(q.dir * site.radius);
                c.next_id += 1;
                let id = c.next_id;
                c.entities.push(Entity {
                    id,
                    name: format!("{mesh}_{id}"),
                    mesh: mesh.to_string(),
                    position: [l.x as f32, 0.0, l.z as f32],
                    rotation: [q.yaw_deg, 0.0, 0.0],
                    snap_to_ground: true,
                    body: if home { String::new() } else { body.name.clone() },
                    ..Default::default()
                });
                ids.push(Dynamic::from_int(id as i64));
            }
            ids
        });
        let c = ctx.clone();
        r.register_fn("time", move || -> f64 { c.borrow().time });
        let c = ctx.clone();
        r.register_fn("rand", move || -> f64 {
            let mut c = c.borrow_mut();
            c.rng ^= c.rng << 13;
            c.rng ^= c.rng >> 7;
            c.rng ^= c.rng << 17;
            (c.rng >> 11) as f64 / (1u64 << 53) as f64
        });
        let c = ctx.clone();
        r.register_fn("log", move |s: &str| {
            let mut c = c.borrow_mut();
            if c.logs.len() < MAX_LOGS_PER_FRAME {
                c.logs.push(s.chars().take(2000).collect());
            } else if c.logs.len() == MAX_LOGS_PER_FRAME {
                c.logs.push("(more log lines this frame were dropped)".to_string());
            }
        });
        // anything printable can be logged, not only strings
        let c = ctx.clone();
        r.on_print(move |s| {
            let mut c = c.borrow_mut();
            if c.logs.len() < MAX_LOGS_PER_FRAME {
                c.logs.push(s.chars().take(2000).collect());
            }
        });
        // ---- NPCs and navigation
        let c = ctx.clone();
        r.register_fn("npc_goto", move |id: i64, x: f64, z: f64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "goto": [x, z]})); }
        });
        let c = ctx.clone();
        r.register_fn("npc_goto_place", move |id: i64, name: &str| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "goto": name})); }
        });
        let c = ctx.clone();
        r.register_fn("npc_wander", move |id: i64, radius: f64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "wander": radius})); }
        });
        let c = ctx.clone();
        r.register_fn("npc_follow", move |id: i64, target: i64, distance: f64| {
            let t = if target < 0 { serde_json::json!("player") } else { serde_json::json!(target) };
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "follow": t, "distance": distance})); }
        });
        let c = ctx.clone();
        r.register_fn("npc_patrol", move |id: i64, pts: Array| {
            let pts: Vec<serde_json::Value> = pts.iter().map(dyn_to_json).collect();
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "patrol": pts})); }
        });
        let c = ctx.clone();
        r.register_fn("damage_tree", move |x: f64, z: f64, j: f64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.destroy_requests, &mut c.logs, "damage", serde_json::json!({"x": x, "z": z, "energy": j.max(0.0)})); }
        });
        let c = ctx.clone();
        r.register_fn("fell_tree", move |x: f64, z: f64, yaw: f64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.destroy_requests, &mut c.logs, "fell", serde_json::json!({"x": x, "z": z, "direction": yaw.rem_euclid(360.0)})); }
        });
        let c = ctx.clone();
        r.register_fn("clear_trees", move |x: f64, z: f64, radius: f64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.destroy_requests, &mut c.logs, "clear", serde_json::json!({"x": x, "z": z, "radius": radius.clamp(0.5, 2000.0)})); }
        });
        let c = ctx.clone();
        r.register_fn("hit_entity", move |id: i64, j: f64| {
            c.borrow_mut().destroy_requests.push(("hit".into(), serde_json::json!({"id": id.max(0), "energy": j.max(0.0)})));
        });
        let c = ctx.clone();
        r.register_fn("explode", move |x: f64, y: f64, z: f64, kg: f64| {
            c.borrow_mut().destroy_requests.push(("explode".into(), serde_json::json!({"position": [x, y, z], "energy_kg_tnt": kg.clamp(0.0001, 1.0e6)})));
        });
        let c = ctx.clone();
        r.register_fn("destruction_profile", move || -> String { c.borrow().destroy_profile.clone() });
        let c = ctx.clone();
        r.register_fn("npc_stop", move |id: i64| {
            { let mut c = c.borrow_mut(); let c = &mut *c; ScriptCtx::ask(&mut c.nav_requests, &mut c.logs, "behave", serde_json::json!({"id": id, "stop": true})); }
        });
        let c = ctx.clone();
        r.register_fn("npc_state", move |id: i64| -> String { c.borrow().nav_status.get(&(id as u32)).copied().unwrap_or_default().to_string() });
        let c = ctx.clone();
        r.register_fn("find_path", move |x0: f64, z0: f64, x1: f64, z1: f64| -> Array {
            let c = c.borrow();
            let Some((body, site, stamps)) = c.world.clone() else { return Array::new() };
            let probe = crate::nav::BodyProbe { data: body, stamps, site };
            let empty = crate::nav::NavWorld::default();
            let w = c.nav_world.as_deref().unwrap_or(&empty);
            let pr = crate::nav::Profile::default();
            let pl = crate::nav::Planner { ground: &probe, world: w, profile: &pr, cell: None };
            let from = crate::nav::plan::locate(w, [x0 as f32, z0 as f32], None);
            let to = crate::nav::plan::locate(w, [x1 as f32, z1 as f32], None);
            match pl.plan(&from, &to) {
                Ok(r) => r.waypoints.iter().map(|p| Dynamic::from_array(arr3([p.x, p.y, p.z]))).collect(),
                Err(_) => Array::new(),
            }
        });
        let c = ctx.clone();
        r.register_fn("emit", move |name: &str, data: Dynamic| {
            let mut c = c.borrow_mut();
            if c.emitted.len() < MAX_LOGS_PER_FRAME {
                c.emitted.push((name.to_string(), dyn_to_json(&data)));
            }
        });
        let c = ctx.clone();
        r.register_fn("get_scale", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].scale)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_emissive", move |id: i64, v: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].emissive = if v.is_finite() { v.clamp(0.0, 1000.0) as f32 } else { 0.0 };
            }
        });
        // ---- lights
        let c = ctx.clone();
        r.register_fn("light_on", move |id: i64, on: bool| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                match c.entities[i].light.as_mut() {
                    Some(l) => l.on = on,
                    None if on => c.entities[i].light = Some(Default::default()),
                    None => {}
                }
            }
        });
        let c = ctx.clone();
        r.register_fn("set_light", move |id: i64, brightness: f64, range: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let l = c.entities[i].light.get_or_insert_with(Default::default);
                if brightness.is_finite() {
                    l.brightness = brightness.clamp(0.0, 10_000.0) as f32;
                }
                if range.is_finite() {
                    l.range = range.clamp(0.1, 1000.0) as f32;
                }
            }
        });
        let c = ctx.clone();
        r.register_fn("set_light_color", move |id: i64, r: f64, g: f64, b: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let to = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
                let l = c.entities[i].light.get_or_insert_with(Default::default);
                l.color = format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b));
            }
        });
        // ---- particles
        let c = ctx.clone();
        r.register_fn("particles", move |preset: &str, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if c.particle_requests.len() < 64 {
                c.particle_requests.push((preset.to_string(), [x, y, z], None, None));
            }
        });
        let c = ctx.clone();
        r.register_fn("particles_on", move |preset: &str, id: i64| {
            let mut c = c.borrow_mut();
            if c.particle_requests.len() < 64 && id >= 0 {
                c.particle_requests.push((preset.to_string(), [0.0; 3], Some(id as u32), None));
            }
        });
        let c = ctx.clone();
        r.register_fn("stop_particles", move |id: i64| {
            let mut c = c.borrow_mut();
            if c.particle_requests.len() < 64 && id >= 0 {
                c.particle_requests.push((String::new(), [0.0; 3], None, Some(id as u32)));
            }
        });
        // ---- animation
        crate::animgraph::register(&mut r, &ctx);
        let c = ctx.clone();
        r.register_fn("ragdoll", move |id: i64, mode: &str| {
            let mut c = c.borrow_mut();
            if c.ragdoll_requests.len() < 64 {
                c.ragdoll_requests.push((id, mode.to_string()));
            }
        });
        let c = ctx.clone();
        r.register_fn("interact", move |actor: i64, target: i64| {
            let mut c = c.borrow_mut();
            if c.interact_requests.len() < 64 {
                c.interact_requests.push((actor, target, String::new()));
            }
        });
        let c = ctx.clone();
        r.register_fn("play_anim", move |id: i64, clip: &str| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].animation = clip.to_string();
                c.entities[i].animation_once = false;
            }
        });
        let c = ctx.clone();
        r.register_fn("play_anim_once", move |id: i64, clip: &str| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].animation = clip.to_string();
                c.entities[i].animation_once = true;
            }
        });
        let c = ctx.clone();
        r.register_fn("stop_anim", move |id: i64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].animation.clear();
            }
        });
        let c = ctx.clone();
        r.register_fn("set_anim_speed", move |id: i64, speed: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].animation_speed = if speed.is_finite() { speed.clamp(-100.0, 100.0) as f32 } else { 1.0 };
            }
        });
        let c = ctx.clone();
        r.register_fn("play_cutscene", move |name: &str| {
            let mut c = c.borrow_mut();
            let ok = !name.is_empty() && name.len() <= 64 && name.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
            if ok && c.commands.len() < 64 {
                c.commands.push(format!("cutscene play {name}"));
            }
        });
        let c = ctx.clone();
        r.register_fn("cutscene_playing", move || -> bool { c.borrow().cutscene_playing });
        let c = ctx.clone();
        r.register_fn("get_anim", move |id: i64| -> String {
            let c = c.borrow();
            c.find(id).map(|i| c.entities[i].animation.clone()).unwrap_or_default()
        });
        // ---- matter
        let c = ctx.clone();
        r.register_fn("get_mass", move |id: i64| -> f64 {
            let c = c.borrow();
            c.find(id).map(|i| crate::physics::mass_props(&c.entities[i]).mass).unwrap_or(0.0)
        });
        let c = ctx.clone();
        r.register_fn("get_weight", move |id: i64| -> f64 {
            let c = c.borrow();
            c.find(id).map(|i| crate::physics::mass_props(&c.entities[i]).mass * c.phys.gravity(c.entities[i].position[1] as f64)).unwrap_or(0.0)
        });
        let c = ctx.clone();
        r.register_fn("get_velocity", move |id: i64| -> Array {
            let c = c.borrow();
            c.find(id).map(|i| arr3(c.entities[i].velocity)).unwrap_or_default()
        });
        let c = ctx.clone();
        r.register_fn("set_velocity", move |id: i64, x: f64, y: f64, z: f64| {
            if !finite([x, y, z]) {
                return;
            }
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].velocity = [x as f32, y as f32, z as f32];
                c.entities[i].sanitize();
            }
        });
        let c = ctx.clone();
        r.register_fn("apply_impulse", move |id: i64, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let m = crate::physics::mass_props(&c.entities[i]).mass.max(1e-9);
                let v = &mut c.entities[i].velocity;
                v[0] += (x / m) as f32;
                v[1] += (y / m) as f32;
                v[2] += (z / m) as f32;
                c.entities[i].sanitize();
            }
        });
        let c = ctx.clone();
        r.register_fn("set_dynamic", move |id: i64, on: bool| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities[i].dynamic = on;
            }
        });
        let c = ctx.clone();
        r.register_fn("set_material", move |id: i64, name: &str| -> bool {
            let mut c = c.borrow_mut();
            match (c.find(id), crate::physics::material(name)) {
                (Some(i), Some(m)) => {
                    c.entities[i].material = m.name.to_string();
                    true
                }
                _ => false,
            }
        });
        let c = ctx.clone();
        r.register_fn("gravity_at", move |y: f64| -> f64 { c.borrow().phys.gravity(y) });
        let c = ctx.clone();
        r.register_fn("air_density", move |y: f64| -> f64 { crate::physics::air_density(c.borrow().phys.air, y) });
        let c = ctx.clone();
        r.register_fn("time_of_day", move || -> f64 { c.borrow().phys.time_of_day });
        let c = ctx.clone();
        r.register_fn("day", move || -> f64 { c.borrow().phys.day });
        let c = ctx.clone();
        r.register_fn("sun_elevation", move || -> f64 { c.borrow().phys.sun_elevation });
        let c = ctx.clone();
        r.register_fn("player_in_water", move || -> bool { c.borrow().phys.player_in_water });
        let c = ctx.clone();
        r.register_fn("player_underwater", move || -> bool { c.borrow().phys.player_underwater });
        let c = ctx.clone();
        r.register_fn("play_sound", move |name: &str| {
            let mut c = c.borrow_mut();
            if c.sound_requests.len() < 64 {
                c.sound_requests.push((name.to_string(), None));
            }
        });
        let c = ctx.clone();
        r.register_fn("play_sound_at", move |name: &str, x: f64, y: f64, z: f64| {
            let mut c = c.borrow_mut();
            if c.sound_requests.len() < 64 {
                c.sound_requests.push((name.to_string(), Some([x, y, z])));
            }
        });
        let c = ctx.clone();
        r.register_fn("ui_text", move |id: &str, text: &str| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                c.ui_requests.push(("update".into(), id.to_string(), serde_json::json!({"kind": "text", "text": text})));
            }
        });
        let c = ctx.clone();
        r.register_fn("ui_bar", move |id: &str, label: &str, value: f64, max: f64| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                c.ui_requests.push(("update".into(), id.to_string(), serde_json::json!({"kind": "bar", "text": label, "value": value, "max": max})));
            }
        });
        let c = ctx.clone();
        r.register_fn("ui_remove", move |id: &str| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                c.ui_requests.push(("remove".into(), id.to_string(), serde_json::Value::Null));
            }
        });
        let c = ctx.clone();
        r.register_fn("ui_toast", move |text: &str, seconds: f64| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                c.ui_requests.push(("toast".into(), String::new(), serde_json::json!({"text": text, "seconds": seconds})));
            }
        });
        let c = ctx.clone();
        r.register_fn("ui_notify", move |title: &str, text: &str, icon: &str| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                let icon = if icon.is_empty() { "warning" } else { icon };
                c.ui_requests.push(("notify".into(), String::new(), serde_json::json!({"title": title, "text": text, "icon": icon})));
            }
        });
        let c = ctx.clone();
        r.register_fn("rumble", move |strength: f64, seconds: f64| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                c.ui_requests.push(("rumble".into(), String::new(), serde_json::json!({"strength": strength, "seconds": seconds})));
            }
        });
        // gameplay framework (gameplay_api.rs): reads come from a copy made each frame, changes are queued
        fn game_push(c: &Rc<RefCell<ScriptCtx>>, op: &str, p: serde_json::Value) {
            let mut c = c.borrow_mut();
            if c.game_requests.len() < 256 {
                c.game_requests.push((op.to_string(), p));
            }
        }
        let c = ctx.clone();
        r.register_fn("game", move |op: &str, m: rhai::Map| {
            let obj: serde_json::Map<String, serde_json::Value> = m.iter().map(|(k, v)| (k.to_string(), dyn_to_json_deep(v))).collect();
            game_push(&c, op, serde_json::Value::Object(obj));
        });
        let c = ctx.clone();
        r.register_fn("game_var", move |name: &str| -> Dynamic { c.borrow().game.get("vars").and_then(|v| v.get(name)).map(json_to_dyn).unwrap_or(Dynamic::UNIT) });
        let c = ctx.clone();
        r.register_fn("set_game_var", move |name: &str, value: Dynamic| game_push(&c, "set_var", serde_json::json!({"var": name, "value": dyn_to_json_deep(&value)})));
        let c = ctx.clone();
        r.register_fn("game_flag", move |name: &str| -> bool {
            match c.borrow().game.get("vars").and_then(|v| v.get(name)) {
                None | Some(serde_json::Value::Null) => false,
                Some(serde_json::Value::Bool(b)) => *b,
                Some(serde_json::Value::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
                Some(serde_json::Value::String(s)) => !s.is_empty(),
                Some(_) => true,
            }
        });
        let c = ctx.clone();
        r.register_fn("money", move || -> i64 { c.borrow().game.get("money").and_then(|v| v.as_i64()).unwrap_or(0) });
        let c = ctx.clone();
        r.register_fn("add_money", move |amount: i64| game_push(&c, "money_add", serde_json::json!({"amount": amount, "reason": "script"})));
        let c = ctx.clone();
        r.register_fn("wanted_level", move || -> i64 { c.borrow().game.get("wanted").and_then(|v| v.as_i64()).unwrap_or(0) });
        let c = ctx.clone();
        r.register_fn("item_count", move |item: &str| -> i64 { c.borrow().game.get("items").and_then(|v| v.get(item)).and_then(|v| v.as_i64()).unwrap_or(0) });
        let c = ctx.clone();
        r.register_fn("give_item", move |item: &str, count: i64| game_push(&c, "inventory_add", serde_json::json!({"item": item, "count": count.max(1)})));
        let c = ctx.clone();
        r.register_fn("take_item", move |item: &str, count: i64| game_push(&c, "inventory_remove", serde_json::json!({"item": item, "count": count.max(1)})));
        let c = ctx.clone();
        r.register_fn("report_crime", move |crime: &str| game_push(&c, "law_commit", serde_json::json!({"crime": crime})));
        let c = ctx.clone();
        r.register_fn("mission_start", move |id: &str| game_push(&c, "mission_start", serde_json::json!({"id": id})));
        let c = ctx.clone();
        r.register_fn("mission_state", move |id: &str| -> String {
            c.borrow().game.get("missions").and_then(|m| m.get(id)).and_then(|v| v.as_str()).unwrap_or("locked").to_string()
        });
        let c = ctx.clone();
        r.register_fn("mission_choose", move |index: i64| game_push(&c, "mission_choose", serde_json::json!({"index": index.max(0)})));
        let c = ctx.clone();
        r.register_fn("player_level", move || -> i64 { c.borrow().game.get("level").and_then(|v| v.as_i64()).unwrap_or(1) });
        let c = ctx.clone();
        r.register_fn("player_health", move || -> f64 { c.borrow().game.get("health").and_then(|v| v.as_f64()).unwrap_or(100.0) });
        let c = ctx.clone();
        r.register_fn("ui_prompt", move |id: &str, action: &str, text: &str| {
            let mut c = c.borrow_mut();
            if c.ui_requests.len() < 256 {
                let t = if text.is_empty() { format!("{{{action}}}") } else { format!("{{{action}}} {text}") };
                c.ui_requests.push(("prompt".into(), id.to_string(), serde_json::json!({"text": t})));
            }
        });
        let c = ctx.clone();
        r.register_fn("action_label", move |name: &str| -> String { c.borrow().action_labels.get(name).cloned().unwrap_or_default() });
        let c = ctx.clone();
        r.register_fn("input_device", move || -> String {
            let d = c.borrow().input_device.clone();
            if d.is_empty() { "keyboard".into() } else { d }
        });
        let c = ctx.clone();
        r.register_fn("action_down", move |name: &str| -> bool { c.borrow().actions.get(name).is_some_and(|v| *v > 0.0) });
        let c = ctx.clone();
        r.register_fn("action_value", move |name: &str| -> f64 { c.borrow().actions.get(name).copied().unwrap_or(0.0) as f64 });

        let c = ctx.clone();
        r.register_fn("exists", move |id: i64| -> bool { c.borrow().find(id).is_some() });
        let c = ctx.clone();
        r.register_fn("has_tag", move |id: i64, tag: &str| -> bool {
            let c = c.borrow();
            c.find(id).is_some_and(|i| c.entities[i].tags.iter().any(|t| t == tag))
        });
        let c = ctx.clone();
        r.register_fn("add_tag", move |id: i64, tag: &str| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id)
                && !c.entities[i].tags.iter().any(|t| t == tag) {
                    if c.entities[i].tags.len() < 64 {
                        c.entities[i].tags.push(tag.chars().take(200).collect());
                    }
                }
        });
        let c = ctx.clone();
        r.register_fn("cmd", move |s: &str| {
            let mut c = c.borrow_mut();
            if c.commands.len() < MAX_COMMANDS {
                c.commands.push(s.to_string());
            } else if c.logs.len() < MAX_LOGS_PER_FRAME {
                c.logs.push(format!("cmd: more than {MAX_COMMANDS} commands in one frame, dropped"));
            }
        });
        let c = ctx.clone();
        // `spawn` is a reserved word in Rhai, so a plain function of that name can never
        // be called. It is registered as custom syntax instead, which may use reserved
        // words; `spawn_entity` is the same thing as an ordinary function.
        fn do_spawn(c: &RefCell<ScriptCtx>, mesh: &str, x: f64, y: f64, z: f64) -> i64 {
            let mut c = c.borrow_mut();
            if c.entities.len() >= MAX_SCRIPT_ENTITIES {
                if c.logs.len() < MAX_LOGS_PER_FRAME {
                    c.logs.push(format!("spawn error: entity limit ({MAX_SCRIPT_ENTITIES}) reached"));
                }
                return -1;
            }
            c.next_id += 1;
            let id = c.next_id;
            let body = match (&c.world, c.home_body) {
                (Some((b, _, _)), false) => b.name.clone(),
                _ => String::new(),
            };
            let mut e = Entity { id, name: format!("{mesh}_{id}"), mesh: mesh.to_string(), position: [x as f32, y as f32, z as f32], body, ..Default::default() };
            e.sanitize();
            c.entities.push(e);
            id as i64
        }
        r.register_fn("spawn_entity", move |mesh: &str, x: f64, y: f64, z: f64| -> i64 { do_spawn(&c, mesh, x, y, z) });
        let c = ctx.clone();
        let syntax = r.register_custom_syntax(["spawn", "(", "$expr$", ",", "$expr$", ",", "$expr$", ",", "$expr$", ")"], false, move |context, inputs| {
            let mesh = context.eval_expression_tree(&inputs[0])?.into_string().map_err(|t| format!("spawn: the mesh must be a string, not {t}"))?;
            let mut v = [0.0f64; 3];
            for (i, out) in v.iter_mut().enumerate() {
                let d = context.eval_expression_tree(&inputs[i + 1])?;
                *out = d.as_float().or_else(|_| d.as_int().map(|n| n as f64)).map_err(|t| format!("spawn: x, y and z must be numbers, not {t}"))?;
            }
            Ok(Dynamic::from_int(do_spawn(&c, &mesh, v[0], v[1], v[2])))
        });
        if let Err(e) = syntax {
            log::warn!("script function spawn() is unavailable: {e}");
        }
        let c = ctx.clone();
        r.register_fn("despawn", move |id: i64| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                c.entities.remove(i);
                c.despawned.push(id as u32);
            }
        });
        let c = ctx.clone();
        r.register_fn("find", move |name: &str| -> i64 { c.borrow().entities.iter().find(|e| e.name == name).map(|e| e.id as i64).unwrap_or(-1) });
        let c = ctx.clone();
        r.register_fn("tagged", move |tag: &str| -> Array {
            c.borrow().entities.iter().filter(|e| e.tags.iter().any(|t| t == tag)).map(|e| Dynamic::from_int(e.id as i64)).collect()
        });
        let c = ctx.clone();
        r.register_fn("get_data", move |id: i64, key: &str| -> Dynamic {
            let c = c.borrow();
            c.find(id).and_then(|i| c.entities[i].data.get(key).map(json_to_dyn)).unwrap_or(Dynamic::UNIT)
        });
        let c = ctx.clone();
        r.register_fn("set_data", move |id: i64, key: &str, v: Dynamic| {
            let mut c = c.borrow_mut();
            if let Some(i) = c.find(id) {
                let e = &mut c.entities[i];
                if !e.data.is_object() {
                    e.data = serde_json::json!({});
                }
                e.data[key] = dyn_to_json(&v);
            }
        });

        Scripts { rhai: r, ctx, cache: HashMap::new(), globals: vec![], errors: HashMap::new(), deadline }
    }

    fn compile(&mut self, key: &str, src: &str) -> Option<AST> {
        if let Some((s, ast)) = self.cache.get(key)
            && s == src {
                return ast.clone();
            }
        let ast = match self.rhai.compile(src) {
            Ok(a) => {
                // new source: forget the old error so the same message is reported again if it comes back
                self.errors.remove(key);
                Some(a)
            }
            Err(e) => {
                let msg = format!("script '{key}' compile error: {e}");
                self.ctx.borrow_mut().logs.push(msg.clone());
                self.errors.insert(key.to_string(), msg);
                None
            }
        };
        self.cache.insert(key.to_string(), (src.to_string(), ast.clone()));
        ast
    }

    fn call(&mut self, key: &str, ast: &AST, func: &str, id: i64, dt: f64) {
        if !ast.iter_functions().any(|f| f.name == func) {
            return;
        }
        let mut scope = Scope::new();
        scope.push_constant("ID", id);
        self.deadline.set(Some(Instant::now() + Duration::from_millis(if func == "update" { UPDATE_MS } else { ONCE_MS })));
        let res = if func == "update" { self.rhai.call_fn::<Dynamic>(&mut scope, ast, func, (dt,)) } else { self.rhai.call_fn::<Dynamic>(&mut scope, ast, func, ()) };
        if let Err(e) = res {
            let msg = format!("script '{key}' {func} error: {e}");
            if self.errors.get(key) != Some(&msg) {
                self.ctx.borrow_mut().logs.push(msg.clone());
                self.errors.insert(key.to_string(), msg);
            }
        }
    }

    /// Run `update(dt)` on every scripted entity and global script.
    pub fn update(&mut self, dt: f64, inited: &mut std::collections::HashSet<String>) {
        let jobs: Vec<(String, String, i64)> = {
            let c = self.ctx.borrow();
            let some = |l: &[Entity]| l.iter().filter(|e| !e.script.is_empty()).map(|e| (format!("entity:{}", e.id), e.script.clone(), e.id as i64)).collect::<Vec<_>>();
            // (few of a city's things have a script, and looking through all of them takes a while)
            if c.entities.len() > 4096 { crate::together::chunks(&c.entities, 1024, |_, l| some(l)).into_iter().flatten().collect() } else { some(&c.entities) }
        };
        let globals = self.globals.clone();
        // drop compiled scripts and errors of entities and globals that no longer exist
        if self.cache.len() > jobs.len() + globals.len() {
            let live: std::collections::HashSet<String> = jobs.iter().map(|j| j.0.clone()).chain(globals.iter().map(|(n, _)| format!("global:{n}"))).collect();
            self.cache.retain(|k, _| live.contains(k));
            self.errors.retain(|k, _| live.contains(k));
            inited.retain(|k| live.contains(k));
        }
        for (key, src, id) in jobs.into_iter().chain(globals.into_iter().map(|(n, s)| (format!("global:{n}"), s, -1))) {
            if let Some(ast) = self.compile(&key, &src) {
                if !inited.contains(&key) {
                    inited.insert(key.clone());
                    self.call(&key, &ast, "init", id, 0.0);
                }
                self.call(&key, &ast, "update", id, dt);
            }
        }
    }

    /// Evaluate a condition written as a script expression (`{"script": ...}` in gameplay conditions).
    pub fn eval_bool(&self, src: &str) -> Option<bool> {
        let mut scope = Scope::new();
        scope.push_constant("ID", -1i64);
        self.deadline.set(Some(Instant::now() + Duration::from_millis(UPDATE_MS)));
        self.rhai.eval_with_scope::<Dynamic>(&mut scope, src).ok().and_then(|d| d.as_bool().ok())
    }

    pub fn eval(&mut self, src: &str) -> Result<String, String> {
        let mut scope = Scope::new();
        scope.push_constant("ID", -1i64);
        self.deadline.set(Some(Instant::now() + Duration::from_millis(ONCE_MS)));
        self.rhai.eval_with_scope::<Dynamic>(&mut scope, src).map(|d| dyn_to_json(&d).to_string()).map_err(|e| e.to_string())
    }
}

impl Scripts {
    /// The last compile or runtime error of a script ("entity:<id>" or "global:<name>").
    pub fn last_error(&self, key: &str) -> Option<&str> {
        self.errors.get(key).map(|s| s.as_str())
    }
}

/// Functions that Rhai provides itself and scripts commonly use (not exhaustive;
/// only used to avoid false "unknown function" warnings).
const BUILTINS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "sqrt", "exp", "ln", "log", "abs", "sign", "floor", "ceiling", "round", "int", "fraction", "min", "max", "hypot",
    "to_int", "to_float", "to_string", "to_debug", "to_degrees", "to_radians", "parse_int", "parse_float", "is_nan", "is_finite", "is_infinite", "PI", "E",
    "print", "debug", "type_of", "is_def_var", "is_def_fn", "is_shared", "eval", "curry", "call", "range", "timestamp", "elapsed",
    "len", "push", "pop", "shift", "insert", "remove", "append", "clear", "contains", "index_of", "reverse", "sort", "truncate", "extract", "split", "join", "map", "filter", "reduce", "for_each",
    "some", "all", "any", "drain", "retain", "splice", "dedup", "is_empty", "keys", "values", "get", "set", "mixin", "fill_with", "pad", "chop", "sub_string", "crop", "trim", "to_upper", "to_lower",
    "starts_with", "ends_with", "replace", "chars", "bytes", "to_chars", "blob", "to_array", "to_blob", "bits", "take", "zip", "sum", "product", "first", "last", "tag", "set_tag",
];
const KEYWORDS: &[&str] = &["if", "else", "while", "for", "loop", "do", "until", "switch", "fn", "return", "let", "const", "in", "throw", "try", "catch", "import", "export", "as", "private", "true", "false", "break", "continue", "this", "global", "Fn", "is"];

/// Calls `name(` in the source that are not method calls: (name, line, argument count if it could be counted).
fn scan_calls(src: &str) -> Vec<(String, usize, Option<usize>)> {
    let b: Vec<char> = src.chars().collect();
    let mut out = vec![];
    let (mut i, mut line) = (0, 1);
    let mut prev_sig = ' ';
    let mut prev_word = String::new();
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                if b[i] == '\n' {
                    line += 1;
                }
                i += 1;
            }
            i += 2;
        } else if c == '"' || c == '`' {
            i += 1;
            while i < b.len() && b[i] != c {
                if b[i] == '\\' {
                    i += 1;
                }
                if b.get(i) == Some(&'\n') {
                    line += 1;
                }
                i += 1;
            }
            i += 1;
            prev_sig = c;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let word: String = b[start..i].iter().collect();
            let mut j = i;
            while j < b.len() && (b[j] == ' ' || b[j] == '\t') {
                j += 1;
            }
            if b.get(j) == Some(&'(') && prev_sig != '.' && prev_word != "fn" && !KEYWORDS.contains(&word.as_str()) {
                // count top-level commas up to the matching bracket
                let (mut depth, mut k, mut commas, mut any) = (0i32, j, 0usize, false);
                let mut counted = None;
                while k < b.len() {
                    match b[k] {
                        '(' | '[' | '{' => depth += 1,
                        ')' | ']' | '}' => {
                            depth -= 1;
                            if depth == 0 {
                                counted = Some(if any { commas + 1 } else { 0 });
                                break;
                            }
                        }
                        ',' if depth == 1 => commas += 1,
                        '"' | '`' => {
                            let q = b[k];
                            k += 1;
                            while k < b.len() && b[k] != q {
                                if b[k] == '\\' {
                                    k += 1;
                                }
                                k += 1;
                            }
                            any = true;
                        }
                        ch if !ch.is_whitespace() && depth >= 1 => any = true,
                        _ => {}
                    }
                    k += 1;
                }
                out.push((word.clone(), line, counted));
            }
            prev_word = word;
            prev_sig = 'a';
        } else {
            if !c.is_whitespace() {
                prev_sig = c;
                prev_word.clear();
            }
            i += 1;
        }
    }
    out
}

/// Check a script without running it. `kind` is "entity", "global" or "snippet".
pub fn lint(rhai: &Rhai, src: &str, kind: &str) -> serde_json::Value {
    use serde_json::json;
    let mut errors = vec![];
    let mut warnings = vec![];
    let mut functions = vec![];
    match rhai.compile(src) {
        Err(e) => {
            let pos = e.position();
            let line = pos.line();
            let text = line.and_then(|l| src.lines().nth(l - 1)).map(|t| t.trim_end().to_string());
            errors.push(json!({"line": line, "column": pos.position(), "message": e.0.to_string(), "source_line": text}));
        }
        Ok(ast) => {
            let defined: Vec<(String, usize)> = ast.iter_functions().map(|f| (f.name.to_string(), f.params.len())).collect();
            for (n, a) in &defined {
                functions.push(json!({"name": n, "params": a}));
            }
            if kind != "snippet" {
                let has = |n: &str| defined.iter().find(|(name, _)| name == n).map(|(_, a)| *a);
                match (has("init"), has("update")) {
                    (None, None) => warnings.push(json!({"line": null, "message": "the script defines neither fn init() nor fn update(dt), so nothing will run. Code outside functions is not executed for entity and global scripts."})),
                    (i, u) => {
                        if i.is_some_and(|a| a != 0) {
                            errors.push(json!({"line": null, "column": null, "message": "fn init must take no parameters: fn init() { ... }"}));
                        }
                        if u.is_some_and(|a| a != 1) {
                            errors.push(json!({"line": null, "column": null, "message": "fn update must take exactly one parameter: fn update(dt) { ... }"}));
                        }
                    }
                }
            }
            for (name, line, argc) in scan_calls(src) {
                if let Some((_, want, sig)) = API_FUNCS.iter().find(|(n, _, _)| *n == name) {
                    // `log` is also Rhai's logarithm with other argument counts
                    if argc.is_some_and(|a| a != *want) && name != "log" {
                        errors.push(json!({"line": line, "column": null, "message": format!("{name} takes {want} argument(s), got {}: {sig}", argc.unwrap_or(0))}));
                    }
                } else if !defined.iter().any(|(n, _)| *n == name) && !BUILTINS.contains(&name.as_str()) {
                    let hint = crate::settings::suggest(&name, API_FUNCS.iter().map(|f| f.0)).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
                    warnings.push(json!({"line": line, "message": format!("unknown function '{name}'.{hint}")}));
                }
            }
        }
    }
    json!({"ok": errors.is_empty(), "errors": errors, "warnings": warnings, "functions": functions, "api": API_FUNCS.iter().map(|f| f.2).collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn test_world() -> (Arc<BodyData>, Site, Arc<Stamps>) {
        let (t, b) = crate::procgen::preset("earthlike", 320_000.0).unwrap();
        let body = BodyData::compile("t", 320_000.0, 1337, &t, &b).unwrap();
        (Arc::new(body), Site::new(0, 320_000.0, 10.0, 20.0), Arc::new(Stamps::default()))
    }

    fn with_entity(script: &str) -> Scripts {
        let s = Scripts::new();
        {
            let mut c = s.ctx.borrow_mut();
            c.entities.push(Entity { id: 1, name: "box".into(), position: [1.0, 2.0, 3.0], tags: vec!["t".into()], data: json!({"hp": 5, "name": "bob", "list": [1, 2]}), script: script.into(), ..Default::default() });
            c.next_id = 1;
            c.world = Some(test_world());
            c.home_body = true;
        }
        s
    }

    #[test]
    fn every_api_function_is_registered_and_documented() {
        let mut s = with_entity("");
        for (name, argc, sig) in API_FUNCS {
            assert!(sig.starts_with(name), "{name}: signature should start with the name");
            assert!(crate::engine::SCRIPT_DOC.contains(name), "{name} is missing from SCRIPT_DOC");
            // call with plausible arguments; any error other than "function not found" is fine
            let args: Vec<&str> = match *name {
                "set_data" => vec!["1", "\"k\"", "1"],
                "get_data" | "has_tag" | "add_tag" => vec!["1", "\"k\""],
                "emit" => vec!["\"e\"", "1"],
                "log" | "cmd" | "find" | "tagged" | "action_down" | "action_value" => vec!["\"x\""],
                "play_sound" => vec!["\"chop\""],
                "play_sound_at" => vec!["\"chop\"", "0.0", "0.0", "0.0"],
                "ui_text" => vec!["\"a\"", "\"b\""],
                "ui_bar" => vec!["\"a\"", "\"b\"", "1.0", "2.0"],
                "ui_remove" => vec!["\"a\""],
                "ui_toast" => vec!["\"a\"", "2.0"],
                "ui_notify" => vec!["\"a\"", "\"b\"", "\"bag\""],
                "rumble" => vec!["0.5", "0.2"],
                "ui_prompt" => vec!["\"a\"", "\"jump\"", "\"Jump\""],
                "game" => vec!["\"inventory_state\"", "#{}"],
                "game_var" | "game_flag" | "item_count" | "report_crime" | "mission_start" | "mission_state" => vec!["\"x\""],
                "set_game_var" | "give_item" | "take_item" => vec!["\"x\"", "1"],
                "action_label" => vec!["\"jump\""],
                "spawn" | "spawn_entity" => vec!["\"cube\"", "0.0", "0.0", "0.0"],
                "terrain_height" => vec!["0.0", "0.0"],
                "set_emissive" => vec!["1", "1.0"],
                "play_anim" | "play_anim_once" => vec!["1", "\"walk\""],
                "ragdoll" => vec!["1", "\"full\""],
                "interact" => vec!["-1", "2"],
                "particles" => vec!["\"smoke\"", "0.0", "0.0", "0.0"],
                "light_on" => vec!["1", "true"],
                "set_light" => vec!["1", "1.0", "10.0"],
                "set_light_color" => vec!["1", "1.0", "0.5", "0.2"],
                "particles_on" => vec!["\"fire\"", "1"],
                "stop_particles" => vec!["1"],
                "stop_anim" | "get_anim" => vec!["1"],
                "play_cutscene" => vec!["\"intro\""],
                "set_anim_speed" => vec!["1", "2.0"],
                "set_anim_param" => vec!["1", "\"speed\"", "2.0"],
                "anim_trigger" | "get_anim_param" => vec!["1", "\"jump\""],
                "set_dynamic" => vec!["1", "true"],
                "set_material" => vec!["1", "\"wood\""],
                "gravity_at" | "air_density" => vec!["0.0"],
                "npc_goto_place" => vec!["1", "\"tavern\""],
                "npc_patrol" => vec!["1", "[[0.0, 0.0], [5.0, 5.0]]"],
                "npc_follow" => vec!["1", "-1", "3.0"],
                "find_path" => vec!["0.0", "0.0", "30.0", "10.0"],
                "explode" => vec!["0.0", "1.0", "0.0", "1.0"],
                "damage_tree" | "fell_tree" | "clear_trees" => vec!["0.0", "0.0", "10.0"],
                _ => std::iter::once("1").chain(std::iter::repeat("0.0")).take(*argc).collect(),
            };
            assert_eq!(args.len(), *argc, "{name}");
            let r = s.eval(&format!("{name}({})", args.join(", ")));
            assert!(r.is_ok(), "{name}: {r:?}");
        }
    }

    #[test]
    fn api_reads_and_writes_entities() {
        let mut s = with_entity("");
        assert_eq!(s.eval("get_pos(1)").unwrap(), "[1.0,2.0,3.0]");
        s.eval("set_pos(1, 4.0, 5.0, 6.0); move_by(1, 1.0, 0.0, 0.0); set_rot(1, 90.0, 0.0, 0.0); set_scale(1, 2.0, 2.0, 2.0); set_color(1, 1.0, 0.0, 0.0)").unwrap();
        {
            let c = s.ctx.borrow();
            assert_eq!(c.entities[0].position, [5.0, 5.0, 6.0]);
            assert_eq!(c.entities[0].rotation, [90.0, 0.0, 0.0]);
            assert_eq!(c.entities[0].scale, [2.0; 3]);
            assert_eq!(c.entities[0].color, [1.0, 0.0, 0.0]);
        }
        assert_eq!(s.eval("find(\"box\")").unwrap(), "1");
        assert_eq!(s.eval("find(\"nope\")").unwrap(), "-1");
        assert_eq!(s.eval("tagged(\"t\")").unwrap(), "[1]");
        assert_eq!(s.eval("has_tag(1, \"t\")").unwrap(), "true");
        assert_eq!(s.eval("get_data(1, \"hp\") + 1").unwrap(), "6");
        assert_eq!(s.eval("get_data(1, \"name\")").unwrap(), "\"bob\"");
        assert_eq!(s.eval("get_data(1, \"list\")[1]").unwrap(), "2");
        s.eval("set_data(1, \"hp\", 9); set_data(1, \"tags\", [\"a\", 2.5, true])").unwrap();
        assert_eq!(s.ctx.borrow().entities[0].data["hp"], 9);
        assert_eq!(s.ctx.borrow().entities[0].data["tags"], json!(["a", 2.5, true]));
        // missing entities are harmless
        assert_eq!(s.eval("get_pos(99)").unwrap(), "[]");
        assert_eq!(s.eval("distance_to_player(99)").unwrap(), "-1.0");
        s.eval("set_pos(99, 0.0, 0.0, 0.0); despawn(99); set_data(99, \"a\", 1)").unwrap();
        assert_eq!(s.eval("exists(1)").unwrap(), "true");
        assert_eq!(s.eval("exists(99)").unwrap(), "false");
    }

    #[test]
    fn bad_numbers_and_runaway_scripts_are_contained() {
        let mut s = with_entity("");
        // not-a-number and infinite values never reach an entity
        let _ = s.eval("let n = 0.0 / 0.0; let i = 1.0 / 0.0; set_pos(1, n, i, 0.0); set_rot(1, n, 0.0, 0.0); set_scale(1, i, n, 1.0); set_velocity(1, n, i, 0.0)");
        {
            let c = s.ctx.borrow();
            let e = &c.entities[0];
            assert!(e.position.iter().chain(&e.rotation).chain(&e.scale).chain(&e.velocity).all(|v| v.is_finite()), "{e:?}");
            assert_eq!(e.position, [1.0, 2.0, 3.0], "it stays where it was");
        }
        // a console flood is cut off, with one line of explanation rather than thousands
        s.eval("for k in 0..5000 { cmd(\"time 6\"); }").unwrap();
        {
            let c = s.ctx.borrow();
            assert_eq!(c.commands.len(), MAX_COMMANDS);
            assert!(c.logs.iter().any(|l| l.contains("dropped")));
        }
        // an endless loop is stopped, and the engine goes on
        assert!(s.eval("loop { }").is_err());
        assert_eq!(s.eval("1 + 1").unwrap(), "2");
        // nesting an array in itself cannot overflow the stack
        let _ = s.eval("let a = []; for k in 0..5000 { a = [a]; } set_data(1, \"deep\", a);");
        assert_eq!(s.eval("exists(1)").unwrap(), "true");
    }

    #[test]
    fn spawn_despawn_log_cmd_emit() {
        let mut s = with_entity("");
        assert_eq!(s.eval("spawn(\"sphere\", 1.0, 2.0, 3.0)").unwrap(), "2");
        assert_eq!(s.ctx.borrow().entities.len(), 2);
        s.eval("despawn(2); log(\"hi\"); cmd(\"time 6\"); emit(\"quest_done\", 3); print(42)").unwrap();
        let mut c = s.ctx.borrow_mut();
        assert_eq!(c.entities.len(), 1);
        assert_eq!(c.despawned, vec![2]);
        assert_eq!(c.logs, vec!["hi", "42"]);
        assert_eq!(c.commands, vec!["time 6"]);
        assert_eq!(c.emitted, vec![("quest_done".to_string(), json!(3))]);
        c.logs.clear();
    }

    #[test]
    fn rand_is_deterministic_and_in_range() {
        let mut a = with_entity("");
        let mut b = with_entity("");
        for _ in 0..50 {
            let (x, y) = (a.eval("rand()").unwrap(), b.eval("rand()").unwrap());
            assert_eq!(x, y);
            let v: f64 = x.parse().unwrap();
            assert!((0.0..1.0).contains(&v));
        }
    }

    #[test]
    fn terrain_height_matches_the_engine_function() {
        let mut s = with_entity("");
        let h: f64 = s.eval("terrain_height(120.0, -340.0)").unwrap().parse().unwrap();
        let (body, site, stamps) = test_world();
        assert!((h - body.height_dir(site.dir(120.0, -340.0), &stamps) as f64).abs() < 1e-3);
    }

    #[test]
    fn entity_scripts_run_init_once_and_update_each_frame() {
        let mut s = with_entity("fn init() { set_data(ID, \"n\", 0); } fn update(dt) { set_data(ID, \"n\", get_data(ID, \"n\") + 1); move_by(ID, dt, 0.0, 0.0); }");
        s.globals.push(("g".into(), "fn update(dt) { log(\"tick\"); }".into()));
        let mut inited = std::collections::HashSet::new();
        for _ in 0..3 {
            s.update(0.5, &mut inited);
        }
        let c = s.ctx.borrow();
        assert_eq!(c.entities[0].data["n"], 3, "ID is visible inside functions; init ran once");
        assert!((c.entities[0].position[0] - 2.5).abs() < 1e-5);
        assert_eq!(c.logs.len(), 3);
        assert!(inited.contains("entity:1") && inited.contains("global:g"));
    }

    #[test]
    fn errors_are_reported_once_and_do_not_stop_other_scripts() {
        let mut s = with_entity("fn update(dt) { nope(); }");
        s.globals.push(("bad".into(), "fn update(dt) { let x = ; }".into()));
        s.globals.push(("good".into(), "fn update(dt) { log(\"ok\"); }".into()));
        let mut inited = std::collections::HashSet::new();
        for _ in 0..5 {
            s.update(0.016, &mut inited);
        }
        let logs = std::mem::take(&mut s.ctx.borrow_mut().logs);
        assert_eq!(logs.iter().filter(|l| l.contains("entity:1") && l.contains("error")).count(), 1, "{logs:?}");
        assert_eq!(logs.iter().filter(|l| l.contains("global:bad") && l.contains("compile error")).count(), 1);
        assert_eq!(logs.iter().filter(|l| *l == "ok").count(), 5);
        assert!(s.last_error("entity:1").unwrap().contains("nope"));
        assert!(s.last_error("global:good").is_none());
        // fixing the script clears the error; breaking it the same way again reports again
        s.ctx.borrow_mut().entities[0].script = "fn update(dt) { }".into();
        s.update(0.016, &mut inited);
        assert!(s.last_error("entity:1").is_none());
        s.ctx.borrow_mut().entities[0].script = "fn update(dt) { nope(); }".into();
        s.update(0.016, &mut inited);
        assert_eq!(s.ctx.borrow().logs.iter().filter(|l| l.contains("entity:1")).count(), 1);
    }

    #[test]
    fn runaway_scripts_are_stopped() {
        let mut s = with_entity("");
        assert!(s.eval("loop { }").unwrap_err().to_lowercase().contains("operations"));
        assert!(s.eval("fn f() { f() } f()").is_err());
        assert!(s.eval("let a = []; loop { a.push(1); }").is_err());
        // spawn in a loop stops at the cap instead of growing forever
        let r = s.eval(&format!("let n = 0; for i in 0..{} {{ if spawn(\"cube\", 0.0, 0.0, 0.0) > 0 {{ n += 1; }} }} n", MAX_SCRIPT_ENTITIES + 50));
        assert!(r.is_ok() || r.as_ref().unwrap_err().to_lowercase().contains("operations"), "{r:?}");
        assert!(s.ctx.borrow().entities.len() <= MAX_SCRIPT_ENTITIES);
        // integers are accepted for coordinates, and a bad mesh type is a clear error
        s.ctx.borrow_mut().entities.clear();
        assert!(s.eval("spawn(\"cube\", 1, 2, 3)").is_ok());
        assert!(s.eval("spawn(5, 1, 2, 3)").unwrap_err().contains("mesh must be a string"));
        // log flooding is capped per frame
        s.ctx.borrow_mut().logs.clear();
        s.eval("for i in 0..5000 { log(\"x\"); }").unwrap();
        assert!(s.ctx.borrow().logs.len() <= MAX_LOGS_PER_FRAME + 1);
    }

    #[test]
    fn caches_are_pruned_when_entities_go_away() {
        let mut s = with_entity("fn update(dt) { nope(); }");
        let mut inited = std::collections::HashSet::new();
        s.update(0.016, &mut inited);
        assert!(s.last_error("entity:1").is_some());
        s.ctx.borrow_mut().entities.clear();
        s.update(0.016, &mut inited);
        assert!(s.last_error("entity:1").is_none());
        assert!(inited.is_empty());
        assert!(s.cache.is_empty());
    }

    #[test]
    fn lint_reports_syntax_errors_with_position() {
        let s = Scripts::new();
        let r = lint(&s.rhai, "fn update(dt) {\n  let x = ;\n}", "entity");
        assert_eq!(r["ok"], false);
        assert_eq!(r["errors"][0]["line"], 2);
        assert!(r["errors"][0]["column"].as_u64().is_some());
        assert_eq!(r["errors"][0]["source_line"], "  let x = ;");
    }

    #[test]
    fn lint_checks_entry_points_and_calls() {
        let s = Scripts::new();
        let ok = lint(&s.rhai, "fn init() { log(\"hi\"); }\nfn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], sin(time()), p[2]); helper(1); }\nfn helper(x) { x.abs() }", "entity");
        assert_eq!(ok["ok"], true, "{ok}");
        assert_eq!(ok["warnings"].as_array().unwrap().len(), 0, "{ok}");
        assert_eq!(ok["functions"].as_array().unwrap().len(), 3);
        let r = lint(&s.rhai, "fn update() { }", "entity");
        assert!(r["errors"][0]["message"].as_str().unwrap().contains("exactly one parameter"));
        let r = lint(&s.rhai, "fn init(a) { }", "global");
        assert!(r["errors"][0]["message"].as_str().unwrap().contains("no parameters"));
        let r = lint(&s.rhai, "let x = 1;", "entity");
        assert!(r["warnings"][0]["message"].as_str().unwrap().contains("neither"));
        assert_eq!(lint(&s.rhai, "let x = 1; x + 1", "snippet")["warnings"].as_array().unwrap().len(), 0);
        let r = lint(&s.rhai, "fn update(dt) {\n  // set_poss(1) in a comment is fine\n  let s = \"get_poss(1)\";\n  set_poss(ID, 1.0, 2.0, 3.0);\n}", "entity");
        assert_eq!(r["warnings"].as_array().unwrap().len(), 1, "{r}");
        assert_eq!(r["warnings"][0]["line"], 4);
        assert!(r["warnings"][0]["message"].as_str().unwrap().contains("Did you mean 'set_pos'"));
        let r = lint(&s.rhai, "fn update(dt) { set_pos(ID, 1.0); }", "entity");
        assert!(r["errors"][0]["message"].as_str().unwrap().contains("takes 4 argument(s), got 2"), "{r}");
        let r = lint(&s.rhai, "fn update(dt) { player_pos(); let a = [1, 2]; a.push(3); move_by(ID, f(1, 2), [1, 2][0], 0.0); }\nfn f(a, b) { a }", "entity");
        assert_eq!(r["ok"], true, "{r}");
    }

    #[test]
    fn json_conversion_round_trips() {
        for v in [json!(true), json!(3), json!(2.5), json!("s"), json!([1, "a", [2.5]])] {
            assert_eq!(dyn_to_json(&json_to_dyn(&v)), v);
        }
        assert_eq!(dyn_to_json(&json_to_dyn(&json!(null))), json!(null));
    }
}
