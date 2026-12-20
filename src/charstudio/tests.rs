//! Character Studio checks: shape, rig, blend shapes, clothes, determinism and profile errors.
//! Crowd detail keeps them quick (about a quarter of a second per person in release builds).

use super::human::{self, body, profile, Mat};
use glam::Vec3;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn resolve(v: Value) -> profile::Resolved {
    profile::resolve(&v).unwrap_or_else(|e| panic!("{v}: {e}"))
}

/// One dressed adult with jacket over shirt (layers), made once for the tests that only look.
fn person() -> &'static human::Character {
    static C: OnceLock<human::Character> = OnceLock::new();
    C.get_or_init(|| {
        human::generate(&resolve(json!({
            "seed": 11, "sex": "male", "age": 40, "detail": "crowd",
            "hair": {"style": "short"}, "facial_hair": "beard",
            "clothing": [{"garment": "shirt"}, {"garment": "jacket"}, {"garment": "trousers"}, {"garment": "shoes"}]
        })))
    })
}

fn tmp(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!("autbot_charstudio_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name).to_string_lossy().into_owned()
}

fn written(c: &human::Character, name: &str) -> String {
    let p = tmp(name);
    std::fs::write(&p, human::glb::write(c)).unwrap();
    p
}

#[test]
fn the_body_is_closed_and_within_budget() {
    let c = person();
    let s = &c.stats;
    // surface nets on a closed field give a closed surface; the few open edges are where simplification or the
    // face lock meet (a hair's width each); clothes hide skin, which is a separate count
    assert!(s.open_edges * 500 < s.skin_edges, "open edges {} of {}", s.open_edges, s.skin_edges);
    assert!(s.vertices < 45_000, "crowd budget: {} vertices", s.vertices);
    assert!(s.body_vertices > 6_000, "too coarse: {} body vertices", s.body_vertices);
    for p in &c.pieces {
        assert!(p.pos.iter().all(|v| v.is_finite()), "{}: a vertex is not finite", p.name);
        assert!(p.tris.iter().flatten().all(|&i| (i as usize) < p.pos.len()), "{}: a triangle points past the vertices", p.name);
    }
}

#[test]
fn skin_weights_sum_to_one() {
    for p in &person().pieces {
        if p.weights.is_empty() {
            assert_eq!(p.bone.len(), p.pos.len(), "{}: neither weights nor a bone per vertex", p.name);
            continue;
        }
        assert_eq!(p.weights.len(), p.pos.len(), "{}", p.name);
        for (i, w) in p.weights.iter().enumerate() {
            let n = w.n as usize;
            assert!((1..=4).contains(&n), "{} vertex {i}: {n} influences", p.name);
            let sum: f32 = w.w[..n].iter().sum();
            assert!((sum - 1.0).abs() < 1e-3, "{} vertex {i}: weights sum to {sum}", p.name);
        }
    }
}

#[test]
fn the_skeleton_maps_to_a_humanoid_and_clips_retarget() {
    let tall = written(person(), "tall.glb");
    let child = human::generate(&resolve(json!({"seed": 4, "age": 8, "detail": "crowd"})));
    let small = written(&child, "child.glb");
    let a = crate::anim::load(&tall).unwrap();
    let b = crate::anim::load(&small).unwrap();
    let (sa, sb) = (a.skeleton(), b.skeleton());
    let (ma, mb) = (crate::skeleton::detect(&sa), crate::skeleton::detect(&sb));
    assert!(ma.is_humanoid() && ma.has_arms(), "not a humanoid: {:?}", ma.to_json(&sa));
    assert_eq!(ma.convention, "unreal");
    for bone in ["hips", "spine", "chest", "neck", "head", "upper_arm_l", "lower_arm_r", "hand_l", "upper_leg_r", "foot_l"] {
        assert!(ma.get(bone).is_some(), "{bone} not mapped");
    }
    for clip in ["idle", "walk", "run"] {
        assert!(a.clip(clip).is_some(), "no {clip} clip");
    }
    // the adult's walk on the child: every key finite, and the child's skin follows without NaNs
    let baked = crate::retarget::bake(&a, &ma, &b, &mb, Some(&["walk".to_string()])).unwrap();
    let clip = baked[0].clip();
    let m = b.with_clips(vec![clip]);
    let mut verts = vec![];
    for k in 0..12 {
        let pose = m.pose(Some(0), k as f32 * 0.09);
        assert!(pose.iter().all(|t| t.r.is_finite() && t.t.is_finite()), "pose {k} has a NaN");
        m.skin(&pose, &mut verts);
        assert!(verts.iter().all(|v| v.pos.iter().all(|x| x.is_finite())), "skinned vertex NaN at key {k}");
    }
}

#[test]
fn the_twist_bones_spread_a_forearm_roll() {
    let path = written(person(), "twist.glb");
    let m = crate::anim::load(&path).unwrap();
    let node = |n: &str| m.names.iter().position(|x| x == n).unwrap_or_else(|| panic!("no {n}"));
    let (hand, tw, ua, utw) = (node("hand_l"), node("lowerarm_twist_01_l"), node("upperarm_l"), node("upperarm_twist_01_l"));
    let rest = m.rest_pose().to_vec();
    let world = m.skeleton().world(&rest);
    let along = (world[hand].point(Vec3::ZERO) - world[node("lowerarm_l")].point(Vec3::ZERO)).normalize();
    let up_along = (world[node("lowerarm_l")].point(Vec3::ZERO) - world[ua].point(Vec3::ZERO)).normalize();
    let mut pose = rest.clone();
    pose[hand].r = glam::Quat::from_axis_angle(along, 1.2) * rest[hand].r;
    pose[ua].r = glam::Quat::from_axis_angle(up_along, 0.8) * rest[ua].r;
    let t = m.twisted(&pose).expect("the generated rig has twist bones");
    let angle = |n: usize| (rest[n].r.inverse() * t[n].r).to_axis_angle().1;
    // the forearm twist bone takes half the hand's roll; the upper arm's undoes half its parent's
    assert!((angle(tw) - 0.6).abs() < 0.05, "forearm twist turned {}", angle(tw));
    assert!((angle(utw) - 0.4).abs() < 0.05, "upper arm twist turned {}", angle(utw));
    // a swing (no roll) leaves the twist bones alone
    let side = along.any_orthonormal_vector();
    let mut swing = rest.clone();
    swing[hand].r = glam::Quat::from_axis_angle(side, 0.9) * rest[hand].r;
    let t2 = m.twisted(&swing).unwrap();
    assert!((rest[tw].r.inverse() * t2[tw].r).to_axis_angle().1 < 0.02);
}

#[test]
fn blend_shapes_are_named_for_lip_sync_and_expressions() {
    let path = written(person(), "morph.glb");
    let m = crate::anim::load(&path).unwrap();
    for n in ["blink_l", "blink_r", "jaw_open", "smile", "frown", "brow_up", "brow_down", "brow_inner_up", "cheek_raise", "sneer", "eyes_wide", "eyes_narrow", "smile_left"] {
        assert!(!m.morph_targets(n).is_empty(), "no blend shape {n}");
    }
    // the cinematics visemes, and the short names a person might use for them
    for v in ["sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "ih", "oh", "ou"] {
        assert!(m.morph_names.iter().any(|x| x == v) || v == "sil", "no viseme {v}");
    }
    for (alias, to) in [("mbp", "PP"), ("fv", "FF"), ("th", "TH"), ("ee", "E"), ("oo", "ou")] {
        assert_eq!(human::face::alias(alias), Some(to));
    }
    // a blend shape moves the face and nothing far from it
    let c = person();
    let jaw = c.morphs.iter().find(|x| x.name == "jaw_open").unwrap();
    let skin = c.pieces.iter().position(|p| p.name == "skin").unwrap();
    let head = c.body.at("head");
    let d = &jaw.deltas[skin];
    assert!(d.len() > 200, "jaw_open moves {} vertices", d.len());
    assert!(d.iter().all(|(i, _, _)| (c.pieces[skin].pos[*i as usize] - head).length() < 0.4), "jaw_open moves a vertex far from the head");
}

#[test]
fn clothes_stay_outside_the_body_and_in_their_layers() {
    let c = person();
    let mut checked = 0;
    for p in &c.pieces {
        if !matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_)) {
            continue;
        }
        for (i, v) in p.pos.iter().enumerate() {
            let d = human::body_distance(&c.body, *v);
            assert!(d > -0.003, "{} vertex {i} is {:.1} mm inside the body", p.name, -d * 1000.0);
            checked += 1;
        }
    }
    assert!(checked > 2500, "only {checked} clothing vertices checked");
    // other bodies too: a heavy woman in a dress and jacket, a thin boy in shorts and a t-shirt
    for prof in [
        json!({"seed": 3, "sex": "female", "age": 55, "weight": 0.9, "detail": "crowd", "clothing": [{"garment": "dress"}, {"garment": "jacket"}, {"garment": "boots"}]}),
        json!({"seed": 17, "sex": "male", "age": 15, "weight": 0.15, "detail": "crowd", "clothing": [{"garment": "tshirt"}, {"garment": "shorts"}, {"garment": "shoes"}, {"garment": "hat"}]}),
    ] {
        let o = human::generate(&resolve(prof));
        for p in o.pieces.iter().filter(|p| matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_))) {
            for (i, v) in p.pos.iter().enumerate() {
                let d = human::body_distance(&o.body, *v);
                assert!(d > -0.003, "{} vertex {i} is {:.1} mm inside the body", p.name, -d * 1000.0);
            }
        }
    }
    // the jacket lies over the shirt wherever both cover the same skin
    let by = |n: &str| c.pieces.iter().find(|p| p.name == n).unwrap();
    let (shirt, jacket) = (by("shirt"), by("jacket"));
    let mut under = std::collections::HashMap::new();
    for (i, s) in shirt.source.iter().enumerate() {
        if *s != u32::MAX {
            under.insert(*s, human::body_distance(&c.body, shirt.pos[i]));
        }
    }
    let mut both = 0;
    for (i, s) in jacket.source.iter().enumerate() {
        if let Some(d_shirt) = under.get(s) {
            let d_jacket = human::body_distance(&c.body, jacket.pos[i]);
            assert!(d_jacket >= d_shirt - 0.0015, "jacket vertex {i} ({:.1} mm out) is under the shirt ({:.1} mm)", d_jacket * 1000.0, d_shirt * 1000.0);
            both += 1;
        }
    }
    assert!(both > 100, "jacket and shirt share only {both} vertices");
}

