//! Procedural poses for interactions, for any humanoid (they work on the humanoid map, in model space, so a model
//! needs no clips): sitting, bending down to pick something up, carrying with both arms, lifting a leg over an
//! obstacle; then reaches (hands on a handle or a wheel, feet on pedals) and looking at someone, through the IK
//! solvers of ik.rs. Each layer has a weight 0..1 so it blends in and out over the animated pose.

use crate::anim::Trs;
use crate::ik::{arc, reach, two_bone, Reach, Rig};
use crate::skeleton::Xf;
use glam::{Quat, Vec3};

/// What an interaction does to a character's pose this frame. Targets are in the site frame.
#[derive(Clone, Debug, Default)]
pub struct Layer {
    /// sitting: thighs forward, shins down, hands on the lap
    pub sit: f32,
    /// carrying something big with both arms
    pub carry: f32,
    /// bending down (pick up): hips lowered, back bent, feet kept where they are
    pub bend: f32,
    /// stepping over or vaulting: weight and progress 0..1
    pub step: f32,
    pub step_phase: f32,
    pub vault: bool,
    /// (chain, target, weight): hand_l, hand_r, foot_l, foot_r
    pub reaches: Vec<(String, Vec3, f32)>,
    /// look at a point (head and eyes), weight
    pub look: Option<(Vec3, f32)>,
}

impl Layer {
    pub fn is_empty(&self) -> bool {
        self.sit <= 0.0 && self.carry <= 0.0 && self.bend <= 0.0 && self.step <= 0.0 && self.reaches.iter().all(|r| r.2 <= 0.0) && self.look.is_none_or(|l| l.1 <= 0.0)
    }
}

/// Turn bone `a` (world rotation, carrying its children) so that the direction from it to node `b` moves
/// towards `dir` by weight `w`.
fn aim(rig: &Rig, pose: &mut [Trs], world: &mut Vec<Xf>, a: usize, b: usize, dir: Vec3, w: f32) {
    if w <= 0.0 {
        return;
    }
    let cur = world[b].t - world[a].t;
    if cur.length_squared() < 1e-10 {
        return;
    }
    let q = Quat::IDENTITY.slerp(arc(cur, dir), w.min(1.0));
    rig.skel.rotate_world(pose, world, a, q);
}

fn bone(rig: &Rig, n: &str) -> Option<usize> {
    rig.map.get(n)
}

