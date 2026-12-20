//! What a cutscene draws over the picture, through the game UI (so it shows in screenshots too): letterbox
//! bars, fades, subtitles with the speaker's name, and while previewing an editor strip with the tracks,
//! their keys, the cuts, the playhead and the current shot. Widget ids start with `cine.`.

use crate::engine::Engine;
use serde_json::{json, Value};

const PREFIX: &str = "cine.";

/// Take every cutscene widget down.
pub fn clear(e: &mut Engine) {
    e.game_ui.widgets.retain(|k, _| !k.starts_with(PREFIX));
}

/// The widgets for the current frame: (id, fields). Pure, so tests and figures can draw them.
pub fn widgets(s: &crate::cinematic::timeline::Sequence, f: &crate::cinematic::eval::Frame, aspect: f32, timeline: bool) -> Vec<(String, Value)> {
    let mut out: Vec<(String, Value)> = vec![];
    // letterbox: bars so the picture has the sequence's aspect ratio (in 1080p units, as the game UI uses)
    let mut bar = 0.0f32;
    if s.letterbox > 0.0 && s.letterbox > aspect + 0.01 {
        bar = (1080.0 - 1080.0 * aspect / s.letterbox) * 0.5;
        for (id, anchor) in [("cine.letterbox_top", "top"), ("cine.letterbox_bottom", "bottom")] {
            out.push((id.into(), json!({"kind": "panel", "anchor": anchor, "offset": [0, 0], "size": [5000, bar], "background": "#000000", "layer": 190})));
        }
    }
    if f.fade > 0.005 {
        let a = (f.fade.clamp(0.0, 1.0) * 255.0).round() as u8;
        out.push(("cine.fade".into(), json!({"kind": "panel", "anchor": "center", "offset": [0, 0], "size": [5000, 1300], "background": format!("#000000{a:02x}"), "layer": 195})));
    }
    for (i, sub) in f.subtitles.iter().take(2).enumerate() {
        let mut text = String::new();
        for (k, l) in sub.lines.iter().enumerate() {
            if k == 0 && !sub.speaker.is_empty() {
                text.push_str(&format!("{}: {l}", sub.speaker));
            } else {
                text.push_str(&format!("\n{l}"));
            }
        }
        let y = -(bar.max(0.0) + 48.0 + i as f32 * 110.0);
        out.push((format!("cine.subtitle{i}"), json!({"kind": "text", "anchor": "bottom", "offset": [0, y], "text": text, "color": "#fff6e0", "background": "#000000a8", "scale": 1.35, "layer": 210})));
    }
    if timeline {
        strip(s, f, bar, &mut out);
    }
    out
}

/// The editor strip: one row per track, keys as ticks, the cut track as coloured shots, a playhead.
fn strip(s: &crate::cinematic::timeline::Sequence, f: &crate::cinematic::eval::Frame, top: f32, out: &mut Vec<(String, Value)>) {
    let rows = s.track_rows();
    let (x0, y0, label_w, width) = (24.0f32, top + 20.0, 170.0f32, 1060.0f32);
    let row_h = 20.0f32;
    let h = 44.0 + rows.len() as f32 * row_h + 10.0;
    let dur = s.duration.max(0.01);
    let x_of = |t: f32| x0 + label_w + (t / dur).clamp(0.0, 1.0) * (width - label_w - 20.0);
    out.push(("cine.tl.bg".into(), json!({"kind": "panel", "anchor": "top_left", "offset": [x0 - 8.0, y0 - 6.0], "size": [width + 16.0, h], "background": "#0b0f14d8", "layer": 200})));
    let state = match &f.transition {
        Some(tr) => format!("  ({:?})", tr.kind).to_lowercase(),
        None => String::new(),
    };
    out.push(("cine.tl.title".into(), json!({"kind": "text", "anchor": "top_left", "offset": [x0, y0], "text": format!("{}   {:.2} / {:.2} s   frame {}   shot: {}{state}", s.name, f.t, s.duration, f.frame, f.active_camera), "color": "#e8eef5", "scale": 0.8, "layer": 201})));
    let mut n = 0usize;
    for (r, (label, keys)) in rows.iter().enumerate() {
        let y = y0 + 40.0 + r as f32 * row_h;
        out.push((format!("cine.tl.l{r}"), json!({"kind": "text", "anchor": "top_left", "offset": [x0, y - 4.0], "text": label, "color": "#9fb0c2", "scale": 0.6, "layer": 201})));
        if label == "cuts" {
            // shots as alternating coloured spans
            for (i, c) in s.cuts.iter().enumerate() {
                let end = s.cuts.get(i + 1).map(|n| n.t).unwrap_or(s.duration);
                let (a, b) = (x_of(c.t), x_of(end));
                let ci = s.cameras.iter().position(|k| k.name == c.camera).unwrap_or(0);
                let col = ["#3c7dd9", "#d98a3c", "#4fb07a", "#b04f9e", "#d9c43c", "#3cc4d9", "#d94f4f", "#8a7dd9"][ci % 8];
                out.push((format!("cine.tl.c{i}"), json!({"kind": "bar", "anchor": "top_left", "offset": [a, y], "size": [(b - a - 1.0).max(3.0), row_h - 6.0], "value": 1, "max": 1, "color": col, "text": "", "layer": 202})));
            }
            continue;
        }
        for t in keys {
            if n >= 300 {
                break;
            }
            out.push((format!("cine.tl.k{n}"), json!({"kind": "bar", "anchor": "top_left", "offset": [x_of(*t) - 2.0, y], "size": [5, row_h - 6.0], "value": 1, "max": 1, "color": "#f2d16b", "text": "", "layer": 203})));
            n += 1;
        }
    }
    // dialogue spans under the dialogue row
    if let Some(r) = rows.iter().position(|(l, _)| l == "dialogue") {
        let y = y0 + 40.0 + r as f32 * row_h;
        for (i, l) in s.dialogue.iter().enumerate().take(60) {
            let (a, b) = (x_of(l.start), x_of(l.end()));
            out.push((format!("cine.tl.d{i}"), json!({"kind": "bar", "anchor": "top_left", "offset": [a, y + 3.0], "size": [(b - a).max(3.0), row_h - 12.0], "value": 1, "max": 1, "color": "#7fc4ff", "text": "", "layer": 202})));
        }
    }
    out.push(("cine.tl.playhead".into(), json!({"kind": "bar", "anchor": "top_left", "offset": [x_of(f.t) - 1.0, y0 + 34.0], "size": [6, h - 44.0], "value": 1, "max": 1, "color": "#ff3b2b", "text": "", "layer": 205})));
}

/// Put this frame's widgets on screen and take down the ones no longer needed.
pub fn update(e: &mut Engine) {
    let Some(p) = e.cinematic.play.as_ref() else { return };
    let (name, timeline) = (p.name.clone(), p.timeline);
    let Some(f) = e.cinematic.last.clone() else { return };
    let Some(s) = e.cinematic.sequences.get(&name) else { return };
    let ws = widgets(s, &f, e.cinematic.aspect, timeline);
    let keep: std::collections::HashSet<&str> = ws.iter().map(|(k, _)| k.as_str()).collect();
    let stale: Vec<String> = e.game_ui.widgets.keys().filter(|k| k.starts_with(PREFIX) && !keep.contains(k.as_str())).cloned().collect();
    for k in stale {
        e.game_ui.widgets.remove(&k);
    }
    for (id, v) in &ws {
        if let Err(er) = e.game_ui.show(id, v) {
            log::warn!("cutscene overlay {id}: {er}");
        }
    }
}
