//! What a line promises: easy grades, wide bends, no road crossed on the level, trains that keep apart and stop where
//! the platforms are.

use super::timetable::Timetable;
use super::*;
use crate::architect::highways::graph::Place;
use crate::architect::highways::plan::{plan, Options};
use crate::architect::Profile;
use serde_json::json;

/// Rolling hills with a lake.
struct Hills;
impl Ground for Hills {
    fn height(&self, x: f32, z: f32) -> f32 {
        let hills = 45.0 * (x / 1100.0).sin() * (z / 950.0).cos() + 14.0 * (x / 330.0 + 1.0).cos() * (z / 290.0).sin() + 3.0 * (x / 90.0 + z / 120.0).sin();
        let lake = 90.0 * (-((x - 1700.0).powi(2) + (z - 400.0).powi(2)) / (380.0f32 * 380.0)).exp();
        100.0 + hills - lake
    }
    fn water_level(&self) -> f32 {
        40.0
    }
}

fn town(name: &str, x: f32, z: f32, people: f32) -> Place {
    Place { name: name.into(), pos: [x, z], population: people, radius_m: 160.0 + people.sqrt() * 2.0, ..Default::default() }
}

fn country(tech: f32, era: &str) -> (Laid, Vec<Way>, Vec<Town>, Kind) {
    let places = vec![town("a", 0.0, 0.0, 9000.0), town("b", 4300.0, 900.0, 6000.0), town("c", 600.0, 5200.0, 2500.0), town("d", -3600.0, 2300.0, 900.0)];
    let r = Rules::resolve(&Profile { era: era.into(), region: "western_europe".into(), ..Default::default() }, &json!({})).unwrap();
    let towns: Vec<Town> = places.iter().map(|p| Town { name: p.name.clone(), at: p.pos.into(), people: p.population, parts: vec![(p.pos.into(), p.radius_m)] }).collect();
    let roads = plan(&Hills, places, &r, &Options { seed: 3, ..Default::default() }, "western_europe").ways;
    let k = kind(tech);
    let l = lay(&Hills, &towns, &roads, &[], tech, &k, &r, 1).unwrap();
    (l, roads, towns, k)
}

fn check(tech: f32, era: &str) {
    let (l, roads, towns, k) = country(tech, era);
    println!("{era}: calls at {:?}, {} ways, notes {:?}", l.towns, l.ways.len(), l.notes);
    assert!(l.towns.len() >= 3, "only {} towns joined: {:?}", l.towns.len(), l.notes);
    assert_eq!(l.ways.len(), l.towns.len() * 2 - 1);
    let net = Network { ways: l.ways.clone(), ..Default::default() };
    let path = Path::of(&net);
    println!("  {:.1} km, bridges {:?}", path.length() / 1000.0, l.ways.iter().map(|w| w.bridges.iter().map(|b| (b[1] - b[0]).round()).collect::<Vec<_>>()).collect::<Vec<_>>());
    // one line without a gap or a kink
    for w in path.pts.windows(3) {
        let (a, b) = (w[1] - w[0], w[2] - w[1]);
        assert!(a.length() < 12.0, "a gap of {} m at {}", a.length(), w[0]);
        let g = (b.y / Vec2::new(b.x, b.z).length() * 100.0).abs();
        assert!(g < k.grade_pct * 1.5, "{g:.1} % at {}", w[1]);
        let turn = Vec2::new(a.x, a.z).angle_to(Vec2::new(b.x, b.z)).abs();
        let radius = (a.length() + b.length()) * 0.5 / turn.max(1e-6);
        assert!(radius > k.hairpin_m * 0.6, "a bend of {radius:.0} m at {}", w[1]);
    }
    // over or under every road, with room, and outside the towns
    let mut met = 0;
    for r in &roads {
        for q in r.points.windows(2) {
            let (c, d) = (Vec3::from(q[0]), Vec3::from(q[1]));
            for w in path.pts.windows(2) {
                if w[0].distance_squared(c) > 900.0 {
                    continue;
                }
                let xz = |v: Vec3| Vec2::new(v.x, v.z);
                if let Some((p, ..)) = geom::seg_intersect(xz(w[0]), xz(w[1]), xz(c), xz(d)) {
                    met += 1;
                    let y = |a: Vec3, b: Vec3| a.y + (b.y - a.y) * (p.distance(xz(a)) / xz(a).distance(xz(b)).max(1e-3));
                    let room = (y(w[0], w[1]) - y(c, d)).abs();
                    assert!(room > 4.4, "{room:.1} m between road {} and rails at {p}", r.name);
                }
            }
        }
    }
    println!("  {met} roads crossed");
    for t in &towns {
        let near = path.pts.iter().map(|p| t.parts[0].0.distance(Vec2::new(p.x, p.z)) - t.parts[0].1).fold(f32::MAX, f32::min);
        assert!(near > 0.0, "the line runs {:.0} m into {}", -near, t.name);
    }
}

