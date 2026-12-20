//! Sound: the audio device, the link between the world and the mixer
//! (audio_dsp.rs), and the tools agents use to play, inspect and record sound.
//!
//! The mixer runs on its own thread. With a sound device it is driven by the
//! device's callback (cpal); without one (headless, CI, no speakers) a "null
//! sink" renders in real time and throws the result away, so meters,
//! `audio_state` and `record_audio` work the same everywhere.
//!
//! The world is heard procedurally: wind follows the `wind` setting, height and
//! air; leaves and birds follow the forest and daylight; water laps near the
//! shore; insects chirr on warm nights; footsteps follow the ground under the
//! player; chopping, falling trees, landing and splashing come from the
//! engine's own events.

use crate::audio_dsp::{self as dsp, AmbParams, Cmd, Meters, Play, Sound};
use crate::engine::Engine;
use crossbeam_channel::{Receiver, Sender};
use glam::DVec3;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub struct AudioState {
    tx: Option<Sender<Cmd>>,
    cap_rx: Option<Receiver<Vec<f32>>>,
    pub meters: Arc<Meters>,
    stop: Arc<AtomicBool>,
    pub device: String,
    pub sample_rate: u32,
    pub output: &'static str,
    pending_capture: Option<(PathBuf, f32)>,
    last_seq: u64,
    stride: f32,
    was_on_ground: bool,
    was_in_water: bool,
    prev_vy: f32,
    swim_timer: f32,
    env_timer: f32,
    /// cached surroundings: forest density, open water nearby, ground surface, biome
    forest: f32,
    water: f32,
    surface: &'static str,
    biome: String,
    last_params: AmbParams,
    samples: HashMap<String, (Arc<Vec<f32>>, usize, f32)>,
    samples_bytes: usize,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            tx: None,
            cap_rx: None,
            meters: Arc::new(Meters::default()),
            stop: Arc::new(AtomicBool::new(false)),
            device: "off".into(),
            sample_rate: 0,
            output: "off",
            pending_capture: None,
            last_seq: 0,
            stride: 0.0,
            was_on_ground: true,
            was_in_water: false,
            prev_vy: 0.0,
            swim_timer: 0.0,
            env_timer: 0.0,
            forest: 0.0,
            water: 0.0,
            surface: "grass",
            biome: String::new(),
            last_params: AmbParams::default(),
            samples: HashMap::new(),
            samples_bytes: 0,
        }
    }
}

impl Drop for AudioState {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

const NULL_RATE: u32 = 48_000;

impl AudioState {
    /// Start the mixer. `device`: try the default sound output first; otherwise
    /// (or if that fails) render to nothing in real time.
    pub fn start(&mut self, device: bool) {
        if self.tx.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::bounded::<Cmd>(4096);
        let (cap_tx, cap_rx) = crossbeam_channel::unbounded::<Vec<f32>>();
        let (info_tx, info_rx) = crossbeam_channel::bounded::<(String, u32, &'static str)>(1);
        let meters = self.meters.clone();
        let stop = self.stop.clone();
        let spawned = std::thread::Builder::new().name("audio".into()).spawn(move || {
            if device {
                match open_device(rx.clone(), cap_tx.clone(), meters.clone()) {
                    Ok((stream, name, sr)) => {
                        let _ = info_tx.send((name, sr, "device"));
                        while !stop.load(Ordering::SeqCst) {
                            std::thread::sleep(std::time::Duration::from_millis(50));
                        }
                        drop(stream);
                        return;
                    }
                    Err(e) => log::warn!("no sound device ({e}); sound is computed but not played"),
                }
            }
            let _ = info_tx.send(("none".into(), NULL_RATE, "null"));
            run_null(rx, cap_tx, meters, stop);
        });
        if spawned.is_err() {
            return;
        }
        if let Ok((name, sr, out)) = info_rx.recv_timeout(std::time::Duration::from_secs(5)) {
            self.device = name;
            self.sample_rate = sr;
            self.output = out;
        }
        self.tx = Some(tx);
        self.cap_rx = Some(cap_rx);
    }

    pub(crate) fn send(&self, c: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(c);
        }
    }
}

fn open_device(rx: Receiver<Cmd>, cap_tx: Sender<Vec<f32>>, meters: Arc<Meters>) -> Result<(cpal::Stream, String, u32), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("no default output device")?;
    let name = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "default".into());
    let sup = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = sup.sample_format();
    let config: cpal::StreamConfig = sup.into();
    let sr = config.sample_rate;
    let channels = config.channels as usize;
    let mixer = dsp::Mixer::new(sr as f32, meters);
    let stream = match fmt {
        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, channels, mixer, rx, cap_tx),
        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, channels, mixer, rx, cap_tx),
        cpal::SampleFormat::I32 => build::<i32>(&dev, &config, channels, mixer, rx, cap_tx),
        cpal::SampleFormat::U16 => build::<u16>(&dev, &config, channels, mixer, rx, cap_tx),
        f => Err(format!("sample format {f} is not supported")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, name, sr))
}

