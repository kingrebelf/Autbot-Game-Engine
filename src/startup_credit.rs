use std::time::{Duration, Instant};
use wgpu::util::DeviceExt;

const HOLD: Duration = Duration::from_millis(1500);
const CARD: &[u8] = include_bytes!("../assets/branding/autbot-splash-minimal.png");
const ICON: &[u8] = include_bytes!("../assets/branding/autbot-icon.png");

pub fn window_icon() -> Option<winit::window::Icon> {
    let pixels = image::load_from_memory_with_format(ICON, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (w, h) = pixels.dimensions();
    winit::window::Icon::from_rgba(pixels.into_raw(), w, h).ok()
}

pub struct StartupCredit {
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroup,
    aspect: f32,
    background: wgpu::Color,
    first_present: Option<Instant>,
}

fn viewport(w: u32, h: u32, aspect: f32) -> (f32, f32, f32, f32) {
    let (w, h) = (w as f32, h as f32);
    let width = w.min(h * aspect);
    let height = h.min(w / aspect);
    ((w - width) * 0.5, (h - height) * 0.5, width, height)
}

impl StartupCredit {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let pixels = image::load_from_memory_with_format(CARD, image::ImageFormat::Png)
            .expect("embedded Autbot startup credit must decode")
            .into_rgba8();
        let (width, height) = pixels.dimensions();
        // The artwork is sRGB; a non-sRGB swapchain expects the already encoded values.
        let (texture_format, srgb) = if format.is_srgb() {
            (wgpu::TextureFormat::Rgba8UnormSrgb, true)
        } else {
            (wgpu::TextureFormat::Rgba8Unorm, false)
        };
        let [r, g, b, _] = pixels.get_pixel(0, 0).0;
        let channel = |x: u8| {
            let x = f64::from(x) / 255.0;
            if !srgb {
                x
            } else if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        let background = wgpu::Color {
            r: channel(r),
            g: channel(g),
            b: channel(b),
            a: 1.0,
        };
        let tex = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Autbot startup credit texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: texture_format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            pixels.as_raw(),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Autbot startup credit shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/startup_credit.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Autbot startup credit"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let view = tex.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Autbot startup credit image"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Self {
            pipeline,
            bindings,
            aspect: width as f32 / height as f32,
            background,
            first_present: None,
        }
    }

    pub fn finished(&self, now: Instant) -> bool {
        self.first_present
            .is_some_and(|start| now.duration_since(start) >= HOLD)
    }

    pub fn presented(&mut self, now: Instant) {
        if self.first_present.is_none() {
            log::debug!("Presented the embedded Autbot startup credit");
            self.first_present = Some(now);
        }
    }

    pub fn draw(
        &self,
        d: &wgpu::Device,
        q: &wgpu::Queue,
        view: &wgpu::TextureView,
        w: u32,
        h: u32,
    ) {
        let mut enc = d.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Autbot startup credit pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.background),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let (x, y, width, height) = viewport(w, h, self.aspect);
            pass.set_viewport(x, y, width, height, 0.0, 1.0);
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
        q.submit(Some(enc.finish()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_art_and_icon_are_embedded_as_png() {
        let image = image::load_from_memory_with_format(CARD, image::ImageFormat::Png).unwrap();
        assert_eq!((image.width(), image.height()), (1920, 1080));
        assert!(window_icon().is_some());
    }

    #[test]
    fn keeps_the_credit_in_frame_without_stretching() {
        assert_eq!(viewport(1920, 1080, 16.0 / 9.0), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(
            viewport(2560, 1080, 16.0 / 9.0),
            (320.0, 0.0, 1920.0, 1080.0)
        );
        let (_, y, w, h) = viewport(320, 200, 16.0 / 9.0);
        assert_eq!((y, w, h), (10.0, 320.0, 180.0));
    }
}
