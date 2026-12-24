//! In-game overlays drawn with the HUD text renderer: the controls/help screen
//! (shown at startup, H) and the pause/settings menu (Esc).
//!
//! The overlays only build glyph lists and change engine state; anything that
//! needs the window (fullscreen, resolution, saving the settings file) is queued
//! as a `UiAction` for main.rs to carry out.

use crate::agent::AgentState;
use crate::engine::Engine;
use crate::renderer::Glyph;
use crate::settings::PRESETS;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiAction {
    SetFullscreen(bool),
    SetWindowSize(u32, u32),
    /// The player changed a setting; write the settings file.
    SaveSettings,
}

#[derive(Default)]
pub struct Ui {
    pub help_open: bool,
    pub menu_open: bool,
    pub menu_sel: usize,
    pub actions: Vec<UiAction>,
    /// Set by main.rs when there is a window (the menu needs one).
    pub windowed: bool,
    pub fullscreen: bool,
    pub window_size: (u32, u32),
    pub monitor_size: (u32, u32),
    pub show_help_on_start: bool,
    /// Whether the simulation was already paused when the menu opened.
    was_paused: bool,
    /// Result of the last save or load from the menu, shown beside those rows.
    pub save_status: String,
    pub load_status: String,
    /// The mouse button went down on a slider and is still held: moving the mouse drags it.
    pub dragging: bool,
    /// When the menu or the controls screen last opened, for the short fade-in (None: fully shown).
    pub opened: Option<std::time::Instant>,
    /// The key bindings screen, while it is open (over the pause menu).
    pub binds: Option<crate::bindui::Binds>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row {
    Resume,
    SaveGame,
    LoadGame,
    Preset,
    Resolution,
    Fullscreen,
    TimeOfDay,
    Fov,
    Vsync,
    HudScale,
    SubtitleScale,
    Hud,
    Volume,
    Bindings,
    Rumble,
    HelpAtStart,
    Controls,
    Quit,
}

pub const ROWS: &[Row] = &[Row::Resume, Row::SaveGame, Row::LoadGame, Row::Preset, Row::Resolution, Row::Fullscreen, Row::Vsync, Row::Fov, Row::TimeOfDay, Row::Volume, Row::HudScale, Row::SubtitleScale, Row::Hud, Row::Bindings, Row::Rumble, Row::Controls, Row::HelpAtStart, Row::Quit];

/// The menu's sections: the row each starts at, and its heading ("" = only a dividing line).
const GROUPS: &[(usize, &str)] = &[(3, "DISPLAY"), (8, "WORLD AND SOUND"), (10, "INTERFACE"), (13, "CONTROLS"), (17, "")];

const RESOLUTIONS: &[(u32, u32)] = &[(1280, 720), (1600, 900), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)];

impl Ui {
    pub fn open_menu(&mut self, agent: &mut AgentState) {
        if self.menu_open {
            return;
        }
        self.menu_open = true;
        self.opened = Some(std::time::Instant::now());
        self.help_open = false;
        self.menu_sel = 0;
        self.save_status.clear();
        self.load_status.clear();
        self.was_paused = agent.paused;
        agent.paused = true;
    }

    pub fn close_menu(&mut self, agent: &mut AgentState) {
        if !self.menu_open {
            return;
        }
        self.menu_open = false;
        self.binds = None;
        self.dragging = false;
        agent.paused = self.was_paused;
    }

    /// True while an overlay has the keyboard and mouse.
    pub fn captures_input(&self) -> bool {
        self.help_open || self.menu_open
    }

    pub fn move_sel(&mut self, d: i32) {
        let n = ROWS.len() as i32;
        self.menu_sel = (self.menu_sel as i32 + d).rem_euclid(n) as usize;
    }
}

fn on_off(b: bool) -> &'static str {
    if b { "on" } else { "off" }
}

fn row_text(e: &Engine, row: Row) -> (&'static str, String) {
    let s = &e.settings;
    match row {
        Row::Resume => ("Resume", String::new()),
        Row::SaveGame => ("Quicksave", e.ui.save_status.clone()),
        Row::LoadGame => ("Load last save", if e.ui.load_status.is_empty() { e.saves.last_slot.clone().unwrap_or_default() } else { e.ui.load_status.clone() }),
        Row::Preset => ("Quality", s.preset_name().unwrap_or("custom").to_string()),
        Row::Resolution => ("Resolution", if e.ui.fullscreen { format!("{}x{} (fullscreen)", e.ui.window_size.0, e.ui.window_size.1) } else { format!("{}x{}", e.ui.window_size.0, e.ui.window_size.1) }),
        Row::Fullscreen => ("Fullscreen", on_off(e.ui.fullscreen).to_string()),
        Row::TimeOfDay => ("Time of day", format!("{:02}:{:02}", s.time_of_day as u32 % 24, (s.time_of_day.fract() * 60.0) as u32)),
        Row::Fov => ("Field of view", format!("{:.0}", s.fov)),
        Row::Vsync => ("VSync", on_off(s.vsync).to_string()),
        Row::Hud => ("Stats HUD", on_off(s.hud).to_string()),
        Row::HudScale => ("HUD size", format!("{:.0}%", s.hud_scale * 100.0)),
        Row::SubtitleScale => ("Subtitle size", format!("{:.0}%", s.subtitle_scale * 100.0)),
        Row::Bindings => ("Key bindings", String::new()),
        Row::Rumble => ("Controller rumble", if s.rumble <= 0.0 { "off".into() } else { format!("{:.0}%", s.rumble * 100.0) }),
        Row::Volume => ("Volume", format!("{:.0}%", s.volume * 100.0)),
        Row::HelpAtStart => ("Show controls at startup", on_off(e.ui.show_help_on_start).to_string()),
        Row::Controls => ("Controls and commands", String::new()),
        Row::Quit => ("Quit", String::new()),
    }
}

