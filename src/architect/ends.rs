//! How roads end. A road that goes on as one of another width narrows to it over some distance; a street that leads
//! nowhere closes in a round turning place with a kerb and a pavement all round it; and a street that stops short of
//! another it could reach goes on to it.
use super::geom::{self, Obb};
use super::junctions::separated;
use super::roads::{Road, Router, SAMPLE_M};
use super::rules::RuleSet;
use super::settlement::{Feature, SettlementPlan};
use super::terrain::Ground;
use glam::Vec2;
use serde::{Deserialize, Serialize};

/// What a road does with its kerbs over the last metres before an end.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(super) enum Finish {
    /// From its own cross-section to one with carriageway edges at `inner` from the middle and pavements `walk` wide.
    Taper { len: f32, inner: f32, walk: f32, lanes: u32 },
    /// A turning place of this radius. The last point of the road is the far side of its kerb.
    Head { radius: f32 },
}

/// The cross-section at one place along a road.
#[derive(Clone, Copy, Debug)]
pub(super) struct Shape {
    /// from the middle to the kerb, and the width of the pavement
    pub inner: f32,
    pub walk: f32,
    /// how far the kerb's outward normal is turned towards the way the points run
    pub turn: f32,
    /// of a kerb bent round what lies behind it (0 = straight, or bent the other way)
    pub radius: f32,
    /// lanes to paint
    pub lanes: u32,
}

/// Radius of the curves by which the kerbs widen into a turning place.
const FLARE_M: f32 = 6.0;
/// Turning places from the largest a street gets (a fire engine turns in it with one reverse) to the smallest worth it.
const HEADS_M: [f32; 4] = [10.0, 9.0, 8.0, 7.0];

/// Where, seen from the middle of a turning place towards its end, the flare begins and goes over into the circle.
fn flare(radius: f32, inner: f32) -> (f32, f32) {
    if radius < inner + 0.2 {
        return (0.0, 0.0);
    }
    let from = -((radius + FLARE_M).powi(2) - (inner + FLARE_M).powi(2)).max(0.0).sqrt();
    (from, from * radius / (radius + FLARE_M))
}

/// The radius of the turning place that takes up `reach` metres of a road (see `Finish::reach`), if it is one that cars go
/// round in.
pub(crate) fn head_radius(reach: f32, inner: f32) -> Option<f32> {
    let b = inner + FLARE_M;
    let radius = (reach * reach + b * b - FLARE_M * FLARE_M) / (2.0 * reach + 2.0 * FLARE_M);
    (reach > 1.0 && radius > inner + 1.0).then_some(radius)
}

impl Finish {
    /// How much of the road's length it takes up.
    pub fn reach(&self, inner: f32) -> f32 {
        match *self {
            Finish::Taper { len, .. } => len,
            Finish::Head { radius } => radius - flare(radius, inner).0,
        }
    }

    /// Stations it needs, measured from the end.
    fn samples(&self, inner: f32) -> Vec<f32> {
        match *self {
            Finish::Taper { len, .. } => (0..=10).map(|i| len * i as f32 / 10.0).collect(),
            Finish::Head { radius } => {
                let (from, to) = flare(radius, inner);
                let first = (to / radius).clamp(-1.0, 1.0).asin();
                let round = (0..=16).map(|i| first + (std::f32::consts::FRAC_PI_2 - first) * i as f32 / 16.0).map(|a| radius * (1.0 - a.sin()));
                (0..4).map(|i| radius - from - (to - from) * i as f32 / 4.0).chain(round).collect()
            }
        }
    }

    /// The shape `d` metres before the end; `turn` as if the points ran towards it.
    fn shape(&self, own: Shape, d: f32) -> Option<Shape> {
        match *self {
            Finish::Taper { len, inner, walk, lanes } => {
                if d >= len {
                    return None;
                }
                let t = (d / len).max(0.0);
                let f = t * t * (3.0 - 2.0 * t);
                let steep = (own.inner - inner) * 6.0 * t * (1.0 - t) / len;
                Some(Shape { inner: inner + (own.inner - inner) * f, walk: walk + (own.walk - walk) * f, turn: steep.atan(), radius: 0.0, lanes: lanes.min(own.lanes) })
            }
            Finish::Head { radius } => {
                let (from, to) = flare(radius, own.inner);
                let x = radius - d;
                if x < from {
                    return None;
                }
                if x < to {
                    let off = x - from;
                    let w = own.inner + FLARE_M - (FLARE_M * FLARE_M - off * off).max(0.0).sqrt();
                    return Some(Shape { inner: w, turn: -(off / FLARE_M).clamp(-1.0, 1.0).asin(), radius: FLARE_M, lanes: 0, ..own });
                }
                Some(Shape { inner: (radius * radius - x * x).max(0.0).sqrt(), turn: (x / radius).clamp(-1.0, 1.0).asin(), lanes: 0, ..own })
            }
        }
    }
}

