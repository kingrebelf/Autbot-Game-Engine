use super::*;
use crate::destruction;
use material::Behaviour;

fn ent(v: Value) -> Entity {
    serde_json::from_value(v).unwrap()
}

fn house(floors: u32) -> kit::KitSpec {
    kit::KitSpec { form: "house".into(), category: "residential".into(), building: "house".into(), era: "contemporary".into(), region: "western_europe".into(), tier: "middle".into(), wall: "brick".into(), roof_mat: "slate".into(), roof: "gable".into(), w: 12.0, d: 9.0, floors, floor_h: 2.9, roof_h: 3.0, plinth: 0.4, roof_color: [0.3, 0.3, 0.33], seed: 7, ..Default::default() }
}

// ------------------------------------------------------------------ energies

#[test]
fn energies_to_break_are_plausible() {
    let need = |v: Value| material::derive(&ent(v)).unwrap();
    // a window pane goes at a few tens of joules: a thrown stone, not a pigeon
    let w = need(json!({"mesh": "cube", "name": "window", "scale": [1.2, 1.4, 0.05]}));
    assert!((10.0..60.0).contains(&w.energy), "{}", w.energy);
    assert_eq!(w.mat.behaviour, Behaviour::Shatter);
    assert!((15.0..40.0).contains(&w.mass), "a pane weighs {}", w.mass);
    // a crate: a few good kicks or one axe blow or two; a lamp post: a car, never a person
    let c = need(json!({"mesh": "cube", "tags": ["crate"], "scale": [0.8, 0.8, 0.8]}));
    assert!((300.0..4000.0).contains(&c.energy), "{}", c.energy);
    let l = need(json!({"mesh": "cylinder", "name": "lamp_post", "scale": [0.14, 6.0, 0.14]}));
    assert_eq!(l.on_break, OnBreak::Topple);
    assert!((1000.0..10_000.0).contains(&l.energy), "{}", l.energy);
    // the kit's street light is a post with an arm: its box is not what has to be sheared
    let k = need(json!({"mesh": "arch:x1", "tags": ["architect", "street_light"], "scale": [2.4, 7.0, 0.5], "data": {"kit": {"x": {}}}}));
    assert!((1000.0..8000.0).contains(&k.energy) && (60.0..400.0).contains(&k.mass), "{} J, {} kg", k.energy, k.mass);
    // a car at 50 km/h (1,300 kg: 125 kJ) breaches a brick wall and not a metre of concrete
    let b = need(json!({"mesh": "cube", "material": "brick", "scale": [6.0, 2.5, 0.22]}));
    assert!((1000.0..20_000.0).contains(&b.energy), "{}", b.energy);
    let k = need(json!({"mesh": "cube", "material": "concrete", "scale": [6.0, 2.5, 1.0]}));
    assert!(k.energy > 40_000.0 && k.energy > b.energy * 8.0, "{}", k.energy);
}

#[test]
fn what_does_not_break() {
    for v in [
        json!({"mesh": "cube", "scale": [1.0, 1.0, 1.0]}),
        json!({"mesh": "tree:oak", "name": "wood"}),
        json!({"mesh": "cube", "material": "rubber"}),
        json!({"mesh": "cube", "material": "steel", "scale": [2.0, 2.0, 2.0]}),
        json!({"mesh": "cube", "tags": ["crate"], "data": {"breakable": false}}),
        json!({"mesh": "npc.glb", "tags": ["npc"], "material": "wood"}),
    ] {
        assert!(material::derive(&ent(v.clone())).is_none(), "{v}");
    }
}

#[test]
fn data_breakable_overrides() {
    let e = ent(json!({"mesh": "cube", "data": {"breakable": {"material": "glass", "energy": 5.0, "pieces": 7, "on_break": "vanish"}}}));
    let s = material::derive(&e).unwrap();
    assert_eq!((s.mat.name, s.energy, s.pieces, s.on_break), ("glass", 5.0, 7, OnBreak::Vanish));
    assert!(material::check(&json!({"material": "jelly"})).unwrap_err().contains("glass"));
    assert!(material::check(&json!({"colour": 1})).is_err());
    assert!(material::check(&json!(true)).is_ok());
    for m in material::MATS {
        assert_eq!(material::mat(m.name).unwrap().name, m.name);
    }
}

