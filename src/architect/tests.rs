//! The rule sets promise "right first time". These tests hold them to it:
//! every combination resolves, every building type plans and validates in
//! every era, and settlements on varied ground come out with no rule broken.

use super::floorplan::{plan_building, Input};
use super::settlement::{generate, Options};
use super::terrain::{Flat, Ground, Valley};
use super::*;
use glam::Vec2;

pub(super) fn lib() -> &'static Library {
    Library::get()
}

pub(super) fn profile(era: &str, region: &str, wealth: &str, settlement: &str) -> Profile {
    Profile { era: era.into(), region: region.into(), wealth: wealth.into(), settlement: settlement.into(), overrides: Value::Null, year: epoch::year_in(era), technology: epoch::tech_of(epoch::year_in(era)) }
}

#[test]
fn every_combination_resolves() {
    let l = lib();
    let mut n = 0;
    for e in l.eras() {
        for r in l.regions() {
            for w in l.wealth_levels() {
                for s in l.settlement_kinds() {
                    let rs = l.resolve(&profile(e, r, w, s)).unwrap_or_else(|err| panic!("{e}/{r}/{w}/{s}: {err}"));
                    assert!(!rs.housing.is_empty(), "{e}/{r}/{w}/{s}: no housing");
                    for (t, m) in &rs.housing {
                        for b in m.keys() {
                            assert!(rs.buildings.contains_key(b), "{e}/{r}/{w}/{s}: tier {t} houses in unknown '{b}'");
                        }
                    }
                    for c in &rs.civic {
                        assert!(rs.buildings.contains_key(&c.building), "{e}/{r}/{w}/{s}: civic '{}' unknown", c.building);
                    }
                    for c in &rs.landmarks {
                        assert!(rs.buildings.contains_key(&c.building), "{e}/{r}/{w}/{s}: landmark '{}' unknown", c.building);
                    }
                    for cl in [&rs.roads.arterial_class, &rs.roads.street_class, &rs.roads.lane_class] {
                        assert!(rs.roads.classes.contains_key(cl), "{e}/{r}/{w}/{s}: road class '{cl}' unknown");
                    }
                    assert!(rs.roads.exit_class.is_empty() || rs.roads.classes.contains_key(&rs.roads.exit_class), "{e}/{r}/{w}/{s}: exit class '{}' unknown", rs.roads.exit_class);
                    // from the modern era on, the main roads are paved
                    if matches!(&*e.to_string(), "modern" | "near_future" | "far_future") && w != "poor" && matches!(&*s.to_string(), "town" | "city" | "suburb") {
                        let main = &rs.roads.classes[&rs.roads.arterial_class];
                        assert!(!matches!(main.surface.as_str(), "gravel" | "dirt"), "{e}/{r}/{w}/{s}: main roads ({}) are {}", rs.roads.arterial_class, main.surface);
                    }
                    n += 1;
                }
            }
        }
    }
    assert!(n > 1000, "only {n} combinations");
}

#[test]
fn unknown_names_suggest() {
    let e = lib().resolve(&profile("medeival", "western_europe", "middle", "town")).unwrap_err();
    assert!(e.contains("medieval"), "{e}");
}

#[test]
fn interpret_descriptions() {
    let (p, _) = lib().interpret("a poor riverside fishing village in medieval Japan");
    assert_eq!(p.era, "medieval");
    assert_eq!(p.region, "east_asia");
    assert_eq!(p.wealth, "poor");
    assert_eq!(p.settlement, "village");
    let (p, _) = lib().interpret("a rich modern American suburb");
    assert_eq!(p.era, "modern");
    assert_eq!(p.region, "north_america");
    assert_eq!(p.settlement, "suburb");
    assert!(matches!(p.wealth.as_str(), "affluent" | "elite"), "{}", p.wealth);
}

