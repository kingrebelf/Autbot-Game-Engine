//! Autbot Studio: the visual editor inside the engine window.
//!
//! The engine's own renderer is the viewport; the panels (scene tree, inspector, assets, console, history,
//! validation, world settings, a top view) and the 3D overlays (selection boxes, gizmos, grid, colliders) are drawn
//! over it with egui. Every edit the Studio makes goes through `crate::tools::call` by tool name, exactly as an
//! agent would make it, so it is journaled for undo and agents and people edit the same world the same way.
//!
//! - `math.rs`: camera rays, projection, picking, gizmo math (pure, tested).
//! - `tree.rs`: the hierarchy panel's tree (pure, tested).
//! - `inspector.rs`: entity fields <-> `update_entity` parameters (pure, tested).
//! - `recipes.rs`: what the Create panel can make, as data: the tool, the dials and how it is placed (pure, tested).
//! - `forms.rs`: a form for any engine tool, made from the registry, and the search behind Ctrl+K (pure, tested).
//! - `chrome.rs`: colours, fonts, icons and small widgets.
//! - `panels.rs`: menus, Create, missions, settings, dialogs and "Find anything".
//! - `gui.rs`: the window's layout, the scene tree, the inspector and the 3D view. Like `panels.rs` it only
//!   reads a `View` and returns `Action`s.
//! - `host.rs`: egui on the window (winit events in, wgpu drawing out).
//! - `remote.rs`: the tool `studio_ui`, the same panels without a window: click by label, type, take a picture.
//! - `files.rs`: which scene is open, unsaved changes, new, open, save and the recovery copy.
//! - this file: the Studio state kept on the engine, the agent tools `studio` / `studio_state`, gathering the
//!   `View` from the engine and carrying out the `Action`s.

pub mod chrome;
pub mod files;
pub mod forms;
pub mod gui;
pub mod host;
pub mod inspector;
pub mod math;
pub mod panels;
pub mod recipes;
pub mod remote;
pub mod tree;

use crate::engine::Engine;
use crate::player::Mode;
use glam::DVec3;
use files::RECOVERY;
use gui::{Action, Issue, Opts, View, Wants};
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tree::Node;

/// The player (camera) as it was, to put back.
#[derive(Clone, Debug)]
struct Saved {
    pos: DVec3,
    heading: DVec3,
    pitch: f32,
    mode: Mode,
    view: String,
}

impl Saved {
    fn of(e: &Engine) -> Saved {
        Saved { pos: e.player.pos, heading: e.player.heading, pitch: e.player.pitch, mode: e.player.mode, view: e.settings.view.clone() }
    }
    fn restore(&self, e: &mut Engine) {
        e.player.pos = self.pos;
        e.player.vel = DVec3::ZERO;
        e.player.heading = self.heading;
        e.player.pitch = self.pitch;
        e.player.mode = self.mode;
        e.player.reorient();
        e.settings.view = self.view.clone();
    }
}

/// A dynamic entity's (id, position, rotation, velocity), kept during the physics preview.
type Kept = (u32, [f32; 3], [f32; 3], [f32; 3]);

/// One step of the Studio's own history, used only when the engine has no journal (`undo` tool): the entities
/// touched, as JSON before and after (None = did not exist).
#[derive(Clone, Debug)]
struct Step {
    label: String,
    before: Vec<(u32, Option<Value>)>,
    after: Vec<(u32, Option<Value>)>,
}

#[derive(Default)]
struct LocalHistory {
    done: Vec<Step>,
    undone: Vec<Step>,
}

const MAX_LOCAL_STEPS: usize = 200;

/// The Studio's state, kept on the engine so agents can drive it (`studio`, `studio_state`) with or without a window.
#[derive(Default)]
pub struct Studio {
    pub open: bool,
    /// Play-in-editor: the panels are hidden and the player has control; Esc comes back.
    pub play: bool,
    /// A window is showing the Studio (false in headless runs: the state still works for agents).
    pub window: bool,
    pub selection: Vec<u32>,
    pub opts: Opts,
    saved: Option<Saved>,
    editor_cam: Option<Saved>,
    play_paused: bool,
    /// Dynamic entities before the physics preview started (id, position, rotation, velocity), and the pause state.
    preview: Option<(Vec<Kept>, bool)>,
    toasts: Vec<(String, f64)>,
    nodes: Arc<Vec<Node>>,
    nodes_at: f64,
    nodes_dirty: bool,
    bounds: HashMap<String, (DVec3, DVec3)>,
    lint: Option<(String, Value)>,
    issues: Vec<Issue>,
    raw_issues: Value,
    assets: Vec<String>,
    history: (f64, Vec<String>),
    local: LocalHistory,
    sel_poll: f64,
    /// Entities near the camera as last gathered: (when, how long it took, the boxes, how many were left out).
    items: (Option<std::time::Instant>, f32, Arc<Vec<gui::Item>>, usize),
    grid: Option<gui::Grid>,
    grid_edits: usize,
    /// The scene file the world came from or was saved to, and the journal's number when that was true.
    pub scene: Option<String>,
    pub saved_seq: u64,
    autosave_at: f64,
    autosave_seq: u64,
    pub port: Option<u16>,
    job: Option<(String, Action, u8)>,
    form_result: Option<Result<String, String>>,
    clipboard: Vec<u32>,
    choices: Arc<recipes::Choices>,
    plans: Vec<gui::PlanRow>,
    scenes: Arc<Vec<String>>,
    prefabs: Arc<Vec<String>>,
    files_at: f64,
    settings: (f64, Value),
    remote: Option<Box<remote::Offscreen>>,
}

/// Whether the engine journals edits (the editor core's `undo` exists).
fn journal() -> bool {
    crate::tools::find("undo").is_some()
}

fn has(tool: &str) -> bool {
    crate::tools::find(tool).is_some()
}

/// Call a tool by name, as an agent would. A tool missing from this build is a plain error.
pub fn call(e: &mut Engine, tool: &str, mut p: Value) -> Result<Value, String> {
    if !has(tool) {
        return Err(format!("'{tool}' is not in this build of the engine"));
    }
    if journal() && p.is_object() {
        // the editor core records who made each change
        p["_agent"] = json!("studio");
    }
    crate::tools::call(e, tool, &p).map_err(|er| er.message)
}

pub fn toast(e: &mut Engine, text: impl Into<String>) {
    let t = text.into();
    e.console.print(format!("studio: {t}"));
    let until = e.time + 4.0;
    e.studio.toasts.push((t, until));
    if e.studio.toasts.len() > 8 {
        e.studio.toasts.remove(0);
    }
}

fn entity_json(e: &Engine, id: u32) -> Option<Value> {
    e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).and_then(|x| serde_json::to_value(x).ok())
}

fn ids_of(v: &Value) -> Vec<u32> {
    v.as_array().map(|a| a.iter().filter_map(|x| x.as_u64().map(|x| x as u32)).collect()).unwrap_or_default()
}

/// New entity ids in a tool result: `id`, `ids`, `new_ids`, or `entities[].id`.
fn result_ids(v: &Value) -> Vec<u32> {
    if let Some(id) = v.get("id").and_then(Value::as_u64) {
        return vec![id as u32];
    }
    for k in ["new_ids", "ids", "spawned"] {
        let ids = ids_of(&v[k]);
        if !ids.is_empty() {
            return ids;
        }
    }
    v["entities"].as_array().map(|a| a.iter().filter_map(|x| x["id"].as_u64().map(|i| i as u32)).collect()).unwrap_or_default()
}

// ------------------------------------------------------------------ opening, closing, playing

pub fn set_open(e: &mut Engine, on: bool) {
    if on == e.studio.open {
        return;
    }
    if on {
        e.studio.saved = Some(Saved::of(e));
        e.player.mode = Mode::Noclip;
        e.player.vel = DVec3::ZERO;
        e.settings.view = "first".into();
        e.input = Default::default();
        e.studio.nodes_dirty = true;
        e.studio.open = true;
    } else {
        if e.studio.play {
            set_play(e, false);
        }
        if e.studio.preview.is_some() {
            set_physics_preview(e, false);
        }
        if let Some(s) = e.studio.saved.take() {
            s.restore(e);
        }
        e.studio.open = false;
    }
    let now = e.time;
    e.agent.emit(now, "studio", json!({"open": on}));
}

