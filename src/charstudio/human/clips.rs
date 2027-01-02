//! How generated people move: a library of recorded clips (Quaternius' Universal Animation Library, CC0, packed by
//! tools/human/pack_clips.py into assets/human/clips.bin) fitted to each body.
//!
//! The library stores how every bone turns from its rest pose, so a clip fits a skeleton of any proportions. What
//! makes it look right on a particular person is done here, once per person and clip (`bake`):
//!
//! - the rest directions of the two skeletons are lined up (the library stands in a T, our people in an A);
//! - the pelvis moves in proportion to the legs, the soles are put back on the ground with two-bone IK, and a foot in
//!   contact travels backwards at exactly the clip's ground speed, so it does not slide;
//! - the recordings are of a fighter, crouched, head down and arms out: standing people and walks are made here instead
//!   (`own_stand`, `own_walk`: weight on one leg, arms that hang, the joint angles of an ordinary walk), and take only
//!   the arms of clips that need theirs; other standing clips get their back and neck straightened (`upright`);
//! - arms are kept out of the body's own width (belly, hips, a coat);
//! - age, sex, weight, posture and the seed change the stride, cadence, arm swing, sway and stoop a little
//!   (`Style`); a child's shorter legs step quicker by themselves;
//! - walks and runs at other speeds, backwards and sideways, turns in place and a few idles are derived from the
//!   recorded ones (`SPECS`).
//!
//! The generated `.glb` files carry no clips. `anim::load` calls `attach`, which lists every clip on the model;
//! each is baked the first time it plays and then kept (`Lazy`), so a person costs memory only for the clips used.

use crate::anim::{Model, Trs};
use crate::ik;
use glam::{Quat, Vec3};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, OnceLock};

/// The clips an exported file carries: enough to use the person in another program.
pub const CORE: &[&str] = &[
    "idle", "idle_talk", "idle_phone", "walk", "walk_fast", "jog", "run", "sprint", "walk_back", "walk_left", "walk_right", "crouch_idle", "crouch_walk", "jump", "fall", "land", "swim", "swim_idle", "sit_enter", "sit_idle",
    "sit_exit", "interact", "pickup", "hit_chest", "death", "get_up",
];

// ------------------------------------------------------------------ the packed library

#[derive(Deserialize)]
struct LibBone {
    name: String,
    parent: i32,
    rest: [f32; 3],
}

#[derive(Deserialize)]
struct LibClip {
    name: String,
    frames: usize,
    #[serde(rename = "loop")]
    looping: bool,
    /// the root's travel over the clip, in leg lengths
    travel: [f32; 3],
    /// left and right foot: [first, last] frames on the ground
    contacts: [Vec<[usize; 2]>; 2],
    at: usize,
}

#[derive(Deserialize)]
struct Head {
    fps: f32,
    leg: f32,
    bones: Vec<LibBone>,
    tips: HashMap<String, [f32; 3]>,
    clips: Vec<LibClip>,
}

struct Library {
    head: Head,
    data: &'static [u8],
    /// bone indices used all the time
    ix: Ix,
}

/// Library bone indices by what they are; [left, right].
struct Ix {
    pelvis: usize,
    spine: [usize; 3],
    neck: usize,
    head: usize,
    clavicle: [usize; 2],
    upper: [usize; 2],
    lower: [usize; 2],
    hand: [usize; 2],
    middle: [usize; 2],
    index: [usize; 2],
    pinky: [usize; 2],
    thigh: [usize; 2],
    calf: [usize; 2],
    foot: [usize; 2],
    ball: [usize; 2],
    /// each arm from the upper arm, from the forearm and from the hand out
    arm: [[Vec<usize>; 3]; 2],
    /// each hand's fingers: (bone, which finger from the thumb, which joint from the knuckle)
    fingers: [Vec<(usize, usize, usize)>; 2],
}

static BIN: &[u8] = include_bytes!("../../../assets/human/clips.bin");

fn lib() -> &'static Library {
    static L: OnceLock<Library> = OnceLock::new();
    L.get_or_init(|| {
        assert_eq!(&BIN[..4], b"AHC1", "assets/human/clips.bin is not a clip library");
        let n = u32::from_le_bytes([BIN[4], BIN[5], BIN[6], BIN[7]]) as usize;
        let head: Head = serde_json::from_slice(&BIN[8..8 + n]).expect("assets/human/clips.bin header");
        let f = |s: &str| head.bones.iter().position(|b| b.name == s).unwrap_or_else(|| panic!("clip library has no bone {s}"));
        let lr = |s: &str| [f(&format!("{s}_l")), f(&format!("{s}_r"))];
        let below = |b: usize| {
            let mut out = vec![b];
            // (parents come before children)
            for (i, x) in head.bones.iter().enumerate() {
                if x.parent >= 0 && out.contains(&(x.parent as usize)) {
                    out.push(i);
                }
            }
            out
        };
        let arm = |s: &str| [below(f(&format!("upperarm_{s}"))), below(f(&format!("lowerarm_{s}"))), below(f(&format!("hand_{s}")))];
        let fingers = |s: &str| {
            let kinds = ["thumb", "index", "middle", "ring", "pinky"];
            let which = |n: &str| kinds.iter().position(|k| n.strip_suffix(s).is_some_and(|n| n.starts_with(k)));
            head.bones.iter().enumerate().filter_map(|(b, x)| Some((b, which(&x.name)?, (x.name.as_bytes()[x.name.len() - 3] - b'1') as usize))).collect()
        };
        let ix = Ix {
            arm: [arm("l"), arm("r")],
            fingers: [fingers("_l"), fingers("_r")],
            pelvis: f("pelvis"),
            spine: [f("spine_01"), f("spine_02"), f("spine_03")],
            neck: f("neck_01"),
            head: f("head"),
            clavicle: lr("clavicle"),
            upper: lr("upperarm"),
            lower: lr("lowerarm"),
            hand: lr("hand"),
            middle: lr("middle_01"),
            index: lr("index_01"),
            pinky: lr("pinky_01"),
            thigh: lr("thigh"),
            calf: lr("calf"),
            foot: lr("foot"),
            ball: lr("ball"),
        };
        Library { head, data: &BIN[8 + n..], ix }
    })
}

/// Six bytes: the three smallest components at 15 bits, and which one was left out (it is positive).
fn unpack(b: &[u8]) -> Quat {
    let x = u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], 0, 0]);
    let k = |s: u32| ((x >> s & 32767) as f32 / 32767.0 - 0.5) * std::f32::consts::SQRT_2;
    let (a, b, c, i) = (k(0), k(15), k(30), (x >> 45 & 3) as usize);
    let w = (1.0 - a * a - b * b - c * c).max(0.0).sqrt();
    let mut v = [a, b, c, 0.0];
    v.copy_within(i..3, i + 1);
    v[i] = w;
    Quat::from_array(v).normalize()
}

/// A library clip unpacked: local turns (`rot[frame * bones + bone]`) and the pelvis' offset from rest, leg lengths.
struct Raw {
    frames: usize,
    rot: Vec<Quat>,
    pelvis: Vec<Vec3>,
}

fn raw(c: &LibClip) -> Raw {
    let l = lib();
    let (nb, n) = (l.head.bones.len(), c.frames);
    let flags = &l.data[c.at..c.at + nb];
    let mut at = c.at + nb;
    let mut rot = vec![Quat::IDENTITY; nb * n];
    for (b, flag) in flags.iter().enumerate() {
        let keys = if *flag == 0 { 1 } else { n };
        let mut prev = Quat::IDENTITY;
        for f in 0..n {
            if f < keys {
                let q = unpack(&l.data[at + f * 6..]);
                prev = if f > 0 && q.dot(prev) < 0.0 { -q } else { q };
            }
            rot[f * nb + b] = prev;
        }
        at += keys * 6;
    }
    let p = |i: usize| i16::from_le_bytes([l.data[at + i * 2], l.data[at + i * 2 + 1]]) as f32 / 8192.0;
    let pelvis = (0..n).map(|f| Vec3::new(p(f * 3), p(f * 3 + 1), p(f * 3 + 2))).collect();
    Raw { frames: n, rot, pelvis }
}

// ------------------------------------------------------------------ the clips people have

/// How a clip's legs are fitted.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Legs {
    /// walking or running: soles on the ground, feet planted at the clip's speed
    Gait,
    /// standing about: soles on the ground, the library's wide fighting stance eased to a natural one
    Stand,
    /// soles on the ground, wherever the clip puts the feet
    Ground,
    /// in the air, lying, rolling: only kept from sinking into the ground
    Free,
    /// sitting: the seat keeps its height, whoever sits on it
    Seat,
    /// in the water, the surface at the clip's origin
    Water,
}

/// One clip of the set: which recording it is made from and how it is changed.
#[derive(Clone, Copy, Debug)]
struct Spec {
    name: &'static str,
    src: &'static str,
    legs: Legs,
    /// stride length and length of a cycle, against the recording
    stride: f32,
    period: f32,
    /// how high the feet swing, how much the body bobs, how far the arms swing, against the recording
    lift: f32,
    bob: f32,
    arms: f32,
    /// direction of travel (degrees, + to the right) and how far the hips turn into it
    dir: f32,
    hips: f32,
    /// played backwards (walking back)
    reverse: bool,
    /// frames used
    trim: Option<(usize, usize)>,
    /// how much of the standing idle is mixed in
    calm: f32,
    /// the hands keep their place at the head (a phone, a cup)
    at_head: bool,
    hold: Hold,
    extra: Extra,
}

/// Where somebody who stands keeps their hands. The places are found on each body, clothes and all.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hold {
    None,
    /// one hand on the hip, the other arm hanging
    Hip,
    /// one hand in the other, low in front
    Clasp,
    /// the same behind the back
    Back,
    /// one hand in a pocket, the other arm hanging
    Pocket,
    /// both
    Pockets,
    /// a thumb behind the belt, the fingers over it, the other arm hanging
    Belt,
    /// both
    Belts,
    /// one arm across the front, its hand round the other arm, which hangs
    Grip,
}

impl Hold {
    /// The side of the hand on the hip; the outer one of two that hold each other.
    fn side(st: &Style) -> usize {
        (st.quirk[2] < 0.0) as usize
    }
    fn holds(self, st: &Style, side: usize) -> bool {
        match self {
            Hold::None => false,
            Hold::Hip | Hold::Pocket | Hold::Belt | Hold::Grip => side == Hold::side(st),
            Hold::Clasp | Hold::Back | Hold::Pockets | Hold::Belts => true,
        }
    }
    /// Which way the elbow points.
    fn elbow(self, sg: f32) -> Vec3 {
        match self {
            Hold::Hip => Vec3::new(sg * 0.8, -0.35, -0.75),
            Hold::Back => Vec3::new(sg * 0.8, -0.2, -0.6),
            Hold::Pocket | Hold::Pockets => Vec3::new(sg * 0.60, -0.3, -0.70),
            Hold::Belt | Hold::Belts => Vec3::new(sg * 0.85, -0.25, -0.50),
            Hold::Grip => Vec3::new(sg * 0.55, -0.80, -0.10),
            _ => Vec3::new(sg * 0.9, -0.4, -0.35),
        }
        .normalize()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Extra {
    None,
    /// stepping round on the spot by so many degrees (+ to the left)
    Turn(f32),
    /// looking round
    Look,
    /// weight from one leg to the other
    Shift,
}

const fn clip(name: &'static str, legs: Legs) -> Spec {
    Spec { name, src: name, legs, stride: 1.0, period: 1.0, lift: 1.0, bob: 1.0, arms: 1.0, dir: 0.0, hips: 0.0, reverse: false, trim: None, calm: 0.0, at_head: false, hold: Hold::None, extra: Extra::None }
}

const fn gait(name: &'static str, src: &'static str, stride: f32, period: f32, lift: f32, bob: f32, arms: f32) -> Spec {
    Spec { src, stride, period, lift, bob, arms, ..clip(name, Legs::Gait) }
}

/// A sideways or backward version of a gait: `dir` degrees to the right of forward.
const fn toward(name: &'static str, g: Spec, dir: f32, hips: f32, reverse: bool, stride: f32) -> Spec {
    Spec { name, dir, hips, reverse, stride: g.stride * stride, arms: g.arms * 0.7, ..g }
}

const WALK: Spec = gait("walk", "walk", 1.1, 0.83, 1.0, 1.0, 1.0);
const RUN: Spec = gait("run", "run", 0.62, 0.79, 0.68, 0.5, 0.8);
const CROUCH: Spec = gait("crouch_walk", "crouch_walk", 1.0, 0.72, 0.9, 1.0, 1.0);

impl Spec {
    /// What the hands do in it: as the clip says, or as the person likes when it says nothing.
    fn kept(&self, st: &Style) -> Hold {
        if self.hold == Hold::None && self.src == "idle" { st.keeps } else { self.hold }
    }
}

/// Every clip a generated person has. Names are what games, residents and the locomotion graph ask for.
const SPECS: &[Spec] = &[
    clip("idle", Legs::Stand),
    Spec { src: "idle", extra: Extra::Look, ..clip("idle_look", Legs::Stand) },
    Spec { src: "idle", extra: Extra::Shift, ..clip("idle_shift", Legs::Stand) },
    Spec { src: "idle", hold: Hold::Hip, ..clip("idle_hip", Legs::Stand) },
    Spec { src: "idle", hold: Hold::Clasp, ..clip("idle_clasp", Legs::Stand) },
    Spec { src: "idle", hold: Hold::Back, ..clip("idle_back", Legs::Stand) },
    clip("idle_fold_arms", Legs::Stand),
    clip("idle_talk", Legs::Stand),
    Spec { at_head: true, ..clip("idle_phone", Legs::Stand) },
    clip("idle_rail", Legs::Ground),
    clip("idle_rail_call", Legs::Ground),
    clip("idle_no", Legs::Stand),
    clip("yes", Legs::Stand),
    clip("idle_lantern", Legs::Stand),
    clip("idle_torch", Legs::Stand),
    WALK,
    gait("walk_slow", "walk", 0.84, 0.98, 0.85, 0.9, 0.8),
    gait("walk_fast", "walk", 1.24, 0.68, 1.0, 1.0, 1.25),
    gait("walk_formal", "walk_formal", 1.06, 0.85, 1.0, 1.0, 1.0),
    gait("walk_carry", "walk_carry", 1.0, 0.75, 0.9, 1.0, 1.0),
    gait("jog", "run", 0.43, 0.82, 0.48, 0.42, 0.62),
    RUN,
    gait("sprint", "sprint", 0.7, 0.82, 0.85, 0.7, 0.95),
    toward("walk_fwd_right", WALK, 45.0, 30.0, false, 0.95),
    toward("walk_right", WALK, 90.0, 48.0, false, 0.8),
    toward("walk_back_right", WALK, 135.0, -32.0, true, 0.8),
    toward("walk_back", WALK, 180.0, 0.0, true, 0.8),
    toward("walk_back_left", WALK, -135.0, 32.0, true, 0.8),
    toward("walk_left", WALK, -90.0, -48.0, false, 0.8),
    toward("walk_fwd_left", WALK, -45.0, -30.0, false, 0.95),
    toward("run_fwd_right", RUN, 45.0, 32.0, false, 0.9),
    toward("run_right", RUN, 90.0, 52.0, false, 0.75),
    toward("run_back_right", RUN, 135.0, -34.0, true, 0.68),
    toward("run_back", RUN, 180.0, 0.0, true, 0.65),
    toward("run_back_left", RUN, -135.0, 34.0, true, 0.68),
    toward("run_left", RUN, -90.0, -52.0, false, 0.75),
    toward("run_fwd_left", RUN, -45.0, -32.0, false, 0.9),
    clip("crouch_idle", Legs::Ground),
    CROUCH,
    toward("crouch_right", CROUCH, 90.0, 45.0, false, 0.8),
    toward("crouch_back", CROUCH, 180.0, 0.0, true, 0.85),
    toward("crouch_left", CROUCH, -90.0, -45.0, false, 0.8),
    Spec { src: "idle", extra: Extra::Turn(90.0), ..clip("turn_left", Legs::Stand) },
    Spec { src: "idle", extra: Extra::Turn(-90.0), ..clip("turn_right", Legs::Stand) },
    Spec { trim: Some((3, 30)), period: 0.8, calm: 0.28, ..clip("jump", Legs::Free) },
    Spec { calm: 0.35, ..clip("fall", Legs::Free) },
    Spec { trim: Some((3, 38)), period: 0.85, ..clip("land", Legs::Ground) },
    Spec { src: "land", trim: Some((3, 32)), period: 0.7, calm: 0.55, ..clip("land_soft", Legs::Ground) },
    clip("roll", Legs::Free),
    clip("climb_up", Legs::Free),
    clip("slide_start", Legs::Free),
    clip("slide", Legs::Free),
    clip("slide_exit", Legs::Free),
    clip("swim", Legs::Water),
    clip("swim_idle", Legs::Water),
    clip("sit_enter", Legs::Seat),
    clip("sit_idle", Legs::Seat),
    clip("sit_talk", Legs::Seat),
    clip("sit_exit", Legs::Seat),
    clip("drive", Legs::Seat),
    clip("interact", Legs::Stand),
    clip("pickup", Legs::Stand),
    Spec { at_head: true, ..clip("consume", Legs::Stand) },
    clip("fix_kneel", Legs::Ground),
    gait("push", "push", 1.0, 0.8, 1.0, 1.0, 1.0),
    clip("dance", Legs::Ground),
    clip("throw", Legs::Ground),
    clip("open_chest", Legs::Ground),
    clip("farm_harvest", Legs::Ground),
    clip("farm_plant", Legs::Ground),
    clip("farm_water", Legs::Ground),
    clip("chop_tree", Legs::Ground),
    clip("death", Legs::Free),
    clip("hit_chest", Legs::Stand),
    clip("hit_head", Legs::Stand),
    clip("knockback", Legs::Free),
    clip("get_up", Legs::Free),
    clip("punch_jab", Legs::Ground),
    clip("punch_cross", Legs::Ground),
    clip("punch_hook", Legs::Ground),
    clip("aim", Legs::Ground),
    clip("aim_up", Legs::Ground),
    clip("aim_down", Legs::Ground),
    clip("pistol_idle", Legs::Ground),
    clip("pistol_shoot", Legs::Ground),
    clip("pistol_reload", Legs::Ground),
    clip("sword_idle", Legs::Ground),
    clip("sword_attack", Legs::Ground),
    clip("sword_block", Legs::Ground),
    clip("sword_a", Legs::Ground),
    clip("sword_b", Legs::Ground),
    clip("sword_c", Legs::Ground),
    clip("shield_idle", Legs::Ground),
    clip("shield_block", Legs::Ground),
    clip("zombie_idle", Legs::Ground),
    gait("zombie_walk", "zombie_walk", 1.0, 1.0, 1.0, 1.0, 1.0),
    clip("zombie_attack", Legs::Ground),
];

fn source(s: &Spec) -> &'static LibClip {
    lib().head.clips.iter().find(|c| c.name == s.src).unwrap_or_else(|| panic!("the clip library has no {}", s.src))
}

// ------------------------------------------------------------------ the person

/// Small, steady differences in how somebody moves, from their profile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Style {
    /// 0 up to 60 years, 1 from 88
    pub elder: f32,
    /// 1 up to 6 years, 0 from 14
    pub child: f32,
    /// 0 average weight or less, 1 obese
    pub heavy: f32,
    /// 0 male .. 1 female
    pub female: f32,
    pub stoop: f32,
    /// -1..1 each, from the seed: stride, cadence, arm swing, sway
    pub quirk: [f32; 4],
    /// what this person does with their hands when standing about with nothing to do
    keeps: Hold,
    /// the pockets are those of a jacket or a hoodie, before the belly, not of trousers
    coat: bool,
    /// how far they stand turned away from what they face, and look back over the shoulder at it (radians to the left)
    turn: f32,
    /// a skirt to the ankles: shorter steps, and heels that do not kick it up behind
    gown: bool,
}

