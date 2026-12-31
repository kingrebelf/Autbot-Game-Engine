//! Sound: the audio device, the link between the world and the mixer
//! (audio_dsp.rs), and the tools agents use to play, place, mix, inspect and
//! record sound.
//!
//! The mixer runs on its own thread. With a sound device it is driven by the
//! device's callback (cpal); without one (headless, CI, no speakers) a "null
//! sink" renders in real time and throws the result away, so meters,
//! `audio_state` and `record_audio` work the same everywhere.
//!
//! The world is heard procedurally: wind follows the `wind` setting, height and
//! air; leaves and birds follow the forest and daylight; water laps near the
//! shore; insects chirr on warm nights; footsteps follow the ground (and the
//! shoe) under the player; chopping, falling trees, landing and splashing come
//! from the engine's own events. Every placed sound is a 3D voice that follows
//! its position or entity each frame (distance, pan, Doppler, air absorption,
//! occlusion by terrain and walls, doors between acoustic zones), the reverb
//! follows the space the listener is in, and vehicles get synthesised engines.
//!
//! Rust API for other modules (the cinematic director, games):
//! `play_dialogue`, `dialogue_playing`, `dialogue_status`, `stop_dialogue`,
//! `set_engine_sound`, `stop_engine_sound`.

use crate::audio_dsp::{self as dsp, AmbParams, Cmd, DialogueTag, Event, Meters, MixParams, MusicCmd, Play, Policy, Sound, Spatial, Voice, NBUS};
use crate::audio_engine_synth::{Profile, Road};
use crate::audio_foley::{Shoe, Surface, SHOES, SURFACES};
use crate::audio_fx::{self as fx, Fx, Gun, Mat, GUNS, MATS};
use crate::audio_music::{self as music, Stem};
use crate::audio_reverb::{self, ReverbParams};
use crate::audio_spatial::{self as sp, Falloff, Listener, Obstacle, Zone};
use crate::engine::Engine;
use crossbeam_channel::{Receiver, Sender};
use glam::{DQuat, DVec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

/// Where a placed sound is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Anchor {
    Fixed(DVec3),
    Entity(u32),
    Vehicle(u32),
    /// where it is now; its speed comes from how far it moves
    Moving(DVec3),
}

/// A placed voice the engine keeps up to date.
struct Emitter {
    anchor: Anchor,
    falloff: Falloff,
    volume: f32,
    name: String,
    looping: bool,
    pos: DVec3,
    vel: DVec3,
    prev: Option<DVec3>,
    occl: (f32, f32),
    occl_age: f32,
    last: Spatial,
    via: Vec<String>,
    muffled: bool,
}

/// A dialogue line, as the engine knows it.
struct Line {
    status: &'static str,
    speaker: String,
    priority: u8,
    policy: Policy,
    /// sim time it would end if it played at once (used when sound is off)
    end_time: f64,
    finished_at: Option<f64>,
    /// the entity that says it, if any
    entity: Option<u32>,
}

/// The mix as the game set it (on top of the player's volume settings).
#[derive(Clone, Copy, PartialEq)]
struct MixState {
    volume: [f32; NBUS],
    params: MixParams,
    max_dialogue: usize,
}

impl Default for MixState {
    fn default() -> Self {
        MixState { volume: [1.0; NBUS], params: MixParams::default(), max_dialogue: 2 }
    }
}

#[derive(Clone, Default)]
struct MusicMirror {
    on: bool,
    state: usize,
    intensity: f32,
    tempo: f32,
    key: i32,
    volume: f32,
    stems: [Option<String>; 4],
}

/// An animation marker: play `sound` when the clip passes `time`.
#[derive(Clone, Debug)]
struct Marker {
    time: f32,
    sound: String,
    surface: Option<Surface>,
    shoe: Option<Shoe>,
    volume: f32,
}

struct EngineVoice {
    handle: u64,
    profile: Profile,
    gear: i32,
    /// when it was last fed (API engines stop when not fed for a second)
    fed: f64,
}

pub struct AudioState {
    tx: Option<Sender<Cmd>>,
    cap_rx: Option<Receiver<Vec<f32>>>,
    ev_rx: Option<Receiver<Event>>,
    /// finished voices, to be dropped here and not on the audio thread
    trash_rx: Option<Receiver<Box<Voice>>>,
    seed: AtomicU32,
    /// what the world around makes sounds with (audio_world.rs)
    heard: audio_world::Heard,
    foot: bool,
    headphones_sent: bool,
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
    surface: Surface,
    /// what the player stands on, when it is an entity (a floor, a bridge)
    standing_on: Option<u32>,
    biome: String,
    last_params: AmbParams,
    samples: HashMap<String, (Arc<Vec<f32>>, usize, f32)>,
    samples_bytes: usize,
    // 3D
    next_id: u64,
    emitters: HashMap<u64, Emitter>,
    listener: Listener,
    listener_prev: Option<DVec3>,
    obstacles: Vec<Obstacle>,
    obstacle_timer: f32,
    /// ground heights looked up before, on the ground they are for (see `occlusion_for`)
    heights: std::cell::RefCell<(usize, rustc_hash::FxHashMap<(i32, i32), f32>)>,
    /// what the ground was found to be, on the ground and in the season it is for (see `changed_surface`)
    surfaces: std::cell::RefCell<((usize, u32, u32), rustc_hash::FxHashMap<(i32, i32), Surface>)>,
    /// the lanes around the listener (see `on_road`)
    streets: std::cell::RefCell<Streets>,
    tall_neighbours: usize,
    // spaces
    pub zones: Vec<Zone>,
    outdoor: &'static str,
    zone_now: Option<usize>,
    reverb_sent: Option<ReverbParams>,
    // mix, dialogue, music
    mix: MixState,
    mix_sent: Option<MixState>,
    lines: HashMap<u64, Line>,
    music: MusicMirror,
    // engines: vehicles by id, API engines by key, and the test engine
    vehicle_voices: HashMap<u32, EngineVoice>,
    vehicle_profiles: HashMap<u32, Profile>,
    vehicle_manual: HashMap<u32, (f32, f32)>,
    api_engines: HashMap<u32, EngineVoice>,
    test_engine: Option<(u64, Profile)>,
    // footsteps and animation sounds
    player_shoe: Shoe,
    surface_override: Option<Surface>,
    anim_by_entity: HashMap<u32, Vec<Marker>>,
    anim_by_clip: HashMap<String, Vec<Marker>>,
    anim_last: HashMap<u32, (String, f32)>,
}

impl Default for AudioState {
    fn default() -> Self {
        AudioState {
            tx: None,
            cap_rx: None,
            ev_rx: None,
            trash_rx: None,
            seed: AtomicU32::new(0x1a2b_3c4d),
            heard: Default::default(),
            foot: false,
            headphones_sent: false,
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
            surface: Surface::Grass,
            standing_on: None,
            biome: String::new(),
            last_params: AmbParams::default(),
            samples: HashMap::new(),
            samples_bytes: 0,
            next_id: 1,
            emitters: HashMap::new(),
            listener: Listener::default(),
            listener_prev: None,
            obstacles: vec![],
            obstacle_timer: 0.0,
            heights: Default::default(),
            surfaces: Default::default(),
            streets: Default::default(),
            tall_neighbours: 0,
            zones: vec![],
            outdoor: "outdoor_open",
            zone_now: None,
            reverb_sent: None,
            mix: MixState::default(),
            mix_sent: None,
            lines: HashMap::new(),
            music: MusicMirror { volume: 0.8, key: 9, intensity: 0.3, ..Default::default() },
            vehicle_voices: HashMap::new(),
            vehicle_profiles: HashMap::new(),
            vehicle_manual: HashMap::new(),
            api_engines: HashMap::new(),
            test_engine: None,
            player_shoe: Shoe::Sneaker,
            surface_override: None,
            anim_by_entity: HashMap::new(),
            anim_by_clip: HashMap::new(),
            anim_last: HashMap::new(),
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
        let (cap_tx, cap_rx) = crossbeam_channel::bounded::<Vec<f32>>(4);
        let (ev_tx, ev_rx) = crossbeam_channel::bounded::<Event>(1024);
        let (trash_tx, trash_rx) = crossbeam_channel::bounded::<Box<Voice>>(1024);
        let (info_tx, info_rx) = crossbeam_channel::bounded::<(String, u32, &'static str)>(1);
        let meters = self.meters.clone();
        let stop = self.stop.clone();
        let spawned = std::thread::Builder::new().name("audio".into()).spawn(move || {
            if device {
                match open_device(rx.clone(), cap_tx.clone(), ev_tx.clone(), trash_tx.clone(), meters.clone()) {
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
            run_null(rx, cap_tx, new_mixer(NULL_RATE as f32, meters, ev_tx, trash_tx), stop);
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
        self.ev_rx = Some(ev_rx);
        self.trash_rx = Some(trash_rx);
    }

    fn send(&self, c: Cmd) {
        if let Some(tx) = &self.tx {
            // voices are built here, so that the audio thread does not allocate
            let c = match c {
                Cmd::Play(p) => {
                    let seed = self.seed.fetch_add(0x9e37_79b9, Ordering::Relaxed);
                    Cmd::Start(Voice::boxed(p, seed, self.sample_rate.max(8000) as f32))
                }
                c => c,
            };
            let _ = tx.try_send(c);
        }
    }

    fn new_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

fn new_mixer(sr: f32, meters: Arc<Meters>, ev_tx: Sender<Event>, trash: Sender<Box<Voice>>) -> dsp::Mixer {
    let mut m = dsp::Mixer::new(sr, meters);
    m.set_events(ev_tx);
    m.set_trash(trash);
    m
}

fn open_device(rx: Receiver<Cmd>, cap_tx: Sender<Vec<f32>>, ev_tx: Sender<Event>, trash: Sender<Box<Voice>>, meters: Arc<Meters>) -> Result<(cpal::Stream, String, u32), String> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
    let host = cpal::default_host();
    let dev = host.default_output_device().ok_or("no default output device")?;
    let name = dev.description().map(|d| d.name().to_string()).unwrap_or_else(|_| "default".into());
    let sup = dev.default_output_config().map_err(|e| e.to_string())?;
    let fmt = sup.sample_format();
    let config: cpal::StreamConfig = sup.into();
    let sr = config.sample_rate;
    let channels = config.channels as usize;
    let mixer = new_mixer(sr as f32, meters, ev_tx, trash);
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
    let mut scratch: Vec<f32> = Vec::with_capacity(8192 * channels.max(2));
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
                let _ = cap_tx.try_send(c);
            }
        },
        |e| log::warn!("audio stream: {e}"),
        None,
    )
    .map_err(|e| e.to_string())
}

/// No device: render in real time, keep the meters and recordings working.
fn run_null(rx: Receiver<Cmd>, cap_tx: Sender<Vec<f32>>, mut mixer: dsp::Mixer, stop: Arc<AtomicBool>) {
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
            let _ = cap_tx.try_send(c);
        }
        let due = std::time::Duration::from_secs_f64(rendered as f64 / NULL_RATE as f64);
        if let Some(wait) = due.checked_sub(start.elapsed()) {
            std::thread::sleep(wait);
        }
    }
}

// ------------------------------------------------------------------ the world, heard

#[path = "audio_world.rs"]
pub(crate) mod audio_world;
pub use audio_world::menu as menu_tick;

/// The surface at a point: a road's asphalt, else the ground by biome, slope and season.
fn changed_surface(e: &Engine, p: DVec3) -> Surface {
    if on_road(e, p) {
        return street_surface(e);
    }
    // (asked for every step and every car: what the ground is made of is remembered, by the 2 m)
    let key = (e.stamps_rev() ^ e.frame_body, e.settings.season.to_bits(), (e.snow_on_ground() > SNOW_HEARD) as u32);
    let cell = ((p.x / 2.0).floor() as i32, (p.z / 2.0).floor() as i32);
    {
        let mut known = e.audio.surfaces.borrow_mut();
        if known.0 != key || known.1.len() > 20_000 {
            *known = (key, Default::default());
        }
        if let Some(s) = known.1.get(&cell) {
            return *s;
        }
    }
    let q = e.query_point(p.x as f32, p.z as f32);
    let s = surface_for(q["biome"].as_str().unwrap_or(""), q["slope_deg"].as_f64().unwrap_or(0.0) as f32, q["forest_density"].as_f64().unwrap_or(0.0) as f32, e.settings.season, e.snow_on_ground());
    e.audio.surfaces.borrow_mut().1.insert(cell, s);
    s
}

/// The middles of the lanes, and of the ways across junctions, near the listener: a city has tens of thousands of
/// them, too many to go through for every car and step.
#[derive(Default)]
struct Streets {
    /// the network they are of, and the body it is on
    of: Option<(u64, usize)>,
    /// where they were gathered around, and when
    at: glam::Vec2,
    time: f64,
    grid: rustc_hash::FxHashMap<(i32, i32), Vec<(glam::Vec2, glam::Vec2)>>,
}

impl Streets {
    /// How far around the listener they reach: past everything `surroundings` and the steps ask about.
    const REACH: f32 = 340.0;
    /// How far the listener goes before they are gathered again.
    const MOVED: f32 = 60.0;
    /// How near the middle of a lane is on it.
    const NEAR: f32 = 2.6;
    const CELL: f32 = 16.0;