/// Next entry of `list` after (dir > 0) or before (dir < 0) the one nearest to `cur`.
fn step_resolution(cur: (u32, u32), monitor: (u32, u32), dir: i32) -> (u32, u32) {
    let fits: Vec<(u32, u32)> = RESOLUTIONS.iter().copied().filter(|r| monitor.0 == 0 || (r.0 <= monitor.0 && r.1 <= monitor.1)).collect();
    if fits.is_empty() {
        return cur;
    }
    let nearest = fits.iter().enumerate().min_by_key(|(_, r)| (r.0 as i64 - cur.0 as i64).abs() + (r.1 as i64 - cur.1 as i64).abs()).map(|(i, _)| i).unwrap_or(0);
    let exact = fits[nearest] == cur;
    let i = if exact || dir == 0 { (nearest as i32 + dir.signum()).rem_euclid(fits.len() as i32) as usize } else { nearest };
    fits[i]
}

/// For the cursor at `mx` on a slider's row: the position 0..1 on its track, None beside the track.
pub fn slider_at(w: u32, h: u32, mx: f32) -> Option<f32> {
    let l = menu_layout(w, h);
    let track = l.value_w - SLIDER_NUM * l.k;
    let slack = 10.0 * l.k;
    (mx >= l.value_x - slack && mx <= l.value_x + track + slack).then(|| ((mx - l.value_x) / track).clamp(0.0, 1.0))
}

/// Whether a row is a slider (it can be dragged with the mouse).
pub fn is_slider(row: Row) -> bool {
    matches!(row, Row::Fov | Row::Volume | Row::TimeOfDay | Row::HudScale | Row::SubtitleScale | Row::Rumble)
}

/// Put the selected row's slider at `f` (0..1). Does nothing on other rows.
pub fn set_slider(e: &mut Engine, f: f32) {
    let row = ROWS[e.ui.menu_sel.min(ROWS.len() - 1)];
    let before = e.settings.clone();
    let f = f.clamp(0.0, 1.0);
    match row {
        Row::Fov => e.settings.fov = (40.0 + 80.0 * f).round(),
        Row::Volume => e.settings.volume = (f * 20.0).round() / 20.0,
        // quarter hours, and never quite midnight again (the slider does not wrap)
        Row::TimeOfDay => e.settings.time_of_day = ((f * 96.0).round() / 4.0).min(23.75),
        Row::HudScale => e.settings.hud_scale = lerp5(HUD_RANGE, f),
        Row::SubtitleScale => e.settings.subtitle_scale = lerp5(SUB_RANGE, f),
        Row::Rumble => e.settings.rumble = (f * 20.0).round() / 20.0,
        _ => return,
    }
    let read = |s: &crate::settings::Settings| [s.fov, s.volume, s.time_of_day, s.hud_scale, s.subtitle_scale, s.rumble];
    if read(&e.settings) != read(&before) {
        feel_rumble(e, before.rumble);
        e.apply_settings_change(&before);
        e.ui.actions.push(UiAction::SaveSettings);
    }
}

const HUD_RANGE: (f32, f32) = (0.7, 1.5);
const SUB_RANGE: (f32, f32) = (0.8, 2.0);

/// The value at `f` (0..1) of a range, in steps of 5 %.
fn lerp5((a, b): (f32, f32), f: f32) -> f32 {
    (((a + (b - a) * f) * 20.0).round() / 20.0).clamp(a, b)
}

fn step5((a, b): (f32, f32), v: f32, step: i32) -> f32 {
    (((v * 20.0).round() + step as f32) / 20.0).clamp(a, b)
}

/// The rumble slider is felt as it moves.
fn feel_rumble(e: &mut Engine, before: f32) {
    if e.settings.rumble != before {
        crate::rumble::request(e, 0.7, 0.5, 0.2);
    }
}

