//! The engine core: owns the universe, renderer, player and scripts, and runs
//! the command language shared by the in-game console, JSON-RPC and MCP.
//!
//! Coordinates. The simulation runs in f64. The player lives in the
//! body-fixed frame of the body whose sphere of influence it is in (the
//! "frame body"). Everything handed to the GPU is camera-relative f32 in the
//! "render frame": a tangent frame of the frame body near the camera (X east,
//! Y up, Z south at an anchor point that follows the camera in steps), so
//! shaders can keep treating +Y as up. Agents and scenes use each body's
//! "site frame": local x/z metres along the surface from the body's spawn
//! site (x east, z south) and y metres above the datum radius, which is what
//! the flat world's coordinates turned into.

use crate::api::ApiRequest;
use crate::forest::{Forest, TileXf};
use crate::noise;
use crate::player::{Env, Input, Mode, Player};
use crate::procgen::{self, BodyData, GpuStamp, ScatterRule, Stamp, WPos};
use crate::renderer::{self, EntGpu, EntityDraw, FrameData, Globals, Glyph, Renderer, NUM_VIEWS};
use crate::scene::{self, Entity};
use crate::script::Scripts;
use crate::settings::Settings;
use crate::terrain::{cube_dir, dir_to_face_uv, BodyView, Node, Terrain};
use crate::treegen::{self, Archetype};
use crate::universe::{self, BodyKind, Cosmos, Site, Universe};
use bytemuck::{Pod, Zeroable};
use glam::{DMat3, DVec3, Mat4, Vec2, Vec3, Vec4};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_GPU_BODIES: usize = 8;
const GRASS_SPACING: f64 = 0.42;

pub struct Console {
    pub open: bool,
    pub input: String,
    pub log: Vec<String>,
    pub history: Vec<String>,
    pub history_pos: usize,
}

impl Console {
    pub fn print(&mut self, s: impl Into<String>) {
        for line in s.into().lines() {
            log::info!("{line}");
            self.log.push(line.to_string());
        }
        if self.log.len() > 400 {
            self.log.drain(0..100);
        }
    }
}

struct Deferred {
    until: f64,
    reply: crossbeam_channel::Sender<Result<Value, String>>,
    result: Value,
}

/// A terrain edit as agents and scenes write it: a circle at local (x, z) of a
/// body's site frame. kind 0 = flatten to `height`, 1 = raise/lower by
/// `height`, 2 = clear vegetation only.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StampDef {
    pub x: f32,
    pub z: f32,
    pub radius: f32,
    pub height: f32,
    pub kind: f32,
    pub falloff: f32,
    /// "" = the home planet
    #[serde(skip_serializing_if = "String::is_empty")]
    pub body: String,
}

/// One entry of the `Planets` uniform block (see shaders/planet.wgsl).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BodyGpu {
    center: [f32; 4],
    rot0: [f32; 4],
    rot1: [f32; 4],
    rot2: [f32; 4],
    cam_i: [i32; 4],
    cam_f: [f32; 4],
    layers: [u32; 4],
    biome0: [f32; 4],
    biome1: [f32; 4],
    tint_a: [f32; 4],
    tint_b: [f32; 4],
}

pub struct Engine {
    pub settings: Settings,
    pub cosmos: Cosmos,
    /// the local site frame of every body (at its spawn latitude/longitude)
    pub sites: Vec<Site>,
    pub stamps: Vec<StampDef>,
    body_stamps: Vec<Arc<Vec<Stamp>>>,
    /// the body whose frame the player is in
    pub frame_body: usize,
    /// render-frame anchor on the frame body: (up, east)
    anchor: Option<(DVec3, DVec3)>,
    /// whole days elapsed (universe time = day * 24 h + time_of_day)
    pub day: f64,
    pub archetypes: Vec<Archetype>,
    pub forest: Forest,
    pub terrain: Terrain,
    pub renderer: Renderer,
    pub player: Player,
    pub scripts: Scripts,
    script_inited: HashSet<String>,
    pub console: Console,
    pub admin: bool,
    pub time: f64,
    pub frame_ms: f32,
    pub fps: f32,
    frame_times: Vec<f32>,
    pub input: Input,
    pub exposure_adapt: f32,
    mesh_failures: HashMap<String, String>,
    deferred: Vec<Deferred>,
    pub quit: bool,
    pub screenshot_dir: std::path::PathBuf,
    pub pending_screenshot: Option<String>,
    started: Instant,
}

/// Compile a universe and choose a site for every body.
fn build_cosmos(universe: Universe, s: &Settings) -> Result<(Cosmos, Vec<Site>), String> {
    let mut cosmos = Cosmos::build(universe, s.seed, s.water_level)?;
    let mut sites = vec![];
    for i in 0..cosmos.bodies.len() {
        let sp = match cosmos.bodies[i].def.spawn {
            Some(sp) => sp,
            None => {
                let sp = cosmos.pick_spawn(i);
                cosmos.bodies[i].def.spawn = Some(sp);
                if let Some(b) = cosmos.universe.system_mut().and_then(|sys| sys.bodies.get_mut(i)) {
                    b.spawn = Some(sp);
                }
                sp
            }
        };
        sites.push(cosmos.site(i, sp[0], sp[1]));
    }
    let lon = sites[cosmos.home].latlon().1;
    cosmos.calibrate_home(lon);
    Ok((cosmos, sites))
}

fn v3(v: DVec3) -> [f64; 3] {
    [v.x, v.y, v.z]
}

fn round3(v: DVec3) -> [f64; 3] {
    [(v.x * 1000.0).round() / 1000.0, (v.y * 1000.0).round() / 1000.0, (v.z * 1000.0).round() / 1000.0]
}

impl Engine {
    pub fn new(renderer: Renderer, settings: Settings, archetypes: Vec<Archetype>, forest: Forest) -> Self {
        let (cosmos, sites) = build_cosmos(Universe::default_system(settings.seed, settings.planet_radius as f64), &settings).expect("default universe");
        let n = cosmos.bodies.len();
        let home = cosmos.home;
        let mut e = Engine {
            cosmos,
            sites,
            stamps: vec![],
            body_stamps: vec![Arc::new(vec![]); n],
            frame_body: home,
            anchor: None,
            day: 0.0,
            archetypes,
            forest,
            terrain: Terrain::new(),
            renderer,
            player: Player::new(DVec3::Y),
            scripts: Scripts::new(),
            script_inited: HashSet::new(),
            console: Console { open: false, input: String::new(), log: vec![], history: vec![], history_pos: 0 },
            admin: true,
            time: 0.0,
            frame_ms: 0.0,
            fps: 0.0,
            frame_times: vec![],
            input: Input::default(),
            exposure_adapt: 1.0,
            mesh_failures: HashMap::new(),
            deferred: vec![],
            quit: false,
            screenshot_dir: std::path::PathBuf::from("screenshots"),
            pending_screenshot: None,
            settings,
            started: Instant::now(),
        };
        e.configure_forest();
        e.spawn_player_default();
        e.console.print(format!("Autbot Engine {VERSION} on {}", e.renderer.adapter_name));
        e.console.print("Press ` (backtick) for the console, type 'help' for commands.");
        e
    }

    // ------------------------------------------------------------------ universe

    /// Replace the universe (new scene, new seed, edited bodies).
    pub fn set_universe(&mut self, universe: Universe) -> Result<(), String> {
        let (cosmos, sites) = build_cosmos(universe, &self.settings)?;
        self.cosmos = cosmos;
        self.sites = sites;
        self.frame_body = self.cosmos.home;
        self.anchor = None;
        self.compile_stamps();
        self.configure_forest();
        Ok(())
    }

    /// Universe time in seconds.
    pub fn utime(&self) -> f64 {
        (self.day * 24.0 + self.settings.time_of_day as f64) * 3600.0
    }

    /// Index of a body by name ("" = the home planet).
    pub fn body_index(&self, name: &str) -> Result<usize, String> {
        if name.is_empty() {
            return Ok(self.cosmos.home);
        }
        self.cosmos.find(name).ok_or_else(|| format!("no body called '{name}' (bodies: {})", self.cosmos.bodies.iter().map(|b| b.def.name.clone()).collect::<Vec<_>>().join(", ")))
    }

    fn body_or_home(&self, name: &str) -> usize {
        self.body_index(name).unwrap_or(self.cosmos.home)
    }

    pub fn body(&self) -> &Arc<BodyData> {
        &self.cosmos.bodies[self.frame_body].data
    }

    /// The local site frame of the body the player is on.
    pub fn site(&self) -> Site {
        self.sites[self.frame_body]
    }

    fn compile_stamps(&mut self) {
        let mut per: Vec<Vec<Stamp>> = vec![vec![]; self.cosmos.bodies.len()];
        for st in &self.stamps {
            let b = self.body_or_home(&st.body);
            let site = &self.sites[b];
            let center = WPos::from_d(site.dir(st.x as f64, st.z as f64) * site.radius);
            per[b].push(Stamp { center, radius: st.radius, height: st.height, kind: st.kind, falloff: st.falloff });
        }
        self.body_stamps = per.into_iter().map(Arc::new).collect();
        self.terrain.clear_cache();
        self.forest.invalidate();
    }

    fn configure_forest(&mut self) {
        let before = self.forest.total_slots;
        let r = self.cosmos.bodies[self.frame_body].def.radius;
        self.forest.configure(self.settings.tree_distance, self.settings.ground_distance, r);
        if self.forest.total_slots != before {
            self.renderer.resize_pool(self.forest.total_slots);
            self.forest.cleared_slots.clear();
        }
        self.forest.extra.clear(); // re-uploaded next frame
    }

    /// Height of the ground above the datum at site-local (x, z) of body `b`.
    pub fn ground_on(&self, b: usize, x: f64, z: f64) -> f32 {
        self.cosmos.bodies[b].data.height_dir(self.sites[b].dir(x, z), &self.body_stamps[b])
    }

    /// Height of the ground at site-local (x, z) on the body the player is on.
    pub fn ground(&self, x: f32, z: f32) -> f32 {
        self.ground_on(self.frame_body, x as f64, z as f64)
    }

    /// Player feet in the site frame of the body the player is on.
    pub fn player_local(&self) -> DVec3 {
        self.site().to_local(self.player.pos)
    }

    pub fn yaw_deg(&self) -> f32 {
        let (ex, _, ez) = self.site().axes_at(self.player.pos);
        self.player.yaw(ex, ez).to_degrees()
    }

    pub fn set_yaw_deg(&mut self, yaw: f32) {
        let (ex, _, ez) = self.site().axes_at(self.player.pos);
        self.player.set_yaw(yaw.to_radians(), ex, ez);
    }

    /// Move the player to a body-frame position, keeping the compass heading.
    fn set_player_body_pos(&mut self, p: DVec3) {
        let yaw = self.yaw_deg();
        self.player.pos = p;
        self.player.vel = DVec3::ZERO;
        self.player.reorient();
        self.set_yaw_deg(yaw);
    }

    /// Move the player (feet) to site-local coordinates.
    pub fn set_player_local(&mut self, x: f64, y: f64, z: f64) {
        let p = self.site().to_body(DVec3::new(x, y, z));
        self.set_player_body_pos(p);
    }

    /// Put the camera at local (x, z), `height` metres above the ground, looking along yaw/pitch (degrees).
    pub fn place_camera(&mut self, x: f32, z: f32, height: f32, yaw: f32, pitch: f32) {
        let g = self.ground(x, z);
        self.set_player_local(x as f64, (g + height) as f64, z as f64);
        self.set_yaw_deg(yaw);
        self.player.pitch = pitch.to_radians();
        if height > 2.0 {
            self.player.mode = Mode::Fly;
        }
    }

    /// Put the player at latitude/longitude (degrees) on the current body, `alt` metres above the ground.
    pub fn place_latlon(&mut self, lat: f64, lon: f64, alt: Option<f64>) {
        let dir = universe::dir_from_latlon(lat, lon);
        let b = self.frame_body;
        let g = self.cosmos.bodies[b].data.height_dir(dir, &self.body_stamps[b]) as f64;
        let r = self.cosmos.bodies[b].def.radius;
        self.set_player_body_pos(dir * (r + g + alt.unwrap_or(0.0)));
        if alt.unwrap_or(0.0) > 2.0 && self.player.mode == Mode::Walk {
            self.player.mode = Mode::Fly;
        }
    }

