//! Ragdolls: a rapier rag doll built from any humanoid skeleton, blended with its animation.
//!
//! - **Construction** (`build`): one capsule per major bone of the humanoid map (pelvis, spine, chest, head,
//!   upper and lower arms, upper and lower legs), sized from the bone lengths and the model's height, with
//!   the masses of a person (Winter's anthropometric shares of the body mass) and joints with human limits:
//!   ball joints with a cone and a twist limit for the spine, neck, shoulders and hips, hinges for the elbows
//!   and knees (which only bend one way).
//! - **Modes**: `full` (limp: death, a big hit, a fall from a height), `powered` (an active rag doll: each part
//!   is driven towards the animated pose with a strength 0..1, so a hit makes the character stagger and the
//!   drive brings it back; a strong hit knocks it down), and partial (`bones: "upper"`: only those parts are
//!   simulated, the rest follow the animation; for hit reactions while walking).
//! - **Get-up**: when a full rag doll has come to rest it lies still for a moment, works out whether it lies
//!   face up or face down, moves the character to where the body lies and blends from the lying pose back to
//!   the animation: through a get-up clip when the model has one (names such as `getup_back`, `stand_up_front`),
//!   else a blend to the idle pose over time.
//!
//! The rag doll is a pose override that runs after IK in `anim::tick` (and for the built-in mannequin in
//! `character`): the physics pose wins by weight. Each rag doll has its own small rapier world, in the site
//! frame of its body: the ground under it as a height field tile and the colliders of the static entities near it.
//! The parts do not collide with each other (the joint limits keep them apart).
//!
//! Tools `ragdoll`, `ragdoll_state`; Rhai `ragdoll(id, mode)`; events `ragdoll_started`, `ragdoll_settled`,
//! `got_up`. The player's body ragdolls in third person after a fall from more than `ragdoll_fall_height`
//! metres and when a vehicle hits it faster than `ragdoll_vehicle_speed` m/s. Docs: docs/RAGDOLL.md.

use crate::anim::Trs;
use crate::ik::Rig;
use crate::skeleton::Xf;
use glam::{DQuat, DVec3, Mat3, Quat, Vec3};
use rapier3d_f64::prelude as rp;
use rapier3d_f64::prelude::{ColliderBuilder, ColliderHandle, PhysicsWorld, RigidBodyBuilder, RigidBodyHandle};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

/// The key of the player's body (the built-in mannequin, or the glTF body entity's own id).
pub const PLAYER: u32 = u32::MAX;
/// Physics step of a rag doll (seconds); a frame is split into up to 8 of them.
const STEP: f64 = 1.0 / 120.0;
/// The ground tile under a rag doll: half its width (m) and samples along a side.
const GROUND_HALF: f64 = 6.0;
const GROUND_N: usize = 24;
/// Body mass of a person 1.75 m tall (kg); other heights scale with the cube of the height.
pub const HUMAN_MASS: f64 = 75.0;
/// Below these speeds (m/s, rad/s) every part counts as still.
const STILL_V: f64 = 0.35;
const STILL_W: f64 = 1.2;
/// Seconds a rag doll must be still to count as settled.
const SETTLE_S: f32 = 0.5;

fn rv(v: DVec3) -> rp::Vector {
    rp::Vector::new(v.x, v.y, v.z)
}
fn gv(v: rp::Vector) -> DVec3 {
    DVec3::new(v.x, v.y, v.z)
}
fn rq(q: DQuat) -> rp::Rotation {
    rp::Rotation::from_xyzw(q.x, q.y, q.z, q.w)
}
fn gq(q: &rp::Rotation) -> DQuat {
    DQuat::from_xyzw(q.x, q.y, q.z, q.w)
}
fn pose_of(x: &Xf) -> rp::Pose {
    rp::Pose::from_parts(rv(x.t.as_dvec3()), rq(x.r.as_dquat().normalize()))
}

/// The inverse of a transform: `x.mul(&inv(x))` is the identity.
pub fn inv(x: Xf) -> Xf {
    let r = x.r.inverse();
    let s = 1.0 / x.s.max(1e-9);
    Xf { t: r * (-x.t) * s, r, s }
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

// ------------------------------------------------------------------ construction

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JointKind {
    /// the pelvis: no joint
    Root,
    /// cone and twist limits (spine, neck, shoulders, hips)
    Ball,
    /// one axis (elbows, knees)
    Hinge,
}

/// One part of a rag doll.
#[derive(Clone, Debug)]
pub struct Seg {
    pub name: &'static str,
    /// the skeleton node it moves
    pub bone: usize,
    /// index of the part it hangs from
    pub parent: Option<usize>,
    /// capsule half length (between the cap centres) and radius, model units
    pub half: f32,
    pub radius: f32,
    /// bone length (to the tip), model units
    pub length: f32,
    /// share of the body mass (all parts add up to 1)
    pub share: f32,
    pub joint: JointKind,
    /// joint limits in radians on the joint frame's X (bend), Y (twist along the bone) and Z (sideways) axes
    pub limits: [[f32; 2]; 3],
    /// part of the upper body (for partial rag dolls)
    pub upper: bool,
    /// the part's frame in its bone's frame
    pub offset: Xf,
    /// rest pose, model space: the capsule (Y along the bone) and the joint frame (at the bone's head)
    pub body_rest: Xf,
    pub joint_rest: Xf,
}

/// A rag doll for one model: its parts, parents before children.
#[derive(Clone, Debug)]
pub struct Def {
    pub segs: Vec<Seg>,
    /// the model's height, model units
    pub height: f32,
    /// the way the model faces, model space
    pub forward: Vec3,
    /// rest height of the hips above the feet, model units
    pub hip_height: f32,
}

struct Spec {
    name: &'static str,
    bones: &'static [&'static str],
    tips: &'static [&'static str],
    parents: &'static [&'static str],
    share: f32,
    radius: f32,
    joint: JointKind,
    /// degrees: [bend], [twist], [side]
    limits: [[f32; 2]; 3],
    /// hinges: +1 bends the child forward (elbow), -1 back (knee)
    bend: f32,
    upper: bool,
}

