//! Button prompts: show the player which key or gamepad button does what, in the style of the
//! controller in their hands. The engine follows the last device used (keyboard and mouse, an Xbox
//! pad, a PlayStation pad or a Nintendo pad) and every prompt on screen changes with it.
//!
//! Text anywhere in the game UI may hold tokens that become button pictures:
//!
//! | Token | Shows |
//! |---|---|
//! | `{jump}`, `{interact}` | the binding of an action for the current device (Space, or A / Cross) |
//! | `{move}`, `{look}` | WASD or the left stick; the mouse or the right stick |
//! | `{key:e}`, `{pad:south}`, `{mouse:left}` | one fixed control (a pad button is drawn for the current pad) |
//!
//! `{{` writes a plain `{`. A token that names nothing is left as written.
//!
//! The pictures are built from the HUD's glyphs: key caps and pills are rounded panels with text,
//! face buttons are discs, and the PlayStation symbols, the d-pad, the mouse and the Xbox View and
//! Menu buttons are signed-distance icons drawn by `shaders/text.wgsl` (glyph `ICON`).

#![allow(clippy::too_many_arguments)]

use crate::input::InputMap;
use crate::renderer::Glyph;
use crate::uikit::{self, Font, Style};

/// The `ch` of an icon glyph (see shaders/text.wgsl); `_pad[0]` is the icon, `_pad[1]` its variant.
pub const ICON: u32 = 0xFFFF_FF03;
/// The `ch` of the navigation arrow glyph; `_pad[0]` is its angle (f32 bits, radians clockwise).
pub const ARROW: u32 = 0xFFFF_FF02;

const IC_CROSS: u32 = 1;
const IC_CIRCLE: u32 = 2;
const IC_SQUARE: u32 = 3;
const IC_TRIANGLE: u32 = 4;
const IC_DPAD: u32 = 5;
const IC_MOUSE: u32 = 6;
const IC_MENU: u32 = 7;
const IC_VIEW: u32 = 8;

/// Who the prompts are drawn for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Family {
    #[default]
    Keyboard,
    Xbox,
    PlayStation,
    Nintendo,
}

pub const STYLES: &[&str] = &["auto", "keyboard", "xbox", "playstation", "nintendo"];

impl Family {
    pub fn name(self) -> &'static str {
        match self {
            Family::Keyboard => "keyboard",
            Family::Xbox => "xbox",
            Family::PlayStation => "playstation",
            Family::Nintendo => "nintendo",
        }
    }
    pub fn from_name(s: &str) -> Option<Family> {
        Some(match s {
            "keyboard" | "kbm" | "mouse" | "pc" => Family::Keyboard,
            "xbox" | "xinput" | "generic" => Family::Xbox,
            "playstation" | "ps" | "ps4" | "ps5" | "dualsense" | "dualshock" | "sony" => Family::PlayStation,
            "nintendo" | "switch" => Family::Nintendo,
            _ => return None,
        })
    }
    pub fn is_pad(self) -> bool {
        self != Family::Keyboard
    }
}

/// Which kind of pad this is, from its USB vendor id and the name the system gives it.
/// Pads that are none of the three (8BitDo, Logitech, Steam...) use the Xbox layout and labels,
/// which is what the standard gamepad mapping follows.
pub fn pad_family(vendor: Option<u16>, name: &str) -> Family {
    match vendor {
        Some(0x054c) => return Family::PlayStation, // Sony
        Some(0x045e) => return Family::Xbox,        // Microsoft
        Some(0x057e) => return Family::Nintendo,    // Nintendo
        _ => {}
    }
    let n = name.to_ascii_lowercase();
    let has = |w: &[&str]| w.iter().any(|s| n.contains(s));
    if has(&["dualsense", "dualshock", "playstation", "ps5", "ps4", "ps3", "sony", "wireless controller"]) {
        Family::PlayStation
    } else if has(&["nintendo", "switch", "joy-con", "joycon", "pro controller"]) {
        Family::Nintendo
    } else {
        Family::Xbox
    }
}

// ------------------------------------------------------------------ names

