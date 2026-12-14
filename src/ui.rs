//! In-game overlays drawn with the HUD text renderer: the controls/help screen
//! (shown at startup, F1 or H) and the pause/settings menu (Esc).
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
    Hud,
    Volume,
    HelpAtStart,
    Controls,
    Quit,
}

pub const ROWS: &[Row] = &[Row::Resume, Row::SaveGame, Row::LoadGame, Row::Preset, Row::Resolution, Row::Fullscreen, Row::TimeOfDay, Row::Fov, Row::Vsync, Row::Hud, Row::Volume, Row::HelpAtStart, Row::Controls, Row::Quit];

const RESOLUTIONS: &[(u32, u32)] = &[(1280, 720), (1600, 900), (1920, 1080), (2560, 1440), (3440, 1440), (3840, 2160)];

impl Ui {
    pub fn open_menu(&mut self, agent: &mut AgentState) {
        if self.menu_open {
            return;
        }
        self.menu_open = true;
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
        Row::SaveGame => ("Quicksave (F5)", e.ui.save_status.clone()),
        Row::LoadGame => ("Load last save", if e.ui.load_status.is_empty() { e.saves.last_slot.clone().unwrap_or_default() } else { e.ui.load_status.clone() }),
        Row::Preset => ("Quality", s.preset_name().unwrap_or("custom").to_string()),
        Row::Resolution => ("Resolution", if e.ui.fullscreen { format!("{}x{} (fullscreen)", e.ui.window_size.0, e.ui.window_size.1) } else { format!("{}x{}", e.ui.window_size.0, e.ui.window_size.1) }),
        Row::Fullscreen => ("Fullscreen", on_off(e.ui.fullscreen).to_string()),
        Row::TimeOfDay => ("Time of day", format!("{:02}:{:02}", s.time_of_day as u32 % 24, (s.time_of_day.fract() * 60.0) as u32)),
        Row::Fov => ("Field of view", format!("{:.0}", s.fov)),
        Row::Vsync => ("VSync", on_off(s.vsync).to_string()),
        Row::Hud => ("Stats HUD", on_off(s.hud).to_string()),
        Row::Volume => ("Volume", format!("{:.0}%", s.volume * 100.0)),
        Row::HelpAtStart => ("Show controls at startup", on_off(e.ui.show_help_on_start).to_string()),
        Row::Controls => ("Controls and commands...", String::new()),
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

pub struct Layout {
    pub cw: f32,
    pub lh: f32,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub row_h: f32,
    pub first_row_y: f32,
}

pub fn text_scale(h: u32) -> f32 {
    if h >= 1300 {
        3.0
    } else if h >= 620 {
        2.0
    } else {
        1.0
    }
}

pub fn menu_layout(w: u32, h: u32) -> Layout {
    let scale = text_scale(h);
    let cw = 8.0 * scale;
    let lh = 10.0 * scale;
    let width = (cw * 50.0).min(w as f32 - 8.0);
    let row_h = lh * 1.5;
    let height = lh * 3.5 + row_h * ROWS.len() as f32 + lh * 2.5;
    let x = ((w as f32 - width) * 0.5).max(0.0);
    let y = ((h as f32 - height) * 0.5).max(0.0);
    Layout { cw, lh, x, y, width, row_h, first_row_y: y + lh * 3.5 }
}

/// Which menu row is under the cursor, and whether it is on the left half of the value area.
pub fn menu_hit(w: u32, h: u32, mx: f32, my: f32) -> Option<(usize, bool)> {
    let l = menu_layout(w, h);
    if mx < l.x || mx > l.x + l.width || my < l.first_row_y {
        return None;
    }
    let i = ((my - l.first_row_y) / l.row_h) as usize;
    (i < ROWS.len()).then_some((i, mx < l.x + l.width * 0.75))
}

struct Canvas<'a> {
    g: &'a mut Vec<Glyph>,
    cw: f32,
}

impl Canvas<'_> {
    fn text(&mut self, x: f32, y: f32, s: &str, color: u32) {
        for (i, ch) in s.chars().enumerate() {
            let c = ch as u32;
            if c == 32 || c >= 128 {
                continue;
            }
            self.g.push(Glyph { pos: [x + i as f32 * self.cw, y], size: [self.cw, self.cw], ch: c, color, _pad: [0; 2] });
        }
    }
    fn panel(&mut self, x: f32, y: f32, w: f32, h: f32, color: u32) {
        self.g.push(Glyph { pos: [x, y], size: [w, h], ch: 0, color, _pad: [0; 2] });
    }
}