/// The pose part of a layer (before IK): sit, bend, carry, step.
pub fn apply_pre(rig: &Rig, pose: &mut [Trs], l: &Layer) {
    if l.sit <= 0.0 && l.carry <= 0.0 && l.bend <= 0.0 && l.step <= 0.0 {
        return;
    }
    let up = Vec3::Y;
    let f = rig.forward.with_y(0.0).normalize_or(Vec3::Z);
    // turning `up` about `lat` by a positive angle moves it towards `f`: bending forward
    let lat = up.cross(f).normalize_or(Vec3::X);
    let mut world = rig.skel.world(pose);
    let w = &mut world;
    let feet: Vec<(usize, Vec3)> = ["foot_l", "foot_r"].iter().filter_map(|n| bone(rig, n)).map(|n| (n, w[n].t)).collect();
    let limb = |s: &str, side: &str| -> Option<(usize, usize, usize)> {
        let (a, b, c) = match s {
            "leg" => (format!("upper_leg_{side}"), format!("lower_leg_{side}"), format!("foot_{side}")),
            _ => (format!("upper_arm_{side}"), format!("lower_arm_{side}"), format!("hand_{side}")),
        };
        Some((bone(rig, &a)?, bone(rig, &b)?, bone(rig, &c)?))
    };
    if l.sit > 0.0 {
        for side in ["l", "r"] {
            if let Some((a, b, c)) = limb("leg", side) {
                aim(rig, pose, w, a, b, f - up * 0.1, l.sit);
                aim(rig, pose, w, b, c, -up + f * 0.12, l.sit);
            }
            if let Some((a, b, c)) = limb("arm", side) {
                aim(rig, pose, w, a, b, -up * 0.9 + f * 0.35, l.sit * 0.8);
                aim(rig, pose, w, b, c, f - up * 0.35, l.sit * 0.8);
            }
        }
    }
    if l.bend > 0.0 {
        if let Some(h) = bone(rig, "hips") {
            let drop = l.bend * 0.3 * rig.leg_len;
            rig.skel.translate_world(pose, w, h, -up * drop);
            rig.skel.rotate_world(pose, w, h, Quat::from_axis_angle(lat, 0.35 * l.bend));
        }
        for (n, a) in [("spine", 0.35), ("chest", 0.25)] {
            if let Some(b) = bone(rig, n) {
                rig.skel.rotate_world(pose, w, b, Quat::from_axis_angle(lat, a * l.bend));
            }
        }
    }
    if l.carry > 0.0 {
        if let Some(b) = bone(rig, "spine") {
            rig.skel.rotate_world(pose, w, b, Quat::from_axis_angle(lat, -0.08 * l.carry));
        }
        for side in ["l", "r"] {
            if let Some((a, b, c)) = limb("arm", side) {
                aim(rig, pose, w, a, b, f * 0.5 - up * 0.85, l.carry);
                aim(rig, pose, w, b, c, f, l.carry);
            }
        }
    }
    if l.step > 0.0 {
        let p = l.step_phase.clamp(0.0, 1.0);
        let lead = (std::f32::consts::PI * p).sin() * l.step;
        let trail = (std::f32::consts::PI * (p * 1.4 - 0.4).clamp(0.0, 1.0)).sin() * l.step;
        for (side, k) in [("l", lead), ("r", if l.vault { lead } else { trail })] {
            if let Some((a, b, c)) = limb("leg", side) {
                aim(rig, pose, w, a, b, f * 0.85 + up * if l.vault { 0.45 } else { 0.25 }, k);
                aim(rig, pose, w, b, c, -up * 0.7 - f * 0.25, k);
            }
        }
    }
    // bending keeps the feet where they stood: the legs bend instead
    if l.bend > 0.0 {
        for (side, (foot, at)) in ["l", "r"].iter().zip(feet) {
            if let Some((a, b, c)) = limb("leg", side) {
                debug_assert_eq!(c, foot);
                let pole = w[b].t + f * rig.leg_len;
                two_bone(&rig.skel, pose, w, [a, b, c], at, Some(pole), 0.01 * rig.leg_len, 1.0);
            }
        }
    }
}

