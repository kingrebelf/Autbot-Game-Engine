//! Networks over a whole planet: where its cities would be, how big each is, and the roads between them; and the part of
//! that round a spot, with its towns and villages, built in full.
//!
//! The planet's plan is coarse (a few kilometres) and takes seconds for any body. It is worked out from the land alone:
//! people settle on low, level, watered ground near a coast or a river, big cities are few and far apart (each about as
//! many times smaller as its place in the row), and main roads run between neighbours over the easiest land, sharing
//! what is already there. `build_world_area` then plans the real settlements near a place and joins them with the
//! ordinary network (`agent::plan_highways`), with roads that leave the area where the planet's roads do.

use super::graph;
use super::Rules;
use crate::architect::{geom, profile_from};
use crate::engine::Engine;
use crate::procgen::{BodyData, WPos};
use crate::universe::{dir_from_latlon, latlon_from_dir, Site};
use glam::{DVec3, Vec2};
use rayon::prelude::*;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BinaryHeap, HashMap};
use std::sync::{Arc, Mutex};

/// Points the planet is looked at by.
const NODES: usize = 40_000;
/// Side of the cells that hold at most one town or village each.
const TOWN_CELL_M: f64 = 4600.0;

#[derive(Clone, Debug, Serialize)]
pub struct City {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub population: f32,
    pub coast: bool,
    #[serde(skip)]
    pub dir: DVec3,
}

#[derive(Clone, Debug, Serialize)]
pub struct WorldRoad {
    pub a: usize,
    pub b: usize,
    pub kind: String,
    pub vehicles_per_day: f32,
    pub length_km: f32,
    /// over the sea by ship where there is no way by land
    pub ferry: bool,
    #[serde(skip)]
    pub line: Vec<DVec3>,
}

#[derive(Clone, Debug, Default)]
pub struct World {
    pub cities: Vec<City>,
    pub roads: Vec<WorldRoad>,
    params: Value,
}

/// By body name.
static WORLDS: Mutex<Vec<(String, Arc<World>)>> = Mutex::new(vec![]);

pub fn world_of(body: &str) -> Option<Arc<World>> {
    WORLDS.lock().unwrap_or_else(|e| e.into_inner()).iter().find(|(b, _)| b == body).map(|(_, w)| w.clone())
}

fn keep(body: &str, w: Option<World>) {
    let mut all = WORLDS.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(b, _)| b != body);
    if let Some(w) = w {
        all.push((body.into(), Arc::new(w)));
    }
}

/// What a saved scene keeps: how each planet's plan was asked for (the plan is the same every time).
pub fn save() -> Value {
    WORLDS.lock().unwrap_or_else(|e| e.into_inner()).iter().map(|(b, w)| (b.clone(), w.params.clone())).collect::<serde_json::Map<_, _>>().into()
}

pub fn load(e: &Engine, v: &Value) {
    WORLDS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    for (b, p) in v.as_object().into_iter().flatten() {
        if let Some(i) = e.cosmos.bodies.iter().position(|x| x.def.name == *b)
            && let Ok((w, _)) = plan_on(&e.cosmos.bodies[i].data, p)
        {
            keep(b, Some(w));
        }
    }
}

// ------------------------------------------------------------------ the land

#[derive(Clone, Copy)]
struct Spot {
    /// above the water; below zero under it
    h: f32,
    /// how good a place to live, 0 to 1
    good: f32,
    coast: bool,
}

fn height_over_water(d: &BodyData, dir: DVec3) -> f32 {
    let (h, w) = d.height_water_dir(dir, crate::procgen::Stamps::none());
    if d.has_water { h - w.max(d.sea_level) } else { h - d.zero_level() }
}

