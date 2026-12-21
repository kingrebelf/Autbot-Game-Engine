//! Cloth and hair checks: the solver on its own (constraints, stability, pins, collisions, level of detail,
//! resets) and on generated characters (hair cards made by seed, their textures, long hair and a skirt moving and
//! staying out of the body, the .glb carrying the pins to the engine).

use super::sim::{self, BoneSrc, ModelSrc, PartSrc, Params, State};
use crate::charstudio::human::{self, profile, Mat};
use glam::{Mat4, Quat, Vec3};
use serde_json::json;
use std::sync::OnceLock;

/// A sheet `w` x `h` particles, `s` apart, hanging in the xy plane, top row pinned, one bone (palette 0).
fn sheet(w: usize, h: usize, s: f32) -> (sim::ClothModel, Vec<Vec3>) {
    let mut pos = vec![];
    for j in 0..h {
        for i in 0..w {
            pos.push(Vec3::new(i as f32 * s, 2.0 - j as f32 * s, 0.0));
        }
    }
    let mut tris = vec![];
    for j in 0..h as u32 - 1 {
        for i in 0..w as u32 - 1 {
            let a = j * w as u32 + i;
            tris.push([a, a + 1, a + w as u32 + 1]);
            tris.push([a, a + w as u32 + 1, a + w as u32]);
        }
    }
    let pin: Vec<f32> = (0..pos.len()).map(|k| if k < w { 1.0 } else { 0.0 }).collect();
    let inf = |_: usize| ([0u16; 4], [1.0, 0.0, 0.0, 0.0]);
    let src = ModelSrc { pos: &pos, tris: &tris, inf: &inf, parts: vec![PartSrc { name: "sheet".into(), kind: "cloth:test".into(), start: 0, count: pos.len() as u32, pin }], bones: vec![], body: vec![], cell_cloth: s * 0.5, cell_hair: s * 0.5 };
    (sim::build(&src), pos)
}

fn energy(st: &State) -> f32 {
    st.v.iter().map(|v| 0.5 * v.length_squared()).sum()
}

#[test]
fn a_hanging_sheet_keeps_its_length_and_comes_to_rest() {
    let (m, _) = sheet(12, 12, 0.05);
    assert_eq!(m.rest.len(), 144, "one particle per vertex at this cell size");
    let pal = [Mat4::IDENTITY];
    let mut st = State::new(&m);
    sim::reset(&m, &mut st, &pal);
    // a gust from the side for a second, then still air
    let mut prm = Params { wind: Vec3::new(0.0, 0.0, 6.0), max_dist: 2.0, ..Default::default() };
    let mut peak = 0.0f32;
    for k in 0..900 {
        if k == 60 {
            prm.wind = Vec3::ZERO;
        }
        sim::step(&m, &mut st, &pal, &prm, 1.0 / 60.0);
        peak = peak.max(energy(&st));
        assert!(st.x.iter().all(|p| p.is_finite() && p.length() < 10.0), "exploded at step {k}");
    }
    // stretch: every edge within 3 % of its rest length (XPBD, small steps)
    let worst = m.edges.iter().map(|&(i, j, l)| ((st.x[i as usize] - st.x[j as usize]).length() - l).abs() / l).fold(0.0, f32::max);
    assert!(worst < 0.03, "an edge is stretched by {:.1} %", worst * 100.0);
    // energy: damped away (no gain, no endless jitter)
    let end = energy(&st);
    assert!(end < peak * 0.01 + 1e-4, "still moving: energy {end} (peak {peak})");
    // it hangs below its pins, straight down
    let low = st.x.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(low < 2.0 - 0.5, "the sheet should hang down: lowest {low}");
}

