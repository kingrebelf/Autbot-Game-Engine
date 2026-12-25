use super::act::*;
use crate::anim::{Model, Trs};
use crate::charstudio::human::clips::{Style, tests::adult};
use glam::{Quat, Vec3};

fn rig(m: &Model) -> Rig {
    super::rig_of(m).expect("a generated person has every bone")
}
fn style() -> Style {
    Style::of(&serde_json::json!({"seed": 5, "age": 30}))
}
/// The model-frame turn of the head and where the left eye points.
fn looks(m: &Model, pose: &[Trs]) -> (Vec3, Vec3) {
    let turn = |name: &str| {
        let mut at = m.names.iter().position(|n| n == name);
        let mut q = Quat::IDENTITY;
        while let Some(n) = at {
            q = pose[n].r * q;
            at = m.parent(n);
        }
        q * Vec3::Z
    };
    (turn("head"), turn("eye_l"))
}
/// Run somebody for `s` seconds at 60 a second.
fn run(m: &Model, r: &Rig, seed: u64, s: f32, a: &Around, d: &Doing, life: &mut Life, mut see: impl FnMut(f64, &[Trs], &Face)) {
    let t0 = 50.0;
    for k in 0..(s * 60.0) as i32 {
        let t = t0 + k as f64 / 60.0;
        let mut pose = m.rest_pose().to_vec();
        let f = act(r, seed, t, a, d, 1.0, life, &mut pose);
        assert!(pose.iter().all(|p| p.r.is_finite() && p.t.is_finite()) && f.iter().all(|w| (0.0..=1.0).contains(w)));
        see(t, &pose, &f);
    }
}

#[test]
fn blinks_come_every_few_seconds_and_are_quick() {
    let (mut gaps, mut long, mut double) = (vec![], vec![], 0);
    for seed in 0..40u64 {
        let (mut last, mut from) = (None::<f64>, None::<f64>);
        for k in 0..60 * 200 {
            let t = k as f64 / 200.0;
            let shut = blink(seed * 7919, t, 1.0) > 0.02;
            match (shut, from) {
                (true, None) => {
                    if let Some(l) = last {
                        if t - l < 0.8 { double += 1 } else { gaps.push(t - l) }
                    }
                    from = Some(t);
                }
                (false, Some(f)) => {
                    // (not the one the first moment is in the middle of)
                    if f > 0.0 {
                        long.push(t - f);
                    }
                    (last, from) = (Some(f), None);
                }
                _ => {}
            }
        }
    }
    assert!(gaps.iter().all(|g| (1.6..6.6).contains(g)), "{:?}", gaps.iter().fold((9.0f64, 0.0f64), |a, g| (a.0.min(*g), a.1.max(*g))));
    let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
    assert!((3.2..4.8).contains(&mean), "{mean}");
    assert!(long.iter().all(|l| (0.12..0.36).contains(l)), "{long:?}");
    assert!(double > 20 && double < gaps.len() / 3, "{double} of {}", gaps.len());
    // it really shuts
    assert!((0..6000).any(|k| blink(3, k as f64 / 500.0, 1.0) > 0.99));
}

#[test]
fn the_same_person_does_the_same() {
    let m = adult();
    let r = rig(m);
    let film = |seed| {
        let mut out = vec![];
        run(m, &r, seed, 6.0, &Around::default(), &Doing { free: 1.0, talk: 1.0, ..Default::default() }, &mut Life::default(), |_, p, f| out.push((p[r_head(m)].r, *f)));
        out
    };
    assert!(film(4) == film(4));
    assert!(film(4) != film(5));
}
fn r_head(m: &Model) -> usize {
    m.names.iter().position(|n| n == "head").unwrap()
}

