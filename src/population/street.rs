//! What people can be seen doing: the talk on the corner, the bench, the queue at the shop, the smoke outside the
//! office, the builder on their knees, the ring round a busker. Each is a *stand*: a spot on open ground, a way to
//! face and a stance that maps to animation clips (with fallbacks for models that lack them).
//!
//! Who is out where follows from the simulation: what someone is doing (`Activity`), at which kind of place, the
//! hour, the weather and who they are.

use super::genesis::{d2, Rng};
use super::model::*;
use super::sim::{lunch, quirk};
use crate::nav::walk::WalkNet;
use std::collections::BTreeMap;

type P2 = [f32; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stance {
    Stand,
    FoldArms,
    Phone,
    Talk,
    Sit,
    Eat,
    /// looking at a shop window
    Window,
    Queue,
    /// back or elbows against something
    Lean,
    /// kneeling work: building, planting
    Work,
    Dance,
    /// taking part in an argument
    Argue,
    /// watching something, arms folded or not
    Watch,
    /// enjoying it: clapping, moving to it
    Cheer,
    Play,
    /// crouched and afraid
    Cower,
    /// on the phone to the police
    Report,
}

impl Stance {
    pub fn name(&self) -> &'static str {
        match self {
            Stance::Stand => "standing",
            Stance::FoldArms => "waiting",
            Stance::Phone => "on the phone",
            Stance::Talk => "talking",
            Stance::Sit => "sitting",
            Stance::Eat => "eating",
            Stance::Window => "window shopping",
            Stance::Queue => "queueing",
            Stance::Lean => "leaning",
            Stance::Work => "working",
            Stance::Dance => "performing",
            Stance::Argue => "arguing",
            Stance::Watch => "watching",
            Stance::Cheer => "cheering",
            Stance::Play => "playing",
            Stance::Cower => "cowering",
            Stance::Report => "phoning for help",
        }
    }

    /// Clips to try, best first. `t` is seconds, `id` whose they are: long stands change now and then, and no two
    /// people change together. `company`: somebody is there to talk to.
    pub fn clips(&self, id: u32, t: f64, speaking: bool, company: bool) -> &'static [&'static str] {
        let phase = (t * (0.055 + 0.03 * quirk(id, 11) as f64) + quirk(id, 12) as f64 * 40.0) as u64;
        let roll = quirk(id, 0x7_0000 + phase);
        match self {
            Stance::Stand => match () {
                _ if roll < 0.16 => &["idle"],
                _ if roll < 0.29 => &["idle_look", "idle"],
                _ if roll < 0.42 => &["idle_shift", "idle"],
                _ if roll < 0.53 => &["idle_hip", "idle"],
                _ if roll < 0.63 => &["idle_clasp", "idle"],
                _ if roll < 0.70 => &["idle_back", "idle"],
                _ if roll < 0.85 => &["idle_fold_arms", "idle"],
                _ => &["idle_phone", "idle"],
            },
            Stance::FoldArms => if roll < 0.6 { &["idle_fold_arms", "idle"] } else { &["idle_look", "idle"] },
            Stance::Phone => &["idle_phone", "idle"],
            Stance::Report => &["idle_phone", "idle_talk", "idle"],
            // (gestures are for somebody: whoever still waits for the others just stands there)
            Stance::Talk if !company => Stance::Stand.clips(id, t, false, false),
            Stance::Talk => match () {
                _ if speaking => &["idle_talk", "idle"],
                // (a hand held out for half of its time)
                _ if roll < 0.1 => &["yes", "idle"],
                _ if roll < 0.18 => &["idle_no", "idle"],
                _ if roll < 0.42 => &["idle_fold_arms", "idle"],
                _ if roll < 0.58 => &["idle_hip", "idle"],
                _ if roll < 0.68 => &["idle_clasp", "idle"],
                _ if roll < 0.84 => &["idle_shift", "idle"],
                _ => &["idle"],
            },
            Stance::Argue => if speaking { &["idle_no", "idle_talk", "idle"] } else { &["idle_fold_arms", "idle"] },
            Stance::Sit => if speaking { &["sit_talk", "sit_idle"] } else { &["sit_idle"] },
            // (not "consume": with nothing in it that is a hand held out at nothing)
            Stance::Eat => Stance::Queue.clips(id, t, false, false),
            Stance::Window => if roll < 0.35 { &["idle"] } else if roll < 0.6 { &["idle_back", "idle"] } else if roll < 0.75 { &["idle_hip", "idle"] } else { &["idle_fold_arms", "idle"] },
            Stance::Queue => match () {
                _ if roll < 0.35 => &["idle_phone", "idle"],
                _ if roll < 0.5 => &["idle_fold_arms", "idle"],
                _ if roll < 0.62 => &["idle_clasp", "idle"],
                _ if roll < 0.7 => &["idle_hip", "idle"],
                _ if roll < 0.86 => &["idle_shift", "idle"],
                _ => &["idle_look", "idle"],
            },
            // (idle_rail needs a rail: against a wall the arms are folded)
            Stance::Lean => if roll < 0.7 { &["idle_fold_arms", "idle"] } else { &["idle_phone", "idle"] },
            // (not "interact": without a thing in front of them that is an arm held out at nothing)
            Stance::Work => if roll < 0.75 { &["fix_kneel", "idle"] } else { &["idle_look", "idle"] },
            Stance::Dance => &["dance", "idle_talk", "idle"],
            Stance::Watch => if roll < 0.4 { &["idle_fold_arms", "idle"] } else if roll < 0.55 { &["idle_phone", "idle"] } else if roll < 0.7 { &["idle_hip", "idle"] } else if roll < 0.85 { &["idle_shift", "idle"] } else { &["idle"] },
            Stance::Cheer => if roll < 0.45 { &["dance", "yes", "idle"] } else if roll < 0.75 { &["yes", "idle"] } else { &["idle"] },
            Stance::Play => if roll < 0.6 { &["dance", "jump", "idle"] } else { &["idle_talk", "idle"] },
            Stance::Cower => &["crouch_idle", "idle"],
        }
    }
}

