//! Inverse kinematics: a pose post-process stage that runs after the animation decides a pose and
//! before the pose is skinned.
//!
//! Solvers (pure math, model space): analytic two-bone IK with a pole vector and a soft limit near full
//! extension, FABRIK for chains of any length with cone joint limits, and a look-at that spreads the turn
//! over the spine, neck and head (plus eyes) within an angle limit.
//!
//! On top of them, per entity (`apply`): foot planting (each foot of a humanoid is put on the ground below
//! it, terrain or entity colliders, and turned to the ground's slope; the pelvis drops so the lower foot
//! reaches; feet lock in place (at the ball, so the heel can lift) while the clip has them in contact, which stops sliding; everything is
//! smoothed over time), and reach targets set by tools (`set_ik_target`: a hand, a foot, the head or any
//! named chain to a point or an entity).

use crate::anim::Trs;
use crate::skeleton::{HumanoidMap, Skeleton, Xf};
use glam::{Quat, Vec3};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;

// ------------------------------------------------------------------ solvers

fn angle_between(a: Vec3, b: Vec3) -> f32 {
    a.normalize_or_zero().dot(b.normalize_or_zero()).clamp(-1.0, 1.0).acos()
}

/// Shortest rotation taking direction `a` to direction `b` (identity for degenerate input).
pub fn arc(a: Vec3, b: Vec3) -> Quat {
    let (a, b) = (a.normalize_or_zero(), b.normalize_or_zero());
    if a == Vec3::ZERO || b == Vec3::ZERO {
        return Quat::IDENTITY;
    }
    Quat::from_rotation_arc(a, b)
}

fn any_orthogonal(v: Vec3) -> Vec3 {
    v.any_orthonormal_vector()
}

/// How far a limb of total length `len` reaches towards a target `dist` away, with a soft limit: within
/// `soft` of full extension the reach approaches `len` smoothly instead of snapping straight.
pub fn soft_reach(dist: f32, len: f32, soft: f32) -> f32 {
    let s = soft.max(0.0);
    let start = len - s;
    if s <= 1e-6 || dist <= start {
        return dist.min(len);
    }
    start + s * (1.0 - (-(dist - start) / s).exp())
}

/// Two-bone IK on points: root `a`, middle joint `b`, end `c`, target `t`, optional pole (where the
/// middle joint should point). `soft` is the soft-limit length (0 = hard). Returns the world-space
/// rotations to apply: first `mid` to the middle bone, then `root` to the root bone (which carries the
/// middle bone with it).
pub fn two_bone_points(a: Vec3, b: Vec3, c: Vec3, t: Vec3, pole: Option<Vec3>, soft: f32) -> (Quat, Quat) {
    let (l1, l2) = ((b - a).length(), (c - b).length());
    let to = t - a;
    let dist = to.length();
    if l1 < 1e-6 || l2 < 1e-6 || dist < 1e-6 || !t.is_finite() || ((t - c).length() < 1e-4 * (l1 + l2) && pole.is_none_or(|_| (c - a).length() >= l1 + l2 - 1e-5)) {
        // degenerate, or already there (a straight limb on its target stays straight)
        return (Quat::IDENTITY, Quat::IDENTITY);
    }
    let len = l1 + l2;
    // soften only the part beyond what the pose already reaches (a straight leg stays straight)
    let soft = soft.min(len - (c - a).length()).max(0.0);
    let reach = soft_reach(dist, len, soft).clamp((l1 - l2).abs() + 1e-5 * len, len * (1.0 - 1e-6));
    let t = a + to / dist * reach;
    // 1. bend the middle joint to the angle that makes the root-end distance right
    let (u, v) = (a - b, c - b);
    let want = ((reach * reach - l1 * l1 - l2 * l2) / (-2.0 * l1 * l2)).clamp(-1.0, 1.0).acos();
    let now = angle_between(u, v);
    let mut axis = u.cross(v);
    if axis.length_squared() < 1e-10 * l1 * l1 * l2 * l2 {
        // straight: bend towards the pole (or anywhere)
        let ac = c - a;
        let p = pole.map(|p| p - a).unwrap_or_else(|| any_orthogonal(ac));
        let p = p - ac.normalize_or_zero() * p.dot(ac.normalize_or_zero());
        let p = if p.length_squared() < 1e-12 { any_orthogonal(ac) } else { p };
        axis = p.cross(u);
    }
    let axis = axis.normalize_or(Vec3::X);
    let mid = Quat::from_axis_angle(axis, want - now);
    // 2. turn the root so the end lands on the target
    let c1 = b + mid * v;
    let mut root = arc(c1 - a, t - a);
    // 3. twist about the root-target line so the middle joint points at the pole
    if let Some(p) = pole {
        let ax = (t - a).normalize_or_zero();
        let bb = root * (b - a);
        let pb = bb - ax * bb.dot(ax);
        let pp = (p - a) - ax * (p - a).dot(ax);
        if pb.length_squared() > 1e-10 && pp.length_squared() > 1e-10 {
            let ang = ax.dot(pb.cross(pp)).atan2(pb.dot(pp));
            root = Quat::from_axis_angle(ax, ang) * root;
        }
    }
    (root, mid)
}

/// Two-bone IK on a skeleton: nodes `a` (root), `b` (middle), `c` (end) towards a model-space target.
/// `weight` blends from the pose as it is (0) to fully solved (1). The end bone keeps its world rotation.
#[allow(clippy::too_many_arguments)]
pub fn two_bone(skel: &Skeleton, pose: &mut [Trs], world: &mut Vec<Xf>, [a, b, c]: [usize; 3], target: Vec3, pole: Option<Vec3>, soft: f32, weight: f32) {
    if weight <= 0.0 {
        return;
    }
    let end_rot = world[c].r;
    let t = world[c].t.lerp(target, weight.min(1.0));
    let (root, mid) = two_bone_points(world[a].t, world[b].t, world[c].t, t, pole, soft);
    skel.rotate_world(pose, world, b, mid);
    skel.rotate_world(pose, world, a, root);
    skel.set_world_rot(pose, world, c, end_rot);
}

/// FABRIK on joint positions (`p[0]` is the fixed root). `max_bend` (radians) limits how far each segment
/// may turn from the one before it (the first from `root_dir` when given). Returns the end's distance to
/// the target. Unreachable targets leave the chain stretched towards them.
pub fn fabrik(p: &mut [Vec3], target: Vec3, iterations: usize, tolerance: f32, max_bend: Option<f32>, root_dir: Option<Vec3>) -> f32 {
    let n = p.len();
    if n < 2 || !target.is_finite() {
        return f32::INFINITY;
    }
    let lens: Vec<f32> = (0..n - 1).map(|i| (p[i + 1] - p[i]).length()).collect();
    let total: f32 = lens.iter().sum();
    let root = p[0];
    let limit = |dir: Vec3, prev: Option<Vec3>| -> Vec3 {
        match (max_bend, prev) {
            (Some(m), Some(pd)) if pd.length_squared() > 1e-12 => {
                let a = angle_between(pd, dir);
                if a > m {
                    let q = arc(pd, dir);
                    let (axis, _) = q.to_axis_angle();
                    (Quat::from_axis_angle(axis, m) * pd.normalize()).normalize()
                } else {
                    dir.normalize_or_zero()
                }
            }
            _ => dir.normalize_or_zero(),
        }
    };
    if (target - root).length() >= total && max_bend.is_none() {
        let d = (target - root).normalize_or(Vec3::Y);
        for i in 1..n {
            p[i] = p[i - 1] + d * lens[i - 1];
        }
        return (p[n - 1] - target).length();
    }
    for _ in 0..iterations {
        if (p[n - 1] - target).length() <= tolerance {
            break;
        }
        // backward: from the end to the root
        p[n - 1] = target;
        for i in (0..n - 1).rev() {
            let d = (p[i] - p[i + 1]).normalize_or(Vec3::Y);
            p[i] = p[i + 1] + d * lens[i];
        }
        // forward: from the root out, with the limits
        p[0] = root;
        let mut prev = root_dir;
        for i in 0..n - 1 {
            let d = limit(p[i + 1] - p[i], prev);
            let d = if d == Vec3::ZERO { Vec3::Y } else { d };
            p[i + 1] = p[i] + d * lens[i];
            prev = Some(d);
        }
    }
    (p[n - 1] - target).length()
}

