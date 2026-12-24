//! The Studio's panels and viewport overlays, drawn with egui.
//!
//! `draw` is a pure function of a `View` (what the engine looks like this frame, gathered by `mod.rs`) and the
//! panel state in `GuiState`; it returns the `Action`s the person asked for. Nothing here touches the engine, so
//! the same code renders the README screenshot in a test (`preview_studio`) from a made-up scene.

use super::inspector::{Fields, LightFields};
use super::math::{self, Cam, GizmoMode, Obb, Xf};
use super::tree::{self, Node};
use egui::{Align2, Color32, CornerRadius, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use glam::DVec3;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub const ACCENT: Color32 = Color32::from_rgb(0xb8, 0xf0, 0x7a);
const ACCENT_DEEP: Color32 = Color32::from_rgb(0x6f, 0xc2, 0x4a);
const WARN: Color32 = Color32::from_rgb(0xff, 0xd1, 0x66);
const BAD: Color32 = Color32::from_rgb(0xff, 0x7a, 0x6b);
const DIM: Color32 = Color32::from_rgb(0xa9, 0xb4, 0xc2);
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
    pub items: Vec<Item>,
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
    Console,
    History,
    Validation,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum RightTab {
    #[default]
    Inspector,
    World,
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
    pub top_zoom: f32,
    terrain_last: Option<DVec3>,
    /// The viewport rectangle of the last frame (points), and whether the pointer is over it.
    pub viewport: Option<Rect>,
    pub hover_viewport: bool,
    /// The right mouse button is held over the viewport: mouse look (the host hides and locks the cursor).
    pub looking: bool,
    styled: bool,
}

fn style(ctx: &egui::Context) {
    ctx.set_visuals(egui::Visuals::dark());
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(6.0, 4.0);
        s.spacing.button_padding = Vec2::new(7.0, 3.0);
        let v = &mut s.visuals;
        v.panel_fill = Color32::from_rgba_unmultiplied(0x0e, 0x13, 0x1a, 0xf2);
        v.window_fill = Color32::from_rgba_unmultiplied(0x12, 0x18, 0x21, 0xf4);
        v.extreme_bg_color = Color32::from_rgb(0x08, 0x0c, 0x11);
        v.selection.bg_fill = Color32::from_rgba_unmultiplied(0x6f, 0xc2, 0x4a, 0x70);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = ACCENT;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_DEEP);
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        v.window_corner_radius = CornerRadius::same(8);
    });
}

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text.to_uppercase()).size(11.0).color(DIM).strong());
}

