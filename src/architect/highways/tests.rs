//! The planner's promises, checked over whole networks: what a driver, a car and a surveyor would find.

use super::graph::{Exit, Place};
use super::plan::{plan, Meets, Network, Options};
use super::{align, draw, dress, globe, graph, interpret, Rules};
use crate::architect::terrain::{Flat, Ground};
use crate::architect::{geom, Profile};
use crate::engine::StampDef;
use glam::{DVec3, Vec2};
use serde_json::json;
use std::collections::HashMap;

/// Rolling hills with a lake.
struct Hills;
impl Ground for Hills {
    fn height(&self, x: f32, z: f32) -> f32 {
        let hills = 70.0 * (x / 900.0).sin() * (z / 750.0).cos() + 28.0 * (x / 330.0 + 1.0).cos() * (z / 290.0).sin() + 6.0 * (x / 90.0 + z / 120.0).sin();
        let lake = 70.0 * (-((x - 1500.0).powi(2) + (z - 200.0).powi(2)) / (420.0f32 * 420.0)).exp();
        120.0 + hills - lake
    }
    fn water_level(&self) -> f32 {
        40.0
    }
}

fn town(name: &str, x: f32, z: f32, population: f32) -> Place {
    Place { name: name.into(), pos: [x, z], population, radius_m: 160.0 + population.sqrt() * 2.0, ..Default::default() }
}

fn towns() -> Vec<Place> {
    vec![town("a", 0.0, 0.0, 9000.0), town("b", 3300.0, 900.0, 6000.0), town("c", 600.0, 3900.0, 2500.0), town("d", -2600.0, 1700.0, 700.0), town("e", 3600.0, 4300.0, 400.0)]
}

fn rules(era: &str, region: &str) -> Rules {
    Rules::resolve(&Profile { era: era.into(), region: region.into(), ..Default::default() }, &json!({})).unwrap()
}

fn network(era: &str, region: &str, g: &dyn Ground, o: &Options) -> (Network, Rules) {
    let r = rules(era, region);
    (plan(g, towns(), &r, o, region), r)
}

/// The land with terrain edits on it, as the engine works it out (procgen::apply_stamps), on a flat map.
fn land_with<'a>(g: &'a (dyn Ground + Sync), st: &[StampDef]) -> Box<dyn Fn(f32, f32) -> f32 + Sync + 'a> {
    let st = st.to_vec();
    let mut grid: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
    let c = |v: f32| (v / 32.0).floor() as i32;
    for (i, s) in st.iter().enumerate() {
        let e = s.road_end.unwrap();
        let r = s.radius + s.falloff;
        for a in c(s.x.min(e[0]) - r)..=c(s.x.max(e[0]) + r) {
            for b in c(s.z.min(e[2]) - r)..=c(s.z.max(e[2]) + r) {
                grid.entry((a, b)).or_default().push(i as u32);
            }
        }
    }
    Box::new(move |x, z| {
        let (mut best, mut bed, mut weight) = (f32::MAX, 0.0, 0.0f32);
        let ease = |k: f32| 1.0 - k * k * (3.0 - 2.0 * k);
        for &i in grid.get(&(c(x), c(z))).into_iter().flatten() {
            let s = &st[i as usize];
            let e = s.road_end.unwrap();
            let (o, a) = (Vec2::new(x - s.x, z - s.z), Vec2::new(e[0] - s.x, e[2] - s.z));
            let l = a.length().max(1e-3);
            let u = o.dot(a) / (l * l);
            let t = u.clamp(0.0, 1.0);
            let off = o - a * t;
            let d = off.length();
            let k = ease(((d - s.radius) / s.falloff).clamp(0.0, 1.0)) * ease((((u - t).abs() * l - 2.0) / 4.0).clamp(0.0, 1.0));
            if k <= 0.0 {
                continue;
            }
            if d / s.radius < best {
                best = d / s.radius;
                let h = s.height + (e[1] - s.height) * t;
                bed = if s.kind > 3.0 { h - (s.kind - 3.25) * off.dot(Vec2::new(-a.y, a.x) / l).clamp(-s.radius, s.radius) } else { h - 0.02 * d };
            }
            weight = weight.max(k);
        }
        let h = g.height(x, z);
        h + (bed - h) * weight
    })
}

