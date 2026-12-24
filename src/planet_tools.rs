//! What a simulated planet (geology.rs, geomap.rs) can tell a designer or an agent: its continents, ranges, rivers and
//! lakes with where they are (`planet_report`), the places that fit a purpose (`find_places`: a river mouth for a port, a pass
//! for a road, level ground by a lake), and pictures of what made them (`planet_report {map}`: plates, rain, rivers).

use crate::geology::{CH, CW, H, LEVEL_STEP, NB, OFFSET, W, WIDTH_STEP};
use crate::geomap::PlanetMap;
use serde_json::{json, Value};

const SEA: u32 = u32::MAX;

/// Latitude and longitude (degrees) of the middle of a cell.
fn latlon(i: usize) -> [f64; 2] {
    let (x, y) = (i % W, i / W);
    [90.0 - (y as f64 + 0.5) * 180.0 / H as f64, (x as f64 + 0.5) * 360.0 / W as f64 - 180.0]
}
fn r3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}
fn ll(i: usize) -> Value {
    let p = latlon(i);
    json!([r3(p[0]), r3(p[1])])
}

/// The rivers and lakes of a map, joined up.
struct Net<'a> {
    m: &'a PlanetMap,
    /// metres of a cell north to south, and of each row east to west
    my: f64,
    mx: Vec<f64>,
    /// the lake over a cell, from 1; 0 none
    lake: Vec<u32>,
    lakes: Vec<Vec<u32>>,
    /// river cells, highest water first
    order: Vec<u32>,
    /// metres of river above a cell, by its longest branch, and the cell that branch comes from
    len: Vec<f32>,
    from: Vec<u32>,
}

impl<'a> Net<'a> {
    fn h(&self, i: usize) -> f32 {
        self.m.land[i][0] as f32 - OFFSET
    }
    fn width(&self, i: usize) -> f32 {
        self.m.water[i][2] as f32 * WIDTH_STEP
    }
    fn river(&self, i: usize) -> bool {
        self.m.water[i][1] & 8 != 0
    }
    fn level(&self, i: usize) -> f32 {
        self.m.water[i][0] as f32 * LEVEL_STEP
    }
    fn area(&self, i: usize) -> f64 {
        self.mx[i / W] * self.my * 1.0e-6
    }
    fn nb(i: usize, k: usize) -> Option<usize> {
        let y = (i / W) as i32 + NB[k].1;
        (0..H as i32).contains(&y).then(|| y as usize * W + ((i % W) as i32 + NB[k].0).rem_euclid(W as i32) as usize)
    }
    fn down(&self, i: usize) -> usize {
        Self::nb(i, (self.m.water[i][1] & 7) as usize).unwrap_or(i)
    }
    fn step(&self, i: usize, j: usize) -> f64 {
        let (a, b) = ((i % W) as i32, (j % W) as i32);
        let dx = if a == b { 0.0 } else { self.mx[i / W] };
        let dy = if i / W == j / W { 0.0 } else { self.my };
        dx.hypot(dy)
    }