/// FABRIK on a chain of skeleton nodes (root first); the bones are turned to follow the solved points.
#[allow(clippy::too_many_arguments)]
pub fn chain_fabrik(skel: &Skeleton, pose: &mut [Trs], world: &mut Vec<Xf>, chain: &[usize], target: Vec3, weight: f32, max_bend: Option<f32>) -> f32 {
    if chain.len() < 2 || weight <= 0.0 {
        return 0.0;
    }
    let end_rot = world[*chain.last().unwrap()].r;
    let mut p: Vec<Vec3> = chain.iter().map(|&n| world[n].t).collect();
    let t = p.last().unwrap().lerp(target, weight.min(1.0));
    let root_dir = skel.parents[chain[0]].map(|q| world[chain[0]].t - world[q].t).filter(|d| d.length_squared() > 1e-12);
    let err = fabrik(&mut p, t, 24, 1e-4, max_bend, root_dir);
    for i in 0..chain.len() - 1 {
        let cur = world[chain[i + 1]].t - world[chain[i]].t;
        skel.rotate_world(pose, world, chain[i], arc(cur, p[i + 1] - p[i]));
    }
    skel.set_world_rot(pose, world, *chain.last().unwrap(), end_rot);
    err
}

/// Look-at: turn `bones` (spine first, head last, each with a share of the turn) so that the head's
/// forward axis `fwd_local` (in the head's own frame) points at `target`, turning at most `max_angle`
/// radians in all. Beyond the limit the head stops; a target far behind fades the look out.
#[allow(clippy::too_many_arguments)]
pub fn look_at(skel: &Skeleton, pose: &mut [Trs], world: &mut Vec<Xf>, bones: &[(usize, f32)], head: usize, fwd_local: Vec3, target: Vec3, max_angle: f32, weight: f32) {
    if bones.is_empty() || weight <= 0.0 {
        return;
    }
    let f0 = world[head].r * fwd_local;
    let d = target - world[head].t;
    if d.length_squared() < 1e-10 || f0.length_squared() < 1e-10 {
        return;
    }
    let total = angle_between(f0, d);
    // targets well behind the limit fade out rather than snapping round
    let fade = 1.0 - ((total - max_angle - 1.0) / 0.7).clamp(0.0, 1.0);
    let weight = weight.min(1.0) * fade;
    if weight <= 0.0 {
        return;
    }
    // where to look from the head as it is now (the spine carries it), within the limit of where it looked first
    let goal = |world: &[Xf]| {
        let d = target - world[head].t;
        let a = angle_between(f0, d);
        let q = arc(f0, d);
        (if a > max_angle { Quat::IDENTITY.slerp(q, max_angle / a) } else { q }) * f0
    };
    let mut left: f32 = bones.iter().map(|b| b.1.max(0.0)).sum();
    for &(n, w) in bones {
        if left <= 1e-6 {
            break;
        }
        let cur = world[head].r * fwd_local;
        let goal = goal(world);
        let share = (w.max(0.0) / left).min(1.0);
        skel.rotate_world(pose, world, n, Quat::IDENTITY.slerp(arc(cur, goal), share * weight));
        left -= w.max(0.0);
    }
}

// ------------------------------------------------------------------ rig: what IK knows about a model

/// A model's skeleton with its humanoid map and measurements, built once per model.
pub struct Rig {
    pub skel: Skeleton,
    pub map: HumanoidMap,
    /// rest-pose world transforms
    pub rest_world: Vec<Xf>,
    /// the way the model faces, in model space (from its legs; +Z when unknown)
    pub forward: Vec3,
    /// length of a leg (hip to ankle), model units
    pub leg_len: f32,
    /// height of each ankle above the model's floor in the rest pose
    pub ankle: [f32; 2],
}

impl Rig {
    pub fn new(skel: Skeleton, map: HumanoidMap) -> Rig {
        let rest_world = skel.world(&skel.rest);
        let pos = |b: &str| map.get(b).map(|n| rest_world[n].t);
        let pair = |a: &str, b: &str| pos(a).zip(pos(b));
        let forward = match pair("upper_leg_l", "upper_leg_r").or_else(|| pair("upper_arm_l", "upper_arm_r")) {
            Some((l, r)) => (l - r).cross(Vec3::Y).normalize_or(Vec3::Z),
            None => Vec3::Z,
        };
        let mut leg_len: f32 = 0.0;
        let mut ankle = [0.0; 2];
        let floor = [pos("foot_l"), pos("foot_r"), pos("toes_l"), pos("toes_r")].iter().flatten().map(|p| p.y).fold(f32::INFINITY, f32::min);
        for (i, s) in ["l", "r"].iter().enumerate() {
            if let (Some(h), Some(k), Some(f)) = (pos(&format!("upper_leg_{s}")), pos(&format!("lower_leg_{s}")), pos(&format!("foot_{s}"))) {
                leg_len = leg_len.max((k - h).length() + (f - k).length());
                // the model's floor is y = 0 when its feet stand near it, else the lowest foot bone
                ankle[i] = if floor.abs() < 0.25 * leg_len.max(1e-3) { f.y.max(0.0) } else { f.y - floor };
            }
        }
        Rig { skel, map, rest_world, forward, leg_len, ankle }
    }

    pub fn leg(&self, side: usize) -> Option<[usize; 3]> {
        let s = ["l", "r"][side];
        Some([self.map.get(&format!("upper_leg_{s}"))?, self.map.get(&format!("lower_leg_{s}"))?, self.map.get(&format!("foot_{s}"))?])
    }

    fn arm(&self, side: usize) -> Option<[usize; 3]> {
        let s = ["l", "r"][side];
        Some([self.map.get(&format!("upper_arm_{s}"))?, self.map.get(&format!("lower_arm_{s}"))?, self.map.get(&format!("hand_{s}"))?])
    }

    /// Forward axis of a node in its own frame (from the rest pose).
    fn local_forward(&self, n: usize) -> Vec3 {
        self.rest_world[n].r.inverse() * self.forward
    }
}

// ------------------------------------------------------------------ per-entity state

/// Where a reach target is.
#[derive(Clone, Debug, PartialEq)]
pub enum Goal {
    /// a point in the site frame
    Point(Vec3),
    /// an entity, plus an offset in that entity's own frame
    Entity(u32, Vec3),
}

#[derive(Clone, Debug)]
pub struct Target {
    pub chain: String,
    pub goal: Goal,
    /// optional point (site frame) the elbow or knee should point to
    pub pole: Option<Vec3>,
    /// for a custom chain: the bone it starts from
    pub root: Option<String>,
    pub want: f32,
    pub weight: f32,
    pub blend_time: f32,
}

#[derive(Clone, Debug, Default)]
struct Foot {
    offset: Vec3,
    normal: Option<Vec3>,
    lock: Option<Vec3>,
    lock_w: f32,
    /// from where the clip has the ball of the foot to where it is locked: fades out when the foot lifts
    held: Vec3,
    /// where the clip had the ball of the foot last frame
    was: Option<Vec3>,
    contact: bool,
    ground: Option<f32>,
}

/// IK state of one entity.
#[derive(Clone, Debug, Default)]
pub struct EntIk {
    was: Option<Vec3>,
    pelvis: f32,
    feet: [Foot; 2],
    pub targets: Vec<Target>,
    started: bool,
    /// last frame's solve, for ik_state
    pub report: Value,
}

