//! `autbot steady`: how clean and steady the picture is, in numbers.
//!
//! A still picture can look perfect while the same view crawls, flickers or smears as soon as the camera moves.
//! For each of the `--views` this plays the same camera moves twice with the world standing still but for its wind:
//!
//! 1. as the player sees them: one frame per camera place, each building on the frame before;
//! 2. the truth: at every place the camera waits until the picture has settled, drawn at twice the resolution.
//!
//! What the first has and the second has not is the fault of anti-aliasing, sharpening, noise and levels of detail:
//!
//! - `shimmer`: how much a pixel changes from one frame to the next beyond what the move itself changes (mean, and
//!   the worst hundredth). Crawling edges, sparkling highlights and boiling noise.
//! - `error`: the mean difference from the truth.
//! - `sharpness`: the strength of fine detail as a share of the truth's (1 = the same, below = blurred, above =
//!   jagged or over-sharpened).
//! The moves are `still` (the camera at rest), `wind` (at rest, while leaves and water move), `walk` and `turn`.
//!
//! All in steps of 8-bit luminance (0 to 255). See docs/RENDERING.md "Measuring a steady picture".

use crate::engine::Engine;

/// Frames of each move that are compared, after a run-up that lets the history build.
const FRAMES: usize = 16;
const RUN_UP: usize = 24;
/// Frames the camera waits at a place for the truth.
const WAIT: usize = 24;

/// A picture's luminance, 0 to 255.
struct Grey {
    w: usize,
    v: Vec<f32>,
}

impl Grey {
    fn new(img: &image::RgbaImage) -> Grey {
        Grey { w: img.width() as usize, v: img.pixels().map(|p| 0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32).collect() }
    }

    /// Mean strength of the finest detail: how far each pixel lies from the mean of its four neighbours.
    fn detail(&self) -> f64 {
        let (w, h) = (self.w, self.v.len() / self.w.max(1));
        if w < 3 || h < 3 {
            return 0.0;
        }
        let mut sum = 0.0f64;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let i = y * w + x;
                sum += (self.v[i] - 0.25 * (self.v[i - 1] + self.v[i + 1] + self.v[i - w] + self.v[i + w])).abs() as f64;
            }
        }
        sum / ((w - 2) * (h - 2)) as f64
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Score {
    pub shimmer: f64,
    pub shimmer_p99: f64,
    pub error: f64,
    pub sharpness: f64,
}

/// Compare frames as seen in motion with the settled pictures of the same places.
fn score(seen: &[Grey], truth: &[Grey]) -> Score {
    let (mut err, mut n, mut flick, mut m) = (0.0f64, 0usize, 0.0f64, 0usize);
    // (how often each size of change occurs, in tenths of a step)
    let mut hist = vec![0u64; 2561];
    for (s, t) in seen.iter().zip(truth) {
        err += s.v.iter().zip(&t.v).map(|(a, b)| (a - b).abs() as f64).sum::<f64>();
        n += s.v.len();
    }
    for (s, t) in seen.windows(2).zip(truth.windows(2)) {
        for i in 0..s[0].v.len() {
            let d = ((s[1].v[i] - s[0].v[i]) - (t[1].v[i] - t[0].v[i])).abs();
            flick += d as f64;
            hist[((d * 10.0) as usize).min(2560)] += 1;
        }
        m += s[0].v.len();
    }
    let mut left = m as u64 / 100;
    let mut p99 = 0.0;
    for (i, &c) in hist.iter().enumerate().rev() {
        if c > left {
            p99 = i as f64 / 10.0;
            break;
        }
        left -= c;
    }
    let (a, b) = (seen.iter().map(Grey::detail).sum::<f64>(), truth.iter().map(Grey::detail).sum::<f64>());
    Score { shimmer: flick / m.max(1) as f64, shimmer_p99: p99, error: err / n.max(1) as f64, sharpness: if b > 0.0 { a / b } else { 1.0 } }
}

/// The camera moves: name, metres forward and degrees of turn a frame. In "wind" the camera rests and the clock that
/// leaves and water move by runs, 60 frames a second.
const MOVES: &[(&str, f32, f32)] = &[("still", 0.0, 0.0), ("wind", 0.0, 0.0), ("walk", 1.5 / 60.0, 0.0), ("turn", 0.0, 12.0 / 60.0)];