pub fn set_play(e: &mut Engine, on: bool) {
    if !e.studio.open || on == e.studio.play {
        return;
    }
    if on {
        e.studio.editor_cam = Some(Saved::of(e));
        e.studio.play_paused = e.agent.paused;
        // the player starts on the ground under the editor camera, in the game's own view
        let l = e.player_local();
        let g = e.ground(l.x as f32, l.z as f32) as f64;
        let yaw = e.yaw_deg();
        e.set_player_local(l.x, g.max(e.water_level_at(l.x as f32, l.z as f32) as f64), l.z);
        e.set_yaw_deg(yaw);
        e.player.pitch = 0.0;
        e.player.mode = e.studio.saved.as_ref().map(|s| if s.mode == Mode::Orbit { Mode::Walk } else { s.mode }).unwrap_or(Mode::Walk);
        if e.player.mode == Mode::Noclip {
            e.player.mode = Mode::Walk;
        }
        e.settings.view = e.studio.saved.as_ref().map(|s| s.view.clone()).unwrap_or_else(|| "first".into());
        e.agent.paused = false;
        e.studio.play = true;
    } else {
        e.studio.play = false;
        e.input = Default::default();
        if let Some(s) = e.studio.editor_cam.take() {
            s.restore(e);
        }
        e.player.mode = Mode::Noclip;
        e.settings.view = "first".into();
        e.agent.paused = e.studio.play_paused;
    }
    let now = e.time;
    e.agent.emit(now, "studio", json!({"open": true, "play": on}));
}

pub fn set_physics_preview(e: &mut Engine, on: bool) {
    if on == e.studio.preview.is_some() {
        return;
    }
    if on {
        let snap: Vec<_> = e.scripts.ctx.borrow().entities.iter().filter(|x| x.dynamic).map(|x| (x.id, x.position, x.rotation, x.velocity)).collect();
        let n = snap.len();
        e.studio.preview = Some((snap, e.agent.paused));
        e.agent.paused = false;
        toast(e, format!("physics preview: {} run; turn it off to put them back", if n == 1 { "1 dynamic entity".to_string() } else { format!("{n} dynamic entities") }));
    } else if let Some((snap, paused)) = e.studio.preview.take() {
        {
            let mut c = e.scripts.ctx.borrow_mut();
            for (id, p, r, v) in &snap {
                if let Some(x) = c.entities.iter_mut().find(|x| x.id == *id) {
                    x.position = *p;
                    x.rotation = *r;
                    x.velocity = *v;
                }
            }
        }
        for (id, ..) in &snap {
            e.wake_entity(*id);
        }
        e.agent.paused = paused;
    }
}

/// The Studio takes the keyboard and mouse (open and not playing).
pub fn active(e: &Engine) -> bool {
    e.studio.open && !e.studio.play
}

// ------------------------------------------------------------------ camera

/// The camera in the site frame: (eye, forward, up).
pub fn camera(e: &Engine) -> (DVec3, DVec3, DVec3) {
    let site = e.site();
    let eye = e.player.eye();
    let (ex, up, ez) = site.axes_at(eye);
    let l = |v: DVec3| DVec3::new(v.dot(ex), v.dot(up), v.dot(ez));
    (site.to_local(eye), l(e.player.forward()).normalize_or(DVec3::NEG_Z), l(e.player.up).normalize_or(DVec3::Y))
}

/// Put the camera's eye at a site-frame point, looking at another.
fn put_eye(e: &mut Engine, eye: DVec3, look: DVec3) {
    let site = e.site();
    let eb = site.to_body(eye);
    let up = eb.normalize();
    e.player.pos = eb - up * e.player.eye_height as f64;
    e.player.vel = DVec3::ZERO;
    e.player.up = up;
    e.player.reorient();
    e.player.look_at(site.to_body(look));
}

fn fly(e: &mut Engine, mv: DVec3, yaw: f64, pitch: f64) {
    let p = &mut e.player;
    let (f, r, u) = (p.forward(), p.right(), p.up);
    p.pos += r * mv.x + u * mv.y + f * mv.z;
    p.vel = DVec3::ZERO;
    p.reorient();
    if yaw != 0.0 || pitch != 0.0 {
        p.turn(yaw as f32, pitch as f32);
    }
}

fn frame_ids(e: &mut Engine, ids: &[u32]) {
    let v = items(e, Some(ids)).0;
    if v.is_empty() {
        return;
    }
    let mut lo = DVec3::splat(f64::INFINITY);
    let mut hi = DVec3::splat(f64::NEG_INFINITY);
    for it in &v {
        for c in it.obb.corners() {
            lo = lo.min(c);
            hi = hi.max(c);
        }
    }
    let centre = (lo + hi) * 0.5;
    let r = ((hi - lo) * 0.5).length();
    frame_point(e, centre, r);
}

fn frame_point(e: &mut Engine, centre: DVec3, r: f64) {
    let (_, fwd, _) = camera(e);
    let d = math::frame_distance(r, (e.settings.fov as f64).to_radians());
    // never look from below the ground, and not straight down
    let mut f = fwd;
    if f.y > -0.2 {
        f = DVec3::new(f.x, -0.35, f.z).normalize_or(DVec3::new(0.0, -0.35, -1.0).normalize());
    }
    put_eye(e, centre - f * d, centre);
}

// ------------------------------------------------------------------ gathering the view

/// Local bounds of a mesh: from the renderer's copy of the mesh, a tree's model, or a unit box.
fn mesh_bounds(e: &Engine, cache: &mut HashMap<String, (DVec3, DVec3)>, mesh: &str) -> (DVec3, DVec3) {
    if let Some(b) = cache.get(mesh) {
        return *b;
    }
    let unit = (DVec3::splat(-0.5), DVec3::splat(0.5));
    let found = if let Some(sp) = mesh.strip_prefix("tree:") {
        e.archetypes.iter().find(|a| a.species.name == sp).and_then(|a| a.lods.first()).and_then(|m| {
            let mut lo = DVec3::splat(f64::INFINITY);
            let mut hi = DVec3::splat(f64::NEG_INFINITY);
            for v in &m.vertices {
                let p = DVec3::new(v.pos[0] as f64, v.pos[1] as f64, v.pos[2] as f64);
                lo = lo.min(p);
                hi = hi.max(p);
            }
            lo.is_finite().then_some((lo, hi))
        })
    } else {
        e.renderer.entity_mesh_bounds(mesh).map(|(a, b)| (DVec3::new(a[0] as f64, a[1] as f64, a[2] as f64), DVec3::new(b[0] as f64, b[1] as f64, b[2] as f64)))
    };
    match found {
        Some(b) => {
            cache.insert(mesh.to_string(), b);
            b
        }
        // not loaded yet: a unit box for now, looked up again next time
        None => unit,
    }
}

/// Entities on the body in view as boxes in the site frame: the given ids, or those near the camera and big enough
/// on screen to point at (the selected ones always), with the number left out.
fn items(e: &mut Engine, only: Option<&[u32]>) -> (Vec<gui::Item>, usize) {
    let wanted: HashSet<u32> = only.unwrap_or(&e.studio.selection).iter().copied().collect();
    let mut hidden = 0;
    let mut cache = std::mem::take(&mut e.studio.bounds);
    let out = {
        let (eye, _, _) = camera(e);
        let fb = e.frame_body;
        let home = e.cosmos.home;
        let site = e.site();
        let c = e.scripts.ctx.borrow();
        let mut out = vec![];
        for x in c.entities.iter() {
            let chosen = wanted.contains(&x.id);
            if only.is_some() && !chosen {
                continue;
            }
            let b = if x.body.is_empty() { home } else { e.cosmos.bodies.iter().position(|bd| bd.def.name == x.body).unwrap_or(home) };
            if b != fb {
                continue;
            }
            // quick distance check on x/z before the exact position
            let (dx, dz) = (x.position[0] as f64 - eye.x, x.position[2] as f64 - eye.z);
            let d2 = dx * dx + dz * dz;
            if !chosen && d2 > 3000.0 * 3000.0 {
                continue;
            }
            let pivot = site.to_local(e.entity_body_pos(x, b));
            let (lo, hi) = mesh_bounds(e, &mut cache, &x.mesh);
            // about three pixels of a full HD screen
            let size = (hi - lo).max_element() * x.scale.iter().fold(0.0f32, |a, b| a.max(b.abs())) as f64;
            if !chosen && size * size < d2 * 0.003 * 0.003 {
                hidden += 1;
                continue;
            }
            let rot = x.rotation.map(|v| v as f64);
            let scale = x.scale.map(|v| v as f64);
            out.push(gui::Item {
                id: x.id,
                obb: math::Obb::from_entity(pivot, rot, scale, lo, hi),
                pivot,
                stored: math::Xf { pos: DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64), rot, scale },
                collider: x.collider,
                dynamic: x.dynamic,
            });
        }
        out
    };
    e.studio.bounds = cache;
    (out, hidden)
}

/// `items`, gathered again each frame in a small world and less often in a big one, so that it never costs more
/// than about a tenth of the time. A change the Studio made shows at once.
fn items_now(e: &mut Engine) -> (Arc<Vec<gui::Item>>, usize) {
    let (at, cost, _, _) = e.studio.items;
    if e.studio.nodes_dirty || at.is_none_or(|t| t.elapsed().as_secs_f32() > (cost * 10.0).min(1.0)) {
        let t = std::time::Instant::now();
        let (v, hidden) = items(e, None);
        e.studio.items = (Some(t), if v.len() < 2000 { 0.0 } else { t.elapsed().as_secs_f32() }, Arc::new(v), hidden);
    }
    (e.studio.items.2.clone(), e.studio.items.3)
}

