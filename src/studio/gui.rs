//! The Studio's panels and viewport overlays, drawn with egui.
//!
//! `draw` is a pure function of a `View` (what the engine looks like this frame, gathered by `mod.rs`) and the
//! panel state in `GuiState`; it returns the `Action`s the person asked for. Nothing here touches the engine, so
//! the same code renders the README screenshot in a test (`preview_studio`) from a made-up scene.

use super::chrome::{self, Icon, ACCENT, BAD, DIM, WARN};
use super::forms::Form;
use super::inspector::{Fields, LightFields};
use super::math::{self, Cam, GizmoMode, Obb, Xf};
use super::panels::{create, dialogs, find_anything, menus, missions, settings_panel, tool_window, DEFAULT_SCENE};
use super::recipes::{self, Choices, Place, Recipe};
use super::tree::{self, Node};
use egui::{Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use glam::DVec3;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const AXIS: [Color32; 3] = [Color32::from_rgb(0xf0, 0x5a, 0x5a), Color32::from_rgb(0x7c, 0xdc, 0x5a), Color32::from_rgb(0x5a, 0x9c, 0xf0)];

/// One entity near the camera, for drawing and picking.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: u32,
    pub obb: Obb,
    /// The entity's origin in the site frame (absolute height).
    pub pivot: DVec3,
    /// Position, rotation and scale as stored on the entity (with snap_to_ground, position y is above the ground).
    pub stored: Xf,
    pub collider: bool,
    pub dynamic: bool,
}

/// An issue from `validate_world`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Issue {
    pub id: u32,
    pub kind: String,
    pub severity: String,
    pub message: String,
    pub position: Option<[f64; 3]>,
}

/// The ground around the view target, for a grid that follows the land.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub x0: f64,
    pub z0: f64,
    pub step: f64,
    /// Points per side; `h` holds n * n heights, row by row along x.
    pub n: usize,
    pub h: Arc<Vec<f32>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MissionRow {
    pub id: String,
    pub title: String,
    /// available, locked, active, done or failed
    pub state: String,
    pub category: String,
    pub nodes: usize,
}

/// A town, city district or road plan the architect keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlanRow {
    pub name: String,
    pub label: String,
    pub city: bool,
}

/// What the panels need gathered next frame (so that nothing costly is gathered for a hidden panel).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wants {
    /// The mouse ray, when the ground under it matters (brush, placing).
    pub ray: Option<(DVec3, DVec3)>,
    /// Radius of the ring drawn there.
    pub ring: f64,
    pub grid: bool,
    /// The list of scene files.
    pub files: bool,
    pub settings: bool,
    pub missions: bool,
    pub plans: bool,
}

/// Which of the tools the Studio builds on exist in this engine (other workstreams add some of them).
#[derive(Clone, Debug, Default)]
pub struct Avail {
    pub undo: bool,
    pub hierarchy: bool,
    pub set_parent: bool,
    pub transform: bool,
    pub duplicate: bool,
    pub place: bool,
    pub validate: bool,
    pub assets: bool,
    pub thumbs: bool,
}

/// Editor options that agents can set too (`studio` tool) and that persist while the engine runs.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Opts {
    pub gizmo: GizmoMode,
    /// Gizmo axes: the entity's own (true) or the site frame's.
    pub local: bool,
    pub snap: bool,
    pub snap_move: f64,
    pub snap_angle: f64,
    pub snap_scale: f64,
    pub grid: bool,
    pub colliders: bool,
    pub bounds: bool,
    pub top_view: bool,
    pub panels: Panels,
    /// Fly speed of the editor camera, m/s.
    pub cam_speed: f64,
    pub brush: Brush,
}

impl Default for Opts {
    fn default() -> Self {
        Opts { gizmo: GizmoMode::Translate, local: false, snap: false, snap_move: 0.5, snap_angle: 15.0, snap_scale: 0.1, grid: true, colliders: false, bounds: false, top_view: true, panels: Panels::default(), cam_speed: 12.0, brush: Brush::default() }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Panels {
    pub hierarchy: bool,
    pub inspector: bool,
    pub bottom: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Panels { hierarchy: true, inspector: true, bottom: true }
    }
}

/// The terrain brush.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Brush {
    /// "" = off, else raise, lower, flatten or clear.
    pub kind: String,
    pub radius: f64,
    pub strength: f64,
}

impl Default for Brush {
    fn default() -> Self {
        Brush { kind: String::new(), radius: 8.0, strength: 1.0 }
    }
}

