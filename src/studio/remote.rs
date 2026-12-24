//! `studio_ui`: use the Studio's panels without a window or a mouse. The editor is drawn off screen, clicked by label
//! or position, typed into, and photographed over the world, by the same code that runs in the window. Agents use it
//! to see what a person sees and to check the editor itself; the pictures in the docs are made with it.

use super::gui::{self, Action, GuiState};
use crate::engine::Engine;
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use serde_json::{json, Value};

/// An egui with no window: its own panel state, and what it takes to draw it.
pub struct Offscreen {
    ctx: egui::Context,
    renderer: egui_wgpu::Renderer,
    pub gui: GuiState,
    time: f64,
    pointer: Pos2,
    size: (u32, u32),
    pending: egui::TexturesDelta,
    widgets: Vec<Widget>,
}

/// Something on screen with a name: its kind and its rectangle.
struct Widget {
    role: String,
    label: String,
    rect: egui::Rect,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

impl Offscreen {
    pub fn new(device: &wgpu::Device) -> Offscreen {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        Offscreen { ctx, renderer: egui_wgpu::Renderer::new(device, FORMAT, egui_wgpu::RendererOptions::default()), gui: GuiState::default(), time: 0.0, pointer: Pos2::new(-10.0, -10.0), size: (1600, 900), pending: Default::default(), widgets: vec![] }
    }

    /// One frame of the panels with these events. Returns what they asked for and the shapes to draw.
    pub fn frame(&mut self, view: &gui::View, events: Vec<Event>, modifiers: Modifiers) -> (Vec<Action>, egui::FullOutput) {
        self.time += 0.05;
        let mut all = vec![Event::ModifiersChanged(modifiers)];
        all.extend(events);
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(self.size.0 as f32, self.size.1 as f32))), time: Some(self.time), focused: true, events: all, ..Default::default() };
        let mut actions = vec![];
        let gui = &mut self.gui;
        let mut out = self.ctx.run_ui(input, |ui| actions = gui::draw(ui, gui, view));
        self.pending.append(std::mem::take(&mut out.textures_delta));
        if let Some(t) = out.platform_output.accesskit_update.take() {
            self.widgets = t
                .nodes
                .iter()
                .filter_map(|(_, n)| {
                    let b = n.bounds()?;
                    let label = n.label().or(n.value()).unwrap_or("").to_string();
                    (!label.is_empty()).then(|| Widget { role: format!("{:?}", n.role()), label, rect: egui::Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32)) })
                })
                .collect();
        }
        (actions, out)
    }

    /// Draw the last frame's shapes over a picture.
    pub fn picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, bg: &image::RgbaImage, out: egui::FullOutput) -> image::RgbaImage {
        let (w, h) = self.size;
        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let target = device.create_texture(&wgpu::TextureDescriptor { label: Some("studio picture"), size, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST, view_formats: &[] });
        queue.write_texture(target.as_image_copy(), bg.as_raw(), wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) }, size);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        let delta = std::mem::take(&mut self.pending);
        super::host::paint_into(&mut self.renderer, device, queue, &target.create_view(&Default::default()), w, h, &prims, &delta, out.pixels_per_point);
        read_back(device, queue, &target, w, h)
    }

    /// The widget to click for a label: an exact name first, then one that starts with it, then one that holds it.
    fn find(&self, label: &str, nth: usize) -> Option<Pos2> {
        let l = label.to_lowercase();
        let on_screen = |w: &&Widget| w.rect.width() > 1.0 && w.rect.min.x >= -1.0 && w.rect.max.y <= self.size.1 as f32 + 1.0;
        let tests: [&dyn Fn(&str) -> bool; 3] = [&|s| s == l, &|s| s.starts_with(&l), &|s| s.contains(&l)];
        // the last drawn is on top: a dialog before what it covers
        tests.iter().find_map(|t| {
            let hits: Vec<&Widget> = self.widgets.iter().filter(on_screen).filter(|w| t(&w.label.to_lowercase())).collect();
            hits.get(nth).map(|w| w.rect.center())
        })
    }
}

fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, target: &wgpu::Texture, w: u32, h: u32) -> image::RgbaImage {
    let bpr = (w * 4).div_ceil(256) * 256;
    let buf = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo { buffer: &buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) } },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([enc.finish()]);
    let mut img = image::RgbaImage::new(w, h);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    if device.poll(wgpu::PollType::wait_indefinitely()).is_ok()
        && let Ok(data) = buf.slice(..).get_mapped_range()
    {
        for (y, row) in img.as_mut().chunks_exact_mut((w * 4) as usize).enumerate() {
            let at = y * bpr as usize;
            row.copy_from_slice(&data[at..at + (w * 4) as usize]);
        }
    }
    img
}

