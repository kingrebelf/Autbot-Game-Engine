//! The player's character in third person: a visible body that walks, runs, sprints, crouches, jumps, falls,
//! lands and swims, turned to face where it moves, with the spring-arm camera of `camera3p.rs` behind it.
//!
//! - `motor.rs`: the locomotion rules (speeds, curves, coyote time, jump buffer, slopes, steps); `player.rs`
//!   runs them inside its own physics when the view is "third".
//! - `animation.rs`: `drive_animation`, the only place that talks to the animation system.
//! - `body.rs`: what the body does on top of its clips: leaning, landing, aiming, looking.
//! - `mannequin.rs`: the plain built-in body, drawn while the default person is being made (or when a game asks for it).
//!
//! With no model set the player is a person made by the Character Studio (`DEFAULT_BODY`), generated on another thread
//! the first time the body is seen and kept in the character cache.
//!
//! First person stays the default (`view: "first"`); `view: "third"` (console `view 3p`, the toggle_view action)
//! switches. Docs: docs/CHARACTER.md.

pub mod animation;
pub mod body;
pub mod mannequin;
pub mod motor;

use crate::camera3p::{Params, Rig, Target};
use crate::engine::Engine;
use crate::renderer::{EntGpu, EntityDraw};
use crate::scene::Entity;
use animation::ModelCfg;
use glam::{DMat3, DVec3, Mat3, Mat4, Vec3};
use motor::{Motor, Stance, Tuning};
use serde_json::{json, Value};

/// Tag of the entity that is the player's glTF body (not saved with scenes; recreated when missing).
pub const BODY_TAG: &str = "player_body";

/// Who the player is until a game says otherwise (a Character Studio preset).
pub const DEFAULT_BODY: &str = "character:marcus";
/// `ModelCfg::model` of the plain built-in mannequin.
pub const MANNEQUIN: &str = "mannequin";

/// What the thread that makes the default body hands over: the file and its loaded model.
type MadeBody = Result<(String, std::sync::Arc<crate::anim::Model>), String>;

/// The default body: made on another thread, the mannequin stands in until it is there.
#[derive(Default)]
pub enum DefaultBody {
    #[default]
    NotYet,
    Making(std::sync::mpsc::Receiver<MadeBody>),
    Ready(String),
    /// could not be made: the mannequin it is
    Failed,
}

/// What the character is doing, for animation and the agent API.
#[derive(Clone, Debug, Default)]
pub struct LocoState {
    pub grounded: bool,
    /// horizontal speed, m/s
    pub speed: f32,
    /// vertical speed, m/s (up positive)
    pub vertical: f32,
    /// -180..180 degrees: direction of movement relative to where the character faces (0 forward, 90 right)
    pub direction: f32,
    pub stance: Stance,
    /// idle, walk, run, sprint, jump, fall, land, crouch_idle, crouch_walk, swim (an animation slot name)
    pub action: &'static str,
    pub swimming: bool,
    pub aiming: bool,
    pub sliding: bool,
    /// seconds in the air
    pub air_time: f32,
    /// landed this frame at this falling speed
    pub landed: Option<f32>,
    /// 0..1: how far the arms have come up to aim
    pub aim_w: f32,
    /// degrees a second the body turns on the spot (+ to the right)
    pub turn: f32,
    /// falling speed of a landing just now (0 a quarter of a second later)
    pub fall: f32,
    /// idle variation to start (1.. in `animation::FIDGETS`), 0 none, -1 stop
    pub fidget: f32,
}

/// The character: body, facing, camera rig and state.
pub struct Character {
    /// unit vector along the ground (body frame) the body faces
    pub facing: DVec3,
    pub cfg: ModelCfg,
    /// how far the body stands above the player's feet: on the road that is drawn over the ground
    pub lift: f32,
    /// the glTF body entity, when a model is set
    pub body_entity: Option<u32>,
    pub cam: Rig,
    pub state: LocoState,
    pub mannequin: mannequin::Mannequin,
    /// camera over the left shoulder
    pub left_shoulder: bool,
    /// the body is drawn (third person, not driving)
    pub visible: bool,
    /// the clip the glTF body plays now
    pub clip: Option<String>,
    /// (model and clip map, its default locomotion graph or None when its clips play by name)
    pub graph: Option<(String, Option<(serde_json::Value, animation::Gaits)>)>,
    pub default_body: DefaultBody,
    /// leaning, landing, aiming, looking (body.rs)
    pub moves: body::Dynamics,
    /// turning on the spot to face the aim
    turning: bool,
    /// smoothed horizontal velocity in the body's own frame (right, ahead), for the direction the legs work in
    course: [crate::camera3p::Spring; 2],
    /// where the camera looked last frame, how long nobody has turned it, and how fast it swings back by itself
    cam_was: Option<(DVec3, f32)>,
    left_alone: f64,
    swing: [f64; 2],
    land_timer: f32,
    was_driving: bool,
    meshes_ready: bool,
    /// the mannequin's pose this frame after the pose stages (interactions, IK reaches, rag doll), local
    /// transforms of `mannequin::skeleton`, and where it stands (site frame)
    pub pose: Vec<crate::anim::Trs>,
    pub place: Option<crate::skeleton::Xf>,
}

