//! The key bindings screen of the pause menu: every action with its keys and its controller buttons,
//! pick one, press the new control, done. A control another action already uses is not taken in
//! silence: the player chooses to replace, keep both or cancel. Works with the mouse, the keyboard
//! and a controller. Changes are saved with the player's settings (`InputMap::dirty`, main.rs).

use crate::engine::Engine;
use crate::input::InputMap;
use crate::prompts::{self, Family};
use crate::renderer::Glyph;
use crate::uikit::{self, theme, Font, Style};

/// The built-in actions a player may rebind, by section, with the words the screen uses.
const SECTIONS: &[(&str, &[(&str, &str)])] = &[
    ("MOVEMENT", &[
        ("forward", "Walk forward"),
        ("back", "Walk back"),
        ("left", "Step left"),
        ("right", "Step right"),
        ("run", "Run"),
        ("sprint", "Sprint"),
        ("walk", "Walk slowly (hold)"),
        ("jump", "Jump, swim up"),
        ("crouch", "Crouch, dive"),
    ]),
    ("ACTIONS", &[("primary", "Use what you hold"), ("aim", "Aim (hold)"), ("vehicle", "Get in or out of a vehicle")]),
    ("CAMERA", &[("toggle_view", "First or third person"), ("shoulder_swap", "Other shoulder")]),
    ("VEHICLES", &[
        ("vehicle_lights", "Headlights"),
        ("vehicle_indicator_left", "Left indicator"),
        ("vehicle_indicator_right", "Right indicator"),
        ("vehicle_hazards", "Hazard lights"),
        ("vehicle_reset", "Repair and set upright"),
    ]),
    ("FLYING", &[("fly", "Fly on or off"), ("noclip", "Fly through things")]),
    ("GAME", &[
        ("menu", "Menu (Esc always works)"),
        ("minimap", "Minimap on or off"),
        ("quicksave", "Quicksave"),
        ("quickload", "Quickload"),
        ("skip_cutscene", "Skip a cutscene"),
        ("screenshot", "Save a screenshot"),
        ("fullscreen", "Fullscreen on or off"),
        ("help", "Controls screen"),
        ("hud", "Statistics on or off"),
        ("console", "Console"),
    ]),
];

/// The camera stick: all four directions are one thing to a player, and are changed with `set_bindings`.
#[cfg(test)]
const NOT_LISTED: &[&str] = &["look_left", "look_right", "look_up", "look_down"];

const LISTEN_SECONDS: f32 = 8.0;

/// One line of the list.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Head(String),
    Action(String, String),
}

fn lines(map: &InputMap) -> Vec<Line> {
    let mut out = vec![];
    for (head, rows) in SECTIONS {
        out.push(Line::Head(head.to_string()));
        out.extend(rows.iter().map(|(a, l)| Line::Action(a.to_string(), l.to_string())));
    }
    if !map.custom.is_empty() {
        out.push(Line::Head("THIS GAME".into()));
        for (a, c) in &map.custom {
            // the game's own words for it, starting with a capital
            let doc = if c.doc.is_empty() { a.replace('_', " ") } else { c.doc.clone() };
            let mut it = doc.chars();
            let label = it.next().map(|f| f.to_uppercase().collect::<String>() + it.as_str()).unwrap_or_default();
            out.push(Line::Action(a.clone(), label));
        }
    }
    out
}

fn label_of(map: &InputMap, action: &str) -> String {
    lines(map).into_iter().find_map(|l| match l {
        Line::Action(a, t) if a == action => Some(t),
        _ => None,
    }).unwrap_or_else(|| action.replace('_', " "))
}

/// When an action is listened to. Two actions of different times (on foot, in a vehicle, in a
/// cutscene) can share a control without getting in each other's way.
#[derive(PartialEq, Clone, Copy)]
enum When {
    Always,
    Foot,
    Vehicle,
    Story,
}

fn when(map: &InputMap, a: &str) -> When {
    match a {
        "skip_cutscene" => When::Story,
        a if a.starts_with("dialogue_") => When::Story,
        a if a.starts_with("vehicle_") => When::Vehicle,
        "primary" | "aim" | "shoulder_swap" | "walk" | "sprint" | "fly" | "noclip" => When::Foot,
        a if map.custom.contains_key(a) => When::Foot,
        _ => When::Always,
    }
}

/// The other actions that would answer to `src` at the same time as `action`.
fn clashes(map: &InputMap, action: &str, src: &str) -> Vec<String> {
    let me = when(map, action);
    map.actions()
        .into_iter()
        .filter(|a| {
            let w = when(map, a);
            a != action
                && (w == me || (w != When::Story && me != When::Story && (w == When::Always || me == When::Always)))
                && map.bindings(a).iter().any(|b| b == src)
                // two actions the engine or the game put on one control belong together
                && !(map.defaults(a).iter().any(|b| b == src) && map.defaults(action).iter().any(|b| b == src))
        })
        .collect()
}

