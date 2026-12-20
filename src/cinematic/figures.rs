//! README figures drawn without the renderer: `cargo test cinematic_figures -- --ignored` writes
//! docs/images/cinematic/*.png (a timeline of the demo, a phoneme/viseme chart of one line under neutral and
//! angry direction, a waveform and pitch plot of a synthesised line). With a Vulkan device (lavapipe is
//! enough) `cargo test cinematic_overlay_preview -- --ignored` also draws the subtitle and timeline overlay
//! with the real HUD shader.

use super::eval;
use super::phonemes::{self, VISEMES};
use super::synth;
use super::timeline::*;
use super::voice::{self, Performance};
use super::Cinematic;
use image::{Rgba, RgbaImage};

struct Canvas {
    img: RgbaImage,
    font: fontdue::Font,
}

const BG: [u8; 3] = [0x12, 0x16, 0x1c];
const INK: [u8; 3] = [0xe8, 0xee, 0xf5];
const DIM: [u8; 3] = [0x8a, 0x98, 0xa8];
const GRID: [u8; 3] = [0x2a, 0x32, 0x3c];
const PALETTE: [[u8; 3]; 8] = [[0x3c, 0x7d, 0xd9], [0xd9, 0x8a, 0x3c], [0x4f, 0xb0, 0x7a], [0xb0, 0x4f, 0x9e], [0xd9, 0xc4, 0x3c], [0x3c, 0xc4, 0xd9], [0xd9, 0x4f, 0x4f], [0x8a, 0x7d, 0xd9]];

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts/Inter-Medium.otf")).unwrap();
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).unwrap();
        Canvas { img: RgbaImage::from_pixel(w, h, Rgba([BG[0], BG[1], BG[2], 255])), font }
    }
    fn blend(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.img.width() as i32 || y >= self.img.height() as i32 || a <= 0.0 {
            return;
        }
        let p = self.img.get_pixel_mut(x as u32, y as u32);
        for (ch, ci) in p.0.iter_mut().zip(c) {
            *ch = (*ch as f32 * (1.0 - a) + ci as f32 * a).round() as u8;
        }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: [u8; 3], a: f32) {
        for yy in y.round() as i32..(y + h).round() as i32 {
            for xx in x.round() as i32..(x + w).round().max(x.round() + 1.0) as i32 {
                self.blend(xx, yy, c, a);
            }
        }
    }
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3], width: f32) {
        let n = ((x1 - x0).abs().max((y1 - y0).abs()) * 2.0).ceil().max(1.0) as i32;
        for i in 0..=n {
            let u = i as f32 / n as f32;
            let (x, y) = (x0 + (x1 - x0) * u, y0 + (y1 - y0) * u);
            let r = width * 0.5;
            for yy in (y - r).floor() as i32..=(y + r).ceil() as i32 {
                for xx in (x - r).floor() as i32..=(x + r).ceil() as i32 {
                    let d = ((xx as f32 - x).powi(2) + (yy as f32 - y).powi(2)).sqrt();
                    self.blend(xx, yy, c, (r + 0.5 - d).clamp(0.0, 1.0) * 0.5);
                }
            }
        }
    }
    fn diamond(&mut self, x: f32, y: f32, r: f32, c: [u8; 3]) {
        for yy in (y - r) as i32..=(y + r) as i32 {
            for xx in (x - r) as i32..=(x + r) as i32 {
                let d = (xx as f32 - x).abs() + (yy as f32 - y).abs();
                self.blend(xx, yy, c, (r + 0.5 - d).clamp(0.0, 1.0));
            }
        }
    }
    fn text(&mut self, s: &str, x: f32, y: f32, px: f32, c: [u8; 3]) -> f32 {
        let mut pen = x;
        for ch in s.chars() {
            let (m, bm) = self.font.rasterize(ch, px);
            let top = y + px * 0.8 - (m.height as f32 + m.ymin as f32);
            for j in 0..m.height {
                for i in 0..m.width {
                    let a = bm[j * m.width + i] as f32 / 255.0;
                    self.blend((pen + m.xmin as f32 + i as f32) as i32, (top + j as f32) as i32, c, a);
                }
            }
            pen += m.advance_width;
        }
        pen - x
    }
    fn text_w(&self, s: &str, px: f32) -> f32 {
        s.chars().map(|c| self.font.metrics(c, px).advance_width).sum()
    }
    fn save(&self, name: &str) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/images/cinematic");
        std::fs::create_dir_all(&dir).unwrap();
        self.img.save(dir.join(name)).unwrap();
        println!("wrote docs/images/cinematic/{name}");
    }
}

