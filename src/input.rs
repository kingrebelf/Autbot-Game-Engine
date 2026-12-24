//! Input actions: what the player can do (move, jump, chop, quicksave...) is a
//! named action, and keys, mouse buttons and gamepad controls are bound to actions.
//!
//! Bindings are strings so they can live in JSON, be typed in the console and be
//! sent by agents:
//!
//! | Binding | Meaning |
//! |---|---|
//! | `key:w`, `key:space`, `key:shiftleft`, `key:f5`, `key:1` | a keyboard key (physical position, US layout names) |
//! | `mouse:left`, `mouse:right`, `mouse:middle`, `mouse:back`, `mouse:forward` | a mouse button |
//! | `pad:south` (A / Cross), `pad:east`, `pad:west`, `pad:north`, `pad:lb`, `pad:rb`, `pad:lt`, `pad:rt`, `pad:select`, `pad:start`, `pad:lstick`, `pad:rstick`, `pad:up`, `pad:down`, `pad:left`, `pad:right` | a gamepad button |
//! | `pad:lx+`, `pad:lx-`, `pad:ly+`, `pad:ly-`, `pad:rx+`, `pad:rx-`, `pad:ry+`, `pad:ry-` | one direction of a gamepad stick (y+ is up) |
//!
//! Built-in actions drive the engine. Games add their own with `define_action`;
//! scripts read them with `action_down(name)` and agents get `action` events.
//! This module knows nothing about winit or gilrs: main.rs turns their events
//! into the source names above.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Built-in actions: name, default bindings, what it does.
pub const BUILTIN: &[(&str, &[&str], &str)] = &[
    ("forward", &["key:w", "key:arrowup", "pad:ly+"], "walk forward"),
    ("back", &["key:s", "key:arrowdown", "pad:ly-"], "walk back"),
    ("left", &["key:a", "key:arrowleft", "pad:lx-"], "step left"),
    ("right", &["key:d", "key:arrowright", "pad:lx+"], "step right"),
    ("run", &["key:shiftleft", "key:shiftright", "pad:lb"], "run; sprint in third person; 6x speed when flying"),
    ("sprint", &["pad:lstick"], "sprint in third person (run in first person)"),
    ("walk", &["key:altleft"], "walk slowly in third person (hold)"),
    ("jump", &["key:space", "pad:south"], "jump, swim up; up when flying"),
    ("crouch", &["key:controlleft", "key:c", "pad:east"], "dive and swim down; down when flying"),
    ("look_left", &["pad:rx-"], "turn left (gamepad)"),
    ("look_right", &["pad:rx+"], "turn right (gamepad)"),
    ("look_up", &["pad:ry+"], "look up (gamepad)"),
    ("look_down", &["pad:ry-"], "look down (gamepad)"),
    ("primary", &["mouse:left", "pad:rt"], "swing the axe"),
    ("aim", &["mouse:right", "pad:lt"], "aim over the shoulder in third person (hold)"),
    ("toggle_view", &["key:tab", "pad:rstick"], "switch between first and third person"),
    ("shoulder_swap", &["key:q", "pad:right"], "third person: move the camera to the other shoulder"),
    ("fly", &["key:f", "pad:north"], "fly on/off"),
    ("noclip", &["key:n"], "noclip on/off"),
    ("console", &["key:backquote", "key:t"], "open the console"),
    ("help", &["key:h"], "controls screen"),
    ("screenshot", &["key:f2"], "save a screenshot"),
    ("hud", &["key:f3"], "stats HUD on/off"),
    ("quicksave", &["key:f5"], "quicksave"),
    ("quickload", &["key:f9"], "quickload"),
    ("minimap", &["key:m", "pad:select"], "minimap on/off"),
    ("vehicle", &["key:v", "pad:up"], "get in or out of the nearest vehicle"),
    ("vehicle_reset", &["key:r"], "repair the vehicle you drive and set it upright"),
    ("vehicle_lights", &["key:l"], "headlights off, low, high (in a vehicle)"),
    ("vehicle_indicator_left", &["key:comma"], "left indicator on or off (in a vehicle)"),
    ("vehicle_indicator_right", &["key:period"], "right indicator on or off (in a vehicle)"),
    ("vehicle_hazards", &["key:slash"], "hazard lights on or off (in a vehicle)"),
    ("fullscreen", &["key:f11"], "fullscreen on/off"),
    ("menu", &["pad:start"], "open the menu (Esc always does)"),
    ("skip_cutscene", &["key:enter", "pad:east"], "skip the cutscene that is playing (Esc does too)"),
];

