//! Contextual character interactions: a character (the player or any entity, NPCs too) walks to an
//! interaction point, turns, and uses the thing: opens a door and walks through it, sits on a chair or bench,
//! gets into a vehicle (hands on the wheel, feet on the pedals) and out again, picks something up and carries it
//! (one hand or two, slower), drops or throws it, talks to someone (heads turn to each other); it steps over or
//! vaults low obstacles in its way, and characters look at whoever is speaking a line of dialogue.
//!
//! - `points.rs`: what an entity offers (data `interactions`, else found from its name, tags, placement rule,
//!   door and seat data, mass) and the pure geometry (door hinges, seat points, vehicle seats, obstacle detection).
//! - `pose.rs`: procedural poses (sit, bend, carry, step) and IK reaches, for any humanoid, so a model needs no
//!   special clips; a point may name a clip (`anim`) for entity actors that have one.
//!
//! Each session runs approach -> align -> enter -> hold -> exit. The player gets the `{interact}` prompt near a
//! point it faces (the `interact` action, E / pad west; defined when missing) and V gets in and out of cars with
//! the animation in third person. Tools `define_interaction`, `list_interactions`, `interact`, `interaction_state`;
//! Rhai `interact(actor, target)`; events `interaction_started`, `interaction_finished`. Docs: docs/INTERACTIONS.md.

pub mod points;
pub mod pose;

use crate::engine::Engine;
use glam::{DVec3, Quat, Vec3};
use points::{Frame, Point};
use pose::Layer;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Who does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Actor {
    Player,
    Ent(u32),
}

/// What is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Ent(u32),
    Vehicle(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Approach,
    Align,
    Enter,
    Hold,
    Exit,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Phase::Approach => "approach",
            Phase::Align => "align",
            Phase::Enter => "enter",
            Phase::Hold => "hold",
            Phase::Exit => "exit",
        }
    }
}

struct Carry {
    two: bool,
    was_dynamic: bool,
    was_collider: bool,
    size: Vec3,
}

/// One character using one thing.
pub struct Session {
    pub actor: Actor,
    pub target: Target,
    pub point: Point,
    pub phase: Phase,
    /// seconds in this phase, and in all
    pub t: f32,
    pub total: f32,
    /// the actor's feet and yaw when the phase began
    from: Vec3,
    from_yaw: f32,
    /// approach point and yaw worked out at the start (pickups and people move)
    goal: Option<(Vec3, f32)>,
    pub layer: Layer,
    /// where the player's body is drawn (feet, model yaw) while it sits
    pub place: Option<(Vec3, f32)>,
    nav: bool,
    pub stop: bool,
    pub throw: bool,
    /// door: walk through after opening; the door's opening (from, to)
    pub pass: bool,
    door: Option<(f32, f32)>,
    /// a corner to walk round first (the target's own frame)
    via: Option<Vec3>,
    carry: Option<Carry>,
    saved_anim: Option<(String, bool)>,
    saved_snap: Option<bool>,
}

/// A step over or vault in progress (the player).
pub struct Vault {
    from: Vec3,
    to: Vec3,
    top: Vec3,
    height: f32,
    t: f32,
    dur: f32,
    kind: &'static str,
    yaw: f32,
}

/// Every interaction going on.
#[derive(Default)]
pub struct Interact {
    pub sessions: Vec<Session>,
    /// this frame's pose layer of each character (entity id, or ragdoll::PLAYER for the mannequin)
    pub layers: HashMap<u32, Layer>,
    /// what the player's prompt points at: (target, point id, prompt)
    pub focus: Option<(Target, String, String)>,
    prev_down: bool,
    defined: bool,
    pub vault: Option<Vault>,
    /// (who looks, at whom) from dialogue, for interaction_state
    pub looks: Vec<(Value, Value)>,
    vehicle_points: HashMap<u32, Vec<Point>>,
    prompt_up: bool,
}

impl Interact {
    /// Is this entity in the middle of an interaction (using something, or being talked to)?
    pub fn holds(&self, id: u32) -> bool {
        self.sessions.iter().any(|s| matches!(s.actor, Actor::Ent(a) if a == id) || s.point.kind == "talk" && matches!(s.target, Target::Ent(t) if t == id))
    }

    /// Does this character have a pose layer this frame?
    pub fn posing(&self, id: u32) -> bool {
        self.layers.contains_key(&id)
    }
}

const PROMPT_ID: &str = "char_interact";
const WALK: f32 = 1.4;

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn r2(x: f32) -> f64 {
    (x as f64 * 100.0).round() / 100.0
}

fn v3j(v: Vec3) -> Value {
    json!([r2(v.x), r2(v.y), r2(v.z)])
}

fn actor_json(a: Actor) -> Value {
    match a {
        Actor::Player => json!("player"),
        Actor::Ent(id) => json!(id),
    }
}

fn target_json(t: Target) -> Value {
    match t {
        Target::Ent(id) => json!({"entity": id}),
        Target::Vehicle(id) => json!({"vehicle": id}),
    }
}

// ------------------------------------------------------------------ the world, read and written

/// The key of a character's pose layer.
fn layer_key(e: &Engine, a: Actor) -> u32 {
    match a {
        Actor::Player => crate::ragdoll::player_key(e),
        Actor::Ent(id) => id,
    }
}

fn entity(e: &Engine, id: u32) -> Option<crate::scene::Entity> {
    e.scripts.ctx.borrow().entities.iter().find(|x| x.id == id).cloned()
}

fn body_of(e: &Engine, ent: &crate::scene::Entity) -> usize {
    e.body_index(&ent.body).unwrap_or(e.cosmos.home)
}

fn ent_pos(e: &Engine, ent: &crate::scene::Entity) -> Vec3 {
    let mut p = Vec3::from(ent.position);
    if ent.snap_to_ground {
        p.y += e.ground_on(body_of(e, ent), p.x as f64, p.z as f64);
    }
    p
}

/// A character's feet (site frame) and model yaw (radians; 0 faces +Z).
fn actor_xf(e: &Engine, a: Actor) -> Option<(Vec3, f32)> {
    match a {
        Actor::Player => {
            let site = e.sites[e.frame_body];
            let (ex, _, ez) = site.axes_at(e.player.pos);
            let f = e.character.facing;
            Some((site.to_local(e.player.pos).as_vec3(), f.dot(ex).atan2(f.dot(ez)) as f32))
        }
        Actor::Ent(id) => {
            let ent = entity(e, id)?;
            Some((ent_pos(e, &ent), ent.rotation[0].to_radians()))
        }
    }
}

/// Put a character's feet at `feet` (site frame), facing model yaw `yaw`, moving at `vel` (for its animation).
fn set_actor(e: &mut Engine, a: Actor, feet: Vec3, yaw: f32, vel: Vec3) {
    match a {
        Actor::Player => {
            let site = e.sites[e.frame_body];
            let pb = site.to_body(feet.as_dvec3());
            let (ex, eu, ez) = site.axes_at(pb);
            e.player.pos = pb;
            e.player.up = eu;
            let f = ex * yaw.sin() as f64 + ez * yaw.cos() as f64;
            e.character.facing = f;
            e.player.vel = ex * vel.x as f64 + eu * vel.y as f64 + ez * vel.z as f64;
        }
        Actor::Ent(id) => {
            let ground = {
                let c = e.scripts.ctx.borrow();
                c.entities.iter().find(|x| x.id == id).map(|x| (x.snap_to_ground, body_of(e, x)))
            };
            let Some((snap, b)) = ground else { return };
            let g = if snap { e.ground_on(b, feet.x as f64, feet.z as f64) } else { 0.0 };
            let mut c = e.scripts.ctx.borrow_mut();
            if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
                x.position = [feet.x, feet.y - g, feet.z];
                x.rotation[0] = yaw.to_degrees();
                if x.dynamic {
                    x.velocity = vel.to_array();
                }
            }
        }
    }
}

fn ground_at(e: &Engine, a: Actor, p: Vec3) -> f32 {
    let b = match a {
        Actor::Player => e.frame_body,
        Actor::Ent(id) => entity(e, id).map(|x| body_of(e, &x)).unwrap_or(e.frame_body),
    };
    e.ground_on(b, p.x as f64, p.z as f64)
}

/// Height of a character's hips above its feet, metres.
fn hip_height(e: &mut Engine, a: Actor) -> f32 {
    let mesh_scale = match a {
        Actor::Player if e.character.body_model().is_empty() => return 0.95 * e.character.cfg.scale,
        Actor::Player => Some((e.character.body_model().to_string(), e.character.cfg.scale)),
        Actor::Ent(id) => entity(e, id).map(|x| (x.mesh.clone(), (x.scale[0] + x.scale[1] + x.scale[2]) / 3.0)),
    };
    let Some((mesh, s)) = mesh_scale else { return 0.95 };
    let Ok(model) = e.anims.model(&mesh) else { return 0.95 * s };
    match crate::ik::rig_for(&mut e.anims.ik, &mesh, &model, None) {
        Ok(r) if r.map.get("hips").is_some() => {
            let h = r.rest_world[r.map.get("hips").unwrap()].t.y;
            let floor = ["foot_l", "foot_r", "toes_l", "toes_r"].iter().filter_map(|b| r.map.get(b)).map(|n| r.rest_world[n].t.y).fold(f32::INFINITY, f32::min);
            ((h - floor.min(h - r.leg_len)) * s).max(0.2)
        }
        _ => 0.95 * s,
    }
}

