//! What people have with them: an umbrella in the rain, a phone they look at, a bag from the shops, a backpack.
//!
//! `data.carry` of an animated person lists the things (`["umbrella", "backpack"]`, `"umbrella#b02020"` for a colour);
//! residents get theirs from population/things.rs. No clip knows about them: after a clip is sampled the arm that holds
//! something is put where such a thing is held (`arms`), whatever the legs do, and when the pose is final the thing is
//! hung on the hand, the forearm or the back (`places`). It works on any skeleton with the generator's bone names, so a
//! person who changes to another level of detail keeps everything.

pub mod models;

use crate::anim::{Model, Trs};
use crate::engine::Engine;
use crate::renderer::{EntGpu, EntityDraw, MeshRange};
use crate::skeleton::Xf;
use glam::{DMat3, DVec3, Mat3, Mat4, Quat, Vec3};
use rustc_hash::FxHashMap;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Thing {
    Umbrella,
    /// a bag from the shops, a briefcase, a basket: at the end of a hanging arm
    ShoppingBag,
    Briefcase,
    Basket,
    /// in the crook of the arm
    Handbag,
    /// a box in both arms
    Parcel,
    Cup,
    /// a phone that is looked at
    Phone,
    /// a phone at the ear
    Call,
    ShoulderBag,
    Backpack,
}

pub const KINDS: usize = 11;

impl Thing {
    /// In the order in which they get a hand.
    pub const ALL: [Thing; KINDS] = [
        Thing::Umbrella,
        Thing::ShoppingBag,
        Thing::Briefcase,
        Thing::Basket,
        Thing::Handbag,
        Thing::Parcel,
        Thing::Cup,
        Thing::Phone,
        Thing::Call,
        Thing::ShoulderBag,
        Thing::Backpack,
    ];

    pub fn name(self) -> &'static str {
        ["umbrella", "shopping_bag", "briefcase", "basket", "handbag", "parcel", "cup", "phone", "call", "shoulder_bag", "backpack"][self as usize]
    }

    pub const fn bit(self) -> u16 {
        1 << self as u16
    }

    /// Hangs on the body and leaves the hands free.
    fn worn(self) -> bool {
        matches!(self, Thing::ShoulderBag | Thing::Backpack)
    }

    /// What it is made of, by its number in `charstudio::human::fabric::STUFFS`: its grain close by. 0: smooth.
    fn stuff(self) -> f32 {
        match self {
            Thing::Briefcase | Thing::Handbag | Thing::ShoulderBag => 7.0,
            Thing::Backpack => 2.0,
            _ => 0.0,
        }
    }

    /// Better in the hand that is not the good one.
    fn off_hand(self) -> bool {
        matches!(self, Thing::ShoppingBag | Thing::Briefcase | Thing::Basket | Thing::Handbag)
    }

    /// Seconds to take it out or put it away.
    fn takes(self) -> f32 {
        match self {
            Thing::Umbrella => 1.3,
            Thing::Phone | Thing::Call => 0.8,
            _ => 0.5,
        }
    }

    /// Not drawn beyond this, m.
    fn reach(self) -> f32 {
        match self {
            Thing::Phone | Thing::Call | Thing::Cup => 45.0,
            Thing::Umbrella => 2000.0,
            _ => 150.0,
        }
    }
}

/// Things that keep a hand busy: whoever has one does not fold their arms.
pub const IN_HAND: u16 = !(Thing::ShoulderBag.bit() | Thing::Backpack.bit());

/// Bags that somebody goes about with all day: one is enough.
const OWN_BAGS: u16 = Thing::ShoulderBag.bit() | Thing::Backpack.bit() | Thing::Handbag.bit() | Thing::Briefcase.bit();

/// The names of a set of things, as `data.carry` has them.
pub fn names(set: u16) -> Vec<&'static str> {
    Thing::ALL.iter().filter(|t| set & t.bit() != 0).map(|t| t.name()).collect()
}

/// `data.carry`: which things, and the colour asked for one of them.
fn parse(v: &Value) -> (u16, Option<(Thing, [f32; 3])>) {
    let (mut set, mut tint) = (0, None);
    let mut one = |s: &str| {
        let (name, col) = s.split_once('#').unwrap_or((s, ""));
        if let Some(t) = Thing::ALL.iter().find(|t| t.name() == name.trim()) {
            set |= t.bit();
            if col.len() == 6 && let Ok(c) = u32::from_str_radix(col, 16) {
                tint = Some((*t, [16, 8, 0].map(|k| ((c >> k & 255) as f32 / 255.0).powf(2.2))));
            }
        }
    };
    match v {
        Value::String(s) => one(s),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).for_each(one),
        _ => {}
    }
    (set, tint)
}

fn chance(seed: u32, salt: u32) -> f32 {
    crate::charlife::act::chance(seed as u64 + 1, 900 + salt, -1)
}

/// The colour of somebody's own thing.
pub fn tint(t: Thing, seed: u32) -> [f32; 3] {
    let u = chance(seed, t as u32);
    let of = |l: &[[f32; 3]]| l[(u * l.len() as f32) as usize % l.len()];
    match t {
        // (most umbrellas are black or nearly so)
        Thing::Umbrella => of(&[
            [0.016, 0.016, 0.018], [0.016, 0.016, 0.018], [0.02, 0.02, 0.022], [0.016, 0.016, 0.018], [0.02, 0.02, 0.022], [0.016, 0.022, 0.05], [0.016, 0.022, 0.05], [0.07, 0.07, 0.08],
            [0.30, 0.02, 0.025], [0.12, 0.015, 0.03], [0.02, 0.09, 0.05], [0.45, 0.36, 0.24], [0.10, 0.22, 0.40], [0.55, 0.55, 0.53], [0.60, 0.38, 0.03], [0.42, 0.12, 0.20],
        ]),
        Thing::ShoppingBag => of(&[[0.42, 0.27, 0.14], [0.42, 0.27, 0.14], [0.74, 0.73, 0.70], [0.74, 0.73, 0.70], [0.03, 0.03, 0.033], [0.45, 0.04, 0.05], [0.10, 0.25, 0.32], [0.62, 0.42, 0.42]]),
        Thing::Briefcase => of(&[[0.02, 0.018, 0.017], [0.07, 0.035, 0.02], [0.13, 0.06, 0.03]]),
        Thing::Basket => of(&[[0.34, 0.22, 0.11], [0.24, 0.15, 0.08]]),
        Thing::Handbag | Thing::ShoulderBag => of(&[[0.02, 0.019, 0.02], [0.02, 0.019, 0.02], [0.16, 0.075, 0.035], [0.28, 0.15, 0.075], [0.09, 0.045, 0.03], [0.45, 0.38, 0.29], [0.18, 0.02, 0.03], [0.05, 0.07, 0.11], [0.52, 0.49, 0.43]]),
        Thing::Backpack => of(&[[0.02, 0.02, 0.022], [0.02, 0.02, 0.022], [0.06, 0.065, 0.075], [0.03, 0.045, 0.09], [0.06, 0.08, 0.05], [0.22, 0.03, 0.03], [0.05, 0.14, 0.20], [0.24, 0.17, 0.10]]),
        _ => [1.0; 3],
    }
}