impl Road {
    /// Half the carriageway, kerb to middle, along the plain length of the road.
    pub(super) fn inner(&self) -> f32 {
        self.width_m * 0.5 - self.drawn_sidewalk()
    }

    /// The cross-section `s` metres along a road that is `len` long.
    pub(super) fn shape(&self, s: f32, len: f32) -> Shape {
        let own = Shape { inner: self.inner(), walk: self.drawn_sidewalk(), turn: 0.0, radius: 0.0, lanes: self.lanes };
        let at = |k: usize, d: f32| self.finish[k].and_then(|f| f.shape(own, d));
        at(1, len - s).or_else(|| at(0, s).map(|x| Shape { turn: -x.turn, ..x })).unwrap_or(own)
    }

    /// Stations at which the cross-section has to be drawn.
    pub(super) fn shape_samples(&self, len: f32, rows: &mut Vec<f32>) {
        let inner = self.inner();
        for (k, f) in self.finish.iter().enumerate() {
            rows.extend(f.iter().flat_map(|f| f.samples(inner)).map(|d| if k == 1 { len - d } else { d }));
        }
    }

    /// Middle and radius (to the kerb) of the turning places at its ends.
    pub(super) fn heads(&self) -> impl Iterator<Item = (Vec2, f32)> + '_ {
        (0..2).filter_map(|k| match self.finish[k] {
            Some(Finish::Head { radius }) => {
                let l = self.xz();
                let len = geom::poly_len(&l);
                Some((geom::poly_at(&l, if k == 1 { len - radius } else { radius }).0, radius))
            }
            _ => None,
        })
    }

    /// How far from each end the lanes run in their own places (for the road network). A bend in the kerb at a junction
    /// lies within what the lanes stop short of anyway.
    pub fn ease(&self) -> [f32; 2] {
        self.finish.map(|f| f.map_or(0.0, |f| if matches!(f, Finish::Taper { len, .. } if len < 7.0) { 0.0 } else { f.reach(self.inner()) }))
    }

    /// Whether something was made of this end: a taper, a turning place, a kerb led round it.
    pub(crate) fn finished(&self, last: bool) -> bool {
        self.finish[usize::from(last)].is_some()
    }

    /// Whether cars use it on a surface that is laid with an edge.
    pub(super) fn has_heads(&self) -> bool {
        self.lanes > 0 && self.class != "path" && matches!(self.surface.as_str(), "asphalt" | "concrete" | "composite" | "permeable")
    }

    /// One more stretch at an end, straight on to `to`, whose height is `y`.
    pub(super) fn extend(&mut self, last: bool, to: Vec2, y: f32, ground: &dyn Ground) {
        let i = if last { self.points.len() - 1 } else { 0 };
        let [x0, y0, z0] = self.points[i];
        let from = Vec2::new(x0, z0);
        let extra = from.distance(to);
        let count = (extra / SAMPLE_M).ceil() as usize;
        for i in 1..=count {
            let t = i as f32 / count as f32;
            let v = from.lerp(to, t);
            let (h, w) = ground.height_water(v.x, v.y);
            let index = if last { self.points.len() } else { 0 };
            self.points.insert(index, [v.x, y0 + (y - y0) * t, v.y]);
            self.ground.insert(index, h);
            self.water.insert(index, w);
            self.junction.insert(index, false);
        }
        self.length_m += extra;
        if !last {
            for st in &mut self.structures {
                st.from_m += extra;
                st.to_m += extra;
            }
            for bend in &mut self.bends {
                bend.at_m += extra;
            }
            for m in &mut self.mouths {
                *m = m.moved(extra);
            }
        }
    }
}

