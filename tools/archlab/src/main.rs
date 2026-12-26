#![allow(dead_code, unused)]
mod stubs; pub use stubs::*;
#[path = "noise.rs"] mod noise;
mod architect; mod raster; mod vehicle { pub mod procedural; } mod roadnet; mod roads; mod rails;
use architect::{*, terrain::{Coast, Ground, Valley, Flat}, settlement::*, draw::Canvas, floorplan::Input};
use glam::{Quat, Vec2, Vec3, EulerRot};
use raster::*; use serde_json::{json, Value}; use std::collections::HashMap;
struct Hill { inner: Box<dyn Ground + Sync>, stamps: Vec<engine::StampDef>, grid: HashMap<(i32, i32), Vec<usize>> }
impl Hill {
    fn new(inner: Box<dyn Ground + Sync>, stamps: Vec<engine::StampDef>) -> Self { let mut grid: HashMap<(i32, i32), Vec<usize>> = HashMap::new(); for (i, s) in stamps.iter().enumerate() { let e = s.road_end.unwrap_or([s.x, 0.0, s.z]); let r = s.radius + s.falloff; let f = |v: f32| (v / 32.0).floor() as i32; for a in f(s.x.min(e[0]) - r)..=f(s.x.max(e[0]) + r) { for b in f(s.z.min(e[2]) - r)..=f(s.z.max(e[2]) + r) { grid.entry((a, b)).or_default().push(i); } } } Hill { inner, stamps, grid } }
}
impl Ground for Hill {
    fn height(&self, x: f32, z: f32) -> f32 {
        let h = self.inner.height(x, z); let (mut best, mut bed, mut w) = (f32::MAX, 0.0, 0.0f32); let mut h = h;
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        for &i in self.grid.get(&((x / 32.0).floor() as i32, (z / 32.0).floor() as i32)).into_iter().flatten() { let s = &self.stamps[i]; let e = s.road_end.unwrap_or([s.x, s.height, s.z]);
            let (d, t) = geom::dist_point_seg(Vec2::new(x, z), Vec2::new(s.x, s.z), Vec2::new(e[0], e[2])); let k = ((d - s.radius) / s.falloff.max(0.01)).clamp(0.0, 1.0); let k = 1.0 - k * k * (3.0 - 2.0 * k); let k = if s.road_end.is_some() && s.kind < 3.5 { let a = Vec2::new(e[0] - s.x, e[2] - s.z); let l = a.length().max(1e-3); let u = Vec2::new(x - s.x, z - s.z).dot(a) / l; let o = ((((u - u.clamp(0.0, l)).abs()) - 2.0) / 4.0).clamp(0.0, 1.0); k * (1.0 - o * o * (3.0 - 2.0 * o)) } else { k }; if k <= 0.0 && s.kind < 4.5 { continue; }
            if s.kind > 4.5 {
                if w > 0.0 { h = mix(h, bed, w); best = f32::MAX; w = 0.0; }
                let a = Vec2::new(s.x, s.z); let d = Vec2::new(e[0], e[2]) - a; let u = (Vec2::new(x, z) - a).dot(d) / d.length_squared(); let t = u.clamp(0.0, 1.0);
                let side = ((Vec2::new(x, z) - a - d * u).length() - s.radius).max(0.0); let k = (side.hypot((u - t) * d.length()) / s.falloff.max(0.01)).clamp(0.0, 1.0);
                h = mix(h, s.height + (e[1] - s.height) * t, 1.0 - k * k * (3.0 - 2.0 * k));
            } else if s.kind > 3.5 { if w > 0.0 { h = mix(h, bed, w); best = f32::MAX; w = 0.0; } let a = Vec2::new(e[0] - s.x, e[2] - s.z); let o = Vec2::new(x - s.x, z - s.z); let k = ((o.length() - s.radius) / s.falloff).clamp(0.0, 1.0); h = mix(h, s.height + (e[1] - s.height) * o.dot(a) / a.length_squared(), 1.0 - k * k * (3.0 - 2.0 * k)); }
            else if s.road_end.is_some() { let sc = d / s.radius; if sc < best { best = sc; bed = s.height + (e[1] - s.height) * t - if s.kind > 3.0 { let a = Vec2::new(e[0] - s.x, e[2] - s.z).normalize_or(Vec2::X); let o = Vec2::new(x - s.x, z - s.z); (s.kind - 3.25) * o.dot(Vec2::new(-a.y, a.x)).clamp(-s.radius, s.radius) } else { 0.02 * d }; } w = w.max(k); }
            else { if s.kind < 1.5 && w > 0.0 { h = mix(h, bed, w); best = f32::MAX; w = 0.0; } if s.kind < 0.5 { h = mix(h, s.height, k); } else if s.kind < 1.5 { h += s.height * k; } } }
        if w > 0.0 { mix(h, bed, w) } else { h }
    }
    fn water_level(&self) -> f32 { self.inner.water_level() }
    fn water_at(&self, x: f32, z: f32) -> f32 { self.inner.water_at(x, z) }
}
struct Lab { g: Hill, ents: Vec<scene::Entity>, meshes: HashMap<String, treegen::Mesh> }
impl Canvas for Lab {
    fn ground(&self, x: f32, z: f32) -> f32 { self.g.height(x, z) }
    fn ground_fn(&self) -> Box<dyn Fn(f32, f32) -> f32 + Sync + '_> { Box::new(|x, z| self.g.height(x, z)) }
    fn water_level(&self) -> f32 { self.g.water_level() }
    fn spawn(&mut self, mut e: scene::Entity) -> u32 { e.id = self.ents.len() as u32 + 1; self.ents.push(e); self.ents.len() as u32 }
    fn has_mesh(&self, n: &str) -> bool { self.meshes.contains_key(n) }
    fn add_meshes(&mut self, m: Vec<(String, treegen::Mesh)>) { self.meshes.extend(m); }
    fn local_frame(&self, o: Vec3) -> Box<dyn Fn(Vec3) -> Vec3 + Send + Sync> { Box::new(move |p| p - o) }
}
impl Lab {
    fn scene(&self, eye: Vec3, reach: f32) -> Scene {
        let mut s = Scene::default();
        for e in &self.ents {
            let (p, sc, c) = (Vec3::from(e.position), Vec3::from(e.scale), Vec3::from(e.color));
            let long = e.tags.iter().any(|t| t == "road"); if !long && p.distance(eye) > reach + sc.max_element() { continue; }
            if let Some(l) = &e.light { let h = |i: usize| (u8::from_str_radix(&l.color[i..i + 2], 16).unwrap_or(255) as f32 / 255.0).powf(2.2); s.lights.push((p + Vec3::from(l.offset), Vec3::new(h(1), h(3), h(5)) * l.brightness, l.range)); }
            let q = Quat::from_euler(EulerRot::YXZ, e.rotation[0].to_radians(), e.rotation[1].to_radians(), e.rotation[2].to_radians());
            if let Some(m) = self.meshes.get(&e.mesh) { s.mesh(m, p, q, sc, c, e.emissive); }
            else if e.mesh.starts_with("tree:") { let k = sc.x; let g = Vec3::new(0.05, 0.11, 0.03); let con = matches!(&e.mesh[5..], "pine" | "spruce" | "fir"); s.prim("cylinder", p + Vec3::Y * 2.0 * k, q, Vec3::new(0.35, 4.0, 0.35) * k, Vec3::new(0.1, 0.07, 0.05), 0.0); if con { s.prim("cone", p + Vec3::Y * 8.0 * k, q, Vec3::new(5.0, 13.0, 5.0) * k, g, 0.0); } else { for (o, r) in [(Vec3::new(0.0, 7.0, 0.0), 6.5), (Vec3::new(1.8, 5.6, 0.8), 4.5), (Vec3::new(-1.6, 5.9, -1.2), 4.6), (Vec3::new(0.3, 5.5, 1.9), 4.2)] { s.prim("sphere", p + q * o * k, q, Vec3::splat(r) * k, g, 0.0); } } }
            else { s.prim(&e.mesh, p, q, sc, c, e.emissive); }
        }
        s
    }
    fn land(&self, s: &mut Scene, eye: Vec3, reach: f32) {
        // rings of ground, finer near the eye
        let mut step = 0.75; let mut half = 48.0; let mut inner = 0.0f32; let c = Vec2::new((eye.x / 48.0).round() * 48.0, (eye.z / 48.0).round() * 48.0);
        while inner < reach { let n = (half * 2.0f32 / step).round() as i32;
            let hs: Vec<f32> = std::thread::scope(|sc| { let v: Vec<_> = (0..4).map(|k| { let g = &self.g; sc.spawn(move || { let (a, b) = ((n + 1) * k / 4, (n + 1) * (k + 1) / 4); (a..b).flat_map(|j| (0..=n).map(move |i| (i, j))).map(|(i, j)| g.height(c.x - half + i as f32 * step, c.y - half + j as f32 * step)).collect::<Vec<_>>() }) }).collect(); v.into_iter().flat_map(|x| x.join().unwrap()).collect() });
            let at = |i: i32, j: i32| Vec3::new(c.x - half + i as f32 * step, hs[(j * (n + 1) + i) as usize], c.y - half + j as f32 * step);
            for j in 0..n { for i in 0..n { let m = at(i, j); let q = Vec2::new(m.x + step * 0.5 - c.x, m.z + step * 0.5 - c.y).abs(); if q.max_element() < inner { continue; }
                let p = [at(i, j), at(i, j + 1), at(i + 1, j + 1), at(i + 1, j)]; let wl = self.g.water_level();
                let nn = (p[1] - p[3]).cross(p[2] - p[0]).normalize_or(Vec3::Y); let nn = if nn.y < 0.0 { -nn } else { nn }; let wet = p[0].y < wl; let p = p.map(|q| if wet { Vec3::new(q.x, wl, q.z) } else { q });
                let col = if wet { Vec3::new(0.03, 0.09, 0.12) } else if nn.y < 0.8 { Vec3::new(0.16, 0.13, 0.09) } else { Vec3::new(0.09, 0.14, 0.04) }; let nn = if wet { Vec3::Y } else { nn };
                for t in [[0, 1, 2], [0, 2, 3]] { s.tris.push(Tri { p: t.map(|k| p[k]), n: [nn; 3], uv: t.map(|k| [p[k].x, p[k].z]), col: [col; 3], ao: [1.0; 3], mat: 200, layer: 0, emissive: 0.0 }); } } }
            inner = half; half *= 2.0; step *= 2.0; }
    }
}
fn ground(a: &Value) -> Box<dyn Ground + Sync> { let f = |k: &str, d: f64| a.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32; match a.get("ground").and_then(|v| v.as_str()).unwrap_or("valley") { "coast" => Box::new(Coast { seed: f("gseed", 3.0) as u64, relief: f("relief", 25.0) }), "flat" => Box::new(Flat { h: 60.0, water: 40.0 }), "file" => Box::new(Tile::load(a["tile"].as_str().unwrap())), _ => Box::new(Valley { seed: f("gseed", 3.0) as u64, relief: f("relief", 25.0) }) } }
/// Heights copied from the running engine (tools/archlab/tile.py): little-endian f32: x0, z0, step, n, then n x n heights.
struct Tile { x0: f32, z0: f32, step: f32, n: usize, h: Vec<f32> }
impl Tile {
    fn load(p: &str) -> Tile {
        let v: Vec<f32> = std::fs::read(p).expect("tile").chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        Tile { x0: v[0], z0: v[1], step: v[2], n: v[3] as usize, h: v[4..].to_vec() }
    }
}
impl Ground for Tile {
    fn height(&self, x: f32, z: f32) -> f32 {
        let m = (self.n - 2) as f32;
        let (u, v) = (((x - self.x0) / self.step).clamp(0.0, m), ((z - self.z0) / self.step).clamp(0.0, m));
        let (i, j) = (u as usize, v as usize);
        let (s, t) = (u - i as f32, v - j as f32);
        let at = |i: usize, j: usize| self.h[j * self.n + i];
        (at(i, j) * (1.0 - s) + at(i + 1, j) * s) * (1.0 - t) + (at(i, j + 1) * (1.0 - s) + at(i + 1, j + 1) * s) * t
    }
    fn water_level(&self) -> f32 { 40.0 }
}
fn arr3(v: &Value) -> Option<Vec3> { let a = v.as_array()?; Some(Vec3::new(a[0].as_f64()? as f32, a[1].as_f64()? as f32, a[2].as_f64()? as f32)) }
fn shots(lab: &Lab, a: &Value, centre: Vec3, interior: bool) {
    let sun = a.get("sun").and_then(arr3).unwrap_or(Vec3::new(0.55, 0.75, 0.45)); let (w, h) = (a.get("w").and_then(|v| v.as_u64()).unwrap_or(1280) as usize, a.get("h").and_then(|v| v.as_u64()).unwrap_or(720) as usize);
    for s in a.get("shots").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
        // eye and look are offsets from the centre: [x, height above the ground there, z]
        let place = |v: Vec3| { let (x, z) = (centre.x + v.x, centre.z + v.z); Vec3::new(x, if interior { centre.y } else { lab.g.height(x, z).max(lab.g.water_level()) } + v.y, z) };
        let eye = place(arr3(&s["eye"]).unwrap()); let look = place(arr3(&s["look"]).unwrap()); let reach = s.get("reach").and_then(|v| v.as_f64()).unwrap_or(700.0) as f32;
        let mut sc = lab.scene(eye, reach); if !interior || a.get("land").is_some() { lab.land(&mut sc, eye, reach * 1.3); }
        render(&sc, &Cam { eye, look, fov: s.get("fov").and_then(|v| v.as_f64()).unwrap_or(60.0) as f32, w, h }, sun, interior, s["out"].as_str().unwrap());
    }
}
fn site(a: &Value, g: Box<dyn Ground + Sync>, plan: settlement::SettlementPlan, t0: std::time::Instant) {
    println!("{}: {} buildings {} roads {} paving {} marks {} lights {} objects in {:?}", plan.label, plan.buildings.len(), plan.roads.len(), plan.paving.len(), plan.marks.len(), plan.dots.len(), plan.objects.len(), t0.elapsed()); println!("{}", plan.stats);
    for n in &plan.notes { println!("  note: {n}"); } let bad = sites::check(&plan, g.as_ref()); println!("{} problems", bad.len()); for b in bad.iter().take(25) { println!("  {b}"); }
    if let Some(p) = a.get("plan").and_then(|v| v.as_str()) { std::fs::write(p, serde_json::to_string(&plan).unwrap()).unwrap(); }
    if a.get("shots").is_some() { let gr = plan.ground(g.as_ref()); let mut st: Vec<_> = plan.discs.iter().map(|d| d.stamp("")).collect(); st.extend(plan.pads.iter().map(|p| p.stamp(""))); st.extend(draw::pad_edits(&plan, "")); st.extend(draw::road_edits(&plan.roads, "", &gr)); drop(gr);
        let mut lab = Lab { g: Hill::new(g, st), ents: vec![], meshes: HashMap::new() }; let r = draw::draw_settlement(&mut lab, &plan, "lab", String::new(), 100000, false); println!("{} entities, {} meshes, {} triangles in {:?}", r.0.len(), lab.meshes.len(), lab.meshes.values().map(|m| m.triangles()).sum::<usize>(), t0.elapsed()); shots(&lab, a, Vec3::new(plan.centre[0], 0.0, plan.centre[1]), false); }
}
fn main() {
    let args: Vec<String> = std::env::args().collect(); let mut a: Value = serde_json::from_str(args.get(2).map(|s| s.as_str()).unwrap_or("{}")).expect("json"); let (prof, _) = profile_from(&a); let rs = Library::get().resolve(&prof).unwrap(); let t0 = std::time::Instant::now();
    match args[1].as_str() {
        // lab town '{"era":..,"settlement":..,"population":..,"seed":..,"plan":"out.json","shots":[{"eye":[x,h,z],"look":[x,h,z],"out":"a.png"}]}'
        "town" => {
            let g = ground(&a); let n = |k: &str| a.get(k).and_then(|v| v.as_u64()); let c = a.get("centre").map(|v| Vec2::new(v[0].as_f64().unwrap() as f32, v[1].as_f64().unwrap() as f32)).unwrap_or(Vec2::ZERO);
            let mut plan = generate(g.as_ref(), &rs, &Options { centre: c, population: n("population").map(|v| v as u32), seed: n("seed").unwrap_or(1), find_site: a.get("find_site").and_then(|v| v.as_bool()).unwrap_or(false), max_buildings: n("max_buildings").unwrap_or(1500) as usize, ..Default::default() }); name_sites(&mut plan, &rs.region, rs.year, "", n("seed").unwrap_or(1), "lab");
            println!("{} buildings {} roads housed {}/{} in {:?}", plan.buildings.len(), plan.roads.len(), plan.housed_households, plan.households, t0.elapsed()); for n in &plan.notes { println!("  note: {n}"); }
            let graded = grade::Graded::new(g.as_ref(), &plan.discs); let rep = validate::settlement(&plan, &rs, &graded); println!("errors {} warnings {}", rep.errors.len(), rep.warnings.len());
            let mut by: std::collections::BTreeMap<&str, u32> = Default::default(); for b in &plan.buildings { *by.entry(&b.building).or_default() += 1; } println!("{by:?}");
            // the lanes cars drive on: all joined?
            let inputs: Vec<_> = plan.roads.iter().map(|r| roadnet::class::from_architect(r, "lab")).collect(); let net = roadnet::RoadNetwork::from_inputs(&inputs, Default::default(), &|x, z| graded.height(x, z)).0; let mut parts = net.lane_components(); parts.sort_by_key(|c| std::cmp::Reverse(c.len()));
            println!("lanes {} cut off {}", parts.iter().map(|c| c.len()).sum::<usize>(), parts.iter().skip(1).map(|c| c.len()).sum::<usize>()); for c in parts.iter().skip(1) { let r: std::collections::BTreeSet<_> = c.iter().filter_map(|l| net.road(roadnet::RoadId(l.road))).map(|r| r.name.as_str()).collect(); println!("  cut off: {r:?}"); }
            if let Some(p) = a.get("plan").and_then(|v| v.as_str()) { std::fs::write(p, serde_json::to_string(&plan).unwrap()).unwrap(); }
            if a.get("shots").is_some() { let mut st: Vec<_> = plan.discs.iter().map(|d| d.stamp("")).collect(); st.extend(draw::pad_edits(&plan, "")); st.extend(draw::road_edits(&plan.roads, "", &graded)); let mut lab = Lab { g: Hill::new(g, st), ents: vec![], meshes: HashMap::new() }; let r = draw::draw_settlement(&mut lab, &plan, "lab", String::new(), 100000, false); println!("{} entities, {} meshes {:?}", r.0.len(), lab.meshes.len(), t0.elapsed()); shots(&lab, &a, Vec3::new(plan.centre[0], 0.0, plan.centre[1]), false); }
        }
        // lab highways '{"era":..,"places":[{"name":"a","p":[x,z],"radius_m":300,"population":2000}],"km":8,"map":"a.png","out":"net.json"}': a road network and its map
        "highways" => roads::run(&a, &prof, t0),
        // lab railway '{"era":..,"places":[..],"map":"a.png","shots":[{"stop":0,"eye":[60,8,-20],"look":[0,2,0],"out":"b.png"}]}': a line with stations and trains (rails.rs)
        "railway" => rails::run(&a, &prof, &rs, t0),
        // lab rooms '{"era":..,"plans":"plan.json"}': plans the inside of every building of a saved town in its footprint
        "rooms" => {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(a["plans"].as_str().unwrap()).unwrap()).unwrap();
            let v = v.get("result").unwrap_or(&v); let v = v.get("plan").unwrap_or(v);
            let (mut by, mut why): (std::collections::BTreeMap<String, (u32, u32)>, std::collections::BTreeMap<String, u32>) = Default::default();
            for b in v["buildings"].as_array().unwrap() {
                let k = b["building"].as_str().unwrap().to_string(); let f = |i: usize| Some(b["size"][i].as_f64().unwrap() as f32);
                let r = floorplan::plan_building(&rs, &Input { building: k.clone(), width: f(0), depth: f(1), floors: b["floors"].as_u64().map(|v| v as u32), tier: b["tier"].as_str().unwrap_or("middle").into(), seed: b["seed"].as_u64().unwrap(), trade: b["trade"].as_str().unwrap_or("").into() });
                let e = by.entry(k).or_default(); e.1 += 1;
                if let Ok(p) = &r && let Some(d) = p.levels.first().and_then(|l| l.doors.iter().filter(|d| d.b == "outside" && d.at < 0.5).map(|d| (d.centre - p.width * 0.5).abs()).min_by(|a, b| a.total_cmp(b))) && d > 0.35 { *why.entry(format!("door {d:.1} m off the middle: {} [{:.1} x {:.1}, {}]", b["building"], f(0).unwrap(), f(1).unwrap(), b["floors"])).or_default() += 1; }
                if let Err(m) = r { e.0 += 1; *why.entry(format!("{m} [{:.1} x {:.1}, {}]", f(0).unwrap(), f(1).unwrap(), b["floors"])).or_default() += 1; }
            }
            println!("no rooms, of: {by:?} in {:?}", t0.elapsed()); for (m, n) in why.iter().take(400) { println!("{n} {m}"); }
        }
        // lab city '{"era":..,"population_scale":1,"seed":..,"districts":[{"kind":"downtown"}],"plan":"out.json"}': a city of districts, all in one plan file
        "city" => {
            let g = ground(&a);
            // (as plan_city does it: the port, the airport and the industry are sites, made elsewhere)
            let mut reqs = city::requests(&a, a.get("coast").and_then(|v| v.as_bool()).unwrap_or(false)).unwrap(); reqs.retain(|r| !["port", "airport", "industrial"].contains(&r.kind.as_str()));
            if let Some(total) = a.get("population").and_then(|v| v.as_f64()) { let all: u32 = reqs.iter().map(|r| city::district_population(r, &city::def_for(&r.kind, &prof.era).unwrap(), 1.0)).sum(); a["population_scale"] = json!((total / all as f64).clamp(0.05, 50.0)); }
            let centre = a.get("centre").map(|v| Vec2::new(v[0].as_f64().unwrap() as f32, v[1].as_f64().unwrap() as f32)).unwrap_or(Vec2::ZERO);
            let opt = city::CityOptions { centre, seed: a.get("seed").and_then(|v| v.as_u64()).unwrap_or(1), population_scale: a.get("population_scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32, max_buildings: 1500, essentials_only: true, taken: a.get("taken").and_then(|v| v.as_array()).into_iter().flatten().map(|t| (Vec2::new(t[0].as_f64().unwrap() as f32, t[1].as_f64().unwrap() as f32), t[2].as_f64().unwrap() as f32)).collect(), older: vec![] };
            let c = city::plan_city(g.as_ref(), &prof, &reqs, &opt).unwrap();
            println!("{} in {:?}", c.label, t0.elapsed());
            for d in &c.districts { println!("  {} ({}): {} buildings, {} roads, housed {}/{}, radius {}", d.name, d.kind, d.plan.buildings.len(), d.plan.roads.len(), d.plan.housed_households, d.plan.households, d.radius_m); }
            for n in &c.notes { println!("  note: {n}"); }
            println!("{} arterials", c.arterials.len());
            // what stands or runs where it must not
            let art = settlement::SettlementPlan { roads: c.arterials.clone(), ..settlement::SettlementPlan::empty() }; let mut all: Vec<(&str, &settlement::SettlementPlan)> = c.districts.iter().map(|d| (d.name.as_str(), &d.plan)).collect(); all.push(("arterials", &art));
            let bad = clash::find(&all); let mut by: std::collections::BTreeMap<&str, (u32, f32)> = Default::default(); for b in &bad { let e = by.entry(b.kind).or_default(); e.0 += 1; e.1 += b.length_m; } println!("clashes {by:?}"); for b in bad.iter().take(a.get("show").and_then(|v| v.as_u64()).unwrap_or(15) as usize) { println!("  {} {:.0?} {:.0} m: {}", b.kind, b.pos, b.length_m, b.what); }
            let inputs: Vec<_> = all.iter().flat_map(|(n, p)| p.roads.iter().map(move |r| roadnet::class::from_architect(r, n))).collect(); let net = roadnet::RoadNetwork::from_inputs(&inputs, Default::default(), &|x, z| g.height(x, z)).0; let mut parts = net.lane_components(); parts.sort_by_key(|c| std::cmp::Reverse(c.len())); println!("lanes {} cut off {}", parts.iter().map(|c| c.len()).sum::<usize>(), parts.iter().skip(1).map(|c| c.len()).sum::<usize>());
            if let Some(p) = a.get("plan").and_then(|v| v.as_str()) {
                let mut all = c.districts[0].plan.clone();
                all.roads.extend(c.arterials.clone());
                for d in &c.districts[1..] { let q = d.plan.clone(); all.buildings.extend(q.buildings); all.roads.extend(q.roads); all.squares.extend(q.squares); all.fields.extend(q.fields); all.features.extend(q.features); all.households += q.households; all.housed_households += q.housed_households; }
                all.centre = c.centre;
                all.radius_m = c.districts.iter().map(|d| Vec2::from(d.centre).length() + d.radius_m).fold(0.0, f32::max);
                std::fs::write(p, serde_json::to_string(&all).unwrap()).unwrap();
            }
        }
        // lab kinds '{"era":"modern"}': every kind of building of a period at several sizes and heights, those with the fewest triangles for their walls
        "kinds" => {
            use rayon::prelude::*;
            let kinds: Vec<_> = rs.buildings.iter().collect();
            let mut all: Vec<(f32, usize, String)> = kinds.par_iter().flat_map_iter(|(k, bt)| (0..60u64).map(move |i| (k, bt, i))).map(|(k, bt, i)| {
                let t = |j: u64| ((i * 7 + j * 13) % 11) as f32 / 10.0;
                let mix = |r: [f32; 2], f: f32| r[0] + (r[1] - r[0]) * f;
                let (area, asp) = (mix(bt.area_m2, t(1)), mix(bt.aspect, t(2)).max(0.05));
                let (w, d) = ((area * asp).sqrt(), (area / asp).sqrt());
                let floors = mix([bt.floors[0] as f32, bt.floors[1] as f32], t(3)).round() as u32;
                let s = kit::KitSpec { form: bt.form.clone(), category: bt.category.clone(), building: k.to_string(), era: prof.era.clone(), region: prof.region.clone(), tier: ["middle", "affluent", "working"][i as usize % 3].into(), wall: "brick".into(), roof_mat: "slate".into(), roof: bt.roof.clone(), w, d, floors, floor_h: bt.floor_height_m, roof_h: roof_height(bt, w), plinth: 0.5, roof_color: [0.4, 0.32, 0.28], seed: i * 7919 + 3, params: bt.form_params.iter().map(|(k, v)| (k.clone(), *v)).collect(), ..Default::default() };
                let m = std::panic::catch_unwind(|| kit::building(&s)).unwrap_or_default();
                let wall = (w + d) * 2.0 * (floors as f32 * bt.floor_height_m).max(3.0);
                (m.triangles() as f32 / wall, m.triangles(), format!("{k} {} {w:.0} x {d:.0} m, {floors} floors, seed {}", bt.form, s.seed))
            }).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            println!("{} kinds", kinds.len());
            for (d, t, w) in all.iter().take(a.get("show").and_then(|v| v.as_u64()).unwrap_or(30) as usize) { println!("{d:.2} a m2, {t} triangles: {w}"); }
        }
        // lab recipe '{"kit":{..KitSpec..}}': what one building's recipe (data.kit.b of its entity) draws
        "recipe" => {
            let s: kit::KitSpec = serde_json::from_value(a["kit"].clone()).unwrap();
            let m = kit::building(&s);
            let mut by = std::collections::BTreeMap::<u32, usize>::new();
            for t in m.indices.chunks(3) { *by.entry(m.vertices[t[0] as usize].flags & 255).or_default() += 1; }
            println!("{} {} triangles, bounds {:?}, box {:?}, by material {by:?}", s.key(), m.triangles(), m.bounds(), kit::building_box(&s));
        }
        // lab find '{"plan":"plans.json","key":"b1c6c"}': the building whose drawing has this name (arch:<key>), whatever the ground at its door
        "find" => {
            let all: std::collections::BTreeMap<String, Value> = serde_json::from_str(&std::fs::read_to_string(a["plan"].as_str().unwrap()).unwrap()).unwrap();
            let key = a["key"].as_str().unwrap();
            for (name, p) in all {
                let Ok(p) = serde_json::from_value::<settlement::SettlementPlan>(p) else { continue };
                for b in &p.buildings {
                    let mut s = draw::kit_spec(b);
                    for i in -60..100 {
                        s.door_drop = i as f32 / 10.0;
                        if s.key().contains(key) { println!("{name} {} at {:?}, door {}: {}", b.id, b.obb.c, s.door_drop, json!(s)); }
                    }
                }
            }
        }
        // lab blanks '{"plan":"plan.json"}': the buildings of a plan (one, or several by name) with the fewest triangles for their walls
        "blanks" => {
            let v: Value = serde_json::from_str(&std::fs::read_to_string(a["plan"].as_str().unwrap()).unwrap()).unwrap();
            let plans: Vec<(String, settlement::SettlementPlan)> = if v.get("buildings").is_some() { vec![("plan".into(), serde_json::from_value(v).unwrap())] } else { v.as_object().unwrap().iter().filter_map(|(k, p)| Some((k.clone(), serde_json::from_value(p.get("plan").unwrap_or(p).clone()).ok()?))).collect() };
            use rayon::prelude::*;
            let mut all: Vec<(f32, usize, String)> = plans.par_iter().flat_map(|(n, p)| p.buildings.par_iter().map(move |b| {
                let s = draw::kit_spec(b);
                let m = std::panic::catch_unwind(|| kit::building(&s)).unwrap_or_default();
                let wall = (b.size[0] + b.size[1]) * 2.0 * b.height_m.max(3.0);
                (m.triangles() as f32 / wall, m.triangles(), format!("{n} {} {} {} at {:?} {:?} m, {} m, {} floors, {}", b.id, b.building, b.form, b.centre, b.size, b.height_m, b.floors, s.tier))
            })).collect();
            all.sort_by(|a, b| a.0.total_cmp(&b.0));
            println!("{} buildings", all.len());
            for (d, t, w) in all.iter().take(a.get("show").and_then(|v| v.as_u64()).unwrap_or(30) as usize) { println!("{d:.2} a m2, {t} triangles: {w}"); }
        }
        // lab towers: every tower design at many heights, plots and seeds, near and far: the largest and what goes over its bounds
        "towers" => {
            for (i, d) in architect::skyline::DESIGNS.iter().enumerate() {
                let (mut near, mut far, mut bad) = (0, 0, 0);
                for seed in 0..12u64 { for (floors, w, dp) in [(3u32, 11.0f32, 10.0f32), (9, 38.0, 34.0), (16, 14.0, 22.0), (30, 24.0, 16.0), (48, 38.0, 34.0), (90, 52.0, 40.0)] { for cat in ["commercial", "residential"] {
                    let s = kit::KitSpec { form: "skyscraper".into(), category: cat.into(), building: "skyscraper".into(), era: "modern".into(), region: "north_america".into(), w, d: dp, floors, floor_h: 3.9, plinth: 0.5, seed, params: [("design".to_string(), i as f32), ("spire_m".to_string(), 20.0)].into_iter().collect(), ..Default::default() };
                    let (m, f) = (kit::building(&s), kit::far_tower(&s).unwrap()); let (a, b) = (m.bounds(), f.bounds());
                    near = near.max(m.triangles()); far = far.max(f.triangles());
                    if (a.1.y - b.1.y).abs() > 7.0 || a.0.x < -w * 0.5 - 2.6 || a.1.x > w * 0.5 + 2.6 || a.1.z > dp * 0.5 + 2.6 || a.0.z < -dp * 0.5 - 7.0 { bad += 1; if bad < 4 { println!("    seed {seed} floors {floors} {w}x{dp} {cat}: {a:?}, far {:.1} high", b.1.y); } }
                } } }
                println!("{:14} {near} triangles, {far} far off, {bad} out of bounds", d.name);
            }
        }
        // lab building '{"building":"church_medieval","era":..,"w":12,"d":20,"floors":2, ...KitSpec fields under "spec", "shots":..}' exterior at the origin, front towards -z
        "building" => {
            let g = ground(&json!({"ground": "flat"})); let bt = rs.buildings.get(a["building"].as_str().unwrap()).expect("unknown building for this profile"); let mid = |r: [f32; 2]| (r[0] + r[1]) * 0.5; let area = mid(bt.area_m2); let asp = mid(bt.aspect).max(0.05); let w = a.get("width").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or((area * asp).sqrt()); let d = a.get("depth").and_then(|v| v.as_f64()).map(|v| v as f32).unwrap_or(area / w);
            let floors = a.get("floors").and_then(|v| v.as_u64()).unwrap_or(((bt.floors[0] + bt.floors[1] + 1) / 2) as u64) as u32; let mut spec = json!(kit::KitSpec { form: bt.form.clone(), category: bt.category.clone(), building: a["building"].as_str().unwrap().into(), era: prof.era.clone(), region: prof.region.clone(), tier: "middle".into(), wall: "brick".into(), roof_mat: "slate".into(), roof: bt.roof.clone(), w, d, floors, floor_h: bt.floor_height_m, roof_h: roof_height(bt, w), plinth: 0.5, roof_color: [0.4, 0.32, 0.28], seed: a.get("seed").and_then(|v| v.as_u64()).unwrap_or(7), params: bt.form_params.iter().map(|(k, v)| (k.clone(), *v)).collect(), ..Default::default() }); if let Some(s) = a.get("spec") { merge(&mut spec, s); }
            let spec: kit::KitSpec = serde_json::from_value(spec).unwrap(); let m = kit::building(&spec); println!("{} triangles, bounds {:?}", m.triangles(), m.bounds()); let col = a.get("color").and_then(arr3).unwrap_or(Vec3::new(0.75, 0.7, 0.62)); let mut lab = Lab { g: Hill::new(g, vec![]), ents: vec![], meshes: HashMap::new() }; lab.meshes.insert("b".into(), m); lab.ents.push(scene::Entity { mesh: "b".into(), position: [0.0, 60.0 + spec.plinth * 0.4, 0.0], scale: [1.0; 3], color: kit::srgb(col.to_array()).to_array(), ..Default::default() }); shots(&lab, &a, Vec3::ZERO, false);
        }
        // lab interior '{"building":..,"shots":[eye/look metres from the building's front left corner on the ground floor],"roof":false}'
        // every public building in every era and many sizes: what the planner cannot do and what it leaves out
        "civic" => {
            let seeds = a.get("seeds").and_then(|v| v.as_u64()).unwrap_or(4);
            let only = a.get("building").and_then(|v| v.as_str()).map(String::from);
            let show = a.get("show").and_then(|v| v.as_u64()).unwrap_or(3) as usize;
            let kinds: Vec<String> = civic::book().buildings.keys().filter(|k| only.as_ref().is_none_or(|o| o == *k)).cloned().collect();
            let next = std::sync::atomic::AtomicUsize::new(0);
            let out = std::sync::Mutex::new(std::collections::BTreeMap::new());
            std::thread::scope(|sc| for _ in 0..4 { sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(k) = kinds.get(i) else { break };
                let mut text = String::new();
                // {"years": [1935, 1965]} walks through years, else the default year of each era
                let times: Vec<Value> = a.get("years").and_then(|v| v.as_array()).cloned().unwrap_or_else(|| ["early_modern", "industrial", "modern", "near_future"].map(|e| json!(e)).to_vec());
                for time in &times {
                    let era = &time.to_string();
                    let prof = profile_from(&json!({if time.is_string() { "era" } else { "year" }: time, "region": a.get("region").cloned().unwrap_or(json!("north_america")), "settlement": "city"})).0;
                    let rs = Library::get().resolve(&prof).unwrap();
                    let (mut bad, mut notes, mut n, mut t, mut slow, mut rooms, mut wrong) = (vec![], std::collections::BTreeMap::<String, u32>::new(), 0, 0.0, 0.0f32, 0, 0);
                    for seed in 0..seeds { for fixed in [false, true] {
                        let mut inp = Input { building: k.clone(), tier: "middle".into(), seed, ..Default::default() };
                        if fixed {
                            // the footprint a town would give it
                            let bt = &rs.buildings[k]; let br = &civic::book().buildings[k]; let mut r = geom::Rng::new(seed * 31 + 5);
                            let area = r.range(br.area_m2.unwrap_or(bt.area_m2)).min(6000.0); let asp = r.range(br.aspect.unwrap_or(bt.aspect));
                            inp.width = Some((area * asp).sqrt()); inp.depth = Some((area / asp).sqrt()); inp.floors = Some(r.int(bt.floors[0] as i64, bt.floors[1] as i64) as u32);
                        }
                        let t0 = std::time::Instant::now();
                        let p = civic::plan_building(&rs, &inp);
                        let dt = t0.elapsed().as_secs_f32(); t += dt; slow = slow.max(dt); n += 1;
                        match p {
                            Some(p) => { rooms += p.levels.iter().map(|l| l.rooms.len()).sum::<usize>(); for m in &p.notes { *notes.entry(m.clone()).or_default() += 1; } let rep = validate::building(&p, &rs); if !rep.errors.is_empty() { wrong += 1; } for w in rep.errors.iter() { if let Some((q, lv)) = w.room.as_ref().and_then(|id| p.levels.iter().find_map(|l| l.rooms.iter().find(|r| &r.id == id).map(|q| (q, l)))) { let ds: Vec<String> = lv.doors.iter().filter(|d| d.a == q.id || d.b == q.id).map(|d| format!("{:?}{:.1}", d.axis, d.width)).collect(); let miss = w.message.rsplit(" has no ").next().unwrap_or("").to_string(); if std::env::var("ROOMS").is_ok() { eprintln!("{k} {era} {} {:.2}x{:.2} no {miss} doors {ds:?} have {:?}", q.kind, q.r.w(), q.r.d(), lv.items.iter().filter(|i| i.room == q.id && i.kind != "light" && i.item != "light_switch").map(|i| i.item.clone()).collect::<Vec<_>>()); } } *notes.entry(format!("ERROR {}: {}", w.code, w.message.split(" on level").next().unwrap_or(""))).or_default() += 1; } for w in rep.warnings.iter() { *notes.entry(format!("{}: {}", w.code, w.message.split(" on level").next().unwrap_or(""))).or_default() += 1; } }
                            None => bad.push(format!("seed {seed} {:?}x{:?} floors {:?}", inp.width, inp.depth, inp.floors)),
                        }
                    } }
                    text += &format!("  {era}: {}/{n} planned, {wrong} with errors, {:.0} rooms each, {:.2} s each, {slow:.2} worst\n", n - bad.len(), rooms as f32 / (n - bad.len()).max(1) as f32, t / n as f32);
                    for b in bad.iter().take(show) { text += &format!("    FAIL {b}\n"); }
                    let mut v: Vec<_> = notes.into_iter().collect(); v.sort_by_key(|x| (!x.0.starts_with("ERROR"), std::cmp::Reverse(x.1)));
                    for (m, c) in v.iter().take(show * 2) { text += &format!("    {c} x {m}\n"); }
                }
                out.lock().unwrap().insert(k.clone(), text);
            }); });
            for (k, t) in out.into_inner().unwrap() { println!("{k}\n{t}"); }
        }
        // lab sheet '{"era":..,"items":["court_bench",..],"seed":1,"yaw":25,"out":"a.png"}': civic furniture side by side on steps, each scaled to its cell (all of it, 24 a picture, without items; items may also come from rooms.json; "vary": another seed for each)
        "sheet" => {
            let book: Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/rules/architect/civic.json"))).unwrap(); let homes: Value = serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/rules/architect/rooms.json"))).unwrap(); let mut all = book["furniture"].as_object().unwrap().clone(); if a.get("items").is_some() { for (k, v) in homes["furniture"].as_object().unwrap() { all.entry(k.clone()).or_insert_with(|| v.clone()); } }
            let items: Vec<String> = a.get("items").and_then(|v| v.as_array()).map(|v| v.iter().map(|x| x.as_str().unwrap().to_string()).collect()).unwrap_or_else(|| all.keys().cloned().collect());
            let out = a["out"].as_str().unwrap(); let cols = a.get("cols").and_then(|v| v.as_u64()).unwrap_or(6) as usize; let rows = a.get("rows").and_then(|v| v.as_u64()).unwrap_or(4) as usize; let yaw = a.get("yaw").and_then(|v| v.as_f64()).unwrap_or(25.0) as f32;
            for (n, page) in items.chunks(cols * rows).enumerate() {
                let mut sc = Scene::default(); println!("sheet {n}");
                for (i, k) in page.iter().enumerate() {
                    let (c, r) = ((i % cols) as f32, (rows - 1 - i / cols) as f32); let at = Vec3::new((c - (cols as f32 - 1.0) * 0.5) * 2.3, r * 1.9, -r * 1.9);
                    sc.prim("cube", at + Vec3::new(0.0, -0.05, 0.0), Quat::IDENTITY, Vec3::new(2.24, 0.1, 1.84), Vec3::splat(0.42), 0.0);
                    let size: Vec<f32> = all[k]["size"].as_array().unwrap().iter().map(|v| v.as_f64().unwrap() as f32).collect();
                    let spec = furniture::FurnSpec { analog: prof.technology < 7.9 && prof.era == "modern", item: k.clone(), size: [size[0], size[2], size[1]], era: prof.era.clone(), tier: a.get("tier").and_then(|v| v.as_str()).unwrap_or("middle").into(), seed: a.get("seed").and_then(|v| v.as_u64()).unwrap_or(1) + if a.get("vary").is_some() { i as u64 } else { 0 }, ..Default::default() };
                    let m = furniture::furniture(&spec); let f = 1.45 / (size[0].hypot(size[1]) * 0.95).max(size[2]);
                    let lo = m.vertices.iter().fold(Vec3::MAX, |q, v| q.min(Vec3::from(v.pos))); let hi = m.vertices.iter().fold(Vec3::MIN, |q, v| q.max(Vec3::from(v.pos)));
                    println!("  {} {k} {size:?} tris {} x {:.2}..{:.2} y {:.2}..{:.2} z {:.2}..{:.2}", i + 1, m.indices.len() / 3, lo.x, hi.x, lo.y, hi.y, lo.z, hi.z);
                    sc.mesh(&m, at - Vec3::Y * lo.y.min(0.0) * f, Quat::from_rotation_y(yaw.to_radians()), Vec3::splat(f), Vec3::ONE, 0.0);
                }
                let mid = Vec3::new(0.0, (rows as f32 - 1.0) * 0.95 + 0.5, -(rows as f32 - 1.0) * 0.95); let far = (cols as f32 * 2.3 * 0.5).max(rows as f32 * 1.75) / 0.2;
                render(&sc, &Cam { eye: mid + Vec3::new(0.0, 0.42, 0.91) * far, look: mid, fov: a.get("fov").and_then(|v| v.as_f64()).unwrap_or(21.0) as f32, w: 1600, h: 1100 }, Vec3::new(0.5, 0.8, 0.6), true, &out.replace(".png", &format!("{n}.png")));
            }
        }
        // lab views '{"era":..,"building":..,"seed":1,"rooms":["courtroom","corridor"],"dir":"out"}': plan a public building and take a picture of the first room of each kind from its best corner (every kind without rooms)
        "views" => {
            let b = a["building"].as_str().unwrap(); let n = |k: &str| a.get(k).and_then(|v| v.as_f64()).map(|v| v as f32); let dir = a.get("dir").and_then(|v| v.as_str()).unwrap_or("out");
            let p = floorplan::plan_building(&rs, &Input { building: b.into(), width: n("width"), depth: n("depth"), floors: n("floors").map(|v| v as u32), tier: a.get("tier").and_then(|v| v.as_str()).unwrap_or("middle").into(), seed: n("seed").unwrap_or(1.0) as u64, trade: a.get("trade").and_then(|v| v.as_str()).unwrap_or("").into() }).unwrap(); println!("{} {} x {} m, {} floors", p.name, p.width, p.depth, p.levels.len());
            let mut lab = Lab { g: Hill::new(ground(&json!({"ground": "flat"})), vec![]), ents: vec![], meshes: HashMap::new() }; let o = geom::Obb { c: Vec2::new(p.width * 0.5, p.depth * 0.5), half: Vec2::new(p.width, p.depth) * 0.5, angle: 0.0 };
            let r = draw::draw_building(&mut lab, &p, o, 60.3, true, vec![], String::new(), 100000, prof.region.clone(), prof.era.clone(), String::new()); let tris: usize = lab.ents.iter().filter_map(|e| lab.meshes.get(&e.mesh)).map(|m| m.indices.len() / 3).sum(); println!("{} entities {} meshes {tris} triangles", r.0.len(), lab.meshes.len());
            let want: Option<Vec<&str>> = a.get("rooms").and_then(|v| v.as_array()).map(|v| v.iter().map(|x| x.as_str().unwrap()).collect()); let mut seen: Vec<String> = vec![]; let (w, h) = (a.get("w").and_then(|v| v.as_u64()).unwrap_or(960) as usize, a.get("h").and_then(|v| v.as_u64()).unwrap_or(600) as usize);
            for l in &p.levels { for r in &l.rooms { if seen.contains(&r.kind) || r.kind.starts_with("void_") || want.as_ref().is_some_and(|k| !k.contains(&r.kind.as_str())) || want.is_none() && matches!(r.kind.as_str(), "stair" | "lift" | "storage") { continue; } seen.push(r.kind.clone());
                let [x0, z0, x1, z1] = r.rect; let (cx, cz) = ((x0 + x1) * 0.5, (z0 + z1) * 0.5); let i = 0.35; let y = 60.3 + l.y;
                // the corner with the least furniture in it
                let eye = [(x0 + i, z0 + i), (x1 - i, z0 + i), (x0 + i, z1 - i), (x1 - i, z1 - i)].into_iter().max_by(|p, q| { let f = |c: &(f32, f32)| l.doors.iter().filter(|d| !d.open && (d.a == r.id || d.b == r.id)).map(|d| { let (x, z) = if d.axis == geom::Axis::X { (d.centre, d.at) } else { (d.at, d.centre) }; (x - c.0).hypot(z - c.1) - 0.9 }).fold(9.0f32, f32::min).min(l.items.iter().filter(|k| k.room == r.id && k.kind != "light" && k.height > 0.9).map(|k| { let dx = (k.rect[0] - c.0).max(c.0 - k.rect[2]).max(0.0); let dz = (k.rect[1] - c.1).max(c.1 - k.rect[3]).max(0.0); dx.hypot(dz) }).fold(9.0f32, f32::min)); f(p).total_cmp(&f(q)) }).unwrap();
                let look = Vec3::new(cx + (cx - eye.0) * 0.25, y + 1.0, cz + (cz - eye.1) * 0.25); let out = format!("{dir}/{b}_{}.png", r.kind); let inside = lab.ents.iter().filter(|e| e.position[0] > x0 && e.position[0] < x1 && e.position[2] > z0 && e.position[2] < z1 && e.position[1] > y - 0.3 && e.position[1] < y + 2.6).filter(|e| e.tags.iter().any(|t| t == "furniture" || t == "light")).filter_map(|e| lab.meshes.get(&e.mesh)); let (t, vs) = inside.fold((0, 0), |s, m| (s.0 + m.triangles(), s.1 + m.vertices.len())); println!("  {} {:.1} x {:.1} {t} triangles {vs} vertices -> {out}", r.label, x1 - x0, z1 - z0);
                let e = Vec3::new(eye.0, y + 1.75, eye.1); let sc = lab.scene(e, (x1 - x0).hypot(z1 - z0) + 14.0); render(&sc, &Cam { eye: e, look, fov: 66.0, w, h }, Vec3::new(0.55, 0.75, 0.45), true, &out);
            } }
        }
        "interior" => {
            let n = |k: &str| a.get(k).and_then(|v| v.as_f64()).map(|v| v as f32); let p = floorplan::plan_building(&rs, &Input { building: a["building"].as_str().unwrap().into(), width: n("width"), depth: n("depth"), floors: n("floors").map(|v| v as u32), tier: a.get("tier").and_then(|v| v.as_str()).unwrap_or("middle").into(), seed: n("seed").unwrap_or(1.0) as u64, trade: a.get("trade").and_then(|v| v.as_str()).unwrap_or("").into() }).unwrap();
            println!("{} x {} m, {} levels", p.width, p.depth, p.levels.len()); for l in &p.levels { for r in &l.rooms { println!("  y{:.1} {} {} {:?}", l.y, r.id, r.kind, r.rect); } } if let Some(f) = a.get("plan").and_then(|v| v.as_str()) { std::fs::write(f, serde_json::to_string(&p).unwrap()).unwrap(); }
            let mut lab = Lab { g: Hill::new(ground(&json!({"ground": "flat"})), vec![]), ents: vec![], meshes: HashMap::new() }; let o = geom::Obb { c: Vec2::new(p.width * 0.5, p.depth * 0.5), half: Vec2::new(p.width, p.depth) * 0.5, angle: 0.0 }; let r = draw::draw_building(&mut lab, &p, o, 60.3, a.get("roof").and_then(|v| v.as_bool()).unwrap_or(false), vec![], String::new(), 100000, prof.region.clone(), prof.era.clone(), String::new()); println!("{} entities {} meshes", r.0.len(), lab.meshes.len()); shots(&lab, &a, Vec3::new(0.0, 60.3, 0.0), true);
        }
        // lab audit '{"seeds":2}': plan every building of every era, say which cannot be planned and how many entities the rest draw
        "audit" => {
            let seeds = a.get("seeds").and_then(|v| v.as_u64()).unwrap_or(1); let (draw_too, verbose, a) = (a.get("draw").is_some(), a.get("v").is_some(), &a);
            std::thread::scope(|sc| for era in ["prehistoric", "ancient", "medieval", "early_modern", "industrial", "modern", "near_future", "far_future"].into_iter().filter(|e| a.get("era").is_none_or(|x| x == e)) { sc.spawn(move || {
                let (mut ok, mut most, mut sum, mut out) = (0, (0, String::new()), 0, String::new()); let t0 = std::time::Instant::now();
                for (wealth, settlement) in [("middle", "city"), ("poor", "village")] {
                    let (prof, _) = profile_from(&json!({"era": era, "region": "western_europe", "wealth": wealth, "settlement": settlement})); let rs = Library::get().resolve(&prof).unwrap();
                    let mut used: Vec<String> = rs.housing.values().flat_map(|m| m.keys().cloned()).chain(rs.civic.iter().map(|c| c.building.clone())).chain(rs.landmarks.iter().map(|c| c.building.clone())).collect(); used.sort(); used.dedup();
                    for k in &used { for seed in 1..=seeds { if verbose { eprintln!("{k} {wealth}"); } let t = std::time::Instant::now();
                        match floorplan::plan_building(&rs, &Input { building: k.clone(), tier: wealth.into(), seed, ..Default::default() }) {
                            Ok(p) => { ok += 1; if draw_too { let mut lab = Lab { g: Hill::new(ground(&json!({"ground": "flat"})), vec![]), ents: vec![], meshes: HashMap::new() }; let o = geom::Obb { c: Vec2::ZERO, half: Vec2::new(p.width, p.depth) * 0.5, angle: 0.0 }; let n = draw::draw_building(&mut lab, &p, o, 60.3, true, vec![], String::new(), 100000, prof.region.clone(), era.into(), String::new()).0.len(); sum += n; if n > most.0 { most = (n, k.clone()); } } }
                            Err(e) => out += &format!("  {k} {wealth} {seed}: {e}\n"),
                        }
                        if t.elapsed().as_secs_f32() > 1.5 { eprintln!("  {k} {seed}: took {:?}", t.elapsed()); }
                    } }
                }
                println!("{era}: {ok} planned in {:.1?}, {sum} entities, most {most:?}\n{out}", t0.elapsed());
            }); });
        }
        // lab signs '{"out":"signs.png"}': a wall of made-up names in the lettering of their time
        "signs" => {
            let mut lab = Lab { g: Hill::new(ground(&json!({"ground": "flat"})), vec![]), ents: vec![], meshes: HashMap::new() }; let mut k = kit::Kb::default();
            for (i, (year, region)) in [(80, "mediterranean"), (1380, "western_europe"), (1720, "western_europe"), (1888, "north_america"), (1934, "western_europe"), (1958, "latin_america"), (2025, "east_asia"), (2160, "south_asia")].into_iter().enumerate() {
                for (j, kind) in ["bakery", "tavern", "shipping_line", "airline", "steelworks", "hotel"].into_iter().enumerate() {
                    if kind == "airline" && year < 1905 { continue; }
                    let n = names::company(kind, i as u64 * 7 + 1, &names::Place::new(region, year, "")); let (x, y) = (j as f32 * 6.2 - 15.5, 8.4 - i as f32 * 1.1); let q = |m: u32, c| kit::Mat::new(m, c);
                    k.obox(Vec3::new(x, y + 0.2, 0.0), [Vec3::X, Vec3::Y, Vec3::Z], Vec3::new(3.0, 0.45, 0.05), &q(47, n.rgb(0)));
                    lettering::write(&mut k, Vec3::new(x, y, 0.05), Vec3::X, Vec3::Y, &lettering::Text::new(&n.name, lettering::face_for(year, region, if kind == "bakery" { "shop" } else { kind }, i as u64), 0.42).fit(5.6).raised(0.03), &q(47, n.rgb(1)));
                }
            }
            println!("{} triangles", k.m.triangles()); lab.meshes.insert("s".into(), k.m); lab.ents.push(scene::Entity { mesh: "s".into(), position: [0.0, 60.0, 0.0], scale: [1.0; 3], color: [1.0; 3], ..Default::default() });
            shots(&lab, &json!({"w": 1600, "h": 640, "shots": [{"eye": [0.0, 5.0, 24.0], "look": [0.0, 4.9, 0.0], "fov": 24.0, "out": a["out"].as_str().unwrap()}]}), Vec3::ZERO, false);
        }
        // lab kit '{"items":[{"kind":"ship:container","size":[40,60,300],"x":0,"z":0,"yaw":0}],"shots":..}': models of ports, airports and works
        "kit" => {
            let mut lab = Lab { g: Hill::new(ground(&json!({"ground": "flat"})), vec![]), ents: vec![], meshes: HashMap::new() };
            for (i, it) in a["items"].as_array().unwrap().iter().enumerate() {
                let mut s: sitekit::SiteItem = serde_json::from_value(it.clone()).unwrap(); if s.year == 0 { s.year = rs.year; } if s.tech == 0.0 { s.tech = rs.technology; } if s.region.is_empty() { s.region = prof.region.clone(); }
                let f = |k: &str| it.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0) as f32; let (m, c, size) = sitedraw::object_unit(&s); println!("{} {} triangles, {size:.1}, middle {c:.1}", s.kind, m.triangles());
                let q = Quat::from_rotation_y(f("yaw").to_radians()); let p = Vec3::new(f("x"), 60.0 + f("y"), f("z")) + q * c; lab.meshes.insert(format!("k{i}"), m);
                lab.ents.push(scene::Entity { mesh: format!("k{i}"), position: p.to_array(), rotation: [f("yaw"), 0.0, 0.0], scale: size.to_array(), color: [1.0; 3], ..Default::default() });
            }
            shots(&lab, &a, Vec3::ZERO, false);
        }
        // lab airport '{"year":1950,"size":"regional","population":200000,"heading":70,"shots":..,"plan":"out.json"}'
        "airport" => {
            let g = ground(&a); let n = |k: &str, d: f64| a.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
            let opt = sites::SiteOptions { seed: n("seed", 1.0) as u64, plan: "lab".into(), size: a.get("size").and_then(|v| v.as_str()).unwrap_or("").into(), population: n("population", 200000.0) as u32, town: "Ashford".into(), ..Default::default() };
            let plan = airport::plan(g.as_ref(), &rs, &opt, Vec2::ZERO, sites::heading_dir(n("heading", 90.0)), 1.0); site(&a, g, plan, t0);
        }
        "industry" => {
            let g = ground(&a); let n = |k: &str, d: f64| a.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32; let t = |k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let opt = sites::SiteOptions { seed: n("seed", 1.0) as u64, plan: "lab".into(), size: t("size"), beside: t("beside"), population: n("population", 200000.0) as u32, town: "Ashford".into(), ..Default::default() };
            let plan = industry::plan(g.as_ref(), &rs, &opt, Vec2::ZERO, sites::heading_dir(n("heading", 90.0)), 1.0); site(&a, g, plan, t0);
        }
        "port" => {
            let g = ground(&a); let n = |k: &str, d: f64| a.get(k).and_then(|v| v.as_f64()).unwrap_or(d) as f32;
            let town = Vec2::new(n("tx", 1500.0), n("tz", 2200.0));
            let opt = sites::SiteOptions { seed: n("seed", 1.0) as u64, plan: "lab".into(), size: a.get("size").and_then(|v| v.as_str()).unwrap_or("").into(), population: n("population", 200000.0) as u32, town: "Ashford".into(), town_at: Some(town), ..Default::default() };
            let sh = harbour::shape(rs.technology, if opt.size.is_empty() { harbour::size_for(rs.technology, opt.population) } else { &opt.size }, &opt.industries);
            let field = siting::Field::read(g.as_ref(), town, 6000.0, 30.0);
            let who = siting::Neighbour { at: town.into(), radius: n("tr", 700.0), people: opt.population as f32, kind: siting::TOWN };
            match siting::port(&field, harbour::needs(&sh), town, &[who], None) {
                Err(e) => println!("{e}"),
                Ok(f) => {
                    println!("found {:?} {:?} side {} score {:.1}: {} in {:?}", f.o, f.dir, f.side, f.score, f.why, t0.elapsed());
                    let v = Vec2::new(-f.dir.y, f.dir.x) * f.side;
                    let channel = siting::channel(&field, f.o - v * sh.basin * 0.55, sh.depth).unwrap_or_default();
                    println!("channel {channel:?}");
                    let w = harbour::Waters { channel, shelter: n("shelter", 0.3) };
                    let mut a = a.clone();
                    // cameras are given in the port's frame: along the quay, height, inland
                    if let Some(l) = a.get_mut("shots").and_then(|s| s.as_array_mut()) { for s in l { for k in ["eye", "look"] { let p: Vec<f32> = s[k].as_array().unwrap().iter().map(|q| q.as_f64().unwrap() as f32).collect(); let q = f.dir * p[0] + v * p[2]; s[k] = json!([q.x, p[1], q.y]); } } }
                    let plan = harbour::plan(g.as_ref(), &rs, &opt, &w, f.o, f.dir, f.side); site(&a, g, plan, t0);
                }
            }
        }
        _ => println!("town | city | rooms | building | interior | audit | signs | kit | airport"),
    }
}