/// Console command a built-in "press once" action runs.
pub fn builtin_command(action: &str) -> Option<&'static str> {
    Some(match action {
        "fly" => "fly",
        "noclip" => "noclip",
        "screenshot" => "screenshot",
        "hud" => "hud",
        "quicksave" => "quicksave",
        "quickload" => "quickload",
        "minimap" => "minimap",
        "vehicle" => "drive",
        "vehicle_reset" => "carreset",
        "vehicle_lights" => "carlights",
        "vehicle_indicator_left" => "carleft",
        "vehicle_indicator_right" => "carright",
        "vehicle_hazards" => "carhazards",
        "toggle_view" => "view toggle",
        "shoulder_swap" => "shoulder",
        _ => return None,
    })
}

const PAD_BUTTONS: &[&str] = &["south", "east", "west", "north", "lb", "rb", "lt", "rt", "select", "start", "lstick", "rstick", "up", "down", "left", "right", "mode"];
const PAD_AXES: &[&str] = &["lx+", "lx-", "ly+", "ly-", "rx+", "rx-", "ry+", "ry-"];
const MOUSE: &[&str] = &["left", "right", "middle", "back", "forward"];

/// Key names (lower-case winit `KeyCode` names) a binding may use.
fn valid_key(k: &str) -> bool {
    const NAMED: &[&str] = &[
        "space", "enter", "tab", "backspace", "escape", "backquote", "minus", "equal", "bracketleft", "bracketright", "backslash", "semicolon", "quote",
        "comma", "period", "slash", "capslock", "shiftleft", "shiftright", "controlleft", "controlright", "altleft", "altright", "superleft", "superright",
        "arrowup", "arrowdown", "arrowleft", "arrowright", "insert", "delete", "home", "end", "pageup", "pagedown", "numpadenter", "numpadadd",
        "numpadsubtract", "numpadmultiply", "numpaddivide", "numpaddecimal",
    ];
    if NAMED.contains(&k) {
        return true;
    }
    let one = |p: &str, ok: fn(char) -> bool| k.strip_prefix(p).is_some_and(|r| r.len() == 1 && r.chars().all(ok));
    if one("key", |c| c.is_ascii_lowercase()) || one("digit", |c| c.is_ascii_digit()) || one("numpad", |c| c.is_ascii_digit()) {
        return true;
    }
    k.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| (1..=24).contains(&n))
}

/// Turn what a person types into the canonical binding, or say what is wrong.
/// `w` and `key:w` become `key:keyw`; `shift` becomes `key:shiftleft`; `a` (pad) stays.
pub fn normalize(b: &str) -> Result<String, String> {
    let b = b.trim().to_ascii_lowercase();
    let (dev, name) = match b.split_once(':') {
        Some((d, n)) => (d.to_string(), n.to_string()),
        None => ("key".to_string(), b.clone()),
    };
    match dev.as_str() {
        "key" | "kb" | "keyboard" => {
            let n = match name.as_str() {
                "shift" | "lshift" => "shiftleft".into(),
                "rshift" => "shiftright".into(),
                "ctrl" | "control" | "lctrl" => "controlleft".into(),
                "rctrl" => "controlright".into(),
                "alt" | "lalt" => "altleft".into(),
                "ralt" => "altright".into(),
                "esc" => "escape".into(),
                "return" => "enter".into(),
                "up" | "down" | "left" | "right" => format!("arrow{name}"),
                "`" | "grave" | "tilde" => "backquote".into(),
                n if n.len() == 1 && n.chars().all(|c| c.is_ascii_lowercase()) => format!("key{n}"),
                n if n.len() == 1 && n.chars().all(|c| c.is_ascii_digit()) => format!("digit{n}"),
                n => n.to_string(),
            };
            if valid_key(&n) { Ok(format!("key:{n}")) } else { Err(format!("unknown key '{name}' (examples: key:w, key:space, key:shiftleft, key:f5, key:1)")) }
        }
        "mouse" | "mb" => {
            let n = match name.as_str() {
                "1" | "lmb" => "left",
                "2" | "rmb" => "right",
                "3" | "mmb" => "middle",
                n => n,
            };
            if MOUSE.contains(&n) { Ok(format!("mouse:{n}")) } else { Err(format!("unknown mouse button '{name}' (left, right, middle, back, forward)")) }
        }
        "pad" | "gamepad" | "joy" => {
            let n = match name.as_str() {
                "a" | "cross" => "south",
                "b" | "circle" => "east",
                "x" | "square" => "west",
                "y" | "triangle" => "north",
                "back" | "view" | "share" => "select",
                "menu" | "options" => "start",
                "l1" => "lb",
                "r1" => "rb",
                "l2" => "lt",
                "r2" => "rt",
                "l3" => "lstick",
                "r3" => "rstick",
                n => n,
            };
            if PAD_BUTTONS.contains(&n) || PAD_AXES.contains(&n) {
                Ok(format!("pad:{n}"))
            } else {
                Err(format!("unknown gamepad control '{name}' (south east west north lb rb lt rt select start lstick rstick up down left right, or a stick direction lx+ lx- ly+ ly- rx+ rx- ry+ ry-)"))
            }
        }
        _ => Err(format!("binding '{b}' must start with key:, mouse: or pad:")),
    }
}

