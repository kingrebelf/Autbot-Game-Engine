//! Maps: area maps (a town, a forest, a region), world maps (a whole planet, as a globe or
//! flat), solar-system maps, galaxy maps and building floor plans, in any map style
//! (see `style.rs`). Everything is drawn on the CPU from the same procedural data the
//! renderer uses, so a map always matches the world. See docs/MAPS.md.

pub mod canvas;
pub mod style;

use crate::nav::ground::{Ground, Surface};
use crate::nav::world::{Building, NavWorld};
use canvas::{fbm, hash2, mix, mul, vnoise, Canvas, Rgb};
use glam::DVec3;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use style::{Col, Style};

pub const KINDS: &[&str] = &["area", "world", "system", "galaxy", "interior"];

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Marker {
    /// [x, z] in the site frame (area maps), or use lat/lon (world maps)
    pub pos: Option<[f32; 2]>,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    pub label: String,
    /// pin, dot, star, flag, x, house, skull, castle, tree, ring, or a path to a .png icon
    pub icon: String,
    pub color: Option<Col>,
    /// icon size in pixels (default 14)
    pub size: f32,
}

#[derive(Clone, Debug, Default)]
pub struct RouteLine {
    pub points: Vec<[f32; 2]>,
    pub color: Option<Rgb>,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub markers: Vec<Marker>,
    pub routes: Vec<RouteLine>,
    /// position and yaw (degrees, 0 = north)
    pub player: Option<([f32; 2], f32)>,
    pub npcs: Vec<([f32; 2], String)>,
    /// railway lines
    pub rails: Vec<Vec<[f32; 2]>>,
    /// lat/lon of the player for world maps
    pub player_ll: Option<[f64; 2]>,
    /// roads on world maps, as directions from the planet's middle: 2 = main, 1 = lesser, 0 = by sea
    pub lines: Vec<(Vec<DVec3>, u8)>,
}

