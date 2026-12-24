//! Lays out and draws the game UI's widgets (game_ui.rs) with the interface kit (uikit.rs).
//!
//! Sizes are in pixels at 1080p. `Ctx::k` turns them into pixels of this window and never lets text
//! get too small to read; `Ctx::kp` places things. Both follow the player's HUD scale. Text is
//! wrapped so that it never leaves the window, at any size or shape of window.

use crate::game_ui::{GameUi, Item, Widget, DELTA_SECONDS};
use crate::input::InputMap;
use crate::prompts::{self, Family, Seg};
use crate::renderer::Glyph;
use crate::uikit::{self, Font, Style, theme};

/// Glyphs the game UI may use per frame; the renderer holds 16384 and the HUD needs the rest.
const MAX_GLYPHS_UI: usize = 8192;
/// Seconds over which a timed widget fades away at the end of its time.
const FADE_OUT: f32 = 0.35;

/// Pictures by name, and their number in shaders/text.wgsl.
pub const ICONS: &[(&str, u32)] = &[
    ("cross", 1),
    ("check", 11),
    ("star", 12),
    ("star_outline", 13),
    ("waypoint", 14),
    ("heart", 15),
    ("shield", 16),
    ("bolt", 17),
    ("bullet", 18),
    ("chat", 19),
    ("flag", 20),
    ("bag", 21),
    ("up", 22),
    ("warning", 23),
    ("crosshair", 24),
    ("person", 25),
    ("circle", 26),
    ("clock", 27),
    ("car", 28),
    ("lock", 29),
];
const IC_CHECK: u32 = 11;
const IC_STAR: u32 = 12;
const IC_STAR_OUTLINE: u32 = 13;
const IC_WAYPOINT: u32 = 14;
const IC_BULLET: u32 = 18;
const IC_CIRCLE: u32 = 26;

pub fn icon_id(name: &str) -> Option<u32> {
    ICONS.iter().find(|i| i.0 == name).map(|i| i.1)
}

struct Ctx<'a> {
    w: f32,
    h: f32,
    /// pixels of this window per 1080p pixel, for text and what holds it
    k: f32,
    /// the same for places and for the sizes a game gives
    kp: f32,
    /// the player's subtitle size
    sub: f32,
    input: &'a InputMap,
    fam: Family,
    clock: f32,
}

fn sans(size: f32, color: u32) -> Style {
    Style::new(Font::Sans, size, color)
}

fn col(s: &str, or: u32) -> u32 {
    crate::game_ui::color(s).unwrap_or(or)
}

/// `c` at `a` of its opacity.
fn dim(c: u32, a: f32) -> u32 {
    theme::alpha(c, ((c >> 24) as f32 * a.clamp(0.0, 1.0)) as u32)
}

/// A colour moved `t` of the way to white (alpha kept).
fn lighten(c: u32, t: f32) -> u32 {
    let ch = |shift: u32| {
        let v = ((c >> shift) & 0xff) as f32;
        ((v + (255.0 - v) * t) as u32).min(255) << shift
    };
    (c & 0xff00_0000) | ch(16) | ch(8) | ch(0)
}

/// 0..1..0, `hz` times a second.
fn pulse(clock: f32, hz: f32) -> f32 {
    0.5 + 0.5 * (clock * hz * std::f32::consts::TAU).cos()
}

// ------------------------------------------------------------------ text