// ------------------------------------------------------------------ the body

/// One arm.
struct Arm {
    /// 1 left, -1 right
    sg: f32,
    clavicle: usize,
    upper: usize,
    lower: usize,
    hand: usize,
    /// (bone, finger from the thumb, joint)
    fingers: Vec<(usize, usize, usize)>,
    /// lengths of the upper arm and the forearm
    long: [f32; 2],
    /// the shoulder joint at rest
    shoulder: Vec3,
    /// how the forearm and the hand lie in the frame of (the way they point, the palm)
    own: [Quat; 2],
    /// the rotations of the fingers against the hand at rest
    finger_rest: Vec<Quat>,
    /// the way the thumb points at rest, in the hand's own frame
    thumb: Vec3,
    /// and each finger
    along: [Vec3; 5],
}

/// Where things go on one body, measured once per model.
pub struct Rig {
    /// from the root to the chest
    spine: Vec<usize>,
    chest_rest: Xf,
    neck: usize,
    head: usize,
    arms: [Arm; 2],
    /// their size against somebody of 1.75 m
    pub k: f32,
    /// the top of the head or hat, the front of the chest, half the width at the hips, the back
    top: f32,
    front: f32,
    hip: f32,
    pub back: f32,
    /// wears a bag already, as part of the clothes
    bagged: bool,
    /// triangles of the trunk with its clothes, at rest: straps lie on them
    trunk: Vec<[Vec3; 3]>,
}

/// Columns: the way it points, the palm, and across.
fn frame(dir: Vec3, palm: Vec3) -> Quat {
    let x = dir.normalize_or(Vec3::X);
    let y = (palm - x * palm.dot(x)).normalize_or(x.any_orthonormal_vector());
    Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize()
}

impl Rig {
    /// None for a skeleton without these bones.
    pub fn new(m: &Model) -> Option<Rig> {
        let f = |n: &str| m.names.iter().position(|x| x == n);
        let rest = m.rest_pose();
        let path = |mut n: usize| {
            let mut v = vec![n];
            while let Some(p) = m.parent(n) {
                v.push(p);
                n = p;
                if v.len() > 64 {
                    break;
                }
            }
            v.reverse();
            v
        };
        let world = |n: usize| path(n).into_iter().fold(Xf::IDENTITY, |w, b| w.mul(&Xf::of(&rest[b])));
        let chest = f("spine_03")?;
        let (neck, head) = (f("neck_01")?, f("head")?);
        let arm = |s: &str, sg: f32| -> Option<Arm> {
            let g = |b: &str| f(&format!("{b}_{s}"));
            let (clavicle, upper, lower, hand) = (g("clavicle")?, g("upperarm")?, g("lowerarm")?, g("hand")?);
            let [u, l, h] = [upper, lower, hand].map(world);
            let (index, middle, pinky) = (world(g("index_01")?).t, world(g("middle_01")?).t, world(g("pinky_01")?).t);
            let palm = (index - h.t).cross(pinky - h.t) * -sg;
            let mut fingers = vec![];
            for (k, n) in ["thumb", "index", "middle", "ring", "pinky"].iter().enumerate() {
                for j in 0..3 {
                    fingers.push((g(&format!("{n}_0{}", j + 1))?, k, j));
                }
            }
            Some(Arm {
                sg,
                clavicle,
                upper,
                lower,
                hand,
                long: [(l.t - u.t).length(), (h.t - l.t).length()],
                shoulder: u.t,
                own: [(frame(h.t - l.t, palm).inverse() * l.r).normalize(), (frame(middle - h.t, palm).inverse() * h.r).normalize()],
                finger_rest: fingers.iter().map(|x| (h.r.inverse() * world(x.0).r).normalize()).collect(),
                thumb: (h.r.inverse() * (world(g("thumb_02")?).t - world(g("thumb_01")?).t)).normalize_or(Vec3::X),
                along: {
                    let mut along = [Vec3::X; 5];
                    for (n, d) in ["thumb", "index", "middle", "ring", "pinky"].iter().zip(&mut along) {
                        *d = (h.r.inverse() * (world(g(&format!("{n}_02"))?).t - world(g(&format!("{n}_01"))?).t)).normalize_or(Vec3::X);
                    }
                    along
                },
                fingers,
            })
        };
        let arms = [arm("l", 1.0)?, arm("r", -1.0)?];
        // --- the clothed body
        let nodes = m.bone_nodes();
        let v = &m.rest.vertices;
        // (0 the trunk, 1 legs, 2 the head, 3 hair, 4 the rest, 5 the neck)
        let mut part = vec![4u8; v.len()];
        for (i, p) in part.iter_mut().enumerate() {
            let (b, w) = m.influence(i);
            let k = (0..4).max_by(|a, c| w[*a].total_cmp(&w[*c])).unwrap();
            let Some(name) = nodes.get(b[k] as usize).map(|n| m.names[n.0].as_str()) else { continue };
            *p = match name {
                "pelvis" | "spine_01" | "spine_02" | "spine_03" | "clavicle_l" | "clavicle_r" => 0,
                _ if name.starts_with("upperarm") && v[i].pos[0].abs() < arms[0].shoulder.x.abs() => 0,
                _ if name.starts_with("thigh") => 1,
                "head" => 2,
                "neck_01" => 5,
                _ => 4,
            };
        }
        for p in m.prims.iter().filter(|p| p.material.contains("hair") || p.material.contains("strand")) {
            for x in part.iter_mut().skip(p.start as usize).take(p.count as usize) {
                *x = if *x == 2 { 2 } else { 3 };
            }
        }
        let height = v.iter().zip(&part).filter(|x| *x.1 == 2).map(|x| x.0.pos[1]).fold(0.0, f32::max);
        if height < 0.5 {
            return None;
        }
        let k = (world(head).t.y / 1.56).clamp(0.4, 1.3);
        let sh = arms[0].shoulder.y;
        let most = |of: &dyn Fn(&[f32; 3], u8) -> Option<f32>, or: f32| v.iter().zip(&part).filter_map(|(v, p)| of(&v.pos, *p)).fold(f32::MIN, f32::max).max(or);
        let front = most(&|p, t| (t == 0 && p[1] > sh - 0.26 * k && p[1] < sh - 0.02 * k && p[0].abs() < 0.16 * k).then_some(p[2]), 0.05);
        let back = -most(&|p, t| (t == 0 && p[1] > sh - 0.36 * k && p[1] < sh + 0.02 * k && p[0].abs() < 0.13 * k).then_some(-p[2]), 0.05);
        let hip = most(&|p, t| (t < 2 && p[1] > 0.62 * k && p[1] < 1.02 * k).then_some(p[0].abs()), 0.10);
        let at = |i: u32| Vec3::from(v[i as usize].pos);
        // (with what goes from a shoulder up to the neck: a jacket some metres off has one large facet there, and without it a
        // strap lay in the hole)
        let trunk = m.rest.indices.chunks_exact(3).filter(|t| t.iter().all(|i| matches!(part[*i as usize], 0 | 5)) && t.iter().any(|i| part[*i as usize] == 0)).map(|t| [at(t[0]), at(t[1]), at(t[2])]).collect();
        Some(Rig { spine: path(chest), chest_rest: world(chest), neck, head, arms, k, top: height, front, hip, back, bagged: m.prims.iter().any(|p| p.material.contains("bag")), trunk })
    }