    fn gather(net: &crate::roadnet::RoadNetwork, at: glam::Vec2) -> rustc_hash::FxHashMap<(i32, i32), Vec<(glam::Vec2, glam::Vec2)>> {
        let mut grid: rustc_hash::FxHashMap<(i32, i32), Vec<(glam::Vec2, glam::Vec2)>> = Default::default();
        let cell = |v: f32| (v / Self::CELL).floor() as i32;
        let (lo, hi) = (at - Self::REACH, at + Self::REACH);
        for points in net.lanes_iter().map(|l| &l.points).chain(net.connectors_iter().map(|c| &c.points)) {
            for w in points.windows(2) {
                let (a, b) = (glam::Vec2::new(w[0].x, w[0].z), glam::Vec2::new(w[1].x, w[1].z));
                let (min, max) = ((a.min(b) - Self::NEAR).max(lo), (a.max(b) + Self::NEAR).min(hi));
                if min.x > max.x || min.y > max.y {
                    continue;
                }
                for i in cell(min.x)..=cell(max.x) {
                    for j in cell(min.y)..=cell(max.y) {
                        grid.entry((i, j)).or_default().push((a, b));
                    }
                }
            }
        }
        grid
    }

    fn has(&self, p: glam::Vec2) -> bool {
        self.grid.get(&((p.x / Self::CELL).floor() as i32, (p.y / Self::CELL).floor() as i32)).is_some_and(|l| {
            l.iter().any(|(a, b)| {
                let ab = *b - *a;
                let t = ((p - *a).dot(ab) / ab.length_squared().max(1e-9)).clamp(0.0, 1.0);
                (*a + ab * t).distance_squared(p) < Self::NEAR * Self::NEAR
            })
        })
    }
}

/// On a street of the road network (its traffic clears most of the snow: `street_surface`)?
fn on_road(e: &Engine, p: DVec3) -> bool {
    let p = glam::Vec2::new(p.x as f32, p.z as f32);
    let me = e.player_local();
    let me = glam::Vec2::new(me.x as f32, me.z as f32);
    let mut s = e.audio.streets.borrow_mut();
    crate::roadnet::tools::with_network(e, |net| {
        let of = Some((net.revision, e.frame_body));
        // (revision 0: a network that does not say when it changes)
        if s.of != of || s.at.distance(me) > Streets::MOVED || net.revision == 0 && (e.time - s.time).abs() > 5.0 {
            *s = Streets { of, at: me, time: e.time, grid: Streets::gather(net, me) };
        }
    });
    s.of.is_some_and(|o| o.1 == e.frame_body) && s.has(p)
}

/// Snow is heard underfoot from this cover on (`Engine::snow_on_ground`).
const SNOW_HEARD: f32 = 0.4;

/// A street, bare or under snow.
fn street_surface(e: &Engine) -> Surface {
    if e.snow_on_roads() > 0.6 { Surface::Snow } else { Surface::Asphalt }
}

pub(crate) fn surface_for(biome: &str, slope_deg: f32, forest: f32, season: f32, snow_cover: f32) -> Surface {
    let b = biome.to_ascii_lowercase();
    let has = |keys: &[&str]| keys.iter().any(|k| b.contains(k));
    if snow_cover > SNOW_HEARD || has(&["ice", "glacier", "polar", "snow", "tundra"]) {
        Surface::Snow
    } else if has(&["desert", "dune", "beach", "sand", "salt"]) {
        Surface::Sand
    } else if has(&["marsh", "swamp", "wetland", "bog", "mangrove", "fen"]) {
        Surface::Mud
    } else if has(&["scree", "talus", "gravel", "shingle"]) {
        Surface::Gravel
    } else if slope_deg > 35.0 || has(&["rock", "alpine", "mountain", "cliff", "barren", "lava"]) {
        Surface::Rock
    } else if has(&["forest", "wood", "taiga", "jungle", "rainforest"]) {
        // a dense deciduous wood in autumn is carpeted in dry leaves
        let autumn = (season.rem_euclid(4.0) - 2.0).abs() < 0.6;
        if forest > 0.55 && (autumn || has(&["deciduous", "temperate"])) && !has(&["rainforest", "jungle", "taiga"]) {
            Surface::Leaves
        } else {
            Surface::Grass
        }
    } else if has(&["grass", "meadow", "savanna", "steppe", "prairie", "shrub", "heath"]) {
        Surface::Grass
    } else {
        Surface::Dirt
    }
}

/// The surface an entity is made of: `data.surface`, else its material.
fn entity_surface(ent: &crate::scene::Entity) -> Option<Surface> {
    ent.data.get("surface").and_then(|s| s.as_str()).and_then(Surface::parse).or_else(|| Surface::from_material(&ent.material))
}

/// Position of an entity in the site frame of the body the player is on (None if it is elsewhere).
pub(crate) fn entity_pos(e: &Engine, ent: &crate::scene::Entity) -> Option<DVec3> {
    if e.body_index(&ent.body).ok()? != e.frame_body {
        return None;
    }
    let (x, z) = (ent.position[0] as f64, ent.position[2] as f64);
    let y = if ent.snap_to_ground { e.ground_on(e.frame_body, x, z) as f64 + ent.position[1] as f64 } else { ent.position[1] as f64 };
    Some(DVec3::new(x, y, z))
}

/// The entities one can bump into whose middles lie within `reach` metres (in plan) of `me`, in their order. A city has
/// tens of thousands of entities, so all the frame's threads look.
pub(crate) fn solid_near<'a>(all: &'a [crate::scene::Entity], me: DVec3, reach: impl Fn(&crate::scene::Entity) -> f64 + Sync) -> Vec<&'a crate::scene::Entity> {
    let near = |x: &&crate::scene::Entity| {
        let (dx, dz) = (x.position[0] as f64 - me.x, x.position[2] as f64 - me.z);
        x.collider && dx * dx + dz * dz <= reach(x).powi(2)
    };
    if all.len() <= 2048 {
        return all.iter().filter(near).collect();
    }
    use rayon::prelude::*;
    crate::engine::frame_pool().install(|| all.par_iter().with_min_len(1024).filter(near).collect())
}

fn obstacle_of(e: &Engine, ent: &crate::scene::Entity) -> Option<Obstacle> {
    if !ent.collider || ent.mesh.starts_with("tree:") || ent.data.get("occlude").and_then(|v| v.as_bool()) == Some(false) {
        return None;
    }
    let s = ent.scale;
    // things smaller than a person do not block sound
    if s[0].max(s[2]) < 1.0 || s[1] < 1.0 {
        return None;
    }
    let c = entity_pos(e, ent)?;
    let q = ent.rotation_quat();
    Some(Obstacle { center: c, half: DVec3::new(s[0] as f64, s[1] as f64, s[2] as f64) * 0.5, rot: DQuat::from_xyzw(q.x as f64, q.y as f64, q.z as f64, q.w as f64) })
}

/// Where a non-placed effect sits (old style), with a little pitch variation.
fn effect(sound: Sound, gain: f32, pan: f32, name: &str) -> Cmd {
    // a little variation so repeated sounds do not sound mechanical
    let mut p = Play::new(sound, gain, pan, dsp::BUS_EFFECTS, name);
    p.pitch = 0.94 + 0.12 * ((gain * 9973.0 + pan * 7919.0).sin() * 0.5 + 0.5);
    p.send = 0.3;
    Cmd::Play(p)
}

/// Resolve where an anchor is now, and how fast it moves (None: it is gone).
fn anchor_state(e: &Engine, a: Anchor) -> Option<(DVec3, Option<DVec3>)> {
    match a {
        Anchor::Fixed(p) => Some((p, Some(DVec3::ZERO))),
        Anchor::Moving(p) => Some((p, None)),
        Anchor::Entity(id) => {
            let c = e.scripts.ctx.borrow();
            let ent = c.entity(id)?;
            let p = entity_pos(e, ent)?;
            let v = if ent.dynamic { Some(DVec3::new(ent.velocity[0] as f64, ent.velocity[1] as f64, ent.velocity[2] as f64)) } else { None };
            Some((p, v))
        }
        Anchor::Vehicle(id) => {
            let v = e.vehicles.get(id).filter(|v| v.body == e.frame_body)?;
            Some((v.sim.com, Some(v.sim.com_v)))
        }
    }
}

/// Metres between the ground heights that sound is blocked by.
const HEIGHT_CELL: f64 = 3.0;

fn occlusion_for(e: &Engine, from: DVec3, to: DVec3) -> (f32, f32) {
    let fb = e.frame_body;
    // (a street full of cars and people asks for thousands of heights a second along much the same lines)
    let key = std::sync::Arc::as_ptr(&e.body_stamps[fb]) as usize ^ fb;
    let mut known = e.audio.heights.borrow_mut();
    if known.0 != key || known.1.len() > 30_000 {
        *known = (key, Default::default());
    }
    let known = std::cell::RefCell::new(&mut known.1);
    let corner = |i: i32, j: i32| *known.borrow_mut().entry((i, j)).or_insert_with(|| e.ground_on(fb, i as f64 * HEIGHT_CELL, j as f64 * HEIGHT_CELL)) as f64;
    let ground = |x: f64, z: f64| {
        let (u, v) = (x / HEIGHT_CELL, z / HEIGHT_CELL);
        let (i, j) = (u.floor(), v.floor());
        let (fu, fv, i, j) = (u - i, v - j, i as i32, j as i32);
        let row = |j: i32| corner(i, j) * (1.0 - fu) + corner(i + 1, j) * fu;
        row(j) * (1.0 - fv) + row(j + 1) * fv
    };
    let depth = sp::terrain_depth(from, to, &ground);
    let walls = e.audio.obstacles.iter().filter(|o| sp::segment_hits(from, to, o)).take(4).count();
    sp::occlusion(depth, walls)
}

/// Start a placed voice and keep it up to date. Returns its handle.
fn place(e: &mut Engine, mut play: Play, anchor: Anchor, falloff: Falloff, volume: f32) -> u64 {
    let id = if play.id != 0 { play.id } else { e.audio.new_id() };
    play.id = id;
    let Some((pos, vel)) = anchor_state(e, anchor) else { return id };
    let l = e.audio.listener;
    let occl = occlusion_for(e, l.pos, pos);
    let path = sp::propagate(&e.audio.zones, l.pos, pos);
    let s = sp::spatialize(&l, vel.unwrap_or(DVec3::ZERO), &falloff, volume, occl, &path, 0.8);
    let looping = play.looping;
    let name = play.name.clone();
    e.audio.send(Cmd::Play(play.with_spatial(s)));
    e.audio.emitters.insert(id, Emitter { anchor, falloff, volume, name, looping, pos, vel: vel.unwrap_or(DVec3::ZERO), prev: Some(pos), occl, occl_age: 0.0, last: s, via: path.via, muffled: path.muffled });
    id
}

fn changed(a: &Spatial, b: &Spatial) -> bool {
    (a.gain - b.gain).abs() > 0.002 + a.gain * 0.02 || (a.pan - b.pan).abs() > 0.01 || (a.rate - b.rate).abs() > 0.002 || (a.lowpass - b.lowpass).abs() > a.lowpass * 0.03 || (a.send - b.send).abs() > 0.02
}

/// Every frame: follow every placed voice.
fn update_emitters(e: &mut Engine, dt: f32) {
    // the listener
    let me = e.site().to_local(e.player.eye());
    let vel = match e.audio.listener_prev {
        Some(p) if dt > 0.0 && (me - p).length() < 60.0 * dt as f64 + 1.0 => (me - p) / dt as f64,
        _ => DVec3::ZERO,
    };
    let yaw = e.yaw_deg() as f64;
    let l = &mut e.audio.listener;
    l.vel = l.vel.lerp(vel, 0.3);
    l.pos = me;
    l.yaw_deg = yaw;
    e.audio.listener_prev = Some(me);
    // walls nearby, a few times a second
    e.audio.obstacle_timer -= dt;
    if e.audio.obstacle_timer <= 0.0 {
        e.audio.obstacle_timer = 0.3;
        let mut obs = vec![];
        let mut tall = 0;
        {
            let c = e.scripts.ctx.borrow();
            for ent in solid_near(&c.entities, me, |_| 150.0) {
                let p = DVec3::new(ent.position[0] as f64, me.y, ent.position[2] as f64);
                let d = (p - me).length();
                if let Some(o) = obstacle_of(e, ent) {
                    if d < 45.0 && o.half.y > 3.0 {
                        tall += 1;
                    }
                    if obs.len() < 512 {
                        obs.push(o);
                    }
                }
            }
        }
        e.audio.obstacles = obs;
        e.audio.tall_neighbours = tall;
    }
    let ids: Vec<u64> = e.audio.emitters.keys().copied().collect();
    let l = e.audio.listener;
    let mut stop = vec![];
    for id in ids {
        let (anchor, age) = {
            let em = &e.audio.emitters[&id];
            (em.anchor, em.occl_age)
        };
        let st = anchor_state(e, anchor);
        let Some((pos, vel)) = st else {
            if e.audio.emitters[&id].looping {
                stop.push(id);
            }
            continue;
        };
        // occlusion is re-checked about every 0.15 s (staggered)
        let occl = if age + dt > 0.15 + (id % 7) as f32 * 0.01 { Some(occlusion_for(e, l.pos, pos)) } else { None };
        let path = sp::propagate(&e.audio.zones, l.pos, pos);
        let em = e.audio.emitters.get_mut(&id).expect("emitter");
        let v = vel.unwrap_or_else(|| match em.prev {
            Some(p) if dt > 0.0 && (pos - p).length() < 100.0 * dt as f64 + 1.0 => em.vel.lerp((pos - p) / dt as f64, 0.3),
            _ => DVec3::ZERO,
        });
        em.prev = Some(pos);
        em.pos = pos;
        em.vel = v;
        match occl {
            Some(o) => {
                em.occl = o;
                em.occl_age = 0.0;
            }
            None => em.occl_age += dt,
        }
        let s = sp::spatialize(&l, v, &em.falloff, em.volume, em.occl, &path, 0.8);
        em.via = path.via;
        em.muffled = path.muffled;
        if changed(&s, &em.last) {
            em.last = s;
            let c = Cmd::Update(id, s);
            e.audio.send(c);
        }
    }
    for id in stop {
        e.audio.send(Cmd::Stop(id));
        e.audio.emitters.remove(&id);
    }
}