/// Bring the scene tree's data up to date. When nothing it shows has changed the old list stays, so the tree is not
/// sorted and flattened again.
fn refresh_nodes(e: &mut Engine) {
    let fresh = {
        let c = e.scripts.ctx.borrow();
        let old = &e.studio.nodes;
        let same = old.len() == c.entities.len() && old.iter().zip(&c.entities).all(|(n, x)| n.id == x.id && n.parent == x.parent && n.name == x.name && n.mesh == x.mesh && n.tags == x.tags);
        (!same).then(|| c.entities.iter().map(|x| Node { id: x.id, name: x.name.clone(), mesh: x.mesh.clone(), parent: x.parent, tags: x.tags.clone() }).collect::<Vec<_>>())
    };
    if let Some(n) = fresh {
        e.studio.nodes = Arc::new(n);
    }
    e.studio.nodes_at = e.time;
    e.studio.nodes_dirty = false;
}

fn poll_selection(e: &mut Engine) {
    if !has("get_selection") || e.time - e.studio.sel_poll < 0.25 {
        return;
    }
    e.studio.sel_poll = e.time;
    if let Ok(r) = call(e, "get_selection", json!({})) {
        let ids = ids_of(&r["ids"]);
        if ids != e.studio.selection {
            e.studio.selection = ids;
        }
    }
}

fn refresh_history(e: &mut Engine) -> Vec<String> {
    if !journal() {
        return e.studio.local.done.iter().rev().map(|s| s.label.clone()).collect();
    }
    if e.time - e.studio.history.0 > 0.5 || e.studio.history.1.is_empty() {
        let mut lines = vec![];
        if let Ok(h) = call(e, "history", json!({"limit": 50})) {
            let list = h.get("changes").or_else(|| h.get("history")).or_else(|| h.get("entries")).unwrap_or(&h);
            for c in list.as_array().into_iter().flatten() {
                let s = |k: &str| c.get(k).map(|v| v.as_str().map(String::from).unwrap_or_else(|| v.to_string())).unwrap_or_default();
                lines.push(format!("#{} {}  {}  {}", s("seq"), s("author"), s("tool"), s("summary")).trim_end().to_string());
            }
        }
        e.studio.history = (e.time, lines);
    }
    e.studio.history.1.clone()
}

/// Where a ray in the site frame first meets the ground, by stepping along it (longer steps the higher it is).
fn ground_ray(e: &Engine, o: DVec3, d: DVec3) -> Option<DVec3> {
    let above = |t: f64| {
        let p = o + d * t;
        p.y - e.ground(p.x as f32, p.z as f32) as f64
    };
    let mut t = 0.0;
    let mut h = above(0.0);
    if h < 0.0 {
        return None;
    }
    for _ in 0..240 {
        let mut t0 = t;
        t += (h * 0.6).clamp(0.4 + t * 0.004, 200.0);
        if t > 8000.0 || (h > 9000.0 && d.y >= 0.0) {
            return None;
        }
        h = above(t);
        if h <= 0.0 {
            // halve the last step until it is a centimetre
            let mut t1 = t;
            for _ in 0..16 {
                let m = (t0 + t1) * 0.5;
                if above(m) > 0.0 { t0 = m } else { t1 = m }
            }
            let p = o + d * t1;
            return Some(DVec3::new(p.x, e.ground(p.x as f32, p.z as f32) as f64, p.z));
        }
    }
    None
}

/// The heights the ground grid is drawn at: 41 by 41 points round where the camera looks, spaced by its height.
/// Points the last grid already had are kept, so flying along only measures the new rows.
fn grid(e: &mut Engine, eye: DVec3, fwd: DVec3) -> Option<gui::Grid> {
    const N: usize = 41;
    let height = eye.y - e.ground(eye.x as f32, eye.z as f32) as f64;
    let step = [(8.0, 1.0), (25.0, 2.0), (70.0, 5.0), (180.0, 10.0), (500.0, 25.0), (1500.0, 100.0)].iter().find(|(h, _)| height < *h)?.1;
    // the middle of the grid is ahead of the camera, further ahead when it looks towards the horizon
    let ahead = (height.max(1.0) / (-fwd.y).max(0.12)).min(step * 12.0);
    let flat = DVec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
    let c = eye + flat * ahead;
    let snap = step * 5.0;
    let half = (N - 1) as f64 * 0.5 * step;
    let (x0, z0) = ((c.x / snap).round() * snap - half, (c.z / snap).round() * snap - half);
    let edits = e.stamps.len();
    let old = e.studio.grid.take().filter(|g| g.step == step && e.studio.grid_edits == edits);
    if let Some(g) = &old && g.x0 == x0 && g.z0 == z0 {
        e.studio.grid = old.clone();
        return old;
    }
    let mut h = Vec::with_capacity(N * N);
    let (di, dj) = old.as_ref().map(|g| (((x0 - g.x0) / step).round() as i64, ((z0 - g.z0) / step).round() as i64)).unwrap_or((i64::MAX / 2, 0));
    for j in 0..N as i64 {
        for i in 0..N as i64 {
            let (oi, oj) = (i + di, j + dj);
            let kept = old.as_ref().filter(|_| (0..N as i64).contains(&oi) && (0..N as i64).contains(&oj)).map(|g| g.h[oj as usize * N + oi as usize]);
            h.push(kept.unwrap_or_else(|| e.ground((x0 + i as f64 * step) as f32, (z0 + j as f64 * step) as f32)));
        }
    }
    e.studio.grid = Some(gui::Grid { x0, z0, step, n: N, h: Arc::new(h) });
    e.studio.grid_edits = edits;
    e.studio.grid.clone()
}

/// The choice lists of the Create panel that never change: eras, regions, biomes, effects...
pub(crate) fn static_choices() -> recipes::Choices {
    use recipes::{human, Choice};
    static LISTS: std::sync::OnceLock<recipes::Choices> = std::sync::OnceLock::new();
    LISTS
        .get_or_init(|| {
            let cat = crate::architect::Library::get().catalogue();
            // [{id, label}], with "leave it to the rules" first unless `must`
            let from = |v: &Value| -> Vec<Choice> { v.as_array().into_iter().flatten().filter_map(|x| x["id"].as_str().map(|id| (id.to_string(), x["label"].as_str().map(String::from).unwrap_or_else(|| human(id))))).collect() };
            let or_rules = |mut v: Vec<Choice>| {
                v.insert(0, (String::new(), "By the rules".into()));
                v
            };
            let names = |v: Vec<&str>, first: Option<&str>| -> Vec<Choice> { first.map(|f| (String::new(), f.to_string())).into_iter().chain(v.into_iter().map(|n| (n.to_string(), human(n)))).collect() };
            let mut buildings: Vec<Choice> = cat["buildings_by_category"].as_object().into_iter().flatten().flat_map(|(_, v)| from(v)).collect();
            buildings.sort_by(|a, b| a.1.cmp(&b.1));
            // open on something small and familiar
            if let Some(i) = buildings.iter().position(|b| b.0 == "cottage" || b.0 == "house") {
                let b = buildings.remove(i);
                buildings.insert(0, b);
            }
            let mut meshes = names(vec!["cube", "sphere", "cylinder", "cone"], None);
            let mut trees: Vec<Choice> = crate::treegen::species_catalog().iter().map(|s| (format!("tree:{}", s.name), format!("{} (plant)", human(&s.name)))).collect();
            trees.append(&mut meshes);
            let biomes = crate::biomes::catalogue();
            let mut biome_list = names(biomes.as_array().into_iter().flatten().filter(|b| b["placed_by"] == "climate").filter_map(|b| b["name"].as_str()).collect(), None);
            biome_list.insert(0, ("all".into(), "All of them, by climate".into()));
            [
                ("eras", or_rules(from(&cat["eras"]))),
                ("regions", or_rules(from(&cat["regions"]))),
                ("wealth", or_rules(from(&cat["wealth"]))),
                ("settlements", or_rules(from(&cat["settlements"]))),
                ("alignments", or_rules(from(&cat["road_alignments"]))),
                ("buildings", buildings),
                ("meshes", trees),
                ("particles", names(crate::particles::PRESETS.iter().map(|p| p.0).collect(), None)),
                ("lights", names(crate::lights::PRESETS.iter().map(|p| p.0).collect(), None)),
                ("biomes", biome_list),
                ("shapes", names(crate::shape::SHAPE_PRESETS.iter().map(|p| p.0).filter(|n| *n != "default").collect(), Some("As it is"))),
                ("floras", names(crate::biomes::FLORA_PRESETS.iter().map(|p| p.0).collect(), Some("As it is"))),
            ]
            .into_iter()
            .collect()
        })
        .clone()
}

