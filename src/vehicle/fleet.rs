//! The simulation levels in the running engine: the Rust API a traffic AI drives, the agent tools and the
//! console commands. The levels themselves are in levels.rs, collisions in collide.rs.
//!
//! A traffic AI typically:
//!
//! ```ignore
//! let id = fleet::spawn(e, &TrafficSpawn { kind: CarKind::Procedural("sedan".into()), x, z, yaw_deg, level: Some(Level::Light), ..Default::default() })?;
//! fleet::set_path(e, id, Some(VehPath::new(points, limits, false)), Some(13.9))?;
//! // every frame or so
//! for ch in fleet::take_level_changes(e) { /* ch.id moved from ch.from to ch.to */ }
//! let p = fleet::pose(e, id).unwrap(); // position, yaw, speed, level, progress along the path
//! ```

// The Rust API below is for the traffic AI (built next); until it lands some of it is used by nobody.
#![allow(dead_code)]

use super::levels::{Level, LevelChange, VehPath, LEVEL_NAMES};
use super::world;
use crate::engine::Engine;
use glam::DVec3;
use serde_json::{json, Value};

/// What to spawn.
#[derive(Clone, Debug)]
pub enum CarKind {
    /// a built-in car: `sedan`, `hatch` or `van` (Rigid and Light levels)
    Procedural(String),
    /// a BeamNG mod's model and configuration ("" for the default)
    Mod { model: String, config: String },
}

impl Default for CarKind {
    fn default() -> Self {
        CarKind::Procedural("sedan".into())
    }
}

#[derive(Clone, Debug, Default)]
pub struct TrafficSpawn {
    pub kind: CarKind,
    /// site frame, metres (the height comes from the ground)
    pub x: f64,
    pub z: f64,
    /// heading, degrees (0 north, 90 east)
    pub yaw_deg: f64,
    /// the level to start at (default Light for procedural cars, Full for mods); the policy may change it
    pub level: Option<Level>,
    /// keep that level (the policy leaves the car alone)
    pub pin: bool,
    pub path: Option<VehPath>,
    /// cruising speed on the path, m/s
    pub target_speed: f64,
    /// linear RGB
    pub paint: Option<[f32; 3]>,
    pub name: Option<String>,
}

/// Where a vehicle is and how it is simulated.
#[derive(Clone, Debug)]
pub struct Pose {
    pub id: u32,
    /// centre of mass, site frame
    pub position: DVec3,
    pub yaw_deg: f64,
    pub forward: DVec3,
    /// forward speed, m/s
    pub speed: f64,
    pub level: Level,
    /// metres along its path, and whether it has reached the end (or has no path)
    pub progress: f64,
    pub path_done: bool,
}

/// Spawn a vehicle for traffic. Returns its id.
pub fn spawn(e: &mut Engine, s: &TrafficSpawn) -> Result<u32, String> {
    let (model, config, default_level) = match &s.kind {
        CarKind::Procedural(k) => ("procedural".to_string(), k.clone(), Level::Light),
        CarKind::Mod { model, config } => (model.clone(), config.clone(), Level::Full),
    };
    let level = s.level.unwrap_or(default_level);
    let mut p = json!({"model": model, "config": config, "position": [s.x, s.z], "yaw": s.yaw_deg, "level": level.max(Level::Light).name(), "pin_level": s.pin});
    if let Some(c) = s.paint {
        p["paint"] = json!(c);
    }
    if let Some(n) = &s.name {
        p["name"] = json!(n);
    }
    let out = world::spawn(e, &p)?;
    let id = out["id"].as_u64().unwrap_or(0) as u32;
    if let Some(v) = e.vehicles.get_mut(id) {
        v.sim.controls.handbrake = 0.0;
    }
    if s.path.is_some() {
        set_path(e, id, s.path.clone(), Some(s.target_speed))?;
    }
    if level == Level::Abstract {
        set_level(e, id, Some(Level::Abstract), s.pin)?;
    }
    Ok(id)
}

