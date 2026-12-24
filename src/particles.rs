//! Particle effects: smoke, fire, sparks, dust, steam, splashes, magic and more.
//!
//! An emitter sits at a place (or follows an entity) on the body the player is on and makes particles by a
//! preset, which any field can override. Particles are simulated on the CPU in the site frame (gravity,
//! drag, wind drift, a floor at the ground under the emitter) and drawn as soft camera-facing discs, sorted
//! far to near, with premultiplied alpha so smoke covers and fire glows in one pass.

use crate::engine::Engine;
use crate::renderer::{ParticleGpu, MAX_PARTICLES};
use glam::{DMat3, DVec3, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// At most this many emitters at once.
pub const MAX_EMITTERS: usize = 256;

/// How an emitter makes and moves its particles. Every field has a default from the preset.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// particles per second while it runs
    pub rate: f32,
    /// particles made at once when it starts
    pub burst: u32,
    /// seconds each particle lives: [min, max]
    pub life: [f32; 2],
    /// launch speed in m/s: [min, max]
    pub speed: [f32; 2],
    /// launch direction in the site frame (normalised); spread widens it
    pub direction: [f32; 3],
    /// cone half-angle in degrees around `direction` (180 = every way)
    pub spread: f32,
    /// radius of the disc (horizontal) particles start in, metres
    pub radius: f32,
    /// multiple of the body's gravity (negative rises, like hot smoke)
    pub gravity: f32,
    /// fraction of speed lost per second to the air
    pub drag: f32,
    /// constant drift in m/s (wind), site frame
    pub drift: [f32; 3],
    /// diameter in metres at birth and at death
    pub size: [f32; 2],
    /// colour at birth and at death, #rrggbb or #rrggbbaa (alpha = opacity)
    pub color: [String; 2],
    /// light it gives off (fire, sparks, magic): multiplies its colour
    pub glow: f32,
    /// 0 covers what is behind (smoke), 1 adds light (fire, sparks)
    pub additive: f32,
    /// degrees per second each particle turns (random sign)
    pub spin: f32,
    /// bounce off the ground under the emitter (0 = stop dead, -1 = pass through)
    pub bounce: f32,
    /// seconds the emitter runs (0 = until stopped); after that it fades out as its particles die
    pub duration: f32,
    /// most particles this emitter keeps alive
    pub max: u32,
    /// light it casts on its surroundings while it burns (brightness: 1 = noon sun at 1 m); 0 none
    pub light: f32,
}

impl Default for Style {
    fn default() -> Self {
        preset("smoke").unwrap()
    }
}

pub const PRESETS: &[(&str, &str)] = &[
    ("smoke", "grey smoke rising and spreading from a fire or chimney"),
    ("fire", "flames: bright, rising, short-lived, glowing"),
    ("campfire", "a small fire with sparks and a little smoke (three emitters in one: fire, sparks, smoke)"),
    ("sparks", "hot sparks flung out, falling and bouncing"),
    ("dust", "a puff of dust thrown up from the ground (one burst)"),
    ("steam", "white steam rising and fading quickly"),
    ("splash", "water thrown up and falling back (one burst)"),
    ("explosion", "a fireball with smoke and debris (one burst)"),
    ("magic", "slow floating motes of coloured light"),
    ("fireflies", "small glowing insects drifting over an area at dusk"),
    ("leaves", "leaves drifting down from a canopy"),
    ("snow", "snowflakes falling over an area around the emitter"),
    ("waterfall_mist", "fine spray and mist at the foot of falling water"),
    ("blood", "a short spray of dark red droplets (one burst)"),
];

fn s(a: &str, b: &str) -> [String; 2] {
    [a.to_string(), b.to_string()]
}

