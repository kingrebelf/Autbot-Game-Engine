//! River deltas (AUDIT W11): where a big river meets the sea it fans out into a few branching channels
//! (distributaries) with low bars of sand and mud between them, instead of one straight mouth. The fan lies in
//! the river layer's band of the coast: from where the broad land stands 5 ks above the sea (the apex) out to
//! where the sea bed lies 7.6 ks under it (the lobed front), so it is as long as the shelf there is gentle,
//! and it widens from the river's own width to 0.5-1.5 km on either side of the line. Its sides are frayed and
//! its front lobed by noise; the channels split three times along it, unevenly and not everywhere, and wander;
//! the bars between them stand 0-1 m (times the relief) above the sea, lower towards the front, with lagoons
//! where they dip under it. Only some coasts have deltas (a third of them, a 32 km field), the same for both sides of a river.
//! The heights change only inside the fan, by a few metres. Twins: `delta_reach`, `delta_cut` in planet.wgsl;
//! the river layer loops (procgen.rs, planet.wgsl, terrain.wgsl) call them.

use crate::procgen::{smoothstep, vnoise3, GpuLayer, WPos};

/// Is there a delta at a place of a river layer: (share of the coast that has one 0..1, the fan's widest half
/// width in metres, how far along the fan the place is: 0 at the apex, 1 at the front, more out to sea).
/// None (share 0) above the apex, beyond `umax` along it, where the layer's mask shuts its rivers out.
/// Twin of delta_reach in planet.wgsl.
pub fn delta_reach(l: &GpuLayer, sea: f32, land: f32, mf: f32, p: WPos, seed: u32, umax: f32) -> (f32, f32, f32) {
    let ks = l.x[0];
    let u = (sea + 5.0 * ks - land) / (12.6 * ks);
    if mf <= 0.0 || l.v[0] <= 0.0 || u < -0.05 || u > umax {
        return (0.0, 0.0, u);
    }
    let r = vnoise3(p, 1, 15, seed ^ 0xde17).x;
    let pres = smoothstep(-0.05, 0.1, r) * mf.min(1.0) * l.v[0].min(1.0);
    (pres, 500.0 + 1000.0 * smoothstep(0.1, 0.5, r), u)
}

