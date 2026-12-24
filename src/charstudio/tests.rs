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
}

#[test]
fn residents_dress_for_who_they_are_and_what_they_do() {
    use super::{resident_look, RESIDENT_MODELS};
    // every look is a profile the generator takes
    let jobs = ["police officer", "nurse", "builder", "cook", "cashier", "farmer", "mechanic", "firefighter", "manager", "office worker", "unemployed", "student"];
    let mut kinds = std::collections::HashSet::new();
    for id in 0..400u32 {
        let l = resident_look(id % 2 == 0, (id * 7 % 90) as f32, (id % 10) as f32 / 10.0, id, jobs[id as usize % jobs.len()], if id % 9 == 0 { "elite" } else { "middle" }, id % 3 != 0, id % 5 == 0);
        if kinds.insert(l) {
            resolve(l.profile());
        }
    }
    assert!(kinds.len() > RESIDENT_MODELS, "more looks than models are kept: {}", kinds.len());
    // at work in uniform, at home not; a stand-in is of the same sex and not a child for a grown-up
    let on = resident_look(false, 40.0, 0.3, 5, "police officer", "middle", true, false);
    let off = resident_look(false, 40.0, 0.3, 5, "police officer", "middle", false, false);
    assert_ne!(on.outfit, off.outfit);
    assert_eq!(on.distance(&on), Some(0));
    assert!(on.distance(&off).unwrap() > 0);
    let child = resident_look(false, 8.0, 0.3, 5, "student", "middle", false, false);
    let woman = resident_look(true, 40.0, 0.3, 5, "police officer", "middle", true, false);
    assert!(on.distance(&child).is_none() && on.distance(&woman).is_none());
}

/// Ruth's look (dress under an open cardigan), made once for the neckline checks.
fn ruth() -> &'static human::Character {
    static C: OnceLock<human::Character> = OnceLock::new();
    C.get_or_init(|| human::generate(&resolve(json!({"preset": "ruth", "detail": "crowd"}))))
}

#[test]
fn a_v_neck_closes_downwards_and_leaves_no_gap_to_the_skin() {
    let c = ruth();
    let m = &c.body.marks;
    let h = m.height;
    let neck = c.body.at("neck_01");
    let jacket = c.pieces.iter().find(|p| p.name == "jacket").expect("Ruth wears a cardigan");
    // the opening's half width at a depth below the neck: the nearest jacket vertex to the middle, in front
    let half = |depth: f32| -> f32 {
        jacket.pos.iter().filter(|p| p.z > neck.z && (neck.y - depth * h - p.y).abs() < 0.006 * h).map(|p| p.x.abs()).fold(f32::MAX, f32::min)
    };
    let (a, b, c2, closed) = (half(0.035), half(0.07), half(0.1), half(0.16));
    assert!(a > b && b > c2, "the V must narrow downwards: half widths {a:.3} {b:.3} {c2:.3} m");
    assert!(closed < 0.012 * h, "below its point the cardigan is closed: {closed:.3} m");
    // every edge of every garment lies over something: its skin is still there, or a garment beneath covers it
    // (a hidden patch of skin with nothing over it is a hole into the body, which renders as a dark band)
    let skin = c.pieces.iter().find(|p| p.name == "skin").unwrap();
    let mut kept = vec![false; skin.pos.len()];
    for t in &skin.tris {
        for &v in t {
            kept[v as usize] = true;
        }
    }
    let cloth: Vec<&human::Piece> = c.pieces.iter().filter(|p| matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_)) && !p.source.is_empty()).collect();
    let mut covered_by = vec![0u32; skin.pos.len()];
    for p in &cloth {
        for &s in &p.source {
            if s != u32::MAX {
                covered_by[s as usize] += 1;
            }
        }
    }
    for p in &cloth {
        let mut count = std::collections::HashMap::new();
        for t in &p.tris {
            for k in 0..3 {
                let (x, y) = (t[k], t[(k + 1) % 3]);
                *count.entry((x.min(y), x.max(y))).or_insert(0) += 1;
            }
        }
        let mut bad = 0;
        let mut total = 0;
        for ((x, y), n) in count {
            if n != 1 {
                continue;
            }
            for v in [x, y] {
                let Some(&s) = p.source.get(v as usize).filter(|s| **s != u32::MAX) else { continue };
                total += 1;
                if !kept[s as usize] && covered_by[s as usize] < 2 {
                    bad += 1;
                }
            }
        }
        assert!(bad * 200 <= total, "{}: {bad} of {total} edge vertices lie over a hole", p.name);
    }
    // the rolled edges are the garment's colour, not a dark outline
    for p in &cloth {
        let n = p.source.len().min(p.col.len());
        let lum = |c: &[f32; 4]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let mean = p.col[..n].iter().map(lum).sum::<f32>() / n.max(1) as f32;
        let darkest = p.col[..n].iter().map(lum).fold(f32::MAX, f32::min);
        assert!(darkest > mean * 0.55, "{}: a vertex is far darker than the cloth ({darkest} against {mean})", p.name);
    }
}