/// Where pixels are in the world: returned with every map so agents can place things on it.
#[derive(Clone, Debug, Serialize)]
pub struct GeoRef {
    pub kind: String,
    pub width: u32,
    pub height: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<[f32; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metres_per_pixel: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rotation_deg: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center_latlon: Option<[f64; 2]>,
    pub note: String,
}

// ------------------------------------------------------------------ shared finishing

struct Icons {
    cache: std::collections::HashMap<String, Option<image::RgbaImage>>,
}

impl Icons {
    fn get(&mut self, path: &str) -> Option<&image::RgbaImage> {
        if !self.cache.contains_key(path) {
            let img = crate::agent::check_path(path, None).ok().and_then(|p| image::open(p).ok()).map(|i| i.to_rgba8());
            self.cache.insert(path.to_string(), img);
        }
        self.cache.get(path).and_then(|x| x.as_ref())
    }
}

fn draw_icon(cv: &mut Canvas, icons: &mut Icons, at: [f32; 2], icon: &str, size: f32, col: Rgb, st: &Style) {
    let s = if size > 0.0 { size } else { 14.0 };
    let ink = st.ink.0;
    let outline = st.halo.map(|h| h.0).unwrap_or(mix(col, [0.0; 3], 0.6));
    let [x, y] = at;
    match icon {
        "" | "pin" => {
            // teardrop pin: point at the location
            cv.circle([x, y - s * 0.95], s * 0.5 + 1.2, outline, 1.0);
            cv.polygon(&[[x - s * 0.42, y - s * 0.8], [x + s * 0.42, y - s * 0.8], [x, y]], col, 1.0);
            cv.circle([x, y - s * 0.95], s * 0.5, col, 1.0);
            cv.circle([x, y - s * 0.95], s * 0.2, outline, 1.0);
        }
        "dot" => {
            cv.circle(at, s * 0.45 + 1.5, outline, 1.0);
            cv.circle(at, s * 0.45, col, 1.0);
        }
        "ring" => cv.ring(at, s * 0.5, 2.0, col, 1.0),
        "star" => {
            let pts: Vec<[f32; 2]> = (0..10)
                .map(|k| {
                    let r = if k % 2 == 0 { s * 0.6 } else { s * 0.25 };
                    let a = k as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
                    [x + a.cos() * r, y + a.sin() * r]
                })
                .collect();
            cv.polygon(&pts, col, 1.0);
        }
        "x" | "treasure" => {
            cv.line([x - s * 0.45, y - s * 0.45], [x + s * 0.45, y + s * 0.45], s * 0.22, col, 1.0);
            cv.line([x - s * 0.45, y + s * 0.45], [x + s * 0.45, y - s * 0.45], s * 0.22, col, 1.0);
        }
        "flag" => {
            cv.line([x, y], [x, y - s * 1.2], 1.6, ink, 1.0);
            cv.polygon(&[[x, y - s * 1.2], [x + s * 0.8, y - s * 0.95], [x, y - s * 0.7]], col, 1.0);
        }
        "house" | "town" => {
            cv.rect(x - s * 0.4, y - s * 0.3, x + s * 0.4, y + s * 0.35, col, 1.0);
            cv.polygon(&[[x - s * 0.55, y - s * 0.25], [x, y - s * 0.7], [x + s * 0.55, y - s * 0.25]], mix(col, [0.0; 3], 0.3), 1.0);
        }
        "castle" => {
            cv.rect(x - s * 0.5, y - s * 0.4, x + s * 0.5, y + s * 0.35, col, 1.0);
            for k in 0..3 {
                let cx = x - s * 0.5 + s * 0.15 + k as f32 * s * 0.35;
                cv.rect(cx - s * 0.12, y - s * 0.65, cx + s * 0.12, y - s * 0.4, col, 1.0);
            }
        }
        "skull" => {
            cv.circle([x, y - s * 0.1], s * 0.4, col, 1.0);
            cv.rect(x - s * 0.22, y + s * 0.1, x + s * 0.22, y + s * 0.4, col, 1.0);
            cv.circle([x - s * 0.15, y - s * 0.12], s * 0.1, outline, 1.0);
            cv.circle([x + s * 0.15, y - s * 0.12], s * 0.1, outline, 1.0);
        }
        "tree" => {
            cv.line([x, y], [x, y - s * 0.4], 1.5, ink, 1.0);
            cv.circle([x, y - s * 0.6], s * 0.35, col, 1.0);
        }
        path => match icons.get(path) {
            Some(img) => {
                let (iw, ih) = (img.width() as f32, img.height() as f32);
                let k = s * 1.6 / iw.max(ih);
                let (w, h) = (iw * k, ih * k);
                for py in 0..h.ceil() as i32 {
                    for px in 0..w.ceil() as i32 {
                        let p = img.get_pixel(((px as f32 / k) as u32).min(img.width() - 1), ((py as f32 / k) as u32).min(img.height() - 1));
                        cv.blend((x - w * 0.5) as i32 + px, (y - h) as i32 + py, [p[0] as f32 / 255.0, p[1] as f32 / 255.0, p[2] as f32 / 255.0], p[3] as f32 / 255.0);
                    }
                }
            }
            None => {
                cv.circle(at, s * 0.45, col, 1.0);
            }
        },
    }
}

fn nice(v: f32) -> f32 {
    let p = 10f32.powf(v.log10().floor());
    let m = v / p;
    p * if m < 1.5 { 1.0 } else if m < 3.5 { 2.0 } else if m < 7.5 { 5.0 } else { 10.0 }
}

fn dist_label(m: f32, unit: &str) -> String {
    if unit == "ly" {
        return format!("{} ly", fmt_num(m));
    }
    if unit == "au" {
        return format!("{} AU", fmt_num(m));
    }
    if m >= 1000.0 { format!("{} km", fmt_num(m / 1000.0)) } else { format!("{} m", fmt_num(m)) }
}

fn fmt_num(v: f32) -> String {
    if v >= 100.0 || v.fract() == 0.0 { format!("{:.0}", v) } else { format!("{:.1}", v) }
}

fn compass(cv: &mut Canvas, st: &Style, rot_deg: f32) {
    if st.compass == "none" {
        return;
    }
    let ink = st.ink.0;
    let r = (cv.w.min(cv.h) as f32 * 0.06).clamp(14.0, 60.0);
    let c = [cv.w as f32 - r * 1.7 - 10.0 - border_inset(st), r * 2.0 + 10.0 + border_inset(st)];
    let a0 = (-rot_deg).to_radians();
    let dir = |a: f32, l: f32| [c[0] + (a0 + a).sin() * l, c[1] - (a0 + a).cos() * l];
    if st.compass == "rose" {
        cv.ring(c, r * 1.05, 1.2, ink, 0.9);
        cv.ring(c, r * 0.75, 0.8, ink, 0.6);
        for k in 0..16 {
            let a = k as f32 * std::f32::consts::PI / 8.0;
            let l = if k % 4 == 0 { r * 1.3 } else if k % 2 == 0 { r * 0.85 } else { r * 0.6 };
            let w = if k % 4 == 0 { r * 0.16 } else { r * 0.1 };
            let tip = dir(a, l);
            let left = dir(a - std::f32::consts::FRAC_PI_2, w);
            let right = dir(a + std::f32::consts::FRAC_PI_2, w);
            cv.polygon(&[left, tip, c], ink, 0.9);
            cv.polygon(&[right, tip, c], mix(ink, st.land.first().map(|x| x.0).unwrap_or([1.0; 3]), 0.6), 0.9);
        }
        let n = dir(0.0, r * 1.62);
        cv.text_centered(n[0], n[1], "N", (r / 14.0).max(1.0), ink, st.halo.map(|h| h.0));
    } else {
        let tip = dir(0.0, r);
        let tail = dir(std::f32::consts::PI, r * 0.7);
        let l = dir(-2.5, r * 0.6);
        let rr = dir(2.5, r * 0.6);
        let bg = st.halo.map(|h| h.0).unwrap_or(mix(ink, [1.0; 3], 0.8));
        cv.circle(c, r * 1.15, bg, 0.85);
        cv.polygon(&[tip, l, c], st.marker.0, 1.0);
        cv.polygon(&[tip, rr, c], mix(st.marker.0, [0.0; 3], 0.35), 1.0);
        cv.polygon(&[tail, l, c], mix(ink, bg, 0.4), 1.0);
        cv.polygon(&[tail, rr, c], ink, 1.0);
        let n = dir(0.0, r * 1.55);
        cv.text_centered(n[0], n[1], "N", (r / 16.0).max(1.0), ink, st.halo.map(|h| h.0));
    }
}

fn scale_bar(cv: &mut Canvas, st: &Style, units_per_px: f32, unit: &str) {
    if !st.scale_bar || !(units_per_px > 0.0) {
        return;
    }
    let target = cv.w as f32 * 0.18 * units_per_px;
    let len = nice(target);
    let px = len / units_per_px;
    let (x0, y) = (16.0 + border_inset(st), cv.h as f32 - 22.0 - border_inset(st));
    let ink = st.ink.0;
    let bg = st.halo.map(|h| h.0).unwrap_or(mix(ink, [1.0; 3], 0.85));
    cv.line([x0, y], [x0 + px, y], 6.0, bg, 0.8);
    for k in 0..4 {
        let a = x0 + px * k as f32 / 4.0;
        let b = x0 + px * (k + 1) as f32 / 4.0;
        cv.line([a, y], [b, y], 3.0, if k % 2 == 0 { ink } else { bg }, 1.0);
    }
    cv.line([x0, y - 5.0], [x0, y + 3.0], 1.2, ink, 1.0);
    cv.line([x0 + px, y - 5.0], [x0 + px, y + 3.0], 1.2, ink, 1.0);
    cv.text(x0 + px + 6.0, y - 5.0, &dist_label(len, unit), 1.25, ink, st.halo.map(|h| h.0));
}

fn border_inset(st: &Style) -> f32 {
    match st.border.as_str() {
        "ornate" => 26.0,
        "double" => 12.0,
        "line" => 6.0,
        _ => 0.0,
    }
}

fn border(cv: &mut Canvas, st: &Style) {
    let (w, h) = (cv.w as f32, cv.h as f32);
    let c = st.border_color.0;
    match st.border.as_str() {
        "line" => cv.rect_outline(3.0, 3.0, w - 3.0, h - 3.0, 2.0, c, 1.0),
        "double" => {
            cv.rect_outline(3.0, 3.0, w - 3.0, h - 3.0, 2.0, c, 1.0);
            cv.rect_outline(9.0, 9.0, w - 9.0, h - 9.0, 1.0, c, 1.0);
        }
        "ornate" => {
            let band = mix(st.paper_color.0, c, 0.12);
            cv.rect(0.0, 0.0, w, 20.0, band, 0.9);
            cv.rect(0.0, h - 20.0, w, h, band, 0.9);
            cv.rect(0.0, 0.0, 20.0, h, band, 0.9);
            cv.rect(w - 20.0, 0.0, w, h, band, 0.9);
            cv.rect_outline(3.0, 3.0, w - 3.0, h - 3.0, 2.5, c, 1.0);
            cv.rect_outline(20.0, 20.0, w - 20.0, h - 20.0, 1.5, c, 1.0);
            // alternating ticks in the band, like an old map's degree scale
            let step = 18.0;
            let mut k = 0;
            let mut x = 20.0;
            while x < w - 20.0 {
                let nx = (x + step).min(w - 20.0);
                if k % 2 == 0 {
                    cv.rect(x, 8.0, nx, 14.0, c, 0.85);
                    cv.rect(x, h - 14.0, nx, h - 8.0, c, 0.85);
                }
                x = nx;
                k += 1;
            }
            let mut y = 20.0;
            k = 0;
            while y < h - 20.0 {
                let ny = (y + step).min(h - 20.0);
                if k % 2 == 0 {
                    cv.rect(8.0, y, 14.0, ny, c, 0.85);
                    cv.rect(w - 14.0, y, w - 8.0, ny, c, 0.85);
                }
                y = ny;
                k += 1;
            }
            for (cx, cy) in [(11.0, 11.0), (w - 11.0, 11.0), (11.0, h - 11.0), (w - 11.0, h - 11.0)] {
                cv.polygon(&[[cx, cy - 9.0], [cx + 9.0, cy], [cx, cy + 9.0], [cx - 9.0, cy]], c, 1.0);
                cv.circle([cx, cy], 3.0, st.paper_color.0, 1.0);
            }
        }
        _ => {}
    }
}

fn title(cv: &mut Canvas, st: &Style, t: &str) {
    if t.is_empty() {
        return;
    }
    let s = st.title_scale * (cv.w as f32 / 1024.0).clamp(0.6, 1.6);
    let tw = Canvas::text_width(t, s);
    let y = 14.0 + border_inset(st);
    let x = (cv.w as f32 - tw) * 0.5;
    if st.name == "scroll" || st.border == "ornate" {
        // a cartouche: a scroll banner behind the title
        let (x0, x1, y0, y1) = (x - 22.0, x + tw + 22.0, y - 8.0, y + 8.0 * s + 8.0);
        let fill = st.paper_color.0;
        cv.polygon(&[[x0 - 14.0, y0 + 4.0], [x0, y0 + 4.0], [x0, y1 + 4.0], [x0 - 14.0, y1 + 4.0], [x0 - 6.0, (y0 + y1) * 0.5 + 4.0]], mix(fill, st.ink.0, 0.2), 1.0);
        cv.polygon(&[[x1 + 14.0, y0 + 4.0], [x1, y0 + 4.0], [x1, y1 + 4.0], [x1 + 14.0, y1 + 4.0], [x1 + 6.0, (y0 + y1) * 0.5 + 4.0]], mix(fill, st.ink.0, 0.2), 1.0);
        cv.rect(x0, y0, x1, y1, fill, 1.0);
        cv.rect_outline(x0, y0, x1, y1, 1.5, st.ink.0, 1.0);
        cv.text(x, y, t, s, st.ink.0, None);
    } else {
        let bg = st.halo.map(|h| h.0);
        if st.name == "modern" || st.name == "dark" {
            let fill = bg.unwrap_or([1.0; 3]);
            cv.rect(x - 14.0, y - 8.0, x + tw + 14.0, y + 8.0 * s + 8.0, fill, 0.92);
        }
        cv.text(x, y, t, s, st.ink.0, bg);
    }
}

/// Paper, textures and print effects, applied last.
fn finish(cv: &mut Canvas, st: &Style, round: bool, icons: &mut Icons) {
    let (w, h) = (cv.w, cv.h);
    let tex = st.paper_texture.as_ref().and_then(|p| icons.get(p).cloned());
    let sep = st.sepia.clamp(0.0, 1.0);
    let pap = st.paper.clamp(0.0, 1.0);
    let pc = st.paper_color.0;
    let vig = st.vignette.clamp(0.0, 1.0);
    let scan = st.scanlines.clamp(0.0, 1.0);
    let q = st.quantize;
    cv.px.par_chunks_mut(w as usize).enumerate().for_each(|(y, row)| {
        for (x, p) in row.iter_mut().enumerate() {
            let (fx, fy) = (x as f32, y as f32);
            let mut c = *p;
            if pap > 0.0 {
                let grain = vnoise(fx * 0.9, fy * 0.9, 3) * 0.5 + vnoise(fx * 0.23, fy * 0.23, 4) * 0.5;
                let stain = fbm(fx / 160.0, fy / 160.0, 4, 9);
                let fibre = vnoise(fx * 0.05, fy * 1.3, 11);
                let k = 0.86 + grain * 0.12 + fibre * 0.04 - (stain - 0.5).max(0.0) * 0.35;
                let paper = mul(pc, k);
                c = mix(c, [c[0] * paper[0] / pc[0].max(0.05), c[1] * paper[1] / pc[1].max(0.05), c[2] * paper[2] / pc[2].max(0.05)], pap);
            }
            if let Some(t) = &tex {
                let tp = t.get_pixel(x as u32 % t.width(), y as u32 % t.height());
                let tm = [tp[0] as f32 / 255.0, tp[1] as f32 / 255.0, tp[2] as f32 / 255.0];
                c = [c[0] * tm[0], c[1] * tm[1], c[2] * tm[2]];
            }
            if sep > 0.0 {
                let l = c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11;
                c = mix(c, [l * 1.07 + 0.05, l * 0.95 + 0.02, l * 0.75], sep);
            }
            if vig > 0.0 {
                let dx = fx / w as f32 - 0.5;
                let dy = fy / h as f32 - 0.5;
                let d = (dx * dx + dy * dy).sqrt() * 1.41;
                let k = 1.0 - vig * (d.powf(2.2) + (fbm(fx / 90.0, fy / 90.0, 3, 17) - 0.5) * 0.15 * pap).clamp(0.0, 1.0);
                c = mul(c, k);
            }
            if scan > 0.0 && y % 3 == 0 {
                c = mul(c, 1.0 - scan * 0.5);
            }
            if q > 1 {
                let l = (q - 1) as f32;
                c = [(c[0] * l).round() / l, (c[1] * l).round() / l, (c[2] * l).round() / l];
            }
            *p = c;
        }
    });
    if round {
        let (cx, cy, r) = (w as f32 * 0.5, h as f32 * 0.5, w.min(h) as f32 * 0.5 - 1.0);
        let edge = st.border_color.0;
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                if d > r - 3.0 {
                    let i = (y * w + x) as usize;
                    cv.px[i] = if d > r { [0.0; 3] } else { edge };
                }
            }
        }
    }
}

/// Big blocky pixels (retro styles). Applied before text so labels stay readable.
fn pixelate(cv: &mut Canvas, st: &Style) {
    if st.pixelate <= 1 {
        return;
    }
    let (w, h) = (cv.w, cv.h);
    let b = st.pixelate as i32;
    for by in (0..h as i32).step_by(b as usize) {
        for bx in (0..w as i32).step_by(b as usize) {
            let c = cv.get(bx + b / 2, by + b / 2);
            for y in by..(by + b).min(h as i32) {
                for x in bx..(bx + b).min(w as i32) {
                    cv.px[(y as u32 * w + x as u32) as usize] = c;
                }
            }
        }
    }
}

