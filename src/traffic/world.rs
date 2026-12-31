//! Traffic in the running engine: one [`TrafficSim`] per body, stepped every frame after the vehicles. Cars near
//! the camera get a body through the fleet API (Light level with their exact lane path; the fleet's policy takes
//! them to Rigid near the player) and their pose is read back into the AI; the rest stay abstract. NPCs, the
//! walking player and other vehicles become obstacles; collisions crash the cars involved; the player's driving
//! is watched for violations. Settings are saved with scenes.

use super::*;
use crate::engine::Engine;
use crate::vehicle::fleet::{self, CarKind, TrafficSpawn};
use crate::vehicle::levels::{Level, VehPath};
use glam::DVec3;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// The path a materialized car was given, mapping its progress back to lanes.
struct PathMap {
    rev: u32,
    /// flat cumulative distance of each point (as VehPath measures it)
    cum: Vec<f64>,
    at: Vec<(Seg, f32)>,
    /// the path stops at a stop line it has not been granted
    open_end: bool,
}

impl PathMap {
    fn lookup(&self, p: f64) -> Option<(Seg, f32)> {
        if self.cum.is_empty() {
            return None;
        }
        let i = match self.cum.binary_search_by(|c| c.partial_cmp(&p).unwrap_or(std::cmp::Ordering::Less)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let i = i.min(self.cum.len() - 1);
        let (seg, s) = self.at[i];
        if i + 1 < self.cum.len() && self.at[i + 1].0 == seg {
            let f = ((p - self.cum[i]) / (self.cum[i + 1] - self.cum[i]).max(1e-6)).clamp(0.0, 1.0) as f32;
            return Some((seg, s + (self.at[i + 1].1 - s) * f));
        }
        Some((seg, s + (p - self.cum[i]).max(0.0) as f32))
    }
    fn end(&self) -> f64 {
        self.cum.last().copied().unwrap_or(0.0)
    }
}

#[derive(Default)]
struct PlayerWatch {
    lane: Option<(LaneId, f32)>,
    speeding_t: f32,
    wrong_t: f32,
    flagged_speed: Option<u32>,
    flagged_wrong: Option<u32>,
}

pub struct Manager {
    pub sim: TrafficSim,
    fleet_of: HashMap<u32, CarId>,
    paths: HashMap<CarId, PathMap>,
    npc_prev: HashMap<u32, (Vec2, f64)>,
    seen_collision: f64,
    player: PlayerWatch,
    pub glue_ms: f32,
    pub frame_ms: f32,
    /// seconds each materialized body (by fleet id) has not followed what its driver wants
    stall: HashMap<u32, f32>,
    /// the camera was put somewhere by a tool (screenshot, set_camera, teleport) and has not walked since
    cam_placed: bool,
    last_player: Option<DVec3>,
    /// the ground under the far cars, one spot per 2 m, filled as they are needed (key: what the ground was built from)
    far_heights: rustc_hash::FxHashMap<(i32, i32, i32), Spot>,
    far_key: usize,
    pub far_ms: f32,
    /// the network the bus stops were looked up for
    stops_for: Option<(usize, usize, usize, u64)>,
}

#[derive(Default)]
struct Store {
    mgrs: BTreeMap<String, Manager>,
    /// settings loaded with a scene, started once the body's road network exists
    pending: BTreeMap<String, TrafficConfig>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(Store::default))
}

pub fn body(e: &Engine) -> String {
    e.cosmos.bodies[e.frame_body].def.name.clone()
}

/// Run `f` on this body's traffic manager.
pub fn with_manager<R>(e: &Engine, f: impl FnOnce(&mut Manager) -> R) -> Option<R> {
    let b = body(e);
    with(|s| s.mgrs.get_mut(&b).map(f))
}

/// Are settings of a loaded scene waiting for a road network?
pub fn waiting(e: &Engine) -> bool {
    let b = body(e);
    with(|s| s.pending.contains_key(&b))
}

/// Every car within `r` of `at` with its outline, for people on foot: the traffic, with or without a body, parked cars
/// and whatever else stands or drives there.
pub fn cars_about(e: &Engine, at: [f32; 2], r: f32) -> Vec<crate::nav::crowd::Mover> {
    use crate::nav::crowd::Mover;
    let at = Vec2::from(at);
    let mut own = HashSet::new();
    let mut out: Vec<Mover> = with_manager(e, |m| {
        own = m.fleet_of.keys().copied().collect();
        let near = m.sim.cars.iter().filter(|c| !c.remove).filter_map(|c| Some((c, c.pos.filter(|p| p.distance_squared(at) < r * r)?)));
        near.map(|(c, p)| {
            let back = c.maneuver.as_ref().is_some_and(|m| m.backwards(m.s));
            Mover { pos: p.into(), vel: (c.heading * if back { -c.v } else { c.v }).into(), radius: 0.0, dir: c.heading.into(), half: [c.len * 0.5, c.width * 0.5] }
        })
        .collect()
    })
    .unwrap_or_default();
    for v in e.vehicles.list.iter().filter(|v| v.body == e.frame_body && !own.contains(&v.id)) {
        let Some(p) = fleet::pose(e, v.id) else { continue };
        let pos = Vec2::new(p.position.x as f32, p.position.z as f32);
        if pos.distance_squared(at) < r * r {
            let dir = Vec2::new(p.forward.x as f32, p.forward.z as f32).normalize_or(Vec2::Y);
            out.push(Mover { pos: pos.into(), vel: (dir * p.speed as f32).into(), radius: 0.0, dir: dir.into(), half: [v.lv.shape.half_len() as f32, v.lv.shape.half_width() as f32] });
        }
    }
    out
}

pub fn running(e: &Engine) -> bool {
    with_manager(e, |_| ()).is_some()
}