/// Look at the land round a point, out to `r` metres.
fn look(d: &BodyData, dir: DVec3, r: f64) -> Spot {
    let h = height_over_water(d, dir);
    if h < 1.5 {
        return Spot { h, good: 0.0, coast: false };
    }
    let (e, n) = crate::universe::east_north(dir);
    let (mut wet, mut rough, mut m) = (0, 0.0f32, 0);
    for (k, ring) in [(6, 0.35), (8, 1.0)] {
        for i in 0..k {
            let a = i as f64 / k as f64 * std::f64::consts::TAU + ring;
            let q = (dir + (e * a.cos() + n * a.sin()) * (r * ring / d.radius)).normalize();
            let hq = height_over_water(d, q);
            wet += i32::from(hq < 0.0);
            rough += (hq.max(0.0) - h).abs() / (r * ring) as f32;
            m += 1;
        }
    }
    let rough = rough / m as f32;
    let level = (1.0 - rough / 0.16).clamp(0.0, 1.0);
    let low = 1.0 - ((h - 250.0) / 1300.0).clamp(0.0, 1.0);
    // water near by, but not an islet
    let water = match wet {
        0 => 0.8,
        1..=7 => 1.0,
        8..=10 => 0.5,
        _ => 0.0,
    };
    let up = dir.as_vec3();
    let abs = h + if d.has_water { d.sea_level } else { d.zero_level() };
    let life = match d.biome_at(WPos::from_d(dir * d.radius), up, abs, 0.0) {
        Some(b) => ((1.0 - b.snow) * (1.0 - 0.75 * b.arid) * (1.0 - 0.5 * b.wet) * (1.0 - 0.6 * b.rock_share)).clamp(0.0, 1.0),
        None if d.biome.vegetation => (1.0 - (up.y.abs() - 0.85).max(0.0) * 6.0).clamp(0.0, 1.0),
        None => 0.6,
    };
    // few live where the winter never ends (62 to 72 degrees north or south, where a body has seasons to speak of)
    let cold = if d.biome.vegetation { ((up.y.abs() - 0.88) / 0.07).clamp(0.0, 1.0) } else { 0.0 };
    Spot { h, good: level * level * low * water * life * (1.0 - 0.95 * cold), coast: wet > 0 }
}

/// Evenly spread points over a sphere (a Fibonacci spiral), and each one's neighbours.
struct Mesh {
    p: Vec<DVec3>,
    next: Vec<Vec<u32>>,
}

fn mesh(n: usize) -> Mesh {
    let g = std::f64::consts::PI * (3.0 - 5.0f64.sqrt());
    let p: Vec<DVec3> = (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let r = (1.0 - y * y).sqrt();
            let a = g * i as f64;
            DVec3::new(r * a.cos(), y, r * a.sin())
        })
        .collect();
    let gap = (4.0 * std::f64::consts::PI / n as f64).sqrt();
    let reach = gap * 1.75;
    let cell = |v: DVec3| (v / reach).floor().as_ivec3();
    let mut at: HashMap<glam::IVec3, Vec<u32>> = HashMap::new();
    for (i, v) in p.iter().enumerate() {
        at.entry(cell(*v)).or_default().push(i as u32);
    }
    let next = p
        .par_iter()
        .enumerate()
        .map(|(i, v)| {
            let c = cell(*v);
            let mut out = vec![];
            for x in -1..=1 {
                for y in -1..=1 {
                    for z in -1..=1 {
                        out.extend(at.get(&(c + glam::IVec3::new(x, y, z))).into_iter().flatten().filter(|j| **j as usize != i && p[**j as usize].distance(*v) < reach));
                    }
                }
            }
            out
        })
        .collect();
    Mesh { p, next }
}

#[derive(PartialEq)]
struct Open(f32, u32);
impl Eq for Open {}
impl Ord for Open {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}
impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}

/// The cheapest way between two points of the mesh: length weighed by climb and by what is there already.
fn way(m: &Mesh, spots: &[Spot], radius: f64, used: &std::collections::HashSet<(u32, u32)>, a: u32, b: u32, sea: bool) -> Option<(Vec<u32>, f32)> {
    let mut best = vec![f32::MAX; m.p.len()];
    let mut from = vec![u32::MAX; m.p.len()];
    let mut open = BinaryHeap::from([Open(0.0, a)]);
    best[a as usize] = 0.0;
    let goal = m.p[b as usize];
    let left = |i: u32| (m.p[i as usize].distance(goal) * radius) as f32 * 0.55;
    while let Some(Open(f, i)) = open.pop() {
        if i == b {
            let mut path = vec![b];
            let mut len = 0.0;
            while *path.last().unwrap() != a {
                let j = *path.last().unwrap();
                let k = from[j as usize];
                len += (m.p[j as usize].distance(m.p[k as usize]) * radius) as f32;
                path.push(k);
            }
            path.reverse();
            return Some((path, len));
        }
        if f - left(i) > best[i as usize] + 1.0 {
            continue;
        }
        for &j in &m.next[i as usize] {
            let (s, t) = (&spots[i as usize], &spots[j as usize]);
            let len = (m.p[i as usize].distance(m.p[j as usize]) * radius) as f32;
            let c = if t.h < 0.0 || s.h < 0.0 {
                if !sea {
                    continue;
                }
                len
            } else {
                let g = (t.h - s.h).abs() / len;
                let c = len * (1.0 + (g / 0.03).powi(2).min(12.0) + t.h.max(0.0) / 1500.0) * if sea { 6.0 } else { 1.0 };
                if used.contains(&(i.min(j), i.max(j))) { c * 0.6 } else { c }
            };
            let c = best[i as usize] + c;
            if c < best[j as usize] {
                best[j as usize] = c;
                from[j as usize] = i;
                open.push(Open(c + left(j), j));
            }
        }
    }
    None
}