/// Give a vehicle a path (or take it away with None), and optionally its cruising speed.
pub fn set_path(e: &mut Engine, id: u32, path: Option<VehPath>, target_speed: Option<f64>) -> Result<(), String> {
    let v = e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?;
    v.lv.set_path(path, &v.sim);
    if let Some(t) = target_speed {
        v.lv.target_speed = t.max(0.0);
    }
    if v.lv.path.is_some() {
        v.sim.controls.handbrake = 0.0;
    }
    Ok(())
}

pub fn set_target_speed(e: &mut Engine, id: u32, speed: f64) -> Result<(), String> {
    e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?.lv.target_speed = speed.max(0.0);
    Ok(())
}

/// Rigid and Full cars with a path drive it themselves unless this is off (then set their controls).
pub fn set_autopilot(e: &mut Engine, id: u32, on: bool) -> Result<(), String> {
    e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?.lv.autopilot = on;
    Ok(())
}

/// Put a vehicle at a level now (`pin`: and keep it there), or hand it back to the policy with None.
pub fn set_level(e: &mut Engine, id: u32, level: Option<Level>, pin: bool) -> Result<Level, String> {
    let fb = e.frame_body;
    let ground = world::site_ground(e, fb);
    let now = e.time;
    let v = e.vehicles.get_mut(id).ok_or_else(|| format!("no vehicle {id}"))?;
    let Some(l) = level else {
        v.lv.pinned = None;
        return Ok(v.lv.level);
    };
    if l > v.lv.max_level {
        return Err(format!("vehicle {id} can run at most at level {} (procedural cars have no soft-body tyres)", v.lv.max_level.name()));
    }
    let from = v.lv.level;
    super::decks::from_height(v.sim.com.y, || super::levels::transition(&mut v.sim, &mut v.lv, &v.def, l, &ground))?;
    v.lv.pinned = pin.then_some(l);
    v.lv.since = now;
    v.lv.reason = "set".into();
    if from != l {
        e.vehicles.fleet.changes.push(LevelChange { id, from, to: l, reason: "set".into() });
    }
    Ok(l)
}

pub fn pose(e: &Engine, id: u32) -> Option<Pose> {
    let v = e.vehicles.get(id)?;
    let (position, yaw, speed) = v.lv.pose(&v.sim);
    let done = v.lv.path.as_ref().is_none_or(|p| p.remaining(v.lv.progress) < 1.0);
    Some(Pose { id, position, yaw_deg: yaw.to_degrees().rem_euclid(360.0), forward: DVec3::new(yaw.sin(), 0.0, -yaw.cos()), speed, level: v.lv.level, progress: v.lv.progress, path_done: done })
}

pub fn poses(e: &Engine) -> Vec<Pose> {
    e.vehicles.list.iter().filter_map(|v| pose(e, v.id)).collect()
}

/// Level changes since the last call (the policy's and `set_level`'s), oldest first.
pub fn take_level_changes(e: &mut Engine) -> Vec<LevelChange> {
    e.vehicles.fleet.take_changes()
}

/// Vehicles at each level: [full, rigid, light, abstract].
pub fn counts(e: &Engine) -> [usize; 4] {
    let mut c = [0; 4];
    for v in &e.vehicles.list {
        c[match v.lv.level {
            Level::Full => 0,
            Level::Rigid => 1,
            Level::Light => 2,
            Level::Abstract => 3,
        }] += 1;
    }
    c
}

// ------------------------------------------------------------------ tools