fn key_label(k: &str) -> String {
    let named = match k {
        "space" => "Space",
        "enter" => "Enter",
        "tab" => "Tab",
        "backspace" => "Bksp",
        "escape" => "Esc",
        "backquote" => "`",
        "minus" => "-",
        "equal" => "=",
        "bracketleft" => "[",
        "bracketright" => "]",
        "backslash" => "\\",
        "semicolon" => ";",
        "quote" => "'",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "capslock" => "Caps",
        "shiftleft" => "Shift",
        "shiftright" => "R Shift",
        "controlleft" => "Ctrl",
        "controlright" => "R Ctrl",
        "altleft" => "Alt",
        "altright" => "R Alt",
        "superleft" | "superright" => "Win",
        "arrowup" => "Up",
        "arrowdown" => "Down",
        "arrowleft" => "Left",
        "arrowright" => "Right",
        "insert" => "Ins",
        "delete" => "Del",
        "home" => "Home",
        "end" => "End",
        "pageup" => "PgUp",
        "pagedown" => "PgDn",
        "numpadenter" => "Num Enter",
        "numpadadd" => "Num +",
        "numpadsubtract" => "Num -",
        "numpadmultiply" => "Num *",
        "numpaddivide" => "Num /",
        "numpaddecimal" => "Num .",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_string();
    }
    if let Some(c) = k.strip_prefix("key") {
        return c.to_ascii_uppercase();
    }
    if let Some(d) = k.strip_prefix("digit") {
        return d.to_string();
    }
    if let Some(d) = k.strip_prefix("numpad") {
        return format!("Num {d}");
    }
    k.to_ascii_uppercase()
}

/// A pad control's name on this family of pad.
fn pad_label(b: &str, f: Family) -> String {
    use Family::*;
    let s = match (b, f) {
        ("south", PlayStation) => "Cross",
        ("east", PlayStation) => "Circle",
        ("west", PlayStation) => "Square",
        ("north", PlayStation) => "Triangle",
        ("south", Nintendo) => "B",
        ("east", Nintendo) => "A",
        ("west", Nintendo) => "Y",
        ("north", Nintendo) => "X",
        ("south", _) => "A",
        ("east", _) => "B",
        ("west", _) => "X",
        ("north", _) => "Y",
        ("lb", PlayStation) => "L1",
        ("rb", PlayStation) => "R1",
        ("lt", PlayStation) => "L2",
        ("rt", PlayStation) => "R2",
        ("lb", Nintendo) => "L",
        ("rb", Nintendo) => "R",
        ("lt", Nintendo) => "ZL",
        ("rt", Nintendo) => "ZR",
        ("lb", _) => "LB",
        ("rb", _) => "RB",
        ("lt", _) => "LT",
        ("rt", _) => "RT",
        ("select", PlayStation) => "Create",
        ("start", PlayStation) => "Options",
        ("mode", PlayStation) => "PS",
        ("select", Nintendo) => "-",
        ("start", Nintendo) => "+",
        ("mode", Nintendo) => "Home",
        ("select", _) => "View",
        ("start", _) => "Menu",
        ("mode", _) => "Xbox",
        ("lstick", PlayStation) => "L3",
        ("rstick", PlayStation) => "R3",
        ("lstick", _) => "LS",
        ("rstick", _) => "RS",
        ("up", _) => "D-pad up",
        ("down", _) => "D-pad down",
        ("left", _) => "D-pad left",
        ("right", _) => "D-pad right",
        ("lx+", _) => "L stick right",
        ("lx-", _) => "L stick left",
        ("ly+", _) => "L stick up",
        ("ly-", _) => "L stick down",
        ("rx+", _) => "R stick right",
        ("rx-", _) => "R stick left",
        ("ry+", _) => "R stick up",
        ("ry-", _) => "R stick down",
        _ => b,
    };
    s.to_string()
}

