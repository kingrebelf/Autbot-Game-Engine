//! The engine core: owns the world, renderer, player and scripts, and runs the
//! command language shared by the in-game console, JSON-RPC and MCP.

use crate::api::ApiRequest;
use crate::forest::Forest;
use crate::noise::{self, Stamp, WorldParams};
use crate::player::{Input, Mode, Player};
use crate::renderer::{self, EntGpu, EntityDraw, FrameData, Globals, Glyph, Renderer, NUM_VIEWS};
use crate::scene::{self, Entity};
use crate::script::Scripts;
use crate::settings::Settings;
use crate::terrain::{Node, Terrain};
use crate::treegen::{self, Archetype};
use glam::{Mat4, Vec2, Vec3, Vec4};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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

pub struct Engine {
    pub settings: Settings,
    pub stamps: Arc<Vec<Stamp>>,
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
    shadow_nodes: Vec<Node>,
    pub shadow_sched: crate::shadows::ShadowScheduler,
    shadow_force: bool,
    mesh_failures: HashMap<String, String>,
    deferred: Vec<Deferred>,
    pub quit: bool,
    pub screenshot_dir: std::path::PathBuf,
    pub pending_screenshot: Option<String>,
    started: Instant,
}

fn world_params(s: &Settings) -> WorldParams {
    WorldParams { seed: s.seed, size: s.world_size, water_level: s.water_level }
}

impl Engine {
    pub fn new(renderer: Renderer, settings: Settings, archetypes: Vec<Archetype>, forest: Forest) -> Self {
        let mut e = Engine {
            stamps: Arc::new(vec![]),
            archetypes,
            forest,
            terrain: Terrain::new(),
            renderer,
            player: Player::new(Vec3::ZERO),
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
            shadow_nodes: vec![],
            shadow_sched: crate::shadows::ShadowScheduler::new(),
            shadow_force: false,
            mesh_failures: HashMap::new(),
            deferred: vec![],
            quit: false,
            screenshot_dir: std::path::PathBuf::from("screenshots"),
            pending_screenshot: None,
            settings,
            started: Instant::now(),
        };
        e.renderer.set_render_scale(e.settings.render_scale);
        e.spawn_player_default();
        e.console.print(format!("Autbot Engine {VERSION} on {}", e.renderer.adapter_name));
        e.console.print("Press ` (backtick) for the console, type 'help' for commands.");
        e
    }

    pub fn world(&self) -> WorldParams {
        world_params(&self.settings)
    }

    /// Find a nice dry, forested spawn near the world centre.
    pub fn spawn_player_default(&mut self) {
        let w = self.world();
        let mut best = (f32::MIN, Vec2::ZERO);
        for i in 0..400 {
            let a = i as f32 * 2.399;
            let r = 60.0 * (i as f32).sqrt();
            let p = Vec2::new(a.cos() * r, a.sin() * r);
            let h = noise::terrain_height(p, &w, &self.stamps);
            let n = noise::terrain_normal(p, &w, &self.stamps, 1.0);
            let d = noise::forest_density(p, h, 1.0 - n.y, &w);
            let score = d * 2.0 + n.y - if h < w.water_level + 3.0 { 10.0 } else { 0.0 } - r * 0.0005;
            if score > best.0 {
                best = (score, p);
            }
        }
        let p = best.1;
        let h = noise::terrain_height(p, &w, &self.stamps);
        self.player.pos = Vec3::new(p.x, h, p.y);
        self.player.vel = Vec3::ZERO;
    }

    pub fn ground(&self, x: f32, z: f32) -> f32 {
        noise::terrain_height(Vec2::new(x, z), &self.world(), &self.stamps)
    }

    // ------------------------------------------------------------------ update