    /// The outline of the clothed trunk in the plane `axis` (0: x, 1: y) = `c`, seen from `mid`: how far out it goes at
    /// each of `angles` (from +z towards +y, or towards +x).
    pub fn outline(&self, axis: usize, c: f32, mid: Vec3, angles: &[f32]) -> Vec<f32> {
        let up = if axis == 0 { 1 } else { 0 };
        let flat = |p: Vec3| glam::Vec2::new(p.z - mid.z, p[up] - mid[up]);
        let mut out = vec![0.0f32; angles.len()];
        for t in &self.trunk {
            let mut cut = vec![];
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let (da, db) = (a[axis] - c, b[axis] - c);
                if (da < 0.0) != (db < 0.0) {
                    cut.push(flat(a.lerp(b, da / (da - db))));
                }
            }
            let [p, q] = cut[..] else { continue };
            for (a, r) in angles.iter().zip(out.iter_mut()) {
                let d = glam::Vec2::from_angle(*a);
                let (sp, sq) = (d.perp_dot(p), d.perp_dot(q));
                if (sp < 0.0) != (sq < 0.0) {
                    *r = r.max(d.dot(p.lerp(q, sp / (sp - sq))));
                }
            }
        }
        out
    }

    /// The triangles of the clothed trunk that reach into a box.
    pub fn near(&self, lo: Vec3, hi: Vec3) -> Vec<[Vec3; 3]> {
        self.trunk.iter().filter(|t| t[0].min(t[1]).min(t[2]).cmple(hi).all() && t[0].max(t[1]).max(t[2]).cmpge(lo).all()).copied().collect()
    }

    /// How far the outermost of `cloth` lies out from `p` along `n`, within `most` either way (0: none is farther out).
    pub fn over(cloth: &[[Vec3; 3]], p: Vec3, n: Vec3, most: f32) -> f32 {
        let hit = |[a, b, c]: &[Vec3; 3]| {
            let (e, f) = (*b - *a, *c - *a);
            let h = n.cross(f);
            let det = e.dot(h);
            if det.abs() < 1e-12 {
                return None;
            }
            let u = (p - *a).dot(h) / det;
            let q = (p - *a).cross(e);
            let (v, r) = (n.dot(q) / det, f.dot(q) / det);
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && r > 0.0 && r < most).then_some(r)
        };
        cloth.iter().filter_map(hit).fold(0.0, f32::max)
    }

    pub fn shoulder(&self) -> Vec3 {
        self.arms[0].shoulder
    }

    pub fn hip(&self) -> f32 {
        self.hip
    }
}

// ------------------------------------------------------------------ the arms

/// The chest in a pose, and how a point given on the body at rest is carried by it (upright, turned with the chest).
struct Trunk {
    chest: Xf,
    body: Quat,
    from: Vec3,
}

impl Trunk {
    fn of(rig: &Rig, pose: &[Trs]) -> Trunk {
        let chest = rig.spine.iter().fold(Xf::IDENTITY, |w, b| w.mul(&Xf::of(&pose[*b])));
        let f = chest.r * (rig.chest_rest.r.inverse() * Vec3::Z);
        Trunk { chest, body: Quat::from_rotation_y(f.x.atan2(f.z)), from: rig.chest_rest.t }
    }
    fn at(&self, p: Vec3) -> Vec3 {
        self.chest.t + self.body * (p - self.from)
    }
}

/// Where a wrist is wanted and how the hand lies there.
struct Goal {
    wrist: Vec3,
    dir: Vec3,
    palm: Vec3,
    /// the way the elbow points
    elbow: Vec3,
    /// how closed the hand is
    curl: f32,
}

/// From the wrist to the middle of a closed hand: along the hand, and out of the palm.
const GRIP: [f32; 2] = [0.082, 0.032];
/// From the hand to the top of the umbrella.
const SHAFT: f32 = 0.80;

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

impl Rig {
    fn grip_at(&self, g: Vec3, dir: Vec3, palm: Vec3, elbow: Vec3, curl: f32) -> Goal {
        let r = frame(dir, palm);
        Goal { wrist: g - (r * Vec3::X * GRIP[0] + r * Vec3::Y * GRIP[1]) * self.k, dir, palm, elbow, curl }
    }

    /// The top of an umbrella held on side `sg`, on the body at rest: over the head, a little to the front.
    fn apex(&self, sg: f32) -> Vec3 {
        Vec3::new(sg * 0.055 * self.k, self.top + 0.25 * self.k, 0.115 * self.k)
    }