/// What a binding is called, for text: `key:space` is "Space"; `pad:south` is "A" on an Xbox pad and
/// "Cross" on a PlayStation pad (a keyboard family names pad buttons the Xbox way).
pub fn label(binding: &str, f: Family) -> String {
    let pf = if f.is_pad() { f } else { Family::Xbox };
    match binding.split_once(':') {
        Some(("key", k)) => key_label(k),
        Some(("mouse", "left")) => "Left click".into(),
        Some(("mouse", "right")) => "Right click".into(),
        Some(("mouse", "middle")) => "Middle click".into(),
        Some(("mouse", "back")) => "Mouse 4".into(),
        Some(("mouse", "forward")) => "Mouse 5".into(),
        Some(("pad", b)) => pad_label(b, pf),
        _ => binding.to_string(),
    }
}

/// The bindings of an action to show to a player on this device (keys and mouse buttons, or pad
/// controls). Esc always opens the menu, so it is shown for `menu` on a keyboard.
pub fn shown(map: &InputMap, action: &str, f: Family) -> Vec<String> {
    let mut all = map.bindings(action);
    if action == "menu" && !all.iter().any(|b| b == "key:escape") {
        all.insert(0, "key:escape".into());
    }
    all.into_iter().filter(|b| b.starts_with("pad:") == f.is_pad()).collect()
}

/// An action's prompt as text: "Space", "A", "Cross"... or "(unbound)".
pub fn action_label(map: &InputMap, action: &str, f: Family) -> String {
    match badges_for(map, action, f) {
        Some(b) if !b.is_empty() => b.iter().map(|b| b.text.clone()).collect::<Vec<_>>().join(" / "),
        Some(_) => "(unbound)".into(),
        None => format!("{{{action}}}"),
    }
}

// ------------------------------------------------------------------ badges

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    /// a key cap with text
    Key(String),
    /// a key cap with an arrow (radians, clockwise from up)
    KeyArrow(f32),
    /// the mouse, with one button lit (0 left, 1 right, 2 middle, 5 none)
    Mouse(u32),
    /// a round face button: an icon or a letter, in a colour
    Face { icon: u32, letter: String, color: u32 },
    /// a shoulder button or trigger
    Shoulder(String, bool),
    /// a stick, with a label and maybe a direction arrow
    Stick(String, Option<f32>),
    /// the d-pad, one arm lit (0 up, 1 right, 2 down, 3 left, 4 none)
    Dpad(u32),
    /// a small round button with an icon (Xbox View and Menu)
    Round(u32),
    /// a pill with a word (Options, Create, PS, Home)
    Pill(String),
}

/// One button picture, and its name for text.
#[derive(Clone, Debug, PartialEq)]
pub struct Badge {
    shape: Shape,
    pub text: String,
}

const fn rgba(r: u32, g: u32, b: u32, a: u32) -> u32 {
    (a << 24) | (b << 16) | (g << 8) | r
}
const CAP: u32 = rgba(0x2b, 0x31, 0x3b, 0xf6);
const CAP_TOP: u32 = rgba(0x4a, 0x52, 0x60, 0xf6);
const CAP_LIP: u32 = rgba(0x10, 0x13, 0x18, 0xf6);
const CAP_EDGE: u32 = rgba(0xc9, 0xd1, 0xdc, 0x8c);
const DISC: u32 = rgba(0x16, 0x19, 0x1e, 0xf4);
const DISC_TOP: u32 = rgba(0x30, 0x35, 0x3e, 0xf4);
const DISC_EDGE: u32 = rgba(0x9a, 0xa0, 0xaa, 0xe0);
const WHITE: u32 = 0xffff_ffff;

