// The `railway` command: a line through towns of a test landscape with its stations and trains, its map, and pictures.
use crate::architect::{draw, geom, highways::{self, plan::{self, Options}, Rules}, kit, names, railways::{self, station, trains, timetable::Timetable, Path, Rail, Stop, Town, RAIL_TOP}, rules::RuleSet, sitedraw, sitekit, sites::{self, SiteOptions}, wheeled, Profile};
use glam::{EulerRot, Quat, Vec2, Vec3};
use serde_json::{json, Value};
/// '{"era":..,"places":[..],"km":8,"map":"a.png","shots":[{"stop":0,"eye":[along,up,to town],"look":[..],"at_s":120,"out":"b.png"} | {"km":3.2,"eye":..,"look":..} | {"aboard":1,"eye":[along,over the rails,right],"look":[..]}]}'
pub fn run(a: &Value, prof: &Profile, rs: &RuleSet, t0: std::time::Instant) {
    let g = crate::ground(a); let r = Rules::resolve(prof, a.get("rules").unwrap_or(&Value::Null)).unwrap(); let seed = a.get("seed").and_then(|v| v.as_u64()).unwrap_or(1);
    let places = crate::roads::places(a);
    let roads = if a.get("no_roads").is_some() { vec![] } else { plan::plan(g.as_ref(), places.clone(), &r, &Options { seed, ..Default::default() }, &prof.region).ways };
    println!("{} roads in {:?}", roads.len(), t0.elapsed()); let t1 = std::time::Instant::now();
    let towns: Vec<Town> = places.iter().map(|p| Town { name: p.name.clone(), at: p.p(), people: p.population, parts: vec![(p.p(), p.radius_m)] }).collect();
    let tech = rs.technology; let k = railways::kind(tech);
    let l = match railways::lay(g.as_ref(), &towns, &roads, &[], tech, &k, &r, seed) { Ok(l) => l, Err(e) => { println!("FAILED {e}"); return } };
    println!("laid in {:?}: {:?} {:?}", t1.elapsed(), l.towns.iter().map(|i| &towns[*i].name).collect::<Vec<_>>(), l.notes);
    for w in &l.ways { let (mut cut, mut fill) = (0.0f32, 0.0f32); for (p, g) in w.points.iter().zip(&w.ground) { cut = cut.max(g - p[1]); fill = fill.max(p[1] - g); } println!("{:3} {:8} {:7.0} m steep {:4.1} r {:5.0} cut {cut:4.1} fill {fill:4.1} bridges {:?} clear {:?}", w.id, w.role, w.length_m, w.steepest_pct, w.tightest_m, w.bridges.iter().map(|b| b.map(|v| v.round())).collect::<Vec<_>>(), w.clear.len()); }
    let mut net = plan::Network { ways: l.ways, rules: r, places, ..Default::default() }; net.rules.kinds.insert("railway".into(), k.clone());
    let path = Path::of(&net); let n = l.halts.len();
    let company = names::company("railway", seed, &names::Place::of(rs, &towns[l.towns[0]].name));
    let mut rail = Rail { stops: l.towns.iter().zip(&l.halts).map(|(t, h)| Stop { town: towns[*t].name.clone(), name: towns[*t].name.clone(), site: String::new(), s: path.nearest(h.p) }).collect(), speed_kmh: k.speed_kmh, left: kit::drives_left(&prof.region), trains: 6, year: rs.year, technology: tech, region: prof.region.clone(), seed, livery: sites::livery(&company), company: company.name.clone(), ..Default::default() };
    let table = Timetable::new(&rail, tech < 6.2); rail.trains = table.trains; println!("{} {:.1} km, {} trains, round {:.0} min", company.name, path.length() / 1000.0, table.trains, table.cycle / 60.0);
    if let Some(f) = a.get("map").and_then(|v| v.as_str()) { let mut all = net.clone(); all.ways.extend(roads.iter().cloned()); let half = a.get("km").and_then(|v| v.as_f64()).unwrap_or(6.0) as f32 * 500.0; let c = a.get("at").map(|v| Vec2::new(v[0].as_f64().unwrap() as f32, v[1].as_f64().unwrap() as f32)).unwrap_or(Vec2::ZERO); crate::roads::map(g.as_ref(), &all, c - half, c + half, 1400, f); }
    let Some(list) = a.get("shots").and_then(|v| v.as_array()) else { return };
    // the land: the roads first, then the line, then the stations
    let ground = |st: &[crate::engine::StampDef]| crate::Hill::new(crate::ground(a), st.to_vec());
    let rn = plan::Network { ways: roads, rules: net.rules.clone(), ..Default::default() };
    let mut st = highways::draw::earthworks(&rn, &rn.rules, "", &|s| { let g = ground(s); Box::new(move |x, z| crate::architect::terrain::Ground::height(&g, x, z)) });
    let base = st.clone(); st.extend(highways::draw::earthworks(&net, &net.rules, "", &|s| { let mut b = base.clone(); b.extend(s.iter().cloned()); let g = ground(&b); Box::new(move |x, z| crate::architect::terrain::Ground::height(&g, x, z)) }));
    println!("{} edits for the line", st.len() - base.len());
    let mut plans = vec![];
    for (i, h) in l.halts.iter().enumerate() {
        let t = &towns[l.towns[i]]; let across = Vec2::new(-h.dir.y, h.dir.x); let side = if (t.at - h.p).dot(across) < 0.0 { -1.0 } else { 1.0 };
        let opt = SiteOptions { seed: seed + i as u64, plan: format!("s{i}"), population: t.people as u32, town: t.name.clone(), ..Default::default() };
        let gr = ground(&st); let p = station::plan(&gr, rs, &opt, h, side, 1.0, &rail, [i == 0, i + 1 == n]);
        for b in sites::check(&p, &gr) { println!("  {}: {b}", t.name); }
        let gg = p.ground(&gr); let mut s2: Vec<_> = p.discs.iter().map(|d| d.stamp("")).collect(); s2.extend(p.pads.iter().map(|q| q.stamp(""))); s2.extend(draw::pad_edits(&p, "")); s2.extend(draw::road_edits(&p.roads, "", &gg)); drop(gg); st.extend(s2); plans.push((p, side));
    }
    let mut lab = crate::Lab { g: ground(&st), ents: vec![], meshes: Default::default() };
    for net in [&rn, &net] { highways::draw::draw_bare(&mut lab, net, vec!["architect".into(), "road".into()], &prof.era, &prof.region, String::new(), 100000); }
    for (p, _) in &plans { draw::draw_settlement(&mut lab, p, "lab", String::new(), 100000, false); }
    if a.get("levels").is_some() { let h = &l.halts[0]; for v in [8.0f32, 10.0, 14.0, 17.0, 19.0, 21.0, 24.0, 26.0, 28.0, 30.0, 34.0] { let q = |u: f32| { let q = h.p + h.dir * u + Vec2::new(-h.dir.y, h.dir.x) * plans[0].1 * v; crate::architect::terrain::Ground::height(&lab.g, q.x, q.y) - h.y }; println!("v {v}: {:.2} {:.2} {:.2} {:.2}", q(-40.0), q(-20.0), q(0.0), q(30.0)); } for q in &plans[0].0.paving { println!("{} {} {:?}", q.kind, q.surface, q.corners.map(|c| { let d = Vec2::from(c) - h.p; [d.dot(h.dir).round(), d.dot(Vec2::new(-h.dir.y, h.dir.x) * plans[0].1).round()] })); } println!("{:?}", plans[0].0.buildings.iter().map(|b| b.floor_y - h.y).collect::<Vec<_>>()); }
    println!("{} entities {} meshes in {:?}", lab.ents.len(), lab.meshes.len(), t0.elapsed());
    let units = trains::make_up(&rail); let fixed = lab.ents.len();
    for s in list {
        lab.ents.truncate(fixed); let f = |k: &str, d: f64| s.get(k).and_then(|v| v.as_f64()).unwrap_or(d);
        for q in 0..table.trains { let t = table.now(q, f("at_s", 100.0)); for (j, u) in units.iter().enumerate() {
            let half = u.size[2] * 0.5 * wheeled::coaches::PIVOT as f32; let on = |o: f32| { let s = t.s + (u.at + o) as f64; path.point(s as f32, table.side(s, t.dir)) + Vec3::Y * RAIL_TOP };
            let (p, q) = (on(-half), on(half)); let d = (q - p).normalize_or(Vec3::X) * if u.back { -1.0 } else { 1.0 }; let (yaw, pitch) = ((-d.x).atan2(-d.z), d.y.asin());
            let item = sitekit::SiteItem { kind: u.kind.clone(), size: u.size, colors: rail.livery.clone(), text: rail.company.clone(), year: rail.year, tech, region: rail.region.clone(), seed: j as u64 % 3 };
            let mut new = None; let (mesh, foot, scale) = sitedraw::ready(&item, |n| lab.meshes.contains_key(n), |n, m| new = Some((n, m))); if let Some((n, m)) = new { println!("  {} {} triangles", u.kind, m.indices.len() / 3); lab.meshes.insert(n, m); }
            let turn = Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0); lab.ents.push(crate::scene::Entity { mesh, position: ((p + q) * 0.5 + turn * foot).into(), rotation: [yaw.to_degrees(), pitch.to_degrees(), 0.0], scale: scale.into(), color: [1.0; 3], ..Default::default() });
        } }
        let v = |k: &str| { let p: Vec<f32> = s[k].as_array().unwrap().iter().map(|q| q.as_f64().unwrap() as f32).collect(); Vec3::new(p[0], p[1], p[2]) };
        // ("aboard": metres along the train, over the rails, to the right)
        let place = |p: Vec3| if s.get("aboard").is_some() { let t = table.now(0, f("at_s", 100.0)); let q = |u: f64| { let s = t.s + u; path.point(s as f32, table.side(s, t.dir)) + Vec3::Y * RAIL_TOP }; let d = (q(3.0) - q(-3.0)).normalize_or(Vec3::X); q(p.x as f64) + Vec3::Y * p.y + d.cross(Vec3::Y).normalize_or(Vec3::Z) * p.z } else if let Some(i) = s.get("stop").and_then(|v| v.as_u64()) { let h = &l.halts[i as usize]; let q = h.p + h.dir * p.x + Vec2::new(-h.dir.y, h.dir.x) * plans[i as usize].1 * p.z; Vec3::new(q.x, h.y + p.y, q.y) } else { let s = f("km", 1.0) as f32 * 1000.0 + p.x; path.point(s, p.z) + Vec3::Y * p.y };
        let (eye, look) = (place(v("eye")), place(v("look"))); let reach = f("reach", 700.0) as f32; let mut sc = lab.scene(eye, reach); lab.land(&mut sc, eye, reach * 1.3);
        crate::raster::render(&sc, &crate::raster::Cam { eye, look, fov: f("fov", 60.0) as f32, w: 1280, h: 720 }, Vec3::new(0.55, 0.75, 0.45), false, s["out"].as_str().unwrap());
    }
}