/// Start traffic on this body with these settings (replacing any running traffic). Returns the first stats.
pub fn start(e: &mut Engine, cfg: TrafficConfig) -> Result<Stats, String> {
    stop(e);
    let mut sim = TrafficSim::new(cfg);
    sim.t = e.time;
    sim.hour = sim.cfg.hour.unwrap_or(e.settings.time_of_day);
    let me = e.player_local();
    sim.focus = Some(Vec2::new(me.x as f32, me.z as f32));
    let ok = crate::roadnet::tools::with_network(e, |net| {
        sim.ensure_index(net);
        if !sim.cfg.any_year && sim.index.lanes.is_empty() && net.roads_iter().next().is_some() && net.roads_iter().all(|r| r.motoring() == 0.0) {
            return false;
        }
        spawn::fill(&mut sim, net);
        sim.build_occ(net);
        sim.stats.target = spawn::target_count(&sim, net).min(sim.cfg.max_cars as f32);
        true
    });
    if ok == Some(false) {
        return Err(format!("these streets are from before there were cars ({} on): pass any_year: true to have traffic on them all the same", crate::roadnet::CARS_FROM));
    }
    if ok.is_none() {
        return Err("no road network here yet: call road_network_build first".into());
    }
    let n = sim.cars.len();
    sim.stats.cars = n;
    sim.recover = true;
    sim.fill_ms = 1.5;
    let st = sim.stats.clone();
    let b = body(e);
    with(|s| {
        s.pending.remove(&b);
        s.mgrs.insert(b, Manager {
            sim,
            fleet_of: HashMap::new(),
            paths: HashMap::new(),
            npc_prev: HashMap::new(),
            seen_collision: e.time,
            player: PlayerWatch::default(),
            glue_ms: 0.0,
            frame_ms: 0.0,
            stall: HashMap::new(),
            cam_placed: true,
            last_player: None,
            far_heights: Default::default(),
            far_key: 0,
            far_ms: 0.0,
            stops_for: None,
        });
    });
    Ok(st)
}

/// Stop traffic on this body: its vehicles go, its parking reservations are given back.
pub fn stop(e: &mut Engine) -> usize {
    let b = body(e);
    let Some(m) = with(|s| s.mgrs.remove(&b)) else { return 0 };
    super::bus::announce(None, false);
    let n = m.sim.cars.len();
    for fid in m.fleet_of.keys() {
        let _ = crate::vehicle::world::remove(e, *fid);
    }
    crate::roadnet::tools::with_network(e, |net| {
        net.occupancy.retain(|_, v| *v & TRAFFIC_TAG == 0);
    });
    n
}

/// Stop it, and do not start what a scene brought.
pub fn forget(e: &mut Engine) {
    let b = body(e);
    with(|s| s.pending.remove(&b));
    stop(e);
}

fn level_name(l: Level) -> &'static str {
    match l {
        Level::Full => "full",
        Level::Rigid => "rigid",
        Level::Light => "light",
        Level::Abstract => "abstract",
    }
}

/// Every frame, after the vehicles have moved.
pub fn step(e: &mut Engine, dt: f64) {
    let b = body(e);
    // settings from a loaded scene: start once the road network is there
    if let Some(cfg) = with(|s| if s.mgrs.contains_key(&b) { None } else { s.pending.get(&b).cloned() }) {
        if crate::roadnet::tools::with_network(e, |_| ()).is_some() {
            let _ = start(e, cfg);
        }
        return;
    }
    let Some(mut m) = with(|s| s.mgrs.remove(&b)) else { return };
    if dt > 0.0 {
        let t0 = std::time::Instant::now();
        run(e, &mut m, dt.min(0.1) as f32);
        m.frame_ms = t0.elapsed().as_secs_f32() * 1000.0;
        e.perf.cpu("sim traffic", m.frame_ms);
    }
    with(|s| {
        if !s.mgrs.contains_key(&b) {
            s.mgrs.insert(b, m);
        }
    });
}

/// Time a frame has for the bodies of cars that come near (one is always made).
const BODIES_MS: f32 = 1.0;

enum Cmd {
    Spawn { car: CarId, kind: BodyKind, x: f64, z: f64, yaw: f64, v: f32, paint: [f32; 3], path: Option<VehPath> },
    Remove(u32),
    Path(u32, Option<VehPath>),
}