fn build<T>(dev: &cpal::Device, config: &cpal::StreamConfig, channels: usize, mut mixer: dsp::Mixer, rx: Receiver<Cmd>, cap_tx: Sender<Vec<f32>>) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    use cpal::traits::DeviceTrait;
    let mut scratch: Vec<f32> = Vec::new();
    dev.build_output_stream(
        *config,
        move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
            while let Ok(c) = rx.try_recv() {
                mixer.command(c);
            }
            scratch.resize(data.len(), 0.0);
            mixer.render(&mut scratch, channels);
            for (o, s) in data.iter_mut().zip(scratch.iter()) {
                *o = T::from_sample(*s);
            }
            if let Some(c) = mixer.captured.take() {
                let _ = cap_tx.send(c);
            }
        },
        |e| log::warn!("audio stream: {e}"),
        None,
    )
    .map_err(|e| e.to_string())
}

/// No device: render in real time, keep the meters and recordings working.
fn run_null(rx: Receiver<Cmd>, cap_tx: Sender<Vec<f32>>, meters: Arc<Meters>, stop: Arc<AtomicBool>) {
    let mut mixer = dsp::Mixer::new(NULL_RATE as f32, meters);
    let block = 960; // 20 ms
    let mut buf = vec![0.0f32; block * 2];
    let start = std::time::Instant::now();
    let mut rendered: u64 = 0;
    while !stop.load(Ordering::SeqCst) {
        while let Ok(c) = rx.try_recv() {
            mixer.command(c);
        }
        mixer.render(&mut buf, 2);
        rendered += block as u64;
        if let Some(c) = mixer.captured.take() {
            let _ = cap_tx.send(c);
        }
        let due = std::time::Duration::from_secs_f64(rendered as f64 / NULL_RATE as f64);
        if let Some(wait) = due.checked_sub(start.elapsed()) {
            std::thread::sleep(wait);
        }
    }
}

// ------------------------------------------------------------------ the world, heard

fn surface_for(biome: &str, slope_deg: f32) -> &'static str {
    let b = biome.to_ascii_lowercase();
    if ["ice", "glacier", "polar", "snow", "tundra"].iter().any(|k| b.contains(k)) {
        "snow"
    } else if ["desert", "dune", "beach", "sand", "salt"].iter().any(|k| b.contains(k)) {
        "sand"
    } else if slope_deg > 35.0 || ["rock", "alpine", "mountain", "scree", "cliff", "barren", "lava"].iter().any(|k| b.contains(k)) {
        "rock"
    } else if ["forest", "grass", "meadow", "savanna", "steppe", "prairie", "jungle", "rainforest", "taiga", "wood", "shrub", "heath", "marsh", "swamp", "wetland"]
        .iter()
        .any(|k| b.contains(k))
    {
        "grass"
    } else {
        "dirt"
    }
}

