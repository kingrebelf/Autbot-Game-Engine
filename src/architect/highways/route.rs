//! Where a road runs: the way over the land that costs least by the rules of its kind.
//!
//! The land is read through `Tiles`, a cache that fills in where the search goes, so a road of a hundred kilometres
//! costs what its corridor costs. The search runs twice: over a coarse grid from end to end, then over a fine one
//! within reach of the coarse way. A state is a cell and the heading it was entered with, so that bends have a
//! price; moves go up to three cells out, so headings are fine enough for a road to follow a contour.

use super::Kind;
use crate::architect::geom;
use crate::architect::terrain::Ground;
use glam::Vec2;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

const TILE: usize = 48;
type Tile = Box<([f32; TILE * TILE], [f32; TILE * TILE])>;

/// Ground heights and water levels on a grid of `cell` metres, read a tile at a time.
pub struct Tiles<'a> {
    g: &'a dyn Ground,
    pub cell: f32,
    index: RefCell<HashMap<(i32, i32), usize>>,
    tiles: RefCell<Vec<Tile>>,
    /// the tile read last: the next read is nearly always in it
    last: Cell<(i32, i32, usize)>,
}

impl<'a> Tiles<'a> {
    pub fn new(g: &'a dyn Ground, cell: f32) -> Self {
        Tiles { g, cell, index: Default::default(), tiles: Default::default(), last: Cell::new((i32::MAX, i32::MAX, 0)) }
    }
    /// Height and water level at a grid point.
    pub fn at(&self, i: i32, j: i32) -> (f32, f32) {
        let t = TILE as i32;
        let key = (i.div_euclid(t), j.div_euclid(t));
        let k = (j.rem_euclid(t) * t + i.rem_euclid(t)) as usize;
        let last = self.last.get();
        let slot = if (last.0, last.1) == key { Some(last.2) } else { self.index.borrow().get(&key).copied() };
        let slot = slot.unwrap_or_else(|| {
            let mut x: Tile = Box::new(([0.0; TILE * TILE], [0.0; TILE * TILE]));
            let o = Vec2::new((key.0 * t) as f32, (key.1 * t) as f32) * self.cell;
            let (h, w) = &mut *x;
            self.g.fill_grid(o, self.cell, TILE, h, w);
            self.tiles.borrow_mut().push(x);
            let i = self.tiles.borrow().len() - 1;
            self.index.borrow_mut().insert(key, i);
            i
        });
        self.last.set((key.0, key.1, slot));
        let x = &self.tiles.borrow()[slot];
        (x.0[k], x.1[k])
    }
    pub fn height(&self, p: Vec2) -> f32 {
        let q = p / self.cell;
        let f = q.floor();
        let (i, j, t) = (f.x as i32, f.y as i32, q - f);
        let h = |a: i32, b: i32| self.at(a, b).0;
        let a = h(i, j) + (h(i + 1, j) - h(i, j)) * t.x;
        let b = h(i, j + 1) + (h(i + 1, j + 1) - h(i, j + 1)) * t.x;
        a + (b - a) * t.y
    }
    pub fn wet(&self, p: Vec2) -> bool {
        let q = (p / self.cell).round();
        let (h, w) = self.at(q.x as i32, q.y as i32);
        h < w + 0.3
    }
    /// Steepness (rise over run) over about `d` metres.
    pub fn slope(&self, p: Vec2, d: f32) -> f32 {
        let h = |v: Vec2| self.height(p + v);
        Vec2::new(h(Vec2::X * d) - h(-Vec2::X * d), h(Vec2::Y * d) - h(-Vec2::Y * d)).length() / (2.0 * d)
    }
}

/// What a road keeps clear of, and what draws it.
#[derive(Default, Clone)]
pub struct Obstacles {
    /// circles no road runs through (a town, a runway), except within `free` of its own ends
    pub shut: Vec<(Vec2, f32)>,
    /// grounds that nothing crosses but a road that ends on them (ports, airports, works)
    pub barred: Vec<(Vec2, f32)>,
    /// roads to stay apart from: line, how far, how strongly
    pub apart: Vec<(Vec<Vec2>, f32, f32)>,
    /// roads to join and share
    pub share: Vec<Vec<Vec2>>,
    pub seed: u64,
}

