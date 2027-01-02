//! Character Studio checks: the packed data, shape, rig, blend shapes, clothes (always worn, never pierced),
//! faces that differ, determinism, sizes and profile errors.

use super::human::{self, body, pack, profile, Mat};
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

/// People who strain the clothes: heavy, thin, tall, old, and children.
fn hard_cases() -> &'static Vec<human::Character> {
    static C: OnceLock<Vec<human::Character>> = OnceLock::new();
    C.get_or_init(|| {
        [
            json!({"seed": 3, "sex": "female", "age": 55, "weight": 0.95, "clothing": [{"garment": "dress"}, {"garment": "jacket"}, {"garment": "boots"}]}),
            json!({"seed": 17, "sex": "male", "age": 15, "weight": 0.1, "clothing": [{"garment": "tshirt"}, {"garment": "shorts"}, {"garment": "shoes"}, {"garment": "hat"}]}),
            json!({"seed": 5, "sex": "male", "age": 50, "weight": 1.0, "clothing": [{"garment": "shirt"}, {"garment": "suit"}, {"garment": "trousers"}, {"garment": "shoes"}]}),
            json!({"seed": 6, "sex": "male", "age": 28, "height": 2.0, "muscle": 1.0, "clothing": [{"garment": "tshirt"}, {"garment": "vest"}, {"garment": "jeans"}, {"garment": "boots"}, {"garment": "hardhat"}]}),
            json!({"seed": 7, "sex": "female", "age": 6, "clothing": [{"garment": "tshirt"}, {"garment": "skirt"}, {"garment": "shoes"}]}),
            json!({"seed": 8, "sex": "female", "age": 82, "weight": 0.2, "clothing": [{"garment": "shirt"}, {"garment": "coat"}, {"garment": "leggings"}, {"garment": "shoes"}]}),
            json!({"seed": 9, "sex": "male", "age": 35, "weight": 0.7, "clothing": [{"garment": "tshirt"}, {"garment": "overalls"}, {"garment": "boots"}, {"garment": "cap"}]}),
        ]
        .into_iter()
        .map(|p| human::generate(&resolve(p)))
        .collect()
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

/// The skin's normals of a body, per base vertex.
fn normals(b: &body::Body) -> Vec<Vec3> {
    human::mesh_normals(&b.v, &pack::pack().skin_tri)
}

/// Is this a garment that is cut and hung (garments.rs), or a packed shoe? (Hats and small flat pieces have no one place
/// on the skin under each vertex.)
fn worn(p: &human::Piece) -> bool {
    matches!(p.mat, Mat::Cloth(_) | Mat::Leather(_)) && !p.name.starts_with("hat") && p.name != "bag"
}

/// The packed mesh a piece was made from, if it was (footwear, socks): it knows the skin nearest to each vertex.
fn asset_of(p: &human::Piece) -> Option<pack::Mesh> {
    const ALL: &[&str] = &["socks", "boot_shaft", "shoes_leather", "shoes_trainer", "shoes_runner", "shoes_boot"];
    ALL.iter().map(|n| pack::pack().mesh(n)).find(|m| p.bound.iter().enumerate().all(|(i, &v)| m.refs.get(v as usize) == Some(&p.refs[i]) && m.w[v as usize] == p.ref_w[i]))
}

#[test]
fn every_piece_is_sound_and_within_budget() {
    for c in std::iter::once(person()).chain(hard_cases()) {
        for p in &c.pieces {
            assert!(p.pos.iter().all(|v| v.is_finite()) && p.nrm.iter().all(|v| v.is_finite()), "{}: a vertex is not finite", p.name);
            assert!(p.tris.iter().flatten().all(|&i| (i as usize) < p.pos.len()), "{}: a triangle points past the vertices", p.name);
            assert!(p.uv.len() == p.pos.len() && p.refs.len() == p.pos.len(), "{}: uneven arrays", p.name);
            // nothing flies off: all of it is within reach of the body it belongs to
            let (h, wide) = (c.body.marks.height, c.body.marks.height * 0.5);
            for v in &p.pos {
                assert!(v.y > -0.002 && v.y < h + 0.2 && v.x.abs() < wide && v.z.abs() < 0.45 * h, "{} of seed {}: a vertex at {v}", p.name, c.profile.seed);
            }
            // every edge short: no triangle is stretched across the body
            for t in &p.tris {
                let e = (0..3).map(|k| (p.pos[t[k] as usize] - p.pos[t[(k + 1) % 3] as usize]).length()).fold(0.0, f32::max);
                assert!(e < 0.28 * h, "{} of seed {}: an edge of {e:.2} m", p.name, c.profile.seed);
            }
        }
        let low = c.pieces.iter().flat_map(|p| &p.pos).map(|v| v.y).fold(f32::MAX, f32::min);
        assert!(low.abs() < 1e-3, "seed {}: the soles are {low} m off the ground", c.profile.seed);
    }
    assert!(person().stats.vertices < 14_000, "crowd budget: {} vertices", person().stats.vertices);
    for c in hard_cases() {
        assert!(c.stats.vertices < 75_000 && c.stats.body_vertices > 7_000, "{}: {} vertices, {} of them skin", c.profile.seed, c.stats.vertices, c.stats.body_vertices);
    }
    let hero = human::generate(&resolve(json!({"preset": "lena", "detail": "hero"})));
    let std = human::generate(&resolve(json!({"preset": "lena"})));
    assert!(hero.stats.body_vertices * 2 > 3 * std.stats.body_vertices, "hero skin: {} against {}", hero.stats.body_vertices, std.stats.body_vertices);
}

#[test]
fn skin_weights_sum_to_one() {
    for c in std::iter::once(person()).chain(hard_cases()) {
        for p in &c.pieces {
            assert_eq!(p.weights.len(), p.pos.len(), "{}", p.name);
            for (i, w) in p.weights.iter().enumerate() {
                let n = w.n as usize;
                assert!((1..=4).contains(&n), "{} vertex {i}: {n} influences", p.name);
                let sum: f32 = w.w[..n].iter().sum();
                assert!((sum - 1.0).abs() < 1e-3, "{} vertex {i}: weights sum to {sum}", p.name);
                assert!(w.b[..n].iter().all(|&b| (b as usize) < c.body.bones.len()));
            }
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
fn the_skeleton_stands_inside_the_body() {
    for c in std::iter::once(person()).chain(hard_cases()) {
        let b = &c.body;
        let (h, at) = (b.marks.height, |n: &str| b.at(n));
        assert_eq!(b.bones.len(), 59);
        assert!(at("pelvis").y > 0.4 * h && at("pelvis").y < 0.62 * h, "pelvis at {}", at("pelvis").y / h);
        for w in [["foot_l", "calf_l"], ["calf_l", "thigh_l"], ["thigh_l", "spine_02"], ["spine_02", "neck_01"], ["neck_01", "head"], ["head", "eye_l"]] {
            assert!(at(w[0]).y < at(w[1]).y, "{} above {}", w[0], w[1]);
        }
        for side in ["l", "r"] {
            let sg = if side == "l" { 1.0 } else { -1.0 };
            for n in ["upperarm", "lowerarm", "hand", "thigh", "calf", "foot", "eye", "index_03"] {
                assert!(at(&format!("{n}_{side}")).x * sg > 0.0, "{n}_{side} on the wrong side");
            }
        }
        // the eyeballs look straight ahead, level, and sit in the face
        let [l, r] = b.marks.eyes;
        assert!((l.y - r.y).abs() < 0.004 * h && (l.x + r.x).abs() < 0.006 * h && l.z > at("head").z);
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
    for v in human::face::VISEMES {
        assert!(m.morph_names.iter().any(|x| x == v) || *v == "sil", "no viseme {v}");
    }
    for (alias, to) in [("mbp", "PP"), ("fv", "FF"), ("th", "TH"), ("ee", "E"), ("oo", "ou")] {
        assert_eq!(human::face::alias(alias), Some(to));
    }
    // every blend shape moves the face, visibly, and nothing far from it
    let c = person();
    assert_eq!(c.morphs.len(), human::face::morph_names().len());
    let head = c.body.at("head");
    let skin = &c.pieces[0];
    for x in &c.morphs {
        let d = &x.deltas[0];
        let far = d.iter().map(|(_, d, _)| d.length()).fold(0.0, f32::max);
        // (the skin of the brow is coarse at crowd detail: what shows there is the brow itself)
        let n: usize = x.deltas.iter().map(|d| d.len()).sum();
        assert!(!d.is_empty() && n > 15 && far > 0.001 && far < 0.06, "{} moves {n} vertices by up to {far} m", x.name);
        assert!(d.iter().all(|(i, _, _)| (skin.pos[*i as usize] - head).length() < 0.4), "{} moves a vertex far from the head", x.name);
    }
}

#[test]
fn no_black_runs_into_the_teeth() {
    let im = super::human::pack::texture("teeth").unwrap();
    let dark = im.pixels().filter(|c| c.0[..3].iter().all(|&v| v < 40)).count();
    assert!(dark * 200 < im.pixels().len(), "{dark} black pixels");
}

#[test]
fn a_blink_closes_the_eye_and_the_jaw_takes_the_teeth_along() {
    let c = human::generate(&resolve(json!({"preset": "lena"})));
    let of = |m: &str, p: &str| -> (Vec<Vec3>, Vec<Vec3>) {
        let i = c.pieces.iter().position(|x| x.name == p).unwrap();
        let mut v = c.pieces[i].pos.clone();
        for (k, d, _) in &c.morphs.iter().find(|x| x.name == m).unwrap().deltas[i] {
            v[*k as usize] += *d;
        }
        (c.pieces[i].pos.clone(), v)
    };
    // the upper lid comes down by most of the eye's opening (about a centimetre)
    let (a, b) = of("blink_l", "skin");
    let down = a.iter().zip(&b).map(|(p, q)| p.y - q.y).fold(0.0, f32::max);
    assert!((0.005..0.02).contains(&down), "the lid falls {down} m");
    assert!(a.iter().zip(&b).all(|(p, q)| p.x > -0.005 || (*p - *q).length() < 1e-4), "blink_l moves the right eye");
    let (a, b) = of("blink_l", "lashes");
    assert!(a.iter().zip(&b).any(|(p, q)| p.y - q.y > 0.004), "the lashes stay up");
    let (a, b) = of("jaw_open", "teeth");
    let n = a.iter().zip(&b).filter(|(p, q)| p.y - q.y > 0.008).count();
    assert!(n * 10 > a.len() * 3 && n * 10 < a.len() * 7, "{n} of {} tooth vertices go down with the jaw", a.len());
}

#[test]
fn clothes_stay_outside_the_body() {
    let mut checked = 0;
    for c in std::iter::once(person()).chain(hard_cases()) {
        let n = normals(&c.body);
        // (sewn cloth is looked at as people stand, arms down: that is how it was hung)
        let bones = human::drape::at_ease(&c.body);
        let form = human::drape::Form::new(&c.body.v, &human::rig::base_weights(&c.body, &c.body.v), &vec![0.0; n.len()], bones.clone());
        // (skin that is still drawn; where it is taken out a garment may bridge a hollow or press the toes together;
        // the vertices the face's detail adds have no place in the base net, and no cloth lies there)
        let skin = &c.pieces[0];
        let drawn: std::collections::HashSet<u32> = skin.tris.iter().flatten().filter_map(|&i| skin.bound.get(i as usize).map(|&b| b as u32)).collect();
        for p in c.pieces.iter().filter(|p| worn(p)) {
            let packed = asset_of(p);
            for (i, v) in p.pos.iter().enumerate() {
                // (sewn cloth: against the skin nearest to it. A cuff or a loose sleeve hangs by skin far from it)
                let (r, w, d) = match &packed {
                    Some(m) => {
                        let (r, w) = (m.near[p.bound[i] as usize].map(u32::from), m.near_w[p.bound[i] as usize]);
                        let mix = |f: &[Vec3]| (0..3).map(|j| f[r[j] as usize] * w[j]).sum::<Vec3>();
                        (r, w, (*v - mix(&c.body.v)).dot(mix(&n).normalize_or(Vec3::Y)))
                    }
                    None => match form.touch({ let m = human::drape::blend(&p.weights[i], &bones); m.m * *v + m.t }, human::drape::presses_on(pack::pack().base[p.refs[i][0] as usize]), 2) {
                        Some(t) => (t.r, t.w, t.d),
                        None => continue,
                    },
                };
                let open = (0..3).any(|j| w[j] > 0.0 && drawn.contains(&r[j]));
                assert!(d > if open { -0.002 } else { -0.025 }, "seed {}: {} vertex {i} is {:.1} mm inside the body", c.profile.seed, p.name, -d * 1000.0);
                checked += 1;
            }
        }
    }
    assert!(checked > 30_000, "only {checked} clothing vertices checked");
}

#[test]
fn legs_stay_inside_the_hems_over_them_standing_and_walking() {
    let people = [
        ("tshirt and trousers", json!({"seed": 21, "sex": "male", "age": 35, "clothing": [{"garment": "tshirt"}, {"garment": "trousers"}, {"garment": "shoes"}]})),
        ("sweater and jeans", json!({"seed": 33, "sex": "female", "age": 44, "clothing": [{"garment": "sweater"}, {"garment": "jeans"}, {"garment": "shoes"}]})),
        ("shirt and suit", json!({"seed": 5, "sex": "male", "age": 50, "weight": 0.8, "clothing": [{"garment": "shirt"}, {"garment": "suit"}, {"garment": "trousers"}, {"garment": "shoes"}]})),
        ("jacket and jeans", json!({"seed": 90, "sex": "male", "age": 28, "clothing": [{"garment": "tshirt"}, {"garment": "jacket"}, {"garment": "jeans"}, {"garment": "shoes"}]})),
        ("ruth's skirt", json!({"preset": "ruth"})),
        ("skirt", json!({"seed": 48, "sex": "female", "age": 30, "clothing": [{"garment": "blouse"}, {"garment": "skirt"}, {"garment": "shoes"}]})),
    ];
    let (mut bad, mut pairs) = (vec![], 0);
    for (name, p) in &people {
        for detail in ["crowd", "standard"] {
            let mut p = p.clone();
            p["detail"] = json!(detail);
            let c = human::generate(&resolve(p));
            let m = crate::anim::load(&written(&c, &format!("hems_{}_{detail}.glb", name.replace(' ', "_")))).unwrap();
            let hems = super::hems::Hems::new(&c);
            for (clip, times) in [("idle", 6), ("walk", 12)] {
                let i = m.clip(clip).unwrap();
                for k in 0..times {
                    let mut pal = vec![];
                    m.palette(&m.pose(Some(i), m.clips[i].duration * k as f32 / times as f32), &mut pal);
                    // (the model numbers its bones as its vertices use them)
                    let mut by = vec![glam::Mat4::IDENTITY; c.body.bones.len()];
                    for ((n, _), p) in m.bone_nodes().iter().zip(&pal) {
                        if let Some(b) = by.get_mut(*n) {
                            *b = *p;
                        }
                    }
                    let pal = by;
                    if let Ok(f) = std::env::var("AUTBOT_DUMP_POSES") && *name == "ruth's skirt" && detail == "crowd" {
                        use std::io::Write;
                        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(f).unwrap();
                        for (b, m) in c.body.bones.iter().zip(&pal) {
                            let q = m.to_scale_rotation_translation().1;
                            writeln!(f, "{clip}{k} {} {} {} {} {}", b.name, q.x, q.y, q.z, q.w).unwrap();
                        }
                    }
                    let mv = |w: &human::rig::W| {
                        let (mut r, mut t) = (glam::Mat3::ZERO, Vec3::ZERO);
                        for j in 0..w.n as usize {
                            let m = &pal[w.b[j] as usize];
                            r += glam::Mat3::from_mat4(*m) * w.w[j];
                            t += m.w_axis.truncate() * w.w[j];
                        }
                        (r, t)
                    };
                    for (what, of, out, worst) in hems.out(&mv) {
                        pairs += 1;
                        // (what a fold of cloth touches, and the corners of a crowd's coarse cloth, are not a leg coming through)
                        if out * 50 > of && out > 1 || worst > 0.010 {
                            bad.push(format!("{name} ({detail}), {clip} {k}/{times}: {what}: {out} of {of} vertices, {:.0} mm", worst * 1000.0));
                        }
                    }
                }
            }
        }
    }
    assert!(pairs > 100, "only {pairs} hems looked at");
    assert!(bad.is_empty(), "{} stances with a leg out through a hem:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn skin_and_inner_layers_are_gone_under_cloth() {
    // what a garment covers well inside its edges is taken out below it, so no pose can push it through
    for c in std::iter::once(person()).chain(hard_cases()) {
        let p = pack::pack();
        let skin = &c.pieces[0];
        // (chest, shoulder blades, hips and seat: under cloth whatever somebody wears)
        let left = skin.tris.iter().filter(|t| t.iter().all(|&i| {
            let b = (0..3).map(|k| p.base[skin.refs[i as usize][k] as usize] * skin.ref_w[i as usize][k]).sum::<glam::Vec3>();
            b.y > 0.9 && b.y < 4.0 && b.x.abs() < 1.4
        })).count();
        assert_eq!(left, 0, "seed {}: skin left under the clothes", c.profile.seed);
    }
    // the back of a shirt is not under a jacket, and what is in the trousers is not in the shirt
    let c = person();
    let q = pack::pack();
    let shirt = c.pieces.iter().find(|p| p.name == "shirt").unwrap();
    let back = shirt.tris.iter().filter(|t| t.iter().all(|&i| { let b = q.base[shirt.refs[i as usize][0] as usize]; b.z < -0.6 && b.y > 2.0 && b.y < 4.0 })).count();
    assert_eq!(back, 0, "the shirt's back is still there under the jacket");
}

/// Faces turned away from the camera are not drawn, so cloth that hangs open has a second face on its inside: a robe lifted
/// by the wind showed the far side's hem alone, as a wire in the air.
#[test]
fn robes_and_skirts_have_an_inside() {
    for (year, region, sex, kind) in [(1200, "middle_east", 1, "robe"), (1300, "europe", 0, "gown"), (1600, "east_asia", 0, "kimono"), (2020, "europe", 0, "skirt"), (1300, "europe", 1, "tunic")] {
        for detail in ["crowd", "standard"] {
            let c = human::generate(&resolve(json!({"seed": 9, "sex": sex, "age": 30, "year": year, "region": region, "detail": detail, "clothing": [kind, "shoes"]})));
            let p = c.pieces.iter().find(|p| p.name == kind && !p.pin.is_empty() && p.sim != "cloth:edging").unwrap();
            let corners = |t: &[u32; 3]| { let mut k = t.map(|i| { let v = p.pos[i as usize]; [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()] }); k.sort_unstable(); k };
            // (which way each faces, by its corners)
            let faces: std::collections::HashMap<_, Vec<Vec3>> = p.tris.iter().fold(Default::default(), |mut m: std::collections::HashMap<_, Vec<Vec3>>, t| {
                let q = t.map(|i| p.pos[i as usize]);
                m.entry(corners(t)).or_default().push((q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero());
                m
            });
            let free: Vec<_> = p.tris.iter().filter(|t| t.iter().all(|&i| p.pin[i as usize] < 0.5)).collect();
            let both = free.iter().filter(|t| { let f = &faces[&corners(t)]; f.iter().any(|a| f.iter().any(|b| a.dot(*b) < -0.99)) }).count();
            assert!(free.len() > 40 && both * 100 > free.len() * 97, "{kind}, {detail}: {both} of {} free faces are seen from inside", free.len());
        }
    }
}

/// Where a body must never be bare: the trunk from below the crotch to the chest.
fn private(p: &pack::Pack, v: usize) -> bool {
    let names = p.rig_names();
    let limb: f32 = (0..4).map(|k| (p.rig_b[v][k], p.rig_w[v][k])).filter(|(b, _)| ["arm", "hand", "thumb", "index", "middle", "ring", "pinky"].iter().any(|s| names[*b as usize].contains(s))).map(|x| x.1).sum();
    limb < 0.3 && p.base[v].y > -2.2 && p.base[v].y < 4.5 && !p.ring[v].is_empty()
}

/// Does the ray from `o` along `n` meet the triangle within `far`?
fn meets(o: Vec3, n: Vec3, t: &[Vec3; 3], far: f32) -> bool {
    let (e, f) = (t[1] - t[0], t[2] - t[0]);
    let h = n.cross(f);
    let a = e.dot(h);
    if a.abs() < 1e-12 {
        return false;
    }
    let s = o - t[0];
    let (u, q) = (s.dot(h) / a, s.cross(e));
    let (v, d) = (n.dot(q) / a, f.dot(q) / a);
    u >= -1e-3 && v >= -1e-3 && u + v <= 1.001 && d > 0.0 && d < far
}

#[test]
fn nobody_of_any_age_is_ever_unclothed() {
    let p = pack::pack();
    // every skin has a base layer painted in: neutral grey cloth, wherever the trunk is
    let mut seen = 0;
    for age in ["young", "middleage", "old"] {
        for race in ["caucasian", "african", "asian"] {
            for sex in ["male", "female"] {
                let im = pack::texture(&format!("skin_{age}_{race}_{sex}")).unwrap();
                let s = im.width() as f32;
                for (i, &v) in p.body_v.iter().enumerate() {
                    if !private(p, v as usize) {
                        continue;
                    }
                    let uv = p.body_uv[i];
                    let c = im.get_pixel(((uv[0] * s) as u32).min(im.width() - 1), ((uv[1] * s) as u32).min(im.height() - 1)).0;
                    let (hi, lo) = (c[..3].iter().max().unwrap(), c[..3].iter().min().unwrap());
                    assert!(hi - lo < 24, "skin_{age}_{race}_{sex}: bare skin at base vertex {v}: {c:?}");
                    seen += 1;
                }
            }
        }
    }
    assert!(seen > 18 * 1500, "{seen}");
    // and whatever a profile asks for, clothes go over it: nothing, only shoes, only a hat; children and adults
    for age in [2, 5, 9, 13, 17, 30, 80] {
        for (k, clothing) in [json!([]), json!([{"garment": "shoes"}]), json!([{"garment": "hat"}]), json!([{"garment": "jacket"}])].into_iter().enumerate() {
            for sex in [0, 1] {
                let c = human::generate(&resolve(json!({"seed": age * 10 + k as i32, "age": age, "sex": sex, "detail": "crowd", "clothing": clothing})));
                let has = |names: &[&str]| c.pieces.iter().any(|p| names.contains(&p.name.as_str()) && p.tris.len() > 100);
                assert!(has(&["tshirt", "shirt", "dress"]) && has(&["trousers", "jeans", "shorts", "skirt", "dress", "overalls", "leggings"]), "age {age}, clothes {clothing}: {:?}", c.pieces.iter().map(|p| &p.name).collect::<Vec<_>>());
                let skin = &c.pieces[0];
                // (skin left in under the edge of a garment is no hole: seen level from any side, cloth is in front)
                let cloth: Vec<[Vec3; 3]> = c.pieces.iter().filter(|p| matches!(p.mat, Mat::Cloth(_))).flat_map(|p| p.tris.iter().map(|t| t.map(|i| p.pos[i as usize]))).collect();
                let bare = skin
                    .tris
                    .iter()
                    .filter(|t| {
                        let trunk = t.iter().all(|&i| {
                            let v = skin.bound[i as usize] as usize;
                            private(p, v) && p.base[v].y < 3.6 && p.base[v].y > -1.0
                        });
                        trunk && {
                            let [a, b, d] = t.map(|i| skin.pos[i as usize]);
                            let (o, n) = ((a + b + d) / 3.0, (b - a).cross(d - a).normalize_or_zero());
                            (0..12).any(|k| {
                                let a = k as f32 * std::f32::consts::TAU / 12.0;
                                let look = Vec3::new(a.sin(), 0.0, a.cos());
                                n.dot(look) > 0.3 && !cloth.iter().any(|q| meets(o - look * 0.004, look, q, 0.6))
                            })
                        }
                    })
                    .count();
                assert!(bare < 8, "age {age}, clothes {clothing}: {bare} skin triangles show on the trunk");
            }
        }
    }
}

#[test]
fn a_jacket_lies_over_a_shirt() {
    let c = person();
    let n = normals(&c.body);
    // how far out each layer is over each skin vertex
    let reach = |name: &str| {
        let p = c.pieces.iter().find(|p| p.name == name).unwrap();
        let mut out = std::collections::HashMap::<u16, f32>::new();
        for (i, v) in p.pos.iter().enumerate() {
            // (every skin vertex that carries a good part of it: the strongest alone left hardly thirty places to compare)
            for j in (0..3).filter(|&j| p.ref_w[i][j] > 0.25) {
                let s = p.refs[i][j];
                let d = (*v - c.body.v[s as usize]).dot(n[s as usize]);
                let e = out.entry(s).or_insert(d);
                *e = e.max(d);
            }
        }
        out
    };
    let (shirt, jacket) = (reach("shirt"), reach("jacket"));
    let mut both = 0;
    let mut under = 0;
    for (s, d) in &jacket {
        if let Some(x) = shirt.get(s) {
            both += 1;
            under += (d < x) as i32;
        }
    }
    println!("the shirt is over the jacket at {under} of {both} places");
    assert!(both > 30, "jacket and shirt share only {both} places");
    assert!(under * 20 <= both, "the shirt is over the jacket at {under} of {both} places");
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
    for h in [1.55, 1.7, 1.9] {
        let x = b(with("height", json!(h)));
        let top = pack::pack().body_v.iter().map(|&v| x.v[v as usize].y).fold(0.0, f32::max);
        assert!((top - h as f32).abs() < 0.002, "asked for {h} m, got {top}");
    }
    // girth of the waist
    let belly = |w: f64| {
        let x = b(with("weight", json!(w)));
        let y = x.at("spine_01").y;
        let v = pack::pack().body_v.iter().map(|&v| x.v[v as usize]).filter(|p| (p.y - y).abs() < 0.03 && p.x.abs() < 0.3).fold((0.0f32, 0.0f32), |a, p| (a.0.max(p.z), a.1.max(p.x)));
        v.0 + v.1
    };
    let (w1, w2, w3) = (belly(0.1), belly(0.5), belly(0.95));
    assert!(w1 < w2 && w2 * 1.1 < w3, "weight: waist {w1} {w2} {w3}");
    let leg = |x: f64| {
        let mut o = base.clone();
        o["body"] = json!({"leg_length": x});
        let bd = b(o);
        (bd.at("thigh_l") - bd.at("foot_l")).length() / bd.marks.height
    };
    assert!(leg(-1.0) < leg(0.0) && leg(0.0) < leg(1.0), "leg_length");
    // each face slider moves the face, one way and the other
    let face = |k: &str, x: f64| {
        let mut o = base.clone();
        o["face"] = json!({k: x});
        b(o)
    };
    for k in profile::FACE {
        let (lo, mid, hi) = (face(k, -1.0), face(k, 0.0), face(k, 1.0));
        let d = |a: &body::Body, b: &body::Body| pack::pack().body_v.iter().map(|&v| (a.v[v as usize] - b.v[v as usize]).length()).fold(0.0, f32::max);
        assert!(d(&lo, &mid) > 0.0012 && d(&hi, &mid) > 0.0012, "{k} moves {} and {} m", d(&lo, &mid), d(&hi, &mid));
    }
    let tall = |sex: &str, age: f64| profile::default_height(if sex == "m" { 1.0 } else { 0.0 }, age as f32);
    assert!(tall("f", 6.0) < tall("f", 14.0) && tall("f", 14.0) < tall("f", 30.0));
    assert!(tall("f", 30.0) < tall("m", 30.0));
    // a child is not a small adult: the head is a larger share of it
    let share = |age: f64| { let x = b(json!({"seed": 2, "sex": 0, "age": age})); x.marks.head.hh / x.marks.height };
    assert!(share(5.0) > share(12.0) * 1.05 && share(12.0) > share(30.0) * 1.02, "head shares {} {} {}", share(5.0), share(12.0), share(30.0));
}

#[test]
fn no_two_faces_are_alike() {
    // the same sliders, only the seed differs: the skin of the face still moves by millimetres
    let faces: Vec<body::Body> = (0..12)
        .map(|s| body::build(&resolve(json!({"seed": s, "sex": 1, "age": 35, "height": 1.8, "weight": 0.5, "muscle": 0.5, "ancestry": "european", "body": {"shoulder_width": 0, "hip_width": 0, "leg_length": 0, "arm_length": 0, "head_size": 0, "neck_length": 0, "torso_length": 0, "chest": 0}}))))
        .collect();
    let p = pack::pack();
    let front: Vec<usize> = p.body_v.iter().map(|&v| v as usize).filter(|&v| p.base[v].y > 6.3 && p.base[v].y < 7.8 && p.base[v].z > 1.0).collect();
    for i in 0..faces.len() {
        for j in 0..i {
            let (a, b) = (&faces[i], &faces[j]);
            let rms = (front.iter().map(|&v| ((a.v[v] - a.marks.head.origin) - (b.v[v] - b.marks.head.origin)).length_squared()).sum::<f32>() / front.len() as f32).sqrt();
            assert!(rms > 0.0012, "seeds {i} and {j}: faces {:.2} mm apart", rms * 1000.0);
        }
    }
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
fn every_hairstyle_garment_and_pattern_is_made() {
    let mut jobs: Vec<Value> = vec![];
    for sex in [0, 1] {
        for s in profile::HAIR_STYLES {
            jobs.push(json!({"seed": 1, "sex": sex, "hair": {"style": s}, "clothing": []}));
        }
        for g in profile::GARMENTS {
            jobs.push(json!({"seed": 1, "sex": sex, "hair": {"style": "short"}, "clothing": [{"garment": g}]}));
        }
        for pat in profile::PATTERNS {
            jobs.push(json!({"seed": 1, "sex": sex, "clothing": [{"garment": "shirt", "pattern": pat}, {"garment": "skirt", "pattern": pat}]}));
        }
    }
    for f in profile::FACIAL_HAIR {
        jobs.push(json!({"seed": 1, "sex": 1, "facial_hair": f}));
    }
    let mut made = std::collections::HashSet::new();
    for j in jobs {
        let c = human::generate(&resolve(j.clone()));
        let style = c.profile.hair_style.as_str();
        assert_eq!(c.pieces.iter().any(|p| p.mat == Mat::HairCards), style != "bald", "{j}");
        if let Some(g) = j["clothing"][0]["garment"].as_str() {
            let part = |n: &str| c.pieces.iter().any(|p| p.name == n || (p.name.starts_with("hat") && profile::slot(g) == "head"));
            assert!(part(g), "{j}: {:?}", c.pieces.iter().map(|p| &p.name).collect::<Vec<_>>());
        }
        // and every picture it names exists
        for n in c.pieces.iter().flat_map(|p| [&p.tex, &p.nor]).filter(|n| !n.is_empty()) {
            if made.insert(n.clone()) {
                assert!(pack::texture(n).is_some(), "{j}: no picture {n}");
            }
        }
    }
}

#[test]
fn people_dress_for_their_time_and_place() {
    use human::outfit::{PERIODS, REGIONS};
    for (word, year) in PERIODS.iter().chain(&[("", 1925.0f32), ("", 1955.0), ("", 1985.0), ("", 2025.0)]) {
        for region in REGIONS {
            for sex in [0, 1] {
                for age in [7, 30, 70] {
                    for seed in 0..4 {
                        let j = json!({"seed": seed, "sex": sex, "age": age, "year": year, "region": region});
                        let r = resolve(j.clone());
                        if !word.is_empty() {
                            let w = resolve(json!({"seed": seed, "sex": sex, "age": age, "year": word, "region": region}));
                            assert_eq!(w.clothing, r.clothing, "{word}");
                        }
                        // the drawn clothes are ones a profile may ask for: written out, they resolve to themselves
                        assert_eq!(resolve(r.to_json()).clothing.len(), r.clothing.len(), "{j}");
                        let has = |k: &[&str]| r.clothing.iter().any(|g| k.contains(&g.kind.as_str()));
                        assert!(has(&["shoes", "boots", "sandals"]), "{j}: barefoot");
                        if *year < 1850.0 {
                            assert!(!has(&["tshirt", "jeans", "hoodie", "cap", "jacket"]), "{j}: {:?}", r.clothing);
                        }
                        if *year > 1990.0 {
                            assert!(!has(&["tunic", "gown", "frock_coat", "top_hat", "hose"]), "{j}: {:?}", r.clothing);
                        }
                    }
                }
            }
        }
    }
    assert!(profile::resolve(&json!({"year": "victorain"})).unwrap_err().contains("victorian"));
    assert_eq!(resolve(json!({"describe": "a tall man in the 1920s"})).year, 1920.0);
    // and a person of each time is made whole: soundly, within budget, nothing far from the body
    for (i, year) in [-8000, -100, 1300, 1770, 1870, 1925, 1955, 2060].into_iter().enumerate() {
        for sex in [0, 1] {
            let c = human::generate(&resolve(json!({"seed": i, "sex": sex, "year": year, "detail": "crowd"})));
            for p in &c.pieces {
                assert!(p.pos.iter().all(|v| v.is_finite() && v.y > -0.01 && v.x.abs() < 0.62 * c.body.marks.height), "{year}: {}", p.name);
            }
            assert!(c.stats.vertices < 14_000, "{year}: {} vertices", c.stats.vertices);
        }
    }
}

#[test]
fn hung_cloth_folds_and_keeps_its_length() {
    // the same trousers on the same person: hung cloth is wrinkled (its normals vary over a few centimetres), and the
    // hems end at the shoes, not on the ground nor up the shin
    let c = human::generate(&resolve(json!({"seed": 4, "sex": 1, "age": 35, "clothing": ["shirt", "chinos", "shoes"]})));
    let p = c.pieces.iter().find(|p| p.name == "chinos").unwrap();
    let low = p.pos.iter().map(|v| v.y).fold(f32::MAX, f32::min);
    let ankle = c.body.at("foot_l").y;
    assert!(low > 0.0 && low < ankle, "the hem is at {low} m, the ankle at {ankle}");
    let knee = c.body.at("calf_l").y;
    let bend = |from: f32, to: f32| {
        let mut sum = (0.0f32, 0);
        for t in &p.tris {
            let v = t.map(|i| i as usize);
            if v.iter().all(|&i| p.pos[i].y > from && p.pos[i].y < to) {
                for k in 0..3 {
                    let (a, b) = (v[k], v[(k + 1) % 3]);
                    sum.0 += p.nrm[a].angle_between(p.nrm[b]) / (p.pos[a] - p.pos[b]).length().max(1e-3);
                    sum.1 += 1;
                }
            }
        }
        sum.0 / sum.1.max(1) as f32
    };
    let (shin, hem) = (bend(ankle + 0.18, knee - 0.05), bend(low + 0.02, ankle + 0.08));
    assert!(hem > shin * 1.1, "cloth does not gather over the shoe: {hem} against {shin} on the shin");
}

#[test]
fn the_renderer_knows_every_stuff_and_pattern() {
    use human::fabric::{Stuff, STUFFS, WEAVES};
    let sh = include_str!("../../shaders/entity.wgsl");
    for (n, k) in STUFFS {
        let s = Stuff::new(n, "plain", [0.2, 0.4, 0.6], [1.6, 0.8]);
        assert_eq!((s.name(), s.kind), (*n, *k));
        assert!(s.kind < 16);
    }
    for (n, k) in WEAVES.iter().filter(|w| w.1 > 0) {
        assert!(sh.contains(&format!("case {k}u: {{")), "no pattern {n} in cloth_pattern");
        // the second colour comes back out of its 24 bits
        let x = Stuff::new("wool", n, [0.2, 0.4, 0.6], [1.6, 0.8]).packed();
        assert_eq!(x[0] as u32, 6 + 16 * k);
        let c = x[3] as u32;
        for (i, want) in [0.2f32, 0.4, 0.6].into_iter().enumerate() {
            let v = ((c >> (16 - 8 * i)) & 255) as f32 / 255.0;
            assert!((v * v - want).abs() < 0.01);
        }
    }
    for n in profile::PATTERNS.iter().filter(|n| !["denim", "knit"].contains(n)) {
        assert!(WEAVES.iter().any(|w| w.0 == *n), "{n}");
    }
    assert!(profile::FABRICS.iter().all(|f| STUFFS.iter().any(|s| s.0 == *f)));
}

#[test]
fn an_exported_copy_carries_its_pictures_and_clips() {
    let (from, to) = (written(person(), "from.glb"), tmp("to.glb"));
    human::clips::export(&from, &to).unwrap();
    let (doc, _, images) = gltf::import(&to).unwrap();
    assert!(images.iter().any(|i| i.width >= 1024), "no full-size picture in the copy");
    assert!(doc.images().all(|i| !i.name().unwrap_or("").starts_with(pack::PREFIX)), "a picture still points at the engine");
    assert!(doc.animations().count() >= 20, "{} clips", doc.animations().count());
    // the cached file only names them, and stays small
    let kb = std::fs::metadata(&from).unwrap().len() / 1024;
    assert!(kb < 3500, "a crowd person's file is {kb} KB");
}

#[test]
fn skin_is_skin_coloured_and_freckles_and_bald_heads_are_painted() {
    for (tone, mel, red) in profile::TONES.iter().map(|t| (t.0, t.1, t.2)) {
        let a = human::albedo(mel, red);
        // red above green above blue, with blue under green (fair skin is not pink-grey)
        assert!(a[0] > a[1] && a[1] > a[2] && a[2] < a[1] * 0.85, "{tone}: albedo {a:?}");
    }
    let (a, b) = (human::albedo(0.04, 0.5), human::albedo(0.95, 0.3));
    assert!(a[1] > 4.0 * b[1], "pale {a:?} and deep {b:?}");
    let plain = pack::texture("skin_young_caucasian_female").unwrap();
    for n in ["skin_young_caucasian_female|bald", "skin_young_caucasian_female|f0.8"] {
        let x = pack::texture(n).unwrap();
        let changed = x.pixels().zip(plain.pixels()).filter(|(a, b)| a != b).count();
        assert!(changed > 5_000 && changed < plain.pixels().len() / 2, "{n} changes {changed} texels");
    }
}

#[test]
fn eyes_have_an_iris_of_their_colour_a_pupil_and_a_white() {
    let im = pack::texture("eye|0.1,0.22,0.42").unwrap();
    let s = im.width() as f32;
    for (cx, cy) in pack::EYE_CENTRES {
        let at = |r: f32| {
            let mut sum = [0u32; 3];
            for k in 0..32 {
                let t = k as f32 / 32.0 * std::f32::consts::TAU;
                let p = im.get_pixel(((cx + r * pack::IRIS_R * t.cos()) * s) as u32, ((cy + r * pack::IRIS_R * t.sin()) * s) as u32);
                (0..3).for_each(|c| sum[c] += p[c] as u32);
            }
            sum.map(|x| x / 32)
        };
        let (pupil, iris, white) = (at(0.1), at(0.6), at(1.35));
        assert!(pupil.iter().all(|c| *c < 40), "pupil {pupil:?}");
        assert!(iris[2] > iris[0] && iris.iter().sum::<u32>() < white.iter().sum::<u32>(), "iris {iris:?} white {white:?}");
        assert!(white.iter().all(|c| *c > 130), "white {white:?}");
    }
    let glb = gltf::Gltf::open(written(person(), "eye.glb")).unwrap();
    let eye = glb.materials().find(|m| m.name() == Some("eye")).unwrap();
    assert_eq!(crate::scene::gltf_shading(&eye).shade, crate::pbr::SHADE_EYE);
    for n in ["eyes", "lashes", "brows", "teeth", "tongue"] {
        assert!(person().pieces.iter().any(|p| p.name == n && !p.tris.is_empty()), "no {n}");
    }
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
fn the_first_bodies_made_fit_anybody_of_today() {
    let first: Vec<super::Look> = super::everyday().collect();
    assert!((8..16).contains(&first.len()));
    for id in 0..400u32 {
        let l = super::resident_look(id % 2 == 0, (id * 7 % 90) as f32, (id % 10) as f32 / 10.0, id, "unemployed", "middle", false, id % 5 == 0);
        let best = first.iter().filter_map(|o| l.distance(o)).min();
        assert!(best.is_some_and(|d| d < 30), "{l:?}: {best:?}");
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
    // nobody off duty is put into a uniform while there is anything else to wear, however many wear it already
    let suit = resident_look(false, 70.0, 0.9, 5, "manager", "elite", true, false);
    assert!(off.distance(&on).unwrap() > 1000 && off.distance(&suit).unwrap() < 100);
    // the young have a face of about their age, if in other clothes, rather than an old one's
    let young = |occupation: &str| resident_look(true, 24.0, 0.7, 5, occupation, "middle", true, false);
    let old = super::Look { band: 3, ..young("manager") };
    assert!(young("manager").distance(&old) > young("manager").distance(&young("unemployed")));
    // a person's dyes fit an f32, and tell the clothes that may change from a uniform
    let dyes: std::collections::HashSet<u32> = (0..100).map(|id| super::dye(id, true, false)).collect();
    assert!(dyes.len() > 95 && dyes.iter().all(|d| *d < 1 << 20 && d & 3 == 2));
    assert_eq!((super::dye(7, false, false) & 3, super::dye(7, true, true) & 3), (1, 3));
    let child = resident_look(false, 8.0, 0.3, 5, "student", "middle", false, false);
    let woman = resident_look(true, 40.0, 0.3, 5, "police officer", "middle", true, false);
    assert!(on.distance(&child).is_none() && on.distance(&woman).is_none());
    // in 1300 nobody wears a uniform, jeans or a T-shirt, and nobody of today stands in for them
    for l in [on, off, child, woman] {
        for region in ["western_europe", "east_asia", "south_asia", "sub_saharan_africa", "latin_america"] {
            for cold in [false, true] {
                let old = l.in_year(1300, region, cold);
                let r = resolve(old.profile());
                for g in &r.clothing {
                    assert!(!["shirt", "tshirt", "jeans", "jacket", "suit", "hoodie", "hat", "trousers", "coat"].contains(&g.kind.as_str()), "{region}: {}", g.kind);
                }
                assert!(!cold || r.clothing.iter().any(|g| g.kind == "cloak"));
                assert!(old.distance(&l).is_none());
            }
        }
        // a policeman of 1920 keeps his uniform
        assert_eq!(l.in_year(1920, "western_europe", false).era == 0, l.outfit == on.outfit);
        assert_eq!(l.in_year(2025, "western_europe", false), l);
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
    let new = gi_probe(sky, traced, 2.0, true);
    for (tone, mel, red) in profile::TONES.iter().map(|t| (t.0, t.1, t.2)) {
        let a = human::albedo(mel, red);
        let lit = [0, 1, 2].map(|i| a[i] * new[i]);
        let h = hue_deg(lit);
        assert!((5.0..44.0).contains(&h), "{tone}: skin under the canopy has hue {h:.0} (skin is about 10 to 40)");
    }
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
            eprintln!("{detail}: {g:.0} ms + write {w:.0} ms; {} vertices, {} triangles, {} KB file; {}", c.stats.vertices, c.stats.triangles, bytes.len() / 1024, steps.join(", "));
        }
    }
}

/// The iris is 11.7 mm across on every adult and hardly less on a child, the cornea stands out over it, and the lids
/// rest over its top without reaching the pupil.
#[test]
fn eyes_are_the_right_size_and_the_lids_rest_over_the_iris() {
    for (seed, age, sex) in [(1, 25, 0), (2, 40, 1), (3, 70, 0), (4, 82, 1), (5, 8, 0), (6, 33, 1), (7, 19, 0)] {
        let c = human::generate(&resolve(json!({"seed": seed, "age": age, "sex": sex})));
        let e = c.pieces.iter().find(|p| p.name == "eyes").unwrap();
        let skin = &c.pieces[0];
        let blink = &c.morphs.iter().find(|m| m.name == "blink").unwrap().deltas[0];
        for (s, mid) in c.body.marks.eyes.iter().enumerate() {
            let mine: Vec<usize> = (0..e.pos.len()).filter(|&i| (e.pos[i].x < 0.0) == (s == 1)).collect();
            let off = |uv: [f32; 2]| pack::EYE_CENTRES.iter().map(|c| (uv[0] - c.0).hypot(uv[1] - c.1)).fold(f32::MAX, f32::min) / pack::IRIS_R;
            let front = *mine.iter().min_by(|&&a, &&b| off(e.uv[a]).total_cmp(&off(e.uv[b]))).unwrap();
            let axis = (e.pos[front] - *mid).normalize();
            for &i in &mine {
                let (o, side) = (off(e.uv[i]), (e.pos[i] - *mid).cross(axis).length());
                if (0.7..1.3).contains(&o) {
                    assert!((0.0052..0.0061).contains(&(side / o)), "seed {seed}: an iris {:.1} mm across", side / o * 2000.0);
                }
            }
            // how far the clear front falls away towards the iris' edge: a cornea of 8.3 mm drops 2.4 mm, the bare
            // ball would only 1.3
            let falls: Vec<f32> = mine.iter().filter(|&&i| (0.5..1.02).contains(&off(e.uv[i]))).map(|&i| (e.pos[front] - e.pos[i]).dot(axis) / off(e.uv[i]).powi(2)).collect();
            let fall = falls.iter().sum::<f32>() / falls.len().max(1) as f32;
            assert!((0.0017..0.0032).contains(&fall), "seed {seed}: the cornea falls {:.2} mm to the iris' edge", fall * 1000.0);
            let edge = skin.refs.iter().position(|v| *v == [body::LID[s] as u16; 3]).unwrap();
            let lid = skin.pos[edge].y - mid.y;
            assert!((0.0022..0.0057).contains(&lid), "seed {seed}, age {age}: the upper lid rests {:.1} mm above the pupil", lid * 1000.0);
            // and a blink still brings it all the way down, no further
            let shut = lid + blink.iter().find(|d| d.0 as usize == edge).unwrap().1.y;
            // (an old man's lower lid sags, and the upper one goes after it)
            assert!((-0.0092..-0.002).contains(&shut), "seed {seed}, age {age}: shut, the lid's edge is {:.1} mm from the pupil", shut * 1000.0);
        }
    }
}

/// Two drivers of one kind may be made at the same moment by two threads: both get their file.
#[test]
fn the_same_person_can_be_made_by_many_threads_at_once() {
    let who = json!({"seed": 918273, "detail": "crowd"});
    let _ = std::fs::remove_file(super::cache_path(&resolve(who.clone())));
    let start = std::sync::Barrier::new(4);
    let made: Vec<_> = std::thread::scope(|s| {
        let threads: Vec<_> = (0..4).map(|_| s.spawn(|| (start.wait(), super::make(&who, None)).1.map(|m| m.path))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let path = made[0].clone().unwrap();
    assert!(made.iter().all(|m| m.as_ref() == Ok(&path)), "{made:?}");
    assert!(crate::anim::load(&path).is_ok());
    let _ = std::fs::remove_file(path);
}

/// Shoulders and heads as shares of height, against what the tables of anthropometry give for grown people (the mean of
/// many: one person may well be broad).
#[test]
fn bodies_have_the_proportions_of_people() {
    for (sex, joints) in [(1, 0.200..0.224), (0, 0.183..0.207)] {
        let n = 40;
        let (mut wide, mut head) = (0.0, 0.0);
        for s in 0..n {
            let b = body::build(&resolve(json!({"seed": s, "sex": sex, "age": 22 + s % 30, "detail": "crowd"})));
            let j = |n: &str| b.bones.iter().find(|x| x.name == n).unwrap().pos;
            wide += (j("upperarm_l") - j("upperarm_r")).length() / b.marks.height / n as f32;
            head += b.marks.head.hh / b.marks.height / n as f32;
        }
        assert!(joints.contains(&wide), "sex {sex}: the shoulder joints are {wide:.3} of the height apart");
        assert!((0.127..0.137).contains(&head), "sex {sex}: a head is {head:.3} of the height");
    }
}

/// Skin goes with the descent that is asked for, a beard with the hair; what is given itself wins.
#[test]
fn skin_and_beards_go_with_what_is_asked_for() {
    for seed in 0..40 {
        let m = |a: serde_json::Value| resolve(json!({"seed": seed, "ancestry": a})).melanin;
        let (e, f, a) = (m(json!("european")), m(json!("african")), m(json!("asian")));
        assert!(e < 0.3 && f > 0.55 && a > 0.08 && a < 0.45, "{seed}: {e} {f} {a}");
        assert!((resolve(json!({"seed": seed, "ancestry": "african", "skin": {"tone": "tan"}})).melanin - 0.5).abs() < 1e-3);
        let b = resolve(json!({"seed": seed, "sex": 1, "age": 25, "hair": {"color": "black"}, "facial_hair": "beard"})).facial_hair_color;
        assert!(b[0] < 0.1, "{seed}: a black-haired man's beard is {b:?}");
    }
}

/// Where sleeves of another colour begin the edge is a clean line round the arm, not a saw.
#[test]
fn a_sleeve_is_set_in_along_a_clean_line() {
    use std::collections::BTreeMap;
    let mut all = vec![];
    for (seed, sex, garment, detail) in [(44, "female", "jacket", "standard"), (7, "male", "jacket", "crowd"), (12, "male", "tshirt", "standard"), (5, "female", "hoodie", "crowd")] {
        let c = human::generate(&resolve(json!({"seed": seed, "sex": sex, "age": 45, "detail": detail, "clothing": [{"garment": garment, "pattern": "contrast_sleeves"}, {"garment": "jeans"}, {"garment": "shoes"}]})));
        let p = c.pieces.iter().find(|p| p.name.contains(garment)).unwrap_or_else(|| panic!("{garment}: {:?}", c.pieces.iter().map(|p| &p.name).collect::<Vec<_>>()));
        // (pieces of the pattern share no vertices: places tell which edges meet)
        let at = |i: u32| p.pos[i as usize].to_array().map(|x| (x * 1e5).round() as i32);
        let mut sides: BTreeMap<([i32; 3], [i32; 3]), [u32; 2]> = BTreeMap::new();
        for t in &p.tris {
            let sleeve = t.iter().map(|&i| p.uv[i as usize][0]).sum::<f32>() / 3.0 * 16.0 > 10.5;
            for k in 0..3 {
                let (a, b) = (at(t[k]), at(t[(k + 1) % 3]));
                sides.entry((a.min(b), a.max(b))).or_default()[sleeve as usize] += 1;
            }
        }
        let mut near: BTreeMap<[i32; 3], Vec<[i32; 3]>> = BTreeMap::new();
        for ((a, b), _) in sides.iter().filter(|x| x.1[0] > 0 && x.1[1] > 0) {
            near.entry(*a).or_default().push(*b);
            near.entry(*b).or_default().push(*a);
        }
        assert!(near.len() > 20, "{garment}: no seam found");
        let v = |a: [i32; 3]| Vec3::from(a.map(|x| x as f32 * 1e-5));
        let sharp = near.iter().filter(|(a, n)| n.len() != 2 || (v(**a) - v(n[0])).angle_between(v(n[1]) - v(**a)) > 1.0).count();
        all.push((seed, garment, sharp, near.len()));
    }
    assert!(all.iter().all(|x| x.2 * 12 <= x.3), "corners in the seam of all its places: {all:?}");
}

/// Whoever is right in front of the camera gets their full body, and it has the crowd body's skeleton and clips, so that they
/// go on with their step in it.
#[test]
fn a_resident_close_by_changes_into_the_same_person_in_full() {
    let look = super::resident_look(true, 30.0, 0.4, 7, "clerk", "middle", false, false);
    let (mut w, mut anims) = (super::Wardrobe::default(), crate::anim::Anims::default());
    let until = std::time::Instant::now() + std::time::Duration::from_secs(120);
    let wait = || {
        assert!(std::time::Instant::now() < until, "not made in time");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    while w.is_empty() {
        w.tick(std::iter::once(look), &mut anims);
        wait();
    }
    let crowd = w.fitting(&look).unwrap().0.to_string();
    assert!(w.close(&crowd, 0.0).is_none());
    while w.close(&crowd, 1.0).is_none() {
        assert_eq!(w.tick_close(std::iter::once(crowd.as_str()), &mut anims, 1.0), None);
        wait();
    }
    let full = w.close(&crowd, 1.0).unwrap().to_string();
    assert!(!w.sewing_close() && full != crowd);
    let (a, b) = (anims.model(&crowd).unwrap(), anims.model(&full).unwrap());
    assert!(b.rest.vertices.len() > 3 * a.rest.vertices.len());
    assert_eq!(a.names, b.names);
    assert_eq!(a.clips.iter().map(|c| &c.name).collect::<Vec<_>>(), b.clips.iter().map(|c| &c.name).collect::<Vec<_>>());
    // in the middle of a step, they are in the middle of it after the change
    let none = crate::renderer::MeshRange { first_index: 0, index_count: 0, base_vertex: 0, radius: 1.0 };
    anims.add(1, &crowd, none);
    anims.advance(1, &a, "walk", 1.0, false, 0.0);
    anims.set_phase(1, 0.4);
    let was = anims.remove(1).unwrap();
    anims.add(1, &full, none);
    anims.carry_on(1, was);
    let before = anims.phase(1);
    assert!(before.is_some_and(|p| (p - 0.4).abs() < 1e-3), "{before:?}");
}

/// Residents in clothes of their own: mostly long trousers on grown-ups, and builds from slight to stout.
#[test]
fn a_crowd_is_not_all_slim_and_bare_legged() {
    let mut men = [0; 2];
    let mut women = [0; 2];
    let mut weights = vec![];
    for band in 1..4u8 {
        for tone in 0..6u8 {
            for variant in 0..4u8 {
                for female in [false, true] {
                    let l = super::Look { female, band, tone, outfit: 0, variant, era: 0, region: 0, wrapped: false };
                    let r = resolve(l.profile());
                    let bare = r.clothing.iter().any(|g| matches!(g.kind.as_str(), "shorts" | "skirt" | "dress"));
                    let n = if female { &mut women } else { &mut men };
                    n[0] += 1;
                    n[1] += bare as usize;
                    weights.push(r.weight);
                }
            }
        }
    }
    weights.sort_by(f32::total_cmp);
    let (low, high) = (weights[weights.len() / 10], weights[weights.len() * 9 / 10]);
    println!("bare legs: men {men:?}, women {women:?}; weight {low:.2} to {high:.2}");
    assert!(men[1] * 100 <= men[0] * 16, "men in shorts: {men:?}");
    assert!((15..=45).contains(&(women[1] * 100 / women[0])), "women in skirts, dresses and shorts: {women:?}");
    assert!(low < 0.42 && high > 0.68, "{low} to {high}");
}

/// A skirt is made in two pieces, what lies on the hips and what hangs from it. Their seam opened by up to six centimetres, and
/// the street showed through between them.
#[test]
fn a_skirt_hangs_on_its_waistband() {
    for (seed, detail) in [(12, "crowd"), (5, "crowd"), (12, "standard")] {
        let c = human::generate(&resolve(json!({"seed": seed, "sex": "female", "age": 60, "detail": detail, "clothing": ["tshirt", "sweater", "skirt", "shoes"]})));
        let of = |hangs: bool| c.pieces.iter().find(|p| p.name == "skirt" && p.sim.is_empty() != hangs).expect("a skirt in two pieces");
        let (band, hang) = (of(false), of(true));
        // the edges that only one triangle has: the hem, and the seam
        let id = |p: Vec3| p.to_array().map(|x| (x * 2e4).round() as i32);
        let mut uses: std::collections::HashMap<_, u32> = Default::default();
        for t in band.tris.iter() {
            for k in 0..3 {
                let (a, b) = (id(band.pos[t[k] as usize]), id(band.pos[t[(k + 1) % 3] as usize]));
                *uses.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let low = band.pos.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        let seam: Vec<usize> = (0..band.pos.len()).filter(|&i| uses.iter().any(|(e, n)| *n == 1 && (e.0 == id(band.pos[i]) || e.1 == id(band.pos[i]))) && band.pos[i].y < low + 0.03).collect();
        assert!(seam.len() > 8, "seed {seed} {detail}: {} corners", seam.len());
        for &i in &seam {
            let (q, j) = hang.pos.iter().enumerate().map(|(j, q)| (q.distance(band.pos[i]), j)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
            assert!(q < 0.0005, "seed {seed} {detail}: the seam is open by {q} m at {}", band.pos[i]);
            let (a, b) = (band.weights[i].top4(), hang.weights[j].top4());
            assert!((0..4).all(|k| (a.1[k] - b.1[k]).abs() < 0.02), "seed {seed} {detail}: the two sides move apart: {a:?} {b:?}");
        }
    }
}