// ------------------------------------------------------------------ cities

fn hash(a: i64, b: i64, seed: u64) -> u64 {
    let mut x = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (b as u64).wrapping_mul(0xc2b2_ae3d_27d4_eb4f) ^ seed.wrapping_mul(0x1656_67b1_9e37_79f9);
    for _ in 0..3 {
        x ^= x >> 29;
        x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    }
    x ^ (x >> 32)
}
fn unit(h: u64) -> f32 {
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// A made-up name that can be said.
pub fn name_of(h: u64, region: &str) -> String {
    let (a, b): (&[&str], &[&str]) = match region {
        "north_america" => (&["Cedar", "Mill", "Fair", "Red", "Oak", "Spring", "River", "Green", "Clear", "Stone", "Maple", "Iron", "Silver", "Pine", "Eagle", "Ash"], &["ton", " Falls", "ville", " Creek", "field", "burg", " Springs", "wood", " Ridge", "port", " Junction", "dale"]),
        "east_asia" => (&["Kawa", "Yama", "Mori", "Taka", "Naga", "Shira", "Kuro", "Ishi", "Hana", "Matsu", "Aki", "Fuji", "Oka", "Mina", "Sato", "Kita"], &["saki", "moto", "mura", "gawa", "hama", "zawa", "shima", "yama", "ta", "no", "hara", "bashi"]),
        "mediterranean" | "latin_america" => (&["San ", "Monte", "Valle", "Porto ", "Castel", "Alta", "Bella", "Torre", "Villa ", "Rio ", "Costa ", "Santa "], &["mara", "verde", "rosa", "fiore", "luna", "rocca", "lara", "mira", "dora", "vento", "sola", "nova"]),
        "middle_east" | "south_asia" | "sub_saharan_africa" => (&["Kar", "Zaf", "Nur", "Sham", "Bel", "Ras", "Dar", "Qas", "Tal", "Mar", "Jal", "Sur"], &["abad", "an", "iya", "pur", "ara", "un", "esh", "ira", "aba", "andu", "imo", "eza"]),
        _ => (&["Ash", "Brad", "Wen", "Hart", "Thorn", "West", "Nor", "Elm", "Stan", "Win", "Har", "King", "Lang", "Marl", "Ox", "Sten"], &["ford", "ham", "ton", "bury", "wick", "by", "ley", "mouth", "stead", "bridge", "worth", "combe"]),
    };
    format!("{}{}", a[(h >> 8) as usize % a.len()], b[(h >> 24) as usize % b.len()])
}

/// Plan a planet: its cities and the roads between them.
pub(super) fn plan_on(d: &BodyData, p: &Value) -> Result<(World, Value), String> {
    let (prof, info) = profile_from(p);
    let r = Rules::resolve(&prof, p.get("rules").unwrap_or(&Value::Null))?;
    let seed = p.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let radius = d.radius;
    let m = mesh(NODES);
    let gap = radius * (4.0 * std::f64::consts::PI / NODES as f64).sqrt();
    let spots: Vec<Spot> = m.p.par_iter().map(|v| look(d, *v, (gap * 0.45).min(2500.0))).collect();
    let dry = spots.iter().filter(|s| s.h > 0.0).count() as f64 / NODES as f64;
    let land_km2 = dry * 4.0 * std::f64::consts::PI * (radius / 1000.0).powi(2);
    if dry < 0.002 {
        return Err("there is hardly any dry land on this body".into());
    }
    let want = p.get("cities").and_then(|v| v.as_u64()).map(|v| v as usize).unwrap_or_else(|| (land_km2 / 9000.0).sqrt().mul_add(4.0, 6.0) as usize).clamp(2, 400);
    // the best spot first, each taken spot making its surroundings worse
    let apart = ((land_km2 / want as f64).sqrt() * 1000.0 * 0.62 / radius) as f32;
    let mut score: Vec<f32> = spots.iter().enumerate().map(|(i, s)| s.good * (0.75 + 0.5 * unit(hash(i as i64, 7, seed)))).collect();
    let biggest = p.get("largest_city").and_then(|v| v.as_f64()).unwrap_or(match prof.era.as_str() {
        "prehistoric" => 400.0,
        "ancient" => 300_000.0,
        "medieval" => 120_000.0,
        "early_modern" => 400_000.0,
        "industrial" => 2_000_000.0,
        _ => 6_000_000.0,
    }) as f32;
    let mut cities: Vec<City> = vec![];
    let mut at: Vec<u32> = vec![];
    let mut names = std::collections::HashSet::new();
    for k in 0..want {
        let Some((i, s)) = score.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(i, s)| (i, *s)) else { break };
        if s < 0.04 {
            break;
        }
        let dir = m.p[i];
        for (q, s) in m.p.iter().zip(score.iter_mut()) {
            let t = q.distance(dir) as f32 / apart;
            if t < 1.0 {
                *s = 0.0;
            } else if t < 2.0 {
                *s *= 0.6 + 0.4 * (t - 1.0);
            }
        }
        // the best spot within the mesh's own spacing
        let dir = settle(d, dir, gap * 0.4);
        let (lat, lon) = latlon_from_dir(dir);
        let mut h = hash(i as i64, 11, seed);
        let mut name = name_of(h, &prof.region);
        while !names.insert(name.clone()) {
            h = hash(h as i64, 13, seed);
            name = name_of(h, &prof.region);
        }
        let population = biggest / (k as f32 + 1.0).powf(0.95) * (0.85 + 0.3 * unit(h));
        cities.push(City { name, lat: (lat * 1e4).round() / 1e4, lon: (lon * 1e4).round() / 1e4, population: (population / 100.0).round() * 100.0, coast: spots[i].coast, dir });
        at.push(i as u32);
    }
    if cities.len() < 2 {
        return Err("this body has no two places fit for a city".into());
    }
    // neighbours: no third city nearer to both
    let n = cities.len();
    let dist = |i: usize, j: usize| cities[i].dir.angle_between(cities[j].dir) * radius;
    let mut pairs = vec![];
    for i in 0..n {
        for j in i + 1..n {
            let l = dist(i, j);
            if !(0..n).any(|k| k != i && k != j && dist(i, k).max(dist(j, k)) < l * 0.86) {
                pairs.push((i, j, l));
            }
        }
    }
    pairs.sort_by(|a, b| a.2.total_cmp(&b.2));
    let mut used = std::collections::HashSet::new();
    let mut group: Vec<usize> = (0..n).collect();
    let mut roads = vec![];
    let mut by_sea = vec![];
    let place = |c: &City| graph::Place { population: c.population / 10.0, ..Default::default() };
    for (i, j, l) in pairs {
        // what is counted here is real people over real distances, scaled as a game's land is
        let traffic = graph::trips(&r, &place(&cities[i]), &place(&cities[j]), (l * 0.12) as f32);
        let Some((path, len)) = way(&m, &spots, radius, &used, at[i], at[j], false).filter(|(_, len)| *len < 2.6 * l as f32) else {
            by_sea.push((i, j, l));
            continue;
        };
        used.extend(path.windows(2).map(|w| (w[0].min(w[1]), w[0].max(w[1]))));
        let (a, b) = (group[i], group[j]);
        group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
        roads.push(WorldRoad { a: i, b: j, kind: r.built_as(traffic).into(), vehicles_per_day: traffic.round(), length_km: (len / 1000.0).round(), ferry: false, line: line(&m, &path, &cities[i], &cities[j]) });
    }
    // ships join what the land does not
    for (i, j, _) in by_sea {
        if group[i] == group[j] {
            continue;
        }
        if let Some((path, len)) = way(&m, &spots, radius, &used, at[i], at[j], true) {
            let (a, b) = (group[i], group[j]);
            group.iter_mut().filter(|g| **g == b).for_each(|g| *g = a);
            roads.push(WorldRoad { a: i, b: j, kind: "ferry".into(), vehicles_per_day: 0.0, length_km: (len / 1000.0).round(), ferry: true, line: line(&m, &path, &cities[i], &cities[j]) });
        }
    }
    let info = json!({"interpreted": info, "land_km2": land_km2.round()});
    Ok((World { cities, roads, params: p.clone() }, info))
}