fn run(e: &mut Engine, m: &mut Manager, dt: f32) {
    let tg = std::time::Instant::now();
    let site = e.sites[e.frame_body];
    let me = e.player_local();
    let focus = Vec2::new(me.x as f32, me.z as f32);
    let now = e.time;
    // obstacles: NPCs, the walking player, vehicles that are not traffic
    let mut obs = vec![];
    {
        let c = e.scripts.ctx.borrow();
        let fb = e.frame_body;
        let home = e.cosmos.home;
        let bname = body(e);
        let mut seen = HashSet::new();
        for x in e.nav.agents.keys().filter_map(|id| c.entity(*id)).filter(|x| if x.body.is_empty() { fb == home } else { x.body == bname }) {
            let p = Vec2::new(x.position[0], x.position[2]);
            let vel = match m.npc_prev.get(&x.id) {
                Some((q, t)) if now > *t => (p - *q) / (now - t) as f32,
                _ => Vec2::ZERO,
            };
            m.npc_prev.insert(x.id, (p, now));
            seen.insert(x.id);
            obs.push(Obstacle { id: x.id, kind: ObstacleKind::Pedestrian, pos: p, vel: if vel.length() < 4.0 { vel } else { Vec2::ZERO }, half_len: 0.3, half_width: 0.3, heading: Vec2::ZERO });
        }
        m.npc_prev.retain(|k, _| seen.contains(k));
    }
    if player_on_foot(e, m) {
        obs.push(Obstacle { id: 0, kind: ObstacleKind::Pedestrian, pos: focus, vel: Vec2::ZERO, half_len: 0.3, half_width: 0.35, heading: Vec2::ZERO });
    }
    for v in e.vehicles.list.iter().filter(|v| !m.fleet_of.contains_key(&v.id)) {
        if let Some(p) = fleet::pose(e, v.id) {
            let vel = p.forward * p.speed;
            obs.push(Obstacle { id: v.id, kind: ObstacleKind::Vehicle, pos: Vec2::new(p.position.x as f32, p.position.z as f32), vel: Vec2::new(vel.x as f32, vel.z as f32), half_len: v.lv.shape.half_len() as f32, half_width: v.lv.shape.half_width() as f32, heading: Vec2::new(p.forward.x as f32, p.forward.z as f32).normalize_or_zero() });
        }
    }
    m.sim.obstacles = obs;
    // collisions involving traffic cars
    let hits: Vec<(u32, u32, f64)> = e.vehicles.fleet.recent.iter().filter(|c| c.time > m.seen_collision).map(|c| (c.a, c.b, c.closing_speed)).collect();
    if let Some(t) = e.vehicles.fleet.recent.iter().map(|c| c.time).fold(None, |a: Option<f64>, t| Some(a.map_or(t, |a| a.max(t)))) {
        m.seen_collision = m.seen_collision.max(t);
    }
    for (a, b, sp) in hits {
        for (x, y) in [(a, b), (b, a)] {
            if let Some(&car) = m.fleet_of.get(&x) {
                let who = match m.fleet_of.get(&y) {
                    Some(o) => format!("collided with traffic car {o} at {:.0} km/h", sp * 3.6),
                    None if e.vehicles.driving == Some(y) => format!("collided with the player's car at {:.0} km/h", sp * 3.6),
                    None => format!("collided with vehicle {y} at {:.0} km/h", sp * 3.6),
                };
                m.sim.crash(car, 150.0, Some(who));
            }
        }
        // the player's car in a collision
        if e.vehicles.driving.is_some_and(|d| d == a || d == b) {
            let pos = e.vehicles.driving.and_then(|d| fleet::pose(e, d)).map(|p| [p.position.x as f32, p.position.z as f32]).unwrap_or_default();
            m.sim.violation(Violation { t: now, car: None, kind: ViolationKind::Collision, road: None, junction: None, speed_ms: sp as f32, limit_ms: 0.0, position: pos, detail: format!("the player's car collided at {:.0} km/h", sp * 3.6) });
        }
    }
    // poses of materialized cars
    let mut poses: HashMap<CarId, fleet::Pose> = HashMap::new();
    let mut lost = vec![];
    for (fid, car) in &m.fleet_of {
        match fleet::pose(e, *fid) {
            Some(p) => {
                poses.insert(*car, p);
            }
            None => lost.push(*fid),
        }
    }
    for fid in lost {
        if let Some(car) = m.fleet_of.remove(&fid) {
            if let Some(i) = m.sim.index_of(car) {
                let c = &mut m.sim.cars[i];
                c.fleet = None;
                c.external = false;
                c.level = "abstract";
            }
            m.paths.remove(&car);
        }
    }
    // bodies that cannot follow their lane (stalled with the driver wanting to go, tipped over, off the road or
    // fallen off it) are taken away: the car drives on abstractly from where its driver has it, and gets a fresh
    // body on its lane, instead of standing in the lane to be run into
    {
        let ground = crate::vehicle::world::site_ground(e, e.frame_body);
        let mut bad: Vec<(u32, CarId)> = vec![];
        for (&fid, &car) in &m.fleet_of {
            let (Some(v), Some(i)) = (e.vehicles.get(fid), m.sim.index_of(car)) else { continue };
            let c = &m.sim.cars[i];
            let driving = matches!(c.state, CarState::Driving) && c.maneuver.is_none();
            let (pos, _, speed) = v.lv.pose(&v.sim);
            let wants = driving && c.a > 0.3;
            let st = m.stall.entry(fid).or_insert(0.0);
            if wants && speed.abs() < 0.3 {
                *st += dt;
            } else {
                *st = (*st - dt).max(0.0);
            }
            let physical = v.lv.level.physical();
            let tipped = physical && v.sim.axes().1.y < 0.7;
            let height = pos.y - crate::vehicle::decks::from_height(pos.y, || ground(pos.x, pos.z)) - v.lv.shape.com_height;
            let off_ground = physical && !(-0.6..1.5).contains(&height);
            let off_path = driving
                && v.lv.path.as_ref().is_some_and(|p| {
                    let s = p.project(pos, Some(v.lv.progress), 30.0);
                    let (q, _) = p.at(s);
                    DVec3::new(pos.x - q.x, 0.0, pos.z - q.z).length() > 4.0
                });
            if *st > 6.0 || (tipped && driving) || off_ground || off_path {
                bad.push((fid, car));
            }
        }
        for (fid, car) in bad {
            let _ = crate::vehicle::world::remove(e, fid);
            m.fleet_of.remove(&fid);
            m.stall.remove(&fid);
            m.paths.remove(&car);
            if let Some(i) = m.sim.index_of(car) {
                let c = &mut m.sim.cars[i];
                c.fleet = None;
                c.external = false;
                c.level = "abstract";
            }
            m.sim.stats.bodies_recovered += 1;
        }
        m.stall.retain(|fid, _| m.fleet_of.contains_key(fid));
    }
    m.sim.focus = Some(focus);
    m.sim.hour = m.sim.cfg.hour.unwrap_or(e.settings.time_of_day);
    let mut cmds: Vec<Cmd> = vec![];
    let mut speeds: Vec<(u32, f64)> = vec![];
    let mut lights: Vec<(u32, i8, bool, bool, bool)> = vec![];
    let mut led: Vec<(u32, Option<(DVec3, f64, f64)>)> = vec![];
    let player_car = e.vehicles.driving.filter(|d| !m.fleet_of.contains_key(d)).and_then(|d| fleet::pose(e, d));
    let mut player_viol = vec![];
    let sim_t0 = now - dt as f64;
    let mut drive_ms = 0.0;
    let glue_pre = tg.elapsed().as_secs_f32() * 1000.0;
    // the bus stops, again when the network has changed
    let places = (m.stops_for != Some(m.sim.index.signature)).then(|| crate::architect::agent::features_of("bus_stop"));
    crate::roadnet::tools::with_network(e, |net| {
        let sim = &mut m.sim;
        sim.t = sim_t0;
        if let Some(p) = &places {
            let near = |p: &Vec2| sim.cfg.area.is_none_or(|(c, r)| Vec2::from(c).distance(*p) <= r);
            sim.stops = super::bus::round(net, &p.iter().map(|p| Vec2::from(*p)).filter(near).collect::<Vec<_>>());
            sim.cars.retain(|c| c.bus.is_none() || c.fleet.is_some());
            for c in sim.cars.iter_mut().filter(|c| c.bus.is_some()) {
                c.remove = true;
            }
            sim.reindex_ids();
            m.stops_for = Some(sim.index.signature);
        }
        // read back the materialized cars
        let mut read: Vec<(usize, _)> = poses.iter().filter_map(|(id, p)| Some((sim.index_of(*id)?, p))).collect();
        read.sort_unstable_by_key(|r| r.0);
        for (i, p) in read {
            let id = sim.cars[i].id;
            sim.cars[i].level = level_name(p.level);
            sim.cars[i].pos = Some(Vec2::new(p.position.x as f32, p.position.z as f32));
            if !sim.cars[i].on_road() || sim.cars[i].maneuver.is_some() {
                continue;
            }
            let Some(pm) = m.paths.get(&id) else { continue };
            if let Some((seg, s)) = pm.lookup(p.progress) {
                sync_external(sim, net, i, seg, s, p.speed.max(0.0) as f32);
            }
        }
        let t0 = std::time::Instant::now();
        sim.step(net, dt);
        drive_ms = t0.elapsed().as_secs_f32() * 1000.0;
        // bodies near the camera
        let r = sim.cfg.materialize_radius;
        let mut cand: Vec<(f32, usize)> = sim.cars.iter().enumerate().filter_map(|(i, c)| c.pos.map(|p| (p.distance(focus), i))).filter(|(d, _)| *d < r).collect();
        cand.sort_by(|a, b| a.0.total_cmp(&b.0));
        let keep: HashSet<usize> = cand.iter().take(sim.cfg.max_materialized).map(|x| x.1).collect();
        let mut spawned = 0;
        for i in 0..sim.cars.len() {
            let c = &sim.cars[i];
            let far = c.pos.is_none_or(|p| p.distance(focus) > r * 1.25);
            if let Some(fid) = c.fleet {
                let crashed_near = matches!(c.state, CarState::Crashed { .. }) && !far;
                if (far || !keep.contains(&i)) && !crashed_near {
                    cmds.push(Cmd::Remove(fid));
                    let c = &mut sim.cars[i];
                    c.fleet = None;
                    c.external = false;
                    c.level = "abstract";
                    m.paths.remove(&c.id);
                    m.fleet_of.remove(&fid);
                }
            } else if keep.contains(&i) && spawned < 3 && c.pos.is_some() && !c.remove {
                spawned += 1;
                let p = c.pos.unwrap();
                let yaw = (c.heading.x as f64).atan2(-(c.heading.y as f64)).to_degrees();
                let (path, pm) = build_path(sim, net, i);
                let id = c.id;
                cmds.push(Cmd::Spawn { car: id, kind: c.body, x: p.x as f64, z: p.y as f64, yaw, v: c.v, paint: c.paint, path });
                if let Some(pm) = pm {
                    m.paths.insert(id, pm);
                }
            }
        }
        // paths, speeds and lights of the materialized cars
        for i in 0..sim.cars.len() {
            let c = &sim.cars[i];
            let Some(fid) = c.fleet else { continue };
            let progress = poses.get(&c.id).map(|p| p.progress).unwrap_or(0.0);
            let stale = match m.paths.get(&c.id) {
                Some(pm) => pm.rev != c.path_rev || (!pm.open_end && pm.end() - progress < 80.0) || (pm.open_end && c.committed.is_some()),
                None => true,
            };
            if stale {
                let (path, pm) = build_path(sim, net, i);
                cmds.push(Cmd::Path(fid, path));
                match pm {
                    Some(pm) => {
                        m.paths.insert(c.id, pm);
                    }
                    None => {
                        m.paths.remove(&c.id);
                    }
                }
            }
            let rigid = matches!(c.level, "rigid" | "full");
            let target = match c.state {
                CarState::Parking | CarState::Leaving => c.v,
                CarState::Driving => (c.v + c.a * if rigid { 0.8 } else { dt.max(0.02) }).max(0.0),
                _ => 0.0,
            };
            speeds.push((fid, target as f64));
            // (whoever drives in or out of a space, or stands in one, is where its driver has it: backwards too)
            let by_hand = (c.maneuver.is_some() || matches!(c.state, CarState::Parked { .. })).then(|| sim.drawn_pose(net, c)).flatten();
            let back = c.maneuver.as_ref().is_some_and(|m| m.backwards(m.s));
            led.push((fid, by_hand.map(|(p, h)| (DVec3::new(p.x as f64, 0.0, p.z as f64), (h.x as f64).atan2(-(h.y as f64)), if back { -c.v } else { c.v } as f64))));
            let parked = matches!(c.state, CarState::Parked { .. });
            lights.push((fid, c.indicator, c.brake && !parked, c.hazards, !parked));
        }
        // the player's driving
        if let Some(p) = &player_car {
            player_viol = watch_player(&mut m.player, net, p, now, dt);
        }
    });
    let left = crate::roadnet::tools::with_network(e, |net| net.config.left_hand).unwrap_or(false);
    super::bus::announce(Some(&m.sim), left);
    let t_after = std::time::Instant::now();
    for v in player_viol {
        m.sim.violation(v);
    }
    // apply to the engine
    let mut bodies_ms = 0.0;
    for cmd in cmds {
        match cmd {
            Cmd::Remove(fid) => {
                let _ = crate::vehicle::world::remove(e, fid);
            }
            Cmd::Path(fid, path) => {
                let _ = fleet::set_path(e, fid, path, None);
            }
            // (a body takes a while to make: the others get theirs in the next frames)
            Cmd::Spawn { car, .. } if bodies_ms > BODIES_MS => {
                m.paths.remove(&car);
            }
            Cmd::Spawn { car, kind, x, z, yaw, v, paint, path } => {
                let t0 = std::time::Instant::now();
                let sp = TrafficSpawn { kind: CarKind::Procedural(kind.name().into()), x, z, yaw_deg: yaw, level: Some(Level::Light), pin: false, path, target_speed: v as f64, paint: Some(paint), name: Some(format!("traffic:{car}")) };
                match fleet::spawn(e, &sp) {
                    Ok(fid) => {
                        if let Some(veh) = e.vehicles.get_mut(fid) {
                            veh.lv.light.speed = v as f64;
                            veh.lv.interact_only = true;
                            veh.extra.lights.auto_cancel = false;
                        }
                        m.fleet_of.insert(fid, car);
                        if let Some(i) = m.sim.index_of(car) {
                            let c = &mut m.sim.cars[i];
                            c.fleet = Some(fid);
                            c.external = true;
                            c.level = "light";
                        }
                    }
                    Err(_) => {
                        m.paths.remove(&car);
                    }
                }
                bodies_ms += t0.elapsed().as_secs_f32() * 1000.0;
            }
        }
    }
    e.perf.cpu("traffic: drivers", drive_ms);
    if bodies_ms > 0.0 {
        e.perf.cpu("traffic: new bodies", bodies_ms);
    }
    // cars removed by the sim
    let alive: HashSet<CarId> = m.sim.cars.iter().map(|c| c.id).collect();
    let dead: Vec<u32> = m.fleet_of.iter().filter(|(_, c)| !alive.contains(c)).map(|(f, _)| *f).collect();
    for fid in dead {
        let _ = crate::vehicle::world::remove(e, fid);
        if let Some(c) = m.fleet_of.remove(&fid) {
            m.paths.remove(&c);
        }
    }
    for (fid, sp) in speeds {
        let _ = fleet::set_target_speed(e, fid, sp);
    }
    let lamps_on = headlights_wanted(e);
    for (fid, by_hand) in led {
        if let Some(v) = e.vehicles.get_mut(fid) {
            v.lv.led = by_hand;
        }
    }
    for (fid, ind, brake, haz, driven) in lights {
        if let Some(v) = e.vehicles.get_mut(fid) {
            v.empty = !driven;
            let l = &mut v.extra.lights;
            l.headlights = if lamps_on && driven { crate::vehicle::lights::Headlights::Low } else { crate::vehicle::lights::Headlights::Off };
            if l.indicator != ind {
                l.set_indicator(ind);
            }
            l.hazards = haz;
            l.brake = (l.brake || brake) && driven;
        }
    }
    for (k, d) in std::mem::take(&mut m.sim.events) {
        e.agent.emit(now, k, d);
    }
    let _ = site;
    m.glue_ms = glue_pre + t_after.elapsed().as_secs_f32() * 1000.0;
}

