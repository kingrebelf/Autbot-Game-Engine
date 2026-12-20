//! Clips made in code for the generated skeleton: idle (breathing, a slow shift of weight), walk and run. They
//! are keyed at 30 frames a second and stay in place (the character controller moves the body). Any other
//! humanoid's clips play on a generated character too, retargeted (`animation_source`).
//!
//! The rest pose is an A-pose with every bone's rest rotation the identity, so a bone's local rotation is simply
//! how it turns from where it was modelled: about +X a leg swings back (negative: forward), about Z an arm
//! comes down to the side.

use super::body::Body;
use glam::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub times: Vec<f32>,
    /// (bone, local rotation per key)
    pub rotations: Vec<(usize, Vec<Quat>)>,
    /// (bone, local translation per key)
    pub translations: Vec<(usize, Vec<Vec3>)>,
}

struct Pose {
    rot: Vec<Quat>,
    pelvis: Vec3,
}

fn bump(x: f32, c: f32, w: f32) -> f32 {
    // a wrapped bell on the unit cycle
    let mut d = (x - c).rem_euclid(1.0);
    if d > 0.5 {
        d -= 1.0;
    }
    (-(d / w).powi(2)).exp()
}

/// Gait parameters: period (s), hip swing, knee in swing, knee in stance, arm swing, elbow, lean, bob.
struct Gait {
    period: f32,
    hip: f32,
    knee_swing: f32,
    knee_stance: f32,
    arm: f32,
    elbow: f32,
    lean: f32,
    bob: f32,
    twist: f32,
}

fn gait_pose(b: &Body, g: &Gait, ph: f32, arm_down: f32, posture: f32) -> Pose {
    let n = b.bones.len();
    let mut rot = vec![Quat::IDENTITY; n];
    let id = |s: &str| b.bone(s);
    for (side, sfx, off) in [(1.0f32, "l", 0.0f32), (-1.0, "r", 0.5)] {
        let p = (ph + off).rem_euclid(1.0);
        // hip flexion: most forward at 0.25
        let f = g.hip * (TAU * p).sin() + 0.04;
        let knee = g.knee_swing * bump(p, 0.0, 0.14) + g.knee_stance * bump(p, 0.4, 0.1) + 0.05;
        let thigh_x = -f;
        let calf_x = knee;
        // the foot stays near level in stance, pushes off, toes lift in swing
        let foot_x = -(thigh_x + calf_x) * 0.85 + 0.35 * bump(p, 0.66, 0.07) - 0.25 * bump(p, 0.95, 0.12);
        let ball_x = -0.35 * bump(p, 0.66, 0.06);
        rot[id(&format!("thigh_{sfx}"))] = Quat::from_rotation_x(thigh_x) * Quat::from_rotation_z(side * 0.02);
        rot[id(&format!("calf_{sfx}"))] = Quat::from_rotation_x(calf_x);
        rot[id(&format!("foot_{sfx}"))] = Quat::from_rotation_x(foot_x);
        rot[id(&format!("ball_{sfx}"))] = Quat::from_rotation_x(ball_x);
        // the opposite arm swings with this leg
        let other = (ph + off + 0.5).rem_euclid(1.0);
        let a = g.arm * (TAU * other).sin() + 0.06;
        rot[id(&format!("upperarm_{sfx}"))] = Quat::from_rotation_z(-side * arm_down) * Quat::from_rotation_x(-a);
        rot[id(&format!("lowerarm_{sfx}"))] = Quat::from_rotation_x(-(g.elbow + 0.2 * a.max(0.0)));
        rot[id(&format!("hand_{sfx}"))] = Quat::from_rotation_x(-0.1);
        // fingers loosely curled
        for f in ["index", "middle", "ring", "pinky"] {
            for k in 1..=3 {
                rot[id(&format!("{f}_0{k}_{sfx}"))] = Quat::from_axis_angle(Vec3::X, 0.0);
            }
        }
    }
    let tw = g.twist * (TAU * ph).sin();
    rot[id("pelvis")] = Quat::from_rotation_y(tw) * Quat::from_rotation_z(0.03 * (TAU * ph).cos());
    rot[id("spine_01")] = Quat::from_rotation_x(g.lean * 0.4);
    rot[id("spine_02")] = Quat::from_rotation_y(-tw * 0.8) * Quat::from_rotation_x(g.lean * 0.3);
    rot[id("spine_03")] = Quat::from_rotation_y(-tw * 0.8) * Quat::from_rotation_x(g.lean * 0.3 + 0.01 * (TAU * ph * 2.0).sin());
    rot[id("neck_01")] = Quat::from_rotation_x(-g.lean * 0.5 - posture * 0.05);
    rot[id("head")] = Quat::from_rotation_y(tw * 0.3) * Quat::from_rotation_x(-g.lean * 0.4);
    let bob = -g.bob * (2.0 * TAU * (ph - 0.22)).cos();
    let rest = b.bones[id("pelvis")].pos;
    let pelvis = rest + Vec3::new(0.012 * (TAU * ph).sin(), bob - g.bob - g.knee_stance * 0.02, 0.0);
    Pose { rot, pelvis }
}

