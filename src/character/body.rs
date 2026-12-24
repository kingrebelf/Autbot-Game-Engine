//! What the player's body does on top of its clips: it leans into speeding up, stopping and turning, gives at the
//! knees when it lands, points its chest and arms where the camera aims whatever the legs are doing, and looks where
//! the camera looks. Everything runs on critically damped springs, so nothing pops.
//!
//! `Dynamics::track` follows the character's movement every frame; `apply` changes the pose the animation graph made,
//! before interactions and foot IK (`anim::tick`). Legs are solved again after the body has moved, so the feet stay
//! where the clip put them.

use super::LocoState;
use crate::anim::{Model, Trs};
use crate::camera3p::Spring;
use crate::engine::Engine;
use crate::ik::{self, Rig};
use glam::{Quat, Vec2, Vec3};
use std::sync::Arc;

/// The body's movement in its own frame, and the springs behind the pose.
#[derive(Clone, Debug, Default)]
pub struct Dynamics {
    /// horizontal velocity last frame (left, ahead)
    vel: Vec2,
    /// lean (radians): to the left, ahead
    lean: [Spring; 2],
    /// how far the hips have sunk after a landing, metres
    dip: Spring,
    /// where the head and the aim point against the body's facing (radians): yaw (+ left), pitch (+ up)
    look: [Spring; 2],
    look_w: Spring,
    pub aim_w: Spring,
    /// seconds stood still, and how many idle variations there have been
    pub still: f32,
    pub fidgets: u32,
    /// seconds a landing speed is still passed to the graph
    fall_left: f32,
    pub fall: f32,
    /// the aiming pose's chest turn (model space) of the model it was read from
    aim_chest: Option<(String, Quat)>,
}

/// Most the body leans, radians.
const MAX_LEAN: f32 = 0.2;

impl Dynamics {
    /// Follow the character for one frame. `vel` is its horizontal velocity in its own frame (left, ahead), `aim` the
    /// camera's direction against its facing (yaw + left, pitch + up, radians).
    pub fn track(&mut self, s: &LocoState, vel: Vec2, aim: Vec2, dt: f32) {
        let dt = dt.clamp(1e-4, 0.1);
        let acc = (vel - self.vel) / dt;
        self.vel = vel;
        // a body leans against the force on its feet; a walker's weight shift is far less than physics' full angle
        let w = if s.grounded && !s.swimming && !s.sliding { 1.0 } else { 0.0 };
        let want = |a: f32, k: f32| ((a / 9.81 * k).clamp(-MAX_LEAN, MAX_LEAN) * w) as f64;
        self.lean[0].step(want(acc.x, 0.3), 0.22, dt as f64);
        self.lean[1].step(want(acc.y, 0.16), 0.24, dt as f64);
        self.dip.step(0.0, 0.26, dt as f64);
        self.fall_left -= dt;
        if self.fall_left <= 0.0 {
            self.fall = 0.0;
        }
        if let Some(v) = s.landed {
            // (the landing clips bend the knees themselves: this is for landing on the run)
            let k = if s.speed < 1.5 { 0.25 } else { 0.6 };
            self.dip.v += (v * k).min(6.0) as f64;
            self.fall = v;
            self.fall_left = 0.25;
        }
        self.aim_w.step(s.aiming as u8 as f64, 0.12, dt as f64);
        // the head follows the camera as far as a neck goes, and gives up when it looks behind
        let behind = ((aim.x.abs() - 1.9) / 0.5).clamp(0.0, 1.0);
        let free = if s.swimming || !s.grounded || s.action == "roll" { 0.0 } else { 1.0 - behind };
        self.look_w.step((free * if s.aiming { 1.0 } else { 0.75 }) as f64, 0.35, dt as f64);
        let t = if s.aiming { 0.05 } else { 0.22 };
        self.look[0].step(dead_zone(aim.x).clamp(-1.25, 1.25) as f64, t, dt as f64);
        self.look[1].step(aim.y.clamp(-1.1, 1.1) as f64, t, dt as f64);
        self.still = if s.action == "idle" && !s.aiming { self.still + dt } else { 0.0 };
    }