fn line(m: &Mesh, path: &[u32], a: &City, b: &City) -> Vec<DVec3> {
    let mut v: Vec<DVec3> = path.iter().map(|i| m.p[*i as usize]).collect();
    v[0] = a.dir;
    *v.last_mut().unwrap() = b.dir;
    // the corners of the mesh are not bends
    for _ in 0..3 {
        for i in 1..v.len() - 1 {
            v[i] = (v[i - 1] + v[i] * 2.0 + v[i + 1]).normalize();
        }
    }
    v
}

/// The best ground for a settlement within `r` metres of a point.
fn settle(d: &BodyData, dir: DVec3, r: f64) -> DVec3 {
    let (e, n) = crate::universe::east_north(dir);
    (0..19)
        .map(|k| {
            let a = k as f64 * 2.399963;
            let t = (k as f64 / 18.0).sqrt() * r / d.radius;
            let q = (dir + (e * a.cos() + n * a.sin()) * t).normalize();
            let s = look(d, q, 450.0);
            (q, if s.h > 2.5 { s.good + 0.01 } else { 0.0 })
        })
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(q, _)| q)
        .unwrap_or(dir)
}

/// Towns and villages near a spot, the same ones whoever looks and from wherever: at most one to a cell of the planet.
pub fn towns_near(d: &BodyData, at: DVec3, r: f64, seed: u64, region: &str) -> Vec<City> {
    let rows = (std::f64::consts::PI * d.radius / TOWN_CELL_M).round().max(4.0);
    let (lat, _) = latlon_from_dir(at);
    let row_of = |lat: f64| ((lat + 90.0) / 180.0 * rows).floor() as i64;
    let span = (r / d.radius).to_degrees() + 180.0 / rows;
    let mut cells = vec![];
    for row in row_of((lat - span).max(-89.9))..=row_of((lat + span).min(89.9)) {
        let mid = ((row as f64 + 0.5) / rows * 180.0 - 90.0).to_radians();
        let cols = (std::f64::consts::TAU * d.radius * mid.cos() / TOWN_CELL_M).round().max(3.0);
        cells.extend((0..cols as i64).map(|c| (row, c, mid, cols)).filter(|(_, c, mid, cols)| dir_from_latlon(mid.to_degrees(), (*c as f64 + 0.5) / cols * 360.0).angle_between(at) * d.radius < r + TOWN_CELL_M));
    }
    cells
        .par_iter()
        .filter_map(|(row, c, mid, cols)| {
            let h = hash(*row, *c, seed ^ 0x51);
            let lat = mid.to_degrees() + (unit(h) as f64 - 0.5) * 110.0 / rows;
            let lon = (*c as f64 + 0.5 + (unit(hash(*c, *row, seed ^ 0x52)) as f64 - 0.5) * 0.6) / cols * 360.0;
            let dir = settle(d, dir_from_latlon(lat, lon), TOWN_CELL_M * 0.2);
            let s = look(d, dir, 700.0);
            if s.good < 0.12 + 0.5 * unit(hash(*row, *c, seed ^ 0x53)) || dir.angle_between(at) * d.radius > r {
                return None;
            }
            // many villages, a few towns
            let u = unit(hash(*c, *row, seed ^ 0x54));
            let population = (90.0 / (1.0 - 0.965 * u).powf(0.95) * (0.6 + s.good)).round();
            let (lat, lon) = latlon_from_dir(dir);
            Some(City { name: name_of(hash(*row, *c, seed ^ 0x55), region), lat, lon, population, coast: s.coast, dir })
        })
        .collect()
}