/// The delta at a place: (share of the blend 0..1, the height it pulls to, how much of the fan this is 0..1 (the
/// ground and the plants read it), the silt plume in the water 0..1). `side`: the signed distance to the river's
/// line (1e9 where it is far), `sd0` the same without the bends; (pres, wm, u) from `delta_reach`; `lmin` the
/// detail limit (0 on the CPU). Twin of delta_cut in planet.wgsl.
#[allow(clippy::too_many_arguments)]
pub fn delta_cut(l: &GpuLayer, sea: f32, h: f32, side: f32, sd0: f32, pres: f32, wm: f32, u: f32, p: WPos, seed: u32, lmin: f32) -> (f32, f32, f32, f32) {
    let ks = l.x[0];
    // the outline: frayed sides, a lobed front (1 km and 256 m)
    let o1 = vnoise3(p, 1, 10, seed ^ 0xde21).x;
    let o2 = vnoise3(p, 1, 8, seed ^ 0xde22).x;
    let w = (wm * (0.04 + 0.96 * smoothstep(-0.02, 0.8, u)) * (1.0 + 0.3 * (0.6 * o1 + 0.4 * o2))).max(1.0);
    // (hills that stand well above the fan keep their shape: the broad land is low there, the ground is not)
    let fan = (1.0 - smoothstep(0.65, 1.0, side.abs() / w)) * smoothstep(-0.05, 0.1, u) * (1.0 - smoothstep(0.8, 1.05, u + 0.15 * (o1 - o2))) * pres * (1.0 - smoothstep(4.0 * ks, 10.0 * ks, h - sea));
    // the plume: silt carried out to sea along the river's line, wider and fainter as it goes
    let plume = (1.0 - smoothstep(0.5, 1.2, sd0.abs() / (wm * (0.35 + 0.25 * u)))) * smoothstep(0.0, 0.3, u) * (1.0 - smoothstep(1.0, 1.8, u + 0.4 * o1)) * pres;
    if fan <= 0.0 {
        return (0.0, h, 0.0, plume);
    }
    // the distributaries: a split tree three deep across the fan (c: from minus one to one side to side); each split opens over
    // a stretch of the way, some later than others, one in five not at all, the two arms unequal; and they wander
    let c = side / w + 0.12 * smoothstep(0.1, 0.4, u) * vnoise3(p, 1, 9, seed ^ 0xde23).x;
    let g = vnoise3(p, 1, 13, seed ^ 0xde24).x;
    let mut dmin = 9.0f32;
    // (while loops: the twin test reads the numbers, and a range would read as one)
    let mut leaf = 0u32;
    while leaf < 8 {
        let mut cc = 0.0;
        let mut half = 0.42;
        let mut lvl = 0u32;
        while lvl < 3 {
            let id = (1u32 << lvl) + (leaf >> (3 - lvl));
            let x = id as f32 * 0.618034 + g * 3.7;
            let hs = x - x.floor();
            let u0 = 0.1 + 0.2 * lvl as f32 + 0.15 * hs;
            let mut open = smoothstep(u0, u0 + 0.3, u);
            if lvl > 0 && hs > 0.8 {
                open = 0.0;
            }
            if (leaf >> (2 - lvl)) & 1 == 1 {
                cc += half * (0.55 + 0.9 * hs) * open;
            } else {
                cc -= half * (1.45 - 0.9 * hs) * open;
            }
            half *= 0.5;
            lvl += 1;
        }
        dmin = dmin.min((c - cc).abs());
        leaf += 1;
    }
    let dm = dmin * w;
    let wch = (2.2 * l.v[1] + 30.0) * (1.0 - 0.45 * smoothstep(0.1, 0.9, u));
    let wcl = wch.max(0.6 * lmin);
    let ch = 1.0 - smoothstep(0.4 * wcl, wcl, dm);
    // the bars (128 and 32 m), lower towards the front; a low levee along each channel
    let b1 = vnoise3(p, 1, 7, seed ^ 0xde25).x;
    let b2 = vnoise3(p, 1, 5, seed ^ 0xde26).x;
    let levee = smoothstep(wcl, 1.5 * wcl, dm) * (1.0 - smoothstep(1.5 * wcl, 4.0 * wcl, dm));
    let bar = sea + ks * (0.45 + 0.35 * b1 + 0.15 * b2 - 0.35 * u.clamp(0.0, 1.0) + 0.3 * levee);
    let tgt = bar + (sea - 1.8 * ks - bar) * ch;
    (fan, tgt, fan, plume)
}

#[cfg(test)]
mod tests {
    use crate::procgen::WPos;
    use glam::DVec3;