/// Drivers switch their headlights on after sunset, before sunrise, and in rain or fog.
pub fn headlights_wanted(e: &Engine) -> bool {
    let sun = e.scripts.ctx.borrow().phys.sun_elevation;
    sun < 4.0 || e.settings.rain > 0.35 || e.settings.fog_density > 0.003
}

/// The player counts as a pedestrian in the road only on foot: walking (not flying, not in a vehicle), with the
/// feet near the ground, and having walked since the camera was last put somewhere by a tool (a screenshot,
/// set_camera or a teleport leaves a camera standing in the road that is nobody).
fn player_on_foot(e: &Engine, m: &mut Manager) -> bool {
    let me = e.player_local();
    let jumped = m.last_player.is_none_or(|p| (p - me).length() > 12.0);
    m.last_player = Some(me);
    if jumped {
        m.cam_placed = true;
    }
    if e.in_a_vehicle() || e.player.mode != crate::player::Mode::Walk {
        return false;
    }
    let feet = me.y - crate::vehicle::decks::from_height(me.y, || crate::vehicle::world::site_ground(e, e.frame_body)(me.x, me.z));
    let near_ground = feet < 1.0;
    if near_ground && (e.input.forward != 0.0 || e.input.right != 0.0) {
        m.cam_placed = false;
    }
    near_ground && !m.cam_placed
}