/// The built-in styles. `campfire` is made of several emitters (see `parts_of`).
pub fn preset(name: &str) -> Option<Style> {
    let base = Style {
        rate: 20.0,
        burst: 0,
        life: [3.0, 5.0],
        speed: [0.5, 1.2],
        direction: [0.0, 1.0, 0.0],
        spread: 20.0,
        radius: 0.3,
        gravity: -0.05,
        drag: 0.3,
        drift: [0.4, 0.0, 0.0],
        size: [0.6, 3.5],
        color: s("#5a5652c0", "#8a8784"),
        glow: 0.0,
        additive: 0.0,
        spin: 20.0,
        bounce: -1.0,
        duration: 0.0,
        max: 800,
        light: 0.0,
    };
    Some(match name {
        "smoke" => Style { color: s("#4a4642b0", "#9a979400"), ..base },
        "fire" => Style {
            rate: 60.0,
            life: [0.5, 1.0],
            speed: [0.8, 1.8],
            spread: 15.0,
            radius: 0.25,
            gravity: -0.25,
            drag: 1.0,
            drift: [0.1, 0.0, 0.0],
            size: [0.7, 0.2],
            color: s("#ff9a3070", "#ff200000"),
            glow: 4.0,
            additive: 1.0,
            spin: 60.0,
            max: 400,
            light: 2.5,
            ..base
        },
        "sparks" => Style {
            rate: 12.0,
            life: [0.6, 1.6],
            speed: [2.0, 5.0],
            spread: 35.0,
            radius: 0.15,
            gravity: 0.6,
            drag: 0.3,
            drift: [0.0; 3],
            size: [0.05, 0.02],
            color: s("#ffd080", "#ff602000"),
            glow: 12.0,
            additive: 1.0,
            spin: 0.0,
            bounce: 0.3,
            max: 300,
            ..base
        },
        "dust" => Style {
            rate: 0.0,
            burst: 60,
            life: [1.5, 3.0],
            speed: [0.5, 2.5],
            direction: [0.0, 1.0, 0.0],
            spread: 80.0,
            radius: 0.6,
            gravity: 0.05,
            drag: 1.5,
            drift: [0.2, 0.0, 0.0],
            size: [0.5, 2.5],
            color: s("#9a8a70a0", "#b0a48c00"),
            duration: 0.1,
            ..base
        },
        "steam" => Style { rate: 25.0, life: [1.5, 2.5], speed: [0.8, 1.5], size: [0.3, 2.0], color: s("#e8eef2a0", "#ffffff00"), gravity: -0.1, ..base },
        "splash" => Style {
            rate: 0.0,
            burst: 80,
            life: [0.6, 1.4],
            speed: [2.0, 5.0],
            spread: 30.0,
            radius: 0.4,
            gravity: 1.0,
            drag: 0.2,
            drift: [0.0; 3],
            size: [0.15, 0.05],
            color: s("#d8e8f0d0", "#ffffff00"),
            bounce: 0.0,
            spin: 0.0,
            duration: 0.1,
            ..base
        },
        "explosion" => Style {
            rate: 0.0,
            burst: 220,
            life: [0.8, 3.0],
            speed: [4.0, 14.0],
            spread: 180.0,
            radius: 0.5,
            gravity: 0.3,
            drag: 2.0,
            drift: [0.3, 0.0, 0.0],
            size: [1.2, 4.0],
            color: s("#ffc060", "#3a3632a0"),
            glow: 4.0,
            additive: 0.4,
            light: 12.0,
            spin: 40.0,
            bounce: 0.1,
            duration: 0.1,
            max: 600,
            ..base
        },
        "magic" => Style {
            rate: 30.0,
            life: [1.5, 3.0],
            speed: [0.1, 0.5],
            spread: 180.0,
            radius: 0.8,
            gravity: -0.02,
            drag: 0.5,
            drift: [0.0; 3],
            size: [0.12, 0.0],
            color: s("#80c0ff", "#c080ff00"),
            glow: 8.0,
            additive: 1.0,
            spin: 0.0,
            ..base
        },
        "fireflies" => Style {
            rate: 6.0,
            life: [4.0, 8.0],
            speed: [0.1, 0.4],
            spread: 180.0,
            radius: 12.0,
            gravity: 0.0,
            drag: 0.2,
            drift: [0.0; 3],
            size: [0.05, 0.05],
            color: s("#d0ff60", "#a0ff4000"),
            glow: 10.0,
            additive: 1.0,
            spin: 0.0,
            max: 120,
            ..base
        },
        "leaves" => Style {
            rate: 3.0,
            life: [6.0, 10.0],
            speed: [0.0, 0.3],
            spread: 180.0,
            radius: 6.0,
            gravity: 0.06,
            drag: 0.8,
            drift: [0.5, 0.0, 0.2],
            size: [0.1, 0.1],
            color: s("#a07a30", "#7a5a2800"),
            spin: 180.0,
            bounce: 0.0,
            max: 200,
            ..base
        },
        "snow" => Style {
            rate: 200.0,
            life: [6.0, 9.0],
            speed: [0.0, 0.2],
            spread: 180.0,
            radius: 30.0,
            gravity: 0.1,
            drag: 2.0,
            drift: [0.3, -0.8, 0.1],
            size: [0.05, 0.05],
            color: s("#ffffff", "#ffffff00"),
            spin: 0.0,
            bounce: 0.0,
            max: 4000,
            ..base
        },
        "waterfall_mist" => Style { rate: 40.0, life: [2.0, 4.0], speed: [1.0, 3.0], spread: 70.0, radius: 2.0, size: [0.5, 4.0], color: s("#e0ecf4a0", "#ffffff00"), gravity: -0.02, drag: 1.0, ..base },
        "blood" => Style {
            rate: 0.0,
            burst: 40,
            life: [0.4, 1.0],
            speed: [1.5, 4.0],
            spread: 30.0,
            radius: 0.05,
            gravity: 1.0,
            drag: 0.3,
            drift: [0.0; 3],
            size: [0.06, 0.04],
            color: s("#600808", "#40000000"),
            bounce: 0.0,
            spin: 0.0,
            duration: 0.1,
            ..base
        },
        "campfire" => preset("fire")?,
        _ => return None,
    })
}

