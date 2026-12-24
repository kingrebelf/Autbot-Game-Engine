//! The Studio's newer panels: the menus, the Create panel, missions, settings, the dialogs, and "Find anything"
//! (Ctrl+K) with a form for every engine tool. Like `gui.rs` these only read the `View` and return `Action`s.

use super::chrome::{self, Icon, ACCENT, BAD, DIM, WARN};
use super::forms::{self, Form};
use super::gui::{Action, Ask, BottomTab, GuiState, Hit, LeftTab, Opts, Placing, RightTab, View};
use super::recipes::{self, Kind, Place, Recipe};
use crate::settings::{Scope, SettingInfo, SETTING_INFO};
use egui::{Key, RichText, Ui, Vec2};
use serde_json::{json, Map, Value};

/// Where the scenes a person can start from live: (id, what it is, the file it needs).
pub const STARTS: &[(&str, &str, &str, Option<&str>)] = &[
    ("empty", "Empty world", "The home planet with nothing built on it.", None),
    ("flat", "Flat ground", "The same, on nearly level land. Good for trying things.", None),
    ("showcase", "Showcase", "Every biome within a walk, and seven towns.", Some("scenes/showcase.json")),
    ("earth", "The real Earth", "Real coasts, mountains and climates at full size.", Some("scenes/earth.json")),
];

pub(super) const DEFAULT_SCENE: &str = "scenes/my_world.json";