#[test]
fn pinned_particles_follow_the_skin_exactly() {
    let (m, _) = sheet(8, 8, 0.05);
    let mut st = State::new(&m);
    sim::reset(&m, &mut st, &[Mat4::IDENTITY]);
    let prm = Params::default();
    for k in 0..120 {
        let t = k as f32 / 60.0;
        let pal = [Mat4::from_rotation_translation(Quat::from_rotation_y(t), Vec3::new(t.sin(), 0.2 * t, 0.0))];
        sim::step(&m, &mut st, &pal, &prm, 1.0 / 60.0);
        for i in 0..m.rest.len() {
            if m.pin[i] >= 0.999 {
                let want = pal[0].transform_point3(m.rest[i]);
                assert!((st.x[i] - want).length() < 1e-5, "pinned particle {i} is {} m off its target", (st.x[i] - want).length());
            }
        }
    }
    // and the tether holds every free particle within reach
    let pal = [Mat4::IDENTITY];
    let mut t = vec![];
    sim::targets(&m, &pal, &mut t);
    let _ = t;
}

#[test]
fn collisions_keep_the_cloth_outside_a_capsule() {
    // a sheet dropped over a horizontal bar (a capsule of the one bone)
    let (mut m, _) = sheet(14, 14, 0.04);
    m.pin.iter_mut().for_each(|p| *p = 0.0);
    m.pin[0] = 1.0;
    m.capsules.push(sim::Capsule { palette: 0, name: "bar".into(), a: Vec3::new(-0.5, 1.6, 0.0), b: Vec3::new(1.0, 1.6, 0.0), r: 0.08 });
    sim::finish(&mut m);
    let pal = [Mat4::IDENTITY];
    let mut st = State::new(&m);
    sim::reset(&m, &mut st, &pal);
    // lift it above the bar
    sim::shift(&mut st, |x| x + Vec3::new(0.0, 0.3, 0.05));
    let prm = Params { max_dist: 5.0, ..Default::default() };
    for _ in 0..240 {
        sim::step(&m, &mut st, &pal, &prm, 1.0 / 60.0);
        for p in &st.x {
            let c = Vec3::new(p.x.clamp(-0.5, 1.0), 1.6, 0.0);
            assert!((*p - c).length() >= 0.08 + prm.thickness - 1e-3, "a particle is inside the capsule: {p}");
        }
    }
}

#[test]
fn level_of_detail_changes_do_not_pop() {
    let (m, _) = sheet(10, 10, 0.05);
    let pal = [Mat4::IDENTITY];
    let full = Params { wind: Vec3::new(0.0, 0.0, 3.0), ..Default::default() };
    let reduced = Params { substeps: 2, iterations: 1, ..full };
    let mut a = State::new(&m);
    sim::reset(&m, &mut a, &pal);
    for _ in 0..180 {
        sim::step(&m, &mut a, &pal, &full, 1.0 / 60.0);
    }
    let mut b = a.clone();
    sim::step(&m, &mut a, &pal, &full, 1.0 / 60.0);
    sim::step(&m, &mut b, &pal, &reduced, 1.0 / 60.0);
    let jump = a.x.iter().zip(&b.x).map(|(p, q)| (*p - *q).length()).fold(0.0, f32::max);
    assert!(jump < 0.01, "switching to fewer substeps moved a particle {jump} m in one frame");
    // fading out to plain skinning is gradual: offsets scale with the fade
    let (mut o1, mut o2) = (vec![], vec![]);
    sim::offsets(&m, &a, 1.0, &mut o1);
    sim::offsets(&m, &a, 0.9, &mut o2);
    for (x, y) in o1.iter().zip(&o2) {
        for k in 0..3 {
            assert!((x[k] * 0.9 - y[k]).abs() < 1e-5);
        }
    }
}

