//! The walking side of a town for its residents: the pavement graph (nav/walk.rs) kept up to date in the
//! background, where the fronts of the places are, and a cache of routes between them.

use super::model::*;
use crate::engine::Engine;
use crate::nav::walk::{Path, Solid, Step, WalkNet};
use crate::roadnet::{CrossingId, RoadNetwork};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::Arc;

type P2 = [f32; 2];

struct Built {
    /// where each place's building stands now, and what the place offers
    stand: Vec<(P2, P2, f32, u16)>,
    sig: u64,
    net: WalkNet,
    fronts: Vec<P2>,
    by_front: HashMap<(i32, i32), usize>,
    own_roads: bool,
    ms: f32,
}

#[derive(Default)]
pub struct Town {
    pub net: Option<Arc<WalkNet>>,
    sig: u64,
    job: Option<Receiver<Built>>,
    /// the places for the next build, copied a share at a time, and what was built in the world when that began
    copied: Option<(Vec<Place>, u64)>,
    checked: f64,
    by_front: HashMap<(i32, i32), usize>,
    /// the front steps have moved from these: people on their way hear of it, up to this one so far
    moved: Option<(Vec<P2>, usize)>,
    routes: HashMap<Key, Arc<Path>>,
    /// routes to be worked out on another thread, and those being worked out
    asked: Vec<Ask>,
    out: std::collections::HashSet<Key>,
    planned: Option<Receiver<Vec<(Key, Path)>>>,
    /// how long the last build took (off the frame)
    pub built_ms: f32,
    /// the crossings belong to the engine's road network (so its signals apply)
    pub signals: bool,
}

/// How many people hear in a frame that the front steps have moved: going through all of a big city at once held up
/// a frame by 15 to 30 ms.
pub const TOLD: usize = 32_768;

/// How many places are copied in a frame for the thread that makes the pavements.
const COPIED: usize = 2048;

/// The next `most` people hear that the front steps have moved, and look for their way again.
pub fn tell(st: &mut super::PopState, most: usize) {
    use rayon::prelude::*;
    let Some((old, from)) = st.town.moved.take() else { return };
    // (a town that went away took its places out of the list: the numbers mean others now)
    if st.places.len() < old.len() {
        return;
    }
    let to = from.saturating_add(most).min(st.residents.len());
    if from < to {
        let (some, places) = (&mut st.residents[from..to], &st.places);
        crate::engine::frame_pool().install(|| {
            some.par_iter_mut().with_min_len(2048).for_each(|r| {
                super::sim::door_moved(r, &old, places);
                r.walk = None;
            })
        });
    }
    if to < st.residents.len() {
        st.town.moved = Some((old, to));
    }
}

/// The ends of a route, and whether it begins and ends at the doors there.
type Key = ([i32; 4], [bool; 2]);

/// A route to work out: its key, its ends, and the doors at them.
type Ask = (Key, P2, P2, Option<P2>, Option<P2>);

/// The walk from `from` to `to`, out of the first door and in at the last.
fn walk(net: &WalkNet, (_, from, to, first, last): &Ask) -> Path {
    let path = net.route(*from, *to);
    if path.pts.len() < 2 || first.is_none() && last.is_none() {
        return path;
    }
    let mut pts = path.pts.clone();
    let shift = first.map_or(0.0, |d| super::genesis::d2(d, *from).sqrt());
    if let Some(d) = first {
        pts.insert(0, *d);
    }
    if let Some(d) = last {
        pts.push(*d);
    }
    let crossings = path.crossings.iter().map(|c| crate::nav::walk::Cross { s0: c.s0 + shift, s1: c.s1 + shift, id: c.id }).collect();
    let mut path = Path::new(pts);
    path.crossings = crossings;
    path
}

fn quant(p: P2) -> (i32, i32) {
    ((p[0] * 4.0).round() as i32, (p[1] * 4.0).round() as i32)
}