/// Things "Find anything" can do besides creating, opening and calling tools: (title, keys, more words, what).
const COMMANDS: &[(&str, &str, &str, Cmd)] = &[
    ("New scene", "Ctrl+N", "file start blank empty", Cmd::New),
    ("Open scene", "Ctrl+O", "file load", Cmd::Open),
    ("Save scene", "Ctrl+S", "file write", Cmd::Save),
    ("Save scene as", "Ctrl+Shift+S", "file copy", Cmd::SaveAs),
    ("Undo", "Ctrl+Z", "back revert", Cmd::Undo),
    ("Redo", "Ctrl+Y", "again", Cmd::Redo),
    ("Play here", "", "test walk run game start", Cmd::Play),
    ("Player starts here", "", "spawn point position", Cmd::StartHere),
    ("Check the world for mistakes", "", "validate floating buried overlap fix", Cmd::Validate),
    ("Drop selection to the ground", "End", "snap surface rest place", Cmd::Ground),
    ("Save selection as a prefab", "", "reuse template", Cmd::Prefab),
    ("Show or hide the grid", "G", "lines", Cmd::Grid),
    ("Show or hide colliders", "", "physics boxes", Cmd::Colliders),
    ("Show or hide the top view", "", "map", Cmd::Top),
    ("Raise or lower the land", "", "terrain brush sculpt hill", Cmd::Brush),
    ("Time and weather", "", "sun rain snow fog clouds night", Cmd::Weather),
    ("Mission editor", "", "quest story graph", Cmd::MissionEditor),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cmd {
    New, Open, Save, SaveAs, Undo, Redo, Play, StartHere, Validate, Ground, Prefab, Grid, Colliders, Top, Brush, Weather, MissionEditor,
}

/// Carry out a command, from a menu or the search.
fn run(cmd: Cmd, st: &mut GuiState, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    match cmd {
        Cmd::New => st.ask = Some(Ask::New),
        Cmd::Open => st.ask = Some(Ask::Open(String::new())),
        Cmd::Save => match &v.scene {
            Some(p) => out.push(Action::SaveScene(p.clone())),
            None => st.ask = Some(Ask::SaveAs(DEFAULT_SCENE.into())),
        },
        Cmd::SaveAs => st.ask = Some(Ask::SaveAs(v.scene.clone().unwrap_or(DEFAULT_SCENE.into()))),
        Cmd::Undo => out.push(Action::Undo),
        Cmd::Redo => out.push(Action::Redo),
        Cmd::Play => out.push(Action::Play),
        Cmd::StartHere => out.push(Action::StartHere),
        Cmd::Validate => {
            st.bottom = BottomTab::Validation;
            opts.panels.bottom = true;
            out.push(Action::Validate);
        }
        Cmd::Ground if !v.selection.is_empty() => out.push(Action::Ground(v.selection.clone())),
        Cmd::Prefab if !v.selection.is_empty() => st.ask = Some(Ask::Prefab("prefab".into())),
        Cmd::Ground | Cmd::Prefab => out.push(Action::Toast("select something first".into())),
        Cmd::Grid => opts.grid = !opts.grid,
        Cmd::Colliders => opts.colliders = !opts.colliders,
        Cmd::Top => opts.top_view = !opts.top_view,
        Cmd::Brush => {
            st.right = RightTab::World;
            opts.panels.inspector = true;
            opts.brush.kind = "raise".into();
        }
        Cmd::Weather => {
            st.right = RightTab::World;
            opts.panels.inspector = true;
        }
        Cmd::MissionEditor => out.push(Action::MissionEditor),
    }
}

pub(super) fn menus(ui: &mut Ui, st: &mut GuiState, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    let item = |ui: &mut Ui, text: &str, key: &str, on: bool| {
        let c = ui.add_enabled(on, egui::Button::new(text).shortcut_text(key).min_size(Vec2::new(190.0, 0.0))).clicked();
        if c {
            ui.close();
        }
        c
    };
    ui.menu_button("File", |ui| {
        for (c, t, k) in [(Cmd::New, "New...", "Ctrl+N"), (Cmd::Open, "Open...", "Ctrl+O"), (Cmd::Save, "Save", "Ctrl+S"), (Cmd::SaveAs, "Save as...", "Ctrl+Shift+S")] {
            if item(ui, t, k, true) {
                run(c, st, v, opts, out);
            }
        }
        ui.separator();
        if item(ui, "Player starts here", "", true) {
            run(Cmd::StartHere, st, v, opts, out);
        }
    });
    let sel = !v.selection.is_empty();
    ui.menu_button("Edit", |ui| {
        if item(ui, "Undo", "Ctrl+Z", true) {
            out.push(Action::Undo);
        }
        if item(ui, "Redo", "Ctrl+Y", true) {
            out.push(Action::Redo);
        }
        ui.separator();
        if item(ui, "Copy", "Ctrl+C", sel) {
            out.push(Action::Copy(v.selection.clone()));
        }
        if item(ui, "Duplicate", "Ctrl+D", sel) {
            out.push(Action::Duplicate(v.selection.clone()));
        }
        if item(ui, "Delete", "Del", sel) {
            out.push(Action::Delete(v.selection.clone()));
        }
        ui.separator();
        if item(ui, "Drop to the ground", "End", sel) {
            run(Cmd::Ground, st, v, opts, out);
        }
        if item(ui, "Save as prefab...", "", sel) {
            run(Cmd::Prefab, st, v, opts, out);
        }
    });
    ui.menu_button("View", |ui| {
        ui.checkbox(&mut opts.panels.hierarchy, "Left panel");
        ui.checkbox(&mut opts.panels.inspector, "Right panel");
        ui.checkbox(&mut opts.panels.bottom, "Bottom panel");
        ui.separator();
        ui.checkbox(&mut opts.top_view, "Top view");
        ui.checkbox(&mut opts.grid, "Ground grid");
        ui.checkbox(&mut opts.colliders, "Colliders");
        ui.checkbox(&mut opts.bounds, "All bounding boxes");
    });
}

// ------------------------------------------------------------------ Create

fn choice_box(ui: &mut Ui, salt: (&str, &str), list: &[(String, String)], cur: &mut String) -> bool {
    let shown = list.iter().find(|c| c.0 == *cur).map(|c| c.1.clone()).unwrap_or_else(|| if cur.is_empty() { "By the rules".into() } else { recipes::human(cur) });
    let mut changed = false;
    egui::ComboBox::from_id_salt(salt).selected_text(shown).width(ui.available_width() - 8.0).height(320.0).show_ui(ui, |ui| {
        for (value, label) in list {
            if ui.selectable_label(cur == value, label).clicked() {
                *cur = value.clone();
                changed = true;
            }
        }
    });
    changed
}

fn recipe_field(ui: &mut Ui, r: &'static Recipe, fd: &recipes::Field, vals: &mut Map<String, Value>, v: &View) {
    let mut val = vals.get(fd.key).cloned().unwrap_or_else(|| fd.default(&v.choices));
    let mut changed = false;
    // free text gets the panel's whole width
    if let Kind::Text(hint) = fd.kind {
        ui.label(RichText::new(fd.label).color(DIM));
        let mut s = val.as_str().unwrap_or("").to_string();
        let resp = ui.add(egui::TextEdit::multiline(&mut s).desired_rows(2).desired_width(f32::INFINITY).hint_text(hint));
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, fd.label));
        if resp.changed() {
            vals.insert(fd.key.into(), json!(s));
        }
        ui.add_space(2.0);
        return;
    }
    if let Kind::Flag(_) = fd.kind {
        let mut b = val.as_bool().unwrap_or(false);
        if ui.checkbox(&mut b, fd.label).changed() {
            vals.insert(fd.key.into(), json!(b));
        }
        return;
    }
    ui.horizontal(|ui| {
        chrome::label(ui, fd.label, 104.0, DIM);
        match fd.kind {
            Kind::Pick(list) => {
                let mut s = val.as_str().unwrap_or("").to_string();
                changed = choice_box(ui, (r.id, fd.key), v.choices.get(list).map(|c| c.as_slice()).unwrap_or(&[]), &mut s);
                val = json!(s);
            }
            Kind::Of(list) => {
                let list: Vec<(String, String)> = list.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
                let mut s = val.as_str().unwrap_or("").to_string();
                changed = choice_box(ui, (r.id, fd.key), &list, &mut s);
                val = json!(s);
            }
            Kind::Num { lo, hi, log, unit, .. } => {
                let mut x = val.as_f64().unwrap_or(lo);
                ui.spacing_mut().slider_width = (ui.available_width() - 70.0).max(40.0);
                changed = ui.add(egui::Slider::new(&mut x, lo..=hi).logarithmic(log).max_decimals(if hi > 20.0 { 0 } else { 2 }).suffix(unit)).changed();
                val = json!(x);
            }
            Kind::Int { lo, hi, .. } => {
                let mut x = val.as_i64().unwrap_or(lo);
                changed = ui.add(egui::DragValue::new(&mut x).range(lo..=hi).speed((hi - lo) as f64 / 800.0 + 0.05)).changed();
                val = json!(x);
            }
            Kind::Auto { hi } => {
                let mut x = val.as_i64().unwrap_or(0);
                let d = egui::DragValue::new(&mut x).range(0..=hi).speed(10.0).custom_formatter(|n, _| if n < 1.0 { "By the rules".into() } else { format!("{n:.0}") });
                changed = ui.add(d).on_hover_text("Drag, or double-click to type. 0 leaves it to the rules.").changed();
                val = json!(x);
            }
            Kind::Seed => {
                let mut x = val.as_i64().unwrap_or(1);
                changed = ui.add(egui::DragValue::new(&mut x).range(0..=999_999).speed(0.1)).changed();
                if chrome::icon_button(ui, Icon::Dice, false, true, "Roll another variation").clicked() {
                    // any well-mixed function of the last number will do
                    x = (x.wrapping_mul(48_271).wrapping_add(12_345)).rem_euclid(99_991) + 1;
                    changed = true;
                }
                val = json!(x);
            }
            Kind::Name(_) => {
                let mut s = val.as_str().unwrap_or("").to_string();
                changed = ui.add(egui::TextEdit::singleline(&mut s).desired_width(f32::INFINITY)).changed();
                val = json!(s);
            }
            Kind::Text(_) | Kind::Flag(_) => {}
        }
    });
    if changed {
        vals.insert(fd.key.into(), val);
    }
}

