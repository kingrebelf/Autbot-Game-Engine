//! What every screen of the engine's own interface is drawn with: real fonts, shapes and one
//! colour theme.
//!
//! Text is set in two typefaces that are compiled into the executable: Inter (menus, prompts,
//! labels) and JetBrains Mono (console, statistics). At start-up each glyph is turned into a
//! signed distance field in one atlas, so the same texture gives sharp, anti-aliased text at any
//! size, in bold, and with a soft dark halo for text that sits on top of the world. Advances and
//! kerning are known without a GPU, so layout code and tests can measure text.
//!
//! Everything ends up as `Glyph` instances for `shaders/text.wgsl`.

use crate::renderer::Glyph;
use std::sync::LazyLock;

/// Atlas cell in pixels, the size glyphs are set at inside it, and how far the distance field reaches.
pub const CELL: usize = 64;
pub const EM: f32 = 40.0;
pub const SPREAD: f32 = 6.0;
/// Where the pen position and the baseline sit inside a cell.
const ORIGIN: [f32; 2] = [10.0, 45.0];
pub const ATLAS_W: usize = CELL * 16;
pub const ATLAS_H: usize = CELL * 24;
const FIRST: u32 = 32;
/// ASCII, then Latin-1 (accented letters and the punctuation of European languages).
const COUNT: usize = 192;
/// Glyph codes of characters: `FIRST` plus the character's place in the atlas.
pub const CHARS: std::ops::Range<u32> = FIRST..FIRST + COUNT as u32;

/// The character in cell `i` of a face.
fn char_at(i: usize) -> char {
    let i = i as u32;
    char::from_u32(if i < 96 { FIRST + i } else { 0xA0 + i - 96 }).unwrap_or(' ')
}

/// Glyph codes of shapes (see shaders/text.wgsl).
pub const CH_ICON: u32 = 0xFFFF_FF03;
pub const CH_SHADOW: u32 = 0xFFFF_FF04;
pub const CH_GRADIENT: u32 = 0xFFFF_FF05;
pub const CH_BAND: u32 = 0xFFFF_FF06;
/// Icons drawn by the shader that the menus use.
pub const IC_CHEVRON_LEFT: u32 = 9;
pub const IC_CHEVRON_RIGHT: u32 = 10;
pub const IC_CHECK: u32 = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Inter: everything a player reads.
    Sans = 1,
    /// JetBrains Mono: console and statistics, where columns must line up.
    Mono = 2,
}

struct Face {
    /// advance of each character, in ems
    adv: [f32; COUNT],
    /// kerning between pairs, in ems (from the font's `kern` table, when it has one)
    kern: Vec<f32>,
    /// height of a capital letter, in ems
    cap: f32,
}

struct Fonts {
    faces: [Face; 2],
    atlas: Vec<u8>,
}

static INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.otf");
static MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Medium.ttf");

static FONTS: LazyLock<Fonts> = LazyLock::new(build);

/// One-dimensional squared distance transform (Felzenszwalb and Huttenlocher).
fn edt_1d(f: &[f32], out: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        loop {
            let p = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[p] + (p * p) as f32)) / (2.0 * q as f32 - 2.0 * p as f32);
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = f32::INFINITY;
                break;
            }
        }
    }
    k = 0;
    for (q, o) in out.iter_mut().enumerate() {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let d = q as f32 - v[k] as f32;
        *o = d * d + f[v[k]];
    }
}

/// Distance in pixels from every pixel of an n x n mask to the nearest pixel where `inside` is `want`.
fn edt(inside: &[bool], n: usize, want: bool) -> Vec<f32> {
    const FAR: f32 = 1e9;
    let mut g: Vec<f32> = inside.iter().map(|&b| if b == want { 0.0 } else { FAR }).collect();
    let (mut f, mut out, mut v, mut z) = (vec![0.0; n], vec![0.0; n], vec![0usize; n], vec![0.0; n + 1]);
    for x in 0..n {
        for y in 0..n {
            f[y] = g[y * n + x];
        }
        edt_1d(&f, &mut out, &mut v, &mut z);
        for y in 0..n {
            g[y * n + x] = out[y];
        }
    }
    for y in 0..n {
        f.copy_from_slice(&g[y * n..(y + 1) * n]);
        edt_1d(&f, &mut out, &mut v, &mut z);
        for x in 0..n {
            g[y * n + x] = out[x].sqrt();
        }
    }
    g
}

