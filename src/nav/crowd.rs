//! Walking in company: steering for many people on pavements. Each walker follows its path (nav/walk.rs) at its own
//! speed, keeps to the right when others come the other way, queues behind the slower or steps past them, waits at the
//! kerb for the lights and for cars, walks beside its friends, and turns and changes speed like a body with mass does.
//!
//! Neighbours are found through a spatial hash whose buffers are reused, so a step allocates nothing. Looking around
//! happens ten times a second per walker (spread over the frames), moving every frame.

use super::walk::{Path, WalkNet};
use super::world::P2;
use crate::roadnet::{signals::WalkState, CrossingId};
use glam::Vec2;
use std::sync::Arc;

/// Seconds between two looks around.
const LOOK_S: f32 = 0.1;
const CELL: f32 = 3.0;
/// How fast people turn on the spot, radians a second.
pub const TURN: f32 = 1.75;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Gait {
    #[default]
    Stand,
    Walk,
    Run,
}

/// Why someone on their way is standing still.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    None,
    /// at the kerb
    Kerb,
    /// behind others
    Queue,
    /// told to (startled, talking)
    Told,
}

#[derive(Clone, Debug)]
pub struct Walker {
    pub id: u32,
    pub pos: P2,
    pub vel: P2,
    /// model yaw (radians about +Y, 0 faces +z)
    pub yaw: f32,
    pub radius: f32,
    /// None: standing where they are
    pub path: Option<Arc<Path>>,
    /// metres along the path
    pub s: f32,
    /// comfortable speed, m/s
    pub speed: f32,
    /// how far to the right of the path they like to walk
    pub lane: f32,
    /// where to look when standing (model yaw)
    pub face: Option<f32>,
    /// walking with someone: the walker (by id) they keep level with
    pub with: Option<u32>,
    /// stand still although there is a way to go
    pub told: bool,
    pub hold: Hold,
    pub arrived: bool,
    /// far away: no looking around
    pub simple: bool,
    // what the last look round gave
    look: f32,
    cap: f32,
    side: f32,
    lane_now: f32,
    leader_s: Option<f32>,
    behind: f32,
    // getting nowhere: for how long, and how far along they last made headway
    stuck: f32,
    mark: f32,
    ghost: f32,
    kerb_t: f32,
    /// the crossing (start) they decided to go over
    go: f32,
}

impl Walker {
    pub fn new(id: u32, pos: P2, yaw: f32, speed: f32) -> Walker {
        // spread over the frames
        let look = (id.wrapping_mul(0x9e37_79b9) >> 16) as f32 / 65536.0 * LOOK_S;
        Walker {
            id,
            pos,
            vel: [0.0; 2],
            yaw,
            radius: 0.28,
            path: None,
            s: 0.0,
            speed,
            lane: 0.4,
            face: None,
            with: None,
            told: false,
            hold: Hold::None,
            arrived: false,
            simple: false,
            look,
            cap: f32::MAX,
            side: 0.0,
            lane_now: 0.0,
            leader_s: None,
            behind: 0.0,
            stuck: 0.0,
            mark: 0.0,
            ghost: 0.0,
            kerb_t: 0.0,
            go: -1.0,
        }
    }

    /// Set off along a path (from wherever they stand).
    pub fn follow(&mut self, path: Arc<Path>, s: f32) {
        self.s = s;
        self.path = Some(path);
        self.arrived = false;
        self.stuck = 0.0;
        self.mark = s;
        self.ghost = 0.0;
        self.go = -1.0;
        self.hold = Hold::None;
        self.cap = f32::MAX;
    }

    pub fn stop(&mut self) {
        self.path = None;
        self.arrived = false;
        self.hold = Hold::None;
    }

    pub fn speed_now(&self) -> f32 {
        Vec2::from(self.vel).length()
    }

    /// How far they still have to turn on the spot (radians, positive to their left).
    pub fn turning(&self) -> f32 {
        self.face.filter(|_| self.path.is_none()).map_or(0.0, |f| wrap(f - self.yaw))
    }

    pub fn gait(&self) -> Gait {
        let v = self.speed_now();
        if v < 0.12 { Gait::Stand } else if v < 2.2 { Gait::Walk } else { Gait::Run }
    }
}