#[test]
fn profiles_say_what_breaks() {
    let p = |n: &str| destruction::profile(n).unwrap();
    assert!(!p("static").props && !p("static").buildings && p("static").debris_max == 0);
    assert!(p("light").props && p("light").debris_max > 0);
    assert_eq!(p("sandbox").prop_effort, 1.0);
    assert!(p("warfare").building_effort < p("sandbox").building_effort);
    // a scene from before these fields
    let old: destruction::DestructionCfg = serde_json::from_value(json!({"profile": "static", "trees": false, "causes": []})).unwrap();
    assert!(old.causes.is_empty());
}

// ------------------------------------------------------------------ fragments

#[test]
fn fragments_keep_volume_and_come_out_the_same() {
    for (size, m, n) in [([4.0, 3.0, 0.3], "brick", 14), ([1.2, 1.4, 0.02], "glass", 20), ([0.2, 0.2, 3.0], "wood", 6), ([1.0, 1.0, 1.0], "concrete", 12)] {
        let body = Poly::cuboid(DVec3::from_array(size) * 0.5);
        let mat = material::mat(m).unwrap();
        let hit = DVec3::new(0.3, 0.2, 0.0);
        let a = fracture::fracture(&body, mat, n, hit, 42);
        let v: f64 = a.iter().map(|p| p.volume()).sum();
        let whole = size[0] * size[1] * size[2];
        assert!((v - whole).abs() < whole * 1e-6, "{m}: {v} of {whole}");
        assert!(a.len() > n / 2 && a.len() <= n + 2, "{m}: {} pieces for {n}", a.len());
        let b = fracture::fracture(&body, mat, n, hit, 42);
        assert!(a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| x.verts == y.verts));
        assert!(fracture::fracture(&body, mat, n, hit, 43)[0].verts != a[0].verts);
        // nothing outside the body
        for p in &a {
            let (lo, hi) = p.bounds();
            assert!(hi.abs().max(lo.abs()).cmple(DVec3::from_array(size) * 0.5 + 1e-6).all());
        }
    }
}

#[test]
fn wood_splits_along_the_grain() {
    let a = fracture::fracture(&Poly::cuboid(DVec3::new(0.15, 1.5, 0.02)), material::mat("wood").unwrap(), 6, DVec3::ZERO, 5);
    let long = a.iter().filter(|p| { let (lo, hi) = p.bounds(); let s = hi - lo; s.y > s.x * 1.5 }).count();
    assert!(long * 3 >= a.len() * 2, "{long} of {}", a.len());
}

#[test]
fn a_piece_survives_saving() {
    let mat = material::mat("concrete").unwrap();
    for p in fracture::fracture(&Poly::cuboid(DVec3::new(0.5, 0.5, 0.5)), mat, 8, DVec3::ZERO, 9) {
        let v = p.volume();
        let (f, c, size) = Frag::new(&p, &Look::PLAIN, mat);
        assert!(c.is_finite() && size.min_element() > 0.0);
        let back: Frag = serde_json::from_value(serde_json::to_value(&f).unwrap()).unwrap();
        assert_eq!(back.key(), f.key());
        let m = mesh_from_data(&json!({"kit": {"s": back}})).unwrap();
        assert!(!m.indices.is_empty());
        // (stored to the millimetre or so: the collider's hull has the same volume)
        let h = Poly::hull(&f.points()).unwrap().volume();
        assert!((h - v).abs() < v * 0.03 + 1e-5, "{h} {v}");
        // drawn closed: volume by the divergence theorem
        let s = size;
        let vol: f64 = m.indices.chunks_exact(3).map(|t| {
            let q = [0, 1, 2].map(|k| Vec3::from(m.vertices[t[k] as usize].pos).as_dvec3() * s);
            q[0].dot(q[1].cross(q[2])) / 6.0
        }).sum();
        assert!((vol.abs() - v).abs() < v * 0.03 + 1e-5, "mesh {vol} of {v}");
    }
}

