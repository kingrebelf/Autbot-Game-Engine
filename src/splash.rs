//! The "Made with Autbot" splash screen and window icon.
//!
//! Every windowed game built on Autbot Engine opens with this splash. The images are compiled into
//! the executable, so a game needs no files to show it. It is part of the engine's branding: the
//! licence asks that games keep it (see BRANDING.md). It plays like `assets/branding/autbot_splash_animated.mp4`:
//! the planet rises out of black, the logo fades in, holds, then everything fades to black and the
//! game fades in. The world loads while the logo is held, so the splash costs little or no extra time.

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
/// Black lifts off the game.
const REVEAL_END: f32 = 4.65;
/// Pixels (on the 1080-high image) that the planet rises by.
const RISE_PX: f32 = 140.0;

const SHADER: &str = r#"
struct U {
    screen: vec2<f32>,
    image: vec2<f32>,
    logo_rect: vec4<f32>,
    // x: brightness, y: logo opacity, z: rise offset (image px), w: opacity of the whole splash
    p: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var bg: texture_2d<f32>;
@group(0) @binding(2) var logo: texture_2d<f32>;
@group(0) @binding(3) var smp: sampler;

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
    /// The world has finished loading (skipping is allowed from then on).
    loaded: bool,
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
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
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
        Splash { pipeline, group, uniforms, start: Instant::now(), loaded: false }
    }

    /// Seconds into the splash timeline.
    pub fn time(&self) -> f32 {
        self.start.elapsed().as_secs_f32()
    }

    /// The world has loaded: hold the logo a little longer if loading ran past the hold, then fade out.
    pub fn world_loaded(&mut self) {
        self.loaded = true;
        let latest = FADE_OUT.0 - MIN_HOLD_AFTER_LOAD;
        if self.time() > latest {
            self.start = Instant::now() - std::time::Duration::from_secs_f32(latest);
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
        self.draw_at(self.time(), device, queue, view, w, h, over_game);
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_at(&self, t: f32, device: &wgpu::Device, queue: &wgpu::Queue, view: &wgpu::TextureView, w: u32, h: u32, over_game: bool) {
        let brightness = smooth(0.0, 0.6, t) * (1.0 - smooth(FADE_OUT.0, FADE_OUT.1, t));
        let logo = smooth(LOGO_IN.0, LOGO_IN.1, t);
        let rise = RISE_PX * (1.0 - smooth(0.0, RISE_END, t));
        let opacity = 1.0 - smooth(FADE_OUT.1, REVEAL_END, t);
        let data: [f32; 12] = [
            w as f32, h as f32, IMAGE_SIZE[0], IMAGE_SIZE[1],
            LOGO_RECT[0], LOGO_RECT[1], LOGO_RECT[2], LOGO_RECT[3],
            brightness, logo, rise, opacity,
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

#[cfg(test)]
mod tests {
    use super::*;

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
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let Ok(gpu) = pollster::block_on(crate::renderer::init_gpu(None, instance)) else {
            eprintln!("no GPU: splash frames not rendered");
            return;
        };
        let (w, h) = (960u32, 540u32);
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let splash = Splash::new(&gpu.device, &gpu.queue, format);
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
        for t in [0.0f32, 0.3, 0.6, 1.0, 2.0, 3.8, 4.2, 4.5] {
            splash.draw_at(t, &gpu.device, &gpu.queue, &view, w, h, false);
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
