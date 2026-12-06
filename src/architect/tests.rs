//! The rule sets promise "right first time". These tests hold them to it:
//! every combination resolves, every building type plans and validates in
//! every era, and settlements on varied ground come out with no rule broken.

use super::floorplan::{plan_building, Input};
use super::settlement::{generate, Options};
use super::terrain::{Flat, Ground, Valley};
use super::*;
use glam::Vec2;

fn lib() -> &'static Library {
    Library::get()
}

fn profile(era: &str, region: &str, wealth: &str, settlement: &str) -> Profile {
    Profile { era: era.into(), region: region.into(), wealth: wealth.into(), settlement: settlement.into(), overrides: Value::Null }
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
    let plan = generate(g, &rs, &Options { centre: Vec2::new(0.0, 0.0), population: pop, seed, find_site: true, max_buildings: 400, essentials_only: false });
    let cache = terrain::HeightCache::new(g, Vec2::from(plan.centre), plan.radius_m * 2.0 + 4500.0, 10.0);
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
