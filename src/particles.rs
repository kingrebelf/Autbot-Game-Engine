//! Particle effects: smoke, fire, sparks, dust, steam, splashes, magic and more.
//!
//! An emitter sits at a place (or follows an entity) on the body the player is on and makes particles by a
//! preset, which any field can override. Particles are simulated on the CPU in the site frame (gravity, drag towards
//! the wind, eddies, a floor at the ground under the emitter) and drawn as quads facing the camera whose look
//! follows their `Kind` (shaders/particle.wgsl): billowing puffs, flames, streaks of sparks and drops, chips, leaves.
//! They are sorted far to near, with premultiplied alpha so smoke covers and fire glows in one pass. Some presets are
//! made of several emitters (`parts_of`): a campfire, a blaze, an explosion, a splash.

use crate::engine::Engine;
use crate::renderer::{ParticleGpu, MAX_PARTICLES};
use glam::{DMat3, DVec3, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// At most this many emitters at once.
pub const MAX_EMITTERS: usize = 256;

/// Which way the engine's wind blows (x east, z south; twin of `wind_gust` in shaders/common.wgsl).
const WIND_DIR: Vec3 = Vec3::new(0.9439, 0.0, 0.3304);
/// Metres a second of wind well above the ground at the `wind` setting 1.
const WIND_SPEED: f32 = 2.4;

/// What a particle looks like (K_* in shaders/particle.wgsl).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// a billowing cloud: smoke, steam, dust, a fireball
    #[default]
    Puff,
    /// a tongue of fire
    Flame,
    /// a glowing streak along its way
    Spark,
    /// a drop of water, a streak too
    Drop,
    /// a soft ball: motes, flakes
    Disc,
    /// a hard bit that tumbles: splinters, shards
    Chip,
    Leaf,
    /// fine water in the air: a veil without edge or billows
    Mist,
}