const MOVES: [(i32, i32); 32] = [
    (1, 0), (3, 1), (2, 1), (3, 2), (1, 1), (2, 3), (1, 2), (1, 3), (0, 1), (-1, 3), (-1, 2), (-2, 3), (-1, 1), (-3, 2), (-2, 1), (-3, 1),
    (-1, 0), (-3, -1), (-2, -1), (-3, -2), (-1, -1), (-2, -3), (-1, -2), (-1, -3), (0, -1), (1, -3), (1, -2), (2, -3), (1, -1), (3, -2), (2, -1), (3, -1),
];

#[derive(PartialEq)]
struct Node(f32, f32, u32);
impl Eq for Node {}
impl Ord for Node {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0)
    }
}
impl PartialOrd for Node {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Marks the grid cells within `r` of a line with the distance, in cells.
fn paint(line: &[Vec2], r: f32, cell: f32, window: (Vec2, Vec2), mut f: impl FnMut((i32, i32), f32)) {
    for w in line.windows(2) {
        let lo = ((w[0].min(w[1]) - r).max(window.0) / cell).floor().as_ivec2();
        let hi = ((w[0].max(w[1]) + r).min(window.1) / cell).ceil().as_ivec2();
        for j in lo.y..=hi.y {
            for i in lo.x..=hi.x {
                let d = geom::dist_point_seg(Vec2::new(i as f32, j as f32) * cell, w[0], w[1]).0;
                if d <= r {
                    f((i, j), d);
                }
            }
        }
    }
}

struct Pass<'a> {
    t: &'a Tiles<'a>,
    k: &'a Kind,
    ob: &'a Obstacles,
    /// cells it may use, row by row from `lo` (the second pass)
    band: Option<Vec<bool>>,
    lo: (i32, i32),
    hi: (i32, i32),
    pops: usize,
}