/// Somebody new to look at: the eyes are there well before the head, and the two together reach them.
#[test]
fn eyes_lead_the_head_and_reach_the_other() {
    let m = adult();
    let r = rig(m);
    let doing = Doing { free: 1.0, ..Default::default() };
    for side in [-1.0f32, 1.0] {
        let mut life = Life::default();
        let ahead = Around { must: Some(r.eyes_at_rest + Vec3::Z * 3.0), ..Default::default() };
        run(m, &r, 11, 3.0, &ahead, &doing, &mut life, |_, _, _| {});
        let to = Vec3::new(side * 1.6, 0.0, 1.6);
        let aside = Around { must: Some(r.eyes_at_rest + to), partner: None, ..Default::default() };
        // (`must` is one aim however it moves: another kind of aim for the leap)
        let aside = Around { must: None, partner: aside.must.map(|p| (p, 7)), ..aside };
        let mut film = vec![];
        // (long enough for a look away to be over; time goes on from the first run's)
        for k in 0..240 {
            let t = 53.0 + k as f64 / 60.0;
            let mut pose = m.rest_pose().to_vec();
            act(&r, 11, t, &aside, &Doing { listen: 1.0, ..doing }, 1.0, &mut life, &mut pose);
            let (h, e) = looks(m, &pose);
            film.push((h.x.atan2(h.z).to_degrees() * side, e.x.atan2(e.z).to_degrees() * side));
        }
        let eyes = film.iter().position(|f| f.1 > 25.0).expect("looks there");
        let head = film.iter().position(|f| f.0 > 15.0).expect("turns there");
        assert!(eyes + 3 < head, "eyes {eyes}, head {head}");
        let best = film.iter().map(|f| (f.1 - 45.0).abs()).fold(90.0, f32::min);
        assert!(best < 3.0, "{best} degrees off");
        // the eyes stay inside the lids
        assert!(film.iter().all(|f| (f.1 - f.0).abs() < 36.0));
    }
}

#[test]
fn lids_go_down_with_the_eyes() {
    let m = adult();
    let r = rig(m);
    let lids = |down: f32| {
        let mut all = vec![];
        let a = Around { must: Some(r.eyes_at_rest + Vec3::new(0.0, down, 1.0)), ..Default::default() };
        run(m, &r, 3, 8.0, &a, &Doing { free: 1.0, ..Default::default() }, &mut Life::default(), |_, _, f| all.push((f[0], f[1])));
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        all[all.len() / 2]
    };
    let (level, below, above) = (lids(0.0), lids(-0.6), lids(0.5));
    assert!(below.0 > level.0 + 0.12, "{level:?} {below:?}");
    assert!(above.1 > level.1 + 0.1, "{level:?} {above:?}");
}

#[test]
fn breath_is_deeper_after_a_run() {
    let m = adult();
    let r = rig(m);
    let c = m.names.iter().position(|n| n == "clavicle_l").unwrap();
    let mut life = Life::default();
    let mut range = |speed: f32| {
        let (mut lo, mut hi) = (9.0f32, -9.0f32);
        let t0 = if speed > 0.0 { 50.0 } else { 80.0 };
        let mut turns = 0;
        for k in 0..1800 {
            let mut pose = m.rest_pose().to_vec();
            act(&r, 1, t0 + k as f64 / 60.0, &Around::default(), &Doing { speed, free: 1.0, ..Default::default() }, 1.0, &mut life, &mut pose);
            let z = pose[c].r.to_euler(glam::EulerRot::YXZ).2;
            if k < 300 {
                (lo, hi) = (lo.min(z), hi.max(z));
            }
            turns += 1;
        }
        assert_eq!(turns, 1800);
        (hi - lo, life.effort)
    };
    let mut rested = Life::default();
    let (mut lo, mut hi) = (9.0f32, -9.0f32);
    run(m, &r, 1, 6.0, &Around::default(), &Doing { free: 1.0, ..Default::default() }, &mut rested, |_, p, _| {
        let z = p[c].r.to_euler(glam::EulerRot::YXZ).2;
        (lo, hi) = (lo.min(z), hi.max(z));
    });
    let (_, tired) = range(5.5);
    assert!(tired > 0.7, "{tired}");
    let (after, left) = range(0.0);
    assert!(after > (hi - lo) * 1.8 && hi - lo > 0.01, "{after} against {}", hi - lo);
    assert!(left < 0.3, "{left}");
}