/// The air particles move through.
#[derive(Clone, Copy, Debug, Default)]
struct Air {
    /// m/s, site frame, some metres up
    wind: Vec3,
    /// seconds, for the eddies
    time: f32,
}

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
    /// constant drift in m/s, site frame, on top of the wind
    pub drift: [f32; 3],
    /// share of the wind (the `wind` setting) that carries it: 0 none, 1 all. Weaker near the ground
    pub wind: f32,
    /// speed of the eddies that stir it, m/s
    pub turbulence: f32,
    /// what each particle looks like: puff, flame, spark, drop, disc, chip, leaf
    pub kind: Kind,
    /// share of its life a puff glows like a fireball before it is smoke (0 = never)
    pub heat: f32,
    /// 0..1: how much of the upward launch speed is taken away (1 = out along the ground, only with the ground near)
    pub flatten: f32,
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
    ("splash", "water thrown up and falling back: white water, drops and mist (three emitters, one burst)"),
    ("explosion", "a flash, a rolling fireball that cools to dark smoke, sparks, a ring of dust and a column that lingers (six emitters)"),
    ("blaze", "a building or a car on fire: tall flames, thick dark smoke lit from below, embers (three emitters)"),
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
        drift: [0.0; 3],
        wind: 1.0,
        turbulence: 0.35,
        kind: Kind::Puff,
        heat: 0.0,
        flatten: 0.0,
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
        "smoke" => Style { color: s("#4a4642b8", "#8a878400"), life: [3.5, 6.5], gravity: -0.09, drag: 0.6, ..base },
        "fire" => Style {
            rate: 34.0,
            life: [0.45, 0.95],
            speed: [0.7, 1.5],
            spread: 10.0,
            radius: 0.22,
            gravity: -0.22,
            drag: 1.0,
            wind: 0.25,
            turbulence: 0.5,
            kind: Kind::Flame,
            size: [0.75, 0.35],
            color: s("#ff9a30b0", "#ff701800"),
            glow: 9.0,
            additive: 0.85,
            spin: 0.0,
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
            wind: 0.4,
            turbulence: 0.8,
            kind: Kind::Spark,
            size: [0.012, 0.007],
            color: s("#ffb050", "#ff7028"),
            glow: 40.0,
            additive: 1.0,
            spin: 0.0,
            bounce: 0.3,
            max: 300,
            ..base
        },
        "dust" => Style {
            rate: 0.0,
            burst: 60,
            life: [1.5, 3.5],
            speed: [0.5, 2.5],
            spread: 80.0,
            radius: 0.6,
            gravity: 0.015,
            drag: 1.5,
            wind: 0.7,
            size: [0.5, 2.5],
            color: s("#9a8a7080", "#b0a48c00"),
            duration: 0.1,
            ..base
        },
        "steam" => Style { rate: 25.0, life: [1.5, 3.0], speed: [0.8, 1.6], size: [0.3, 2.2], color: s("#eef2f430", "#ffffff00"), gravity: -0.08, ..base },
        "splash" => Style {
            rate: 0.0,
            burst: 150,
            life: [0.5, 1.3],
            speed: [1.8, 5.5],
            spread: 32.0,
            radius: 0.3,
            gravity: 1.0,
            drag: 0.25,
            wind: 0.1,
            turbulence: 0.0,
            kind: Kind::Drop,
            size: [0.022, 0.012],
            color: s("#f0f6fae0", "#f0f6fa90"),
            bounce: 0.0,
            spin: 0.0,
            duration: 0.1,
            ..base
        },
        "explosion" => Style {
            rate: 0.0,
            burst: 90,
            life: [1.6, 3.6],
            speed: [3.0, 13.0],
            spread: 95.0,
            radius: 0.6,
            gravity: -0.12,
            drag: 2.6,
            wind: 0.5,
            turbulence: 1.2,
            size: [1.6, 5.6],
            color: s("#2c2926f0", "#4a454000"),
            glow: 8.0,
            heat: 0.62,
            light: 14.0,
            spin: 45.0,
            duration: 0.1,
            max: 600,
            ..base
        },
        "blaze" => Style {
            rate: 40.0,
            life: [0.6, 1.3],
            speed: [1.6, 3.4],
            spread: 12.0,
            radius: 0.9,
            gravity: -0.35,
            size: [1.7, 0.9],
            turbulence: 1.0,
            light: 14.0,
            ..preset("fire")?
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
            kind: Kind::Disc, wind: 0.0, turbulence: 0.15, ..base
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
            kind: Kind::Disc, wind: 0.0, turbulence: 0.3, ..base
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
            kind: Kind::Leaf, wind: 0.5, turbulence: 0.5, ..base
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
            kind: Kind::Disc, wind: 1.0, turbulence: 0.4, ..base
        },
        "waterfall_mist" => Style { rate: 40.0, life: [2.0, 4.0], speed: [1.0, 3.0], spread: 70.0, radius: 2.0, size: [0.5, 4.0], color: s("#e0ecf4a0", "#ffffff00"), gravity: -0.02, drag: 1.0, wind: 0.6, turbulence: 0.6, ..base },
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
            size: [0.03, 0.02],
            color: s("#600808", "#40000000"),
            bounce: 0.0,
            spin: 0.0,
            duration: 0.1,
            kind: Kind::Drop, wind: 0.0, turbulence: 0.0, ..base
        },
        "campfire" => preset("fire")?,
        _ => return None,
    })
}