fn is_pad(src: &str) -> bool {
    src.starts_with("pad:")
}

#[derive(Clone, Debug, PartialEq, Default)]
enum Mode {
    #[default]
    List,
    /// waiting for a control; seconds left
    Listen(f32),
    /// `src` is taken by these actions: which answer is selected (0 replace, 1 keep both, 2 cancel)
    Ask { src: String, with: Vec<String>, sel: usize },
}

#[derive(Default)]
pub struct Binds {
    /// selected action, counted without the headings; then "Reset all" and "Back"
    sel: usize,
    /// 0 keyboard and mouse, 1 controller
    col: usize,
    /// first line shown
    top: usize,
    mode: Mode,
    /// what just happened, in the footer (bad news in amber)
    note: String,
    note_bad: bool,
    /// "Reset all" was pressed once: the next press does it
    armed: bool,
    /// seconds since it opened (for the pulsing "Press a key")
    clock: f32,
}

/// What a key or button does in the list.
enum Nav {
    Up,
    Down,
    Left,
    Right,
    PageUp,
    PageDown,
    Ok,
    Clear,
    Reset,
    Back,
    None,
}

fn nav(src: &str) -> Nav {
    match src {
        "key:arrowup" | "key:keyw" | "pad:up" | "pad:ly+" => Nav::Up,
        "key:arrowdown" | "key:keys" | "pad:down" | "pad:ly-" => Nav::Down,
        "key:arrowleft" | "key:keya" | "pad:left" | "pad:lx-" => Nav::Left,
        "key:arrowright" | "key:keyd" | "key:tab" | "pad:right" | "pad:lx+" => Nav::Right,
        "key:pageup" | "pad:lb" => Nav::PageUp,
        "key:pagedown" | "pad:rb" => Nav::PageDown,
        "key:enter" | "key:numpadenter" | "key:space" | "pad:south" => Nav::Ok,
        "key:delete" | "key:backspace" | "pad:west" => Nav::Clear,
        "key:keyr" | "pad:north" => Nav::Reset,
        "key:escape" | "pad:east" | "pad:start" => Nav::Back,
        _ => Nav::None,
    }
}

impl Binds {
    pub fn new(fam: Family) -> Self {
        Binds { col: fam.is_pad() as usize, ..Default::default() }
    }

    pub fn listening(&self) -> bool {
        matches!(self.mode, Mode::Listen(_))
    }

    fn say(&mut self, s: impl Into<String>, bad: bool) {
        self.note = s.into();
        self.note_bad = bad;
    }

    fn actions(map: &InputMap) -> Vec<String> {
        lines(map).into_iter().filter_map(|l| if let Line::Action(a, _) = l { Some(a) } else { None }).collect()
    }

    fn selected(&self, map: &InputMap) -> Option<String> {
        Self::actions(map).get(self.sel).cloned()
    }

    /// Keep the selected line on screen (with its heading when it is the first of a section).
    fn follow(&mut self, map: &InputMap) {
        let ls = lines(map);
        let max_top = ls.len().saturating_sub(VISIBLE);
        let mut n = 0;
        for (i, l) in ls.iter().enumerate() {
            if let Line::Action(..) = l {
                if n == self.sel {
                    let first = if i > 0 && matches!(ls[i - 1], Line::Head(_)) { i - 1 } else { i };
                    self.top = self.top.min(first).max((i + 1).saturating_sub(VISIBLE));
                }
                n += 1;
            }
        }
        self.top = self.top.min(max_top);
    }

    /// A key, mouse button or pad control was pressed. True: leave this screen.
    pub fn press(&mut self, map: &mut InputMap, src: &str) -> bool {
        match std::mem::take(&mut self.mode) {
            Mode::Listen(_) => {
                match src {
                    "key:escape" => self.say("Nothing changed", false),
                    "key:f1" => {
                        self.say("F1 opens Autbot Studio and cannot be used", true);
                        self.mode = Mode::Listen(LISTEN_SECONDS);
                    }
                    _ => {
                        let Some(a) = self.selected(map) else { return false };
                        let with = clashes(map, &a, src);
                        if with.is_empty() || map.bindings(&a).iter().any(|b| b == src) {
                            self.assign(map, &a, src);
                        } else {
                            self.mode = Mode::Ask { src: src.into(), with, sel: 0 };
                        }
                    }
                }
                false
            }
            Mode::Ask { src: s, with, mut sel } => {
                match nav(src) {
                    Nav::Left | Nav::Up => sel = (sel + 2) % 3,
                    Nav::Right | Nav::Down => sel = (sel + 1) % 3,
                    Nav::Ok => {
                        self.answer(map, sel, &s, &with);
                        return false;
                    }
                    Nav::Back => {
                        self.say("Nothing changed", false);
                        return false;
                    }
                    _ => {}
                }
                self.mode = Mode::Ask { src: s, with, sel };
                false
            }
            Mode::List => self.list(map, src),
        }
    }