/// IK state of every entity and the rigs of the models they use.
#[derive(Default)]
pub struct IkWorld {
    pub rigs: HashMap<String, Arc<Rig>>,
    pub ents: HashMap<u32, EntIk>,
}

/// Ground under a point: given (x, z) and the height to look down from, the height and normal of the
/// highest surface below (terrain or a collider), in the site frame.
pub type GroundFn<'a> = dyn Fn(f32, f32, f32) -> Option<(f32, Vec3)> + 'a;

/// A reach target resolved to this frame: chain, model-space target, model-space pole, weight, root bone.
pub struct Reach<'a> {
    pub chain: &'a str,
    pub target: Vec3,
    pub pole: Option<Vec3>,
    pub weight: f32,
    pub root: Option<&'a str>,
}

fn smooth(rate: f32, dt: f32) -> f32 {
    1.0 - (-rate * dt.max(0.0)).exp()
}

/// Foot planting for one frame. `ent` places the model in the site frame; `pose` is changed in place.
pub fn plant_feet(rig: &Rig, st: &mut EntIk, pose: &mut [Trs], world: &mut Vec<Xf>, ent: Xf, ground: &GroundFn, dt: f32) -> Value {
    let skel = &rig.skel;
    let (Some(hips), Some(legs)) = (rig.map.get("hips"), rig.leg(0).zip(rig.leg(1))) else {
        return json!({"feet": "the model has no humanoid legs (humanoid_map)"});
    };
    let legs = [legs.0, legs.1];
    let s = ent.s.max(1e-6);
    let leg = rig.leg_len * s;
    let first = !st.started;
    st.started = true;
    let (k_follow, k_lock, k_unlock, k_pelvis) = if first { (1.0, 1.0, 1.0, 1.0) } else { (smooth(14.0, dt), smooth(25.0, dt), smooth(8.0, dt), smooth(10.0, dt)) };
    let up = Vec3::Y;
    let floor = ent.t.y;
    let mut targets = [Vec3::ZERO; 2];
    let mut report = vec![];
    let mut anim = [Vec3::ZERO; 2];
    let mut tilt_w = [0.0f32; 2];
    for i in 0..2 {
        let f = &mut st.feet[i];
        let fw = ent.point(world[legs[i][2]].t);
        anim[i] = fw;
        // how high the clip holds the ankle above the character's own floor
        let h = (fw.y - floor) - rig.ankle[i] * s;
        // the ball of the foot: what stays on the ground while the heel lifts and the ankle goes on over it
        let toe = rig.map.get(["toes_l", "toes_r"][i]).map(|t| (ent.point(world[t].t), rig.rest_world[t].t.y * s));
        // contact, with hysteresis
        let ball = toe.map_or(fw, |t| t.0);
        let speed = |now: Vec3, was: Option<Vec3>| was.map_or(0.0, |w| (now - w).with_y(0.0).length() / dt.max(1e-4));
        // (a foot swinging low over the ground is no contact: it goes much faster than the body)
        let (v, body) = (speed(ball, f.was), speed(ent.t, st.was));
        f.was = Some(ball);
        let swings = v > 0.6 + if f.contact { 1.1 } else { 0.7 } * body;
        f.contact = !swings && if f.contact { h < 0.08 * leg || (h < 0.25 * leg && toe.is_some_and(|(p, rest)| p.y - floor - rest < 0.015 * leg)) } else { h < 0.04 * leg };
        // a foot coming down is still on its way for a moment: it is locked once the ball is down
        let down = toe.is_none_or(|(p, rest)| p.y - floor - rest < 0.02 * leg);
        let to_ball = toe.map_or(Vec3::ZERO, |(p, _)| (p - fw).with_y(0.0));
        let hit = ground(fw.x, fw.z, fw.y + 0.6 * leg);
        let mut want = Vec3::ZERO;
        let mut normal = up;
        f.ground = hit.map(|g| g.0);
        if let Some((gh, n)) = hit {
            let rise = gh - floor;
            // steps and slopes within reach move the foot; a character far above the ground (jumping) is left alone
            let reach_w = 1.0 - ((rise.abs() - 0.45 * leg) / (0.15 * leg)).clamp(0.0, 1.0);
            want = up * rise * reach_w;
            normal = n.lerp(up, 1.0 - reach_w).normalize_or(up);
        }
        f.offset = f.offset.lerp(want, k_follow);
        let nn = f.normal.unwrap_or(up).lerp(normal, k_follow).normalize_or(up);
        f.normal = Some(nn);
        let free = fw + f.offset;
        // lock the foot where it touched down while the clip keeps it in contact
        if f.contact {
            if f.lock.is_none() && down {
                // on stairs, plant the whole foot on a tread instead of across a nosing
                let fwd = (ent.r * rig.forward).with_y(0.0).normalize_or(Vec3::Z);
                let foot = 0.14 * leg;
                let d = tread_shift(&|o: f32| ground(free.x + fwd.x * o, free.z + fwd.z * o, free.y + 0.6 * leg).map(|g| g.0).unwrap_or(f32::NEG_INFINITY), foot, 0.8 * foot);
                f.lock = Some(free + to_ball + fwd * d);
            }
            if f.lock.is_some_and(|l| (l - free - to_ball).with_y(0.0).length() > 0.3 * leg) {
                f.lock = Some(free + to_ball);
                f.lock_w = 0.0;
            }
            if f.lock.is_some() {
                f.lock_w += (1.0 - f.lock_w) * k_lock;
            }
        } else {
            // (the foot goes with the clip again at once; only what it was off by is made up gradually)
            f.lock_w -= f.lock_w * k_unlock;
            if f.lock_w < 0.01 {
                f.lock = None;
                f.lock_w = 0.0;
            }
        }
        // a locked foot keeps its place across, but follows the ground's height
        if let (true, Some(l)) = (f.contact, f.lock) {
            f.held = (l - free - to_ball).with_y(0.0);
        }
        let target = free + if f.lock.is_some() { f.held * f.lock_w } else { Vec3::ZERO };
        targets[i] = target;
        tilt_w[i] = 1.0 - (h / (0.12 * leg)).clamp(0.0, 1.0);
        report.push(json!({"contact": f.contact, "locked": f.lock.is_some(), "ground": f.ground, "lift": h, "offset": f.offset.y}));
    }
    st.was = Some(ent.t);
    // the pelvis comes down so that the lower foot can reach, keeping the clip's knee bend, and further if a
    // leg could not reach its target at all (a locked foot the body has moved away from)
    let mut drop = (0..2).map(|i| (targets[i] - anim[i]).dot(up)).fold(0.0f32, f32::min);
    for i in 0..2 {
        let [a, b, c] = legs[i];
        let len = ((world[b].t - world[a].t).length() + (world[c].t - world[b].t).length()) * s * (1.0 - 1e-5);
        let v = targets[i] - ent.point(world[a].t);
        let vy = v.dot(up);
        let hz2 = (v - up * vy).length_squared();
        drop = drop.min(vy + (len * len - hz2).max(0.0).sqrt());
    }
    let drop = drop.min(0.0).max(-0.45 * leg);
    // down at once (the foot targets are smooth already), back up gently
    st.pelvis = if drop < st.pelvis { drop } else { st.pelvis + (drop - st.pelvis) * k_pelvis };
    skel.translate_world(pose, world, hips, ent.inv_vector(up * st.pelvis));
    // the legs reach for their targets; the feet follow the slope
    let fwd_m = rig.forward;
    for i in 0..2 {
        let [a, b, c] = legs[i];
        let foot_rot = world[c].r;
        let (pa, pb, pc) = (world[a].t, world[b].t, world[c].t);
        let mid = (pa + pc) * 0.5;
        let bend = (pb - mid).normalize_or_zero() + fwd_m * 0.2;
        let pole = pb + bend.normalize_or(fwd_m) * rig.leg_len;
        two_bone(skel, pose, world, [a, b, c], ent.inv_point(targets[i]), Some(pole), 0.02 * rig.leg_len, 1.0);
        let n_m = (ent.r.inverse() * st.feet[i].normal.unwrap_or(up)).normalize_or(Vec3::Y);
        let up_m = (ent.r.inverse() * up).normalize_or(Vec3::Y);
        let tilt = Quat::IDENTITY.slerp(arc(up_m, n_m), tilt_w[i]);
        skel.set_world_rot(pose, world, c, tilt * foot_rot);
    }
    json!({"pelvis_offset": st.pelvis, "feet": {"left": report[0], "right": report[1]}})
}

