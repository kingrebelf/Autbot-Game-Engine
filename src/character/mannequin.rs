//! The built-in player body: a plain mannequin made in code (boxes, capsules and a sphere on a small bone
//! hierarchy), posed procedurally from the locomotion state. It stands in until a game sets its own model
//! with `set_player_character` (and until the Character Studio makes proper ones).
//!
//! Proportions are for a person 1.8 m tall whose eyes are at 1.72 m, standing on the origin and facing +Z
//! (y up, x to its left: a right-handed frame). Each part hangs from its parent's joint; the walk cycle's phase advances with the
//! distance walked, so the feet keep pace with the ground.

use super::LocoState;
use crate::anim::Trs;
use crate::camera3p::Spring;
use crate::treegen::Mesh;
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Box,
    Capsule,
    Sphere,
}

/// Mesh names the renderer knows the mannequin's shapes by.
pub fn mesh_name(s: Shape) -> &'static str {
    match s {
        Shape::Box => "__mannequin_box",
        Shape::Capsule => "__mannequin_capsule",
        Shape::Sphere => "__mannequin_sphere",
    }
}

/// The shapes, unit sized (1 m across, centred).
pub fn meshes() -> Vec<(&'static str, Mesh)> {
    vec![(mesh_name(Shape::Box), crate::scene::cube()), (mesh_name(Shape::Sphere), crate::scene::sphere(16, 10)), (mesh_name(Shape::Capsule), capsule(14, 5))]
}