#[test]
fn sliders_move_the_body_the_way_they_say() {
    let b = |v: Value| body::build(&resolve(v));
    let base = json!({"seed": 9, "sex": "female", "age": 35});
    let with = |k: &str, x: Value| {
        let mut o = base.clone();
        o[k] = x;
        o
    };
    let head = |v: Value| b(v).at("head").y;
    let (h1, h2, h3) = (head(with("height", json!(1.55))), head(with("height", json!(1.7))), head(with("height", json!(1.9))));
    assert!(h1 < h2 && h2 < h3, "height: {h1} {h2} {h3}");
    let belly = |w: f64| {
        let bd = b(with("weight", json!(w)));
        bd.dist_with(bd.at("spine_01") + Vec3::Z * 0.3, None)
    };
    let (w1, w2, w3) = (belly(0.1), belly(0.5), belly(0.95));
    assert!(w1 > w2 && w2 > w3, "weight: room in front of the belly {w1} {w2} {w3}");
    let leg = |x: f64| {
        let mut o = base.clone();
        o["body"] = json!({"leg_length": x});
        let bd = b(o);
        (bd.at("thigh_l") - bd.at("foot_l")).length() / bd.marks.height
    };
    assert!(leg(-1.0) < leg(0.0) && leg(0.0) < leg(1.0), "leg_length");
    // a child is shorter than an adult, an adult man taller than an adult woman, on average
    let tall = |sex: &str, age: f64| profile::default_height(if sex == "m" { 1.0 } else { 0.0 }, age as f32);
    assert!(tall("f", 6.0) < tall("f", 14.0) && tall("f", 14.0) < tall("f", 30.0));
    assert!(tall("f", 30.0) < tall("m", 30.0));
}