/// The emitters a preset makes (most make one).
fn parts_of(name: &str) -> Vec<(&'static str, Style)> {
    match name {
        "campfire" => vec![
            ("fire", Style { size: [0.5, 0.12], rate: 50.0, ..preset("fire").unwrap() }),
            ("sparks", Style { rate: 4.0, speed: [1.0, 3.0], spread: 25.0, light: 0.0, ..preset("sparks").unwrap() }),
            ("smoke", Style { rate: 6.0, size: [0.4, 2.5], light: 0.0, ..preset("smoke").unwrap() }),
        ],
        _ => vec![("", preset(name).unwrap())],
    }
}

/// #rgb, #rrggbb or #rrggbbaa as linear rgb and alpha.
pub fn rgba(c: &str) -> Result<[f32; 4], String> {
    let v = crate::game_ui::color(c)?;
    let f = |s: u32| ((v >> s) & 0xff) as f32 / 255.0;
    let lin = |x: f32| x.powf(2.2);
    Ok([lin(f(0)), lin(f(8)), lin(f(16)), f(24)])
}

fn check(st: &Style) -> Result<(), String> {
    let nums = [st.rate, st.life[0], st.life[1], st.speed[0], st.speed[1], st.spread, st.radius, st.gravity, st.drag, st.size[0], st.size[1], st.glow, st.additive, st.spin, st.bounce, st.duration];
    if nums.iter().chain(st.direction.iter()).chain(st.drift.iter()).any(|x| !x.is_finite()) {
        return Err("numbers must be finite".into());
    }
    rgba(&st.color[0])?;
    rgba(&st.color[1])?;
    let bad = |what: &str, lo: f32, hi: f32, v: f32| if (lo..=hi).contains(&v) { Ok(()) } else { Err(format!("{what} must be between {lo} and {hi} (got {v})")) };
    bad("rate", 0.0, 10_000.0, st.rate)?;
    bad("life", 0.01, 120.0, st.life[0])?;
    bad("life", 0.01, 120.0, st.life[1])?;
    bad("size", 0.0, 500.0, st.size[0])?;
    bad("size", 0.0, 500.0, st.size[1])?;
    bad("radius", 0.0, 1000.0, st.radius)?;
    bad("spread", 0.0, 180.0, st.spread)?;
    bad("additive", 0.0, 1.0, st.additive)?;
    bad("glow", 0.0, 1000.0, st.glow)?;
    if st.burst > 10_000 || st.max > MAX_PARTICLES as u32 {
        return Err(format!("burst may be at most 10000 and max at most {MAX_PARTICLES}"));
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
struct P {
    pos: Vec3,
    vel: Vec3,
    age: f32,
    life: f32,
    rot: f32,
    spin: f32,
}

#[derive(Debug)]
pub struct Emitter {
    pub preset: String,
    pub style: Style,
    /// site frame
    pub position: [f64; 3],
    /// follows this entity (its position plus `position` as an offset)
    pub entity: Option<u32>,
    pub age: f32,
    pub running: bool,
    acc: f32,
    seed: u64,
    uid: u32,
    ground: Option<f32>,
    parts: Vec<P>,
    colors: [[f32; 4]; 2],
}

impl Emitter {
    fn rand(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 40) as f32 / (1u64 << 24) as f32
    }

    fn spawn(&mut self, origin: Vec3) {
        let st = &self.style;
        let (life, speed, spread, radius, spin) = (st.life, st.speed, st.spread, st.radius, st.spin);
        let dir = Vec3::from(st.direction).normalize_or(Vec3::Y);
        let r = radius * self.rand().sqrt();
        let a = self.rand() * std::f32::consts::TAU;
        let pos = origin + Vec3::new(r * a.cos(), 0.0, r * a.sin());
        // a direction within the cone around `dir`
        let cos_max = spread.to_radians().cos();
        let z = 1.0 - self.rand() * (1.0 - cos_max);
        let phi = self.rand() * std::f32::consts::TAU;
        let sxy = (1.0 - z * z).max(0.0).sqrt();
        let (t1, t2) = dir.any_orthonormal_pair();
        let d = dir * z + t1 * (sxy * phi.cos()) + t2 * (sxy * phi.sin());
        let v = d * (speed[0] + (speed[1] - speed[0]) * self.rand());
        let l = life[0] + (life[1] - life[0]) * self.rand();
        let sp = spin.to_radians() * if self.rand() < 0.5 { -1.0 } else { 1.0 } * (0.5 + self.rand());
        let rot = self.rand() * std::f32::consts::TAU;
        self.parts.push(P { pos, vel: v, age: 0.0, life: l.max(0.01), rot, spin: sp });
    }

    /// Add one particle at `at` (from the emitter), moving at `vel` besides what the style gives it.
    pub fn throw(&mut self, at: Vec3, vel: Vec3) {
        if (self.parts.len() as u32) < self.style.max {
            self.spawn(at);
            if let Some(p) = self.parts.last_mut() {
                p.vel += vel;
            }
        }
    }

    /// Advance by dt. `origin` is where it emits now; `g` the gravity in m/s^2.
    fn step(&mut self, origin: Vec3, g: f32, dt: f32) {
        if self.running {
            self.age += dt;
            if self.age <= dt && self.style.burst > 0 {
                for _ in 0..self.style.burst.min(self.style.max) {
                    self.spawn(origin);
                }
            }
            self.acc += self.style.rate * dt;
            while self.acc >= 1.0 {
                self.acc -= 1.0;
                if (self.parts.len() as u32) < self.style.max {
                    self.spawn(origin);
                }
            }
            if self.style.duration > 0.0 && self.age >= self.style.duration {
                self.running = false;
            }
        }
        let st = &self.style;
        let acc = Vec3::new(0.0, -g * st.gravity, 0.0);
        let drift = Vec3::from(st.drift);
        let k = (-st.drag * dt).exp();
        // (particles live around the emitter, the ground's height is the site's)
        let floor = self.ground.map(|g| g - self.position[1] as f32);
        for p in self.parts.iter_mut() {
            p.age += dt;
            // drag pulls the velocity towards the drift
            p.vel = drift + (p.vel - drift) * k + acc * dt;
            p.pos += p.vel * dt;
            p.rot += p.spin * dt;
            if let Some(f) = floor
                && st.bounce >= 0.0 && p.pos.y < f {
                    p.pos.y = f;
                    if p.vel.y < 0.0 {
                        p.vel.y = -p.vel.y * st.bounce;
                        p.vel.x *= 0.6;
                        p.vel.z *= 0.6;
                    }
                }
        }
        self.parts.retain(|p| p.age < p.life);
    }

    pub fn seed_id(&self) -> u32 {
        self.uid
    }

    pub fn alive(&self) -> usize {
        self.parts.len()
    }

    pub fn finished(&self) -> bool {
        !self.running && self.parts.is_empty()
    }

    fn json(&self, id: u32) -> Value {
        json!({"id": id, "preset": self.preset, "position": self.position, "entity": self.entity, "running": self.running,
               "age": self.age, "particles": self.parts.len(), "style": self.style})
    }
}

#[derive(Default)]
pub struct Particles {
    pub emitters: BTreeMap<u32, Emitter>,
    next: u32,
    scratch: Vec<(f32, ParticleGpu)>,
}

impl Particles {
    pub fn total(&self) -> usize {
        self.emitters.values().map(|e| e.parts.len()).sum()
    }

    /// Make the emitters of a preset. Returns their ids (one, or several for compound presets).
    pub fn add(&mut self, name: &str, overrides: &Value, position: [f64; 3], entity: Option<u32>) -> Result<Vec<u32>, String> {
        if preset(name).is_none() {
            let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
            let hint = crate::settings::suggest(name, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
            return Err(format!("no particle preset '{name}'{hint}; presets: {}", names.join(", ")));
        }
        let parts = parts_of(name);
        if self.emitters.len() + parts.len() > MAX_EMITTERS {
            return Err(format!("at most {MAX_EMITTERS} particle emitters (stop_particles removes them)"));
        }
        let mut styles = vec![];
        for (_, base) in &parts {
            let st = merge(base, overrides)?;
            styles.push(st);
        }
        let mut ids = vec![];
        for ((sub, _), st) in parts.into_iter().zip(styles) {
            self.next += 1;
            let colors = [rgba(&st.color[0])?, rgba(&st.color[1])?];
            let preset = if sub.is_empty() { name.to_string() } else { format!("{name}.{sub}") };
            self.emitters.insert(
                self.next,
                Emitter { preset, style: st, position, entity, age: 0.0, running: true, acc: 0.0, seed: 0x9E37_79B9_7F4A_7C15 ^ (self.next as u64 * 0x1234_5678_9abc), uid: self.next, ground: None, parts: vec![], colors },
            );
            ids.push(self.next);
        }
        Ok(ids)
    }

    pub fn update(&mut self, id: u32, overrides: &Value) -> Result<(), String> {
        let e = self.emitters.get_mut(&id).ok_or(format!("no particle emitter {id} (list_particles)"))?;
        let st = merge(&e.style, overrides)?;
        e.colors = [rgba(&st.color[0])?, rgba(&st.color[1])?];
        e.style = st;
        Ok(())
    }
}

/// A style with the given fields replaced (unknown fields are refused with a suggestion).
fn merge(base: &Style, p: &Value) -> Result<Style, String> {
    let mut v = serde_json::to_value(base).map_err(|e| e.to_string())?;
    if let Some(o) = p.as_object() {
        for (k, val) in o {
            if v.get(k).is_none() {
                let keys: Vec<String> = v.as_object().map(|m| m.keys().cloned().collect()).unwrap_or_default();
                let hint = crate::settings::suggest(k, keys.iter().map(|s| s.as_str())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                return Err(format!("unknown particle field '{k}'{hint}"));
            }
            // a single colour or number stands for both ends
            v[k] = match (k.as_str(), val) {
                ("color", Value::String(c)) => json!([c, c]),
                ("size" | "life" | "speed", Value::Number(n)) => json!([n, n]),
                _ => val.clone(),
            };
        }
    }
    let st: Style = serde_json::from_value(v).map_err(|e| format!("particles: {e}"))?;
    check(&st)?;
    Ok(st)
}

/// Every frame: move emitters that follow entities, emit, simulate, drop finished emitters.
pub fn tick(e: &mut Engine, dt: f32) {
    if e.particles.emitters.is_empty() || dt <= 0.0 {
        return;
    }
    let fb = e.frame_body;
    let g = e.gravity_here() as f32;
    let follow: Vec<(u32, u32)> = e.particles.emitters.iter().filter_map(|(id, em)| em.entity.map(|x| (*id, x))).collect();
    let mut gone = vec![];
    for (id, ent) in follow {
        let pos = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == ent).map(|x| (x.position, x.snap_to_ground));
        match pos {
            Some((p, snap)) => {
                let y = if snap { e.ground_on(fb, p[0] as f64, p[2] as f64) + p[1] } else { p[1] };
                let em = e.particles.emitters.get_mut(&id).unwrap();
                em.position = [p[0] as f64, y as f64, p[2] as f64];
            }
            None => gone.push(id),
        }
    }
    for id in gone {
        if let Some(em) = e.particles.emitters.get_mut(&id) {
            em.running = false;
            em.entity = None;
        }
    }
    let ids: Vec<u32> = e.particles.emitters.keys().copied().collect();
    let mut finished = vec![];
    for id in ids {
        let (pos, needs_ground) = {
            let em = &e.particles.emitters[&id];
            (em.position, em.ground.is_none() && em.style.bounce >= 0.0)
        };
        if needs_ground {
            let gh = e.ground_on(fb, pos[0], pos[2]);
            e.particles.emitters.get_mut(&id).unwrap().ground = Some(gh);
        }
        let em = e.particles.emitters.get_mut(&id).unwrap();
        // particles live in a frame centred on the emitter's spot: x east, y up, z south
        em.step(Vec3::ZERO, g, dt);
        if em.finished() && em.entity.is_none() {
            finished.push(id);
        }
    }
    for id in finished {
        e.particles.emitters.remove(&id);
        e.agent.emit(e.time, "particles_finished", json!({"id": id}));
    }
}

/// The particles to draw, camera-relative and sorted far to near. `place` turns a site position into
/// (camera-relative origin, axes) for the body the player is on.
pub fn draw(p: &mut Particles, place: &dyn Fn([f64; 3]) -> Option<(DVec3, DMat3)>) -> Vec<ParticleGpu> {
    p.scratch.clear();
    for em in p.emitters.values() {
        // ground heights were measured relative to the emitter's own height
        let Some((o, axes)) = place(em.position) else { continue };
        let ax = axes.as_mat3();
        let oo = o.as_vec3();
        let floor_off = em.ground.map(|g| g - em.position[1] as f32);
        let st = &em.style;
        for q in &em.parts {
            let t = (q.age / q.life).clamp(0.0, 1.0);
            let c0 = em.colors[0];
            let c1 = em.colors[1];
            let col = [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t, c0[3] + (c1[3] - c0[3]) * t];
            // fade in over the first tenth of a life so nothing pops into being
            let a = col[3] * (t * 10.0).min(1.0);
            let mut lp = q.pos;
            if let Some(f) = floor_off {
                lp.y = lp.y.max(f);
            }
            let rel = oo + ax * lp;
            let size = st.size[0] + (st.size[1] - st.size[0]) * t;
            if size <= 0.0 || (a <= 0.001 && st.glow <= 0.0) {
                continue;
            }
            p.scratch.push((rel.length_squared(), ParticleGpu { pos: rel.to_array(), size, color: [col[0], col[1], col[2], a], params: [st.glow * (1.0 - t * 0.5), q.rot, st.additive, 0.0] }));
        }
    }
    p.scratch.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let n = p.scratch.len();
    // the nearest are kept when there are too many
    p.scratch[n.saturating_sub(MAX_PARTICLES)..].iter().map(|x| x.1).collect()
}

fn where_of(e: &Engine, p: &Value) -> Result<([f64; 3], Option<u32>), String> {
    if let Some(id) = p.get("entity").and_then(|v| v.as_u64()) {
        let c = e.scripts.ctx.borrow();
        let x = c.entities.iter().find(|x| x.id == id as u32).ok_or(format!("no entity {id}"))?;
        return Ok((x.position.map(|v| v as f64), Some(id as u32)));
    }
    match p.get("position").and_then(|v| v.as_array()) {
        Some(a) if a.len() == 3 => Ok(([a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)], None)),
        Some(a) if a.len() == 2 => {
            let (x, z) = (a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0));
            Ok(([x, e.ground(x as f32, z as f32) as f64, z], None))
        }
        _ => {
            // in front of the player, on the ground
            let st = e.player_local();
            Ok(([st.x, e.ground(st.x as f32, st.z as f32) as f64, st.z], None))
        }
    }
}