const GOWNS: &[&str] = &["gown", "robe", "kimono"];
const COATS: &[&str] = &["jacket", "hoodie", "coat"];

fn wears(profile: &Value, list: &[&str]) -> bool {
    profile["clothing"].as_array().is_some_and(|a| a.iter().any(|g| g["garment"].as_str().or(g.as_str()).is_some_and(|g| list.contains(&g))))
}

/// Where somebody keeps their hands who has nothing to do. Pockets need clothes that have some.
fn habit(profile: &Value, elder: f32, female: f32, age: f32, u: f32) -> Hold {
    let trousers = wears(profile, &["trousers", "jeans", "shorts", "overalls"]);
    let pockets = if !(trousers || wears(profile, COATS)) || elder > 0.8 {
        [0.0; 2]
    } else if age < 13.0 {
        [0.12, 0.0]
    } else {
        [0.21 - 0.05 * female, 0.16 - 0.06 * female]
    };
    let belt = if !trousers || wears(profile, COATS) || elder > 0.5 || age < 15.0 { [0.0; 2] } else { [0.09 - 0.05 * female, 0.03 * (1.0 - female)] };
    // (who has no pockets does something else with them)
    let free = if pockets[0] > 0.0 { 1.0 } else { 1.5 };
    let rest = if age < 13.0 { [0.0, 0.08, 0.0, 0.10] } else { [0.04 + 0.04 * female, 0.07 + 0.03 * female + 0.10 * elder, 0.05 * (1.0 - female) + 0.10 * elder, 0.05 + 0.11 * female] }.map(|k| k * free);
    let mut u = u;
    for (k, h) in [(pockets[0], Hold::Pocket), (pockets[1], Hold::Pockets), (belt[0], Hold::Belt), (belt[1], Hold::Belts), (rest[0], Hold::Hip), (rest[1], Hold::Clasp), (rest[2], Hold::Back), (rest[3], Hold::Grip)] {
        if u < k {
            return h;
        }
        u -= k;
    }
    Hold::None
}

impl Style {
    pub fn of(profile: &Value) -> Style {
        let f = |k: &str, d: f32| profile[k].as_f64().unwrap_or(d as f64) as f32;
        let age = f("age", 30.0);
        let elder = ((age - 60.0) / 28.0).clamp(0.0, 1.0);
        let mut r = super::profile::Rng::new(profile["seed"].as_u64().unwrap_or(0) ^ 0x6d6f_7469_6f6e);
        let mut q = || (r.u64() >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0;
        let female = 1.0 - f("sex", 0.5).clamp(0.0, 1.0);
        let quirk = [q(), q(), q(), q()];
        let (hands, turn) = (q() * 0.5 + 0.5, q());
        Style {
            keeps: habit(profile, elder, female, age, hands),
            coat: wears(profile, COATS),
            gown: wears(profile, GOWNS),
            turn: (turn.signum() * (5.0 + 19.0 * turn.abs()) * (1.0 - 0.4 * elder)).to_radians(),
            elder,
            child: ((14.0 - age) / 8.0).clamp(0.0, 1.0),
            heavy: ((f("weight", 0.5) - 0.55) / 0.45).clamp(0.0, 1.0),
            female,
            stoop: (elder * 0.55 + f("posture", 0.0).clamp(0.0, 1.0) * 0.6).min(1.0),
            quirk,
        }
    }

    fn stride(&self) -> f32 {
        (1.0 - 0.3 * self.elder) * (1.0 - 0.1 * self.heavy) * (1.0 + 0.04 * self.quirk[0]) * if self.gown { 0.84 } else { 1.0 }
    }
    /// Length of a cycle against an average adult's (besides the length of the legs).
    fn period(&self) -> f32 {
        (1.0 + 0.06 * self.elder) * (1.0 + 0.05 * self.heavy) * (1.0 - 0.05 * self.child) * (1.0 + 0.04 * self.quirk[1])
    }
    fn arms(&self) -> f32 {
        (1.0 - 0.4 * self.elder) * (1.0 + 0.2 * self.child) * (1.0 + 0.18 * self.quirk[2])
    }
    fn lift(&self) -> f32 {
        (1.0 - 0.5 * self.elder) * (1.0 + 0.15 * self.child) * if self.gown { 0.55 } else { 1.0 }
    }
    /// Which leg takes the weight when standing: 1 the left, -1 the right.
    fn leg(&self) -> f32 {
        if self.quirk[3] < 0.0 { -1.0 } else { 1.0 }
    }
    /// How far somebody lets go when they stand: 0.7 stands to attention, 1.35 hangs over one leg.
    fn loose(&self) -> f32 {
        0.7 + 0.65 * (self.quirk[2] * 37.0).rem_euclid(1.0) * (1.0 - 0.5 * self.elder) * (1.0 - 0.8 * self.child)
    }
    /// Where a standing person's foot is, and where it points: out in half hip widths, ahead in leg lengths; radians
    /// to the left. The leg that rests is a little ahead and to the side, turned out more.
    fn foot(&self, side: usize) -> (glam::Vec2, f32) {
        let sg = if side == 0 { 1.0 } else { -1.0 };
        let rests = sg != self.leg();
        let wide = 0.88 - 0.10 * self.female + 0.28 * self.heavy + 0.16 * self.elder + 0.08 * self.quirk[0];
        let out = 7.0 + 3.0 * self.quirk[1] + 6.0 * self.heavy + 4.0 * self.elder - 3.0 * self.child;
        if rests { (glam::Vec2::new(wide * 1.2, 0.04 + 0.03 * (1.0 - 0.7 * self.elder) * self.loose()), sg * (out + 6.0 + 9.0 * self.loose()).to_radians()) } else { (glam::Vec2::new(wide * 0.94, -0.02), sg * out.to_radians()) }
    }
    fn sway(&self) -> f32 {
        1.0 + 0.45 * self.female + 0.5 * self.heavy + 0.2 * self.quirk[3]
    }
    /// How much further apart the feet are than the hip joints say.
    fn width(&self) -> f32 {
        1.0 - 0.3 * self.female * (1.0 - self.heavy) + 0.3 * self.heavy + 0.15 * self.elder
    }
}

/// The body as the arms have to go round it: an ellipse per height.
#[derive(Clone, Copy, Debug, Default)]
struct Slice {
    half_x: f32,
    z0: f32,
    z1: f32,
}
const SLICES: usize = 40;

/// The slice of the trunk at height `y`. (A point a hair below the top can divide to the slice count itself.)
fn slice_at(y: f32, slice_h: f32) -> usize {
    ((y / slice_h) as usize).min(SLICES - 1)
}

/// What fitting a clip needs to know about a generated person.
pub struct Person {
    /// node of each library bone
    nodes: Vec<usize>,
    /// where each library bone's joint is at rest, model space
    rest: Vec<Vec3>,
    /// where the node the pelvis hangs from is
    root: Vec3,
    /// turns this body's rest direction to the library's, per bone
    align: Vec<Quat>,
    /// length of the legs, and against the library's
    leg: f32,
    k: f32,
    slices: [Slice; SLICES],
    slice_h: f32,
    /// radius of the forearm at the elbow and at the wrist, with its sleeve
    arm_r: [f32; 2],
    /// from the ankle back to the heel, and from the ball of the foot forward to the tip of the shoe
    heel: f32,
    toe: f32,
    pub style: Style,
}

/// Shortest turn from one direction to another, after `by`.
fn line_up(by: Quat, ours: Vec3, theirs: Vec3) -> Quat {
    (ik::arc(by * ours, theirs) * by).normalize()
}

fn frame(along: Vec3, across: Vec3) -> Quat {
    let y = along.normalize_or(Vec3::Y);
    let x = (across - y * across.dot(y)).normalize_or(y.any_orthonormal_vector());
    Quat::from_mat3(&glam::Mat3::from_cols(x, y, x.cross(y))).normalize()
}

impl Person {
    /// Measure a model (its skeleton in the generator's convention: bones named as in Unreal, not turned at rest).
    /// None when it is something else.
    pub fn of(m: &Model, profile: &Value) -> Option<Person> {
        let l = lib();
        let ix = &l.ix;
        let nodes: Option<Vec<usize>> = l.head.bones.iter().map(|b| m.names.iter().position(|n| n.eq_ignore_ascii_case(&b.name))).collect();
        let nodes = nodes?;
        let world = m.skeleton().world(m.rest_pose());
        if nodes.iter().any(|&n| world[n].r.angle_between(Quat::IDENTITY) > 0.02) {
            return None;
        }
        let rest: Vec<Vec3> = nodes.iter().map(|&n| world[n].t).collect();
        let libr = |b: usize| Vec3::from(l.head.bones[b].rest);
        let leg = (rest[ix.calf[0]] - rest[ix.thigh[0]]).length() + (rest[ix.foot[0]] - rest[ix.calf[0]]).length();
        if !(leg > 0.05 && leg.is_finite()) {
            return None;
        }
        // rest directions, from the trunk out
        let mut align = vec![Quat::IDENTITY; nodes.len()];
        for s in 0..2 {
            let dir = |a: usize, b: usize| (rest[b] - rest[a], libr(b) - libr(a));
            let (o, t) = dir(ix.upper[s], ix.lower[s]);
            align[ix.upper[s]] = line_up(Quat::IDENTITY, o, t);
            let (o, t) = dir(ix.lower[s], ix.hand[s]);
            align[ix.lower[s]] = line_up(align[ix.upper[s]], o, t);
            // the hand by its fingers and its knuckles
            let f = |p: &dyn Fn(usize) -> Vec3| frame(p(ix.middle[s]) - p(ix.hand[s]), p(ix.index[s]) - p(ix.pinky[s]));
            align[ix.hand[s]] = (f(&libr) * f(&|b| rest[b]).inverse()).normalize();
            let (o, t) = dir(ix.thigh[s], ix.calf[s]);
            align[ix.thigh[s]] = line_up(Quat::IDENTITY, o, t);
            let (o, t) = dir(ix.calf[s], ix.foot[s]);
            align[ix.calf[s]] = line_up(align[ix.thigh[s]], o, t);
        }
        for (b, bone) in l.head.bones.iter().enumerate() {
            let finger = ["thumb", "index", "middle", "ring", "pinky"].iter().any(|f| bone.name.starts_with(f));
            if !finger {
                continue;
            }
            let by = align[bone.parent as usize];
            let next = l.head.bones.iter().position(|c| c.parent == b as i32);
            align[b] = match next {
                Some(c) => line_up(by, rest[c] - rest[b], libr(c) - libr(b)),
                None => match l.head.tips.get(&bone.name) {
                    // (our last finger bones have no tip: they go on the way their knuckle came)
                    Some(tip) => line_up(by, rest[b] - rest[bone.parent as usize], Vec3::from(*tip) - libr(b)),
                    None => by,
                },
            };
        }
        // the body's width and depth at each height, the arms' thickness and the shoes, from the skin and clothes
        let mut of_node = vec![usize::MAX; m.names.len()];
        for (b, &n) in nodes.iter().enumerate() {
            of_node[n] = b;
        }
        let top = rest[ix.upper[0]].y.max(leg);
        let slice_h = top / SLICES as f32;
        let mut xs: Vec<Vec<f32>> = vec![vec![]; SLICES];
        let mut zs: Vec<Vec<f32>> = vec![vec![]; SLICES];
        let mut radii: [Vec<f32>; 2] = [vec![], vec![]];
        let (mut heel, mut toe) = (0.0f32, 0.0f32);
        let trunk = [ix.pelvis, ix.spine[0], ix.spine[1], ix.spine[2], ix.thigh[0], ix.thigh[1]];
        for (i, v) in m.rest.vertices.iter().enumerate() {
            let (bones, w) = m.influence(i);
            let k = (0..4).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
            let b = m.bone_nodes().get(bones[k] as usize).map_or(usize::MAX, |x| of_node[x.0]);
            let p = Vec3::from(v.pos);
            if trunk.contains(&b) {
                if p.y >= 0.0 && p.y < top {
                    let s = slice_at(p.y, slice_h);
                    xs[s].push(p.x.abs());
                    zs[s].push(p.z);
                }
            } else if b == ix.lower[0] {
                let (a, c) = (rest[ix.lower[0]], rest[ix.hand[0]]);
                let d = (c - a).normalize_or(Vec3::Y);
                let t = (p - a).dot(d) / (c - a).length().max(1e-4);
                let r = (p - a - d * (p - a).dot(d)).length();
                if (-0.1..0.35).contains(&t) {
                    radii[0].push(r);
                } else if t > 0.6 {
                    radii[1].push(r);
                }
            } else if b == ix.foot[0] || b == ix.ball[0] {
                if p.y < rest[ix.foot[0]].y {
                    heel = heel.max(rest[ix.foot[0]].z - p.z);
                }
                toe = toe.max(p.z - rest[ix.ball[0]].z);
            }
        }
        // (a figure in a crowd has few corners: the middles of its triangles' edges too, or a fold or two decide)
        let held = |i: usize| {
            let (bones, w) = m.influence(i);
            let k = (0..4).max_by(|a, b| w[*a].total_cmp(&w[*b])).unwrap_or(0);
            m.bone_nodes().get(bones[k] as usize).is_some_and(|x| trunk.contains(&of_node[x.0]))
        };
        for t in m.rest.indices.chunks_exact(3) {
            for e in 0..3 {
                let (a, b) = (t[e] as usize, t[(e + 1) % 3] as usize);
                if held(a) && held(b) {
                    let p = (Vec3::from(m.rest.vertices[a].pos) + Vec3::from(m.rest.vertices[b].pos)) * 0.5;
                    if p.y >= 0.0 && p.y < top {
                        let s = slice_at(p.y, slice_h);
                        xs[s].push(p.x.abs());
                        zs[s].push(p.z);
                    }
                }
            }
        }
        let part = |v: &mut Vec<f32>, q: f32| {
            v.sort_by(f32::total_cmp);
            if v.is_empty() { 0.0 } else { v[((v.len() - 1) as f32 * q) as usize] }
        };
        let k = leg / l.head.leg;
        let mut slices = [Slice { half_x: 0.14 * k, z0: -0.1 * k, z1: 0.1 * k }; SLICES];
        for s in 0..SLICES {
            if xs[s].len() > 8 {
                slices[s] = Slice { half_x: part(&mut xs[s], 0.94), z0: part(&mut zs[s], 0.03), z1: part(&mut zs[s], 0.97) };
            } else if s > 0 {
                slices[s] = slices[s - 1];
            }
        }
        // (a wide sleeve gives way between arm and body: it holds the elbow off no further than a stout arm would)
        let arm_r = [part(&mut radii[0], 0.5).clamp(0.03 * k, 0.045 * k), part(&mut radii[1], 0.7).clamp(0.022 * k, 0.04 * k)];
        let sole = (rest[ix.ball[0]].z - rest[ix.foot[0]].z).max(0.04 * k);
        let root = m.parent(nodes[ix.pelvis]).map_or(Vec3::ZERO, |q| world[q].t);
        Some(Person { nodes, rest, root, align, leg, k, slices, slice_h, arm_r, heel: heel.clamp(0.15 * sole, 0.7 * sole), toe: toe.clamp(0.3 * sole, 1.1 * sole), style: Style::of(profile) })
    }