/// "ctrl+shift+s" -> the key and its modifiers.
fn parse_key(s: &str) -> Result<(Key, Modifiers), String> {
    let mut m = Modifiers::default();
    let mut key = None;
    for part in s.split('+') {
        match part.trim().to_lowercase().as_str() {
            "ctrl" | "cmd" => {
                m.ctrl = true;
                m.command = true;
            }
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            p => {
                let mut c = p.chars();
                let name = c.next().map(|a| a.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
                key = Some(Key::from_name(&name).ok_or(format!("key: unknown key '{p}'"))?);
            }
        }
    }
    key.map(|k| (k, m)).ok_or("key: name a key, for example ctrl+k".into())
}

fn point(v: &Value) -> Option<Pos2> {
    Some(Pos2::new(v.get(0)?.as_f64()? as f32, v.get(1)?.as_f64()? as f32))
}

/// One frame against the engine: gather, draw, carry out.
fn step(e: &mut Engine, o: &mut Offscreen, events: Vec<Event>, m: Modifiers) -> egui::FullOutput {
    super::run_job(e);
    let view = super::build_view(e, &o.gui.wants);
    let (actions, out) = o.frame(&view, events, m);
    super::apply(e, actions);
    out
}

fn act(e: &mut Engine, o: &mut Offscreen, p: &Value) -> Result<(), String> {
    let button = |pos: Pos2, b: PointerButton, down: bool, m: Modifiers| Event::PointerButton { pos, button: b, pressed: down, modifiers: m };
    let (_, m) = match p["with"].as_str() {
        Some(w) => parse_key(&format!("{w}+a"))?,
        None => (Key::A, Modifiers::default()),
    };
    if let Some(c) = p.get("click").or(p.get("hover")) {
        let pos = match c.as_str() {
            Some(l) => o.find(l, p["nth"].as_u64().unwrap_or(0) as usize).ok_or(format!("nothing on screen is called '{l}' (widgets: true lists what is)"))?,
            None => point(c).ok_or("click: a label or [x, y]")?,
        };
        o.pointer = pos;
        step(e, o, vec![Event::PointerMoved(pos)], m);
        if p.get("click").is_some() {
            let b = if p["button"].as_str() == Some("right") { PointerButton::Secondary } else { PointerButton::Primary };
            for _ in 0..if p["double"].as_bool() == Some(true) { 2 } else { 1 } {
                step(e, o, vec![button(pos, b, true, m)], m);
                if let Some(to) = p.get("drag_to").and_then(point) {
                    for i in 1..=8 {
                        o.pointer = pos + (to - pos) * (i as f32 / 8.0);
                        step(e, o, vec![Event::PointerMoved(o.pointer)], m);
                    }
                }
                step(e, o, vec![button(o.pointer, b, false, m)], m);
            }
        }
    }
    if let Some(n) = p["wheel"].as_f64() {
        step(e, o, vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(0.0, n as f32), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Wheel, modifiers: m }], m);
    }
    if let Some(t) = p["text"].as_str() {
        step(e, o, vec![Event::Text(t.into())], m);
    }
    if let Some(k) = p["key"].as_str() {
        let (key, m) = parse_key(k)?;
        let ev = match (key, m.command) {
            (Key::C, true) => Event::Copy,
            (Key::V, true) => Event::Paste("x".into()),
            _ => Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: m },
        };
        step(e, o, vec![ev], m);
        step(e, o, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: m }], m);
    }
    Ok(())
}

pub fn run(e: &mut Engine, p: &Value) -> Result<Value, String> {
    // what is clicked here makes changes of its own, each with its own undo, as in the window (inside a batch the
    // batch is the one step)
    let depth = e.editor.depth;
    if depth == 1 {
        e.editor.depth = 0;
    }
    let r = run_steps(e, p);
    e.editor.depth = depth;
    r
}

