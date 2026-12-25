//! Where a port, an airport or an industrial zone belongs.
//!
//! The land is read once into a coarse grid round the town, then candidates are scored by the things that decide it in
//! reality. An airport wants a long level strip along the usual wind, clear ends, no houses under its approach, and a
//! drive of a few kilometres. A port wants shelter, deep water close to a shore that can carry a town, and an open way
//! to the sea. Industry goes beside either of them, or down wind of the town.

use super::airport;
use super::geom::Obb;
use super::rules::RuleSet;
use super::sites::{compass, heading_dir, SiteOptions};
use super::terrain::Ground;
use glam::Vec2;
use rayon::prelude::*;

/// Ground read into a grid.
pub struct Field {
    pub o: Vec2,
    pub cell: f32,
    pub n: usize,
    pub h: Vec<f32>,
    pub w: Vec<f32>,
    pub sea: f32,
    /// Roads that stand already (a straight piece each, and half its width): a site keeps off them.
    pub roads: Vec<([Vec2; 2], f32)>,
}

impl Field {
    pub fn read(g: &dyn Ground, centre: Vec2, reach: f32, cell: f32) -> Field {
        let n = ((reach * 2.0 / cell).ceil() as usize + 1).clamp(16, 640);
        let o = centre - Vec2::splat((n - 1) as f32 * cell * 0.5);
        let (mut h, mut w) = (vec![0.0; n * n], vec![0.0; n * n]);
        g.fill_grid(o, cell, n, &mut h, &mut w);
        Field { o, cell, n, h, w, sea: g.water_level(), roads: vec![] }
    }
    /// Whether no road runs through a piece of land.
    fn open(&self, land: &Obb) -> bool {
        !self.roads.iter().any(|([a, b], half)| land.hits_segment(*a, *b, half + 12.0))
    }
    fn index(&self, p: Vec2) -> Option<(usize, usize)> {
        let q = (p - self.o) / self.cell + Vec2::splat(0.5);
        (q.x >= 0.0 && q.y >= 0.0 && (q.x as usize) < self.n && (q.y as usize) < self.n).then_some((q.x as usize, q.y as usize))
    }
    /// Height and water surface at the nearest grid point.
    pub fn at(&self, p: Vec2) -> Option<(f32, f32)> {
        self.index(p).map(|(i, j)| (self.h[j * self.n + i], self.w[j * self.n + i]))
    }
    pub fn point(&self, i: usize, j: usize) -> Vec2 {
        self.o + Vec2::new(i as f32, j as f32) * self.cell
    }
    /// Metres of sea over the ground (below 0: dry land). Lakes count as wet but not as sea.
    pub fn depth(&self, p: Vec2) -> Option<f32> {
        self.at(p).map(|(h, w)| w.max(self.sea) - h)
    }
}

/// What must not be built on: circles (towns, other sites) with how strongly they mind noise.
#[derive(Clone, Copy, Debug, Default)]
pub struct Neighbour {
    pub at: [f32; 2],
    pub radius: f32,
    /// People living there.
    pub people: f32,
    /// "" a town, else the kind of site.
    pub kind: u8,
}

pub const TOWN: u8 = 0;
pub const PORT: u8 = 1;
pub const AIRPORT: u8 = 2;
pub const INDUSTRY: u8 = 3;

/// A found place: the frame's origin, its direction, the side the buildings lie on, and why it was chosen.
#[derive(Clone, Debug)]
pub struct Found {
    pub o: Vec2,
    pub dir: Vec2,
    pub side: f32,
    pub score: f32,
    pub why: String,
}

/// Mean height, roughness (standard deviation), greatest deviation, and the share under water of a rectangle.
fn survey(f: &Field, o: Vec2, u: Vec2, v: Vec2, s: [f32; 2], t: [f32; 2]) -> Option<(f32, f32, f32, f32)> {
    let (ns, nt) = (((s[1] - s[0]) / (f.cell * 1.6)).ceil().max(3.0) as i32, ((t[1] - t[0]) / (f.cell * 1.6)).ceil().max(3.0) as i32);
    let (mut sum, mut sq, mut wet, mut k) = (0.0f64, 0.0f64, 0, 0);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    for i in 0..=ns {
        for j in 0..=nt {
            let p = o + u * (s[0] + (s[1] - s[0]) * i as f32 / ns as f32) + v * (t[0] + (t[1] - t[0]) * j as f32 / nt as f32);
            let (h, w) = f.at(p)?;
            k += 1;
            wet += (w > h + 0.05 || h < f.sea + 0.3) as i32;
            sum += h as f64;
            sq += (h as f64).powi(2);
            lo = lo.min(h);
            hi = hi.max(h);
        }
    }
    let m = sum / k as f64;
    let sd = (sq / k as f64 - m * m).max(0.0).sqrt() as f32;
    let m = m as f32;
    Some((m, sd, (hi - m).max(m - lo), wet as f32 / k as f32))
}