/// What the engine looks like this frame.
#[derive(Clone, Debug, Default)]
pub struct View {
    /// The camera in the site frame (its viewport fields are filled in by `draw` from the window).
    pub eye: DVec3,
    pub fwd: DVec3,
    pub up: DVec3,
    pub fov_y: f64,
    pub items: Arc<Vec<Item>>,
    /// Entities near the camera left out of `items` because they are too small on screen to edit.
    pub items_hidden: usize,
    pub nodes: Arc<Vec<Node>>,
    pub selection: Vec<u32>,
    /// The first selected entity's JSON (as get_entity gives it).
    pub primary: Option<Value>,
    pub opts: Opts,
    pub paused: bool,
    pub physics_preview: bool,
    /// (setting, label, min, max, value)
    pub env: Vec<(&'static str, &'static str, f64, f64, f64)>,
    pub console: Vec<String>,
    pub history: Vec<String>,
    pub issues: Vec<Issue>,
    pub assets: Vec<String>,
    pub avail: Avail,
    pub toasts: Vec<String>,
    pub terrain_edits: usize,
    /// Ground height under the camera target, for the grid.
    pub ground_y: f64,
    pub fps: f32,
    pub body: String,
    pub grid: Option<Grid>,
    /// The ground under the mouse, and a ring round it that follows the land.
    pub cursor: Option<DVec3>,
    pub ring: Vec<DVec3>,
    pub choices: Arc<Choices>,
    pub scene: Option<String>,
    pub dirty: bool,
    pub scenes: Arc<Vec<String>>,
    pub prefabs: Arc<Vec<String>>,
    pub missions: Vec<MissionRow>,
    pub plans: Vec<PlanRow>,
    /// Current value of every setting (only while the Settings tab shows).
    pub settings: Value,
    /// What the engine is working on: the panels say so and wait.
    pub busy: Option<String>,
    pub form_result: Option<Result<String, String>>,
    /// A lint result for the script box: (source it was made for, result).
    pub lint: Option<(String, Value)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Select(Vec<u32>),
    /// Fly the camera: move in its own frame (right, up, forward metres) and turn (radians).
    Camera { mv: DVec3, yaw: f64, pitch: f64 },
    Frame(Vec<u32>),
    FramePoint(DVec3),
    /// Live gizmo preview: (id, stored transform) while dragging (not journaled).
    Preview(Vec<(u32, Xf)>),
    /// The drag ended: (id, before, after) stored transforms.
    Commit { mode: GizmoMode, moves: Vec<(u32, Xf, Xf)> },
    Update(Map<String, Value>),
    Light(Value),
    Delete(Vec<u32>),
    Duplicate(Vec<u32>),
    Reparent { ids: Vec<u32>, parent: u32 },
    Spawn(Value),
    DropAsset { path: String, origin: DVec3, dir: DVec3 },
    Command(String),
    Settings(Value),
    Paused(bool),
    Play,
    PhysicsPreview(bool),
    Undo,
    Redo,
    NewScene(&'static str),
    OpenScene(String),
    SaveScene(String),
    /// Run a tool that may take a while: the view says what is being made first.
    Run { label: String, tool: String, params: Map<String, Value> },
    /// Run a tool from its form and show the result there.
    RunForm { tool: String, params: Map<String, Value> },
    Copy(Vec<u32>),
    Paste(Option<(DVec3, DVec3)>),
    Ground(Vec<u32>),
    MakePrefab(String),
    GotoPlan(String),
    Mission { op: &'static str, id: String },
    MissionEditor,
    /// The game begins where the camera is now.
    StartHere,
    /// Change every selected entity: the same fields, and a position moved by the same amount.
    UpdateAll { ids: Vec<u32>, fields: Map<String, Value>, shift: [f64; 3], light: Option<Value> },
    /// Ask before doing this.
    Ask(Box<Action>),
    /// Everything between these two is one undo step.
    Begin(String),
    End,
    Lint(String),
    Validate,
    Fix,
    SearchAssets(String),
    Terrain { kind: String, origin: DVec3, dir: DVec3, radius: f64, strength: f64 },
    UndoTerrain,
    SetOpts(Opts),
    Toast(String),
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BottomTab {
    #[default]
    Assets,
    Missions,
    Console,
    History,
    Validation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RightTab {
    #[default]
    Inspector,
    World,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LeftTab {
    #[default]
    Scene,
    Create,
}

/// Something chosen in the Create panel or the asset list, waiting for a click in the view.
#[derive(Clone, Debug)]
pub(super) struct Placing {
    pub recipe: &'static Recipe,
    pub params: Map<String, Value>,
    /// Size on the ground, for the ring under the mouse.
    pub radius: f64,
    pub pts: Vec<[f64; 3]>,
}

/// One line of "Find anything".
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Hit {
    Command(usize),
    Recipe(&'static str),
    Scene(String),
    Setting(&'static str),
    Tool(&'static str),
    Entity(u32, String),
}

/// "Find anything" while it is open.
#[derive(Clone, Debug, Default)]
pub(super) struct Find {
    pub text: String,
    /// The marked line.
    pub at: usize,
    /// What matches; None = search again.
    pub hits: Option<Vec<Hit>>,
}

/// What a dialog over the window is asking.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Ask {
    SaveAs(String),
    Open(String),
    New,
    /// Unsaved changes: what was about to happen.
    Unsaved(Box<Action>),
    Drastic(Box<Action>),
    Prefab(String),
}

/// The scene tree flattened once, and again only when it changes.
#[derive(Default)]
struct RowCache {
    nodes: Arc<Vec<Node>>,
    search: String,
    expanded: Vec<u32>,
    rows: Vec<tree::Row>,
    index: HashMap<u32, usize>,
}

#[derive(Clone, Debug)]
struct Drag {
    mode: GizmoMode,
    axis: usize,
    origin: DVec3,
    dir: DVec3,
    start_t: f64,
    start_vec: DVec3,
    start_mouse: [f64; 2],
    before: Vec<(u32, Xf)>,
    last: Vec<(u32, Xf)>,
}

/// Panel state that only the editor window needs.
#[derive(Default)]
pub struct GuiState {
    pub search: String,
    pub expanded: HashSet<u32>,
    /// The inspector: (fields being edited, fields as last read).
    pub insp: Option<(Fields, Fields)>,
    drag: Option<Drag>,
    box_start: Option<Pos2>,
    pub console_input: String,
    pub asset_query: String,
    pub thumbs: HashMap<String, egui::TextureHandle>,
    pub thumb_wanted: Vec<String>,
    rename: Option<(u32, String)>,
    pub bottom: BottomTab,
    pub right: RightTab,
    pub left: LeftTab,
    pub top_zoom: f32,
    pub wants: Wants,
    rows: RowCache,
    /// The recipe open in the Create panel and what is filled in, kept per recipe.
    pub recipe: Option<&'static str>,
    pub vals: HashMap<&'static str, Map<String, Value>>,
    pub(super) placing: Option<Placing>,
    /// Where the last thing was made, so that another version can replace it.
    pub made: HashMap<&'static str, Vec<[f64; 3]>>,
    pub(super) ask: Option<Ask>,
    /// What to do once the scene is saved under a name.
    pub(super) then: Option<Action>,
    pub(super) find: Option<Find>,
    pub form: Option<Form>,
    pub settings_search: String,
    stroke: bool,
    /// The person has answered the question about unsaved work.
    pub(super) sure: bool,
    terrain_last: Option<DVec3>,
    /// The viewport rectangle of the last frame (points), and whether the pointer is over it.
    pub viewport: Option<Rect>,
    pub hover_viewport: bool,
    /// The right mouse button is held over the viewport: mouse look (the host hides and locks the cursor).
    pub looking: bool,
    /// The mouse ray over the view, last frame.
    ray: Option<(DVec3, DVec3)>,
    styled: bool,
}

fn heading(ui: &mut egui::Ui, text: &str) {
    chrome::section(ui, text);
}

/// Draw the whole editor for one frame. `ui` is the root of the window.
pub fn draw(ui: &mut egui::Ui, st: &mut GuiState, v: &View) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    if !st.styled {
        chrome::install(&ctx);
        st.styled = true;
    }
    let mut out = vec![];
    let mut opts = v.opts.clone();
    st.wants = Wants::default();
    if v.form_result.is_some() && let Some(f) = st.form.as_mut() {
        f.result = v.form_result.clone();
    }
    // the search opens from anywhere, also while typing
    if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::K)) {
        st.find = if st.find.is_some() { None } else { Some(Find::default()) };
    }
    let dialog = st.ask.is_some() || st.find.is_some() || v.busy.is_some();
    let typing = ctx.egui_wants_keyboard_input() || dialog;
    let screen = ctx.content_rect();
    let cam = Cam { x0: screen.min.x as f64, y0: screen.min.y as f64, ..Cam::looking(v.eye, v.fwd, v.up_or_y(), v.fov_y, screen.width() as f64, screen.height() as f64) };

    // ---------------------------------------------------------------- shortcuts
    if !typing {
        ctx.input(|i| {
            let cmd = i.modifiers.command;
            if cmd && i.key_pressed(Key::Z) {
                out.push(if i.modifiers.shift { Action::Redo } else { Action::Undo });
            } else if cmd && i.key_pressed(Key::Y) {
                out.push(Action::Redo);
            } else if cmd && i.key_pressed(Key::D) {
                if !v.selection.is_empty() {
                    out.push(Action::Duplicate(v.selection.clone()));
                }
            } else if cmd && i.key_pressed(Key::S) {
                match &v.scene {
                    Some(p) if !i.modifiers.shift => out.push(Action::SaveScene(p.clone())),
                    p => st.ask = Some(Ask::SaveAs(p.clone().unwrap_or(DEFAULT_SCENE.into()))),
                }
            } else if cmd && i.key_pressed(Key::O) {
                st.ask = Some(Ask::Open(String::new()));
            } else if cmd && i.key_pressed(Key::N) {
                st.ask = Some(Ask::New);
            } else if i.events.iter().any(|e| matches!(e, egui::Event::Copy)) {
                if !v.selection.is_empty() {
                    out.push(Action::Copy(v.selection.clone()));
                }
            } else if i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))) {
                out.push(Action::Paste(st.ray));
            } else if cmd && i.key_pressed(Key::A) {
                out.push(Action::Select(v.items.iter().map(|it| it.id).collect()));
            } else if !st.looking && !cmd {
                if i.key_pressed(Key::W) {
                    opts.gizmo = GizmoMode::Translate;
                }
                if i.key_pressed(Key::E) {
                    opts.gizmo = GizmoMode::Rotate;
                }
                if i.key_pressed(Key::R) {
                    opts.gizmo = GizmoMode::Scale;
                }
                if i.key_pressed(Key::F) && !v.selection.is_empty() {
                    out.push(Action::Frame(v.selection.clone()));
                }
                if i.key_pressed(Key::G) {
                    opts.grid = !opts.grid;
                }
                if i.key_pressed(Key::End) && !v.selection.is_empty() {
                    out.push(Action::Ground(v.selection.clone()));
                }
                if i.key_pressed(Key::Delete) && !v.selection.is_empty() {
                    out.push(Action::Delete(v.selection.clone()));
                }
                if i.key_pressed(Key::Escape) {
                    if st.drag.is_some() {
                        // cancel the drag: put everything back
                        if let Some(d) = st.drag.take() {
                            out.push(Action::Preview(d.before));
                        }
                    } else if st.placing.take().is_some() {
                        // nothing is placed
                    } else if !opts.brush.kind.is_empty() {
                        opts.brush.kind.clear();
                    } else {
                        out.push(Action::Select(vec![]));
                    }
                }
            }
        });
    }

    // ---------------------------------------------------------------- toolbar
    egui::Panel::top("studio_toolbar").exact_size(40.0).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            ui.label(RichText::new("Autbot Studio").color(ACCENT).strong().size(14.0));
            ui.add_space(6.0);
            menus(ui, st, v, &mut opts, &mut out);
            ui.separator();
            if chrome::icon_button(ui, Icon::Save, false, v.dirty || v.scene.is_none(), "Save the scene (Ctrl+S)").clicked() {
                match &v.scene {
                    Some(p) => out.push(Action::SaveScene(p.clone())),
                    None => st.ask = Some(Ask::SaveAs(DEFAULT_SCENE.into())),
                }
            }
            if chrome::icon_button(ui, Icon::Undo, false, true, "Undo (Ctrl+Z)").clicked() {
                out.push(Action::Undo);
            }
            if chrome::icon_button(ui, Icon::Redo, false, true, "Redo (Ctrl+Y)").clicked() {
                out.push(Action::Redo);
            }
            ui.separator();
            for (m, icon, tip) in [(GizmoMode::Translate, Icon::Move, "Move (W)"), (GizmoMode::Rotate, Icon::Rotate, "Rotate (E)"), (GizmoMode::Scale, Icon::Scale, "Scale (R)")] {
                if chrome::icon_button(ui, icon, opts.gizmo == m, true, tip).clicked() {
                    opts.gizmo = m;
                }
            }
            if ui.button(if opts.local { "Own axes" } else { "World axes" }).on_hover_text("Turn the handles with the entity, or keep them along the world").clicked() {
                opts.local = !opts.local;
            }
            if chrome::icon_button(ui, Icon::Magnet, opts.snap, true, &format!("Snap: {} m, {}°, {} scale. Steps are under World", opts.snap_move, opts.snap_angle, opts.snap_scale)).clicked() {
                opts.snap = !opts.snap;
            }
            if chrome::icon_button(ui, Icon::Grid, opts.grid, true, "Ground grid (G)").clicked() {
                opts.grid = !opts.grid;
            }
            ui.separator();
            if chrome::icon_button(ui, if v.paused { Icon::Play } else { Icon::Pause }, v.paused, true, if v.paused { "The world stands still. Click to let scripts, physics and the clock run" } else { "Hold the world still (scripts, physics, the clock)" }).clicked() {
                out.push(Action::Paused(!v.paused));
            }
            if chrome::icon_button(ui, Icon::Physics, v.physics_preview, true, "Try the physics; click again to put everything back").clicked() {
                out.push(Action::PhysicsPreview(!v.physics_preview));
            }
            ui.add_space(4.0);
            if chrome::primary(ui, "Play here").on_hover_text("Walk from the camera's spot. Esc comes back.").clicked() {
                out.push(Action::Play);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").on_hover_text("Back to the game (F1)").clicked() {
                    out.push(Action::Close);
                }
                ui.add_space(4.0);
                if ui.add(egui::Button::new(RichText::new("Find anything   Ctrl+K").color(DIM)).min_size(Vec2::new(170.0, 24.0))).on_hover_text("Commands, things to create, entities, scenes, settings and every engine tool").clicked() {
                    st.find = Some(Find::default());
                }
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{:.0} fps", v.fps)).color(DIM).size(11.5));
                let name = v.scene.as_deref().map(|p| tree::short_mesh(p).trim_end_matches(".json").to_string()).unwrap_or("Not saved yet".into());
                ui.add(egui::Label::new(RichText::new(format!("{name}{}", if v.dirty { " •" } else { "" })).size(12.0).color(if v.dirty { WARN } else { DIM })).truncate()).on_hover_text(if v.dirty { "There are changes that are not saved" } else { "Saved" });
            });
        });
    });

    // ---------------------------------------------------------------- hierarchy
    if opts.panels.hierarchy {
        egui::Panel::left("studio_hierarchy").default_size(270.0).min_size(220.0).resizable(true).show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.left, LeftTab::Scene, "Scene");
                ui.selectable_value(&mut st.left, LeftTab::Create, "Create");
            });
            ui.separator();
            match st.left {
                LeftTab::Scene => hierarchy(ui, st, v, &mut out),
                LeftTab::Create => create(ui, st, v, &mut out),
            }
        });
    }

    // ---------------------------------------------------------------- inspector / world
    if opts.panels.inspector {
        egui::Panel::right("studio_inspector").default_size(310.0).min_size(240.0).resizable(true).show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.right, RightTab::Inspector, "Inspector");
                ui.selectable_value(&mut st.right, RightTab::World, "World");
                ui.selectable_value(&mut st.right, RightTab::Settings, "Settings");
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match st.right {
                RightTab::Inspector => inspector(ui, st, v, &mut out),
                RightTab::World => world_panel(ui, v, &mut opts, &mut out),
                RightTab::Settings => settings_panel(ui, st, v, &mut out),
            });
        });
    }

    // ---------------------------------------------------------------- bottom tabs
    if opts.panels.bottom {
        egui::Panel::bottom("studio_bottom").default_size(204.0).min_size(110.0).resizable(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.bottom, BottomTab::Assets, "Assets");
                ui.selectable_value(&mut st.bottom, BottomTab::Missions, "Missions");
                ui.selectable_value(&mut st.bottom, BottomTab::Console, "Console");
                ui.selectable_value(&mut st.bottom, BottomTab::History, "History");
                let n = v.issues.len();
                ui.selectable_value(&mut st.bottom, BottomTab::Validation, if n > 0 { format!("Validation ({n})") } else { "Validation".into() });
            });
            ui.separator();
            match st.bottom {
                BottomTab::Assets => assets(ui, st, v, &mut out),
                BottomTab::Missions => missions(ui, st, v, &mut out),
                BottomTab::Console => console(ui, st, v, &mut out),
                BottomTab::History => history(ui, v, &mut out),
                BottomTab::Validation => validation(ui, v, &mut out),
            }
        });
    }

    // ---------------------------------------------------------------- viewport
    egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
        let rect = ui.available_rect_before_wrap();
        st.viewport = Some(rect);
        let resp = ui.interact(rect, egui::Id::unique("studio_viewport"), Sense::click_and_drag());
        st.hover_viewport = resp.hovered() || resp.dragged();
        let painter = ui.painter_at(rect);
        viewport(ui, &painter, rect, &resp, &cam, st, v, &mut opts, &mut out);
        if opts.top_view {
            top_view(ui, rect, &cam, st, v, &mut out);
        }
        // toasts, newest at the bottom
        let mut y = rect.max.y - 12.0;
        for t in v.toasts.iter().rev().take(4) {
            let g = painter.layout_no_wrap(t.clone(), FontId::proportional(13.0), Color32::WHITE);
            let r = Rect::from_min_size(Pos2::new(rect.center().x - g.size().x * 0.5 - 10.0, y - g.size().y - 8.0), g.size() + Vec2::new(20.0, 8.0));
            painter.rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(0x10, 0x16, 0x1e, 0xe8));
            painter.galley(r.min + Vec2::new(10.0, 4.0), g, Color32::WHITE);
            y = r.min.y - 6.0;
        }
    });

    dialogs(&ctx, st, v, &mut out);
    find_anything(&ctx, st, v, &mut opts, &mut out);
    tool_window(&ctx, st, v, &mut out);
    if let Some(b) = &v.busy {
        egui::Modal::new(egui::Id::unique("studio_busy")).show(&ctx, |ui| {
            ui.set_width(300.0);
            ui.label(RichText::new(b).size(15.0));
            chrome::note(ui, "The view stands still until it is done.");
        });
        ctx.request_repaint();
    }
    // Paste only arrives when the clipboard holds text, so copying puts some there
    if let Some(n) = out.iter().find_map(|a| if let Action::Copy(ids) = a { Some(ids.len()) } else { None }) {
        ctx.copy_text(format!("{n} entities from Autbot Studio"));
    }
    if let Some(i) = out.iter().position(|a| matches!(a, Action::Ask(_)))
        && let Action::Ask(a) = out.remove(i)
    {
        st.ask = Some(Ask::Drastic(a));
    }
    // opening another scene over unsaved work asks first, wherever it was asked for
    if let Some(i) = out.iter().position(|a| matches!(a, Action::OpenScene(_) | Action::NewScene(_)))
        && !std::mem::take(&mut st.sure)
        && v.dirty
    {
        let a = out.remove(i);
        st.ask = Some(Ask::Unsaved(Box::new(a)));
    }
    if opts != v.opts {
        out.push(Action::SetOpts(opts));
    }
    out
}