    fn list(&mut self, map: &mut InputMap, src: &str) -> bool {
        let n = Self::actions(map).len();
        let was_armed = std::mem::take(&mut self.armed);
        match nav(src) {
            Nav::Up => self.sel = if self.sel == 0 { n + 1 } else { self.sel - 1 },
            Nav::Down => self.sel = (self.sel + 1) % (n + 2),
            Nav::PageUp => self.sel = self.sel.saturating_sub(VISIBLE - 3),
            Nav::PageDown => self.sel = (self.sel + VISIBLE - 3).min(n + 1),
            Nav::Left if self.sel >= n => self.sel = n,
            Nav::Right if self.sel >= n => self.sel = n + 1,
            Nav::Left => self.col = 0,
            Nav::Right => self.col = 1,
            Nav::Back => return true,
            Nav::Ok if self.sel == n + 1 => return true,
            Nav::Ok if self.sel == n => {
                if was_armed {
                    map.cfg.bindings.clear();
                    map.dirty = true;
                    self.say("Every action has its default controls again", false);
                } else {
                    self.armed = true;
                    self.say("Press again to reset every action", true);
                }
                return false;
            }
            Nav::Ok => {
                self.mode = Mode::Listen(LISTEN_SECONDS);
                self.note.clear();
                return false;
            }
            Nav::Clear | Nav::Reset => {
                let Some(a) = self.selected(map) else { return false };
                let label = label_of(map, &a);
                if matches!(nav(src), Nav::Reset) {
                    self.reset(map, &a);
                } else {
                    let pad = self.col == 1;
                    let keep: Vec<String> = map.bindings(&a).into_iter().filter(|b| is_pad(b) != pad).collect();
                    let _ = map.bind(&a, &keep);
                    map.dirty = true;
                    self.say(format!("{label}: cleared"), false);
                }
                return false;
            }
            _ => return false,
        }
        self.note.clear();
        self.follow(map);
        false
    }

    fn reset(&mut self, map: &mut InputMap, a: &str) {
        map.reset(Some(a));
        map.dirty = true;
        self.say(format!("{}: default controls", label_of(map, a)), false);
    }

    /// Give an action a control, in place of the first one it had on that device.
    fn assign(&mut self, map: &mut InputMap, a: &str, src: &str) {
        let mut list = map.bindings(a);
        if !list.iter().any(|b| b == src) {
            match list.iter().position(|b| is_pad(b) == is_pad(src)) {
                Some(i) => list[i] = src.into(),
                None => list.push(src.into()),
            }
        }
        match map.bind(a, &list) {
            Ok(_) => {
                map.dirty = true;
                self.col = is_pad(src) as usize;
                self.say(format!("{} is now {}", label_of(map, a), prompts::label(src, map.prompt_family())), false);
            }
            Err(e) => self.say(e, true),
        }
    }

    fn answer(&mut self, map: &mut InputMap, sel: usize, src: &str, with: &[String]) {
        let Some(a) = self.selected(map) else { return };
        match sel {
            0 => {
                for other in with {
                    let keep: Vec<String> = map.bindings(other).into_iter().filter(|b| b != src).collect();
                    let _ = map.bind(other, &keep);
                }
                self.assign(map, &a, src);
                let bare: Vec<String> = with.iter().filter(|o| !map.bindings(o).iter().any(|b| is_pad(b) == is_pad(src))).map(|o| label_of(map, o)).collect();
                if !bare.is_empty() {
                    let what = if is_pad(src) { "button" } else { "key" };
                    self.say(format!("{} has no {what} now", bare.join(", ")), true);
                }
            }
            1 => self.assign(map, &a, src),
            _ => self.say("Nothing changed", false),
        }
    }

    pub fn wheel(&mut self, map: &InputMap, notches: f32) {
        if self.mode == Mode::List && notches.is_finite() {
            let max = lines(map).len().saturating_sub(VISIBLE) as f32;
            self.top = (self.top as f32 - notches.clamp(-20.0, 20.0) * 3.0).round().clamp(0.0, max) as usize;
        }
    }

    /// Time passes: listening gives up in the end, so a player without a keyboard is never stuck.
    pub fn tick(&mut self, dt: f32) {
        self.clock += dt.clamp(0.0, 0.5);
        if let Mode::Listen(left) = &mut self.mode {
            *left -= dt.max(0.0);
            if *left <= 0.0 {
                self.mode = Mode::List;
                self.say("Nothing was pressed", false);
            }
        }
    }

    /// The mouse moved to (x, y).
    pub fn hover(&mut self, map: &InputMap, w: u32, h: u32, x: f32, y: f32) {
        match hit(self, map, w, h, x, y) {
            Hit::Cell(i, col) if self.mode == Mode::List => {
                (self.sel, self.col) = (i, col);
                self.armed = false;
            }
            Hit::Reset(i) if self.mode == Mode::List => self.sel = i,
            Hit::Button(i) => match &mut self.mode {
                Mode::Ask { sel, .. } => *sel = i,
                Mode::List => self.sel = Self::actions(map).len() + i,
                _ => {}
            },
            _ => {}
        }
    }