fn summary(e: &Engine) -> Value {
    let site = e.sites[e.frame_body];
    let viewer = site.to_local(e.player.pos);
    let c = counts(e);
    let f = &e.vehicles.fleet;
    let tm = &f.timings;
    let r2 = |x: f64| (x * 100.0).round() / 100.0;
    let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
    json!({
        "settings": e.vehicles.cfg.levels,
        "counts": {"full": c[0], "rigid": c[1], "light": c[2], "abstract": c[3]},
        "timings_ms": {
            "frame": r3(tm.frame_ms), "policy": r3(tm.policy_ms), "collisions": r3(tm.collision_ms),
            "full": r3(tm.level_ms[0]), "rigid": r3(tm.level_ms[1]), "light": r3(tm.level_ms[2]), "abstract": r3(tm.level_ms[3]),
            "per_car_average": {"full": r3(f.avg_ms[0]), "rigid": r3(f.avg_ms[1]), "light": r3(f.avg_ms[2]), "abstract": r3(f.avg_ms[3])},
            "solver_steps": tm.steps, "islands": tm.islands, "candidate_pairs": tm.pairs,
        },
        "vehicles": e.vehicles.list.iter().map(|v| {
            let (p, _, sp) = v.lv.pose(&v.sim);
            json!({"id": v.id, "name": v.name, "level": v.lv.level.name(), "reason": v.lv.reason, "pinned": v.lv.pinned.map(|l| l.name()), "max_level": v.lv.max_level.name(), "distance_m": r2((p - viewer).length()), "speed_ms": r2(sp), "has_path": v.lv.path.is_some(), "cost_ms": r3(v.lv.cost_ms)})
        }).collect::<Vec<_>>(),
        "recent_collisions": f.recent,
    })
}

fn t_levels(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let c = &mut e.vehicles.cfg.levels;
    let b = |k: &str| p.get(k).and_then(Value::as_bool);
    let f = |k: &str| p.get(k).and_then(Value::as_f64);
    let u = |k: &str| p.get(k).and_then(Value::as_u64).map(|x| x as usize);
    if let Some(x) = b("auto") { c.auto = x; }
    if let Some(x) = u("full_budget") { c.full_budget = x; }
    if let Some(x) = u("rigid_budget") { c.rigid_budget = x; }
    if let Some(x) = f("full_radius") { c.full_radius = x.max(0.0); }
    if let Some(x) = f("rigid_radius") { c.rigid_radius = x.max(0.0); }
    if let Some(x) = f("light_radius") { c.light_radius = x.max(0.0); }
    if let Some(x) = f("hysteresis") { c.hysteresis = x.clamp(0.0, 2.0); }
    if let Some(x) = f("min_dwell") { c.min_dwell = x.max(0.0); }
    if let Some(x) = f("collision_hold") { c.collision_hold = x.max(0.0); }
    if let Some(x) = f("near_time") { c.near_time = x.clamp(0.0, 5.0); }
    if let Some(x) = b("collisions") { c.collisions = x; }
    if let Some(x) = f("contact_radius") { c.contact.radius = x.clamp(0.01, 0.2); }
    if let Some(x) = f("contact_friction") { c.contact.friction = x.clamp(0.0, 2.0); }
    Ok(summary(e))
}

fn id_of(e: &Engine, p: &Value) -> Result<u32, String> {
    if let Some(i) = p.get("id").and_then(Value::as_u64) {
        return Ok(i as u32);
    }
    match (e.vehicles.driving, e.vehicles.list.len()) {
        (Some(d), _) => Ok(d),
        (None, 1) => Ok(e.vehicles.list[0].id),
        _ => Err("pass id".into()),
    }
}

fn t_set_level(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    let ls = p.get("level").and_then(Value::as_str).ok_or("level is required: full, rigid, light, abstract or auto")?;
    let pin = p.get("pin").and_then(Value::as_bool).unwrap_or(true);
    let level = if ls == "auto" { None } else { Some(Level::parse(ls).ok_or_else(|| format!("level: one of {} or auto", LEVEL_NAMES.join(", ")))?) };
    let now = set_level(e, id, level, pin)?;
    let v = e.vehicles.get(id).unwrap();
    Ok(json!({"id": id, "level": now.name(), "pinned": v.lv.pinned.map(|l| l.name())}))
}

