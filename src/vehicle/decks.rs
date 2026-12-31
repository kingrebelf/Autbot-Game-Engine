//! Drawn road surfaces that vehicles drive on.
//!
//! The architect draws a road as its own mesh (a kit entity, `data.kit.r`): a crowned carriageway
//! above the graded ground, including decks that span water or valleys. Terrain alone would put
//! cars under the drawn road there (sunk into it at the Light level, and at the Rigid level sliding down the bank
//! under the deck until they stuck). Here the road meshes are rasterised once into a sparse height grid, and the
//! ground the vehicles see (`world::site_ground`) is the higher of the terrain and the drawn road.
//!
//! What is paved between the streets and the houses (forecourts, drives, car parks: `data.kit.y`) lies a few centimetres
//! above the ground too, and up to a hand's breadth on a slope: without it people stood in it to the ankles.
//!
//! The grid is rebuilt when the architect's plans change (a settlement built or cleared) or a scene is loaded.
//! The bridges of highways (`data.kit.h`) are a layer of their own, so that a car goes under an overpass as well as
//! over it: who asks says from what height (`from_height`), and a deck well over that is not ground.

use super::grip::Under;
use glam::{DVec3, Vec2};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

/// Grid cell, metres.
pub const CELL: f64 = 1.0;
const TILE: usize = 64;

/// Bumped when a scene is loaded (engine.rs), so the grid is rebuilt from the entities it brought.
pub static SCENE_EPOCH: AtomicU64 = AtomicU64::new(0);

pub fn scene_loaded() {
    SCENE_EPOCH.fetch_add(1, Ordering::Relaxed);
}

thread_local! {
    static FROM: Cell<f64> = const { Cell::new(f64::INFINITY) };
}
/// A deck up to this far above the height asked from is still stood on.
const UP: f64 = 1.3;

/// Run `f` with the ground seen from height `y` (site frame): bridges over that height are not in the way.
pub fn from_height<R>(y: f64, f: impl FnOnce() -> R) -> R {
    let old = FROM.with(|c| c.replace(y));
    let r = f();
    FROM.with(|c| c.set(old));
    r
}

pub fn asked_from() -> f64 {
    FROM.with(|c| c.get())
}

type Tiles<T> = rustc_hash::FxHashMap<(i32, i32), Box<[T]>>;

/// Road surfaces, none over another.
#[derive(Default)]
struct Layer {
    h: Tiles<f32>,
    /// what the road is made of there (`grip::Under`)
    made: Tiles<u8>,
}

/// side of the squares the outermost strips are filed under, metres
const RIM: f32 = 2.0;

fn cell(tiles: &Tiles<f32>, i: i64, j: i64) -> f32 {
    let (ti, tj) = (i.div_euclid(TILE as i64) as i32, j.div_euclid(TILE as i64) as i32);
    match tiles.get(&(ti, tj)) {
        Some(t) => t[(j.rem_euclid(TILE as i64) as usize) * TILE + i.rem_euclid(TILE as i64) as usize],
        None => f32::NAN,
    }
}

#[derive(Default)]
pub struct Decks {
    /// roads on the ground, and the decks of highway bridges
    tiles: Layer,
    over: Layer,
    /// the pavements, carried on over the road beside them, and how far behind the foot of its kerb a place is: a cell
    /// is far wider than a kerb, so the road (carried on under the pavement) and the pavement are kept apart
    walk: Tiles<f32>,
    behind: Tiles<f32>,
    /// the outermost strips of roads and paving as they are drawn, with the shoulders by which they run down into the ground
    /// (far too steep and narrow for a cell), and which of them touch each square of `RIM` metres: people cross them on foot
    rim: Vec<[[f32; 3]; 3]>,
    /// (the last link of each square, plus one; a link is a triangle and the link before it)
    rim_at: Tiles<u32>,
    links: Vec<(u32, u32)>,
    /// what it was built from: (body, architect plans generation, scene epoch)
    pub key: (usize, u64, u64),
    pub roads: usize,
    /// pieces of paving round the houses
    pub yards: usize,
    pub cells: usize,
    pub build_ms: f64,
}

