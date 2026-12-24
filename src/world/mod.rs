//! World streaming: a spatially partitioned, persistent world.
//!
//! Every body's surface is cut into cells (`cells.rs`, about `cell_size` = 256 m across). Entities that may
//! stream belong to the cell they stand in; when the camera is far from a cell, its entities leave the live list
//! (`ScriptCtx::entities`, which every frame walks) and are kept in the world store (`store.rs`), compactly, in
//! RAM up to `world_memory_mb` and on disk past it. As the camera nears they come back (`stream.rs` says which
//! cells and in which order). So the per-frame cost follows what is near, not what exists: a planet of towns
//! costs what one town costs.
//!
//! Which entities stream (`streamable`):
//! - `stream: false` never does; `stream: true` always does (unless an NPC agent drives it).
//! - by default: static entities, and dynamic ones while asleep, as long as they have no `update`/`init` script
//!   (a script expects to run every frame) and no NPC behaviour (`nav.agents`: an NPC walking its schedule keeps
//!   walking). Entities with lights stream too: only the 64 nearest lights are drawn anyway.
//! - vehicles and the player are not entities, so they are always live.
//!
//! Per frame (`tick`, at the start of the frame, about 0.1 ms): estimate the camera's velocity, work out the cells
//! wanted (the stream radius plus a corridor along the velocity), ask the store's thread to decode the ones not
//! live, apply finished loads nearest-and-ahead first within `stream_apply_per_frame`, and look through a slice of
//! the live list for entities whose cell is now beyond 1.25 times the radius, which go to the store (encoded on
//! the thread). The live list is capped by `live_entity_budget`: past it the radius in use shrinks.
//!
//! Tools reach unloaded entities by id (get/update/delete_entity, and `include_unloaded` on the filter tools);
//! saves list every entity, live or stored, and a `world` section with each cell's last visit (the hook
//! `on_cell_load` gets the days since and runs the catch-up hooks of `catchup.rs`: lifecycles, `lifecycle.rs`).
//!
//! Interiors (entities with `interior` set) are kept in cells of their own, layers 1 to 255 under the surface cell
//! (one per building by name), live only within `interior_radius` of their building.

pub mod catchup;
pub mod cells;
pub mod lifecycle;
pub mod snapshot;
pub mod store;
pub mod stream;

use crate::engine::Engine;
use crate::scene::Entity;
use cells::{CellGrid, CellKey};
use glam::DVec3;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use store::{SimTime, Store};

/// Unload a live cell only past this times the live radius (see `stream::should_unload`).
pub const HYSTERESIS: f64 = 1.25;

pub struct World {
    pub store: Store,
    /// One grid per body, and what it was built from (cell size, radii, sites).
    grids: Vec<CellGrid>,
    sig: u64,
    /// The live radius in use: the clamped `stream_radius`, or less when the live budget is short.
    pub effective_radius: f64,
    pub budget_limited: bool,
    /// Cells wanted live, with their priority, and where the camera was when they were worked out.
    desired: HashMap<CellKey, f64>,
    desired_at: (DVec3, f64, u64),
    prev_eye: Option<DVec3>,
    /// Camera velocity in the body frame (smoothed), for the look-ahead.
    pub velocity: DVec3,
    /// The unload scan walks the live list a slice per frame; a pass starts when the camera has moved or the
    /// live list has grown.
    scan_cursor: usize,
    scan_active: bool,
    scan_from: Option<DVec3>,
    scan_live: usize,
    scan_dirty: bool,
    frame: u64,
    grow_timer: f64,
    pub stats: Stats,
    /// The last cells brought live and the days since their previous visit (the `on_cell_load` hook's input).
    pub recent_loads: Vec<(CellKey, Option<f64>)>,
    /// Interior (layer 1) cells: the site-frame box [min x, min z, max x, max z] round the interior entities seen
    /// in each, so an interior loads when the camera is within `interior_radius` of the building, not of the
    /// whole 256 m cell. It only grows (a stale box loads a little early, never late).
    pub interior_bounds: HashMap<CellKey, [f64; 4]>,
    /// Systems called when a cell comes back, with the days since it was last live (see `catchup.rs`).
    pub catch_up: Vec<(String, catchup::CatchUpFn)>,
    /// The live lifecycle pass: when it last ran (simulated days) and a real-time throttle.
    pub lc_last: f64,
    lc_timer: f64,
    /// Store errors already told in the console, and the seconds until the next may be.
    told: u64,
    told_timer: f64,
}

#[derive(Default, Clone, serde::Serialize)]
pub struct Stats {
    pub cells_loaded: u64,
    pub cells_unloaded: u64,
    pub entities_loaded: u64,
    pub entities_unloaded: u64,
    pub applied_last_frame: u32,
    pub tick_ms: f32,
    pub tick_ms_max: f32,
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

impl World {
    pub fn new() -> World {
        // one folder per running engine, so two engines on one machine never share cell files
        let root = std::path::PathBuf::from("cache").join("world");
        let dir = root.join(format!("w{}", std::process::id()));
        clean_old_folders(&root);
        World {
            store: Store::new(dir),
            grids: vec![],
            sig: 0,
            effective_radius: 0.0,
            budget_limited: false,
            desired: HashMap::new(),
            desired_at: (DVec3::ZERO, 0.0, 0),
            prev_eye: None,
            velocity: DVec3::ZERO,
            scan_cursor: 0,
            scan_active: false,
            scan_from: None,
            scan_live: 0,
            scan_dirty: true,
            frame: 0,
            grow_timer: 0.0,
            stats: Stats::default(),
            recent_loads: vec![],
            interior_bounds: HashMap::new(),
            catch_up: catchup::builtin_hooks(),
            lc_last: f64::NAN,
            lc_timer: 0.0,
            told: 0,
            told_timer: 0.0,
        }
    }
}

/// Delete the cell folders of engines that stopped without tidying up (a crash, a killed process).
fn clean_old_folders(root: &std::path::Path) {
    let me = std::process::id();
    let old: Vec<(u32, std::path::PathBuf)> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|d| Some((d.file_name().to_str()?.strip_prefix('w')?.parse().ok()?, d.path())))
        .collect();
    if old.is_empty() {
        return;
    }
    let clean = move || {
        for (pid, dir) in old {
            // (a folder with this very number was left by an earlier process: nothing has been written yet)
            if pid == me || process_gone(pid) {
                let _ = std::fs::remove_dir_all(&dir);
            }
        }
    };
    // asking for processes takes a moment on Windows
    let _ = std::thread::Builder::new().name("world-cleanup".into()).spawn(clean).map(|t| if cfg!(test) { let _ = t.join(); });
}

/// Is there surely no process with this id any more? (When the system cannot say: no.)
fn process_gone(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"]).creation_flags(NO_WINDOW).output();
        out.is_ok_and(|o| o.status.success() && !String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("ps").args(["-p", &pid.to_string()]).output();
        out.is_ok_and(|o| o.status.code() == Some(1))
    }
}