/// Every building type an era uses plans, and its plan passes the validator.
/// Eras run in parallel; two seeds each.
#[test]
fn every_building_plans_in_every_era() {
    let l = lib();
    let eras: Vec<String> = l.eras().into_iter().map(String::from).collect();
    let results: Vec<(usize, Vec<String>)> = std::thread::scope(|sc| {
        let hs: Vec<_> = eras
            .iter()
            .map(|e| {
                sc.spawn(move || {
                    let mut failures = vec![];
                    let mut n = 0;
                    for (w, s) in [("middle", "city"), ("poor", "village")] {
                        let rs = l.resolve(&profile(e, "western_europe", w, s)).unwrap();
                        let mut used: Vec<String> = rs.housing.values().flat_map(|m| m.keys().cloned()).collect();
                        used.extend(rs.civic.iter().map(|c| c.building.clone()));
                        used.extend(rs.landmarks.iter().map(|c| c.building.clone()));
                        used.sort();
                        used.dedup();
                        for b in used {
                            for seed in 1..=2u64 {
                                n += 1;
                                let tier = if w == "poor" { "poor" } else { "middle" };
                                if let Err(err) = plan_building(&rs, &Input { building: b.clone(), tier: tier.into(), seed, ..Default::default() }) {
                                    failures.push(format!("{e}/{w}: {b} seed {seed}: {err}"));
                                }
                            }
                        }
                    }
                    (n, failures)
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let n: usize = results.iter().map(|r| r.0).sum();
    let failures: Vec<String> = results.into_iter().flat_map(|r| r.1).collect();
    assert!(failures.is_empty(), "{} of {n} plans failed:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn stairs_meet_the_code() {
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let p = plan_building(&rs, &Input { building: "suburban_house".into(), tier: "middle".into(), seed: 3, ..Default::default() })
        .or_else(|_| plan_building(&rs, &Input { building: "apartment_block".into(), tier: "middle".into(), seed: 3, ..Default::default() }))
        .unwrap();
    assert!(!p.stairs.is_empty());
    let sr = &rs.interior.stairs;
    for s in &p.stairs {
        assert!(s.riser_m <= sr.max_riser_m + 1e-3);
        assert!(s.tread_m >= sr.min_tread_m - 1e-3);
        assert!(s.railings.iter().any(|r| r.kind == "handrail"));
    }
}

fn check_settlement(g: &dyn Ground, p: &Profile, seed: u64, pop: Option<u32>) -> Result<(usize, usize), String> {
    let rs = lib().resolve(p)?;
    let plan = generate(g, &rs, &Options { centre: Vec2::new(0.0, 0.0), population: pop, seed, find_site: true, max_buildings: 400, essentials_only: false, ..Default::default() });
    let graded = grade::Graded::new(g, &plan.discs);
    let cache = terrain::HeightCache::new(&graded, Vec2::from(plan.centre), plan.radius_m * 2.0 + 4500.0, 10.0);
    let rep = validate::settlement(&plan, &rs, &cache);
    if !rep.errors.is_empty() {
        return Err(format!("{}: {}", rs.id, rep.errors.iter().take(5).map(|e| e.message.clone()).collect::<Vec<_>>().join("; ")));
    }
    if plan.buildings.is_empty() {
        return Err(format!("{}: no buildings", rs.id));
    }
    Ok((plan.buildings.len(), plan.roads.len()))
}

#[test]
fn settlements_validate_on_varied_ground() {
    let valley = Valley { seed: 5, relief: 40.0 };
    let flat = Flat { h: 60.0, water: 40.0 };
    let cases = [
        ("medieval", "western_europe", "working", "town"),
        ("medieval", "east_asia", "poor", "village"),
        ("ancient", "mediterranean", "middle", "town"),
        ("prehistoric", "sub_saharan_africa", "poor", "hamlet"),
        ("early_modern", "latin_america", "middle", "town"),
        ("industrial", "western_europe", "working", "town"),
        ("modern", "north_america", "middle", "suburb"),
        ("modern", "north_america", "affluent", "town"),
        ("modern", "south_asia", "poor", "informal_settlement"),
        ("modern", "middle_east", "middle", "city"),
        ("near_future", "east_asia", "affluent", "city"),
        ("far_future", "north_america", "elite", "town"),
        ("medieval", "western_europe", "middle", "fortress"),
        ("medieval", "western_europe", "middle", "monastic"),
        ("modern", "western_europe", "middle", "farmstead"),
    ];
    let mut fails = vec![];
    for (i, (e, r, w, s)) in cases.iter().enumerate() {
        for (gname, g) in [("valley", &valley as &dyn Ground), ("flat", &flat as &dyn Ground)] {
            match check_settlement(g, &profile(e, r, w, s), 11 + i as u64, None) {
                Ok(_) => {}
                Err(err) => fails.push(format!("[{gname}] {err}")),
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn small_modern_town_gets_its_services() {
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let plan = generate(&Flat { h: 60.0, water: 40.0 }, &rs, &Options { population: Some(8000), seed: 4, ..Default::default() });
    let has = |k: &str| plan.buildings.iter().any(|b| b.building == k);
    for k in ["gas_station", "school", "police_station", "fire_station"] {
        assert!(has(k), "a town of 8000 should have a {k}: {:?}", plan.buildings.iter().map(|b| b.building.as_str()).collect::<std::collections::BTreeSet<_>>());
    }
}

/// Fields lie beyond the heights a town plans its streets on: they too keep off cliffs and out of water.
#[test]
fn fields_keep_off_cliffs_and_water() {
    struct Ledge;
    impl Ground for Ledge {
        fn height(&self, x: f32, z: f32) -> f32 {
            60.0 + ((z.abs() - 850.0) / 30.0).clamp(0.0, 1.0) * 90.0 - if x > 900.0 { 40.0 } else { 0.0 }
        }
        fn water_level(&self) -> f32 {
            40.0
        }
    }
    let rs = lib().resolve(&profile("medieval", "middle_east", "working", "town")).unwrap();
    let plan = generate(&Ledge, &rs, &Options { population: Some(2500), seed: 7, ..Default::default() });
    assert!(plan.fields.len() > 40, "{} fields", plan.fields.len());
    for f in &plan.fields {
        for k in 0..=20 {
            let p = f.obb.to_world(Vec2::new(0.0, (k as f32 / 10.0 - 1.0) * f.obb.half.y));
            assert!(!(852.0..878.0).contains(&p.y.abs()) && p.x < 902.0, "a field at {p} on the cliff or in the water");
        }
    }
}

/// A town's airstrip lies clear of streams, on an even strip that is cut and filled for it, and roads keep off it.
#[test]
fn airstrips_are_dry_and_level() {
    struct Streams;
    impl Streams {
        fn wet(x: f32) -> bool {
            (x - (x / 500.0).round() * 500.0).abs() < 14.0
        }
    }
    impl Ground for Streams {
        fn height(&self, x: f32, z: f32) -> f32 {
            90.0 + 3.0 * (z / 190.0).sin() - if Self::wet(x) { 3.0 } else { 0.0 }
        }
        fn water_level(&self) -> f32 {
            40.0
        }
        fn water_at(&self, x: f32, z: f32) -> f32 {
            if Self::wet(x) { self.height(x, z) + 1.0 } else { 40.0 }
        }
    }
    let mut rs = lib().resolve(&profile("modern", "north_america", "affluent", "suburb")).unwrap();
    rs.landmarks.iter_mut().filter(|l| l.building == "airstrip").for_each(|l| l.chance = 1.0);
    let plan = generate(&Streams, &rs, &Options { population: Some(2500), seed: 7, ..Default::default() });
    let strips: Vec<_> = plan.features.iter().filter(|f| matches!(f.kind.as_str(), "runway" | "apron")).collect();
    assert_eq!(strips.len(), 2, "{:?}", plan.notes);
    let edits = draw::airfield_edits(&plan, "Terra", &Streams);
    assert_eq!(edits.len(), 2);
    let clear: Vec<[f32; 3]> = serde_json::from_value(plan.stats["keep_clear"].clone()).unwrap();
    for (f, e) in strips.iter().zip(&edits) {
        let o = geom::Obb { c: Vec2::new(f.pos[0], f.pos[2]), half: Vec2::new(f.size[0], f.size[2]) * 0.5, angle: f.yaw_deg.to_radians() };
        let (a, far) = (Vec2::new(e.x, e.z), e.road_end.unwrap());
        let b = Vec2::new(far[0], far[2]);
        assert!((far[1] - e.height).abs() / a.distance(b) < 0.03, "too steep");
        for i in 0..=40 {
            for j in -1..=1 {
                let p = o.to_world(o.half * Vec2::new(j as f32, i as f32 / 20.0 - 1.0));
                assert!(!Streams::wet(p.x), "{} in a stream at {p}", f.kind);
                assert!(geom::dist_point_seg(p, a, b).0 < e.radius, "{} beyond its levelled strip at {p}", f.kind);
                assert!(clear.iter().any(|c| p.distance(Vec2::new(c[0], c[1])) <= c[2]), "a road may cross the {} at {p}", f.kind);
            }
        }
    }
}

#[test]
fn deterministic() {
    let rs = lib().resolve(&profile("medieval", "western_europe", "middle", "village")).unwrap();
    let g = Valley { seed: 2, relief: 30.0 };
    let a = generate(&g, &rs, &Options { seed: 9, ..Default::default() });
    let b = generate(&g, &rs, &Options { seed: 9, ..Default::default() });
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
}

#[test]
fn roads_keep_grade_and_bridge_water() {
    let rs = lib().resolve(&profile("modern", "western_europe", "middle", "town")).unwrap();
    let g = Valley { seed: 7, relief: 60.0 };
    let router = roads::Router { g: &g, rs: &rs, seed: 3 };
    // across the river (x about -600) and up the ridge (x about 900)
    let r = router.road(0, &rs.roads.arterial_class, Vec2::new(-1400.0, 0.0), Vec2::new(1200.0, 300.0), &roads::CostField::default(), "test").unwrap();
    let rc = &rs.roads.classes[&rs.roads.arterial_class];
    assert!(r.steepest_pct <= rc.max_grade_pct * 1.1 + 0.5, "grade {} > {}", r.steepest_pct, rc.max_grade_pct);
    for p in &r.points {
        if g.is_water(p[0], p[2]) {
            assert!(p[1] >= g.water_level() + 0.5 || r.structures.iter().any(|s| s.kind == "ford"), "road in the water at {:?}", p);
        }
    }
}

/// Diagnostic: time and result of one plan per building type (run with --ignored --nocapture).
#[test]
#[ignore]
fn probe_buildings() {
    let l = lib();
    let era = std::env::var("ERA").unwrap_or("modern".into());
    let wealth = std::env::var("WEALTH").unwrap_or("middle".into());
    let rs = l.resolve(&profile(&era, "western_europe", &wealth, if wealth == "poor" { "village" } else { "city" })).unwrap();
    let only = std::env::var("ONLY").ok();
    for b in rs.buildings.keys() {
        if only.as_ref().map(|o| o != b).unwrap_or(false) {
            continue;
        }
        let t = std::time::Instant::now();
        let r = plan_building(&rs, &Input { building: b.clone(), tier: wealth.clone(), seed: 1, ..Default::default() });
        if only.is_some() {
            match &r {
                Ok(p) => eprintln!("{}", serde_json::to_string_pretty(&p).unwrap().lines().filter(|l| l.contains("\"kind\"") || l.contains("\"label\"") || l.contains("\"item\"")).collect::<Vec<_>>().join("\n")),
                Err(e) => eprintln!("{e}"),
            }
            let mut rs2 = rs.clone();
            let _ = &mut rs2;
        }
        eprintln!("{:>7.2}s {b}: {}", t.elapsed().as_secs_f32(), match &r { Ok(p) => format!("ok {}x{} {} floors", p.width, p.depth, p.floors), Err(e) => e.chars().take(250).collect() });
    }
}

/// Prints how many households each sample place houses (ARCH_DEBUG=1 for plot counters).
#[test]
#[ignore]
fn probe_housing() {
    let valley = Valley { seed: 5, relief: 40.0 };
    let flat = Flat { h: 60.0, water: 40.0 };
    let cases = [
        ("medieval", "western_europe", "affluent", "town", 2500),
        ("medieval", "western_europe", "working", "town", 0),
        ("medieval", "east_asia", "poor", "village", 0),
        ("ancient", "mediterranean", "middle", "town", 0),
        ("industrial", "western_europe", "working", "town", 0),
        ("modern", "north_america", "middle", "town", 8000),
        ("modern", "north_america", "middle", "suburb", 0),
        ("modern", "south_asia", "poor", "informal_settlement", 0),
        ("modern", "middle_east", "middle", "city", 0),
        ("near_future", "east_asia", "affluent", "city", 0),
    ];
    let only = std::env::var("ONLY").unwrap_or_default();
    for (e, r, w, s, pop) in cases {
        if !only.is_empty() && !format!("{e}/{r}/{w}/{s}").contains(&only) {
            continue;
        }
        let t0 = std::time::Instant::now();
        let rs = lib().resolve(&profile(e, r, w, s)).unwrap();
        for (gname, g) in [("valley", &valley as &dyn Ground), ("flat", &flat as &dyn Ground)] {
            let plan = generate(g, &rs, &Options { population: if pop > 0 { Some(pop) } else { None }, seed: 7, find_site: true, ..Default::default() });
            println!("{e}/{r}/{w}/{s} [{gname}] pop {} radius {:.0}: housed {}/{} households in {} buildings, {} plots, {:.1}s", plan.population, plan.radius_m, plan.housed_households, plan.households, plan.buildings.len(), plan.plots.len(), t0.elapsed().as_secs_f32());
            if std::env::var_os("ARCH_DEBUG").is_some() {
                let mut by: std::collections::BTreeMap<String, (u32, u32)> = Default::default();
                for b in plan.buildings.iter().filter(|b| b.households > 0) {
                    let e = by.entry(format!("{}/{}", b.building, b.tier)).or_default();
                    e.0 += 1;
                    e.1 += b.households;
                }
                println!("  homes (buildings, households): {by:?}\n  notes: {:?}", plan.notes);
            }
        }
    }
}

// ------------------------------------------------------------------ cities, jobs and distance tiers

/// Land sloping gently down to a sea east of x = 1500.
struct Coast;
impl Ground for Coast {
    fn height(&self, x: f32, _z: f32) -> f32 {
        70.0 - x * 0.02
    }
    fn water_level(&self) -> f32 {
        40.0
    }
}

#[test]
fn district_layout_has_no_overlaps() {
    let items: Vec<(String, f32, bool)> = vec![
        ("core".into(), 450.0, false),
        ("inner".into(), 500.0, false),
        ("inner".into(), 420.0, false),
        ("water".into(), 300.0, true),
        ("outer".into(), 350.0, false),
        ("inner".into(), 380.0, false),
        ("edge".into(), 600.0, false),
        ("edge".into(), 1200.0, false),
    ];
    for g in [&Flat { h: 60.0, water: 40.0 } as &dyn Ground, &Coast as &dyn Ground] {
        let c = city::layout(g, Vec2::ZERO, &items, &[], 3);
        let again = city::layout(g, Vec2::ZERO, &items, &[], 3);
        assert_eq!(c, again, "layout is deterministic");
        for i in 0..items.len() {
            for j in i + 1..items.len() {
                let d = c[i].distance(c[j]);
                assert!(d + 0.01 >= items[i].1 + items[j].1 + city::DISTRICT_GAP_M, "districts {i} and {j} overlap: {d} < {} + {}", items[i].1, items[j].1);
            }
        }
        // edge districts lie outside everything placed before them
        let core_extent = c[0].length() + items[0].1;
        assert!(c[6].length() > core_extent, "edge district inside the core");
    }
}

#[test]
fn jobs_estimates() {
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "city")).unwrap();
    assert_eq!(rs.jobs.estimate("suburban_house", "residential", "residential", 300.0), 0);
    let office = rs.jobs.estimate("office_block", "commercial", "business", 6000.0);
    assert!(office >= 200, "office of 6000 m2 has {office} jobs");
    assert!(rs.jobs.estimate("warehouse", "industrial", "storage", 3000.0) > 0);
    assert_eq!(rs.jobs.estimate("city_park", "leisure", "none", 9000.0), 6);
    // a plain settlement: no district, homes without jobs, workplaces with them
    let plan = generate(&Flat { h: 60.0, water: 40.0 }, &rs, &Options { population: Some(20000), seed: 2, ..Default::default() });
    assert!(plan.buildings.iter().all(|b| b.district.is_empty()));
    assert!(plan.buildings.iter().filter(|b| b.category == "residential").all(|b| b.jobs == 0));
    assert!(plan.buildings.iter().any(|b| b.jobs > 0), "a town of 20000 has workplaces");
}

#[test]
fn city_has_every_district_kind() {
    let mut reqs = city::requests(&Value::Null, true).unwrap();
    // (by water it asks for a port too, which the tool builds as a site and not as a district)
    assert!(reqs.iter().any(|r| r.kind == "port"));
    reqs.retain(|r| r.kind != "port");
    let kinds: Vec<&str> = reqs.iter().map(|r| r.kind.as_str()).collect();
    for k in city::kinds() {
        assert!(kinds.contains(&k.as_str()), "default city lacks {k}");
    }
    let base = profile("modern", "north_america", "middle", "city");
    let t = std::time::Instant::now();
    let plan = city::plan_city(&Coast, &base, &reqs, &city::CityOptions { centre: Vec2::ZERO, seed: 5, population_scale: 0.5, max_buildings: 1500, essentials_only: true, taken: vec![], older: vec![] }).unwrap();
    eprintln!("city planned in {:.1} s", t.elapsed().as_secs_f32());
    // a saved scene brings every plan back whole, also what the tools do not show
    for d in &plan.districts {
        let text = serde_json::to_string(&in_full(&d.plan).unwrap()).unwrap();
        let back: settlement::SettlementPlan = serde_json::from_str(&text).unwrap();
        // (`stats` is JSON already: its f64s may be read back one bit off)
        let all = |p: &settlement::SettlementPlan| in_full(&settlement::SettlementPlan { stats: Value::Null, ..p.clone() }).unwrap();
        let (was, is) = (all(&d.plan), all(&back));
        for (k, v) in was.as_object().unwrap() {
            assert!(is[k] == *v, "{}: '{k}' was read back as something else", d.name);
        }
        assert!(back.buildings.iter().zip(&d.plan.buildings).all(|(a, b)| a.obb.c == b.obb.c && a.year == b.year && a.sign_rgb == b.sign_rgb));
        assert!(serde_json::to_value(&d.plan).unwrap()["buildings"][0].get("obb").is_none(), "tools do not show it");
    }
    assert_eq!(plan.districts.len(), reqs.len());
    // every requested kind appears, with buildings, named on each of its sites
    for k in city::kinds() {
        let ds: Vec<&city::District> = plan.districts.iter().filter(|d| d.kind == k).collect();
        assert!(!ds.is_empty(), "no {k} district");
        for d in ds {
            eprintln!("{} ({}): {} buildings, {} jobs, {} households, {:?}", d.name, d.kind, d.plan.buildings.len(), d.plan.buildings.iter().map(|b| b.jobs).sum::<u32>(), d.plan.housed_households, city::district_summary(d)["buildings_by_type"]);
            eprintln!("   households {} radius {} notes {:?}", d.plan.households, d.plan.radius_m, d.plan.notes);
            assert!(!d.plan.buildings.is_empty(), "{} has no buildings", d.name);
            assert!(d.plan.buildings.iter().all(|b| b.district == d.name), "{}: sites carry the district name", d.name);
        }
    }
    // workplaces have jobs, homes have households, pure homes have no jobs
    let all: Vec<&settlement::Site> = plan.districts.iter().flat_map(|d| d.plan.buildings.iter()).collect();
    for b in &all {
        if b.category != "residential" {
            assert!(b.jobs > 0 || matches!(b.building.as_str(), "stone_circle" | "barrow"), "{} has no jobs", b.building);
        } else {
            assert_eq!(b.jobs, 0, "home {} has jobs", b.building);
        }
    }
    assert!(all.iter().any(|b| b.households > 0 && b.category == "residential"));
    assert!(all.iter().filter(|b| b.category == "residential").all(|b| b.households > 0), "every home houses a household");
    // each district's identity shows in its buildings
    let has = |kind: &str, types: &[&str]| plan.districts.iter().filter(|d| d.kind == kind).any(|d| d.plan.buildings.iter().any(|b| types.contains(&b.building.as_str())));
    assert!(has("downtown", &["office_tower", "office_block", "skyscraper"]), "downtown without offices");
    assert!(has("industrial", &["warehouse", "factory", "rail_yard", "data_center"]), "industrial without warehouses or factories");
    assert!(has("shopping", &["shop_house", "supermarket", "shopping_mall"]), "shopping without shops");
    assert!(has("parks", &["city_park", "sports_ground"]), "parks without parks");
    assert!(has("construction", &["construction_site"]), "no construction sites");
    assert!(has("airport", &["hangar", "airport_terminal", "regional_airport"]), "airport without hangars or terminal");
    // no building overlaps another, across districts
    let obbs: Vec<(usize, geom::Obb)> = plan.districts.iter().enumerate().flat_map(|(i, d)| d.plan.buildings.iter().map(move |b| (i, b.obb))).collect();
    for (a, (da, oa)) in obbs.iter().enumerate() {
        for (db, ob) in obbs.iter().skip(a + 1) {
            if da != db {
                assert!(!oa.overlaps(ob), "buildings of districts {da} and {db} overlap");
            }
        }
    }
    let n: usize = all.len() + plan.districts.iter().map(|d| d.plan.features.len()).sum::<usize>();
    eprintln!("city: {} districts, {} buildings, {} buildings+features, {} arterials", plan.districts.len(), all.len(), n, plan.arterials.len());
    assert!(!plan.arterials.is_empty());
}

/// Nothing stands on a road, no kerb runs across the lanes of another road and no road is laid along another, in whole
/// cities of several periods, also where older towns stand in their way.
#[test]
fn cities_have_no_road_clashes() {
    let ground = Flat { h: 60.0, water: 40.0 };
    for (era, region, seed, town) in [("modern", "north_america", 1, true), ("modern", "western_europe", 5, false), ("industrial", "western_europe", 7, false), ("ancient", "mediterranean", 10, false)] {
        let base = profile(era, region, "middle", "city");
        let mut reqs = city::requests(&Value::Null, false).unwrap();
        reqs.retain(|r| !matches!(r.kind.as_str(), "port" | "airport" | "industrial"));
        // an older town where a district would go: the city keeps off it and joins its streets
        let old = town.then(|| {
            let rs = lib().resolve(&profile("medieval", "western_europe", "middle", "town")).unwrap();
            std::sync::Arc::new(generate(&ground, &rs, &Options { centre: Vec2::new(1500.0, 200.0), seed: 3, population: Some(1500), ..Default::default() }))
        });
        let older: Vec<city::Older> = old.iter().map(|p| city::Older { name: "old_town".into(), centre: Vec2::from(p.centre), radius: city::whole_radius(p), plan: p.clone() }).collect();
        let taken = older.iter().map(|t| (t.centre, t.radius)).collect();
        let plan = city::plan_city(&ground, &base, &reqs, &city::CityOptions { centre: Vec2::ZERO, seed, population_scale: 0.35, max_buildings: 700, essentials_only: false, taken, older }).unwrap();
        let arterials = settlement::SettlementPlan { roads: plan.arterials.clone(), ..settlement::SettlementPlan::empty() };
        let mut all: Vec<(&str, &settlement::SettlementPlan)> = plan.districts.iter().map(|d| (d.name.as_str(), &d.plan)).collect();
        all.push(("arterials", &arterials));
        all.extend(old.iter().map(|p| ("old town", &**p)));
        let mut found = clash::find(&all);
        // (the kerbs of a town that stands already open when the city is built: `agent::join_up`)
        found.retain(|c| c.kind != "kerb_across_lanes" || !c.plans.iter().any(|p| p == "old town"));
        let kerbs: f32 = found.iter().filter(|c| c.kind == "kerb_across_lanes").map(|c| c.length_m).sum();
        assert!(found.iter().all(|c| c.kind == "kerb_across_lanes"), "{era} {region}: {found:?}");
        assert!(kerbs < 20.0, "{era} {region}: {kerbs} m of kerb across lanes: {found:?}");
        // bare ground between the big buildings of a modern city is laid out, and its car parks can be driven into
        if era == "modern" {
            assert!(plan.districts.iter().any(|d| d.plan.squares.iter().any(|s| s.kind.starts_with("pocket"))), "no pocket parks");
        }
    }
}

#[test]
fn clashes_are_found() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, a: Vec2, b: Vec2| router.build_line(id, "main", &[a, b], "test").unwrap();
    let plan = |roads: Vec<roads::Road>| settlement::SettlementPlan { roads, ..settlement::SettlementPlan::empty() };
    let kinds = |a: &settlement::SettlementPlan, b: &settlement::SettlementPlan| {
        let mut k: Vec<&str> = clash::find(&[("a", a), ("b", b)]).iter().map(|c| c.kind).filter(|k| *k != "loose_end").collect();
        k.dedup();
        k
    };
    let a = plan(vec![road(0, Vec2::ZERO, Vec2::X * 300.0)]);
    assert_eq!(kinds(&a, &plan(vec![road(0, Vec2::new(0.0, 6.0), Vec2::new(300.0, 6.0))])), ["doubled_road", "kerb_across_lanes"]);
    assert!(kinds(&a, &plan(vec![road(0, Vec2::new(0.0, 60.0), Vec2::new(300.0, 60.0))])).is_empty());
    // roads of two plans that cross: kerbs in the way until the seam is opened
    let mut b = plan(vec![road(0, Vec2::new(150.0, -100.0), Vec2::new(150.0, 100.0))]);
    let mut a = a;
    assert_eq!(kinds(&a, &b), ["kerb_across_lanes"]);
    let changed = grading::seams(&mut [&mut a.roads[0], &mut b.roads[0]], &[0, 1], |_| false);
    assert_eq!(changed, [true, true]);
    assert!(kinds(&a, &b).is_empty());
    assert_eq!(grading::seams(&mut [&mut a.roads[0], &mut b.roads[0]], &[0, 1], |_| false), [false, false], "once is enough");
    // a house on the road
    let town = generate(&ground, &rs, &Options { population: Some(300), seed: 2, ..Default::default() });
    let mut house = town.buildings[0].clone();
    house.obb.c = Vec2::new(40.0, 4.0);
    b.buildings.push(house);
    assert_eq!(kinds(&a, &b), ["building_on_road"]);
}

/// Highways are laid after the towns: they lay on streets along their whole length, or crossed them at a flat angle.
#[test]
fn streets_make_way_for_highways() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, a: Vec2, b: Vec2| router.build_line(id, "street", &[a, b], "test").unwrap();
    let way = [road(9, Vec2::new(-300.0, 0.0), Vec2::new(300.0, 0.0))];
    let mut own = vec![
        road(0, Vec2::new(-100.0, -80.0), Vec2::new(-100.0, 4.0)),
        road(1, Vec2::new(-100.0, 4.0), Vec2::new(-20.0, 4.0)),
        road(2, Vec2::new(-20.0, 4.0), Vec2::new(-20.0, 90.0)),
        // (crosses at 14 degrees, and ends 40 m on)
        road(3, Vec2::new(40.0, 40.0), Vec2::new(240.0, -10.0)),
    ];
    assert_eq!(ends::make_way(&mut own, &way), [false, true, false, true]);
    assert!(own[1].points.is_empty());
    assert!((own[3].points.last().unwrap()[2]).abs() < 0.1, "it ends where the highway crosses");
    assert_eq!(ends::untangle(&mut own, &way, &[], &ground), [false, false, false, true]);
    let l = own[3].xz();
    let (p, out) = (l[l.len() - 1], (l[l.len() - 1] - l[l.len() - 2]).normalize());
    assert!(p.y.abs() < 0.1 && out.y.abs() > 0.8, "it comes to the highway from the side: {out}");
}

/// A country lane laid later ran through the turning place of a street, and a kerb stayed open where a highway had been.
#[test]
fn streets_fit_a_highway_that_is_laid_anew() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, a: Vec2, b: Vec2| router.build_line(id, "street", &[a, b], "test").unwrap();
    let mut own = vec![road(0, Vec2::ZERO, Vec2::X * 200.0)];
    ends::close(&mut own, &[], &[], &ground);
    assert!(own[0].finish[1].is_some());
    let lane = |x: f32| road(1, Vec2::new(x, -80.0), Vec2::new(x, 80.0));
    let to = own[0].points.last().unwrap()[0] - 14.0;
    ends::close(&mut own, &[lane(to)], &[], &ground);
    assert!(own[0].finish[1].is_none() && (own[0].points.last().unwrap()[0] - to).abs() < 0.1);
    let mut at = |x: f32| {
        let mut way = lane(x);
        grading::seams(&mut [&mut own[0], &mut way], &[0, usize::MAX], |_| false);
        own[0].mouths.iter().map(|m| (m.lo + m.hi) * 0.5 + own[0].points[0][0]).collect::<Vec<_>>()
    };
    for x in [60.0, 110.0] {
        let open = at(x);
        assert!(open.len() == 2 && open.iter().all(|m| (m - x).abs() < 1.0), "{x}: {open:?}");
    }
}

/// The lawn of a cemetery hung down a cliff.
#[test]
fn no_lawn_over_a_cliff() {
    let lawn = geom::Obb { c: Vec2::ZERO, half: Vec2::splat(42.0), angle: 0.4 };
    assert!(!settlement::over_a_cliff(|p| p.x * 0.14, &lawn));
    assert!(settlement::over_a_cliff(|p| if p.x > 20.0 { 9.0 } else { 0.0 }, &lawn));
}

/// A main road swerved by forty degrees over its last metres to meet the one it goes on as.
#[test]
fn a_swerve_before_a_joint_becomes_an_easy_bend() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, l: &[Vec2]| router.build_line(id, "street", l, "test").unwrap();
    let joint = Vec2::new(220.0, 14.0);
    let mut own = vec![road(0, &[Vec2::ZERO, Vec2::X * 202.0, joint]), road(1, &[joint, Vec2::new(400.0, 14.0)])];
    assert_eq!(ends::ease_jogs(&mut own, &[], &[], &ground), [true, false]);
    let l = own[0].xz();
    assert!(l[l.len() - 1].distance(joint) < 0.01);
    let sharpest = l.windows(3).map(|w| (w[1] - w[0]).normalize().dot((w[2] - w[1]).normalize())).fold(1.0, f32::min);
    assert!(sharpest > 0.95, "{sharpest}");
    assert_eq!(ends::ease_jogs(&mut own, &[], &[], &ground), [false, false]);
    // a road too short for a bend ends before the swerve, and the long one comes to it
    let joint = Vec2::new(24.0, 3.4);
    let mut own = vec![road(0, &[Vec2::ZERO, Vec2::X * 24.0]), road(1, &[joint, Vec2::new(300.0, -60.0)])];
    own[0].points.last_mut().unwrap()[2] = joint.y;
    assert_eq!(ends::ease_jogs(&mut own, &[], &[], &ground), [true, true]);
    let (a, b) = (own[0].xz(), own[1].xz());
    assert!(a[a.len() - 1].distance(b[0]) < 0.01);
    let l: Vec<Vec2> = a.iter().chain(&b[1..]).copied().collect();
    let sharpest = l.windows(3).map(|w| (w[1] - w[0]).normalize().dot((w[2] - w[1]).normalize())).fold(1.0, f32::min);
    assert!(sharpest > 0.95, "{sharpest}");
}

/// A tangle of ends some metres apart was three junctions in one, with kerbs across each other's lanes.
#[test]
fn ends_a_few_metres_apart_become_one_joint() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, a: Vec2, b: Vec2| router.build_line(id, "street", &[a, b], "test").unwrap();
    let mut own = vec![road(0, Vec2::ZERO, Vec2::X * 90.0), road(1, Vec2::new(-1.5, 0.0), Vec2::X * -90.0), road(2, Vec2::new(-1.0, 90.0), Vec2::new(-2.0, 2.0)), road(3, Vec2::new(0.0, -30.0), Vec2::new(0.0, -90.0))];
    assert_eq!(ends::gather(&mut own, &ground), [false, true, true, false]);
    assert!([own[1].points[0], *own[2].points.last().unwrap()].iter().all(|p| p[0].hypot(p[2]) < 0.01));
    assert_eq!(ends::gather(&mut own, &ground), [false; 4]);
}

/// A shopping street ran on over a cliff on a wall of concrete, to a piece of itself on the marsh below.
#[test]
fn a_street_ends_at_the_cliff() {
    struct Cliff;
    impl Ground for Cliff {
        fn height(&self, x: f32, _: f32) -> f32 {
            if x < 300.0 { 90.0 } else { 45.0 }
        }
        fn water_level(&self) -> f32 {
            0.0
        }
    }
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let flat = Flat { h: 90.0, water: 0.0 };
    let low = Flat { h: 45.0, water: 0.0 };
    let line = |g: &dyn Ground, a: f32, b: f32| roads::Router { g, rs: &rs, seed: 1 }.build_line(0, "street", &[Vec2::X * a, Vec2::X * b], "test").unwrap();
    let mut two = vec![line(&flat, 0.0, 370.0), line(&low, 370.0, 460.0)];
    two[0].reground(&Cliff);
    ends::close(&mut two, &[], &[], &Cliff);
    assert!(two[0].points.last().unwrap()[0] < 302.0 && two[0].length_m > 250.0);
    assert!(two[1].points.is_empty(), "nothing leads there");
}

/// Two roads to town met on the ramp of a low bridge, where kerbs do not open.
#[test]
fn a_joint_on_a_low_bridge_stands_on_a_bank() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |a: Vec2, b: Vec2| router.build_line(0, "street", &[a, b], "test").unwrap();
    let mut two = vec![road(Vec2::ZERO, Vec2::X * 200.0), road(Vec2::new(100.0, 90.0), Vec2::new(100.0, 0.0))];
    two[0].structures = vec![roads::Structure { kind: "bridge".into(), from_m: 95.0, to_m: 150.0, max_m: 4.0 }];
    assert_eq!(ends::bank_joints(&mut two), [true, false]);
    let kinds: Vec<_> = two[0].structures.iter().map(|s| (s.kind.as_str(), s.from_m, s.to_m)).collect();
    assert_eq!(kinds, [("fill", 95.0, 115.0), ("bridge", 115.0, 150.0)]);
}

/// Streets ended in a square of bare asphalt, also where another went on from there, and a wide road met a narrow one
/// with a step in its kerbs.
#[test]
fn roads_go_on_into_each_other_or_close() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, class: &str, a: Vec2, b: Vec2| router.build_line(id, class, &[a, b], "test").unwrap();
    let faults = |roads: &[roads::Road]| clash::find(&[("a", &settlement::SettlementPlan { roads: roads.to_vec(), ..settlement::SettlementPlan::empty() })]).iter().map(|c| c.kind).collect::<Vec<_>>();
    let wide = |mut r: roads::Road| { r.width_m += 7.0; r.lanes = 4; r };
    let mut two = vec![wide(road(0, "main", Vec2::ZERO, Vec2::X * 200.0)), road(1, "street", Vec2::X * 200.0, Vec2::X * 400.0)];
    assert_eq!(faults(&two), ["loose_end", "loose_end", "width_step"]);
    ends::close(&mut two, &[], &[], &ground);
    grading::join(&mut two.iter_mut().collect::<Vec<_>>());
    assert!(faults(&two).is_empty(), "{:?}", faults(&two));
    let len = |r: &roads::Road| geom::poly_len(&r.xz());
    let (a, b) = (two[0].shape(len(&two[0]), len(&two[0])), two[1].shape(0.0, len(&two[1])));
    assert_eq!((a.inner, a.walk), (b.inner, b.walk));
    // the turning places lie past the ends, and go when a street comes to them
    assert_eq!(two.iter().flat_map(|r| r.heads()).count(), 2);
    assert!(two[1].points.last().unwrap()[0] > 405.0);
    let end = Vec2::new(two[1].points.last().unwrap()[0], 0.0);
    two.push(road(2, "street", end, end + Vec2::X * 100.0));
    ends::close(&mut two, &[], &[], &ground);
    assert!(two[1].finish[1].is_none() && two[2].finish[1].is_some());
    // a street that has run past a crossing onto the next piece of itself stops at the crossing
    let mut past = vec![road(0, "street", Vec2::ZERO, Vec2::X * 109.0), road(1, "street", Vec2::new(100.0, -80.0), Vec2::new(100.0, 80.0)), road(2, "street", Vec2::X * 100.0, Vec2::X * 220.0)];
    ends::close(&mut past, &[], &[], &ground);
    assert_eq!(past[0].points.last().unwrap()[0], 100.0);
    assert!(past[2].points[0][0] == 100.0 && past[2].finish[0].is_none(), "{:?} {:?}", past[2].points[0], past[2].finish);
    // two pieces of a street that meet just past a crossing meet at it instead
    let mut late = vec![road(0, "street", Vec2::ZERO, Vec2::X * 109.0), road(1, "street", Vec2::new(100.0, -80.0), Vec2::new(100.0, 80.0)), road(2, "street", Vec2::X * 109.0, Vec2::X * 220.0)];
    ends::close(&mut late, &[], &[], &ground);
    assert_eq!((late[0].points.last().unwrap()[0], late[2].points[0][0]), (100.0, 100.0));
    // and two that lap over each other, one wider than the other, meet at one place, where the wide one has narrowed
    let mut lap = vec![wide(road(0, "main", Vec2::ZERO, Vec2::X * 208.6)), road(1, "street", Vec2::X * 200.0, Vec2::X * 400.0)];
    ends::close(&mut lap, &[], &[], &ground);
    grading::join(&mut lap.iter_mut().collect::<Vec<_>>());
    assert_eq!(lap[0].points.last().unwrap()[0], lap[1].points[0][0]);
    assert!(matches!(lap[0].finish[1], Some(ends::Finish::Taper { len, .. }) if len > 7.0) && faults(&lap).is_empty(), "{:?}", faults(&lap));
    // what a road opens its kerbs for stays where it is when the road grows at its start
    let mut long = vec![road(0, "street", Vec2::ZERO, Vec2::X * 200.0), road(1, "street", Vec2::X * 120.0, Vec2::new(120.0, 90.0))];
    grading::join(&mut long.iter_mut().collect::<Vec<_>>());
    ends::close(&mut long, &[], &[], &ground);
    assert!(long[0].points[0][0] < -5.0 && long[0].mouths.len() == 1);
    grading::seams(&mut long.iter_mut().collect::<Vec<_>>(), &[0, 0], |_| false);
    assert!(faults(&long).is_empty(), "{:?}", faults(&long));
    // a house too near for a turning place: the kerb is led round the end
    let mut one = vec![road(0, "street", Vec2::ZERO, Vec2::X * 100.0)];
    let house = |x: f32| geom::Obb { c: Vec2::new(x, 0.0), half: Vec2::splat(5.0), angle: 0.0 };
    ends::close(&mut one, &[], &[house(-6.0), house(106.0), house(94.0), house(6.0)], &ground);
    assert!(faults(&one).is_empty() && one[0].heads().all(|h| h.1 == one[0].inner()));
    // two streets that end facing each other are joined, a close is left alone
    for (role, n) in [("grid", 1), ("cul_de_sac", 0)] {
        let mut apart = vec![road(0, "street", Vec2::ZERO, Vec2::X * 100.0), road(1, "street", Vec2::new(180.0, 25.0), Vec2::new(300.0, 25.0))];
        apart.iter_mut().for_each(|r| r.role = role.into());
        assert_eq!(ends::link(&apart, &|_| &rs, &[], &ground, 1, 2).len(), n, "{role}");
        let wall = geom::Obb { c: Vec2::new(140.0, 10.0), half: Vec2::new(4.0, 60.0), angle: 0.0 };
        assert!(ends::link(&apart, &|_| &rs, &[wall], &ground, 1, 2).is_empty());
    }
}

/// Lamps, hydrants and bus stops stand beside every street, also where theirs meets another.
#[test]
fn nothing_stands_in_a_street() {
    for (wealth, kind, seed) in [("middle", "town", 3), ("affluent", "town", 8)] {
        let plan = generate(&Flat { h: 60.0, water: 40.0 }, &lib().resolve(&profile("modern", "north_america", wealth, kind)).unwrap(), &Options { population: Some(4000), seed, ..Default::default() });
        let kerb: Vec<_> = plan.features.iter().filter(|f| matches!(f.kind.as_str(), "street_light" | "hydrant" | "bus_stop")).collect();
        assert!(kerb.len() > 60, "{} lamps, hydrants and stops", kerb.len());
        let mut on_pavement = 0;
        for f in kerb {
            let p = Vec2::new(f.pos[0], f.pos[2]);
            for r in &plan.roads {
                let line = r.xz();
                let (d, s) = geom::dist_point_poly(p, &line);
                // (less where the street narrows, more round a turning place)
                let shape = r.shape(s, geom::poly_len(&line));
                let half = shape.inner + shape.walk;
                if f.kind == "hydrant" && r.drawn_sidewalk() > 0.0 && d < half {
                    // on its own street's pavement, not over the kerb
                    assert!(d > shape.inner + 0.2, "hydrant at {p}: {d} m from the middle of road {}", r.id);
                    on_pavement += 1;
                    continue;
                }
                assert!(d > half, "{} at {p} stands in road {} ({}), {d} m from its middle", f.kind, r.id, r.role);
            }
        }
        let hydrants = plan.features.iter().filter(|f| f.kind == "hydrant").count();
        assert!(hydrants > 5 && on_pavement == hydrants, "{on_pavement} of {hydrants} hydrants stand on a pavement");
    }
}

/// The road to an airport arrived eleven metres below its gate: the site had been levelled, the road followed the land.
#[test]
fn a_road_starts_level_with_the_gate_it_leaves() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let site = settlement::SettlementPlan { roads: vec![router.build_line(0, "main", &[Vec2::new(-120.0, 0.0), Vec2::ZERO], "test").unwrap()], ..settlement::SettlementPlan::empty() };
    for rise in [11.0f32, -8.0] {
        let mut way = router.build_line(0, "main", &[Vec2::ZERO, Vec2::X * 700.0], "exit").unwrap();
        for p in &mut way.points {
            p[1] -= rise;
        }
        let before = way.points.clone();
        let faults = |r: &roads::Road| clash::find(&[("site", &site), ("way", &settlement::SettlementPlan { roads: vec![r.clone()], ..settlement::SettlementPlan::empty() })]).iter().map(|c| c.kind).filter(|k| *k != "loose_end").collect::<Vec<_>>();
        assert_eq!(faults(&way), ["step_between_roads"]);
        grading::start_level(&mut way, site.roads[0].points.last().unwrap()[1]);
        assert!(faults(&way).is_empty(), "{:?}", faults(&way));
        assert!((way.points[0][1] - site.roads[0].points[0][1]).abs() < 0.05);
        assert!(way.steepest_pct <= way.max_grade_pct, "{} %", way.steepest_pct);
        assert_eq!(way.points.last(), before.last(), "the far end stays where it was");
    }
}

/// Roads of two plans that end on each other come level: the longer one gives way, once and exactly, also on a slope,
/// and it is done before its next junction.
#[test]
fn ends_of_two_plans_come_level() {
    let ground = Flat { h: 60.0, water: 40.0 };
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let router = roads::Router { g: &ground, rs: &rs, seed: 1 };
    let road = |id: usize, a: Vec2, b: Vec2| router.build_line(id, "main", &[a, b], "test").unwrap();
    let height = |r: &roads::Road, x: f32| r.points.iter().min_by(|a, b| (a[0] - x).abs().total_cmp(&(b[0] - x).abs())).unwrap()[1];
    for (step, at) in [(1.0f32, 90.0), (6.0, 200.0), (-6.0, 200.0)] {
        // a stub out of a gate, sloping a little; the way that goes on from it, with a side street
        let mut stub = road(0, Vec2::new(-60.0, 0.0), Vec2::ZERO);
        stub.points.iter_mut().for_each(|p| p[1] += step - p[0] * 0.02);
        let mut way = road(0, Vec2::ZERO, Vec2::X * 700.0);
        let mut side = road(1, Vec2::new(at, 0.0), Vec2::new(at, 200.0));
        let changed = grading::seams(&mut [&mut stub, &mut way, &mut side], &[0, 1, 1], |_| false);
        assert!(changed[1], "{changed:?}");
        assert!((way.points[0][1] - stub.points.last().unwrap()[1]).abs() < 0.03, "{} on {}", way.points[0][1], stub.points.last().unwrap()[1]);
        assert!((stub.points.last().unwrap()[1] - 60.0 - step).abs() < 0.5, "the stub stays");
        assert!((height(&way, at) - side.points[0][1]).abs() < 0.05, "{step}: the side street is still level");
        // a highway is drawn already: it stays as it is
        let mut fixed = road(0, Vec2::ZERO, Vec2::X * 700.0);
        let mut stub = road(0, Vec2::new(-160.0, 0.0), Vec2::ZERO);
        stub.points.iter_mut().for_each(|p| p[1] += step);
        let was = fixed.points.clone();
        grading::seams(&mut [&mut fixed, &mut stub], &[usize::MAX, 0], |_| false);
        assert_eq!(fixed.points, was);
        assert!((stub.points.last().unwrap()[1] - was[0][1]).abs() < 0.03);
    }
}

/// The land never comes through the floor of a building put on a slope with a knoll between the corners.
#[test]
fn a_lone_building_stands_on_level_ground() {
    struct Knoll;
    impl Ground for Knoll {
        fn height(&self, x: f32, z: f32) -> f32 {
            100.0 + x * 0.2 + 4.0 * (-(Vec2::new(x - 12.0, z - 9.0).length_squared()) / 40.0).exp()
        }
        fn water_level(&self) -> f32 {
            40.0
        }
    }
    let o = geom::Obb { c: Vec2::new(5.0, 3.0), half: Vec2::new(32.0, 20.0), angle: 0.6 };
    let (pad, top) = draw::building_pad(&Knoll, &o);
    assert!(top > 104.0, "{top}: the knoll is seen");
    assert!(pad.ya < top - 2.0 && pad.ya > 98.0);
    let land = sites::Shaped::new(&Knoll, &[], std::slice::from_ref(&pad));
    for i in -20..=20 {
        for j in -20..=20 {
            let p = o.to_world(o.half * Vec2::new(i as f32, j as f32) / 20.0);
            assert!((land.height(p.x, p.y) - pad.ya).abs() < 0.01, "{p}: {}", land.height(p.x, p.y));
        }
    }
}

/// Somewhere to draw that only remembers what was put there.
struct Bed(Vec<crate::scene::Entity>);

impl draw::Canvas for Bed {
    fn ground(&self, _: f32, _: f32) -> f32 {
        60.0
    }
    fn ground_fn(&self) -> Box<dyn Fn(f32, f32) -> f32 + Sync + '_> {
        Box::new(|_, _| 60.0)
    }
    fn water_level(&self) -> f32 {
        40.0
    }
    fn spawn(&mut self, e: crate::scene::Entity) -> u32 {
        self.0.push(e);
        self.0.len() as u32
    }
    fn has_mesh(&self, _: &str) -> bool {
        false
    }
    // (the recipes are enough: the meshes themselves are held to account in kit_building.rs)
    fn in_view(&self, _: glam::Vec3) -> bool {
        false
    }
    fn add_meshes(&mut self, _: Vec<(String, crate::treegen::Mesh)>) {}
    fn local_frame(&self, origin: glam::Vec3) -> Box<dyn Fn(glam::Vec3) -> glam::Vec3 + Send + Sync> {
        Box::new(move |p| p - origin)
    }
}

