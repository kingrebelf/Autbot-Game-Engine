//! Matter: materials, mass and weight of entities, and a small rigid-body step
//! (gravity from the body's mass, ground contact with bounce and friction, drag
//! from the air and the water, buoyancy from density).
//!
//! Everything here is plain numbers with no engine types, so it is tested
//! without a GPU. The engine calls `step` once per frame for every entity that
//! has `dynamic: true`; static entities cost nothing.
//!
//! A dynamic entity is simulated in the local site frame of its body (x east,
//! y up = height above the datum radius, z south) as a point mass with an
//! upright bounding shape: it falls, lands, bounces, slides or rolls, floats or
//! sinks. It does not tumble and it does not collide with other entities yet.

use crate::scene::Entity;
use glam::DVec3;

/// kg/m^3
pub const WATER_DENSITY: f64 = 1000.0;
/// Air at the datum radius of a body with `atmosphere` = 1, kg/m^3.
pub const AIR_DENSITY: f64 = 1.225;
/// Height over which the air thins by a factor e, metres.
pub const SCALE_HEIGHT: f64 = 8000.0;
/// Above this height there is no air at all (where the sky turns to space).
pub const ATMOSPHERE_TOP: f64 = 60_000.0;

pub struct Material {
    pub name: &'static str,
    /// kg/m^3
    pub density: f64,
    /// how much of the impact speed comes back in a bounce, 0 to 1
    pub restitution: f64,
    /// sliding friction coefficient
    pub friction: f64,
}

const fn mat(name: &'static str, density: f64, restitution: f64, friction: f64) -> Material {
    Material { name, density, restitution, friction }
}

/// Densities are textbook values at room temperature.
pub const MATERIALS: &[Material] = &[
    mat("helium", 0.166, 0.3, 0.3),
    mat("air", 1.225, 0.3, 0.3),
    mat("foam", 40.0, 0.4, 0.7),
    mat("cork", 240.0, 0.5, 0.6),
    mat("snow", 300.0, 0.05, 0.3),
    mat("wood", 650.0, 0.4, 0.5),
    mat("ice", 917.0, 0.2, 0.05),
    mat("plastic", 950.0, 0.5, 0.4),
    mat("flesh", 985.0, 0.1, 0.6),
    mat("water", 1000.0, 0.0, 0.1),
    mat("rubber", 1100.0, 0.8, 0.9),
    mat("sand", 1600.0, 0.05, 0.7),
    mat("brick", 1900.0, 0.2, 0.7),
    mat("concrete", 2400.0, 0.2, 0.7),
    mat("glass", 2500.0, 0.6, 0.4),
    mat("stone", 2650.0, 0.3, 0.7),
    mat("aluminium", 2700.0, 0.4, 0.5),
    mat("iron", 7870.0, 0.3, 0.6),
    mat("steel", 7850.0, 0.5, 0.6),
    mat("lead", 11_340.0, 0.1, 0.6),
    mat("gold", 19_300.0, 0.2, 0.5),
];

pub fn material(name: &str) -> Option<&'static Material> {
    let n = name.trim().to_lowercase();
    let n = match n.as_str() {
        "rock" | "granite" => "stone",
        "aluminum" => "aluminium",
        "timber" | "oak" | "pine" => "wood",
        other => other,
    };
    MATERIALS.iter().find(|m| m.name == n)
}