impl Road {
    /// Take away what lies past `at`, a point of its line, `stub` metres before an end.
    fn cut(&mut self, last: bool, at: Vec2, stub: f32) {
        let l = self.xz();
        let len = geom::poly_len(&l);
        let s = super::grading::stations(&l);
        let gone = s.iter().filter(|d| if last { **d > len - stub - 0.5 } else { **d < stub + 0.5 }).count();
        if gone == 0 || gone + 1 >= l.len() {
            return;
        }
        let keep = if last { 0..l.len() - gone + 1 } else { gone - 1..l.len() };
        self.points = self.points[keep.clone()].to_vec();
        self.ground = self.ground[keep.clone()].to_vec();
        self.water = self.water[keep.clone()].to_vec();
        self.junction = self.junction[keep].to_vec();
        let i = if last { self.points.len() - 1 } else { 0 };
        [self.points[i][0], self.points[i][2]] = at.into();
        self.length_m -= stub;
        let _ = self.measure(false);
        if !last {
            self.bends.iter_mut().for_each(|b| b.at_m -= stub);
            self.mouths.iter_mut().for_each(|m| *m = m.moved(-stub));
        }
        let to = self.length_m;
        self.bends.retain(|b| (0.0..=to).contains(&b.at_m));
    }
}

/// An end point and the way out of the road there.
fn tip(l: &[Vec2], last: bool) -> (Vec2, Vec2) {
    let n = l.len();
    let (p, q) = if last { (l[n - 1], l[n - 2]) } else { (l[0], l[1]) };
    (p, (p - q).normalize_or_zero())
}

/// Lines with the box round each.
struct Lines(Vec<(Vec<Vec2>, f32, Vec2, Vec2)>);

impl Lines {
    fn new<'a>(roads: impl Iterator<Item = &'a Road>) -> Self {
        Self(roads.map(|r| {
            let l = r.xz();
            let (lo, hi) = super::junctions::bounds(&l);
            (l, r.width_m * 0.5, lo, hi)
        }).collect())
    }

    /// The roads whose edge is within `r` of `p`: which, how far off is the middle, how far along.
    fn near(&self, p: Vec2, r: f32) -> impl Iterator<Item = (usize, f32, f32)> + '_ {
        self.0.iter().enumerate().filter(move |(_, l)| l.0.len() > 1 && p.cmpge(l.2 - l.1 - r).all() && p.cmple(l.3 + l.1 + r).all()).filter_map(move |(k, l)| {
            let (d, s) = geom::dist_point_poly(p, &l.0);
            (d < l.1 + r).then_some((k, d, s))
        })
    }

    /// Whether no other road comes to this end.
    fn free(&self, k: usize, last: bool) -> bool {
        let p = tip(&self.0[k].0, last).0;
        !self.near(p, 0.0).any(|(j, ..)| j != k)
    }

    /// Where the bridge begins on which a road ends in the open, and how much of the road lies past that; None where
    /// another road comes to it on the way or too little of the road would be left.
    fn pier(&self, k: usize, last: bool, r: &Road) -> Option<(Vec2, f32)> {
        let l = &self.0[k].0;
        if l.len() < 2 || !r.has_heads() || !separated(r, if last { r.length_m } else { 0.0 }) || !self.free(k, last) {
            return None;
        }
        let bank = |s: f32| if last { r.length_m - s } else { s };
        let stub = (1..).map(|i| i as f32 * 2.0).take_while(|d| *d < r.length_m).find(|d| !separated(r, bank(*d)))? + 2.0;
        let clear = (0..=(stub / 4.0) as usize + 1).all(|i| !self.near(geom::poly_at(l, bank(i as f32 * 4.0)).0, 0.0).any(|n| n.0 != k));
        (clear && r.length_m - stub > r.width_m * 2.0).then(|| (geom::poly_at(l, bank(stub)).0, stub))
    }
}

/// Whether a road that ends within the lanes of another reaches its middle, or crosses it just before the end.
pub(super) fn meets(l: &[Vec2], last: bool, other: &[Vec2], half: f32) -> bool {
    geom::dist_point_poly(tip(l, last).0, other).0 < 0.6 || crossed(l, last, other, half).is_some()
}