/// The plans the architect keeps: settlements and cities (a city's districts are part of it).
fn refresh_plans(e: &mut Engine) {
    let r = call(e, "get_plan", json!({})).unwrap_or_default();
    let cities: Vec<String> = r["cities"].as_array().into_iter().flatten().filter_map(|c| c.as_str().or(c["name"].as_str()).map(String::from)).collect();
    let mut plans: Vec<gui::PlanRow> = cities.iter().map(|c| gui::PlanRow { name: c.clone(), label: "City".into(), city: true }).collect();
    for p in r["plans"].as_array().into_iter().flatten() {
        let name = p["name"].as_str().unwrap_or("").to_string();
        if !cities.iter().any(|c| name.starts_with(&format!("{c}/"))) {
            plans.push(gui::PlanRow { name, label: p["label"].as_str().unwrap_or("").to_string(), city: false });
        }
    }
    if plans != e.studio.plans || e.studio.choices.is_empty() {
        let mut c = static_choices();
        c.insert("plans", plans.iter().map(|p| (p.name.clone(), p.name.clone())).collect());
        e.studio.choices = Arc::new(c);
        e.studio.plans = plans;
    }
}

/// Everything the panels show this frame; `w` says what they need beyond the usual.
pub fn build_view(e: &mut Engine, w: &Wants) -> View {
    files::tick(e, w.files);
    let (near, items_hidden) = items_now(e);
    if e.studio.nodes_dirty || e.time - e.studio.nodes_at > if e.studio.nodes.len() < 5000 { 0.3 } else { 1.0 } || e.studio.nodes.len() != e.scripts.ctx.borrow().entities.len() {
        refresh_nodes(e);
    }
    poll_selection(e);
    let (eye, fwd, up) = camera(e);
    // forget selected ids that no longer exist
    if !e.studio.selection.is_empty() {
        let sel: HashSet<u32> = e.studio.selection.iter().copied().collect();
        let live: HashSet<u32> = e.studio.nodes.iter().map(|n| n.id).filter(|id| sel.contains(id)).collect();
        e.studio.selection.retain(|id| live.contains(id));
    }
    let primary = e.studio.selection.first().copied().and_then(|id| crate::tools::call(e, "get_entity", &json!({"id": id})).ok());
    let target = near.iter().find(|i| Some(i.id) == e.studio.selection.first().copied()).map(|i| i.pivot).unwrap_or(eye + DVec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * 15.0);
    let ground_y = e.ground(target.x as f32, target.z as f32) as f64;
    let grid = if w.grid { grid(e, eye, fwd) } else { None };
    let cursor = w.ray.and_then(|(o, d)| ground_ray(e, o, d));
    let ring = cursor
        .filter(|_| w.ring > 0.0)
        .map(|c| {
            let n = if w.ring > 40.0 { 72 } else { 40 };
            (0..n)
                .map(|i| {
                    let a = i as f64 / n as f64 * std::f64::consts::TAU;
                    let (x, z) = (c.x + a.cos() * w.ring, c.z + a.sin() * w.ring);
                    DVec3::new(x, e.ground(x as f32, z as f32) as f64 + 0.05, z)
                })
                .collect()
        })
        .unwrap_or_default();
    if w.plans || e.studio.choices.is_empty() {
        refresh_plans(e);
    }
    if w.settings && e.time - e.studio.settings.0 > 0.2 || e.studio.settings.1.is_null() {
        e.studio.settings = (e.time, serde_json::to_value(&e.settings).unwrap_or_default());
    }
    let missions = if w.missions {
        call(e, "list_missions", json!({})).ok().map(|r| {
            let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
            r["missions"].as_array().into_iter().flatten().map(|m| gui::MissionRow { id: s(m, "id"), title: s(m, "title"), state: s(m, "state"), category: s(m, "category"), nodes: m["nodes"].as_u64().unwrap_or(0) as usize }).collect()
        }).unwrap_or_default()
    } else {
        vec![]
    };
    let s = &e.settings;
    let env = vec![
        ("time_of_day", "time", 0.0, 24.0, s.time_of_day as f64),
        ("time_scale", "time rate", 0.0, 100.0, s.time_scale as f64),
        ("cloud_cover", "clouds", 0.0, 1.0, s.cloud_cover as f64),
        ("rain", "rain", 0.0, 1.0, s.rain as f64),
        ("snow", "snow", 0.0, 1.0, s.snow as f64),
        ("fog_density", "fog", 0.0, 0.01, s.fog_density as f64),
        ("wind", "wind", 0.0, 1.0, s.wind as f64),
    ];
    let now = e.time;
    e.studio.toasts.retain(|(_, until)| *until > now);
    let history = refresh_history(e);
    let start = e.console.log.len().saturating_sub(200);
    View {
        eye,
        fwd,
        up,
        fov_y: (e.settings.fov as f64).to_radians(),
        items: near,
        items_hidden,
        nodes: e.studio.nodes.clone(),
        selection: e.studio.selection.clone(),
        primary,
        opts: e.studio.opts.clone(),
        paused: e.agent.paused,
        physics_preview: e.studio.preview.is_some(),
        env,
        console: e.console.log[start..].to_vec(),
        history,
        issues: e.studio.issues.clone(),
        assets: e.studio.assets.clone(),
        avail: gui::Avail {
            undo: journal(),
            hierarchy: has("hierarchy"),
            set_parent: has("set_parent"),
            transform: has("transform_entities"),
            duplicate: has("duplicate_entities"),
            place: has("place_on_surface"),
            validate: has("validate_world"),
            assets: has("search_assets"),
            thumbs: has("asset_thumbnail"),
        },
        toasts: e.studio.toasts.iter().map(|(t, _)| t.clone()).collect(),
        terrain_edits: e.stamps.len(),
        ground_y,
        fps: e.fps,
        body: e.cosmos.bodies[e.frame_body].def.name.clone(),
        lint: e.studio.lint.clone(),
        grid,
        cursor,
        ring,
        choices: e.studio.choices.clone(),
        scene: e.studio.scene.clone(),
        dirty: files::dirty(e),
        scenes: e.studio.scenes.clone(),
        prefabs: e.studio.prefabs.clone(),
        missions,
        plans: e.studio.plans.clone(),
        settings: if w.settings { e.studio.settings.1.clone() } else { Value::Null },
        busy: e.studio.job.as_ref().map(|j| j.0.clone()),
        form_result: e.studio.form_result.take(),
    }
}

// ------------------------------------------------------------------ carrying out actions

/// Run an edit; without the engine's journal, remember the touched entities for the Studio's own undo.
/// `f` returns the ids of entities it created.
fn edit(e: &mut Engine, label: &str, ids: &[u32], f: impl FnOnce(&mut Engine) -> Result<Vec<u32>, String>) -> Result<Vec<u32>, String> {
    let record = !journal();
    let before: Vec<(u32, Option<Value>)> = if record { ids.iter().map(|id| (*id, entity_json(e, *id))).collect() } else { vec![] };
    let r = f(e);
    e.studio.nodes_dirty = true;
    if record && let Ok(new) = &r {
        let mut before = before;
        before.extend(new.iter().map(|id| (*id, None)));
        let after: Vec<(u32, Option<Value>)> = before.iter().map(|(id, _)| (*id, entity_json(e, *id))).collect();
        if before.iter().zip(&after).any(|(a, b)| a.1 != b.1) {
            let h = &mut e.studio.local;
            h.done.push(Step { label: label.to_string(), before, after });
            h.undone.clear();
            if h.done.len() > MAX_LOCAL_STEPS {
                h.done.remove(0);
            }
        }
    }
    r
}

/// Make the entities match the given states (None = must not exist). Returns (old id, new id) for respawned ones.
fn restore(e: &mut Engine, states: &[(u32, Option<Value>)]) -> Vec<(u32, u32)> {
    let mut remap = vec![];
    for (id, want) in states {
        let exists = entity_json(e, *id).is_some();
        match want {
            None if exists => {
                let _ = crate::tools::call(e, "delete_entity", &json!({"id": id}));
            }
            None => {}
            Some(v) => {
                let id = if exists {
                    let mut p = inspector::only_params("update_entity", v);
                    p.insert("id".into(), json!(id));
                    let _ = crate::tools::call(e, "update_entity", &Value::Object(p));
                    *id
                } else {
                    let p = inspector::only_params("spawn_entity", v);
                    match crate::tools::call(e, "spawn_entity", &Value::Object(p)) {
                        Ok(r) => {
                            let n = r["id"].as_u64().unwrap_or(0) as u32;
                            remap.push((*id, n));
                            n
                        }
                        Err(_) => continue,
                    }
                };
                match v.get("light").filter(|l| l.is_object()) {
                    Some(l) => {
                        let mut p = inspector::only_params("set_light", l);
                        p.insert("id".into(), json!(id));
                        let _ = crate::tools::call(e, "set_light", &Value::Object(p));
                    }
                    None => {
                        if entity_json(e, id).is_some_and(|x| x.get("light").is_some_and(|l| l.is_object())) {
                            let _ = crate::tools::call(e, "set_light", &json!({"id": id, "remove": true}));
                        }
                    }
                }
            }
        }
    }
    remap
}