// ------------------------------------------------------------------ area maps

#[derive(Clone, Debug)]
pub struct AreaSpec {
    pub center: [f32; 2],
    /// metres across the width of the image
    pub size_m: f32,
    pub width: u32,
    pub height: u32,
    pub title: String,
    /// rotate so this heading points up (degrees, 0 = north up)
    pub heading: f32,
    pub labels: bool,
    /// draw floor plans of buildings when zoomed in this far (metres per pixel)
    pub plans_below_mpp: f32,
    /// skip compass, scale bar, title and border (minimaps)
    pub bare: bool,
}

impl Default for AreaSpec {
    fn default() -> Self {
        AreaSpec { center: [0.0; 2], size_m: 2000.0, width: 1024, height: 1024, title: String::new(), heading: 0.0, labels: true, plans_below_mpp: 0.12, bare: false }
    }
}

struct Grid {
    gw: usize,
    gh: usize,
    step: f32,
    s: Vec<Surface>,
}

impl Grid {
    fn at(&self, gx: f32, gy: f32) -> Surface {
        let (x0, y0) = (gx.floor().clamp(0.0, (self.gw - 2) as f32), gy.floor().clamp(0.0, (self.gh - 2) as f32));
        let (fx, fy) = ((gx - x0).clamp(0.0, 1.0), (gy - y0).clamp(0.0, 1.0));
        let (i, j) = (x0 as usize, y0 as usize);
        let a = &self.s[j * self.gw + i];
        let b = &self.s[j * self.gw + i + 1];
        let c = &self.s[(j + 1) * self.gw + i];
        let d = &self.s[(j + 1) * self.gw + i + 1];
        let l = |va: f32, vb: f32, vc: f32, vd: f32| (va * (1.0 - fx) + vb * fx) * (1.0 - fy) + (vc * (1.0 - fx) + vd * fx) * fy;
        let lc = |k: usize| l(a.color[k], b.color[k], c.color[k], d.color[k]);
        Surface {
            height: l(a.height, b.height, c.height, d.height),
            water: l(a.water, b.water, c.water, d.water),
            forest: l(a.forest, b.forest, c.forest, d.forest),
            conifer: l(a.conifer, b.conifer, c.conifer, d.conifer),
            slope: l(a.slope, b.slope, c.slope, d.slope),
            snow: l(a.snow, b.snow, c.snow, d.snow),
            rock: l(a.rock, b.rock, c.rock, d.rock),
            color: [lc(0), lc(1), lc(2)],
        }
    }
}

fn ramp(cols: &[Col], t: f32) -> Rgb {
    if cols.is_empty() {
        return [0.8; 3];
    }
    if cols.len() == 1 {
        return cols[0].0;
    }
    let t = t.clamp(0.0, 1.0) * (cols.len() - 1) as f32;
    let i = (t.floor() as usize).min(cols.len() - 2);
    mix(cols[i].0, cols[i + 1].0, t - i as f32)
}

/// Pixel <-> world transform of an area map.
#[derive(Clone, Copy)]
pub struct AreaXf {
    pub c: [f32; 2],
    pub mpp: f32,
    pub w: f32,
    pub h: f32,
    pub cos: f32,
    pub sin: f32,
}

impl AreaXf {
    pub fn new(spec: &AreaSpec) -> AreaXf {
        let a = spec.heading.to_radians();
        AreaXf { c: spec.center, mpp: spec.size_m / spec.width as f32, w: spec.width as f32, h: spec.height as f32, cos: a.cos(), sin: a.sin() }
    }
    /// pixel -> world (x east, z south)
    pub fn world(&self, px: f32, py: f32) -> [f32; 2] {
        let (u, v) = ((px - self.w * 0.5) * self.mpp, (py - self.h * 0.5) * self.mpp);
        // rotate the view so `heading` is up: screen up = -v
        [self.c[0] + u * self.cos - v * self.sin, self.c[1] + u * self.sin + v * self.cos]
    }
    pub fn pixel(&self, p: [f32; 2]) -> [f32; 2] {
        let (dx, dz) = (p[0] - self.c[0], p[1] - self.c[1]);
        let u = dx * self.cos + dz * self.sin;
        let v = -dx * self.sin + dz * self.cos;
        [u / self.mpp + self.w * 0.5, v / self.mpp + self.h * 0.5]
    }
}