/// Where a sound at site-frame `pos` sits for the listener: (gain, pan).
fn place(e: &Engine, pos: [f64; 3]) -> (f32, f32) {
    let me = e.player_local();
    let d = DVec3::from_array(pos) - me;
    let dist = d.length() as f32;
    let yaw = e.yaw_deg().to_radians() as f64;
    let right = DVec3::new(yaw.cos(), 0.0, yaw.sin());
    let pan = if dist > 0.5 { (d.dot(right) / d.length()) as f32 * 0.85 } else { 0.0 };
    // inverse distance beyond 4 m, and nothing past 400 m
    let gain = (4.0 / dist.max(4.0)).powf(1.1) * (1.0 - dist / 400.0).clamp(0.0, 1.0);
    (gain, pan)
}

fn effect(sound: Sound, gain: f32, pan: f32, name: &str) -> Cmd {
    // a little variation so repeated sounds do not sound mechanical
    let pitch = 0.94 + 0.12 * ((gain * 9973.0 + pan * 7919.0).sin() * 0.5 + 0.5);
    Cmd::Play(Play { sound, gain, pan, pitch, bus: dsp::BUS_EFFECTS, name: name.to_string() })
}

/// Called once per simulated frame.
pub fn tick(e: &mut Engine, dt: f32) {
    if e.audio.tx.is_none() {
        return;
    }
    // surroundings, a few times a second
    e.audio.env_timer -= dt;
    if e.audio.env_timer <= 0.0 {
        e.audio.env_timer = 0.4;
        let me = e.player_local();
        let (x, z) = (me.x as f32, me.z as f32);
        let here = e.query_point(x, z);
        e.audio.biome = here["biome"].as_str().unwrap_or("").to_string();
        e.audio.surface = surface_for(&e.audio.biome, here["slope_deg"].as_f64().unwrap_or(0.0) as f32);
        let mut forest = here["forest_density"].as_f64().unwrap_or(0.0) as f32;
        let mut wet = here["underwater"].as_bool().unwrap_or(false) as i32;
        for (dx, dz) in [(30.0, 0.0), (-30.0, 0.0), (0.0, 30.0), (0.0, -30.0)] {
            let v = e.query_point(x + dx, z + dz);
            forest += v["forest_density"].as_f64().unwrap_or(0.0) as f32;
            wet += v["underwater"].as_bool().unwrap_or(false) as i32;
        }
        e.audio.forest = (forest / 5.0).clamp(0.0, 1.0);
        e.audio.water = wet as f32 / 5.0;
    }

    let (air, sun) = {
        let c = e.scripts.ctx.borrow();
        (c.phys.air, c.phys.sun_elevation as f32)
    };
    let has_air = air > 1e-6;
    let me = e.player_local();
    let ground = e.query_point(me.x as f32, me.z as f32)["height"].as_f64().unwrap_or(me.y) as f32;
    let above = (me.y as f32 - ground).max(0.0);
    let height_fade = (1.0 - above / 300.0).clamp(0.0, 1.0);
    let day = ((sun + 4.0) / 12.0).clamp(0.0, 1.0);
    let dawn_chorus = 1.0 + 0.8 * (-(sun - 6.0).powi(2) / 40.0).exp();
    let s = &e.settings;
    let warm = !matches!(e.audio.surface, "snow");
    let under = e.player.head_under_water;
    let bus = |v: f32| (v * s.volume).clamp(0.0, 1.0);
    let params = AmbParams {
        wind: if has_air { (s.wind * (0.6 + above / 400.0).min(2.0)).min(2.0) } else { 0.0 },
        forest: e.audio.forest * height_fade,
        water: if has_air { e.audio.water.max(e.player.in_water as i32 as f32 * 0.8) * height_fade } else { 0.0 },
        birds: if has_air && !under { (e.audio.forest * 0.8 + 0.1) * day * dawn_chorus * height_fade } else { 0.0 },
        insects: if has_air && warm && !under { (1.0 - day) * (e.audio.forest * 0.7 + 0.3) * height_fade } else { 0.0 },
        underwater: under,
        bus_gain: [bus(s.volume_ambience), bus(s.volume_effects), bus(s.volume_music), bus(s.volume_ui)],
    };
    if params != e.audio.last_params {
        e.audio.last_params = params;
        e.audio.send(Cmd::Params(params));
    }
    // the driven car's engine
    let engine = crate::vehicle::editor::engine_sound(e);
    e.audio.send(Cmd::Engine(engine));

    // footsteps and landing
    let p = &e.player;
    let up = p.up;
    let vy = p.vel.dot(up) as f32;
    let horiz = (p.vel - up * p.vel.dot(up)).length() as f32;
    let walking = p.mode == crate::player::Mode::Walk;
    let mut cmds = vec![];
    if walking && p.on_ground && !p.swimming && horiz > 0.6 {
        e.audio.stride += horiz * dt;
        let stride_len = if horiz > 4.5 { 1.25 } else { 0.8 };
        if e.audio.stride >= stride_len {
            e.audio.stride = 0.0;
            let surface = if p.in_water { "water" } else { e.audio.surface };
            let gain = (0.25 + horiz / 12.0).min(0.6);
            let side = if (e.time * 1.7).fract() < 0.5 { -0.12 } else { 0.12 };
            cmds.push(effect(Sound::Footstep { surface: surface.into() }, gain, side, &format!("footstep:{surface}")));
        }
    } else if !p.on_ground {
        e.audio.stride = 0.6;
    }
    if walking && p.on_ground && !e.audio.was_on_ground && e.audio.prev_vy < -3.5 {
        let hit = ((-e.audio.prev_vy - 3.5) / 10.0).clamp(0.0, 1.0);
        cmds.push(effect(Sound::Thud { freq: 75.0 }, 0.25 + 0.6 * hit, 0.0, "land"));
    }
    if p.swimming && horiz > 0.5 {
        e.audio.swim_timer -= dt;
        if e.audio.swim_timer <= 0.0 {
            e.audio.swim_timer = 0.9;
            cmds.push(effect(Sound::Footstep { surface: "water".into() }, 0.3, 0.0, "swim"));
        }
    }
    e.audio.was_on_ground = p.on_ground;
    e.audio.prev_vy = vy;
    e.audio.was_in_water = p.in_water;

    // the engine's events
    let since = e.audio.last_seq;
    e.audio.last_seq = e.agent.next_seq();
    for (kind, data) in e.agent.events_from(since) {
        let at = |d: &Value| -> Option<[f64; 3]> {
            let a = d["position"].as_array()?;
            Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
        };
        let (g, pan) = at(&data).map(|pos| place(e, pos)).unwrap_or((1.0, 0.0));
        match kind.as_str() {
            "tree_damaged" => cmds.push(effect(Sound::Chop, 0.9 * g, pan, "chop")),
            "tree_felled" => {
                cmds.push(effect(Sound::Chop, 0.9 * g, pan, "chop"));
                cmds.push(effect(Sound::Creak, 0.7 * g, pan, "creak"));
            }
            "tree_landed" => {
                let speed = data["crown_speed"].as_f64().unwrap_or(10.0) as f32;
                cmds.push(effect(Sound::Crash, (0.4 + speed / 30.0).min(1.0) * g, pan, "crash"));
            }
            "entity_hit" => {
                let speed = data["speed"].as_f64().unwrap_or(4.0) as f32;
                cmds.push(effect(Sound::Thud { freq: 70.0 + speed * 6.0 }, (speed / 15.0).clamp(0.1, 0.9) * g, pan, "thud"));
            }
            "tree_limbed" => cmds.push(effect(Sound::Chop, 0.7 * g, pan, "chop")),
            "entered_water" | "submerged" => cmds.push(effect(Sound::Splash, 0.6, 0.0, "splash")),
            "game_saved" => cmds.push(Cmd::Play(Play { sound: Sound::Tone { freq: 880.0, seconds: 0.25 }, gain: 0.4, pan: 0.0, pitch: 1.0, bus: dsp::BUS_UI, name: "saved".into() })),
            _ => {}
        }
    }
    // sounds scripts asked for
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().sound_requests);
    for (name, pos) in reqs {
        let mut p = json!({"sound": name});
        if let Some([x, y, z]) = pos {
            p["position"] = json!([x, y, z]);
        }
        if let Err(err) = play_sound(e, &p) {
            e.console.print(format!("play_sound: {err}"));
        }
    }
    for c in cmds {
        e.audio.send(c);
    }

    // a finished recording
    if let Some(rx) = &e.audio.cap_rx
        && let Ok(samples) = rx.try_recv()
        && let Some((path, _)) = e.audio.pending_capture.take()
    {
        let r = write_wav(&path, &samples, e.audio.sample_rate.max(1));
        let (peak, rms) = level(&samples);
        let t = e.time;
        match r {
            Ok(()) => e.agent.emit(t, "audio_recorded", json!({"path": path.display().to_string(), "seconds": samples.len() as f64 / 2.0 / e.audio.sample_rate.max(1) as f64, "peak": peak, "rms": rms})),
            Err(err) => e.console.print(format!("record_audio: {err}")),
        }
    }
}