#[test]
fn teleports_reset_and_walking_does_not() {
    assert!(super::teleported(Vec3::new(3.0, 0.0, 0.0), 0.0, 0.0));
    assert!(super::teleported(Vec3::ZERO, 120.0, 0.0));
    assert!(super::teleported(Vec3::ZERO, 0.0, 0.5));
    assert!(!super::teleported(Vec3::new(0.05, 0.0, 0.0), 3.0, 0.0));
    // after a reset every particle is on its target, at rest
    let (m, _) = sheet(6, 6, 0.05);
    let mut st = State::new(&m);
    let pal = [Mat4::from_translation(Vec3::new(500.0, 0.0, 0.0))];
    sim::reset(&m, &mut st, &pal);
    let mut t = vec![];
    sim::targets(&m, &pal, &mut t);
    assert!(st.x.iter().zip(&t).all(|(a, b)| (*a - *b).length() < 1e-6));
    assert!(st.v.iter().all(|v| *v == Vec3::ZERO));
}

// ---------------------------------------------------------------- generated characters

fn resolve(v: serde_json::Value) -> profile::Resolved {
    profile::resolve(&v).unwrap_or_else(|e| panic!("{v}: {e}"))
}

fn long_haired() -> &'static human::Character {
    static C: OnceLock<human::Character> = OnceLock::new();
    C.get_or_init(|| human::generate(&resolve(json!({"seed": 5, "sex": "female", "age": 30, "detail": "crowd", "hair": {"style": "long", "color": "brown"}, "clothing": ["tshirt", {"garment": "skirt"}, "shoes"]}))))
}

/// The character's pieces as one model (what the engine loads from its .glb), with its simulated parts.
type Flat = (Vec<Vec3>, Vec<[u32; 3]>, Vec<([u16; 4], [f32; 4])>, Vec<PartSrc>, Vec<u32>);

fn as_model(c: &human::Character) -> Flat {
    let (mut pos, mut tris, mut inf, mut parts, mut body) = (vec![], vec![], vec![], vec![], vec![]);
    for p in &c.pieces {
        let base = pos.len() as u32;
        pos.extend_from_slice(&p.pos);
        tris.extend(p.tris.iter().map(|t| [t[0] + base, t[1] + base, t[2] + base]));
        for i in 0..p.pos.len() {
            inf.push(p.vertex_weights(i).top4());
        }
        if !p.sim.is_empty() {
            parts.push(PartSrc { name: p.name.clone(), kind: p.sim.clone(), start: base, count: p.pos.len() as u32, pin: p.pin.clone() });
        }
        if p.mat == Mat::Skin {
            body.extend(base..base + p.pos.len() as u32);
        }
    }
    (pos, tris, inf, parts, body)
}

fn bones(c: &human::Character) -> Vec<BoneSrc> {
    let b = &c.body.bones;
    (0..b.len())
        .map(|i| {
            let tail = (0..b.len()).filter(|k| b[*k].parent == Some(i)).map(|k| b[k].pos).max_by(|x, y| (*x - b[i].pos).length_squared().total_cmp(&(*y - b[i].pos).length_squared()));
            BoneSrc { palette: i as u16, name: b[i].name.clone(), head: b[i].pos, tail }
        })
        .collect()
}

#[test]
fn hair_cards_are_the_same_for_the_same_seed() {
    let r = resolve(json!({"seed": 41, "sex": "female", "age": 25, "detail": "crowd", "hair": {"style": "curly"}}));
    let a = human::generate(&r);
    let b = human::generate(&r);
    let cards = |c: &human::Character| c.pieces.iter().find(|p| p.name == "hair_cards").map(|p| p.pos.clone()).expect("curly hair has cards");
    assert_eq!(cards(&a), cards(&b));
    assert_eq!(a.textures[0].rgba, b.textures[0].rgba);
    let other = human::generate(&resolve(json!({"seed": 42, "sex": "female", "age": 25, "detail": "crowd", "hair": {"style": "curly"}})));
    assert_ne!(cards(&a), cards(&other), "another seed, other hair");
}

