//! egui on the game window: winit events go in through `egui_winit`, the panels are drawn over the engine's
//! frame through `egui_wgpu`. One `Host` per window, made when the Studio first opens.

use super::gui::{self, GuiState};
use crate::engine::Engine;
use std::sync::Arc;
use winit::window::{CursorGrabMode, Window};

pub struct Host {
    ctx: egui::Context,
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    pub gui: GuiState,
    frame: Option<(Vec<egui::ClippedPrimitive>, egui::TexturesDelta, f32)>,
    grabbed: bool,
}

impl Host {
    pub fn new(window: &Arc<Window>, device: &wgpu::Device, format: wgpu::TextureFormat) -> Host {
        let ctx = egui::Context::default();
        let max_tex = device.limits().max_texture_dimension_2d as usize;
        let state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, window.as_ref(), Some(window.scale_factor() as f32), None, Some(max_tex));
        let renderer = egui_wgpu::Renderer::new(device, format, egui_wgpu::RendererOptions::default());
        Host { ctx, state, renderer, gui: GuiState::default(), frame: None, grabbed: false }
    }

    /// Hand a window event to egui. True when egui used it (typing in a field, clicking a panel).
    pub fn on_window_event(&mut self, window: &Window, ev: &winit::event::WindowEvent) -> bool {
        self.state.on_window_event(window, ev).consumed
    }

    /// Raw mouse movement (for mouse look while the right button is held and the cursor is locked).
    pub fn on_mouse_motion(&mut self, delta: (f64, f64)) {
        self.state.on_mouse_motion(delta);
    }

    /// A text field has the keyboard.
    pub fn typing(&self) -> bool {
        self.ctx.egui_wants_keyboard_input()
    }

    fn set_grab(&mut self, window: &Window, on: bool) {
        if on == self.grabbed {
            return;
        }
        self.grabbed = on;
        if on {
            let _ = window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
        }
        window.set_cursor_visible(!on);
    }

    /// Let go of the cursor (the Studio closed or play-in-editor started).
    pub fn release(&mut self, window: &Window) {
        self.set_grab(window, false);
        self.gui.looking = false;
    }

    /// Run the panels for one frame and carry out what was asked. Call before `Engine::update`.
    pub fn run(&mut self, e: &mut Engine, window: &Window) {
        let view = super::build_view(e);
        let input = self.state.take_egui_input(window);
        let gui_state = &mut self.gui;
        let mut actions = vec![];
        let out = self.ctx.run_ui(input, |ui| actions = gui::draw(ui, gui_state, &view));
        self.state.handle_platform_output(window, out.platform_output);
        let looking = self.gui.looking;
        self.set_grab(window, looking);
        super::apply(e, actions);
        // thumbnails for the asset browser, two a frame
        for path in std::mem::take(&mut self.gui.thumb_wanted).into_iter().take(2) {
            if self.gui.thumbs.contains_key(&path) {
                continue;
            }
            let img = super::call(e, "asset_thumbnail", serde_json::json!({"path": path, "size": 96}))
                .ok()
                .and_then(|r| r["path"].as_str().map(String::from))
                .and_then(|p| image::open(p).ok())
                .map(|i| i.into_rgba8());
            let img = img.unwrap_or_else(|| image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 48, 60, 255])));
            let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
            let tex = self.ctx.load_texture(format!("thumb:{path}"), ci, egui::TextureOptions::LINEAR);
            self.gui.thumbs.insert(path, tex);
        }
        let ppp = out.pixels_per_point;
        let prims = self.ctx.tessellate(out.shapes, ppp);
        self.frame = Some((prims, out.textures_delta, ppp));
    }

    /// Draw the panels over the frame the engine just rendered.
    pub fn paint(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::TextureView, w: u32, h: u32) {
        let Some((prims, delta, ppp)) = self.frame.take() else { return };
        paint_into(&mut self.renderer, device, queue, target, w, h, &prims, &delta, ppp);
    }
}