#[test]
fn every_kind_and_era_resolves() {
    for era in ["prehistoric", "ancient", "medieval", "early_modern", "industrial", "modern", "near_future", "far_future"] {
        for region in ["western_europe", "mediterranean", "middle_east", "east_asia", "south_asia", "sub_saharan_africa", "north_america", "latin_america"] {
            let r = rules(era, region);
            for (_, k) in &r.era.ladder {
                let k = r.kind(k);
                assert!(k.width() > 1.0 && k.speed_kmh > 3.0 && !k.surface.is_empty(), "{era} {region} {}", k.label);
            }
        }
    }
    assert!(Rules::resolve(&Profile::default(), &json!({"era": {"web": "no_such"}})).is_err());
}

#[test]
fn words_become_wishes() {
    let (over, wish) = interpret("old winding mountain roads for racing, on gravel");
    assert_eq!(wish["style"], "winding");
    assert_eq!(wish["kind"], "gravel");
    assert_eq!(over["condition"][0], 0.55);
    let (over, wish) = interpret("new concrete motorways");
    assert_eq!((wish["kind"].as_str(), over["surface"].as_str()), (Some("motorway"), Some("concrete")));
    assert!(interpret("").1.is_empty());
}

#[test]
fn neighbours_are_linked_and_far_pairs_are_not() {
    let p: Vec<Vec2> = (0..4).map(|i| Vec2::new(i as f32 * 1000.0, 0.0)).collect();
    let l = graph::proximity(&p, 1.0, 1);
    assert_eq!(l.len(), 3, "a row of towns is a road, not a mesh: {l:?}");
    assert!(!l.contains(&(0, 3)));
}

#[test]
fn a_network_joins_every_town_by_more_than_one_way() {
    let (net, _) = network("modern", "western_europe", &Hills, &Options::default());
    assert!(net.km() > 20.0, "{} km", net.km());
    // walk the network from its first road
    let n = net.ways.len();
    let mut seen = vec![false; n];
    let mut todo = vec![0];
    let near_town = |w: usize| -> Vec<usize> { let w = &net.ways[w]; (0..net.places.len()).filter(|p| { let p = &net.places[*p]; [w.points[0], *w.points.last().unwrap()].iter().any(|q| Vec2::new(q[0], q[2]).distance(p.p()) < p.radius_m + 60.0) }).collect() };
    let touch = |a: usize, b: usize| {
        let on = |a: usize, b: usize| net.ways[a].meets.iter().any(|m| matches!(m, Meets::Side(o) | Meets::On(o) | Meets::Slip(o) if *o == b));
        on(a, b) || on(b, a) || near_town(a).iter().any(|t| near_town(b).contains(t))
    };
    while let Some(i) = todo.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        todo.extend((0..n).filter(|j| !seen[*j] && touch(i, *j)));
    }
    let reached: std::collections::HashSet<usize> = (0..n).filter(|i| seen[*i]).flat_map(near_town).collect();
    assert_eq!(reached.len(), net.places.len(), "towns reached: {reached:?}; {:?}", net.notes);
    assert!(net.ways.iter().any(|w| w.role == "other"), "a second way somewhere");
    let kinds: std::collections::HashSet<&str> = net.ways.iter().map(|w| w.kind.as_str()).collect();
    assert!(kinds.len() >= 3, "roads of several kinds: {kinds:?}");
}