/// Act on the selected row. `dir` is -1 (left), +1 (right) or 0 (Enter / click).
pub fn activate(e: &mut Engine, dir: i32) {
    let row = ROWS[e.ui.menu_sel.min(ROWS.len() - 1)];
    let step = if dir == 0 { 1 } else { dir.signum() };
    let before = e.settings.clone();
    let mut changed = true;
    match row {
        Row::Resume => {
            e.ui.close_menu(&mut e.agent);
            changed = false;
        }
        Row::SaveGame => {
            e.ui.save_status = match crate::savegame::save(e, crate::savegame::QUICKSAVE, "") {
                Ok(_) => "saved".into(),
                Err(err) => format!("failed: {err}"),
            };
            changed = false;
        }
        Row::LoadGame => {
            let r = crate::savegame::newest(e).ok_or_else(|| "no saves yet".to_string()).and_then(|slot| crate::savegame::load(e, &slot));
            match r {
                Ok(_) => e.ui.close_menu(&mut e.agent),
                Err(err) => e.ui.load_status = err,
            }
            changed = false;
        }
        Row::Preset => {
            let cur = e.settings.preset_name().and_then(|p| PRESETS.iter().position(|x| *x == p));
            let next = match cur {
                Some(i) => (i as i32 + step).rem_euclid(PRESETS.len() as i32) as usize,
                None => 2,
            };
            e.settings.apply_preset(PRESETS[next]);
        }
        Row::Resolution => {
            let next = step_resolution(e.ui.window_size, e.ui.monitor_size, step);
            if e.ui.fullscreen {
                e.ui.actions.push(UiAction::SetFullscreen(false));
            }
            e.ui.actions.push(UiAction::SetWindowSize(next.0, next.1));
        }
        Row::Fullscreen => e.ui.actions.push(UiAction::SetFullscreen(!e.ui.fullscreen)),
        Row::TimeOfDay => e.settings.time_of_day = ((e.settings.time_of_day * 2.0).round() / 2.0 + 0.5 * step as f32).rem_euclid(24.0),
        Row::Fov => e.settings.fov = (e.settings.fov + 5.0 * step as f32).clamp(40.0, 120.0),
        Row::Vsync => e.settings.vsync = !e.settings.vsync,
        Row::Hud => e.settings.hud = !e.settings.hud,
        Row::HudScale => e.settings.hud_scale = step5(HUD_RANGE, e.settings.hud_scale, step),
        Row::SubtitleScale => e.settings.subtitle_scale = step5(SUB_RANGE, e.settings.subtitle_scale, step),
        Row::Rumble => {
            e.settings.rumble = ((e.settings.rumble * 10.0).round() + step as f32).clamp(0.0, 10.0) / 10.0;
            feel_rumble(e, before.rumble);
        }
        Row::Bindings => {
            e.ui.binds = Some(crate::bindui::Binds::new(e.input_map.prompt_family()));
            changed = false;
        }
        Row::Volume => e.settings.volume = ((e.settings.volume * 10.0).round() + step as f32).rem_euclid(11.0) / 10.0,
        Row::HelpAtStart => e.ui.show_help_on_start = !e.ui.show_help_on_start,
        Row::Controls => {
            e.ui.help_open = true;
            changed = false;
        }
        Row::Quit => {
            e.quit = true;
            changed = false;
        }
    }
    e.apply_settings_change(&before);
    if changed {
        e.ui.actions.push(UiAction::SaveSettings);
    }
}

// ---------------------------------------------------------------- drawing

/// Where the pause menu is on screen. Everything is in pixels.
pub struct Layout {
    /// interface scale (1 at 1080p, smaller when the window is too small for the menu)
    pub k: f32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub row_h: f32,
    pub first_row_y: f32,
    /// left edge and width of the part of a row that shows its value
    pub value_x: f32,
    pub value_w: f32,
}

impl Layout {
    /// Top of row `i`.
    pub fn row_y(&self, i: usize) -> f32 {
        let gaps: f32 = GROUPS.iter().filter(|(at, _)| *at <= i).map(|(_, name)| if name.is_empty() { GAP_PLAIN } else { GAP_TITLED }).sum();
        self.first_row_y + self.row_h * i as f32 + gaps * self.k
    }
}

/// How long an overlay takes to fade in.
const OPEN_SECONDS: f32 = 0.18;
const GAP_TITLED: f32 = 32.0;
const GAP_PLAIN: f32 = 17.0;
const MENU_W: f32 = 620.0;
const MENU_HEAD: f32 = 92.0;
const MENU_FOOT: f32 = 64.0;
const ROW_H: f32 = 38.0;
/// Width kept for a slider's number, right of its track.
pub const SLIDER_NUM: f32 = 62.0;

pub fn menu_layout(w: u32, h: u32) -> Layout {
    let gaps: f32 = GROUPS.iter().map(|(_, name)| if name.is_empty() { GAP_PLAIN } else { GAP_TITLED }).sum();
    let full_h = MENU_HEAD + ROW_H * ROWS.len() as f32 + gaps + MENU_FOOT;
    // the menu always fits the window
    let k = uikit::ui_scale(h).min(h as f32 / (full_h + 24.0)).min(w as f32 / (MENU_W + 24.0)).max(0.05);
    let (width, height) = (MENU_W * k, full_h * k);
    let x = ((w as f32 - width) * 0.5).max(0.0).round();
    let y = ((h as f32 - height) * 0.5).max(0.0).round();
    let value_w = 230.0 * k;
    Layout { k, x, y, width, height, row_h: ROW_H * k, first_row_y: y + MENU_HEAD * k, value_x: x + width - 28.0 * k - value_w, value_w }
}

/// Which menu row is under the cursor, and whether the cursor is on the "less" half of its value
/// (a click there steps the value back).
pub fn menu_hit(w: u32, h: u32, mx: f32, my: f32) -> Option<(usize, bool)> {
    let l = menu_layout(w, h);
    if mx < l.x || mx > l.x + l.width {
        return None;
    }
    let i = (0..ROWS.len()).find(|&i| my >= l.row_y(i) && my < l.row_y(i) + l.row_h)?;
    Some((i, mx >= l.value_x && mx < l.value_x + l.value_w * 0.5))
}

// colours are 0xAABBGGRR
use crate::uikit::{self, Font, Style, theme};

fn sans(size: f32, color: u32) -> Style {
    Style::new(Font::Sans, size, color)
}