fn build() -> Fonts {
    // glyphs are rasterised at SS times the atlas size and measured there
    const SS: usize = 4;
    let hi = CELL * SS;
    let mut atlas = vec![0u8; ATLAS_W * ATLAS_H];
    let mut faces = vec![];
    for (fi, bytes) in [INTER, MONO].into_iter().enumerate() {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings { scale: EM * SS as f32, ..Default::default() }).expect("the built-in fonts are valid");
        let mut adv = [0.0f32; COUNT];
        let mut kern = vec![0.0f32; COUNT * COUNT];
        let cap = font.metrics('H', 1000.0).height as f32 / 1000.0;
        let cells: Vec<(usize, Vec<u8>)> = {
            use rayon::prelude::*;
            (0..COUNT)
                .into_par_iter()
                .map(|i| {
                    let ch = char_at(i);
                    let (m, cov) = font.rasterize(ch, EM * SS as f32);
                    let mut inside = vec![false; hi * hi];
                    let x0 = ORIGIN[0] as i32 * SS as i32 + m.xmin;
                    let y0 = ORIGIN[1] as i32 * SS as i32 - m.ymin - m.height as i32;
                    for y in 0..m.height {
                        for x in 0..m.width {
                            let (px, py) = (x0 + x as i32, y0 + y as i32);
                            if px >= 0 && py >= 0 && (px as usize) < hi && (py as usize) < hi && cov[y * m.width + x] >= 128 {
                                inside[py as usize * hi + px as usize] = true;
                            }
                        }
                    }
                    let mut cell = vec![0u8; CELL * CELL];
                    if inside.iter().any(|&b| b) {
                        let to_in = edt(&inside, hi, true);
                        let to_out = edt(&inside, hi, false);
                        for y in 0..CELL {
                            for x in 0..CELL {
                                // the mean signed distance of the four samples around the texel centre
                                let mut d = 0.0;
                                for (dx, dy) in [(SS / 2 - 1, SS / 2 - 1), (SS / 2, SS / 2 - 1), (SS / 2 - 1, SS / 2), (SS / 2, SS / 2)] {
                                    let k = (y * SS + dy) * hi + x * SS + dx;
                                    d += if inside[k] { to_out[k] - 0.5 } else { 0.5 - to_in[k] };
                                }
                                let d = d / 4.0 / SS as f32;
                                cell[y * CELL + x] = ((0.5 + d / (2.0 * SPREAD)).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                            }
                        }
                    }
                    (i, cell)
                })
                .collect()
        };
        for (i, cell) in cells {
            let (cx, cy) = ((i % 16) * CELL, (i / 16 + fi * 12) * CELL);
            for y in 0..CELL {
                atlas[(cy + y) * ATLAS_W + cx..(cy + y) * ATLAS_W + cx + CELL].copy_from_slice(&cell[y * CELL..(y + 1) * CELL]);
            }
        }
        for i in 0..COUNT {
            let a = char_at(i);
            adv[i] = font.metrics(a, 1000.0).advance_width / 1000.0;
            for j in 0..COUNT {
                let b = char_at(j);
                kern[i * COUNT + j] = font.horizontal_kern(a, b, 1000.0).unwrap_or(0.0) / 1000.0;
            }
        }
        faces.push(Face { adv, kern, cap });
    }
    let mut it = faces.into_iter();
    Fonts { faces: [it.next().unwrap(), it.next().unwrap()], atlas }
}

/// The distance-field atlas (R8, ATLAS_W x ATLAS_H): Inter in the top twelve rows of cells, the
/// monospaced face in the bottom twelve.
pub fn atlas() -> &'static [u8] {
    &FONTS.atlas
}

fn face(f: Font) -> &'static Face {
    &FONTS.faces[f as usize - 1]
}