fn demo() -> (Cinematic, Sequence) {
    let mut c = Cinematic::with_root(env!("CARGO_MANIFEST_DIR"));
    let s = c.get("lighthouse").unwrap().clone();
    (c, s)
}

fn viseme_color(v: usize) -> [u8; 3] {
    if v == 0 {
        return [0x30, 0x36, 0x40];
    }
    let h = (v as f32 - 1.0) / 14.0;
    // a simple hue wheel
    let f = |o: f32| ((((h + o) * std::f32::consts::TAU).cos() * 0.5 + 0.5) * 170.0 + 60.0) as u8;
    [f(0.0), f(0.33), f(0.66)]
}

fn timeline_figure(s: &Sequence) {
    let (w, h) = (1800u32, 560u32);
    let mut cv = Canvas::new(w, h);
    let (x0, x1, y0) = (210.0f32, w as f32 - 40.0, 90.0f32);
    let xt = |t: f32| x0 + t / s.duration * (x1 - x0);
    cv.text(&format!("Cutscene \"{}\": {:.1} s at {} fps, letterbox {}", s.name, s.duration, s.fps, s.letterbox), 30.0, 22.0, 26.0, INK);
    // time axis
    let mut t = 0.0;
    while t <= s.duration + 1e-3 {
        cv.rect(xt(t), y0 - 10.0, 1.0, h as f32 - y0 - 40.0, GRID, 1.0);
        let lbl = format!("{t:.0}s");
        cv.text(&lbl, xt(t) - cv.text_w(&lbl, 14.0) * 0.5, h as f32 - 34.0, 14.0, DIM);
        t += 2.0;
    }
    let mut y = y0;
    let row = 44.0f32;
    // the cut track: which camera when
    let cams: Vec<String> = s.cameras.iter().map(|c| c.name.clone()).collect();
    cv.text("camera cuts", 30.0, y + 8.0, 17.0, INK);
    for (i, c) in s.cuts.iter().enumerate() {
        let end = s.cuts.get(i + 1).map(|n| n.t).unwrap_or(s.duration);
        let ci = cams.iter().position(|n| *n == c.camera).unwrap_or(0);
        cv.rect(xt(c.t) + 1.0, y, xt(end) - xt(c.t) - 2.0, row - 12.0, PALETTE[ci], 0.9);
        let lbl = c.camera.clone();
        if xt(end) - xt(c.t) > cv.text_w(&lbl, 14.0) + 8.0 {
            cv.text(&lbl, xt(c.t) + 5.0, y + 7.0, 14.0, [0x10, 0x10, 0x10]);
        }
        if c.transition != Transition::Cut {
            let tl = format!("{:?}", c.transition).to_lowercase();
            cv.text(&tl, xt(c.t) + 2.0, y + row - 12.0, 12.0, DIM);
        }
    }
    y += row + 6.0;
    // camera tracks
    for (ci, c) in s.cameras.iter().enumerate() {
        cv.text(&format!("cam {}", c.name), 30.0, y + 4.0, 16.0, PALETTE[ci]);
        cv.rect(x0, y + 12.0, x1 - x0, 1.0, GRID, 1.0);
        for k in &c.keys {
            cv.diamond(xt(k.t).clamp(x0 + 6.0, x1 - 6.0), y + 12.0, 6.0, PALETTE[ci]);
            let l = format!("{:.0}mm", k.focal_mm);
            cv.text(&l, (xt(k.t) + 8.0).min(x1 - 50.0), y + 16.0, 12.0, DIM);
        }
        y += row - 8.0;
    }
    // actors
    for a in &s.actors {
        let label = if a.speaker.is_empty() { format!("actor {}", a.entity) } else { format!("actor {}", a.speaker) };
        cv.text(&label, 30.0, y + 4.0, 16.0, INK);
        cv.rect(x0, y + 12.0, x1 - x0, 1.0, GRID, 1.0);
        for v in &a.visemes {
            let end = v.start + v.frames.len() as f32 / v.fps;
            cv.rect(xt(v.start), y + 4.0, xt(end) - xt(v.start), 16.0, [0x7f, 0xc4, 0xff], 0.25);
            // mouth openness under the clip
            for (i, f) in v.frames.iter().enumerate() {
                let open = phonemes::jaw(f);
                let x = xt(v.start + i as f32 / v.fps);
                cv.rect(x, y + 20.0 - open * 16.0, 1.5, open * 16.0, [0x7f, 0xc4, 0xff], 0.8);
            }
        }
        for k in &a.transform {
            cv.diamond(xt(k.t).max(x0 + 6.0), y + 12.0, 6.0, [0xf2, 0xd1, 0x6b]);
        }
        for k in &a.animations {
            cv.text(&k.clip, xt(k.t) + 4.0, y - 4.0, 12.0, DIM);
        }
        let blinks: Vec<f32> = a.expressions.iter().filter(|k| k.weights.get("blink").copied() == Some(1.0)).map(|k| k.t).collect();
        for b in blinks {
            cv.rect(xt(b), y + 22.0, 2.0, 5.0, INK, 0.8);
        }
        y += row - 4.0;
    }
    // dialogue with speakers
    cv.text("dialogue", 30.0, y + 6.0, 17.0, INK);
    for l in &s.dialogue {
        let ci = if l.speaker == "Ruth" { 1 } else { 0 };
        cv.rect(xt(l.start), y, xt(l.end()) - xt(l.start), row - 14.0, PALETTE[ci], 0.85);
        let words: Vec<&str> = l.text.split_whitespace().collect();
        let mut lbl = format!("{}: ", l.speaker);
        for wd in words {
            if cv.text_w(&format!("{lbl}{wd}..."), 13.0) > xt(l.end()) - xt(l.start) - 8.0 {
                lbl.push_str("...");
                break;
            }
            lbl.push_str(wd);
            lbl.push(' ');
        }
        cv.text(lbl.trim(), xt(l.start) + 4.0, y + 7.0, 13.0, [0x10, 0x10, 0x10]);
        for wd in &l.words {
            cv.rect(xt(l.start + wd.start), y + row - 16.0, 1.0, 3.0, INK, 0.7);
        }
    }
    y += row;
    // light brightness
    for lt in &s.lights {
        cv.text(&format!("light {}", lt.entity), 30.0, y + 6.0, 16.0, [0xff, 0xc0, 0x70]);
        let mut prev = None;
        for i in 0..=400 {
            let t = s.duration * i as f32 / 400.0;
            let b = eval::eval(s, t).lights.iter().find(|l| l.entity == lt.entity).and_then(|l| l.brightness).unwrap_or(0.0);
            let p = (xt(t), y + 28.0 - b / 6.0 * 24.0);
            if let Some((px, py)) = prev {
                cv.line(px, py, p.0, p.1, [0xff, 0xc0, 0x70], 2.0);
            }
            prev = Some(p);
        }
        y += row;
    }
    // music and markers
    cv.text("music / markers", 30.0, y + 6.0, 16.0, INK);
    for m in &s.music {
        cv.diamond(xt(m.t).clamp(x0 + 6.0, x1 - 6.0), y + 12.0, 6.0, PALETTE[3]);
        let l = if m.cue.is_empty() { format!("{} {:.1}", m.action, m.intensity) } else { format!("{} {}", m.action, m.cue) };
        cv.text(&l, (xt(m.t) + 9.0).min(x1 - 110.0), y + 4.0, 12.0, DIM);
    }
    for m in &s.markers {
        cv.rect(xt(m.t), y + 20.0, 2.0, 12.0, [0xff, 0x4d, 0x3d], 1.0);
        cv.text(&m.name, xt(m.t) + 4.0, y + 20.0, 12.0, [0xff, 0x8d, 0x7d]);
    }
    cv.save("timeline.png");
}