/// May this entity be unloaded with its cell? (See the policy at the top of this file.)
/// The ids something in this list has for its parent: a parent stays live while its children do.
fn parents_of(ents: &[Entity]) -> HashSet<u32> {
    ents.iter().map(|x| x.parent).filter(|p| *p != 0).collect()
}

pub fn streamable(e: &Entity, npc: bool, asleep: bool) -> bool {
    // NPCs; run-time stand-ins that their owners spawn and remove by distance themselves (the population's resident
    // bodies, the architect's block proxies and opened interiors: tag `lod_transient`, never saved); the player's own
    // body, which character/mod.rs moves every frame; and children of another entity, which follow their parent every
    // frame (sceneedit/xform.rs)
    if npc || e.parent != 0 || e.tags.iter().any(|t| t == "lod_transient" || t == crate::character::BODY_TAG) {
        return false;
    }
    match e.stream {
        Some(s) => s,
        None => e.script.is_empty() && (!e.dynamic || asleep),
    }
}

pub fn now(e: &Engine) -> SimTime {
    SimTime { day: e.day, time: e.clock_hours() }
}

fn body_of(e: &Engine, name: &str) -> usize {
    if name.is_empty() { e.cosmos.home } else { e.cosmos.find(name).unwrap_or(e.cosmos.home) }
}

/// The layer of an interior: an entity with `interior` set (part of a building's inside) is kept in a cell with the
/// face, i and j of the surface cell it stands in and a layer from 1 to 255 picked by its building's name. So each
/// building's interior is (nearly always) a cell of its own, loaded when the camera nears that building, not when
/// it nears another building in the same 256 m cell; two names that share a layer in one cell just load together.
pub fn interior_layer(name: &str) -> u8 {
    // FNV-1a: stable across builds and machines (saves name cells by layer)
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(0x0100_0193);
    }
    1 + (h % 255) as u8
}

/// The cell an entity belongs to: the surface cell it stands in, or that cell's interior layer.
fn key_of(grids: &[CellGrid], sites: &[crate::universe::Site], b: usize, ent: &Entity) -> Option<CellKey> {
    let g = grids.get(b)?;
    let dir = sites.get(b)?.dir(ent.position[0] as f64, ent.position[2] as f64);
    let mut k = g.key_of(dir);
    if !ent.interior.is_empty() {
        k.layer = interior_layer(&ent.interior);
    }
    Some(k)
}

/// Distance in the site frame from (x, z) to a box [min x, min z, max x, max z] (0 inside).
pub fn box_distance(b: &[f64; 4], x: f64, z: f64) -> f64 {
    let dx = (b[0] - x).max(x - b[2]).max(0.0);
    let dz = (b[1] - z).max(z - b[3]).max(0.0);
    dx.hypot(dz)
}

fn grow_box(bounds: &mut HashMap<CellKey, [f64; 4]>, k: CellKey, ent: &Entity) {
    let (x, z) = (ent.position[0] as f64, ent.position[2] as f64);
    // (a part's own size counts: a long wall reaches past its centre)
    let r = ent.scale[0].abs().max(ent.scale[2].abs()) as f64 * 0.5;
    let b = bounds.entry(k).or_insert([x, z, x, z]);
    b[0] = b[0].min(x - r);
    b[1] = b[1].min(z - r);
    b[2] = b[2].max(x + r);
    b[3] = b[3].max(z + r);
}

/// The interior cells that should be live: those of the camera's body whose interiors come within `r` of the
/// camera at (cx, cz) in the site frame. One box test per known interior (a city's thousands cost microseconds).
/// Pure, for tests.
pub fn interior_desired(body: u16, cx: f64, cz: f64, r: f64, bounds: &HashMap<CellKey, [f64; 4]>) -> Vec<(CellKey, f64)> {
    bounds.iter().filter(|(k, _)| k.body == body).map(|(k, b)| (*k, box_distance(b, cx, cz))).filter(|(_, d)| *d <= r).collect()
}

/// Is a cell far enough to unload? Surface cells by the live radius; interior cells by `interior_radius`, measured
/// to the nearest of the entity itself and the interiors' box. Both with the same 1.25 hysteresis.
#[allow(clippy::too_many_arguments)]
fn far(grid: &CellGrid, eye: DVec3, k: CellKey, r: f64, r_int: f64, cam: (f64, f64), ent: &Entity, bounds: &HashMap<CellKey, [f64; 4]>, desired: &HashMap<CellKey, f64>) -> bool {
    if k.layer == 0 {
        return stream::should_unload(grid, eye, k, r, HYSTERESIS, desired);
    }
    if desired.contains_key(&k) {
        return false;
    }
    let own = (ent.position[0] as f64 - cam.0).hypot(ent.position[2] as f64 - cam.1);
    let d = bounds.get(&k).map(|b| box_distance(b, cam.0, cam.1)).unwrap_or(own).min(own);
    d > r_int * HYSTERESIS
}

fn interior_radius(e: &Engine) -> f64 {
    (e.settings.interior_radius as f64).max(5.0)
}

/// The camera in the site frame of the body it is on (x, z).
fn cam_xz(e: &Engine) -> (f64, f64) {
    let l = e.sites[e.frame_body].to_local(e.player.pos);
    (l.x, l.z)
}

pub fn entity_key(e: &Engine, ent: &Entity) -> Option<CellKey> {
    key_of(&e.world.grids, &e.sites, body_of(e, &ent.body), ent)
}

/// (Re)build the grids when the cell size, a body or a site changed. Stored entities are brought back first:
/// their keys belong to the old grid.
fn rebuild_grids(e: &mut Engine) {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    e.settings.cell_size.to_bits().hash(&mut h);
    for (b, s) in e.cosmos.bodies.iter().zip(&e.sites) {
        b.def.name.hash(&mut h);
        b.def.radius.to_bits().hash(&mut h);
        for c in s.up.to_array() {
            c.to_bits().hash(&mut h);
        }
    }
    let sig = h.finish();
    if sig == e.world.sig && e.world.grids.len() == e.cosmos.bodies.len() {
        return;
    }
    if !e.world.grids.is_empty() {
        bring_all_back(e);
        // (a cell that could not be read stays, with its file)
        e.world.store.cells.retain(|_, c| !c.live);
    }
    e.world.sig = sig;
    e.world.grids = e.cosmos.bodies.iter().enumerate().map(|(i, b)| CellGrid::new(i as u16, b.def.radius, e.settings.cell_size as f64)).collect();
    e.world.desired.clear();
    e.world.desired_at.2 = 0;
    e.world.scan_dirty = true;
}

/// Every stored entity back into the live list (streaming turned off, or the grid changed).
pub fn bring_all_back(e: &mut Engine) {
    if e.world.store.cells.values().all(|c| c.live) {
        return;
    }
    let back = e.world.store.drain_all();
    if !back.is_empty() {
        log::info!("world: {} stored entities back in the live world", back.len());
    }
    e.scripts.ctx.borrow_mut().entities.extend(back);
}