fn remap_ids(h: &mut LocalHistory, remap: &[(u32, u32)]) {
    for s in h.done.iter_mut().chain(h.undone.iter_mut()) {
        for list in [&mut s.before, &mut s.after] {
            for (id, v) in list.iter_mut() {
                if let Some((_, n)) = remap.iter().find(|(o, _)| o == id) {
                    *id = *n;
                    if let Some(Value::Object(m)) = v {
                        m.insert("id".into(), json!(n));
                    }
                }
            }
        }
    }
}

fn undo_redo(e: &mut Engine, redo: bool) {
    if journal() {
        match call(e, if redo { "redo" } else { "undo" }, json!({})) {
            Ok(_) => e.studio.history.0 = 0.0,
            Err(er) => toast(e, er),
        }
        e.studio.nodes_dirty = true;
        return;
    }
    let step = if redo { e.studio.local.undone.pop() } else { e.studio.local.done.pop() };
    let Some(step) = step else {
        toast(e, if redo { "nothing to redo" } else { "nothing to undo" });
        return;
    };
    let remap = restore(e, if redo { &step.after } else { &step.before });
    let label = step.label.clone();
    if redo { e.studio.local.done.push(step) } else { e.studio.local.undone.push(step) }
    remap_ids(&mut e.studio.local, &remap);
    for (o, n) in &remap {
        for s in e.studio.selection.iter_mut() {
            if s == o {
                *s = *n;
            }
        }
    }
    e.studio.nodes_dirty = true;
    toast(e, format!("{} {label}", if redo { "redo" } else { "undo" }));
}

pub fn select(e: &mut Engine, ids: Vec<u32>) {
    let mut ids = ids;
    ids.dedup();
    if ids == e.studio.selection {
        return;
    }
    e.studio.selection = ids.clone();
    e.studio.sel_poll = e.time;
    if has("select") {
        let _ = call(e, "select", json!({"ids": ids}));
    } else {
        let now = e.time;
        e.agent.emit(now, "selection_changed", json!({"ids": ids, "by": "studio"}));
    }
}

/// Write stored transforms straight onto entities (the live gizmo preview; not journaled).
fn write_xf(e: &mut Engine, list: &[(u32, math::Xf)]) {
    {
        let mut c = e.scripts.ctx.borrow_mut();
        for (id, x) in list {
            if let Some(en) = c.entities.iter_mut().find(|en| en.id == *id) {
                en.position = [x.pos.x as f32, x.pos.y as f32, x.pos.z as f32];
                en.rotation = x.rot.map(|v| v as f32);
                en.scale = x.scale.map(|v| v.max(1e-3) as f32);
            }
        }
    }
    for (id, _) in list {
        e.wake_entity(*id);
    }
}

fn r4(v: f64) -> f64 {
    (v * 1e4).round() / 1e4
}

fn commit_transform(e: &mut Engine, mode: math::GizmoMode, moves: &[(u32, math::Xf, math::Xf)]) -> Result<(), String> {
    // back to where the drag started, then one real edit that the journal (and undo) sees
    write_xf(e, &moves.iter().map(|(id, b, _)| (*id, *b)).collect::<Vec<_>>());
    let ids: Vec<u32> = moves.iter().map(|m| m.0).collect();
    let label = format!("{} {} entit{}", match mode { math::GizmoMode::Translate => "move", math::GizmoMode::Rotate => "rotate", math::GizmoMode::Scale => "scale" }, ids.len(), if ids.len() == 1 { "y" } else { "ies" });
    let delta = moves[0].2.pos - moves[0].1.pos;
    let same_move = mode == math::GizmoMode::Translate && moves.iter().all(|(_, b, a)| (a.pos - b.pos - delta).length() < 1e-9 && a.rot == b.rot && a.scale == b.scale);
    edit(e, &label, &ids, |e| {
        if same_move && has("transform_entities") {
            call(e, "transform_entities", json!({"ids": ids, "translate": [r4(delta.x), r4(delta.y), r4(delta.z)]}))?;
        } else {
            let calls: Vec<Value> = moves
                .iter()
                .map(|(id, _, a)| json!({"method": "update_entity", "params": {"id": id, "position": [r4(a.pos.x), r4(a.pos.y), r4(a.pos.z)], "rotation": a.rot.map(r4), "scale": a.scale.map(|s| r4(s.max(1e-3)))}}))
                .collect();
            let r = call(e, "batch", json!({"calls": calls}))?;
            if let Some(err) = r["results"].as_array().into_iter().flatten().find_map(|x| x.get("error")) {
                return Err(format!("update failed: {err}"));
            }
        }
        Ok(vec![])
    })
    .map(|_| ())
}

/// A ray in the site frame onto the ground (and entities): the point hit.
fn ray_hit(e: &mut Engine, o: DVec3, d: DVec3, entities: bool) -> Option<DVec3> {
    let r = crate::tools::call(e, "raycast", &json!({"origin": [o.x, o.y, o.z], "direction": [d.x, d.y, d.z], "max_distance": 5000.0, "entities": entities})).ok()?;
    let p = r["position"].as_array()?;
    if !r["hit"].is_string() {
        return None;
    }
    Some(DVec3::new(p.first()?.as_f64()?, p.get(1)?.as_f64()?, p.get(2)?.as_f64()?))
}

fn find_gltf(query: &str) -> Vec<String> {
    let q = query.to_lowercase();
    let mut out = vec![];
    let mut stack = vec![(std::path::PathBuf::from("."), 0)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for ent in rd.flatten() {
            let p = ent.path();
            let name = ent.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "target" || name == "node_modules" {
                continue;
            }
            if p.is_dir() {
                if depth < 5 {
                    stack.push((p, depth + 1));
                }
            } else if (name.ends_with(".glb") || name.ends_with(".gltf")) && (q.is_empty() || p.to_string_lossy().to_lowercase().contains(&q)) {
                out.push(p.to_string_lossy().trim_start_matches("./").replace('\\', "/"));
                if out.len() >= 300 {
                    return out;
                }
            }
        }
    }
    out.sort();
    out
}

/// Every string under a `path` key in a result (asset search results, whatever their exact shape).
fn paths_in(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| paths_in(x, out)),
        Value::Object(m) => {
            if let Some(p) = m.get("path").and_then(Value::as_str) {
                out.push(p.to_string());
            }
            m.iter().filter(|(k, _)| k.as_str() != "path").for_each(|(_, x)| paths_in(x, out));
        }
        _ => {}
    }
}

pub fn parse_issues(v: &Value) -> Vec<Issue> {
    let list = v.get("issues").unwrap_or(v);
    list.as_array()
        .into_iter()
        .flatten()
        .map(|i| Issue {
            id: i["id"].as_u64().unwrap_or(0) as u32,
            kind: i["kind"].as_str().unwrap_or("").to_string(),
            severity: i["severity"].as_str().unwrap_or("info").to_string(),
            message: i["message"].as_str().unwrap_or("").to_string(),
            position: i["position"].as_array().filter(|a| a.len() == 3).map(|a| [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)]),
        })
        .collect()
}

/// Show a `validate_world` result in the Validation tab (called by validate_world itself, so runs by agents show too).
pub fn note_validation(e: &mut Engine, r: &Value) {
    e.studio.issues = parse_issues(r);
    e.studio.raw_issues = r.get("issues").cloned().unwrap_or(Value::Null);
}

/// "1 issue", "3 issues", or `none` for 0.
pub fn count_text(n: usize, word: &str, none: &str) -> String {
    match n {
        0 => none.to_string(),
        1 => format!("1 {word}"),
        _ => format!("{n} {word}s"),
    }
}

fn validate(e: &mut Engine) {
    let (eye, fwd, _) = camera(e);
    let c = eye + DVec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero() * 40.0;
    match call(e, "validate_world", json!({"region": {"x": r4(c.x), "z": r4(c.z), "radius": 200.0}})) {
        Ok(r) => {
            note_validation(e, &r);
            let n = e.studio.issues.len();
            toast(e, count_text(n, "issue", "no issues found"));
        }
        Err(er) => toast(e, er),
    }
}

/// Rest entities on whatever is under them, as one step.
fn ground(e: &mut Engine, ids: &[u32]) -> Result<(), String> {
    // children move with their parents
    let nodes = e.studio.nodes.clone();
    let set: HashSet<u32> = ids.iter().copied().collect();
    let child: HashSet<u32> = nodes.iter().filter(|n| set.contains(&n.parent)).map(|n| n.id).collect();
    let calls: Vec<Value> = ids.iter().filter(|id| !child.contains(id)).map(|id| json!({"method": "place_on_surface", "params": {"id": id, "keep_yaw": true}})).collect();
    batch(e, calls)
}

/// One `batch` call; its first error, if any.
fn batch(e: &mut Engine, calls: Vec<Value>) -> Result<(), String> {
    let r = call(e, "batch", json!({"calls": calls}))?;
    e.studio.nodes_dirty = true;
    match r["results"].as_array().into_iter().flatten().find_map(|x| x.get("error")) {
        Some(er) => Err(er.as_str().map(String::from).unwrap_or_else(|| er["message"].as_str().map(String::from).unwrap_or_else(|| er.to_string()))),
        None => Ok(()),
    }
}

