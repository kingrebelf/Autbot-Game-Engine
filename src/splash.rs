//! The "Made with Autbot" splash screen and window icon.
//!
//! Every windowed game built on Autbot Engine opens with this splash. The images are compiled into
//! the executable, so a game needs no files to show it. It is part of the engine's branding: the
//! licence asks that games keep it (see BRANDING.md). It plays like `assets/branding/autbot_splash_animated.mp4`:
//! the planet rises out of black, the logo fades in, holds, then everything fades to black and the
//! game fades in. The world loads while the logo is held, and the logo stays up (with a progress bar under
//! it, and a line that says what is being done) until the world around the player has finished loading: every
//! start-scene town is built, the plants within [`crate::forest::NEAR`] metres stand and frame times have settled. See
//! [`LoadProgress`]. The woods farther out grow on during play.
//!
//! While the world loads the splash is drawn by a thread of its own (see [`Curtain`]), so it keeps moving whatever
//! the main thread is in the middle of.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const BACKGROUND: &[u8] = include_bytes!("../assets/branding/splash_background.jpg");
const LOGO: &[u8] = include_bytes!("../assets/branding/splash_logo.png");
const ICON: &[u8] = include_bytes!("../assets/branding/autbot_icon.png");

/// Where the logo layer sits on the 1920x1080 background, in pixels (x0, y0, x1, y1).
const LOGO_RECT: [f32; 4] = [646.0, 348.0, 1238.0, 557.0];
const IMAGE_SIZE: [f32; 2] = [1920.0, 1080.0];

// Timeline in seconds, matched to the animated splash.
/// Planet fades in from black and rises.
const RISE_END: f32 = 1.0;
const LOGO_IN: (f32, f32) = (0.25, 1.3);
/// The intro is done once the logo is fully visible; the world loads after this.
pub const INTRO_END: f32 = 1.3;
/// Shortest hold of the full logo after the world has loaded.
const MIN_HOLD_AFTER_LOAD: f32 = 0.8;
const FADE_OUT: (f32, f32) = (3.55, 4.27);
/// Where the timeline waits while the world is still loading.
const HOLD_UNTIL_LOADED: f32 = FADE_OUT.0 - MIN_HOLD_AFTER_LOAD;
/// Black lifts off the game.
const REVEAL_END: f32 = 4.65;
/// Pixels (on the 1080-high image) that the planet rises by.
const RISE_PX: f32 = 140.0;
/// The progress bar on the 1920x1080 image: centre x, centre y, width, height. It sits centred under the
/// logo, above the planet's glow, so it stays on screen when ultrawide screens crop the image.
const BAR: [f32; 4] = [942.0, 612.0, 320.0, 4.0];
/// The bar fades in once the logo is up.
const BAR_IN: (f32, f32) = (1.1, 1.6);
/// The line under the bar: its middle and its letters' size on the 1920x1080 image.
const LINE: [f32; 3] = [942.0, 642.0, 19.0];
/// The texture the line is written to, in pixels of the screen.
const LINE_TEX: [u32; 2] = [1536, 96];