/// The station of a city of many parts lies near its heart, not at the far end of its suburbs.
#[test]
fn a_city_has_its_station_near_its_heart() {
    let mut parts = vec![(Vec2::new(0.0, 0.0), 700.0)];
    // suburbs in a tail to the east
    parts.extend((1..8).map(|i| (Vec2::new(i as f32 * 1300.0, 200.0), 600.0)));
    let towns = [
        Town { name: "city".into(), at: Vec2::ZERO, people: 200_000.0, parts },
        Town { name: "east".into(), at: Vec2::new(14_000.0, 600.0), people: 5000.0, parts: vec![(Vec2::new(14_000.0, 600.0), 300.0)] },
    ];
    let r = Rules::resolve(&Profile { era: "modern".into(), region: "western_europe".into(), ..Default::default() }, &json!({})).unwrap();
    let l = lay(&Hills, &towns, &[], &[], 8.0, &kind(8.0), &r, 1).unwrap();
    let city = l.towns.iter().position(|t| *t == 0).unwrap();
    let d = l.halts[city].p.length();
    assert!(d < 3500.0, "the city's station is {d:.0} m from its heart");
}

#[test]
fn a_steam_railway_joins_the_towns() {
    check(5.6, "industrial");
}

#[test]
fn a_modern_railway_joins_the_towns() {
    check(8.0, "modern");
}

#[test]
fn trains_keep_their_timetable_and_apart() {
    let stops = [160.0, 4300.0, 9100.0, 15000.0].map(|s| Stop { s, ..Default::default() }).to_vec();
    for (tech, v, left) in [(5.6, 70.0, true), (8.5, 160.0, false)] {
        let r = Rail { stops: stops.clone(), speed_kmh: v, left, trains: 9, technology: tech, ..Default::default() };
        let t = Timetable::new(&r, tech < 6.2);
        assert!(t.trains >= 2);
        let mut seen = vec![0; stops.len()];
        let step = 0.5;
        let mut last: Vec<_> = (0..t.trains).map(|k| t.now(k, 0.0)).collect();
        for i in 1..(t.cycle / step) as usize + 10 {
            let now: Vec<_> = (0..t.trains).map(|k| t.now(k, i as f64 * step)).collect();
            for (a, b) in last.iter().zip(&now) {
                assert!((b.s - a.s).abs() <= (v as f64 / 3.6 + 0.01) * step, "a train jumped from {} to {}", a.s, b.s);
                assert!((b.v - a.v).abs() < 0.7 * step + 1e-6 || b.dir != a.dir, "a jolt at {}", b.s);
                assert!((t.side(b.s, b.dir) - t.side(a.s, a.dir)).abs() < 1.6, "a jump to the other track at {}", b.s);
            }
            for (k, a) in now.iter().enumerate() {
                if let Some(s) = a.at {
                    assert!((a.s - stops[s].s as f64).abs() < 0.01 && a.v == 0.0);
                    seen[s] += usize::from(k == 0);
                }
                for b in &now[k + 1..] {
                    let same = (t.side(a.s, a.dir) - t.side(b.s, b.dir)).abs() < 3.0;
                    assert!(!same || (a.s - b.s).abs() > 150.0, "two trains at {} and {}", a.s, b.s);
                }
            }
            last = now;
        }
        assert!(seen.iter().all(|n| *n > 60), "train 0 stood at {seen:?}");
    }
}