impl Pass<'_> {
    /// Least-cost way from a to b. `da`, `db`: headings it should leave a and reach b with.
    fn run(&self, a: Vec2, b: Vec2, da: Option<Vec2>, db: Option<Vec2>) -> Option<(Vec<Vec2>, f32)> {
        let cell = self.t.cell;
        let k = self.k;
        let snap = |p: Vec2| ((p.x / cell).round() as i32, (p.y / cell).round() as i32);
        let (s, g) = (snap(a), snap(b));
        if s == g {
            return Some((vec![a, b], a.distance(b)));
        }
        let ends = [a, b];
        // costs that belong to a cell, worked out when it is first looked at
        let wide = (self.hi.0 - self.lo.0 + 1) as usize;
        let tall = (self.hi.1 - self.lo.1 + 1) as usize;
        let slot = |c: (i32, i32)| (c.0 >= self.lo.0 && c.1 >= self.lo.1 && c.0 <= self.hi.0 && c.1 <= self.hi.1).then(|| (c.1 - self.lo.1) as usize * wide + (c.0 - self.lo.0) as usize);
        let mut near = vec![1.0f32; wide * tall];
        let window = ((Vec2::new(self.lo.0 as f32, self.lo.1 as f32) - 1.0) * cell, (Vec2::new(self.hi.0 as f32, self.hi.1 as f32) + 1.0) * cell);
        for (line, r, w) in &self.ob.apart {
            // a line this far off needs no more detail than this
            paint(&geom::resample(line, (r * 0.4).max(cell)), *r, cell, window, |c, d| {
                if let Some(e) = slot(c).map(|i| &mut near[i]) {
                    *e = e.max(1.0 + w * (1.0 - d / r));
                }
            });
        }
        // a parallel road is only in the way where the two do not start or end together
        for (i, e) in near.iter_mut().enumerate().filter(|(_, e)| **e > 1.0) {
            let p = Vec2::new((self.lo.0 + (i % wide) as i32) as f32, (self.lo.1 + (i / wide) as i32) as f32) * cell;
            let d = ends.iter().map(|q| q.distance(p)).fold(f32::MAX, f32::min);
            *e = 1.0 + (*e - 1.0) * (d / 400.0).clamp(0.0, 1.0);
        }
        for line in &self.ob.share {
            paint(line, cell * 0.8, cell, window, |c, _| {
                if let Some(i) = slot(c) {
                    near[i] = 0.35;
                }
            });
        }
        let mut idx = vec![u32::MAX; wide * tall];
        let mut cells: Vec<((i32, i32), f32, f32, f32)> = vec![]; // cell, height, water depth, factor
        let mut cost: Vec<[f32; 32]> = vec![];
        let mut prev: Vec<[u32; 32]> = vec![];
        let seed = self.ob.seed;
        let mut look = |c: (i32, i32), cells: &mut Vec<((i32, i32), f32, f32, f32)>, cost: &mut Vec<[f32; 32]>, prev: &mut Vec<[u32; 32]>| -> Option<u32> {
            let at = slot(c)?;
            if idx[at] != u32::MAX {
                return Some(idx[at]);
            }
            if self.band.as_ref().is_some_and(|b| !b[at]) {
                return None;
            }
            let (h, w) = self.smooth(c);
            let p = Vec2::new(c.0 as f32, c.1 as f32) * cell;
            let mut m = near[at];
            if k.wander > 0.0 {
                m *= 1.0 + k.wander * 0.9 * geom::value_noise(p.x / k.wander_m.max(cell * 2.0), p.y / k.wander_m.max(cell * 2.0), seed);
            }
            for (q, r) in &self.ob.shut {
                let d = p.distance(*q);
                if d < *r {
                    // its own town: only the way straight out
                    let own = ends.iter().any(|e| e.distance(*q) < r * 1.15);
                    m += if own { 3.0 + 14.0 * (1.0 - d / r) } else { 200.0 };
                }
            }
            for (q, r) in &self.ob.barred {
                let d = p.distance(*q);
                if d < *r {
                    m += if ends.iter().any(|e| e.distance(*q) < *r) { 3.0 + 14.0 * (1.0 - d / r) } else { 2000.0 };
                }
            }
            idx[at] = cells.len() as u32;
            cells.push((c, h, w - h, m));
            cost.push([f32::MAX; 32]);
            prev.push([u32::MAX; 32]);
            Some(cells.len() as u32 - 1)
        };
        let dir_cost = |d: Vec2, want: Option<Vec2>| want.map(|w| (1.0 - d.normalize_or_zero().dot(w.normalize_or_zero())) * (60.0 + k.turn_cost * 12.0)).unwrap_or(0.0);
        let gmax = k.grade_pct / 100.0;
        // cost of a metre from one cell to the next, bends apart
        let metre = |h0: f32, h1: f32, len: f32, to: (i32, i32), water: f32| {
            let gr = (h1 - h0).abs() / len;
            let mut per = 1.0 + k.grade_cost * (gr / gmax).powi(2) * 0.12;
            if gr > gmax {
                per += k.grade_cost * 1.4 * (gr / gmax - 1.0) + 1.5;
            }
            if k.contour > 0.0 && water == 0.0 {
                // running along a slope opens the view and costs no climb
                per -= k.contour * 0.3 * (1.0 - (gr / gmax).min(1.0)) * (self.t.slope(Vec2::new(to.0 as f32, to.1 as f32) * cell, cell * 1.5) / 0.25).min(1.0);
            }
            per.max(0.3) + k.water_cost * water
        };
        // what is left to go from each cell, bends apart: a plain search from the far end that steers the real one
        let s0 = look(s, &mut cells, &mut cost, &mut prev)?;
        let g0 = look(g, &mut cells, &mut cost, &mut prev)?;
        let mut left: Vec<f32> = vec![f32::MAX; cells.len()];
        left[g0 as usize] = 0.0;
        let mut heap = BinaryHeap::from([Node(0.0, 0.0, g0)]);
        let mut limit = f32::MAX;
        while let Some(Node(c, _, i)) = heap.pop() {
            if c > limit {
                break;
            }
            if c > left[i as usize] {
                continue;
            }
            if i == s0 {
                limit = c * 1.12 + cell * 12.0;
            }
            let (at, h0, _, _) = cells[i as usize];
            for (mx, mz) in [(1, 0), (0, 1), (-1, 0), (0, -1), (2, 1), (1, 2), (-1, 2), (-2, 1), (-2, -1), (-1, -2), (1, -2), (2, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)] {
                let Some(n) = look((at.0 + mx, at.1 + mz), &mut cells, &mut cost, &mut prev) else { continue };
                let n = n as usize;
                if left.len() < cells.len() {
                    left.resize(cells.len(), f32::MAX);
                }
                let (to, h1, deep, m) = cells[n];
                let len = ((mx * mx + mz * mz) as f32).sqrt() * cell;
                let v = c + len * m * metre(h0, h1, len, to, if deep > 0.0 { 1.0 } else { 0.0 });
                if v < left[n] {
                    left[n] = v;
                    heap.push(Node(v, v, n as u32));
                }
            }
        }
        if limit == f32::MAX {
            return None;
        }
        let ahead = |i: usize| left.get(i).copied().unwrap_or(f32::MAX).min(limit * 1.2);
        let mut heap = BinaryHeap::new();
        for (d, m) in MOVES.iter().enumerate() {
            let c0 = dir_cost(Vec2::new(m.0 as f32, m.1 as f32), da);
            cost[s0 as usize][d] = c0;
            heap.push(Node(c0 + ahead(s0 as usize), c0, s0 * 32 + d as u32));
        }
        let mut pops = 0;
        // the last few bends of a zigzag count more: a switchback should run a good way before it turns
        let hair = k.hairpin_m > 0.0;
        let mut found = None;
        while let Some(Node(_, g0, st)) = heap.pop() {
            let (ci, d) = ((st / 32) as usize, (st % 32) as usize);
            if g0 > cost[ci][d] {
                continue;
            }
            let (c, h0, _, _) = cells[ci];
            if c == g {
                found = Some(st);
                break;
            }
            pops += 1;
            if pops > self.pops {
                break;
            }
            for turn in -5i32..=5 {
                let nd = (d as i32 + turn).rem_euclid(32) as usize;
                let (mx, mz) = MOVES[nd];
                let nc = (c.0 + mx, c.1 + mz);
                let Some(ni) = look(nc, &mut cells, &mut cost, &mut prev) else { continue };
                let ni = ni as usize;
                let (_, h1, deep, m) = cells[ni];
                let len = ((mx * mx + mz * mz) as f32).sqrt() * cell;
                let mut m = m;
                let mut water = if deep > 0.0 { 1.0 } else { 0.0 };
                // a long move also counts what it passes over
                if mx.abs() + mz.abs() >= 3 {
                    let mid = (c.0 + (mx as f32 * 0.5).round() as i32, c.1 + (mz as f32 * 0.5).round() as i32);
                    if let Some(q) = look(mid, &mut cells, &mut cost, &mut prev) {
                        m = m.max(cells[q as usize].3).max((m + cells[q as usize].3) * 0.5);
                        if cells[q as usize].2 > 0.0 {
                            water = (water + 1.0f32).min(1.0);
                        }
                    }
                }
                let per = metre(h0, h1, len, nc, water);
                let bend = turn.unsigned_abs() as f32 * 11.25;
                let mut t = k.turn_cost * bend * bend * 0.012 * (30.0 / len).min(1.5);
                if hair && bend > 40.0 {
                    t += 14.0;
                }
                let ng = g0 + len * per * m + t + if nc == g { dir_cost(Vec2::new(mx as f32, mz as f32), db.map(|v| -v)) } else { 0.0 };
                if ng < cost[ni][nd] {
                    cost[ni][nd] = ng;
                    prev[ni][nd] = st;
                    heap.push(Node(ng + ahead(ni), ng, (ni * 32 + nd) as u32));
                }
            }
        }
        let mut st = found?;
        let total = cost[(st / 32) as usize][(st % 32) as usize];
        let mut out = vec![];
        while st != u32::MAX {
            let c = cells[(st / 32) as usize].0;
            out.push(Vec2::new(c.0 as f32, c.1 as f32) * cell);
            st = prev[(st / 32) as usize][(st % 32) as usize];
        }
        out.reverse();
        out[0] = a;
        *out.last_mut().unwrap() = b;
        Some((out, total))
    }

    /// Ground at a cell as the road's kind sees it: hills it would cut through evened out.
    fn smooth(&self, c: (i32, i32)) -> (f32, f32) {
        let (h, w) = self.t.at(c.0, c.1);
        let r = (self.k.smooth_m / self.t.cell).round() as i32;
        if r < 1 || h < w {
            return (h, w);
        }
        let step = (r / 2).max(1);
        let (mut sum, mut n) = (0.0, 0.0);
        for j in -2..=2i32 {
            for i in -2..=2i32 {
                let k = 1.0 / (1.0 + (i * i + j * j) as f32);
                let (a, b) = self.t.at(c.0 + i * step, c.1 + j * step);
                sum += a.max(b) * k;
                n += k;
            }
        }
        (sum / n, w)
    }
}