/// The probe light of the global illumination (shaders/gi_update.wgsl) for a ray's traced bounce: `gi_bounce`
/// above 1 adds grey light at the bounce's brightness (it used to multiply the bounce's own colour).
fn gi_probe(sky: [f32; 3], traced: [f32; 3], bounce: f32, neutral: bool) -> [f32; 3] {
    let lum = 0.2126 * traced[0] + 0.7152 * traced[1] + 0.0722 * traced[2];
    [0, 1, 2].map(|i| sky[i] + if neutral { traced[i] + lum * (bounce - 1.0) } else { traced[i] * bounce })
}

fn hue_deg(c: [f32; 3]) -> f32 {
    // (hue of the colour as displayed: sRGB-ish gamma, then HSV)
    let c = c.map(|x| x.max(0.0).powf(1.0 / 2.2));
    let (mx, mn) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = (mx - mn).max(1e-6);
    let h = if mx == c[0] { ((c[1] - c[2]) / d).rem_euclid(6.0) } else if mx == c[1] { (c[2] - c[0]) / d + 2.0 } else { (c[0] - c[1]) / d + 4.0 };
    h * 60.0
}

#[test]
fn skin_stays_skin_coloured_in_the_green_light_under_trees() {
    // a woodland's shade: a little blue sky through the gaps, the rest bounced off leaves and grass, as the GI
    // probes see it (the default gi_bounce is 2)
    let sky = [0.19, 0.25, 0.35];
    let leaf = [0.08, 0.2, 0.04];
    let grass = [0.17, 0.2, 0.07];
    let traced = [0, 1, 2].map(|i| (leaf[i] + grass[i]) * 2.0);
    let old = gi_probe(sky, traced, 2.0, false);
    let new = gi_probe(sky, traced, 2.0, true);
    let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    assert!((lum(old) - lum(new)).abs() < 1e-4, "the change keeps the light's brightness");
    for (tone, mel, red) in profile::TONES.iter().map(|t| (t.0, t.1, t.2)) {
        let a = human::tone::albedo(mel, red);
        // the skin itself: red above green above blue, with blue well under green (fair skin is not pink-grey)
        assert!(a[0] > a[1] && a[1] > a[2] && a[2] < a[1] * 0.85, "{tone}: albedo {a:?}");
        let lit = [0, 1, 2].map(|i| a[i] * new[i]);
        let h = hue_deg(lit);
        assert!((5.0..42.0).contains(&h), "{tone}: skin under the canopy has hue {h:.0} (skin is about 10 to 40)");
    }
    // the old probe light turned fair skin yellow-green
    let fair = human::tone::albedo(0.1, 0.5);
    let h_old = hue_deg([0, 1, 2].map(|i| fair[i] * old[i]));
    assert!(h_old > 50.0, "the old light should reproduce the green cast (hue {h_old:.0})");
}

/// Ruth at the standard detail (2048 skin atlas), made once.
fn ruth_standard() -> &'static human::Character {
    static C: OnceLock<human::Character> = OnceLock::new();
    C.get_or_init(|| human::generate(&resolve(json!({"preset": "ruth"}))))
}

fn decode(im: &human::bake::Image) -> image::RgbaImage {
    image::load_from_memory(&im.bytes).unwrap_or_else(|e| panic!("{}: {e}", im.name)).to_rgba8()
}

