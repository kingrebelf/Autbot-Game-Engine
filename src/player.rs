//! First-person controller: walk / run / jump on the procedural terrain,
//! collide with trunks, rocks and entities; admin fly and noclip modes.

use crate::forest::Forest;
use crate::noise::{self, Stamp, WorldParams};
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Walk,
    Fly,
    Noclip,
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

pub struct Player {
    pub pos: Vec3, // feet
    pub vel: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub mode: Mode,
    pub on_ground: bool,
    pub walk_speed: f32,
    pub run_speed: f32,
    pub fly_speed: f32,
    pub eye_height: f32,
    pub radius: f32,
    pub jump_speed: f32,
    pub gravity: f32,
}

impl Player {
    pub fn new(pos: Vec3) -> Self {
        Player {
            pos,
            vel: Vec3::ZERO,
            yaw: 0.0,
            pitch: -0.05,
            mode: Mode::Walk,
            on_ground: false,
            walk_speed: 4.0,
            run_speed: 9.0,
            fly_speed: 40.0,
            eye_height: 1.72,
            radius: 0.35,
            jump_speed: 6.0,
            gravity: 19.6,
        }
    }

    pub fn eye(&self) -> Vec3 {
        self.pos + Vec3::Y * self.eye_height
    }

    pub fn forward(&self) -> Vec3 {
        Vec3::new(self.yaw.sin() * self.pitch.cos(), self.pitch.sin(), -self.yaw.cos() * self.pitch.cos())
    }

    pub fn look_at(&mut self, target: Vec3) {
        let d = (target - self.eye()).normalize_or_zero();
        self.pitch = d.y.asin();
        self.yaw = d.x.atan2(-d.z);
    }

    pub fn update(&mut self, dt: f32, input: Input, w: &WorldParams, stamps: &[Stamp], forest: &Forest, colliders: &[(Vec3, f32)]) {
        let flat_fwd = Vec3::new(self.yaw.sin(), 0.0, -self.yaw.cos());
        let right = Vec3::new(self.yaw.cos(), 0.0, self.yaw.sin());
        let ground = |p: Vec3| noise::terrain_height(Vec2::new(p.x, p.z), w, stamps);
        match self.mode {
            Mode::Walk => {
                let speed = if input.run { self.run_speed } else { self.walk_speed };
                let wish = (flat_fwd * input.forward + right * input.right).normalize_or_zero() * speed;
                let accel = if self.on_ground { 14.0 } else { 2.5 };
                let horiz = Vec3::new(self.vel.x, 0.0, self.vel.z);
                let new_h = horiz + (wish - horiz) * (accel * dt).min(1.0);
                self.vel.x = new_h.x;
                self.vel.z = new_h.z;
                self.vel.y -= self.gravity * dt;
                if self.on_ground && input.jump {
                    self.vel.y = self.jump_speed;
                    self.on_ground = false;
                }
                let mut p = self.pos + self.vel * dt;
                // water: swim at the surface
                let gh = ground(p);
                if p.y < w.water_level - 1.2 && gh < w.water_level - 1.2 {
                    p.y = w.water_level - 1.2;
                    self.vel.y = self.vel.y.max(0.0);
                    self.vel.x *= 0.6;
                    self.vel.z *= 0.6;
                }
                p = forest.collide(p, self.radius, self.eye_height);
                for (c, r) in colliders {
                    let d = Vec2::new(p.x - c.x, p.z - c.z);
                    let min = r + self.radius;
                    if d.length() < min && p.y < c.y + r && p.y + self.eye_height > c.y - r {
                        let push = d.normalize_or_zero() * (min - d.length());
                        p.x += push.x;
                        p.z += push.y;
                    }
                }
                let gh = ground(p);
                // steep slopes push the player back down-hill
                let n = noise::terrain_normal(Vec2::new(p.x, p.z), w, stamps, 0.5);
                if p.y <= gh + 0.05 {
                    p.y = gh;
                    if n.y < 0.62 {
                        let slide = Vec3::new(n.x, 0.0, n.z) * 6.0 * dt;
                        p += slide;
                        p.y = ground(p);
                    }
                    self.vel.y = self.vel.y.max(0.0);
                    self.on_ground = true;
                } else if self.on_ground && p.y - gh < 0.45 && self.vel.y <= 0.0 {
                    // stick to ground walking downhill
                    p.y = gh;
                } else {
                    self.on_ground = false;
                }
                self.pos = p;
            }
            Mode::Fly | Mode::Noclip => {
                let speed = self.fly_speed * if input.run { 6.0 } else { 1.0 };
                let fwd = self.forward();
                let wish = (fwd * input.forward + right * input.right + Vec3::Y * input.up).normalize_or_zero() * speed;
                self.vel = self.vel + (wish - self.vel) * (8.0 * dt).min(1.0);
                let mut p = self.pos + self.vel * dt;
                if self.mode == Mode::Fly {
                    let gh = ground(p).max(w.water_level - 1.5);
                    if p.y < gh {
                        p.y = gh;
                    }
                }
                self.pos = p;
                self.on_ground = false;
            }
        }
    }
}