/// Voice events from the mixer: dialogue lines starting and ending, voices finishing.
fn drain_events(e: &mut Engine) {
    if let Some(rx) = &e.audio.trash_rx {
        rx.try_iter().for_each(drop);
    }
    let Some(rx) = e.audio.ev_rx.clone() else { return };
    let now = e.time;
    for ev in rx.try_iter() {
        let (id, status, gone) = match ev {
            Event::Started(id) => (id, "playing", false),
            Event::Queued(id) => (id, "queued", false),
            Event::Ended(id) => (id, "finished", true),
            Event::Interrupted(id) => (id, "interrupted", true),
            Event::Dropped(id) => (id, "dropped", true),
        };
        if gone {
            e.audio.emitters.remove(&id);
        }
        if let Some(l) = e.audio.lines.get_mut(&id) {
            l.status = status;
            if gone {
                l.finished_at = Some(now);
            }
        }
    }
    // forget lines that ended a while ago
    e.audio.lines.retain(|_, l| l.finished_at.is_none_or(|t| now - t < 120.0));
}

/// Called once per simulated frame.
pub fn tick(e: &mut Engine, dt: f32) {
    if e.audio.tx.is_none() {
        return;
    }
    drain_events(e);
    let t = crate::perf::Stopwatch::new();
    // surroundings, a few times a second
    e.audio.env_timer -= dt;
    if e.audio.env_timer <= 0.0 {
        e.audio.env_timer = 0.4;
        sample_surroundings(e);
        audio_world::surroundings(e);
    }
    e.perf.cpu("sound: around", t.ms());
    let t = crate::perf::Stopwatch::new();
    update_emitters(e, dt);
    e.perf.cpu("sound: voices", t.ms());

    let t = crate::perf::Stopwatch::new();
    audio_world::tick(e, dt);
    e.perf.cpu("sound: steps", t.ms());
    let s = &e.settings;
    let mv = e.audio.mix.volume;
    let vols = [s.volume_ambience, s.volume_effects, s.volume_music, s.volume_ui, s.volume_dialogue, s.volume_vehicles];
    let params = audio_world::ambience(e, std::array::from_fn(|b| (vols[b] * s.volume * mv[b]).clamp(0.0, 2.0)));
    let headphones = s.headphones;
    if headphones != e.audio.headphones_sent {
        e.audio.headphones_sent = headphones;
        e.audio.send(Cmd::Headphones(headphones));
    }
    if params != e.audio.last_params {
        e.audio.last_params = params;
        e.audio.send(Cmd::Params(params));
    }
    if e.audio.mix_sent != Some(e.audio.mix) {
        let m = e.audio.mix;
        e.audio.mix_sent = Some(m);
        e.audio.send(Cmd::Mix(m.params));
        e.audio.send(Cmd::DialogueMax(m.max_dialogue));
    }
    update_reverb(e);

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
            let surface = if p.in_water { Surface::Water } else { e.audio.surface_override.unwrap_or(e.audio.surface) };
            let gain = (0.25 + horiz / 12.0).min(0.6) * if horiz > 4.5 { 1.2 } else { 1.0 };
            e.audio.foot = !e.audio.foot;
            let side = if e.audio.foot { -0.1 } else { 0.1 };
            let name = format!("footstep:{}:{}", surface.name(), e.audio.player_shoe.name());
            cmds.push(effect(Sound::Footstep { surface, shoe: e.audio.player_shoe }, gain, side, &name));
        }
    } else if !p.on_ground {
        e.audio.stride = 0.6;
    }
    if walking && p.on_ground && !e.audio.was_on_ground && e.audio.prev_vy < -3.5 {
        let hit = ((-e.audio.prev_vy - 3.5) / 10.0).clamp(0.0, 1.0);
        cmds.push(effect(Fx::Thud(75.0).into(), 0.25 + 0.6 * hit, 0.0, "land"));
        let surface = if p.in_water { Surface::Water } else { e.audio.surface_override.unwrap_or(e.audio.surface) };
        cmds.push(effect(Sound::Footstep { surface, shoe: e.audio.player_shoe }, 0.4 + 0.5 * hit, 0.0, "land"));
    }
    if p.swimming && horiz > 0.5 {
        e.audio.swim_timer -= dt;
        if e.audio.swim_timer <= 0.0 {
            e.audio.swim_timer = 0.9;
            cmds.push(effect(Sound::Footstep { surface: Surface::Water, shoe: Shoe::Barefoot }, 0.3, 0.0, "swim"));
        }
    }
    e.audio.was_on_ground = p.on_ground;
    e.audio.prev_vy = vy;
    e.audio.was_in_water = p.in_water;
    for c in cmds {
        e.audio.send(c);
    }

    // the engine's events, placed where they happen
    let since = e.audio.last_seq;
    e.audio.last_seq = e.agent.next_seq();
    let mut breaks = 0;
    for (kind, data) in e.agent.events_from(since) {
        // a house coming down is many breaks at once: the first few of a frame say it
        if matches!(kind.as_str(), "entity_broken" | "entity_damaged" | "windows_broken") {
            breaks += 1;
            if breaks > 5 {
                continue;
            }
        }
        audio_world::event(e, &kind, &data);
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
    let t = crate::perf::Stopwatch::new();
    anim_sounds(e);
    vehicle_engines(e);
    e.perf.cpu("sound: engines", t.ms());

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

/// Biome, forest, water, the ground surface and what the player stands on.
fn sample_surroundings(e: &mut Engine) {
    let me = e.player_local();
    let (x, z) = (me.x as f32, me.z as f32);
    let here = e.query_point(x, z);
    e.audio.biome = here["biome"].as_str().unwrap_or("").to_string();
    let mut forest = here["forest_density"].as_f64().unwrap_or(0.0) as f32;
    let mut wet = here["underwater"].as_bool().unwrap_or(false) as i32;
    for (dx, dz) in [(30.0, 0.0), (-30.0, 0.0), (0.0, 30.0), (0.0, -30.0)] {
        let v = e.query_point(x + dx, z + dz);
        forest += v["forest_density"].as_f64().unwrap_or(0.0) as f32;
        wet += v["underwater"].as_bool().unwrap_or(false) as i32;
    }
    e.audio.forest = (forest / 5.0).clamp(0.0, 1.0);
    e.audio.water = wet as f32 / 5.0;
    let slope = here["slope_deg"].as_f64().unwrap_or(0.0) as f32;
    let local_forest = here["forest_density"].as_f64().unwrap_or(0.0) as f32;
    e.audio.surface = if on_road(e, me) { street_surface(e) } else { surface_for(&e.audio.biome, slope, local_forest, e.settings.season, e.snow_on_ground()) };
    // standing on an entity (a floor, a deck, a bridge)?
    e.audio.standing_on = None;
    let ground = here["height"].as_f64().unwrap_or(me.y);
    if me.y > ground + 0.15 {
        let c = e.scripts.ctx.borrow();
        let mut best: Option<(f64, u32, Option<Surface>)> = None;
        for ent in solid_near(&c.entities, me, |_| 50.0) {
            let Some(o) = obstacle_of(e, ent).or_else(|| {
                // thin floors and decks count here even though they do not block sound
                if !ent.collider || ent.mesh.starts_with("tree:") {
                    return None;
                }
                let c = entity_pos(e, ent)?;
                let q = ent.rotation_quat();
                Some(Obstacle { center: c, half: DVec3::new(ent.scale[0] as f64, ent.scale[1] as f64, ent.scale[2] as f64) * 0.5, rot: DQuat::from_xyzw(q.x as f64, q.y as f64, q.z as f64, q.w as f64) })
            }) else {
                continue;
            };
            let local = o.rot.inverse() * (me - o.center);
            if local.x.abs() <= o.half.x + 0.2 && local.z.abs() <= o.half.z + 0.2 {
                let gap = (local.y - o.half.y).abs();
                if gap < 0.45 && best.as_ref().is_none_or(|b| gap < b.0) {
                    best = Some((gap, ent.id, entity_surface(ent)));
                }
            }
        }
        if let Some((_, id, s)) = best {
            e.audio.standing_on = Some(id);
            e.audio.surface = s.unwrap_or(Surface::Concrete);
        }
    }
}

/// The space the listener is in decides the reverb (zones first, else the outdoors around).
fn update_reverb(e: &mut Engine) {
    e.audio.outdoor = sp::outdoor_preset(e.audio.forest, e.audio.tall_neighbours, e.player.head_under_water);
    let outside = audio_reverb::preset(e.audio.outdoor).unwrap_or_default();
    let (mut r, z) = sp::reverb_at(&e.audio.zones, e.audio.listener.pos, outside);
    if e.player.head_under_water {
        r = audio_reverb::preset("underwater").unwrap_or(r);
    }
    e.audio.zone_now = z;
    let differs = e.audio.reverb_sent.is_none_or(|s| (s.decay - r.decay).abs() > 0.01 || (s.wet - r.wet).abs() > 0.005 || (s.size - r.size).abs() > 0.01 || (s.damping - r.damping).abs() > 0.01 || (s.predelay - r.predelay).abs() > 0.002);
    if differs {
        e.audio.reverb_sent = Some(r);
        e.audio.send(Cmd::Reverb(r));
    }
}

// ------------------------------------------------------------------ animation sounds

/// Play the sounds of animation markers the clips passed this frame.
fn anim_sounds(e: &mut Engine) {
    if e.audio.anim_by_entity.is_empty() && e.audio.anim_by_clip.is_empty() {
        if !e.audio.anim_last.is_empty() {
            e.audio.anim_last.clear();
        }
        return;
    }
    let mut fire: Vec<(u32, Marker)> = vec![];
    let ids: Vec<(u32, String)> = e.anims.inst.iter().map(|(id, i)| (*id, i.mesh.clone())).collect();
    for (id, mesh) in ids {
        let by_ent = e.audio.anim_by_entity.contains_key(&id);
        if !by_ent && e.audio.anim_by_clip.is_empty() {
            continue;
        }
        let Some(Ok(model)) = e.anims.models.get(&mesh).cloned() else { continue };
        let st = e.anims.state(id, &model);
        let (Some(clip), Some(t), dur) = (st["clip"].as_str(), st["time"].as_f64(), st["seconds"].as_f64().unwrap_or(0.0)) else {
            e.audio.anim_last.remove(&id);
            continue;
        };
        let (t, dur) = (t as f32, dur as f32);
        let markers = match e.audio.anim_by_entity.get(&id) {
            Some(m) => m.clone(),
            None => match e.audio.anim_by_clip.get(clip) {
                Some(m) => m.clone(),
                None => continue,
            },
        };
        let prev = e.audio.anim_last.insert(id, (clip.to_string(), t));
        let Some((pclip, pt)) = prev else { continue };
        if pclip != clip {
            continue;
        }
        for m in markers {
            let crossed = if t >= pt { m.time > pt && m.time <= t } else { m.time > pt && m.time <= dur.max(pt) || m.time <= t };
            if crossed && t != pt {
                fire.push((id, m));
            }
        }
    }
    for (id, m) in fire {
        let surface = m.surface.or_else(|| {
            let c = e.scripts.ctx.borrow();
            let ent = c.entity(id)?;
            let p = entity_pos(e, ent)?;
            drop(c);
            Some(changed_surface(e, p))
        });
        let mut p = json!({"sound": m.sound, "entity": id, "volume": m.volume});
        if let Some(s) = surface {
            p["surface"] = json!(s.name());
        }
        if let Some(s) = m.shoe {
            p["shoe"] = json!(s.name());
        }
        if let Err(err) = play_sound(e, &p) {
            e.console.print(format!("animation sound: {err}"));
        }
    }
}

// ------------------------------------------------------------------ vehicle engines

/// A cylinder layout for a vehicle model, from its name (games can set one with vehicle_sound).
fn guess_profile(name: &str) -> Profile {
    let n = name.to_ascii_lowercase();
    let has = |k: &[&str]| k.iter().any(|w| n.contains(w));
    let layout = if has(&["electric", "tesla", " ev", "_ev", "eletric"]) {
        "electric"
    } else if has(&["v12", "lambo", "ferrari"]) {
        "v12"
    } else if has(&["v8", "muscle", "truck", "pickup", "moonhawk", "barstow", "burnside", "dseries", "d_series", "gavril", "roamer", "bluebuck"]) {
        "v8"
    } else if has(&["v6", "sedan", "van"]) {
        "v6"
    } else if has(&["flat6", "boxer", "porsche", "bolide", "civetta", "scintilla"]) {
        "flat6"
    } else {
        "inline4"
    };
    Profile::parse(layout).unwrap_or(Profile::of(crate::audio_engine_synth::Layout::Inline4))
}

fn start_engine_voice(e: &mut Engine, profile: Profile, rpm: f32, load: f32, anchor: Anchor, volume: f32) -> u64 {
    let mut play = Play::new(Sound::Engine { profile, rpm, load }, 1.0, 0.0, dsp::BUS_VEHICLES, &format!("engine:{}", profile.name()));
    play.looping = true;
    place(e, play, anchor, Falloff::ENGINE, volume)
}

/// One engine voice per vehicle near the listener, fed its rpm, throttle and gear changes.
fn vehicle_engines(e: &mut Engine) {
    let lis = e.audio.listener.pos;
    let now = e.time;
    let wet = e.settings.rain.max(e.rain_after).clamp(0.0, 1.0);
    let list: Vec<(u32, String, f32, f32, i32, DVec3, Road)> = e
        .vehicles
        .list
        .iter()
        .filter(|v| v.body == e.frame_body)
        .map(|v| {
            let a = &v.sim.drivetrain.applied;
            let down = v.sim.wheels.iter().filter(|w| w.contacts > 0);
            let slip = down.clone().map(|w| w.slip.abs()).fold(0.0, f64::max) as f32;
            let road = Road { speed: if down.count() > 0 { v.sim.com_v.length() as f32 } else { 0.0 }, slip, hard: e.audio.heard.ground.get(&v.id).copied().unwrap_or(1.0), wet };
            (v.id, format!("{} {}", v.model, v.name), a.rpm as f32, a.load as f32, a.gear, v.sim.com, road)
        })
        .collect();
    let mut keep = vec![];
    for (id, name, rpm, thr, gear, pos, road) in list {
        if (pos - lis).length() > Falloff::ENGINE.max as f64 + 20.0 {
            continue;
        }
        keep.push(id);
        let (rpm, thr) = e.audio.vehicle_manual.get(&id).copied().unwrap_or((rpm, thr));
        let profile = e.audio.vehicle_profiles.get(&id).copied().unwrap_or_else(|| guess_profile(&name));
        let fresh = match e.audio.vehicle_voices.get(&id) {
            Some(v) if v.profile == profile => None,
            Some(v) => Some(Some(v.handle)),
            None => Some(None),
        };
        if let Some(old) = fresh {
            if let Some(h) = old {
                e.audio.send(Cmd::Stop(h));
                e.audio.emitters.remove(&h);
            }
            let h = start_engine_voice(e, profile, rpm, thr, Anchor::Vehicle(id), 1.0);
            e.audio.vehicle_voices.insert(id, EngineVoice { handle: h, profile, gear, fed: now });
        }
        let v = e.audio.vehicle_voices.get_mut(&id).expect("voice");
        let shift = v.gear != gear && gear != 0 && v.gear != 0;
        v.gear = gear;
        v.fed = now;
        let h = v.handle;
        e.audio.send(Cmd::Engine { id: h, rpm, load: thr, shift });
        e.audio.send(Cmd::Road(h, road));
    }
    let gone: Vec<u32> = e.audio.vehicle_voices.keys().filter(|k| !keep.contains(k)).copied().collect();
    for id in gone {
        if let Some(v) = e.audio.vehicle_voices.remove(&id) {
            e.audio.send(Cmd::Stop(v.handle));
            e.audio.emitters.remove(&v.handle);
        }
    }
    // API engines that are no longer fed
    let stale: Vec<u32> = e.audio.api_engines.iter().filter(|(_, v)| now - v.fed > 1.0).map(|(k, _)| *k).collect();
    for k in stale {
        stop_engine_sound(e, k);
    }
}

#[allow(dead_code)] // public API (games, cinematics); the tools drive engines through vehicle_sound
/// Rust API: run (or keep running) an engine sound for `key` (any number the caller owns) at
/// `position` (site frame) moving at `velocity`, with this frame's `rpm` and `load` (0..1).
/// Call it every frame; it stops by itself a second after the last call, or with
/// `stop_engine_sound`. `profile`: inline4, v6, v8, flat6, v12 or electric. Returns the voice handle.
pub fn set_engine_sound(e: &mut Engine, key: u32, position: DVec3, velocity: DVec3, rpm: f32, load: f32, profile: &str) -> Result<u64, String> {
    let profile = Profile::parse(profile).ok_or_else(|| format!("unknown engine profile '{profile}': use one of {}", crate::audio_engine_synth::PROFILES.join(", ")))?;
    if e.audio.tx.is_none() {
        return Err("sound is off in this engine".into());
    }
    let now = e.time;
    let handle = match e.audio.api_engines.get(&key) {
        Some(v) if v.profile == profile => v.handle,
        other => {
            if let Some(v) = other {
                let h = v.handle;
                e.audio.send(Cmd::Stop(h));
                e.audio.emitters.remove(&h);
            }
            let h = start_engine_voice(e, profile, rpm, load, Anchor::Fixed(position), 1.0);
            e.audio.api_engines.insert(key, EngineVoice { handle: h, profile, gear: 0, fed: now });
            h
        }
    };
    if let Some(v) = e.audio.api_engines.get_mut(&key) {
        v.fed = now;
    }
    if let Some(em) = e.audio.emitters.get_mut(&handle) {
        em.anchor = Anchor::Fixed(position);
        em.vel = velocity;
        em.prev = None;
    }
    e.audio.send(Cmd::Engine { id: handle, rpm, load, shift: false });
    Ok(handle)
}

/// Rust API: stop the engine sound started with `set_engine_sound(key, ...)`.
pub fn stop_engine_sound(e: &mut Engine, key: u32) {
    if let Some(v) = e.audio.api_engines.remove(&key) {
        e.audio.send(Cmd::Stop(v.handle));
        e.audio.emitters.remove(&v.handle);
    }
}

// ------------------------------------------------------------------ dialogue

/// Where the samples of a dialogue line come from.
#[derive(Clone, Debug)]
pub enum DialogueSource {
    /// mono, 48 kHz
    Buffer(Arc<Vec<f32>>),
    /// a .wav file (any rate, mono or stereo)
    Wav(String),
}

/// A line of dialogue to play: see `play_dialogue`.
#[derive(Clone, Debug)]
pub struct DialogueRequest {
    pub source: DialogueSource,
    pub speaker: String,
    /// 0..10: a higher line cuts (or waits for) a lower one
    pub priority: u8,
    /// placed in the world (site frame), or carried by an entity; neither = in the listener's head
    pub position: Option<[f64; 3]>,
    pub entity: Option<u32>,
    pub policy: Policy,
    pub volume: f32,
}

#[allow(dead_code)] // public API for the cinematic director and games
impl DialogueRequest {
    /// A line from a mono 48 kHz buffer, priority 5, interrupting lower lines.
    pub fn buffer(samples: Arc<Vec<f32>>, speaker: &str, priority: u8) -> Self {
        DialogueRequest { source: DialogueSource::Buffer(samples), speaker: speaker.to_string(), priority, position: None, entity: None, policy: Policy::Interrupt, volume: 1.0 }
    }
    /// A line from a .wav file.
    pub fn wav(path: &str, speaker: &str, priority: u8) -> Self {
        DialogueRequest { source: DialogueSource::Wav(path.to_string()), speaker: speaker.to_string(), priority, position: None, entity: None, policy: Policy::Interrupt, volume: 1.0 }
    }
}

/// Rust API: play a dialogue line on the dialogue bus. Music, ambience, effects and vehicles
/// duck while it plays; at most `max_dialogue` lines play at once; one speaker says one line at
/// a time; a line that cannot play at once follows its `policy`. Returns a handle for
/// `dialogue_playing`, `dialogue_status` and `stop_dialogue`.
///
/// With sound off (headless with `--no-audio`, unit tests) the line still "plays" silently for
/// its length on the simulation clock, so sequencing code works the same.
pub fn play_dialogue(e: &mut Engine, req: DialogueRequest) -> Result<u64, String> {
    let (data, channels, rate) = match &req.source {
        DialogueSource::Buffer(b) => (b.clone(), 1usize, 48_000.0f32),
        DialogueSource::Wav(p) => load_wav(e, p)?,
    };
    let seconds = data.len() as f64 / channels.max(1) as f64 / rate.max(1.0) as f64;
    let priority = req.priority.min(10);
    let id = e.audio.new_id();
    let now = e.time;
    e.audio.lines.insert(id, Line { status: if e.audio.tx.is_some() { "pending" } else { "playing" }, speaker: req.speaker.clone(), priority, policy: req.policy, end_time: now + seconds, finished_at: None, entity: req.entity });
    if e.audio.tx.is_none() {
        return Ok(id);
    }
    let mut play = Play::new(Sound::Sample { data, channels, rate }, req.volume, 0.0, dsp::BUS_DIALOGUE, &format!("dialogue:{}", req.speaker));
    play.id = id;
    play.send = 0.12;
    play.dialogue = Some(DialogueTag { priority, speaker: req.speaker.clone(), policy: req.policy });
    let anchor = match (req.entity, req.position) {
        (Some(ent), _) => Some(Anchor::Entity(ent)),
        (None, Some(p)) => Some(Anchor::Fixed(DVec3::from_array(p))),
        _ => None,
    };
    match anchor {
        Some(a) => {
            place(e, play, a, Falloff::VOICE, req.volume);
        }
        None => e.audio.send(Cmd::Play(play)),
    }
    Ok(id)
}

#[allow(dead_code)] // public API for the cinematic director and games
/// Rust API: is this dialogue line still pending, queued or playing?
pub fn dialogue_playing(e: &Engine, handle: u64) -> bool {
    match e.audio.lines.get(&handle) {
        None => false,
        Some(l) if e.audio.tx.is_none() => l.status == "playing" && e.time < l.end_time,
        Some(l) => matches!(l.status, "pending" | "queued" | "playing"),
    }
}

/// Rust API: pending, queued, playing, finished, interrupted, dropped or stopped (None: unknown handle).
pub fn dialogue_status(e: &Engine, handle: u64) -> Option<&'static str> {
    let l = e.audio.lines.get(&handle)?;
    if e.audio.tx.is_none() && l.status == "playing" && e.time >= l.end_time {
        return Some("finished");
    }
    Some(l.status)
}