impl View {
    fn up_or_y(&self) -> DVec3 {
        if self.up.length_squared() > 0.5 { self.up } else { DVec3::Y }
    }

    /// The ground under the mouse, else a point ahead of the camera.
    pub fn cursor_or_ahead(&self) -> [f64; 3] {
        let ahead = self.eye + DVec3::new(self.fwd.x, 0.0, self.fwd.z).normalize_or_zero() * 15.0;
        self.cursor.unwrap_or(DVec3::new(ahead.x, self.ground_y, ahead.z)).to_array()
    }

    pub fn item(&self, id: u32) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }
}

fn hierarchy(ui: &mut egui::Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    heading(ui, "Scene");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut st.search).hint_text("Search name, mesh, tag, #id").desired_width(f32::INFINITY));
    });
    let sel = !v.selection.is_empty();
    ui.horizontal(|ui| {
        ui.menu_button("Add", |ui| {
            for (mesh, name) in [("cube", "Cube"), ("sphere", "Sphere"), ("cylinder", "Cylinder"), ("cone", "Cone"), ("plane", "Plane")] {
                if ui.button(name).clicked() {
                    out.push(Action::Spawn(json!({"mesh": mesh, "name": mesh})));
                    ui.close();
                }
            }
            if ui.button("Light").clicked() {
                out.push(Action::Spawn(json!({"mesh": "sphere", "name": "light", "scale": [0.3, 0.3, 0.3], "emissive": 4.0, "_light": "lamp"})));
                ui.close();
            }
            ui.separator();
            if ui.button("Town, people, effects...").clicked() {
                st.left = LeftTab::Create;
                ui.close();
            }
        });
        if ui.add_enabled(sel, egui::Button::new("Duplicate")).on_hover_text("Ctrl+D").clicked() {
            out.push(Action::Duplicate(v.selection.clone()));
        }
        if ui.add_enabled(sel, egui::Button::new("Delete")).on_hover_text("Del").clicked() {
            out.push(Action::Delete(v.selection.clone()));
        }
    });
    chrome::note(ui, match (v.nodes.len(), v.selection.len()) {
        (0, _) => "Nothing here yet. Add a shape, or open the Create tab.".to_string(),
        (n, 0) => format!("{} entit{}", thousands(n), if n == 1 { "y" } else { "ies" }),
        (n, s) => format!("{} of {} selected", thousands(s), thousands(n)),
    });
    ui.separator();
    // the tree is flattened again only when something about it changed
    if !Arc::ptr_eq(&st.rows.nodes, &v.nodes) || st.rows.search != st.search || st.rows.expanded.len() != st.expanded.len() || st.rows.expanded.iter().any(|e| !st.expanded.contains(e)) {
        st.rows = RowCache {
            nodes: v.nodes.clone(),
            search: st.search.clone(),
            expanded: st.expanded.iter().copied().collect(),
            rows: tree::build_rows(&v.nodes, &st.expanded, &st.search),
            index: v.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect(),
        };
    }
    let cache = std::mem::take(&mut st.rows);
    let rows = &cache.rows;
    let sel_set: HashSet<u32> = v.selection.iter().copied().collect();
    let row_h = 21.0;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
        for r in &rows[range] {
            let Some(n) = cache.index.get(&r.id).and_then(|i| v.nodes.get(*i)) else { continue };
            ui.horizontal(|ui| {
                ui.add_space(r.depth as f32 * 14.0);
                if r.has_children {
                    let (ar, aresp) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::click());
                    chrome::paint(ui.painter(), ar, if r.expanded { Icon::ChevronDown } else { Icon::ChevronRight }, if aresp.hovered() { ACCENT } else { DIM });
                    if aresp.clicked() && !st.expanded.remove(&r.id) {
                        st.expanded.insert(r.id);
                    }
                } else {
                    ui.add_space(14.0);
                }
                if st.rename.as_ref().is_some_and(|(id, _)| *id == r.id) {
                    let (_, text) = st.rename.as_mut().unwrap();
                    let resp = ui.add(egui::TextEdit::singleline(text).desired_width(140.0));
                    resp.request_focus();
                    if resp.lost_focus() {
                        let (id, name) = st.rename.take().unwrap();
                        if !ui.input(|i| i.key_pressed(Key::Escape)) {
                            let mut m = Map::new();
                            m.insert("id".into(), json!(id));
                            m.insert("name".into(), json!(name));
                            out.push(Action::Update(m));
                        }
                    }
                    return;
                }
                let selected = sel_set.contains(&r.id);
                let id = egui::Id::unique(("studio_row", r.id));
                let resp = ui
                    .dnd_drag_source(id, r.id, |ui| {
                        let txt = RichText::new(n.label()).size(12.5);
                        ui.add(egui::Button::selectable(selected, if selected { txt.color(ACCENT) } else { txt }).frame_when_inactive(false))
                    })
                    .inner;
                // drop another row on this one to make it the parent
                if let Some(child) = resp.dnd_release_payload::<u32>() {
                    let child = *child;
                    let ids = if v.selection.contains(&child) { v.selection.clone() } else { vec![child] };
                    if ids.iter().any(|c| tree::would_cycle(&v.nodes, *c, r.id)) {
                        out.push(Action::Toast("cannot parent an entity under its own child".into()));
                    } else {
                        out.push(Action::Reparent { ids, parent: r.id });
                    }
                }
                if resp.clicked() {
                    let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                    let mut s = if add { v.selection.clone() } else { vec![] };
                    if add && s.contains(&r.id) {
                        s.retain(|x| *x != r.id);
                    } else {
                        s.push(r.id);
                    }
                    out.push(Action::Select(s));
                }
                if resp.double_clicked() {
                    out.push(Action::Frame(vec![r.id]));
                }
                resp.context_menu(|ui| {
                    if ui.button("Rename").clicked() {
                        st.rename = Some((r.id, n.name.clone()));
                        ui.close();
                    }
                    if ui.button("Frame (F)").clicked() {
                        out.push(Action::Frame(vec![r.id]));
                        ui.close();
                    }
                    if ui.button("Drop to the ground (End)").clicked() {
                        out.push(Action::Ground(vec![r.id]));
                        ui.close();
                    }
                    if ui.button("Save as prefab...").clicked() {
                        if !v.selection.contains(&r.id) {
                            out.push(Action::Select(vec![r.id]));
                        }
                        st.ask = Some(Ask::Prefab(if n.name.is_empty() { "prefab".into() } else { n.name.clone() }));
                        ui.close();
                    }
                    if ui.button("Duplicate (Ctrl+D)").clicked() {
                        out.push(Action::Duplicate(vec![r.id]));
                        ui.close();
                    }
                    if ui.button("Delete (Del)").clicked() {
                        out.push(Action::Delete(vec![r.id]));
                        ui.close();
                    }
                    if n.parent != 0 && ui.button("Unparent").clicked() {
                        out.push(Action::Reparent { ids: vec![r.id], parent: 0 });
                        ui.close();
                    }
                });
            });
        }
    });
    st.rows = cache;
}

/// 12345 -> "12,345".
fn thousands(n: usize) -> String {
    let s = n.to_string();
    s.as_bytes().rchunks(3).rev().map(|c| std::str::from_utf8(c).unwrap_or("")).collect::<Vec<_>>().join(",")
}

fn vec3_row(ui: &mut egui::Ui, label: &str, v: &mut [f64; 3], speed: f64) -> egui::Response {
    ui.horizontal(|ui| {
        chrome::label(ui, label, 66.0, DIM);
        let mut r = ui.add(egui::DragValue::new(&mut v[0]).speed(speed).max_decimals(3).prefix("x "));
        r |= ui.add(egui::DragValue::new(&mut v[1]).speed(speed).max_decimals(3).prefix("y "));
        r |= ui.add(egui::DragValue::new(&mut v[2]).speed(speed).max_decimals(3).prefix("z "));
        r
    })
    .inner
}

fn labeled<R>(ui: &mut egui::Ui, label: &str, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        chrome::label(ui, label, 66.0, DIM);
        f(ui)
    })
    .inner
}

/// A field is committed when a drag ends, Enter is pressed or focus leaves it.
fn done(r: &egui::Response) -> bool {
    r.drag_stopped() || r.lost_focus() || (r.changed() && !r.dragged() && !r.has_focus())
}

