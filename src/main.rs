//! Autbot Engine entry point.
//!
//!   autbot                     play (window) + JSON-RPC on 127.0.0.1:7777
//!   autbot headless            no window; render on demand for agents
//!   autbot mcp [--headless]    MCP stdio server for Claude Code / Codex / any MCP client
//!   autbot shot --out a.png    render one screenshot and exit
//!   autbot bench               timed fly-through, prints frame times
//!   autbot call <method> [json]  call the running engine from a shell

mod api;
mod culling;
mod engine;
mod forest;
mod hiz;
mod mcp;
mod noise;
mod perf;
mod player;
mod renderer;
mod scene;
mod script;
mod settings;
mod shadows;
mod terrain;
mod treegen;

use engine::Engine;
use glam::Vec3;
use player::Mode;
use renderer::Renderer;
use settings::Settings;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

#[derive(Clone)]
struct Opts {
    port: u16,
    width: u32,
    height: u32,
    scene: Option<String>,
    preset: Option<String>,
    settings_file: Option<String>,
    out: String,
    headless_mcp: bool,
    fullscreen: bool,
    no_api: bool,
    cam: Option<[f32; 5]>,
    time: Option<f32>,
    hud: bool,
    frames: u32,
    sets: Vec<(String, String)>,
    path: String,
    speed: Option<f32>,
}

fn parse_opts(args: &[String]) -> Opts {
    let mut o = Opts {
        port: 7777,
        width: 1600,
        height: 900,
        scene: None,
        preset: None,
        settings_file: None,
        out: "shot.png".into(),
        headless_mcp: false,
        fullscreen: false,
        no_api: false,
        cam: None,
        time: None,
        hud: false,
        frames: 600,
        sets: vec![],
        path: "cruise".into(),
        speed: None,
    };
    let mut i = 0;
    let next = |i: &mut usize| -> String {
        *i += 1;
        args.get(*i).cloned().unwrap_or_default()
    };
    while i < args.len() {
        match args[i].as_str() {
            "--port" => o.port = next(&mut i).parse().unwrap_or(7777),
            "--size" => {
                let s = next(&mut i);
                if let Some((w, h)) = s.split_once('x') {
                    o.width = w.parse().unwrap_or(1600);
                    o.height = h.parse().unwrap_or(900);
                }
            }
            "--scene" => o.scene = Some(next(&mut i)),
            "--preset" => o.preset = Some(next(&mut i)),
            "--settings" => o.settings_file = Some(next(&mut i)),
            "--out" => o.out = next(&mut i),
            "--headless" => o.headless_mcp = true,
            "--fullscreen" => o.fullscreen = true,
            "--no-api" => o.no_api = true,
            "--hud" => o.hud = true,
            "--frames" => o.frames = next(&mut i).parse().unwrap_or(600),
            "--path" => o.path = next(&mut i),
            "--speed" => o.speed = next(&mut i).parse().ok(),
            "--time" => o.time = next(&mut i).parse().ok(),
            "--set" => {
                let kv = next(&mut i);
                if let Some((k, v)) = kv.split_once('=') {
                    o.sets.push((k.to_string(), v.to_string()));
                }
            }
            "--cam" => {
                // x,z,height_above_ground,yaw,pitch
                let v: Vec<f32> = next(&mut i).split(',').filter_map(|s| s.parse().ok()).collect();
                if v.len() == 5 {
                    o.cam = Some([v[0], v[1], v[2], v[3], v[4]]);
                }
            }
            _ => {}
        }
        i += 1;
    }
    o
}

fn load_settings(o: &Opts) -> Settings {
    let mut s = Settings::default();
    let path = o.settings_file.clone().unwrap_or_else(|| "autbot_settings.json".into());
    if let Ok(t) = std::fs::read_to_string(&path) {
        match serde_json::from_str(&t) {
            Ok(v) => s = v,
            Err(e) => log::warn!("{path}: {e}"),
        }
    }
    if let Some(p) = &o.preset {
        s.apply_preset(p);
    }
    for (k, v) in &o.sets {
        let val = serde_json::from_str(v).unwrap_or(serde_json::Value::String(v.clone()));
        if let Err(e) = s.set_field(k, val) {
            log::warn!("--set {k}: {e}");
        }
    }
    if let Some(t) = o.time {
        s.time_of_day = t;
    }
    s
}

