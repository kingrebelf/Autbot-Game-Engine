//! Architect buildings come as one entity with one kit mesh. The first blow that gets through a wall opens such
//! a shell into structural parts: a bay of wall per storey and side, a floor slab per bay and storey, columns in
//! deep buildings, the roof per bay, and the foundation. The parts are cut out of the building's own mesh, so
//! nothing looks different until something is missing; walls get the thickness and inner face the kit does not
//! draw, for the hole to show. Each part is an ordinary entity whose mesh is rebuilt from the building's kit
//! description and the part's number (`data.kit.c`).

use super::fracture::hash;
use super::material::{kit_wall, mat, BreakMat, PartKind};
use crate::architect::kit::{self, KitSpec};
use crate::treegen::{Mesh, Vertex};
use glam::{DVec3, Vec3};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// A part cut out of a building.
pub struct Cut {
    pub kind: PartKind,
    /// as `kit::unitize` leaves it: a box of one metre, stretched to `size` when drawn
    mesh: Mesh,
    /// middle and size of its box, in the building's frame (y = 0 at the ground floor)
    pub centre: Vec3,
    pub size: Vec3,
    pub mat: &'static BreakMat,
    pub hollow: f64,
    /// the wall in it, middle and half size from the middle of its box, when the box holds much more than a wall
    /// (a bay with a porch or a balcony)
    pub slab: Option<[f32; 6]>,
    /// how thick it is where it breaks, m
    pub thick: f64,
    /// kg
    pub mass: f64,
}

impl Cut {
    pub fn unit_mesh(&self) -> Mesh {
        self.mesh.clone()
    }
}

/// Bays are about this wide; bigger in big buildings, to keep to `MAX_PARTS`.
const BAY: f32 = 4.0;
const MAX_PARTS: usize = 260;
const SLAB: f32 = 0.25;

#[derive(Clone, Copy)]
struct V {
    p: Vec3,
    uv: [f32; 2],
    i: u32,
}

/// Keep the side of a polygon where `s * (p[axis] - at) <= 0`.
fn clip(poly: &[V], axis: usize, at: f32, s: f32) -> Vec<V> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    let side = |v: &V| s * (v.p[axis] - at);
    for k in 0..poly.len() {
        let (a, b) = (poly[k], poly[(k + 1) % poly.len()]);
        let (da, db) = (side(&a), side(&b));
        if da <= 0.0 {
            out.push(a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let t = da / (da - db);
            let mut p = a.p + (b.p - a.p) * t;
            p[axis] = at;
            out.push(V { p, uv: [a.uv[0] + (b.uv[0] - a.uv[0]) * t, a.uv[1] + (b.uv[1] - a.uv[1]) * t], i: a.i });
        }
    }
    out
}

/// Split a polygon at the planes `at` (sorted) of an axis: (bin, piece).
fn split(poly: Vec<V>, axis: usize, at: &[f32]) -> Vec<(usize, Vec<V>)> {
    let lo = poly.iter().map(|v| v.p[axis]).fold(f32::MAX, f32::min);
    let hi = poly.iter().map(|v| v.p[axis]).fold(f32::MIN, f32::max);
    let first = at.iter().take_while(|a| **a <= lo + 1e-4).count();
    let last = at.iter().take_while(|a| **a < hi - 1e-4).count().max(first);
    if first == last {
        return vec![(first, poly)];
    }
    (first..=last)
        .filter_map(|b| {
            let mut p = poly.clone();
            if b > 0 {
                p = clip(&p, axis, at[b - 1], -1.0);
            }
            if b < at.len() {
                p = clip(&p, axis, at[b], 1.0);
            }
            (p.len() >= 3).then_some((b, p))
        })
        .collect()
}

fn normal_of(v: &Vertex) -> Vec3 {
    let n = v.normal;
    Vec3::new((n & 0xff) as u8 as i8 as f32, ((n >> 8) & 0xff) as u8 as i8 as f32, ((n >> 16) & 0xff) as u8 as i8 as f32) / 127.0
}