/// Draw the whole editor for one frame. `ui` is the root of the window.
pub fn draw(ui: &mut egui::Ui, st: &mut GuiState, v: &View) -> Vec<Action> {
    let ctx = ui.ctx().clone();
    if !st.styled {
        style(&ctx);
        st.styled = true;
    }
    let mut out = vec![];
    let mut opts = v.opts.clone();
    let typing = ctx.egui_wants_keyboard_input();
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
                if i.key_pressed(Key::Delete) && !v.selection.is_empty() {
                    out.push(Action::Delete(v.selection.clone()));
                }
                if i.key_pressed(Key::Escape) {
                    if st.drag.is_some() {
                        // cancel the drag: put everything back
                        if let Some(d) = st.drag.take() {
                            out.push(Action::Preview(d.before));
                        }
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
    egui::Panel::top("studio_toolbar").exact_size(34.0).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            ui.label(RichText::new("AUTBOT STUDIO").color(ACCENT).strong().size(13.0));
            ui.separator();
            if ui.add_enabled(true, egui::Button::new("Undo")).on_hover_text("Ctrl+Z").clicked() {
                out.push(Action::Undo);
            }
            if ui.button("Redo").on_hover_text("Ctrl+Y / Ctrl+Shift+Z").clicked() {
                out.push(Action::Redo);
            }
            ui.separator();
            for (m, label, key) in [(GizmoMode::Translate, "Move", "W"), (GizmoMode::Rotate, "Rotate", "E"), (GizmoMode::Scale, "Scale", "R")] {
                if ui.selectable_label(opts.gizmo == m, label).on_hover_text(key).clicked() {
                    opts.gizmo = m;
                }
            }
            if ui.selectable_label(opts.local, if opts.local { "Local" } else { "World" }).on_hover_text("Gizmo axes: the entity's own or the world's").clicked() {
                opts.local = !opts.local;
            }
            ui.toggle_value(&mut opts.snap, "Snap").on_hover_text(format!("Move {} m, rotate {} deg, scale {}", opts.snap_move, opts.snap_angle, opts.snap_scale));
            ui.separator();
            ui.toggle_value(&mut opts.grid, "Grid").on_hover_text("G");
            ui.toggle_value(&mut opts.colliders, "Colliders");
            ui.toggle_value(&mut opts.bounds, "Bounds");
            ui.toggle_value(&mut opts.top_view, "Top view");
            ui.separator();
            let play_txt = if v.paused { "Resume sim" } else { "Pause sim" };
            if ui.button(play_txt).on_hover_text("Pause or run the simulation (scripts, physics, the clock)").clicked() {
                out.push(Action::Paused(!v.paused));
            }
            let mut phys = v.physics_preview;
            if ui.toggle_value(&mut phys, "Physics preview").on_hover_text("Run the rigid bodies; turning it off puts them back").changed() {
                out.push(Action::PhysicsPreview(phys));
            }
            if ui.add(egui::Button::new(RichText::new("Play").color(Color32::BLACK)).fill(ACCENT)).on_hover_text("Play in the editor: you walk from the camera's spot. Esc comes back.").clicked() {
                out.push(Action::Play);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").on_hover_text("F1: back to the game").clicked() {
                    out.push(Action::Close);
                }
                ui.label(RichText::new(format!("{:.0} fps  {}  {} entities", v.fps, v.body, v.nodes.len())).color(DIM).size(11.0));
            });
        });
    });

    // ---------------------------------------------------------------- hierarchy
    if opts.panels.hierarchy {
        egui::Panel::left("studio_hierarchy").default_size(250.0).min_size(180.0).resizable(true).show(ui, |ui| {
            hierarchy(ui, st, v, &mut out);
        });
    }

    // ---------------------------------------------------------------- inspector / world
    if opts.panels.inspector {
        egui::Panel::right("studio_inspector").default_size(310.0).min_size(240.0).resizable(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.right, RightTab::Inspector, "Inspector");
                ui.selectable_value(&mut st.right, RightTab::World, "World");
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match st.right {
                RightTab::Inspector => inspector(ui, st, v, &mut out),
                RightTab::World => world_panel(ui, v, &mut opts, &mut out),
            });
        });
    }

    // ---------------------------------------------------------------- bottom tabs
    if opts.panels.bottom {
        egui::Panel::bottom("studio_bottom").default_size(190.0).min_size(110.0).resizable(true).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut st.bottom, BottomTab::Assets, "Assets");
                ui.selectable_value(&mut st.bottom, BottomTab::Console, "Console");
                ui.selectable_value(&mut st.bottom, BottomTab::History, "History");
                let n = v.issues.len();
                ui.selectable_value(&mut st.bottom, BottomTab::Validation, if n > 0 { format!("Validation ({n})") } else { "Validation".into() });
            });
            ui.separator();
            match st.bottom {
                BottomTab::Assets => assets(ui, st, v, &mut out),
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

    if opts != v.opts {
        out.push(Action::SetOpts(opts));
    }
    out
}