// ------------------------------------------------------------------ tools

fn body_index(e: &Engine) -> usize {
    e.frame_body
}

pub fn plan_world(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let t0 = std::time::Instant::now();
    let b = body_index(e);
    let body = body_name_of(e, b);
    if p.get("clear").and_then(|v| v.as_bool()).unwrap_or(false) {
        keep(&body, None);
        return Ok(json!({"body": body, "cleared": true}));
    }
    let mut keep_p = crate::architect::agent::in_world(e, p);
    if let Some(o) = keep_p.as_object_mut() {
        o.remove("map");
    }
    let (w, info) = plan_on(&e.cosmos.bodies[b].data.clone(), &keep_p)?;
    let km: f32 = w.roads.iter().filter(|r| !r.ferry).map(|r| r.length_km).sum();
    let site = e.sites[b];
    let mut out = json!({
        "body": body, "plan": info, "road_km": km, "ferries": w.roads.iter().filter(|r| r.ferry).count(),
        "cities": w.cities.iter().map(|c| { let l = site.to_local(c.dir * site.radius); let mut v = json!(c); v["distance_km"] = json!((l.x.hypot(l.z) / 1000.0).round()); v }).collect::<Vec<_>>(),
        "roads": w.roads.iter().map(|r| json!({"from": w.cities[r.a].name, "to": w.cities[r.b].name, "kind": r.kind, "km": r.length_km, "vehicles_per_day": r.vehicles_per_day})).collect::<Vec<_>>(),
        "ms": t0.elapsed().as_millis() as u64,
        "note": "The plan shows on world maps (make_map kind world). build_world_area builds the towns and roads round a spot.",
    });
    keep(&body, Some(w));
    if p.get("map").and_then(|v| v.as_bool()).unwrap_or(false) {
        out["map"] = crate::tools::call(e, "make_map", &json!({"kind": "world", "width": 1600, "height": 800, "projection": "flat"})).unwrap_or_else(|x| json!({"error": x.message}));
    }
    Ok(out)
}

