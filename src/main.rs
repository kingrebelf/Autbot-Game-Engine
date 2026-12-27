//! Autbot Engine entry point. Run `autbot --help` for the command line.

/// Every frame asks for megabytes and gives them back; the system's allocators hand such blocks to and from the kernel
/// each time, and have the threads wait for each other.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

mod memory;
mod raytrace;
mod charlife;
mod sky_clouds;
mod skyatmo;
mod waves;
mod pipecache;
mod pbr;
mod texcodec;
mod agent;
mod camera3p;
mod carry;
mod character;
mod charstudio;
mod cloth;
mod uikit;
mod arches;
mod caves;
mod city_life;
mod seastacks;
mod delta;
mod gully;
mod architect;
mod api;
mod culling;
mod engine;
mod ent_draw;
mod meshlets;
mod fauna;
mod forest;
mod hiz;
mod http;
mod mcp;
// the flat-world functions: kept to re-base old scenes onto the planet (and for their golden tests)
#[cfg_attr(not(test), allow(dead_code))]
mod noise;
mod perf;
mod physics;
mod player;
mod postfx;
mod precip;
mod hdr;
mod cloudshadow;
mod denoise;
mod dlss;
mod beasts;
mod biomes;
mod procgen;
mod follow;
mod movers;
mod stamp_grid;
mod steady;
mod shape;
mod render_ahead;
mod renderer;
mod scans;
mod scene;
mod sceneedit;
mod script;
mod settings;
mod shelter;
mod solids;
mod stones;
mod splash;
mod swell;
mod shadows;
mod terrain;
#[cfg(test)]
mod tests_noise;
mod tools;
mod townmesh;
mod treegen;
mod ui;
mod plantscan;
mod vegtex;
mod weather;
mod world;
mod groundtex;
mod litter;
mod impostor;
mod surftex;
mod vegtex_gpu;
mod universe;
mod nav;
mod roadnet;
mod traffic;
mod maps;
mod navmap_api;
mod population;
mod destruction;
mod breakables;
mod editor;
mod earth;
mod geology;
mod geomap;
mod planet_tools;
mod savegame;
mod input;
mod audio;
mod audio_dsp;
mod audio_engine_synth;
#[cfg(test)]
mod audio_figures;
mod audio_foley;
mod audio_fx;
mod audio_music;
mod audio_nature;
mod audio_prim;
mod audio_reverb;
mod audio_spatial;
mod package;
mod game_ui;
mod widgets;
mod bindui;
mod rumble;
mod gameplay;
mod gameplay_api;
mod rigid;
mod held;
mod robust;
mod buoyancy;
mod coupling;
mod worldphys;
mod treefall;
mod anim;
mod ragdoll;
mod interact;
mod skin;
mod animgraph;
mod ik;
mod retarget;
mod skeleton;
mod assets;
mod vehicle;
mod particles;
mod lights;
mod roomlight;
mod local_shadows;
mod prompts;
mod propmesh;
mod placement;
mod validate;
mod builds;
mod studio;
mod cinematic;

use engine::Engine;
use player::Mode;
use renderer::Renderer;
use settings::{Scope, Settings, UserConfig};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

pub const DEFAULT_PORT: u16 = 7777;
const SETTINGS_FILE: &str = "autbot_settings.json";

const CLI_HELP: &str = "\
Autbot Engine - an open-world engine you can play, and that AI agents can build in.

