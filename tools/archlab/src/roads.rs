// The `highways` command: a network over a test landscape, its map, and what is wrong with it.
use crate::architect::{highways::{graph::Place, plan::{self, Network, Options}, *}, terrain::Ground, *};
use glam::Vec2;
use serde_json::{json, Value};
pub fn colour(kind: &str) -> [u8; 3] {
    match kind { "motorway" => [90, 130, 255], "expressway" => [60, 190, 120], "highway" => [235, 60, 60], "secondary" => [255, 150, 40], "scenic" => [255, 90, 220], "county" => [255, 230, 90], "ramp" => [120, 220, 255], "gravel" => [215, 205, 180], "dirt" => [190, 140, 90], "byroad" => [245, 245, 245], _ => [250, 215, 120] }
}
pub fn places(a: &Value) -> Vec<Place> {
    a["places"].as_array().cloned().unwrap_or_default().iter().enumerate().map(|(i, p)| { let mut p = p.clone(); if p.get("name").is_none() { p["name"] = json!(format!("town_{i}")); } serde_json::from_value(p).unwrap() }).collect()
}
pub fn map(g: &dyn Ground, net: &Network, lo: Vec2, hi: Vec2, w: usize, file: &str) {
    let m = (hi.x - lo.x) / w as f32; let h = ((hi.y - lo.y) / m) as usize;
    let mut px = vec![[0u8; 3]; w * h];
    let hs: Vec<(f32, f32)> = (0..w * h).map(|i| g.height_water(lo.x + (i % w) as f32 * m, lo.y + (i / w) as f32 * m)).collect();
    for j in 0..h { for i in 0..w { let (y, wl) = hs[j * w + i]; let r = hs[j * w + (i + 1).min(w - 1)].0; let d = hs[(j + 1).min(h - 1) * w + i].0; let s = (1.0 + ((y - r) + (y - d)) / m * 1.2).clamp(0.35, 1.6); let t = ((y - 40.0) / 300.0).clamp(0.0, 1.0); let c = [70.0 + 70.0 * t, 95.0 + 30.0 * t, 55.0 + 60.0 * t]; px[j * w + i] = if y < wl { [30, 60, 90] } else { c.map(|v| (v * s).clamp(0.0, 255.0) as u8) }; } }
    let mut dot = |p: Vec2, r: f32, c: [u8; 3]| { let q = (p - lo) / m; let r2 = r.max(0.5); for y in (q.y - r2).floor() as i32..=(q.y + r2).ceil() as i32 { for x in (q.x - r2).floor() as i32..=(q.x + r2).ceil() as i32 { if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h && Vec2::new(x as f32, y as f32).distance(q) <= r2 { px[y as usize * w + x as usize] = c; } } } };
    for p in &net.places { let n = (p.radius_m * 6.3 / m) as usize; for k in 0..n.max(8) { dot(p.p() + Vec2::from_angle(k as f32 / n.max(8) as f32 * 6.283) * p.radius_m.max(20.0), 1.0, [255, 255, 255]); } }
    let mut o: Vec<&plan::Way> = net.ways.iter().collect(); o.sort_by(|a, b| a.width_m.total_cmp(&b.width_m));
    for w in o { let n = (w.length_m / m * 2.0) as usize + 1; for k in 0..=n { let s = w.length_m * k as f32 / n as f32; let (p, _, _, _) = w.at(s); let br = w.on_bridge(s); if br { dot(p, w.width_m * 0.5 / m + 1.6, [20, 20, 20]); } } for k in 0..=n { let s = w.length_m * k as f32 / n as f32; dot(w.at(s).0, (w.width_m * 0.5 / m).max(0.7), colour(&w.kind)); } }
    let flat: Vec<u8> = px.into_iter().flatten().collect(); image::RgbImage::from_raw(w as u32, h as u32, flat).unwrap().save(file).unwrap();
}
struct Log;
impl log::Log for Log { fn enabled(&self, _: &log::Metadata) -> bool { true } fn log(&self, r: &log::Record) { eprintln!("{}", r.args()); } fn flush(&self) {} }
pub fn run(a: &Value, prof: &Profile, t0: std::time::Instant) {
    if a.get("log").is_some() { let _ = log::set_logger(&Log); log::set_max_level(log::LevelFilter::Debug); }
    let g = crate::ground(a); let r = Rules::resolve(prof, a.get("rules").unwrap_or(&Value::Null)).unwrap();
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
    let o = Options { seed: a.get("seed").and_then(|v| v.as_u64()).unwrap_or(1), kind: s("kind"), style: s("style").unwrap_or("mixed".into()), ..Default::default() };
    let net = plan::plan(g.as_ref(), places(a), &r, &o, &prof.region);
    println!("{} ways in {:?}\n{}", net.ways.len(), t0.elapsed(), serde_json::to_string_pretty(&net.summary(&r)).unwrap());
    for w in &net.ways { let (mut cut, mut fill) = (0.0f32, 0.0f32); for (p, g) in w.points.iter().zip(&w.ground) { cut = cut.max(g - p[1]); fill = fill.max(p[1] - g); } println!("{:3} {:10} {:9} {:22} {:7.0} m  steep {:4.1}  r {:5.0}  cut {:4.1} fill {:4.1} bank {:.2} br {} {:?} {:?} x{} o{} wear {:.2} {}", w.id, w.kind, w.role, w.name, w.length_m, w.steepest_pct, w.tightest_m, cut, fill, w.bank.iter().fold(0.0f32, |m, b| m.max(b.abs())), w.bridges.len(), w.meets, w.trim, w.crossings.len(), w.openings.len(), w.wear, w.surface); }
    if let Some(f) = s("map") { let half = a.get("km").and_then(|v| v.as_f64()).unwrap_or(6.0) as f32 * 500.0; let c = a.get("at").map(|v| Vec2::new(v[0].as_f64().unwrap() as f32, v[1].as_f64().unwrap() as f32)).unwrap_or(Vec2::ZERO); map(g.as_ref(), &net, c - half, c + half, a.get("w").and_then(|v| v.as_u64()).unwrap_or(1400) as usize, &f); }
    if a.get("shots").is_some() { picture(a, prof, &net, &r); }
    if let Some(f) = s("out") { std::fs::write(f, serde_json::to_string(&net).unwrap()).unwrap(); }
}
/// Pictures: "shots" as in `town`, or [{"way": 3, "s": 400, "back": 12, "up": 2, "side": 0, "ahead": 40, "out": ".."}] from a driver's or a drone's place.
pub fn picture(a: &Value, prof: &Profile, net: &Network, r: &Rules) {
    let first: usize = net.ways.iter().map(|w| highways::draw::edits(net, w, "").len()).sum(); let te = std::time::Instant::now();
    let st = highways::draw::earthworks(net, r, "", &|st| { let g = crate::Hill::new(crate::ground(a), st.to_vec()); Box::new(move |x, z| g.height(x, z)) });
    println!("{first} beds before cuts, {:?}", te.elapsed());
    println!("{} terrain edits", st.len());
    let mut lab = crate::Lab { g: crate::Hill::new(crate::ground(a), st), ents: vec![], meshes: Default::default() };
    if a.get("check").is_some() {
        let bad: Vec<(usize, f32, f32, f32)> = highways::draw::buried(net, r, &|x, z| lab.g.height(x, z)).iter().map(|b| (b.way, b.s, b.off, b.over)).collect();
        println!("BURIED {} points", bad.len());
        let mut k = 0;
        while k < bad.len() {
            let mut e = k + 1;
            while e < bad.len() && bad[e].0 == bad[k].0 && bad[e].1 - bad[e - 1].1 < 25.0 { e += 1; }
            let b = bad[k..e].iter().max_by(|a, b| a.3.total_cmp(&b.3)).unwrap();
            let w = &net.ways[b.0]; let (p, t, y, _) = w.at(b.1); let q = p + Vec2::new(-t.y, t.x) * b.2;
            let near = net.ways.iter().filter(|o| o.id != w.id).map(|o| { let (d, s) = geom::dist_point_poly(q, &o.xz()); (d - o.half(s), o, s) }).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            println!("BUR {:+.2} {:3} {:9} {:9} s {:5.0}..{:5.0} of {:5.0} off {:5.1} {:?} | {} {} {} gap {:.1} s {:.0} of {:.0} higher {:+.2} br {}", b.3, b.0, w.kind, w.role, bad[k].1, bad[e - 1].1, w.length_m, b.2, w.meets, near.1.id, near.1.kind, near.1.role, near.0, near.2, near.1.length_m, near.1.at(near.2).2 - y, near.1.on_bridge(near.2));
            k = e;
        }
    }
    let t = std::time::Instant::now();
    let r0 = highways::draw::draw_network(&mut lab, net, r, &prof.era, &prof.region, "lab", String::new(), 100000, 1);
    let mut by: std::collections::BTreeMap<String, usize> = Default::default(); for e in &lab.ents { *by.entry(e.data["kit"]["hp"]["kind"].as_str().map(String::from).unwrap_or_else(|| e.tags.last().unwrap().clone())).or_default() += 1; }
    println!("{by:?} skipped {:?}", r0.1);
    println!("{} entities {} meshes, {} triangles in ribbons, {:?}", lab.ents.len(), lab.meshes.len(), lab.meshes.iter().filter(|m| m.0.starts_with("arch:h") && !m.0.starts_with("arch:hp")).map(|m| m.1.triangles()).sum::<usize>(), t.elapsed());
    for s in a.get("shots").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        let f = |k: &str, d: f64| s.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
        let Some(w) = net.ways.iter().filter(|w| s.get("kind").is_none_or(|k| k == w.kind.as_str()) && s.get("role").is_none_or(|k| k == w.role.as_str())).nth(f("way", 0.0) as usize) else { println!("no such way"); continue };
        let at = |d: f32, side: f32, up: f32| { let d = d.clamp(0.0, w.length_m); let (p, t, y, _) = w.at(d); let q = p + Vec2::new(-t.y, t.x) * side; glam::Vec3::new(q.x, (y + up).max(lab.g.height(q.x, q.y) + 0.8), q.y) };
        let d = if let Some(b) = s.get("bridge") { let b = w.bridges.get(b.as_u64().unwrap() as usize).copied().unwrap_or([0.0; 2]); 0.5 * (b[0] + b[1]) } else if let Some(b) = s.get("opening") { let b = w.openings.get(b.as_u64().unwrap() as usize).copied().unwrap_or([0.0; 3]); 0.5 * (b[0] + b[1]) } else if f("s", 0.0) < 0.0 { w.length_m + f("s", 0.0) } else { f("s", 0.0) };
        let eye = at(d - f("back", 0.0), f("side", 1.8), f("up", 1.4)); let look = { let (p, _, y, _) = w.at((d + f("ahead", 40.0)).clamp(0.0, w.length_m)); glam::Vec3::new(p.x, y + f("lift", 0.5), p.y) };
        let reach = f("reach", 700.0); let mut sc = lab.scene(eye, reach); lab.land(&mut sc, eye, reach * 1.3);
        crate::raster::render(&sc, &crate::raster::Cam { eye, look, fov: f("fov", 60.0), w: 1280, h: 720 }, glam::Vec3::new(0.55, 0.75, 0.45), false, s["out"].as_str().unwrap());
    }
}