/// A target's frame, centre and the size of its box (metres).
fn frame_of(e: &Engine, t: Target) -> Option<(Frame, Vec3, Vec3, Vec3)> {
    match t {
        Target::Ent(id) => {
            let ent = entity(e, id)?;
            let mut p = ent_pos(e, &ent);
            let mut r = ent.rotation_quat();
            // a door's points stay where its closed leaf is
            if let Some(c) = ent.data.get("door").and_then(|d| d.get("closed")).and_then(|v| serde_json::from_value::<[f32; 4]>(v.clone()).ok()) {
                p = Vec3::new(c[0], c[1], c[2]);
                if ent.snap_to_ground {
                    p.y += e.ground_on(body_of(e, &ent), p.x as f64, p.z as f64);
                }
                r = Quat::from_rotation_y(c[3].to_radians());
            }
            let lb = crate::placement::local_box(e, &ent);
            let s = Vec3::from(ent.scale);
            let (lo, hi) = (lb.min * s, lb.max * s);
            Some((Frame { o: p, r }, p + r * ((lo + hi) * 0.5), lo, hi))
        }
        Target::Vehicle(id) => {
            let v = e.vehicles.get(id)?;
            if v.body != e.frame_body {
                return None;
            }
            let (f, o) = crate::vehicle::editor::car_frame(&v.sim);
            let r = Quat::from_mat3(&f.as_mat3()).normalize();
            // the car's box in its own frame, from its nodes
            let inv = f.transpose();
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for x in &v.sim.x {
                let l = (inv * (*x - o)).as_vec3();
                lo = lo.min(l);
                hi = hi.max(l);
            }
            if lo.x > hi.x {
                (lo, hi) = (Vec3::splat(-1.0), Vec3::splat(1.0));
            }
            Some((Frame { o: o.as_vec3(), r }, v.sim.com.as_vec3(), lo, hi))
        }
    }
}

fn humanoid_entity(e: &Engine, ent: &crate::scene::Entity) -> bool {
    e.anims.inst.contains_key(&ent.id) && e.anims.ik.rigs.get(&ent.mesh).is_some_and(|r| r.map.is_humanoid())
}

/// The kind an entity offers by itself (door, sit, pickup, talk), if any.
fn kind_of(e: &Engine, ent: &crate::scene::Entity) -> Option<&'static str> {
    if Some(ent.id) == e.character.body_entity || ent.hidden || ent.mesh.starts_with("tree:") || ent.mesh.starts_with("arch:") {
        return None;
    }
    let rules = crate::placement::rules();
    let rule = rules.rules.get(rules.choose(ent)).map(|r| r.name.clone()).unwrap_or_default();
    let mass = if ent.dynamic { crate::physics::mass_props(ent).mass as f32 } else { 0.0 };
    points::classify(&ent.name, &ent.tags, &ent.mesh, &ent.data, &rule, ent.dynamic, mass, humanoid_entity(e, ent))
}

/// The points a target offers: its own (`data.interactions`) or the ones found from what it is.
fn points_of(e: &mut Engine, t: Target) -> Vec<Point> {
    match t {
        Target::Ent(id) => {
            let Some(ent) = entity(e, id) else { return vec![] };
            if let Some(list) = ent.data.get("interactions").and_then(Value::as_array) {
                return list.iter().filter_map(|v| Point::parse(v).ok()).collect();
            }
            let Some(kind) = kind_of(e, &ent) else { return vec![] };
            let lb = crate::placement::local_box(e, &ent);
            let s = Vec3::from(ent.scale);
            points::auto_points(kind, lb.min * s, lb.max * s, &ent.data)
        }
        Target::Vehicle(id) => {
            if let Some(p) = e.interact.vehicle_points.get(&id) {
                return p.clone();
            }
            let Some(v) = e.vehicles.get(id) else { return vec![] };
            let p = points::vehicle_points(&crate::vehicle::editor::seats_json(v));
            e.interact.vehicle_points.insert(id, p.clone());
            p
        }
    }
}

// ------------------------------------------------------------------ starting and stopping

/// Start a character using a point of a target. Returns the session's description.
pub fn start(e: &mut Engine, actor: Actor, target: Target, point: Option<&str>, opts: &Value) -> Result<Value, String> {
    if let Actor::Ent(id) = actor {
        if entity(e, id).is_none() {
            return Err(format!("no entity {id} (actor)"));
        }
        if Target::Ent(id) == target {
            return Err("an actor cannot use itself".into());
        }
    }
    if e.interact.sessions.iter().any(|s| s.actor == actor && !(s.point.kind == "pickup" && s.phase == Phase::Hold)) {
        return Err(format!("{} is busy with an interaction: interact {{actor, action: \"stop\"}} first", actor_json(actor)));
    }
    if let Target::Ent(tid) = target
        && e.interact.sessions.iter().any(|s| s.target == target && matches!(s.point.kind.as_str(), "pickup" | "sit") && s.point.id == point.unwrap_or(&s.point.id)) {
            return Err(format!("entity {tid} is in use"));
        }
    let pts = points_of(e, target);
    if pts.is_empty() {
        return Err(format!("{} offers no interaction (no data.interactions, and it is not a door, seat, vehicle, pickup or person; define_interaction adds points)", target_json(target)));
    }
    let (frame, centre, _, _) = frame_of(e, target).ok_or("the target is not on this body")?;
    let (feet, _) = actor_xf(e, actor).ok_or("no actor")?;
    let p = match point {
        Some(id) => pts.iter().find(|p| p.id == id).cloned().ok_or_else(|| format!("no point '{id}' on it (points: {})", pts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>().join(", ")))?,
        // the nearest free one
        None => pts
            .iter()
            .filter(|p| !e.interact.sessions.iter().any(|s| s.target == target && s.point.id == p.id))
            .min_by(|a, b| frame.point(a.approach).distance(feet).total_cmp(&frame.point(b.approach).distance(feet)))
            .cloned()
            .ok_or("every point is in use")?,
    };
    let far = frame.point(p.approach).with_y(0.0).distance(feet.with_y(0.0));
    let nav = matches!(actor, Actor::Ent(id) if e.nav.agents.contains_key(&id));
    if far > 40.0 || (far > 15.0 && !nav) {
        return Err(format!("the actor is {far:.0} m from the point: walk closer first (at most 15 m, 40 m for an NPC that finds its way)"));
    }
    // pickups and people are approached from where the actor is
    let goal = match p.kind.as_str() {
        "pickup" => {
            let mut away = (feet - centre).with_y(0.0).normalize_or(-frame.dir(0.0));
            if away == Vec3::ZERO {
                away = Vec3::Z;
            }
            let reach = 0.45 + frame_of(e, target).map(|f| (f.3 - f.2).with_y(0.0).max_element() * 0.5).unwrap_or(0.2);
            Some((centre.with_y(feet.y) + away * reach, points::model_yaw(-away)))
        }
        _ => None,
    };
    let mut s = Session {
        actor,
        target,
        point: p,
        phase: Phase::Approach,
        t: 0.0,
        total: 0.0,
        from: feet,
        from_yaw: 0.0,
        goal,
        layer: Layer::default(),
        place: None,
        nav: false,
        stop: false,
        throw: false,
        pass: opts.get("pass").and_then(Value::as_bool).unwrap_or(true),
        door: None,
        via: None,
        carry: None,
        saved_anim: None,
        saved_snap: None,
    };
    if let Actor::Ent(id) = actor
        && nav {
            // the NPC walks with its own pathfinding when it is far, else stops what it was doing
            let (a, _) = goal_of(e, &s).unwrap_or((feet, 0.0));
            if far > 2.5 {
                crate::navmap_api::npc_behave(e, &json!({"id": id, "goto": [a.x, a.z]}))?;
                s.nav = true;
            } else {
                let _ = crate::navmap_api::npc_behave(e, &json!({"id": id, "stop": true}));
            }
        }
    let out = json!({"actor": actor_json(actor), "target": target_json(target), "point": s.point.id, "kind": s.point.kind, "distance_m": r2(far)});
    let now = e.time;
    e.agent.emit(now, "interaction_started", out.clone());
    e.interact.sessions.push(s);
    Ok(out)
}

/// The approach point and the yaw to face there (site frame, model yaw).
fn goal_of(e: &Engine, s: &Session) -> Option<(Vec3, f32)> {
    if let Some(g) = s.goal {
        return Some(g);
    }
    let (f, _, _, _) = frame_of(e, s.target)?;
    Some((f.point(s.point.approach), points::model_yaw(f.dir(s.point.facing))))
}

