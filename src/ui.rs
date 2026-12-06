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

pub const CONTROLS: &[(&str, &str)] = &[
    ("W A S D", "move"),
    ("Mouse", "look around"),
    ("Shift", "run (fly: 6x speed)"),
    ("Space", "jump, swim up (fly: up)"),
    ("Ctrl or C", "dive (fly: down)"),
    ("Left click", "chop the tree in front (axe)"),
    ("Mouse wheel", "fly speed"),
    ("F", "fly on/off"),
    ("N", "noclip on/off"),
    ("Esc", "menu and settings"),
    ("F1 or H", "this screen"),
    ("` or T", "console"),
    ("F2", "save a screenshot"),
    ("F3", "stats HUD on/off"),
    ("F5 / F9", "quicksave / quickload"),
    ("F11", "fullscreen on/off"),
    ("Gamepad", "sticks, A jump, RT axe, Start menu"),
];

pub const COMMANDS: &[(&str, &str)] = &[
    ("help", "list every command"),
    ("tp <x> <z>", "teleport"),
    ("up 200", "rise 200 m and fly"),
    ("time 18.5", "set the time of day"),
    ("timescale 600", "run the day cycle"),
    ("preset ultra", "quality level"),
    ("set fov 90", "change any setting"),
    ("spawn cube", "place an object"),
    ("flatten 30", "flatten the ground here"),
    ("seed 42", "make a new world"),
    ("save my.json", "save the scene"),
    ("load my.json", "load a scene"),
    ("respawn", "back to the start"),
    ("quit", "exit"),
];

fn draw_help(e: &Engine, w: u32, h: u32, c: &mut Canvas) {
    let scale = text_scale(h);
    let lh = 10.0 * scale;
    let cw = c.cw;
    let cols = 80.0f32.min((w as f32 / cw).floor() - 2.0).max(40.0);
    let two_col = cols >= 77.0;
    let rows = if two_col { CONTROLS.len().max(COMMANDS.len()) } else { CONTROLS.len() + COMMANDS.len() + 2 };
    let width = cols * cw;
    let height = lh * (rows as f32 + 9.5);
    let x = ((w as f32 - width) * 0.5).max(0.0);
    let y = ((h as f32 - height) * 0.5).max(0.0);
    c.panel(0.0, 0.0, w as f32, h as f32, 0x9000_0000);
    c.panel(x, y, width, height, 0xf018_1410);
    c.panel(x, y, width, lh * 2.2, 0xff30_2820);
    c.text(x + cw * 2.0, y + lh * 0.7, "AUTBOT ENGINE - CONTROLS", YELLOW);
    let top = y + lh * 3.4;
    let key_w = 14.0 * cw;
    c.text(x + cw * 2.0, top, "KEYS", GREEN);
    for (i, (k, d)) in CONTROLS.iter().enumerate() {
        let yy = top + lh * (i as f32 + 1.4);
        c.text(x + cw * 2.0, yy, k, WHITE);
        c.text(x + cw * 2.0 + key_w, yy, d, DIM);
    }
    let (cx, cy) = if two_col { (x + cw * 38.0, top) } else { (x + cw * 2.0, top + lh * (CONTROLS.len() as f32 + 2.4)) };
    c.text(cx, cy, "CONSOLE COMMANDS (press ` or T first)", GREEN);
    let cmd_w = 16.0 * cw;
    for (i, (k, d)) in COMMANDS.iter().enumerate() {
        let yy = cy + lh * (i as f32 + 1.4);
        c.text(cx, yy, k, WHITE);
        c.text(cx + cmd_w, yy, d, DIM);
    }
    let foot = y + height - lh * 3.3;
    let agent = "Agents: use MCP (autbot mcp) or HTTP JSON-RPC. See AGENTS.md.";
    c.text(x + cw * 2.0, foot, &agent.chars().take(cols as usize - 4).collect::<String>(), DIM);
    let close = if e.ui.menu_open { "Press Esc, Enter or click to go back to the menu" } else { "Press any key or click to play.  F1 or H shows this again." };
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
    c.text(l.x + l.cw * 2.0, foot, "Arrows select/change  Enter choose  Esc resume", DIM);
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
        draw_help(e, w, h, &mut c);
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

    #[test]
    fn help_text_is_ascii_and_fits_the_columns() {
        for (k, d) in CONTROLS.iter().chain(COMMANDS) {
            assert!(k.is_ascii() && d.is_ascii(), "the HUD font only has ASCII: {k} / {d}");
            assert!(k.len() <= 15 && d.len() <= 40, "{k} / {d} is too long for its column");
        }
    }
}
