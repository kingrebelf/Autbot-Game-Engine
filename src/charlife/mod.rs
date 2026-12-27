//! Life in the faces and bodies of generated people near the camera (setting `character_life`).
//!
//! act.rs decides what somebody does, as a function of who it is and the time. This is the engine's side of it: who is
//! near enough to see (`frame`, once a tick, before poses are made), who talks with whom and what is there to look at,
//! and the hand-over of the pose and the face weights (`apply`, for each entity between its clip and what is set by
//! hand: interactions, IK targets, rag dolls and `set_morph_weights` all come later and win).
//!
//! Within `character_life_distance` people blink and look about; expressions, speech, breath and swaying fade in from
//! half of it. Nothing runs beyond it, nor out of view (but for the few metres round the camera).

pub mod act;

use crate::anim::{Model, Trs};
use crate::engine::Engine;
use crate::skeleton::Xf;
use act::{Around, Doing, Life, Rig};
use glam::Vec3;
use rustc_hash::FxHashMap;
use std::sync::Arc;

/// Out of view, people this near (metres) go on living: the camera may turn, and their shadows move.
const ALWAYS: f32 = 8.0;
/// Others are looked at from here (metres).
const SIGHT: f32 = 6.5;
/// The player is noticed from here (metres).
const NOTICE: f32 = 4.5;

/// Somebody near, this frame.
struct Seen {
    rig: Arc<Rig>,
    place: Xf,
    /// how much detail shows (0 blinks and gaze only .. 1)
    near: f32,
    around: Around,
    doing: Doing,
}

/// Where an animated entity is when it is near enough to matter.
pub struct Near {
    place: Xf,
    body: usize,
    dist: f32,
}

#[derive(Default)]
pub struct World {
    /// by model key, with the model it was made from (a model loaded again gets a new one)
    rigs: FxHashMap<String, (usize, Option<Arc<Rig>>)>,
    lives: FxHashMap<u32, Life>,
    seen: FxHashMap<u32, Seen>,
    /// where they were, and how fast they go
    was: FxHashMap<u32, (Vec3, f32)>,
    /// milliseconds of this tick
    pub ms: f32,
}

impl World {
    pub fn len(&self) -> usize {
        self.seen.len()
    }
    pub fn has(&self, id: u32) -> bool {
        self.seen.contains_key(&id)
    }
}

/// Whether (and where) entity `x` is near enough to live, from what the last picture saw of it.
pub fn near(e: &Engine, x: &crate::scene::Entity) -> Option<Near> {
    let reach = e.settings.character_life_distance;
    if !e.settings.character_life || reach <= 0.0 {
        return None;
    }
    let seen = e.anims.inst.get(&x.id).and_then(|i| e.skin.seen.get(&i.range.base_vertex));
    if let Some(&(inside, dist)) = seen
        && (dist > reach || !inside && dist > ALWAYS)
    {
        return None;
    }
    let (place, body) = crate::ik::placement(e, x);
    let dist = match seen {
        Some(s) => s.1,
        // (not drawn yet: from the player)
        None => (place.t - e.player_local().as_vec3()).length(),
    };
    (dist <= reach).then_some(Near { place, body, dist })
}

/// How a clip leaves the face and the head: (talks in it, how free the head is), or None for nobody at home.
fn clip_kind(clip: &str) -> Option<(bool, f32)> {
    Some(match clip {
        "idle_talk" | "sit_talk" => (true, 1.0),
        "idle_phone" | "idle_rail_call" => (true, 0.8),
        "death" => return None,
        "yes" | "idle_no" => (false, 0.5),
        "consume" | "interact" | "pickup" | "fix_kneel" | "open_chest" | "chop_tree" | "dance" | "push" => (false, 0.35),
        _ if ["farm_", "aim", "pistol_", "sword_", "shield_", "punch_", "crouch_"].iter().any(|p| clip.starts_with(p)) => (false, 0.35),
        _ if ["swim", "roll", "climb", "slide", "knock", "get_up", "hit_", "jump", "fall", "land", "throw", "zombie"].iter().any(|p| clip.starts_with(p)) => (false, 0.0),
        _ => (false, 1.0),
    })
}

/// (their id, for chance: two people from one model do not blink together)
fn seed(id: u32) -> u64 {
    (id as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15)
}