/// Put a materialized car where its body is: (segment, distance) along the path it was given.
fn sync_external(sim: &mut TrafficSim, net: &RoadNetwork, i: usize, seg: Seg, s: f32, v: f32) {
    let t = sim.t;
    sim.cars[i].v = v;
    for _ in 0..5 {
        if sim.cars[i].seg == seg {
            break;
        }
        let end = match sim.cars[i].seg {
            Seg::Lane(l) => match sim.cars[i].conn.and_then(|k| net.connector(k)) {
                Some(k) => k.from_s,
                None => net.lane(l).map(|x| x.length).unwrap_or(0.0),
            },
            Seg::Conn(k) => net.connector(k).map(|x| x.length).unwrap_or(0.0),
        };
        let before = sim.cars[i].seg;
        sim.cars[i].s = end + 0.01;
        sim.advance(net, i, t);
        if sim.cars[i].seg == before || !sim.cars[i].on_road() {
            return;
        }
    }
    if sim.cars[i].seg == seg {
        sim.cars[i].s = s;
        sim.advance(net, i, t);
    }
}

/// How far a body's path goes on past the end of the trip, m.
const RUN_OUT: f64 = 3.0;

/// The fleet path for car `i`: its lanes and connectors ahead (to the stop line it has not been granted),
/// offset sideways while it changes lane, pulls over or swerves.
fn build_path(sim: &TrafficSim, net: &RoadNetwork, i: usize) -> (Option<VehPath>, Option<PathMap>) {
    let c = &sim.cars[i];
    if !matches!(c.state, CarState::Driving) {
        return (None, None);
    }
    let path = driver::path_ahead(sim, net, i, 260.0);
    let mut pts: Vec<DVec3> = vec![];
    let mut at: Vec<(Seg, f32)> = vec![];
    let mut open_end = false;
    let mut dir = c.heading;
    let blend = ((c.lat - c.lat_target).abs() / 1.0 * c.v.max(4.0)).max(1.0);
    for (k, ps) in path.iter().enumerate() {
        let (poly, to) = match ps.seg {
            Seg::Lane(l) => {
                let Some(x) = net.lane(l) else { break };
                (&x.points, ps.to_s)
            }
            Seg::Conn(kk) => {
                let Some(x) = net.connector(kk) else { break };
                (&x.points, ps.to_s)
            }
        };
        let mut to = to;
        if k == 0 {
            if let (Seg::Lane(_), Some(con)) = (ps.seg, c.conn) {
                if c.committed != Some(con) {
                    open_end = true;
                    to = to.min(ps.to_s);
                }
            }
        }
        let span = (to - ps.from_s).max(0.0);
        let n = ((span / 4.0).ceil() as usize).max(1);
        for j in 0..=n {
            if j == 0 && !pts.is_empty() {
                continue;
            }
            let s = ps.from_s + span * j as f32 / n as f32;
            let (q, d) = geom::at(poly, s);
            dir = d;
            let lat = if k == 0 { c.lat_target + (c.lat - c.lat_target) * (1.0 - (s - ps.from_s) / blend).max(0.0) } else { 0.0 };
            let r = geom::right(d) * lat;
            pts.push(DVec3::new((q.x + r.x) as f64, 0.0, (q.z + r.y) as f64));
            at.push((ps.seg, s));
        }
        if open_end {
            break;
        }
    }
    if let (false, Some(&q), Some(&(seg, s))) = (open_end, pts.last(), at.last()) {
        // a body stops a metre before its path ends: without a run-out it never reaches the place where the trip
        // ends, and stands there with the street behind it
        pts.push(q + DVec3::new(dir.x as f64, 0.0, dir.y as f64) * RUN_OUT);
        at.push((seg, s + RUN_OUT as f32));
    }
    if pts.len() < 2 {
        return (None, None);
    }
    // flat cumulative distances as VehPath measures them
    let mut cum = vec![0.0];
    for w in pts.windows(2) {
        let d = DVec3::new(w[1].x - w[0].x, 0.0, w[1].z - w[0].z).length();
        cum.push(cum.last().unwrap() + d);
    }
    (Some(VehPath::new(pts, vec![], false)), Some(PathMap { rev: c.path_rev, cum, at, open_end }))
}