fn inspector(ui: &mut egui::Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    let Some(src) = &v.primary else {
        st.insp = None;
        ui.add_space(12.0);
        ui.label("Nothing selected");
        chrome::note(ui, "Click something in the view or the scene list. Drag a box to select several; Ctrl or Shift adds.");
        return;
    };
    let fresh = Fields::from_entity(src);
    // reload when another entity is selected or the entity changed elsewhere (an agent, a script) and the
    // person is not in the middle of editing it
    // (a gizmo drag in the view also "uses the pointer", but then the fields should follow the entity live)
    let editing = ui.ctx().egui_wants_keyboard_input() || (ui.ctx().egui_is_using_pointer() && st.drag.is_none());
    let reload = match &st.insp {
        None => true,
        Some((_, orig)) => orig.id != fresh.id || (!editing && *orig != fresh),
    };
    if reload {
        st.insp = Some((fresh.clone(), fresh));
    }
    let (f, orig) = st.insp.as_mut().unwrap();
    if v.selection.len() > 1 {
        ui.label(RichText::new(format!("{} selected. What you change here changes on all of them; a move shifts them together.", thousands(v.selection.len()))).color(WARN).size(11.5));
    }
    let mut commit = false;
    heading(ui, "Entity");
    labeled(ui, "id", |ui| ui.label(RichText::new(format!("#{}{}", f.id, if f.parent != 0 { format!("   parent #{}", f.parent) } else { String::new() })).monospace()));
    commit |= done(&labeled(ui, "name", |ui| ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(f32::INFINITY))));
    commit |= done(&labeled(ui, "mesh", |ui| ui.add(egui::TextEdit::singleline(&mut f.mesh).desired_width(f32::INFINITY))));
    if !f.body.is_empty() {
        labeled(ui, "body", |ui| ui.label(&f.body));
    }
    ui.add_space(4.0);
    heading(ui, "Transform");
    commit |= done(&vec3_row(ui, "position", &mut f.position, 0.05));
    commit |= done(&vec3_row(ui, "rotation", &mut f.rotation, 0.5));
    commit |= done(&vec3_row(ui, "scale", &mut f.scale, 0.01));
    ui.horizontal(|ui| {
        ui.add_space(70.0);
        commit |= ui.checkbox(&mut f.snap_to_ground, "snap to ground").changed();
    });
    ui.add_space(4.0);
    heading(ui, "Look");
    commit |= labeled(ui, "colour", |ui| ui.color_edit_button_rgb(&mut f.color)).changed() && !ui.ctx().egui_is_using_pointer();
    commit |= done(&labeled(ui, "emissive", |ui| ui.add(egui::DragValue::new(&mut f.emissive).speed(0.05).range(0.0..=1000.0))));
    commit |= done(&labeled(ui, "animation", |ui| ui.add(egui::TextEdit::singleline(&mut f.animation).hint_text("clip name").desired_width(120.0))));
    ui.add_space(4.0);
    if (f.mesh.ends_with(".glb") || f.mesh.ends_with(".gltf") || src["data"]["shading"] == "skin")
        && let Ok(mut data) = serde_json::from_str::<Value>(if f.data.trim().is_empty() { "null" } else { &f.data })
        && (data.is_null() || data.is_object())
        && (data["character_detail"].is_null() || data["character_detail"].is_object())
    {
        ui.collapsing("Skin detail", |ui| {
            for k in crate::charstudio::DETAIL_CHANNELS {
                let mut value = data["character_detail"][k].as_f64().unwrap_or(0.0);
                let response = labeled(ui, k, |ui| ui.add(egui::Slider::new(&mut value, 0.0..=1.0)));
                if response.changed() {
                    data["character_detail"][k] = json!(value);
                    f.data = serde_json::to_string_pretty(&data).unwrap();
                }
                commit |= done(&response);
            }
        });
    }
    heading(ui, "Physics");
    ui.horizontal(|ui| {
        ui.add_space(70.0);
        commit |= ui.checkbox(&mut f.collider, "collider").changed();
        commit |= ui.checkbox(&mut f.dynamic, "dynamic").changed();
        commit |= ui.checkbox(&mut f.upright, "upright").changed();
    });
    commit |= done(&labeled(ui, "material", |ui| ui.add(egui::TextEdit::singleline(&mut f.material).hint_text("stone, wood, iron...").desired_width(120.0))));
    commit |= done(&labeled(ui, "mass kg", |ui| {
        let r = ui.add(egui::DragValue::new(&mut f.mass).speed(1.0).range(0.0..=1.0e12));
        ui.label(RichText::new(if f.mass == 0.0 { format!("auto: {:.1} kg", f.mass_in_effect) } else { String::new() }).size(11.0).color(DIM));
        r
    }));
    commit |= done(&labeled(ui, "density", |ui| ui.add(egui::DragValue::new(&mut f.density).speed(5.0).range(0.0..=1.0e6).suffix(" kg/m3"))));
    ui.add_space(4.0);
    heading(ui, "Light");
    let mut light_changed = false;
    let mut has = f.light.is_some();
    if ui.checkbox(&mut has, "carries a light").changed() {
        f.light = if has { Some(LightFields::default()) } else { None };
        light_changed = true;
    }
    if let Some(l) = f.light.as_mut() {
        light_changed |= labeled(ui, "colour", |ui| ui.color_edit_button_rgb(&mut l.color)).changed() && !ui.ctx().egui_is_using_pointer();
        light_changed |= done(&labeled(ui, "bright", |ui| ui.add(egui::DragValue::new(&mut l.brightness).speed(0.05).range(0.0..=10000.0))));
        light_changed |= done(&labeled(ui, "range m", |ui| ui.add(egui::DragValue::new(&mut l.range).speed(0.2).range(0.1..=1000.0))));
        light_changed |= done(&labeled(ui, "spot deg", |ui| ui.add(egui::DragValue::new(&mut l.spot).speed(0.5).range(0.0..=179.0))));
        light_changed |= done(&labeled(ui, "flicker", |ui| ui.add(egui::Slider::new(&mut l.flicker, 0.0..=1.0))));
        ui.horizontal(|ui| {
            ui.add_space(70.0);
            light_changed |= ui.checkbox(&mut l.on, "on").changed();
        });
    }
    ui.add_space(4.0);
    heading(ui, "Tags and data");
    commit |= done(&labeled(ui, "tags", |ui| ui.add(egui::TextEdit::singleline(&mut f.tags).hint_text("comma, separated").desired_width(f32::INFINITY))));
    let data_ok = f.data.trim().is_empty() || serde_json::from_str::<Value>(&f.data).is_ok();
    let r = ui.add(egui::TextEdit::multiline(&mut f.data).code_editor().desired_rows(3).desired_width(f32::INFINITY).hint_text("{ \"json\": true }"));
    if !data_ok {
        ui.label(RichText::new("not valid JSON").color(BAD).size(11.0));
    }
    commit |= r.lost_focus() && data_ok;
    ui.add_space(4.0);
    heading(ui, "Script (Rhai)");
    let r = ui.add(egui::TextEdit::multiline(&mut f.script).code_editor().desired_rows(6).desired_width(f32::INFINITY).hint_text("fn update(dt) { ... }"));
    ui.horizontal(|ui| {
        if ui.button("Lint").clicked() {
            out.push(Action::Lint(f.script.clone()));
        }
        if ui.add_enabled(f.script != orig.script, egui::Button::new("Apply script")).clicked() {
            commit = true;
        }
    });
    if r.changed() {
        // lint as you type, at most when the text changes
        out.push(Action::Lint(f.script.clone()));
    }
    if let Some((src, res)) = &v.lint
        && *src == f.script
        && !f.script.trim().is_empty()
    {
        if res["ok"].as_bool() == Some(true) {
            ui.label(RichText::new("script OK").color(ACCENT).size(11.0));
        }
        for e in res["errors"].as_array().into_iter().flatten().take(6) {
            ui.label(RichText::new(format!("line {}: {}", e["line"], e["message"].as_str().unwrap_or(""))).color(BAD).size(11.0));
        }
        for w in res["warnings"].as_array().into_iter().flatten().take(4) {
            ui.label(RichText::new(format!("line {}: {}", w["line"], w["message"].as_str().unwrap_or(""))).color(WARN).size(11.0));
        }
    }
    if commit {
        match f.update_params(orig) {
            Ok(Some(mut p)) => {
                if v.selection.len() > 1 {
                    // the position moves all by the same amount, everything else becomes the same
                    let shift = if p.remove("position").is_some() { std::array::from_fn(|i| f.position[i] - orig.position[i]) } else { [0.0; 3] };
                    p.remove("id");
                    out.push(Action::UpdateAll { ids: v.selection.clone(), fields: p, shift, light: None });
                } else {
                    out.push(Action::Update(p));
                }
                *orig = Fields { script: f.script.clone(), ..f.clone() };
            }
            Ok(None) => {}
            Err(e) => out.push(Action::Toast(e)),
        }
    }
    if light_changed && let Some(p) = f.light_params(orig) {
        if v.selection.len() > 1 {
            out.push(Action::UpdateAll { ids: v.selection.clone(), fields: Map::new(), shift: [0.0; 3], light: Some(p) });
        } else {
            out.push(Action::Light(p));
        }
        orig.light = f.light.clone();
    }
}

fn world_panel(ui: &mut egui::Ui, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    heading(ui, "Time and weather");
    for (key, label, lo, hi, val) in &v.env {
        let mut x = *val;
        let r = labeled(ui, label, |ui| {
            let s = egui::Slider::new(&mut x, *lo..=*hi);
            ui.add(match *key {
                "time_of_day" => s.custom_formatter(|h, _| format!("{:02}:{:02}", h as i64 % 24, (h * 60.0).round() as i64 % 60)),
                "fog_density" => s.logarithmic(true).smallest_positive(1e-5).custom_formatter(|f, _| format!("{:.2} /km", f * 1000.0)),
                "time_scale" => s.logarithmic(true).max_decimals(1).suffix("x"),
                _ => s.max_decimals(2),
            })
        });
        if (r.drag_stopped() || (r.changed() && !r.dragged())) && x != *val {
            out.push(Action::Settings(json!({ *key: x })));
        }
    }
    ui.add_space(6.0);
    heading(ui, "Terrain brush");
    ui.horizontal_wrapped(|ui| {
        for k in ["", "raise", "lower", "flatten", "clear"] {
            let label = if k.is_empty() { "off" } else { k };
            if ui.selectable_label(opts.brush.kind == k, label).clicked() {
                opts.brush.kind = k.to_string();
            }
        }
    });
    if !opts.brush.kind.is_empty() {
        labeled(ui, "radius", |ui| ui.add(egui::Slider::new(&mut opts.brush.radius, 1.0..=200.0).logarithmic(true).suffix(" m")));
        if matches!(opts.brush.kind.as_str(), "raise" | "lower") {
            labeled(ui, "height", |ui| ui.add(egui::Slider::new(&mut opts.brush.strength, 0.1..=20.0).logarithmic(true).suffix(" m")));
        }
    }
    chrome::note(ui, if opts.brush.kind.is_empty() { "Pick one, then click or drag in the view.".to_string() } else { "Click or drag in the view. One stroke is one undo. Esc stops.".to_string() });
    let max = crate::engine::Engine::MAX_TERRAIN_EDITS;
    if v.terrain_edits * 10 > max * 9 {
        ui.label(RichText::new(format!("{} of {} terrain edits used", thousands(v.terrain_edits), thousands(max))).color(WARN));
    }
    ui.add_space(6.0);
    heading(ui, "Snapping");
    labeled(ui, "move m", |ui| ui.add(egui::DragValue::new(&mut opts.snap_move).speed(0.05).range(0.01..=100.0)));
    labeled(ui, "angle deg", |ui| ui.add(egui::DragValue::new(&mut opts.snap_angle).speed(0.5).range(1.0..=90.0)));
    labeled(ui, "scale", |ui| ui.add(egui::DragValue::new(&mut opts.snap_scale).speed(0.01).range(0.01..=1.0)));
    ui.add_space(6.0);
    heading(ui, "Camera");
    labeled(ui, "speed m/s", |ui| ui.add(egui::Slider::new(&mut opts.cam_speed, 1.0..=2000.0).logarithmic(true)));
    ui.label(RichText::new("Hold the right mouse button: look, WASD move, Q/E down/up, Shift faster, wheel changes speed. F frames the selection.").size(11.0).color(DIM));
}