/// Entities that are nothing but a big plain block, cylinder or ball. Construction sites are allowed theirs (frames of
/// bare concrete), and so is what one bumps into inside a gatehouse.
fn blank_blocks(plan: &settlement::SettlementPlan) -> Vec<String> {
    let mut bed = Bed(vec![]);
    draw::draw_settlement(&mut bed, plan, "test", String::new(), 1_000_000, false);
    let tagged = |e: &crate::scene::Entity, t: &str| e.tags.iter().any(|x| x == t);
    let mut bad: Vec<String> = bed.0.iter()
        .filter(|e| matches!(e.mesh.as_str(), "cube" | "cylinder" | "sphere" | "cone"))
        .filter(|e| tagged(e, "building") || tagged(e, "landmark") || e.scale.iter().filter(|&&s| s > 3.4).count() == 3)
        .filter(|e| !tagged(e, "gatehouse") && e.data["building"] != "construction_site")
        .map(|e| format!("{} {:?} {:?} m, {}", e.mesh, e.tags, e.scale, e.data))
        .collect();
    // and nothing was left out
    let drawn: std::collections::HashSet<u64> = bed.0.iter().filter_map(|e| e.data["site"].as_u64()).collect();
    bad.extend(plan.buildings.iter().filter(|b| !drawn.contains(&(b.id as u64))).map(|b| format!("{} {} is not drawn at all", b.building, b.id)));
    bad
}