/// Measure one view (x, z, height, yaw, pitch). `out` (without `.png`) saves the last frame of each move and its truth.
pub fn run(e: &mut Engine, cam: [f32; 5], (w, h): (u32, u32), out: Option<&str>) -> Result<Vec<(&'static str, Score)>, String> {
    let tex = e.renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("steady"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let began = e.time;
    let place = |e: &mut Engine, mv: &(&str, f32, f32), i: usize| {
        e.time = began + if mv.0 == "wind" { i as f64 / 60.0 } else { 0.0 };
        let (go, yaw) = (mv.1 * i as f32, cam[3] + mv.2 * i as f32);
        let (sin, cos) = cam[3].to_radians().sin_cos();
        e.place_camera(cam[0] + go * sin, cam[1] - go * cos, cam[2], yaw, cam[4].clamp(-89.0, 89.0));
    };
    let frame = |e: &mut Engine, dt: f32| {
        e.update(dt);
        // (without the interface: its numbers change by themselves)
        let f = e.build_frame(w, h, false);
        e.renderer.render(&f.as_frame(), &view);
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
    };
    place(e, &MOVES[0], 0);
    e.settle(120.0);
    // (long enough for exposure, wetness and what is made on side threads to arrive)
    for _ in 0..240 {
        frame(e, 1.0 / 60.0);
    }
    let play = |e: &mut Engine, mv: &(&'static str, f32, f32), wait: usize| -> Vec<Grey> {
        place(e, mv, 0);
        for _ in 0..WAIT {
            frame(e, 0.0);
        }
        let mut list = vec![];
        for i in 0..RUN_UP + FRAMES {
            if wait > 1 && i < RUN_UP {
                continue;
            }
            place(e, mv, i);
            for _ in 0..wait {
                frame(e, 0.0);
            }
            if i >= RUN_UP {
                let img = e.renderer.read_texture(&tex);
                if let (Some(o), true) = (out, i + 1 == RUN_UP + FRAMES) {
                    let name = format!("{o}_{}{}.png", mv.0, if wait > 1 { "_truth" } else { "" });
                    if let Err(er) = img.save(&name) {
                        log::warn!("cannot save {name}: {er}");
                    }
                }
                list.push(Grey::new(&img));
            }
        }
        list
    };
    let seen: Vec<Vec<Grey>> = MOVES.iter().map(|mv| play(e, mv, 1)).collect();
    let old = e.settings.clone();
    e.settings.render_scale = 2.0;
    e.settings.taa = true;
    e.settings.sharpen = 0.0;
    e.apply_settings_change(&old);
    let truth: Vec<Vec<Grey>> = MOVES.iter().map(|mv| play(e, mv, WAIT)).collect();
    let now = std::mem::replace(&mut e.settings, old);
    e.apply_settings_change(&now);
    Ok(MOVES.iter().zip(seen.iter().zip(&truth)).map(|(mv, (s, t))| (mv.0, score(s, t))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(f: impl Fn(usize, usize) -> f32) -> Grey {
        Grey { w: 32, v: (0..32 * 32).map(|i| f(i % 32, i / 32)).collect() }
    }

    #[test]
    fn a_frame_that_matches_the_truth_scores_nothing() {
        let list = || (0..4).map(|k| grey(|x, y| ((x + k) * 7 + y * 3) as f32 % 200.0)).collect::<Vec<_>>();
        let s = score(&list(), &list());
        assert_eq!((s.shimmer, s.shimmer_p99, s.error), (0.0, 0.0, 0.0));
        assert!((s.sharpness - 1.0).abs() < 1e-9);
    }

    #[test]
    fn flicker_counts_and_a_steady_offset_does_not() {
        let truth: Vec<_> = (0..4).map(|_| grey(|x, _| x as f32)).collect();
        let offset: Vec<_> = (0..4).map(|_| grey(|x, _| x as f32 + 10.0)).collect();
        let s = score(&offset, &truth);
        assert!(s.shimmer == 0.0 && (s.error - 10.0).abs() < 1e-3);
        // one pixel in 32 blinks by 50 every frame
        let blink: Vec<_> = (0..4).map(|k| grey(|x, _| x as f32 + if x == 5 && k % 2 == 0 { 50.0 } else { 0.0 })).collect();
        let s = score(&blink, &truth);
        assert!((s.shimmer - 50.0 / 32.0).abs() < 1e-3 && (s.shimmer_p99 - 50.0).abs() < 0.2, "{s:?}");
    }

    #[test]
    fn blur_lowers_sharpness() {
        let sharp = [grey(|x, _| if x % 2 == 0 { 0.0 } else { 100.0 })];
        let soft = [grey(|x, _| if x % 2 == 0 { 25.0 } else { 75.0 })];
        assert!((score(&soft, &sharp).sharpness - 0.5).abs() < 1e-6);
    }
}