    /// Where `t` is held, on the body at rest. `swing`: how far the clip has the hand before the shoulder. `strap`: of those who
    /// hold on to the strap of their bag.
    fn goal(&self, t: Thing, arm: &Arm, swing: f32, strap: bool) -> Option<Goal> {
        let (k, sg, s) = (self.k, arm.sg, arm.shoulder);
        let v = |x: f32, y: f32, z: f32| Vec3::new(sg * x, y, z);
        let reach = arm.long[0] + arm.long[1];
        Some(match t {
            Thing::Umbrella => {
                let a = self.apex(sg);
                let (x, z) = (s.x.abs() * 0.84, self.front + 0.115 * k);
                let flat = glam::Vec2::new(x - a.x.abs(), z - a.z).length();
                let y = a.y - ((SHAFT * k).powi(2) - flat * flat).max(0.0).sqrt();
                self.grip_at(v(x, y, z), v(-0.35, 0.22, 0.91), v(-0.93, 0.0, -0.36), v(0.30, -1.0, -0.15), 1.75)
            }
            Thing::ShoppingBag | Thing::Briefcase | Thing::Basket => {
                let out = (s.x.abs() + 0.02 * k).max(self.hip + 0.05 * k);
                let down = (reach * 0.985).powi(2) - (out - s.x.abs()).powi(2);
                let z = s.z + 0.02 * k + swing * 0.4;
                Goal { wrist: v(out, s.y - (down - (z - s.z).powi(2)).max(0.01).sqrt(), z), dir: v(-0.05, -1.0, 0.06), palm: v(-1.0, 0.0, -0.1), elbow: v(0.25, 0.0, -1.0), curl: 1.7 }
            }
            Thing::Handbag => Goal { wrist: v(s.x.abs() + 0.01 * k, s.y - 0.22 * k, self.front + 0.16 * k), dir: v(-0.25, 0.45, 0.85), palm: v(-0.95, 0.0, -0.25), elbow: v(0.30, -1.0, -0.25), curl: 1.2 },
            Thing::Parcel => Goal { wrist: v(0.155 * k, s.y - 0.36 * k, self.front + 0.13 * k), dir: v(-0.12, 0.05, 1.0), palm: v(-0.55, 0.85, 0.0), elbow: v(0.55, -1.0, -0.2), curl: 0.55 },
            Thing::Cup => self.grip_at(v(0.13 * k, s.y - 0.20 * k, self.front + 0.20 * k), v(-0.62, 0.10, 0.78), v(-0.78, 0.0, -0.62), v(0.45, -1.0, -0.2), CUP_CURL),
            Thing::Phone => {
                let g = v(0.055 * k, s.y - 0.11 * k, self.front + 0.24 * k);
                let eyes = Vec3::new(0.0, self.top - 0.13 * k, 0.08 * k);
                let palm = eyes - g;
                let r = frame(v(-0.62, 0.42, 0.66), palm);
                Goal { wrist: g - (r * Vec3::X * PHONE[0] + r * Vec3::Y * PHONE[1]) * k, dir: r * Vec3::X, palm, elbow: v(0.35, -1.0, -0.1), curl: PHONE_CURL }
            }
            // (its own way: it goes with the head)
            Thing::Call => return None,
            // the hand on the strap, or the arm hangs before the bag (outside it, it would stand off like a wing)
            Thing::ShoulderBag if !strap => {
                let out = self.hip + 0.09 * k;
                let down = (reach * 0.975).powi(2) - (out - s.x.abs()).powi(2);
                let z = s.z + 0.06 * k + swing * 0.4;
                Goal { wrist: v(out, s.y - (down - (z - s.z).powi(2)).max(0.01).sqrt(), z), dir: v(-0.22, -1.0, 0.10), palm: v(-1.0, 0.15, -0.15), elbow: v(0.35, 0.0, -1.0), curl: 0.75 }
            }
            Thing::ShoulderBag => self.grip_at(v(s.x.abs() * STRAP_X, s.y - 0.10 * k, self.front + 0.012 * k), v(-0.42, 0.88, 0.05), v(-0.1, 0.1, -1.0), v(0.75, -1.0, -0.45), 2.1),
            Thing::Backpack => return None,
        })
    }

    /// The other arm of somebody who looks at a phone, on the body at rest: it hangs, the hand half open.
    fn hanging(&self, arm: &Arm) -> Goal {
        let (k, sg, s) = (self.k, arm.sg, arm.shoulder);
        let v = |x: f32, y: f32, z: f32| Vec3::new(sg * x, y, z);
        let out = (s.x.abs() + 0.02 * k).max(self.hip + 0.045 * k);
        let (z, reach) = (s.z + 0.035 * k, arm.long[0] + arm.long[1]);
        let down = (reach * 0.975).powi(2) - (out - s.x.abs()).powi(2) - (z - s.z).powi(2);
        Goal { wrist: v(out, s.y - down.max(0.01).sqrt(), z), dir: v(-0.10, -1.0, 0.10), palm: v(-1.0, 0.0, -0.25), elbow: v(0.25, 0.0, -1.0), curl: 0.7 }
    }
}

/// How far a hand at `p` (from the middle of the chest at the shoulders' height, on its own side) lies before the body, 0..1:
/// folded into the other one, as many ways of standing have it.
fn before_body(p: Vec3, shoulder: f32, front: f32) -> f32 {
    (1.0 - ease((p.x / shoulder - 0.45) / 0.40)) * ease((p.z - front) / 0.05 + 0.6)
}

/// How much further out of the palm the middle of a cup is than that of a handle, and how far the fingers come round it.
const CUP: f32 = 0.020;
const CUP_CURL: f32 = 1.48;
/// From the wrist to the middle of a phone in the hand.
const PHONE: [f32; 2] = [0.092, 0.024];
const PHONE_CURL: f32 = 0.62;
/// (at the ear the fingers lie along its back: bent further they came round its edge into the cheek)
const CALL_CURL: f32 = 0.27;
/// How far out on the shoulder a strap lies.
pub const STRAP_X: f32 = 0.70;