fn index(c: char) -> usize {
    // what writers' tools put in text: curly quotes, long dashes, odd spaces
    let c = match c {
        '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{2032}' => '\'',
        '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{2033}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' | '\u{ad}' => '-',
        '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{a0}' | '\t' => ' ',
        '\u{2022}' => '\u{b7}',
        c => c,
    } as u32;
    match c {
        0x20..=0x7E => (c - FIRST) as usize,
        0xA1..=0xFF => (c - 0xA0 + 96) as usize,
        // anything the fonts do not have is drawn as '?'
        _ => ('?' as u32 - FIRST) as usize,
    }
}

/// The atlas cells of a text; an ellipsis character is three dots.
fn cells(s: &str) -> impl Iterator<Item = usize> + '_ {
    s.chars().flat_map(|c| std::iter::repeat_n(if c == '\u{2026}' { index('.') } else { index(c) }, if c == '\u{2026}' { 3 } else { 1 }))
}

/// Width of `s` set at `size` pixels.
pub fn width(s: &str, font: Font, size: f32) -> f32 {
    let f = face(font);
    let mut w = 0.0;
    let mut prev: Option<usize> = None;
    for i in cells(s) {
        if let Some(p) = prev {
            w += f.kern[p * COUNT + i];
        }
        w += f.adv[i];
        prev = Some(i);
    }
    w * size
}

/// The longest prefix of `s` that fits in `max` pixels, ending in "..." when it was cut.
pub fn fit(s: &str, font: Font, size: f32, max: f32) -> String {
    if width(s, font, size) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let dots = width("...", font, size);
    for c in s.chars() {
        out.push(c);
        if width(&out, font, size) + dots > max {
            out.pop();
            break;
        }
    }
    out.push_str("...");
    out
}

/// How text is drawn.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub font: Font,
    /// font size in pixels (the em: capitals are about 0.73 of it)
    pub size: f32,
    pub color: u32,
    /// 0 = the face's own weight, 1 = clearly bold
    pub bold: f32,
    /// colour of a soft halo behind the text (0 = none), for text on top of the world
    pub halo: u32,
}

impl Style {
    pub const fn new(font: Font, size: f32, color: u32) -> Self {
        Style { font, size, color, bold: 0.0, halo: 0 }
    }
    pub const fn bold(mut self, b: f32) -> Self {
        self.bold = b;
        self
    }
    pub const fn halo(mut self, c: u32) -> Self {
        self.halo = c;
        self
    }
}

/// Draw `s` with its left edge at `x`, capitals centred on the line `cy`. Returns the width.
pub fn text_mid(out: &mut Vec<Glyph>, x: f32, cy: f32, s: &str, st: Style) -> f32 {
    let f = face(st.font);
    let k = st.size / EM;
    // whole pixels for the baseline and the start keep small text crisp
    let base = (cy + f.cap * st.size * 0.5).round();
    let mut pen = x.round();
    let x0 = pen;
    let cell = CELL as f32 * k;
    let p0 = st.font as u32 | (((st.bold.clamp(0.0, 1.0) * 255.0) as u32) << 8);
    let mut prev: Option<usize> = None;
    for i in cells(s) {
        if let Some(p) = prev {
            pen += f.kern[p * COUNT + i] * st.size;
        }
        if i != 0 {
            out.push(Glyph { pos: [pen - ORIGIN[0] * k, base - ORIGIN[1] * k], size: [cell, cell], ch: FIRST + i as u32, color: st.color, _pad: [p0, st.halo] });
        }
        pen += f.adv[i] * st.size;
        prev = Some(i);
    }
    pen - x0
}

/// Draw `s` in a line box whose top is `y` and whose height is the font size.
pub fn text(out: &mut Vec<Glyph>, x: f32, y: f32, s: &str, st: Style) -> f32 {
    text_mid(out, x, y + st.size * 0.5, s, st)
}

/// Draw `s` with its right edge at `x`.
pub fn text_right(out: &mut Vec<Glyph>, x: f32, cy: f32, s: &str, st: Style) -> f32 {
    let w = width(s, st.font, st.size);
    text_mid(out, x - w, cy, s, st);
    w
}

/// Draw `s` centred on (`cx`, `cy`).
pub fn text_centre(out: &mut Vec<Glyph>, cx: f32, cy: f32, s: &str, st: Style) -> f32 {
    let w = width(s, st.font, st.size);
    text_mid(out, cx - w * 0.5, cy, s, st);
    w
}