fn t_path(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let id = id_of(e, p)?;
    if p.get("clear").and_then(Value::as_bool).unwrap_or(false) {
        set_path(e, id, None, None)?;
        return Ok(json!({"id": id, "path": null}));
    }
    let pts = p.get("points").and_then(Value::as_array).ok_or("points is required: [[x, z], ...] or [[x, y, z], ...]")?;
    let mut points = vec![];
    for q in pts {
        let a = q.as_array().ok_or("each point is [x, z] or [x, y, z]")?;
        let g = |i: usize| a.get(i).and_then(Value::as_f64).unwrap_or(0.0);
        points.push(match a.len() {
            2 => DVec3::new(g(0), 0.0, g(1)),
            3 => DVec3::new(g(0), g(1), g(2)),
            _ => return Err("each point is [x, z] or [x, y, z]".into()),
        });
    }
    if points.len() < 2 {
        return Err("a path needs at least two points".into());
    }
    let limits: Vec<f64> = match p.get("speed_limits") {
        Some(Value::Number(n)) => vec![n.as_f64().unwrap_or(f64::INFINITY); points.len()],
        Some(Value::Array(a)) => {
            if a.len() != points.len() {
                return Err(format!("speed_limits: one per point ({}), or a single number", points.len()));
            }
            a.iter().map(|x| x.as_f64().unwrap_or(f64::INFINITY)).collect()
        }
        _ => vec![],
    };
    let looped = p.get("loop").and_then(Value::as_bool).unwrap_or(false);
    let path = VehPath::new(points, limits, looped);
    let len = path.length();
    let target = p.get("target_speed").and_then(Value::as_f64).or(Some(e.vehicles.get(id).map(|v| v.lv.target_speed).filter(|t| *t > 0.0).unwrap_or(13.9)));
    set_path(e, id, Some(path), target)?;
    if let Some(a) = p.get("autopilot").and_then(Value::as_bool) {
        set_autopilot(e, id, a)?;
    }
    let v = e.vehicles.get(id).unwrap();
    Ok(json!({"id": id, "length_m": len.round(), "progress_m": v.lv.progress.round(), "target_speed_ms": v.lv.target_speed, "level": v.lv.level.name(), "autopilot": v.lv.autopilot}))
}

pub fn tools() -> Vec<crate::tools::Tool> {
    use crate::tools::{arr, any, boolean, int, num, string, Tool};
    vec![
        Tool::new("vehicle_levels", "vehicles", "Vehicle simulation levels: full (soft body), rigid (one rigid body with suspension, tyres and drivetrain), light (kinematic car on a path) and abstract (route position only, not drawn). Shows how many vehicles are at each level, why, the CPU cost per level and per car, and recent car-to-car collisions; any parameter changes the level policy (saved with scenes as part of the vehicle physics).")
            .param(boolean("auto", "Let the policy pick levels by distance and budget (false: vehicles keep their level; the driven car and cars in a crash still go full)."))
            .param(int("full_budget", "Soft-body cars allowed besides the driven car and cars in or near a crash (default 3)."))
            .param(int("rigid_budget", "Rigid-body cars allowed (default 12)."))
            .param(num("full_radius", "Within this distance of the viewer (m) a car may be full (default 60).").range(0.0, 100000.0))
            .param(num("rigid_radius", "... rigid (default 150).").range(0.0, 100000.0))
            .param(num("light_radius", "... light (default 600); beyond it, cars with a path go abstract.").range(0.0, 100000.0))
            .param(num("hysteresis", "A car keeps its level until this fraction beyond the radius (default 0.15).").range(0.0, 2.0))
            .param(num("min_dwell", "Seconds at a level before a car may be demoted again (default 1).").range(0.0, 60.0))
            .param(num("collision_hold", "Seconds a car stays full after touching another (default 5).").range(0.0, 600.0))
            .param(num("near_time", "Look-ahead in seconds: cars about to collide go full (default 1).").range(0.0, 5.0))
            .param(boolean("collisions", "Vehicle-to-vehicle collisions on (default true)."))
            .param(num("contact_radius", "Half thickness of the collision shell round each car triangle, m (default 0.05).").range(0.01, 0.2))
            .param(num("contact_friction", "Friction between cars (default 0.5).").range(0.0, 2.0))
            .returns("{settings, counts: {full, rigid, light, abstract}, timings_ms: {frame, policy, collisions, full, rigid, light, abstract, per_car_average, solver_steps, islands, candidate_pairs}, vehicles: [{id, name, level, reason, pinned, max_level, distance_m, speed_ms, has_path, cost_ms}], recent_collisions}")
            .run(t_levels),
        Tool::new("set_vehicle_level", "vehicles", "Put a vehicle at a simulation level now: full, rigid, light or abstract (abstract needs a path), or 'auto' to hand it back to the policy. The change keeps its shape (dents survive), pose and speed.")
            .param(int("id", "Vehicle id."))
            .param(string("level", "full, rigid, light, abstract or auto.").choices(&["full", "rigid", "light", "abstract", "auto"]).req())
            .param(boolean("pin", "Keep it there (default true); false lets the policy change it again."))
            .returns("{id, level, pinned}")
            .run(t_set_level),
        Tool::new("vehicle_path", "vehicles", "Give a vehicle a route to drive: a polyline with speed limits and a cruising speed. Light and abstract cars follow it kinematically; rigid and full cars drive it with pedals and steering (autopilot). Cars slow for bends, for the car ahead and stop at the end.")
            .param(int("id", "Vehicle id."))
            .param(arr("points", "[[x, z], ...] or [[x, y, z], ...] in the site frame, at least two."))
            .param(any("speed_limits", "m/s: one number for the whole path, or one per point (applies to the segment that starts there)."))
            .param(num("target_speed", "Cruising speed, m/s (default 13.9, 50 km/h).").range(0.0, 100.0))
            .param(boolean("loop", "Join the last point back to the first."))
            .param(boolean("autopilot", "Rigid and full cars drive the path themselves (default true)."))
            .param(boolean("clear", "Remove the path."))
            .returns("{id, length_m, progress_m, target_speed_ms, level, autopilot}")
            .run(t_path),
    ]
}

