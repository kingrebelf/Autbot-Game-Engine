//! First-person controller on a planet: walk / run / jump on the procedural
//! terrain with gravity towards the body's centre, collide with trunks, rocks
//! and entities; wade, swim and dive in water; admin fly and noclip modes;
//! free-fall "orbit" mode.
//!
//! Gravity is not a constant: it is the pull of the body's mass at the player's
//! distance, plus the tide of the other bodies and the effects of the body's
//! spin, all handed in through `Env`.
//!
//! The player lives in the body-fixed frame of the dominant body (f64). "Up"
//! is the direction away from the body's centre. The view direction is kept
//! as a heading vector in the local horizontal plane plus a pitch; the
//! heading is carried along as the player moves (parallel transport), so the
//! camera does not twist while walking around the globe, poles included.

use crate::forest::Forest;
use crate::physics;
use crate::procgen::{BodyData, Stamps};
use crate::solids::Solid;
use glam::DVec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Walk,
    Fly,
    Noclip,
    /// free fall under gravity (inverse-square), movement keys are thrusters
    Orbit,
}

#[derive(Default, Clone, Copy)]
pub struct Input {
    pub forward: f32,
    pub right: f32,
    pub up: f32,
    pub run: bool,
    pub jump: bool,
    pub crouch: bool,
    /// third person: sprint (the `sprint` action, or `run`)
    pub sprint: bool,
    /// third person: walk slowly (the `walk` action)
    pub walk: bool,
    /// third person: aim over the shoulder (the `aim` action)
    pub aim: bool,
}

/// Something with a shape near the player: an entity, a car. In the body frame, where it is now.
#[derive(Clone, Debug)]
pub struct Thing {
    pub id: u32,
    pub solid: Solid,
    /// its velocity at `com`, and its spin
    pub vel: DVec3,
    pub spin: DVec3,
    pub com: DVec3,
    /// how much of its way a walker who pushes it gives up: 1 = it stands like a wall, 0 = it is brushed aside
    pub firm: f64,
}

impl Thing {
    pub fn vel_at(&self, x: DVec3) -> DVec3 {
        self.vel + self.spin.cross(x - self.com)
    }
}

/// What the player needs to know about the world this frame.
pub struct Env<'a> {
    pub body: &'a BodyData,
    pub stamps: &'a Stamps,
    /// G * mass of the dominant body
    pub gm: f64,
    /// vegetation to collide with (None in tests)
    pub forest: Option<&'a Forest>,
    /// (centre in the body frame, radius)
    pub colliders: &'a [(DVec3, f32)],
    /// entities, vehicles and other shapes near the player (stood on, climbed onto, pushed out of, ridden on)
    pub things: &'a [Thing],
    /// how fast the water at the player runs (a river), m/s
    pub current: DVec3,
    /// rock arches near the player (stood on, walked under, pushed out of)
    pub arches: &'a [crate::arches::Arch],
    /// sea stacks near the player
    pub stacks: &'a [crate::seastacks::Stack],
    /// blocks fallen from the stacks and sea arches near the player (stood on, pushed out of)
    pub blocks: &'a [crate::seastacks::Block],
    /// what the other bodies add to gravity at the player (m/s^2, body frame), see `Cosmos::tide`
    pub tide: DVec3,
    /// spin of the body in its own frame, rad/s
    pub spin: DVec3,
    /// the `gravity_scale` setting: multiplies all gravity
    pub gravity_scale: f64,
    /// air density at the datum radius, kg/m^3 (0 = no air)
    pub air: f64,
    /// the `air_drag` setting
    pub air_drag: bool,
    /// the clock (s) and the `wind` setting: what the swell is doing (`swell::offset`)
    pub time: f64,
    pub wind: f32,
}

impl<'a> Env<'a> {
    /// A body on its own: no neighbours, no spin, no air.
    pub fn simple(body: &'a BodyData, stamps: &'a Stamps, gm: f64) -> Env<'a> {
        Env { body, stamps, gm, forest: None, colliders: &[], things: &[], current: DVec3::ZERO, arches: &[], stacks: &[], blocks: &[], tide: DVec3::ZERO, spin: DVec3::ZERO, gravity_scale: 1.0, air: 0.0, air_drag: true, time: 0.0, wind: 0.0 }
    }
}

/// Deeper than this (feet below the surface) the player floats instead of standing: chest height.
const SWIM_START: f64 = 1.25;
/// Drag area (Cd * A) of a person in air, falling flat, m^2.
const AIR_DRAG_AREA: f64 = 0.45;
/// In water: stretched out along the way (swimming), and upright or across it.
const SWIM_DRAG_AREA: f64 = 0.10;
const WATER_DRAG_AREA: f64 = 0.35;
/// The highest edge (m above the water, or above the feet) a swimmer can pull up onto.
const CLIMB_OUT: f64 = 1.1;
/// The highest step a walker takes without jumping, m.
const STEP: f64 = 0.45;

fn smooth01(x: f64) -> f64 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub struct Player {
    /// feet, in the dominant body's frame
    pub pos: DVec3,
    pub vel: DVec3,
    pub up: DVec3,
    /// unit vector in the horizontal plane: where yaw points
    pub heading: DVec3,
    pub pitch: f32,
    pub mode: Mode,
    pub on_ground: bool,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub fly_speed: f32,
    pub eye_height: f32,
    pub radius: f32,
    pub jump_speed: f32,
    /// walking uses the body's gravity times this (2 = the snappy jump of the flat world on a 1 g planet;
    /// the `player_gravity_scale` setting)
    pub gravity_mult: f32,
    /// kg
    pub mass: f32,
    /// kg/m^3; a little less than water, so a person floats with the top of the head out
    pub density: f32,
    pub swim_speed: f32,
    /// feet more than 0.5 m under the surface of a sea or lake
    pub in_water: bool,
    /// floating or swimming rather than standing (walk mode)
    pub swimming: bool,
    /// the eye (the camera) is below the water surface
    pub head_under_water: bool,
    /// the entity the player stands on, if any
    pub standing_on: Option<u32>,
    /// how fast that carries the player (body frame, m/s); `vel` is then relative to it
    pub carried: DVec3,
    /// pulling up out of the water onto an edge: seconds left to do it in
    pub climbing: f64,
    /// metres from the water surface down to the feet (0 when not in water)
    pub water_depth: f32,
    /// metres from the water surface down to the eye: positive when the camera is under water
    pub eye_depth: f32,
    /// 0 near a body (up is away from its centre and the flyer turns with its ground), 1 far
    /// out in space, where the flyer keeps its own orientation and no longer turns with the body.
    pub free: f32,
    /// Third-person locomotion (character/motor.rs): speeds, acceleration curves, coyote time, jump buffer,
    /// slope limit and ground snapping. None = the first-person walk, unchanged.
    pub motor: Option<crate::character::motor::Motor>,
}

impl Player {
    pub fn new(pos: DVec3) -> Self {
        let mut p = Player {
            pos,
            vel: DVec3::ZERO,
            up: DVec3::Y,
            heading: DVec3::X,
            pitch: -0.05,
            mode: Mode::Walk,
            on_ground: false,
            walk_speed: 4.0,
            run_speed: 9.0,
            fly_speed: 40.0,
            eye_height: 1.72,
            radius: 0.35,
            jump_speed: 6.0,
            gravity_mult: 2.0,
            mass: 75.0,
            density: 985.0,
            swim_speed: 1.8,
            in_water: false,
            swimming: false,
            head_under_water: false,
            standing_on: None,
            carried: DVec3::ZERO,
            climbing: 0.0,
            water_depth: 0.0,
            eye_depth: -1.0e9,
            free: 0.0,
            motor: None,
        };
        p.reorient();
        p
    }

    /// Re-derive up from the position and keep the heading horizontal.
    pub fn reorient(&mut self) {
        if self.pos.length_squared() > 1.0 && self.free < 1.0 {
            let radial = self.pos.normalize();
            // leaving a body, "up" lets go of it gradually; coming back, it eases onto the horizon
            self.up = if self.free <= 0.0 { radial } else { (self.up + (radial - self.up) * (1.0 - self.free as f64) * 0.08).normalize_or(radial) };
        }
        let h = self.heading - self.up * self.heading.dot(self.up);
        self.heading = if h.length_squared() > 1e-12 { h.normalize() } else { self.up.any_orthonormal_vector() };
    }

    pub fn eye(&self) -> DVec3 {
        self.pos + self.up * self.eye_height as f64
    }

    pub fn forward(&self) -> DVec3 {
        self.heading * (self.pitch as f64).cos() + self.up * (self.pitch as f64).sin()
    }

    pub fn right(&self) -> DVec3 {
        self.heading.cross(self.up)
    }

    /// Mouse look: yaw to the right and pitch up, in radians.
    pub fn turn(&mut self, dyaw: f32, dpitch: f32) {
        let (s, c) = (dyaw as f64).sin_cos();
        self.heading = (self.heading * c + self.right() * s).normalize();
        self.pitch = (self.pitch + dpitch).clamp(-1.55, 1.55);
    }

    /// Yaw in radians relative to local axes (`ex` = yaw 90, `-ez` = yaw 0).
    pub fn yaw(&self, ex: DVec3, ez: DVec3) -> f32 {
        self.heading.dot(ex).atan2(-self.heading.dot(ez)) as f32
    }

    pub fn set_yaw(&mut self, yaw: f32, ex: DVec3, ez: DVec3) {
        let (s, c) = (yaw as f64).sin_cos();
        self.heading = ex * s - ez * c;
        self.reorient();
    }

    /// Look at a point given in the same frame as `pos`.
    pub fn look_at(&mut self, target: DVec3) {
        let d = (target - self.eye()).normalize_or_zero();
        if d.length_squared() < 0.5 {
            return;
        }
        let v = d.dot(self.up);
        self.pitch = (v.clamp(-1.0, 1.0).asin() as f32).clamp(-1.55, 1.55);
        let h = d - self.up * v;
        if h.length_squared() > 1e-12 {
            self.heading = h.normalize();
        }
    }