    fn duration(&self, s: &Spec) -> f32 {
        let l = lib();
        let c = source(s);
        let n = match (s.extra, s.trim) {
            (Extra::Turn(_), _) => return 0.9 * self.k.sqrt() * self.style.period(),
            (Extra::Look | Extra::Shift, _) => return 7.5,
            // (long enough that nobody sees it come round)
            _ if s.name == "idle" => return 9.6,
            (_, Some((a, b))) => b - a,
            _ => c.frames - 1,
        };
        let person = if s.legs == Legs::Gait { self.k.sqrt() * self.style.period() } else { 1.0 };
        n as f32 / l.head.fps * s.period * person
    }

    /// Metres a cycle covers (0: on the spot).
    fn distance(&self, s: &Spec) -> f32 {
        if s.legs != Legs::Gait {
            return 0.0;
        }
        let t = source(s).travel;
        (t[0] * t[0] + t[2] * t[2]).sqrt() * self.leg * s.stride * self.style.stride()
    }

    /// Where the lowest part of a sole is, and the offsets of its corners from the ankle, for a foot and ball turn.
    fn sole(&self, side: usize, foot: Quat, ball: Quat) -> [Vec3; 3] {
        let ix = &lib().ix;
        let (a, b) = (self.rest[ix.foot[side]], self.rest[ix.ball[side]]);
        let heel = foot * Vec3::new(0.0, -a.y, -self.heel);
        let mid = foot * Vec3::new(b.x - a.x, -a.y, b.z - a.z);
        let tip = foot * (b - a) + ball * Vec3::new(0.0, -b.y, self.toe);
        [heel, mid, tip]
    }
}

// ------------------------------------------------------------------ fitting a clip

/// A baked clip: evenly spaced keys, 8 bytes a rotation; bones that hold still have one key.
pub struct Dense {
    frames: usize,
    /// (node, first key, 1 when it has a key per frame)
    tracks: Vec<(u32, u32, u32)>,
    keys: Vec<[i16; 4]>,
    pelvis: (usize, Vec<Vec3>),
}

fn i16q(q: [i16; 4]) -> Quat {
    Quat::from_xyzw(q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32)
}

impl Dense {
    /// Put the pose at a fraction 0..1 of the clip over `out`.
    pub fn sample(&self, at: f32, out: &mut [Trs]) {
        let x = at.clamp(0.0, 1.0) * (self.frames - 1) as f32;
        let i = (x as usize).min(self.frames.saturating_sub(2));
        let w = x - i as f32;
        for &(node, first, step) in &self.tracks {
            let Some(n) = out.get_mut(node as usize) else { continue };
            let a = i16q(self.keys[(first + i as u32 * step) as usize]);
            n.r = if step == 0 {
                a.normalize()
            } else {
                // (neighbouring keys are on the same side and close together: a straight blend is exact enough)
                (a * (1.0 - w) + i16q(self.keys[(first + i as u32 + 1) as usize]) * w).normalize()
            };
        }
        if let Some(n) = out.get_mut(self.pelvis.0) {
            n.t = self.pelvis.1[i].lerp(self.pelvis.1[(i + 1).min(self.frames - 1)], w);
        }
    }
    pub fn bytes(&self) -> usize {
        self.keys.len() * 8 + self.pelvis.1.len() * 12 + self.tracks.len() * 12
    }
}

/// A clip of a person that is worked out the first time it is needed.
pub struct Lazy {
    person: Arc<Person>,
    spec: usize,
    cell: OnceLock<Dense>,
}

impl Lazy {
    pub fn get(&self) -> &Dense {
        self.cell.get_or_init(|| pack(&self.person, &bake(&self.person, &SPECS[self.spec])))
    }
    /// The node whose translation the clip moves (without working the clip out).
    pub fn mover(&self) -> usize {
        self.person.nodes[lib().ix.pelvis]
    }
    /// How the person moves.
    pub fn style(&self) -> Style {
        self.person.style
    }
    /// Bytes it takes now.
    pub fn bytes(&self) -> usize {
        self.cell.get().map_or(0, Dense::bytes)
    }
}

impl std::fmt::Debug for Lazy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Lazy({}, {} bytes)", SPECS[self.spec].name, self.bytes())
    }
}

/// Give a generated person's model the whole library (each clip is baked when it first plays). Clips the file
/// has of its own under other names stay. Returns false for a skeleton the library does not fit.
pub fn attach(m: &mut Model, profile: &Value) -> bool {
    let Some(p) = Person::of(m, profile).map(Arc::new) else { return false };
    m.clips.retain(|c| !SPECS.iter().any(|s| s.name == c.name));
    for (i, s) in SPECS.iter().enumerate() {
        let (d, go) = (p.duration(s), p.distance(s));
        m.clips.push(crate::anim::Clip::lazy(s.name, d, go / d, Arc::new(Lazy { person: p.clone(), spec: i, cell: OnceLock::new() })));
    }
    true
}

/// Write a copy of a generated character's file with the `CORE` clips baked in, for other programs. (The engine itself
/// goes on using the library: `attach` puts its clips in place of the ones of the same name.)
pub fn export(from: &str, to: &str) -> Result<(), String> {
    use rayon::prelude::*;
    let m = crate::anim::load(from).map_err(|e| e.to_string())?;
    let baked: Vec<crate::retarget::Baked> = CORE
        .par_iter()
        .filter_map(|name| {
            let i = m.clips.iter().position(|c| c.name == *name)?;
            let lazy = m.clips[i].lazy.as_ref()?;
            let d = lazy.get();
            let times = (0..d.frames).map(|f| m.clips[i].duration * f as f32 / (d.frames - 1).max(1) as f32).collect();
            let key = |k: usize| i16q(d.keys[k]).normalize();
            // (a bone that holds still still needs its key in every frame of a baked clip)
            let rotations = d.tracks.iter().map(|&(n, first, step)| (n as usize, (0..d.frames as u32).map(|f| key((first + f * step) as usize)).collect())).collect();
            Some(crate::retarget::Baked { name: name.to_string(), times, rotations, translations: vec![d.pelvis.clone()] })
        })
        .collect();
    if baked.is_empty() {
        std::fs::copy(from, to).map_err(|e| format!("cannot write {to}: {e}"))?;
    } else {
        crate::retarget::write_with_clips(from, std::path::Path::new(to), &baked)?;
    }
    // (the shared pictures go into the copy: other programs do not carry them)
    let bytes = std::fs::read(to).map_err(|e| format!("cannot read {to}: {e}"))?;
    match super::glb::embed(&bytes) {
        Some(full) => std::fs::write(to, full).map_err(|e| format!("cannot write {to}: {e}")),
        None => Ok(()),
    }
}

/// Fitted frames before packing: model-space turns per library bone, and the pelvis' place.
struct Frames {
    n: usize,
    /// `[frame * bones + bone]`
    world: Vec<Quat>,
    pelvis: Vec<Vec3>,
}

fn pack(p: &Person, fr: &Frames) -> Dense {
    let l = lib();
    let nb = l.head.bones.len();
    let mut keys = vec![];
    let mut tracks = vec![];
    for (b, bone) in l.head.bones.iter().enumerate() {
        let first = keys.len();
        let mut prev = Quat::IDENTITY;
        let mut still = true;
        let mut q0 = Quat::IDENTITY;
        for f in 0..fr.n {
            let w = fr.world[f * nb + b];
            let mut q = if bone.parent >= 0 { fr.world[f * nb + bone.parent as usize].inverse() * w } else { w }.normalize();
            if f == 0 {
                q0 = q;
            } else if q.dot(prev) < 0.0 {
                q = -q;
            }
            still &= q.dot(q0).abs() > 0.999_997;
            prev = q;
            keys.push(q.to_array().map(|x| (x * 32767.0).round() as i16));
        }
        if still {
            keys.truncate(first + 1);
        }
        tracks.push((p.nodes[b] as u32, first as u32, !still as u32));
    }
    Dense { frames: fr.n, tracks, keys, pelvis: (p.nodes[l.ix.pelvis], fr.pelvis.iter().map(|x| *x - p.root).collect()) }
}

fn smooth01(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// `q` with its turn made `a` times as large.
fn scale_turn(q: Quat, a: f32) -> Quat {
    let q = if q.w < 0.0 { -q } else { q };
    let (axis, ang) = q.to_axis_angle();
    if ang < 1e-6 { Quat::IDENTITY } else { Quat::from_axis_angle(axis, ang * a) }
}

/// Mean of rotations close to one another.
fn mean(it: impl Iterator<Item = Quat>) -> Quat {
    let mut first = None;
    let mut s = glam::Vec4::ZERO;
    for q in it {
        let f = *first.get_or_insert(q);
        s += glam::Vec4::from(if q.dot(f) < 0.0 { -q } else { q });
    }
    Quat::from_vec4(s.normalize_or(glam::Vec4::W))
}

fn yaw_of(q: Quat) -> f32 {
    2.0 * q.y.atan2(q.w)
}
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

// ------------------------------------------------------------------ how people stand and walk

/// What the body of a clip is made from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Made {
    /// the recording as it is
    No,
    /// the recording with its fighter's crouch taken out of the back and the neck
    Upright,
    /// `own_stand`; `arms`: the recording's arms on it (somebody who gestures or holds something), else hanging
    Stand { arms: bool },
    /// `own_walk`, likewise
    Walk { arms: bool },
}

impl Made {
    fn of(s: &Spec) -> Made {
        match s.src {
            "walk" | "walk_formal" => Made::Walk { arms: false },
            "walk_carry" => Made::Walk { arms: true },
            "idle" if s.legs == Legs::Stand => Made::Stand { arms: false },
            "idle_fold_arms" | "idle_talk" | "idle_phone" | "idle_no" | "yes" | "idle_lantern" | "idle_torch" => Made::Stand { arms: true },
            _ if s.legs == Legs::Stand => Made::Upright,
            _ => Made::No,
        }
    }
}