fn update_all(e: &mut Engine, ids: &[u32], fields: &Map<String, Value>, shift: [f64; 3], light: Option<Value>) -> Result<(), String> {
    let at: HashMap<u32, [f32; 3]> = {
        let set: HashSet<u32> = ids.iter().copied().collect();
        e.scripts.ctx.borrow().entities.iter().filter(|x| set.contains(&x.id)).map(|x| (x.id, x.position)).collect()
    };
    let mut calls = vec![];
    for (id, p) in at {
        if let Some(l) = &light {
            let mut l = l.clone();
            l["id"] = json!(id);
            calls.push(json!({"method": "set_light", "params": l}));
            continue;
        }
        let mut f = fields.clone();
        f.insert("id".into(), json!(id));
        if shift != [0.0; 3] {
            f.insert("position".into(), json!([r4(p[0] as f64 + shift[0]), r4(p[1] as f64 + shift[1]), r4(p[2] as f64 + shift[2])]));
        }
        calls.push(json!({"method": "update_entity", "params": f}));
    }
    batch(e, calls)
}

pub fn apply(e: &mut Engine, actions: Vec<Action>) {
    for a in actions {
        if let Err(er) = apply_one(e, a) {
            toast(e, er);
        }
    }
}

/// Something slow is about to run: show what it is for a couple of frames first, then do it.
fn later(e: &mut Engine, label: String, a: Action) {
    e.studio.job = Some((label, a, 2));
}

/// Run the waiting job once its message has been on screen. Called once a frame by the window.
pub fn run_job(e: &mut Engine) {
    let Some((_, _, frames)) = e.studio.job.as_mut() else { return };
    if *frames > 0 {
        *frames -= 1;
        return;
    }
    let (_, a, _) = e.studio.job.take().unwrap();
    if let Err(er) = do_job(e, a) {
        toast(e, er);
    }
    e.studio.nodes_dirty = true;
    e.studio.grid = None;
}