    /// Gravity at the player: the body's own pull and the tide of the others, scaled by the setting.
    pub fn gravity(&self, env: &Env) -> DVec3 {
        let r = self.pos.length().max(1.0);
        let r0 = env.body.radius;
        let own = if r >= r0 { env.gm / (r * r) } else { env.gm * r / (r0 * r0 * r0) };
        (env.tide - self.pos / r * own) * env.gravity_scale
    }

    /// Everything that accelerates a free body here as seen in the body's turning frame:
    /// gravity, the centrifugal term and the Coriolis term of the current velocity.
    pub fn acceleration(&self, env: &Env) -> DVec3 {
        self.gravity(env) - env.spin.cross(env.spin.cross(self.pos)) - 2.0 * env.spin.cross(self.vel)
    }

    /// Where the player is relative to the water: (feet depth, eye depth), both
    /// positive downwards from the surface. No water here = (0, very negative).
    fn water(&self, env: &Env) -> (f64, f64) {
        let body = env.body;
        if !body.has_water || self.pos.length_squared() < 1.0 {
            return (0.0, -1.0e9);
        }
        let dir = self.pos.normalize();
        // (the level of the water here: the sea, or a river that runs above it)
        let (ground, wl) = body.height_water_dir(dir, env.stamps);
        if ground >= wl {
            return (0.0, -1.0e9);
        }
        // (the surface moves with the swell and the surf: a swimmer rides them)
        let sea = wl as f64 + crate::swell::offset(dir * body.radius, wl - ground, wl - body.sea_level, env.time, env.wind) as f64;
        let alt = self.pos.length() - body.radius;
        ((sea - alt).max(0.0), sea - alt - self.eye_height as f64)
    }

    /// One step of swimming. The stroke is a push and the water a drag, so a swimmer gathers way, glides on after
    /// the last stroke, is carried by a current and rises and falls with the waves.
    ///
    /// At the surface the swimmer treads water with the eyes above it; crouch, or swimming forward while looking
    /// down, dives. Under water the movement keys work along the view direction, jump swims up, and letting go lets
    /// buoyancy bring the swimmer slowly back to the surface. Swimming at an edge (or jumping at one) climbs onto it.
    fn swim(&mut self, input: &Input, env: &Env, depth: f64, gw: f64, buoy: f64, dt: f64) {
        let up = self.up;
        let vert = ((input.jump as i32 - input.crouch as i32) as f64 + input.up as f64).clamp(-1.0, 1.0);
        let head_under = depth > self.eye_height as f64;
        let dive = vert < 0.0 || (input.forward > 0.0 && self.pitch < -0.35);
        let speed = self.swim_speed as f64 * if input.run { 1.45 } else { 1.0 };
        let fwd = if head_under || dive { self.forward() } else { self.heading };
        let stroke = (fwd * input.forward as f64 + self.right() * input.right as f64 + up * vert).normalize_or_zero();
        // how the water itself moves: the current, and up and down with the waves near the surface
        let wave = {
            let before = Env { time: env.time - 0.05, ..*env };
            let (a, b) = (self.water(env).0, self.water(&before).0);
            ((a - b) / 0.05).clamp(-4.0, 4.0) * (-(depth - self.eye_height as f64).max(0.0) * 0.5).exp()
        };
        let water = env.current + up * wave;
        let mut v = self.vel - water;
        // stretched out along the stroke the body slips through the water; upright or sideways it does not
        let m = self.mass as f64;
        let k_of = |area: f64| 0.5 * physics::WATER_DENSITY * area / m;
        let ahead = stroke.dot(self.forward()).max(stroke.dot(up).abs()).clamp(0.0, 1.0);
        let area = WATER_DRAG_AREA + (SWIM_DRAG_AREA - WATER_DRAG_AREA) * ahead;
        // the push that holds the swimming speed against the drag (sideways and backwards it is the slower for it)
        let own = k_of(area);
        let pace = speed * (0.6 + 0.4 * ahead);
        let mut push = stroke * own * pace * pace;
        // The legs hold the feet at `swim_depth`, a damped spring as strong as a kick; further down only
        // what is left of gravity and buoyancy is.
        let swim_depth = self.eye_height as f64 - 0.27;
        let tread = !dive && vert <= 0.0 && depth < swim_depth + 1.0;
        if tread {
            push += up * ((depth - swim_depth) * 10.0 - v.dot(up) * 5.0).clamp(-3.0, 5.0);
        } else {
            push += up * (buoy - gw).max(-gw);
        }
        v += push * dt;
        // the drag, implicitly, on the speed along the stroke and across it
        let (along, across) = (stroke * v.dot(stroke), v - stroke * v.dot(stroke));
        let s = v.length();
        v = along / (1.0 + (own * s + 0.3) * dt) + across / (1.0 + (k_of(WATER_DRAG_AREA) * s + 0.15) * dt);
        self.vel = v + water;
        // at an edge
        if (input.forward > 0.0 || vert > 0.0) && !dive && depth < swim_depth + 0.6 && self.edge(env, depth).is_some_and(|e| e.0 > 0.0) {
            self.climbing = 1.6;
        }
    }

    /// The edge in front of a swimmer or climber that can be pulled up onto: how far its top is above the feet, and
    /// how it moves. It must stand out of the water by no more than an arm reaches, and there must be something to
    /// climb: a gentle beach is walked up.
    fn edge(&self, env: &Env, depth: f64) -> Option<(f64, DVec3)> {
        let up = self.up;
        let r0 = env.body.radius;
        let feet = self.pos.length() - r0;
        let surface = feet + depth;
        // looked at from above, a little in front of the body
        let top = surface.max(feet) + CLIMB_OUT;
        let mut best: Option<(f64, DVec3)> = None;
        for ahead in [0.55, 0.8] {
            let q = self.pos + self.heading * (self.radius as f64 + ahead - 0.35);
            let q = q.normalize() * (r0 + top);
            for t in env.things {
                if let Some((d, n)) = t.solid.cast(q, -up, CLIMB_OUT + 0.3) {
                    let h = top - d;
                    if n.dot(up) > 0.7 && best.is_none_or(|b| h - feet > b.0) {
                        best = Some((h - feet, t.vel_at(q)));
                    }
                }
            }
            let dir = q.normalize();
            let g = env.body.height_dir(dir, env.stamps) as f64;
            if g < top && g > surface - 0.1 && best.is_none_or(|b| g - feet > b.0) && (env.body.normal_dir(dir, env.stamps, 0.5).as_dvec3().dot(dir) < 0.7 || self.climbing > 0.0) {
                best = Some((g - feet, DVec3::ZERO));
            }
        }
        // room to stand there
        let (rise, _) = best?;
        let at = self.pos + self.heading * 0.6 + up * (rise + 1.0);
        let free = env.things.iter().all(|t| t.solid.dist(at).0 > 0.2);
        (free && feet + rise > surface - 0.4).then_some(best?)
    }

    /// Out of the shapes near the player: sideways for a walker, any way for a swimmer.
    fn push_out(&mut self, mut p: DVec3, things: &[Thing], floating: bool) -> DVec3 {
        let up = self.up;
        let r = self.radius as f64;
        let (low, high) = (if floating { r } else { STEP + r }, (self.eye_height as f64 + 0.1 - r).max(STEP + r));
        let n = ((high - low) / 0.35).ceil().max(1.0) as usize;
        let mid = p + up * (high * 0.5);
        for t in things {
            if t.solid.center.distance_squared(mid) > (t.solid.reach + high + r).powi(2) {
                continue;
            }
            for _ in 0..2 {
                // the deepest place along the body
                let mut worst: Option<(f64, DVec3)> = None;
                for i in 0..=n {
                    let q = p + up * (low + (high - low) * i as f64 / n as f64);
                    let (d, nrm) = t.solid.dist(q);
                    if d < r && worst.is_none_or(|w| r - d > w.0) {
                        worst = Some((r - d, nrm));
                    }
                }
                let Some((pen, nrm)) = worst else { break };
                let v = nrm.dot(up);
                if v < -0.6 {
                    // under it: the head stops
                    let rel = (self.vel - t.vel_at(p)).dot(up);
                    if rel > 0.0 {
                        self.vel -= up * rel;
                    }
                }
                if floating {
                    p += nrm * pen;
                    let into = (self.vel - t.vel_at(p)).dot(nrm);
                    if into < 0.0 && self.climbing <= 0.0 {
                        self.vel -= nrm * into;
                    }
                    continue;
                }
                let side = nrm - up * v;
                let l = side.length();
                if l < 0.35 {
                    if v < -0.6 && !self.on_ground {
                        p += nrm * pen;
                    }
                    break;
                }
                p += side / l * (pen / l).min(0.5) * t.firm;
                if t.firm < 1.0 {
                    break;
                }
            }
        }
        p
    }

    fn update_water_state(&mut self, env: &Env) {
        let (depth, eye) = self.water(env);
        self.water_depth = depth as f32;
        self.eye_depth = eye as f32;
        self.in_water = depth > 0.5;
        self.head_under_water = eye > 0.0;
        self.swimming = self.mode == Mode::Walk && depth > SWIM_START;
    }