#[derive(Default)]
struct Build {
    m: Mesh,
    /// area of its outer faces
    area: f32,
    /// the faces of the wall itself, without sills, canopies and returns: how far in they lie, area, box
    faces: Vec<(f32, f32, Vec3, Vec3)>,
}

impl Build {
    /// The box round the wall: the faces in the plane that holds most of it. (Bay windows, porches and pilasters
    /// stand before it and reveals behind; a box round all of them would be a block.)
    fn wall(&self, side: u8) -> Option<(Vec3, Vec3)> {
        let near = |d: f32| self.faces.iter().filter(move |f| (f.0 - d).abs() < 0.12);
        let (main, _) = self.faces.iter().map(|f| (f, near(f.0).map(|g| g.1).sum::<f32>())).max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.1.total_cmp(&b.0.1)))?;
        let (mut lo, mut hi) = near(main.0).map(|f| (f.2, f.3)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        // as thick as a wall, whatever stands a little proud of it
        let axis = if side < 2 { 0 } else { 2 };
        (lo[axis], hi[axis]) = (main.2[axis], main.3[axis]);
        Some((lo, hi))
    }

    fn poly(&mut self, src: &Mesh, poly: &[V]) {
        let base = self.m.vertices.len() as u32;
        for v in poly {
            self.m.vertices.push(Vertex { pos: v.p.to_array(), uv: v.uv, ..src.vertices[v.i as usize] });
        }
        for k in 1..poly.len() as u32 - 1 {
            self.m.tri(base, base + k, base + k + 1);
        }
    }

    fn quad(&mut self, mut p: [Vec3; 4], n: Vec3, mat: u32, col: [f32; 3]) {
        if (p[1] - p[0]).cross(p[2] - p[0]).dot(n) < 0.0 {
            p.swap(1, 3);
        }
        let a = n.abs();
        let i = p.map(|q| {
            let uv = if a.y > 0.5 { [q.x, q.z] } else if a.x > a.z { [q.z, q.y] } else { [q.x, q.y] };
            self.m.vert_ex(q, n, Vec3::from(col), 0.0, uv, mat, 0.8, 0, 0)
        });
        self.m.quad(i[0], i[1], i[2], i[3]);
    }

    fn slab(&mut self, lo: Vec3, hi: Vec3, mat: u32, col: [f32; 3]) {
        let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.5);
        for (n, u, v) in [(Vec3::X, Vec3::Y, Vec3::Z), (Vec3::Y, Vec3::Z, Vec3::X), (Vec3::Z, Vec3::X, Vec3::Y)] {
            for s in [-1.0, 1.0] {
                let q = |a: f32, b: f32| c + (n * s + u * a + v * b) * h;
                self.quad([q(-1., -1.), q(1., -1.), q(1., 1.), q(-1., 1.)], n * s, mat, col);
            }
        }
    }
}

fn cuts(n: usize, half: f32) -> Vec<f32> {
    (1..n).map(|i| -half + 2.0 * half * i as f32 / n as f32).collect()
}

/// Height of the highest thing of the building over the point (x, z).
fn top(m: &Mesh, x: f32, z: f32) -> f32 {
    let mut best = f32::MIN;
    for t in m.indices.chunks_exact(3) {
        let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(m.vertices[t[k] as usize].pos));
        if a.y.max(b.y).max(c.y) <= best {
            continue;
        }
        let e = |p: Vec3, q: Vec3| (q.x - p.x) * (z - p.z) - (q.z - p.z) * (x - p.x);
        let (u, v, w) = (e(a, b), e(b, c), e(c, a));
        let area = u + v + w;
        if area.abs() > 1e-6 && (u >= 0.0 && v >= 0.0 && w >= 0.0 || u <= 0.0 && v <= 0.0 && w <= 0.0) {
            best = best.max((a.y * v + b.y * w + c.y * u) / area);
        }
    }
    best
}

