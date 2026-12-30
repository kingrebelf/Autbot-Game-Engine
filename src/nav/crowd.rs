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
    /// away from whoever stands in the same spot, m/s
    apart: P2,
    /// behind people who wait for the lights they need themselves
    waits: bool,
    lane_now: f32,
    leader_s: Option<f32>,
    behind: f32,
    /// how far behind the one they walk with (metres, 0 beside them), and how fast that one goes
    back: f32,
    leader_v: f32,
    /// where they stand until the lights change, and which way they look there
    spot: Option<(P2, f32)>,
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
            apart: [0.0; 2],
            waits: false,
            lane_now: 0.0,
            leader_s: None,
            behind: 0.0,
            back: 0.0,
            leader_v: 0.0,
            spot: None,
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

    /// How far past the start of a crossing they may be and still have it before them: the way over starts in the middle
    /// of the pavement, and people wait at the kerb.
    fn behind_line(&self) -> f32 {
        if self.spot.is_some() { 3.0 } else { 0.4 }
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
    /// round it, or round its outline when it has one
    pub radius: f32,
    /// a car: where its nose points, and half its length and width (zero: it is round)
    pub dir: P2,
    pub half: P2,
}

impl Mover {
    pub fn round(pos: P2, vel: P2, radius: f32) -> Mover {
        Mover { pos, vel, radius, dir: [0.0, 1.0], half: [0.0; 2] }
    }

    /// From `p` to the nearest point of it (nothing: `p` is inside), when it has moved on for `t` seconds.
    fn from(&self, p: Vec2, t: f32) -> Vec2 {
        let (f, h) = (Vec2::from(self.dir), Vec2::from(self.half));
        let c = Vec2::from(self.pos) + Vec2::from(self.vel) * t;
        let q = p - c;
        c + f * q.dot(f).clamp(-h.x, h.x) + f.perp() * q.dot(f.perp()).clamp(-h.y, h.y) - p
    }

    /// Does the line from `a` to `b` pass closer than `room` to its sides?
    fn between(&self, a: Vec2, b: Vec2, room: f32) -> bool {
        let (f, h) = (Vec2::from(self.dir), Vec2::from(self.half) + room);
        let local = |p: Vec2| {
            let q = p - Vec2::from(self.pos);
            Vec2::new(q.dot(f), q.dot(f.perp()))
        };
        let (a, d) = (local(a), local(b) - local(a));
        let (mut t0, mut t1) = (0.0f32, 1.0f32);
        for (a, d, h) in [(a.x, d.x, h.x), (a.y, d.y, h.y)] {
            if d.abs() < 1e-6 {
                if a.abs() >= h {
                    return false;
                }
                continue;
            }
            let (u, v) = ((-h - a) / d, (h - a) / d);
            t0 = t0.max(u.min(v));
            t1 = t1.min(u.max(v));
        }
        t0 < t1
    }