/// Lines being spoken now: (speaker, entity that says it). Characters look at whoever speaks (interact/).
pub fn speaking(e: &Engine) -> Vec<(String, Option<u32>)> {
    e.audio.lines.iter().filter(|(id, _)| dialogue_status(e, **id) == Some("playing")).map(|(_, l)| (l.speaker.clone(), l.entity)).collect()
}

/// Rust API: stop a dialogue line (or take it off the queue).
pub fn stop_dialogue(e: &mut Engine, handle: u64) {
    e.audio.send(Cmd::Stop(handle));
    let now = e.time;
    if let Some(l) = e.audio.lines.get_mut(&handle)
        && matches!(l.status, "pending" | "queued" | "playing")
    {
        l.status = "stopped";
        l.finished_at = Some(now);
    }
}

/// A stand-in voice for testing dialogue without recordings: syllables of vowel formants
/// over a gliding pitch, mono 48 kHz.
pub fn babble(seconds: f32, seed: u32, pitch_hz: f32) -> Vec<f32> {
    let sr = 48_000.0f32;
    let n = (seconds.clamp(0.05, 60.0) * sr) as usize;
    let mut out = Vec::with_capacity(n);
    let mut rng = seed | 1;
    let mut rand = move || {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        rng as f32 / u32::MAX as f32
    };
    // (F1, F2) of a, e, i, o, u
    const VOWELS: [(f32, f32); 5] = [(730.0, 1090.0), (530.0, 1840.0), (270.0, 2290.0), (570.0, 840.0), (300.0, 870.0)];
    let mut phase = 0.0f32;
    let (mut f1, mut f2) = VOWELS[0];
    let mut syl_t = 0.0;
    let mut syl_len = 0.18;
    let mut target = VOWELS[0];
    let mut bp = [[0.0f32; 2]; 2];
    for i in 0..n {
        let t = i as f32 / sr;
        syl_t += 1.0 / sr;
        if syl_t >= syl_len {
            syl_t = 0.0;
            syl_len = 0.12 + 0.16 * rand();
            target = VOWELS[(rand() * 5.0) as usize % 5];
            if rand() < 0.12 {
                syl_len += 0.15; // a pause between words
            }
        }
        f1 += (target.0 - f1) * 0.002;
        f2 += (target.1 - f2) * 0.002;
        let f0 = pitch_hz * (1.0 + 0.08 * (t * 1.3).sin() - 0.05 * (t / seconds.max(0.1)));
        phase = (phase + f0 / sr).fract();
        let glottal = (1.0 - 2.0 * phase) + (rand() - 0.5) * 0.15;
        let u = syl_t / syl_len;
        let env = if syl_len > 0.3 && u > 0.6 { 0.0 } else { (u * 8.0).min(1.0) * ((1.0 - u) * 5.0).clamp(0.0, 1.0) };
        let mut y = 0.0;
        // two formants: Chamberlin state-variable band-passes (low, band)
        for (k, (fc, q)) in [(f1, 5.0f32), (f2, 8.0)].iter().enumerate() {
            let f = 2.0 * (std::f32::consts::PI * fc / sr).sin();
            let [low, band] = &mut bp[k];
            *low += f * *band;
            let high = glottal - *low - *band / q;
            *band += f * high;
            y += *band * if k == 0 { 1.0 } else { 0.6 };
        }
        out.push((y * env * 0.5).clamp(-1.0, 1.0));
    }
    out
}