fn assets(ui: &mut egui::Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut st.asset_query).hint_text(if v.avail.assets { "Search the asset library" } else { "Filter glTF files in the working folder" }).desired_width(260.0));
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search assets"));
        if ui.button("Search").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
            out.push(Action::SearchAssets(st.asset_query.clone()));
        }
        ui.label(RichText::new("Drag a model into the view to place it.").size(11.0).color(DIM));
    });
    let mut prims: Vec<String> = ["cube", "sphere", "cylinder", "cone", "plane", "tree:oak", "tree:pine"].iter().map(|s| s.to_string()).collect();
    prims.extend(v.prefabs.iter().map(|p| format!("prefab:{p}")));
    prims.extend(v.assets.iter().cloned());
    egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
        ui.horizontal(|ui| {
            for path in &prims {
                let id = egui::Id::unique(("studio_asset", path.as_str()));
                ui.dnd_drag_source(id, path.clone(), |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(84.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(80.0, 80.0), Sense::hover());
                        ui.painter().rect_filled(r, 6.0, Color32::from_rgb(0x1a, 0x21, 0x2c));
                        if let Some(t) = st.thumbs.get(path) {
                            ui.painter().image(t.id(), r.shrink(2.0), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                        } else {
                            if v.avail.thumbs && !path.starts_with("tree:") && !path.starts_with("prefab:") && path.contains('.') && !st.thumb_wanted.contains(path) {
                                st.thumb_wanted.push(path.clone());
                            }
                            icon_for(ui.painter(), r, path);
                        }
                        let name = path.strip_prefix("prefab:").or(path.strip_prefix("tree:")).unwrap_or(tree::short_mesh(path)).trim_end_matches(".glb").trim_end_matches(".gltf");
                        ui.add(egui::Label::new(RichText::new(name).size(11.0)).truncate()).on_hover_text(path);
                    });
                });
            }
        });
    });
}

/// A little drawing for an asset without a thumbnail.
fn icon_for(p: &egui::Painter, r: Rect, path: &str) {
    let c = r.center();
    let col = Color32::from_rgb(0x8a, 0xa0, 0xb8);
    let s = Stroke::new(1.6, col);
    match path {
        "cube" => {
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(-5.0, 5.0), Vec2::splat(30.0)), 0.0, s, egui::StrokeKind::Middle);
            p.rect_stroke(Rect::from_center_size(c + Vec2::new(5.0, -5.0), Vec2::splat(30.0)), 0.0, s, egui::StrokeKind::Middle);
        }
        "sphere" => {
            p.circle_stroke(c, 18.0, s);
            p.line_segment([c + Vec2::new(-18.0, 0.0), c + Vec2::new(18.0, 0.0)], Stroke::new(1.0, col));
        }
        "cylinder" | "cone" => {
            p.line_segment([c + Vec2::new(-15.0, 18.0), c + Vec2::new(15.0, 18.0)], s);
            if path == "cone" {
                p.line_segment([c + Vec2::new(-15.0, 18.0), c + Vec2::new(0.0, -20.0)], s);
                p.line_segment([c + Vec2::new(15.0, 18.0), c + Vec2::new(0.0, -20.0)], s);
            } else {
                p.line_segment([c + Vec2::new(-15.0, 18.0), c + Vec2::new(-15.0, -18.0)], s);
                p.line_segment([c + Vec2::new(15.0, 18.0), c + Vec2::new(15.0, -18.0)], s);
                p.line_segment([c + Vec2::new(-15.0, -18.0), c + Vec2::new(15.0, -18.0)], s);
            }
        }
        "plane" => {
            let q = [c + Vec2::new(-22.0, 8.0), c + Vec2::new(4.0, -12.0), c + Vec2::new(22.0, -4.0), c + Vec2::new(-4.0, 14.0)];
            p.add(egui::Shape::closed_line(q.to_vec(), s));
        }
        _ if path.starts_with("tree:") => {
            p.line_segment([c + Vec2::new(0.0, 22.0), c + Vec2::new(0.0, 4.0)], Stroke::new(3.0, Color32::from_rgb(0x8a, 0x6a, 0x4a)));
            p.circle_filled(c + Vec2::new(0.0, -6.0), 15.0, Color32::from_rgb(0x4a, 0x8a, 0x4a));
        }
        _ if path.starts_with("prefab:") => chrome::paint(p, r.shrink(20.0), Icon::Building, ACCENT),
        _ => {
            p.text(c, Align2::CENTER_CENTER, "glTF", FontId::proportional(14.0), col);
        }
    }
}

fn console(ui: &mut egui::Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    let h = ui.available_height() - 28.0;
    egui::ScrollArea::vertical().max_height(h.max(20.0)).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
        for l in &v.console {
            let col = if l.contains("error") { BAD } else if l.starts_with('>') { ACCENT } else { DIM };
            ui.label(RichText::new(l).monospace().size(11.5).color(col));
        }
    });
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut st.console_input).font(egui::TextStyle::Monospace).hint_text("console command (help)").desired_width(f32::INFINITY));
        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            let line = std::mem::take(&mut st.console_input);
            if !line.trim().is_empty() {
                out.push(Action::Command(line));
            }
            r.request_focus();
        }
    });
}

fn history(ui: &mut egui::Ui, v: &View, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if ui.button("Undo").clicked() {
            out.push(Action::Undo);
        }
        if ui.button("Redo").clicked() {
            out.push(Action::Redo);
        }
        if !v.avail.undo {
            ui.label(RichText::new("Studio's own history (the engine journal is not in this build)").size(11.0).color(DIM));
        }
    });
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        if v.history.is_empty() {
            ui.label(RichText::new("No changes yet").color(DIM));
        }
        for l in &v.history {
            ui.label(RichText::new(l).monospace().size(11.5));
        }
    });
}

fn validation(ui: &mut egui::Ui, v: &View, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        if ui.add_enabled(v.avail.validate, egui::Button::new("Validate around camera")).clicked() {
            out.push(Action::Validate);
        }
        if ui.add_enabled(v.avail.validate && !v.issues.is_empty(), egui::Button::new("Fix all")).clicked() {
            out.push(Action::Fix);
        }
        if !v.avail.validate {
            ui.label(RichText::new("The world validator (validate_world) is not in this build").size(11.0).color(DIM));
        }
    });
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for is in &v.issues {
            let col = match is.severity.as_str() {
                "error" => BAD,
                "warning" | "warn" => WARN,
                _ => DIM,
            };
            let r = ui.add(egui::Button::new(RichText::new(format!("[{}] {}  #{}  {}", is.severity, is.kind, is.id, is.message)).size(11.5).color(col)).frame(false));
            if r.clicked() {
                if is.id != 0 {
                    out.push(Action::Select(vec![is.id]));
                    out.push(Action::Frame(vec![is.id]));
                } else if let Some(p) = is.position {
                    out.push(Action::FramePoint(DVec3::from_array(p)));
                }
            }
        }
    });
}

fn line(p: &egui::Painter, cam: &Cam, a: DVec3, b: DVec3, s: Stroke) {
    if let Some((pa, pb)) = cam.project_segment(a, b) {
        p.line_segment([Pos2::new(pa[0] as f32, pa[1] as f32), Pos2::new(pb[0] as f32, pb[1] as f32)], s);
    }
}

fn obb_lines(p: &egui::Painter, cam: &Cam, o: &Obb, s: Stroke) {
    let c = o.corners();
    for (a, b) in Obb::EDGES {
        line(p, cam, c[a], c[b], s);
    }
}

/// The ground grid: lines that follow the land and fade with distance.
fn draw_grid(p: &egui::Painter, cam: &Cam, g: &Grid) {
    if g.n < 2 || g.h.len() != g.n * g.n {
        return;
    }
    let half = (g.n - 1) as f64 * 0.5;
    let at = |i: usize, j: usize| DVec3::new(g.x0 + i as f64 * g.step, g.h[j * g.n + i] as f64 + 0.03 * g.step.min(3.0), g.z0 + j as f64 * g.step);
    let major = |c: f64| ((c / g.step).round() as i64).rem_euclid(5) == 0;
    for j in 0..g.n {
        for i in 0..g.n {
            let far = ((i as f64 - half).powi(2) + (j as f64 - half).powi(2)).sqrt() / half;
            let fade = (1.0 - far).clamp(0.0, 1.0);
            if fade < 0.04 {
                continue;
            }
            let a = at(i, j);
            for (ni, nj, m) in [(i + 1, j, major(a.z)), (i, j + 1, major(a.x))] {
                if ni < g.n && nj < g.n {
                    line(p, cam, a, at(ni, nj), Stroke::new(1.0, Color32::from_white_alpha((fade * if m { 120.0 } else { 55.0 }) as u8)));
                }
            }
        }
    }
}

fn to_pos(s: [f64; 2]) -> Pos2 {
    Pos2::new(s[0] as f32, s[1] as f32)
}