fn make_engine(gpu: &renderer::GpuInit, format: wgpu::TextureFormat, w: u32, h: u32, settings: Settings, o: &Opts) -> Engine {
    let t0 = Instant::now();
    let (archs, forest) = engine::build_world(&settings);
    let r = Renderer::new(gpu, format, w, h, settings.msaa, settings.shadow_resolution, &archs, forest.total_slots);
    let mut e = Engine::new(r, settings, archs, forest);
    if let Some(path) = &o.scene {
        match e.exec(&format!("load {path}")) {
            Ok(m) => e.console.print(m),
            Err(err) => e.console.print(format!("scene load failed: {err}")),
        }
    }
    if let Some([x, z, hgt, yaw, pitch]) = o.cam {
        let g = e.ground(x, z);
        e.player.pos = Vec3::new(x, g + hgt, z);
        e.player.yaw = yaw.to_radians();
        e.player.pitch = pitch.to_radians();
        if hgt > 2.0 {
            e.player.mode = Mode::Fly;
        }
    }
    log::info!("engine ready in {:.2}s", t0.elapsed().as_secs_f32());
    e
}

// ----------------------------------------------------------------- headless

fn run_headless(o: Opts) -> anyhow::Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let gpu = pollster::block_on(renderer::init_gpu(None, instance))?;
    let mut e = make_engine(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb, o.width, o.height, load_settings(&o), &o);
    let rx = api::spawn_server(o.port)?;
    println!("Autbot Engine headless on {} - JSON-RPC at http://127.0.0.1:{}/rpc", e.renderer.adapter_name, o.port);
    let mut last = Instant::now();
    while !e.quit {
        if let Ok(req) = rx.recv_timeout(std::time::Duration::from_millis(16)) {
            e.handle_api(req);
            while let Ok(req) = rx.try_recv() {
                e.handle_api(req);
            }
        }
        let now = Instant::now();
        e.update((now - last).as_secs_f32());
        last = now;
    }
    Ok(())
}

fn run_shot(o: Opts) -> anyhow::Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let gpu = pollster::block_on(renderer::init_gpu(None, instance))?;
    let mut e = make_engine(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb, o.width, o.height, load_settings(&o), &o);
    e.update(0.016);
    let t = Instant::now();
    e.settle(120.0);
    println!("streamed {} tiles ({} instances) in {:.2}s", e.forest.resident_tiles(), e.forest.instance_count(), t.elapsed().as_secs_f32());
    for _ in 0..60 { e.update(0.05); }
    let t = Instant::now();
    let img = e.screenshot(o.width, o.height, o.hud);
    println!("rendered in {:.2}s on {}", t.elapsed().as_secs_f32(), e.renderer.adapter_name);
    img.save(&o.out)?;
    println!("saved {}", o.out);
    Ok(())
}