/// Bend one arm to a goal in the model's frame, by weight `w`.
fn reach(arm: &Arm, chest: &Xf, pose: &mut [Trs], g: &Goal, w: f32) {
    let clav = chest.mul(&Xf::of(&pose[arm.clavicle]));
    let up0 = clav.mul(&Xf::of(&pose[arm.upper]));
    let lo0 = up0.mul(&Xf::of(&pose[arm.lower]));
    let ha0 = lo0.mul(&Xf::of(&pose[arm.hand]));
    let [a, b] = arm.long;
    let to = g.wrist - up0.t;
    let d = to.length().clamp((a - b).abs() + 0.02, (a + b) * 0.995);
    let along = to.normalize_or(Vec3::NEG_Y);
    let out = (g.elbow - along * g.elbow.dot(along)).normalize_or(along.any_orthonormal_vector());
    let x = (a * a + d * d - b * b) / (2.0 * d);
    let bend = along * x + out * (a * a - x * x).max(0.0).sqrt();
    let (upper, lower) = (bend.normalize(), (along * d - bend).normalize());
    // (the upper arm goes there the short way, without twisting the shoulder; the forearm turns half of what the hand does)
    let up = (crate::ik::arc(lo0.t - up0.t, upper) * up0.r).normalize();
    let carried = up * up0.r.inverse();
    let plain = crate::ik::arc(carried * (ha0.t - lo0.t), lower) * carried * lo0.r;
    let turned = frame(lower, g.palm) * arm.own[0];
    let lo = plain.slerp(turned, 0.55).normalize();
    let ha = (frame(g.dir, g.palm) * arm.own[1]).normalize();
    let mut set = |n: usize, r: Quat| pose[n].r = pose[n].r.slerp(r, w).normalize();
    set(arm.upper, (clav.r.inverse() * up).normalize());
    set(arm.lower, (up.inverse() * lo).normalize());
    set(arm.hand, (lo.inverse() * ha).normalize());
    // the fingers, each more bent than the one before it
    const BENT: [[f32; 3]; 5] = [[4.0, 14.0, 22.0], [24.0, 34.0, 20.0], [28.0, 38.0, 22.0], [31.0, 40.0, 23.0], [33.0, 40.0, 23.0]];
    let r = arm.own[1].inverse();
    let across = r * Vec3::Z;
    let mut before = Quat::IDENTITY;
    for (&(n, finger, joint), rest) in arm.fingers.iter().zip(&arm.finger_rest) {
        if joint == 0 {
            before = Quat::IDENTITY;
        }
        let a: f32 = BENT[finger][..=joint].iter().sum::<f32>().to_radians() * g.curl;
        // (the thumb comes round before the palm)
        let thumb = if finger == 0 { Quat::from_axis_angle(r * Vec3::X, -arm.sg * 0.55 * g.curl.min(1.3)) } else { Quat::IDENTITY };
        // (and lies over the fingers of a fist: left where it is, a hand on a strap gave a thumb up)
        let thumb = if finger == 0 && g.curl > 1.9 {
            let side = (r.inverse() * arm.thumb).z.signum();
            crate::ik::arc(arm.thumb, (r * Vec3::new(0.72, 0.62, 0.30 * side)).normalize())
        } else if finger == 0 && (g.curl == PHONE_CURL || g.curl == CALL_CURL) {
            // (up along the edge of the phone, its tip over the glass)
            let side = (r.inverse() * arm.thumb).z.signum();
            crate::ik::arc(arm.thumb, (r * Vec3::new(0.80, 0.52, 0.28 * side)).normalize())
        } else if finger > 0 {
            // (at rest the fingers are spread; round a thing they close up side by side)
            let to = r.inverse() * arm.along[finger];
            crate::ik::arc(arm.along[finger], (r * Vec3::new(to.x, to.y, to.z * 0.25)).normalize_or(arm.along[finger]))
        } else {
            thumb
        };
        let q = (Quat::from_axis_angle(across, a) * thumb * *rest).normalize();
        set(n, (before.inverse() * q).normalize());
        before = q;
    }
}

/// A phone at the ear, wherever the head is: its upper end over the ear, the lower one before the corner of the jaw, where the
/// cheek is nearer. Upright beside the temple there was air between the two.
fn to_the_ear(rig: &Rig, arm: &Arm, trunk: &Trunk, pose: &mut [Trs], w: f32) {
    let head = trunk.chest.mul(&Xf::of(&pose[rig.neck])).mul(&Xf::of(&pose[rig.head]));
    let hr = head.r;
    let g = Goal {
        wrist: head.t + hr * (Vec3::new(arm.sg * 0.101, -0.093, 0.086) * rig.k),
        dir: hr * Vec3::new(arm.sg * 0.10, 0.82, -0.55),
        palm: hr * Vec3::new(-arm.sg, 0.1, 0.0),
        elbow: trunk.body * Vec3::new(arm.sg * 0.35, -1.2, 0.7),
        curl: CALL_CURL,
    };
    reach(arm, &trunk.chest, pose, &g, w);
}

/// The head has turned to look at something since `arms`: a phone at the ear goes with it. (Left where it was, it stood
/// beside the face with its glass to whoever was looked at.)
pub fn with_the_head(rig: &Rig, h: &Held, pose: &mut [Trs]) {
    let w = h.w(Thing::Call);
    if w > 0.0 {
        let trunk = Trunk::of(rig, pose);
        to_the_ear(rig, &rig.arms[h.hand[Thing::Call as usize] as usize], &trunk, pose, w);
    }
}

