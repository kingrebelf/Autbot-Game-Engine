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
        super::run_job(e);
        let view = super::build_view(e, &self.gui.wants);
        let input = self.state.take_egui_input(window);
        let gui_state = &mut self.gui;
        let mut actions = vec![];
        let out = self.ctx.run_ui(input, |ui| actions = gui::draw(ui, gui_state, &view));
        self.state.handle_platform_output(window, out.platform_output);
        let looking = self.gui.looking;
        self.set_grab(window, looking);
        if actions.contains(&gui::Action::MissionEditor)
            && let Some(port) = e.studio.port
        {
            // (in the person's own browser)
            self.ctx.open_url(egui::OpenUrl::new_tab(format!("http://127.0.0.1:{port}/missions/editor")));
        }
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