/// Where a road crosses another less than `half` * 2 before its end, and how far before.
fn crossed(l: &[Vec2], last: bool, other: &[Vec2], half: f32) -> Option<(Vec2, f32)> {
    let mut left = half * 2.0;
    let n = l.len();
    for i in 1..n {
        let (a, b) = if last { (l[n - i], l[n - i - 1]) } else { (l[i - 1], l[i]) };
        if let Some((q, ..)) = other.windows(2).find_map(|w| geom::seg_intersect(a, b, w[0], w[1])) {
            return Some((q, half * 2.0 - left + a.distance(q)));
        }
        left -= a.distance(b);
        if left <= 0.0 {
            break;
        }
    }
    None
}

/// Streets that run along on another over their last metres, instead of coming to it at an angle: one that another street
/// begins on stops there; any other leaves the road it lies on by a bend of its own.
pub(super) fn untangle(roads: &mut [Road], solid: &[Obb], ground: &dyn Ground) {
    const LEAST_M: f32 = 14.0;
    let mut lines = Lines::new(roads.iter());
    for k in 0..roads.len() {
        for last in [false, true] {
            let r = &roads[k];
            let l = lines.0[k].0.clone();
            let len = geom::poly_len(&l);
            if l.len() < 3 || r.lanes == 0 || r.class == "path" || len < 60.0 {
                continue;
            }
            // (measured from this end)
            let at = |d: f32| geom::poly_at(&l, if last { len - d } else { d });
            // the road it lies on, and how far
            let beside = |j: usize, d: f32| {
                let (p, t) = at(d);
                let o = &lines.0[j];
                let (off, s) = geom::dist_point_poly(p, &o.0);
                let along = s > 0.1 && s < geom::poly_len(&o.0) - 0.1;
                along && off < o.1 + r.width_m * 0.5 - 1.0 && geom::poly_at(&o.0, s).1.dot(t).abs() > 0.94
            };
            let found = (0..lines.0.len()).filter(|&j| j != k && lines.0[j].0.len() > 1 && roads[j].class != "path").filter_map(|j| {
                let o = &lines.0[j];
                let p = at(0.0).0;
                if p.cmplt(o.2 - 60.0).any() || p.cmpgt(o.3 + 60.0).any() {
                    return None;
                }
                let run = (0..60).map(|i| i as f32 * 2.0).take_while(|d| *d < len * 0.6).skip_while(|d| *d < 12.0 && !beside(j, *d)).take_while(|d| beside(j, *d)).last()?;
                (run >= LEAST_M).then_some((run, j))
            });
            let Some((run, j)) = found.max_by(|a, b| a.0.total_cmp(&b.0)) else { continue };
            // the other begins on this one: this one ends there
            let begins = [false, true].into_iter().find_map(|e| {
                let q = tip(&lines.0[j].0, e).0;
                let (d, s) = geom::dist_point_poly(q, &l);
                let left = if last { len - s } else { s };
                (d < lines.0[k].1 && left > 1.0 && left < run + 12.0).then_some((q, left))
            });
            // or one crosses it there
            let crossed = || {
                let spots = (0..lines.0.len()).filter(|&o| o != k && roads[o].class != "path").flat_map(|o| lines.0[o].0.windows(2)).filter_map(|w| {
                    let mut s = 0.0;
                    l.windows(2).find_map(|v| {
                        let (q, t, _) = geom::seg_intersect(v[0], v[1], w[0], w[1]).unwrap_or((v[0], -1.0, 0.0));
                        s += v[0].distance(v[1]);
                        (t >= 0.0).then(|| (q, s - v[1].distance(q)))
                    })
                });
                spots.map(|(q, s)| (q, if last { len - s } else { s })).filter(|(_, left)| (run - 12.0..run + 30.0).contains(left)).min_by(|a, b| a.1.total_cmp(&b.1))
            };
            if let Some((q, stub)) = begins.or_else(crossed) {
                roads[k].cut(last, q, stub);
            } else {
                // from where it is clear of the other, round to a place on that a little way on
                let half = lines.0[j].1;
                let Some(clear) = (0..60).map(|i| run + i as f32 * 2.0).take_while(|d| *d < len - 20.0).find(|d| geom::dist_point_poly(at(*d).0, &lines.0[j].0).0 > half + r.width_m * 0.5 + 5.0) else { continue };
                let (a, t) = at(clear);
                let da = if last { t } else { -t };
                let s = geom::dist_point_poly(a, &lines.0[j].0).1;
                let hw = r.width_m * 0.5;
                let way = (-8..=8).map(|i| i as f32 * 4.0).filter_map(|i| {
                    let (b, t) = geom::poly_at(&lines.0[j].0, s + i);
                    let n = t.perp() * t.perp().dot(b - a).signum();
                    let c = curve(a, da, b, n, 9.0)?;
                    let own = geom::poly_len(&c);
                    let mut gone = 0.0;
                    let free = c.windows(2).all(|w| {
                        gone += w[0].distance(w[1]);
                        !solid.iter().any(|o| o.distance(a) > hw && o.hits_segment(w[0], w[1], hw - 0.3)) && lines.near(w[1], hw).all(|(o, ..)| o == k || o == j && own - gone < half + hw + 6.0 || o == j && gone < 6.0)
                    });
                    free.then_some((own, c))
                });
                let Some((_, way)) = way.min_by(|x, y| x.0.total_cmp(&y.0)) else { continue };
                let on = &lines.0[j].0;
                let b = way[way.len() - 1];
                let y1 = roads[j].points[on.iter().enumerate().min_by(|p, q| p.1.distance_squared(b).total_cmp(&q.1.distance_squared(b))).map_or(0, |n| n.0)][1];
                roads[k].cut(last, a, clear);
                let y0 = roads[k].points[if last { roads[k].points.len() - 1 } else { 0 }][1];
                let n = way.len() - 1;
                for (i, q) in way.iter().enumerate().skip(1) {
                    roads[k].extend(last, *q, y0 + (y1 - y0) * i as f32 / n as f32, ground);
                }
            }
            lines.0[k] = Lines::new(std::iter::once(&roads[k])).0.remove(0);
        }
    }
}