const fn spec(name: &'static str, bones: &'static [&'static str], tips: &'static [&'static str], parents: &'static [&'static str], share: f32, radius: f32, joint: JointKind, limits: [[f32; 2]; 3], bend: f32, upper: bool) -> Spec {
    Spec { name, bones, tips, parents, share, radius, joint, limits, bend, upper }
}

/// The parts, parents first. Mass shares after Winter (Biomechanics and Motor Control of Human Movement):
/// head 8.1%, trunk 49.7% (pelvis, abdomen, thorax), upper arm 2.8%, forearm and hand 2.2%, thigh 10%,
/// shank and foot 6.1%. Radii are fractions of the height.
const SPECS: &[Spec] = &[
    spec("pelvis", &["hips"], &["spine", "chest", "upper_chest", "neck"], &[], 0.142, 0.075, JointKind::Root, [[0.0; 2]; 3], 0.0, false),
    spec("spine", &["spine"], &["chest", "upper_chest", "neck", "head"], &["pelvis"], 0.139, 0.07, JointKind::Ball, [[-20.0, 40.0], [-25.0, 25.0], [-20.0, 20.0]], 0.0, true),
    spec("chest", &["chest", "upper_chest"], &["neck", "head"], &["spine", "pelvis"], 0.216, 0.085, JointKind::Ball, [[-15.0, 30.0], [-20.0, 20.0], [-15.0, 15.0]], 0.0, true),
    spec("head", &["head"], &[], &["chest", "spine", "pelvis"], 0.081, 0.06, JointKind::Ball, [[-40.0, 50.0], [-60.0, 60.0], [-35.0, 35.0]], 0.0, true),
    spec("upper_arm_l", &["upper_arm_l"], &["lower_arm_l"], &["chest", "spine", "pelvis"], 0.028, 0.03, JointKind::Ball, [[-80.0, 95.0], [-60.0, 60.0], [-85.0, 85.0]], 0.0, true),
    spec("lower_arm_l", &["lower_arm_l"], &["hand_l"], &["upper_arm_l"], 0.022, 0.026, JointKind::Hinge, [[-3.0, 145.0], [0.0; 2], [0.0; 2]], 1.0, true),
    spec("upper_arm_r", &["upper_arm_r"], &["lower_arm_r"], &["chest", "spine", "pelvis"], 0.028, 0.03, JointKind::Ball, [[-80.0, 95.0], [-60.0, 60.0], [-85.0, 85.0]], 0.0, true),
    spec("lower_arm_r", &["lower_arm_r"], &["hand_r"], &["upper_arm_r"], 0.022, 0.026, JointKind::Hinge, [[-3.0, 145.0], [0.0; 2], [0.0; 2]], 1.0, true),
    spec("upper_leg_l", &["upper_leg_l"], &["lower_leg_l"], &["pelvis"], 0.100, 0.048, JointKind::Ball, [[-25.0, 115.0], [-30.0, 30.0], [-35.0, 35.0]], 0.0, false),
    spec("lower_leg_l", &["lower_leg_l"], &["foot_l"], &["upper_leg_l"], 0.061, 0.038, JointKind::Hinge, [[-3.0, 140.0], [0.0; 2], [0.0; 2]], -1.0, false),
    spec("upper_leg_r", &["upper_leg_r"], &["lower_leg_r"], &["pelvis"], 0.100, 0.048, JointKind::Ball, [[-25.0, 115.0], [-30.0, 30.0], [-35.0, 35.0]], 0.0, false),
    spec("lower_leg_r", &["lower_leg_r"], &["foot_r"], &["upper_leg_r"], 0.061, 0.038, JointKind::Hinge, [[-3.0, 140.0], [0.0; 2], [0.0; 2]], -1.0, false),
];

/// The joint frame for a bone pointing along `y`: hinges get X = y x bend (so a positive angle bends the child
/// towards `bend`), ball joints get Z along the character's forward.
fn joint_frame(y: Vec3, forward: Vec3, kind: JointKind, bend: f32) -> Quat {
    let y = y.normalize_or(Vec3::Y);
    let (x, z) = if kind == JointKind::Hinge {
        let b = forward * bend.signum();
        let x = y.cross(b).normalize_or(y.any_orthonormal_vector());
        (x, x.cross(y))
    } else {
        let mut z0 = forward;
        if z0.dot(y).abs() > 0.9 {
            z0 = if y.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        }
        let z = (z0 - y * z0.dot(y)).normalize();
        (y.cross(z), z)
    };
    Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize()
}

/// Build the rag doll of a humanoid rig (its humanoid map must have hips and both legs).
pub fn build(rig: &Rig) -> Result<Def, String> {
    let map = &rig.map;
    if !map.is_humanoid() {
        return Err("a rag doll needs a humanoid: hips and both legs in the humanoid map (humanoid_map shows what was detected)".into());
    }
    let w = &rig.rest_world;
    let pos = |n: usize| w[n].t;
    let fwd = Vec3::new(rig.forward.x, 0.0, rig.forward.z).normalize_or(Vec3::Z);
    let feet: Vec<f32> = ["foot_l", "foot_r", "toes_l", "toes_r"].iter().filter_map(|b| map.get(b)).map(|n| pos(n).y).collect();
    let floor = feet.iter().copied().fold(f32::INFINITY, f32::min).min(pos(map.get("hips").unwrap()).y - rig.leg_len);
    let hips_y = pos(map.get("hips").unwrap()).y;
    let height = match map.get("head") {
        Some(h) => ((pos(h).y - floor) / 0.87).max(1e-3),
        None => (rig.leg_len * 2.1).max(1e-3),
    };
    let mut segs: Vec<Seg> = vec![];
    for sp in SPECS {
        let Some(bone) = sp.bones.iter().find_map(|b| map.get(b)) else { continue };
        if segs.iter().any(|s| s.bone == bone) {
            continue;
        }
        let parent = if sp.parents.is_empty() {
            None
        } else {
            match sp.parents.iter().find_map(|p| segs.iter().position(|s| s.name == *p)) {
                Some(i) => Some(i),
                None => continue,
            }
        };
        let head = pos(bone);
        let tip = sp.tips.iter().filter_map(|t| map.get(t)).map(pos).find(|t| (*t - head).length() > height * 0.02);
        let tip = match (tip, sp.name) {
            (Some(t), _) => t,
            (None, "head") => head + Vec3::Y * height * 0.13,
            (None, _) => match parent {
                // along the parent's direction, a tenth of the height
                Some(p) => head + segs[p].body_rest.r * Vec3::Y * height * 0.1,
                None => head + Vec3::Y * height * 0.1,
            },
        };
        let dir = (tip - head).normalize_or(Vec3::Y);
        let length = (tip - head).length();
        let radius = sp.radius * height;
        let half = (length * 0.5 - radius * 0.6).max(height * 0.01);
        let body_rest = Xf { t: (head + tip) * 0.5, r: Quat::from_rotation_arc(Vec3::Y, dir), s: 1.0 };
        let joint_rest = Xf { t: head, r: joint_frame(dir, fwd, sp.joint, sp.bend), s: 1.0 };
        let offset = inv(w[bone]).mul(&body_rest);
        let rad = |d: [f32; 2]| [d[0].to_radians(), d[1].to_radians()];
        segs.push(Seg {
            name: sp.name,
            bone,
            parent,
            half,
            radius,
            length,
            share: sp.share,
            joint: if parent.is_none() { JointKind::Root } else { sp.joint },
            limits: [rad(sp.limits[0]), rad(sp.limits[1]), rad(sp.limits[2])],
            upper: sp.upper,
            offset,
            body_rest,
            joint_rest,
        });
    }
    // the shares of missing parts go to the others
    let total: f32 = segs.iter().map(|s| s.share).sum();
    for s in segs.iter_mut() {
        s.share /= total.max(1e-6);
    }
    Ok(Def { segs, height, forward: fwd, hip_height: hips_y - floor })
}

/// Site-frame transforms of the parts for a pose (local transforms of the skeleton) placed at `place`.
pub fn bodies_from_pose(def: &Def, rig: &Rig, place: Xf, pose: &[Trs]) -> Vec<Xf> {
    let world = rig.skel.world(pose);
    def.segs.iter().map(|s| place.mul(&world[s.bone].mul(&s.offset))).collect()
}

/// The skeleton pose (local transforms) that puts the parts where `bodies` (site frame) are: each part's bone
/// gets the part's rotation (the pelvis its position too); other bones keep the animated pose `anim`.
/// `mask` leaves out the parts that are not simulated.
pub fn pose_from_bodies(def: &Def, rig: &Rig, place: Xf, bodies: &[Xf], anim: &[Trs], mask: Option<&[bool]>) -> Vec<Trs> {
    let skel = &rig.skel;
    let mut pose = anim.to_vec();
    let mut world = skel.world(&pose);
    let ip = inv(place);
    for (i, s) in def.segs.iter().enumerate() {
        if mask.is_some_and(|m| !m.get(i).copied().unwrap_or(true)) || i >= bodies.len() {
            continue;
        }
        let b = Xf { s: place.s, ..bodies[i] };
        let bone_w = ip.mul(&b).mul(&inv(s.offset));
        if s.parent.is_none() {
            let pw = skel.parent_world(&world, s.bone);
            pose[s.bone].t = pw.inv_point(bone_w.t);
        }
        skel.set_world_rot(&mut pose, &mut world, s.bone, bone_w.r);
    }
    pose
}

/// Lying face up (the chest's front points up)?
pub fn face_up(def: &Def, bodies: &[Xf]) -> bool {
    let i = ["chest", "spine", "pelvis"].iter().find_map(|n| def.segs.iter().position(|s| s.name == *n)).unwrap_or(0);
    let f_local = def.segs[i].body_rest.r.inverse() * def.forward;
    (bodies[i].r * f_local).y >= 0.0
}

/// A get-up clip among a model's clip names for lying face up or down, if it has one.
pub fn getup_clip(names: &[String], face_up: bool) -> Option<usize> {
    let norm: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect()).collect();
    let is_getup = |n: &str| ["getup", "getsup", "standup", "standingup", "gettingup", "riseup"].iter().any(|k| n.contains(k));
    let back = |n: &str| ["back", "faceup", "supine"].iter().any(|k| n.contains(k));
    let front = |n: &str| ["front", "facedown", "prone", "belly", "stomach"].iter().any(|k| n.contains(k));
    let want = |n: &str| if face_up { back(n) } else { front(n) };
    let other = |n: &str| if face_up { front(n) } else { back(n) };
    norm.iter().position(|n| is_getup(n) && want(n)).or_else(|| norm.iter().position(|n| is_getup(n) && !other(n)))
}

/// Blend each node of `a` towards `b` by `w` (0: a, 1: b).
pub fn blend(a: &[Trs], b: &[Trs], w: f32) -> Vec<Trs> {
    a.iter().zip(b).map(|(x, y)| x.lerp(y, w.clamp(0.0, 1.0))).collect()
}

// ------------------------------------------------------------------ simulation

/// One rag doll's rapier world.
pub struct Sim {
    world: PhysicsWorld,
    pub bodies: Vec<RigidBodyHandle>,
    pub joints: usize,
    ground: Option<(ColliderHandle, DVec3, usize)>,
    statics: Vec<ColliderHandle>,
    pub mass: f64,
    pub scale: f32,
}

fn parts_group() -> rp::InteractionGroups {
    rp::InteractionGroups::new(rp::Group::GROUP_1, rp::Group::GROUP_2, rp::InteractionTestMode::And)
}
fn world_group() -> rp::InteractionGroups {
    rp::InteractionGroups::new(rp::Group::GROUP_2, rp::Group::GROUP_1, rp::InteractionTestMode::And)
}

impl Sim {
    /// Bodies at `start` (site frame), moving at `vel`; `dynamic[i]` false makes part i follow its target
    /// (kinematic). `scale` turns model units into metres.
    pub fn new(def: &Def, start: &[Xf], scale: f32, mass: f64, vel: DVec3, dynamic: &[bool]) -> Sim {
        let mut world = PhysicsWorld::default();
        let s = scale as f64;
        let mut bodies = vec![];
        for (i, sg) in def.segs.iter().enumerate() {
            let dynm = dynamic.get(i).copied().unwrap_or(true);
            let b = if dynm { RigidBodyBuilder::dynamic() } else { RigidBodyBuilder::kinematic_position_based() };
            let mut rb = b.translation(rv(start[i].t.as_dvec3())).linvel(rv(vel)).linear_damping(0.05).angular_damping(1.5).ccd_enabled(true).build();
            rb.set_rotation(rq(start[i].r.as_dquat().normalize()), false);
            let h = world.insert_body(rb);
            let c = ColliderBuilder::capsule_y((sg.half as f64 * s).max(0.005), (sg.radius as f64 * s).max(0.005))
                .mass((sg.share as f64 * mass).max(0.05))
                .friction(0.9)
                .restitution(0.02)
                .collision_groups(parts_group())
                .build();
            world.insert_collider(c, Some(h));
            bodies.push(h);
        }
        let mut joints = 0;
        for (i, sg) in def.segs.iter().enumerate() {
            let Some(p) = sg.parent else { continue };
            let f1 = inv(def.segs[p].body_rest).mul(&sg.joint_rest);
            let f2 = inv(sg.body_rest).mul(&sg.joint_rest);
            let scaled = |f: Xf| Xf { t: f.t * scale, ..f };
            let locked = match sg.joint {
                JointKind::Hinge => rp::JointAxesMask::LIN_AXES | rp::JointAxesMask::ANG_Y | rp::JointAxesMask::ANG_Z,
                _ => rp::JointAxesMask::LIN_AXES,
            };
            let mut j = rp::GenericJointBuilder::new(locked).local_frame1(pose_of(&scaled(f1))).local_frame2(pose_of(&scaled(f2))).contacts_enabled(false);
            j = j.limits(rp::JointAxis::AngX, [sg.limits[0][0] as f64, sg.limits[0][1] as f64]);
            if sg.joint == JointKind::Ball {
                j = j.limits(rp::JointAxis::AngY, [sg.limits[1][0] as f64, sg.limits[1][1] as f64]).limits(rp::JointAxis::AngZ, [sg.limits[2][0] as f64, sg.limits[2][1] as f64]);
            }
            world.insert_impulse_joint(bodies[p], bodies[i], j.build());
            joints += 1;
        }
        Sim { world, bodies, joints, ground: None, statics: vec![], mass, scale }
    }

    /// Where part `i` is now (site frame).
    pub fn body(&self, i: usize) -> Xf {
        let rb = &self.world.bodies[self.bodies[i]];
        Xf { t: gv(rb.translation()).as_vec3(), r: gq(rb.rotation()).as_quat().normalize(), s: 1.0 }
    }

    pub fn all(&self) -> Vec<Xf> {
        (0..self.bodies.len()).map(|i| self.body(i)).collect()
    }

    pub fn velocity(&self, i: usize) -> (DVec3, DVec3) {
        let rb = &self.world.bodies[self.bodies[i]];
        (gv(rb.linvel()), gv(rb.angvel()))
    }

    pub fn is_dynamic(&self, i: usize) -> bool {
        self.world.bodies[self.bodies[i]].is_dynamic()
    }

    /// Make part i simulated (true) or driven by its target (false).
    pub fn set_dynamic(&mut self, i: usize, on: bool) {
        let t = if on { rp::RigidBodyType::Dynamic } else { rp::RigidBodyType::KinematicPositionBased };
        let rb = &mut self.world.bodies[self.bodies[i]];
        if rb.is_dynamic() != on {
            rb.set_body_type(t, true);
        }
    }

    /// Push part `i` (N s), at a point (site frame) or at its centre.
    pub fn impulse(&mut self, i: usize, j: DVec3, at: Option<DVec3>) {
        let rb = &mut self.world.bodies[self.bodies[i]];
        match at {
            Some(p) => rb.apply_impulse_at_point(rv(j), rv(p), true),
            None => rb.apply_impulse(rv(j), true),
        }
    }

    /// The part nearest a point (site frame).
    pub fn nearest(&self, p: Vec3) -> usize {
        (0..self.bodies.len()).min_by(|a, b| self.body(*a).t.distance(p).total_cmp(&self.body(*b).t.distance(p))).unwrap_or(0)
    }

    /// Make sure the ground under `centre` is a collider (`version` changes when the terrain is edited).
    pub fn ensure_ground(&mut self, centre: DVec3, version: usize, ground: &dyn Fn(f64, f64) -> f64) {
        if let Some((h, c, v)) = self.ground {
            if v == version && (c.x - centre.x).abs() < GROUND_HALF * 0.5 && (c.z - centre.z).abs() < GROUND_HALF * 0.5 {
                return;
            }
            self.world.remove_collider(h);
            self.ground = None;
        }
        let c = DVec3::new(centre.x.round(), 0.0, centre.z.round());
        let step = 2.0 * GROUND_HALF / GROUND_N as f64;
        let (x0, z0) = (c.x - GROUND_HALF, c.z - GROUND_HALF);
        let heights = rp::Array2::from_fn(GROUND_N + 1, GROUND_N + 1, |r, k| ground(x0 + k as f64 * step, z0 + r as f64 * step));
        let col = ColliderBuilder::heightfield(heights, rp::Vector::new(2.0 * GROUND_HALF, 1.0, 2.0 * GROUND_HALF)).translation(rv(c)).friction(0.9).collision_groups(world_group()).build();
        let h = self.world.insert_collider(col, None);
        self.ground = Some((h, c, version));
    }

    /// Replace the static colliders (entities near the rag doll).
    pub fn set_statics(&mut self, list: Vec<rp::Collider>) {
        for h in self.statics.drain(..) {
            self.world.remove_collider(h);
        }
        for mut c in list {
            c.set_collision_groups(world_group());
            self.statics.push(self.world.insert_collider(c, None));
        }
    }

    /// One physics step of `h` seconds under gravity `g` (m/s^2, straight down). `drive`: the target of each
    /// part (site frame) and the strength 0..1 with which the dynamic parts are pulled towards it; kinematic
    /// parts go to their target.
    pub fn step(&mut self, h: f64, g: f64, drive: Option<(&[Xf], f32)>) {
        self.world.integration_parameters.dt = h;
        self.world.gravity = rp::Vector::new(0.0, -g, 0.0);
        if let Some((targets, strength)) = drive {
            // velocity drive: each part's velocity is blended towards the one that reaches its target in TAU, at a
            // rate that grows with the strength (a soft spring and damper, so pushes still move it)
            const TAU: f64 = 0.06;
            const RATE: f64 = 25.0;
            let k = 1.0 - (-h * RATE * strength.clamp(0.0, 1.0) as f64).exp();
            for (i, &bh) in self.bodies.iter().enumerate() {
                let Some(t) = targets.get(i) else { continue };
                let rb = &mut self.world.bodies[bh];
                let goal = t.t.as_dvec3();
                let gr = t.r.as_dquat().normalize();
                if !rb.is_dynamic() {
                    rb.set_next_kinematic_position(rp::Pose::from_parts(rv(goal), rq(gr)));
                    continue;
                }
                if k <= 0.0 {
                    continue;
                }
                let p = gv(rb.translation());
                let v = gv(rb.linvel());
                let want = ((goal - p) / TAU).clamp_length_max(20.0);
                rb.set_linvel(rv(v + (want - v) * k), true);
                let cur = gq(rb.rotation());
                let mut d = gr * cur.inverse();
                if d.w < 0.0 {
                    d = -d;
                }
                let (axis, angle) = d.to_axis_angle();
                let wv = gv(rb.angvel());
                let want_w = if angle.is_finite() && axis.is_finite() { (axis * angle / TAU).clamp_length_max(30.0) } else { DVec3::ZERO };
                rb.set_angvel(rv(wv + (want_w - wv) * k), true);
            }
        }
        self.world.step();
    }

    /// The fastest part: (linear m/s, angular rad/s).
    pub fn fastest(&self) -> (f64, f64) {
        let mut out = (0.0f64, 0.0f64);
        for i in 0..self.bodies.len() {
            if !self.is_dynamic(i) {
                continue;
            }
            let (v, w) = self.velocity(i);
            out.0 = out.0.max(v.length());
            out.1 = out.1.max(w.length());
        }
        out
    }
}

// ------------------------------------------------------------------ one rag doll's state

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Full,
    Powered,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Full => "full",
            Mode::Powered => "powered",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// asked for; the rag doll is built from the next pose
    Starting,
    /// simulated
    Active,
    /// a full rag doll at rest
    Settled,
    /// blending back to the animation
    GettingUp,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::Starting => "starting",
            Phase::Active => "active",
            Phase::Settled => "settled",
            Phase::GettingUp => "getting_up",
        }
    }
}