impl Default for Character {
    fn default() -> Self {
        Character {
            facing: DVec3::X,
            cfg: ModelCfg::standard(),
            lift: 0.0,
            body_entity: None,
            cam: Rig::default(),
            state: LocoState { action: "idle", ..Default::default() },
            mannequin: Default::default(),
            left_shoulder: false,
            visible: false,
            clip: None,
            graph: None,
            default_body: DefaultBody::NotYet,
            moves: Default::default(),
            turning: false,
            course: Default::default(),
            cam_was: None,
            left_alone: 0.0,
            swing: [0.0; 2],
            land_timer: 0.0,
            was_driving: false,
            meshes_ready: false,
            pose: vec![],
            place: None,
        }
    }
}

impl Character {
    /// The glTF model the body is drawn with; "" for the mannequin.
    pub fn body_model(&self) -> &str {
        match (self.cfg.model.as_str(), &self.default_body) {
            (MANNEQUIN, _) => "",
            ("", DefaultBody::Ready(path)) => path,
            (m, _) => m,
        }
    }
}

/// Make the default body the first time it is needed, on another thread (a second or so, once: then it is cached).
fn default_body(e: &mut Engine) {
    if !e.character.visible || !e.character.cfg.model.is_empty() || cfg!(test) {
        return;
    }
    match &e.character.default_body {
        DefaultBody::NotYet => {
            let (tx, rx) = std::sync::mpsc::channel();
            let make = move || {
                crate::robust::step_back();
                let made = crate::charstudio::model_path(DEFAULT_BODY).and_then(|path| {
                    let m = crate::anim::load(&path).map_err(|e| e.to_string())?;
                    // (the clips a player uses at once are fitted here too, not in the first frames)
                    for c in ["idle", "walk_slow", "walk", "walk_fast", "jog", "run", "sprint", "jump", "fall", "land_soft"] {
                        m.pose(m.clip(c), 0.0);
                    }
                    Ok((path, std::sync::Arc::new(m)))
                });
                let _ = tx.send(made);
            };
            e.character.default_body = match std::thread::Builder::new().name("player body".into()).spawn(make) {
                Ok(_) => DefaultBody::Making(rx),
                Err(_) => DefaultBody::Failed,
            };
        }
        DefaultBody::Making(rx) => match rx.try_recv() {
            Ok(Ok((path, model))) => {
                e.anims.models.entry(path.clone()).or_insert(Ok(model));
                e.character.default_body = DefaultBody::Ready(path);
            }
            Ok(Err(err)) => {
                e.console.print(format!("the default player body could not be made ({err}): using the mannequin"));
                e.character.default_body = DefaultBody::Failed;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => e.character.default_body = DefaultBody::Failed,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        },
        _ => {}
    }
}

/// Is the third-person character in charge (view "third", walking, not driving)?
pub fn active(e: &Engine) -> bool {
    e.settings.view == "third" && e.vehicles.driving.is_none()
}

pub fn tuning(s: &crate::settings::Settings) -> Tuning {
    Tuning {
        walk: s.char_walk_speed as f64,
        run: s.char_run_speed as f64,
        sprint: s.char_sprint_speed as f64,
        crouch: s.char_crouch_speed as f64,
        aim: s.char_aim_speed as f64,
        accel: s.char_accel as f64,
        decel: s.char_decel as f64,
        air_control: s.char_air_control as f64,
        jump_speed: s.char_jump_speed as f64,
        coyote: s.char_coyote_time as f64,
        buffer: s.char_jump_buffer as f64,
        slope_limit_deg: s.char_slope_limit as f64,
        snap: 0.5,
        stand_height: 1.72,
        crouch_height: s.char_crouch_height.min(1.72),
    }
}

pub fn cam_params(s: &crate::settings::Settings) -> Params {
    Params {
        distance: s.cam_distance as f64,
        height: s.cam_height as f64,
        shoulder: s.cam_shoulder as f64,
        aim_distance: s.cam_aim_distance as f64,
        aim_shoulder: s.cam_aim_shoulder as f64,
        fov: s.fov as f64,
        aim_fov: s.cam_aim_fov as f64,
        sprint_fov: s.cam_sprint_fov as f64,
        smooth: s.cam_smoothing as f64,
        collision: s.cam_collision,
        radius: 0.22,
        lead: s.cam_lead as f64,
        handheld: s.cam_handheld as f64,
    }
}

/// The movement input with the actions an agent holds (`set_input {actions: ["sprint"]}`) folded in.
pub fn merge_actions(e: &Engine, mut i: crate::player::Input) -> crate::player::Input {
    let m = &e.input_map;
    i.sprint |= m.agent_held.contains("sprint");
    i.walk |= m.agent_held.contains("walk");
    i.aim |= m.agent_held.contains("aim");
    i.run |= i.sprint;
    i
}

/// Before the player moves: switch the motor on or off, set the stance, keep the camera pitch in its limits.
pub fn pre_update(e: &mut Engine, input: &crate::player::Input) {
    let third = active(e) && e.player.mode == crate::player::Mode::Walk;
    if third {
        let mut t = tuning(&e.settings);
        // carrying something slows the character down
        let k = crate::interact::speed_factor(e);
        t.walk *= k;
        t.run *= k;
        t.sprint *= k;
        let low_rock = blocked_above(e);
        recenter(e, input);
        let m = e.player.motor.get_or_insert_with(|| Motor::new(t));
        m.tuning = t;
        m.aiming = input.aim && !e.player.swimming;
        // hold crouch to crouch on land (in water crouch dives, as before)
        let want = if input.crouch && !e.player.swimming { Stance::Crouch } else { Stance::Stand };
        if want == Stance::Stand && m.stance == Stance::Crouch && low_rock {
            // (stay down under a low rock)
        } else {
            m.stance = want;
        }
        let h = e.player.motor.as_ref().map(|m| m.height()).unwrap_or(1.72);
        e.player.eye_height = h;
    } else if e.player.motor.take().is_some() {
        e.player.eye_height = 1.72;
    }
    if e.settings.view == "third" && e.vehicles.driving.is_none() {
        let (lo, hi) = (e.settings.cam_pitch_min.min(e.settings.cam_pitch_max), e.settings.cam_pitch_max.max(e.settings.cam_pitch_min));
        e.player.pitch = e.player.pitch.clamp(lo.to_radians(), hi.to_radians());
    }
}

/// With a gamepad, a camera left alone swings round behind a character on the move, and tips with the slope.
/// The mouse is never second-guessed.
fn recenter(e: &mut Engine, input: &crate::player::Input) {
    use crate::prompts::Family;
    let wait = e.settings.cam_recenter as f64;
    let (heading, pitch) = (e.player.heading, e.player.pitch);
    let dt = e.frame_dt as f64;
    let ch = &mut e.character;
    let moved = ch.cam_was.replace((heading, pitch)).is_none_or(|(h, p)| h.dot(heading) < 1.0 - 1e-7 || (p - pitch).abs() > 2e-4);
    let pad = !matches!(e.input_map.device, Family::Keyboard);
    if wait <= 0.0 || !pad || moved || input.aim {
        ch.left_alone = 0.0;
        ch.swing = [0.0; 2];
        return;
    }
    ch.left_alone += dt;
    let v = e.player.vel - e.player.up * e.player.vel.dot(e.player.up);
    let speed = v.length();
    let off = signed_angle(heading, v, e.player.up);
    // (running towards the camera is meant: no swinging round then)
    let on = ch.left_alone > wait && speed > 1.0 && off.abs() < 2.4;
    let grade = e.player.motor.as_ref().map_or(0.0, |m| m.grade);
    let want_pitch = (grade.atan() * 0.6 - 0.14).clamp(-0.6, 0.35) as f32;
    let k = if on { (speed / 5.0).min(1.0) } else { 0.0 };
    // speeds that ease in and out: slower the closer it is
    let want = [(off * 1.1).clamp(-1.4, 1.4) * k, ((want_pitch - pitch) as f64 * 0.8).clamp(-0.5, 0.5) * k];
    for (s, w) in ch.swing.iter_mut().zip(want) {
        *s += (w - *s) * (1.0 - (-dt * 4.0).exp());
    }
    let (yaw, tip) = (ch.swing[0] * dt, ch.swing[1] * dt);
    if yaw.abs() + tip.abs() > 1e-7 {
        e.player.turn(yaw as f32, tip as f32);
        e.character.cam_was = Some((e.player.heading, e.player.pitch));
    }
}

/// Would standing up hit a rock arch overhead?
fn blocked_above(e: &Engine) -> bool {
    let p = e.player.pos;
    e.arches.near(p, 30.0).iter().any(|a| a.push(p, e.player.radius, 1.82).1)
}

/// Water surface altitude (above the datum radius) along `dir`, if there is water there.
fn water_surface(e: &Engine, dir: DVec3) -> Option<f64> {
    let fb = e.frame_body;
    let body = &e.cosmos.bodies[fb].data;
    if !body.has_water {
        return None;
    }
    let (ground, wl) = body.height_water_dir(dir, &e.body_stamps[fb]);
    if ground >= wl {
        return None;
    }
    Some(wl as f64 + crate::swell::offset(dir * body.radius, wl - ground, wl - body.sea_level, e.time, e.settings.wind) as f64)
}

/// After the player (and vehicles) moved: facing, state, camera, body and animation.
pub fn tick(e: &mut Engine, dt: f32, input: &crate::player::Input) {
    let driving = e.vehicles.driving.is_some();
    let third = e.settings.view == "third";
    let up = e.player.up;
    // leaving a car: the camera starts again behind the character, facing the way the camera looked
    if e.character.was_driving && !driving {
        e.character.cam.reset();
        e.character.facing = e.player.heading;
    }
    e.character.was_driving = driving;
    // facing: towards the movement, or the camera's way while aiming
    let v = e.player.vel;
    let horiz = v - up * v.dot(up);
    let speed = horiz.length();
    let aiming = input.aim && third && !driving && !e.player.swimming;
    let rate = (e.settings.char_turn_rate as f64).to_radians();
    let top = (e.settings.char_sprint_speed as f64).max(0.1);
    let before = e.character.facing;
    let ch = &mut e.character;
    let f = &mut ch.facing;
    if aiming && speed < 0.3 {
        // standing and aiming: the arms and the chest follow the camera, the feet step round when it goes too far
        let off = signed_angle(*f, e.player.heading, up).abs();
        ch.turning = if ch.turning { off > 0.08 } else { off > 0.9 };
        if ch.turning {
            *f = motor::turn_towards(*f, e.player.heading, up, (off * 5.0).clamp(0.9, 4.0).min(rate), dt as f64);
        }
    } else if aiming {
        *f = motor::turn_towards(*f, e.player.heading, up, rate * 1.5, dt as f64);
    } else if speed > 0.3 && (e.player.mode == crate::player::Mode::Walk) {
        // the faster it goes, the wider it turns: full rate from a standstill, half at a sprint
        let off = signed_angle(*f, horiz, up).abs();
        let k = 1.0 - 0.5 * (speed / top).min(1.0);
        *f = motor::turn_towards(*f, horiz, up, (rate * k).min((off * 14.0).max(rate * 0.1)), dt as f64);
    } else {
        *f = motor::turn_towards(*f, *f, up, rate, dt as f64);
    }
    if !(aiming && speed < 0.3) {
        ch.turning = false;
    }
    if e.character.facing.dot(up).abs() > 0.9 || !e.character.facing.is_finite() {
        e.character.facing = e.player.heading;
    }
    // state
    let mut st = loco_state(e, speed as f32, aiming, dt);
    let lift = if e.player.on_ground && e.player.mode == crate::player::Mode::Walk && e.player.standing_on.is_none() {
        let p = e.player_local();
        e.road_lift(p.x, p.z, p.y) as f32
    } else {
        0.0
    };
    // (over a kerb in a step, not in a jerk)
    let ch = &mut e.character;
    ch.lift = if dt > 0.0 { ch.lift + (lift - ch.lift) * (1.0 - (-16.0 * dt).exp()) } else { lift };
    move_body(e, &mut st, before, horiz, dt);
    e.character.state = st.clone();
    // camera
    if third && !driving {
        update_camera(e, dt, input, st.speed);
    }
    // body
    e.character.visible = e.settings.view != "first" && (!driving || crate::interact::seated_in_vehicle(e));
    default_body(e);
    sync_body(e);
    animation::drive_animation(e, &st, dt);
    pose_mannequin(e, dt);
}

/// The angle from one horizontal direction to another about `up`, radians (+ to the right).
fn signed_angle(from: DVec3, to: DVec3, up: DVec3) -> f64 {
    let flat = |v: DVec3| (v - up * v.dot(up)).normalize_or_zero();
    let (a, b) = (flat(from), flat(to));
    b.cross(a).dot(up).atan2(a.dot(b))
}

/// The body's own movement for this frame (body.rs), and what the graph is told of it.
fn move_body(e: &mut Engine, st: &mut LocoState, before: DVec3, horiz: DVec3, dt: f32) {
    let up = e.player.up;
    let busy = e.interact.sessions.iter().any(|s| s.actor == crate::interact::Actor::Player);
    let pitch = e.player.pitch;
    let heading = e.player.heading;
    let ch = &mut e.character;
    let f = ch.facing;
    let right = f.cross(up);
    let (vr, va) = (horiz.dot(right), horiz.dot(f));
    // the direction the legs work in: from the velocity smoothed a little, so a change of keys passes through the blend
    ch.course[0].step(vr, 0.09, dt as f64);
    ch.course[1].step(va, 0.09, dt as f64);
    if st.speed > 0.15 {
        st.direction = (ch.course[0].x as f32).atan2(ch.course[1].x as f32).to_degrees();
    }
    let spin = (signed_angle(before, f, up).to_degrees() as f32 / dt.max(1e-3)).clamp(-720.0, 720.0);
    st.turn = if st.speed < 0.3 && st.aiming && ch.turning { spin } else { 0.0 };
    let yaw = -signed_angle(f, heading, up) as f32;
    ch.moves.track(st, glam::Vec2::new(-vr as f32, va as f32), glam::Vec2::new(yaw, pitch), dt);
    st.aim_w = ch.moves.aim_w.x.clamp(0.0, 1.0) as f32;
    st.fall = ch.moves.fall;
    st.fidget = ch.moves.fidget(busy || st.aiming);
}

/// Where the character's body stands (site frame, model space: feet at the origin, facing +Z): the player's
/// feet and facing, unless an interaction places it (a seat, a car).
pub fn player_place(e: &Engine) -> crate::skeleton::Xf {
    let scale = e.character.cfg.scale.max(0.01);
    if let Some(x) = crate::interact::place_override(e) {
        return crate::skeleton::Xf { s: scale, ..x };
    }
    let site = e.sites[e.frame_body];
    let feet = e.player.pos + e.player.up * (e.character.cfg.offset + e.character.lift) as f64;
    let local = site.to_local(feet);
    let (ex, _, ez) = site.axes_at(feet);
    let f = e.character.facing;
    let yaw = f.dot(ex).atan2(f.dot(ez)) as f32;
    crate::skeleton::Xf { t: local.as_vec3(), r: glam::Quat::from_rotation_y(yaw), s: scale }
}

/// The built-in mannequin's pose through the pose stages: interactions (sit, carry, reach, look), then the rag doll.
fn pose_mannequin(e: &mut Engine, dt: f32) {
    if !e.character.body_model().is_empty() {
        e.character.pose.clear();
        e.character.place = None;
        return;
    }
    let place = player_place(e);
    let mut pose = e.character.mannequin.local_pose();
    crate::interact::pose_player(e, place, &mut pose);
    crate::ragdoll::apply_player(e, place, &mut pose, dt);
    e.character.pose = pose;
    e.character.place = Some(place);
}

fn loco_state(e: &mut Engine, speed: f32, aiming: bool, dt: f32) -> LocoState {
    let p = &e.player;
    let up = p.up;
    let m = p.motor.as_ref();
    let stance = m.map(|m| m.stance).unwrap_or(Stance::Stand);
    let landed = m.and_then(|m| m.landed).map(|v| v as f32);
    let vertical = p.vel.dot(up) as f32;
    let grounded = p.on_ground;
    let ch = &mut e.character;
    let air_time = if grounded || p.swimming { 0.0 } else { ch.state.air_time + dt };
    if let Some(v) = landed
        && v > 4.0 {
            ch.land_timer = 0.25;
        }
    ch.land_timer = (ch.land_timer - dt).max(0.0);
    let t = tuning(&e.settings);
    let horiz = p.vel - up * p.vel.dot(up);
    let direction = if speed > 0.2 {
        let f = ch.facing;
        let r = f.cross(up);
        (horiz.dot(r) as f32).atan2(horiz.dot(f) as f32).to_degrees()
    } else {
        0.0
    };
    let action = if p.mode != crate::player::Mode::Walk {
        "fall"
    } else if p.swimming {
        "swim"
    } else if !grounded && air_time > 0.12 {
        if vertical > 0.5 { "jump" } else { "fall" }
    } else if !grounded && vertical > 1.0 {
        "jump"
    } else if ch.land_timer > 0.0 && speed < 1.0 {
        "land"
    } else if stance == Stance::Crouch {
        if speed > 0.3 { "crouch_walk" } else { "crouch_idle" }
    } else if speed < 0.25 {
        "idle"
    } else if (speed as f64) < (t.walk + t.run) * 0.5 {
        "walk"
    } else if (speed as f64) < (t.run + t.sprint) * 0.5 {
        "run"
    } else {
        "sprint"
    };
    LocoState { grounded, speed, vertical, direction, stance, action, swimming: p.swimming, aiming, sliding: m.is_some_and(|m| m.sliding), air_time, landed, ..Default::default() }
}

/// Bring the third person camera and the body to where the player is now, without a frame going by (tools move the
/// player and take a picture at once).
pub fn follow(e: &mut Engine) {
    let feet = e.player.pos;
    if !e.character.cam.valid || e.character.cam.last_feet.is_none_or(|l| l.distance(feet) > 0.01) {
        e.character.cam.reset();
    }
    update_camera(e, 0.0, &Default::default(), 0.0);
    e.character.visible = true;
    default_body(e);
    sync_body(e);
}

fn update_camera(e: &mut Engine, dt: f32, input: &crate::player::Input, speed: f32) {
    let p = cam_params(&e.settings);
    let fb = e.frame_body;
    let pl = &e.player;
    let target = Target {
        feet: pl.pos,
        up: pl.up,
        heading: pl.heading,
        pitch: pl.pitch as f64,
        eye_height: pl.eye_height as f64,
        aim: input.aim && !pl.swimming,
        sprint: ((speed - e.settings.char_run_speed) / (e.settings.char_sprint_speed - e.settings.char_run_speed).max(0.1)).clamp(0.0, 1.0) as f64,
        side: if e.character.left_shoulder { -1.0 } else { 1.0 },
        vel: pl.vel - pl.up * pl.vel.dot(pl.up),
        grade: pl.motor.as_ref().map_or(0.0, |m| m.grade),
    };
    let data = e.cosmos.bodies[fb].data.clone();
    let stamps = e.body_stamps[fb].clone();
    let r0 = data.radius;
    let pivot = pl.pos + pl.up * (pl.eye_height as f64 * p.height);
    let pivot_water = water_surface(e, pivot.normalize_or_zero());
    let head_under = pivot_water.is_some_and(|w| pivot.length() - r0 < w);
    // things the camera can hit near the character
    let near = 12.0 + p.distance;
    let arches = e.arches.near(pl.pos, near + 30.0);
    let stacks = e.arches.near_stacks(pl.pos, near + 30.0);
    let blocks = e.arches.near_blocks(pl.pos, near + 30.0);
    // (cars pass: a camera that jumps at every one of them is worse)
    let solids: Vec<crate::solids::Solid> = crate::worldphys::things_within(e, near).into_iter().filter(|t| t.id < crate::worldphys::VEHICLE_ID).map(|t| t.solid).collect();
    let forest = &e.forest;
    let ground = |q: DVec3| data.height_dir(q.normalize_or_zero(), &stamps) as f64;
    let blocked = |q: DVec3| -> bool {
        let alt = q.length() - r0;
        if alt < ground(q) + 0.12 {
            return true;
        }
        let qu = q.normalize_or_zero();
        if solids.iter().any(|s| s.center.distance_squared(q) < (s.reach + 0.1).powi(2) && s.dist(q).0 < 0.1) {
            return true;
        }
        if arches.iter().any(|a| a.push(q, 0.1, 0.1).0.distance_squared(q) > 1e-8) {
            return true;
        }
        if stacks.iter().any(|s| s.push(q, 0.1, 0.1).distance_squared(q) > 1e-8) || blocks.iter().any(|b| b.push(q, 0.1, 0.1, qu).distance_squared(q) > 1e-8) {
            return true;
        }
        // the trunks the player collides with
        forest.collide(q, 0.12, 0.2).distance_squared(q) > 1e-8
    };
    let clamp = |q: DVec3| -> DVec3 {
        let dir = q.normalize_or_zero();
        let mut alt = q.length() - r0;
        alt = alt.max(ground(q) + 0.25);
        if let Some(w) = water_surface(e, dir) {
            // never straddle the water surface: above it when the character's head is above, below when diving
            if head_under {
                alt = alt.min(w - 0.3);
                alt = alt.max(ground(q) + 0.25);
            } else {
                alt = alt.max(w + 0.35);
            }
        }
        dir * (r0 + alt)
    };
    let mut rig = e.character.cam.clone();
    rig.update(&target, &p, dt as f64, &blocked, &clamp);
    e.character.cam = rig;
}

/// The camera for `Engine::camera_rig` in third person: (eye, look, fov), or None when not in third person.
pub fn camera(e: &Engine) -> Option<(DVec3, DVec3, Option<f32>)> {
    if e.settings.view != "third" || e.vehicles.driving.is_some() || !e.character.cam.valid {
        return None;
    }
    let r = &e.character.cam;
    Some((r.eye, r.look, Some(r.fov_deg)))
}

/// Body frame axes of the character's model space (right-handed, y up, z forward, so x is the character's left).
fn body_axes(e: &Engine) -> (DVec3, DVec3, DVec3) {
    let up = e.player.up;
    let f = (e.character.facing - up * e.character.facing.dot(up)).normalize_or(e.player.heading);
    (up.cross(f), up, f)
}

/// The entity a glTF body is drawn as, standing at `at` (site frame). It is made again at run time, never saved.
pub fn body_entity(model: &str, color: [f32; 3], body: String, at: Vec3) -> Entity {
    Entity { name: "player_body".into(), mesh: model.into(), tags: vec![BODY_TAG.into()], position: at.to_array(), collider: false, color, body, foot_ik: true, ..Default::default() }
}

/// Is this a player's body (left in a save by versions that lost track of theirs)?
pub fn is_body(x: &Entity) -> bool {
    x.tags.iter().any(|t| t == BODY_TAG)
}

/// Keep the glTF body entity in step with the player (or hidden); create it when missing.
fn sync_body(e: &mut Engine) {
    let model = e.character.body_model().to_string();
    if model.is_empty() {
        if let Some(id) = e.character.body_entity.take() {
            e.scripts.ctx.borrow_mut().entities.retain(|x| x.id != id);
        }
        return;
    }
    let fb = e.frame_body;
    let site = e.sites[fb];
    let exists = e.character.body_entity.is_some_and(|id| e.scripts.ctx.borrow().entities.iter().any(|x| x.id == id && x.mesh == model));
    if !exists {
        if let Some(id) = e.character.body_entity.take() {
            e.scripts.ctx.borrow_mut().entities.retain(|x| x.id != id);
        }
        let ent = body_entity(&model, e.character.cfg.color, e.frame_body_name(), player_place(e).t);
        e.character.body_entity = Some(e.spawn_entity(ent));
    }
    let id = e.character.body_entity.unwrap_or(0);
    let _ = site;
    let place = player_place(e);
    let local = place.t;
    let (yaw0, _, _) = place.r.to_euler(glam::EulerRot::YXZ);
    let yaw = yaw0.to_degrees() + e.character.cfg.yaw_offset;
    let s = if e.character.visible { e.character.cfg.scale } else { 0.0 };
    let body = e.frame_body_name();
    let mut c = e.scripts.ctx.borrow_mut();
    if let Some(x) = c.entities.iter_mut().find(|x| x.id == id) {
        x.position = [local.x, local.y, local.z];
        x.rotation = [yaw, 0.0, 0.0];
        x.scale = [s; 3];
        x.snap_to_ground = false;
        x.foot_ik = true;
        x.body = body;
        x.color = e.character.cfg.color;
    }
}

/// Draw the built-in mannequin (third person and the 2.5D views; a glTF body is drawn as an entity).
pub fn draw(e: &mut Engine, b2r: DMat3, center: DVec3, ents: &mut Vec<EntityDraw>) {
    if !e.character.visible || !e.character.body_model().is_empty() {
        return;
    }
    if !e.character.meshes_ready {
        for (name, m) in mannequin::meshes() {
            if !e.renderer.ent_meshes.contains_key(name) {
                e.renderer.add_entity_mesh(name, &m);
            }
        }
        e.character.meshes_ready = true;
    }
    let scale = e.character.cfg.scale.max(0.01);
    let root = match e.character.place {
        Some(pl) if e.character.pose.len() == mannequin::NODES => {
            // the pose stages placed it: site frame -> body frame -> render frame
            let site = e.sites[e.frame_body];
            let pb = site.to_body(pl.t.as_dvec3());
            let (ex, eu, ez) = site.axes_at(pb);
            let to_body = |v: Vec3| ex * v.x as f64 + eu * v.y as f64 + ez * v.z as f64;
            let cols = DMat3::from_cols(to_body(pl.r * Vec3::X), to_body(pl.r * Vec3::Y), to_body(pl.r * Vec3::Z));
            let rel = (b2r * pb + center).as_vec3();
            Mat4::from_translation(rel) * Mat4::from_mat3((b2r * cols).as_mat3()) * Mat4::from_scale(Vec3::splat(scale))
        }
        _ => {
            let (r, u, f) = body_axes(e);
            let rel = (b2r * e.player.pos + center).as_vec3();
            let frame: Mat3 = (b2r * DMat3::from_cols(r, u, f)).as_mat3();
            Mat4::from_translation(rel) * Mat4::from_mat3(frame) * Mat4::from_scale(Vec3::splat(scale))
        }
    };
    let tint = e.character.cfg.color;
    let pieces = if e.character.pose.len() == mannequin::NODES { mannequin::pieces_pose(root, &e.character.pose) } else { e.character.mannequin.pieces(root) };
    for (i, (shape, m, col)) in pieces.into_iter().enumerate() {
        let Some(&mesh) = e.renderer.ent_meshes.get(mannequin::mesh_name(shape)) else { continue };
        ents.push(EntityDraw { mesh, gpu: EntGpu { model: m.to_cols_array_2d(), color: [col[0] * tint[0], col[1] * tint[1], col[2] * tint[2], 1.0], params: [0.0; 4], shade: [0.0; 4] } });
        if let Some(d) = ents.last() {
            e.movers.track(crate::movers::Key::Player(i as u32), d, b2r, center);
        }
    }
}

/// For `get_state`: the camera mode and the character.
pub fn state_json(e: &Engine) -> Value {
    let s = &e.character.state;
    json!({
        "view": e.settings.view,
        "camera": if e.settings.view == "third" { json!({"distance": r2(e.character.cam.dist.x), "shoulder": if e.character.left_shoulder { "left" } else { "right" }, "blocked": e.character.cam.blocked, "fov": r2(e.character.cam.fov_deg as f64), "aiming": s.aiming}) } else { Value::Null },
        "character": {
            "active": active(e), "visible": e.character.visible, "grounded": s.grounded, "speed": r2(s.speed as f64), "vertical_speed": r2(s.vertical as f64),
            "stance": s.stance, "action": s.action, "direction": r2(s.direction as f64), "swimming": s.swimming, "aiming": s.aiming, "sliding": s.sliding,
            "facing_yaw_deg": r2(facing_yaw(e) as f64), "model": model_name(e),
            "clip": e.character.clip, "entity": e.character.body_entity,
        }
    })
}

/// The body in use as the tools name it: the model's file, or "mannequin".
fn model_name(e: &Engine) -> String {
    let m = e.character.body_model();
    if m.is_empty() { MANNEQUIN.into() } else { m.into() }
}

fn r2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn facing_yaw(e: &Engine) -> f32 {
    let site = e.sites[e.frame_body];
    let (ex, _, ez) = site.axes_at(e.player.pos);
    let f = e.character.facing;
    (f.dot(ex).atan2(-f.dot(ez)).to_degrees() as f32).rem_euclid(360.0)
}

/// Saved with scenes: the model config (the mannequin saves nothing).
pub fn save(e: &Engine) -> Value {
    if e.character.cfg == ModelCfg::standard() { Value::Null } else { serde_json::to_value(&e.character.cfg).unwrap_or(Value::Null) }
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    if v.is_null() {
        e.character.cfg = ModelCfg::standard();
        return Ok(());
    }
    set_character(e, v).map(|_| ())
}

fn set_character(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let mut cfg = e.character.cfg.clone();
    if let Some(m) = p.get("model") {
        let m = m.as_str().ok_or("model must be a path to a .gltf/.glb file, \"mannequin\" for the plain built-in body, or \"default\" for the default person")?;
        let m = if m == "default" { "" } else { m };
        // character:<name>: a Character Studio person (made now if needed)
        let made = crate::charstudio::model_path(m)?;
        let m = made.as_str();
        if !m.is_empty() && m != MANNEQUIN {
            crate::agent::check_path(m, Some(&["gltf", "glb"]))?;
            e.anims.model(m).map_err(|err| format!("cannot load {m}: {err}"))?;
        }
        if m != cfg.model {
            cfg.clips.clear();
            cfg.clip_speeds.clear();
            cfg.yaw_offset = 0.0;
            cfg.offset = 0.0;
        }
        cfg.model = m.to_string();
    }
    if let Some(s) = p.get("scale") {
        let s = s.as_f64().filter(|s| s.is_finite() && *s > 0.0 && *s < 1000.0).ok_or("scale must be a number above 0")?;
        cfg.scale = s as f32;
    }
    if let Some(c) = p.get("clips") {
        let map = c.as_object().ok_or("clips must be an object like {\"walk\": \"Walk\", \"run\": \"Run\"}")?;
        for (k, v) in map {
            if !animation::SLOTS.contains(&k.as_str()) {
                let hint = crate::settings::suggest(k, animation::SLOTS.iter().copied()).map(|s| format!(" (did you mean '{s}'?)")).unwrap_or_default();
                return Err(format!("unknown clip slot '{k}'{hint}; slots: {}", animation::SLOTS.join(", ")));
            }
            if v.is_null() || v.as_str() == Some("") {
                cfg.clips.remove(k);
            } else if let Some(name) = v.as_str() {
                cfg.clips.insert(k.clone(), name.to_string());
            } else {
                return Err(format!("clips.{k} must be a clip name"));
            }
        }
    }
    if let Some(c) = p.get("clip_speeds") {
        let map = c.as_object().ok_or("clip_speeds must be an object like {\"walk\": 1.4}")?;
        for (k, v) in map {
            let s = v.as_f64().filter(|s| s.is_finite() && *s > 0.0).ok_or(format!("clip_speeds.{k} must be a speed in m/s above 0"))?;
            cfg.clip_speeds.insert(k.clone(), s as f32);
        }
    }
    if let Some(y) = p.get("yaw_offset").and_then(Value::as_f64) {
        cfg.yaw_offset = y as f32;
    }
    if let Some(o) = p.get("offset").and_then(Value::as_f64) {
        cfg.offset = (o as f32).clamp(-10.0, 10.0);
    }
    if let Some(c) = p.get("color") {
        let c: [f32; 3] = serde_json::from_value(c.clone()).map_err(|_| "color must be [r, g, b]")?;
        cfg.color = c;
    }
    let mut warnings = vec![];
    let mut clips = vec![];
    let plain = cfg.model.is_empty() || cfg.model == MANNEQUIN;
    if !plain {
        let model = e.anims.model(&cfg.model)?;
        clips = model.clips.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        for (slot, name) in &cfg.clips {
            if !clips.contains(name) {
                warnings.push(format!("clips.{slot}: the model has no clip '{name}' (it has {}); falls back", clips.join(", ")));
            }
        }
    }
    let resolved: serde_json::Map<String, Value> = animation::SLOTS
        .iter()
        .map(|s| (s.to_string(), if plain { json!("built in") } else { json!(animation::resolve_clip(s, &cfg.clips, &clips).map(|c| c.0)) }))
        .collect();
    e.character.cfg = cfg.clone();
    Ok(json!({"model": if cfg.model.is_empty() { "default".to_string() } else { cfg.model.clone() }, "scale": cfg.scale, "clips": resolved, "available_clips": clips, "warnings": warnings,
              "note": if e.settings.view == "third" { "" } else { "the body is drawn in third person: set_settings {view: \"third\"} or the console 'view 3p'" }}))
}

// ------------------------------------------------------------------ console and tools

pub fn console(e: &mut Engine, cmd: &str, _args: &[&str]) -> Result<String, String> {
    match cmd {
        "shoulder" => {
            e.character.left_shoulder = !e.character.left_shoulder;
            Ok(format!("camera over the {} shoulder", if e.character.left_shoulder { "left" } else { "right" }))
        }
        _ => {
            let s = state_json(e);
            Ok(format!("view {}; character {}", e.settings.view, s["character"]))
        }
    }
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{num, obj, string, Tool};
    vec![
        Tool::new("set_player_character", "character", "Choose the player's body for third person: a glTF/glb model with a map from animation slots (idle, walk, run, sprint, jump, fall, land, crouch_idle, crouch_walk, swim, swim_idle, aim, roll, walk_back, walk_left, walk_right) to the model's clip names. A missing slot falls back (sprint -> run -> walk, crouch_walk -> walk, fall -> jump -> idle...); clips named like the slot are found by themselves. People made by create_character bring the whole clip library and need no map. model \"default\" (or \"\") is the default person (preset marcus), \"mannequin\" the plain built-in figure. Saved with scenes. The body is drawn when view is \"third\" (set_settings {view: \"third\"}).")
            .param(string("model", "Path to a .gltf/.glb file, \"character:<name>\" (a person from create_character, or a preset such as character:ruth), \"default\" or \"mannequin\"."))
            .param(num("scale", "Uniform scale of the model (default 1).").range(0.0001, 1000.0))
            .param(obj("clips", "{slot: clip name}, e.g. {\"idle\": \"Survey\", \"walk\": \"Walk\", \"run\": \"Run\"}. \"\" clears a slot."))
            .param(obj("clip_speeds", "{slot: m/s}: the ground speed at which a slot's clip plays at speed 1 (defaults: walk 1.5, run 4.2, sprint 7, swim 2). Playback follows the ground speed to keep the feet from sliding."))
            .param(num("yaw_offset", "Degrees added to the model's heading (glTF faces +Z; 180 for a model facing -Z)."))
            .param(num("offset", "Metres to raise (or lower) the model so its feet meet the ground.").range(-10.0, 10.0))
            .param(crate::tools::vec3("color", "Colour multiplier [r, g, b] (1,1,1 = the model's own)."))
            .returns("{model, scale, clips: {slot: resolved clip or null}, available_clips, warnings}")
            .run(set_character),
        Tool::new("character_state", "character", "The camera mode (view) and the player's character: grounded, speed, vertical speed, stance (stand/crouch), action (the animation slot: idle, walk, run, sprint, jump, fall, land, crouch_idle, crouch_walk, swim), aiming, sliding, facing, model and clip, and the third-person camera (distance, shoulder, blocked, fov). get_state has the same under 'character'.")
            .returns("{view, camera, character: {active, visible, grounded, speed, stance, action, ...}}")
            .run(|e, _| Ok(state_json(e))),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_feed_the_tunables() {
        let s = crate::settings::Settings::default();
        let t = tuning(&s);
        assert!(t.walk < t.run && t.run < t.sprint);
        let p = cam_params(&s);
        assert!(p.aim_distance < p.distance && p.aim_fov < p.fov);
        assert_eq!(s.view, "first", "first person stays the default");
        // every new setting is documented (describe_settings)
        for k in ["cam_distance", "cam_shoulder", "cam_aim_fov", "cam_collision", "char_walk_speed", "char_run_speed", "char_sprint_speed", "char_turn_rate", "char_coyote_time", "char_jump_buffer", "char_slope_limit"] {
            assert!(crate::settings::setting_info(k).is_some(), "{k} has no settings row");
        }
        let mut s = s;
        s.set_field("view", json!("3p")).unwrap();
        assert_eq!(s.view, "third");
        s.set_field("view", json!("1p")).unwrap();
        assert_eq!(s.view, "first");
        assert!(s.set_field("view", json!("4p")).is_err());
    }
}