    /// Teleport to another body's spawn site.
    pub fn goto_body(&mut self, b: usize) {
        if b != self.frame_body {
            self.frame_body = b;
            self.anchor = None;
            self.configure_forest();
        }
        let site = self.sites[b];
        let g = self.ground_on(b, 0.0, 0.0) as f64;
        self.player.pos = site.to_body(DVec3::new(0.0, g + 0.5, 0.0));
        self.player.vel = DVec3::ZERO;
        self.player.heading = -site.south;
        self.player.pitch = 0.0;
        self.player.reorient();
        if self.player.mode == Mode::Orbit {
            self.player.mode = Mode::Walk;
        }
    }

    /// Follow the player into another body's sphere of influence.
    fn switch_frame(&mut self, to: usize, pos: &[DVec3], t: f64) {
        let from = self.frame_body;
        let rf = self.cosmos.orientation(from, t);
        let rt = self.cosmos.orientation(to, t).transpose();
        let sys = pos[from] + rf * self.player.pos;
        self.player.pos = rt * (sys - pos[to]);
        self.player.vel = rt * (rf * self.player.vel);
        self.player.heading = rt * (rf * self.player.heading);
        self.player.reorient();
        self.frame_body = to;
        self.anchor = None;
        self.configure_forest();
        self.console.print(format!("entered the sphere of influence of {}", self.cosmos.bodies[to].def.name));
    }

    /// Put the player on dry, forested ground at the home planet's spawn site.
    pub fn spawn_player_default(&mut self) {
        let home = self.cosmos.home;
        if self.frame_body != home {
            self.frame_body = home;
            self.anchor = None;
            self.configure_forest();
        }
        let data = self.cosmos.bodies[home].data.clone();
        let site = self.sites[home];
        let mut best = (f32::MIN, Vec2::ZERO);
        for i in 0..400 {
            let a = i as f32 * 2.399;
            let r = 60.0 * (i as f32).sqrt();
            let p = Vec2::new(a.cos() * r, a.sin() * r);
            let dir = site.dir(p.x as f64, p.y as f64);
            let up = dir.as_vec3();
            let h = data.height_dir(dir, &self.body_stamps[home]);
            let n = data.normal_dir(dir, &self.body_stamps[home], 1.0);
            let d = data.forest_density(WPos::from_d(dir * data.radius), up, h, 1.0 - n.dot(up));
            let score = d * 2.0 + n.dot(up) - if h < data.sea_level + 3.0 { 10.0 } else { 0.0 } - r * 0.0005;
            if score > best.0 {
                best = (score, p);
            }
        }
        let p = best.1;
        let h = self.ground(p.x, p.y);
        self.player.pos = site.to_body(DVec3::new(p.x as f64, h as f64, p.y as f64));
        self.player.vel = DVec3::ZERO;
        self.player.heading = -site.south;
        self.player.reorient();
    }

    // ------------------------------------------------------------------ update

    pub fn update(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        self.time += dt as f64;
        let tod = self.settings.time_of_day + dt * self.settings.time_scale / 3600.0;
        self.day += (tod / 24.0).floor() as f64;
        self.settings.time_of_day = tod.rem_euclid(24.0);
        self.frame_times.push(dt);
        if self.frame_times.len() > 60 {
            self.frame_times.remove(0);
        }
        let avg = self.frame_times.iter().sum::<f32>() / self.frame_times.len() as f32;
        self.frame_ms = avg * 1000.0;
        self.fps = 1.0 / avg.max(1e-5);

        // which body are we on?
        let t = self.utime();
        let pos = self.cosmos.positions(t);
        let sys = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
        let dom = self.cosmos.dominant(&pos, sys);
        if dom != self.frame_body {
            self.switch_frame(dom, &pos, t);
        }
        let fb = self.frame_body;
        let data = self.cosmos.bodies[fb].data.clone();
        let stamps = self.body_stamps[fb].clone();

        // player
        let colliders: Vec<(DVec3, f32)> = {
            let c = self.scripts.ctx.borrow();
            c.entities.iter().filter(|e| e.collider && self.body_or_home(&e.body) == fb).map(|e| (self.entity_body_pos(e, fb), e.scale.iter().cloned().fold(0.0, f32::max) * 0.5)).collect()
        };
        let input = if self.console.open { Input::default() } else { self.input };
        let env = Env { body: &data, stamps: &stamps, gm: universe::G_CONST * self.cosmos.bodies[fb].mass, forest: &self.forest, colliders: &colliders };
        self.player.update(dt, input, &env);

        // scripts
        {
            let local = self.player_local();
            let mut c = self.scripts.ctx.borrow_mut();
            c.player_pos = [local.x as f32, local.y as f32, local.z as f32];
            c.time = self.time;
            c.world = Some((data.clone(), self.sites[fb], stamps.clone()));
            c.home_body = fb == self.cosmos.home;
            let max_id = c.entities.iter().map(|e| e.id).max().unwrap_or(0);
            c.next_id = c.next_id.max(max_id);
        }
        self.scripts.update(dt as f64, &mut self.script_inited);
        let (cmds, logs) = {
            let mut c = self.scripts.ctx.borrow_mut();
            (std::mem::take(&mut c.commands), std::mem::take(&mut c.logs))
        };
        for l in logs {
            self.console.print(format!("[script] {l}"));
        }
        for cmd in cmds {
            match self.exec(&cmd) {
                Ok(s) if !s.is_empty() => self.console.print(s),
                Err(e) => self.console.print(format!("error: {e}")),
                _ => {}
            }
        }
        // eye adaptation: open up the exposure under the forest canopy
        let eye = self.player.eye();
        let dir = eye.normalize_or_zero();
        let mut target = 1.0;
        if data.biome.vegetation && dir.length_squared() > 0.5 {
            let above = (eye.length() - data.radius) as f32;
            if above < data.max_height + 100.0 {
                let up = dir.as_vec3();
                let gh = data.height_dir(dir, &stamps);
                let n = data.normal_dir(dir, &stamps, 1.0);
                let dens = data.forest_density(WPos::from_d(dir * data.radius), up, gh, 1.0 - n.dot(up));
                target = 1.0 + 1.3 * dens * (1.0 - noise::smoothstep(8.0, 30.0, above - gh));
            }
        }
        self.exposure_adapt += (target - self.exposure_adapt) * (dt * 1.5).min(1.0);
        self.stream(48);
        // deferred API replies (wait)
        let now = self.time;
        self.deferred.retain(|d| {
            if now >= d.until {
                let _ = d.reply.send(Ok(d.result.clone()));
                false
            } else {
                true
            }
        });
    }

    pub fn stream(&mut self, max_uploads: usize) {
        let cam = self.player.eye();
        let fb = self.frame_body;
        let uploads = self.forest.update(cam, &self.cosmos.bodies[fb].data, &self.body_stamps[fb], max_uploads);
        let cleared = std::mem::take(&mut self.forest.cleared_slots);
        self.renderer.upload_tiles(&uploads, &cleared);
    }

    /// Stream until every tile in view distance is resident (for screenshots/headless).
    pub fn settle(&mut self, max_secs: f32) {
        let t0 = Instant::now();
        loop {
            self.stream(512);
            let before = self.forest.resident_tiles();
            std::thread::sleep(std::time::Duration::from_millis(8));
            self.stream(512);
            if self.forest.pending_count() == 0 && self.forest.resident_tiles() == before {
                break;
            }
            if t0.elapsed().as_secs_f32() > max_secs {
                break;
            }
        }
    }

    /// Position of an entity in the frame of body `b` (the body it is on).
    fn entity_body_pos(&self, e: &Entity, b: usize) -> DVec3 {
        let site = &self.sites[b];
        let (x, y, z) = (e.position[0] as f64, e.position[1] as f64, e.position[2] as f64);
        if e.snap_to_ground {
            let dir = site.dir(x, z);
            let h = self.cosmos.bodies[b].data.height_dir(dir, &self.body_stamps[b]) as f64;
            dir * (site.radius + h + y)
        } else {
            site.to_body(DVec3::new(x, y, z))
        }
    }

    // ------------------------------------------------------------------ render

    /// Sun (or moonlight) for the camera: direction, colour, intensity, ambient, night factor.
    /// `sin_el` is the sine of the sun's elevation above the local horizontal.
    fn sun_light(sun: Vec3, sin_el: f32, alt: f64, radius: f64, air: f32) -> (Vec3, Vec3, f32, f32, f32) {
        // from high up the horizon dips, so the sun stays visible for longer
        let dip = (radius / (radius + alt.max(0.0))).clamp(-1.0, 1.0).acos() as f32;
        let el = (sin_el.clamp(-1.0, 1.0).asin() + dip).min(std::f32::consts::FRAC_PI_2);
        let elev = el.sin();
        // Kasten-Young air mass -> transmittance tint
        let deg = elev.max(-0.05).asin().to_degrees();
        let m = 1.0 / ((deg.to_radians()).sin().max(0.0) + 0.50572 * (deg + 6.07995).max(0.1).powf(-1.6364));
        let beta = Vec3::new(5.8e-6, 13.5e-6, 33.1e-6) * 8000.0 + Vec3::splat(21e-6 * 1200.0 * 1.1);
        let trans = Vec3::ONE.lerp(Vec3::new((-beta.x * m).exp(), (-beta.y * m).exp(), (-beta.z * m).exp()), air);
        let day = noise::smoothstep(-0.04, 0.08, elev);
        let night = 1.0 - noise::smoothstep(-0.12, 0.12, elev);
        if day > 0.01 {
            (sun, trans, 3.0 * day, 0.75, night)
        } else {
            // moonlight
            let moon = Vec3::new(-sun.x, (-sun.y).max(0.25), -sun.z).normalize();
            (moon, Vec3::new(0.55, 0.65, 1.0), 0.12, 1.0, night)
        }
    }

    pub fn build_frame(&mut self, width: u32, height: u32, with_hud: bool) -> FrameOwned {
        let fb = self.frame_body;
        let t = self.utime();
        let pos = self.cosmos.positions(t);
        let rots: Vec<DMat3> = (0..pos.len()).map(|i| self.cosmos.orientation(i, t)).collect();
        let eye = self.player.eye();
        let radius = self.cosmos.bodies[fb].def.radius;
        let cam_dir = if eye.length_squared() > 1.0 { eye.normalize() } else { DVec3::Y };
        // the render frame follows the camera in steps (a tangent frame at an anchor point)
        let (aup, aeast) = match self.anchor {
            Some((u, e)) if u.dot(cam_dir) > 0.999_987_5 => (u, e),
            Some((_, e)) => {
                let t = e - cam_dir * e.dot(cam_dir);
                (cam_dir, if t.length_squared() > 1e-12 { t.normalize() } else { universe::east_north(cam_dir).0 })
            }
            None => (cam_dir, universe::east_north(cam_dir).0),
        };
        self.anchor = Some((aup, aeast));
        let a = DMat3::from_cols(aeast, aup, aeast.cross(aup)).transpose(); // frame body -> render
        let cam_sys = pos[fb] + rots[fb] * eye;
        let alt = eye.length() - radius;

        let s = &self.settings;
        let fwd = (a * self.player.forward()).as_vec3().normalize();
        let cam_up = (a * self.player.up).as_vec3();
        let aspect = width as f32 / height.max(1) as f32;
        let fov = s.fov.to_radians();
        let proj = glam::camera::rh::proj::directx::perspective_infinite_reverse(fov, aspect, 0.1);
        let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, fwd, cam_up);
        let vp = proj * view;