/// Screen-space handles of the gizmo: per axis, the segment (translate, scale) or ring polyline (rotate).
fn gizmo_shapes(cam: &Cam, origin: DVec3, axes: &[DVec3; 3], mode: GizmoMode) -> (f64, Vec<Vec<[f64; 2]>>) {
    let len = cam.pixel_size_at(cam.depth(origin)) * 90.0;
    let mut shapes = vec![];
    for a in axes {
        match mode {
            GizmoMode::Rotate => {
                let (u, w) = (a.any_orthonormal_pair().0, a.any_orthonormal_pair().1);
                let pts: Vec<[f64; 2]> = (0..=48).filter_map(|i| {
                    let t = i as f64 / 48.0 * std::f64::consts::TAU;
                    cam.project(origin + (u * t.cos() + w * t.sin()) * len * 0.85)
                }).collect();
                shapes.push(pts);
            }
            _ => {
                let pts = cam.project_segment(origin + *a * (len * 0.12), origin + *a * len).map(|(p, q)| vec![p, q]).unwrap_or_default();
                shapes.push(pts);
            }
        }
    }
    (len, shapes)
}

/// Which gizmo handle is under the mouse: 0..2 an axis, 3 the centre (uniform scale / screen move).
fn gizmo_hit(cam: &Cam, origin: DVec3, axes: &[DVec3; 3], mode: GizmoMode, m: [f64; 2]) -> Option<usize> {
    let (_, shapes) = gizmo_shapes(cam, origin, axes, mode);
    if mode == GizmoMode::Scale
        && let Some(c) = cam.project(origin)
        && (c[0] - m[0]).abs() < 9.0
        && (c[1] - m[1]).abs() < 9.0
    {
        return Some(3);
    }
    let mut best = None;
    for (i, pts) in shapes.iter().enumerate() {
        for w in pts.windows(2) {
            let d = math::dist_to_segment(m, w[0], w[1]);
            if d < 8.0 && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((i, d));
            }
        }
    }
    best.map(|(i, _)| i)
}