impl Decks {
    fn put(&mut self, over: bool, i: i64, j: i64, h: f32, under: Under) {
        let (ti, tj) = (i.div_euclid(TILE as i64) as i32, j.div_euclid(TILE as i64) as i32);
        let l = if over { &mut self.over } else { &mut self.tiles };
        let t = l.h.entry((ti, tj)).or_insert_with(|| vec![f32::NAN; TILE * TILE].into_boxed_slice());
        let k = (j.rem_euclid(TILE as i64) as usize) * TILE + i.rem_euclid(TILE as i64) as usize;
        if t[k].is_nan() {
            self.cells += 1;
        } else if h <= t[k] {
            return;
        }
        t[k] = h;
        l.made.entry((ti, tj)).or_insert_with(|| vec![0; TILE * TILE].into_boxed_slice())[k] = under as u8;
    }

    /// Keep the highest at a cell of one of the kerb's two grids.
    fn raise(tiles: &mut Tiles<f32>, i: i64, j: i64, h: f32) {
        let n = TILE as i64;
        let t = tiles.entry((i.div_euclid(n) as i32, j.div_euclid(n) as i32)).or_insert_with(|| vec![f32::NAN; TILE * TILE].into_boxed_slice());
        let v = &mut t[(j.rem_euclid(n) * n + i.rem_euclid(n)) as usize];
        *v = v.max(h);
    }

    /// What the drawn road at (x, z) is made of (where `height` finds one).
    pub fn under(&self, x: f64, z: f64) -> Under {
        let low = Self::sample(&self.tiles.h, x, z);
        let l = if self.bridge(x, z).is_some_and(|b| low.is_none_or(|a| b >= a)) { &self.over } else { &self.tiles };
        let (i, j) = ((x / CELL).floor() as i64, (z / CELL).floor() as i64);
        // (a point at the edge may lie in a cell whose centre is off the road: ask its neighbours)
        let (di, dj) = (if (x / CELL).fract().rem_euclid(1.0) < 0.5 { -1 } else { 1 }, if (z / CELL).fract().rem_euclid(1.0) < 0.5 { -1 } else { 1 });
        let (i, j) = [(i, j), (i + di, j), (i, j + dj), (i + di, j + dj)].into_iter().find(|c| !cell(&l.h, c.0, c.1).is_nan()).unwrap_or((i, j));
        let n = TILE as i64;
        l.made.get(&(i.div_euclid(n) as i32, j.div_euclid(n) as i32)).map_or(Under::Asphalt, |t| Under::of_index(t[(j.rem_euclid(n) * n + i.rem_euclid(n)) as usize]))
    }

    pub fn is_empty(&self) -> bool {
        self.tiles.h.is_empty() && self.over.h.is_empty()
    }