impl View {
    fn up_or_y(&self) -> DVec3 {
        if self.up.length_squared() > 0.5 { self.up } else { DVec3::Y }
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
    ui.horizontal(|ui| {
        if ui.small_button("+ Cube").clicked() {
            out.push(Action::Spawn(json!({"mesh": "cube", "name": "cube"})));
        }
        if ui.small_button("+ Sphere").clicked() {
            out.push(Action::Spawn(json!({"mesh": "sphere", "name": "sphere"})));
        }
        if ui.small_button("+ Light").clicked() {
            out.push(Action::Spawn(json!({"mesh": "sphere", "name": "light", "scale": [0.3, 0.3, 0.3], "emissive": 4.0, "_light": "lamp"})));
        }
    });
    let sel = !v.selection.is_empty();
    ui.horizontal(|ui| {
        if ui.add_enabled(sel, egui::Button::new("Duplicate").small()).on_hover_text("Ctrl+D").clicked() {
            out.push(Action::Duplicate(v.selection.clone()));
        }
        if ui.add_enabled(sel, egui::Button::new("Delete").small()).on_hover_text("Del").clicked() {
            out.push(Action::Delete(v.selection.clone()));
        }
        if ui.add_enabled(sel && v.avail.set_parent, egui::Button::new("Unparent").small()).on_hover_text("Make the selection top level").clicked() {
            out.push(Action::Reparent { ids: v.selection.clone(), parent: 0 });
        }
    });
    if !v.avail.hierarchy {
        ui.label(RichText::new("Flat list (no hierarchy tools in this build)").size(10.5).color(DIM));
    }
    ui.separator();
    let rows = tree::build_rows(&v.nodes, &st.expanded, &st.search);
    let by_id: HashMap<u32, &Node> = v.nodes.iter().map(|n| (n.id, n)).collect();
    let row_h = 20.0;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, row_h, rows.len(), |ui, range| {
        for r in &rows[range] {
            let Some(n) = by_id.get(&r.id) else { continue };
            ui.horizontal(|ui| {
                ui.add_space(r.depth as f32 * 14.0);
                if r.has_children {
                    let arrow = if r.expanded { "v" } else { ">" };
                    if ui.add(egui::Button::new(RichText::new(arrow).monospace().size(11.0)).frame(false)).clicked() && !st.expanded.remove(&r.id) {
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
                let selected = v.selection.contains(&r.id);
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
}

fn vec3_row(ui: &mut egui::Ui, label: &str, v: &mut [f64; 3], speed: f64) -> egui::Response {
    ui.horizontal(|ui| {
        ui.add_sized([58.0, 18.0], egui::Label::new(RichText::new(label).color(DIM)));
        let mut r = ui.add(egui::DragValue::new(&mut v[0]).speed(speed).max_decimals(3).prefix("x "));
        r |= ui.add(egui::DragValue::new(&mut v[1]).speed(speed).max_decimals(3).prefix("y "));
        r |= ui.add(egui::DragValue::new(&mut v[2]).speed(speed).max_decimals(3).prefix("z "));
        r
    })
    .inner
}

fn labeled<R>(ui: &mut egui::Ui, label: &str, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.add_sized([58.0, 18.0], egui::Label::new(RichText::new(label).color(DIM)));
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
        ui.label(RichText::new("Nothing selected").color(DIM));
        ui.label(RichText::new("Click an entity in the view or the scene list. Drag a box to select several; Ctrl or Shift adds.").size(11.5).color(DIM));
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
        ui.label(RichText::new(format!("{} selected; editing #{}", v.selection.len(), f.id)).color(WARN).size(11.5));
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
        ui.add_space(62.0);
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
        ui.add_space(62.0);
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
            ui.add_space(62.0);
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
            Ok(Some(p)) => {
                out.push(Action::Update(p));
                *orig = Fields { script: f.script.clone(), ..f.clone() };
            }
            Ok(None) => {}
            Err(e) => out.push(Action::Toast(e)),
        }
    }
    if light_changed && let Some(p) = f.light_params(orig) {
        out.push(Action::Light(p));
        orig.light = f.light.clone();
    }
}

fn world_panel(ui: &mut egui::Ui, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    heading(ui, "Time and weather");
    for (key, label, lo, hi, val) in &v.env {
        let mut x = *val;
        let r = labeled(ui, label, |ui| ui.add(egui::Slider::new(&mut x, *lo..=*hi).max_decimals(2)));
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
    labeled(ui, "radius m", |ui| ui.add(egui::Slider::new(&mut opts.brush.radius, 1.0..=200.0).logarithmic(true)));
    labeled(ui, "height m", |ui| ui.add(egui::Slider::new(&mut opts.brush.strength, 0.1..=20.0).logarithmic(true)));
    ui.label(RichText::new(format!("Click or drag in the view to paint. {} of 128 terrain edits used.", v.terrain_edits)).size(11.0).color(if v.terrain_edits > 110 { WARN } else { DIM }));
    if ui.button("Undo last terrain edit").clicked() {
        out.push(Action::UndoTerrain);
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
    ui.add_space(6.0);
    heading(ui, "Engine tools the Studio uses");
    let a = &v.avail;
    for (on, name, without) in [
        (a.undo, "undo / redo / history", "the Studio keeps its own undo of its edits"),
        (a.hierarchy, "hierarchy", "flat scene list"),
        (a.set_parent, "set_parent", "no re-parenting"),
        (a.transform, "transform_entities", "gizmos commit with update_entity"),
        (a.duplicate, "duplicate_entities", "copies are made with spawn_entity"),
        (a.place, "place_on_surface", "drops snap to the ground under the mouse"),
        (a.validate, "validate_world", "no validation"),
        (a.assets, "search_assets", "lists glTF files in the working folder"),
        (a.thumbs, "asset_thumbnail", "drawn icons"),
    ] {
        let t = if on { format!("{name}: yes") } else { format!("{name}: no ({without})") };
        ui.label(RichText::new(t).size(10.5).color(if on { ACCENT_DEEP } else { DIM }));
    }
}

fn assets(ui: &mut egui::Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        let r = ui.add(egui::TextEdit::singleline(&mut st.asset_query).hint_text(if v.avail.assets { "Search the asset library" } else { "Filter glTF files in the working folder" }).desired_width(260.0));
        if ui.button("Search").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
            out.push(Action::SearchAssets(st.asset_query.clone()));
        }
        ui.label(RichText::new("Drag a model into the view to place it.").size(11.0).color(DIM));
    });
    let mut prims: Vec<String> = ["cube", "sphere", "cylinder", "cone", "plane", "tree:oak", "tree:pine"].iter().map(|s| s.to_string()).collect();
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
                            if v.avail.thumbs && !path.starts_with("tree:") && path.contains('.') && !st.thumb_wanted.contains(path) {
                                st.thumb_wanted.push(path.clone());
                            }
                            icon_for(ui.painter(), r, path);
                        }
                        ui.label(RichText::new(tree::short_mesh(path)).size(10.5));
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
    if opts.grid {
        let gy = v.ground_y;
        let centre = DVec3::new((v.eye.x / 10.0).round() * 10.0, gy, (v.eye.z / 10.0).round() * 10.0);
        let r = 100.0;
        let mut k = -r;
        while k <= r {
            let major = ((centre.x + k) / 10.0).round() * 10.0 == (centre.x + k).round();
            let a = if major { 70 } else { 28 };
            let s = Stroke::new(1.0, Color32::from_white_alpha(a));
            line(p, cam, DVec3::new(centre.x + k, gy, centre.z - r), DVec3::new(centre.x + k, gy, centre.z + r), s);
            line(p, cam, DVec3::new(centre.x - r, gy, centre.z + k), DVec3::new(centre.x + r, gy, centre.z + k), s);
            k += 5.0;
        }
    }

    // ---------------------------------------------------------- boxes
    if opts.colliders || opts.bounds {
        for it in &v.items {
            if opts.colliders && it.collider {
                let col = if it.dynamic { Color32::from_rgba_unmultiplied(0xff, 0xa0, 0x40, 0xc0) } else { Color32::from_rgba_unmultiplied(0x60, 0xe0, 0xa0, 0x90) };
                obb_lines(p, cam, &it.obb, Stroke::new(1.0, col));
            } else if opts.bounds {
                obb_lines(p, cam, &it.obb, Stroke::new(1.0, Color32::from_white_alpha(60)));
            }
        }
    }
    // hover highlight
    let hovered = m.filter(|_| st.drag.is_none() && !st.looking).and_then(|m| {
        let (o, d) = cam.ray(m[0], m[1]);
        let boxes: Vec<(u32, Obb)> = v.items.iter().map(|i| (i.id, i.obb)).collect();
        math::pick(o, d, &boxes, 5000.0).map(|(id, _)| id)
    });
    if let Some(h) = hovered.filter(|h| !v.selection.contains(h)).and_then(|h| v.item(h)) {
        obb_lines(p, cam, &h.obb, Stroke::new(1.0, Color32::from_white_alpha(120)));
    }
    // selection outline and labels
    for id in &v.selection {
        if let Some(it) = v.item(*id) {
            obb_lines(p, cam, &it.obb, Stroke::new(1.8, ACCENT));
            if let Some(n) = v.nodes.iter().find(|n| n.id == *id)
                && let Some(s) = cam.project(it.obb.center + it.obb.axes[1] * it.obb.half.y)
            {
                p.text(to_pos(s) + Vec2::new(0.0, -8.0), Align2::CENTER_BOTTOM, n.label(), FontId::proportional(12.0), ACCENT);
            }
        }
    }

    // ---------------------------------------------------------- gizmo
    let primary = v.selection.first().and_then(|id| v.item(*id));
    let brush_on = !opts.brush.kind.is_empty();
    let mut gizmo_hot = None;
    if let Some(pr) = primary.filter(|_| !brush_on) {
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
            let before: Vec<(u32, Xf)> = v.selection.iter().filter_map(|id| v.item(*id).map(|it| (*id, it.stored))).collect();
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

    // ---------------------------------------------------------- terrain brush
    if brush_on && let Some(m) = m {
        let (o, d) = cam.ray(m[0], m[1]);
        if let Some(h) = math::ray_plane(o, d, DVec3::new(0.0, v.ground_y, 0.0), DVec3::Y) {
            let pts: Vec<Pos2> = (0..=40).filter_map(|i| {
                let t = i as f64 / 40.0 * std::f64::consts::TAU;
                cam.project(h + DVec3::new(t.cos(), 0.0, t.sin()) * opts.brush.radius).map(to_pos)
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new(2.0, WARN)));
        }
        let painting = resp.clicked() || (resp.dragged_by(egui::PointerButton::Primary));
        if painting {
            // one stamp per click, and along a drag one each half radius (there are only 128 edits)
            let hit = math::ray_plane(o, d, DVec3::new(0.0, v.ground_y, 0.0), DVec3::Y);
            let far_enough = match (hit, st.terrain_last) {
                (Some(h), Some(l)) => (h - l).length() > opts.brush.radius * 0.5,
                _ => true,
            };
            if far_enough || resp.clicked() {
                st.terrain_last = hit;
                out.push(Action::Terrain { kind: opts.brush.kind.clone(), origin: o, dir: d, radius: opts.brush.radius, strength: opts.brush.strength });
            }
        }
        if resp.drag_stopped() {
            st.terrain_last = None;
        }
        return;
    }

    // ---------------------------------------------------------- click and box select
    let boxes: Vec<(u32, Obb)> = v.items.iter().map(|i| (i.id, i.obb)).collect();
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
        p.text(rect.left_bottom() + Vec2::new(12.0, -10.0), Align2::LEFT_BOTTOM, "RMB look + WASD fly   click select   drag box   W/E/R gizmo   F frame   Ctrl+D duplicate   Del delete   F1 close", FontId::proportional(11.5), Color32::from_white_alpha(150));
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
    for it in &v.items {
        let cs = it.obb.corners();
        let q = [cs[0], cs[1], cs[5], cs[4]].map(|p| to(p.x, p.z));
        if !q.iter().any(|q| r.contains(*q)) {
            continue;
        }
        let sel = v.selection.contains(&it.id);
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
        items,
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
        lint: Some(("fn update(dt) {\n    let r = get_rot(ID);\n    set_rot(ID, r[0] + dt * 20.0, 0.0, 0.0);\n}".into(), json!({"ok": true, "errors": [], "warnings": []}))),
    }
}

#[cfg(test)]
pub fn env_sample() -> Vec<(&'static str, &'static str, f64, f64, f64)> {
    vec![("time_of_day", "time", 0.0, 24.0, 15.5), ("time_scale", "time rate", 0.0, 100.0, 1.0), ("cloud_cover", "clouds", 0.0, 1.0, 0.35), ("rain", "rain", 0.0, 1.0, 0.0), ("snow", "snow", 0.0, 1.0, 0.0), ("fog_density", "fog", 0.0, 1.0, 0.1), ("wind", "wind", 0.0, 1.0, 0.3)]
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