/// Valid names for game-defined actions.
pub fn check_action_name(n: &str) -> Result<(), String> {
    let ok = !n.is_empty() && n.len() <= 48 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    if ok { Ok(()) } else { Err(format!("action name '{n}' must be 1-48 lower-case letters, digits or '_'")) }
}

/// What is physically held right now, by source name (`key:keyw`, `pad:south`, `pad:lx+` ...).
/// Buttons are 1.0; stick directions 0..1 after the dead zone.
#[derive(Default, Clone, Debug)]
pub struct Raw {
    pub held: HashMap<String, f32>,
    /// Pressed since the last update, even if already let go (a quick tap still counts).
    taps: HashSet<String>,
}

impl Raw {
    pub fn press(&mut self, src: impl Into<String>) {
        let s = src.into();
        self.taps.insert(s.clone());
        self.held.insert(s, 1.0);
    }
    pub fn release(&mut self, src: &str) {
        self.held.remove(src);
    }
    /// Set both directions of a stick axis from a -1..1 value, with a dead zone.
    pub fn axis(&mut self, name: &str, v: f32, deadzone: f32) {
        let v = if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
        let mag = ((v.abs() - deadzone) / (1.0 - deadzone).max(1e-3)).clamp(0.0, 1.0);
        let (pos, neg) = (format!("pad:{name}+"), format!("pad:{name}-"));
        self.held.remove(&pos);
        self.held.remove(&neg);
        if mag > 0.0 {
            self.held.insert(if v > 0.0 { pos } else { neg }, mag);
        }
    }
    pub fn clear(&mut self) {
        self.held.clear();
        self.taps.clear();
    }
}

/// The player's input preferences, stored in the settings file under `input`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InputConfig {
    /// Only actions whose bindings differ from the defaults (a game's own actions too).
    pub bindings: BTreeMap<String, Vec<String>>,
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    /// Gamepad turn speed at full stick, degrees per second.
    pub pad_look_speed: f32,
    pub deadzone: f32,
    /// Button prompts: "auto" follows the device last used; "keyboard", "xbox", "playstation" or
    /// "nintendo" always draws that style.
    pub prompts: String,
}

impl Default for InputConfig {
    fn default() -> Self {
        InputConfig { bindings: BTreeMap::new(), mouse_sensitivity: 1.0, invert_y: false, pad_look_speed: 160.0, deadzone: 0.18, prompts: "auto".into() }
    }
}

/// A connected gamepad as main.rs found it.
#[derive(Clone, Debug, Serialize)]
pub struct PadInfo {
    pub name: String,
    /// xbox, playstation or nintendo
    pub family: String,
    pub vendor_id: Option<u16>,
    pub product_id: Option<u16>,
    /// How its buttons are known: "driver" (the system's own gamepad support, e.g. Xbox pads on
    /// Windows), "sdl" (the SDL controller database, e.g. PlayStation pads on Windows) or "none".
    pub mapping: String,
}

#[derive(Clone, Debug)]
pub struct Custom {
    pub doc: String,
    pub defaults: Vec<String>,
}

#[derive(Default)]
pub struct InputMap {
    pub cfg: InputConfig,
    /// Game-defined actions (define_action). The game defines them each time it runs; what the player changed is in `cfg`.
    pub custom: BTreeMap<String, Custom>,
    /// Actions an agent holds down through `set_input {actions}`.
    pub agent_held: HashSet<String>,
    /// Action values this frame and last frame (for press / release edges).
    pub now: BTreeMap<String, f32>,
    prev: BTreeMap<String, f32>,
    /// Connected gamepads (names), filled in by main.rs.
    pub gamepads: Vec<String>,
    /// The same pads with their kind and how their buttons are known.
    pub pad_info: Vec<PadInfo>,
    /// The device the player used last (keyboard and mouse, or a kind of pad), for button prompts.
    pub device: crate::prompts::Family,
    /// The device changed since the engine last looked (it raises an `input_device` event).
    pub device_changed: bool,
    /// How far the mouse moved (counts) since a pad was last used.
    mouse_travel: f32,
    /// `padtest`: print every gamepad button and stick movement to the console.
    pub pad_echo: bool,
    /// The player changed bindings or options; main.rs writes the settings file.
    pub dirty: bool,
}

impl InputMap {
    pub fn new(cfg: InputConfig) -> Self {
        let mut m = InputMap { cfg, ..Default::default() };
        m.sanitize();
        m
    }