#[allow(clippy::too_many_arguments)]
fn viewport(ui: &mut egui::Ui, p: &egui::Painter, rect: Rect, resp: &egui::Response, cam: &Cam, st: &mut GuiState, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    let ctx = ui.ctx().clone();
    let mouse = ctx.input(|i| i.pointer.hover_pos()).filter(|m| rect.contains(*m));
    let m = mouse.map(|m| [m.x as f64, m.y as f64]);
    st.ray = m.map(|m| cam.ray(m[0], m[1]));
    let sel_set: HashSet<u32> = v.selection.iter().copied().collect();
    let brush_on = !opts.brush.kind.is_empty() && st.placing.is_none();
    if brush_on || st.placing.is_some() {
        st.wants.ray = st.ray;
        st.wants.ring = if brush_on { opts.brush.radius } else { st.placing.as_ref().map(|p| p.radius).unwrap_or(1.0) };
    }

    // ---------------------------------------------------------- fly camera (right mouse button)
    let rmb = ctx.input(|i| i.pointer.secondary_down());
    if rmb && (st.looking || mouse.is_some()) {
        st.looking = true;
        let (delta, keys, dt, wheel) = ctx.input(|i| {
            let mut d = Vec2::ZERO;
            for e in &i.raw.events {
                if let egui::Event::MouseMoved(m) = e {
                    d += *m;
                }
            }
            let k = |key: Key| if i.key_down(key) { 1.0 } else { 0.0 };
            let fast = if i.modifiers.shift { 4.0 } else { 1.0 };
            let mv = DVec3::new(k(Key::D) - k(Key::A), k(Key::E) - k(Key::Q), k(Key::W) - k(Key::S)) * fast;
            (d, mv, i.stable_dt.min(0.1) as f64, i.smooth_scroll_delta.y)
        });
        if wheel != 0.0 {
            opts.cam_speed = (opts.cam_speed * 1.15f64.powf(wheel as f64 / 40.0)).clamp(1.0, 2000.0);
        }
        let sens = 0.0024;
        let mv = keys * opts.cam_speed * dt;
        if mv != DVec3::ZERO || delta != Vec2::ZERO {
            out.push(Action::Camera { mv, yaw: delta.x as f64 * sens, pitch: -delta.y as f64 * sens });
        }
        ctx.request_repaint();
    } else {
        st.looking = false;
        // the wheel without the right button dollies forward and back
        let wheel = ctx.input(|i| i.smooth_scroll_delta.y);
        if mouse.is_some() && wheel != 0.0 {
            out.push(Action::Camera { mv: DVec3::new(0.0, 0.0, wheel as f64 / 40.0 * opts.cam_speed * 0.25), yaw: 0.0, pitch: 0.0 });
        }
    }

    // ---------------------------------------------------------- grid
    st.wants.grid = opts.grid;
    if let Some(g) = v.grid.as_ref().filter(|_| opts.grid) {
        draw_grid(p, cam, g);
    }

    // ---------------------------------------------------------- boxes
    if opts.colliders || opts.bounds {
        // (more boxes than this are a grey mess, and slow)
        for it in v.items.iter().filter(|it| cam.depth(it.obb.center) > 0.0).take(3000) {
            if opts.colliders && it.collider {
                let col = if it.dynamic { Color32::from_rgba_unmultiplied(0xff, 0xa0, 0x40, 0xc0) } else { Color32::from_rgba_unmultiplied(0x60, 0xe0, 0xa0, 0x90) };
                obb_lines(p, cam, &it.obb, Stroke::new(1.0, col));
            } else if opts.bounds {
                obb_lines(p, cam, &it.obb, Stroke::new(1.0, Color32::from_white_alpha(60)));
            }
        }
    }
    // hover highlight
    let boxes: Vec<(u32, Obb)> = if mouse.is_some() || st.box_start.is_some() { v.items.iter().map(|i| (i.id, i.obb)).collect() } else { vec![] };
    let hovered = m.filter(|_| st.drag.is_none() && !st.looking && !brush_on && st.placing.is_none()).and_then(|m| {
        let (o, d) = cam.ray(m[0], m[1]);
        math::pick(o, d, &boxes, 5000.0).map(|(id, _)| id)
    });
    if let Some(h) = hovered.filter(|h| !sel_set.contains(h)).and_then(|h| v.item(h)) {
        obb_lines(p, cam, &h.obb, Stroke::new(1.0, Color32::from_white_alpha(120)));
    }
    // selection outline and labels
    let few = v.selection.len() <= 12;
    for it in v.items.iter().filter(|it| sel_set.contains(&it.id)).take(2000) {
        let first = v.selection.first() == Some(&it.id);
        obb_lines(p, cam, &it.obb, Stroke::new(if first || few { 1.8 } else { 1.0 }, ACCENT));
        if (first || few)
            && let Some(n) = v.nodes.iter().find(|n| n.id == it.id)
            && let Some(s) = cam.project(it.obb.center + it.obb.axes[1] * it.obb.half.y)
        {
            p.text(to_pos(s) + Vec2::new(0.0, -8.0), Align2::CENTER_BOTTOM, n.label(), FontId::proportional(12.0), ACCENT);
        }
    }

    // ---------------------------------------------------------- gizmo
    let primary = v.selection.first().and_then(|id| v.item(*id));
    let mut gizmo_hot = None;
    if let Some(pr) = primary.filter(|_| !brush_on && st.placing.is_none()) {
        let axes = math::gizmo_axes(opts.local, pr.stored.rot);
        let origin = pr.pivot;
        let (len, shapes) = gizmo_shapes(cam, origin, &axes, opts.gizmo);
        gizmo_hot = st.drag.as_ref().map(|d| d.axis).or_else(|| m.and_then(|m| gizmo_hit(cam, origin, &axes, opts.gizmo, m)));
        for (i, pts) in shapes.iter().enumerate() {
            let hot = gizmo_hot == Some(i);
            let col = if hot { Color32::from_rgb(0xff, 0xf0, 0x80) } else { AXIS[i] };
            let w = if hot { 3.5 } else { 2.5 };
            p.add(egui::Shape::line(pts.iter().map(|q| to_pos(*q)).collect(), Stroke::new(w, col)));
            if let Some(end) = pts.last().filter(|_| opts.gizmo != GizmoMode::Rotate) {
                if opts.gizmo == GizmoMode::Scale {
                    p.rect_filled(Rect::from_center_size(to_pos(*end), Vec2::splat(8.0)), 1.0, col);
                } else {
                    p.circle_filled(to_pos(*end), 4.5, col);
                }
            }
        }
        if let Some(c) = cam.project(origin) {
            let col = if gizmo_hot == Some(3) { Color32::from_rgb(0xff, 0xf0, 0x80) } else { Color32::WHITE };
            if opts.gizmo == GizmoMode::Scale {
                p.rect_stroke(Rect::from_center_size(to_pos(c), Vec2::splat(10.0)), 1.0, Stroke::new(2.0, col), egui::StrokeKind::Middle);
            } else {
                p.circle_filled(to_pos(c), 3.0, col);
            }
        }
        // start a drag
        if resp.drag_started_by(egui::PointerButton::Primary)
            && let (Some(axis), Some(m)) = (gizmo_hot, m)
        {
            let (o, d) = cam.ray(m[0], m[1]);
            let dir = if axis < 3 { axes[axis] } else { cam.fwd };
            let start_t = math::closest_on_axis(o, d, origin, dir).unwrap_or(0.0);
            let start_vec = math::ray_plane(o, d, origin, dir).map(|h| h - origin).unwrap_or(DVec3::ZERO);
            let before: Vec<(u32, Xf)> = v.items.iter().filter(|it| sel_set.contains(&it.id)).map(|it| (it.id, it.stored)).collect();
            st.drag = Some(Drag { mode: opts.gizmo, axis, origin, dir, start_t: if start_t.abs() < len * 0.05 { len * 0.05 * start_t.signum().max(0.0).max(1.0) } else { start_t }, start_vec, start_mouse: m, last: before.clone(), before });
        }
    }
    if let Some(d) = st.drag.as_mut() {
        if let Some(mm) = ctx.input(|i| i.pointer.hover_pos()) {
            let mm = [mm.x as f64, mm.y as f64];
            let (o, dir) = cam.ray(mm[0], mm[1]);
            let local = opts.local;
            let snap = opts.snap;
            let moved: Vec<(u32, Xf)> = d
                .before
                .iter()
                .map(|(id, x)| {
                    let nx = match d.mode {
                        GizmoMode::Translate => {
                            if d.axis == 3 {
                                // the centre: move in the plane facing the camera
                                let h0 = d.origin + d.start_vec;
                                let h = math::ray_plane(o, dir, h0, cam.fwd).unwrap_or(h0);
                                let delta = h - h0;
                                let s = if snap { opts.snap_move } else { 0.0 };
                                Xf { pos: x.pos + DVec3::new(math::snap(delta.x, s), math::snap(delta.y, s), math::snap(delta.z, s)), ..*x }
                            } else {
                                let t = math::closest_on_axis(o, dir, d.origin, d.dir).unwrap_or(d.start_t);
                                math::apply_translate(*x, d.dir, t - d.start_t, if snap { opts.snap_move } else { 0.0 })
                            }
                        }
                        GizmoMode::Rotate => {
                            let h = math::ray_plane(o, dir, d.origin, d.dir).map(|h| h - d.origin).unwrap_or(d.start_vec);
                            let a = math::signed_angle(d.start_vec, h, d.dir);
                            math::apply_rotate(*x, d.axis.min(2), local, a, if snap { opts.snap_angle } else { 0.0 })
                        }
                        GizmoMode::Scale => {
                            let f = if d.axis == 3 {
                                1.0 + (mm[0] - d.start_mouse[0] - (mm[1] - d.start_mouse[1])) / 150.0
                            } else {
                                let t = math::closest_on_axis(o, dir, d.origin, d.dir).unwrap_or(d.start_t);
                                t / d.start_t
                            };
                            // scale is along the entity's own axes; a world-axis handle scales the matching own axis
                            math::apply_scale(*x, d.axis, f, if snap { opts.snap_scale } else { 0.0 })
                        }
                    };
                    (*id, nx)
                })
                .collect();
            if moved != d.last {
                out.push(Action::Preview(moved.clone()));
                d.last = moved;
            }
        }
        if !ctx.input(|i| i.pointer.primary_down()) {
            let d = st.drag.take().unwrap();
            let moves: Vec<(u32, Xf, Xf)> = d.before.iter().zip(&d.last).filter(|(a, b)| a.1 != b.1).map(|(a, b)| (a.0, a.1, b.1)).collect();
            if !moves.is_empty() {
                out.push(Action::Commit { mode: d.mode, moves });
            }
        }
        ctx.request_repaint();
    }

    // ---------------------------------------------------------- terrain brush and placing
    if (brush_on || st.placing.is_some()) && m.is_some() && !v.ring.is_empty() {
        let pts: Vec<Pos2> = v.ring.iter().filter_map(|q| cam.project(*q).map(to_pos)).collect();
        // (cut where part of the ring is behind the camera)
        if pts.len() == v.ring.len() {
            p.add(egui::Shape::closed_line(pts, Stroke::new(2.0, if brush_on { WARN } else { ACCENT })));
        }
        if let Some(c) = v.cursor.and_then(|c| cam.project(c)) {
            p.circle_filled(to_pos(c), 3.0, Color32::WHITE);
        }
    }
    if st.stroke && !ctx.input(|i| i.pointer.primary_down()) {
        st.stroke = false;
        st.terrain_last = None;
        out.push(Action::End);
    }
    if brush_on {
        if let Some((o, d)) = st.ray
            && (resp.clicked() || resp.dragged_by(egui::PointerButton::Primary))
        {
            // one edit per click, and along a drag one each half radius
            let far_enough = match (v.cursor, st.terrain_last) {
                (Some(h), Some(l)) => (h - l).length() > opts.brush.radius * 0.5,
                _ => true,
            };
            if far_enough || resp.clicked() {
                if resp.dragged() && !st.stroke {
                    st.stroke = true;
                    out.push(Action::Begin(format!("{} the land", opts.brush.kind)));
                }
                st.terrain_last = v.cursor;
                out.push(Action::Terrain { kind: opts.brush.kind.clone(), origin: o, dir: d, radius: opts.brush.radius, strength: opts.brush.strength });
            }
        }
        return;
    }
    if let Some(pl) = st.placing.as_mut() {
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        if let (Some(a), Some(b)) = (pl.pts.first(), v.cursor) {
            line(p, cam, DVec3::from_array(*a), b, Stroke::new(2.0, ACCENT));
        }
        let what = if matches!(pl.recipe.place, Place::Line(..)) { if pl.pts.is_empty() { "click where it starts" } else { "click where it ends" } } else { "click where it goes" };
        p.text(rect.center_top() + Vec2::new(0.0, 14.0), Align2::CENTER_TOP, format!("{}: {what}   (Esc stops)", pl.recipe.title), FontId::proportional(14.0), ACCENT);
        if resp.clicked() && let Some(c) = v.cursor {
            pl.pts.push(c.to_array());
            let need = if matches!(pl.recipe.place, Place::Line(..)) { 2 } else { 1 };
            if pl.pts.len() == need {
                let mut params = pl.params.clone();
                recipes::place(pl.recipe, &mut params, &pl.pts);
                st.made.insert(pl.recipe.id, pl.pts.clone());
                out.push(super::panels::make(pl.recipe, params));
                // small things are usually wanted more than once: Shift keeps going
                if ctx.input(|i| i.modifiers.shift) { pl.pts.clear() } else { st.placing = None }
            }
        }
        return;
    }

    // ---------------------------------------------------------- click and box select
    let add = ctx.input(|i| i.modifiers.command || i.modifiers.shift);
    if resp.clicked_by(egui::PointerButton::Primary) && gizmo_hot.is_none()
        && let Some(m) = m
    {
        let (o, d) = cam.ray(m[0], m[1]);
        let hit = math::pick(o, d, &boxes, 5000.0).map(|(id, _)| id);
        let mut s = if add { v.selection.clone() } else { vec![] };
        if let Some(h) = hit {
            if add && s.contains(&h) {
                s.retain(|x| *x != h);
            } else {
                s.push(h);
            }
        }
        out.push(Action::Select(s));
    }
    if resp.double_clicked() && !v.selection.is_empty() {
        out.push(Action::Frame(v.selection.clone()));
    }
    if resp.drag_started_by(egui::PointerButton::Primary) && st.drag.is_none() && gizmo_hot.is_none() {
        st.box_start = ctx.input(|i| i.pointer.press_origin());
    }
    if let Some(a) = st.box_start {
        if let Some(b) = ctx.input(|i| i.pointer.hover_pos()) {
            let r = Rect::from_two_pos(a, b);
            p.rect(r, 0.0, Color32::from_rgba_unmultiplied(0xb8, 0xf0, 0x7a, 0x18), Stroke::new(1.0, ACCENT), egui::StrokeKind::Middle);
            if !ctx.input(|i| i.pointer.primary_down()) {
                st.box_start = None;
                let ids = math::box_select(cam, [a.x as f64, a.y as f64], [b.x as f64, b.y as f64], &boxes);
                let mut s = if add { v.selection.clone() } else { vec![] };
                for id in ids {
                    if !s.contains(&id) {
                        s.push(id);
                    }
                }
                out.push(Action::Select(s));
            }
        } else if !ctx.input(|i| i.pointer.primary_down()) {
            st.box_start = None;
        }
    }

    // ---------------------------------------------------------- drop an asset
    if let Some(path) = resp.dnd_release_payload::<String>()
        && let Some(m) = ctx.input(|i| i.pointer.hover_pos())
    {
        let (o, d) = cam.ray(m.x as f64, m.y as f64);
        out.push(Action::DropAsset { path: (*path).clone(), origin: o, dir: d });
    }
    if resp.dnd_hover_payload::<String>().is_some() {
        p.rect_stroke(rect.shrink(3.0), 4.0, Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
    }

    // help line
    if v.selection.is_empty() && st.drag.is_none() {
        p.text(rect.left_bottom() + Vec2::new(12.0, -10.0), Align2::LEFT_BOTTOM, "Right mouse: look, WASD to fly    Click: select    F: look at it    Ctrl+K: find anything", FontId::proportional(11.5), Color32::from_white_alpha(150));
    }
}

/// The second view: an orthographic map from above, centred on the camera, synchronised with the selection.
fn top_view(ui: &mut egui::Ui, rect: Rect, cam: &Cam, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    let size = Vec2::new(230.0, 230.0);
    let r = Rect::from_min_size(Pos2::new(rect.max.x - size.x - 10.0, rect.min.y + 10.0), size);
    if st.top_zoom <= 0.0 {
        st.top_zoom = 1.0;
    }
    let p = ui.painter_at(r);
    p.rect_filled(r, 8.0, Color32::from_rgba_unmultiplied(0x0a, 0x0f, 0x15, 0xd8));
    p.rect_stroke(r, 8.0, Stroke::new(1.0, Color32::from_white_alpha(40)), egui::StrokeKind::Inside);
    let resp = ui.interact(r, egui::Id::unique("studio_top_view"), Sense::click());
    if resp.hovered() {
        let w = ui.input(|i| i.smooth_scroll_delta.y);
        if w != 0.0 {
            st.top_zoom = (st.top_zoom * 1.1f32.powf(w / 40.0)).clamp(0.05, 50.0);
        }
    }
    let half_m = 60.0 / st.top_zoom as f64;
    let k = (size.x as f64 * 0.5) / half_m;
    let c = r.center();
    let to = |x: f64, z: f64| Pos2::new(c.x + ((x - v.eye.x) * k) as f32, c.y + ((z - v.eye.z) * k) as f32);
    // a 10 m grid
    let step = if half_m > 300.0 { 100.0 } else { 10.0 };
    let mut gx = ((v.eye.x - half_m) / step).floor() * step;
    while gx < v.eye.x + half_m {
        p.line_segment([to(gx, v.eye.z - half_m), to(gx, v.eye.z + half_m)], Stroke::new(1.0, Color32::from_white_alpha(14)));
        p.line_segment([to(v.eye.x - half_m, v.eye.z + (gx - v.eye.x)), to(v.eye.x + half_m, v.eye.z + (gx - v.eye.x))], Stroke::new(1.0, Color32::from_white_alpha(14)));
        gx += step;
    }
    let sel_set: HashSet<u32> = v.selection.iter().copied().collect();
    let mut drawn = 0;
    for it in v.items.iter() {
        // specks would only cost time
        if drawn > 4000 || it.obb.half.max_element() * k < 0.7 {
            continue;
        }
        let cs = it.obb.corners();
        let q = [cs[0], cs[1], cs[5], cs[4]].map(|p| to(p.x, p.z));
        if !q.iter().any(|q| r.contains(*q)) {
            continue;
        }
        drawn += 1;
        let sel = sel_set.contains(&it.id);
        let col = if sel { ACCENT } else if it.dynamic { Color32::from_rgb(0xff, 0xa0, 0x40) } else { Color32::from_rgb(0x8a, 0xa0, 0xb8) };
        p.add(egui::Shape::convex_polygon(q.to_vec(), col.gamma_multiply(if sel { 0.55 } else { 0.3 }), Stroke::new(1.0, col)));
    }
    // the camera and its view
    let f = DVec3::new(cam.fwd.x, 0.0, cam.fwd.z).normalize_or_zero();
    let side = DVec3::new(-f.z, 0.0, f.x);
    let reach = half_m * 0.6;
    let e = to(v.eye.x, v.eye.z);
    let a = v.eye + (f + side * 0.6) * reach;
    let b = v.eye + (f - side * 0.6) * reach;
    p.add(egui::Shape::convex_polygon(vec![e, to(a.x, a.z), to(b.x, b.z)], Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 0x14), Stroke::new(1.0, Color32::from_white_alpha(90))));
    p.circle_filled(e, 4.0, Color32::WHITE);
    p.text(r.left_top() + Vec2::new(8.0, 6.0), Align2::LEFT_TOP, format!("TOP  {:.0} m", half_m * 2.0), FontId::proportional(10.5), DIM);
    if resp.clicked()
        && let Some(mp) = resp.interact_pointer_pos()
    {
        let x = v.eye.x + (mp.x - c.x) as f64 / k;
        let z = v.eye.z + (mp.y - c.y) as f64 / k;
        let hit = v.items.iter().filter(|it| ((it.obb.center.x - x).powi(2) + (it.obb.center.z - z).powi(2)).sqrt() < it.obb.half.x.max(it.obb.half.z).max(4.0 / k)).min_by(|a, b| {
            let da = (a.obb.center.x - x).powi(2) + (a.obb.center.z - z).powi(2);
            let db = (b.obb.center.x - x).powi(2) + (b.obb.center.z - z).powi(2);
            da.total_cmp(&db)
        });
        out.push(Action::Select(hit.map(|h| vec![h.id]).unwrap_or_default()));
    }
    if resp.double_clicked()
        && let Some(mp) = resp.interact_pointer_pos()
    {
        let x = v.eye.x + (mp.x - c.x) as f64 / k;
        let z = v.eye.z + (mp.y - c.y) as f64 / k;
        out.push(Action::FramePoint(DVec3::new(x, v.ground_y, z)));
    }
}