fn level(s: &[f32]) -> (f32, f32) {
    let peak = s.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    let rms = (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt();
    ((peak * 1000.0).round() / 1000.0, (rms * 10000.0).round() / 10000.0)
}

fn write_wav(path: &std::path::Path, stereo: &[f32], sr: u32) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let spec = hound::WavSpec { channels: 2, sample_rate: sr, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in stereo {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// Load a .wav file (cached). Returns interleaved samples, channels and rate.
fn load_wav(e: &mut Engine, path: &str) -> Result<(Arc<Vec<f32>>, usize, f32), String> {
    if let Some(s) = e.audio.samples.get(path) {
        return Ok(s.clone());
    }
    let pb = crate::agent::check_path(path, None)?;
    let mut r = hound::WavReader::open(&pb).map_err(|err| format!("cannot open sound '{path}': {err}"))?;
    let spec = r.spec();
    let channels = spec.channels.max(1) as usize;
    if r.duration() as usize * channels > 48_000 * 60 * 10 * 2 {
        return Err(format!("sound '{path}' is longer than 10 minutes"));
    }
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>().map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 * scale)).collect::<Result<_, _>>().map_err(|e| e.to_string())?
        }
    };
    e.audio.samples_bytes += data.len() * 4;
    if e.audio.samples_bytes > 512 * 1024 * 1024 {
        e.audio.samples.clear();
        e.audio.samples_bytes = data.len() * 4;
    }
    let v = (Arc::new(data), channels, spec.sample_rate as f32);
    e.audio.samples.insert(path.to_string(), v.clone());
    Ok(v)
}

