//! What a living person does without being told: blinks, looks about, breathes, has a mood, talks and listens.
//!
//! Every movement is a function of who it is (a seed) and the time, so the same person does the same at the same
//! moment on every machine, two frames far apart need nothing in between, and all of it can be tested. Only what
//! depends on others is remembered from frame to frame ([`Life`]): where the eyes came from when they took up a new
//! aim, how out of breath somebody is, since when somebody has been near.
//!
//! The bones are the generator's (charstudio/human/body.rs): at rest none is turned, x is the person's left, y up and
//! z ahead, so a bone's turn in the model's frame is its turn from rest.

use crate::anim::Trs;
use crate::charstudio::human::clips::Style;
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

/// The blend shapes this uses, in the generator's names; `Rig` finds them in a model.
pub const SHAPES: [&str; 24] = [
    "blink", "eyes_wide", "eyes_narrow", "brow_up", "brow_down", "brow_inner_up", "smile", "smile_left", "frown", "cheek_raise", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou",
];
const BLINK: usize = 0;
const WIDE: usize = 1;
const NARROW: usize = 2;
const BROW_UP: usize = 3;
const BROW_DOWN: usize = 4;
const BROW_INNER: usize = 5;
const SMILE: usize = 6;
const SMILE_LEFT: usize = 7;
const FROWN: usize = 8;
const CHEEK: usize = 9;
const PP: usize = 10;
const FIRST_VOWEL: usize = 19;

/// Weights of `SHAPES`.
pub type Face = [f32; SHAPES.len()];

/// What a model has to be moved by.
#[derive(Clone, Debug)]
pub struct Rig {
    /// from the model's root down to the head: (node, what it is)
    chain: Vec<(usize, Part)>,
    head: usize,
    eyes: [usize; 2],
    clavicles: [usize; 2],
    arms: [usize; 2],
    /// between the eyes when nothing is posed, in the model's frame
    pub eyes_at_rest: Vec3,
    /// which of the model's morph targets each of `SHAPES` is
    pub shapes: Vec<(usize, usize)>,
    pub style: Style,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Part {
    Other,
    Waist,
    Chest,
    Neck,
    Head,
}

impl Rig {
    /// None when the model lacks a bone (it is not one of the generator's people).
    pub fn new(names: &[String], rest: &[Trs], parent: impl Fn(usize) -> Option<usize>, morphs: &[String], style: Style) -> Option<Rig> {
        let f = |n: &str| names.iter().position(|x| x == n);
        let head = f("head")?;
        let mut chain = vec![];
        let mut at = Some(head);
        while let Some(n) = at {
            let part = match names[n].as_str() {
                "head" => Part::Head,
                "neck_01" => Part::Neck,
                "spine_03" => Part::Chest,
                "spine_02" => Part::Waist,
                _ => Part::Other,
            };
            chain.push((n, part));
            at = parent(n);
            if chain.len() > 64 {
                return None;
            }
        }
        chain.reverse();
        let eyes = [f("eye_l")?, f("eye_r")?];
        let eyes_at_rest = chain.iter().map(|c| rest[c.0].t).sum::<Vec3>() + (rest[eyes[0]].t + rest[eyes[1]].t) * 0.5;
        let shapes = SHAPES.iter().enumerate().filter_map(|(i, s)| Some((i, morphs.iter().position(|m| m == s)?))).collect();
        Some(Rig { chain, head, eyes, eyes_at_rest, clavicles: [f("clavicle_l")?, f("clavicle_r")?], arms: [f("upperarm_l")?, f("upperarm_r")?], shapes, style })
    }
}

// ------------------------------------------------------------------ chance and time

/// A number 0..1 for the `k`th of something (`salt`) about somebody (`seed`).
pub fn chance(seed: u64, salt: u32, k: i64) -> f32 {
    let mut x = seed ^ (salt as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (k as u64).wrapping_mul(0xd1b5_4a32_d192_ed03);
    x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ x >> 31) >> 40) as f32 / (1u64 << 24) as f32
}

/// -1..1
fn quirk(seed: u64, salt: u32) -> f32 {
    chance(seed, salt, -1) * 2.0 - 1.0
}

/// Time cut into stretches of uneven length, `mean` seconds on average (0.45 to 1.55 times that): which one `t` is in,
/// how long it has gone on and how long it is in all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    pub k: i64,
    pub since: f32,
    pub len: f32,
}

