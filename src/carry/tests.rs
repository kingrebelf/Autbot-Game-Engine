use super::*;
use crate::charstudio::human::clips::tests::{model_of, Sheet};
use serde_json::json;

fn somebody(seed: u64) -> &'static Model {
    model_of(json!({"seed": seed, "detail": "crowd"}))
}

fn pose(m: &Model, clip: &str, t: f32) -> Vec<Trs> {
    let i = m.clip(clip).unwrap();
    m.pose(Some(i), t * m.clips[i].duration)
}

/// The middle of each hand's grip.
fn grips(rig: &Rig, pose: &[Trs]) -> [Vec3; 2] {
    let trunk = Trunk::of(rig, pose);
    [0, 1].map(|i| {
        let a = &rig.arms[i];
        let h = [a.clavicle, a.upper, a.lower, a.hand].iter().fold(trunk.chest, |w, b| w.mul(&Xf::of(&pose[*b])));
        let r = h.r * a.own[1].inverse();
        h.t + (r * Vec3::X * GRIP[0] + r * Vec3::Y * GRIP[1]) * rig.k
    })
}

#[test]
fn sets_are_read_and_written() {
    let all = Thing::ALL.iter().fold(0, |s, t| s | t.bit());
    assert_eq!(parse(&json!(names(all))).0, all);
    let (set, tint) = parse(&json!(["umbrella#ff0000", "nonsense", 3]));
    assert_eq!(set, Thing::Umbrella.bit());
    assert_eq!(tint, Some((Thing::Umbrella, [1.0, 0.0, 0.0])));
    assert_eq!(parse(&json!("phone")).0, Thing::Phone.bit());
    assert_eq!(parse(&json!(null)).0, 0);
}

#[test]
fn two_hands_hold_two_things_and_let_go_by_degrees() {
    let set = Thing::Umbrella.bit() | Thing::ShoppingBag.bit() | Thing::Phone.bit() | Thing::Backpack.bit();
    for seed in 0..40 {
        let mut h = Held::with(set, seed);
        assert_ne!(h.hand[Thing::Umbrella as usize], h.hand[Thing::ShoppingBag as usize]);
        assert_eq!(h.w(Thing::Phone), 0.0, "no third hand");
        assert!(h.go(Thing::Phone.bit(), 0.1));
        assert!(h.w(Thing::Umbrella) > 0.0 && h.w(Thing::Umbrella) < 1.0);
        for _ in 0..60 {
            h.go(Thing::Phone.bit(), 0.1);
        }
        assert_eq!((h.w(Thing::Phone), h.w(Thing::Umbrella)), (1.0, 0.0));
        for _ in 0..20 {
            h.go(0, 0.1);
        }
        assert!(h.nothing());
    }
}

#[test]
fn an_umbrella_is_over_the_head_and_a_bag_off_the_ground() {
    for seed in 1..12 {
        let m = somebody(seed);
        let rig = Rig::new(m).unwrap();
        for clip in ["idle", "walk", "walk_fast"] {
            for i in 0..6 {
                let mut p = pose(m, clip, i as f32 / 6.0);
                let h = Held::with(Thing::Umbrella.bit() | Thing::ShoppingBag.bit(), seed as u32);
                arms(&rig, &h, &mut p);
                let at = places(&rig, &h, &p);
                assert_eq!(at.len(), 2);
                let g = grips(&rig, &p);
                let trunk = Trunk::of(&rig, &p);
                let head = trunk.chest.mul(&Xf::of(&p[rig.neck])).mul(&Xf::of(&p[rig.head])).t;
                let (u, b) = (at[0].1, at[1].1);
                assert!((u.w_axis.truncate() - g[h.hand[0] as usize]).length() < 0.002);
                let top = u.transform_point3(Vec3::Y * SHAFT);
                assert!((top - head).with_y(0.0).length() < 0.16 && top.y > head.y + 0.25 * rig.k, "{seed} {clip}: {top} over {head}");
                // (upright within 25 degrees)
                assert!((top - u.w_axis.truncate()).normalize().y > 0.9, "{seed} {clip}");
                assert!(b.w_axis.y - 0.5 * rig.k > 0.02, "{seed} {clip}: the bag drags at {}", b.w_axis.y);
            }
        }
    }
}