// ------------------------------------------------------------------ tools

fn play_sound(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if e.audio.tx.is_none() {
        return Err("sound is off in this engine".into());
    }
    let name = p["sound"].as_str().ok_or("sound required")?;
    let sound = match name {
        "footstep" => Sound::Footstep { surface: p["surface"].as_str().unwrap_or(e.audio.surface).to_string() },
        "thud" => Sound::Thud { freq: p["freq"].as_f64().unwrap_or(80.0) as f32 },
        "chop" => Sound::Chop,
        "creak" => Sound::Creak,
        "crash" => Sound::Crash,
        "splash" => Sound::Splash,
        "tone" => Sound::Tone { freq: p["freq"].as_f64().unwrap_or(660.0) as f32, seconds: p["seconds"].as_f64().unwrap_or(0.4).clamp(0.02, 10.0) as f32 },
        path if path.to_ascii_lowercase().ends_with(".wav") => {
            let (data, channels, rate) = load_wav(e, path)?;
            Sound::Sample { data, channels, rate }
        }
        other => return Err(format!("unknown sound '{other}': use one of {} or a .wav file path", dsp::PROCEDURAL.join(", "))),
    };
    let (mut gain, mut pan) = (1.0, 0.0);
    if let Some(a) = p["position"].as_array() {
        let v: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
        if v.len() != 3 {
            return Err("position must be [x, y, z]".into());
        }
        (gain, pan) = place(e, [v[0], v[1], v[2]]);
    }
    if let Some(x) = p["pan"].as_f64() {
        pan = x as f32;
    }
    gain *= p["volume"].as_f64().unwrap_or(1.0) as f32;
    let bus = match p["bus"].as_str().unwrap_or("effects") {
        "ambience" => dsp::BUS_AMBIENCE,
        "music" => dsp::BUS_MUSIC,
        "ui" => dsp::BUS_UI,
        _ => dsp::BUS_EFFECTS,
    };
    let pitch = p["pitch"].as_f64().unwrap_or(1.0) as f32;
    e.audio.send(Cmd::Play(Play { sound, gain, pan, pitch, bus, name: name.to_string() }));
    Ok(json!({"playing": name, "gain": (gain * 1000.0).round() / 1000.0, "pan": (pan * 100.0).round() / 100.0}))
}