#[test]
fn a_long_wall_is_breached_not_flattened() {
    let half = DVec3::new(10.0, 1.5, 0.15);
    let (m, h, rest) = breach(half, DVec3::new(4.0, 0.0, 0.1), 1.0);
    assert_eq!(rest.len(), 2);
    assert!(h.x < 2.0 && (m.x - 4.0).abs() < 0.01);
    let v: f64 = rest.iter().map(|r| r.1.element_product()).sum::<f64>() + h.element_product();
    assert!((v - half.element_product()).abs() < 1e-9);
    // at the end of the wall no stub is left; a harder blow opens more
    assert_eq!(breach(half, DVec3::new(9.9, 0.0, 0.0), 1.0).2.len(), 1);
    assert!(breach(half, DVec3::ZERO, 8.0).1.x > h.x * 1.9);
}

#[test]
fn the_boundary_of_a_field_breaks_and_the_field_does_not() {
    let f = |kind: &str| ent(json!({"mesh": "arch:f1", "tags": ["architect", "settlement:x", "fence"], "data": {"kind": "field_boundary", "boundary": kind, "kit": {"f": {"kind": kind, "posts": [[0, 0, 0], [3, 0, 0]], "seed": 1}}}}));
    assert_eq!(material::derive(&f("rail")).unwrap().mat.name, "wood");
    assert_eq!(material::derive(&f("stone")).unwrap().mat.name, "stone");
    assert!(material::derive(&f("hedge")).is_none());
    assert!(material::derive(&ent(json!({"mesh": "arch:p1", "tags": ["architect", "field"], "data": {"kind": "field", "kit": {"r": {}}}}))).is_none());
}

#[test]
fn a_line_of_sight_meets_a_fence_where_it_stands_not_at_its_box() {
    let f = json!({"posts": [[0.0, 0.0, 0.0], [10.0, 1.0, 0.0], [10.0, 1.0, 10.0]]});
    // from inside the field's corner, looking level at 1.2 m over the ground of the slope
    let hit = |a: [f64; 3], d: [f64; 3]| fence_hit(&f, DVec3::from(a), DVec3::from(d));
    let t = hit([5.0, 1.7, 2.0], [0.0, 0.0, -4.0]).unwrap();
    assert!((t - 0.5).abs() < 1e-9, "{t}");
    // over the top of it, away from it, and too far
    assert!(hit([5.0, 2.6, 2.0], [0.0, 0.0, -4.0]).is_none());
    assert!(hit([5.0, 1.7, 2.0], [0.0, 0.0, 4.0]).is_none());
    assert!(hit([5.0, 1.7, 2.0], [0.0, 0.0, -1.0]).is_none());
    // an axe comes down: the tipped line reaches what stands below a level gaze
    let d = tip(DVec3::NEG_Z, 0.6);
    assert!(d.y < -0.5 && (d.length() - 1.0).abs() < 1e-9);
    assert!(tip(DVec3::new(0.0, -0.9, -0.43).normalize(), 0.9).y > -1.0);
}

#[test]
fn a_fence_loses_whole_rails_where_it_is_struck() {
    let spec = kit::FenceSpec { kind: "rail".into(), posts: (0..8).map(|i| [i as f32 * 3.0, 0.0, 0.0]).collect(), seed: 3 };
    let d = json!({"kit": {"f": spec}});
    let whole = kit::from_data(&d).unwrap();
    let cut = kit::from_data(&json!({"kit": {"f": spec, "cut": [[9.0, 0.6, 0.0, 1.6]]}})).unwrap();
    assert!(cut.indices.len() < whole.indices.len() && cut.indices.len() * 2 > whole.indices.len(), "{} {}", cut.indices.len(), whole.indices.len());
    let mut out = whole.clone();
    within(&mut out, [9.0, 0.6, 0.0, 1.6]);
    assert_eq!(out.indices.len() + cut.indices.len(), whole.indices.len());
    assert!(!fracture::bodies_of_mesh(&out, DVec3::ONE, 40, BOX).is_empty());
}

// ------------------------------------------------------------------ debris budget