pub fn beat(seed: u64, salt: u32, mean: f32, t: f64) -> Beat {
    uneven(seed, salt, mean, 0.55, t)
}

/// The same with stretches `spread` shorter or longer than the mean at most.
fn uneven(seed: u64, salt: u32, mean: f32, spread: f64, t: f64) -> Beat {
    let mean = mean as f64;
    let start = |k: i64| (k as f64 + spread * (chance(seed, salt, k) as f64 - 0.5)) * mean;
    let mut k = (t / mean).floor() as i64;
    if t < start(k) {
        k -= 1;
    } else if t >= start(k + 1) {
        k += 1;
    }
    Beat { k, since: (t - start(k)) as f32, len: (start(k + 1) - start(k)) as f32 }
}

/// Smooth noise, -1..1, about `per_second` changes of direction a second.
fn drift(seed: u64, salt: u32, per_second: f32, t: f64) -> f32 {
    let x = t * per_second as f64 + 37.0 * chance(seed, salt, -2) as f64;
    let k = x.floor();
    let f = smooth((x - k) as f32);
    let v = |k: i64| chance(seed, salt, k) * 2.0 - 1.0;
    v(k as i64) + (v(k as i64 + 1) - v(k as i64)) * f
}

pub fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 1 at `x` = 0, down to 0 at -1 and 1.
fn bump(x: f32) -> f32 {
    if x.abs() >= 1.0 { 0.0 } else { let c = (x * PI * 0.5).cos(); c * c }
}

/// Up in `rise` seconds, held, down in `fall`, over by `end`.
fn swell(t: f32, rise: f32, fall: f32, end: f32) -> f32 {
    if t <= 0.0 || t >= end { 0.0 } else { smooth(t / rise) * smooth((end - t) / fall) }
}

// ------------------------------------------------------------------ blinking

/// How far shut one blink holds the lids, `t` seconds after it began: down in about 0.07 s, a moment shut, up again
/// more slowly.
fn lid(t: f32, slow: f32) -> f32 {
    let t = t / slow;
    if t <= 0.0 {
        0.0
    } else if t < 0.07 {
        smooth(t / 0.07)
    } else if t < 0.10 {
        1.0
    } else {
        1.0 - smooth((t - 0.10) / 0.15)
    }
}
const BLINK_S: f32 = 0.25;

/// How far shut somebody's own rhythm holds the lids now (0 open, 1 shut): a blink every 2 to 6 seconds, one in seven
/// double. `rate` above 1 blinks more often (somebody who talks does).
pub fn blink(seed: u64, t: f64, rate: f32) -> f32 {
    let mean = 4.0 * (1.0 + 0.06 * quirk(seed, 1)) / rate;
    let b = uneven(seed, 2, mean, 0.42, t);
    let slow = 1.0 + 0.2 * quirk(seed, 3);
    let one = lid(b.since, slow);
    if chance(seed, 4, b.k) < 0.14 { one.max(lid(b.since - 0.34 * slow, slow)) } else { one }
}

// ------------------------------------------------------------------ mood

