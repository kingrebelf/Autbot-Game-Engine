//! The README's sound figures, rendered from the engine's own synthesis:
//! `cargo test audio_figures -- --ignored` writes PNGs into docs/images/audio/.
//! Spectrograms are short-time Fourier transforms (Hann window), drawn with the
//! engine's own font.

#![allow(clippy::needless_range_loop)]

use crate::audio_dsp::tests::mixer;
use crate::audio_dsp::{AmbParams, Cmd, DialogueTag, MusicCmd, Play, Policy, Sound, Spatial, BUS_DIALOGUE, BUS_MUSIC, BUS_VEHICLES, NBUS};
use crate::audio_engine_synth::{EngineSynth, Profile};
use crate::audio_foley::{render_step, Shoe, ALL_SHOES, ALL_SURFACES};
use crate::audio_music::Music;
use crate::audio_reverb::{Reverb, PRESETS};
use crate::audio_spatial::{spatialize, Falloff, Listener, Path};
use crate::uikit::{raster, width, Font};
use glam::DVec3;
use image::{Rgb, RgbImage};

const SR: f32 = 48_000.0;
const BG: [u8; 3] = [20, 22, 27];
const PANEL: [u8; 3] = [30, 33, 40];
const TEXT: [u8; 3] = [230, 232, 236];
const DIM: [u8; 3] = [150, 156, 168];
const ACCENT: [u8; 3] = [255, 170, 60];
const BLUE: [u8; 3] = [90, 170, 255];

struct Canvas {
    img: RgbImage,
}

impl Canvas {
    fn new(w: u32, h: u32) -> Self {
        Canvas { img: RgbImage::from_pixel(w, h, Rgb(BG)) }
    }
    fn put(&mut self, x: i32, y: i32, c: [u8; 3], a: f32) {
        if x < 0 || y < 0 || x >= self.img.width() as i32 || y >= self.img.height() as i32 {
            return;
        }
        let p = self.img.get_pixel_mut(x as u32, y as u32);
        for k in 0..3 {
            p.0[k] = (p.0[k] as f32 * (1.0 - a) + c[k] as f32 * a).round() as u8;
        }
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: [u8; 3]) {
        for yy in y..y + h {
            for xx in x..x + w {
                self.put(xx, yy, c, 1.0);
            }
        }
    }
    fn text(&mut self, x: f32, cy: f32, s: &str, size: f32, c: [u8; 3]) {
        let mut pts = vec![];
        raster(x, cy, s, Font::Sans, size, 0.0, 0.0, &mut |px, py, fill, _| pts.push((px, py, fill)));
        for (px, py, f) in pts {
            self.put(px, py, c, f);
        }
    }
    fn text_centre(&mut self, cx: f32, cy: f32, s: &str, size: f32, c: [u8; 3]) {
        let w = width(s, Font::Sans, size);
        self.text(cx - w * 0.5, cy, s, size, c);
    }
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: [u8; 3], thick: f32) {
        let n = ((x1 - x0).abs().max((y1 - y0).abs()) * 2.0).max(1.0) as i32;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            let r = thick * 0.5;
            for dy in (-r.ceil() as i32)..=(r.ceil() as i32) {
                for dx in (-r.ceil() as i32)..=(r.ceil() as i32) {
                    let d = ((dx * dx + dy * dy) as f32).sqrt();
                    let a = (r + 0.5 - d).clamp(0.0, 1.0);
                    if a > 0.0 {
                        self.put(x.round() as i32 + dx, y.round() as i32 + dy, c, a);
                    }
                }
            }
        }
    }
    fn title(&mut self, title: &str, subtitle: &str) {
        self.text(28.0, 30.0, title, 26.0, TEXT);
        self.text(28.0, 60.0, subtitle, 15.0, DIM);
    }
    fn save(&self, name: &str) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/images/audio");
        std::fs::create_dir_all(dir).unwrap();
        self.img.save(format!("{dir}/{name}")).unwrap();
    }
}

/// Inferno-like colour map, t in 0..1.
fn heat(t: f32) -> [u8; 3] {
    const STOPS: [[f32; 3]; 8] = [[0.0, 0.0, 4.0], [40.0, 11.0, 84.0], [101.0, 21.0, 110.0], [159.0, 42.0, 99.0], [212.0, 72.0, 66.0], [245.0, 125.0, 21.0], [250.0, 193.0, 39.0], [252.0, 255.0, 164.0]];
    let t = t.clamp(0.0, 1.0) * 7.0;
    let i = (t as usize).min(6);
    let f = t - i as f32;
    std::array::from_fn(|k| (STOPS[i][k] + (STOPS[i + 1][k] - STOPS[i][k]) * f) as u8)
}

fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -std::f32::consts::TAU / len as f32;
        for start in (0..n).step_by(len) {
            for k in 0..len / 2 {
                let (s, c) = (ang * k as f32).sin_cos();
                let (a, b) = (start + k, start + k + len / 2);
                let (tr, ti) = (re[b] * c - im[b] * s, re[b] * s + im[b] * c);
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
            }
        }
        len <<= 1;
    }
}

/// Spectrogram in dB: columns of `n/2` bins.
fn stft(x: &[f32], n: usize, hop: usize) -> Vec<Vec<f32>> {
    let win: Vec<f32> = (0..n).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos()).collect();
    let mut cols = vec![];
    let mut start = 0;
    while start + n <= x.len() {
        let mut re: Vec<f32> = (0..n).map(|i| x[start + i] * win[i]).collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        cols.push((0..n / 2).map(|k| 10.0 * ((re[k] * re[k] + im[k] * im[k]) / n as f32 + 1e-12).log10()).collect());
        start += hop;
    }
    cols
}

/// Draw a spectrogram panel with a frequency axis (Hz) up to `fmax` and a time axis.
#[allow(clippy::too_many_arguments)]
fn spectrogram(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, sig: &[f32], fmax: f32, range_db: f32, label: &str, seconds_axis: bool) {
    c.rect(x, y, w, h, PANEL);
    let n = 2048;
    let hop = (sig.len() / w.max(1) as usize).max(64);
    let cols = stft(sig, n, hop);
    if cols.is_empty() {
        return;
    }
    let peak = cols.iter().flatten().cloned().fold(-200.0f32, f32::max);
    let bins = (fmax / (SR / n as f32)) as usize;
    for px in 0..w {
        let col = &cols[(px as usize * cols.len() / w as usize).min(cols.len() - 1)];
        for py in 0..h {
            let f = (h - 1 - py) as f32 / h as f32;
            let b = ((f * bins as f32) as usize).min(col.len() - 1);
            let t = (col[b] - (peak - range_db)) / range_db;
            c.put(x + px, y + py, heat(t), 1.0);
        }
    }
    // axes
    let step = [100.0, 200.0, 250.0, 500.0, 1000.0, 2000.0, 5000.0].into_iter().find(|s| fmax / s <= 6.0).unwrap_or(5000.0);
    let mut f = 0.0;
    while f <= fmax + 1.0 {
        let py = y as f32 + h as f32 * (1.0 - f / fmax);
        let s = if f >= 1000.0 { format!("{}k", f / 1000.0) } else { format!("{f}") };
        c.text(x as f32 - 8.0 - width(&s, Font::Sans, 12.0), py, &s, 12.0, DIM);
        f += step;
    }
    if seconds_axis {
        let secs = sig.len() as f32 / SR;
        let st = if secs > 8.0 { 2.0 } else if secs > 2.0 { 1.0 } else { 0.25 };
        let mut t = 0.0;
        while t <= secs + 1e-3 {
            let px = x as f32 + w as f32 * t / secs;
            c.text_centre(px, (y + h) as f32 + 12.0, &format!("{t}s"), 12.0, DIM);
            t += st;
        }
    }
    c.text(x as f32 + 10.0, y as f32 + 14.0, label, 15.0, TEXT);
}

fn engine_sweep(profile: &str, secs: f32) -> Vec<f32> {
    let mut e = EngineSynth::new(Profile::parse(profile).unwrap(), SR, 3);
    let n = (SR * secs) as usize;
    (0..n)
        .map(|i| {
            if i % 480 == 0 {
                let t = i as f32 / n as f32;
                e.set(900.0 + 5600.0 * t, 0.6, false);
                if i == 0 {
                    e.settle();
                }
            }
            e.next()
        })
        .collect()
}

fn unity() -> AmbParams {
    AmbParams { bus_gain: [1.0; NBUS], ..Default::default() }
}

fn left(v: &[f32]) -> Vec<f32> {
    v.chunks(2).map(|c| (c[0] + c[1]) * 0.5).collect()
}