#[test]
fn the_skin_uvs_fit_the_atlas_without_overlaps_and_the_face_gets_the_most_texels() {
    for c in [ruth(), ruth_standard()] {
        let skin = c.pieces.iter().find(|p| p.name == "skin").unwrap();
        assert_eq!(skin.uv.len(), skin.pos.len());
        assert!(skin.uv.iter().all(|u| (0.0..=1.0).contains(&u[0]) && (0.0..=1.0).contains(&u[1])), "a uv outside 0..1");
        let size = c.stats.texture_size as usize;
        // rasterise every triangle at the atlas size: no texel centre lies in two triangles that share no vertex
        let mut owner = vec![u32::MAX; size * size];
        let mut clashes = 0usize;
        let mut face_clashes = 0usize;
        let mut face_texels = 0usize;
        let mut face_area = 0.0f32;
        let hf = &c.body.marks.head;
        for (ti, t) in skin.tris.iter().enumerate() {
            let p = t.map(|v| glam::Vec2::from(skin.uv[v as usize]) * size as f32);
            let area = (p[1] - p[0]).perp_dot(p[2] - p[0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let cen = (skin.pos[t[0] as usize] + skin.pos[t[1] as usize] + skin.pos[t[2] as usize]) / 3.0;
            let q = hf.local(cen);
            let face = q.z > 0.0 && q.x.abs() < 0.25 && q.y > -0.5 && q.y < 0.35;
            if face {
                face_area += (skin.pos[t[1] as usize] - skin.pos[t[0] as usize]).cross(skin.pos[t[2] as usize] - skin.pos[t[0] as usize]).length() * 0.5;
            }
            let lo = p[0].min(p[1]).min(p[2]).max(glam::Vec2::ZERO);
            let hi = p[0].max(p[1]).max(p[2]).min(glam::Vec2::splat(size as f32 - 1.0));
            for y in lo.y as usize..=hi.y as usize {
                for x in lo.x as usize..=hi.x as usize {
                    let c2 = glam::Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = (p[1] - c2).perp_dot(p[2] - c2) / area;
                    let w1 = (p[2] - c2).perp_dot(p[0] - c2) / area;
                    if w0 < 0.0 || w1 < 0.0 || w0 + w1 > 1.0 {
                        continue;
                    }
                    if face {
                        face_texels += 1;
                    }
                    let o = &mut owner[y * size + x];
                    if *o != u32::MAX && !skin.tris[*o as usize].iter().any(|k| t.contains(k)) {
                        clashes += 1;
                        if face {
                            face_clashes += 1;
                        }
                    }
                    *o = ti as u32;
                }
            }
        }
        let used = owner.iter().filter(|o| **o != u32::MAX).count();
        assert_eq!(face_clashes, 0, "{}: texels of the face are shared by two triangles", c.stats.texture_size);
        assert!(clashes * 1000 <= used, "{}: {clashes} of {used} texels overlap", c.stats.texture_size);
        assert!(used * 100 >= size * size * 45, "the atlas is badly filled: {used} of {}", size * size);
        // texel density: the face's is the highest (texels per square centimetre)
        let face_density = face_texels as f32 / (face_area * 1e4);
        let body_area: f32 = skin.tris.iter().map(|t| (skin.pos[t[1] as usize] - skin.pos[t[0] as usize]).cross(skin.pos[t[2] as usize] - skin.pos[t[0] as usize]).length() * 0.5).sum();
        let mean_density = used as f32 / (body_area * 1e4);
        assert!(face_density > mean_density * 3.0, "the face gets {face_density:.0} texels/cm2 against {mean_density:.0} on average");
    }
}

#[test]
fn textures_have_their_sizes_and_the_same_seed_gives_the_same_bytes() {
    let crowd = ruth();
    let names: Vec<&str> = crowd.images.iter().map(|i| i.name).collect();
    for n in ["skin_albedo", "skin_normal", "skin_orm", "eye_albedo", "lash_strands"] {
        assert!(names.contains(&n), "missing {n}: {names:?}");
    }
    let side = |c: &human::Character, n: &str| decode(c.images.iter().find(|i| i.name == n).unwrap()).width();
    assert_eq!(side(crowd, "skin_albedo"), 512);
    assert_eq!(side(crowd, "eye_albedo"), 256);
    let std = ruth_standard();
    assert_eq!(side(std, "skin_normal"), 2048);
    assert_eq!(side(std, "eye_albedo"), 512);
    assert_eq!(human::bake::sizes("hero"), (4096, 1024));
    // deterministic
    let again = human::generate(&resolve(json!({"preset": "ruth", "detail": "crowd"})));
    for (a, b) in crowd.images.iter().zip(&again.images) {
        assert!(a.bytes == b.bytes, "{} differs between two builds", a.name);
    }
    // the skin albedo is skin-coloured on the face and the normal map is mostly flat with detail
    let alb = decode(std.images.iter().find(|i| i.name == "skin_albedo").unwrap());
    let nor = decode(std.images.iter().find(|i| i.name == "skin_normal").unwrap());
    let skin = std.pieces.iter().find(|p| p.name == "skin").unwrap();
    let hf = &std.body.marks.head;
    let (mut n, mut warm, mut bumpy) = (0, 0, 0);
    for (i, p) in skin.pos.iter().enumerate() {
        let q = hf.local(*p);
        if !(q.z > 0.05 && q.x.abs() < 0.2 && q.y > -0.1 && q.y < 0.3) {
            continue;
        }
        let uv = skin.uv[i];
        let (x, y) = ((uv[0] * 2048.0) as u32, (uv[1] * 2048.0) as u32);
        let a = alb.get_pixel(x.min(2047), y.min(2047));
        let nn = nor.get_pixel(x.min(2047), y.min(2047));
        n += 1;
        if a[0] > a[1] && a[1] > a[2] {
            warm += 1;
        }
        if (nn[0] as i32 - 128).abs() + (nn[1] as i32 - 128).abs() > 3 {
            bumpy += 1;
        }
    }
    assert!(n > 100 && warm * 10 >= n * 9, "forehead texels: {warm} of {n} are skin-coloured");
    assert!(bumpy * 3 >= n, "forehead texels: only {bumpy} of {n} have relief");
}

#[test]
fn wrinkles_deepen_with_age() {
    let depth = |age: f32| -> f32 {
        let r = resolve(json!({"seed": 3, "sex": "female", "age": age, "detail": "crowd", "skin": {"weathering": 0.2}}));
        let b = body::build(&r);
        let a = human::bake::wrinkle_age(&r);
        // the deepest groove over the forehead, the crow's feet and the cheeks
        let mut d = 0.0f32;
        for i in 0..60 {
            for j in 0..60 {
                let q = Vec3::new(-0.35 + 0.7 * i as f32 / 59.0, -0.45 + 0.85 * j as f32 / 59.0, 0.1);
                d = d.max(-human::bake::wrinkles(&b, q, a));
            }
        }
        d
    };
    let (young, mid, old) = (depth(22.0), depth(45.0), depth(78.0));
    assert!(young < mid && mid < old, "wrinkle depth by age: {young} {mid} {old}");
    assert!(old > 2.0 * young, "old skin is much more lined: {young} against {old}");
}

#[test]
fn the_eyes_have_their_parts() {
    let c = ruth_standard();
    let glb = gltf::Gltf::open(written(ruth(), "cornea.glb")).unwrap();
    let cornea = glb.materials().find(|m| m.name() == Some("cornea")).unwrap();
    assert_eq!(crate::scene::gltf_shading(&cornea).ext[0], 0.0026);
    for n in ["eyes", "cornea", "lashes", "teeth", "tear_line"] {
        assert!(c.pieces.iter().any(|p| p.name == n && !p.tris.is_empty()), "no {n}");
    }
    let eyes = c.pieces.iter().find(|p| p.name == "eyes").unwrap();
    assert!(eyes.uv.iter().all(|u| (0.0..=1.0).contains(&u[0]) && (0.0..=1.0).contains(&u[1])));
    // the eye texture: a black pupil in the middle, the iris (Ruth's are blue) round it, white towards the rim
    let img = decode(c.images.iter().find(|i| i.name == "eye_albedo").unwrap());
    let s = img.width() as f32;
    let at = |a: f32| {
        let r = a / std::f32::consts::PI * 0.5 * s;
        let mut sum = [0u32; 3];
        for k in 0..16 {
            let t = k as f32 / 16.0 * std::f32::consts::TAU;
            let p = img.get_pixel((s * 0.5 + r * t.cos()) as u32, (s * 0.5 + r * t.sin()) as u32);
            for ch in 0..3 {
                sum[ch] += p[ch] as u32;
            }
        }
        sum.map(|x| x / 16)
    };
    let (pupil, iris, sclera) = (at(0.05), at((human::bake::PUPIL_A + human::bake::IRIS_A) * 0.5), at(1.2));
    assert!(pupil.iter().all(|c| *c < 20), "pupil {pupil:?}");
    assert!(iris[2] > iris[0] && iris.iter().sum::<u32>() < sclera.iter().sum::<u32>(), "iris {iris:?} sclera {sclera:?}");
    assert!(sclera.iter().all(|c| *c > 150), "sclera {sclera:?}");
    // the lashes are alpha-tested strand cards
    let lash = decode(c.images.iter().find(|i| i.name == "lash_strands").unwrap());
    let cover = lash.pixels().filter(|p| p[3] > 100).count() as f32 / (lash.width() * lash.height()) as f32;
    assert!((0.08..0.6).contains(&cover), "lash coverage {cover}");
    // the lids close: the blink moves the upper lid down past the eye's middle
    let blink = c.morphs.iter().find(|m| m.name == "blink").unwrap();
    let skin = c.pieces.iter().position(|p| p.name == "skin").unwrap();
    let down = blink.deltas[skin].iter().map(|d| -d.1.y).fold(0.0f32, f32::max);
    let up = blink.deltas[skin].iter().map(|d| d.1.y).fold(0.0f32, f32::max);
    let m = &c.body.marks;
    let opening = 2.0 * (m.eye_r + 0.0019) * m.eye_open[2].sin();
    assert!(down + up > opening * 0.95, "the lids travel {down} + {up} m to close an opening of {opening} m");
}

#[test]
fn expressions_bring_their_lines() {
    let c = ruth();
    let skin = c.pieces.iter().position(|p| p.name == "skin").unwrap();
    let turn = |name: &str| -> f32 {
        let m = c.morphs.iter().find(|m| m.name == name).unwrap();
        m.deltas[skin].iter().map(|d| d.2.length()).sum::<f32>()
    };
    // the brow raise's normals change more than its smooth movement alone would: the forehead lines
    let b = &c.body;
    let fore = b.marks.head.p(0.0, 0.25, 0.12);
    let n = b.marks.head.dir(Vec3::Z);
    let line = (0..40).map(|k| human::face::expression_normal(b, "brow_up", fore + b.marks.head.dir(Vec3::Y) * (k as f32 * 0.001), n).length()).fold(0.0f32, f32::max);
    assert!(line > 0.05, "brow_up makes no forehead lines ({line})");
    assert!(turn("brow_up") > 0.0 && turn("smile") > 0.0 && turn("frown") > 0.0);
}

/// Generation time per detail, step by step (run alone: `cargo test --release --bin autbot generation_times -- --ignored --nocapture`).
#[test]
#[ignore]
fn generation_times() {
    for detail in ["crowd", "standard", "hero"] {
        for _ in 0..2 {
            let r = resolve(json!({"preset": "ruth", "detail": detail}));
            let t = std::time::Instant::now();
            let c = human::generate(&r);
            let g = t.elapsed().as_secs_f32() * 1000.0;
            let t = std::time::Instant::now();
            let bytes = human::glb::write(&c);
            let w = t.elapsed().as_secs_f32() * 1000.0;
            let steps: Vec<String> = c.stats.stages.iter().map(|(k, v)| format!("{k} {v:.0}")).collect();
            eprintln!("{detail}: {g:.0} ms + write {w:.0} ms; {} vertices, {} KB file, {} KB textures; {}", c.stats.vertices, bytes.len() / 1024, c.stats.texture_bytes / 1024, steps.join(", "));
        }
    }
}

#[test]
fn skin_lets_light_through_only_where_it_is_thin() {
    use crate::pbr::{skin_transmission, SKIN_SSS};
    let mfp = SKIN_SSS[0] * 0.25;
    let ss = |a: f32, b: f32, x: f32| {
        let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    // the weight before: any face up to 0.3 towards the sun, curvature from 18/m
    let old = |ndl: f32, gap: f32, curv: f32| (-(gap.max(0.005)) * 100.0 / mfp).exp() * (0.3 - ndl).clamp(0.0, 1.0) * ss(18.0, 35.0, curv);
    let new = |ndl: f32, gap: f32, curv: f32| skin_transmission(ndl, gap, curv, mfp, SKIN_SSS[3]);
    // the side of the neck under a bob, a little towards the sun and shaded by cards 4 mm off it, on a coarse
    // triangle whose screen-space curvature reads 28/m: it glowed red-orange
    let neck = (0.15, 0.0, 28.0);
    assert!(old(neck.0, neck.1, neck.2) > 0.01, "the old weight lit the neck: {}", old(neck.0, neck.1, neck.2));
    assert_eq!(new(neck.0, neck.1, neck.2), 0.0, "skin facing the sun in another thing's shadow lets no light through");
    // the throat under the chin, turned a little away: a broad part (a neck curves at about 20/m)
    assert!(new(-0.1, 0.006, 20.0) < 1e-4);
    // the skin under a cardigan's collar, 6 mm below it
    assert_eq!(new(0.2, 0.006, 30.0), 0.0);
    // an ear against the sun still glows red, and more than green would
    let ear = new(-0.6, 0.004, 60.0);
    assert!(ear > 0.1, "an ear against the sun lets light through: {ear}");
    assert!(skin_transmission(-0.6, 0.004, 60.0, SKIN_SSS[1] * 0.25, 1.0) < ear * 0.5);
    // the wrapped diffuse light of skin (lighting.wgsl skin_diffuse, written out): red wraps round the terminator by
    // the curvature. The screen-space estimate read 100/m and more on long triangles of the neck, which wrapped red
    // right round to faces turned from the sun; capped at an ear's 35/m it stays at the terminator.
    let wrap = |ndl: f32, curv: f32, c: usize| {
        let w = (SKIN_SSS[c] * SKIN_SSS[3] * (0.08 + curv * 0.012)).clamp(0.0, 1.0);
        ((ndl + w) / (1.0 + w)).clamp(0.0, 1.0).powf(1.0 + w)
    };
    assert!(wrap(-0.4, 150.0, 0) > 0.08 && wrap(-0.4, 150.0, 0) > 1.5 * wrap(-0.4, 150.0, 1), "the old glow");
    assert!(wrap(-0.4, 35.0, 0) < 0.04, "a neck turned from the sun stays dark: {}", wrap(-0.4, 35.0, 0));
    assert!(wrap(-0.05, 35.0, 0) > 2.0 * wrap(-0.05, 35.0, 1), "the terminator keeps its red");
    // the shadow's edge: reddened within the penumbra, not in its faint tail (lighting.wgsl skin_diffuse)
    let edge = |sh: f32, c: usize, curv: f32| {
        let w = (SKIN_SSS[c] * SKIN_SSS[3] * (0.08 + curv * 0.012)).clamp(0.0, 1.0);
        sh + (sh.powf(1.0 / (1.0 + 3.0 * w)) - sh) * ss(0.1, 0.4, sh)
    };
    let old_edge = |sh: f32, c: usize, curv: f32| sh.powf(1.0 / (1.0 + 3.0 * (SKIN_SSS[c] * SKIN_SSS[3] * (0.08 + curv * 0.012)).clamp(0.0, 1.0)));
    assert!(old_edge(0.05, 0, 35.0) > 0.25, "the old tail lifted red to {}", old_edge(0.05, 0, 35.0));
    assert!(edge(0.05, 0, 35.0) < 0.06, "the faint tail of a shadow stays dark: {}", edge(0.05, 0, 35.0));
    assert!(edge(0.5, 0, 35.0) > edge(0.5, 1, 35.0) + 0.1, "the penumbra keeps its red rim");
    assert!(include_str!("../../shaders/lighting.wgsl").contains("smoothstep(0.1, 0.4, shl)"), "skin_diffuse's edge changed: update the test");
    let ent = include_str!("../../shaders/entity.wgsl");
    assert!(ent.contains("max(length(fwidth(i.rel)), 1e-5), 35.0)"), "entity.wgsl no longer caps the curvature at 35/m");
    // the shader weighs it the same way, and reads the gap to the nearest occluder of the shadow map's texels
    let wgsl = include_str!("../../shaders/lighting.wgsl");
    assert!(wgsl.contains("let w = clamp(sss.rgb * sss.w * (0.08 + curv * 0.012), vec3f(0.0), vec3f(1.0));"), "skin_diffuse changed: update the test's copy");
    for s in ["clamp(-ndl_raw * 2.0, 0.0, 1.0) * s.sss.w * smoothstep(24.0, 40.0, s.coat.w)", "mix(zb, zmin, 0.75)"] {
        assert!(wgsl.contains(s), "lighting.wgsl no longer has `{s}`: keep pbr::skin_transmission in step");
    }
}

#[test]
fn hair_cards_fill_the_sides_and_carry_their_occlusion() {
    let c = ruth_standard();
    let hf = &c.body.marks.head;
    let cards = c.pieces.iter().find(|p| p.name == "hair_cards").expect("a bob has cards");
    // a bob: 760 cards at standard detail (8 points a strand, two vertices each, both faces), narrower than before
    let n = cards.pos.len() / 32;
    assert!((700..=800).contains(&n), "{n} cards");
    assert!(cards.pos.len() < 26_000, "{} card vertices", cards.pos.len());
    // beside the face (below the eyes, out from the cheeks) the hair is many narrow locks, not a few broad ribbons:
    // count the cards whose tips hang there (one face of each card; the tip's two vertices) and the 6 mm cells
    // their tips fall in (520 cards of 2 cm before: 281 tips there in 243 cells)
    let half = cards.pos.len() / 2;
    let tips: Vec<Vec3> = (0..half).filter(|&i| cards.uv[i][1] > 0.95 && i % 2 == 0).map(|i| (cards.pos[i] + cards.pos[i + 1]) * 0.5).filter(|p| (p.x - hf.p(0.0, 0.0, 0.0).x).abs() > 0.075 && p.y < 1.5).collect();
    let cells: std::collections::HashSet<[i32; 3]> = tips.iter().map(|p| (*p / 0.006).floor().as_ivec3().to_array()).collect();
    assert!(tips.len() > 380 && cells.len() > 330, "{} tips beside the face in {} cells", tips.len(), cells.len());
    // occlusion: one value a vertex, in range; roots darker than tips; the inner cards darker than the outer
    assert_eq!(cards.occl.len(), cards.pos.len());
    assert!(cards.occl.iter().all(|o| (0.15..=1.0).contains(o)));
    let mean = |f: &dyn Fn(usize) -> bool| {
        let v: Vec<f32> = (0..cards.pos.len()).filter(|&i| f(i)).map(|i| cards.occl[i]).collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    let (root, tip) = (mean(&|i| cards.uv[i][1] < 0.1), mean(&|i| cards.uv[i][1] > 0.9));
    assert!(root < tip - 0.2, "roots {root:.2}, tips {tip:.2}");
    // (the outside of the hair is open to the sky, the inside is not)
    let mut sorted = cards.occl.clone();
    sorted.sort_by(f32::total_cmp);
    let p90 = sorted[sorted.len() * 9 / 10];
    assert!(mean(&|_| true) < 0.65 && p90 > 0.65 && sorted[sorted.len() - 1] > 0.95, "mean {:.2}, 90th percentile {p90:.2}", mean(&|_| true));
    // the engine takes it as the vertices' ambient occlusion
    let path = written(c, "ruth_occl.glb");
    let model = crate::anim::load(&path).expect("loads");
    let pr = model.prims.iter().find(|p| p.material == "hair_cards").expect("hair cards in the model");
    let ao: Vec<u32> = (pr.start..pr.start + pr.count).map(|i| (model.rest.vertices[i as usize].flags >> 8) & 255).collect();
    assert!(ao.iter().any(|a| *a < 120) && ao.iter().any(|a| *a > 240), "vertex occlusion not loaded: {:?}", &ao[..8]);
    let skin = model.prims.iter().find(|p| p.material == "skin").unwrap();
    assert!((skin.start..skin.start + skin.count).all(|i| (model.rest.vertices[i as usize].flags >> 8) & 255 == 255), "skin has no occlusion attribute");
}

#[test]
fn jackets_lie_close_over_the_shoulders() {
    let c = ruth_standard();
    let m = &c.body.marks;
    let jacket = c.pieces.iter().find(|p| p.name == "jacket").expect("Ruth's cardigan");
    let (mut cap, mut chest) = (vec![], vec![]);
    for v in &jacket.pos {
        let d = human::body_distance(&c.body, *v);
        assert!(d > -0.003, "cardigan vertex {:.1} mm inside the body", -d * 1000.0);
        if v.y > m.shoulder_y - 0.04 && v.x.abs() > m.neck_r * 2.8 {
            cap.push(d);
        } else if v.y < m.chest_y && v.y > m.chest_y - 0.1 {
            chest.push(d);
        }
    }
    let avg = |v: &[f32]| v.iter().sum::<f32>() / v.len().max(1) as f32;
    assert!(cap.len() > 100 && chest.len() > 100);
    // (it was about 10 mm everywhere: the shoulders looked padded)
    eprintln!("cardigan: shoulders {:.1} mm, chest {:.1} mm off the body", avg(&cap) * 1000.0, avg(&chest) * 1000.0);
    assert!(avg(&cap) < 0.0085, "shoulders {:.1} mm off the body", avg(&cap) * 1000.0);
    assert!(avg(&chest) < 0.0105 && avg(&chest) > 0.005, "chest {:.1} mm off the body", avg(&chest) * 1000.0);
}

#[test]
fn named_edits_follow_copies_and_keep_instance_state() {
    use super::{Made, linked, replace_body};
    use crate::scene::Entity;

    let name = super::key("Ada Bell");
    let made = Made {
        name: "ada".into(), path: "new.glb".into(), hash: 0, input: json!({"age": 43}),
        resolved: Value::Null, stats: None, ms: 0.0,
    };
    let copy = Entity {
        name: "Shopkeeper".into(), mesh: "old.glb".into(), animation: "walk".into(),
        position: [1.0, 2.0, 3.0], tags: vec!["character:ada_bell".into(), "vendor".into()],
        data: json!({"character": name, "character_profile": {"age": 40}, "cash": 15}),
        ..Entity::default()
    };
    let mut other = copy.clone();
    other.data["character"] = json!("beth");
    let mut copies = [copy.clone(), serde_json::from_value(serde_json::to_value(&copy).unwrap()).unwrap(), other];
    for ent in &mut copies {
        if linked(ent, &name, "old.glb") {
            replace_body(ent, &name, &made);
        }
    }
    for ent in &copies[..2] {
        assert_eq!(ent.mesh, made.path);
        assert_eq!(ent.data["character_profile"], made.input);
        assert_eq!(ent.data["cash"], 15);
        assert_eq!(ent.tags, ["character:ada", "vendor"]);
        assert_eq!(ent.position, copy.position);
        assert_eq!(ent.animation, copy.animation);
        assert!(linked(ent, "ada", "new.glb"));
    }
    assert_eq!(copies[2].mesh, copy.mesh);
}

#[test]
fn character_detail_is_local_bounded_and_saved() {
    use crate::scene::Entity;
    let tool = crate::tools::find("set_character_detail").unwrap();
    let mut copy = Entity { data: json!({"character": "ada", "hp": 12}), ..Entity::default() };
    let clean = copy.clone();
    for (i, k) in super::DETAIL_CHANNELS.iter().enumerate() {
        for bad in [json!(-0.01), json!(1.1), json!("high")] {
            assert!(tool.validate(&json!({"id": 3, (*k): bad})).is_err());
        }
        let change = json!({"id": 3, (*k): 1.0});
        tool.validate(&change).unwrap();
        super::patch_detail(&mut copy.data, &change).unwrap();
        assert_eq!(copy.shade()[3] as u32, (1 << (6 * (i + 1))) - 1);
    }
    let mut loaded: Entity = serde_json::from_slice(&serde_json::to_vec(&copy).unwrap()).unwrap();
    super::patch_detail(&mut loaded.data, &json!({"dirt": 0, "sweat": 0.5})).unwrap();
    assert_eq!(loaded.data["hp"], 12);
    assert_eq!(loaded.data["character_detail"]["blood"], 1.0);
    assert_eq!(loaded.shade()[3] as u32, (63 << 18) | (63 << 12) | (32 << 6));
    assert_eq!(clean.shade()[3], 0.0);
}