/// Where someone stands (or will stand when they get there), and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Stand {
    pub stance: Stance,
    pub at: P2,
    /// model yaw to face (radians, 0 = +z)
    pub yaw: f32,
    /// the talking circle, or 0
    pub circle: u32,
    /// a seat's height above the ground, 0 = on their feet
    pub seat: f32,
    /// what they look at
    pub look: Option<P2>,
    /// the place (index) it belongs to
    pub place: Option<usize>,
}

impl Stand {
    pub fn new(stance: Stance, at: P2, face: P2) -> Stand {
        Stand { stance, at, yaw: yaw_to(at, face), circle: 0, seat: 0.0, look: Some(face), place: None }
    }
}

pub fn yaw_to(from: P2, to: P2) -> f32 {
    (to[0] - from[0]).atan2(to[1] - from[1])
}

/// People talking in a ring.
#[derive(Clone, Debug)]
pub struct Circle {
    pub at: P2,
    pub seats: usize,
    pub place: usize,
    pub members: Vec<u32>,
    pub radius: f32,
}

/// Where the `k`th of a circle stands and what they face: a loose arc with an open side, nobody at quite the same
/// distance, each turned roughly to the middle (heads turn to whoever speaks). Two stand at an angle to each other
/// more often than face to face.
fn place_in_circle(id: u32, c: &Circle, turn: f32, k: usize) -> (P2, P2) {
    let own = |n: u64| quirk(id, 20 + n * 16 + k as u64) - 0.5;
    let n = c.seats.max(2) as f32;
    let arc = if c.seats <= 2 { 2.5 + 0.6 * quirk(id, 6) } else { std::f32::consts::TAU * (1.0 - 1.0 / n) * (0.8 + 0.2 * quirk(id, 6)) };
    let step = arc / (n - 1.0);
    let a = turn + (k as f32 + own(0) * 0.25) * step;
    // (never further out than the ring that was found free)
    let r = c.radius * (0.94 + 0.12 * own(1));
    let at = [c.at[0] + a.sin() * r, c.at[1] + a.cos() * r];
    let to = a + std::f32::consts::PI + own(2) * 0.5;
    (at, [at[0] + to.sin() * r, at[1] + to.cos() * r])
}

/// A seat on a bench near the player.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub at: P2,
    pub yaw: f32,
    pub height: f32,
}

#[derive(Default)]
pub struct Street {
    pub stands: BTreeMap<u32, Stand>,
    pub circles: BTreeMap<u32, Circle>,
    next_circle: u32,
    pub seats: Vec<Seat>,
}

/// Which stance (if any) shows this person in the open at a place while they are there. The same answer for the
/// whole of a stay (it depends on when it ends), so nobody pops in and out.
pub fn shows(r: &Resident, p: &Place, hour: f32, rain: f32) -> Option<Stance> {
    let stance = stance_at(r, p, hour, rain)?;
    // Nobody has a phone in the pocket before the nineties: whoever would stand there with one looks for company instead.
    // (At a stop or at work people wait with folded arms.)
    let alone = p.way_out() || r.activity == Activity::Work;
    Some(match stance {
        Stance::Phone if p.year.is_some_and(|y| y < 1995) => if alone { Stance::FoldArms } else { Stance::Talk },
        s => s,
    })
}