/// Something that does not give way: a vehicle, the player.
#[derive(Clone, Copy, Debug)]
pub struct Mover {
    pub pos: P2,
    pub vel: P2,
    pub radius: f32,
}

/// Buckets of walkers by where they are; the buffers are kept between steps.
#[derive(Default)]
pub struct Hash {
    head: Vec<i32>,
    next: Vec<i32>,
    mask: usize,
}

impl Hash {
    fn slot(&self, x: i32, z: i32) -> usize {
        ((x as u32).wrapping_mul(0x9e37_79b1) ^ (z as u32).wrapping_mul(0x85eb_ca77)).wrapping_mul(0xc2b2_ae3d) as usize >> 8 & self.mask
    }
    fn fill(&mut self, w: &[Walker]) {
        let n = (w.len() * 2).next_power_of_two().max(16);
        self.mask = n - 1;
        self.head.clear();
        self.head.resize(n, -1);
        self.next.clear();
        self.next.resize(w.len(), -1);
        for (i, q) in w.iter().enumerate() {
            let s = self.slot((q.pos[0] / CELL).floor() as i32, (q.pos[1] / CELL).floor() as i32);
            self.next[i] = self.head[s];
            self.head[s] = i as i32;
        }
    }
    /// Everyone in the 3 by 3 cells round `p` (a hash collision may add a few from elsewhere, or list one twice).
    fn near(&self, p: P2, mut f: impl FnMut(usize)) {
        let (cx, cz) = ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32);
        let mut done = [usize::MAX; 9];
        let mut n = 0;
        for x in cx - 1..=cx + 1 {
            for z in cz - 1..=cz + 1 {
                let s = self.slot(x, z);
                if done[..n].contains(&s) {
                    continue;
                }
                done[n] = s;
                n += 1;
                let mut i = self.head[s];
                while i >= 0 {
                    f(i as usize);
                    i = self.next[i as usize];
                }
            }
        }
    }
}

/// The world a step happens in.
pub struct Street<'a> {
    pub net: &'a WalkNet,
    pub movers: &'a [Mover],
    pub signal: &'a dyn Fn(CrossingId) -> WalkState,
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn right(d: Vec2) -> Vec2 {
    super::walk::right(d)
}

/// Move everyone by `dt` seconds.
pub fn step(w: &mut [Walker], hash: &mut Hash, st: &Street, dt: f32) {
    if dt <= 0.0 || w.is_empty() {
        return;
    }
    let dt = dt.min(0.1);
    hash.fill(w);
    for i in 0..w.len() {
        w[i].look -= dt;
        if w[i].look <= 0.0 {
            w[i].look += LOOK_S * if w[i].simple { 3.0 } else { 1.0 };
            look(w, i, hash, st);
        }
    }
    for q in w.iter_mut() {
        advance(q, st, dt);
    }
}