    fn new(m: &'a PlanetMap) -> Net<'a> {
        let my = m.cell_m() as f64;
        let n = W * H;
        let mut s = Net { m, my, mx: (0..H).map(|y| my * ((90.0 - (y as f64 + 0.5) * 180.0 / H as f64).to_radians()).cos()).collect(), lake: vec![0; n], lakes: vec![vec![]], order: vec![], len: vec![0.0; n], from: vec![SEA; n] };
        for i in 0..n {
            if m.water[i][3] > 0 && s.lake[i] == 0 {
                let id = s.lakes.len() as u32;
                let mut c = vec![i as u32];
                s.lake[i] = id;
                let mut k = 0;
                while k < c.len() {
                    for d in 0..8 {
                        if let Some(j) = Self::nb(c[k] as usize, d)
                            && s.lake[j] == 0 && m.water[j][3] == m.water[i][3]
                        {
                            s.lake[j] = id;
                            c.push(j as u32);
                        }
                    }
                    k += 1;
                }
                s.lakes.push(c);
            }
        }
        s.order = (0..n as u32).filter(|i| s.river(*i as usize)).collect();
        s.order.sort_by_key(|i| std::cmp::Reverse(m.water[*i as usize][0]));
        let mut through = vec![(0.0f32, SEA); s.lakes.len()];
        for k in 0..s.order.len() {
            let i = s.order[k] as usize;
            let l = s.lake[i] as usize;
            if l > 0 && through[l].1 != SEA {
                (s.len[i], s.from[i]) = through[l];
            }
            let j = s.down(i);
            let v = s.len[i] + s.step(i, j) as f32;
            if s.lake[j] > 0 {
                let t = &mut through[s.lake[j] as usize];
                if v > t.0 {
                    *t = (v, i as u32);
                }
            } else if v > s.len[j] {
                (s.len[j], s.from[j]) = (v, i as u32);
            }
        }
        s
    }

    /// River cells whose water leaves the land here, longest river first.
    fn mouths(&self) -> Vec<usize> {
        let mut v: Vec<usize> = self.order.iter().map(|i| *i as usize).filter(|i| { let j = self.down(*i); !self.river(j) && self.lake[j] == 0 }).collect();
        v.sort_by(|a, b| self.len[*b].total_cmp(&self.len[*a]));
        v
    }

    fn source(&self, mut i: usize) -> usize {
        while self.from[i] != SEA {
            i = self.from[i] as usize;
        }
        i
    }

    fn lake_json(&self, id: usize) -> Value {
        let c = &self.lakes[id];
        let deep = *c.iter().min_by_key(|i| self.m.land[**i as usize][0]).unwrap() as usize;
        let lv = (self.m.water[deep][3] - 1) as f32 * LEVEL_STEP;
        let out = c.iter().map(|i| *i as usize).find(|i| self.river(*i));
        json!({"at": ll(deep), "area_km2": round(c.iter().map(|i| self.area(*i as usize)).sum(), 1), "level_m": lv.round(), "depth_m": (lv - self.h(deep)).round(), "outlet": out.map(ll), "salt": out.is_none()})
    }
}

fn round(v: f64, d: i32) -> f64 {
    let k = 10f64.powi(d);
    (v * k).round() / k
}

/// Cells joined to each other for which `on` holds: their lists, biggest first.
fn regions(on: &[bool]) -> Vec<Vec<u32>> {
    let mut seen = vec![false; on.len()];
    let mut out = vec![];
    for i in 0..on.len() {
        if !on[i] || seen[i] {
            continue;
        }
        seen[i] = true;
        let mut c = vec![i as u32];
        let mut k = 0;
        while k < c.len() {
            for d in 0..8 {
                if let Some(j) = Net::nb(c[k] as usize, d)
                    && on[j] && !seen[j]
                {
                    seen[j] = true;
                    c.push(j as u32);
                }
            }
            k += 1;
        }
        out.push(c);
    }
    out.sort_by_key(|c: &Vec<u32>| std::cmp::Reverse(c.len()));
    out
}

/// The middle of a region: its cell nearest to the mean of its directions.
fn middle(c: &[u32]) -> usize {
    let dir = |i: u32| {
        let p = latlon(i as usize);
        crate::universe::dir_from_latlon(p[0], p[1])
    };
    let sum = c.iter().step_by((c.len() / 4000).max(1)).map(|i| dir(*i)).fold(glam::DVec3::ZERO, |a, b| a + b).normalize_or_zero();
    c.iter().step_by((c.len() / 4000).max(1)).copied().max_by(|a, b| dir(*a).dot(sum).total_cmp(&dir(*b).dot(sum))).unwrap_or(c[0]) as usize
}

/// The planet in numbers: seas, continents, ranges, rivers, lakes, climate.
pub fn report(m: &PlanetMap, count: usize) -> Value {
    let net = Net::new(m);
    let n = W * H;
    let (mut all, mut land, mut sum_h, mut wet, mut warm, mut dry, mut cold) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    let (mut top, mut low) = (0usize, 0usize);
    for i in 0..n {
        let a = net.area(i);
        all += a;
        let h = net.h(i);
        if h > net.h(top) {
            top = i;
        }
        if h < net.h(low) {
            low = i;
        }
        if h > 0.0 {
            land += a;
            sum_h += a * h as f64;
            let (t, w) = (m.land[i][1] as f64 / 65535.0, m.land[i][2] as f64 / 65535.0);
            warm += a * t;
            wet += a * w;
            dry += a * (w < 0.25) as u8 as f64;
            cold += a * (t < 0.15) as u8 as f64;
        }
    }
    let on: Vec<bool> = (0..n).map(|i| net.h(i) > 0.0).collect();
    let km2 = |c: &[u32]| c.iter().map(|i| net.area(*i as usize)).sum::<f64>();
    let lands = regions(&on);
    let big = |c: &Vec<u32>| km2(c) > 0.004 * all;
    let continents: Vec<Value> = lands.iter().filter(|c| big(c)).take(count).map(|c| {
        let peak = *c.iter().max_by_key(|i| m.land[**i as usize][0]).unwrap() as usize;
        json!({"at": ll(middle(c)), "area_km2": km2(c).round(), "highest": {"at": ll(peak), "height_m": net.h(peak)}})
    }).collect();
    let high: Vec<bool> = (0..n).map(|i| net.h(i) > 900.0 && m.land[i][3] > 20_000).collect();
    let ranges: Vec<Value> = regions(&high).iter().filter(|c| c.len() > 60).take(count).map(|c| {
        let peak = *c.iter().max_by_key(|i| m.land[**i as usize][0]).unwrap() as usize;
        json!({"at": ll(middle(c)), "area_km2": km2(c).round(), "highest": {"at": ll(peak), "height_m": net.h(peak)}})
    }).collect();
    let rivers: Vec<Value> = net.mouths().into_iter().take(count).map(|i| {
        let s = net.source(i);
        json!({"mouth": ll(i), "source": ll(s), "length_km": round(net.len[i] as f64 / 1000.0, 1), "falls_m": (net.level(s) - net.level(i)).round(), "width_at_mouth_m": net.width(i).round()})
    }).collect();
    let mut by: Vec<usize> = (1..net.lakes.len()).collect();
    by.sort_by_key(|k| std::cmp::Reverse(net.lakes[*k].len()));
    json!({
        "seed": m.seed, "rules": m.rules,
        "land_share": round(land / all, 3), "land_km2": land.round(), "mean_land_height_m": (sum_h / land.max(1e-9)).round(),
        "highest": {"at": ll(top), "height_m": net.h(top)}, "deepest_sea": {"at": ll(low), "depth_m": -net.h(low)},
        "plates": m.overview.plate.iter().copied().max().unwrap_or(0) as u32 + 1,
        "climate": {"mean_land_temperature": round(warm / land.max(1e-9), 3), "mean_land_moisture": round(wet / land.max(1e-9), 3), "arid_share": round(dry / land.max(1e-9), 3), "frozen_share": round(cold / land.max(1e-9), 3), "units": "temperature 0 polar .. 1 equatorial, moisture 0 desert .. 1 rainforest"},
        "continents": continents, "islands": lands.iter().filter(|c| !big(c)).count(),
        "ranges": ranges, "rivers": rivers, "river_mouths": net.mouths().len(),
        "lakes": by.iter().take(count).map(|k| net.lake_json(*k)).collect::<Vec<_>>(), "lake_count": net.lakes.len() - 1,
    })
}

pub const PLACES: &[&str] = &["peak", "pass", "river", "river_mouth", "confluence", "waterfall", "lake", "coast", "harbour", "valley", "plain", "island"];

/// Places of a kind, the best first, at least `apart_km` from each other. `near` = (direction, km).
pub fn places(m: &PlanetMap, kind: &str, count: usize, near: Option<([f64; 2], f64)>, apart_km: f64, want: &(dyn Fn(f32, f32, f32) -> bool + Sync)) -> Result<Vec<Value>, String> {
    let net = Net::new(m);
    let n = W * H;
    let dir = |i: usize| {
        let p = latlon(i);
        crate::universe::dir_from_latlon(p[0], p[1])
    };
    let r = m.radius as f64 / 1000.0;
    let around = near.map(|(p, km)| (crate::universe::dir_from_latlon(p[0], p[1]), (km / r).min(std::f64::consts::PI).cos()));
    let ok = |i: usize| {
        let t = m.land[i];
        latlon(i)[0].abs() < 82.0 && want(net.h(i), t[1] as f32 / 65535.0, t[2] as f32 / 65535.0) && around.is_none_or(|(d, c)| dir(i).dot(d) >= c)
    };
    // (the ring of 8 cells round a cell)
    let ring = |i: usize| (0..8).filter_map(move |k| Net::nb(i, k));
    let level = |i: usize| ring(i).chain(ring(i).flat_map(ring)).fold(0.0f32, |a, j| a.max((net.h(j) - net.h(i)).abs()));
    let relief = |i: usize| m.land[i][3] as f32 / 65535.0;
    // each kind's score; None = not such a place
    let score = |i: usize| -> Option<f32> {
        let h = net.h(i);
        match kind {
            "peak" => (h > 150.0 && ring(i).all(|j| net.h(j) < h)).then(|| h * (0.3 + relief(i))),
            // (a saddle: round it the ground goes up, down, up, down)
            "pass" => {
                if h < 300.0 || relief(i) < 0.35 {
                    return None;
                }
                let v: Vec<f32> = ring(i).map(|j| net.h(j) - h).collect();
                let turns = (0..v.len()).filter(|k| (v[*k] > 0.0) != (v[(*k + 1) % v.len()] > 0.0)).count();
                (turns >= 4).then(|| v.iter().fold(0.0f32, |a, b| a.max(*b)))
            }
            "river" => (net.river(i) && h > 0.0).then(|| net.width(i)),
            "river_mouth" => (net.river(i) && { let j = net.down(i); !net.river(j) && net.lake[j] == 0 }).then(|| net.width(i)),
            "confluence" => {
                let v: Vec<f32> = ring(i).filter(|j| net.river(*j) && net.down(*j) == i).map(|j| net.width(j)).collect();
                (net.river(i) && v.len() >= 2).then(|| { let mut v = v; v.sort_by(|a, b| b.total_cmp(a)); v[1] })
            }
            "waterfall" => {
                let j = net.down(i);
                let s = (net.level(i) - net.level(j)) / net.step(i, j).max(1.0) as f32;
                (net.river(i) && s > 0.06).then(|| s * net.width(i).sqrt())
            }
            "lake" => (net.lake[i] > 0 && net.lakes[net.lake[i] as usize][0] == i as u32).then(|| net.lakes[net.lake[i] as usize].len() as f32),
            "coast" => (h > 0.0 && ring(i).any(|j| net.h(j) <= 0.0)).then(|| 1.0 / (1.0 + 0.05 * level(i)) + 0.002 * net.width(i)),
            // (deep water close by, land on most sides of it, and level ground behind)
            "harbour" => {
                if !(h > 0.0 && h < 60.0 && ring(i).any(|j| net.h(j) < -4.0)) {
                    return None;
                }
                let two: Vec<usize> = ring(i).flat_map(ring).collect();
                let sea = two.iter().filter(|j| net.h(**j) <= 0.0).count() as f32 / two.len() as f32;
                (sea < 0.55).then(|| 1.0 - (sea - 0.33).abs() * 2.0 + 0.01 * net.width(i).min(60.0) - 0.004 * level(i))
            }
            // (level ground by a river, high ground to both sides)
            "valley" => {
                if !net.river(i) || h < 5.0 {
                    return None;
                }
                let up = ring(i).flat_map(ring).filter(|j| net.h(*j) > h + 120.0).count() as f32;
                let flat = ring(i).filter(|j| (net.h(*j) - h).abs() < 25.0).count() as f32;
                (up >= 5.0 && flat >= 2.0).then(|| flat + 0.2 * up + 0.05 * net.width(i))
            }
            "plain" => (h > 3.0 && net.lake[i] == 0).then(|| 1.0 / (1.0 + 0.1 * level(i))),
            "island" => None,
            _ => None,
        }
    };
    let mut list: Vec<(f32, usize, Value)> = if kind == "island" {
        let on: Vec<bool> = (0..n).map(|i| net.h(i) > 0.0).collect();
        regions(&on).iter().skip(1).filter(|c| c.len() >= 6 && c.len() < n / 250).map(|c| (c.len() as f32, middle(c), json!({"area_km2": round(c.iter().map(|i| net.area(*i as usize)).sum(), 1)}))).filter(|c| ok(c.1)).collect()
    } else if PLACES.contains(&kind) {
        use rayon::prelude::*;
        (0..n).into_par_iter().filter(|i| net.h(*i) > 0.0 && ok(*i)).filter_map(|i| score(i).map(|s| (s, i, Value::Null))).collect()
    } else {
        return Err(format!("unknown kind '{kind}' (one of {})", PLACES.join(", ")));
    };
    list.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
    let far = (apart_km / r).cos();
    let mut kept: Vec<(glam::DVec3, Value)> = vec![];
    for (_, i, extra) in list {
        if kept.len() >= count {
            break;
        }
        let d = dir(i);
        if kept.iter().any(|k| k.0.dot(d) > far) {
            continue;
        }
        let t = m.land[i];
        let mut v = json!({"lat": r3(latlon(i)[0]), "lon": r3(latlon(i)[1]), "height_m": net.h(i), "temperature": round(t[1] as f64 / 65535.0, 2), "moisture": round(t[2] as f64 / 65535.0, 2), "relief": round(t[3] as f64 / 65535.0, 2)});
        if let Some(o) = extra.as_object() {
            v.as_object_mut().unwrap().extend(o.clone());
        }
        if net.river(i) {
            v["river_width_m"] = json!(net.width(i).round());
            v["river_km_above"] = json!(round(net.len[i] as f64 / 1000.0, 1));
        }
        if net.lake[i] > 0 {
            v["lake"] = net.lake_json(net.lake[i] as usize);
        }
        if let Some((c, _)) = around {
            v["distance_km"] = json!(round(d.dot(c).clamp(-1.0, 1.0).acos() * r, 1));
        }
        kept.push((d, v));
    }
    Ok(kept.into_iter().map(|k| k.1).collect())
}

pub const MAPS: &[&str] = &["land", "height", "plates", "uplift", "rain", "temperature", "moisture", "relief", "rivers"];

/// A picture of the planet (latitude/longitude grid, north up): the land as it is, or one of the things that made it.
pub fn picture(m: &PlanetMap, show: &str, width: u32) -> Result<image::RgbImage, String> {
    if !MAPS.contains(&show) {
        return Err(format!("unknown map '{show}' (one of {})", MAPS.join(", ")));
    }
    let height = width / 2;
    let step = W as f32 / width as f32;
    let ramp = |v: f32, c: &[[f32; 3]]| -> [f32; 3] {
        let x = v.clamp(0.0, 1.0) * (c.len() - 1) as f32;
        let i = (x as usize).min(c.len() - 2);
        let t = x - i as f32;
        [0, 1, 2].map(|k| c[i][k] + (c[i + 1][k] - c[i][k]) * t)
    };
    let o = &m.overview;
    let mut img = image::RgbImage::new(width, height);
    for (px, py, p) in img.enumerate_pixels_mut() {
        let (x, y) = (((px as f32 + 0.5) * step) as usize % W, (((py as f32 + 0.5) * step) as usize).min(H - 1));
        let i = y * W + x;
        let t = m.land[i];
        let h = t[0] as f32 - OFFSET;
        let (tt, mm, rel) = (t[1] as f32 / 65535.0, t[2] as f32 / 65535.0, t[3] as f32 / 65535.0);
        // light from the north-west
        let e = |dx: i32, dy: i32| m.land[(y as i32 + dy).clamp(0, H as i32 - 1) as usize * W + (x as i32 + dx).rem_euclid(W as i32) as usize][0] as f32;
        let lit = (1.0 + (e(1, 0) - e(-1, 0) + e(0, 1) - e(0, -1)) * 0.5 / m.cell_m() * 1.6).clamp(0.45, 1.5);
        let c = y * CH / H * CW + x * CW / W;
        let sea = h <= 0.0;
        let water = ramp(-h / 4500.0, &[[96.0, 158.0, 190.0], [38.0, 92.0, 148.0], [18.0, 46.0, 96.0], [10.0, 28.0, 66.0]]);
        let grey = if sea { [196.0, 208.0, 216.0] } else { [226.0, 224.0, 216.0] };
        // the widest river and any lake under the pixel
        let k = step.ceil().max(1.0) as usize;
        let (mut riv, mut lake) = (0.0f32, false);
        for dy in 0..k {
            for dx in 0..k {
                let w = m.water[(y + dy).min(H - 1) * W + (x + dx) % W];
                riv = riv.max(w[2] as f32 * WIDTH_STEP);
                lake |= w[3] > 0;
            }
        }
        let mut col = match show {
            "land" if sea => water,
            "land" => {
                let low = ramp(mm, &[[214.0, 184.0, 130.0], [198.0, 184.0, 118.0], [138.0, 156.0, 78.0], [62.0, 112.0, 50.0], [34.0, 86.0, 40.0]]);
                let cold = ramp(1.0 - tt / 0.30, &[[0.0; 3], [1.0; 3]])[0];
                let snow = ((0.17 - tt) / 0.06).clamp(0.0, 1.0);
                let rock = ((h - 1500.0) / 2200.0).clamp(0.0, 1.0) * 0.7;
                [0, 1, 2].map(|k| {
                    let a = low[k] + ([128.0, 122.0, 100.0][k] - low[k]) * cold;
                    let a = a + ([140.0, 128.0, 116.0][k] - a) * rock;
                    a + ([240.0, 244.0, 250.0][k] - a) * snow
                })
            }
            "height" if sea => water,
            "height" => ramp(h / 4000.0, &[[86.0, 132.0, 78.0], [196.0, 190.0, 124.0], [176.0, 126.0, 82.0], [150.0, 120.0, 112.0], [250.0, 250.0, 250.0]]),
            "plates" => {
                let g = o.plate[c] as f32 * 0.618_034;
                let g = (g - g.floor()) * 6.0;
                let f = |s: f32| 90.0 + 130.0 * (((g + s) % 6.0 - 3.0).abs() - 1.0).clamp(0.0, 1.0);
                let k = if sea { 0.62 } else { 1.0 };
                [f(0.0) * k, f(4.0) * k, f(2.0) * k]
            }
            "uplift" => ramp(o.uplift[c] * 0.6 + 0.35, &[[52.0, 92.0, 160.0], [150.0, 178.0, 200.0], [236.0, 228.0, 206.0], [214.0, 130.0, 70.0], [130.0, 30.0, 30.0]]),
            "rain" => ramp((o.rain[c] / 3000.0).sqrt(), &[[240.0, 220.0, 170.0], [214.0, 216.0, 150.0], [118.0, 184.0, 156.0], [48.0, 122.0, 180.0], [30.0, 40.0, 120.0]]),
            "temperature" => ramp(tt, &[[236.0, 240.0, 250.0], [110.0, 150.0, 210.0], [130.0, 190.0, 160.0], [240.0, 210.0, 110.0], [200.0, 70.0, 40.0]]),
            "moisture" => ramp(mm, &[[226.0, 196.0, 140.0], [220.0, 214.0, 140.0], [110.0, 170.0, 90.0], [24.0, 96.0, 70.0]]),
            "relief" => ramp(rel, &[[236.0, 232.0, 220.0], [190.0, 160.0, 120.0], [96.0, 56.0, 44.0]]),
            _ => grey,
        };
        if show != "plates" || !sea {
            let k = if sea { 1.0 + (lit - 1.0) * 0.35 } else { lit };
            col = col.map(|v| v * k);
        }
        if matches!(show, "land" | "height" | "rivers" | "rain" | "moisture") && !sea {
            let min = if show == "rivers" { 2.0 } else { 9.0 * step.sqrt() };
            let a = if lake { 1.0 } else { ((riv - min) / (2.0 * min)).clamp(0.0, 1.0) * 0.9 };
            col = [0, 1, 2].map(|k| col[k] + ([44.0, 104.0, 160.0][k] - col[k]) * a);
        }
        *p = image::Rgb(col.map(|v| v.clamp(0.0, 255.0) as u8));
    }
    Ok(img)
}

/// A simulated planet's map, or why there is none.
pub fn map_of<'a>(e: &'a crate::engine::Engine, b: usize) -> Result<&'a std::sync::Arc<PlanetMap>, String> {
    let rt = &e.cosmos.bodies[b];
    rt.data.geo.as_ref().ok_or_else(|| format!("{} is not a simulated planet: set_terrain {{\"body\": \"{}\", \"preset\": \"simulated\", \"biomes\": \"all\"}} makes it one", rt.def.name, rt.def.name))
}