/// How far a ray from `a` along `d` passes a circle by.
fn passes(a: Vec2, d: Vec2, len: f32, c: Vec2) -> f32 {
    let t = (c - a).dot(d).clamp(0.0, len);
    c.distance(a + d * t)
}

/// The best places for an airport of the size the options ask for.
pub fn airport(f: &Field, rs: &RuleSet, opt: &SiteOptions, near: Vec2, min_km: f32, others: &[Neighbour], heading: Option<f32>) -> Result<Found, String> {
    let size = if opt.size.is_empty() { airport::size_for(rs.technology, opt.population) } else { &opt.size };
    let sh = airport::shape(rs.technology, size, opt.population);
    let town_r = others.iter().filter(|n| n.kind == TOWN).map(|n| n.radius).fold(0.0, f32::max);
    let wind = heading_dir(opt.wind_from_deg);
    let ideal = (town_r + match size { "field" => 700.0, "airstrip" => 1200.0, "regional" => 2600.0, _ => 4200.0 }).max(min_km * 1000.0);
    let reach = f.cell * f.n as f32 * 0.5;
    let step = (reach / 26.0).max(120.0);
    let m = (reach / step) as i32;
    let headings: Vec<f32> = heading.map_or((0..12).map(|i| i as f32 * 15.0).collect(), |h| vec![h]);
    let mut spots = vec![];
    for i in -m..=m {
        for j in -m..=m {
            for h in &headings {
                for side in [-1.0f32, 1.0] {
                    spots.push((near + Vec2::new(i as f32, j as f32) * step, *h, side));
                }
            }
        }
    }
    let score = |&(o, h, side): &(Vec2, f32, f32)| -> Option<Found> {
        let u = heading_dir(h);
        let v = Vec2::new(-u.y, u.x) * side;
        let (s, t) = airport::extent(&sh, 60.0);
        let (mean, sd, worst, wet) = survey(f, o, u, v, s, t)?;
        // short of level ground a runway may run on a fill, but not out into the sea
        if wet > 0.04 || mean < f.sea + 2.0 {
            return None;
        }
        let c = o + v * (t[0] + t[1]) * 0.5;
        let half = Vec2::new((s[1] - s[0]) * 0.5, (t[1] - t[0]) * 0.5);
        let foot = Obb { c, half: Vec2::new(half.y, half.x), angle: super::geom::seg_angle(u) };
        let mut noise = 0.0;
        for n in others {
            let p = Vec2::from(n.at);
            let gap = foot.distance(p) - n.radius;
            if gap < 60.0 {
                return None;
            }
            if n.kind == TOWN {
                // houses beside the runway hear it, houses under the approach much more
                let under = [-1.0f32, 1.0].iter().map(|e| passes(o + u * *e * s[1], u * *e, 6000.0, p) - n.radius).fold(f32::MAX, f32::min);
                let loud = if matches!(size, "field" | "airstrip") { 0.25 } else { 1.0 };
                noise += loud * (0.6 * (-gap / 1500.0).exp() + 1.6 * (-under.max(0.0) / 700.0).exp());
            }
        }
        // clear ends: rising ground inside a 1 in 40 slope is a hill in the way
        let mut hill = 0.0f32;
        for e in [-1.0f32, 1.0] {
            for i in 1..=10 {
                let d = i as f32 * 300.0;
                if let Some((g, _)) = f.at(o + u * e * (s[1] + d)) {
                    hill = hill.max(g - mean - d / 40.0);
                }
            }
        }
        if !f.open(&foot) {
            return None;
        }
        let away = (o.distance(near) - ideal).abs() / ideal.max(800.0);
        let cross = 1.0 - u.dot(wind).abs();
        let earth = sd / 5.0 + worst / 22.0;
        let q = 10.0 - earth * 2.2 - hill.max(0.0) / 14.0 - noise * 2.4 - away * 1.7 - cross * 1.9 - wet * 30.0;
        Some(Found { o, dir: u, side, score: q, why: format!("{:.1} km from the centre; the ground varies by {worst:.0} m; runway {:.0}/{:.0} degrees, wind from {:.0}", o.distance(near) / 1000.0, compass(u), (compass(u) + 180.0) % 360.0, opt.wind_from_deg) })
    };
    let best = spots.par_iter().filter_map(score).max_by(|a, b| a.score.total_cmp(&b.score));
    let mut b = best.ok_or_else(|| format!("no dry ground for a {size} airport within {:.0} km: try a smaller size, a larger search_km, or another place", reach / 1000.0))?;
    // the last few metres: shift along and across for the least earthwork
    for scale in [0.5, 0.25] {
        for i in -1..=1 {
            for j in -1..=1 {
                let p = b.o + Vec2::new(i as f32, j as f32) * step * scale;
                if let Some(c) = score(&(p, compass(b.dir), b.side)) && c.score > b.score {
                    b = c;
                }
            }
        }
    }
    Ok(b)
}