// ------------------------------------------------------------------ files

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
    if !(1_000..=768_000).contains(&spec.sample_rate) {
        return Err(format!("sound '{path}' has an impossible sample rate ({} Hz)", spec.sample_rate));
    }
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => // (one NaN would stay in the reverb and the filters for good)
        r.samples::<f32>().map(|s| s.map(|v| if v.is_finite() { v.clamp(-8.0, 8.0) } else { 0.0 })).collect::<Result<_, _>>().map_err(|e| e.to_string())?,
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

fn sound_off() -> String {
    "sound is off in this engine".into()
}

fn v3(p: &Value, key: &str) -> Result<Option<DVec3>, String> {
    match p.get(key).and_then(|v| v.as_array()) {
        None => Ok(None),
        Some(a) => {
            let v: Vec<f64> = a.iter().filter_map(|x| x.as_f64()).collect();
            if v.len() != 3 {
                return Err(format!("{key} must be [x, y, z]"));
            }
            Ok(Some(DVec3::new(v[0], v[1], v[2])))
        }
    }
}

fn entity_exists(e: &Engine, id: u32) -> bool {
    e.scripts.ctx.borrow().entities.iter().any(|x| x.id == id)
}

/// An effect by its name, with what shapes it (weapon, material, size).
fn named_fx(name: &str, p: &Value) -> Result<Fx, String> {
    let one_of = |k: &str, list: &[&str]| format!("unknown {k}: use one of {}", list.join(", "));
    let size = p["size"].as_f64().map(|x| x as f32);
    Ok(match name {
        "gunshot" => match p["weapon"].as_str() {
            Some(w) => Fx::Gunshot(Gun::parse(w).ok_or_else(|| one_of("weapon", GUNS))?),
            None => Fx::Gunshot(Gun::Pistol),
        },
        "impact" => {
            let m = match p["material"].as_str() {
                Some(m) => Mat::parse(m).ok_or_else(|| one_of("material", MATS))?,
                None => Mat::Stone,
            };
            Fx::Impact(m, size.unwrap_or(0.6).clamp(0.02, 1.0))
        }
        "explosion" => Fx::Explosion(size.unwrap_or(1.0).clamp(0.2, 4.0)),
        "thunder" => Fx::Thunder(size.unwrap_or(1500.0).clamp(80.0, 20_000.0)),
        "glass_break" => Fx::GlassBreak(size.unwrap_or(0.7).clamp(0.1, 1.0)),
        "car_crash" => Fx::CarCrash(size.unwrap_or(0.7).clamp(0.05, 1.0)),
        "fire" => Fx::Fire(size.unwrap_or(0.6).clamp(0.05, 1.5)),
        "crowd" => Fx::Crowd(size.unwrap_or(0.6).clamp(0.0, 1.0), 0.2),
        "thud" => Fx::Thud(p["freq"].as_f64().unwrap_or(80.0) as f32),
        "chop" => Fx::Chop,
        "creak" => Fx::Creak,
        "crash" => Fx::Crash,
        "splash" => Fx::Splash(size.unwrap_or(0.6).clamp(0.1, 1.0)),
        n => fx::named(n).ok_or_else(|| format!("unknown sound '{n}': use one of {} or a .wav file path", dsp::procedural().join(", ")))?,
    })
}

fn play_sound(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if e.audio.tx.is_none() {
        return Err(sound_off());
    }
    let name = p["sound"].as_str().ok_or("sound required")?;
    let entity = p["entity"].as_u64().map(|x| x as u32);
    if let Some(id) = entity
        && !entity_exists(e, id)
    {
        return Err(format!("no entity {id}"));
    }
    let surface = match p["surface"].as_str() {
        Some(s) => Surface::parse(s).ok_or_else(|| format!("unknown surface '{s}': use one of {}", SURFACES.join(", ")))?,
        None => e.audio.surface_override.unwrap_or(e.audio.surface),
    };
    let shoe = match p["shoe"].as_str() {
        Some(s) => Shoe::parse(s).ok_or_else(|| format!("unknown shoe '{s}': use one of {}", SHOES.join(", ")))?,
        None => entity
            .and_then(|id| e.scripts.ctx.borrow().entity(id).and_then(|x| x.data.get("shoe").and_then(|s| s.as_str()).and_then(Shoe::parse)))
            .unwrap_or(e.audio.player_shoe),
    };
    let sound = match name {
        "footstep" => Sound::Footstep { surface, shoe },
        "tone" => Sound::Tone { freq: p["freq"].as_f64().unwrap_or(660.0) as f32, seconds: p["seconds"].as_f64().unwrap_or(0.4).clamp(0.02, 10.0) as f32 },
        path if path.to_ascii_lowercase().ends_with(".wav") => {
            let (data, channels, rate) = load_wav(e, path)?;
            Sound::Sample { data, channels, rate }
        }
        other => Sound::Fx { fx: named_fx(other, p)?, seconds: p["seconds"].as_f64().unwrap_or(0.0).clamp(0.0, 3600.0) as f32 },
    };
    let label = if name == "footstep" { format!("footstep:{}:{}", surface.name(), shoe.name()) } else { name.to_string() };
    let bus_name = p["bus"].as_str().unwrap_or("effects");
    let bus = dsp::bus_index(bus_name).ok_or_else(|| format!("unknown bus '{bus_name}': use one of {}", dsp::BUSES.join(", ")))?;
    let volume = p["volume"].as_f64().unwrap_or(1.0) as f32;
    let mut play = Play::new(sound, volume, p["pan"].as_f64().unwrap_or(0.0) as f32, bus, &label);
    play.pitch = p["pitch"].as_f64().unwrap_or(1.0) as f32;
    play.looping = p["loop"].as_bool().unwrap_or(false);
    if let (Some(at), Sound::Fx { fx, .. }) = (v3(p, "position")?, &play.sound)
        && entity.is_none()
        && !fx.is_loop()
    {
        play.delay = ((at - e.audio.listener.pos).length() / sp::SPEED_OF_SOUND) as f32;
    }
    let base = match &play.sound {
        Sound::Footstep { .. } => Falloff::FOOTSTEP,
        Sound::Fx { fx, .. } => {
            // as far as the real thing carries
            let (min, max) = fx.reach();
            Falloff { min, max, rolloff: 1.0 }
        }
        _ => Falloff::EFFECT,
    };
    let falloff = Falloff::from_json(p, base);
    let anchor = match (entity, v3(p, "position")?) {
        (Some(id), _) => Some(Anchor::Entity(id)),
        (None, Some(pos)) => Some(Anchor::Fixed(pos)),
        _ => None,
    };
    match anchor {
        Some(a) => {
            let id = place(e, play, a, falloff, volume);
            let s = e.audio.emitters.get(&id).map(|m| m.last).unwrap_or_default();
            Ok(json!({"playing": label, "id": id, "gain": (s.gain * 1000.0).round() / 1000.0, "pan": (s.pan * 100.0).round() / 100.0, "lowpass": s.lowpass.round(), "rate": (s.rate * 1000.0).round() / 1000.0}))
        }
        None => {
            let id = e.audio.new_id();
            play.id = id;
            play.send = if bus == dsp::BUS_UI { 0.0 } else { 0.25 };
            let (g, pan) = (play.gain, play.pan);
            e.audio.send(Cmd::Play(play));
            Ok(json!({"playing": label, "id": id, "gain": (g * 1000.0).round() / 1000.0, "pan": (pan * 100.0).round() / 100.0}))
        }
    }
}

fn r3(x: f32) -> f32 {
    (x * 1000.0).round() / 1000.0
}

fn mix_json(e: &Engine) -> Value {
    let m = &e.audio.meters;
    let s = &e.settings;
    let vols = [s.volume_ambience, s.volume_effects, s.volume_music, s.volume_ui, s.volume_dialogue, s.volume_vehicles];
    let mx = &e.audio.mix;
    let mut buses = serde_json::Map::new();
    for (i, name) in dsp::BUSES.iter().enumerate() {
        let (peak, rms) = m.read(i);
        let duck: serde_json::Map<String, Value> = (0..NBUS).filter(|t| mx.params.duck[i][*t] > 0.0).map(|t| (dsp::BUSES[t].to_string(), json!(mx.params.duck[i][t]))).collect();
        buses.insert(
            name.to_string(),
            json!({
                "volume": vols[i], "mix_volume": mx.volume[i], "mute": mx.params.mute[i], "solo": mx.params.solo[i],
                "lowpass": mx.params.lowpass[i], "ducks": duck, "ducked_db": r3(dsp::load(&m.duck_db[i])),
                "peak": r3(peak), "rms": (rms * 10000.0).round() / 10000.0,
            }),
        );
    }
    let (rp, rr) = m.read(dsp::METER_REVERB);
    buses.insert("reverb".into(), json!({"peak": r3(rp), "rms": (rr * 10000.0).round() / 10000.0}));
    json!({"buses": buses, "attack": mx.params.attack, "release": mx.params.release, "max_dialogue": mx.max_dialogue, "master_volume": s.volume})
}

fn music_json(e: &Engine) -> Value {
    let m = &e.audio.meters;
    let mm = &e.audio.music;
    let g = |i: usize| dsp::load(&m.music[i]);
    let live = e.audio.tx.is_some();
    json!({
        "on": mm.on, "state": music::STATES[mm.state], "intensity": mm.intensity, "volume": mm.volume,
        "key": music::NOTE_NAMES[mm.key.rem_euclid(12) as usize], "mode": if music::state_def(mm.state).minor { "minor" } else { "major" },
        "tempo": if mm.tempo > 0.0 { mm.tempo } else { music::state_def(mm.state).bpm },
        "playing_state": if live { json!(music::STATES[(g(1) as usize).min(music::STATES.len() - 1)]) } else { Value::Null },
        "bar": g(2) as u64, "beat": g(3) as u64 + 1,
        "layers": {"pad": r3(g(5)), "bass": r3(g(6)), "percussion": r3(g(7)), "arp": r3(g(8))},
        "stems": music::LAYERS.iter().zip(mm.stems.iter()).filter_map(|(l, s)| s.as_ref().map(|s| (l.to_string(), json!(s)))).collect::<serde_json::Map<_, _>>(),
        "level": r3(e.audio.meters.read(dsp::BUS_MUSIC).1),
    })
}

pub fn state(e: &Engine) -> Value {
    let m = &e.audio.meters;
    let s = &e.settings;
    let (peak, rms) = m.read(dsp::METER_MASTER);
    let a = e.audio.last_params;
    let playing: Vec<String> = m.playing.lock().map(|l| l.iter().map(|n| n.as_str().to_string()).collect()).unwrap_or_default();
    let l = e.audio.listener;
    let mut placed: Vec<(f64, Value)> = e
        .audio
        .emitters
        .iter()
        .map(|(id, em)| {
            let d = (em.pos - l.pos).length();
            (
                d,
                json!({
                    "id": id, "sound": em.name, "distance": (d * 10.0).round() / 10.0, "gain": r3(em.last.gain), "pan": (em.last.pan * 100.0).round() / 100.0,
                    "doppler": r3(em.last.rate), "lowpass": em.last.lowpass.round(), "occluded": em.occl.0 < 0.99, "via": em.via, "muffled": em.muffled,
                    "speed": ((em.vel.length() * 10.0).round() / 10.0),
                }),
            )
        })
        .collect();
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let rv: Vec<f32> = m.reverb.iter().map(dsp::load).collect();
    let zone = e.audio.zone_now.and_then(|i| e.audio.zones.get(i));
    let mut lines: Vec<(&u64, &Line)> = e.audio.lines.iter().collect();
    lines.sort_by_key(|(id, _)| std::cmp::Reverse(**id));
    let mix = mix_json(e);
    json!({
        "output": e.audio.output, "device": e.audio.device, "sample_rate": e.audio.sample_rate,
        "volume": s.volume, "master": {"peak": r3(peak), "rms": (rms * 10000.0).round() / 10000.0},
        "buses": mix["buses"], "voices": m.voices.load(Ordering::Relaxed), "playing": playing,
        "limiter_db": r3(dsp::load(&m.limit_db)), "mixer_load": r3(dsp::load(&m.cpu)),
        "ambience": {"wind": a.wind, "forest": a.forest, "water": a.water, "surf": r3(a.surf), "stream": r3(a.stream), "rain": a.rain, "snow": a.snow, "roof": r3(a.roof), "indoors": r3(a.indoors), "birds": a.birds, "gulls": r3(a.gulls), "insects": a.insects, "cicadas": r3(a.cicadas), "frogs": r3(a.frogs), "town": r3(a.town), "temperature": r3(a.temp), "underwater": a.underwater},
        "listener": {"biome": e.audio.biome, "surface": e.audio.surface_override.unwrap_or(e.audio.surface).name(), "shoe": e.audio.player_shoe.name(), "standing_on": e.audio.standing_on,
                     "zone": zone.map(|z| z.name.clone()), "outdoor": e.audio.outdoor, "speed": (l.vel.length() * 10.0).round() / 10.0},
        "reverb": {"preset": zone.map(|z| z.preset.clone()).unwrap_or_else(|| e.audio.outdoor.to_string()), "decay": r3(rv[0]), "size": r3(rv[1]), "damping": r3(rv[2]), "wet": r3(rv[3]), "predelay": r3(rv[4])},
        "placed": placed.into_iter().take(24).map(|x| x.1).collect::<Vec<_>>(),
        "dialogue": {
            "active": m.dialogue_active.load(Ordering::Relaxed), "queued": m.dialogue_queued.load(Ordering::Relaxed),
            "lines": lines.iter().take(12).map(|(id, l)| json!({"id": id, "speaker": l.speaker, "priority": l.priority, "policy": l.policy.name(), "status": dialogue_status(e, **id)})).collect::<Vec<_>>(),
        },
        "music": music_json(e),
        "engines": e.audio.vehicle_voices.iter().map(|(id, v)| json!({"vehicle": id, "profile": v.profile.name(), "id": v.handle})).chain(e.audio.test_engine.iter().map(|(h, p)| json!({"vehicle": Value::Null, "profile": p.name(), "id": h}))).collect::<Vec<_>>(),
        "recording": e.audio.pending_capture.as_ref().map(|(p, s)| json!({"path": p.display().to_string(), "seconds": s})),
    })
}