pub fn render_area(ground: &dyn Ground, nav: &NavWorld, spec: &AreaSpec, st: &Style, ov: &Overlay) -> (Canvas, GeoRef) {
    let xf = AreaXf::new(spec);
    let (w, h) = (spec.width, spec.height);
    // (the ground is read at half the detail for large maps and for the minimap, whose roads and buildings stay sharp)
    let step = if (w * h) > 350_000 || (spec.bare && w >= 200) { 2.0 } else { 1.0 };
    let (gw, gh) = ((w as f32 / step).ceil() as usize + 2, (h as f32 / step).ceil() as usize + 2);
    let site = ground.site();
    let samples: Vec<Surface> = (0..gw * gh)
        .into_par_iter()
        .map(|k| {
            let (i, j) = (k % gw, k / gw);
            let p = xf.world(i as f32 * step, j as f32 * step);
            ground.surface_dir(site.dir(p[0] as f64, p[1] as f64))
        })
        .collect();
    let grid = Grid { gw, gh, step, s: samples };
    let sea = ground.sea_level();
    // visible height range for colour ramps
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for s in &grid.s {
        if s.water <= 0.0 {
            lo = lo.min(s.height);
            hi = hi.max(s.height);
        }
    }
    let base = sea.unwrap_or(lo).max(lo.min(sea.unwrap_or(lo)));
    let span = (hi - base).max(30.0);
    let mpp = xf.mpp;
    let bg = st.land.first().map(|c| c.0).unwrap_or([0.9; 3]);
    let mut cv = Canvas::new(w, h, bg);
    let ci = st.contour_interval;
    let land_mode = st.land_mode.as_str();
    let light = glam::Vec3::new(-1.0, 1.4, -1.0).normalize();
    cv.px.par_chunks_mut(w as usize).enumerate().for_each(|(py, row)| {
        for (px, out) in row.iter_mut().enumerate() {
            let (gx, gy) = (px as f32 / grid.step, py as f32 / grid.step);
            let s = grid.at(gx, gy);
            let mut c = if s.water > 0.0 {
                mix(st.water_shallow.0, st.water_deep.0, (s.water / 25.0).clamp(0.0, 1.0))
            } else {
                match land_mode {
                    "natural" => s.color,
                    "flat" => bg,
                    _ => mix(ramp(&st.land, (s.height - base) / span), [0.96, 0.97, 1.0], s.snow * 0.8),
                }
            };
            if s.water <= 0.0 && s.forest > 0.02 {
                match st.forest_symbols.as_str() {
                    "fill" | "trees" => {
                        let f = if st.forest_symbols == "trees" { (s.forest * 0.35).min(0.25) } else { s.forest };
                        let fc = if land_mode == "natural" { mix(st.forest.0, mul(st.forest.0, 0.7), s.conifer) } else { st.forest.0 };
                        c = mix(c, fc, (f * st.forest_opacity).clamp(0.0, 1.0));
                    }
                    "dots" => {
                        if (px % 4 == 0) && (py % 4 == 0) && hash2(px as i32, py as i32, 5) < s.forest {
                            c = mix(c, st.forest.0, st.forest_opacity);
                        }
                    }
                    _ => {}
                }
            }
            // hillshade from the sample grid's height gradient
            if st.hillshade > 0.0 {
                let e = 1.0;
                let hx = grid.at(gx + e, gy).height - grid.at(gx - e, gy).height;
                let hz = grid.at(gx, gy + e).height - grid.at(gx, gy - e).height;
                let d = 2.0 * e * grid.step * mpp;
                let n = glam::Vec3::new(-hx / d, 1.0, -hz / d).normalize();
                let shade = n.dot(light) / light.y.max(0.1);
                let k = if s.water > 0.0 { 0.3 } else { 1.0 };
                c = mul(c, 1.0 + (shade - 0.72) * st.hillshade * k);
            }
            // contours
            if ci > 0.0 && s.water <= 0.0 {
                let level = |h: f32| (h / ci).floor();
                let l0 = level(s.height);
                let r = grid.at(gx + 1.0 / grid.step, gy).height;
                let d = grid.at(gx, gy + 1.0 / grid.step).height;
                if level(r) != l0 || level(d) != l0 {
                    let major = (l0.max(level(r)).max(level(d)) as i64).rem_euclid(5) == 0;
                    c = mix(c, st.contour.0, if major { 0.85 } else { 0.5 });
                }
            }
            // coast and ripples (water-depth isolines near the shore)
            if st.coast_width > 0.0 || st.coast_ripples > 0 {
                let r = grid.at(gx + 1.0 / grid.step, gy).water;
                let d = grid.at(gx, gy + 1.0 / grid.step).water;
                let l = grid.at(gx - 1.0 / grid.step, gy).water;
                let u = grid.at(gx, gy - 1.0 / grid.step).water;
                let wet = |v: f32| v > 0.0;
                if st.coast_width > 0.0 && (wet(s.water) != wet(r) || wet(s.water) != wet(d) || wet(s.water) != wet(l) || wet(s.water) != wet(u)) {
                    c = mix(c, st.coast.0, 0.95);
                }
                for k in 1..=st.coast_ripples {
                    let iso = k as f32 * 1.6 * (mpp * 0.6).max(1.0);
                    let a = s.water > iso;
                    if s.water > 0.0 && (a != (r > iso) || a != (d > iso)) {
                        c = mix(c, st.coast.0, 0.6 / k as f32);
                    }
                }
            }
            *out = c;
        }
    });
    let mut icons = Icons { cache: Default::default() };
    // symbols: little trees and mountains (old maps)
    let symbols = w.min(h) >= 200;
    if symbols && (st.forest_symbols == "trees" || st.mountain_symbols) {
        let cell = 11.0f32;
        let tree_keep = if mpp < 1.0 { 0.45 } else { 1.0 };
        let mountains = st.mountain_symbols && mpp >= 1.5;
        let (nx, ny) = ((w as f32 / cell) as i32 + 1, (h as f32 / cell) as i32 + 1);
        let mut tree_pts = vec![];
        let mut peaks = vec![];
        for j in 0..ny {
            for i in 0..nx {
                let jx = (i as f32 + 0.15 + hash2(i, j, 21) * 0.7) * cell;
                let jy = (j as f32 + 0.15 + hash2(i, j, 22) * 0.7) * cell;
                let s = grid.at(jx / grid.step, jy / grid.step);
                if s.water > 0.0 {
                    continue;
                }
                if st.forest_symbols == "trees" && s.forest > 0.45 && hash2(i, j, 23) < s.forest * tree_keep {
                    tree_pts.push([jx, jy]);
                }
                if mountains && (i + j) % 3 == 0 && ((s.height - base) / span > 0.55 || s.slope > 0.25) && hash2(i, j, 24) < 0.8 {
                    peaks.push(([jx, jy], ((s.height - base) / span).clamp(0.3, 1.0)));
                }
            }
        }
        for p in tree_pts {
            let r = 3.2 + hash2(p[0] as i32, p[1] as i32, 9) * 1.2;
            cv.line([p[0], p[1] + r * 0.4], [p[0], p[1] + r * 1.4], 1.1, st.ink.0, 0.9);
            cv.circle(p, r + 0.8, st.ink.0, 0.85);
            cv.circle(p, r, mix(st.forest.0, bg, 0.25), 1.0);
        }
        peaks.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]));
        for (p, t) in peaks {
            let s = 9.0 + t * 12.0;
            let (l, top, r) = ([p[0] - s * 0.6, p[1] + s * 0.35], [p[0], p[1] - s * 0.65], [p[0] + s * 0.6, p[1] + s * 0.35]);
            cv.polygon(&[l, top, r], bg, 1.0);
            cv.polygon(&[top, r, [p[0] + s * 0.05, p[1] + s * 0.35]], mix(bg, st.ink.0, 0.3), 1.0);
            cv.polyline(&[l, top, r], 1.3, st.ink.0, 1.0, None, st.wobble * 0.4, p[0] as u32);
            if t > 0.8 {
                cv.polyline(&[[top[0] - s * 0.18, top[1] + s * 0.3], top, [top[0] + s * 0.18, top[1] + s * 0.3]], 1.0, st.ink.0, 0.8, None, 0.0, 0);
            }
        }
    }
    // grid
    if st.grid > 0.0 && !spec.bare {
        let g = st.grid.max(mpp * 30.0);
        let g = nice(g);
        let c0 = xf.world(0.0, 0.0);
        let rad = (w.max(h) as f32) * mpp;
        let (sx, sz) = (((c0[0] - rad) / g).floor() as i32, ((c0[1] - rad) / g).floor() as i32);
        let n = (rad * 3.0 / g) as i32 + 2;
        for k in 0..n {
            let x = (sx + k) as f32 * g;
            let z = (sz + k) as f32 * g;
            let a = xf.pixel([x, xf.c[1] - rad * 2.0]);
            let b = xf.pixel([x, xf.c[1] + rad * 2.0]);
            cv.line(a, b, 1.0, st.grid_color.0, 0.6);
            let a = xf.pixel([xf.c[0] - rad * 2.0, z]);
            let b = xf.pixel([xf.c[0] + rad * 2.0, z]);
            cv.line(a, b, 1.0, st.grid_color.0, 0.6);
        }
    }
    // roads: casings first, then fills, widest first
    let rn = &nav.roads;
    let mut order: Vec<usize> = (0..rn.edges.len()).collect();
    order.sort_by(|a, b| rn.edges[*b].kind.width.total_cmp(&rn.edges[*a].kind.width));
    let rw = |e: usize| if spec.bare { (rn.edges[e].kind.width / mpp).clamp(0.8, 3.0) } else { (rn.edges[e].kind.width / mpp).clamp(1.2, 14.0) * st.road_width.max(0.1) + 1.5 };
    for pass in 0..2 {
        for &e in &order {
            let ed = &rn.edges[e];
            let (a, b) = (xf.pixel(rn.nodes[ed.a]), xf.pixel(rn.nodes[ed.b]));
            if !ed.kind.vehicles {
                if pass == 1 {
                    cv.polyline(&[a, b], (rw(e) * 0.5).max(1.2), st.path.0, 0.95, Some([5.0, 3.0]), st.wobble * 0.5, e as u32);
                }
                continue;
            }
            if pass == 0 {
                cv.polyline(&[a, b], rw(e) + if spec.bare { 1.0 } else { 2.0 }, st.road_casing.0, 1.0, None, st.wobble * 0.5, e as u32);
            } else {
                cv.polyline(&[a, b], rw(e), st.road.0, 1.0, None, st.wobble * 0.5, e as u32);
            }
        }
    }
    // railways: a dark line with pale dashes in it
    for (i, l) in ov.rails.iter().enumerate() {
        let pts: Vec<[f32; 2]> = l.iter().map(|p| xf.pixel(*p)).collect();
        let wide = (5.0 / mpp).clamp(if spec.bare { 1.8 } else { 2.6 }, 9.0);
        cv.polyline(&pts, wide, st.ink.0, 1.0, None, st.wobble * 0.5, 90 + i as u32);
        cv.polyline(&pts, wide - 1.4, mix(st.ink.0, st.road.0, 0.9), 1.0, Some([wide * 2.6, wide * 2.6]), st.wobble * 0.5, 90 + i as u32);
    }
    // buildings
    for b in &nav.buildings {
        let poly: Vec<[f32; 2]> = b.footprint.iter().map(|p| xf.pixel(*p)).collect();
        if mpp < spec.plans_below_mpp.max(0.0) && !b.floors.is_empty() {
            draw_plan(&mut cv, b, b.floors.iter().map(|f| f.level).min().unwrap_or(0), &|p| xf.pixel(p), mpp, st, spec.labels);
        } else {
            let fill = if st.kind_colors { style::building_group_color(style::building_group(&b.kind)).unwrap_or(st.building.0) } else { st.building.0 };
            cv.polygon(&poly, fill, 1.0);
            let mut ring = poly.clone();
            ring.push(poly[0]);
            cv.polyline(&ring, 1.0, st.building_edge.0, 1.0, None, st.wobble * 0.3, 7);
        }
    }
    pixelate(&mut cv, st);
    // labels
    if spec.labels && !spec.bare {
        let ls = st.label_scale;
        let halo = st.halo.map(|h| h.0);
        let mut named: Vec<(String, [f32; 2])> = vec![];
        for e in 0..rn.edges.len() {
            let ed = &rn.edges[e];
            if !ed.name.is_empty() && rn.len(e) / mpp > Canvas::text_width(&ed.name, ls * 0.8) && !named.iter().any(|n| n.0 == ed.name) {
                let m = [(rn.nodes[ed.a][0] + rn.nodes[ed.b][0]) * 0.5, (rn.nodes[ed.a][1] + rn.nodes[ed.b][1]) * 0.5];
                named.push((ed.name.clone(), m));
            }
        }
        // place names first (they matter more), then road names; skip any that would overlap
        let mut taken: Vec<[f32; 4]> = vec![];
        let mut put = |cv: &mut Canvas, cx: f32, cy: f32, text: &str, sc: f32| {
            let tw = Canvas::text_width(text, sc);
            let th = 8.0 * sc;
            for (dx, dy) in [(0.0, 0.0), (0.0, -th - 4.0), (0.0, th + 4.0), (tw * 0.6, 0.0), (-tw * 0.6, 0.0)] {
                let r = [cx + dx - tw * 0.5 - 2.0, cy + dy - th * 0.5 - 2.0, cx + dx + tw * 0.5 + 2.0, cy + dy + th * 0.5 + 2.0];
                if r[0] < 0.0 || r[1] < 0.0 || r[2] > w as f32 || r[3] > h as f32 {
                    continue;
                }
                if taken.iter().all(|t| r[2] < t[0] || r[0] > t[2] || r[3] < t[1] || r[1] > t[3]) {
                    taken.push(r);
                    cv.text_centered(cx + dx, cy + dy, text, sc, st.ink.0, halo);
                    return;
                }
            }
        };
        for p in nav.places.iter().filter(|p| p.room.is_none()) {
            let q = xf.pixel(p.pos);
            put(&mut cv, q[0], q[1] - 12.0, &p.name, ls);
        }
        for (n, p) in named {
            let q = xf.pixel(p);
            put(&mut cv, q[0], q[1], &n, ls * 0.8);
        }
    }
    draw_overlay(&mut cv, &mut icons, st, ov, spec.bare, &|p| Some(xf.pixel(p)));
    if let Some((p, yaw)) = ov.player {
        let q = xf.pixel(p);
        draw_player(&mut cv, st, q, yaw - spec.heading);
    }
    if !spec.bare {
        scale_bar(&mut cv, st, mpp, "m");
        compass(&mut cv, st, spec.heading);
        border(&mut cv, st);
        title(&mut cv, st, &spec.title);
    }
    finish(&mut cv, st, st.round, &mut icons);
    let gr = GeoRef {
        kind: "area".into(),
        width: w,
        height: h,
        center: Some(spec.center),
        metres_per_pixel: Some(mpp),
        rotation_deg: Some(spec.heading),
        projection: None,
        center_latlon: None,
        note: "pixel (px, py) -> world x = cx + (px - w/2)*mpp, z = cz + (py - h/2)*mpp (north up; rotate by rotation_deg otherwise)".into(),
    };
    (cv, gr)
}