/// Before the poses: who is near, and what is going on between them. `list`: animated entities by id, model key, clip
/// and place.
pub fn frame<'a>(e: &mut Engine, list: impl Iterator<Item = (u32, &'a str, &'a str, &'a Option<Near>)>, dt: f32) {
    let t0 = crate::perf::Stopwatch::new();
    let mut w = std::mem::take(&mut e.charlife);
    w.seen.clear();
    let time = e.time;
    let body_entity = e.character.body_entity;
    let reach = e.settings.character_life_distance;
    struct One {
        id: u32,
        body: usize,
        /// eyes and the way they face, site frame
        eyes: Vec3,
        ahead: Vec3,
        clip_talk: bool,
        alone: bool,
        talk: f32,
        partner: Option<usize>,
        speed: f32,
    }
    let mut all: Vec<One> = vec![];
    let mut was = FxHashMap::default();
    for (id, mesh, clip, near) in list {
        let Some(n) = near else { continue };
        let Some(Ok(model)) = e.anims.models.get(mesh) else { continue };
        let key = Arc::as_ptr(model) as usize;
        let kept = w.rigs.get(mesh).filter(|r| r.0 == key).map(|r| r.1.clone());
        let rig = kept.unwrap_or_else(|| {
            let made = rig_of(model).map(Arc::new);
            w.rigs.insert(mesh.to_string(), (key, made.clone()));
            made
        });
        let calls = e.carry.calls(id);
        let (Some(rig), Some((talks, free))) = (rig, if calls { Some((true, 0.8)) } else { clip_kind(clip) }) else { continue };
        if e.anims.ragdolls.active(id) {
            continue;
        }
        let speed = match w.was.get(&id) {
            Some(&(p, v)) if dt > 1e-4 => {
                let now = (n.place.t - p).with_y(0.0).length() / dt;
                // (put somewhere else, not walked there)
                if now > 14.0 { 0.0 } else { v + (now - v) * (1.0 - (-dt / 0.12f32).exp()) }
            }
            Some(&(_, v)) => v,
            None => 0.0,
        };
        was.insert(id, (n.place.t, speed));
        let eyes = n.place.point(w.lives.get(&id).map_or(rig.eyes_at_rest, |l| l.eyes));
        let full = (reach * 0.5).max(0.1);
        let near = 1.0 - act::smooth((n.dist - full * 0.8) / (full * 0.2));
        let ahead = (n.place.r * Vec3::Z).with_y(0.0).normalize_or(Vec3::Z);
        all.push(One { id, body: n.body, eyes, ahead, clip_talk: talks, alone: calls || clip.contains("phone") || clip.contains("call"), talk: 0.0, partner: None, speed });
        w.seen.insert(id, Seen { rig, place: n.place, near, around: Around::default(), doing: Doing { speed, free, player: Some(id) == body_entity, ..Default::default() } });
    }
    w.was = was;
    w.lives.retain(|id, _| w.seen.contains_key(id));
    if all.is_empty() {
        w.ms = t0.ms();
        e.charlife = w;
        return;
    }
    // --- who speaks a line of dialogue (by entity, or by the name of one)
    let lines = crate::audio::speaking(e);
    if !lines.is_empty() {
        let c = e.scripts.ctx.borrow();
        for (name, ent) in lines {
            let id = ent.or_else(|| c.entities.iter().find(|x| x.name.eq_ignore_ascii_case(&name)).map(|x| x.id));
            if let Some(o) = all.iter_mut().find(|o| Some(o.id) == id) {
                o.talk = 1.0;
            }
        }
    }
    // --- who talks with whom: people who stand close and face one another
    let faces = |a: &One, to: Vec3, within: f32| {
        let d = (to - a.eyes).with_y(0.0);
        a.ahead.dot(d) >= within.cos() * d.length()
    };
    // (who is within sight of whom, looked up once: in a crowd nearly everybody is too far off to matter)
    let at: Vec<Vec3> = all.iter().map(|o| o.eyes).collect();
    let mut close: Vec<u32> = vec![];
    let mut first = Vec::with_capacity(all.len() + 1);
    for (i, me) in at.iter().enumerate() {
        first.push(close.len());
        close.extend(at.iter().enumerate().filter(|(j, p)| *j != i && p.distance_squared(*me) < SIGHT * SIGHT).map(|(j, _)| j as u32));
    }
    first.push(close.len());
    let round = |i: usize| close[first[i]..first[i + 1]].iter().map(|&j| j as usize);
    let face_to_face = |i: usize, j: usize| {
        let (a, b) = (&all[i], &all[j]);
        let d = (a.eyes - b.eyes).with_y(0.0).length();
        a.body == b.body && d < 2.8 && a.speed < 0.4 && b.speed < 0.4 && faces(a, b.eyes, 1.15) && faces(b, a.eyes, 1.15)
    };
    let talks = |o: &One| o.clip_talk || o.talk > 0.0;
    let mut found = vec![(0.0f32, None); all.len()];
    for i in 0..all.len() {
        let me = &all[i];
        if me.alone {
            continue;
        }
        let mut best = (f32::MIN, None);
        for j in round(i).filter(|&j| face_to_face(i, j)) {
            let o = &all[j];
            // (nobody talks here: they only stand near each other)
            if o.alone || !talks(me) && !talks(o) {
                continue;
            }
            // whoever has the word; who has it looks from one to the other
            let word = o.talk > 0.0 || o.clip_talk && (!me.clip_talk || act::has_the_word(o.id, me.id, time));
            let turn = act::chance(seed(me.id) ^ o.id as u64, 200, (time / 5.0) as i64);
            let score = word as u8 as f32 * 2.0 + turn - (me.eyes - o.eyes).length() * 0.4;
            if score > best.0 {
                best = (score, Some(j));
            }
        }
        let talk = match best.1 {
            _ if me.talk > 0.0 => 1.0,
            _ if !me.clip_talk => 0.0,
            Some(j) => (all[j].talk <= 0.0 && (!all[j].clip_talk || act::has_the_word(me.id, all[j].id, time))) as u8 as f32,
            None => 1.0,
        };
        found[i] = (talk, best.1);
    }
    for (i, (talk, partner)) in found.into_iter().enumerate() {
        let o = &mut all[i];
        (o.talk, o.partner) = (talk, partner);
        if o.alone {
            // (the other end of the line has its say as well)
            o.talk = act::has_the_word(o.id, u32::MAX, time) as u8 as f32;
        }
    }
    // --- the player: their body's eyes in third person, the camera in first
    let fb = e.frame_body;
    let player = match body_entity.and_then(|id| all.iter().find(|o| o.id == id)) {
        Some(o) => o.eyes,
        None => {
            let site = e.site();
            site.to_local(e.player.eye()).as_vec3()
        }
    };
    // --- where the sun stands, in the world's frame, and how bright it is under these clouds
    let (sun, bright) = {
        let (site, at) = (e.site(), e.player.eye());
        let way = e.cosmos.sky(e.utime(), fb, at).sun_dir;
        let high = way.dot(at.normalize_or(glam::DVec3::Y)) as f32;
        let sun = (site.to_local(at + way) - site.to_local(at)).as_vec3().normalize_or(Vec3::Y);
        (sun, act::smooth((high - 0.05) / 0.25) * (1.0 - act::smooth((e.settings.cloud_cover - 0.45) / 0.4)))
    };
    // --- what each of them sees
    for i in 0..all.len() {
        let me = &all[i];
        let Some(s) = w.seen.get_mut(&me.id) else { continue };
        let local = |p: Vec3| s.place.inv_point(p);
        let mut around = Around::default();
        around.partner = me.partner.map(|j| (local(all[j].eyes), all[j].id));
        if Some(me.id) != body_entity && me.body == fb && (player - me.eyes).with_y(0.0).length() < NOTICE && (player.y - me.eyes.y).abs() < 2.5 && faces(me, player, 1.35) {
            around.player = Some(local(player));
        }
        let mut best = SIGHT;
        for j in round(i) {
            let o = &all[j];
            let d = (o.eyes - me.eyes).length();
            if Some(j) != me.partner && Some(o.id) != body_entity && d < best && o.body == me.body && faces(me, o.eyes, 1.1) {
                best = d;
                around.other = Some((local(o.eyes), o.id));
            }
        }
        if let Some((p, wt)) = e.interact.layers.get(&me.id).and_then(|l| l.look)
            && wt > 0.3
        {
            around.must = Some(local(p));
        }
        // (whoever reads their phone looks at nothing else)
        if let Some(p) = e.carry.reads(me.id) {
            around.must = Some(p);
        }
        // (a look set with set_ik_target is IK's own business, eyes and all)
        if e.anims.ik.ents.get(&me.id).is_some_and(|k| k.targets.iter().any(|t| matches!(t.chain.as_str(), "head" | "look"))) {
            s.doing.free = 0.0;
        }
        let heard = me.partner.is_some_and(|j| all[j].talk > 0.0);
        (s.doing.talk, s.doing.listen) = (me.talk, if heard && me.talk <= 0.0 { 1.0 } else { 0.0 });
        // (from behind it does not reach the eyes, the light ground still does)
        around.glare = bright * (0.35 + 0.65 * act::smooth((me.ahead.dot(sun) + 0.35) / 0.8));
        s.around = around;
    }
    w.ms = t0.ms();
    e.charlife = w;
}

fn rig_of(model: &Model) -> Option<Rig> {
    let style = model.clips.iter().find_map(|c| c.lazy.as_ref())?.style();
    Rig::new(&model.names, model.rest_pose(), |n| model.parent(n), &model.morph_names, style)
}

/// Let entity `id` live for this frame: its pose is moved, and the weights its face gets (morph target, weight) over
/// its clip's are returned (empty when it is not near).
pub fn apply(e: &mut Engine, id: u32, pose: &mut [Trs]) -> Vec<(usize, f32)> {
    let time = e.time;
    let w = &mut e.charlife;
    let Some(s) = w.seen.get(&id) else { return vec![] };
    let t0 = crate::perf::Stopwatch::new();
    let life = w.lives.entry(id).or_default();
    let face = act::act(&s.rig, seed(id), time, &s.around, &s.doing, s.near, life, pose);
    let out = s.rig.shapes.iter().filter(|(k, _)| face[*k] > 1e-3).map(|&(k, m)| (m, face[k])).collect();
    w.ms += t0.ms();
    out
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