fn base_radius(e: &Engine, cell: f64) -> f64 {
    let s = &e.settings;
    stream::clamp_radius(s.stream_radius as f64, s.ground_distance as f64, s.tree_distance as f64, cell)
}

/// Streaming work of one frame. Called at the start of `Engine::update`, also while paused.
pub fn tick(e: &mut Engine, dt: f32) {
    let t0 = std::time::Instant::now();
    tell_errors(e, dt);
    // lifecycles of live entities move on whether or not anything streams
    catchup::tick_live(e, dt);
    if !e.settings.world_streaming {
        bring_all_back(e);
        e.world.store.pump(u64::MAX, false);
        return;
    }
    rebuild_grids(e);
    let fb = e.frame_body;
    let Some(grid) = e.world.grids.get(fb).copied() else { return };
    let cs = grid.cell_size();
    let eye = e.player.eye();
    e.world.frame += 1;

    // camera velocity (a jump of more than a few hundred metres in a frame is a teleport, not speed)
    if dt > 0.0 {
        if let Some(prev) = e.world.prev_eye {
            let d = eye - prev;
            if d.length() > (1000.0 * dt as f64).max(200.0) {
                e.world.velocity = DVec3::ZERO;
                e.world.scan_dirty = true;
            } else {
                let v = d / dt as f64;
                e.world.velocity += (v - e.world.velocity) * (dt as f64 * 4.0).min(1.0);
            }
        }
        e.world.prev_eye = Some(eye);
    }

    // the radius in use, within the live budget
    let base = base_radius(e, cs);
    let live = e.scripts.ctx.borrow().entities.len();
    let budget = e.settings.live_entity_budget as usize;
    let w = &mut e.world;
    if w.effective_radius <= 0.0 || w.effective_radius > base {
        w.effective_radius = base;
    }
    w.grow_timer += dt as f64;
    if live > budget {
        if w.grow_timer > 0.25 {
            w.effective_radius = (w.effective_radius * 0.85).max(cs);
            w.budget_limited = true;
            w.scan_dirty = true;
            w.grow_timer = 0.0;
        }
    } else if w.effective_radius < base && live < budget * 4 / 5 && w.grow_timer > 0.5 {
        w.effective_radius = (w.effective_radius * 1.1).min(base);
        w.grow_timer = 0.0;
    }
    if w.effective_radius >= base && live <= budget {
        w.budget_limited = false;
    }
    let r = w.effective_radius;

    // which cells should be live
    let (at, at_r, at_frame) = w.desired_at;
    let r_int = (e.settings.interior_radius as f64).max(5.0);
    if at_frame == 0 || grid.arc(at, eye) > (cs * 0.25).min(r_int * 0.25) || at_r != r || w.frame - at_frame > 30 {
        w.desired = stream::desired(&grid, eye, w.velocity, r, e.settings.stream_lookahead_s as f64);
        // interiors: only near their buildings, whatever the surface radius
        let l = e.sites[fb].to_local(e.player.pos);
        for (k, d) in interior_desired(grid.body, l.x, l.z, r_int, &w.interior_bounds) {
            w.desired.insert(k, d);
        }
        w.desired_at = (eye, r, w.frame);
    }

    // finished work from the store's thread, and the RAM budget
    let mem = (e.settings.world_memory_mb as f64 * 1024.0 * 1024.0) as u64;
    w.store.pump(mem, false);

    // ask for what is wanted, call off what is not
    let wanted: Vec<CellKey> = w.desired.keys().copied().filter(|k| !w.store.is_live(*k)).collect();
    for k in wanted {
        w.store.request_load(k);
    }
    let unwanted: Vec<CellKey> = w.store.wanting().filter(|k| !w.desired.contains_key(k)).copied().collect();
    for k in unwanted {
        w.store.cancel_load(k);
    }

    // bring finished loads live: nearest and ahead first, whole cells, within the per-frame and live budgets
    let mut ready = w.store.ready();
    ready.sort_by(|a, b| w.desired.get(&a.0).unwrap_or(&f64::MAX).total_cmp(w.desired.get(&b.0).unwrap_or(&f64::MAX)).then(a.0.cmp(&b.0)));
    let per_frame = e.settings.stream_apply_per_frame as usize;
    let mut applied = 0usize;
    let mut live_now = live;
    for (k, count) in ready {
        let count = count as usize;
        if applied > 0 && applied + count > per_frame {
            break;
        }
        if count > 0 && live_now + count > budget {
            // no room: shrink the radius to below this cell (it stays stored) and stop
            let w = &mut e.world;
            let d = w.desired.get(&k).copied().unwrap_or(r);
            w.effective_radius = w.effective_radius.min((d - cs).max(cs));
            w.budget_limited = true;
            break;
        }
        let Some((mut ents, last)) = e.world.store.take_live(k) else { continue };
        applied += ents.len();
        e.world.stats.entities_loaded += ents.len() as u64;
        e.world.stats.cells_loaded += 1;
        // catch the cell up on the days nobody watched before its entities are seen
        let t = now(e);
        on_cell_load(e, k, last.map(|l| (t.days() - l.days()).max(0.0)), &mut ents);
        live_now += ents.len();
        e.scripts.ctx.borrow_mut().entities.extend(ents);
    }
    e.world.stats.applied_last_frame = applied as u32;

    // unload: a slice of the live list per frame
    let w = &mut e.world;
    let moved = w.scan_from.is_none_or(|p| grid.arc(p, eye) > cs * 0.5);
    if !w.scan_active && (w.scan_dirty || moved || live_now > w.scan_live + 32) {
        w.scan_active = true;
        w.scan_cursor = 0;
        w.scan_from = Some(eye);
        w.scan_live = live_now;
        w.scan_dirty = false;
    }
    if e.world.scan_active {
        let chunk = (live_now / 6).max(4096);
        let start = e.world.scan_cursor;
        let n = scan(e, start, chunk);
        let w = &mut e.world;
        w.scan_cursor = start + chunk;
        if w.scan_cursor >= live_now.saturating_sub(n) {
            w.scan_active = false;
            w.scan_live = e.scripts.ctx.borrow().entities.len();
        }
    }
    let ms = t0.elapsed().as_secs_f32() * 1000.0;
    let st = &mut e.world.stats;
    st.tick_ms = ms;
    st.tick_ms_max = if e.world.frame % 600 == 0 { ms } else { st.tick_ms_max.max(ms) };
}

/// Say in the console that cell files cannot be read or written: once, and again after a minute if it goes on.
fn tell_errors(e: &mut Engine, dt: f32) {
    let w = &mut e.world;
    w.told_timer = (w.told_timer - dt as f64).max(0.0);
    if w.store.error_count == w.told || w.told_timer > 0.0 {
        return;
    }
    (w.told, w.told_timer) = (w.store.error_count, 60.0);
    if let Some(last) = w.store.errors.last().cloned() {
        e.console.print(format!("world streaming: {last} (nothing is lost while the engine runs; see world_stats)"));
    }
}