pub fn state(e: &Engine) -> Value {
    let m = &e.audio.meters;
    let mut buses = serde_json::Map::new();
    let s = &e.settings;
    let vols = [s.volume_ambience, s.volume_effects, s.volume_music, s.volume_ui];
    for (i, name) in dsp::BUSES.iter().enumerate() {
        let (peak, rms) = m.read(i);
        buses.insert(name.to_string(), json!({"volume": vols[i], "peak": (peak * 1000.0).round() / 1000.0, "rms": (rms * 10000.0).round() / 10000.0}));
    }
    let (peak, rms) = m.read(4);
    let a = e.audio.last_params;
    let playing = m.playing.lock().map(|l| l.clone()).unwrap_or_default();
    json!({
        "output": e.audio.output, "device": e.audio.device, "sample_rate": e.audio.sample_rate,
        "volume": s.volume, "master": {"peak": (peak * 1000.0).round() / 1000.0, "rms": (rms * 10000.0).round() / 10000.0},
        "buses": buses, "voices": m.voices.load(Ordering::Relaxed), "playing": playing,
        "ambience": {"wind": a.wind, "forest": a.forest, "water": a.water, "birds": a.birds, "insects": a.insects, "underwater": a.underwater},
        "listener": {"biome": e.audio.biome, "surface": e.audio.surface},
        "recording": e.audio.pending_capture.as_ref().map(|(p, s)| json!({"path": p.display().to_string(), "seconds": s})),
    })
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{num, string, vec3, Tool};
    vec![
        Tool::new("play_sound", "audio", "Play a sound: a procedural one (footstep, thud, chop, creak, crash, splash, tone) or a .wav file. With position it is placed in the world (panned and quieter with distance from the player).")
            .param(string("sound", "footstep, thud, chop, creak, crash, splash, tone, or a path to a .wav file.").req())
            .param(vec3("position", "Site-frame [x, y, z] the sound comes from. Default: at the player."))
            .param(num("volume", "Loudness, 0..4 (1 = normal).").range(0.0, 4.0))
            .param(num("pitch", "Playback speed / pitch, 0.25..4.").range(0.25, 4.0))
            .param(num("pan", "-1 left .. 1 right (overrides the position's).").range(-1.0, 1.0))
            .param(string("bus", "effects (default), ambience, music or ui.").choices(&["effects", "ambience", "music", "ui"]))
            .param(string("surface", "For footstep: grass, dirt, rock, sand, snow, wood or water. Default: the ground under the player.").choices(&["grass", "dirt", "rock", "sand", "snow", "wood", "water"]))
            .param(num("freq", "For tone and thud: frequency in Hz.").range(20.0, 12_000.0))
            .param(num("seconds", "For tone: length.").range(0.02, 10.0))
            .returns("{playing, gain, pan}")
            .run(play_sound),
        Tool::new("audio_state", "audio", "What is being heard: output device, volumes, level meters (peak and RMS) per bus and for the mix, sounds playing, and the ambience the world drives (wind, forest, water, birds, insects, under water). Use it to check sound without listening.")
            .returns("{output, device, sample_rate, volume, master: {peak, rms}, buses, voices, playing, ambience, listener}")
            .run(|e, _| Ok(state(e))),
        Tool::new("record_audio", "audio", "Record the final mix for some seconds (real time) to a 16-bit stereo .wav file. The event audio_recorded {path, seconds, peak, rms} says when it is written.")
            .param(string("path", "File ending in .wav.").req())
            .param(num("seconds", "How long, 0.1..60.").range(0.1, 60.0).req())
            .returns("{recording, seconds}")
            .run(|e, p| {
                let path = crate::agent::check_path(p["path"].as_str().unwrap_or(""), Some(&["wav"]))?;
                if e.audio.tx.is_none() {
                    return Err("sound is off in this engine".into());
                }
                if e.audio.pending_capture.is_some() {
                    return Err("a recording is already running".into());
                }
                let secs = p["seconds"].as_f64().unwrap_or(1.0) as f32;
                e.audio.send(Cmd::Capture((secs * e.audio.sample_rate.max(1) as f32) as usize));
                e.audio.pending_capture = Some((path.clone(), secs));
                Ok(json!({"recording": path.display().to_string(), "seconds": secs}))
            }),
        Tool::new("stop_sounds", "audio", "Stop every sound effect that is playing (the ambience goes on).")
            .returns("{stopped}")
            .run(|e, _| {
                e.audio.send(Cmd::StopAll);
                Ok(json!({"stopped": true}))
            }),
    ]
}

pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "volume" => {
            if let Some(a) = args.first() {
                let v: f32 = a.parse().ok().filter(|v: &f32| (0.0..=1.0).contains(v)).ok_or("volume is a number from 0 to 1")?;
                e.settings.volume = v;
            }
            Ok(format!("volume {:.2}", e.settings.volume))
        }
        "mute" => {
            e.settings.volume = if e.settings.volume > 0.0 { 0.0 } else { 0.8 };
            Ok(format!("volume {:.2}", e.settings.volume))
        }
        "sound" => {
            let name = args.first().ok_or("usage: sound <chop|thud|creak|crash|splash|tone|footstep|file.wav>")?;
            play_sound(e, &json!({"sound": name})).map(|_| String::new())
        }
        "audio" => {
            let s = state(e);
            Ok(format!(
                "sound: {} ({}, {} Hz), volume {:.2}, {} voices, level {}",
                s["output"].as_str().unwrap_or(""),
                s["device"].as_str().unwrap_or(""),
                s["sample_rate"],
                e.settings.volume,
                s["voices"],
                s["master"]["rms"]
            ))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surfaces_from_biomes() {
        assert_eq!(surface_for("tundra", 5.0), "snow");
        assert_eq!(surface_for("hot_desert", 5.0), "sand");
        assert_eq!(surface_for("temperate_forest", 5.0), "grass");
        assert_eq!(surface_for("temperate_forest", 50.0), "rock");
        assert_eq!(surface_for("", 0.0), "dirt");
    }

    #[test]
    fn wav_round_trip() {
        let path = std::env::temp_dir().join(format!("autbot_audio_test_{}.wav", std::process::id()));
        let s: Vec<f32> = (0..2000).map(|i| ((i as f32) * 0.05).sin() * 0.5).collect();
        write_wav(&path, &s, 48_000).unwrap();
        let r = hound::WavReader::open(&path).unwrap();
        assert_eq!(r.spec().channels, 2);
        assert_eq!(r.duration(), 1000);
        let _ = std::fs::remove_file(&path);
    }
}