fn stance_at(r: &Resident, p: &Place, hour: f32, rain: f32) -> Option<Stance> {
    if matches!(r.activity, Activity::Sleep | Activity::React) || r.age < 4.0 {
        return None;
    }
    let stay = (r.until * 8.0) as i64 as u64;
    let roll = quirk(r.id, stay ^ 0xabcd);
    let how = quirk(r.id, stay ^ 0x1234);
    let light = (6.5..21.5).contains(&hour);
    let dry = 1.0 - (rain * 1.3).min(0.95);
    let child = r.age < 13.0;
    if p.way_out() {
        // at the stop until the bus comes
        let wait = super::sim::hours_until(hour, r.shift[0]);
        // (one that really comes may be late)
        let late = 24.0 - wait < BUS_LATE_H && crate::traffic::bus::at(p.front()) != crate::traffic::bus::Service::No;
        return (p.kind == BUS_OUT && r.activity == Activity::Work && (wait < 0.4 || late)).then_some(if how < 0.4 { Stance::Phone } else if how < 0.55 { Stance::Talk } else if how < 0.75 { Stance::FoldArms } else { Stance::Stand });
    }
    if p.outdoor() {
        if matches!(r.activity, Activity::Work) {
            let hands = matches!(r.occupation.as_str(), "groundskeeper" | "farmer" | "farmhand" | "attendant" | "builder");
            return (roll < 0.7 * dry).then_some(if hands { Stance::Work } else { Stance::Stand });
        }
        // (in the open nobody goes "inside": only rain sends them off)
        if roll > dry {
            return None;
        }
        return Some(if child && how < 0.75 {
            Stance::Play
        } else if how < 0.42 {
            Stance::Talk
        } else if how < 0.72 {
            Stance::Sit
        } else if how < 0.8 {
            Stance::Phone
        } else if how < 0.88 {
            Stance::Eat
        } else {
            Stance::Stand
        });
    }
    // (before there were cars the street was workshop, playground and parlour)
    let old = p.before_cars();
    match r.activity {
        Activity::Work => match r.occupation.as_str() {
            "builder" | "foreman" | "farmer" | "farmhand" | "groundskeeper" => (roll < 0.75 * dry && light).then_some(if r.occupation == "foreman" { Stance::FoldArms } else { Stance::Work }),
            // (a big office has twenty guards: about one of them stands at the door)
            "security guard" => (roll < (16.0 / p.jobs.max(1) as f32).min(0.5)).then_some(Stance::FoldArms),
            "guard" => (roll < 0.5).then_some(Stance::FoldArms),
            "police officer" | "firefighter" | "nurse" | "orderly" => (roll < 0.12 * dry).then_some(if how < 0.6 { Stance::Talk } else { Stance::Phone }),
            // the light is better before the door than inside
            _ if old && light => (roll < 0.15 * dry).then_some(if how < 0.5 { Stance::Work } else if how < 0.85 { Stance::Talk } else { Stance::Lean }),
            // a breath of air, a smoke, a call
            _ => (roll < 0.05 * dry).then_some(if how < 0.45 { Stance::Phone } else if how < 0.8 { Stance::Talk } else { Stance::Lean }),
        },
        Activity::School => {
            let play = (10.2..10.7).contains(&hour) || lunch(r).is_some_and(|l| (l..l + 0.7).contains(&hour));
            (play && roll < 0.7 * dry).then_some(if how < 0.6 { Stance::Play } else { Stance::Talk })
        }
        Activity::Eat | Activity::Socialise | Activity::Shopping | Activity::Errand if p.offer_bits() & 0x7ff != 0 => {
            let late = p.offer_bits() & 2 != 0;
            let k = if light { 0.24 } else if late { 0.25 } else { 0.1 };
            if roll > k * dry {
                return None;
            }
            Some(match r.activity {
                Activity::Shopping => if how < 0.4 { Stance::Window } else if how < 0.65 { Stance::Queue } else if how < 0.85 { Stance::Talk } else { Stance::Phone },
                Activity::Eat => if how < 0.35 { Stance::Eat } else if how < 0.6 { Stance::Queue } else if how < 0.9 { Stance::Talk } else { Stance::Phone },
                Activity::Errand => if how < 0.5 { Stance::Queue } else { Stance::Phone },
                _ => if how < 0.75 { Stance::Talk } else if how < 0.9 { Stance::Phone } else { Stance::Lean },
            })
        }
        Activity::Worship => (roll < 0.25 * dry).then_some(Stance::Talk),
        // on the step, in the yard, over the fence
        Activity::Home => (roll < if !old { 0.05 } else if child { 0.3 } else { 0.12 } * dry && light).then_some(if child { Stance::Play } else if how < 0.45 { Stance::Talk } else if how < 0.65 { Stance::Phone } else if how < 0.8 { Stance::Work } else { Stance::Stand }),
        _ => None,
    }
}