#[test]
fn a_train_is_as_long_as_its_carriages() {
    for tech in [5.6, 7.0, 8.5] {
        let u = trains::make_up(&Rail { technology: tech, ..Default::default() });
        let u: Vec<_> = u.into_iter().filter(|x| x.leaf.is_none()).collect();
        for w in u.windows(2) {
            assert!((w[0].at - w[1].at - (w[0].size[2] + w[1].size[2]) * 0.5).abs() < 0.01);
        }
        let long: f32 = u.iter().map(|x| x.size[2]).sum();
        assert!(long < PLATFORM * 2.0 - 10.0, "{long} m: longer than the platform");
        assert!((u[0].at + u[0].size[2] * 0.5 - long * 0.5).abs() < 0.01);
    }
}

#[test]
fn a_station_is_sound() {
    use crate::architect::sites::{self, SiteOptions};
    let (l, _, towns, _) = country(8.0, "modern");
    for (era, tech, year) in [("industrial", 5.6, 1890), ("modern", 8.2, 2005)] {
        let rs = crate::architect::Library::get().resolve(&Profile { era: era.into(), region: "western_europe".into(), technology: tech, year, ..Default::default() }).unwrap();
        for (i, h) in l.halts.iter().enumerate() {
            let t = &towns[l.towns[i]];
            let across = Vec2::new(-h.dir.y, h.dir.x);
            let side = if (t.at - h.p).dot(across) < 0.0 { -1.0 } else { 1.0 };
            let opt = SiteOptions { seed: i as u64, plan: "x".into(), population: t.people as u32, town: t.name.clone(), ..Default::default() };
            let p = station::plan(&Hills, &rs, &opt, h, side, 1.0, &Rail { technology: tech, ..Default::default() }, [i == 0, i + 1 == l.halts.len()]);
            let bad = sites::check(&p, &Hills);
            assert!(bad.is_empty(), "{era} {}: {bad:?}", t.name);
            assert_eq!(p.buildings.len(), 1);
            // nothing of the ground lies over the ballast
            let g = p.ground(&Hills);
            for i in -28..=28 {
                for off in [-3.4, 0.0, 3.4] {
                    let q = h.p + h.dir * (i as f32 * 5.0) + across * off;
                    let y = g.height(q.x, q.y);
                    assert!(y < h.y + 0.1, "the ground is {:.2} m over the bed at {q}", y - h.y);
                }
            }
            assert_eq!(p.facility.as_ref().unwrap().gates.len(), 1);
        }
    }
}

#[test]
fn people_can_walk_through_a_train_and_reach_its_doors() {
    use riding::{inside, Spot};
    for (tech, cars) in [(5.6, 4), (7.0, 4), (8.5, 5)] {
        let units = trains::make_up(&Rail { technology: tech, ..Default::default() });
        let room = inside(&units);
        let long: f32 = units.iter().filter(|u| u.carriage()).map(|u| u.size[2]).sum();
        assert!(room.walk.1 - room.walk.0 > long - 9.0 && room.walk.1 - room.walk.0 < long, "{tech}: {:?} of {long} m", room.walk);
        assert!(room.doors.len() >= cars * 2 && room.seats.len() > cars * 5, "{tech}: {} doors, {} rows", room.doors.len(), room.seats.len());
        for d in &room.doors {
            assert!(*d > room.walk.0 && *d < room.walk.1, "{tech}: the door at {d} is out of reach");
        }
        // from one end to the other, pushing to the side all the time
        let mut at = Spot { u: room.walk.0, x: 0.0, y: 1.0 };
        for i in 0..200_000 {
            if at.u >= room.walk.1 - 0.01 {
                break;
            }
            let last = at;
            at = room.step(at, 0.02, if i % 400 < 200 { 0.01 } else { -0.01 });
            assert!((at.u - last.u).abs() < 0.021 && (at.x - last.x).abs() < 0.031, "a jump from {last:?} to {at:?}");
            // never in a seat
            let sat = room.seats.iter().any(|s| (s.0 - at.u).abs() < 0.23 && at.x.abs() > 0.38);
            assert!(!sat, "{tech}: walks through the seat at {at:?}");
        }
        assert!(at.u >= room.walk.1 - 0.01, "{tech}: stuck at {at:?}");
    }
}