fn badge(binding: &str, f: Family) -> Option<Badge> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let pf = if f.is_pad() { f } else { Family::Xbox };
    let text = label(binding, f);
    let (dev, name) = binding.split_once(':')?;
    let shape = match dev {
        "key" => match name {
            "arrowup" => Shape::KeyArrow(0.0),
            "arrowright" => Shape::KeyArrow(FRAC_PI_2),
            "arrowdown" => Shape::KeyArrow(PI),
            "arrowleft" => Shape::KeyArrow(-FRAC_PI_2),
            _ => Shape::Key(text.clone()),
        },
        "mouse" => match name {
            "left" => Shape::Mouse(0),
            "right" => Shape::Mouse(1),
            "middle" => Shape::Mouse(2),
            "back" => Shape::Key("M4".into()),
            _ => Shape::Key("M5".into()),
        },
        "pad" => {
            let face = |icon: u32, color: u32| Shape::Face { icon, letter: String::new(), color };
            let letter = |l: &str, color: u32| Shape::Face { icon: 0, letter: l.into(), color };
            match (name, pf) {
                ("south", Family::PlayStation) => face(IC_CROSS, rgba(0x86, 0xa8, 0xe8, 0xff)),
                ("east", Family::PlayStation) => face(IC_CIRCLE, rgba(0xf0, 0x68, 0x6c, 0xff)),
                ("west", Family::PlayStation) => face(IC_SQUARE, rgba(0xe0, 0x90, 0xd0, 0xff)),
                ("north", Family::PlayStation) => face(IC_TRIANGLE, rgba(0x40, 0xd0, 0xb0, 0xff)),
                ("south" | "east" | "west" | "north", Family::Nintendo) => letter(&text, WHITE),
                ("south", _) => letter("A", rgba(0x6c, 0xc0, 0x4a, 0xff)),
                ("east", _) => letter("B", rgba(0xf0, 0x50, 0x50, 0xff)),
                ("west", _) => letter("X", rgba(0x40, 0x90, 0xf0, 0xff)),
                ("north", _) => letter("Y", rgba(0xf0, 0xc0, 0x20, 0xff)),
                ("lb" | "rb", _) => Shape::Shoulder(text.clone(), false),
                ("lt" | "rt", _) => Shape::Shoulder(text.clone(), true),
                ("select", Family::Xbox) => Shape::Round(IC_VIEW),
                ("start", Family::Xbox) => Shape::Round(IC_MENU),
                ("select" | "start", Family::Nintendo) => letter(&text, WHITE),
                ("select" | "start" | "mode", _) => Shape::Pill(text.to_ascii_uppercase()),
                ("lstick" | "rstick", _) => Shape::Stick(text.clone(), None),
                ("up", _) => Shape::Dpad(0),
                ("right", _) => Shape::Dpad(1),
                ("down", _) => Shape::Dpad(2),
                ("left", _) => Shape::Dpad(3),
                (s, _) if s.len() == 3 => {
                    let side = if s.starts_with('l') { "L" } else { "R" };
                    let a = match &s[1..] {
                        "y+" => 0.0,
                        "x+" => FRAC_PI_2,
                        "y-" => PI,
                        _ => -FRAC_PI_2,
                    };
                    Shape::Stick(side.into(), Some(a))
                }
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(Badge { shape, text })
}

/// A whole stick or the d-pad, from the binding of one of its directions.
fn stick_of(b: &str) -> Option<Badge> {
    let n = b.strip_prefix("pad:")?;
    if n.starts_with('l') && n.len() == 3 {
        Some(Badge { shape: Shape::Stick("L".into(), None), text: "Left stick".into() })
    } else if n.starts_with('r') && n.len() == 3 {
        Some(Badge { shape: Shape::Stick("R".into(), None), text: "Right stick".into() })
    } else if ["up", "down", "left", "right"].contains(&n) {
        Some(Badge { shape: Shape::Dpad(4), text: "D-pad".into() })
    } else {
        None
    }
}

/// The pictures for a token: an action, `move`, `look` or a binding. None if it names nothing.
pub fn badges_for(map: &InputMap, token: &str, f: Family) -> Option<Vec<Badge>> {
    let first = |a: &str| shown(map, a, f).into_iter().next();
    match token {
        "move" => {
            let dirs: Vec<Option<String>> = ["forward", "left", "back", "right"].iter().map(|a| first(a)).collect();
            if f.is_pad() {
                return Some(dirs[0].as_deref().and_then(stick_of).map(|b| vec![b]).unwrap_or_default());
            }
            let keys: Vec<String> = dirs.iter().flatten().cloned().collect();
            if keys.len() == 4 && keys.iter().all(|k| k.starts_with("key:")) {
                let labels: Vec<String> = keys.iter().map(|k| label(k, f)).collect();
                if labels.iter().all(|l| l.chars().count() == 1) {
                    let t = labels.concat();
                    return Some(vec![Badge { shape: Shape::Key(t.clone()), text: t }]);
                }
            }
            Some(keys.iter().filter_map(|k| badge(k, f)).collect())
        }
        "look" => {
            if f.is_pad() {
                Some(first("look_right").as_deref().and_then(stick_of).map(|b| vec![b]).unwrap_or_default())
            } else {
                Some(vec![Badge { shape: Shape::Mouse(5), text: "Mouse".into() }])
            }
        }
        t if t.contains(':') => crate::input::normalize(t).ok().and_then(|b| badge(&b, f)).map(|b| vec![b]),
        a if map.is_action(a) => Some(first(a).and_then(|b| badge(&b, f)).into_iter().collect()),
        _ => None,
    }
}

/// Up to `max` pictures for an action on this device (one for `move` and `look`), for lists such
/// as the controls screen. Empty when the action has nothing on this device.
pub fn badges_of(map: &InputMap, action: &str, f: Family, max: usize) -> Vec<Badge> {
    if action == "move" || action == "look" {
        return badges_for(map, action, f).unwrap_or_default();
    }
    shown(map, action, f).iter().filter_map(|b| badge(b, f)).take(max).collect()
}

impl Badge {
    /// Width when drawn `h` pixels tall.
    pub fn width(&self, h: f32) -> f32 {
        let tw = |t: &str, size: f32| uikit::width(t, Font::Sans, size);
        match &self.shape {
            Shape::Key(t) => (tw(t, h * KEY_TEXT) + h * 0.62).round().max(h),
            Shape::Shoulder(t, _) => (tw(t, h * 0.56) + h * 0.7).round().max(h * 1.4),
            Shape::Pill(t) => (tw(t, h * 0.5) + h * 0.8).round(),
            Shape::Mouse(_) => h * 0.8,
            _ => h,
        }
    }

    /// Draw with the top-left corner at (x, y), `h` pixels tall. Returns the width.
    pub fn draw(&self, x: f32, y: f32, h: f32, out: &mut Vec<Glyph>) -> f32 {
        let w = self.width(h);
        let edge = (h * 0.07).max(1.0);
        match &self.shape {
            Shape::Key(t) => {
                key_cap(out, x, y, w, h, edge);
                centred_text(out, x, y - h * 0.03, w, h, h * KEY_TEXT, t, WHITE);
            }
            Shape::KeyArrow(a) => {
                key_cap(out, x, y, w, h, edge);
                let s = h * 0.5;
                out.push(Glyph { pos: [x + (w - s) * 0.5, y + (h - s) * 0.5 - h * 0.03], size: [s, s], ch: ARROW, color: WHITE, _pad: [a.to_bits(), 0] });
            }
            Shape::Mouse(v) => icon(out, x, y, w, h, IC_MOUSE, *v, WHITE),
            Shape::Face { icon: ic, letter, color } => {
                disc(out, x, y, h, h, h * 0.5, edge);
                if *ic != 0 {
                    let s = h * 0.7;
                    icon(out, x + (h - s) * 0.5, y + (h - s) * 0.5, s, s, *ic, 0, *color);
                } else {
                    centred_text(out, x, y, h, h, h * 0.66, letter, *color);
                }
            }
            Shape::Shoulder(t, trigger) => {
                let r = if *trigger { h * 0.45 } else { h * 0.22 };
                disc(out, x, y, w, h, r, edge);
                centred_text(out, x, y, w, h, h * 0.56, t, WHITE);
            }
            Shape::Stick(t, dir) => {
                rect(out, x, y, h, h, h * 0.5, 0.0, DISC);
                rect(out, x, y, h, h, h * 0.5, edge * 1.6, CAP_EDGE);
                // one letter (L, R) big, two (L3, LS) smaller so they fit in the ring
                let tc = h * if t.chars().count() > 1 || dir.is_some() { 0.42 } else { 0.52 };
                // (with an arrow the letter makes way for it)
                let (ox, oy) = dir.map_or((0.0, 0.0), |a| (-a.sin() * h * 0.13, a.cos() * h * 0.13));
                centred_text(out, x + ox, y + oy, h, h, tc, t, WHITE);
                if let Some(a) = dir {
                    // a small arrow just inside the rim, pointing the way the stick is pushed
                    let s = h * 0.36;
                    let (cx, cy) = (x + h * 0.5 + a.sin() * h * 0.25, y + h * 0.5 - a.cos() * h * 0.25);
                    out.push(Glyph { pos: [cx - s * 0.5, cy - s * 0.5], size: [s, s], ch: ARROW, color: rgba(0xf0, 0xc0, 0x20, 0xff), _pad: [a.to_bits(), 0] });
                }
            }
            Shape::Dpad(v) => {
                rect(out, x, y, h, h, h * 0.2, 0.0, DISC);
                let s = h * 0.82;
                icon(out, x + (h - s) * 0.5, y + (h - s) * 0.5, s, s, IC_DPAD, *v, WHITE);
            }
            Shape::Round(ic) => {
                disc(out, x, y, h, h, h * 0.5, edge);
                let s = h * 0.58;
                icon(out, x + (h - s) * 0.5, y + (h - s) * 0.5, s, s, *ic, 0, WHITE);
            }
            Shape::Pill(t) => {
                disc(out, x, y, w, h, h * 0.5, edge);
                centred_text(out, x, y, w, h, h * 0.5, t, WHITE);
            }
        }
        w
    }
}

/// Font size of a key's label, as a share of the key's height.
const KEY_TEXT: f32 = 0.6;

fn rect(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, ring: f32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: 0, color, _pad: [radius.max(0.01).to_bits(), ring.to_bits()] });
}