// colours are 0xAABBGGRR
const WHITE: u32 = 0xffff_ffff;
const DIM: u32 = 0xffc8_d2d2;
const YELLOW: u32 = 0xff60_e0ff;
const GREEN: u32 = 0xff90_f0a0;

/// Rows of the controls screen: an action (or `move` / `look`) and what it does. The keys or
/// buttons are drawn for the device in use, so the screen changes when the player picks up a pad.
pub const CONTROLS: &[(&str, &str)] = &[
    ("move", "move"),
    ("look", "look around"),
    ("run", "run (fly: 6x speed)"),
    ("jump", "jump, swim up (fly: up)"),
    ("crouch", "dive (fly: down)"),
    ("primary", "chop the tree in front (axe)"),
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

fn draw_help(map: &crate::input::InputMap, menu_open: bool, w: u32, h: u32, c: &mut Canvas) {
    let fam = map.prompt_family();
    let scale = text_scale(h);
    let lh = 10.0 * scale;
    let cw = c.cw;
    let rows_k = control_rows(map, fam);
    // rows with button pictures are taller than text rows
    let bh = crate::prompts::badge_height(cw);
    let row_h = (bh + cw * 0.25).max(lh);
    let cols = 80.0f32.min((w as f32 / cw).floor() - 2.0).max(40.0);
    let two_col = cols >= 77.0;
    let keys_h = rows_k.len() as f32 * row_h + lh * 1.4;
    let cmds_h = COMMANDS.len() as f32 * lh + lh * 1.4;
    let body = if two_col { keys_h.max(cmds_h) } else { keys_h + cmds_h + lh };
    let width = cols * cw;
    let height = body + lh * 8.5;
    let x = ((w as f32 - width) * 0.5).max(0.0);
    let y = ((h as f32 - height) * 0.5).max(0.0);
    c.panel(0.0, 0.0, w as f32, h as f32, 0x9000_0000);
    c.panel(x, y, width, height, 0xf018_1410);
    c.panel(x, y, width, lh * 2.2, 0xff30_2820);
    c.text(x + cw * 2.0, y + lh * 0.7, "AUTBOT ENGINE - CONTROLS", YELLOW);
    let top = y + lh * 3.4;
    let key_w = 11.0 * cw;
    let title = match fam {
        crate::prompts::Family::Keyboard => "KEYBOARD AND MOUSE",
        crate::prompts::Family::Xbox => "GAMEPAD",
        crate::prompts::Family::PlayStation => "GAMEPAD (PLAYSTATION)",
        crate::prompts::Family::Nintendo => "GAMEPAD (NINTENDO)",
    };
    c.text(x + cw * 2.0, top, title, GREEN);
    for (i, (badges, text, d)) in rows_k.iter().enumerate() {
        let ry = top + lh * 1.4 + row_h * i as f32;
        let mut bx = x + cw * 2.0;
        if badges.is_empty() {
            c.text(bx, ry + (row_h - cw) * 0.5, text, WHITE);
        }
        for (j, b) in badges.iter().enumerate() {
            if j > 0 {
                // a second binding only if it fits before the description
                if bx + cw * 0.4 + b.width(bh) > x + cw * 2.0 + key_w - cw * 0.5 {
                    break;
                }
                bx += cw * 0.4;
            }
            bx += b.draw(bx, ry + (row_h - bh) * 0.5, bh, c.g);
        }
        c.text(x + cw * 2.0 + key_w, ry + (row_h - cw) * 0.5, d, DIM);
    }
    let (cx, cy) = if two_col { (x + cw * 43.0, top) } else { (x + cw * 2.0, top + keys_h + lh) };
    c.text(cx, cy, "CONSOLE COMMANDS (` or T first)", GREEN);
    let cmd_w = 14.0 * cw;
    for (i, (k, d)) in COMMANDS.iter().enumerate() {
        let yy = cy + lh * (i as f32 + 1.4);
        c.text(cx, yy, k, WHITE);
        c.text(cx + cmd_w, yy, d, DIM);
    }
    let foot = y + height - lh * 3.3;
    let agent = "Agents: use MCP (autbot mcp) or HTTP JSON-RPC. See AGENTS.md.";
    c.text(x + cw * 2.0, foot, &agent.chars().take(cols as usize - 4).collect::<String>(), DIM);
    let close = match (menu_open, fam.is_pad()) {
        (true, false) => "Press Esc, Enter or click to go back to the menu",
        (true, true) => "Press any button to go back to the menu",
        (false, false) => "Press any key or click to play.  F1 or H shows this again.",
        (false, true) => "Press any button to play.",
    };
    c.text(x + cw * 2.0, foot + lh * 1.5, close, YELLOW);
}

fn draw_menu(e: &Engine, w: u32, h: u32, c: &mut Canvas) {
    let l = menu_layout(w, h);
    let height = l.first_row_y - l.y + l.row_h * ROWS.len() as f32 + l.lh * 2.5;
    c.panel(0.0, 0.0, w as f32, h as f32, 0x8000_0000);
    c.panel(l.x, l.y, l.width, height, 0xf018_1410);
    c.panel(l.x, l.y, l.width, l.lh * 2.2, 0xff30_2820);
    c.text(l.x + l.cw * 2.0, l.y + l.lh * 0.7, "PAUSED", YELLOW);
    for (i, row) in ROWS.iter().enumerate() {
        let y = l.first_row_y + l.row_h * i as f32;
        let sel = i == e.ui.menu_sel;
        if sel {
            c.panel(l.x + l.cw, y - l.lh * 0.2, l.width - l.cw * 2.0, l.row_h - l.lh * 0.1, 0xff50_4030);
        }
        let (label, value) = row_text(e, *row);
        let col = if sel { WHITE } else { DIM };
        c.text(l.x + l.cw * 2.0, y + l.lh * 0.1, if sel { ">" } else { " " }, YELLOW);
        c.text(l.x + l.cw * 4.0, y + l.lh * 0.1, label, col);
        if !value.is_empty() {
            let shown = format!("< {value} >");
            let vx = l.x + l.width - l.cw * (shown.len() as f32 + 2.0);
            c.text(vx, y + l.lh * 0.1, &shown, if sel { YELLOW } else { DIM });
        }
    }
    let foot = l.first_row_y + l.row_h * ROWS.len() as f32 + l.lh * 0.6;
    let fam = e.input_map.prompt_family();
    if fam.is_pad() {
        // the pad drives the menu with fixed buttons (main.rs, poll_gamepads)
        let segs = crate::prompts::parse("{pad:up} {pad:down} select {pad:left} {pad:right} change {pad:south} choose {pad:east} back", &e.input_map, fam);
        crate::prompts::draw(&segs, l.x + l.cw * 2.0, foot - l.lh * 0.4, l.lh * 1.8, l.cw, DIM, false, None, c.g);
    } else {
        c.text(l.x + l.cw * 2.0, foot, "Arrows select/change  Enter choose  Esc resume", DIM);
    }
}

/// Append the overlays that are open to the HUD glyph list.
pub fn draw(e: &Engine, w: u32, h: u32, g: &mut Vec<Glyph>) {
    if !e.ui.captures_input() {
        return;
    }
    let cw = 8.0 * text_scale(h);
    let mut c = Canvas { g, cw };
    if e.ui.menu_open {
        draw_menu(e, w, h, &mut c);
    }
    if e.ui.help_open {
        draw_help(&e.input_map, e.ui.menu_open, w, h, &mut c);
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
            for i in 0..ROWS.len() {
                let y = l.first_row_y + l.row_h * (i as f32 + 0.5);
                assert_eq!(menu_hit(w, h, l.x + 10.0, y), Some((i, true)), "{w}x{h} row {i}");
                assert_eq!(menu_hit(w, h, l.x + l.width - 10.0, y), Some((i, false)));
            }
            assert_eq!(menu_hit(w, h, l.x + 10.0, l.first_row_y - 1.0), None);
            assert_eq!(menu_hit(w, h, l.x + 10.0, l.first_row_y + l.row_h * ROWS.len() as f32 + 1.0), None);
            assert_eq!(menu_hit(w, h, l.x - 5.0, l.first_row_y + 1.0), None);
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
            let mut c = Canvas { g: &mut g, cw: 8.0 * text_scale(h) };
            draw_help(&map, false, w, h, &mut c);
            let img = crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]);
            img.save(dir.join(format!("controls_{}.png", f.name()))).unwrap();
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