/// Ask a character's session to end (stand up, get out, drop).
pub fn stop(e: &mut Engine, actor: Actor, throw: bool) -> Result<Value, String> {
    let i = e.interact.sessions.iter().position(|s| s.actor == actor).ok_or(format!("{} has no interaction", actor_json(actor)))?;
    // not there yet: just stop walking
    if matches!(e.interact.sessions[i].phase, Phase::Approach | Phase::Align) {
        let (point, kind) = (e.interact.sessions[i].point.id.clone(), e.interact.sessions[i].point.kind.clone());
        finish(e, i, "stopped");
        return Ok(json!({"actor": actor_json(actor), "point": point, "kind": kind, "stopped": true}));
    }
    let s = &mut e.interact.sessions[i];
    s.stop = true;
    s.throw = throw;
    let (point, kind) = (s.point.id.clone(), s.point.kind.clone());
    let vehicle_driving = matches!(s.target, Target::Vehicle(v) if e.vehicles.driving == Some(v)) && actor == Actor::Player && s.phase == Phase::Hold;
    if vehicle_driving {
        vehicle_exit(e);
    }
    Ok(json!({"actor": actor_json(actor), "point": point, "kind": kind, "stopping": true}))
}

fn finish(e: &mut Engine, i: usize, result: &str) {
    let s = e.interact.sessions.remove(i);
    if let (true, Actor::Ent(id)) = (s.nav, s.actor) {
        let _ = crate::navmap_api::npc_behave(e, &json!({"id": id, "stop": true}));
    }
    // put back what the session changed
    if let Actor::Ent(id) = s.actor {
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
            if let Some((a, once)) = &s.saved_anim {
                x.animation = a.clone();
                x.animation_once = *once;
            }
            if let Some(snap) = s.saved_snap
                && snap && !x.snap_to_ground {
                    x.snap_to_ground = true;
                    x.position[1] = 0.0;
                }
        }
    }
    if let (Some(c), Target::Ent(id)) = (&s.carry, s.target) {
        let mut cx = e.scripts.ctx.borrow_mut();
        if let Some(x) = cx.entities.iter_mut().find(|x| x.id == id) {
            x.dynamic = c.was_dynamic;
            x.collider = c.was_collider;
        }
    }
    let now = e.time;
    e.agent.emit(now, "interaction_finished", json!({"actor": actor_json(s.actor), "target": target_json(s.target), "point": s.point.id, "kind": s.point.kind, "result": result, "seconds": r2(s.total)}));
}

// ------------------------------------------------------------------ hooks for the rest of the engine

/// Is the player's movement taken over (walking to a point, sitting, getting in, vaulting)?
pub fn player_locked(e: &Engine) -> bool {
    e.interact.vault.is_some() || e.interact.sessions.iter().any(|s| s.actor == Actor::Player && !(s.point.kind == "pickup" && s.phase == Phase::Hold))
}

/// Where the player's body is drawn while an interaction places it (a seat, a car).
pub fn place_override(e: &Engine) -> Option<crate::skeleton::Xf> {
    let (feet, yaw) = e.interact.sessions.iter().find(|s| s.actor == Actor::Player)?.place?;
    Some(crate::skeleton::Xf { t: feet, r: Quat::from_rotation_y(yaw), s: 1.0 })
}

/// The player sits in a vehicle with its body shown (third person).
pub fn seated_in_vehicle(e: &Engine) -> bool {
    e.interact.sessions.iter().any(|s| s.actor == Actor::Player && matches!(s.target, Target::Vehicle(_)) && s.place.is_some())
}

/// Movement speed multiplier while carrying (two hands: 0.6).
pub fn speed_factor(e: &Engine) -> f64 {
    match e.interact.sessions.iter().find(|s| s.actor == Actor::Player && s.phase == Phase::Hold).and_then(|s| s.carry.as_ref()) {
        Some(c) if c.two => 0.6,
        Some(_) => 0.9,
        None => 1.0,
    }
}

/// V while walking (third person): walk to the nearest vehicle's driver door and get in. None: not handled here
/// (first person, interactions off, no seats): the caller seats the player at once.
pub fn vehicle_enter(e: &mut Engine) -> Option<Result<String, String>> {
    if !e.settings.char_interactions || e.settings.view != "third" || e.interact.sessions.iter().any(|s| s.actor == Actor::Player) {
        return None;
    }
    let site = e.sites[e.frame_body];
    let me = site.to_local(e.player.pos);
    let id = e.vehicles.list.iter().filter(|v| v.body == e.frame_body && v.sim.com.distance(me) < 12.0).min_by(|a, b| a.sim.com.distance(me).total_cmp(&b.sim.com.distance(me))).map(|v| v.id)?;
    let pts = points_of(e, Target::Vehicle(id));
    let driver = pts.iter().find(|p| p.id == "driver").or(pts.first())?.id.clone();
    Some(start(e, Actor::Player, Target::Vehicle(id), Some(&driver), &json!({})).map(|_| format!("getting into vehicle {id}")))
}

/// V while driving after getting in with the animation: get out the same way. False: not handled here.
pub fn vehicle_exit(e: &mut Engine) -> bool {
    let Some(i) = e.interact.sessions.iter().position(|s| s.actor == Actor::Player && matches!(s.target, Target::Vehicle(_)) && s.phase == Phase::Hold) else { return false };
    crate::vehicle::world::exit(e);
    let s = &mut e.interact.sessions[i];
    s.phase = Phase::Exit;
    s.t = 0.0;
    true
}

// ------------------------------------------------------------------ every frame

/// Every frame: scripts' requests, the player's prompt and press, vaulting, every session, conversations.
pub fn tick(e: &mut Engine, dt: f32, input: &crate::player::Input) {
    script_requests(e);
    if e.settings.char_interactions && !e.interact.defined {
        e.interact.defined = true;
        if !e.input_map.custom.contains_key("interact") && !crate::input::BUILTIN.iter().any(|b| b.0 == "interact") {
            let _ = e.input_map.define("interact", &["key:e".into(), "pad:west".into()], "use the thing in front of you (doors, seats, vehicles, pickups, people)");
        }
    }
    let down = e.input_map.down("interact");
    let pressed = down && !e.interact.prev_down;
    e.interact.prev_down = down;
    player_prompt(e, pressed, input);
    vault_tick(e, dt, input);
    let mut layers: HashMap<u32, Layer> = HashMap::new();
    let mut i = 0;
    while i < e.interact.sessions.len() {
        match advance(e, i, dt) {
            Ok(true) => finish(e, i, "done"),
            Err(why) => finish(e, i, &why),
            Ok(false) => {
                let s = &e.interact.sessions[i];
                let k = layer_key(e, s.actor);
                layers.insert(k, s.layer.clone());
                // the person talked to looks back
                if s.point.kind == "talk"
                    && let (Target::Ent(t), Some((feet, _))) = (s.target, actor_xf(e, s.actor)) {
                        layers.entry(t).or_default().look = Some((feet + Vec3::Y * 1.6, 1.0));
                    }
                i += 1;
            }
        }
    }
    if let Some(v) = &e.interact.vault {
        let mut l = Layer { step: 1.0, step_phase: v.t / v.dur, vault: v.kind == "vault", ..Default::default() };
        if l.vault {
            let u = v.t / v.dur;
            let w = (1.0 - ((u - 0.35) / 0.25).abs()).clamp(0.0, 1.0);
            l.reaches.push(("hand_l".into(), v.top, w));
        }
        layers.insert(crate::ragdoll::player_key(e), l);
    }
    conversations(e, &mut layers);
    for k in layers.keys() {
        if *k != crate::ragdoll::PLAYER {
            e.anims.wanted.insert(*k);
        }
    }
    e.interact.layers = layers;
}

/// The player's prompt: the point it faces, shown with the {interact} button; a press uses it.
fn player_prompt(e: &mut Engine, pressed: bool, input: &crate::player::Input) {
    let busy = e.interact.sessions.iter().find(|s| s.actor == Actor::Player).map(|s| (s.phase, s.point.kind.clone()));
    // a press while sitting, carrying or talking ends it (aiming while carrying throws)
    if pressed && let Some((ph, kind)) = &busy {
        if *ph == Phase::Hold {
            let _ = stop(e, Actor::Player, kind == "pickup" && input.aim);
        }
        return;
    }
    let can = e.settings.char_interactions && busy.is_none() && e.vehicles.driving.is_none() && e.interact.vault.is_none() && e.player.mode == crate::player::Mode::Walk && !crate::ragdoll::player_locked(e);
    let focus = if can { find_focus(e) } else { None };
    match &focus {
        Some((_, _, prompt)) => {
            let q = json!({"kind": "prompt", "anchor": "bottom", "offset": [0.0, -200.0], "layer": 50, "text": prompt, "fade_in": 0.12});
            let r = if e.interact.prompt_up { e.game_ui.update(PROMPT_ID, &json!({"text": prompt})) } else { e.game_ui.show(PROMPT_ID, &q) };
            e.interact.prompt_up = r.is_ok();
        }
        None if e.interact.prompt_up => {
            e.game_ui.widgets.remove(PROMPT_ID);
            e.interact.prompt_up = false;
        }
        None => {}
    }
    e.interact.focus = focus.clone();
    if pressed && let Some((t, pid, _)) = focus
        && let Err(err) = start(e, Actor::Player, t, Some(&pid), &json!({})) {
            e.console.print(format!("interact: {err}"));
        }
}