#[test]
fn roads_can_be_driven_at_their_speed() {
    for (era, region) in [("modern", "north_america"), ("ancient", "mediterranean")] {
        let (net, r) = network(era, region, &Hills, &Options::default());
        for w in &net.ways {
            let k = r.kind(&w.kind);
            assert!(w.points.iter().flatten().all(|v| v.is_finite()));
            assert!(w.steepest_pct <= k.grade_pct * if w.role == "slip" { 1.95 } else { 1.65 }, "{} {}: {} %", w.name, w.kind, w.steepest_pct);
            // away from its ends, no bend tighter than about half of what the kind allows
            let c = align::curvature(&w.xz());
            let skip = (90.0 / w.ds()) as usize + 1;
            for (i, c) in c.iter().enumerate().skip(skip).take(c.len().saturating_sub(2 * skip)) {
                assert!(1.0 / c.abs().max(1e-6) > k.floor_radius() * 0.4, "{} {} at {:.0} m: radius {:.0}, kind allows {:.0}", w.name, w.kind, i as f32 * w.ds(), 1.0 / c.abs(), k.floor_radius());
            }
            assert!(w.bank.iter().all(|b| b.abs() < 0.125));
        }
    }
}

#[test]
fn bridges_clear_what_they_cross() {
    let (net, _) = network("modern", "north_america", &Flat { h: 100.0, water: 40.0 }, &Options::default());
    let mut n = 0;
    for w in &net.ways {
        for c in w.crossings.iter().filter(|c| c.other < net.ways.len()) {
            let o = &net.ways[c.other];
            let (a, b) = (w.at(c.at_m).2, o.at(c.other_at_m).2);
            assert!((a - b).abs() > 4.4, "{} and {}: {:.1} m apart", w.name, o.name, (a - b).abs());
            assert!(if a > b { w.on_bridge(c.at_m) } else { o.on_bridge(c.other_at_m) }, "the upper road is on a bridge");
            n += 1;
        }
    }
    assert!(n > 0, "a motorway crosses something");
}

#[test]
fn no_ground_shows_through_a_road() {
    let (net, r) = network("modern", "western_europe", &Hills, &Options::default());
    let with = |st: &[StampDef]| land_with(&Hills, st);
    let st = draw::earthworks(&net, &r, "", &with);
    let bad = draw::buried(&net, &r, &*with(&st));
    assert!(bad.len() < 4, "{} places, the first: {:?}", bad.len(), bad.first());
    assert!(st.len() < 200 * net.km() as usize, "{} edits for {:.0} km", st.len(), net.km());
}

#[test]
fn drops_and_bends_have_guardrails() {
    let (net, r) = network("modern", "north_america", &Hills, &Options::default());
    let g = |x: f32, z: f32| Hills.height(x, z);
    let items = dress::items(&net, &r, "modern", "north_america", 1, &g, &|_, _| None);
    let rail = |k: &dress::Item| k.what == "rail";
    assert!(items.iter().filter(|i| rail(i)).count() > 50);
    let none = Rules { barriers: 0.0, ..r.clone() };
    let bare = dress::items(&net, &none, "modern", "north_america", 1, &g, &|_, _| None);
    assert!(bare.iter().filter(|i| rail(i)).count() < items.iter().filter(|i| rail(i)).count() / 2);
}

#[test]
fn the_same_seed_gives_the_same_roads() {
    let a = network("modern", "western_europe", &Hills, &Options::default()).0;
    let b = network("modern", "western_europe", &Hills, &Options::default()).0;
    assert_eq!(serde_json::to_string(&a).unwrap(), serde_json::to_string(&b).unwrap());
}

#[test]
fn an_asked_for_kind_and_style_are_built() {
    let (net, _) = network("modern", "western_europe", &Hills, &Options { kind: Some("gravel".into()), web: false, ways: Some(1), ..Default::default() });
    assert!(net.ways.iter().filter(|w| w.role == "main").all(|w| w.kind == "gravel"));
    assert!(net.ways.iter().all(|w| w.role != "lane"));
}