    /// The left button was pressed at (x, y). True: leave this screen.
    pub fn click(&mut self, map: &mut InputMap, w: u32, h: u32, x: f32, y: f32) -> bool {
        if self.listening() {
            return self.press(map, "mouse:left");
        }
        self.hover(map, w, h, x, y);
        match hit(self, map, w, h, x, y) {
            Hit::Reset(i) => {
                if let Some(a) = Self::actions(map).get(i).cloned() {
                    self.reset(map, &a);
                }
                false
            }
            Hit::None => false,
            _ => self.press(map, "key:enter"),
        }
    }
}

// ------------------------------------------------------------------ layout and drawing

const VISIBLE: usize = 15;
const W: f32 = 1040.0;
const HEAD: f32 = 92.0;
const COLS: f32 = 36.0;
const ROW: f32 = 38.0;
const FOOT: f32 = 128.0;
const PAD: f32 = 28.0;
/// left edges of the two columns of controls, and their width
const COL_X: [f32; 2] = [404.0, 684.0];
const COL_W: f32 = 268.0;

struct Layout {
    k: f32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

fn layout(w: u32, h: u32) -> Layout {
    let full = HEAD + COLS + ROW * VISIBLE as f32 + FOOT;
    let k = uikit::ui_scale(h).min(h as f32 / (full + 24.0)).min(w as f32 / (W + 24.0)).max(0.05);
    let (pw, ph) = (W * k, full * k);
    Layout { k, x: ((w as f32 - pw) * 0.5).round(), y: ((h as f32 - ph) * 0.5).round(), w: pw, h: ph }
}

impl Layout {
    fn row_y(&self, slot: usize) -> f32 {
        self.y + (HEAD + COLS + ROW * slot as f32) * self.k
    }
    /// the "Reset all" and "Back" buttons: x, y, width, height
    fn button(&self, i: usize) -> [f32; 4] {
        let k = self.k;
        let (bw, bh) = (170.0 * k, 40.0 * k);
        [self.x + self.w - PAD * k - bw - (1 - i) as f32 * (bw + 12.0 * k), self.y + self.h - (FOOT - 16.0) * k, bw, bh]
    }
    /// the question box and its three answers
    fn ask(&self) -> [f32; 4] {
        let (aw, ah) = (600.0 * self.k, 210.0 * self.k);
        [self.x + (self.w - aw) * 0.5, self.y + (self.h - ah) * 0.5, aw, ah]
    }
    fn ask_button(&self, i: usize) -> [f32; 4] {
        let [x, y, w, h] = self.ask();
        let gap = 12.0 * self.k;
        let bw = (w - 2.0 * PAD * self.k - 2.0 * gap) / 3.0;
        [x + PAD * self.k + i as f32 * (bw + gap), y + h - 68.0 * self.k, bw, 42.0 * self.k]
    }
}

enum Hit {
    None,
    /// action number and column
    Cell(usize, usize),
    /// the "default" button of an action
    Reset(usize),
    /// a button of the question, or 0 "Reset all", 1 "Back"
    Button(usize),
}

fn inside(r: [f32; 4], x: f32, y: f32) -> bool {
    x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]
}

fn hit(b: &Binds, map: &InputMap, w: u32, h: u32, x: f32, y: f32) -> Hit {
    let l = layout(w, h);
    if matches!(b.mode, Mode::Ask { .. }) {
        return (0..3).find(|&i| inside(l.ask_button(i), x, y)).map_or(Hit::None, Hit::Button);
    }
    if let Some(i) = (0..2).find(|&i| inside(l.button(i), x, y)) {
        return Hit::Button(i);
    }
    if x < l.x || x > l.x + l.w {
        return Hit::None;
    }
    let mut n = 0;
    for (i, line) in lines(map).iter().enumerate() {
        let Line::Action(a, _) = line else { continue };
        if i >= b.top && i < b.top + VISIBLE {
            let ry = l.row_y(i - b.top);
            if y >= ry && y < ry + ROW * l.k {
                let rx = (x - l.x) / l.k;
                if rx > COL_X[1] + COL_W && map.cfg.bindings.contains_key(a) {
                    return Hit::Reset(n);
                }
                return Hit::Cell(n, (rx >= COL_X[1] - 6.0) as usize);
            }
        }
        n += 1;
    }
    Hit::None
}

fn sans(size: f32, color: u32) -> Style {
    Style::new(Font::Sans, size, color)
}