/// The IK part of a layer (after the pose and foot planting): reaches and the look, with targets in the site
/// frame turned into model space by `place`.
pub fn apply_post(rig: &Rig, place: Xf, pose: &mut [Trs], l: &Layer) {
    if l.reaches.iter().all(|r| r.2 <= 0.0) && l.look.is_none_or(|x| x.1 <= 0.0) {
        return;
    }
    let mut world = rig.skel.world(pose);
    let mut list: Vec<Reach> = l.reaches.iter().filter(|r| r.2 > 0.0).map(|(c, t, w)| Reach { chain: c.as_str(), target: place.inv_point(*t), pole: None, weight: w.min(1.0), root: None }).collect();
    if let Some((t, w)) = l.look.filter(|x| x.1 > 0.0) {
        list.push(Reach { chain: "head", target: place.inv_point(t), pole: None, weight: w.min(1.0), root: None });
    }
    reach(rig, pose, &mut world, &list);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig() -> Rig {
        crate::ragdoll::tests::rig()
    }

    fn dir(rig: &Rig, pose: &[Trs], a: &str, b: &str) -> Vec3 {
        let w = rig.skel.world(pose);
        (w[rig.map.get(b).unwrap()].t - w[rig.map.get(a).unwrap()].t).normalize()
    }

    #[test]
    fn sitting_puts_the_thighs_forward_and_the_shins_down() {
        let r = rig();
        let mut pose = r.skel.rest.clone();
        apply_pre(&r, &mut pose, &Layer { sit: 1.0, ..Default::default() });
        let thigh = dir(&r, &pose, "upper_leg_l", "lower_leg_l");
        let shin = dir(&r, &pose, "lower_leg_r", "foot_r");
        assert!(thigh.dot(r.forward) > 0.95, "thigh forward: {thigh:?}");
        assert!(shin.y < -0.95, "shin down: {shin:?}");
        // half weight is half way
        let mut half = r.skel.rest.clone();
        apply_pre(&r, &mut half, &Layer { sit: 0.5, ..Default::default() });
        let t2 = dir(&r, &half, "upper_leg_l", "lower_leg_l");
        assert!(t2.dot(r.forward) > 0.5 && t2.dot(r.forward) < 0.9, "{t2:?}");
    }

    #[test]
    fn the_mannequin_sits_with_its_knees_forward() {
        let r = crate::ragdoll::mannequin_rig();
        let mut pose = crate::character::mannequin::Mannequin::default().local_pose();
        apply_pre(&r, &mut pose, &Layer { sit: 1.0, ..Default::default() });
        let thigh = dir(&r, &pose, "upper_leg_l", "lower_leg_l");
        assert!(thigh.dot(Vec3::Z) > 0.9, "the mannequin faces +Z, so its thighs point +Z: {thigh:?}");
        // the drawn pieces follow: the knee pieces are in front of the hips
        let pieces = crate::character::mannequin::pieces_pose(glam::Mat4::IDENTITY, &pose);
        let front = pieces.iter().map(|(_, m, _)| m.w_axis.z).fold(f32::MIN, f32::max);
        assert!(front > 0.3, "something sticks out in front: {front}");
    }

    #[test]
    fn bending_down_keeps_the_feet_planted_and_lowers_the_hands() {
        let r = rig();
        let rest = r.skel.rest.clone();
        let w0 = r.skel.world(&rest);
        let mut pose = rest.clone();
        apply_pre(&r, &mut pose, &Layer { bend: 1.0, ..Default::default() });
        let w1 = r.skel.world(&pose);
        for f in ["foot_l", "foot_r"] {
            let n = r.map.get(f).unwrap();
            assert!(w0[n].t.distance(w1[n].t) < 0.01, "{f} stays: {:?} -> {:?}", w0[n].t, w1[n].t);
        }
        let h = r.map.get("head").unwrap();
        assert!(w1[h].t.y < w0[h].t.y - 0.3, "the head comes down: {} -> {}", w0[h].t.y, w1[h].t.y);
        assert!(w1[h].t.dot(r.forward) > w0[h].t.dot(r.forward) + 0.1, "and forward");
    }

    #[test]
    fn reaches_put_the_hands_on_their_targets() {
        let r = rig();
        let place = Xf { t: Vec3::new(4.0, 2.0, -3.0), r: Quat::from_rotation_y(0.4), s: 1.0 };
        let mut pose = r.skel.rest.clone();
        // carry a box held in front of the chest with both hands on its sides
        let box_c = place.point(Vec3::new(0.0, 1.15, 0.0) + r.forward * 0.4);
        let side = place.r * Vec3::X * 0.2;
        let l = Layer { carry: 1.0, reaches: vec![("hand_l".into(), box_c + side, 1.0), ("hand_r".into(), box_c - side, 1.0)], ..Default::default() };
        apply_pre(&r, &mut pose, &l);
        apply_post(&r, place, &mut pose, &l);
        let w = r.skel.world(&pose);
        for (c, t) in [("hand_l", box_c + side), ("hand_r", box_c - side)] {
            let got = place.point(w[r.map.get(c).unwrap()].t);
            assert!(got.distance(t) < 0.03, "{c}: {got:?} vs {t:?}");
        }
        // looking at someone to the left turns the head that way
        let mut p2 = r.skel.rest.clone();
        let target = place.point(Vec3::new(3.0, 1.6, 0.5));
        apply_post(&r, place, &mut p2, &Layer { look: Some((target, 1.0)), ..Default::default() });
        let h = r.map.get("head").unwrap();
        let wf = r.skel.world(&p2)[h].r * (r.rest_world[h].r.inverse() * r.forward);
        assert!(wf.x > 0.5, "head turned towards +x: {wf:?}");
    }

    #[test]
    fn stepping_over_lifts_the_lead_knee_at_mid_step() {
        let r = rig();
        let rest = r.skel.rest.clone();
        let knee = r.map.get("lower_leg_l").unwrap();
        let y0 = r.skel.world(&rest)[knee].t.y;
        let mut pose = rest.clone();
        apply_pre(&r, &mut pose, &Layer { step: 1.0, step_phase: 0.5, ..Default::default() });
        let y1 = r.skel.world(&pose)[knee].t.y;
        assert!(y1 > y0 + 0.25, "knee lifted: {y0} -> {y1}");
        let mut end = rest.clone();
        apply_pre(&r, &mut end, &Layer { step: 1.0, step_phase: 1.0, ..Default::default() });
        assert!((r.skel.world(&end)[knee].t.y - y0).abs() < 0.02, "down again at the end");
    }
}