/// Route a road. Returns its path and its cost (metres of easy road).
#[allow(clippy::too_many_arguments)]
pub fn route(g: &dyn Ground, fine: &Tiles, k: &Kind, a: Vec2, b: Vec2, da: Option<Vec2>, db: Option<Vec2>, ob: &Obstacles) -> Option<(Vec<Vec2>, f32)> {
    let dist = a.distance(b);
    let margin = (dist * 0.45).clamp(300.0, 25_000.0);
    let window = |cell: f32| {
        let (lo, hi) = (((a.min(b) - margin) / cell).floor().as_ivec2(), ((a.max(b) + margin) / cell).ceil().as_ivec2());
        ((lo.x, lo.y), (hi.x, hi.y))
    };
    if dist < fine.cell * 110.0 {
        let (lo, hi) = window(fine.cell);
        return Pass { t: fine, k, ob, band: None, lo, hi, pops: 1_500_000 }.run(a, b, da, db);
    }
    let cc = (dist / 110.0).max(fine.cell * 2.0);
    let coarse = Tiles::new(g, cc);
    let (lo, hi) = window(cc);
    // over the coarse grid the grade is an average: ask for a little less than the kind allows
    let ck = Kind { grade_pct: k.grade_pct * 0.9, smooth_m: 0.0, hairpin_m: 0.0, turn_cost: k.turn_cost * 0.4, ..k.clone() };
    let (way, _) = Pass { t: &coarse, k: &ck, ob, band: None, lo, hi, pops: 1_500_000 }.run(a, b, da, db)?;
    // long ways are refined a stretch at a time, meeting on the coarse way with its heading
    let reach = (cc * 3.0).max(220.0);
    let len = geom::poly_len(&way);
    let parts = (len / 9000.0).ceil().max(1.0) as usize;
    let soft = geom::resample(&way, cc * 2.0);
    let slen = geom::poly_len(&soft);
    let (mut out, mut total): (Vec<Vec2>, f32) = (vec![a], 0.0);
    for q in 0..parts {
        let (s0, s1) = (slen * q as f32 / parts as f32, slen * (q + 1) as f32 / parts as f32);
        let (p0, t0) = if q == 0 { (a, da) } else { let (p, t) = geom::poly_at(&soft, s0); (p, Some(t)) };
        let (p1, t1) = if q + 1 == parts { (b, db) } else { let (p, t) = geom::poly_at(&soft, s1); (p, Some(-t)) };
        let mut line = vec![p0];
        let n = ((s1 - s0) / cc).ceil().max(1.0) as usize;
        line.extend((1..n).map(|i| geom::poly_at(&soft, s0 + (s1 - s0) * i as f32 / n as f32).0));
        line.push(p1);
        let (lo, hi) = crate::architect::junctions::bounds(&line);
        let (lo, hi) = (((lo - reach) / fine.cell).floor().as_ivec2(), ((hi + reach) / fine.cell).ceil().as_ivec2());
        let wide = (hi.x - lo.x + 1) as usize;
        let mut band = vec![false; wide * (hi.y - lo.y + 1) as usize];
        paint(&line, reach, fine.cell, (Vec2::MIN, Vec2::MAX), |c, _| {
            if c.0 >= lo.x && c.1 >= lo.y && c.0 <= hi.x && c.1 <= hi.y {
                band[(c.1 - lo.y) as usize * wide + (c.0 - lo.x) as usize] = true;
            }
        });
        let pass = Pass { t: fine, k, ob, band: Some(band), lo: (lo.x, lo.y), hi: (hi.x, hi.y), pops: 4_000_000 };
        let (way, c) = pass.run(p0, p1, t0, t1)?;
        out.extend_from_slice(&way[1..]);
        total += c;
    }
    Some((out, total))
}