/// Software text for pictures made on the CPU (maps): calls `put(x, y, fill, halo)` for every
/// pixel the text touches, with the coverage of the letters and of a soft halo around them (`halo_px` > 0 turns it on).
pub fn raster(x: f32, cy: f32, s: &str, font: Font, size: f32, bold: f32, halo_px: f32, put: &mut impl FnMut(i32, i32, f32, f32)) {
    let f = face(font);
    let a = atlas();
    let k = size / EM;
    let base = (cy + f.cap * size * 0.5).round();
    let mut pen = x.round();
    let reach = SPREAD * k;
    for i in cells(s) {
        if i != 0 {
            let (cx, cyc) = (((i % 16) * CELL) as f32, ((i / 16 + (font as usize - 1) * 12) * CELL) as f32);
            let (x0, y0) = (pen - ORIGIN[0] * k, base - ORIGIN[1] * k);
            for py in y0.floor() as i32..(y0 + CELL as f32 * k).ceil() as i32 {
                for px in x0.floor() as i32..(x0 + CELL as f32 * k).ceil() as i32 {
                    // bilinear sample of the cell at this pixel's centre
                    let u = ((px as f32 + 0.5 - x0) / k - 0.5).clamp(0.0, CELL as f32 - 1.001);
                    let v = ((py as f32 + 0.5 - y0) / k - 0.5).clamp(0.0, CELL as f32 - 1.001);
                    let (ui, vi) = (u as usize, v as usize);
                    let (fu, fv) = (u - ui as f32, v - vi as f32);
                    let at = |dx: usize, dy: usize| a[(cyc as usize + vi + dy) * ATLAS_W + cx as usize + ui + dx] as f32 / 255.0;
                    let sd = (at(0, 0) * (1.0 - fu) + at(1, 0) * fu) * (1.0 - fv) + (at(0, 1) * (1.0 - fu) + at(1, 1) * fu) * fv;
                    let d = (sd - 0.5) * 2.0 * reach + bold * 0.045 * size;
                    let fill = (d + 0.5).clamp(0.0, 1.0);
                    // a glow that is solid at the letter and gone where the distance field ends
                    let t = ((d - 0.5 + reach) / reach).clamp(0.0, 1.0);
                    let halo = if halo_px > 0.0 { t * (2.0 - t) } else { 0.0 };
                    if fill > 0.0 || halo > 0.0 {
                        put(px, py, fill, halo);
                    }
                }
            }
        }
        pen += f.adv[i] * size;
    }
}

// ------------------------------------------------------------------ shapes

/// A filled rounded rectangle.
pub fn rect(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: 0, color, _pad: [radius.max(0.01).to_bits(), 0f32.to_bits()] });
}

/// The outline of a rounded rectangle, `line` pixels wide, drawn inside its edge.
pub fn ring(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, line: f32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: 0, color, _pad: [radius.max(0.01).to_bits(), line.to_bits()] });
}

/// A rounded rectangle whose colour runs from `top` to `bottom`.
pub fn gradient(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, top: u32, bottom: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: CH_GRADIENT, color: top, _pad: [radius.max(0.0).to_bits(), bottom] });
}

/// A strip of colour that fades away towards its left and right ends; `fade` = the share of the width at each end.
pub fn band(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, fade: f32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: CH_BAND, color, _pad: [fade.clamp(0.0, 0.5).to_bits(), 0] });
}

/// A soft shadow under a rounded rectangle: `blur` pixels of fall-off, dropped by `drop` pixels.
pub fn shadow(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, blur: f32, drop: f32, color: u32) {
    out.push(Glyph { pos: [x - blur, y - blur + drop], size: [w + blur * 2.0, h + blur * 2.0], ch: CH_SHADOW, color, _pad: [radius.to_bits(), blur.max(0.5).to_bits()] });
}

/// A shader icon (prompt icons 1-8, chevrons, check mark) in a box.
pub fn icon(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, id: u32, variant: u32, color: u32) {
    out.push(Glyph { pos: [x, y], size: [w, h], ch: CH_ICON, color, _pad: [id, variant] });
}