    /// The shortest way out for somebody inside it, or closer than `room`.
    fn out(&self, p: Vec2, room: f32) -> Option<Vec2> {
        let d = self.from(p, 0.0);
        let l = d.length();
        if l >= room {
            return None;
        }
        if l > 1e-3 {
            return Some(d / l * (l - room));
        }
        let (f, h) = (Vec2::from(self.dir), Vec2::from(self.half) + room);
        let q = p - Vec2::from(self.pos);
        let (x, y) = (q.dot(f), q.dot(f.perp()));
        Some(if h.x - x.abs() < h.y - y.abs() { f * (h.x - x.abs()) * if x < 0.0 { -1.0 } else { 1.0 } } else { f.perp() * (h.y - y.abs()) * if y < 0.0 { -1.0 } else { 1.0 } })
    }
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

/// Between the lines of two friends side by side, and from one to the next who goes behind, metres.
const ABREAST: f32 = 0.82;
const IN_FILE: f32 = 1.05;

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
    let spot = waiting_spot(w, i, hash, st);
    w[i].spot = spot;
    let mut queue = false;
    let (mut apart, mut waits) = (Vec2::ZERO, false);
    if me.ghost <= 0.0 {
        // the free side when overtaking: -1 left, 1 right
        let mut blocked = [0.0f32; 2];
        let mut slow: Option<(f32, f32, f32, bool)> = None; // (gap, their speed along our way, their side, waiting for the lights)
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
            // bodies need room whichever way they face
            if dist < touch - 0.06 {
                let away = if dist > 0.02 { -d / dist } else { Vec2::from_angle(me.id as f32 * 2.4) };
                apart += away * ((touch - dist) / touch * 1.5);
            }
            if going.is_none() {
                return;
            }
            // (on the way to a place of one's own among those who wait: past them, not behind them)
            if spot.is_some() && o.spot.is_some() {
                return;
            }
            if company {
                // (whoever goes behind a friend stays off their heels, also where the way is short round a corner; not once
                // that friend has arrived: they gather there. Nor behind one whose place is further back: past them)
                if me.with.is_some() && !o.arrived && (o.with.is_none() || o.id < me.id) && ahead > 0.25 && lat.abs() < 0.45 && dist < 1.2 {
                    cap = cap.min((ov.dot(dir).max(0.0) + (dist - 0.85) * 1.5).max(0.0));
                }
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
                    slow = Some((gap, along.max(0.0), lat, o.waits || o.hold == Hold::Kerb));
                }
            } else if near < want && t > 0.0 && t < 2.0 && along.abs() <= 0.8 && ov.length() > 0.3 {
                // someone crossing in front: slow a little and pass behind them
                let k = 1.0 - t / 2.0;
                side -= (ov.dot(r)).signum() * k * 0.6;
                cap = cap.min(me.speed * (0.55 + 0.45 * t / 2.0));
            }
        });
        if let Some((gap, along, lat, lights)) = slow {
            cap = cap.min((along + (gap - 0.35) * 1.4).max(0.0));
            queue = along < 0.15 && gap < 0.9;
            waits = lights && queue;
            // past them, on the side with more room (left when it is all the same)
            let to = if blocked[0] + (lat < -0.05) as i32 as f32 <= blocked[1] + (lat > 0.05) as i32 as f32 { -1.0 } else { 1.0 };
            if gap < 2.5 {
                side += to * (1.0 - gap / 2.5).clamp(0.2, 1.0) * if along < me.speed - 0.25 { 0.9 } else { 0.35 };
            }
        }
        for m in st.movers {
            let mv = Vec2::from(m.vel);
            let sp = mv.length();
            let reach = m.radius + m.half[0] + 3.0 + sp * 2.5;
            if (Vec2::from(m.pos) - p).length_squared() > reach * reach {
                continue;
            }
            // (a standing car is walked round: `round_cars`)
            if m.half[0] > 0.0 && sp < 1.0 {
                continue;
            }
            // the closest it comes in the next seconds if both go on
            let want = me.radius + m.radius + 0.35 + (sp * 0.06).min(0.6);
            let (t, c) = (0..=8).map(|k| k as f32 * 0.3).map(|t| (t, m.from(p + v * t, t))).min_by(|a, b| a.1.length_squared().total_cmp(&b.1.length_squared())).unwrap();
            let near = c.length();
            if near >= want {
                continue;
            }
            let d = m.from(p, 0.0);
            let mid = Vec2::from(m.pos) - p;
            // round the end that is nearer (a car across the way), or away from it
            let away = -mid.dot(r).signum();
            side += away * (1.0 - near / want).max(0.3) * (1.0 - t / 2.5).max(0.2) * (1.5 + sp * 0.2);
            if d.dot(dir) > 0.0 && d.length() < want + 0.6 {
                cap = cap.min(0.5);
            }
            // a car on its way across is let past: nobody steps in front of it
            let beside = mid.dot(Vec2::from(m.dir).perp()).abs() - m.half[1];
            if sp > 0.5 && d.dot(dir) > 0.05 && t > 0.0 && beside > 0.1 {
                cap = cap.min(((d.length() - want) * 0.8).max(0.0));
            }
        }
    }
    // the friend they keep level with, and whether anyone lags behind them
    let mut leader_s = None;
    let mut leader = None;
    let mut rank = 0usize;
    let mut behind = 0.0f32;
    if let Some(path) = &w[i].path {
        hash.near(me.pos, |j| {
            let o = &w[j];
            let same = o.path.as_ref().is_some_and(|q| Arc::ptr_eq(q, path));
            if same && me.with == Some(o.id) && !o.arrived {
                leader_s = Some(o.s);
                leader = Some((o.lane_now, o.speed_now()));
            }
            // (places in a group go by number: no two get the same)
            if same && me.with.is_some() && o.with == me.with && o.id < me.id {
                rank += 1;
            }
            if same && o.with == Some(me.id) {
                behind = behind.max(me.s - o.s - o.back);
            }
        });
    }
    // the kerb
    let mut hold = if queue { Hold::Queue } else { Hold::None };
    let q = &mut w[i];
    if let Some(path) = &q.path {
        if let Some(c) = path.crossings.iter().find(|c| c.s0 > q.s - q.behind_line() && c.s0 - q.s < 2.2 && q.go != c.s0) {
            let left = c.s0 - q.s;
            let state = c.id.map(st.signal).unwrap_or(WalkState::Uncontrolled);
            let clear = |most: f32| {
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
                    along > -1.0 && along < sp * need.min(most) + 2.0 && off < half
                })
            };
            let ok = match state {
                // (the green man is no shield: not in front of a car that is there in a moment)
                WalkState::Walk => clear(1.5) || q.kerb_t > 14.0,
                WalkState::FlashingDontWalk | WalkState::DontWalk => false,
                WalkState::Uncontrolled => clear(5.0) || q.kerb_t > 14.0,
            };
            if ok {
                if left < 0.8 {
                    q.go = c.s0;
                    q.kerb_t = 0.0;
                }
            } else if let Some((at, _)) = q.spot {
                hold = if Vec2::from(at).distance_squared(p) < 0.16 { Hold::Kerb } else { Hold::None };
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
    let mut back = 0.0;
    if let Some(path) = &q.path {
        let (c, d) = path.at(q.s + 0.8);
        let (c, d) = (Vec2::from(c), Vec2::from(d));
        let on_road = st.net.carriageway(c.into());
        let len = path.len();
        if q.s > 2.0 && q.s < len - 2.5 {
            // (a crossing is 3 m wide; on the pavement they keep a foot's width from the kerb and clear of lamp posts)
            let most = if on_road { 1.2 } else { f32::MAX };
            let free = |l: f32| {
                let t = c + right(d) * l;
                let kerb = t + right(d) * 0.25f32.copysign(l);
                !st.net.solid(t.into(), 0.3) && !st.net.on_steps(t.into()) && (on_road || !st.net.carriageway(kerb.into()) && !st.net.at_post(t.into()))
            };
            if let Some((first, v)) = leader {
                // Friends go two by two, elbow room between them: the second beside the first, the next two behind. Where
                // there is no room beside someone they go in file.
                let beside = first + ABREAST;
                (lane, back) = match rank {
                    _ if beside.abs() > most.min(1.4) || !free(beside) => (first, IN_FILE * (rank + 1) as f32),
                    0 => (beside, 0.0),
                    _ => (if rank % 2 == 1 { first } else { beside }, IN_FILE * rank.div_ceil(2) as f32),
                };
                q.leader_v = v;
            } else {
                // in an old street anywhere between the houses
                let line = st.net.street_line(c.into(), d.into(), own_place(q.lane)).unwrap_or(q.lane);
                // (on the inside of a bend no further out than half its radius: beyond that there is no way on)
                let (d0, d1) = (Vec2::from(path.at(q.s - 2.5).1), Vec2::from(path.at(q.s + 3.5).1));
                let turn = d0.perp_dot(d1).atan2(d0.dot(d1));
                let line = if line * turn > 0.0 { line.clamp(-3.0 / turn.abs(), 3.0 / turn.abs()) } else { line };
                // (a share of their own line, so that a narrow pavement does not put them all in one file along its edge)
                lane = [1.0f32, 0.75, 0.5, 0.25, 0.0, -0.5].iter().map(|k| (line * k).clamp(-most, most)).find(|l| free(*l)).unwrap_or(0.0);
            }
        }
    }
    q.lane_now = lane;
    q.back = back;
    q.cap = cap;
    q.side = side.clamp(-1.0, 1.0);
    q.apart = apart.clamp_length_max(0.8).into();
    // (whoever turns off before the crossing does not wait for it)
    q.waits = waits && q.path.as_ref().is_some_and(|p| p.crossings.iter().any(|c| c.s0 > q.s - q.behind_line() && c.s0 - q.s < 8.0 && q.go != c.s0));
    q.hold = hold;
    q.leader_s = leader_s;
    q.behind = behind;
}