/// The emitters a preset makes (most make one). The first is the main one: the preset itself.
fn parts_of(name: &str) -> Vec<(&'static str, Style)> {
    let p = |n: &str| preset(n).unwrap();
    match name {
        "campfire" => vec![
            ("fire", Style { size: [0.62, 0.28], rate: 30.0, ..p("fire") }),
            ("sparks", Style { rate: 4.0, speed: [1.0, 3.0], spread: 25.0, gravity: -0.05, size: [0.007, 0.004], life: [0.8, 2.2], light: 0.0, ..p("sparks") }),
            ("smoke", Style { rate: 7.0, size: [0.4, 2.8], color: s("#5a565248", "#8a878400"), speed: [0.9, 1.5], ..p("smoke") }),
        ],
        "blaze" => vec![
            ("fire", p("blaze")),
            ("smoke", Style { rate: 16.0, life: [5.0, 9.0], speed: [2.0, 3.6], spread: 14.0, radius: 0.9, gravity: -0.12, turbulence: 1.0, size: [1.5, 8.0], color: s("#1e1b19e0", "#4a464300"), ..p("smoke") }),
            ("embers", Style { rate: 14.0, life: [1.2, 3.2], speed: [2.0, 5.0], spread: 25.0, radius: 0.8, gravity: -0.12, wind: 0.8, turbulence: 2.2, bounce: -1.0, size: [0.016, 0.008], ..p("sparks") }),
        ],
        "explosion" => vec![
            ("fireball", p("explosion")),
            ("flash", Style { burst: 1, life: [0.1, 0.1], speed: [0.0, 0.0], radius: 0.0, gravity: 0.0, turbulence: 0.0, kind: Kind::Disc, heat: 0.0, size: [9.0, 15.0], color: s("#ffe2b8d0", "#ffa85000"), glow: 26.0, additive: 1.0, light: 0.0, spin: 0.0, ..p("explosion") }),
            ("smoke", Style { burst: 60, life: [4.5, 9.5], speed: [2.0, 9.5], spread: 70.0, radius: 0.9, gravity: -0.05, drag: 1.5, heat: 0.12, size: [1.6, 8.0], color: s("#1f1c1ae8", "#4a464200"), light: 0.0, glow: 10.0, ..p("explosion") }),
            ("sparks", Style { rate: 0.0, burst: 130, duration: 0.1, life: [0.5, 1.9], speed: [8.0, 26.0], spread: 100.0, gravity: 1.0, drag: 0.9, turbulence: 0.0, size: [0.03, 0.015], ..p("sparks") }),
            ("dust", Style { burst: 60, life: [1.5, 3.8], speed: [6.0, 15.0], spread: 88.0, radius: 0.8, flatten: 0.96, gravity: 0.0, drag: 2.4, size: [0.7, 3.0], color: s("#7d715f98", "#8a7f6e00"), ..p("dust") }),
            ("column", Style { rate: 18.0, burst: 0, duration: 4.0, life: [5.0, 10.0], speed: [2.0, 4.5], spread: 14.0, radius: 0.8, gravity: -0.07, drag: 0.5, heat: 0.0, wind: 1.0, size: [1.4, 7.0], color: s("#24211fd0", "#524e4a00"), light: 0.0, glow: 0.0, ..p("explosion") }),
        ],
        "splash" => vec![
            ("drops", p("splash")),
            ("water", Style { burst: 24, life: [0.35, 0.8], speed: [1.6, 4.2], spread: 24.0, size: [0.16, 0.55], color: s("#f2f7fad8", "#f2f7fa00"), kind: Kind::Puff, spin: 60.0, bounce: -1.0, ..p("splash") }),
            ("mist", Style { burst: 9, life: [0.8, 1.7], speed: [0.4, 1.5], spread: 60.0, gravity: 0.06, drag: 1.5, wind: 0.8, turbulence: 0.3, size: [0.4, 1.7], color: s("#eef4f850", "#ffffff00"), kind: Kind::Puff, spin: 20.0, bounce: -1.0, ..p("splash") }),
        ],
        _ => vec![("", p(name))],
    }
}