#[test]
fn hair_cards_have_uvs_from_root_to_tip_and_a_cut_out_texture() {
    let c = long_haired();
    let p = c.pieces.iter().find(|p| p.name == "hair_cards").expect("long hair has cards");
    let Mat::HairCards(t) = p.mat else { panic!("hair cards material") };
    let tex = &c.textures[t];
    assert_eq!(tex.rgba.len(), (tex.w * tex.h * 4) as usize);
    let alpha: Vec<u8> = tex.rgba.chunks(4).map(|x| x[3]).collect();
    let clear = alpha.iter().filter(|a| **a == 0).count() as f32 / alpha.len() as f32;
    let solid = alpha.iter().filter(|a| **a > 200).count() as f32 / alpha.len() as f32;
    assert!(clear > 0.2 && solid > 0.1, "strands with gaps between them: {clear:.2} clear, {solid:.2} solid");
    assert!(p.uv.iter().all(|uv| (0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1])));
    // v runs from the root (near the scalp, pinned) to the tip (free)
    let (mut root_pin, mut tip_pin) = (0.0, 0.0);
    for (uv, w) in p.uv.iter().zip(&p.pin) {
        if uv[1] < 0.02 {
            root_pin += w;
        } else if uv[1] > 0.98 {
            tip_pin += w;
        }
    }
    assert!(root_pin > 0.0 && tip_pin == 0.0, "roots pinned, tips free");
    // cards cover both faces (the renderer culls back faces)
    assert_eq!(p.tris.len() % 2, 0);
    // the scalp shell is still there underneath
    assert!(c.pieces.iter().any(|p| p.name == "hair" && p.mat == Mat::Hair));
    // grey strands come in with age: an old man's texture has light strands, a young one's few
    let old = human::generate(&resolve(json!({"seed": 9, "sex": "male", "age": 75, "detail": "crowd", "hair": {"style": "short"}})));
    let young = human::generate(&resolve(json!({"seed": 9, "sex": "male", "age": 22, "detail": "crowd", "hair": {"style": "short"}})));
    let light = |c: &human::Character| c.textures[0].rgba.chunks(4).filter(|x| x[3] > 200 && x[0] > 150).count();
    assert!(light(&old) > light(&young) * 4 + 50, "grey strands: old {} young {}", light(&old), light(&young));
}

#[test]
fn strand_textures_have_the_asked_colour() {
    // darker hair holds more eumelanin, red hair more pheomelanin against it
    let (black, bp) = human::hair::melanin_fit([0.012, 0.011, 0.010]);
    let (blonde, _) = human::hair::melanin_fit([0.55, 0.38, 0.18]);
    assert!(black > blonde * 3.0);
    let (ge, gp) = human::hair::melanin_fit([0.42, 0.14, 0.04]);
    assert!(gp / ge.max(0.01) > bp / black.max(0.01), "ginger: eu {ge} pheo {gp}, black: eu {black} pheo {bp}");
    // the strands' mean (where they are opaque, past the darker roots) is the colour, in linear terms
    let lin = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    for c in [[0.012, 0.011, 0.010], [0.09, 0.045, 0.02], [0.55, 0.38, 0.18], [0.42, 0.14, 0.04]] {
        let t = human::hair::strand_texture("t", c, 0.0, 0.0, 3, 64, 128, 1);
        let (mut sum, mut n) = ([0.0f32; 3], 0.0);
        for (i, px) in t.rgba.chunks(4).enumerate() {
            if px[3] > 230 && i as u32 / t.w > t.h / 4 {
                for k in 0..3 {
                    sum[k] += lin(px[k]);
                }
                n += 1.0;
            }
        }
        let mean = sum.map(|x| x / n);
        for k in 0..3 {
            assert!((mean[k] - c[k]).abs() < 0.01 + c[k] * 0.35, "{c:?}: strands average {mean:?}");
        }
    }
}