/// How long someone waits for a bus beyond its time (hours) before they walk off and find another way.
const BUS_LATE_H: f32 = 0.4;
/// How far along the pavement people wait on either side of a stop, m.
const STOP_M: f32 = 10.0;

impl Street {
    /// Forget stands whose owners `keep` says no to, and empty circles.
    pub fn prune(&mut self, keep: impl Fn(u32, &Stand) -> bool) {
        let circles = &mut self.circles;
        self.stands.retain(|id, s| {
            let k = keep(*id, s);
            if !k && let Some(c) = circles.get_mut(&s.circle) {
                c.members.retain(|m| m != id);
            }
            k
        });
        self.circles.retain(|_, c| !c.members.is_empty());
    }

    pub fn leave(&mut self, id: u32) {
        if let Some(s) = self.stands.remove(&id)
            && let Some(c) = self.circles.get_mut(&s.circle)
        {
            c.members.retain(|m| *m != id);
        }
    }

    fn taken(&self, near: P2, r: f32) -> Vec<P2> {
        self.stands.values().map(|s| s.at).filter(|p| d2(*p, near) < r * r).collect()
    }

    /// Give someone a stand at a place. None: no room there (they are indoors).
    pub fn take(&mut self, r: &Resident, pi: usize, p: &Place, want: Stance, net: &WalkNet) -> Option<&Stand> {
        self.leave(r.id);
        let here = self.stands.values().filter(|s| s.place == Some(pi)).count();
        let out = p.outdoor();
        // (as many as the front has room for without a crowd at the door)
        let room = if p.kind == BUS_OUT { 14 } else if out { ((p.size[0] * p.size[1] / 7.0) as usize).clamp(12, if p.square() { 150 } else { 60 }) } else { ((p.size[0] / 3.5) as usize).clamp(3, 12) };
        if here >= room {
            return None;
        }
        let mut rng = Rng::new(Rng::mix(r.id as u64, (r.until * 8.0) as i64 as u64));
        // (people wait for a bus along the pavement, not in a knot round the pole)
        let stop = if p.kind == BUS_OUT { net.along(p.front(), 8.0) } else { None };
        let (base, o) = match stop {
            Some((at, d)) => {
                let o = [-d[1], d[0]];
                let to_road = |k: f32| (2..12).find(|m| net.carriageway([at[0] + o[0] * k * *m as f32 * 0.5, at[1] + o[1] * k * *m as f32 * 0.5])).unwrap_or(99);
                (at, if to_road(1.0) <= to_road(-1.0) { o } else { [-o[0], -o[1]] })
            }
            None => (p.door, p.outward()),
        };
        let side = [-o[1], o[0]];
        let half = p.size[0] * 0.5;
        let front = p.front();
        // a point by the front wall (`along` from the door, `off` from the wall), kept clear of the door itself
        let wall = |along: f32, off: f32| [base[0] + side[0] * along + o[0] * off, base[1] + side[1] * along + o[1] * off];
        let away = |rng: &mut Rng| {
            let l = (half - 0.8).clamp(2.2, 14.0);
            rng.range(1.9, l) * if rng.chance(0.5) { 1.0 } else { -1.0 }
        };
        // somewhere in the grounds, or on the pavement outside
        let about = |rng: &mut Rng| -> P2 {
            if out && p.size != [0.0; 2] {
                let (s, c) = p.angle.sin_cos();
                let (x, z) = (rng.range(-0.42, 0.42) * p.size[0].min(90.0), rng.range(-0.42, 0.42) * p.size[1].min(90.0));
                [p.centre[0] + c * x + s * z, p.centre[1] - s * x + c * z]
            } else {
                match stop {
                    // (most of them near the pole, the last ones a bus length away)
                    Some(_) => wall(rng.range(-STOP_M, STOP_M) * rng.range(0.4, 1.0), rng.range(-0.8, 0.8)),
                    None => wall(away(rng), rng.range(1.2, 2.2)),
                }
            }
        };
        let taken = self.taken(front, 120.0);
        let mut stand: Option<Stand> = None;
        match want {
            Stance::Talk | Stance::Argue => {
                // with someone they know if they can, else with whoever has a gap in their ring
                let known = |c: &Circle| c.members.iter().any(|m| r.relations.iter().any(|x| x.id == *m));
                let mut best: Option<(u32, bool)> = None;
                for (id, c) in &self.circles {
                    if c.place == pi && c.members.len() < c.seats {
                        let k = known(c);
                        if best.is_none_or(|b| k && !b.1) {
                            best = Some((*id, k));
                        }
                    }
                }
                let id = match best {
                    Some((id, _)) => id,
                    None => {
                        let seats = if rng.chance(0.55) { 2 } else if rng.chance(0.75) { 3 } else { 4 };
                        let radius = [0.0, 0.0, 0.6, 0.74, 0.94][seats];
                        let c = net.open_ring(about(&mut rng), 6.0, &taken, 1.9, radius)?;
                        self.next_circle += 1;
                        self.circles.insert(self.next_circle, Circle { at: c, seats, place: pi, members: vec![], radius });
                        self.next_circle
                    }
                };
                let c = self.circles.get_mut(&id)?;
                let turn = quirk(id, 5) * std::f32::consts::TAU;
                // the first free side of the ring
                let used: Vec<P2> = c.members.iter().filter_map(|m| self.stands.get(m)).map(|s| s.at).collect();
                for k in 0..c.seats {
                    let (at, face) = place_in_circle(id, c, turn, k);
                    if used.iter().all(|u| d2(*u, at) > 0.09) {
                        c.members.push(r.id);
                        let mut s = Stand::new(want, at, face);
                        s.circle = id;
                        stand = Some(s);
                        break;
                    }
                }
            }
            Stance::Sit => {
                let near = if out { p.centre } else { front };
                let reach = if out { p.size[0].max(p.size[1]) * 0.75 + 10.0 } else { 25.0 };
                let mut free: Vec<&Seat> = self.seats.iter().filter(|s| d2(s.at, near) < reach * reach && taken.iter().all(|t| d2(*t, s.at) > 0.1)).collect();
                if free.is_empty() {
                    // no bench: on their feet
                    let at = net.open_spot(about(&mut rng), 6.0, &taken, 0.9, 0.0)?;
                    let look = about(&mut rng);
                    stand = Some(Stand::new(Stance::Stand, at, look));
                } else {
                    free.sort_by(|a, b| d2(a.at, front).total_cmp(&d2(b.at, front)));
                    let s = free[rng.below(free.len().min(12))];
                    stand = Some(Stand { stance: Stance::Sit, at: s.at, yaw: s.yaw, circle: 0, seat: s.height, look: None, place: None });
                }
            }
            Stance::Queue => {
                // in line from the door, along the wall so the pavement stays free
                let dir = if quirk(pi as u32, 6) < 0.5 { 1.0 } else { -1.0 };
                for k in 0..8 {
                    let at = wall(dir * (1.0 + k as f32 * 0.85), 1.0 + 0.12 * quirk(r.id, 7));
                    if !net.standable(at) {
                        break;
                    }
                    if taken.iter().all(|t| d2(*t, at) > 0.3) {
                        stand = Some(Stand::new(Stance::Queue, at, wall(dir * (k as f32 * 0.85 - 0.5), 0.9)));
                        break;
                    }
                }
            }
            Stance::Window => {
                let along = away(&mut rng);
                let at = net.open_spot(wall(along, 1.0), 2.5, &taken, 0.8, 0.0)?;
                stand = Some(Stand::new(Stance::Window, at, wall(along + rng.range(-0.4, 0.4), 0.0)));
            }
            Stance::Lean => {
                let along = away(&mut rng);
                let at = wall(along, 0.5);
                if !net.carriageway(at) && !net.solid(at, 0.25) && !net.on_steps(at) && !net.at_post(at) && taken.iter().all(|t| d2(*t, at) > 0.8) {
                    stand = Some(Stand::new(Stance::Lean, at, wall(along, 6.0)));
                }
            }
            _ => {
                let at = net.open_spot(about(&mut rng), 6.0, &taken, if want == Stance::Play { 1.4 } else if stop.is_some() { 1.15 } else { 0.9 }, quirk(r.id, 8) * 6.0)?;
                // out over the street, or round about in the open
                let look = if out { about(&mut rng) } else {
                    // (most out over the street, some up or down it: a row all facing one way looks like a parade)
                    let (ahead, along) = if rng.chance(0.4) { (1.5, rng.range(3.5, 6.0) * if rng.chance(0.5) { 1.0 } else { -1.0 }) } else { (5.0, rng.range(-4.0, 4.0)) };
                    [at[0] + o[0] * ahead + side[0] * along, at[1] + o[1] * ahead + side[1] * along]
                };
                stand = Some(Stand::new(want, at, look));
            }
        }
        let mut s = stand?;
        // (a stand on the door itself would read as "indoors")
        if d2(s.at, front) < 1.05 && s.circle == 0 && stop.is_none() {
            return None;
        }
        s.place = Some(pi);
        self.stands.insert(r.id, s);
        self.stands.get(&r.id)
    }