        // light
        let atmosphere = self.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0);
        let in_space = if atmosphere < 0.01 { 1.0 } else { noise::smoothstep(12_000.0, 60_000.0, alt as f32) };
        let (sun_r, sin_el) = match self.cosmos.star() {
            Some(st) if st != fb => {
                let d = rots[fb].transpose() * (pos[st] - cam_sys).normalize_or_zero();
                ((a * d).as_vec3(), d.dot(cam_dir) as f32)
            }
            _ => (Vec3::new(0.3, 0.9, 0.3).normalize(), 0.9),
        };
        let (sun_dir, sun_col, sun_int, amb, night) = Self::sun_light(sun_r, sin_el, alt, radius, atmosphere * (1.0 - in_space));
        let sd = s.shadow_distance;
        let splits = [0.1, sd * 0.035, sd * 0.11, sd * 0.32, sd];
        let right = fwd.cross(cam_up).normalize();
        let up = right.cross(fwd);
        let th = (fov * 0.5).tan();
        let corners = |n: f32, f: f32| -> [Vec3; 8] {
            let mut out = [Vec3::ZERO; 8];
            let mut i = 0;
            for d in [n, f] {
                for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    out[i] = fwd * d + right * (x * d * th * aspect) + up * (y * d * th);
                    i += 1;
                }
            }
            out
        };
        // camera position relative to the anchor point (y = height above the datum)
        let cam_anchor = (a * (eye - aup * radius)).as_vec3();
        let cascades = renderer::cascade_matrices(&corners, sun_dir, &splits, self.renderer.shadow_res, -cam_anchor);
        let main_planes = renderer::frustum_planes(&vp, false, true);
        let mut cull_planes = [[Vec4::ZERO; 6]; NUM_VIEWS];
        cull_planes[0] = main_planes;
        for c in 0..4 {
            cull_planes[c + 1] = renderer::frustum_planes(&cascades[c], true, false);
        }

        // bodies handed to the GPU: the frame body first, then the nearest others
        let mut order: Vec<usize> = (0..pos.len()).filter(|&i| i != fb && self.cosmos.bodies[i].def.kind != BodyKind::Star).collect();
        order.sort_by(|&x, &y| (pos[x] - cam_sys).length_squared().partial_cmp(&(pos[y] - cam_sys).length_squared()).unwrap());
        order.insert(0, fb);
        order.truncate(MAX_GPU_BODIES);
        let mut planets: Vec<u8> = Vec::with_capacity(renderer::PLANETS_SIZE as usize);
        let mut layers = vec![procgen::GpuLayer::zeroed(); MAX_GPU_BODIES * procgen::MAX_LAYERS];
        let mut gpu_stamps: Vec<GpuStamp> = vec![];
        let mut nodes: Vec<Node> = vec![];
        let mut shadow_nodes: Vec<Node> = vec![];
        let mut shadow_ranges = [(0u32, 0u32); 4];
        let mut frames: Vec<(usize, DMat3, DVec3)> = vec![]; // body, body -> render, centre
        for gi in 0..MAX_GPU_BODIES {
            let Some(&i) = order.get(gi) else {
                planets.extend_from_slice(bytemuck::bytes_of(&BodyGpu::zeroed()));
                continue;
            };
            let (b2r, cam_i) = if i == fb { (a, eye) } else { (a * (rots[fb].transpose() * rots[i]), rots[i].transpose() * (cam_sys - pos[i])) };
            let center = -(b2r * cam_i);
            frames.push((i, b2r, center));
            let d = &self.cosmos.bodies[i].data;
            let def = &self.cosmos.bodies[i].def;
            let cw = WPos::from_d(cam_i);
            let col = |k: usize, w: f32| {
                let c = b2r.col(k);
                [c.x as f32, c.y as f32, c.z as f32, w]
            };
            let flags = d.has_water as i32 | (d.biome.vegetation as i32) << 1 | ((def.atmosphere > 0.01) as i32) << 2;
            let bi = &d.biome;
            planets.extend_from_slice(bytemuck::bytes_of(&BodyGpu {
                center: [center.x as f32, center.y as f32, center.z as f32, d.radius as f32],
                rot0: col(0, d.sea_level),
                rot1: col(1, f32::from_bits(d.seed)),
                rot2: col(2, bi.polar),
                cam_i: [cw.i.x, cw.i.y, cw.i.z, flags],
                cam_f: [cw.f.x, cw.f.y, cw.f.z, d.base],
                layers: [(gi * procgen::MAX_LAYERS) as u32, d.layers.len() as u32, d.forest_kn.0 as u32 | d.forest_kn.1 << 16, d.conifer_kn.0 as u32 | d.conifer_kn.1 << 16],
                biome0: [bi.forest_lo, bi.forest_hi, bi.treeline[0], bi.treeline[1]],
                biome1: [bi.conifer_line[0], bi.conifer_line[1], bi.snow_line[0], bi.snow_line[1]],
                tint_a: [bi.tint_a[0], bi.tint_a[1], bi.tint_a[2], 0.0],
                tint_b: [bi.tint_b[0], bi.tint_b[1], bi.tint_b[2], 0.0],
            }));
            for (k, l) in d.layers.iter().enumerate() {
                layers[gi * procgen::MAX_LAYERS + k] = *l;
            }
            for st in self.body_stamps[i].iter() {
                gpu_stamps.push(GpuStamp { ci: [st.center.i.x, st.center.i.y, st.center.i.z, gi as i32], cf: [st.center.f.x, st.center.f.y, st.center.f.z, st.radius], p: [st.height, st.kind, st.falloff, 0.0] });
            }
            let mut view = BodyView { index: gi as u32, id: i as u32, data: d, stamps: &self.body_stamps[i], cam: cam_i, center_rel: center, b2r, planes: Some(main_planes.map(|p| p.as_dvec4())), max_dist: f64::INFINITY };
            self.terrain.select(&view, &mut nodes, 8192);
            if i == fb {
                // each cascade draws only the nodes inside its own volume
                view.max_dist = sd as f64 * 1.1;
                for c in 0..4 {
                    let first = shadow_nodes.len();
                    view.planes = Some(cull_planes[c + 1].map(|p| p.as_dvec4()));
                    self.terrain.select(&view, &mut shadow_nodes, 8192);
                    shadow_ranges[c] = (first as u32, shadow_nodes.len() as u32);
                }
            }
        }
        planets.extend_from_slice(bytemuck::cast_slice(&layers));
        gpu_stamps.truncate(renderer::MAX_STAMPS);
        self.renderer.write_stamps(&gpu_stamps);
        let water_nodes: Vec<Node> = nodes.iter().filter(|n| n.info >> 31 == 1).copied().collect();

        // the grass lattice: cells on the camera's cube face, origin snapped so it rarely moves
        let data = self.cosmos.bodies[fb].data.clone();
        let mut grass = Node::zeroed();
        let mut grass_cell = [0i32; 4];
        if data.biome.vegetation {
            let (face, u, v) = dir_to_face_uv(cam_dir);
            let duv = GRASS_SPACING / (radius * std::f64::consts::FRAC_PI_4);
            let (cx, cy) = (((u + 1.0) / duv).floor() as i64, ((v + 1.0) / duv).floor() as i64);
            let (ox, oy) = (cx.div_euclid(64) * 64, cy.div_euclid(64) * 64);
            let uv0 = [(-1.0 + ox as f64 * duv) as f32, (-1.0 + oy as f64 * duv) as f32];
            let origin = cube_dir(face, uv0[0] as f64, uv0[1] as f64) * radius;
            let wp = WPos::from_d(origin);
            grass = Node {
                center_rel: (a * (origin - eye)).as_vec3().to_array(),
                half: duv as f32,
                uv0,
                morph_start: (cx - ox) as f32,
                morph_end: (cy - oy) as f32,
                pos_i: wp.i.to_array(),
                info: face as u32,
                pos_f: wp.f.to_array(),
                cell: GRASS_SPACING as f32,
            };
            grass_cell = [ox as i32, oy as i32, 0, face as i32];
        }
        planets.extend_from_slice(bytemuck::bytes_of(&grass));
        planets.extend_from_slice(bytemuck::cast_slice(&grass_cell));

        // vegetation tiles: one camera-relative transform per slot
        let mut tile_xf = vec![TileXf::zeroed(); self.forest.total_slots as usize];
        for (slot, geo) in self.forest.tiles() {
            if let Some(x) = tile_xf.get_mut(slot as usize) {
                *x = TileXf::new(a * geo.frame, a * (geo.origin - eye));
            }
        }
        // agent-placed trees live in the site frame of the frame body
        let site = self.sites[fb];
        let site_frame = DMat3::from_cols(site.east, site.up, site.south);
        let site_origin = site.up * site.radius;
        if let Some(x) = tile_xf.get_mut(self.forest.extra_slot as usize) {
            *x = TileXf::new(a * site_frame, a * (site_origin - eye));
        }

        // entities
        let mut ents = vec![];
        let list: Vec<Entity> = self.scripts.ctx.borrow().entities.clone();
        let mut extra = vec![];
        for e in &list {
            let bi = self.body_or_home(&e.body);
            let Some(&(_, b2r, center)) = frames.iter().find(|f| f.0 == bi) else { continue };
            let wp = self.entity_body_pos(e, bi);
            if let Some(sp) = e.mesh.strip_prefix("tree:") {
                if let Some(ai) = self.archetypes.iter().position(|a| a.species.name == sp) {
                    if bi == fb {
                        let lp = (site_frame.transpose() * (wp - site_origin)).as_vec3();
                        extra.push(crate::forest::Instance::new(lp, ai as u32, (e.rotation[0] / 360.0).rem_euclid(1.0), e.scale[1]));
                    }
                    continue;
                }
            }
            let Some(mesh) = self.mesh_for(&e.mesh) else { continue };
            let rel = (b2r * wp + center).as_vec3();
            if rel.length() > 400_000.0 {
                continue;
            }
            let (ex, eu, ez) = self.sites[bi].axes_at(wp);
            let frame = (b2r * DMat3::from_cols(ex, eu, ez)).as_mat3();
            let model = Mat4::from_translation(rel) * Mat4::from_mat3(frame) * Mat4::from_scale_rotation_translation(Vec3::from(e.scale), e.rotation_quat(), Vec3::ZERO);
            ents.push(EntityDraw { mesh, gpu: EntGpu { model: model.to_cols_array_2d(), color: [e.color[0], e.color[1], e.color[2], 1.0], params: [e.emissive, 0.0, 0.0, 0.0] } });
        }
        extra.truncate(crate::forest::TILE_CAP);
        let extra_changed = extra.len() != self.forest.extra.len() || extra.iter().zip(self.forest.extra.iter()).any(|(a, b)| a.pos != b.pos || a.packed != b.packed);
        if extra_changed {
            self.forest.extra = extra;
            let up = crate::forest::Upload { slot: self.forest.extra_slot, instances: Arc::new(self.forest.extra.clone()) };
            self.renderer.upload_tiles(&[up], &[]);
        }
        let s = &self.settings;
        let exposure = s.exposure * (1.0 + 5.0 * night) * self.exposure_adapt;
        let tree_max = self.forest.layer_radius(0);
        let planet_c = -(a * eye);
        let inertial = rots[fb] * a.transpose(); // render -> star system
        let row = |k: usize| {
            let r = inertial.row(k);
            [r.x as f32, r.y as f32, r.z as f32, 0.0]
        };
        let globals = Globals {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cascade_vp: [cascades[0].to_cols_array_2d(), cascades[1].to_cols_array_2d(), cascades[2].to_cols_array_2d(), cascades[3].to_cols_array_2d()],
            cam_pos: [cam_anchor.x, cam_anchor.y, cam_anchor.z, self.time as f32],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_int],
            sun_color: [sun_col.x, sun_col.y, sun_col.z, amb],
            fog: [s.fog_density, s.fog_falloff, exposure, s.wind],
            screen: [width as f32, height as f32, 1.0 / width as f32, (fov * 0.5).tan() * 2.0 / height as f32],
            lod: [s.lod0, s.lod1, s.lod2, tree_max],
            world: [radius as f32, if data.has_water { data.sea_level } else { 0.0 }, f32::from_bits(data.seed), gpu_stamps.len() as f32],
            cascade_splits: [splits[1], splits[2], splits[3], splits[4]],
            misc: [s.canopy_height, s.grass_distance, s.shadow_strength, if self.renderer.msaa > 1 { 1.0 } else { 0.0 }],
            frustum: main_planes.map(|p| p.to_array()),
            planet: [planet_c.x as f32, planet_c.y as f32, planet_c.z as f32, radius as f32],
            space: [alt as f32, atmosphere, frames.len() as f32, in_space],
            inertial: [row(0), row(1), row(2)],
        };
        let grass_radius = if data.biome.vegetation && (alt as f32) < data.max_height + 200.0 { s.grass_distance } else { 0.0 };
        let glyphs = if with_hud { self.hud_glyphs(width, height) } else { vec![] };
        let srgb = self.renderer.out_format.is_srgb();
        let s = &self.settings;
        FrameOwned {
            globals,
            main_vp: vp,
            cascade_vp: cascades,
            cull_planes,
            nodes,
            shadow_nodes,
            shadow_ranges,
            water_nodes,
            planets,
            tile_xf,
            entities: ents,
            glyphs,
            post: [exposure, s.saturation, 0.35, if srgb { 1.0 } else { 0.0 }],
            grass_radius,
            lod_d: [s.lod0, s.lod1, s.lod2, tree_max],
            ground_d: self.forest.layer_radius(1),
        }
    }

    fn mesh_for(&mut self, name: &str) -> Option<renderer::MeshRange> {
        if let Some(m) = self.renderer.ent_meshes.get(name) {
            return Some(*m);
        }
        if self.mesh_failures.contains_key(name) {
            return None;
        }
        if let Some(sp) = name.strip_prefix("tree:") {
            if let Some(a) = self.archetypes.iter().find(|a| a.species.name == sp) {
                let m = a.lods[0].clone();
                return Some(self.renderer.add_entity_mesh(name, &m));
            }
        }
        match scene::load_gltf(name) {
            Ok(m) => {
                self.console.print(format!("loaded mesh {name}: {} triangles", m.triangles()));
                Some(self.renderer.add_entity_mesh(name, &m))
            }
            Err(e) => {
                self.console.print(format!("mesh '{name}' failed: {e}"));
                self.mesh_failures.insert(name.to_string(), e.to_string());
                None
            }
        }
    }

    pub fn render_to(&mut self, out: &wgpu::TextureView, w: u32, h: u32) {
        let hud = self.settings.hud;
        let f = self.build_frame(w, h, hud);
        self.renderer.stats.resident_tiles = self.forest.resident_tiles() as u32;
        self.renderer.stats.resident_instances = self.forest.instance_count() as u32;
        self.renderer.render(&f.as_frame(), out);
    }

    pub fn screenshot(&mut self, w: u32, h: u32, hud: bool) -> image::RgbaImage {
        let (ow, oh) = (self.renderer.width, self.renderer.height);
        if (w, h) != (ow, oh) {
            self.renderer.resize(w, h);
        }
        let f = self.build_frame(w, h, hud);
        let img = self.renderer.render_to_image(&f.as_frame());
        if (w, h) != (ow, oh) {
            self.renderer.resize(ow, oh);
        }
        img
    }

    fn save_screenshot(&mut self, path: Option<String>, w: u32, h: u32, hud: bool) -> Result<String, String> {
        let img = self.screenshot(w, h, hud);
        let path = match path {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                std::fs::create_dir_all(&self.screenshot_dir).map_err(|e| e.to_string())?;
                self.screenshot_dir.join(format!("shot_{}.png", self.started.elapsed().as_millis()))
            }
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        img.save(&path).map_err(|e| e.to_string())?;
        Ok(std::fs::canonicalize(&path).unwrap_or(path).display().to_string())
    }

    // ------------------------------------------------------------------ HUD

    fn hud_glyphs(&self, w: u32, h: u32) -> Vec<Glyph> {
        let mut g = vec![];
        let scale = if h >= 1300 { 3.0 } else { 2.0 };
        let cw = 8.0 * scale;
        let lh = 10.0 * scale;
        let mut text = |x: f32, y: f32, s: &str, col: u32, g: &mut Vec<Glyph>| {
            for (i, ch) in s.chars().enumerate() {
                let c = ch as u32;
                if c == 32 || c >= 128 {
                    continue;
                }
                g.push(Glyph { pos: [x + i as f32 * cw, y], size: [cw, cw], ch: c, color: col, _pad: [0; 2] });
            }
        };
        let panel = |x: f32, y: f32, pw: f32, ph: f32, col: u32, g: &mut Vec<Glyph>| g.push(Glyph { pos: [x, y], size: [pw, ph], ch: 0, color: col, _pad: [0; 2] });
        let white = 0xffff_ffffu32;
        let dim = 0xffc8_d2d2u32;
        let yellow = 0xff60_e0ffu32;
        let p = self.player_local();
        let (lat, lon) = universe::latlon_from_dir(self.player.pos);
        let mode = match self.player.mode {
            Mode::Walk => {
                if self.input.run {
                    "RUN"
                } else {
                    "WALK"
                }
            }
            Mode::Fly => "FLY",
            Mode::Noclip => "NOCLIP",
            Mode::Orbit => "ORBIT",
        };
        let tod = self.settings.time_of_day;
        let lines = [
            format!("AUTBOT ENGINE {VERSION}  {:.0} FPS  {:.2} ms", self.fps, self.frame_ms),
            format!("pos {:.0} {:.0} {:.0}  {}  speed {:.1} m/s", p.x, p.y, p.z, mode, self.player.vel.length()),
            format!("{}  lat {:.3} lon {:.3}  alt {:.0} m  time {:02}:{:02}  trees to {:.1} km", self.cosmos.bodies[self.frame_body].def.name, lat, lon, p.y, tod as u32, ((tod.fract()) * 60.0) as u32, self.forest.layer_radius(0) / 1000.0),
            format!("tiles {}  instances {}  nodes {}  draws {}", self.forest.resident_tiles(), self.forest.instance_count(), self.renderer.stats.terrain_nodes, self.renderer.stats.draw_calls),
        ];
        panel(6.0, 6.0, cw * 76.0, lh * lines.len() as f32 + 8.0, 0x8000_0000, &mut g);
        for (i, l) in lines.iter().enumerate() {
            text(12.0, 12.0 + i as f32 * lh, l, if i == 0 { yellow } else { white }, &mut g);
        }
        if !self.console.open {
            let hint = "` console   F fly   N noclip   Shift run   Space jump   F1 hud   F2 screenshot";
            text(12.0, h as f32 - lh - 6.0, hint, dim, &mut g);
        } else {
            let rows = 14usize;
            let top = h as f32 - lh * (rows as f32 + 2.0) - 12.0;
            panel(0.0, top, w as f32, h as f32 - top, 0xc010_0c08, &mut g);
            let start = self.console.log.len().saturating_sub(rows);
            for (i, l) in self.console.log[start..].iter().enumerate() {
                let max = (w as f32 / cw) as usize - 2;
                let l: String = l.chars().take(max).collect();
                text(10.0, top + 6.0 + i as f32 * lh, &l, dim, &mut g);
            }
            let caret = if (self.time * 2.0) as i64 % 2 == 0 { "_" } else { " " };
            text(10.0, h as f32 - lh - 8.0, &format!("> {}{}", self.console.input, caret), yellow, &mut g);
        }
        // crosshair
        text(w as f32 * 0.5 - cw * 0.5, h as f32 * 0.5 - cw * 0.5, "+", 0xa0ff_ffff, &mut g);
        g
    }

    // ------------------------------------------------------------------ commands

    fn need_admin(&self) -> Result<(), String> {
        if self.admin {
            Ok(())
        } else {
            Err("admin commands are disabled (use 'admin on')".into())
        }
    }

    pub fn set_stamps(&mut self, stamps: Vec<StampDef>) {
        self.stamps = stamps;
        self.compile_stamps();
    }

    pub fn add_stamp(&mut self, st: StampDef) {
        self.stamps.push(st);
        self.compile_stamps();
    }

    /// Name to store on things placed on the body the player is on ("" for the home planet).
    fn frame_body_name(&self) -> String {
        if self.frame_body == self.cosmos.home {
            String::new()
        } else {
            self.cosmos.bodies[self.frame_body].def.name.clone()
        }
    }

    pub fn apply_settings_change(&mut self, old: &Settings) {
        let s = self.settings.clone();
        if s.planet_radius != old.planet_radius {
            if let Err(e) = self.set_universe(Universe::default_system(s.seed, s.planet_radius.max(2000.0) as f64)) {
                self.console.print(format!("planet_radius: {e}"));
            }
            self.spawn_player_default();
        } else if s.seed != old.seed || s.water_level != old.water_level {
            let mut u = self.cosmos.universe.clone();
            if s.seed != old.seed {
                // a new world: choose a new spawn site
                let home = self.cosmos.home;
                if let Some(b) = u.system_mut().and_then(|sys| sys.bodies.get_mut(home)) {
                    b.spawn = None;
                }
            }
            let local = self.player_local();
            let on_home = self.frame_body == self.cosmos.home;
            if let Err(e) = self.set_universe(u) {
                self.console.print(format!("universe: {e}"));
            }
            if on_home {
                self.set_player_local(local.x, local.y, local.z);
            } else {
                self.spawn_player_default();
            }
        } else if s.tree_distance != old.tree_distance || s.ground_distance != old.ground_distance {
            self.configure_forest();
        }
        if s.shadow_resolution != old.shadow_resolution {
            self.renderer.set_shadow_resolution(s.shadow_resolution);
        }
        if s.msaa != old.msaa {
            self.console.print("msaa change takes effect after restart (saved in settings)");
        }
    }

    pub fn exec(&mut self, line: &str) -> Result<String, String> {
        let line = line.trim();
        if line.is_empty() {
            return Ok(String::new());
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        let cmd = parts[0].trim_start_matches('/').to_lowercase();
        let args = &parts[1..];
        let f = |i: usize| -> Result<f32, String> { args.get(i).ok_or(format!("missing argument {}", i + 1))?.parse::<f32>().map_err(|e| e.to_string()) };
        let p = self.player_local();
        let (px, pz) = (p.x as f32, p.z as f32);
        match cmd.as_str() {
            "help" => Ok(HELP.to_string()),
            "fly" => {
                self.need_admin()?;
                self.player.mode = if self.player.mode == Mode::Fly { Mode::Walk } else { Mode::Fly };
                Ok(format!("mode: {:?}", self.player.mode))
            }
            "noclip" => {
                self.need_admin()?;
                self.player.mode = if self.player.mode == Mode::Noclip { Mode::Walk } else { Mode::Noclip };
                Ok(format!("mode: {:?}", self.player.mode))
            }
            "walk" => {
                self.player.mode = Mode::Walk;
                Ok("mode: Walk".into())
            }
            "speed" => {
                self.need_admin()?;
                match args.first() {
                    Some(&"walk") => self.player.walk_speed = f(1)?,
                    Some(&"run") => self.player.run_speed = f(1)?,
                    Some(&"jump") => self.player.jump_speed = f(1)?,
                    _ => self.player.fly_speed = f(0)?,
                }
                Ok(format!("walk {:.1}  run {:.1}  fly {:.1}  jump {:.1}", self.player.walk_speed, self.player.run_speed, self.player.fly_speed, self.player.jump_speed))
            }
            "tp" | "teleport" => {
                self.need_admin()?;
                if matches!(args.first(), Some(&"ll") | Some(&"latlon")) {
                    let (lat, lon) = (f(1)? as f64, f(2)? as f64);
                    let alt = args.get(3).and_then(|v| v.parse::<f64>().ok());
                    self.place_latlon(lat, lon, Some(alt.unwrap_or(1.0)));
                    return Ok(format!("teleported to lat {lat:.3} lon {lon:.3}, {:.0} m above the ground", alt.unwrap_or(1.0)));
                }
                let x = f(0)?;
                let z = f(1)?;
                let y = args.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or_else(|| self.ground(x, z) + 1.0);
                self.set_player_local(x as f64, y as f64, z as f64);
                Ok(format!("teleported to {x:.0} {y:.0} {z:.0}"))
            }
            "goto" => {
                self.need_admin()?;
                let name = args.first().ok_or("usage: goto <body>   (see 'bodies')")?;
                let b = self.body_index(name)?;
                if self.cosmos.bodies[b].def.kind == BodyKind::Star {
                    return Err("that is a star; pick a planet or moon".into());
                }
                self.goto_body(b);
                if let (Ok(lat), Ok(lon)) = (f(1), f(2)) {
                    self.place_latlon(lat as f64, lon as f64, Some(f(3).unwrap_or(1.0) as f64));
                }
                Ok(format!("now on {}", self.cosmos.bodies[b].def.name))
            }
            "orbit" => {
                self.need_admin()?;
                let b = &self.cosmos.bodies[self.frame_body];
                let name = b.def.name.clone();
                let r0 = b.def.radius;
                let alt = args.first().and_then(|v| v.parse::<f64>().ok()).unwrap_or(r0 * 0.25).max(b.data.max_height as f64 + 500.0);
                let r = r0 + alt;
                let v = (universe::G_CONST * b.mass / r).sqrt();
                let period = std::f64::consts::TAU * r / v.max(1e-6);
                let dir = self.player.up;
                self.set_player_body_pos(dir * r);
                self.player.vel = self.player.heading * v;
                self.player.mode = Mode::Orbit;
                Ok(format!("circular orbit {:.1} km above {}: {:.0} m/s, one lap every {:.1} min (movement keys are thrusters; 'fly' to leave)", alt / 1000.0, name, v, period / 60.0))
            }
            "bodies" => {
                let t = self.utime();
                let pos = self.cosmos.positions(t);
                let me = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
                Ok(self
                    .cosmos
                    .bodies
                    .iter()
                    .enumerate()
                    .map(|(i, b)| {
                        format!(
                            "{}{}  {:?}  radius {:.0} km  g {:.2}  {}  {:.0} km away",
                            if i == self.frame_body { "* " } else { "  " },
                            b.def.name,
                            b.def.kind,
                            b.def.radius / 1000.0,
                            self.cosmos.gravity(i, b.def.radius),
                            if b.def.preset.is_empty() || b.def.terrain.is_some() { "custom" } else { b.def.preset.as_str() },
                            (pos[i] - me).length() / 1000.0
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "up" => {
                self.need_admin()?;
                let d = f(0).unwrap_or(100.0);
                self.player.pos += self.player.up * d as f64;
                if self.player.mode == Mode::Walk {
                    self.player.mode = Mode::Fly;
                }
                Ok(format!("now at height {:.0}", self.player_local().y))
            }
            "look" => {
                self.set_yaw_deg(f(0)?);
                self.player.pitch = f(1).unwrap_or(0.0).to_radians().clamp(-1.55, 1.55);
                Ok(String::new())
            }
            "pos" => {
                let (lat, lon) = universe::latlon_from_dir(self.player.pos);
                Ok(format!(
                    "{:.1} {:.1} {:.1}  yaw {:.0} pitch {:.0}  ground {:.1}  |  {} lat {:.4} lon {:.4} alt {:.1}",
                    p.x,
                    p.y,
                    p.z,
                    self.yaw_deg(),
                    self.player.pitch.to_degrees(),
                    self.ground(px, pz),
                    self.cosmos.bodies[self.frame_body].def.name,
                    lat,
                    lon,
                    p.y
                ))
            }
            "time" => {
                if let Ok(t) = f(0) {
                    self.settings.time_of_day = t.rem_euclid(24.0);
                }
                Ok(format!("time of day {:.2}", self.settings.time_of_day))
            }
            "timescale" => {
                self.settings.time_scale = f(0)?;
                Ok(format!("time scale {} (game seconds per real second)", self.settings.time_scale))
            }
            "set" => {
                let key = args.first().ok_or("usage: set <key> <value>")?;
                let raw = args[1..].join(" ");
                let v: Value = serde_json::from_str(&raw).unwrap_or(Value::String(raw.clone()));
                let old = self.settings.clone();
                self.settings.set_field(key, v)?;
                self.apply_settings_change(&old);
                Ok(format!("{key} = {}", serde_json::to_value(&self.settings).unwrap()[*key]))
            }
            "get" => {
                let key = args.first().ok_or("usage: get <key>")?;
                Ok(serde_json::to_value(&self.settings).unwrap().get(*key).map(|v| format!("{key} = {v}")).unwrap_or(format!("unknown setting {key}")))
            }
            "settings" => Ok(serde_json::to_string_pretty(&self.settings).unwrap()),
            "preset" => {
                let old = self.settings.clone();
                if !self.settings.apply_preset(args.first().copied().unwrap_or("")) {
                    return Err("presets: low medium high ultra".into());
                }
                self.apply_settings_change(&old);
                Ok(format!("preset {}", args[0]))
            }
            "seed" => {
                let old = self.settings.clone();
                self.settings.seed = f(0)? as u32;
                self.apply_settings_change(&old);
                self.spawn_player_default();
                Ok(format!("world seed {}", self.settings.seed))
            }
            "respawn" => {
                self.spawn_player_default();
                Ok("respawned".into())
            }
            "spawn" => {
                let mesh = args.first().ok_or("usage: spawn <mesh> [x y z]")?.to_string();
                let pos = if args.len() >= 4 {
                    [f(1)?, f(2)?, f(3)?]
                } else {
                    let q = self.site().to_local(self.player.pos + self.player.heading * 5.0);
                    [q.x as f32, self.ground(q.x as f32, q.z as f32) + 0.5, q.z as f32]
                };
                let id = self.spawn_entity(Entity { mesh: mesh.clone(), position: pos, body: self.frame_body_name(), ..Default::default() });
                Ok(format!("spawned {mesh} id {id}"))
            }
            "delete" | "despawn" => {
                let id = f(0)? as u32;
                let mut c = self.scripts.ctx.borrow_mut();
                let n = c.entities.len();
                c.entities.retain(|e| e.id != id);
                Ok(if c.entities.len() < n { format!("deleted {id}") } else { format!("no entity {id}") })
            }
            "entities" => {
                let c = self.scripts.ctx.borrow();
                Ok(c.entities.iter().map(|e| format!("{} {} {} at {:.0} {:.0} {:.0}", e.id, e.name, e.mesh, e.position[0], e.position[1], e.position[2])).collect::<Vec<_>>().join("\n"))
            }
            "flatten" | "raise" | "clear" => {
                self.need_admin()?;
                let radius = f(0).unwrap_or(20.0);
                let (kind, height) = match cmd.as_str() {
                    "flatten" => (0.0, f(1).unwrap_or(self.ground(px, pz))),
                    "raise" => (1.0, f(1).unwrap_or(5.0)),
                    _ => (2.0, 0.0),
                };
                self.add_stamp(StampDef { x: px, z: pz, radius, height, kind, falloff: radius * 0.5, body: self.frame_body_name() });
                Ok(format!("{cmd} r={radius} at {:.0} {:.0}", p.x, p.z))
            }
            "undo_terrain" => {
                self.stamps.pop();
                self.compile_stamps();
                Ok("removed last terrain edit".into())
            }
            "census" => {
                let r = f(0).unwrap_or(100.0);
                let c = self.forest.census(self.player.up * self.body().radius, r);
                let names: Vec<String> = self.archetypes.iter().enumerate().map(|(i, a)| format!("{} {}", a.species.name, c[i])).collect();
                Ok(format!("within {r} m: {}", names.join(", ")))
            }
            "screenshot" | "shot" => {
                let (w, h) = (self.renderer.width, self.renderer.height);
                self.save_screenshot(args.first().map(|s| s.to_string()), w, h, false).map(|p| format!("saved {p}"))
            }
            "script" | "eval" => {
                let src = line[parts[0].len()..].trim();
                self.scripts.eval(src)
            }
            "save" => {
                let path = args.first().ok_or("usage: save <path.json>")?;
                std::fs::write(path, serde_json::to_string_pretty(&self.scene_json()).unwrap()).map_err(|e| e.to_string())?;
                Ok(format!("saved scene to {path}"))
            }
            "load" => {
                let path = args.first().ok_or("usage: load <path.json>")?;
                let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                self.load_scene(&v)?;
                Ok(format!("loaded {path}"))
            }
            "admin" => {
                self.admin = !matches!(args.first(), Some(&"off") | Some(&"0") | Some(&"false"));
                Ok(format!("admin {}", if self.admin { "on" } else { "off" }))
            }
            "hud" => {
                self.settings.hud = !self.settings.hud;
                Ok(String::new())
            }
            "clearlog" | "cls" => {
                self.console.log.clear();
                Ok(String::new())
            }
            "quit" | "exit" => {
                self.quit = true;
                Ok("bye".into())
            }
            _ => Err(format!("unknown command '{cmd}' (try 'help')")),
        }
    }

    pub fn spawn_entity(&mut self, mut e: Entity) -> u32 {
        let mut c = self.scripts.ctx.borrow_mut();
        let id = c.entities.iter().map(|e| e.id).max().unwrap_or(0).max(c.next_id) + 1;
        c.next_id = id;
        e.id = id;
        if e.name.is_empty() {
            e.name = format!("{}_{}", e.mesh.rsplit(['/', '\\']).next().unwrap_or("entity"), id);
        }
        c.entities.push(e);
        id
    }

    fn player_json(&self) -> Value {
        let site = self.site();
        let p = self.player.pos;
        let local = site.to_local(p);
        let eye = site.to_local(self.player.eye());
        let (ex, up, ez) = site.axes_at(p);
        let v = self.player.vel;
        let (lat, lon) = universe::latlon_from_dir(p);
        let g = self.body().height_dir(p.normalize_or_zero(), &self.body_stamps[self.frame_body]) as f64;
        json!({
            "position": round3(local), "eye": round3(eye), "yaw_deg": self.yaw_deg(), "pitch_deg": self.player.pitch.to_degrees(),
            "mode": self.player.mode, "on_ground": self.player.on_ground, "velocity": round3(DVec3::new(v.dot(ex), v.dot(up), v.dot(ez))),
            "body": self.cosmos.bodies[self.frame_body].def.name, "lat": lat, "lon": lon, "altitude": local.y, "height_above_ground": local.y - g,
            "body_position": round3(p),
        })
    }

    pub fn scene_json(&self) -> Value {
        let c = self.scripts.ctx.borrow();
        let pj = self.player_json();
        json!({
            "engine": "autbot",
            "version": VERSION,
            "settings": self.settings,
            "universe": self.cosmos.universe,
            "day": self.day,
            "terrain_edits": self.stamps,
            "entities": c.entities,
            "scripts": self.scripts.globals.iter().map(|(n, s)| json!({"name": n, "source": s})).collect::<Vec<_>>(),
            "player": {"body": pj["body"], "position": pj["position"], "yaw": pj["yaw_deg"], "pitch": pj["pitch_deg"], "mode": self.player.mode},
        })
    }

    /// Load a scene. Scenes written for the flat world (no `universe` key) are
    /// placed at the home planet's spawn site: their heights are re-based from
    /// the old terrain to the planet's, so things stay on the ground.
    pub fn load_scene(&mut self, v: &Value) -> Result<(), String> {
        let legacy = v.get("universe").is_none();
        if let Some(s) = v.get("settings") {
            let old = self.settings.clone();
            self.settings = serde_json::from_value(s.clone()).map_err(|e| format!("settings: {e}"))?;
            if self.settings.shadow_resolution != old.shadow_resolution {
                self.renderer.set_shadow_resolution(self.settings.shadow_resolution);
            }
        }
        let universe = match v.get("universe") {
            Some(u) => serde_json::from_value(u.clone()).map_err(|e| format!("universe: {e}"))?,
            None => Universe::default_system(self.settings.seed, self.settings.planet_radius.max(2000.0) as f64),
        };
        self.day = v.get("day").and_then(|d| d.as_f64()).unwrap_or(0.0);
        if let Some(st) = v.get("terrain_edits") {
            self.stamps = serde_json::from_value(st.clone()).map_err(|e| format!("terrain_edits: {e}"))?;
        }
        if legacy {
            // flatten heights are re-based before the stamps apply
            self.stamps.iter_mut().for_each(|s| s.height += 1.0e7 * (s.kind < 0.5) as i32 as f32);
        }
        self.set_universe(universe)?;
        let old_world = noise::WorldParams { seed: self.settings.seed, size: self.settings.world_size, water_level: self.settings.water_level };
        let old_ground = |x: f32, z: f32, stamps: &[noise::Stamp]| noise::terrain_height(Vec2::new(x, z), &old_world, stamps);
        let mut old_stamps: Vec<noise::Stamp> = vec![];
        if legacy {
            let home = self.cosmos.home;
            let mut stamps = std::mem::take(&mut self.stamps);
            for i in 0..stamps.len() {
                let st = &mut stamps[i];
                if st.kind < 0.5 {
                    st.height -= 1.0e7;
                    let old_h = st.height;
                    // the ground under the edit on the planet, with the earlier edits applied
                    self.stamps = stamps[..i].to_vec();
                    self.compile_stamps();
                    let st = &mut stamps[i];
                    st.height = self.ground_on(home, st.x as f64, st.z as f64) + (old_h - old_ground(st.x, st.z, &old_stamps));
                    old_stamps.push(noise::Stamp { x: st.x, z: st.z, radius: st.radius, height: old_h, kind: st.kind, falloff: st.falloff, _pad0: 0.0, _pad1: 0.0 });
                } else if st.kind < 1.5 {
                    old_stamps.push(noise::Stamp { x: st.x, z: st.z, radius: st.radius, height: st.height, kind: st.kind, falloff: st.falloff, _pad0: 0.0, _pad1: 0.0 });
                }
            }
            self.stamps = stamps;
            self.compile_stamps();
        }
        if let Some(es) = v.get("entities") {
            let mut ents: Vec<Entity> = serde_json::from_value(es.clone()).map_err(|e| format!("entities: {e}"))?;
            if legacy {
                let home = self.cosmos.home;
                for e in ents.iter_mut().filter(|e| !e.snap_to_ground) {
                    e.position[1] += self.ground_on(home, e.position[0] as f64, e.position[2] as f64) - old_ground(e.position[0], e.position[2], &old_stamps);
                }
            }
            self.scripts.ctx.borrow_mut().entities = ents;
            self.script_inited.clear();
        }
        if let Some(sc) = v.get("scripts").and_then(|s| s.as_array()) {
            self.scripts.globals = sc.iter().filter_map(|s| Some((s["name"].as_str()?.to_string(), s["source"].as_str()?.to_string()))).collect();
        }
        self.spawn_player_default();
        if let Some(pl) = v.get("player") {
            if let Some(b) = pl.get("body").and_then(|b| b.as_str()) {
                let b = self.body_index(b)?;
                self.goto_body(b);
            }
            if let Some(p) = pl.get("position").and_then(|p| serde_json::from_value::<[f64; 3]>(p.clone()).ok()) {
                let mut y = p[1];
                if legacy {
                    y += (self.ground(p[0] as f32, p[2] as f32) - old_ground(p[0] as f32, p[2] as f32, &old_stamps)) as f64;
                }
                self.set_player_local(p[0], y, p[2]);
            }
            if let Some(y) = pl.get("yaw").and_then(|v| v.as_f64()) {
                self.set_yaw_deg(y as f32);
            }
            if let Some(y) = pl.get("pitch").and_then(|v| v.as_f64()) {
                self.player.pitch = (y as f32).to_radians().clamp(-1.55, 1.55);
            }
            if let Some(m) = pl.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
                self.player.mode = m;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ API

    pub fn state_json(&self) -> Value {
        let fb = self.frame_body;
        let data = self.body();
        let dir = self.player.pos.normalize_or_zero();
        let up = dir.as_vec3();
        let h = data.height_dir(dir, &self.body_stamps[fb]);
        let n = data.normal_dir(dir, &self.body_stamps[fb], 1.0);
        json!({
            "player": self.player_json(),
            "ground_height": h,
            "forest_density_here": data.forest_density(WPos::from_d(dir * data.radius), up, h, 1.0 - n.dot(up)),
            "body": {"name": data.name, "radius": data.radius, "gravity": self.cosmos.gravity(fb, self.player.pos.length()), "sea_level": if data.has_water { json!(data.sea_level) } else { Value::Null }},
            "time_of_day": self.settings.time_of_day,
            "day": self.day,
            "sim_time": self.time,
            "fps": self.fps,
            "frame_ms": self.frame_ms,
            "gpu": self.renderer.adapter_name,
            "resolution": [self.renderer.width, self.renderer.height],
            "streaming": {"resident_tiles": self.forest.resident_tiles(), "pending_tiles": self.forest.pending_count(), "instances": self.forest.instance_count()},
            "render": self.renderer.stats,
            "entities": self.scripts.ctx.borrow().entities.len(),
            "terrain_edits": self.stamps.len(),
            "admin": self.admin,
        })
    }

    /// Handle an API request. Returns None when the reply is deferred.
    pub fn handle_api(&mut self, req: ApiRequest) {
        let ApiRequest { method, params, reply } = req;
        if method == "wait" {
            let secs = params["seconds"].as_f64().unwrap_or(1.0);
            self.deferred.push(Deferred { until: self.time + secs, reply, result: json!({"waited": secs}) });
            return;
        }
        let r = self.api(&method, &params);
        let _ = reply.send(r);
    }

    /// Shared camera placement of `screenshot` and `set_camera`.
    /// Local: x, z, y. Planet-aware: body, lat, lon, alt (metres above the ground).
    fn api_camera(&mut self, p: &Value, eye: bool) -> Result<(), String> {
        let num = |k: &str| p.get(k).and_then(|v| v.as_f64());
        if let Some(name) = p.get("body").and_then(|b| b.as_str()) {
            let b = self.body_index(name)?;
            if b != self.frame_body {
                self.goto_body(b);
            }
        }
        if num("lat").is_some() || num("lon").is_some() {
            let (lat0, lon0) = universe::latlon_from_dir(self.player.pos);
            self.place_latlon(num("lat").unwrap_or(lat0), num("lon").unwrap_or(lon0), Some(num("alt").unwrap_or(if eye { 0.0 } else { 0.0 })));
            if num("alt").is_some() && self.player.mode == Mode::Walk {
                self.player.mode = Mode::Fly;
            }
        } else if num("x").is_some() || num("z").is_some() || num("y").is_some() {
            let cur = self.player_local();
            let x = num("x").unwrap_or(cur.x);
            let z = num("z").unwrap_or(cur.z);
            let g = self.ground(x as f32, z as f32) as f64;
            let y = match (num("y"), eye) {
                (Some(y), true) => y - self.player.eye_height as f64,
                (Some(y), false) => y,
                (None, _) => g,
            };
            self.set_player_local(x, y, z);
            if eye && num("y").is_some() && self.player.mode == Mode::Walk {
                self.player.mode = Mode::Fly;
            }
        } else if let Some(alt) = num("alt") {
            let (lat, lon) = universe::latlon_from_dir(self.player.pos);
            self.place_latlon(lat, lon, Some(alt));
        }
        if let Some(yaw) = num("yaw") {
            self.set_yaw_deg(yaw as f32);
        }
        if let Some(pitch) = num("pitch") {
            self.player.pitch = (pitch as f32).to_radians().clamp(-1.55, 1.55);
        }
        if let Some(t) = p.get("look_at").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok()) {
            let target = self.site().to_body(DVec3::from(t));
            self.player.look_at(target);
        }
        if let Some(m) = p.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
            self.player.mode = m;
        }
        Ok(())
    }

    /// Body named by `params.body`, or the one the player is on.
    fn api_body(&self, p: &Value) -> Result<usize, String> {
        match p.get("body").and_then(|b| b.as_str()) {
            Some(name) => self.body_index(name),
            None => Ok(self.frame_body),
        }
    }

    fn body_name_for(&self, b: usize) -> String {
        if b == self.cosmos.home {
            String::new()
        } else {
            self.cosmos.bodies[b].def.name.clone()
        }
    }

    fn terrain_info(&self, b: usize, dir: DVec3) -> Value {
        let d = &self.cosmos.bodies[b].data;
        let st = &self.body_stamps[b];
        let up = dir.as_vec3();
        let h = d.height_dir(dir, st);
        let n = d.normal_dir(dir, st, 1.0);
        let slope = 1.0 - n.dot(up);
        let wp = WPos::from_d(dir * d.radius);
        let dens = d.forest_density(wp, up, h, slope) * if procgen::cleared(wp, st) { 0.0 } else { 1.0 };
        let l = self.sites[b].to_local(dir * d.radius);
        let (lat, lon) = universe::latlon_from_dir(dir);
        json!({"x": l.x, "z": l.z, "lat": lat, "lon": lon, "height": h, "slope_deg": n.dot(up).clamp(-1.0, 1.0).acos().to_degrees(), "forest_density": dens,
               "biome": d.biome_name(wp, up, h, slope), "underwater": d.has_water && h < d.sea_level, "body": d.name})
    }

    /// Replace or add a body definition and rebuild the universe, keeping the player in place when possible.
    fn edit_bodies(&mut self, edit: impl FnOnce(&mut Vec<universe::Body>) -> Result<(), String>) -> Result<(), String> {
        let mut u = self.cosmos.universe.clone();
        let sys = u.system_mut().ok_or("no active star system")?;
        edit(&mut sys.bodies)?;
        let name = self.cosmos.bodies[self.frame_body].def.name.clone();
        let local = self.player_local();
        let yaw = self.yaw_deg();
        let mode = self.player.mode;
        self.set_universe(u)?;
        match self.cosmos.find(&name) {
            Some(b) if self.cosmos.bodies[b].def.kind != BodyKind::Star => {
                self.goto_body(b);
                let g = self.ground(local.x as f32, local.z as f32) as f64;
                self.set_player_local(local.x, local.y.max(g), local.z);
                self.set_yaw_deg(yaw);
                self.player.mode = mode;
            }
            _ => self.spawn_player_default(),
        }
        Ok(())
    }

    pub fn api(&mut self, method: &str, p: &Value) -> Result<Value, String> {
        let num = |k: &str| p.get(k).and_then(|v| v.as_f64()).map(|v| v as f32);
        match method {
            "describe" => Ok(self.describe()),
            "command" => {
                let line = p["line"].as_str().ok_or("params.line required")?;
                self.exec(line).map(Value::String)
            }
            "get_state" => Ok(self.state_json()),
            "screenshot" => {
                self.api_camera(p, true)?;
                if let Some(t) = num("time_of_day") {
                    self.settings.time_of_day = t;
                }
                let w = p["width"].as_u64().unwrap_or(1280).clamp(64, 7680) as u32;
                let h = p["height"].as_u64().unwrap_or(720).clamp(64, 4320) as u32;
                if p["settle"].as_bool().unwrap_or(true) {
                    self.settle(p["settle_seconds"].as_f64().unwrap_or(20.0) as f32);
                }
                let path = self.save_screenshot(p["path"].as_str().map(String::from), w, h, p["hud"].as_bool().unwrap_or(false))?;
                let pj = self.player_json();
                Ok(json!({"path": path, "width": w, "height": h, "camera": {"eye": pj["eye"], "yaw_deg": pj["yaw_deg"], "pitch_deg": pj["pitch_deg"], "body": pj["body"], "lat": pj["lat"], "lon": pj["lon"], "altitude": pj["altitude"]}}))
            }
            "set_camera" | "teleport" => {
                self.api_camera(p, false)?;
                Ok(self.player_json())
            }
            "query_terrain" => {
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let dirs: Vec<DVec3> = if let Some(a) = p.get("points") {
                    let pts: Vec<[f64; 2]> = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
                    pts.iter().map(|q| site.dir(q[0], q[1])).collect()
                } else if let Some(a) = p.get("latlon") {
                    let pts: Vec<[f64; 2]> = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?;
                    pts.iter().map(|q| universe::dir_from_latlon(q[0], q[1])).collect()
                } else if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    vec![universe::dir_from_latlon(lat as f64, lon as f64)]
                } else {
                    vec![site.dir(num("x").ok_or("x/z, lat/lon, points or latlon required")? as f64, num("z").ok_or("z required")? as f64)]
                };
                Ok(Value::Array(dirs.into_iter().map(|d| self.terrain_info(b, d)).collect()))
            }
            "edit_terrain" => {
                let kind = match p["kind"].as_str().unwrap_or("flatten") {
                    "flatten" => 0.0,
                    "raise" => 1.0,
                    "clear" => 2.0,
                    k => return Err(format!("unknown kind {k} (flatten|raise|clear)")),
                };
                let b = self.api_body(p)?;
                let (x, z) = if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    let l = self.sites[b].to_local(universe::dir_from_latlon(lat as f64, lon as f64) * self.sites[b].radius);
                    (l.x as f32, l.z as f32)
                } else {
                    (num("x").ok_or("x (or lat/lon) required")?, num("z").ok_or("z required")?)
                };
                let radius = num("radius").unwrap_or(20.0);
                let height = num("height").unwrap_or_else(|| if kind == 0.0 { self.ground_on(b, x as f64, z as f64) } else { 0.0 });
                let falloff = num("falloff").unwrap_or(radius * 0.5);
                self.add_stamp(StampDef { x, z, radius, height, kind, falloff, body: self.body_name_for(b) });
                Ok(json!({"edits": self.stamps.len()}))
            }
            "undo_terrain" => self.exec("undo_terrain").map(Value::String),
            "spawn" => {
                let mut e: Entity = serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                if p.get("body").is_none() {
                    e.body = self.frame_body_name();
                } else {
                    let b = self.body_index(&e.body)?;
                    e.body = self.body_name_for(b);
                }
                if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    let b = self.body_or_home(&e.body);
                    let l = self.sites[b].to_local(universe::dir_from_latlon(lat as f64, lon as f64) * self.sites[b].radius);
                    e.position = [l.x as f32, num("height").unwrap_or(0.0), l.z as f32];
                    e.snap_to_ground = true;
                } else if p.get("position").is_none() {
                    let q = self.site().to_local(self.player.pos + self.player.heading * 6.0);
                    e.position = [q.x as f32, 0.5, q.z as f32];
                    e.snap_to_ground = true;
                }
                let id = self.spawn_entity(e);
                Ok(json!({"id": id}))
            }
            "census" => {
                let cur = self.player_local();
                let x = num("x").map(|v| v as f64).unwrap_or(cur.x);
                let z = num("z").map(|v| v as f64).unwrap_or(cur.z);
                let r = num("radius").unwrap_or(100.0);
                let site = self.site();
                let c = self.forest.census(site.dir(x, z) * site.radius, r);
                let mut m = serde_json::Map::new();
                for (i, a) in self.archetypes.iter().enumerate() {
                    m.insert(a.species.name.to_string(), json!(c[i]));
                }
                Ok(json!({"radius": r, "counts": m, "note": "only tiles currently streamed in are counted"}))
            }
            "save_scene" => {
                let path = p["path"].as_str().ok_or("path required")?;
                std::fs::write(path, serde_json::to_string_pretty(&self.scene_json()).unwrap()).map_err(|e| e.to_string())?;
                Ok(json!({"path": path}))
            }
            "load_scene" => {
                if let Some(path) = p["path"].as_str() {
                    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
                    self.load_scene(&v)?;
                } else {
                    self.load_scene(p.get("scene").ok_or("path or scene required")?)?;
                }
                Ok(json!({"entities": self.scripts.ctx.borrow().entities.len()}))
            }
            "get_scene" => Ok(self.scene_json()),
            "console_log" => {
                let n = p["lines"].as_u64().unwrap_or(40) as usize;
                let start = self.console.log.len().saturating_sub(n);
                Ok(json!(self.console.log[start..]))
            }
            "set_input" => {
                // drive the player like a human would (for agent play-testing)
                self.input.forward = num("forward").unwrap_or(0.0);
                self.input.right = num("right").unwrap_or(0.0);
                self.input.up = num("up").unwrap_or(0.0);
                self.input.run = p["run"].as_bool().unwrap_or(false);
                self.input.jump = p["jump"].as_bool().unwrap_or(false);
                Ok(json!({"ok": true}))
            }
            // ---- universe and procedural generation
            "list_bodies" => {
                let t = self.utime();
                let pos = self.cosmos.positions(t);
                let me = pos[self.frame_body] + self.cosmos.orientation(self.frame_body, t) * self.player.pos;
                Ok(Value::Array(
                    self.cosmos
                        .bodies
                        .iter()
                        .enumerate()
                        .map(|(i, b)| {
                            json!({"name": b.def.name, "kind": b.def.kind, "parent": b.def.parent, "radius": b.def.radius, "surface_gravity": self.cosmos.gravity(i, b.def.radius),
                                   "atmosphere": b.def.atmosphere, "preset": b.def.preset, "custom_terrain": b.def.terrain.is_some(), "has_water": b.data.has_water,
                                   "sea_level": if b.data.has_water { json!(b.data.sea_level) } else { Value::Null }, "vegetation": b.data.biome.vegetation,
                                   "height_range": [b.data.min_height, b.data.max_height], "spawn": b.def.spawn, "sphere_of_influence": if b.soi.is_finite() { json!(b.soi) } else { Value::Null },
                                   "orbit_period_s": b.period, "system_position": v3(pos[i]), "distance": (pos[i] - me).length(), "home": i == self.cosmos.home, "player_here": i == self.frame_body})
                        })
                        .collect(),
                ))
            }
            "get_body" => {
                let b = self.api_body(p)?;
                let rt = &self.cosmos.bodies[b];
                let mut v = serde_json::to_value(&rt.def).unwrap();
                // show the recipe in effect, also when it comes from a preset
                if rt.def.terrain.is_none() {
                    if let Some((t, bi)) = procgen::preset(&rt.def.preset, rt.def.radius) {
                        v["terrain"] = serde_json::to_value(&t).unwrap();
                        if rt.def.biome.is_none() {
                            v["biome"] = serde_json::to_value(&bi).unwrap();
                        }
                    }
                }
                v["sea_level_in_effect"] = if rt.data.has_water { json!(rt.data.sea_level) } else { Value::Null };
                Ok(v)
            }
            "define_body" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let patch = p.clone();
                self.edit_bodies(move |bodies| {
                    match bodies.iter_mut().find(|b| b.name.eq_ignore_ascii_case(&name)) {
                        Some(b) => {
                            let mut v = serde_json::to_value(&*b).unwrap();
                            for (k, val) in patch.as_object().unwrap() {
                                v[k] = val.clone();
                            }
                            *b = serde_json::from_value(v).map_err(|e| e.to_string())?;
                        }
                        None => {
                            let mut b: universe::Body = serde_json::from_value(patch).map_err(|e| e.to_string())?;
                            if b.parent.is_empty() && b.kind != BodyKind::Star {
                                b.parent = bodies.iter().find(|x| x.kind == BodyKind::Star).map(|x| x.name.clone()).unwrap_or_default();
                            }
                            bodies.push(b);
                        }
                    }
                    Ok(())
                })?;
                self.api("get_body", &json!({"body": p["name"]}))
            }
            "remove_body" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let b = self.body_index(&name)?;
                if b == self.cosmos.home {
                    return Err("cannot remove the home body".into());
                }
                self.edit_bodies(move |bodies| {
                    if bodies.iter().any(|x| x.parent.eq_ignore_ascii_case(&name)) {
                        return Err(format!("other bodies orbit {name}; remove them first"));
                    }
                    bodies.retain(|x| !x.name.eq_ignore_ascii_case(&name));
                    Ok(())
                })?;
                Ok(json!({"bodies": self.cosmos.bodies.len()}))
            }
            "set_terrain" => {
                let b = self.api_body(p)?;
                let name = self.cosmos.bodies[b].def.name.clone();
                let target = name.clone();
                let patch = p.clone();
                self.edit_bodies(move |bodies| {
                    let body = bodies.iter_mut().find(|x| x.name == target).ok_or("body not found")?;
                    if let Some(preset) = patch.get("preset").and_then(|v| v.as_str()) {
                        procgen::preset(preset, body.radius).ok_or(format!("unknown preset '{preset}' (try one of {:?})", procgen::PRESETS))?;
                        body.preset = preset.to_string();
                        body.terrain = None;
                        body.biome = None;
                    }
                    if let Some(t) = patch.get("terrain") {
                        body.terrain = if t.is_null() { None } else { Some(serde_json::from_value(t.clone()).map_err(|e| format!("terrain: {e}"))?) };
                    }
                    if let Some(t) = patch.get("biome") {
                        body.biome = if t.is_null() { None } else { Some(serde_json::from_value(t.clone()).map_err(|e| format!("biome: {e}"))?) };
                    }
                    if let Some(s) = patch.get("seed").and_then(|v| v.as_u64()) {
                        body.seed = s as u32;
                    }
                    Ok(())
                })?;
                self.api("get_body", &json!({"body": name}))
            }
            "procgen_presets" => {
                let r = num("radius").map(|v| v as f64).unwrap_or(self.body().radius);
                let mut m = serde_json::Map::new();
                for name in procgen::PRESETS {
                    if let Some((t, b)) = procgen::preset(name, r) {
                        m.insert(name.to_string(), json!({"terrain": t, "biome": b}));
                    }
                }
                Ok(json!({"radius": r, "presets": m, "noise_kinds": ["fbm", "erosion", "ridged", "craters"], "remaps": ["none", "smoothstep", "unit", "valley"], "ops": ["add", "mask", "blend"], "max_layers": procgen::MAX_LAYERS}))
            }
            "sample_noise" => {
                let kind = p["noise"].as_str().unwrap_or("fbm");
                let (k, n) = procgen::wavelength_to_kn(num("wavelength").unwrap_or(100.0));
                let oct = p["octaves"].as_u64().unwrap_or(4).clamp(1, 12) as u32;
                let seed = p["seed"].as_u64().unwrap_or(1) as u32;
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let pts: Vec<[f64; 2]> = serde_json::from_value(p.get("points").cloned().ok_or("points [[x,z],...] required")?).map_err(|e| e.to_string())?;
                Ok(Value::Array(
                    pts.iter()
                        .map(|q| {
                            let dir = site.dir(q[0], q[1]);
                            let wp = WPos::from_d(dir * site.radius);
                            json!(match kind {
                                "erosion" => procgen::erosion3(wp, k, n, oct, seed, dir.as_vec3()),
                                "ridged" => procgen::ridged3(wp, k, n, oct, seed),
                                "craters" => procgen::craters3(wp, k, n, oct, seed),
                                _ => procgen::fbm3(wp, k, n, oct, seed),
                            })
                        })
                        .collect(),
                ))
            }
            "scatter" => {
                let b = self.api_body(p)?;
                let site = self.sites[b];
                let count = p["count"].as_u64().unwrap_or(10).min(5000) as usize;
                let radius = num("radius").unwrap_or(100.0) as f64;
                let center = if let (Some(lat), Some(lon)) = (num("lat"), num("lon")) {
                    universe::dir_from_latlon(lat as f64, lon as f64)
                } else {
                    let cur = if b == self.frame_body { self.player_local() } else { DVec3::ZERO };
                    site.dir(num("x").map(|v| v as f64).unwrap_or(cur.x), num("z").map(|v| v as f64).unwrap_or(cur.z))
                };
                let rule: ScatterRule = match p.get("rule") {
                    Some(r) => serde_json::from_value(r.clone()).map_err(|e| format!("rule: {e}"))?,
                    None => ScatterRule::default(),
                };
                let seed = p["seed"].as_u64().unwrap_or(1);
                let pts = procgen::scatter(&self.cosmos.bodies[b].data, &self.body_stamps[b], center, radius, count, &rule, seed);
                let dry = p["dry_run"].as_bool().unwrap_or(false) || p.get("mesh").is_none();
                let template: Entity = serde_json::from_value(p.get("entity").cloned().unwrap_or(json!({}))).map_err(|e| format!("entity: {e}"))?;
                let mesh = p["mesh"].as_str().unwrap_or("cube").to_string();
                let offset = num("height").unwrap_or(0.0);
                let body_name = self.body_name_for(b);
                let mut out = vec![];
                for q in &pts {
                    let l = site.to_local(q.dir * site.radius);
                    let mut item = json!({"x": l.x, "z": l.z, "height": q.height, "yaw": q.yaw_deg, "scale": q.scale});
                    if !dry {
                        let mut e = template.clone();
                        e.id = 0;
                        e.name = String::new();
                        e.mesh = mesh.clone();
                        e.body = body_name.clone();
                        e.position = [l.x as f32, offset, l.z as f32];
                        e.snap_to_ground = true;
                        e.rotation[0] += q.yaw_deg;
                        if rule.align == "normal" {
                            let (ex, up, ez) = site.axes_at(q.dir);
                            let n = q.normal.as_dvec3();
                            let (nx, ny, nz) = (n.dot(ex), n.dot(up), n.dot(ez));
                            // tilt about the local x and z axes; exact for a yaw of 0
                            e.rotation[1] += (nz.atan2(ny)).to_degrees() as f32;
                            e.rotation[2] += (-nx.atan2(ny)).to_degrees() as f32;
                        }
                        e.scale = [e.scale[0] * q.scale, e.scale[1] * q.scale, e.scale[2] * q.scale];
                        item["id"] = json!(self.spawn_entity(e));
                    }
                    out.push(item);
                }
                Ok(json!({"placed": out.len(), "requested": count, "spawned": !dry, "points": out}))
            }
            _ => Err(format!("unknown method '{method}'. Call 'describe' for the list.")),
        }
    }

    pub fn describe(&self) -> Value {
        json!({
            "engine": "Autbot Engine",
            "version": VERSION,
            "summary": "Agent-native open-world engine. The world is a procedural universe: star systems of spherical planets and moons you can walk around, fly over and orbit (no stored heightmaps; terrain comes from layered noise recipes). GPU-driven vegetation with 4 LODs incl. voxel crowns and a far canopy layer, cube-sphere CDLOD terrain, cascaded shadows, physical sky, water, Rhai scripting.",
            "coordinates": "metres. Every body has a local 'site frame' at its spawn site: x east, z south, both measured along the surface, y = height above the body's datum radius (sea level is settings.water_level on the home planet). Entities, terrain edits and the camera use it, so a site behaves like a flat world with +Y up; far from the site the frame follows the curve of the planet. Yaw 0 looks towards -Z (north), 90 towards +X (east). Planet-aware variants take body + lat/lon (degrees) + alt (metres above the ground).",
            "methods": API_METHODS,
            "console_commands": HELP,
            "settings": self.settings,
            "species": self.archetypes.iter().map(|a| a.species.name).collect::<Vec<_>>(),
            "primitives": ["cube", "sphere", "cylinder", "cone", "plane", "tree:<species>", "<path to .gltf/.glb>"],
            "scripting": SCRIPT_DOC,
            "procgen": PROCGEN_DOC,
            "bodies": self.cosmos.bodies.iter().map(|b| json!({"name": b.def.name, "kind": b.def.kind, "radius": b.def.radius, "preset": b.def.preset})).collect::<Vec<_>>(),
            "state": self.state_json(),
        })
    }
}