/// Look round: who is ahead, who is coming, may I cross?
fn look(w: &mut [Walker], i: usize, hash: &Hash, st: &Street) {
    let me = w[i].clone_light();
    let p = Vec2::from(me.pos);
    let v = Vec2::from(me.vel);
    let going = me.path_dir;
    let dir = going.unwrap_or_else(|| if v.length_squared() > 0.01 { v.normalize() } else { Vec2::new(me.yaw.sin(), me.yaw.cos()) });
    let r = right(dir);
    let (mut cap, mut side) = (f32::MAX, 0.0f32);
    let mut queue = false;
    if me.ghost <= 0.0 {
        // the free side when overtaking: -1 left, 1 right
        let mut blocked = [0.0f32; 2];
        let mut slow: Option<(f32, f32, f32)> = None; // (gap, their speed along our way, their side)
        hash.near(me.pos, |j| {
            if j == i {
                return;
            }
            let o = &w[j];
            let d = Vec2::from(o.pos) - p;
            let d2 = d.length_squared();
            if d2 > 25.0 {
                return;
            }
            let ov = Vec2::from(o.vel);
            let (ahead, lat) = (d.dot(dir), d.dot(r));
            let touch = me.radius + o.radius;
            let company = (me.with.is_some() && (me.with == Some(o.id) || me.with == o.with)) || o.with == Some(me.id);
            let dist = d2.sqrt();
            // elbow room, always
            let room = touch + if company { 0.02 } else { 0.12 };
            if dist < room {
                let push = if dist > 1e-3 { -lat / dist } else if me.id < o.id { 1.0 } else { -1.0 };
                side += push * (room - dist) / room * 1.6;
            }
            if going.is_none() || company {
                return;
            }
            if ahead > 0.0 && ahead < 1.6 && lat.abs() < touch + 0.5 && lat.abs() > touch * 0.5 {
                blocked[(lat > 0.0) as usize] += 1.0;
            }
            let along = ov.dot(dir);
            // the closest we will come if nobody does anything
            let dv = ov - v;
            let vv = dv.length_squared();
            let t = if vv > 1e-4 { (-d.dot(dv) / vv).clamp(0.0, 3.5) } else { 0.0 };
            let c = d + dv * t;
            let near = c.length();
            let want = touch + 0.25;
            if ahead > -0.1 && along < -0.2 && near < want && t < 3.5 {
                // coming the other way: both keep right
                let k = (1.0 - t / 3.5) * (1.0 - near / want).max(0.25);
                let push = if c.dot(r) < 0.18 { 1.0 } else { -1.0 };
                side += push * k * 1.5;
            } else if ahead > 0.0 && lat.abs() < touch + 0.08 && along < me.speed - 0.1 {
                let gap = ahead - touch;
                if slow.is_none_or(|s| gap < s.0) {
                    slow = Some((gap, along.max(0.0), lat));
                }
            } else if near < want && t > 0.0 && t < 2.0 && along.abs() <= 0.8 && ov.length() > 0.3 {
                // someone crossing in front: slow a little and pass behind them
                let k = 1.0 - t / 2.0;
                side -= (ov.dot(r)).signum() * k * 0.6;
                cap = cap.min(me.speed * (0.55 + 0.45 * t / 2.0));
            }
        });
        if let Some((gap, along, lat)) = slow {
            cap = cap.min((along + (gap - 0.35) * 1.4).max(0.0));
            queue = along < 0.15 && gap < 0.9;
            // past them, on the side with more room (left when it is all the same)
            let to = if blocked[0] + (lat < -0.05) as i32 as f32 <= blocked[1] + (lat > 0.05) as i32 as f32 { -1.0 } else { 1.0 };
            if gap < 2.5 {
                side += to * (1.0 - gap / 2.5).clamp(0.2, 1.0) * if along < me.speed - 0.25 { 0.9 } else { 0.35 };
            }
        }
        for m in st.movers {
            let d = Vec2::from(m.pos) - p;
            let mv = Vec2::from(m.vel);
            let sp = mv.length();
            let reach = m.radius + 3.0 + sp * 2.5;
            if d.length_squared() > reach * reach {
                continue;
            }
            let dv = mv - v;
            let vv = dv.length_squared();
            let t = if vv > 1e-4 { (-d.dot(dv) / vv).clamp(0.0, 2.5) } else { 0.0 };
            let c = d + dv * t;
            let want = me.radius + m.radius + 0.35 + (sp * 0.06).min(0.6);
            let near = c.length();
            if near < want {
                let away = if near > 0.05 { -c.dot(r) / near } else { 1.0 };
                let away = if away.abs() < 0.2 { 1.0 } else { away.signum() };
                side += away * (1.0 - near / want).max(0.3) * (1.0 - t / 2.5).max(0.2) * (1.5 + sp * 0.2);
                if d.dot(dir) > 0.0 && d.length() < want + 0.6 {
                    cap = cap.min(0.5);
                }
            }
        }
    }
    // the friend they keep level with, and whether anyone lags behind them
    let mut leader_s = None;
    let mut behind = 0.0f32;
    if let Some(path) = &w[i].path {
        hash.near(me.pos, |j| {
            let o = &w[j];
            let same = o.path.as_ref().is_some_and(|q| Arc::ptr_eq(q, path));
            if same && me.with == Some(o.id) {
                leader_s = Some(o.s);
            }
            if same && o.with == Some(me.id) {
                behind = behind.max(me.s - o.s);
            }
        });
    }
    // the kerb
    let mut hold = if queue { Hold::Queue } else { Hold::None };
    let q = &mut w[i];
    if let Some(path) = &q.path {
        if let Some(c) = path.crossings.iter().find(|c| c.s0 > q.s - 0.4 && c.s0 - q.s < 2.2 && q.go != c.s0) {
            let left = c.s0 - q.s;
            let state = c.id.map(st.signal).unwrap_or(WalkState::Uncontrolled);
            let clear = || {
                let (a, b) = (Vec2::from(path.at(c.s0).0), Vec2::from(path.at(c.s1).0));
                let mid = (a + b) * 0.5;
                let half = a.distance(b) * 0.5 + 0.5;
                // time to get over, and what will be there by then
                let need = (c.s1 - c.s0) / q.speed.max(0.5) + 0.5;
                !st.movers.iter().any(|m| {
                    let v = Vec2::from(m.vel);
                    let sp = v.length();
                    if sp < 1.0 {
                        return false;
                    }
                    let d = mid - Vec2::from(m.pos);
                    let f = v / sp;
                    let along = d.dot(f);
                    let off = d.dot(right(f)).abs();
                    along > -1.0 && along < sp * need.min(5.0) + 2.0 && off < half
                })
            };
            let ok = match state {
                WalkState::Walk => true,
                WalkState::FlashingDontWalk | WalkState::DontWalk => false,
                WalkState::Uncontrolled => clear() || q.kerb_t > 14.0,
            };
            if ok {
                if left < 0.8 {
                    q.go = c.s0;
                    q.kerb_t = 0.0;
                }
            } else {
                cap = cap.min(((left - 0.45) * 1.1).max(0.0));
                if left < 1.0 {
                    hold = Hold::Kerb;
                }
            }
        }
    }
    // how far to the side the pavement lets them walk
    let mut lane = 0.0;
    if let Some(path) = &q.path {
        let (c, d) = path.at(q.s + 0.8);
        let (c, d) = (Vec2::from(c), Vec2::from(d));
        let on_road = st.net.carriageway(c.into());
        let len = path.len();
        if q.s > 2.0 && q.s < len - 2.5 {
            for k in [1.0f32, 0.5, 0.0, -0.5] {
                let l = q.lane * k;
                let t: P2 = (c + right(d) * l).into();
                if !st.net.solid(t, 0.3) && (on_road || !st.net.carriageway(t)) {
                    lane = l;
                    break;
                }
            }
        }
    }
    q.lane_now = lane;
    q.cap = cap;
    q.side = side.clamp(-1.0, 1.0);
    q.hold = hold;
    q.leader_s = leader_s;
    q.behind = behind;
}