/// An arm that hangs. Angles in radians: the upper arm ahead of straight down, the bend of the elbow, away from the body.
#[derive(Clone, Copy, Debug)]
struct Hang {
    ahead: f32,
    elbow: f32,
    out: f32,
    /// how far the forearm points in, across the thigh
    across: f32,
    /// how far the hand is turned in from facing the thigh (the thumb to the front)
    turned: f32,
    /// how curled the fingers are, 1 as in a hand at rest
    curl: f32,
}

impl Hang {
    /// The arm of a person who stands, left (0) or right.
    fn of(st: &Style, side: usize) -> Hang {
        let q = [st.quirk[0], -st.quirk[1]];
        // (three of four keep one arm half bent, the hand turned in before the thigh, as if something were in it a moment ago:
        // from the front an arm that is only a little further ahead looks like its neighbour)
        let bent = ((st.quirk[0] * 53.0).rem_euclid(1.0) < 0.75).then_some((st.quirk[1] > 0.0) as usize);
        let elbow = |side: usize| 15.0 + if bent == Some(side) { 23.0 } else { 0.0 } + 9.0 * st.quirk[2 + side] - 3.0 * st.female + 8.0 * st.elder + 3.0 * st.heavy - 3.0 * st.child;
        // (no two arms hang alike: one hand at least some two centimetres ahead of the other, the one over the leg that
        // rests when neither is; a bent elbow brings the hand forward by about half as much as the whole arm would)
        let hand = |side: usize| 6.0 * q[side] + 0.45 * elbow(side);
        let gap = hand(0) - hand(1);
        let more = if gap.abs() < 2.0 { (if gap.abs() < 0.2 { -st.leg() } else { gap.signum() }) * (2.0 - gap.abs()) * 0.5 } else { 0.0 };
        let (q, r) = (q[side], st.quirk[2 + side]);
        Hang {
            ahead: (-3.0 + 6.0 * q + if side == 0 { more } else { -more } + 2.5 * st.elder - 2.0 * st.heavy).to_radians(),
            elbow: elbow(side).to_radians(),
            out: (6.0 - 1.5 * st.female + 5.0 * st.heavy + 3.5 * r).to_radians(),
            across: if bent == Some(side) { (17.0 + 6.0 * r).to_radians() } else { 0.0 },
            turned: (14.0 + 14.0 * q + 9.0 * st.heavy + if bent == Some(side) { 40.0 } else { 0.0 }).to_radians(),
            // (from nearly open to loosely closed; everybody half clenched is a row of mittens)
            curl: (1.08 + 0.32 * r + 0.18 * st.elder - 0.1 * st.female).max(0.8),
        }
    }
}

/// Hang an arm from the shoulder. `chest`: the chest's turn. (The library stands in a T with its palms down: an arm
/// brought down to the side has the palm on the thigh and the elbow behind.)
fn hang(at: &mut [Quat], ix: &Ix, side: usize, h: Hang, chest: Quat) {
    let sg = if side == 0 { 1.0 } else { -1.0 };
    let (rx, ry, rz) = (Quat::from_rotation_x, Quat::from_rotation_y, Quat::from_rotation_z);
    let limb = |turn: f32, ahead: f32, out: f32| (chest * ry(-sg * turn) * rx(-ahead) * rz(-sg * (std::f32::consts::FRAC_PI_2 - out))).normalize();
    at[ix.clavicle[side]] = (chest * rz(-sg * 0.06)).normalize();
    at[ix.upper[side]] = limb(h.turned * 0.3, h.ahead, h.out);
    at[ix.lower[side]] = limb(h.turned * 0.35, h.ahead + h.elbow, h.out * 0.55 - h.across);
    // (a loose wrist: the hand hangs straighter down than the forearm)
    at[ix.hand[side]] = limb(h.turned, h.ahead + h.elbow * 0.62, h.out * 0.2 - 0.05 - h.across * 0.7);
    curl(at, ix, side, h.curl);
}

/// A bone of the library's arm lies along x with the palm down: turned so that it points `to` and its palm `palm`.
fn lay(sg: f32, to: Vec3, palm: Vec3) -> Quat {
    let x = to.normalize_or(Vec3::X) * sg;
    let y = (-palm - x * (-palm).dot(x)).normalize_or(Vec3::Y);
    Quat::from_mat3(&glam::Mat3::from_cols(x, y, x.cross(y))).normalize()
}

/// An upper arm that points `to`, its elbow bending `toward`. (In the library's T the inside of the elbow looks ahead, not
/// down like the palm: laid like a hand, an upper arm was a quarter turn off, and the bare elbow below it wrung like a
/// cloth.)
fn lay_upper(sg: f32, to: Vec3, toward: Vec3) -> Quat {
    lay(sg, to, (to * sg).cross(toward).normalize_or(toward))
}

/// How far the forearm turns at the elbow: an elbow is a hinge, the turn of a hand runs along the forearm.
const ELBOW_TURN: f32 = 0.35;

/// Takes what a forearm turns beyond that off it. The hand stays as it is, so the turn is the wrist's then, and the helper
/// bone spreads it along the forearm.
fn no_wrung_elbows(p: &Person, at: &mut [Quat]) {
    let ix = &lib().ix;
    for side in 0..2 {
        let (u, l) = (ix.upper[side], ix.lower[side]);
        let axis = (p.rest[ix.hand[side]] - p.rest[l]).normalize_or(Vec3::X);
        let t = turn_about(at[u].inverse() * at[l], axis);
        let over = t - t.clamp(-ELBOW_TURN, ELBOW_TURN);
        at[l] = (at[l] * Quat::from_axis_angle(axis, -over)).normalize();
    }
}

/// How far `q` turns about an axis, within half a turn.
fn turn_about(q: Quat, axis: Vec3) -> f32 {
    wrap(2.0 * Vec3::new(q.x, q.y, q.z).dot(axis).atan2(q.w))
}

/// An arm whose hand is kept somewhere (`Hold`), about right for anybody: it is put in its place on each body later.
fn hold(at: &mut [Quat], ix: &Ix, side: usize, h: Hold, coat: bool, body: Quat) {
    let sg = if side == 0 { 1.0 } else { -1.0 };
    // upper arm, forearm, fingers, and what the palm faces
    let (upper, lower, hand, palm, bent) = match h {
        Hold::Hip => (Vec3::new(sg * 0.48, -0.74, -0.46), Vec3::new(-sg * 0.62, -0.60, 0.42), Vec3::new(-sg * 0.30, -0.55, 0.78), Vec3::new(-sg, -0.1, -0.2), 0.75),
        Hold::Pocket | Hold::Pockets if coat => (Vec3::new(sg * 0.34, -0.84, -0.42), Vec3::new(-sg * 0.30, -0.62, 0.72), Vec3::new(-sg * 0.70, -0.66, 0.10), Vec3::new(0.0, -0.2, -1.0), 0.8),
        Hold::Pocket | Hold::Pockets => (Vec3::new(sg * 0.34, -0.86, -0.38), Vec3::new(-sg * 0.10, -0.90, 0.42), Vec3::new(-sg * 0.17, -0.98, 0.02), Vec3::new(-sg, 0.0, -0.25), 0.45),
        Hold::Belt | Hold::Belts => (Vec3::new(sg * 0.46, -0.82, -0.34), Vec3::new(-sg * 0.22, -0.55, 0.80), Vec3::new(-sg * 0.18, -0.96, 0.10), Vec3::new(-sg * 0.25, 0.0, -1.0), 1.0),
        Hold::Grip => (Vec3::new(sg * 0.12, -0.96, 0.22), Vec3::new(-sg * 0.90, -0.05, 0.42), Vec3::new(-sg * 0.92, -0.10, -0.24), Vec3::new(-sg * 0.10, -0.15, -1.0), 1.25),
        Hold::Back => (Vec3::new(sg * 0.22, -0.92, -0.32), Vec3::new(-sg * 0.55, -0.76, -0.34), Vec3::new(-sg * 0.72, -0.68, 0.0), Vec3::new(0.0, 0.0, -1.0), 1.3),
        _ => (Vec3::new(sg * 0.16, -0.97, 0.10), Vec3::new(-sg * 0.50, -0.70, 0.50), Vec3::new(-sg * 0.74, -0.66, 0.08), Vec3::new(0.0, 0.0, -1.0), 1.3),
    };
    let [upper, lower, hand, palm] = [upper, lower, hand, palm].map(|v| body * v.normalize());
    at[ix.clavicle[side]] = (body * Quat::from_rotation_z(-sg * 0.04)).normalize();
    at[ix.upper[side]] = lay_upper(sg, upper, (lower - upper * lower.dot(upper)).normalize_or(palm));
    at[ix.lower[side]] = lay(sg, lower, palm);
    at[ix.hand[side]] = lay(sg, hand, palm);
    curl(at, ix, side, bent);
}

/// The fingers of a hand at rest: each more curled than the one before it, from the index to the little finger.
fn curl(at: &mut [Quat], ix: &Ix, side: usize, k: f32) {
    const REST: [[f32; 3]; 5] = [[6.0, 10.0, 14.0], [15.0, 27.0, 14.0], [21.0, 33.0, 17.0], [25.0, 36.0, 19.0], [27.0, 34.0, 19.0]];
    let sg = if side == 0 { 1.0 } else { -1.0 };
    let hand = at[ix.hand[side]];
    for &(b, finger, joint) in &ix.fingers[side] {
        // (and no two fingers bend alike, nor do they lie side by side like the fingers of a mitten)
        let own = 1.0 + 0.10 * (finger as f32 * 2.4 + side as f32 * 1.9 + k * 23.0).sin();
        let a: f32 = REST[finger][..=joint].iter().sum::<f32>().to_radians() * k * own;
        let fan = Quat::from_rotation_y(if finger == 0 { 0.0 } else { sg * (2.0 - finger as f32) * 0.055 * (1.6 - k).clamp(0.0, 1.0) });
        // the thumb comes in beside the index finger
        let thumb = if finger == 0 { Quat::from_rotation_y(sg * 0.46) * Quat::from_rotation_x(0.25) } else { Quat::IDENTITY };
        at[b] = (hand * fan * Quat::from_rotation_z(-sg * a) * thumb).normalize();
    }
}

/// How the recording's arm goes on a chest that is held another way: 1 where it hangs anyway, and is hung as in `hang`.
fn hangs(w: &[Quat], n: usize, nb: usize, ix: &Ix, side: usize) -> f32 {
    let l = lib();
    let lib_rest = |b: usize| Vec3::from(l.head.bones[b].rest);
    let dir = |f: usize, a: usize, b: usize| w[f * nb + a] * (lib_rest(b) - lib_rest(a)).normalize();
    // (as it hangs least)
    let low = (0..n).map(|f| dir(f, ix.upper[side], ix.lower[side]).y.max(dir(f, ix.lower[side], ix.hand[side]).y + 0.12)).fold(-1.0, f32::max);
    1.0 - smooth01((low + 0.86) / 0.12)
}

/// Pelvis, back, neck and head of somebody upright: turns from rest, from the hips up.
fn back(at: &mut [Quat], ix: &Ix, pelvis: Quat, chest: Quat) {
    at[ix.pelvis] = pelvis;
    for (b, k) in [(ix.spine[0], 0.3), (ix.spine[1], 0.65), (ix.spine[2], 1.0)] {
        at[b] = pelvis.slerp(chest, k).normalize();
    }
}

/// Somebody who stands: on one leg more than on the other, the hips and shoulders tilted against one another, the arms
/// hanging, never quite still. `arms`: the recording's arms, and how its head moves, on this body.
fn own_stand(w: &mut [Quat], pel: &mut [Vec3], n: usize, s: &Spec, st: &Style, arms: bool) {
    let ix = &lib().ix;
    let nb = lib().head.bones.len();
    let rad = |yaw: f32, pitch: f32, roll: f32| Quat::from_euler(glam::EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), roll.to_radians());
    let free = [0, 1].map(|side| if arms { hangs(w, n, nb, ix, side) } else { 1.0 });
    let old_head = mean((0..n).map(|f| w[f * nb + ix.head]));
    let old_chest = mean((0..n).map(|f| w[f * nb + ix.spine[2]]));
    let leg = st.leg();
    // (the whole body stands turned a little, the face stays on what it looks at)
    let whole = Quat::from_rotation_y(st.turn);
    let kept = s.kept(st);
    // the hand at the ear (the recording holds nothing, a foot away from the head), the other arm hangs
    let phone = matches!(s.src, "idle_phone").then(|| (0..2).max_by(|&a, &b| {
        let y = |side: usize| (w[ix.lower[side]] * Vec3::X * if side == 0 { 1.0 } else { -1.0 }).y;
        y(a).total_cmp(&y(b))
    }).unwrap());
    for f in 0..n {
        let u = f as f32 / (n - 1) as f32;
        // (whole numbers of waves, so the clip closes)
        let wave = |k: f32, at: f32| (TAU * (k * u + at)).sin();
        let more = if arms { 0.5 } else { 1.0 };
        let mut on = leg * (0.8 + 0.12 * more * wave(1.0, 0.1) + 0.06 * more * wave(2.0, 0.6));
        if s.extra == Extra::Shift {
            // over to the other leg, a while there, and back
            let k = smooth01((u - 0.12) / 0.14) - smooth01((u - 0.78) / 0.14);
            // (who hangs far over one leg does not go as far over the other, whose foot stands ahead: its knee would buckle)
            on *= 1.0 - (1.0 + 0.75 / st.loose().max(1.0).powi(2)) * k;
        }
        if matches!(s.extra, Extra::Turn(_)) {
            on *= 0.2;
        }
        let at = &mut w[f * nb..(f + 1) * nb];
        let slump = 2.0 + 2.5 * st.quirk[2] - 2.0 * st.female;
        let hollow = 2.5 * st.female - 1.0 + 2.0 * st.heavy;
        let pelvis = whole * rad(-3.0 * on, hollow, 5.6 * st.loose() * on * (1.0 - 0.4 * st.elder) * (1.0 - 0.4 * st.heavy) * (1.0 - 0.3 * st.child));
        // (the shoulders lean the other way, and turn a little as the weight goes)
        let mut chest = whole.slerp(Quat::IDENTITY, 0.12) * rad(2.0 * on + 0.8 * more * wave(1.0, 0.35), slump - 2.0 * st.heavy + 0.5 * more * wave(2.0, 0.2), -3.2 * st.loose() * on);
        let (o_head, o_chest) = (at[ix.head], at[ix.spine[2]]);
        if arms {
            chest *= old_chest.inverse() * o_chest;
        }
        // (what the recording's arms are carried by, before the chest is put upright)
        let carry = chest * o_chest.inverse();
        back(at, ix, pelvis, chest);
        let head = rad(3.0 * st.quirk[0] - 0.5 * on + 0.2 * st.turn.to_degrees(), 1.0 + 1.5 * st.quirk[1] + 0.5 * more * wave(1.0, 0.8), 2.2 * st.quirk[3] + 0.6 * more * wave(1.0, 0.55));
        at[ix.head] = if arms { head * old_head.inverse() * o_head } else { head }.normalize();
        at[ix.neck] = at[ix.spine[2]].slerp(at[ix.head], 0.55);
        for side in 0..2 {
            let sg = if side == 0 { 1.0 } else { -1.0 };
            turn_all(at, &ix.arm[side][0], carry);
            at[ix.clavicle[side]] = (carry * at[ix.clavicle[side]]).normalize();
            // (the recording talks with both hands before its chest all the time: people let them sink, one and then the
            // other, and lift them to make a point)
            let rests = if s.src == "idle_talk" {
                // (one hand at a time, and down for longer than up: both forearms held out are a waiter's without the tray)
                let up = (0.5 + 0.5 * wave(1.0, 0.15 + 0.4 * side as f32)).powi(2);
                1.0 - up * (0.52 + 0.14 * wave(3.0, 0.5 * side as f32))
            } else if phone.is_some_and(|p| p != side) { 1.0 } else { free[side] };
            if rests > 0.0 {
                let mut h = Hang::of(st, side);
                h.ahead += 0.7f32.to_radians() * more * wave(1.0, 0.2 + 0.3 * side as f32);
                h.elbow += 1.2f32.to_radians() * more * wave(2.0, 0.7 + 0.4 * side as f32);
                let before: Vec<Quat> = at.to_vec();
                // (the arms hang down whichever way the chest leans)
                hang(at, ix, side, h, Quat::from_rotation_y(yaw_of(chest)));
                if rests < 1.0 {
                    for &b in ix.arm[side][0].iter().chain([&ix.clavicle[side]]) {
                        at[b] = before[b].slerp(at[b], rests).normalize();
                    }
                }
            }
            if kept.holds(st, side) {
                hold(at, ix, side, kept, st.coat, Quat::from_rotation_y(yaw_of(chest)));
            }
            if phone == Some(side) {
                at_the_ear(at, ix, side, chest, 0.02 * more * wave(2.0, 0.3));
            }
            // straight legs, the knees over the feet
            let points = st.foot(side).1 + st.turn;
            let knee = Quat::from_rotation_y(points * 0.75) * Quat::from_rotation_x(-0.06 * if sg == on.signum() { 0.2 } else { 1.0 });
            at[ix.thigh[side]] = knee;
            at[ix.calf[side]] = Quat::from_rotation_y(points * 0.9) * Quat::from_rotation_x(0.05);
            at[ix.foot[side]] = Quat::from_rotation_y(points);
            at[ix.ball[side]] = at[ix.foot[side]];
        }
        pel[f] = whole * Vec3::new(0.043 * st.loose() * on, 0.0, 0.0);
    }
}