const SHADER: &str = r#"
struct U {
    screen: vec2<f32>,
    image: vec2<f32>,
    logo_rect: vec4<f32>,
    // x: brightness, y: logo opacity, z: rise offset (image px), w: opacity of the whole splash
    p: vec4<f32>,
    // centre x, centre y, width, height of the progress bar (image px)
    bar: vec4<f32>,
    // x: progress 0..1, y: bar opacity, z: seconds (for the moving sheen)
    q: vec4<f32>,
    // left, top, width, height of the line of text (screen px)
    line: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var bg: texture_2d<f32>;
@group(0) @binding(2) var logo: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;
@group(0) @binding(4) var words: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(i & 2u) * 2.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    // cover the screen with the image, keeping its aspect ratio
    let s = max(u.screen.x / u.image.x, u.screen.y / u.image.y);
    let px = (pos.xy - u.screen * 0.5) / s + u.image * 0.5;
    var c = textureSampleLevel(bg, smp, (px - vec2<f32>(0.0, u.p.z)) / u.image, 0.0).rgb;
    let r = u.logo_rect;
    let luv = (px - r.xy) / (r.zw - r.xy);
    let l = textureSampleLevel(logo, smp, luv, 0.0);
    let inside = f32(all(luv >= vec2<f32>(0.0)) && all(luv <= vec2<f32>(1.0)));
    c = mix(c, l.rgb, l.a * inside * u.p.y);
    // progress bar: a faint rounded track, a green fill and a soft sheen that keeps moving, so a long
    // load never looks frozen
    if (u.q.y > 0.0) {
        let half = u.bar.zw * 0.5;
        let d = px - u.bar.xy;
        let rad = half.y;
        let e = abs(d) - (half - vec2<f32>(rad));
        let sd = length(max(e, vec2<f32>(0.0))) + min(max(e.x, e.y), 0.0) - rad;
        let aa = 0.8 / s;
        let track = 1.0 - smoothstep(-aa, aa, sd);
        let x = (d.x + half.x) / u.bar.z; // 0..1 along the bar
        let filled = 1.0 - smoothstep(u.q.x - 0.004, u.q.x + 0.004, x);
        let green = vec3<f32>(0.48, 0.87, 0.19); // #b8f07a in linear light
        let sheen_x = fract(u.q.z * 0.45) * 1.6 - 0.3;
        let sheen = exp(-pow((x - sheen_x) * 9.0, 2.0)) * 0.55;
        let fill = mix(green, vec3<f32>(1.0), sheen);
        let glow = exp(-max(sd, 0.0) * 0.35 * s) * filled * 0.25;
        // (the sheen crosses the empty part as well: at the start there is nothing else to see move)
        c = mix(c, vec3<f32>(1.0), track * (1.0 - filled) * (0.14 + 0.3 * sheen) * u.q.y);
        c = mix(c, fill, track * filled * u.q.y);
        c = c + green * glow * (1.0 - track) * u.q.y;
        let at = pos.xy - u.line.xy;
        if (all(at >= vec2<f32>(0.0)) && all(at < u.line.zw)) {
            c = mix(c, vec3<f32>(0.80, 0.86, 0.92), textureLoad(words, vec2<i32>(at), 0).r * 0.85 * u.q.y);
        }
    }
    return vec4<f32>(c * u.p.x, u.p.w);
}
"#;