/// The recipe's Name field, if it has one.
fn name_key(r: &Recipe) -> Option<&'static recipes::Field> {
    r.fields.iter().find(|f| matches!(f.kind, Kind::Name(_)))
}

/// "town" -> "town 2" when a plan of that name exists: a second town must not replace the first.
pub(super) fn free_name(want: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(want) {
        return want.to_string();
    }
    let base = want.rsplit_once(' ').filter(|(_, n)| n.parse::<u32>().is_ok()).map(|(b, _)| b).unwrap_or(want);
    (2..).map(|n| format!("{base} {n}")).find(|n| !taken(n)).unwrap()
}

pub(super) fn make(r: &'static Recipe, params: Map<String, Value>) -> Action {
    let run = Action::Run { label: format!("Making: {}", r.title.to_lowercase()), tool: r.tool.into(), params };
    if r.drastic { Action::Ask(Box::new(run)) } else { run }
}

pub(super) fn create(ui: &mut Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    st.wants.plans = true;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        let Some(r) = st.recipe.and_then(recipes::find) else {
            chrome::note(ui, "Pick what to make, set a few dials, then click in the view.");
            let mut group = "";
            for r in recipes::RECIPES {
                if r.group != group {
                    group = r.group;
                    chrome::section(ui, group);
                }
                if chrome::card(ui, r.icon, r.title, false).on_hover_text(r.about).clicked() {
                    st.recipe = Some(r.id);
                }
            }
            places(ui, v, out);
            return;
        };
        if ui.button("‹ All").clicked() {
            st.recipe = None;
            st.placing = None;
            return;
        }
        ui.horizontal(|ui| {
            let (b, _) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::hover());
            chrome::paint(ui.painter(), b, r.icon, ACCENT);
            ui.label(RichText::new(r.title).size(16.0).strong());
        });
        ui.label(RichText::new(r.about).size(11.5).color(DIM));
        ui.add_space(4.0);
        let vals = st.vals.entry(r.id).or_default();
        for fd in r.fields {
            recipe_field(ui, r, fd, vals, v);
        }
        ui.add_space(6.0);
        let missing = r.fields.iter().find(|f| matches!(f.kind, Kind::Pick(l) if v.choices.get(l).is_none_or(|c| c.is_empty())));
        if let Some(f) = missing {
            chrome::note(ui, if r.id == "roads_live" { "There is no town yet. Make one first.".to_string() } else { format!("No choices for {} yet.", f.label.to_lowercase()) });
        }
        let ready = missing.is_none();
        let placing = st.placing.as_ref().is_some_and(|p| p.recipe.id == r.id);
        ui.horizontal_wrapped(|ui| {
            if r.place == Place::None {
                if ui.add_enabled_ui(ready, |ui| chrome::primary(ui, "Make it").clicked()).inner {
                    out.push(make(r, recipes::params(r, vals, &v.choices)));
                }
                return;
            }
            if placing {
                if ui.button("Stop placing (Esc)").clicked() {
                    st.placing = None;
                }
            } else if ui.add_enabled_ui(ready, |ui| chrome::primary(ui, "Place in the view").clicked()).inner {
                let mut params = recipes::params(r, vals, &v.choices);
                if let Some(k) = name_key(r) && matches!(r.id, "settlement" | "city") {
                    let want = params.get(k.key).and_then(Value::as_str).unwrap_or("town").to_string();
                    let name = free_name(&want, |n| v.plans.iter().any(|p| p.name == n));
                    params.insert(k.key.into(), json!(name));
                    vals.insert(k.key.into(), json!(name));
                }
                st.placing = Some(Placing { recipe: r, params, radius: recipes::footprint(r, vals), pts: vec![] });
            }
            // the same name again replaces what stands there
            if let Some(pts) = st.made.get(r.id).filter(|_| ready && !placing && matches!(r.id, "settlement" | "city"))
                && ui.button("Another version").on_hover_text("Same place and dials, next variation. Replaces the one just made.").clicked()
            {
                let seed = vals.get("seed").and_then(Value::as_i64).unwrap_or(1) + 1;
                vals.insert("seed".into(), json!(seed));
                let mut params = recipes::params(r, vals, &v.choices);
                recipes::place(r, &mut params, pts);
                out.push(make(r, params));
            }
        });
        if placing {
            ui.label(RichText::new(if matches!(r.place, Place::Line(..)) { "Click where it starts, then where it ends." } else { "Click in the view where it should go." }).size(11.5).color(WARN));
        }
        if matches!(r.id, "settlement" | "city") {
            places(ui, v, out);
        }
    });
}