struct Light {
    id: u32,
    pos: P2,
    vel: P2,
    yaw: f32,
    radius: f32,
    speed: f32,
    s: f32,
    with: Option<u32>,
    ghost: f32,
    path_dir: Option<Vec2>,
}

impl Walker {
    fn clone_light(&self) -> Light {
        Light { id: self.id, pos: self.pos, vel: self.vel, yaw: self.yaw, radius: self.radius, speed: self.speed, s: self.s, with: self.with, ghost: self.ghost, path_dir: self.path.as_ref().map(|p| Vec2::from(p.at(self.s + 0.3).1)) }
    }
}

fn advance(q: &mut Walker, st: &Street, dt: f32) {
    let p = Vec2::from(q.pos);
    let v = Vec2::from(q.vel);
    q.ghost = (q.ghost - dt).max(0.0);
    let run = q.speed > 2.2;
    let mut want = Vec2::ZERO;
    let moving = q.path.is_some() && !q.arrived && !q.told;
    if q.told {
        q.hold = Hold::Told;
    }
    if moving {
        let path = q.path.clone().unwrap();
        q.s = path.project_near(q.pos, q.s, 0.3, 1.5 + q.speed * dt * 2.0);
        let left = path.len() - q.s;
        let mut speed = q.speed;
        // company: catch up, or wait a little
        if let Some(l) = q.leader_s {
            speed *= (1.0 + (l - q.s) * 0.5).clamp(0.6, 1.35);
        } else if q.behind > 0.25 {
            speed *= (1.0 - (q.behind - 0.25) * 0.9).max(0.5);
        }
        speed = speed.min(q.cap);
        // slow down into the end and into tight corners
        let decel = if run { 3.5 } else { 1.4 };
        speed = speed.min((2.0 * decel * (left - 0.1).max(0.0)).sqrt() + 0.12);
        let ahead = (0.7 + speed * 0.7).min(left.max(0.05));
        let (t, d) = path.at(q.s + ahead);
        let fade = (left / 2.5).min(1.0);
        let target = Vec2::from(t) + right(Vec2::from(d)) * q.lane_now * fade;
        let to = target - p;
        let dir = to.normalize_or(Vec2::from(d));
        if v.length_squared() > 0.04 {
            let turn = v.normalize().dot(dir);
            speed *= 0.45 + 0.55 * ((turn + 0.2) / 1.0).clamp(0.0, 1.0);
        }
        want = dir * speed;
        if q.hold != Hold::Kerb {
            want += right(Vec2::from(path.at(q.s).1)) * q.side * if run { 1.4 } else { 0.7 };
        }
        // (someone may be standing on the very spot: close by will do)
        if left < 0.35 || left < 2.5 && q.stuck > 1.2 {
            q.arrived = true;
        }
    } else if q.side.abs() > 0.08 {
        // someone wants past: shuffle aside
        let f = Vec2::new(q.yaw.sin(), q.yaw.cos());
        want = right(f) * q.side * 0.6;
    }
    // bodies have mass
    let amax = if run { 6.0 } else { 2.6 } * if want.length_squared() < v.length_squared() { 1.4 } else { 1.0 };
    let dv = want - v;
    let l = dv.length();
    let nv = if l > amax * dt { v + dv / l * amax * dt } else { want };
    let mut np = p + nv * dt;
    let mut nv = nv;
    if moving {
        let path = q.path.as_ref().unwrap();
        let ends = q.s < 2.2 || path.len() - q.s < 2.8;
        let on: Vec2 = path.at(q.s).0.into();
        let crossing = path.crossings.iter().any(|c| q.s > c.s0 - 1.5 && q.s < c.s1 + 1.5);
        // (a door lies in the wall: near it the line they walk goes through, a step beside it does not)
        let bad = |x: Vec2| !(ends && x.distance_squared(on) < 0.2) && (st.net.solid(x.into(), 0.2) || !ends && !crossing && st.net.carriageway(x.into()) && !st.net.carriageway(on.into()));
        if bad(np) && !bad(on) {
            // back to the line they were walking
            let back = (on - p).normalize_or_zero() * (nv.length().max(0.5) * dt);
            np = if (on - p).length() < back.length() { on } else { p + back };
            nv = (np - p) / dt;
            q.lane_now = 0.0;
        }
        // getting nowhere for a while: push through (after that they squeeze past one another)
        let wants = q.hold != Hold::Kerb && !q.told;
        if q.s > q.mark + 0.15 || q.s < q.mark - 1.0 {
            q.mark = q.s;
            q.stuck = 0.0;
        } else if wants {
            q.stuck += dt;
            if q.stuck > 3.0 {
                q.ghost = 2.5;
                q.stuck = 0.0;
                q.cap = f32::MAX;
                q.side = 0.0;
            }
        }
        if q.hold == Hold::Kerb {
            q.kerb_t += dt;
        }
    } else if st.net.solid(np.into(), 0.25) && !st.net.solid(q.pos, 0.25) || st.net.carriageway(np.into()) && !st.net.carriageway(q.pos) {
        np = p;
        nv = Vec2::ZERO;
    }
    q.vel = nv.into();
    q.pos = np.into();
    // turning: towards the way they go, or what they look at when they stand
    let sp = nv.length();
    let aim = if moving && sp > 0.25 { Some(nv.x.atan2(nv.y)) } else { q.face };
    if let Some(a) = aim {
        let d = wrap(a - q.yaw);
        // (on the spot they step round, a quarter turn in about a second: the turn clips keep time with it)
        let rate = if run { 7.0 } else if moving { 4.5 } else if q.told { 3.5 } else { TURN };
        q.yaw = wrap(q.yaw + (d * (1.0 - (-8.0 * dt).exp())).clamp(-rate * dt, rate * dt));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::walk::tests::town;
    use crate::nav::walk::Solid;

    fn free(_: CrossingId) -> WalkState {
        WalkState::Uncontrolled
    }

    fn run(w: &mut [Walker], net: &WalkNet, secs: f32, mut each: impl FnMut(&[Walker], f32)) {
        let mut h = Hash::default();
        let n = (secs * 30.0) as usize;
        for k in 0..n {
            step(w, &mut h, &Street { net, movers: &[], signal: &free }, 1.0 / 30.0);
            each(w, k as f32 / 30.0);
        }
    }

    #[test]
    fn walkers_speed_up_turn_and_arrive_smoothly() {
        let net = WalkNet::default();
        let mut w = [Walker::new(1, [0.0, 0.0], 3.0, 1.35)];
        w[0].lane = 0.0;
        w[0].follow(Arc::new(Path::new(vec![[0.0, 0.0], [15.0, 0.0], [15.0, 15.0]])), 0.0);
        let (mut last, mut yaw) = (0.0f32, 3.0f32);
        let mut there = f32::MAX;
        run(&mut w, &net, 40.0, |w, t| {
            let v = w[0].speed_now();
            assert!((v - last).abs() < 0.2, "jerk {last} -> {v}");
            assert!(wrap(w[0].yaw - yaw).abs() < 0.2, "snapped round");
            assert!(v < 1.6);
            (last, yaw) = (v, w[0].yaw);
            if w[0].arrived {
                there = there.min(t);
            }
        });
        assert!((20.0..30.0).contains(&there), "{there}");
        assert!(Vec2::from(w[0].pos).distance(Vec2::new(15.0, 15.0)) < 0.5 && w[0].speed_now() < 0.05);
        assert!(wrap(w[0].yaw).abs() < 0.3, "faces +z after walking +z: {}", w[0].yaw);
    }

    #[test]
    fn opposite_streams_keep_right_and_pass() {
        let net = WalkNet::default();
        let a = Arc::new(Path::new(vec![[0.0, 0.0], [40.0, 0.0]]));
        let b = Arc::new(Path::new(vec![[40.0, 0.0], [0.0, 0.0]]));
        let mut w: Vec<Walker> = (0..24)
            .map(|i| {
                let east = i % 2 == 0;
                let x = (i / 2) as f32 * 1.1;
                let mut q = Walker::new(i, if east { [12.0 - x, 0.1] } else { [28.0 + x, -0.1] }, 0.0, 1.1 + (i % 5) as f32 * 0.12);
                q.lane = 0.45;
                q.follow(if east { a.clone() } else { b.clone() }, 0.0);
                q.s = if east { q.path.as_ref().unwrap().project_near(q.pos, 6.0, 6.0, 40.0) } else { q.path.as_ref().unwrap().project_near(q.pos, 6.0, 6.0, 40.0) };
                q
            })
            .collect();
        let (mut closest, mut hits) = (f32::MAX, 0);
        run(&mut w, &net, 60.0, |w, t| {
            for i in 0..w.len() {
                for j in 0..i {
                    if w[i].arrived || w[j].arrived || t < 1.0 {
                        continue;
                    }
                    let d = Vec2::from(w[i].pos).distance(w[j].pos.into());
                    closest = closest.min(d);
                    hits += (d < 0.3) as i32;
                }
            }
        });
        assert!(w.iter().all(|q| q.arrived), "all through: {:?}", w.iter().filter(|q| !q.arrived).map(|q| (q.id, q.pos)).collect::<Vec<_>>());
        assert!(hits < 60, "walked through one another {hits} times, closest {closest}");
    }

    #[test]
    fn friends_stay_level_and_side_by_side() {
        let net = WalkNet::default();
        let p = Arc::new(Path::new(vec![[0.0, 0.0], [60.0, 0.0]]));
        let mut w = [Walker::new(1, [0.0, -0.2], 1.57, 1.5), Walker::new(2, [-1.0, 0.4], 1.57, 1.1)];
        w[0].lane = -0.38;
        w[1].lane = 0.38;
        w[1].with = Some(1);
        for q in w.iter_mut() {
            q.follow(p.clone(), 0.0);
        }
        let (mut apart, mut n) = (0.0, 0);
        run(&mut w, &net, 25.0, |w, t| {
            if t > 8.0 {
                apart += (w[0].pos[0] - w[1].pos[0]).abs();
                n += 1;
                let d = Vec2::from(w[0].pos).distance(w[1].pos.into());
                assert!((0.45..1.6).contains(&d), "{d} at {t}");
            }
        });
        assert!(apart / (n as f32) < 0.5, "{}", apart / n as f32);
    }

    #[test]
    fn people_wait_for_the_lights_and_for_cars() {
        let net = WalkNet::default();
        let mut path = Path::new(vec![[0.0, 0.0], [30.0, 0.0]]);
        path.crossings.push(crate::nav::walk::Cross { s0: 10.0, s1: 18.0, id: Some(CrossingId { owner: 4, idx: 0, mid: false }) });
        let mut w = [Walker::new(1, [0.0, 0.0], 1.57, 1.4)];
        w[0].follow(Arc::new(path.clone()), 0.0);
        let mut h = Hash::default();
        let red = |_: CrossingId| WalkState::DontWalk;
        let green = |_: CrossingId| WalkState::Walk;
        for _ in 0..600 {
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &red }, 1.0 / 30.0);
        }
        assert!((8.6..10.05).contains(&w[0].pos[0]) && w[0].hold == Hold::Kerb, "{:?} {:?}", w[0].pos, w[0].hold);
        for _ in 0..500 {
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &green }, 1.0 / 30.0);
        }
        assert!(w[0].arrived);
        // a car on its way to an unmarked crossing goes first
        path.crossings[0].id = None;
        let mut w = [Walker::new(1, [8.0, 0.0], 1.57, 1.4)];
        w[0].follow(Arc::new(path), 8.0);
        let mut z = -45.0;
        for _ in 0..90 {
            z += 12.0 / 30.0;
            step(&mut w, &mut h, &Street { net: &net, movers: &[Mover { pos: [14.0, z], vel: [0.0, 12.0], radius: 1.2 }], signal: &free }, 1.0 / 30.0);
        }
        assert!(w[0].pos[0] < 10.1, "stepped out in front of a car: {:?}", w[0].pos);
        for _ in 0..600 {
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &free }, 1.0 / 30.0);
        }
        assert!(w[0].arrived);
    }

    #[test]
    fn a_crowd_leaving_one_door_gets_away() {
        let net = WalkNet::build(None, vec![Solid::new([0.0, -10.0], [30.0, 18.0], 0.0)], vec![]);
        let mut w: Vec<Walker> = (0..40u32)
            .map(|i| {
                let mut q = Walker::new(i, [(i % 8) as f32 * 0.5 - 2.0, 0.5 + (i / 8) as f32 * 0.5], 0.0, 1.0 + (i % 7) as f32 * 0.1);
                q.follow(Arc::new(net.route(q.pos, [if i % 2 == 0 { 40.0 } else { -40.0 }, 1.5 + (i % 4) as f32])), 0.0);
                q
            })
            .collect();
        run(&mut w, &net, 90.0, |w, _| {
            for q in w {
                assert!(!net.solid(q.pos, 0.05), "in the wall: {:?}", q.pos);
            }
        });
        assert!(w.iter().all(|q| q.arrived), "{:?}", w.iter().filter(|q| !q.arrived).map(|q| (q.id, q.pos, q.hold)).collect::<Vec<_>>());
    }

    /// 180 walkers in a town (run with --ignored --nocapture).
    #[test]
    #[ignore]
    fn steering_cost() {
        let (net, fronts) = town(4);
        let mut w: Vec<Walker> = (0..180usize)
            .map(|i| {
                let (a, b) = (fronts[(i * 7) % fronts.len()], fronts[(i * 11 + 5) % fronts.len()]);
                let mut q = Walker::new(i as u32, a, 0.0, 1.0 + (i % 7) as f32 * 0.1);
                q.follow(Arc::new(net.route(a, b)), 0.0);
                q
            })
            .collect();
        let mut h = Hash::default();
        let t = std::time::Instant::now();
        for _ in 0..3600 {
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &free }, 1.0 / 60.0);
        }
        println!("180 walkers: {:.4} ms a step", t.elapsed().as_secs_f64() * 1000.0 / 3600.0);
    }
}