/// Check a material name from outside; the error lists what exists.
pub fn check_material(name: &str) -> Result<(), String> {
    if name.is_empty() || material(name).is_some() {
        return Ok(());
    }
    let names: Vec<&str> = MATERIALS.iter().map(|m| m.name).collect();
    let hint = crate::settings::suggest(name, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
    Err(format!("unknown material '{name}'{hint}. Materials: {}. Or pass density (kg/m^3) or mass (kg) instead.", names.join(", ")))
}

/// Density of the air at height `alt` above the datum, for a body whose air at the datum is `surface` kg/m^3.
pub fn air_density(surface: f64, alt: f64) -> f64 {
    if surface <= 0.0 || alt >= ATMOSPHERE_TOP {
        return 0.0;
    }
    // fade out over the last 10 km so there is no step at the top
    let fade = ((ATMOSPHERE_TOP - alt) / 10_000.0).clamp(0.0, 1.0);
    surface * (-alt.max(-2000.0) / SCALE_HEIGHT).exp() * fade
}

/// Speed at which drag balances weight: sqrt(2 m g / (rho Cd A)).
pub fn terminal_velocity(mass: f64, g: f64, fluid_density: f64, cd: f64, area: f64) -> f64 {
    (2.0 * mass * g / (fluid_density * cd * area).max(1e-12)).sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Box,
    Sphere,
    Cylinder,
    Cone,
    Plane,
    /// trees and imported models: treated as a box half filled with material
    Other,
}

pub fn shape_of(mesh: &str) -> Shape {
    match mesh {
        "cube" => Shape::Box,
        "sphere" => Shape::Sphere,
        "cylinder" | "capsule" => Shape::Cylinder,
        "cone" => Shape::Cone,
        "plane" => Shape::Plane,
        _ => Shape::Other,
    }
}

impl Shape {
    /// Volume in m^3 of the shape scaled to `s` (primitives are 1 m across at scale 1).
    pub fn volume(self, s: [f64; 3]) -> f64 {
        use std::f64::consts::PI;
        let b = (s[0] * s[1] * s[2]).abs();
        match self {
            Shape::Box => b,
            Shape::Sphere => b * PI / 6.0,
            Shape::Cylinder => b * PI / 4.0,
            Shape::Cone => b * PI / 12.0,
            // a sheet 1 cm thick
            Shape::Plane => (s[0] * s[2]).abs() * 0.01,
            Shape::Other => b * 0.5,
        }
    }

    /// Drag coefficient of the bluff shape.
    pub fn drag_coefficient(self) -> f64 {
        match self {
            Shape::Sphere => 0.47,
            Shape::Cylinder => 0.82,
            Shape::Cone => 0.5,
            Shape::Plane => 1.2,
            Shape::Box | Shape::Other => 1.05,
        }
    }

    /// Area in m^2 that the shape shows to a flow along each axis.
    pub fn areas(self, s: [f64; 3]) -> [f64; 3] {
        use std::f64::consts::FRAC_PI_4;
        let (yz, xz, xy) = ((s[1] * s[2]).abs(), (s[0] * s[2]).abs(), (s[0] * s[1]).abs());
        match self {
            Shape::Sphere => [yz * FRAC_PI_4, xz * FRAC_PI_4, xy * FRAC_PI_4],
            Shape::Cylinder => [yz, xz * FRAC_PI_4, xy],
            Shape::Cone => [yz * 0.5, xz * FRAC_PI_4, xy * 0.5],
            Shape::Plane => [0.01 * s[2].abs(), xz, 0.01 * s[0].abs()],
            Shape::Box | Shape::Other => [yz, xz, xy],
        }
    }

    /// Fraction of the volume below the water line when a fraction `x` of the height is.
    pub fn submerged(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Shape::Sphere => x * x * (3.0 - 2.0 * x),
            Shape::Cone => 1.0 - (1.0 - x).powi(3),
            _ => x,
        }
    }
}

/// Volume, mass and density of an entity, consistent with each other.
#[derive(Clone, Debug, PartialEq)]
pub struct MassProps {
    /// m^3
    pub volume: f64,
    /// kg
    pub mass: f64,
    /// kg/m^3
    pub density: f64,
    pub material: &'static str,
}