    pub fn update(&mut self, dt: f32, input: Input, env: &Env) {
        // A flyer well above the air is in space: from 0.12 to 0.45 body radii up the tie to the body fades.
        let alt = self.pos.length() - env.body.radius;
        let want = if matches!(self.mode, Mode::Fly | Mode::Noclip) { smooth01((alt / env.body.radius - 0.12) / 0.33) as f32 } else { 0.0 };
        self.free = if want > self.free || !matches!(self.mode, Mode::Fly | Mode::Noclip) { want } else { (self.free - dt * 0.5).max(want) };
        self.reorient();
        let dt = dt as f64;
        let body = env.body;
        let r0 = body.radius;
        let up = self.up;
        let right = self.right();
        let ground = |p: DVec3| body.height_dir(p.normalize(), env.stamps) as f64;
        let accel = self.acceleration(env);
        let g = -accel.dot(up);
        let air = if env.air_drag { physics::air_density(env.air, self.pos.length() - r0) } else { 0.0 };
        let air_k = 0.5 * air * AIR_DRAG_AREA / self.mass as f64;
        if self.mode != Mode::Walk {
            self.standing_on = None;
            self.carried = DVec3::ZERO;
            self.climbing = 0.0;
        }
        match self.mode {
            Mode::Walk => {
                let gw = g * self.gravity_mult as f64;
                let (depth, _) = self.water(env);
                // the part of the body under water is pushed up by the weight of the water it displaces
                let sub = (depth / (self.eye_height as f64 + 0.1)).clamp(0.0, 1.0);
                // (and by less of it further down, where the air in the lungs is pressed together)
                let deep = (depth - self.eye_height as f64).max(0.0);
                let buoy = gw * physics::WATER_DENSITY / self.density as f64 * sub * (1.0 - 0.008 * deep / (10.0 + deep));
                let swimming = depth > SWIM_START;
                // Wading in a current: it takes the feet away when its push beats what is left of the walker's grip.
                let drift = {
                    let flow = env.current - up * env.current.dot(up);
                    let push = 0.5 * physics::WATER_DENSITY * 0.9 * 0.45 * depth.min(SWIM_START) * flow.length_squared();
                    let grip = 0.6 * self.mass as f64 * (gw - buoy).max(0.0);
                    flow * smooth01((push / grip.max(1.0) - 0.4) / 1.6)
                };
                // off the thing it stood on (the ground, the water and the air do not move with it)
                if self.standing_on.is_none() && self.carried != DVec3::ZERO {
                    self.vel += self.carried;
                    self.carried = DVec3::ZERO;
                }
                if self.climbing > 0.0 {
                    // out of the water onto an edge: up along it, then over it
                    self.climbing -= dt;
                    match self.edge(env, depth) {
                        Some((rise, moves)) if self.climbing > 0.0 => {
                            let go = if rise > 0.05 { up * 1.9 + self.heading * 0.2 } else { self.heading * 1.8 + up * 0.3 };
                            self.vel = go + moves;
                        }
                        _ => self.climbing = 0.0,
                    }
                    self.on_ground = false;
                } else if swimming {
                    self.swim(&input, env, depth, gw, buoy, dt);
                    self.on_ground = false;
                } else if let Some(m) = self.motor.as_mut() {
                    // third person: the motor decides the walk (camera-relative, with curves) and the jumps
                    let wade = (depth / SWIM_START).min(1.0);
                    let s = m.step(self.vel - drift, up, self.heading, right, input.forward as f64, input.right as f64, input.sprint || input.run, input.walk, input.jump, self.on_ground, gw - buoy, wade, dt);
                    self.vel = s.vel + drift;
                    if s.jumped {
                        self.on_ground = false;
                    }
                    if !self.on_ground {
                        self.vel /= 1.0 + air_k * self.vel.length() * dt;
                    }
                } else {
                    // wading slows the walk down
                    let speed = if input.run { self.run_speed } else { self.walk_speed } as f64 * (1.0 - 0.55 * (depth / SWIM_START).min(1.0));
                    let wish = (self.heading * input.forward as f64 + right * input.right as f64).normalize_or_zero() * speed + drift;
                    let accel = if self.on_ground { 14.0 } else { 2.5 };
                    let mut vv = self.vel.dot(up);
                    let horiz = self.vel - up * vv;
                    let new_h = horiz + (wish - horiz) * (accel * dt).min(1.0);
                    vv -= (gw - buoy) * dt;
                    if self.on_ground && input.jump {
                        vv = self.jump_speed as f64;
                        self.on_ground = false;
                    }
                    self.vel = new_h + up * vv;
                    if !self.on_ground {
                        // falling through air: drag grows with the square of the speed, up to terminal velocity
                        self.vel /= 1.0 + air_k * self.vel.length() * dt;
                    }
                }
                let from = self.pos;
                let mut p = self.pos + (self.vel + self.carried) * dt;
                let sweep = (from - p).dot(up).max(0.0);
                if let Some(forest) = env.forest {
                    p = forest.collide(p, self.radius, self.eye_height);
                }
                for (c, cr) in env.colliders {
                    let d = p - *c;
                    let v = d.dot(up);
                    let h = d - up * v;
                    let min = (*cr + self.radius) as f64;
                    let l = h.length();
                    if l < min && v < *cr as f64 && v + self.eye_height as f64 > -(*cr as f64) {
                        p += h.normalize_or_zero() * (min - l);
                    }
                }
                // rock arches: out of the rock, and the head stops under a bridge
                for a in env.arches {
                    let (q, ceiling) = a.push(p, self.radius, self.eye_height + 0.1);
                    p = q;
                    if ceiling && self.vel.dot(up) > 0.0 {
                        self.vel -= up * self.vel.dot(up);
                    }
                }
                for s in env.stacks {
                    p = s.push(p, self.radius, self.eye_height + 0.1);
                }
                for b in env.blocks {
                    p = b.push(p, self.radius, self.eye_height + 0.1, p.normalize());
                }
                p = self.push_out(p, env.things, swimming || self.climbing > 0.0);
                let pd = p.normalize();
                let alt = p.length() - r0;
                let terrain = ground(p);
                // the top of a thing under the feet (a fast fall looks as far up as it came)
                let step = if swimming { 0.05 } else { STEP.max(sweep + 0.1) };
                let under = env
                    .things
                    .iter()
                    .filter_map(|t| {
                        let (d, n) = t.solid.cast(p + pd * step, -pd, step + 1.0)?;
                        (n.dot(pd) > 0.6).then_some((alt + step - d, t))
                    })
                    .max_by(|a, b| a.0.total_cmp(&b.0));
                // standing on an arch or a stack: its top is the ground there
                let rock = env.arches.iter().filter_map(|a| a.floor(p, self.radius)).chain(env.stacks.iter().filter_map(|s| s.floor(p))).chain(env.blocks.iter().filter_map(|b| b.floor(p, pd))).fold(f64::MIN, |m, r| m.max(alt + r as f64));
                let rock = rock.max(under.map_or(f64::MIN, |u| u.0));
                let on_rock = rock > terrain;
                let gh = terrain.max(rock);
                let under = under.filter(|u| u.0 >= gh).map(|u| u.1);
                let (min_up, snap) = match &self.motor {
                    Some(m) => (m.tuning.min_normal_up(), m.tuning.snap),
                    None => (0.62, 0.45),
                };
                let was_on_ground = self.on_ground;
                let fall_speed = -self.vel.dot(pd);
                let mut steep = false;
                // a walker within 5 cm of the ground stands on it; a swimmer only touches the bed when down on it
                if alt <= gh + if swimming { 0.0 } else { 0.05 } {
                    p = pd * (r0 + gh);
                    // steep slopes push the player back down-hill
                    let n = body.normal_dir(pd, env.stamps, 0.5).as_dvec3();
                    let ny = n.dot(pd);
                    if ny < min_up && !swimming && !on_rock {
                        steep = true;
                        if self.motor.is_some() {
                            // third person: no walking up it, and slide down
                            self.vel = crate::character::motor::slide(self.vel, n, pd, 6.0, dt);
                        } else {
                            p += (n - pd * ny) * 6.0 * dt;
                            p = p.normalize() * (r0 + ground(p));
                        }
                    }
                    let v = self.vel.dot(pd);
                    if v < 0.0 {
                        self.vel -= pd * v;
                    }
                    self.on_ground = true;
                } else if self.on_ground && !swimming && alt - gh < snap && self.vel.dot(pd) <= 0.0 {
                    // stick to ground walking downhill
                    p = pd * (r0 + gh);
                } else {
                    self.on_ground = false;
                }
                if let Some(m) = self.motor.as_mut() {
                    m.sliding = steep;
                    if self.on_ground && was_on_ground {
                        let (l0, l1) = (self.pos.length(), p.length());
                        m.walked(p.distance(self.pos * (l1 / l0.max(1.0))), l1 - l0);
                    }
                    m.landed = (self.on_ground && !was_on_ground).then_some(fall_speed.max(0.0));
                }
                self.pos = p;
                // what it stands on takes it along
                let old = self.standing_on;
                self.standing_on = under.filter(|_| self.on_ground).map(|t| t.id);
                if let Some(t) = under.filter(|_| self.on_ground) {
                    let v = t.vel_at(p);
                    if old.is_none() {
                        self.vel -= v - pd * v.dot(pd);
                    }
                    self.carried = v;
                    let turn = t.spin.dot(pd) * dt;
                    self.heading = glam::DQuat::from_axis_angle(pd, turn) * self.heading;
                    self.climbing = 0.0;
                } else if self.on_ground {
                    self.climbing = 0.0;
                }
            }
            Mode::Fly | Mode::Noclip => {
                // flying speeds up with height so the same controls work from the forest floor to orbit
                let above = (self.pos.length() - r0 - ground(self.pos)).max(0.0);
                let speed = self.fly_speed as f64 * if input.run { 6.0 } else { 1.0 } * (above / 1500.0).max(1.0);
                let wish = (self.forward() * input.forward as f64 + right * input.right as f64 + up * input.up as f64).normalize_or_zero() * speed;
                self.vel += (wish - self.vel) * (8.0 * dt).min(1.0);
                let mut p = self.pos + self.vel * dt;
                if self.mode == Mode::Fly {
                    // the ground stops a flyer; water does not (the camera can go under)
                    let floor = ground(p);
                    if p.length() - r0 < floor {
                        p = p.normalize() * (r0 + floor);
                    }
                    // Over the sea a flyer rides the swell as a swimmer does: a crest never rises over the
                    // camera (it would look out from inside the wave). Flying down still dives.
                    if body.has_water && wish.dot(up) >= 0.0 && p.length() - r0 + (self.eye_height as f64) < body.sea_level as f64 + 12.0 {
                        let dir = p.normalize();
                        let (gr, wl) = body.height_water_dir(dir, env.stamps);
                        let eye = p.length() - r0 + self.eye_height as f64;
                        if gr < wl && eye > wl as f64 - 0.05 {
                            let lift = crate::swell::offset(dir * body.radius, wl - gr, wl - body.sea_level, env.time, env.wind) as f64;
                            let min = wl as f64 + lift.max(0.0) + 0.4;
                            if eye < min {
                                p = dir * (r0 + min - self.eye_height as f64);
                            }
                        }
                    }
                }
                // in space the flyer no longer turns with the body below
                let wl = env.spin.length() * self.free as f64;
                if wl > 0.0 {
                    let back = glam::DQuat::from_axis_angle(env.spin.normalize(), -wl * dt);
                    p = back * p;
                    self.vel = back * self.vel;
                    self.heading = back * self.heading;
                    self.up = back * self.up;
                }
                self.pos = p;
                self.on_ground = false;
            }
            Mode::Orbit => {
                let thrust = (self.forward() * input.forward as f64 + right * input.right as f64 + up * input.up as f64).normalize_or_zero() * self.fly_speed as f64 * 0.5 * if input.run { 6.0 } else { 1.0 };
                // Free fall is integrated as seen from outside (where only gravity acts) and then
                // put back into the body's turning frame, so the spin costs no accuracy.
                let w = env.spin;
                let mut u = self.vel + w.cross(self.pos);
                u += (thrust + self.gravity(env)) * dt;
                // the upper air, which turns with the body, slows a low orbit down until it comes down
                let rel = u - w.cross(self.pos);
                u -= rel * (1.0 - 1.0 / (1.0 + air_k * rel.length() * dt));
                let x = self.pos + u * dt;
                let wl = w.length();
                let back = if wl > 0.0 { glam::DQuat::from_axis_angle(w / wl, -wl * dt) } else { glam::DQuat::IDENTITY };
                let mut p = back * x;
                self.vel = back * u - w.cross(p);
                let gh = ground(p);
                if p.length() - r0 <= gh {
                    // touched down
                    p = p.normalize() * (r0 + gh);
                    self.vel = DVec3::ZERO;
                    self.mode = Mode::Walk;
                    self.on_ground = true;
                }
                self.pos = p;
            }
        }
        self.reorient();
        self.update_water_state(env);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::universe::G_CONST;
    use std::sync::OnceLock;

    const R: f64 = 320_000.0;
    const GM: f64 = 9.81 * R * R;
    const DT: f32 = 1.0 / 60.0;

    fn terra() -> &'static BodyData {
        static B: OnceLock<BodyData> = OnceLock::new();
        B.get_or_init(|| {
            let (t, b) = crate::procgen::preset("earthlike", R).unwrap();
            BodyData::compile("t", R, 1337, &t, &b).unwrap()
        })
    }

