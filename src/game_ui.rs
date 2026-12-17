//! Game UI: text, panels, bars and toasts that a game (its scripts) or an agent
//! puts on screen, anchored to the window's corners, edges or centre so they
//! stay in place at any resolution. Drawn with the HUD's glyph renderer, under
//! the engine's own HUD, console and menu, and included in screenshots.

use crate::engine::Engine;
use crate::renderer::Glyph;
use crate::uikit;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ANCHORS: &[&str] = &["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];
pub const KINDS: &[&str] = &["text", "panel", "bar"];
const MAX_WIDGETS: usize = 512;
const MAX_TEXT: usize = 2000;
/// Glyphs the game UI may use per frame; the renderer holds 16384 and the HUD needs the rest.
const MAX_GLYPHS_UI: usize = 8192;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Widget {
    pub kind: String,
    pub anchor: String,
    /// Pixels from the anchor at 1080p (scaled with the window), +x right, +y down.
    pub offset: [f32; 2],
    /// Panel and bar size at 1080p; text sizes itself.
    pub size: [f32; 2],
    pub text: String,
    pub color: String,
    pub background: String,
    /// Text size multiplier.
    pub scale: f32,
    pub value: f32,
    pub max: f32,
    pub visible: bool,
    /// Seconds left before it disappears by itself (0 = stays).
    pub seconds: f32,
    /// Draw order: higher on top.
    pub layer: i32,
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            kind: "text".into(),
            anchor: "top_left".into(),
            offset: [20.0, 20.0],
            size: [300.0, 24.0],
            text: String::new(),
            color: "#ffffff".into(),
            background: String::new(),
            scale: 1.0,
            value: 0.0,
            max: 1.0,
            visible: true,
            seconds: 0.0,
            layer: 0,
        }
    }
}

/// Seconds over which a timed widget fades away at the end of its time.
const FADE_OUT: f32 = 0.35;

#[derive(Default)]
pub struct GameUi {
    pub widgets: BTreeMap<String, Widget>,
    toast_n: u32,
}

/// "#rgb", "#rrggbb", "#rrggbbaa" -> 0xAABBGGRR as the glyph shader wants it.
pub fn color(s: &str) -> Result<u32, String> {
    let h = s.trim().trim_start_matches('#');
    let bad = || format!("colour '{s}' must be #rgb, #rrggbb or #rrggbbaa");
    let hx = |i: usize, n: usize| u32::from_str_radix(&h[i..i + n], 16).map_err(|_| bad());
    let (r, g, b, a) = match h.len() {
        3 => (hx(0, 1)? * 17, hx(1, 1)? * 17, hx(2, 1)? * 17, 255),
        6 => (hx(0, 2)?, hx(2, 2)?, hx(4, 2)?, 255),
        8 => (hx(0, 2)?, hx(2, 2)?, hx(4, 2)?, hx(6, 2)?),
        _ => return Err(bad()),
    };
    Ok((a << 24) | (b << 16) | (g << 8) | r)
}