/// A parking garage stood by the first avenue of a city as a plain white block, because the drawing fell back to a cube
/// for buildings it had no model for.
#[test]
fn no_building_is_a_blank_block() {
    let g = Flat { h: 60.0, water: 40.0 };
    let mut bad = vec![];
    // every type of building there is, on a plot of its own
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let town = generate(&g, &rs, &Options { population: Some(800), seed: 4, ..Default::default() });
    let all: Value = serde_json::from_str(include_str!("../../rules/architect/buildings.json")).unwrap();
    let mut one = settlement::SettlementPlan::empty();
    for (i, (key, t)) in all["buildings"].as_object().unwrap().iter().enumerate() {
        let mut b = town.buildings[0].clone();
        (b.id, b.building, b.form) = (i as _, key.clone(), t["form"].as_str().unwrap_or_default().into());
        b.category = t["category"].as_str().unwrap_or_default().into();
        b.size = [40.0, 34.0];
        b.obb = geom::Obb { c: Vec2::new(i as f32 * 100.0, 0.0), half: Vec2::from(b.size) * 0.5, angle: 0.0 };
        b.angle_deg = 0.0;
        b.centre = b.obb.c.into();
        one.buildings.push(b);
    }
    assert!(one.buildings.len() > 100);
    bad.extend(blank_blocks(&one));
    // whole towns and a city of every district, with all that stands in their streets
    for (era, region, size) in [("ancient", "mediterranean", "town"), ("medieval", "western_europe", "town"), ("industrial", "north_america", "town"), ("far_future", "east_asia", "town")] {
        let rs = lib().resolve(&profile(era, region, "middle", size)).unwrap();
        bad.extend(blank_blocks(&generate(&g, &rs, &Options { seed: 6, ..Default::default() })));
    }
    let mut reqs = city::requests(&Value::Null, false).unwrap();
    reqs.retain(|r| r.kind != "port");
    let base = profile("modern", "north_america", "middle", "city");
    let plan = city::plan_city(&g, &base, &reqs, &city::CityOptions { centre: Vec2::ZERO, seed: 5, population_scale: 0.4, max_buildings: 900, essentials_only: false, taken: vec![], older: vec![] }).unwrap();
    for d in &plan.districts {
        bad.extend(blank_blocks(&d.plan));
    }
    assert!(bad.is_empty(), "{} blank blocks:\n{}", bad.len(), bad[..bad.len().min(20)].join("\n"));
}

