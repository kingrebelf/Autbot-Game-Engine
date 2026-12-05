//! First-person controller on a planet: walk / run / jump on the procedural
//! terrain with gravity towards the body's centre, collide with trunks, rocks
//! and entities; admin fly and noclip modes; free-fall "orbit" mode.
//!
//! The player lives in the body-fixed frame of the dominant body (f64). "Up"
//! is the direction away from the body's centre. The view direction is kept
//! as a heading vector in the local horizontal plane plus a pitch; the
//! heading is carried along as the player moves (parallel transport), so the
//! camera does not twist while walking around the globe, poles included.

use crate::forest::Forest;
use crate::procgen::{BodyData, Stamp};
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
}

/// What the player needs to know about the world this frame.
pub struct Env<'a> {
    pub body: &'a BodyData,
    pub stamps: &'a [Stamp],
    /// G * mass of the dominant body
    pub gm: f64,
    pub forest: &'a Forest,
    /// (centre in the body frame, radius)
    pub colliders: &'a [(DVec3, f32)],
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
    /// walking uses the body's gravity times this (2 = the snappy jump of the flat world on a 1 g planet)
    pub gravity_mult: f32,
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
        };
        p.reorient();
        p
    }

    /// Re-derive up from the position and keep the heading horizontal.
    pub fn reorient(&mut self) {
        if self.pos.length_squared() > 1.0 {
            self.up = self.pos.normalize();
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

    pub fn update(&mut self, dt: f32, input: Input, env: &Env) {
        self.reorient();
        let dt = dt as f64;
        let body = env.body;
        let r0 = body.radius;
        let up = self.up;
        let right = self.right();
        let ground = |p: DVec3| body.height_dir(p.normalize(), env.stamps) as f64;
        let g = env.gm / self.pos.length_squared().max(1.0);
        match self.mode {
            Mode::Walk => {
                let speed = if input.run { self.run_speed } else { self.walk_speed } as f64;
                let wish = (self.heading * input.forward as f64 + right * input.right as f64).normalize_or_zero() * speed;
                let accel = if self.on_ground { 14.0 } else { 2.5 };
                let mut vv = self.vel.dot(up);
                let horiz = self.vel - up * vv;
                let new_h = horiz + (wish - horiz) * (accel * dt).min(1.0);
                vv -= g * self.gravity_mult as f64 * dt;
                if self.on_ground && input.jump {
                    vv = self.jump_speed as f64;
                    self.on_ground = false;
                }
                self.vel = new_h + up * vv;
                let mut p = self.pos + self.vel * dt;
                // water: swim at the surface
                if body.has_water {
                    let swim = body.sea_level as f64 - 1.2;
                    if p.length() - r0 < swim && ground(p) < swim {
                        let pd = p.normalize();
                        p = pd * (r0 + swim);
                        let v = self.vel.dot(pd);
                        self.vel = (self.vel - pd * v) * 0.6 + pd * v.max(0.0);
                    }
                }
                p = env.forest.collide(p, self.radius, self.eye_height);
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
                let pd = p.normalize();
                let gh = ground(p);
                let alt = p.length() - r0;
                if alt <= gh + 0.05 {
                    p = pd * (r0 + gh);
                    // steep slopes push the player back down-hill
                    let n = body.normal_dir(pd, env.stamps, 0.5).as_dvec3();
                    let ny = n.dot(pd);
                    if ny < 0.62 {
                        p += (n - pd * ny) * 6.0 * dt;
                        p = p.normalize() * (r0 + ground(p));
                    }
                    let v = self.vel.dot(pd);
                    if v < 0.0 {
                        self.vel -= pd * v;
                    }
                    self.on_ground = true;
                } else if self.on_ground && alt - gh < 0.45 && self.vel.dot(pd) <= 0.0 {
                    // stick to ground walking downhill
                    p = pd * (r0 + gh);
                } else {
                    self.on_ground = false;
                }
                self.pos = p;
            }
            Mode::Fly | Mode::Noclip => {
                // flying speeds up with height so the same controls work from the forest floor to orbit
                let above = (self.pos.length() - r0 - ground(self.pos)).max(0.0);
                let speed = self.fly_speed as f64 * if input.run { 6.0 } else { 1.0 } * (above / 1500.0).max(1.0);
                let wish = (self.forward() * input.forward as f64 + right * input.right as f64 + up * input.up as f64).normalize_or_zero() * speed;
                self.vel += (wish - self.vel) * (8.0 * dt).min(1.0);
                let mut p = self.pos + self.vel * dt;
                if self.mode == Mode::Fly {
                    let floor = if body.has_water { ground(p).max(body.sea_level as f64 - 1.5) } else { ground(p) };
                    if p.length() - r0 < floor {
                        p = p.normalize() * (r0 + floor);
                    }
                }
                self.pos = p;
                self.on_ground = false;
            }
            Mode::Orbit => {
                let thrust = (self.forward() * input.forward as f64 + right * input.right as f64 + up * input.up as f64).normalize_or_zero() * self.fly_speed as f64 * 0.5 * if input.run { 6.0 } else { 1.0 };
                self.vel += (thrust - up * g) * dt;
                let mut p = self.pos + self.vel * dt;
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
    }
}