/// A phone held to the ear: the elbow down in front, the forearm up, the palm to the cheek. `lift`: the elbow up (radians).
fn at_the_ear(at: &mut [Quat], ix: &Ix, side: usize, chest: Quat, lift: f32) {
    let l = lib();
    let sg = if side == 0 { 1.0 } else { -1.0 };
    let rest = |b: usize| Vec3::from(l.head.bones[b].rest);
    let shoulder = |at: &[Quat]| at[ix.spine[2]] * (rest(ix.clavicle[side]) - rest(ix.neck)) + at[ix.clavicle[side]] * (rest(ix.upper[side]) - rest(ix.clavicle[side]));
    at[ix.clavicle[side]] = (chest * Quat::from_rotation_z(sg * 0.10)).normalize();
    // from the shoulder to the wrist, which lies beside the jaw
    let ear = at[ix.neck] * (rest(ix.head) - rest(ix.neck)) + at[ix.head] * Vec3::new(sg * 0.115, -0.085, 0.07);
    let to = ear - shoulder(at);
    let (a, b) = ((rest(ix.lower[side]) - rest(ix.upper[side])).length(), (rest(ix.hand[side]) - rest(ix.lower[side])).length());
    let d = to.length().clamp((a - b).abs() + 0.02, a + b - 0.01);
    let along = to.normalize_or(Vec3::Y);
    let way = Vec3::new(sg * 0.35, -1.2 + lift, 0.7);
    let elbow = (way - along * way.dot(along)).normalize_or(Vec3::Z);
    let x = (a * a + d * d - b * b) / (2.0 * d);
    let bend = along * x + elbow * (a * a - x * x).max(0.0).sqrt();
    let (upper, lower) = (bend.normalize(), (along * d - bend).normalize());
    let cheek = Vec3::new(-sg, 0.1, 0.0);
    let hand = lay(sg, Vec3::new(-sg * 0.12, 0.93, -0.35).normalize(), cheek);
    at[ix.upper[side]] = lay_upper(sg, upper, (lower - upper * lower.dot(upper)).normalize_or(cheek));
    at[ix.lower[side]] = lay(sg, lower, cheek);
    at[ix.hand[side]] = hand;
    curl(at, ix, side, 1.3);
}

/// A curve round a cycle through (percent, value), smooth.
fn round(keys: &[(f32, f32)], x: f32) -> f32 {
    let x = x.rem_euclid(1.0) * 100.0;
    let n = keys.len();
    let i = keys.iter().rposition(|k| k.0 <= x).unwrap_or(n - 1);
    let key = |j: isize| {
        let (q, r) = (j.div_euclid(n as isize), j.rem_euclid(n as isize) as usize);
        (keys[r].0 + 100.0 * q as f32, keys[r].1)
    };
    let i = i as isize;
    let (a, b, c, d) = (key(i - 1), key(i), key(i + 1), key(i + 2));
    let t = (x - b.0) / (c.0 - b.0);
    // (Hermite with the slopes of the neighbours)
    let (m0, m1) = ((c.1 - a.1) / (c.0 - a.0) * (c.0 - b.0), (d.1 - b.1) / (d.0 - b.0) * (c.0 - b.0));
    let (t2, t3) = (t * t, t * t * t);
    b.1 * (2.0 * t3 - 3.0 * t2 + 1.0) + m0 * (t3 - 2.0 * t2 + t) + c.1 * (3.0 * t2 - 2.0 * t3) + m1 * (t3 - t2)
}

/// The joints of an ordinary walk over a cycle that begins as the heel comes down (degrees, as gait laboratories measure
/// them): the thigh ahead of the vertical, the bend of the knee, and the ankle, toes up.
const HIP: [(f32, f32); 11] = [(0.0, 29.0), (10.0, 24.0), (20.0, 15.0), (30.0, 5.0), (40.0, -4.0), (50.0, -11.0), (57.0, -9.0), (65.0, 3.0), (75.0, 21.0), (85.0, 31.0), (93.0, 31.0)];
const KNEE: [(f32, f32); 12] = [(0.0, 5.0), (7.0, 13.0), (14.0, 18.0), (22.0, 14.0), (32.0, 7.0), (41.0, 5.0), (50.0, 12.0), (57.0, 28.0), (65.0, 50.0), (72.0, 60.0), (81.0, 45.0), (92.0, 10.0)];
const ANKLE: [(f32, f32); 11] = [(0.0, 1.0), (6.0, -5.0), (13.0, -1.0), (28.0, 5.0), (43.0, 10.0), (52.0, 4.0), (59.0, -12.0), (64.0, -17.0), (73.0, -5.0), (83.0, 2.0), (92.0, 3.0)];

/// Somebody who walks: heel first, over a nearly straight leg, off the ball of the foot; the hips turn with the leg that
/// goes ahead, drop on the side of the leg that swings and move over the one that stands; the shoulders and arms go the
/// other way round, and the head stays where it is.
fn own_walk(w: &mut [Quat], pel: &mut [Vec3], n: usize, s: &Spec, st: &Style, arms: bool) {
    let l = lib();
    let ix = &l.ix;
    let nb = l.head.bones.len();
    let rest = |b: usize| Vec3::from(l.head.bones[b].rest);
    let (rx, ry) = (Quat::from_rotation_x, Quat::from_rotation_y);
    let rad = |yaw: f32, pitch: f32, roll: f32| Quat::from_euler(glam::EulerRot::YXZ, yaw.to_radians(), pitch.to_radians(), roll.to_radians());
    let formal = s.src == "walk_formal";
    // (a longer stride is a brisker walk)
    let brisk = ((s.stride - 1.1) / 0.12).clamp(-2.0, 1.5);
    let cycle = n - 1;
    let free = [0, 1].map(|side| if arms { hangs(w, n, nb, ix, side) } else { 1.0 });
    let mut hip_y = vec![0.0f32; n];
    for f in 0..n {
        // every gait begins with the middle of the left foot's step at a quarter of the cycle (`bake`); a foot is down for
        // 62 hundredths of it
        let mut u = (f as f32 / cycle as f32 - 0.25 + 0.31).rem_euclid(1.0);
        if s.reverse {
            u = (0.31 + 0.25 - f as f32 / cycle as f32).rem_euclid(1.0);
        }
        let at = &mut w[f * nb..(f + 1) * nb];
        let o_chest = at[ix.spine[2]];
        // once a cycle: +1 as the left heel comes down; twice: +1 at each heel
        let one = (TAU * (u - 0.02)).cos();
        let stand = (TAU * (u - 0.06)).sin();
        // (each hip drops as the other leg takes the weight, and is level again soon after)
        let drop = (TAU * (u - 0.02)).sin() + 0.35 * (TAU * 3.0 * (u - 0.02)).sin();
        let pelvis = rad(-4.5 * one, 2.0 + 1.0 * brisk, 3.6 * drop);
        let up = 2.5 + 0.8 * brisk - if formal { 2.0 } else { 0.0 } + 1.2 * st.quirk[2];
        let chest = rad(4.0 * one, up, -1.0 * drop);
        back(at, ix, pelvis, chest);
        at[ix.head] = rad(0.6 * one, 1.5 + 0.5 * (2.0 * TAU * u).cos(), 0.0);
        at[ix.neck] = at[ix.spine[2]].slerp(at[ix.head], 0.55);
        let carry = chest * o_chest.inverse();
        for side in 0..2 {
            let sg = if side == 0 { 1.0 } else { -1.0 };
            let v = u + 0.5 * side as f32;
            let (hip, knee, ankle) = (round(&HIP, v), round(&KNEE, v), round(&ANKLE, v));
            let (thigh, shin) = (hip, hip - knee);
            let sole = shin + ankle;
            // the toes stay flat on the ground while the heel comes up
            let x = v.rem_euclid(1.0);
            let bent = (-sole).clamp(0.0, 34.0) * smooth01((x - 0.36) / 0.08) * (1.0 - smooth01((x - 0.6) / 0.1));
            let out = sg * (6.0 + 2.5 * st.quirk[1] + 5.0 * st.heavy + 3.0 * st.elder - 3.0 * st.female).to_radians();
            let toe = ry(out);
            at[ix.thigh[side]] = ry(out * 0.5) * rx(-thigh.to_radians());
            at[ix.calf[side]] = ry(out * 0.7) * rx(-shin.to_radians());
            at[ix.foot[side]] = toe * rx(-sole.to_radians());
            at[ix.ball[side]] = toe * rx(-(sole + bent).to_radians());
            turn_all(at, &ix.arm[side][0], carry);
            at[ix.clavicle[side]] = (carry * at[ix.clavicle[side]]).normalize();
            if free[side] > 0.5 {
                // the arm goes with the other leg; the elbow gives as it comes to the front
                let ahead = -(TAU * (v - 0.015)).cos();
                let mut h = Hang::of(st, side);
                let big = 1.0 + 0.12 * brisk - if formal { 0.25 } else { 0.0 };
                h.ahead = (-4.0 + 17.0 * big * ahead + 3.0 * st.elder).to_radians();
                h.elbow = h.elbow * 0.9 + (3.0 + 2.0 * brisk.max(0.0) + 10.0 * big * (0.5 + 0.5 * -(TAU * (v - 0.06)).cos())).to_radians();
                h.turned *= 0.85;
                h.across *= 0.4;
                hang(at, ix, side, h, ry(yaw_of(chest) * 0.5));
            }
        }
        // the hips are as high as the leg that stands holds them
        let need = |side: usize| {
            let at = &w[f * nb..(f + 1) * nb];
            let hip = at[ix.pelvis] * (rest(ix.thigh[side]) - rest(ix.pelvis));
            let ankle = hip + at[ix.thigh[side]] * (rest(ix.calf[side]) - rest(ix.thigh[side])) + at[ix.calf[side]] * (rest(ix.foot[side]) - rest(ix.calf[side]));
            let (a, b) = (rest(ix.foot[side]), rest(ix.ball[side]));
            let low = [at[ix.foot[side]] * Vec3::new(0.0, -a.y, -0.05), at[ix.foot[side]] * Vec3::new(0.0, -a.y, b.z - a.z), at[ix.foot[side]] * (b - a) + at[ix.ball[side]] * Vec3::new(0.0, -b.y, 0.08)];
            -(ankle.y + low.iter().map(|q| q.y).fold(f32::MAX, f32::min))
        };
        hip_y[f] = need(0).max(need(1));
        pel[f] = Vec3::new(0.026 * stand, 0.0, 0.004 * (2.0 * TAU * (u - 0.1)).cos());
    }
    // (where one leg takes over from the other there is a corner: smoothed round the cycle)
    for _ in 0..3 {
        let was = hip_y.clone();
        for f in 0..n {
            hip_y[f] = (was[(f + cycle - 1) % cycle] + 2.0 * was[f % cycle] + was[(f + 1) % cycle]) * 0.25;
        }
    }
    for f in 0..n {
        pel[f].y = (hip_y[f] - rest(ix.pelvis).y) / l.head.leg;
    }
}

/// The recordings are of a fighter: back bent, head down and forward, side on. What they do is kept, and the back and
/// the neck are straightened by as much as they are bent when nothing is done.
fn upright(w: &mut [Quat], n: usize) {
    static BENT: OnceLock<Vec<Quat>> = OnceLock::new();
    let l = lib();
    let ix = &l.ix;
    let nb = l.head.bones.len();
    let bent = BENT.get_or_init(|| {
        let i = raw(l.head.clips.iter().find(|c| c.name == "idle").unwrap());
        let mut at = vec![Quat::IDENTITY; nb];
        for (b, bone) in l.head.bones.iter().enumerate() {
            at[b] = if bone.parent >= 0 { at[bone.parent as usize] * i.rot[b] } else { i.rot[b] };
        }
        at
    });
    // (only the bending: which way the body faces is put right later)
    let straight = |b: usize, left: f32| {
        let q = bent[b];
        let yaw = Quat::from_rotation_y(yaw_of(q));
        let lean = q * yaw.inverse();
        (yaw * scale_turn((yaw.inverse() * lean * yaw).normalize(), left - 1.0) * yaw.inverse()).normalize()
    };
    let (chest, turns) = (straight(ix.spine[2], 0.15), [(ix.pelvis, 0.3), (ix.spine[0], 0.2), (ix.spine[1], 0.2), (ix.spine[2], 0.15), (ix.neck, 0.15), (ix.head, 0.1)].map(|(b, k)| (b, straight(b, k))));
    for f in 0..n {
        let at = &mut w[f * nb..(f + 1) * nb];
        for (b, d) in turns {
            at[b] = (d * at[b]).normalize();
        }
        for side in 0..2 {
            at[ix.clavicle[side]] = (chest * at[ix.clavicle[side]]).normalize();
            turn_all(at, &ix.arm[side][0], chest.slerp(Quat::IDENTITY, 0.5));
        }
    }
}