fn check(w: &Widget) -> Result<(), String> {
    if !KINDS.contains(&w.kind.as_str()) {
        return Err(format!("kind must be one of {}", KINDS.join(", ")));
    }
    if !ANCHORS.contains(&w.anchor.as_str()) {
        let hint = crate::settings::suggest(&w.anchor, ANCHORS.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        return Err(format!("anchor '{}' is not one of {}{hint}", w.anchor, ANCHORS.join(", ")));
    }
    color(&w.color)?;
    if !w.background.is_empty() {
        color(&w.background)?;
    }
    if w.text.len() > MAX_TEXT {
        return Err(format!("text is longer than {MAX_TEXT} characters"));
    }
    let finite = w.offset.iter().chain(w.size.iter()).chain([w.scale, w.value, w.max, w.seconds].iter()).all(|v| v.is_finite());
    if !finite {
        return Err("numbers must be finite".into());
    }
    if !(0.25..=8.0).contains(&w.scale) {
        return Err("scale must be between 0.25 and 8".into());
    }
    Ok(())
}

/// Merge the given fields into a widget (unknown fields are refused).
fn merge(w: &mut Widget, p: &Value) -> Result<(), String> {
    let mut v = serde_json::to_value(&*w).map_err(|e| e.to_string())?;
    let obj = p.as_object().ok_or("expected an object")?;
    for (k, val) in obj {
        if k == "id" {
            continue;
        }
        if v.get(k).is_none() {
            let keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
            let hint = crate::settings::suggest(k, keys.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("unknown widget field '{k}'{hint}"));
        }
        v[k] = val.clone();
    }
    let nw: Widget = serde_json::from_value(v).map_err(|e| format!("widget: {e}"))?;
    check(&nw)?;
    *w = nw;
    Ok(())
}

fn check_id(id: &str) -> Result<(), String> {
    let ok = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.');
    if ok { Ok(()) } else { Err(format!("widget id '{id}' must be 1-64 letters, digits, '_', '-' or '.'")) }
}

impl GameUi {
    /// Create or replace a widget.
    pub fn show(&mut self, id: &str, p: &Value) -> Result<(), String> {
        check_id(id)?;
        if !self.widgets.contains_key(id) && self.widgets.len() >= MAX_WIDGETS {
            return Err(format!("at most {MAX_WIDGETS} widgets"));
        }
        let mut w = Widget::default();
        merge(&mut w, p)?;
        self.widgets.insert(id.to_string(), w);
        Ok(())
    }

    /// Change some fields of an existing widget.
    pub fn update(&mut self, id: &str, p: &Value) -> Result<(), String> {
        let w = self.widgets.get_mut(id).ok_or_else(|| format!("no widget '{id}' (ui_list shows them)"))?;
        let mut copy = w.clone();
        merge(&mut copy, p)?;
        *w = copy;
        Ok(())
    }

    pub fn toast(&mut self, text: &str, seconds: f32) -> Result<String, String> {
        // stack toasts upwards from the bottom centre
        self.toast_n = self.toast_n.wrapping_add(1);
        let id = format!("toast.{}", self.toast_n);
        let live = self.widgets.keys().filter(|k| k.starts_with("toast.")).count() as f32;
        self.show(&id, &json!({"kind": "text", "anchor": "bottom", "offset": [0.0, -120.0 - live * 44.0], "text": text, "background": "#0c1118d8", "seconds": seconds.max(0.1), "layer": 100}))?;
        Ok(id)
    }

    pub fn tick(&mut self, dt: f32) {
        let mut gone = vec![];
        for (id, w) in self.widgets.iter_mut() {
            if w.seconds > 0.0 {
                w.seconds -= dt;
                if w.seconds <= 0.0 {
                    gone.push(id.clone());
                }
            }
        }
        for id in gone {
            self.widgets.remove(&id);
        }
    }

    /// Glyphs for every visible widget. Tokens such as `{jump}` in their text become button
    /// pictures for the device the player is using (see prompts.rs).
    pub fn glyphs(&self, width: u32, height: u32, input: &crate::input::InputMap, out: &mut Vec<Glyph>) {
        let k = height as f32 / 1080.0;
        let fam = input.prompt_family();
        let start = out.len();
        let mut list: Vec<&Widget> = self.widgets.values().filter(|w| w.visible).collect();
        list.sort_by_key(|w| w.layer);
        for w in list {
            let first = out.len();
            let cw = (crate::ui::text_scale(height) * 8.0 * w.scale).round().max(4.0);
            let lh = cw * 1.25;
            let lines: Vec<Vec<crate::prompts::Seg>> = w.text.lines().map(|l| crate::prompts::parse(l, input, fam)).collect();
            // a line with button pictures is taller
            let line_h: Vec<f32> = lines.iter().map(|l| if crate::prompts::has_badges(l) { lh.max(crate::prompts::badge_height(cw) + cw * 0.3) } else { lh }).collect();
            let text_w = lines.iter().map(|l| crate::prompts::width(l, cw)).fold(0.0f32, f32::max);
            let text_h = line_h.iter().sum::<f32>();
            let pad = cw * 0.5;
            let pad_x = if w.kind == "text" && !w.background.is_empty() { cw * 0.8 } else { pad };
            let (bw, bh) = match w.kind.as_str() {
                "text" => (text_w + pad_x * 2.0, text_h + pad * 2.0 - (lh - cw)),
                // a bar keeps its size; a panel grows to fit its text
                "bar" => (w.size[0] * k, w.size[1] * k),
                _ => ((w.size[0] * k).max(text_w + pad * 2.0), (w.size[1] * k).max(text_h + pad * 2.0)),
            };
            let (ax, ay) = match w.anchor.as_str() {
                "top_left" => (0.0, 0.0),
                "top" => (0.5, 0.0),
                "top_right" => (1.0, 0.0),
                "left" => (0.0, 0.5),
                "center" => (0.5, 0.5),
                "right" => (1.0, 0.5),
                "bottom_left" => (0.0, 1.0),
                "bottom" => (0.5, 1.0),
                _ => (1.0, 1.0),
            };
            // the anchor point of the box sits on the anchor point of the window
            let x = width as f32 * ax - bw * ax + w.offset[0] * k;
            let y = height as f32 * ay - bh * ay + w.offset[1] * k;
            let fg = color(&w.color).unwrap_or(0xffff_ffff);
            // rounded corners, a hairline edge, and bars filled with a gentle top-to-bottom shade
            let radius = if w.kind == "bar" { bh * 0.32 } else { (cw * 0.6).min(bh * 0.5) };
            let edge = (height as f32 / 1080.0).max(1.0);
            if !w.background.is_empty() {
                out.push(Glyph { pos: [x, y], size: [bw, bh], ch: 0, color: color(&w.background).unwrap_or(0), _pad: [radius.to_bits(), 0f32.to_bits()] });
                if w.kind != "bar" {
                    uikit::ring(out, x, y, bw, bh, radius, edge, 0x1cff_ffff);
                }
            }
            if w.kind == "bar" {
                let f = if w.max > 0.0 { (w.value / w.max).clamp(0.0, 1.0) } else { 0.0 };
                if w.background.is_empty() {
                    out.push(Glyph { pos: [x, y], size: [bw, bh], ch: 0, color: 0x9010_0c08, _pad: [radius.to_bits(), 0f32.to_bits()] });
                }
                let inset = (bh * 0.12).max(1.0);
                let (fw, fh) = (((bw - inset * 2.0) * f).max(0.0), bh - inset * 2.0);
                out.push(Glyph { pos: [x + inset, y + inset], size: [fw, fh], ch: uikit::CH_GRADIENT, color: lighten(fg, 0.28), _pad: [(radius - inset).max(0.0).to_bits(), fg] });
                uikit::ring(out, x, y, bw, bh, radius, edge, 0x30ff_ffff);
            }
            let (tx, ty) = match w.kind.as_str() {
                "text" => (x + pad_x, y + pad),
                // a bar's label sits inside it, a panel's at its top-left
                "bar" => (x + pad, y + (bh - cw) * 0.5),
                _ => (x + pad, y + pad),
            };
            let tcol = if w.kind == "bar" { 0xffff_ffff } else { fg };
            // a bar's label, and text with nothing behind it, get a soft dark halo: readable on anything
            let shadow = (w.kind == "bar" || w.background.is_empty()).then_some(uikit::theme::HALO);
            let mut ly = ty - (lh - cw) * 0.5;
            for (line, h) in lines.iter().zip(&line_h) {
                crate::prompts::draw(line, tx, ly, *h, cw, tcol, w.kind == "bar", shadow, out);
                ly += h;
            }
            // something on a timer (a toast) fades and sinks a little as it goes
            if w.seconds > 0.0 && w.seconds < FADE_OUT {
                let t = uikit::ease(w.seconds / FADE_OUT);
                uikit::fade(&mut out[first..], t, 0.0, (1.0 - t) * cw * 0.6);
            }
        }
        // leave room for the engine's own HUD in the glyph buffer
        out.truncate(start + MAX_GLYPHS_UI);
    }
}

// ------------------------------------------------------------------ tools

/// A colour moved `t` of the way to white (alpha kept).
fn lighten(c: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let v = ((c >> shift) & 0xff) as f32;
        ((v + (255.0 - v) * t) as u32).min(255) << shift
    };
    (c & 0xff00_0000) | ch(16) | ch(8) | ch(0)
}