/// A resting expression that is this person's own, and the small things that pass over a face now and then.
pub fn mood(seed: u64, s: &Style, t: f64, out: &mut Face) {
    // -1 grim .. 1 cheerful
    let cheer = (quirk(seed, 10) * 0.9 + 0.10 + 0.4 * s.child - 0.1 * s.elder).clamp(-1.0, 1.0);
    let q = |salt: u32| chance(seed, salt, -1);
    // (the photographed faces are stern ones: without a lift of brows and lids everybody glares)
    // (and one can tell them apart from across a street)
    // (at rest most mouths are level: a smile is what some have, and a slight one: a wide one held for minutes draws the
    // corners out into two dark lines)
    out[SMILE] += 0.05 + 0.32 * cheer.max(0.0) * cheer.max(0.0).sqrt();
    out[CHEEK] += 0.40 * (cheer - 0.30).max(0.0);
    // (inner brows alone, raised over a level mouth, are a sad face: hardly any of it at rest)
    out[BROW_INNER] += 0.03 + 0.14 * q(23) * q(24);
    out[WIDE] += 0.13 + 0.09 * q(25);
    // (some keep their lips a little apart: no more than that, and no old lips, which are thin. A jaw that hangs opens the
    // mouth as far as its corners, a black line across the face)
    out[FIRST_VOWEL] += 0.045 * (1.0 - s.elder) * (q(26) - 0.55).max(0.0) / 0.45;
    out[SMILE_LEFT] += 0.04 * q(11) * q(12);
    out[FROWN] += 0.22 * (-cheer).max(0.0);
    out[BROW_DOWN] += 0.22 * (-cheer).max(0.0) * q(13);
    out[BROW_UP] += 0.06 + 0.32 * q(14) * q(15);
    out[NARROW] += 0.05 * q(16) * (1.0 - s.child) + 0.03 * s.elder;
    out[WIDE] += 0.12 * s.child;
    // now and then something crosses the face
    let b = beat(seed, 17, 9.0, t);
    if chance(seed, 18, b.k) < 0.6 {
        let k = swell(b.since - 0.5, 0.35, 0.7, 1.4 + 1.8 * chance(seed, 19, b.k)) * (0.6 + 0.4 * chance(seed, 20, b.k));
        let roll = chance(seed, 21, b.k) - 0.18 * cheer;
        match () {
            // amused by a thought
            _ if roll < 0.3 => {
                out[SMILE] += 0.34 * k;
                out[CHEEK] += 0.25 * k;
            }
            // lips pressed
            _ if roll < 0.45 => {
                out[PP] += 0.25 * k;
                out[BROW_INNER] += 0.2 * k;
            }
            // wondering
            _ if roll < 0.65 => out[BROW_UP] += 0.4 * k,
            // squinting at something
            _ if roll < 0.85 => {
                out[NARROW] += 0.4 * k;
                out[BROW_DOWN] += 0.20 * k;
            }
            _ => {
                out[FROWN] += 0.12 * k;
                out[BROW_INNER] += 0.3 * k;
            }
        }
    }
}

// ------------------------------------------------------------------ talking

/// What talking does besides the mouth: nods and turns of the head (radians: yaw left, pitch down, roll to the left).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Nod {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// The mouth, brows and head of somebody who is talking: phrases of a few seconds with a breath between them, four to
/// five syllables a second, each a consonant and a vowel that run into one another as in real speech.
pub fn talk(seed: u64, t: f64, amount: f32, out: &mut Face) -> Nod {
    if amount <= 0.0 {
        return Nod::default();
    }
    let p = beat(seed, 30, 2.7, t);
    let end = p.len - 0.22 - 0.45 * chance(seed, 31, p.k);
    let on = amount * smooth(p.since / 0.12) * smooth((end - p.since) / 0.16);
    let mut nod = Nod { yaw: 0.05 * drift(seed, 32, 0.7, t), pitch: 0.03 * drift(seed, 33, 0.9, t), roll: 0.045 * drift(seed, 34, 0.6, t) };
    let d = 0.215 * (1.0 + 0.13 * quirk(seed, 35));
    let j = (p.since / d) as i64;
    let mut shut = 0.0f32;
    let mut mouth = [0.0f32; 14];
    for s in j - 1..=j + 1 {
        if s < 0 {
            continue;
        }
        let key = p.k.wrapping_mul(64).wrapping_add(s);
        let stressed = chance(seed, 36, key) < 0.36;
        let loud = if stressed { 1.0 } else { 0.45 + 0.3 * chance(seed, 37, key) };
        let at = p.since / d - s as f32;
        // the vowel: ah and eh open the jaw, oh and oo round the lips (people mumble: the full shapes of eh, ee, s and
        // sh bare the teeth as in a snarl)
        let v = (chance(seed, 38, key) * 5.99) as usize;
        let v = [0, 1, 1, 2, 3, 4][v];
        mouth[FIRST_VOWEL - PP + v] += bump((at - 0.62) / 0.66) * loud * [0.66, 0.42, 0.42, 0.78, 0.85][v];
        // the consonant before it
        if chance(seed, 39, key) < 0.85 {
            let c = (chance(seed, 40, key) * 8.99) as usize;
            let k = bump((at - 0.1) / 0.36);
            mouth[c] += k * [0.9, 0.7, 0.5, 0.45, 0.4, 0.45, 0.4, 0.4, 0.5][c];
            // (p, b and m close the lips whatever comes next)
            if c == 0 {
                shut = shut.max(k);
            }
        }
        if stressed {
            nod.pitch += 0.055 * bump((at - 0.5) / 1.1);
            out[BROW_UP] += 0.18 * on * bump((at - 0.4) / 1.2);
        }
    }
    for (i, m) in mouth.iter().enumerate() {
        let open = if i == 0 { 1.0 } else { 1.0 - shut };
        out[PP + i] += m * open * on;
    }
    // the point of some sentences is made with the brows
    if chance(seed, 41, p.k) < 0.4 {
        out[BROW_UP] += 0.35 * amount * swell(p.since - 0.1, 0.18, 0.4, 0.9);
    } else if chance(seed, 41, p.k) > 0.8 {
        out[BROW_DOWN] += 0.35 * amount * swell(p.since, 0.3, 0.4, p.len);
    }
    let a = amount * (0.35 + 0.65 * on);
    Nod { yaw: nod.yaw * a, pitch: nod.pitch * a, roll: nod.roll * a }
}