/// Look at live entities `start..start + len` and move those whose cell is far to the store.
/// Returns how many left the live list.
fn scan(e: &mut Engine, start: usize, len: usize) -> usize {
    let fb = e.frame_body;
    let Some(grid) = e.world.grids.get(fb).copied() else { return 0 };
    let eye = e.player.eye();
    let r = e.world.effective_radius;
    let r_int = interior_radius(e);
    let cam = cam_xz(e);
    let asleep = e.asleep_ids();
    let t = now(e);
    let mut out: HashMap<CellKey, Vec<Entity>> = HashMap::new();
    {
        let mut c = e.scripts.ctx.borrow_mut();
        let end = (start + len).min(c.entities.len());
        if start >= end {
            return 0;
        }
        let parents = parents_of(&c.entities);
        // interiors seen live widen their cell's box (the decision below reads the box as it was: a part not
        // yet in it is judged by its own distance)
        for ent in c.entities[start..end].iter().filter(|x| !x.interior.is_empty()) {
            let b = body_of(e, &ent.body);
            if let Some(k) = key_of(&e.world.grids, &e.sites, b, ent) {
                grow_box(&mut e.world.interior_bounds, k, ent);
            }
        }
        let (grids, sites, cosmos, agents, desired, bounds) = (&e.world.grids, &e.sites, &e.cosmos, &e.nav.agents, &e.world.desired, &e.world.interior_bounds);
        let slice: &[Entity] = &c.entities[start..end];
        let far: Vec<Option<CellKey>> = {
            use rayon::prelude::*;
            crate::engine::frame_pool().install(|| {
                slice
                    .par_iter()
                    .with_min_len(512)
                    .map(|ent| {
                        if !streamable(ent, agents.contains_key(&ent.id), asleep.contains(&ent.id)) || parents.contains(&ent.id) {
                            return None;
                        }
                        let b = if ent.body.is_empty() { cosmos.home } else { cosmos.find(&ent.body).unwrap_or(cosmos.home) };
                        let k = key_of(grids, sites, b, ent)?;
                        // on another body than the camera: far, whatever the numbers
                        if b != fb || far(&grid, eye, k, r, r_int, cam, ent, bounds, desired) { Some(k) } else { None }
                    })
                    .collect()
            })
        };
        // (swap_remove from the back: what moves in from the tail is looked at on the next pass)
        for (i, k) in far.into_iter().enumerate().rev() {
            if let Some(k) = k {
                let ent = c.entities.swap_remove(start + i);
                out.entry(k).or_default().push(ent);
            }
        }
    }
    let mut n = 0;
    let mut kept = vec![];
    for (k, mut ents) in out {
        // (what the architect's distance tiers hid only for now is put away as it really is)
        crate::architect::lod::true_look(&mut ents);
        n += ents.len();
        e.world.stats.entities_unloaded += ents.len() as u64;
        if e.world.store.is_live(k) {
            e.world.stats.cells_unloaded += 1;
            kept.extend(e.world.store.unload(k, ents, t));
        } else {
            for ent in ents {
                kept.extend(e.world.store.add(k, ent).err());
            }
        }
    }
    // (a cell whose file is out of order takes nothing: these stay live)
    n -= kept.len();
    e.scripts.ctx.borrow_mut().entities.extend(kept);
    n
}

/// Cells asked for and not live yet (screenshots and `settle` wait for them).
pub fn pending_loads(e: &Engine) -> usize {
    if e.settings.world_streaming { e.world.store.wanting().count() } else { 0 }
}

/// Called when a cell becomes live again, with the simulated days since it was last live (None: first visit
/// in this world) and its entities, before they join the live list: the catch-up simulation of a district nobody
/// watched. Every registered hook runs (`catchup.rs`: lifecycles are built in; NPC populations, traffic and the
/// like register their own), and the load is kept in a short list for `world_stats`.
pub fn on_cell_load(e: &mut Engine, cell: CellKey, elapsed_days: Option<f64>, ents: &mut Vec<Entity>) {
    catchup::run_hooks(e, cell, elapsed_days, ents);
    let r = &mut e.world.recent_loads;
    r.push((cell, elapsed_days));
    if r.len() > 16 {
        r.remove(0);
    }
}

/// Would a new entity go straight to the store (its cell is far from the camera)? Then it does not count
/// against the live entity limit.
pub fn would_store(e: &Engine, ent: &Entity) -> bool {
    if !e.settings.world_streaming || !streamable(ent, false, false) {
        return false;
    }
    let b = body_of(e, &ent.body);
    let Some(k) = key_of(&e.world.grids, &e.sites, b, ent) else { return false };
    let Some(grid) = e.world.grids.get(e.frame_body) else { return false };
    b != e.frame_body || far(grid, e.player.eye(), k, e.world.effective_radius.max(1.0), interior_radius(e), cam_xz(e), ent, &e.world.interior_bounds, &e.world.desired)
}

/// Place an entity (new, or taken out of the store and changed): into the store when its cell is far, else into
/// the live list.
pub fn place(e: &mut Engine, ent: Entity) {
    if would_store(e, &ent)
        && let Some(k) = entity_key(e, &ent) {
            if k.layer != 0 {
                grow_box(&mut e.world.interior_bounds, k, &ent);
            }
            if let Err(ent) = e.world.store.add(k, ent) {
                e.scripts.ctx.borrow_mut().entities.push(ent);
            }
            return;
        }
    e.scripts.ctx.borrow_mut().entities.push(ent);
}

/// An unloaded entity by id.
pub fn get(e: &Engine, id: u32) -> Option<Entity> {
    e.world.store.get(id)
}

/// Take an unloaded entity out of the store (to change it, or delete it).
pub fn take(e: &mut Engine, id: u32) -> Option<Entity> {
    let k = e.world.store.cell_of(id)?;
    e.world.store.edit(k, |v| v.iter().position(|x| x.id == id).map(|i| v.remove(i))).ok().flatten()
}

/// Delete unloaded entities by id; returns how many were found.
pub fn remove_ids(e: &mut Engine, ids: &HashSet<u32>) -> usize {
    remove_ids_if(e, ids, |_| true)
}

/// Delete the unloaded entities with these ids for which `pred` holds (ids from a list that may be out of date).
pub fn remove_ids_if(e: &mut Engine, ids: &HashSet<u32>, pred: impl Fn(&Entity) -> bool) -> usize {
    let mut by_cell: HashMap<CellKey, HashSet<u32>> = HashMap::new();
    for id in ids {
        if let Some(k) = e.world.store.cell_of(*id) {
            by_cell.entry(k).or_default().insert(*id);
        }
    }
    let mut n = 0;
    for (k, set) in by_cell {
        n += e.world.store.edit(k, |v| {
            let before = v.len();
            v.retain(|x| !set.contains(&x.id) || !pred(x));
            before - v.len()
        })
        .unwrap_or(0);
    }
    n
}