/// A push given before the rag doll was built, or by name.
#[derive(Clone, Debug)]
pub struct Impulse {
    pub part: Option<String>,
    pub point: Option<DVec3>,
    pub vector: DVec3,
}

#[derive(Clone, Debug)]
pub struct GetUp {
    pub t: f32,
    pub dur: f32,
    /// (clip index, clip seconds)
    pub clip: Option<(usize, f32)>,
    pub clip_name: Option<String>,
    /// the lying pose in the new place (local transforms), taken on the first frame
    pub from: Option<Vec<Trs>>,
}

/// One character's rag doll.
pub struct Ragdoll {
    pub mode: Mode,
    /// drive strength 0..1 (powered)
    pub strength: f32,
    /// a hit weakens the drive for a while (0..1, decays)
    pub hit: f32,
    /// seconds for a hit's weakening to wear off
    pub recover: f32,
    /// which parts are simulated: None = all; else names of parts ("upper", "lower" or a list)
    pub parts: Option<Vec<String>>,
    /// get up by itself once settled (full)
    pub get_up: bool,
    pub get_up_delay: f32,
    /// a hit reaction: switch off once recovered (powered)
    pub auto_off: bool,
    pub phase: Phase,
    pub def: Option<Arc<Def>>,
    pub sim: Option<Sim>,
    /// the parts' targets from the latest animated pose (site frame)
    pub targets: Vec<Xf>,
    /// the parts' frames last step (site frame)
    pub bodies: Vec<Xf>,
    pub still: f32,
    pub settled_for: f32,
    /// seconds since it started
    pub t: f32,
    pub getup: Option<GetUp>,
    pub pending: Vec<Impulse>,
    pub reason: String,
    pub face_up: Option<bool>,
    /// the start velocity (site frame)
    pub vel: DVec3,
    /// total mass (kg), 0 = from the height
    pub mass: f64,
    /// clip names of the model (for get-up clips)
    pub clips: Vec<String>,
    /// switch off: blend back now
    pub off: bool,
    /// the time since the last static collider refresh
    pub statics_age: f32,
    /// body the rag doll is on
    pub body: usize,
}

impl Ragdoll {
    pub fn new(mode: Mode, reason: &str) -> Ragdoll {
        Ragdoll {
            mode,
            strength: 1.0,
            hit: 0.0,
            recover: 1.2,
            parts: None,
            get_up: mode == Mode::Full,
            get_up_delay: 1.0,
            auto_off: false,
            phase: Phase::Starting,
            def: None,
            sim: None,
            targets: vec![],
            bodies: vec![],
            still: 0.0,
            settled_for: 0.0,
            t: 0.0,
            getup: None,
            pending: vec![],
            reason: reason.to_string(),
            face_up: None,
            vel: DVec3::ZERO,
            mass: 0.0,
            clips: vec![],
            off: false,
            statics_age: 99.0,
            body: 0,
        }
    }

    /// Which parts are simulated (true) for this rag doll's `parts` choice.
    pub fn mask(&self, def: &Def) -> Vec<bool> {
        match &self.parts {
            None => vec![true; def.segs.len()],
            Some(list) => def
                .segs
                .iter()
                .map(|s| list.iter().any(|p| p == s.name || (p == "upper" && s.upper) || (p == "lower" && !s.upper && s.parent.is_some()) || (p == "arms" && s.name.contains("_arm_")) || (p == "legs" && s.name.contains("_leg_"))))
                .collect(),
        }
    }

    /// The strength the drive has now (the set strength, weakened by a recent hit).
    pub fn drive(&self) -> f32 {
        (self.strength * (1.0 - self.hit)).clamp(0.0, 1.0)
    }

    /// Build the simulation from the current pose's part frames (site frame).
    pub fn start(&mut self, def: Arc<Def>, start: Vec<Xf>, scale: f32) {
        let mask = self.mask(&def);
        let dynamic: Vec<bool> = if self.mode == Mode::Full { vec![true; def.segs.len()] } else { mask.iter().enumerate().map(|(i, m)| *m && (self.parts.is_none() || def.segs[i].parent.is_some())).collect() };
        let h = def.height * scale;
        let mass = if self.mass > 0.0 { self.mass } else { HUMAN_MASS * (h as f64 / 1.75).powi(3) };
        let mut sim = Sim::new(&def, &start, scale, mass, self.vel, &dynamic);
        for imp in std::mem::take(&mut self.pending) {
            let i = match (&imp.part, imp.point) {
                (Some(n), _) => def.segs.iter().position(|s| s.name == n || s.name.starts_with(n.as_str())).unwrap_or(0),
                (None, Some(p)) => sim.nearest(p.as_vec3()),
                _ => def.segs.iter().position(|s| s.name == "chest").unwrap_or(0),
            };
            sim.impulse(i, imp.vector, imp.point);
        }
        self.targets = start.clone();
        self.bodies = start;
        self.def = Some(def);
        self.sim = Some(sim);
        self.phase = Phase::Active;
    }