/// Somebody who listens: nods now and then (two or three, dying away), and a face that goes along.
pub fn listen(seed: u64, t: f64, amount: f32, out: &mut Face) -> Nod {
    if amount <= 0.0 {
        return Nod::default();
    }
    let b = beat(seed, 50, 3.6, t);
    let x = b.since - 0.4;
    let mut nod = Nod { yaw: 0.0, pitch: 0.0, roll: 0.06 * drift(seed, 51, 0.25, t) * amount };
    let roll = chance(seed, 52, b.k);
    if roll < 0.55 && x > 0.0 {
        let hz = 1.7 + 0.6 * chance(seed, 53, b.k);
        let n = if roll < 0.3 { 2.0 } else { 3.0 };
        let u = x * hz;
        if u < n {
            nod.pitch = 0.11 * (u * PI).sin().powi(2) * (1.0 - 0.28 * u.floor()) * amount;
        }
        out[SMILE] += 0.18 * amount * swell(x, 0.4, 0.8, 2.2);
    } else if roll < 0.75 {
        out[BROW_UP] += 0.4 * amount * swell(x, 0.2, 0.5, 1.1);
    } else {
        out[SMILE] += 0.25 * amount * swell(x, 0.4, 0.8, 2.2);
        out[CHEEK] += 0.12 * amount * swell(x, 0.4, 0.8, 2.2);
    }
    nod
}

/// Which of two people who both talk has the word now: they take turns of a few seconds.
pub fn has_the_word(me: u32, other: u32, t: f64) -> bool {
    let pair = (me.min(other) as u64) << 32 | me.max(other) as u64;
    let b = beat(pair, 60, 4.5, t);
    // (one may go on for a second turn)
    let first = if chance(pair, 61, b.k) < 0.75 { b.k & 1 == 0 } else { b.k & 1 == 1 };
    first == (me < other)
}

// ------------------------------------------------------------------ looking

/// Something to look at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aim {
    /// as the clip has the head, a little off it: (yaw left, pitch up) in radians
    Way(Vec2),
    /// a point in the model's frame (somebody's eyes), and who it is
    At(Vec3, u64),
}

/// What somebody sees around them, in their model's frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around {
    /// the eyes of the person they talk with or listen to
    pub partner: Option<(Vec3, u32)>,
    /// the eyes of the player, when near
    pub player: Option<Vec3>,
    /// the eyes of somebody else near
    pub other: Option<(Vec3, u32)>,
    /// something the game makes them look at, whatever else there is
    pub must: Option<Vec3>,
    /// how much the sun dazzles them (0 in shade of clouds and at night, 1 looking into it)
    pub glare: f32,
}

/// What somebody is doing, as far as it matters to the face.
#[derive(Clone, Copy, Debug, Default)]
pub struct Doing {
    /// ground speed, m/s
    pub speed: f32,
    /// talks, listens (0..1)
    pub talk: f32,
    pub listen: f32,
    /// how free the head and the eyes are: 0 while the clip needs the head itself (rolling, swimming, fighting)
    pub free: f32,
    /// the player's own body: only the eyes move, the head is the camera's
    pub player: bool,
}

/// What is remembered of somebody from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct Life {
    /// the last time this ran (0: never)
    last: f64,
    aim: Option<u64>,
    since: f64,
    /// where the gaze and the head's own turn came from (yaw, pitch) when the aim changed, and where they are
    gaze_from: Vec2,
    head_from: Vec2,
    gaze: Vec2,
    head: Vec2,
    /// how big the last change was, radians
    leap: f32,
    /// the clip's head yaw last time, and how fast it turns
    clip_yaw: f32,
    clip_turn: f32,
    /// 0 rested .. 1 after a long run
    pub effort: f32,
    /// where in a breath they are, in breaths
    breath: f64,
    /// since when the player has been near
    met: Option<f64>,
    talk: f32,
    listen: f32,
    /// where the eyes are, in the model's frame (others look there)
    pub eyes: Vec3,
}