fn run_bench(o: Opts) -> anyhow::Result<()> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let gpu = pollster::block_on(renderer::init_gpu(None, instance))?;
    let mut e = make_engine(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb, o.width, o.height, load_settings(&o), &o);
    let tex = e.renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench"),
        size: wgpu::Extent3d { width: o.width, height: o.height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    e.player.mode = Mode::Fly;
    let start = e.player.pos;
    e.settle(120.0);
    // paths: "cruise" = 25 m/s low over the canopy (the reference number);
    // "fastfly" = 400 m/s at 150 m, a streaming stress test. --speed overrides.
    let fast = o.path == "fastfly";
    let speed = o.speed.unwrap_or(if fast { 400.0 } else { 25.0 });
    let height = if fast { 150.0 } else { 35.0 };
    // warm up pipelines and the timer read-back ring, then start clean
    for _ in 0..8 {
        e.update(1.0 / 60.0);
        e.render_to(&view, o.width, o.height);
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
    }
    e.renderer.perf.reset();
    let mut times = vec![];
    let (mut pending_max, mut pending_sum, mut uploads) = (0usize, 0usize, 0u64);
    for i in 0..o.frames {
        let t = i as f32 / 60.0;
        let x = start.x + t * speed;
        let z = start.z + (t * 0.2).sin() * 200.0;
        let g = e.ground(x, z);
        e.player.pos = Vec3::new(x, g + height, z);
        e.player.yaw = 1.2 + (t * 0.1).sin() * 0.6;
        e.player.pitch = -0.12;
        let f0 = Instant::now();
        e.update(1.0 / 60.0);
        e.render_to(&view, o.width, o.height);
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
        times.push(f0.elapsed().as_secs_f32() * 1000.0);
        let p = e.forest.pending_count();
        pending_max = pending_max.max(p);
        pending_sum += p;
        uploads += e.renderer.stats.tiles_uploaded as u64;
    }
    // --out saves the last frame exactly as it was rendered in motion (throttled shadows,
    // occlusion culling against the previous frame), unlike `shot`, which renders a clean still
    if o.out != "shot.png" {
        e.renderer.read_texture(&tex).save(&o.out)?;
        println!("saved {}", o.out);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let avg = times.iter().sum::<f32>() / times.len() as f32;
    let p99 = times[((times.len() as f32 * 0.99) as usize).clamp(1, times.len()) - 1];
    println!(
        "bench {} {}x{} on {}: avg {:.2} ms ({:.0} fps), median {:.2} ms, p99 {:.2} ms, worst {:.2} ms, instances resident {}",
        o.path,
        o.width,
        o.height,
        e.renderer.adapter_name,
        avg,
        1000.0 / avg,
        times[times.len() / 2],
        p99,
        times[times.len() - 1],
        e.forest.instance_count()
    );
    println!(
        "  settings: preset {} trees {:.0} m, ground {:.0} m, grass {:.0} m, shadows {} to {:.0} m, msaa {}",
        o.preset.as_deref().unwrap_or("-"),
        e.settings.tree_distance,
        e.settings.ground_distance,
        e.settings.grass_distance,
        e.settings.shadow_resolution,
        e.settings.shadow_distance,
        e.settings.msaa
    );
    println!("  streaming: {:.0} m/s, tiles uploaded {}, pending avg {:.1} max {}, resident tiles {}", speed, uploads, pending_sum as f32 / o.frames.max(1) as f32, pending_max, e.forest.resident_tiles());
    let st = &e.renderer.stats;
    println!(
        "  drawn (last frame): camera {} instances {:.2} M tris (tree LODs {:?}); cascades {:?} instances, {:?} k tris",
        st.veg_instances[0],
        st.veg_triangles[0] as f32 / 1e6,
        st.tree_lod_instances,
        &st.veg_instances[1..],
        st.veg_triangles[1..].iter().map(|t| t / 1000).collect::<Vec<_>>()
    );
    let (gpu, cpu) = e.renderer.perf.report();
    for (name, list) in [("gpu", gpu), ("cpu", cpu)] {
        let cells: Vec<String> = list.iter().map(|(k, a, m)| format!("{k} {a:.3} (max {m:.2})")).collect();
        println!("  {name} ms: {}", cells.join(" | "));
    }
    Ok(())
}

// ----------------------------------------------------------------- windowed

struct WinState {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    engine: Engine,
    last: Instant,
    captured: bool,
    keys: std::collections::HashSet<KeyCode>,
}

struct App {
    opts: Opts,
    state: Option<WinState>,
    api_rx: Option<crossbeam_channel::Receiver<api::ApiRequest>>,
}

impl WinState {
    fn set_capture(&mut self, on: bool) {
        self.captured = on;
        if on {
            let _ = self.window.set_cursor_grab(CursorGrabMode::Locked).or_else(|_| self.window.set_cursor_grab(CursorGrabMode::Confined));
        } else {
            let _ = self.window.set_cursor_grab(CursorGrabMode::None);
        }
        self.window.set_cursor_visible(!on);
    }

    fn update_input(&mut self) {
        let k = |c: KeyCode| self.keys.contains(&c);
        let mut i = player::Input::default();
        i.forward = (k(KeyCode::KeyW) as i32 - k(KeyCode::KeyS) as i32) as f32;
        i.right = (k(KeyCode::KeyD) as i32 - k(KeyCode::KeyA) as i32) as f32;
        i.up = (k(KeyCode::Space) as i32 - (k(KeyCode::ControlLeft) || k(KeyCode::KeyC)) as i32) as f32;
        i.run = k(KeyCode::ShiftLeft) || k(KeyCode::ShiftRight);
        i.jump = k(KeyCode::Space);
        self.engine.input = i;
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let mut attrs = Window::default_attributes().with_title("Autbot Engine").with_inner_size(winit::dpi::PhysicalSize::new(self.opts.width, self.opts.height));
        if self.opts.fullscreen {
            attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).expect("window"));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).expect("surface");
        let gpu = pollster::block_on(renderer::init_gpu(Some(&surface), instance)).expect("gpu");
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let settings = load_settings(&self.opts);
        let present_mode = if settings.vsync { wgpu::PresentMode::AutoVsync } else if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) { wgpu::PresentMode::Mailbox } else { wgpu::PresentMode::AutoNoVsync };
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);
        let engine = make_engine(&gpu, format, config.width, config.height, settings, &self.opts);
        if !self.opts.no_api {
            match api::spawn_server(self.opts.port) {
                Ok(rx) => {
                    self.api_rx = Some(rx);
                    log::info!("JSON-RPC listening on http://127.0.0.1:{}/rpc", self.opts.port);
                }
                Err(e) => log::warn!("API disabled: {e}"),
            }
        }
        let mut st = WinState { window, surface, config, engine, last: Instant::now(), captured: false, keys: Default::default() };
        st.engine.console.print(format!("Agent API: http://127.0.0.1:{}/rpc  (MCP: autbot mcp)", self.opts.port));
        st.set_capture(true);
        self.state = Some(st);
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: winit::event::DeviceId, event: DeviceEvent) {
        let Some(st) = self.state.as_mut() else { return };
        if let DeviceEvent::MouseMotion { delta } = event {
            if st.captured && !st.engine.console.open {
                let sens = 0.0022 * (st.engine.settings.fov / 70.0);
                st.engine.player.yaw += delta.0 as f32 * sens;
                st.engine.player.pitch = (st.engine.player.pitch - delta.1 as f32 * sens).clamp(-1.55, 1.55);
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(st) = self.state.as_mut() else { return };
        match event {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    st.config.width = size.width;
                    st.config.height = size.height;
                    st.surface.configure(&st.engine.renderer.device, &st.config);
                    st.engine.renderer.resize(size.width, size.height);
                }
            }
            WindowEvent::Focused(false) => {
                st.keys.clear();
                st.set_capture(false);
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                if !st.captured {
                    st.set_capture(true);
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                st.engine.player.fly_speed = (st.engine.player.fly_speed * 1.2f32.powf(d)).clamp(2.0, 2000.0);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                let pressed = event.state == ElementState::Pressed;
                if st.engine.console.open {
                    if !pressed {
                        return;
                    }
                    match code {
                        KeyCode::Backquote | KeyCode::Escape => st.engine.console.open = false,
                        KeyCode::Enter | KeyCode::NumpadEnter => {
                            let line = std::mem::take(&mut st.engine.console.input);
                            st.engine.console.print(format!("> {line}"));
                            if !line.trim().is_empty() {
                                st.engine.console.history.push(line.clone());
                            }
                            st.engine.console.history_pos = st.engine.console.history.len();
                            match st.engine.exec(&line) {
                                Ok(s) if !s.is_empty() => st.engine.console.print(s),
                                Err(e) => st.engine.console.print(format!("error: {e}")),
                                _ => {}
                            }
                        }
                        KeyCode::Backspace => {
                            st.engine.console.input.pop();
                        }
                        KeyCode::ArrowUp => {
                            let c = &mut st.engine.console;
                            if c.history_pos > 0 {
                                c.history_pos -= 1;
                                c.input = c.history[c.history_pos].clone();
                            }
                        }
                        KeyCode::ArrowDown => {
                            let c = &mut st.engine.console;
                            if c.history_pos + 1 < c.history.len() {
                                c.history_pos += 1;
                                c.input = c.history[c.history_pos].clone();
                            } else {
                                c.history_pos = c.history.len();
                                c.input.clear();
                            }
                        }
                        _ => {
                            if let Some(t) = &event.text {
                                for ch in t.chars() {
                                    if (' '..='~').contains(&ch) && ch != '`' {
                                        st.engine.console.input.push(ch);
                                    }
                                }
                            }
                        }
                    }
                    return;
                }
                if pressed {
                    st.keys.insert(code);
                } else {
                    st.keys.remove(&code);
                }
                if pressed && !event.repeat {
                    let e = &mut st.engine;
                    let r = match code {
                        KeyCode::Backquote | KeyCode::KeyT => {
                            e.console.open = true;
                            st.keys.clear();
                            None
                        }
                        KeyCode::KeyF => Some(e.exec("fly")),
                        KeyCode::KeyN => Some(e.exec("noclip")),
                        KeyCode::F1 => Some(e.exec("hud")),
                        KeyCode::F2 => Some(e.exec("screenshot")),
                        KeyCode::Escape => {
                            st.set_capture(false);
                            None
                        }
                        _ => None,
                    };
                    match r {
                        Some(Ok(s)) if !s.is_empty() => st.engine.console.print(s),
                        Some(Err(err)) => st.engine.console.print(format!("error: {err}")),
                        _ => {}
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                if let Some(rx) = &self.api_rx {
                    while let Ok(req) = rx.try_recv() {
                        st.engine.handle_api(req);
                    }
                }
                st.update_input();
                let now = Instant::now();
                let dt = (now - st.last).as_secs_f32();
                st.last = now;
                st.engine.update(dt);
                if st.engine.quit {
                    el.exit();
                    return;
                }
                let frame = match st.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
                    wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                        st.surface.configure(&st.engine.renderer.device, &st.config);
                        return;
                    }
                    _ => return,
                };
                let view = frame.texture.create_view(&Default::default());
                let (w, h) = (st.config.width, st.config.height);
                st.engine.render_to(&view, w, h);
                st.window.pre_present_notify();
                st.engine.renderer.queue.present(frame);
                st.window.set_title(&format!("Autbot Engine - {:.0} fps", st.engine.fps));
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _el: &ActiveEventLoop) {
        if let Some(st) = &self.state {
            st.window.request_redraw();
        }
    }
}

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")).init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    let o = parse_opts(&args);
    match sub {
        "headless" => run_headless(o),
        "shot" => run_shot(o),
        "bench" => run_bench(o),
        "mcp" => mcp::run(o.port, o.headless_mcp),
        "call" => {
            let method = args.get(1).cloned().unwrap_or_else(|| "describe".into());
            let params = args.get(2).and_then(|s| serde_json::from_str(s).ok()).unwrap_or(serde_json::json!({}));
            match api::call(o.port, &method, params) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v)?),
                Err(e) => {
                    eprintln!("error: {e}");
                    std::process::exit(1);
                }
            }
            Ok(())
        }
        "help" | "--help" | "-h" => {
            println!("{}", include_str!("../README.md").lines().take(60).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
        _ => {
            let el = EventLoop::new()?;
            el.set_control_flow(ControlFlow::Poll);
            let mut app = App { opts: o, state: None, api_rx: None };
            el.run_app(&mut app)?;
            Ok(())
        }
    }
}