/// A keyboard key: a raised cap with a darker lip under it, lit from above.
fn key_cap(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, edge: f32) {
    let r = h * 0.22;
    rect(out, x, y, w, h, r, 0.0, CAP_LIP);
    let lip = (h * 0.09).max(1.0);
    uikit::gradient(out, x, y, w, h - lip, r, CAP_TOP, CAP);
    rect(out, x, y, w, h - lip, r, edge, CAP_EDGE);
}

/// A pad button: a dark body lit from above, with a rim.
fn disc(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, r: f32, edge: f32) {
    uikit::gradient(out, x, y, w, h, r, DISC_TOP, DISC);
    rect(out, x, y, w, h, r, edge, DISC_EDGE);
}

fn icon(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, id: u32, var: u32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: ICON, color, _pad: [id, var] });
}

/// Bold text of font size `size`, centred in a box.
fn centred_text(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, size: f32, t: &str, color: u32) {
    uikit::text_centre(out, x + w * 0.5, y + h * 0.5, t, Style::new(Font::Sans, size, color).bold(0.3));
}

// ------------------------------------------------------------------ text with tokens

/// A run of plain text or a group of button pictures.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Text(String),
    Badges(Vec<Badge>),
}

/// Split a line into text and button pictures.
pub fn parse(line: &str, map: &InputMap, f: Family) -> Vec<Seg> {
    let mut out = vec![];
    let mut text = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('{') {
        text.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(a) = after.strip_prefix('{') {
            text.push('{');
            rest = a;
            continue;
        }
        let tok = after.find('}').map(|j| (&after[..j], &after[j + 1..]));
        match tok.and_then(|(t, r)| (t.len() <= 64).then_some((t, r))).and_then(|(t, r)| badges_for(map, t.trim(), f).map(|b| (b, r))) {
            Some((b, r)) => {
                if !text.is_empty() {
                    out.push(Seg::Text(std::mem::take(&mut text)));
                }
                if b.is_empty() {
                    out.push(Seg::Text("(unbound)".into()));
                } else {
                    out.push(Seg::Badges(b));
                }
                rest = r;
            }
            None => {
                text.push('{');
                rest = after;
            }
        }
    }
    text.push_str(rest);
    if !text.is_empty() {
        out.push(Seg::Text(text));
    }
    out
}