    /// Drop unknown actions and bad bindings from a loaded file; clamp options.
    pub fn sanitize(&mut self) -> Vec<String> {
        let mut notes = vec![];
        let mut keep = BTreeMap::new();
        for (a, bs) in std::mem::take(&mut self.cfg.bindings) {
            if !BUILTIN.iter().any(|b| b.0 == a) {
                if keep.len() >= 512 || check_action_name(&a).is_err() {
                    notes.push(format!("input: unknown action '{a}' ignored"));
                    continue;
                }
                // a game's own action: the player's choice waits here until the game defines it
                log::info!("input: bindings for '{a}' kept for the game that defines it");
            }
            let ok: Vec<String> = bs.iter().filter_map(|b| normalize(b).map_err(|e| notes.push(format!("input: {a}: {e}"))).ok()).collect();
            keep.insert(a, ok);
        }
        self.cfg.bindings = keep;
        let c = &mut self.cfg;
        c.mouse_sensitivity = if c.mouse_sensitivity.is_finite() { c.mouse_sensitivity.clamp(0.05, 10.0) } else { 1.0 };
        c.pad_look_speed = if c.pad_look_speed.is_finite() { c.pad_look_speed.clamp(10.0, 1000.0) } else { 160.0 };
        c.deadzone = if c.deadzone.is_finite() { c.deadzone.clamp(0.0, 0.9) } else { 0.18 };
        if !crate::prompts::STYLES.contains(&c.prompts.as_str()) {
            notes.push(format!("input: prompts '{}' is not one of {}", c.prompts, crate::prompts::STYLES.join(", ")));
            c.prompts = "auto".into();
        }
        notes
    }

    /// The player just used this device (a key or the mouse, or a pad of some kind).
    pub fn note_device(&mut self, d: crate::prompts::Family) {
        self.mouse_travel = 0.0;
        if self.device != d {
            self.device = d;
            self.device_changed = true;
        }
    }

    /// The mouse moved. A deliberate push (not a nudge of the desk) switches the prompts back to keyboard and mouse.
    pub fn note_mouse(&mut self, dx: f64, dy: f64) {
        if self.device.is_pad() {
            self.mouse_travel += (dx.abs() + dy.abs()) as f32;
            if self.mouse_travel > 60.0 {
                self.note_device(crate::prompts::Family::Keyboard);
            }
        }
    }

    /// The style button prompts are drawn in now: the `prompts` option, or the device last used.
    pub fn prompt_family(&self) -> crate::prompts::Family {
        crate::prompts::Family::from_name(&self.cfg.prompts).unwrap_or(self.device)
    }

    pub fn is_action(&self, a: &str) -> bool {
        BUILTIN.iter().any(|b| b.0 == a) || self.custom.contains_key(a)
    }

    pub fn defaults(&self, a: &str) -> Vec<String> {
        if let Some(b) = BUILTIN.iter().find(|b| b.0 == a) {
            return b.1.iter().map(|s| normalize(s).unwrap_or_else(|_| s.to_string())).collect();
        }
        self.custom.get(a).map(|c| c.defaults.clone()).unwrap_or_default()
    }

    /// Bindings in force for an action.
    pub fn bindings(&self, a: &str) -> Vec<String> {
        self.cfg.bindings.get(a).cloned().unwrap_or_else(|| self.defaults(a))
    }

    pub fn actions(&self) -> Vec<String> {
        BUILTIN.iter().map(|b| b.0.to_string()).chain(self.custom.keys().cloned()).collect()
    }

    /// Bind an action to these sources (replacing its bindings). An empty list unbinds it.
    pub fn bind(&mut self, action: &str, sources: &[String]) -> Result<Vec<String>, String> {
        if !self.is_action(action) {
            let all = self.actions();
            let hint = crate::settings::suggest(action, all.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("unknown action '{action}'{hint}; define_action adds a game action"));
        }
        let list = sources.iter().map(|s| normalize(s)).collect::<Result<Vec<_>, _>>()?;
        let mut dedup = vec![];
        for b in list {
            if !dedup.contains(&b) {
                dedup.push(b);
            }
        }
        if dedup == self.defaults(action) {
            self.cfg.bindings.remove(action);
        } else {
            self.cfg.bindings.insert(action.to_string(), dedup.clone());
        }
        Ok(dedup)
    }

    /// Back to the default bindings: one action, or all of them with `None`.
    pub fn reset(&mut self, action: Option<&str>) {
        match action {
            Some(a) => {
                self.cfg.bindings.remove(a);
            }
            None => self.cfg = InputConfig::default(),
        }
    }