#[test]
fn trucks_get_a_corridor_to_the_port() {
    let r = rules("modern", "western_europe");
    let mut port = town("port", 3300.0, 900.0, 300.0);
    port.freight = 3000.0;
    port.exits = vec![Exit { p: [3000.0, 800.0], dir: [-1.0, 0.0], y: None, width_m: 12.0, freight: 3000.0 }];
    let net = plan(&Hills, vec![town("city", 0.0, 0.0, 20_000.0), port], &r, &Options { web: false, ..Default::default() }, "western_europe");
    let main: Vec<_> = net.ways.iter().filter(|w| w.freight > 0.0 && w.role == "main").collect();
    assert!(!main.is_empty(), "{:?}", net.links);
    for w in main {
        let k = r.kind(&w.kind);
        assert!(k.lanes >= 4, "two lanes each way for 3,000 trucks a day, not a {}", k.label);
        assert!(w.steepest_pct < 7.0, "{} %", w.steepest_pct);
        assert!(w.tightest_m > 60.0, "{} m", w.tightest_m);
    }
}

/// The wide bend of a motorway cut across the works beside the last exit of a city.
#[test]
fn a_motorway_begins_past_the_works_at_the_city_gate() {
    let works = Vec2::new(1100.0, 0.0);
    let exit = |x: f32| Exit { p: [x, 0.0], dir: [x.signum(), 0.0], y: None, width_m: 9.0, freight: 0.0 };
    let city = Place { parts: vec![[0.0, 0.0, 330.0]], keep_clear: vec![[works.x, works.y, 523.0]], exits: vec![exit(340.0)], ..town("a", 0.0, 0.0, 90000.0) };
    let o = Options { kind: Some("motorway".into()), ways: Some(1), web: false, ..Default::default() };
    let n = plan(&Hills, vec![city, town("b", 9000.0, 2500.0, 90000.0)], &rules("modern", "north_america"), &o, "north_america");
    assert!(n.ways.iter().any(|w| w.kind == "motorway"), "{:?}", n.notes);
    for w in &n.ways {
        let near = geom::resample(&w.xz(), 10.0).iter().map(|p| p.distance(works)).fold(f32::MAX, f32::min);
        // (the ring round a square of 330 m each way; its bend may touch that)
        assert!(near > 470.0, "{} {} comes to {near} m from the middle of the works", w.kind, w.role);
    }
}

#[test]
fn a_ribbon_is_one_mesh_and_a_deck() {
    let (net, r) = network("modern", "north_america", &Flat { h: 50.0, water: 40.0 }, &Options::default());
    let g = |_: f32, _: f32| 50.0;
    let w = net.ways.iter().find(|w| w.role == "main").unwrap();
    let made = draw::ribbons(&net, w, &r, "north_america", &g, &|o| Box::new(move |p| p - o));
    let long: f32 = made.iter().map(|(_, s)| s.rows.last().unwrap()[0] - s.rows[0][0]).sum();
    assert!((long + w.trim[0] + w.trim[1] - w.length_m).abs() < 1.0);
    for (_, s) in &made {
        assert!(draw::mesh(s).triangles() > 4);
        assert_eq!(s.deck_rows().len(), s.rows.len());
        let j = serde_json::to_value(s).unwrap();
        let back: draw::Ribbon = serde_json::from_value(j).unwrap();
        assert_eq!(back.rows, s.rows);
    }
    let bank = geom::poly_len(&w.xz());
    assert!((bank - w.length_m).abs() < 2.0 + 0.01 * w.length_m);
}

#[test]
fn roads_run_through_a_bare_crossroads() {
    let at = |n: &str, x: f32, z: f32| Place { name: n.into(), pos: [x, z], population: 3000.0, ..Default::default() };
    let r = rules("modern", "western_europe");
    let net = plan(&Hills, vec![at("west", -2500.0, 0.0), at("mid", 0.0, 300.0), at("east", 2600.0, 0.0)], &r, &Options { web: false, ways: Some(1), ..Default::default() }, "western_europe");
    let main: Vec<_> = net.ways.iter().filter(|w| w.role == "main").collect();
    assert!(main.len() >= 2);
    for w in &main {
        assert!(w.meets.iter().any(|m| matches!(m, Meets::On(o) if net.ways[*o].meets.contains(&Meets::On(w.id)))), "{:?}", w.meets);
    }
}