#[test]
fn a_bag_is_in_the_hand_beside_a_shoulder_bag_too() {
    for seed in 1..10 {
        let m = somebody(seed);
        let rig = Rig::new(m).unwrap();
        for with in [0, Thing::Phone.bit(), Thing::Cup.bit(), Thing::Umbrella.bit()] {
            for bag in [Thing::ShoppingBag, Thing::Briefcase] {
                let mut p = pose(m, "walk", 0.2);
                let h = Held::with(Thing::ShoulderBag.bit() | bag.bit() | with, seed as u32);
                arms(&rig, &h, &mut p);
                let side = h.hand[bag as usize] as usize;
                assert!(with != 0 || side == 1, "{seed}: both bags on one side");
                let arm = &rig.arms[side];
                let trunk = Trunk::of(&rig, &p);
                let hand = trunk.chest.mul(&Xf::of(&p[arm.clavicle])).mul(&Xf::of(&p[arm.upper])).mul(&Xf::of(&p[arm.lower])).mul(&Xf::of(&p[arm.hand]));
                let r = hand.r * arm.own[1].inverse();
                // the fingers point down and close toward the body, so the handle hangs in them
                assert!((r * Vec3::X).y < -0.85, "{seed} {bag:?}: the hand points {}", r * Vec3::X);
                let inward = trunk.body.inverse() * (r * Vec3::Y);
                assert!(inward.x * arm.sg < -0.8, "{seed} {bag:?}: the palm looks {inward}");
            }
        }
    }
}

#[test]
fn a_phone_is_looked_at_and_a_call_is_at_the_ear() {
    for seed in 1..12 {
        let m = somebody(seed);
        let rig = Rig::new(m).unwrap();
        for clip in ["idle", "walk"] {
            let mut p = pose(m, clip, 0.3);
            let h = Held::with(Thing::Phone.bit(), seed as u32);
            arms(&rig, &h, &mut p);
            let at = places(&rig, &h, &p)[0].1;
            let trunk = Trunk::of(&rig, &p);
            let head = trunk.chest.mul(&Xf::of(&p[rig.neck])).mul(&Xf::of(&p[rig.head])).t;
            let eyes = head + trunk.body * Vec3::new(0.0, 0.08, 0.09) * rig.k;
            let to = eyes - at.w_axis.truncate();
            assert!((0.2..0.55).contains(&(to.length() / rig.k)), "{seed}: {} m from the eyes", to.length());
            assert!(at.z_axis.truncate().normalize().dot(to.normalize()) > 0.9, "{seed}: the screen looks elsewhere");
            let mut p = pose(m, clip, 0.3);
            let h = Held::with(Thing::Call.bit(), seed as u32);
            arms(&rig, &h, &mut p);
            let at = places(&rig, &h, &p)[0].1.w_axis.truncate();
            assert!((at - head).length() < 0.19 * rig.k, "{seed}: {} m from the head", (at - head).length());
            // (and it stays there, its glass to the cheek, when the head turns to look at somebody)
            for turn in [-0.5f32, 0.5] {
                let mut p = p.clone();
                p[rig.head].r = (p[rig.head].r * Quat::from_rotation_y(turn)).normalize();
                with_the_head(&rig, &h, &mut p);
                let at = places(&rig, &h, &p)[0].1;
                let trunk = Trunk::of(&rig, &p);
                let head = trunk.chest.mul(&Xf::of(&p[rig.neck])).mul(&Xf::of(&p[rig.head]));
                let way = head.r.inverse() * at.z_axis.truncate().normalize();
                let off = (at.w_axis.truncate() - head.t).length();
                assert!(off < 0.20 * rig.k && way.x.abs() > 0.75, "{seed}, head turned {turn}: {off} m from it, the glass looks along {way}");
            }
        }
    }
}