#[test]
fn who_talks_moves_the_mouth_and_who_listens_nods() {
    let m = adult();
    let (s, t0) = (style(), 200.0);
    for seed in [1u64, 2, 3] {
        let (mut open, mut shut, mut said, mut nods) = (0, 0, [0.0f32; SHAPES.len()], 0);
        for k in 0..60 * 20 {
            let t = t0 + k as f64 / 60.0;
            let mut f = [0.0; SHAPES.len()];
            talk(seed, t, 1.0, &mut f);
            let jaw: f32 = f[19..].iter().sum();
            if jaw > 0.25 { open += 1 } else if jaw < 0.1 { shut += 1 }
            said.iter_mut().zip(f).for_each(|(a, b)| *a = a.max(b));
            let mut quiet = [0.0; SHAPES.len()];
            nods += (listen(seed, t, 1.0, &mut quiet).pitch > 0.05) as i32;
            assert!(quiet[10..].iter().all(|w| *w == 0.0), "listeners keep their mouths shut");
        }
        assert!(open > 300 && shut > 150, "open {open}, shut {shut} of 1200");
        // most of the sounds there are in twenty seconds
        assert!(said[10..].iter().filter(|w| **w > 0.3).count() >= 11, "{said:?}");
        assert!((20..500).contains(&nods), "{nods}");
    }
    // the shapes are all there in a generated person
    assert_eq!(rig(m).shapes.len(), SHAPES.len());
    // everybody has a face of their own
    let face = |seed| {
        let mut f = [0.0; SHAPES.len()];
        mood(seed, &s, 0.0, &mut f);
        f
    };
    assert!(face(1) != face(2));
}

#[test]
fn two_who_talk_take_turns() {
    let (mut first, mut changes, mut was) = (0, 0, None);
    for k in 0..6000 {
        let t = k as f64 / 10.0;
        let (a, b) = (has_the_word(12, 40, t), has_the_word(40, 12, t));
        assert!(a != b);
        first += a as i32;
        changes += (was.is_some() && was != Some(a)) as i32;
        was = Some(a);
    }
    assert!((1800..4200).contains(&first), "{first}");
    assert!((50..160).contains(&changes), "{changes}");
}

/// What is set by hand wins over the face's own life, and that over the clip.
#[test]
fn weights_set_by_hand_win() {
    let m = adult();
    let mut a = crate::anim::Anims::default();
    a.add(1, "somebody", crate::renderer::MeshRange { first_index: 0, index_count: 0, base_vertex: 0, radius: 1.0 });
    let smile = m.morph_names.iter().position(|n| n == "smile").unwrap();
    let blink = m.morph_names.iter().position(|n| n == "blink").unwrap();
    let face = [(smile, 0.4), (blink, 1.0)];
    let w = a.morph_with(1, m, &face);
    assert!((w[smile] - 0.4).abs() < 1e-6 && (w[blink] - 1.0).abs() < 1e-6);
    a.inst.get_mut(&1).unwrap().morph_set.push((blink, 0.0));
    let w = a.morph_with(1, m, &face);
    assert!(w[blink] == 0.0 && w[smile] > 0.3);
    assert!(a.morph(1, m).iter().all(|w| *w == 0.0));
}

/// Four hundred bodies in one crowd: what it takes (printed), and that it stays far from a frame's time.
#[test]
fn four_hundred_are_cheap() {
    let m = adult();
    let r = rig(m);
    let mut lives = vec![Life::default(); 400];
    let rest = m.rest_pose().to_vec();
    let mut best = f64::MAX;
    for k in 0..30 {
        let mut poses = vec![rest.clone(); 400];
        let t0 = std::time::Instant::now();
        for (i, (life, pose)) in lives.iter_mut().zip(&mut poses).enumerate() {
            let near = if i < 100 { 1.0 } else { 0.0 };
            let a = Around { partner: (i % 3 == 0).then_some((Vec3::new(0.3, 1.6, 1.0), 3)), ..Default::default() };
            act(&r, i as u64, 10.0 + k as f64 / 60.0, &a, &Doing { free: 1.0, talk: (i % 6 == 0) as u8 as f32, ..Default::default() }, near, life, pose);
        }
        best = best.min(t0.elapsed().as_secs_f64() * 1000.0);
    }
    println!("400 people living: {best:.3} ms");
    assert!(best < 4.0, "{best} ms");
}