    /// Advance the simulation by `dt` (substeps of [`STEP`]); returns events to report.
    pub fn advance(&mut self, dt: f32, g: f64) -> Vec<&'static str> {
        let mut ev = vec![];
        self.t += dt;
        let Some(sim) = self.sim.as_mut() else { return ev };
        if matches!(self.phase, Phase::Active | Phase::Settled) {
            let n = ((dt as f64 / STEP).ceil() as usize).clamp(1, 8);
            let h = dt as f64 / n as f64;
            let drive = (self.mode == Mode::Powered || self.parts.is_some()) && self.targets.len() == sim.bodies.len();
            let strength = if self.mode == Mode::Powered { (self.strength * (1.0 - self.hit)).clamp(0.0, 1.0) } else { 0.0 };
            for _ in 0..n {
                sim.step(h, g, if drive { Some((&self.targets, strength)) } else { None });
            }
            self.bodies = sim.all();
            self.hit = (self.hit - dt / self.recover.max(0.05)).max(0.0);
            let (v, w) = sim.fastest();
            if v < STILL_V && w < STILL_W {
                self.still += dt;
            } else {
                self.still = 0.0;
                if self.phase == Phase::Settled && v > STILL_V * 4.0 {
                    self.phase = Phase::Active;
                    self.settled_for = 0.0;
                }
            }
            if self.mode == Mode::Full && self.phase == Phase::Active && self.still >= SETTLE_S {
                self.phase = Phase::Settled;
                self.settled_for = 0.0;
                if let Some(d) = &self.def {
                    self.face_up = Some(face_up(d, &self.bodies));
                }
                ev.push("ragdoll_settled");
            }
            if self.phase == Phase::Settled {
                self.settled_for += dt;
            }
        }
        ev
    }

    /// Should it start getting up now?
    pub fn wants_getup(&self) -> bool {
        match self.phase {
            Phase::Active | Phase::Settled if self.off => true,
            Phase::Settled => self.get_up && self.settled_for >= self.get_up_delay,
            Phase::Active if self.mode == Mode::Powered && self.auto_off => self.hit <= 0.0 && self.t > 0.3,
            _ => false,
        }
    }

    /// Start blending back to the animation. `clip` is a get-up clip (index, seconds) for a full rag doll.
    pub fn begin_getup(&mut self, clip: Option<(usize, f32, String)>) {
        let full = self.mode == Mode::Full;
        let (dur, c, name) = match clip {
            Some((i, secs, n)) if full => (secs.max(0.5) + 0.3, Some((i, secs)), Some(n)),
            _ if full => (1.4, None, None),
            _ => (0.35, None, None),
        };
        self.getup = Some(GetUp { t: 0.0, dur, clip: c, clip_name: name, from: None });
        self.phase = Phase::GettingUp;
    }

    /// For a pose stage: the animated pose `anim` placed at `place` becomes the target; returns the pose to
    /// show and whether the rag doll is done (got up). `clip_pose(i, t)` samples a clip of the model.
    pub fn pose(&mut self, rig: &Rig, place: Xf, anim: &[Trs], clip_pose: &dyn Fn(usize, f32) -> Option<Vec<Trs>>, dt: f32) -> (Option<Vec<Trs>>, bool) {
        let Some(def) = self.def.clone() else { return (None, false) };
        self.targets = bodies_from_pose(&def, rig, place, anim);
        match self.phase {
            Phase::Starting => (None, false),
            Phase::Active | Phase::Settled => {
                let mask = if self.mode == Mode::Full { None } else { Some(self.mask(&def)) };
                (Some(pose_from_bodies(&def, rig, place, &self.bodies, anim, mask.as_deref())), false)
            }
            Phase::GettingUp => {
                let mask = if self.mode == Mode::Full { None } else { Some(self.mask(&def)) };
                let g = self.getup.get_or_insert(GetUp { t: 0.0, dur: 0.35, clip: None, clip_name: None, from: None });
                if g.from.is_none() {
                    g.from = Some(pose_from_bodies(&def, rig, place, &self.bodies, anim, mask.as_deref()));
                    self.sim = None;
                }
                g.t += dt;
                let from = g.from.as_ref().unwrap();
                let out = match g.clip {
                    Some((ci, secs)) => {
                        // into the clip's first pose, play it, then blend into the animation over its last 0.3 s
                        let tc = g.t.min(secs);
                        let clip = clip_pose(ci, tc).unwrap_or_else(|| anim.to_vec());
                        let w_in = smoothstep(g.t / 0.25);
                        let w_out = smoothstep((g.t - secs) / 0.3);
                        blend(&blend(from, &clip, w_in), anim, w_out)
                    }
                    None => blend(from, anim, smoothstep(g.t / g.dur)),
                };
                (Some(out), g.t >= g.dur)
            }
        }
    }

    pub fn state_json(&self) -> Value {
        let def = self.def.as_deref();
        let parts: Vec<Value> = match (def, &self.sim) {
            (Some(d), Some(sim)) => d
                .segs
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let b = sim.body(i);
                    let (v, _) = sim.velocity(i);
                    json!({"name": s.name, "mass_kg": r2(s.share as f64 * sim.mass), "length_m": r2((s.length * sim.scale) as f64), "position": [r2(b.t.x as f64), r2(b.t.y as f64), r2(b.t.z as f64)], "speed": r2(v.length()), "simulated": sim.is_dynamic(i),
                           "joint": match s.joint { JointKind::Root => "root", JointKind::Ball => "ball", JointKind::Hinge => "hinge" }})
                })
                .collect(),
            (Some(d), None) => d.segs.iter().map(|s| json!({"name": s.name, "share": r2(s.share as f64)})).collect(),
            _ => vec![],
        };
        let pelvis = self.bodies.first().map(|b| json!([r2(b.t.x as f64), r2(b.t.y as f64), r2(b.t.z as f64)]));
        json!({
            "mode": self.mode.name(), "phase": self.phase.name(), "strength": self.strength, "drive": if self.mode == Mode::Powered { r2(self.drive() as f64) } else { 0.0 },
            "parts_simulated": self.parts.clone().map(Value::from).unwrap_or(json!("all")),
            "get_up": self.get_up, "auto_off": self.auto_off, "seconds": r2(self.t as f64), "still_s": r2(self.still as f64), "reason": self.reason,
            "face": self.face_up.map(|u| if u { "up" } else { "down" }), "pelvis": pelvis,
            "mass_kg": self.sim.as_ref().map(|s| r2(s.mass)), "joints": self.sim.as_ref().map(|s| s.joints), "height_m": def.zip(self.sim.as_ref()).map(|(d, s)| r2((d.height * s.scale) as f64)), "hip_height_m": def.zip(self.sim.as_ref()).map(|(d, s)| r2((d.hip_height * s.scale) as f64)),
            "get_up_clip": self.getup.as_ref().and_then(|g| g.clip_name.clone()),
            "parts": parts,
        })
    }
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// Every rag doll, by entity id ([`PLAYER`] for the built-in body).
#[derive(Default)]
pub struct Ragdolls {
    pub ents: HashMap<u32, Ragdoll>,
    /// rag doll definitions by model key
    pub defs: HashMap<String, Arc<Def>>,
    /// the player's lowest vertical speed in the air, and its velocity then (fall detection)
    pub air_min: f64,
    pub air_vel: DVec3,
}

impl Ragdolls {
    /// Is a rag doll at work on this entity (it must be posed every frame)?
    pub fn active(&self, id: u32) -> bool {
        self.ents.contains_key(&id)
    }

    pub fn def_for(&mut self, key: &str, rig: &Rig) -> Result<Arc<Def>, String> {
        if let Some(d) = self.defs.get(key) {
            return Ok(d.clone());
        }
        let d = Arc::new(build(rig)?);
        if self.defs.len() > 128 {
            self.defs.clear();
        }
        self.defs.insert(key.to_string(), d.clone());
        Ok(d)
    }
}

// ------------------------------------------------------------------ engine glue

use crate::engine::Engine;

/// The rig of the built-in mannequin.
pub fn mannequin_rig() -> Arc<Rig> {
    static RIG: std::sync::OnceLock<Arc<Rig>> = std::sync::OnceLock::new();
    RIG.get_or_init(|| {
        let (skel, map) = crate::character::mannequin::skeleton();
        Arc::new(Rig::new(skel, map))
    })
    .clone()
}

/// Does the player's body lie in a rag doll (so the player cannot move)?
pub fn player_locked(e: &Engine) -> bool {
    let key = player_key(e);
    e.anims.ragdolls.ents.get(&key).is_some_and(|r| r.mode == Mode::Full || r.phase == Phase::GettingUp && r.mode == Mode::Full)
}

/// The key of the player's rag doll: the glTF body entity, or [`PLAYER`] for the mannequin.
pub fn player_key(e: &Engine) -> u32 {
    e.character.body_entity.filter(|_| !e.character.cfg.model.is_empty()).unwrap_or(PLAYER)
}

fn gravity(e: &Engine, b: usize, y: f64) -> f64 {
    let body = &e.cosmos.bodies[b];
    let gm = crate::universe::G_CONST * body.mass;
    let r = body.def.radius;
    gm / (r + y).max(r * 0.5).powi(2) * e.settings.gravity_scale as f64
}

/// Start (or change) a rag doll. Returns what was done.
pub fn start(e: &mut Engine, key: u32, mode: Mode, reason: &str, vel: DVec3, opts: &Value) -> Value {
    let now = e.time;
    let b = if key == PLAYER { e.frame_body } else { entity_body(e, key).unwrap_or(e.frame_body) };
    let rd = e.anims.ragdolls.ents.entry(key).or_insert_with(|| Ragdoll::new(mode, reason));
    let fresh = rd.phase == Phase::Starting && rd.sim.is_none() && rd.t == 0.0;
    if rd.phase == Phase::GettingUp {
        // knocked down again while getting up
        *rd = Ragdoll::new(mode, reason);
    }
    rd.body = b;
    if rd.mode != mode {
        rd.mode = mode;
        if mode == Mode::Full {
            if let Some(sim) = rd.sim.as_mut() {
                for i in 0..sim.bodies.len() {
                    sim.set_dynamic(i, true);
                }
            }
            rd.parts = None;
            rd.get_up = true;
            rd.auto_off = false;
        }
    }
    rd.reason = reason.to_string();
    rd.off = false;
    if vel != DVec3::ZERO {
        rd.vel = vel;
    }
    if let Some(s) = opts.get("strength").and_then(Value::as_f64) {
        rd.strength = s.clamp(0.0, 1.0) as f32;
    }
    if let Some(g) = opts.get("get_up").and_then(Value::as_bool) {
        rd.get_up = g;
    }
    if let Some(d) = opts.get("get_up_delay").and_then(Value::as_f64) {
        rd.get_up_delay = d.clamp(0.0, 600.0) as f32;
    }
    if let Some(r) = opts.get("recover").and_then(Value::as_f64) {
        rd.recover = r.clamp(0.05, 30.0) as f32;
    }
    if let Some(m) = opts.get("mass").and_then(Value::as_f64) {
        rd.mass = m.clamp(1.0, 5000.0);
    }
    if mode == Mode::Powered {
        match opts.get("bones") {
            Some(Value::String(s)) if s == "all" => rd.parts = None,
            Some(Value::String(s)) => rd.parts = Some(vec![s.clone()]),
            Some(Value::Array(a)) => rd.parts = Some(a.iter().filter_map(|v| v.as_str().map(String::from)).collect()),
            _ => {}
        }
        if let Some(def) = rd.def.clone() {
            let mask = rd.mask(&def);
            let all = rd.parts.is_none();
            if let Some(sim) = rd.sim.as_mut() {
                for (i, m) in mask.iter().enumerate() {
                    sim.set_dynamic(i, *m && (all || def.segs[i].parent.is_some()));
                }
            }
        }
    }
    let phase = rd.phase.name();
    if fresh {
        e.anims.wanted.insert(key);
        e.agent.emit(now, "ragdoll_started", json!({"id": if key == PLAYER { json!("player") } else { json!(key) }, "mode": mode.name(), "reason": reason}));
    }
    json!({"mode": mode.name(), "phase": phase, "started": fresh})
}

