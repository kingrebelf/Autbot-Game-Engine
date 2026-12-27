//! Puts a network together: lays each link over the land in order of importance, joins roads where they meet, carries
//! them over and under each other where one of them allows no crossings, and fills in the other ways, the survey
//! grid and the lanes.

use super::align::{self, End, Hold, ProfileRules};
use super::graph::{self, Exit, Link, Place};
use super::route::{route, Obstacles, Tiles};
use super::{Kind, Rules};
use crate::architect::epoch;
use crate::architect::geom::{self, Rng};
use crate::architect::terrain::Ground;
use glam::{Vec2, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::rc::Rc;

/// The kind that takes streams of trucks to and from ports, airports and works.
const TRUCKS: &str = "truck_road";
/// Room a road needs over another: a lorry, and the deck.
pub const CLEAR_M: f32 = 6.4;

/// What one end of a road does.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Meets {
    /// ends in the open
    #[default]
    Nothing,
    /// a street of a town
    Town,
    /// side road onto another road of the network
    Side(usize),
    /// runs on as another road
    On(usize),
    /// a slip road beside a motorway
    Slip(usize),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Crossing {
    pub at_m: f32,
    pub other: usize,
    pub other_at_m: f32,
    /// this road is the upper one
    pub over: bool,
}

/// A finished road between two junctions.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Way {
    pub id: usize,
    pub kind: String,
    pub name: String,
    pub between: [String; 2],
    /// main | other | grid | lane | slip | approach
    pub role: String,
    pub surface: String,
    /// 0 = new, 1 = broken up
    pub wear: f32,
    pub width_m: f32,
    pub oneway: bool,
    pub traffic: f32,
    pub freight: f32,
    pub length_m: f32,
    /// centreline [x, y, z], evenly spaced; y is the finished surface
    pub points: Vec<[f32; 3]>,
    /// cross slope at each point, positive with the right-hand edge low
    pub bank: Vec<f32>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub ground: Vec<f32>,
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub water: Vec<f32>,
    /// [from_m, to_m] on bridges
    pub bridges: Vec<[f32; 2]>,
    pub meets: [Meets; 2],
    /// how much of each end lies on the road it joins
    pub trim: [f32; 2],
    /// width it narrows or widens to at each end (0 = its own)
    pub taper: [f32; 2],
    pub crossings: Vec<Crossing>,
    /// stretches where another road opens: [from_m, to_m, side (-1 left, 1 right)]
    pub openings: Vec<[f32; 3]>,
    pub steepest_pct: f32,
    pub tightest_m: f32,
    /// a railway's: stretches of its bridges where no pier may stand, for what passes below: [from_m, to_m]
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clear: Vec<[f32; 2]>,
}

impl Way {
    /// As the architect's roads are, to be held against a town's.
    pub fn as_road(&self) -> crate::architect::roads::Road {
        crate::architect::roads::Road {
            id: self.id,
            class: self.kind.clone(),
            label: self.name.clone(),
            width_m: self.width_m,
            length_m: self.length_m,
            points: self.points.clone(),
            structures: self.bridges.iter().map(|b| crate::architect::roads::Structure { kind: "bridge".into(), from_m: b[0], to_m: b[1], ..Default::default() }).collect(),
            role: crate::architect::clash::NETWORK.into(),
            ..Default::default()
        }
    }
    pub fn xz(&self) -> Vec<Vec2> {
        self.points.iter().map(|p| Vec2::new(p[0], p[2])).collect()
    }
    pub fn ds(&self) -> f32 {
        self.length_m / (self.points.len() - 1).max(1) as f32
    }
    /// Place, direction, height and bank at a distance along it.
    pub fn at(&self, s: f32) -> (Vec2, Vec2, f32, f32) {
        let n = self.points.len();
        let f = (s / self.ds().max(1e-3)).clamp(0.0, (n - 1) as f32);
        let i = (f as usize).min(n - 2);
        let t = f - i as f32;
        let p = |i: usize| Vec2::new(self.points[i][0], self.points[i][2]);
        let tan = |i: usize| (p((i + 1).min(n - 1)) - p(i.saturating_sub(1))).normalize_or(Vec2::X);
        (p(i).lerp(p(i + 1), t), tan(i).lerp(tan(i + 1), t).normalize_or(Vec2::X), self.points[i][1] + (self.points[i + 1][1] - self.points[i][1]) * t, self.bank[i] + (self.bank[i + 1] - self.bank[i]) * t)
    }
    /// How far the surface lies from its centre height at an offset across (right positive).
    pub fn fall(bank: f32, off: f32) -> f32 {
        let crown = 0.02 * (1.0 - (bank.abs() / 0.02).min(1.0));
        -bank * off - crown * off.abs()
    }
    pub fn surface_y(&self, s: f32, off: f32) -> f32 {
        let (_, _, y, b) = self.at(s);
        y + Way::fall(b, off)
    }
    /// The plane of the road at a point on or beside it, and how far beyond its edge that is (negative on the road).
    pub fn beside(&self, xz: &[Vec2], q: Vec2) -> (f32, f32) {
        let (_, s) = geom::dist_point_poly(q, xz);
        let (p, t, y, b) = self.at(s);
        let (off, h) = ((q - p).dot(right(t)), self.half(s));
        let edge = Way::fall(b, off.clamp(-h, h));
        let past = off.abs() - h;
        (y + edge + if past > 0.0 { past * (edge / h).clamp(-0.04, 0.04) } else { 0.0 }, past)
    }
    /// How far to each side of a crossing its edges stay within `gap` of the edge of the road it crosses.
    fn span_over(&self, s: f32, o: &Way, gap: f32) -> [f32; 2] {
        let xz = o.xz();
        [-1.0f32, 1.0].map(|dir| {
            let mut d = 4.0;
            while d < 160.0 {
                let at = s + dir * d;
                let (p, t, _, _) = self.at(at);
                let h = self.half(at);
                let clear = [-h, 0.0, h].iter().all(|e| {
                    let (d, os) = geom::dist_point_poly(p + right(t) * *e, &xz);
                    d - o.half(os) > gap
                });
                if clear || at < 0.0 || at > self.length_m {
                    break;
                }
                d += 2.0;
            }
            (s + dir * d).clamp(0.0, self.length_m)
        })
    }
    /// Over how much of each end it narrows or widens.
    pub fn ease(&self) -> [f32; 2] {
        self.taper.map(|t| if t > 0.0 && (t - self.width_m).abs() > 0.1 { 70.0f32.min(self.length_m * 0.4) } else { 0.0 })
    }
    /// Half its width at a distance along it.
    pub fn half(&self, s: f32) -> f32 {
        let mut w = self.width_m;
        for (e, t) in self.taper.iter().enumerate() {
            let d = if e == 0 { s } else { self.length_m - s };
            let run = 70.0f32.min(self.length_m * 0.4);
            if *t > 0.0 && d < run {
                let k = (d / run).max(0.0);
                let k = k * k * (3.0 - 2.0 * k);
                w = t + (w - t) * k;
            }
        }
        w * 0.5
    }
    pub fn on_bridge(&self, s: f32) -> bool {
        self.bridges.iter().any(|b| s >= b[0] && s <= b[1])
    }
    fn bounds(&self) -> (Vec2, Vec2) {
        super::super::junctions::bounds(&self.xz())
    }
}

/// How the network was asked for.
#[derive(Clone, Debug)]
pub struct Options {
    pub seed: u64,
    /// build every main link as this kind
    pub kind: Option<String>,
    /// mixed | winding | grid | direct
    pub style: String,
    /// ways between two joined places, 1 to 4 (None: by the era)
    pub ways: Option<usize>,
    pub surface: Option<String>,
    pub max_km: f32,
    pub left_hand: bool,
    pub web: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { seed: 1, kind: None, style: "mixed".into(), ways: None, surface: None, max_km: 150.0, left_hand: false, web: true }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Network {
    pub places: Vec<Place>,
    pub links: Vec<Link>,
    pub ways: Vec<Way>,
    /// where slip roads join a motorway to another road: [x, z]
    pub interchanges: Vec<[f32; 2]>,
    pub notes: Vec<String>,
    /// what it was planned by
    #[serde(skip_serializing_if = "crate::architect::brief")]
    pub rules: Rules,
    /// this is a railway: its ways follow each other from end to end, station, line, station
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rail: Option<crate::architect::railways::Rail>,
}

impl Network {
    /// The era a road's signs and poles are of: that of the older of the two places it joins (a lane that joins none
    /// goes by the nearest place), never later than the network's own.
    pub fn period<'a>(&'a self, w: &Way, era: &'a str) -> &'a str {
        let mut near: Vec<&Place> = self.places.iter().filter(|p| w.between.contains(&p.name)).collect();
        if near.is_empty() && !w.points.is_empty() {
            let m = w.at(w.length_m * 0.5).0;
            let gap = |p: &Place| p.p().distance(m) - p.radius_m;
            near.extend(self.places.iter().min_by(|a, b| gap(a).total_cmp(&gap(b))));
        }
        near.iter().map(|p| p.era.as_str()).filter(|e| !e.is_empty()).chain([era]).min_by_key(|e| epoch::year_in(e)).unwrap_or(era)
    }

    pub fn km(&self) -> f32 {
        self.ways.iter().map(|w| w.length_m).sum::<f32>() / 1000.0
    }
}

/// An end of a road about to be laid.
#[derive(Clone, Copy, Debug)]
struct Term {
    p: Vec2,
    /// into the road
    dir: Option<Vec2>,
    y: Option<f32>,
    slope: Option<f32>,
    meets: Meets,
    taper: f32,
    straight: f32,
}

impl Term {
    fn open(p: Vec2) -> Term {
        Term { p, dir: None, y: None, slope: None, meets: Meets::Nothing, taper: 0.0, straight: 0.0 }
    }
}

pub struct Planner<'a> {
    g: &'a dyn Ground,
    tiles: Rc<Tiles<'a>>,
    r: &'a Rules,
    o: &'a Options,
    rng: Rng,
    pub net: Network,
    ob: Obstacles,
    /// exits in use, per place
    used: Vec<Vec<bool>>,
    region: String,
    /// a railway is being laid: the roads are there already and stay as they are
    rail: bool,
}