/// Streets of a centre in the age of cars: kerb parking on both sides, pavements to walk on, room between the fronts.
#[test]
fn city_centre_streets_have_room_for_parking() {
    let bays = |era: &str, kind: &str, class: &str| {
        let base = profile(era, "north_america", "middle", "city");
        let reqs = city::requests(&json!({"districts": [kind]}), false).unwrap();
        let (rs, _) = city::district_rules(&base, &reqs[0]).unwrap().unwrap();
        let c = &rs.roads.classes[class];
        let road = super::roads::Road { class: class.into(), lanes: c.lanes, width_m: c.total_width(), sidewalk_m: c.sidewalk_m, design_speed_kmh: c.design_speed_kmh, ..Default::default() };
        let p = crate::roadnet::class::from_architect(&road, "x").profile(true);
        (p.lanes(), p.lane_w, p.parking_w[0].min(p.parking_w[1]) >= 2.0, c.sidewalk_m >= 3.0, c.total_width())
    };
    assert!(matches!(bays("modern", "downtown", "main"), (4, 3.5, true, true, 26.0..30.0)), "{:?}", bays("modern", "downtown", "main"));
    for (kind, class) in [("downtown", "street"), ("shopping", "main"), ("shopping", "street")] {
        assert!(matches!(bays("modern", kind, class), (2, _, true, true, 16.0..22.0)), "{kind} {class}: {:?}", bays("modern", kind, class));
    }
    assert!(matches!(bays("modern", "residential", "main"), (2, _, false, _, 11.0..14.0)), "homes do not stand along four lanes: {:?}", bays("modern", "residential", "main"));
    assert!(!bays("industrial", "downtown", "street").2, "nobody parks a car in 1890");
}