fn id_of(p: &Value) -> Result<String, String> {
    p["id"].as_str().map(|s| s.to_string()).ok_or("id required".into())
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{boolean, int, num, string, Tool};
    let fields = |t: Tool| {
        t.param(string("kind", "text (default), panel or bar.").choices(KINDS))
            .param(string("anchor", "Where it sits: top_left (default), top, top_right, left, center, right, bottom_left, bottom, bottom_right.").choices(ANCHORS))
            .param(crate::tools::vec2("offset", "Pixels from the anchor at 1080p (scaled with the window); +x right, +y down. Default [20, 20]."))
            .param(crate::tools::vec2("size", "Width and height of a panel or bar at 1080p. Text sizes itself."))
            .param(string("text", "Text (several lines with \\n). On a bar it is the label."))
            .param(string("color", "Text colour, or a bar's fill: #rgb, #rrggbb or #rrggbbaa."))
            .param(string("background", "Box colour behind it (#rrggbbaa for see-through); empty = none."))
            .param(num("scale", "Text size, 0.25..8 (1 = the HUD's).").range(0.25, 8.0))
            .param(num("value", "Bar: current value."))
            .param(num("max", "Bar: full value (default 1)."))
            .param(boolean("visible", "Shown (default true)."))
            .param(num("seconds", "Disappear after this many seconds (0 = stay).").range(0.0, 86_400.0))
            .param(int("layer", "Draw order; higher is on top.").range(-1000.0, 1000.0))
    };
    vec![
        fields(Tool::new("ui_show", "game ui", "Put a widget on screen (or replace one): text, a panel or a bar, anchored to a corner, edge or the centre so it stays put at any window size. Shown in the game window and in screenshots, under the engine's HUD and menus. Example: {id: \"health\", kind: \"bar\", anchor: \"bottom_left\", offset: [20, -20], size: [300, 24], value: 80, max: 100, text: \"Health\", color: \"#d03030\"}.")
            .param(string("id", "Your name for it (letters, digits, '_', '-', '.').").req()))
        .returns("{id}")
        .run(|e, p| {
            let id = id_of(p)?;
            e.game_ui.show(&id, p)?;
            Ok(json!({"id": id}))
        }),
        fields(Tool::new("ui_update", "game ui", "Change some fields of a widget, for example {id: \"health\", value: 55} or {id: \"quest\", text: \"Find the well\"}.")
            .param(string("id", "The widget.").req()))
        .returns("{id}")
        .run(|e, p| {
            let id = id_of(p)?;
            e.game_ui.update(&id, p)?;
            Ok(json!({"id": id}))
        }),
        Tool::new("ui_remove", "game ui", "Remove a widget, every widget whose id starts with a prefix, or all of them.")
            .param(string("id", "The widget."))
            .param(string("prefix", "Remove every widget whose id starts with this."))
            .param(boolean("all", "Remove every widget."))
            .returns("{removed}")
            .run(|e, p| {
                let before = e.game_ui.widgets.len();
                if p["all"].as_bool() == Some(true) {
                    e.game_ui.widgets.clear();
                } else if let Some(pre) = p["prefix"].as_str() {
                    e.game_ui.widgets.retain(|k, _| !k.starts_with(pre));
                } else {
                    let id = id_of(p).map_err(|_| "pass id, prefix or all".to_string())?;
                    e.game_ui.widgets.remove(&id).ok_or_else(|| format!("no widget '{id}'"))?;
                }
                Ok(json!({"removed": before - e.game_ui.widgets.len()}))
            }),
        Tool::new("ui_toast", "game ui", "Show a short message at the bottom of the screen that goes away by itself; several stack up.")
            .param(string("text", "The message.").req())
            .param(num("seconds", "How long (default 3).").range(0.1, 600.0))
            .returns("{id}")
            .run(|e, p| {
                let id = e.game_ui.toast(p["text"].as_str().unwrap_or(""), p["seconds"].as_f64().unwrap_or(3.0) as f32)?;
                Ok(json!({"id": id}))
            }),
        Tool::new("ui_list", "game ui", "Every widget on screen with all its fields.")
            .returns("{id: {kind, anchor, offset, size, text, color, background, scale, value, max, visible, seconds, layer}}")
            .run(|e, _| Ok(serde_json::to_value(&e.game_ui.widgets).unwrap_or_default())),
    ]
}