pub fn planet_report(e: &mut crate::engine::Engine, b: usize, p: &Value) -> Result<Value, String> {
    let m = map_of(e, b)?.clone();
    let mut v = report(&m, p.get("count").and_then(|x| x.as_u64()).unwrap_or(6).clamp(1, 50) as usize);
    v["body"] = json!(e.cosmos.bodies[b].def.name);
    if let Some(show) = p.get("map").and_then(|x| x.as_str()) {
        let img = picture(&m, show, p.get("width").and_then(|x| x.as_u64()).unwrap_or(2048).clamp(256, W as u64) as u32)?;
        let path = p.get("path").and_then(|x| x.as_str()).map(String::from).unwrap_or_else(|| format!("screenshots/planet_{show}.png"));
        if let Some(d) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(d);
        }
        img.save(&path).map_err(|e| format!("{path}: {e}"))?;
        v["map"] = json!({"show": show, "path": path, "width": img.width(), "height": img.height(), "projection": "latitude/longitude, north up, longitude -180 at the left edge"});
    }
    Ok(v)
}

pub fn find_places(e: &mut crate::engine::Engine, b: usize, p: &Value) -> Result<Value, String> {
    let m = map_of(e, b)?.clone();
    let f = |k: &str| p.get(k).and_then(|x| x.as_f64());
    let kind = p.get("kind").and_then(|x| x.as_str()).ok_or_else(|| format!("kind is needed: {}", PLACES.join(", ")))?;
    let near = match (f("lat"), f("lon")) {
        (Some(a), Some(o)) => Some(([a, o], f("within_km").unwrap_or(100.0))),
        (None, None) if f("within_km").is_some() => {
            let (a, o) = crate::universe::latlon_from_dir(e.player.pos);
            Some(([a, o], f("within_km").unwrap()))
        }
        (None, None) => None,
        _ => return Err("give both lat and lon, or neither".into()),
    };
    let rng = |k: &str, d: [f32; 2]| -> Result<[f32; 2], String> { p.get(k).map_or(Ok(d), |v| serde_json::from_value(v.clone()).map_err(|_| format!("{k}: expected [lowest, highest]"))) };
    let (h, t, w) = (rng("height", [f32::MIN, f32::MAX])?, rng("temperature", [0.0, 1.0])?, rng("moisture", [0.0, 1.0])?);
    let want = |a: f32, b: f32, c: f32| (h[0]..=h[1]).contains(&a) && (t[0]..=t[1]).contains(&b) && (w[0]..=w[1]).contains(&c);
    let list = places(&m, kind, f("count").unwrap_or(5.0).clamp(1.0, 100.0) as usize, near, f("apart_km").unwrap_or(20.0).max(0.0), &want)?;
    Ok(json!({"body": e.cosmos.bodies[b].def.name, "kind": kind, "places": list}))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every kind of place is found, is what it says it is, and lies where it was looked for; every map draws.
    #[test]
    fn places_and_maps_are_true_to_the_planet() {
        let m = crate::geomap::get(244, 320_000.0, &Default::default());
        let any = |_: f32, _: f32, _: f32| true;
        for kind in PLACES {
            let list = places(&m, kind, 4, None, 20.0, &any).unwrap();
            assert_eq!(list.len(), 4, "{kind}");
            let at: Vec<glam::DVec3> = list.iter().map(|p| crate::universe::dir_from_latlon(p["lat"].as_f64().unwrap(), p["lon"].as_f64().unwrap())).collect();
            for (i, p) in list.iter().enumerate() {
                assert!(at[..i].iter().all(|q| q.angle_between(at[i]) * 320.0 > 19.0), "{kind}: two places in one spot");
                let river = p["river_width_m"].as_f64().unwrap_or(0.0);
                match *kind {
                    "river" | "river_mouth" | "confluence" | "waterfall" => assert!(river > 0.0, "{kind} without a river: {p}"),
                    "lake" => assert!(p["lake"].is_object(), "{p}"),
                    "peak" => assert!(p["height_m"].as_f64().unwrap() > 1000.0, "{p}"),
                    _ => {}
                }
            }
        }
        let cool = |_: f32, t: f32, _: f32| t < 0.4;
        for p in places(&m, "valley", 5, Some(([-44.0, -79.0], 60.0)), 5.0, &cool).unwrap() {
            assert!(p["temperature"].as_f64().unwrap() <= 0.4, "{p}");
            let d = crate::universe::dir_from_latlon(p["lat"].as_f64().unwrap(), p["lon"].as_f64().unwrap());
            assert!(d.angle_between(crate::universe::dir_from_latlon(-44.0, -79.0)) * 320.0 < 61.0, "{p}");
        }
        assert!(places(&m, "casino", 1, None, 1.0, &any).is_err());
        for show in MAPS {
            let img = picture(&m, show, 512).unwrap();
            assert_eq!((img.width(), img.height()), (512, 256), "{show}");
            let first = *img.get_pixel(0, 0);
            assert!(img.pixels().any(|p| *p != first), "the {show} map is one colour");
        }
        let r = report(&m, 3);
        assert!((r["land_share"].as_f64().unwrap() - 0.38).abs() < 0.1, "{}", r["land_share"]);
        assert_eq!(r["rivers"].as_array().unwrap().len(), 3);
    }
}