#[test]
fn older_eras_get_fitting_districts() {
    let base = profile("medieval", "western_europe", "middle", "city");
    let reqs = city::requests(&json!({"districts": ["downtown", "industrial", "airport"]}), false).unwrap();
    let (rs, _) = city::district_rules(&base, &reqs[0]).unwrap().unwrap();
    assert!(!rs.district.workplaces.contains_key("office_tower"), "medieval downtown has no office towers");
    assert!(rs.district.workplaces.contains_key("guildhall"));
    assert!(city::district_rules(&base, &reqs[2]).unwrap().is_none(), "no airport in the middle ages");
    assert!(city::requests(&json!({"districts": [{"kind": "dowtown"}]}), false).unwrap_err().contains("downtown"));
}

#[test]
fn distance_tiers_pick_the_right_representation() {
    let s = lod::LodSettings::default();
    assert_eq!(lod::tier_for(3.0, &s), lod::Tier::Inside);
    assert_eq!(lod::tier_for(60.0, &s), lod::Tier::Near);
    assert_eq!(lod::tier_for(300.0, &s), lod::Tier::Facade);
    assert_eq!(lod::tier_for(1500.0, &s), lod::Tier::Exterior);
    assert_eq!(lod::tier_for(5000.0, &s), lod::Tier::Cluster);
    let custom = lod::LodSettings { near_m: 50.0, facade_m: 200.0, cluster_m: 800.0, ..Default::default() };
    assert_eq!(lod::tier_for(60.0, &custom), lod::Tier::Facade);
    assert_eq!(lod::tier_for(900.0, &custom), lod::Tier::Cluster);
}