/// The point the player faces, within reach: (target, point id, prompt).
fn find_focus(e: &mut Engine) -> Option<(Target, String, String)> {
    let (me, yaw) = actor_xf(e, Actor::Player)?;
    let fwd = points::yaw_dir(yaw);
    let fb = e.frame_body;
    let near: Vec<u32> = {
        let c = e.scripts.ctx.borrow();
        c.entities
            .iter()
            .filter(|x| body_of(e, x) == fb && !x.hidden && Some(x.id) != e.character.body_entity && !x.mesh.starts_with("tree:"))
            .filter(|x| Vec3::from(x.position).with_y(0.0).distance(me.with_y(0.0)) < 4.0 + Vec3::from(x.scale).max_element())
            .map(|x| x.id)
            .take(64)
            .collect()
    };
    let busy: Vec<(Target, String)> = e.interact.sessions.iter().map(|s| (s.target, s.point.id.clone())).collect();
    let mut cands: Vec<(Vec3, Vec3, f32)> = vec![];
    let mut what: Vec<(Target, String, String)> = vec![];
    let mut add = |e: &mut Engine, t: Target| {
        let pts = points_of(e, t);
        if pts.is_empty() {
            return;
        }
        let Some((f, centre, _, _)) = frame_of(e, t) else { return };
        for p in pts {
            if busy.iter().any(|b| b.0 == t && b.1 == p.id) {
                continue;
            }
            let mut prompt = p.prompt_text();
            if p.kind == "door" && entity(e, match t { Target::Ent(i) => i, _ => 0 }).is_some_and(|x| door_open(&x) > 0.5) {
                prompt = "{interact} Close".into();
            }
            cands.push((f.point(p.approach), centre, p.radius));
            what.push((t, p.id.clone(), prompt));
        }
    };
    for id in near {
        add(e, Target::Ent(id));
    }
    let vs: Vec<u32> = e.vehicles.list.iter().filter(|v| v.body == fb && v.sim.com.as_vec3().distance(me) < 8.0).map(|v| v.id).collect();
    for v in vs {
        add(e, Target::Vehicle(v));
    }
    points::best_point(me, fwd, &cands, 70.0).map(|i| what[i].clone())
}

fn door_open(x: &crate::scene::Entity) -> f32 {
    x.data.get("door").and_then(|d| d.get("open")).and_then(Value::as_f64).unwrap_or(0.0) as f32
}

/// Turn a door entity to `open` (0 closed .. 1 open) away from `side`.
fn set_door(e: &mut Engine, id: u32, open: f32, sign: f32) {
    let width = {
        let Some(x) = entity(e, id) else { return };
        let lb = crate::placement::local_box(e, &x);
        (lb.max.x - lb.min.x) * x.scale[0].abs()
    };
    let before = entity(e, id).map_or(0.0, |x| door_open(&x));
    let mut c = e.scripts.ctx.borrow_mut();
    let Some(x) = c.entities.iter_mut().find(|x| x.id == id) else { return };
    if !x.data.is_object() {
        x.data = json!({});
    }
    if !x.data.get("door").is_some_and(Value::is_object) {
        x.data["door"] = json!({});
    }
    let closed = match x.data["door"].get("closed").and_then(|v| serde_json::from_value::<[f32; 4]>(v.clone()).ok()) {
        Some(c) => c,
        None => {
            let c = [x.position[0], x.position[1], x.position[2], x.rotation[0]];
            x.data["door"]["closed"] = json!(c);
            x.data["door"]["collider"] = json!(x.collider);
            c
        }
    };
    let hinge = points::door_hinge(&x.data);
    let angle = x.data["door"].get("open_angle").and_then(Value::as_f64).unwrap_or(95.0) as f32;
    let (p, yaw) = points::door_pose(Vec3::new(closed[0], closed[1], closed[2]), closed[3], width, hinge, open * angle * sign);
    x.position = p.to_array();
    x.rotation[0] = yaw;
    x.data["door"]["open"] = json!(r2(open));
    let was = x.data["door"].get("collider").and_then(Value::as_bool).unwrap_or(true);
    // an open door no longer blocks the doorway (the player's colliders are round)
    x.collider = was && open < 0.3;
    drop(c);
    // it leaves its frame, or falls shut
    let open = r2(open);
    let what = if before <= 0.0 && open > 0.0 {
        "door_opened"
    } else if before > 0.0 && open <= 0.0 {
        "door_closed"
    } else {
        return;
    };
    let now = e.time;
    let up = if entity(e, id).is_some_and(|x| x.snap_to_ground) { e.ground(closed[0], closed[2]) } else { 0.0 };
    let at = [closed[0], p.y + up, closed[2]];
    e.agent.emit(now, what, json!({"id": id, "position": at}));
}

/// One session's frame. Ok(true): finished.
fn advance(e: &mut Engine, i: usize, dt: f32) -> Result<bool, String> {
    let (actor, target, phase, kind) = {
        let s = &mut e.interact.sessions[i];
        s.t += dt;
        s.total += dt;
        (s.actor, s.target, s.phase, s.point.kind.clone())
    };
    let (frame, centre, lo, hi) = frame_of(e, target).ok_or("the target went away")?;
    let (feet, yaw) = actor_xf(e, actor).ok_or("the actor went away")?;
    if let Actor::Ent(id) = actor
        && e.anims.ragdolls.active(id) {
            return Err("knocked down".into());
        }
    if actor == Actor::Player && crate::ragdoll::player_locked(e) {
        return Err("knocked down".into());
    }
    let (goal, goal_yaw) = goal_of(e, &e.interact.sessions[i]).ok_or("no goal")?;
    let up = Vec3::Y;
    match phase {
        Phase::Approach => {
            let s_nav = e.interact.sessions[i].nav;
            let d = (goal - feet).with_y(0.0);
            let dist = d.length();
            if s_nav {
                let Actor::Ent(id) = actor else { unreachable!() };
                let st = e.nav.agents.get(&id).map(|a| a.state.clone());
                match st {
                    Some(crate::nav::agents::State::Failed) => return Err("could not find a way there".into()),
                    _ if dist < 0.6 => {
                        let _ = crate::navmap_api::npc_behave(e, &json!({"id": id, "stop": true}));
                        e.interact.sessions[i].nav = false;
                    }
                    Some(crate::nav::agents::State::Arrived) | Some(crate::nav::agents::State::Idle) => {
                        let _ = crate::navmap_api::npc_behave(e, &json!({"id": id, "stop": true}));
                        e.interact.sessions[i].nav = false;
                    }
                    _ => {}
                }
            } else if dist < 0.08 {
                let s = &mut e.interact.sessions[i];
                s.phase = Phase::Align;
                s.t = 0.0;
                set_actor(e, actor, feet, yaw, Vec3::ZERO);
            } else {
                // round the thing rather than through it
                if let Some(v) = e.interact.sessions[i].via
                    && (frame.point(v.to_array()) - feet).with_y(0.0).length() < 0.12 {
                        e.interact.sessions[i].via = None;
                    }
                if e.interact.sessions[i].via.is_none() {
                    e.interact.sessions[i].via = points::detour(frame.to_local(feet), frame.to_local(goal), lo, hi, 0.45);
                }
                let (d, dist) = match e.interact.sessions[i].via {
                    Some(c) => {
                        let w = (frame.point(c.to_array()) - feet).with_y(0.0);
                        (w, w.length().max(1e-3))
                    }
                    None => (d, dist),
                };
                let step = dist.min(WALK * dt);
                let dir = d / dist;
                let mut p = feet + dir * step;
                p.y = ground_at(e, actor, p);
                let ny = points::turn(yaw, points::model_yaw(dir), 7.0 * dt);
                set_actor(e, actor, p, ny, dir * WALK.min(dist / dt.max(1e-3)));
            }
            if e.interact.sessions[i].t > 25.0 {
                return Err("took too long to get there".into());
            }
        }
        Phase::Align => {
            let ny = points::turn(yaw, goal_yaw, 6.0 * dt);
            set_actor(e, actor, feet, ny, Vec3::ZERO);
            if points::yaw_diff(ny, goal_yaw).abs() < 0.02 || e.interact.sessions[i].t > 1.5 {
                let s = &mut e.interact.sessions[i];
                s.phase = Phase::Enter;
                s.t = 0.0;
                s.from = feet;
                s.from_yaw = ny;
                // a clip of the actor's own, when the point names one the model has
                if let (Actor::Ent(id), Some(clip)) = (actor, s.point.anim.clone()) {
                    let mut c = e.scripts.ctx.borrow_mut();
                    if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
                        s.saved_anim = Some((x.animation.clone(), x.animation_once));
                        x.animation = clip;
                        x.animation_once = !matches!(s.point.kind.as_str(), "sit" | "vehicle" | "talk");
                    }
                }
                if kind == "door" {
                    let Target::Ent(did) = target else { return Err("a door must be an entity".into()) };
                    let x = entity(e, did).ok_or("the door went away")?;
                    let open = door_open(&x);
                    let side = frame.to_local(feet).z.signum();
                    let side = if side == 0.0 { -1.0 } else { side };
                    let to = if open > 0.5 { 0.0 } else { 1.0 };
                    let sign = x.data.get("door").and_then(|d| d.get("sign")).and_then(Value::as_f64).map(|v| v as f32).filter(|_| open > 0.0).unwrap_or(points::push_sign(side, points::door_hinge(&x.data)));
                    let s = &mut e.interact.sessions[i];
                    s.door = Some((open, to));
                    if to == 0.0 {
                        s.pass = false;
                    }
                    let mut c = e.scripts.ctx.borrow_mut();
                    if let Some(x) = c.entities.iter_mut().find(|x| x.id == did) {
                        if !x.data.is_object() {
                            x.data = json!({});
                        }
                        if !x.data.get("door").is_some_and(Value::is_object) {
                            x.data["door"] = json!({});
                        }
                        x.data["door"]["sign"] = json!(sign);
                    }
                }
            }
        }
        Phase::Enter | Phase::Hold | Phase::Exit => {
            return perform(e, i, &kind, frame, centre, lo, hi, feet, yaw, up);
        }
    }
    let s = &mut e.interact.sessions[i];
    // reach for the handle a moment before the door
    s.layer = Layer::default();
    Ok(false)
}