/// Delete the live and unloaded entities for which `pred` holds. `needle` is a text every one of them has in its
/// JSON (a tag, say): cells without it are not decoded.
pub fn remove_where(e: &mut Engine, needle: &str, pred: impl Fn(&Entity) -> bool) -> usize {
    let mut n = {
        let mut c = e.scripts.ctx.borrow_mut();
        let before = c.entities.len();
        c.entities.retain(|x| !pred(x));
        before - c.entities.len()
    };
    for k in e.world.store.cells_with(needle) {
        if e.world.store.read(k).is_ok_and(|v| v.iter().any(&pred)) {
            n += e.world.store.edit(k, |v| {
                let before = v.len();
                v.retain(|x| !pred(x));
                before - v.len()
            })
            .unwrap_or(0);
        }
    }
    n
}

/// Change unloaded entities in place, a cell at a time: `f` returns true for the ones it changed. Entities moved
/// into another cell are placed again. Returns the ids changed.
pub fn edit_stored(e: &mut Engine, ids: &HashSet<u32>, mut f: impl FnMut(&mut Entity) -> Result<bool, String>) -> Result<Vec<u32>, String> {
    let mut by_cell: HashMap<CellKey, Vec<u32>> = HashMap::new();
    for id in ids {
        if let Some(k) = e.world.store.cell_of(*id) {
            by_cell.entry(k).or_default().push(*id);
        }
    }
    let mut changed = vec![];
    let mut moved = vec![];
    let mut err = None;
    for (k, list) in by_cell {
        let set: HashSet<u32> = list.into_iter().collect();
        let grids = e.world.grids.clone();
        let (sites, cosmos) = (e.sites.clone(), &e.cosmos);
        let home = cosmos.home;
        let names: HashMap<String, usize> = cosmos.bodies.iter().enumerate().map(|(i, b)| (b.def.name.clone(), i)).collect();
        let done = e.world.store.edit(k, |v| {
            let mut i = 0;
            while i < v.len() {
                if set.contains(&v[i].id) && err.is_none() {
                    match f(&mut v[i]) {
                        Ok(true) => {
                            changed.push(v[i].id);
                            let b = if v[i].body.is_empty() { home } else { names.get(&v[i].body).copied().unwrap_or(home) };
                            if key_of(&grids, &sites, b, &v[i]) != Some(k) {
                                moved.push(v.remove(i));
                                continue;
                            }
                        }
                        Ok(false) => {}
                        Err(x) => err = Some(x),
                    }
                }
                i += 1;
            }
        });
        // (whatever went wrong, what has already left its cell is placed below)
        if let Err(x) = done {
            err = Some(x);
        }
        if err.is_some() {
            break;
        }
    }
    for ent in moved {
        place(e, ent);
    }
    match err {
        Some(x) => Err(x),
        None => Ok(changed),
    }
}

/// After `load_scene`: a scene that brought its own entities starts a new store, and the far ones go to it at
/// once (a save of a big world does not have to fit the live list); cell visits come from the `world` section.
pub fn after_load(e: &mut Engine, world: Option<&Value>, entities_replaced: bool) {
    if entities_replaced {
        e.world.store.clear();
        e.world.scan_dirty = true;
        e.world.scan_active = false;
        e.world.prev_eye = None;
        e.world.velocity = DVec3::ZERO;
        e.world.desired_at.2 = 0;
        e.world.effective_radius = 0.0;
        e.world.recent_loads.clear();
        e.world.interior_bounds.clear();
    }
    rebuild_grids(e);
    let mut visits = vec![];
    if let Some(cells) = world.and_then(|w| w.get("cells")).and_then(|c| c.as_array())
        && world.and_then(|w| w.get("cell_size")).and_then(|c| c.as_f64()).is_some_and(|c| (c - e.settings.cell_size as f64).abs() < 1e-3) {
            for c in cells {
                let body = c["body"].as_str().unwrap_or("");
                let Some(b) = (if body.is_empty() { Some(e.cosmos.home) } else { e.cosmos.find(body) }) else { continue };
                let num = |k: &str| c[k].as_u64();
                let (Some(face), Some(i), Some(j)) = (num("face"), num("i"), num("j")) else { continue };
                let Ok(t) = serde_json::from_value::<SimTime>(c["last_visit"].clone()) else { continue };
                let k = CellKey { body: b as u16, layer: num("layer").unwrap_or(0) as u8, face: face as u8, i: i as u32, j: j as u32 };
                e.world.store.set_last_visit(k, t);
                visits.push((k, t));
            }
        }
    if entities_replaced && e.settings.world_streaming {
        // work out what is near and put the rest away now, not over the next frames
        tick(e, 0.0);
        let len = e.scripts.ctx.borrow().entities.len();
        scan(e, 0, len);
        e.world.scan_active = false;
        // (putting a cell away stamps it with the current time; the save's visits are the true ones, so that a
        // cell coming back is caught up on the days since it was really last seen)
        for (k, t) in visits {
            e.world.store.set_last_visit(k, t);
        }
    }
    let max = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).max().unwrap_or(0).max(e.world.store.max_id);
    let mut c = e.scripts.ctx.borrow_mut();
    c.next_id = c.next_id.max(max);
}

/// The `world` section of a scene: the cell size and every cell's last visit (cells live now are being visited).
pub fn save_json(e: &Engine) -> Value {
    let t = now(e);
    let fb = e.frame_body;
    let mut cells: Vec<(CellKey, SimTime)> = e.world.store.cells.iter().filter_map(|(k, c)| c.last_visit.map(|v| (*k, if c.live && e.world.desired.contains_key(k) { t } else { v }))).collect();
    for k in e.world.desired.keys() {
        if !e.world.store.cells.contains_key(k) {
            cells.push((*k, t));
        }
    }
    cells.sort_by_key(|c| c.0);
    let name = |b: u16| if b as usize == e.cosmos.home { String::new() } else { e.cosmos.bodies.get(b as usize).map(|x| x.def.name.clone()).unwrap_or_default() };
    let _ = fb;
    json!({
        "cell_size": e.settings.cell_size,
        "cells": cells.iter().map(|(k, v)| json!({"body": name(k.body), "layer": k.layer, "face": k.face, "i": k.i, "j": k.j, "last_visit": v})).collect::<Vec<_>>(),
    })
}

/// Text of a scene or save file: pretty for people to read, but compact once it lists many entities (a city's
/// 50,000 parts would be twice the size indented, for nobody to read).
pub fn file_text(v: &Value) -> Result<String, String> {
    let n = v.get("entities").or_else(|| v.get("scene").and_then(|s| s.get("entities"))).and_then(|a| a.as_array()).map(|a| a.len()).unwrap_or(0);
    if n > snapshot::PRETTY_ENTITIES { serde_json::to_string(v) } else { serde_json::to_string_pretty(v) }.map_err(|e| e.to_string())
}