    /// The idle variation to start now (1.. in `animation::FIDGETS`), 0 for none, -1 to stop one. Every twelve to twenty
    /// seconds of standing about, the same ones in the same order in every run.
    pub fn fidget(&mut self, busy: bool) -> f32 {
        if busy || self.still <= 0.0 {
            return -1.0;
        }
        let h = |n: u32| (n.wrapping_mul(2_654_435_761).rotate_left(13) >> 8) % 1000;
        // (a variation itself takes about five seconds of it)
        let wait = 12.0 + h(self.fidgets * 2 + 1) as f32 * 0.011;
        if self.still < wait {
            return 0.0;
        }
        if self.still > wait + 0.2 {
            self.fidgets += 1;
            self.still = 1e-3;
            return 0.0;
        }
        (1 + h(self.fidgets * 2) % super::animation::FIDGETS.len() as u32) as f32
    }

    /// Nothing to add to the pose.
    fn idle(&self) -> bool {
        let small = |s: &Spring, e: f64| s.x.abs() < e;
        small(&self.lean[0], 1e-3) && small(&self.lean[1], 1e-3) && small(&self.dip, 1e-3) && small(&self.look_w, 1e-2) && small(&self.aim_w, 1e-2)
    }

    /// Put the body's own movement over a pose. `aim_chest` is how the aiming clip holds the chest (None: no such clip).
    pub fn pose(&self, rig: &Rig, pose: &mut [Trs], aim_chest: Option<Quat>) {
        if self.idle() {
            return;
        }
        let skel = &rig.skel;
        let Some(hips) = rig.map.get("hips") else { return };
        let mut world = skel.world(pose);
        // the model's own directions: ahead, up, left
        let ahead = rig.forward;
        let left = Vec3::Y.cross(ahead).normalize_or(Vec3::X);
        let legs = [rig.leg(0), rig.leg(1)];
        let feet = legs.map(|l| l.map(|l| (world[l[2]].t, world[l[2]].r, world[l[1]].t)));
        // lean and give: the whole body about the ground under it, then the legs back to their feet
        let (side, on) = (self.lean[0].x as f32, self.lean[1].x as f32);
        let dip = (self.dip.x as f32).clamp(0.0, 0.32) * (rig.leg_len / 0.85);
        if side.abs() > 1e-4 || on.abs() > 1e-4 || dip > 1e-4 {
            let q = Quat::from_axis_angle(left, on) * Quat::from_axis_angle(ahead, -side);
            let at = world[hips].t;
            // (the hips go back a little as they sink, the chest forward, as in a squat)
            let to = q * at - Vec3::Y * dip - ahead * (dip * 0.25);
            skel.rotate_world(pose, &mut world, hips, Quat::from_axis_angle(left, dip * 0.9) * q);
            skel.translate_world(pose, &mut world, hips, to - at);
            for (l, f) in legs.iter().zip(feet) {
                let (Some([a, b, c]), Some((t, r, knee))) = (*l, f) else { continue };
                let pole = knee + ahead * rig.leg_len;
                ik::two_bone(skel, pose, &mut world, [a, b, c], t, Some(pole), 0.02 * rig.leg_len, 1.0);
                skel.set_world_rot(pose, &mut world, c, r);
            }
        }
        let (yaw, pitch) = (self.look[0].x as f32, self.look[1].x as f32);
        let turn = |y: f32, p: f32| Quat::from_rotation_y(y) * Quat::from_axis_angle(left, -p);
        // aiming: the chest is brought round over the spine to where the aiming clip has it, turned to the target
        let aim = self.aim_w.x as f32;
        let spine: Vec<usize> = ["spine", "chest", "upper_chest"].iter().filter_map(|b| rig.map.get(b)).collect();
        if aim > 0.01
            && let (Some(chest), Some(&top)) = (aim_chest, spine.last())
        {
            let want = turn(yaw, pitch) * chest;
            let n = spine.len();
            for (i, &b) in spine.iter().enumerate() {
                let rest = want * world[top].r.inverse();
                let rest = if rest.w < 0.0 { -rest } else { rest };
                skel.rotate_world(pose, &mut world, b, Quat::IDENTITY.slerp(rest, aim / (n - i) as f32));
            }
        }
        // the look: neck and head
        let w = self.look_w.x as f32;
        if w > 0.01
            && let Some(head) = rig.map.get("head")
        {
            // (what the chest has turned already does not need the neck)
            let face = world[head].r * (rig.rest_world[head].r.inverse() * ahead);
            let left_to_go = |y: f32| wrap(y - face.dot(left).atan2(face.dot(ahead)));
            let y = left_to_go(yaw).clamp(-1.1, 1.1) * w;
            let p = ((pitch * 0.7) - face.y.clamp(-1.0, 1.0).asin()).clamp(-0.6, 0.6) * w;
            // about the direction the head faces, so a turned head nods and does not tilt
            let nod = |y: f32, p: f32| Quat::from_rotation_y(y) * Quat::from_axis_angle(Vec3::Y.cross(face.with_y(0.0)).normalize_or(left), -p);
            if let Some(neck) = rig.map.get("neck") {
                skel.rotate_world(pose, &mut world, neck, nod(y * 0.4, p * 0.4));
            }
            skel.rotate_world(pose, &mut world, head, nod(y * 0.6, p * 0.6));
        }
    }
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

/// A dead zone of two degrees with a smooth edge: the head does not follow every tremble of the mouse.
fn dead_zone(x: f32) -> f32 {
    let e = 0.035;
    if x.abs() < e { x * x.abs() / e } else { x }
}

/// The player's body, between the animation graph and the interactions (anim::tick).
pub fn apply(e: &mut Engine, id: u32, model: &Arc<Model>, pose: &mut [Trs]) {
    if Some(id) != e.character.body_entity || !super::active(e) || e.anims.ragdolls.active(id) || e.interact.posing(id) {
        return;
    }
    let mesh = e.character.body_model().to_string();
    let Ok(rig) = ik::rig_for(&mut e.anims.ik, &mesh, model, None) else { return };
    if rig.skel.len() != pose.len() {
        return;
    }
    let d = &mut e.character.moves;
    if d.aim_w.x > 0.01 && d.aim_chest.as_ref().is_none_or(|c| c.0 != mesh) {
        let chest = rig.map.get("upper_chest").or_else(|| rig.map.get("chest"));
        d.aim_chest = model.clip("pistol_idle").zip(chest).map(|(c, n)| (mesh.clone(), rig.skel.world(&model.pose(Some(c), 0.0))[n].r));
    }
    let chest = d.aim_chest.as_ref().filter(|c| c.0 == mesh).map(|c| c.1);
    d.pose(&rig, pose, chest);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(d: &mut Dynamics, s: &LocoState, from: Vec2, to: Vec2, aim: Vec2, seconds: f32) {
        let n = (seconds * 60.0) as usize;
        for i in 0..n {
            d.track(s, from.lerp(to, (i + 1) as f32 / n as f32), aim, 1.0 / 60.0);
        }
    }

    fn on_foot() -> LocoState {
        LocoState { grounded: true, action: "run", ..Default::default() }
    }

    #[test]
    fn leans_into_speed_and_settles() {
        let mut d = Dynamics::default();
        run(&mut d, &on_foot(), Vec2::ZERO, Vec2::new(0.0, 7.0), Vec2::ZERO, 0.5);
        assert!(d.lean[1].x > 0.08, "speeding up leans ahead: {}", d.lean[1].x);
        run(&mut d, &on_foot(), Vec2::new(0.0, 7.0), Vec2::new(0.0, 7.0), Vec2::ZERO, 1.5);
        assert!(d.lean[1].x.abs() < 0.01, "steady running stands up again: {}", d.lean[1].x);
        run(&mut d, &on_foot(), Vec2::new(0.0, 7.0), Vec2::ZERO, Vec2::ZERO, 0.3);
        assert!(d.lean[1].x < -0.05, "stopping leans back");
        // however hard the push, never further than the limit
        run(&mut d, &on_foot(), Vec2::ZERO, Vec2::new(500.0, 0.0), Vec2::ZERO, 0.3);
        assert!(d.lean[0].x <= MAX_LEAN as f64 + 1e-6);
    }

    #[test]
    fn a_landing_bends_the_knees_and_the_feet_stay() {
        let m = crate::charstudio::human::clips::tests::adult();
        let rig = Rig::new(m.skeleton(), crate::skeleton::detect(&m.skeleton()));
        let mut d = Dynamics::default();
        let land = LocoState { landed: Some(6.0), speed: 4.0, ..on_foot() };
        d.track(&land, Vec2::new(0.0, 4.0), Vec2::ZERO, 1.0 / 60.0);
        run(&mut d, &on_foot(), Vec2::new(0.0, 4.0), Vec2::new(0.0, 4.0), Vec2::ZERO, 0.12);
        assert!(d.dip.x > 0.08 && d.dip.x < 0.35, "{}", d.dip.x);
        let before = m.pose(m.clip("idle"), 0.3);
        let mut after = before.clone();
        d.pose(&rig, &mut after, None);
        let (a, b) = (rig.skel.world(&before), rig.skel.world(&after));
        let (foot, hips) = (rig.map.get("foot_l").unwrap(), rig.map.get("hips").unwrap());
        assert!((a[foot].t - b[foot].t).length() < 0.01, "the foot moved {:?}", b[foot].t - a[foot].t);
        assert!(b[hips].t.y < a[hips].t.y - 0.05);
    }

    #[test]
    fn aiming_points_the_arms_at_the_target_whatever_the_legs_do() {
        let m = crate::charstudio::human::clips::tests::adult();
        let rig = Rig::new(m.skeleton(), crate::skeleton::detect(&m.skeleton()));
        let world = |p: &[Trs]| rig.skel.world(p);
        let chest = rig.map.get("upper_chest").unwrap();
        let held = m.pose(m.clip("pistol_idle"), 0.0);
        let aim_chest = world(&held)[chest].r;
        let s = LocoState { aiming: true, ..on_foot() };
        let gun = |p: &[Trs]| {
            let w = world(p);
            let at = |b: &str| w[rig.map.get(b).unwrap()].t;
            (at("hand_r") - (at("upper_arm_l") + at("upper_arm_r")) * 0.5).normalize()
        };
        let straight = gun(&held);
        for (clip, yaw, pitch) in [("walk_left", 0.0, 0.0), ("walk_right", 0.5, 0.0), ("walk_back", -0.4, 0.4), ("run", 0.0, -0.5)] {
            let mut d = Dynamics::default();
            run(&mut d, &s, Vec2::ZERO, Vec2::ZERO, Vec2::new(yaw, pitch), 1.5);
            let mut p = m.pose(m.clip(clip), 0.2);
            // the graph's aiming layer: the arms' own turns from the aiming clip
            for (n, name) in m.names.iter().enumerate() {
                let arm = ["clavicle", "upperarm", "lowerarm", "hand", "index", "middle", "ring", "pinky", "thumb"].iter().any(|a| name.starts_with(a));
                if arm {
                    p[n] = held[n];
                }
            }
            d.pose(&rig, &mut p, Some(aim_chest));
            let want = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch) * straight;
            let off = gun(&p).dot(want).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(off < 5.0, "{clip} at yaw {yaw} pitch {pitch}: the hand is {off:.1} degrees off");
        }
    }

    #[test]
    fn stands_about_with_a_variation_now_and_then() {
        let mut d = Dynamics::default();
        let s = LocoState { grounded: true, action: "idle", ..Default::default() };
        let (mut starts, mut last) = (vec![], 0.0);
        for i in 0..60 * 90 {
            d.track(&s, Vec2::ZERO, Vec2::ZERO, 1.0 / 60.0);
            let f = d.fidget(false);
            if f > 0.0 && last <= 0.0 {
                starts.push((i / 60, f));
            }
            last = f;
        }
        assert!((3..=9).contains(&starts.len()), "{starts:?}");
        d.track(&LocoState { grounded: true, action: "walk", ..Default::default() }, Vec2::ZERO, Vec2::ZERO, 1.0 / 60.0);
        assert_eq!(d.fidget(false), -1.0, "walking off stops it");
    }
}
