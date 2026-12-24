//! Game UI: what a game (its scripts) or an agent puts on screen: text, panels, bars, prompts and
//! toasts, and the ready-made pieces of a modern HUD (dialogue, objective tracker, wanted stars,
//! money counter, ammunition, notices, banners, markers on things in the world). Widgets are anchored
//! to the window's corners, edges or centre so they stay in place at any resolution. This file keeps
//! them and offers the tools; `widgets.rs` lays them out and draws them, under the engine's own HUD,
//! console and menu, and in screenshots too.

use crate::engine::Engine;
use crate::renderer::Glyph;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ANCHORS: &[&str] = &["top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom", "bottom_right"];
pub const KINDS: &[&str] = &["text", "panel", "bar", "icon", "prompt", "dialogue", "tracker", "stars", "counter", "ammo", "notice", "banner", "marker"];
const MAX_WIDGETS: usize = 512;
const MAX_TEXT: usize = 2000;
const MAX_ITEMS: usize = 32;

/// One line of a tracker's list of goals or of a dialogue's list of choices.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Item {
    pub text: String,
    /// Dialogue: the input action that picks this choice, drawn as its key or button.
    pub action: String,
    /// Tracker: reached (a check mark instead of a circle).
    pub done: bool,
    /// Tracker: not needed to finish.
    pub optional: bool,
    /// Tracker: how many of how many (`of` above 1 draws a small bar).
    pub count: f32,
    pub of: f32,
    /// Tracker: metres to the target.
    pub distance: Option<f32>,
}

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
    /// The line above the text: a dialogue's speaker, a tracker's mission, a notice's or banner's headline, a weapon's name.
    pub title: String,
    /// A picture by name (widgets::ICONS), for icons, markers, notices and beside bars.
    pub icon: String,
    /// Choices of a dialogue or goals of a tracker.
    pub items: Vec<Item>,
    pub color: String,
    pub background: String,
    /// Text size multiplier.
    pub scale: f32,
    /// Lines longer than this many pixels (at 1080p) are wrapped; 0 = as wide as the window allows.
    pub width: f32,
    /// How the lines of a text sit: left, center or right.
    pub align: String,
    pub value: f32,
    pub max: f32,
    /// Seconds shown as a clock (tracker).
    pub timer: Option<f32>,
    /// Blinks (stars while the police search, a bar that is nearly empty, a weapon being reloaded).
    pub flash: bool,
    /// Marker: where in the world (site frame).
    pub position: Option<[f64; 3]>,
    /// Marker: `position[1]` is the height above the ground there.
    pub snap_to_ground: bool,
    /// Marker: draw the way to it on the minimap.
    pub route: bool,
    pub visible: bool,
    /// Seconds over which it appears.
    pub fade_in: f32,
    /// Seconds left before it disappears by itself (0 = stays).
    pub seconds: f32,
    /// Draw order: higher on top.
    pub layer: i32,
    #[serde(skip)]
    pub run: Run,
}

/// What the widget is in the middle of (never saved or listed).
#[derive(Clone, Debug, Default)]
pub struct Run {
    /// seconds since it first appeared
    pub age: f32,
    /// the value on screen, on its way to `value`
    pub shown: f32,
    /// a bar's slower second value: the piece just lost stays lit for a moment
    pub trail: f32,
    /// a counter's last change, and for how many more seconds it is shown
    pub delta: f32,
    pub delta_left: f32,
    /// where a marker is drawn, on its way to `position`
    pub at: Option<[f64; 3]>,
    /// seconds since `value` last changed
    pub since: f32,
    /// a marker's place this frame: clip-space x, y, w (w below 0 = behind the camera) and its distance in metres
    pub clip: Option<[f32; 4]>,
}

/// (two widgets are the same when what was asked for is the same)
impl PartialEq for Run {
    fn eq(&self, _: &Run) -> bool {
        true
    }
}

impl Default for Widget {
    fn default() -> Self {
        Widget {
            kind: "text".into(),
            anchor: "top_left".into(),
            offset: [20.0, 20.0],
            size: [300.0, 24.0],
            text: String::new(),
            title: String::new(),
            icon: String::new(),
            items: vec![],
            color: "#ffffff".into(),
            background: String::new(),
            scale: 1.0,
            width: 0.0,
            align: "left".into(),
            value: 0.0,
            max: 1.0,
            timer: None,
            flash: false,
            position: None,
            snap_to_ground: false,
            route: false,
            visible: true,
            fade_in: 0.0,
            seconds: 0.0,
            layer: 0,
            run: Run::default(),
        }
    }
}