/// Widgets scripts asked for, carried out after the scripts ran.
pub fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().ui_requests);
    for (what, id, p) in reqs {
        let r = match what.as_str() {
            "show" => e.game_ui.show(&id, &p),
            "update" => {
                if e.game_ui.widgets.contains_key(&id) {
                    e.game_ui.update(&id, &p)
                } else {
                    e.game_ui.show(&id, &p)
                }
            }
            "remove" => {
                e.game_ui.widgets.remove(&id);
                Ok(())
            }
            // a prompt: created at the bottom centre the first time, then only its text changes
            "prompt" => {
                if e.game_ui.widgets.contains_key(&id) {
                    e.game_ui.update(&id, &p)
                } else {
                    let mut q = json!({"kind": "text", "anchor": "bottom", "offset": [0.0, -200.0], "background": "#000000a0", "layer": 50});
                    q["text"] = p["text"].clone();
                    e.game_ui.show(&id, &q)
                }
            }
            "toast" => e.game_ui.toast(p["text"].as_str().unwrap_or(""), p["seconds"].as_f64().unwrap_or(3.0) as f32).map(|_| ()),
            _ => Ok(()),
        };
        if let Err(err) = r {
            e.console.print(format!("ui ({id}): {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours() {
        assert_eq!(color("#ff0000").unwrap(), 0xff00_00ff);
        assert_eq!(color("#00ff0080").unwrap(), 0x8000_ff00);
        assert_eq!(color("#fff").unwrap(), 0xffff_ffff);
        assert!(color("red").is_err());
    }

    #[test]
    fn show_update_validate() {
        let mut ui = GameUi::default();
        ui.show("hp", &json!({"kind": "bar", "anchor": "bottom_left", "value": 5, "max": 10})).unwrap();
        ui.update("hp", &json!({"value": 7})).unwrap();
        assert_eq!(ui.widgets["hp"].value, 7.0);
        assert_eq!(ui.widgets["hp"].anchor, "bottom_left", "untouched fields stay");
        assert!(ui.update("hp", &json!({"anchr": "top"})).unwrap_err().contains("did you mean 'anchor'"));
        assert!(ui.update("hp", &json!({"anchor": "middle"})).is_err());
        assert!(ui.update("hp", &json!({"color": "blue"})).is_err());
        assert_eq!(ui.widgets["hp"].value, 7.0, "a failed update changes nothing");
        assert!(ui.show("bad id!", &json!({})).is_err());
        assert!(ui.update("nope", &json!({})).is_err());
    }

    #[test]
    fn toasts_expire() {
        let mut ui = GameUi::default();
        ui.toast("saved", 1.0).unwrap();
        ui.toast("again", 5.0).unwrap();
        assert_eq!(ui.widgets.len(), 2);
        ui.tick(1.5);
        assert_eq!(ui.widgets.len(), 1);
    }

    #[test]
    fn anchors_place_boxes_inside_the_window() {
        for a in ANCHORS {
            let mut ui = GameUi::default();
            ui.show("p", &json!({"kind": "panel", "anchor": a, "offset": [0, 0], "size": [200, 100], "background": "#000000"})).unwrap();
            for (w, h) in [(1920u32, 1080u32), (1280, 720), (3840, 2160)] {
                let mut g = vec![];
                ui.glyphs(w, h, &crate::input::InputMap::default(), &mut g);
                let b = g[0];
                assert!(b.pos[0] >= -0.01 && b.pos[1] >= -0.01 && b.pos[0] + b.size[0] <= w as f32 + 0.01 && b.pos[1] + b.size[1] <= h as f32 + 0.01, "{a} {w}x{h}: {:?} {:?}", b.pos, b.size);
            }
        }
    }

    #[test]
    fn bar_fill_follows_value() {
        let mut ui = GameUi::default();
        ui.show("b", &json!({"kind": "bar", "size": [200, 20], "value": 25, "max": 100})).unwrap();
        let mut g = vec![];
        ui.glyphs(1920, 1080, &crate::input::InputMap::default(), &mut g);
        let (back, fill) = (g[0], g[1]);
        let inner = back.size[0] - 2.0 * (back.size[1] * 0.12).max(1.0);
        assert!((fill.size[0] - inner * 0.25).abs() < 0.5);
    }
}