#[test]
fn a_planet_gets_cities_on_land_and_roads_between_them() {
    use crate::procgen::{preset, BodyData};
    let (recipe, biome) = preset("earthlike", 320_000.0).unwrap();
    let d = BodyData::compile("t", 320_000.0, 5, &recipe, &biome).unwrap();
    let w = globe::plan_on(&d, &json!({"cities": 14})).unwrap().0;
    assert!(w.cities.len() >= 8, "{}", w.cities.len());
    for c in &w.cities {
        assert!(d.height_dir(c.dir, crate::procgen::Stamps::none()) > d.sea_level, "{} is dry", c.name);
    }
    assert!(w.cities[0].population > 4.0 * w.cities[7].population, "few big ones");
    assert!(w.roads.iter().filter(|r| !r.ferry).count() >= 4);
    // everybody can get everywhere
    let mut g: Vec<usize> = (0..w.cities.len()).collect();
    for r in &w.roads {
        let (a, b) = (g[r.a], g[r.b]);
        g.iter_mut().filter(|x| **x == b).for_each(|x| *x = a);
    }
    assert!(g.iter().all(|x| *x == g[0]), "{g:?}");
    // the same towns wherever they are looked at from
    let at = w.cities[0].dir;
    let e = at.any_orthonormal_vector();
    let near = globe::towns_near(&d, at, 9000.0, 1, "western_europe");
    let other = globe::towns_near(&d, (at + e * (4000.0 / d.radius)).normalize(), 9000.0, 1, "western_europe");
    let both = |c: &DVec3| c.angle_between(at) * d.radius < 4500.0;
    for t in near.iter().filter(|t| both(&t.dir)) {
        assert!(other.iter().any(|o| o.name == t.name && o.dir.distance(t.dir) < 1e-9), "{} is gone", t.name);
    }
}

/// A road to a medieval village has timber signs and no poles or speed limits, though the network is a modern one.
#[test]
fn signs_belong_to_the_places_a_road_joins() {
    let (mut net, r) = network("modern", "western_europe", &Hills, &Options::default());
    let g = |x: f32, z: f32| Hills.height(x, z);
    let modern = |net: &Network| dress::items(net, &r, "modern", "western_europe", 1, &g, &|_, _| None).iter().filter(|i| i.piece.as_ref().is_some_and(|p| matches!(p.kind.as_str(), "speed" | "stop" | "yield" | "pole"))).count();
    let all = modern(&net);
    assert!(all > 10, "{all}");
    net.places[0].era = "medieval".into();
    let some = modern(&net);
    assert!(some > 0 && some < all, "{some} of {all}");
    net.places.iter_mut().for_each(|p| p.era = "medieval".into());
    assert_eq!(modern(&net), 0);
}

#[test]
fn a_network_is_saved_whole() {
    let (net, _) = network("modern", "north_america", &Hills, &Options::default());
    let v = super::super::in_full(&net).unwrap();
    let back: Network = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
    assert_eq!(super::super::in_full(&back).unwrap(), v);
    assert!(!back.rules.kinds.is_empty() && back.ways.iter().zip(&net.ways).all(|(a, b)| a.ground == b.ground));
}

/// The band of a steel barrier is closed, faces outwards on both sides of its posts and stays small enough for long roads.
#[test]
fn steel_barriers_are_one_band() {
    use super::pieces::{unit, Piece};
    for (kind, wear) in [("w_beam", 0), ("w_beam", 2), ("w_beam_2", 1), ("w_beam_end", 0)] {
        for seed in 0..6 {
            let m = unit(&Piece { kind: kind.into(), len: if kind == "w_beam_end" { 4.0 } else { 12.0 }, wear, seed, ..Default::default() });
            assert!(m.triangles() < 2600, "{kind}: {}", m.triangles());
            assert!(m.vertices.iter().all(|v| v.pos.iter().all(|c| c.abs() < 0.501)), "{kind} leaves its box");
        }
    }
}