fn do_job(e: &mut Engine, a: Action) -> Result<(), String> {
    match a {
        Action::OpenScene(p) => files::open(e, &p),
        Action::NewScene(id) => files::new_scene(e, id),
        Action::Run { tool, params, .. } => {
            let r = call(e, &tool, Value::Object(params))?;
            let ids = result_ids(&r);
            match tool.as_str() {
                // a town may have moved to a better site: show it
                "plan_settlement" | "plan_city" => {
                    let n = r["buildings"].as_u64().or_else(|| r["buildings_by_type"].as_object().map(|m| m.values().filter_map(Value::as_u64).sum())).unwrap_or(0);
                    toast(e, if n > 0 { format!("built {n} buildings") } else { "built".into() });
                    look_at_plan(e, &r);
                }
                "clear_settlement" | "clear_city" => toast(e, "removed"),
                "set_terrain" => toast(e, "the land is being remade"),
                "scatter" => toast(e, format!("placed {}", r["placed"].as_u64().or(r["count"].as_u64()).unwrap_or(ids.len() as u64))),
                // these ids are entities; those of vehicles and particle emitters are not
                "spawn_light" | "create_character" | "spawn_npc" => select(e, ids),
                _ => toast(e, "done"),
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Fly to a plan from its summary (`centre`, `radius_m`).
fn look_at_plan(e: &mut Engine, r: &Value) {
    let c = &r["centre"];
    if let (Some(x), Some(z)) = (c[0].as_f64().or(c["x"].as_f64()), c[1].as_f64().or(c["z"].as_f64()).or(c["y"].as_f64())) {
        let y = e.ground(x as f32, z as f32) as f64;
        let radius = r["radius_m"].as_f64().unwrap_or(150.0);
        frame_point(e, DVec3::new(x, y, z), radius.clamp(20.0, 1500.0) * 0.6);
    }
}

fn apply_one(e: &mut Engine, a: Action) -> Result<(), String> {
    match a {
        Action::OpenScene(_) => later(e, "Opening the scene".into(), a),
        Action::NewScene(_) => later(e, "Making a new scene".into(), a),
        Action::Run { ref label, .. } => later(e, label.clone(), a),
        Action::SaveScene(p) => files::save(e, &p)?,
        Action::RunForm { tool, params } => {
            let r = call(e, &tool, Value::Object(params));
            e.studio.nodes_dirty = true;
            e.studio.form_result = Some(r.map(|v| {
                let mut s = serde_json::to_string_pretty(&v).unwrap_or_default();
                if s.len() > 20_000 {
                    s.truncate(s.floor_char_boundary(20_000));
                    s.push_str("\n...");
                }
                s
            }));
        }
        Action::Copy(ids) => {
            toast(e, format!("copied {}", ids.len()));
            e.studio.clipboard = ids;
        }
        Action::Paste(ray) => {
            let ids = e.studio.clipboard.clone();
            if ids.is_empty() {
                return Ok(());
            }
            let from = items(e, Some(&ids)).0.first().map(|i| i.pivot).ok_or("what was copied is gone")?;
            let to = ray.and_then(|(o, d)| ground_ray(e, o, d)).unwrap_or(from + DVec3::new(1.0, 0.0, 1.0));
            let new = call(e, "duplicate_entities", json!({"ids": ids, "offset": [r4(to.x - from.x), 0.0, r4(to.z - from.z)]})).map(|r| result_ids(&r))?;
            e.studio.nodes_dirty = true;
            ground(e, &new)?;
            select(e, new);
        }
        Action::Ground(ids) => ground(e, &ids)?,
        Action::MakePrefab(name) => {
            call(e, "create_prefab", json!({"name": name}))?;
            e.studio.files_at = 0.0;
            toast(e, format!("saved prefab {name}"));
        }
        Action::GotoPlan(name) => {
            let r = call(e, "get_plan", json!({"name": name}))?;
            look_at_plan(e, &r);
        }
        Action::Mission { op, id } => {
            call(e, op, if op == "start_mission" { json!({"id": id, "force": true}) } else { json!({"id": id}) })?;
            if op == "start_mission" {
                set_play(e, true);
            }
        }
        // (the window opens the browser, see host.rs)
        Action::MissionEditor => {
            if e.studio.port.is_none() {
                return Err("the mission editor needs the agent API, which is off (--no-api)".into());
            }
        }
        Action::StartHere => {
            let l = e.player_local();
            let y = e.ground(l.x as f32, l.z as f32).max(e.water_level_at(l.x as f32, l.z as f32)) as f64;
            let cam = Saved::of(e);
            e.set_player_local(l.x, y, l.z);
            e.player.pitch = 0.0;
            let mut start = Saved::of(e);
            cam.restore(e);
            // walking, in the view the game had
            start.mode = Mode::Walk;
            if let Some(s) = &e.studio.saved {
                start.view = s.view.clone();
            }
            e.studio.saved = Some(start);
            // (not in the journal, but worth saving)
            e.studio.saved_seq = u64::MAX;
            toast(e, "the player starts here now; save the scene to keep it");
        }
        Action::UpdateAll { ids, fields, shift, light } => update_all(e, &ids, &fields, shift, light)?,
        Action::Begin(name) => {
            call(e, "begin_transaction", json!({"name": name}))?;
        }
        Action::End => {
            call(e, "commit_transaction", json!({}))?;
        }
        // (the panels turn this into a question)
        Action::Ask(_) => {}
        Action::Select(ids) => select(e, ids),
        Action::Camera { mv, yaw, pitch } => fly(e, mv, yaw, pitch),
        Action::Frame(ids) => frame_ids(e, &ids),
        Action::FramePoint(p) => frame_point(e, p, 6.0),
        Action::Preview(list) => write_xf(e, &list),
        Action::Commit { mode, moves } => commit_transform(e, mode, &moves)?,
        Action::Update(m) => {
            let id = m.get("id").and_then(Value::as_u64).unwrap_or(0) as u32;
            let what: Vec<&str> = m.keys().filter(|k| *k != "id").map(|k| k.as_str()).collect();
            let label = format!("edit #{id} {}", what.join(", "));
            edit(e, &label, &[id], |e| call(e, "update_entity", Value::Object(m)).map(|_| vec![]))?;
        }
        Action::Light(p) => {
            let id = p["id"].as_u64().unwrap_or(0) as u32;
            edit(e, &format!("light #{id}"), &[id], |e| call(e, "set_light", p).map(|_| vec![]))?;
        }
        Action::Delete(mut ids) => {
            // children go with their parent
            let nodes = e.studio.nodes.clone();
            for id in ids.clone() {
                for d in tree::descendants(&nodes, id) {
                    if !ids.contains(&d) {
                        ids.push(d);
                    }
                }
            }
            let n = ids.len();
            edit(e, &format!("delete {n}"), &ids, |e| call(e, "delete_entities", json!({"filter": {"ids": ids}})).map(|_| vec![]))?;
            e.studio.selection.clear();
        }
        Action::Duplicate(ids) => {
            let new = edit(e, &format!("duplicate {}", ids.len()), &[], |e| {
                if has("duplicate_entities") {
                    return call(e, "duplicate_entities", json!({"ids": ids, "offset": [1.0, 0.0, 1.0]})).map(|r| result_ids(&r));
                }
                let mut new = vec![];
                for id in &ids {
                    let Some(v) = entity_json(e, *id) else { continue };
                    let mut p = inspector::only_params("spawn_entity", &v);
                    if let Some(pos) = p.get_mut("position").and_then(Value::as_array_mut) {
                        pos[0] = json!(pos[0].as_f64().unwrap_or(0.0) + 1.0);
                        pos[2] = json!(pos[2].as_f64().unwrap_or(0.0) + 1.0);
                    }
                    let r = call(e, "spawn_entity", Value::Object(p))?;
                    let nid = r["id"].as_u64().unwrap_or(0) as u32;
                    if let Some(l) = v.get("light").filter(|l| l.is_object()) {
                        let mut lp = inspector::only_params("set_light", l);
                        lp.insert("id".into(), json!(nid));
                        let _ = call(e, "set_light", Value::Object(lp));
                    }
                    new.push(nid);
                }
                Ok(new)
            })?;
            select(e, new);
        }
        Action::Reparent { ids, parent } => {
            edit(e, "set parent", &ids, |e| call(e, "set_parent", json!({"ids": ids, "parent": parent, "keep_world": true})).map(|_| vec![]))?;
        }
        Action::Spawn(mut p) => {
            let light = p.as_object_mut().and_then(|m| m.remove("_light"));
            let mesh = p["mesh"].as_str().unwrap_or("cube").to_string();
            let new = edit(e, &format!("spawn {mesh}"), &[], |e| {
                let r = call(e, "spawn_entity", p)?;
                let id = r["id"].as_u64().unwrap_or(0) as u32;
                if let Some(preset) = light.as_ref().and_then(Value::as_str) {
                    let _ = call(e, "set_light", json!({"id": id, "preset": preset}));
                }
                Ok(vec![id])
            })?;
            select(e, new);
        }
        Action::DropAsset { path, origin, dir } if path.starts_with("prefab:") => {
            let hit = ray_hit(e, origin, dir, true).ok_or("nothing under the mouse to place it on")?;
            let r = call(e, "spawn_prefab", json!({"name": path.trim_start_matches("prefab:"), "position": [r4(hit.x), r4(hit.y), r4(hit.z)]}))?;
            e.studio.nodes_dirty = true;
            let root = r["root"].as_u64().map(|r| vec![r as u32]).unwrap_or_else(|| result_ids(&r));
            select(e, root);
        }
        Action::DropAsset { path, origin, dir } => {
            let new = edit(e, &format!("place {}", tree::short_mesh(&path)), &[], |e| {
                if has("place_on_surface") {
                    let r = call(e, "place_on_surface", json!({"mesh": path, "ray": {"origin": [origin.x, origin.y, origin.z], "dir": [dir.x, dir.y, dir.z]}}))?;
                    return Ok(result_ids(&r));
                }
                let hit = ray_hit(e, origin, dir, true).ok_or("nothing under the mouse to place it on")?;
                let lift = if matches!(path.as_str(), "cube" | "sphere" | "cylinder" | "cone") { 0.5 } else { 0.0 };
                let r = call(e, "spawn_entity", json!({"mesh": path, "position": [r4(hit.x), lift, r4(hit.z)], "snap_to_ground": true}))?;
                Ok(result_ids(&r))
            })?;
            select(e, new);
        }
        Action::Command(line) => {
            e.console.print(format!("> {line}"));
            match e.exec(&line) {
                Ok(s) if !s.is_empty() => e.console.print(s),
                Err(er) => e.console.print(format!("error: {er}")),
                _ => {}
            }
            e.studio.nodes_dirty = true;
        }
        Action::Settings(p) => {
            call(e, "set_settings", p)?;
        }
        Action::Paused(on) => {
            call(e, "set_paused", json!({"paused": on}))?;
        }
        Action::Play => set_play(e, true),
        Action::PhysicsPreview(on) => set_physics_preview(e, on),
        Action::Undo => undo_redo(e, false),
        Action::Redo => undo_redo(e, true),
        Action::Lint(src) => {
            if e.studio.lint.as_ref().is_none_or(|(s, _)| *s != src) {
                let r = call(e, "lint_script", json!({"source": src, "kind": "entity"}))?;
                e.studio.lint = Some((src, r));
            }
        }
        Action::Validate => validate(e),
        Action::Fix => {
            let issues = e.studio.raw_issues.clone();
            let r = call(e, "fix_world", json!({"issues": issues}))?;
            e.studio.nodes_dirty = true;
            let n = r.get("fixed").or_else(|| r.get("changed")).map(|v| v.as_array().map(|a| a.len()).unwrap_or_else(|| v.as_u64().unwrap_or(0) as usize)).unwrap_or(0);
            toast(e, format!("fixed {n}"));
            validate(e);
        }
        Action::SearchAssets(q) => {
            let found = if has("search_assets") {
                let r = call(e, "search_assets", json!({"query": q, "limit": 60}))?;
                let mut v = vec![];
                paths_in(&r, &mut v);
                v.dedup();
                v
            } else {
                find_gltf(&q)
            };
            if found.is_empty() {
                toast(e, "no models found");
            }
            e.studio.assets = found;
        }
        Action::Terrain { kind, origin, dir, radius, strength } => {
            let hit = ground_ray(e, origin, dir).ok_or("the brush is not over the ground")?;
            let (x, z) = (r4(hit.x), r4(hit.z));
            let p = match kind.as_str() {
                "raise" => json!({"kind": "raise", "x": x, "z": z, "radius": radius, "height": strength}),
                "lower" => json!({"kind": "raise", "x": x, "z": z, "radius": radius, "height": -strength}),
                "flatten" => json!({"kind": "flatten", "x": x, "z": z, "radius": radius}),
                _ => json!({"kind": "clear", "x": x, "z": z, "radius": radius}),
            };
            call(e, "edit_terrain", p)?;
        }
        Action::UndoTerrain => {
            call(e, "undo_terrain", json!({}))?;
        }
        Action::SetOpts(o) => e.studio.opts = o,
        Action::Toast(t) => toast(e, t),
        Action::Close => set_open(e, false),
    }
    Ok(())
}

// ------------------------------------------------------------------ agent tools and the console

pub fn state(e: &Engine) -> Value {
    let (eye, fwd, _) = camera(e);
    let yaw = fwd.x.atan2(-fwd.z).to_degrees();
    let pitch = fwd.y.clamp(-1.0, 1.0).asin().to_degrees();
    let o = &e.studio.opts;
    json!({
        "open": e.studio.open,
        "play": e.studio.play,
        "window": e.studio.window,
        "selection": e.studio.selection,
        "gizmo": o.gizmo,
        "space": if o.local { "local" } else { "world" },
        "snap": {"on": o.snap, "move": o.snap_move, "angle": o.snap_angle, "scale": o.snap_scale},
        "grid": o.grid,
        "colliders": o.colliders,
        "bounds": o.bounds,
        "top_view": o.top_view,
        "panels": o.panels,
        "brush": o.brush,
        "scene": e.studio.scene,
        "unsaved_changes": files::dirty(e),
        "physics_preview": e.studio.preview.is_some(),
        "paused": e.agent.paused,
        "camera": {"position": [r4(eye.x), r4(eye.y), r4(eye.z)], "yaw": r4(yaw), "pitch": r4(pitch), "fov": e.settings.fov, "speed": o.cam_speed},
        "toasts": e.studio.toasts.iter().map(|t| t.0.clone()).collect::<Vec<_>>(),
        "undo": if journal() { "engine journal" } else { "studio history" },
        "local_history": e.studio.local.done.iter().rev().take(20).map(|s| s.label.clone()).collect::<Vec<_>>(),
    })
}

/// The `studio` console command: `studio` toggles, `studio on|off|play|state`.
pub fn console(e: &mut Engine, args: &[&str]) -> Result<String, String> {
    match args.first().copied() {
        None | Some("toggle") => {
            let on = !e.studio.open;
            set_open(e, on);
        }
        Some("on" | "open") => set_open(e, true),
        Some("off" | "close") => set_open(e, false),
        Some("play") => {
            set_open(e, true);
            set_play(e, true);
        }
        Some("state") => return Ok(serde_json::to_string_pretty(&state(e)).unwrap_or_default()),
        Some(x) => return Err(format!("studio: unknown '{x}' (studio, studio on|off|play|state)")),
    }
    Ok(format!("studio: {}{}", if e.studio.open { "open" } else { "closed" }, if !e.studio.window && e.studio.open { " (no window: the panels show in a game window)" } else { "" }))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, obj, string, Tool};
    vec![
        Tool::new("studio", "studio", "Open or close Autbot Studio, the visual editor in the game window (F1), and set its options. Every edit the Studio makes is an ordinary tool call, so agents and people edit the same way. Returns the same as studio_state.")
            .param(boolean("open", "Open (true) or close (false) the editor. Closing puts the camera back where the player was."))
            .param(boolean("play", "Play in the editor: hide the panels and let the player walk from the editor camera's spot (Esc returns)."))
            .param(arr("select", "Entity ids to select (empty to clear)."))
            .param(boolean("frame", "Move the editor camera to frame the selection."))
            .param(string("gizmo", "Gizmo tool.").choices(&["translate", "rotate", "scale"]))
            .param(string("space", "Gizmo axes.").choices(&["world", "local"]))
            .param(boolean("snap", "Snap gizmo moves, turns and scales."))
            .param(num("snap_move", "Move snap step in metres.").range(0.001, 1000.0))
            .param(num("snap_angle", "Rotation snap step in degrees.").range(0.1, 180.0))
            .param(boolean("grid", "Draw the ground grid."))
            .param(boolean("colliders", "Draw collider boxes (green static, orange dynamic)."))
            .param(boolean("bounds", "Draw every entity's bounding box."))
            .param(boolean("top_view", "Show the second, top-down view."))
            .param(boolean("physics_preview", "Run the rigid bodies; turning it off puts them back where they were."))
            .param(obj("panels", "Panels to show or hide: {hierarchy, inspector, bottom} booleans."))
            .param(string("open_scene", "Open this scene file in the editor and remember it as the one Save writes to. Unsaved changes are lost."))
            .param(string("save_scene", "Save the scene to this file (\"\" = the one it came from). The game's own player position is saved, not the editor camera."))
            .param(num("camera_speed", "Editor camera fly speed, m/s.").range(1.0, 2000.0))
            .returns("{open, play, window, selection, gizmo, space, snap, grid, colliders, bounds, top_view, panels, brush, scene, unsaved_changes, physics_preview, paused, camera: {position, yaw, pitch, fov, speed}, toasts, undo}")
            .run(|e, p| {
                if let Some(f) = p["open_scene"].as_str() {
                    files::open(e, f)?;
                }
                if let Some(on) = p["open"].as_bool() {
                    set_open(e, on);
                }
                if let Some(f) = p["save_scene"].as_str() {
                    let f = if f.is_empty() { e.studio.scene.clone().ok_or("save_scene: the scene has no file yet; name one")? } else { f.to_string() };
                    files::save(e, &f)?;
                }
                if let Some(on) = p["play"].as_bool() {
                    if on && !e.studio.open {
                        set_open(e, true);
                    }
                    set_play(e, on);
                }
                if p.get("select").is_some() {
                    let ids = ids_of(&p["select"]);
                    let live: Vec<u32> = e.scripts.ctx.borrow().entities.iter().map(|x| x.id).collect();
                    if let Some(bad) = ids.iter().find(|id| !live.contains(id)) {
                        return Err(format!("no entity {bad}"));
                    }
                    select(e, ids);
                }
                let o = &mut e.studio.opts;
                match p["gizmo"].as_str() {
                    Some("translate") => o.gizmo = math::GizmoMode::Translate,
                    Some("rotate") => o.gizmo = math::GizmoMode::Rotate,
                    Some("scale") => o.gizmo = math::GizmoMode::Scale,
                    _ => {}
                }
                if let Some(s) = p["space"].as_str() {
                    o.local = s == "local";
                }
                let b = |k: &str, v: &mut bool| {
                    if let Some(x) = p[k].as_bool() {
                        *v = x;
                    }
                };
                b("snap", &mut o.snap);
                b("grid", &mut o.grid);
                b("colliders", &mut o.colliders);
                b("bounds", &mut o.bounds);
                b("top_view", &mut o.top_view);
                if let Some(x) = p["snap_move"].as_f64() {
                    o.snap_move = x;
                }
                if let Some(x) = p["snap_angle"].as_f64() {
                    o.snap_angle = x;
                }
                if let Some(x) = p["camera_speed"].as_f64() {
                    o.cam_speed = x;
                }
                if let Some(m) = p["panels"].as_object() {
                    for (k, v) in m {
                        let v = v.as_bool().ok_or(format!("panels.{k} must be true or false"))?;
                        match k.as_str() {
                            "hierarchy" => o.panels.hierarchy = v,
                            "inspector" => o.panels.inspector = v,
                            "bottom" | "assets" | "console" => o.panels.bottom = v,
                            _ => return Err(format!("unknown panel '{k}' (hierarchy, inspector, bottom)")),
                        }
                    }
                }
                if let Some(on) = p["physics_preview"].as_bool() {
                    set_physics_preview(e, on);
                }
                if p["frame"].as_bool() == Some(true) {
                    let ids = e.studio.selection.clone();
                    frame_ids(e, &ids);
                }
                Ok(state(e))
            }),
        Tool::new("studio_state", "studio", "What Autbot Studio shows: whether it is open (and in a window), play-in-editor, the selection, gizmo and snapping, panels, overlays and the editor camera.")
            .returns("{open, play, window, selection, gizmo, space, snap, grid, colliders, bounds, top_view, panels, brush, scene, unsaved_changes, physics_preview, paused, camera: {position, yaw, pitch, fov, speed}, toasts, undo}")
            .run(|e, _| Ok(state(e))),
        Tool::new("studio_ui", "studio", "Use the Studio's own panels without a window or a mouse: click by label, type, press keys, then get a picture of the editor or the list of what is on screen. For seeing what a person sees and for testing the editor; to edit the world, call the tools themselves. Opens the Studio if it is closed. Its panels are separate from those in the person's window, the world and the selection are the same.")
            .param(any("click", "Click this: a label as shown (\"Create\", \"Town or village\") or [x, y] in the picture."))
            .param(any("hover", "Move the pointer here without clicking: a label or [x, y]."))
            .param(int("nth", "Which one, when several have the label (from 0).").min(0.0))
            .param(string("button", "Mouse button (default left).").choices(&["left", "right"]))
            .param(boolean("double", "Double-click."))
            .param(arr("drag_to", "Hold the button and drag to [x, y]."))
            .param(string("with", "Hold these while clicking: ctrl, shift or ctrl+shift."))
            .param(num("wheel", "Turn the wheel by this many points (up is positive).").range(-10000.0, 10000.0))
            .param(string("text", "Then type this into the field that has the keyboard."))
            .param(string("key", "Then press this key: \"ctrl+k\", \"enter\", \"f\", \"escape\"."))
            .param(arr("size", "Window size [width, height] (default [1600, 900], kept between calls)."))
            .param(string("picture", "Save a picture of the editor here (.png or .jpg)."))
            .param(boolean("world", "false leaves the world out of the picture, which is much faster."))
            .param(boolean("widgets", "Also list what is on screen: [{label, kind, at}]."))
            .returns("{picture?, widgets?, toasts, selection}")
            .run(remote::run),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_naturally() {
        assert_eq!(count_text(0, "issue", "no issues found"), "no issues found");
        assert_eq!(count_text(1, "issue", "-"), "1 issue");
        assert_eq!(count_text(3, "issue", "-"), "3 issues");
    }

    #[test]
    fn result_ids_of_any_shape() {
        assert_eq!(result_ids(&json!({"id": 4})), vec![4]);
        assert_eq!(result_ids(&json!({"new_ids": [5, 6]})), vec![5, 6]);
        assert_eq!(result_ids(&json!({"entities": [{"id": 9}]})), vec![9]);
        assert!(result_ids(&json!({})).is_empty());
    }

    #[test]
    fn issues_and_paths_are_parsed() {
        let v = json!({"issues": [{"id": 3, "kind": "floating", "severity": "warning", "message": "0.4 m above the ground", "position": [1, 2, 3]}, {"kind": "x"}]});
        let is = parse_issues(&v);
        assert_eq!(is.len(), 2);
        assert_eq!(is[0].id, 3);
        assert_eq!(is[0].position, Some([1.0, 2.0, 3.0]));
        assert_eq!(is[1].severity, "info");
        let mut p = vec![];
        paths_in(&json!({"results": [{"path": "a.glb", "why": "name"}, {"asset": {"path": "b.gltf"}}]}), &mut p);
        assert_eq!(p, vec!["a.glb", "b.gltf"]);
    }

    #[test]
    fn tools_are_registered_and_validate() {
        let t = crate::tools::find("studio").expect("studio tool");
        t.validate(&json!({"open": true, "gizmo": "rotate", "panels": {"hierarchy": false}})).unwrap();
        assert!(t.validate(&json!({"gizmo": "spin"})).is_err());
        assert!(crate::tools::find("studio_state").is_some());
    }

    #[test]
    fn local_history_remaps_respawned_ids() {
        let mut h = LocalHistory::default();
        h.done.push(Step { label: "a".into(), before: vec![(5, Some(json!({"id": 5})))], after: vec![(5, None)] });
        remap_ids(&mut h, &[(5, 9)]);
        assert_eq!(h.done[0].before[0].0, 9);
        assert_eq!(h.done[0].before[0].1.as_ref().unwrap()["id"], 9);
    }
}
