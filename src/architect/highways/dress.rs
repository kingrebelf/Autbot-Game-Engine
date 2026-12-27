//! What stands along a highway and where, by the rules that put it on real ones: a rail where leaving the road would
//! be worse than hitting the rail (a drop, water, the outside of a tight bend over a slope, a bridge), chevrons where a
//! bend is tighter than the road before it promises, posts that show the line at night, signs before junctions, and what
//! the country itself puts there: hedges, field walls, avenues, poles.

use super::draw::halves;
use super::pieces::{self, Piece};
use super::plan::{mouth, Meets, Network, Way};
use super::{align, Kind, Rules};
use crate::architect::draw::Painter;
use crate::architect::geom::{self, Rng};
use crate::architect::kit;
use glam::{Vec2, Vec3};
use serde_json::json;

/// One thing beside the road.
#[derive(Clone, Debug)]
pub struct Item {
    pub what: &'static str,
    pub piece: Option<Piece>,
    /// a tree instead
    pub mesh: String,
    /// foot
    pub pos: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub scale: Vec3,
    pub solid: bool,
    /// what goes first when there may not be more: 0 rails, 1 signs, 2 the rest
    pub rank: u8,
}

fn right(t: Vec2) -> Vec2 {
    Vec2::new(-t.y, t.x)
}

struct Dresser<'a> {
    net: &'a Network,
    r: &'a Rules,
    ground: &'a dyn Fn(f32, f32) -> f32,
    /// height of the water where there is some
    water: &'a dyn Fn(f32, f32) -> Option<f32>,
    era: &'a str,
    region: &'a str,
    out: Vec<Item>,
    rng: Rng,
}

/// Everything beside the roads of a network. `ground` is the land with the roads' earthworks done.
pub fn items(net: &Network, r: &Rules, era: &str, region: &str, seed: u64, ground: &dyn Fn(f32, f32) -> f32, water: &dyn Fn(f32, f32) -> Option<f32>) -> Vec<Item> {
    let mut d = Dresser { net, r, ground, water, era, region, out: vec![], rng: Rng::new(seed).derive(0xd4e5) };
    for w in &net.ways {
        if w.points.len() < 3 {
            continue;
        }
        let k = r.kind(&w.kind);
        d.era = net.period(w, era);
        let railed = d.rails(w, &k);
        d.bends(w, &k, &railed);
        d.signs(w, &k);
        d.country(w, &k, &railed);
    }
    d.out.sort_by_key(|i| i.rank);
    d.out
}