/// What a row's value looks like.
#[derive(Clone, Copy)]
enum Control {
    /// nothing, or a short status text
    Action,
    /// a choice stepped with left and right
    Choice,
    /// an on/off switch
    Switch(bool),
    /// a slider, 0..1
    Slider(f32),
}

fn control(e: &Engine, row: Row) -> Control {
    let s = &e.settings;
    match row {
        Row::Resume | Row::SaveGame | Row::LoadGame | Row::Controls | Row::Bindings | Row::Quit => Control::Action,
        Row::Preset | Row::Resolution => Control::Choice,
        Row::Fullscreen => Control::Switch(e.ui.fullscreen),
        Row::Vsync => Control::Switch(s.vsync),
        Row::Hud => Control::Switch(s.hud),
        Row::HelpAtStart => Control::Switch(e.ui.show_help_on_start),
        Row::Fov => Control::Slider((s.fov - 40.0) / 80.0),
        Row::Volume => Control::Slider(s.volume),
        Row::HudScale => Control::Slider((s.hud_scale - HUD_RANGE.0) / (HUD_RANGE.1 - HUD_RANGE.0)),
        Row::SubtitleScale => Control::Slider((s.subtitle_scale - SUB_RANGE.0) / (SUB_RANGE.1 - SUB_RANGE.0)),
        Row::Rumble => Control::Slider(s.rumble),
        Row::TimeOfDay => Control::Slider(s.time_of_day / 24.0),
    }
}

/// Rows of the controls screen: an action (or `move` / `look`) and what it does. The keys or
/// buttons are drawn for the device in use, so the screen changes when the player picks up a pad.
pub const CONTROLS: &[(&str, &str)] = &[
    ("move", "move"),
    ("look", "look around"),
    ("run", "run, sprint (fly: 6x)"),
    ("jump", "jump, swim up (fly: up)"),
    ("crouch", "dive (fly: down)"),
    ("primary", "chop the tree in front (axe)"),
    ("toggle_view", "first / third person"),
    ("aim", "aim (third person)"),
    ("shoulder_swap", "swap shoulder (third person)"),
    ("", "fly speed"),
    ("fly", "fly on/off"),
    ("noclip", "noclip on/off"),
    ("minimap", "minimap on/off"),
    ("menu", "menu and settings"),
    ("help", "this screen"),
    ("console", "console"),
    ("screenshot", "save a screenshot"),
    ("hud", "stats HUD on/off"),
    ("quicksave", "quicksave"),
    ("quickload", "quickload"),
    ("fullscreen", "fullscreen on/off"),
];

/// The controls rows for this device: each with its button pictures (none: plain text in `.1`).
fn control_rows(map: &crate::input::InputMap, fam: crate::prompts::Family) -> Vec<(Vec<crate::prompts::Badge>, String, &'static str)> {
    let mut out = vec![];
    for (a, d) in CONTROLS {
        if a.is_empty() {
            // the mouse wheel is not an action
            if !fam.is_pad() {
                out.push((vec![], "Wheel".to_string(), *d));
            }
            continue;
        }
        let b = crate::prompts::badges_of(map, a, fam, 2);
        if !b.is_empty() {
            out.push((b, String::new(), *d));
        }
    }
    out
}

pub const COMMANDS: &[(&str, &str)] = &[
    ("help", "list every command"),
    ("tp <x> <z>", "teleport"),
    ("up 200", "rise 200 m and fly"),
    ("time 18.5", "set the time of day"),
    ("timescale 600", "run the day cycle"),
    ("preset ultra", "quality level"),
    ("set fov 90", "change any setting"),
    ("spawn cube", "place an object"),
    ("flatten 30", "flatten ground here"),
    ("seed 42", "make a new world"),
    ("save my.json", "save the scene"),
    ("load my.json", "load a scene"),
    ("respawn", "back to the start"),
    ("quit", "exit"),
];

/// The dimmed, darkened world behind an overlay.
pub fn scrim(g: &mut Vec<Glyph>, w: u32, h: u32) {
    uikit::gradient(g, 0.0, 0.0, w as f32, h as f32, 0.0, theme::alpha(theme::SCRIM, 0x80), theme::alpha(theme::SCRIM, 0xc8));
}

/// The header every overlay shares: a title, with the engine's name small on the right.
pub fn header(g: &mut Vec<Glyph>, x: f32, y: f32, width: f32, k: f32, title: &str) {
    let pad = 28.0 * k;
    uikit::rect(g, x + pad, y + 30.0 * k, 5.0 * k, 34.0 * k, 2.5 * k, theme::ACCENT);
    uikit::text_mid(g, x + pad + 18.0 * k, y + 47.0 * k, title, sans(34.0 * k, theme::TEXT).bold(0.4));
    uikit::text_right(g, x + width - pad, y + 47.0 * k, "AUTBOT ENGINE", sans(13.0 * k, theme::TEXT_FAINT).bold(0.5));
    uikit::rect(g, x + pad, y + 78.0 * k, width - pad * 2.0, k.max(1.0), 0.0, theme::HAIRLINE);
}