/// The towns and cities that stand, to go back to or take away.
fn places(ui: &mut Ui, v: &View, out: &mut Vec<Action>) {
    if v.plans.is_empty() {
        return;
    }
    ui.add_space(8.0);
    chrome::section(ui, "In this world");
    for p in &v.plans {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 145.0).max(40.0);
            chrome::label(ui, &p.name, w, chrome::TEXT).on_hover_text(&p.label);
            if ui.small_button("Go to").clicked() {
                out.push(Action::GotoPlan(p.name.clone()));
            }
            if ui.small_button("Remove").clicked() {
                let mut m = Map::new();
                m.insert("name".into(), json!(p.name));
                out.push(Action::Run { label: format!("Removing {}", p.name), tool: if p.city { "clear_city" } else { "clear_settlement" }.into(), params: m });
            }
        });
    }
}

// ------------------------------------------------------------------ missions

pub(super) fn missions(ui: &mut Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    st.wants.missions = true;
    ui.horizontal(|ui| {
        if ui.button("Open the mission editor").on_hover_text("The visual graph editor, in your web browser").clicked() {
            out.push(Action::MissionEditor);
        }
        if v.missions.is_empty() {
            chrome::note(ui, "No missions yet. Missions are files in the missions folder; the editor writes them for you.");
        }
    });
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Grid::new("studio_missions").num_columns(4).striped(true).spacing(Vec2::new(16.0, 4.0)).show(ui, |ui| {
            for m in &v.missions {
                ui.label(&m.title).on_hover_text(&m.id);
                let col = match m.state.as_str() {
                    "active" => ACCENT,
                    "failed" => BAD,
                    "available" => chrome::TEXT,
                    _ => DIM,
                };
                ui.label(RichText::new(recipes::human(&m.state)).color(col));
                ui.label(RichText::new(format!("{}  {} steps", recipes::human(&m.category), m.nodes)).color(DIM));
                ui.horizontal(|ui| {
                    if m.state == "active" {
                        if ui.small_button("Stop").clicked() {
                            out.push(Action::Mission { op: "stop_mission", id: m.id.clone() });
                        }
                    } else if ui.small_button("Play").on_hover_text("Start it and walk from here. Esc comes back.").clicked() {
                        out.push(Action::Mission { op: "start_mission", id: m.id.clone() });
                    }
                    for (label, tool, tip) in [("Check", "validate_mission", "Look for broken links, dead ends and goals that cannot be met"), ("Try every path", "simulate_player", "Play all branches at once and list the endings")] {
                        if ui.small_button(label).on_hover_text(tip).clicked() {
                            let mut f = Form::new(tool);
                            f.vals.insert(if tool == "simulate_player" { "mission" } else { "id" }.into(), json!(m.id));
                            out.push(Action::RunForm { tool: tool.into(), params: f.vals.clone() });
                            st.form = Some(f);
                        }
                    }
                });
                ui.end_row();
            }
        });
    });
}