/// Open the ends that other roads have come to, and close those that lead nowhere: with a turning place where there is
/// room for one between the `solid` things, else with the kerb led round. `others` are roads that are not to be changed.
/// True for the roads that have changed.
pub(super) fn close(roads: &mut [Road], others: &[Road], solid: &[Obb], ground: &dyn Ground) -> Vec<bool> {
    let mut lines = Lines::new(roads.iter().chain(others));
    let mut changed = vec![false; roads.len()];
    // a bridge that leads nowhere is not built: its street ends on the bank
    for k in 0..roads.len() {
        for last in [false, true] {
            if let Some((at, stub)) = lines.pier(k, last, &roads[k]) {
                roads[k].cut(last, at, stub);
                lines.0[k] = Lines::new(std::iter::once(&roads[k])).0.remove(0);
                changed[k] = true;
            }
        }
    }
    let mut taken: Vec<(Vec2, f32)> = vec![];
    for k in 0..roads.len() {
        for last in [false, true] {
            let end = usize::from(last);
            let r = &roads[k];
            let head = matches!(r.finish[end], Some(Finish::Head { .. }));
            let s = if last { r.length_m } else { 0.0 };
            if lines.0[k].0.len() < 2 || !r.has_heads() || r.length_m < r.inner() * 2.0 + 2.0 || separated(r, s) || !lines.free(k, last) {
                if head {
                    roads[k].finish[end] = None;
                    changed[k] = true;
                }
                // (an end beside the middle of the road it lies on goes on to it)
                if lines.0[k].0.len() > 1 && !separated(&roads[k], s) {
                    let p = tip(&lines.0[k].0, last).0;
                    let on: Vec<_> = lines.near(p, 0.0).filter(|n| n.0 != k).collect();
                    // (and one that has just crossed it stops there: what is left past the junction leads nowhere)
                    if let [(j, d, _)] = on[..] && d > 0.6 && let Some((q, stub)) = crossed(&lines.0[k].0, last, &lines.0[j].0, lines.0[j].1) {
                        roads[k].cut(last, q, stub);
                        changed[k] = true;
                        continue;
                    }
                    let to = on.iter().min_by(|a, b| a.1.total_cmp(&b.1)).filter(|_| on.iter().all(|n| !meets(&lines.0[k].0, last, &lines.0[n.0].0, lines.0[n.0].1)));
                    if let Some(&(j, _, at)) = to {
                        let q = geom::poly_at(&lines.0[j].0, at).0;
                        let o = if j < roads.len() { &roads[j] } else { &others[j - roads.len()] };
                        let y = o.points[lines.0[j].0.iter().enumerate().min_by(|a, b| a.1.distance_squared(q).total_cmp(&b.1.distance_squared(q))).map_or(0, |n| n.0)][1];
                        let own = roads[k].points[if last { roads[k].points.len() - 1 } else { 0 }][1];
                        if (y - own).abs() < 3.5 {
                            roads[k].extend(last, q, y, ground);
                            changed[k] = true;
                        }
                    }
                }
                continue;
            }
            if head {
                continue;
            }
            let (p, out) = tip(&lines.0[k].0, last);
            let (inner, walk, len) = (r.inner(), r.drawn_sidewalk(), r.length_m);
            let y = r.points[if last { r.points.len() - 1 } else { 0 }][1];
            let clear = |c: Vec2, reach: f32| {
                solid.iter().all(|o| o.c.distance_squared(c) > (o.half.length() + reach).powi(2) || o.distance(c) > reach)
                    // (its far side well short of the next street, or it reads as one that missed)
                    && lines.near(c, reach + 8.0).all(|(j, ..)| j == k)
                    && taken.iter().all(|t| t.0.distance(c) > t.1 + reach)
                    // (on dry land no more than a low bank away from the street's own level)
                    && [Vec2::ZERO, out, -out, out.perp(), -out.perp()].iter().map(|d| c + *d * reach).all(|q| { let (h, w) = ground.height_water(q.x, q.y); h > w && (h - y).abs() < 2.5 })
            };
            let places = HEADS_M.iter().filter(|h| **h > inner + 1.5).flat_map(|h| [4.0f32, 0.0, 8.0, -4.0].map(|on| (*h, on)));
            let fit = places.filter(|(h, on)| len + on + h > (h - flare(*h, inner).0) * 1.2 + 6.0).find(|(h, on)| clear(p + out * *on, h + walk + 0.8));
            let (radius, on) = fit.map_or((inner, 0.0), |(h, on)| (h, on + h));
            if on > 0.5 {
                roads[k].extend(last, p + out * on, y, ground);
            }
            if fit.is_some() {
                taken.push((p + out * (on - radius), radius + walk));
            }
            roads[k].finish[end] = Some(Finish::Head { radius });
            changed[k] = true;
        }
    }
    changed
}