    pub fn update(&mut self, dt: f32) {
        let dt = dt.min(0.1);
        self.time += dt as f64;
        self.settings.time_of_day = (self.settings.time_of_day + dt * self.settings.time_scale / 3600.0).rem_euclid(24.0);
        self.frame_times.push(dt);
        if self.frame_times.len() > 60 {
            self.frame_times.remove(0);
        }
        let avg = self.frame_times.iter().sum::<f32>() / self.frame_times.len() as f32;
        self.frame_ms = avg * 1000.0;
        self.fps = 1.0 / avg.max(1e-5);

        // player
        let colliders: Vec<(Vec3, f32)> = {
            let c = self.scripts.ctx.borrow();
            c.entities.iter().filter(|e| e.collider).map(|e| (self.entity_world_pos(e), e.scale.iter().cloned().fold(0.0, f32::max) * 0.5)).collect()
        };
        let input = if self.console.open { Input::default() } else { self.input };
        let w = self.world();
        self.player.update(dt, input, &w, &self.stamps, &self.forest, &colliders);

        // scripts
        {
            let mut c = self.scripts.ctx.borrow_mut();
            c.player_pos = self.player.pos.to_array();
            c.time = self.time;
            c.world = Some(w);
            c.stamps = (*self.stamps).clone();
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
        let gh = self.ground(eye.x, eye.z);
        let n = noise::terrain_normal(Vec2::new(eye.x, eye.z), &w, &self.stamps, 1.0);
        let dens = noise::forest_density(Vec2::new(eye.x, eye.z), gh, 1.0 - n.y, &w);
        let target = 1.0 + 1.3 * dens * (1.0 - noise::smoothstep(8.0, 30.0, eye.y - gh));
        self.exposure_adapt += (target - self.exposure_adapt) * (dt * 1.5).min(1.0);
        let t = crate::perf::Stopwatch::new();
        self.stream(48);
        self.renderer.perf.cpu("stream", t.ms());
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
        let uploads = self.forest.update(cam, self.world(), &self.stamps, max_uploads);
        let cleared = std::mem::take(&mut self.forest.cleared_slots);
        let t = crate::perf::Stopwatch::new();
        self.renderer.upload_tiles(&uploads, &cleared);
        self.renderer.perf.cpu("tile upload", t.ms());
        self.renderer.stats.tiles_uploaded = uploads.len() as u32;
    }

    /// Stream until every tile in view distance is resident (for screenshots/headless).
    pub fn settle(&mut self, max_secs: f32) {
        let t0 = Instant::now();
        loop {
            self.stream(512);
            let before = self.forest.resident_tiles();
            std::thread::sleep(std::time::Duration::from_millis(8));
            self.stream(512);
            if self.forest_pending() == 0 && self.forest.resident_tiles() == before {
                break;
            }
            if t0.elapsed().as_secs_f32() > max_secs {
                break;
            }
        }
    }

    fn forest_pending(&self) -> usize {
        // resident count stops growing when everything is loaded; expose pending via stats
        self.forest.pending_count()
    }

    fn entity_world_pos(&self, e: &Entity) -> Vec3 {
        let p = Vec3::from(e.position);
        if e.snap_to_ground {
            Vec3::new(p.x, self.ground(p.x, p.z) + p.y, p.z)
        } else {
            p
        }
    }

    // ------------------------------------------------------------------ render

    fn sun(&self) -> (Vec3, Vec3, f32, f32) {
        let t = self.settings.time_of_day;
        let a = (t - 6.0) / 12.0 * std::f32::consts::PI;
        let sun = Vec3::new(a.cos() * 0.82, a.sin(), 0.38).normalize();
        let elev = sun.y;
        // Kasten-Young air mass -> transmittance tint
        let deg = elev.max(-0.05).asin().to_degrees();
        let m = 1.0 / ((deg.to_radians()).sin().max(0.0) + 0.50572 * (deg + 6.07995).max(0.1).powf(-1.6364));
        let beta = Vec3::new(5.8e-6, 13.5e-6, 33.1e-6) * 8000.0 + Vec3::splat(21e-6 * 1200.0 * 1.1);
        let trans = Vec3::new((-beta.x * m).exp(), (-beta.y * m).exp(), (-beta.z * m).exp());
        let day = noise::smoothstep(-0.04, 0.08, elev);
        if day > 0.01 {
            (sun, trans, 3.0 * day, 0.75)
        } else {
            // moonlight
            let moon = Vec3::new(-sun.x, (-sun.y).max(0.25), -sun.z).normalize();
            (moon, Vec3::new(0.55, 0.65, 1.0), 0.12, 1.0)
        }
    }

    pub fn build_frame(&mut self, width: u32, height: u32, with_hud: bool) -> FrameOwned {
        let s = &self.settings;
        let eye = self.player.eye();
        let fwd = self.player.forward();
        let aspect = width as f32 / height.max(1) as f32;
        let fov = s.fov.to_radians();
        let proj = glam::camera::rh::proj::directx::perspective_infinite_reverse(fov, aspect, 0.1);
        let view = glam::camera::rh::view::look_to_mat4(Vec3::ZERO, fwd, Vec3::Y);
        let vp = proj * view;
        let (sun_dir, sun_col, sun_int, amb) = self.sun();
        let sd = s.shadow_distance;
        let splits = [0.1, sd * 0.035, sd * 0.11, sd * 0.32, sd];
        let right = fwd.cross(Vec3::Y).normalize();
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
        let _ = &corners;
        let force_shadows = std::mem::take(&mut self.shadow_force);
        let shadow_plan = self.shadow_sched.plan(eye, sun_dir, &splits, self.renderer.shadow_res, [1, s.shadow_update_near, s.shadow_update_mid, s.shadow_update_far], force_shadows);
        let cascades = shadow_plan.vp;
        let main_planes = renderer::frustum_planes(&vp, false, true);
        let mut cull_planes = [[Vec4::ZERO; 6]; NUM_VIEWS];
        cull_planes[0] = main_planes;
        for c in 0..4 {
            cull_planes[c + 1] = renderer::frustum_planes(&cascades[c], true, false);
        }
        // terrain
        let w = self.world();
        self.terrain.select(eye, &main_planes, &w, &self.stamps);
        let nodes = self.terrain.nodes.clone();
        let pass_all = [Vec4::new(0.0, 0.0, 0.0, 1.0); 6];
        self.terrain.select(eye, &pass_all, &w, &self.stamps);
        self.shadow_nodes.clear();
        for n in &self.terrain.nodes {
            let c = Vec2::new(n.origin[0] + n.size * 0.5, n.origin[1] + n.size * 0.5);
            if c.distance(Vec2::new(eye.x, eye.z)) - n.size * 0.71 < sd * 1.1 {
                self.shadow_nodes.push(*n);
            }
        }
        // each cascade draws only the terrain that can cast into it
        let caster_spheres: Vec<Vec4> = self
            .shadow_nodes
            .iter()
            .map(|n| {
                let (cx, cz) = (n.origin[0] + n.size * 0.5, n.origin[1] + n.size * 0.5);
                match self.terrain.cached_bounds(n) {
                    Some((lo, hi)) => (Vec3::new(cx, (lo + hi) * 0.5, cz) - eye).extend(Vec2::new(n.size * 0.71, (hi - lo) * 0.5).length()),
                    None => (Vec3::new(cx, self.ground(cx, cz), cz) - eye).extend(n.size * 1.25 + 20.0),
                }
            })
            .collect();
        let shadow_planes = [cull_planes[1], cull_planes[2], cull_planes[3], cull_planes[4]];
        let shadow_node_counts = crate::shadows::sort_casters(&mut self.shadow_nodes, &caster_spheres, &shadow_planes);
        // entities
        let mut ents = vec![];
        let list: Vec<Entity> = self.scripts.ctx.borrow().entities.clone();
        let mut extra = vec![];
        for e in &list {
            if let Some(sp) = e.mesh.strip_prefix("tree:") {
                if let Some(ai) = self.archetypes.iter().position(|a| a.species.name == sp) {
                    let wp = self.entity_world_pos(e);
                    extra.push(crate::forest::Instance::new(wp, ai as u32, (e.rotation[0] / 360.0).rem_euclid(1.0), e.scale[1]));
                    continue;
                }
            }
            let Some(mesh) = self.mesh_for(&e.mesh) else { continue };
            let wp = self.entity_world_pos(e);
            ents.push(EntityDraw {
                mesh,
                gpu: EntGpu { model: e.model_rel(wp, eye).to_cols_array_2d(), color: [e.color[0], e.color[1], e.color[2], 1.0], params: [e.emissive, 0.0, 0.0, 0.0] },
            });
        }
        extra.truncate(crate::forest::TILE_CAP);
        let extra_changed = extra.len() != self.forest.extra.len() || extra.iter().zip(self.forest.extra.iter()).any(|(a, b)| a.pos != b.pos || a.packed != b.packed);
        if extra_changed {
            self.forest.extra = extra;
            let up = crate::forest::Upload { slot: self.forest.extra_slot, instances: Arc::new(self.forest.extra.clone()) };
            self.renderer.upload_tiles(&[up], &[]);
        }
        let s = &self.settings;
        let elev = ((s.time_of_day - 6.0) / 12.0 * std::f32::consts::PI).sin();
        let night = 1.0 - noise::smoothstep(-0.12, 0.12, elev);
        let exposure = s.exposure * (1.0 + 5.0 * night) * self.exposure_adapt;
        let tree_max = self.forest.layer_radius(0);
        let globals = Globals {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: vp.inverse().to_cols_array_2d(),
            cascade_vp: [cascades[0].to_cols_array_2d(), cascades[1].to_cols_array_2d(), cascades[2].to_cols_array_2d(), cascades[3].to_cols_array_2d()],
            cam_pos: [eye.x, eye.y, eye.z, self.time as f32],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, sun_int],
            sun_color: [sun_col.x, sun_col.y, sun_col.z, amb],
            fog: [s.fog_density, s.fog_falloff, exposure, s.wind],
            screen: [width as f32, height as f32, 1.0 / width as f32, (fov * 0.5).tan() * 2.0 / height as f32],
            lod: [s.lod0, s.lod1, s.lod2, tree_max],
            world: [s.world_size, s.water_level, f32::from_bits(s.seed), self.stamps.len().min(128) as f32],
            cascade_splits: [splits[1], splits[2], splits[3], splits[4]],
            misc: [s.canopy_height, s.grass_distance, s.shadow_strength, if self.renderer.msaa > 1 { 1.0 } else { 0.0 }],
            frustum: main_planes.map(|p| p.to_array()),
        };
        let glyphs = if with_hud { self.hud_glyphs(width, height) } else { vec![] };
        let srgb = self.renderer.out_format.is_srgb();
        FrameOwned {
            globals,
            main_vp: vp,
            cascade_vp: cascades,
            cull_planes,
            nodes,
            shadow_nodes: self.shadow_nodes.clone(),
            entities: ents,
            glyphs,
            post: [exposure, s.saturation, 0.35, if srgb { 1.0 } else { 0.0 }],
            grass_radius: s.grass_distance,
            lod_d: [s.lod0, s.lod1, s.lod2, tree_max],
            ground_d: self.forest.layer_radius(1),
            cull: crate::culling::CullFrame::new(&self.settings, &shadow_plan),
            shadow_node_counts,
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
        let t = crate::perf::Stopwatch::new();
        let f = self.build_frame(w, h, hud);
        self.renderer.perf.cpu("build frame", t.ms());
        self.renderer.stats.resident_tiles = self.forest.resident_tiles() as u32;
        self.renderer.stats.resident_instances = self.forest.instance_count() as u32;
        let t = crate::perf::Stopwatch::new();
        self.renderer.render(&f.as_frame(), out);
        self.renderer.perf.cpu("render encode", t.ms());
    }

    pub fn screenshot(&mut self, w: u32, h: u32, hud: bool) -> image::RgbaImage {
        let (ow, oh) = (self.renderer.width, self.renderer.height);
        if (w, h) != (ow, oh) {
            self.renderer.resize(w, h);
        }
        self.shadow_force = true; // stills never reuse a stale cascade
        let f = self.build_frame(w, h, hud);
        if f.cull.occlusion {
            // occlusion culling tests against the previous frame: give a still its own previous frame
            self.renderer.hiz.invalidate();
            let _ = self.renderer.render_to_image(&f.as_frame());
        }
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
        let p = self.player.pos;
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
        };
        let tod = self.settings.time_of_day;
        let mut lines = vec![
            format!("AUTBOT ENGINE {VERSION}  {:.0} FPS  {:.2} ms", self.fps, self.frame_ms),
            format!("pos {:.0} {:.0} {:.0}  {}  speed {:.1} m/s", p.x, p.y, p.z, mode, self.player.vel.length()),
            format!("time {:02}:{:02}  trees to {:.1} km  world {:.0} km", tod as u32, ((tod.fract()) * 60.0) as u32, self.forest.layer_radius(0) / 1000.0, self.settings.world_size / 1000.0),
            format!("tiles {}  instances {}  nodes {}  draws {}", self.forest.resident_tiles(), self.forest.instance_count(), self.renderer.stats.terrain_nodes, self.renderer.stats.draw_calls),
        ];
        let st = &self.renderer.stats;
        lines.push(format!("drawn {}k inst {:.1}M tris  lods {:?}", st.veg_instances[0] / 1000, st.veg_triangles[0] as f32 / 1e6, st.tree_lod_instances.map(|n| n / 1000)));
        lines.push(format!("shadows {:?}k inst {:?}k tris", [1, 2, 3, 4].map(|v| st.veg_instances[v] / 1000), [1, 2, 3, 4].map(|v| st.veg_triangles[v] / 1000)));
        // per-stage timings, wrapped to the panel width
        for (tag, list) in [("gpu", self.renderer.perf.gpu_ms()), ("cpu", self.renderer.perf.cpu_ms())] {
            let mut line = String::from(tag);
            for (k, ms) in list {
                let item = format!("  {k} {ms:.2}");
                if line.len() + item.len() > 60 {
                    lines.push(std::mem::replace(&mut line, String::from("   ")));
                }
                line.push_str(&item);
            }
            if line.trim().len() > 3 {
                lines.push(line);
            }
        }
        panel(6.0, 6.0, cw * 62.0, lh * lines.len() as f32 + 8.0, 0x8000_0000, &mut g);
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

    pub fn set_stamps(&mut self, stamps: Vec<Stamp>) {
        self.stamps = Arc::new(stamps);
        self.renderer.write_stamps(&self.stamps);
        self.terrain.clear_cache();
        self.forest.invalidate();
    }

    pub fn add_stamp(&mut self, st: Stamp) {
        let mut v = (*self.stamps).clone();
        v.push(st);
        self.set_stamps(v);
    }

    pub fn apply_settings_change(&mut self, old: &Settings) {
        let s = self.settings.clone();
        if s.tree_distance != old.tree_distance || s.ground_distance != old.ground_distance {
            self.forest.configure(s.tree_distance, s.ground_distance);
            self.renderer.resize_pool(self.forest.total_slots);
            self.forest.extra.clear(); // re-uploaded next frame
        }
        if s.seed != old.seed || s.world_size != old.world_size || s.water_level != old.water_level {
            self.terrain.clear_cache();
            self.forest.invalidate();
        }
        self.renderer.set_render_scale(s.render_scale);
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
        let p = self.player.pos;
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
                let x = f(0)?;
                let z = f(1)?;
                let y = args.get(2).and_then(|v| v.parse::<f32>().ok()).unwrap_or_else(|| self.ground(x, z) + 1.0);
                self.player.pos = Vec3::new(x, y, z);
                self.player.vel = Vec3::ZERO;
                Ok(format!("teleported to {x:.0} {y:.0} {z:.0}"))
            }
            "up" => {
                self.need_admin()?;
                let d = f(0).unwrap_or(100.0);
                self.player.pos.y += d;
                if self.player.mode == Mode::Walk {
                    self.player.mode = Mode::Fly;
                }
                Ok(format!("now at height {:.0}", self.player.pos.y))
            }
            "look" => {
                self.player.yaw = f(0)?.to_radians();
                self.player.pitch = f(1).unwrap_or(0.0).to_radians();
                Ok(String::new())
            }
            "pos" => Ok(format!("{:.1} {:.1} {:.1}  yaw {:.0} pitch {:.0}  ground {:.1}", p.x, p.y, p.z, self.player.yaw.to_degrees(), self.player.pitch.to_degrees(), self.ground(p.x, p.z))),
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
                    return Err("presets: low medium high ultra extreme".into());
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
                    Vec3::new(f(1)?, f(2)?, f(3)?)
                } else {
                    let fw = self.player.forward();
                    let q = p + Vec3::new(fw.x, 0.0, fw.z).normalize_or_zero() * 5.0;
                    Vec3::new(q.x, self.ground(q.x, q.z) + 0.5, q.z)
                };
                let id = self.spawn_entity(Entity { mesh: mesh.clone(), position: pos.to_array(), ..Default::default() });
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
                    "flatten" => (0.0, f(1).unwrap_or(self.ground(p.x, p.z))),
                    "raise" => (1.0, f(1).unwrap_or(5.0)),
                    _ => (2.0, 0.0),
                };
                self.add_stamp(Stamp { x: p.x, z: p.z, radius, height, kind, falloff: radius * 0.5, _pad0: 0.0, _pad1: 0.0 });
                Ok(format!("{cmd} r={radius} at {:.0} {:.0}", p.x, p.z))
            }
            "undo_terrain" => {
                let mut v = (*self.stamps).clone();
                v.pop();
                self.set_stamps(v);
                Ok("removed last terrain edit".into())
            }
            "census" => {
                let r = f(0).unwrap_or(100.0);
                let c = self.forest.census(p, r);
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

    pub fn scene_json(&self) -> Value {
        let c = self.scripts.ctx.borrow();
        json!({
            "engine": "autbot",
            "version": VERSION,
            "settings": self.settings,
            "terrain_edits": *self.stamps,
            "entities": c.entities,
            "scripts": self.scripts.globals.iter().map(|(n, s)| json!({"name": n, "source": s})).collect::<Vec<_>>(),
            "player": {"position": self.player.pos.to_array(), "yaw": self.player.yaw.to_degrees(), "pitch": self.player.pitch.to_degrees(), "mode": self.player.mode},
        })
    }

    pub fn load_scene(&mut self, v: &Value) -> Result<(), String> {
        if let Some(s) = v.get("settings") {
            let old = self.settings.clone();
            self.settings = serde_json::from_value(s.clone()).map_err(|e| format!("settings: {e}"))?;
            self.apply_settings_change(&old);
        }
        if let Some(st) = v.get("terrain_edits") {
            let stamps: Vec<Stamp> = serde_json::from_value(st.clone()).map_err(|e| format!("terrain_edits: {e}"))?;
            self.set_stamps(stamps);
        }
        if let Some(es) = v.get("entities") {
            let ents: Vec<Entity> = serde_json::from_value(es.clone()).map_err(|e| format!("entities: {e}"))?;
            self.scripts.ctx.borrow_mut().entities = ents;
            self.script_inited.clear();
        }
        if let Some(sc) = v.get("scripts").and_then(|s| s.as_array()) {
            self.scripts.globals = sc.iter().filter_map(|s| Some((s["name"].as_str()?.to_string(), s["source"].as_str()?.to_string()))).collect();
        }
        if let Some(pl) = v.get("player") {
            if let Some(p) = pl.get("position").and_then(|p| serde_json::from_value::<[f32; 3]>(p.clone()).ok()) {
                self.player.pos = Vec3::from(p);
            }
            if let Some(y) = pl.get("yaw").and_then(|v| v.as_f64()) {
                self.player.yaw = (y as f32).to_radians();
            }
            if let Some(y) = pl.get("pitch").and_then(|v| v.as_f64()) {
                self.player.pitch = (y as f32).to_radians();
            }
            if let Some(m) = pl.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
                self.player.mode = m;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ API

    pub fn state_json(&self) -> Value {
        let p = self.player.pos;
        let w = self.world();
        let n = noise::terrain_normal(Vec2::new(p.x, p.z), &w, &self.stamps, 1.0);
        json!({
            "player": {"position": p.to_array(), "eye": self.player.eye().to_array(), "yaw_deg": self.player.yaw.to_degrees(), "pitch_deg": self.player.pitch.to_degrees(),
                       "mode": self.player.mode, "on_ground": self.player.on_ground, "velocity": self.player.vel.to_array()},
            "ground_height": self.ground(p.x, p.z),
            "forest_density_here": noise::forest_density(Vec2::new(p.x, p.z), p.y, 1.0 - n.y, &w),
            "time_of_day": self.settings.time_of_day,
            "sim_time": self.time,
            "fps": self.fps,
            "frame_ms": self.frame_ms,
            "gpu": self.renderer.adapter_name,
            "resolution": [self.renderer.width, self.renderer.height],
            "streaming": {"resident_tiles": self.forest.resident_tiles(), "pending_tiles": self.forest.pending_count(), "instances": self.forest.instance_count()},
            "render": self.renderer.stats,
            "perf": self.renderer.perf.json(),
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
                if let Some(x) = num("x") {
                    let z = num("z").ok_or("z required with x")?;
                    let y = num("y").unwrap_or_else(|| self.ground(x, z) + 1.7);
                    self.player.pos = Vec3::new(x, y - self.player.eye_height, z);
                    if self.player.mode == Mode::Walk && num("y").is_some() {
                        self.player.mode = Mode::Fly;
                    }
                }
                if let Some(yaw) = num("yaw") {
                    self.player.yaw = yaw.to_radians();
                }
                if let Some(pitch) = num("pitch") {
                    self.player.pitch = pitch.to_radians();
                }
                if let Some(t) = p.get("look_at").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()) {
                    self.player.look_at(Vec3::from(t));
                }
                if let Some(t) = num("time_of_day") {
                    self.settings.time_of_day = t;
                }
                let w = p["width"].as_u64().unwrap_or(1280).clamp(64, 7680) as u32;
                let h = p["height"].as_u64().unwrap_or(720).clamp(64, 4320) as u32;
                if p["settle"].as_bool().unwrap_or(true) {
                    self.settle(p["settle_seconds"].as_f64().unwrap_or(20.0) as f32);
                }
                let path = self.save_screenshot(p["path"].as_str().map(String::from), w, h, p["hud"].as_bool().unwrap_or(false))?;
                Ok(json!({"path": path, "width": w, "height": h, "camera": {"eye": self.player.eye().to_array(), "yaw_deg": self.player.yaw.to_degrees(), "pitch_deg": self.player.pitch.to_degrees()}}))
            }
            "set_camera" | "teleport" => {
                let x = num("x").unwrap_or(self.player.pos.x);
                let z = num("z").unwrap_or(self.player.pos.z);
                let y = num("y").unwrap_or_else(|| self.ground(x, z));
                self.player.pos = Vec3::new(x, y, z);
                self.player.vel = Vec3::ZERO;
                if let Some(yaw) = num("yaw") {
                    self.player.yaw = yaw.to_radians();
                }
                if let Some(pitch) = num("pitch") {
                    self.player.pitch = pitch.to_radians();
                }
                if let Some(t) = p.get("look_at").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()) {
                    self.player.look_at(Vec3::from(t));
                }
                if let Some(m) = p.get("mode").and_then(|m| serde_json::from_value::<Mode>(m.clone()).ok()) {
                    self.player.mode = m;
                }
                Ok(self.state_json()["player"].clone())
            }
            "query_terrain" => {
                let w = self.world();
                let pts: Vec<[f32; 2]> = if let Some(a) = p.get("points") {
                    serde_json::from_value(a.clone()).map_err(|e| e.to_string())?
                } else {
                    vec![[num("x").ok_or("x/z or points required")?, num("z").ok_or("z required")?]]
                };
                let out: Vec<Value> = pts
                    .iter()
                    .map(|q| {
                        let v = Vec2::new(q[0], q[1]);
                        let h = noise::terrain_height(v, &w, &self.stamps);
                        let n = noise::terrain_normal(v, &w, &self.stamps, 1.0);
                        let dens = noise::forest_density(v, h, 1.0 - n.y, &w);
                        let biome = if h < w.water_level { "water" } else if h > 1300.0 { "alpine" } else if dens > 0.4 { if noise::conifer_factor(v, h, &w) > 0.5 { "conifer forest" } else { "broadleaf forest" } } else { "meadow" };
                        json!({"x": q[0], "z": q[1], "height": h, "slope_deg": n.y.acos().to_degrees(), "forest_density": dens, "biome": biome, "underwater": h < w.water_level})
                    })
                    .collect();
                Ok(Value::Array(out))
            }
            "edit_terrain" => {
                let kind = match p["kind"].as_str().unwrap_or("flatten") {
                    "flatten" => 0.0,
                    "raise" => 1.0,
                    "clear" => 2.0,
                    k => return Err(format!("unknown kind {k} (flatten|raise|clear)")),
                };
                let x = num("x").ok_or("x required")?;
                let z = num("z").ok_or("z required")?;
                let radius = num("radius").unwrap_or(20.0);
                let height = num("height").unwrap_or_else(|| if kind == 0.0 { self.ground(x, z) } else { 0.0 });
                let falloff = num("falloff").unwrap_or(radius * 0.5);
                self.add_stamp(Stamp { x, z, radius, height, kind, falloff, _pad0: 0.0, _pad1: 0.0 });
                Ok(json!({"edits": self.stamps.len()}))
            }
            "undo_terrain" => self.exec("undo_terrain").map(Value::String),
            "spawn" => {
                let mut e: Entity = serde_json::from_value(p.clone()).map_err(|e| e.to_string())?;
                if p.get("position").is_none() {
                    let fw = self.player.forward();
                    let q = self.player.pos + Vec3::new(fw.x, 0.0, fw.z).normalize_or_zero() * 6.0;
                    e.position = [q.x, 0.5, q.z];
                    e.snap_to_ground = true;
                }
                let id = self.spawn_entity(e);
                Ok(json!({"id": id}))
            }
            "update_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let mut c = self.scripts.ctx.borrow_mut();
                let e = c.entities.iter_mut().find(|e| e.id == id).ok_or(format!("no entity {id}"))?;
                let mut v = serde_json::to_value(&*e).unwrap();
                for (k, val) in p.as_object().unwrap() {
                    if k != "id" {
                        v[k] = val.clone();
                    }
                }
                *e = serde_json::from_value(v).map_err(|e| e.to_string())?;
                let key = format!("entity:{id}");
                drop(c);
                if p.get("script").is_some() {
                    self.script_inited.remove(&key);
                }
                Ok(json!({"id": id}))
            }
            "delete_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                self.exec(&format!("delete {id}")).map(Value::String)
            }
            "get_entity" => {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let c = self.scripts.ctx.borrow();
                c.entities.iter().find(|e| e.id == id).map(|e| serde_json::to_value(e).unwrap()).ok_or(format!("no entity {id}"))
            }
            "list_entities" => {
                let c = self.scripts.ctx.borrow();
                let tag = p["tag"].as_str();
                Ok(Value::Array(
                    c.entities
                        .iter()
                        .filter(|e| tag.map(|t| e.tags.iter().any(|x| x == t)).unwrap_or(true))
                        .map(|e| json!({"id": e.id, "name": e.name, "mesh": e.mesh, "position": e.position, "tags": e.tags, "has_script": !e.script.is_empty()}))
                        .collect(),
                ))
            }
            "run_script" => {
                let src = p["source"].as_str().ok_or("source required")?;
                self.scripts.eval(src).map(Value::String)
            }
            "set_script" => {
                let name = p["name"].as_str().ok_or("name required")?.to_string();
                let src = p["source"].as_str().unwrap_or("").to_string();
                self.scripts.globals.retain(|(n, _)| n != &name);
                self.script_inited.remove(&format!("global:{name}"));
                if !src.is_empty() {
                    self.scripts.globals.push((name.clone(), src));
                }
                Ok(json!({"scripts": self.scripts.globals.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>()}))
            }
            "get_settings" => Ok(serde_json::to_value(&self.settings).unwrap()),
            "set_settings" => {
                let old = self.settings.clone();
                if let Some(preset) = p.get("preset").and_then(|v| v.as_str()) {
                    self.settings.apply_preset(preset);
                }
                for (k, v) in p.as_object().ok_or("object expected")? {
                    if k != "preset" {
                        self.settings.set_field(k, v.clone())?;
                    }
                }
                self.apply_settings_change(&old);
                Ok(serde_json::to_value(&self.settings).unwrap())
            }
            "census" => {
                let x = num("x").unwrap_or(self.player.pos.x);
                let z = num("z").unwrap_or(self.player.pos.z);
                let r = num("radius").unwrap_or(100.0);
                let c = self.forest.census(Vec3::new(x, 0.0, z), r);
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
            _ => Err(format!("unknown method '{method}'. Call 'describe' for the list.")),
        }
    }

    pub fn describe(&self) -> Value {
        json!({
            "engine": "Autbot Engine",
            "version": VERSION,
            "summary": "Agent-native open-world engine. Procedural 80x80 km forest world (no stored heightmap), GPU-driven vegetation with 4 LODs incl. voxel crowns and a far canopy layer, CDLOD terrain, cascaded shadows, physical sky, water, Rhai scripting.",
            "coordinates": "metres; +Y up; world centred on (0,0); x,z in [-world_size/2, world_size/2]. Yaw 0 looks towards -Z, 90 towards +X.",
            "methods": API_METHODS,
            "console_commands": HELP,
            "settings": self.settings,
            "species": self.archetypes.iter().map(|a| a.species.name).collect::<Vec<_>>(),
            "primitives": ["cube", "sphere", "cylinder", "cone", "plane", "tree:<species>", "<path to .gltf/.glb>"],
            "scripting": SCRIPT_DOC,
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
    pub entities: Vec<EntityDraw>,
    pub glyphs: Vec<Glyph>,
    pub post: [f32; 4],
    pub grass_radius: f32,
    pub lod_d: [f32; 4],
    pub ground_d: f32,
    pub cull: crate::culling::CullFrame,
    pub shadow_node_counts: [u32; 4],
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
            entities: &self.entities,
            glyphs: &self.glyphs,
            post: self.post,
            grass_radius: self.grass_radius,
            lod_d: self.lod_d,
            ground_d: self.ground_d,
            cull: self.cull,
            shadow_node_counts: self.shadow_node_counts,
        }
    }
}