// ------------------------------------------------------------------ settings

/// The widget for one setting, by its type and range. Returns the new value once a change is finished.
fn setting_row(ui: &mut Ui, i: &SettingInfo, cur: &Value) -> Option<Value> {
    let mut new = None;
    ui.horizontal(|ui| {
        chrome::label(ui, &recipes::human(i.key), 160.0, chrome::TEXT)
            .on_hover_text(format!("{}\n\n{}{}", i.key, i.doc, if i.live { "" } else { "\nTakes effect after a restart." }));
        match cur {
            Value::Bool(b) => {
                let mut b = *b;
                if ui.checkbox(&mut b, "").changed() {
                    new = Some(json!(b));
                }
            }
            Value::Number(n) if !i.choices.is_empty() => {
                let x = n.as_f64().unwrap_or(0.0);
                egui::ComboBox::from_id_salt(("setting", i.key)).selected_text(format!("{x}")).width(80.0).show_ui(ui, |ui| {
                    for c in i.choices {
                        if ui.selectable_label(x == *c, format!("{c}")).clicked() {
                            new = Some(if n.is_f64() { json!(c) } else { json!(*c as i64) });
                        }
                    }
                });
            }
            Value::Number(n) => {
                let whole = !n.is_f64();
                let before = n.as_f64().unwrap_or(0.0);
                let mut x = before;
                let span = (i.max - i.min).abs();
                let speed = if whole { (span / 500.0).clamp(0.05, 100.0) } else { (span / 500.0).clamp(0.0005, 50.0) };
                let r = ui.add(egui::DragValue::new(&mut x).range(i.min..=i.max).speed(speed).max_decimals(if whole { 0 } else if i.max <= 0.1 { 6 } else { 4 }).update_while_editing(false).suffix(if i.unit.is_empty() { String::new() } else { format!(" {}", i.unit) }));
                if r.changed() && x != before {
                    new = Some(if whole { json!(x.round() as i64) } else { json!((x * 1e4).round() / 1e4) });
                }
            }
            Value::String(s) => {
                // free words: applied when the field is left
                let id = ui.scope_id().with(("setting", i.key));
                let mut t = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| s.clone());
                let r = ui.add(egui::TextEdit::singleline(&mut t).desired_width(90.0));
                if r.lost_focus() {
                    ui.data_mut(|d| d.remove::<String>(id));
                    if t != *s {
                        new = Some(json!(t));
                    }
                } else if r.has_focus() {
                    ui.data_mut(|d| d.insert_temp(id, t));
                }
            }
            _ => {}
        }
    });
    new
}

pub(super) fn settings_panel(ui: &mut Ui, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    st.wants.settings = true;
    ui.add(egui::TextEdit::singleline(&mut st.settings_search).hint_text("Search settings").desired_width(f32::INFINITY));
    ui.horizontal(|ui| {
        ui.label(RichText::new("Quality").color(DIM));
        for p in ["low", "medium", "high", "ultra"] {
            if ui.button(recipes::human(p)).clicked() {
                out.push(Action::Settings(json!({ "preset": p })));
            }
        }
    });
    let q = st.settings_search.trim().to_string();
    for (scope, title) in [(Scope::World, "World (saved with the scene)"), (Scope::Quality, "Quality (this computer)"), (Scope::Display, "Display and controls (this computer)")] {
        let list: Vec<&SettingInfo> = SETTING_INFO.iter().filter(|i| i.scope == scope && (q.is_empty() || forms::score(&q, &i.key.replace('_', " "), i.doc).is_some_and(|s| s > 900))).collect();
        if list.is_empty() {
            continue;
        }
        egui::CollapsingHeader::new(title).id_salt(title).default_open(scope == Scope::World).open((!q.is_empty()).then_some(true)).show(ui, |ui| {
            for i in list {
                if let Some(cur) = v.settings.get(i.key)
                    && let Some(new) = setting_row(ui, i, cur)
                {
                    out.push(Action::Settings(json!({ i.key: new })));
                }
            }
        });
    }
}