    /// A place on a shore: (a point over water at least `deep` metres deep, the unit direction
    /// along the surface from there towards land, metres to the waterline).
    fn shore(deep: f64) -> (DVec3, DVec3, f64) {
        static S: OnceLock<Vec<(DVec3, DVec3, f64, f64)>> = OnceLock::new();
        let found = S.get_or_init(|| {
            let b = terra();
            let sea = b.sea_level as f64;
            let mut out = vec![];
            // walk great circles through the tropics in 10 m steps and note where sea turns to land
            for k in 0..40 {
                let lat = (k as f64 * 0.37).sin() * 0.3;
                let step = 10.0 / R;
                let at = |i: i64| DVec3::new(lat.cos() * (i as f64 * step).cos(), lat.sin(), -lat.cos() * (i as f64 * step).sin());
                let mut i = k * 5000;
                let end = i + 20_000;
                while i < end {
                    let h = b.height_dir(at(i), crate::procgen::Stamps::none()) as f64;
                    if h < sea - 9.0 {
                        // deep water here: is there a beach within 400 m ahead?
                        if let Some(j) = (1..40).find(|j| b.height_dir(at(i + j), crate::procgen::Stamps::none()) as f64 > sea + 1.5) {
                            let gentle = (0..=j).all(|m| b.normal_dir(at(i + m), crate::procgen::Stamps::none(), 2.0).as_dvec3().dot(at(i + m)) > 0.75);
                            if gentle {
                                let (p, q) = (at(i), at(i + 1));
                                out.push((p, (q - p * q.dot(p)).normalize(), j as f64 * 10.0, sea - h));
                                if out.len() >= 3 {
                                    return out;
                                }
                            }
                        }
                        i += 60;
                    }
                    i += 1;
                }
            }
            out
        });
        let s = found.iter().find(|s| s.3 >= deep).expect("the test planet has a gentle shore next to deep water");
        (s.0, s.1, s.2)
    }