fn body_name_of(e: &Engine, b: usize) -> String {
    e.cosmos.bodies[b].def.name.clone()
}

/// The end of a planet's road where it leaves the circle of `r` metres round the middle of an area.
fn leaves(site: &Site, line: &[DVec3], c: Vec2, r: f32) -> Vec<Vec2> {
    let pts: Vec<Vec2> = line
        .iter()
        .map(|d| {
            let l = site.to_local(*d * site.radius);
            Vec2::new(l.x as f32, l.z as f32)
        })
        .collect();
    pts.windows(2)
        .filter(|w| (w[0].distance(c) < r) != (w[1].distance(c) < r))
        .map(|w| {
            let (mut a, mut b) = if w[0].distance(c) < r { (w[0], w[1]) } else { (w[1], w[0]) };
            for _ in 0..20 {
                let m = (a + b) * 0.5;
                if m.distance(c) < r { a = m } else { b = m }
            }
            a
        })
        .collect()
}

/// What a caller may say about a planet as a whole. (The first three say when.)
const KNOBS: [&str; 7] = ["era", "year", "technology", "region", "describe", "wealth", "seed"];

fn pick(p: &Value, keys: &[&str]) -> Value {
    keys.iter().filter_map(|k| p.get(k).filter(|v| !v.is_null()).map(|v| (k.to_string(), v.clone()))).collect::<serde_json::Map<_, _>>().into()
}