// ------------------------------------------------------------------ dialogs

pub(super) fn dialogs(ctx: &egui::Context, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    let Some(mut ask) = st.ask.take() else { return };
    let mut close = false;
    let mut next = None;
    let mut switch = None;
    let resp = egui::Modal::new(egui::Id::unique("studio_ask")).show(ctx, |ui| {
        ui.set_width(420.0);
        let title = |ui: &mut Ui, t: &str| {
            ui.label(RichText::new(t).size(17.0).strong());
            ui.add_space(4.0);
        };
        let enter = ui.input(|i| i.key_pressed(Key::Enter));
        match &mut ask {
            Ask::New => {
                title(ui, "New scene");
                for (id, name, about, file) in STARTS {
                    if file.is_some_and(|f| !v.scenes.iter().any(|s| s == f)) {
                        continue;
                    }
                    if chrome::card(ui, if *id == "earth" { Icon::Planet } else { Icon::Mountain }, name, false).clicked() {
                        out.push(Action::NewScene(id));
                        close = true;
                    }
                    chrome::note(ui, *about);
                }
            }
            Ask::Open(q) => {
                st.wants.files = true;
                title(ui, "Open scene");
                ui.add(egui::TextEdit::singleline(q).hint_text("Search, or type a path").desired_width(f32::INFINITY)).request_focus();
                ui.add_space(4.0);
                let shown: Vec<&String> = v.scenes.iter().filter(|s| q.trim().is_empty() || forms::score(q, s, "").is_some()).collect();
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for s in &shown {
                        let name = s.rsplit('/').next().unwrap_or(s).trim_end_matches(".json");
                        let text = if s.as_str() == super::RECOVERY { "Recovered work (not saved)".to_string() } else { recipes::human(name) };
                        let b = egui::Button::selectable(v.scene.as_ref() == Some(*s), text).shortcut_text(s.as_str()).min_size(Vec2::new(ui.available_width(), 24.0));
                        if ui.add(b).clicked() {
                            out.push(Action::OpenScene(s.to_string()));
                            close = true;
                        }
                    }
                });
                if enter && !close {
                    let typed = q.trim();
                    if typed.ends_with(".json") {
                        out.push(Action::OpenScene(typed.into()));
                        close = true;
                    } else if let Some(s) = shown.first() {
                        out.push(Action::OpenScene(s.to_string()));
                        close = true;
                    }
                }
            }
            Ask::SaveAs(p) => {
                st.wants.files = true;
                title(ui, "Save scene as");
                ui.add(egui::TextEdit::singleline(p).desired_width(f32::INFINITY)).request_focus();
                let mut path = p.trim().replace('\\', "/");
                if !path.is_empty() && !path.ends_with(".json") {
                    path.push_str(".json");
                }
                if !path.is_empty() && !path.contains('/') {
                    path = format!("scenes/{path}");
                }
                let taken = v.scenes.contains(&path) && v.scene.as_ref() != Some(&path);
                ui.label(RichText::new(if taken { format!("{path} exists and will be replaced.") } else { path.clone() }).size(11.5).color(if taken { WARN } else { DIM }));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if (chrome::primary(ui, if taken { "Replace" } else { "Save" }).clicked() || (enter && !taken)) && !path.is_empty() {
                        out.push(Action::SaveScene(path));
                        next = st.then.take();
                        close = true;
                    }
                    close |= ui.button("Cancel").clicked();
                });
            }
            Ask::Unsaved(a) => {
                title(ui, "Save your changes first?");
                ui.label("The scene has changes that are not saved.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if chrome::primary(ui, "Save").clicked() {
                        match &v.scene {
                            Some(p) => {
                                out.push(Action::SaveScene(p.clone()));
                                next = Some((**a).clone());
                                close = true;
                            }
                            None => {
                                st.then = Some((**a).clone());
                                switch = Some(Ask::SaveAs(DEFAULT_SCENE.into()));
                            }
                        }
                    } else if ui.button("Don't save").clicked() {
                        next = Some((**a).clone());
                        close = true;
                    } else if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            }
            Ask::Drastic(a) => {
                title(ui, "Remake the land?");
                ui.label("This changes the whole planet under everything you have placed. Undo brings it back.");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if chrome::primary(ui, "Remake it").clicked() {
                        out.push((**a).clone());
                        close = true;
                    }
                    close |= ui.button("Cancel").clicked();
                });
            }
            Ask::Prefab(name) => {
                title(ui, "Save as prefab");
                ui.add(egui::TextEdit::singleline(name).hint_text("Name").desired_width(f32::INFINITY)).request_focus();
                chrome::note(ui, "It appears under Assets, ready to place again. Changing the prefab changes every copy.");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if (chrome::primary(ui, "Save").clicked() || enter) && !name.trim().is_empty() {
                        out.push(Action::MakePrefab(name.trim().into()));
                        close = true;
                    }
                    close |= ui.button("Cancel").clicked();
                });
            }
        }
    });
    if let Some(a) = next {
        st.sure = true;
        out.push(a);
    }
    if close || resp.should_close() {
        st.then = None;
    } else {
        st.ask = Some(switch.unwrap_or(ask));
    }
}