fn set_mix(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut m = e.audio.mix;
    if let Some(name) = p["bus"].as_str() {
        let b = dsp::bus_index(name).ok_or_else(|| format!("unknown bus '{name}': use one of {}", dsp::BUSES.join(", ")))?;
        if let Some(v) = p["volume"].as_f64() {
            m.volume[b] = v as f32;
        }
        if let Some(v) = p["mute"].as_bool() {
            m.params.mute[b] = v;
        }
        if let Some(v) = p["solo"].as_bool() {
            m.params.solo[b] = v;
        }
        if let Some(v) = p["lowpass"].as_f64() {
            m.params.lowpass[b] = (v as f32).clamp(50.0, 20_000.0);
        }
        if let Some(d) = p["duck"].as_object() {
            for (t, db) in d {
                let ti = dsp::bus_index(t).ok_or_else(|| format!("duck: unknown bus '{t}'"))?;
                let db = db.as_f64().ok_or_else(|| format!("duck.{t} must be a number of dB"))?;
                if ti == b {
                    return Err("a bus cannot duck itself".into());
                }
                m.params.duck[b][ti] = (db as f32).clamp(0.0, 60.0);
            }
        }
    } else if ["volume", "mute", "solo", "lowpass", "duck"].iter().any(|k| !p[*k].is_null()) {
        return Err("bus required with volume, mute, solo, lowpass or duck".into());
    }
    if let Some(v) = p["attack"].as_f64() {
        m.params.attack = v as f32;
    }
    if let Some(v) = p["release"].as_f64() {
        m.params.release = v as f32;
    }
    if let Some(v) = p["max_dialogue"].as_u64() {
        m.max_dialogue = v as usize;
    }
    if p["reset"].as_bool() == Some(true) {
        m = MixState::default();
    }
    e.audio.mix = m;
    Ok(mix_json(e))
}

fn set_music(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if e.audio.tx.is_none() {
        return Err(sound_off());
    }
    let mut cmds = vec![];
    if let Some(s) = p["state"].as_str() {
        if s == "off" || s == "stop" {
            e.audio.music.on = false;
            cmds.push(MusicCmd::On(false));
        } else {
            let i = music::STATES.iter().position(|x| *x == s).ok_or_else(|| format!("unknown music state '{s}': use one of {} or off", music::STATES.join(", ")))?;
            e.audio.music.state = i;
            cmds.push(MusicCmd::State(i));
            e.audio.music.on = true;
            cmds.push(MusicCmd::On(true));
        }
    }
    if let Some(x) = p["intensity"].as_f64() {
        e.audio.music.intensity = x as f32;
        cmds.push(MusicCmd::Intensity(x as f32));
        if p["state"].is_null() && !e.audio.music.on {
            e.audio.music.on = true;
            cmds.insert(0, MusicCmd::State(e.audio.music.state));
            cmds.push(MusicCmd::On(true));
        }
    }
    if let Some(t) = p["tempo"].as_f64() {
        e.audio.music.tempo = t as f32;
        cmds.push(MusicCmd::Tempo(t as f32));
    }
    if let Some(k) = p["key"].as_str() {
        let pc = music::parse_key(k).ok_or_else(|| format!("unknown key '{k}': a note name such as C, F#, Bb"))?;
        e.audio.music.key = pc;
        cmds.push(MusicCmd::Key(pc));
    }
    if let Some(v) = p["volume"].as_f64() {
        e.audio.music.volume = v as f32;
        cmds.push(MusicCmd::Volume(v as f32));
    }
    if let Some(stems) = p["stems"].as_object() {
        for (layer, path) in stems {
            let i = music::LAYERS.iter().position(|l| l == layer).ok_or_else(|| format!("unknown layer '{layer}': use one of {}", music::LAYERS.join(", ")))?;
            match path.as_str().filter(|s| !s.is_empty()) {
                Some(path) => {
                    let (data, channels, rate) = load_wav(e, path)?;
                    e.audio.music.stems[i] = Some(path.to_string());
                    cmds.push(MusicCmd::Stem(i, Some(Stem { data, channels, rate })));
                }
                None => {
                    e.audio.music.stems[i] = None;
                    cmds.push(MusicCmd::Stem(i, None));
                }
            }
        }
    }
    for c in cmds {
        e.audio.send(Cmd::Music(c));
    }
    Ok(music_json(e))
}

fn define_zone(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let z = Zone::from_json(p)?;
    let j = z.to_json();
    match e.audio.zones.iter_mut().find(|x| x.name == z.name) {
        Some(old) => *old = z,
        None => {
            if e.audio.zones.len() >= 256 {
                return Err("at most 256 acoustic zones".into());
            }
            e.audio.zones.push(z);
        }
    }
    e.audio.reverb_sent = None;
    Ok(j)
}

fn set_portal(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let zn = p["zone"].as_str().ok_or("zone required")?;
    let z = e.audio.zones.iter_mut().find(|z| z.name == zn).ok_or_else(|| format!("no acoustic zone '{zn}'"))?;
    let open = p["open"].as_bool().ok_or("open required")?;
    let n = z.portals.len();
    let portal = match (&p["portal"], p["portal"].as_str(), p["portal"].as_u64()) {
        (Value::Null, _, _) if n == 1 => &mut z.portals[0],
        (_, Some(name), _) => z.portals.iter_mut().find(|q| q.name == name).ok_or_else(|| format!("zone '{zn}' has no portal '{name}'"))?,
        (_, _, Some(i)) => z.portals.get_mut(i as usize).ok_or_else(|| format!("zone '{zn}' has {n} portals"))?,
        _ => return Err(format!("portal required (name or index; zone '{zn}' has {n})")),
    };
    portal.open = open;
    let name = portal.name.clone();
    Ok(json!({"zone": zn, "portal": name, "open": open}))
}

fn set_anim_sounds(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = p["id"].as_u64().map(|x| x as u32);
    let clip = p["clip"].as_str().map(|s| s.to_string());
    if id.is_none() && clip.is_none() {
        return Err("pass id (one entity) or clip (every entity playing that clip)".into());
    }
    if let Some(id) = id
        && !entity_exists(e, id)
    {
        return Err(format!("no entity {id}"));
    }
    let mut markers = vec![];
    for (i, m) in p["markers"].as_array().map(|a| a.as_slice()).unwrap_or(&[]).iter().enumerate() {
        let time = m["time"].as_f64().ok_or(format!("markers[{i}].time required (seconds into the clip)"))? as f32;
        let sound = m["sound"].as_str().ok_or(format!("markers[{i}].sound required"))?.to_string();
        if !dsp::procedural().contains(&sound.as_str()) && !sound.to_ascii_lowercase().ends_with(".wav") {
            return Err(format!("markers[{i}]: unknown sound '{sound}': use one of {} or a .wav file", dsp::procedural().join(", ")));
        }
        let surface = match m["surface"].as_str() {
            Some(s) => Some(Surface::parse(s).ok_or(format!("markers[{i}]: unknown surface '{s}'"))?),
            None => None,
        };
        let shoe = match m["shoe"].as_str() {
            Some(s) => Some(Shoe::parse(s).ok_or(format!("markers[{i}]: unknown shoe '{s}'"))?),
            None => None,
        };
        markers.push(Marker { time: time.max(0.0), sound, surface, shoe, volume: m["volume"].as_f64().unwrap_or(1.0) as f32 });
    }
    if markers.len() > 64 {
        return Err("at most 64 markers per clip".into());
    }
    let n = markers.len();
    match (id, &clip) {
        (Some(id), _) => {
            if n == 0 {
                e.audio.anim_by_entity.remove(&id);
            } else {
                e.audio.anim_by_entity.insert(id, markers);
            }
        }
        (None, Some(c)) => {
            if n == 0 {
                e.audio.anim_by_clip.remove(c);
            } else {
                e.audio.anim_by_clip.insert(c.clone(), markers);
            }
        }
        _ => {}
    }
    Ok(json!({"id": id, "clip": clip, "markers": n}))
}

fn vehicle_sound(e: &mut Engine, p: &Value) -> Result<Value, String> {
    if e.audio.tx.is_none() {
        return Err(sound_off());
    }
    let profile = match p["profile"].as_str() {
        Some("off") => None,
        Some(s) => Some(Profile::parse(s).ok_or_else(|| format!("unknown engine profile '{s}': use one of {} or off", crate::audio_engine_synth::PROFILES.join(", ")))?),
        None => Some(Profile::parse("inline4").expect("profile")),
    };
    let rpm = p["rpm"].as_f64().map(|x| x as f32);
    let thr = p["throttle"].as_f64().map(|x| x as f32);
    if let Some(id) = p["id"].as_u64().map(|x| x as u32) {
        if e.vehicles.get(id).is_none() {
            return Err(format!("no vehicle {id} (vehicle_list / vehicle_state)"));
        }
        match (profile, p["profile"].is_null()) {
            (Some(pr), false) => {
                e.audio.vehicle_profiles.insert(id, pr);
            }
            (None, _) => {
                e.audio.vehicle_profiles.remove(&id);
            }
            _ => {}
        }
        if p["auto"].as_bool() == Some(true) {
            e.audio.vehicle_manual.remove(&id);
        } else if rpm.is_some() || thr.is_some() {
            let v = e.vehicles.get(id).expect("vehicle");
            let a = &v.sim.drivetrain.applied;
            e.audio.vehicle_manual.insert(id, (rpm.unwrap_or(a.rpm as f32), thr.unwrap_or(a.throttle as f32)));
        }
        let pr = e.audio.vehicle_profiles.get(&id).copied();
        return Ok(json!({"vehicle": id, "profile": pr.map(|p| p.name()).unwrap_or("auto"), "manual": e.audio.vehicle_manual.get(&id).map(|(r, t)| json!({"rpm": r, "throttle": t}))}));
    }
    // a test engine, not tied to a vehicle
    let Some(profile) = profile else {
        if let Some((h, _)) = e.audio.test_engine.take() {
            e.audio.send(Cmd::Stop(h));
            e.audio.emitters.remove(&h);
        }
        return Ok(json!({"stopped": true}));
    };
    let rpm = rpm.unwrap_or(profile.idle_rpm.max(1200.0));
    let thr = thr.unwrap_or(0.3);
    let pos = match v3(p, "position")? {
        Some(p) => p,
        None => e.audio.listener.pos + e.audio.listener.forward() * 6.0 - DVec3::Y * 1.0,
    };
    let h = match e.audio.test_engine {
        Some((h, pr)) if pr == profile => h,
        other => {
            if let Some((h, _)) = other {
                e.audio.send(Cmd::Stop(h));
                e.audio.emitters.remove(&h);
            }
            let h = start_engine_voice(e, profile, rpm, thr, Anchor::Fixed(pos), p["volume"].as_f64().unwrap_or(1.0) as f32);
            e.audio.test_engine = Some((h, profile));
            h
        }
    };
    if let Some(em) = e.audio.emitters.get_mut(&h) {
        em.anchor = Anchor::Fixed(pos);
    }
    e.audio.send(Cmd::Engine { id: h, rpm, load: thr, shift: p["shift"].as_bool().unwrap_or(false) });
    Ok(json!({"id": h, "profile": profile.name(), "rpm": rpm, "throttle": thr, "fundamental_hz": (profile.fundamental(rpm) * 10.0).round() / 10.0, "position": [pos.x, pos.y, pos.z]}))
}