    pub fn define(&mut self, name: &str, sources: &[String], doc: &str) -> Result<Vec<String>, String> {
        check_action_name(name)?;
        if BUILTIN.iter().any(|b| b.0 == name) {
            return Err(format!("'{name}' is a built-in action; use set_bindings to rebind it"));
        }
        if !self.custom.contains_key(name) && self.custom.len() >= 256 {
            return Err("at most 256 game actions".into());
        }
        let list = sources.iter().map(|s| normalize(s)).collect::<Result<Vec<_>, _>>()?;
        self.custom.insert(name.to_string(), Custom { doc: doc.to_string(), defaults: list.clone() });
        Ok(list)
    }

    /// Other actions already using a source (for "also bound to" warnings).
    pub fn conflicts(&self, action: &str, sources: &[String]) -> Vec<String> {
        let mut out = vec![];
        for a in self.actions() {
            if a == action {
                continue;
            }
            for b in self.bindings(&a) {
                if sources.contains(&b) {
                    out.push(format!("{b} is also bound to {a}"));
                }
            }
        }
        out
    }

    /// Actions a source triggers.
    #[cfg(test)]
    pub fn actions_for(&self, src: &str) -> Vec<String> {
        self.actions().into_iter().filter(|a| self.bindings(a).iter().any(|b| b == src)).collect()
    }

    /// Work out every action's value from what is held. Returns (pressed, released) edges.
    pub fn update(&mut self, raw: &mut Raw) -> (Vec<String>, Vec<String>) {
        self.prev = std::mem::take(&mut self.now);
        let taps = std::mem::take(&mut raw.taps);
        for a in self.actions() {
            let mut v = self.bindings(&a).iter().map(|b| raw.held.get(b).copied().unwrap_or(if taps.contains(b) { 1.0 } else { 0.0 })).fold(0.0f32, f32::max);
            if self.agent_held.contains(&a) {
                v = 1.0;
            }
            if v > 0.0 {
                self.now.insert(a, v);
            }
        }
        let pressed = self.now.keys().filter(|a| !self.prev.contains_key(*a)).cloned().collect();
        let released = self.prev.keys().filter(|a| !self.now.contains_key(*a)).cloned().collect();
        (pressed, released)
    }

    pub fn value(&self, a: &str) -> f32 {
        self.now.get(a).copied().unwrap_or(0.0)
    }
    pub fn down(&self, a: &str) -> bool {
        self.value(a) > 0.0
    }

    /// The movement part of the player's input.
    pub fn player_input(&self) -> crate::player::Input {
        let v = |a: &str| self.value(a);
        let jump = self.down("jump");
        let crouch = self.down("crouch");
        crate::player::Input {
            forward: (v("forward") - v("back")).clamp(-1.0, 1.0),
            right: (v("right") - v("left")).clamp(-1.0, 1.0),
            up: jump as i32 as f32 - crouch as i32 as f32,
            run: self.down("run") || self.down("sprint"),
            jump,
            crouch,
            sprint: self.down("sprint"),
            walk: self.down("walk"),
            aim: self.down("aim"),
        }
    }

    /// Gamepad look: (yaw, pitch) radians to turn this frame.
    pub fn look(&self, dt: f32) -> (f32, f32) {
        let r = self.cfg.pad_look_speed.to_radians() * dt;
        let x = self.value("look_right") - self.value("look_left");
        let mut y = self.value("look_up") - self.value("look_down");
        if self.cfg.invert_y {
            y = -y;
        }
        // a curve makes small stick movements precise
        (x * x.abs() * r, y * y.abs() * r * 0.7)
    }

    pub fn describe(&self) -> Value {
        let doc = |a: &str| BUILTIN.iter().find(|b| b.0 == a).map(|b| b.2.to_string()).or_else(|| self.custom.get(a).map(|c| c.doc.clone())).unwrap_or_default();
        let actions: Vec<Value> = self
            .actions()
            .iter()
            .map(|a| {
                json!({"action": a, "bindings": self.bindings(a), "default": self.defaults(a), "builtin": BUILTIN.iter().any(|b| b.0 == a),
                       "doc": doc(a), "down": self.down(a)})
            })
            .collect();
        let fam = self.prompt_family();
        let actions: Vec<Value> = actions
            .into_iter()
            .map(|mut v| {
                let a = v["action"].as_str().unwrap_or("").to_string();
                v["prompt"] = json!(crate::prompts::action_label(self, &a, fam));
                v
            })
            .collect();
        json!({"actions": actions, "mouse_sensitivity": self.cfg.mouse_sensitivity, "invert_y": self.cfg.invert_y,
               "pad_look_speed": self.cfg.pad_look_speed, "deadzone": self.cfg.deadzone, "gamepads": self.gamepads,
               "gamepad_details": self.pad_info, "device": self.device.name(), "prompts": self.cfg.prompts, "prompt_style": fam.name()})
    }
}