/// Fit one clip to one person.
fn bake(p: &Person, s: &Spec) -> Frames {
    let l = lib();
    let ix = &l.ix;
    let nb = l.head.bones.len();
    let c = source(s);
    let src = raw(c);
    let st = &p.style;
    let lib_rest = |b: usize| Vec3::from(l.head.bones[b].rest);
    let gait = s.legs == Legs::Gait;
    let stand = s.legs == Legs::Stand;

    // ---- which recorded frame each frame shows
    let cycle = c.frames - 1;
    let (n, pick): (usize, Box<dyn Fn(usize) -> usize>) = if gait {
        // every gait starts at the same moment (the left foot's stance is centred on a quarter of the cycle), so blended
        // gaits keep step whatever they were recorded from
        let mid = c.contacts[0].iter().map(|x| (x[1] - x[0], (x[0] + x[1]) / 2)).max().map_or(cycle / 4, |x| x.1);
        let q = cycle / 4;
        if s.reverse { (c.frames, Box::new(move |f| (4 * cycle + q + mid - f - cycle * 2) % cycle)) } else { (c.frames, Box::new(move |f| (f + mid + cycle - q) % cycle)) }
    } else if let Some((a, _)) = s.trim {
        (s.trim.unwrap().1 - a + 1, Box::new(move |f| f + a))
    } else {
        match s.extra {
            Extra::Turn(_) => (28, Box::new(move |f| f * 2 % cycle)),
            Extra::Look | Extra::Shift => (91, Box::new(|_| 0)),
            _ if s.name == "idle" => (97, Box::new(|_| 0)),
            Extra::None => (c.frames, Box::new(|f| f)),
        }
    };
    let on_ground = |foot: usize, f: usize| -> bool {
        let g = pick(f);
        c.contacts[foot].iter().any(|x| (x[0]..=x[1]).contains(&g) || (c.looping && (x[0]..=x[1]).contains(&(g + cycle))))
    };

    // ---- the recording's model-space turns
    let mut w = vec![Quat::IDENTITY; n * nb];
    let mut pel: Vec<Vec3> = Vec::with_capacity(n);
    let calm = (s.calm > 0.0).then(|| raw(l.head.clips.iter().find(|c| c.name == "idle").unwrap()));
    for f in 0..n {
        let g = pick(f).min(src.frames - 1);
        let mut off = src.pelvis[g];
        for (b, bone) in l.head.bones.iter().enumerate() {
            let mut q = src.rot[g * nb + b];
            if let Some(i) = &calm {
                q = q.slerp(i.rot[b], s.calm);
            }
            w[f * nb + b] = if bone.parent >= 0 { (w[f * nb + bone.parent as usize] * q).normalize() } else { q };
        }
        if let Some(i) = &calm {
            off = off.lerp(i.pelvis[0], s.calm);
        }
        pel.push(off);
    }
    // how an ordinary person stands and walks, in place of the recording's fighter
    let made = Made::of(s);
    match made {
        Made::Walk { arms } => own_walk(&mut w, &mut pel, n, s, st, arms),
        Made::Stand { arms } => own_stand(&mut w, &mut pel, n, s, st, arms),
        Made::Upright => upright(&mut w, n),
        Made::No => {}
    }
    // where the recording's feet are (its own proportions), for the paths the feet follow
    let mut foot_path = [vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]];
    let mut foot_low = [vec![0.0f32; n], vec![0.0f32; n]];
    for f in 0..n {
        let at = &w[f * nb..(f + 1) * nb];
        let o = lib_rest(ix.pelvis) + pel[f] * l.head.leg;
        for side in 0..2 {
            let hip = o + at[ix.pelvis] * (lib_rest(ix.thigh[side]) - lib_rest(ix.pelvis));
            let knee = hip + at[ix.thigh[side]] * (lib_rest(ix.calf[side]) - lib_rest(ix.thigh[side]));
            let ankle = knee + at[ix.calf[side]] * (lib_rest(ix.foot[side]) - lib_rest(ix.calf[side]));
            let (a, b) = (lib_rest(ix.foot[side]), lib_rest(ix.ball[side]));
            let ball = ankle + at[ix.foot[side]] * (b - a);
            let low = [
                ankle + at[ix.foot[side]] * Vec3::new(0.0, -a.y, -0.05),
                ball + at[ix.foot[side]] * Vec3::new(0.0, -b.y, 0.0),
                ball + at[ix.ball[side]] * Vec3::new(0.0, -b.y, 0.08),
            ]
            .iter()
            .fold(f32::MAX, |m, q| m.min(q.y));
            foot_path[side][f] = ankle;
            foot_low[side][f] = low;
        }
    }

    // ---- the way this person does it
    // arms swing more or less about their middle, and hang a little closer than the library's
    let relaxed = matches!(s.legs, Legs::Gait | Legs::Stand) && !matches!(s.name, "zombie_walk" | "push" | "walk_carry");
    let swing = s.arms * if relaxed { st.arms() } else { 1.0 };
    if gait && (swing - 1.0).abs() > 0.01 {
        for side in 0..2 {
            for (part, b, par) in [(0, ix.upper[side], ix.spine[2]), (1, ix.lower[side], ix.upper[side])] {
                let local: Vec<Quat> = (0..n).map(|f| w[f * nb + par].inverse() * w[f * nb + b]).collect();
                let m = mean(local[..n - 1].iter().copied());
                for f in 0..n {
                    let new = m * scale_turn(m.inverse() * local[f], swing);
                    let turn = w[f * nb + par] * new * w[f * nb + b].inverse();
                    turn_all(&mut w[f * nb..(f + 1) * nb], &ix.arm[side][part], turn);
                }
            }
        }
    }
    // a runner's hands: the library's are half clenched, the elbows out
    let (inward, hang, loose) = if relaxed && gait && made == Made::No { (0.5, 0.0, 0.45) } else { (0.0, 0.0, 0.0) };
    if inward > 0.0 {
        for f in 0..n {
            let at = &mut w[f * nb..(f + 1) * nb];
            for side in 0..2 {
                let sg = if side == 0 { 1.0 } else { -1.0 };
                for (part, a, b, out_x, fwd) in [(0, ix.upper[side], ix.lower[side], 0.13, 0.02), (1, ix.lower[side], ix.hand[side], 0.05, 0.2)] {
                    let rest = (lib_rest(b) - lib_rest(a)).normalize();
                    let v = at[a] * rest;
                    if v.y > -0.2 {
                        continue;
                    }
                    let goal = Vec3::new(v.x + (out_x * sg - v.x) * inward, v.y, v.z + (fwd - v.z) * hang).normalize();
                    turn_all(at, &ix.arm[side][part], ik::arc(v, goal));
                }
                let hand = at[ix.hand[side]];
                let local: Vec<Quat> = ix.arm[side][2].iter().map(|&b| at[l.head.bones[b].parent as usize].inverse() * at[b]).collect();
                for (&b, q) in ix.arm[side][2].iter().zip(local) {
                    if b != ix.hand[side] {
                        at[b] = (at[l.head.bones[b].parent as usize] * q.slerp(Quat::IDENTITY, loose)).normalize();
                    }
                }
                at[ix.hand[side]] = hand;
            }
        }
    }
    // a slow run is not a sprint in slow motion: the chest twists less, and stays more upright (the recording's runs bent
    // over by thirty degrees and more, whatever the speed)
    if gait && matches!(s.src, "run" | "sprint") {
        let k = (s.arms * 0.95).clamp(0.5, 1.0);
        let bent = (mean((0..n - 1).map(|f| w[f * nb + ix.spine[2]])) * Vec3::Y).z.clamp(-1.0, 1.0).asin();
        let goal = if s.reverse { 0.0 } else { (4.0 + 11.0 * s.stride).to_radians() };
        let up = Quat::from_rotation_x((goal - bent).min(0.0));
        let up_hips = Quat::from_rotation_x((goal - bent).min(0.0) * 0.5);
        let above = |b: usize| -> Vec<usize> {
            let mut v = vec![b];
            for (i, x) in l.head.bones.iter().enumerate() {
                if x.parent >= 0 && v.contains(&(x.parent as usize)) {
                    v.push(i);
                }
            }
            v
        };
        let head = [above(ix.neck), above(ix.spine[2])];
        let m = mean((0..n - 1).map(|f| w[f * nb + ix.spine[2]]));
        for f in 0..n {
            let at = &mut w[f * nb..(f + 1) * nb];
            let old = at[ix.spine[2]];
            let d = (up * m * scale_turn(m.inverse() * old, k) * old.inverse()).normalize();
            let keep = at[ix.head];
            turn_all(at, &head[1], d);
            at[ix.spine[1]] = scale_turn(d, 0.66) * at[ix.spine[1]];
            at[ix.spine[0]] = scale_turn(d, 0.33) * at[ix.spine[0]];
            at[ix.pelvis] = (up_hips * at[ix.pelvis]).normalize();
            // (the hands stay about where they were: not before the face)
            for side in 0..2 {
                turn_all(at, &ix.arm[side][0], Quat::from_rotation_x((bent - goal).max(0.0) * 0.6));
            }
            // (the eyes stay on the way ahead)
            at[ix.neck] = scale_turn(d, 0.5).inverse() * at[ix.neck];
            at[ix.head] = keep;
        }
    }
    // the pelvis: more or less sway, turned into the direction of travel; the chest stays where it was and the lower
    // spine takes up the difference
    let sway = if gait { st.sway() * if s.dir != 0.0 { 0.8 } else { 1.0 } } else { 1.0 };
    let pel_mean = mean((0..n).map(|f| w[f * nb + ix.pelvis]));
    let chest_yaw = yaw_of(mean((0..n).map(|f| w[f * nb + ix.spine[2]])));
    let pel_yaw = yaw_of(pel_mean);
    let hips = -s.hips.to_radians();
    let dx_mean = pel.iter().map(|x| x.x).sum::<f32>() / n as f32;
    let y_mean = pel.iter().map(|x| x.y).sum::<f32>() / n as f32;
    let rest_y = p.rest[ix.pelvis].y;
    let stoop = st.stoop * if matches!(s.legs, Legs::Gait | Legs::Stand) { 1.0 } else { 0.5 };
    for f in 0..n {
        let u = f as f32 / (n - 1) as f32;
        let at = &mut w[f * nb..(f + 1) * nb];
        let old = at[ix.pelvis];
        let mut new = if sway != 1.0 { pel_mean * scale_turn(pel_mean.inverse() * old, sway) } else { old };
        let mut twist_all = 0.0;
        if stand && made == Made::Upright {
            // (the library stands side on, like a boxer: face front)
            new = Quat::from_rotation_y(-pel_yaw * 0.8) * new;
            twist_all = -chest_yaw * 0.8;
        }
        new = Quat::from_rotation_y(hips) * new;
        match s.extra {
            Extra::Look => {
                // left, a while, right, a while, back
                let k = |a: f32, b: f32| smooth01((u - a) / 0.09) * (1.0 - smooth01((u - b) / 0.09));
                let look = 0.75 * k(0.08, 0.36) - 0.65 * k(0.48, 0.8);
                for (b, share) in [(ix.spine[1], 0.1), (ix.spine[2], 0.25), (ix.neck, 0.6), (ix.head, 1.0)] {
                    at[b] = Quat::from_rotation_y(look * share) * at[b];
                }
            }
            _ => {}
        }
        // (over a whole standing clip the body turns to the front with everything on it)
        if twist_all != 0.0 {
            let t = Quat::from_rotation_y(twist_all);
            let legs = [ix.thigh, ix.calf, ix.foot, ix.ball].concat();
            // the head already looked ahead: it keeps its own direction
            let head = Quat::from_rotation_y(-twist_all);
            for b in 0..nb {
                if b != ix.pelvis && !legs.contains(&b) {
                    at[b] = t * at[b];
                }
            }
            at[ix.head] = head * at[ix.head];
            at[ix.neck] = Quat::from_rotation_y(-twist_all * 0.5) * at[ix.neck];
        }
        let d = (new * old.inverse()).normalize();
        let up_d = if stand && made == Made::Upright { (new * (Quat::from_rotation_y(twist_all) * old).inverse()).normalize() } else { d };
        at[ix.pelvis] = new.normalize();
        at[ix.spine[0]] = (scale_turn(up_d, 0.67) * at[ix.spine[0]]).normalize();
        at[ix.spine[1]] = (scale_turn(up_d, 0.33) * at[ix.spine[1]]).normalize();
        let leg_turn = if gait { Quat::from_rotation_y(hips) } else { d };
        for side in 0..2 {
            for b in [ix.thigh[side], ix.calf[side]] {
                at[b] = (leg_turn * at[b]).normalize();
            }
            if gait {
                for b in [ix.foot[side], ix.ball[side]] {
                    at[b] = (leg_turn * at[b]).normalize();
                }
            }
        }
        // a stoop: bent forward at the spine, the head lifted again, the arms hanging down from it
        if stoop > 0.01 {
            let a = 0.24 * stoop;
            let bend = |x: f32| Quat::from_rotation_x(x);
            at[ix.spine[0]] = bend(a * 0.3) * at[ix.spine[0]];
            at[ix.spine[1]] = bend(a * 0.65) * at[ix.spine[1]];
            at[ix.spine[2]] = bend(a) * at[ix.spine[2]];
            at[ix.neck] = bend(a * 0.9) * at[ix.neck];
            at[ix.head] = bend(a * 0.15) * at[ix.head];
            for side in 0..2 {
                at[ix.clavicle[side]] = bend(a) * at[ix.clavicle[side]];
                turn_all(at, &ix.arm[side][0], bend(a * 0.25));
            }
        }
        let q = &mut pel[f];
        if gait {
            q.x = dx_mean + (q.x - dx_mean) * sway;
            q.y = (if s.bob < 0.99 { y_mean + (1.0 - s.bob) * 0.03 } else { y_mean }) + (q.y - y_mean) * s.bob;
            if hips != 0.0 {
                *q = Quat::from_rotation_y(hips) * *q;
            }
        }
        q.y -= 0.02 * st.elder * if matches!(s.legs, Legs::Gait | Legs::Stand) { 1.0 } else { 0.0 };
    }

    // ---- on to this body: turns with the rest directions lined up, and the pelvis' place
    let mut out: Vec<Quat> = (0..n * nb).map(|i| (w[i] * p.align[i % nb]).normalize()).collect();
    let mut place: Vec<Vec3> = pel.iter().map(|o| p.rest[ix.pelvis] + *o * p.leg).collect();
    if s.legs == Legs::Water {
        // the clip's origin is the surface; a floating body's feet are 1.45 m below it (player.rs, `swim_depth`)
        for (f, q) in place.iter_mut().enumerate() {
            q.y = 1.45 + (lib_rest(ix.pelvis).y + pel[f].y * l.head.leg) * p.k;
        }
    }
    // a seat is as high for a short person as for a tall one
    let mut seat = vec![0.0f32; n];
    if s.legs == Legs::Seat {
        for f in 0..n {
            let sit = smooth01((-pel[f].y - 0.1) / 0.3);
            let abs = lib_rest(ix.pelvis).y + pel[f].y * l.head.leg;
            let want = abs + (p.k - 1.0) * 0.09;
            let y = place[f].y + (want - place[f].y) * sit;
            seat[f] = y - place[f].y;
            place[f].y = y;
        }
    }
    if s.legs == Legs::Free {
        // lying down on a bigger body
        let sl = p.slices[slice_at(rest_y, p.slice_h)];
        let more = ((sl.z1 - sl.z0) * 0.5 - 0.11 * p.k).max(0.0);
        for q in place.iter_mut() {
            q.y += more * smooth01(1.0 - (q.y / rest_y - 0.1) / 0.5);
        }
    }

    // ---- the feet
    let along = Quat::from_rotation_y(-(if s.reverse { wrap(s.dir.to_radians() - PI) } else { s.dir.to_radians() }));
    let across = Quat::from_rotation_y(hips);
    let stride = s.stride * if gait { st.stride() } else { 1.0 };
    let lift = s.lift * if gait { st.lift() } else { 1.0 };
    let hip_x = |side: usize| p.rest[ix.thigh[side]].x;
    let mut ankles = [vec![Vec3::ZERO; n], vec![Vec3::ZERO; n]];
    let dt = p.duration(s) / (n - 1) as f32;
    let go = p.distance(s) / p.duration(s).max(1e-3);
    // travel in model space: ahead turned by the direction
    let travel = Quat::from_rotation_y(-s.dir.to_radians()) * Vec3::Z * go;
    for side in 0..2 {
        let sg = if side == 0 { 1.0 } else { -1.0 };
        let lib_hip = lib_rest(ix.thigh[side]).x;
        // (standing clips: where this foot is on average, and which way it points)
        let usual = foot_path[side].iter().sum::<Vec3>() / n as f32;
        let points = yaw_of(mean((0..n).map(|f| w[f * nb + ix.foot[side]])));
        for f in 0..n {
            let q = foot_path[side][f];
            let mut turn = Quat::IDENTITY;
            let flat = if gait {
                let wide = (q.x - lib_hip) * p.k * 0.6 + hip_x(side) * st.width() * if s.dir != 0.0 { 1.25 } else { 1.0 };
                across * Vec3::new(wide, 0.0, 0.0) + along * Vec3::new(0.0, 0.0, q.z * p.k * stride)
            } else if stand {
                let (spot, yaw) = st.foot(side);
                let whole = if matches!(made, Made::Stand { .. }) { st.turn } else { 0.0 };
                turn = Quat::from_rotation_y(yaw + whole - points);
                Quat::from_rotation_y(whole) * Vec3::new(hip_x(side) * spot.x, 0.0, spot.y * p.leg) + Vec3::new(q.x - usual.x, 0.0, q.z - usual.z) * p.k
            } else {
                Vec3::new(q.x, 0.0, q.z) * p.k + Vec3::X * sg * (hip_x(side).abs() - lib_hip.abs() * p.k)
            };
            let (fb, bb) = (f * nb + ix.foot[side], f * nb + ix.ball[side]);
            if gait && lift < 0.99 {
                // (a foot swung less high also tips less)
                let low = smooth01(foot_low[side][f] / 0.08);
                let level = Quat::from_rotation_y(yaw_of(out[fb]));
                let t = (1.0 - lift) * 0.55 * low;
                let nf = out[fb].slerp(level, t);
                out[bb] = (nf * out[fb].inverse() * out[bb]).normalize();
                out[fb] = nf;
            }
            if turn != Quat::IDENTITY {
                out[fb] = turn * out[fb];
                out[bb] = turn * out[bb];
            }
            let mut flat = flat;
            let mut up = foot_low[side][f];
            if let Extra::Turn(deg) = s.extra {
                // one foot, then the other: planted while the body turns over it, then stepping round
                let u = (f as f32 / (n - 1) as f32 + 0.5 * side as f32).fract();
                let total = deg.to_radians();
                const PLANT: f32 = 0.62;
                let a = if u < PLANT { total * (0.5 * PLANT - u) } else { total * PLANT * (smooth01((u - PLANT) / (1.0 - PLANT)) - 0.5) };
                let r = Quat::from_rotation_y(a);
                // (the body turns about the middle of the stance, under the pelvis)
                let c = Vec3::new(place[f].x, 0.0, place[f].z);
                flat = c + r * (flat - c);
                out[fb] = r * out[fb];
                out[bb] = r * out[bb];
                let knee = Quat::from_rotation_y(a * 0.6);
                for b in [ix.thigh[side], ix.calf[side]] {
                    out[f * nb + b] = knee * out[f * nb + b];
                }
                up = if u < PLANT { 0.0 } else { 0.055 * (PI * (u - PLANT) / (1.0 - PLANT)).sin() };
            }
            if gait && !on_ground(side, f) {
                // a swinging foot clears the ground
                let m = n - 1;
                let since = (1..m).find(|d| on_ground(side, (f + m - d) % m)).unwrap_or(m);
                let until = (1..m).find(|d| on_ground(side, (f + d) % m)).unwrap_or(m);
                up = up.max(0.036 * (PI * since as f32 / (since + until) as f32).sin().sqrt());
            }
            let sole = p.sole(side, out[fb], out[bb]);
            let low = sole.iter().fold(f32::MAX, |m, q| m.min(q.y));
            // how high the lowest part of the sole is: the recording's, with its last centimetre taken as the ground
            let h = (up * ((up - 0.004) / 0.03).clamp(0.0, 1.0)) * p.k * lift + seat[f].max(0.0);
            ankles[side][f] = flat + Vec3::Y * (h - low);
        }
        // a planted foot goes back exactly as fast as the body goes forward: what is left over is made up in the air
        if gait && go > 0.0 {
            let m = n - 1;
            let mut done = vec![false; m];
            for start in 0..m {
                if !on_ground(side, start) || on_ground(side, (start + m - 1) % m) || done[start] {
                    continue;
                }
                let mut fix = vec![Vec3::ZERO];
                let mut f = start;
                done[f] = true;
                while on_ground(side, (f + 1) % m) && fix.len() < m {
                    let g = (f + 1) % m;
                    let a = p.sole(side, out[f * nb + ix.foot[side]], out[f * nb + ix.ball[side]]);
                    let b = p.sole(side, out[g * nb + ix.foot[side]], out[g * nb + ix.ball[side]]);
                    let j = (0..3).min_by(|x, y| a[*x].y.total_cmp(&a[*y].y)).unwrap_or(0);
                    let slip = (ankles[side][g] + b[j]) - (ankles[side][f] + a[j]) + travel * dt;
                    let last = *fix.last().unwrap();
                    fix.push(last - Vec3::new(slip.x, 0.0, slip.z));
                    f = g;
                    done[f] = true;
                }
                let k = fix.len();
                let mid = fix.iter().sum::<Vec3>() / k as f32;
                for (i, x) in fix.iter().enumerate() {
                    ankles[side][(start + i) % m] += *x - mid;
                }
                // (to the next time this foot comes down)
                let mut air = 0;
                while air < m && !on_ground(side, (start + k + air) % m) {
                    air += 1;
                }
                let next_first = if (0..m).filter(|&x| on_ground(side, x) && !on_ground(side, (x + m - 1) % m)).count() == 1 { fix[0] - mid } else { Vec3::ZERO };
                for i in 0..air {
                    let t = smooth01((i + 1) as f32 / (air + 1) as f32);
                    ankles[side][(start + k + i) % m] += (fix[k - 1] - mid).lerp(next_first, t);
                }
            }
            ankles[side][m] = ankles[side][0];
        }
    }

    // ---- legs reach their feet: first the body comes down where a planted leg would be too short, then two-bone IK
    let fk_only = |side: usize, f: usize| matches!(s.legs, Legs::Water) || (s.legs == Legs::Free && foot_path[side][f].y > lib_rest(ix.foot[side]).y);
    if matches!(s.legs, Legs::Gait | Legs::Stand | Legs::Ground) {
        let l2 = |side: usize| (p.rest[ix.calf[side]] - p.rest[ix.thigh[side]]).length() + (p.rest[ix.foot[side]] - p.rest[ix.calf[side]]).length();
        let room = |place: &[Vec3], side: usize, f: usize, k: f32| {
            let hip = place[f] + out[f * nb + ix.pelvis] * (p.rest[ix.thigh[side]] - p.rest[ix.pelvis]);
            let v = ankles[side][f] - hip;
            let len = l2(side) * k;
            v.y + (len * len - v.x * v.x - v.z * v.z).max(0.0).sqrt()
        };
        if stand {
            // the library stands with its knees bent, ready to spring: people stand on straight legs
            let up = (0..n).map(|f| room(&place, 0, f, 0.991).min(room(&place, 1, f, 0.991))).fold(f32::MAX, f32::min).clamp(0.0, 0.1 * p.k) * (1.0 - 0.35 * st.elder);
            place.iter_mut().for_each(|q| q.y += up);
        }
        if gait && s.src.starts_with("walk") {
            // shorter steps (slow, old, heavy, in a robe) leave the leg that stands straighter, not the seat as low as for long
            // ones: with bare legs they walked half sitting. Each frame as far as its standing leg allows, evened out
            let m = n - 1;
            // (and the body a little further back over them: the leg behind was straight when the one ahead still had its knee bent)
            if s.dir == 0.0 && !s.reverse {
                place.iter_mut().for_each(|q| q.z -= 0.065 * p.k);
            }
            let spare: Vec<f32> = (0..m).map(|f| (0..2).filter(|&side| on_ground(side, f)).map(|side| room(&place, side, f, 0.989)).fold(f32::MAX, f32::min)).map(|x| if x < f32::MAX { x.clamp(0.0, 0.08 * p.k) } else { 0.08 * p.k }).collect();
            let least = spare.iter().fold(f32::MAX, |a, b| a.min(*b));
            let mut up: Vec<f32> = spare.iter().map(|x| least + (x - least).min(0.045 * p.k)).collect();
            for _ in 0..m / 6 {
                let o = up.clone();
                (0..m).for_each(|f| up[f] = o[f].min((o[(f + m - 1) % m] + o[f] * 2.0 + o[(f + 1) % m]) * 0.25));
            }
            (0..n).for_each(|f| place[f].y += up[f % m] * (1.0 - 0.15 * st.elder));
        }
        if gait && s.src == "run" {
            // the recording's runner goes low for its long strides: with shorter ones the knees need not bend so far
            let planted = |side: usize, f: usize| on_ground(side, f).then(|| room(&place, side, f, 0.955));
            let up = (0..n).flat_map(|f| [planted(0, f), planted(1, f)]).flatten().fold(f32::MAX, f32::min);
            if up < f32::MAX {
                place.iter_mut().for_each(|q| q.y += up.clamp(0.0, 0.09 * p.k));
            }
        }
        let need: Vec<f32> = (0..n)
            .map(|f| {
                (0..2)
                    .filter(|&side| foot_low[side][f] < 0.03)
                    .map(|side| room(&place, side, f, 0.997).min(0.0))
                    .fold(0.0f32, f32::min)
            })
            .collect();
        if need.iter().any(|x| *x < 0.0) {
            // widened and smoothed over the neighbouring frames (round the loop), so the body does not twitch
            let m = n - 1;
            let at = |v: &[f32], f: isize| if c.looping || s.extra != Extra::None { v[f.rem_euclid(m as isize) as usize] } else { v[f.clamp(0, m as isize) as usize] };
            let wide: Vec<f32> = (0..n as isize).map(|f| (-2..=2).map(|d| at(&need, f + d)).fold(0.0, f32::min)).collect();
            let soft: Vec<f32> = (0..n as isize).map(|f| (-2..=2).map(|d| at(&wide, f + d)).sum::<f32>() / 5.0).collect();
            for f in 0..n {
                place[f].y += soft[f];
            }
        }
    }
    // knees, seat, back and head rest on the ground, not in it
    if matches!(s.legs, Legs::Ground | Legs::Free) {
        let l = &p.slices;
        let at_y = |b: usize| l[slice_at(p.rest[b].y, p.slice_h)];
        let half = |b: usize| { let sl = at_y(b); (sl.z1 - sl.z0) * 0.5 };
        let (seat, back) = (half(ix.pelvis) * 0.85, half(ix.spine[2]) * 0.85);
        let sunk: Vec<f32> = (0..n)
            .map(|f| {
                let at = &out[f * nb..(f + 1) * nb];
                let mut low = 0.0f32;
                for side in 0..2 {
                    let hip = place[f] + at[ix.pelvis] * (p.rest[ix.thigh[side]] - p.rest[ix.pelvis]);
                    low = low.min((hip + at[ix.thigh[side]] * (p.rest[ix.calf[side]] - p.rest[ix.thigh[side]])).y - 0.058 * p.k);
                }
                if s.legs == Legs::Free {
                    let mut o = place[f];
                    low = low.min(o.y - seat);
                    for (a, b, r) in [(ix.pelvis, ix.spine[0], seat), (ix.spine[0], ix.spine[1], back), (ix.spine[1], ix.spine[2], back), (ix.spine[2], ix.neck, 0.06 * p.k), (ix.neck, ix.head, 0.08 * p.k)] {
                        o += at[a] * (p.rest[b] - p.rest[a]);
                        low = low.min(o.y - r);
                    }
                }
                -low
            })
            .collect();
        if sunk.iter().any(|x| *x > 0.0) {
            let at = |v: &[f32], f: isize| v[f.clamp(0, n as isize - 1) as usize];
            let wide: Vec<f32> = (0..n as isize).map(|f| (-2..=2).map(|d| at(&sunk, f + d)).fold(0.0, f32::max)).collect();
            for f in 0..n as isize {
                place[f as usize].y += (-2..=2).map(|d| at(&wide, f + d)).sum::<f32>() / 5.0;
            }
        }
    }
    for f in 0..n {
        for side in 0..2 {
            let at = &mut out[f * nb..(f + 1) * nb];
            let hip = place[f] + at[ix.pelvis] * (p.rest[ix.thigh[side]] - p.rest[ix.pelvis]);
            let knee = hip + at[ix.thigh[side]] * (p.rest[ix.calf[side]] - p.rest[ix.thigh[side]]);
            let ankle = knee + at[ix.calf[side]] * (p.rest[ix.foot[side]] - p.rest[ix.calf[side]]);
            let goal = if fk_only(side, f) {
                if s.legs == Legs::Water {
                    continue;
                }
                let sole = p.sole(side, at[ix.foot[side]], at[ix.ball[side]]);
                let low = sole.iter().fold(f32::MAX, |m, q| m.min(q.y)) + ankle.y;
                if low >= 0.0 {
                    continue;
                }
                ankle - Vec3::Y * low
            } else {
                ankles[side][f]
            };
            let ahead = at[ix.thigh[side]] * Vec3::Z;
            let bend = knee - (hip + ankle) * 0.5;
            let pole = knee + (bend.normalize_or_zero() + ahead * 0.35).normalize_or(ahead) * p.leg;
            let (root, mid) = ik::two_bone_points(hip, knee, ankle, goal, Some(pole), 0.01 * p.leg);
            at[ix.thigh[side]] = (root * at[ix.thigh[side]]).normalize();
            at[ix.calf[side]] = (root * mid * at[ix.calf[side]]).normalize();
        }
    }

    let kept = if matches!(made, Made::Stand { .. }) { s.kept(st) } else { s.hold };
    // how an arm that goes round the belly does it on this body: where its elbow points, how much further ahead its hand is
    let mut ways: [Option<(Vec3, f32, f32)>; 2] = [None; 2];
    // ---- hands: at the head where the clip holds something there, and never inside the body
    for f in 0..n {
        let at = &mut out[f * nb..(f + 1) * nb];
        let chain = |at: &[Quat], from: Vec3, list: &[(usize, usize)]| list.iter().fold(from, |o, &(a, b)| o + at[a] * (p.rest[b] - p.rest[a]));
        let neck = chain(at, place[f], &[(ix.pelvis, ix.spine[0]), (ix.spine[0], ix.spine[1]), (ix.spine[1], ix.spine[2]), (ix.spine[2], ix.neck), (ix.neck, ix.head)]);
        let chest = chain(at, place[f], &[(ix.pelvis, ix.spine[0]), (ix.spine[0], ix.spine[1]), (ix.spine[1], ix.spine[2])]);
        let up = at[ix.spine[1]] * Vec3::Y;
        let upright = smooth01((up.y - 0.75) / 0.15) * smooth01((place[f].y / rest_y - 0.72) / 0.1);
        let pyaw = Quat::from_rotation_y(yaw_of(at[ix.pelvis]));
        // (the arm that is held comes first: the hand that holds it goes where it hangs)
        let first = (kept == Hold::Grip && Hold::side(st) == 0) as usize;
        'arms: for side in [first, 1 - first] {
            let sg = if side == 0 { 1.0 } else { -1.0 };
            let shoulder = chain(at, chest, &[(ix.spine[2], ix.clavicle[side]), (ix.clavicle[side], ix.upper[side])]);
            let [below_u, below_l, below_h] = &ix.arm[side];
            if s.at_head {
                // the hand stays where it was against the head, sized to this one's
                let lw = &w[f * nb..(f + 1) * nb];
                let lc = |from: Vec3, list: &[(usize, usize)]| list.iter().fold(from, |o, &(a, b)| o + lw[a] * (lib_rest(b) - lib_rest(a)));
                let lchest = lc(Vec3::ZERO, &[(ix.pelvis, ix.spine[0]), (ix.spine[0], ix.spine[1]), (ix.spine[1], ix.spine[2])]);
                let lhead = lc(lchest, &[(ix.spine[2], ix.neck), (ix.neck, ix.head)]);
                let lhand = lc(lchest, &[(ix.spine[2], ix.clavicle[side]), (ix.clavicle[side], ix.upper[side]), (ix.upper[side], ix.lower[side]), (ix.lower[side], ix.hand[side])]);
                let rel = lhand - lhead;
                let near = 1.0 - smooth01((rel.length() - 0.28) / 0.2);
                if near > 0.0 {
                    let elbow = shoulder + at[ix.upper[side]] * (p.rest[ix.lower[side]] - p.rest[ix.upper[side]]);
                    let hand = elbow + at[ix.lower[side]] * (p.rest[ix.hand[side]] - p.rest[ix.lower[side]]);
                    let head_k = p.head_scale();
                    let goal = hand.lerp(neck + rel * head_k, near);
                    let (root, mid) = ik::two_bone_points(shoulder, elbow, hand, goal, Some(elbow + (elbow - shoulder.lerp(hand, 0.5)) * 2.0), 0.0);
                    let keep = at[ix.hand[side]];
                    turn_all(at, below_l, mid);
                    turn_all(at, below_u, root);
                    let back = keep * at[ix.hand[side]].inverse();
                    turn_all(at, below_h, back);
                }
            }
            'held: {
                if !kept.holds(st, side) {
                    break 'held;
                }
                // on this body: the wrist on the hip bone, or the hands before or behind the belt, one over the other
                let outer = side == Hold::side(st);
                let y = match kept { Hold::Hip => 0.125, Hold::Back => 0.02, Hold::Pocket | Hold::Pockets => if st.coat { 0.085 } else { 0.06 }, Hold::Belt | Hold::Belts => 0.10, _ => -0.015 } * p.leg;
                let sl = p.slice(rest_y + y);
                let (z0, z1) = (sl.z0 - p.rest[ix.pelvis].z, sl.z1 - p.rest[ix.pelvis].z);
                let off = (0.036 + if outer { 0.026 } else { 0.0 }) * p.k;
                let goal = match kept {
                    // (the wrist in the cloth, and the hand down inside it)
                    Hold::Pocket | Hold::Pockets if st.coat => Vec3::new(sg * (sl.half_x * 0.84 - 0.006 * p.k), y, (z0 + z1) * 0.5 + (z1 - z0) * 0.25),
                    // (and far enough in: along the outside of the thigh, thumb and forefinger came out through the cloth)
                    Hold::Pocket | Hold::Pockets => Vec3::new(sg * (sl.half_x * 0.90 - 0.016 * p.k), y, (z0 + z1) * 0.5 + (z1 - z0) * 0.07),
                    Hold::Belt | Hold::Belts => Vec3::new(sg * sl.half_x * 0.84, y, (z0 + z1) * 0.5 + (z1 - z0) * 0.5 * 0.58 + 0.034 * p.k),
                    Hold::Grip => {
                        // just under the other elbow, the palm's length inside it, and before the belly
                        let o = 1 - side;
                        let elbow = chain(at, chest, &[(ix.spine[2], ix.clavicle[o]), (ix.clavicle[o], ix.upper[o]), (ix.upper[o], ix.lower[o])]);
                        let fore = at[ix.lower[o]] * (p.rest[ix.hand[o]] - p.rest[ix.lower[o]]);
                        let q = pyaw.inverse() * (elbow + fore * 0.16 - place[f]) + Vec3::new(sg * 0.085 * p.k, 0.0, p.arm_r[0] + 0.012 * p.k);
                        let sl = p.slice(rest_y + q.y);
                        q.with_z(q.z.max(sl.z1 - p.rest[ix.pelvis].z + 0.020 * p.k))
                    }
                    Hold::Hip => Vec3::new(sg * (sl.half_x + 0.030 * p.k), y, z0 + (z1 - z0) * 0.40),
                    Hold::Back => Vec3::new(sg * 0.060 * p.k, y + if outer { 0.012 } else { 0.0 }, z0 - off + 0.012 * p.k),
                    _ => Vec3::new(sg * 0.060 * p.k, y + if outer { 0.012 } else { 0.0 }, z1 + off),
                };
                let goal = place[f] + pyaw * goal;
                let elbow = shoulder + at[ix.upper[side]] * (p.rest[ix.lower[side]] - p.rest[ix.upper[side]]);
                let hand = elbow + at[ix.lower[side]] * (p.rest[ix.hand[side]] - p.rest[ix.lower[side]]);
                let round = matches!(kept, Hold::Grip | Hold::Clasp);
                if round && ways[side].is_none() {
                    // (once for the whole clip, or the elbow would jump from one frame to the next)
                    ways[side] = Some(p.round_the_belly([shoulder, elbow, hand].map(|q| pyaw.inverse() * (q - place[f])), pyaw.inverse() * (goal - place[f]), kept.elbow(sg)));
                }
                let (way, ahead, deep) = ways[side].unwrap_or((kept.elbow(sg), 0.0, 0.0));
                // (a body this arm does not reach round: it hangs)
                if kept == Hold::Grip && deep > 0.022 * p.k {
                    break 'held;
                }
                let goal = goal + pyaw * Vec3::Z * ahead;
                let pole = shoulder.lerp(goal, 0.5) + pyaw * way * p.leg;
                let (root, mid) = ik::two_bone_points(shoulder, elbow, hand, goal, Some(pole), 0.0);
                let keep = at[ix.hand[side]];
                turn_all(at, below_l, mid);
                turn_all(at, below_u, root);
                let back = keep * at[ix.hand[side]].inverse();
                turn_all(at, below_h, back);
                continue 'arms;
            }
            if upright <= 0.0 {
                continue;
            }
            // (the arms' own pose without the width: pushed out only as far as this body needs)
            let push = |q: Vec3, r: f32| -> Vec3 {
                let local = pyaw.inverse() * (q - place[f]);
                let y = local.y + rest_y;
                let sl = p.slice(y);
                let rest_z = p.rest[ix.pelvis].z;
                let (cz, bz) = ((sl.z0 + sl.z1) * 0.5 - rest_z, (sl.z1 - sl.z0) * 0.5 + r);
                // (cloth gives: an arm lies against a coat, not beside its widest fold)
                let ax = sl.half_x + r - 0.012 * p.k;
                let e = ((local.x / ax).powi(2) + ((local.z - cz) / bz).powi(2)).sqrt();
                if e >= 1.0 || y > p.rest[ix.upper[0]].y {
                    return q;
                }
                // out to the side for an arm that hangs, round the front for one that reaches across
                let hang = smooth01((local.x * sg / ax - 0.15) / 0.35);
                let radial = Vec3::new(local.x, 0.0, local.z - cz) / e.max(0.05);
                let sx = ax * (1.0 - ((local.z - cz) / bz).powi(2)).max(0.0).sqrt() * sg;
                let to = Vec3::new(radial.x + (sx - radial.x) * hang, local.y, (cz + radial.z) + (local.z - cz - radial.z) * hang);
                place[f] + pyaw * local.lerp(to, upright)
            };
            let upper = p.rest[ix.lower[side]] - p.rest[ix.upper[side]];
            let fore = p.rest[ix.hand[side]] - p.rest[ix.lower[side]];
            let elbow = shoulder + at[ix.upper[side]] * upper;
            let e2 = push(elbow, p.arm_r[0] + 0.008);
            if e2 != elbow {
                turn_all(at, below_u, ik::arc(elbow - shoulder, e2 - shoulder));
            }
            let elbow = shoulder + at[ix.upper[side]] * upper;
            // the hand, at the knuckles: it is what touches the thigh
            for (reach, r) in [(1.0, p.arm_r[1] + 0.006), (1.35, 0.03 * p.k)] {
                let hand = elbow + at[ix.lower[side]] * (fore * reach);
                let h2 = push(hand, r);
                if h2 != hand {
                    turn_all(at, below_l, ik::arc(hand - elbow, h2 - elbow));
                }
            }
        }
    }
    out.chunks_exact_mut(nb).for_each(|at| no_wrung_elbows(p, at));
    // a loop ends as it begins
    if (c.looping && s.trim.is_none()) || s.extra != Extra::None {
        let m = (n - 1) * nb;
        out.copy_within(0..nb, m);
        place[n - 1] = place[0];
    }
    Frames { n, world: out, pelvis: place }
}