/// Work out what an entity weighs. In order: a given `mass` and `density` together
/// fix the volume of material (a hollow or partly filled shape); a `mass` alone is
/// spread over the shape's volume; a `density` alone, or else the material's, fills it.
/// Without any of them, trees are wood and everything else is stone.
pub fn mass_props(e: &Entity) -> MassProps {
    let shape = shape_of(&e.mesh);
    let s = [e.scale[0] as f64, e.scale[1] as f64, e.scale[2] as f64];
    // (a model with a collision shape has that shape's volume, not half of a box's)
    let shape_volume = crate::solids::mesh_volume(&e.mesh, s).unwrap_or_else(|| shape.volume(s)).max(1e-9);
    let m = material(&e.material).unwrap_or_else(|| material(if e.mesh.starts_with("tree:") { "wood" } else { "stone" }).unwrap());
    let (mass, density) = (e.mass as f64, e.density as f64);
    let (volume, mass, density) = match (mass > 0.0, density > 0.0) {
        (true, true) => (mass / density, mass, density),
        (true, false) => (shape_volume, mass, mass / shape_volume),
        (false, true) => (shape_volume, density * shape_volume, density),
        (false, false) => (shape_volume, m.density * shape_volume, m.density),
    };
    MassProps { volume, mass, density, material: m.name }
}

/// What a rigid body needs to know about where it is.
///
/// `World` and `Rigid::step` are the reference model of a point body (no rotation, no contacts between
/// bodies) that the tests check the physics against; the engine simulates entities with rigid.rs.
#[allow(dead_code)]
pub struct World<'a> {
    /// ground height above the datum at local (x, z)
    pub ground: &'a dyn Fn(f64, f64) -> f64,
    /// unit ground normal at local (x, z), in the local frame (y up)
    pub normal: &'a dyn Fn(f64, f64) -> DVec3,
    /// height of the water surface above the datum, if the body has water
    pub sea_level: Option<f64>,
    /// G times the mass of the body (times the gravity setting)
    pub gm: f64,
    /// datum radius of the body
    pub radius: f64,
    /// air density at the datum, kg/m^3 (0 = no air)
    pub air: f64,
    /// whether fluids slow things down
    pub drag: bool,
}