/// Kinds of ground people walk on rather than round.
fn open_form(form: &str) -> bool {
    matches!(form, "park" | "pitch" | "construction_site" | "rail_yard" | "parking" | "airfield")
}

/// Where someone who has just come out of the door stands: on open ground a step or two from the wall, on the
/// pavement side.
pub fn front_of(net: &WalkNet, p: &Place) -> P2 {
    if p.size == [0.0; 2] {
        return p.door;
    }
    let o = p.outward();
    let at = |d: f32| [p.door[0] + o[0] * d, p.door[1] + o[1] * d];
    for d in [1.5, 1.1, 2.0, 2.6, 0.8, 3.3, 4.0, 4.8, 5.6] {
        if net.standable(at(d)) {
            return at(d);
        }
    }
    net.open_spot(at(1.2), 12.0, &[], 0.0, 0.0).unwrap_or(at(1.2))
}

impl Town {
    /// Put a finished net in place and start a new one when buildings or roads have changed (looked at once a second).
    pub fn refresh(e: &mut Engine) {
        let now = e.time;
        if let Some(rx) = &e.population.town.job {
            match rx.try_recv() {
                Ok(b) => {
                    let t = std::time::Instant::now();
                    let st = &mut e.population;
                    st.town.job = None;
                    if b.fronts.len() == st.places.len() {
                        let old: Vec<P2> = st.places.iter().map(|p| p.front()).collect();
                        for ((p, f), s) in st.places.iter_mut().zip(&b.fronts).zip(&b.stand) {
                            p.front = Some(*f);
                            (p.centre, p.size, p.angle, p.mask) = *s;
                        }
                        // (the steps moved again before all had heard of it: those few now)
                        tell(st, usize::MAX);
                        st.town.moved = Some((old, 0));
                        st.town.by_front = b.by_front;
                        let was = (st.town.net.replace(Arc::new(b.net)), std::mem::take(&mut st.town.routes));
                        // (tens of thousands of pieces to give back)
                        crate::engine::side_pool().spawn(move || drop(was));
                        st.town.sig = b.sig;
                        st.town.built_ms = b.ms;
                        st.town.signals = !b.own_roads;
                        // (what is being worked out is for the old pavements)
                        st.town.planned = None;
                        st.town.asked.clear();
                        st.town.out.clear();
                    }
                    st.parts.note("pavements: new ones", t);
                }
                Err(TryRecvError::Empty) => return,
                Err(_) => e.population.town.job = None,
            }
        }
        if (now - e.population.town.checked).abs() < 1.0 && e.population.town.net.is_some() && e.population.town.copied.is_none() {
            return;
        }
        e.population.town.checked = now;
        let t = std::time::Instant::now();
        let mut sig = crate::architect::plans_generation().wrapping_mul(0x9e37_79b9) ^ (e.population.places.len() as u64) << 40 ^ (e.frame_body as u64) << 56;
        let roads = crate::roadnet::tools::with_network(e, |n| (n.roads.len(), n.junctions.len(), n.lots.len(), n.junctions_iter().map(|j| j.crossings.len()).sum::<usize>(), n.roads_iter().next().is_some()));
        if let Some((a, b, c, d, _)) = roads {
            sig ^= ((a as u64) << 1 ^ (b as u64) << 13 ^ (c as u64) << 25 ^ (d as u64) << 33 | 1).wrapping_mul(0xff51_afd7_ed55_8ccd);
        }
        e.population.parts.note("pavements: look", t);
        if e.population.town.net.is_some() && e.population.town.sig == sig {
            e.population.town.copied = None;
            return;
        }
        let t = std::time::Instant::now();
        // another thread reads the plans and the roads too: copying a city's takes longer than a frame has. The places
        // are only here: a share each time (at the first build all: nobody can walk before it)
        let (mut places, of) = e.population.town.copied.take().filter(|c| c.1 == sig).unwrap_or_else(|| (Vec::with_capacity(e.population.places.len()), sig));
        let l = &e.population.places;
        let to = if e.population.town.net.is_some() { (places.len() + COPIED).min(l.len()) } else { l.len() };
        {
            use rayon::prelude::*;
            let from = places.len();
            crate::engine::frame_pool().install(|| places.par_extend(l[from..to].par_iter().with_min_len(256).cloned()));
        }
        if to < l.len() {
            e.population.town.copied = Some((places, of));
            e.population.parts.note("pavements: copies", t);
            return;
        }
        let own_roads = !roads.is_some_and(|r| r.4);
        let roads = crate::roadnet::tools::copy_in_steps(e);
        let ground = {
            let b = e.frame_body;
            let (data, site, stamps) = (e.cosmos.bodies[b].data.clone(), e.sites[b], e.body_stamps[b].clone());
            move |x: f32, z: f32| data.height_dir(site.dir(x as f64, z as f64), &stamps)
        };
        e.population.parts.note("pavements: copies", t);
        let (tx, rx) = std::sync::mpsc::channel();
        let work = move || {
            let t = std::time::Instant::now();
            // (before it steps back: a thread that rarely has its turn must not hold the roads, the frame wants them)
            let real = if own_roads { None } else { roads() };
            crate::robust::step_back();
            let sites = crate::architect::agent::stored_buildings(None);
            let by: HashMap<(&str, usize), &crate::architect::settlement::Site> = sites.iter().map(|(p, s)| ((p.as_str(), s.id), s)).collect();
            for p in places.iter_mut() {
                p.mask = 0;
                p.mask = p.offer_bits();
                if let Some(s) = by.get(&(p.plan.as_str(), p.building)) {
                    p.centre = s.centre;
                    p.size = s.size;
                    p.angle = s.angle_deg.to_radians();
                }
            }
            let mut solids: Vec<Solid> = sites.iter().filter(|(_, s)| !open_form(&s.form)).map(|(_, s)| Solid::new(s.centre, s.size, s.angle_deg.to_radians())).collect();
            let plans: std::collections::BTreeSet<&String> = sites.iter().map(|(p, _)| p).collect();
            let mut inputs = vec![];
            let mut posts: Vec<(P2, f32)> = vec![];
            let mut config = None;
            for name in plans {
                crate::architect::agent::with_plan(name, |plan| {
                    for f in &plan.features {
                        match f.kind.as_str() {
                            "street_light" | "lamp" | "lantern" | "torch" => posts.push(([f.pos[0], f.pos[2]], 0.35)),
                            "hydrant" | "standpipe" | "pump" => posts.push(([f.pos[0], f.pos[2]], 0.25)),
                            _ => {}
                        }
                        let s = match f.kind.as_str() {
                            "fountain" | "statue" | "market_stall" | "market_cross" | "well" | "fire_pit" => f.size,
                            _ => continue,
                        };
                        solids.push(Solid::new([f.pos[0], f.pos[2]], [s[0].clamp(0.5, 12.0), s[2].clamp(0.5, 12.0)], f.yaw_deg.to_radians()));
                    }
                    if own_roads {
                        let (r, _, c) = crate::roadnet::tools::from_settlement(plan, name);
                        inputs.extend(r);
                        config.get_or_insert_with(|| c.clone()).allow(&c);
                    }
                });
            }
            let doors: Vec<_> = {
                use rayon::prelude::*;
                crate::engine::side_pool().install(|| sites.par_iter().filter(|(_, s)| !open_form(&s.form)).map(|(_, s)| crate::architect::draw::front_steps(s, &ground)).collect())
            };
            let roads = real.or_else(|| (!inputs.is_empty()).then(|| RoadNetwork::from_inputs(&inputs, config.unwrap_or_default(), &|_, _| 0.0).0));
            let steps = doors.into_iter().flat_map(|s| s.boxes()).map(|(c, size, angle, top)| Step { at: Solid::new(c, size, angle), top }).collect();
            posts.extend(roads.iter().flat_map(|n| n.signal_heads()).map(|(_, _, p, _, _)| ([p.x, p.z], 0.2)));
            let net = WalkNet::build(roads.as_ref(), solids, steps).with_posts(posts);
            let fronts: Vec<P2> = places.iter().map(|p| front_of(&net, p)).collect();
            let by_front = fronts.iter().enumerate().map(|(i, f)| (quant(*f), i)).collect();
            let stand = places.iter().map(|p| (p.centre, p.size, p.angle, p.mask)).collect();
            let _ = tx.send(Built { by_front, stand, sig, net, fronts, own_roads, ms: t.elapsed().as_secs_f32() * 1000.0 });
        };
        let t = std::time::Instant::now();
        if std::thread::Builder::new().name("pavements".into()).spawn(work).is_ok() {
            e.population.town.job = Some(rx);
        }
        e.population.parts.note("pavements: thread", t);
    }