/// Acoustic zones in a saved scene.
pub fn save(e: &Engine) -> Value {
    json!({"zones": e.audio.zones.iter().map(|z| z.to_json()).collect::<Vec<_>>()})
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let mut zones = vec![];
    for z in v["zones"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        zones.push(Zone::from_json(z).map_err(|err| format!("acoustics: {err}"))?);
    }
    e.audio.zones = zones;
    e.audio.reverb_sent = None;
    Ok(())
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, boolean, int, num, obj, string, vec3, Tool};
    vec![
        Tool::new("play_sound", "audio", "Play a sound: a procedural one (footstep by surface and shoe, gunshot by weapon, explosion, thunder, impact by material, glass_break, car_crash, doors, siren, horn, alarm, crowd, applause, fire, interface sounds, tone...) or a .wav file. With position or entity it is a 3D voice that follows its place every frame: distance, the time sound needs to arrive, pan, Doppler, air absorption, occlusion by terrain and walls, doors between acoustic zones.")
            .param(string("sound", "footstep, tone, a path to a .wav file, or an effect: thud, chop, creak, crash (a tree), splash, gunshot, gun_empty, gun_reload, explosion, thunder, impact, glass_break, car_crash, door_open, door_close, door_metal, car_door, punch, whoosh, firework, siren, siren_yelp, siren_two_tone, horn, alarm, crowd, cheer, applause, fire, ui_click, ui_hover, ui_back, ui_open, ui_confirm, ui_error, ui_notify, pickup, cash.").req())
            .param(string("weapon", "For gunshot: pistol (default), smg, rifle, shotgun, sniper or suppressed.").choices(GUNS))
            .param(string("material", "For impact: what is hit. metal, panel (hollow sheet metal), wood, stone (default), glass, plastic, soil or flesh.").choices(MATS))
            .param(num("size", "How big or hard: impact, glass_break, car_crash, splash, crowd 0..1; fire 0..1.5; explosion 0.2..4 (1 = a grenade); thunder: metres to the strike.").range(0.0, 20_000.0))
            .param(vec3("position", "Site-frame [x, y, z] the sound comes from. Default: at the player (not placed)."))
            .param(int("entity", "Entity that carries the sound (it follows the entity; a footstep uses the entity's data.shoe).").min(0.0))
            .param(num("volume", "Loudness, 0..4 (1 = normal).").range(0.0, 4.0))
            .param(num("pitch", "Playback speed / pitch, 0.25..4.").range(0.25, 4.0))
            .param(num("pan", "-1 left .. 1 right, for sounds that are not placed.").range(-1.0, 1.0))
            .param(string("bus", "effects (default), ambience, music, ui, dialogue or vehicles.").choices(&dsp::BUSES))
            .param(string("surface", "For footstep: the ground. Default: the ground under the player.").choices(SURFACES))
            .param(string("shoe", "For footstep: barefoot, sneaker, boot, heel or dress_shoe. Default: the entity's data.shoe, else the player's shoe.").choices(SHOES))
            .param(boolean("loop", "Keep playing until stopped (stop_sounds {id}); a looping sound on an entity stops when the entity goes."))
            .param(num("min_distance", "Full volume up to this distance, metres. Default: as far as the real thing stays loud (effects 2..30, footsteps 1.5).").range(0.1, 1000.0))
            .param(num("max_distance", "Silent beyond this distance, metres. Default: how far the real thing carries (a shot 2500, a door 90, footsteps 50).").range(0.2, 20_000.0))
            .param(num("rolloff", "How fast it fades past min_distance: 1 = inverse distance, higher is faster.").range(0.0, 10.0))
            .param(num("freq", "For tone and thud: frequency in Hz.").range(20.0, 12_000.0))
            .param(num("seconds", "For tone: length (up to 10). For siren, horn, alarm, crowd, cheer, applause and fire: stop after this long (default: goes on until stop_sounds).").range(0.02, 3600.0))
            .returns("{playing, id, gain, pan, lowpass?, rate?}")
            .run(play_sound),
        Tool::new("audio_state", "audio", "What is being heard: output device, level meters (peak and RMS) per bus, the reverb return and the mix, ducking, sounds playing and placed voices (distance, gain, pan, Doppler, low-pass, occlusion, doors), the ambience (wind, rain, wildlife, how sheltered the listener is), what the limiter takes off and the mixer's share of real time, the listener's surface, shoe, acoustic zone and reverb, dialogue lines, music (state, bar, beat, layers) and engines. Use it to check sound without listening.")
            .returns("{output, device, sample_rate, volume, master, limiter_db, mixer_load, buses, voices, playing, ambience, listener, reverb, placed, dialogue, music, engines}")
            .run(|e, _| Ok(state(e))),
        Tool::new("record_audio", "audio", "Record the final mix for some seconds (real time) to a 16-bit stereo .wav file. The event audio_recorded {path, seconds, peak, rms} says when it is written.")
            .param(string("path", "File ending in .wav.").req())
            .param(num("seconds", "How long, 0.1..60.").range(0.1, 60.0).req())
            .returns("{recording, seconds}")
            .run(|e, p| {
                let path = crate::agent::check_path(p["path"].as_str().unwrap_or(""), Some(&["wav"]))?;
                if e.audio.tx.is_none() {
                    return Err(sound_off());
                }
                if e.audio.pending_capture.is_some() {
                    return Err("a recording is already running".into());
                }
                let secs = p["seconds"].as_f64().unwrap_or(1.0) as f32;
                let frames = (secs * e.audio.sample_rate.max(1) as f32) as usize;
                e.audio.send(Cmd::Capture(Vec::with_capacity(frames * 2 + 256), frames));
                e.audio.pending_capture = Some((path.clone(), secs));
                Ok(json!({"recording": path.display().to_string(), "seconds": secs}))
            }),
        Tool::new("stop_sounds", "audio", "Stop one sound by its id (from play_sound, play_dialogue or vehicle_sound), or every sound effect and dialogue line (the ambience and music go on).")
            .param(int("id", "The sound to stop. Default: all of them.").min(0.0))
            .returns("{stopped}")
            .run(|e, p| {
                match p["id"].as_u64() {
                    Some(id) => {
                        stop_dialogue(e, id);
                        e.audio.emitters.remove(&id);
                    }
                    None => {
                        e.audio.send(Cmd::StopAll);
                        e.audio.emitters.clear();
                        e.audio.heard.clear();
                        e.audio.vehicle_voices.clear();
                        e.audio.api_engines.clear();
                        e.audio.test_engine = None;
                    }
                }
                Ok(json!({"stopped": p["id"].as_u64().map(|x| json!(x)).unwrap_or(json!(true))}))
            }),
        Tool::new("set_footsteps", "audio", "The player's footsteps: the shoe they wear, and optionally a surface that overrides the ground (auto follows the ground: biome, slope, snow, wading, or the entity stood on via its data.surface or material).")
            .param(string("shoe", "barefoot, sneaker (default), boot, heel or dress_shoe.").choices(SHOES))
            .param(string("surface", "A surface name, or auto.").choices(&["auto", "grass", "dirt", "gravel", "rock", "concrete", "asphalt", "tile", "wood", "metal", "carpet", "sand", "snow", "mud", "water", "leaves"]))
            .returns("{shoe, surface, ground}")
            .run(|e, p| {
                if let Some(s) = p["shoe"].as_str() {
                    e.audio.player_shoe = Shoe::parse(s).ok_or("unknown shoe")?;
                }
                if let Some(s) = p["surface"].as_str() {
                    e.audio.surface_override = if s == "auto" { None } else { Some(Surface::parse(s).ok_or("unknown surface")?) };
                }
                Ok(json!({"shoe": e.audio.player_shoe.name(), "surface": e.audio.surface_override.map(|s| s.name()).unwrap_or("auto"), "ground": e.audio.surface.name()}))
            }),
        Tool::new("set_anim_sounds", "audio", "Sounds timed to an animation: markers at clip times (foot contacts, a sword swing, a door latch). When the playing clip passes a marker the sound plays at the entity. For one entity (id) or every entity playing a clip (clip). An empty list removes them.")
            .param(int("id", "Entity whose clip carries the markers.").min(0.0))
            .param(string("clip", "Clip name: the markers apply to every entity playing it (unless the entity has its own)."))
            .param(arr("markers", "[{time, sound, surface?, shoe?, volume?}]: seconds into the clip; sound is any name play_sound knows (footstep, whoosh, punch, door_open, impact...) or a .wav. A footstep's surface defaults to the ground under the entity and its shoe to data.shoe.").req())
            .returns("{id, clip, markers}")
            .run(set_anim_sounds),
        Tool::new("define_acoustic_zone", "audio", "Define (or replace) an acoustic zone: a box or sphere with its own reverb (a preset or params) and doors (portals). Inside it the reverb crossfades to the zone's; sounds from other zones are heard through the nearest open portal, and muffled through closed ones. Zones are saved with scenes.")
            .param(string("name", "Zone name.").req())
            .param(string("preset", "outdoor_open, forest, street_canyon, small_room, bathroom, hall, cathedral, cave, tunnel, garage, car_interior or underwater.").choices(audio_reverb::PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().leak()))
            .param(obj("params", "Reverb override: {decay (RT60 s), size (0.2..2), damping (0..1), wet (0..1), predelay (s)}; missing fields come from the preset."))
            .param(obj("box", "{min: [x, y, z], max: [x, y, z]} in the site frame."))
            .param(vec3("center", "Centre of a spherical zone (with radius)."))
            .param(num("radius", "Radius of a spherical zone, metres.").range(0.1, 100_000.0))
            .param(arr("portals", "Doors: [{position: [x, y, z], open: true, name?}]."))
            .param(num("blend", "Metres inside the edge over which the zone's reverb fades in (default 1.5).").range(0.0, 50.0))
            .returns("the zone")
            .run(define_zone),
        Tool::new("set_portal", "audio", "Open or close a door (portal) of an acoustic zone: open doors let sound through (from the door's direction), closed doors muffle it strongly.")
            .param(string("zone", "Zone name.").req())
            .param(any_portal())
            .param(boolean("open", "true to open, false to close.").req())
            .returns("{zone, portal, open}")
            .run(set_portal),
        Tool::new("list_acoustic_zones", "audio", "Every acoustic zone (shape, reverb, portals) and the one the listener is in.")
            .returns("{zones, listener_zone, presets}")
            .run(|e, _| Ok(json!({"zones": e.audio.zones.iter().map(|z| z.to_json()).collect::<Vec<_>>(), "listener_zone": e.audio.zone_now.and_then(|i| e.audio.zones.get(i)).map(|z| z.name.clone()), "presets": audio_reverb::PRESETS.iter().map(|(n, p)| (n.to_string(), p.to_json())).collect::<serde_json::Map<_, _>>()}))),
        Tool::new("remove_acoustic_zone", "audio", "Remove an acoustic zone (or all of them with name \"*\").")
            .param(string("name", "Zone name, or * for all.").req())
            .returns("{removed}")
            .run(|e, p| {
                let n = p["name"].as_str().unwrap_or("");
                let before = e.audio.zones.len();
                if n == "*" {
                    e.audio.zones.clear();
                } else {
                    e.audio.zones.retain(|z| z.name != n);
                }
                if e.audio.zones.len() == before && n != "*" {
                    return Err(format!("no acoustic zone '{n}'"));
                }
                e.audio.reverb_sent = None;
                Ok(json!({"removed": before - e.audio.zones.len()}))
            }),
        Tool::new("set_mix", "audio", "The game's mix, on top of the player's volume settings: per bus (ambience, effects, music, ui, dialogue, vehicles) a volume, mute, solo, low-pass and which buses it ducks (sidechain, in dB) while it has voices playing; plus the ducking attack and release and how many dialogue lines play at once. By default dialogue ducks music 9 dB, ambience 6, effects 4, vehicles 5.")
            .param(string("bus", "The bus to change.").choices(&dsp::BUSES))
            .param(num("volume", "Game volume of the bus, 0..2 (multiplies the player's volume_<bus> setting).").range(0.0, 2.0))
            .param(boolean("mute", "Mute the bus."))
            .param(boolean("solo", "Hear only soloed buses."))
            .param(num("lowpass", "Low-pass cutoff of the bus in Hz (20000 = off).").range(50.0, 20_000.0))
            .param(obj("duck", "Buses this bus ducks while it plays: {music: 9, ambience: 6} in dB (0 removes)."))
            .param(num("attack", "Seconds for ducking to come in.").range(0.005, 5.0))
            .param(num("release", "Seconds for ducking to let go.").range(0.005, 10.0))
            .param(int("max_dialogue", "Dialogue lines that may play at once, 1..8.").range(1.0, 8.0))
            .param(boolean("reset", "Back to the default mix."))
            .returns("{buses, attack, release, max_dialogue, master_volume}")
            .run(set_mix),
        Tool::new("get_mix", "audio", "The mix: every bus with the player's volume, the game's volume, mute, solo, low-pass, what it ducks, how much it is ducked now and its meter; the reverb return.")
            .returns("{buses, attack, release, max_dialogue, master_volume}")
            .run(|e, _| Ok(mix_json(e))),
        Tool::new("play_dialogue", "audio", "Play a line of dialogue on the dialogue bus. Music, ambience, effects and vehicles duck while it plays. Each line has a speaker (one line per speaker at a time) and a priority 0..10: a higher line interrupts a lower one, or waits, by policy. Pass a .wav path, or sound \"babble\" for a synthesised stand-in voice. Returns an id; audio_state.dialogue shows its status.")
            .param(string("sound", "A .wav path, or babble (a synthesised voice, with seconds)."))
            .param(string("path", "A .wav file (same as sound)."))
            .param(string("speaker", "Who says it.").req())
            .param(int("priority", "0..10, higher wins (default 5).").range(0.0, 10.0))
            .param(vec3("position", "Site-frame [x, y, z] the voice comes from. Default: not placed (a narrator)."))
            .param(int("entity", "Entity that speaks (the voice follows it).").min(0.0))
            .param(string("policy", "When it cannot play at once: interrupt (default: cut a lower line, else wait), queue (wait, never cut) or drop (cut a lower line, else give up).").choices(&["interrupt", "queue", "drop"]))
            .param(num("volume", "Loudness, 0..4.").range(0.0, 4.0))
            .param(num("seconds", "For babble: length of the line.").range(0.1, 60.0))
            .returns("{id, speaker, priority, seconds}")
            .run(|e, p| {
                let path = p["path"].as_str().or(p["sound"].as_str()).ok_or("sound or path required")?;
                let seconds = p["seconds"].as_f64().unwrap_or(2.5) as f32;
                let speaker = p["speaker"].as_str().unwrap_or("").to_string();
                let source = if path == "babble" {
                    let seed = speaker.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
                    DialogueSource::Buffer(Arc::new(babble(seconds, seed, 95.0 + (seed % 120) as f32)))
                } else {
                    DialogueSource::Wav(path.to_string())
                };
                let policy = match p["policy"].as_str() {
                    Some(s) => Policy::parse(s).ok_or("policy is interrupt, queue or drop")?,
                    None => Policy::Interrupt,
                };
                let entity = p["entity"].as_u64().map(|x| x as u32);
                if let Some(id) = entity
                    && !entity_exists(e, id)
                {
                    return Err(format!("no entity {id}"));
                }
                let pos = v3(p, "position")?.map(|v| v.to_array());
                let priority = p["priority"].as_u64().unwrap_or(5) as u8;
                let req = DialogueRequest { source, speaker: speaker.clone(), priority, position: pos, entity, policy, volume: p["volume"].as_f64().unwrap_or(1.0) as f32 };
                let id = play_dialogue(e, req)?;
                let secs = e.audio.lines.get(&id).map(|l| l.end_time - e.time).unwrap_or(0.0);
                Ok(json!({"id": id, "speaker": speaker, "priority": priority, "seconds": (secs * 100.0).round() / 100.0, "status": dialogue_status(e, id)}))
            }),
        Tool::new("set_music", "audio", "Adaptive music (off until a game turns it on): a state (explore, tension, combat, chase, stealth, victory, calm, mission_fail; off stops) sets the mode, chord progression, tempo and grooves; intensity 0..1 brings in the layers (pad, then bass, percussion, arpeggio). State, tempo and key changes land on the next bar line. Any layer can be a looping .wav stem.")
            .param(string("state", "explore, tension, combat, chase, stealth, victory, calm, mission_fail, or off.").choices(&["explore", "tension", "combat", "chase", "stealth", "victory", "calm", "mission_fail", "off"]))
            .param(num("intensity", "0..1: how many layers play and how bright.").range(0.0, 1.0))
            .param(obj("stems", "Looping .wav stems replacing procedural layers: {pad, bass, percussion, arp: path} (\"\" removes one)."))
            .param(num("tempo", "Beats per minute, 40..220 (0 = the state's own tempo).").range(0.0, 220.0))
            .param(string("key", "Tonic as a note name: C, C#, D, Eb, ... B (default A)."))
            .param(num("volume", "Music level inside the music bus, 0..2 (default 0.8).").range(0.0, 2.0))
            .returns("music state (as music_state)")
            .run(set_music),
        Tool::new("music_stinger", "audio", "Play a short musical stinger on the next beat, in the music's key: hit, success, fail, discover or danger.")
            .param(string("name", "hit, success, fail, discover or danger.").choices(music::STINGERS).req())
            .returns("{stinger}")
            .run(|e, p| {
                if e.audio.tx.is_none() {
                    return Err(sound_off());
                }
                let n = p["name"].as_str().unwrap_or("hit");
                let i = music::STINGERS.iter().position(|s| *s == n).unwrap_or(0);
                if !e.audio.music.on {
                    // a stinger needs the clock: run the music silently
                    e.audio.send(Cmd::Music(MusicCmd::Intensity(0.0)));
                    e.audio.send(Cmd::Music(MusicCmd::On(true)));
                    e.audio.music.on = true;
                    e.audio.music.intensity = 0.0;
                }
                e.audio.send(Cmd::Music(MusicCmd::Stinger(i)));
                Ok(json!({"stinger": n}))
            }),
        Tool::new("music_state", "audio", "The music now: on, state (and the one playing until the next bar), intensity, key, mode, tempo, bar and beat, layer levels, stems and level.")
            .returns("{on, state, playing_state, intensity, key, mode, tempo, bar, beat, layers, stems, level}")
            .run(|e, _| Ok(music_json(e))),
        Tool::new("vehicle_sound", "audio", "Engine sound. With id: choose a vehicle's engine (inline4, v6, v8, flat6, v12, electric; default guessed from its name) and optionally hold its rpm/throttle (auto: true gives them back to the simulation); every vehicle near the listener has a synthesised, placed engine voice on the vehicles bus. Without id: a test engine in front of the player (profile off stops it).")
            .param(int("id", "Vehicle id (vehicle_list / vehicle_spawn).").min(0.0))
            .param(string("profile", "inline4, v6, v8, flat6, v12, electric, or off.").choices(&["inline4", "v6", "v8", "flat6", "v12", "electric", "off"]))
            .param(num("rpm", "Engine speed.").range(0.0, 20_000.0))
            .param(num("throttle", "Load / throttle, 0..1.").range(0.0, 1.0))
            .param(boolean("shift", "Test engine: a gear change (a dip in the sound)."))
            .param(boolean("auto", "With id: rpm and throttle follow the simulation again."))
            .param(vec3("position", "Test engine: where it is (default 6 m in front of the player)."))
            .param(num("volume", "Test engine: loudness, 0..4.").range(0.0, 4.0))
            .returns("{id, profile, rpm, throttle, fundamental_hz} or {vehicle, profile, manual}")
            .run(vehicle_sound),
    ]
}