/// Console: `carlevels` (summary), `carlevel <id> <full|rigid|light|abstract|auto>`, `trafficloop <n> [kind]`
/// (procedural cars on a loop round the player; `traffic` is the traffic AI, src/traffic/).
pub fn console(e: &mut Engine, cmd: &str, args: &[&str]) -> Result<String, String> {
    match cmd {
        "carlevels" => {
            let s = summary(e);
            let c = &s["counts"];
            let t = &s["timings_ms"];
            Ok(format!("full {} rigid {} light {} abstract {}; ms per car: full {} rigid {} light {} abstract {}; collisions {} ms", c["full"], c["rigid"], c["light"], c["abstract"], t["per_car_average"]["full"], t["per_car_average"]["rigid"], t["per_car_average"]["light"], t["per_car_average"]["abstract"], t["collisions"]))
        }
        "carlevel" => {
            let (Some(id), Some(l)) = (args.first().and_then(|x| x.parse::<u32>().ok()), args.get(1)) else { return Err("carlevel <id> <full|rigid|light|abstract|auto>".into()) };
            let r = t_set_level(e, &json!({"id": id, "level": l}))?;
            Ok(format!("vehicle {id}: {}", r["level"].as_str().unwrap_or("")))
        }
        "trafficloop" => {
            let n: usize = args.first().and_then(|x| x.parse().ok()).unwrap_or(6).min(200);
            let kind = args.get(1).copied().unwrap_or("sedan");
            let site = e.sites[e.frame_body];
            let me = site.to_local(e.player.pos);
            // a loop 40 m round the player, cars spread along it
            let pts: Vec<DVec3> = (0..24).map(|k| {
                let a = k as f64 / 24.0 * std::f64::consts::TAU;
                DVec3::new(me.x + 40.0 * a.cos(), 0.0, me.z + 40.0 * a.sin())
            }).collect();
            let path = VehPath::new(pts, vec![], true);
            let len = path.length();
            let mut ids = vec![];
            for i in 0..n {
                let s = len * i as f64 / n as f64;
                let (p, t) = path.at(s);
                let yaw = t.x.atan2(-t.z).to_degrees();
                let paint = [[0.5, 0.05, 0.04], [0.04, 0.12, 0.45], [0.7, 0.7, 0.7], [0.05, 0.05, 0.05], [0.6, 0.45, 0.05]][i % 5];
                ids.push(spawn(e, &TrafficSpawn { kind: CarKind::Procedural(kind.into()), x: p.x, z: p.z, yaw_deg: yaw, path: Some(path.clone()), target_speed: 11.0, paint: Some(paint), ..Default::default() })?);
            }
            Ok(format!("{} {kind}s on a 40 m loop round you: ids {:?}", ids.len(), ids))
        }
        _ => Err(format!("unknown command '{cmd}'")),
    }
}