/// A number from 0 to 1 out of someone's line on the pavement, spread evenly: their place across an old street.
pub fn own_place(lane: f32) -> f32 {
    (lane * 37.7).rem_euclid(1.0)
}

/// Between two people who wait side by side, and between two rows of them, metres.
const ELBOW: f32 = 0.78;
const ROW: f32 = 0.9;

/// Where to stand at red lights: a place of one's own in a loose row along the kerb, the next row when that is full.
/// People who stop where their way meets the road stand in a knot before an empty pavement.
fn waiting_spot(w: &[Walker], i: usize, hash: &Hash, st: &Street) -> Option<(P2, f32)> {
    let q = &w[i];
    if q.arrived || q.told {
        return None;
    }
    let path = q.path.as_ref()?;
    let c = path.crossings.iter().find(|c| c.s0 > q.s - q.behind_line() && c.s0 - q.s < 5.0 && q.go != c.s0)?;
    if !matches!((st.signal)(c.id?), WalkState::DontWalk | WalkState::FlashingDontWalk) {
        return None;
    }
    if q.spot.is_some() {
        return q.spot;
    }
    let (from, over) = (Vec2::from(path.at(c.s0).0), Vec2::from(path.at(c.s1).0));
    let dir = (over - from).normalize_or_zero();
    if dir == Vec2::ZERO {
        return None;
    }
    let p = Vec2::from(q.pos);
    let road = |x: Vec2| st.net.carriageway(x.into());
    let mut best: Option<(f32, Vec2)> = None;
    for k in -3..=3 {
        // (nobody measures it out)
        let odd = Vec2::from_angle(q.id as f32 * 2.4) * 0.09;
        let l = from + right(dir) * k as f32 * ELBOW;
        // the way starts in the middle of the pavement: on to the kerb from there
        let kerb = (0..=10).map(|n| n as f32 * 0.25).find(|f| road(l + dir * *f)).unwrap_or(0.0);
        for row in 0..3 {
            let at = l + dir * (kerb - 0.5 - row as f32 * ROW) + odd;
            let cost = p.distance(at) + row as f32 * 1.6;
            if best.is_some_and(|b| b.0 <= cost) || road(at) || road(at + right(dir) * 0.3) || road(at - right(dir) * 0.3) || st.net.solid(at.into(), 0.3) || st.net.on_steps(at.into()) || st.net.at_post(at.into()) {
                continue;
            }
            let mut taken = false;
            hash.near(at.into(), |j| {
                let o = &w[j];
                let there = o.spot.map(|s| Vec2::from(s.0)).or_else(|| (o.vel[0].abs() + o.vel[1].abs() < 0.2).then(|| o.pos.into()));
                taken |= j != i && there.is_some_and(|x: Vec2| x.distance_squared(at) < 0.36);
            });
            // (not round the corner of a house)
            if !taken && !(1..6).any(|n| st.net.solid(p.lerp(at, n as f32 / 6.0).into(), 0.2)) {
                best = Some((cost, at));
            }
        }
    }
    best.map(|b| (b.1.into(), dir.x.atan2(dir.y)))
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

/// Where to walk instead of `to` when a car stands in between: the corner of it that makes the shorter way on to
/// what lies past it.
fn round_cars(cars: &[Mover], p: Vec2, to: Vec2, past: impl Fn() -> Vec2, radius: f32) -> Vec2 {
    let slow = |m: &&Mover| m.half[0] > 0.0 && Vec2::from(m.vel).length_squared() < 1.0;
    let Some(m) = cars.iter().filter(slow).find(|m| Vec2::from(m.pos).distance_squared(p) < 36.0 && m.between(p, to, radius + 0.1)) else { return to };
    let past = past();
    let (f, h) = (Vec2::from(m.dir), Vec2::from(m.half) + radius + 0.3);
    let corners = [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)].map(|(x, y)| Vec2::from(m.pos) + f * h.x * x + f.perp() * h.y * y);
    // (on from a corner straight, or by the next one)
    let on = |k: usize| {
        let c = corners[k];
        if !m.between(c, past, radius + 0.1) {
            return c.distance(past);
        }
        [(k + 1) % 4, (k + 3) % 4].map(|n| c.distance(corners[n]) + corners[n].distance(past)).into_iter().fold(f32::MAX, f32::min)
    };
    let free = (0..4).filter(|k| corners[*k].distance_squared(p) > 0.04 && !m.between(p, corners[*k], radius + 0.1));
    free.min_by(|a, b| (p.distance(corners[*a]) + on(*a)).total_cmp(&(p.distance(corners[*b]) + on(*b)))).map_or(to, |k| corners[k])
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
            // (their pace, and a little more or less to keep one's place: whoever may only slow down so far walks off alone
            // when the first waits for the others)
            speed = (q.leader_v + (l - q.s - q.back) * 1.2).clamp(0.0, speed * 1.35);
        } else if q.behind > 0.4 {
            speed *= (1.0 - (q.behind - 0.4) * 0.9).max(0.5);
        }
        speed = speed.min(q.cap);
        // slow down into the end and into tight corners
        let decel = if run { 3.5 } else { 1.4 };
        speed = speed.min((2.0 * decel * (left - 0.1).max(0.0)).sqrt() + 0.12);
        let ahead = (0.7 + speed * 0.7).min(left.max(0.05));
        let (t, d) = path.at(q.s + ahead);
        let fade = (left / 2.5).min(1.0);
        // (the inside of a corner is short: far to the side of it they would stand on their own target for good)
        let turns = Vec2::from(d).dot(Vec2::from(path.at(q.s).1)) < 0.9;
        let lane = if turns { q.lane_now.clamp(-ahead * 0.45, ahead * 0.45) } else { q.lane_now };
        // (and in any case somewhere ahead: to the side of the inside of a bend the same place is ahead for good)
        let (t, d) = (Vec2::from(t), Vec2::from(d));
        let (c0, d0) = path.at(q.s);
        let (c0, d0) = (Vec2::from(c0), Vec2::from(d0));
        let (on, back) = ((t - c0).dot(d0).max(0.0), (right(d) - right(d0)).dot(d0));
        let lane = if lane * back < 0.0 { lane.clamp(-0.5 * on / back.abs(), 0.5 * on / back.abs()) } else { lane };
        let target = t + right(d) * lane * fade;
        let past = || Vec2::from(path.at((q.s + 7.0).min(path.len())).0);
        let target = round_cars(st.movers, p, target, past, q.radius);
        let to = target - p;
        let dir = to.normalize_or(d);
        if v.length_squared() > 0.04 {
            let turn = v.normalize().dot(dir);
            speed *= 0.45 + 0.55 * ((turn + 0.2) / 1.0).clamp(0.0, 1.0);
        }
        want = dir * speed;
        if q.hold != Hold::Kerb {
            want += right(Vec2::from(path.at(q.s).1)) * q.side * if run { 1.4 } else { 0.7 };
        }
        if let Some((at, _)) = q.spot {
            // to their place at the kerb, and still there
            let to = Vec2::from(at) - p;
            let far = to.length();
            want = if far > 0.12 { to / far * (far * 1.6).min(q.speed).min(q.cap.max(0.4)) } else { Vec2::ZERO };
            if far > 0.7 {
                want += right(to / far) * q.side * 0.5;
            }
        }
        want += Vec2::from(q.apart);
        // (someone may be standing on the very spot: close by will do)
        if left < 0.35 || left < 2.5 && q.stuck > 1.2 {
            q.arrived = true;
        }
    } else if q.side.abs() > 0.08 {
        // someone wants past: shuffle aside
        let f = Vec2::new(q.yaw.sin(), q.yaw.cos());
        want = right(f) * q.side * 0.6;
    }
    if !moving && !q.told {
        want += Vec2::from(q.apart);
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
        // (and where their way itself touches a corner or a road they follow it, or they would stand there for good)
        let on_way = |x: Vec2| Vec2::from(path.at(path.project_near(x.into(), q.s, 0.3, 1.0)).0).distance_squared(x) < 0.01;
        let bad = |x: Vec2| {
            !(ends && x.distance_squared(on) < 0.2)
                && (st.net.solid(x.into(), 0.2) || !ends && !crossing && st.net.carriageway(x.into()) && !st.net.carriageway(on.into()))
                && !on_way(x)
        };
        if bad(np) && !bad(on) {
            // back to the line they were walking, and once there on along it (round a sharp corner nothing else leads on)
            let to = if on.distance_squared(p) < 0.12 { Vec2::from(path.at(q.s + 0.4).0) } else { on };
            let back = (to - p).normalize_or_zero() * (nv.length().max(0.5) * dt);
            np = if (to - p).length() < back.length() { to } else { p + back };
            nv = (np - p) / dt;
            q.lane_now = 0.0;
        }
        // (made room for others at the kerb: not by stepping into the road)
        if q.hold == Hold::Kerb && st.net.carriageway(np.into()) && !st.net.carriageway(q.pos) {
            np = p;
            nv = Vec2::ZERO;
        }
        // getting nowhere for a while: push through (after that they squeeze past one another)
        let wants = q.hold != Hold::Kerb && !q.told;
        if q.s > q.mark + 0.15 || q.s < q.mark - 1.0 {
            q.mark = q.s;
            q.stuck = 0.0;
        } else if wants {
            q.stuck += dt;
            // (nobody pushes through people who wait for the same lights)
            if q.stuck > if q.waits { 60.0 } else { 3.0 } {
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
    // never into a car, pressed for time or not: along its side instead
    if !q.told {
        let at = np;
        for m in st.movers.iter().filter(|m| m.half[0] > 0.0 && Vec2::from(m.pos).distance_squared(at) < 36.0) {
            if let Some(out) = m.out(np, q.radius) {
                np += out.clamp_length_max((1.5 + Vec2::from(m.vel).length()) * dt);
                nv = (np - p) / dt;
            }
        }
    }
    q.vel = nv.into();
    q.pos = np.into();
    // turning: towards the way they go, or what they look at when they stand
    let sp = nv.length();
    let aim = if moving && sp > 0.25 { Some(nv.x.atan2(nv.y)) } else { q.spot.filter(|_| moving).map(|s| s.1).or(q.face) };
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
    fn nobody_walks_along_the_steps_of_a_house() {
        // a long step in front of a house, close to a way that people spread out from to both sides
        let step = crate::nav::walk::Step { at: Solid::new([10.0, -4.4], [6.0, 0.8], 0.0), top: 0.2 };
        let net = WalkNet::build(None, vec![Solid::new([10.0, 0.0], [12.0, 8.0], 0.0)], vec![step]);
        let path = Arc::new(Path::new(vec![[0.0, -6.0], [20.0, -6.0]]));
        let mut near = 0;
        for lane in [-1.4, -0.9, 0.9, 1.4] {
            let mut w = [Walker::new(1, [0.0, -6.0], 0.0, 1.3)];
            w[0].lane = lane;
            w[0].follow(path.clone(), 0.0);
            run(&mut w, &net, 30.0, |w, _| {
                near += (w[0].pos[1] > -5.6) as i32;
                assert!(net.step_top(w[0].pos).is_none(), "on the step at {:?} (line {lane})", w[0].pos);
            });
            assert!(w[0].arrived);
        }
        assert!(near > 0, "they still use the room beside it");
    }

    /// Ways of the showcase's medieval town on which people on the inside of a bend stood still for good.
    #[test]
    fn wide_of_a_bend_people_still_get_on() {
        let bends = [
            vec![[-1773.92, -832.46], [-1770.05, -830.52], [-1763.39, -828.43], [-1760.95, -830.97], [-1758.5, -833.51], [-1756.2, -837.35], [-1754.15, -840.75], [-1744.0, -858.0]],
            vec![[-1769.99, -840.33], [-1772.09, -840.99], [-1773.87, -842.27], [-1777.45, -842.99], [-1780.83, -844.38], [-1785.46, -838.37], [-1786.84, -833.79], [-1787.98, -829.98], [-1792.0, -817.0]],
            vec![[-1629.03, -980.0], [-1629.03, -998.1], [-1628.86, -1003.06], [-1626.71, -1007.49], [-1624.93, -1011.06], [-1618.0, -1025.0]],
            vec![[0.0, 0.0], [12.0, 0.0], [12.0, 5.0], [0.0, 5.0]],
        ];
        for (k, pts) in bends.into_iter().enumerate() {
            let path = Arc::new(Path::new(pts));
            for lane in [-8.0, -5.0, -2.0, 0.4, 2.0, 5.0, 8.0] {
                let mut w = [Walker::new(1, path.pts[0], 0.0, 1.3)];
                w[0].lane = lane;
                w[0].follow(path.clone(), 0.0);
                let mut there = f32::MAX;
                run(&mut w, &WalkNet::default(), 120.0, |w, t| {
                    if w[0].arrived {
                        there = there.min(t);
                    }
                });
                assert!(there < path.len() + 25.0, "bend {k}, {lane} m aside: {there} s for {} m", path.len());
            }
        }
    }

    #[test]
    fn a_way_that_touches_a_corner_is_walked_all_the_same() {
        let net = WalkNet::build(None, vec![Solid::new([10.0, 1.0], [2.0, 2.2], 0.0)], vec![]);
        let mut w = [Walker::new(1, [0.0, 0.0], 0.0, 1.3)];
        w[0].lane = 0.3;
        w[0].follow(Arc::new(Path::new(vec![[0.0, 0.0], [20.0, 0.0]])), 0.0);
        run(&mut w, &net, 40.0, |_, _| ());
        assert!(w[0].arrived, "stands at {:?}", w[0].pos);
        // and round a wall between the two legs of a sharp corner
        let net = WalkNet::build(None, vec![Solid::new([3.2, 0.45], [1.6, 0.4], 0.0)], vec![]);
        for lane in [-0.3, 0.0, 0.2, 0.3] {
            let mut w = [Walker::new(1, [0.0, 0.0], 0.0, 1.3)];
            w[0].lane = lane;
            w[0].follow(Arc::new(Path::new(vec![[0.0, 0.0], [5.0, 0.0], [1.0, 3.0]])), 0.0);
            run(&mut w, &net, 25.0, |_, _| ());
            assert!(w[0].arrived, "{lane} aside: stands at {:?}", w[0].pos);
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

    /// Groups of two to five: nobody's shoulder in somebody else's, whether there is room to go side by side or not.
    #[test]
    fn friends_have_elbow_room() {
        let net = WalkNet::default();
        let mut bad = vec![];
        for (n, lane) in [(2, -0.4), (3, -0.4), (5, -0.4), (3, 1.0)] {
            let p = Arc::new(Path::new(vec![[0.0, 0.0], [60.0, 0.0], [60.0, 40.0]]));
            let mut w: Vec<Walker> = (0..n).map(|i| Walker::new(10 + i, [-0.5 * i as f32, 0.3 * i as f32], 1.57, 1.2 + 0.05 * i as f32)).collect();
            for (i, q) in w.iter_mut().enumerate() {
                q.lane = lane;
                q.with = (i > 0).then_some(10);
                q.follow(p.clone(), 0.0);
            }
            let (mut near, mut spread, mut inside) = (f32::MAX, 0.0f32, 0.0f32);
            run(&mut w, &net, 130.0, |w, t| {
                if t > 10.0 && w.iter().all(|q| q.s < 90.0) {
                    for i in 0..w.len() {
                        for j in 0..i {
                            let d = Vec2::from(w[i].pos).distance(w[j].pos.into());
                            near = near.min(d);
                            inside += if d < 0.54 { 1.0 / 30.0 } else { 0.0 };
                        }
                        spread = spread.max(w[0].s - w[i].s);
                    }
                }
            });
            println!("{n} friends: nearest {near:.2} m, {inside:.1} s closer than their shoulders, the last {spread:.2} m behind");
            if near < 0.4 || inside > 2.0 || spread > 5.0 || !w.iter().all(|q| q.arrived) {
                bad.push(n);
            }
        }
        assert!(bad.is_empty(), "groups of {bad:?}");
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
            step(&mut w, &mut h, &Street { net: &net, movers: &[Mover::round([14.0, z], [0.0, 12.0], 1.2)], signal: &free }, 1.0 / 30.0);
        }
        assert!(w[0].pos[0] < 10.1, "stepped out in front of a car: {:?}", w[0].pos);
        for _ in 0..600 {
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &free }, 1.0 / 30.0);
        }
        assert!(w[0].arrived);
    }

    /// A car stands across the way: people go round it, and nobody ever through it, however long they are held up.
    #[test]
    fn nobody_walks_through_a_standing_car() {
        let net = WalkNet::build(None, vec![], vec![]);
        for (k, at) in [0.0f32, 0.6, -1.4].into_iter().enumerate() {
            let car = Mover { pos: [10.0, at], vel: [0.0; 2], radius: 0.0, dir: [0.0, 1.0], half: [2.3, 0.9] };
            let mut w: Vec<Walker> = (0..6u32)
                .map(|i| {
                    let mut q = Walker::new(i, [i as f32 * -1.2, (i % 3) as f32 * 0.6 - 0.6], 1.57, 1.3);
                    q.follow(Arc::new(Path::new(vec![q.pos, [22.0, q.pos[1]]])), 0.0);
                    q
                })
                .collect();
            let mut h = Hash::default();
            for _ in 0..(60 * 30) {
                step(&mut w, &mut h, &Street { net: &net, movers: &[car], signal: &free }, 1.0 / 30.0);
                for q in &w {
                    let d = car.from(q.pos.into(), 0.0).length();
                    assert!(d > 0.12, "{k}: {} is {d:.2} m from the car at {:?}", q.id, q.pos);
                }
            }
            assert!(w.iter().all(|q| q.arrived), "{k}: {:?}", w.iter().map(|q| q.pos).collect::<Vec<_>>());
        }
    }

    /// Twelve people at red lights: a row or two along the kerb, not a knot.
    #[test]
    fn people_wait_in_a_row_along_the_kerb() {
        let net = WalkNet::default();
        let mut w: Vec<Walker> = (0..12u32)
            .map(|i| {
                let x = -6.0 - i as f32 * 0.9;
                let mut path = Path::new(vec![[x, 0.0], [0.0, 0.0], [12.0, 0.0], [30.0, 0.0]]);
                path.crossings.push(crate::nav::walk::Cross { s0: -x, s1: 12.0 - x, id: Some(CrossingId { owner: 4, idx: 0, mid: false }) });
                let mut q = Walker::new(i, [x, 0.0], 1.57, 1.2 + (i % 4) as f32 * 0.1);
                q.lane = (i % 5) as f32 * 0.3 - 0.3;
                q.follow(Arc::new(path), 0.0);
                q
            })
            .collect();
        let mut h = Hash::default();
        let (mut wide, mut deep, mut near) = (0.0f32, 0.0f32, f32::MAX);
        for n in 0..(90 * 30) {
            let light = |_: CrossingId| if n > 40 * 30 { WalkState::Walk } else { WalkState::DontWalk };
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &light }, 1.0 / 30.0);
            if n == 38 * 30 {
                let ends = |k: usize| w.iter().map(|q| q.pos[k]).fold((f32::MAX, f32::MIN), |a, x| (a.0.min(x), a.1.max(x)));
                (deep, wide) = (ends(0).1 - ends(0).0, ends(1).1 - ends(1).0);
                for i in 0..w.len() {
                    near = (0..i).map(|j| Vec2::from(w[i].pos).distance(w[j].pos.into())).fold(near, f32::min);
                    assert!(w[i].hold == Hold::Kerb && w[i].pos[0] < 0.1, "{:?} {:?}", w[i].pos, w[i].hold);
                    assert!(wrap(w[i].yaw - 1.57).abs() < 0.3, "looks {}", w[i].yaw);
                }
            }
        }
        println!("twelve wait {wide:.1} m along the kerb, {deep:.1} m deep, {near:.2} m apart at least");
        assert!(wide > 4.0 && deep < 2.4 && near > 0.55, "{wide} {deep} {near}");
        assert!(w.iter().all(|q| q.arrived), "{:?}", w.iter().map(|q| (q.pos, q.s)).collect::<Vec<_>>());
    }

    /// Two bunches meet at a crossing with lights, one of them held up by people who turn off: nobody stands or walks in
    /// somebody else, and everyone gets over.
    #[test]
    fn a_crowd_at_the_lights_keeps_apart() {
        let net = WalkNet::default();
        let cross = |a: P2, b: P2| {
            let mut p = Path::new(vec![a, [0.0, 0.0], [12.0, 0.0], b]);
            let s0 = Vec2::from(a).length();
            p.crossings.push(crate::nav::walk::Cross { s0, s1: s0 + 12.0, id: Some(CrossingId { owner: 4, idx: 0, mid: false }) });
            p
        };
        let mut w: Vec<Walker> = (0..36u32)
            .map(|i| {
                let k = (i / 3) as f32 * 1.3 + (i % 3) as f32 * 0.4;
                let (a, path) = match i % 3 {
                    0 => ([-4.0 - k, 0.0], cross([-4.0 - k, 0.0], [30.0, 0.0])),
                    1 => ([0.0, -4.0 - k], cross([0.0, -4.0 - k], [12.0, 20.0])),
                    _ => {
                        let mut p = cross([-4.0 - k, 0.0], [30.0, 0.0]);
                        p.pts.iter_mut().for_each(|q| q[0] = 12.0 - q[0]);
                        ([16.0 + k, 0.0], p)
                    }
                };
                let mut q = Walker::new(i, a, 0.0, 1.1 + (i % 5) as f32 * 0.12);
                q.lane = 0.2 + (i % 4) as f32 * 0.3;
                q.follow(Arc::new(path), 0.0);
                q
            })
            .collect();
        let mut h = Hash::default();
        let mut inside = [0.0f32; 3];
        for n in 0..(150 * 30) {
            let t = n as f32 / 30.0;
            let light = |_: CrossingId| if t > 30.0 && t % 40.0 < 20.0 { WalkState::Walk } else { WalkState::DontWalk };
            step(&mut w, &mut h, &Street { net: &net, movers: &[], signal: &light }, 1.0 / 30.0);
            for i in 0..w.len() {
                for j in 0..i {
                    let d = Vec2::from(w[i].pos).distance(w[j].pos.into());
                    if !w[i].arrived && !w[j].arrived && d < 0.3 {
                        inside[if t < 40.0 { 0 } else { 1 }] += 1.0 / 30.0;
                    }
                }
            }
            if t == 38.0 {
                inside[2] = w.iter().filter(|q| q.hold == Hold::Kerb).count() as f32;
            }
        }
        // (264 and 166 s when those behind pushed through after three seconds)
        println!("inside one another: {:.1} s waiting, {:.1} s crossing; {} at the kerb; {} left", inside[0], inside[1], inside[2], w.iter().filter(|q| !q.arrived).count());
        assert!(w.iter().all(|q| q.arrived), "{:?}", w.iter().filter(|q| !q.arrived).map(|q| (q.id, q.pos, q.hold)).collect::<Vec<_>>());
        assert!(inside[0] < 6.0 && inside[1] < 12.0, "{inside:?}");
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