/// Fade glyphs to `a` of their opacity and shift them by (`dx`, `dy`): for things that appear and
/// go away smoothly.
pub fn fade(glyphs: &mut [Glyph], a: f32, dx: f32, dy: f32) {
    let a = a.clamp(0.0, 1.0);
    let scale = |c: u32| (c & 0x00ff_ffff) | ((((c >> 24) as f32 * a) as u32) << 24);
    for g in glyphs {
        g.pos[0] += dx;
        g.pos[1] += dy;
        g.color = scale(g.color);
        // a second colour rides in pad1: a letter's halo, a gradient's lower end
        if CHARS.contains(&g.ch) || g.ch == CH_GRADIENT {
            g._pad[1] = scale(g._pad[1]);
        }
    }
}

/// Smooth start and stop for a 0..1 animation.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

/// A surface for interface content: shadow, dark translucent body, a hairline edge and a faint
/// highlight along the top.
pub fn card(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, k: f32) {
    shadow(out, x, y, w, h, radius, 28.0 * k, 10.0 * k, theme::SHADOW);
    gradient(out, x, y, w, h, radius, theme::SURFACE_TOP, theme::SURFACE);
    ring(out, x, y, w, h, radius, k.max(1.0), theme::EDGE);
}

/// A small translucent plate behind text that sits on the world (HUD, hints, toasts).
pub fn plate(out: &mut Vec<Glyph>, x: f32, y: f32, w: f32, h: f32, radius: f32, k: f32) {
    shadow(out, x, y, w, h, radius, 12.0 * k, 4.0 * k, theme::SHADOW_SOFT);
    rect(out, x, y, w, h, radius, theme::PLATE);
    ring(out, x, y, w, h, radius, k.max(1.0), theme::EDGE);
}

/// Interface scale for a window `h` pixels tall: 1 at 1080p, never so small that text is unreadable
/// (a 720p window gets 0.75, which keeps the smallest text at 11 px).
pub fn ui_scale(h: u32) -> f32 {
    (h as f32 / 1080.0).clamp(0.75, 3.0)
}