fn draw_help(map: &crate::input::InputMap, menu_open: bool, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let fam = map.prompt_family();
    let rows_k = control_rows(map, fam);
    let n = rows_k.len().max(COMMANDS.len()) as f32;
    const W: f32 = 1180.0;
    const ROW: f32 = 34.0;
    let full_h = 92.0 + 44.0 + ROW * n + 92.0;
    let k = uikit::ui_scale(h).min(h as f32 / (full_h + 24.0)).min(w as f32 / (W + 24.0)).max(0.05);
    let (width, height) = (W * k, full_h * k);
    let x = ((w as f32 - width) * 0.5).max(0.0).round();
    let y = ((h as f32 - height) * 0.5).max(0.0).round();
    let pad = 28.0 * k;
    scrim(g, w, h);
    uikit::card(g, x, y, width, height, 18.0 * k, k);
    header(g, x, y, width, k, "Controls");
    let top = y + 92.0 * k;
    let row_h = ROW * k;
    let title = match fam {
        crate::prompts::Family::Keyboard => "KEYBOARD AND MOUSE",
        crate::prompts::Family::Xbox => "GAMEPAD",
        crate::prompts::Family::PlayStation => "GAMEPAD (PLAYSTATION)",
        crate::prompts::Family::Nintendo => "GAMEPAD (NINTENDO)",
    };
    let head = sans(13.0 * k, theme::ACCENT).bold(0.6);
    uikit::text_mid(g, x + pad, top + 14.0 * k, title, head);
    let bh = (26.0 * k).round();
    let key_w = 150.0 * k;
    let body = sans(17.0 * k, theme::TEXT_DIM);
    for (i, (badges, text, d)) in rows_k.iter().enumerate() {
        let ry = top + 44.0 * k + row_h * i as f32;
        let mid = ry + row_h * 0.5;
        if i % 2 == 0 {
            uikit::rect(g, x + pad - 10.0 * k, ry, 560.0 * k, row_h, 8.0 * k, theme::alpha(theme::RAISED, 0x05));
        }
        let mut bx = x + pad;
        if badges.is_empty() {
            uikit::text_mid(g, bx, mid, text, sans(17.0 * k, theme::TEXT).bold(0.4));
        }
        for (j, b) in badges.iter().enumerate() {
            if j > 0 {
                // a second binding only if it fits before the description
                if bx + 6.0 * k + b.width(bh) > x + pad + key_w - 8.0 * k {
                    break;
                }
                bx += 6.0 * k;
            }
            bx += b.draw(bx, (mid - bh * 0.5).round(), bh, g);
        }
        uikit::text_mid(g, x + pad + key_w, mid, d, body);
    }
    // console commands, in the right-hand column
    let cx = x + width * 0.5 + 20.0 * k;
    uikit::rect(g, cx - 24.0 * k, top + 6.0 * k, k.max(1.0), ROW * n * k + 30.0 * k, 0.0, theme::HAIRLINE);
    let cw = uikit::text_mid(g, cx, top + 14.0 * k, "CONSOLE COMMANDS", head);
    let hint = crate::prompts::parse("open with {console}", map, crate::prompts::Family::Keyboard);
    crate::prompts::draw(&hint, cx + cw + 14.0 * k, top, 28.0 * k, 10.0 * k, theme::TEXT_FAINT, false, None, g);
    let cmd_w = 190.0 * k;
    for (i, (c, d)) in COMMANDS.iter().enumerate() {
        let ry = top + 44.0 * k + row_h * i as f32;
        let mid = ry + row_h * 0.5;
        let tw = uikit::width(c, Font::Mono, 15.0 * k);
        uikit::rect(g, cx, mid - 12.0 * k, tw + 16.0 * k, 24.0 * k, 6.0 * k, theme::RAISED);
        uikit::text_mid(g, cx + 8.0 * k, mid, c, Style::new(Font::Mono, 15.0 * k, theme::TEXT));
        uikit::text_mid(g, cx + cmd_w, mid, d, body);
    }
    let foot = y + height - 64.0 * k;
    uikit::rect(g, x + pad, foot, width - pad * 2.0, k.max(1.0), 0.0, theme::HAIRLINE);
    let close = match (menu_open, fam.is_pad()) {
        (true, false) => "{key:escape} back to the menu",
        (true, true) => "{pad:east} back to the menu",
        (false, false) => "Press any key or click to play.   {help} shows this again",
        (false, true) => "Press any button to play",
    };
    let segs = crate::prompts::parse(close, map, fam);
    crate::prompts::draw(&segs, x + pad, foot + 12.0 * k, 40.0 * k, 13.0 * k, theme::TEXT, false, None, g);
    uikit::text_right(g, x + width - pad, foot + 32.0 * k, "Agents: MCP (autbot mcp) or HTTP JSON-RPC. See AGENTS.md.", sans(14.0 * k, theme::TEXT_FAINT));
}

fn draw_menu(e: &Engine, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let rows: Vec<MenuRow> = ROWS.iter().map(|r| { let (label, value) = row_text(e, *r); (*r, label, value, control(e, *r)) }).collect();
    draw_menu_rows(&rows, e.ui.menu_sel, &e.input_map, w, h, g);
}

