use super::*;
use serde_json::json;
use crate::skeleton::Xf;

pub fn model_of(profile: Value) -> &'static Model {
    static M: OnceLock<std::sync::Mutex<HashMap<String, &'static Model>>> = OnceLock::new();
    let mut all = M.get_or_init(Default::default).lock().unwrap();
    all.entry(profile.to_string()).or_insert_with(|| {
        let r = super::super::profile::resolve(&profile).unwrap();
        let dir = std::env::temp_dir().join("autbot_clip_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{:016x}_{}.glb", r.hash(), std::process::id()));
        std::fs::write(&path, super::super::glb::write(&super::super::generate(&r))).unwrap();
        let m = crate::anim::load(&path.to_string_lossy()).unwrap();
        let _ = std::fs::remove_file(&path);
        Box::leak(Box::new(m))
    })
}

/// Very different bodies: an average adult, a child, an old woman, a heavy man.
fn people() -> Vec<(&'static str, &'static Model)> {
    [
        ("adult", json!({"seed": 1, "sex": "male", "age": 30, "weight": 0.5, "detail": "crowd"})),
        ("child", json!({"seed": 2, "sex": "female", "age": 7, "detail": "crowd"})),
        ("elder", json!({"seed": 3, "sex": "female", "age": 82, "posture": 0.8, "detail": "crowd"})),
        ("heavy", json!({"seed": 4, "sex": "male", "age": 45, "weight": 1.0, "detail": "crowd"})),
    ]
    .into_iter()
    .map(|(n, p)| (n, model_of(p)))
    .collect()
}

/// People as they come, for looking at: `PEOPLE=s11,s12` (`c11`: in the cold of 1250, in a cloak; `g1080`: a man, `g80` a
/// woman, of weight 0.80 who holds an elbow).
fn as_they_come(names: &str) -> Vec<(&'static str, &'static Model)> {
    let one = |n: &str| match (n.get(..1)?, n.get(1..)?.parse::<u64>().ok()?) {
        ("s", s) => Some(json!({"seed": s, "detail": "crowd"})),
        ("c", s) => Some(json!({"seed": s, "detail": "crowd", "year": 1250, "cold": true})),
        ("g", s) => Some(grips((s / 1000) as f32, (s % 1000) as f32 / 100.0)),
        _ => None,
    };
    names.split(',').filter_map(|n| one(n).map(|v| (&*n.to_string().leak(), model_of(v)))).collect()
}

/// Somebody who stands holding an elbow.
fn grips(sex: f32, weight: f32) -> Value {
    let of = |seed: u64| json!({"seed": seed, "sex": sex, "age": 35, "weight": weight, "detail": "crowd", "clothing": [{"garment": "hoodie"}, {"garment": "jeans"}]});
    of((0..2000).find(|&s| Style::of(&of(s)).keeps == Hold::Grip).unwrap())
}

/// An ordinary generated adult, and what the locomotion graph is told of the clips (character/animation.rs tests).
pub fn adult() -> &'static Model {
    people()[0].1
}
pub fn infos() -> Vec<crate::character::animation::ClipInfo> {
    adult().clips.iter().map(|c| crate::character::animation::ClipInfo { name: c.name.clone(), speed: c.speed, seconds: c.duration }).collect()
}

/// Filled triangles with a light from the upper left, orthographic, on a sheet of cells.
pub struct Sheet {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 3]>,
    pub z: Vec<f32>,
}

impl Sheet {
    pub fn draw(&mut self, tris: &[u32], verts: &[crate::treegen::Vertex], cell: (usize, usize), size: usize, yaw: f32, tall: f32) {
        let r = Quat::from_rotation_y(yaw);
        let s = size as f32 / tall;
        let at = |i: u32| {
            let p = r * Vec3::from(verts[i as usize].pos);
            Vec3::new(cell.0 as f32 + size as f32 * 0.5 + p.x * s, cell.1 as f32 + size as f32 * 0.93 - p.y * s, p.z * s)
        };
        // the ground
        let gy = cell.1 + (size as f32 * 0.93) as usize;
        for x in cell.0..cell.0 + size {
            self.px[gy * self.w + x] = [120, 60, 40];
        }
        for t in tris.chunks_exact(3) {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            let n = (b - a).cross(c - a);
            let n = n.normalize_or_zero();
            let light = (n.dot(Vec3::new(-0.4, -0.7, 0.6)).abs() * 0.75 + 0.25).min(1.0);
            let v = &verts[t[0] as usize];
            let col = [v.color & 255, v.color >> 8 & 255, v.color >> 16 & 255].map(|c| ((c as f32 / 255.0).powf(0.6) * 0.75 + 0.25) * light * 255.0);
            let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
            if area.abs() < 1e-6 {
                continue;
            }
            let lo = a.min(b).min(c);
            let hi = a.max(b).max(c);
            for y in (lo.y.floor().max(cell.1 as f32) as usize)..=(hi.y.ceil().min((cell.1 + size - 1) as f32).max(0.0) as usize) {
                for x in (lo.x.floor().max(cell.0 as f32) as usize)..=(hi.x.ceil().min((cell.0 + size - 1) as f32).max(0.0) as usize) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) / area;
                    let w1 = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                        continue;
                    }
                    let z = a.z * w0 + b.z * w1 + c.z * w2;
                    let i = y * self.w + x;
                    if z > self.z[i] {
                        self.z[i] = z;
                        self.px[i] = col.map(|c| c as u8);
                    }
                }
            }
        }
    }
}