/// Every entity, live and stored, sorted by id. Cells that cannot be read are left out (and logged).
pub fn all_entities(e: &Engine) -> Vec<Entity> {
    let (v, failed) = every_entity(e);
    for (k, x) in failed {
        log::error!("world store: cell {k}: {x}");
    }
    v
}

fn every_entity(e: &Engine) -> (Vec<Entity>, Vec<(CellKey, String)>) {
    let mut v = e.scripts.ctx.borrow().entities.clone();
    let (stored, failed) = e.world.store.all_entities();
    v.extend(stored);
    v.sort_by_key(|x| x.id);
    (v, failed)
}

/// The entities a scene lists: all of them, as they really are (without the run-time stand-ins, and shown again
/// where a distance tier hides them), or an error: a save made without a cell would lose it for good.
pub fn scene_entities(e: &Engine) -> Result<Vec<Entity>, String> {
    let (stored, failed) = e.world.store.all_entities();
    if let Some((k, x)) = failed.into_iter().next() {
        return Err(unreadable((k, x)));
    }
    // (the stored ones were put away as they really are)
    let mut v = live_scene_entities(e);
    v.extend(stored);
    v.sort_by_key(|x| x.id);
    Ok(v)
}

fn unreadable((k, why): (CellKey, String)) -> String {
    format!("not saved: a part of the world cannot be read back (cell {k}: {why}), and a save without it would lose it")
}

fn live_scene_entities(e: &Engine) -> Vec<Entity> {
    let mut v: Vec<Entity> = e.scripts.ctx.borrow().entities.iter().filter(|x| !x.tags.iter().any(|t| t == "lod_transient" || t == crate::character::BODY_TAG)).cloned().collect();
    crate::architect::lod::true_look(&mut v);
    for x in v.iter_mut() {
        x.sanitize();
    }
    v
}

/// The `world` section of `get_state` and the result of `world_stats`.
pub fn stats_json(e: &Engine) -> Value {
    let w = &e.world;
    let s = &w.store;
    let stored_cells = s.cells.values().filter(|c| !c.live && c.count > 0).count();
    let live_cells = w.desired.keys().filter(|k| s.is_live(**k)).count();
    let pending = s.wanting().count();
    let fb = e.frame_body;
    json!({
        "enabled": e.settings.world_streaming,
        "cell_size": w.grids.get(fb).map(|g| g.cell_size()),
        "radius": w.grids.get(fb).map(|g| base_radius(e, g.cell_size())),
        "effective_radius": w.effective_radius,
        "budget_limited": w.budget_limited,
        "live_entity_budget": e.settings.live_entity_budget,
        "live_entities": e.scripts.ctx.borrow().entities.len(),
        "stored_entities": s.stored_entities(),
        "live_cells": live_cells,
        "stored_cells": stored_cells,
        "pending_loads": pending,
        "jobs_in_flight": s.pending(),
        "ram_bytes": s.ram_bytes(),
        "disk_bytes": s.disk_bytes(),
        "world_memory_mb": e.settings.world_memory_mb,
        "spilled": s.spills,
        "read_back": s.unspills,
        "camera_speed": w.velocity.length(),
        "lookahead_m": w.velocity.length() * e.settings.stream_lookahead_s as f64,
        "stats": w.stats,
        "interior_radius": e.settings.interior_radius,
        "interior_cells": w.interior_bounds.len(),
        "interior_cells_live": w.interior_bounds.keys().filter(|k| s.is_live(**k)).count(),
        "catch_up_hooks": w.catch_up.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>(),
        "recent_loads": w.recent_loads.iter().map(|(k, d)| json!({"cell": k.to_string(), "elapsed_days": d})).collect::<Vec<_>>(),
        "errors": s.errors.iter().rev().take(5).collect::<Vec<_>>(),
        "cache_dir": s.dir.display().to_string(),
    })
}

/// `world_cells`: the cells around a point with their state and counts.
pub fn cells_json(e: &mut Engine, p: &Value) -> Result<Value, String> {
    rebuild_grids(e);
    let fb = e.frame_body;
    let grid = *e.world.grids.get(fb).ok_or("no cell grid yet")?;
    let site = e.sites[fb];
    let cam = site.to_local(e.player.pos);
    let x = p["x"].as_f64().unwrap_or(cam.x);
    let z = p["z"].as_f64().unwrap_or(cam.z);
    let radius = p["radius"].as_f64().unwrap_or(e.world.effective_radius.max(500.0) * HYSTERESIS).min(20_000.0);
    let state = p["state"].as_str();
    let limit = p["limit"].as_u64().unwrap_or(200) as usize;
    let centre = site.dir(x, z);
    // live entities per cell, in one pass
    let mut live: HashMap<CellKey, u32> = HashMap::new();
    for ent in e.scripts.ctx.borrow().entities.iter() {
        if let Some(k) = entity_key(e, ent) {
            *live.entry(k).or_default() += 1;
        }
    }
    let mut out = vec![];
    let mut total = 0;
    let near = grid.within(centre, radius);
    // (the interior layers of those cells too: one per building, see interior_layer)
    let mut by_place: HashMap<(u16, u8, u32, u32), Vec<CellKey>> = HashMap::new();
    for k in e.world.interior_bounds.keys().chain(e.world.store.cells.keys()).filter(|k| k.layer != 0) {
        let v = by_place.entry((k.body, k.face, k.i, k.j)).or_default();
        if !v.contains(k) {
            v.push(*k);
        }
    }
    let both: Vec<(CellKey, f64)> = near.iter().flat_map(|(k, d)| std::iter::once((*k, *d)).chain(by_place.get(&(k.body, k.face, k.i, k.j)).into_iter().flatten().map(|k1| (*k1, *d)))).collect();
    for (k, d) in both {
        let rec = e.world.store.cells.get(&k);
        let st = rec.map(|c| c.state()).unwrap_or("live");
        let n_live = live.get(&k).copied().unwrap_or(0);
        let stored = rec.map(|c| c.count).unwrap_or(0);
        if n_live == 0 && stored == 0 && rec.is_none_or(|c| c.last_visit.is_none()) && p["all"].as_bool() != Some(true) {
            continue;
        }
        if state.is_some_and(|s| s != st) {
            continue;
        }
        total += 1;
        if out.len() >= limit {
            continue;
        }
        let c = site.to_local(grid.center(k) * grid.radius);
        out.push(json!({
            "cell": k.to_string(), "layer": k.layer, "face": k.face, "i": k.i, "j": k.j, "center": [c.x.round(), c.z.round()], "distance": d.round(),
            "state": st, "live_entities": n_live, "stored_entities": stored,
            "ram_bytes": rec.map(|c| c.ram_bytes()).unwrap_or(0), "disk_bytes": rec.map(|c| c.disk_bytes()).unwrap_or(0),
            "last_visit": rec.and_then(|c| c.last_visit), "wanted": e.world.desired.contains_key(&k),
        }));
    }
    Ok(json!({"center": [x, z], "radius": radius, "cell_size": grid.cell_size(), "total": total, "returned": out.len(), "cells": out,
              "note": "only cells with entities or a recorded visit are listed (all: true lists every cell). state: live, loading, ready, unloading, ram, disk, empty."}))
}