/// The engine's colours (0xAABBGGRR, sRGB), from the Autbot splash: brand green on deep navy.
pub mod theme {
    pub const fn rgba(r: u32, g: u32, b: u32, a: u32) -> u32 {
        (a << 24) | (b << 16) | (g << 8) | r
    }
    /// Same colour with another alpha.
    pub const fn alpha(c: u32, a: u32) -> u32 {
        (c & 0x00ff_ffff) | (a << 24)
    }
    pub const ACCENT: u32 = rgba(0xb8, 0xf0, 0x7a, 0xff);
    pub const ACCENT_DEEP: u32 = rgba(0x6f, 0xc2, 0x4a, 0xff);
    pub const TEXT: u32 = rgba(0xf2, 0xf5, 0xf8, 0xff);
    pub const TEXT_DIM: u32 = rgba(0xa9, 0xb4, 0xc2, 0xff);
    pub const TEXT_FAINT: u32 = rgba(0x73, 0x7f, 0x8f, 0xff);
    pub const WARN: u32 = rgba(0xff, 0xd1, 0x66, 0xff);
    pub const BAD: u32 = rgba(0xff, 0x7a, 0x6b, 0xff);
    pub const SURFACE_TOP: u32 = rgba(0x1a, 0x21, 0x2c, 0xf2);
    pub const SURFACE: u32 = rgba(0x0e, 0x13, 0x1a, 0xf4);
    pub const PLATE: u32 = rgba(0x0c, 0x11, 0x18, 0xb8);
    pub const EDGE: u32 = rgba(0xff, 0xff, 0xff, 0x24);
    pub const HAIRLINE: u32 = rgba(0xff, 0xff, 0xff, 0x16);
    pub const RAISED: u32 = rgba(0xff, 0xff, 0xff, 0x12);
    pub const TRACK: u32 = rgba(0xff, 0xff, 0xff, 0x22);
    pub const SELECT: u32 = rgba(0xb8, 0xf0, 0x7a, 0x24);
    pub const SCRIM: u32 = rgba(0x04, 0x07, 0x0c, 0x9c);
    pub const SHADOW: u32 = rgba(0, 0, 0, 0x90);
    pub const SHADOW_SOFT: u32 = rgba(0, 0, 0, 0x50);
    /// Halo behind text drawn straight on the world.
    pub const HALO: u32 = rgba(0, 0, 0, 0xb0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fonts_load_and_measure() {
        // proportional: an i is much narrower than an m
        assert!(width("i", Font::Sans, 20.0) < width("m", Font::Sans, 20.0) * 0.5);
        // monospaced: every character advances the same
        assert_eq!(width("iiii", Font::Mono, 20.0), width("mmmm", Font::Mono, 20.0));
        // width scales with size
        let w = width("Autbot Engine", Font::Sans, 10.0);
        assert!((width("Autbot Engine", Font::Sans, 30.0) - w * 3.0).abs() < 1e-3);
        assert!(w > 40.0 && w < 80.0, "{w}");
    }

    #[test]
    fn atlas_has_a_distance_field_for_every_glyph() {
        let a = atlas();
        assert_eq!(a.len(), ATLAS_W * ATLAS_H);
        for fi in 0..2 {
            for i in (1..COUNT - 1).filter(|i| !matches!(char_at(*i), '\u{7f}' | '\u{a0}' | '\u{ad}')) {
                let (cx, cy) = ((i % 16) * CELL, (i / 16 + fi * 12) * CELL);
                let mut inside = 0;
                for y in 0..CELL {
                    for x in 0..CELL {
                        let v = a[(cy + y) * ATLAS_W + cx + x];
                        inside += (v > 128) as u32;
                        // nothing may touch the cell's edge, or neighbours would bleed into each other
                        if x == 0 || y == 0 || x == CELL - 1 || y == CELL - 1 {
                            assert!(v < 100, "font {fi} glyph {} reaches the edge of its cell", char_at(i));
                        }
                    }
                }
                assert!(inside > 8, "font {fi} glyph {} is empty", char_at(i));
            }
        }
    }

    #[test]
    fn fade_scales_alpha_and_moves() {
        let mut g = vec![];
        rect(&mut g, 10.0, 10.0, 5.0, 5.0, 1.0, 0x80ff_ffff);
        text(&mut g, 0.0, 0.0, "a", Style::new(Font::Sans, 20.0, 0xff00_ff00).halo(0xc000_0000));
        gradient(&mut g, 0.0, 0.0, 5.0, 5.0, 0.0, 0xff11_2233, 0xff44_5566);
        fade(&mut g, 0.5, 2.0, -3.0);
        assert_eq!(g[0].pos, [12.0, 7.0]);
        assert_eq!(g[0].color, 0x40ff_ffff);
        assert_eq!(g[0]._pad[0], 1.0f32.to_bits(), "a shape's radius is not a colour");
        assert_eq!((g[1].color >> 24, g[1]._pad[1] >> 24), (0x7f, 0x60));
        assert_eq!(g[2]._pad[1], 0x7f44_5566);
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!(ease(0.5) > 0.5);
    }

    #[test]
    fn text_is_placed_where_asked() {
        let mut g = vec![];
        let st = Style::new(Font::Sans, 24.0, theme::TEXT);
        let w = text_mid(&mut g, 100.0, 50.0, "Play now", st);
        assert_eq!(g.len(), 7, "spaces draw nothing");
        assert!((w - width("Play now", Font::Sans, 24.0)).abs() < 1e-3);
        let mut r = vec![];
        text_right(&mut r, 400.0, 50.0, "Play now", st);
        assert!((r[0].pos[0] - g[0].pos[0] - (300.0 - w)).abs() <= 1.0);
        // unknown characters become '?', never a missing glyph
        let mut u = vec![];
        text(&mut u, 0.0, 0.0, "\u{4e2d}", st);
        assert_eq!(u[0].ch, '?' as u32);
        // accented letters are letters, and an ellipsis is three dots
        u.clear();
        text(&mut u, 0.0, 0.0, "\u{e9}", st);
        assert!(CHARS.contains(&u[0].ch) && u[0].ch != '?' as u32);
        assert_eq!(width("a\u{2026}", Font::Sans, 20.0), width("a...", Font::Sans, 20.0));
        assert_eq!(width("don\u{2019}t", Font::Sans, 20.0), width("don't", Font::Sans, 20.0));
        assert_eq!(fit("a long line of text", Font::Sans, 20.0, 60.0).chars().rev().take(3).collect::<String>(), "...");
        assert_eq!(fit("short", Font::Sans, 20.0, 600.0), "short");
    }
}