/// Stride adaptation on stairs: how far (along the foot, forward positive) to move a foot that is touching down
/// so that its heel and toe stand on the same tread. `g(o)` is the ground height `o` metres ahead of the ankle;
/// `foot` the distance from the ankle to the toe; at most `max` either way. 0 on flat ground or a slope.
pub fn tread_shift(g: &dyn Fn(f32) -> f32, foot: f32, max: f32) -> f32 {
    let heel = foot * 0.35;
    let step = |d: f32| (g(d + foot) - g(d - heel)).abs();
    let here = step(0.0);
    // (on a slope the difference stays the same wherever the foot goes, so nothing moves)
    if !here.is_finite() || here < 0.04 {
        return 0.0;
    }
    let n = 12;
    let mut best = (here, 0.0f32);
    for k in 1..=n {
        for d in [max * k as f32 / n as f32, -max * k as f32 / n as f32] {
            let v = step(d);
            if v.is_finite() && v < here * 0.5 && v + 1e-4 < best.0 {
                best = (v, d);
            }
        }
        if best.1 != 0.0 && best.0 < 0.01 {
            break;
        }
    }
    best.1
}

/// Reach targets for one frame (after foot planting). Targets and poles are in model space.
pub fn reach(rig: &Rig, pose: &mut [Trs], world: &mut Vec<Xf>, reaches: &[Reach]) -> Vec<Value> {
    let skel = &rig.skel;
    let mut out = vec![];
    // the look turns the spine, which carries the arms: look first, then reach
    let mut order: Vec<&Reach> = reaches.iter().collect();
    order.sort_by_key(|r| !matches!(r.chain, "head" | "look"));
    for r in order {
        if r.weight <= 0.0 {
            continue;
        }
        let res: Result<f32, String> = match r.chain {
            "hand_l" | "hand_r" | "foot_l" | "foot_r" => {
                let side = if r.chain.ends_with("_l") { 0 } else { 1 };
                let limb = if r.chain.starts_with("hand") { rig.arm(side) } else { rig.leg(side) };
                match limb {
                    Some([a, b, c]) => {
                        let pole = r.pole.or_else(|| {
                            // keep the bend the pose already has (elbows back and down, knees forward)
                            let mid = (world[a].t + world[c].t) * 0.5;
                            let d = world[b].t - mid;
                            let fallback = if r.chain.starts_with("hand") { -rig.forward - Vec3::Y * 0.5 } else { rig.forward };
                            Some(world[b].t + (d.normalize_or_zero() + fallback.normalize() * 0.1).normalize_or(fallback) * rig.leg_len)
                        });
                        two_bone(skel, pose, world, [a, b, c], r.target, pole, 0.01 * rig.leg_len, r.weight);
                        Ok((world[c].t - r.target).length())
                    }
                    None => Err(format!("the model has no {} chain (humanoid_map)", r.chain)),
                }
            }
            "head" | "look" => match rig.map.get("head") {
                Some(head) => {
                    let mut bones: Vec<(usize, f32)> = vec![];
                    for (b, w) in [("spine", 0.08), ("chest", 0.12), ("upper_chest", 0.12), ("neck", 0.25), ("head", 0.43)] {
                        if let Some(n) = rig.map.get(b) {
                            bones.push((n, w));
                        }
                    }
                    look_at(skel, pose, world, &bones, head, rig.local_forward(head), r.target, 75f32.to_radians(), r.weight);
                    for e in ["eye_l", "eye_r"] {
                        if let Some(n) = rig.map.get(e) {
                            look_at(skel, pose, world, &[(n, 1.0)], n, rig.local_forward(n), r.target, 30f32.to_radians(), r.weight);
                        }
                    }
                    let f = world[head].r * rig.local_forward(head);
                    Ok(angle_between(f, r.target - world[head].t).to_degrees())
                }
                None => Err("the model has no head (humanoid_map)".into()),
            },
            name => match skel.find(name) {
                Some(tip) => {
                    let root = match r.root {
                        Some(rn) => skel.find(rn).ok_or(format!("no bone '{rn}'")),
                        None => skel.parents[tip].and_then(|p| skel.parents[p]).ok_or(format!("'{name}' has fewer than two bones above it; pass root")),
                    };
                    match root.and_then(|root| skel.chain(root, tip).ok_or(format!("'{}' is not above '{name}'", r.root.unwrap_or("")))) {
                        Ok(ch) if ch.len() == 3 => {
                            two_bone(skel, pose, world, [ch[0], ch[1], ch[2]], r.target, r.pole, 0.0, r.weight);
                            Ok((world[tip].t - r.target).length())
                        }
                        Ok(ch) if ch.len() >= 2 => {
                            chain_fabrik(skel, pose, world, &ch, r.target, r.weight, None);
                            Ok((world[tip].t - r.target).length())
                        }
                        Ok(_) => Err("a chain needs at least two bones".into()),
                        Err(e) => Err(e),
                    }
                }
                None => Err(format!("no chain or bone called '{name}' (hand_l, hand_r, foot_l, foot_r, head, or a bone name)")),
            },
        };
        out.push(match res {
            Ok(v) if matches!(r.chain, "head" | "look") => json!({"chain": r.chain, "weight": r.weight, "angle_off_deg": v}),
            Ok(v) => json!({"chain": r.chain, "weight": r.weight, "distance": v}),
            Err(e) => json!({"chain": r.chain, "error": e}),
        });
    }
    out
}

// ------------------------------------------------------------------ engine stage

/// Rig of a model, built once (and again when the entity overrides its humanoid map).
pub(crate) fn rig_for(ik: &mut IkWorld, key: &str, model: &crate::anim::Model, overrides: Option<&Value>) -> Result<Arc<Rig>, String> {
    let k = match overrides {
        Some(o) => format!("{key}#{o}"),
        None => key.to_string(),
    };
    if let Some(r) = ik.rigs.get(&k) {
        return Ok(r.clone());
    }
    let skel = model.skeleton();
    let mut map = crate::skeleton::detect(&skel);
    if let Some(side) = sidecar_map(key) {
        map.apply_overrides(&skel, &side)?;
    }
    if let Some(o) = overrides {
        map.apply_overrides(&skel, o)?;
    }
    let r = Arc::new(Rig::new(skel, map));
    if ik.rigs.len() > 256 {
        ik.rigs.clear();
    }
    ik.rigs.insert(k, r.clone());
    Ok(r)
}

/// A humanoid map kept beside the model: `model.glb.humanoid.json` holding `{bone: node name}`.
pub fn sidecar_map(mesh: &str) -> Option<Value> {
    let p = format!("{}.humanoid.json", mesh.split('|').next().unwrap_or(mesh));
    std::fs::read_to_string(p).ok().and_then(|s| serde_json::from_str(&s).ok())
}

/// The rig an agent asks about (tool humanoid_map): the model's own detection plus overrides.
pub fn describe_map(e: &mut crate::engine::Engine, mesh: &str, model: &crate::anim::Model, overrides: Option<&Value>) -> Result<Value, String> {
    let r = rig_for(&mut e.anims.ik, mesh, model, overrides)?;
    let mut v = r.map.to_json(&r.skel);
    v["forward"] = json!(r.forward.to_array());
    v["leg_length"] = json!(r.leg_len);
    v["nodes"] = json!(r.skel.len());
    Ok(v)
}