fn right(t: Vec2) -> Vec2 {
    Vec2::new(-t.y, t.x)
}

/// A level stretch of railway through a station: its middle, the way it runs, its rail level and half its length.
#[derive(Clone, Copy, Debug)]
pub struct Halt {
    pub p: Vec2,
    pub dir: Vec2,
    pub y: f32,
    pub half: f32,
}

/// A railway from station to station, laid over and under the roads there are. Returns its ways in order, station,
/// line, station; or which leg could not be laid, and why. `tiles`: the land at 14 m, kept from one try to the next.
pub fn railway<'a>(g: &'a dyn Ground, tiles: &Rc<Tiles<'a>>, roads: &[Way], kind: &Kind, r: &Rules, shut: &[(Vec2, f32)], halts: &[Halt], seed: u64) -> Result<Vec<Way>, (usize, String)> {
    let span = halts.windows(2).map(|w| w[0].p.distance(w[1].p)).fold(0.0, f32::max);
    let o = Options::default();
    let mut net = Network { rules: r.clone(), ..Default::default() };
    net.rules.kinds.insert("railway".into(), kind.clone());
    let rules = net.rules.clone();
    net.ways = roads.iter().enumerate().map(|(i, w)| Way { id: i, crossings: vec![], openings: vec![], ..w.clone() }).collect();
    let apart = roads.iter().filter(|w| w.width_m > 6.5).map(|w| (w.xz(), 45.0, 0.8)).collect();
    let mut pl = Planner { g, tiles: if span > 40_000.0 { Rc::new(Tiles::new(g, 24.0)) } else { tiles.clone() }, r: &rules, o: &o, rng: Rng::new(seed), net, ob: Obstacles { shut: shut.to_vec(), apart, seed, ..Default::default() }, used: vec![], region: String::new(), rail: true };
    let proto = Way { kind: "railway".into(), role: "rail".into(), surface: "railway".into(), width_m: kind.width(), ..Default::default() };
    // (the search may not turn on the spot; the line itself has bends as wide as `hairpin_m`)
    let search = Kind { hairpin_m: 0.0, ..kind.clone() };
    let mut out: Vec<Way> = vec![];
    for (i, h) in halts.iter().enumerate() {
        if i > 0 {
            let a = &halts[i - 1];
            let end = |p: Vec2, dir: Vec2, y: f32| Term { dir: Some(dir), y: Some(y), slope: Some(0.0), straight: 20.0, ..Term::open(p) };
            let (ta, tb) = (end(a.p + a.dir * a.half, a.dir, a.y), end(h.p - h.dir * h.half, -h.dir, h.y));
            let (path, _) = route(g, &pl.tiles, &search, ta.p, tb.p, ta.dir, tb.dir, &pl.ob).ok_or((i - 1, "no way over the land".to_string()))?;
            let id = pl.build(kind, &proto, &path, ta, tb).map_err(|e| (i - 1, e))?;
            let mut w = pl.net.ways[id[0]].clone();
            w.clear = w.crossings.iter().filter(|c| c.over).map(|c| w.span_over(c.at_m, &pl.net.ways[c.other], 1.6)).collect();
            w.crossings.clear();
            out.push(w);
        }
        let n = (h.half / 5.0).round().max(2.0) as usize * 2;
        let pts: Vec<Vec2> = (0..=n).map(|k| h.p + h.dir * h.half * (k as f32 / n as f32 * 2.0 - 1.0)).collect();
        let (ground, water) = pts.iter().map(|p| g.height_water(p.x, p.y)).unzip();
        out.push(Way { length_m: h.half * 2.0, points: pts.iter().map(|p| [p.x, h.y, p.y]).collect(), bank: vec![0.0; n + 1], ground, water, tightest_m: 9999.0, role: "station".into(), ..proto.clone() });
    }
    for (i, w) in out.iter_mut().enumerate() {
        w.id = i;
        w.bank.fill(0.0);
    }
    Ok(out)
}

/// Lay out everything between these places.
pub fn plan(g: &dyn Ground, places: Vec<Place>, r: &Rules, o: &Options, region: &str) -> Network {
    let mut span = 0.0f32;
    for a in &places {
        for b in &places {
            span = span.max(a.p().distance(b.p()));
        }
    }
    let cell = if span > 60_000.0 { 24.0 } else { 14.0 };
    let mut ob = Obstacles { seed: o.seed, ..Default::default() };
    for p in &places {
        if !p.parts.is_empty() {
            ob.shut.extend(p.parts.iter().map(|c| (Vec2::new(c[0], c[1]), c[2] * 1.02)));
        } else if p.radius_m > 0.0 {
            ob.shut.push((p.p(), p.radius_m * 1.02));
        }
        ob.barred.extend(p.keep_clear.iter().map(|c| (Vec2::new(c[0], c[1]), c[2] + 15.0)));
    }
    let used = places.iter().map(|p| vec![false; p.exits.len()]).collect();
    let mut pl = Planner { g, tiles: Rc::new(Tiles::new(g, cell)), r, o, rng: Rng::new(o.seed).derive(0x4149), net: Network { places, rules: r.clone(), ..Default::default() }, ob, used, region: region.to_string(), rail: false };
    pl.links();
    let links = pl.net.links.clone();
    // the busiest first: lesser roads fit round them. A place's own gates for trucks before that place's others
    let t0 = std::time::Instant::now();
    let lap = |s: &str| log::debug!("highways: {s} by {:?}", t0.elapsed());
    for l in &links {
        pl.main_way(l);
    }
    lap("main roads");
    for l in &links {
        pl.other_ways(l);
    }
    lap("other ways");
    if o.style == "grid" || (o.style == "mixed" && r.grid > 0.0) {
        pl.survey_grid();
    }
    lap("grid");
    if o.web && r.web > 0.0 && o.style != "direct" {
        pl.lanes();
    }
    lap("lanes");
    pl.finish();
    pl.net
}