/// Speeding, wrong way and red lights for the player's car.
fn watch_player(w: &mut PlayerWatch, net: &RoadNetwork, p: &fleet::Pose, t: f64, dt: f32) -> Vec<Violation> {
    let mut out = vec![];
    let pos = Vec2::new(p.position.x as f32, p.position.z as f32);
    let fwd = Vec2::new(p.forward.x as f32, p.forward.z as f32).normalize_or_zero();
    let speed = p.speed as f32;
    let here = net.nearest_lane(pos, Some(fwd)).filter(|(l, _, d)| net.lane(*l).is_some_and(|x| *d < x.width * 0.5 + 0.6));
    let any = net.nearest_lane(pos, None).filter(|(l, _, d)| net.lane(*l).is_some_and(|x| *d < x.width * 0.5 + 0.3));
    // wrong way: on a lane going the other way, and no lane our way here
    if let Some((l, s, _)) = any {
        let dir = net.lane_point(l, s).map(|x| x.1).unwrap_or(Vec2::X);
        if dir.dot(fwd) < -0.5 && speed > 2.0 && here.is_none() {
            w.wrong_t += dt;
            if w.wrong_t > 2.0 && w.flagged_wrong != Some(l.road) {
                w.flagged_wrong = Some(l.road);
                out.push(Violation { t, car: None, kind: ViolationKind::WrongWay, road: Some(l.road), junction: None, speed_ms: speed, limit_ms: net.lane(l).map(|x| x.speed_limit).unwrap_or(0.0), position: pos.into(), detail: format!("driving the wrong way on road {}", l.road) });
            }
        } else {
            w.wrong_t = 0.0;
        }
    }
    if let Some((l, s, _)) = here {
        let lane = net.lane(l).unwrap();
        if speed > lane.speed_limit * 1.1 + 1.4 {
            w.speeding_t += dt;
            if w.speeding_t > 3.0 && w.flagged_speed != Some(l.road) {
                w.flagged_speed = Some(l.road);
                out.push(Violation { t, car: None, kind: ViolationKind::Speeding, road: Some(l.road), junction: None, speed_ms: speed, limit_ms: lane.speed_limit, position: pos.into(), detail: format!("{:.0} km/h in a {:.0} km/h zone", speed * 3.6, lane.speed_limit * 3.6) });
            }
        } else {
            w.speeding_t = 0.0;
        }
        // left a lane over its stop line: was every way on red?
        if let Some((pl, ps)) = w.lane {
            if pl != l {
                if let Some(prev) = net.lane(pl) {
                    if ps > prev.length - 8.0 && !prev.successors.is_empty() && prev.successors.iter().all(|k| net.signal_state(*k, t) == SignalState::Red) {
                        out.push(Violation { t, car: None, kind: ViolationKind::RedLight, road: Some(pl.road), junction: Some(prev.to_junction.0), speed_ms: speed, limit_ms: prev.speed_limit, position: pos.into(), detail: format!("the player ran a red light at junction {}", prev.to_junction.0) });
                    }
                }
            }
        }
        w.lane = Some((l, s));
    } else if let Some((pl, ps)) = w.lane {
        // in the junction box now
        if let Some(prev) = net.lane(pl) {
            if ps > prev.length - 8.0 && !prev.successors.is_empty() && prev.successors.iter().all(|k| net.signal_state(*k, t) == SignalState::Red) {
                out.push(Violation { t, car: None, kind: ViolationKind::RedLight, road: Some(pl.road), junction: Some(prev.to_junction.0), speed_ms: speed, limit_ms: prev.speed_limit, position: pos.into(), detail: format!("the player ran a red light at junction {}", prev.to_junction.0) });
            }
        }
        w.lane = None;
    }
    out
}

// ------------------------------------------------------------------ scenes

/// Saved with scenes: the settings of each body's traffic (not the cars).
pub fn save(_e: &Engine) -> Value {
    with(|s| {
        let mut m: BTreeMap<String, Value> = BTreeMap::new();
        for (b, mgr) in &s.mgrs {
            m.insert(b.clone(), serde_json::to_value(&mgr.sim.cfg).unwrap_or(Value::Null));
        }
        for (b, cfg) in &s.pending {
            m.entry(b.clone()).or_insert_with(|| serde_json::to_value(cfg).unwrap_or(Value::Null));
        }
        serde_json::to_value(m).unwrap_or(Value::Null)
    })
}

pub fn load(e: &mut Engine, v: &Value) -> Result<(), String> {
    let m: BTreeMap<String, TrafficConfig> = serde_json::from_value(v.clone()).map_err(|er| format!("traffic: {er}"))?;
    // traffic cars from before are not kept: the manager makes new ones
    let names: Vec<u32> = e.vehicles.list.iter().filter(|v| v.name.starts_with("traffic:")).map(|v| v.id).collect();
    for id in names {
        let _ = crate::vehicle::world::remove(e, id);
    }
    let _ = stop(e);
    with(|s| {
        s.mgrs.clear();
        s.pending = m;
    });
    Ok(())
}