PLAY
  autbot                         open a window and play (same as: autbot play)
  autbot --scene scenes/vertical_slice.json --preset high --fullscreen
  Without a terminal: double-click \"Play Autbot.bat\" (Windows) or
  \"Play Autbot.command\" (macOS), or run ./play.sh (Linux and macOS).

  In the game: WASD + mouse to move and look, H for all controls, F1 for Autbot Studio
  (the visual editor), Esc for the menu (quality, resolution, time of day, quit), ` or T for the console.

COMMANDS
  play                 window + agent API (default when no command is given)
  studio               the same with Autbot Studio, the visual editor, open (or: --studio)
  headless             no window; agents render on demand through the API
  mcp [--headless]     MCP server on stdio for Claude Code, Codex and other MCP clients
                       (starts an engine if none is running; other flags are passed to it)
  call <tool> [json]   call a tool on the running engine, e.g. autbot call get_state
  tools [--markdown]   list every agent tool (JSON, or a Markdown reference)
  shot --out a.png     render one screenshot and exit
  bench                timed fly-through, prints frame times
  steady               how much the picture flickers and blurs in motion (--views)
  package --game <dir> --out <dir> [--exe <engine> --target windows|linux|macos]
                       make a game folder (with game.json) into a folder for players
  help | version

OPTIONS
  --scene <file.json>      scene to load
  --preset <name>          low | medium | high | ultra | extreme | auto (picked from your GPU)
  --size <W>x<H>           window or image size, e.g. 1920x1080 (default 1600x900)
  --fullscreen             borderless fullscreen at the desktop resolution
  --windowed               start in a window even if fullscreen was saved
  --port <n>               agent API port (default 7777). When playing, a busy port
                           falls back to the next free one; the game says which.
  --no-api                 do not start the agent API
  --set <key>=<value>      change a setting, e.g. --set fov=90 (repeatable)
  --time <hours>           time of day, 0-24
  --clock <seconds>        shot: the animation clock (wind, gusts, animals, falling leaves)
                           at this second, for frame sequences of things that move
  --settings <file.json>   settings file (default autbot_settings.json)
  --no-help                do not show the controls screen at startup
  --studio                 open Autbot Studio (the visual editor) when the window opens
  --no-audio               no sound (headless engines compute sound without playing it)
  --dir <folder>           work in this folder: scenes, saves, screenshots and other relative
                           paths are looked up there (for MCP clients that start elsewhere)
  --exit-with-parent       headless: stop when standard input closes, so an engine started by
                           a script or test does not outlive it
  --game <dir>             run the game in this folder (its game.json); a packaged game
                           runs by itself because game.json sits beside the executable
  shot:   --out <file.png> --cam x,z,height,yaw,pitch --hud
  bench:  --frames <n> --path cruise|fastfly|walk|dig --speed <m/s> --out <file.png> --dump <n> --live
          --views <x,z,height,yaw,pitch;...> (measure each place in turn: the camera goes ahead at
           --speed, 1.5 m/s if not given; @key=value after a view changes a setting for it)
          --at <lat,lon> (start the path there instead of at the spawn: a fixed view to compare
           builds with; the reference for scenes/showcase.json is --at 4.2,-35)
          (--live times frames as in play, the graphics card working beside the processor; without
          it each frame waits for the card, which adds the two up;
          --dump saves the last n frames as they were rendered in motion: <file>_000.png ...;
           --path walk with --cam holds that height, yaw and pitch while walking east)

FILES
  autbot_settings.json     your quality, display and window choices; written when you
                           change them in the menu or console
  screenshots/             F2 and the screenshot tool save here
  autbot_crash.log         written if the engine stops unexpectedly

AGENTS
  HTTP:  POST http://127.0.0.1:7777/rpc  {\"method\": \"describe\", \"params\": {}}
  MCP:   claude mcp add autbot -- <path to autbot or autbot.exe> mcp
  See AGENTS.md, and `autbot tools` for the full tool list.";

#[derive(Clone, Debug, PartialEq)]
pub struct Opts {
    pub command: String,
    /// Arguments after the command that are not flags (for `call`).
    pub positional: Vec<String>,
    pub port: u16,
    pub port_given: bool,
    pub size: Option<(u32, u32)>,
    pub scene: Option<String>,
    pub preset: Option<String>,
    pub settings_file: Option<String>,
    pub out: String,
    pub headless_mcp: bool,
    /// Work in this folder (scenes, screenshots, saves and other relative paths).
    pub dir: Option<String>,
    /// headless: stop when standard input closes, that is when the program that started it is gone.
    pub exit_with_parent: bool,
    pub fullscreen: bool,
    pub windowed: bool,
    pub no_api: bool,
    pub no_help: bool,
    pub no_audio: bool,
    /// A game folder (with game.json) to run or package.
    pub game: Option<String>,
    /// package: the engine executable and system to package for.
    pub exe: Option<String>,
    pub target: Option<String>,
    pub cam: Option<[f32; 5]>,
    /// bench: several places to measure in one run, each with settings of its own (key, value)
    pub views: Vec<([f32; 5], Vec<(String, String)>)>,
    /// bench: start the path at this latitude and longitude (degrees) instead of the spawn,
    /// so runs of scenes whose spawn moved still compare like for like
    pub at: Option<[f64; 2]>,
    pub time: Option<f32>,
    /// shot: the engine's animation clock (`Engine::time`), seconds
    pub clock: Option<f64>,
    pub hud: bool,
    pub markdown: bool,
    pub frames: u32,
    /// bench: also save this many of the last frames, as rendered in motion
    pub dump: u32,
    /// bench: as in play, the graphics card two frames behind and drawing beside the world's next step
    pub live: bool,
    pub sets: Vec<(String, String)>,
    /// Flags to hand to an engine started by `mcp`.
    pub passthrough: Vec<String>,
    /// Bench path: cruise, fastfly, walk, dig or descend (or `ahead`, for `views`).
    pub path: String,
    pub speed: Option<f32>,
}

pub const COMMANDS: &[&str] = &["play", "studio", "headless", "mcp", "call", "tools", "shot", "bench", "steady", "package", "help", "version"];
const FLAGS: &[&str] = &["--port", "--size", "--scene", "--preset", "--settings", "--out", "--headless", "--fullscreen", "--windowed", "--no-api", "--no-help", "--studio", "--no-audio", "--game", "--exe", "--target", "--hud", "--frames", "--dump", "--live", "--time", "--clock", "--set", "--cam", "--views", "--at", "--markdown", "--path", "--speed", "--dir", "--exit-with-parent", "--help", "--version"];

pub fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let bad = || format!("--size expects WIDTHxHEIGHT, for example 1920x1080 (got '{s}')");
    let (w, h) = s.split_once(['x', 'X']).ok_or_else(bad)?;
    let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| bad())?, h.trim().parse().map_err(|_| bad())?);
    if !(64..=16384).contains(&w) || !(64..=16384).contains(&h) {
        return Err(format!("--size {w}x{h} is out of range (64 to 16384 per side)"));
    }
    Ok((w, h))
}

fn value(args: &[String], i: &mut usize, name: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i).cloned().ok_or(format!("{name} needs a value"))
}

/// A camera on the command line: x,z,height above the ground,yaw,pitch.
fn five(raw: &str, name: &str) -> Result<[f32; 5], String> {
    let v: Vec<f32> = raw.split(',').filter_map(|s| s.trim().parse::<f32>().ok().filter(|x| x.is_finite())).collect();
    match v[..] {
        [x, z, h, yaw, pitch] if raw.split(',').count() == 5 => Ok([x, z, h, yaw, pitch]),
        _ => Err(format!("{name} expects five numbers: x,z,height_above_ground,yaw,pitch (got '{raw}')")),
    }
}

pub fn parse_opts(args: &[String]) -> Result<Opts, String> {
    let mut o = Opts {
        command: "play".into(),
        positional: vec![],
        port: DEFAULT_PORT,
        port_given: false,
        size: None,
        scene: None,
        preset: None,
        settings_file: None,
        out: "shot.png".into(),
        headless_mcp: false,
        dir: None,
        exit_with_parent: false,
        fullscreen: false,
        windowed: false,
        no_api: false,
        no_help: false,
        no_audio: false,
        game: None,
        exe: None,
        target: None,
        cam: None,
        at: None,
        time: None,
        clock: None,
        hud: false,
        markdown: false,
        frames: 600,
        dump: 0,
        live: false,
        sets: vec![],
        views: vec![],
        passthrough: vec![],
        path: "cruise".into(),
        speed: None,
    };
    let mut i = 0;
    if let Some(first) = args.first()
        && !first.starts_with('-') {
            if !COMMANDS.contains(&first.as_str()) {
                let hint = settings::suggest(first, COMMANDS.iter().copied()).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
                return Err(format!("unknown command '{first}'.{hint} Commands: {}", COMMANDS.join(", ")));
            }
            o.command = first.clone();
            i = 1;
        }
    while i < args.len() {
        let a = args[i].as_str();
        let start = i;
        let mut forward = true;
        match a {
            "--port" => {
                let v = value(args, &mut i, a)?;
                o.port = v.parse::<u16>().ok().filter(|p| *p >= 1).ok_or(format!("--port expects a number from 1 to 65535 (got '{v}')"))?;
                o.port_given = true;
                forward = false;
            }
            "--size" => o.size = Some(parse_size(&value(args, &mut i, a)?)?),
            "--scene" => o.scene = Some(value(args, &mut i, a)?),
            "--preset" => {
                let v = value(args, &mut i, a)?;
                if v != "auto" && !settings::PRESETS.contains(&v.as_str()) {
                    return Err(format!("--preset expects low, medium, high, ultra, extreme or auto (got '{v}')"));
                }
                o.preset = Some(v);
            }
            "--settings" => o.settings_file = Some(value(args, &mut i, a)?),
            "--out" => {
                o.out = value(args, &mut i, a)?;
                forward = false;
            }
            "--headless" => {
                o.headless_mcp = true;
                forward = false;
            }
            "--dir" => {
                // (an engine started by mcp inherits the folder)
                o.dir = Some(value(args, &mut i, a)?);
                forward = false;
            }
            "--exit-with-parent" => {
                o.exit_with_parent = true;
                forward = false;
            }
            "--fullscreen" => o.fullscreen = true,
            "--windowed" => o.windowed = true,
            "--no-api" => o.no_api = true,
            "--no-help" => o.no_help = true,
            "--studio" => {
                if o.command == "play" {
                    o.command = "studio".into();
                }
            }
            "--no-audio" => o.no_audio = true,
            "--game" => o.game = Some(value(args, &mut i, a)?),
            "--exe" => {
                o.exe = Some(value(args, &mut i, a)?);
                forward = false;
            }
            "--target" => {
                o.target = Some(value(args, &mut i, a)?);
                forward = false;
            }
            "--hud" => o.hud = true,
            "--markdown" => o.markdown = true,
            "--frames" => {
                let v = value(args, &mut i, a)?;
                o.frames = v.parse::<u32>().ok().filter(|n| (1..=1_000_000).contains(n)).ok_or(format!("--frames expects a whole number of 1 or more (got '{v}')"))?;
                forward = false;
            }
            "--live" => o.live = true,
            "--dump" => {
                let v = value(args, &mut i, a)?;
                o.dump = v.parse::<u32>().ok().filter(|n| (1..=600).contains(n)).ok_or(format!("--dump expects a number of frames from 1 to 600 (got '{v}')"))?;
                forward = false;
            }
            "--time" => {
                let v = value(args, &mut i, a)?;
                o.time = Some(v.parse::<f32>().ok().filter(|t| t.is_finite()).ok_or(format!("--time expects hours from 0 to 24 (got '{v}')"))?.rem_euclid(24.0));
            }
            "--clock" => {
                let v = value(args, &mut i, a)?;
                o.clock = Some(v.parse::<f64>().ok().filter(|t| t.is_finite() && *t >= 0.0).ok_or(format!("--clock expects seconds, 0 or more (got '{v}')"))?);
                forward = false;
            }
            "--set" => {
                let kv = value(args, &mut i, a)?;
                let (k, v) = kv.split_once('=').ok_or(format!("--set expects key=value, for example --set fov=90 (got '{kv}')"))?;
                o.sets.push((k.trim().to_string(), v.trim().to_string()));
            }
            "--cam" => {
                o.cam = Some(five(&value(args, &mut i, a)?, a)?);
                forward = false;
            }
            "--views" => {
                for one in value(args, &mut i, a)?.split(';').filter(|s| !s.trim().is_empty()) {
                    let mut parts = one.split('@');
                    let cam = five(parts.next().unwrap_or(""), a)?;
                    let sets = parts.map(|kv| kv.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())).ok_or(format!("--views: a view's settings are written @key=value (got '@{kv}')"))).collect::<Result<_, _>>()?;
                    o.views.push((cam, sets));
                }
                forward = false;
            }
            "--at" => {
                let raw = value(args, &mut i, a)?;
                let v: Vec<f64> = raw.split(',').filter_map(|s| s.trim().parse::<f64>().ok().filter(|x| x.is_finite())).collect();
                if v.len() != 2 || raw.split(',').count() != 2 || v[0].abs() > 90.0 || v[1].abs() > 180.0 {
                    return Err(format!("--at expects latitude,longitude in degrees, for example --at 0,0 (got '{raw}')"));
                }
                o.at = Some([v[0], v[1]]);
            }
            "--path" => o.path = value(args, &mut i, a)?,
            "--speed" => o.speed = value(args, &mut i, a)?.parse().ok(),
            "--help" | "-h" | "/?" => o.command = "help".into(),
            "--version" | "-V" => o.command = "version".into(),
            _ if a.starts_with("--") => {
                let hint = settings::suggest(a.trim_start_matches('-'), FLAGS.iter().map(|f| f.trim_start_matches('-'))).map(|s| format!(" Did you mean '--{s}'?")).unwrap_or_default();
                return Err(format!("unknown option '{a}'.{hint} Run 'autbot --help' for the list."));
            }
            _ => {
                o.positional.push(args[i].clone());
                forward = false;
            }
        }
        if forward {
            o.passthrough.extend(args[start..=i].iter().cloned());
        }
        i += 1;
    }
    if o.command != "call" && !o.positional.is_empty() {
        return Err(format!("unexpected argument '{}'. Run 'autbot --help' for usage.", o.positional[0]));
    }
    Ok(o)
}

// ----------------------------------------------------------------- settings

fn settings_path(o: &Opts) -> String {
    o.settings_file.clone().unwrap_or_else(|| SETTINGS_FILE.into())
}

/// Read a scene file. Returns the scene JSON.
fn read_scene(path: &str) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read scene '{path}': {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("scene '{path}' is not valid JSON: {e}"))?;
    if !v.is_object() {
        return Err(format!("scene '{path}' must be a JSON object"));
    }
    Ok(v)
}

/// Build the settings to start with. Later sources win:
/// defaults < settings file (old flat format: every key) < the scene's settings
/// < settings file (quality and display choices) < --preset < --set < --time.
/// So a scene decides the world (seed, time, fog), and the player's quality and
/// display choices and the command line are never overridden by it.
pub fn resolve_settings(o: &Opts, cfg: &UserConfig, scene: Option<&serde_json::Value>, auto_preset: &str) -> (Settings, Vec<String>) {
    let mut s = Settings::default();
    let mut notes = vec![];
    notes.extend(s.merge_lenient(&cfg.settings, None).into_iter().map(|n| format!("settings file: {n}")));
    if let Some(sc) = scene.and_then(|v| v.get("settings")) {
        let mut from_scene = Settings::default();
        notes.extend(from_scene.merge_lenient(sc, None).into_iter().map(|n| format!("scene settings: {n}")));
        s = from_scene;
        s.merge_lenient(&cfg.settings, Some(&[Scope::Quality, Scope::Display]));
    }
    if let Some(p) = &o.preset {
        s.apply_preset(if p == "auto" { auto_preset } else { p });
    }
    for (k, v) in &o.sets {
        if let Err(e) = s.set_checked(k, serde_json::Value::String(v.clone())) {
            notes.push(format!("--set {k}={v}: {e}"));
        }
    }
    if let Some(t) = o.time {
        s.time_of_day = t;
    }
    (s, notes)
}

/// Quality preset for a GPU, used by `--preset auto`.
fn auto_preset(info: &wgpu::AdapterInfo) -> &'static str {
    match info.device_type {
        wgpu::DeviceType::DiscreteGpu => "high",
        wgpu::DeviceType::IntegratedGpu => "medium",
        _ => "low",
    }
}

// ----------------------------------------------------------------- engine setup

static DEVICE_LOST: AtomicBool = AtomicBool::new(false);

fn gpu_help(err: &str) -> String {
    // What the graphics stack needs differs per operating system.
    let (needs, force) = if cfg!(target_os = "macos") {
        ("The engine draws with Metal: macOS 11 or newer on a Mac from 2016 on (Apple Silicon is best).", "")
    } else if cfg!(windows) {
        ("Update your graphics driver (NVIDIA, AMD or Intel). The engine needs DirectX 12 or Vulkan.", "\n- To force a backend, set the environment variable WGPU_BACKEND to dx12 or vulkan and start again.")
    } else {
        ("Install or update your Vulkan driver: NVIDIA's own driver, or Mesa (mesa-vulkan-drivers) for AMD and Intel.", "\n- Check that `vulkaninfo --summary` lists your graphics card.")
    };
    format!(
        "Could not start the graphics device: {err}\n\n\
         What to try:\n\
         - {needs}\n\
         - On a laptop, make sure the game runs on the dedicated GPU, not the power-saving one.\n\
         - Remote-desktop sessions and virtual machines often have no usable GPU.{force}"
    )
}

fn init_gpu(surface: Option<&wgpu::Surface<'_>>, instance: wgpu::Instance) -> Result<renderer::GpuInit, String> {
    robust::start_shared_pool();
    robust::step_forward();
    let gpu = pollster::block_on(renderer::init_gpu(surface, instance)).map_err(|e| gpu_help(&e.to_string()))?;
    gpu.device.set_device_lost_callback(|reason, msg| {
        // dropping the device at exit also lands here; only a real loss matters
        if !matches!(reason, wgpu::DeviceLostReason::Destroyed) {
            log::error!("GPU device lost ({reason:?}): {msg}");
            DEVICE_LOST.store(true, Ordering::SeqCst);
        }
    });
    Ok(gpu)
}

fn new_instance() -> wgpu::Instance {
    let desc = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    // (with the `dlss` feature, on Vulkan: an instance carrying the extensions DLSS needs)
    dlss::new_instance(&desc).unwrap_or_else(|| wgpu::Instance::new(desc))
}

struct Boot {
    settings: Settings,
    scene: Option<serde_json::Value>,
    cfg: UserConfig,
    notes: Vec<String>,
}

/// Read the settings file and the scene, and work out the starting settings.
/// `strict`: a scene that cannot be read is an error (shot, bench, headless);
/// otherwise it is reported in the console and the default world is used (play).
fn boot(o: &Opts, adapter: &wgpu::AdapterInfo, strict: bool) -> Result<Boot, String> {
    let (cfg, mut notes) = UserConfig::load(&settings_path(o));
    let scene = match &o.scene {
        Some(path) => match read_scene(path) {
            Ok(v) => Some(v),
            Err(e) if strict => return Err(e),
            Err(e) => {
                notes.push(format!("{e}. Showing the default world instead."));
                None
            }
        },
        None => None,
    };
    let (settings, more) = resolve_settings(o, &cfg, scene.as_ref(), auto_preset(adapter));
    notes.extend(more);
    Ok(Boot { settings, scene, cfg, notes })
}

/// Where the splash's bar stands when the engine is there and the world around the player begins to load.
const LOAD_FROM: f32 = 0.35;

/// The engine with the start scene in it, which it takes out of `b` (a saved city is hundreds of megabytes).
fn make_engine(gpu: &renderer::GpuInit, format: wgpu::TextureFormat, w: u32, h: u32, b: &mut Boot, o: &Opts, defer_builds: bool) -> Result<Engine, String> {
    let t0 = Instant::now();
    splash::step("Preparing plants and materials", 0.22, 4.0);
    let (archs, forest) = engine::build_world(&b.settings);
    let r = Renderer::new(gpu, format, w, h, b.settings.msaa, b.settings.shadow_resolution, &archs, forest.total_slots);
    // (a start scene sets the world itself: no need to build and stream the default world's biomes first)
    let mut e = Engine::new(r, b.settings.clone(), archs, forest, b.scene.is_some());
    // (the game window shows the world first and builds a start scene's towns over the first frames)
    e.defer_builds = defer_builds;
    package::apply(&mut e);
    if let (Some(mut scene), Some(path)) = (b.scene.take(), &o.scene) {
        splash::step("Setting up the world", LOAD_FROM, 5.0);
        // the settings were already resolved (scene + player choices + command line)
        if let Some(m) = scene.as_object_mut() {
            m.remove("settings");
        }
        match e.load_scene(&scene) {
            Ok(_) => {
                studio::files::mark(&mut e, Some(path), 0);
                e.console.print(format!("loaded {path}"));
            }
            Err(err) => return Err(format!("scene '{path}' could not be loaded: {err}")),
        }
    }
    // (a scene has started them itself, before its towns were built)
    e.start_ground_pipelines();
    // (later scenes, loaded by agents, build at once as before; the start scene's towns are already queued)
    e.defer_builds = false;
    for n in &b.notes {
        e.console.print(format!("note: {n}"));
    }
    if let Some([x, z, hgt, yaw, pitch]) = o.cam {
        e.place_camera(x, z, hgt, yaw, pitch.clamp(-89.0, 89.0));
    }
    log::info!("engine ready in {:.2}s", t0.elapsed().as_secs_f32());
    Ok(e)
}

/// Engine for the windowless commands (headless, shot, bench).
fn offscreen_engine(o: &Opts) -> Result<Engine, String> {
    let gpu = init_gpu(None, new_instance())?;
    let mut b = boot(o, &gpu.adapter.get_info(), true)?;
    let (w, h) = o.size.unwrap_or((1600, 900));
    make_engine(&gpu, wgpu::TextureFormat::Rgba8UnormSrgb, w, h, &mut b, o, false)
}

fn check_device() -> Result<(), String> {
    if DEVICE_LOST.load(Ordering::SeqCst) {
        return Err("The GPU device was lost (driver update, crash or the GPU was removed). Start the engine again.".into());
    }
    Ok(())
}

// ----------------------------------------------------------------- headless

fn run_headless(o: Opts) -> Result<(), String> {
    // take the port first: failing after loading the world wastes the caller's time
    if api::port_in_use(o.port) {
        return Err(port_busy(o.port));
    }
    let mut e = offscreen_engine(&o)?;
    if !o.no_audio {
        // no speakers here: the mix is computed so agents can meter and record it
        e.audio.start(false);
    }
    let rx = api::spawn_server(o.port).map_err(|_| port_busy(o.port))?;
    let orphaned = o.exit_with_parent.then(watch_stdin);
    println!("Autbot Engine headless on {} - JSON-RPC at http://127.0.0.1:{}/rpc", e.renderer.adapter_name, o.port);
    let mut last = Instant::now();
    while !e.quit && !orphaned.as_ref().is_some_and(|o| o.load(std::sync::atomic::Ordering::Relaxed)) {
        if let Ok(req) = rx.recv_timeout(std::time::Duration::from_millis(16)) {
            e.handle_api(req);
            while let Ok(req) = rx.try_recv() {
                e.handle_api(req);
            }
        }
        let now = Instant::now();
        e.update((now - last).as_secs_f32());
        last = now;
        // nothing is presented here, so flush queued buffer writes and free dropped GPU buffers ourselves:
        // without it, vehicle vertex writes and the entity buffers rebuilt as traffic cars come and go pile
        // up until the GPU runs out of memory
        e.renderer.flush_gpu();
        check_device()?;
    }
    Ok(())
}

/// True once standard input has closed. An engine that has not stopped a while after that is stopped here.
fn watch_stdin() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let g = gone.clone();
    let _ = std::thread::Builder::new().name("stdin".into()).spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        g.store(true, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_secs(20));
        std::process::exit(0);
    });
    gone
}

/// Where relative paths start: `--dir`, else the folder the engine was started in. MCP clients start it wherever
/// they like, often in the root or the system folder, where nothing can be saved: then it is the engine's own.
fn enter_folder(o: &Opts) -> Result<(), String> {
    if let Some(d) = &o.dir {
        return std::env::set_current_dir(d).map_err(|e| format!("--dir: cannot open the folder {d}: {e}"));
    }
    if o.command == "mcp"
        && let Ok(cwd) = std::env::current_dir()
        && (cwd.parent().is_none() || std::env::var_os("SystemRoot").is_some_and(|w| cwd.starts_with(w)))
        && let Some(home) = std::env::current_exe().ok().and_then(|x| x.ancestors().skip(1).take(4).find(|d| d.join("scenes").is_dir()).map(|d| d.to_path_buf()))
    {
        log::info!("working in {} (started in {}; choose with --dir)", home.display(), cwd.display());
        let _ = std::env::set_current_dir(home);
    }
    Ok(())
}

fn port_busy(port: u16) -> String {
    if api::health(port) {
        format!("An Autbot engine is already running on port {port}. Use it (autbot call get_state --port {port}), or start this one on another port with --port <n>.")
    } else {
        format!("Port {port} is in use by another program. Start with another port: --port <n>.")
    }
}

fn run_shot(o: Opts) -> Result<(), String> {
    agent::check_path(&o.out, Some(&["png", "jpg", "jpeg"])).map_err(|e| format!("--out: {e}"))?;
    let mut e = offscreen_engine(&o)?;
    let (w, h) = o.size.unwrap_or((1600, 900));
    // a shot is a still: the clock stands at --time (or the scene's time) so the same
    // command always gives the same sun, moon and shadows
    let scale = std::mem::replace(&mut e.settings.time_scale, 0.0);
    e.update(0.016);
    let t = Instant::now();
    e.settle(120.0);
    println!("streamed {} tiles ({} instances) in {:.2}s", e.forest.resident_tiles(), e.forest.instance_count(), t.elapsed().as_secs_f32());
    // let eye adaptation and scripts settle, without moving the sun
    for _ in 0..60 {
        e.update(0.05);
    }
    if let Some(c) = o.clock {
        // (one more short step so everything that is worked out on the CPU from the clock follows it)
        e.time = c - 0.001;
        e.update(0.001);
    }
    e.settings.time_scale = scale;
    let t = Instant::now();
    let img = e.screenshot(w, h, o.hud);
    println!("rendered in {:.2}s on {}", t.elapsed().as_secs_f32(), e.renderer.adapter_name);
    if e.renderer.stats.rt_available {
        println!("ray tracing: {:?}", e.renderer.stats.rt);
    }
    if crate::pbr::supported() {
        let (n, on_gpu, bytes, largest) = crate::pbr::lib().report();
        println!("textures: {n} registered, {on_gpu} on the GPU, {} MB, largest {largest} px", bytes >> 20);
        println!("texture streaming: {:?}", crate::pbr::lib().stream_stats());
    }
    if let Some(parent) = std::path::Path::new(&o.out).parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("cannot create folder {}: {e}", parent.display()))?;
    }
    crate::agent::save_image(&img, std::path::Path::new(&o.out)).map_err(|e| format!("cannot save {}: {e}", o.out))?;
    println!("saved {}", o.out);
    check_device()
}

fn run_bench(o: Opts) -> Result<(), String> {
    let mut e = offscreen_engine(&o)?;
    if o.views.is_empty() {
        return bench_path(&mut e, &o);
    }
    let before = e.settings.clone();
    for (i, (cam, sets)) in o.views.iter().enumerate() {
        let mut one = o.clone();
        (one.cam, one.path) = (Some(*cam), "ahead".into());
        if o.out != "shot.png" {
            one.out = format!("{}_{i}.png", o.out.trim_end_matches(".png"));
        }
        let old = std::mem::replace(&mut e.settings, before.clone());
        for (k, v) in sets {
            e.settings.set_checked(k, serde_json::Value::String(v.clone())).map_err(|er| format!("--views {k}={v}: {er}"))?;
        }
        e.apply_settings_change(&old);
        println!("view {i}: {cam:?} {}", sets.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" "));
        e.place_camera(cam[0], cam[1], cam[2], cam[3], cam[4].clamp(-89.0, 89.0));
        bench_path(&mut e, &one)?;
    }
    Ok(())
}

/// `autbot steady`: shimmer, blur and error of the picture in motion at each of the `--views` (steady.rs).
fn run_steady(o: Opts) -> Result<(), String> {
    let mut e = offscreen_engine(&o)?;
    let size = o.size.unwrap_or((1920, 1080));
    if o.views.is_empty() {
        return Err("steady needs --views \"x,z,height,yaw,pitch;...\"".into());
    }
    println!("on {}, {}x{}, render_scale {}, upscaler {}, msaa {}", e.renderer.adapter_name, size.0, size.1, e.settings.render_scale, e.settings.upscaler, e.settings.msaa);
    let before = e.settings.clone();
    for (i, (cam, sets)) in o.views.iter().enumerate() {
        let old = std::mem::replace(&mut e.settings, before.clone());
        for (k, v) in sets {
            e.settings.set_checked(k, serde_json::Value::String(v.clone())).map_err(|er| format!("--views {k}={v}: {er}"))?;
        }
        e.apply_settings_change(&old);
        let out = (o.out != "shot.png").then(|| format!("{}_{i}", o.out.trim_end_matches(".png")));
        for (mv, s) in steady::run(&mut e, *cam, size, out.as_deref())? {
            println!("steady view {i} {mv:<6} shimmer {:.2} (worst hundredth {:.1})  error {:.2}  sharpness {:.2}", s.shimmer, s.shimmer_p99, s.error, s.sharpness);
        }
        check_device()?;
    }
    Ok(())
}

/// Where several runs share a graphics card: `AUTBOT_BENCH_LOCK=<file>.lock` makes a benchmark wait for that file's lock
/// before it measures and hold it until it is done, so that a world can load while others still draw. It holds
/// `<file>.want` (shared) while it waits, for others to see. Nothing without the variable.
fn card_to_itself() -> Result<Option<std::fs::File>, String> {
    let Some(path) = std::env::var_os("AUTBOT_BENCH_LOCK").map(std::path::PathBuf::from) else { return Ok(None) };
    let open = |p: &std::path::Path| std::fs::OpenOptions::new().append(true).create(true).open(p).map_err(|e| format!("AUTBOT_BENCH_LOCK {}: {e}", p.display()));
    let (want, lock) = (open(&path.with_extension("want"))?, open(&path)?);
    want.lock_shared().and_then(|_| lock.lock()).map_err(|e| format!("AUTBOT_BENCH_LOCK {}: {e}", path.display()))?;
    Ok(Some(lock))
}

fn bench_path(e: &mut Engine, o: &Opts) -> Result<(), String> {
    let (w, h) = o.size.unwrap_or((1600, 900));
    let tex = e.renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bench"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    e.player.mode = Mode::Fly;
    if let Some([lat, lon]) = o.at {
        e.place_latlon(lat, lon, Some(35.0));
    }
    let start = e.player_local();
    e.settle(120.0);
    // paths: "cruise" = 25 m/s low over the canopy (the reference number);
    // "fastfly" = 400 m/s at 150 m, a streaming stress test. --speed overrides.
    // "walk" = eye height at walking pace, turning the head: the number that sees near detail.
    // "dig" = the walk with a small crater made ahead of the player every second and a half.
    // "ahead" = straight on from --cam at walking pace, height, yaw and pitch held (the --views).
    // "descend" = a slow fly-down from 3 km to 60 m over the canopy, looking down ahead (for LOD bands).
    let fast = o.path == "fastfly";
    let descend = o.path == "descend";
    let dig = o.path == "dig";
    let walk = o.path == "walk" || dig;
    let ahead = o.path == "ahead";
    let speed = o.speed.unwrap_or(if fast { 400.0 } else if walk || ahead { 1.5 } else { 25.0 });
    let height = if fast { 150.0 } else if walk { 1.7 } else { 35.0 };
    // warm up pipelines and the timer read-back ring, then start clean
    for _ in 0..8 {
        e.update(1.0 / 60.0);
        e.render_to(&view, w, h);
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
    }
    let _alone = card_to_itself()?;
    e.renderer.perf.reset();
    e.renderer.perf.keep_samples();
    let mut times = vec![];
    let (mut pending_max, mut pending_sum, mut uploads) = (0usize, 0usize, 0u64);
    let mut ground_baked = 0u64;
    let mut notes: Vec<String> = vec![];
    // (--live: what the graphics card was handed and may not have done yet)
    let behind: Arc<std::sync::Mutex<std::collections::VecDeque<wgpu::SubmissionIndex>>> = Default::default();
    let mut held: Vec<held::Held> = vec![];
    for i in 0..o.frames {
        let t = i as f32 / 60.0;
        let mut x = start.x as f32 + t * speed;
        let mut z = start.z as f32 + (t * 0.2).sin() * if walk { 12.0 } else { 200.0 };
        let mut yaw = (if walk { 1.2 + (t * 0.35).sin() * 1.8 } else { 1.2 + (t * 0.1).sin() * 0.6f32 }).to_degrees();
        let mut pitch = (if walk { 0.0 } else { -0.12f32 }).to_degrees();
        let mut height = height;
        // (ground agent) a walk started with --cam keeps that eye height, yaw and pitch: for strips
        // of frames in motion that look at one thing, such as the ground ahead
        if let (true, Some(c)) = (walk, o.cam) {
            (height, yaw, pitch) = (c[2], c[3], c[4]);
        }
        if let (true, Some(c)) = (ahead, o.cam) {
            (height, yaw, pitch) = (c[2], c[3], c[4]);
            let (sin, cos) = yaw.to_radians().sin_cos();
            (x, z) = (c[0] + t * speed * sin, c[1] - t * speed * cos);
        }
        if descend {
            let u = i as f32 / o.frames.max(2) as f32;
            height = 60.0 + 2940.0 * (1.0 - u).powf(2.5);
            yaw = 1.2f32.to_degrees();
            pitch = -28.0;
        }
        e.place_camera(x, z, height, yaw, pitch);
        e.perf.set_tag(i as u32);
        let meter = held::Meter::now();
        let f0 = Instant::now();
        if dig && i % 90 == 45 {
            e.add_stamp(serde_json::from_value(serde_json::json!({"x": x + 12.0, "z": z, "radius": 2.5, "height": -1.0, "kind": 1.0, "falloff": 1.5})).map_err(|e| e.to_string())?);
        }
        e.update(1.0 / 60.0);
        if o.live {
            let behind = behind.clone();
            e.render_window(view.clone(), w, h, Box::new(move |r| {
                let mut q = behind.lock().unwrap_or_else(|e| e.into_inner());
                q.push_back(r.queue.submit([]));
                if q.len() > 2 {
                    let _ = r.device.poll(wgpu::PollType::Wait { submission_index: q.pop_front(), timeout: None });
                }
            }));
            times.push(f0.elapsed().as_secs_f32() * 1000.0);
            held.push(meter.since());
            // (looking at the renderer's numbers would wait for it)
            notes.push(String::new());
            continue;
        }
        e.render_to(&view, w, h);
        held.push(meter.since());
        let _ = e.renderer.device.poll(wgpu::PollType::wait_indefinitely());
        times.push(f0.elapsed().as_secs_f32() * 1000.0);
        // (a fly-down keeps --dump frames spread evenly over the whole descent)
        let stride = if descend { (o.frames / o.dump.max(1)).max(1) } else { 1 };
        if descend && o.dump > 0 && i % stride == 0 && i / stride < o.dump {
            let name = format!("{}_{:03}.png", o.out.trim_end_matches(".png"), i / stride);
            e.renderer.read_texture(&tex).save(&name).map_err(|e| e.to_string())?;
        } else if !descend && o.dump > 0 && i + o.dump >= o.frames {
            let name = format!("{}_{:03}.png", o.out.trim_end_matches(".png"), i + o.dump - o.frames);
            e.renderer.read_texture(&tex).save(&name).map_err(|e| e.to_string())?;
        }
        let p = e.forest.pending_count();
        pending_max = pending_max.max(p);
        pending_sum += p;
        uploads += e.renderer.stats.tiles_uploaded as u64;
        ground_baked += e.renderer.stats.ground_baked as u64;
        let st = &e.renderer.stats;
        notes.push(format!("{} plant tiles, {} ground nodes made, {} entities live, {} town meshes in the making, nodes by pipeline {:?}", st.tiles_uploaded, st.ground_baked, e.scripts.ctx.borrow().entities.len(), e.town_meshes.waiting(), st.terrain_pipelines));
    }
    // --out saves the last frame exactly as it was rendered in motion (throttled shadows,
    // occlusion culling against the previous frame), unlike `shot`, which renders a clean still
    if o.out != "shot.png" {
        e.renderer.read_texture(&tex).save(&o.out).map_err(|e| e.to_string())?;
        println!("saved {}", o.out);
    }
    check_device()?;
    let mut slowest: Vec<usize> = (0..times.len()).collect();
    slowest.sort_by(|&a, &b| times[b].total_cmp(&times[a]));
    let slowest: Vec<(usize, f32)> = slowest.into_iter().take(8).map(|i| (i, times[i])).collect();
    times.sort_by(|a, b| a.total_cmp(b));
    let avg = times.iter().sum::<f32>() / times.len() as f32;
    let p99 = times[((times.len() as f32 * 0.99) as usize).clamp(1, times.len()) - 1];
    println!(
        "bench {}{} {}x{} on {}: avg {:.2} ms ({:.0} fps), median {:.2} ms, p99 {:.2} ms, worst {:.2} ms, instances resident {}",
        o.path,
        if o.live { " live" } else { "" },
        w,
        h,
        e.renderer.adapter_name,
        avg,
        1000.0 / avg,
        times[times.len() / 2],
        p99,
        times[times.len() - 1],
        e.forest.instance_count()
    );
    // (what an average hides: a card that waits for memory, a program that takes the cores)
    if !held.is_empty() && !o.live {
        let n = held.len() as f32;
        let (wall, ran) = held.iter().fold((0.0, 0.0), |(w, r), h| (w + h.wall_ms, r + h.ran_ms));
        println!(
            "  frame thread: {:.2} ms a frame, off its core {:.2} of them, then {:.2} ms waiting for the card; {} frames took more than 100 MB, {} were off the core for over 15 ms",
            wall / n,
            (wall - ran) / n,
            avg - wall / n,
            held.iter().filter(|h| h.memory_mb > 100.0).count(),
            held.iter().filter(|h| h.wall_ms - h.ran_ms > 15.0).count()
        );
    }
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
    let st = &e.renderer.stats;
    let top = st.terrain_levels.iter().rposition(|&c| c > 0).map_or(0, |i| i + 1);
    println!(
        "  streaming: {:.0} m/s, tiles uploaded {}, pending avg {:.1} max {}, resident tiles {}; terrain nodes {} by level {:?} (by pipeline {:?}, river layer off {}), in shadow cascades {:?}; ground cache baked {:.1} nodes a frame",
        speed,
        uploads,
        pending_sum as f32 / o.frames.max(1) as f32,
        pending_max,
        e.forest.resident_tiles(),
        st.terrain_nodes,
        &st.terrain_levels[..top],
        &st.terrain_pipelines[..7],
        st.terrain_pipelines[7],
        st.shadow_nodes,
        ground_baked as f32 / o.frames.max(1) as f32
    );
    println!(
        "  drawn (last frame): camera {} instances {:.2} M tris (tree LODs {:?}); cascades {:?} instances, {:?} k tris",
        st.veg_instances[0],
        st.veg_triangles[0] as f32 / 1e6,
        st.tree_lod_instances,
        &st.veg_instances[1..],
        st.veg_triangles[1..].iter().map(|t| t / 1000).collect::<Vec<_>>()
    );
    let en = &e.renderer.stats.entities;
    println!(
        "  entities (last frame): {} selected, {} drawn in {} draws ({:.2} M tris); cascades {:?} instances, {} draws, {:?} k tris",
        en.select.selected,
        en.drawn,
        en.draws,
        en.triangles as f32 / 1e6,
        en.drawn_shadow,
        en.draws_shadow,
        en.triangles_shadow.map(|t| t / 1000)
    );
    if e.renderer.stats.rt_available {
        println!("  ray tracing (last frame): {:?}; plants laid {:?} times, main TLAS built {:?} times (since start)", e.renderer.stats.rt, e.renderer.rt_counts().map(|c| c.0), e.renderer.rt_counts().map(|c| c.1));
    }
    let pct: Vec<String> = ["rt prepare", "rt instances", "rt build record", "render submit", "render encode"]
        .iter()
        .filter_map(|k| Some(format!("{k} p99 {:.3} median {:.3}", e.renderer.perf.cpu_percentile(k, 99.0)?, e.renderer.perf.cpu_percentile(k, 50.0)?)))
        .collect();
    if !pct.is_empty() {
        println!("  cpu ms percentiles: {}", pct.join(" | "));
    }
    let (gpu, cpu) = e.renderer.perf.report();
    for (name, list) in [("gpu", gpu), ("cpu", cpu)] {
        let cells: Vec<String> = list.iter().map(|(k, a, m)| format!("{k} {a:.3} (max {m:.2})")).collect();
        println!("  {name} ms: {}", cells.join(" | "));
    }
    // AUTBOT_BENCH_CSV=<file>: every timer of every frame, to look for patterns
    if let Ok(path) = std::env::var("AUTBOT_BENCH_CSV") {
        let table = e.renderer.perf.csv(o.frames as u32);
        let mut lines = table.lines();
        let mut out = format!("{},{}\n", lines.next().unwrap_or("frame"), held::Held::COLUMNS);
        for (line, h) in lines.zip(&held) {
            out += &format!("{line},{}\n", h.cells());
        }
        std::fs::write(&path, out).map_err(|e| format!("cannot write {path}: {e}"))?;
    }
    // where the stutter comes from: what the slowest frames spent more on than a usual one
    for (i, ms) in slowest {
        let parts: Vec<String> = e.renderer.perf.slow_parts(i as u32).iter().filter(|p| p.1 - p.2 > 1.0).take(6).map(|(k, a, m)| format!("{k} {a:.1} (usually {m:.1})")).collect();
        println!("  slow frame {i}: {ms:.1} ms: {} ({}; {})", parts.join(" | "), held[i].words(), notes[i]);
    }
    Ok(())
}

// ----------------------------------------------------------------- windowed

struct WinState {
    window: Arc<Window>,
    /// (shared with the splash's thread while `curtain` is up, which alone may touch it then)
    surface: Arc<wgpu::Surface<'static>>,
    config: wgpu::SurfaceConfiguration,
    caps: wgpu::SurfaceCapabilities,
    engine: Engine,
    last: Instant,
    captured: bool,
    focused: bool,
    /// Gamepads (None if the system's gamepad service could not start).
    gilrs: Option<gilrs::Gilrs>,
    /// Rumble: the motors, and the pad the player used last.
    motors: rumble::Motors,
    pad: Option<gilrs::GamepadId>,
    /// Stick directions pushed all the way in a menu (each counts once until it comes back).
    stick_held: Vec<String>,
    /// Keyboard movement last frame; the engine's input is only overwritten when the
    /// keyboard is in use, so `set_input` from an agent keeps working in a window.
    kbd_active: bool,
    cursor: (f32, f32),
    cfg: UserConfig,
    cfg_path: String,
    /// Window size to go back to when leaving fullscreen.
    windowed_size: (u32, u32),
    save_at: Option<Instant>,
    port: Option<u16>,
    /// The "Made with Autbot" splash, until it has finished.
    splash: Option<splash::Splash>,
    /// Until the world has fully loaded (towns built, vegetation streamed in, frames steady), the splash
    /// holds its logo and shows a progress bar.
    loading: Option<splash::LoadProgress>,
    /// The splash while the world loads: drawn by its own thread, until it is handed over to `splash`.
    curtain: Option<splash::Curtain>,
    /// What the world is drawn to behind the curtain, and when that was last done.
    behind: Option<(wgpu::Texture, Instant, Duration)>,
    /// Autbot Studio's egui layer, made when the editor first opens.
    studio: Option<studio::host::Host>,
    /// (open, playing in the editor) last frame, to grab or free the cursor when it changes.
    studio_was: (bool, bool),
    /// for the display's HDR state (hdr.rs)
    adapter: wgpu::Adapter,
    /// the SDR format the surface was first configured with (and the renderer's `out_format`)
    sdr_format: wgpu::TextureFormat,
    /// when to ask the display about HDR again
    hdr_poll: Instant,
}

struct App {
    opts: Opts,
    state: Option<WinState>,
    api_rx: Option<crossbeam_channel::Receiver<api::ApiRequest>>,
    fatal: Option<String>,
}

fn present_mode(vsync: bool, caps: &wgpu::SurfaceCapabilities) -> wgpu::PresentMode {
    if vsync {
        wgpu::PresentMode::AutoVsync
    } else if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else {
        wgpu::PresentMode::AutoNoVsync
    }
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

    /// Read the gamepads, work out the input actions and act on the ones just pressed.
    fn update_input(&mut self, el: &ActiveEventLoop) {
        self.poll_gamepads();
        let playing = !self.covered() && !self.engine.console.open && !self.engine.ui.captures_input() && !studio::active(&self.engine);
        if !playing {
            self.engine.input_raw.clear();
        }
        let (pressed, _) = self.engine.poll_actions();
        if playing {
            for a in pressed {
                match a.as_str() {
                    "console" => {
                        self.engine.console.open = true;
                        self.engine.input_raw.clear();
                    }
                    "help" => {
                        self.engine.ui.help_open = true;
                        self.engine.input_raw.clear();
                        self.set_capture(false);
                    }
                    "menu" => {
                        self.engine.ui.open_menu(&mut self.engine.agent);
                        self.engine.input_raw.clear();
                        self.set_capture(false);
                    }
                    "fullscreen" => {
                        let on = !self.engine.ui.fullscreen;
                        self.set_fullscreen(on);
                    }
                    // the axe: chop the tree in front, or cut a fallen one into logs
                    "primary" => self.player_command("swing"),
                    _ => {
                        if let Some(c) = input::builtin_command(&a) {
                            self.player_command(c);
                        }
                    }
                }
            }
        }
        if self.engine.quit {
            el.exit();
        }
        let i = self.engine.input_map.player_input();
        let active = i.forward != 0.0 || i.right != 0.0 || i.up != 0.0 || i.run || i.jump || i.crouch || i.sprint || i.walk || i.aim;
        // the engine's input is only overwritten while the player uses it, so set_input from an agent keeps working
        if active || self.kbd_active {
            self.engine.input = i;
        }
        self.kbd_active = active;
        if self.engine.input_map.dirty {
            self.engine.input_map.dirty = false;
            self.cfg.input = self.engine.input_map.cfg.clone();
            self.mark_dirty();
        }
    }

    /// Gamepad events: buttons and sticks become sources for the input map; in the menu
    /// and on the controls screen the pad navigates instead.
    fn poll_gamepads(&mut self) {
        let Some(g) = self.gilrs.as_mut() else { return };
        let mut events = vec![];
        while let Some(ev) = g.next_event() {
            let pad = g.gamepad(ev.id);
            if matches!(ev.event, gilrs::EventType::ButtonPressed(..)) || self.pad.is_none() {
                self.pad = Some(ev.id);
            }
            events.push((ev.event, prompts::pad_family(pad.vendor_id(), pad.name()), pad.name().to_string()));
        }
        let list_changed = events.iter().any(|(e, _, _)| matches!(e, gilrs::EventType::Connected | gilrs::EventType::Disconnected));
        if list_changed || (self.engine.input_map.gamepads.is_empty() && !events.is_empty()) || self.engine.input_map.pad_info.len() != self.engine.input_map.gamepads.len() {
            let pads: Vec<input::PadInfo> = g
                .gamepads()
                .filter(|(_, p)| p.is_connected())
                .map(|(_, p)| input::PadInfo {
                    name: p.name().to_string(),
                    family: prompts::pad_family(p.vendor_id(), p.name()).name().to_string(),
                    vendor_id: p.vendor_id(),
                    product_id: p.product_id(),
                    mapping: match p.mapping_source() {
                        gilrs::MappingSource::SdlMappings => "sdl",
                        gilrs::MappingSource::Driver => "driver",
                        gilrs::MappingSource::None => "none",
                    }
                    .to_string(),
                })
                .collect();
            for p in &pads {
                if !self.engine.input_map.gamepads.contains(&p.name) {
                    let note = if p.mapping == "none" { " - its buttons are unknown: put a gamecontrollerdb.txt with a line for it next to the engine (docs/INPUT.md)" } else { "" };
                    self.engine.console.print(format!("gamepad connected: {} ({}){note}", p.name, p.family));
                }
            }
            self.engine.input_map.gamepads = pads.iter().map(|p| p.name.clone()).collect();
            self.engine.input_map.pad_info = pads;
            self.engine.rumble.supported = g.gamepads().any(|(_, p)| p.is_connected() && p.is_ff_supported());
            self.motors.pads_changed();
        }
        let dz = self.engine.input_map.cfg.deadzone;
        for (ev, fam, pad_name) in events {
            use gilrs::EventType as E;
            if self.engine.input_map.pad_echo {
                let line = match ev {
                    E::ButtonPressed(b, _) => Some(format!("{}: {} pressed ({})", pad_name, pad_button(b).unwrap_or("?"), prompts::label(&format!("pad:{}", pad_button(b).unwrap_or("?")), fam))),
                    E::ButtonReleased(b, _) => Some(format!("{}: {} released", pad_name, pad_button(b).unwrap_or("?"))),
                    E::AxisChanged(a, v, _) if v.abs() > 0.5 => Some(format!("{pad_name}: axis {a:?} {v:+.2}")),
                    E::Connected => Some(format!("{pad_name}: connected")),
                    E::Disconnected => Some(format!("{pad_name}: disconnected")),
                    _ => None,
                };
                if let Some(l) = line {
                    self.engine.console.print(format!("padtest {l}"));
                }
            }
            match ev {
                E::ButtonPressed(b, _) => {
                    let Some(name) = pad_button(b) else { continue };
                    self.engine.input_map.note_device(fam);
                    if self.splash.is_some() {
                        if let Some(s) = self.splash.as_mut() {
                            s.skip();
                        }
                    } else if self.engine.ui.help_open {
                        self.close_overlays_and_play();
                    } else if self.engine.ui.menu_open {
                        self.menu_pad(name);
                    } else if !self.engine.console.open {
                        self.engine.input_raw.press(format!("pad:{name}"));
                    }
                }
                E::ButtonReleased(b, _) => {
                    if let Some(name) = pad_button(b) {
                        self.engine.input_raw.release(&format!("pad:{name}"));
                    }
                }
                // the triggers are analog: action_value gives how far they are pulled
                E::ButtonChanged(b @ (gilrs::Button::LeftTrigger2 | gilrs::Button::RightTrigger2), v, _) => {
                    let src = format!("pad:{}", pad_button(b).unwrap_or("lt"));
                    if self.engine.input_raw.held.contains_key(&src) && v.is_finite() {
                        self.engine.input_raw.held.insert(src, v.clamp(0.05, 1.0));
                    }
                }
                E::AxisChanged(a, v, _) => {
                    let name = match a {
                        gilrs::Axis::LeftStickX => "lx",
                        gilrs::Axis::LeftStickY => "ly",
                        gilrs::Axis::RightStickX => "rx",
                        gilrs::Axis::RightStickY => "ry",
                        _ => continue,
                    };
                    if v.abs() > 0.5 {
                        self.engine.input_map.note_device(fam);
                    }
                    if self.engine.ui.captures_input() || self.engine.console.open {
                        // in a menu a full push of a stick counts as one press
                        let src = format!("{name}{}", if v >= 0.0 { '+' } else { '-' });
                        if v.abs() < 0.4 {
                            self.stick_held.retain(|s| !s.starts_with(name));
                        } else if v.abs() > 0.7 && self.engine.ui.menu_open && !self.engine.ui.help_open && !self.stick_held.contains(&src) {
                            self.stick_held.retain(|s| !s.starts_with(name));
                            self.stick_held.push(src.clone());
                            self.menu_pad(&src);
                        }
                        continue;
                    }
                    self.engine.input_raw.axis(name, v, dz);
                }
                E::Disconnected => self.engine.input_raw.clear(),
                _ => {}
            }
        }
    }

    /// A pad control pressed while the pause menu is open.
    fn menu_pad(&mut self, name: &str) {
        let e = &mut self.engine;
        if e.ui.binds.is_some() {
            bindui::press(e, &format!("pad:{name}"));
            return;
        }
        match name {
            "up" | "ly+" => e.ui.move_sel(-1),
            "down" | "ly-" => e.ui.move_sel(1),
            "left" | "lx-" => ui::activate(e, -1),
            "right" | "lx+" => ui::activate(e, 1),
            "south" => ui::activate(e, 0),
            "east" | "start" => e.ui.close_menu(&mut e.agent),
            _ => {}
        }
        if !e.ui.captures_input() {
            self.set_capture(true);
        }
    }

    /// Send the rumble of this frame to the pad in the player's hands.
    fn drive_rumble(&mut self, dt: f32) {
        let (low, high) = self.engine.rumble.step(dt);
        let Some(g) = self.gilrs.as_mut() else { return };
        // nothing shakes while the game is in the background
        let on = self.focused as i32 as f32;
        self.motors.drive(g, self.pad, low * on, high * on);
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 {
            return; // minimised
        }
        let max = self.engine.renderer.device.limits().max_texture_dimension_2d;
        let (w, h) = (w.min(max), h.min(max));
        self.config.width = w;
        self.config.height = h;
        match &self.curtain {
            Some(c) => c.resize(w, h),
            None => self.surface.configure(&self.engine.renderer.device, &self.config),
        }
        self.engine.renderer.resize(w, h);
        self.engine.ui.window_size = (w, h);
        if self.window.fullscreen().is_none() && !self.window.is_maximized() {
            self.windowed_size = (w, h);
        }
    }

    fn set_fullscreen(&mut self, on: bool) {
        self.window.set_fullscreen(on.then_some(winit::window::Fullscreen::Borderless(None)));
        self.engine.ui.fullscreen = on;
        if !on {
            let _ = self.window.request_inner_size(winit::dpi::PhysicalSize::new(self.windowed_size.0, self.windowed_size.1));
        }
        self.mark_dirty();
    }

    fn mark_dirty(&mut self) {
        // a short delay so a held key (time of day, fov) writes the file once
        self.save_at = Some(Instant::now() + std::time::Duration::from_millis(800));
    }

    fn save_config(&mut self) {
        self.save_at = None;
        self.cfg.settings = self.engine.settings.user_subset();
        self.cfg.fullscreen = self.engine.ui.fullscreen;
        self.cfg.window_width = self.windowed_size.0;
        self.cfg.window_height = self.windowed_size.1;
        self.cfg.show_help_on_start = self.engine.ui.show_help_on_start;
        if let Err(e) = self.cfg.save(&self.cfg_path) {
            self.engine.console.print(format!("could not save settings: {e}"));
        }
    }

    /// Carry out what the menu asked for.
    fn run_ui_actions(&mut self) {
        for a in std::mem::take(&mut self.engine.ui.actions) {
            match a {
                ui::UiAction::SetFullscreen(on) => self.set_fullscreen(on),
                ui::UiAction::SetWindowSize(w, h) => {
                    self.windowed_size = (w, h);
                    let _ = self.window.request_inner_size(winit::dpi::PhysicalSize::new(w, h));
                    self.mark_dirty();
                }
                ui::UiAction::SaveSettings => self.mark_dirty(),
            }
        }
        if self.curtain.is_some() {
            return; // (the rest may set up the surface anew)
        }
        self.update_hdr();
        // vsync can change from the menu, the console or an agent
        let want = present_mode(self.engine.settings.vsync, &self.caps);
        if want != self.config.present_mode {
            self.config.present_mode = want;
            self.surface.configure(&self.engine.renderer.device, &self.config);
        }
        // overlays need the cursor; playing needs it captured
        let overlay = self.engine.ui.captures_input() || studio::active(&self.engine);
        if overlay && self.captured {
            self.set_capture(false);
        }
        if self.save_at.is_some_and(|t| Instant::now() >= t) {
            self.save_config();
        }
    }

    /// HDR output (hdr.rs): what the setting, the surface and the display allow, re-asked every two seconds (Windows
    /// HDR can be switched on and off while the game runs). The splash and Autbot Studio draw in SDR, so the window is
    /// SDR while they are up.
    fn update_hdr(&mut self) {
        let now = Instant::now();
        if now >= self.hdr_poll || !self.engine.renderer.hdr_status.window {
            self.hdr_poll = now + std::time::Duration::from_secs(2);
            let info = self.surface.display_hdr_info(&self.adapter);
            self.engine.renderer.hdr_status = hdr::HdrStatus::from_info(true, hdr::offered(&self.caps.format_capabilities), &info);
        }
        let s = &self.engine.settings;
        let st = &self.engine.renderer.hdr_status;
        let blocked = self.splash.is_some() || studio::active(&self.engine);
        let want = if blocked { None } else { hdr::choose(&s.hdr_output, st.offered, st.display_hdr) };
        let info = wgpu::DisplayHdrInfo { luminance: Some(wgpu::DisplayLuminance { max_nits: st.max_nits, sdr_white_nits: st.sdr_white_nits, ..Default::default() }), ..Default::default() };
        let (peak, paper) = hdr::levels(s.hdr_peak_nits, s.hdr_paper_white, &info);
        let have = self.engine.renderer.hdr.as_ref().map(|h| h.mode);
        if want != have {
            let (format, space) = match want {
                Some(m) => (m.format(), m.color_space()),
                None => (self.sdr_format, wgpu::SurfaceColorSpace::Auto),
            };
            self.config.format = format;
            self.config.color_space = space;
            self.surface.configure(&self.engine.renderer.device, &self.config);
            // (Autbot Studio's painter is made for one format: it is made again for the new one)
            self.studio = None;
            self.engine.console.print(match want {
                Some(m) => format!("HDR output on ({}, peak {peak:.0} nits, paper white {paper:.0} nits)", m.name()),
                None => "HDR output off".to_string(),
            });
        }
        self.engine.renderer.set_hdr(want, peak, paper);
    }

    /// Run a console command typed or triggered by the player; remember setting changes.
    fn player_command(&mut self, line: &str) {
        let before = self.engine.settings.user_subset();
        match crate::editor::player_command(&mut self.engine, line) {
            Ok(s) if !s.is_empty() => self.engine.console.print(s),
            Err(e) => self.engine.console.print(format!("error: {e}")),
            _ => {}
        }
        if self.engine.settings.user_subset() != before {
            self.mark_dirty();
        }
    }

    /// One simulation step without drawing (window minimised).
    fn tick_hidden(&mut self, rx: Option<&crossbeam_channel::Receiver<api::ApiRequest>>) {
        if let Some(rx) = rx {
            while let Ok(req) = rx.try_recv() {
                self.engine.handle_api(req);
            }
        }
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32();
        self.last = now;
        self.engine.update(dt);
        self.run_ui_actions();
    }

    /// Autbot Studio for this frame: follow it opening, closing and play-in-editor (the cursor), and run its panels.
    fn studio_frame(&mut self) {
        let now = (self.engine.studio.open, self.engine.studio.play);
        if now != self.studio_was {
            let active = now.0 && !now.1;
            if let Some(h) = self.studio.as_mut() {
                h.release(&self.window);
            }
            if active {
                self.engine.console.open = false;
                self.engine.ui.help_open = false;
                self.set_capture(false);
            } else if !self.covered() && !self.engine.ui.captures_input() {
                self.set_capture(true);
            }
            self.studio_was = now;
        }
        if !studio::active(&self.engine) || self.covered() {
            return;
        }
        if self.studio.is_none() {
            self.studio = Some(studio::host::Host::new(&self.window, &self.engine.renderer.device, self.config.format));
        }
        if let Some(h) = self.studio.as_mut() {
            h.run(&mut self.engine, &self.window);
        }
    }

    /// Is the splash, or part of it, over the world?
    fn covered(&self) -> bool {
        self.curtain.is_some() || self.splash.is_some()
    }

    /// While the world loads: bring in what is missing, draw the world unseen, and lift the curtain when it is ready.
    fn load_on(&mut self, dt: f32) {
        let Some(load) = self.loading.as_mut() else { return };
        let e = &mut self.engine;
        // nobody sees the world yet: stream it in faster than during play
        e.stream(1024);
        if e.pending_builds.is_empty() {
            population::dress_ahead(e);
        }
        let status = splash::LoadStatus {
            builds_left: e.pending_builds.len(),
            tiles_resident: e.forest.resident_tiles(),
            tiles_pending: e.forest.pending_near(e.player.eye(), forest::NEAR),
            pipelines_left: e.renderer.pipelines_left(),
        };
        let done = load.tick(status, dt);
        load.tell(status, LOAD_FROM);
        if !done {
            if status.builds_left == 0 {
                self.draw_unseen(status.tiles_pending == 0);
            }
            return;
        }
        let secs = load.elapsed();
        if load.timed_out() {
            log::warn!("world still loading after {secs:.0}s; showing it anyway ({status:?})");
            e.console.print(format!("note: the world was still loading after {secs:.0}s and is shown as it is"));
        } else {
            log::info!("world loaded and steady {secs:.1}s after the engine started ({} tiles far off still to come)", e.forest.pending_count());
        }
        e.renderer.wait();
        (self.loading, self.behind) = (None, None);
        self.splash = self.curtain.take().and_then(|c| c.take());
        if let Some(s) = self.splash.as_mut() {
            s.world_loaded();
        }
        robust::hurry(false);
        self.surface.configure(&self.engine.renderer.device, &self.config);
    }

    /// Draw the world where nobody sees it, so that its meshes, textures and shadows are there when the curtain lifts.
    /// `all`: every frame, to see whether frames come steadily; else now and then, for loading is what counts.
    fn draw_unseen(&mut self, all: bool) {
        const NOW_AND_THEN: Duration = Duration::from_millis(250);
        let e = &mut self.engine;
        // (three quarters of the time go to loading, however slowly this machine draws)
        if e.renderer.pipelines_left() > 0 || !all && self.behind.as_ref().is_some_and(|b| b.1.elapsed() < NOW_AND_THEN.max(b.2 * 3)) {
            std::thread::sleep(std::time::Duration::from_millis(2));
            return;
        }
        let (w, h) = (self.config.width, self.config.height);
        if self.behind.as_ref().is_none_or(|b| (b.0.width(), b.0.height()) != (w, h)) {
            let tex = e.renderer.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("behind the splash"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            self.behind = Some((tex, Instant::now(), Duration::ZERO));
        }
        let Some((tex, last, took)) = self.behind.as_mut() else { return };
        let t = Instant::now();
        e.render_window(tex.create_view(&Default::default()), w, h, Box::new(|r| {
            // No screen holds this picture back: wait for the card, or frames pile up. By asking now and then, for a wait
            // inside wgpu holds locks that the splash needs for its next picture: it stood still.
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let tell = done.clone();
            r.queue.on_submitted_work_done(move || tell.store(true, std::sync::atomic::Ordering::Release));
            let since = Instant::now();
            while !done.load(std::sync::atomic::Ordering::Acquire) && since.elapsed() < Duration::from_secs(20) {
                let _ = r.device.poll(wgpu::PollType::Poll);
                std::thread::sleep(Duration::from_millis(1));
            }
        }));
        e.renderer.wait();
        (*last, *took) = (Instant::now(), t.elapsed());
        log::debug!("a frame behind the splash: {:.0} ms", took.as_secs_f32() * 1000.0);
    }

    fn close_overlays_and_play(&mut self) {
        self.engine.ui.help_open = false;
        if !self.engine.ui.menu_open {
            self.set_capture(true);
        }
    }
}

impl App {
    fn create(&mut self, el: &ActiveEventLoop) -> Result<WinState, String> {
        let o = &self.opts;
        let cfg_path = settings_path(o);
        let (saved, _) = UserConfig::load(&cfg_path);
        let fullscreen = (o.fullscreen || saved.fullscreen) && !o.windowed;
        let monitor = el.primary_monitor().or_else(|| el.available_monitors().next());
        let mon_size = monitor.as_ref().map(|m| (m.size().width, m.size().height)).unwrap_or((0, 0));
        // window size: --size, else the saved size, else 1600x900; never larger than the screen
        let mut size = o.size.or((saved.window_width >= 320 && saved.window_height >= 200).then_some((saved.window_width, saved.window_height))).unwrap_or((1600, 900));
        if mon_size.0 > 0 && (size.0 > mon_size.0 || size.1 > mon_size.1) {
            size = (size.0.min(mon_size.0), size.1.min(mon_size.1));
        }
        let mut attrs = Window::default_attributes().with_title(package::window_title()).with_inner_size(winit::dpi::PhysicalSize::new(size.0, size.1)).with_min_inner_size(winit::dpi::PhysicalSize::new(320, 200)).with_window_icon(splash::window_icon());
        if fullscreen {
            attrs = attrs.with_fullscreen(Some(winit::window::Fullscreen::Borderless(None)));
        }
        let window = Arc::new(el.create_window(attrs).map_err(|e| format!("Could not open a window: {e}"))?);
        let instance = new_instance();
        robust::no_ghost_window();
        let surface = Arc::new(instance.create_surface(window.clone()).map_err(|e| gpu_help(&e.to_string()))?);
        let gpu = init_gpu(Some(&surface), instance)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if caps.formats.is_empty() || caps.alpha_modes.is_empty() {
            return Err(gpu_help("the GPU cannot draw to this window"));
        }
        let format = caps.formats.iter().copied().find(|f| f.is_srgb()).unwrap_or(caps.formats[0]);
        let win = window.inner_size();
        let mut config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: win.width.max(1),
            height: win.height.max(1),
            present_mode: present_mode(true, &caps),
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);
        // "Made with Autbot": the intro plays, then the logo stays while the world loads. From here on a thread of its
        // own draws it, first of all while the scene is read (seconds, for a big city)
        robust::hurry(true);
        splash::step("Starting", 0.02, 0.5);
        let curtain = splash::Curtain::new(surface.clone(), gpu.device.clone(), gpu.queue.clone(), config.clone()).map_err(|e| format!("Could not start the loading screen: {e}"))?;
        splash::step("Reading the world", 0.12, 3.0);
        let mut b = boot(o, &gpu.adapter.get_info(), false)?;
        config.present_mode = present_mode(b.settings.vsync, &caps);
        let mut engine = match make_engine(&gpu, format, config.width, config.height, &mut b, o, true) {
            Ok(e) => e,
            Err(scene_err) => {
                // a scene that parses but cannot be loaded: play the default world and say why
                let mut b2 = boot(&Opts { scene: None, ..o.clone() }, &gpu.adapter.get_info(), false)?;
                b2.notes.push(format!("{scene_err}. Showing the default world instead."));
                make_engine(&gpu, format, config.width, config.height, &mut b2, o, true)?
            }
        };
        let mut port = None;
        if !o.no_api {
            // when playing, a busy port must not stop the game: take the next free one
            match api::spawn_server_fallback(o.port, 20) {
                Ok((p, rx)) => {
                    self.api_rx = Some(rx);
                    port = Some(p);
                    if p != o.port {
                        engine.console.print(format!("Port {} is in use (another Autbot or program). Agent API is on port {p} instead.", o.port));
                        engine.console.print(format!("Agents: use --port {p}, for example: autbot call get_state --port {p}"));
                    }
                    engine.console.print(format!("Agent API: http://127.0.0.1:{p}/rpc  (MCP: autbot mcp --port {p})"));
                }
                Err(e) => engine.console.print(format!("Agent API is off: {e}")),
            }
        }
        // the splash now holds until the world is ready (see `frame`), rather than lifting onto a
        // world that is still building its towns and streaming in its forests
        let loading = splash::LoadProgress::new(engine.pending_builds.len());
        engine.ui.windowed = true;
        if !o.no_audio {
            engine.audio.start(true);
        }
        // a game window saves itself now and then (headless and agent runs do not)
        engine.saves.autosave_minutes = 5.0;
        engine.ui.fullscreen = fullscreen;
        engine.ui.window_size = (config.width, config.height);
        engine.ui.monitor_size = mon_size;
        engine.ui.show_help_on_start = b.cfg.show_help_on_start;
        engine.input_map = input::InputMap::new(b.cfg.input.clone());
        for n in engine.input_map.sanitize() {
            engine.console.print(format!("settings file: {n}"));
        }
        engine.ui.help_open = b.cfg.show_help_on_start && !o.no_help;
        let mut st = WinState {
            window,
            surface,
            config,
            caps,
            engine,
            last: Instant::now(),
            captured: false,
            focused: true,
            gilrs: start_gamepads(),
            motors: Default::default(),
            pad: None,
            stick_held: vec![],
            kbd_active: false,
            cursor: (0.0, 0.0),
            cfg: b.cfg,
            cfg_path,
            windowed_size: size,
            save_at: None,
            port,
            splash: None,
            loading: Some(loading),
            curtain: Some(curtain),
            behind: None,
            studio: None,
            studio_was: (false, false),
            adapter: gpu.adapter.clone(),
            sdr_format: format,
            hdr_poll: Instant::now(),
        };
        st.engine.studio.window = true;
        st.engine.studio.port = port;
        if o.command == "studio" {
            studio::set_open(&mut st.engine, true);
            st.engine.ui.help_open = false;
        }
        // the controls screen needs the cursor free; otherwise start playing right away
        let play = !st.engine.ui.help_open;
        st.set_capture(play);
        Ok(st)
    }

    fn key(&mut self, el: &ActiveEventLoop, code: KeyCode, pressed: bool, repeat: bool, text: Option<&str>) {
        let Some(st) = self.state.as_mut() else { return };
        if pressed {
            st.engine.input_map.note_device(prompts::Family::Keyboard);
        }
        // --- splash: a key skips to its fade-out once the logo has been shown
        if let Some(s) = st.splash.as_mut() {
            if pressed && !repeat {
                s.skip();
            }
            return;
        }
        // --- console
        if st.engine.console.open {
            if !pressed {
                return;
            }
            match code {
                KeyCode::Backquote | KeyCode::Escape => st.engine.console.open = false,
                KeyCode::Enter | KeyCode::NumpadEnter => {
                    let line = std::mem::take(&mut st.engine.console.input);
                    st.engine.console.print(format!("> {line}"));
                    if !line.trim().is_empty() && st.engine.console.history.last() != Some(&line) {
                        st.engine.console.history.push(line.clone());
                    }
                    st.engine.console.history_pos = st.engine.console.history.len();
                    st.player_command(&line);
                }
                KeyCode::Backspace => {
                    st.engine.console.input.pop();
                }
                KeyCode::ArrowUp => {
                    let c = &mut st.engine.console;
                    c.history_pos = c.history_pos.min(c.history.len());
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
                    if let Some(t) = text {
                        for ch in t.chars() {
                            if (' '..='~').contains(&ch) && ch != '`' && st.engine.console.input.len() < 500 {
                                st.engine.console.input.push(ch);
                            }
                        }
                    }
                }
            }
            return;
        }
        // --- controls screen: any key closes it
        if st.engine.ui.help_open {
            if pressed && !repeat {
                st.engine.input_raw.clear();
                st.close_overlays_and_play();
            }
            return;
        }
        // --- pause menu
        if st.engine.ui.menu_open {
            if !pressed {
                return;
            }
            if let Some(b) = &st.engine.ui.binds {
                // a held key moves through the list, but never binds itself
                if !repeat || (!b.listening() && matches!(code, KeyCode::ArrowUp | KeyCode::ArrowDown)) {
                    bindui::press(&mut st.engine, &format!("key:{}", format!("{code:?}").to_ascii_lowercase()));
                }
                return;
            }
            match code {
                KeyCode::Escape => {
                    if !repeat {
                        st.engine.ui.close_menu(&mut st.engine.agent);
                        st.set_capture(true);
                    }
                }
                KeyCode::ArrowUp | KeyCode::KeyW => st.engine.ui.move_sel(-1),
                KeyCode::ArrowDown | KeyCode::KeyS => st.engine.ui.move_sel(1),
                KeyCode::ArrowLeft | KeyCode::KeyA => ui::activate(&mut st.engine, -1),
                KeyCode::ArrowRight | KeyCode::KeyD => ui::activate(&mut st.engine, 1),
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space => {
                    if !repeat {
                        ui::activate(&mut st.engine, 0);
                        if !st.engine.ui.captures_input() {
                            st.set_capture(true);
                        }
                    }
                }
                KeyCode::F11 if !repeat => {
                    let on = !st.engine.ui.fullscreen;
                    st.set_fullscreen(on);
                }
                _ => {}
            }
            if st.engine.quit {
                el.exit();
            }
            return;
        }
        // --- Autbot Studio: F1 opens it; while playing in the editor, Esc or F1 goes back to the editor
        if st.engine.studio.play && matches!(code, KeyCode::Escape | KeyCode::F1) {
            if pressed && !repeat {
                st.engine.input_raw.clear();
                studio::set_play(&mut st.engine, false);
            }
            return;
        }
        if code == KeyCode::F1 {
            if pressed && !repeat {
                st.engine.input_raw.clear();
                studio::set_open(&mut st.engine, true);
            }
            return;
        }
        // --- playing: Esc always opens the menu; every other key is a source for the input map
        if code == KeyCode::Escape {
            // a cutscene takes Esc first: it skips the cutscene instead of opening the menu
            if pressed && !repeat && st.engine.cinematic.takes_input() {
                crate::cinematic::skip(&mut st.engine);
                return;
            }
            if pressed && !repeat {
                st.engine.ui.open_menu(&mut st.engine.agent);
                st.engine.input_raw.clear();
                st.set_capture(false);
            }
            return;
        }
        // Ctrl+Z undo, Ctrl+Y or Ctrl+Shift+Z redo (the change journal, editor/mod.rs)
        let held = |k: &str| st.engine.input_raw.held.contains_key(k);
        if pressed && matches!(code, KeyCode::KeyZ | KeyCode::KeyY) && (held("key:controlleft") || held("key:controlright")) {
            let shift = held("key:shiftleft") || held("key:shiftright");
            crate::editor::keyboard(&mut st.engine, code == KeyCode::KeyY || shift);
            return;
        }
        let src = format!("key:{}", format!("{code:?}").to_ascii_lowercase());
        if !pressed {
            st.engine.input_raw.release(&src);
        } else if !repeat {
            st.engine.input_raw.press(src);
        }

    }

    fn frame(&mut self, el: &ActiveEventLoop) {
        let Some(st) = self.state.as_mut() else { return };
        if let Some(rx) = &self.api_rx {
            while let Ok(req) = rx.try_recv() {
                st.engine.handle_api(req);
            }
        }
        st.update_input(el);
        let now = Instant::now();
        let dt = (now - st.last).as_secs_f32();
        st.last = now;
        // gamepad look (the mouse turns the player in device_event)
        let (yaw, pitch) = st.engine.input_map.look(dt.min(0.1));
        if yaw != 0.0 || pitch != 0.0 {
            st.engine.player.turn(yaw, pitch);
        }
        st.studio_frame();
        st.engine.nav.live = true;
        st.engine.update(dt);
        st.engine.nav.live = false;
        st.drive_rumble(dt);
        if let Some(b) = st.engine.ui.binds.as_mut() {
            b.tick(dt);
        }
        st.load_on(dt);
        st.run_ui_actions();
        if st.engine.quit {
            el.exit();
            return;
        }
        if DEVICE_LOST.load(Ordering::SeqCst) {
            self.fatal = Some("The GPU device was lost (driver update or crash). Start the game again.".into());
            el.exit();
            return;
        }
        if st.loading.is_some() {
            return; // (the curtain is what is seen)
        }
        st.engine.renderer.wait(); // (the frame before must be shown before the next one's picture is asked for)
        let frame = match st.surface.get_current_texture() {
            // Suboptimal still gives a usable frame; some drivers report it on every frame
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                st.surface.configure(&st.engine.renderer.device, &st.config);
                return;
            }
            // Timeout, Occluded, or a validation problem: skip the frame and try again
            _ => return,
        };
        let view = frame.texture.create_view(&Default::default());
        let (w, h) = (st.config.width, st.config.height);
        if st.splash.as_ref().is_some_and(|s| s.finished()) {
            st.splash = None;
        }
        // the world renders (and streams in) under the splash, which then fades off it
        let over = st.splash.is_some() || studio::active(&st.engine);
        if over {
            // the editor's panels or the splash come over the world before the picture is shown
            st.engine.render_window(view.clone(), w, h, Box::new(|_| {}));
            if studio::active(&st.engine)
                && let Some(host) = st.studio.as_mut()
            {
                host.paint(&st.engine.renderer.device, &st.engine.renderer.queue, &view, w, h);
            }
            if let Some(s) = &st.splash {
                s.draw(&st.engine.renderer.device, &st.engine.renderer.queue, &view, w, h, true);
            }
            st.window.pre_present_notify();
            st.engine.renderer.queue.present(frame);
        } else {
            st.window.pre_present_notify();
            st.engine.render_window(view, w, h, Box::new(move |r| {
                r.queue.present(frame);
            }));
        }
        st.window.set_title(&format!("{} - {:.0} fps{}", package::window_title(), st.engine.fps, if st.engine.agent.paused { " (paused)" } else { "" }));
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match self.create(el) {
            Ok(st) => self.state = Some(st),
            Err(e) => {
                self.fatal = Some(e);
                el.exit();
            }
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: winit::event::DeviceId, event: DeviceEvent) {
        let Some(st) = self.state.as_mut() else { return };
        if let DeviceEvent::MouseMotion { delta } = event
            && st.focused
        {
            st.engine.input_map.note_mouse(delta.0, delta.1);
        }
        if let DeviceEvent::MouseMotion { delta } = event
            && studio::active(&st.engine)
            && let Some(h) = st.studio.as_mut()
        {
            h.on_mouse_motion(delta);
            return;
        }
        if let DeviceEvent::MouseMotion { delta } = event
            && !st.covered()
            && st.captured && st.focused && !st.engine.console.open && !st.engine.ui.captures_input() {
                let m = &st.engine.input_map.cfg;
                let sens = 0.0022 * (st.engine.settings.fov / 70.0) * m.mouse_sensitivity;
                let dy = if m.invert_y { delta.1 } else { -delta.1 };
                st.engine.player.turn(delta.0 as f32 * sens, dy as f32 * sens);
            }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(st) = self.state.as_mut() else { return };
        // Autbot Studio takes the mouse and keyboard while it is open (not while playing in the editor)
        if !st.covered() && studio::active(&st.engine) && !st.engine.console.open {
            if let Some(h) = st.studio.as_mut() {
                h.on_window_event(&st.window, &event);
            }
            match &event {
                WindowEvent::KeyboardInput { event: k, .. } => {
                    // F1 closes the editor (unless a text field has the keyboard)
                    let typing = st.studio.as_ref().is_some_and(|h| h.typing());
                    if k.state == ElementState::Pressed && !k.repeat && k.physical_key == PhysicalKey::Code(KeyCode::F1) && !typing {
                        studio::set_open(&mut st.engine, false);
                    }
                    return;
                }
                WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. } | WindowEvent::MouseWheel { .. } => return,
                _ => {}
            }
        }
        match event {
            WindowEvent::CloseRequested => {
                // work in the editor that was not saved waits under File, Open
                studio::files::recover(&mut st.engine);
                el.exit()
            }
            WindowEvent::Resized(size) => st.resize(size.width, size.height),
            WindowEvent::Focused(f) => {
                st.focused = f;
                st.engine.input_raw.clear();
                if !f {
                    // alt-tab: let go of the mouse and stop moving
                    st.set_capture(false);
                    if st.kbd_active {
                        st.engine.input = Default::default();
                        st.kbd_active = false;
                    }
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                st.cursor = (position.x as f32, position.y as f32);
                if st.engine.ui.menu_open && !st.engine.ui.help_open
                    {
                        let (w, h) = (st.config.width, st.config.height);
                        if let Some(b) = st.engine.ui.binds.as_mut() {
                            b.hover(&st.engine.input_map, w, h, st.cursor.0, st.cursor.1);
                        } else if st.engine.ui.dragging {
                            // a held slider follows the mouse, wherever the cursor wanders
                            let l = ui::menu_layout(st.config.width, st.config.height);
                            let f = ((st.cursor.0 - l.value_x) / (l.value_w - ui::SLIDER_NUM * l.k)).clamp(0.0, 1.0);
                            ui::set_slider(&mut st.engine, f);
                        } else if let Some((row, _)) = ui::menu_hit(st.config.width, st.config.height, st.cursor.0, st.cursor.1) {
                            st.engine.ui.menu_sel = row;
                        }
                    }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                st.engine.input_map.note_device(prompts::Family::Keyboard);
                if let Some(s) = st.splash.as_mut() {
                    s.skip();
                } else if st.engine.ui.help_open {
                    st.close_overlays_and_play();
                } else if st.engine.ui.binds.is_some() {
                    let (w, h) = (st.config.width, st.config.height);
                    bindui::click(&mut st.engine, w, h, st.cursor.0, st.cursor.1);
                } else if st.engine.ui.menu_open {
                    if let Some((row, back)) = ui::menu_hit(st.config.width, st.config.height, st.cursor.0, st.cursor.1) {
                        st.engine.ui.menu_sel = row;
                        // value rows: click the label to step forward, the value's left side to step back
                        let has_value = !matches!(ui::ROWS[row], ui::Row::Resume | ui::Row::Controls | ui::Row::Bindings | ui::Row::Quit);
                        let on_track = ui::slider_at(st.config.width, st.config.height, st.cursor.0).filter(|_| ui::is_slider(ui::ROWS[row]));
                        if let Some(f) = on_track {
                            ui::set_slider(&mut st.engine, f);
                            st.engine.ui.dragging = true;
                        } else {
                            ui::activate(&mut st.engine, if has_value && back { -1 } else { 0 });
                        }
                        if !st.engine.ui.captures_input() {
                            st.set_capture(true);
                        }
                        if st.engine.quit {
                            el.exit();
                        }
                    }
                } else if !st.captured {
                    st.set_capture(true);
                } else if !st.engine.console.open {
                    st.engine.input_raw.press("mouse:left");
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let name = match button {
                    MouseButton::Left => "left",
                    MouseButton::Right => "right",
                    MouseButton::Middle => "middle",
                    MouseButton::Back => "back",
                    MouseButton::Forward => "forward",
                    _ => return,
                };
                if state == ElementState::Released && button == MouseButton::Left {
                    st.engine.ui.dragging = false;
                }
                if state == ElementState::Released {
                    st.engine.input_raw.release(&format!("mouse:{name}"));
                } else if st.engine.ui.binds.as_ref().is_some_and(|b| b.listening()) {
                    bindui::press(&mut st.engine, &format!("mouse:{name}"));
                } else if st.captured && !st.engine.console.open && !st.engine.ui.captures_input() && !st.covered() {
                    st.engine.input_raw.press(format!("mouse:{name}"));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                };
                if let Some(b) = st.engine.ui.binds.as_mut() {
                    b.wheel(&st.engine.input_map, d);
                    return;
                }
                if st.engine.ui.captures_input() || st.engine.console.open {
                    return;
                }
                if d.is_finite() && st.engine.settings.view == "third" && st.engine.player.mode == Mode::Walk && !st.engine.in_a_vehicle() {
                    // third person: the wheel zooms the camera in and out
                    st.engine.settings.cam_distance = (st.engine.settings.cam_distance * 0.9f32.powf(d.clamp(-10.0, 10.0))).clamp(0.8, 12.0);
                } else if d.is_finite() {
                    st.engine.player.fly_speed = (st.engine.player.fly_speed * 1.2f32.powf(d.clamp(-10.0, 10.0))).clamp(2.0, 20000.0);
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let PhysicalKey::Code(code) = event.physical_key else { return };
                let pressed = event.state == ElementState::Pressed;
                let text = event.text.as_ref().map(|t| t.to_string());
                self.key(el, code, pressed, event.repeat, text.as_deref());
            }
            WindowEvent::RedrawRequested if st.loading.is_some() => {} // (see about_to_wait)
            WindowEvent::RedrawRequested => self.frame(el),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        let Some(st) = self.state.as_mut() else { return };
        if st.loading.is_some() {
            // (also for a window that is minimised or in the background: loading goes on)
            self.frame(el);
            return;
        }
        let size = st.window.inner_size();
        if st.window.is_minimized() == Some(true) || size.width == 0 || size.height == 0 {
            // No redraws arrive while minimised. Keep the simulation and the agent API alive.
            st.tick_hidden(self.api_rx.as_ref());
            std::thread::sleep(std::time::Duration::from_millis(16));
            return;
        }
        if !st.focused {
            // in the background: do not burn the GPU at full speed
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        st.window.request_redraw();
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        if let Some(st) = self.state.as_mut() {
            if st.save_at.is_some() {
                st.save_config();
            }
            let _ = st.port;
        }
    }
}

fn run_window(o: Opts) -> Result<(), String> {
    let el = EventLoop::new().map_err(|e| format!("Could not start the window system: {e}"))?;
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App { opts: o, state: None, api_rx: None, fatal: None };
    el.run_app(&mut app).map_err(|e| format!("The window system stopped: {e}"))?;
    match app.fatal {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

// ----------------------------------------------------------------- main

fn install_panic_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info.to_string();
        if robust::guarded() {
            // caught at a boundary (a tool, an importer, a part of the frame): noted, and the engine goes on
            use std::io::Write;
            if std::fs::metadata("autbot_faults.log").map_or(0, |m| m.len()) < 1 << 20
                && let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("autbot_faults.log")
            {
                let _ = writeln!(f, "Autbot Engine {} recovered from: {msg}\n{}\n", engine::VERSION, std::backtrace::Backtrace::force_capture());
            }
            log::error!("recovered from: {msg}");
            return;
        }
        let text = format!("Autbot Engine {} stopped unexpectedly.\n\n{msg}\n\ncommand line: {}\n", engine::VERSION, std::env::args().collect::<Vec<_>>().join(" "));
        let _ = std::fs::write("autbot_crash.log", &text);
        eprintln!("\nAutbot Engine stopped unexpectedly. Details were written to autbot_crash.log.");
        if msg.contains("wgpu") || msg.contains("Validation") || msg.contains("OutOfMemory") || msg.contains("out of memory") {
            eprintln!("This looks like a graphics problem. Try a lower preset (--preset low), a smaller --size, or update the graphics driver.");
        }
        default(info);
    }));
}

fn run(mut o: Opts) -> Result<(), String> {
    enter_folder(&o)?;
    if matches!(o.command.as_str(), "play" | "studio" | "headless")
        && let Some(note) = package::resolve(o.game.clone().as_deref(), &mut o)? {
            log::info!("game: {note}");
        }
    match o.command.as_str() {
        "package" => {
            let game = o.game.clone().ok_or("package needs --game <folder with game.json>")?;
            if o.out == "shot.png" {
                return Err("package needs --out <folder>".into());
            }
            let r = package::package(std::path::Path::new(&game), std::path::Path::new(&o.out), o.exe.as_deref().map(std::path::Path::new), o.target.as_deref())?;
            println!("{}", serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?);
            Ok(())
        }
        "help" => {
            println!("{CLI_HELP}");
            Ok(())
        }
        "version" => {
            println!("autbot {}", engine::VERSION);
            Ok(())
        }
        "tools" => {
            if o.markdown {
                print!("{}", tools::markdown());
            } else {
                let list: Vec<serde_json::Value> = tools::registry().iter().map(|t| t.describe()).collect();
                println!("{}", serde_json::to_string_pretty(&serde_json::json!({"tools": list})).map_err(|e| e.to_string())?);
            }
            Ok(())
        }
        "headless" => run_headless(o),
        "shot" => run_shot(o),
        "bench" => run_bench(o),
        "steady" => run_steady(o),
        "mcp" => mcp::run(o.port, o.headless_mcp, o.passthrough.clone()).map_err(|e| e.to_string()),
        "call" => {
            let method = o.positional.first().cloned().unwrap_or_else(|| "describe".into());
            if o.positional.len() > 2 {
                return Err("call takes a tool name and one JSON argument. Put the JSON in quotes: autbot call set_camera \"{\\\"x\\\": 10, \\\"z\\\": 20}\"".into());
            }
            let params = match o.positional.get(1) {
                Some(s) => serde_json::from_str::<serde_json::Value>(s).map_err(|e| format!("the parameters are not valid JSON ({e}): {s}\nExample: autbot call set_camera \"{{\\\"x\\\": 10, \\\"z\\\": 20}}\""))?,
                None => serde_json::json!({}),
            };
            let v = api::call(o.port, &method, params).map_err(|e| e.message)?;
            match v {
                serde_json::Value::String(s) => println!("{s}"),
                v => println!("{}", serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?),
            }
            Ok(())
        }
        _ => run_window(o),
    }
}

fn main() {
    // logs go to stderr; stdout is kept for results (and for the MCP protocol)
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")).init();
    install_panic_hook();
    memory::start_keeper();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = match parse_opts(&args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(2);
        }
    };
    if let Err(e) = run(o) {
        eprintln!("\nerror: {e}");
        std::process::exit(1);
    }
}