fn button(g: &mut Vec<Glyph>, r: [f32; 4], k: f32, text: &str, sel: bool, warn: bool) {
    let [x, y, w, h] = r;
    let line = k.max(1.0);
    if sel {
        uikit::rect(g, x, y, w, h, 9.0 * k, theme::alpha(if warn { theme::WARN } else { theme::ACCENT }, 0x2c));
        uikit::ring(g, x, y, w, h, 9.0 * k, line, theme::alpha(if warn { theme::WARN } else { theme::ACCENT }, 0xa0));
    } else {
        uikit::rect(g, x, y, w, h, 9.0 * k, theme::alpha(theme::RAISED, 0x08));
        uikit::ring(g, x, y, w, h, 9.0 * k, line, theme::HAIRLINE);
    }
    uikit::text_centre(g, x + w * 0.5, y + h * 0.5, text, sans(16.0 * k, if sel { theme::TEXT } else { theme::TEXT_DIM }).bold(0.4));
}

/// Draw the screen (over the scrim the pause menu shares).
pub fn draw(b: &Binds, map: &InputMap, w: u32, h: u32, g: &mut Vec<Glyph>) {
    let l = layout(w, h);
    let k = l.k;
    let fam = map.prompt_family();
    // each column always shows its own device, whatever is in the player's hands
    let pad_fam = if fam.is_pad() { fam } else { map.pad_info.first().and_then(|p| Family::from_name(&p.family)).unwrap_or(Family::Xbox) };
    uikit::card(g, l.x, l.y, l.w, l.h, 18.0 * k, k);
    crate::ui::header(g, l.x, l.y, l.w, k, "Key bindings");
    let hy = l.y + (HEAD + COLS * 0.5 - 4.0) * k;
    for (i, t) in ["KEYBOARD AND MOUSE", "CONTROLLER"].iter().enumerate() {
        let c = if i == b.col { theme::ACCENT } else { theme::TEXT_FAINT };
        uikit::text_mid(g, l.x + (COL_X[i] + 10.0) * k, hy, t, sans(12.0 * k, c).bold(0.6));
    }
    let all = lines(map);
    let mut n = 0;
    for (i, line) in all.iter().enumerate() {
        let shown = i >= b.top && i < b.top + VISIBLE;
        let y = l.row_y(i.saturating_sub(b.top));
        let mid = y + ROW * 0.5 * k;
        match line {
            Line::Head(t) if shown => {
                uikit::text_mid(g, l.x + PAD * k, mid + 5.0 * k, t, sans(12.0 * k, theme::TEXT_FAINT).bold(0.6));
            }
            Line::Head(_) => {}
            Line::Action(a, label) => {
                if shown {
                    row(b, map, &l, g, y, a, label, b.sel == n, pad_fam);
                }
                n += 1;
            }
        }
    }
    // how far down the list this is
    if all.len() > VISIBLE {
        let (tx, ty, th) = (l.x + l.w - 12.0 * k, l.row_y(0), ROW * VISIBLE as f32 * k);
        let part = VISIBLE as f32 / all.len() as f32;
        uikit::rect(g, tx, ty, 4.0 * k, th, 2.0 * k, theme::RAISED);
        uikit::rect(g, tx, ty + th * b.top as f32 / all.len() as f32, 4.0 * k, th * part, 2.0 * k, theme::TEXT_FAINT);
    }
    let foot = l.y + l.h - FOOT * k;
    uikit::rect(g, l.x + PAD * k, foot + 6.0 * k, l.w - PAD * 2.0 * k, k.max(1.0), 0.0, theme::HAIRLINE);
    for (i, t) in [if b.armed { "Really reset?" } else { "Reset all" }, "Back"].iter().enumerate() {
        button(g, l.button(i), k, t, b.sel == n + i && b.mode == Mode::List, b.armed && i == 0);
    }
    if !b.note.is_empty() {
        let mut x = l.x + PAD * k;
        let y = l.y + l.h - (FOOT - 36.0) * k;
        if b.note_bad {
            uikit::icon(g, x, y - 9.0 * k, 18.0 * k, 18.0 * k, 23, 0, theme::WARN);
            x += 26.0 * k;
        }
        let t = uikit::fit(&b.note, Font::Sans, 16.0 * k, l.button(0)[0] - x - 16.0 * k);
        uikit::text_mid(g, x, y, &t, sans(16.0 * k, if b.note_bad { theme::WARN } else { theme::TEXT }));
    }
    let listen = format!("Press the new key, mouse button or controller button.   {{key:escape}} cancel   ({:.0})", if let Mode::Listen(t) = b.mode { t.ceil() } else { 0.0 });
    let hint = match (&b.mode, fam.is_pad()) {
        (Mode::Listen(_), _) => listen.as_str(),
        (Mode::Ask { .. }, true) => "{pad:left}{pad:right} select   {pad:south} choose   {pad:east} cancel",
        (Mode::Ask { .. }, false) => "{key:left}{key:right} select   {key:enter} choose   {key:escape} cancel",
        (_, true) => "{pad:south} change   {pad:west} clear   {pad:north} default   {pad:east} back",
        (_, false) => "{key:enter} change   {key:delete} clear   {key:r} default   {key:escape} back",
    };
    let segs = prompts::parse(hint, map, fam);
    prompts::draw(&segs, l.x + PAD * k, l.y + l.h - 52.0 * k, 36.0 * k, 11.0 * k, theme::TEXT_DIM, false, None, g);
    if let Mode::Ask { src, with, sel } = &b.mode {
        ask(b, map, &l, g, src, with, *sel, if is_pad(src) { pad_fam } else { Family::Keyboard });
    }
}