/// Contact sheets for looking at: `CLIPS=walk,run PEOPLE=adult,elder VIEW=60 COLS=8 SIZE=200 SHEET=/tmp/sheet.png
/// cargo test --release --bin autbot contact_sheet -- --ignored`
#[test]
#[ignore]
fn contact_sheet() {
    let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
    let clips: Vec<String> = env("CLIPS", "idle,walk,run").split(',').map(String::from).collect();
    let who = env("PEOPLE", "adult");
    let (cols, size): (usize, usize) = (env("COLS", "8").parse().unwrap(), env("SIZE", "200").parse().unwrap());
    let yaw = env("VIEW", "90").parse::<f32>().unwrap().to_radians();
    let mut people: Vec<_> = people().into_iter().filter(|p| who.split(',').any(|w| w == p.0)).collect();
    people.extend(as_they_come(&who));
    let rows = clips.len() * people.len();
    let mut sh = Sheet { w: cols * size, h: rows * size, px: vec![[205, 210, 215]; cols * size * rows * size], z: vec![f32::MIN; cols * size * rows * size] };
    let mut verts = vec![];
    for (r, (c, p)) in clips.iter().flat_map(|c| people.iter().map(move |p| (c, p))).enumerate() {
        let m = p.1;
        let i = m.clip(c).unwrap_or_else(|| panic!("no clip {c}"));
        let d = m.clips[i].duration;
        println!("row {r}: {c} {} {d:.2} s {:.2} m/s", p.0, m.clips[i].speed);
        for k in 0..cols {
            m.skin(&m.pose(Some(i), d * k as f32 / cols as f32), &mut verts);
            sh.draw(&m.rest.indices, &verts, (k * size, r * size), size, yaw, 2.05);
        }
    }
    let raw: Vec<u8> = sh.px.iter().flatten().copied().collect();
    image::save_buffer(env("SHEET", "/tmp/sheet.png"), &raw, sh.w as u32, sh.h as u32, image::ExtendedColorType::Rgb8).unwrap();
}

/// World places of the heel, ball and toe tip of each foot over a clip.
fn soles(m: &Model, p: &Person, clip: usize, t: f32) -> [[Vec3; 3]; 2] {
    let ix = &lib().ix;
    let w = m.skeleton().world(&m.pose(Some(clip), t));
    [0, 1].map(|s| {
        let (f, b) = (w[p.nodes[ix.foot[s]]], w[p.nodes[ix.ball[s]]]);
        p.sole(s, f.r, b.r).map(|o| f.t + o)
    })
}

fn person(m: &Model) -> Arc<Person> {
    m.clips.iter().find_map(|c| c.lazy_person()).unwrap()
}