#[test]
fn the_hand_without_the_phone_hangs() {
    let m = somebody(12);
    let rig = Rig::new(m).unwrap();
    let mut folded = 0;
    for clip in m.clips.iter().map(|c| c.name.as_str()).filter(|n| n.contains("idle")) {
        for i in 0..6 {
            let mut p = pose(m, clip, i as f32 / 6.0);
            let place = |p: &[Trs]| {
                let trunk = Trunk::of(&rig, p);
                rig.arms.each_ref().map(|arm| {
                    let up = trunk.chest.mul(&Xf::of(&p[arm.clavicle])).mul(&Xf::of(&p[arm.upper]));
                    let hand = up.mul(&Xf::of(&p[arm.lower])).mul(&Xf::of(&p[arm.hand]));
                    let q = trunk.body.inverse() * (hand.t - trunk.chest.t) + trunk.from;
                    before_body(Vec3::new(q.x * arm.sg, q.y, q.z), arm.shoulder.x.abs(), rig.front)
                })
            };
            let h = Held::with(Thing::Phone.bit(), 5);
            let free = 1 - h.hand[Thing::Phone as usize] as usize;
            let was = place(&p)[free];
            arms(&rig, &h, &mut p);
            let now = place(&p)[free];
            folded += (was > 0.9) as usize;
            assert!(now <= was + 1e-3 && (was < 0.9 || now < 0.1), "{clip}: before the body {was:.2}, then {now:.2}");
        }
    }
    assert!(folded > 0, "no way of standing has the hands folded");
}

#[test]
fn whoever_changes_bodies_keeps_what_they_have() {
    let far = somebody(5);
    let near = model_of(json!({"seed": 5, "detail": "standard"}));
    let mut w = World::default();
    let set = Thing::Umbrella.bit() | Thing::Backpack.bit();
    let mut ats = vec![];
    for (name, m) in [("far", far), ("near", near)] {
        w.begin();
        w.meet(7, 0, (set, 5, None), name, m, 0.016);
        let mut p = pose(m, "idle", 0.0);
        w.arms(7, name, &mut p);
        let at = w.places(7, name, &p).unwrap();
        assert_eq!(at.len(), 2);
        ats.push(at[0].1.w_axis.truncate());
        w.keep(7, name, Some(at));
        assert_eq!(w.held[&7].w(Thing::Umbrella), 1.0);
    }
    assert!((ats[0] - ats[1]).length() < 0.03, "{ats:?}");
    w.begin();
    w.begin();
    assert!(!w.has(7));
}

fn normal(n: u32) -> Vec3 {
    Vec3::from([0, 8, 16].map(|k| (n >> k & 255) as u8 as i8 as f32 / 127.0))
}

#[test]
fn nobody_wears_a_bag_over_the_bag_of_their_clothes() {
    let m = model_of(json!({"seed": 1, "detail": "standard", "clothing": [{"garment": "hoodie"}, {"garment": "jeans"}, {"garment": "bag"}]}));
    assert!(Rig::new(m).unwrap().bagged && !Rig::new(somebody(5)).unwrap().bagged);
    let mut w = World::default();
    w.begin();
    w.meet(1, 0, (Thing::ShoulderBag.bit() | Thing::Phone.bit(), 1, None), "m", m, 0.016);
    assert_eq!(w.held[&1].set, Thing::Phone.bit());
}

#[test]
fn people_are_found_wherever_the_list_moves_them() {
    let mut list: Vec<crate::scene::Entity> = (0..1000).map(|id| crate::scene::Entity { id, ..Default::default() }).collect();
    let mut w = World::default();
    for id in [5, 400, 999] {
        w.held.insert(id, Held { slot: id as usize, ..Held::with(1, id) });
    }
    list.drain(100..350);
    list.remove(3);
    w.find(&list);
    for id in [5, 400, 999] {
        assert_eq!(list[w.held[&id].slot].id, id);
    }
    list.pop();
    w.find(&list);
    assert!(list.get(w.held[&999].slot).is_none());
}