/// Put the arms of a sampled pose where the things are held, and bend the head over a phone.
pub fn arms(rig: &Rig, h: &Held, pose: &mut [Trs]) {
    let trunk = Trunk::of(rig, pose);
    let phone = h.w(Thing::Phone);
    if phone > 0.0 {
        let look = |a: f32| Quat::from_axis_angle(trunk.body * Vec3::X, a * phone);
        let neck = trunk.chest.r * pose[rig.neck].r;
        let head = neck * pose[rig.head].r;
        let (n, d) = (look(0.17) * neck, look(0.42) * head);
        pose[rig.neck].r = (trunk.chest.r.inverse() * n).normalize();
        pose[rig.head].r = (n.inverse() * d).normalize();
    }
    let mut busy = [false; 2];
    // (the arm over a shoulder bag first: what the hand holds goes before that, or a second bag would hang beside the hand)
    let rest = Thing::ALL.into_iter().filter(|t| *t != Thing::ShoulderBag);
    for t in std::iter::once(Thing::ShoulderBag).chain(rest) {
        let w = h.w(t);
        if w <= 0.0 || t == Thing::Backpack {
            continue;
        }
        for (side, arm) in rig.arms.iter().enumerate() {
            if t != Thing::Parcel && h.hand[t as usize] as usize != side || busy[side] {
                continue;
            }
            busy[side] = t != Thing::ShoulderBag;
            if t == Thing::Call {
                to_the_ear(rig, arm, &trunk, pose, w);
                continue;
            }
            let swing = {
                let up = trunk.chest.mul(&Xf::of(&pose[arm.clavicle])).mul(&Xf::of(&pose[arm.upper]));
                let hand = up.mul(&Xf::of(&pose[arm.lower])).mul(&Xf::of(&pose[arm.hand]));
                (trunk.body.inverse() * (hand.t - up.t)).z.clamp(-0.4, 0.4)
            };
            let Some(mut g) = rig.goal(t, arm, swing, chance(h.seed, 41) < 0.55) else { continue };
            g.wrist = trunk.at(g.wrist);
            (g.dir, g.palm, g.elbow) = (trunk.body * g.dir, trunk.body * g.palm, trunk.body * g.elbow);
            reach(arm, &trunk.chest, pose, &g, w);
        }
    }
    // a hand that lay in the one with the phone would be left hanging in the air before the body, its fingers stretched
    if phone > 0.0 {
        for (side, arm) in rig.arms.iter().enumerate().filter(|(side, _)| !busy[*side]) {
            if h.w(Thing::ShoulderBag) > 0.0 && h.hand[Thing::ShoulderBag as usize] as usize == side {
                continue;
            }
            let up = trunk.chest.mul(&Xf::of(&pose[arm.clavicle])).mul(&Xf::of(&pose[arm.upper]));
            let hand = up.mul(&Xf::of(&pose[arm.lower])).mul(&Xf::of(&pose[arm.hand]));
            let p = trunk.body.inverse() * (hand.t - trunk.chest.t) + trunk.from;
            let w = phone * before_body(Vec3::new(p.x * arm.sg, p.y, p.z), arm.shoulder.x.abs(), rig.front);
            if w > 0.0 {
                let mut g = rig.hanging(arm);
                g.wrist = trunk.at(g.wrist);
                (g.dir, g.palm, g.elbow) = (trunk.body * g.dir, trunk.body * g.palm, trunk.body * g.elbow);
                reach(arm, &trunk.chest, pose, &g, w);
            }
        }
    }
}

/// Where the things are in a finished pose: model space, at the size of the body.
pub fn places(rig: &Rig, h: &Held, pose: &[Trs]) -> Vec<(Thing, Mat4)> {
    let trunk = Trunk::of(rig, pose);
    let k = rig.k;
    let mut out = vec![];
    let hand = |arm: &Arm| {
        let lower = trunk.chest.mul(&Xf::of(&pose[arm.clavicle])).mul(&Xf::of(&pose[arm.upper])).mul(&Xf::of(&pose[arm.lower]));
        let hand = lower.mul(&Xf::of(&pose[arm.hand]));
        let r = (hand.r * arm.own[1].inverse()).normalize();
        (lower.t, hand.t, r * Vec3::X, r * Vec3::Y)
    };
    let put = |at: Vec3, r: Quat, s: Vec3| Mat4::from_scale_rotation_translation(s * k, r, at);
    for t in Thing::ALL {
        let w = h.w[t as usize];
        let shown = if t == Thing::Umbrella { 0.2 } else { 0.5 };
        if w < shown {
            continue;
        }
        if t.worn() {
            let r = (trunk.chest.r * rig.chest_rest.r.inverse()).normalize();
            // (made on this body, in its own metres)
            out.push((t, Mat4::from_rotation_translation(r, trunk.chest.t - r * rig.chest_rest.t)));
            continue;
        }
        let arm = &rig.arms[h.hand[t as usize].min(1) as usize];
        let (elbow, wrist, dir, palm) = hand(arm);
        let grip = wrist + (dir * GRIP[0] + palm * GRIP[1]) * k;
        // a thing in the palm: +z its face, +y its top
        let facing = |up: Vec3, z: Vec3| {
            let y = (up - z * up.dot(z)).normalize_or(z.any_orthonormal_vector());
            Quat::from_mat3(&Mat3::from_cols(y.cross(z), y, z)).normalize()
        };
        out.push((t, match t {
            Thing::Umbrella => {
                let open = ease((w - 0.45) / 0.55).max(0.09);
                let up = trunk.at(rig.apex(arm.sg)) - grip;
                put(grip, (crate::ik::arc(Vec3::Y, up) * trunk.body).normalize(), Vec3::new(open, 1.0, open))
            }
            Thing::ShoppingBag | Thing::Briefcase | Thing::Basket => {
                let lean = (trunk.body.inverse() * (wrist - trunk.at(arm.shoulder))).z * 0.7;
                put(grip, (trunk.body * Quat::from_rotation_x(-lean.clamp(-0.35, 0.35))).normalize(), Vec3::ONE)
            }
            Thing::Handbag => put(elbow.lerp(wrist, 0.42) + Vec3::Y * 0.032 * k, trunk.body, Vec3::ONE),
            Thing::Parcel => {
                let other = hand(&rig.arms[1]);
                let first = hand(&rig.arms[0]);
                let mid = (first.1 + other.1) * 0.5 + trunk.body * Vec3::new(0.0, 0.03, 0.085) * k;
                put(mid, trunk.body, Vec3::ONE)
            }
            Thing::Cup => put(grip + palm * CUP * k, trunk.body, Vec3::ONE),
            Thing::Phone => put(wrist + (dir * PHONE[0] + palm * PHONE[1]) * k, facing(trunk.body * Vec3::new(0.0, 0.6, 0.8), palm), Vec3::ONE),
            _ => put(wrist + (dir * 0.10 + palm * 0.026) * k, facing(dir * 0.9 - trunk.body * Vec3::Z * 0.45, palm), Vec3::ONE),
        }));
    }
    out
}

// ------------------------------------------------------------------ who holds what

/// What somebody has now: every thing comes and goes by degrees.
#[derive(Clone, Debug, Default)]
pub struct Held {
    set: u16,
    w: [f32; KINDS],
    hand: [u8; KINDS],
    seed: u32,
    tint: Option<(Thing, [f32; 3])>,
    /// from the last pose
    at: Vec<(Thing, Mat4)>,
    model: String,
    /// where the entity was in the scene's list, checked before use
    slot: usize,
    seen: u64,
}