/// Push a rag doll (starts a powered hit reaction when the character has none). Returns whether it knocked
/// the character down.
pub fn push(e: &mut Engine, key: u32, imp: Impulse) -> bool {
    if !e.anims.ragdolls.ents.contains_key(&key) {
        start(e, key, Mode::Powered, "hit", DVec3::ZERO, &json!({"bones": "upper"}));
        if let Some(r) = e.anims.ragdolls.ents.get_mut(&key) {
            r.auto_off = true;
        }
    }
    let knock = e.settings.ragdoll_knockdown as f64;
    let rd = e.anims.ragdolls.ents.get_mut(&key).unwrap();
    let mass = rd.sim.as_ref().map(|s| s.mass).unwrap_or(if rd.mass > 0.0 { rd.mass } else { HUMAN_MASS });
    let dv = imp.vector.length() / mass.max(1.0);
    rd.hit = (rd.hit + (dv / knock.max(0.1)) as f32).min(1.0);
    let down = rd.mode == Mode::Powered && knock > 0.0 && dv >= knock;
    match (rd.sim.as_mut(), rd.def.as_ref()) {
        (Some(sim), Some(def)) => {
            let i = match (&imp.part, imp.point) {
                (Some(n), _) => def.segs.iter().position(|s| s.name == n || s.name.starts_with(n.as_str())).unwrap_or(0),
                (None, Some(p)) => sim.nearest(p.as_vec3()),
                _ => def.segs.iter().position(|s| s.name == "chest").unwrap_or(0),
            };
            if !sim.is_dynamic(i) {
                sim.set_dynamic(i, true);
            }
            sim.impulse(i, imp.vector, imp.point);
        }
        _ => rd.pending.push(imp),
    }
    if down {
        start(e, key, Mode::Full, "knocked down", DVec3::ZERO, &json!({"get_up": true}));
    }
    down
}

fn entity_body(e: &Engine, id: u32) -> Option<usize> {
    let c = e.scripts.ctx.borrow();
    let x = c.entities.iter().find(|x| x.id == id)?;
    Some(e.body_index(&x.body).unwrap_or(e.cosmos.home))
}

/// Every frame, before the characters are posed: script requests, falls and vehicle hits, then one physics
/// step of every rag doll, settling and getting up.
pub fn step_all(e: &mut Engine, dt: f32) {
    script_requests(e);
    detect_player_fall(e);
    vehicle_hits(e);
    if e.anims.ragdolls.ents.is_empty() || dt <= 0.0 {
        return;
    }
    let now = e.time;
    let keys: Vec<u32> = e.anims.ragdolls.ents.keys().copied().collect();
    let player = player_key(e);
    for key in keys {
        // the entity went away
        if key != PLAYER && !e.scripts.ctx.borrow().entities.iter().any(|x| x.id == key) {
            e.anims.ragdolls.ents.remove(&key);
            e.anims.wanted.remove(&key);
            continue;
        }
        let Some(mut rd) = e.anims.ragdolls.ents.remove(&key) else { continue };
        let b = rd.body.min(e.cosmos.bodies.len() - 1);
        if let Some(sim) = rd.sim.as_mut() {
            let centre = rd.bodies.first().map(|x| x.t.as_dvec3()).unwrap_or_default();
            let stamps = &e.body_stamps[b];
            let version = Arc::as_ptr(stamps) as usize;
            let ground = |x: f64, z: f64| e.ground_on(b, x, z) as f64;
            sim.ensure_ground(centre, version, &ground);
            rd.statics_age += dt;
            if rd.statics_age > 0.5 {
                rd.statics_age = 0.0;
                sim.set_statics(statics_near(e, b, centre, key));
            }
        }
        let g = gravity(e, b, rd.bodies.first().map(|x| x.t.y as f64).unwrap_or(0.0));
        let events = rd.advance(dt, g);
        let id_json = if key == PLAYER { json!("player") } else { json!(key) };
        for ev in events {
            let p = rd.bodies.first().map(|x| x.t).unwrap_or_default();
            e.agent.emit(now, ev, json!({"id": id_json, "position": [r2(p.x as f64), r2(p.y as f64), r2(p.z as f64)], "face": rd.face_up.map(|u| if u { "up" } else { "down" }), "seconds": r2(rd.t as f64)}));
        }
        if rd.wants_getup() {
            let clip = if rd.mode == Mode::Full {
                let up = rd.face_up.unwrap_or_else(|| rd.def.as_ref().map(|d| face_up(d, &rd.bodies)).unwrap_or(true));
                rd.face_up = Some(up);
                relocate(e, key, &rd, up);
                getup_clip(&rd.clips, up).and_then(|i| clip_seconds(e, key, i).map(|s| (i, s, rd.clips[i].clone())))
            } else {
                None
            };
            rd.begin_getup(clip);
        }
        // the player follows the lying body (the camera with it); it cannot walk meanwhile
        if (key == player || key == PLAYER) && rd.mode == Mode::Full && matches!(rd.phase, Phase::Active | Phase::Settled) && key == player {
            if let Some(p) = rd.bodies.first() {
                let site = e.sites[e.frame_body];
                let gy = e.ground_on(e.frame_body, p.t.x as f64, p.t.z as f64) as f64;
                e.player.pos = site.to_body(DVec3::new(p.t.x as f64, gy, p.t.z as f64));
                e.player.vel = DVec3::ZERO;
            }
        }
        e.anims.ragdolls.ents.insert(key, rd);
    }
}

fn clip_seconds(e: &Engine, key: u32, clip: usize) -> Option<f32> {
    let mesh = if key == PLAYER { return None } else { e.scripts.ctx.borrow().entities.iter().find(|x| x.id == key)?.mesh.clone() };
    let m = e.anims.models.get(&mesh)?.as_ref().ok()?;
    m.clips.get(clip).map(|c| c.duration)
}

/// Move the character to where its body lies, facing the way it will stand up.
fn relocate(e: &mut Engine, key: u32, rd: &Ragdoll, face_up: bool) {
    let Some(def) = rd.def.as_ref() else { return };
    let (Some(pelvis), Some(head)) = (rd.bodies.first(), def.segs.iter().position(|s| s.name == "head").or(def.segs.len().checked_sub(1)).and_then(|i| rd.bodies.get(i))) else { return };
    let mut dir = head.t - pelvis.t;
    dir.y = 0.0;
    let dir = dir.normalize_or(Vec3::Z) * if face_up { -1.0 } else { 1.0 };
    let (x, z) = (pelvis.t.x, pelvis.t.z);
    let player = player_key(e);
    if key == PLAYER || key == player {
        let site = e.sites[e.frame_body];
        let gy = e.ground_on(e.frame_body, x as f64, z as f64) as f64;
        let pb = site.to_body(DVec3::new(x as f64, gy, z as f64));
        e.player.pos = pb;
        e.player.vel = DVec3::ZERO;
        let (ex, _, ez) = site.axes_at(pb);
        let f = ex * dir.x as f64 + ez * dir.z as f64;
        e.character.facing = f.normalize_or(e.character.facing);
        if key != PLAYER {
            // the glTF body entity follows the player in character::sync_body
        }
        return;
    }
    let b = rd.body;
    let gy = e.ground_on(b, x as f64, z as f64);
    let yaw = dir.x.atan2(dir.z).to_degrees();
    let mut c = e.scripts.ctx.borrow_mut();
    if let Some(ent) = c.entities.iter_mut().find(|x| x.id == key) {
        ent.position[0] = x;
        ent.position[2] = z;
        if !ent.snap_to_ground {
            ent.position[1] = gy;
        }
        ent.rotation[0] = yaw;
    }
}

/// Colliders of the static entities near a rag doll.
fn statics_near(e: &Engine, b: usize, centre: DVec3, me: u32) -> Vec<rp::Collider> {
    let c = e.scripts.ctx.borrow();
    let player_body = e.character.body_entity;
    c.entities
        .iter()
        .filter(|x| x.id != me && Some(x.id) != player_body && x.collider && !x.dynamic && !x.hidden && !x.mesh.starts_with("tree:") && e.body_index(&x.body).unwrap_or(e.cosmos.home) == b)
        .filter(|x| !e.anims.inst.contains_key(&x.id))
        .filter_map(|x| {
            let mut p = DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64);
            if x.snap_to_ground {
                p.y += e.ground_on(b, p.x, p.z) as f64;
            }
            let size = x.scale.iter().fold(0.0f32, |a, s| a.max(s.abs())) as f64;
            ((p - centre).length() < 4.0 + size).then(|| crate::rigid::collider_at(x, p))
        })
        .take(48)
        .collect()
}