const STYLE_DOC: &str = "Fields that change the preset: light (brightness of the light it casts, 0 none), rate, burst, life [min,max], speed [min,max], direction [x,y,z], spread (deg), radius, gravity (multiple of g; negative rises), drag, drift [x,y,z] m/s, size [birth,death] m, color [\"#rrggbbaa\" birth, death] (one string for both), glow, additive 0..1, spin (deg/s), bounce (-1 none), duration (s, 0 = until stopped), max.";

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, boolean, int, obj, string, Tool};
    vec![
        Tool::new("particle_presets", "particles", "The built-in particle effects and every field of each (start from one and change what you need).")
            .returns("{presets: [{name, about, style}]}")
            .run(|_, _| Ok(json!({"presets": PRESETS.iter().map(|(n, a)| json!({"name": n, "about": a, "style": preset(n)})).collect::<Vec<_>>(), "fields": STYLE_DOC}))),
        Tool::new("spawn_particles", "particles", "Start a particle effect (smoke, fire, campfire, sparks, dust, steam, splash, explosion, magic, fireflies, leaves, snow, waterfall_mist, blood) at a place or on an entity, on the body the player is on. Bursts (dust, splash, explosion, blood) remove themselves when done; others run until stop_particles or their duration.")
            .param(string("preset", "Effect name (particle_presets).").req())
            .param(any("position", "[x, y, z] in the site frame, or [x, z] on the ground. Default: where the player stands."))
            .param(int("entity", "Follow this entity (its position plus nothing else); stops when it is deleted."))
            .param(obj("style", STYLE_DOC))
            .returns("{ids: [id...]} (compound presets such as campfire make several emitters)")
            .run(|e, p| {
                let name = p["preset"].as_str().unwrap_or("");
                let (pos, ent) = where_of(e, p)?;
                let ids = e.particles.add(name, p.get("style").unwrap_or(&Value::Null), pos, ent)?;
                Ok(json!({"ids": ids}))
            }),
        Tool::new("update_particles", "particles", "Change a running emitter: its style fields, position, or whether it runs.")
            .param(int("id", "Emitter id.").req())
            .param(obj("style", STYLE_DOC))
            .param(any("position", "[x, y, z] in the site frame."))
            .param(boolean("running", "false stops making new particles (the ones alive fade out); true starts again."))
            .returns("the emitter")
            .run(|e, p| {
                let id = p["id"].as_u64().unwrap_or(0) as u32;
                if let Some(st) = p.get("style") {
                    e.particles.update(id, st)?;
                }
                let em = e.particles.emitters.get_mut(&id).ok_or(format!("no particle emitter {id} (list_particles)"))?;
                if let Some(a) = p.get("position").and_then(|v| v.as_array()).filter(|a| a.len() == 3) {
                    em.position = [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0), a[2].as_f64().unwrap_or(0.0)];
                    em.entity = None;
                    em.ground = None;
                }
                if let Some(r) = p["running"].as_bool() {
                    em.running = r;
                    if r && em.style.duration > 0.0 {
                        em.age = 0.0;
                    }
                }
                Ok(em.json(id))
            }),
        Tool::new("stop_particles", "particles", "Stop emitters: by id, or all. Particles already made fade out unless now is true.")
            .param(int("id", "Emitter id."))
            .param(boolean("all", "Every emitter."))
            .param(boolean("now", "Remove the particles at once too."))
            .returns("{stopped}")
            .run(|e, p| {
                let now = p["now"].as_bool() == Some(true);
                let ids: Vec<u32> = if p["all"].as_bool() == Some(true) {
                    e.particles.emitters.keys().copied().collect()
                } else {
                    let id = p["id"].as_u64().ok_or("pass id or all")? as u32;
                    if !e.particles.emitters.contains_key(&id) {
                        return Err(format!("no particle emitter {id} (list_particles)"));
                    }
                    vec![id]
                };
                for id in &ids {
                    if now {
                        e.particles.emitters.remove(id);
                    } else if let Some(em) = e.particles.emitters.get_mut(id) {
                        em.running = false;
                        em.entity = None;
                    }
                }
                Ok(json!({"stopped": ids.len()}))
            }),
        Tool::new("list_particles", "particles", "Every particle emitter: preset, place, whether it runs, how many particles are alive, its full style.")
            .returns("{emitters: [...], particles}")
            .run(|e, _| Ok(json!({"emitters": e.particles.emitters.iter().map(|(id, em)| em.json(*id)).collect::<Vec<_>>(), "particles": e.particles.total()}))),
    ]
}