    /// For tools: have the pavements ready now (waits for the build at most a few seconds).
    pub fn ready(e: &mut Engine) {
        for _ in 0..400 {
            e.population.town.checked = f64::MIN;
            Town::refresh(e);
            if e.population.town.net.is_some() && e.population.town.job.is_none() && e.population.town.copied.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    pub fn place_at(&self, p: P2) -> Option<usize> {
        self.by_front.get(&quant(p)).copied()
    }

    /// The walk from one spot to another. At the front of a place it begins at the door if they come `out` of it, and ends
    /// there if they go `in`: whoever only looks round there stays off the steps. `fresh` counts the routes that had to be
    /// planned.
    pub fn route(&mut self, places: &[Place], from: P2, to: P2, doors: [bool; 2], fresh: &mut usize) -> Option<Arc<Path>> {
        let net = self.net.clone()?;
        let ask = self.ask(places, from, to, doors);
        if let Some(p) = self.routes.get(&ask.0) {
            return Some(p.clone());
        }
        *fresh += 1;
        let p = Arc::new(walk(&net, &ask));
        self.keep(ask.0, p.clone());
        Some(p)
    }

    /// The same if it is known; else it is worked out on another thread and known a moment later.
    pub fn route_later(&mut self, places: &[Place], from: P2, to: P2, doors: [bool; 2]) -> Option<Arc<Path>> {
        let ask = self.ask(places, from, to, doors);
        if let Some(p) = self.routes.get(&ask.0) {
            return Some(p.clone());
        }
        if self.asked.len() < 256 && !self.out.contains(&ask.0) {
            self.asked.push(ask);
        }
        None
    }

    fn ask(&self, places: &[Place], from: P2, to: P2, [out, into]: [bool; 2]) -> Ask {
        let (a, b) = (quant(from), quant(to));
        let door = |p: P2| self.place_at(p).map(|i| places[i].door).filter(|d| super::genesis::d2(*d, p) < 16.0);
        let (first, last) = (door(from).filter(|_| out), door(to).filter(|_| into));
        (([a.0, a.1, b.0, b.1], [first.is_some(), last.is_some()]), from, to, first, last)
    }

    fn keep(&mut self, key: Key, p: Arc<Path>) {
        if self.routes.len() > 8192 {
            self.routes.clear();
        }
        self.routes.insert(key, p);
    }

    /// Take the routes that have been worked out.
    pub fn collect(&mut self) {
        match self.planned.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(l)) => l.into_iter().for_each(|(k, p)| self.keep(k, Arc::new(p))),
            Some(Err(TryRecvError::Empty)) | None => return,
            Some(Err(_)) => {}
        }
        self.planned = None;
        self.out.clear();
    }