// ------------------------------------------------------------------ tools and console

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, num, obj, string, Tool};
    vec![
        Tool::new("get_bindings", "input", "Every input action (built-in and game-defined) with its key, mouse and gamepad bindings, whether it is held now, the button the player is shown for it (prompt), the look options, the connected gamepads and their kind (xbox, playstation, nintendo), and the device in use.")
            .returns("{actions: [{action, bindings, default, builtin, doc, down, prompt}], mouse_sensitivity, invert_y, pad_look_speed, deadzone, gamepads, gamepad_details: [{name, family, vendor_id, product_id, mapping}], device, prompts, prompt_style}")
            .run(|e, _| Ok(e.input_map.describe())),
        Tool::new("set_bindings", "input", "Rebind actions and change look options. Bindings are 'key:w', 'key:space', 'key:f5', 'mouse:left', 'pad:south' (A), 'pad:rt', 'pad:ly+' (left stick up)... An empty list unbinds. Applies at once; with save: true it is also written to the player's settings file.")
            .param(obj("bindings", "{action: [binding, ...]} for each action to change."))
            .param(num("mouse_sensitivity", "Mouse look multiplier (1 = default).").range(0.05, 10.0))
            .param(boolean("invert_y", "Invert vertical look."))
            .param(num("pad_look_speed", "Gamepad turn speed at full stick, degrees per second.").range(10.0, 1000.0))
            .param(num("deadzone", "Gamepad stick dead zone, 0..0.9.").range(0.0, 0.9))
            .param(string("prompts", "Button prompts: auto (follow the device in use, the default), keyboard, xbox, playstation or nintendo.").choices(crate::prompts::STYLES))
            .param(string("reset", "'all' or an action name: back to the defaults (applied before the other changes)."))
            .param(boolean("save", "Also write the player's settings file (default false)."))
            .returns("{actions, warnings}")
            .run(set_bindings),
        Tool::new("prompt_text", "input", "Read game UI text the way the player sees it: tokens such as {jump}, {interact}, {move} or {pad:south} become the key or button for the device in use, or for the style you pass. Example: {text: \"Press {interact} to open\", style: \"playstation\"} gives \"Press [Square] to open\".")
            .param(string("text", "Text with {action} tokens.").req())
            .param(string("style", "keyboard, xbox, playstation or nintendo (default: what the player sees now).").choices(&crate::prompts::STYLES[1..]))
            .returns("{text, style}")
            .run(|e, p| {
                let f = match p["style"].as_str() {
                    Some(s) => crate::prompts::Family::from_name(s).ok_or(format!("style must be one of {}", crate::prompts::STYLES[1..].join(", ")))?,
                    None => e.input_map.prompt_family(),
                };
                Ok(json!({"text": crate::prompts::plain(p["text"].as_str().unwrap_or(""), &e.input_map, f), "style": f.name()}))
            }),
        Tool::new("define_action", "input", "Add a game action (for example 'interact' on key:e and pad:west). Scripts read it with action_down(name) and action_value(name); agents get 'action' events when it is pressed and released; set_input {actions: [name]} holds it.")
            .param(string("name", "Lower-case letters, digits and '_'.").req())
            .param(arr("bindings", "Bindings, for example [\"key:e\", \"pad:west\"].").req())
            .param(string("doc", "What it does (shown in get_bindings)."))
            .returns("{action, bindings, warnings}")
            .run(|e, p| {
                let name = p["name"].as_str().unwrap_or("");
                let list: Vec<String> = p["bindings"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
                let b = e.input_map.define(name, &list, p["doc"].as_str().unwrap_or(""))?;
                Ok(json!({"action": name, "bindings": b, "warnings": e.input_map.conflicts(name, &b)}))
            }),
    ]
}