/// A capsule 1 m long and 1 m across along Y (half spheres on a cylinder of half the length).
pub fn capsule(seg: u32, rings: u32) -> Mesh {
    let mut m = Mesh::default();
    let r = 0.5f32;
    let half = 0.25f32;
    // rows from the bottom pole to the top pole
    // rows from the bottom pole to the top pole: (angle from the equator, height of the half sphere's centre)
    let mut rows: Vec<(f32, f32)> = vec![];
    for i in 0..=rings {
        rows.push((-PI / 2.0 + PI / 2.0 * i as f32 / rings as f32, -half));
    }
    for i in 0..=rings {
        rows.push((PI / 2.0 * i as f32 / rings as f32, half));
    }
    let mut idx = vec![];
    for &(a, cy) in &rows {
        let mut row = vec![];
        for j in 0..=seg {
            let t = j as f32 / seg as f32 * 2.0 * PI;
            let n = Vec3::new(a.cos() * t.cos(), a.sin(), a.cos() * t.sin());
            let p = n * r * Vec3::new(1.0, 0.5, 1.0) + Vec3::new(0.0, cy, 0.0);
            row.push(m.vert(p, n, Vec3::ONE, 0.0, [0.0, 0.0], crate::treegen::MAT_SOLID, 1.0));
        }
        idx.push(row);
    }
    for k in 0..idx.len() - 1 {
        for j in 0..seg as usize {
            let (a, b, c, d) = (idx[k][j], idx[k][j + 1], idx[k + 1][j + 1], idx[k + 1][j]);
            m.tri(a, c, b);
            m.tri(a, d, c);
        }
    }
    crate::scene::fix_winding(&mut m);
    m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bone {
    Pelvis,
    Spine,
    Chest,
    Head,
    UpperArmL,
    ForearmL,
    UpperArmR,
    ForearmR,
    ThighL,
    ShinL,
    ThighR,
    ShinR,
}

/// (bone, parent, joint position in the parent's space)
const BONES: &[(Bone, Option<Bone>, [f32; 3])] = &[
    (Bone::Pelvis, None, [0.0, 0.95, 0.0]),
    (Bone::Spine, Some(Bone::Pelvis), [0.0, 0.08, 0.0]),
    (Bone::Chest, Some(Bone::Spine), [0.0, 0.25, 0.0]),
    (Bone::Head, Some(Bone::Chest), [0.0, 0.3, 0.0]),
    (Bone::UpperArmL, Some(Bone::Chest), [0.21, 0.27, 0.0]),
    (Bone::ForearmL, Some(Bone::UpperArmL), [0.0, -0.29, 0.0]),
    (Bone::UpperArmR, Some(Bone::Chest), [-0.21, 0.27, 0.0]),
    (Bone::ForearmR, Some(Bone::UpperArmR), [0.0, -0.29, 0.0]),
    (Bone::ThighL, Some(Bone::Pelvis), [0.1, -0.03, 0.0]),
    (Bone::ShinL, Some(Bone::ThighL), [0.0, -0.44, 0.0]),
    (Bone::ThighR, Some(Bone::Pelvis), [-0.1, -0.03, 0.0]),
    (Bone::ShinR, Some(Bone::ThighR), [0.0, -0.44, 0.0]),
];

const SHIRT: [f32; 3] = [0.22, 0.32, 0.52];
const TROUSERS: [f32; 3] = [0.16, 0.16, 0.2];
const SKIN: [f32; 3] = [0.82, 0.62, 0.48];
const SHOES: [f32; 3] = [0.08, 0.07, 0.07];

/// (bone, shape, centre in the bone's space, size, colour)
type Piece = (Bone, Shape, [f32; 3], [f32; 3], [f32; 3]);
const PIECES: &[Piece] = &[
    (Bone::Pelvis, Shape::Box, [0.0, 0.0, 0.0], [0.34, 0.18, 0.2], TROUSERS),
    (Bone::Spine, Shape::Capsule, [0.0, 0.12, 0.0], [0.3, 0.3, 0.2], SHIRT),
    (Bone::Chest, Shape::Box, [0.0, 0.15, 0.0], [0.4, 0.32, 0.23], SHIRT),
    (Bone::Head, Shape::Capsule, [0.0, 0.03, 0.0], [0.09, 0.12, 0.09], SKIN),
    (Bone::Head, Shape::Sphere, [0.0, 0.13, 0.01], [0.2, 0.24, 0.22], SKIN),
    (Bone::UpperArmL, Shape::Capsule, [0.0, -0.14, 0.0], [0.11, 0.34, 0.11], SHIRT),
    (Bone::ForearmL, Shape::Capsule, [0.0, -0.13, 0.0], [0.09, 0.3, 0.09], SKIN),
    (Bone::ForearmL, Shape::Sphere, [0.0, -0.3, 0.0], [0.09, 0.11, 0.06], SKIN),
    (Bone::UpperArmR, Shape::Capsule, [0.0, -0.14, 0.0], [0.11, 0.34, 0.11], SHIRT),
    (Bone::ForearmR, Shape::Capsule, [0.0, -0.13, 0.0], [0.09, 0.3, 0.09], SKIN),
    (Bone::ForearmR, Shape::Sphere, [0.0, -0.3, 0.0], [0.09, 0.11, 0.06], SKIN),
    (Bone::ThighL, Shape::Capsule, [0.0, -0.21, 0.0], [0.15, 0.5, 0.15], TROUSERS),
    (Bone::ShinL, Shape::Capsule, [0.0, -0.2, 0.0], [0.12, 0.46, 0.12], TROUSERS),
    (Bone::ShinL, Shape::Box, [0.0, -0.44, 0.05], [0.1, 0.08, 0.26], SHOES),
    (Bone::ThighR, Shape::Capsule, [0.0, -0.21, 0.0], [0.15, 0.5, 0.15], TROUSERS),
    (Bone::ShinR, Shape::Capsule, [0.0, -0.2, 0.0], [0.12, 0.46, 0.12], TROUSERS),
    (Bone::ShinR, Shape::Box, [0.0, -0.44, 0.05], [0.1, 0.08, 0.26], SHOES),
];

/// Pose blend weights and the walk cycle, smoothed between frames so changes of state never snap.
#[derive(Clone, Debug, Default)]
pub struct Mannequin {
    /// walk cycle phase, radians
    pub phase: f32,
    /// stride amplitude 0 (standing) .. 1 (sprint)
    pub gait: Spring,
    pub crouch: Spring,
    pub air: Spring,
    pub swim: Spring,
    pub aim: Spring,
    /// rising (1) or falling (0) while in the air
    pub rise: Spring,
    /// a landing's dip, decaying
    pub land: f32,
    pub time: f32,
}

impl Mannequin {
    /// Advance the pose from the locomotion state.
    pub fn advance(&mut self, s: &LocoState, dt: f32) {
        let dt64 = dt as f64;
        self.time += dt;
        let speed = s.speed.max(0.0);
        // stride length grows with speed; one cycle (2 pi) is two steps
        let stride = (0.9 + 0.32 * speed).clamp(1.1, 3.4);
        if s.swimming {
            self.phase += dt * 3.0;
        } else {
            self.phase += 2.0 * PI * speed / stride * dt;
        }
        self.phase %= 2.0 * PI * 64.0;
        let gait = (speed / 7.0).clamp(0.0, 1.0) as f64;
        self.gait.step(if speed < 0.15 { 0.0 } else { gait.max(0.18) }, 0.12, dt64);
        self.crouch.step(if s.stance == super::motor::Stance::Crouch { 1.0 } else { 0.0 }, 0.12, dt64);
        let airborne = !s.grounded && !s.swimming && s.air_time > 0.12;
        self.air.step(if airborne { 1.0 } else { 0.0 }, 0.08, dt64);
        self.rise.step(if s.vertical > 0.0 { 1.0 } else { 0.0 }, 0.15, dt64);
        self.swim.step(if s.swimming { 1.0 } else { 0.0 }, 0.2, dt64);
        self.aim.step(if s.aiming { 1.0 } else { 0.0 }, 0.07, dt64);
        if let Some(v) = s.landed {
            self.land = self.land.max((v / 10.0).clamp(0.15, 1.0));
        }
        self.land = (self.land - dt * 3.5).max(0.0);
    }

    /// Local rotation of each bone and the pelvis offset for the current pose.
    fn pose(&self) -> (Vec3, Vec<Quat>) {
        let g = self.gait.x as f32;
        let c = self.crouch.x as f32;
        let a = self.air.x as f32;
        let sw = self.swim.x as f32;
        let aim = self.aim.x as f32;
        let rise = self.rise.x as f32;
        let ph = self.phase;
        let (s, co) = ph.sin_cos();
        // swing: positive moves a hanging limb forward (rotation about -X); bend: positive folds a knee back
        let fwd = |x: f32| Quat::from_rotation_x(-x);
        let roll = |x: f32| Quat::from_rotation_z(x);
        let ground = (1.0 - a) * (1.0 - sw);
        let thigh_amp = (0.25 + 0.6 * g) * ground * if g > 0.0 { 1.0 } else { 0.0 };
        let knee_amp = (0.35 + 0.9 * g) * ground * if g > 0.0 { 1.0 } else { 0.0 };
        let arm_amp = (0.2 + 0.7 * g) * ground * (1.0 - aim);
        let breathe = (self.time * 1.7).sin() * 0.015 * (1.0 - g);
        let lean = 0.06 + 0.25 * g * g + 0.3 * c - 0.1 * a + 1.35 * sw;
        let mut r = vec![Quat::IDENTITY; BONES.len()];
        let set = |r: &mut Vec<Quat>, b: Bone, q: Quat| r[BONES.iter().position(|x| x.0 == b).unwrap()] = q;
        // legs: walk cycle, crouch, tuck in the air, flutter when swimming
        let kick = |p: f32| (0.5 + 0.5 * p.sin()).powf(1.5);
        let thigh_l = thigh_amp * s + c * 1.15 + a * (0.7 * rise + 0.25) - 0.05 * sw + sw * 0.25 * (ph * 2.0).sin();
        let thigh_r = -thigh_amp * s + c * 1.15 + a * (0.15 + 0.2 * rise) - 0.05 * sw - sw * 0.25 * (ph * 2.0).sin();
        let knee_l = knee_amp * kick(ph + 1.9) + c * 1.75 + a * (0.9 * rise + 0.4) + 0.1 * sw + self.land * 0.6;
        let knee_r = knee_amp * kick(ph + 1.9 + PI) + c * 1.75 + a * (0.4 + 0.3 * rise) + 0.1 * sw + self.land * 0.6;
        set(&mut r, Bone::ThighL, fwd(thigh_l + self.land * 0.3));
        set(&mut r, Bone::ThighR, fwd(thigh_r + self.land * 0.3));
        set(&mut r, Bone::ShinL, fwd(-knee_l));
        set(&mut r, Bone::ShinR, fwd(-knee_r));
        // torso
        set(&mut r, Bone::Pelvis, fwd(lean * 0.4) * Quat::from_rotation_y(0.08 * g * s * ground));
        set(&mut r, Bone::Spine, fwd(lean * 0.3) * Quat::from_rotation_y(-0.12 * g * s * ground));
        set(&mut r, Bone::Chest, fwd(lean * 0.3 - breathe));
        set(&mut r, Bone::Head, fwd(-lean * 0.6 - 0.9 * sw));
        // arms: opposite to the legs; up and out in the air; strokes swimming; forward to aim
        let stroke = |p: f32| p.sin() * 1.6 + 1.6;
        let arm_l = -arm_amp * s + a * 0.3 * rise + sw * stroke(ph) + aim * 1.2;
        let arm_r = arm_amp * s + a * 0.3 * rise + sw * stroke(ph + PI) + aim * 1.55;
        let out = 0.08 + a * 0.55 * (1.0 - sw) + 0.1 * c;
        // (roll: positive moves a hanging hand towards +x, the left side)
        set(&mut r, Bone::UpperArmL, fwd(arm_l) * roll(out - aim * 0.4));
        set(&mut r, Bone::UpperArmR, fwd(arm_r) * roll(-out + aim * 0.05));
        let elbow = 0.25 + 0.9 * g * ground + 0.4 * a;
        set(&mut r, Bone::ForearmL, fwd((elbow + 0.3 * aim) * (1.0 - 0.6 * sw)));
        set(&mut r, Bone::ForearmR, fwd(elbow * (1.0 - aim) * (1.0 - 0.6 * sw)));
        // the pelvis drops crouching and landing, bobs walking, and rises to the water line swimming
        let bob = -(co * co) * 0.035 * g * ground + 0.02 * g * ground;
        let drop = c * 0.36 + self.land * 0.18 + a * 0.08;
        let pelvis = Vec3::new(0.0, bob - drop + sw * 0.2, -sw * 0.35);
        (pelvis, r)
    }

    /// The pose as local transforms of [`skeleton`] (its 12 bones, then the hand and foot tips): what the pose
    /// stages (interactions, IK, rag doll) work on.
    pub fn local_pose(&self) -> Vec<Trs> {
        let (pelvis_off, rot) = self.pose();
        let (skel, _) = skeleton();
        let mut out = skel.rest.clone();
        for (i, (_, parent, _)) in BONES.iter().enumerate() {
            out[i].r = rot[i];
            if parent.is_none() {
                out[i].t += pelvis_off;
            }
        }
        out
    }

    /// World-from-model matrices of every piece with its shape and colour, for a body whose model space is `root`
    /// (feet at the origin, facing +Z, metres).
    pub fn pieces(&self, root: Mat4) -> Vec<(Shape, Mat4, [f32; 3])> {
        pieces_pose(root, &self.local_pose())
    }

    #[cfg(test)]
    /// Lowest point of the feet in model space (for tests: the shoes should touch the ground).
    pub fn lowest_point(&self) -> f32 {
        self.pieces(Mat4::IDENTITY)
            .iter()
            .flat_map(|(_, m, _)| [-0.5f32, 0.5].into_iter().flat_map(move |x| [-0.5f32, 0.5].into_iter().flat_map(move |y| [-0.5f32, 0.5].into_iter().map(move |z| m.transform_point3(Vec3::new(x, y, z)).y))))
            .fold(f32::MAX, f32::min)
    }
}

/// Nodes in [`skeleton`]: 12 bones and 4 tips.
pub const NODES: usize = 16;

/// The mannequin's skeleton (pelvis, spine, chest, head, arms and legs, plus a tip at each hand and foot) in its
/// rest pose, with its humanoid map: the rig its pose stages and its rag doll use.
pub fn skeleton() -> (crate::skeleton::Skeleton, crate::skeleton::HumanoidMap) {
    const NAMES: [&str; 12] = ["hips", "spine", "chest", "head", "upper_arm_l", "lower_arm_l", "upper_arm_r", "lower_arm_r", "upper_leg_l", "lower_leg_l", "upper_leg_r", "lower_leg_r"];
    let mut names: Vec<String> = NAMES.iter().map(|s| s.to_string()).collect();
    let idx = |b: Bone| BONES.iter().position(|x| x.0 == b).unwrap();
    let mut parents: Vec<Option<usize>> = BONES.iter().map(|(_, p, _)| p.map(idx)).collect();
    let mut rest: Vec<Trs> = BONES.iter().map(|(_, _, j)| Trs { t: Vec3::from(*j), r: Quat::IDENTITY, s: Vec3::ONE }).collect();
    for (name, parent, y) in [("hand_l", Bone::ForearmL, -0.3), ("hand_r", Bone::ForearmR, -0.3), ("foot_l", Bone::ShinL, -0.44), ("foot_r", Bone::ShinR, -0.44)] {
        names.push(name.into());
        parents.push(Some(idx(parent)));
        rest.push(Trs { t: Vec3::new(0.0, y, 0.0), r: Quat::IDENTITY, s: Vec3::ONE });
    }
    let skel = crate::skeleton::Skeleton::new(names.clone(), parents, rest);
    let mut map = crate::skeleton::HumanoidMap { bones: vec![], convention: "mannequin".into() };
    for (i, n) in names.iter().enumerate() {
        map.set(n, Some(i));
    }
    (skel, map)
}

/// The pieces for a pose of [`skeleton`] (local transforms) in model space `root`.
pub fn pieces_pose(root: Mat4, pose: &[Trs]) -> Vec<(Shape, Mat4, [f32; 3])> {
    let mut world: Vec<Mat4> = vec![Mat4::IDENTITY; BONES.len()];
    for (i, (_, parent, _)) in BONES.iter().enumerate() {
        let local = Mat4::from_rotation_translation(pose[i].r, pose[i].t);
        world[i] = match parent {
            Some(p) => world[BONES.iter().position(|x| x.0 == *p).unwrap()] * local,
            None => root * local,
        };
    }
    PIECES
        .iter()
        .map(|(b, shape, c, size, col)| {
            let i = BONES.iter().position(|x| x.0 == *b).unwrap();
            (*shape, world[i] * Mat4::from_scale_rotation_translation(Vec3::from(*size), Quat::IDENTITY, Vec3::from(*c)), *col)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::{motor::Stance, LocoState};

    fn state(speed: f32) -> LocoState {
        LocoState { grounded: true, speed, stance: Stance::Stand, action: if speed > 0.1 { "run" } else { "idle" }, ..Default::default() }
    }

    #[test]
    fn mannequin_stands_on_its_feet() {
        let m = Mannequin::default();
        let low = m.lowest_point();
        assert!(low.abs() < 0.03, "feet at the ground: lowest point {low}");
        let top = m.pieces(Mat4::IDENTITY).iter().map(|(_, x, _)| x.transform_point3(Vec3::new(0.0, 0.5, 0.0)).y).fold(f32::MIN, f32::max);
        assert!((top - 1.8).abs() < 0.08, "about 1.8 m tall: {top}");
        assert_eq!(m.pieces(Mat4::IDENTITY).len(), PIECES.len());
        let mesh = capsule(10, 4);
        assert!(!mesh.indices.is_empty() && mesh.indices.iter().all(|&i| (i as usize) < mesh.vertices.len()));
    }

    #[test]
    fn walking_swings_the_legs_and_keeps_feet_near_the_ground() {
        let mut m = Mannequin::default();
        let mut lows = vec![];
        let mut spread: f32 = 0.0;
        for _ in 0..240 {
            m.advance(&state(4.2), 1.0 / 60.0);
            lows.push(m.lowest_point());
            let p = m.pieces(Mat4::IDENTITY);
            // the two shoes (pieces 13 and 16) move apart and together
            let zl = p[13].1.transform_point3(Vec3::ZERO).z;
            let zr = p[16].1.transform_point3(Vec3::ZERO).z;
            spread = spread.max((zl - zr).abs());
        }
        assert!(spread > 0.4, "the stride opens: {spread}");
        let worst = lows[60..].iter().fold(0.0f32, |a, l| a.max(l.abs()));
        assert!(worst < 0.2, "a foot stays near the ground: {worst}");
        // crouching lowers the head
        let mut c = Mannequin::default();
        for _ in 0..60 {
            c.advance(&LocoState { stance: Stance::Crouch, ..state(0.0) }, 1.0 / 60.0);
        }
        let head = |m: &Mannequin| m.pieces(Mat4::IDENTITY)[4].1.transform_point3(Vec3::ZERO).y;
        assert!(head(&c) < head(&Mannequin::default()) - 0.25, "{} vs {}", head(&c), head(&Mannequin::default()));
    }
}