/// Upload egui's textures and buffers and draw its triangles over `target` (keeping what is there).
#[allow(clippy::too_many_arguments)]
pub fn paint_into(renderer: &mut egui_wgpu::Renderer, device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::TextureView, w: u32, h: u32, prims: &[egui::ClippedPrimitive], delta: &egui::TexturesDelta, ppp: f32) {
    for (id, deltas) in &delta.set {
        for d in deltas {
            renderer.update_texture(device, queue, *id, d);
        }
    }
    let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("studio") });
    let extra = renderer.update_buffers(device, queue, &mut enc, prims, &screen);
    {
        let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("studio"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: target, resolve_target: None, depth_slice: None, ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store } })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        renderer.render(&mut pass, prims, &screen);
    }
    queue.submit(extra.into_iter().chain(std::iter::once(enc.finish())));
    for id in &delta.free {
        renderer.free_texture(id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders the editor over a picture of the world with the real egui renderer and saves the README screenshot:
    /// VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json AUTBOT_STUDIO_PREVIEW=docs/images/studio.png \
    ///   cargo test --release --bin autbot preview_studio -- --ignored
    /// AUTBOT_STUDIO_BG picks the background (default docs/images/village.jpg).
    #[test]
    #[ignore]
    fn preview_studio() {
        let (w, h) = (1600u32, 900u32);
        let out_path = std::env::var("AUTBOT_STUDIO_PREVIEW").unwrap_or("target/studio-preview.png".into());
        let bg_path = std::env::var("AUTBOT_STUDIO_BG").unwrap_or("docs/images/village.jpg".into());
        let bg = image::open(&bg_path).map(|i| image::imageops::resize(&i.into_rgba8(), w, h, image::imageops::FilterType::Triangle)).unwrap_or_else(|_| image::RgbaImage::from_fn(w, h, |_, y| image::Rgba([70, 100 + (y / 20) as u8, 130, 255])));
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: wgpu::Limits::default(), experimental_features: wgpu::ExperimentalFeatures::disabled(), memory_hints: wgpu::MemoryHints::Performance, trace: wgpu::Trace::Off })).expect("device");
        let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = wgpu::util::DeviceExt::create_texture_with_data(
            &device,
            &queue,
            &wgpu::TextureDescriptor { label: None, size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 }, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: fmt, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] },
            wgpu::util::TextureDataOrder::LayerMajor,
            bg.as_raw(),
        );
        let view = target.create_view(&Default::default());
        let ctx = egui::Context::default();
        let mut st = GuiState::default();
        st.expanded.insert(1);
        let v = gui::sample_view();
        let mut renderer = egui_wgpu::Renderer::new(&device, fmt, egui_wgpu::RendererOptions::default());
        // a few passes so the layout settles (panel sizes, fonts)
        let mut all = egui::TexturesDelta::default();
        let mut last = None;
        for _ in 0..4 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w as f32, h as f32))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let _ = gui::draw(ui, &mut st, &v);
            });
            // every pass's texture uploads (the font atlas comes in the first)
            all.append(std::mem::take(&mut out.textures_delta));
            last = Some(out);
        }
        let out = last.unwrap();
        let prims = ctx.tessellate(out.shapes, out.pixels_per_point);
        paint_into(&mut renderer, &device, &queue, &view, w, h, &prims, &all, out.pixels_per_point);
        // read back
        let bpr = (w * 4).div_ceil(256) * 256;
        let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let data = buf.slice(..).get_mapped_range().expect("mapped");
        let mut img = image::RgbaImage::new(w, h);
        for y in 0..h {
            let row = &data[(y * bpr) as usize..(y * bpr + w * 4) as usize];
            img.as_mut()[(y * w * 4) as usize..((y + 1) * w * 4) as usize].copy_from_slice(row);
        }
        if let Some(p) = std::path::Path::new(&out_path).parent() {
            let _ = std::fs::create_dir_all(p);
        }
        img.save(&out_path).unwrap();
        println!("studio preview in {out_path}");
    }
}