    /// Who has the word in a circle now: turns of a few seconds, not in step with other circles, and only
    /// among those who are there.
    pub fn speaker(&self, circle: u32, t: f64, there: impl Fn(u32) -> bool) -> Option<u32> {
        let c = self.circles.get(&circle)?;
        let n = c.members.iter().filter(|m| there(**m)).count();
        if n < 2 {
            return None;
        }
        let turn = (t / (3.0 + 2.5 * quirk(circle, 3) as f64) + quirk(circle, 4) as f64 * 10.0) as u64;
        let prev = (quirk(circle, 50 + turn - turn % 2) * n as f32) as usize;
        // never the same person twice running
        let k = if turn.is_multiple_of(2) { prev } else { (prev + 1 + (quirk(circle, 51 + turn) * (n - 1) as f32) as usize) % n };
        c.members.iter().copied().filter(|m| there(*m)).nth(k.min(n - 1))
    }
}

/// Spots for a crowd round something at `centre`: arcs of people a comfortable distance apart, the front row at
/// `first` metres, the rows behind looking between the heads. `arc` is how much of the circle they fill (radians)
/// round the direction `facing`. Only open ground counts, and nobody is put on top of `taken`.
pub fn ring(net: &WalkNet, centre: P2, facing: f32, arc: f32, first: f32, n: usize, taken: &[P2]) -> Vec<P2> {
    let mut out: Vec<P2> = vec![];
    let mut row = 0;
    while out.len() < n && row < 12 {
        let r = first + row as f32 * 1.05;
        let gap = 0.85 + 0.06 * row as f32;
        let k = ((arc * r / gap) as usize).max(1);
        for i in 0..k {
            if out.len() >= n {
                break;
            }
            // from the middle outwards; odd rows look through the gaps
            let j = if i % 2 == 0 { (i / 2) as f32 } else { -(i as f32 + 1.0) / 2.0 } + if row % 2 == 1 { 0.5 } else { 0.0 };
            let salt = (row * 100 + i) as u64;
            let a = facing + (j + (quirk(row as u32, salt) - 0.5) * 0.35) * gap / r;
            let rr = r + (quirk(77, salt) - 0.5) * 0.45;
            let p = [centre[0] + a.sin() * rr, centre[1] + a.cos() * rr];
            if net.standable(p) && net.clear(p, centre) && taken.iter().all(|t| d2(*t, p) > 0.5) {
                out.push(p);
            }
        }
        row += 1;
    }
    out
}