// ------------------------------------------------------------------ find anything

/// Everything that matches, best first.
pub(super) fn search(q: &str, v: &View) -> Vec<(i32, Hit)> {
    // names of tools and settings may be typed as they are written
    let q = &q.replace('_', " ");
    let mut hits: Vec<(i32, Hit)> = vec![];
    // what a person means comes before the engine's own names
    let mut add = |score: Option<i32>, bonus: i32, h: Hit| {
        if let Some(s) = score {
            hits.push((s + bonus, h));
        }
    };
    for (i, c) in COMMANDS.iter().enumerate() {
        add(forms::score(q, c.0, c.2), 3000, Hit::Command(i));
    }
    for r in recipes::RECIPES {
        add(forms::score(q, r.title, &format!("{} create make build", r.about)), 2500, Hit::Recipe(r.id));
    }
    if !q.trim().is_empty() {
        for s in v.scenes.iter() {
            add(forms::score(q, &s.replace(['_', '/'], " "), "open scene"), 500, Hit::Scene(s.clone()));
        }
        for i in SETTING_INFO {
            add(forms::score(q, &i.key.replace('_', " "), i.doc), 300, Hit::Setting(i.key));
        }
        for t in crate::tools::registry() {
            add(forms::score(q, &t.name.replace('_', " "), t.doc), 0, Hit::Tool(t.name));
        }
        // (letters merely in order would match far too many entities)
        let low = q.trim().to_lowercase();
        for n in v.nodes.iter().filter(|n| n.name.to_lowercase().contains(&low) || low.strip_prefix('#').is_some_and(|x| x == n.id.to_string())).take(30) {
            add(Some(6000), 0, Hit::Entity(n.id, n.label()));
        }
    }
    hits.sort_by_key(|h| -h.0);
    hits.truncate(60);
    hits
}