#[test]
#[ignore]
fn audio_figures() {
    // 1. engine rpm sweeps: V8 against inline-4
    {
        let mut c = Canvas::new(1280, 720);
        c.title("Engine synthesis: rpm sweep 900 to 6500 rpm", "Fundamental = rpm x cylinders / 120 Hz. The V8 fires twice as often as the inline-4 and its uneven bank pattern adds half-orders (burble).");
        let v8 = engine_sweep("v8", 6.0);
        let i4 = engine_sweep("inline4", 6.0);
        spectrogram(&mut c, 80, 90, 1170, 280, &v8, 1500.0, 60.0, "V8 (cross-plane)", false);
        spectrogram(&mut c, 80, 400, 1170, 280, &i4, 1500.0, 60.0, "Inline-4 (turbo)", true);
        // expected fundamentals
        for (y0, cyl) in [(90, 8.0), (400, 4.0)] {
            let f = |rpm: f32| rpm * cyl / 120.0;
            let py = |hz: f32| y0 as f32 + 280.0 * (1.0 - hz / 1500.0);
            c.line(80.0, py(f(900.0)), 1250.0, py(f(6500.0)), BLUE, 1.0);
        }
        c.text(1000.0, 706.0, "blue: rpm x cylinders / 120", 12.0, BLUE);
        c.save("engine_rpm_sweep.png");
    }
    // 2. Doppler fly-by: a V8 passing at 30 m/s, 8 m from the listener
    {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        let l = Listener::default();
        let vel = DVec3::new(30.0, 0.0, 0.0);
        let mut play = Play::new(Sound::Engine { profile: Profile::parse("v8").unwrap(), rpm: 3200.0, load: 0.5 }, 1.0, 0.0, BUS_VEHICLES, "car");
        play.id = 1;
        play.looping = true;
        let secs = 6.0;
        let mut out = vec![];
        let blocks = (SR * secs / 960.0) as usize;
        let mut rates = vec![];
        for b in 0..blocks {
            let t = b as f32 * 0.02 - secs / 2.0;
            let pos = DVec3::new(30.0 * t as f64, 0.0, -8.0);
            let path = Path { pos, gain: 1.0, lowpass: 20_000.0, via: vec![], muffled: false };
            let s: Spatial = spatialize(&l, vel, &Falloff::ENGINE, 1.0, (1.0, 20_000.0), &path, 0.0);
            rates.push(s.rate);
            if b == 0 {
                m.command(Cmd::Play(play.clone().with_spatial(s)));
            } else {
                m.command(Cmd::Update(1, s));
            }
            let mut buf = vec![0.0; 960 * 2];
            m.render(&mut buf, 2);
            out.extend(left(&buf));
        }
        let mut c = Canvas::new(1280, 640);
        c.title("Doppler fly-by: a V8 at 3200 rpm passing at 30 m/s, 8 m away", "The pitch is read at a fractional rate (343 + v_listener) / (343 + v_source): about +9.6% approaching, -8% leaving, with distance attenuation and air absorption.");
        spectrogram(&mut c, 80, 90, 1170, 380, &out, 1200.0, 55.0, "spectrogram (Hz)", true);
        // the Doppler rate over time
        c.rect(80, 510, 1170, 100, PANEL);
        let (lo, hi) = (0.88f32, 1.12f32);
        for (i, w) in rates.windows(2).enumerate() {
            let x0 = 80.0 + 1170.0 * i as f32 / rates.len() as f32;
            let x1 = 80.0 + 1170.0 * (i + 1) as f32 / rates.len() as f32;
            let y = |r: f32| 510.0 + 100.0 * (1.0 - (r - lo) / (hi - lo));
            c.line(x0, y(w[0]), x1, y(w[1]), ACCENT, 2.0);
        }
        c.line(80.0, 560.0, 1250.0, 560.0, DIM, 1.0);
        c.text(90.0, 524.0, "playback rate (1 = unshifted)", 13.0, TEXT);
        c.text(30.0, 520.0, "1.12", 12.0, DIM);
        c.text(30.0, 560.0, "1.00", 12.0, DIM);
        c.text(30.0, 600.0, "0.88", 12.0, DIM);
        c.save("doppler_flyby.png");
    }
    // 3. reverb tails, one panel per preset
    {
        let mut c = Canvas::new(1280, 820);
        c.title("Reverb presets: the tail of one hand clap", "Envelope in dB (60 dB range) over 4 s after an impulse into each preset's reverb. Zones crossfade between these as the listener moves.");
        for (k, (name, p)) in PRESETS.iter().enumerate() {
            let (col, row) = (k % 4, k / 4);
            let (x, y, w, h) = (60 + col as i32 * 300, 100 + row as i32 * 235, 280, 200);
            c.rect(x, y, w, h, PANEL);
            let mut r = Reverb::new(SR);
            r.set_now(*p);
            let n = (SR * 4.0) as usize;
            let mut env = vec![];
            let mut acc = 0.0;
            for i in 0..n {
                let x = if i < 48 { 1.0 - i as f32 / 48.0 } else { 0.0 };
                let (a, b) = r.process(x, x);
                acc += a * a + b * b;
                if i % 240 == 239 {
                    env.push((acc / 480.0).sqrt());
                    acc = 0.0;
                }
            }
            let peak = env.iter().cloned().fold(1e-9, f32::max);
            let db: Vec<f32> = env.iter().map(|e| (20.0 * (e / peak).max(1e-6).log10()).max(-60.0)).collect();
            for i in 0..db.len() {
                let px = x + (i as i32 * w / db.len() as i32);
                let top = y as f32 + h as f32 * (-db[i] / 60.0);
                for py in top as i32..y + h {
                    c.put(px, py, heat(0.25 + 0.6 * (1.0 + db[i] / 60.0)), 1.0);
                    c.put(px + 1, py, heat(0.25 + 0.6 * (1.0 + db[i] / 60.0)), 1.0);
                }
            }
            let info = format!("RT60 {:.1} s, wet {:.2}", p.decay, p.wet);
            let right = (x + w) as f32 - 12.0;
            c.text(right - width(name, Font::Sans, 16.0), y as f32 + 16.0, name, 16.0, TEXT);
            c.text(right - width(&info, Font::Sans, 12.0), y as f32 + 36.0, &info, 12.0, DIM);
        }
        c.text(60.0, 806.0, "each panel: 0 to 4 s across, 0 to -60 dB down", 12.0, DIM);
        c.save("reverb_tails.png");
    }
    // 4. music intensity ramp
    {
        let mut mu = Music::new(SR);
        mu.set_state(0);
        mu.on = true;
        let secs = 24.0;
        let n = (SR * secs) as usize;
        let mut out = Vec::with_capacity(n);
        let mut gains = vec![];
        for i in 0..n {
            if i % 4800 == 0 {
                mu.intensity = i as f32 / n as f32;
                gains.push(mu.layer_gain);
            }
            let (l, r) = mu.next();
            out.push((l + r) * 0.5);
        }
        let mut c = Canvas::new(1280, 680);
        c.title("Adaptive music: intensity 0 to 1 in the explore state (A major, I-V-vi-IV)", "Layers come in as intensity rises: pad, then bass (0.2), percussion (0.45), arpeggio (0.7). State changes wait for the next bar line.");
        spectrogram(&mut c, 80, 90, 1170, 360, &out, 4000.0, 60.0, "spectrogram (Hz)", true);
        c.rect(80, 490, 1170, 150, PANEL);
        let colours = [[120, 200, 255], [120, 255, 160], [255, 120, 120], [255, 210, 90]];
        for (k, name) in ["pad", "bass", "percussion", "arp"].iter().enumerate() {
            for (i, w) in gains.windows(2).enumerate() {
                let x0 = 80.0 + 1170.0 * i as f32 / gains.len() as f32;
                let x1 = 80.0 + 1170.0 * (i + 1) as f32 / gains.len() as f32;
                let y = |g: f32| 630.0 - 130.0 * g;
                c.line(x0, y(w[0][k]), x1, y(w[1][k]), colours[k], 2.0);
            }
            c.text(95.0 + k as f32 * 120.0, 505.0, name, 13.0, colours[k]);
        }
        c.text(800.0, 505.0, "layer levels (0 to 1)", 13.0, DIM);
        c.save("music_intensity.png");
    }
    // 5. ducking under dialogue
    {
        let mut m = mixer();
        m.command(Cmd::Params(unity()));
        m.command(Cmd::Music(MusicCmd::State(6)));
        m.command(Cmd::Music(MusicCmd::Intensity(0.8)));
        m.command(Cmd::Music(MusicCmd::On(true)));
        let line = crate::audio::babble(3.0, 11, 120.0);
        let secs = 9.0;
        let blocks = (SR * secs / 960.0) as usize;
        let (mut music, mut dial, mut duck) = (vec![], vec![], vec![]);
        for b in 0..blocks {
            if b == 150 {
                let mut p = Play::new(Sound::Sample { data: std::sync::Arc::new(line.clone()), channels: 1, rate: SR }, 1.0, 0.0, BUS_DIALOGUE, "line");
                p.id = 2;
                p.dialogue = Some(DialogueTag { priority: 5, speaker: "narrator".into(), policy: Policy::Interrupt });
                m.command(Cmd::Play(p));
            }
            let mut buf = vec![0.0; 960 * 2];
            m.render(&mut buf, 2);
            music.push(m_meter(&m, BUS_MUSIC));
            dial.push(m_meter(&m, BUS_DIALOGUE));
            duck.push(crate::audio_dsp::load(&m_meters(&m).duck_db[BUS_MUSIC]));
        }
        let mut c = Canvas::new(1280, 560);
        c.title("Ducking: the music bus dips 9 dB while a dialogue line plays", "Dialogue is a sidechain key: music, ambience, effects and vehicles duck smoothly (attack 0.12 s, release 0.6 s); set_mix changes depth and timing.");
        c.rect(80, 90, 1170, 380, PANEL);
        let db = |v: f32| (20.0 * v.max(1e-5).log10()).max(-60.0);
        let y = |d: f32| 90.0 + 380.0 * (-d / 60.0);
        for (series, col) in [(&music, BLUE), (&dial, ACCENT)] {
            for (i, w) in series.windows(2).enumerate() {
                let x0 = 80.0 + 1170.0 * i as f32 / series.len() as f32;
                let x1 = 80.0 + 1170.0 * (i + 1) as f32 / series.len() as f32;
                c.line(x0, y(db(w[0])), x1, y(db(w[1])), col, 2.0);
            }
        }
        for (i, w) in duck.windows(2).enumerate() {
            let x0 = 80.0 + 1170.0 * i as f32 / duck.len() as f32;
            let x1 = 80.0 + 1170.0 * (i + 1) as f32 / duck.len() as f32;
            c.line(x0, y(-w[0]), x1, y(-w[1]), [140, 255, 150], 1.5);
        }
        for d in [0, -12, -24, -36, -48, -60] {
            c.text(40.0, y(d as f32), &format!("{d} dB"), 12.0, DIM);
        }
        for t in 0..=9 {
            c.text_centre(80.0 + 1170.0 * t as f32 / 9.0, 484.0, &format!("{t}s"), 12.0, DIM);
        }
        c.text(100.0, 520.0, "music bus level", 14.0, BLUE);
        c.text(260.0, 520.0, "dialogue bus level", 14.0, ACCENT);
        c.text(440.0, 520.0, "duck applied to music (dB down)", 14.0, [140, 255, 150]);
        c.save("ducking.png");
    }
    // 6. footsteps: every surface (sneaker) and every shoe (on concrete)
    {
        let mut c = Canvas::new(1280, 980);
        c.title("Footsteps: 15 surfaces and 5 shoes, synthesised", "Each panel: one step (heel then ball of the foot), 0 to 12 kHz, 0.45 s. Surfaces shape the noise, texture and resonances; shoes shape the strike.");
        let mut panels: Vec<(String, Vec<f32>)> = ALL_SURFACES.iter().map(|s| (format!("{} (sneaker)", s.name()), render_step(*s, Shoe::Sneaker, 5))).collect();
        panels.extend(ALL_SHOES.iter().map(|h| (format!("{} on concrete", h.name()), render_step(crate::audio_foley::Surface::Concrete, *h, 5))));
        for (k, (name, sig)) in panels.iter().enumerate() {
            let (col, row) = (k % 5, k / 5);
            let (x, y, w, h) = (70 + col as i32 * 242, 100 + row as i32 * 215, 222, 180);
            let mut s = sig.clone();
            s.resize((SR * 0.45) as usize, 0.0);
            // pad the front so the step starts inside the first window
            let mut padded = vec![0.0; 1024];
            padded.extend(s);
            spectrogram(&mut c, x, y, w, h, &padded, 12_000.0, 48.0, name, false);
        }
        c.save("footsteps.png");
    }
    // 7. weather, water and wildlife
    {
        let mut c = Canvas::new(1280, 960);
        c.title("Weather, water and wildlife, synthesised", "Each panel: 10 s, 0 to 10 kHz, 60 dB. Every voice is alone here; in the world they follow the wind, the rain, the hour, the season and the ground.");
        let q = AmbParams { temp: 24.0, ..unity() };
        let panels: Vec<(&str, AmbParams)> = vec![
            ("wind, a strong breeze", AmbParams { wind: 1.0, ..q }),
            ("wind in the trees", AmbParams { wind: 0.7, forest: 1.0, ..q }),
            ("light rain on a street", AmbParams { rain: 0.3, hard: 0.8, ..q }),
            ("rain on leaves", AmbParams { rain: 0.6, forest: 1.0, ..q }),
            ("rain on the roof, from indoors", AmbParams { rain: 0.8, roof: 1.0, indoors: 1.0, ..q }),
            ("surf", AmbParams { surf: 1.0, ..q }),
            ("a stream", AmbParams { stream: 1.0, ..q }),
            ("birds at dawn", AmbParams { birds: 1.0, forest: 0.6, ..q }),
            ("crickets at 24 C", AmbParams { insects: 1.0, ..q }),
            ("cicadas", AmbParams { cicadas: 1.0, ..q }),
            ("frogs", AmbParams { frogs: 1.0, ..q }),
            ("a town, far off", AmbParams { town: 1.0, ..q }),
        ];
        for (k, (name, a)) in panels.into_iter().enumerate() {
            let mut m = mixer();
            m.command(Cmd::Params(a));
            let mut buf = vec![0.0; 960 * 2];
            let mut out = vec![];
            for b in 0..700 {
                m.render(&mut buf, 2);
                if b >= 200 {
                    out.extend(left(&buf));
                }
            }
            let (x, y) = (60 + (k % 3) as i32 * 408, 90 + (k / 3) as i32 * 215);
            spectrogram(&mut c, x, y, 360, 180, &out, 10_000.0, 60.0, name, true);
        }
        c.save("nature.png");
    }
    // 8. gameplay sounds
    {
        use crate::audio_fx::{Fx, FxSynth, Gun, Mat};
        let mut c = Canvas::new(1280, 960);
        c.title("Gameplay sounds, synthesised", "Each panel: 0 to 12 kHz, 60 dB. Impacts ring at the modes of their material; a thunderclap is a kilometres-long channel heard one stretch at a time.");
        let panels: Vec<(&str, Fx, f32)> = vec![
            ("pistol", Fx::Gunshot(Gun::Pistol), 1.0),
            ("sniper rifle", Fx::Gunshot(Gun::Sniper), 1.0),
            ("suppressed", Fx::Gunshot(Gun::Suppressed), 1.0),
            ("explosion", Fx::Explosion(1.0), 3.0),
            ("thunder, 1 km", Fx::Thunder(1000.0), 10.0),
            ("thunder, 5 km", Fx::Thunder(5000.0), 14.0),
            ("a hit on metal", Fx::Impact(Mat::Metal, 0.7), 1.0),
            ("a hit on wood", Fx::Impact(Mat::Wood, 0.7), 1.0),
            ("a hit on stone", Fx::Impact(Mat::Stone, 0.7), 1.0),
            ("breaking glass", Fx::GlassBreak(0.8), 1.5),
            ("a car crash", Fx::CarCrash(0.9), 2.4),
            ("a door closing", Fx::DoorClose, 0.8),
            ("a siren", Fx::Siren(0), 6.0),
            ("a fire", Fx::Fire(0.8), 5.0),
            ("a cheering crowd", Fx::Crowd(0.9, 1.0), 5.0),
            ("a tree coming down", Fx::Crash, 3.0),
        ];
        for (k, (name, fx, secs)) in panels.into_iter().enumerate() {
            let mut s = FxSynth::new(fx, secs, 7, SR);
            let mut out = vec![0.0f32; 1024];
            while out.len() < (SR * secs) as usize {
                let mut b = [0.0f32; 64];
                s.fill(&mut b, SR);
                out.extend(b);
            }
            let (x, y) = (60 + (k % 4) as i32 * 306, 90 + (k / 4) as i32 * 215);
            spectrogram(&mut c, x, y, 262, 180, &out, 12_000.0, 60.0, name, true);
        }
        c.save("effects.png");
    }
    // a quick check that the files exist
    for f in ["nature.png", "effects.png", "engine_rpm_sweep.png", "doppler_flyby.png", "reverb_tails.png", "music_intensity.png", "ducking.png", "footsteps.png"] {
        let p = format!("{}/docs/images/audio/{f}", env!("CARGO_MANIFEST_DIR"));
        assert!(std::fs::metadata(&p).map(|m| m.len() > 10_000).unwrap_or(false), "{p}");
    }
}

fn m_meters(m: &crate::audio_dsp::Mixer) -> &crate::audio_dsp::Meters {
    m.meters()
}

fn m_meter(m: &crate::audio_dsp::Mixer, bus: usize) -> f32 {
    m.meters().read(bus).1
}