/// Whether a line has any button pictures (it then needs a taller line).
pub fn has_badges(segs: &[Seg]) -> bool {
    segs.iter().any(|s| matches!(s, Seg::Badges(_)))
}

/// Font size of text whose layout unit is `cw` (the capitals come out about `cw` tall).
pub fn text_size(cw: f32) -> f32 {
    cw * 1.3
}

/// How tall the button pictures are next to text `cw` pixels high.
pub fn badge_height(cw: f32) -> f32 {
    (cw * 1.7).round()
}

/// Width of a line of segments.
pub fn width(segs: &[Seg], cw: f32) -> f32 {
    let bh = badge_height(cw);
    segs.iter()
        .map(|s| match s {
            Seg::Text(t) => uikit::width(t, Font::Sans, text_size(cw)),
            Seg::Badges(b) => b.iter().map(|b| b.width(bh)).sum::<f32>() + (b.len().saturating_sub(1)) as f32 * cw * 0.3,
        })
        .sum()
}

/// Draw a line of segments. `y` is the top of the line, `line_h` its height; text and pictures are
/// centred on it. `smooth` draws the text a little bolder, `shadow` puts a soft halo of that colour behind it. Returns the width.
pub fn draw(segs: &[Seg], x: f32, y: f32, line_h: f32, cw: f32, color: u32, smooth: bool, shadow: Option<u32>, out: &mut Vec<Glyph>) -> f32 {
    let bh = badge_height(cw);
    let mut cx = x;
    for s in segs {
        match s {
            Seg::Text(t) => {
                let mut st = Style::new(Font::Sans, text_size(cw), color).bold(if smooth { 0.35 } else { 0.0 });
                if let Some(sc) = shadow {
                    st = st.halo(sc);
                }
                cx += uikit::text_mid(out, cx, y + line_h * 0.5, t, st);
            }
            Seg::Badges(list) => {
                for (i, b) in list.iter().enumerate() {
                    if i > 0 {
                        cx += cw * 0.3;
                    }
                    cx += b.draw(cx, y + (line_h - bh) * 0.5, bh, out);
                }
            }
        }
    }
    cx - x
}