pub(super) fn find_anything(ctx: &egui::Context, st: &mut GuiState, v: &View, opts: &mut Opts, out: &mut Vec<Action>) {
    let Some(mut f) = st.find.take() else { return };
    st.wants.files = true;
    let mut chosen = None;
    let resp = egui::Modal::new(egui::Id::unique("studio_find")).show(ctx, |ui| {
        ui.set_width(560.0);
        // the list keys must not reach the text field
        let (up, down, enter) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.key_pressed(Key::Enter)));
        let r = ui.add(egui::TextEdit::singleline(&mut f.text).hint_text("Find anything: a command, something to make, an entity, a setting, an engine tool").font(egui::FontId::proportional(15.0)).margin(Vec2::new(8.0, 7.0)).desired_width(f32::INFINITY));
        r.request_focus();
        if f.hits.is_none() || r.changed() {
            f.hits = Some(search(&f.text, v).into_iter().map(|h| h.1).collect());
            f.at = 0;
        }
        let hits = f.hits.as_ref().unwrap();
        if down {
            f.at = (f.at + 1).min(hits.len().saturating_sub(1));
        }
        if up {
            f.at = f.at.saturating_sub(1);
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().max_height(380.0).auto_shrink([false, true]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (i, h) in hits.iter().enumerate() {
                let (kind, title, more) = match h {
                    Hit::Command(c) => ("Command", COMMANDS[*c].0.to_string(), COMMANDS[*c].1),
                    Hit::Recipe(id) => ("Create", recipes::find(id).map(|r| r.title).unwrap_or(id).to_string(), ""),
                    Hit::Scene(s) => ("Scene", s.clone(), ""),
                    Hit::Setting(k) => ("Setting", recipes::human(k), *k),
                    Hit::Tool(t) => ("Tool", recipes::human(t), *t),
                    Hit::Entity(_, l) => ("Entity", l.clone(), ""),
                };
                let (rect, r) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), egui::Sense::click());
                if r.hovered() && ui.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    f.at = i;
                }
                let on = f.at == i;
                if on {
                    ui.painter().rect_filled(rect, 5.0, egui::Color32::from_rgb(0x2a, 0x36, 0x46));
                    if up || down {
                        ui.scroll_to_rect(rect, None);
                    }
                }
                let p = ui.painter();
                p.text(rect.left_center() + Vec2::new(8.0, 0.0), egui::Align2::LEFT_CENTER, kind, egui::FontId::proportional(11.0), DIM);
                p.text(rect.left_center() + Vec2::new(76.0, 0.0), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(13.0), if on { ACCENT } else { chrome::TEXT });
                p.text(rect.right_center() - Vec2::new(8.0, 0.0), egui::Align2::RIGHT_CENTER, more, egui::FontId::monospace(11.0), DIM);
                if r.clicked() || (enter && on) {
                    chosen = Some(h.clone());
                }
            }
            if hits.is_empty() {
                chrome::note(ui, "Nothing matches. Try another word.");
            }
        });
    });
    match chosen {
        None if !resp.should_close() => st.find = Some(f),
        None => {}
        Some(Hit::Command(i)) => run(COMMANDS[i].3, st, v, opts, out),
        Some(Hit::Recipe(id)) => {
            st.left = LeftTab::Create;
            st.recipe = Some(id);
            opts.panels.hierarchy = true;
        }
        Some(Hit::Scene(s)) => out.push(Action::OpenScene(s)),
        Some(Hit::Setting(k)) => {
            st.right = RightTab::Settings;
            st.settings_search = k.replace('_', " ");
            opts.panels.inspector = true;
        }
        Some(Hit::Tool(t)) => st.form = Some(Form::new(t)),
        Some(Hit::Entity(id, _)) => {
            out.push(Action::Select(vec![id]));
            out.push(Action::Frame(vec![id]));
        }
    }
}

/// The form of one engine tool, and what it answered.
pub(super) fn tool_window(ctx: &egui::Context, st: &mut GuiState, v: &View, out: &mut Vec<Action>) {
    let Some(mut f) = st.form.take() else { return };
    let Some(t) = crate::tools::find(&f.tool) else { return };
    let mut open = true;
    egui::Window::new(recipes::human(t.name)).id(egui::Id::unique("studio_tool")).open(&mut open).default_width(460.0).collapsible(false).default_pos([330.0, 90.0]).show(ctx, |ui| {
        ui.set_max_width(560.0);
        egui::ScrollArea::vertical().max_height(110.0).id_salt("about").show(ui, |ui| ui.label(RichText::new(t.doc).size(11.5).color(DIM)));
        ui.separator();
        let at = v.cursor_or_ahead();
        let mut enter = false;
        egui::ScrollArea::vertical().max_height(300.0).id_salt("fields").show(ui, |ui| enter = forms::draw(ui, &mut f, t, at, &v.selection));
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if chrome::primary(ui, "Run").clicked() || enter {
                match f.collect(t) {
                    Ok(params) => {
                        f.result = None;
                        out.push(Action::RunForm { tool: t.name.into(), params });
                    }
                    Err(e) => f.result = Some(Err(e)),
                }
            }
            ui.label(RichText::new(t.name).monospace().size(11.0).color(DIM));
        });
        match &f.result {
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(BAD));
            }
            Some(Ok(s)) => {
                egui::ScrollArea::both().max_height(220.0).id_salt("result").show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(s).monospace().size(11.0)).selectable(true).extend());
                });
            }
            None => {}
        }
    });
    if open {
        st.form = Some(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_do_not_collide() {
        let taken = |n: &str| ["town", "town 2"].contains(&n);
        assert_eq!(free_name("village", taken), "village");
        assert_eq!(free_name("town", taken), "town 3");
        assert_eq!(free_name("town 2", taken), "town 3");
    }

    #[test]
    fn search_finds_what_people_type() {
        let v = super::super::gui::sample_view();
        let first = |q: &str| search(q, &v).into_iter().next().map(|h| h.1);
        assert_eq!(first("save"), Some(Hit::Command(2)));
        assert_eq!(first("town"), Some(Hit::Recipe("settlement")));
        assert_eq!(first("spawn_light"), Some(Hit::Tool("spawn_light")));
        assert!(matches!(first("market hall"), Some(Hit::Entity(1, _))));
        assert!(search("fog density", &v).iter().take(3).any(|h| h.1 == Hit::Setting("fog_density")));
        assert!(!search("", &v).is_empty(), "something to pick from before typing");
    }
}