const DEG: f32 = PI / 180.0;

/// The direction a turn of the head or an eye points: (yaw left, pitch up).
fn heading(d: Vec3) -> Vec2 {
    Vec2::new(d.x.atan2(d.z), d.y.atan2((d.x * d.x + d.z * d.z).sqrt()))
}
fn turn(a: Vec2) -> Quat {
    Quat::from_rotation_y(a.x) * Quat::from_rotation_x(-a.y)
}
fn wrap(a: f32) -> f32 {
    (a + PI).rem_euclid(TAU) - PI
}

/// What to look at now, and a number that changes when the eyes should leap.
fn choose(seed: u64, t: f64, s: &Style, a: &Around, d: &Doing, met: Option<f64>) -> (Aim, u64) {
    let key = |what: u64, k: i64| what << 48 ^ (k as u64 & 0xffff_ffff_ffff);
    if let Some(p) = a.must {
        return (Aim::At(p, 1), key(1, 0));
    }
    let lively = 1.0 + 0.35 * s.child - 0.2 * s.elder;
    // the player: a first look at whoever comes near, then now and then; hard to miss in front of one's nose
    if let (Some(p), Some(met)) = (a.player, met) {
        let near = p.with_y(0.0).length();
        let b = beat(seed, 70, 2.6, t);
        let first = (t - met) as f32;
        let front = heading(p).x.abs() < 0.6 && near < 2.3;
        let odds = if front { 0.75 } else if a.partner.is_some() { 0.15 } else { 0.3 };
        let keen = 0.75 + 0.5 * chance(seed, 71, -1);
        // (a little while passes before one notices)
        if (first > 0.25 && first < 1.6 + 1.4 * chance(seed, 72, -1)) || chance(seed, 73, b.k) < odds * keen {
            return (Aim::At(p, 2), key(2, 0));
        }
    }
    let way = |yaw: f32, pitch: f32| Aim::Way(Vec2::new(yaw, pitch) * DEG);
    let side = |k: i64, salt: u32| chance(seed, salt, k) * 2.0 - 1.0;
    if let Some((p, who)) = a.partner {
        let talks = d.talk > d.listen;
        let b = beat(seed, 74, if talks { 2.0 } else { 3.0 } / lively, t);
        // who listens looks at the other nearly always; who talks looks away to think
        if chance(seed, 75, b.k) < if talks { 0.58 } else { 0.86 } {
            return (Aim::At(p, 16 + who as u64), key(3, who as i64));
        }
        let h = heading(p) / DEG;
        let off = side(b.k, 76);
        let (y, p) = (off.signum() * (10.0 + 16.0 * off.abs()), if chance(seed, 77, b.k) < 0.6 { -12.0 } else { 7.0 });
        return (way((h.x + y).clamp(-50.0, 50.0), p), key(4, b.k));
    }
    if d.speed > 0.35 {
        // on the way: ahead, at the ground some steps on, at what is beside
        let b = beat(seed, 78, 1.9 / lively, t);
        let roll = chance(seed, 79, b.k);
        if let Some((p, who)) = a.other
            && roll < 0.3
            && heading(p).x.abs() < 1.0
        {
            return (Aim::At(p, 16 + who as u64), key(5, who as i64));
        }
        let o = side(b.k, 80);
        return match () {
            _ if roll < 0.6 => (way(5.0 * o, -3.0), key(6, b.k)),
            _ if roll < 0.78 => (way(6.0 * o, -20.0), key(6, b.k)),
            _ => (way(o.signum() * (14.0 + 22.0 * o.abs()), 1.0), key(6, b.k)),
        };
    }
    let b = beat(seed, 81, 2.4 / lively, t);
    let roll = chance(seed, 82, b.k);
    if let Some((p, who)) = a.other
        && roll < 0.35
        && heading(p).x.abs() < 1.2
    {
        return (Aim::At(p, 16 + who as u64), key(5, who as i64));
    }
    let (o, u) = (side(b.k, 83), side(b.k, 84));
    match () {
        _ if roll < 0.5 => (way(7.0 * o, 2.0 * u - 1.0), key(7, b.k)),
        _ if roll < 0.8 => (way(o.signum() * (12.0 + 26.0 * o.abs()), 5.0 * u), key(7, b.k)),
        _ if roll < 0.92 => (way(12.0 * o, -22.0 + 6.0 * u), key(7, b.k)),
        _ => (way(16.0 * o, 9.0 + 4.0 * u), key(7, b.k)),
    }
}