fn phoneme_panel(cv: &mut Canvas, perf: &Performance, title: &str, y: f32, x0: f32, px_per_s: f32) {
    let xt = |t: f32| x0 + t * px_per_s;
    cv.text(title, 30.0, y, 20.0, INK);
    let yw = y + 34.0;
    for w in &perf.words {
        cv.rect(xt(w.start), yw, xt(w.end) - xt(w.start) - 1.0, 24.0, [0x2c, 0x3e, 0x55], 1.0);
        cv.text(&w.word, xt(w.start) + 3.0, yw + 4.0, 14.0, INK);
    }
    let yp = yw + 30.0;
    for p in &perf.phonemes {
        let v = phonemes::viseme_of(&p.p);
        let col = if p.word < 0 { [0x24, 0x28, 0x30] } else { viseme_color(v) };
        cv.rect(xt(p.start), yp, (xt(p.end) - xt(p.start) - 1.0).max(1.0), 26.0, col, 0.9);
        let lbl = phonemes::base(&p.p);
        if xt(p.end) - xt(p.start) > cv.text_w(lbl, 11.0) + 2.0 {
            cv.text(lbl, xt(p.start) + 1.5, yp + 6.0, 11.0, [0x10, 0x10, 0x10]);
        }
    }
    // dominant viseme per frame, then the mouth openness
    let fps = 60.0;
    let vis = perf.visemes(fps);
    let yv = yp + 32.0;
    for (i, f) in vis.iter().enumerate() {
        let best = (0..15).max_by(|a, b| f[*a].total_cmp(&f[*b])).unwrap();
        cv.rect(xt(i as f32 / fps), yv, px_per_s / fps + 0.5, 14.0, viseme_color(best), 1.0);
        let open = phonemes::jaw(f);
        cv.rect(xt(i as f32 / fps), yv + 42.0 - open * 24.0, px_per_s / fps + 0.5, open * 24.0, [0x7f, 0xc4, 0xff], 0.8);
    }
    cv.text("visemes", 30.0, yv, 13.0, DIM);
    cv.text("mouth open", 30.0, yv + 22.0, 13.0, DIM);
    // pitch targets
    let ypt = yv + 56.0;
    cv.text("pitch (Hz)", 30.0, ypt + 20.0, 13.0, DIM);
    let (lo, hi) = (120.0f32, 320.0f32);
    let fy = |f: f32| ypt + 70.0 - (f - lo) / (hi - lo) * 70.0;
    for hz in [150.0, 200.0, 250.0, 300.0] {
        cv.rect(x0, fy(hz), perf.duration * px_per_s, 1.0, GRID, 1.0);
        cv.text(&format!("{hz:.0}"), x0 + 2.0, fy(hz) - 13.0, 10.0, DIM);
    }
    for wnd in perf.pitch.windows(2) {
        cv.line(xt(wnd[0][0]), fy(wnd[0][1]), xt(wnd[1][0]), fy(wnd[1][1]), [0xff, 0x9a, 0x50], 2.0);
    }
    cv.rect(xt(perf.duration), y + 30.0, 2.0, ypt + 72.0 - y - 30.0, [0xff, 0x4d, 0x3d], 1.0);
    let lbl = format!("{:.2} s", perf.duration);
    let lx = if xt(perf.duration) + 70.0 > cv.img.width() as f32 { xt(perf.duration) - cv.text_w(&lbl, 14.0) - 6.0 } else { xt(perf.duration) + 6.0 };
    cv.text(&lbl, lx, y + 8.0, 14.0, [0xff, 0x8d, 0x7d]);
}