pub struct FrameOwned {
    pub globals: Globals,
    pub main_vp: Mat4,
    pub cascade_vp: [Mat4; 4],
    pub cull_planes: [[Vec4; 6]; NUM_VIEWS],
    pub nodes: Vec<Node>,
    pub shadow_nodes: Vec<Node>,
    pub shadow_ranges: [(u32, u32); 4],
    pub water_nodes: Vec<Node>,
    pub planets: Vec<u8>,
    pub tile_xf: Vec<TileXf>,
    pub entities: Vec<EntityDraw>,
    pub glyphs: Vec<Glyph>,
    pub post: [f32; 4],
    pub grass_radius: f32,
    pub lod_d: [f32; 4],
    pub ground_d: f32,
}

impl FrameOwned {
    pub fn as_frame(&self) -> FrameData<'_> {
        FrameData {
            globals: self.globals,
            main_vp: self.main_vp,
            cascade_vp: self.cascade_vp,
            cull_planes: self.cull_planes,
            nodes: &self.nodes,
            shadow_nodes: &self.shadow_nodes,
            shadow_ranges: self.shadow_ranges,
            water_nodes: &self.water_nodes,
            planets: &self.planets,
            tile_xf: &self.tile_xf,
            entities: &self.entities,
            glyphs: &self.glyphs,
            post: self.post,
            grass_radius: self.grass_radius,
            lod_d: self.lod_d,
            ground_d: self.ground_d,
        }
    }
}