#[test]
fn debris_stays_in_budget_and_the_oldest_go_first() {
    let list: Vec<(f64, bool)> = (0..120).map(|i| (i as f64, false)).collect();
    let f = to_fade(&list, 119.0, 100, 0.0);
    assert_eq!(f, (0..20).collect::<Vec<_>>());
    assert!(to_fade(&list, 119.0, 200, 0.0).is_empty());
    assert_eq!(to_fade(&list, 119.0, 200, 60.0).len(), 59);
    // what is already sinking is not told again
    let mut l = list.clone();
    l[0].1 = true;
    assert_eq!(to_fade(&l, 119.0, 100, 0.0).len(), 19);
}

// ------------------------------------------------------------------ buildings

fn graph_of(s: &kit::KitSpec) -> support::Graph {
    let parts = building::cut(s)
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let (p, h) = (c.centre.as_dvec3(), c.size.as_dvec3() * 0.5);
            support::Part { id: i as u32, lo: p - h, hi: p + h, kind: c.kind, grounded: c.kind == PartKind::Foundation, mass: c.mass, span: c.mat.span, strength: c.mat.strength }
        })
        .collect();
    support::Graph::new(parts)
}

/// Let a building fall until it stops: parts gone in all, and the steps it took.
fn settle(g: &support::Graph, gone: &mut HashSet<u32>) -> usize {
    let limits = g.limits();
    for step in 0..500 {
        let f = support::failing(g, &|i| gone.contains(&(i as u32)), &limits);
        if f.loose.is_empty() && f.crushed.is_empty() {
            return step;
        }
        gone.extend(f.loose.iter().take(RELEASE).chain(f.crushed.iter().take(2)).map(|i| *i as u32));
    }
    panic!("it never comes to rest");
}

#[test]
fn an_intact_building_stands() {
    for floors in [1, 2, 4, 8] {
        for (form, roof) in [("house", "gable"), ("block", "flat"), ("tower", "flat"), ("church", "gable")] {
            let g = graph_of(&kit::KitSpec { form: form.into(), roof: roof.into(), ..house(floors) });
            assert!(g.parts.len() > 5 && g.parts.len() <= 300, "{form} {}", g.parts.len());
            let mut gone = HashSet::new();
            settle(&g, &mut gone);
            assert!(gone.is_empty(), "{form} of {floors} floors lost {gone:?} of {}", g.parts.len());
        }
    }
}

#[test]
fn a_hole_in_a_wall_does_not_bring_a_house_down_but_losing_the_ground_floor_does() {
    let g = graph_of(&house(3));
    let low: Vec<u32> = g.parts.iter().filter(|p| p.kind == PartKind::Wall && p.lo.y < 1.0).map(|p| p.id).collect();
    assert!(low.len() >= 6, "{}", low.len());
    let mut one: HashSet<u32> = [low[1]].into();
    settle(&g, &mut one);
    assert!(one.len() * 4 < g.parts.len(), "one bay took {} of {} with it", one.len(), g.parts.len());
    let mut all: HashSet<u32> = low.iter().copied().collect();
    let steps = settle(&g, &mut all);
    let left: Vec<&support::Part> = g.parts.iter().filter(|p| !all.contains(&p.id)).collect();
    assert!(left.len() * 10 < g.parts.len(), "{} of {} still hang in the air", left.len(), g.parts.len());
    assert!(steps > 2, "it should come down in steps");
}

#[test]
fn a_part_keeps_what_the_mesh_had() {
    let s = house(2);
    let whole = kit::building(&s);
    let cuts = building::cut(&s);
    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for c in &cuts {
        lo = lo.min(c.centre - c.size * 0.5);
        hi = hi.max(c.centre + c.size * 0.5);
        let m = c.unit_mesh();
        assert!(!m.indices.is_empty() && m.vertices.iter().all(|v| v.pos.iter().all(|x| x.is_finite() && x.abs() < 0.51)));
    }
    // walls are walls, not blocks: what a wall part breaks into weighs about what the part does
    for c in cuts.iter().filter(|c| c.kind == PartKind::Wall) {
        let v = c.slab.map(|s| s[3] * s[4] * s[5] * 8.0).unwrap_or(c.size.element_product()) as f64 * c.mat.density;
        assert!(v < c.mass * 3.5 && v > c.mass * 0.5, "{} kg in a slab of {v}", c.mass);
    }
    let (a, b) = whole.bounds();
    assert!((lo - a).abs().max_element() < 0.05 && (hi - b).abs().max_element() < 0.05, "{lo} {hi} {a} {b}");
    // a brick house of two floors weighs something like a hundred tonnes
    let kg: f64 = cuts.iter().filter(|c| c.kind != PartKind::Foundation).map(|c| c.mass).sum();
    assert!((50_000.0..400_000.0).contains(&kg), "{kg}");
    let d = json!({"kit": {"c": {"n": 3, "s": s}}});
    assert_eq!(kit::from_data(&d).unwrap().indices.len(), cuts[3].unit_mesh().indices.len());
}