    /// Height of the drawn road at (x, z) in the site frame, if a road is drawn there: bilinear between the cell
    /// centres that hold one.
    pub fn height(&self, x: f64, z: f64) -> Option<f64> {
        // over a kerb a wheel comes up within the length its radius takes
        const CLIMB: f64 = 0.27;
        let mut low = Self::sample(&self.tiles.h, x, z);
        if let (Some(road), Some(d)) = (low, Self::sample(&self.behind, x, z).filter(|d| *d > 0.0)) {
            let walk = Self::sample(&self.walk, x, z).unwrap_or(road);
            low = Some(road + (walk - road) * (d / CLIMB).min(1.0));
        }
        match (low, self.bridge(x, z)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Where a shoe stands at (x, z) if a road is drawn there or beside it, over ground of height `g`: at the edge of the
    /// road it follows the shoulder that is drawn, down to the ground. (`height` carries the road on at its full height for up
    /// to a cell: right for a wheel on the edge, but people beside a sand street hung a hand and more over it.)
    pub fn stand(&self, x: f64, z: f64, g: f64) -> Option<f64> {
        let top = self.height(x, z);
        if self.bridge(x, z).is_some() {
            return top;
        }
        let (i, j) = ((x / CELL - 0.5).floor() as i64, (z / CELL - 0.5).floor() as i64);
        let road = |i, j| !cell(&self.tiles.h, i, j).is_nan();
        if road(i, j) && road(i + 1, j) && road(i, j + 1) && road(i + 1, j + 1) {
            return top;
        }
        match self.edge(x as f32, z as f32) {
            Some(h) => Some((h as f64).max(g)),
            None => top.filter(|_| road((x / CELL).floor() as i64, (z / CELL).floor() as i64)),
        }
    }

    /// The highest of the outermost strips at a place.
    fn edge(&self, x: f32, z: f32) -> Option<f32> {
        let q = Vec2::new(x, z);
        let (i, j, n) = ((x / RIM).floor() as i32, (z / RIM).floor() as i32, TILE as i32);
        let last = self.rim_at.get(&(i.div_euclid(n), j.div_euclid(n)))?[(j.rem_euclid(n) * n + i.rem_euclid(n)) as usize];
        std::iter::successors(self.links.get((last as usize).wrapping_sub(1)), |l| self.links.get((l.1 as usize).wrapping_sub(1)))
            .filter_map(|&(k, _)| {
                let [a, b, c] = self.rim[k as usize];
                let p = |v: [f32; 3]| Vec2::new(v[0], v[2]) - q;
                let (pa, pb, pc) = (p(a), p(b), p(c));
                let area = (pb - pa).perp_dot(pc - pa);
                let (w0, w1) = (pb.perp_dot(pc) / area, pc.perp_dot(pa) / area);
                let w2 = 1.0 - w0 - w1;
                (w0.min(w1).min(w2) >= -1e-3).then_some(a[1] * w0 + b[1] * w1 + c[1] * w2)
            })
            .reduce(f32::max)
    }

    /// Keep a triangle of an outermost strip for people on foot.
    fn add_rim(&mut self, a: DVec3, b: DVec3, c: DVec3) {
        let (lo, hi) = (a.min(b).min(c), a.max(b).max(c));
        if (b - a).with_y(0.0).cross((c - a).with_y(0.0)).length() < 1e-4 || hi.x - lo.x > 400.0 || hi.z - lo.z > 400.0 {
            return;
        }
        let k = self.rim.len() as u32;
        self.rim.push([a, b, c].map(|v| v.as_vec3().to_array()));
        let at = |v: f64| (v / RIM as f64).floor() as i32;
        let n = TILE as i32;
        for j in at(lo.z)..=at(hi.z) {
            for i in at(lo.x)..=at(hi.x) {
                let t = self.rim_at.entry((i.div_euclid(n), j.div_euclid(n))).or_insert_with(|| vec![0; TILE * TILE].into_boxed_slice());
                let last = &mut t[(j.rem_euclid(n) * n + i.rem_euclid(n)) as usize];
                self.links.push((k, *last));
                *last = self.links.len() as u32;
            }
        }
    }

    /// The deck of a highway bridge there, unless it is overhead (`from_height`).
    pub fn bridge(&self, x: f64, z: f64) -> Option<f64> {
        Self::sample(&self.over.h, x, z).filter(|h| *h <= asked_from() + UP)
    }

    fn sample(tiles: &Tiles<f32>, x: f64, z: f64) -> Option<f64> {
        if tiles.is_empty() {
            return None;
        }
        let fx = x / CELL - 0.5;
        let fz = z / CELL - 0.5;
        let (i, j) = (fx.floor() as i64, fz.floor() as i64);
        let (tx, tz) = (fx - i as f64, fz - j as f64);
        let mut sum = 0.0;
        let mut wsum = 0.0;
        for (di, dj, w) in [(0, 0, (1.0 - tx) * (1.0 - tz)), (1, 0, tx * (1.0 - tz)), (0, 1, (1.0 - tx) * tz), (1, 1, tx * tz)] {
            let h = cell(tiles, i + di, j + dj);
            if !h.is_nan() && w > 1e-6 {
                sum += h as f64 * w;
                wsum += w;
            }
        }
        // a point at the very edge of a road (less than a quarter of its neighbourhood covered) is off it
        (wsum > 0.25).then(|| sum / wsum)
    }

    /// Rasterise one triangle of a road surface (site frame): every cell whose centre lies in it gets the
    /// triangle's height there (the highest when several cover it).
    pub fn add_triangle(&mut self, a: DVec3, b: DVec3, c: DVec3, under: Under) {
        self.triangle(false, a, b, c, under);
    }

    fn triangle(&mut self, over: bool, a: DVec3, b: DVec3, c: DVec3, under: Under) {
        cells_in(a, b, c, |i, j, h| self.put(over, i, j, h, under));
    }

    /// Rasterise a road kit's rows (`rows[i][j]`, the points across the road at offset `offsets[j]`, already in the
    /// site frame). Only the carriageway and sidewalks are taken (|offset| up to the half width + 0.3 m): the verges
    /// and banks beyond are not driven on.
    pub fn add_rows(&mut self, rows: &[Vec<DVec3>], offsets: &[f32], half_width: f32, under: Under) {
        // Where a kerb stands: (its foot, its top, the back of the pavement). The road is carried on under the pavement
        // and the pavement `REACH` out over the road, so that each is whole in every cell that is blended at the kerb.
        const REACH: f32 = 1.5;
        let mut kerbs = vec![];
        for j in 1..offsets.len().saturating_sub(1) {
            let (top, l, r) = (offsets[j].abs(), offsets[j - 1].abs(), offsets[j + 1].abs());
            let (foot, back) = if l < r { (j - 1, j + 1) } else { (j + 1, j - 1) };
            let up = rows.iter().filter(|w| w.len() == offsets.len()).any(|w| w[j].y - w[foot].y > 0.05);
            // (a kerb's face is a hand wide at most, with its foot on the side of the road's middle: the crown of a wide
            // road is higher than what lies beside it as well)
            let face = top - l.min(r);
            if up && face > 0.0 && face < 0.3 && l.max(r) - top > 0.6 && l.max(r) <= half_width + 0.3 {
                kerbs.push((foot, j, back));
            }
        }
        let keep: Vec<bool> = offsets.windows(2).enumerate().map(|(j, w)| (w[0] + w[1]).abs() * 0.5 <= half_width + 0.3 && !kerbs.iter().any(|k| k.1 == j || k.1 == j + 1)).collect();
        // (a shoulder or bank)
        let outer = |j: usize| (offsets[j] + offsets[j + 1]).abs() * 0.5 > half_width + 0.3;
        for r in rows.windows(2) {
            let (ra, rb) = (&r[0], &r[1]);
            for (j, k) in keep.iter().enumerate() {
                if j + 1 >= ra.len() || j + 1 >= rb.len() {
                    continue;
                }
                if outer(j) || j == 0 || j + 2 == offsets.len() || outer(j - 1) || outer(j + 1) {
                    self.add_rim(ra[j], ra[j + 1], rb[j + 1]);
                    self.add_rim(ra[j], rb[j + 1], rb[j]);
                }
                if !k {
                    continue;
                }
                self.add_triangle(ra[j], ra[j + 1], rb[j + 1], under);
                self.add_triangle(ra[j], rb[j + 1], rb[j], under);
            }
            for &(foot, top, back) in kerbs.iter().filter(|k| ra.len().min(rb.len()) > k.0.max(k.1).max(k.2)) {
                let (f, t, b) = (offsets[foot].abs(), offsets[top].abs(), offsets[back].abs());
                // the place `o` from the middle of the road, at height `y`
                let at = |w: &[DVec3], o: f32, y: f64| {
                    let p = w[foot].lerp(w[back], ((o - f) / (b - f)) as f64);
                    DVec3::new(p.x, y, p.z)
                };
                let quad = |lo: f32, hi: f32, y: &dyn Fn(&[DVec3]) -> (f64, f64)| {
                    let ((a0, a1), (b0, b1)) = (y(ra), y(rb));
                    let (p, q, r, s) = (at(ra, lo, a0), at(ra, hi, a1), at(rb, hi, b1), at(rb, lo, b0));
                    [(p, q, r), (p, r, s)]
                };
                for (p, q, r) in quad(f, b, &|w| (w[foot].y, w[foot].y)) {
                    self.add_triangle(p, q, r, under);
                }
                for (p, q, r) in quad(f - REACH, t, &|w| (w[top].y, w[top].y)).into_iter().chain(quad(t, b, &|w| (w[top].y, w[back].y))) {
                    cells_in(p, q, r, |i, j, h| Self::raise(&mut self.walk, i, j, h));
                }
                for (p, q, r) in quad(f - REACH, b, &|_| (-REACH as f64, (b - f) as f64)) {
                    cells_in(p, q, r, |i, j, h| Self::raise(&mut self.behind, i, j, h));
                }
            }
        }
        self.roads += 1;
    }
}

/// A piece of paving: what it is made of, rows of points across it, and the squares between them that are paved.
type Paving = (Under, Vec<Vec<DVec3>>, Vec<(usize, usize)>);

/// What is paved round the houses (`data.kit.y`), not the lines and joints on it or what grows there.
fn paving(y: &serde_json::Value, to_site: &dyn Fn(DVec3) -> DVec3) -> Vec<Paving> {
    use crate::architect::yards::Strip;
    let hard = |v: &&serde_json::Value| v.get("s").and_then(|s| s.as_str()).is_some_and(|s| s != "paint" && s != "seam" && s != "grass" && !s.starts_with("crop:"));
    let strips = y.get("strips").and_then(|v| v.as_array()).into_iter().flatten().filter(hard);
    strips
        .filter_map(|v| <Strip as serde::Deserialize>::deserialize(v).ok())
        .map(|t| {
            let rows: Vec<Vec<DVec3>> = t.rows.iter().map(|r| r.iter().map(|p| to_site(DVec3::from(p.map(f64::from)))).collect()).collect();
            let all = |rows: &[Vec<DVec3>]| rows.windows(2).enumerate().flat_map(|(i, w)| (1..w[0].len().min(w[1].len())).map(move |j| (i, j - 1))).collect();
            let squares = if t.runs.is_empty() { all(&rows) } else { t.squares().collect() };
            (Under::of_road(&t.s), rows, squares)
        })
        .collect()
}

fn add_paving(d: &mut Decks, (made, rows, squares): &Paving) {
    let wide = rows.iter().map(Vec::len).max().unwrap_or(0) + 1;
    let mut paved = vec![false; wide * (rows.len() + 1)];
    for &(i, j) in squares {
        paved[i * wide + j] = true;
    }
    for &(i, j) in squares {
        let inside = i > 0 && j > 0 && [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)].iter().all(|q| paved[q.0 * wide + q.1]);
        let (a, b) = (&rows[i], &rows[i + 1]);
        d.add_triangle(a[j], a[j + 1], b[j + 1], *made);
        d.add_triangle(a[j], b[j + 1], b[j], *made);
        if !inside {
            d.add_rim(a[j], a[j + 1], b[j + 1]);
            d.add_rim(a[j], b[j + 1], b[j]);
        }
    }
    d.yards += 1;
}

/// Every cell whose centre lies in a triangle (site frame), and the triangle's height there.
fn cells_in(a: DVec3, b: DVec3, c: DVec3, mut put: impl FnMut(i64, i64, f32)) {
    let (lo_x, hi_x) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
    let (lo_z, hi_z) = (a.z.min(b.z).min(c.z), a.z.max(b.z).max(c.z));
    if hi_x - lo_x > 400.0 || hi_z - lo_z > 400.0 {
        return;
    }
    let p = |v: DVec3| Vec2::new(v.x as f32, v.z as f32);
    let (pa, pb, pc) = (p(a), p(b), p(c));
    let area = (pb - pa).perp_dot(pc - pa);
    if area.abs() < 1e-6 {
        return;
    }
    let i0 = (lo_x / CELL - 0.5).ceil() as i64;
    let i1 = (hi_x / CELL - 0.5).floor() as i64;
    let j0 = (lo_z / CELL - 0.5).ceil() as i64;
    let j1 = (hi_z / CELL - 0.5).floor() as i64;
    for j in j0..=j1 {
        for i in i0..=i1 {
            let q = Vec2::new(((i as f64 + 0.5) * CELL) as f32, ((j as f64 + 0.5) * CELL) as f32);
            let w0 = (pb - q).perp_dot(pc - q) / area;
            let w1 = (pc - q).perp_dot(pa - q) / area;
            let w2 = 1.0 - w0 - w1;
            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                continue;
            }
            let h = a.y as f32 * w0 + b.y as f32 * w1 + c.y as f32 * w2;
            put(i, j, h);
        }
    }
}