/// Start the gamepad service. Besides the built-in controller database (Xbox, PlayStation 3/4/5,
/// Switch Pro and hundreds more), lines from a `gamecontrollerdb.txt` next to the engine, or in the
/// working folder, teach it pads it does not know (SDL format; SDL_GAMECONTROLLERCONFIG works too).
fn start_gamepads() -> Option<gilrs::Gilrs> {
    let mut b = gilrs::GilrsBuilder::new();
    let mut places = vec![std::path::PathBuf::from("gamecontrollerdb.txt")];
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        places.push(dir.join("gamecontrollerdb.txt"));
    }
    for p in places {
        if let Ok(text) = std::fs::read_to_string(&p) {
            log::info!("gamepad mappings from {}", p.display());
            b = b.add_mappings(&text);
            break;
        }
    }
    match b.build() {
        Ok(g) => Some(g),
        Err(gilrs::Error::NotImplemented(g)) => {
            log::warn!("gamepads are not supported on this system");
            Some(g)
        }
        Err(e) => {
            log::warn!("gamepads are off: {e}");
            None
        }
    }
}

/// Name of a gamepad button in bindings (`pad:<name>`).
fn pad_button(b: gilrs::Button) -> Option<&'static str> {
    use gilrs::Button as B;
    Some(match b {
        B::South => "south",
        B::East => "east",
        B::West => "west",
        B::North => "north",
        B::LeftTrigger => "lb",
        B::RightTrigger => "rb",
        B::LeftTrigger2 => "lt",
        B::RightTrigger2 => "rt",
        B::Select => "select",
        B::Start => "start",
        B::Mode => "mode",
        B::LeftThumb => "lstick",
        B::RightThumb => "rstick",
        B::DPadUp => "up",
        B::DPadDown => "down",
        B::DPadLeft => "left",
        B::DPadRight => "right",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(s: &str) -> Vec<String> {
        s.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn commands_and_flags_parse() {
        let o = parse_opts(&args("")).unwrap();
        assert_eq!((o.command.as_str(), o.port, o.port_given), ("play", 7777, false));
        let o = parse_opts(&args("--scene a.json --preset ultra --size 2560x1440 --fullscreen --port 7804 --set fov=90 --set vsync=true --time 26")).unwrap();
        assert_eq!(o.command, "play");
        assert_eq!(o.scene.as_deref(), Some("a.json"));
        assert_eq!(o.preset.as_deref(), Some("ultra"));
        assert_eq!(o.size, Some((2560, 1440)));
        assert!(o.fullscreen && o.port_given);
        assert_eq!(o.sets, vec![("fov".to_string(), "90".to_string()), ("vsync".to_string(), "true".to_string())]);
        assert_eq!(o.time, Some(2.0), "wraps into 0-24");
        let o = parse_opts(&args("shot --out x.png --cam 1,2,3,-40,5 --hud")).unwrap();
        let v = parse_opts(&["bench", "--views", "1,2,3,4,5; 6,7,8,9,0@tree_distance=500@fov=90"].map(String::from)).unwrap().views;
        assert_eq!((v.len(), v[0].0, v[1].0, v[1].1.len(), v[1].1[1].1.as_str()), (2, [1.0, 2.0, 3.0, 4.0, 5.0], [6.0, 7.0, 8.0, 9.0, 0.0], 2, "90"));
        assert!(parse_opts(&["bench", "--views", "1,2,3"].map(String::from)).is_err());
        assert_eq!((o.command.as_str(), o.out.as_str(), o.cam, o.hud), ("shot", "x.png", Some([1.0, 2.0, 3.0, -40.0, 5.0]), true));
        let o = parse_opts(&args("call get_state --port 9")).unwrap();
        assert_eq!((o.command.as_str(), o.positional.clone(), o.port), ("call", vec!["get_state".to_string()], 9));
        for h in ["--help", "-h", "help"] {
            assert_eq!(parse_opts(&args(h)).unwrap().command, "help");
        }
        assert_eq!(parse_opts(&args("--version")).unwrap().command, "version");
    }

    #[test]
    fn bad_command_lines_are_explained() {
        let e = |s: &str| parse_opts(&args(s)).unwrap_err();
        assert!(e("hedless").contains("Did you mean 'headless'"));
        assert!(e("--prot 5").contains("Did you mean '--port'"));
        assert!(e("--port").contains("needs a value"));
        assert!(e("--port abc").contains("1 to 65535"));
        assert!(e("--port 0").contains("1 to 65535"));
        assert!(e("--port 70000").contains("1 to 65535"));
        assert!(e("--size 1920").contains("WIDTHxHEIGHT"));
        assert!(e("--size axb").contains("WIDTHxHEIGHT"));
        assert!(e("--size 10x10").contains("out of range"));
        assert!(e("--preset epic").contains("low, medium, high, ultra, extreme or auto"));
        assert!(e("--set fov").contains("key=value"));
        assert!(e("--cam 1,2,3").contains("five numbers"));
        assert!(e("--at 91,0").contains("latitude,longitude"));
        assert!(e("--at 1").contains("latitude,longitude"));
        assert_eq!(parse_opts(&args("bench --at -5.2,142")).unwrap().at, Some([-5.2, 142.0]));
        assert!(e("--cam 1,2,3,x,5").contains("five numbers"));
        assert!(e("--frames 0").contains("--frames"));
        assert!(e("--time noon").contains("--time"));
        assert!(e("play extra").contains("unexpected argument"));
    }

    #[test]
    fn mcp_passes_engine_flags_through() {
        let o = parse_opts(&args("mcp --headless --port 7804 --scene s.json --preset low --size 640x360 --set fov=80")).unwrap();
        assert!(o.headless_mcp);
        assert_eq!(o.passthrough, args("--scene s.json --preset low --size 640x360 --set fov=80"), "--port and --headless are handled by mcp itself");
    }

    #[test]
    fn folder_and_parent_flags_stay_with_the_bridge() {
        let o = parse_opts(&args("mcp --headless --dir games --exit-with-parent --hud")).unwrap();
        assert_eq!((o.dir.as_deref(), o.exit_with_parent, o.passthrough), (Some("games"), true, args("--hud")));
        let e = enter_folder(&Opts { dir: Some("no/such/folder".into()), ..parse_opts(&[]).unwrap() }).unwrap_err();
        assert!(e.contains("--dir") && e.contains("no/such/folder"), "{e}");
    }

    #[test]
    fn settings_precedence() {
        let scene = json!({"settings": {"seed": 99, "time_of_day": 18.0, "tree_distance": 1500.0, "fov": 60.0, "msaa": 1}});
        let cfg = UserConfig { settings: json!({"fov": 95.0, "tree_distance": 4000.0}), ..Default::default() };
        // the scene decides the world; the player's quality and display choices survive it
        let (s, notes) = resolve_settings(&parse_opts(&args("")).unwrap(), &cfg, Some(&scene), "medium");
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!((s.seed, s.time_of_day, s.fov, s.tree_distance, s.msaa), (99, 18.0, 95.0, 4000.0, 1));
        // the command line beats both
        let (s, _) = resolve_settings(&parse_opts(&args("--preset ultra --time 12 --set fov=70 --set seed=5")).unwrap(), &cfg, Some(&scene), "medium");
        assert_eq!((s.seed, s.time_of_day, s.fov, s.tree_distance, s.shadow_resolution), (5, 12.0, 70.0, 10000.0, 4096));
        // auto preset follows the GPU class
        let (s, _) = resolve_settings(&parse_opts(&args("--preset auto")).unwrap(), &UserConfig::default(), None, "low");
        assert_eq!(s.tree_distance, 1500.0);
        // no scene: an old flat settings file may also set world values
        let old = UserConfig { settings: json!({"seed": 7, "fov": 80.0}), ..Default::default() };
        let (s, _) = resolve_settings(&parse_opts(&args("")).unwrap(), &old, None, "high");
        assert_eq!((s.seed, s.fov), (7, 80.0));
        // bad values are reported, not fatal
        let (s, notes) = resolve_settings(&parse_opts(&args("--set fov=9000 --set nope=1")).unwrap(), &UserConfig::default(), None, "high");
        assert_eq!(s.fov, Settings::default().fov);
        assert_eq!(notes.len(), 2);
    }

    #[test]
    fn help_text_mentions_every_command_and_flag() {
        for c in COMMANDS {
            assert!(CLI_HELP.contains(c), "command {c} is missing from --help");
        }
        for f in FLAGS {
            if !["--help", "--version"].contains(f) {
                assert!(CLI_HELP.contains(f), "option {f} is missing from --help");
            }
        }
    }
}

