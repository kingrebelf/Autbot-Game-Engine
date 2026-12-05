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
    /// seconds; 0 = derive from the parent's mass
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
    /// m/s^2 at the datum radius, used when mass is 0
    pub surface_gravity: f64,
    /// seconds per turn (0 = does not spin)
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
            atmosphere: 1.0,
            spawn: None,
        }
    }
}

impl Body {
    pub fn mass_kg(&self) -> f64 {
        if self.mass > 0.0 { self.mass } else { self.surface_gravity * self.radius * self.radius / G_CONST }
    }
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
        let planet = Body {
            name: "Terra".into(),
            kind: BodyKind::Planet,
            parent: "Helion".into(),
            radius,
            surface_gravity: 9.81,
            rotation_period: 86_400.0,
            axial_tilt: 20.8,
            orbit: Orbit { semi_major_axis: 1.5e10, mean_anomaly: 40.0, ..Default::default() },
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

    #[allow(dead_code)]
    pub fn system(&self) -> Option<&StarSystem> {
        self.galaxies.get(self.active[0])?.systems.get(self.active[1])
    }
    pub fn system_mut(&mut self) -> Option<&mut StarSystem> {
        self.galaxies.get_mut(self.active[0])?.systems.get_mut(self.active[1])
    }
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
#[derive(Clone, Copy, Debug)]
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
            let data = BodyData::compile(&def.name, def.radius, def.seed, &recipe, &biome).map_err(|e| format!("body '{}': {e}", def.name))?;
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
                bodies[i].period = if bodies[i].def.orbit.period > 0.0 { bodies[i].def.orbit.period } else if a > 0.0 { std::f64::consts::TAU * (a * a * a / (G_CONST * pm)).sqrt() } else { 0.0 };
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
        let mut ea = m;
        for _ in 0..8 {
            ea -= (ea - e * ea.sin() - m) / (1.0 - e * ea.cos());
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
        let mut cur = (0..self.bodies.len()).filter(|&i| self.bodies[i].parent.is_none()).min_by(|&a, &b| (pos[a] - p).length_squared().partial_cmp(&(pos[b] - p).length_squared()).unwrap()).unwrap_or(0);
        loop {
            let next = (0..self.bodies.len()).filter(|&i| self.bodies[i].parent == Some(cur) && (pos[i] - p).length() < self.bodies[i].soi).min_by(|&a, &b| (pos[a] - p).length_squared().partial_cmp(&(pos[b] - p).length_squared()).unwrap());
            match next {
                Some(n) => cur = n,
                None => return cur,
            }
        }
    }

    /// Gravitational acceleration magnitude of body `i` at distance `r` from its centre.
    pub fn gravity(&self, i: usize, r: f64) -> f64 {
        let b = &self.bodies[i];
        G_CONST * b.mass / r.max(b.def.radius * 0.5).powi(2)
    }

    pub fn site(&self, body: usize, lat: f64, lon: f64) -> Site {
        Site::new(body, self.bodies[body].def.radius, lat, lon)
    }

    /// Point the home body's axis and spin so that `time_of_day` hours is the
    /// local solar time at the given site, with the sun passing south of the
    /// zenith at noon (the lighting the flat world had).
    pub fn calibrate_home(&mut self, site_lon_deg: f64) {
        let Some(star) = self.star() else { return };
        let h = self.home;
        let t_noon = 12.0 * 3600.0;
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
        let mut best = (f32::MIN, [0.0, 0.0]);
        let mut rng = procgen::Rng::new(b.seed as u64 ^ 0x51be);
        for n in 0..3000 {
            let lat = (rng.next() * 2.0 - 1.0) * 10.0;
            let lon = rng.next() * 360.0 - 180.0;
            let site = Site::new(i, b.radius, lat, lon);
            // the site and a ring around it should be forested land
            let mut score = -(lat.abs() as f32) * 0.02;
            for (k, (x, z)) in [(0.0, 0.0), (400.0, 0.0), (-400.0, 0.0), (0.0, 400.0), (0.0, -400.0), (2500.0, 2500.0), (-2500.0, 2500.0), (2500.0, -2500.0), (-2500.0, -2500.0), (9000.0, 0.0), (-9000.0, 0.0), (0.0, 9000.0), (0.0, -9000.0)].iter().enumerate() {
                let dir = site.dir(*x, *z);
                let h = b.height_dir(dir, &[]);
                let nrm = b.normal_dir(dir, &[], 2.0);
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