    fn env() -> Env<'static> {
        Env { air: physics::AIR_DENSITY, ..Env::simple(terra(), crate::procgen::Stamps::none(), GM) }
    }

    fn player_at(dir: DVec3, alt: f64) -> Player {
        let mut p = Player::new(dir * (R + alt));
        p.pitch = 0.0;
        p
    }

    fn alt(p: &Player) -> f64 {
        p.pos.length() - R
    }

    fn run(p: &mut Player, input: Input, seconds: f32, mut each: impl FnMut(&Player)) {
        let e = env();
        for _ in 0..(seconds / DT) as usize {
            p.update(DT, input, &e);
            let floor = terra().height_dir(p.pos.normalize(), crate::procgen::Stamps::none()) as f64;
            assert!(alt(p) >= floor - 1e-3, "fell through the ground: {} below it", floor - alt(p));
            assert!(p.pos.is_finite() && p.vel.is_finite());
            each(p);
        }
    }

    /// A walker passes under a sandstone arch, climbs onto it from one end and walks across its top.
    #[test]
    fn walkers_cross_over_and_under_an_arch() {
        let body = terra();
        // a dry, level place (an arch is only placed where the ground along it is level enough)
        let place = |d: DVec3| {
            let ex = d.any_orthonormal_vector();
            let hs: Vec<f32> = (-6..=6).map(|i| body.height_dir((d * R + ex * (i as f64 * 9.0)).normalize(), crate::procgen::Stamps::none())).collect();
            let (lo, hi) = hs.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
            (lo > body.sea_level + 5.0 && hi - lo < 2.0).then_some((d, ex))
        };
        let (dir, ex) = (0..20000)
            .map(|i| DVec3::new(1.0, (i as f64 * 0.37).sin() * 0.5, (i as f64 * 0.71).cos() * 0.5).normalize())
            .find_map(place)
            .expect("a level place on the test planet");
        let up = dir;
        let ez = ex.cross(up);
        let h0 = body.height_dir(dir, crate::procgen::Stamps::none()) as f64;
        let arch = crate::arches::Arch { base: dir * (R + h0 - 0.3), ex, up, ez, span: 16.0, variant: 4, sea: false, tint: [1.0; 3] };
        let (hl, hgt, _) = arch.dims();
        let arches = [arch];
        let e = Env { arches: &arches, ..env() };
        let walk = |start: DVec3, heading: DVec3, steps: usize| {
            let mut p = player_at(start.normalize(), 0.0);
            p.pos = start;
            p.heading = heading;
            p.reorient();
            let mut trace = vec![];
            for _ in 0..steps {
                p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
                trace.push(arch.local(p.pos));
            }
            (p, trace)
        };
        let ground_at = |p: DVec3| body.height_dir(p.normalize(), crate::procgen::Stamps::none()) as f64 + R;
        let n = |m: f32| (m as f64 / 1.4 / DT as f64) as usize;
        // under the bridge: from one side of the fin to the other, on the ground all the way
        let s = dir * R - ex * (hl as f64 + 15.0);
        let s = s.normalize() * ground_at(s);
        let (p, tr) = walk(s, ex, n(2.0 * hl + 30.0));
        assert!(arch.local(p.pos).x > 0.0, "walked over the fin from end to end: at {:?}", arch.local(p.pos));
        assert!(tr.iter().any(|l| l.x.abs() < 1.0 && (l.y - hgt).abs() < 0.3), "over the bridge on the way");
        // under the bridge: across the fin through the opening, on the ground all the way
        let s = dir * R - ez * 15.0;
        let s = s.normalize() * ground_at(s);
        let (p, tr) = walk(s, ez, n(30.0));
        assert!(arch.local(p.pos).z > 10.0, "walked through the opening: at {:?}", arch.local(p.pos));
        assert!(tr.iter().all(|l| l.y < hgt * 0.3), "under it, not over it");
        // onto the top: start on the bridge, walk off the far end down the slope
        let top = arch.base + up * (hgt as f64 + 0.02);
        let (p, trace) = walk(top, ex, n(hl * 1.4));
        let over: Vec<f32> = trace.iter().filter(|l| l.x.abs() < hl * 0.3).map(|l| l.y).collect();
        assert!(!over.is_empty() && over.iter().all(|y| (*y - hgt).abs() < 0.3), "stayed on the bridge: {over:?}");
        let l = arch.local(p.pos);
        assert!(l.x > hl * 0.9, "walked down the end: at {l:?}");
        assert!(p.pos.length() - ground_at(p.pos) < 1.0, "back on the ground");
        // and climbs back up the end onto the bridge from the ground
        let (_, tr) = walk(p.pos, -ex, n(p.pos.distance(arch.base) as f32 * 1.5));
        assert!(tr.iter().any(|l| l.x.abs() < 1.0 && (l.y - hgt).abs() < 0.3), "climbed back onto the bridge");
    }

    /// A level, dry place on the test planet and a direction along the ground there.
    fn level_place(body: &crate::procgen::BodyData) -> (DVec3, DVec3) {
        let place = |d: DVec3| {
            let ex = d.any_orthonormal_vector();
            let hs: Vec<f32> = (-6..=6).map(|i| body.height_dir((d * R + ex * (i as f64 * 9.0)).normalize(), crate::procgen::Stamps::none())).collect();
            let (lo, hi) = hs.iter().fold((f32::MAX, f32::MIN), |(a, b), h| (a.min(*h), b.max(*h)));
            (lo > body.sea_level + 5.0 && hi - lo < 2.0).then_some((d, ex))
        };
        (0..20000)
            .map(|i| DVec3::new(1.0, (i as f64 * 0.37).sin() * 0.5, (i as f64 * 0.71).cos() * 0.5).normalize())
            .find_map(place)
            .expect("a level place on the test planet")
    }

    /// A fallen sea block collides as it is drawn: a walker cannot walk into it, stands on its top and walks off it.
    #[test]
    fn walkers_stop_at_and_stand_on_fallen_blocks() {
        let body = terra();
        let (dir, ex) = level_place(&body);
        let up = dir;
        let ez = ex.cross(up);
        let h0 = body.height_dir(dir, crate::procgen::Stamps::none()) as f64;
        let half = glam::Vec3::new(1.6, 1.4, 1.3);
        let blk = crate::seastacks::Block { centre: dir * (R + h0 + 0.9), ex, up, ez, half, above: 1.0, variant: 1, tint: [1.0; 3], temp: 0.5 };
        let blocks = [blk];
        let e = Env { blocks: &blocks, ..env() };
        let ground_at = |p: DVec3| body.height_dir(p.normalize(), crate::procgen::Stamps::none()) as f64 + R;
        let local = |p: DVec3| {
            let d = p - blk.centre;
            glam::Vec3::new(d.dot(ex) as f32, d.dot(up) as f32, d.dot(ez) as f32)
        };
        let walk = |start: DVec3, heading: DVec3, steps: usize| {
            let mut p = player_at(start.normalize(), 0.0);
            p.pos = start;
            p.heading = heading;
            p.reorient();
            let mut trace = vec![];
            for _ in 0..steps {
                p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
                trace.push(local(p.pos));
            }
            (p, trace)
        };
        // the block's top over its middle, as drawn (the planes the mesh is cut by)
        let planes = crate::seastacks::block_planes(1);
        let top_y = planes.iter().filter(|(n, _)| n.y > 1e-3).map(|(n, d)| d / n.y).fold(f32::MAX, f32::min) * half.y;
        assert!(top_y + 0.9 > 1.5, "a block taller than a step: {top_y}");
        // walking into it: stopped at its side, never inside it
        let s = dir * R - ex * 12.0;
        let s = s.normalize() * ground_at(s);
        // (it may slide round a slanting face, as off a real rock, but its body never enters the rock: the walker's
        // middle line from a step over its feet to its head stays a radius out of every point of the block)
        let inside = |q: glam::Vec3| planes.iter().all(|(n, d)| (*n / half).dot(q) / (*n / half).length() < d / (*n / half).length() - 0.2);
        let (p, tr) = walk(s, ex, (20.0 / 1.4 / DT as f64) as usize);
        assert!(tr.iter().all(|q| (0..4).all(|k| !inside(*q + glam::Vec3::Y * (0.7 + 0.3 * k as f32)))), "never walked into it");
        let passed = tr.iter().filter(|q| q.x.abs() < 0.3).map(|q| q.z.abs()).fold(f32::MAX, f32::min);
        assert!(passed > half.z * 0.6, "went round it, not through it: {passed}");
        assert!(p.pos.length() - ground_at(p.pos) < 0.2, "on the ground");
        // standing on its top: stays there, then walks off and down to the ground
        let start = blk.centre + up * (top_y as f64 + 0.03);
        let (p, tr) = walk(start, ez, (6.0 / 1.4 / DT as f64) as usize);
        let on: Vec<f32> = tr.iter().filter(|q| q.x.abs() < 0.3 && q.z.abs() < 0.3).map(|q| q.y).collect();
        assert!(!on.is_empty() && on.iter().all(|y| (*y - top_y).abs() < 0.15), "stood on the top: {on:?} vs {top_y}");
        assert!(local(p.pos).z > half.z, "walked off it");
        assert!(p.pos.length() - ground_at(p.pos) < 0.3, "and down to the ground");
    }

    /// A sea arch collides as it is drawn: a walker passes through its opening and stands on its worn, stepped top.
    #[test]
    fn walkers_pass_through_and_stand_on_a_sea_arch() {
        let body = terra();
        let (dir, ex) = level_place(&body);
        let up = dir;
        let ez = ex.cross(up);
        let h0 = body.height_dir(dir, crate::procgen::Stamps::none()) as f64;
        let arch = crate::arches::Arch { base: dir * (R + h0 - 0.3), ex, up, ez, span: 18.0, variant: 6, sea: true, tint: [1.0; 3] };
        let (hl, hgt, t) = arch.dims();
        let arches = [arch];
        let e = Env { arches: &arches, ..env() };
        let ground_at = |p: DVec3| body.height_dir(p.normalize(), crate::procgen::Stamps::none()) as f64 + R;
        let walk = |start: DVec3, heading: DVec3, steps: usize| {
            let mut p = player_at(start.normalize(), 0.0);
            p.pos = start;
            p.heading = heading;
            p.reorient();
            let mut trace = vec![];
            for _ in 0..steps {
                p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
                trace.push(arch.local(p.pos));
            }
            (p, trace)
        };
        // through the opening, across the fin, on the ground all the way
        let s = dir * R - ez * 15.0;
        let s = s.normalize() * ground_at(s);
        let (p, tr) = walk(s, ez, (30.0 / 1.4 / DT as f64) as usize);
        assert!(arch.local(p.pos).z > 10.0, "walked through the opening: at {:?}", arch.local(p.pos));
        assert!(tr.iter().all(|l| l.y < hgt * 0.3), "under it, not over it");
        // into a pier beside the opening: stopped at its wall as drawn, not inside the rock
        let s = arch.shape();
        let xp = (s.a + (s.flat - s.a) * 0.5) * hl;
        let st = dir * R + ex * xp as f64 - ez * 15.0;
        let st = st.normalize() * ground_at(st);
        let (p, _) = walk(st, ez, (30.0 / 1.4 / DT as f64) as usize);
        let l = arch.local(p.pos);
        let wall = crate::arches::prof(6, true).half_w(xp / hl, (l.y + 1.0) / hgt, -1.0) * t;
        assert!(l.z < 0.0 && (l.z + wall).abs() < 0.8, "stopped at the pier's wall ({wall} m out): at {l:?}");
        // on the top: a walker set down anywhere along it stands on the drawn steps
        let pr = crate::arches::prof(6, true);
        for i in 0..9 {
            let x = -0.7 + 1.4 * i as f32 / 8.0;
            let yt = pr.top(x, 0.0).0 * hgt;
            let st = arch.base + ex * (x * hl) as f64 + up * (yt as f64 + 0.03);
            let mut pl = player_at(st.normalize(), 0.0);
            pl.pos = st;
            for _ in 0..30 {
                pl.update(DT, Input::default(), &e);
            }
            let l = arch.local(pl.pos);
            assert!((l.y - yt).abs() < 0.12 && pl.on_ground, "x {x}: stands at {} on the top drawn at {yt}", l.y);
        }
    }

    #[test]
    fn gravity_comes_from_mass_and_distance() {
        let e = env();
        let mut p = player_at(DVec3::X, 0.0);
        assert!((p.acceleration(&e).length() - 9.81).abs() < 1e-9);
        assert!(p.acceleration(&e).normalize().dot(DVec3::X) < -0.999_999);
        p.pos = DVec3::X * (2.0 * R);
        assert!((p.acceleration(&e).length() - 9.81 / 4.0).abs() < 1e-9, "twice as far, a quarter of the pull");
        // the gravity setting scales it, the tide of a neighbour adds to it
        let half = Env { gravity_scale: 0.5, ..env() };
        assert!((p.acceleration(&half).length() - 9.81 / 8.0).abs() < 1e-9);
        let pulled = Env { tide: DVec3::X * 0.5, ..env() };
        assert!((p.acceleration(&pulled).dot(DVec3::X) - (0.5 - 9.81 / 4.0)).abs() < 1e-9);
        // a falling walker speeds up at g (times the walk multiplier) until the air stops that
        let site = shore(4.0).0;
        let mut p = player_at(site, 6000.0);
        p.gravity_mult = 1.0;
        let vacuum = Env::simple(terra(), crate::procgen::Stamps::none(), GM);
        for _ in 0..120 {
            p.update(DT, Input::default(), &vacuum);
        }
        let g_there = GM / (R + 6000.0f64).powi(2);
        assert!((-p.vel.dot(p.up) - g_there * 2.0).abs() < 0.05, "2 s of free fall: {}", p.vel.dot(p.up));
        let mut p = player_at(site, 6000.0);
        p.gravity_mult = 1.0;
        let mut v = 0.0;
        for _ in 0..(40.0 / DT) as usize {
            p.update(DT, Input::default(), &e);
            v = -p.vel.dot(p.up);
        }
        let rho = physics::air_density(physics::AIR_DENSITY, alt(&p));
        let terminal = physics::terminal_velocity(75.0, GM / p.pos.length_squared(), rho, 1.0, AIR_DRAG_AREA);
        assert!(alt(&p) > 2000.0 && (v - terminal).abs() < terminal * 0.03 && terminal > 40.0 && terminal < 75.0, "falling at {v}, terminal {terminal}");
        // without air drag there is no such limit
        let mut p = player_at(site, 6000.0);
        let nodrag = Env { air_drag: false, ..env() };
        for _ in 0..(8.0 / DT) as usize {
            p.update(DT, Input::default(), &nodrag);
        }
        assert!(-p.vel.dot(p.up) > 150.0);
    }

    #[test]
    fn an_orbit_takes_the_kepler_period_and_keeps_its_energy() {
        // a planet that turns once in two hours, so the turning frame matters
        let spin = DVec3::Y * (std::f64::consts::TAU / 7200.0);
        let e = Env { spin, ..Env::simple(terra(), crate::procgen::Stamps::none(), GM) };
        let r = R + 80_000.0;
        let v_circ = (GM / r).sqrt();
        let period = std::f64::consts::TAU * (r * r * r / GM).sqrt();
        assert!((period / 60.0 - 26.4).abs() < 0.1 && (v_circ - 1585.0).abs() < 2.0);
        // start over the equator heading north-east, so the orbit is inclined to the spin
        let mut p = Player::new(DVec3::X * r);
        p.mode = Mode::Orbit;
        let dir = (DVec3::Y + DVec3::NEG_Z).normalize();
        p.vel = dir * v_circ - spin.cross(p.pos);
        let dt = 0.05f32;
        let inertial = |p: &Player, t: f64| {
            // undo the planet's turn to see the orbit from outside
            let q = glam::DQuat::from_rotation_y(spin.y * t);
            (q * p.pos, q * (p.vel + spin.cross(p.pos)))
        };
        let energy = |x: DVec3, v: DVec3| 0.5 * v.length_squared() - GM / x.length();
        let (x0, v0) = inertial(&p, 0.0);
        let (e0, h0) = (energy(x0, v0), x0.cross(v0));
        assert!((e0 + GM / (2.0 * r)).abs() < 1e-6 * e0.abs());
        let laps = 10;
        let steps_per_lap = (period / dt as f64).round() as usize;
        let mut t = 0.0;
        for lap in 1..=laps {
            for _ in 0..steps_per_lap {
                p.update(dt, Input::default(), &e);
                t += dt as f64;
            }
            assert_eq!(p.mode, Mode::Orbit, "still in orbit after lap {lap}");
            let (x, v) = inertial(&p, t);
            assert!((energy(x, v) - e0).abs() < 2e-4 * e0.abs(), "lap {lap}: energy drifted by {}", (energy(x, v) - e0) / e0);
            assert!((x.cross(v) - h0).length() < 2e-4 * h0.length(), "lap {lap}: angular momentum");
            assert!((x.length() - r).abs() < 0.002 * r, "lap {lap}: radius {}", x.length());
            // back over the starting point after each Kepler period (seen from outside)
            let off = (x - x0).length() / r;
            assert!(off < 0.004 * lap as f64, "lap {lap}: {off} rad from the start");
        }
        // seen from the turning ground it did not come back to the same place: the planet turned under it
        assert!((p.pos - DVec3::X * r).length() > 0.1 * r);
        // an eccentric orbit: the swing between low and high point matches the vis-viva equation
        let mut p = Player::new(DVec3::X * r);
        p.mode = Mode::Orbit;
        let still = Env::simple(terra(), crate::procgen::Stamps::none(), GM);
        p.vel = DVec3::NEG_Z * v_circ * 1.2;
        let a = 1.0 / (2.0 / r - (v_circ * 1.2).powi(2) / GM);
        let (mut rmax, mut steps) = (0.0f64, 0);
        let t_ecc = std::f64::consts::TAU * (a * a * a / GM).sqrt();
        while (steps as f64) * 0.05 < t_ecc {
            p.update(0.05, Input::default(), &still);
            rmax = rmax.max(p.pos.length());
            steps += 1;
        }
        assert!((rmax - (2.0 * a - r)).abs() < 0.002 * a, "apoapsis {rmax} vs {}", 2.0 * a - r);
        assert!((p.pos - DVec3::X * r).length() < 0.01 * r, "closed ellipse");
        let _ = G_CONST;
    }

    #[test]
    fn low_orbit_decays_in_the_air() {
        let e = env();
        let r = R + 30_000.0;
        let mut p = Player::new(DVec3::X * r);
        p.mode = Mode::Orbit;
        p.vel = DVec3::NEG_Z * (GM / r).sqrt();
        let mut t = 0.0;
        while p.mode == Mode::Orbit && t < 3600.0 {
            p.update(0.05, Input::default(), &e);
            t += 0.05;
        }
        assert_eq!(p.mode, Mode::Walk, "air drag at 30 km brings an orbit down");
        assert!(p.on_ground);
    }

    #[test]
    fn floats_at_the_surface_with_the_eyes_above_water() {
        let (water, _, _) = shore(6.0);
        let sea = terra().sea_level as f64;
        // dropped in from just above the surface
        let mut p = player_at(water, sea + 0.5);
        run(&mut p, Input::default(), 6.0, |_| {});
        assert!(p.in_water && p.swimming && !p.head_under_water && !p.on_ground, "should be floating");
        assert!(p.eye_depth < -0.15 && p.eye_depth > -0.45, "eyes {} m above the water", -p.eye_depth);
        assert!((p.water_depth as f64 - (p.eye_height as f64 - 0.27)).abs() < 0.05);
        assert!(p.vel.length() < 0.05, "at rest, not bobbing: {}", p.vel.length());
        // swimming along the surface is slower than walking, and running does not change that much
        let from = p.pos;
        run(&mut p, Input { forward: 1.0, run: true, ..Default::default() }, 5.0, |q| assert!(!q.head_under_water));
        let speed = (p.pos - from).length() / 5.0;
        assert!(speed > 1.5 && speed < p.walk_speed as f64, "swam at {speed} m/s");
    }

    #[test]
    fn dives_swims_under_water_and_comes_back_up() {
        let (water, _, _) = shore(9.0);
        let sea = terra().sea_level as f64;
        let bed = terra().height_dir(water, crate::procgen::Stamps::none()) as f64;
        let mut p = player_at(water, sea - 1.4);
        run(&mut p, Input::default(), 2.0, |_| {});
        assert!(!p.head_under_water);
        // crouch dives
        run(&mut p, Input { crouch: true, ..Default::default() }, 2.5, |_| {});
        assert!(p.head_under_water && p.eye_depth > 2.0 && p.swimming, "dived to {}", p.eye_depth);
        let deep = p.eye_depth;
        // under water the keys follow the view: level swimming holds depth, at swimming speed
        let from = p.pos;
        let mut top = 0.0f64;
        run(&mut p, Input { forward: 1.0, run: true, ..Default::default() }, 3.0, |q| top = top.max(q.vel.length()));
        assert!(p.head_under_water && top < p.walk_speed as f64, "under water at {top} m/s, walking is {}", p.walk_speed);
        assert!((p.pos - from).length() > 4.0, "but it does move");
        assert!((p.eye_depth - deep).abs() < 1.5);
        // looking down and swimming goes down, to the bed and not through it
        p.pitch = -1.2;
        run(&mut p, Input { forward: 1.0, ..Default::default() }, 12.0, |_| {});
        let here = terra().height_dir(p.pos.normalize(), crate::procgen::Stamps::none()) as f64;
        assert!(alt(&p) - here < 0.3 && p.head_under_water && here < sea - 4.0, "should be at the bed: {} above it (bed {} under the surface)", alt(&p) - here, sea - here);
        // letting go: buoyancy brings the swimmer back to the surface
        p.pitch = 0.0;
        let mut t_up = None;
        let mut t = 0.0;
        run(&mut p, Input::default(), 90.0, |q| {
            t += DT;
            if !q.head_under_water && t_up.is_none() {
                t_up = Some(t);
            }
        });
        assert!(t_up.is_some() && !p.head_under_water && p.swimming, "floated back up");
        assert!(t_up.unwrap() > 3.0, "slowly: took {:?} s", t_up);
        // and jump swims up fast
        run(&mut p, Input { crouch: true, ..Default::default() }, 3.0, |_| {});
        assert!(p.eye_depth > 3.0);
        let mut t_up = None;
        let mut t = 0.0;
        run(&mut p, Input { jump: true, ..Default::default() }, 8.0, |q| {
            t += DT;
            if !q.head_under_water && t_up.is_none() {
                t_up = Some(t);
            }
        });
        assert!(t_up.is_some_and(|t| t < 4.0) && !p.head_under_water, "surfaced with jump in {:?} s", t_up);
        let _ = bed;
        // a fall from 40 m goes under, stops well above a deep bed and comes back up
        let mut p = player_at(water, sea + 40.0);
        let mut deepest = 0.0f32;
        run(&mut p, Input::default(), 12.0, |q| deepest = deepest.max(q.eye_depth));
        assert!(deepest > 0.3 && deepest < 6.0 && !p.head_under_water && p.swimming, "plunged {deepest} m");
    }

    #[test]
    fn swims_to_the_beach_and_walks_out() {
        let (water, to_land, dist) = shore(6.0);
        let sea = terra().sea_level as f64;
        let mut p = player_at(water, sea - 1.4);
        p.heading = to_land;
        p.reorient();
        run(&mut p, Input::default(), 1.0, |_| {});
        assert!(p.swimming);
        // hold forward: swim in, find the bed, wade, walk up the beach
        let (mut waded, mut t, mut out_at) = (false, 0.0, None);
        run(&mut p, Input { forward: 1.0, ..Default::default() }, (dist as f32 / 2.2 + 60.0).min(400.0), |q| {
            t += DT;
            waded |= q.on_ground && q.in_water && !q.swimming;
            if out_at.is_none() && !q.in_water && q.on_ground && q.water_depth == 0.0 {
                out_at = Some(t);
            }
        });
        assert!(waded, "should have waded through the shallows");
        assert!(out_at.is_some(), "should have walked out; ended {} m from the water line, depth {}", alt(&p) - sea, p.water_depth);
        assert!(p.on_ground && !p.in_water && !p.swimming && !p.head_under_water && alt(&p) > sea, "on the beach at {}", alt(&p) - sea);
        // on land it walks at walking speed again
        let from = p.pos;
        run(&mut p, Input { forward: 1.0, ..Default::default() }, 1.0, |_| {});
        assert!((p.pos - from).length() > 2.5);
        // and back in: walking into the sea ends up swimming, not walking on the bottom
        p.heading = -p.heading;
        p.reorient();
        run(&mut p, Input { forward: 1.0, ..Default::default() }, 120.0, |_| {});
        assert!(p.swimming && !p.head_under_water && !p.on_ground, "walked in and floats: depth {}", p.water_depth);
    }

    #[test]
    fn the_camera_can_fly_under_water_but_not_under_ground() {
        let (water, _, _) = shore(9.0);
        let sea = terra().sea_level as f64;
        let mut p = player_at(water, sea + 5.0);
        p.mode = Mode::Fly;
        run(&mut p, Input { up: -1.0, ..Default::default() }, 6.0, |_| {});
        assert!(p.head_under_water && p.eye_depth > 3.0 && !p.swimming, "flew down to {}", p.eye_depth);
        // dry land has no water state
        let land = shore(6.0);
        let dry = (land.0 + land.1 * ((land.2 + 30.0) / R)).normalize();
        let h = terra().height_dir(dry, crate::procgen::Stamps::none()) as f64;
        if h > sea {
            let mut q = player_at(dry, h);
            run(&mut q, Input::default(), 0.5, |_| {});
            assert!(!q.in_water && !q.head_under_water && q.water_depth == 0.0 && q.eye_depth < -1.0e8);
        }
    }
    #[test]
    fn far_from_a_body_the_flyer_is_free_of_its_spin_and_horizon() {
        let spin = DVec3::Y * 1.0e-3;
        let e = Env { spin, ..Env::simple(terra(), crate::procgen::Stamps::none(), GM) };
        // near the ground a flyer turns with the body and "up" is away from its centre
        let mut low = player_at(DVec3::X, 500.0);
        low.mode = Mode::Fly;
        let at = low.pos;
        for _ in 0..600 {
            low.update(1.0 / 60.0, Input::default(), &e);
        }
        assert!(low.free == 0.0 && (low.pos - at).length() < 1e-6 && (low.up - low.pos.normalize()).length() < 1e-9);
        // two radii out it stays where it is as seen from outside, and keeps its own "up"
        let mut far = player_at(DVec3::X, 2.0 * R);
        far.mode = Mode::Fly;
        far.update(1.0 / 60.0, Input::default(), &e);
        assert_eq!(far.free, 1.0);
        far.up = DVec3::new(0.6, 0.0, 0.8);
        far.reorient();
        let (p0, u0, mut angle) = (far.pos, far.up, 0.0);
        for _ in 0..600 {
            far.update(1.0 / 60.0, Input::default(), &e);
            angle += 1.0e-3 / 60.0;
        }
        // undo the turn of the body's frame to compare in the outside frame
        let out = glam::DQuat::from_axis_angle(DVec3::Y, angle);
        assert!((out * far.pos - p0).length() < 1.0, "drifted {} m", (out * far.pos - p0).length());
        assert!((out * far.up - u0).length() < 1e-6, "up turned with the body");
        assert!((far.up - far.pos.normalize()).length() > 0.1, "up snapped back to the body");
    }

    fn with_motor(mut p: Player) -> Player {
        p.motor = Some(crate::character::motor::Motor::new(crate::character::motor::Tuning::default()));
        p
    }

    /// Third person: the motor walks at its pace on level ground, jumps (and lands), and keeps the feet on the
    /// ground walking down a slope (no bouncing).
    #[test]
    fn third_person_motor_walks_jumps_and_lands() {
        let body = terra();
        let (dir, ex) = level_place(body);
        let e = env();
        let mut p = with_motor(player_at(dir, body.height_dir(dir, crate::stamp_grid::Stamps::none()) as f64 + 0.02));
        p.heading = ex;
        p.reorient();
        for _ in 0..30 {
            p.update(DT, Input::default(), &e);
        }
        assert!(p.on_ground);
        let run = p.motor.as_ref().unwrap().tuning.run;
        for _ in 0..90 {
            p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
        }
        let speed = (p.vel - p.up * p.vel.dot(p.up)).length();
        assert!((speed - run).abs() < 0.3, "runs at the motor's pace: {speed} vs {run}");
        assert!(p.on_ground);
        // sprint
        for _ in 0..90 {
            p.update(DT, Input { forward: 1.0, sprint: true, ..Default::default() }, &e);
        }
        let speed = (p.vel - p.up * p.vel.dot(p.up)).length();
        assert!(speed > run + 1.5, "sprints: {speed}");
        // jump: up, then down again with a landing
        p.update(DT, Input { jump: true, ..Default::default() }, &e);
        assert!(!p.on_ground && p.vel.dot(p.up) > 3.0, "jumped");
        let mut landed = false;
        for _ in 0..120 {
            p.update(DT, Input::default(), &e);
            landed |= p.motor.as_ref().unwrap().landed.is_some();
        }
        assert!(landed && p.on_ground, "landed");
        // standing still: the motor stops the character
        for _ in 0..60 {
            p.update(DT, Input::default(), &e);
        }
        assert!((p.vel - p.up * p.vel.dot(p.up)).length() < 1e-6, "stopped");
    }

    /// Third person: a stair-sized ledge of rock is stepped onto; a tall one stops the walker.
    #[test]
    fn third_person_steps_up_low_ledges() {
        let body = terra();
        let (dir, ex) = level_place(body);
        let up = dir;
        let ez = ex.cross(up);
        let h0 = body.height_dir(dir, crate::stamp_grid::Stamps::none()) as f64;
        let half = glam::Vec3::new(1.6, 1.4, 1.3);
        let planes = crate::seastacks::block_planes(1);
        let top_y = (planes.iter().filter(|(n, _)| n.y > 1e-3).map(|(n, d)| d / n.y).fold(f32::MAX, f32::min) * half.y) as f64;
        let attempt = |rise: f64, motor: bool| {
            let blk = crate::seastacks::Block { centre: dir * (R + h0 + rise - top_y), ex, up, ez, half, above: 1.0, variant: 1, tint: [1.0; 3], temp: 0.5 };
            let blocks = [blk];
            let e = Env { blocks: &blocks, ..env() };
            let s = dir * R - ex * 6.0;
            let s = s.normalize() * (body.height_dir(s.normalize(), crate::stamp_grid::Stamps::none()) as f64 + R);
            let mut p = player_at(s.normalize(), 0.0);
            p.pos = s;
            if motor {
                p = with_motor(p);
            }
            p.heading = ex;
            p.reorient();
            let mut best: f64 = f64::MIN;
            for _ in 0..240 {
                p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
                let d = p.pos - blk.centre;
                if d.dot(ex).abs() < 0.4 && d.dot(ez).abs() < 0.4 {
                    best = best.max(d.dot(up) - top_y);
                }
            }
            best
        };
        // (rocks leave the lowest 0.6 m of the walker free, arches.rs and seastacks.rs STEP: stairs-sized ledges are
        // walked onto in both views)
        let on = attempt(0.35, true);
        assert!(on > -0.05, "stepped onto a 35 cm ledge and crossed its middle: {on}");
        let tall = attempt(0.7, true);
        assert!(tall == f64::MIN, "a 70 cm ledge is not stepped onto: {tall}");
    }

    // ---------------------------------------------------------- things to stand on, climb onto and swim to

    fn thing(id: u32, mesh: &str, scale: [f32; 3], at: DVec3, vel: DVec3) -> Thing {
        let up = at.normalize();
        let ex = up.any_orthonormal_vector();
        let axes = glam::DMat3::from_cols(ex, up, ex.cross(up));
        let e = crate::scene::Entity { mesh: mesh.into(), scale, ..Default::default() };
        Thing { id, solid: Solid::from_entity(&e, at, axes)[0].clone(), vel, spin: DVec3::ZERO, com: at, firm: 1.0 }
    }

    /// A walker steps onto a low slab, is stopped by a wall, jumps onto a crate, and walks round a post as round.
    #[test]
    fn walkers_use_the_real_shapes_of_entities() {
        let body = terra();
        let (dir, ex) = level_place(body);
        let top = |d: DVec3| body.height_dir(d, Stamps::none()) as f64 + R;
        let g = top(dir);
        for motor in [false, true] {
            let walk = |things: &[Thing], start: DVec3, seconds: f64, jump: bool| {
                let e = Env { things, ..env() };
                let mut p = player_at(start.normalize(), 0.0);
                p.pos = start.normalize() * (top(start.normalize()) + 0.02);
                if motor {
                    p = with_motor(p);
                }
                p.heading = ex;
                p.reorient();
                let mut trace = vec![];
                for _ in 0..(seconds / DT as f64) as usize {
                    p.update(DT, Input { forward: 1.0, jump, ..Default::default() }, &e);
                    trace.push(((p.pos - dir * R).dot(ex), p.pos.length() - g));
                }
                (p, trace)
            };
            let start = dir * g - ex * 6.0;
            // a slab 30 cm high and 4 m long: over it, on its top
            let slab = [thing(7, "cube", [4.0, 0.6, 8.0], dir * g, DVec3::ZERO)];
            // (its long side may lie along the way or across it; both are walked over)
            let (p, tr) = walk(&slab, start, 4.0, false);
            let on: Vec<f64> = tr.iter().filter(|t| t.0.abs() < 1.0).map(|t| t.1).collect();
            assert!(!on.is_empty() && on.iter().all(|h| (h - 0.3).abs() < 0.12), "motor {motor}: over the slab at {on:?}");
            assert!((p.pos - dir * R).dot(ex) > 4.0, "and on");
            // a wall 3 m high: not through it, and nobody ends on its top
            let wall = [thing(8, "cube", [0.4, 6.0, 0.4], dir * g, DVec3::ZERO), thing(9, "cube", [12.0, 6.0, 12.0], dir * g + ex * 7.0, DVec3::ZERO)];
            let (p, tr) = walk(&wall, start, 4.0, false);
            let far = tr.iter().map(|t| t.0).fold(f64::MIN, f64::max);
            assert!(far < 1.2 && p.pos.length() - g < 1.0, "motor {motor}: stopped at the wall, not in it: {far}");
            // a crate 90 cm high: too high to step on, low enough to jump on
            let crat = [thing(10, "cube", [3.0, 1.8, 3.0], dir * g, DVec3::ZERO)];
            let (_, tr) = walk(&crat, start, 3.0, false);
            assert!(tr.iter().all(|t| t.1 < 0.6), "motor {motor}: not climbed by walking");
            let (_, tr) = walk(&crat, start, 3.0, true);
            assert!(tr.iter().any(|t| (t.1 - 0.9).abs() < 0.05), "motor {motor}: jumped onto it");
        }
    }

    /// Doorways are as wide as they look, stairs and ramps lead to the next floor, and a ceiling is no wall.
    #[test]
    fn houses_are_walked_through_by_door_stairs_and_ramp() {
        let body = terra();
        let (dir, ex) = level_place(body);
        let ez = dir.cross(ex);
        let g = body.height_dir(dir, Stamps::none()) as f64 + R;
        // boxes at (along the walk, up, across), turned about `up` by `yaw` and leaning along the walk by `lean`
        let bx = |id: u32, at: [f64; 3], size: [f32; 3], yaw: f64, lean: f64| {
            let c = dir * (g + at[1]) + ex * at[0] + ez * at[2];
            let axes = glam::DMat3::from_cols(ex, dir, ex.cross(dir)) * glam::DMat3::from_rotation_y(yaw) * glam::DMat3::from_rotation_z(lean);
            let e = crate::scene::Entity { mesh: "cube".into(), scale: size, ..Default::default() };
            Thing { id, solid: Solid::from_entity(&e, c, axes)[0].clone(), vel: DVec3::ZERO, spin: DVec3::ZERO, com: c, firm: 1.0 }
        };
        for motor in [false, true] {
            let walk = |things: &[Thing], side: f64, seconds: f64| {
                let e = Env { things, ..env() };
                let start = (dir * g - ex * 3.0 + ez * side).normalize();
                let mut p = player_at(start, 0.0);
                p.pos = start * (body.height_dir(start, Stamps::none()) as f64 + R + 0.02);
                if motor {
                    p = with_motor(p);
                }
                p.heading = ex;
                p.reorient();
                for _ in 0..(seconds / DT as f64) as usize {
                    p.update(DT, Input { forward: 1.0, ..Default::default() }, &e);
                    if p.pos.dot(ex) > 6.5 {
                        break;
                    }
                }
                (p.pos.dot(ex), p.pos.length() - g)
            };
            // two runs of wall with a 0.9 m doorway between them and a lintel over it
            let wall = [bx(1, [0.0, 1.3, -3.45], [0.2, 2.6, 6.0], 0.0, 0.0), bx(2, [0.0, 1.3, 3.45], [0.2, 2.6, 6.0], 0.0, 0.0), bx(3, [0.0, 2.35, 0.0], [0.2, 0.5, 0.9], 0.0, 0.0)];
            let (x, _) = walk(&wall, 2.0, 4.0);
            assert!((-0.6..-0.3).contains(&x), "motor {motor}: stopped at the face of the wall: {x}");
            for side in [0.0, 0.15] {
                let (x, _) = walk(&wall, side, 5.0);
                assert!(x > 2.0, "motor {motor}: through the doorway {side} m off its middle: {x}");
            }
            // 14 treads up to a floor slab at 2.6 m, and the same rise as a ramp
            let slab = bx(50, [7.7, 2.55, 0.0], [8.0, 0.1, 6.0], 0.0, 0.0);
            let mut stairs: Vec<Thing> = (0..14).map(|i| bx(10 + i, [0.28 * i as f64, 0.186 * (i as f64 + 0.5), 0.0], [0.3, 0.186, 1.4], 0.0, 0.0)).collect();
            stairs.push(slab.clone());
            let (x, y) = walk(&stairs, 0.0, 12.0);
            assert!((y - 2.6).abs() < 0.08 && x > 5.0, "motor {motor}: up the stairs: {x} {y}");
            let (rise, run) = (2.6f64, 4.2f64);
            let ramp = [bx(60, [run * 0.5 - 0.3, rise * 0.5 - 0.05, 0.0], [rise.hypot(run) as f32, 0.06, 1.4], 0.0, (rise / run).atan()), slab.clone()];
            let (x, y) = walk(&ramp, 0.0, 12.0);
            assert!((y - 2.6).abs() < 0.08 && x > 5.0, "motor {motor}: up the ramp: {x} {y}");
        }
    }

    /// What one stands on carries one along, and jumping off keeps its speed.
    #[test]
    fn a_moving_deck_carries_whoever_stands_on_it() {
        let body = terra();
        let (dir, ex) = level_place(body);
        let g = body.height_dir(dir, Stamps::none()) as f64 + R;
        let v = ex * 3.0;
        let mut at = dir * (g + 4.0);
        let mut p = player_at(dir, 0.0);
        p.pos = at + dir * 0.26;
        for _ in 0..120 {
            let deck = [thing(5, "cube", [5.0, 0.5, 5.0], at, v)];
            p.update(DT, Input::default(), &Env { things: &deck, ..env() });
            at += v * DT as f64;
        }
        assert_eq!(p.standing_on, Some(5));
        let off = p.pos - at;
        assert!((off - dir * off.dot(dir)).length() < 0.3 && p.vel.length() < 0.2, "rides along: {} from the middle, {}", (off - dir * off.dot(dir)).length(), p.vel);
        // up it goes with the deck's speed
        p.update(DT, Input { jump: true, ..Default::default() }, &Env { things: &[thing(5, "cube", [5.0, 0.5, 5.0], at, v)], ..env() });
        p.update(DT, Input::default(), &env());
        p.update(DT, Input::default(), &env());
        assert!((p.vel.dot(ex) - 3.0).abs() < 0.5 && p.standing_on.is_none(), "keeps the way it had: {}", p.vel.dot(ex));
    }

    /// Swimming is a push against a drag: way is gathered in about a second, the swimmer glides on after the last
    /// stroke, sideways is slower, and a current carries everyone.
    #[test]
    fn a_swimmer_gathers_way_glides_and_drifts() {
        let (water, to_land, _) = shore(9.0);
        let sea = terra().sea_level as f64;
        let mut p = player_at(water, sea - 1.45);
        p.heading = -to_land;
        p.reorient();
        run(&mut p, Input::default(), 1.0, |_| {});
        let speed = |p: &Player| (p.vel - p.up * p.vel.dot(p.up)).length();
        run(&mut p, Input { forward: 1.0, ..Default::default() }, 0.2, |_| {});
        let early = speed(&p);
        run(&mut p, Input { forward: 1.0, ..Default::default() }, 3.0, |_| {});
        let full = speed(&p);
        assert!(early < 0.5 * full && (full - p.swim_speed as f64).abs() < 0.3, "{early} then {full}");
        run(&mut p, Input::default(), 0.5, |_| {});
        let glide = speed(&p);
        assert!(glide > 0.15 * full && glide < 0.8 * full, "glides on at {glide}");
        run(&mut p, Input::default(), 3.0, |_| {});
        run(&mut p, Input { right: 1.0, ..Default::default() }, 3.0, |_| {});
        assert!(speed(&p) < 0.8 * full, "sideways at {}", speed(&p));
        let flow = to_land * 1.2;
        let e = Env { current: flow, ..env() };
        for _ in 0..300 {
            p.update(DT, Input::default(), &e);
        }
        assert!((p.vel - p.up * p.vel.dot(p.up) - flow).length() < 0.15, "drifts with the river: {}", p.vel);
    }

    /// In a swell the swimmer goes up and down with the water and the eyes stay above it.
    #[test]
    fn a_swimmer_rides_the_waves() {
        let (water, _, _) = shore(9.0);
        let sea = terra().sea_level as f64;
        let mut p = player_at(water, sea - 1.45);
        let (mut lo, mut hi, mut under, mut worst) = (f64::MAX, f64::MIN, 0, 0.0f32);
        let mut e = Env { wind: 1.0, ..env() };
        for i in 0..1800 {
            e.time = 50.0 + i as f64 * DT as f64;
            p.update(DT, Input::default(), &e);
            if i > 200 {
                lo = lo.min(alt(&p) - sea);
                hi = hi.max(alt(&p) - sea);
                under += p.head_under_water as i32;
                worst = worst.max(p.eye_depth);
            }
        }
        println!("rides waves of {:.2} m, eyes under for {under} of 1600 frames, by {worst:.2} m at most", hi - lo);
        assert!(hi - lo > 0.2 && under < 80, "{lo} {hi} {under}");
    }

    /// Out of deep water onto a raft: swim at it and climb; standing there the player is dry.
    #[test]
    fn a_swimmer_climbs_onto_a_raft() {
        let (water, to_land, _) = shore(9.0);
        let sea = terra().sea_level as f64;
        for motor in [false, true] {
            let mut p = player_at(water, sea - 1.45);
            if motor {
                p = with_motor(p);
            }
            p.heading = to_land;
            p.reorient();
            let at = (water * R + to_land * 5.0).normalize() * (R + sea + 0.1);
            let raft = [thing(3, "cube", [4.0, 0.6, 4.0], at, DVec3::ZERO)];
            let e = Env { things: &raft, ..env() };
            let mut up = None;
            for i in 0..600 {
                let near = (p.pos - at).dot(to_land) > -0.5;
                p.update(DT, Input { forward: if near { 0.0 } else { 1.0 }, ..Default::default() }, &e);
                if p.standing_on == Some(3) && up.is_none() {
                    up = Some(i as f32 * DT);
                }
            }
            println!("motor {motor}: on the raft after {up:?} s, {:.2} m above the sea", alt(&p) - sea);
            assert!(up.is_some() && p.standing_on == Some(3) && !p.in_water, "climbed out: {:?}, depth {}", up, p.water_depth);
            assert!((alt(&p) - sea - 0.4).abs() < 0.05);
        }
        // from below it the raft is a lid, not a door
        let mut p = player_at(water, sea - 5.0);
        let raft = [thing(3, "cube", [6.0, 0.6, 6.0], water * (R + sea + 0.1), DVec3::ZERO)];
        for _ in 0..600 {
            p.update(DT, Input { jump: true, ..Default::default() }, &Env { things: &raft, ..env() });
            assert!(alt(&p) + p.eye_height as f64 + 0.1 < sea - 0.2 + 0.1, "through the raft: {}", alt(&p) - sea);
        }
    }

    /// A river up to the hips takes a walker's feet away when it is fast, and not when it is slow.
    #[test]
    fn wading_in_a_current() {
        let (water, to_land, dist) = shore(6.0);
        let sea = terra().sea_level as f64;
        // where it is one metre deep
        let at = (0..(dist as usize + 60) * 4).map(|i| (water * R + to_land * i as f64 * 0.25).normalize()).find(|d| terra().height_dir(*d, Stamps::none()) as f64 > sea - 0.95).unwrap();
        let drift = |v: f64| {
            let side = to_land.cross(at).normalize();
            let mut p = player_at(at, terra().height_dir(at, Stamps::none()) as f64);
            for _ in 0..120 {
                p.update(DT, Input::default(), &Env { current: side * v, ..env() });
            }
            (p.pos - at * p.pos.length()).dot(side)
        };
        let (slow, fast) = (drift(0.4), drift(2.5));
        println!("in 2 s a current of 0.4 m/s moves a wader {slow:.2} m, one of 2.5 m/s {fast:.2} m");
        assert!(slow < 0.1 && fast > 1.5);
    }
}