impl Held {
    fn w(&self, t: Thing) -> f32 {
        ease(self.w[t as usize])
    }

    /// Somebody who has had these things all along.
    pub fn with(set: u16, seed: u32) -> Held {
        let mut h = Held { seed, ..Default::default() };
        h.go(set, 1e9);
        h
    }

    /// `dt` seconds on, with `set` wanted. True while anything moves.
    fn go(&mut self, set: u16, dt: f32) -> bool {
        self.set = set;
        let good = (chance(self.seed, 40) > 0.1) as u8;
        let mut moves = false;
        let holds = |w: &[f32; KINDS], hand: &[u8; KINDS], side: u8, but: Thing| Thing::ALL.iter().any(|o| *o != but && !o.worn() && w[*o as usize] > 0.0 && (*o == Thing::Parcel || hand[*o as usize] == side));
        for t in Thing::ALL {
            let i = t as usize;
            let was = self.w[i];
            let mut want = set & t.bit() != 0;
            if want && was <= 0.0 {
                // a free hand for it, or it stays where it is
                // (a bag at arm's length not on the side where one hangs from the shoulder)
                let hangs = matches!(t, Thing::ShoppingBag | Thing::Briefcase | Thing::Basket) && set & Thing::ShoulderBag.bit() != 0;
                let first = if hangs { 1 } else if t.off_hand() { 1 - good } else { good };
                if t == Thing::ShoulderBag {
                    // (the mesh is made for the left)
                    self.hand[i] = 0;
                } else if t == Thing::Parcel {
                    want = !holds(&self.w, &self.hand, 0, t) && !holds(&self.w, &self.hand, 1, t);
                } else if !t.worn() {
                    match [first, 1 - first].into_iter().find(|s| !holds(&self.w, &self.hand, *s, t)) {
                        Some(s) => self.hand[i] = s,
                        None => want = false,
                    }
                }
            }
            let step = dt / t.takes();
            self.w[i] = if want { (was + step).min(1.0) } else { (was - step).max(0.0) };
            moves |= self.w[i] != was;
        }
        moves
    }

    fn nothing(&self) -> bool {
        self.set == 0 && self.w.iter().all(|w| *w <= 0.0)
    }
}

#[derive(Default)]
pub struct World {
    held: FxHashMap<u32, Held>,
    /// by model, with the model it was measured on
    rigs: FxHashMap<String, (usize, Option<Arc<Rig>>)>,
    tick: u64,
}

impl World {
    pub fn has(&self, id: u32) -> bool {
        self.held.contains_key(&id)
    }

    /// The eyes are on a phone.
    pub fn reads(&self, id: u32) -> Option<Vec3> {
        let h = self.held.get(&id).filter(|h| h.w[Thing::Phone as usize] > 0.6)?;
        h.at.iter().find(|x| x.0 == Thing::Phone).map(|x| x.1.w_axis.truncate())
    }

    /// On the phone to somebody.
    pub fn calls(&self, id: u32) -> bool {
        self.held.get(&id).is_some_and(|h| h.w[Thing::Call as usize] > 0.6)
    }

    /// How high a strap lies on the left and the right shoulder (m; 0: none).
    pub fn straps(&self, id: u32) -> [f32; 2] {
        let Some(h) = self.held.get(&id) else { return [0.0; 2] };
        // (a padded one on both, or a flat one on the left: the meshes of models.rs)
        let (pack, bag) = (0.018 * h.w(Thing::Backpack), 0.008 * h.w(Thing::ShoulderBag));
        [f32::max(pack, bag), pack]
    }

    fn of(&self, id: u32, mesh: &str) -> Option<(&Arc<Rig>, &Held)> {
        Some((self.rigs.get(mesh)?.1.as_ref()?, self.held.get(&id)?))
    }

    /// After a clip is sampled.
    pub fn arms(&self, id: u32, mesh: &str, pose: &mut [Trs]) {
        if let Some((rig, h)) = self.of(id, mesh) {
            arms(rig, h, pose);
        }
    }

    /// After a look has turned the head.
    pub fn with_the_head(&self, id: u32, mesh: &str, pose: &mut [Trs]) {
        if let Some((rig, h)) = self.of(id, mesh) {
            with_the_head(rig, h, pose);
        }
    }

    /// When the pose is final.
    pub fn places(&self, id: u32, mesh: &str, pose: &[Trs]) -> Option<Vec<(Thing, Mat4)>> {
        self.of(id, mesh).map(|(rig, h)| places(rig, h, pose))
    }

    pub fn keep(&mut self, id: u32, mesh: &str, at: Option<Vec<(Thing, Mat4)>>) {
        if let (Some(at), Some(h)) = (at, self.held.get_mut(&id)) {
            h.at = at;
            if h.model != mesh {
                h.model = mesh.to_string();
            }
        }
    }

    /// Where they are in the list now: a few places off when somebody left since the poses, anywhere when a part of the
    /// world was loaded or let go.
    fn find(&mut self, list: &[crate::scene::Entity]) {
        let mut lost: FxHashMap<u32, usize> = Default::default();
        for (&id, h) in self.held.iter_mut() {
            if list.get(h.slot).is_some_and(|x| x.id == id) {
                continue;
            }
            let from = h.slot.saturating_sub(64).min(list.len());
            match list[from..(h.slot + 8).min(list.len()).max(from)].iter().position(|x| x.id == id) {
                Some(i) => h.slot = from + i,
                None => _ = lost.insert(id, usize::MAX),
            }
        }
        if lost.is_empty() {
            return;
        }
        for (i, x) in list.iter().enumerate() {
            if let Some(at) = lost.get_mut(&x.id) {
                *at = i;
            }
        }
        for (id, at) in lost {
            self.held.get_mut(&id).unwrap().slot = at;
        }
    }

    /// Once a frame, before the poses.
    pub fn begin(&mut self) {
        let t = self.tick;
        self.held.retain(|_, h| h.seen == t);
        self.tick += 1;
    }