fn draw_player(cv: &mut Canvas, st: &Style, q: [f32; 2], yaw: f32) {
    let a = yaw.to_radians();
    let f = [a.sin(), -a.cos()];
    let r = [-f[1], f[0]];
    let s = 9.0;
    let tip = [q[0] + f[0] * s, q[1] + f[1] * s];
    let l = [q[0] - f[0] * s * 0.6 + r[0] * s * 0.65, q[1] - f[1] * s * 0.6 + r[1] * s * 0.65];
    let rr = [q[0] - f[0] * s * 0.6 - r[0] * s * 0.65, q[1] - f[1] * s * 0.6 - r[1] * s * 0.65];
    let back = [q[0] - f[0] * s * 0.25, q[1] - f[1] * s * 0.25];
    if st.glow > 0.0 {
        cv.glow(q, 26.0, st.player.0, 0.35 * st.glow);
    }
    let halo = st.halo.map(|h| h.0).unwrap_or([1.0; 3]);
    cv.circle(q, s * 1.25, halo, 0.9);
    cv.polygon(&[tip, l, back, rr], st.player.0, 1.0);
}

fn draw_overlay(cv: &mut Canvas, icons: &mut Icons, st: &Style, ov: &Overlay, bare: bool, to_px: &dyn Fn([f32; 2]) -> Option<[f32; 2]>) {
    for r in &ov.routes {
        let pts: Vec<[f32; 2]> = r.points.iter().filter_map(|p| to_px(*p)).collect();
        let col = r.color.unwrap_or(st.route.0);
        if st.route_dash.is_none() {
            cv.polyline(&pts, st.route_width + 3.0, st.halo.map(|h| h.0).unwrap_or(mix(col, [0.0; 3], 0.5)), 0.9, None, st.wobble, 3);
        }
        cv.polyline(&pts, st.route_width, col, 1.0, st.route_dash, st.wobble, 3);
        // (the minimap draws its own arrow and goal)
        if let (Some(a), Some(b), false) = (pts.first(), pts.last(), bare) {
            cv.circle(*a, st.route_width * 0.9 + 2.0, st.halo.map(|h| h.0).unwrap_or([1.0; 3]), 1.0);
            cv.circle(*a, st.route_width * 0.9, col, 1.0);
            if st.name == "scroll" || st.name == "sketch" {
                draw_icon(cv, icons, *b, "x", 18.0, col, st);
            } else {
                draw_icon(cv, icons, *b, "pin", 18.0, col, st);
            }
        }
        if !r.label.is_empty() {
            if let Some(m) = pts.get(pts.len() / 2) {
                cv.text(m[0] + 8.0, m[1] - 6.0, &r.label, st.label_scale * 0.9, st.ink.0, st.halo.map(|h| h.0));
            }
        }
    }
    for (p, name) in &ov.npcs {
        if let Some(q) = to_px(*p) {
            cv.circle(q, 4.5, st.halo.map(|h| h.0).unwrap_or([0.0; 3]), 1.0);
            cv.circle(q, 3.2, st.npc.0, 1.0);
            if !name.is_empty() {
                cv.text(q[0] + 6.0, q[1] - 4.0, name, 1.0, st.ink.0, st.halo.map(|h| h.0));
            }
        }
    }
    for m in &ov.markers {
        let Some(p) = m.pos else { continue };
        if let Some(q) = to_px(p) {
            let col = m.color.map(|c| c.0).unwrap_or(st.marker.0);
            draw_icon(cv, icons, q, &m.icon, m.size, col, st);
            if !m.label.is_empty() {
                let s = if m.size > 0.0 { m.size } else { 14.0 };
                cv.text(q[0] + s * 0.6 + 2.0, q[1] - s * 0.9, &m.label, st.label_scale, st.ink.0, st.halo.map(|h| h.0));
            }
        }
    }
}

// ------------------------------------------------------------------ floor plans