/// The site-frame transform that places an entity's model, and its body.
pub(crate) fn placement(e: &crate::engine::Engine, ent: &crate::scene::Entity) -> (Xf, usize) {
    let b = e.body_index(&ent.body).unwrap_or(e.cosmos.home);
    let mut p = Vec3::from(ent.position);
    if ent.snap_to_ground {
        p.y += e.ground_on(b, p.x as f64, p.z as f64);
    }
    let s = Vec3::from(ent.scale);
    (Xf { t: p, r: ent.rotation_quat(), s: (s.x + s.y + s.z) / 3.0 }, b)
}

/// The pose post-process stage, between "pose decided" and "skin". Does nothing for entities with
/// neither foot IK nor reach targets.
pub fn apply(e: &mut crate::engine::Engine, id: u32, model: &crate::anim::Model, pose: &mut [Trs], dt: f32) {
    let (ent, animated): (crate::scene::Entity, Vec<u32>) = {
        let c = e.scripts.ctx.borrow();
        let Some(x) = c.entities.iter().find(|x| x.id == id) else { return };
        let feet = x.foot_ik && e.settings.foot_ik;
        let has_targets = e.anims.ik.ents.get(&id).is_some_and(|s| !s.targets.is_empty());
        if !feet && !has_targets {
            if e.anims.ik.ents.get(&id).is_some_and(|s| s.started) {
                e.anims.ik.ents.remove(&id);
            }
            return;
        }
        (x.clone(), e.anims.inst.keys().copied().collect())
    };
    let feet_on = ent.foot_ik && e.settings.foot_ik;
    let overrides = ent.data.get("humanoid_map").filter(|v| v.is_object()).cloned();
    let mut ik = std::mem::take(&mut e.anims.ik);
    let rig = match rig_for(&mut ik, &ent.mesh, model, overrides.as_ref()) {
        Ok(r) => r,
        Err(err) => {
            ik.ents.entry(id).or_default().report = json!({"error": err});
            e.anims.ik = ik;
            return;
        }
    };
    if rig.skel.len() != pose.len() {
        e.anims.ik = ik;
        return;
    }
    let (place, b) = placement(e, &ent);
    // colliders near the character that a foot can stand on (not other animated models: their
    // colliders are boxes, not their shape)
    let near: Vec<(crate::scene::Entity, Vec3)> = {
        let c = e.scripts.ctx.borrow();
        let reach = rig.leg_len * place.s * 2.0 + 1.0;
        c.entities
            .iter()
            .filter(|x| x.id != id && x.collider && !animated.contains(&x.id) && !x.mesh.starts_with("tree:") && e.body_index(&x.body).unwrap_or(e.cosmos.home) == b)
            .filter_map(|x| {
                let mut p = Vec3::from(x.position);
                if x.snap_to_ground {
                    p.y += e.ground_on(b, p.x as f64, p.z as f64);
                }
                let size = Vec3::from(x.scale).abs().max_element();
                ((p - place.t).length() < reach + size).then(|| (x.clone(), p))
            })
            .take(64)
            .collect()
    };
    let ground = |x: f32, z: f32, top: f32| -> Option<(f32, Vec3)> {
        let g = |x: f32, z: f32| e.ground_on(b, x as f64, z as f64);
        // (on the road where one is drawn; the slope is the land's, a kerb has none)
        let h = g(x, z);
        let h = if b == e.frame_body { h + e.road_lift(x as f64, z as f64, h as f64) as f32 } else { h };
        let d = 0.25;
        let n = Vec3::new(-(g(x + d, z) - g(x - d, z)) / (2.0 * d), 1.0, -(g(x, z + d) - g(x, z - d)) / (2.0 * d)).normalize_or(Vec3::Y);
        let mut best = (h <= top).then_some((h, n));
        for (x2, p) in &near {
            if let Some((hy, hn)) = crate::rigid::ray_down(x2, p.as_dvec3(), x as f64, z as f64, top as f64, (top - h + 0.5).max(0.5) as f64)
                && best.is_none_or(|b| hy as f32 > b.0) {
                    best = Some((hy as f32, hn.as_vec3()));
                }
        }
        best
    };
    // targets this frame: blend weights, resolve entity goals, convert to model space
    let st = ik.ents.entry(id).or_default();
    for t in st.targets.iter_mut() {
        let rate = if t.blend_time <= 1e-4 { f32::INFINITY } else { dt / t.blend_time };
        t.weight = if t.weight < t.want { (t.weight + rate).min(t.want) } else { (t.weight - rate).max(t.want) };
    }
    st.targets.retain(|t| t.want > 0.0 || t.weight > 0.0);
    let goals: Vec<(Vec3, Option<Vec3>)> = {
        let c = e.scripts.ctx.borrow();
        st.targets
            .iter()
            .map(|t| {
                let p = match &t.goal {
                    Goal::Point(p) => Some(*p),
                    Goal::Entity(oid, off) => c.entities.iter().find(|x| x.id == *oid).map(|x| {
                        let (pl, _) = placement(e, x);
                        pl.t + pl.r * (*off * Vec3::from(x.scale))
                    }),
                };
                (p.map(|p| place.inv_point(p)).unwrap_or(Vec3::NAN), t.pole.map(|p| place.inv_point(p)))
            })
            .collect()
    };
    let mut world = rig.skel.world(pose);
    let feet = if feet_on && rig.map.has_legs() { plant_feet(&rig, st, pose, &mut world, place, &ground, dt) } else { Value::Null };
    let reaches: Vec<Reach> = st
        .targets
        .iter()
        .zip(&goals)
        .filter(|(_, g)| g.0.is_finite())
        .map(|(t, g)| Reach { chain: &t.chain, target: g.0, pole: g.1, weight: t.weight, root: t.root.as_deref() })
        .collect();
    let reached = reach(&rig, pose, &mut world, &reaches);
    st.report = json!({"foot_ik": feet_on, "feet": feet, "targets": reached});
    e.anims.ik = ik;
}

/// Ids of entities whose IK state should be dropped (they are gone).
pub fn forget(ik: &mut IkWorld, id: u32) {
    ik.ents.remove(&id);
}

// ------------------------------------------------------------------ tools