    /// Have the routes asked for worked out.
    pub fn send(&mut self) {
        let Some(net) = self.net.clone().filter(|_| self.planned.is_none() && !self.asked.is_empty()) else { return };
        let list = std::mem::take(&mut self.asked);
        self.out = list.iter().map(|a| a.0).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        self.planned = Some(rx);
        crate::engine::side_pool().spawn(move || {
            let _ = tx.send(list.iter().map(|a| (a.0, walk(&net, a))).collect());
        });
    }
}

/// What the lights say to people on foot (always "look for yourself" without the engine's road network).
pub fn signal(n: Option<&RoadNetwork>, own: bool, id: CrossingId, t: f64) -> crate::roadnet::signals::WalkState {
    match n {
        Some(n) if own => n.crossing_state(id, t),
        _ => crate::roadnet::signals::WalkState::Uncontrolled,
    }
}

#[cfg(test)]
mod moved_tests {
    use super::*;
    use crate::population::model::{Activity, Trip};

    #[test]
    fn only_who_goes_in_walks_up_to_the_door() {
        let place = |x: f32| Place { door: [x, 0.0], front: Some([x, 2.0]), ..Default::default() };
        let places = [place(0.0), place(60.0)];
        let by_front = places.iter().enumerate().map(|(i, p)| (quant(p.front()), i)).collect();
        let mut t = Town { net: Some(Arc::new(WalkNet::build(None, vec![], vec![]))), by_front, ..Default::default() };
        let ends = |t: &mut Town, doors| {
            let p = t.route(&places, places[0].front(), places[1].front(), doors, &mut 0).unwrap();
            [p.pts[0][1], p.pts[p.pts.len() - 1][1]]
        };
        assert_eq!(ends(&mut t, [true, true]), [0.0, 0.0]);
        assert_eq!(ends(&mut t, [true, false]), [0.0, 2.0], "out for a walk: no further than the front");
        assert_eq!(ends(&mut t, [false, true]), [2.0, 0.0]);
        assert_eq!(ends(&mut t, [false, false]), [2.0, 2.0]);
        assert_eq!(ends(&mut t, [true, true]), [0.0, 0.0], "known by now, and still the right one");
    }