    /// Lists river deltas on the home planet (seed `SEED`, every `STEP` km): one line per fan, with its climate.
    #[test]
    #[ignore]
    fn deltas_map() {
        use crate::universe::{Cosmos, Universe};
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let step: f64 = std::env::var("STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let body = cosmos.bodies[cosmos.home].data.clone();
        let (r, sea) = (body.radius, body.sea_level);
        let n_lat = (std::f64::consts::PI * r / (step * 1000.0)) as i32;
        let mut found: Vec<(f64, f64, f32)> = vec![];
        for i in 0..n_lat {
            let lat = -90.0 + 180.0 * (i as f64 + 0.5) / n_lat as f64;
            let n_lon = ((2.0 * std::f64::consts::PI * r * lat.to_radians().cos()) / (step * 1000.0)).max(1.0) as i32;
            for j in 0..n_lon {
                let lon = -180.0 + 360.0 * (j as f64 + 0.5) / n_lon as f64;
                let (la, lo) = (lat.to_radians(), lon.to_radians());
                let d = DVec3::new(la.cos() * lo.cos(), la.sin(), la.cos() * lo.sin());
                let p = WPos::from_d(d * r);
                let (h, rv) = body.height_river(p, d.as_vec3(), &[]);
                if rv.delta < 0.6 || h < sea - 0.5 {
                    continue;
                }
                if let Some(f) = found.iter_mut().find(|f| (f.0 - lat).abs() < 0.5 && (f.1 - lon).abs() < 0.5 / la.cos().max(0.1)) {
                    f.2 += 1.0;
                    continue;
                }
                found.push((lat, lon, 1.0));
                let cp = body.climate.as_ref().map(|c| c.point(&body, p, d.as_vec3(), sea + 0.5));
                let name = body.biome_name(p, d.as_vec3(), h, 0.0);
                println!("delta {lat:.4},{lon:.4} h {:.2} {name} temp {:.2} moist {:.2}", h - sea, cp.map_or(0.0, |c| c.temp), cp.map_or(0.0, |c| c.moist));
            }
        }
        for f in &found {
            println!("fan {:.4},{:.4} {} points", f.0, f.1, f.2);
        }
        println!("{} deltas", found.len());
    }

    /// A map of the ground round a place (`SITE`=lat,lon, `SPAN` metres, `PX` pixels) as a picture (`OUT`):
    /// water blue by depth, land by height, a delta's fan tinted by its biome (marsh green, mangrove dark green,
    /// mud brown), and the river's line.
    #[test]
    #[ignore]
    fn delta_picture() {
        use crate::universe::{Cosmos, Universe};
        let env = |k: &str| std::env::var(k).ok();
        let seed: u32 = env("SEED").and_then(|v| v.parse().ok()).unwrap_or(7);
        let site: Vec<f64> = env("SITE").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
        let span: f64 = env("SPAN").and_then(|v| v.parse().ok()).unwrap_or(8000.0);
        let px: u32 = env("PX").and_then(|v| v.parse().ok()).unwrap_or(400);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let body = cosmos.bodies[cosmos.home].data.clone();
        let (r, sea) = (body.radius, body.sea_level);
        // (the engine's site frame: x east, z south, as the scenes and the camera take them)
        let st = crate::universe::Site::new(cosmos.home, r, site[0], site[1]);
        let cx: f64 = env("CX").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let cz: f64 = env("CZ").and_then(|v| v.parse().ok()).unwrap_or(0.0);
        let mut img = image::RgbImage::new(px, px);
        let mut counts = std::collections::BTreeMap::new();
        let mut cen = (0.0f64, 0.0f64, 0.0f64);
        for j in 0..px {
            for i in 0..px {
                let x = cx + (i as f64 / px as f64 - 0.5) * span;
                let z = cz + (j as f64 / px as f64 - 0.5) * span;
                let d = st.dir(x, z);
                let p = WPos::from_d(d * r);
                let (h, rv) = body.height_river(p, d.as_vec3(), &[]);
                let c = if h < rv.wl {
                    let k = ((rv.wl - h) / 12.0).clamp(0.0, 1.0) as f32;
                    let brown = if rv.wl > sea + 0.01 { 0.4 } else { 0.0 };
                    [(40.0 * (1.0 - k) + 60.0 * brown) as u8, (110.0 * (1.0 - k) + 30.0 + 20.0 * brown) as u8, (200.0 - 100.0 * k - 80.0 * brown) as u8]
                } else if rv.delta > 0.3 {
                    cen.0 += x;
                    cen.1 += z;
                    cen.2 += 1.0;
                    let name = body.biome_name(p, d.as_vec3(), h, 0.0);
                    *counts.entry(name).or_insert(0) += 1;
                    let v = 0.75 + 0.25 * ((h - sea) / 2.0).clamp(0.0, 1.0);
                    let base = match name {
                        "marsh" => [110.0, 150.0, 70.0],
                        "mangrove" => [40.0, 95.0, 40.0],
                        _ => [120.0, 100.0, 75.0],
                    };
                    [(base[0] * v) as u8, (base[1] * v) as u8, (base[2] * v) as u8]
                } else {
                    let k = ((h - sea) / 60.0).clamp(0.0, 1.0);
                    [(150.0 + 80.0 * k) as u8, (170.0 + 40.0 * k) as u8, (120.0 + 80.0 * k) as u8]
                };
                img.put_pixel(i, j, image::Rgb(c));
            }
        }
        img.save(env("OUT").unwrap()).unwrap();
        println!("fan biomes {counts:?} middle {:.0},{:.0}", cen.0 / cen.2.max(1.0), cen.1 / cen.2.max(1.0));
    }

    /// Lists river mouths: places on a river's line where it reaches the sea. `SEED`, `STEP` (km).
    #[test]
    #[ignore]
    fn mouths_map() {
        use crate::universe::{Cosmos, Universe};
        let seed: u32 = std::env::var("SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(7);
        let step: f64 = std::env::var("STEP").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        let mut u = Universe::default_system(seed, 320_000.0);
        let terra = u.system_mut().unwrap().bodies.iter_mut().find(|b| b.name == "Terra").unwrap();
        terra.biomes = Some(crate::biomes::BiomeSel::Name("all".into()));
        let cosmos = Cosmos::build(u, seed, 40.0).unwrap();
        let body = cosmos.bodies[cosmos.home].data.clone();
        let r = body.radius;
        let sea = body.sea_level;
        let n_lat = (std::f64::consts::PI * r / (step * 1000.0)) as i32;
        let mut found: Vec<(f64, f64)> = vec![];
        for i in 0..n_lat {
            let lat = -90.0 + 180.0 * (i as f64 + 0.5) / n_lat as f64;
            let n_lon = ((2.0 * std::f64::consts::PI * r * lat.to_radians().cos()) / (step * 1000.0)).max(1.0) as i32;
            for j in 0..n_lon {
                let lon = -180.0 + 360.0 * (j as f64 + 0.5) / n_lon as f64;
                let (la, lo) = (lat.to_radians(), lon.to_radians());
                let d = DVec3::new(la.cos() * lo.cos(), la.sin(), la.cos() * lo.sin());
                let (h, rv) = body.height_river(WPos::from_d(d * r), d.as_vec3(), &[]);
                if rv.d < 60.0 && (h - sea).abs() < 2.0 {
                    if found.iter().any(|f| (f.0 - lat).abs() < 0.2 && (f.1 - lon).abs() < 0.2) { continue; }
                    found.push((lat, lon));
                    let name = body.biome_name(WPos::from_d(d * r), d.as_vec3(), h + 0.5, 0.0);
                    let cp = body.climate.as_ref().map(|c| c.point(&body, WPos::from_d(d * r), d.as_vec3(), sea + 1.0));
                    // the ground 1, 2, 4 km round
                    let ring: Vec<String> = [1000.0, 2000.0, 4000.0].iter().map(|rr| {
                        let hs: Vec<f32> = (0..8).map(|k| {
                            let a = k as f64 / 8.0 * std::f64::consts::TAU;
                            let e = DVec3::Y.cross(d).normalize();
                            let nn = d.cross(e);
                            let q = (d + (e * a.cos() + nn * a.sin()) * (rr / r)).normalize();
                            body.height_dir(q, &[]) - sea
                        }).collect();
                        format!("{:?}", hs.iter().map(|x| x.round() as i32).collect::<Vec<_>>())
                    }).collect();
                    println!("mouth {lat:.4},{lon:.4} h {:.1} d {:.0} {name} temp {:.2} moist {:.2} ring {}", h - sea, rv.d, cp.map_or(0.0, |c| c.temp), cp.map_or(0.0, |c| c.moist), ring.join(" "));
                }
            }
        }
        println!("{} mouths", found.len());
    }
}