// ------------------------------------------------------------------ far cars

/// The kinds of car on the roads here (procedural/models.rs `index`).
pub fn kinds(e: &Engine) -> Vec<usize> {
    let mut k: Vec<usize> = with_manager(e, |m| m.sim.cars.iter().map(|c| crate::vehicle::procedural::models::index(c.body.name())).collect()).unwrap_or_default();
    k.sort_unstable();
    k.dedup();
    k
}

/// Draw the cars that have no body (abstract and parked ones) out to `far_draw_radius`: the meshes the cars of a kind
/// share (procedural/models.rs, by distance), one instance per car, placed from the
/// traffic simulation's own positions on the ground (decks included), with their paint, headlights and brake
/// lights. No physics. The renderer draws all instances of a mesh in one instanced draw.
pub fn draw_far(e: &mut Engine, b2r: glam::DMat3, center: DVec3, ents: &mut Vec<crate::renderer::EntityDraw>) {
    let b = body(e);
    let Some(mut m) = with(|s| s.mgrs.remove(&b)) else { return };
    let t0 = std::time::Instant::now();
    draw_far_with(e, &mut m, b2r, center, ents);
    m.far_ms = t0.elapsed().as_secs_f32() * 1000.0;
    e.perf.cpu("traffic far cars", m.far_ms);
    with(|s| {
        if !s.mgrs.contains_key(&b) {
            s.mgrs.insert(b, m);
        }
    });
}

const FAR_CELL: f32 = 2.0;
/// Half the distance between the axles of most cars.
const HALF_BASE: f32 = 1.35;

/// The road as a far car found it at `p`: its height, and how it climbs along the way the car stood. Measured under
/// the axles of the car itself, never at a point of a grid: beside a kerb that may lie on the pavement, and the car
/// then hangs a hand above the road.
#[derive(Clone, Copy, Debug)]
struct Spot {
    p: Vec2,
    y: f32,
    climb: Vec2,
}

impl Spot {
    fn measure(p: Vec2, heading: Vec2, ground: impl Fn(Vec2) -> f32) -> Spot {
        let h = heading.normalize_or(Vec2::new(0.0, -1.0));
        let (front, rear) = (ground(p + h * HALF_BASE), ground(p - h * HALF_BASE));
        let climb = (front - rear) / (2.0 * HALF_BASE);
        // (steeper than any street: one axle over the edge of a wall or a slab)
        if climb.abs() > 0.35 {
            return Spot { p, y: ground(p), climb: Vec2::ZERO };
        }
        Spot { p, y: (front + rear) * 0.5, climb: h * climb }
    }
    /// The height at `p` close by, and the slope along `heading`.
    fn at(&self, p: Vec2, heading: Vec2) -> (f32, f32) {
        (self.y + self.climb.dot(p - self.p), self.climb.dot(heading.normalize_or_zero()))
    }
}
/// Ground heights are looked up this many at a time, until they have taken `HEIGHTS_MS` in a frame: where the ground has
/// many edits one can take half a millisecond, and a street's worth of cars comes at once.
const FRESH_HEIGHTS: usize = 32;
const HEIGHTS_MS: f32 = 1.0;

/// A car without a body of its own, ready to be drawn.
struct FarCar {
    kind: usize,
    lod: usize,
    distance: f32,
    paint: crate::vehicle::procedural::models::Paint,
    model: glam::Mat4,
    id: u32,
    parked: bool,
}