pub fn build_world(settings: &Settings) -> (Vec<Archetype>, Forest) {
    let archs = treegen::build_archetypes();
    for a in &archs {
        log::info!("{}: LOD tris {:?}", a.species.name, a.lods.iter().map(|m| m.triangles()).collect::<Vec<_>>());
    }
    let forest = Forest::new(settings.tree_distance, settings.ground_distance, &archs);
    (archs, forest)
}

pub const HELP: &str = "\
movement   WASD move, Shift run, Space jump (fly: up), Ctrl/C down, mouse look, wheel = fly speed
toggles    F fly, N noclip, F1 hud, F2 screenshot, ` console, Esc release mouse
fly | noclip | walk            change movement mode (admin)
speed <m/s> | speed walk|run|jump <v>
tp <x> <z> [y] | up [metres] | pos | look <yaw> <pitch> | respawn
time <hours> | timescale <x>   time of day / speed of the day cycle
preset low|medium|high|ultra|extreme   quality presets
set <key> <value> | get <key> | settings     e.g. set tree_distance 5000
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
get_state {} -> player, time, fps, streaming stats
screenshot {x?,y?,z?,yaw?,pitch?,look_at?,time_of_day?,width?,height?,path?,hud?,settle?} -> {path}
set_camera {x?,y?,z?,yaw?,pitch?,look_at?,mode?: walk|fly|noclip}
set_input {forward,right,up,run,jump} -> drive the player like a human
wait {seconds} -> let the simulation run
query_terrain {x,z} | {points:[[x,z],...]} -> height, slope, forest density, biome
edit_terrain {kind: flatten|raise|clear, x, z, radius, height?, falloff?} | undo_terrain {}
spawn {mesh, position?, rotation?, scale?, color?, emissive?, snap_to_ground?, script?, tags?, data?, name?} -> {id}
update_entity {id, ...fields} | delete_entity {id} | get_entity {id} | list_entities {tag?}
run_script {source} | set_script {name, source} (global script with fn update(dt); empty source removes)
get_settings {} | set_settings {key: value, ..., preset?}
census {x?, z?, radius?} -> vegetation counts
save_scene {path} | load_scene {path} | {scene} | get_scene {}
console_log {lines?}";

pub const SCRIPT_DOC: &str = "\
Rhai scripts. Entity scripts: define fn init() and/or fn update(dt); the constant ID is the entity id.
Functions: get_pos(id)->[x,y,z], set_pos(id,x,y,z), move_by(id,dx,dy,dz), get_rot(id), set_rot(id,yaw,pitch,roll),
set_scale(id,x,y,z), set_color(id,r,g,b), player_pos(), distance_to_player(id), terrain_height(x,z), time(), rand(),
spawn(mesh,x,y,z)->id, despawn(id), find(name)->id, tagged(tag)->[ids], get_data(id,key), set_data(id,key,value),
log(text), cmd(console_command).
Example (bobbing, spinning cube): fn update(dt) { let p = get_pos(ID); set_pos(ID, p[0], terrain_height(p[0],p[2]) + 1.5 + sin(time()*2.0)*0.3, p[2]); let r = get_rot(ID); set_rot(ID, r[0] + dt*90.0, 0.0, 0.0); }";