type MenuRow = (Row, &'static str, String, Control);

fn draw_menu_rows(rows: &[MenuRow], menu_sel: usize, input_map: &crate::input::InputMap, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let l = menu_layout(w, h);
    let k = l.k;
    let pad = 28.0 * k;
    scrim(g, w, h);
    uikit::card(g, l.x, l.y, l.width, l.height, 18.0 * k, k);
    header(g, l.x, l.y, l.width, k, "Paused");
    for (at, name) in GROUPS {
        let gy = l.row_y(*at);
        if name.is_empty() {
            uikit::rect(g, l.x + pad, gy - GAP_PLAIN * k * 0.5, l.width - pad * 2.0, k.max(1.0), 0.0, theme::HAIRLINE);
        } else {
            uikit::text_mid(g, l.x + pad, gy - 13.0 * k, name, sans(12.0 * k, theme::TEXT_FAINT).bold(0.6));
        }
    }
    for (i, (row, label, value, ctl)) in rows.iter().enumerate() {
        let y = l.row_y(i);
        let mid = y + l.row_h * 0.5;
        let sel = i == menu_sel;
        if sel {
            let (rx, rw) = (l.x + pad - 14.0 * k, l.width - pad * 2.0 + 28.0 * k);
            uikit::rect(g, rx, y + k, rw, l.row_h - 2.0 * k, 9.0 * k, theme::SELECT);
            uikit::ring(g, rx, y + k, rw, l.row_h - 2.0 * k, 9.0 * k, k.max(1.0), theme::alpha(theme::ACCENT, 0x70));
        }
        let col = match (sel, *row == Row::Quit) {
            (true, _) => theme::TEXT,
            (false, true) => theme::BAD,
            (false, false) => theme::TEXT_DIM,
        };
        uikit::text_mid(g, l.x + pad, mid, label, sans(18.0 * k, col).bold(if sel { 0.45 } else { 0.0 }));
        let right = l.x + l.width - pad;
        let vcol = if sel { theme::TEXT } else { theme::TEXT_DIM };
        let vstyle = sans(16.0 * k, vcol);
        match *ctl {
            Control::Action => {
                if matches!(row, Row::Controls | Row::Bindings) {
                    uikit::icon(g, right - 16.0 * k, mid - 8.0 * k, 16.0 * k, 16.0 * k, uikit::IC_CHEVRON_RIGHT, 0, vcol);
                } else if !value.is_empty() {
                    let ok = value == "saved";
                    let c = if ok { theme::ACCENT } else if value.starts_with("failed") || value.starts_with("no ") { theme::WARN } else { theme::TEXT_FAINT };
                    let v = uikit::fit(value, Font::Sans, 15.0 * k, l.width * 0.55);
                    let tw = uikit::text_right(g, right, mid, &v, sans(15.0 * k, c));
                    if ok {
                        uikit::icon(g, right - tw - 22.0 * k, mid - 8.0 * k, 16.0 * k, 16.0 * k, uikit::IC_CHECK, 0, c);
                    }
                }
            }
            Control::Choice => {
                let a = 14.0 * k;
                let ac = if sel { theme::ACCENT } else { theme::TEXT_FAINT };
                uikit::icon(g, l.value_x, mid - a * 0.5, a, a, uikit::IC_CHEVRON_LEFT, 0, ac);
                uikit::icon(g, right - a, mid - a * 0.5, a, a, uikit::IC_CHEVRON_RIGHT, 0, ac);
                let v = uikit::fit(value, Font::Sans, 16.0 * k, l.value_w - a * 2.0 - 12.0 * k);
                uikit::text_centre(g, l.value_x + l.value_w * 0.5, mid, &v, vstyle.bold(if sel { 0.4 } else { 0.0 }));
            }
            Control::Switch(on) => {
                let (sw, sh) = (46.0 * k, 24.0 * k);
                let sx = right - sw;
                uikit::rect(g, sx, mid - sh * 0.5, sw, sh, sh * 0.5, if on { theme::ACCENT_DEEP } else { theme::TRACK });
                let kd = sh - 6.0 * k;
                let kx = if on { sx + sw - kd - 3.0 * k } else { sx + 3.0 * k };
                uikit::shadow(g, kx, mid - kd * 0.5, kd, kd, kd * 0.5, 3.0 * k, 1.0 * k, theme::SHADOW_SOFT);
                uikit::rect(g, kx, mid - kd * 0.5, kd, kd, kd * 0.5, if on { theme::TEXT } else { theme::TEXT_DIM });
                uikit::text_right(g, sx - 12.0 * k, mid, if on { "On" } else { "Off" }, vstyle);
            }
            Control::Slider(f) => {
                let f = f.clamp(0.0, 1.0);
                let num_w = SLIDER_NUM * k;
                let (tx, tw, th) = (l.value_x, l.value_w - num_w, 6.0 * k);
                uikit::rect(g, tx, mid - th * 0.5, tw, th, th * 0.5, theme::TRACK);
                uikit::gradient(g, tx, mid - th * 0.5, (tw * f).max(th), th, th * 0.5, theme::ACCENT, theme::ACCENT_DEEP);
                let kd = 16.0 * k;
                let kx = tx + (tw - kd) * f;
                uikit::shadow(g, kx, mid - kd * 0.5, kd, kd, kd * 0.5, 4.0 * k, 1.5 * k, theme::SHADOW_SOFT);
                uikit::rect(g, kx, mid - kd * 0.5, kd, kd, kd * 0.5, theme::TEXT);
                uikit::text_right(g, right, mid, value, vstyle);
            }
        }
    }
    let foot = l.y + l.height - MENU_FOOT * k;
    uikit::rect(g, l.x + pad, foot + 8.0 * k, l.width - pad * 2.0, k.max(1.0), 0.0, theme::HAIRLINE);
    let fam = input_map.prompt_family();
    // (the pad drives the menu with fixed buttons: main.rs, poll_gamepads)
    let hint = if fam.is_pad() { "{pad:up}{pad:down} select   {pad:left}{pad:right} change   {pad:south} choose   {pad:east} back" } else { "{key:up}{key:down} select   {key:left}{key:right} change   {key:enter} choose   {key:escape} resume" };
    let segs = crate::prompts::parse(hint, input_map, fam);
    crate::prompts::draw(&segs, l.x + pad, foot + 16.0 * k, 36.0 * k, 11.0 * k, theme::TEXT_DIM, false, None, g);
}

/// Append the overlays that are open to the HUD glyph list.
pub fn draw(e: &Engine, w: u32, h: u32, g: &mut Vec<Glyph>) {
    if !e.ui.captures_input() {
        return;
    }
    let first = g.len();
    if e.ui.help_open {
        draw_help(&e.input_map, e.ui.menu_open, w, h, g);
    } else if let Some(b) = &e.ui.binds {
        scrim(g, w, h);
        crate::bindui::draw(b, &e.input_map, w, h, g);
    } else if e.ui.menu_open {
        draw_menu(e, w, h, g);
    }
    // the menu fades in and rises a few pixels as it opens
    if let Some(t) = e.ui.opened.map(|t| t.elapsed().as_secs_f32() / OPEN_SECONDS).filter(|t| *t < 1.0) {
        let a = uikit::ease(t);
        // (the first glyph is the full-screen scrim, which only fades)
        let (scrim, card) = g[first..].split_at_mut(1);
        uikit::fade(scrim, a, 0.0, 0.0);
        uikit::fade(card, a, 0.0, (1.0 - a) * 14.0 * uikit::ui_scale(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_open_close_pauses_and_restores() {
        let mut ui = Ui::default();
        let mut agent = AgentState::default();
        ui.open_menu(&mut agent);
        assert!(ui.menu_open && agent.paused && ui.captures_input());
        ui.close_menu(&mut agent);
        assert!(!ui.menu_open && !agent.paused);
        // already paused by an agent: closing the menu must not resume
        agent.paused = true;
        ui.open_menu(&mut agent);
        ui.close_menu(&mut agent);
        assert!(agent.paused);
        // closing twice is harmless
        ui.close_menu(&mut agent);
        assert!(agent.paused);
    }

    #[test]
    fn slider_track_maps_to_zero_one() {
        let (w, h) = (1920, 1080);
        let l = menu_layout(w, h);
        let track = l.value_w - SLIDER_NUM * l.k;
        assert_eq!(slider_at(w, h, l.value_x), Some(0.0));
        assert_eq!(slider_at(w, h, l.value_x + track), Some(1.0));
        assert!((slider_at(w, h, l.value_x + track * 0.25).unwrap() - 0.25).abs() < 1e-4);
        assert_eq!(slider_at(w, h, l.x + 5.0), None, "the label is not the slider");
        assert_eq!(slider_at(w, h, l.x + l.width - 5.0), None, "nor is the number");
        assert!(is_slider(Row::Fov) && is_slider(Row::Volume) && !is_slider(Row::Vsync));
    }

    #[test]
    fn selection_wraps() {
        let mut ui = Ui::default();
        ui.move_sel(-1);
        assert_eq!(ui.menu_sel, ROWS.len() - 1);
        ui.move_sel(1);
        assert_eq!(ui.menu_sel, 0);
    }

    #[test]
    fn resolution_steps_through_what_fits() {
        let mon = (2560, 1440);
        assert_eq!(step_resolution((1920, 1080), mon, 1), (2560, 1440));
        assert_eq!(step_resolution((2560, 1440), mon, 1), (1280, 720), "wraps; 4K does not fit this monitor");
        assert_eq!(step_resolution((1280, 720), mon, -1), (2560, 1440));
        assert_eq!(step_resolution((1700, 950), mon, 1), (1600, 900), "an odd size snaps to the nearest entry first");
        assert_eq!(step_resolution((800, 600), (640, 480), 1), (800, 600), "nothing fits: unchanged");
        assert_eq!(step_resolution((1920, 1080), (0, 0), 1), (2560, 1440), "unknown monitor: allow all");
    }

    #[test]
    fn hit_test_matches_layout() {
        for (w, h) in [(1280u32, 720u32), (2560, 1440), (640, 480), (320, 200)] {
            let l = menu_layout(w, h);
            assert!(l.x >= 0.0 && l.y >= 0.0 && l.width <= w as f32);
            assert!(l.height <= h as f32, "{w}x{h}: the menu fits the window");
            for i in 0..ROWS.len() {
                let y = l.row_y(i) + l.row_h * 0.5;
                assert_eq!(menu_hit(w, h, l.x + 2.0, y), Some((i, false)), "{w}x{h} row {i}");
                assert_eq!(menu_hit(w, h, l.value_x + l.value_w * 0.25, y), Some((i, true)), "the left half of a value steps back");
                assert_eq!(menu_hit(w, h, l.value_x + l.value_w * 0.75, y), Some((i, false)));
            }
            assert_eq!(menu_hit(w, h, l.x + 2.0, l.first_row_y - 1.0), None);
            assert_eq!(menu_hit(w, h, l.x + 2.0, l.row_y(ROWS.len() - 1) + l.row_h + 1.0), None);
            assert_eq!(menu_hit(w, h, l.x - 5.0, l.first_row_y + 1.0), None);
            // the gap above a section heading belongs to no row
            assert_eq!(menu_hit(w, h, l.x + 2.0, l.row_y(GROUPS[0].0) - 1.0), None);
        }
    }

    /// Renders the controls screen and some game UI prompts in every style with the real HUD shader:
    /// VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json AUTBOT_PROMPT_PREVIEW=<folder> cargo test preview_prompts -- --ignored
    #[test]
    #[ignore]
    fn preview_prompts() {
        use crate::prompts::Family;
        let dir = std::path::PathBuf::from(std::env::var("AUTBOT_PROMPT_PREVIEW").unwrap_or("target/prompt-preview".into()));
        std::fs::create_dir_all(&dir).unwrap();
        let (w, h) = (1920u32, 1080u32);
        let bg = std::env::var("AUTBOT_PROMPT_BG").ok().and_then(|p| image::open(p).ok()).map(|i| image::imageops::resize(&i.into_rgba8(), w, h, image::imageops::FilterType::Triangle))
            .unwrap_or_else(|| image::RgbaImage::from_fn(w, h, |_, y| image::Rgba([60, 90 + (y / 30) as u8, 110, 255])));
        let mut sheet = vec![];
        for f in [Family::Keyboard, Family::Xbox, Family::PlayStation, Family::Nintendo] {
            let mut map = crate::input::InputMap::new(crate::input::InputConfig { prompts: f.name().into(), ..Default::default() });
            map.define("interact", &["key:e".into(), "pad:west".into()], "").unwrap();
            // the controls screen
            let mut g = vec![];
            draw_help(&map, false, w, h, &mut g);
            let img = crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]);
            img.save(dir.join(format!("controls_{}.png", f.name()))).unwrap();
            // the pause menu, with example values
            let rows: Vec<MenuRow> = ROWS
                .iter()
                .map(|r| {
                    let (label, value, c) = match r {
                        Row::Resume => ("Resume", "", Control::Action),
                        Row::SaveGame => ("Quicksave", "saved", Control::Action),
                        Row::LoadGame => ("Load last save", "quicksave", Control::Action),
                        Row::Preset => ("Quality", "ultra", Control::Choice),
                        Row::Resolution => ("Resolution", "2560x1440 (fullscreen)", Control::Choice),
                        Row::Fullscreen => ("Fullscreen", "on", Control::Switch(true)),
                        Row::Vsync => ("VSync", "off", Control::Switch(false)),
                        Row::Fov => ("Field of view", "75", Control::Slider(0.44)),
                        Row::TimeOfDay => ("Time of day", "16:30", Control::Slider(0.69)),
                        Row::Volume => ("Volume", "80%", Control::Slider(0.8)),
                        Row::HudScale => ("HUD size", "100%", Control::Slider(0.375)),
                        Row::SubtitleScale => ("Subtitle size", "120%", Control::Slider(0.33)),
                        Row::Bindings => ("Key bindings", "", Control::Action),
                        Row::Rumble => ("Controller rumble", "100%", Control::Slider(1.0)),
                        Row::Hud => ("Stats HUD", "on", Control::Switch(true)),
                        Row::HelpAtStart => ("Show controls at startup", "off", Control::Switch(false)),
                        Row::Controls => ("Controls and commands", "", Control::Action),
                        Row::Quit => ("Quit", "", Control::Action),
                    };
                    (*r, label, value.to_string(), c)
                })
                .collect();
            let mut g = vec![];
            draw_menu_rows(&rows, 7, &map, w, h, &mut g);
            crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]).save(dir.join(format!("menu_{}.png", f.name()))).unwrap();
            // game UI with prompts
            let mut ui = crate::game_ui::GameUi::default();
            ui.show("door", &serde_json::json!({"anchor": "bottom", "offset": [0, -200], "text": "{interact} Open the door", "background": "#000000a0", "scale": 1.2})).unwrap();
            ui.show("help", &serde_json::json!({"anchor": "top_left", "offset": [30, 30], "background": "#000000a0",
                "text": "{move} walk   {look} look   {jump} jump\n{run} run   {primary} chop   {crouch} dive\n{fly} fly   {minimap} map   {menu} menu"})).unwrap();
            ui.show("hp", &serde_json::json!({"kind": "bar", "anchor": "bottom_left", "offset": [30, -30], "size": [360, 30], "value": 70, "max": 100, "text": "Health", "color": "#c03030"})).unwrap();
            let mut g = vec![];
            ui.glyphs(w, h, &map, &mut g);
            let img = crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]);
            img.save(dir.join(format!("game_ui_{}.png", f.name()))).unwrap();
            sheet.push(img);
        }
        // the four game UI shots in one 2x2 sheet
        let mut all = image::RgbaImage::new(w, h);
        for (i, img) in sheet.iter().enumerate() {
            let small = image::imageops::resize(img, w / 2, h / 2, image::imageops::FilterType::Triangle);
            image::imageops::replace(&mut all, &small, (i as i64 % 2) * (w as i64 / 2), (i as i64 / 2) * (h as i64 / 2));
        }
        all.save(dir.join("game_ui_all.png")).unwrap();
        println!("previews in {}", dir.display());
    }

    #[test]
    fn help_text_is_ascii_and_fits_the_columns() {
        for (_, d) in CONTROLS {
            assert!(d.is_ascii() && d.len() <= 29, "{d} is too long for its column");
        }
        for (k, d) in COMMANDS {
            assert!(k.is_ascii() && d.is_ascii(), "the HUD font only has ASCII: {k} / {d}");
            assert!(k.len() <= 13 && d.len() <= 23, "{k} / {d} is too long for its column");
        }
    }
}