/// The pose stage for one glTF entity (after IK in `anim::tick`): the physics pose wins by weight.
pub fn apply_entity(e: &mut Engine, id: u32, model: &crate::anim::Model, pose: &mut [Trs], dt: f32) {
    if !e.anims.ragdolls.ents.contains_key(&id) {
        return;
    }
    let (ent, key) = {
        let c = e.scripts.ctx.borrow();
        let Some(x) = c.entities.iter().find(|x| x.id == id) else { return };
        (x.clone(), x.mesh.clone())
    };
    let overrides = ent.data.get("humanoid_map").filter(|v| v.is_object()).cloned();
    let rig = match crate::ik::rig_for(&mut e.anims.ik, &key, model, overrides.as_ref()) {
        Ok(r) => r,
        Err(err) => {
            fail(e, id, err);
            return;
        }
    };
    if rig.skel.len() != pose.len() {
        return;
    }
    let (place, _) = crate::ik::placement(e, &ent);
    let def = match e.anims.ragdolls.def_for(&format!("{key}#{}", overrides.map(|o| o.to_string()).unwrap_or_default()), &rig) {
        Ok(d) => d,
        Err(err) => {
            fail(e, id, err);
            return;
        }
    };
    let clips: Vec<String> = model.clips.iter().map(|c| c.name.clone()).collect();
    let sample = |i: usize, t: f32| -> Option<Vec<Trs>> { (i < model.clips.len()).then(|| model.pose(Some(i), t)) };
    run_pose(e, id, &rig, def, clips, place, pose, &sample, dt);
}

fn fail(e: &mut Engine, id: u32, err: String) {
    e.anims.ragdolls.ents.remove(&id);
    e.anims.wanted.remove(&id);
    e.console.print(format!("ragdoll on entity {id}: {err}"));
}

/// The pose stage for any character: build the rag doll on its first frame, then override the pose.
#[allow(clippy::too_many_arguments)]
pub fn run_pose(e: &mut Engine, key: u32, rig: &Rig, def: Arc<Def>, clips: Vec<String>, place: Xf, pose: &mut [Trs], sample: &dyn Fn(usize, f32) -> Option<Vec<Trs>>, dt: f32) {
    let now = e.time;
    let Some(rd) = e.anims.ragdolls.ents.get_mut(&key) else { return };
    if rd.def.is_none() || rd.phase == Phase::Starting {
        let start = bodies_from_pose(&def, rig, place, pose);
        rd.clips = clips;
        rd.start(def, start, place.s);
    }
    let (out, done) = rd.pose(rig, place, pose, sample, dt);
    if let Some(p) = out
        && p.len() == pose.len() {
            pose.copy_from_slice(&p);
        }
    if done {
        let r = e.anims.ragdolls.ents.remove(&key).unwrap();
        e.anims.wanted.remove(&key);
        let at = place.t;
        e.agent.emit(now, "got_up", json!({"id": if key == PLAYER { json!("player") } else { json!(key) }, "position": [r2(at.x as f64), r2(at.y as f64), r2(at.z as f64)], "clip": r.getup.and_then(|g| g.clip_name), "seconds": r2(r.t as f64)}));
    }
}

/// The player's mannequin pose (local transforms of `mannequin::skeleton`) through the rag doll stage.
pub fn apply_player(e: &mut Engine, place: Xf, pose: &mut [Trs], dt: f32) {
    if !e.anims.ragdolls.ents.contains_key(&PLAYER) {
        return;
    }
    let rig = mannequin_rig();
    let def = match e.anims.ragdolls.def_for("#mannequin", &rig) {
        Ok(d) => d,
        Err(_) => return,
    };
    run_pose(e, PLAYER, &rig, def, vec![], place, pose, &|_, _| None, dt);
}

/// The player landed hard after a long fall: rag doll (third person, `ragdoll_fall_height` > 0).
fn detect_player_fall(e: &mut Engine) {
    let h = e.settings.ragdoll_fall_height as f64;
    let third = e.settings.view == "third" && e.vehicles.driving.is_none() && e.player.mode == crate::player::Mode::Walk;
    let vy = e.player.vel.dot(e.player.up);
    let rd = &mut e.anims.ragdolls;
    if !third || h <= 0.0 || e.player.swimming || e.player.in_water {
        rd.air_min = 0.0;
        return;
    }
    if !e.player.on_ground {
        if vy < rd.air_min {
            rd.air_min = vy;
            rd.air_vel = e.player.vel;
        }
        return;
    }
    let fall = -rd.air_min;
    rd.air_min = 0.0;
    let g = gravity(e, e.frame_body, (e.player.pos.length() - e.cosmos.bodies[e.frame_body].def.radius).max(0.0));
    let need = (2.0 * g * h).sqrt();
    let key = player_key(e);
    if fall > need && !e.anims.ragdolls.ents.contains_key(&key) {
        let site = e.sites[e.frame_body];
        let (ex, eu, ez) = site.axes_at(e.player.pos);
        let v = e.anims.ragdolls.air_vel;
        let local = DVec3::new(v.dot(ex), v.dot(eu).max(-6.0) * 0.3, v.dot(ez));
        start(e, key, Mode::Full, "fall", local, &json!({"get_up": true}));
        let now = e.time;
        e.agent.emit(now, "player_fell", json!({"speed": r2(fall), "height_equivalent_m": r2(fall * fall / (2.0 * g))}));
    }
}

/// Vehicles that hit a character faster than `ragdoll_vehicle_speed` knock it down (the player in third person,
/// and humanoid glTF entities). The car is not slowed by it.
fn vehicle_hits(e: &mut Engine) {
    let min_speed = e.settings.ragdoll_vehicle_speed as f64;
    if min_speed <= 0.0 || e.vehicles.list.is_empty() {
        return;
    }
    let fb = e.frame_body;
    let site = e.sites[fb];
    // characters: (key, feet in the site frame)
    let mut people: Vec<(u32, DVec3)> = vec![];
    let pk = player_key(e);
    if e.settings.view == "third" && e.vehicles.driving.is_none() && !e.anims.ragdolls.ents.contains_key(&pk) {
        people.push((pk, site.to_local(e.player.pos)));
    }
    {
        let c = e.scripts.ctx.borrow();
        for (id, inst) in e.anims.inst.iter() {
            if Some(*id) == e.character.body_entity || e.anims.ragdolls.ents.contains_key(id) {
                continue;
            }
            if !e.anims.ik.rigs.get(&inst.mesh).is_some_and(|r| r.map.is_humanoid()) {
                continue;
            }
            if let Some(x) = c.entities.iter().find(|x| x.id == *id && e.body_index(&x.body).unwrap_or(e.cosmos.home) == fb) {
                let mut p = DVec3::new(x.position[0] as f64, x.position[1] as f64, x.position[2] as f64);
                if x.snap_to_ground {
                    p.y += e.ground_on(fb, p.x, p.z) as f64;
                }
                people.push((*id, p));
            }
        }
    }
    if people.is_empty() {
        return;
    }
    let mut hits = vec![];
    for v in e.vehicles.list.iter().filter(|v| v.body == fb && v.lv.level != crate::vehicle::levels::Level::Abstract) {
        let vel = v.sim.com_v;
        let speed = vel.length();
        if speed < min_speed {
            continue;
        }
        let near: Vec<&(u32, DVec3)> = people.iter().filter(|(_, p)| p.distance(v.sim.com) < 9.0).collect();
        if near.is_empty() {
            continue;
        }
        let (f, o) = crate::vehicle::editor::car_frame(&v.sim);
        let ft = f.transpose();
        let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
        for x in &v.sim.x {
            let l = ft * (*x - o);
            lo = lo.min(l);
            hi = hi.max(l);
        }
        for (key, feet) in near {
            // a capsule from the ankles to the chest, 0.3 m round
            let hit = [0.25, 0.9, 1.4].iter().any(|h| {
                let l = ft * (*feet + DVec3::Y * *h - o);
                l.cmpge(lo - DVec3::splat(0.3)).all() && l.cmple(hi + DVec3::splat(0.3)).all()
            });
            if hit {
                hits.push((*key, v.id, vel));
            }
        }
    }
    for (key, vid, vel) in hits {
        let throw = vel * 0.85 + DVec3::Y * (vel.length() * 0.25).min(4.0);
        start(e, key, Mode::Full, "vehicle", throw, &json!({"get_up": true}));
        let now = e.time;
        e.agent.emit(now, "vehicle_hit_character", json!({"id": if key == PLAYER { json!("player") } else { json!(key) }, "vehicle": vid, "speed_ms": r2(vel.length())}));
    }
}

/// `ragdoll(id, mode)` calls from scripts.
fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().ragdoll_requests);
    for (id, mode) in reqs {
        let key = if id < 0 { player_key(e) } else { id as u32 };
        if let Err(err) = set_mode(e, key, &mode, &json!({})) {
            e.console.print(format!("[script] ragdoll({id}, \"{mode}\"): {err}"));
        }
    }
}

/// Switch a character's rag doll: "full", "powered" or "off".
pub fn set_mode(e: &mut Engine, key: u32, mode: &str, p: &Value) -> Result<Value, String> {
    match mode {
        "full" => Ok(start(e, key, Mode::Full, p.get("reason").and_then(Value::as_str).unwrap_or("tool"), vel_of(p), p)),
        "powered" => Ok(start(e, key, Mode::Powered, p.get("reason").and_then(Value::as_str).unwrap_or("tool"), vel_of(p), p)),
        "off" => {
            let Some(rd) = e.anims.ragdolls.ents.get_mut(&key) else { return Ok(json!({"mode": "off", "phase": "none"})) };
            if rd.phase == Phase::Starting {
                e.anims.ragdolls.ents.remove(&key);
                e.anims.wanted.remove(&key);
                return Ok(json!({"mode": "off", "phase": "none"}));
            }
            if rd.phase != Phase::GettingUp {
                rd.off = true;
            }
            Ok(json!({"mode": rd.mode.name(), "phase": "getting_up"}))
        }
        m => Err(format!("mode must be full, powered or off (not '{m}')")),
    }
}

fn vel_of(p: &Value) -> DVec3 {
    p.get("velocity").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok()).map(DVec3::from).unwrap_or(DVec3::ZERO)
}

/// Entity id or "player" from a tool's `id`.
fn key_of(e: &Engine, p: &Value) -> Result<u32, String> {
    match p.get("id") {
        None | Some(Value::Null) => Ok(player_key(e)),
        Some(Value::String(s)) if s == "player" => Ok(player_key(e)),
        Some(v) => {
            let id = v.as_u64().ok_or("id must be an entity id or \"player\"")? as u32;
            let c = e.scripts.ctx.borrow();
            let x = c.entities.iter().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
            if Some(id) == e.character.body_entity {
                return Ok(id);
            }
            let m = x.mesh.to_ascii_lowercase();
            if !(m.ends_with(".glb") || m.ends_with(".gltf")) {
                return Err(format!("entity {id} ({}) is not a glTF model: rag dolls need a skinned humanoid", x.mesh));
            }
            Ok(id)
        }
    }
}