pub fn build_world(settings: &Settings) -> (Vec<Archetype>, Forest) {
    let archs = treegen::build_archetypes();
    for a in &archs {
        log::info!("{}: LOD tris {:?}", a.species.name, a.lods.iter().map(|m| m.triangles()).collect::<Vec<_>>());
    }
    let forest = Forest::new(settings.tree_distance, settings.ground_distance, settings.planet_radius as f64, &archs);
    (archs, forest)
}

pub const HELP: &str = "\
movement   WASD move, Shift run, Space jump (fly: up), Ctrl/C down, mouse look, wheel = fly speed
toggles    F fly, N noclip, F1 hud, F2 screenshot, ` console, Esc release mouse
fly | noclip | walk            change movement mode (admin); flying speeds up with height, all the way to orbit
speed <m/s> | speed walk|run|jump <v>
tp <x> <z> [y]                 teleport in local site coordinates (x east, z south, y above the datum)
tp ll <lat> <lon> [alt]        teleport to latitude/longitude in degrees, alt metres above the ground
goto <body> [lat lon [alt]]    travel to a planet or moon (its spawn site by default)
orbit [alt]                    free-fall in a circular orbit alt metres up (default a quarter radius)
bodies                         list the bodies of the star system
up [metres] | pos | look <yaw> <pitch> | respawn
time <hours> | timescale <x>   time of day at the home site / speed of the day cycle
preset low|medium|high|ultra   quality presets
set <key> <value> | get <key> | settings     e.g. set tree_distance 5000, set planet_radius 600000
seed <n>                       new world
spawn <mesh> [x y z] | delete <id> | entities
flatten [r] [h] | raise [r] [h] | clear [r] | undo_terrain   terrain edits at your feet
census [r]                     count vegetation around you
script <rhai code>             evaluate a script
save <file.json> | load <file.json>
screenshot [path] | admin on|off | hud | cls | quit";

pub const API_METHODS: &str = "\
describe {} -> engine overview (start here)
command {line} -> run any console command
get_state {} -> player (local position, body, lat, lon, altitude), time, fps, streaming stats
screenshot {x?,y?,z?,yaw?,pitch?,look_at?,time_of_day?,width?,height?,path?,hud?,settle?} -> {path}
  planet-aware: {body?, lat?, lon?, alt?} places the camera alt metres above the ground at lat/lon (alt 600000 = from orbit)
set_camera {x?,y?,z?,yaw?,pitch?,look_at?,mode?: walk|fly|noclip|orbit} | {body?, lat?, lon?, alt?, ...}
set_input {forward,right,up,run,jump} -> drive the player like a human
wait {seconds} -> let the simulation run
query_terrain {x,z} | {points:[[x,z],...]} | {lat,lon} | {latlon:[[lat,lon],...]}, body? -> height, slope, forest density, biome, lat/lon
edit_terrain {kind: flatten|raise|clear, x, z (or lat, lon), radius, height?, falloff?, body?} | undo_terrain {}
spawn {mesh, position?, rotation?, scale?, color?, emissive?, snap_to_ground?, script?, tags?, data?, name?, body?} | {mesh, lat, lon, height?, ...} -> {id}
update_entity {id, ...fields} | delete_entity {id} | get_entity {id} | list_entities {tag?}
run_script {source} | set_script {name, source} (global script with fn update(dt); empty source removes)
get_settings {} | set_settings {key: value, ..., preset?}
census {x?, z?, radius?} -> vegetation counts
save_scene {path} | load_scene {path} | {scene} | get_scene {}
console_log {lines?}
list_bodies {} -> every body of the star system: radius, gravity, preset, water, spawn site, distance
get_body {body?} -> full definition incl. the terrain recipe and biome in effect
define_body {name, kind?, parent?, radius?, surface_gravity?, orbit?: {semi_major_axis,...}, preset?, terrain?, biome?, atmosphere?, seed?, spawn?: [lat,lon]} -> add or change a body
remove_body {name}
set_terrain {body?, preset? | terrain?: {base, sea_level?, layers:[...]}, biome?, seed?} -> replace a body's terrain recipe live
procgen_presets {radius?} -> the built-in recipes as editable JSON, plus the layer vocabulary
sample_noise {noise?: fbm|erosion|ridged|craters, wavelength, octaves?, seed?, points:[[x,z],...], body?} -> values
scatter {mesh?, count, x?, z? (or lat, lon), radius, rule?: {...}, seed?, height?, entity?: {...}, dry_run?, body?} -> deterministic placement; spawns entities when mesh is given";

pub const SCRIPT_DOC: &str = "\
Rhai scripts. Entity scripts: define fn init() and/or fn update(dt); the constant ID is the entity id.
Functions: get_pos(id)->[x,y,z], set_pos(id,x,y,z), move_by(id,dx,dy,dz), get_rot(id), set_rot(id,yaw,pitch,roll),
set_scale(id,x,y,z), set_color(id,r,g,b), player_pos(), distance_to_player(id), terrain_height(x,z), time(), rand(),
spawn(mesh,x,y,z)->id, despawn(id), find(name)->id, tagged(tag)->[ids], get_data(id,key), set_data(id,key,value),
log(text), cmd(console_command).
Procgen: noise(x,z,wavelength,octaves,seed)->-1..1 (world-anchored fBm), slope_deg(x,z), forest_density(x,z), biome(x,z),
is_water(x,z), scatter(mesh,count,x,z,radius,seed)->[ids] (on dry ground, random yaw; use the scatter API method for rules).
Positions are in the local site frame of the body the player is on (x east, z south, y above the datum).
Example (bobbing, spinning cube): fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], terrain_height(p[0],p[2]) + 1.5 + sin(time()*2.0)*0.3, p[2]); let r = get_rot(ID); set_rot(ID, r[0] + dt*90.0, 0.0, 0.0); }";

pub const PROCGEN_DOC: &str = "\
Terrain is a recipe: a base height plus up to 12 layers evaluated in order, identically on the CPU and GPU.
recipe = {base, sea_level? (omit for a dry body), layers: [layer...]}
layer = {name, noise: fbm|erosion|ridged|craters, wavelength (m), octaves, seed, amplitude (m), bias,
         remap: none|smoothstep|unit|valley, lo, hi, power, mask: <earlier layer name>, mask_bias, mask_scale,
         op: add|mask|blend, target, blend_lo, blend_hi}
  add:   height += amplitude * (value + bias) * mask
  mask:  contributes no height; later layers use it through `mask` (factor = mask_bias + mask_scale * value)
  blend: height = mix(height, sea_level + target, value * mask), faded in between sea_level+blend_lo and +blend_hi (rivers, shelves)
  remap smoothstep(lo,hi) and valley (1 - smoothstep(lo,hi,|v|)) shape the raw noise; power sharpens it.
biome = {vegetation, forest_wavelength, forest_lo, forest_hi, treeline:[lo,hi], conifer_wavelength, conifer_line:[lo,hi],
         snow_line:[lo,hi], polar (m of extra 'height' at the poles), tint_a, tint_b (ground colours of barren bodies)}
Scatter rule = {min_height, max_height, max_slope_deg, min_forest, max_forest, spacing, allow_water,
         noise_wavelength, noise_threshold (clumping), scale:[min,max], align: up|normal, random_yaw}
Everything is deterministic: same seed and recipe, same world. Workflow: procgen_presets -> edit JSON -> set_terrain or define_body
-> screenshot from orbit (alt) and on the ground; query_terrain / scatter dry_run to pick sites.";