#[allow(clippy::too_many_arguments)]
fn row(b: &Binds, map: &InputMap, l: &Layout, g: &mut Vec<Glyph>, y: f32, a: &str, label: &str, sel: bool, pad_fam: Family) {
    let k = l.k;
    let rh = ROW * k;
    let mid = y + rh * 0.5;
    let changed = map.cfg.bindings.contains_key(a);
    if sel {
        uikit::rect(g, l.x + (PAD - 14.0) * k, y + k, l.w - (PAD * 2.0 - 20.0) * k, rh - 2.0 * k, 9.0 * k, theme::alpha(theme::SELECT, 0x0c));
    }
    let name = uikit::fit(label, Font::Sans, 17.0 * k, (COL_X[0] - PAD - 16.0) * k);
    uikit::text_mid(g, l.x + PAD * k, mid, &name, sans(17.0 * k, if sel { theme::TEXT } else { theme::TEXT_DIM }).bold(if sel { 0.4 } else { 0.0 }));
    for (c, fam) in [(0, Family::Keyboard), (1, pad_fam)] {
        let (cx, cw) = (l.x + COL_X[c] * k, COL_W * k);
        let here = sel && b.col == c;
        if here {
            uikit::rect(g, cx, y + 2.0 * k, cw, rh - 4.0 * k, 8.0 * k, theme::alpha(theme::ACCENT, 0x22));
            uikit::ring(g, cx, y + 2.0 * k, cw, rh - 4.0 * k, 8.0 * k, k.max(1.0), theme::alpha(theme::ACCENT, 0x90));
        }
        if here && b.listening() {
            let pulse = 0.65 + 0.35 * (b.clock * 6.0).cos();
            uikit::text_mid(g, cx + 12.0 * k, mid, "Press a control", sans(16.0 * k, theme::alpha(theme::ACCENT, (255.0 * pulse) as u32)).bold(0.4));
            continue;
        }
        let bh = (26.0 * k).round();
        let mut bx = cx + 10.0 * k;
        let badges = prompts::badges_of(map, a, fam, 4);
        for bd in &badges {
            let bw = bd.width(bh);
            if bx + bw > cx + cw - 30.0 * k {
                break;
            }
            bd.draw(bx.round(), (mid - bh * 0.5).round(), bh, g);
            bx += bw + 7.0 * k;
        }
        if badges.is_empty() {
            uikit::text_mid(g, bx, mid, "none", sans(15.0 * k, theme::TEXT_FAINT));
        }
        // shared with something else at the same time: a reminder, not an error
        if map.bindings(a).iter().any(|s| is_pad(s) == (c == 1) && !clashes(map, a, s).is_empty()) {
            uikit::icon(g, cx + cw - 26.0 * k, mid - 8.0 * k, 16.0 * k, 16.0 * k, 23, 0, theme::WARN);
        }
    }
    if changed {
        // click it, or press R, for the default controls
        let x = l.x + (COL_X[1] + COL_W + 12.0) * k;
        uikit::text_mid(g, x, mid, "Reset", sans(13.0 * k, if sel { theme::ACCENT } else { theme::TEXT_FAINT }).bold(0.4));
    }
}

#[allow(clippy::too_many_arguments)]
fn ask(b: &Binds, map: &InputMap, l: &Layout, g: &mut Vec<Glyph>, src: &str, with: &[String], sel: usize, fam: Family) {
    let k = l.k;
    uikit::rect(g, l.x, l.y, l.w, l.h, 18.0 * k, theme::alpha(theme::SCRIM, 0xb4));
    let [x, y, w, h] = l.ask();
    uikit::card(g, x, y, w, h, 16.0 * k, k);
    let pad = PAD * k;
    let title = format!("{} is already in use", prompts::label(src, fam));
    uikit::icon(g, x + pad, y + 24.0 * k, 24.0 * k, 24.0 * k, 23, 0, theme::WARN);
    uikit::text_mid(g, x + pad + 36.0 * k, y + 36.0 * k, &title, sans(22.0 * k, theme::TEXT).bold(0.4));
    let me = b.selected(map).map(|a| label_of(map, &a)).unwrap_or_default();
    let others = with.iter().map(|a| label_of(map, a)).collect::<Vec<_>>().join(", ");
    for (i, (t, v)) in [("Used by", others), ("New action", me)].iter().enumerate() {
        let ty = y + (76.0 + 28.0 * i as f32) * k;
        uikit::text_mid(g, x + pad, ty, t, sans(15.0 * k, theme::TEXT_FAINT));
        uikit::text_mid(g, x + pad + 104.0 * k, ty, &uikit::fit(v, Font::Sans, 17.0 * k, w - pad * 2.0 - 104.0 * k), sans(17.0 * k, theme::TEXT));
    }
    for (i, t) in ["Replace", "Keep both", "Cancel"].iter().enumerate() {
        button(g, l.ask_button(i), k, t, i == sel, false);
    }
}