fn set_bindings(e: &mut crate::engine::Engine, p: &Value) -> Result<Value, String> {
    // check everything on a copy first, so a bad binding changes nothing
    let mut m = InputMap { cfg: e.input_map.cfg.clone(), custom: e.input_map.custom.clone(), ..Default::default() };
    match p["reset"].as_str() {
        Some("all") => m.reset(None),
        Some(a) if m.is_action(a) => m.reset(Some(a)),
        Some(a) => return Err(format!("reset: unknown action '{a}'")),
        None => {}
    }
    let mut warnings = vec![];
    if let Some(b) = p.get("bindings").and_then(|b| b.as_object()) {
        for (a, list) in b {
            let list: Vec<String> = match list {
                Value::String(s) => vec![s.clone()],
                Value::Array(v) => v.iter().map(|x| x.as_str().map(|s| s.to_string()).ok_or(format!("{a}: bindings must be strings"))).collect::<Result<_, _>>()?,
                _ => return Err(format!("{a}: expected a list of bindings")),
            };
            let got = m.bind(a, &list)?;
            warnings.extend(m.conflicts(a, &got));
        }
    }
    if let Some(x) = p["mouse_sensitivity"].as_f64() {
        m.cfg.mouse_sensitivity = x as f32;
    }
    if let Some(x) = p["invert_y"].as_bool() {
        m.cfg.invert_y = x;
    }
    if let Some(x) = p["pad_look_speed"].as_f64() {
        m.cfg.pad_look_speed = x as f32;
    }
    if let Some(x) = p["deadzone"].as_f64() {
        m.cfg.deadzone = x as f32;
    }
    if let Some(x) = p["prompts"].as_str() {
        if !crate::prompts::STYLES.contains(&x) {
            return Err(format!("prompts must be one of {}", crate::prompts::STYLES.join(", ")));
        }
        m.cfg.prompts = x.to_string();
    }
    e.input_map.cfg = m.cfg;
    e.input_map.custom = m.custom;
    if p["save"].as_bool() == Some(true) {
        e.input_map.dirty = true;
    }
    let mut out = e.input_map.describe();
    out["warnings"] = json!(warnings);
    Ok(out)
}