/// Triangles look the way their normals do, and nothing is out of size.
#[test]
fn the_models_are_sound() {
    let rig = Rig::new(somebody(3)).unwrap();
    let mut all = vec![("far umbrella".to_string(), models::umbrella(0, false))];
    for t in Thing::ALL {
        for k in 0..models::kinds(t) {
            all.push((format!("{} {k}", t.name()), models::make(t, k, Some(&rig))));
        }
    }
    let mut bad = vec![];
    for (n, m) in &all {
        let tris = m.indices.len() / 3;
        println!("{n}: {} vertices, {tris} triangles", m.vertices.len());
        assert!(tris > 10 && m.vertices.len() < 2500, "{n}");
        let at = |i: u32| Vec3::from(m.vertices[i as usize].pos);
        let mut wrong = 0.0;
        let mut area = 0.0;
        for t in m.indices.chunks_exact(3) {
            let c = (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0]));
            let nrm: Vec3 = t.iter().map(|i| normal(m.vertices[*i as usize].normal)).sum();
            assert!(c.is_finite() && nrm.is_finite());
            area += c.length();
            if c.dot(nrm) < 0.0 {
                wrong += c.length();
            }
        }
        if wrong > area * 0.02 {
            bad.push(format!("{n}: {:.0}% inside out", wrong / area * 100.0));
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// People with things, for looking at: `HAS="umbrella backpack,phone" CLIPS=idle,walk SEEDS=1,2,3 VIEWS=30,120 SIZE=300
/// SHEET=/tmp/carry.png cargo test carry_sheet -- --ignored`. A row for each set and clip, a column for each person and view.
#[test]
#[ignore]
fn carry_sheet() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let sets: Vec<u16> = env("HAS", "umbrella shopping_bag,phone backpack").split(',').map(|s| parse(&json!(s.split(' ').collect::<Vec<_>>())).0).collect();
    let clips = env("CLIPS", "idle,walk");
    let seeds: Vec<u64> = env("SEEDS", "1,2,3").split(',').map(|s| s.parse().unwrap()).collect();
    let views: Vec<f32> = env("VIEWS", "30,120").split(',').map(|s| s.parse::<f32>().unwrap().to_radians()).collect();
    let size: usize = env("SIZE", "300").parse().unwrap();
    let (tall, detail, at) = (env("TALL", "2.35").parse::<f32>().unwrap(), env("DETAIL", "crowd"), env("AT", "0.2").parse::<f32>().unwrap());
    let rows: Vec<(u16, &str)> = sets.iter().flat_map(|s| clips.split(',').map(move |c| (*s, c))).collect();
    let (w, h) = (size * seeds.len() * views.len(), size * rows.len());
    let mut sh = Sheet { w, h, px: vec![[205, 210, 215]; w * h], z: vec![f32::MIN; w * h] };
    for (c, seed) in seeds.iter().enumerate() {
        let mut who: serde_json::Value = serde_json::from_str(&env("PROFILE", "{}")).unwrap();
        (who["seed"], who["detail"]) = (json!(seed), json!(detail));
        let m = model_of(who);
        let rig = Rig::new(m).unwrap();
        for (r, (set, clip)) in rows.iter().enumerate() {
            let mut p = pose(m, clip, at);
            let held = Held::with(*set, *seed as u32);
            arms(&rig, &held, &mut p);
            let mut verts = vec![];
            m.skin(&p, &mut verts);
            let mut tris = m.rest.indices.clone();
            for (t, x) in places(&rig, &held, &p) {
                let n = models::kinds(t);
                let mesh = models::make(t, (chance(*seed as u32, 20 + t as u32) * n as f32) as usize % n, Some(&rig));
                let c = Vec3::from(tint(t, *seed as u32));
                let first = verts.len() as u32;
                verts.extend(mesh.vertices.iter().map(|v| {
                    let own = [v.color & 255, v.color >> 8 & 255, v.color >> 16 & 255].map(|c| c as f32 / 255.0);
                    let c = (Vec3::from(own) * Vec3::ONE.lerp(c, (v.color >> 24) as f32 / 255.0)).to_array().map(|c| (c * 255.0) as u32);
                    crate::treegen::Vertex { pos: x.transform_point3(Vec3::from(v.pos)).to_array(), color: c[0] | c[1] << 8 | c[2] << 16, ..*v }
                }));
                tris.extend(mesh.indices.iter().map(|i| i + first));
            }
            for (k, v) in views.iter().enumerate() {
                sh.draw(&tris, &verts, ((c * views.len() + k) * size, r * size), size, *v, tall);
            }
        }
    }
    let raw: Vec<u8> = sh.px.iter().flatten().copied().collect();
    image::save_buffer(env("SHEET", "/tmp/carry.png"), &raw, w as u32, h as u32, image::ExtendedColorType::Rgb8).unwrap();
}