pub fn console(e: &mut Engine, args: &[&str]) -> Result<String, String> {
    match args.first().copied() {
        Some("on") | Some("off") => {
            let old = e.settings.clone();
            e.settings.world_streaming = args[0] == "on";
            e.apply_settings_change(&old);
            Ok(format!("world streaming {}", args[0]))
        }
        None | Some("stats") => {
            let s = stats_json(e);
            Ok(format!(
                "world streaming {}: {} live entities, {} stored in {} cells ({:.1} MB RAM, {:.1} MB disk), radius {:.0} m{}, {} loads pending, camera {:.0} m/s",
                if s["enabled"].as_bool() == Some(true) { "on" } else { "off" },
                s["live_entities"], s["stored_entities"], s["stored_cells"],
                s["ram_bytes"].as_f64().unwrap_or(0.0) / 1048576.0, s["disk_bytes"].as_f64().unwrap_or(0.0) / 1048576.0,
                s["effective_radius"].as_f64().unwrap_or(0.0), if s["budget_limited"].as_bool() == Some(true) { " (limited by live_entity_budget)" } else { "" },
                s["pending_loads"], s["camera_speed"].as_f64().unwrap_or(0.0)
            ))
        }
        Some(x) => Err(format!("world: unknown option '{x}' (world, world on, world off)")),
    }
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, int, num, string, Tool};
    vec![
        Tool::new("world_stats", "world streaming", "World streaming in numbers: live and stored entities and cells, RAM and disk used by unloaded cells, loads in flight, the live radius in use (and whether the live entity budget limits it), camera speed and look-ahead. The same as get_state's world section.")
            .returns("{enabled, live_entities, stored_entities, live_cells, stored_cells, ram_bytes, disk_bytes, pending_loads, effective_radius, budget_limited, ...}")
            .run(|e, _| Ok(stats_json(e))),
        Tool::new("world_cells", "world streaming", "The world cells (about cell_size metres across) around a point, nearest first, with their state (live, loading, ram, disk...), live and stored entity counts, bytes and last visit.")
            .param(num("x", "Centre X (default: the camera)."))
            .param(num("z", "Centre Z (default: the camera)."))
            .param(num("radius", "Metres around the centre (default 1.25 x the live radius, at most 20000).").range(0.0, 20_000.0))
            .param(string("state", "Only cells in this state.").choices(&["live", "loading", "ready", "unloading", "ram", "disk", "empty"]))
            .param(boolean("all", "Also list cells with nothing in them."))
            .param(int("limit", "Most cells to return (default 200).").range(1.0, 10_000.0))
            .returns("{center, radius, cell_size, total, cells: [{cell, center, distance, state, live_entities, stored_entities, ram_bytes, disk_bytes, last_visit, wanted}]}")
            .run(cells_json),
    ]
    .into_iter()
    .chain(catchup::tools())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_policy() {
        let plain = Entity::default();
        assert!(streamable(&plain, false, false), "static entities stream");
        assert!(!streamable(&plain, true, false), "NPCs with behaviour stay live");
        let scripted = Entity { script: "fn update(dt) {}".into(), ..Default::default() };
        assert!(!streamable(&scripted, false, false), "scripts expect to run");
        let dynamic = Entity { dynamic: true, ..Default::default() };
        assert!(!streamable(&dynamic, false, false) && streamable(&dynamic, false, true), "dynamic only when asleep");
        assert!(!streamable(&Entity { stream: Some(false), ..Default::default() }, false, false));
        assert!(streamable(&Entity { stream: Some(true), ..scripted.clone() }, false, false));
        assert!(!streamable(&Entity { stream: Some(true), ..Default::default() }, true, false), "an NPC agent wins");
        // the field is left out of saves unless set
        assert!(serde_json::to_value(&plain).unwrap().get("stream").is_none());
        let e: Entity = serde_json::from_value(json!({"id": 1, "name": "a", "mesh": "cube", "position": [0, 0, 0], "rotation": [0, 0, 0], "scale": [1, 1, 1], "color": [1, 1, 1], "emissive": 0, "snap_to_ground": false, "script": "", "tags": [], "data": null, "collider": true, "stream": false})).unwrap();
        assert_eq!(e.stream, Some(false));
        let mut t = Entity { stream: Some(true), ..Default::default() };
        assert!(streamable(&t, false, true));
        t.tags.push("lod_transient".into());
        assert!(!streamable(&t, false, true), "run-time stand-ins stay with their owner");
        // (stored, it would be missed and made again every frame, wherever the player is far from the site's origin)
        let body = crate::character::body_entity("a.glb", [1.0; 3], "Terra".into(), glam::Vec3::new(3000.0, 50.0, 0.0));
        assert!(!streamable(&body, false, true), "the player's body stays live");
        assert_eq!(body.position, [3000.0, 50.0, 0.0], "and starts where the player is");
    }

    #[test]
    fn folders_of_dead_engines_are_removed() {
        let root = std::env::temp_dir().join(format!("autbot-world-clean-{}", std::process::id()));
        // (no system hands out process ids this high)
        let (dead, alive, other) = (root.join("w4000000000"), root.join("w1"), root.join("keep"));
        for d in [&dead, &alive, &other] {
            std::fs::create_dir_all(d).unwrap();
        }
        clean_old_folders(&root);
        assert!(other.exists(), "only the engine's own folders are touched");
        if cfg!(unix) {
            assert!(alive.exists(), "process 1 always runs");
        }
        if process_gone(4_000_000_000) {
            assert!(!dead.exists());
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_parent_stays_with_its_children() {
        let v = [Entity { id: 1, ..Default::default() }, Entity { id: 2, parent: 1, ..Default::default() }, Entity { id: 3, ..Default::default() }];
        assert_eq!(parents_of(&v), HashSet::from([1]));
    }

    #[test]
    fn entities_far_away_land_in_far_cells() {
        // an entity's cell comes from its site position, through the site's map onto the sphere
        let site = crate::universe::Site::new(0, 320_000.0, 10.0, 20.0);
        let grid = CellGrid::new(0, 320_000.0, 256.0);
        let near = Entity { position: [10.0, 0.0, 10.0], ..Default::default() };
        let far = Entity { position: [10_000.0, 0.0, -3000.0], ..Default::default() };
        let (kn, kf) = (key_of(&[grid], &[site], 0, &near).unwrap(), key_of(&[grid], &[site], 0, &far).unwrap());
        assert_eq!(kn, grid.key_of(site.up));
        let d = grid.arc(grid.center(kn), grid.center(kf));
        assert!((d - (10_000f64.hypot(3000.0))).abs() < 400.0, "{d}");
    }

    #[test]
    fn interiors_have_their_own_layer() {
        let site = crate::universe::Site::new(0, 320_000.0, 10.0, 20.0);
        let grid = CellGrid::new(0, 320_000.0, 256.0);
        let wall = Entity { position: [40.0, 0.0, 30.0], ..Default::default() };
        let chair = Entity { interior: "inn".into(), ..wall.clone() };
        let (kw, kc) = (key_of(&[grid], &[site], 0, &wall).unwrap(), key_of(&[grid], &[site], 0, &chair).unwrap());
        assert_eq!(kw.layer, 0);
        assert_eq!(kc.layer, interior_layer("inn"));
        assert!(kc.layer >= 1);
        assert_eq!((kc.face, kc.i, kc.j), (kw.face, kw.i, kw.j), "same place, other layer");
        // one layer per building (nearly always): 200 names spread over the 255 layers
        let layers: HashSet<u8> = (0..200).map(|i| interior_layer(&format!("b{i}"))).collect();
        assert!(layers.len() > 120 && !layers.contains(&0), "{}", layers.len());
        assert_eq!(interior_layer("b7"), interior_layer("b7"));
        assert_ne!(kc.to_string(), kw.to_string());
        // the field is left out of saves unless set, and survives a store round trip
        assert!(serde_json::to_value(&wall).unwrap().get("interior").is_none());
        assert_eq!(store::decode(&store::encode(std::slice::from_ref(&chair))).0[0].interior, "inn");
    }

    #[test]
    fn interiors_load_near_their_building_only() {
        let site = crate::universe::Site::new(0, 320_000.0, 10.0, 20.0);
        let grid = CellGrid::new(0, 320_000.0, 256.0);
        let parts: Vec<Entity> = (0..20).map(|i| Entity { interior: "inn".into(), position: [100.0 + i as f32, 1.0, 100.0], ..Default::default() }).collect();
        let mut bounds = HashMap::new();
        let k = key_of(&[grid], &[site], 0, &parts[0]).unwrap();
        for p in &parts {
            grow_box(&mut bounds, key_of(&[grid], &[site], 0, p).unwrap(), p);
        }
        let b = bounds[&k];
        assert!(b[0] <= 99.6 && b[2] >= 119.4, "{b:?}");
        // 50 m from the building: wanted; 150 m away (same surface cell or not): not; on another body: not
        assert!(interior_desired(0, 60.0, 70.0, 80.0, &bounds).iter().any(|(kk, _)| *kk == k));
        assert!(interior_desired(0, 110.0, -60.0, 80.0, &bounds).is_empty());
        assert!(interior_desired(1, 100.0, 100.0, 80.0, &bounds).is_empty());
        // another building's interior in the same surface cell, 100 m on, is a cell of its own
        let other = Entity { interior: "smithy".into(), position: [200.0, 1.0, 100.0], ..Default::default() };
        let ko = key_of(&[grid], &[site], 0, &other).unwrap();
        grow_box(&mut bounds, ko, &other);
        assert_ne!(ko, k);
        let near_inn: Vec<CellKey> = interior_desired(0, 60.0, 70.0, 80.0, &bounds).into_iter().map(|x| x.0).collect();
        assert_eq!(near_inn, vec![k], "only the inn's interior");
        // unload with hysteresis: kept at 90 m, put away past 100 m
        let d = HashMap::new();
        let cam = |x: f64, z: f64| (site.dir(x, z) * grid.radius, (x, z));
        let (eye, c) = cam(110.0, 10.0);
        assert!(!far(&grid, eye, k, 1500.0, 80.0, c, &parts[0], &bounds, &d), "90 m: between the radii");
        let (eye, c) = cam(110.0, -10.0);
        assert!(far(&grid, eye, k, 1500.0, 80.0, c, &parts[0], &bounds, &d), "110 m: beyond 1.25 x 80");
        // a surface cell at the same distance stays: the surface radius is 1500 m
        let surface = CellKey { layer: 0, ..k };
        assert!(!far(&grid, eye, surface, 1500.0, 80.0, c, &Entity::default(), &bounds, &d));
        assert_eq!(box_distance(&[0.0, 0.0, 10.0, 10.0], 5.0, 5.0), 0.0);
        assert_eq!(box_distance(&[0.0, 0.0, 10.0, 10.0], 13.0, 14.0), 5.0);
    }

    #[test]
    fn a_stored_cell_is_caught_up_as_it_loads() {
        use lifecycle::{Library, Lifecycle, Look};
        let dir = std::env::temp_dir().join(format!("autbot-catchup-test-{}", std::process::id()));
        let mut s = store::Store::new(dir);
        let key = CellKey { body: 0, layer: 0, face: 2, i: 5, j: 5 };
        let mut shop = Entity { id: 1, color: [0.7, 0.1, 0.1], ..Default::default() };
        shop.lifecycle = Some(Box::new(Lifecycle { preset: "storefront".into(), state: "damaged".into(), since: 1.25, original: Some(Look::of(&shop)), ..Default::default() }));
        let mut litter = Entity { id: 2, ..Default::default() };
        litter.lifecycle = Some(Box::new(Lifecycle { preset: "litter".into(), state: "present".into(), since: 1.25, ..Default::default() }));
        let plain = Entity { id: 3, ..Default::default() };
        // the camera leaves at day 1.5 (the shop has just been damaged) and comes back three days later
        let left = SimTime { day: 1.0, time: 12.0 };
        s.unload(key, vec![shop.clone(), litter.clone(), plain], left);
        s.pump(u64::MAX, true);
        // read while unloaded: what get_entity reports (computed on a copy; the store keeps the old state)
        let mut peek = s.get(1).unwrap();
        lifecycle::update(&mut peek, 4.5, Library::get());
        assert_eq!(peek.lifecycle.as_ref().unwrap().state, "repairing");
        assert_eq!(s.get(1).unwrap().lifecycle.as_ref().unwrap().state, "damaged");
        s.request_load(key);
        s.pump(u64::MAX, true);
        let (mut ents, last) = s.take_live(key).unwrap();
        let back = SimTime { day: 4.0, time: 12.0 };
        assert_eq!(back.days() - last.unwrap().days(), 3.0, "elapsed days from the recorded visit");
        let r = lifecycle::catch_up(&mut ents, back.days(), Library::get());
        assert_eq!(r.removed, vec![2], "the litter was swept up");
        let shop_now = ents.iter().find(|e| e.id == 1).unwrap();
        assert_eq!(shop_now.lifecycle.as_ref().unwrap().state, "repairing", "boarded at 1.75, repairs from 3.75");
        assert_eq!(shop_now.lifecycle.as_ref().unwrap().since, 3.75);
        assert!(shop_now.tags.contains(&"scaffolding".to_string()));
        assert_eq!(ents.len(), 2);
        // the same as watching it all along
        let mut watched = shop.clone();
        let mut t: f64 = 1.5;
        while t < 4.5 {
            t += 0.01;
            lifecycle::update(&mut watched, t.min(4.5), Library::get());
        }
        assert_eq!(serde_json::to_value(&watched).unwrap(), serde_json::to_value(shop_now).unwrap());
    }
}