pub struct GameUi {
    pub widgets: BTreeMap<String, Widget>,
    /// The player's `hud_scale` and `subtitle_scale` settings.
    pub scale: f32,
    pub subtitle_scale: f32,
    /// Seconds of play, for things that blink.
    pub clock: f32,
    count: u32,
}

impl Default for GameUi {
    fn default() -> Self {
        GameUi { widgets: BTreeMap::new(), scale: 1.0, subtitle_scale: 1.0, clock: 0.0, count: 0 }
    }
}

/// How long a counter shows what was just added or taken.
pub const DELTA_SECONDS: f32 = 2.6;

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
        let hint = crate::settings::suggest(&w.kind, KINDS.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        return Err(format!("kind must be one of {}{hint}", KINDS.join(", ")));
    }
    if !ANCHORS.contains(&w.anchor.as_str()) {
        let hint = crate::settings::suggest(&w.anchor, ANCHORS.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        return Err(format!("anchor '{}' is not one of {}{hint}", w.anchor, ANCHORS.join(", ")));
    }
    color(&w.color)?;
    if !w.background.is_empty() {
        color(&w.background)?;
    }
    if w.text.len() > MAX_TEXT || w.title.len() > MAX_TEXT || w.items.iter().any(|i| i.text.len() > MAX_TEXT) {
        return Err(format!("text is longer than {MAX_TEXT} characters"));
    }
    if w.items.len() > MAX_ITEMS {
        return Err(format!("at most {MAX_ITEMS} items"));
    }
    if !w.icon.is_empty() && crate::widgets::icon_id(&w.icon).is_none() {
        let names: Vec<&str> = crate::widgets::ICONS.iter().map(|i| i.0).collect();
        let hint = crate::settings::suggest(&w.icon, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        return Err(format!("icon '{}' is not one of {}{hint}", w.icon, names.join(", ")));
    }
    if !["left", "center", "right"].contains(&w.align.as_str()) {
        return Err("align must be left, center or right".into());
    }
    if w.kind == "marker" && w.position.is_none() {
        return Err("a marker needs position: [x, y, z]".into());
    }
    let finite = w.offset.iter().chain(w.size.iter()).chain([w.scale, w.value, w.max, w.seconds, w.width, w.fade_in, w.timer.unwrap_or(0.0)].iter()).all(|v| v.is_finite())
        && w.position.iter().flatten().all(|v| v.is_finite())
        && w.items.iter().all(|i| i.count.is_finite() && i.of.is_finite() && i.distance.is_none_or(|d| d.is_finite()));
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
    let mut nw: Widget = serde_json::from_value(v).map_err(|e| format!("widget: {e}"))?;
    check(&nw)?;
    nw.run = std::mem::take(&mut w.run);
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
        // shown again under the same id: it carries on (a bar glides on, nothing fades in twice)
        match self.widgets.get(id).filter(|old| old.kind == w.kind) {
            Some(old) => w.run = old.run.clone(),
            None => (w.run.shown, w.run.trail, w.run.since) = (w.value, w.value, 1e3),
        }
        if let Some(old) = self.widgets.get(id) {
            changed(&mut w, old.value);
        }
        self.widgets.insert(id.to_string(), w);
        Ok(())
    }

    /// Change some fields of an existing widget.
    pub fn update(&mut self, id: &str, p: &Value) -> Result<(), String> {
        let w = self.widgets.get_mut(id).ok_or_else(|| format!("no widget '{id}' (ui_list shows them)"))?;
        let mut copy = w.clone();
        merge(&mut copy, p)?;
        changed(&mut copy, w.value);
        *w = copy;
        Ok(())
    }

    fn next_id(&mut self, what: &str) -> String {
        self.count = self.count.wrapping_add(1);
        format!("{what}.{:06}", self.count)
    }

    /// A short message at the bottom centre. Several stack up (widgets.rs places them clear of each
    /// other and of the dialogue).
    pub fn toast(&mut self, text: &str, seconds: f32) -> Result<String, String> {
        let id = self.next_id("toast");
        self.show(&id, &json!({"kind": "prompt", "anchor": "bottom", "offset": [0.0, -120.0], "text": text, "seconds": seconds.max(0.1), "fade_in": 0.15, "layer": 100}))?;
        Ok(id)
    }

    /// A notice in the feed at the left edge: a picture, a headline and a line of text.
    pub fn notify(&mut self, p: &Value) -> Result<String, String> {
        let id = self.next_id("notice");
        let mut q = json!({"kind": "notice", "anchor": "left", "offset": [24.0, -60.0], "size": [340.0, 0.0], "icon": "warning", "seconds": 5.0, "layer": 90});
        for (k, v) in p.as_object().into_iter().flatten() {
            q[k] = v.clone();
        }
        // the feed never grows over the screen: the oldest goes
        let live: Vec<String> = self.widgets.keys().filter(|k| k.starts_with("notice.")).cloned().collect();
        for old in live.iter().take(live.len().saturating_sub(4)) {
            self.widgets.remove(old);
        }
        self.show(&id, &q)?;
        Ok(id)
    }

    pub fn tick(&mut self, dt: f32) {
        self.clock += dt;
        let mut gone = vec![];
        for (id, w) in self.widgets.iter_mut() {
            let r = &mut w.run;
            r.age += dt;
            r.since += dt;
            r.delta_left = (r.delta_left - dt).max(0.0);
            // the value glides to where it is going; the trail waits a moment, then follows
            let glide = |x: f32, rate: f32| if (w.value - x).abs() < 1e-3 * w.max.abs().max(1.0) { w.value } else { x + (w.value - x) * (1.0 - (-rate * dt).exp()) };
            r.shown = if w.kind == "counter" && (w.value - r.shown).abs() < 1.0 { w.value } else { glide(r.shown, 12.0) };
            if r.trail < r.shown {
                r.trail = r.shown;
            } else if r.since > 0.45 {
                r.trail = glide(r.trail, 5.0);
            }
            // a marker follows what it marks without jumping (its place may be set a few times a second)
            r.at = match (r.at, w.position) {
                (Some(a), Some(p)) if (0..3).all(|i| (a[i] - p[i]).abs() < 12.0) => {
                    let f = 1.0 - (-14.0 * dt as f64).exp();
                    Some([0, 1, 2].map(|i| a[i] + (p[i] - a[i]) * f))
                }
                (_, p) => p,
            };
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

    /// Work out where the markers are on screen this frame. `place` gives the clip-space position and
    /// the distance in metres of a point (or of a height over the ground, when the flag is set).
    pub fn project(&mut self, place: impl Fn([f64; 3], bool) -> [f32; 4]) {
        for w in self.widgets.values_mut().filter(|w| w.kind == "marker") {
            w.run.clip = w.run.at.or(w.position).map(|p| place(p, w.snap_to_ground));
        }
    }

    /// Glyphs for every visible widget. Tokens such as `{jump}` in their text become button
    /// pictures for the device the player is using (see prompts.rs).
    pub fn glyphs(&self, width: u32, height: u32, input: &crate::input::InputMap, out: &mut Vec<Glyph>) {
        crate::widgets::draw(self, width, height, input, out);
    }
}

/// The value was set: note the change (a counter shows it, a bar flashes the piece lost).
fn changed(w: &mut Widget, before: f32) {
    if w.value == before {
        return;
    }
    let r = &mut w.run;
    r.delta = if r.delta_left > 0.0 { r.delta } else { 0.0 } + w.value - before;
    r.delta_left = DELTA_SECONDS;
    r.since = 0.0;
}

// ------------------------------------------------------------------ tools

fn id_of(p: &Value) -> Result<String, String> {
    p["id"].as_str().map(|s| s.to_string()).ok_or("id required".into())
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, string, Tool};
    let fields = |t: Tool| {
        t.param(string("kind", "text (default), panel, bar, icon, prompt (a button prompt or short message on a plate; value/max = how far a hold is), dialogue (title = speaker, text, items = choices, value/max = time left to choose), tracker (title = mission, text = objective, items = goals, timer), stars (value of max lit), counter (a number that rolls and shows what changed; text = what stands before it, such as $), ammo (title = weapon, value = rounds loaded, max = a full clip, text = reserve), notice (a line in the feed at the left edge), banner (a big headline), marker (a picture on a place in the world, with its distance).").choices(KINDS))
            .param(string("anchor", "Where it sits: top_left (default), top, top_right, left, center, right, bottom_left, bottom, bottom_right.").choices(ANCHORS))
            .param(crate::tools::vec2("offset", "Pixels from the anchor at 1080p (scaled with the window); +x right, +y down. Default [20, 20]."))
            .param(crate::tools::vec2("size", "Width and height of a panel or bar at 1080p. Text sizes itself."))
            .param(string("text", "Text (several lines with \\n). On a bar it is the label."))
            .param(string("title", "The line above the text: speaker, mission, headline or weapon, by kind."))
            .param(string("icon", "A picture: ui_icons in docs/GAME_UI.md lists them (star, heart, shield, bolt, bullet, waypoint, flag, bag, chat, person, car, lock, clock, check, warning...). For icon, marker and notice, and beside a bar."))
            .param(arr("items", "Rows of a tracker: [{text, done, optional, count, of, distance}], or choices of a dialogue: [{text, action}] (action = the input action that picks it)."))
            .param(string("color", "Text colour, or a bar's fill: #rgb, #rrggbb or #rrggbbaa."))
            .param(string("background", "Box colour behind it (#rrggbbaa for see-through); empty = none."))
            .param(num("scale", "Text size, 0.25..8 (1 = the HUD's).").range(0.25, 8.0))
            .param(num("width", "Wrap lines longer than this many pixels at 1080p (0 = the window's width; text never runs off screen).").range(0.0, 8000.0))
            .param(string("align", "How several lines sit: left (default), center or right.").choices(&["left", "center", "right"]))
            .param(num("value", "Current value (bar, stars, counter, ammo, prompt, dialogue)."))
            .param(num("max", "Full value (default 1)."))
            .param(num("timer", "Tracker: seconds shown as a clock; red under ten."))
            .param(boolean("flash", "Blink: stars while the police search, a bar that is low, a weapon being reloaded."))
            .param(arr("position", "Marker: [x, y, z] in the site frame. Off screen it waits at the edge with an arrow; it shows on the minimap too."))
            .param(boolean("snap_to_ground", "Marker: position[1] is the height above the ground."))
            .param(boolean("route", "Marker: draw the way there on the minimap."))
            .param(boolean("visible", "Shown (default true)."))
            .param(num("fade_in", "Seconds over which it appears.").range(0.0, 10.0))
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
        Tool::new("ui_notify", "game ui", "Add a notice to the feed at the left edge of the screen: a picture, a headline and a line of text, gone after a few seconds. For things the player got or should know: an item, a message, a level.")
            .param(string("title", "The headline.").req())
            .param(string("text", "A line under it."))
            .param(string("icon", "Picture (default warning): bag, chat, up, star, check, flag, lock, clock, person, car..."))
            .param(string("color", "Colour of the picture: #rgb or #rrggbb."))
            .param(num("seconds", "How long (default 5).").range(0.5, 600.0))
            .returns("{id}")
            .run(|e, p| Ok(json!({"id": e.game_ui.notify(p)?}))),
        Tool::new("ui_list", "game ui", "Every widget on screen with all its fields.")
            .returns("{id: {kind, anchor, offset, size, text, title, icon, items, color, background, scale, width, align, value, max, timer, flash, position, snap_to_ground, route, visible, fade_in, seconds, layer}}")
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
                    let mut q = json!({"kind": "prompt", "anchor": "bottom", "offset": [0.0, -200.0], "layer": 50});
                    q["text"] = p["text"].clone();
                    e.game_ui.show(&id, &q)
                }
            }
            "notify" => e.game_ui.notify(&p).map(|_| ()),
            "rumble" => {
                let s = p["strength"].as_f64().unwrap_or(0.0) as f32;
                crate::rumble::request(e, s, s, p["seconds"].as_f64().unwrap_or(0.0) as f32);
                Ok(())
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
                assert!(b.pos[0] >= -0.01 && b.pos[1] >= -0.01 && b.pos[0] + b.size[0] <= w as f32 + 0.6 && b.pos[1] + b.size[1] <= h as f32 + 0.6, "{a} {w}x{h}: {:?} {:?}", b.pos, b.size);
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
        // (a gain glides in; the first value stands at once)
        let inner = back.size[0] - 2.0 * (back.size[1] * 0.12).max(1.0);
        assert!((fill.size[0] - inner * 0.25).abs() < 0.5);
    }

    fn boxes(ui: &GameUi, w: u32, h: u32) -> Vec<Glyph> {
        let mut g = vec![];
        ui.glyphs(w, h, &crate::input::InputMap::default(), &mut g);
        g
    }

    /// A letter's box inside its atlas cell is smaller than the quad: allow for the empty rim.
    fn outside(g: &[Glyph], w: u32, h: u32) -> Option<Glyph> {
        g.iter()
            .filter(|g| g.ch != crate::uikit::CH_SHADOW)
            .find(|g| {
                let rim = if crate::uikit::CHARS.contains(&g.ch) { g.size[0] * 0.3 } else { 0.6 };
                g.pos[0] + rim < 0.0 || g.pos[1] + rim < 0.0 || g.pos[0] + g.size[0] - rim > w as f32 || g.pos[1] + g.size[1] - rim > h as f32
            })
            .copied()
    }

    #[test]
    fn nothing_runs_off_screen_at_any_size() {
        let long = "He needs someone to get him to the east garage in one piece, before the shift ends and the whole block is crawling with patrol cars. ".repeat(3);
        for (w, h) in [(1280u32, 720u32), (1920, 1080), (2560, 1080), (3840, 2160), (1024, 768)] {
            for scale in [0.7, 1.0, 1.5] {
                let mut ui = GameUi { scale, subtitle_scale: 2.0, ..Default::default() };
                let goals = json!([{"text": long, "of": 5, "count": 2}, {"text": "Find it", "distance": 1234.0, "optional": true}]);
                for (id, q) in [
                    ("a", json!({"text": long, "anchor": "top_right", "offset": [-24, 24]})),
                    ("b", json!({"text": long, "anchor": "bottom", "offset": [0, -60], "background": "#000000a0"})),
                    ("c", json!({"kind": "dialogue", "anchor": "bottom", "offset": [0, -80], "title": "Ruth", "text": long, "items": [{"text": long, "action": "jump"}], "value": 0.5})),
                    ("d", json!({"kind": "tracker", "anchor": "top_right", "offset": [-24, 80], "title": long, "text": "Reach the garage", "items": goals, "timer": 75.0})),
                    ("e", json!({"kind": "notice", "anchor": "left", "title": "New message", "text": long, "icon": "chat"})),
                    ("f", json!({"kind": "banner", "anchor": "top", "offset": [0, 200], "title": "Mission complete", "text": long})),
                    ("g", json!({"kind": "prompt", "anchor": "bottom", "offset": [0, -200], "text": long})),
                    ("h", json!({"kind": "counter", "anchor": "top_right", "offset": [-24, 24], "text": "$", "value": 123456789})),
                    ("i", json!({"kind": "ammo", "anchor": "bottom_right", "offset": [-24, -24], "title": long, "value": 5, "max": 30, "text": "120"})),
                ] {
                    ui.show(id, &q).unwrap();
                    ui.tick(1.0);
                    let g = boxes(&ui, w, h);
                    assert!(g.len() > 3, "{id}");
                    // (at double subtitles and a big HUD in a small window the text may be taller than the window, never wider)
                    if let Some(o) = outside(&g, w, h) {
                        assert!(o.pos[0] + o.size[0] * 0.3 >= 0.0 && o.pos[0] + o.size[0] * 0.7 <= w as f32, "{id} {w}x{h} scale {scale}: {:?} {:?}", o.pos, o.size);
                        assert!(["c", "g", "d"].contains(&id) && scale > 1.0, "{id} {w}x{h} scale {scale}: {:?} {:?}", o.pos, o.size);
                    }
                    ui.widgets.clear();
                }
            }
        }
    }

    #[test]
    fn prompts_and_toasts_keep_clear_of_the_dialogue_and_each_other() {
        let mut ui = GameUi::default();
        ui.show("say", &json!({"kind": "dialogue", "anchor": "bottom", "offset": [0, -80], "title": "Ruth", "text": "You in?", "items": [{"text": "Yes"}, {"text": "No"}, {"text": "Maybe"}]})).unwrap();
        ui.show("door", &json!({"kind": "prompt", "anchor": "bottom", "offset": [0, -200], "text": "Open the door"})).unwrap();
        ui.toast("Saved", 3.0).unwrap();
        ui.toast("Saved again", 3.0).unwrap();
        ui.tick(1.0);
        let r = crate::widgets::layout(&ui, 1920, 1080, &crate::input::InputMap::default());
        assert_eq!(r.len(), 4);
        for i in 0..4 {
            for j in 0..i {
                let ((a, p), (b, q)) = (&r[i], &r[j]);
                let apart = p[0] >= q[0] + q[2] || q[0] >= p[0] + p[2] || p[1] >= q[1] + q[3] || q[1] >= p[1] + p[3];
                assert!(apart, "{a} {p:?} overlaps {b} {q:?}");
            }
        }
    }

    #[test]
    fn counters_roll_and_show_the_change() {
        let mut ui = GameUi::default();
        ui.show("m", &json!({"kind": "counter", "value": 1000})).unwrap();
        assert_eq!((ui.widgets["m"].run.shown, ui.widgets["m"].run.delta_left), (1000.0, 0.0), "the first value stands at once");
        ui.show("m", &json!({"kind": "counter", "value": 1250})).unwrap();
        ui.tick(0.02);
        let r = ui.widgets["m"].run.clone();
        assert!(r.shown > 1000.0 && r.shown < 1250.0, "{}", r.shown);
        assert_eq!(r.delta, 250.0);
        ui.update("m", &json!({"value": 1200})).unwrap();
        assert_eq!(ui.widgets["m"].run.delta, 200.0, "changes close together add up");
        for _ in 0..400 {
            ui.tick(0.02);
        }
        assert_eq!((ui.widgets["m"].run.shown, ui.widgets["m"].run.delta_left), (1200.0, 0.0));
        // a bar that loses keeps the lost piece lit for a moment
        ui.show("hp", &json!({"kind": "bar", "value": 100, "max": 100})).unwrap();
        ui.update("hp", &json!({"value": 40})).unwrap();
        for _ in 0..15 {
            ui.tick(0.02);
        }
        let r = &ui.widgets["hp"].run;
        assert!(r.shown < 50.0 && r.trail > 95.0, "{r:?}");
    }

    #[test]
    fn markers_stay_on_screen() {
        let mut ui = GameUi::default();
        assert!(ui.show("t", &json!({"kind": "marker"})).unwrap_err().contains("position"));
        ui.show("t", &json!({"kind": "marker", "position": [0, 2, -100], "icon": "waypoint", "color": "#ffd166"})).unwrap();
        for clip in [[0.0, 0.0, 100.0, 100.0], [900.0, 20.0, 100.0, 900.0], [5.0, 0.0, -50.0, 50.0], [0.0, 0.0, -50.0, 50.0], [-300.0, -900.0, 10.0, 300.0]] {
            ui.project(|_, _| clip);
            for (w, h) in [(1280, 720), (2560, 1080), (3840, 2160)] {
                let g = boxes(&ui, w, h);
                assert!(!g.is_empty() && outside(&g, w, h).is_none(), "{clip:?} {w}x{h}");
            }
        }
        // straight ahead: the picture sits on the target
        ui.project(|_, _| [0.0, 0.0, 100.0, 100.0]);
        let g = boxes(&ui, 1920, 1080);
        let c = g.iter().find(|g| g.ch == crate::uikit::CH_ICON).unwrap();
        assert!((c.pos[0] + c.size[0] * 0.5 - 960.0).abs() < 1.5 && (c.pos[1] + c.size[1] * 0.5 - 540.0).abs() < 1.5);
        // off screen: with an arrow
        ui.project(|_, _| [900.0, 0.0, 100.0, 900.0]);
        assert!(boxes(&ui, 1920, 1080).iter().any(|g| g.ch == crate::prompts::ARROW));
    }

    #[test]
    fn the_notice_feed_stays_short() {
        let mut ui = GameUi::default();
        for i in 0..9 {
            ui.notify(&json!({"title": format!("Item {i}"), "icon": "bag"})).unwrap();
        }
        assert_eq!(ui.widgets.len(), 5);
        assert!(ui.widgets.values().any(|w| w.title == "Item 8") && !ui.widgets.values().any(|w| w.title == "Item 0"));
        assert!(ui.notify(&json!({"title": "x", "icon": "strar"})).unwrap_err().contains("did you mean 'star'"));
    }
}