/// The figures of the far crowd hold their umbrella over their own head. `SHEET=/tmp/far.png` draws them.
#[test]
fn far_figures_stand_under_their_umbrellas() {
    let (w, h, size) = (6 * 300, 2 * 300, 300);
    let mut sh = Sheet { w, h, px: vec![[205, 210, 215]; w * h], z: vec![f32::MIN; w * h] };
    for k in 0..12 {
        let bare = crate::population::figures::mesh(k % 2 == 1, k / 2, 0);
        let mut m = crate::population::figures::mesh(k % 2 == 1, k / 2, 0);
        models::umbrella_over(&mut m, [0.33, 0.022, 0.028]);
        let head = bare.vertices.iter().map(|v| v.pos[1]).fold(f32::MIN, f32::max);
        let cloth: Vec<_> = m.vertices[bare.vertices.len()..].iter().map(|v| Vec3::from(v.pos)).filter(|p| p.y > head).collect();
        let (lo, hi) = cloth.iter().fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(*p), b.max(*p)));
        assert!(lo.x < -0.2 && hi.x > 0.2 && lo.z < -0.2 && hi.z > 0.2, "figure {k}: {lo} to {hi}, head at {head}");
        assert!(hi.y < head + 0.6, "figure {k}: {hi} is far above the head at {head}");
        assert!(m.indices.len() / 3 < bare.indices.len() / 3 + 200, "figure {k}: {} triangles, {} without", m.indices.len() / 3, bare.indices.len() / 3);
        sh.draw(&m.indices, &m.vertices, (k % 6 * size, k / 6 * size), size, [30f32, 120.0][k / 6].to_radians(), 2.35);
    }
    if let Ok(path) = std::env::var("SHEET") {
        let raw: Vec<u8> = sh.px.iter().flatten().copied().collect();
        image::save_buffer(path, &raw, w as u32, h as u32, image::ExtendedColorType::Rgb8).unwrap();
    }
}

/// What the things cost to make and to place, printed (a measurement).
#[test]
#[ignore]
fn carry_cost() {
    let ms = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed().as_secs_f64() * 1e3
    };
    for detail in ["crowd", "standard"] {
        let m = model_of(json!({"seed": 5, "detail": detail}));
        println!("{detail}: {} vertices, rig {:.2} ms", m.rest.vertices.len(), ms(&mut || _ = Rig::new(m)));
        let rig = Rig::new(m).unwrap();
        println!("  trunk {} triangles", rig.trunk.len());
        for t in Thing::ALL {
            let mut tris = 0;
            let took = ms(&mut || tris = models::make(t, 0, Some(&rig)).indices.len() / 3);
            println!("  {:14} {took:7.3} ms {tris} triangles", t.name());
        }
        let p = pose(m, "walk", 0.3);
        let set = Thing::Umbrella.bit() | Thing::Phone.bit() | Thing::Backpack.bit();
        let h = Held::with(set, 5);
        let n = 4000;
        let mut q = p.clone();
        println!("  arms {:.2} us", ms(&mut || for _ in 0..n { q.copy_from_slice(&p); arms(&rig, &h, &mut q) }) * 1e3 / n as f64);
        println!("  places {:.2} us", ms(&mut || for _ in 0..n { std::hint::black_box(places(&rig, &h, &q)); }) * 1e3 / n as f64);
    }
    let n = 100_000;
    let v = json!(["umbrella", "backpack"]);
    println!("parse {:.3} us", ms(&mut || for _ in 0..n { std::hint::black_box(parse(std::hint::black_box(&v))); }) * 1e3 / n as f64);
    println!("name {:.3} us", ms(&mut || for i in 0..n { std::hint::black_box(mesh_name(Thing::Backpack, i, "characters/cache/0123456789abcdef.glb")); }) * 1e3 / n as f64);
    println!("tint {:.3} us", ms(&mut || for i in 0..n { std::hint::black_box(tint(Thing::Backpack, i as u32)); }) * 1e3 / n as f64);
}