/// Particle requests from scripts, carried out after the scripts ran: (preset, position, entity, id to stop).
pub fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().particle_requests);
    for (preset, pos, ent, stop) in reqs {
        if let Some(id) = stop {
            if let Some(em) = e.particles.emitters.get_mut(&id) {
                em.running = false;
                em.entity = None;
            }
            continue;
        }
        let r = e.particles.add(&preset, &Value::Null, pos, ent);
        if let Err(err) = r {
            e.console.print(format!("particles: {err}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_valid_and_listed() {
        for (n, _) in PRESETS {
            let st = preset(n).unwrap_or_else(|| panic!("{n}"));
            check(&st).unwrap_or_else(|e| panic!("{n}: {e}"));
            for (_, s) in parts_of(n) {
                check(&s).unwrap();
            }
        }
        assert!(preset("smokee").is_none());
        let mut p = Particles::default();
        let err = p.add("smokee", &Value::Null, [0.0; 3], None).unwrap_err();
        assert!(err.contains("did you mean 'smoke'"), "{err}");
        let err = p.add("smoke", &json!({"rates": 3}), [0.0; 3], None).unwrap_err();
        assert!(err.contains("did you mean 'rate'"), "{err}");
        assert_eq!(p.add("campfire", &Value::Null, [0.0; 3], None).unwrap().len(), 3);
        // one colour or number stands for both ends
        let id = p.add("smoke", &json!({"color": "#ff0000", "size": 2}), [0.0; 3], None).unwrap()[0];
        assert_eq!(p.emitters[&id].style.size, [2.0, 2.0]);
        assert_eq!(p.emitters[&id].style.color[1], "#ff0000");
        assert!(p.add("smoke", &json!({"color": "red"}), [0.0; 3], None).is_err());
    }

    #[test]
    fn smoke_rises_sparks_fall_and_bursts_end() {
        let mut p = Particles::default();
        let smoke = p.add("smoke", &json!({"drift": [0, 0, 0]}), [0.0; 3], None).unwrap()[0];
        let sparks = p.add("sparks", &json!({"bounce": -1}), [0.0; 3], None).unwrap()[0];
        let dust = p.add("dust", &Value::Null, [0.0; 3], None).unwrap()[0];
        for _ in 0..120 {
            for em in p.emitters.values_mut() {
                em.step(Vec3::ZERO, 9.81, 1.0 / 60.0);
            }
        }
        let mean_y = |em: &Emitter| em.parts.iter().map(|q| q.pos.y).sum::<f32>() / em.parts.len().max(1) as f32;
        assert!(p.emitters[&smoke].alive() > 20 && mean_y(&p.emitters[&smoke]) > 0.5, "smoke rises");
        let low = p.emitters[&sparks].parts.iter().filter(|q| q.pos.y < 0.0).count();
        assert!(low > 0, "sparks fall below where they started when nothing stops them");
        assert!(!p.emitters[&dust].running, "a burst stops emitting");
        for _ in 0..400 {
            p.emitters.get_mut(&dust).unwrap().step(Vec3::ZERO, 9.81, 1.0 / 60.0);
        }
        assert!(p.emitters[&dust].finished(), "and is finished when its particles are gone");
    }

    #[test]
    fn the_ground_stops_what_bounces_and_draw_sorts_far_to_near() {
        let mut p = Particles::default();
        let id = p.add("splash", &Value::Null, [0.0, 10.0, 0.0], None).unwrap()[0];
        p.emitters.get_mut(&id).unwrap().ground = Some(9.0);
        for _ in 0..30 {
            p.emitters.get_mut(&id).unwrap().step(Vec3::ZERO, 9.81, 1.0 / 60.0);
        }
        let place = |pos: [f64; 3]| Some((DVec3::new(0.0, pos[1] - 12.0, -20.0), DMat3::IDENTITY));
        let v = draw(&mut p, &place);
        assert!(!v.is_empty());
        // it stays about the emitter however high the land lies (it once came down on a floor as high as the land)
        let highest = v.iter().map(|q| q.pos[1]).fold(f32::MIN, f32::max);
        assert!(highest < 1.0, "{highest}");
        for w in v.windows(2) {
            assert!(Vec3::from(w[0].pos).length() >= Vec3::from(w[1].pos).length() - 1e-4);
        }
        // nothing is drawn below the ground under the emitter: it is 1 m below the emitter, whose spot is at y = -2
        let lowest = v.iter().map(|q| q.pos[1]).fold(f32::MAX, f32::min);
        assert!(lowest >= -3.0 - 1e-3, "{lowest}");
    }
}