#[test]
fn a_units_doorways_are_closed_by_their_leaves() {
    use crate::architect::sitekit::{self, SiteItem};
    let units = trains::make_up(&Rail { technology: 8.5, ..Default::default() });
    let item = |u: &trains::Unit| SiteItem { kind: u.kind.clone(), size: u.size, colors: vec![[0.8; 3], [0.1, 0.2, 0.5]], text: String::new(), year: 2010, tech: 8.5, region: "western_europe".into(), seed: 0 };
    for car in units.iter().filter(|u| u.carriage()) {
        let leaves: Vec<_> = units.iter().filter(|u| u.leaf.is_some() && u.at == car.at).collect();
        assert_eq!(leaves.len(), 4);
        assert!(leaves.iter().all(|u| u.back == car.back));
        for u in leaves {
            let (side, way) = u.leaf.unwrap();
            let (lo, hi) = sitekit::build(&item(u)).bounds();
            // (the model's x runs to the left)
            assert!(lo.x * -side > 1.3 && hi.x * -side > 1.3 && hi.x.abs() < car.size[0] * 0.5 + 0.1, "{}: {lo} {hi}", u.kind);
            assert!(lo.y > 1.1 && hi.y < 3.3, "{}: {lo} {hi}", u.kind);
            let _ = way;
        }
    }
}

#[test]
fn people_can_walk_up_to_both_platforms() {
    use crate::architect::sitekit::SiteItem;
    let item = |kind: &str, size: [f32; 3]| SiteItem { kind: kind.into(), size, colors: vec![[0.8; 3]], text: String::new(), year: 2010, tech: 8.0, region: "western_europe".into(), seed: 0 };
    // the highest top under a point that a walker with feet at `y` gets onto (a step of 0.45 m)
    let climb = |boxes: &[(Vec3, Vec3)], x: f32, z: f32, y: f32| {
        let top = boxes.iter().filter(|(c, h)| (c.x - x).abs() <= h.x && (c.z - z).abs() <= h.z).map(|(c, h)| c.y + h.y).filter(|t| *t < y + 1.9 && *t > y - 1.0).fold(f32::MIN, f32::max);
        assert!(top < y + 0.30, "a wall at {x} {z}: {top} from {y}");
        top.max(0.0)
    };
    // up the ramp at either end of a platform
    let (w, top) = (super::PLATFORM * 2.0, station::TOP);
    let ramp = station::solids(&item("platform", [w, top, 4.0])).unwrap();
    for q in [-1.0f32, 1.0] {
        let mut y = 0.0;
        for i in 0..=120 {
            y = climb(&ramp, q * (w * 0.5 + 0.5 - i as f32 * 0.1), 0.0, y);
        }
        assert!((y - top).abs() < 0.01, "ends at {y}, not {top}");
    }
    // up the stairs of the bridge, across, and down again
    let s = [16.0, 6.9, 13.0];
    let bridge = station::solids(&item("footbridge", s)).unwrap();
    let deck = s[1] - 1.25;
    let x = s[0] * 0.5 - 1.0;
    let mut y = 0.0;
    for i in 0..=230 {
        y = climb(&bridge, x, s[2] * 0.5 - i as f32 * 0.05, y);
    }
    assert!((y - deck).abs() < 0.01, "ends at {y}, not {deck}");
    for i in 0..=140 {
        y = climb(&bridge, x - i as f32 * 0.1, -s[2] * 0.5 + 1.0, y);
    }
    for i in 0..=230 {
        y = climb(&bridge, -x, -s[2] * 0.5 + 1.0 + i as f32 * 0.05, y);
    }
    assert!(y < 0.2, "ends at {y}");
}