fn any_portal() -> crate::tools::Param {
    crate::tools::any("portal", "Portal name or index (optional when the zone has one).")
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
            let name = args.first().ok_or("usage: sound <chop|thud|creak|crash|splash|tone|footstep|file.wav> [surface] [shoe]")?;
            let mut p = json!({"sound": name});
            if let Some(s) = args.get(1) {
                p["surface"] = json!(s);
            }
            if let Some(s) = args.get(2) {
                p["shoe"] = json!(s);
            }
            play_sound(e, &p).map(|_| String::new())
        }
        "music" => {
            let mut p = json!({});
            match args.first() {
                None => {}
                Some(s) if s.parse::<f32>().is_ok() => p["intensity"] = json!(s.parse::<f32>().unwrap_or(0.5)),
                Some(s) => p["state"] = json!(s),
            }
            if let Some(x) = args.get(1).and_then(|s| s.parse::<f32>().ok()) {
                p["intensity"] = json!(x.clamp(0.0, 1.0));
            }
            let m = if p.as_object().is_some_and(|o| o.is_empty()) { music_json(e) } else { set_music(e, &p)? };
            Ok(format!("music {} {} intensity {} ({} {}, {} bpm)", if m["on"].as_bool() == Some(true) { "on" } else { "off" }, m["state"].as_str().unwrap_or(""), m["intensity"], m["key"].as_str().unwrap_or(""), m["mode"].as_str().unwrap_or(""), m["tempo"]))
        }
        "mix" => {
            let (Some(bus), Some(v)) = (args.first(), args.get(1)) else {
                let m = mix_json(e);
                let b = &m["buses"];
                return Ok(dsp::BUSES.iter().map(|n| format!("{n} {:.2}x{:.2} rms {}", b[n]["volume"].as_f64().unwrap_or(0.0), b[n]["mix_volume"].as_f64().unwrap_or(0.0), b[n]["rms"])).collect::<Vec<_>>().join(" | "));
            };
            let p = match *v {
                "mute" => json!({"bus": bus, "mute": true}),
                "unmute" => json!({"bus": bus, "mute": false}),
                "solo" => json!({"bus": bus, "solo": true}),
                "unsolo" => json!({"bus": bus, "solo": false}),
                x => json!({"bus": bus, "volume": x.parse::<f32>().map_err(|_| "usage: mix <bus> <volume|mute|unmute|solo|unsolo>")?.clamp(0.0, 2.0)}),
            };
            set_mix(e, &p).map(|_| format!("mix {bus} {v}"))
        }
        "shoe" => {
            if let Some(s) = args.first() {
                e.audio.player_shoe = Shoe::parse(s).ok_or_else(|| format!("unknown shoe '{s}': {}", SHOES.join(", ")))?;
            }
            Ok(format!("shoe {} on {}", e.audio.player_shoe.name(), e.audio.surface_override.unwrap_or(e.audio.surface).name()))
        }
        "audio" => {
            let s = state(e);
            Ok(format!(
                "sound: {} ({}, {} Hz), volume {:.2}, {} voices, level {}, reverb {}, surface {}",
                s["output"].as_str().unwrap_or(""),
                s["device"].as_str().unwrap_or(""),
                s["sample_rate"],
                e.settings.volume,
                s["voices"],
                s["master"]["rms"],
                s["reverb"]["preset"].as_str().unwrap_or(""),
                s["listener"]["surface"].as_str().unwrap_or("")
            ))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streets_near_the_listener_match_the_network() {
        use crate::roadnet::{Config, RoadInput, RoadNetwork};
        let road = |p: [[f32; 2]; 2]| RoadInput { points: p.iter().map(|p| p.to_vec()).collect(), class: Some("main".into()), ..Default::default() };
        let mut inputs = vec![];
        for k in -6..=6 {
            let v = k as f32 * 90.0;
            inputs.push(road([[-600.0, v], [600.0, v + 40.0]]));
            inputs.push(road([[v, -600.0], [v - 30.0, 600.0]]));
        }
        let net = RoadNetwork::from_inputs(&inputs, Config::default(), &|_, _| 0.0).0;
        let me = glam::Vec2::new(35.0, -20.0);
        let s = Streets { of: Some((net.revision, 0)), at: me, time: 0.0, grid: Streets::gather(&net, me) };
        let (mut on, mut off, mut crossing) = (0, 0, 0);
        for i in -60..=60 {
            for j in -60..=60 {
                let p = me + glam::Vec2::new(i as f32 * 3.7, j as f32 * 3.7);
                let lane = net.nearest_lane(p, None).is_some_and(|l| l.2 < Streets::NEAR);
                match (lane, s.has(p)) {
                    (true, true) => on += 1,
                    (true, false) => panic!("on a lane at {p}, not found"),
                    (false, true) => crossing += 1,
                    (false, false) => off += 1,
                }
            }
        }
        // (the ways across junctions count as street too)
        assert!(on > 500 && off > 5000 && crossing > 0 && crossing < on, "{on} {off} {crossing}");
        // a copy is the same network
        let c = net.copy();
        assert_eq!(serde_json::to_string(&c).unwrap(), serde_json::to_string(&net).unwrap());
        assert_eq!(c.revision, net.revision);
        // and so is one made a few roads at a time
        let (mut c, mut from) = (crate::roadnet::RoadNetwork::default(), 0);
        while !net.copy_part(&mut c, from, 7) {
            from += 7;
        }
        assert_eq!(serde_json::to_string(&c).unwrap(), serde_json::to_string(&net).unwrap());
        assert_eq!(c.revision, net.revision);
    }

    #[test]
    fn surfaces_from_biomes() {
        assert_eq!(surface_for("tundra", 5.0, 0.0, 1.0, 0.0), Surface::Snow);
        assert_eq!(surface_for("hot_desert", 5.0, 0.0, 1.0, 0.0), Surface::Sand);
        assert_eq!(surface_for("temperate_forest", 5.0, 0.2, 1.0, 0.0), Surface::Grass);
        assert_eq!(surface_for("temperate_forest", 5.0, 0.8, 2.0, 0.0), Surface::Leaves);
        assert_eq!(surface_for("temperate_forest", 50.0, 0.2, 1.0, 0.0), Surface::Rock);
        assert_eq!(surface_for("swamp", 2.0, 0.5, 1.0, 0.0), Surface::Mud);
        assert_eq!(surface_for("meadow", 2.0, 0.0, 1.0, 0.9), Surface::Snow);
        assert_eq!(surface_for("", 0.0, 0.0, 1.0, 0.0), Surface::Dirt);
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

    #[test]
    fn audio_babble_sounds_like_speech() {
        let b = babble(2.0, 3, 120.0);
        assert_eq!(b.len(), 96_000);
        let r = (b.iter().map(|x| x * x).sum::<f32>() / b.len() as f32).sqrt();
        assert!(r > 0.01 && b.iter().all(|x| x.is_finite() && x.abs() <= 1.0), "{r}");
        // syllables: the 10 ms envelope rises and falls many times
        let env: Vec<f32> = b.chunks(480).map(|c| c.iter().map(|x| x.abs()).sum::<f32>() / 480.0).collect();
        let mean = env.iter().sum::<f32>() / env.len() as f32;
        let crossings = env.windows(2).filter(|w| (w[0] > mean) != (w[1] > mean)).count();
        assert!(crossings > 10, "{crossings}");
    }

    #[test]
    fn audio_profiles_from_names() {
        assert_eq!(guess_profile("moonhawk V8 muscle").name(), "v8");
        assert_eq!(guess_profile("pessima").name(), "inline4");
        assert_eq!(guess_profile("electric scooter").name(), "electric");
    }
}