impl Planner<'_> {
    fn links(&mut self) {
        let pos: Vec<Vec2> = self.net.places.iter().map(|p| p.p()).collect();
        let cand = graph::proximity(&pos, self.r.network.beta, self.r.network.nearest);
        let k = self.r.kind(self.r.built_as(2000.0));
        let ob = Obstacles { shut: vec![], barred: vec![], ..self.ob.clone() };
        let mut links = vec![];
        let mut cost = vec![];
        for (a, b) in cand {
            // what the way costs, on a grid coarse enough to be quick
            let d = pos[a].distance(pos[b]);
            let quick = Tiles::new(self.g, (d / 90.0).clamp(14.0, 400.0));
            let c = route(self.g, &quick, &Kind { smooth_m: 0.0, hairpin_m: 0.0, wander: 0.0, ..k.clone() }, pos[a], pos[b], None, None, &ob);
            let far_water = c.as_ref().map(|(p, _)| self.widest_water(p)).unwrap_or(f32::MAX);
            if far_water > 1500.0 {
                self.net.notes.push(format!("{} and {} lie across {} of water: no road (a ferry would serve them)", self.net.places[a].name, self.net.places[b].name, if far_water == f32::MAX { "too much".to_string() } else { format!("{:.1} km", far_water / 1000.0) }));
                continue;
            }
            links.push(Link { a, b, length_m: d, ..Default::default() });
            cost.push(c.unwrap().1);
        }
        self.net.links = graph::load(&self.net.places, &links, &cost, self.r);
        if let Some(k) = &self.o.kind {
            for l in &mut self.net.links {
                l.kind = k.clone();
            }
        }
    }

    fn widest_water(&self, p: &[Vec2]) -> f32 {
        let (mut run, mut most) = (0.0f32, 0.0f32);
        for q in geom::resample(p, 60.0) {
            let (h, w) = self.g.height_water(q.x, q.y);
            run = if h < w { run + 60.0 } else { 0.0 };
            most = most.max(run);
        }
        most
    }

    fn is_separated(&self, w: usize) -> bool {
        self.r.kind(&self.net.ways[w].kind).separated && self.net.ways[w].role != "approach"
    }

    // ------------------------------------------------------------------ ends

    /// The way out of a place towards `to`. Where a road already leaves by the same exit the new one branches off it.
    fn way_out(&mut self, place: usize, to: Vec2, freight: bool) -> Term {
        let t = self.exit_for(place, to, freight);
        if matches!(t.meets, Meets::Side(_) | Meets::On(_)) {
            return t;
        }
        let near = |q: [f32; 3]| Vec2::new(q[0], q[2]).distance(t.p) < 40.0;
        for w in &self.net.ways {
            if w.role == "slip" || w.length_m < 180.0 || self.is_separated(w.id) {
                continue;
            }
            let s = if near(w.points[0]) {
                75.0
            } else if near(*w.points.last().unwrap()) {
                w.length_m - 75.0
            } else {
                continue;
            };
            if let Some(t) = self.side_of(w.id, s, to) {
                return t;
            }
        }
        t
    }

    fn exit_for(&mut self, place: usize, to: Vec2, freight: bool) -> Term {
        let pl = &self.net.places[place];
        let want = (to - pl.p()).normalize_or(Vec2::X);
        // a way out that leads into another part of the same city is none
        let boxed = |e: &Exit| {
            let a = Vec2::from(e.p);
            let b = a + (to - a).clamp_length_max(6000.0);
            pl.parts.iter().filter(|c| c[2] > 100.0).any(|c| {
                let q = Vec2::new(c[0], c[1]);
                q.distance(a) > c[2] && q.distance(to) > c[2] && geom::dist_point_seg(q, a, b).0 < c[2] * 0.9
            })
        };
        let best = pl
            .exits
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut s = Vec2::from(e.dir).normalize_or_zero().dot(want) + 0.5 * (Vec2::from(e.p) - pl.p()).normalize_or_zero().dot(want);
                if self.used[place][i] {
                    s -= 0.9;
                }
                if boxed(e) {
                    s -= 1.6;
                }
                if freight && e.freight > 0.0 {
                    s += 1.5;
                }
                (i, s)
            })
            .max_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((i, _)) = best {
            self.used[place][i] = true;
            let e: Exit = pl.exits[i].clone();
            return Term { p: e.p.into(), dir: Some(Vec2::from(e.dir)), y: e.y, slope: None, meets: Meets::Town, taper: e.width_m, straight: 6.0 };
        }
        if pl.radius_m > 0.0 {
            return Term { dir: Some(want), straight: 20.0, ..Term::open(pl.p() + want * pl.radius_m) };
        }
        // a bare crossroads: onto a road that is already there
        let p = pl.p();
        if let Some(t) = self.run_on(p, want) {
            return t;
        }
        self.onto(p, to, 80.0, None).unwrap_or(Term::open(p))
    }

    /// The one road that ends at `p` runs on through it, for a road that leaves more or less the way it was going.
    fn run_on(&self, p: Vec2, want: Vec2) -> Option<Term> {
        let mut ends = self.net.ways.iter().flat_map(|w| [(w, 0), (w, 1)]).filter(|(w, e)| {
            let q = w.points[if *e == 0 { 0 } else { w.points.len() - 1 }];
            Vec2::new(q[0], q[2]).distance(p) < 2.0
        });
        let (w, e) = ends.next()?;
        if ends.next().is_some() || w.meets[e] != Meets::Nothing || self.is_separated(w.id) {
            return None;
        }
        let (q, d, y, _) = w.at(if e == 0 { 0.0 } else { w.length_m });
        let d = if e == 0 { -d } else { d };
        let n = w.points.len();
        let (a, b) = if e == 0 { (0, 1) } else { (n - 1, n - 2) };
        let slope = (w.points[a][1] - w.points[b][1]) / w.ds();
        (d.dot(want) > 0.2).then(|| Term { p: q, dir: Some(d), y: Some(y), slope: Some(slope), meets: Meets::On(w.id), taper: w.width_m, straight: 15.0 })
    }

    /// Roads that run on as others are told so at both ends.
    fn close_ends(&mut self) {
        for i in 0..self.net.ways.len() {
            for e in 0..2 {
                let w = &self.net.ways[i];
                let Meets::On(o) = w.meets[e] else { continue };
                let at = |w: &Way, e: usize| Vec3::from(w.points[if e == 0 { 0 } else { w.points.len() - 1 }]);
                let p = at(w, e);
                for f in 0..2 {
                    let other = &self.net.ways[o];
                    if o != i && other.meets[f] == Meets::Nothing && at(other, f).distance(p) < 2.0 {
                        self.net.ways[o].meets[f] = Meets::On(i);
                    }
                }
            }
        }
    }

    /// A junction on the road nearest to `p` within `reach`, for a road that comes from (or goes to) `from`.
    fn onto(&self, p: Vec2, from: Vec2, reach: f32, only: Option<usize>) -> Option<Term> {
        let mut best: Option<(f32, usize, f32)> = None;
        for w in &self.net.ways {
            if only.is_some_and(|o| o != w.id) || w.role == "slip" || self.is_separated(w.id) || w.length_m < 40.0 {
                continue;
            }
            let (d, s) = geom::dist_point_poly(p, &w.xz());
            if d < reach && best.is_none_or(|b| d < b.0) {
                best = Some((d, w.id, s));
            }
        }
        let (_, id, s) = best?;
        self.side_of(id, s, from)
    }

    /// A side-road junction on way `id` near `s`, on the side `from` lies.
    fn side_of(&self, id: usize, s: f32, from: Vec2) -> Option<Term> {
        let w = &self.net.ways[id];
        // off its bridges, its ends and other junctions
        let (q, qt, _, _) = w.at(s);
        let hand = if (from - q).dot(right(qt)) >= 0.0 { 1.0 } else { -1.0 };
        // right across from another side road the two make a crossroads
        let facing = |o: &[f32; 3], s: f32| o[2] * hand < 0.0 && o[1] - o[0] < 40.0 && (0.5 * (o[0] + o[1]) - s).abs() < 1.0;
        let ok = |s: f32| s > 25.0 && s < w.length_m - 25.0 && !w.bridges.iter().any(|b| s > b[0] - 25.0 && s < b[1] + 25.0) && !w.openings.iter().any(|o| s > o[0] - 25.0 && s < o[1] + 25.0 && !facing(o, s));
        let across = w.openings.iter().map(|o| 0.5 * (o[0] + o[1])).filter(|m| (m - s).abs() < 45.0);
        let s = across.chain((0..40).flat_map(|k| [s + k as f32 * 12.0, s - k as f32 * 12.0])).find(|s| ok(*s))?;
        let (p, t, y, b) = w.at(s);
        let n = right(t);
        let sg = if (from - p).dot(n) >= 0.0 { 1.0 } else { -1.0 };
        let fall = (Way::fall(b, sg * w.half(s)) / w.half(s)).clamp(-0.08, 0.08);
        // it need not meet at a right angle: up to 25 degrees off is as good, and saves a bend
        let to = (from - p).normalize_or(n * sg);
        let lean = (t.dot(to)).clamp(-0.42, 0.42);
        let dir = (n * sg * (1.0 - lean * lean).sqrt() + t * lean).normalize();
        Some(Term { p, dir: Some(dir), y: Some(y), slope: Some(fall), meets: Meets::Side(id), taper: 0.0, straight: w.half(s) + 9.0 })
    }

    // ------------------------------------------------------------------ laying

    fn wear(&mut self, kind: &Kind, traffic: f32) -> f32 {
        let c = self.rng.range(self.r.condition);
        // busy roads are looked after first
        let care = ((traffic / 4000.0).min(1.0) * 0.35 + (kind.rank as f32 - 3.0).max(0.0) * 0.05).min(0.45);
        if self.r.condition[0] >= 0.8 { c } else { (c * (1.0 - care)).clamp(0.0, 1.0) }
    }

    /// Lay a road along the best way from a to b. Where the way runs into other roads it joins or crosses them.
    fn lay(&mut self, kind_name: &str, role: &str, a: Term, b: Term, ob: &Obstacles, link: Option<&Link>, line: Option<Vec<Vec2>>) -> Result<Vec<usize>, String> {
        let kind = self.kind_for(kind_name, link);
        let path = match line {
            Some(l) => l,
            None => {
                // start the search past the straight out of the town or junction
                let off = |t: &Term| t.dir.map(|d| t.p + d.normalize_or_zero() * (t.straight + 25.0).min(a.p.distance(b.p) * 0.2)).unwrap_or(t.p);
                let (pa, pb) = (off(&a), off(&b));
                let (mut way, _) = route(self.g, &self.tiles, &kind, pa, pb, a.dir, b.dir, ob).ok_or("no way over the land")?;
                if pa != a.p {
                    way.insert(0, a.p);
                }
                if pb != b.p {
                    way.push(b.p);
                }
                way
            }
        };
        if geom::poly_len(&path) < 30.0 {
            return Err("too short".into());
        }
        let surface = match &self.o.surface {
            Some(s) => s.clone(),
            None => {
                let mut rng = self.rng.derive(self.net.ways.len() as u64 + 77);
                kind.pick_surface(&mut rng)
            }
        };
        let traffic = link.map(|l| l.traffic).unwrap_or(self.r.traffic.min);
        let wear = self.wear(&kind, traffic);
        let proto = Way {
            kind: kind_name.into(),
            role: role.into(),
            surface,
            wear,
            width_m: kind.width(),
            traffic,
            freight: link.map(|l| l.freight).unwrap_or(0.0),
            between: link.map(|l| [self.net.places[l.a].name.clone(), self.net.places[l.b].name.clone()]).unwrap_or_default(),
            ..Default::default()
        };
        let mut made = vec![];
        let mut last = "too short".to_string();
        for (line, ta, tb) in self.pieces(&kind, path, a, b) {
            let mark = self.net.clone_len();
            match self.build(&kind, &proto, &line, ta, tb) {
                Ok(ids) => made.extend(ids),
                Err(e) => {
                    self.net.ways.truncate(mark);
                    last = e;
                }
            }
        }
        if made.is_empty() { Err(last) } else { Ok(made) }
    }

    /// Cut a path where it runs along roads that are already there: those stretches use the old road.
    fn pieces(&self, kind: &Kind, path: Vec<Vec2>, a: Term, b: Term) -> Vec<(Vec<Vec2>, Term, Term)> {
        let step = 12.0;
        let pts = geom::resample(&path, step);
        let reach = self.r.network.merge_m;
        let n = pts.len();
        // for each point the road it runs along, if any
        let mut along: Vec<Option<(usize, f32)>> = vec![None; n];
        let (lo, hi) = super::super::junctions::bounds(&pts);
        for w in &self.net.ways {
            if self.is_separated(w.id) || w.role == "slip" {
                continue;
            }
            let (wl, wh) = w.bounds();
            if wl.x > hi.x + reach || wl.y > hi.y + reach || wh.x < lo.x - reach || wh.y < lo.y - reach {
                continue;
            }
            let xz = w.xz();
            for (i, p) in pts.iter().enumerate() {
                if p.x < wl.x - reach || p.y < wl.y - reach || p.x > wh.x + reach || p.y > wh.y + reach {
                    continue;
                }
                let (d, s) = geom::dist_point_poly(*p, &xz);
                if d < reach + (w.width_m + kind.width()) * 0.5 && along[i].is_none_or(|o| d < geom::dist_point_poly(*p, &self.net.ways[o.0].xz()).0) {
                    along[i] = Some((w.id, s));
                }
            }
        }
        let joined = |t: &Term| match t.meets {
            Meets::Side(w) | Meets::On(w) => Some(w),
            _ => None,
        };
        let mut out = vec![];
        let (mut from, mut start) = (0usize, a);
        let mut i = 0;
        while i < n {
            let Some((w, s0)) = along[i] else {
                i += 1;
                continue;
            };
            let mut j = i;
            while j + 1 < n && along[j + 1].is_some_and(|x| x.0 == w) {
                j += 1;
            }
            let s1 = along[j].unwrap().1;
            let len = (j - i) as f32 * step;
            // beside the road it starts from or ends on, or just across one: not sharing it
            let own = (i == 0 || (i as f32) * step < 90.0) && joined(&a) == Some(w) || (n - 1 - j) as f32 * step < 90.0 && joined(&b) == Some(w);
            let across = (s1 - s0).abs() < len * 0.75;
            if (own && len < 260.0) || across {
                i = j + 1;
                continue;
            }
            let head = i as f32 * step;
            // up to the road that is there
            if head > 60.0 {
                if let Some(t) = self.side_of(w, s0, pts[i.saturating_sub(8)]) {
                    let mut line = pts[from..=i].to_vec();
                    line.push(t.p);
                    if geom::poly_len(&line) > 60.0 {
                        out.push((line, start, t));
                    }
                }
            }
            // and off it again
            if (n - 1 - j) as f32 * step > 60.0 {
                match self.side_of(w, s1, pts[(j + 8).min(n - 1)]) {
                    Some(t) => {
                        from = j;
                        start = t;
                    }
                    None => return out,
                }
            } else {
                return out;
            }
            i = j + 1;
        }
        let mut line = pts[from..].to_vec();
        line[0] = start.p;
        if from == 0 {
            line[0] = a.p;
        }
        out.push((line, start, b));
        out
    }

    /// Where a line meets the roads that are there: (distance along it, way, distance along that).
    fn hits(&self, pts: &[Vec2]) -> Vec<(f32, usize, f32)> {
        let (lo, hi) = super::super::junctions::bounds(pts);
        let mut out = vec![];
        for w in &self.net.ways {
            let (wl, wh) = w.bounds();
            if wl.x > hi.x || wl.y > hi.y || wh.x < lo.x || wh.y < lo.y {
                continue;
            }
            let xz = w.xz();
            let mut s = 0.0;
            for a in pts.windows(2) {
                let l = a[0].distance(a[1]);
                let (al, ah) = (a[0].min(a[1]), a[0].max(a[1]));
                if al.x <= wh.x && al.y <= wh.y && ah.x >= wl.x && ah.y >= wl.y {
                    let mut t = 0.0;
                    for b in xz.windows(2) {
                        let m = b[0].distance(b[1]);
                        if b[0].min(b[1]).x <= ah.x && b[0].max(b[1]).x >= al.x {
                            if let Some((_, u, v)) = geom::seg_intersect(a[0], a[1], b[0], b[1]) {
                                out.push((s + u * l, w.id, t + v * m));
                            }
                        }
                        t += m;
                    }
                }
                s += l;
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0));
        out.dedup_by(|a, b| a.1 == b.1 && (a.0 - b.0).abs() < 1.0);
        out
    }

    fn build(&mut self, kind: &Kind, proto: &Way, path: &[Vec2], a: Term, b: Term) -> Result<Vec<usize>, String> {
        let slip = proto.role == "slip";
        let want = if kind.speed_kmh >= 60.0 && !slip { 10.0 } else { 5.0 };
        let floor = kind.floor_radius();
        // drivers slow down for a junction, so its approach may bend more
        let slow = |t: &Term| if matches!(t.meets, Meets::Side(_) | Meets::Town) && !slip { (kind.width() * 4.0).max(30.0) } else { 0.0 };
        let (line, eased) = align::plan_line(path, End { p: a.p, dir: a.dir, straight: a.straight, near: slow(&a) }, End { p: b.p, dir: b.dir, straight: b.straight, near: slow(&b) }, floor, kind.straight, want);
        let len = geom::poly_len(&line);
        let n = ((len / want).round() as usize).max(3);
        let pts = geom::resample(&line, len / n as f32);
        let ds = len / (pts.len() - 1) as f32;
        let tight = align::curvature(&pts).iter().skip(1).map(|k| 1.0 / k.abs().max(1e-5)).fold(9999.0, f32::min);
        if eased < 0.45 {
            return Err(format!("a bend of {tight:.0} m does not suit a {}", kind.label));
        }
        let (ground, water): (Vec<f32>, Vec<f32>) = pts.iter().map(|p| self.g.height_water(p.x, p.y)).unzip();
        let rules = ProfileRules::of(kind);
        let mut holds: Vec<(usize, Hold)> = vec![];
        for (t, i) in [(&a, 0), (&b, pts.len() - 1)] {
            if let Some(y) = t.y {
                holds.push((i, Hold::At(y)));
            }
        }
        let lead = [a.slope, b.slope.map(|s| -s)];
        // what it crosses, apart from the roads it starts from and ends on
        let joined = [a.meets, b.meets].map(|m| match m {
            Meets::Side(w) | Meets::On(w) | Meets::Slip(w) => Some(w),
            _ => None,
        });
        let hits: Vec<(f32, usize, f32)> = self.hits(&pts).into_iter().filter(|(s, w, _)| !(joined[0] == Some(*w) && *s < 40.0) && !(joined[1] == Some(*w) && *s > len - 40.0)).collect();
        // slip roads may not run into anything on their way
        if slip && !hits.is_empty() {
            return Err("no room for a slip road".into());
        }
        if hits.iter().any(|(_, w, _)| self.net.ways[*w].role == "slip") {
            return Err("runs into the slip roads of an interchange".into());
        }
        let idx = |s: f32| ((s / ds).round() as usize).min(pts.len() - 1);
        let (mut level, mut apart) = (vec![], vec![]);
        for h in &hits {
            if kind.separated || self.is_separated(h.1) { apart.push(*h) } else { level.push(*h) }
        }
        // beside the road it leaves or joins it lies in that road's plane, so neither ends in a step
        for (e, w) in joined.iter().enumerate() {
            let Some(w) = w else { continue };
            let level_for = match [a.meets, b.meets][e] {
                Meets::Side(_) => 8.0 + kind.width() * 0.4,
                Meets::Slip(_) => kind.width() * 0.5 + 3.5,
                _ => continue,
            };
            let (o, xz) = (&self.net.ways[*w], self.net.ways[*w].xz());
            for k in 1..pts.len() / 2 {
                let i = if e == 0 { k } else { pts.len() - 1 - k };
                let (y, past) = o.beside(&xz, pts[i]);
                if past > level_for {
                    break;
                }
                holds.push((i, Hold::At(y)));
            }
        }
        for (s, w, ws) in &level {
            if self.net.ways[*w].on_bridge(*ws) {
                // under a bridge that is there, or not at all
                holds.push((idx(*s), Hold::Below(self.net.ways[*w].at(*ws).2 - CLEAR_M)));
            } else {
                let (o, xz) = (&self.net.ways[*w], self.net.ways[*w].xz());
                let r = o.half(*ws) + 8.0 + kind.width() * 0.4;
                for i in idx(s - r)..=idx(s + r) {
                    holds.push((i, Hold::At(o.beside(&xz, pts[i]).0)));
                }
            }
        }
        let first = align::profile(&ground, &water, ds, &rules, true, &holds, lead).0;
        // over or under what it crosses. A line that would have to dive under one road right beside another that it
        // climbs over is laid over both
        let cross = |climb: bool| {
            let (mut holds, mut crossings) = (holds.clone(), vec![]);
            for (s, w, ws) in &apart {
                let o = &self.net.ways[*w];
                let (_, t, y, bank) = o.at(*ws);
                let i = idx(*s);
                let mine = (pts[(i + 1).min(pts.len() - 1)] - pts[i.saturating_sub(1)]).normalize_or(Vec2::X);
                let sin = t.perp_dot(mine).abs().max(0.35);
                let over = if self.rail {
                    // over the road, or under a bridge of its that leaves room
                    climb || !(o.on_bridge(*ws) && y - ground[i] > CLEAR_M && first[i] < y - 2.0)
                } else {
                    first[i] >= y - 1.5 || o.on_bridge(*ws)
                };
                let tilt = bank.abs() * o.half(*ws) + 0.2;
                let (reach, h) = if over { ((o.half(*ws) + 3.0) / sin, Hold::Above(y + CLEAR_M + tilt)) } else { ((o.half(*ws) + 1.0) / sin, Hold::Below(y - CLEAR_M - tilt)) };
                for k in idx(s - reach)..=idx(s + reach) {
                    holds.push((k, h));
                }
                crossings.push(Crossing { at_m: *s, other: *w, other_at_m: *ws, over });
            }
            let (y, steep) = align::profile(&ground, &water, ds, &rules, true, &holds, lead);
            (y, steep, crossings)
        };
        let (mut y, mut steep, mut crossings) = cross(false);
        if self.rail && steep > rules.grade * 1.6 && crossings.iter().any(|c: &Crossing| !c.over) {
            let up = cross(true);
            if up.1 < steep {
                (y, steep, crossings) = up;
            }
        }
        for c in &crossings {
            let (oy, m) = (self.net.ways[c.other].at(c.other_at_m).2, y[idx(c.at_m)]);
            if (m - oy).abs() < 5.0 {
                return Err("no room to pass over or under another road".into());
            }
        }
        for (s, w, ws) in &level {
            let (oy, m) = (self.net.ways[*w].at(*ws).2, y[idx(*s)]);
            if self.net.ways[*w].on_bridge(*ws) {
                if oy - m < 4.5 {
                    return Err("no room under a bridge".into());
                }
                crossings.push(Crossing { at_m: *s, other: *w, other_at_m: *ws, over: false });
            }
        }
        level.retain(|(_, w, ws)| !self.net.ways[*w].on_bridge(*ws));
        if steep > rules.grade * if slip { 1.9 } else { 1.6 } {
            let at = y.windows(2).enumerate().max_by(|a, b| (a.1[1] - a.1[0]).abs().total_cmp(&(b.1[1] - b.1[0]).abs())).map_or(0, |(i, _)| i);
            return Err(format!("too steep: {:.0} % where a {} takes {:.0} %, {:.0} m along it of {len:.0}", steep * 100.0, kind.label, kind.grade_pct, at as f32 * ds));
        }
        let deepest = y.iter().zip(&ground).map(|(y, g)| g - y).fold(0.0, f32::max);
        if deepest > kind.cut_m * 2.2 {
            return Err(format!("needs a cutting {deepest:.0} m deep"));
        }
        let bank = align::banking(&pts, ds, kind, [a.meets != Meets::Nothing && !slip, b.meets != Meets::Nothing && !slip]);
        let mut way = Way {
            length_m: len,
            points: pts.iter().zip(&y).map(|(p, y)| [p.x, *y, p.y]).collect(),
            bank,
            bridges: spans(&y, &ground, &water, ds, kind, &crossings),
            ground,
            water,
            meets: [a.meets, b.meets],
            taper: [a.taper, b.taper],
            crossings: crossings.clone(),
            steepest_pct: steep * 100.0,
            tightest_m: tight,
            ..proto.clone()
        };
        // level at the crossings
        for (s, _, _) in &level {
            for (i, b) in way.bank.iter_mut().enumerate() {
                *b *= (((i as f32 * ds - s).abs() - 10.0) / 30.0).clamp(0.0, 1.0);
            }
        }
        // a bridge ends clear of the road below, its verges and the foot of its own bank
        for c in crossings.iter().filter(|c| c.over) {
            let span = way.span_over(c.at_m, &self.net.ways[c.other], 8.5);
            add_span(&mut way.bridges, span);
        }
        // the roads it goes under get bridges
        for c in crossings.iter().filter(|c| !c.over && !self.rail) {
            let o = &mut self.net.ways[c.other];
            let span = o.span_over(c.other_at_m, &way, 8.5);
            add_span(&mut o.bridges, span);
            let (w, s) = (c.at_m, c.other_at_m);
            self.net.ways[c.other].crossings.push(Crossing { at_m: s, other: usize::MAX, other_at_m: w, over: true });
        }
        // cut at crossings on the level: each side ends on the road it crosses
        let mut cuts: Vec<(usize, usize)> = level.iter().map(|(s, w, _)| (idx(*s), *w)).filter(|(i, _)| *i > 3 && *i + 4 < pts.len()).collect();
        cuts.dedup_by(|a, b| a.0.abs_diff(b.0) < 4);
        let mut ids = vec![];
        let mut i0 = 0;
        let mut m0 = way.meets[0];
        cuts.push((pts.len() - 1, usize::MAX));
        for (i1, w) in cuts {
            let m1 = if w == usize::MAX { way.meets[1] } else { Meets::Side(w) };
            let part = part_of(&way, i0, i1, [m0, m1], ds);
            ids.push(self.add(part));
            i0 = i1;
            m0 = Meets::Side(w);
        }
        Ok(ids)
    }

    fn add(&mut self, mut w: Way) -> usize {
        w.id = self.net.ways.len();
        for e in 0..2 {
            let Meets::Side(o) = w.meets[e] else { continue };
            // where its own surface starts: past the edge of the road it joins
            let xz = self.net.ways[o].xz();
            let mut s = 0.0;
            while s < w.length_m * 0.45 {
                let (p, _, _, _) = w.at(if e == 0 { s } else { w.length_m - s });
                let (d, os) = geom::dist_point_poly(p, &xz);
                if d > self.net.ways[o].half(os) - 0.35 {
                    break;
                }
                s += 0.25;
            }
            w.trim[e] = s;
            let end = if e == 0 { 0.0 } else { w.length_m };
            let (p, t, _, _) = w.at(end);
            let into = if e == 0 { t } else { -t };
            let (_, os) = geom::dist_point_poly(p, &xz);
            let (_, ot, _, _) = self.net.ways[o].at(os);
            let side = right(ot).dot(into).signum();
            let r = w.width_m * 0.5 + mouth(&w);
            self.net.ways[o].openings.push([os - r - 1.0, os + r + 1.0, side]);
        }
        self.net.ways.push(w);
        self.net.ways.len() - 1
    }

    // ------------------------------------------------------------------ links

    /// A kind as a link needs it: where trucks go in numbers it climbs gently and has no hairpins.
    fn kind_for(&self, name: &str, l: Option<&Link>) -> Kind {
        let mut k = self.r.kind(name);
        if l.is_some_and(|l| l.freight >= 400.0) {
            k.grade_pct = k.grade_pct.min(5.0);
            k.hairpin_m = 0.0;
            k.speed_kmh = k.speed_kmh.max(65.0);
        }
        k
    }

    /// The best road with ordinary junctions for a link: two lanes each way where a stream of trucks needs them.
    fn unseparated(&self, l: &Link) -> String {
        if l.freight >= 2000.0 && self.r.kinds.contains_key(TRUCKS) && self.r.era.ladder.iter().any(|(_, k)| self.r.kind(k).lanes >= 4) {
            return TRUCKS.into();
        }
        self.r.era.ladder.iter().find(|(_, n)| !self.r.kind(n).separated).map(|(_, n)| n.clone()).unwrap_or_else(|| "highway".into())
    }

    fn lesser(&self, k: &str) -> Option<String> {
        if k == TRUCKS {
            return self.r.era.ladder.iter().find(|(_, n)| !self.r.kind(n).separated).map(|(_, n)| n.clone());
        }
        let i = self.r.era.ladder.iter().position(|(_, n)| n == k)?;
        self.r.era.ladder.get(i + 1).map(|(_, n)| n.clone())
    }

    fn over_budget(&self) -> bool {
        self.net.km() > self.o.max_km
    }

    fn main_way(&mut self, l: &Link) {
        if self.over_budget() {
            self.net.notes.push(format!("stopped at {:.0} km of road (max_km)", self.net.km()));
            return;
        }
        let (pa, pb) = (self.net.places[l.a].p(), self.net.places[l.b].p());
        let freight = l.freight > 0.0;
        let (a, b) = (self.way_out(l.a, pb, freight), self.way_out(l.b, pa, freight));
        let mut kind = l.kind.clone();
        let mut why = String::new();
        for _ in 0..4 {
            let mut k = self.r.kind(&kind);
            let ob = self.sharing(&a, &b);
            let res = if k.separated && a.p.distance(b.p) > 1300.0 {
                self.motorway(&kind, &a, &b, &ob, l)
            } else {
                if k.separated {
                    // too short for one
                    kind = self.unseparated(l);
                    k = self.r.kind(&kind);
                }
                let _ = k;
                self.lay(&kind, "main", a, b, &ob, Some(l), None).map(|_| ())
            };
            match res {
                Ok(()) => return,
                Err(e) => why = e,
            }
            match self.lesser(&kind) {
                Some(k) => kind = k,
                None => break,
            }
        }
        self.net.notes.push(format!("no road from {} to {}: {why}", self.net.places[l.a].name, self.net.places[l.b].name));
    }

    /// Obstacles for a road between these ends: a road that already leaves from the same exit is shared.
    fn sharing(&self, a: &Term, b: &Term) -> Obstacles {
        let mut ob = self.ob.clone();
        for w in &self.net.ways {
            if w.role == "slip" || w.points.len() < 2 {
                continue;
            }
            let xz = w.xz();
            let same = [a, b].iter().any(|t| t.meets == Meets::Town && (xz[0].distance(t.p) < 30.0 || xz[xz.len() - 1].distance(t.p) < 30.0));
            if self.is_separated(w.id) {
                ob.apart.push((xz, 160.0, 5.0));
            } else if same {
                ob.share.push(xz);
            } else {
                ob.apart.push((xz, 120.0, 1.2));
            }
        }
        ob
    }

    /// A road without crossings: ordinary roads out of the towns, the motorway between their ends.
    fn motorway(&mut self, kind: &str, a: &Term, b: &Term, ob: &Obstacles, l: &Link) -> Result<(), String> {
        let start = self.net.ways.len();
        let mut feeder = self.unseparated(l);
        self.motorway_from(kind, &feeder, a, b, ob, l)?;
        // (a port or works right before the exit is gone round by a slower road, with tighter bends)
        let across = |ways: &[Way]| {
            let own = |c: Vec2, r: f32| a.p.distance(c) < r || b.p.distance(c) < r;
            ways.iter().flat_map(|w| geom::resample(&w.xz(), 20.0)).filter(|p| ob.barred.iter().any(|(c, r)| !own(*c, *r) && p.distance(*c) < r - 15.0)).count()
        };
        let mut best = across(&self.net.ways[start..]);
        while best > 0 && let Some(next) = self.lesser(&feeder).filter(|n| self.r.kind(n).lanes > 0 && self.r.kind(n).hairpin_m == 0.0) {
            feeder = next;
            let was = self.net.ways.split_off(start);
            let n = match self.motorway_from(kind, &feeder, a, b, ob, l) {
                Ok(()) => across(&self.net.ways[start..]),
                Err(_) => usize::MAX,
            };
            if n < best {
                best = n;
            } else {
                self.net.ways.truncate(start);
                self.net.ways.extend(was);
            }
        }
        Ok(())
    }

    fn motorway_from(&mut self, kind: &str, feeder: &str, a: &Term, b: &Term, ob: &Obstacles, l: &Link) -> Result<(), String> {
        let k = self.kind_for(kind, Some(l));
        let (path, _) = route(self.g, &self.tiles, &k, a.p, b.p, a.dir, b.dir, ob).ok_or("no way over the land")?;
        let len = geom::poly_len(&path);
        let run = (len * 0.16).clamp(260.0, 520.0);
        let fw = self.r.kind(feeder).width();
        // the motorway's line first, so that the feeders can start in its direction
        let smooth = align::plan_line(&path, End { p: a.p, dir: a.dir, straight: 0.0, near: 0.0 }, End { p: b.p, dir: b.dir, straight: 0.0, near: 0.0 }, k.min_radius(), false, 20.0).0;
        let slen = geom::poly_len(&smooth);
        // (its wide bends do not follow the way round a port or works near an end: there the ordinary road goes on past that)
        let past = |from: f32, own: Vec2| {
            let across = |p: Vec2| ob.barred.iter().any(|(c, r)| p.distance(*c) < *r && own.distance(*c) > *r);
            let last = (0..=(slen * 0.4 / 20.0) as usize).map(|i| i as f32 * 20.0).filter(|d| across(geom::poly_at(&smooth, (from - d).abs()).0)).last();
            last.map_or(run, |d| run.max(d + 60.0))
        };
        let (run, run1) = (past(0.0, a.p), past(slen, b.p));
        if slen - run - run1 < 700.0 {
            return Err("no room for it beside a port or works".into());
        }
        let ((p0, t0), (p1, t1)) = (geom::poly_at(&smooth, run), geom::poly_at(&smooth, slen - run1));
        let mut mid = vec![p0];
        let own = slen - run - run1;
        let m = (own / 40.0) as usize;
        mid.extend((1..m).map(|i| geom::poly_at(&smooth, run + own * i as f32 / m as f32).0));
        mid.push(p1);
        let end = |p: Vec2, d: Vec2| Term { dir: Some(d), taper: fw, straight: 20.0, ..Term::open(p) };
        let start = self.net.ways.len();
        let main = self.lay(kind, "main", end(p0, t0), end(p1, -t1), ob, Some(l), Some(mid))?;
        let (Some(first), Some(last)) = (main.first().copied(), main.last().copied()) else { return Err("nothing laid".into()) };
        // the feeders meet it at its height and slope
        for (t, w, at_end) in [(a, first, false), (b, last, true)] {
            let way = &self.net.ways[w];
            let s = if at_end { way.length_m } else { 0.0 };
            let (p, d, y, _) = way.at(s);
            let e = if at_end { way.points.len() - 1 } else { 0 };
            let step = way.ds();
            let grade = if at_end { (way.points[e][1] - way.points[e - 1][1]) / step } else { (way.points[0][1] - way.points[1][1]) / step };
            let d = if at_end { d } else { -d };
            let far = Term { p, dir: Some(d), y: Some(y), slope: Some(grade), meets: Meets::On(w), taper: 0.0, straight: 15.0 };
            match self.lay(feeder, "approach", *t, far, &Obstacles { share: vec![], ..ob.clone() }, Some(l), None) {
                Ok(ids) => {
                    let id = *ids.last().unwrap();
                    self.net.ways[w].meets[usize::from(at_end)] = Meets::On(id);
                }
                Err(e) => {
                    self.net.ways.truncate(start);
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// The other ways between two joined places: the road the highway replaced, the pretty one, the back way.
    fn other_ways(&mut self, l: &Link) {
        let (pa, pb) = (self.net.places[l.a].p(), self.net.places[l.b].p());
        let d = pa.distance(pb);
        let mut rng = self.rng.derive((l.a * 131 + l.b) as u64);
        let top = self.net.links.first().map(|l| l.traffic).unwrap_or(1.0);
        let n = match self.o.ways {
            Some(n) => n.saturating_sub(1),
            None if d < 900.0 => 0,
            None => {
                let share = (l.traffic / top).sqrt();
                usize::from(rng.chance(self.r.era.alternates * (0.55 + 0.45 * share))) + usize::from(d > 3500.0 && rng.chance(self.r.era.alternates * 0.45 * share))
            }
        };
        let mut picks: Vec<(String, f32)> = self.r.era.other_ways.iter().map(|(k, w)| (k.clone(), *w)).collect();
        for (k, w) in &mut picks {
            if *k == l.kind {
                *w *= 0.3;
            }
            if self.o.style == "winding" && self.r.kind(k).hairpin_m > 0.0 && self.r.kind(k).lanes > 0 {
                *w *= 8.0;
            }
        }
        for i in 0..n {
            if self.over_budget() {
                return;
            }
            let Some(kind) = rng.weighted(&picks).map(|s| s.to_string()) else { return };
            for (k, w) in &mut picks {
                if *k == kind {
                    *w *= 0.15;
                }
            }
            let mut ob = self.ob.clone();
            ob.seed = self.o.seed.wrapping_add(1000 * (i as u64 + 1));
            for w in &self.net.ways {
                if w.role != "slip" {
                    let r = if self.is_separated(w.id) { 260.0 } else { (d * 0.12).clamp(120.0, 700.0) };
                    ob.apart.push((w.xz(), r, 3.0));
                }
            }
            let (a, b) = (self.second_out(l.a, pb), self.second_out(l.b, pa));
            // half of them swing wide, the way roads do that once went by a mill or over a pass
            let via = rng.chance(0.6).then(|| self.lookout(pa, pb, &mut rng)).flatten();
            let res = match via {
                Some(v) => {
                    let k = self.r.kind(&kind);
                    let first = route(self.g, &self.tiles, &k, a.p, v, a.dir, None, &ob);
                    let second = route(self.g, &self.tiles, &k, v, b.p, None, b.dir, &ob);
                    match (first, second) {
                        (Some((mut p, _)), Some((q, _))) => {
                            p.extend_from_slice(&q[1..]);
                            self.lay(&kind, "other", a, b, &ob, Some(l), Some(p))
                        }
                        _ => Err("no way over the land".into()),
                    }
                }
                None => self.lay(&kind, "other", a, b, &ob, Some(l), None),
            };
            if let Ok(ids) = res {
                for id in ids {
                    self.net.ways[id].traffic = (l.traffic * 0.15).round().max(self.r.traffic.min);
                    self.net.ways[id].freight = 0.0;
                }
            }
        }
    }

    /// A free exit, or a junction on the road that uses the best one, outside the town.
    fn second_out(&mut self, place: usize, to: Vec2) -> Term {
        let pl = &self.net.places[place];
        let want = (to - pl.p()).normalize_or(Vec2::X);
        let free = pl.exits.iter().enumerate().any(|(i, e)| !self.used[place][i] && Vec2::from(e.dir).normalize_or_zero().dot(want) > -0.35);
        if free || pl.exits.is_empty() && pl.radius_m > 0.0 {
            return self.way_out(place, to, false);
        }
        let c = pl.p();
        let r = pl.radius_m;
        self.onto(c + want * (r + 220.0), to, r + 600.0, None).unwrap_or_else(|| self.way_out(place, to, false))
    }

    /// Somewhere worth going past, off to one side of the straight way: a view, a shore, a col.
    fn lookout(&self, a: Vec2, b: Vec2, rng: &mut Rng) -> Option<Vec2> {
        let d = a.distance(b);
        let t = (b - a) / d.max(1.0);
        let mut best: Option<(f32, Vec2)> = None;
        for _ in 0..24 {
            let p = a + t * d * rng.range([0.3, 0.7]) + right(t) * d * rng.range([0.12, 0.38]) * if rng.chance(0.5) { 1.0 } else { -1.0 };
            if self.tiles.wet(p) || self.ob.shut.iter().any(|(c, r)| c.distance(p) < r + 150.0) {
                continue;
            }
            let s = self.tiles.slope(p, 60.0);
            let (h, ha) = (self.tiles.height(p), 0.5 * (self.tiles.height(a) + self.tiles.height(b)));
            let shore = (0..8).any(|k| self.tiles.wet(p + Vec2::from_angle(k as f32 * 0.785) * 160.0));
            let v = ((h - ha) / 60.0).clamp(-0.5, 1.5) + if shore { 1.2 } else { 0.0 } - (s / 0.25).powi(2) + rng.f() * 0.5;
            if best.is_none_or(|b| v > b.0) {
                best = Some((v, p));
            }
        }
        best.map(|b| b.1)
    }

    // ------------------------------------------------------------------ the country between

    /// The area the network covers: a point, whether it is inside.
    fn hull(&self) -> impl Fn(Vec2) -> bool + use<> {
        let ways: Vec<Vec<Vec2>> = self.net.ways.iter().map(|w| geom::resample(&w.xz(), 120.0)).collect();
        let reach = self.r.network.web_m * 0.8;
        move |p| ways.iter().flatten().any(|q| q.distance_squared(p) < reach * reach)
    }

    fn open_land(&self, p: Vec2, steep: f32) -> bool {
        !self.tiles.wet(p) && self.tiles.slope(p, 40.0) < steep && !self.ob.shut.iter().any(|(c, r)| c.distance(p) < r + 40.0) && !self.net.places.iter().any(|q| q.parts.iter().any(|c| Vec2::new(c[0], c[1]).distance(p) < c[2] + 500.0))
    }

    /// Section-line roads: a square survey grid where the land lets one be, broken where it does not.
    fn survey_grid(&mut self) {
        if self.net.ways.is_empty() {
            return;
        }
        let gap = self.r.grid_m.clamp(400.0, 5000.0);
        let share = if self.o.style == "grid" { 1.0 } else { self.r.grid };
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for w in &self.net.ways {
            let (a, b) = w.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        let inside = self.hull();
        let o = self.net.places[0].p() + Vec2::splat(gap * 0.5);
        let mut runs: Vec<(Vec2, Vec2)> = vec![];
        for ax in 0..2 {
            let (u, v) = if ax == 0 { (Vec2::X, Vec2::Y) } else { (Vec2::Y, Vec2::X) };
            let (l0, l1) = ((lo - o).dot(v), (hi - o).dot(v));
            for k in (l0 / gap).floor() as i32..=(l1 / gap).ceil() as i32 {
                if !self.rng.chance(0.45 + 0.55 * share) {
                    continue;
                }
                let base = o + v * (k as f32 * gap);
                let (s0, s1) = ((lo - base).dot(u), (hi - base).dot(u));
                let mut run: Option<(f32, f32)> = None;
                let mut s = s0;
                while s <= s1 + 50.0 {
                    let p = base + u * s;
                    let ok = s <= s1 && self.open_land(p, 0.12) && inside(p);
                    if ok {
                        run = Some((run.map_or(s, |r| r.0), s));
                    } else if let Some((a, b)) = run.take() {
                        runs.push((base + u * a, base + u * b));
                    }
                    s += 50.0;
                }
            }
        }
        let kind = if self.r.kinds.contains_key("county") { "county" } else { self.r.era.web.as_str() };
        let kind = kind.to_string();
        let ob = self.ob.clone();
        runs.sort_by(|a, b| b.0.distance(b.1).total_cmp(&a.0.distance(a.1)));
        // a road ends at another road, not in a field: those that reach two roads first, then those that lean on them
        for _ in 0..3 {
            let mut left = vec![];
            for (a, b) in std::mem::take(&mut runs) {
                if self.over_budget() {
                    return;
                }
                let u = (b - a).normalize();
                let at: Vec<(f32, usize)> = self.hits(&[a, b]).into_iter().filter(|h| !self.is_separated(h.1) && !matches!(self.net.ways[h.1].role.as_str(), "slip" | "approach")).map(|h| (h.0, h.1)).collect();
                let (Some(h0), Some(h1)) = (at.first(), at.last()) else {
                    left.push((a, b));
                    continue;
                };
                if h1.0 - h0.0 < gap * 0.4 {
                    left.push((a, b));
                    continue;
                }
                let (p, q) = (a + u * h0.0, a + u * h1.0);
                let (Some(ta), Some(tb)) = (self.onto(p, q, 25.0, Some(h0.1)), self.onto(q, p, 25.0, Some(h1.1))) else { continue };
                let _ = self.lay(&kind, "grid", ta, tb, &ob, None, Some(vec![ta.p, tb.p]));
            }
            runs = left;
        }
    }

    /// Lanes from farm to farm, ending on the roads that are there.
    fn lanes(&mut self) {
        if self.net.ways.is_empty() {
            return;
        }
        let gap = self.r.network.web_m / self.r.web.clamp(0.2, 1.5).sqrt();
        let inside = self.hull();
        let (mut lo, mut hi) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        for w in &self.net.ways {
            let (a, b) = w.bounds();
            lo = lo.min(a);
            hi = hi.max(b);
        }
        let mut farms: Vec<Vec2> = vec![];
        let tries = (((hi - lo).x * (hi - lo).y) / (gap * gap) * 6.0) as usize;
        for _ in 0..tries.min(3000) {
            let p = lo + (hi - lo) * Vec2::new(self.rng.f(), self.rng.f());
            if inside(p) && self.open_land(p, 0.16) && farms.iter().all(|q| q.distance(p) > gap) && self.net.ways.iter().all(|w| geom::dist_point_poly(p, &w.xz()).0 > 260.0) {
                farms.push(p);
            }
        }
        let kind = self.r.era.web.clone();
        for p in farms {
            // out to the nearest road, and on to one the other way, so that lanes run through
            let mut taken: Option<(usize, Vec2, usize)> = None;
            for round in 0..2 {
                if self.over_budget() {
                    return;
                }
                let mut best: Option<(f32, usize, f32, Vec2)> = None;
                for w in &self.net.ways {
                    if w.role == "slip" || self.is_separated(w.id) || taken.is_some_and(|t| t.0 == w.id || t.2 == w.id) {
                        continue;
                    }
                    let (d, s) = geom::dist_point_poly(p, &w.xz());
                    let q = geom::poly_at(&w.xz(), s).0;
                    let back = taken.map(|t| (t.1 - p).normalize_or_zero().dot((q - p).normalize_or_zero()).max(0.0)).unwrap_or(0.0);
                    let v = d * (1.0 + 2.0 * back);
                    if d < gap * 1.8 && back < 0.6 && best.is_none_or(|b| v < b.0) {
                        best = Some((v, w.id, s, q));
                    }
                }
                let Some((_, w, s, _)) = best else { break };
                let Some(to) = self.side_of(w, s, p) else { break };
                let from = match taken {
                    // on from the end of the first lane
                    Some((l, ..)) => {
                        let way = &self.net.ways[l];
                        let (q, d, y, _) = way.at(0.0);
                        let g = (way.points[0][1] - way.points[1][1]) / way.ds();
                        Term { p: q, dir: Some(-d), y: Some(y), slope: Some(g), meets: Meets::On(l), taper: 0.0, straight: 4.0 }
                    }
                    None => Term::open(p),
                };
                let mut ob = self.ob.clone();
                for w in &self.net.ways {
                    if w.role != "slip" {
                        ob.apart.push((w.xz(), 90.0, 1.5));
                    }
                }
                match self.lay(&kind, "lane", from, to, &ob, None, None) {
                    Ok(ids) => {
                        if round == 0 {
                            let id = ids[0];
                            if self.net.ways[id].meets[0] != Meets::Nothing {
                                break;
                            }
                            let Meets::Side(onto) = self.net.ways[id].meets[1] else { break };
                            taken = Some((id, to.p, onto));
                            if !self.rng.chance(0.75) {
                                break;
                            }
                        } else if let Some((l, ..)) = taken {
                            self.net.ways[l].meets[0] = Meets::On(ids[0]);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }

    // ------------------------------------------------------------------ interchanges and names

    fn finish(&mut self) {
        // crossings recorded on a road that went under are told who it was
        for i in 0..self.net.ways.len() {
            for c in self.net.ways[i].crossings.clone() {
                if c.over || c.other == usize::MAX {
                    continue;
                }
                let at = c.other_at_m;
                if let Some(x) = self.net.ways[c.other].crossings.iter_mut().find(|x| x.other == usize::MAX && (x.at_m - at).abs() < 0.5) {
                    x.other = i;
                    x.other_at_m = c.at_m;
                }
            }
        }
        for w in &mut self.net.ways {
            w.crossings.retain(|c| c.other != usize::MAX);
        }
        // where a road worth it crosses a motorway, slip roads
        let mut sites: Vec<(i32, usize, f32, usize, f32)> = vec![];
        for w in &self.net.ways {
            for c in &w.crossings {
                let (m, ms, x, xs) = if self.is_separated(c.other) && !self.is_separated(w.id) { (c.other, c.other_at_m, w.id, c.at_m) } else { continue };
                sites.push((-self.r.kind(&self.net.ways[x].kind).rank, m, ms, x, xs));
            }
        }
        sites.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2)));
        let mut done: Vec<Vec2> = vec![];
        for (_, m, ms, x, xs) in sites {
            let p = self.net.ways[m].at(ms).0;
            if done.iter().any(|q| q.distance(p) < self.r.network.interchange_m) {
                continue;
            }
            if self.diamond(m, ms, x, xs) {
                done.push(p);
                self.net.interchanges.push(p.into());
            }
        }
        self.close_ends();
        self.names();
    }

    /// Four slip roads between a motorway and the road that crosses it.
    fn diamond(&mut self, m: usize, ms: f32, x: usize, xs: f32) -> bool {
        let mark = self.net.ways.len();
        let kept: Vec<(usize, usize)> = [m, x].iter().map(|w| (*w, self.net.ways[*w].openings.len())).collect();
        let mut n = 0;
        let (_, mt, _, _) = self.net.ways[m].at(ms);
        let (_, xt, _, _) = self.net.ways[x].at(xs);
        for side in [1.0f32, -1.0] {
            for along in [1.0f32, -1.0] {
                // traffic beside the right-hand edge goes with the road, where people drive on the right
                let with = side * if self.o.left_hand { -1.0 } else { 1.0 };
                let off = along != with; // before the crossing it leaves, after it it joins
                let run = 290.0;
                let far = 78.0 + self.net.ways[m].half(ms);
                let s = ms + along * run;
                let (mw, xw) = (&self.net.ways[m], &self.net.ways[x]);
                if s < 60.0 || s > mw.length_m - 60.0 {
                    continue;
                }
                let toward = (right(mt) * side).dot(xt).signum();
                let q = xs + toward * far;
                if q < 25.0 || q > xw.length_m - 25.0 || xw.on_bridge(q) || mw.on_bridge(s) || mw.on_bridge(s - along * 90.0) {
                    continue;
                }
                let k = self.r.kind("ramp");
                let (p, t, y, bank) = mw.at(s);
                let edge = side * (mw.half(s) + k.width() * 0.5 - 0.6);
                let start = p + right(t) * edge;
                let y0 = y + Way::fall(bank, side * mw.half(s));
                let g = (mw.at(s - along * 10.0).2 - y) / 10.0;
                let a = Term { p: start, dir: Some(-t * along), y: Some(y0), slope: Some(g), meets: Meets::Slip(m), taper: 0.0, straight: 50.0 };
                let Some(b) = self.side_of(x, q, p) else { continue };
                if b.p.distance(self.net.ways[x].at(q).0) > 30.0 {
                    log::debug!("highways: slip road {side} {along} at {p}: junction taken");
                    continue;
                }
                // beside the motorway, then away from it, then square onto the other road
                let near = |d: f32, o: f32| {
                    let (p, t, _, _) = self.net.ways[m].at(ms + along * d);
                    p + right(t) * side * (self.net.ways[m].half(ms) + o)
                };
                let line = vec![start, near(run - 60.0, 4.0), near(run - 120.0, 10.0), near(150.0, 26.0), near(80.0, 46.0), b.p + b.dir.unwrap() * 34.0, b.p];
                let link = Link { traffic: self.net.ways[x].traffic * 0.25, ..Default::default() };
                let ob = Obstacles::default();
                let surface = self.net.ways[m].surface.clone();
                let wear = self.net.ways[m].wear;
                let kind = self.r.kind("ramp");
                let proto = Way { kind: "ramp".into(), role: "slip".into(), surface, wear, width_m: kind.width(), oneway: true, traffic: link.traffic, ..Default::default() };
                let _ = ob;
                let laid = self.build(&kind, &proto, &line, a, b);
                if let Err(e) = &laid {
                    log::debug!("highways: slip road {side} {along} at {p}: {e}");
                }
                if let Ok(ids) = laid {
                    let id = ids[0];
                    // the motorway has no rail where they run together
                    let (lo, hi) = if along > 0.0 { (s - 130.0, s + 10.0) } else { (s - 10.0, s + 130.0) };
                    self.net.ways[m].openings.push([lo, hi, side]);
                    if !off {
                        reverse(&mut self.net.ways[id]);
                    }
                    n += 1;
                }
            }
        }
        if n < 2 {
            self.net.ways.truncate(mark);
            for (w, k) in kept {
                self.net.ways[w].openings.truncate(k);
            }
            return false;
        }
        true
    }

    fn names(&mut self) {
        let pre = match self.region.as_str() {
            "north_america" => ["Interstate ", "Route ", "State Road ", "County Road "],
            "western_europe" => ["M", "A", "B", "C"],
            "mediterranean" => ["A", "SS", "SP", "SC"],
            "east_asia" => ["E", "Route ", "Prefectural Route ", "Local Route "],
            "latin_america" => ["Autopista ", "Ruta ", "Ruta Provincial ", "Camino "],
            _ => ["M", "N", "R", "D"],
        };
        let mut count = [0u32; 4];
        let mut of: std::collections::BTreeMap<(String, String, String, String), String> = Default::default();
        let mut rng = self.rng.derive(9);
        let modern = self.r.era.ladder.iter().any(|(_, k)| self.r.kind(k).lanes > 0);
        for i in 0..self.net.ways.len() {
            let w = &self.net.ways[i];
            let k = self.r.kind(&w.kind);
            let key = (w.between[0].clone(), w.between[1].clone(), w.kind.clone(), w.role.clone());
            if w.role == "slip" {
                self.net.ways[i].name = "Slip road".into();
                continue;
            }
            if !w.between[0].is_empty() {
                if let Some(n) = of.get(&key) {
                    self.net.ways[i].name = n.clone();
                    continue;
                }
            }
            let name = if modern && k.lanes > 0 {
                let c = if k.separated { 0 } else if k.rank >= 4 { 1 } else if k.rank == 3 { 2 } else { 3 };
                count[c] += 1;
                let base = [1, 10, 100, 200][c];
                format!("{}{}", pre[c], base + count[c] * [1, 3, 7, 1][c])
            } else if !w.between[0].is_empty() {
                let old = if w.role == "other" { "Old " } else { "" };
                let what = if k.rank >= 3 { "Road" } else { "Way" };
                let first = rng.int(0, 1) as usize;
                // named after one end, or the other where that road exists already
                let [x, y] = [first, 1 - first].map(|e| format!("{old}{} {what}", title(&w.between[e])));
                if !of.values().any(|n| *n == x) {
                    x
                } else if !of.values().any(|n| *n == y) {
                    y
                } else {
                    format!("{old}{} and {} {what}", title(&w.between[0]), title(&w.between[1]))
                }
            } else {
                const A: [&str; 16] = ["Mill", "Church", "Long", "Hollow", "Ford", "Ridge", "Orchard", "Quarry", "Chapel", "Willow", "Stony", "Fox", "Upper", "Lower", "Heron", "Barn"];
                format!("{} {}", A[rng.int(0, 15) as usize], if k.rank >= 1 { "Lane" } else { "Track" })
            };
            of.insert(key, name.clone());
            self.net.ways[i].name = name;
        }
    }
}

impl Network {
    fn clone_len(&self) -> usize {
        self.ways.len()
    }

    /// The network in short, for a tool's answer.
    pub fn summary(&self, r: &Rules) -> Value {
        let mut by: std::collections::BTreeMap<String, (u32, f32)> = Default::default();
        for w in &self.ways {
            let e = by.entry(w.kind.clone()).or_default();
            e.0 += 1;
            e.1 += w.length_m;
        }
        let bridges: usize = self.ways.iter().map(|w| w.bridges.len()).sum();
        json!({
            "length_km": geom::r2(self.km()),
            "kinds": by.iter().map(|(k, (n, l))| json!({"kind": k, "label": r.kind(k).label, "roads": n, "km": geom::r2(l / 1000.0)})).collect::<Vec<_>>(),
            "links": self.links.iter().map(|l| json!({"from": self.places[l.a].name, "to": self.places[l.b].name, "built_as": l.kind, "vehicles_per_day": l.traffic, "trucks_per_day": l.freight})).collect::<Vec<_>>(),
            "interchanges": self.interchanges,
            "bridges": bridges,
            "bends_under_40_m": self.ways.iter().map(|w| tight_bends(w, 40.0)).sum::<usize>(),
            "steepest_pct": geom::r2(self.ways.iter().map(|w| w.steepest_pct).fold(0.0, f32::max)),
            "notes": self.notes,
        })
    }
}

/// How many separate bends of a road are tighter than `r`.
pub fn tight_bends(w: &Way, r: f32) -> usize {
    let k = align::curvature(&w.xz());
    let mut n = 0;
    let mut on = false;
    for c in k {
        let t = c.abs() > 1.0 / r;
        n += usize::from(t && !on);
        on = t;
    }
    n
}

fn title(s: &str) -> String {
    s.split(['_', ' ']).filter(|w| !w.is_empty()).map(|w| w[..1].to_uppercase() + &w[1..]).collect::<Vec<_>>().join(" ")
}

/// How far a side road's mouth opens beyond its width, each side.
pub fn mouth(w: &Way) -> f32 {
    (w.width_m * 0.9).clamp(2.0, 9.0)
}

fn reverse(w: &mut Way) {
    w.points.reverse();
    w.bank.reverse();
    w.bank.iter_mut().for_each(|b| *b = -*b);
    w.ground.reverse();
    w.water.reverse();
    w.meets.reverse();
    w.trim.reverse();
    w.taper.reverse();
    let l = w.length_m;
    for b in &mut w.bridges {
        *b = [l - b[1], l - b[0]];
    }
    for o in &mut w.openings {
        *o = [l - o[1], l - o[0], -o[2]];
    }
    for c in &mut w.crossings {
        c.at_m = l - c.at_m;
    }
}

fn add_span(b: &mut Vec<[f32; 2]>, s: [f32; 2]) {
    b.push(s);
    b.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out: Vec<[f32; 2]> = vec![];
    for s in b.iter() {
        match out.last_mut() {
            Some(l) if s[0] - l[1] < 24.0 => l[1] = l[1].max(s[1]),
            _ => out.push(*s),
        }
    }
    *b = out;
}

/// Where a road stands on a bridge: over water, over what it crosses, and where a bank would be too high.
fn spans(y: &[f32], g: &[f32], w: &[f32], ds: f32, k: &Kind, cross: &[Crossing]) -> Vec<[f32; 2]> {
    let n = y.len();
    let mut on: Vec<bool> = (0..n).map(|i| g[i] < w[i] || y[i] - g[i] > k.fill_m).collect();
    for c in cross.iter().filter(|c| c.over) {
        let i = ((c.at_m / ds) as usize).min(n - 1);
        for o in &mut on[i.saturating_sub((22.0 / ds) as usize + 1)..=(i + (22.0 / ds) as usize + 1).min(n - 1)] {
            *o = true;
        }
    }
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        if !on[i] {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && on[j + 1] {
            j += 1;
        }
        // back to where the bank is low enough for an abutment
        let low = (k.fill_m * 0.55).max(1.2);
        let (mut a, mut b) = (i, j);
        while a > 0 && (y[a] - g[a] > low || g[a] < w[a]) {
            a -= 1;
        }
        while b + 1 < n && (y[b] - g[b] > low || g[b] < w[b]) {
            b += 1;
        }
        add_span(&mut out, [a as f32 * ds, b as f32 * ds]);
        i = b.max(j) + 1;
    }
    out.retain(|s| s[1] - s[0] > 3.0);
    out
}

/// The stretch of a road between two of its points, as a road of its own.
fn part_of(w: &Way, i0: usize, i1: usize, meets: [Meets; 2], ds: f32) -> Way {
    let (s0, s1) = (i0 as f32 * ds, i1 as f32 * ds);
    let inside = |s: f32| s >= s0 && s <= s1;
    let n = w.points.len() - 1;
    Way {
        points: w.points[i0..=i1].to_vec(),
        bank: w.bank[i0..=i1].to_vec(),
        ground: w.ground[i0..=i1].to_vec(),
        water: w.water[i0..=i1].to_vec(),
        length_m: s1 - s0,
        bridges: w.bridges.iter().filter(|b| b[1] > s0 && b[0] < s1).map(|b| [(b[0] - s0).max(0.0), (b[1] - s0).min(s1 - s0)]).filter(|b| b[1] - b[0] > 2.0).collect(),
        crossings: w.crossings.iter().filter(|c| inside(c.at_m)).map(|c| Crossing { at_m: c.at_m - s0, ..*c }).collect(),
        openings: vec![],
        meets,
        taper: [if i0 == 0 { w.taper[0] } else { 0.0 }, if i1 == n { w.taper[1] } else { 0.0 }],
        ..w.clone()
    }
}
