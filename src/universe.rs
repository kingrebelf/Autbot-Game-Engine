//! Universe data model: Universe > Galaxy > StarSystem > Body (star, planet, moon).
//!
//! Positions are f64 metres. Each body has its own *body-fixed* frame (origin
//! at its centre, +Y through the north pole, rotating with the body); the
//! player, terrain, vegetation and physics live in the body-fixed frame of
//! the dominant body. The whole tree is plain serde data, so it round-trips
//! through scene JSON and can be edited by hand or by an agent.
//!
//! Conventions
//! - Direction for latitude/longitude (degrees): (cos lat cos lon, sin lat, -cos lat sin lon).
//! - Bodies spin and orbit counter-clockwise seen from +Y.
//! - A *site* is a point on a body with a local tangent frame: X east, Y up,
//!   Z south (so yaw 0 looks north, like the old flat world looked along -Z).
//!   Local coordinates (x, y, z) map onto the globe with an azimuthal
//!   equidistant projection around the site: straight lines from the site
//!   keep their length, and y is the height above the datum radius.

use crate::procgen::{self, Biome, BodyData, TerrainRecipe};
use glam::{DMat3, DQuat, DVec3};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const G_CONST: f64 = 6.674e-11;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum BodyKind {
    Star,
    #[default]
    Planet,
    Moon,
}

/// Keplerian orbit around the parent body. Angles in degrees.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Orbit {
    pub semi_major_axis: f64,
    pub eccentricity: f64,
    pub inclination: f64,
    pub ascending_node: f64,
    pub arg_periapsis: f64,
    /// mean anomaly at universe time 0
    pub mean_anomaly: f64,
    /// seconds. Always derived from the parent's mass and the semi-major axis
    /// (Kepler's third law); a value typed here is ignored when the system is compiled.
    pub period: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Body {
    pub name: String,
    pub kind: BodyKind,
    /// name of the body this one orbits ("" = centre of the star system)
    pub parent: String,
    /// datum radius in metres (terrain heights are measured from it)
    pub radius: f64,
    /// kg; 0 = derive from surface_gravity
    pub mass: f64,
    /// m/s^2 at the datum radius (g = G M / r^2); 0 = derive from mass
    pub surface_gravity: f64,
    /// seconds per turn against the stars (sidereal; 0 = does not spin, negative = retrograde).
    /// The day from noon to noon is a little longer, see `Cosmos::solar_day`.
    pub rotation_period: f64,
    /// degrees between the spin axis and the system's +Y
    pub axial_tilt: f64,
    /// compass direction (degrees) the axis leans towards
    pub tilt_azimuth: f64,
    /// spin angle in degrees at universe time 0
    pub spin_phase: f64,
    pub orbit: Orbit,
    pub seed: u32,
    /// name of a built-in recipe (see procgen::PRESETS), used when `terrain` is not given
    pub preset: String,
    pub terrain: Option<TerrainRecipe>,
    pub biome: Option<Biome>,
    /// biomes from the library placed by climate: "all", one name, a list, or {name: weight} (see biomes.rs)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub biomes: Option<crate::biomes::BiomeSel>,
    /// (ground agent) the planet's own climate rules for placing those biomes; None = Earth-like
    #[serde(skip_serializing_if = "Option::is_none")]
    pub climate: Option<crate::biomes::ClimateRules>,
    /// (ground agent) dials for the size and density of plants and stones, with per-biome overrides; None = as the biomes say
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flora: Option<crate::biomes::FloraRules>,
    /// (ground agent) terrain shape knobs (relief, ruggedness, flatness, slope cap ...), with per-biome overrides; None = the recipe as it is
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<crate::shape::ShapeRules>,
    /// how the planet was made, for a recipe that simulates it (preset `simulated`, see geology.rs); None = as the recipe says
    #[serde(skip_serializing_if = "Option::is_none")]
    pub geology: Option<crate::geology::GeoRules>,
    /// 0 = airless, 1 = Earth-like sky and haze
    pub atmosphere: f32,
    /// default site [latitude, longitude] in degrees
    pub spawn: Option<[f64; 2]>,
}

impl Default for Body {
    fn default() -> Self {
        Body {
            name: "body".into(),
            kind: BodyKind::Planet,
            parent: String::new(),
            radius: 100_000.0,
            mass: 0.0,
            surface_gravity: 9.81,
            rotation_period: 86_400.0,
            axial_tilt: 0.0,
            tilt_azimuth: 0.0,
            spin_phase: 0.0,
            orbit: Orbit::default(),
            seed: 1,
            preset: "earthlike".into(),
            terrain: None,
            biome: None,
            biomes: None,
            climate: None,
            flora: None,
            shape: None,
            geology: None,
            atmosphere: 1.0,
            spawn: None,
        }
    }
}

impl Body {
    pub fn mass_kg(&self) -> f64 {
        if self.mass > 0.0 { self.mass } else { self.surface_gravity * self.radius * self.radius / G_CONST }
    }

    /// Mass, radius, mean density, surface gravity and escape velocity, all consistent.
    pub fn physical(&self) -> Physical {
        Physical::from_radius_mass(self.radius, self.mass_kg())
    }
}

/// The bulk properties of a spherical body. Any two fix the other three.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Physical {
    /// m
    pub radius: f64,
    /// kg
    pub mass: f64,
    /// kg/m^3
    pub density: f64,
    /// m/s^2 at the datum radius
    pub surface_gravity: f64,
    /// m/s from the datum radius
    pub escape_velocity: f64,
}

/// What a caller knows about a body (`None` = not given).
#[derive(Clone, Copy, Debug, Default)]
pub struct PhysicalInput {
    pub radius: Option<f64>,
    pub mass: Option<f64>,
    pub density: Option<f64>,
    pub surface_gravity: Option<f64>,
    pub escape_velocity: Option<f64>,
}

impl Physical {
    pub fn from_radius_mass(radius: f64, mass: f64) -> Physical {
        let r = radius.max(1e-9);
        Physical {
            radius,
            mass,
            density: mass / (4.0 / 3.0 * std::f64::consts::PI * r * r * r),
            surface_gravity: G_CONST * mass / (r * r),
            escape_velocity: (2.0 * G_CONST * mass / r).sqrt(),
        }
    }

    /// Work out a body from any sufficient subset of radius, mass, density,
    /// surface gravity and escape velocity. Two independent values are needed;
    /// extra ones must agree with them to within 1%.
    pub fn solve(i: PhysicalInput) -> Result<Physical, String> {
        use std::f64::consts::PI;
        let names = ["radius", "mass", "density", "surface_gravity", "escape_velocity"];
        let vals = [i.radius, i.mass, i.density, i.surface_gravity, i.escape_velocity];
        for (n, v) in names.iter().zip(vals) {
            if let Some(v) = v
                && !(v.is_finite() && v > 0.0) {
                    return Err(format!("{n} must be a positive number (got {v})"));
                }
        }
        let given: Vec<&str> = names.iter().zip(vals).filter(|(_, v)| v.is_some()).map(|(n, _)| *n).collect();
        let need = "pass any two of radius (m), mass (kg), density (kg/m^3), surface_gravity (m/s^2) and escape_velocity (m/s); the rest is derived";
        if given.len() < 2 {
            return Err(format!("not enough to fix the body: got {}; {need}", if given.is_empty() { "nothing".to_string() } else { given.join(", ") }));
        }
        let g4 = 4.0 / 3.0 * PI * G_CONST;
        let r = match (i.radius, i.mass, i.density, i.surface_gravity, i.escape_velocity) {
            (Some(r), ..) => r,
            (_, Some(m), _, Some(g), _) => (G_CONST * m / g).sqrt(),
            (_, Some(m), Some(d), ..) => (3.0 * m / (4.0 * PI * d)).cbrt(),
            (_, Some(m), _, _, Some(ve)) => 2.0 * G_CONST * m / (ve * ve),
            (_, _, Some(d), Some(g), _) => g / (g4 * d),
            (_, _, _, Some(g), Some(ve)) => ve * ve / (2.0 * g),
            (_, _, Some(d), _, Some(ve)) => ve / (2.0 * g4 * d).sqrt(),
            _ => return Err(format!("not enough to fix the body; {need}")),
        };
        let m = match (i.mass, i.surface_gravity, i.density, i.escape_velocity) {
            (Some(m), ..) => m,
            (_, Some(g), ..) => g * r * r / G_CONST,
            (_, _, Some(d), _) => d * 4.0 / 3.0 * PI * r * r * r,
            (_, _, _, Some(ve)) => ve * ve * r / (2.0 * G_CONST),
            _ => return Err(format!("not enough to fix the body; {need}")),
        };
        let p = Physical::from_radius_mass(r, m);
        let derived = [p.radius, p.mass, p.density, p.surface_gravity, p.escape_velocity];
        for ((n, v), d) in names.iter().zip(vals).zip(derived) {
            if let Some(v) = v
                && (v - d).abs() > 0.01 * d.abs().max(1e-300) {
                    return Err(format!(
                        "the values contradict each other: {} give {n} = {d:.6e}, but {n} = {v:.6e} was passed. Pass only two of radius, mass, density, surface_gravity and escape_velocity, or make them agree (g = G M / r^2, density = M / (4/3 pi r^3), escape velocity = sqrt(2 G M / r)).",
                        given.iter().filter(|x| *x != n).take(2).cloned().collect::<Vec<_>>().join(" and ")
                    ));
                }
        }
        Ok(p)
    }
}