impl Dresser<'_> {
    fn modern(&self) -> bool {
        matches!(self.era, "modern" | "near_future" | "far_future")
    }

    fn worn(w: &Way) -> u32 {
        if w.wear < 0.35 { 0 } else if w.wear < 0.75 { 1 } else { 2 }
    }

    /// Edge of the paving on side -1 or 1, and outward.
    fn edge(&self, w: &Way, s: f32, sg: f32) -> (Vec3, Vec2, Vec2) {
        let (p, t, _, _) = w.at(s);
        let h = halves(self.net, w, s)[usize::from(sg > 0.0)];
        let n = right(t) * sg;
        let q = p + n * h;
        (Vec3::new(q.x, w.surface_y(s, sg * h), q.y), n, t)
    }

    /// Whether another road opens on that side, or the road itself ends in one.
    fn open(w: &Way, s: f32, sg: f32, more: f32) -> bool {
        let e = |i: usize| match w.meets[i] {
            Meets::Side(_) => w.trim[i] + mouth(w) + 1.0,
            Meets::Town => 12.0,
            Meets::Slip(_) => 40.0,
            _ => 0.0,
        };
        s < e(0) + more || s > w.length_m - e(1) - more || w.openings.iter().any(|o| o[2] * sg > 0.0 && s > o[0] - more && s < o[1] + more)
    }

    /// Another road's surface lies there.
    fn on_a_road(&self, own: usize, q: Vec2, room: f32) -> bool {
        self.net.ways.iter().any(|o| {
            if o.id == own || o.points.len() < 2 {
                return false;
            }
            let (a, b) = (Vec2::new(o.points[0][0], o.points[0][2]), Vec2::new(o.points[o.points.len() - 1][0], o.points[o.points.len() - 1][2]));
            // no point of a road is farther from both ends than it is long
            if a.distance(q).min(b.distance(q)) > o.length_m {
                return false;
            }
            let (d, s) = geom::dist_point_poly(q, &o.xz());
            d < o.half(s) + room
        })
    }

    /// Lay pieces end to end along an offset line. `at`: the foot at a distance along the road.
    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, what: &'static str, piece: Piece, a: f32, b: f32, flip: bool, rank: u8, at: &dyn Fn(f32) -> Vec3) {
        let mut s = a;
        let mut i = 0u32;
        while s < b - 0.8 {
            let p = at(s);
            let mut l = 12.0f32.min(b - s);
            for c in [12.0f32, 8.0, 4.0, 2.0] {
                l = c.min(b - s);
                let (q, m) = (at(s + l), at(s + l * 0.5));
                if m.distance((p + q) * 0.5) < 0.05 {
                    break;
                }
            }
            // no sliver at the end
            if b - (s + l) < 1.2 {
                l = b - s;
            }
            let q = at(s + l);
            let (d, len) = (q - p, q.distance(p));
            let nominal = [2.0f32, 4.0, 8.0, 12.0].into_iter().min_by(|x, y| (x - len).abs().total_cmp(&(y - len).abs())).unwrap();
            let pc = Piece { len: nominal, seed: piece.seed + if piece.wear > 0 { (i * 7 + 3) % 3 * 2 } else { 0 }, ..piece.clone() };
            let (size, _) = pieces::size(&pc);
            let dir = if flip { -d } else { d };
            let flat = Vec2::new(dir.x, dir.z);
            self.out.push(Item { what, mesh: String::new(), pos: (p + q) * 0.5, yaw: geom::seg_angle(flat).to_degrees(), pitch: -(dir.y.atan2(flat.length().max(1e-3))).to_degrees(), scale: Vec3::new(size.x, size.y, len + 0.02), piece: Some(pc), solid: true, rank });
            s += l;
            i += 1;
        }
    }

    // ------------------------------------------------------------------ rails

    /// Rails by warrant. Returns, per side, the stretches that got one.
    fn rails(&mut self, w: &Way, k: &Kind) -> [Vec<[f32; 2]>; 2] {
        let mut out = [vec![], vec![]];
        let kap = align::curvature(&w.xz());
        let ds = w.ds();
        let rail = if w.role == "slip" && !self.modern() { "none".to_string() } else { k.barrier.clone() };
        let worn = Self::worn(w);
        let v = k.speed_kmh;
        let deep = if v >= 60.0 { 2.2 } else { 1.7 };
        for (i, sg) in [(0usize, -1.0f32), (1, 1.0)] {
            if rail != "none" {
                let mut need: Vec<[f32; 2]> = vec![];
                let mut s = 2.0;
                while s < w.length_m - 2.0 {
                    let on = if Self::open(w, s, sg, 1.0) {
                        false
                    } else if w.on_bridge(s) {
                        true
                    } else {
                        let (e, n, _) = self.edge(w, s, sg);
                        let fall = |d: f32| e.y - (self.ground)(e.x + n.x * d, e.z + n.y * d);
                        let drop = fall(5.0).max(fall(8.0));
                        let c = kap[((s / ds) as usize).min(kap.len() - 1)] * -sg; // positive on the outside of a bend
                        let wet = [4.0f32, 9.0].iter().any(|d| (self.water)(e.x + n.x * d, e.z + n.y * d).is_some_and(|l| l > e.y - 9.0));
                        drop > deep || (c > 1.0 / k.min_radius().max(60.0) && drop > 0.9) || (wet && drop > 0.5)
                    };
                    if on {
                        match need.last_mut() {
                            Some(l) if s - l[1] < 26.0 && !(((l[1] / 3.0) as i32)..((s / 3.0) as i32)).any(|q| Self::open(w, q as f32 * 3.0, sg, 1.0)) => l[1] = s,
                            _ => need.push([s, s]),
                        }
                    }
                    s += 4.0;
                }
                let lead = if v >= 80.0 { 20.0 } else { 8.0 };
                for n in need {
                    let bridge = w.bridges.iter().any(|b| b[0] < n[1] && b[1] > n[0]);
                    if n[1] - n[0] < 8.0 && !bridge {
                        continue;
                    }
                    // poorer places leave some out, but not on bridges
                    if !bridge && !self.rng.chance(self.r.barriers) {
                        continue;
                    }
                    let (mut a, mut b) = (n[0], n[1]);
                    while a > n[0] - lead && a > 3.0 && !Self::open(w, a - 1.5, sg, 1.0) {
                        a -= 1.0;
                    }
                    while b < n[1] + lead && b < w.length_m - 3.0 && !Self::open(w, b + 1.5, sg, 1.0) {
                        b += 1.0;
                    }
                    out[i].push([a, b]);
                }
            }
        }
        for (i, sg) in [(0usize, -1.0f32), (1, 1.0)] {
            for [a, b] in out[i].clone() {
                let (net, me) = (self.net, w.clone());
                let g = self.ground;
                let at = move |s: f32| {
                    let (p, t, _, _) = me.at(s);
                    let h = halves(net, &me, s)[i];
                    // on a bridge it stands before the parapet
                    let deck = me.bridges.iter().map(|b| (s - b[0] + 6.0).min(b[1] + 6.0 - s) / 6.0).fold(0.0f32, f32::max).clamp(0.0, 1.0);
                    let off = h + 0.45 - 1.0 * deck;
                    let q = p + right(t) * sg * off;
                    let y = me.surface_y(s, sg * h);
                    Vec3::new(q.x, if deck > 0.0 { y } else { y.min(g(q.x, q.y) + 0.12) }, q.y)
                };
                let piece = Piece { kind: rail.clone(), wear: worn, seed: u32::from(self.region == "north_america" && rail == "w_beam"), ..Default::default() };
                let ends = rail == "w_beam" && b - a > 14.0;
                let (a1, b1) = if ends { (a + 4.0, b - 4.0) } else { (a, b) };
                self.run("rail", piece.clone(), a1, b1, sg > 0.0, 0, &at);
                if ends {
                    for (s0, s1, fwd) in [(a1, a, false), (b1, b, true)] {
                        // the end piece runs down into the ground, away from the rail
                        let (p, q) = (at(s0), at(s1));
                        let d = q - p;
                        let pc = Piece { kind: "w_beam_end".into(), len: 4.0, ..piece.clone() };
                        let (size, _) = pieces::size(&pc);
                        let flat = Vec2::new(d.x, d.z);
                        let _ = fwd;
                        self.out.push(Item { what: "rail", piece: Some(pc), mesh: String::new(), pos: (p + q) * 0.5, yaw: geom::seg_angle(flat).to_degrees(), pitch: -(d.y.atan2(flat.length().max(1e-3))).to_degrees(), scale: Vec3::new(size.x, size.y, d.length()), solid: false, rank: 0 });
                    }
                }
            }
        }
        // between the carriageways
        if k.median_m > 0.5 && k.median_barrier != "none" && !w.oneway {
            let full = |s: f32| halves(self.net, w, s).iter().sum::<f32>() > k.width() * 0.93;
            let mut a = 0.0;
            while a < w.length_m && !full(a) {
                a += 2.0;
            }
            let mut b = w.length_m;
            while b > a && !full(b) {
                b -= 2.0;
            }
            if b - a > 12.0 {
                let me = w.clone();
                let at = move |s: f32| {
                    let (p, _, y, _) = me.at(s);
                    Vec3::new(p.x, y + 0.08, p.y)
                };
                self.run("rail", Piece { kind: if k.median_barrier == "w_beam" { "w_beam_2".into() } else { k.median_barrier.clone() }, wear: worn, ..Default::default() }, a, b, false, 0, &at);
            }
        }
        out
    }

    // ------------------------------------------------------------------ bends

    fn put(&mut self, what: &'static str, piece: Piece, pos: Vec3, yaw: f32, solid: bool, rank: u8) {
        let (scale, _) = pieces::size(&piece);
        self.out.push(Item { what, piece: Some(piece), mesh: String::new(), pos, yaw, pitch: 0.0, scale, solid, rank });
    }

    fn bends(&mut self, w: &Way, k: &Kind, railed: &[Vec<[f32; 2]>; 2]) {
        if !self.modern() || k.rank < 3 || k.lanes == 0 || w.wear > 0.93 {
            return;
        }
        let kap = align::curvature(&w.xz());
        let ds = w.ds();
        let ease = k.min_radius();
        let mut s = 20.0;
        while s < w.length_m - 20.0 {
            let c = kap[((s / ds) as usize).min(kap.len() - 1)];
            let r = 1.0 / c.abs().max(1e-5);
            let out = if c > 0.0 { -1.0 } else { 1.0 };
            let tight = r < 85.0 && r < ease * 1.2;
            let step = if tight { (r * 0.35).clamp(7.0, 18.0) } else if r < 400.0 { (r * 0.09).clamp(10.0, 28.0) } else { 50.0 };
            if tight && !Self::open(w, s, out, 3.0) {
                let (e, n, t) = self.edge(w, s, out);
                let q = Vec2::new(e.x, e.z) + n * 1.7;
                let y = (self.ground)(q.x, q.y).max(e.y - 1.2);
                // the board's +x points to the inside of the bend
                let yaw = geom::seg_angle(t * if out < 0.0 { -1.0 } else { 1.0 }).to_degrees();
                if !w.on_bridge(s) {
                    self.put("sign", Piece::of("chevron"), Vec3::new(q.x, y, q.y), yaw, false, 1);
                }
            } else if r < 500.0 || k.rank >= 4 {
                for (i, sg) in [(0usize, -1.0f32), (1, 1.0)] {
                    if w.on_bridge(s) || Self::open(w, s, sg, 2.0) || railed[i].iter().any(|x| s > x[0] - 2.0 && s < x[1] + 2.0) {
                        continue;
                    }
                    let (e, n, t) = self.edge(w, s, sg);
                    let q = Vec2::new(e.x, e.z) + n * 0.85;
                    let y = (self.ground)(q.x, q.y).max(e.y - 0.4);
                    self.put("post", Piece::of("post"), Vec3::new(q.x, y, q.y), geom::seg_angle(t).to_degrees(), false, 2);
                }
            }
            s += step;
        }
    }

    // ------------------------------------------------------------------ signs

    /// A sign beside the road for those driving along it (`fwd`) or back.
    fn sign(&mut self, w: &Way, s: f32, fwd: bool, off: f32, piece: Piece) {
        let left = kit::drives_left(self.region);
        // on the driver's own side
        let sg = if fwd != left { 1.0 } else { -1.0 };
        if s < 1.0 || s > w.length_m - 1.0 || w.on_bridge(s) || w.openings.iter().any(|o| o[2] * sg > 0.0 && s > o[0] - 2.0 && s < o[1] + 2.0) {
            return;
        }
        let (e, n, t) = self.edge(w, s, sg);
        let q = Vec2::new(e.x, e.z) + n * off;
        if self.on_a_road(w.id, q, 1.0) {
            return;
        }
        let y = (self.ground)(q.x, q.y).max(e.y - 1.5);
        // its face (-z) towards them
        let yaw = geom::seg_angle(if fwd { t } else { -t }).to_degrees();
        self.put("sign", piece, Vec3::new(q.x, y, q.y), yaw, false, 1);
    }

    /// Where a road leads, one way and the other.
    fn leads(&self, w: &Way) -> [String; 2] {
        w.between.clone().map(|n| n.replace('_', " ").to_uppercase())
    }

    fn signs(&mut self, w: &Way, k: &Kind) {
        let modern = self.modern();
        let paved = matches!(w.surface.as_str(), "asphalt" | "concrete" | "composite" | "permeable");
        let us = self.region == "north_america";
        if matches!(self.era, "ancient" | "early_modern" | "industrial") && k.rank >= 3 {
            let mile = if self.era == "ancient" { 1480.0 } else { 1609.0 };
            let n = (w.length_m / mile) as u32;
            for i in 0..=n {
                let s = mile * (i as f32 + 0.35);
                self.sign(w, s, true, 1.3, Piece { kind: "milestone".into(), value: i + 1, colour: if self.era == "ancient" { "roman".into() } else { String::new() }, ..Default::default() });
            }
        }
        if w.role == "slip" || w.wear > 0.97 {
            return;
        }
        for e in 0..2 {
            let at = |d: f32| if e == 0 { d } else { w.length_m - d };
            match w.meets[e] {
                Meets::Town => {
                    // the place's name for those who arrive, the limit for those who leave
                    let name = self.net.places.iter().min_by(|a, b| {
                        let p = w.at(at(0.0)).0;
                        (a.p().distance(p) - a.radius_m).total_cmp(&(b.p().distance(p) - b.radius_m))
                    });
                    if let Some(n) = name {
                        let colour = if !modern { "timber" } else if us { "green" } else { "white" };
                        self.sign(w, at(26.0), e == 1, 2.2, Piece { kind: "place".into(), text: vec![n.name.replace('_', " ").to_uppercase()], colour: colour.into(), ..Default::default() });
                    }
                    if modern && paved {
                        self.limit(w, k, at(60.0), e == 0, us);
                    }
                }
                Meets::Side(o) => {
                    let main = &self.net.ways[o];
                    let mk = self.r.kind(&main.kind);
                    let d = w.trim[e] + mouth(w) + 1.2;
                    if modern && paved && w.length_m > 60.0 {
                        let stop = us || mk.rank >= 4;
                        self.sign(w, at(d), e == 1, 1.0, Piece::of(if stop { "stop" } else { "yield" }));
                    }
                    // which way goes where
                    let to = self.leads(main);
                    if w.length_m > 150.0 && !to[0].is_empty() && to[0] != to[1] && (k.rank >= 1 || !modern) {
                        let into = if e == 1 { w.at(w.length_m).1 } else { -w.at(0.0).1 };
                        let (_, os) = geom::dist_point_poly(w.at(at(0.0)).0, &main.xz());
                        // the main road runs from its first place to its second
                        let rightwards = right(into).dot(main.at(os).1) > 0.0;
                        let (l, r) = if rightwards { (&to[0], &to[1]) } else { (&to[1], &to[0]) };
                        let colour = if !modern { "timber" } else if us { "green" } else { "white" };
                        self.sign(w, at(d + if modern { 45.0 } else { 3.0 }), e == 1, 2.2, Piece { kind: "direction".into(), text: vec![format!("< {l}"), format!("{r} >")], colour: colour.into(), ..Default::default() });
                    }
                }
                Meets::On(o) if k.separated && modern => {
                    // the start of a motorway
                    let _ = o;
                    self.limit(w, k, at(110.0), e == 0, us);
                    let to = self.leads(w);
                    let far = if e == 0 { &to[1] } else { &to[0] };
                    if !far.is_empty() {
                        self.sign(w, at(240.0), e == 0, 3.0, Piece { kind: "direction".into(), text: vec![w.name.to_uppercase(), far.clone(), format!("{:.0} {}", (w.length_m / if us { 1609.0 } else { 1000.0 }).max(1.0), if us { "MILES" } else { "KM" })], value: 42, colour: if us { "green".into() } else { "blue".into() }, ..Default::default() });
                    }
                }
                _ => {}
            }
        }
        // the way off a motorway, told in time
        if k.separated && modern {
            for o in &w.openings {
                let (s, sg) = (0.5 * (o[0] + o[1]), o[2]);
                let fwd = (sg > 0.0) != kit::drives_left(self.region);
                // only where one leaves, which is before the crossing
                let Some(c) = w.crossings.iter().map(|c| c.at_m).min_by(|a, b| (a - s).abs().total_cmp(&(b - s).abs())) else { continue };
                if (c > s) != fwd {
                    continue;
                }
                let Some(x) = w.crossings.iter().find(|x| x.at_m == c).and_then(|x| self.net.ways.get(x.other)) else { continue };
                let mut text = vec![format!("EXIT  {}", x.name.to_uppercase())];
                let to = self.leads(x);
                if !to[0].is_empty() && to[0] != to[1] {
                    text.push(format!("{}  {}", to[0], to[1]));
                }
                self.sign(w, s + if fwd { -170.0 } else { 170.0 }, fwd, 3.2, Piece { kind: "direction".into(), text, value: 40, colour: if us { "green".into() } else { "blue".into() }, ..Default::default() });
            }
        }
    }

    fn limit(&mut self, w: &Way, k: &Kind, s: f32, fwd: bool, us: bool) {
        let v = if us { ((k.speed_kmh / 1.609) / 5.0).round() * 5.0 } else { (k.speed_kmh / 10.0).round() * 10.0 };
        self.sign(w, s, fwd, 1.6, Piece { kind: "speed".into(), value: v as u32, colour: if us { "white".into() } else { String::new() }, ..Default::default() });
    }

    // ------------------------------------------------------------------ the country beside it

    fn country(&mut self, w: &Way, k: &Kind, railed: &[Vec<[f32; 2]>; 2]) {
        if w.role == "slip" || k.separated {
            return;
        }
        let mut rng = self.rng.derive(w.id as u64 * 31 + 5);
        let left = kit::drives_left(self.region);
        // power along one side
        let kind = match self.era {
            "industrial" if k.rank >= 3 => "telegraph",
            "modern" | "near_future" if (1..=4).contains(&k.rank) && w.role != "approach" => "pole",
            _ => "",
        };
        let sg = if rng.chance(0.5) { 1.0 } else { -1.0 };
        if !kind.is_empty() && rng.chance(if k.rank >= 3 { 0.75 } else { 0.45 }) {
            let gap = if kind == "pole" { 46.0 } else { 52.0 };
            let top = if kind == "pole" { 9.4 } else { 7.05 };
            let mut last: Option<Vec3> = None;
            let mut s = 30.0;
            while s < w.length_m - 25.0 {
                let (e, n, _) = self.edge(w, s, sg);
                let q = Vec2::new(e.x, e.z) + n * (3.6 + k.shoulder_m);
                if w.on_bridge(s) || Self::open(w, s, sg, 4.0) || self.on_a_road(w.id, q, 2.0) || (self.water)(q.x, q.y).is_some() {
                    if last.is_some_and(|l| l.distance(Vec3::new(q.x, l.y, q.y)) > gap * 1.9) {
                        last = None;
                    }
                    s += 8.0;
                    continue;
                }
                let p = Vec3::new(q.x, (self.ground)(q.x, q.y), q.y);
                let along = last.map(|l| Vec2::new(p.x - l.x, p.z - l.z)).unwrap_or(w.at(s).1);
                let yaw = geom::seg_angle(along).to_degrees();
                self.put("pole", Piece { kind: kind.into(), seed: rng.int(0, 3) as u32, ..Default::default() }, p, yaw, true, 2);
                if let Some(l) = last {
                    let d = p - l;
                    let flat = Vec2::new(d.x, d.z).length();
                    if flat < gap * 1.9 {
                        let sag = flat * flat * 0.0004 + 0.25;
                        let m = (p + l) * 0.5 + Vec3::Y * (top - sag);
                        self.out.push(Item { what: "wires", piece: Some(Piece::of("wires")), mesh: String::new(), pos: m, yaw, pitch: -(d.y.atan2(flat)).to_degrees(), scale: Vec3::new(if kind == "pole" { 2.2 } else { 1.4 }, sag, d.length()), solid: false, rank: 2 });
                    }
                }
                last = Some(p);
                s += gap;
            }
        }
        // hedges and walls along lanes, avenues along main roads
        let old_world = matches!(self.region, "western_europe" | "mediterranean" | "eastern_europe" | "northern_europe" | "nordic");
        let stone = matches!(self.region, "mediterranean" | "middle_east" | "north_africa");
        let lined = if k.rank <= 1 && self.r.hedges { 0.55 } else if k.rank <= 2 && stone { 0.35 } else { 0.0 };
        let avenue = if old_world && (2..=4).contains(&k.rank) && !matches!(self.era, "prehistoric" | "ancient" | "medieval") { 0.3 } else { 0.0 };
        let _ = left;
        let mut s = 15.0;
        while s < w.length_m - 15.0 {
            let run = rng.range([90.0, 320.0]).min(w.length_m - 15.0 - s);
            let roll = rng.f();
            if roll < lined && run > 25.0 {
                for (i, sg) in [(0usize, -1.0f32), (1, 1.0)] {
                    if rng.chance(0.2) {
                        continue;
                    }
                    let mut a = s;
                    let mut x = s;
                    let ok = |x: f32| {
                        let (e, n, _) = self.edge(w, x, sg);
                        let q = Vec2::new(e.x, e.z) + n * 1.6;
                        !w.on_bridge(x) && !Self::open(w, x, sg, 5.0) && !railed[i].iter().any(|r| x > r[0] - 2.0 && x < r[1] + 2.0) && !self.on_a_road(w.id, q, 1.5) && (self.water)(q.x, q.y).is_none()
                    };
                    let mut spans = vec![];
                    while x < s + run {
                        if !ok(x) {
                            if x - a > 6.0 {
                                spans.push([a, x - 3.0]);
                            }
                            a = x + 3.0;
                        }
                        x += 3.0;
                    }
                    if x - a > 6.0 {
                        spans.push([a, x - 3.0]);
                    }
                    for [a, b] in spans {
                        let (net, me, g) = (self.net, w.clone(), self.ground);
                        let at = move |s: f32| {
                            let (p, t, _, _) = me.at(s);
                            let q = p + right(t) * sg * (halves(net, &me, s)[i] + 1.6);
                            Vec3::new(q.x, g(q.x, q.y), q.y)
                        };
                        let piece = Piece { kind: if stone { "stone_wall".into() } else { "hedge".into() }, wear: if stone { rng.int(0, 2) as u32 } else { 1 }, ..Default::default() };
                        self.run(if stone { "wall" } else { "hedge" }, piece, a, b, sg > 0.0, 2, &at);
                    }
                }
            } else if roll < avenue && run > 60.0 {
                let species = match self.region {
                    "mediterranean" => "tree:scots_pine",
                    "eastern_europe" | "northern_europe" | "nordic" => "tree:birch2",
                    _ => ["tree:beech", "tree:oak2", "tree:maple"][rng.int(0, 2) as usize],
                };
                let mut x = s;
                while x < s + run {
                    for sg in [-1.0f32, 1.0] {
                        let (e, n, _) = self.edge(w, x, sg);
                        let q = Vec2::new(e.x, e.z) + n * (3.4 + 0.5 * k.shoulder_m);
                        if w.on_bridge(x) || Self::open(w, x, sg, 9.0) || self.on_a_road(w.id, q, 3.0) || (self.water)(q.x, q.y).is_some() || rng.chance(0.07) {
                            continue;
                        }
                        let y = (self.ground)(q.x, q.y);
                        self.out.push(Item { what: "tree", piece: None, mesh: species.into(), pos: Vec3::new(q.x, y, q.y), yaw: rng.f() * 360.0, pitch: 0.0, scale: Vec3::splat(0.75 + 0.2 * rng.f()), solid: true, rank: 2 });
                    }
                    x += 13.0;
                }
            }
            s += run;
        }
    }
}

/// Put the items into the world, the ones that matter most first.
pub(super) fn draw_items(pt: &mut Painter, items: &[Item], net: &str) {
    for i in items {
        match &i.piece {
            Some(p) => {
                let (_, cy) = pieces::size(p);
                // the box's middle, tilted with it
                let q = glam::Quat::from_euler(glam::EulerRot::YXZ, i.yaw.to_radians(), i.pitch.to_radians(), 0.0);
                let sy = i.scale.y / pieces::size(p).0.y;
                let pos = i.pos + q * Vec3::Y * cy * sy;
                let pc = p.clone();
                pt.put_kit(i.what, p.key(), move || pieces::unit(&pc), pos, [i.yaw, i.pitch, 0.0], i.scale, [1.0; 3], i.solid, json!({"highway": net, "kit": {"hp": p}}));
            }
            None => {
                pt.put(i.what, &i.mesh, i.pos, [i.yaw, 0.0, 0.0], i.scale, [1.0; 3], 0.0, i.solid, json!({"highway": net}));
            }
        }
    }
}