fn draw_far_with(e: &mut Engine, m: &mut Manager, b2r: glam::DMat3, center: DVec3, ents: &mut Vec<crate::renderer::EntityDraw>) {
    use crate::vehicle::lights as vl;
    use crate::vehicle::procedural::{drivers, models};
    use glam::{DMat3, Mat4};
    m.sim.stats.far_drawn = 0;
    let radius = m.sim.cfg.far_draw_radius;
    if radius <= 0.0 {
        return;
    }
    let fb = e.frame_body;
    let site = e.sites[fb];
    let cam = e.player_local();
    let key = std::sync::Arc::as_ptr(&e.body_stamps[fb]) as usize ^ (std::sync::Arc::as_ptr(&e.vehicles.decks) as usize).rotate_left(17) ^ fb;
    if key != m.far_key {
        m.far_heights.clear();
        m.far_key = key;
    }
    let t = crate::perf::Stopwatch::new();
    let ground = crate::vehicle::world::site_ground(e, fb);
    let night = headlights_wanted(e);
    let blink = (e.time % vl::BLINK_PERIOD) < vl::BLINK_PERIOD * 0.5;
    let r2 = radius * radius;
    let c2 = Vec2::new(cam.x as f32, cam.z as f32);
    // (cars on a bridge and under it are at the same spot, one storey of 5 m or more apart)
    // (and a parked car's spot is its own: it may stand by the kerb of a cambered road)
    let cell_of = |c: &Car, p: Vec2| ((p.x / FAR_CELL).round() as i32, (p.y / FAR_CELL).round() as i32, (c.y / 4.0).round() as i32 * 2 + matches!(c.state, CarState::Parked { .. }) as i32);
    let place = |c: &Car, p: Vec2, heading: Vec2, (y, climb): (f32, f32)| -> FarCar {
        let pos = DVec3::new(p.x as f64, y as f64, p.y as f64);
        let wp = site.to_body(pos);
        let rel = b2r * wp + center;
        let h = heading.normalize_or(Vec2::new(0.0, -1.0));
        let right = DVec3::new(-h.y as f64, 0.0, h.x as f64);
        // (nose up on a street that climbs)
        let fwd = DVec3::new(h.x as f64, climb as f64, h.y as f64).normalize();
        let frame = DMat3::from_cols(right, right.cross(fwd), -fwd);
        let (ex, eu, ez) = site.axes_at(wp);
        let rot = (b2r * DMat3::from_cols(ex, eu, ez) * frame).as_mat3();
        let model = Mat4::from_translation(rel.as_vec3()) * Mat4::from_mat3(rot);
        let parked = matches!(c.state, CarState::Parked { .. });
        let mut mask = 0u32;
        if night && !parked {
            mask |= (1 << vl::F_RUNNING) | (1 << vl::F_TAIL) | (1 << vl::F_LOWBEAM) | (1 << vl::F_GENERIC);
        }
        if c.brake && !parked && c.on_road() {
            mask |= 1 << vl::F_BRAKE;
        }
        if blink && (c.hazards || c.indicator != 0) {
            if c.indicator < 0 || c.hazards {
                mask |= 1 << vl::F_SIGNAL_L;
            }
            if c.indicator > 0 || c.hazards {
                mask |= 1 << vl::F_SIGNAL_R;
            }
        }
        let distance = rel.length() as f32;
        FarCar { kind: models::index(c.body.name()), lod: models::level(distance), distance, paint: models::Paint { snow_off: if parked { 0.0 } else { 1.0 }, ..models::Paint::of(c.paint, mask as f32, c.id as u64) }, model, id: c.id, parked }
    };
    // Each part of the cars gives its draws, and the cars whose ground is not known yet: thousands of parked cars stand
    // round a big city's streets, and one core took over a millisecond for them.
    let (sim, heights): (&TrafficSim, _) = (&m.sim, &m.far_heights);
    let some = |net: Option<&RoadNetwork>, cars: &[Car], first: usize| {
        let (mut done, mut ask) = (vec![], vec![]);
        for (k, c) in cars.iter().enumerate().filter(|(_, c)| c.fleet.is_none() && !c.remove) {
            let Some(p) = c.pos.filter(|p| p.distance_squared(c2) < (radius + 60.0).powi(2)) else { continue };
            let (p, heading) = net.and_then(|net| sim.drawn_pose(net, c)).map_or((p, c.heading), |(p, h)| (Vec2::new(p.x, p.z), h));
            if p.distance_squared(c2) > r2 {
                continue;
            }
            match heights.get(&cell_of(c, p)) {
                Some(s) => done.push(place(c, p, heading, s.at(p, heading))),
                None => ask.push((first + k, p, heading)),
            }
        }
        (done, ask)
    };
    const PART: usize = 128;
    let all = |net: Option<&RoadNetwork>| -> Vec<_> {
        use rayon::prelude::*;
        crate::engine::frame_pool().install(|| sim.cars.par_chunks(PART).enumerate().map(|(i, cars)| some(net, cars, i * PART)).collect())
    };
    let parts = crate::roadnet::tools::with_network(e, |net| all(Some(net))).unwrap_or_else(|| all(None));
    let (mut cars, mut asks) = (vec![], vec![]);
    for (done, ask) in parts {
        cars.extend(done);
        asks.extend(ask);
    }
    e.perf.cpu("far cars: places", t.ms());
    // (the nearest first: a street's worth takes some frames)
    asks.sort_unstable_by(|a, b| a.1.distance_squared(c2).total_cmp(&b.1.distance_squared(c2)));
    let t0 = std::time::Instant::now();
    for part in asks.chunks(FRESH_HEIGHTS) {
        // (on the lane as the network has it until its turn comes)
        let late = t0.elapsed().as_secs_f32() * 1000.0 > HEIGHTS_MS;
        let spots: Vec<Option<Spot>> = if late {
            vec![None; part.len()]
        } else {
            use rayon::prelude::*;
            let height = |&(ci, p, heading): &(usize, Vec2, Vec2)| {
                let y = m.sim.cars[ci].y as f64 + 1.0;
                crate::vehicle::decks::from_height(y, || Spot::measure(p, heading, |q| ground(q.x as f64, q.y as f64) as f32))
            };
            crate::engine::frame_pool().install(|| part.par_iter().map(|a| Some(height(a))).collect())
        };
        for (&(ci, p, heading), spot) in part.iter().zip(spots) {
            let c = &m.sim.cars[ci];
            if let Some(s) = spot {
                m.far_heights.insert(cell_of(c, p), s);
            }
            cars.push(place(c, p, heading, spot.map_or((c.y, 0.0), |s| s.at(p, heading))));
        }
    }
    e.perf.cpu("far cars: heights", t0.elapsed().as_secs_f32() * 1000.0);
    let t = crate::perf::Stopwatch::new();
    let n = cars.len();
    let mut shared = models::Shared::now(&e.renderer);
    let under = models::Shade::now(&mut e.renderer);
    let people = drivers::People::now(&mut e.renderer);
    e.perf.cpu("far cars: drivers", t.ms());
    let t = crate::perf::Stopwatch::new();
    for c in cars {
        if models::seen_into(c.kind, c.lod) && !c.parked {
            ents.extend(people.draw(c.kind, c.id as u64, c.model));
        }
        ents.extend(under.draw(c.kind, c.model, c.distance));
        if let Some(mesh) = shared.get(&mut e.renderer, c.kind, models::Part::Whole, c.lod) {
            let d = c.paint.draw(mesh, c.model);
            // (parked cars stand still: only the others are followed from frame to frame)
            if !c.parked {
                e.movers.track(crate::movers::Key::Traffic(c.id), &d, b2r, center);
            }
            ents.push(d);
        }
    }
    m.sim.stats.far_drawn = n;
    e.perf.cpu("far cars: list", t.ms());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_far_car_stands_on_the_road_under_its_own_wheels() {
        // a street that climbs 8 % along x, its pavement a hand higher from z = 3.5 on
        let ground = |q: Vec2| q.x * 0.08 + if q.y > 3.5 { 0.15 } else { 0.0 };
        for x in 0..20 {
            // parked at the kerb: the nearest point of a 2 m grid is on the pavement
            let (p, h) = (Vec2::new(x as f32 * 0.37, 2.5), Vec2::new(1.0, 0.0));
            let s = Spot::measure(p, h, ground);
            let (y, climb) = s.at(p, h);
            assert!((y - p.x * 0.08).abs() < 1e-3 && (climb - 0.08).abs() < 1e-3, "{y} {climb}");
            // another car that comes by a metre on, the other way
            let (y, climb) = s.at(p + h, -h);
            assert!((y - (p.x + 1.0) * 0.08).abs() < 1e-3 && (climb + 0.08).abs() < 1e-3, "{y} {climb}");
        }
    }
}