#[test]
fn the_same_seed_makes_the_same_person() {
    let r = resolve(json!({"seed": 5, "detail": "crowd"}));
    assert_eq!(r.hash(), resolve(json!({"seed": 5, "detail": "crowd"})).hash());
    assert_ne!(r.hash(), resolve(json!({"seed": 6, "detail": "crowd"})).hash());
    let a = human::glb::write(&human::generate(&r));
    let b = human::glb::write(&human::generate(&r));
    assert!(a == b, "two builds of one profile differ");
    // presets resolve, and a preset plus a change differs from the preset
    for (n, _, _) in profile::presets() {
        resolve(json!({"preset": n}));
    }
    assert_ne!(resolve(json!({"preset": "ruth"})).hash(), resolve(json!({"preset": "ruth", "age": 60})).hash());
}

#[test]
fn bad_profiles_say_what_is_wrong() {
    let err = |v: Value| profile::resolve(&v).err().unwrap_or_else(|| panic!("{v} was accepted"));
    assert!(err(json!({"agee": 30})).contains("did you mean 'age'"));
    assert!(err(json!({"age": 300})).contains("age"));
    assert!(err(json!({"hair": {"style": "mohawk"}})).contains("style"));
    assert!(err(json!({"clothing": [{"garment": "cape"}]})).contains("cape"));
    assert!(err(json!({"clothing": [{"garment": "dress"}, {"garment": "jeans"}]})).contains("dress"));
    assert!(err(json!({"face": {"jaw_width": 4}})).contains("jaw_width"));
    assert!(err(json!({"preset": "rut"})).contains("ruth"));
    assert!(err(json!("Ruth")).contains("object"));
}

#[test]
fn the_tools_are_registered() {
    for t in ["create_character", "character_presets", "edit_character", "character_profile"] {
        assert!(crate::tools::find(t).is_some(), "{t} missing");
    }
    // the resident pool covers both sexes, four age bands and three skin bands
    let a = super::resident_profile(true, 30.0, 0.9, 3);
    let b = super::resident_profile(false, 30.0, 0.9, 3);
    assert_ne!(a["seed"], b["seed"]);
    resolve(a);
}