/// What a street or its end keeps clear of.
pub(super) fn solids<'a>(plans: impl Iterator<Item = &'a SettlementPlan>) -> Vec<Obb> {
    plans
        .flat_map(|p| {
            let lots = p.buildings.iter().flat_map(|b| [Some(b.obb.grow(1.5)), b.lot.map(|l| l.grow(-1.0))].into_iter().flatten());
            let ground = p.features.iter().filter(|f| matches!(f.kind.as_str(), "parking" | "yard" | "apron" | "runway" | "pad" | "cemetery" | "drive")).map(|f| super::settlement::obb_from(Vec2::new(f.pos[0], f.pos[2]), f.size[0], f.size[2], f.yaw_deg.to_radians()));
            let walls = p.walls.iter().flat_map(|w| {
                let q: Vec<Vec2> = w.points.iter().map(|q| Vec2::from(*q)).collect();
                let half = w.thickness_m * 0.5 + 1.0;
                (0..q.len()).map(|i| (q[i], q[(i + 1) % q.len()])).map(move |(a, b)| Obb { c: (a + b) * 0.5, half: Vec2::new(a.distance(b) * 0.5, half), angle: geom::seg_angle(b - a) + std::f32::consts::FRAC_PI_2 }).collect::<Vec<_>>()
            });
            lots.chain(ground).chain(p.squares.iter().map(|s| s.obb)).chain(walls).collect::<Vec<_>>()
        })
        .collect()
}

/// A smooth line from `a`, leaving along `da`, to `b`, arriving along `db`; None if it bends tighter than `least`.
fn curve(a: Vec2, da: Vec2, b: Vec2, db: Vec2, least: f32) -> Option<Vec<Vec2>> {
    let k = a.distance(b) * 0.4;
    let (p, q) = (a + da * k, b - db * k);
    let n = (a.distance(b) / 3.0).ceil().max(6.0) as usize;
    let at = |t: f32| { let u = 1.0 - t; a * (u * u * u) + p * (3.0 * u * u * t) + q * (3.0 * u * t * t) + b * (t * t * t) };
    let l: Vec<Vec2> = (0..=n).map(|i| at(i as f32 / n as f32)).collect();
    (l.windows(3).all(|w| geom::circumradius(w[0], w[1], w[2]) >= least) && geom::poly_len(&l) < a.distance(b) * 1.4).then_some(l)
}