    /// Entity `id` (`slot` in the scene's list) is about to be posed. True while something is taken out or put away.
    pub fn meet(&mut self, id: u32, slot: usize, wants: Wanted, mesh: &str, model: &Model, dt: f32) -> bool {
        let (set, seed, tint) = wants;
        let tick = self.tick;
        let key = model as *const Model as usize;
        if self.rigs.get(mesh).is_none_or(|r| r.0 != key) {
            self.rigs.insert(mesh.to_string(), (key, Rig::new(model).map(Arc::new)));
        }
        let bagged = self.rigs[mesh].1.as_ref().is_some_and(|r| r.bagged);
        let set = if bagged { set & !OWN_BAGS } else { set };
        // (whoever comes into view has their things out already)
        let h = self.held.entry(id).or_insert_with(|| Held { tint, ..Held::with(set, seed) });
        (h.seen, h.slot) = (tick, slot);
        if set != 0 {
            (h.seed, h.tint) = (seed, tint);
        }
        let moves = h.go(set, dt);
        if h.nothing() {
            self.held.remove(&id);
        }
        moves
    }
}

/// A set of things, whose they are (for their colours), and the colour asked for one of them.
pub type Wanted = (u16, u32, Option<(Thing, [f32; 3])>);

/// What an entity's data says it carries, or None.
pub fn wanted(x: &crate::scene::Entity) -> Option<Wanted> {
    let d = x.data.as_object()?;
    let (set, tint) = parse(d.get("carry")?);
    (set != 0).then(|| (set, d.get("resident").and_then(|r| r.as_u64()).map_or(x.id, |r| r as u32), tint))
}

/// Which kind of a thing its owner has.
fn kind_of(t: Thing, seed: u32) -> usize {
    let n = models::kinds(t);
    (chance(seed, 20 + t as u32) * n as f32) as usize % n
}

/// The mesh of a thing: some come in kinds, and what is worn is made on the body that wears it.
fn mesh_name(t: Thing, kind: usize, model: &str) -> String {
    if t.worn() { format!("carry:{}:{model}", t.name()) } else { format!("carry:{}:{kind}", t.name()) }
}

/// An umbrella further off than this has no ribs, m. All of them are one mesh.
const PLAIN: f32 = 45.0;
const PLAIN_UMBRELLA: &str = "carry:umbrella:far";

/// Draw them where the bodies are in this frame. `list`: the scene's entities.
pub fn draw(e: &mut Engine, list: &[crate::scene::Entity], b2r: DMat3, center: DVec3, ents: &mut Vec<EntityDraw>) {
    if e.carry.held.is_empty() {
        return;
    }
    let t0 = crate::perf::Stopwatch::new();
    let mut world = std::mem::take(&mut e.carry);
    world.find(list);
    // (by thing, kind and the body of what is worn: names are put together once a frame, not once for everybody)
    let held = std::mem::take(&mut world.held);
    let mut ranges: FxHashMap<(u8, usize, &str), Option<MeshRange>> = Default::default();
    let fb = e.frame_body;
    let mut spent = 0.0;
    for (&id, h) in &held {
        if h.at.is_empty() {
            continue;
        }
        let Some(x) = list.get(h.slot).filter(|x| x.id == id) else { continue };
        if x.unseen || e.anims.ragdolls.active(id) || e.body_or_home(&x.body) != fb {
            continue;
        }
        let wp = e.entity_body_pos(x, fb);
        let rel = (b2r * wp + center).as_vec3();
        let far = rel.length();
        if !h.at.iter().any(|(t, _)| far <= t.reach()) {
            continue;
        }
        let (ex, eu, ez) = e.sites[fb].axes_at(wp);
        let turn = (b2r * DMat3::from_cols(ex, eu, ez)).as_mat3();
        let model = Mat4::from_translation(rel) * Mat4::from_mat3(turn) * Mat4::from_scale_rotation_translation(Vec3::from(x.scale), x.rotation_quat(), Vec3::ZERO);
        for (t, at) in &h.at {
            if far > t.reach() {
                continue;
            }
            let plain = *t == Thing::Umbrella && far > PLAIN;
            let kind = if plain { usize::MAX } else if t.worn() { 0 } else { kind_of(*t, h.seed) };
            let range = *ranges.entry((*t as u8, kind, if t.worn() { &h.model } else { "" })).or_insert_with(|| {
                let name = &if plain { PLAIN_UMBRELLA.to_string() } else { mesh_name(*t, kind, &h.model) };
                if let Some(r) = e.renderer.ent_meshes.get(name) {
                    return Some(*r);
                }
                // (what is made to measure takes a while: the rest of it in the next frames)
                if t.worn() && spent > 3.0 {
                    return None;
                }
                let t1 = crate::perf::Stopwatch::new();
                let rig = world.rigs.get(&h.model).and_then(|r| r.1.as_deref());
                let mesh = if plain { models::umbrella(0, false) } else { models::make(*t, kind, rig) };
                let range = e.renderer.add_entity_mesh(name, &mesh);
                spent += t1.ms();
                Some(range)
            });
            let Some(mesh) = range else { continue };
            let c = h.tint.filter(|c| c.0 == *t).map_or_else(|| tint(*t, h.seed), |c| c.1);
            let d = EntityDraw { mesh, gpu: EntGpu { model: (model * *at).to_cols_array_2d(), color: [c[0], c[1], c[2], 1.0], params: [0.0; 4], shade: [0.0, 0.0, 0.0, -t.stuff()] } };
            e.movers.track(crate::movers::Key::Carried(id, *t as u8), &d, b2r, center);
            ents.push(d);
        }
    }
    drop(ranges);
    world.held = held;
    // what was made on bodies that are gone
    e.carry = world;
    if e.carry.tick.is_multiple_of(600) {
        let models = &e.anims.models;
        e.carry.rigs.retain(|m, _| models.contains_key(m));
        let rigs = &e.carry.rigs;
        let gone: std::collections::HashSet<String> = e.renderer.ent_meshes.keys().filter(|n| worn_on(n).is_some_and(|m| !rigs.contains_key(m))).cloned().collect();
        if !gone.is_empty() {
            e.renderer.remove_entity_meshes(&gone);
        }
    }
    e.perf.cpu("carried things", t0.ms());
}

/// The model a worn thing's mesh was made on.
fn worn_on(mesh: &str) -> Option<&str> {
    let (kind, model) = mesh.strip_prefix("carry:")?.split_once(':')?;
    Thing::ALL.iter().any(|t| t.worn() && t.name() == kind).then_some(model)
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