/// Water that joins the open sea, as a grid of the least depth on the way there (the draught a ship can bring in).
pub fn sea_reach(f: &Field) -> Vec<f32> {
    let n = f.n;
    let mut best = vec![f32::MIN; n * n];
    let mut heap = std::collections::BinaryHeap::new();
    let key = |d: f32| (d * 100.0) as i64;
    // the sea comes in over the edge of the map; without any there, from the deepest water
    for i in 0..n * n {
        let (x, y) = (i % n, i / n);
        let d = f.sea - f.h[i];
        if d > 1.0 && (x == 0 || y == 0 || x == n - 1 || y == n - 1) {
            best[i] = d;
            heap.push((key(d), i));
        }
    }
    if heap.is_empty() && let Some(i) = (0..n * n).min_by(|a, b| f.h[*a].total_cmp(&f.h[*b])) && f.sea - f.h[i] > 2.0 {
        best[i] = f.sea - f.h[i];
        heap.push((key(best[i]), i));
    }
    while let Some((k, i)) = heap.pop() {
        if k < key(best[i]) {
            continue;
        }
        let (x, y) = ((i % n) as i32, (i / n) as i32);
        for (a, b) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (p, q) = (x + a, y + b);
            if p < 0 || q < 0 || p >= n as i32 || q >= n as i32 {
                continue;
            }
            let j = q as usize * n + p as usize;
            let d = best[i].min(f.sea - f.h[j]);
            if d > 0.3 && d > best[j] + 0.01 {
                best[j] = d;
                heap.push((key(d), j));
            }
        }
    }
    best
}

/// The way from a point to the open sea that keeps to deep water: `need` metres where it can be had.
pub fn channel(f: &Field, from: Vec2, need: f32) -> Option<Vec<Vec2>> {
    let n = f.n;
    let start = f.index(from)?;
    let mut cost = vec![f32::MAX; n * n];
    let mut back = vec![usize::MAX; n * n];
    let mut heap = std::collections::BinaryHeap::new();
    let s = start.1 * n + start.0;
    cost[s] = 0.0;
    heap.push((0i64, s));
    let mut end = None;
    let far = (n as f32 * f.cell * 0.32).max(1500.0);
    while let Some((k, i)) = heap.pop() {
        if (-k) as f32 / 16.0 > cost[i] + 0.2 {
            continue;
        }
        let (x, y) = ((i % n) as i32, (i / n) as i32);
        let edge = x == 0 || y == 0 || x == n as i32 - 1 || y == n as i32 - 1;
        let open = f.sea - f.h[i] > need * 1.8 && f.point(x as usize, y as usize).distance(from) > far;
        if edge || open {
            end = Some(i);
            break;
        }
        for a in -1..=1 {
            for b in -1..=1 {
                let (p, q) = (x + a, y + b);
                if (a == 0 && b == 0) || p < 0 || q < 0 || p >= n as i32 || q >= n as i32 {
                    continue;
                }
                let j = q as usize * n + p as usize;
                let d = f.sea - f.h[j];
                if d < 0.3 {
                    continue;
                }
                // digging costs, shores are to be kept away from
                let step = ((a * a + b * b) as f32).sqrt();
                let c = cost[i] + step * (1.0 + (need - d).max(0.0) * 1.6 + (need * 1.6 - d).max(0.0) * 0.25);
                if c < cost[j] {
                    cost[j] = c;
                    back[j] = i;
                    heap.push((-(c * 16.0) as i64, j));
                }
            }
        }
    }
    let mut i = end?;
    let mut out = vec![];
    while i != usize::MAX {
        out.push(f.point(i % n, i / n));
        i = back[i];
    }
    out.reverse();
    out[0] = from;
    Some(super::geom::simplify(&out, f.cell * 1.5))
}