fn phoneme_figure(c: &mut Cinematic) {
    let p = c.voice("Ruth");
    let text = "Then we light the lamp early, and we keep it burning until every last one is home.";
    let neutral = voice::plan("l", text, &p, &Direction { emotion: "neutral".into(), ..Default::default() }, 0);
    let angry = voice::plan("l", text, &p, &Direction { emotion: "angry".into(), intensity: 0.9, emphasis: vec!["every".into()], ..Default::default() }, 0);
    let px = (1800.0 - 140.0) / neutral.duration.max(angry.duration);
    let mut cv = Canvas::new(1800, 640);
    cv.text(&format!("\"{text}\"  (voice: Ruth, 72)"), 30.0, 14.0, 18.0, DIM);
    phoneme_panel(&mut cv, &neutral, "neutral (her composed baseline)", 50.0, 110.0, px);
    phoneme_panel(&mut cv, &angry, "angry 0.9, emphasis \"every\" (her stress response: quicker, higher, wider)", 340.0, 110.0, px);
    // legend
    let mut x = 30.0;
    for (i, v) in VISEMES.iter().enumerate() {
        cv.rect(x, 612.0, 14.0, 14.0, viseme_color(i), 1.0);
        x += 18.0 + cv.text(v, x + 18.0, 610.0, 13.0, DIM) + 10.0;
    }
    cv.save("phonemes_neutral_vs_angry.png");
}