/// What is asked of a preset of several emitters, said for one of them (`base`): the main one (`main`) gets the fields
/// as they are. For the others sizes, speeds, amounts, times and light keep their relation to the main one's
/// (`size` twice the main one's makes all of them twice as large), the air is the same for all, and what makes
/// each what it is (its colour, its look, how it falls) stays.
fn for_part(p: &Value, main: &Style, base: &Style) -> Result<Value, String> {
    let Some(o) = p.as_object() else { return Ok(Value::Null) };
    // (refuses what the main one would refuse)
    let asked = merge(main, p)?;
    let mean = |v: [f32; 2]| 0.5 * (v[0] + v[1]);
    let ratio = |a: f32, b: f32| if b.abs() > 1e-9 { a / b } else { 1.0 };
    let two = |v: [f32; 2], k: f32| json!([v[0] * k, v[1] * k]);
    let mut out = serde_json::Map::new();
    let mut more = 1.0f32;
    for (k, v) in o {
        let val = match k.as_str() {
            "size" => two(base.size, ratio(mean(asked.size), mean(main.size))),
            "speed" => two(base.speed, ratio(mean(asked.speed), mean(main.speed))),
            "life" => two(base.life, ratio(mean(asked.life), mean(main.life))),
            "radius" => json!(base.radius * ratio(asked.radius, main.radius)),
            "light" => json!(base.light * ratio(asked.light, main.light)),
            "rate" | "burst" => {
                // (a burst's `rate` and a fire's `burst` say nothing about its other parts)
                let f = if k == "rate" { ratio(asked.rate, main.rate) } else { ratio(asked.burst as f32, main.burst as f32) };
                more = more.max(f);
                out.insert("rate".into(), json!(base.rate * f));
                out.insert("burst".into(), json!((base.burst as f32 * f).ceil().min(10_000.0) as u32));
                continue;
            }
            "drift" | "wind" | "turbulence" => v.clone(),
            // a fire burns as long as asked; the parts of a burst have their own times
            "duration" if main.rate > 0.0 => v.clone(),
            _ => continue,
        };
        out.insert(k.clone(), val);
    }
    if more > 1.0 {
        out.insert("max".into(), json!(((base.max as f32 * more) as usize).min(MAX_PARTICLES)));
    }
    Ok(Value::Object(out))
}

/// #rgb, #rrggbb or #rrggbbaa as linear rgb and alpha.
pub fn rgba(c: &str) -> Result<[f32; 4], String> {
    let v = crate::game_ui::color(c)?;
    let f = |s: u32| ((v >> s) & 0xff) as f32 / 255.0;
    let lin = |x: f32| x.powf(2.2);
    Ok([lin(f(0)), lin(f(8)), lin(f(16)), f(24)])
}

fn check(st: &Style) -> Result<(), String> {
    let nums = [st.rate, st.life[0], st.life[1], st.speed[0], st.speed[1], st.spread, st.radius, st.gravity, st.drag, st.size[0], st.size[1], st.glow, st.additive, st.spin, st.bounce, st.duration, st.wind, st.turbulence, st.heat, st.flatten, st.light];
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
    bad("turbulence", 0.0, 50.0, st.turbulence)?;
    bad("heat", 0.0, 1.0, st.heat)?;
    bad("flatten", 0.0, 1.0, st.flatten)?;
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
    /// its own number, 0..1
    seed: f32,
    /// its size against the style's
    scale: f32,
}