/// Fraction (0 to 1) of a disc of angular radius `rs` hidden behind a disc of
/// angular radius `rb` whose centre is `d` radians away.
pub fn disc_overlap(rs: f64, rb: f64, d: f64) -> f64 {
    if rs <= 0.0 || rb <= 0.0 || d >= rs + rb {
        return 0.0;
    }
    if d <= (rb - rs).abs() {
        return if rb >= rs { 1.0 } else { (rb * rb) / (rs * rs) };
    }
    let a = ((d * d + rs * rs - rb * rb) / (2.0 * d * rs)).clamp(-1.0, 1.0).acos();
    let b = ((d * d + rb * rb - rs * rs) / (2.0 * d * rb)).clamp(-1.0, 1.0).acos();
    let k = ((-d + rs + rb) * (d + rs - rb) * (d - rs + rb) * (d + rs + rb)).max(0.0).sqrt();
    ((rs * rs * a + rb * rb * b - 0.5 * k) / (std::f64::consts::PI * rs * rs)).clamp(0.0, 1.0)
}

/// One body as seen from a point (see `Cosmos::sky`).
#[derive(Clone, Debug, Serialize)]
pub struct SkyBody {
    pub name: String,
    pub kind: BodyKind,
    /// unit vector towards it, in the observer body's fixed frame
    #[serde(skip)]
    pub dir: DVec3,
    pub distance: f64,
    /// degrees
    pub angular_diameter: f64,
    /// lit fraction of its disc as seen from here (1 = full, 0 = new); 1 for stars
    pub phase: f64,
    /// fraction of the star's disc hidden from that body by another one (1 = it is in full shadow)
    pub in_shadow: f64,
}