fn turn_all(at: &mut [Quat], bones: &[usize], q: Quat) {
    for &b in bones {
        at[b] = (q * at[b]).normalize();
    }
}

impl Person {
    fn slice(&self, y: f32) -> Slice {
        let x = (y / self.slice_h - 0.5).clamp(0.0, (SLICES - 1) as f32);
        let i = (x as usize).min(SLICES - 2);
        let (a, b, t) = (self.slices[i], self.slices[i + 1], x - i as f32);
        let m = |p: f32, q: f32| p + (q - p) * t;
        Slice { half_x: m(a.half_x, b.half_x), z0: m(a.z0, b.z0), z1: m(a.z1, b.z1) }
    }
    /// How deep something `r` thick at `q` (from the pelvis, the body facing +Z) lies in the trunk; 0 outside it.
    fn buried(&self, q: Vec3, r: f32) -> f32 {
        let pelvis = self.rest[lib().ix.pelvis];
        let sl = self.slice(q.y + pelvis.y);
        let (mid, half) = ((sl.z0 + sl.z1) * 0.5 - pelvis.z, ((sl.z1 - sl.z0) * 0.5).max(1e-3));
        let e = ((q.x / sl.half_x.max(1e-3)).powi(2) + ((q.z - mid) / half).powi(2)).sqrt().max(0.05);
        let out = Vec3::new(q.x, 0.0, q.z - mid).length() * (1.0 - 1.0 / e);
        (r - out).max(0.0)
    }