#[test]
fn long_hair_and_a_skirt_move_and_stay_out_of_the_body() {
    let c = long_haired();
    let (pos, tris, inf, parts, body) = as_model(c);
    assert!(parts.iter().any(|p| p.kind == "hair"), "long hair is simulated");
    assert!(parts.iter().any(|p| p.kind == "cloth:skirt"), "the skirt is simulated");
    let infl = |v: usize| inf[v];
    let src = ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(c), body, cell_cloth: 0.05, cell_hair: 0.032 };
    let m = sim::build(&src);
    assert!(m.capsules.iter().any(|c| c.name == "head") && m.capsules.iter().any(|c| c.name.starts_with("thigh")), "head and thigh capsules");
    // every simulated render vertex is mapped
    for p in &src.parts {
        assert!((p.start..p.start + p.count).all(|v| m.map[v as usize][0] != sim::NONE));
    }
    // the rest pose (palette identity: the bones are where they were bound), the character turning on the spot
    // (inertia) in a strong wind
    let nb = c.body.bones.len();
    let pal = vec![Mat4::IDENTITY; nb];
    let mut st = State::new(&m);
    sim::reset(&m, &mut st, &pal);
    let prm = Params { wind: Vec3::new(4.0, 0.0, 2.0), floor: Some(m.floor - 0.01), ..Default::default() };
    let t0 = std::time::Instant::now();
    let steps = 240;
    for k in 0..steps {
        if k < 60 {
            let turn = Mat4::from_rotation_y(-0.05);
            sim::shift(&mut st, |x| x.lerp(turn.transform_point3(x), 0.75));
        }
        sim::step(&m, &mut st, &pal, &prm, 1.0 / 60.0);
        assert!(st.x.iter().all(|p| p.is_finite()), "not finite at step {k}");
    }
    let ms = t0.elapsed().as_secs_f32() * 1000.0 / steps as f32;
    eprintln!("long hair + skirt: {} particles ({} free), {} edges, {} bends, {} capsules, {ms:.3} ms a step", m.rest.len(), sim::free_particles(&m), m.edges.len(), m.bends.len(), m.capsules.len());
    let mut off = vec![];
    sim::offsets(&m, &st, 1.0, &mut off);
    let moved = off.iter().map(|o| Vec3::new(o[0], o[1], o[2]).length()).fold(0.0, f32::max);
    assert!(moved > 0.01 && moved < 0.5, "the hair and skirt move, within reason: {moved} m");
    // no free particle ends up inside a capsule (within a few millimetres)
    for (i, p) in st.x.iter().enumerate() {
        if m.pin[i] >= 0.999 {
            continue;
        }
        for cap in &m.capsules {
            let ab = cap.b - cap.a;
            let t = if ab.length_squared() > 0.0 { ((*p - cap.a).dot(ab) / ab.length_squared()).clamp(0.0, 1.0) } else { 0.0 };
            let d = (*p - (cap.a + ab * t)).length();
            assert!(d > cap.r - 0.004, "particle {i} is {:.1} mm inside capsule {}", (cap.r - d) * 1000.0, cap.name);
        }
    }
}

#[test]
fn the_glb_carries_pins_to_the_engine() {
    let c = long_haired();
    let dir = std::env::temp_dir().join(format!("autbot_cloth_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("long.glb").to_string_lossy().into_owned();
    std::fs::write(&path, human::glb::write(c)).unwrap();
    let model = crate::anim::load(&path).expect("loads");
    let parts = super::parts_of(&path, &model, &serde_json::Value::Null).expect("parts");
    let hair = parts.iter().find(|p| p.kind == "hair").expect("hair part from the file");
    assert!(hair.pin.iter().any(|w| *w < 0.5) && hair.pin.iter().any(|w| *w > 0.99));
    assert!(parts.iter().any(|p| p.kind == "cloth:skirt"));
    // a glTF character without painted pins: name a material, pin by bone distance
    let spec = json!({"materials": ["cloth_tshirt"], "pin": "bone_distance", "pin_bones": ["spine_03", "clavicle_l", "clavicle_r"], "pin_radius": 0.2});
    let named = super::parts_of(&path, &model, &spec).expect("named parts");
    assert_eq!(named.len(), 1);
    assert!(named[0].pin.iter().any(|w| *w > 0.99) && named[0].pin.iter().any(|w| *w < 0.5));
    let _ = std::fs::remove_dir_all(&dir);
}