// ------------------------------------------------------------------ the engine's side

/// A control was pressed while the screen is open (main.rs sends every key, button and stick push here).
pub fn press(e: &mut Engine, src: &str) {
    if e.ui.binds.as_mut().is_some_and(|b| b.press(&mut e.input_map, src)) {
        e.ui.binds = None;
    }
}

pub fn click(e: &mut Engine, w: u32, h: u32, x: f32, y: f32) {
    if e.ui.binds.as_mut().is_some_and(|b| b.click(&mut e.input_map, w, h, x, y)) {
        e.ui.binds = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::BUILTIN;

    fn map() -> InputMap {
        let mut m = InputMap::default();
        m.define("interact", &["key:e".into(), "pad:west".into()], "use what is in front of you").unwrap();
        m.define("reload", &["key:r".into()], "reload").unwrap();
        m.define("dialogue_1", &["key:1".into(), "pad:left".into()], "pick the first dialogue choice").unwrap();
        m
    }

    fn pick(b: &mut Binds, m: &InputMap, a: &str) {
        b.sel = Binds::actions(m).iter().position(|x| x == a).unwrap();
    }

    #[test]
    fn every_action_can_be_found_and_the_defaults_do_not_clash() {
        let m = map();
        let shown = Binds::actions(&m);
        for (a, _, _) in BUILTIN {
            assert_eq!(shown.iter().filter(|x| x == a).count(), !NOT_LISTED.contains(a) as usize, "{a}");
        }
        assert!(shown.iter().any(|a| a == "interact"), "a game's own actions too");
        for a in m.actions() {
            for s in m.bindings(&a) {
                assert_eq!(clashes(&m, &a, &s), Vec::<String>::new(), "{a} on {s}");
            }
        }
    }

    #[test]
    fn a_new_key_replaces_the_old_one_and_leaves_the_rest() {
        let (mut m, mut b) = (map(), Binds::default());
        pick(&mut b, &m, "run");
        assert!(!b.press(&mut m, "key:enter") && b.listening());
        b.press(&mut m, "key:keyg");
        assert!(!b.listening() && m.dirty);
        assert_eq!(m.bindings("run"), ["key:keyg", "key:shiftright", "pad:lb"]);
        // a controller button goes to the controller's side, whichever column was selected
        b.press(&mut m, "key:enter");
        b.press(&mut m, "pad:rb");
        assert_eq!((m.bindings("run")[2].as_str(), b.col), ("pad:rb", 1));
        // Esc leaves it alone, and is never bound
        b.press(&mut m, "pad:south");
        b.press(&mut m, "key:escape");
        assert!(!b.listening() && !m.bindings("run").iter().any(|s| s == "key:escape"));
        // back to the default, and cleared
        b.press(&mut m, "key:keyr");
        assert!(m.cfg.bindings.is_empty());
        b.col = 1;
        b.press(&mut m, "key:delete");
        assert_eq!(m.bindings("run"), ["key:shiftleft", "key:shiftright"]);
        assert!(b.press(&mut m, "key:escape"), "Esc in the list leaves");
    }

    #[test]
    fn a_control_in_use_asks_first() {
        let (mut m, mut b) = (map(), Binds::default());
        pick(&mut b, &m, "crouch");
        let ask = |b: &mut Binds, m: &mut InputMap| {
            b.press(m, "key:enter");
            b.press(m, "key:space");
            assert!(matches!(&b.mode, Mode::Ask { with, .. } if with == &["jump"]));
        };
        ask(&mut b, &mut m);
        b.press(&mut m, "key:escape");
        assert!(m.cfg.bindings.is_empty(), "cancelled");
        ask(&mut b, &mut m);
        b.press(&mut m, "pad:right");
        b.press(&mut m, "pad:south");
        assert!(m.bindings("jump").contains(&"key:space".into()) && m.bindings("crouch")[0] == "key:space", "kept both");
        m.reset(Some("crouch"));
        ask(&mut b, &mut m);
        b.press(&mut m, "key:enter");
        assert_eq!(m.bindings("jump"), ["pad:south"], "replaced");
        assert!(b.note_bad && b.note.contains("no key"), "{}", b.note);
        // the cutscene key and the choices of a dialogue get in nobody's way
        assert!(clashes(&m, "interact", "key:digit1").is_empty());
        // a key held for a vehicle can also do something on foot
        assert!(clashes(&m, "interact", "key:keyl").is_empty() && !clashes(&m, "jump", "key:keyl").is_empty());
    }

    #[test]
    fn resetting_everything_takes_two_presses_and_keeps_the_options() {
        let (mut m, mut b) = (map(), Binds::default());
        m.bind("jump", &["key:g".into()]).unwrap();
        m.cfg.mouse_sensitivity = 2.0;
        b.sel = Binds::actions(&m).len();
        b.press(&mut m, "key:enter");
        assert!(!m.cfg.bindings.is_empty());
        b.press(&mut m, "key:enter");
        assert!(m.cfg.bindings.is_empty() && m.cfg.mouse_sensitivity == 2.0);
        b.press(&mut m, "key:arrowdown");
        assert!(b.press(&mut m, "key:enter"), "Back");
    }

    #[test]
    fn listening_gives_up_and_the_selection_stays_in_view() {
        let (mut m, mut b) = (map(), Binds::default());
        b.press(&mut m, "pad:south");
        for _ in 0..100 {
            b.tick(0.1);
        }
        assert!(!b.listening());
        let n = Binds::actions(&m).len();
        for step in ["key:arrowdown", "key:arrowup", "key:pagedown", "key:pageup"] {
            for _ in 0..n + 5 {
                b.press(&mut m, step);
                if b.sel < n {
                    let at = lines(&m).iter().enumerate().filter(|(_, l)| matches!(l, Line::Action(..))).nth(b.sel).unwrap().0;
                    assert!(at >= b.top && at < b.top + VISIBLE, "{step}: line {at}, top {}", b.top);
                }
            }
        }
    }

    #[test]
    fn the_mouse_finds_what_is_drawn() {
        let (mut m, mut b) = (map(), Binds::default());
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1080), (3840, 2160)] {
            let l = layout(w, h);
            assert!(l.x >= 0.0 && l.y >= 0.0 && l.x + l.w <= w as f32 && l.y + l.h <= h as f32);
            // the second line is the first action
            b.hover(&m, w, h, l.x + (COL_X[1] + 20.0) * l.k, l.row_y(1) + 5.0 * l.k);
            assert_eq!((b.sel, b.col), (0, 1));
            let [bx, by, ..] = l.button(1);
            assert!(b.click(&mut m, w, h, bx + 3.0, by + 3.0), "Back");
        }
        // a click while it listens binds the mouse button instead of pressing what is under it
        b.hover(&m, 1920, 1080, 960.0, layout(1920, 1080).row_y(1) + 5.0);
        b.press(&mut m, "key:enter");
        b.click(&mut m, 1920, 1080, 5.0, 5.0);
        assert!(m.bindings("forward").contains(&"mouse:left".into()) || matches!(b.mode, Mode::Ask { .. }));
    }

    /// AUTBOT_PROMPT_PREVIEW=<folder> cargo test preview_bindings -- --ignored (see `ui::preview_prompts`)
    #[test]
    #[ignore]
    fn preview_bindings() {
        let dir = std::path::PathBuf::from(std::env::var("AUTBOT_PROMPT_PREVIEW").unwrap_or("target/prompt-preview".into()));
        std::fs::create_dir_all(&dir).unwrap();
        let photo = std::env::var("AUTBOT_PROMPT_BG").ok().and_then(|p| image::open(p).ok()).map(|i| i.into_rgba8());
        let shoot = |b: &Binds, m: &InputMap, (w, h): (u32, u32), name: &str| {
            let bg = photo.as_ref().map(|i| image::imageops::resize(i, w, h, image::imageops::FilterType::Triangle)).unwrap_or_else(|| image::RgbaImage::from_pixel(w, h, image::Rgba([70, 100, 110, 255])));
            let mut g = vec![];
            crate::ui::scrim(&mut g, w, h);
            draw(b, m, w, h, &mut g);
            crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]).save(dir.join(name)).unwrap();
        };
        let hd = (1920, 1080);
        let (mut m, mut b) = (map(), Binds::default());
        for _ in 0..4 {
            b.press(&mut m, "key:arrowdown");
        }
        m.bind("jump", &["key:g".into(), "pad:south".into()]).unwrap();
        m.bind("walk", &["key:g".into()]).unwrap();
        shoot(&b, &m, hd, "bindings_keyboard.png");
        b.press(&mut m, "key:enter");
        shoot(&b, &m, hd, "bindings_listen.png");
        b.press(&mut m, "key:space");
        b.press(&mut m, "key:enter");
        b.press(&mut m, "key:tab");
        shoot(&b, &m, hd, "bindings_ask.png");
        shoot(&b, &m, (1280, 720), "bindings_ask_720.png");
        b.press(&mut m, "key:escape");
        m.cfg.prompts = "playstation".into();
        b.col = 1;
        for _ in 0..30 {
            b.press(&mut m, "pad:down");
        }
        shoot(&b, &m, hd, "bindings_playstation.png");
        println!("previews in {}", dir.display());
    }
}