fn waveform_figure(c: &mut Cinematic) {
    let p = c.voice("Ruth");
    let d = Direction { emotion: "amused".into(), intensity: 0.45, emphasis: vec!["many".into()], ..Default::default() };
    let text = "The radio says a great many things, dear. Fetch the kettle.";
    let perf = voice::plan("l", text, &p, &d, 0);
    let audio = voice::render(&perf, &p, &d);
    let (w, h) = (1800u32, 560u32);
    let mut cv = Canvas::new(w, h);
    let (x0, x1) = (90.0f32, w as f32 - 30.0);
    let xt = |t: f32| x0 + t / perf.duration * (x1 - x0);
    cv.text(&format!("Synthesised: \"{text}\"  (Ruth, amused 0.45; {:.2} s, {} samples at 48 kHz)", perf.duration, audio.len()), 30.0, 14.0, 18.0, DIM);
    // words
    for wd in &perf.words {
        cv.rect(xt(wd.start), 50.0, xt(wd.end) - xt(wd.start) - 1.0, 22.0, [0x2c, 0x3e, 0x55], 1.0);
        cv.text(&wd.word, xt(wd.start) + 3.0, 53.0, 13.0, INK);
    }
    // waveform: min/max per pixel column
    let (wy, wh) = (90.0f32, 200.0f32);
    cv.rect(x0, wy + wh * 0.5, x1 - x0, 1.0, GRID, 1.0);
    let cols = (x1 - x0) as usize;
    for i in 0..cols {
        let a = i * audio.len() / cols;
        let b = ((i + 1) * audio.len() / cols).max(a + 1).min(audio.len());
        let (mn, mx) = audio[a..b].iter().fold((0.0f32, 0.0f32), |(l, u), s| (l.min(*s), u.max(*s)));
        cv.rect(x0 + i as f32, wy + wh * 0.5 - mx * wh * 0.5, 1.0, ((mx - mn) * wh * 0.5).max(1.0), [0x7f, 0xc4, 0xff], 0.9);
    }
    cv.text("waveform", 20.0, wy + 4.0, 13.0, DIM);
    // pitch: targets and measured by autocorrelation every 10 ms
    let (py, ph) = (320.0f32, 200.0f32);
    let (lo, hi) = (100.0f32, 300.0f32);
    let fy = |f: f32| py + ph - (f - lo) / (hi - lo) * ph;
    for hz in [100.0, 150.0, 200.0, 250.0, 300.0] {
        cv.rect(x0, fy(hz), x1 - x0, 1.0, GRID, 1.0);
        cv.text(&format!("{hz:.0} Hz"), 20.0, fy(hz) - 7.0, 12.0, DIM);
    }
    for wnd in perf.pitch.windows(2) {
        cv.line(xt(wnd[0][0]), fy(wnd[0][1]), xt(wnd[1][0]), fy(wnd[1][1]), [0xff, 0x9a, 0x50], 2.0);
    }
    let win = 1600usize;
    let mut i = 0;
    while i + win < audio.len() {
        let f = synth::autocorr_pitch(&audio[i..i + win], synth::RATE as f32, 70.0, 400.0);
        if f > 0.0 && f > lo && f < hi {
            cv.diamond(xt((i + win / 2) as f32 / synth::RATE as f32), fy(f), 2.5, [0x9c, 0xe0, 0x9c]);
        }
        i += 480;
    }
    cv.rect(x1 - 430.0, py + 6.0, 16.0, 3.0, [0xff, 0x9a, 0x50], 1.0);
    cv.text("pitch targets (direction, accents, declination)", x1 - 408.0, py - 2.0, 13.0, DIM);
    cv.diamond(x1 - 422.0, py + 26.0, 3.0, [0x9c, 0xe0, 0x9c]);
    cv.text("measured from the audio (autocorrelation)", x1 - 408.0, py + 18.0, 13.0, DIM);
    cv.save("waveform_pitch.png");
}

#[test]
#[ignore]
fn cinematic_figures() {
    let (mut c, s) = demo();
    timeline_figure(&s);
    phoneme_figure(&mut c);
    waveform_figure(&mut c);
}

/// The overlay (letterbox, subtitle, timeline strip) drawn by the real HUD shader over a plain background.
/// Needs a Vulkan device; lavapipe (mesa-vulkan-drivers) works.
#[test]
#[ignore]
fn cinematic_overlay_preview() {
    let (_, s) = demo();
    let (w, h) = (1600u32, 900u32);
    let bg = RgbaImage::from_fn(w, h, |_, y| {
        let k = y as f32 / h as f32;
        Rgba([(40.0 + 60.0 * k) as u8, (60.0 + 50.0 * k) as u8, (90.0 + 30.0 * (1.0 - k)) as u8, 255])
    });
    let t = s.dialogue[3].start + 1.0;
    let f = eval::eval(&s, t);
    let mut ui = crate::game_ui::GameUi::default();
    for (id, v) in super::overlay::widgets(&s, &f, w as f32 / h as f32, true) {
        ui.show(&id, &v).unwrap();
    }
    let mut g = vec![];
    ui.glyphs(w, h, &crate::input::InputMap::default(), &mut g);
    let img = crate::renderer::hud_preview(&bg, &g, None, [0.0; 4]);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/images/cinematic");
    std::fs::create_dir_all(&dir).unwrap();
    img.save(dir.join("overlay.png")).unwrap();
}