/// What a port of a size needs.
#[derive(Clone, Copy, Debug)]
pub struct PortNeeds {
    /// Quay length, depth of the land behind it, width of the basin in front, metres.
    pub quay: f32,
    pub deep: f32,
    pub basin: f32,
    /// Water at the quay.
    pub depth: f32,
}

/// How much of the seaward half circle is closed by land within three kilometres, 0 to 1. `v` points inland.
pub fn shelter(f: &Field, p: Vec2, u: Vec2, v: Vec2) -> f32 {
    let mut closed = 0.0;
    for i in 0..13 {
        let t = (i as f32 / 12.0 - 0.5) * std::f32::consts::PI;
        let d = -v * t.cos() + u * t.sin();
        if let Some(s) = (2..=20).find(|s| f.at(p + d * *s as f32 * 150.0).is_some_and(|(h, _)| h > f.sea + 0.2)) {
            closed += 1.0 - s as f32 / 24.0;
        }
    }
    closed / 13.0
}

/// The best shore for a port. The frame's `u` runs along the quay and `side` points inland.
pub fn port(f: &Field, need: PortNeeds, near: Vec2, others: &[Neighbour], heading: Option<f32>) -> Result<Found, String> {
    let sea = sea_reach(f);
    let n = f.n;
    // shore cells: dry, with sea next to them
    let mut shore = vec![];
    for y in 1..n - 1 {
        for x in 1..n - 1 {
            let i = y * n + x;
            if f.h[i] > f.sea + 0.2 && [i - 1, i + 1, i - n, i + n].iter().any(|j| sea[*j] > 0.3) {
                shore.push(f.point(x, y));
            }
        }
    }
    if shore.is_empty() {
        return Err("no water that a ship could reach is near here: a port needs a coast, a lake or a wide river; try another place or a larger search_km".into());
    }
    let thin = (shore.len() / 2500).max(1);
    let wet = |p: Vec2| f.at(p).is_some_and(|(h, _)| h < f.sea - 0.3);
    let score = |&(p, a): &(Vec2, f32)| -> Option<Found> {
        let u = heading_dir(a);
        // inland is the side with less water
        let v0 = Vec2::new(-u.y, u.x);
        let count = |v: Vec2| (0..15).filter(|i| wet(p + v * (40.0 + (i / 5) as f32 * need.basin * 0.5) + u * ((i % 5) as f32 - 2.0) * need.quay * 0.2)).count();
        let (a1, b1) = (count(v0), count(-v0));
        let side = if a1 <= b1 { 1.0 } else { -1.0 };
        let v = v0 * side;
        let hq = need.quay * 0.5;
        // the land behind the quay: level and dry; before it: water, as deep as may be
        let (mean, sd, worst, damp) = survey(f, p, u, v, [-hq, hq], [f.cell, need.deep])?;
        let (_, _, _, sea_share) = survey(f, p, u, v, [-hq, hq], [-need.basin, -f.cell])?;
        if sea_share < 0.55 || damp > 0.45 || worst > 45.0 {
            return None;
        }
        if !f.open(&Obb { c: p + v * need.deep * 0.5, half: Vec2::new(need.deep * 0.5, hq), angle: super::geom::seg_angle(u) }) {
            return None;
        }
        let (mut depth, mut reach, mut k) = (0.0f32, f32::MIN, 0.0f32);
        for i in 0..9 {
            for j in 1..=4 {
                let q = p + u * (i as f32 / 8.0 - 0.5) * need.quay - v * need.basin * j as f32 / 4.0;
                if let Some((x, y)) = f.index(q) {
                    let c = y * n + x;
                    depth += (f.sea - f.h[c]).clamp(0.0, need.depth);
                    reach = reach.max(sea[c]);
                    k += 1.0;
                }
            }
        }
        if reach < 1.0 {
            return None;
        }
        let depth = depth / k.max(1.0) / need.depth;
        let shelter = shelter(f, p, u, v);
        for q in others {
            let gap = super::geom::dist_point_seg(Vec2::from(q.at), p + v * need.deep * 0.5 - u * hq, p + v * need.deep * 0.5 + u * hq).0 - need.deep * 0.5 - q.radius;
            if gap < if q.kind == TOWN { -q.radius * 0.1 } else { 60.0 } {
                return None;
            }
        }
        let town = others.iter().filter(|q| q.kind == TOWN).map(|q| Vec2::from(q.at).distance(p) - q.radius).fold(f32::MAX, f32::min);
        let away = if town < f32::MAX { (town - need.deep * 0.8).max(0.0) / 1800.0 } else { near.distance(p) / 4000.0 };
        let q = 10.0 + depth * 3.2 + shelter * 2.4 - (reach < need.depth * 0.5) as i32 as f32 * 1.5 - damp * 6.0 - sd / 4.0 - worst / 16.0 - away * 1.8 - (mean - f.sea).max(0.0) / 14.0 - (1.0 - sea_share) * 3.0;
        Some(Found { o: p, dir: u, side, score: q, why: format!("{:.1} km from the centre; {:.0}% of the wanted depth is there already, {:.0}% sheltered, the way in is {reach:.0} m deep", p.distance(near) / 1000.0, depth * 100.0, shelter * 100.0) })
    };
    let headings: Vec<f32> = heading.map_or((0..12).map(|i| i as f32 * 15.0).collect(), |h| vec![h]);
    let spots: Vec<(Vec2, f32)> = shore.iter().step_by(thin).flat_map(|p| headings.iter().map(move |h| (*p, *h))).collect();
    spots.par_iter().filter_map(score).max_by(|a, b| a.score.total_cmp(&b.score)).ok_or_else(|| "the shores near here are too steep, too short or too shallow for a port of this size: try a smaller size or another place".into())
}