/// How far outward of what it looks at an eye's pupil points (angle kappa: 3 to 5 degrees in most people).
const KAPPA: f32 = 3.0 * DEG;
/// Eyes turn this far in the head; the lids meet the iris beyond it.
const EYE_YAW: f32 = 33.0 * DEG;
const EYE_UP: f32 = 18.0 * DEG;
const EYE_DOWN: f32 = 26.0 * DEG;

/// Move somebody: their pose's spine, shoulders, neck, head and eyes, and the weights of the face. `near` (0..1) is how
/// much of it one can see: at 0 only the blinks and the gaze are worked out.
#[allow(clippy::too_many_arguments)]
pub fn act(rig: &Rig, seed: u64, t: f64, a: &Around, d: &Doing, near: f32, life: &mut Life, pose: &mut [Trs]) -> Face {
    let s = &rig.style;
    let mut face = [0.0; SHAPES.len()];
    let gap = t - life.last;
    // (a first time, a loaded game, somebody who comes back into view: start afresh)
    let fresh = life.last == 0.0 || !(0.0..0.7).contains(&gap);
    let dt = if fresh { 0.0 } else { gap as f32 };
    life.last = t;
    if fresh {
        *life = Life { last: t, effort: life.effort, breath: chance(seed, 90, -1) as f64 * 7.0, talk: d.talk, listen: d.listen, ..Default::default() };
    }
    // --- what goes on for longer
    let toward = |x: &mut f32, to: f32, s: f32| *x += (to - *x) * (1.0 - (-dt / s).exp());
    toward(&mut life.talk, d.talk, 0.15);
    toward(&mut life.listen, d.listen, 0.4);
    let work = smooth((d.speed - 1.9) / 4.0);
    let pace = if work > life.effort { 9.0 } else { 16.0 };
    toward(&mut life.effort, work, pace);
    let effort = life.effort;
    life.breath += dt as f64 * (0.24 * (1.0 + 0.12 * quirk(seed, 91)) * (1.0 + 0.35 * s.child) + 0.42 * effort) as f64;
    life.met = match (a.player, life.met) {
        (Some(_), None) => Some(t),
        (Some(_), m) => m,
        (None, _) => None,
    };

    // --- the pose as the clip has it, down to the head
    let mut rot = Quat::IDENTITY;
    let mut at = Vec3::ZERO;
    for &(n, _) in &rig.chain {
        at += rot * pose[n].t;
        rot *= pose[n].r;
    }
    let clip_face = heading(rot * Vec3::Z);

    // --- the trunk: breath and the little swaying of anybody who stands
    let u = life.breath.fract() as f32;
    // (in for two fifths of it, out for the rest, a rest at the end)
    let air = if u < 0.4 { smooth(u / 0.4) } else { 1.0 - smooth((u - 0.4) / 0.5) };
    let (deep, still) = ((1.0 + 2.6 * effort) * near, near * d.free * (1.0 - smooth(d.speed / 0.5)));
    let lift = (air - 0.45) * deep;
    let sway = |salt: u32, hz: f32| drift(seed, salt, hz, t);
    let mut nod = Nod::default();
    if near > 0.0 {
        mood(seed, s, t, &mut face);
        let n1 = talk(seed, t, life.talk * near, &mut face);
        let n2 = listen(seed, t, life.listen * near * (1.0 - life.talk), &mut face);
        nod = Nod { yaw: n1.yaw + n2.yaw, pitch: n1.pitch + n2.pitch, roll: n1.roll + n2.roll };
        nod.yaw += 0.020 * sway(92, 0.35) * still;
        nod.pitch += 0.016 * sway(93, 0.4) * still;
        nod.roll += 0.026 * sway(94, 0.22) * still + 0.02 * quirk(seed, 95) * near;
        if effort > 0.05 {
            // out of breath: the mouth stands open
            face[FIRST_VOWEL] += 0.32 * smooth(effort * 2.0) * (0.5 + 0.5 * air) * (1.0 - life.talk);
        }
    }

    // --- where the eyes go
    let eye_at = at + rot * ((pose[rig.eyes[0]].t + pose[rig.eyes[1]].t) * 0.5);
    life.eyes = eye_at;
    let (aim, key) = if d.player { (Aim::Way(Vec2::ZERO), 0) } else { choose(seed, t, s, a, d, life.met) };
    let small = {
        // the eyes are never quite still: from one point to another close by, two or three times a second
        let b = beat(seed, 96, 0.55, t);
        Vec2::new(chance(seed, 97, b.k) - 0.5, chance(seed, 98, b.k) - 0.5) * if matches!(aim, Aim::At(..)) { 1.6 * DEG } else { 3.0 * DEG }
    };
    if !fresh && dt > 0.0 {
        let v = wrap(clip_face.x - life.clip_yaw) / dt;
        life.clip_turn += (v.clamp(-6.0, 6.0) - life.clip_turn) * (1.0 - (-dt / 0.06).exp());
    }
    life.clip_yaw = clip_face.x;
    // (a clip that turns the head itself: the eyes are there first)
    let lead = (life.clip_turn * 0.16).clamp(-22.0 * DEG, 22.0 * DEG);
    let want = match aim {
        // (of the way the clip looks only so much as is meant: the bobbing of a walk is not)
        Aim::Way(o) => Vec2::new(clip_face.x + lead + o.x, clip_face.y * 0.5 + o.y),
        Aim::At(p, _) => heading(p - eye_at),
    };
    // (the head never turns past the shoulder; the chest is where it is)
    let limit = Vec2::new(62.0, 24.0) * DEG;
    let body = clip_face;
    let off = Vec2::new(wrap(want.x - body.x), want.y - body.y);
    let too_far = matches!(aim, Aim::At(..)) && off.x.abs() > 100.0 * DEG;
    let off = if too_far { Vec2::ZERO } else { off };
    // how much of it the head does: little of a small turn, most of a large one
    let mover = 0.42 + 0.12 * quirk(seed, 99) - 0.05 * s.elder;
    let share = (mover + 0.38 * smooth(off.length() / (45.0 * DEG))) * d.free;
    let want_head = if d.player { Vec2::ZERO } else { Vec2::new((off.x * share).clamp(-limit.x, limit.x), (off.y * share * 0.8).clamp(-limit.y, limit.y)) };
    let want_gaze = body + if d.free > 0.0 { off } else { Vec2::ZERO };
    if life.aim != Some(key) {
        let from = if fresh { (want_gaze, want_head) } else { (life.gaze, life.head) };
        (life.gaze_from, life.head_from) = from;
        life.leap = (want_gaze - from.0).length();
        life.aim = Some(key);
        life.since = t;
    }
    let since = (t - life.since) as f32;
    // a leap of the eyes: 20 ms and 2.2 ms a degree; the head sets off a little later and takes its time
    let quick = smooth(since / (0.02 + 0.0022 * life.leap / DEG));
    let slow = 0.34 + 0.0065 * (want_head - life.head_from).length() / DEG + 0.12 * s.elder;
    let ease = smooth((since - 0.05) / slow);
    life.gaze = life.gaze_from + (want_gaze - life.gaze_from) * quick;
    life.head = life.head_from + (want_head - life.head_from) * ease;

    // --- the bones, from the hips up
    let mut now = Quat::IDENTITY;
    for &(n, part) in &rig.chain {
        // (before: how the clip has this bone in the model's frame, carried by what moved below it)
        let mine = now * pose[n].r;
        let more = match part {
            Part::Other => Quat::IDENTITY,
            Part::Waist => Quat::from_euler(glam::EulerRot::YXZ, 0.10 * life.head.x + 0.012 * sway(100, 0.2) * still, -0.010 * lift, 0.010 * sway(101, 0.17) * still),
            Part::Chest => Quat::from_euler(glam::EulerRot::YXZ, 0.10 * life.head.x, -0.026 * lift, 0.0),
            // (the head keeps its own attitude while the chest rises and falls)
            Part::Neck => Quat::from_euler(glam::EulerRot::YXZ, 0.35 * life.head.x + nod.yaw * 0.4, 0.036 * lift - 0.4 * life.head.y + nod.pitch * 0.45, nod.roll * 0.4),
            Part::Head => Quat::from_euler(glam::EulerRot::YXZ, 0.45 * life.head.x + nod.yaw * 0.6, -0.6 * life.head.y + nod.pitch * 0.55, nod.roll * 0.6 - 0.06 * life.head.x),
        };
        // (turned about the model's own axes as they lie for this bone's heading, so a nod of a turned head nods)
        let yaw = Quat::from_rotation_y(heading(mine * Vec3::Z).x);
        let new = (yaw * more * yaw.inverse() * mine).normalize();
        pose[n].r = (now.inverse() * new).normalize();
        now = new;
        if part == Part::Chest && near > 0.0 {
            // the shoulders rise with the breath and the arms go on hanging
            let a = 0.030 * lift + 0.05 * effort * near;
            for (k, sg) in [(0, 1.0f32), (1, -1.0)] {
                let (c, u) = (rig.clavicles[k], rig.arms[k]);
                let before = now * pose[c].r;
                let after = Quat::from_rotation_z(sg * a) * before;
                pose[c].r = (now.inverse() * after).normalize();
                pose[u].r = (after.inverse() * before * pose[u].r).normalize();
            }
        }
    }
    let head_now = now;

    // --- the eyes in the head
    let mut look = Vec2::ZERO;
    for (k, &e) in rig.eyes.iter().enumerate() {
        // both meet on what they look at (nearer than 40 cm nobody can)
        let gaze = life.gaze + small * d.free;
        let mut dir = turn(gaze) * Vec3::Z;
        if let (Aim::At(p, _), false) = (aim, too_far) {
            let dist = (p - eye_at).length().max(0.4);
            let own = eye_at + dir * dist - (eye_at + head_now * (pose[e].t - (pose[rig.eyes[0]].t + pose[rig.eyes[1]].t) * 0.5));
            dir = own.normalize_or(dir);
        }
        let mut h = heading(head_now.inverse() * dir);
        // (one sees with a spot off the middle of the eye's back: the pupils of two eyes that look at one point stand a
        // few degrees outward of it. Aimed by the pupils' own line, everybody close by looked cross-eyed)
        h.x += if k == 0 { KAPPA } else { -KAPPA };
        let h = Vec2::new(h.x.clamp(-EYE_YAW, EYE_YAW), h.y.clamp(-EYE_DOWN, EYE_UP));
        pose[e].r = turn(h);
        if k == 0 {
            look = h;
        }
    }
    debug_assert!(rig.head < pose.len());

    // --- the lids: they go up and down with the eyes, and close
    let down = (-look.y / EYE_DOWN).max(0.0);
    let up = (look.y / EYE_UP).max(0.0);
    face[WIDE] += 0.55 * up;
    face[BROW_UP] += 0.12 * up * near;
    // (in the sun nearly everybody narrows the eyes, some more than others)
    face[NARROW] += a.glare * (0.06 + 0.15 * chance(seed, 103, -1)) * near;
    face[WIDE] *= 1.0 - 0.8 * a.glare;
    // (and the brows come down with the lids: narrow eyes under raised brows look about to cry)
    face[BROW_DOWN] += 0.10 * a.glare * near;
    face[BROW_INNER] *= 1.0 - 0.7 * a.glare;
    face[NARROW] *= 1.0 - 0.7 * down;
    let mut shut = blink(seed, t, 1.0 + 0.35 * life.talk);
    // a long leap of the eyes often takes a blink with it
    if life.leap > 17.0 * DEG && since < BLINK_S * 1.3 && chance(seed, 102, (life.since * 16.0) as i64) < 0.65 {
        shut = shut.max(lid(since, 1.0));
    }
    let droop = 0.34 * down + 0.02 * s.elder;
    face[BLINK] = 1.0 - (1.0 - droop.min(0.6)) * (1.0 - shut);
    // (a shut eye is not wide open too)
    face[WIDE] *= 1.0 - shut;
    face[NARROW] *= 1.0 - shut;
    for w in face.iter_mut() {
        *w = w.clamp(0.0, 1.0);
    }
    // the mouth has room for one thing at a time: a smile gives way to speech
    let open: f32 = face[PP..].iter().sum::<f32>().min(1.0);
    face[SMILE] *= 1.0 - 0.45 * open;
    face[FROWN] *= 1.0 - 0.6 * open;
    face
}