fn entity_mesh(e: &crate::engine::Engine, id: u32) -> Result<String, String> {
    let c = e.scripts.ctx.borrow();
    let x = c.entities.iter().find(|x| x.id == id).ok_or(format!("no entity {id}"))?;
    Ok(x.mesh.clone())
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{int, num, string, vec3, Tool};
    const CHAINS: &str = "hand_l, hand_r, foot_l, foot_r, head (look at the target), or the name of any bone: the chain then runs from `root` (default two bones up) to it (two-bone IK for 3 joints, FABRIK for more)";
    vec![
        Tool::new("set_ik_target", "animation", "Reach with a limb of an animated glTF character: put a hand, a foot or any bone chain on a point or on an entity (plus an offset in its frame), or make the head look at it. The weight blends in over blend_time and the target follows a moving entity every frame. Building block for opening doors, holding a wheel, carrying with both hands.")
            .param(int("id", "The animated entity.").req())
            .param(string("chain", CHAINS).req())
            .param(vec3("target", "Point [x,y,z] in the site frame. Or pass entity."))
            .param(int("entity", "Reach for this entity instead of a point."))
            .param(vec3("offset", "With entity: offset in the entity's own frame, in its unscaled units (scale applies), e.g. a door handle."))
            .param(num("weight", "How much of the way to go, 0 to 1 (default 1).").range(0.0, 1.0))
            .param(num("blend_time", "Seconds to blend in from the current weight (default 0.3).").range(0.0, 60.0))
            .param(vec3("pole", "Point [x,y,z] the elbow or knee should point towards (default: keep the pose's own bend)."))
            .param(string("root", "For a bone chain: the bone the chain starts from."))
            .returns("{id, chain, targets}")
            .run(|e, p| {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                let mesh = entity_mesh(e, id)?;
                let chain = p["chain"].as_str().ok_or("chain required")?.to_string();
                let v3 = |k: &str| -> Result<Option<Vec3>, String> { p.get(k).filter(|v| !v.is_null()).map(|v| serde_json::from_value::<[f32; 3]>(v.clone()).map(Vec3::from).map_err(|_| format!("{k} must be [x, y, z]"))).transpose() };
                let goal = match (v3("target")?, p.get("entity").and_then(|v| v.as_u64())) {
                    (_, Some(oid)) => {
                        entity_mesh(e, oid as u32)?;
                        Goal::Entity(oid as u32, v3("offset")?.unwrap_or(Vec3::ZERO))
                    }
                    (Some(t), None) => Goal::Point(t),
                    (None, None) => return Err("pass target [x,y,z] or entity".into()),
                };
                // check the chain against the model now, so mistakes are reported here
                let model = e.anims.model(&mesh).map_err(|err| format!("entity {id}: {err}"))?;
                let data = e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).and_then(|x| x.data.get("humanoid_map").cloned());
                let rig = rig_for(&mut e.anims.ik, &mesh, &model, data.as_ref().filter(|v| v.is_object()))?;
                let root = p.get("root").and_then(|v| v.as_str()).map(|s| s.to_string());
                let ok = match chain.as_str() {
                    "hand_l" | "hand_r" => rig.arm(if chain.ends_with('l') { 0 } else { 1 }).is_some(),
                    "foot_l" | "foot_r" => rig.leg(if chain.ends_with('l') { 0 } else { 1 }).is_some(),
                    "head" | "look" => rig.map.get("head").is_some(),
                    name => rig.skel.find(name).is_some() && root.as_deref().is_none_or(|r| rig.skel.find(r).is_some()),
                };
                if !ok {
                    let names: Vec<&str> = rig.skel.names.iter().map(|s| s.as_str()).collect();
                    let hint = crate::settings::suggest(&chain, ["hand_l", "hand_r", "foot_l", "foot_r", "head"].into_iter().chain(names.iter().copied())).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                    return Err(format!("entity {id} ({mesh}) has no chain '{chain}'{}{hint}: {CHAINS}; humanoid_map shows what was detected", root.map(|r| format!(" from '{r}'")).unwrap_or_default()));
                }
                let st = e.anims.ik.ents.entry(id).or_default();
                let weight = p.get("weight").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
                let blend_time = p.get("blend_time").and_then(|v| v.as_f64()).unwrap_or(0.3) as f32;
                let old = st.targets.iter().position(|t| t.chain == chain);
                let cur = old.map(|i| st.targets[i].weight).unwrap_or(0.0);
                if let Some(i) = old {
                    st.targets.remove(i);
                }
                st.targets.push(Target { chain: chain.clone(), goal, pole: v3("pole")?, root, want: weight, weight: cur, blend_time });
                let list: Vec<&str> = st.targets.iter().map(|t| t.chain.as_str()).collect();
                Ok(json!({"id": id, "chain": chain, "targets": list}))
            }),
        Tool::new("clear_ik_target", "animation", "Let go: blend a reach target set by set_ik_target back out (one chain, or all of the entity's).")
            .param(int("id", "The entity.").req())
            .param(string("chain", "The chain to release (default: all)."))
            .param(num("blend_time", "Seconds to blend out (default 0.3).").range(0.0, 60.0))
            .returns("{id, released}")
            .run(|e, p| {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                entity_mesh(e, id)?;
                let chain = p.get("chain").and_then(|v| v.as_str());
                let bt = p.get("blend_time").and_then(|v| v.as_f64()).map(|x| x as f32);
                let mut released = vec![];
                if let Some(st) = e.anims.ik.ents.get_mut(&id) {
                    for t in st.targets.iter_mut().filter(|t| chain.is_none_or(|c| c == t.chain)) {
                        t.want = 0.0;
                        if let Some(b) = bt {
                            t.blend_time = b;
                        }
                        released.push(t.chain.clone());
                    }
                }
                if let (Some(c), true) = (chain, released.is_empty()) {
                    return Err(format!("entity {id} has no target on '{c}'"));
                }
                Ok(json!({"id": id, "released": released}))
            }),
        Tool::new("ik_state", "animation", "What IK did to an entity last frame: foot contact, locks, ground height and lift under each foot, pelvis offset, and each reach target's weight and remaining distance.")
            .param(int("id", "The entity.").req())
            .returns("{id, foot_ik, feet: {pelvis_offset, feet: {left, right}}, targets}")
            .run(|e, p| {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                entity_mesh(e, id)?;
                let mut v = e.anims.ik.ents.get(&id).map(|s| s.report.clone()).unwrap_or(json!({}));
                if !v.is_object() {
                    v = json!({});
                }
                v["id"] = json!(id);
                Ok(v)
            }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton::tests::{build, humanoid};
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn a_foot_on_a_stair_edge_moves_onto_one_tread() {
        // treads 0.28 m deep, 0.18 m risers; the edge of the next step is 0.1 m ahead of the ankle
        let stairs = |o: f32| ((o - 0.1) / 0.28).floor().max(-1.0) * 0.18 + 0.18;
        let foot = 0.25;
        let d = tread_shift(&stairs, foot, 0.2);
        assert!(d != 0.0, "the foot should move off the edge");
        let heel = foot * 0.35;
        assert!((stairs(d + foot) - stairs(d - heel)).abs() < 0.01, "heel and toe on one tread after moving {d}");
        // flat ground and an even slope leave the foot where it is
        assert_eq!(tread_shift(&|_| 0.0, foot, 0.2), 0.0);
        assert_eq!(tread_shift(&|o| 0.3 * o, foot, 0.2), 0.0);
    }

    fn apply_points(a: Vec3, b: Vec3, c: Vec3, (root, mid): (Quat, Quat)) -> (Vec3, Vec3) {
        let c1 = b + mid * (c - b);
        (a + root * (b - a), a + root * (c1 - a))
    }

    #[test]
    fn two_bone_reaches_reachable_targets_within_a_millimetre() {
        let (a, b, c) = (Vec3::ZERO, Vec3::new(0.0, -0.5, 0.05), Vec3::new(0.0, -1.0, 0.0));
        for t in [Vec3::new(0.2, -0.7, 0.3), Vec3::new(0.0, -0.3, 0.0), Vec3::new(-0.5, -0.5, 0.2), Vec3::new(0.6, 0.2, -0.3), Vec3::new(0.0, -0.95, 0.0)] {
            let (nb, nc) = apply_points(a, b, c, two_bone_points(a, b, c, t, None, 0.0));
            assert!((nc - t).length() < 1e-3, "target {t}: reached {nc}");
            // bone lengths are kept
            assert!(((nb - a).length() - (b - a).length()).abs() < 1e-4 && ((nc - nb).length() - (c - b).length()).abs() < 1e-4);
        }
    }

    #[test]
    fn two_bone_respects_the_pole_and_bends_a_straight_limb_towards_it() {
        let (a, b, c) = (Vec3::ZERO, Vec3::new(0.0, -0.5, 0.0), Vec3::new(0.0, -1.0, 0.0));
        let t = Vec3::new(0.0, -0.7, 0.0);
        for pole in [Vec3::new(0.0, -0.5, 1.0), Vec3::new(1.0, -0.5, 0.0), Vec3::new(0.0, -0.5, -1.0)] {
            let (nb, nc) = apply_points(a, b, c, two_bone_points(a, b, c, t, Some(pole), 0.0));
            assert!((nc - t).length() < 1e-3);
            let side = Vec3::new(nb.x, 0.0, nb.z).normalize();
            let want = Vec3::new(pole.x, 0.0, pole.z).normalize();
            assert!(side.dot(want) > 0.999, "pole {pole}: knee at {nb}");
        }
        // a bent limb swings round to its pole too
        let (nb, _) = apply_points(a, Vec3::new(0.2, -0.45, 0.0), c, two_bone_points(a, Vec3::new(0.2, -0.45, 0.0), c, t, Some(Vec3::new(0.0, -0.5, 1.0)), 0.0));
        assert!(nb.z > 0.2 && nb.x.abs() < 1e-3, "{nb}");
    }

    #[test]
    fn two_bone_is_stable_for_unreachable_targets_and_soft_near_full_extension() {
        let (a, b, c) = (Vec3::ZERO, Vec3::new(0.0, -0.5, 0.05), Vec3::new(0.0, -1.0, 0.0));
        let len = (b - a).length() + (c - b).length();
        for t in [Vec3::new(0.0, -5.0, 0.0), Vec3::new(3.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(1e-7, 0.0, 0.0)] {
            let (nb, nc) = apply_points(a, b, c, two_bone_points(a, b, c, t, Some(Vec3::Z), 0.02));
            assert!(nb.is_finite() && nc.is_finite(), "{t}");
            if t.length() > len {
                // reaches straight towards it, just short of full extension
                assert!(nc.normalize().dot(t.normalize()) > 0.9999 && nc.length() < len && nc.length() > len * 0.97, "{t}: {nc}");
            }
        }
        // the soft limit is continuous: moving the target out a little moves the foot a little
        let mut last: Option<Vec3> = None;
        for i in 0..200 {
            let d = 0.9 + i as f32 * 0.001;
            let (_, nc) = apply_points(a, b, c, two_bone_points(a, b, c, Vec3::new(0.0, -d, 0.0), Some(Vec3::Z), 0.05));
            if let Some(l) = last {
                assert!((nc - l).length() < 0.0011, "jump at {d}");
            }
            last = Some(nc);
        }
        assert!(soft_reach(1.02, 1.0, 0.05) < 1.0 && soft_reach(0.5, 1.0, 0.05) == 0.5);
    }

    #[test]
    fn two_bone_on_a_skeleton_keeps_the_end_rotation() {
        let s = build(&[("hip", "", [0.0, 1.0, 0.0]), ("knee", "hip", [0.0, -0.5, 0.02]), ("ankle", "knee", [0.0, -0.5, -0.02]), ("toe", "ankle", [0.0, -0.05, 0.1])]);
        let mut pose = s.rest.clone();
        pose[2].r = Quat::from_rotation_y(0.3);
        let mut w = s.world(&pose);
        let r0 = w[2].r;
        let t = Vec3::new(0.2, 0.3, 0.2);
        two_bone(&s, &mut pose, &mut w, [0, 1, 2], t, None, 0.0, 1.0);
        assert!((w[2].t - t).length() < 1e-3, "{}", w[2].t);
        assert!(w[2].r.dot(r0).abs() > 0.99999);
        // half weight goes half way
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        let start = w[2].t;
        two_bone(&s, &mut pose, &mut w, [0, 1, 2], t, None, 0.0, 0.5);
        assert!((w[2].t - start.lerp(t, 0.5)).length() < 1e-3);
    }

    #[test]
    fn fabrik_reaches_and_stays_stable() {
        let mut p: Vec<Vec3> = (0..6).map(|i| Vec3::new(0.0, i as f32 * 0.2, 0.0)).collect();
        let t = Vec3::new(0.4, 0.6, 0.3);
        let err = fabrik(&mut p, t, 50, 1e-5, None, None);
        assert!(err < 1e-3 && (p[5] - t).length() < 1e-3, "{err}");
        for i in 0..5 {
            assert!(((p[i + 1] - p[i]).length() - 0.2).abs() < 1e-4, "segment lengths kept");
        }
        assert_eq!(p[0], Vec3::ZERO);
        // unreachable: stretched straight towards it, no NaN
        let mut p: Vec<Vec3> = (0..6).map(|i| Vec3::new(0.0, i as f32 * 0.2, 0.0)).collect();
        fabrik(&mut p, Vec3::new(10.0, 0.0, 0.0), 50, 1e-5, None, None);
        assert!((p[5] - Vec3::new(1.0, 0.0, 0.0)).length() < 1e-4);
        // joint limits: no segment turns more than the limit from the one before
        let mut p: Vec<Vec3> = (0..6).map(|i| Vec3::new(0.0, i as f32 * 0.2, 0.0)).collect();
        let lim = 20f32.to_radians();
        fabrik(&mut p, Vec3::new(0.3, 0.1, 0.0), 40, 1e-5, Some(lim), Some(Vec3::Y));
        let mut prev = Vec3::Y;
        for i in 0..5 {
            let d = p[i + 1] - p[i];
            assert!(angle_between(prev, d) <= lim + 1e-3, "segment {i} bends {}", angle_between(prev, d).to_degrees());
            prev = d;
            assert!(d.is_finite());
        }
    }

    #[test]
    fn fabrik_moves_a_tail_of_bones() {
        let s = build(&[("hip", "", [0.0, 0.0, 0.0]), ("t1", "hip", [0.0, 0.0, -0.3]), ("t2", "t1", [0.0, 0.0, -0.3]), ("t3", "t2", [0.0, 0.0, -0.3]), ("t4", "t3", [0.0, 0.0, -0.3])]);
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        let t = Vec3::new(0.5, 0.4, -0.6);
        chain_fabrik(&s, &mut pose, &mut w, &[1, 2, 3, 4], t, 1.0, None);
        assert!((w[4].t - t).length() < 1e-3, "{}", w[4].t);
        // the world transforms agree with a fresh evaluation of the local pose
        assert!((s.world(&pose)[4].t - w[4].t).length() < 1e-5);
    }

    #[test]
    fn look_at_turns_the_head_within_its_limit_and_spreads_the_turn() {
        let s = build(&[("spine", "", [0.0, 1.0, 0.0]), ("neck", "spine", [0.0, 0.5, 0.0]), ("head", "neck", [0.0, 0.1, 0.0])]);
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        // the head looks along +Z; the target is 45 degrees to the side
        let t = w[2].t + Vec3::new(1.0, 0.0, 1.0);
        look_at(&s, &mut pose, &mut w, &[(0, 0.2), (1, 0.3), (2, 0.5)], 2, Vec3::Z, t, FRAC_PI_2, 1.0);
        let f = w[2].r * Vec3::Z;
        assert!(angle_between(f, t - w[2].t) < 0.01, "looks at it: {f}");
        assert!(angle_between(w[0].r * Vec3::Z, Vec3::Z) > 0.05, "the spine takes some of the turn");
        // a close target low to the side: the turning spine carries the head, and it still ends on target
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        let t = w[2].t + Vec3::new(0.3, -0.4, 0.25);
        look_at(&s, &mut pose, &mut w, &[(0, 0.3), (1, 0.3), (2, 0.4)], 2, Vec3::Z, t, FRAC_PI_2, 1.0);
        assert!(angle_between(w[2].r * Vec3::Z, t - w[2].t) < 0.002, "{}", angle_between(w[2].r * Vec3::Z, t - w[2].t));
        // a target beyond the limit: the head stops at the limit
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        let t = w[2].t + Vec3::new(1.0, 0.0, -0.3);
        look_at(&s, &mut pose, &mut w, &[(1, 0.4), (2, 0.6)], 2, Vec3::Z, t, 60f32.to_radians(), 1.0);
        let turned = angle_between(w[2].r * Vec3::Z, Vec3::Z).to_degrees();
        assert!((turned - 60.0).abs() < 0.5, "{turned}");
        // straight behind: faded out, no flip
        let mut pose = s.rest.clone();
        let mut w = s.world(&pose);
        let behind = w[2].t - Vec3::Z;
        look_at(&s, &mut pose, &mut w, &[(2, 1.0)], 2, Vec3::Z, behind, 60f32.to_radians(), 1.0);
        assert!(angle_between(w[2].r * Vec3::Z, Vec3::Z) < 1e-4);
    }

    fn mixamo() -> Rig {
        let s = humanoid(
            ["Hips", "Spine", "Spine1", "Spine2", "Neck", "Head", "{s}Shoulder", "{s}Arm", "{s}ForeArm", "{s}Hand", "{s}UpLeg", "{s}Leg", "{s}Foot", "{s}ToeBase"],
            "Left",
            "Right",
            &[],
        );
        let m = crate::skeleton::detect(&s);
        Rig::new(s, m)
    }

    #[test]
    fn rig_measures_legs_and_faces_forward() {
        let r = mixamo();
        assert!((r.leg_len - 0.87).abs() < 1e-4, "{}", r.leg_len);
        assert!((r.forward - Vec3::Z).length() < 1e-5, "{}", r.forward);
        // ankles 6 cm above the floor (hips 1 m up, legs 0.05 + 0.45 + 0.42 down)
        assert!((r.ankle[0] - 0.08).abs() < 1e-4, "{:?}", r.ankle);
    }

    /// Run foot planting on a slope that rises towards +X (`grade` metres per metre) for `frames`.
    fn plant_on_slope(grade: f32, frames: usize) -> (Rig, Vec<Trs>, Vec<Xf>, EntIk) {
        let rig = mixamo();
        let place = Xf { t: Vec3::new(10.0, 5.0, 3.0), r: Quat::IDENTITY, s: 1.0 };
        let ground = move |x: f32, _z: f32, top: f32| -> Option<(f32, Vec3)> {
            let h = 5.0 + (x - 10.0) * grade;
            (h <= top).then(|| (h, Vec3::new(-grade, 1.0, 0.0).normalize()))
        };
        let mut st = EntIk::default();
        let mut pose = rig.skel.rest.clone();
        let mut world = rig.skel.world(&pose);
        for _ in 0..frames {
            pose = rig.skel.rest.clone();
            world = rig.skel.world(&pose);
            plant_feet(&rig, &mut st, &mut pose, &mut world, place, &ground, 1.0 / 60.0);
        }
        (rig, pose, world, st)
    }

    #[test]
    fn feet_stand_on_a_slope_and_the_pelvis_drops() {
        let grade = 0.3;
        let (rig, pose, world, st) = plant_on_slope(grade, 120);
        let place = Xf { t: Vec3::new(10.0, 5.0, 3.0), r: Quat::IDENTITY, s: 1.0 };
        for (i, s) in ["l", "r"].iter().enumerate() {
            let f = world[rig.map.get(&format!("foot_{s}")).unwrap()].t;
            let fw = place.point(f);
            let ground = 5.0 + (fw.x - 10.0) * grade;
            // the ankle stands its rest height above the ground under it
            assert!((fw.y - (ground + rig.ankle[i])).abs() < 0.01, "foot_{s} at {fw}, ground {ground}");
        }
        // the downhill (right, -X) foot went down, so the hips came down with it
        let hips = rig.map.get("hips").unwrap();
        let drop = world[hips].t.y - rig.rest_world[hips].t.y;
        assert!(drop < -0.025 && (drop - st.pelvis).abs() < 1e-4, "pelvis offset {drop}");
        // world transforms are those of the local pose
        let fresh = rig.skel.world(&pose);
        assert!((fresh[rig.map.get("foot_l").unwrap()].t - world[rig.map.get("foot_l").unwrap()].t).length() < 1e-5);
        // the feet turn with the slope
        let fr = world[rig.map.get("foot_r").unwrap()].r;
        let tilt = angle_between(fr * Vec3::Y, Vec3::Y).to_degrees();
        assert!((tilt - grade.atan().to_degrees()).abs() < 1.0, "foot tilt {tilt}");
    }

    #[test]
    fn foot_planting_blends_in_without_popping_and_flat_ground_changes_nothing() {
        // flat ground at the character's floor: nothing moves
        let (rig, _, world, st) = plant_on_slope(0.0, 10);
        for (n, (w, r)) in world.iter().zip(&rig.rest_world).enumerate() {
            assert!((w.t - r.t).length() < 1e-4, "node {} moved", rig.skel.names[n]);
        }
        assert!(st.pelvis.abs() < 1e-5);
        // once settled, a step down in the ground is followed smoothly
        let place = Xf { t: Vec3::new(0.0, 0.0, 0.0), r: Quat::IDENTITY, s: 1.0 };
        let mut st = EntIk::default();
        let mut last: Option<f32> = None;
        for frame in 0..90 {
            let h = if frame < 30 { 0.0 } else { -0.2 };
            let ground = move |_x: f32, _z: f32, _top: f32| Some((h, Vec3::Y));
            let mut pose = rig.skel.rest.clone();
            let mut w = rig.skel.world(&pose);
            plant_feet(&rig, &mut st, &mut pose, &mut w, place, &ground, 1.0 / 60.0);
            let y = w[rig.map.get("foot_l").unwrap()].t.y;
            if let Some(l) = last {
                assert!((y - l).abs() < 0.05, "frame {frame}: foot jumped from {l} to {y}");
            }
            last = Some(y);
        }
        assert!((last.unwrap() - (rig.ankle[0] - 0.2)).abs() < 0.01, "settled on the lower ground: {last:?}");
    }

    #[test]
    fn a_planted_foot_stays_put_while_the_body_moves() {
        let rig = mixamo();
        let mut st = EntIk::default();
        let ground = |_x: f32, _z: f32, _top: f32| Some((0.0, Vec3::Y));
        let foot = rig.map.get("foot_l").unwrap();
        let mut first = None;
        for frame in 0..10 {
            // the character slides 1 cm a frame while its clip holds the foot planted
            let place = Xf { t: Vec3::new(frame as f32 * 0.01, 0.0, 0.0), r: Quat::IDENTITY, s: 1.0 };
            let mut pose = rig.skel.rest.clone();
            let mut w = rig.skel.world(&pose);
            plant_feet(&rig, &mut st, &mut pose, &mut w, place, &ground, 1.0 / 60.0);
            let p = place.point(w[foot].t);
            let f0 = *first.get_or_insert(p);
            assert!((p - f0).length() < 2e-3, "frame {frame}: the foot slid to {p} from {f0}");
        }
        assert!(st.feet[0].contact && st.feet[0].lock.is_some());
    }

    #[test]
    fn reach_targets_move_hands_and_turn_the_head() {
        let rig = mixamo();
        let mut pose = rig.skel.rest.clone();
        let mut w = rig.skel.world(&pose);
        let hand = rig.map.get("hand_l").unwrap();
        let t = Vec3::new(0.3, 1.2, 0.35);
        let head = rig.map.get("head").unwrap();
        let look = Vec3::new(1.0, 1.6, 1.0);
        let out = reach(
            &rig,
            &mut pose,
            &mut w,
            &[Reach { chain: "hand_l", target: t, pole: None, weight: 1.0, root: None }, Reach { chain: "head", target: look, pole: None, weight: 1.0, root: None }, Reach { chain: "nope", target: t, pole: None, weight: 1.0, root: None }],
        );
        assert!((w[hand].t - t).length() < 1e-3, "{}", w[hand].t);
        assert!(angle_between(w[head].r * rig.local_forward(head), look - w[head].t) < 0.01);
        assert!(out[2]["error"].as_str().unwrap().contains("no chain"));
        // a custom chain by bone name: the right arm from its shoulder (FABRIK, 4 joints)
        let mut pose = rig.skel.rest.clone();
        let mut w = rig.skel.world(&pose);
        let t = Vec3::new(-0.4, 1.1, 0.3);
        reach(&rig, &mut pose, &mut w, &[Reach { chain: "RightHand", target: t, pole: None, weight: 1.0, root: Some("RightShoulder") }]);
        assert!((w[rig.map.get("hand_r").unwrap()].t - t).length() < 2e-3, "{}", w[rig.map.get("hand_r").unwrap()].t);
    }
}