/// Streets that end in the open near another go on to it where the land and the houses let them. Closes, which are meant
/// to end, are left alone. `rules` gives the rules of the place each road belongs to. The new roads, numbered from `id`.
pub(super) fn link<'a>(roads: &[Road], rules: &dyn Fn(usize) -> &'a RuleSet, solid: &[Obb], ground: &dyn Ground, seed: u64, mut id: usize) -> Vec<Road> {
    const FAR_M: f32 = 160.0;
    let mut made: Vec<Road> = vec![];
    let mut lines = Lines::new(roads.iter());
    let open = |lines: &Lines, k: usize, last: bool| {
        let r = &roads[k];
        r.points.len() > 1 && r.has_heads() && !separated(r, if last { r.length_m } else { 0.0 }) && lines.free(k, last)
    };
    let ends: Vec<(usize, bool)> = (0..roads.len()).flat_map(|k| [(k, false), (k, true)]).filter(|&(k, last)| open(&lines, k, last)).collect();
    for &(k, last) in &ends {
        if roads[k].role == "cul_de_sac" || !lines.free(k, last) {
            continue;
        }
        let (a, da) = tip(&lines.0[k].0, last);
        // (cost, line, the road at the other end, the end of it)
        let mut found: Vec<(f32, Vec<Vec2>, usize, bool)> = vec![];
        for &(j, end) in ends.iter().filter(|e| e.0 != k) {
            let (b, out) = tip(&lines.0[j].0, end);
            let d = a.distance(b);
            let to = (b - a).normalize_or_zero();
            if d > 8.0 && d < FAR_M && to.dot(da) > 0.25 && to.dot(-out) > 0.25 && lines.free(j, end) && let Some(l) = curve(a, da, b, -out, 18.0) {
                found.push((geom::poly_len(&l) - 60.0, l, j, true));
            }
        }
        for (j, d, s) in lines.near(a, FAR_M).filter(|n| n.0 != k && n.0 < roads.len()) {
            let o = &lines.0[j].0;
            let len = geom::poly_len(o);
            if !roads[j].has_heads() || d < 8.0 {
                continue;
            }
            for i in -10..=10 {
                let at = s + i as f32 * 10.0;
                if at < 25.0 || at > len - 25.0 || separated(&roads[j], at) {
                    continue;
                }
                let (b, t) = geom::poly_at(o, at);
                let n = t.perp() * t.perp().dot(b - a).signum();
                let to = (b - a).normalize_or_zero();
                if n.dot(to) > 0.6 && da.dot(to) > 0.25 && let Some(l) = curve(a, da, b, n, 18.0) {
                    found.push((geom::poly_len(&l) + if i == 0 { 0.0 } else { 5.0 }, l, j, false));
                }
            }
        }
        found.sort_by(|x, y| x.0.total_cmp(&y.0).then(x.2.cmp(&y.2)));
        for (_, l, j, end) in found {
            let class = if end && roads[j].width_m < roads[k].width_m { j } else { k };
            let hw = roads[class].width_m * 0.5;
            let (lo, hi) = super::junctions::bounds(&l);
            let hit = |o: &&Obb| { let r = o.half.length() + hw; o.c.cmpgt(lo - r).all() && o.c.cmplt(hi + r).all() };
            // (the houses at the end of the street it goes on from stand beside it already)
            let near: Vec<&Obb> = solid.iter().filter(hit).filter(|o| o.distance(a) > hw - 0.5).collect();
            if l.windows(2).any(|w| near.iter().any(|o| o.hits_segment(w[0], w[1], hw - 0.3))) {
                continue;
            }
            // no other road on the way or close beside it, nor its own along it
            let len = geom::poly_len(&l);
            let mut s = 0.0;
            let free = l.windows(2).all(|w| {
                s += w[0].distance(w[1]);
                let (first, last) = (s < hw + 12.0, len - s < roads[j].width_m * 0.5 + hw + 14.0);
                let (h, water) = ground.height_water(w[1].x, w[1].y);
                h > water && lines.near(w[1], hw + 8.0).all(|(o, ..)| first && o == k || last && o == j)
            });
            if !free {
                continue;
            }
            let router = Router { g: ground, rs: rules(class), seed };
            if let Ok(r) = router.build_line(id, &roads[class].class, &l, "link") {
                id += 1;
                lines.0.push(Lines::new(std::iter::once(&r)).0.remove(0));
                made.push(r);
                break;
            }
        }
    }
    made
}