/// The kind-specific part: enter, hold, exit.
#[allow(clippy::too_many_arguments)]
fn perform(e: &mut Engine, i: usize, kind: &str, frame: Frame, centre: Vec3, lo: Vec3, hi: Vec3, feet: Vec3, yaw: f32, up: Vec3) -> Result<bool, String> {
    let (actor, target, phase, t) = {
        let s = &e.interact.sessions[i];
        (s.actor, s.target, s.phase, s.t)
    };
    let dur = e.interact.sessions[i].point.perform_seconds();
    let hands: Vec<(String, Vec3)> = e.interact.sessions[i].point.hands.iter().map(|h| (h.chain.clone(), frame.point(h.at))).collect();
    let next = |e: &mut Engine, ph: Phase| {
        let s = &mut e.interact.sessions[i];
        s.phase = ph;
        s.t = 0.0;
    };
    match kind {
        "sit" | "vehicle" => {
            let seat = e.interact.sessions[i].point.seat.map(|s| frame.point(s)).unwrap_or(centre);
            let hip = hip_height(e, actor);
            let seated = seat - up * hip;
            // in a car the body faces the car's front; on a chair the way the point says
            let seat_yaw = if kind == "vehicle" { points::model_yaw(frame.r * Vec3::NEG_Z) } else { e.interact.sessions[i].from_yaw };
            let exit = e.interact.sessions[i].point.exit.map(|p| frame.point(p)).unwrap_or(e.interact.sessions[i].from);
            let exit = exit.with_y(ground_at(e, actor, exit));
            let from = e.interact.sessions[i].from;
            let from_yaw = e.interact.sessions[i].from_yaw;
            let path = |a: Vec3, b: Vec3, u: f32, down: bool| -> Vec3 {
                // across first then down (sitting), up first then across (standing)
                let (hu, vu) = if down { (smooth(u * 1.4), smooth((u - 0.25) / 0.75)) } else { (smooth((u - 0.25) / 0.75), smooth(u * 1.4)) };
                let h = a.lerp(b, hu);
                Vec3::new(h.x, a.y + (b.y - a.y) * vu, h.z)
            };
            let wheel = |w: f32| -> Vec<(String, Vec3, f32)> { hands.iter().map(|(c, p)| (c.clone(), *p, if c.starts_with("foot") { (w - 0.5).max(0.0) * 2.0 } else { w })).collect() };
            let (root, ry, sitw, reach) = match phase {
                Phase::Enter => {
                    let u = (t / dur).min(1.0);
                    let r = path(from, seated, u, true);
                    let ry = if kind == "vehicle" { points::turn(from_yaw, seat_yaw, std::f32::consts::PI * smooth(u * 1.5)) } else { from_yaw };
                    (r, ry, smooth(u * 1.3), wheel(smooth((u - 0.4) / 0.6)))
                }
                Phase::Hold => (seated, seat_yaw, 1.0, wheel(1.0)),
                _ => {
                    let u = (t / (dur * 0.9)).min(1.0);
                    let r = path(seated, exit, u, false);
                    let face_out = if kind == "vehicle" { points::model_yaw((exit - seated).with_y(0.0)) } else { seat_yaw };
                    (r, points::turn(seat_yaw, face_out, std::f32::consts::PI * smooth(u * 2.0)), 1.0 - smooth((u - 0.2) / 0.8), wheel(1.0 - smooth(u * 2.0)))
                }
            };
            {
                let s = &mut e.interact.sessions[i];
                s.layer = Layer { sit: sitw, reaches: reach, ..Default::default() };
            }
            match actor {
                Actor::Player => e.interact.sessions[i].place = Some((root, ry)),
                Actor::Ent(id) => {
                    let mut c = e.scripts.ctx.borrow_mut();
                    if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
                        if e.interact.sessions[i].saved_snap.is_none() {
                            e.interact.sessions[i].saved_snap = Some(x.snap_to_ground);
                        }
                        x.snap_to_ground = false;
                        x.position = root.to_array();
                        x.rotation[0] = ry.to_degrees();
                    }
                }
            }
            match phase {
                Phase::Enter if t >= dur => {
                    if let (Actor::Player, Target::Vehicle(v)) = (actor, target) {
                        crate::vehicle::world::enter(e, Some(v))?;
                    }
                    next(e, Phase::Hold);
                }
                Phase::Hold => {
                    if let (Actor::Player, Target::Vehicle(v)) = (actor, target)
                        && e.vehicles.driving != Some(v) && !e.interact.sessions[i].stop {
                            // got out some other way (vehicle_drive {exit})
                            e.interact.sessions[i].place = None;
                            return Ok(true);
                        }
                    if e.interact.sessions[i].stop {
                        if let (Actor::Player, Target::Vehicle(v)) = (actor, target)
                            && e.vehicles.driving == Some(v) {
                                crate::vehicle::world::exit(e);
                            }
                        next(e, Phase::Exit);
                    }
                }
                Phase::Exit if t >= dur * 0.9 => {
                    let out_yaw = if kind == "vehicle" { points::model_yaw((exit - seated).with_y(0.0)) } else { seat_yaw };
                    e.interact.sessions[i].place = None;
                    set_actor(e, actor, exit, out_yaw, Vec3::ZERO);
                    return Ok(true);
                }
                _ => {}
            }
            Ok(false)
        }
        "door" => {
            let Target::Ent(did) = target else { return Err("a door must be an entity".into()) };
            let (open0, to) = e.interact.sessions[i].door.unwrap_or((0.0, 1.0));
            let sign = entity(e, did).and_then(|x| x.data.get("door").and_then(|d| d.get("sign")).and_then(Value::as_f64)).unwrap_or(1.0) as f32;
            let reach_t = 0.35;
            let swing = dur;
            let u = ((t - reach_t) / swing).clamp(0.0, 1.0);
            let open = open0 + (to - open0) * smooth(u);
            if t >= reach_t {
                set_door(e, did, open, sign);
            }
            // the hand stays on the handle, which moves with the leaf
            let handle = hands.first().map(|(_, p)| *p).unwrap_or(centre);
            let x = entity(e, did).ok_or("the door went away")?;
            let local = frame.to_local(handle);
            // (the frame is the closed door's; the leaf turns about its hinge, so the handle is where the leaf is now)
            let now_handle = ent_pos(e, &x) + x.rotation_quat() * local;
            let w = if t < reach_t { smooth(t / reach_t) } else { 1.0 - smooth((u - 0.45) / 0.3) };
            let chain = hands.first().map(|h| h.0.clone()).unwrap_or("hand_r".into());
            let pass = e.interact.sessions[i].pass;
            let start = e.interact.sessions[i].from;
            let exit = e.interact.sessions[i].point.exit.map(|p| frame.point(p)).unwrap_or(start);
            let walk_u = ((t - reach_t - swing * 0.3) / (swing * 1.1)).clamp(0.0, 1.0);
            if pass && walk_u > 0.0 {
                let mut p = start.lerp(exit, smooth(walk_u));
                p.y = ground_at(e, actor, p);
                let dir = (exit - start).with_y(0.0).normalize_or(points::yaw_dir(yaw));
                set_actor(e, actor, p, points::model_yaw(dir), dir * WALK * (1.0 - (2.0 * walk_u - 1.0).abs()).max(0.3));
            }
            e.interact.sessions[i].layer = Layer { reaches: vec![(chain, now_handle, w)], ..Default::default() };
            let end = reach_t + swing + if pass { swing * 0.45 } else { 0.0 };
            Ok(t >= end)
        }
        "pickup" => {
            let Target::Ent(oid) = target else { return Err("a pickup must be an entity".into()) };
            let size = hi - lo;
            let fwd = points::yaw_dir(yaw);
            let right = fwd.cross(up).normalize_or(Vec3::X);
            match phase {
                Phase::Enter => {
                    let u = (t / dur).min(1.0);
                    let low = ((0.95 - (centre.y - feet.y)) / 0.75).clamp(0.0, 1.0);
                    let two = e.interact.sessions[i].carry.as_ref().map(|c| c.two).unwrap_or_else(|| {
                        let m = entity(e, oid).map(|x| crate::physics::mass_props(&x).mass).unwrap_or(1.0);
                        m > 5.0 || size.max_element() > 0.45
                    });
                    let grips = if two { vec![("hand_l".to_string(), centre - right * (size.x * 0.5).max(0.08)), ("hand_r".to_string(), centre + right * (size.x * 0.5).max(0.08))] } else { vec![("hand_r".to_string(), centre + up * size.y * 0.4)] };
                    let down = smooth(u * 2.0);
                    let bend = low * if u < 0.5 { down } else { 1.0 - smooth((u - 0.5) * 2.0) };
                    let carry_w = if two && u > 0.5 { smooth((u - 0.5) * 2.0) } else { 0.0 };
                    e.interact.sessions[i].layer = Layer { bend, carry: carry_w, reaches: grips.into_iter().map(|(c, p)| (c, p, down)).collect(), ..Default::default() };
                    if u >= 0.5 && e.interact.sessions[i].carry.is_none() {
                        let mut c = e.scripts.ctx.borrow_mut();
                        if let Some(x) = c.entities.iter_mut().find(|x| x.id == oid) {
                            e.interact.sessions[i].carry = Some(Carry { two, was_dynamic: x.dynamic, was_collider: x.collider, size });
                            x.dynamic = false;
                            x.collider = false;
                            x.velocity = [0.0; 3];
                            x.snap_to_ground = false;
                        }
                    }
                    if e.interact.sessions[i].carry.is_some() {
                        carry_follow(e, i, oid, feet, yaw, size, u);
                    }
                    if t >= dur {
                        next(e, Phase::Hold);
                    }
                    Ok(false)
                }
                Phase::Hold => {
                    carry_follow(e, i, oid, feet, yaw, size, 1.0);
                    if e.interact.sessions[i].stop {
                        next(e, Phase::Exit);
                    }
                    Ok(false)
                }
                _ => {
                    // let go: drop it in front, or throw it
                    let throw = e.interact.sessions[i].throw;
                    let two = e.interact.sessions[i].carry.as_ref().is_some_and(|c| c.two);
                    let v = match (throw, two) {
                        (true, false) => fwd * 7.0 + up * 3.0,
                        (true, true) => fwd * 3.5 + up * 2.5,
                        _ => fwd * 0.3,
                    };
                    let player_v = if actor == Actor::Player { let site = e.sites[e.frame_body]; let (ex, eu, ez) = site.axes_at(e.player.pos); let pv = e.player.vel; Vec3::new(pv.dot(ex) as f32, pv.dot(eu) as f32, pv.dot(ez) as f32) } else { Vec3::ZERO };
                    if let Some(c) = e.interact.sessions[i].carry.take() {
                        let mut cx = e.scripts.ctx.borrow_mut();
                        if let Some(x) = cx.entities.iter_mut().find(|x| x.id == oid) {
                            x.dynamic = c.was_dynamic;
                            x.collider = c.was_collider;
                            if x.dynamic {
                                x.velocity = (v + player_v).to_array();
                            } else {
                                // a static thing is set down on the ground in front
                                let p = feet + fwd * (0.45 + c.size.z * 0.5);
                                x.position = [p.x, feet.y + c.size.y * 0.5, p.z];
                            }
                        }
                    }
                    Ok(true)
                }
            }
        }
        "talk" => {
            let Target::Ent(tid) = target else { return Err("talk to an entity".into()) };
            let other = entity(e, tid).ok_or("they went away")?;
            let op = ent_pos(e, &other);
            let head = op + up * 1.6 * other.scale[1].abs().max(0.1);
            e.interact.sessions[i].layer = Layer { look: Some((head, smooth(t * 3.0))), ..Default::default() };
            // the other turns to face the actor (unless it is walking somewhere)
            let walking = e.nav.agents.get(&tid).is_some_and(|a| a.state == crate::nav::agents::State::Moving);
            if !walking {
                let want = points::model_yaw((feet - op).with_y(0.0));
                let ny = points::turn(other.rotation[0].to_radians(), want, 3.0 * 0.016);
                let mut c = e.scripts.ctx.borrow_mut();
                if let Some(x) = c.entities.iter_mut().find(|x| x.id == tid) {
                    x.rotation[0] = ny.to_degrees();
                }
            }
            if phase == Phase::Enter {
                next(e, Phase::Hold);
            }
            Ok(e.interact.sessions[i].stop || t >= dur)
        }
        _ => {
            // use: reach for the point's targets for the duration, playing its clip if any
            let u = (t / dur).min(1.0);
            let w = (std::f32::consts::PI * u).sin().max(0.0);
            e.interact.sessions[i].layer = Layer { reaches: hands.iter().map(|(c, p)| (c.clone(), *p, w)).collect(), ..Default::default() };
            Ok(t >= dur || e.interact.sessions[i].stop)
        }
    }
}