#[test]
fn interior_stream_budget_is_respected() {
    let s = lod::LodSettings { max_interiors: 3, ..Default::default() };
    let cands: Vec<(u32, f32)> = vec![(1, 90.0), (2, 10.0), (3, 150.0), (4, 40.0), (5, 70.0), (6, 99.0)];
    let picked = lod::pick_interiors(&cands, &s);
    assert_eq!(picked, vec![2, 4, 5], "the three nearest within near_m");
    let none = lod::pick_interiors(&cands, &lod::LodSettings { max_interiors: 0, ..Default::default() });
    assert!(none.is_empty());
    let far: Vec<(u32, f32)> = vec![(1, 120.0), (2, 400.0)];
    assert!(lod::pick_interiors(&far, &s).is_empty(), "nothing beyond near_m");
    // the merged proxy is one box per building
    let boxes: Vec<_> = (0..4)
        .map(|i| lod::ProxyBox { centre: glam::Vec3::new(0.0, 5.0, 0.0), size: glam::Vec3::new(10.0, 10.0, 8.0), yaw_deg: 30.0, wall: [0.5; 3], roof: [0.4; 3], pitch_m: i as f32, tower: None, windows: (i % 2 == 1).then_some((3.0, kit::far_windows(kit::FAR_PUNCHED, 1))) })
        .collect();
    let m = lod::proxy_mesh(glam::Vec3::ZERO, &boxes);
    assert!(m.vertices.len() >= 4 * 20 && !m.indices.is_empty());
}

#[test]
fn rough_roads_limit_grade_and_vertical_curvature_through_junctions() {
    struct Rough;
    impl Ground for Rough {
        fn height(&self, x: f32, z: f32) -> f32 {
            80.0 + 0.025 * x + 7.0 * (x / 47.0).sin() + 2.5 * (x / 3.0).cos() + 3.0 * (z / 5.0).sin()
        }
        fn water_level(&self) -> f32 {
            0.0
        }
    }
    let mut rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    for al in rs.roads.alignments.values_mut() {
        al.max_cut_m = 50.0;
        al.max_fill_m = 50.0;
    }
    let router = roads::Router { g: &Rough, rs: &rs, seed: 3 };
    let make = |class, a, b| router.build(0, class, &[a, b], "test").unwrap();
    let check = |r: &roads::Road, limit: f32, curvature: f32| {
        let pts = r.xz();
        let mut prev = None;
        let mut peak = 0.0f32;
        let mut change = 0.0f32;
        for (w, p) in r.points.windows(2).zip(pts.windows(2)) {
            let ds = p[0].distance(p[1]);
            let grade = (w[1][1] - w[0][1]) / ds;
            peak = peak.max(grade.abs());
            if let Some((last, run)) = prev {
                let delta: f32 = grade - last;
                change = change.max(delta.abs() * 2.0 / (run + ds));
            }
            prev = Some((grade, ds));
        }
        eprintln!("{} peak grade {:.4}%, peak change {:.6}/m", r.class, peak * 100.0, change);
        assert!(peak <= limit + 1e-5 && change <= curvature + 1e-5);
        assert!((r.steepest_pct - peak * 100.0).abs() <= 0.006);
        assert!(r.structures.iter().any(|s| s.kind == "cut"));
        assert!(r.structures.iter().any(|s| s.kind == "fill"));
    };
    let mut street = make("street", Vec2::new(-193.0, 0.0), Vec2::new(294.5, 0.0));
    let mut highway = make("highway", Vec2::new(-320.0, -115.0), Vec2::new(280.0, 195.0));
    let mut tee = make("street", Vec2::new(120.0, 0.0), Vec2::new(120.0, -150.0));
    check(&street, 0.08, 0.005);
    check(&highway, 0.06, 0.06 / 36.0);
    grading::join(&mut [&mut street, &mut highway, &mut tee]);
    check(&street, 0.08, 0.005);
    check(&highway, 0.06, 0.06 / 36.0);
    let at = |r: &roads::Road, p: Vec2| {
        let (_, s) = geom::dist_point_poly(p, &r.xz());
        let d = grading::stations(&r.xz());
        let i = d.partition_point(|&x| x < s);
        assert_eq!(r.points[i][1], r.points[i - 1][1]);
        r.points[i][1]
    };
    let x = Vec2::new(-320.0 + 600.0 * 115.0 / 310.0, 0.0);
    assert_eq!(at(&street, x), at(&highway, x));
    assert_eq!(at(&street, Vec2::new(120.0, 0.0)), tee.points[0][1]);
}

#[test]
fn straight_survey_roads_have_finite_profiles_on_both_axes() {
    let mut rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    rs.roads.classes.get_mut("street").unwrap().alignment = "section_line".into();
    let g = Flat { h: 90.0, water: 40.0 };
    let router = roads::Router { g: &g, rs: &rs, seed: 3 };
    for end in [Vec2::X * 305.0, Vec2::Y * 305.0] {
        let r = router.road(0, "street", Vec2::ZERO, end, &roads::CostField::default(), "test").unwrap();
        assert_eq!(r.length_m, 305.0);
        assert!(r.bends.is_empty());
        assert!(r.points.len() > 75);
        assert!(r.points.iter().all(|p| p[1] == 90.0 && p.iter().all(|v| v.is_finite())));
    }
}

/// The houses of a town have rooms: their inside can be planned in the footprint the street plan gave them.
#[test]
fn the_buildings_of_a_town_have_an_inside() {
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "town")).unwrap();
    let plan = generate(&Flat { h: 60.0, water: 40.0 }, &rs, &Options { population: Some(2500), seed: 4, max_buildings: 400, ..Default::default() });
    let (mut n, mut fails) = (0, vec![]);
    for b in plan.buildings.iter().step_by(4) {
        n += 1;
        let inp = Input { building: b.building.clone(), width: Some(b.size[0]), depth: Some(b.size[1]), floors: Some(b.floors), tier: b.tier.clone(), seed: b.seed, trade: b.trade.clone() };
        if let Err(e) = plan_building(&rs, &inp) {
            fails.push(e);
        }
    }
    assert!(n > 40 && fails.len() * 10 <= n, "{} of {n} have no rooms: {}", fails.len(), fails.join("; "));
}

const PUBLIC: [&str; 16] = ["police_station", "fire_station", "hospital", "clinic", "school", "library", "courthouse", "town_hall", "post_office", "museum", "prison", "water_treatment", "sewage_works", "power_station", "stadium", "arena"];

fn public_building(rs: &RuleSet, building: &str, seed: u64) -> floorplan::BuildingPlan {
    let p = plan_building(rs, &Input { building: building.into(), width: None, depth: None, floors: None, tier: "middle".into(), seed, ..Default::default() }).unwrap_or_else(|e| panic!("{building} in {}: {e}", rs.year));
    let rep = validate::building(&p, rs);
    assert!(rep.errors.is_empty(), "{building} in {}: {}", rs.year, rep.errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("; "));
    p
}

/// Every public building has its departments, a name and a sound plan, in every period that has such buildings.
#[test]
fn public_buildings_are_planned_by_department_in_every_period() {
    use rayon::prelude::*;
    let jobs: Vec<(i32, &str)> = [1780, 1890, 1955, 2024, 2090].into_iter().flat_map(|y| PUBLIC.map(|b| (y, b))).collect();
    jobs.par_iter().for_each(|(year, b)| {
        let rs = lib().resolve(&Profile { year: *year, technology: epoch::tech_of(*year), ..profile(&epoch::era_of(*year), "western_europe", "middle", "city") }).unwrap();
        let p = public_building(&rs, b, 5);
        assert_eq!(p.plan, "civic", "{b} in {year} used the plain planner");
        assert!(!p.name.is_empty());
        let rooms = || p.levels.iter().flat_map(|l| &l.rooms);
        let depts: std::collections::BTreeSet<&str> = rooms().map(|r| r.dept.as_str()).filter(|d| !d.is_empty()).collect();
        assert!(depts.len() >= 2, "{b} in {year} has {depts:?}");
        assert!(rooms().any(|r| r.zone == "staff"), "{b} in {year} has no staff side");
    });
}

/// Nothing is there before it was invented, and the same kind of building is not the same building twice.
#[test]
fn public_buildings_keep_to_their_time_and_vary() {
    let at = |year: i32| lib().resolve(&Profile { year, technology: epoch::tech_of(year), ..profile(&epoch::era_of(year), "north_america", "middle", "city") }).unwrap();
    let items = |p: &floorplan::BuildingPlan| -> std::collections::BTreeSet<String> { p.levels.iter().flat_map(|l| l.items.iter().map(|i| i.kind.clone())).collect() };
    for b in ["police_station", "hospital", "library"] {
        for year in [1890, 1955] {
            let there = items(&public_building(&at(year), b, 3));
            for late in ["computer_desk", "server_rack", "ct_scanner", "metal_detector", "self_checkout", "vending_machine"] {
                assert!(!there.contains(late), "a {late} in a {b} of {year}");
            }
        }
        let rs = at(2024);
        let layouts: std::collections::BTreeSet<String> = (1..5).map(|s| public_building(&rs, b, s).levels[0].rooms.iter().map(|r| format!("{}{:.0?}", r.kind, r.rect)).collect()).collect();
        assert_eq!(layouts.len(), 4, "{b}: every seed its own plan");
    }
}