fn draw_plan(cv: &mut Canvas, b: &Building, level: i32, to_px: &dyn Fn([f32; 2]) -> [f32; 2], mpp: f32, st: &Style, labels: bool) {
    let Some(f) = b.floor(level) else { return };
    let wall = (0.25 / mpp).clamp(1.5, 6.0);
    let fp: Vec<[f32; 2]> = b.footprint.iter().map(|p| to_px(*p)).collect();
    cv.polygon(&fp, st.room.0, 1.0);
    for r in &f.rooms {
        let (a, c) = (to_px([r.rect[0], r.rect[1]]), to_px([r.rect[2], r.rect[3]]));
        let tint = match r.kind.as_str() {
            "kitchen" => 0.06,
            "bath" | "bathroom" => 0.1,
            "corridor" | "hall" | "stair" => 0.03,
            _ => 0.0,
        };
        cv.rect(a[0].min(c[0]), a[1].min(c[1]), a[0].max(c[0]), a[1].max(c[1]), mix(st.room.0, st.wall.0, tint), 1.0);
        cv.rect_outline(a[0], a[1], c[0], c[1], wall, st.wall.0, 1.0);
    }
    let mut ring = fp.clone();
    if let Some(p) = fp.first() {
        ring.push(*p);
    }
    cv.polyline(&ring, wall * 1.4, st.wall.0, 1.0, None, 0.0, 0);
    // doors: gaps in the walls with a swing arc
    for d in &f.doors {
        let q = to_px(d.pos);
        let r = d.width * 0.5 / mpp;
        cv.circle(q, r, st.door.0, 1.0);
        cv.ring(q, r, 1.0, st.wall.0, 0.5);
        if d.locked {
            cv.text_centered(q[0], q[1], "x", 1.0, st.marker.0, None);
        }
    }
    for s in &f.stairs {
        let q = to_px(s.pos);
        let to = to_px(s.to_pos.unwrap_or(s.pos));
        let n = 6;
        let (dx, dy) = (to[0] - q[0], to[1] - q[1]);
        let l = (dx * dx + dy * dy).sqrt().max(1.0);
        let (px, py) = (-dy / l * 0.5 / mpp, dx / l * 0.5 / mpp);
        for k in 0..=n {
            let t = k as f32 / n as f32;
            let c = [q[0] + dx * t, q[1] + dy * t];
            cv.line([c[0] - px, c[1] - py], [c[0] + px, c[1] + py], 1.0, st.wall.0, 0.9);
        }
        cv.line(q, to, 1.0, st.wall.0, 0.6);
    }
    if labels {
        for r in &f.rooms {
            let c = to_px(r.center());
            let s = ((r.rect[2] - r.rect[0]).abs() / mpp / (r.name.len().max(1) as f32 * 8.0) * 0.6).clamp(1.0, 2.5).min(st.label_scale * 1.4);
            if Canvas::text_width(&r.name, s) < ((r.rect[2] - r.rect[0]).abs() / mpp) * 0.95 {
                cv.text_centered(c[0], c[1], &r.name, s, st.ink.0, None);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct InteriorSpec {
    pub floor: i32,
    pub width: u32,
    pub height: u32,
    pub title: String,
}

pub fn render_interior(b: &Building, spec: &InteriorSpec, st: &Style, ov: &Overlay) -> Result<(Canvas, GeoRef), String> {
    if b.floor(spec.floor).is_none() {
        return Err(format!("building '{}' has no floor {} (floors: {:?})", b.id, spec.floor, b.floors.iter().map(|f| f.level).collect::<Vec<_>>()));
    }
    let bb = b.bounds();
    let (bw, bh) = ((bb[2] - bb[0]).max(1.0), (bb[3] - bb[1]).max(1.0));
    let margin = 60.0 + border_inset(st);
    let mpp = (bw / (spec.width as f32 - margin * 2.0)).max(bh / (spec.height as f32 - margin * 2.0 - 30.0));
    let c = [(bb[0] + bb[2]) * 0.5, (bb[1] + bb[3]) * 0.5];
    let (w, h) = (spec.width as f32, spec.height as f32);
    let to_px = |p: [f32; 2]| [(p[0] - c[0]) / mpp + w * 0.5, (p[1] - c[1]) / mpp + h * 0.5 + 15.0];
    let bg = st.land.first().map(|c| c.0).unwrap_or([0.9; 3]);
    let mut cv = Canvas::new(spec.width, spec.height, bg);
    if st.grid > 0.0 {
        let g = (1.0 / mpp).max(8.0);
        let mut x = 0.0;
        while x < w {
            cv.line([x, 0.0], [x, h], 1.0, st.grid_color.0, 0.5);
            x += g;
        }
        let mut y = 0.0;
        while y < h {
            cv.line([0.0, y], [w, y], 1.0, st.grid_color.0, 0.5);
            y += g;
        }
    }
    draw_plan(&mut cv, b, spec.floor, &to_px, mpp, st, true);
    pixelate(&mut cv, st);
    let mut icons = Icons { cache: Default::default() };
    draw_overlay(&mut cv, &mut icons, st, ov, false, &|p| Some(to_px(p)));
    scale_bar(&mut cv, st, mpp, "m");
    compass(&mut cv, st, 0.0);
    border(&mut cv, st);
    let t = if spec.title.is_empty() { format!("{} - floor {}", if b.name.is_empty() { &b.id } else { &b.name }, spec.floor) } else { spec.title.clone() };
    title(&mut cv, st, &t);
    finish(&mut cv, st, false, &mut icons);
    Ok((cv, GeoRef { kind: "interior".into(), width: spec.width, height: spec.height, center: Some(c), metres_per_pixel: Some(mpp), rotation_deg: Some(0.0), projection: None, center_latlon: None, note: format!("floor {} of {}", spec.floor, b.id) }))
}

// ------------------------------------------------------------------ world maps

#[derive(Clone, Debug)]
pub struct WorldSpec {
    /// "globe" (orthographic, one hemisphere) or "flat" (equirectangular, the whole planet)
    pub projection: String,
    pub center: [f64; 2],
    pub width: u32,
    pub height: u32,
    pub title: String,
    pub graticule: f64,
}

fn latlon_dir(lat: f64, lon: f64) -> DVec3 {
    crate::universe::dir_from_latlon(lat, lon)
}

pub fn render_world(ground: &dyn Ground, nav_ll: &[([f64; 2], String)], spec: &WorldSpec, st: &Style, ov: &Overlay) -> Result<(Canvas, GeoRef), String> {
    let (w, h) = (spec.width, spec.height);
    let globe = match spec.projection.as_str() {
        "globe" | "orthographic" => true,
        "flat" | "equirectangular" | "plate_carree" => false,
        p => return Err(format!("unknown projection '{p}' (globe or flat)")),
    };
    let space = st.space.0;
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5 + if spec.title.is_empty() { 0.0 } else { 12.0 });
    let r_px = (w.min(h) as f32 * 0.5 - 30.0 - border_inset(st)).max(20.0);
    let c = latlon_dir(spec.center[0], spec.center[1]);
    let (e, n) = crate::universe::east_north(c);
    let project = |d: DVec3| -> Option<[f32; 2]> {
        if globe {
            if d.dot(c) < 0.0 {
                return None;
            }
            Some([cx + d.dot(e) as f32 * r_px, cy - d.dot(n) as f32 * r_px])
        } else {
            let (lat, lon) = crate::universe::latlon_from_dir(d);
            let mut dl = lon - spec.center[1];
            dl = (dl + 540.0).rem_euclid(360.0) - 180.0;
            Some([((dl + 180.0) / 360.0) as f32 * w as f32, ((90.0 - lat) / 180.0) as f32 * h as f32])
        }
    };
    let unproject = |px: f32, py: f32| -> Option<DVec3> {
        if globe {
            let (u, v) = (((px - cx) / r_px) as f64, (-(py - cy) / r_px) as f64);
            let q = u * u + v * v;
            if q > 1.0 {
                return None;
            }
            Some((c * (1.0 - q).sqrt() + e * u + n * v).normalize())
        } else {
            let lon = spec.center[1] + (px as f64 / w as f64) * 360.0 - 180.0;
            let lat = 90.0 - (py as f64 / h as f64) * 180.0;
            Some(latlon_dir(lat, lon))
        }
    };
    let step = if w * h > 350_000 { 2usize } else { 1 };
    let (gw, gh) = (w as usize / step + 2, h as usize / step + 2);
    let samples: Vec<Option<Surface>> = (0..gw * gh)
        .into_par_iter()
        .map(|k| {
            let (i, j) = (k % gw, k / gw);
            unproject((i * step) as f32 + 0.5, (j * step) as f32 + 0.5).map(|d| ground.surface_dir(d))
        })
        .collect();
    let sea = ground.sea_level();
    let (lo, hi) = ground.height_range();
    let base = sea.unwrap_or(lo);
    let span = (hi - base).max(100.0);
    let bg = if globe { space } else { st.water_deep.0 };
    let mut cv = Canvas::new(w, h, bg);
    if globe && st.stars.0 != space {
        // a starfield behind the globe
        for k in 0..(w * h / 700) {
            let (x, y) = (hash2(k as i32, 1, 77) * w as f32, hash2(k as i32, 2, 77) * h as f32);
            let b = hash2(k as i32, 3, 77);
            cv.blend(x as i32, y as i32, st.stars.0, b * 0.8);
        }
    }
    let land_mode = st.land_mode.as_str();
    let get = |i: usize, j: usize| samples[j.min(gh - 1) * gw + i.min(gw - 1)];
    let light = DVec3::new(-0.5, 0.6, 0.6).normalize();
    for py in 0..h as usize {
        for px in 0..w as usize {
            let Some(s) = get(px / step, py / step) else { continue };
            let mut col = if s.water > 0.0 {
                mix(st.water_shallow.0, st.water_deep.0, (s.water / 600.0).clamp(0.0, 1.0))
            } else {
                match land_mode {
                    "natural" => s.color,
                    "flat" => st.land.first().map(|c| c.0).unwrap_or([0.8; 3]),
                    _ => mix(ramp(&st.land, (s.height - base) / span), [0.96, 0.97, 1.0], s.snow * 0.8),
                }
            };
            if s.water <= 0.0 && s.forest > 0.02 && st.forest_symbols != "none" {
                let fc = if land_mode == "natural" { mix(st.forest.0, mul(st.forest.0, 0.7), s.conifer) } else { st.forest.0 };
                col = mix(col, fc, (s.forest * st.forest_opacity * 0.8).clamp(0.0, 1.0));
            }
            if st.hillshade > 0.0 {
                let a = get(px / step + 1, py / step).map(|x| x.height).unwrap_or(s.height);
                let b = get(px / step, py / step + 1).map(|x| x.height).unwrap_or(s.height);
                let k = ((s.height - a) + (s.height - b)) / (span * 0.02);
                col = mul(col, 1.0 + (k * 0.08).clamp(-0.25, 0.25) * st.hillshade);
            }
            // coastline
            if st.coast_width > 0.0 {
                let wet = s.water > 0.0;
                if [get(px / step + 1, py / step), get(px / step, py / step + 1)].iter().any(|o| o.is_some_and(|o| (o.water > 0.0) != wet)) {
                    col = mix(col, st.coast.0, 0.9);
                }
            }
            if globe {
                // day-side lighting and limb darkening
                let (u, v) = (((px as f32 - cx) / r_px) as f64, (-(py as f32 - cy) / r_px) as f64);
                let z = (1.0 - u * u - v * v).max(0.0).sqrt();
                let lit = DVec3::new(u, v, z).dot(light).max(0.0) as f32;
                col = mul(col, 0.55 + 0.45 * lit + 0.1 * z as f32);
            }
            cv.px[py * w as usize + px] = col;
        }
    }
    if globe && st.glow > 0.0 {
        for k in 0..3 {
            cv.ring([cx, cy], r_px + 1.5 + k as f32 * 2.0, 2.5, mix(st.water_shallow.0, [0.6, 0.8, 1.0], 0.5), 0.35 * st.glow / (k + 1) as f32);
        }
    }
    // graticule
    if spec.graticule > 0.0 {
        let g = spec.graticule;
        let mut lines: Vec<Vec<DVec3>> = vec![];
        let mut lat = -90.0 + g;
        while lat < 90.0 - 1e-6 {
            lines.push((0..=360).map(|k| latlon_dir(lat, k as f64)).collect());
            lat += g;
        }
        let mut lon = 0.0;
        while lon < 360.0 - 1e-6 {
            lines.push((0..=180).map(|k| latlon_dir(-90.0 + k as f64, lon)).collect());
            lon += g;
        }
        for l in lines {
            let mut run: Vec<[f32; 2]> = vec![];
            let mut prev: Option<[f32; 2]> = None;
            for d in l {
                match project(d) {
                    Some(p) if prev.is_none_or(|q| (q[0] - p[0]).abs() < w as f32 * 0.5) => run.push(p),
                    Some(p) => {
                        cv.polyline(&run, 1.0, st.grid_color.0, 0.55, None, st.wobble * 0.5, 2);
                        run = vec![p];
                    }
                    None => {
                        cv.polyline(&run, 1.0, st.grid_color.0, 0.55, None, st.wobble * 0.5, 2);
                        run.clear();
                    }
                }
                prev = run.last().copied();
            }
            cv.polyline(&run, 1.0, st.grid_color.0, 0.55, None, st.wobble * 0.5, 2);
        }
    }
    // the planet's roads and ferry lines
    for (l, rank) in &ov.lines {
        let (wide, col, a) = match rank {
            0 => (1.2, st.water_shallow.0, 0.8),
            1 => (1.4, st.ink.0, 0.75),
            _ => (2.4, st.ink.0, 0.9),
        };
        let mut run: Vec<[f32; 2]> = vec![];
        for p in l.iter().map(|d| project(*d)).chain([None]) {
            match p {
                Some(p) if run.last().is_none_or(|q| (q[0] - p[0]).abs() < w as f32 * 0.5) => run.push(p),
                p => {
                    cv.polyline(&run, wide, col, a, (*rank == 0).then_some([5.0, 4.0]), 0.0, 2);
                    run = p.into_iter().collect();
                }
            }
        }
    }
    pixelate(&mut cv, st);
    let mut icons = Icons { cache: Default::default() };
    // places (settlements and landmarks known to navigation)
    for (ll, name) in nav_ll {
        if let Some(q) = project(latlon_dir(ll[0], ll[1])) {
            draw_icon(&mut cv, &mut icons, q, "dot", 7.0, st.ink.0, st);
            cv.text(q[0] + 6.0, q[1] - 4.0, name, 1.0, st.ink.0, st.halo.map(|h| h.0));
        }
    }
    let markers: Vec<Marker> = ov
        .markers
        .iter()
        .filter_map(|m| {
            let (lat, lon) = (m.lat?, m.lon?);
            let q = project(latlon_dir(lat, lon))?;
            Some(Marker { pos: Some(q), ..m.clone() })
        })
        .collect();
    let ov2 = Overlay { markers, ..Default::default() };
    draw_overlay(&mut cv, &mut icons, st, &ov2, false, &|p| Some(p));
    if let Some(ll) = ov.player_ll {
        if let Some(q) = project(latlon_dir(ll[0], ll[1])) {
            if st.glow > 0.0 {
                cv.glow(q, 24.0, st.player.0, 0.5 * st.glow);
            }
            cv.circle(q, 6.5, st.halo.map(|h| h.0).unwrap_or([1.0; 3]), 1.0);
            cv.circle(q, 4.5, st.player.0, 1.0);
            cv.text(q[0] + 9.0, q[1] - 4.0, "you", 1.2, st.ink.0, st.halo.map(|h| h.0));
        }
    }
    if !globe {
        // kilometres per pixel along the equator
        scale_bar(&mut cv, st, (ground.radius() * std::f64::consts::TAU) as f32 / w as f32, "m");
    }
    border(&mut cv, st);
    title(&mut cv, st, &spec.title);
    finish(&mut cv, st, false, &mut icons);
    Ok((
        cv,
        GeoRef {
            kind: "world".into(),
            width: w,
            height: h,
            center: None,
            metres_per_pixel: None,
            rotation_deg: None,
            projection: Some(if globe { "globe" } else { "flat" }.into()),
            center_latlon: Some(spec.center),
            note: if globe { "orthographic: the hemisphere facing center_latlon".into() } else { "equirectangular: px = (lon - center_lon + 180)/360*w, py = (90 - lat)/180*h".into() },
        },
    ))
}

// ------------------------------------------------------------------ solar system maps

#[derive(Clone, Debug)]
pub struct SysBody {
    pub name: String,
    pub kind: String,
    pub radius: f64,
    pub parent: Option<usize>,
    /// position relative to the star (metres)
    pub pos: DVec3,
    /// one orbit relative to the parent (metres)
    pub orbit: Vec<DVec3>,
    pub color: Rgb,
    pub here: bool,
    pub period_days: f64,
}

#[derive(Clone, Debug)]
pub struct SystemSpec {
    pub width: u32,
    pub height: u32,
    pub title: String,
    /// "log" (default: everything fits) or "linear"
    pub scale: String,
    pub labels: bool,
}

pub fn render_system(bodies: &[SysBody], spec: &SystemSpec, st: &Style) -> (Canvas, GeoRef) {
    let (w, h) = (spec.width, spec.height);
    let mut cv = Canvas::new(w, h, st.space.0);
    for k in 0..(w * h / 500) {
        let (x, y) = (hash2(k as i32, 1, 91) * w as f32, hash2(k as i32, 2, 91) * h as f32);
        cv.blend(x as i32, y as i32, st.stars.0, hash2(k as i32, 3, 91) * 0.6);
    }
    // the plane of the planets: normal from the first planet's orbit
    let normal = bodies
        .iter()
        .find(|b| b.parent.is_some() && b.orbit.len() > 2 && bodies[b.parent.unwrap()].parent.is_none())
        .map(|b| b.orbit[0].cross(b.orbit[b.orbit.len() / 4]).normalize_or_zero())
        .filter(|n| n.length_squared() > 0.5)
        .unwrap_or(DVec3::Y);
    let ax = normal.any_orthonormal_vector();
    let az = normal.cross(ax);
    let flat = |p: DVec3| (p.dot(ax), p.dot(az));
    let max_r = bodies.iter().filter(|b| b.parent == Some(0) || (b.parent.is_some() && bodies[b.parent.unwrap()].parent.is_none())).flat_map(|b| b.orbit.iter().map(|p| p.length())).fold(1.0, f64::max);
    let min_r = bodies.iter().filter(|b| b.parent.is_some() && bodies[b.parent.unwrap()].parent.is_none()).flat_map(|b| b.orbit.iter().map(|p| p.length())).fold(f64::MAX, f64::min).min(max_r);
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5 + 12.0);
    let rmax_px = (w.min(h) as f32 * 0.5 - 50.0 - border_inset(st)).max(40.0) as f64;
    let log = spec.scale != "linear";
    let r0 = (min_r * 0.35).max(1.0);
    let scale_r = |r: f64| -> f64 {
        if log {
            let t = (1.0 + r / r0).ln() / (1.0 + max_r / r0).ln();
            t * rmax_px
        } else {
            r / max_r * rmax_px
        }
    };
    let to_px = |p: DVec3| -> [f32; 2] {
        let (x, z) = flat(p);
        let r = (x * x + z * z).sqrt();
        let k = if r > 0.0 { scale_r(r) / r } else { 0.0 };
        [cx + (x * k) as f32, cy + (z * k) as f32]
    };
    let star = bodies.iter().position(|b| b.parent.is_none()).unwrap_or(0);
    // orbits of planets around the star
    for b in bodies.iter().filter(|b| b.parent == Some(star)) {
        let pts: Vec<[f32; 2]> = b.orbit.iter().map(|p| to_px(*p)).collect();
        let mut ring = pts.clone();
        if let Some(f) = pts.first() {
            ring.push(*f);
        }
        cv.polyline(&ring, if b.here { 1.8 } else { 1.1 }, st.orbit.0, if b.here { 0.95 } else { 0.6 }, if st.name == "scroll" { Some([6.0, 4.0]) } else { None }, st.wobble, 4);
    }
    let body_px = |b: &SysBody| -> f32 { if b.parent.is_none() { 16.0 } else { (2.0 + 2.2 * ((b.radius / 10_000.0).max(1.0)).log10() as f32).clamp(3.0, 14.0) } };
    // moons: orbits drawn around the parent's spot, spread out by rank
    let mut moon_rank: std::collections::HashMap<usize, Vec<usize>> = Default::default();
    for (i, b) in bodies.iter().enumerate() {
        if let Some(p) = b.parent {
            if p != star {
                moon_rank.entry(p).or_default().push(i);
            }
        }
    }
    let mut places: Vec<([f32; 2], usize)> = vec![];
    for (i, b) in bodies.iter().enumerate() {
        let q = if b.parent.is_none() {
            [cx, cy]
        } else if b.parent == Some(star) {
            to_px(b.pos)
        } else {
            let p = b.parent.unwrap();
            let pc = to_px(bodies[p].pos);
            let mut sibs = moon_rank[&p].clone();
            sibs.sort_by(|a, c| bodies[*a].orbit.first().map(|x| x.length()).unwrap_or(0.0).total_cmp(&bodies[*c].orbit.first().map(|x| x.length()).unwrap_or(0.0)));
            let rank = sibs.iter().position(|x| *x == i).unwrap_or(0) as f32;
            let rr = body_px(&bodies[p]) + 12.0 + rank * 9.0;
            let rel = b.pos - bodies[p].pos;
            let (x, z) = flat(rel);
            let l = (x * x + z * z).sqrt().max(1e-9);
            cv.ring(pc, rr, 0.8, st.orbit.0, 0.5);
            [pc[0] + (x / l) as f32 * rr, pc[1] + (z / l) as f32 * rr]
        };
        places.push((q, i));
    }
    for (q, i) in &places {
        let b = &bodies[*i];
        let r = body_px(b);
        if b.parent.is_none() {
            if st.glow > 0.0 {
                cv.glow(*q, r * 5.0, b.color, 0.9 * st.glow);
            }
            cv.circle(*q, r, b.color, 1.0);
        } else {
            if b.here && st.glow > 0.0 {
                cv.glow(*q, r * 3.0, st.player.0, 0.5 * st.glow);
            }
            cv.circle(*q, r + 1.2, st.ink.0, 0.6);
            cv.circle(*q, r, b.color, 1.0);
            // the night side faces away from the star
            let d = [q[0] - cx, q[1] - cy];
            let l = (d[0] * d[0] + d[1] * d[1]).sqrt().max(1e-3);
            cv.circle([q[0] + d[0] / l * r * 0.45, q[1] + d[1] / l * r * 0.45], r * 0.8, mul(b.color, 0.45), 0.55);
        }
        if b.here {
            cv.ring(*q, r + 5.0, 1.6, st.player.0, 1.0);
        }
        if spec.labels {
            let label = if b.period_days > 0.0 && b.parent == Some(star) { format!("{}  {:.0} d", b.name, b.period_days) } else { b.name.clone() };
            let rings = moon_rank.get(i).map(|m| 12.0 + m.len() as f32 * 9.0).unwrap_or(0.0);
            let r = r + rings;
            let s = if b.parent.is_none() || b.parent == Some(star) { st.label_scale } else { st.label_scale * 0.75 };
            cv.text(q[0] + r + 5.0, q[1] - r - 6.0, &label, s, st.ink.0, st.halo.map(|h| h.0));
        }
    }
    pixelate(&mut cv, st);
    let mut icons = Icons { cache: Default::default() };
    if !log {
        scale_bar(&mut cv, st, (max_r / rmax_px / 1.496e11) as f32, "au");
    }
    border(&mut cv, st);
    title(&mut cv, st, &spec.title);
    finish(&mut cv, st, false, &mut icons);
    (cv, GeoRef { kind: "system".into(), width: w, height: h, center: None, metres_per_pixel: None, rotation_deg: None, projection: Some(if log { "log-radius top-down" } else { "linear top-down" }.into()), center_latlon: None, note: "distances from the star are on a log scale unless scale = linear; moons are drawn on spread-out rings around their planet".into() })
}

// ------------------------------------------------------------------ galaxy maps

#[derive(Clone, Debug)]
pub struct GalaxyInfo {
    pub name: String,
    /// (name, position in light years, the one you are in)
    pub systems: Vec<(String, [f64; 3], bool)>,
    pub radius_ly: f64,
    pub arms: u32,
    pub seed: u32,
}

pub fn render_galaxy(g: &GalaxyInfo, width: u32, height: u32, title_s: &str, st: &Style) -> (Canvas, GeoRef) {
    let (w, h) = (width, height);
    let mut cv = Canvas::new(w, h, st.space.0);
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5 + 10.0);
    let rp = (w.min(h) as f32 * 0.5 - 30.0 - border_inset(st)).max(40.0);
    let ly_per_px = g.radius_ly as f32 / rp;
    // background: a logarithmic spiral disc of stars plus a bulge
    let arms = g.arms.max(1);
    let pitch = 0.22f32;
    let star_col = if st.glow > 0.0 { mix(st.stars.0, [1.0, 0.85, 0.65], 0.25) } else { st.stars.0 };
    cv.glow([cx, cy], rp * 0.45, mix(star_col, [1.0, 0.8, 0.5], 0.4), 0.55 * st.glow.max(0.3));
    let n = (w * h / 30).min(60_000);
    for k in 0..n {
        let u = hash2(k as i32, 1, g.seed);
        let v = hash2(k as i32, 2, g.seed);
        let bulge = hash2(k as i32, 3, g.seed) < 0.18;
        let (r, a) = if bulge {
            let r = u.powf(1.8) * 0.28;
            (r, v * std::f32::consts::TAU)
        } else {
            let r = 0.08 + u.sqrt() * 0.92;
            let arm = (hash2(k as i32, 4, g.seed) * arms as f32).floor();
            let spread = (hash2(k as i32, 5, g.seed) - 0.5) * (0.35 + r * 0.25);
            (r, (r.max(0.05)).ln() / pitch + arm * std::f32::consts::TAU / arms as f32 + spread)
        };
        let p = [cx + a.cos() * r * rp, cy + a.sin() * r * rp * 0.92];
        let b = hash2(k as i32, 6, g.seed);
        let alpha = (0.25 + b * 0.75) * (1.0 - r * 0.5);
        if b > 0.985 {
            cv.circle(p, 1.3, star_col, alpha);
        } else {
            cv.blend(p[0] as i32, p[1] as i32, star_col, alpha);
        }
    }
    // dust lanes: soft dark noise along the arms
    if st.glow > 0.0 {
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (dx, dy) = ((x as f32 - cx) / rp, (y as f32 - cy) / rp);
                let r = (dx * dx + dy * dy).sqrt();
                if r < 1.0 {
                    let d = fbm(x as f32 / 40.0, y as f32 / 40.0, 3, g.seed + 5);
                    if d > 0.62 {
                        let i = (y as u32 * w + x as u32) as usize;
                        cv.px[i] = mul(cv.px[i], 1.0 - (d - 0.62) * 1.2);
                    }
                }
            }
        }
    }
    let mut placed = vec![];
    let all_zero = g.systems.iter().all(|s| s.1[0].abs() + s.1[2].abs() < 1.0);
    for (i, (name, pos, here)) in g.systems.iter().enumerate() {
        let (x, z) = if all_zero {
            // no galactic coordinates yet: put systems along an arm at the Sun's radius
            let r = 0.55 + i as f32 * 0.03;
            let a = r.ln() / pitch + 0.15 + i as f32 * 0.12;
            (a.cos() * r * g.radius_ly as f32, a.sin() * r * g.radius_ly as f32)
        } else {
            (pos[0] as f32, pos[2] as f32)
        };
        let q = [cx + x / ly_per_px, cy + z / ly_per_px * 0.92];
        placed.push((q, name.clone(), *here));
    }
    for (q, name, here) in &placed {
        if *here {
            cv.ring(*q, 9.0, 1.6, st.player.0, 1.0);
            cv.line([q[0] + 9.0, q[1] - 9.0], [q[0] + 26.0, q[1] - 26.0], 1.2, st.player.0, 1.0);
            cv.text(q[0] + 30.0, q[1] - 34.0, &format!("{name} (you are here)"), st.label_scale, st.ink.0, st.halo.map(|h| h.0));
        } else {
            cv.text(q[0] + 6.0, q[1] - 10.0, name, st.label_scale * 0.8, st.ink.0, st.halo.map(|h| h.0));
        }
        cv.circle(*q, 3.0, st.marker.0, 1.0);
    }
    pixelate(&mut cv, st);
    let mut icons = Icons { cache: Default::default() };
    scale_bar(&mut cv, st, ly_per_px, "ly");
    border(&mut cv, st);
    let t = if title_s.is_empty() { g.name.clone() } else { title_s.to_string() };
    title(&mut cv, st, &t);
    finish(&mut cv, st, false, &mut icons);
    (cv, GeoRef { kind: "galaxy".into(), width: w, height: h, center: None, metres_per_pixel: None, rotation_deg: None, projection: Some("face-on".into()), center_latlon: None, note: format!("{ly_per_px:.0} light years per pixel{}", if all_zero { "; the systems have no galactic coordinates yet, so they are placed on an arm at the Sun's distance from the centre" } else { "" }) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::ground::TestGround;
    use crate::nav::world::{RoadSpec, Room};

    fn town() -> NavWorld {
        let mut w = NavWorld::default();
        w.roads.add(&[RoadSpec { points: vec![[-400.0, 40.0], [0.0, 40.0], [400.0, -20.0]], kind: Some("road".into()), width: None, speed: None, oneway: false, bridge: false, name: "King's Road".into() }]).unwrap();
        w.roads.add(&[RoadSpec { points: vec![[0.0, 40.0], [0.0, 300.0]], kind: Some("path".into()), width: None, speed: None, oneway: false, bridge: false, name: String::new() }]).unwrap();
        w.reindex();
        w.add_building(Building { id: "inn".into(), name: "Inn".into(), kind: "tavern".into(), floors: vec![crate::nav::world::Floor { rooms: vec![Room { name: "taproom".into(), kind: "hall".into(), rect: [10.0, 10.0, 30.0, 28.0] }], doors: vec![crate::nav::world::Door { pos: [20.0, 28.0], width: 1.2, rooms: ["taproom".into(), "outside".into()], locked: false }], ..Default::default() }], ..Default::default() }, 60.0).unwrap();
        w
    }

    #[test]
    fn every_style_draws_an_area_map() {
        let g = TestGround::new();
        let w = town();
        let ov = Overlay { routes: vec![RouteLine { points: vec![[-300.0, 100.0], [0.0, 40.0], [300.0, 0.0]], color: None, label: "to the lake".into() }], markers: vec![Marker { pos: Some([300.0, 0.0]), label: "Lake".into(), ..Default::default() }], player: Some(([-300.0, 100.0], 45.0)), ..Default::default() };
        for (name, _) in style::PRESETS {
            let st = Style::preset(name).unwrap();
            // AUTBOT_MAP_PREVIEW=<folder> saves large previews to look at
            let preview = std::env::var("AUTBOT_MAP_PREVIEW").ok();
            let (wd, ht) = if preview.is_some() { (900, 640) } else { (256, 192) };
            let (cv, gr) = render_area(&g, &w, &AreaSpec { size_m: 1000.0, width: wd, height: ht, title: "Test".into(), ..Default::default() }, &st, &ov);
            assert_eq!((cv.w, cv.h, gr.width), (wd, ht, wd));
            if let Some(d) = &preview {
                cv.to_image().save(format!("{d}/area_{name}.png")).unwrap();
            }
            // not one flat colour
            let first = cv.px[0];
            assert!(cv.px.iter().any(|p| (p[0] - first[0]).abs() > 0.05), "{name} drew something");
        }
    }

    #[test]
    fn transforms_round_trip_with_rotation() {
        let xf = AreaXf::new(&AreaSpec { center: [100.0, -50.0], size_m: 500.0, width: 500, height: 300, heading: 30.0, ..Default::default() });
        let p = [180.0, 20.0];
        let q = xf.world(xf.pixel(p)[0], xf.pixel(p)[1]);
        assert!((q[0] - p[0]).abs() < 1e-3 && (q[1] - p[1]).abs() < 1e-3);
        // heading-up: a point straight ahead (30 degrees east of north) is straight up on screen
        let ahead = [100.0 + 30f32.to_radians().sin() * 100.0, -50.0 - 30f32.to_radians().cos() * 100.0];
        let s = xf.pixel(ahead);
        assert!((s[0] - 250.0).abs() < 1e-2 && s[1] < 150.0, "{s:?}");
    }

    #[test]
    fn world_system_galaxy_and_floor_plans() {
        let g = TestGround::new();
        let st = Style::preset("scroll").unwrap();
        let (cv, _) = render_world(&g, &[([0.0, 0.0], "Home".into())], &WorldSpec { projection: "globe".into(), center: [10.0, 0.0], width: 200, height: 200, title: "Testland".into(), graticule: 30.0 }, &st, &Overlay::default()).unwrap();
        assert_eq!(cv.w, 200);
        assert!(render_world(&g, &[], &WorldSpec { projection: "mercator".into(), center: [0.0, 0.0], width: 64, height: 32, title: String::new(), graticule: 0.0 }, &st, &Overlay::default()).is_err());
        let star = SysBody { name: "Sun".into(), kind: "star".into(), radius: 7e8, parent: None, pos: DVec3::ZERO, orbit: vec![], color: [1.0, 0.9, 0.6], here: false, period_days: 0.0 };
        let orbit = |r: f64| (0..64).map(|k| { let a = k as f64 / 64.0 * std::f64::consts::TAU; DVec3::new(a.cos() * r, 0.0, a.sin() * r) }).collect::<Vec<_>>();
        let planet = SysBody { name: "Terra".into(), kind: "planet".into(), radius: 3.2e5, parent: Some(0), pos: DVec3::new(1.5e11, 0.0, 0.0), orbit: orbit(1.5e11), color: [0.3, 0.5, 0.8], here: true, period_days: 365.0 };
        let moon = SysBody { name: "Selene".into(), kind: "moon".into(), radius: 6e4, parent: Some(1), pos: DVec3::new(1.5e11 + 3e8, 0.0, 0.0), orbit: orbit(3e8), color: [0.7; 3], here: false, period_days: 27.0 };
        let (cv, _) = render_system(&[star, planet, moon], &SystemSpec { width: 300, height: 300, title: "Helion".into(), scale: "log".into(), labels: true }, &Style::preset("hologram").unwrap());
        assert_eq!(cv.h, 300);
        let (cv, gr) = render_galaxy(&GalaxyInfo { name: "Milky Way".into(), systems: vec![("Helion".into(), [0.0; 3], true)], radius_ly: 50_000.0, arms: 4, seed: 7 }, 300, 300, "", &Style::preset("hologram").unwrap());
        assert_eq!(cv.w, 300);
        assert!(gr.note.contains("no galactic coordinates"));
        let w = town();
        let (cv, _) = render_interior(&w.buildings[0], &InteriorSpec { floor: 0, width: 300, height: 240, title: String::new() }, &Style::preset("blueprint").unwrap(), &Overlay::default()).unwrap();
        assert_eq!(cv.w, 300);
        assert!(render_interior(&w.buildings[0], &InteriorSpec { floor: 3, width: 100, height: 100, title: String::new() }, &st, &Overlay::default()).is_err());
    }
}