/// What stands along a road (lamps, hydrants, benches) keeps its distance from the kerb where that has moved. `was`: how
/// the roads ended before.
pub(super) fn follow_kerb(features: &mut [Feature], roads: &[Road], was: &[[Option<Finish>; 2]]) {
    for (r, was) in roads.iter().zip(was).filter(|(r, w)| r.finish != **w && r.points.len() > 1) {
        let l = r.xz();
        let len = geom::poly_len(&l);
        let (lo, hi) = super::junctions::bounds(&l);
        let old = Road { finish: *was, ..Road { width_m: r.width_m, sidewalk_m: r.sidewalk_m, lanes: r.lanes, ..Default::default() } };
        for f in features.iter_mut().filter(|f| f.size[0].max(f.size[2]) < 6.0) {
            let p = Vec2::new(f.pos[0], f.pos[2]);
            let reach = r.width_m * 0.5 + 3.0;
            if p.cmplt(lo - reach).any() || p.cmpgt(hi + reach).any() {
                continue;
            }
            let (d, s) = geom::dist_point_poly(p, &l);
            let (now, then) = (r.shape(s, len), old.shape(s, len));
            if d > reach || s < 0.1 || s > len - 0.1 || (now.inner - then.inner).abs() + (now.walk - then.walk).abs() < 0.05 || d < then.inner {
                continue;
            }
            let (c, t) = geom::poly_at(&l, s);
            let n = Vec2::new(-t.y, t.x) * Vec2::new(-t.y, t.x).dot(p - c).signum();
            let out = d - then.inner;
            let out = if out > then.walk { out - then.walk + now.walk } else { out };
            let q = c + n * now.inner + (n * now.turn.cos() + t * now.turn.sin()) * out;
            [f.pos[0], f.pos[2]] = q.into();
        }
    }
}

/// Whether a place lies on a turning place or within `margin` of its pavement.
pub(super) fn on_head(roads: &[Road], p: Vec2, margin: f32) -> bool {
    roads.iter().any(|r| r.heads().any(|(c, h)| c.distance(p) < h + r.drawn_sidewalk() + margin))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn road(width: f32, walk: f32, lanes: u32, finish: [Option<Finish>; 2]) -> Road {
        Road { width_m: width, sidewalk_m: walk, lanes, finish, ..Default::default() }
    }

    #[test]
    fn kerbs_run_without_a_step() {
        let taper = Finish::Taper { len: 40.0, inner: 3.5, walk: 1.5, lanes: 2 };
        for f in [taper, Finish::Head { radius: 9.0 }, Finish::Head { radius: 7.0 }] {
            for ends in [[Some(f), None], [None, Some(f)]] {
                let r = road(17.0, 2.0, 4, ends);
                let (mut rows, len) = (vec![], 100.0);
                r.shape_samples(len, &mut rows);
                assert!(rows.iter().all(|s| (-0.01..=len + 0.01).contains(s)));
                rows.sort_by(f32::total_cmp);
                for w in rows.windows(2) {
                    let (a, b) = (r.shape(w[0], len), r.shape(w[1], len));
                    let run = Vec2::new(w[1] - w[0], b.inner - a.inner);
                    assert!(run.length() < 5.0, "{f:?}: a jump of {run} at {}", w[0]);
                    // the pavement stands square to the kerb
                    if run.length() > 0.3 {
                        let mid = (a.turn + b.turn) * 0.5;
                        let out = Vec2::new(mid.sin(), mid.cos());
                        assert!(out.dot(run.normalize()).abs() < 0.12, "{f:?} at {}: {out} on {run}", w[0]);
                    }
                }
            }
        }
        let head = Finish::Head { radius: 9.0 };
        assert!((head_radius(head.reach(3.5), 3.5).unwrap() - 9.0).abs() < 0.01);
        assert!(head_radius(Finish::Head { radius: 3.5 }.reach(3.5), 3.5).is_none());
        let r = road(17.0, 2.0, 4, [None, Some(taper)]);
        assert_eq!((r.shape(100.0, 100.0).inner, r.shape(100.0, 100.0).walk), (3.5, 1.5));
        assert_eq!(r.shape(50.0, 100.0).inner, 6.5);
    }
}