/// The sky from a point on or near a body.
#[derive(Clone, Debug, Serialize)]
pub struct Sky {
    /// unit vector towards the star, in the observer body's fixed frame
    #[serde(skip)]
    pub sun_dir: DVec3,
    pub sun_distance: f64,
    /// fraction of the star's disc covered by another body (a solar eclipse), 0 to 1
    pub eclipse: f64,
    pub eclipsed_by: Option<String>,
    pub bodies: Vec<SkyBody>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StarSystem {
    pub name: String,
    /// position in the galaxy, light years
    pub position: [f64; 3],
    pub bodies: Vec<Body>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Galaxy {
    pub name: String,
    /// position in the universe, light years
    pub position: [f64; 3],
    pub systems: Vec<StarSystem>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Universe {
    pub name: String,
    pub galaxies: Vec<Galaxy>,
    /// the star system being simulated: [galaxy index, system index]
    pub active: [usize; 2],
    /// the body the player starts on; `time_of_day` is the local solar time at its spawn site
    pub home: String,
}

impl Default for Universe {
    fn default() -> Self {
        Universe::default_system(1337, 320_000.0)
    }
}

impl Universe {
    /// One star, one Earth-like forest planet with a moon, and a desert planet further out.
    ///
    /// The home planet's radius defaults to 320 km: large enough that the old
    /// 80 km forest region is about 4% of the circumference and the ground-level
    /// horizon is over a kilometre away, small enough that the horizon visibly
    /// curves from a few kilometres up and low orbit is a short flight.
    pub fn default_system(seed: u32, radius: f64) -> Universe {
        let star = Body {
            name: "Helion".into(),
            kind: BodyKind::Star,
            radius: 7.0e7,
            mass: 2.68e28,
            surface_gravity: 0.0,
            rotation_period: 0.0,
            preset: String::new(),
            atmosphere: 0.0,
            ..Default::default()
        };
        // Terra's day from noon to noon is 24 hours; it spins a little faster than that
        // against the stars because it also goes around Helion (once in about 100 days)
        let terra_axis = 1.5e10;
        let planet = Body {
            name: "Terra".into(),
            kind: BodyKind::Planet,
            parent: "Helion".into(),
            radius,
            surface_gravity: 9.81,
            rotation_period: sidereal_from_solar(86_400.0, kepler_period(terra_axis, star.mass)),
            axial_tilt: 20.8,
            orbit: Orbit { semi_major_axis: terra_axis, mean_anomaly: 40.0, ..Default::default() },
            seed,
            preset: "earthlike".into(),
            atmosphere: 1.0,
            ..Default::default()
        };
        let moon = Body {
            name: "Selene".into(),
            kind: BodyKind::Moon,
            parent: "Terra".into(),
            radius: radius * 0.1875,
            surface_gravity: 1.62,
            rotation_period: 0.0,
            orbit: Orbit { semi_major_axis: radius * 15.0, inclination: 18.0, mean_anomaly: 205.0, ..Default::default() },
            seed: seed ^ 0x5e1e,
            preset: "moon".into(),
            atmosphere: 0.0,
            spawn: Some([0.0, 0.0]),
            ..Default::default()
        };
        let outer = Body {
            name: "Rust".into(),
            kind: BodyKind::Planet,
            parent: "Helion".into(),
            radius: radius * 0.6,
            surface_gravity: 3.7,
            rotation_period: 90_000.0,
            axial_tilt: 25.0,
            orbit: Orbit { semi_major_axis: 2.6e10, mean_anomaly: 130.0, inclination: 2.0, ..Default::default() },
            seed: seed ^ 0xde5e,
            preset: "desert".into(),
            atmosphere: 0.25,
            spawn: Some([0.0, 0.0]),
            ..Default::default()
        };
        Universe {
            name: "Autbot Universe".into(),
            galaxies: vec![Galaxy { name: "Home Galaxy".into(), position: [0.0; 3], systems: vec![StarSystem { name: "Helion System".into(), position: [0.0; 3], bodies: vec![star, planet, moon, outer] }] }],
            active: [0, 0],
            home: "Terra".into(),
        }
    }

    /// The world a game starts in without a scene: `default_system` with the home planet's biomes following
    /// its climate (latitude bands, rain belts, deserts, ice caps) and more sea, as on the showcase planet, while
    /// the land round the spawn stays as `default_system` has it (see `fit_home_world`). Scenes saved without a
    /// universe still get `default_system`, the forest planet, so they look as they always did.
    pub fn new_world(seed: u32, radius: f64, home_sea: f32) -> Universe {
        let mut u = Universe::default_system(seed, radius);
        u.fit_home_world(seed, home_sea);
        u
    }

    /// Give the home planet (an earthlike one) the climate and seas of `new_world`, keeping its spawn: the site
    /// `default_system`'s forest planet would choose, with the same land within `HOME_KEEP` metres of it. The
    /// continents come in later (by the showcase's `SHOWCASE_SEA_SHIFT`, less if the spawn is nearer a coast than
    /// that allows) over a deeper sea bed, and the climate round the spawn is the home forest
    /// (`ClimateRules::home_forest`).
    pub fn fit_home_world(&mut self, seed: u32, home_sea: f32) {
        let mut plain = self.clone();
        let Some(i) = plain.system().and_then(|sys| sys.bodies.iter().position(|b| b.name == self.home)) else { return };
        if let Some(b) = plain.system_mut().and_then(|sys| sys.bodies.get_mut(i)) {
            (b.terrain, b.biome, b.biomes, b.climate, b.spawn, b.shape, b.flora) = (None, None, None, None, None, None, None);
            b.preset = "earthlike".into();
        }
        let Ok(c) = Cosmos::build(plain, seed, home_sea) else { return };
        let sp = c.pick_spawn(c.home);
        let data = &c.bodies[c.home].data;
        let Some((mut t, _)) = procgen::preset("earthlike", data.radius) else { return };
        // how far the continents layer's noise stays above its top (where the land is whole) round the spawn
        let l = data.layers[0];
        let site = Site::new(c.home, data.radius, sp[0], sp[1]);
        let mut m = f32::MAX;
        for k in 0..2000 {
            let (a, r) = (k as f64 * 2.399, HOME_KEEP * ((k as f64 + 0.5) / 2000.0).sqrt());
            let p = procgen::WPos::from_d(site.dir(r * a.cos(), r * a.sin()) * data.radius);
            m = m.min(procgen::fbm3(p, l.u[1] as i32, l.u[2], l.u[3], l.x[2].to_bits()) - l.v[2]);
        }
        let shift = (m - 0.01).clamp(0.0, procgen::SHOWCASE_SEA_SHIFT);
        t.layers[0].lo += shift;
        t.layers[0].hi += shift;
        t.layers[0].amplitude = procgen::SHOWCASE_SEA_DEPTH;
        if let Some(b) = self.system_mut().and_then(|sys| sys.bodies.get_mut(i)) {
            b.preset = "earthlike".into();
            b.terrain = Some(t);
            b.biome = None;
            b.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
            b.climate = Some(crate::biomes::ClimateRules { home_forest: true, ..Default::default() });
            b.spawn = Some(sp);
        }
    }

    #[allow(dead_code)]
    pub fn system(&self) -> Option<&StarSystem> {
        self.galaxies.get(self.active[0])?.systems.get(self.active[1])
    }
    pub fn system_mut(&mut self) -> Option<&mut StarSystem> {
        self.galaxies.get_mut(self.active[0])?.systems.get_mut(self.active[1])
    }
}

/// `Universe::fit_home_world`: the land within this many metres of the spawn is kept as it was.
pub const HOME_KEEP: f64 = 8000.0;

/// Kepler's third law: seconds for one orbit of semi-major axis `a` (m) around a mass (kg).
pub fn kepler_period(a: f64, parent_mass: f64) -> f64 {
    std::f64::consts::TAU * (a * a * a / (G_CONST * parent_mass.max(1e-30))).sqrt()
}

/// The semi-major axis (m) of an orbit that takes `period` seconds around a mass (kg).
pub fn kepler_axis(period: f64, parent_mass: f64) -> f64 {
    (G_CONST * parent_mass * (period / std::f64::consts::TAU).powi(2)).cbrt()
}

/// Sidereal spin period (s) that gives a day of `solar` seconds from noon to noon on a
/// body that goes around its star once every `year` seconds (0 = no star), both prograde.
pub fn sidereal_from_solar(solar: f64, year: f64) -> f64 {
    if year > 0.0 { 1.0 / (1.0 / solar + 1.0 / year) } else { solar }
}

// ------------------------------------------------------------------ geometry helpers

pub fn dir_from_latlon(lat_deg: f64, lon_deg: f64) -> DVec3 {
    let (lat, lon) = (lat_deg.to_radians(), lon_deg.to_radians());
    DVec3::new(lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin())
}

pub fn latlon_from_dir(d: DVec3) -> (f64, f64) {
    let d = d.normalize();
    (d.y.clamp(-1.0, 1.0).asin().to_degrees(), (-d.z).atan2(d.x).to_degrees())
}

/// Unit east and north at a direction from the body centre.
pub fn east_north(dir: DVec3) -> (DVec3, DVec3) {
    let e = DVec3::Y.cross(dir);
    let e = if e.length_squared() < 1e-18 { DVec3::X } else { e.normalize() };
    (e, dir.cross(e))
}

fn rot_y(a: f64) -> DQuat {
    DQuat::from_rotation_y(a)
}

/// A point on a body with a local tangent frame (X east, Y up, Z south).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Site {
    #[allow(dead_code)]
    pub body: usize,
    pub radius: f64,
    pub up: DVec3,
    pub east: DVec3,
    pub south: DVec3,
}

impl Site {
    pub fn new(body: usize, radius: f64, lat: f64, lon: f64) -> Site {
        let up = dir_from_latlon(lat, lon);
        let (east, north) = east_north(up);
        Site { body, radius, up, east, south: -north }
    }

    pub fn latlon(&self) -> (f64, f64) {
        latlon_from_dir(self.up)
    }

    /// Direction from the body centre for local (x, z).
    pub fn dir(&self, x: f64, z: f64) -> DVec3 {
        let d = (x * x + z * z).sqrt();
        if d < 1e-9 {
            return self.up;
        }
        let a = d / self.radius;
        (self.up * a.cos() + (self.east * x + self.south * z) * (a.sin() / d)).normalize()
    }

    /// Local (x, y, z) -> body-fixed position. y is the height above the datum radius.
    pub fn to_body(&self, l: DVec3) -> DVec3 {
        self.dir(l.x, l.z) * (self.radius + l.y)
    }

    /// Body-fixed position -> local (x, y, z).
    pub fn to_local(&self, p: DVec3) -> DVec3 {
        let r = p.length();
        if r < 1e-9 {
            return DVec3::new(0.0, -self.radius, 0.0);
        }
        let dir = p / r;
        let c = dir.dot(self.up);
        let t = dir - self.up * c;
        let s = t.length();
        if s < 1e-12 {
            return DVec3::new(0.0, r - self.radius, 0.0);
        }
        let a = s.atan2(c) * self.radius;
        let t = t / s;
        DVec3::new(a * t.dot(self.east), r - self.radius, a * t.dot(self.south))
    }

    /// Rows that take a point relative to `eye` (body-fixed), in the axes `a` turns the body frame into, to its local x and
    /// z: exact at the eye, and straight lines from there on (a millimetre off 50 m away, 50 km from the site).
    pub fn place_rows(&self, a: DMat3, eye: DVec3) -> [[f32; 4]; 2] {
        let at = self.to_local(eye);
        let back = a.transpose();
        let step = |d: DVec3| (self.to_local(eye + back * d) - self.to_local(eye - back * d)) * 0.5;
        let (x, y, z) = (step(DVec3::X), step(DVec3::Y), step(DVec3::Z));
        [[x.x as f32, y.x as f32, z.x as f32, at.x as f32], [x.z as f32, y.z as f32, z.z as f32, at.z as f32]]
    }

    /// The local axes carried to a body-fixed position: (x axis, up, z axis).
    pub fn axes_at(&self, p: DVec3) -> (DVec3, DVec3, DVec3) {
        let up = p.normalize();
        let l = self.to_local(up * self.radius);
        let q = self.dir(l.x + 1.0, l.z);
        let mut ex = q - up * q.dot(up);
        if ex.length_squared() < 1e-20 {
            ex = east_north(up).0;
        }
        let ex = ex.normalize();
        (ex, up, ex.cross(up))
    }
}

// ------------------------------------------------------------------ runtime

pub struct BodyRt {
    pub def: Body,
    pub parent: Option<usize>,
    pub mass: f64,
    /// sphere of influence radius (infinite for the root)
    pub soi: f64,
    /// orbital period around the parent in seconds, from Kepler's third law (0 = does not orbit)
    pub period: f64,
    pub data: Arc<BodyData>,
}

/// The active star system, compiled for simulation and rendering.
pub struct Cosmos {
    pub universe: Universe,
    pub bodies: Vec<BodyRt>,
    pub home: usize,
}

impl Cosmos {
    /// Compile the active star system. `home_seed` / `home_sea` override the
    /// home body's seed and sea level (they come from the engine settings).
    pub fn build(mut universe: Universe, home_seed: u32, home_sea: f32) -> Result<Cosmos, String> {
        let home_name = universe.home.clone();
        let sys = universe.system_mut().ok_or("universe has no active star system")?;
        if sys.bodies.is_empty() {
            return Err("the active star system has no bodies".into());
        }
        let names: Vec<String> = sys.bodies.iter().map(|b| b.name.clone()).collect();
        let home = names.iter().position(|n| *n == home_name).or_else(|| sys.bodies.iter().position(|b| b.kind != BodyKind::Star)).unwrap_or(0);
        sys.bodies[home].seed = home_seed;
        // one source of truth for the bulk properties: fill in whichever of mass and
        // surface gravity was left to be derived, and refuse a pair that disagrees
        for b in sys.bodies.iter_mut() {
            if !(b.radius.is_finite() && b.radius > 0.0) {
                return Err(format!("body '{}': radius must be a positive number of metres", b.name));
            }
            let from_g = b.surface_gravity * b.radius * b.radius / G_CONST;
            if b.mass > 0.0 && b.surface_gravity > 0.0 && (b.mass - from_g).abs() > 0.01 * b.mass {
                return Err(format!(
                    "body '{}': mass {:.4e} kg and surface_gravity {} m/s^2 contradict each other at radius {} m (that mass gives {:.4} m/s^2). Set one of them to 0 to have it derived.",
                    b.name, b.mass, b.surface_gravity, b.radius, G_CONST * b.mass / (b.radius * b.radius)
                ));
            }
            if b.mass > 0.0 {
                if b.surface_gravity <= 0.0 {
                    b.surface_gravity = G_CONST * b.mass / (b.radius * b.radius);
                }
            } else if b.surface_gravity > 0.0 {
                b.mass = from_g;
            } else {
                return Err(format!("body '{}': give it a mass or a surface_gravity", b.name));
            }
            b.orbit.period = 0.0;
        }
        let mut bodies: Vec<BodyRt> = vec![];
        for (i, def) in sys.bodies.iter().enumerate() {
            if names[..i].contains(&def.name) {
                return Err(format!("two bodies are called '{}'", def.name));
            }
            let parent = if def.parent.is_empty() { None } else { Some(names.iter().position(|n| *n == def.parent).ok_or(format!("body '{}': parent '{}' not found", def.name, def.parent))?) };
            if parent == Some(i) {
                return Err(format!("body '{}' orbits itself", def.name));
            }
            let (mut recipe, biome) = match (&def.terrain, &def.biome) {
                (Some(t), b) => (t.clone(), b.clone().unwrap_or_else(|| if t.sea_level.is_some() { Biome::default() } else { Biome::barren([0.3, 0.29, 0.27], [0.42, 0.4, 0.37]) })),
                (None, b) => {
                    let (t, pb) = if def.kind == BodyKind::Star { (TerrainRecipe::default(), Biome::barren([1.0; 3], [1.0; 3])) } else { procgen::preset(&def.preset, def.radius).ok_or(format!("body '{}': unknown preset '{}' (try one of {:?})", def.name, def.preset, procgen::PRESETS))? };
                    (t, b.clone().unwrap_or(pb))
                }
            };
            if i == home && recipe.sea_level.is_some() {
                recipe.sea_level = Some(home_sea);
            }
            if let (Some(g), true) = (&def.geology, recipe.geology.is_some()) {
                recipe.geology = Some(g.clone());
            }
            let shape = if def.kind == BodyKind::Star { None } else { def.shape.as_ref() };
            let mut data = BodyData::compile_shaped(&def.name, def.radius, def.seed, &recipe, &biome, shape).map_err(|e| format!("body '{}': {e}", def.name))?;
            if let (Some(sel), false) = (&def.biomes, def.kind == BodyKind::Star) {
                data = data.with_biomes(sel, &def.climate.unwrap_or_default(), def.axial_tilt as f32).map_err(|e| format!("body '{}': biomes: {e}", def.name))?;
                if let Some([lat, lon]) = def.spawn {
                    data = data.with_climate_home(lat, lon);
                }
            }
            if let (Some(f), false) = (&def.flora, def.kind == BodyKind::Star) {
                data = data.with_flora(f).map_err(|e| format!("body '{}': {e}", def.name))?;
            }
            data = data.finish_shape();
            bodies.push(BodyRt { def: def.clone(), parent, mass: def.mass_kg(), soi: f64::INFINITY, period: 0.0, data: Arc::new(data) });
        }
        for i in 0..bodies.len() {
            // reject cycles
            let (mut p, mut n) = (bodies[i].parent, 0);
            while let Some(q) = p {
                n += 1;
                if n > bodies.len() {
                    return Err(format!("body '{}' is part of an orbit cycle", bodies[i].def.name));
                }
                p = bodies[q].parent;
            }
            if let Some(pi) = bodies[i].parent {
                let a = bodies[i].def.orbit.semi_major_axis;
                let pm = bodies[pi].mass.max(1.0);
                bodies[i].soi = (a * (bodies[i].mass / pm).powf(0.4)).max(bodies[i].def.radius * 2.5);
                bodies[i].period = if a > 0.0 { kepler_period(a, pm) } else { 0.0 };
            }
        }
        Ok(Cosmos { universe, bodies, home })
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.bodies.iter().position(|b| b.def.name.eq_ignore_ascii_case(name))
    }

    /// Position of every body in the system frame at universe time `t` (seconds).
    pub fn positions(&self, t: f64) -> Vec<DVec3> {
        let mut out = vec![DVec3::ZERO; self.bodies.len()];
        let mut done = vec![false; self.bodies.len()];
        for i in 0..self.bodies.len() {
            self.position_of(i, t, &mut out, &mut done);
        }
        out
    }

    fn position_of(&self, i: usize, t: f64, out: &mut [DVec3], done: &mut [bool]) -> DVec3 {
        if done[i] {
            return out[i];
        }
        let b = &self.bodies[i];
        let mut p = DVec3::ZERO;
        if let Some(pi) = b.parent {
            p = self.position_of(pi, t, out, done) + self.orbit_offset(i, t);
        }
        out[i] = p;
        done[i] = true;
        p
    }

    fn orbit_offset(&self, i: usize, t: f64) -> DVec3 {
        let b = &self.bodies[i];
        let o = &b.def.orbit;
        if o.semi_major_axis <= 0.0 {
            return DVec3::ZERO;
        }
        let e = o.eccentricity.clamp(0.0, 0.95);
        let m = o.mean_anomaly.to_radians() + if b.period > 0.0 { std::f64::consts::TAU * t / b.period } else { 0.0 };
        // Kepler's equation. Circular orbits need no solving; eccentric ones start
        // from a guess that Newton's method converges from for every e below 1.
        let mut ea = m;
        if e > 0.0 {
            let mw = (m + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI;
            ea = m - mw + if e > 0.8 { std::f64::consts::PI.copysign(mw) } else { mw };
            for _ in 0..30 {
                let d = (ea - e * ea.sin() - m) / (1.0 - e * ea.cos());
                ea -= d;
                if d.abs() < 1e-14 {
                    break;
                }
            }
        }
        let (px, py) = (o.semi_major_axis * (ea.cos() - e), o.semi_major_axis * (1.0 - e * e).sqrt() * ea.sin());
        let q = rot_y(o.ascending_node.to_radians()) * DQuat::from_rotation_x(o.inclination.to_radians()) * rot_y(o.arg_periapsis.to_radians());
        q * DVec3::new(px, 0.0, -py)
    }

    /// Rotation taking body-fixed vectors of body `i` to the system frame at time `t`.
    pub fn orientation(&self, i: usize, t: f64) -> DMat3 {
        let d = &self.bodies[i].def;
        let lean = rot_y(d.tilt_azimuth.to_radians()) * DVec3::X;
        let tilt = if d.axial_tilt.abs() > 1e-9 { DQuat::from_axis_angle(DVec3::Y.cross(lean).normalize(), d.axial_tilt.to_radians()) } else { DQuat::IDENTITY };
        let spin = d.spin_phase.to_radians() + if d.rotation_period > 0.0 { std::f64::consts::TAU * t / d.rotation_period } else { 0.0 };
        DMat3::from_quat(tilt * rot_y(spin))
    }

    /// The nearest star to light the scene (index), if any.
    pub fn star(&self) -> Option<usize> {
        self.bodies.iter().position(|b| b.def.kind == BodyKind::Star)
    }

    /// The body whose sphere of influence contains system-frame point `p`.
    pub fn dominant(&self, pos: &[DVec3], p: DVec3) -> usize {
        // start at the root that is closest, then descend into children whose SOI holds p
        let mut cur = (0..self.bodies.len()).filter(|&i| self.bodies[i].parent.is_none()).min_by(|&a, &b| (pos[a] - p).length_squared().total_cmp(&(pos[b] - p).length_squared())).unwrap_or(0);
        loop {
            let next = (0..self.bodies.len()).filter(|&i| self.bodies[i].parent == Some(cur) && (pos[i] - p).length() < self.bodies[i].soi).min_by(|&a, &b| (pos[a] - p).length_squared().total_cmp(&(pos[b] - p).length_squared()));
            match next {
                Some(n) => cur = n,
                None => return cur,
            }
        }
    }

    /// Gravitational acceleration magnitude of body `i` at distance `r` from its centre:
    /// G M / r^2 outside, falling linearly to zero at the centre inside (a uniform sphere).
    pub fn gravity(&self, i: usize, r: f64) -> f64 {
        let b = &self.bodies[i];
        let rad = b.def.radius;
        if r >= rad { G_CONST * b.mass / (r * r) } else { G_CONST * b.mass * r.max(0.0) / (rad * rad * rad) }
    }

    /// Velocity of every body in the system frame at time `t` (m/s).
    pub fn velocities(&self, t: f64) -> Vec<DVec3> {
        let h = 4.0;
        let (a, b) = (self.positions(t - h), self.positions(t + h));
        a.iter().zip(&b).map(|(a, b)| (*b - *a) / (2.0 * h)).collect()
    }

    /// Spin of body `i` as a vector in its own fixed frame (rad/s, along +Y for a prograde body).
    pub fn spin(&self, i: usize) -> DVec3 {
        let p = self.bodies[i].def.rotation_period;
        if p.abs() > 1e-9 { DVec3::Y * (std::f64::consts::TAU / p) } else { DVec3::ZERO }
    }

    /// Gravitational acceleration at system-frame point `p` from every body (m/s^2, system frame).
    pub fn gravity_at(&self, pos: &[DVec3], p: DVec3) -> DVec3 {
        (0..self.bodies.len()).map(|j| self.pull(j, pos[j], p)).sum()
    }

    /// Acceleration towards body `j` (centre at `c`) felt at `p`.
    pub fn pull(&self, j: usize, c: DVec3, p: DVec3) -> DVec3 {
        let d = c - p;
        let r = d.length();
        if r < 1e-6 { DVec3::ZERO } else { d / r * self.gravity(j, r) }
    }

    /// What the other bodies add to the gravity of body `i` at system-frame point `p`,
    /// as felt by something that is tracked relative to body `i` (which falls towards
    /// them too): the tide. Tiny on the ground, and what hands you over smoothly from
    /// one body to the next on the way between them.
    pub fn tide(&self, pos: &[DVec3], i: usize, p: DVec3) -> DVec3 {
        (0..self.bodies.len()).filter(|&j| j != i).map(|j| self.pull(j, pos[j], p) - self.pull(j, pos[j], pos[i])).sum()
    }

    /// Length in seconds of the day from noon to noon on body `i`: its spin against
    /// the stars combined with its trip around the star. `None` if the sun does not
    /// move through its sky in any useful time (no spin, or locked to the star).
    pub fn solar_day(&self, i: usize) -> Option<f64> {
        let sid = self.bodies[i].def.rotation_period;
        if sid.abs() < 1e-9 {
            return None;
        }
        // the ancestor that circles the star carries the body around it
        let (mut k, mut year) = (i, 0.0);
        while let Some(p) = self.bodies[k].parent {
            if self.bodies[p].def.kind == BodyKind::Star || self.bodies[p].parent.is_none() {
                year = self.bodies[k].period;
                break;
            }
            k = p;
        }
        let rate = 1.0 / sid - if year > 0.0 { 1.0 / year } else { 0.0 };
        if rate.abs() < 1e-12 { None } else { Some((1.0 / rate).abs()) }
    }

    /// Seconds for the planet that carries body `i` to go once around the star (0 if it does not).
    pub fn year(&self, i: usize) -> f64 {
        let mut k = i;
        while let Some(p) = self.bodies[k].parent {
            if self.bodies[p].def.kind == BodyKind::Star || self.bodies[p].parent.is_none() {
                return self.bodies[k].period;
            }
            k = p;
        }
        0.0
    }

    /// Fraction of the star's disc hidden at system-frame point `p` by any body except `skip`.
    pub fn star_cover(&self, pos: &[DVec3], p: DVec3, skip: &[usize]) -> (f64, Option<usize>) {
        let Some(st) = self.star() else { return (0.0, None) };
        let to_star = pos[st] - p;
        let ds = to_star.length();
        if ds < 1e-6 {
            return (0.0, None);
        }
        let rs = (self.bodies[st].def.radius / ds).min(1.0).asin();
        let mut best = (0.0, None);
        for j in 0..self.bodies.len() {
            if j == st || skip.contains(&j) {
                continue;
            }
            let to_b = pos[j] - p;
            let db = to_b.length();
            if db < 1e-6 || db > ds {
                continue;
            }
            let rb = (self.bodies[j].def.radius / db).min(1.0).asin();
            let sep = (to_star.dot(to_b) / (ds * db)).clamp(-1.0, 1.0).acos();
            let f = disc_overlap(rs, rb, sep);
            if f > best.0 {
                best = (f, Some(j));
            }
        }
        best
    }

    /// The sky at time `t` from `p`, a point in the fixed frame of body `i`: where the
    /// star and the other bodies are, how big they look, their phase, and eclipses.
    /// Everything follows from the positions; nothing is scripted.
    pub fn sky(&self, t: f64, i: usize, p: DVec3) -> Sky {
        let pos = self.positions(t);
        let rot = self.orientation(i, t);
        let ps = pos[i] + rot * p;
        let to_frame = rot.transpose();
        let star = self.star();
        let mut sky = Sky { sun_dir: DVec3::Y, sun_distance: 0.0, eclipse: 0.0, eclipsed_by: None, bodies: vec![] };
        if let Some(st) = star {
            let d = pos[st] - ps;
            sky.sun_dir = to_frame * d.normalize_or_zero();
            sky.sun_distance = d.length();
            let (f, by) = self.star_cover(&pos, ps, &[i]);
            sky.eclipse = f;
            sky.eclipsed_by = by.map(|j| self.bodies[j].def.name.clone());
        }
        for j in 0..self.bodies.len() {
            if j == i {
                continue;
            }
            let d = pos[j] - ps;
            let dist = d.length().max(1e-6);
            let (phase, in_shadow) = match star {
                Some(st) if st != j => {
                    // angle at the body between the star and the observer
                    let c = (pos[st] - pos[j]).normalize_or_zero().dot((ps - pos[j]).normalize_or_zero());
                    (0.5 * (1.0 + c), self.star_cover(&pos, pos[j], &[j]).0)
                }
                _ => (1.0, 0.0),
            };
            sky.bodies.push(SkyBody {
                name: self.bodies[j].def.name.clone(),
                kind: self.bodies[j].def.kind,
                dir: to_frame * (d / dist),
                distance: dist,
                angular_diameter: 2.0 * (self.bodies[j].def.radius / dist).min(1.0).asin().to_degrees(),
                phase,
                in_shadow,
            });
        }
        sky
    }

    pub fn site(&self, body: usize, lat: f64, lon: f64) -> Site {
        Site::new(body, self.bodies[body].def.radius, lat, lon)
    }

    /// Seconds that 24 hours of `time_of_day` stand for: the home body's day from
    /// noon to noon (86,400 s when the home body does not turn under the sun).
    pub fn clock_day(&self) -> f64 {
        self.solar_day(self.home).filter(|d| *d < 1.0e9).unwrap_or(86_400.0)
    }

    /// Point the home body's axis and spin so that `time_of_day` hours is the
    /// local solar time at the given site, with the sun passing south of the
    /// zenith at noon (the lighting the flat world had).
    pub fn calibrate_home(&mut self, site_lon_deg: f64) {
        let Some(star) = self.star() else { return };
        let h = self.home;
        let t_noon = 0.5 * self.clock_day();
        let pos = self.positions(t_noon);
        let to_star = (pos[star] - pos[h]).normalize_or_zero();
        if to_star.length_squared() < 0.5 {
            return;
        }
        // lean away from the star: southern summer at the spawn site
        let lean = DVec3::new(-to_star.x, 0.0, -to_star.z).normalize_or_zero();
        self.bodies[h].def.tilt_azimuth = (-lean.z).atan2(lean.x).to_degrees();
        self.bodies[h].def.spin_phase = 0.0;
        let s = self.orientation(h, 0.0).transpose() * to_star; // star in the tilted, unspun frame
        let lon_sun = (-s.z).atan2(s.x);
        let period = self.bodies[h].def.rotation_period;
        let turn = if period > 0.0 { std::f64::consts::TAU * t_noon / period } else { 0.0 };
        self.bodies[h].def.spin_phase = (lon_sun - site_lon_deg.to_radians() - turn).to_degrees().rem_euclid(360.0);
        if let Some(sys) = self.universe.system_mut() {
            if let Some(d) = sys.bodies.get_mut(h) {
                d.tilt_azimuth = self.bodies[h].def.tilt_azimuth;
                d.spin_phase = self.bodies[h].def.spin_phase;
            }
        }
    }

    /// A dry, forested, gentle site near the equator of body `i` (deterministic).
    pub fn pick_spawn(&self, i: usize) -> [f64; 2] {
        let b = &self.bodies[i].data;
        if !b.biome.vegetation {
            return [0.0, 0.0];
        }
        // (a home forest is the forest planet's look round its spawn: look for the site that planet would choose)
        let plain;
        let b = if b.climate.as_ref().is_some_and(|c| c.rules.home_forest) {
            plain = procgen::BodyData { climate: None, biome: procgen::Biome::default(), ..(**b).clone() };
            &plain
        } else {
            b
        };
        let mut best = (f32::MIN, [0.0, 0.0]);
        let mut rng = procgen::Rng::new(b.seed as u64 ^ 0x51be);
        for n in 0..3000 {
            // (ground agent) a planet with a biome mix looks for its forest site over a wider belt
            let lat = (rng.next() * 2.0 - 1.0) * if b.climate.is_some() { 50.0 } else { 10.0 };
            let lon = rng.next() * 360.0 - 180.0;
            let site = Site::new(i, b.radius, lat, lon);
            // the site and a ring around it should be forested land
            let mut score = -(lat.abs() as f32) * 0.02;
            for (k, (x, z)) in [(0.0, 0.0), (400.0, 0.0), (-400.0, 0.0), (0.0, 400.0), (0.0, -400.0), (2500.0, 2500.0), (-2500.0, 2500.0), (2500.0, -2500.0), (-2500.0, -2500.0), (9000.0, 0.0), (-9000.0, 0.0), (0.0, 9000.0), (0.0, -9000.0)].iter().enumerate() {
                let dir = site.dir(*x, *z);
                let h = b.height_dir(dir, crate::procgen::Stamps::none());
                let nrm = b.normal_dir(dir, crate::procgen::Stamps::none(), 2.0);
                let up = dir.as_vec3();
                let d = b.forest_density(procgen::WPos::from_d(dir * b.radius), up, h, 1.0 - nrm.dot(up));
                let w = if k == 0 { 3.0 } else if k < 5 { 1.0 } else { 0.5 };
                score += w * (d * 2.0 + nrm.dot(up) - if h < b.sea_level + 3.0 { 6.0 } else { 0.0 } - if h > 600.0 { 2.0 } else { 0.0 });
                if k == 0 && score < best.0 - 12.0 {
                    break;
                }
            }
            if score > best.0 {
                best = (score, [lat, lon]);
            }
            let _ = n;
        }
        best.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_round_trip() {
        let s = Site::new(0, 320_000.0, 3.0, -40.0);
        for l in [DVec3::new(200.0, 55.0, 300.0), DVec3::new(-80_000.0, 1200.0, 45_000.0), DVec3::new(0.0, 0.0, 0.0)] {
            let back = s.to_local(s.to_body(l));
            assert!((back - l).length() < 1e-5, "{l:?} -> {back:?}");
        }
        let (ex, up, ez) = s.axes_at(s.to_body(DVec3::new(0.0, 0.0, 0.0)));
        assert!((ex - s.east).length() < 1e-6 && (up - s.up).length() < 1e-9 && (ez - s.south).length() < 1e-6);
    }

    #[test]
    fn a_place_stays_put_however_the_render_axes_lie() {
        let s = Site::new(0, 320_000.0, 3.0, -40.0);
        let spot = DVec3::new(9_000.0, 40.0, -4_000.0);
        // (seen from two places, each with axes of its own, as after the render origin has stepped)
        for (from, axes_from) in [([9_030.0, 42.0, -4_020.0], [9_500.0, 0.0, -4_000.0]), ([8_960.0, 90.0, -3_990.0], [7_800.0, 0.0, -3_000.0])] {
            let eye = s.to_body(DVec3::from(from));
            let up = s.to_body(DVec3::from(axes_from)).normalize();
            let (east, _) = east_north(up);
            let a = DMat3::from_cols(east, up, east.cross(up)).transpose();
            let rel = (a * (s.to_body(spot) - eye)).as_vec3();
            let row = s.place_rows(a, eye).map(|r| glam::Vec3::new(r[0], r[1], r[2]).dot(rel) + r[3]);
            assert!((row[0] - 9_000.0).abs() < 0.01 && (row[1] + 4_000.0).abs() < 0.01, "{row:?}");
        }
    }

    #[test]
    fn default_universe_compiles_and_noon_is_overhead() {
        let mut c = Cosmos::build(Universe::default(), 1337, 40.0).unwrap();
        let spawn = [0.0, 30.0];
        c.calibrate_home(spawn[1]);
        let site = c.site(c.home, spawn[0], spawn[1]);
        let star = c.star().unwrap();
        let sun_at = |hours: f64| {
            let t = hours * 3600.0;
            let pos = c.positions(t);
            let d = c.orientation(c.home, t).transpose() * (pos[star] - pos[c.home]).normalize();
            (d.dot(site.east), d.dot(site.up), d.dot(site.south))
        };
        let noon = sun_at(12.0);
        assert!(noon.1 > 0.9 && noon.0.abs() < 0.02 && noon.2 > 0.2, "noon sun {noon:?}");
        let morning = sun_at(7.0);
        assert!(morning.0 > 0.5 && morning.1 > 0.0, "morning sun should be in the east: {morning:?}");
        assert!(sun_at(0.0).1 < -0.8);
        // the moon orbits inside the planet's sphere of influence and has its own
        let moon = c.find("Selene").unwrap();
        assert!(c.bodies[moon].soi > c.bodies[moon].def.radius * 2.0);
        let pos = c.positions(0.0);
        assert_eq!(c.dominant(&pos, pos[moon] + DVec3::new(0.0, c.bodies[moon].def.radius + 100.0, 0.0)), moon);
        assert_eq!(c.dominant(&pos, pos[c.home] + DVec3::new(c.bodies[c.home].def.radius + 100.0, 0.0, 0.0)), c.home);
    }

    fn cosmos() -> Cosmos {
        let mut c = Cosmos::build(Universe::default(), 1337, 40.0).unwrap();
        c.calibrate_home(30.0);
        c
    }

    fn close(a: f64, b: f64, rel: f64) -> bool {
        (a - b).abs() <= rel * b.abs().max(1e-300)
    }

    #[test]
    fn bulk_properties_follow_from_any_two() {
        // the Earth
        let (r, m) = (6.371e6, 5.972e24);
        let p = Physical::from_radius_mass(r, m);
        assert!(close(p.surface_gravity, 9.82, 0.002) && close(p.density, 5513.0, 0.002) && close(p.escape_velocity, 11_186.0, 0.002), "{p:?}");
        let s = |radius, mass, density, surface_gravity, escape_velocity| Physical::solve(PhysicalInput { radius, mass, density, surface_gravity, escape_velocity });
        let all = [
            s(Some(r), Some(m), None, None, None),
            s(Some(r), None, Some(p.density), None, None),
            s(Some(r), None, None, Some(p.surface_gravity), None),
            s(Some(r), None, None, None, Some(p.escape_velocity)),
            s(None, Some(m), Some(p.density), None, None),
            s(None, Some(m), None, Some(p.surface_gravity), None),
            s(None, Some(m), None, None, Some(p.escape_velocity)),
            s(None, None, Some(p.density), Some(p.surface_gravity), None),
            s(None, None, Some(p.density), None, Some(p.escape_velocity)),
            s(None, None, None, Some(p.surface_gravity), Some(p.escape_velocity)),
            s(Some(r), Some(m), Some(p.density), Some(p.surface_gravity), Some(p.escape_velocity)),
        ];
        for (k, q) in all.iter().enumerate() {
            let q = q.as_ref().unwrap_or_else(|e| panic!("pair {k}: {e}"));
            assert!(close(q.radius, r, 1e-9) && close(q.mass, m, 1e-9), "pair {k}: {q:?}");
        }
        let e = s(Some(r), Some(m), None, Some(20.0), None).unwrap_err();
        assert!(e.contains("contradict") && e.contains("surface_gravity"), "{e}");
        assert!(s(Some(r), None, None, None, None).unwrap_err().contains("any two"));
        assert!(s(Some(-1.0), Some(m), None, None, None).unwrap_err().contains("positive"));
        // every body of the default system is consistent with itself
        let c = cosmos();
        for b in &c.bodies {
            let p = b.def.physical();
            assert!(close(p.mass, b.mass, 1e-12) && close(p.surface_gravity, b.def.surface_gravity, 1e-9), "{}", b.def.name);
            assert!(close(c.gravity(c.find(&b.def.name).unwrap(), b.def.radius), p.surface_gravity, 1e-12));
            assert!(close(p.escape_velocity, (2.0 * p.surface_gravity * p.radius).sqrt(), 1e-12));
        }
        let terra = &c.bodies[c.home];
        assert!(close(terra.def.surface_gravity, 9.81, 1e-12) && close(terra.mass, 9.81 * 320_000.0f64.powi(2) / G_CONST, 1e-12));
        // gravity falls off with the square of the distance, and to zero at the centre
        assert!(close(c.gravity(c.home, 640_000.0), 9.81 / 4.0, 1e-12));
        assert!(close(c.gravity(c.home, 160_000.0), 9.81 / 2.0, 1e-12));
        // a contradiction in a scene is refused with the numbers
        let mut u = Universe::default();
        u.system_mut().unwrap().bodies[1].mass = 5.0e24;
        let e = Cosmos::build(u, 1, 40.0).err().unwrap();
        assert!(e.contains("Terra") && e.contains("contradict"), "{e}");
    }

    #[test]
    fn orbits_obey_kepler() {
        let c = cosmos();
        let (terra, moon, star) = (c.home, c.find("Selene").unwrap(), c.star().unwrap());
        // the period comes from the parent's mass and the size of the orbit, nothing else
        for i in [terra, moon, c.find("Rust").unwrap()] {
            let b = &c.bodies[i];
            let pm = c.bodies[b.parent.unwrap()].mass;
            assert!(close(b.period, std::f64::consts::TAU * (b.def.orbit.semi_major_axis.powi(3) / (G_CONST * pm)).sqrt(), 1e-12));
            // after one period it is back where it started, and half a period earlier it was opposite
            let rel = |t: f64| {
                let p = c.positions(t);
                p[i] - p[b.parent.unwrap()]
            };
            let a = b.def.orbit.semi_major_axis;
            assert!((rel(1000.0 + b.period) - rel(1000.0)).length() < a * 1e-9, "{}", b.def.name);
            assert!((rel(1000.0 + b.period * 0.5) + rel(1000.0)).length() < a * 1e-9, "{}", b.def.name);
            // circular speed
            let v = c.velocities(1000.0);
            assert!(close((v[i] - v[b.parent.unwrap()]).length(), (G_CONST * pm / a).sqrt(), 1e-6), "{}", b.def.name);
        }
        // a typed period is ignored: the orbit is not on a timer
        let mut u = Universe::default();
        u.system_mut().unwrap().bodies[2].orbit.period = 5.0;
        let c2 = Cosmos::build(u, 1337, 40.0).unwrap();
        assert_eq!(c2.bodies[2].period, c.bodies[moon].period);
        assert!(close(kepler_axis(c.bodies[moon].period, c.bodies[terra].mass), c.bodies[moon].def.orbit.semi_major_axis, 1e-12));
        let _ = star;
    }

    #[test]
    fn eccentric_orbit_conserves_energy_and_angular_momentum() {
        let mut u = Universe::default();
        {
            let b = &mut u.system_mut().unwrap().bodies;
            b.push(Body { name: "Comet".into(), parent: "Helion".into(), radius: 5000.0, surface_gravity: 0.01, preset: "moon".into(), atmosphere: 0.0, spawn: Some([0.0, 0.0]),
                          orbit: Orbit { semi_major_axis: 2.0e10, eccentricity: 0.7, inclination: 30.0, ascending_node: 50.0, arg_periapsis: 110.0, mean_anomaly: 10.0, ..Default::default() }, ..Default::default() });
        }
        let c = Cosmos::build(u, 1337, 40.0).unwrap();
        let (i, st) = (c.find("Comet").unwrap(), c.star().unwrap());
        let mu = G_CONST * c.bodies[st].mass;
        let a = 2.0e10;
        let (e0, h0) = (-mu / (2.0 * a), (mu * a * (1.0 - 0.49)).sqrt());
        let period = c.bodies[i].period;
        let (mut rmin, mut rmax) = (f64::MAX, 0.0f64);
        // 200 orbits, sampled at 37 uneven points each
        for k in 0..200 * 37 {
            let t = period * (k as f64 / 37.0 + 0.013 * (k % 7) as f64);
            let (p, v) = (c.positions(t), c.velocities(t));
            let (r, v) = (p[i] - p[st], v[i] - v[st]);
            let energy = 0.5 * v.length_squared() - mu / r.length();
            assert!(close(energy, e0, 1e-6), "orbit {}: energy {energy} vs {e0}", k / 37);
            assert!(close(r.cross(v).length(), h0, 1e-6), "orbit {}: angular momentum", k / 37);
            rmin = rmin.min(r.length());
            rmax = rmax.max(r.length());
        }
        assert!(rmin >= a * 0.3 * (1.0 - 1e-9) && rmin < a * 0.31 && rmax <= a * 1.7 * (1.0 + 1e-9) && rmax > a * 1.69, "{rmin} {rmax}");
    }

    #[test]
    fn a_day_is_one_turn_of_the_planet() {
        let c = cosmos();
        let h = c.home;
        let site = c.site(h, 0.0, 30.0);
        let star = c.star().unwrap();
        let sun = |t: f64| {
            let pos = c.positions(t);
            let d = c.orientation(h, t).transpose() * (pos[star] - pos[h]).normalize();
            DVec3::new(d.dot(site.east), d.dot(site.up), d.dot(site.south))
        };
        // against the stars the planet turns once per rotation period
        let sid = c.bodies[h].def.rotation_period;
        let (o0, o1) = (c.orientation(h, 5000.0), c.orientation(h, 5000.0 + sid));
        assert!((o0.x_axis - o1.x_axis).length() < 1e-9 && (o0.z_axis - o1.z_axis).length() < 1e-9);
        assert!((c.orientation(h, 5000.0 + sid * 0.5).x_axis + o0.x_axis).length() < 1e-9, "half a period later it faces the other way");
        // from noon to noon takes a solar day: 24 h on Terra, slightly longer than the spin
        let day = c.solar_day(h).unwrap();
        assert!(close(day, 86_400.0, 1e-9) && sid < day && close(1.0 / sid - 1.0 / c.bodies[h].period, 1.0 / day, 1e-12), "{day} {sid}");
        assert_eq!(c.clock_day(), day);
        // the sun crosses the meridian at 12:00 every day of the year (give or take the
        // equation of time, which the tilt makes a few minutes), rises in the east at 6 and sets in the west at 18
        let year_days = (c.bodies[h].period / day) as usize;
        for d in (0..year_days * 2).step_by(3) {
            let t0 = d as f64 * day;
            let noon = sun(t0 + 0.5 * day);
            assert!(noon.y > 0.85 && noon.x.abs() < 0.06, "day {d}: noon sun {noon:?}");
            let (am, pm, night) = (sun(t0 + 0.25 * day), sun(t0 + 0.75 * day), sun(t0));
            assert!(am.x > 0.9 && am.y.abs() < 0.08, "day {d}: 6:00 sun {am:?}");
            assert!(pm.x < -0.9 && pm.y.abs() < 0.08, "day {d}: 18:00 sun {pm:?}");
            assert!(night.y < -0.85, "day {d}: midnight sun {night:?}");
        }
        // seasons: the tilt carries the noon sun from one side of the zenith to the other in half a year
        let tilt = c.bodies[h].def.axial_tilt.to_radians();
        let lat = |t: f64| {
            let s = sun(t);
            s.z.atan2(s.y) // angle south of the zenith
        };
        let (summer, winter) = (lat(0.5 * day), lat(0.5 * day + (year_days / 2) as f64 * day));
        assert!((summer - tilt).abs() < 0.03 && (winter + tilt).abs() < 0.03, "noon sun {summer} then {winter}, tilt {tilt}");
        // and it moves smoothly: no jump anywhere in three days
        let mut prev = sun(0.0);
        for k in 1..(3 * 1440) {
            let s = sun(k as f64 * 60.0);
            let step = prev.dot(s).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(step < 0.26 && step > 0.2, "minute {k}: the sun moved {step} degrees");
            prev = s;
        }
        // a body that does not spin has no day; one that is slowed down has a longer one
        assert!(c.solar_day(c.find("Selene").unwrap()).is_none());
        assert!(close(sidereal_from_solar(1200.0, 0.0), 1200.0, 1e-12));
    }

    /// Terra with a moon in the plane of its orbit, so the three bodies line up twice a month.
    fn eclipse_system() -> Cosmos {
        let mut u = Universe::default();
        {
            let b = &mut u.system_mut().unwrap().bodies;
            b[2].orbit.inclination = 0.0;
            b[1].axial_tilt = 0.0;
        }
        let mut c = Cosmos::build(u, 1337, 40.0).unwrap();
        c.calibrate_home(0.0);
        c
    }

    #[test]
    fn moon_phases_and_eclipses_come_from_the_geometry() {
        let c = eclipse_system();
        let (h, moon, star) = (c.home, c.find("Selene").unwrap(), c.star().unwrap());
        let centre = DVec3::ZERO;
        // one synodic month: the phase runs from new to full and back, smoothly
        let month = 1.0 / (1.0 / c.bodies[moon].period - 1.0 / c.bodies[h].period);
        let phase = |t: f64| c.sky(t, h, centre).bodies.iter().find(|b| b.name == "Selene").unwrap().phase;
        let n = 2000;
        let ph: Vec<f64> = (0..=n).map(|k| phase(month * k as f64 / n as f64)).collect();
        let (lo, hi) = (ph.iter().cloned().fold(1.0, f64::min), ph.iter().cloned().fold(0.0, f64::max));
        assert!(lo < 0.001 && hi > 0.999, "phase range {lo}..{hi}");
        assert!(ph.windows(2).all(|w| (w[1] - w[0]).abs() < 0.004), "phase is continuous");
        assert!((ph[0] - ph[n]).abs() < 1e-3, "and repeats after a synodic month");
        let t_new = month * ph.iter().position(|p| *p == lo).unwrap() as f64 / n as f64;
        let t_full = month * ph.iter().position(|p| *p == hi).unwrap() as f64 / n as f64;
        assert!(close((t_full - t_new).abs(), month * 0.5, 0.01));
        // at new moon the moon stands in front of the sun for whoever is under it: a solar eclipse
        let pos = c.positions(t_new);
        let under = c.orientation(h, t_new).transpose() * (pos[moon] - pos[h]).normalize() * c.bodies[h].def.radius;
        let sky = c.sky(t_new, h, under);
        assert!(sky.eclipse > 0.9 && sky.eclipsed_by.as_deref() == Some("Selene"), "{sky:?}");
        assert!(sky.sun_dir.dot(under.normalize()) > 0.99);
        // the shadow is small: a quarter of the way around the planet the moon is seen beside the sun,
        // and a quarter month later nothing is covered anywhere
        assert_eq!(c.sky(t_new, h, under.any_orthonormal_vector() * c.bodies[h].def.radius).eclipse, 0.0);
        assert_eq!(c.sky(t_new + month * 0.25, h, under).eclipse, 0.0);
        // at full moon the moon is in the planet's shadow: a lunar eclipse
        let m = c.sky(t_full, h, centre).bodies.into_iter().find(|b| b.name == "Selene").unwrap();
        assert!(m.in_shadow > 0.99 && m.phase > 0.999, "{m:?}");
        assert!(c.sky(t_full + month * 0.25, h, centre).bodies.iter().all(|b| b.in_shadow == 0.0));
        // with the real, inclined orbit most months pass without either
        let d = cosmos();
        let sm = d.find("Selene").unwrap();
        let month = 1.0 / (1.0 / d.bodies[sm].period - 1.0 / d.bodies[d.home].period);
        let dark = (0..4000).filter(|k| d.sky(month * 3.0 * *k as f64 / 4000.0, d.home, centre).bodies.iter().any(|b| b.in_shadow > 0.0)).count();
        assert!(dark < 400, "lunar eclipses should be rare, got {dark}/4000 samples");
        // sizes in the sky follow from radius and distance
        let s = d.sky(0.0, d.home, centre);
        let sun_deg = 2.0 * (d.bodies[star].def.radius / s.sun_distance).asin().to_degrees();
        assert!(sun_deg > 0.4 && sun_deg < 0.7, "the sun is {sun_deg} degrees across");
        assert!((disc_overlap(0.01, 0.01, 0.0) - 1.0).abs() < 1e-12 && disc_overlap(0.01, 0.005, 0.0) == 0.25 && disc_overlap(0.01, 0.01, 0.02) == 0.0);
        assert!((disc_overlap(0.01, 0.01, 0.01) - 0.391).abs() < 0.001);
    }

    #[test]
    fn gravity_hands_over_smoothly_between_bodies() {
        let c = cosmos();
        let (h, moon) = (c.home, c.find("Selene").unwrap());
        let pos = c.positions(0.0);
        let line = (pos[moon] - pos[h]).normalize();
        let dist = (pos[moon] - pos[h]).length();
        // on the ground the other bodies add almost nothing
        let surface = pos[h] + line * c.bodies[h].def.radius;
        let tide = c.tide(&pos, h, surface).length();
        assert!(tide > 0.0 && tide < 1e-3 * 9.81, "tide on the ground {tide}");
        // walking the line from the planet to the moon, the acceleration relative to the planet
        // never jumps, also not where the sphere of influence ends, and it turns towards the moon on the way
        let rel = |s: f64| {
            let p = pos[h] + line * s;
            (c.pull(h, pos[h], p) + c.tide(&pos, h, p)).dot(line)
        };
        let (r0, r1) = (c.bodies[h].def.radius, dist - c.bodies[moon].def.radius);
        let n = 20_000;
        let mut prev = rel(r0);
        assert!(close(-prev, 9.81, 1e-3));
        let mut flipped = None;
        for k in 1..=n {
            let s = r0 + (r1 - r0) * k as f64 / n as f64;
            let a = rel(s);
            assert!((a - prev).abs() < 0.02 * prev.abs().max(0.05), "jump at {s}: {prev} -> {a}");
            if prev < 0.0 && a >= 0.0 {
                flipped = Some(s);
            }
            prev = a;
        }
        let flip = flipped.expect("somewhere the moon wins");
        assert!(flip > dist * 0.8 && flip < dist - c.bodies[moon].soi * 0.3, "balance point {flip} of {dist}");
        assert!(close(prev, c.bodies[moon].def.surface_gravity, 0.04), "at the moon's surface its own gravity rules: {prev}");
        // seen from the moon instead, the same physical pull: the two descriptions differ only by
        // how fast each body itself falls
        let p = pos[h] + line * (dist - c.bodies[moon].soi);
        let from_planet = c.pull(h, pos[h], p) + c.tide(&pos, h, p);
        let from_moon = c.pull(moon, pos[moon], p) + c.tide(&pos, moon, p);
        let frames = (c.gravity_at(&pos, pos[moon]) - c.pull(moon, pos[moon], pos[moon])) - (c.gravity_at(&pos, pos[h]) - c.pull(h, pos[h], pos[h]));
        assert!((from_planet - from_moon - frames).length() < 1e-9);
    }

    #[test]
    fn universe_json_round_trip() {
        let u = Universe::default();
        let s = serde_json::to_string(&u).unwrap();
        let back: Universe = serde_json::from_str(&s).unwrap();
        assert_eq!(back.galaxies[0].systems[0].bodies.len(), 4);
        // a minimal hand-written body is enough
        let b: Body = serde_json::from_str(r#"{"name":"X","parent":"Helion","radius":50000,"preset":"ice","orbit":{"semi_major_axis":3e10}}"#).unwrap();
        assert_eq!(b.kind, BodyKind::Planet);
    }
}