#[test]
fn planted_feet_do_not_slide_and_stay_on_the_ground() {
    let mut bad = vec![];
    for (who, m) in people() {
        let p = person(m);
        for s in SPECS.iter().filter(|s| s.legs == Legs::Gait && !matches!(s.name, "zombie_walk" | "push")) {
            let i = m.clip(s.name).unwrap();
            let (d, v) = (m.clips[i].duration, m.clips[i].speed);
            assert!(v > 0.05 && v < 12.0, "{who} {}: {v} m/s", s.name);
            let go = Quat::from_rotation_y(-s.dir.to_radians()) * Vec3::Z * v;
            let n = 96;
            let dt = d / n as f32;
            // (`worst` is the frame a foot lands or lifts in, when the toe may skim along at walking speed; the average is
            // what one sees)
            let (mut worst, mut sum, mut low, mut planted) = (0.0f32, 0.0f32, 0.0f32, 0);
            for k in 0..n {
                let (a, b) = (soles(m, &p, i, k as f32 * dt), soles(m, &p, i, (k + 1) as f32 * dt));
                for f in 0..2 {
                    let j = (0..3).min_by(|x, y| a[f][*x].y.total_cmp(&a[f][*y].y)).unwrap();
                    low = low.min(a[f][j].y);
                    if a[f][j].y < 0.002 * p.k && b[f][j].y < 0.002 * p.k {
                        planted += 1;
                        let v = ((b[f][j] - a[f][j]) / dt + go).with_y(0.0).length();
                        if std::env::var("TRACE").is_ok_and(|t| t == s.name) && v > 0.1 {
                            println!("  {f} {k}/96 point {j}: {:.0} cm/s, heights {:?}", v * 100.0, a[f].map(|q| (q.y * 1000.0) as i32));
                        }
                        worst = worst.max(v);
                        sum += v;
                    }
                }
            }
            let mean = sum / planted.max(1) as f32;
            println!("{who:6} {:16} {v:5.2} m/s {d:.2} s: slide {:.1} cm/s, planted {:.0}%, lowest {:.1} mm", s.name, mean * 100.0, planted as f32 / n as f32 / 2.0 * 100.0, low * 1000.0);
            if low < -0.02 || mean > 0.045 + 0.015 * v || worst > 1.6f32.max(1.2 * v.min(2.0)) || planted == 0 {
                bad.push(format!("{who} {}: slide {:.1} cm/s ({:.1} at worst), sinks {:.1} cm, planted {planted}", s.name, mean * 100.0, worst * 100.0, low * -100.0));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// Walking on level ground at the clip's own speed, foot planting (ik.rs) has next to nothing to correct.
#[test]
fn foot_planting_agrees_with_the_clips() {
    let (_, m) = people().remove(0);
    let rig = crate::ik::Rig::new(m.skeleton(), crate::skeleton::detect(&m.skeleton()));
    let ground = |_x: f32, _z: f32, _top: f32| Some((0.0, Vec3::Y));
    let hips = rig.map.get("hips").unwrap();
    let mut bad = false;
    for c in ["idle", "walk_slow", "walk", "walk_fast", "jog", "run", "sprint", "walk_left", "walk_back"] {
        let i = m.clip(c).unwrap();
        let (d, v) = (m.clips[i].duration, m.clips[i].speed);
        let dir = SPECS.iter().find(|s| s.name == c).unwrap().dir;
        let go = Quat::from_rotation_y(-dir.to_radians()) * Vec3::Z * v;
        let mut st = crate::ik::EntIk::default();
        let (mut drop, mut sum) = (0.0f32, 0.0);
        for k in 0..240 {
            let t = k as f32 / 60.0;
            let place = Xf { t: go * t, r: Quat::IDENTITY, s: 1.0 };
            let mut pose = m.pose(Some(i), t % d);
            let mut w = rig.skel.world(&pose);
            let before = w[hips].t.y;
            crate::ik::plant_feet(&rig, &mut st, &mut pose, &mut w, place, &ground, 1.0 / 60.0);
            drop = drop.min(w[hips].t.y - before);
            sum += (w[hips].t.y - before) / 240.0;
        }
        println!("{c}: the hips are lowered by {:.1} cm at most, {:.2} on average", -drop * 100.0, -sum * 100.0);
        bad |= drop < -0.035 || sum < -0.012;
    }
    assert!(!bad);
}

#[test]
fn every_clip_is_there_finite_and_closes() {
    const CONTRACT: &str = "idle idle_hip idle_clasp idle_back idle_fold_arms idle_talk idle_phone idle_rail idle_no yes walk walk_formal walk_carry run sprint crouch_idle crouch_walk jump fall land swim swim_idle \
        sit_enter sit_idle sit_talk sit_exit drive interact pickup consume fix_kneel dance death hit_chest hit_head knockback get_up roll climb_up push punch_jab punch_cross \
        aim pistol_idle pistol_shoot pistol_reload throw walk_back walk_left walk_right run_back run_left run_right turn_left turn_right walk_slow walk_fast jog";
    for (who, m) in people() {
        for c in CONTRACT.split_whitespace() {
            assert!(m.clip(c).is_some(), "{who} has no {c}");
        }
        let mut bytes = 0;
        for (i, c) in m.clips.iter().enumerate() {
            let s = SPECS.iter().find(|s| s.name == c.name).unwrap();
            for k in 0..=24 {
                let pose = m.pose(Some(i), c.duration * k as f32 / 24.0);
                assert!(pose.iter().all(|t| t.r.is_finite() && t.t.is_finite() && t.t.length() < 3.0), "{who} {} at {k}/24", c.name);
            }
            if source(s).looping && s.trim.is_none() {
                let (a, b) = (m.pose(Some(i), 0.0), m.pose(Some(i), c.duration));
                for (x, y) in a.iter().zip(&b) {
                    assert!(x.r.angle_between(y.r) < 0.01 && (x.t - y.t).length() < 1e-3, "{who} {} does not close", c.name);
                }
            }
            bytes += c.lazy_bytes();
        }
        println!("{who}: {} clips, {} KB when all are in use", m.clips.len(), bytes / 1024);
        assert!(bytes < 6_000_000);
    }
}

/// Somebody who stands or walks holds the trunk and the head up, lets the arms hang near the body (no two alike) with
/// curled fingers, stands on nearly straight legs, and lands on the heel.
#[test]
fn people_stand_and_walk_upright() {
    let ix = &lib().ix;
    for (who, m) in people() {
        let p = person(m);
        // (an old back is bent, and carries the head low)
        let old = if who == "elder" { 26.0 } else { 0.0 };
        for c in ["idle", "idle_talk", "idle_shift", "walk", "walk_slow", "walk_fast"] {
            let i = m.clip(c).unwrap();
            for k in 0..12 {
                let w = m.skeleton().world(&m.pose(Some(i), m.clips[i].duration * k as f32 / 12.0));
                let lean = |b: usize| (w[p.nodes[b]].r * Vec3::Y).z.asin().to_degrees();
                assert!(lean(ix.spine[2]) < 9.0 + old && lean(ix.head).abs() < 9.0 + old, "{who} {c} {k}/12: chest {:.0}, head {:.0} degrees ahead", lean(ix.spine[2]), lean(ix.head));
                if !c.starts_with("idle") {
                    continue;
                }
                for s in 0..2 {
                    let at = |b: usize| w[p.nodes[b]].t;
                    let (thigh, shin) = ((at(ix.calf[s]) - at(ix.thigh[s])).normalize(), (at(ix.foot[s]) - at(ix.calf[s])).normalize());
                    let bend = thigh.angle_between(shin).to_degrees();
                    assert!(bend < 24.0 + old * 0.5, "{who} {c} {k}/12: a knee bent by {bend:.0} degrees");
                }
            }
        }
        // arms at the sides
        let w = m.skeleton().world(&m.pose(m.clip("idle"), 1.0));
        let at = |b: usize| w[p.nodes[b]].t;
        let arms = [0, 1].map(|s| (at(ix.hand[s]) - at(ix.upper[s])).normalize());
        for (s, a) in arms.iter().enumerate().filter(|(s, _)| !p.style.keeps.holds(&p.style, *s)) {
            let out = a.x * if s == 0 { 1.0 } else { -1.0 };
            assert!(a.y < -0.9 && out.abs() < 0.3 && a.z.abs() < 0.35, "{who}: arm {s} hangs {a}");
        }
        // (one mirrored onto the other: how far forward they hang may well be the same)
        assert!((arms[0] - arms[1] * Vec3::new(-1.0, 1.0, 1.0)).length() > 2e-3, "{who}: both arms alike");
        // the fingers are neither flat nor a fist
        let curl = |s: usize| {
            let last = ix.fingers[s].iter().find(|f| f.1 == 2 && f.2 == 2).unwrap().0;
            w[p.nodes[ix.hand[s]]].r.angle_between(w[p.nodes[last]].r).to_degrees()
        };
        let c = [curl(0), curl(1)];
        // (but for a hand in a pocket, which lies flat in it)
        let pocket = |s: usize| matches!(p.style.keeps, Hold::Pocket | Hold::Pockets) && p.style.keeps.holds(&p.style, s);
        assert!((0..2).all(|s| pocket(s) && (0.0..110.0).contains(&c[s]) || (22.0..110.0).contains(&c[s])) && (c[0] - c[1]).abs() > 0.5, "{who}: fingers curled by {c:?}");
        // the heel comes down first: just before the left foot is planted its toes point up
        let i = m.clip("walk").unwrap();
        let up = (0..48).map(|k| (m.skeleton().world(&m.pose(Some(i), m.clips[i].duration * k as f32 / 48.0))[p.nodes[ix.foot[0]]].r * Vec3::Z).y.asin().to_degrees()).fold((0.0f32, 0.0f32), |a, x| (a.0.max(x), a.1.min(x)));
        assert!(up.0 > 6.0 && up.1 < -18.0, "{who}: the foot turns from {:.0} to {:.0} degrees in a step", up.1, up.0);
    }
}

#[test]
fn hands_stay_out_of_the_body() {
    let ix = &lib().ix;
    for (who, m) in people() {
        let p = person(m);
        for c in ["idle", "walk", "run"] {
            let i = m.clip(c).unwrap();
            for k in 0..16 {
                let w = m.skeleton().world(&m.pose(Some(i), m.clips[i].duration * k as f32 / 16.0));
                let pel = w[p.nodes[ix.pelvis]];
                let yaw = Quat::from_rotation_y(yaw_of(pel.r));
                for s in 0..2 {
                    // (a hand in a pocket is where it should be)
                    if c == "idle" && matches!(p.style.keeps, Hold::Pocket | Hold::Pockets) && p.style.keeps.holds(&p.style, s) {
                        continue;
                    }
                    let q = yaw.inverse() * (w[p.nodes[ix.hand[s]]].t - pel.t);
                    let sl = p.slice(q.y + p.rest[ix.pelvis].y);
                    let z = p.rest[ix.pelvis].z;
                    let (cz, bz) = ((sl.z0 + sl.z1) * 0.5 - z, (sl.z1 - sl.z0) * 0.5);
                    let e = ((q.x / sl.half_x).powi(2) + ((q.z - cz) / bz).powi(2)).sqrt();
                    assert!(e > 1.0, "{who} {c} {k}/16: a wrist is inside the body ({e:.2})");
                }
            }
        }
    }
}

/// Who holds an elbow or clasps their hands does it before their belly, however round it is, the whole arm.
#[test]
fn arms_lie_before_the_belly() {
    let ix = &lib().ix;
    let mut worst = vec![];
    for sex in [0, 1] {
        for weight in [0.3, 0.6, 0.8, 1.0] {
            let m = model_of(grips(sex as f32, weight));
            let p = person(m);
            for (c, hold) in [("idle", Hold::Grip), ("idle_clasp", Hold::Clasp)] {
                let i = m.clip(c).unwrap();
                let mut deep = 0.0f32;
                for k in 0..8 {
                    let w = m.skeleton().world(&m.pose(Some(i), m.clips[i].duration * k as f32 / 8.0));
                    let pel = w[p.nodes[ix.pelvis]];
                    let yaw = Quat::from_rotation_y(yaw_of(pel.r));
                    for s in (0..2).filter(|&s| hold.holds(&p.style, s)) {
                        let q = [ix.upper[s], ix.lower[s], ix.hand[s]].map(|b| yaw.inverse() * (w[p.nodes[b]].t - pel.t));
                        deep = deep.max(p.arm_buried(q[0], q[1], q[2]));
                    }
                }
                worst.push((sex, weight, c, (deep * 1000.0).round()));
            }
        }
    }
    println!("{worst:?}");
    assert!(worst.iter().all(|x| x.3 <= 30.0), "an arm lies in the body (mm): {worst:?}");
}

/// Of many people some keep a hand in a pocket, some clasp their hands, most let them hang; nobody has pockets in a dress.
#[test]
fn people_stand_about_in_their_own_ways() {
    let way = |seed: u64, wear: &str| Style::of(&json!({"seed": seed, "sex": (seed % 2) as f32, "age": 35, "clothing": [{"garment": wear}]})).keeps;
    let n = |f: &dyn Fn(Hold) -> bool, wear: &str| (0..400).filter(|&s| f(way(s, wear))).count();
    let pocket = |h: Hold| matches!(h, Hold::Pocket | Hold::Pockets);
    assert!((80..200).contains(&n(&pocket, "jeans")), "{}", n(&pocket, "jeans"));
    assert!((120..280).contains(&n(&|h| h == Hold::None, "jeans")));
    assert_eq!(n(&pocket, "dress"), 0);
    // and all of them stand on the spot they are given: no foot further than 0.3 m from it
    for (who, m) in people() {
        let p = person(m);
        for c in ["idle", "idle_shift", "idle_hip", "idle_talk"] {
            let i = m.clip(c).unwrap();
            for foot in soles(m, &p, i, 1.0) {
                assert!(foot[1].with_y(0.0).length() < 0.3, "{who} {c}: a foot at {}", foot[1]);
            }
        }
    }
}

#[test]
fn people_differ_as_people_do() {
    let v = |who: &str, c: &str| {
        let m = people().into_iter().find(|p| p.0 == who).unwrap().1;
        let c = &m.clips[m.clip(c).unwrap()];
        (c.speed, c.duration)
    };
    // an old woman walks slower than a man of thirty, a child steps quicker
    assert!(v("elder", "walk").0 < v("adult", "walk").0 * 0.85);
    assert!(v("child", "walk").1 < v("adult", "walk").1 * 0.95);
    assert!((1.0..1.6).contains(&v("adult", "walk").0), "{:?}", v("adult", "walk"));
    // and the same person always the same way
    let a = Style::of(&json!({"seed": 9, "age": 70}));
    assert_eq!(a, Style::of(&json!({"seed": 9, "age": 70})));
    assert_ne!(a.quirk, Style::of(&json!({"seed": 10, "age": 70})).quirk);
}

#[test]
#[ignore]
fn baking_time() {
    let (_, m) = people().remove(0);
    let p = person(m);
    for _ in 0..2 {
        let t = std::time::Instant::now();
        let mut worst = (0.0f32, "");
        for s in SPECS {
            let t = std::time::Instant::now();
            std::hint::black_box(pack(&p, &bake(&p, s)));
            let ms = t.elapsed().as_secs_f32() * 1000.0;
            if ms > worst.0 {
                worst = (ms, s.name);
            }
        }
        println!("{} clips in {:.1} ms, longest {:.2} ms ({})", SPECS.len(), t.elapsed().as_secs_f32() * 1000.0, worst.0, worst.1);
    }
    let t = std::time::Instant::now();
    let mut pose = m.rest_pose().to_vec();
    let i = m.clip("walk").unwrap();
    for k in 0..10000 {
        m.sample_into(i, k as f32 * 1e-4, &mut pose);
    }
    println!("sampling a pose: {:.2} us", t.elapsed().as_secs_f32() * 100.0);
}

/// `create_character {out}`: the copy holds the core clips as ordinary animations, which play as the library's do.
#[test]
fn an_exported_file_carries_the_core_clips() {
    let dir = std::env::temp_dir().join(format!("autbot_export_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (from, to) = (dir.join("a.glb"), dir.join("b.glb"));
    let r = crate::charstudio::human::profile::resolve(&json!({"seed": 5, "detail": "crowd"})).unwrap();
    std::fs::write(&from, crate::charstudio::human::glb::write(&crate::charstudio::human::generate(&r))).unwrap();
    export(from.to_str().unwrap(), to.to_str().unwrap()).unwrap();
    let (doc, buffers, _) = gltf::import(&to).unwrap();
    let names: Vec<String> = doc.animations().map(|a| a.name().unwrap_or("").to_string()).collect();
    for c in CORE {
        assert!(names.iter().any(|n| n == c), "no {c} in {names:?}");
    }
    // the walk's left thigh against the library's
    let m = crate::anim::load(from.to_str().unwrap()).unwrap();
    let walk = doc.animations().find(|a| a.name() == Some("walk")).unwrap();
    let thigh = m.names.iter().position(|n| n == "thigh_l").unwrap();
    let ch = walk.channels().find(|c| c.target().node().index() == thigh).unwrap();
    let reader = ch.reader(|b| Some(&buffers[b.index()]));
    let times: Vec<f32> = reader.read_inputs().unwrap().collect();
    let Some(gltf::animation::util::ReadOutputs::Rotations(q)) = reader.read_outputs() else { panic!("no rotations") };
    for (t, q) in times.iter().zip(q.into_f32()).step_by(5) {
        let want = m.pose(m.clip("walk"), *t)[thigh].r;
        assert!(want.angle_between(Quat::from_array(q)) < 0.01, "at {t}");
    }
    println!("{} KB without clips, {} KB with", std::fs::metadata(&from).unwrap().len() / 1024, std::fs::metadata(&to).unwrap().len() / 1024);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A corner a hair below the top of the trunk divides to the slice count itself: whoever had one got no clips at all and
/// stood with the arms held out (seed 15 at full detail, the man in the red hoodie of tools/realism's `people_noon`).
#[test]
fn a_corner_at_the_top_of_the_trunk_is_in_the_last_slice() {
    let mut over = 0;
    for i in 0..4000 {
        let top = 0.6 + i as f32 * 0.0003;
        let slice_h = top / SLICES as f32;
        let y = top.next_down();
        over += ((y / slice_h) as usize >= SLICES) as u32;
        assert_eq!(slice_at(y, slice_h), SLICES - 1, "{top}");
        assert_eq!(slice_at(0.0, slice_h), 0);
    }
    assert!(over > 0, "no height tried here shows the fault");
    assert!(model_of(json!({"seed": 15, "detail": "hero"})).clips.len() > 80);
}

/// Cloth before the groin passes from the trunk to each leg by degrees: a kimono had a ragged V-shaped step below its sash.
/// So does the back of a suit from one leg to the other: half of its hem hung under the other half.
#[test]
fn a_robe_has_no_step_below_the_belt() {
    for (kind, region, year, side) in [("kimono", "east_asia", 1300, 1.0f32), ("robe", "middle_east", 1300, 1.0), ("suit", "europe", 2020, -1.0)] {
        let profile = json!({"seed": 18007, "sex": "male", "age": 52, "year": year, "region": region, "detail": "standard", "clothing": [{"garment": kind}, "shoes"]});
        let c = super::super::generate(&super::super::profile::resolve(&profile).unwrap());
        let p = c.pieces.iter().find(|p| p.name == kind).unwrap();
        let (top, front) = (c.body.at("pelvis").y, c.body.at("pelvis").z);
        // how much of one corner's hold on the bones its neighbour does not share
        let differ = |a: usize, b: usize| {
            let (a, b) = (p.weights[a].top4(), p.weights[b].top4());
            1.0 - (0..4).map(|i| (0..4).filter(|&j| b.0[j] == a.0[i]).map(|j| a.1[i].min(b.1[j])).sum::<f32>()).sum::<f32>()
        };
        let mut worst = 0.0f32;
        for t in &p.tris {
            let t = t.map(|i| i as usize);
            if t.iter().all(|&i| (top - 0.22..top).contains(&p.pos[i].y) && p.pos[i].x.abs() < 0.12 && (p.pos[i].z - front) * side > 0.0) {
                worst = (0..3).map(|k| differ(t[k], t[(k + 1) % 3])).fold(worst, f32::max);
            }
        }
        println!("{kind}: {worst:.2}");
        assert!(worst > 0.0 && worst < 0.30, "neighbours in the middle of a {kind} share only {:.0} % of their bones", 100.0 * (1.0 - worst));
    }
}

/// A shoe turns with the foot in it, and who walks in a robe keeps the heels under it, seen from behind.
#[test]
fn heels_stay_under_a_robe() {
    use crate::cloth::sim;
    for (sex, age) in [("male", 52), ("female", 33)] {
        let profile = json!({"seed": 18007 + age, "sex": sex, "age": age, "year": 1300, "region": "middle_east", "detail": "crowd", "clothing": [{"garment": "robe"}, "shoes", "belt"]});
        let c = super::super::generate(&super::super::profile::resolve(&profile).unwrap());
        let foot = c.body.bone("foot_l");
        let shoes = c.pieces.iter().find(|p| p.name == "shoes").unwrap();
        let low = shoes.pos.iter().zip(&shoes.weights).filter(|(p, _)| p.x > 0.0 && p.y < 0.03 && p.z < c.body.at("foot_l").z);
        let (n, w) = low.fold((0.0, 0.0), |a, (_, w)| { let (b, k) = w.top4(); (a.0 + 1.0, a.1 + (0..4).filter(|&i| b[i] as usize == foot).map(|i| k[i]).sum::<f32>()) });
        assert!(n > 10.0 && w / n > 0.9, "the heel of a shoe goes {:.0} % by the foot", 100.0 * w / n);

        let path = std::env::temp_dir().join(format!("autbot_robe_{sex}_{}.glb", std::process::id())).to_string_lossy().into_owned();
        std::fs::write(&path, super::super::glb::write(&c)).unwrap();
        let m = &crate::anim::load(&path).unwrap();
        let cm = crate::cloth::build(&path, m, &Value::Null, &mut vec![]).unwrap();
        let _ = std::fs::remove_file(&path);
        let mut rest = vec![];
        m.skin(&m.pose(None, 0.0), &mut rest);
        let y0 = |v: usize| rest[v].pos[1];
        let simulated = |v: usize| cm.map[v][0] != u32::MAX;
        let feet: Vec<usize> = (0..rest.len()).filter(|&v| !simulated(v) && y0(v) < 0.45 && rest[v].pos[0].abs() < 0.3).collect();
        // (the outside of the robe, not the turned-in hem nor the inside, which is the same cloth once more)
        let mut known = std::collections::HashSet::new();
        let robe: Vec<[usize; 3]> = m.rest.indices.chunks(3).map(|t| [t[0] as usize, t[1] as usize, t[2] as usize]).filter(|t| {
            let mut at = t.map(|v| rest[v].pos.map(f32::to_bits));
            at.sort_unstable();
            known.insert(at)
        }).filter(|t| {
            let q = t.map(|v| Vec3::from(rest[v].pos));
            t.iter().all(|&v| simulated(v) && y0(v) < 0.8) && (q[1] - q[0]).cross(q[2] - q[0]).dot((q[0] + q[1] + q[2]).with_y(0.0)) > 0.0
        }).collect();
        let i = m.clip("walk").unwrap();
        let (d, speed) = (m.clips[i].duration, m.clips[i].speed);
        for fps in [60.0f32, 30.0] {
            let mut st = sim::State::new(&cm);
            let (mut pal, mut off, mut verts) = (vec![], vec![], vec![]);
            let (mut worst, mut all) = (0.0f32, 0);
            for k in 0..(d * 4.0 * fps) as usize {
                let pose = m.pose(Some(i), (k as f32 / fps) % d);
                m.palette(&pose, &mut pal);
                // (the walk goes forward and the cloth lags, as in cloth::run)
                sim::shift(&mut st, |x| x - Vec3::Z * speed / fps * 0.75);
                sim::step(&cm, &mut st, &pal, &sim::Params::default(), 1.0 / fps);
                if (k as f32) < d * 2.0 * fps || k % 3 != 0 {
                    continue;
                }
                sim::offsets(&cm, &st, 1.0, &mut off);
                m.skin(&pose, &mut verts);
                let at: Vec<Vec3> = verts.iter().zip(&cm.map).map(|(v, mp)| Vec3::from(v.pos) + sim::vertex_offset(*mp, &off).map_or(Vec3::ZERO, |o| o.0)).collect();
                let hem = robe.iter().flatten().map(|&v| at[v].y).fold(f32::MAX, f32::min);
                for p in feet.iter().map(|&v| at[v]).filter(|p| p.y > hem + 0.06) {
                    // the sheets of cloth on the line through the point from back to front
                    let (mut back, mut sheets) = (f32::MAX, 0);
                    for t in &robe {
                        let q = t.map(|v| at[v]);
                        let side = |a: Vec3, b: Vec3| (b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x);
                        let w = [side(q[1], q[2]), side(q[2], q[0]), side(q[0], q[1])];
                        let sum = w[0] + w[1] + w[2];
                        if sum.abs() > 1e-9 && w.iter().all(|x| x * sum >= 0.0) {
                            back = back.min((q[0].z * w[0] + q[1].z * w[1] + q[2].z * w[2]) / sum);
                            sheets += 1;
                        }
                    }
                    // (one sheet alone: it is seen under a hem that is higher on its side)
                    if sheets > 1 {
                        all += 1;
                        worst = worst.max(back - p.z);
                    }
                }
            }
            println!("{sex}, {fps} a second: {:.0} mm, {all} places", worst * 1000.0);
            assert!(all > 500, "only {all} places looked at");
            assert!(worst < 0.012, "{sex}, {fps} a second: a heel stands {:.0} mm out through the back of the robe", worst * 1000.0);
        }
    }
}

/// Bare arms: the forearm does not turn at the elbow, whose skin would be wrung, and no wrist is turned further than one can.
#[test]
fn no_elbow_is_wrung() {
    let ix = &lib().ix;
    let mut bad = vec![];
    let many: Vec<String> = (0..24).map(|s| format!("s{s}")).collect();
    let (mut all, mut some) = (people(), as_they_come(&many.join(",")));
    all.append(&mut some);
    for (who, m) in all {
        let p = person(m);
        for c in ["idle", "idle_talk", "idle_phone", "idle_shift", "idle_clasp", "idle_back", "idle_hip", "walk", "walk_carry"] {
            let i = m.clip(c).unwrap();
            for k in 0..8 {
                let w = m.skeleton().world(&m.pose(Some(i), m.clips[i].duration * k as f32 / 8.0));
                for s in 0..2 {
                    let at = |b: usize| w[p.nodes[b]].r;
                    let axis = (p.rest[ix.hand[s]] - p.rest[ix.lower[s]]).normalize();
                    let (elbow, wrist) = (turn_about(at(ix.upper[s]).inverse() * at(ix.lower[s]), axis), turn_about(at(ix.lower[s]).inverse() * at(ix.hand[s]), axis));
                    if elbow.abs() > ELBOW_TURN + 0.02 || wrist.abs() > 2.0 {
                        bad.push(format!("{who} {c} {k}/8 side {s}: elbow {:.0}, wrist {:.0} degrees", elbow.to_degrees(), wrist.to_degrees()));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{} {:#?}", bad.len(), bad.iter().step_by(bad.len() / 60 + 1).collect::<Vec<_>>());
}