/// Cut a building into its parts.
pub fn cut(s: &KitSpec) -> Vec<Cut> {
    let src = kit::building(s);
    let (hw, hd) = (s.w.max(1.0) * 0.5, s.d.max(1.0) * 0.5);
    let fh = s.floor_h.max(2.2);
    let floors = s.floors.max(1) as usize;
    let (wall, thick, hollow) = kit_wall(&s.wall);
    let t = thick as f32;
    // storeys per part and bays, coarser until the count is reasonable
    let per = floors.div_ceil(6);
    let ny = floors.div_ceil(per);
    let mut bay = BAY;
    let (nx, nz) = loop {
        let n = |h: f32| ((2.0 * h / bay).round() as usize).max(1);
        let (a, b) = (n(hw), n(hd));
        if (2 * (a + b) + a * b) * ny + a * b <= MAX_PARTS {
            break (a, b);
        }
        bay *= 1.15;
    };
    let (xs, zs) = (cuts(nx, hw), cuts(nz, hd));
    let ys: Vec<f32> = (0..=ny).map(|k| (k * per).min(floors) as f32 * fh).collect();

    // (kind, i, j, level, side) -> what is in it
    let mut parts: BTreeMap<(u8, usize, usize, usize, u8), Build> = BTreeMap::new();
    const FOUND: u8 = 0;
    const WALL: u8 = 1;
    const ROOF: u8 = 2;
    const FLOOR: u8 = 3;
    const COL: u8 = 4;
    let inner = |id: u32| matches!(id, kit::M_PLASTER | kit::M_BRICK | kit::M_STONE | kit::M_SIDING | kit::M_CONCRETE | kit::M_MUD | kit::M_RUBBLE | kit::M_TIMBER | kit::M_METAL);
    let mut span: Vec<(Vec3, Vec3)> = vec![(Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)); ny];
    for tri in src.indices.chunks_exact(3) {
        let poly: Vec<V> = tri.iter().map(|&i| V { p: Vec3::from(src.vertices[i as usize].pos), uv: src.vertices[i as usize].uv, i }).collect();
        let n = normal_of(&src.vertices[tri[0] as usize]);
        let id = src.vertices[tri[0] as usize].flags & 255;
        for (k, poly) in split(poly, 1, &ys) {
            if k == 0 {
                parts.entry((FOUND, 0, 0, 0, 0)).or_default().poly(&src, &poly);
                continue;
            }
            for (i, poly) in split(poly, 0, &xs) {
                for (j, poly) in split(poly, 2, &zs) {
                    let c = poly.iter().map(|v| v.p).sum::<Vec3>() / poly.len() as f32;
                    if k > ny {
                        parts.entry((ROOF, i, j, 0, 0)).or_default().poly(&src, &poly);
                        continue;
                    }
                    // the side of the building it belongs to: the nearest face
                    let d = [c.x + hw, hw - c.x, c.z + hd, hd - c.z];
                    let side = (0..4).min_by(|a, b| d[*a].total_cmp(&d[*b])).unwrap();
                    let out = [-Vec3::X, Vec3::X, -Vec3::Z, Vec3::Z][side];
                    let b = parts.entry((WALL, i, j, k - 1, side as u8)).or_default();
                    b.poly(&src, &poly);
                    let mut area = Vec3::ZERO;
                    for w in 1..poly.len() - 1 {
                        area += (poly[w].p - poly[0].p).cross(poly[w + 1].p - poly[0].p);
                    }
                    let area = area.length() * 0.5;
                    if inner(id) && n.dot(out) > 0.6 && d[side] < t.max(0.35) && area > 0.005 {
                        b.area += area;
                        let e = &mut span[k - 1];
                        for v in &poly {
                            e.0 = e.0.min(v.p);
                            e.1 = e.1.max(v.p);
                        }
                        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                        for v in &poly {
                            let (p, q) = (v.p, v.p - n * t);
                            (lo, hi) = (lo.min(p).min(q), hi.max(p).max(q));
                        }
                        b.faces.push((d[side], area, lo, hi));
                        // the inner face, and the thickness where the part was cut from its neighbours
                        let back: Vec<Vec3> = poly.iter().map(|v| v.p - n * t).collect();
                        let base = b.m.vertices.len() as u32;
                        for (v, q) in poly.iter().zip(&back) {
                            b.m.vert_ex(*q, -n, Vec3::new(0.68, 0.65, 0.6), 0.0, [v.uv[0], v.uv[1]], kit::M_PLASTER, 0.75, 0, 0);
                        }
                        for w in 1..poly.len() as u32 - 1 {
                            b.m.tri(base, base + w + 1, base + w);
                        }
                        for w in 0..poly.len() {
                            let x = (w + 1) % poly.len();
                            let (p, q) = (poly[w].p, poly[x].p);
                            let on = |axis: usize, list: &[f32]| list.iter().any(|a| (p[axis] - a).abs() < 1e-3 && (q[axis] - a).abs() < 1e-3);
                            let rim = if on(0, &xs) { Vec3::X * (p.x - c.x).signum() } else if on(1, &ys) { Vec3::Y * (p.y - c.y).signum() } else if on(2, &zs) { Vec3::Z * (p.z - c.z).signum() } else { continue };
                            b.quad([p, q, back[x], back[w]], rim, wall.inner, wall.inner_col);
                        }
                    }
                }
            }
        }
    }
    // floor slabs and columns inside, where the building has something overhead
    let old = matches!(s.era.as_str(), "prehistoric" | "ancient" | "medieval" | "early_modern") || wall.name == "wood";
    let slab_mat = mat(if old { "wood" } else { "concrete" }).unwrap();
    let hall = matches!(s.form.as_str(), "church" | "cathedral" | "clock_tower" | "gatehouse" | "temple" | "castle" | "palace" | "stadium" | "main_stand" | "arena" | "bowl" | "half_bowl" | "racetrack" | "enclosure" | "theatre" | "stone_circle" | "pyramid" | "stepped" | "mound" | "terraced_green" | "temple_east" | "shikhara");
    if !hall {
        // (every storey asks about nearly the same points)
        let mut tops: std::collections::HashMap<(i32, i32), f32> = Default::default();
        for i in 0..nx {
            for j in 0..nz {
                let edge = |v: &[f32], i: usize, h: f32| (if i == 0 { -h } else { v[i - 1] }, if i == v.len() { h } else { v[i] });
                let ((x0, x1), (z0, z1)) = (edge(&xs, i, hw), edge(&zs, j, hd));
                for k in 1..=ny {
                    let (a, b) = span[k - 1];
                    let (a, b) = (a + t + 0.01, b - t - 0.01);
                    let lo = Vec3::new(x0.max(a.x), ys[k] - SLAB, z0.max(a.z));
                    let hi = Vec3::new(x1.min(b.x), ys[k] - 0.01, z1.min(b.z));
                    if hi.x - lo.x < 0.5 || hi.z - lo.z < 0.5 {
                        continue;
                    }
                    let (c, h) = ((lo + hi) * 0.5, (hi - lo) * 0.42);
                    let all = [(0., 0.), (1., 1.), (1., -1.), (-1., 1.), (-1., -1.)].iter().all(|(u, v)| {
                        let q = [c.x + u * h.x, c.z + v * h.z].map(|x| (x * 4.0).round() as i32);
                        *tops.entry((q[0], q[1])).or_insert_with(|| top(&src, q[0] as f32 * 0.25, q[1] as f32 * 0.25)) > ys[k] - 0.4
                    });
                    if !all {
                        continue;
                    }
                    parts.entry((FLOOR, i, j, k, 0)).or_default().slab(lo, hi, if old { kit::M_WOOD } else { kit::M_CONCRETE }, if old { [0.3, 0.2, 0.11] } else { [0.4, 0.39, 0.37] });
                    if i % 2 == 1 && j % 2 == 1 && i + 1 < nx && j + 1 < nz {
                        let r = Vec3::new(0.2, 0.0, 0.2);
                        parts.entry((COL, i, j, k, 0)).or_default().slab(Vec3::new(c.x, ys[k - 1], c.z) - r, Vec3::new(c.x, lo.y, c.z) + r, if old { kit::M_WOOD } else { kit::M_CONCRETE }, if old { [0.3, 0.2, 0.11] } else { [0.4, 0.39, 0.37] });
                    }
                }
            }
        }
    }
    // scraps (the end of a sill in the next bay) join the part beside them
    let solid = |b: &Build| {
        let (lo, hi) = b.m.bounds();
        (lo, hi, (hi - lo).max(Vec3::ZERO))
    };
    let scraps: Vec<_> = parts.iter().filter(|(k, b)| (k.0 == WALL && b.area < 0.6) || (k.0 == ROOF && solid(b).2.max_element() < 0.7)).map(|(k, _)| *k).collect();
    for k in scraps {
        let me = &parts[&k];
        let (lo, hi, _) = solid(me);
        let c = (lo + hi) * 0.5;
        let to = parts
            .iter()
            .filter(|(q, b)| **q != k && (q.0 == k.0 && (q.0 != WALL || q.3 == k.3 && b.area >= 0.6)))
            .map(|(q, b)| {
                let (l, h, _) = solid(b);
                (*q, c.distance(c.clamp(l, h)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((q, d)) = to.filter(|x| x.1 < 2.0) {
            let _ = d;
            let me = parts.remove(&k).unwrap();
            let b = parts.get_mut(&q).unwrap();
            let base = b.m.vertices.len() as u32;
            b.m.vertices.extend(me.m.vertices);
            b.m.indices.extend(me.m.indices.iter().map(|i| i + base));
            b.area += me.area;
            // (a scrap round the corner is no part of this wall's plane)
            if q.4 == k.4 {
                b.faces.extend(me.faces);
            }
        }
    }
    parts
        .into_iter()
        .filter(|(_, b)| !b.m.indices.is_empty())
        .map(|(k, mut b)| {
            let (lo, hi) = b.m.bounds();
            let size = (hi - lo).max(Vec3::splat(0.05));
            let centre = (lo + hi) * 0.5;
            for v in &mut b.m.vertices {
                v.pos = (Vec3::from(v.pos) - centre).to_array();
            }
            let (kind, m, h, mass) = match k.0 {
                FOUND => (PartKind::Foundation, mat("concrete").unwrap(), 0.0, (size.x * size.y * size.z) as f64 * 2000.0),
                WALL => {
                    let v = b.area.max(0.3) as f64 * if hollow > 0.0 { hollow * 2.0 } else { thick };
                    (PartKind::Wall, wall, hollow, v * wall.density)
                }
                ROOF => {
                    let flat = s.roof == "flat" && !old;
                    let m = mat(if flat { "concrete" } else { "wood" }).unwrap();
                    (PartKind::Roof, m, if flat { 0.0 } else { 0.03 }, (size.x * size.z) as f64 * if flat { 250.0 } else { 70.0 })
                }
                FLOOR => (PartKind::Floor, slab_mat, if old { 0.03 } else { 0.0 }, (size.x * size.z) as f64 * if old { 60.0 } else { 0.24 * 2400.0 }),
                _ => (PartKind::Column, slab_mat, 0.0, (size.x * size.y * size.z) as f64 * slab_mat.density),
            };
            let deep = match kind {
                PartKind::Wall => thick,
                PartKind::Column => 0.4,
                PartKind::Foundation => 1.0,
                _ => 0.2,
            };
            let slab = if k.0 == WALL {
                let (l, h) = b.wall(k.4).unwrap_or((lo, hi));
                let (c, mut h) = ((l + h) * 0.5 - centre, ((h - l) * 0.5).max(Vec3::splat(0.01)));
                // A porch, or a wall that is mostly door and window, holds far less than its box: what it breaks into
                // is a thinner slab, of its weight.
                let holds = b.area.max(0.3) * t / (h.element_product() * 8.0);
                if holds < 0.4 {
                    h[if k.4 < 2 { 0 } else { 2 }] *= holds * 2.5;
                }
                (h.element_product() * 8.0 < size.element_product() * 0.7).then_some([c.x, c.y, c.z, h.x, h.y, h.z].map(|x| (x * 1000.0).round() / 1000.0))
            } else {
                None
            };
            Cut { slab, thick: deep, kind, mesh: kit::unitize(b.m, size, 0.0), centre, size, mat: m, hollow: h, mass: mass.max(1.0) }
        })
        .collect()
}

/// Buildings kept cut up: (what it is, its parts, their vertices), the one used last at the end.
type Cache = Mutex<Vec<(u64, Arc<Vec<Cut>>, usize)>>;
static CACHE: Cache = Mutex::new(Vec::new());
/// Vertices kept in all (a house has 8,000, a big block 70,000; 48 bytes each).
const CACHE_VERTS: usize = 1_500_000;
/// Buildings being cut up on other threads.
static CUTTING: Mutex<Vec<u64>> = Mutex::new(Vec::new());

fn known(key: u64) -> Option<Arc<Vec<Cut>>> {
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let i = g.iter().position(|x| x.0 == key)?;
    let c = g.remove(i);
    let out = c.1.clone();
    g.push(c);
    Some(out)
}

/// [`cut`], remembered: the parts of an opened building are asked for one at a time as they break or load.
pub fn cut_cached(s: &KitSpec) -> Arc<Vec<Cut>> {
    let key = hash(&s.key());
    if let Some(c) = known(key) {
        return c;
    }
    let c = Arc::new(cut(s));
    let n = c.iter().map(|c| c.mesh.vertices.len()).sum();
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !g.iter().any(|x| x.0 == key) {
        g.push((key, c.clone(), n));
        let mut sum: usize = g.iter().map(|x| x.2).sum();
        while sum > CACHE_VERTS && g.len() > 4 {
            sum -= g.remove(0).2;
        }
    }
    c
}

/// Is the building cut up already? If not, another thread starts on it: a big one takes longer than a frame has.
pub fn cut_soon(s: &KitSpec) -> bool {
    use crossbeam_channel::{unbounded, Sender};
    static CUTTERS: std::sync::OnceLock<Sender<(u64, KitSpec)>> = std::sync::OnceLock::new();
    let key = hash(&s.key());
    if known(key).is_some() {
        return true;
    }
    let mut now = CUTTING.lock().unwrap_or_else(|e| e.into_inner());
    if now.contains(&key) {
        return false;
    }
    let tx = CUTTERS.get_or_init(|| {
        let (tx, rx) = unbounded::<(u64, KitSpec)>();
        let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 4).clamp(1, 4);
        for _ in 0..n {
            let rx = rx.clone();
            let _ = std::thread::Builder::new().name("building cutter".into()).spawn(move || {
                crate::robust::step_back();
                for (key, s) in rx {
                    // (a building that cannot be cut must not take the thread with it: who asked cuts it, and sees why)
                    let _ = std::panic::catch_unwind(|| cut_cached(&s));
                    CUTTING.lock().unwrap_or_else(|e| e.into_inner()).retain(|k| *k != key);
                }
            });
        }
        tx
    });
    if tx.send((key, s.clone())).is_ok() {
        now.push(key);
    }
    false
}

pub fn part_mesh_name(s: &KitSpec, n: usize) -> String {
    format!("{}:c{n}", s.key())
}

/// The kit mesh of a building with most of its windows blown out: the glass turns into dark openings.
pub fn blown_windows(m: &mut Mesh) {
    for v in &mut m.vertices {
        if v.flags & 255 == kit::M_FACADE {
            // (the wall draws its own windows: dark holes where its occlusion byte is 0)
            v.flags &= !(255 << 8);
        }
        if v.flags & 255 == kit::M_GLASS && (v.flags >> 20) & 255 != 255 {
            // the window's number rides in the whole part of its u
            let id = v.uv[0].floor() as u64;
            if super::fracture::Rng(id * 7919 + 3).f() < 0.85 {
                v.flags = (v.flags & !255 & !(255 << 20)) | kit::M_PAINT;
                v.color = (v.color & 0xff00_0000) | 0x0004_0404;
            }
        }
    }
}

/// Middle of a part in the frame of the shell entity (whose middle is `cy` above the ground floor).
pub fn offset(c: &Cut, cy: f32) -> DVec3 {
    (c.centre - Vec3::Y * cy).as_dvec3()
}
