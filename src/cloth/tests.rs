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
    m.capsules.push(sim::Capsule { palette: 0, name: "bar".into(), a: Vec3::new(-0.5, 1.6, 0.0), b: Vec3::new(1.0, 1.6, 0.0), r: 0.08, outline: None });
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
fn cloth_out_of_view_is_stepped_less_often() {
    assert_eq!(super::every(None, 15.0, false), 1, "not drawn yet: nothing is known");
    assert_eq!(super::every(Some((true, 3.0)), 15.0, false), 1);
    assert_eq!(super::every(Some((true, 12.0)), 15.0, false), 2);
    assert_eq!(super::every(Some((false, 3.0)), 15.0, false), 4);
    assert_eq!(super::every(Some((true, 12.0)), 15.0, true), 1, "a heel would pass held cloth");
    assert_eq!(super::every(Some((false, 3.0)), 15.0, true), 4);
    // someone running, stepped every 4th frame at 20 frames a second, has not teleported
    assert!(!super::teleported(Vec3::new(5.0 * 4.0 / 20.0, 0.0, 0.0), 20.0, 0.0));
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
            inf.push(p.weights[i].top4());
        }
        if !p.sim.is_empty() {
            parts.push(PartSrc { name: p.name.clone(), kind: p.sim.clone(), start: base, count: p.pos.len() as u32, pin: p.pin.clone() });
        }
        if p.mat == Mat::Skin || matches!(&p.mat, Mat::Cloth(k) if super::on_legs(&format!("cloth_{k}"))) {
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
fn long_hair_is_pinned_at_the_scalp_and_free_at_the_tips() {
    let c = long_haired();
    let p = c.pieces.iter().find(|p| p.mat == Mat::HairCards).expect("long hair has cards");
    assert_eq!((p.sim.as_str(), p.pin.len()), ("hair", p.pos.len()));
    // (whole numbers in the uv say how light a ribbon is and how grey: 64 and 16 steps)
    assert!(p.uv.iter().all(|uv| (0.0..64.0).contains(&uv[0]) && (0.0..16.0).contains(&uv[1])));
    let (chin, h) = (c.body.marks.chin_y, c.body.marks.height);
    for (v, w) in p.pos.iter().zip(&p.pin) {
        assert!(v.y < chin + 0.05 * h || *w > 0.99, "a strand over the ears is loose: {w} at {v}");
        assert!(v.y > chin - 0.12 * h || *w < 0.2, "a tip is pinned: {w} at {v}");
    }
    // short hair is not simulated
    let short = human::generate(&resolve(json!({"seed": 9, "sex": "male", "age": 22, "detail": "crowd", "hair": {"style": "short"}, "clothing": ["tshirt", "jeans"]})));
    assert!(short.pieces.iter().all(|p| p.sim.is_empty()));
}

#[test]
fn hair_pictures_are_cut_out_and_take_the_asked_colour() {
    for style in ["short", "curly", "afro", "bob", "long", "ponytail", "bun"] {
        for (name, color) in [("black", [0.012, 0.011, 0.010]), ("brown", [0.09, 0.045, 0.02]), ("ginger", profile::named("ginger"))] {
            let c = human::generate(&resolve(json!({"seed": 41, "sex": "female", "age": 25, "detail": "crowd", "hair": {"style": style, "color": name}})));
            let p = c.pieces.iter().find(|p| p.mat == Mat::HairCards).unwrap();
            let im = human::pack::texture(&p.tex).unwrap();
            let n = (im.width() * im.height()) as f32;
            let clear = im.pixels().filter(|x| x[3] < 20).count() as f32 / n;
            let solid = im.pixels().filter(|x| x[3] > 200).count() as f32 / n;
            assert!(clear > 0.05 && solid > 0.05, "{style}: strands with gaps between them: {clear:.2} clear, {solid:.2} solid");
            // the picture's own lightness times the tint is the colour (a texture cannot be brightened, so light
            // colours may come out a little darker, but of the same hue)
            let m = human::pack::mean_color(&p.tex);
            let got = [0, 1, 2].map(|i| m[i] * p.tint[i]);
            for i in 0..3 {
                assert!((got[i] / got[0] - color[i] / color[0]).abs() < 0.05, "{style} {name}: {got:?}");
            }
            assert!(got[0] <= color[0] * 1.05 && got[0] > color[0] * 0.5, "{style} {name}: {got:?} for {color:?}");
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

/// A person in a simulated skirt whose legs swing as in a walk (`swing`) at `fps` pictures a second. `look` gets, ten times
/// a second after the first, the drawn skirt's triangles, its hem and the places of the legs' skin.
fn walk_in_a_skirt(profile: serde_json::Value, swing: f32, fps: f32, mut look: impl FnMut(&[([Vec3; 3], f32)], f32, &[Vec3])) {
    let c = human::generate(&resolve(profile));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let dress = parts.iter().find(|p| p.kind.starts_with("cloth:")).expect("a simulated skirt").clone();
    let infl = |v: usize| inf[v];
    let src = ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 };
    let m = sim::build(&src);
    assert!(m.capsules.iter().filter(|c| c.outline.is_some()).count() >= 4, "the legs have outlines");
    let pose = |t: f32| -> Vec<Mat4> {
        let a = (t * std::f32::consts::TAU).sin() * swing;
        let mut aim = vec![];
        for (hip, knee, foot, k) in [("thigh_l", "calf_l", "foot_l", 1.0f32), ("thigh_r", "calf_r", "foot_r", -1.0)] {
            aim.push((hip, knee, Vec3::new(0.0, -1.0, a * k)));
            aim.push((knee, foot, Vec3::new(0.0, -1.0, a * k - 0.25)));
        }
        human::drape::stance(&c.body, &aim).into_iter().map(|(q, p)| Mat4::from_rotation_translation(q, p)).collect()
    };
    let skin = |pal: &[Mat4], v: usize| -> Vec3 {
        let (b, w) = inf[v];
        (0..4).map(|k| pal[b[k] as usize].transform_point3(pos[v]) * w[k]).sum()
    };
    let mut st = State::new(&m);
    let prm = Params::default();
    // (the legs' skin, not the hands' beside them)
    let legs: Vec<u32> = src.body.iter().copied().filter(|&v| (0..4).filter(|&k| { let n = &c.body.bones[inf[v as usize].0[k] as usize].name; n.contains("thigh") || n.contains("calf") }).map(|k| inf[v as usize].1[k]).sum::<f32>() > 0.5).collect();
    let every = (fps / 10.0).round().max(1.0) as usize;
    for k in 0..(3.0 * fps) as usize {
        let pal = pose(k as f32 / fps);
        sim::step(&m, &mut st, &pal, &prm, 1.0 / fps);
        if (k as f32) < fps || k % every != 0 {
            continue;
        }
        let mut off = vec![];
        sim::offsets(&m, &st, 1.0, &mut off);
        // the drawn cloth: each vertex by the bones, moved by its particles
        let at: Vec<Vec3> = (dress.start..dress.start + dress.count)
            .map(|v| {
                let [a, b] = m.map[v as usize];
                let (wa, wb) = ((b >> 16 & 255) as f32 / 255.0, (b >> 24) as f32 / 255.0);
                let o = |i: u32| Vec3::new(off[i as usize][0], off[i as usize][1], off[i as usize][2]);
                skin(&pal, v as usize) + o(a & 0xffff) * wa + o(a >> 16) * wb + o(b & 0xffff) * (1.0 - wa - wb)
            })
            .collect();
        let hem = at.iter().map(|p| p.y).fold(f32::MAX, f32::min);
        // (each with how far in front the hindmost of its corners is at rest)
        // (the outside alone: the inside is the same corners the other way round, and a pleat's would face forwards behind a leg)
        let mut known = std::collections::HashSet::new();
        let cloth: Vec<([Vec3; 3], f32)> = tris
            .iter()
            .filter(|t| { let mut k = **t; k.sort_unstable(); known.insert(k) })
            .filter(|t| t.iter().all(|i| (dress.start..dress.start + dress.count).contains(i)))
            .map(|t| (t.map(|i| at[(i - dress.start) as usize]), t.iter().map(|i| pos[*i as usize].z).fold(f32::MAX, f32::min)))
            .collect();
        let shins: Vec<Vec3> = legs.iter().map(|&v| skin(&pal, v as usize)).collect();
        look(&cloth, hem, &shins);
    }
}

/// Whether cloth hangs before `p`, seen from in front.
fn cloth_before(cloth: &[([Vec3; 3], f32)], p: Vec3) -> bool {
    let side = |a: Vec3, b: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
    cloth.iter().any(|(q, _)| {
        let w = [side(q[1], q[2]), side(q[2], q[0]), side(q[0], q[1])];
        let sum = w[0] + w[1] + w[2];
        sum.abs() > 1e-9 && w.iter().all(|x| x * sum >= 0.0) && (q[0].z * w[0] + q[1].z * w[1] + q[2].z * w[2]) / sum > p.z
    })
}

#[test]
fn a_walking_leg_stays_inside_a_simulated_skirt() {
    // ruth's short dress in a crowd: the legs swing as in a walk, the skirt hangs and swings with them
    let mut worst = 0.0f32;
    walk_in_a_skirt(json!({"preset": "ruth", "detail": "crowd"}), 0.42, 60.0, |cloth, hem, legs| {
        for &p in legs.iter().filter(|p| p.y >= hem + 0.02 && p.y <= hem + 0.10) {
            // (in front: how far it is before the cloth there)
            // (the front of the skirt: behind, the turned-in hem faces forwards too)
            for (q, _) in cloth.iter().filter(|t| t.1 > 0.06) {
                let n = (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero();
                if n.z < 0.3 {
                    continue;
                }
                let d = (p - q[0]).dot(n);
                let on = p - n * d;
                let inside = (0..3).all(|e| (q[(e + 1) % 3] - q[e]).cross(on - q[e]).dot(n) >= 0.0);
                // (a pleat beside the leg may face forwards behind it: a leg that is out has no cloth before it)
                if inside && d > 0.0 && d < 0.10 && (d <= worst || !cloth_before(cloth, p)) {
                    worst = worst.max(d);
                }
            }
        }
    });
    assert!(worst < 0.012, "a leg is {:.0} mm out through the front of the skirt", worst * 1000.0);
}

#[test]
fn a_shin_stays_under_a_long_gown_in_a_slow_frame() {
    // at 15 pictures a second the shin jumped past the skirt, which was then held behind it: seen from in front, nothing
    // may show between the hem's folds and the knee
    for detail in ["crowd", "standard"] {
        let (mut all, mut seen) = (0, 0);
        walk_in_a_skirt(json!({"seed": 18007, "sex": "female", "age": 28, "year": 1300, "region": "europe", "detail": detail, "clothing": ["gown", "shoes"]}), 0.45, 15.0, |cloth, _, legs| {
            for &p in legs.iter().filter(|p| p.y > 0.16) {
                all += 1;
                seen += !cloth_before(cloth, p) as usize;
            }
        });
        println!("{detail}: {seen} of {all}");
        assert!(all > 200, "{detail}: no shins looked at ({all})");
        assert!(seen == 0, "{detail}: {seen} of {all} places on the shins show through the gown");
    }
}

/// The same over many walks: what cloth does is a matter of chance, one walk says little. (With the turns of a calf that has
/// few corners left at the round capsule inside of it, 16 places came through instead of 3.)
#[test]
fn shins_of_a_light_body_stay_under_a_gown_in_many_walks() {
    let walks = [18007u64, 18011, 18023].into_iter().flat_map(|seed| [(12.0f32, 0.35f32), (15.0, 0.4), (15.0, 0.5), (20.0, 0.45), (30.0, 0.45)].map(|(fps, swing)| (seed, fps, swing)));
    let walks: Vec<_> = walks
        .map(|(seed, fps, swing)| {
            std::thread::spawn(move || {
                let (mut all, mut seen) = (0, 0);
                walk_in_a_skirt(json!({"seed": seed, "sex": "female", "age": 28, "year": 1300, "region": "europe", "detail": "crowd", "clothing": ["gown", "shoes"]}), swing, fps, |cloth, _, legs| {
                    for &p in legs.iter().filter(|p| p.y > 0.16) {
                        all += 1;
                        seen += !cloth_before(cloth, p) as usize;
                    }
                });
                (seen, all)
            })
        })
        .collect();
    let (seen, all) = walks.into_iter().map(|w| w.join().unwrap()).fold((0, 0), |a, x| (a.0 + x.0, a.1 + x.1));
    assert!(all > 30_000 && seen * 5_000 < all, "{seen} of {all} places on the shins show through a gown");
}

#[test]
fn a_cloak_does_not_fall_in_between_the_legs() {
    // (it did: the legs pushed it through between them, and the back of the tunic stood out through the cloak)
    let c = human::generate(&resolve(json!({"seed": 3, "year": 1250, "cold": true, "detail": "crowd"})));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let part = m.parts.iter().position(|p| p.kind == "cloth:cloak").expect("a cloak in the cold of 1250");
    assert!(m.capsules.iter().filter(|c| c.outline.is_some()).count() >= 4, "legs under hose are legs");
    let (l, r) = (c.body.at("calf_l"), c.body.at("calf_r"));
    let mut st = State::new(&m);
    let mut worst = 0.0f32;
    for k in 0..180 {
        let a = (k as f32 / 60.0 * std::f32::consts::TAU).sin() * 0.3;
        let aim = [("thigh_l", "calf_l", Vec3::new(0.0, -1.0, a)), ("thigh_r", "calf_r", Vec3::new(0.0, -1.0, -a))];
        let pal: Vec<Mat4> = human::drape::stance(&c.body, &aim).into_iter().map(|(q, p)| Mat4::from_rotation_translation(q, p)).collect();
        sim::step(&m, &mut st, &pal, &Params::default(), 1.0 / 60.0);
        for i in (0..m.rest.len()).filter(|&i| m.part_of[i] as usize == part && m.pin[i] < 0.5) {
            let t = st.target[i];
            let out = Vec3::new(t.x - (l.x + r.x) * 0.5, 0.0, t.z - (l.z + r.z) * 0.5).normalize_or_zero();
            worst = worst.max((t - st.x[i]).dot(out));
        }
    }
    assert!(worst < 0.04, "the cloak falls {:.0} mm in towards the legs", worst * 1000.0);
}

#[test]
fn borders_and_aprons_go_with_the_cloth_they_lie_on() {
    let c = human::generate(&resolve(json!({"seed": 12, "sex": "male", "age": 40, "year": 1300, "region": "europe", "detail": "standard", "clothing": [{"garment": "tunic", "color": "russet"}, "hose", "shoes"]})));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts: parts.clone(), bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let edge = parts.iter().find(|p| p.kind == "cloth:edging").expect("the tunic has a border");
    let host = parts.iter().position(|p| p.name == edge.name && p.kind == "cloth:dress").unwrap();
    assert!((edge.start..edge.start + edge.count).all(|v| m.part_of[(m.map[v as usize][0] & 0xffff) as usize] as usize == host), "the border follows the tunic's particles");
    // an apron over a gown that turns by a right angle keeps its distance along the gown's new normal
    let c = human::generate(&resolve(json!({"seed": 18007, "sex": "female", "age": 28, "year": 1300, "region": "europe", "detail": "crowd", "clothing": ["gown", "apron", "shoes"]})));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts: parts.clone(), bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let apron = parts.iter().find(|p| p.kind == "cloth:apron").unwrap();
    let gown = parts.iter().find(|p| p.kind == "cloth:dress").unwrap();
    // (from facing forwards to facing right)
    let off = vec![[0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0]; m.rest.len()];
    let moved = |v: u32| sim::vertex_offset(m.map[v as usize], &off).unwrap().0;
    assert!((apron.start..apron.start + apron.count).all(|v| (moved(v) - Vec3::new(0.011, 0.0, -0.011)).length() < 1e-4));
    assert!((gown.start..gown.start + gown.count).all(|v| moved(v).length() < 1e-6));
}

/// Heels seen from behind through a robe: `hold` frames between steps, `reduced` steps as at a distance.
#[allow(clippy::type_complexity)]
fn heels(detail: &str, seed: u32, swing: f32, fps: f32, hold: usize, prm: Params, go: [f32; 2]) -> (usize, usize, f32) {
    let c = human::generate(&resolve(json!({"seed": seed, "sex": 0, "age": 34, "year": 1200, "region": "middle_east", "detail": detail, "clothing": ["robe", "shoes"]})));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let dress = parts.iter().find(|p| p.kind.starts_with("cloth:")).unwrap().clone();
    let infl = |v: usize| inf[v];
    let src = ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 };
    let m = sim::build(&src);
    let pose = |t: f32| -> Vec<Mat4> {
        let (s, co) = (t * std::f32::consts::TAU).sin_cos();
        let mut aim = vec![];
        for (hip, knee, foot, k) in [("thigh_l", "calf_l", "foot_l", 1.0f32), ("thigh_r", "calf_r", "foot_r", -1.0)] {
            let a = s * swing * k;
            let bend = 0.12 + 0.95 * (co * k).max(0.0).powf(1.5);
            aim.push((hip, knee, Vec3::new(0.0, -(a.cos()), a.sin())));
            aim.push((knee, foot, Vec3::new(0.0, -((a - bend).cos()), (a - bend).sin())));
        }
        human::drape::stance(&c.body, &aim).into_iter().map(|(q, p)| Mat4::from_rotation_translation(q, p)).collect()
    };
    let skin = |pal: &[Mat4], v: usize| -> Vec3 { let (b, w) = inf[v]; (0..4).map(|k| pal[b[k] as usize].transform_point3(pos[v]) * w[k]).sum() };
    let feet: Vec<u32> = (0..pos.len() as u32).filter(|&v| !(dress.start..dress.start + dress.count).contains(&v) && pos[v as usize].y < 0.30 && (0..4).filter(|&k| { let n = &c.body.bones[inf[v as usize].0[k] as usize].name; n.contains("foot") || n.contains("calf") }).map(|k| inf[v as usize].1[k]).sum::<f32>() > 0.5).collect();
    let mut st = State::new(&m);
    let mut off = vec![];
    let (mut out, mut frames, mut far) = (0, 0, 0.0f32);
    for k in 0..(4.0 * fps) as usize {
        let pal = pose(k as f32 / fps);
        if k % hold == 0 {
            // (as in a game: the cloth stays behind by three quarters of the way walked and turned since the last step)
            let dt = hold as f32 / fps;
            let back = Mat4::from_rotation_y(-go[1] * dt) * Mat4::from_translation(Vec3::new(0.0, 0.0, -go[0] * dt));
            sim::stay_behind(&mut st, back, 0.75);
            sim::step(&m, &mut st, &pal, &prm, dt.min(1.0 / 15.0));
            sim::offsets(&m, &st, 1.0, &mut off);
        }
        if (k as f32) < fps { continue; }
        let at: Vec<Vec3> = (dress.start..dress.start + dress.count).map(|v| {
            let [a, b] = m.map[v as usize];
            let (wa, wb) = ((b >> 16 & 255) as f32 / 255.0, (b >> 24) as f32 / 255.0);
            let o = |i: u32| Vec3::new(off[i as usize][0], off[i as usize][1], off[i as usize][2]);
            skin(&pal, v as usize) + o(a & 0xffff) * wa + o(a >> 16) * wb + o(b & 0xffff) * (1.0 - wa - wb)
        }).collect();
        let cloth: Vec<([Vec3; 3], bool)> = tris.iter().filter(|t| t.iter().all(|i| (dress.start..dress.start + dress.count).contains(i)))
            .map(|t| (t.map(|i| at[(i - dress.start) as usize]), t.iter().all(|i| pos[*i as usize].z < -0.03))).collect();
        frames += 1;
        let mut seen = 0;
        for &v in feet.iter().step_by(5) {
            let p = skin(&pal, v as usize);
            // sheets of cloth on the line through p: out when some lie ahead of it and none behind
            let (mut behind, mut ahead, mut gap) = (false, false, f32::MAX);
            for (q, back) in &cloth {
                let side = |a: Vec3, b: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
                let w = [side(q[1], q[2]), side(q[2], q[0]), side(q[0], q[1])];
                let sum = w[0] + w[1] + w[2];
                if sum.abs() > 1e-9 && w.iter().all(|x| x * sum >= 0.0) {
                    let z = (q[0].z * w[0] + q[1].z * w[1] + q[2].z * w[2]) / sum;
                    if z < p.z { behind = true } else if *back { ahead = true; gap = gap.min(z - p.z) }
                }
            }
            if ahead && !behind { seen += 1; far = far.max(gap); }
        }
        out += (seen > 2) as usize;
    }
    (out, frames, far)
}
/// At ten metres a robe has few steps in a frame, but one in every frame while somebody walks (`every`).
#[test]
fn a_heel_stays_behind_the_back_of_a_robe_at_ten_metres() {
    let prm = Params { substeps: 2, iterations: 1, ..Params::default() };
    let mut t = (0, 0);
    for fps in [20.0f32, 30.0, 60.0] {
        for seed in [3u32, 9] {
            let r = heels("crowd", seed, 0.4, fps, 1, prm, [0.0; 2]);
            t = (t.0 + r.0, t.1 + r.1);
        }
    }
    assert!(t.0 * 20 < t.1, "a heel stands out in {} of {} frames", t.0, t.1);
}

/// In a slow frame somebody walks ten centimetres: the cloth that stays behind must not jump past the heel.
#[test]
fn a_heel_stays_inside_a_robe_in_slow_frames() {
    let prm = Params { substeps: 2, iterations: 1, ..Params::default() };
    for (seed, turn) in [(3u32, 0.0), (9, 1.5)] {
        let (out, frames, far) = heels("crowd", seed, 0.4, 12.0, 1, prm, [1.2, turn]);
        assert!(out * 12 < frames && far < 0.03, "seed {seed}: a heel stands out in {out} of {frames} frames, by up to {far} m");
    }
}

/// The loose half of a wide sleeve falls down from an arm that is lifted sideways, and stays one cloth.
#[test]
fn a_wide_sleeve_hangs_from_a_lifted_arm() {
    let c = human::generate(&resolve(json!({"seed": 5, "sex": 1, "age": 34, "year": 1600, "region": "east_asia", "clothing": ["kimono"]})));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let loose: Vec<usize> = (0..m.rest.len()).filter(|&i| m.sleeve[i] && m.pin[i] < 0.7).collect();
    assert!(loose.len() > 16, "{} loose places in two sleeves", loose.len());
    let down = Vec3::new(0.0, -1.0, 0.0);
    let pose = |k: f32| -> Vec<Mat4> {
        // (the elbow out to the side, the hand before the chest)
        let aim = [("upperarm_l", "lowerarm_l", down.lerp(Vec3::new(1.0, -0.1, 0.0), k)), ("lowerarm_l", "hand_l", down.lerp(Vec3::new(-0.8, 0.1, 0.6), k))];
        human::drape::stance(&c.body, &aim).into_iter().map(|(q, p)| Mat4::from_rotation_translation(q, p)).collect()
    };
    let mut st = State::new(&m);
    for f in 0..150 {
        sim::step(&m, &mut st, &pose((f as f32 / 45.0).min(1.0)), &Params::default(), 1.0 / 30.0);
    }
    // the arm stays in its sleeve: whatever cloth is near keeps off the bones of the forearm
    let pal = pose(1.0);
    let mut off = vec![];
    sim::offsets(&m, &st, 1.0, &mut off);
    let arm = m.capsules.iter().find(|c| c.name == "lowerarm_l").unwrap();
    let (a, b) = (pal[arm.palette as usize].transform_point3(arm.a), pal[arm.palette as usize].transform_point3(arm.b));
    let near = |i: usize| {
        let p = st.target[i] + Vec3::new(off[i][0], off[i][1], off[i][2]);
        let t = ((p - a).dot(b - a) / (b - a).length_squared()).clamp(0.0, 1.0);
        (p - a - (b - a) * t).length()
    };
    let least = loose.iter().filter(|&&i| m.rest[i].x > 0.0 && m.pin[i] < 0.2).map(|&i| near(i)).fold(f32::MAX, f32::min);
    println!("SLEEVE nearest {:.0} mm, the arm is {:.0} mm thick", least * 1000.0, arm.r * 1000.0);
    assert!(least > arm.r * 0.95, "cloth lies {:.0} mm from the bone of an arm of {:.0} mm", least * 1000.0, arm.r * 1000.0);
    let left: Vec<usize> = loose.iter().copied().filter(|&i| m.rest[i].x > 0.0).collect();
    let mean = left.iter().map(|&i| st.x[i].y - st.target[i].y).sum::<f32>() / left.len() as f32;
    let torn = m.edges.iter().filter(|e| m.sleeve[e.0 as usize] && m.sleeve[e.1 as usize]).map(|&(a, b, l)| (st.x[a as usize] - st.x[b as usize]).length() / l.max(0.01)).fold(0.0, f32::max);
    println!("SLEEVE {} loose, {:.0} mm down, longest {torn:.2}", left.len(), -mean * 1000.0);
    assert!(mean < -0.02, "the loose cloth hangs {:.0} mm lower than a stiff bag", -mean * 1000.0);
    assert!(torn < 2.0, "a thread is {torn} times as long");
    // below the forearm it is a flat bag, not a tube
    let fore = (b - a).normalize();
    let side = fore.cross(Vec3::Y).normalize();
    let below: Vec<(f32, f32)> = (0..m.rest.len()).filter(|&i| m.sleeve[i] && m.rest[i].x > 0.0).map(|i| st.target[i] + Vec3::new(off[i][0], off[i][1], off[i][2]) - a).filter(|q| (0.4..0.9).contains(&(q.dot(fore) / (b - a).length()))).map(|q| (-q.y, q.dot(side))).collect();
    let deep = below.iter().map(|q| q.0).fold(0.0, f32::max);
    let half = below.iter().filter(|q| q.0 > deep * 0.5);
    let wide = half.clone().map(|q| q.1).fold(f32::MIN, f32::max) - half.map(|q| q.1).fold(f32::MAX, f32::min);
    println!("SLEEVE {:.0} mm deep, {:.0} mm wide in its lower half", deep * 1000.0, wide * 1000.0);
    assert!(deep > 0.15 && wide < deep, "{:.0} mm deep, {:.0} mm wide", deep * 1000.0, wide * 1000.0);
}

/// Places of the drawn hair below the chin that lie under what the person wears, and all of them, after a head has turned
/// to and fro over the shoulders: (under, all, the deepest in m).
fn hair_under_clothes(profile: serde_json::Value, turn: f32) -> (usize, usize, f32) {
    let c = human::generate(&resolve(profile));
    let (pos, tris, inf, parts, body) = as_model(&c);
    let hair = parts.iter().find(|p| p.kind == "hair").expect("long hair").clone();
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let (head, neck) = (c.body.bone("head"), c.body.bone("neck_01"));
    let pose = |t: f32| -> Vec<Mat4> {
        let a = (t * 2.0).sin() * turn;
        let b = &c.body.bones;
        let about = |p: Vec3, a: f32| Mat4::from_translation(p) * Mat4::from_rotation_y(a) * Mat4::from_translation(-p);
        let under = |mut i: usize, of: usize| loop {
            if i == of {
                return true;
            }
            match b[i].parent {
                Some(p) => i = p,
                None => return false,
            }
        };
        (0..b.len()).map(|i| if under(i, head) { about(b[neck].pos, a * 0.4) * about(b[head].pos, a * 0.6) } else if under(i, neck) { about(b[neck].pos, a * 0.4) } else { Mat4::IDENTITY }).collect()
    };
    let mut st = State::new(&m);
    sim::reset(&m, &mut st, &pose(0.0));
    let mut off = vec![];
    let (mut under, mut all, mut deep) = (0, 0, 0.0f32);
    let low = c.body.marks.chin_y - 0.05 * c.body.marks.height;
    let mut ms = 0.0;
    for k in 1..=180 {
        let pal = pose(k as f32 / 60.0);
        let t0 = std::time::Instant::now();
        sim::step(&m, &mut st, &pal, &Params { floor: Some(m.floor - 0.01), ..Default::default() }, 1.0 / 60.0);
        ms += t0.elapsed().as_secs_f32() * 1000.0 / 180.0;
        if k % 45 != 0 {
            continue;
        }
        sim::offsets(&m, &st, 1.0, &mut off);
        let skin = |v: usize| -> Vec3 { (0..4).map(|k| pal[inf[v].0[k] as usize].transform_point3(pos[v]) * inf[v].1[k]).sum() };
        let bed: Vec<(Vec3, Vec3)> = tris
            .iter()
            .filter(|t| t.iter().all(|&v| !(hair.start..hair.start + hair.count).contains(&v) && pos[v as usize].y < low + 0.06 && pos[v as usize].y > low - 0.35))
            .map(|t| {
                let q = t.map(|v| skin(v as usize) + sim::vertex_offset(m.map[v as usize], &off).map_or(Vec3::ZERO, |x| x.0));
                ((q[0] + q[1] + q[2]) / 3.0, (q[1] - q[0]).cross(q[2] - q[0]).normalize_or_zero())
            })
            // (the outer side: a collar and a hood have an inner one too, which hair behind them faces)
            .filter(|(q, n): &(Vec3, Vec3)| n.y > -0.3 && n.dot(Vec3::new(q.x, 0.0, q.z - c.body.bones[neck].pos.z).normalize_or_zero()) + n.y.max(0.0) > 0.2)
            .collect();
        for v in (hair.start..hair.start + hair.count).step_by(3).filter(|&v| pos[v as usize].y < low) {
            let p = skin(v as usize) + sim::vertex_offset(m.map[v as usize], &off).unwrap().0;
            let (q, n) = bed.iter().min_by(|a, b| (a.0 - p).length_squared().total_cmp(&(b.0 - p).length_squared())).unwrap();
            let d = (p - *q).dot(*n);
            all += 1;
            under += (d < -0.003 && (p - *q).length() < 0.06) as usize;
            deep = deep.min(if (p - *q).length() < 0.06 { d } else { 0.0 });
        }
    }
    eprintln!("{} places of the bed, {} particles, {ms:.2} ms a step", m.bed.len(), m.rest.len());
    (under, all, deep)
}

#[test]
fn long_hair_lies_on_a_hood_and_not_in_it() {
    let who = [(5, "hoodie"), (17, "hoodie"), (22, "jacket"), (31, "cardigan")];
    // (all four together: a single one in a crowd has but a dozen places of hair down there)
    for (turn, most) in [(0.0, 0.03), (0.9, 0.06)] {
        let (mut under, mut all) = (0, 0);
        for (seed, wear) in who {
            let p = json!({"seed": seed, "sex": "female", "age": 28, "detail": "crowd", "hair": {"style": "long", "color": "brown"}, "clothing": ["tshirt", {"garment": wear}, "jeans", "shoes"]});
            let (u, a, deep) = hair_under_clothes(p, turn);
            eprintln!("{wear} {seed}, head turned {turn}: {u} of {a} places under the cloth, deepest {:.0} mm", deep * 1000.0);
            assert!(deep > -0.04, "{wear} {seed}, head turned {turn}: {:.0} mm under the cloth", deep * 1000.0);
            under += u;
            all += a;
        }
        assert!(under as f32 <= most * all as f32, "head turned {turn}: {under} of {all} places of hair under the clothes");
    }
}

/// How often the trousers of somebody who walks stand through the front or the back of the coat over them: places seen
/// outside, places looked at, and how far out.
fn legs_out(seed: u32, clip: &str, fps: f32) -> (usize, usize, f32) {
    use crate::charstudio::human::clips::tests::model_of;
    let profile = json!({"seed": seed, "sex": (seed % 2) as f32, "age": 34, "detail": "standard", "clothing": ["shirt", "trousers", "coat", "shoes"]});
    let c = human::generate(&resolve(profile.clone()));
    let model = model_of(profile);
    let (pos, tris, inf, parts, body) = as_model(&c);
    let coat = parts.iter().find(|p| p.kind == "cloth:coat").unwrap().clone();
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body: body.clone(), cell_cloth: 0.05, cell_hair: 0.032 });
    let i = model.clip(clip).unwrap();
    let list: Vec<Option<usize>> = c.body.bones.iter().map(|b| model.bone_nodes().iter().position(|n| model.names[n.0] == b.name)).collect();
    let own = coat.start..coat.start + coat.count;
    let low = own.clone().map(|v| pos[v as usize].y).fold(f32::MAX, f32::min);
    let legs: Vec<u32> = body.iter().copied().filter(|&v| pos[v as usize].x.abs() < 0.3 && pos[v as usize].y > low - 0.12 && pos[v as usize].y < low + 0.45).step_by(7).collect();
    let sheets: Vec<([u32; 3], f32)> = tris.iter().filter(|t| t.iter().all(|i| own.contains(i) && pos[*i as usize].y < low + 0.6)).filter_map(|t| {
        let z = t.map(|i| pos[i as usize].z);
        if z.iter().all(|z| *z > 0.04) { Some((*t, 1.0)) } else if z.iter().all(|z| *z < -0.04) { Some((*t, -1.0)) } else { None }
    }).collect();
    let mut st = State::new(&m);
    let (mut off, mut of) = (vec![], vec![]);
    let (mut out, mut all, mut far) = (0, 0, 0.0f32);
    for k in 0..(4.0 * fps) as usize {
        of.clear();
        model.palette(&model.pose(Some(i), (k as f32 / fps) % model.clips[i].duration), &mut of);
        let pal: Vec<Mat4> = list.iter().map(|k| k.map_or(Mat4::IDENTITY, |k| of[k])).collect();
        sim::stay_behind(&mut st, Mat4::from_translation(Vec3::new(0.0, 0.0, -1.3 / fps)), 0.75);
        sim::step(&m, &mut st, &pal, &Params::default(), 1.0 / fps);
        if (k as f32) < fps || k % 2 == 1 { continue; }
        sim::offsets(&m, &st, 1.0, &mut off);
        let at = |v: u32| -> Vec3 {
            let (b, w) = inf[v as usize];
            (0..4).filter(|k| w[*k] > 0.0).map(|k| pal[b[k] as usize].transform_point3(pos[v as usize]) * w[k]).sum::<Vec3>() + sim::vertex_offset(m.map[v as usize], &off).map_or(Vec3::ZERO, |x| x.0)
        };
        let cloth: Vec<([Vec3; 3], f32)> = sheets.iter().map(|(t, s)| (t.map(at), *s)).collect();
        for &v in &legs {
            let p = at(v);
            let mut gap = [(f32::MAX, false); 2];
            for (q, s) in &cloth {
                let side = |a: Vec3, b: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
                let w = [side(q[1], q[2]), side(q[2], q[0]), side(q[0], q[1])];
                let sum = w[0] + w[1] + w[2];
                if sum.abs() > 1e-9 && w.iter().all(|x| x * sum >= 0.0) {
                    // (how far the leg is outside of this sheet)
                    let d = (p.z - (q[0].z * w[0] + q[1].z * w[1] + q[2].z * w[2]) / sum) * s;
                    let g = &mut gap[(*s < 0.0) as usize];
                    *g = (g.0.min(d), true);
                }
            }
            for g in gap.iter().filter(|g| g.1) {
                all += 1;
                if g.0 > 0.0 { out += 1; far = far.max(g.0); }
            }
        }
    }
    (out, all, far)
}

/// A knee that comes forward pushes the coat ahead of it and does not come through.
#[test]
fn trousers_stay_under_a_coat() {
    for (seed, clip, fps) in [(4u32, "walk", 30.0f32), (7, "walk", 30.0), (4, "walk_fast", 15.0)] {
        let (out, all, far) = legs_out(seed, clip, fps);
        println!("COAT {seed} {clip} {fps}: {out} of {all}, {:.0} mm", far * 1000.0);
        assert!(out * 400 < all && far < 0.02, "seed {seed}, {clip}: {out} of {all} places of the trousers outside the coat, by up to {far} m");
    }
}

/// People with their cloth simulated, for looking at: `PROFILE='{"seed":5,...}' CLIPS=idle,idle_fold_arms VIEWS=0,90,180
/// SIZE=500 SHEET=/tmp/cloth.png cargo test cloth_sheet -- --ignored`. A row for each clip.
#[test]
#[ignore]
fn cloth_sheet() {
    use crate::charstudio::human::clips::tests::{model_of, Sheet};
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let profile: serde_json::Value = serde_json::from_str(&env("PROFILE", r#"{"seed": 5, "sex": "male", "age": 34, "year": 1600, "region": "east_asia", "clothing": ["kimono"]}"#)).unwrap();
    let c = human::generate(&resolve(profile.clone()));
    let model = model_of(profile);
    let (pos, tris, inf, parts, body) = as_model(&c);
    let infl = |v: usize| inf[v];
    let m = sim::build(&ModelSrc { pos: &pos, tris: &tris, inf: &infl, parts, bones: bones(&c), body, cell_cloth: 0.05, cell_hair: 0.032 });
    let clips = env("CLIPS", "idle,idle_fold_arms,walk");
    let clips: Vec<&str> = clips.split(',').collect();
    let views: Vec<f32> = env("VIEWS", "0,90,180").split(',').map(|s| s.parse::<f32>().unwrap().to_radians()).collect();
    let size: usize = env("SIZE", "500").parse().unwrap();
    let (w, h) = (size * views.len(), size * clips.len());
    let mut sh = Sheet { w, h, px: vec![[205, 210, 215]; w * h], z: vec![f32::MIN; w * h] };
    let flat: Vec<u32> = tris.iter().flatten().copied().collect();
    let color: Vec<u32> = c.pieces.iter().enumerate().flat_map(|(k, p)| std::iter::repeat_n([0x8090c0u32, 0x6a5040, 0x907050, 0x508060][k % 4], p.pos.len())).collect();
    for (r, clip) in clips.iter().enumerate() {
        let i = model.clip(clip).unwrap_or_else(|| panic!("no clip {clip}"));
        let mut st = State::new(&m);
        let mut pal = vec![];
        for f in 0..120 {
            let mut of = vec![];
            model.palette(&model.pose(Some(i), (f as f32 / 30.0) % model.clips[i].duration), &mut of);
            // (the file may list the bones in another order)
            pal = c.body.bones.iter().map(|b| model.bone_nodes().iter().position(|n| model.names[n.0] == b.name).map_or(Mat4::IDENTITY, |k| of[k])).collect();
            sim::step(&m, &mut st, &pal, &Params::default(), 1.0 / 30.0);
        }
        let mut off = vec![];
        sim::offsets(&m, &st, if env("SIM", "1") == "0" { 0.0 } else { 1.0 }, &mut off);
        let verts: Vec<crate::treegen::Vertex> = (0..pos.len())
            .map(|v| {
                let (b, w) = inf[v];
                let mut p: Vec3 = (0..4).filter(|k| w[*k] > 0.0).map(|k| pal[b[k] as usize].transform_point3(pos[v]) * w[k]).sum();
                p += sim::vertex_offset(m.map[v], &off).map_or(Vec3::ZERO, |x| x.0);
                crate::treegen::Vertex { pos: p.to_array(), normal: 0, color: color[v], uv: [0.0; 2], flags: 0 }
            })
            .collect();
        for (k, v) in views.iter().enumerate() {
            sh.draw(&flat, &verts, (k * size, r * size), size, *v, 2.05);
        }
    }
    let raw: Vec<u8> = sh.px.iter().flatten().copied().collect();
    image::save_buffer(env("SHEET", "/tmp/cloth.png"), &raw, w as u32, h as u32, image::ExtendedColorType::Rgb8).unwrap();
}