fn idle_pose(b: &Body, t: f32, arm_down: f32, posture: f32) -> Pose {
    let n = b.bones.len();
    let mut rot = vec![Quat::IDENTITY; n];
    let id = |s: &str| b.bone(s);
    let breath = (TAU * t / 4.0).sin();
    let sway = (TAU * t / 8.0).sin();
    for (side, sfx) in [(1.0f32, "l"), (-1.0, "r")] {
        rot[id(&format!("upperarm_{sfx}"))] = Quat::from_rotation_z(-side * (arm_down - 0.03 * breath)) * Quat::from_rotation_x(-0.06);
        rot[id(&format!("lowerarm_{sfx}"))] = Quat::from_rotation_x(-0.22);
        rot[id(&format!("clavicle_{sfx}"))] = Quat::from_rotation_z(side * 0.01 * breath);
        // weight on one leg then the other
        let w = sway * side;
        rot[id(&format!("thigh_{sfx}"))] = Quat::from_rotation_z(-0.03 * sway) * Quat::from_rotation_x(-0.02 + 0.03 * w.max(0.0));
        rot[id(&format!("calf_{sfx}"))] = Quat::from_rotation_x(0.06 * w.max(0.0));
        rot[id(&format!("foot_{sfx}"))] = Quat::from_rotation_x(-0.04 * w.max(0.0)) * Quat::from_rotation_z(0.03 * sway);
    }
    rot[id("spine_02")] = Quat::from_rotation_x(-0.012 * breath) * Quat::from_rotation_z(0.015 * sway);
    rot[id("spine_03")] = Quat::from_rotation_x(-0.015 * breath);
    rot[id("neck_01")] = Quat::from_rotation_x(0.01 * breath - posture * 0.04);
    rot[id("head")] = Quat::from_rotation_y(0.06 * (TAU * t / 8.0 + 1.0).sin()) * Quat::from_rotation_x(0.02 * (TAU * t / 4.0 + 0.5).sin());
    let rest = b.bones[id("pelvis")].pos;
    Pose { rot, pelvis: rest + Vec3::new(0.018 * sway * b.marks.height / 1.75, -0.004 - 0.003 * sway.abs(), 0.0) }
}

/// Idle, walk and run for a body (posture 0..1 slows and stoops them).
pub fn make(b: &Body, posture: f32, age: f32) -> Vec<Clip> {
    // how far the arms come down from the A-pose to hang at the sides
    let arm = (b.at("lowerarm_l") - b.at("upperarm_l")).normalize();
    let from_vertical = arm.x.atan2(-arm.y);
    let arm_down = from_vertical - 0.2;
    let elder = ((age - 60.0) / 30.0).clamp(0.0, 1.0);
    let k = 1.0 - 0.35 * elder.max(posture * 0.6);
    let walk = Gait { period: 1.08 + 0.25 * (1.0 - k), hip: 0.36 * k, knee_swing: 1.0 * k, knee_stance: 0.18, arm: 0.28 * k, elbow: 0.22, lean: 0.03 + 0.12 * posture, bob: 0.012 * k, twist: 0.07 * k };
    let run = Gait { period: 0.68, hip: 0.6 * k, knee_swing: 1.75 * k, knee_stance: 0.45, arm: 0.6 * k, elbow: 1.35, lean: 0.14 + 0.1 * posture, bob: 0.03, twist: 0.12 };
    let mut out = vec![];
    let bake = |name: &str, dur: f32, f: &dyn Fn(f32) -> Pose| -> Clip {
        let frames = (dur * 30.0).round().max(2.0) as usize;
        let times: Vec<f32> = (0..=frames).map(|i| dur * i as f32 / frames as f32).collect();
        let poses: Vec<Pose> = times.iter().map(|t| f(*t)).collect();
        let n = b.bones.len();
        let pel = b.bone("pelvis");
        let rotations = (0..n).filter(|&i| poses.iter().any(|p| p.rot[i] != Quat::IDENTITY)).map(|i| (i, poses.iter().map(|p| p.rot[i]).collect())).collect();
        Clip { name: name.into(), times, rotations, translations: vec![(pel, poses.iter().map(|p| p.pelvis).collect())] }
    };
    out.push(bake("idle", 8.0, &|t| idle_pose(b, t, arm_down, posture)));
    out.push(bake("walk", walk.period, &|t| gait_pose(b, &walk, t / walk.period, arm_down, posture)));
    out.push(bake("run", run.period, &|t| gait_pose(b, &run, t / run.period, arm_down, posture)));
    let _ = PI;
    out
}