/// A carried thing follows the actor: in front of the chest in both arms, or at the side in one hand.
fn carry_follow(e: &mut Engine, i: usize, oid: u32, feet: Vec3, yaw: f32, size: Vec3, w: f32) {
    let up = Vec3::Y;
    let fwd = points::yaw_dir(yaw);
    let right = fwd.cross(up).normalize_or(Vec3::X);
    let two = e.interact.sessions[i].carry.as_ref().is_some_and(|c| c.two);
    let hold = if two { feet + up * 1.05 + fwd * (0.3 + size.z * 0.5) } else { feet + up * (0.78 - size.y * 0.5) + right * 0.3 + fwd * 0.08 };
    let cur = entity(e, oid).map(|x| ent_pos(e, &x)).unwrap_or(hold);
    let p = cur.lerp(hold, w.clamp(0.0, 1.0));
    {
        let mut c = e.scripts.ctx.borrow_mut();
        if let Some(x) = c.entities.iter_mut().find(|x| x.id == oid) {
            x.position = p.to_array();
            x.rotation[0] = yaw.to_degrees();
        }
    }
    let grips = if two { vec![("hand_l".to_string(), p - right * (size.x * 0.5).max(0.08), 1.0), ("hand_r".to_string(), p + right * (size.x * 0.5).max(0.08), 1.0)] } else { vec![("hand_r".to_string(), p + up * size.y * 0.45, 1.0)] };
    let s = &mut e.interact.sessions[i];
    if s.phase == Phase::Hold {
        s.layer = Layer { carry: if two { 1.0 } else { 0.0 }, reaches: grips, ..Default::default() };
    } else {
        s.layer.reaches = grips.into_iter().map(|(c, p, _)| (c, p, w.max(0.5))).collect();
    }
}