    #[test]
    fn people_hear_a_few_at_a_time_that_the_steps_moved() {
        let mut st = super::super::PopState::default();
        let place = |x: f32| Place { plan: "t".into(), door: [x, 0.0], front: Some([x, 2.0]), ..Default::default() };
        st.places = (0..4).map(|k| place(k as f32 * 20.0)).collect();
        st.places[0].households = 6;
        let one = super::super::genesis::populate(&st.places, &super::super::genesis::GenOptions { seed: 4, max: 1, first_id: 1, incomers: 0 }).remove(0);
        for id in 0..10u32 {
            let at = id as usize % 4;
            // (the last one has already left for where the step is now)
            let to = if id == 9 { [at as f32 * 20.0, 5.0] } else { st.places[at].front() };
            let trip = Trip { from: [0.0, 9.0], to, start: 1.0, arrive: 2.0, by_car: false, hurry: false };
            st.residents.push(super::super::model::Resident { id, at: Some(at), activity: Activity::Eat, trip: Some(trip), ..one.clone() });
        }
        let old: Vec<P2> = st.places.iter().map(|p| p.front()).collect();
        for p in st.places.iter_mut() {
            p.front = Some([p.door[0], 5.0]);
        }
        st.town.moved = Some((old, 0));
        let right = |st: &super::super::PopState| st.residents.iter().filter(|r| r.trip.as_ref().is_some_and(|t| t.to[1] == 5.0)).count();
        tell(&mut st, 4);
        assert_eq!(right(&st), 5, "four, and the one who knew");
        assert!(st.town.moved.is_some());
        tell(&mut st, 4);
        tell(&mut st, 4);
        assert_eq!(right(&st), 10);
        assert!(st.town.moved.is_none(), "all have heard");
        // a town went away meanwhile: nobody is sent to a door that is another's now
        st.town.moved = Some((vec![[0.0, 5.0]; 9], 0));
        tell(&mut st, 100);
        assert!(st.town.moved.is_none() && right(&st) == 10);
    }
}