pub fn console(e: &mut crate::engine::Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "bindings" | "binds" => {
            let m = &e.input_map;
            Ok(m.actions().iter().map(|a| format!("{a:<12} {}", m.bindings(a).join(" "))).collect::<Vec<_>>().join("\n"))
        }
        "bind" => {
            let a = args.first().ok_or("usage: bind <action> <binding> [binding ...]   e.g. bind jump key:space pad:south")?;
            let list: Vec<String> = args[1..].iter().map(|s| s.to_string()).collect();
            if list.is_empty() {
                return Ok(format!("{a}: {}", e.input_map.bindings(a).join(" ")));
            }
            let got = e.input_map.bind(a, &list)?;
            let warn = e.input_map.conflicts(a, &got);
            e.input_map.dirty = true;
            Ok(std::iter::once(format!("{a}: {}", got.join(" "))).chain(warn.into_iter().map(|w| format!("note: {w}"))).collect::<Vec<_>>().join("\n"))
        }
        "unbind" => {
            let a = args.first().ok_or("usage: unbind <action>")?;
            e.input_map.bind(a, &[])?;
            e.input_map.dirty = true;
            Ok(format!("{a}: unbound"))
        }
        "resetbinds" => {
            e.input_map.reset(args.first().copied());
            e.input_map.dirty = true;
            Ok("bindings reset to the defaults".into())
        }
        "sensitivity" => {
            if let Some(a) = args.first() {
                let v: f32 = a.parse().ok().filter(|v: &f32| v.is_finite() && (0.05..=10.0).contains(v)).ok_or("sensitivity must be a number from 0.05 to 10")?;
                e.input_map.cfg.mouse_sensitivity = v;
                e.input_map.dirty = true;
            }
            Ok(format!("mouse sensitivity {}", e.input_map.cfg.mouse_sensitivity))
        }
        "prompts" => {
            if let Some(a) = args.first() {
                let a = a.to_ascii_lowercase();
                let a = if a == "auto" { a } else { crate::prompts::Family::from_name(&a).map(|f| f.name().to_string()).ok_or(format!("usage: prompts {}", crate::prompts::STYLES.join("|")))? };
                e.input_map.cfg.prompts = a;
                e.input_map.dirty = true;
            }
            Ok(format!("button prompts: {} (showing {}; last device {})", e.input_map.cfg.prompts, e.input_map.prompt_family().name(), e.input_map.device.name()))
        }
        "padtest" => {
            e.input_map.pad_echo = !e.input_map.pad_echo;
            Ok(format!("gamepad test {}: {}", if e.input_map.pad_echo { "on" } else { "off" },
                if e.input_map.pad_echo { "close the console and press buttons; open it again (` or T) to read what came in. padtest again stops" } else { "stopped" }))
        }
        "pads" | "gamepads" => {
            if e.input_map.pad_info.is_empty() {
                return Ok("no gamepad connected".into());
            }
            Ok(e.input_map.pad_info.iter().map(|p| format!("{} ({}, buttons from {}{})", p.name, p.family, p.mapping,
                p.vendor_id.map(|v| format!(", usb {v:04x}:{:04x}", p.product_id.unwrap_or(0))).unwrap_or_default())).collect::<Vec<_>>().join("\n"))
        }
        "invert" => {
            e.input_map.cfg.invert_y = !e.input_map.cfg.invert_y;
            e.input_map.dirty = true;
            Ok(format!("invert look {}", if e.input_map.cfg.invert_y { "on" } else { "off" }))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        for (a, bs, _) in BUILTIN {
            for b in *bs {
                normalize(b).unwrap_or_else(|e| panic!("{a}: {e}"));
            }
        }
    }

    #[test]
    fn normalize_accepts_friendly_names() {
        assert_eq!(normalize("w").unwrap(), "key:keyw");
        assert_eq!(normalize("key:W").unwrap(), "key:keyw");
        assert_eq!(normalize("key:keyw").unwrap(), "key:keyw");
        assert_eq!(normalize("shift").unwrap(), "key:shiftleft");
        assert_eq!(normalize("F5").unwrap(), "key:f5");
        assert_eq!(normalize("1").unwrap(), "key:digit1");
        assert_eq!(normalize("up").unwrap(), "key:arrowup");
        assert_eq!(normalize("mouse:1").unwrap(), "mouse:left");
        assert_eq!(normalize("pad:a").unwrap(), "pad:south");
        assert_eq!(normalize("pad:R2").unwrap(), "pad:rt");
        assert_eq!(normalize("pad:ly+").unwrap(), "pad:ly+");
        assert!(normalize("key:f99").is_err());
        assert!(normalize("key:qq").is_err());
        assert!(normalize("pad:z").is_err());
        assert!(normalize("wheel:up").is_err());
    }

    #[test]
    fn movement_from_keys_and_sticks() {
        let mut m = InputMap::new(InputConfig::default());
        let mut raw = Raw::default();
        raw.press("key:keyw");
        raw.press("key:shiftleft");
        let (pressed, _) = m.update(&mut raw);
        assert!(pressed.contains(&"forward".to_string()) && pressed.contains(&"run".to_string()));
        let i = m.player_input();
        assert_eq!(i.forward, 1.0);
        assert!(i.run);
        raw.clear();
        raw.axis("lx", -0.5, 0.2);
        let (_, released) = m.update(&mut raw);
        assert!(released.contains(&"forward".to_string()));
        let i = m.player_input();
        assert!(i.right < -0.3 && i.right > -0.5, "dead zone rescales: {}", i.right);
        raw.axis("lx", 0.1, 0.2);
        m.update(&mut raw);
        assert_eq!(m.player_input().right, 0.0, "inside the dead zone");
    }

    #[test]
    fn rebinding_and_reset() {
        let mut m = InputMap::new(InputConfig::default());
        m.bind("jump", &["key:j".into()]).unwrap();
        assert_eq!(m.bindings("jump"), vec!["key:keyj"]);
        assert_eq!(m.cfg.bindings.len(), 1, "only changes are stored");
        m.bind("jump", &["key:space".into(), "pad:south".into()]).unwrap();
        assert!(m.cfg.bindings.is_empty(), "binding back to the defaults stores nothing");
        assert!(m.bind("jmup", &[]).unwrap_err().contains("did you mean 'jump'"));
        m.bind("fly", &[]).unwrap();
        assert!(m.bindings("fly").is_empty());
        m.reset(Some("fly"));
        assert_eq!(m.bindings("fly"), vec!["key:keyf", "pad:north"]);
        assert!(!m.conflicts("primary", &["key:keyf".into()]).is_empty());
    }

    #[test]
    fn game_actions_and_agents() {
        let mut m = InputMap::new(InputConfig::default());
        m.define("interact", &["e".into(), "pad:x".into()], "use things").unwrap();
        assert!(m.define("jump", &[], "").is_err());
        assert!(m.define("Bad Name", &[], "").is_err());
        assert_eq!(m.actions_for("pad:west"), vec!["interact"]);
        let mut raw = Raw::default();
        raw.press("key:keye");
        let (p, _) = m.update(&mut raw);
        assert_eq!(p, vec!["interact"]);
        raw.clear();
        m.agent_held.insert("interact".into());
        let (p, r) = m.update(&mut raw);
        assert!(p.is_empty() && r.is_empty(), "held by the agent: no new edge");
        assert!(m.down("interact"));
    }

    #[test]
    fn config_file_is_sanitised() {
        let cfg: InputConfig = serde_json::from_value(json!({"bindings": {"jump": ["j", "nonsense:x"], "warp": ["k"]}, "mouse_sensitivity": 99.0})).unwrap();
        let mut m = InputMap { cfg, ..Default::default() };
        let notes = m.sanitize();
        assert_eq!(notes.len(), 1, "{notes:?}");
        // a game's own action is not known yet when the file is read: the player's key waits for it
        m.define("warp", &["key:x".into()], "").unwrap();
        assert_eq!(m.bindings("warp"), vec!["key:keyk"]);
        m.bind("warp", &["key:x".into()]).unwrap();
        assert!(!m.cfg.bindings.contains_key("warp"), "back to the game's own default");
        assert_eq!(m.bindings("jump"), vec!["key:keyj"]);
        assert_eq!(m.cfg.mouse_sensitivity, 10.0);
    }
}