#[allow(dead_code)]
impl World<'_> {
    /// Acceleration of gravity at height `y` above the datum.
    pub fn g(&self, y: f64) -> f64 {
        self.gm / (self.radius + y).max(self.radius * 0.5).powi(2)
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct Rigid {
    /// centre, local frame
    pub pos: DVec3,
    pub vel: DVec3,
    pub shape: Shape,
    /// full size along x, y, z
    pub size: [f64; 3],
    pub mass: f64,
    /// volume that displaces fluid
    pub volume: f64,
    pub restitution: f64,
    pub friction: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Contact {
    pub on_ground: bool,
    /// fraction of the volume under water
    pub submerged: f64,
}

#[allow(dead_code)]
impl Rigid {
    pub fn from_entity(e: &Entity) -> Rigid {
        let p = mass_props(e);
        let m = material(p.material).unwrap();
        let shape = shape_of(&e.mesh);
        let size = [(e.scale[0] as f64).abs().max(1e-3), (e.scale[1] as f64).abs().max(1e-3), (e.scale[2] as f64).abs().max(1e-3)];
        // a shape holding less material than it could (mass and density both given) still displaces its whole volume
        let volume = shape.volume(size).max(p.volume);
        Rigid {
            pos: DVec3::new(e.position[0] as f64, e.position[1] as f64, e.position[2] as f64),
            vel: DVec3::new(e.velocity[0] as f64, e.velocity[1] as f64, e.velocity[2] as f64),
            shape,
            size,
            mass: p.mass.max(1e-9),
            volume,
            restitution: e.restitution.map(|r| r as f64).unwrap_or(m.restitution).clamp(0.0, 1.0),
            friction: e.friction.map(|r| r as f64).unwrap_or(m.friction).clamp(0.0, 10.0),
        }
    }

    fn half_height(&self) -> f64 {
        if self.shape == Shape::Plane { 0.005 } else { self.size[1] * 0.5 }
    }

    /// Fraction of the volume under water at the current position.
    pub fn submerged(&self, w: &World) -> f64 {
        let Some(sea) = w.sea_level else { return 0.0 };
        let hh = self.half_height();
        let bottom = self.pos.y - hh;
        if bottom >= sea || (w.ground)(self.pos.x, self.pos.z) >= sea {
            return 0.0;
        }
        self.shape.submerged((sea - bottom) / (2.0 * hh))
    }

    /// Advance by `dt` seconds (split into steps of at most 1/120 s).
    pub fn step(&mut self, w: &World, dt: f64) -> Contact {
        let n = (dt * 120.0).ceil().clamp(1.0, 64.0) as usize;
        let h = dt / n as f64;
        let mut c = Contact::default();
        for _ in 0..n {
            let s = self.substep(w, h);
            c = Contact { on_ground: c.on_ground || s.on_ground, submerged: s.submerged };
        }
        c
    }

    fn substep(&mut self, w: &World, dt: f64) -> Contact {
        let hh = self.half_height();
        let g = w.g(self.pos.y);
        let sub = self.submerged(w);
        let air = air_density(w.air, self.pos.y);
        // the fluid it displaces pushes up with that fluid's weight (Archimedes)
        let fluid = WATER_DENSITY * sub + air * (1.0 - sub);
        let mut v = self.vel;
        v.y += (fluid * self.volume / self.mass - 1.0) * g * dt;
        if w.drag && fluid > 0.0 {
            let speed = v.length();
            if speed > 1e-9 {
                let a = self.shape.areas(self.size);
                let d = v / speed;
                let area = ((a[0] * d.x).powi(2) + (a[1] * d.y).powi(2) + (a[2] * d.z).powi(2)).sqrt();
                // 1/2 rho Cd A v^2, integrated implicitly so it can never reverse the motion
                let k = 0.5 * fluid * self.shape.drag_coefficient() * area / self.mass;
                v /= 1.0 + k * speed * dt;
            }
            // waves carry energy away from something bobbing at the surface
            if sub > 0.0 && sub < 1.0 {
                v *= (-1.5 * dt).exp();
            }
        }
        let mut p = self.pos + v * dt;
        let mut on_ground = false;
        let gh = (w.ground)(p.x, p.z);
        if p.y - hh <= gh {
            p.y = gh + hh;
            on_ground = true;
            let n = (w.normal)(p.x, p.z);
            let vn = v.dot(n);
            if vn < 0.0 {
                // slow touches do not bounce, so things come to rest
                let e = if -vn > 0.6 { self.restitution } else { 0.0 };
                v -= n * vn * (1.0 + e);
                let vt = v - n * v.dot(n);
                let speed = vt.length();
                if speed > 1e-9 {
                    // a ball rolls: only a little resistance instead of sliding friction
                    let mu = if self.shape == Shape::Sphere { self.friction.min(0.03) } else { self.friction };
                    let weight = (1.0 - (fluid * self.volume / self.mass).min(1.0)) * g * n.y.max(0.0);
                    let dv = mu * ((1.0 + e) * -vn).max(weight * dt);
                    v -= vt * (dv / speed).min(1.0);
                }
            }
        }
        self.pos = p;
        self.vel = v;
        Contact { on_ground, submerged: sub }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: f64 = 6.371e6;
    const GM: f64 = 9.81 * R * R;

    fn flat(sea: Option<f64>, air: f64, drag: bool) -> World<'static> {
        World { ground: &|_, _| 0.0, normal: &|_, _| DVec3::Y, sea_level: sea, gm: GM, radius: R, air, drag }
    }

    fn ent(mesh: &str, material: &str, scale: f32) -> Entity {
        Entity { mesh: mesh.into(), material: material.into(), scale: [scale; 3], dynamic: true, ..Default::default() }
    }

    fn body(mesh: &str, material: &str, scale: f32, y: f64) -> Rigid {
        let mut r = Rigid::from_entity(&ent(mesh, material, scale));
        r.pos.y = y;
        r
    }

    #[test]
    fn mass_volume_and_density_agree() {
        let p = mass_props(&ent("cube", "iron", 2.0));
        assert_eq!((p.volume, p.density, p.mass), (8.0, 7870.0, 62_960.0));
        let p = mass_props(&ent("sphere", "wood", 1.0));
        assert!((p.volume - std::f64::consts::PI / 6.0).abs() < 1e-12 && (p.mass - 650.0 * p.volume).abs() < 1e-9);
        // mass alone, density alone, both
        let mut e = ent("cube", "", 1.0);
        assert_eq!(mass_props(&e).material, "stone");
        e.mass = 50.0;
        assert_eq!((mass_props(&e).density, mass_props(&e).volume), (50.0, 1.0));
        e.mass = 0.0;
        e.density = 300.0;
        assert_eq!(mass_props(&e).mass, 300.0);
        e.mass = 30.0;
        assert_eq!(mass_props(&e).volume, 0.1, "30 kg of something that weighs 300 kg/m^3");
        assert_eq!(mass_props(&ent("tree:oak", "", 1.0)).material, "wood");
        assert_eq!(material("Rock").unwrap().name, "stone");
        let err = check_material("irn").unwrap_err();
        assert!(err.contains("did you mean 'iron'") && err.contains("wood"), "{err}");
        assert!(check_material("").is_ok());
        // the table is sorted by density except for the two alloys, and has the basics
        for n in ["air", "water", "wood", "stone", "iron", "ice"] {
            assert!(material(n).is_some(), "{n}");
        }
        assert!(material("ice").unwrap().density < WATER_DENSITY && material("stone").unwrap().density > WATER_DENSITY);
    }

    #[test]
    fn falling_in_a_vacuum_is_half_g_t_squared() {
        let w = flat(None, 0.0, true);
        let mut r = body("cube", "stone", 1.0, 1000.0);
        let mut feather = body("plane", "foam", 0.1, 1000.0);
        for _ in 0..300 {
            r.step(&w, 1.0 / 60.0);
            feather.step(&w, 1.0 / 60.0);
        }
        // 5 s: 122.6 m (semi-implicit Euler is exact to within one step of velocity)
        let fell = 1000.0 - r.pos.y;
        assert!((fell - 0.5 * 9.81 * 25.0).abs() < 0.3, "fell {fell}");
        assert!((r.vel.y + 9.81 * 5.0).abs() < 0.03);
        assert!((feather.pos.y - r.pos.y).abs() < 1e-6, "without air a feather falls like a stone");
        // weight falls off with height
        assert!((w.g(0.0) - 9.81).abs() < 1e-9 && (w.g(R) - 9.81 / 4.0).abs() < 1e-9);
    }

    #[test]
    fn air_drag_gives_terminal_velocity() {
        let w = flat(None, AIR_DENSITY, true);
        let mut ball = body("sphere", "wood", 0.2, 3000.0);
        let mut stone = body("sphere", "stone", 0.2, 3000.0);
        let mut t = 0.0;
        while ball.pos.y > 500.0 {
            ball.step(&w, 1.0 / 60.0);
            stone.step(&w, 1.0 / 60.0);
            t += 1.0 / 60.0;
            assert!(t < 200.0);
        }
        let area = std::f64::consts::FRAC_PI_4 * 0.04;
        let expect = terminal_velocity(ball.mass, w.g(ball.pos.y), air_density(AIR_DENSITY, ball.pos.y), 0.47, area);
        assert!(expect > 40.0 && expect < 60.0, "{expect}");
        assert!((-ball.vel.y - expect).abs() < expect * 0.02, "terminal {} vs {expect}", -ball.vel.y);
        assert!(stone.pos.y < ball.pos.y - 100.0, "in air the heavier ball of the same size falls faster");
        // with drag switched off it just keeps accelerating
        let w = flat(None, AIR_DENSITY, false);
        let mut free = body("sphere", "wood", 0.2, 3000.0);
        for _ in 0..600 {
            free.step(&w, 1.0 / 60.0);
        }
        assert!((free.vel.y + 9.81 * 10.0).abs() < 0.5);
        // the air thins with height and ends
        assert!((air_density(AIR_DENSITY, 8000.0) - AIR_DENSITY / std::f64::consts::E).abs() < 1e-9);
        assert_eq!(air_density(AIR_DENSITY, 60_000.0), 0.0);
        assert_eq!(air_density(0.0, 0.0), 0.0);
    }

    #[test]
    fn wood_floats_stone_sinks_ice_shows_a_tenth() {
        let w = flat(Some(100.0), AIR_DENSITY, true);
        let ground: &dyn Fn(f64, f64) -> f64 = &|_, _| 0.0;
        let w = World { ground, ..w };
        let settle = |mesh: &str, mat: &str| {
            let mut r = body(mesh, mat, 1.0, 103.0);
            let mut c = Contact::default();
            for _ in 0..(60 * 120) {
                c = r.step(&w, 1.0 / 60.0);
            }
            (r, c)
        };
        let (wood, c) = settle("cube", "wood");
        assert!(wood.vel.length() < 0.01 && !c.on_ground, "wood should come to rest afloat: {wood:?}");
        // Archimedes: it floats with density/1000 of its height under water
        assert!((c.submerged - 0.65).abs() < 0.01, "submerged {}", c.submerged);
        assert!((wood.pos.y - (100.0 + 0.5 - 0.65)).abs() < 0.01);
        let (ice, c) = settle("cube", "ice");
        assert!((c.submerged - 0.917).abs() < 0.01, "ice {}", c.submerged);
        assert!(ice.pos.y > 99.5);
        let (ball, c) = settle("sphere", "cork");
        assert!(ball.vel.length() < 0.01 && (ball.shape.submerged((100.0 - (ball.pos.y - 0.5)) / 1.0) - 0.24).abs() < 0.01 && c.submerged > 0.0);
        let (stone, c) = settle("cube", "stone");
        assert!(c.on_ground && c.submerged == 1.0 && (stone.pos.y - 0.5).abs() < 1e-6 && stone.vel.length() < 1e-6, "stone should lie on the bed: {stone:?}");
        let (iron, _) = settle("sphere", "iron");
        assert!((iron.pos.y - 0.5).abs() < 1e-6);
        // a stone sinks slower than it falls, at the speed where water drag balances its weight in water
        let mut s = body("sphere", "stone", 0.2, 99.0);
        for _ in 0..240 {
            s.step(&w, 1.0 / 60.0);
        }
        let expect = terminal_velocity(s.mass - WATER_DENSITY * s.volume, 9.81, WATER_DENSITY, 0.47, std::f64::consts::FRAC_PI_4 * 0.04);
        assert!((-s.vel.y - expect).abs() < expect * 0.02 && expect < 4.0, "sinking at {} vs {expect}", -s.vel.y);
        // a hollow iron ball (same size, a tenth of the iron) floats; so does a helium balloon in air
        let mut hollow = ent("sphere", "iron", 1.0);
        hollow.mass = (7870.0 * std::f64::consts::PI / 6.0 * 0.1) as f32;
        hollow.density = 7870.0;
        let mut r = Rigid::from_entity(&hollow);
        r.pos.y = 98.0;
        let mut balloon = body("sphere", "helium", 1.0, 200.0);
        for _ in 0..3600 {
            r.step(&w, 1.0 / 60.0);
            balloon.step(&w, 1.0 / 60.0);
        }
        assert!(r.pos.y > 99.6 && r.vel.length() < 0.05, "hollow iron floats: {}", r.pos.y);
        assert!(balloon.pos.y > 250.0, "helium rises: {}", balloon.pos.y);
        // no water where the ground is above sea level
        let hill: &dyn Fn(f64, f64) -> f64 = &|_, _| 150.0;
        let dry = World { ground: hill, ..flat(Some(100.0), 0.0, true) };
        assert_eq!(body("cube", "wood", 1.0, 150.5).submerged(&dry), 0.0);
    }

    #[test]
    fn bounce_friction_and_rest() {
        let w = flat(None, 0.0, true);
        // a rubber ball dropped from 5 m comes back to restitution^2 of the height
        let mut ball = body("sphere", "rubber", 0.2, 5.1);
        let (mut top, mut bounced) = (0.0f64, false);
        for _ in 0..(60 * 3) {
            let c = ball.step(&w, 1.0 / 60.0);
            if c.on_ground {
                bounced = true;
                top = 0.0;
            } else if bounced {
                top = top.max(ball.pos.y - 0.1);
            }
            if bounced && ball.vel.y < 0.0 && top > 1.0 {
                break;
            }
        }
        assert!((top - 5.0 * 0.64).abs() < 0.15, "first bounce reached {top}");
        // and after a while it lies still, on the ground, not below it
        for _ in 0..(60 * 60) {
            ball.step(&w, 1.0 / 60.0);
        }
        assert!((ball.pos.y - 0.1).abs() < 1e-6 && ball.vel.length() < 1e-6, "{ball:?}");
        // lead does not bounce much
        let mut lead = body("cube", "lead", 0.2, 5.1);
        let mut top = 0.0f64;
        let mut hit = false;
        for _ in 0..300 {
            hit |= lead.step(&w, 1.0 / 60.0).on_ground;
            if hit {
                top = top.max(lead.pos.y - 0.1);
            }
        }
        assert!(hit && top < 0.1, "lead bounced {top}");
        // a sliding stone block stops within v^2 / (2 mu g); on ice it goes much further
        let slide = |mat: &str| {
            let mut b = body("cube", mat, 1.0, 0.5);
            b.vel = DVec3::new(10.0, 0.0, 0.0);
            for _ in 0..(60 * 120) {
                b.step(&w, 1.0 / 60.0);
            }
            assert!(b.vel.length() < 1e-9);
            b.pos.x
        };
        let (stone, ice) = (slide("stone"), slide("ice"));
        assert!((stone - 100.0 / (2.0 * 0.7 * 9.81)).abs() < 0.3, "stone slid {stone}");
        assert!((ice - 100.0 / (2.0 * 0.05 * 9.81)).abs() < 2.0, "ice slid {ice}");
        // on a slope a block stays put when friction can hold it and slides when it cannot; a ball rolls away
        let slope = |deg: f64, mesh: &str, mat: &str| {
            let t = deg.to_radians().tan();
            let ground = move |x: f64, _z: f64| -x * t;
            let n = DVec3::new(t, 1.0, 0.0).normalize();
            let normal = move |_x: f64, _z: f64| n;
            let w = World { ground: &ground, normal: &normal, sea_level: None, gm: GM, radius: R, air: 0.0, drag: true };
            let mut b = body(mesh, mat, 1.0, 0.5);
            for _ in 0..600 {
                b.step(&w, 1.0 / 60.0);
            }
            b.pos.x
        };
        assert!(slope(20.0, "cube", "stone").abs() < 1e-6, "tan 20 < 0.7: stays");
        assert!(slope(45.0, "cube", "stone") > 20.0, "tan 45 > 0.7: slides");
        assert!(slope(5.0, "cube", "ice") > 5.0);
        assert!(slope(5.0, "sphere", "stone") > 20.0, "a ball rolls down a gentle slope");
    }
}