/// Rasterise a piece of highway (`data.kit.h`).
fn add_highway(d: &mut Decks, r: &crate::architect::highways::draw::Ribbon, to_site: &dyn Fn(DVec3) -> DVec3) {
    let rows: Vec<[DVec3; 3]> = r.deck_rows().iter().map(|r| r.map(|p| to_site(p.as_dvec3()))).collect();
    let made = Under::of_road(&r.surface);
    for (i, w) in rows.windows(2).enumerate() {
        let over = r.on_bridge(i);
        for j in 0..2 {
            d.triangle(over, w[0][j], w[0][j + 1], w[1][j + 1], made);
            d.triangle(over, w[0][j], w[1][j + 1], w[1][j], made);
        }
    }
    d.roads += 1;
}

/// Rows of a road kit entity in the site frame: (rows, offsets, half width). `to_site` turns a point of the
/// entity's local frame (its rows) into the site frame.
pub fn kit_rows(data: &serde_json::Value, to_site: &dyn Fn(DVec3) -> DVec3) -> Option<(Vec<Vec<DVec3>>, Vec<f32>, f32)> {
    let r = data.get("kit")?.get("r")?;
    let width = r.get("width")?.as_f64()? as f32;
    let offsets: Vec<f32> = r.get("offsets")?.as_array()?.iter().filter_map(|v| v.as_f64().map(|x| x as f32)).collect();
    let origin = r.get("origin").and_then(|o| o.as_array()).map(|a| DVec3::new(a.first().and_then(|v| v.as_f64()).unwrap_or(0.0), a.get(1).and_then(|v| v.as_f64()).unwrap_or(0.0), a.get(2).and_then(|v| v.as_f64()).unwrap_or(0.0))).unwrap_or(DVec3::ZERO);
    let rows: Vec<Vec<DVec3>> = r
        .get("rows")?
        .as_array()?
        .iter()
        .map(|row| {
            row.as_array()
                .map(|pts| {
                    pts.iter()
                        .filter_map(|p| {
                            let a = p.as_array()?;
                            let v = DVec3::new(a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?);
                            Some(to_site(v - origin))
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();
    (rows.len() >= 2 && offsets.len() >= 2).then_some((rows, offsets, width * 0.5))
}

/// The key the grid for the body in view should have now.
pub fn wanted_key(e: &crate::engine::Engine) -> (usize, u64, u64) {
    (e.frame_body, crate::architect::plans_generation(), SCENE_EPOCH.load(Ordering::Relaxed))
}

/// Build the grid for the body in view from every road kit entity (live or stored by the world streamer).
pub fn build(e: &crate::engine::Engine) -> Decks {
    let t0 = std::time::Instant::now();
    let mut d = Decks { key: wanted_key(e), ..Default::default() };
    let fb = e.frame_body;
    let site = e.sites[fb];
    let home = fb == e.cosmos.home;
    let bname = e.cosmos.bodies[fb].def.name.clone();
    let all = crate::world::all_entities(e);
    let axes = |en: &crate::scene::Entity| {
        let ob = site.to_body(DVec3::from(en.position.map(f64::from)));
        (ob, site.axes_at(ob))
    };
    let t_read = t0.elapsed();
    let (mut yards, mut roads) = (vec![], vec![]);
    for en in &all {
        let on_body = if en.body.is_empty() { home } else { en.body == bname };
        let Some(kit) = en.data.get("kit").filter(|k| ["r", "h", "y"].iter().any(|r| k.get(r).is_some())) else { continue };
        if !on_body {
            continue;
        }
        if kit.get("r").is_none() && kit.get("h").is_none() {
            yards.push(en);
            continue;
        }
        if let Some(h) = kit.get("h") {
            let (ob, (ex, eu, ez)) = axes(en);
            let to_site = |v: DVec3| site.to_local(ob + ex * v.x + eu * v.y + ez * v.z);
            if let Ok(r) = <crate::architect::highways::draw::Ribbon as serde::Deserialize>::deserialize(h) {
                add_highway(&mut d, &r, &to_site);
            }
        } else {
            roads.push(en);
        }
    }
    // (a big city has tens of thousands of pieces: read on all cores)
    use rayon::prelude::*;
    let read = |en: &&crate::scene::Entity| {
        let (ob, (ex, eu, ez)) = axes(en);
        let (rows, offsets, hw) = kit_rows(&en.data, &|v| site.to_local(ob + ex * v.x + eu * v.y + ez * v.z))?;
        let made = en.data["kit"]["r"].get("surface").and_then(|s| s.as_str()).unwrap_or("asphalt");
        Some((rows, offsets, hw, Under::of_road(made)))
    };
    let streets: Vec<_> = crate::engine::frame_pool().install(|| roads.par_iter().filter_map(read).collect());
    streets.iter().for_each(|(rows, offsets, hw, made)| d.add_rows(rows, offsets, *hw, *made));
    let t_roads = t0.elapsed();
    let read = |en: &&crate::scene::Entity| {
        let (ob, (ex, eu, ez)) = axes(en);
        paving(&en.data["kit"]["y"], &|v| site.to_local(ob + ex * v.x + eu * v.y + ez * v.z))
    };
    let pieces: Vec<Paving> = crate::engine::frame_pool().install(|| yards.par_iter().flat_map_iter(read).collect());
    pieces.iter().for_each(|p| add_paving(&mut d, p));
    d.build_ms = t0.elapsed().as_secs_f64() * 1000.0;
    if d.roads + d.yards > 0 {
        log::info!("road decks: {} roads, {} pieces of paving, {} cells in {:.0} ms (reading {:.0}, roads {:.0})", d.roads, d.yards, d.cells, d.build_ms, t_read.as_secs_f64() * 1e3, (t_roads - t_read).as_secs_f64() * 1e3);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kerb_is_a_kerb_for_wheels_and_shoes() {
        // a street of 12 m with pavements of 2.5 m, at every place a kerb can have between the cells of the grid
        for shift in 0..10 {
            let x0 = shift as f64 * 0.1;
            let offsets = crate::architect::kit::road_offsets(12.0, 2.5);
            let up = |o: f32| if o.abs() > 3.5 { 0.15 } else { 0.0 };
            let rows: Vec<Vec<DVec3>> = (0..=4).map(|k| offsets.iter().map(|&o| DVec3::new(x0 + o as f64, 10.0 + up(o), k as f64 * 5.0)).collect()).collect();
            let mut d = Decks::default();
            d.add_rows(&rows, &offsets, 6.0, Under::Asphalt);
            for side in [-1.0, 1.0] {
                for (o, want) in [(0.0, 10.0), (2.4, 10.0), (3.0, 10.0), (3.45, 10.0), (3.8, 10.15), (4.3, 10.15), (5.6, 10.15)] {
                    let h = d.height(x0 + side * o, 9.3).expect("a road");
                    assert!((h - want).abs() < 0.01, "{o} m from the middle, kerb at {x0}: {h}, not {want}");
                }
            }
        }
    }

    #[test]
    fn people_stand_on_the_paving_before_a_shop() {
        let rows = |y: f32| (0..=5).map(|i| (0..=4).map(|j| [j as f32 * 2.0, y, i as f32 * 2.0]).collect::<Vec<_>>()).collect::<Vec<_>>();
        let y = serde_json::json!({"strips": [{"s": "stone_paving", "rows": rows(10.1)}, {"s": "paint", "rows": rows(10.3)}, {"s": "crop:2", "rows": rows(10.4)}]});
        let mut d = Decks::default();
        paving(&y, &|p| p).iter().for_each(|p| add_paving(&mut d, p));
        assert_eq!((d.yards, d.under(4.0, 5.0)), (1, Under::Concrete));
        assert!((d.height(4.3, 5.2).unwrap() - 10.1).abs() < 0.001);
        assert_eq!(d.height(4.0, 11.0), None, "off the paving");
    }

    #[test]
    fn people_walk_down_the_shoulder_of_a_sand_street() {
        // a street of 5.5 m, 20 cm over level ground, its shoulders running 25 cm into it, at every place between the cells
        let offsets = [-3.95f32, -2.75, 0.0, 2.75, 3.95];
        for shift in 0..10 {
            let x0 = shift as f64 * 0.1;
            let y = |o: f64| 10.2 - ((o.abs() - 2.75).max(0.0) / 1.2) * 0.45;
            let rows: Vec<Vec<DVec3>> = (0..=4).map(|k| offsets.iter().map(|&o| DVec3::new(x0 + o as f64, y(o as f64), k as f64 * 5.0)).collect()).collect();
            let mut d = Decks::default();
            d.add_rows(&rows, &offsets, 2.75, Under::of_road("earth"));
            for o in -60..=60 {
                let o = o as f64 * 0.1;
                let (seen, h) = (y(o).max(10.0), d.stand(x0 + o, 9.3, 10.0).unwrap_or(10.0));
                assert!((h - seen).abs() < 0.01, "{o} m from the middle, street at {x0}: {h}, drawn at {seen}");
            }
            assert_eq!(d.stand(x0 + 6.5, 9.3, 10.0), None, "off the street");
        }
    }

    #[test]
    fn a_wide_street_keeps_its_crown() {
        // carriageways that rise 2 % to the middle (roadnet::draw), with pavements and without: the widest rise more
        // than a kerb's foot to its top
        for (width, walk) in [(6.0f32, 2.5f32), (12.0, 2.5), (18.0, 3.0), (24.0, 0.0)] {
            let offsets = crate::architect::kit::road_offsets(width, walk);
            let inner = width as f64 * 0.5 - walk as f64;
            let street = |o: f64| if o.abs() > inner + 0.01 { 10.15 } else { 10.0 + (inner - o.abs()) * 0.02 };
            let rows: Vec<Vec<DVec3>> = (0..=4).map(|k| offsets.iter().map(|&o| DVec3::new(o as f64, street(o as f64), k as f64 * 5.0)).collect()).collect();
            let mut d = Decks::default();
            d.add_rows(&rows, &offsets, width * 0.5, Under::Asphalt);
            for o in 0..((inner - 0.2) * 10.0) as i32 {
                for x in [o as f64 * 0.1, o as f64 * -0.1] {
                    let h = d.height(x, 9.3).expect("a road");
                    // (blended over a cell, the ridge itself is half a centimetre lower)
                    assert!((h - street(x)).abs() < 0.012, "{width} m wide, {x} m from the middle: {h}, not {}", street(x));
                }
            }
        }
    }

    #[test]
    fn a_car_goes_under_an_overpass_and_over_it() {
        use crate::architect::highways::draw::{Ribbon, ROW};
        let row = |s: f32, y: f32| {
            let mut r = [0.0f32; ROW];
            (r[0], r[1], r[2], r[3]) = (s, s, y, -4.0);
            (r[4], r[5], r[6]) = (s, y, 0.0);
            (r[7], r[8], r[9]) = (s, y, 4.0);
            r
        };
        // 100 m along x, a bridge from 40 to 60, 6 m up
        let r = Ribbon { rows: (0..=10).map(|i| row(i as f32 * 10.0, 6.0)).collect(), bridges: vec![[40.0, 60.0]], ..Default::default() };
        let mut d = Decks::default();
        add_highway(&mut d, &r, &|p| p);
        assert_eq!(d.height(50.0, 0.5).map(|h| h.round()), Some(6.0), "nobody in particular asks: the top");
        assert_eq!(from_height(6.5, || d.height(50.0, 0.5)).map(|h| h.round()), Some(6.0), "a car on the bridge");
        assert_eq!(from_height(0.5, || d.height(50.0, 0.5)), None, "a car on the road below");
        assert!(from_height(0.5, || d.height(20.0, 0.5)).is_some(), "the bank is no bridge");
        assert_eq!(asked_from(), f64::INFINITY);
    }

    #[test]
    fn deck_heights_from_road_rows() {
        let mut d = Decks::default();
        // a 10 m wide road 40 m long along x, rising 1 m in 40 m, 2 m above flat ground; banks out to 9 m
        let offsets = vec![-9.0f32, -5.0, 0.0, 5.0, 9.0];
        let rows: Vec<Vec<DVec3>> = (0..=20)
            .map(|i| {
                let x = i as f64 * 2.0;
                let y = 2.0 + x / 40.0;
                offsets.iter().map(|&o| DVec3::new(x, if o.abs() > 5.0 { 0.0 } else { y }, o as f64)).collect()
            })
            .collect();
        d.add_rows(&rows, &offsets, 5.0, Under::Cobbles);
        let h = d.height(20.3, 1.7).unwrap();
        assert!((h - (2.0 + 20.3 / 40.0)).abs() < 0.03, "on the road: {h}");
        assert!(d.height(20.0, 4.6).is_some(), "near the edge");
        assert!(d.height(20.0, 7.0).is_none(), "the bank is not taken");
        assert!(d.height(60.0, 0.0).is_none(), "off the road");
        assert_eq!((d.roads, d.under(20.3, 1.7), d.under(20.0, 4.6)), (1, Under::Cobbles, Under::Cobbles));
    }
}