/// The clip that fits someone moving at `v` m/s, and the ground speed it covers at playback speed 1: the gait whose
/// own speed is nearest, so it plays close to its natural rate and the feet do not slide. `scale` is the entity's (a
/// model made larger steps further); `now` is the clip playing, kept while it still fits.
pub fn move_clip(v: f32, running: bool, now: &str, scale: f32, r: Option<&Resident>, speed: &dyn Fn(&str) -> Option<f32>) -> (&'static str, f32) {
    // clips of other models do not say how fast they are
    let own = |n: &'static str| speed(n).map(|s| (n, if s > 0.05 { s } else { match n { "walk" => 1.35, "run" => 3.4, "sprint" => 5.8, _ => 1.3 } } * scale));
    let rate = |c: &(&'static str, f32)| v / c.1.max(0.05);
    if !running && let Some(r) = r {
        let formal = matches!(r.occupation.as_str(), "manager" | "accountant" | "doctor" | "priest" | "pilot") || r.wealth == "elite";
        let special = if r.mood.fear > 0.75 { None } else if formal { own("walk_formal") } else { None };
        if let Some(c) = special.filter(|c| (0.7..1.35).contains(&rate(c))) {
            return c;
        }
    }
    let set: &[&'static str] = if running { &["jog", "run", "sprint"] } else { &["walk_slow", "walk", "walk_fast"] };
    if let Some(c) = set.iter().find(|n| **n == now).and_then(|n| own(n)).filter(|c| (0.78..1.28).contains(&rate(c))) {
        return c;
    }
    let off = |c: &(&'static str, f32)| rate(c).max(0.05).ln().abs();
    set.iter().filter_map(|n| own(n)).min_by(|a, b| off(a).total_cmp(&off(b))).or_else(|| own("walk")).unwrap_or(("walk", 1.35 * scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nav::walk::tests::town;

    #[test]
    fn nobody_stands_in_a_lamp_post() {
        let (net, _) = town(4);
        let c = net.open_ring([45.0, 45.0], 20.0, &[], 1.0, 0.62).unwrap();
        let net = net.with_posts(vec![(c, 0.35)]);
        assert!(!net.standable(c) && !net.standable([c[0] + 0.5, c[1]]) && net.standable([c[0] + 0.75, c[1]]));
        let ring = net.open_ring(c, 20.0, &[], 1.0, 0.62).unwrap();
        assert!(d2(ring, c) > 0.7 * 0.7, "a group round the lamp post");
        let at = net.open_spot(c, 5.0, &[], 0.8, 0.0).unwrap();
        assert!(d2(at, c) > 0.65 * 0.65);
    }

    /// Fourteen people at a bus stop: along the pavement, off the road, no knot anywhere.
    #[test]
    fn people_wait_for_a_bus_along_the_pavement() {
        let (net, _) = town(4);
        let at = net.on_pavement([45.0, 5.0], 20.0).unwrap();
        let stop = Place { kind: BUS_OUT.into(), door: at, front: Some(at), ..Default::default() };
        let mut street = Street::default();
        let who = crate::population::genesis::populate(&crate::population::tests::town(), &crate::population::genesis::GenOptions { seed: 2, max: 30, first_id: 1, incomers: 0 });
        for id in 1..=14u32 {
            let want = [Stance::Phone, Stance::Talk, Stance::FoldArms, Stance::Stand][id as usize % 4];
            let r = Resident { id, relations: vec![], ..who[id as usize].clone() };
            street.take(&r, 0, &stop, want, &net);
        }
        let all: Vec<P2> = street.stands.values().map(|s| s.at).collect();
        let round = |r: f32| all.iter().map(|p| all.iter().filter(|q| d2(**q, *p) < r * r).count()).max().unwrap();
        let long = all.iter().flat_map(|p| all.iter().map(|q| d2(*p, *q).sqrt())).fold(0.0, f32::max);
        println!("{} people over {long:.1} m, at most {} within 2 m", all.len(), round(2.0));
        assert!(all.len() >= 13 && all.iter().all(|p| net.standable(*p)) && long > 9.0 && round(2.0) <= 7);
    }

    /// Groups stand in loose arcs: in the ring that was found free, not on each other's toes, turned to one another.
    #[test]
    fn groups_stand_in_loose_arcs() {
        for id in 1..400u32 {
            let seats = 2 + id as usize % 3;
            let c = Circle { at: [10.0, 20.0], seats, place: 0, members: vec![], radius: [0.6, 0.74, 0.94][seats - 2] };
            let all: Vec<(P2, P2)> = (0..seats).map(|k| place_in_circle(id, &c, 1.0, k)).collect();
            for (i, (p, face)) in all.iter().enumerate() {
                assert!(d2(*p, c.at).sqrt() <= c.radius + 1e-3);
                let off = (yaw_to(*p, *face) - yaw_to(*p, c.at)).rem_euclid(std::f32::consts::TAU);
                assert!(off.min(std::f32::consts::TAU - off) < 0.26, "{off}");
                for (q, _) in &all[..i] {
                    // (two who talk with their hands need more room)
                    let least = if seats == 2 { 0.9 } else { 0.6 };
                    assert!(d2(*p, *q) > least * least, "{seats} seats, circle {id}: {:.2} m apart", d2(*p, *q).sqrt());
                }
            }
        }
    }

    /// Whoever comes to a square on a dry day is seen there: nobody goes "indoors" in the open.
    #[test]
    fn a_square_shows_everyone_who_comes() {
        let (net, _) = town(4);
        let c = net.open_area([45.0, 45.0], 6.0, 60.0);
        let p = Place { kind: "plaza".into(), category: "away".into(), centre: c, size: [30.0, 30.0], door: [c[0], c[1] - 14.0], ..Default::default() };
        let mut street = Street::default();
        for k in 0..3 {
            street.seats.push(Seat { at: [c[0] + k as f32 * 0.6, c[1]], yaw: 0.0, height: 0.47 });
        }
        let mut out: Vec<(Stance, bool)> = vec![];
        for (k, mut r) in super::super::tests::some_people(60).into_iter().filter(|r| r.age >= 5.0).take(40).enumerate() {
            (r.activity, r.at, r.until) = (Activity::Leisure, Some(0), 37.0 + k as f64 * 0.07);
            let want = shows(&r, &p, 12.5, 0.0).expect("in the open");
            out.push((want, street.take(&r, 0, &p, want, &net).is_some()));
        }
        let lost: Vec<_> = out.iter().filter(|o| !o.1).collect();
        assert!(lost.len() <= 2, "{} of {} found no room: {lost:?}", lost.len(), out.len());
    }

    #[test]
    fn a_ring_faces_the_act_with_room_for_everyone() {
        let (net, _) = town(4);
        let c = net.open_area([45.0, 45.0], 6.0, 60.0);
        let ring = ring(&net, c, 0.5, 4.5, 3.0, 30, &[]);
        assert!(ring.len() >= 25, "{}", ring.len());
        for (i, p) in ring.iter().enumerate() {
            assert!(net.standable(*p));
            assert!(d2(*p, c) > 2.4 * 2.4 && d2(*p, c) < 12.0 * 12.0);
            for q in &ring[..i] {
                assert!(d2(*p, *q) > 0.5 * 0.5, "{p:?} on {q:?}");
            }
        }
    }

    #[test]
    fn people_outside_a_shop_stand_clear_of_walls_road_and_each_other() {
        let (net, fronts) = town(4);
        let mut p = Place { kind: "shop".into(), category: "commercial".into(), centre: [30.0, 24.0], size: [36.0, 18.0], door: [30.0, 15.0], front: Some(fronts[0]), open: [9.0, 21.0], ..Default::default() };
        p.mask = p.offer_bits();
        let folk = super::super::tests::some_people(40);
        let mut st = Street::default();
        for (i, r) in folk.iter().enumerate() {
            let want = [Stance::Talk, Stance::Window, Stance::Queue, Stance::Phone, Stance::Talk, Stance::Lean][i % 6];
            st.take(r, 0, &p, want, &net);
        }
        assert!((7..=10).contains(&st.stands.len()), "{}", st.stands.len());
        let l: Vec<&Stand> = st.stands.values().collect();
        for (i, s) in l.iter().enumerate() {
            assert!(!net.solid(s.at, 0.2) && !net.carriageway(s.at), "{s:?}");
            for o in &l[..i] {
                assert!(d2(s.at, o.at) > 0.5 * 0.5, "{s:?} on {o:?}");
            }
        }
        // those who talk face each other and take turns
        let (id, c) = st.circles.iter().find(|(_, c)| c.members.len() >= 2).expect("a conversation");
        for m in &c.members {
            let s = &st.stands[m];
            assert!((s.yaw - yaw_to(s.at, c.at) + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI < 0.26 && (yaw_to(s.at, c.at) - s.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI < 0.26);
        }
        let said: std::collections::HashSet<u32> = (0..60).filter_map(|t| st.speaker(*id, t as f64, |_| true)).collect();
        assert!(said.len() >= 2);
        assert_eq!(st.speaker(*id, 3.0, |m| m == c.members[0]), None, "nobody talks to themselves");
        // and the circle goes when they do
        let gone = c.members.clone();
        st.prune(|id, _| !gone.contains(&id));
        assert!(gone.iter().all(|g| !st.stands.contains_key(g)) && !st.circles.values().any(|c| c.members.iter().any(|m| gone.contains(m))));
    }

    #[test]
    fn idles_are_not_in_step() {
        let mut at = std::collections::HashMap::new();
        for id in 0..60 {
            *at.entry(Stance::Stand.clips(id, 100.0, false, false)[0]).or_insert(0) += 1;
        }
        assert!(at.len() >= 3 && at.values().all(|n| *n < 45), "{at:?}");
        // someone standing for minutes does more than one thing
        let mine: std::collections::HashSet<&str> = (0..40).map(|t| Stance::Stand.clips(7, t as f64 * 10.0, false, false)[0]).collect();
        assert!(mine.len() >= 2);
    }

    #[test]
    fn gaits_fit_the_speed() {
        let table = [("walk_slow", 0.85), ("walk", 1.35), ("walk_fast", 1.8), ("walk_formal", 1.3), ("jog", 2.4), ("run", 3.6), ("sprint", 5.9)];
        let sp = |n: &str| table.iter().find(|t| t.0 == n).map(|t| t.1);
        let mut now = "";
        for k in 4..60 {
            let v = k as f32 * 0.1;
            let (c, s) = move_clip(v, v > 2.2, now, 1.0, None, &sp);
            assert!((0.45..1.35).contains(&(v / s)), "{c} at {v}: {}", v / s);
            assert_eq!(matches!(c, "jog" | "run" | "sprint"), v > 2.2);
            now = c;
        }
        // a smaller person steps quicker, and a model with only a walk still walks
        assert!(move_clip(1.3, false, "walk", 0.8, None, &sp).1 < 1.3 * 0.9);
        assert_eq!(move_clip(4.0, true, "", 1.0, None, &|n| (n == "walk").then_some(0.0)).0, "walk");
    }
}