#[test]
fn blown_windows_lose_their_glass_only() {
    let s = house(2);
    let a = kit::from_data(&json!({"kit": {"b": s}})).unwrap();
    let b = kit::from_data(&json!({"kit": {"b": s, "blown": true}})).unwrap();
    let glass = |m: &Mesh| m.indices.chunks_exact(3).filter(|t| m.vertices[t[0] as usize].flags & 255 == kit::M_GLASS).count();
    assert!(glass(&a) > 0 && glass(&b) < glass(&a));
    assert!(b.indices.len() * 10 > a.indices.len() * 7);
}

// ------------------------------------------------------------------ blasts

#[test]
fn blasts_follow_the_published_curves() {
    // 1 kg of TNT in free air: about 1,000 kPa at 1 m, 100 at 2.4 m, 10 at 10 m, 1 at 80 m (Kinney and Graham)
    for (r, kpa, tol) in [(1.0, 1000.0, 0.35), (2.4, 110.0, 0.4), (10.0, 11.0, 0.3), (80.0, 1.05, 0.4)] {
        let p = blast::overpressure(1.0, r, blast::ATM) / 1000.0;
        assert!((p / kpa - 1.0).abs() < tol, "{r} m: {p} kPa, expected {kpa}");
    }
    // Hopkinson-Cranz: a thousand times the charge at ten times the distance, the same pressure and ten times the impulse
    let (a, b) = (blast::overpressure(1.0, 5.0, blast::ATM), blast::overpressure(1000.0, 50.0, blast::ATM));
    assert!((a / b - 1.0).abs() < 1e-9);
    let (a, b) = (blast::impulse(1.0, 5.0, blast::ATM), blast::impulse(1000.0, 50.0, blast::ATM));
    assert!((b / a - 10.0).abs() < 1e-6);
    // weaker with every metre
    let v: Vec<f64> = (1..200).map(|r| blast::push(10.0, r as f64, blast::ATM, 1.0, 20.0, 1.0).energy).collect();
    assert!(v.windows(2).all(|w| w[1] <= w[0]));
}

#[test]
fn what_a_charge_breaks_grows_as_it_should() {
    let r = |kg: f64| explode::radii(kg, blast::ATM);
    // a grenade takes the windows of the room it is in, 100 kg those of the street, and walls only close by
    let (g, c, t) = (r(0.2), r(100.0), r(1000.0));
    assert!((1.0..15.0).contains(&g[0]), "{g:?}");
    assert!((60.0..400.0).contains(&c[0]), "{c:?}");
    assert!(g[1] < 1.0 && (3.0..25.0).contains(&c[1]), "{g:?} {c:?}");
    assert!(t[0] > c[0] && t[1] > c[1] && t[2] > c[2]);
    assert!(c[1] < c[0]);
}

#[test]
fn walls_shield_what_is_behind_them() {
    let wall = blast::Block { id: 1, c: DVec3::new(5.0, 1.5, 0.0), ax: [DVec3::X, DVec3::Y, DVec3::Z], half: DVec3::new(0.2, 1.5, 4.0) };
    let from = DVec3::new(0.0, 1.0, 0.0);
    let s = |p: DVec3, skip| blast::shielding(from, p, &[wall], skip);
    assert_eq!(s(DVec3::new(10.0, 1.0, 0.0), 0), blast::SHADOW);
    assert_eq!(s(DVec3::new(10.0, 1.0, 20.0), 0), 1.0);
    assert_eq!(s(DVec3::new(10.0, 1.0, 0.0), 1), 1.0);
    assert_eq!(s(DVec3::new(3.0, 1.0, 0.0), 0), 1.0);
    assert!(blast::push(1.0, 10.0, blast::ATM, 1.0, 10.0, blast::SHADOW).impulse < blast::push(1.0, 10.0, blast::ATM, 1.0, 10.0, 1.0).impulse * 0.5);
}