/// A place for an industrial zone `w` along its road and `d` deep: level, dry, beside the port or the airport if there
/// is one, else down wind of the town.
#[allow(clippy::too_many_arguments)]
pub fn industry(f: &Field, w: f32, d: f32, near: Vec2, beside: Option<Neighbour>, others: &[Neighbour], wind_from: f32) -> Result<Found, String> {
    let lee = -heading_dir(wind_from);
    let reach = f.cell * f.n as f32 * 0.5;
    let step = (reach / 30.0).max(80.0);
    let m = (reach / step) as i32;
    let aim = beside.map_or(near, |b| Vec2::from(b.at));
    let score = |&(i, j, h): &(i32, i32, i32)| -> Option<Found> {
        let o = aim + Vec2::new(i as f32, j as f32) * step;
        let u = heading_dir(h as f32 * 22.5);
        let v = Vec2::new(-u.y, u.x);
        let (mean, sd, worst, wet) = survey(f, o, u, v, [-w * 0.5, w * 0.5], [-d * 0.5, d * 0.5])?;
        if wet > 0.02 || worst > 40.0 || mean < f.sea + 1.5 {
            return None;
        }
        let foot = Obb { c: o, half: Vec2::new(d * 0.5, w * 0.5), angle: super::geom::seg_angle(u) };
        let mut q = 10.0 - sd / 2.5 - worst / 9.0;
        let mut say = String::new();
        for n in others {
            let gap = foot.distance(Vec2::from(n.at)) - n.radius;
            if gap < if n.kind == TOWN { 120.0 } else { 40.0 } {
                return None;
            }
            if n.kind == TOWN {
                let dir = (o - Vec2::from(n.at)).normalize_or(lee);
                q += dir.dot(lee) * 1.6 - (gap - 500.0).abs() / 1500.0;
                say = format!(", {:.1} km from the town", gap / 1000.0);
            }
        }
        if !f.open(&foot) {
            return None;
        }
        if let Some(b) = beside {
            let gap = foot.distance(Vec2::from(b.at)) - b.radius;
            q -= gap.max(0.0) / 260.0;
            say = format!(", {gap:.0} m from its neighbour{say}");
        }
        Some(Found { o, dir: u, side: 1.0, score: q, why: format!("the ground varies by {worst:.0} m{say}") })
    };
    let mut spots = vec![];
    for i in -m..=m {
        for j in -m..=m {
            for h in 0..8 {
                spots.push((i, j, h));
            }
        }
    }
    spots.par_iter().filter_map(score).max_by(|a, b| a.score.total_cmp(&b.score)).ok_or_else(|| "no level, dry ground for an industrial zone of this size near here: try a smaller size or another place".into())
}