/// Step over or vault low obstacles the player walks into (third person).
fn vault_tick(e: &mut Engine, dt: f32, input: &crate::player::Input) {
    if let Some(v) = e.interact.vault.as_mut() {
        v.t += dt;
        let u = (v.t / v.dur).min(1.0);
        let (from, to, h, kind, yaw, done) = (v.from, v.to, v.height, v.kind, v.yaw, v.t >= v.dur);
        let mut p = from.lerp(to, smooth(u) * 0.5 + u * 0.5);
        let lift = if kind == "vault" { h + 0.1 } else { h * 0.45 };
        p.y = from.y + (to.y - from.y) * u + lift * (std::f32::consts::PI * u).sin();
        let vel = (to - from).with_y(0.0) / v.dur;
        set_actor(e, Actor::Player, p, yaw, vel);
        if done {
            e.interact.vault = None;
            let now = e.time;
            e.agent.emit(now, "interaction_finished", json!({"actor": "player", "kind": kind, "result": "done"}));
        }
        return;
    }
    if !e.settings.char_interactions || e.settings.view != "third" || e.vehicles.driving.is_some() || !e.player.on_ground || e.player.swimming || e.player.mode != crate::player::Mode::Walk {
        return;
    }
    if e.interact.sessions.iter().any(|s| s.actor == Actor::Player && s.phase != Phase::Hold) || crate::ragdoll::player_locked(e) || input.forward <= 0.2 {
        return;
    }
    let Some((feet, yaw)) = actor_xf(e, Actor::Player) else { return };
    let site = e.sites[e.frame_body];
    let (ex, _, ez) = site.axes_at(e.player.pos);
    let v = e.player.vel;
    let hv = Vec3::new(v.dot(ex) as f32, 0.0, v.dot(ez) as f32);
    let fwd = points::yaw_dir(yaw);
    if hv.length() < 1.0 || hv.normalize().dot(fwd) < 0.8 {
        return;
    }
    let fb = e.frame_body;
    let near: Vec<(crate::scene::Entity, DVec3)> = {
        let c = e.scripts.ctx.borrow();
        c.entities
            .iter()
            .filter(|x| x.collider && !x.dynamic && !x.hidden && !x.mesh.starts_with("tree:") && Some(x.id) != e.character.body_entity && body_of(e, x) == fb)
            .filter_map(|x| {
                let p = ent_pos(e, x);
                (p.with_y(0.0).distance(feet.with_y(0.0)) < 3.5 + Vec3::from(x.scale).max_element()).then(|| (x.clone(), p.as_dvec3()))
            })
            .take(32)
            .collect()
    };
    if near.is_empty() {
        return;
    }
    let mut profile = vec![];
    let mut tops = vec![];
    for k in 1..=36 {
        let d = 0.1 * k as f32;
        let q = feet + fwd * d;
        let g = e.ground_on(fb, q.x as f64, q.z as f64) - feet.y;
        let mut top = g;
        for (x, p) in &near {
            if let Some((hy, _)) = crate::rigid::ray_down(x, *p, q.x as f64, q.z as f64, feet.y as f64 + 2.0, 3.0) {
                top = top.max(hy as f32 - feet.y);
            }
        }
        tops.push(top > g + 0.2);
        profile.push((d, top));
    }
    // (entity colliders hold the walker off at their bounding radius, so a long log stops it well before its face)
    let Some(ob) = points::detect_obstacle(&profile, 2.4) else { return };
    // only things standing on the ground (logs, fences, crates), not the terrain's own bumps
    let i0 = profile.iter().position(|(d, _)| *d >= ob.start).unwrap_or(0);
    if !tops[i0] {
        return;
    }
    let mut to = feet + fwd * (ob.end + 0.35);
    to.y = e.ground_on(fb, to.x as f64, to.z as f64);
    let top = feet + fwd * ((ob.start + ob.end) * 0.5) + Vec3::Y * ob.height;
    let kind = ob.kind();
    e.interact.vault = Some(Vault { from: feet, to, top, height: ob.height, t: 0.0, dur: (if kind == "vault" { 0.8f32 } else { 0.55 }).max((to - feet).with_y(0.0).length() / 4.0), kind, yaw });
    let now = e.time;
    e.agent.emit(now, "interaction_started", json!({"actor": "player", "kind": kind, "height_m": r2(ob.height), "depth_m": r2(ob.end - ob.start)}));
}

/// Whoever speaks a line of dialogue is looked at by the characters near them, and looks back at the nearest.
fn conversations(e: &mut Engine, layers: &mut HashMap<u32, Layer>) {
    e.interact.looks.clear();
    let lines = crate::audio::speaking(e);
    if lines.is_empty() {
        return;
    }
    let fb = e.frame_body;
    let player = actor_xf(e, Actor::Player).map(|x| x.0).filter(|_| e.settings.view != "first" || !e.character.body_model().is_empty());
    let pk = crate::ragdoll::player_key(e);
    // characters who can look: (layer key, head position)
    let mut people: Vec<(u32, Value, Vec3)> = vec![];
    if let Some(p) = player {
        people.push((pk, json!("player"), p + Vec3::Y * 1.65));
    }
    let speakers: Vec<u32> = {
        let c = e.scripts.ctx.borrow();
        for x in c.entities.iter().filter(|x| humanoid_entity(e, x) && Some(x.id) != e.character.body_entity && body_of(e, x) == fb) {
            people.push((x.id, json!(x.id), ent_pos(e, x) + Vec3::Y * 1.6 * x.scale[1].abs()));
        }
        lines.iter().filter_map(|(name, ent)| ent.or_else(|| c.entities.iter().find(|x| &x.name == name).map(|x| x.id))).collect()
    };
    for sp in speakers {
        let Some((_, sj, shead)) = people.iter().find(|p| p.0 == sp).cloned() else { continue };
        let mut nearest: Option<(f32, Vec3, Value)> = None;
        for (k, j, head) in people.iter().filter(|p| p.0 != sp) {
            let d = head.distance(shead);
            if d > 6.0 {
                continue;
            }
            let l = layers.entry(*k).or_default();
            if l.look.is_none() {
                l.look = Some((shead, 1.0));
                e.interact.looks.push((j.clone(), sj.clone()));
            }
            if nearest.as_ref().is_none_or(|n| d < n.0) {
                nearest = Some((d, *head, j.clone()));
            }
        }
        if let Some((_, h, j)) = nearest {
            let l = layers.entry(sp).or_default();
            if l.look.is_none() {
                l.look = Some((h, 1.0));
                e.interact.looks.push((sj.clone(), j));
            }
        }
    }
}

fn script_requests(e: &mut Engine) {
    let reqs = std::mem::take(&mut e.scripts.ctx.borrow_mut().interact_requests);
    for (a, t, p) in reqs {
        let actor = if a < 0 { Actor::Player } else { Actor::Ent(a as u32) };
        let r = if t < 0 { stop(e, actor, false).map(|_| ()) } else { start(e, actor, Target::Ent(t as u32), if p.is_empty() { None } else { Some(&p) }, &json!({})).map(|_| ()) };
        if let Err(err) = r {
            e.console.print(format!("[script] interact({a}, {t}): {err}"));
        }
    }
}

// ------------------------------------------------------------------ pose stages

/// Before IK, for a glTF character: sit, bend, carry, step.
pub fn pose_pre(e: &mut Engine, id: u32, model: &crate::anim::Model, pose: &mut [crate::anim::Trs]) {
    let Some(l) = e.interact.layers.get(&id).filter(|l| !l.is_empty()).cloned() else { return };
    if let Some((rig, _)) = rig_place(e, id, model)
        && rig.skel.len() == pose.len() {
            pose::apply_pre(&rig, pose, &l);
        }
}

/// After IK, for a glTF character: hands, feet and the look.
pub fn pose_post(e: &mut Engine, id: u32, model: &crate::anim::Model, pose: &mut [crate::anim::Trs]) {
    let Some(l) = e.interact.layers.get(&id).cloned() else { return };
    if let Some((rig, place)) = rig_place(e, id, model)
        && rig.skel.len() == pose.len() {
            pose::apply_post(&rig, place, pose, &l);
        }
}

fn rig_place(e: &mut Engine, id: u32, model: &crate::anim::Model) -> Option<(std::sync::Arc<crate::ik::Rig>, crate::skeleton::Xf)> {
    let ent = entity(e, id)?;
    let overrides = ent.data.get("humanoid_map").filter(|v| v.is_object()).cloned();
    let rig = crate::ik::rig_for(&mut e.anims.ik, &ent.mesh, model, overrides.as_ref()).ok()?;
    let (place, _) = crate::ik::placement(e, &ent);
    Some((rig, place))
}

/// The built-in mannequin's interaction pose.
pub fn pose_player(e: &mut Engine, place: crate::skeleton::Xf, pose: &mut [crate::anim::Trs]) {
    let Some(l) = e.interact.layers.get(&crate::ragdoll::PLAYER).cloned() else { return };
    let rig = crate::ragdoll::mannequin_rig();
    if rig.skel.len() == pose.len() {
        pose::apply_pre(&rig, pose, &l);
        pose::apply_post(&rig, place, pose, &l);
    }
}

// ------------------------------------------------------------------ tools

fn actor_of(p: &Value) -> Result<Actor, String> {
    match p.get("actor") {
        None | Some(Value::Null) => Ok(Actor::Player),
        Some(Value::String(s)) if s == "player" => Ok(Actor::Player),
        Some(v) => v.as_u64().map(|i| Actor::Ent(i as u32)).ok_or("actor must be an entity id or \"player\"".into()),
    }
}

fn target_of(p: &Value) -> Result<Option<Target>, String> {
    if let Some(v) = p.get("vehicle").filter(|v| !v.is_null()) {
        return Ok(Some(Target::Vehicle(v.as_u64().ok_or("vehicle must be a vehicle id")? as u32)));
    }
    match p.get("target").or(p.get("id")).filter(|v| !v.is_null()) {
        Some(v) => Ok(Some(Target::Ent(v.as_u64().ok_or("target must be an entity id")? as u32))),
        None => Ok(None),
    }
}

fn session_json(e: &Engine, s: &Session) -> Value {
    json!({
        "actor": actor_json(s.actor), "target": target_json(s.target), "point": s.point.id, "kind": s.point.kind,
        "phase": s.phase.name(), "phase_seconds": r2(s.t), "seconds": r2(s.total), "walking_with_navigation": s.nav,
        "pose": {"sit": r2(s.layer.sit), "carry": r2(s.layer.carry), "bend": r2(s.layer.bend),
                 "reaches": s.layer.reaches.iter().map(|(c, t, w)| json!({"chain": c, "target": v3j(*t), "weight": r2(*w)})).collect::<Vec<_>>(),
                 "look": s.layer.look.map(|(t, w)| json!({"target": v3j(t), "weight": r2(w)}))},
        "body_at": s.place.map(|(p, y)| json!({"feet": v3j(p), "yaw_deg": r2(y.to_degrees())})),
        "carrying": s.carry.as_ref().map(|c| if c.two { "two_hands" } else { "one_hand" }),
        "actor_at": actor_xf(e, s.actor).map(|(p, _)| v3j(p)),
    })
}