/// Break a line of text and button pictures into lines no wider than `max` pixels.
fn wrap(line: Vec<Seg>, cw: f32, max: f32) -> Vec<Vec<Seg>> {
    if prompts::width(&line, cw) <= max {
        return vec![line];
    }
    let mut out: Vec<Vec<Seg>> = vec![];
    let mut cur: Vec<Seg> = vec![];
    let mut cur_w = 0.0;
    let size = prompts::text_size(cw);
    let tw = |t: &str| uikit::width(t, Font::Sans, size);
    let push_text = |cur: &mut Vec<Seg>, t: &str| match cur.last_mut() {
        Some(Seg::Text(s)) => s.push_str(t),
        _ => cur.push(Seg::Text(t.to_string())),
    };
    for seg in line {
        match seg {
            Seg::Badges(b) => {
                let s = Seg::Badges(b);
                let w = prompts::width(std::slice::from_ref(&s), cw);
                if cur_w + w > max && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    cur_w = 0.0;
                }
                cur_w += w;
                cur.push(s);
            }
            Seg::Text(t) => {
                for word in t.split_inclusive(' ') {
                    let bare = tw(word.trim_end());
                    if cur_w + bare > max && !cur.is_empty() {
                        out.push(std::mem::take(&mut cur));
                        cur_w = 0.0;
                    }
                    if bare > max {
                        // one word longer than the line: break it where it must
                        for c in word.chars() {
                            let mut b = [0u8; 4];
                            let c = c.encode_utf8(&mut b);
                            let w = tw(c);
                            if cur_w + w > max && !cur.is_empty() {
                                out.push(std::mem::take(&mut cur));
                                cur_w = 0.0;
                            }
                            push_text(&mut cur, c);
                            cur_w += w;
                        }
                        continue;
                    }
                    if cur.is_empty() && word.trim().is_empty() {
                        continue;
                    }
                    push_text(&mut cur, word);
                    cur_w += tw(word);
                }
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Text set in lines: what every kind of widget writes its words with.
struct Para {
    lines: Vec<Vec<Seg>>,
    size: f32,
    lh: f32,
    pub w: f32,
    pub h: f32,
}

impl Para {
    fn new(c: &Ctx, text: &str, size: f32, max: f32) -> Para {
        let cw = size / 1.3;
        let lines: Vec<Vec<Seg>> = text.lines().flat_map(|l| wrap(prompts::parse(l, c.input, c.fam), cw, max)).collect();
        let lh = (size * 1.36).round();
        let w = lines.iter().map(|l| prompts::width(l, cw)).fold(0.0f32, f32::max).ceil();
        let h = lines.iter().map(|l| Self::line_h(l, lh, cw)).sum();
        Para { lines, size, lh, w, h }
    }

    /// As `new`, with lines of about the same length instead of a last line of one word.
    fn balanced(c: &Ctx, text: &str, size: f32, max: f32) -> Para {
        let mut best = Para::new(c, text, size, max);
        let n = best.lines.len();
        if n < 2 {
            return best;
        }
        let (mut lo, mut hi) = (best.w * 0.5, best.w);
        for _ in 0..6 {
            let mid = (lo + hi) * 0.5;
            let p = Para::new(c, text, size, mid);
            if p.lines.len() == n && p.w <= mid + 1.0 {
                (best, hi) = (p, mid);
            } else {
                lo = mid;
            }
        }
        best
    }

    fn line_h(l: &[Seg], lh: f32, cw: f32) -> f32 {
        // a line with button pictures is taller
        if prompts::has_badges(l) { lh.max(prompts::badge_height(cw) + cw * 0.3) } else { lh }
    }

    /// Draw with the left edge at x, the top at y, the lines set (0 left, 0.5 centred, 1 right) in a box `bw` wide.
    fn draw(&self, out: &mut Vec<Glyph>, x: f32, y: f32, bw: f32, align: f32, color: u32, bold: bool, halo: Option<u32>) {
        let cw = self.size / 1.3;
        let mut ly = y;
        for l in &self.lines {
            let h = Self::line_h(l, self.lh, cw);
            let lx = if align > 0.0 { x + (bw - prompts::width(l, cw)) * align } else { x };
            prompts::draw(l, lx, ly, h, cw, color, bold, halo, out);
            ly += h;
        }
    }
}

/// Capitals with a little air between them, for headlines and small labels. Returns the width.
fn spaced(out: &mut Vec<Glyph>, x: f32, cy: f32, s: &str, st: Style, air: f32) -> f32 {
    let mut pen = x;
    for ch in s.chars() {
        let mut b = [0u8; 4];
        let c = ch.encode_utf8(&mut b);
        uikit::text_mid(out, pen, cy, c, st);
        pen += uikit::width(c, st.font, st.size) + air;
    }
    (pen - x - air).max(0.0)
}

fn spaced_width(s: &str, size: f32, air: f32) -> f32 {
    s.chars().map(|c| uikit::width(c.encode_utf8(&mut [0u8; 4]), Font::Sans, size) + air).sum::<f32>() - air.min(0.0).abs()
}

fn thousands(v: f32) -> String {
    let n = v.round() as i64;
    let d = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in d.chars().enumerate() {
        if i > 0 && (d.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "$1,250", "-$40", "+$250".
fn amount(prefix: &str, v: f32, plus: bool) -> String {
    let sign = if v.round() < 0.0 { "-" } else if plus { "+" } else { "" };
    format!("{sign}{prefix}{}", thousands(v))
}

pub fn metres(d: f32) -> String {
    if d < 1000.0 { format!("{:.0} m", d.max(0.0)) } else { format!("{:.1} km", d / 1000.0) }
}

fn clock(t: f32) -> String {
    let t = t.max(0.0).ceil() as u32;
    format!("{}:{:02}", t / 60, t % 60)
}

/// An icon that reads on any background: a dark copy, a little larger, under it.
fn world_icon(out: &mut Vec<Glyph>, cx: f32, cy: f32, s: f32, id: u32, color: u32) {
    let a = color >> 24;
    for (grow, al) in [(1.42, 0x48), (1.2, 0xa0)] {
        let b = s * grow;
        uikit::icon(out, cx - b * 0.5, cy - b * 0.5, b, b, id, 0, theme::rgba(0, 0, 0, al * a / 255));
    }
    uikit::icon(out, cx - s * 0.5, cy - s * 0.5, s, s, id, 0, color);
}

// ------------------------------------------------------------------ kinds

/// Draw a widget with its top-left corner at 0,0. Returns its size.
fn build(id: &str, w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    match w.kind.as_str() {
        "icon" => {
            let s = 28.0 * c.k * w.scale;
            world_icon(out, s * 0.5, s * 0.5, s, icon_id(&w.icon).unwrap_or(IC_WAYPOINT), col(&w.color, theme::TEXT));
            if w.text.is_empty() {
                return [s, s];
            }
            let tw = uikit::text_mid(out, s + 8.0 * c.k, s * 0.5, &w.text, sans(20.0 * c.k * w.scale, theme::TEXT).halo(theme::HALO));
            [s + 8.0 * c.k + tw, s]
        }
        "prompt" => prompt(w, c, out),
        "dialogue" => dialogue(w, c, out),
        "tracker" => tracker(w, c, out),
        "stars" => stars(w, c, out),
        "counter" => counter(w, c, out),
        "ammo" => ammo(w, c, out),
        "notice" => notice(w, c, out),
        "banner" => banner(w, c, out),
        _ => basic(id, w, c, out),
    }
}

/// How wide a widget may be where it is anchored, keeping `margin` free at the window's edge.
fn room(w: &Widget, c: &Ctx, margin: f32) -> f32 {
    let off = w.offset[0] * c.kp;
    let r = match anchor(&w.anchor).0 {
        0.0 => c.w - off - margin,
        1.0 => c.w + off - margin,
        _ => c.w - (off.abs() + margin) * 2.0,
    };
    // (an offset far outside the window is a game sliding something in: do not squeeze it)
    r.clamp(160.0 * c.k, (c.w - margin * 2.0).max(1.0))
}

/// text, panel and bar.
fn basic(id: &str, w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let is_bar = w.kind == "bar";
    let is_text = w.kind == "text";
    let mut cw = 16.0 * c.k * w.scale;
    if id.starts_with("cine.subtitle") {
        cw *= c.sub;
    }
    let size = prompts::text_size(cw);
    let pad = cw * 0.5;
    let pad_x = if is_text && !w.background.is_empty() { cw * 0.8 } else { pad };
    let mut max = room(w, c, 12.0 * c.k) - pad_x * 2.0;
    if w.width > 0.0 {
        max = max.min(w.width * c.kp);
    }
    let p = if is_bar { Para { lines: vec![prompts::parse(&w.text, c.input, c.fam)], size, lh: size * 1.36, w: 0.0, h: 0.0 } } else { Para::new(c, &w.text, size, max) };
    let (sw, sh) = (w.size[0] * c.kp, w.size[1] * c.kp);
    let edge = (c.h / 1080.0).max(1.0);
    let fg = col(&w.color, 0xffff_ffff);
    if is_bar {
        // a picture beside the bar, if it has one
        let ic = if w.icon.is_empty() { 0.0 } else { (sh * 1.5).max(21.0 * c.k) };
        let x = if ic > 0.0 { ic + 9.0 * c.k } else { 0.0 };
        let bh = ic.max(sh);
        let y = (bh - sh) * 0.5;
        let radius = sh * 0.32;
        let alarm = if w.flash { 0.45 + 0.55 * pulse(c.clock, 1.6) } else { 1.0 };
        let back = if w.background.is_empty() { 0x9010_0c08 } else { col(&w.background, 0) };
        uikit::rect(out, x, y, sw, sh, radius, back);
        let inset = (sh * 0.12).max(1.0);
        let part = |v: f32| if w.max > 0.0 { (v / w.max).clamp(0.0, 1.0) } else { 0.0 };
        let (iw, ih, r) = (sw - inset * 2.0, sh - inset * 2.0, (radius - inset).max(0.0));
        if part(w.run.trail) > part(w.run.shown) + 0.002 {
            uikit::rect(out, x + inset, y + inset, iw * part(w.run.trail), ih, r, 0xc0ff_ffff);
        }
        uikit::gradient(out, x + inset, y + inset, (iw * part(w.run.shown)).max(0.0), ih, r, dim(lighten(fg, 0.28), alarm), dim(fg, alarm));
        uikit::ring(out, x, y, sw, sh, radius, edge, 0x30ff_ffff);
        if ic > 0.0 {
            world_icon(out, ic * 0.5, bh * 0.5, ic * 0.92, icon_id(&w.icon).unwrap_or(0), dim(lighten(fg, 0.35), alarm));
        }
        let lh = p.lh;
        p.draw(out, x + pad, y + (sh - lh) * 0.5, sw, 0.0, 0xffff_ffff, true, Some(theme::HALO));
        return [x + sw, bh];
    }
    let trim = p.lh - cw; // the space a line keeps above and below its capitals
    let (bw, bh) = if is_text { (p.w + pad_x * 2.0, p.h + pad * 2.0 - trim) } else { (sw.max(p.w + pad * 2.0), sh.max(p.h + pad * 2.0)) };
    let radius = (cw * 0.6).min(bh * 0.5);
    if !w.background.is_empty() {
        uikit::rect(out, 0.0, 0.0, bw, bh, radius, col(&w.background, 0));
        uikit::ring(out, 0.0, 0.0, bw, bh, radius, edge, 0x1cff_ffff);
    }
    let align = match w.align.as_str() {
        "center" => 0.5,
        "right" => 1.0,
        _ => 0.0,
    };
    // text with nothing behind it gets a soft dark halo: readable on anything
    let halo = w.background.is_empty().then_some(theme::HALO);
    p.draw(out, pad_x, pad - trim * 0.5, bw - pad_x * 2.0, align, fg, false, halo);
    [bw, bh]
}

/// A button prompt or a short message: a plate at the bottom of the screen, with a line that fills while a button is held.
fn prompt(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale;
    let (px, py) = (18.0 * k, 9.0 * k);
    let p = Para::new(c, &w.text, 20.0 * k, room(w, c, 24.0 * c.k).min(760.0 * k) - px * 2.0);
    let (bw, bh) = (p.w + px * 2.0, p.h + py * 2.0);
    let r = 10.0 * k;
    if w.background.is_empty() {
        uikit::plate(out, 0.0, 0.0, bw, bh, r, k);
    } else {
        uikit::rect(out, 0.0, 0.0, bw, bh, r, col(&w.background, 0));
        uikit::ring(out, 0.0, 0.0, bw, bh, r, k.max(1.0), theme::EDGE);
    }
    p.draw(out, px, py, p.w, 0.5, col(&w.color, theme::TEXT), false, None);
    let f = if w.max > 0.0 { (w.run.shown / w.max).clamp(0.0, 1.0) } else { 0.0 };
    if f > 0.0 {
        let (th, tw) = (3.0 * k, bw - r * 2.0);
        uikit::rect(out, r, bh - th - 3.0 * k, tw, th, th * 0.5, theme::TRACK);
        uikit::rect(out, r, bh - th - 3.0 * k, (tw * f).max(th), th, th * 0.5, theme::ACCENT);
    }
    [bw, bh]
}

/// Someone speaks: their name, the line as a centred subtitle on a soft dark band, and under it the
/// player's choices, each with its key or button, and the time left to choose.
fn dialogue(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale * c.sub.min(1.6);
    let ts = 24.0 * c.k * w.scale * c.sub;
    let edge = 28.0 * c.k;
    let avail = c.w - edge * 2.0;
    // about sixty letters to a line: long enough to flow, short enough to read at a glance
    let measure = (if w.width > 0.0 { w.width * c.kp } else { ts * 32.0 }).min(avail);
    let p = Para::balanced(c, &w.text, ts, measure);
    let name = w.title.to_uppercase();
    let ns = 15.0 * k;
    let air = 1.6 * k;
    let name_w = if name.is_empty() { 0.0 } else { spaced_width(&name, ns, air) };
    let said = !w.text.is_empty();
    // the choices, as wide as the widest
    let cs = 19.0 * k;
    let (badge, bpad) = ((27.0 * k).round(), 14.0 * k);
    let badge_w = w.items.iter().filter_map(|i| choice_badge(c, i)).map(|b| b.width(badge)).fold(badge, f32::max);
    let head = bpad + badge_w + 14.0 * k;
    let row_max = (measure - head - bpad).max(80.0 * k);
    let rows: Vec<Para> = w.items.iter().map(|i| Para::new(c, &i.text, cs, row_max)).collect();
    let rows_w = if rows.is_empty() { 0.0 } else { (rows.iter().map(|r| r.w).fold(0.0, f32::max) + head + bpad).max(440.0 * k).min(avail) };
    let band_w = if said { (p.w.max(name_w + 60.0 * k) + 340.0 * k).min(c.w) } else { 0.0 };
    let bw = band_w.max(rows_w);
    let cx = bw * 0.5;
    let mut y = 0.0;
    if said {
        let top = 14.0 * k;
        let name_h = if name.is_empty() { 0.0 } else { 27.0 * k };
        let gap = if name.is_empty() { 0.0 } else { 9.0 * k };
        let h = top + name_h + gap + p.h + 14.0 * k;
        uikit::band(out, cx - band_w * 0.5, 0.0, band_w, h, 0.3, theme::rgba(0x06, 0x09, 0x0e, 0xc4));
        if !name.is_empty() {
            let nw = name_w + 26.0 * k;
            uikit::rect(out, (cx - nw * 0.5).round(), top, nw, name_h, 5.0 * k, theme::ACCENT);
            spaced(out, cx - name_w * 0.5, top + name_h * 0.5, &name, sans(ns, theme::rgba(0x10, 0x18, 0x10, 0xff)).bold(0.75), air);
        }
        p.draw(out, cx - p.w * 0.5, top + name_h + gap, p.w, 0.5, theme::TEXT, false, Some(theme::HALO));
        y = h;
    }
    if !rows.is_empty() {
        let x = (cx - rows_w * 0.5).round();
        y += 12.0 * k;
        // time running out: a line that shrinks towards its middle
        if w.value > 0.0 && w.max > 0.0 {
            let f = (w.run.shown.max(w.value.min(0.0)) / w.max).clamp(0.0, 1.0);
            let hurry = f < 0.3;
            let bar = 5.0 * k;
            uikit::rect(out, x, y, rows_w, bar, bar * 0.5, theme::rgba(0x06, 0x09, 0x0e, 0xa0));
            let fw = (rows_w * f).max(bar);
            uikit::rect(out, cx - fw * 0.5, y, fw, bar, bar * 0.5, if hurry { theme::BAD } else { theme::WARN });
            y += bar + 9.0 * k;
        }
        for (i, (r, it)) in rows.iter().zip(&w.items).enumerate() {
            let h = r.h.max(badge) + 14.0 * k;
            uikit::rect(out, x, y, rows_w, h, 9.0 * k, theme::rgba(0x0c, 0x11, 0x18, 0xd8));
            uikit::ring(out, x, y, rows_w, h, 9.0 * k, k.max(1.0), theme::EDGE);
            let mid = y + h * 0.5;
            match choice_badge(c, it) {
                Some(b) => {
                    b.draw(x + bpad + (badge_w - b.width(badge)) * 0.5, (mid - badge * 0.5).round(), badge, out);
                }
                None => {
                    uikit::text_centre(out, x + bpad + badge_w * 0.5, mid, &(i + 1).to_string(), sans(cs, theme::TEXT_DIM));
                }
            }
            r.draw(out, x + head, mid - r.h * 0.5, r.w, 0.0, theme::TEXT, false, None);
            y += h + 7.0 * k;
        }
        y -= 7.0 * k;
    }
    [bw, y]
}

fn choice_badge(c: &Ctx, i: &Item) -> Option<prompts::Badge> {
    if i.action.is_empty() {
        return None;
    }
    prompts::badges_of(c.input, &i.action, c.fam, 1).into_iter().next()
}

/// The mission: its name, what to do now, and the goals with their state, count and distance.
fn tracker(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale;
    let bw = (if w.width > 0.0 { w.width * k } else { 356.0 * k }).min(c.w - 24.0 * c.k);
    let (pl, pr, pt) = (20.0 * k, 16.0 * k, 13.0 * k);
    let inner = bw - pl - pr;
    // the plate goes under everything, but its height is known last
    let first = out.len();
    let mut y = pt;
    if !w.title.is_empty() || w.timer.is_some() {
        let mid = y + 9.0 * k;
        let mut room = inner;
        if let Some(t) = w.timer {
            let hurry = t < 10.0;
            let a = if hurry { 0.5 + 0.5 * pulse(c.clock, 2.0) } else { 1.0 };
            let tc = if hurry { theme::BAD } else { theme::TEXT };
            let tw = uikit::text_right(out, bw - pr, mid, &clock(t), sans(18.0 * k, dim(tc, a)).bold(0.5));
            uikit::icon(out, bw - pr - tw - 21.0 * k, mid - 7.0 * k, 14.0 * k, 14.0 * k, 27, 0, dim(tc, a));
            room -= tw + 30.0 * k;
        }
        let t = w.title.to_uppercase();
        let (ts, air) = (12.5 * k, 0.9 * k);
        let t = if spaced_width(&t, ts, air) > room { uikit::fit(&t, Font::Sans, ts * 1.08, room * 0.92) } else { t };
        spaced(out, pl, mid, &t, sans(ts, col(&w.color, theme::ACCENT)).bold(0.7), air);
        y += 23.0 * k;
    }
    if !w.text.is_empty() {
        let p = Para::new(c, &w.text, 19.0 * k, inner);
        p.draw(out, pl, y, inner, 0.0, theme::TEXT, true, None);
        y += p.h + 3.0 * k;
    }
    for it in &w.items {
        y += 4.0 * k;
        let gs = 16.0 * k;
        let mut right = String::new();
        if it.of > 1.0 {
            right = format!("{:.0}/{:.0}", it.count, it.of);
        }
        if let Some(d) = it.distance.filter(|_| !it.done) {
            if !right.is_empty() {
                right.push_str("  ");
            }
            right.push_str(&metres(d));
        }
        let rw = if right.is_empty() { 0.0 } else { uikit::width(&right, Font::Sans, gs) + 12.0 * k };
        let mark = 24.0 * k;
        let label = if it.optional { format!("{} (optional)", it.text) } else { it.text.clone() };
        let p = Para::new(c, &label, gs, inner - mark - rw);
        let mid = y + p.lh * 0.5;
        let s = 14.0 * k;
        if it.done {
            uikit::icon(out, pl, mid - s * 0.5, s, s, IC_CHECK, 0, theme::ACCENT);
        } else {
            uikit::icon(out, pl, mid - s * 0.5, s, s, IC_CIRCLE, 0, if it.optional { theme::TEXT_FAINT } else { theme::TEXT_DIM });
        }
        let tc = if it.done { theme::TEXT_FAINT } else if it.optional { theme::TEXT_DIM } else { theme::TEXT };
        p.draw(out, pl + mark, y, p.w, 0.0, tc, false, None);
        if !right.is_empty() {
            uikit::text_right(out, bw - pr, mid, &right, sans(gs, if it.done { theme::TEXT_FAINT } else { theme::WARN }).bold(0.3));
        }
        y += p.h;
        if it.of > 1.0 && !it.done {
            let (bx, tw, th) = (pl + mark, inner - mark, 4.0 * k);
            y += 3.0 * k;
            uikit::rect(out, bx, y, tw, th, th * 0.5, theme::TRACK);
            let f = (it.count / it.of).clamp(0.0, 1.0);
            if f > 0.0 {
                uikit::rect(out, bx, y, (tw * f).max(th), th, th * 0.5, theme::ACCENT);
            }
            y += th + 3.0 * k;
        }
    }
    y += pt;
    let mut under = vec![];
    uikit::plate(&mut under, 0.0, 0.0, bw, y, 10.0 * k, k);
    uikit::rect(&mut under, 8.0 * k, pt, 3.0 * k, y - pt * 2.0, 1.5 * k, col(&w.color, theme::ACCENT));
    out.splice(first..first, under);
    [bw, y]
}

/// The wanted level: stars, the lit ones blinking while the police have lost the player.
fn stars(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let s = 27.0 * c.k * w.scale;
    let step = s * 1.2;
    let n = w.max.clamp(1.0, 20.0) as usize;
    let lit = w.value.round().max(0.0) as usize;
    let c0 = if w.color == "#ffffff" { theme::WARN } else { col(&w.color, theme::WARN) };
    let a = if w.flash { 0.22 + 0.78 * pulse(c.clock, 1.4).powf(0.6) } else { 1.0 };
    for i in 0..n {
        let (cx, cy) = (s * 0.5 + step * i as f32, s * 0.5);
        if i < lit {
            // the newest star pops in
            let t = if i + 1 == lit { uikit::ease(w.run.since / 0.35) } else { 1.0 };
            uikit::icon(out, cx - s * 0.5, cy - s * 0.5, s, s, IC_STAR, 0, theme::rgba(0, 0, 0, 0x70));
            world_icon(out, cx, cy, s * (1.0 + 0.7 * (1.0 - t)), IC_STAR, dim(c0, a));
        } else {
            uikit::icon(out, cx - s * 0.5, cy - s * 0.5, s, s, IC_STAR, 0, theme::rgba(0, 0, 0, 0x58));
            uikit::icon(out, cx - s * 0.5, cy - s * 0.5, s, s, IC_STAR_OUTLINE, 0, theme::rgba(0xff, 0xff, 0xff, 0x70));
        }
    }
    [step * (n - 1) as f32 + s, s]
}

/// A number that rolls to its value; what was added or taken stands beside it for a moment.
fn counter(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let size = 30.0 * c.k * w.scale;
    let st = sans(size, col(&w.color, theme::TEXT)).bold(0.55).halo(theme::HALO);
    let text = amount(&w.text, w.run.shown, false);
    let tw = uikit::width(&text, Font::Sans, size);
    uikit::text_mid(out, 0.0, size * 0.5, &text, st);
    let r = &w.run;
    if r.delta_left > 0.0 && r.delta.round() != 0.0 {
        let gain = r.delta > 0.0;
        let age = DELTA_SECONDS - r.delta_left;
        let a = (r.delta_left / 0.5).min(1.0) * uikit::ease(age / 0.18);
        let ds = size * 0.74;
        let dt = amount(&w.text, r.delta, true);
        let st = sans(ds, dim(if gain { theme::ACCENT } else { theme::BAD }, a)).bold(0.5).halo(dim(theme::HALO, a));
        let gap = 16.0 * c.k;
        let slide = (1.0 - uikit::ease(age / 0.25)) * 14.0 * c.k;
        let x = if anchor(&w.anchor).0 > 0.6 { -gap - uikit::width(&dt, Font::Sans, ds) + slide } else { tw + gap - slide };
        uikit::text_mid(out, x, size * 0.5, &dt, st);
    }
    [tw, size]
}

/// The weapon in hand: its name, the rounds loaded, large, and those in reserve.
fn ammo(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale;
    let has_clip = w.max > 0.0;
    let big = sans(36.0 * k, if has_clip && w.value <= w.max * 0.25 { theme::BAD } else { theme::TEXT }).bold(0.6).halo(theme::HALO);
    let small = sans(20.0 * k, theme::TEXT_DIM).bold(0.3).halo(theme::HALO);
    let name = uikit::fit(&w.title.to_uppercase(), Font::Sans, 14.0 * k, (c.w - 60.0 * c.k).min(300.0 * k));
    let (air, ns) = (0.8 * k, 14.0 * k);
    let name_w = spaced_width(&name, ns, air);
    let count = format!("{:.0}", w.value);
    let rest = format!("/ {}", if w.text.is_empty() { "0" } else { &w.text });
    let (cw, rw) = (uikit::width(&count, Font::Sans, big.size), uikit::width(&rest, Font::Sans, small.size));
    let line = if has_clip { 26.0 * k + cw + 8.0 * k + rw } else { 0.0 };
    let bw = line.max(name_w);
    let name_col = if w.flash { dim(theme::WARN, 0.4 + 0.6 * pulse(c.clock, 1.5)) } else { theme::TEXT };
    spaced(out, bw - name_w, ns * 0.6, &name, sans(ns, name_col).bold(0.6).halo(theme::HALO), air);
    if !has_clip {
        return [bw, ns * 1.2];
    }
    let mid = ns * 1.2 + 6.0 * k + 17.0 * k;
    let x = bw - line;
    world_icon(out, x + 9.0 * k, mid, 22.0 * k, IC_BULLET, big.color);
    let x = x + 26.0 * k;
    uikit::text_mid(out, x, mid, &count, big);
    // on the same baseline as the big number
    uikit::text_mid(out, x + cw + 8.0 * k, mid + (big.size - small.size) * 0.36, &rest, small);
    [bw, mid + 17.0 * k]
}

/// A line of the feed at the left edge: a picture in a disc, a headline and a text.
fn notice(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale;
    let bw = (if w.size[0] > 0.0 { w.size[0] } else { 340.0 } * k).min(c.w - 24.0 * c.k);
    let pad = 12.0 * k;
    let disc = 38.0 * k;
    let tx = pad + disc + 12.0 * k;
    let mut p = Para::new(c, &w.text, 15.5 * k, bw - tx - pad);
    let title = Para::new(c, &w.title, 17.0 * k, bw - tx - pad);
    let cut = |p: &mut Para, n: usize| {
        if p.lines.len() > n {
            p.lines.truncate(n);
            p.h = p.lh * n as f32;
            if let Some(Seg::Text(t)) = p.lines[n - 1].last_mut() {
                let keep = t.trim_end().chars().count().saturating_sub(3);
                *t = t.chars().take(keep).collect::<String>().trim_end().to_string() + "...";
            }
        }
    };
    let mut title = title;
    cut(&mut p, 3);
    cut(&mut title, 2);
    let h = (title.h + p.h).max(disc) + pad * 2.0;
    let ac = if w.color == "#ffffff" { theme::ACCENT } else { col(&w.color, theme::ACCENT) };
    uikit::plate(out, 0.0, 0.0, bw, h, 10.0 * k, k);
    let dy = (h - disc) * 0.5;
    uikit::rect(out, pad, dy, disc, disc, disc * 0.5, theme::alpha(ac, 0x30));
    let s = 20.0 * k;
    uikit::icon(out, pad + (disc - s) * 0.5, dy + (disc - s) * 0.5, s, s, icon_id(&w.icon).unwrap_or(23), 0, ac);
    let ty = (h - title.h - p.h) * 0.5;
    title.draw(out, tx, ty, title.w, 0.0, theme::TEXT, true, None);
    p.draw(out, tx, ty + title.h, p.w, 0.0, theme::TEXT_DIM, false, None);
    [bw, h]
}

/// A big headline across the middle of the screen: a mission begins, is passed or failed.
fn banner(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) -> [f32; 2] {
    let k = c.k * w.scale;
    let avail = c.w - 80.0 * c.k;
    let title = w.title.to_uppercase();
    let mut size = 50.0 * k;
    let full = spaced_width(&title, size, size * 0.08);
    if full > avail {
        size *= avail / full;
    }
    let tw = spaced_width(&title, size, size * 0.08);
    let p = Para::balanced(c, &w.text, 21.0 * k, avail.min(900.0 * k));
    let bw = (tw.max(p.w) + 520.0 * k).min(c.w);
    let pad = 24.0 * k;
    let gap = if w.text.is_empty() { 0.0 } else { 8.0 * k };
    let h = pad * 2.0 + size * 0.86 + gap + p.h;
    let ac = if w.color == "#ffffff" { theme::ACCENT } else { col(&w.color, theme::ACCENT) };
    uikit::band(out, 0.0, 0.0, bw, h, 0.42, theme::rgba(0x06, 0x09, 0x0e, 0xcc));
    // hairlines that grow out from the middle as it appears
    let t = uikit::ease(w.run.age / 0.7).max(0.02);
    for y in [0.0, h - 2.0 * k] {
        uikit::band(out, bw * 0.5 * (1.0 - t), y, bw * t, (2.0 * k).max(1.0), 0.5, ac);
    }
    let mid = pad + size * 0.43;
    spaced(out, (bw - tw) * 0.5, mid, &title, sans(size, ac).bold(0.8).halo(theme::HALO), size * 0.08);
    p.draw(out, (bw - p.w) * 0.5, pad + size * 0.86 + gap, p.w, 0.5, theme::TEXT, false, Some(theme::HALO));
    [bw, h]
}

/// A picture on a place in the world with its distance; at the edge, with an arrow, when the place is out of view.
fn marker(w: &Widget, c: &Ctx, out: &mut Vec<Glyph>) {
    let Some([x, y, cw, dist]) = w.run.clip else { return };
    let k = c.k * w.scale;
    let (cx, cy) = (c.w * 0.5, c.h * 0.5);
    // it moves inside an oval, which keeps it out of the corners where the rest of the HUD is
    let (rx, ry) = (cx - 78.0 * k, cy - 92.0 * k);
    let (mut dx, mut dy) = if cw > 0.05 {
        (x / cw * cx, -y / cw * cy)
    } else {
        // behind: turn the way it lies, along the bottom
        (x * 1e3, (y.abs() + cw.abs() * 0.4 + 1e-3) * 1e3)
    };
    let out_by = ((dx / rx).powi(2) + (dy / ry).powi(2)).sqrt();
    let off = out_by > 1.0 || cw <= 0.05;
    if off {
        let n = out_by.max(1e-6);
        dx /= n;
        dy /= n;
    }
    let (px, py) = ((cx + dx).round(), (cy + dy).round());
    // in the middle of the view it lets the player see past it
    let near = ((dx * dx + dy * dy).sqrt() / (90.0 * k)).clamp(0.0, 1.0);
    let a = 0.5 + 0.5 * near;
    let ac = if w.color == "#ffffff" { theme::WARN } else { col(&w.color, theme::WARN) };
    let id = icon_id(&w.icon).unwrap_or(IC_WAYPOINT);
    let s = 27.0 * k;
    if id == IC_WAYPOINT {
        world_icon(out, px, py, s, id, dim(ac, a));
    } else {
        let d = 38.0 * k;
        uikit::rect(out, px - d * 0.5, py - d * 0.5, d, d, d * 0.5, dim(theme::rgba(0x0c, 0x11, 0x18, 0xd0), a));
        uikit::ring(out, px - d * 0.5, py - d * 0.5, d, d, d * 0.5, 2.0 * k, dim(ac, a));
        uikit::icon(out, px - s * 0.37, py - s * 0.37, s * 0.74, s * 0.74, id, 0, dim(ac, a));
    }
    if off {
        let ang = dx.atan2(-dy);
        let (r, z) = (31.0 * k, 22.0 * k);
        let (ax, ay) = (px + ang.sin() * r, py - ang.cos() * r);
        out.push(Glyph { pos: [ax - z * 0.5, ay - z * 0.5], size: [z, z], ch: prompts::ARROW, color: ac, _pad: [ang.to_bits(), 0] });
    }
    let st = sans(16.0 * k, dim(theme::TEXT, a)).bold(0.5).halo(dim(theme::HALO, a));
    // the words keep to the side away from the edge the arrow points at
    let below = !(off && dy > ry * 0.5);
    let ty = if below { py + 31.0 * k } else { py - 31.0 * k };
    uikit::text_centre(out, px, ty, &metres(dist), st);
    if !w.text.is_empty() {
        let t = uikit::fit(&w.text, Font::Sans, st.size, 220.0 * k);
        let half = uikit::width(&t, Font::Sans, st.size) * 0.5 + 8.0 * k;
        let tx = px.clamp(half, (c.w - half).max(half));
        uikit::text_centre(out, tx, if below { ty + 19.0 * k } else { ty - 19.0 * k }, &t, st);
    }
}

// ------------------------------------------------------------------ placing

fn anchor(a: &str) -> (f32, f32) {
    match a {
        "top_left" => (0.0, 0.0),
        "top" => (0.5, 0.0),
        "top_right" => (1.0, 0.0),
        "left" => (0.0, 0.5),
        "center" => (0.5, 0.5),
        "right" => (1.0, 0.5),
        "bottom_left" => (0.0, 1.0),
        "bottom" => (0.5, 1.0),
        _ => (1.0, 1.0),
    }
}

type Rect = [f32; 4];

fn hits(a: &Rect, b: &Rect, gap: f32) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] + gap && b[1] < a[1] + a[3] + gap
}

fn context<'a>(ui: &GameUi, width: u32, height: u32, input: &'a InputMap, scale: f32) -> Ctx<'a> {
    let (w, h) = (width as f32, height as f32);
    // a window narrower than 4:3 counts as less tall, so what fits side by side still does
    let tall = h.min(w * 0.75);
    Ctx {
        w,
        h,
        // (a small window cannot grow the HUD as far: the corners would run into each other)
        k: (uikit::ui_scale(tall.max(1.0) as u32) * scale).min((tall / 720.0).max(0.75)),
        kp: tall / 1080.0 * scale,
        sub: ui.subtitle_scale.clamp(0.5, 3.0),
        input,
        fam: input.prompt_family(),
        clock: ui.clock,
    }
}

/// Every visible widget with its glyphs and its box, lowest layer first.
fn arrange<'a>(ui: &'a GameUi, width: u32, height: u32, input: &InputMap) -> Vec<(&'a str, Vec<Glyph>, Rect)> {
    let scale = ui.scale.clamp(0.5, 2.0);
    let hud = context(ui, width, height, input, scale);
    // cutscene overlays and full-screen panels cover the picture: they keep their size
    let plain = context(ui, width, height, input, 1.0);
    let mut list: Vec<(&String, &Widget)> = ui.widgets.iter().filter(|(_, w)| w.visible).collect();
    list.sort_by_key(|(_, w)| w.layer);
    let mut out: Vec<(&str, Vec<Glyph>, Rect)> = Vec::with_capacity(list.len());
    // boxes that prompts and messages keep clear of: whatever is being said, then each other
    let mut taken: Vec<Rect> = vec![];
    let mut feed: Vec<(&str, f32)> = vec![];
    let speaks = |id: &str, w: &Widget| w.kind == "dialogue" || id.starts_with("cine.subtitle");
    let yields = |id: &str, w: &Widget| w.kind == "prompt" || (w.kind == "text" && w.anchor == "bottom" && !id.starts_with("cine."));
    for (id, w) in &list {
        let full = id.starts_with("cine.") || (w.kind == "panel" && w.size[0] >= 1600.0);
        let c = if full { &plain } else { &hud };
        let mut g = vec![];
        if w.kind == "marker" {
            marker(w, c, &mut g);
            out.push((id.as_str(), g, [0.0; 4]));
            continue;
        }
        let [bw, bh] = build(id, w, c, &mut g);
        let (ax, ay) = anchor(&w.anchor);
        // the anchor point of the box sits on the anchor point of the window
        let mut x = c.w * ax - bw * ax + w.offset[0] * c.kp;
        let mut y = c.h * ay - bh * ay + w.offset[1] * c.kp;
        if w.kind == "notice" {
            // the feed: each under the one before, closing up as one fades away
            let y0 = c.h * ay + w.offset[1] * c.kp;
            let at = match feed.iter().position(|f| f.0 == w.anchor) {
                Some(i) => i,
                None => {
                    feed.push((w.anchor.as_str(), 0.0));
                    feed.len() - 1
                }
            };
            y = y0 + feed[at].1;
            let left = if w.seconds > 0.0 { uikit::ease(w.seconds / FADE_OUT) } else { 1.0 };
            feed[at].1 += (bh + 9.0 * c.k) * left * uikit::ease(w.run.age / 0.2);
            x -= (1.0 - uikit::ease(w.run.age / 0.3)) * 60.0 * c.k * if ax > 0.6 { -1.0 } else { 1.0 };
        }
        match w.kind.as_str() {
            "panel" | "bar" => {}
            // text may scroll up or down out of the window (credits), never sideways
            "text" => x = keep(x, bw, c.w, 0.0),
            kind => {
                let m = if matches!(kind, "banner" | "dialogue") { 0.0 } else { 6.0 * c.k };
                if kind != "notice" {
                    x = keep(x, bw, c.w, m);
                }
                y = keep(y, bh, c.h, m);
            }
        }
        out.push((id.as_str(), g, [x, y, bw, bh]));
        if speaks(id, w) {
            taken.push([x, y, bw, bh]);
        }
    }
    let gap = 10.0 * hud.k;
    for ((id, w), (_, _, r)) in list.iter().zip(out.iter_mut()) {
        if !yields(id, w) {
            continue;
        }
        // up, until it is clear
        for _ in 0..taken.len() {
            let Some(t) = taken.iter().find(|t| hits(r, t, gap - 0.5)) else { break };
            r[1] = t[1] - r[3] - gap;
        }
        taken.push(*r);
    }
    // the rest of the HUD: a marker behind it steps back, so neither spoils the other's words
    let solid: Vec<Rect> = list.iter().zip(&out).filter(|((_, w), _)| !matches!(w.kind.as_str(), "marker" | "icon" | "text" | "panel")).map(|(_, o)| o.2).collect();
    for ((_, w), (_, g, r)) in list.iter().zip(out.iter_mut()) {
        // whole pixels: letters stay crisp
        let (mut dx, mut dy, mut a) = (r[0].round(), r[1].round(), 1.0);
        if w.fade_in > 0.0 {
            a *= uikit::ease(w.run.age / w.fade_in);
        }
        if w.kind == "notice" {
            a *= uikit::ease(w.run.age / 0.2);
        }
        // something on a timer (a toast) fades and sinks a little as it goes
        if w.seconds > 0.0 && w.seconds < FADE_OUT {
            let t = uikit::ease(w.seconds / FADE_OUT);
            a *= t;
            dy += (1.0 - t) * 10.0 * hud.k;
        }
        if w.kind == "marker" {
            (dx, dy) = (0.0, 0.0);
            let b = g.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, q| [b[0].min(q.pos[0]), b[1].min(q.pos[1]), b[2].max(q.pos[0] + q.size[0]), b[3].max(q.pos[1] + q.size[1])]);
            if solid.iter().any(|s| hits(s, &[b[0], b[1], b[2] - b[0], b[3] - b[1]], 0.0)) {
                a *= 0.3;
            }
        }
        if a < 1.0 {
            uikit::fade(g, a, dx, dy);
        } else {
            for g in g.iter_mut() {
                g.pos[0] += dx;
                g.pos[1] += dy;
            }
        }
    }
    out
}

/// Move a stretch so that it lies inside the window; its start when it is longer than the window.
fn keep(x: f32, len: f32, window: f32, margin: f32) -> f32 {
    if len > window - margin * 2.0 { ((window - len) * 0.5).max(0.0) } else { x.clamp(margin, window - margin - len) }
}

/// Where every visible widget is: id and box (x, y, width, height).
#[cfg(test)]
pub fn layout(ui: &GameUi, width: u32, height: u32, input: &InputMap) -> Vec<(String, Rect)> {
    arrange(ui, width, height, input).into_iter().map(|(id, _, r)| (id.to_string(), r)).collect()
}

pub fn draw(ui: &GameUi, width: u32, height: u32, input: &InputMap, out: &mut Vec<Glyph>) {
    let start = out.len();
    for (_, g, _) in arrange(ui, width, height, input) {
        out.extend(g);
    }
    // leave room for the engine's own HUD in the glyph buffer
    out.truncate(start + MAX_GLYPHS_UI);
}