fn run_steps(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if !e.studio.open {
        super::set_open(e, true);
    }
    if e.studio.play {
        return Err("the Studio is playing the scene: studio {play: false} first".into());
    }
    let mut o = e.studio.remote.take().unwrap_or_else(|| Box::new(Offscreen::new(&e.renderer.device)));
    if let Some(s) = p.get("size").and_then(point) {
        o.size = (s.x.clamp(320.0, 4096.0) as u32, s.y.clamp(240.0, 4096.0) as u32);
    }
    let still = Modifiers::default();
    step(e, &mut o, vec![], still);
    step(e, &mut o, vec![], still);
    let acted = act(e, &mut o, p);
    // let menus open, fades finish and anything that was put off run
    let mut out = step(e, &mut o, vec![], still);
    for i in 0..60 {
        if i >= 6 && e.studio.job.is_none() {
            break;
        }
        out = step(e, &mut o, vec![], still);
    }
    let mut r = json!({"toasts": e.studio.toasts.iter().map(|t| t.0.clone()).collect::<Vec<_>>()});
    if let Some(path) = p["picture"].as_str().filter(|_| acted.is_ok()) {
        let pb = crate::agent::check_path(path, Some(&["png", "jpg", "jpeg"]))?;
        let (w, h) = o.size;
        let bg = if p["world"].as_bool() == Some(false) { image::RgbaImage::from_pixel(w, h, image::Rgba([58, 74, 88, 255])) } else { e.screenshot(w, h, false) };
        let img = o.picture(&e.renderer.device, &e.renderer.queue, &bg, out);
        if let Some(d) = pb.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(d).map_err(|er| er.to_string())?;
        }
        crate::agent::save_image(&img, &pb).map_err(|er| format!("cannot save {path}: {er}"))?;
        r["picture"] = json!(path);
    }
    if p["widgets"].as_bool() == Some(true) {
        r["widgets"] = json!(o.widgets.iter().filter(|w| w.role != "TextRun").map(|w| json!({"label": w.label, "kind": w.role, "at": [w.rect.center().x.round(), w.rect.center().y.round()]})).collect::<Vec<_>>());
    }
    e.studio.remote = Some(o);
    acted?;
    r["selection"] = json!(e.studio.selection);
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Renders the editor over a picture of the world, in several states:
    /// VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json AUTBOT_STUDIO_PREVIEW=target/studio.png \
    ///   cargo test --release --bin autbot preview_studio -- --ignored
    /// AUTBOT_STUDIO_BG picks the background (default docs/images/village.jpg).
    #[test]
    #[ignore]
    fn preview_studio() {
        let (w, h) = (1600u32, 900u32);
        let out_path = std::env::var("AUTBOT_STUDIO_PREVIEW").unwrap_or("target/studio-preview.png".into());
        let bg_path = std::env::var("AUTBOT_STUDIO_BG").unwrap_or("docs/images/village.jpg".into());
        let bg = image::open(&bg_path).map(|i| image::imageops::resize(&i.into_rgba8(), w, h, image::imageops::FilterType::Triangle)).unwrap_or_else(|_| image::RgbaImage::from_pixel(w, h, image::Rgba([70, 110, 130, 255])));
        let _gpu = crate::robust::gpu_test();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::HighPerformance, compatible_surface: None, force_fallback_adapter: false, apply_limit_buckets: false })).expect("adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { label: None, required_features: wgpu::Features::empty(), required_limits: wgpu::Limits::default(), experimental_features: wgpu::ExperimentalFeatures::disabled(), memory_hints: wgpu::MemoryHints::Performance, trace: wgpu::Trace::Off })).expect("device");
        let v = gui::sample_view();
        for (suffix, setup) in gui::sample_states() {
            let mut o = Offscreen::new(&device);
            o.gui.expanded.insert(1);
            setup(&mut o.gui);
            // a few frames so that the layout settles and fades finish
            let mut last = None;
            for _ in 0..10 {
                last = Some(o.frame(&v, vec![], Modifiers::default()).1);
            }
            let img = o.picture(&device, &queue, &bg, last.unwrap());
            let out = if suffix.is_empty() { out_path.clone() } else { out_path.replace(".png", &format!("_{suffix}.png")) };
            if let Some(p) = std::path::Path::new(&out).parent() {
                let _ = std::fs::create_dir_all(p);
            }
            img.save(&out).unwrap();
            println!("studio preview in {out}");
        }
    }

    #[test]
    fn keys_parse() {
        let (k, m) = parse_key("ctrl+shift+s").unwrap();
        assert!(k == Key::S && m.command && m.shift && !m.alt);
        assert_eq!(parse_key("escape").unwrap().0, Key::Escape);
        assert!(parse_key("ctrl+nokey").is_err());
    }
}