pub fn build_world_area(e: &mut Engine, p: &Value) -> Result<Value, String> {
    let b = body_index(e);
    let body = body_name_of(e, b);
    let w = match world_of(&body) {
        Some(w) => w,
        None => {
            plan_world(e, &pick(p, &KNOBS))?;
            world_of(&body).ok_or("no plan of this world")?
        }
    };
    // the period as asked here, else the planet's
    let mut q = pick(&w.params, &KNOBS);
    if KNOBS[..3].iter().any(|k| p.get(k).is_some_and(|v| !v.is_null())) {
        KNOBS[..3].iter().for_each(|k| drop(q.as_object_mut().unwrap().remove(*k)));
    }
    q.as_object_mut().unwrap().extend(pick(p, &KNOBS).as_object().unwrap().clone());
    let (prof, _) = profile_from(&q);
    let seed = w.params.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let site = e.sites[b];
    let local = |d: DVec3| {
        let l = site.to_local(d * site.radius);
        Vec2::new(l.x as f32, l.z as f32)
    };
    let c = if let Some(n) = p.get("city").and_then(|v| v.as_str()) {
        let c = w.cities.iter().find(|c| c.name.eq_ignore_ascii_case(n)).ok_or_else(|| format!("no city '{n}'{}", crate::architect::did_you_mean(n, w.cities.iter().map(|c| c.name.as_str()))))?;
        local(c.dir)
    } else {
        match (p.get("x").and_then(|v| v.as_f64()), p.get("z").and_then(|v| v.as_f64())) {
            (Some(x), Some(z)) => Vec2::new(x as f32, z as f32),
            _ => {
                let l = e.player_local();
                Vec2::new(l.x as f32, l.z as f32)
            }
        }
    };
    let r = p.get("radius_km").and_then(|v| v.as_f64()).unwrap_or(8.0).clamp(1.0, 25.0) as f32 * 1000.0;
    let cap = p.get("max_population").and_then(|v| v.as_f64()).unwrap_or(4000.0) as f32;
    let most = p.get("max_places").and_then(|v| v.as_u64()).unwrap_or(7).clamp(1, 40) as usize;
    let data = e.cosmos.bodies[b].data.clone();
    let near = |v: &City| local(v.dir).distance(c) < r;
    let mut found: Vec<(City, bool)> = w.cities.iter().filter(|v| near(v)).map(|v| (v.clone(), true)).collect();
    let (old, _) = super::agent::known_places();
    let mut towns = towns_near(&data, site.dir(c.x as f64, c.y as f64), r as f64, seed, &prof.region);
    towns.sort_by(|a, b| b.population.total_cmp(&a.population));
    for t in towns {
        let q = local(t.dir);
        if found.len() < most && found.iter().all(|(o, big)| local(o.dir).distance(q) > if *big { 3200.0 } else { 1900.0 }) {
            found.push((t, false));
        }
    }
    // what stands already stays, and is joined too
    found.retain(|(t, _)| old.iter().all(|o| o.name != t.name && o.p().distance(local(t.dir)) > o.radius_m + 900.0));
    let mut made = vec![];
    for (t, big) in &found {
        let q = local(t.dir);
        let people = t.population.min(cap).max(40.0);
        let kind = match people as u32 {
            0..=250 => "hamlet",
            251..=1200 => "village",
            _ => "town",
        };
        let ask = json!({"name": t.name, "x": q.x, "z": q.y, "era": prof.era, "year": prof.year, "technology": prof.technology, "region": prof.region, "wealth": prof.wealth, "settlement": kind, "population": people as u32, "seed": hash(q.x as i64, q.y as i64, seed) % 100_000, "build": p.get("build").and_then(|v| v.as_bool()).unwrap_or(true), "nav": true});
        made.push(match crate::tools::call(e, "plan_settlement", &ask) {
            Ok(_) => json!({"name": t.name, "x": q.x.round(), "z": q.y.round(), "population": people, "city": big}),
            Err(x) => json!({"name": t.name, "error": x.message}),
        });
    }
    // the planet's roads run on past the edge of the area
    let mut joins: Vec<Value> = super::agent::known_places().0.iter().filter(|o| o.p().distance(c) < r + o.radius_m).map(|o| json!(o.name)).collect();
    if joins.is_empty() {
        return Err("there is no place fit for a town in this area; try elsewhere or a larger radius_km".into());
    }
    for (k, road) in w.roads.iter().enumerate().filter(|(_, r)| !r.ferry) {
        for (i, q) in leaves(&site, &road.line, c, r * 1.05).into_iter().enumerate() {
            let (a, b) = (&w.cities[road.a], &w.cities[road.b]);
            // towards the city that lies outside
            let far = if local(a.dir).distance(q) < local(b.dir).distance(q) && near(a) { b } else { a };
            joins.push(json!({"pos": [geom::r2(q.x), geom::r2(q.y)], "name": format!("{} road {}", far.name, k * 2 + i), "population": far.population.min(cap * 8.0)}));
        }
    }
    let mut out = json!({"area": {"x": c.x.round(), "z": c.y.round(), "radius_km": r / 1000.0}, "places": made, "joined": joins.len()});
    if joins.len() < 2 {
        out["note"] = json!("There is only one place in this area, so there was nothing to join it to: a larger radius_km finds its neighbours.");
        return Ok(out);
    }
    let mut ask = json!({"places": joins, "era": prof.era, "year": prof.year, "technology": prof.technology, "region": prof.region, "seed": seed, "build": p.get("build").and_then(|v| v.as_bool()).unwrap_or(true), "name": p.get("name").and_then(|v| v.as_str()).unwrap_or("highways")});
    for k in ["describe", "style", "kind", "wear", "max_km", "ways", "surface", "wealth"] {
        if let Some(v) = p.get(k) {
            ask[k] = v.clone();
        }
    }
    out["roads"] = super::agent::plan_highways(e, &ask)?;
    Ok(out)
}