/// The eddies at a place: a flow without sources (Arnold, Beltrami and Childress), so smoke swirls and does not
/// gather, turning over slowly. About -1.5..1.5 each way.
fn eddies(p: Vec3, t: f32) -> Vec3 {
    let q = p * 0.55 + Vec3::new(0.31 * t, -0.23 * t, 0.27 * t);
    let ((sx, cx), (sy, cy), (sz, cz)) = (q.x.sin_cos(), (q.y * 1.13).sin_cos(), (q.z * 0.91).sin_cos());
    Vec3::new(sz + 0.8 * cy, 0.7 * (0.8 * sx + cz), sy + 0.9 * cx)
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
    /// most particles alive at once so far (how far a burst's light has died down)
    peak: u32,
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
        let flatten = st.flatten;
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
        let mut v = d * (speed[0] + (speed[1] - speed[0]) * self.rand());
        v.y *= 1.0 - flatten;
        let l = life[0] + (life[1] - life[0]) * self.rand();
        let sp = spin.to_radians() * if self.rand() < 0.5 { -1.0 } else { 1.0 } * (0.5 + self.rand());
        let rot = self.rand() * std::f32::consts::TAU;
        let seed = self.rand();
        self.parts.push(P { pos, vel: v, age: 0.0, life: l.max(0.01), rot, spin: sp, seed, scale: 1.0 });
    }

    /// Add one particle at `at` (from the emitter), moving at `vel` besides what the style gives it, `scale` times as
    /// large as the style says and living that much shorter or longer.
    pub fn throw(&mut self, at: Vec3, vel: Vec3, scale: f32) {
        if (self.parts.len() as u32) < self.style.max {
            self.spawn(at);
            if let Some(p) = self.parts.last_mut() {
                p.vel = p.vel * scale.min(1.0) + vel;
                p.life *= 0.4 + 0.6 * scale;
                p.scale = scale;
            }
        }
    }

    /// Take the emitter to another place while what it has given off stays where it is (smoke of a train).
    pub fn carry(&mut self, to: [f64; 3]) {
        let d = Vec3::new((to[0] - self.position[0]) as f32, (to[1] - self.position[1]) as f32, (to[2] - self.position[2]) as f32);
        for p in &mut self.parts {
            p.pos -= d;
        }
        self.position = to;
    }

    /// The colour of what it gives off from now on; an unreadable one changes nothing.
    pub fn recolour(&mut self, from: &str) {
        if let Ok(c) = rgba(from) {
            self.colors[0] = c;
        }
    }

    /// Advance by dt. `origin` is where it emits now; `g` the gravity in m/s^2; `air` the wind and its eddies.
    fn step(&mut self, origin: Vec3, g: f32, air: Air, dt: f32) {
        self.age += dt;
        if self.running {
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
        let wind = air.wind * st.wind;
        let eddy = st.turbulence * (1.0 - k);
        let stirred = st.turbulence > 0.0;
        // (neighbouring emitters share the eddies between them)
        let home = Vec3::new(self.position[0].rem_euclid(1000.0) as f32, 0.0, self.position[2].rem_euclid(1000.0) as f32);
        for p in self.parts.iter_mut() {
            p.age += dt;
            // drag pulls the velocity towards the air's: less wind close to the ground, eddies that grow as it spreads
            let blown = drift + wind * (0.35 + 0.65 * (p.pos.y * 0.15).clamp(0.0, 1.0));
            p.vel = blown + (p.vel - blown) * k + acc * dt;
            if stirred {
                p.vel += eddies(p.pos + home, air.time) * eddy;
            }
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
        self.peak = self.peak.max(self.parts.len() as u32);
    }

    /// How much of its light it still gives off, 0..1: all while it burns; a fireball's goes as it cools, any other's
    /// as its last particles die.
    pub fn burning(&self) -> f32 {
        if self.running && self.style.duration <= 0.0 {
            return 1.0;
        }
        let st = &self.style;
        if st.heat > 0.0 {
            return (1.0 - self.age / (0.5 * (st.life[0] + st.life[1]) * st.heat).max(0.05)).clamp(0.0, 1.0).powi(2);
        }
        (self.parts.len() as f32 / self.peak.max(1) as f32).min(1.0)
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

    /// Make the emitters of a preset. Returns their ids (one, or several for compound presets, the main one first).
    pub fn add(&mut self, name: &str, overrides: &Value, position: [f64; 3], entity: Option<u32>) -> Result<Vec<u32>, String> {
        let main = known(name)?;
        let parts = parts_of(name);
        if self.emitters.len() + parts.len() > MAX_EMITTERS {
            return Err(format!("at most {MAX_EMITTERS} particle emitters (stop_particles removes them)"));
        }
        let mut styles = vec![];
        for (k, (sub, base)) in parts.iter().enumerate() {
            let st = if k == 0 { merge(base, overrides)? } else { merge(base, &for_part(overrides, &parts[0].1, base)?)? };
            styles.push((if sub.is_empty() { name.to_string() } else { format!("{name}.{sub}") }, st));
        }
        debug_assert!(styles.len() > 1 || parts[0].1 == main);
        styles.into_iter().map(|(n, st)| self.start(n, st, position, entity)).collect()
    }

    /// Make one emitter in the style of a preset (of the main part alone, for one made of several).
    pub fn add_one(&mut self, name: &str, overrides: &Value, position: [f64; 3]) -> Result<u32, String> {
        let st = merge(&known(name)?, overrides)?;
        if self.emitters.len() >= MAX_EMITTERS {
            return Err(format!("at most {MAX_EMITTERS} particle emitters (stop_particles removes them)"));
        }
        self.start(name.to_string(), st, position, None)
    }

    fn start(&mut self, preset: String, style: Style, position: [f64; 3], entity: Option<u32>) -> Result<u32, String> {
        self.next += 1;
        let colors = [rgba(&style.color[0])?, rgba(&style.color[1])?];
        let seed = 0x9E37_79B9_7F4A_7C15 ^ (self.next as u64 * 0x1234_5678_9abc);
        self.emitters.insert(self.next, Emitter { preset, style, position, entity, age: 0.0, running: true, acc: 0.0, seed, uid: self.next, ground: None, peak: 0, parts: vec![], colors });
        Ok(self.next)
    }

    pub fn update(&mut self, id: u32, overrides: &Value) -> Result<(), String> {
        let e = self.emitters.get_mut(&id).ok_or(format!("no particle emitter {id} (list_particles)"))?;
        let st = merge(&e.style, overrides)?;
        e.colors = [rgba(&st.color[0])?, rgba(&st.color[1])?];
        e.style = st;
        Ok(())
    }
}

/// A preset's style, or what is wrong with its name.
fn known(name: &str) -> Result<Style, String> {
    preset(name).ok_or_else(|| {
        let names: Vec<&str> = PRESETS.iter().map(|p| p.0).collect();
        let hint = crate::settings::suggest(name, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
        format!("no particle preset '{name}'{hint}; presets: {}", names.join(", "))
    })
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
    let blow = e.settings.wind.clamp(0.0, 10.0) * e.cosmos.bodies[fb].def.atmosphere.clamp(0.0, 1.0) as f32;
    // (it comes in gusts)
    let t = (e.time % 10_000.0) as f32;
    let gust = 0.85 + 0.25 * (t * 0.37).sin() + 0.15 * (t * 1.03 + 1.0).sin();
    let air = Air { wind: WIND_DIR * (WIND_SPEED * blow * gust), time: t };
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
            (em.position, em.ground.is_none() && (em.style.bounce >= 0.0 || em.style.flatten > 0.0))
        };
        if needs_ground {
            let gh = e.ground_on(fb, pos[0], pos[2]);
            let em = e.particles.emitters.get_mut(&id).unwrap();
            em.ground = Some(gh);
            // what runs out along the ground needs one: none for a blast in the air
            if em.style.flatten > 0.0 && pos[1] as f32 - gh > 3.0 * em.style.size[1] {
                em.running = false;
            }
        }
        let em = e.particles.emitters.get_mut(&id).unwrap();
        // particles live in a frame centred on the emitter's spot: x east, y up, z south
        em.step(Vec3::ZERO, g, air, dt);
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
        let puffy = matches!(st.kind, Kind::Puff | Kind::Mist);
        for q in &em.parts {
            let t = (q.age / q.life).clamp(0.0, 1.0);
            let c0 = em.colors[0];
            let c1 = em.colors[1];
            // no two alike: some larger, some darker
            let own = (q.seed * 17.0).fract();
            let (big, shade) = if puffy { (0.72 + 0.6 * q.seed, 0.84 + 0.30 * own) } else { (0.75 + 0.5 * q.seed, 1.0) };
            let col = [c0[0] + (c1[0] - c0[0]) * t, c0[1] + (c1[1] - c0[1]) * t, c0[2] + (c1[2] - c0[2]) * t].map(|c| c * shade);
            // born within a few frames, so nothing pops into being
            let a = (c0[3] + (c1[3] - c0[3]) * t) * (q.age / (0.1 * q.life).min(0.07)).min(1.0);
            let mut lp = q.pos;
            if let Some(f) = floor_off {
                lp.y = lp.y.max(f);
            }
            let rel = oo + ax * lp;
            // (a puff spreads fast at first, then ever slower)
            let grown = if puffy { t.powf(0.6) } else { t };
            let size = (st.size[0] + (st.size[1] - st.size[0]) * grown) * big * q.scale;
            if size <= 0.0 || (a <= 0.001 && st.glow <= 0.0) {
                continue;
            }
            let heat = if st.heat > 0.0 { (1.0 - t / (st.heat * (0.6 + 0.8 * own))).max(0.0) } else { 0.0 };
            let v = ax * q.vel;
            p.scratch.push((
                rel.length_squared(),
                ParticleGpu { pos: rel.to_array(), size, color: [col[0], col[1], col[2], a], params: [st.glow * (1.0 - t * 0.5), q.rot, st.additive, st.kind as u32 as f32], vel: [v.x, v.y, v.z, q.age], more: [t, q.seed, heat, (st.heat > 0.0) as u32 as f32] },
            ));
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

const STYLE_DOC: &str = "Fields that change the preset: light (brightness of the light it casts, 0 none), rate, burst, life [min,max], speed [min,max], direction [x,y,z], spread (deg), radius, gravity (multiple of g; negative rises), drag, drift [x,y,z] m/s, wind (share of the wind setting that carries it, 0 none 1 all), turbulence (eddies, m/s), kind (puff, flame, spark, drop, disc, chip, leaf, mist), heat (share of its life a puff glows as a fireball), flatten (0..1, 1 = out along the ground), size [birth,death] m, color [\"#rrggbbaa\" birth, death] (one string for both), glow, additive 0..1, spin (deg/s), bounce (-1 none), duration (s, 0 = until stopped), max. For presets of several emitters size, speed, life, radius, light, rate and burst scale all parts alike, drift, wind and turbulence go to all, the rest to the main one.";

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, boolean, int, obj, string, Tool};
    vec![
        Tool::new("particle_presets", "particles", "The built-in particle effects and every field of each (start from one and change what you need).")
            .returns("{presets: [{name, about, style}]}")
            .run(|_, _| Ok(json!({"presets": PRESETS.iter().map(|(n, a)| json!({"name": n, "about": a, "style": preset(n)})).collect::<Vec<_>>(), "fields": STYLE_DOC}))),
        Tool::new("spawn_particles", "particles", "Start a particle effect (smoke, fire, campfire, sparks, dust, steam, splash, explosion, blaze, magic, fireflies, leaves, snow, waterfall_mist, blood) at a place or on an entity, on the body the player is on. Bursts (dust, splash, explosion, blood) remove themselves when done; others run until stop_particles or their duration.")
            .param(string("preset", "Effect name (particle_presets).").req())
            .param(any("position", "[x, y, z] in the site frame, or [x, z] on the ground. Default: where the player stands."))
            .param(int("entity", "Follow this entity (its position plus nothing else); stops when it is deleted."))
            .param(obj("style", STYLE_DOC))
            .returns("{ids: [id...]} (compound presets such as campfire, blaze, splash and explosion make several emitters, the main one first)")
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
                em.step(Vec3::ZERO, 9.81, Air::default(), 1.0 / 60.0);
            }
        }
        let mean_y = |em: &Emitter| em.parts.iter().map(|q| q.pos.y).sum::<f32>() / em.parts.len().max(1) as f32;
        assert!(p.emitters[&smoke].alive() > 20 && mean_y(&p.emitters[&smoke]) > 0.5, "smoke rises");
        let low = p.emitters[&sparks].parts.iter().filter(|q| q.pos.y < 0.0).count();
        assert!(low > 0, "sparks fall below where they started when nothing stops them");
        assert!(!p.emitters[&dust].running, "a burst stops emitting");
        for _ in 0..400 {
            p.emitters.get_mut(&dust).unwrap().step(Vec3::ZERO, 9.81, Air::default(), 1.0 / 60.0);
        }
        assert!(p.emitters[&dust].finished(), "and is finished when its particles are gone");
    }

    #[test]
    fn the_ground_stops_what_bounces_and_draw_sorts_far_to_near() {
        let mut p = Particles::default();
        let id = p.add("splash", &Value::Null, [0.0, 10.0, 0.0], None).unwrap()[0];
        p.emitters.get_mut(&id).unwrap().ground = Some(9.0);
        for _ in 0..30 {
            p.emitters.get_mut(&id).unwrap().step(Vec3::ZERO, 9.81, Air::default(), 1.0 / 60.0);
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

    /// Fields of a preset of several emitters scale its parts together and leave what they are alone.
    #[test]
    fn compound_presets_scale_as_one() {
        let mut p = Particles::default();
        let plain = p.add("explosion", &Value::Null, [0.0; 3], None).unwrap();
        let main = preset("explosion").unwrap();
        let big = p.add("explosion", &json!({"size": [main.size[0] * 2.0, main.size[1] * 2.0], "light": main.light * 3.0, "color": "#0000ff"}), [0.0; 3], None).unwrap();
        assert_eq!((plain.len(), big.len()), (6, 6));
        for (a, b) in plain.iter().zip(&big) {
            let (a, b) = (&p.emitters[a], &p.emitters[b]);
            assert_eq!(a.preset, b.preset);
            assert!((b.style.size[1] / a.style.size[1] - 2.0).abs() < 1e-3, "{}", a.preset);
            assert!((b.style.light - a.style.light * 3.0).abs() < 1e-3, "{}", a.preset);
            assert_eq!(a.style.speed, b.style.speed);
            assert_eq!(a.style.kind, b.style.kind);
            assert_eq!(b.style.color[0] == "#0000ff", b.preset == "explosion.fireball");
        }
        // twice as much fire, twice as much smoke; bursts all end by themselves
        let fire = p.add("campfire", &json!({"rate": 60, "wind": 0}), [0.0; 3], None).unwrap();
        assert!((p.emitters[&fire[2]].style.rate - 14.0).abs() < 1e-3);
        assert!(fire.iter().all(|i| p.emitters[i].style.wind == 0.0));
        assert!(p.add("explosion", &json!({"sizes": 3}), [0.0; 3], None).is_err());
        for _ in 0..900 {
            for id in &big {
                p.emitters.get_mut(id).unwrap().step(Vec3::ZERO, 9.81, Air::default(), 1.0 / 60.0);
            }
        }
        for id in &big {
            assert!(p.emitters[id].finished(), "{}", p.emitters[id].preset);
        }
    }

    /// The wind carries smoke downwind, more of it higher up, and leaves alone what is told to stay.
    #[test]
    fn wind_carries_smoke() {
        let mut p = Particles::default();
        let ids = [json!({}), json!({"wind": 0.0})].map(|s| p.add("smoke", &s, [0.0; 3], None).unwrap()[0]);
        let air = Air { wind: WIND_DIR * 4.0, time: 0.0 };
        for _ in 0..240 {
            for em in p.emitters.values_mut() {
                em.step(Vec3::ZERO, 9.81, air, 1.0 / 60.0);
            }
        }
        let along = |id: u32| {
            let v = &p.emitters[&id].parts;
            v.iter().map(|q| q.pos.dot(WIND_DIR)).sum::<f32>() / v.len() as f32
        };
        assert!(along(ids[0]) > 1.5, "{}", along(ids[0]));
        assert!(along(ids[1]).abs() < 0.6, "{}", along(ids[1]));
        // the eddies move it about without making it all go one way
        // (averaged over one whole wave each way)
        let wave = std::f32::consts::TAU / 0.55 * Vec3::new(1.0, 1.0 / 1.13, 1.0 / 0.91);
        let mean = (0..8000).map(|i| eddies(wave * Vec3::new((i % 20) as f32, (i / 20 % 20) as f32, (i / 400) as f32) / 20.0, 3.0)).sum::<Vec3>() / 8000.0;
        assert!(mean.length() < 0.01, "{mean}");
    }

    /// The numbers of the kinds are the shader's.
    #[test]
    fn kinds_match_the_shader() {
        let src = include_str!("../shaders/particle.wgsl");
        for (n, k) in [("PUFF", Kind::Puff), ("FLAME", Kind::Flame), ("SPARK", Kind::Spark), ("DROP", Kind::Drop), ("DISC", Kind::Disc), ("CHIP", Kind::Chip), ("LEAF", Kind::Leaf), ("MIST", Kind::Mist)] {
            assert!(src.contains(&format!("const K_{n}: u32 = {}u;", k as u32)), "{n}");
        }
    }
}