/// A city has its works, its prison and its courthouse, each with a name of the same town and room for what stands round it.
#[test]
fn a_city_has_its_public_works_and_names_them() {
    let rs = lib().resolve(&profile("industrial", "western_europe", "middle", "city")).unwrap();
    let mut plan = generate(&Valley { seed: 3, relief: 0.3 }, &rs, &Options { population: Some(30_000), seed: 3, max_buildings: 700, ..Default::default() });
    settlement::name_sites(&mut plan, &rs.region, rs.year, "Holt", 3, "city");
    let of = |b: &str| plan.buildings.iter().filter(|x| x.building == b).collect::<Vec<_>>();
    for b in ["courthouse", "hospital", "water_treatment", "town_hall"] {
        assert!(!of(b).is_empty(), "no {b}");
    }
    let named: Vec<&str> = plan.buildings.iter().filter(|b| civic::has(&b.building)).map(|b| b.name.as_str()).collect();
    assert!(named.iter().all(|n| !n.is_empty()) && named.iter().any(|n| n.contains("Holt")), "{named:?}");
    let once: std::collections::BTreeSet<&&str> = named.iter().collect();
    assert_eq!(once.len(), named.len(), "two buildings share a name: {named:?}");
    assert!(plan.buildings.iter().filter(|b| b.building == "terraced_house").all(|b| b.name.is_empty()));
    assert_eq!(plan.features.iter().filter(|f| f.kind == "filter_bed").count().min(1), 1, "the water works has its filter beds");
    // nothing is built on the tanks
    for f in plan.features.iter().filter(|f| grounds::KINDS.contains(&f.kind.as_str())) {
        assert!(!plan.buildings.iter().any(|b| b.obb.contains(Vec2::new(f.pos[0], f.pos[2]))), "a building stands on a {}", f.kind);
    }
    assert!(plan.buildings.iter().any(|b| b.building == "hospital" && lod::has_interior(b)), "a big hospital can be entered");
}

/// A Roman street of shops: a town house on every plot has rooms, and neighbours deal in different things.
#[test]
fn shops_have_trades_of_their_time() {
    let l = lib();
    for era in ["ancient", "medieval", "industrial", "modern", "far_future"] {
        let rs = l.resolve(&profile(era, "western_europe", "middle", "town")).unwrap();
        assert!(rs.trades.len() >= 4, "{era} has {} trades", rs.trades.len());
        for (k, t) in &rs.trades {
            let room = &rs.rooms[&trades::room_kind(k)];
            assert!(!room.furniture.is_empty(), "{k} has no furniture in {era}");
            for f in &t.furniture {
                for item in f.any.iter().chain((!f.item.is_empty()).then_some(&f.item)) {
                    assert!(rs.furniture.contains_key(item), "{k} asks for {item}, which there is none of");
                }
            }
        }
    }
    assert!(!l.resolve(&profile("ancient", "mediterranean", "middle", "town")).unwrap().trades.contains_key("electronics"));
    let rs = l.resolve(&profile("modern", "western_europe", "middle", "town")).unwrap();
    for (trade, want) in [("bookshop", "bookshelf"), ("bakery", "bread_rack"), ("barber", "barber_station")] {
        let p = plan_building(&rs, &Input { building: "shop_house".into(), width: Some(9.0), depth: Some(12.0), floors: Some(2), tier: "middle".into(), seed: 3, trade: trade.into() }).unwrap();
        let shop = p.levels[0].rooms.iter().find(|r| r.kind == trades::room_kind(trade)).unwrap_or_else(|| panic!("no {trade}"));
        assert!(shop.r.w() > 8.0, "the {trade} does not fill the front");
        assert!(p.levels[0].items.iter().any(|i| i.room == shop.id && i.item == want), "a {trade} without {want}");
        assert!(p.levels[0].doors.iter().any(|d| d.b == "outside" && d.a == shop.id));
    }
}

/// A wide hotel or office has its corridor along it, so no room is a tunnel, and the way in is in the middle of the front.
#[test]
fn wide_buildings_have_rooms_of_a_sensible_depth() {
    let rs = lib().resolve(&profile("modern", "north_america", "middle", "city")).unwrap();
    for (building, room) in [("hotel", "hotel_room"), ("office_block", "open_office"), ("motel", "hotel_room")] {
        for seed in 1..4 {
            let p = plan_building(&rs, &Input { building: building.into(), tier: "middle".into(), seed, ..Default::default() }).unwrap();
            let rooms: Vec<_> = p.levels.iter().flat_map(|l| &l.rooms).filter(|r| r.kind == room).collect();
            assert!(rooms.len() > 2, "{building} {seed}: {} of {room}", rooms.len());
            if p.width > p.depth * 1.1 {
                assert!(rooms.iter().all(|r| r.r.d() < p.depth * 0.5), "{building} {seed}: a room runs through the house");
                let door = p.levels[0].doors.iter().find(|d| d.b == "outside" && d.axis == geom::Axis::X && d.at == 0.0).unwrap();
                assert!((door.centre - p.width * 0.5).abs() < 0.1, "{building} {seed}: the front door is off the middle");
            }
        }
    }
}

/// A town is built of what its time and place had: no brick village in medieval England, no concrete blocks in old
/// Mali, no brick-red stone.
#[test]
fn walls_belong_to_their_time() {
    let g = Flat { h: 60.0, water: 40.0 };
    for region in lib().regions() {
        for era in ["prehistoric", "ancient", "medieval", "early_modern", "industrial"] {
            let p = profile(era, region, "middle", "village");
            let rs = lib().resolve(&p).unwrap();
            assert!(!rs.materials.walls.iter().any(|w| w.contains("concrete") || w == "glass"), "{era}/{region}: {:?}", rs.materials.walls);
            let plan = generate(&g, &rs, &Options { population: Some(300), seed: 7, ..Default::default() });
            for b in plan.buildings.iter().filter(|b| b.category == "residential") {
                if era == "medieval" && region == "western_europe" {
                    assert!(!matches!(b.wall_material.as_str(), "brick" | "render"), "{} of {}", b.building, b.wall_material);
                }
                if matches!(b.wall_material.as_str(), "stone" | "rubble" | "render" | "wattle_daub" | "timber_frame" | "adobe") {
                    assert!(super::settlement::colour_suits(&b.wall_material, b.color), "{era}/{region}: {} of {} in {:?}", b.building, b.wall_material, b.color);
                }
            }
        }
    }
}

/// Whoever comes in at the street door finds somebody to ask, however small the hall is, and somewhere to sit.
/// Wall cupboards hang over the worktops of a modern kitchen, clear of the cooker's hood and of windows.
#[test]
fn wall_cupboards_light_the_worktop() {
    use super::furniture::{lamps_on, FurnSpec};
    let spec = |era: &str, analog| FurnSpec { item: "wall_cabinets".into(), size: [1.5, 0.7, 0.34], era: era.into(), tier: "middle".into(), seed: 3, analog, ..Default::default() };
    let on = lamps_on(&spec("modern", false));
    assert!(on.len() == 1 && on[0].0.y < 0.0 && on[0].1 > 0.0, "{on:?}");
    assert!(lamps_on(&spec("modern", true)).is_empty());
}

#[test]
fn kitchens_have_wall_cupboards() {
    let rs = lib().resolve(&profile("modern", "western_europe", "middle", "town")).unwrap();
    let (mut kitchens, mut with) = (0, 0);
    for b in ["suburban_house", "terraced_house", "cottage", "apartment_block"].into_iter().filter(|b| rs.buildings.contains_key(*b)) {
        for seed in 1..9 {
            let Ok(p) = plan_building(&rs, &Input { building: b.into(), tier: "middle".into(), seed, ..Default::default() }) else { continue };
            for (l, r) in p.levels.iter().flat_map(|l| l.rooms.iter().map(move |r| (l, r))).filter(|(_, r)| matches!(r.kind.as_str(), "kitchen" | "kitchen_diner")) {
                let here: Vec<_> = l.items.iter().filter(|i| i.room == r.id).collect();
                let cups: Vec<_> = here.iter().filter(|i| i.item == "wall_cabinets").collect();
                kitchens += 1;
                with += !cups.is_empty() as i32;
                for c in cups {
                    let [x0, z0, x1, z1] = c.rect;
                    assert!(x0 > r.rect[0] - 0.01 && x1 < r.rect[2] + 0.01 && z0 > r.rect[1] - 0.01 && z1 < r.rect[3] + 0.01, "{b} {seed}: a cupboard sticks out of the room");
                    for s in here.iter().filter(|i| i.item == "stove") {
                        let (x, z) = ((s.rect[0] + s.rect[2]) * 0.5, (s.rect[1] + s.rect[3]) * 0.5);
                        assert!(x < x0 - 0.29 || x > x1 + 0.29 || z < z0 - 0.29 || z > z1 + 0.29, "{b} {seed}: a cupboard in the hood");
                    }
                }
            }
        }
    }
    println!("{with} of {kitchens} kitchens");
    assert!(with * 10 >= kitchens * 7, "only {with} of {kitchens} kitchens have wall cupboards");
}

#[test]
fn an_entrance_hall_has_its_desk_and_seats() {
    for year in [1890, 1955, 2024] {
        let rs = lib().resolve(&Profile { year, technology: epoch::tech_of(year), ..profile(&epoch::era_of(year), "western_europe", "middle", "city") }).unwrap();
        for b in ["clinic", "hospital", "police_station", "town_hall", "school", "library", "courthouse", "museum"] {
            for seed in 1..5 {
                let p = public_building(&rs, b, seed);
                let (l, r) = p.levels.iter().flat_map(|l| l.rooms.iter().map(move |r| (l, r))).find(|(_, r)| r.kind.ends_with("_lobby")).unwrap_or_else(|| panic!("{b} {seed} in {year} has no entrance hall"));
                let n = |k: &[&str]| l.items.iter().filter(|i| i.room == r.id && k.contains(&i.item.as_str())).count();
                assert!(n(&["public_counter", "issue_desk", "reception_point"]) > 0, "{b} {seed} in {year}: nobody to ask in the entrance hall");
                if ["clinic", "hospital"].contains(&b) {
                    assert!(n(&["beam_seats", "bench"]) > 0, "{b} {seed} in {year}: nowhere to sit");
                }
            }
        }
    }
}