/// The straps of a backpack lie on whatever is worn while somebody stands and walks: not under it, and not above it.
#[test]
fn straps_lie_on_the_shoulders_of_a_jacket() {
    let mut bad = vec![];
    let some = [(3u64, "standard", "jacket"), (8, "crowd", "sweater"), (21, "crowd", "suit"), (21, "standard", "suit")];
    for (seed, detail, top) in some.into_iter().chain((1..15).flat_map(|s| [(s, "crowd", "tshirt"), (s, "crowd", "jacket")])) {
        let m = model_of(json!({"seed": seed, "detail": detail, "year": 2020, "clothing": [top, "jeans", "shoes"]}));
        let rig = Rig::new(m).unwrap();
        // (long hair is raised over a strap when it is drawn, see `straps`)
        let hair: Vec<_> = m.prims.iter().filter(|p| p.material.contains("hair") || p.material.contains("strand")).map(|p| p.start..p.start + p.count).collect();
        let pack = models::make(Thing::Backpack, 0, Some(&rig));
        let (s, k) = (rig.shoulder(), rig.k);
        // (the upper face of what lies on top of the shoulders, before the sack, and the way it looks)
        let over: Vec<(Vec3, Vec3)> = pack.vertices.iter().map(|v| (Vec3::from(v.pos), normal(v.normal).normalize())).filter(|(p, n)| n.y > 0.6 && p.y > s.y - 0.03 * k && p.z > rig.back + 0.03 * k).collect();
        assert!(over.len() > 20, "{top}: {} places", over.len());
        for (clip, t) in [("idle", 0.3), ("walk", 0.0), ("walk", 0.25), ("walk", 0.5), ("walk", 0.75)] {
            let p = pose(m, clip, t);
            let mut skin = vec![];
            m.skin(&p, &mut skin);
            let x = places(&rig, &Held::with(Thing::Backpack.bit(), 1), &p)[0].1;
            let low = x.transform_point3(s).y - 0.15;
            let cloth: Vec<[Vec3; 3]> = m.rest.indices.chunks_exact(3).filter(|t| !hair.iter().any(|h| h.contains(&t[0]))).map(|t| [t[0], t[1], t[2]].map(|i| Vec3::from(skin[i as usize].pos))).filter(|t| t[0].y > low && t[0].y < low + 0.3).collect();
            // (its edges may touch the cloth: a quarter to a half of it lay under, on some bodies. From 3 cm under it, how far out the outermost cloth is)
            let mut up: Vec<f32> = over.iter().map(|(q, n)| (x.transform_point3(*q), x.transform_vector3(*n))).map(|(q, n)| 0.03 - Rig::over(&cloth, q - n * 0.03, n, 0.06)).collect();
            up.sort_by(f32::total_cmp);
            let under = up.iter().filter(|d| **d < 0.0).count() as f32 / up.len() as f32;
            let high = up[up.len() * 9 / 10];
            println!("STRAP {seed} {detail} {top} {clip} {t}: {:.0} % under the cloth, {:.0} mm above it, {} places", under * 100.0, high * 1000.0, up.len());
            if under > 0.12 || high > 0.035 {
                bad.push(format!("{seed} {detail} {top} {clip} {t}: {:.0} % under, {:.0} mm above", under * 100.0, high * 1000.0));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}