fn points_json(e: &Engine, t: Target, pts: &[Point]) -> Vec<Value> {
    let Some((f, _, _, _)) = frame_of(e, t) else { return vec![] };
    pts.iter()
        .map(|p| {
            let d = f.dir(p.facing);
            json!({"id": p.id, "kind": p.kind, "approach": v3j(f.point(p.approach)), "facing_deg": r2((d.x.atan2(-d.z).to_degrees()).rem_euclid(360.0)),
                   "seat": p.seat.map(|s| v3j(f.point(s))), "hands": p.hands.iter().map(|h| json!({"chain": h.chain, "at": v3j(f.point(h.at))})).collect::<Vec<_>>(),
                   "exit": p.exit.map(|x| v3j(f.point(x))), "prompt": p.prompt_text(), "radius": p.radius, "anim": p.anim})
        })
        .collect()
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{any, arr, boolean, int, num, string, vec3, Tool};
    vec![
        Tool::new("define_interaction", "character", "Give an entity its own interaction points (saved in its data.interactions, so they travel with scenes): per point an id, kind (door, sit, vehicle, pickup, talk, use), approach [x,y,z] and facing (compass yaw) in the entity's frame (metres, its rotation, not its scale; front = -Z), seat (hip point), hands [{chain: hand_l|hand_r|foot_l|foot_r|head, at}], exit, anim (a clip of the actor's model), radius, prompt, duration. Without points defined, doors, chairs, benches, sofas, pickups (dynamic up to 40 kg), people and vehicles offer points by themselves (list_interactions shows them).")
            .param(int("id", "The entity.").req())
            .param(arr("points", "The points (see the description). [] or clear: true goes back to the automatic ones."))
            .param(boolean("clear", "Remove the entity's own points."))
            .returns("{id, points}")
            .run(|e, p| {
                let id = p["id"].as_u64().ok_or("id required")? as u32;
                entity(e, id).ok_or(format!("no entity {id}"))?;
                let clear = p.get("clear").and_then(Value::as_bool).unwrap_or(false);
                let list: Vec<Point> = if clear { vec![] } else { p.get("points").and_then(Value::as_array).ok_or("pass points (an array) or clear: true")?.iter().map(Point::parse).collect::<Result<_, _>>()? };
                let mut ids = std::collections::HashSet::new();
                for pt in &list {
                    if !ids.insert(pt.id.clone()) {
                        return Err(format!("two points are called '{}'", pt.id));
                    }
                }
                {
                    let mut c = e.scripts.ctx.borrow_mut();
                    let x = c.entities.iter_mut().find(|x| x.id == id).unwrap();
                    if !x.data.is_object() {
                        x.data = json!({});
                    }
                    if list.is_empty() {
                        x.data.as_object_mut().unwrap().remove("interactions");
                    } else {
                        x.data["interactions"] = serde_json::to_value(&list).unwrap();
                    }
                }
                let pts = points_of(e, Target::Ent(id));
                Ok(json!({"id": id, "points": points_json(e, Target::Ent(id), &pts), "own": !list.is_empty()}))
            }),
        Tool::new("list_interactions", "character", "What can be used near a place (default: the player): doors, seats, benches, vehicles (their seats), pickups, people and entities with their own points, each with its points in the site frame (approach, facing, seat, hand targets, exit, prompt), plus what the player's prompt points at now.")
            .param(vec3("near", "Centre [x, y, z] (default: the player's feet)."))
            .param(num("radius", "Metres (default 10).").range(0.5, 200.0))
            .param(int("id", "Only this entity."))
            .param(int("vehicle", "Only this vehicle."))
            .returns("{things: [{target, name, kind, points}], focus}")
            .read_only()
            .run(|e, p| {
                let centre = match p.get("near").and_then(|v| serde_json::from_value::<[f32; 3]>(v.clone()).ok()) {
                    Some(c) => Vec3::from(c),
                    None => actor_xf(e, Actor::Player).map(|x| x.0).unwrap_or_default(),
                };
                let radius = p.get("radius").and_then(Value::as_f64).unwrap_or(10.0) as f32;
                let mut targets: Vec<Target> = vec![];
                match target_of(p)? {
                    Some(t) => targets.push(t),
                    None => {
                        let fb = e.frame_body;
                        let c = e.scripts.ctx.borrow();
                        targets.extend(c.entities.iter().filter(|x| body_of(e, x) == fb && Vec3::from(x.position).with_y(0.0).distance(centre.with_y(0.0)) < radius).take(400).map(|x| Target::Ent(x.id)));
                        drop(c);
                        targets.extend(e.vehicles.list.iter().filter(|v| v.body == fb && v.sim.com.as_vec3().distance(centre) < radius).map(|v| Target::Vehicle(v.id)));
                    }
                }
                let mut things = vec![];
                for t in targets {
                    let pts = points_of(e, t);
                    if pts.is_empty() {
                        continue;
                    }
                    let (name, own) = match t {
                        Target::Ent(id) => entity(e, id).map(|x| (x.name.clone(), x.data.get("interactions").is_some())).unwrap_or_default(),
                        Target::Vehicle(id) => (e.vehicles.get(id).map(|v| v.name.clone()).unwrap_or_default(), false),
                    };
                    things.push(json!({"target": target_json(t), "name": name, "kind": pts[0].kind, "own_points": own, "points": points_json(e, t, &pts)}));
                }
                Ok(json!({"things": things, "focus": e.interact.focus.as_ref().map(|(t, pid, pr)| json!({"target": target_json(*t), "point": pid, "prompt": pr}))}))
            }),
        Tool::new("interact", "character", "Make a character use something: it walks to the point (an NPC with its own pathfinding when far), turns, and opens the door and walks through (pass: false only opens; an open door closes), sits down, gets into the vehicle (hands on the wheel, feet on the pedals; the player then drives), picks the thing up (one hand, or both arms and slower when heavy or big), talks (both look at each other), or uses it (reaches, plays the point's anim). action stop stands up, gets out, puts down or ends a talk; throw throws what is carried. Without target: what the player's prompt points at. Events interaction_started, interaction_finished.")
            .param(int("target", "Entity to use."))
            .param(int("vehicle", "Vehicle to get into."))
            .param(any("actor", "Entity id of the character, or \"player\" (default)."))
            .param(string("point", "Which point (default: the nearest free one)."))
            .param(string("action", "use (default), stop, drop or throw.").choices(&["use", "stop", "drop", "throw"]))
            .param(boolean("pass", "Door: walk through after opening (default true)."))
            .returns("{actor, target, point, kind, distance_m} or {stopping}")
            .read_only()
            .run(|e, p| {
                let actor = actor_of(p)?;
                match p.get("action").and_then(Value::as_str).unwrap_or("use") {
                    "stop" | "drop" => return stop(e, actor, false),
                    "throw" => return stop(e, actor, true),
                    "use" => {}
                    a => return Err(format!("action must be use, stop, drop or throw (not '{a}')")),
                }
                let target = match target_of(p)? {
                    Some(t) => t,
                    None => {
                        if actor != Actor::Player {
                            return Err("pass target (an entity) or vehicle".into());
                        }
                        let f = find_focus(e).ok_or("nothing to use in front of the player: pass target or vehicle (list_interactions shows what is near)")?;
                        let r = start(e, actor, f.0, Some(&f.1), p)?;
                        return Ok(r);
                    }
                };
                if let Target::Vehicle(v) = target
                    && e.vehicles.get(v).is_none() {
                        return Err(format!("no vehicle {v}"));
                    }
                start(e, actor, target, p.get("point").and_then(Value::as_str), p)
            }),
        Tool::new("interaction_state", "character", "Interactions going on: per character its target, point, kind, phase (approach, align, enter, hold, exit), time, the pose it is given (sit, carry, bend weights, hand and foot targets, look) and where its body is placed; the player's prompt focus, a step-over or vault in progress, and who looks at whom while someone speaks.")
            .param(any("actor", "Only this character (entity id or \"player\")."))
            .returns("{sessions, focus, vault, looks}")
            .read_only()
            .run(|e, p| {
                let only = if p.get("actor").is_some_and(|v| !v.is_null()) { Some(actor_of(p)?) } else { None };
                let list: Vec<Value> = e.interact.sessions.iter().filter(|s| only.is_none_or(|a| a == s.actor)).map(|s| session_json(e, s)).collect();
                Ok(json!({
                    "sessions": list,
                    "focus": e.interact.focus.as_ref().map(|(t, pid, pr)| json!({"target": target_json(*t), "point": pid, "prompt": pr})),
                    "vault": e.interact.vault.as_ref().map(|v| json!({"kind": v.kind, "height_m": r2(v.height), "progress": r2(v.t / v.dur)})),
                    "looks": e.interact.looks.iter().map(|(a, b)| json!({"who": a, "at": b})).collect::<Vec<_>>(),
                    "enabled": e.settings.char_interactions,
                }))
            }),
    ]
}