    /// The deepest any of an arm lies in the trunk, but for what is next to the shoulder. (Sleeves and flesh give a little.)
    fn arm_buried(&self, shoulder: Vec3, elbow: Vec3, hand: Vec3) -> f32 {
        let [a, b] = self.arm_r;
        let upper = [0.65, 0.85].map(|t| self.buried(shoulder.lerp(elbow, t), a * (1.6 * t - 0.9)));
        let fore = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0].map(|t| self.buried(elbow.lerp(hand, t), 0.6 * (a + (b - a) * t)));
        upper.into_iter().chain(fore).fold(0.0, f32::max)
    }

    /// Bring a hand to `goal` before the body with nothing of the arm inside it: which way the elbow points, how much
    /// further ahead the hand must be, and how deep the arm lies in the body even so. `arm`: shoulder, elbow, hand.
    fn round_the_belly(&self, arm: [Vec3; 3], goal: Vec3, usual: Vec3) -> (Vec3, f32, f32) {
        let mut best = (f32::MAX, (usual, 0.0, 0.0));
        for ahead in 0..=9 {
            let ahead = ahead as f32 * 0.015 * self.k;
            let to = goal + Vec3::Z * ahead;
            let axis = (to - arm[0]).normalize_or(Vec3::NEG_Y);
            for step in -12..=12 {
                let turn = step as f32 * 10f32.to_radians();
                let way = Quat::from_axis_angle(axis, turn) * usual;
                let (root, mid) = ik::two_bone_points(arm[0], arm[1], arm[2], to, Some(arm[0].lerp(to, 0.5) + way * self.leg), 0.0);
                let elbow = arm[0] + root * (arm[1] - arm[0]);
                let hand = elbow + root * mid * (arm[2] - arm[1]);
                let deep = self.arm_buried(arm[0], elbow, hand);
                // (as near as may be to how one stands with room to spare)
                let cost = 4.0 * deep + 0.03 * turn * turn + 0.4 * ahead;
                if cost < best.0 {
                    best = (cost, (way, ahead, deep));
                }
            }
        }
        best.1
    }
    /// The head against the library's (a child's is large for its legs).
    fn head_scale(&self) -> f32 {
        let ix = &lib().ix;
        let l = |b: usize| Vec3::from(lib().head.bones[b].rest);
        // shoulders to head joint stands in for the head's own size, which the skeleton does not say
        let ours = (self.rest[ix.head] - self.rest[ix.spine[2]]).length();
        (ours / (l(ix.head) - l(ix.spine[2])).length()).clamp(0.6, 1.4)
    }
}

#[cfg(test)]
impl crate::anim::Clip {
    fn lazy_person(&self) -> Option<Arc<Person>> {
        self.fitted().map(|l| l.person.clone())
    }
    fn lazy_bytes(&self) -> usize {
        self.fitted().map_or(0, |l| l.bytes())
    }
}

#[cfg(test)]
#[path = "clips_tests.rs"]
pub mod tests;