/// A made-up scene for the README screenshot and the tests.
#[cfg(test)]
pub fn sample_view() -> View {
    use super::math::Obb;
    let mut nodes = vec![];
    let mut items = vec![];
    let mut add = |id: u32, name: &str, mesh: &str, parent: u32, pos: [f64; 3], rot: [f64; 3], scale: [f64; 3], tags: &[&str], dynamic: bool| {
        nodes.push(Node { id, name: name.into(), mesh: mesh.into(), parent, tags: tags.iter().map(|t| t.to_string()).collect() });
        let p = DVec3::from_array(pos);
        let (lo, hi) = if mesh == "plane" { (DVec3::new(-0.5, -0.01, -0.5), DVec3::new(0.5, 0.01, 0.5)) } else { (DVec3::splat(-0.5), DVec3::splat(0.5)) };
        items.push(Item { id, obb: Obb::from_entity(p, rot, scale, lo, hi), pivot: p, stored: Xf { pos: p, rot, scale }, collider: true, dynamic });
    };
    add(1, "market hall", "cube", 0, [0.0, 3.0, -18.0], [12.0, 0.0, 0.0], [14.0, 6.0, 9.0], &["building"], false);
    add(2, "stall awning", "plane", 1, [-4.0, 3.2, -12.5], [12.0, 0.0, 0.0], [4.0, 1.0, 2.5], &[], false);
    add(3, "crate", "cube", 1, [3.0, 0.5, -11.0], [30.0, 0.0, 0.0], [1.0, 1.0, 1.0], &["prop"], true);
    add(4, "crate", "cube", 1, [4.3, 0.5, -11.4], [5.0, 0.0, 0.0], [1.0, 1.0, 1.0], &["prop"], true);
    add(5, "lamp post", "cylinder", 0, [-7.0, 2.0, -6.0], [0.0; 3], [0.25, 4.0, 0.25], &["light"], false);
    add(6, "well", "cylinder", 0, [7.0, 0.6, -4.0], [0.0; 3], [2.2, 1.2, 2.2], &[], false);
    add(7, "barrel", "cylinder", 3, [2.0, 0.45, -8.0], [0.0; 3], [0.7, 0.9, 0.7], &["prop"], true);
    add(8, "statue", "sphere", 0, [-1.0, 1.0, -4.0], [0.0; 3], [1.2, 2.0, 1.2], &["landmark"], false);
    for i in 0..6 {
        add(20 + i, "fence post", "cube", 0, [-12.0 + i as f64 * 2.5, 0.5, 2.0], [0.0; 3], [0.2, 1.0, 0.2], &["fence"], false);
    }
    let primary = json!({"id": 3, "name": "crate", "mesh": "cube", "position": [3.0, 0.5, -11.0], "rotation": [30.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0],
        "color": [0.55, 0.38, 0.22], "emissive": 0.0, "snap_to_ground": true, "script": "fn update(dt) {\n    let r = get_rot(ID);\n    set_rot(ID, r[0] + dt * 20.0, 0.0, 0.0);\n}",
        "tags": ["prop", "market"], "data": {"loot": "apples"}, "collider": true, "dynamic": true, "material": "wood", "parent": 1, "physics": {"mass": 420.0}});
    View {
        eye: DVec3::new(-2.0, 7.0, 11.0),
        fwd: (DVec3::new(0.5, 1.0, -9.0) - DVec3::new(-2.0, 7.0, 11.0)).normalize(),
        up: DVec3::Y,
        fov_y: 60f64.to_radians(),
        items: Arc::new(items),
        nodes: Arc::new(nodes),
        selection: vec![3],
        primary: Some(primary),
        opts: Opts { bounds: false, ..Opts::default() },
        paused: false,
        physics_preview: false,
        env: env_sample(),
        console: vec!["Agent API: http://127.0.0.1:7777/rpc  (MCP: autbot mcp --port 7777)".into(), "> studio".into(), "studio: open".into()],
        history: vec!["#12 studio  transform_entities  crate #3".into(), "#11 agent  spawn_entity  barrel #7".into()],
        issues: vec![],
        assets: vec!["models/market/stall.glb".into(), "models/market/cart.glb".into(), "models/props/barrel.glb".into()],
        avail: Avail { undo: true, hierarchy: true, set_parent: true, transform: true, duplicate: true, place: true, validate: true, assets: true, thumbs: false },
        toasts: vec![],
        terrain_edits: 3,
        ground_y: 0.0,
        fps: 60.0,
        body: "Terra".into(),
        scene: Some("scenes/harbour_town.json".into()),
        dirty: true,
        scenes: Arc::new(vec!["scenes/harbour_town.json".into(), "scenes/showcase.json".into(), "scenes/earth.json".into()]),
        prefabs: Arc::new(vec!["market stall".into()]),
        plans: vec![PlanRow { name: "town".into(), label: "Medieval village".into(), city: false }],
        missions: vec![MissionRow { id: "first".into(), title: "First Light".into(), state: "available".into(), category: "main".into(), nodes: 12 }],
        settings: serde_json::to_value(crate::settings::Settings::default()).unwrap(),
        choices: Arc::new(super::static_choices()),
        grid: Some(Grid { x0: -20.0, z0: -20.0, step: 1.0, n: 41, h: Arc::new(vec![0.0; 41 * 41]) }),
        lint: Some(("fn update(dt) {\n    let r = get_rot(ID);\n    set_rot(ID, r[0] + dt * 20.0, 0.0, 0.0);\n}".into(), json!({"ok": true, "errors": [], "warnings": []}))),
        ..View::default()
    }
}

/// The editor in the states worth a picture: (file suffix, how to get there).
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub fn sample_states() -> Vec<(&'static str, Box<dyn Fn(&mut GuiState)>)> {
    vec![
        ("", Box::new(|_| {})),
        ("create", Box::new(|st| {
            st.left = LeftTab::Create;
            st.recipe = Some("settlement");
            st.right = RightTab::World;
            st.bottom = BottomTab::Missions;
        })),
        ("list", Box::new(|st| {
            st.left = LeftTab::Create;
            st.right = RightTab::Settings;
            st.ask = Some(Ask::Open(String::new()));
        })),
        ("find", Box::new(|st| st.find = Some(Find { text: "town".into(), ..Find::default() }))),
        ("tool", Box::new(|st| st.form = Some(Form::new("spawn_light")))),
        ("new", Box::new(|st| st.ask = Some(Ask::New))),
    ]
}

#[cfg(test)]
pub fn env_sample() -> Vec<(&'static str, &'static str, f64, f64, f64)> {
    vec![("time_of_day", "time", 0.0, 24.0, 15.5), ("time_scale", "time rate", 0.0, 100.0, 1.0), ("cloud_cover", "clouds", 0.0, 1.0, 0.35), ("rain", "rain", 0.0, 1.0, 0.0), ("snow", "snow", 0.0, 1.0, 0.0), ("fog_density", "fog", 0.0, 0.01, 0.0002), ("wind", "wind", 0.0, 1.0, 0.3)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(st: &mut GuiState, v: &View, input: egui::RawInput) -> (Vec<Action>, egui::FullOutput) {
        let ctx = egui::Context::default();
        let mut acts = vec![];
        let mut out = ctx.run_ui(input, |ui| acts = draw(ui, st, v));
        // (nothing is drawn here; egui checks in debug builds that texture updates are not lost)
        out.textures_delta.clear();
        (acts, out)
    }

    fn input(w: f32, h: f32) -> egui::RawInput {
        egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))), ..Default::default() }
    }

    #[test]
    fn draws_without_actions_when_idle() {
        let mut st = GuiState::default();
        let v = sample_view();
        let (acts, out) = run(&mut st, &v, input(1600.0, 900.0));
        assert!(acts.is_empty(), "{acts:?}");
        assert!(!out.shapes.is_empty());
        let vp = st.viewport.unwrap();
        assert!(vp.width() > 600.0 && vp.height() > 400.0, "viewport {vp:?}");
        // the inspector loaded the selected entity
        assert_eq!(st.insp.as_ref().unwrap().0.id, 3);
    }

    #[test]
    fn keys_switch_the_gizmo_and_shortcuts_act() {
        let mut st = GuiState::default();
        let v = sample_view();
        let mut i = input(1600.0, 900.0);
        i.events.push(egui::Event::Key { key: Key::E, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
        let (acts, _) = run(&mut st, &v, i);
        assert!(acts.iter().any(|a| matches!(a, Action::SetOpts(o) if o.gizmo == GizmoMode::Rotate)), "{acts:?}");
        let mut i = input(1600.0, 900.0);
        let ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        i.events.push(egui::Event::ModifiersChanged(ctrl));
        i.events.push(egui::Event::Key { key: Key::D, physical_key: None, pressed: true, repeat: false, modifiers: ctrl });
        let (acts, _) = run(&mut st, &v, i);
        assert!(acts.contains(&Action::Duplicate(vec![3])), "{acts:?}");
        let mut i = input(1600.0, 900.0);
        i.events.push(egui::Event::Key { key: Key::Delete, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
        let (acts, _) = run(&mut st, &v, i);
        assert!(acts.contains(&Action::Delete(vec![3])));
    }

    #[test]
    fn gizmo_hit_finds_axes() {
        let v = sample_view();
        let cam = Cam::looking(v.eye, v.fwd, DVec3::Y, v.fov_y, 1600.0, 900.0);
        let it = v.item(3).unwrap();
        let axes = math::gizmo_axes(false, it.stored.rot);
        let (_, shapes) = gizmo_shapes(&cam, it.pivot, &axes, GizmoMode::Translate);
        for (i, s) in shapes.iter().enumerate() {
            let tip = s[1];
            assert_eq!(gizmo_hit(&cam, it.pivot, &axes, GizmoMode::Translate, tip), Some(i));
        }
        assert_eq!(gizmo_hit(&cam, it.pivot, &axes, GizmoMode::Translate, [5.0, 5.0]), None);
    }
}