// ------------------------------------------------------------------ saving

#[test]
fn records_round_trip() {
    let r = Record { entity: ent(json!({"id": 7, "mesh": "cube", "tags": ["crate"], "scale": [1, 2, 3]})), state: "broken".into(), time: 5.0, cause: "tool".into(), parts: vec![1, 2] };
    let s = Save { records: vec![r], limits: [("shell:3".to_string(), vec![(4, 1.0, 2.0, 3.0)])].into() };
    let back: Save = serde_json::from_value(serde_json::to_value(&s).unwrap()).unwrap();
    assert_eq!((back.records[0].entity.id, back.records[0].parts.len(), back.limits["shell:3"].len()), (7, 2, 1));
    // a scene with nothing in it
    assert!(serde_json::from_value::<Save>(json!({})).unwrap().records.is_empty());
}

#[test]
#[ignore = "prints how long opening a building takes"]
fn time_to_open_a_building() {
    for (name, s) in [("house", house(2)), ("block", kit::KitSpec { form: "block".into(), roof: "flat".into(), w: 40.0, d: 18.0, floors: 8, ..house(8) })] {
        let t = std::time::Instant::now();
        let whole = kit::building(&s);
        let a = t.elapsed();
        let t = std::time::Instant::now();
        let c = building::cut(&s);
        let b = t.elapsed();
        let t = std::time::Instant::now();
        let v: usize = c.iter().map(|c| c.unit_mesh().vertices.len()).sum();
        let d = t.elapsed();
        let g = graph_of(&s);
        let t = std::time::Instant::now();
        let limits = g.limits();
        let _ = support::failing(&g, &|i| i == 5, &limits);
        println!("{name}: {} vertices, {} parts of {v}; mesh {a:?}, cut {b:?}, unit meshes {d:?}, two solves {:?}", whole.vertices.len(), c.len(), t.elapsed());
        let half = Poly::cuboid(DVec3::new(2.0, 1.5, 0.15));
        let m = material::mat("brick").unwrap();
        let t = std::time::Instant::now();
        for k in 0..10 {
            for p in fracture::fracture(&half, m, 14, DVec3::ZERO, k) {
                std::hint::black_box(Frag::new(&p, &Look::PLAIN, m).0.mesh());
            }
        }
        println!("a wall into 14 pieces with their meshes: {:?}", t.elapsed() / 10);
    }
}

#[test]
fn parts_nobody_measured_still_need_support() {
    let g = graph_of(&house(2));
    let low: HashSet<u32> = g.parts.iter().filter(|p| p.kind == PartKind::Wall && p.lo.y < 1.0).map(|p| p.id).collect();
    let f = support::failing(&g, &|i| low.contains(&(i as u32)), &HashMap::new());
    assert!(f.loose.len() > 3, "{}", f.loose.len());
}

#[test]
fn a_blast_throws_a_soft_body_near_side_first() {
    // a row of nodes 4 m long, the charge 3 m from its near end
    let x: Vec<DVec3> = (0..9).map(|i| DVec3::new(3.0 + i as f64 * 0.5, 0.0, 0.0)).collect();
    let mut v = vec![DVec3::ZERO; 9];
    let mut inv = vec![0.1; 9];
    inv[8] = 0.0;
    explode::throw_nodes(&x, &mut v, &[10.0; 9], &inv, DVec3::ZERO, 5.0, 4.0);
    assert!(v[..8].windows(2).all(|w| w[0].x > w[1].x && w[1].x > 0.0));
    assert_eq!(v[8], DVec3::ZERO);
    let p: f64 = v.iter().map(|v| v.x * 10.0).sum();
    assert!((p / 90.0 - 4.0).abs() < 0.4, "{p}");
}