fn smooth(a: f32, b: f32, t: f32) -> f32 {
    let x = ((t - a) / (b - a)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// The window icon (the green Autbot mark).
pub fn window_icon() -> Option<winit::window::Icon> {
    let img = image::load_from_memory(ICON).ok()?.into_rgba8();
    let (w, h) = img.dimensions();
    winit::window::Icon::from_rgba(img.into_raw(), w, h).ok()
}

pub struct Splash {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    uniforms: wgpu::Buffer,
    start: Instant,
    /// The world has finished loading (skipping is allowed from then on). Until then the logo holds.
    loaded: bool,
    /// How far loading has got, 0..1, shown by the bar.
    progress: f32,
    /// The line under the bar as it stands in its texture, and the size of its letters there.
    line: (String, f32),
    line_tex: wgpu::Texture,
}

impl Splash {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Splash {
        let texture = |label: &str, bytes: &[u8]| {
            let img = image::load_from_memory(bytes).expect("built-in branding image").into_rgba8();
            let (w, h) = img.dimensions();
            let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &img,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
                size,
            );
            tex.create_view(&Default::default())
        };
        let bg = texture("splash background", BACKGROUND);
        let logo = texture("splash logo", LOGO);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("splash"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("splash uniforms"),
            size: 96,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let line_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("splash line"),
            size: wgpu::Extent3d { width: LINE_TEX[0], height: LINE_TEX[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("splash"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                tex_entry(1),
                tex_entry(2),
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
                tex_entry(4),
            ],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("splash"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniforms.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&bg) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&logo) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&line_tex.create_view(&Default::default())) },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("splash"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("splash"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("splash"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Splash { pipeline, group, uniforms, start: Instant::now(), loaded: false, progress: 0.0, line: (String::new(), 0.0), line_tex }
    }

    /// Seconds into the splash timeline. Until the world has loaded the timeline stops while the logo
    /// is fully shown, so the splash never fades out onto a half-loaded world.
    pub fn time(&self) -> f32 {
        let t = self.start.elapsed().as_secs_f32();
        if self.loaded { t } else { t.min(HOLD_UNTIL_LOADED) }
    }

    /// How far loading has got (0..1), for the progress bar.
    pub fn set_progress(&mut self, p: f32) {
        self.progress = p.clamp(0.0, 1.0);
    }

    /// Write `text` under the bar, for a window of `w` by `h` pixels.
    pub fn say(&mut self, queue: &wgpu::Queue, text: &str, w: u32, h: u32) {
        use crate::uikit;
        let k = (w as f32 / IMAGE_SIZE[0]).max(h as f32 / IMAGE_SIZE[1]);
        let size = (LINE[2] * k).clamp(11.0, LINE_TEX[1] as f32 * 0.6).round();
        if self.line.0 == text && self.line.1 == size {
            return;
        }
        let [tw, th] = LINE_TEX;
        let mut px = vec![0u8; (tw * th) as usize];
        let text_fit = uikit::fit(text, uikit::Font::Sans, size, tw as f32 - 8.0);
        let x = (tw as f32 - uikit::width(&text_fit, uikit::Font::Sans, size)) * 0.5;
        uikit::raster(x, th as f32 * 0.5, &text_fit, uikit::Font::Sans, size, 0.0, 0.0, &mut |x, y, fill, _| {
            if (0..tw as i32).contains(&x) && (0..th as i32).contains(&y) {
                let p = &mut px[(y as u32 * tw + x as u32) as usize];
                *p = (*p).max((fill * 255.0) as u8);
            }
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &self.line_tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            &px,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(tw), rows_per_image: Some(th) },
            wgpu::Extent3d { width: tw, height: th, depth_or_array_layers: 1 },
        );
        self.line = (text.to_string(), size);
    }

    /// The world has loaded: hold the logo a little longer if loading ran past the hold, then fade out.
    pub fn world_loaded(&mut self) {
        self.progress = 1.0;
        if self.loaded {
            return;
        }
        self.loaded = true;
        if self.start.elapsed().as_secs_f32() > HOLD_UNTIL_LOADED {
            self.start = Instant::now() - std::time::Duration::from_secs_f32(HOLD_UNTIL_LOADED);
        }
    }

    /// A key or click skips to the fade-out, once the logo has been shown and the world is ready.
    pub fn skip(&mut self) {
        if self.loaded && self.time() >= INTRO_END && self.time() < FADE_OUT.0 {
            self.start = Instant::now() - std::time::Duration::from_secs_f32(FADE_OUT.0);
        }
    }

    pub fn finished(&self) -> bool {
        self.time() >= REVEAL_END
    }

    /// Draw the splash for the current time onto `view`. With `over_game` the splash is blended over
    /// what is already there (the game fading in); otherwise the view is cleared to black first.
    pub fn draw(&self, device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, w: u32, h: u32, over_game: bool) {
        let wall = self.start.elapsed().as_secs_f32();
        self.draw_at(self.time(), wall, self.progress, device, queue, view, w, h, over_game);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_at(&self, t: f32, wall: f32, progress: f32, device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, w: u32, h: u32, over_game: bool) {
        let brightness = smooth(0.0, 0.6, t) * (1.0 - smooth(FADE_OUT.0, FADE_OUT.1, t));
        let logo = smooth(LOGO_IN.0, LOGO_IN.1, t);
        let rise = RISE_PX * (1.0 - smooth(0.0, RISE_END, t));
        let opacity = 1.0 - smooth(FADE_OUT.1, REVEAL_END, t);
        let bar = smooth(BAR_IN.0, BAR_IN.1, t);
        // (as the shader lays the image over the screen; on whole pixels, one of the texture to one of the screen)
        let s = (w as f32 / IMAGE_SIZE[0]).max(h as f32 / IMAGE_SIZE[1]);
        let mid = [(LINE[0] - IMAGE_SIZE[0] * 0.5) * s + w as f32 * 0.5, (LINE[1] - IMAGE_SIZE[1] * 0.5) * s + h as f32 * 0.5];
        let [tw, th] = LINE_TEX.map(|v| v as f32);
        let data: [f32; 24] = [
            w as f32, h as f32, IMAGE_SIZE[0], IMAGE_SIZE[1],
            LOGO_RECT[0], LOGO_RECT[1], LOGO_RECT[2], LOGO_RECT[3],
            brightness, logo, rise, opacity,
            BAR[0], BAR[1], BAR[2], BAR[3],
            progress, bar, wall, 0.0,
            (mid[0] - tw * 0.5).round(), (mid[1] - th * 0.5).round(), tw, th,
        ];
        queue.write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&data));
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("splash") });
        {
            let load = if over_game { wgpu::LoadOp::Load } else { wgpu::LoadOp::Clear(wgpu::Color::BLACK) };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("splash"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([enc.finish()]);
    }
}

/// A step of loading: what the line under the bar says, and how far the bar goes meanwhile.
struct Step {
    name: String,
    /// where the bar stood when it began, and where it stands when it is done
    from: f32,
    to: f32,
    /// about how long it takes, for steps that cannot say how far they are
    secs: f32,
    since: Instant,
}

static STEP: Mutex<Option<Step>> = Mutex::new(None);

/// Loading begins a new step, which takes the bar to `to` (0..1) in about `secs` seconds: the bar creeps towards it, fast
/// at first, and never quite arrives before the next step begins.
pub fn step(name: &str, to: f32, secs: f32) {
    if let Ok(mut s) = STEP.lock() {
        let from = s.as_ref().map_or(0.0, |s| s.to);
        *s = Some(Step { name: name.to_string(), from, to: to.max(from), secs, since: Instant::now() });
    }
}

/// Loading has got to `at` (0..1) and does `name`, which takes it to `to` in about `secs` seconds (told again and again:
/// the same step goes on).
fn reached(name: String, at: f32, to: f32, secs: f32) {
    if let Ok(mut s) = STEP.lock() {
        let since = s.as_ref().filter(|s| s.name == name).map_or_else(Instant::now, |s| s.since);
        *s = Some(Step { name, from: at, to: to.max(at), secs, since });
    }
}

/// What the step that runs is called and where the bar stands.
fn now() -> (String, f32) {
    let Ok(s) = STEP.lock() else { return Default::default() };
    s.as_ref().map_or_else(Default::default, |s| (s.name.clone(), creep(s.from, s.to, s.since.elapsed().as_secs_f32() / s.secs.max(0.1))))
}

/// Where the bar stands after `t` of the time a step usually takes: 75% of the way at 1, and always a little further.
fn creep(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * (1.0 - 1.0 / (1.0 + 3.0 * t.max(0.0)))
}

/// Time from one picture of the curtain to the next.
const PACE: std::time::Duration = std::time::Duration::from_millis(33);

/// The splash while the world loads, drawn by a thread of its own. The main thread builds towns, reads scenes and makes
/// meshes for seconds at a time; a splash that it drew itself stood still meanwhile and looked like a game that hangs.
/// The surface belongs to this thread until [`Curtain::take`].
pub struct Curtain {
    stop: Arc<AtomicBool>,
    size: Arc<Mutex<(u32, u32)>>,
    thread: Option<std::thread::JoinHandle<Splash>>,
}

impl Curtain {
    pub fn new(surface: Arc<wgpu::Surface<'static>>, device: wgpu::Device, queue: wgpu::Queue, mut config: wgpu::SurfaceConfiguration) -> std::io::Result<Curtain> {
        let stop = Arc::new(AtomicBool::new(false));
        let size = Arc::new(Mutex::new((config.width, config.height)));
        let (end, wanted) = (stop.clone(), size.clone());
        let thread = std::thread::Builder::new().name("splash".into()).spawn(move || {
            crate::robust::step_forward();
            let mut splash = Splash::new(&device, &queue, config.format);
            let mut shown = 0.0f32;
            while !end.load(Ordering::Acquire) {
                let began = Instant::now();
                let want = wanted.lock().map_or((config.width, config.height), |s| *s);
                if want != (config.width, config.height) {
                    (config.width, config.height) = want;
                    surface.configure(&device, &config);
                }
                let (name, at) = now();
                shown = shown.max(at);
                splash.set_progress(shown);
                let line = if name.is_empty() { name } else { format!("{name}   {:.0}%", (shown * 100.0).floor()) };
                splash.say(&queue, &line, config.width, config.height);
                match surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => {
                        let view = f.texture.create_view(&Default::default());
                        splash.draw(&device, &queue, &view, config.width, config.height, false);
                        queue.present(f);
                    }
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => surface.configure(&device, &config),
                    _ => {}
                }
                // At an easy pace, and never for more than a third of the time: asking for the next picture waits for the
                // screen and holds locks of the graphics device meanwhile, and the loading world needs those too.
                std::thread::sleep(PACE.saturating_sub(began.elapsed()).max(began.elapsed() * 2));
            }
            splash
        })?;
        Ok(Curtain { stop, size, thread: Some(thread) })
    }

    /// The window has a new size.
    pub fn resize(&self, w: u32, h: u32) {
        if let Ok(mut s) = self.size.lock() {
            *s = (w, h);
        }
    }

    /// Stop drawing and hand the splash over. The surface is free again (and has the size last asked for, or the one
    /// before). None if the thread ended on its own.
    pub fn take(mut self) -> Option<Splash> {
        self.stop.store(true, Ordering::Release);
        self.thread.take().and_then(|t| t.join().ok())
    }
}

impl Drop for Curtain {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// What is still loading, read from the engine each frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct LoadStatus {
    /// Start-scene `build` calls (towns, roads, buildings) not run yet.
    pub builds_left: usize,
    /// Vegetation tiles that are loaded, and those near the player still being made.
    pub tiles_resident: usize,
    pub tiles_pending: usize,
    /// Shaders still being compiled (after an update or on a new driver): nothing can be drawn before.
    pub pipelines_left: usize,
}

/// Decides when the world under the splash is really ready, and how far along it is.
///
/// Ready means: every start-scene build has run, no vegetation tile near the player is still pending, and then
/// [`SETTLE_FRAMES`] frames in a row have come out steady (none much slower than the typical frame,
/// so no hitches from uploads or building). Steady is judged against the machine's own frame time, so a
/// slow PC is not held forever. After [`MAX_LOAD_SECS`] the world is shown whatever its state, once
/// its towns stand and its shaders are there.
pub struct LoadProgress {
    total_builds: usize,
    /// The most shaders that were seen waiting.
    total_pipelines: usize,
    /// Frame times since streaming finished (cleared by a hitch or by new work).
    steady: Vec<f32>,
    elapsed: f32,
    frames: u32,
    shown: f32,
    done: bool,
    timed_out: bool,
}

/// Steady frames needed after everything has streamed in.
pub const SETTLE_FRAMES: usize = 30;
/// A frame counts as steady if it is under this, or under 1.6 times the typical frame.
const STEADY_MS: f32 = 50.0;
/// Show the world after this long, loaded or not.
pub const MAX_LOAD_SECS: f32 = 120.0;

impl LoadProgress {
    pub fn new(total_builds: usize) -> Self {
        LoadProgress { total_builds, total_pipelines: 0, steady: vec![], elapsed: 0.0, frames: 0, shown: 0.0, done: false, timed_out: false }
    }

    /// The progress to show, 0..1. It never goes backwards.
    pub fn shown(&self) -> f32 {
        self.shown
    }

    /// Tell the splash how far it is (`from`: where the bar stood when the engine was ready) and what is being done.
    pub fn tell(&self, s: LoadStatus, from: f32) {
        let name = if s.builds_left > 0 {
            format!("Building towns and roads, {} of {}", (self.total_builds.max(s.builds_left) - s.builds_left) + 1, self.total_builds.max(s.builds_left))
        } else if s.tiles_pending > 0 {
            "Planting woods and meadows".to_string()
        } else if s.pipelines_left > 0 {
            format!("Preparing shaders for this graphics card (only after an update), {} left", s.pipelines_left)
        } else {
            "Almost there".to_string()
        };
        // (a town takes seconds in one go, and so can the first picture of the world, whose last shaders the card's driver
        // makes only then: the bar creeps on meanwhile)
        let (next, secs) = if s.builds_left > 0 { (0.4 / self.total_builds.max(1) as f32, 10.0) } else { (0.3 * (1.0 - self.shown), 30.0) };
        let bar = |p: f32| from + (1.0 - from) * p;
        reached(name, bar(self.shown), bar(self.shown + next), secs);
    }

    /// Loading gave up waiting after [`MAX_LOAD_SECS`].
    pub fn timed_out(&self) -> bool {
        self.timed_out
    }

    pub fn elapsed(&self) -> f32 {
        self.elapsed
    }

    /// One frame: `dt` is the real time it took. Returns true once the world is ready.
    pub fn tick(&mut self, s: LoadStatus, dt: f32) -> bool {
        if self.done {
            return true;
        }
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        self.elapsed += dt;
        self.frames += 1;
        let streamed = s.builds_left == 0 && s.tiles_pending == 0 && s.pipelines_left == 0 && self.frames > 3;
        if streamed {
            self.steady.push(dt);
            if !self.is_steady() {
                // a hitch: start counting again from this frame
                self.steady.clear();
            }
        } else {
            self.steady.clear();
        }
        let builds = if self.total_builds == 0 { 1.0 } else { 1.0 - s.builds_left.min(self.total_builds) as f32 / self.total_builds as f32 };
        let all = s.tiles_resident + s.tiles_pending;
        let tiles = if all == 0 { if streamed { 1.0 } else { 0.0 } } else { s.tiles_resident as f32 / all as f32 };
        let settle = self.steady.len() as f32 / SETTLE_FRAMES as f32;
        let target = if self.total_builds > 0 { 0.4 * builds + 0.45 * tiles + 0.15 * settle } else { 0.8 * tiles + 0.2 * settle };
        // (shaders to compile, after an update, take far longer than the rest)
        self.total_pipelines = self.total_pipelines.max(s.pipelines_left);
        let target = if self.total_pipelines > 8 { target * (0.3 + 0.7 * (1.0 - s.pipelines_left as f32 / self.total_pipelines as f32)) } else { target };
        // ease towards the target, never back, and leave the last bit for the finish
        let next = self.shown + (target - self.shown) * (dt * 5.0).min(1.0);
        self.shown = self.shown.max(next).min(0.98);
        if self.steady.len() >= SETTLE_FRAMES {
            self.done = true;
        } else if self.elapsed >= MAX_LOAD_SECS && s.pipelines_left == 0 && s.builds_left == 0 {
            self.done = true;
            self.timed_out = true;
        }
        if self.done {
            self.shown = 1.0;
        }
        self.done
    }

    /// The newest frame is no slower than STEADY_MS, or than 1.6 times the median of the others.
    fn is_steady(&self) -> bool {
        let Some(&last) = self.steady.last() else { return true };
        if last * 1000.0 <= STEADY_MS {
            return true;
        }
        let mut others: Vec<f32> = self.steady[..self.steady.len() - 1].to_vec();
        if others.is_empty() {
            return true;
        }
        others.sort_by(f32::total_cmp);
        last <= others[others.len() / 2] * 1.6
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(builds_left: usize, resident: usize, pending: usize) -> LoadStatus {
        LoadStatus { builds_left, tiles_resident: resident, tiles_pending: pending, pipelines_left: 0 }
    }

    #[test]
    fn waits_for_builds_tiles_and_steady_frames() {
        let mut l = LoadProgress::new(3);
        let mut last = 0.0;
        // building towns, tiles streaming
        for i in 0..60 {
            assert!(!l.tick(status(3 - (i / 20).min(3), i * 10, 600 - i * 10), 0.016));
            assert!(l.shown() >= last);
            last = l.shown();
        }
        // everything is in, but the frames hitch
        for _ in 0..100 {
            assert!(!l.tick(status(0, 600, 0), 0.016));
            assert!(!l.tick(status(0, 600, 0), 0.4));
        }
        assert!(l.shown() < 1.0);
        // steady now
        let mut n = 0;
        while !l.tick(status(0, 600, 0), 0.016) {
            n += 1;
            assert!(l.shown() >= last);
            last = l.shown();
        }
        assert_eq!(n + 1, SETTLE_FRAMES);
        assert_eq!(l.shown(), 1.0);
        assert!(!l.timed_out());
    }

    #[test]
    fn new_work_starts_the_settle_again() {
        let mut l = LoadProgress::new(0);
        for _ in 0..SETTLE_FRAMES - 2 {
            l.tick(status(0, 100, 0), 0.016);
        }
        // a terrain edit invalidated the tiles
        assert!(!l.tick(status(0, 0, 80), 0.016));
        for _ in 0..SETTLE_FRAMES - 1 {
            assert!(!l.tick(status(0, 100, 0), 0.016));
        }
        assert!(l.tick(status(0, 100, 0), 0.016));
    }

    #[test]
    fn a_step_always_creeps_on_and_stays_below_its_end() {
        let mut last = 0.1;
        for i in 1..60 {
            let at = creep(0.1, 0.4, i as f32 * 0.1);
            assert!(at > last && at < 0.4, "{i}: {at}");
            last = at;
        }
        assert!(creep(0.1, 0.4, 1.0) > 0.3);
    }

    #[test]
    fn slow_but_steady_machines_finish() {
        let mut l = LoadProgress::new(0);
        let mut frames = 0;
        while !l.tick(status(0, 50, 0), 0.12) {
            frames += 1;
            assert!(frames < 100);
        }
        assert!(!l.timed_out());
    }

    #[test]
    fn waits_for_the_shaders_beyond_the_limit() {
        let mut l = LoadProgress::new(0);
        let compiling = LoadStatus { pipelines_left: 3, ..status(0, 100, 0) };
        for _ in 0..(MAX_LOAD_SECS as usize + 60) {
            assert!(!l.tick(compiling, 1.0));
        }
        assert!(l.shown() < 1.0);
        assert!(l.tick(status(0, 100, 0), 0.016));
    }

    #[test]
    fn gives_up_after_the_limit() {
        let mut l = LoadProgress::new(1);
        let mut t = 0.0;
        while !l.tick(status(0, 0, 10), 0.5) {
            t += 0.5;
        }
        assert!(t >= MAX_LOAD_SECS - 1.0 && l.timed_out() && l.shown() == 1.0);
    }

    #[test]
    fn branding_images_decode() {
        for bytes in [BACKGROUND, LOGO, ICON] {
            assert!(image::load_from_memory(bytes).is_ok());
        }
        assert!(window_icon().is_some());
    }

    /// Renders splash frames to `target/splash_frames/` when a GPU (or a software Vulkan driver) is present.
    #[test]
    fn render_frames() {
        let _gpu = crate::robust::gpu_test();
        let instance = crate::robust::gpu_instance();
        let Ok(gpu) = pollster::block_on(crate::renderer::init_gpu(None, instance)) else {
            eprintln!("no GPU: splash frames not rendered");
            return;
        };
        let (w, h) = (960u32, 540u32);
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut splash = Splash::new(&gpu.device, &gpu.queue, format);
        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("target/splash_frames");
        std::fs::create_dir_all(&out).unwrap();
        for (t, p) in [(0.0f32, 0.0f32), (0.3, 0.0), (0.6, 0.0), (1.0, 0.0), (2.0, 0.35), (2.7, 0.8), (3.8, 1.0), (4.2, 1.0), (4.5, 1.0)] {
            splash.say(&gpu.queue, &format!("Planting woods and meadows   {:.0}%", p * 100.0), w, h);
            splash.draw_at(t, t + 0.6, p, &gpu.device, &gpu.queue, &view, w, h, false);
            let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (w * h * 4) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
            let mut enc = gpu.device.create_command_encoder(&Default::default());
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) } },
                wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            );
            gpu.queue.submit([enc.finish()]);
            buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            let data = buf.slice(..).get_mapped_range().unwrap().to_vec();
            image::RgbaImage::from_raw(w, h, data).unwrap().save(out.join(format!("t{t:.1}.png"))).unwrap();
        }
    }
}