/// The text with every token replaced by its name in brackets, for places that only show text
/// (the console, logs, `action_label`): "Press {jump}" -> "Press [Space]" or "Press [Cross]".
pub fn plain(line: &str, map: &InputMap, f: Family) -> String {
    parse(line, map, f)
        .into_iter()
        .map(|s| match s {
            Seg::Text(t) => t,
            Seg::Badges(b) => format!("[{}]", b.iter().map(|b| b.text.clone()).collect::<Vec<_>>().join(" ")),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::{InputConfig, InputMap};

    fn map() -> InputMap {
        InputMap::new(InputConfig::default())
    }

    #[test]
    fn families_from_vendor_and_name() {
        assert_eq!(pad_family(Some(0x054c), "Wireless Controller"), Family::PlayStation);
        assert_eq!(pad_family(Some(0x045e), "Xbox Wireless Controller"), Family::Xbox);
        assert_eq!(pad_family(Some(0x057e), "Pro Controller"), Family::Nintendo);
        assert_eq!(pad_family(None, "DualSense Wireless Controller"), Family::PlayStation);
        assert_eq!(pad_family(None, "Sony Interactive Entertainment Wireless Controller"), Family::PlayStation);
        assert_eq!(pad_family(Some(0x2dc8), "8BitDo Pro 2"), Family::Xbox, "others use the Xbox layout");
        assert_eq!(pad_family(None, "Xbox Controller"), Family::Xbox);
    }

    #[test]
    fn labels_follow_the_pad() {
        assert_eq!(label("pad:south", Family::Xbox), "A");
        assert_eq!(label("pad:south", Family::PlayStation), "Cross");
        assert_eq!(label("pad:south", Family::Nintendo), "B");
        assert_eq!(label("pad:rt", Family::PlayStation), "R2");
        assert_eq!(label("pad:start", Family::PlayStation), "Options");
        assert_eq!(label("pad:select", Family::Xbox), "View");
        assert_eq!(label("key:space", Family::Keyboard), "Space");
        assert_eq!(label("key:keye", Family::Keyboard), "E");
        assert_eq!(label("key:digit1", Family::Keyboard), "1");
        assert_eq!(label("key:f5", Family::Keyboard), "F5");
        assert_eq!(label("mouse:left", Family::Keyboard), "Left click");
    }

    #[test]
    fn tokens_become_prompts_for_the_device() {
        let m = map();
        assert_eq!(plain("Press {jump} to jump", &m, Family::Keyboard), "Press [Space] to jump");
        assert_eq!(plain("Press {jump} to jump", &m, Family::Xbox), "Press [A] to jump");
        assert_eq!(plain("Press {jump} to jump", &m, Family::PlayStation), "Press [Cross] to jump");
        assert_eq!(plain("{move} to walk, {look} to look", &m, Family::Keyboard), "[WASD] to walk, [Mouse] to look");
        assert_eq!(plain("{move} to walk, {look} to look", &m, Family::PlayStation), "[Left stick] to walk, [Right stick] to look");
        assert_eq!(plain("{menu} pause", &m, Family::Keyboard), "[Esc] pause");
        assert_eq!(plain("{menu} pause", &m, Family::PlayStation), "[Options] pause");
        assert_eq!(plain("{primary} chop", &m, Family::Keyboard), "[Left click] chop");
        assert_eq!(plain("{key:e} or {pad:west}", &m, Family::PlayStation), "[E] or [Square]");
        // not tokens: left as written
        assert_eq!(plain("{nothing} {{jump} {", &m, Family::Xbox), "{nothing} {jump} {");
        // no gamepad binding: says so
        assert_eq!(plain("{noclip}", &m, Family::Xbox), "(unbound)");
    }

    #[test]
    fn the_last_device_used_wins() {
        let mut m = map();
        assert_eq!(m.prompt_family(), Family::Keyboard);
        m.note_device(Family::PlayStation);
        assert_eq!(m.prompt_family(), Family::PlayStation);
        assert!(m.device_changed);
        m.note_mouse(3.0, 2.0);
        assert_eq!(m.prompt_family(), Family::PlayStation, "a nudge of the mouse does not switch");
        m.note_mouse(50.0, 30.0);
        assert_eq!(m.prompt_family(), Family::Keyboard);
        m.cfg.prompts = "xbox".into();
        assert_eq!(m.prompt_family(), Family::Xbox, "a fixed style wins");
    }

    #[test]
    fn game_actions_and_rebinding_show_up() {
        let mut m = map();
        m.define("interact", &["key:e".into(), "pad:west".into()], "").unwrap();
        assert_eq!(action_label(&m, "interact", Family::Keyboard), "E");
        assert_eq!(action_label(&m, "interact", Family::PlayStation), "Square");
        m.bind("jump", &["key:j".into(), "pad:north".into()]).unwrap();
        assert_eq!(plain("{jump}", &m, Family::Xbox), "[Y]");
        assert_eq!(plain("{jump}", &m, Family::Keyboard), "[J]");
    }

    #[test]
    fn drawing_stays_in_its_box() {
        let m = map();
        for f in [Family::Keyboard, Family::Xbox, Family::PlayStation, Family::Nintendo] {
            for a in m.actions() {
                for b in badges_for(&m, &a, f).unwrap() {
                    let mut g = vec![];
                    let w = b.draw(10.0, 20.0, 32.0, &mut g);
                    assert!(w >= 25.0 && (w - b.width(32.0)).abs() < 0.01, "{a} {f:?}");
                    // (a letter's quad is its whole atlas cell, which is larger than the letter)
                    for gl in g.iter().filter(|gl| !crate::uikit::CHARS.contains(&gl.ch)) {
                        assert!(gl.pos[0] >= 9.9 && gl.pos[0] + gl.size[0] <= 10.0 + w + 0.1, "{a} {f:?} {gl:?}");
                        assert!(gl.pos[1] >= 19.9 && gl.pos[1] + gl.size[1] <= 52.1, "{a} {f:?} {gl:?}");
                    }
                }
            }
        }
        let segs = parse("Press {jump} now", &m, Family::PlayStation);
        let mut g = vec![];
        let w = draw(&segs, 0.0, 0.0, 40.0, 16.0, WHITE, true, None, &mut g);
        assert!((w - width(&segs, 16.0)).abs() < 0.01);
    }
}