/// Check up front that an entity is a humanoid that can ragdoll.
fn check_humanoid(e: &mut Engine, key: u32) -> Result<(), String> {
    if key == PLAYER {
        return Ok(());
    }
    let (mesh, data) = {
        let c = e.scripts.ctx.borrow();
        let x = c.entities.iter().find(|x| x.id == key).ok_or(format!("no entity {key}"))?;
        (x.mesh.clone(), x.data.get("humanoid_map").filter(|v| v.is_object()).cloned())
    };
    let model = e.anims.model(&mesh).map_err(|err| format!("entity {key}: {err}"))?;
    let rig = crate::ik::rig_for(&mut e.anims.ik, &mesh, &model, data.as_ref())?;
    build(&rig).map(|_| ())
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, boolean, num, obj, string, vec3, Tool};
    vec![
        Tool::new("ragdoll", "animation", "Rag doll a character: full (limp: death, a big hit, a fall; gets up by itself once it lies still unless get_up is false), powered (an active rag doll: every part is driven towards the animated pose with strength 0..1, so pushes make it stagger and recover; a push above ragdoll_knockdown m/s of the whole body knocks it down) or off (blend back to the animation; from a full rag doll through a get-up clip when the model has one, face up or down). bones limits a powered rag doll to part of the body (upper, lower, arms, legs or part names) for hit reactions. impulse pushes a part (or the part nearest a point); with no mode on a character that is not ragdolled it is a hit reaction (upper body, recovers and switches off). Works on any humanoid glTF entity and on the player's body (id \"player\", also the built-in mannequin). Events ragdoll_started, ragdoll_settled, got_up.")
            .param(any("id", "Entity id of a humanoid glTF model, or \"player\" (default)."))
            .param(string("mode", "full, powered or off.").choices(&["full", "powered", "off"]))
            .param(num("strength", "Powered: how hard the parts follow the animation, 0 (limp) to 1 (default 1).").range(0.0, 1.0))
            .param(obj("impulse", "{vector: [x, y, z] N s, part: pelvis|spine|chest|head|upper_arm_l|lower_arm_r|upper_leg_l|lower_leg_r..., or point: [x, y, z] (the nearest part, pushed there)}. 75 kg pushed with 150 N s moves at 2 m/s."))
            .param(any("bones", "Powered: which parts are simulated: \"all\" (default), \"upper\", \"lower\", \"arms\", \"legs\", or a list of part names."))
            .param(boolean("get_up", "Full: get up once it lies still (default true; false stays down, e.g. dead)."))
            .param(num("get_up_delay", "Seconds to lie still before getting up (default 1).").range(0.0, 600.0))
            .param(num("recover", "Seconds a hit's weakening takes to wear off (default 1.2).").range(0.05, 30.0))
            .param(vec3("velocity", "Start velocity of the whole body [x, y, z] m/s (e.g. thrown)."))
            .param(num("mass", "Body mass in kg (default 75 kg for 1.75 m, scaled with the cube of the height).").range(1.0, 5000.0))
            .returns("{id, mode, phase, started, knocked_down?}")
            .read_only()
            .run(|e, p| {
                let key = key_of(e, p)?;
                check_humanoid(e, key)?;
                let mode = p.get("mode").and_then(Value::as_str);
                let mut out = match mode {
                    Some(m) => set_mode(e, key, m, p)?,
                    None if p.get("impulse").is_some() => json!({}),
                    None => return Err("pass mode (full, powered, off) or impulse".into()),
                };
                if let Some(imp) = p.get("impulse").filter(|v| !v.is_null()) {
                    let vector: [f64; 3] = serde_json::from_value(imp.get("vector").cloned().unwrap_or(Value::Null)).map_err(|_| "impulse.vector must be [x, y, z] (N s)")?;
                    let point = imp.get("point").and_then(|v| serde_json::from_value::<[f64; 3]>(v.clone()).ok()).map(DVec3::from);
                    let part = imp.get("part").or(imp.get("bone")).and_then(Value::as_str).map(String::from);
                    if let Some(pn) = &part {
                        let names: Vec<&str> = SPECS.iter().map(|s| s.name).collect();
                        if !names.iter().any(|n| n == pn || n.starts_with(pn.as_str())) {
                            let hint = crate::settings::suggest(pn, names.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                            return Err(format!("no part '{pn}'{hint}; parts: {}", names.join(", ")));
                        }
                    }
                    let down = push(e, key, Impulse { part, point, vector: DVec3::from(vector) });
                    out["knocked_down"] = json!(down);
                    if mode.is_none() {
                        let rd = &e.anims.ragdolls.ents[&key];
                        out["mode"] = json!(rd.mode.name());
                        out["phase"] = json!(rd.phase.name());
                    }
                }
                out["id"] = if key == PLAYER { json!("player") } else { json!(key) };
                Ok(out)
            }),
        Tool::new("ragdoll_state", "animation", "A character's rag doll: mode, phase (starting, active, settled, getting_up), drive strength now, which parts are simulated, each part's mass, joint, position and speed, how long it has been still, whether it lies face up or down, and the get-up clip chosen. Without id: every rag doll.")
            .param(any("id", "Entity id or \"player\"; default: all."))
            .returns("{id, mode, phase, strength, drive, parts: [{name, mass_kg, joint, position, speed, simulated}], face, ...} or {ragdolls: [...]}")
            .read_only()
            .run(|e, p| {
                if p.get("id").is_none_or(Value::is_null) {
                    let list: Vec<Value> = e.anims.ragdolls.ents.iter().map(|(k, r)| {
                        let mut v = r.state_json();
                        v["id"] = if *k == PLAYER { json!("player") } else { json!(k) };
                        v
                    }).collect();
                    return Ok(json!({"ragdolls": list}));
                }
                let key = key_of(e, p)?;
                let mut v = match e.anims.ragdolls.ents.get(&key) {
                    Some(r) => r.state_json(),
                    None => json!({"mode": "off", "phase": "none"}),
                };
                v["id"] = if key == PLAYER { json!("player") } else { json!(key) };
                Ok(v)
            }),
    ]
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::skeleton::tests::humanoid;

    /// A Mixamo-style humanoid rig about 1.75 m tall (the test skeleton of skeleton.rs).
    pub fn rig() -> Rig {
        let s = humanoid(
            ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1", "mixamorig:Spine2", "mixamorig:Neck", "mixamorig:Head", "mixamorig:{s}Shoulder", "mixamorig:{s}Arm", "mixamorig:{s}ForeArm", "mixamorig:{s}Hand", "mixamorig:{s}UpLeg", "mixamorig:{s}Leg", "mixamorig:{s}Foot", "mixamorig:{s}ToeBase"],
            "Left",
            "Right",
            &[],
        );
        let map = crate::skeleton::detect(&s);
        Rig::new(s, map)
    }

    #[test]
    fn builds_a_body_per_major_bone_with_human_masses_and_limits() {
        let r = rig();
        let d = build(&r).unwrap();
        let names: Vec<&str> = d.segs.iter().map(|s| s.name).collect();
        assert_eq!(names, ["pelvis", "spine", "chest", "head", "upper_arm_l", "lower_arm_l", "upper_arm_r", "lower_arm_r", "upper_leg_l", "lower_leg_l", "upper_leg_r", "lower_leg_r"]);
        // parents before children, each part on its own bone
        for (i, s) in d.segs.iter().enumerate() {
            if let Some(p) = s.parent {
                assert!(p < i, "{} hangs from a later part", s.name);
            }
            assert_eq!(r.skel.names[s.bone].contains("Leg") || r.skel.names[s.bone].contains("Arm") || r.skel.names[s.bone].contains("Hips") || r.skel.names[s.bone].contains("Spine") || r.skel.names[s.bone].contains("Head"), true, "{}", r.skel.names[s.bone]);
            assert!(s.radius > 0.0 && s.half > 0.0 && s.half < s.length.max(0.05), "{}: {} {} {}", s.name, s.radius, s.half, s.length);
        }
        let share: f32 = d.segs.iter().map(|s| s.share).sum();
        assert!((share - 1.0).abs() < 1e-4);
        let get = |n: &str| d.segs.iter().find(|s| s.name == n).unwrap();
        // a thigh outweighs a forearm; the trunk is about half the body
        assert!(get("upper_leg_l").share > 3.0 * get("lower_arm_l").share);
        let trunk = get("pelvis").share + get("spine").share + get("chest").share;
        assert!((trunk - 0.497).abs() < 0.02, "trunk {trunk}");
        // knees and elbows are hinges that bend one way, hips and shoulders ball joints
        assert_eq!(get("lower_leg_l").joint, JointKind::Hinge);
        assert_eq!(get("lower_arm_r").joint, JointKind::Hinge);
        assert_eq!(get("upper_leg_r").joint, JointKind::Ball);
        assert_eq!(get("pelvis").joint, JointKind::Root);
        let knee = get("lower_leg_l").limits[0];
        assert!(knee[0] <= 0.0 && knee[0] > -0.1 && knee[1] > 2.0, "{knee:?}");
        // height about 1.75 m (the test skeleton's head is at 1.65 m)
        assert!((d.height - 1.9).abs() < 0.2, "{}", d.height);
        assert!(d.hip_height > 0.8 && d.hip_height < 1.1, "{}", d.hip_height);
        // not a humanoid: refused
        let s = crate::skeleton::tests::build(&[("root", "", [0.0; 3]), ("a", "root", [0.0, 1.0, 0.0])]);
        let m = crate::skeleton::detect(&s);
        assert!(build(&Rig::new(s, m)).is_err());
    }

    #[test]
    fn knee_hinge_bends_the_shin_backwards() {
        let r = rig();
        let d = build(&r).unwrap();
        let knee = d.segs.iter().find(|s| s.name == "lower_leg_l").unwrap();
        // a positive turn about the joint frame's X moves the shin's direction (Y) towards the back
        let q = knee.joint_rest.r;
        let x = q * Vec3::X;
        let y = q * Vec3::Y;
        let bent = Quat::from_axis_angle(x, 0.5) * y;
        assert!(bent.dot(d.forward) < -0.3, "bends back: {bent:?} forward {:?}", d.forward);
        let elbow = d.segs.iter().find(|s| s.name == "lower_arm_l").unwrap();
        let q = elbow.joint_rest.r;
        let bent = Quat::from_axis_angle(q * Vec3::X, 0.5) * (q * Vec3::Y);
        assert!(bent.dot(d.forward) > 0.3, "elbow bends forward: {bent:?}");
        // a hip bends the thigh forward with a positive X
        let hip = d.segs.iter().find(|s| s.name == "upper_leg_l").unwrap();
        let q = hip.joint_rest.r;
        let bent = Quat::from_axis_angle(q * Vec3::X, 0.5) * (q * Vec3::Y);
        assert!(bent.dot(d.forward) > 0.3, "hip flexes forward: {bent:?}");
    }

    #[test]
    fn pose_round_trips_through_the_bodies() {
        let r = rig();
        let d = build(&r).unwrap();
        let place = Xf { t: Vec3::new(3.0, 10.0, -2.0), r: Quat::from_rotation_y(0.7), s: 1.0 };
        // a pose with a bent knee and a turned spine
        let mut pose = r.skel.rest.clone();
        let knee = r.map.get("lower_leg_l").unwrap();
        pose[knee].r = Quat::from_rotation_x(0.6);
        let spine = r.map.get("spine").unwrap();
        pose[spine].r = Quat::from_rotation_y(0.3);
        let bodies = bodies_from_pose(&d, &r, place, &pose);
        assert_eq!(bodies.len(), d.segs.len());
        let back = pose_from_bodies(&d, &r, place, &bodies, &r.skel.rest, None);
        let w1 = r.skel.world(&pose);
        let w2 = r.skel.world(&back);
        for s in &d.segs {
            assert!(w1[s.bone].t.distance(w2[s.bone].t) < 1e-3, "{} at {:?} vs {:?}", s.name, w1[s.bone].t, w2[s.bone].t);
            assert!(w1[s.bone].r.angle_between(w2[s.bone].r) < 1e-3, "{}", s.name);
        }
        // a mask keeps the animated pose for the parts left out
        let mask: Vec<bool> = d.segs.iter().map(|s| s.upper).collect();
        let part = pose_from_bodies(&d, &r, place, &bodies, &r.skel.rest, Some(&mask));
        assert_eq!(part[knee].r, Quat::IDENTITY);
        assert!(part[spine].r.angle_between(pose[spine].r) < 1e-3);
    }

    fn standing(r: &Rig, d: &Def, place: Xf) -> Vec<Xf> {
        bodies_from_pose(d, r, place, &r.skel.rest)
    }

    #[test]
    fn full_ragdoll_falls_down_settles_and_respects_the_knee() {
        let r = rig();
        let d = Arc::new(build(&r).unwrap());
        let place = Xf { t: Vec3::new(0.0, 0.0, 0.0), r: Quat::IDENTITY, s: 1.0 };
        let mut rd = Ragdoll::new(Mode::Full, "test");
        rd.start(d.clone(), standing(&r, &d, place), 1.0);
        let sim = rd.sim.as_mut().unwrap();
        sim.ensure_ground(DVec3::ZERO, 1, &|_, _| 0.0);
        let total: f64 = (0..d.segs.len()).map(|i| sim.world.bodies[sim.bodies[i]].mass()).sum();
        assert!((total - 75.0 * (d.height as f64 / 1.75).powi(3)).abs() < 1.0, "mass {total}");
        assert_eq!(sim.joints, d.segs.len() - 1);
        // tip it over and let it fall
        rd.sim.as_mut().unwrap().impulse(2, DVec3::new(0.0, 0.0, 60.0), None);
        let mut settled_at = None;
        for f in 0..900 {
            let ev = rd.advance(1.0 / 60.0, 9.81);
            if ev.contains(&"ragdoll_settled") {
                settled_at = Some(f);
                break;
            }
        }
        assert!(settled_at.is_some(), "settles within 15 s: still {}", rd.still);
        let pelvis = rd.bodies[0].t;
        assert!(pelvis.y < 0.5, "lies on the ground: pelvis at {pelvis:?}");
        assert!(pelvis.y > 0.0, "above the ground: {pelvis:?}");
        assert!(rd.face_up.is_some());
        // the knees never bend forwards past their limit
        let pose = pose_from_bodies(&d, &r, place, &rd.bodies, &r.skel.rest, None);
        let w = r.skel.world(&pose);
        for side in ["l", "r"] {
            let (h, k, f) = (r.map.get(&format!("upper_leg_{side}")).unwrap(), r.map.get(&format!("lower_leg_{side}")).unwrap(), r.map.get(&format!("foot_{side}")).unwrap());
            let thigh = (w[k].t - w[h].t).normalize();
            let shin = (w[f].t - w[k].t).normalize();
            assert!(thigh.dot(shin) > -0.9, "knee {side} not folded inside out");
        }
    }

    #[test]
    fn powered_ragdoll_tracks_the_pose_and_recovers_from_a_push() {
        let r = rig();
        let d = Arc::new(build(&r).unwrap());
        let place = Xf { t: Vec3::ZERO, r: Quat::IDENTITY, s: 1.0 };
        let target = standing(&r, &d, place);
        let mut rd = Ragdoll::new(Mode::Powered, "test");
        rd.start(d.clone(), target.clone(), 1.0);
        rd.sim.as_mut().unwrap().ensure_ground(DVec3::ZERO, 1, &|_, _| -0.02);
        let err = |rd: &Ragdoll| rd.bodies.iter().zip(&target).map(|(a, b)| a.t.distance(b.t)).fold(0.0f32, f32::max);
        for _ in 0..60 {
            rd.targets = target.clone();
            rd.advance(1.0 / 60.0, 9.81);
        }
        assert!(err(&rd) < 0.05, "stands in its pose at strength 1: {}", err(&rd));
        // a push on the chest moves it, then it comes back
        rd.sim.as_mut().unwrap().impulse(2, DVec3::new(40.0, 0.0, 0.0), None);
        rd.hit = 0.5;
        let mut worst: f32 = 0.0;
        for _ in 0..12 {
            rd.targets = target.clone();
            rd.advance(1.0 / 60.0, 9.81);
            worst = worst.max(err(&rd));
        }
        assert!(worst > 0.03, "the push moves it: {worst}");
        for _ in 0..120 {
            rd.targets = target.clone();
            rd.advance(1.0 / 60.0, 9.81);
        }
        assert!(err(&rd) < 0.06, "recovers: {}", err(&rd));
        assert_eq!(rd.hit, 0.0);
        // with no strength it collapses
        let mut limp = Ragdoll::new(Mode::Powered, "test");
        limp.strength = 0.0;
        limp.start(d.clone(), target.clone(), 1.0);
        limp.sim.as_mut().unwrap().ensure_ground(DVec3::ZERO, 1, &|_, _| -0.02);
        for _ in 0..120 {
            limp.targets = target.clone();
            limp.advance(1.0 / 60.0, 9.81);
        }
        assert!(limp.bodies[3].t.y < target[3].t.y - 0.4, "limp head drops: {} vs {}", limp.bodies[3].t.y, target[3].t.y);
    }

    #[test]
    fn partial_ragdoll_simulates_only_the_upper_body() {
        let r = rig();
        let d = Arc::new(build(&r).unwrap());
        let place = Xf { t: Vec3::ZERO, r: Quat::IDENTITY, s: 1.0 };
        let target = standing(&r, &d, place);
        let mut rd = Ragdoll::new(Mode::Powered, "hit");
        rd.parts = Some(vec!["upper".into()]);
        rd.start(d.clone(), target.clone(), 1.0);
        let sim = rd.sim.as_ref().unwrap();
        for (i, s) in d.segs.iter().enumerate() {
            assert_eq!(sim.is_dynamic(i), s.upper, "{}", s.name);
        }
        // walking: the legs follow their (moving) targets exactly
        let moved: Vec<Xf> = target.iter().map(|x| Xf { t: x.t + Vec3::new(0.5, 0.0, 0.0), ..*x }).collect();
        for _ in 0..30 {
            rd.targets = moved.clone();
            rd.advance(1.0 / 60.0, 9.81);
        }
        let leg = d.segs.iter().position(|s| s.name == "lower_leg_r").unwrap();
        assert!(rd.bodies[leg].t.distance(moved[leg].t) < 0.01, "kinematic legs follow");
        let head = d.segs.iter().position(|s| s.name == "head").unwrap();
        assert!(rd.bodies[head].t.distance(moved[head].t) < 0.08, "powered upper body follows: {}", rd.bodies[head].t.distance(moved[head].t));
    }

    #[test]
    fn getting_up_blends_from_lying_to_the_animation() {
        let r = rig();
        let d = Arc::new(build(&r).unwrap());
        let place = Xf { t: Vec3::ZERO, r: Quat::IDENTITY, s: 1.0 };
        let mut rd = Ragdoll::new(Mode::Full, "test");
        rd.start(d.clone(), standing(&r, &d, place), 1.0);
        // lying on its back: every part turned 90 degrees about X, at ground level
        let lie = Xf { t: Vec3::new(0.0, 0.15, 0.0), r: Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2), s: 1.0 };
        rd.bodies = standing(&r, &d, lie);
        assert!(face_up(&d, &rd.bodies), "lying on its back faces up");
        let prone = Xf { t: Vec3::new(0.0, 0.15, 0.0), r: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2), s: 1.0 };
        assert!(!face_up(&d, &standing(&r, &d, prone)));
        rd.phase = Phase::Settled;
        rd.settled_for = 2.0;
        assert!(rd.wants_getup());
        rd.begin_getup(None);
        let anim = r.skel.rest.clone();
        let hips = r.map.get("hips").unwrap();
        let mut heights = vec![];
        let mut done = false;
        for _ in 0..200 {
            let (p, d) = rd.pose(&r, place, &anim, &|_, _| None, 1.0 / 60.0);
            let p = p.unwrap();
            heights.push(r.skel.world(&p)[hips].t.y);
            if d {
                done = true;
                break;
            }
        }
        assert!(done, "gets up within the blend time");
        assert!(rd.sim.is_none(), "the simulation is dropped once blending");
        assert!(heights[0] < 0.4, "starts lying: {}", heights[0]);
        assert!((heights.last().unwrap() - anim[hips].t.y).abs() < 1e-3, "ends in the animated pose");
        assert!(heights.windows(2).all(|w| w[1] >= w[0] - 1e-3), "rises steadily");
    }

    #[test]
    fn picks_a_getup_clip_for_the_way_it_lies() {
        let names: Vec<String> = ["Idle", "Walk", "Getup_Back", "StandUp_Front", "Death"].iter().map(|s| s.to_string()).collect();
        assert_eq!(getup_clip(&names, true), Some(2));
        assert_eq!(getup_clip(&names, false), Some(3));
        let generic: Vec<String> = ["idle", "get_up"].iter().map(|s| s.to_string()).collect();
        assert_eq!(getup_clip(&generic, true), Some(1));
        assert_eq!(getup_clip(&generic, false), Some(1));
        let none: Vec<String> = ["idle", "walk", "setup"].iter().map(|s| s.to_string()).collect();
        assert_eq!(getup_clip(&none, true), None);
    }

    #[test]
    fn the_mannequin_has_a_ragdoll() {
        let r = mannequin_rig();
        let d = build(&r).unwrap();
        assert_eq!(d.segs.len(), 12, "{:?}", d.segs.iter().map(|s| s.name).collect::<Vec<_>>());
        assert!((d.height - 1.8).abs() < 0.12, "{}", d.height);
    }
}
