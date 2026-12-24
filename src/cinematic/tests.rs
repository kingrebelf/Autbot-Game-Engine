//! Tests of the sequencer and the voice director (no GPU, no sound device). `cargo test cinematic`.

use super::eval::*;
use super::phonemes::*;
use super::timeline::*;
use super::voice::*;
use super::*;

fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("autbot_cine_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn key(t: f32, p: [f32; 3], look: [f32; 3]) -> CamKey {
    CamKey { t, position: p, look_at: Some(look), ..Default::default() }
}

fn two_camera_seq() -> Sequence {
    let mut s = Sequence::new("t", 10.0, 24.0);
    s.cameras.push(CameraTrack { name: "a".into(), keys: vec![key(0.0, [0.0, 2.0, 0.0], [0.0, 2.0, -10.0]), key(4.0, [4.0, 3.0, 1.0], [0.0, 2.0, -10.0]), key(7.0, [6.0, 2.5, 5.0], [1.0, 1.0, -8.0]), key(10.0, [3.0, 2.0, 8.0], [0.0, 1.0, 0.0])], ..Default::default() });
    s.cameras.push(CameraTrack { name: "b".into(), keys: vec![key(0.0, [10.0, 2.0, 0.0], [0.0, 2.0, 0.0])], ..Default::default() });
    s.cuts = vec![Cut { t: 0.0, camera: "a".into(), ..Default::default() }, Cut { t: 5.0, camera: "b".into(), ..Default::default() }, Cut { t: 8.0, camera: "a".into(), ..Default::default() }];
    s
}

fn ruth() -> VoiceProfile {
    serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/voices/Ruth.json")).unwrap()).unwrap()
}

#[test]
fn cinematic_eval_is_deterministic() {
    let s = two_camera_seq();
    for t in [0.0, 1.3, 4.99, 5.0, 7.5, 10.0] {
        assert_eq!(eval(&s, t), eval(&s, t));
        assert_eq!(serde_json::to_string(&eval(&s, t)).unwrap(), serde_json::to_string(&eval(&s.clone(), t)).unwrap());
    }
}

#[test]
fn cinematic_camera_hits_keys_and_is_smooth() {
    let s = two_camera_seq();
    let c = &s.cameras[0];
    for k in &c.keys {
        let e = eval_camera(c, k.t, &|_| None, 0.0).unwrap();
        for i in 0..3 {
            assert!((e.position[i] - k.position[i]).abs() < 1e-4, "key at {} not hit: {:?} vs {:?}", k.t, e.position, k.position);
        }
    }
    // the spline is C1: velocity just before and just after an inner key agree, and no jumps anywhere
    let pos = |t: f32| eval_camera(c, t, &|_| None, 0.0).unwrap().position;
    for kt in [4.0f32, 7.0] {
        let h = 1e-3;
        let v1: Vec<f32> = (0..3).map(|i| (pos(kt)[i] - pos(kt - h)[i]) / h).collect();
        let v2: Vec<f32> = (0..3).map(|i| (pos(kt + h)[i] - pos(kt)[i]) / h).collect();
        for i in 0..3 {
            assert!((v1[i] - v2[i]).abs() < 0.05 * (1.0 + v1[i].abs()), "velocity jumps at {kt}: {v1:?} {v2:?}");
        }
    }
    let mut prev = pos(0.0);
    for i in 1..=1000 {
        let p = pos(i as f32 * 0.01);
        let d = ((p[0] - prev[0]).powi(2) + (p[1] - prev[1]).powi(2) + (p[2] - prev[2]).powi(2)).sqrt();
        assert!(d < 0.1, "jump of {d} m at {}", i as f32 * 0.01);
        prev = p;
    }
    // linear and ease_in_out also hit their keys; ease_in_out starts slowly
    for ease in [Easing::Linear, Easing::EaseInOut] {
        let mut c2 = c.clone();
        c2.ease = ease;
        let e = eval_camera(&c2, 4.0, &|_| None, 0.0).unwrap();
        assert!((e.position[0] - 4.0).abs() < 1e-5);
    }
    let mut c3 = c.clone();
    c3.ease = Easing::EaseInOut;
    let early = eval_camera(&c3, 0.2, &|_| None, 0.0).unwrap().position[0];
    assert!(early < 0.2 * 1.0 * 0.5, "ease_in_out should start slowly ({early})");
}

#[test]
fn cinematic_lens_fov_and_dof() {
    let h = hfov_deg(50.0, 36.0);
    assert!((h - 39.6).abs() < 0.05, "50 mm on 36 mm = {h}");
    assert!((hfov_deg(24.0, 36.0) - 73.7).abs() < 0.1);
    // vertical at 16:9: 50 mm full frame is about 22.9 degrees
    assert!((vfov_deg(h, 16.0 / 9.0) - 22.9).abs() < 0.2);
    let (near, far) = dof_limits(50.0, 2.8, 3.0);
    assert!(near < 3.0 && far > 3.0 && near > 2.5 && far < 3.6, "{near} {far}");
    let (_, far) = dof_limits(24.0, 16.0, 50.0);
    assert!(far.is_infinite(), "past the hyperfocal distance everything to infinity is sharp");
    // the evaluated camera reports them
    let s = two_camera_seq();
    let c = eval(&s, 1.0).camera.unwrap();
    assert!((c.hfov_deg - hfov_deg(35.0, 36.0)).abs() < 1e-3 && c.focus_distance > 0.0);
}

#[test]
fn cinematic_cut_track_boundaries() {
    let s = two_camera_seq();
    assert_eq!(eval(&s, 0.0).active_camera, "a");
    assert_eq!(eval(&s, 4.999).active_camera, "a");
    assert_eq!(eval(&s, 5.0).active_camera, "b");
    assert_eq!(eval(&s, 7.999).active_camera, "b");
    assert_eq!(eval(&s, 8.0).active_camera, "a");
    assert_eq!(eval(&s, 10.0).active_camera, "a");
    assert_eq!(eval(&s, 6.0).camera.unwrap().name, "b");
    // a fade to black: dark at the cut, clear well before and after
    let mut f = s.clone();
    f.cuts[1].transition = Transition::FadeToBlack;
    f.cuts[1].duration = 1.0;
    assert!(eval(&f, 4.0).fade < 0.01);
    assert!(eval(&f, 4.99).fade > 0.95);
    assert!(eval(&f, 5.0).fade > 0.95);
    assert!(eval(&f, 5.25).fade > 0.4 && eval(&f, 5.25).fade < 0.6);
    assert!(eval(&f, 6.0).fade < 0.01);
    // a dissolve moves between the cameras
    let mut d = s.clone();
    d.cuts[1].transition = Transition::Dissolve;
    d.cuts[1].duration = 1.0;
    let mid = eval(&d, 5.5);
    assert!(mid.transition.is_some());
    let x = mid.camera.unwrap().position[0];
    assert!(x > 5.0 && x < 10.0, "half way between the cameras: {x}");
    assert_eq!(eval(&d, 6.1).camera.unwrap().position[0], 10.0);
}

#[test]
fn cinematic_g2p_word_set() {
    let none = Default::default();
    let cases = [
        ("cat", "K AE1 T"),
        ("cake", "K EY1 K"),
        ("ship", "SH IH1 P"),
        ("phone", "F OW1 N"),
        ("thing", "TH IH1 NG"),
        ("bright", "B R AY1 T"),
        ("sheep", "SH IY1 P"),
        ("coat", "K OW1 T"),
        ("rain", "R EY1 N"),
        ("jump", "JH AH1 M P"),
        ("quick", "K W IH1 K"),
        ("city", "S IH1 T IY0"),
        ("knife", "N AY1 F"),
        ("sky", "S K AY1"),
        ("happy", "HH AE1 P IY0"),
        ("stone", "S T OW1 N"),
        ("fish", "F IH1 SH"),
        ("chair", "CH EY1 R"),
        ("played", "P L EY1 D"),
        ("wanted", "W AA1 N T IH0 D"),
        ("cats", "K AE1 T S"),
        ("dogs", "D AA1 G Z"),
        // the dictionary
        ("the", "DH AH0"),
        ("one", "W AH1 N"),
        ("lighthouse", "L AY1 T HH AW2 S"),
        ("don't", "D OW1 N T"),
        // numbers are read out
        ("42", "F AO1 R T IY0 T UW1"),
    ];
    for (w, want) in cases {
        let got = word_phonemes(w, &none).join(" ");
        assert_eq!(got, want, "{w}");
    }
    // the profile's pronunciations win
    let mut pron = std::collections::BTreeMap::new();
    pron.insert("june".to_string(), "JH UW1 UW0 N".to_string());
    assert_eq!(word_phonemes("June", &pron).join(" "), "JH UW1 UW0 N");
    assert_eq!(tokenize("Well... no, dear!").iter().map(|t| (t.word.as_str(), t.punct.as_str())).collect::<Vec<_>>(), vec![("Well", "..."), ("no", ","), ("dear", "!")]);
}

#[test]
fn cinematic_durations_scale_with_pace() {
    let text = "The storm will reach the point by nine, and every boat must be in.";
    let d = Direction::default();
    let mut p = VoiceProfile { name: "v".into(), ..Default::default() };
    p.pace_wpm = 120.0;
    let slow = plan("l", text, &p, &d, 0);
    p.pace_wpm = 240.0;
    let fast = plan("l", text, &p, &d, 0);
    let speech = |x: &Performance| x.phonemes.iter().filter(|q| q.word >= 0).map(|q| q.end - q.start).sum::<f32>();
    let r = speech(&slow) / speech(&fast);
    assert!((r - 2.0).abs() < 0.01, "speech time should halve at twice the pace: ratio {r}");
    assert!(slow.duration > fast.duration * 1.6);
    // about the asked pace: 14 words at 150 wpm is about 5.6 s (with pauses)
    p.pace_wpm = 150.0;
    let mid = plan("l", text, &p, &d, 0);
    assert!(mid.duration > 4.0 && mid.duration < 7.5, "{}", mid.duration);
    // words are in order and inside the line
    for w in mid.words.windows(2) {
        assert!(w[0].end <= w[1].start + 1e-5 && w[0].start < w[0].end);
    }
    // direction pace and a pause
    let slower = plan("l", text, &p, &Direction { pace: 0.5, ..Default::default() }, 0);
    assert!(slower.duration > mid.duration * 1.5);
    let paused = plan("l", text, &p, &Direction { pauses: vec![Pause { after_word: 2, seconds: 1.0 }], ..Default::default() }, 0);
    assert!((paused.duration - mid.duration - 1.0).abs() < 1e-3);
    // cut off after 4 words
    let cut = plan("l", text, &p, &Direction { interruption: Some(Interruption { cut_at_word: 4, overlap_previous: 0.0 }), ..Default::default() }, 0);
    assert_eq!(cut.words.len(), 4);
    assert!((cut.duration - cut.words[3].end).abs() < 1e-4, "cut off right after the last word");
}

#[test]
fn cinematic_emphasis_lengthens_and_raises() {
    let p = VoiceProfile { name: "v".into(), ..Default::default() };
    let text = "I said we leave tonight.";
    let plain = plan("l", text, &p, &Direction::default(), 0);
    let emph = plan("l", text, &p, &Direction { emphasis: vec!["leave".into()], ..Default::default() }, 0);
    let w = |x: &Performance| x.words.iter().find(|w| w.word == "leave").map(|w| w.end - w.start).unwrap();
    assert!(w(&emph) > w(&plain) * 1.2, "{} vs {}", w(&emph), w(&plain));
    let peak = |x: &Performance| x.phonemes.iter().filter(|q| q.word == 3).map(|q| q.f0).fold(0.0, f32::max);
    assert!(peak(&emph) > peak(&plain) * 1.1, "pitch accent: {} vs {}", peak(&emph), peak(&plain));
    // anger: higher, wider, louder and faster than neutral; sadness slower and lower
    let angry = plan("l", text, &p, &Direction { emotion: "angry".into(), intensity: 1.0, ..Default::default() }, 0);
    let sad = plan("l", text, &p, &Direction { emotion: "sad".into(), intensity: 1.0, ..Default::default() }, 0);
    assert!(angry.duration < plain.duration && sad.duration > plain.duration);
    assert!(angry.pitch_range().1 > plain.pitch_range().1 && sad.pitch_range().1 < plain.pitch_range().1);
    // a question rises at the end
    let q = plan("l", "You leave tonight?", &p, &Direction::default(), 0);
    let s = plan("l", "You leave tonight.", &p, &Direction::default(), 0);
    let last = |x: &Performance| x.phonemes.iter().rev().find(|q| q.f0 > 0.0).unwrap().f0;
    assert!(last(&q) > last(&s) * 1.15);
    // takes differ, the same take is the same
    let t1 = plan("l", text, &p, &Direction::default(), 1);
    let t2 = plan("l", text, &p, &Direction::default(), 2);
    assert_ne!(t1.duration, t2.duration);
    assert_eq!(t1, plan("l", text, &p, &Direction::default(), 1));
}

#[test]
fn cinematic_visemes_follow_phonemes() {
    let p = VoiceProfile { name: "v".into(), pace_wpm: 110.0, ..Default::default() };
    let perf = plan("l", "Maybe five sheep sat by the shore.", &p, &Direction::default(), 0);
    let fps = 100.0;
    let v = perf.visemes(fps);
    assert_eq!(v.len(), (perf.duration * fps).ceil() as usize + 1);
    let mut checked = 0;
    for ph in &perf.phonemes {
        if ph.end - ph.start < 0.07 {
            continue;
        }
        let mid = ((ph.start + ph.end) * 0.5 * fps).round() as usize;
        let row = v[mid];
        let best = (0..15).max_by(|a, b| row[*a].total_cmp(&row[*b])).unwrap();
        assert_eq!(VISEMES[best], VISEMES[viseme_of(&ph.p)], "{} at {:.2}s", ph.p, ph.start);
        checked += 1;
    }
    assert!(checked >= 6, "{checked}");
    for row in &v {
        let s: f32 = row.iter().sum();
        assert!((s - 1.0).abs() < 0.02, "weights sum to 1: {s}");
    }
    // the lips close for M, P, B
    let m = perf.phonemes.iter().find(|q| base(&q.p) == "M").unwrap();
    let row = v[(((m.start + m.end) * 0.5) * fps) as usize];
    assert!(row[1] > 0.5, "PP for M: {row:?}");
    // coarticulation: the shape starts before the phoneme does
    let f = perf.phonemes.iter().find(|q| base(&q.p) == "F").unwrap();
    assert!(v[((f.start - 0.01) * fps) as usize][2] > 0.05, "FF anticipated");
}

#[test]
fn cinematic_synth_length_and_pitch() {
    let p = VoiceProfile { name: "v".into(), timbre: "feminine".into(), pitch_base: 190.0, ..Default::default() };
    let d = Direction::default();
    let perf = plan("l", "Who are you, and why are you here so late?", &p, &d, 0);
    let audio = render(&perf, &p, &d);
    assert_eq!(audio.len(), (perf.duration * synth::RATE as f32).round() as usize, "audio length equals the timeline");
    assert!(audio.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    let peak = audio.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!(peak > 0.5);
    // the pitch of the longest vowels sits in the voice's range
    let mut vowels: Vec<&PhTime> = perf.phonemes.iter().filter(|q| is_vowel(&q.p)).collect();
    vowels.sort_by(|a, b| (b.end - b.start).total_cmp(&(a.end - a.start)));
    let mut found = 0;
    for v in vowels.iter().take(4) {
        let a = ((v.start + 0.25 * (v.end - v.start)) * synth::RATE as f32) as usize;
        let b = ((v.end - 0.25 * (v.end - v.start)) * synth::RATE as f32) as usize;
        let f = synth::autocorr_pitch(&audio[a..b.max(a + 1200).min(audio.len())], synth::RATE as f32, 60.0, 600.0);
        if f > 0.0 {
            assert!(f > 190.0 * 0.6 && f < 190.0 * 1.8, "pitch {f} Hz out of the voice's range");
            assert!((f / v.f0 - 1.0).abs() < 0.25, "pitch {f} Hz vs target {} Hz", v.f0);
            found += 1;
        }
    }
    assert!(found >= 2, "voiced vowels should be periodic");
    // silence where the timeline pauses
    let pause = perf.phonemes.iter().find(|q| q.p == "sil").unwrap();
    let a = ((pause.start + 0.04) * synth::RATE as f32) as usize;
    let b = ((pause.end - 0.02) * synth::RATE as f32) as usize;
    let rms = (audio[a..b].iter().map(|s| s * s).sum::<f32>() / (b - a) as f32).sqrt();
    assert!(rms < 0.02, "pause rms {rms}");
    // deterministic
    assert_eq!(audio, render(&perf, &p, &d));
}

#[test]
fn cinematic_changing_a_line_ripples_later_keys() {
    let root = tmp("ripple");
    let mut c = Cinematic::with_root(&root);
    let mut s = two_camera_seq();
    s.name = "rip".into();
    s.duration = 20.0;
    s.dialogue.push(DialogueLine { id: "a".into(), speaker: "June".into(), text: "Hello there.".into(), start: 1.0, ..Default::default() });
    s.dialogue.push(DialogueLine { id: "b".into(), speaker: "Ruth".into(), text: "Good evening.".into(), start: 4.0, ..Default::default() });
    s.markers.push(Marker { t: 0.5, name: "before".into() });
    s.markers.push(Marker { t: 9.0, name: "after".into() });
    s.actors.push(ActorTrack { entity: EntityRef::Name("June".into()), speaker: "June".into(), ..Default::default() });
    c.put(s).unwrap();
    c.realign("rip", "a", false).unwrap();
    c.realign("rip", "b", false).unwrap();
    let before = c.get("rip").unwrap().clone();
    let a_end = before.line("a").unwrap().end();
    assert!(before.line("a").unwrap().duration > 0.3 && !before.line("a").unwrap().words.is_empty());
    assert!(!before.actors[0].visemes.is_empty(), "lip sync written for June");
    // a longer text
    c.get("rip").unwrap().dialogue[0].text = "Hello there, it has been such a very long time since we last spoke.".into();
    let (delta, moved) = c.realign("rip", "a", true).unwrap();
    assert!(delta > 1.0 && moved > 0, "{delta} {moved}");
    let after = c.get("rip").unwrap().clone();
    let b0 = before.line("b").unwrap().start;
    assert!((after.line("b").unwrap().start - (b0 + delta)).abs() < 1e-4, "the next line moves by the delta");
    assert_eq!(after.markers[0].t, 0.5, "keys before the line stay");
    assert!((after.markers[1].t - 9.0 - delta).abs() < 1e-4);
    assert!((after.duration - before.duration - delta).abs() < 1e-4);
    // keys after the line's old end moved, keys before it did not
    for (k0, k1) in before.cameras[0].keys.iter().zip(&after.cameras[0].keys) {
        if k0.t >= a_end {
            assert!((k1.t - k0.t - delta).abs() < 1e-4);
        } else {
            assert_eq!(k0.t, k1.t);
        }
    }
    for (c0, c1) in before.cuts.iter().zip(&after.cuts) {
        if c0.t >= a_end {
            assert!((c1.t - c0.t - delta).abs() < 1e-4);
        }
    }
    // shorter again: everything comes back
    c.get("rip").unwrap().dialogue[0].text = "Hello there.".into();
    let (d2, _) = c.realign("rip", "a", true).unwrap();
    assert!((d2 + delta).abs() < 1e-4);
    let back = c.get("rip").unwrap().clone();
    assert!((back.line("b").unwrap().start - b0).abs() < 1e-3);
    // saved to disk
    let disk: Sequence = serde_json::from_str(&std::fs::read_to_string(root.join("cinematics/rip.json")).unwrap()).unwrap();
    assert_eq!(disk.name, "rip");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn cinematic_validation_catches_errors() {
    let mut s = two_camera_seq();
    s.cuts.push(Cut { t: 9.0, camera: "nope".into(), ..Default::default() });
    s.cameras[1].keys.push(key(12.0, [0.0, 2.0, 0.0], [0.0, 0.0, -1.0]));
    s.cameras[1].keys.push(key(3.0, [0.0, -5.0, 0.0], [0.0, 0.0, -1.0]));
    s.actors.push(ActorTrack { entity: EntityRef::Id(999), ..Default::default() });
    s.dialogue.push(DialogueLine { id: "x".into(), speaker: "Ruth".into(), text: "One".into(), start: 1.0, duration: 2.0, ..Default::default() });
    s.dialogue.push(DialogueLine { id: "y".into(), speaker: "Ruth".into(), text: "Two".into(), start: 2.0, duration: 1.0, ..Default::default() });
    s.environment.push(EnvKey { t: 1.0, values: [("fog".to_string(), 1.0)].into_iter().collect(), weather: None });
    let exists = |r: &EntityRef| matches!(r, EntityRef::Id(1));
    let ground = |_x: f32, _z: f32| Some(0.0);
    let pos = |_r: &EntityRef| None;
    let issues = validate(&s, 0.0, &exists, &ground, &pos);
    let has = |needle: &str| issues.iter().any(|i| i.message.contains(needle));
    assert!(has("'nope' which does not exist"), "{issues:#?}");
    assert!(has("outside 0..10"));
    assert!(has("below the terrain"));
    assert!(has("entity 999 does not exist"));
    assert!(has("still speaking line x"));
    assert!(has("'fog' is not one of"));
    // a clean sequence has no errors
    let clean = two_camera_seq();
    assert!(validate(&clean, 0.0, &exists, &ground, &pos).iter().all(|i| i.level != "error"));
}

#[test]
fn cinematic_json_round_trip() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/cinematics/lighthouse.json")).unwrap();
    let s: Sequence = serde_json::from_str(&text).unwrap();
    let again: Sequence = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
    assert_eq!(s, again);
    let mut t = two_camera_seq();
    t.actors.push(ActorTrack { entity: EntityRef::Name("June".into()), speaker: "June".into(), transform: vec![TransformKey { t: 1.0, position: [1.0, 2.0, 3.0], ..Default::default() }], ..Default::default() });
    t.music.push(MusicKey { t: 0.5, cue: "theme".into(), ..Default::default() });
    let j = serde_json::to_value(&t).unwrap();
    assert_eq!(serde_json::from_value::<Sequence>(j).unwrap(), t);
    // unknown easing is refused
    assert!(serde_json::from_value::<CameraTrack>(serde_json::json!({"name": "a", "ease": "bouncy"})).is_err());
}

#[test]
fn cinematic_wav_alignment_follows_silences() {
    // three bursts of a voiced buzz with silences between: 0.2 s lead, 0.45 s on, 0.3 s off
    let rate = synth::RATE as f32;
    let mut x = vec![0.0f32; (0.2 * rate) as usize];
    let mut starts = vec![];
    for k in 0..3 {
        starts.push(x.len() as f32 / rate);
        let n = ((0.45 + 0.05 * k as f32) * rate) as usize;
        for i in 0..n {
            let t = i as f32 / rate;
            x.push(0.4 * (2.0 * std::f32::consts::PI * 160.0 * t).sin() + 0.2 * (2.0 * std::f32::consts::PI * 480.0 * t).sin());
        }
        x.extend(std::iter::repeat_n(0.0, (0.3 * rate) as usize));
    }
    let segs = speech_segments(&x, 0.12);
    assert_eq!(segs.len(), 3, "{segs:?}");
    let p = VoiceProfile { name: "v".into(), ..Default::default() };
    let perf = align("l", "Morning, Captain Harrow.", &x, &p, &Direction::default(), 0);
    assert_eq!(perf.words.len(), 3);
    for (w, s) in perf.words.iter().zip(&starts) {
        assert!((w.start - s).abs() < 0.04, "word '{}' starts at {:.3}, speech at {s:.3}", w.word, w.start);
    }
    assert!((perf.duration - x.len() as f32 / rate).abs() < 1e-4);
    // more words than pauses: words share the stretches by their expected lengths, in order
    let perf2 = align("l", "Ruth, the radio says the storm is coming.", &x, &p, &Direction::default(), 0);
    assert_eq!(perf2.words.len(), 8);
    for w in perf2.words.windows(2) {
        assert!(w[0].end <= w[1].start + 1e-4);
    }
    assert!((perf2.words[0].start - starts[0]).abs() < 0.04);
    // the voiced stretches report the buzz's pitch
    assert!(perf.pitch.iter().any(|p| (p[1] - 160.0).abs() < 8.0), "{:?}", &perf.pitch[..perf.pitch.len().min(5)]);
}

#[test]
fn cinematic_subtitles_wrap_and_time() {
    let p = ruth();
    let text = "Then we light the lamp early, and we keep it burning until every last one of them is home and dry.";
    let perf = plan("l", text, &p, &Direction::default(), 0);
    let l = DialogueLine { id: "l".into(), speaker: "Ruth".into(), text: text.into(), start: 2.0, duration: perf.duration, words: perf.words.clone(), ..Default::default() };
    let chunks = subtitle_chunks(&l, 42);
    assert!(chunks.len() >= 2);
    for c in &chunks {
        assert!(c.lines.len() <= 2 && c.lines.iter().all(|x| x.len() <= 42), "{c:?}");
    }
    assert_eq!(chunks[0].start, 2.0);
    for w in chunks.windows(2) {
        assert!((w[0].end - w[1].start).abs() < 1e-5, "each chunk stays until the next");
    }
    let all: Vec<String> = chunks.iter().flat_map(|c| c.lines.clone()).collect();
    assert_eq!(all.join(" "), text);
    // in a frame
    let mut s = Sequence::new("s", 20.0, 24.0);
    s.dialogue.push(l);
    let f = eval(&s, 2.5);
    assert_eq!(f.subtitles.len(), 1);
    assert_eq!(f.subtitles[0].speaker, "Ruth");
    assert!(eval(&s, 1.0).subtitles.is_empty());
}

#[test]
fn cinematic_shot_list_builds_cameras() {
    let places = |r: &EntityRef| -> Option<shots::Place> {
        match r {
            EntityRef::Name(n) if n == "Ruth" => Some(([0.0, 0.85, 0.0], 90.0, 1.7)),
            EntityRef::Name(n) if n == "June" => Some(([2.0, 0.85, 0.0], 270.0, 1.65)),
            _ => None,
        }
    };
    let shots: Vec<shots::Shot> = serde_json::from_value(serde_json::json!([
        {"framing": "establishing", "subject": "Ruth", "other": "June"},
        {"framing": "over_shoulder", "subject": "Ruth", "other": "June", "line": {"speaker": "Ruth", "text": "Fetch the kettle."}},
        {"framing": "close_up", "subject": "June", "other": "Ruth", "line": {"speaker": "June", "text": "Now?"}},
        {"framing": "two_shot", "subject": "Ruth", "other": "June"},
        {"framing": "tracking", "subject": "June"}
    ]))
    .unwrap();
    let s = shots::build("demo", &shots, &places, &|_, _| 0.0, &|l| l.text.len() as f32 * 0.08, &|_, _| f32::INFINITY).unwrap();
    assert_eq!(s.cameras.len(), 5);
    assert_eq!(s.cuts.len(), 5);
    assert_eq!(s.dialogue.len(), 2);
    // over the shoulder: the camera is behind June, looking at Ruth's head
    let os = eval(&s, s.cuts[1].t + 0.01).camera.unwrap();
    assert!(os.position[0] > 2.0, "behind June (x > 2): {:?}", os.position);
    assert!(os.direction[0] < -0.9, "looking back towards Ruth: {:?}", os.direction);
    assert!(os.focal_mm == 50.0);
    // close-up on June uses a long lens close in
    let cu = eval(&s, s.cuts[2].t + 0.01).camera.unwrap();
    assert!(cu.focal_mm == 85.0 && (1.0..3.5).contains(&cu.focus_distance), "{cu:?}");
    // tracking follows the entity
    let tr = &s.cameras[4];
    assert!(tr.follow.is_some() && tr.look_at_entity.is_some());
    let f = eval_with(&s, s.duration - 0.1, &|r| places(r).map(|p| p.0));
    assert!(f.camera.unwrap().position[1] > 2.0);
    // bad input is refused with a reason
    let bad: Vec<shots::Shot> = serde_json::from_value(serde_json::json!([{"framing": "over_shoulder", "subject": "Ruth"}])).unwrap();
    assert!(shots::build("x", &bad, &places, &|_, _| 0.0, &|_| 1.0, &|_, _| f32::INFINITY).unwrap_err().contains("needs 'other'"));
}

#[test]
fn cinematic_overlay_widgets_are_valid() {
    let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/cinematics/lighthouse.json")).unwrap();
    let s: Sequence = serde_json::from_str(&text).unwrap();
    let t = s.dialogue[1].start + 0.5;
    let f = eval(&s, t);
    let ws = overlay::widgets(&s, &f, 16.0 / 9.0, true);
    let mut ui = crate::game_ui::GameUi::default();
    for (id, v) in &ws {
        ui.show(id, v).unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    assert!(ui.widgets.contains_key("cine.letterbox_top") && ui.widgets.contains_key("cine.subtitle0") && ui.widgets.contains_key("cine.tl.playhead"));
    let sub = &ui.widgets["cine.subtitle0"].text;
    assert!(sub.starts_with(&format!("{}: ", s.dialogue[1].speaker)), "{sub}");
    // letterbox for 2.39 on 16:9: bars of about 138 px at 1080p
    let bar = ui.widgets["cine.letterbox_top"].size[1];
    assert!((bar - 138.0).abs() < 2.0, "{bar}");
    let input = crate::input::InputMap::default();
    let mut g = vec![];
    ui.glyphs(1920, 1080, &input, &mut g);
    assert!(g.len() > 50);
}

/// The demo in cinematics/lighthouse.json and voices/ is what `demo` builds, and it is consistent with the
/// voice director as it is now (regenerate with `cargo test cinematic_write_demo -- --ignored`).
#[test]
fn cinematic_demo_is_valid_and_current() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut c = Cinematic::with_root(&root);
    let s = c.get("lighthouse").unwrap().clone();
    assert!(s.cameras.len() >= 3 && s.dialogue.len() >= 4 && !s.lights.is_empty() && !s.music.is_empty());
    let exists = |r: &EntityRef| s.actors.iter().any(|a| &a.entity == r && a.spawn.is_some());
    let issues = validate(&s, 0.0, &exists, &|_, _| Some(0.0), &|_| None);
    assert!(issues.iter().all(|i| i.level != "error"), "{issues:#?}");
    for l in &s.dialogue {
        let r = c.render(l).unwrap();
        assert!((r.perf.duration - l.duration).abs() < 1e-3, "line {} is stale: {} vs {} (rerun cinematic_write_demo)", l.id, r.perf.duration, l.duration);
    }
    let v = c.voice("Ruth");
    assert_eq!(v.apparent_age, 72.0);
    assert!(v.relationships.contains_key("June"));
    v.check().unwrap();
    c.voice("June").check().unwrap();
    // something is said, subtitled and lip-synced in the middle of the scene
    let f = eval(&s, s.dialogue[2].start + 0.6);
    assert!(!f.subtitles.is_empty());
    assert!(f.actors.iter().any(|a| a.speaking.is_some() && a.visemes[0] < 0.99));
}

/// Builds the demo cutscene and its voices into cinematics/ and voices/.
pub fn demo(c: &mut Cinematic) -> Sequence {
    let ruth = VoiceProfile {
        name: "Ruth".into(),
        apparent_age: 72.0,
        timbre: "feminine".into(),
        pitch_base: 0.0,
        pitch_range: 3.5,
        personality: "warm, authoritative, dry humour; says less than she knows".into(),
        texture: Texture { breathiness: 0.2, roughness: 0.32, nasality: 0.08 },
        pace_wpm: 138.0,
        emotional_baseline: "composed".into(),
        baseline_intensity: 0.6,
        stress_response: StressResponse { description: "sharper: clipped, louder, quicker, a harder edge; never shrill".into(), pace: 1.15, pitch: 1.0, range: 1.3, energy: 1.25, roughness: 0.12 },
        relationships: [("June".to_string(), "protective and familiar: has looked after her since she was small, teases her gently, trusts her with the lamp".to_string())].into_iter().collect(),
        pronunciations: [("shoal".to_string(), "SH OW1 L".to_string())].into_iter().collect(),
        notes: "Weathered, slightly raspy; a lighthouse keeper for forty years.".into(),
    };
    let june = VoiceProfile {
        name: "June".into(),
        apparent_age: 27.0,
        timbre: "feminine".into(),
        pitch_base: 0.0,
        pitch_range: 5.0,
        personality: "earnest, quick, anxious about the boats; loyal".into(),
        texture: Texture { breathiness: 0.18, roughness: 0.03, nasality: 0.12 },
        pace_wpm: 172.0,
        emotional_baseline: "warm".into(),
        baseline_intensity: 0.4,
        stress_response: StressResponse { description: "faster and higher, words tumbling".into(), pace: 1.2, pitch: 2.5, range: 1.2, energy: 1.1, roughness: 0.0 },
        relationships: [("Ruth".to_string(), "her great-aunt; adores her and worries about her; argues, then does what she says".to_string())].into_iter().collect(),
        pronunciations: Default::default(),
        notes: String::new(),
    };
    c.put_voice(ruth).unwrap();
    c.put_voice(june).unwrap();
    let mut s = Sequence::new("lighthouse", 30.0, 24.0);
    s.letterbox = 2.39;
    s.ground_anchor = Some([0.0, 0.0]);
    let spawn = |p: [f32; 3], yaw: f32, col: [f32; 3], h: f32| SpawnSpec { mesh: "cylinder".into(), position: [p[0], h * 0.5, p[2]], rotation: [yaw, 0.0, 0.0], scale: [0.45, h, 0.45], color: col, snap_to_ground: true };
    s.actors.push(ActorTrack { entity: EntityRef::Name("Ruth".into()), speaker: "Ruth".into(), spawn: Some(spawn([0.0, 0.0, 0.0], 70.0, [0.55, 0.32, 0.42], 1.62)), look_at: vec![LookKey { t: 0.0, entity: Some(EntityRef::Name("June".into())), point: None, weight: 1.0 }], ..Default::default() });
    s.actors.push(ActorTrack {
        entity: EntityRef::Name("June".into()),
        speaker: "June".into(),
        spawn: Some(spawn([3.6, 0.0, 2.2], 250.0, [0.22, 0.45, 0.68], 1.7)),
        transform: vec![TransformKey { t: 0.0, position: [3.6, 0.85, 2.2], rotation: [235.0, 0.0, 0.0], ease: None }, TransformKey { t: 2.4, position: [2.2, 0.85, 0.7], rotation: [245.0, 0.0, 0.0], ease: None }],
        ease: Easing::EaseInOut,
        animations: vec![AnimKey { t: 0.0, clip: "walk".into(), ..Default::default() }, AnimKey { t: 2.4, clip: "idle".into(), ..Default::default() }],
        ..Default::default()
    });
    // the lamp: a glowing sphere on a post that the scene lights
    s.actors.push(ActorTrack { entity: EntityRef::Name("lamp".into()), spawn: Some(SpawnSpec { mesh: "sphere".into(), position: [-1.2, 2.6, -1.0], rotation: [0.0; 3], scale: [0.35, 0.35, 0.35], color: [1.0, 0.85, 0.6], snap_to_ground: true }), ..Default::default() });
    let k = |t: f32, p: [f32; 3], l: [f32; 3], f: f32, ap: f32| CamKey { t, position: p, look_at: Some(l), focal_mm: f, aperture: ap, ..Default::default() };
    s.cameras.push(CameraTrack { name: "wide".into(), keys: vec![k(0.0, [9.0, 3.6, 9.5], [1.2, 1.3, 0.4], 28.0, 8.0), k(30.0, [7.0, 3.0, 7.6], [1.1, 1.3, 0.3], 30.0, 8.0)], ease: Easing::EaseInOut, ..Default::default() });
    s.cameras.push(CameraTrack { name: "on_ruth".into(), keys: vec![k(0.0, [3.0, 1.62, 1.35], [0.0, 1.45, 0.0], 50.0, 2.8), k(30.0, [2.8, 1.6, 1.25], [0.0, 1.45, 0.0], 55.0, 2.8)], ..Default::default() });
    s.cameras.push(CameraTrack { name: "on_june".into(), keys: vec![k(0.0, [-0.75, 1.6, -0.55], [2.2, 1.5, 0.7], 50.0, 2.8), k(30.0, [-0.6, 1.6, -0.45], [2.2, 1.5, 0.7], 55.0, 2.8)], ..Default::default() });
    let lines: [(&str, &str, &str, f32, Vec<&str>); 6] = [
        ("June", "Ruth, the radio says the storm will reach the point by nine.", "worried", 0.5, vec!["nine"]),
        ("Ruth", "The radio says a great many things, dear. Fetch the kettle.", "amused", 0.45, vec!["many"]),
        ("June", "I'm serious. The boats are still out past the shoal.", "worried", 0.75, vec!["serious"]),
        ("Ruth", "Then we light the lamp early, and we keep it burning until every last one is home.", "stern", 0.7, vec!["every"]),
        ("June", "Together?", "tender", 0.6, vec![]),
        ("Ruth", "Always. Now, that kettle.", "warm", 0.6, vec![]),
    ];
    let mut t = 2.6;
    for (i, (sp, text, emo, k, emph)) in lines.iter().enumerate() {
        let mut d = Direction { emotion: emo.to_string(), intensity: *k, emphasis: emph.iter().map(|x| x.to_string()).collect(), ..Default::default() };
        if i == 3 {
            d.pauses = vec![Pause { after_word: 4, seconds: 0.25 }];
            d.breaths = vec![0];
        }
        if i == 5 {
            d.laughter = vec![Pause { after_word: 0, seconds: 0.5 }];
        }
        s.dialogue.push(DialogueLine { id: format!("l{}", i + 1), speaker: sp.to_string(), text: text.to_string(), start: t, direction: d, ..Default::default() });
        t += 3.0; // placeholder, re-timed below
    }
    c.put(s).unwrap();
    // time the lines one after another (each starts 0.35 s after the one before ends)
    let mut start = 2.6;
    for i in 0..6 {
        let id = format!("l{}", i + 1);
        c.get("lighthouse").unwrap().dialogue[i].start = start;
        c.realign("lighthouse", &id, false).unwrap();
        start = c.get("lighthouse").unwrap().dialogue[i].end() + 0.35;
    }
    let s = c.get("lighthouse").unwrap();
    let ls: Vec<(String, f32, f32)> = s.dialogue.iter().map(|l| (l.speaker.clone(), l.start, l.end())).collect();
    // cuts: the wide shot, then over the shoulder onto whoever speaks, a whip to June's question, back wide at the end
    s.cuts = vec![Cut { t: 0.0, camera: "wide".into(), ..Default::default() }];
    for (i, (sp, st, _)) in ls.iter().enumerate() {
        let cam = if sp == "Ruth" { "on_ruth" } else { "on_june" };
        let (tr, d) = if i == 4 { (Transition::Whip, 0.35) } else if i == 0 { (Transition::Dissolve, 0.8) } else { (Transition::Cut, 0.0) };
        s.cuts.push(Cut { t: (st - 0.2).max(0.0), camera: cam.into(), transition: tr, duration: d });
    }
    let end = ls.last().unwrap().2;
    s.cuts.push(Cut { t: end + 0.6, camera: "wide".into(), transition: Transition::Dissolve, duration: 1.0 });
    s.duration = end + 4.0;
    let dur = s.duration;
    for c in &mut s.cameras {
        c.keys.last_mut().unwrap().t = dur;
    }
    // the lamp comes on as Ruth decides, the music swells, the weather closes in
    let decide = ls[3].1 + 1.2;
    s.lights.push(LightTrack { entity: EntityRef::Name("lamp".into()), keys: vec![LightKey { t: 0.0, color: Some("#ffd8a0".into()), brightness: Some(0.0), range: Some(14.0) }, LightKey { t: decide, color: Some("#ffd8a0".into()), brightness: Some(0.0), range: None }, LightKey { t: decide + 1.5, color: Some("#ffc070".into()), brightness: Some(6.0), range: Some(30.0) }], ease: Easing::EaseInOut });
    s.music.push(MusicKey { t: 0.0, action: "cue".into(), cue: "tension".into(), intensity: 0.35, fade: 2.0 });
    s.music.push(MusicKey { t: ls[3].1, action: "intensity".into(), cue: String::new(), intensity: 0.9, fade: 3.0 });
    s.music.push(MusicKey { t: s.duration - 0.5, action: "stop".into(), cue: String::new(), intensity: 0.0, fade: 2.0 });
    s.environment.push(EnvKey { t: 0.0, values: [("time_of_day".to_string(), 19.0), ("wind".to_string(), 0.3), ("cloud_cover".to_string(), 0.5)].into_iter().collect(), weather: None });
    s.environment.push(EnvKey { t: s.duration, values: [("time_of_day".to_string(), 19.3), ("wind".to_string(), 0.9), ("cloud_cover".to_string(), 0.85)].into_iter().collect(), weather: None });
    s.sfx.push(SfxKey { t: decide + 0.1, sound: "creak".into(), position: Some([-1.2, 2.6, -1.0]), volume: 0.8 });
    s.events.push(EventKey { t: decide, kind: "emit".into(), name: "lamp_lit".into(), data: serde_json::json!("lighthouse") });
    s.markers.push(Marker { t: 0.0, name: "arrival".into() });
    s.markers.push(Marker { t: ls[3].1, name: "decision".into() });
    c.save("lighthouse").unwrap();
    for i in 0..6 {
        tools::facial_for_line(c, "lighthouse", &format!("l{}", i + 1)).unwrap();
    }
    c.get("lighthouse").unwrap().clone()
}

#[test]
#[ignore]
fn cinematic_write_demo() {
    let mut c = Cinematic::with_root(env!("CARGO_MANIFEST_DIR"));
    let s = demo(&mut c);
    println!("lighthouse: {:.2} s, {} lines", s.duration, s.dialogue.len());
}

#[test]
fn cinematic_camera_holds_joins_and_hands() {
    let key = |t: f32, x: f32, ease: Option<Easing>| CamKey { t, position: [x, 2.0, 0.0], look_at: Some([x, 2.0, -10.0]), ease, ..Default::default() };
    // stands still from 2 to 4 s between two moves: not a millimetre of drift, and no swing past either key
    let hold = CameraTrack { name: "h".into(), keys: vec![key(0.0, 0.0, None), key(2.0, 3.0, None), key(4.0, 3.0, None), key(5.0, 9.0, None)], ..Default::default() };
    let x = |c: &CameraTrack, t: f32| eval_camera(c, t, &|_| None, 0.0).unwrap().position[0];
    for i in 0..=100 {
        let t = i as f32 * 0.05;
        let v = x(&hold, t);
        assert!((-0.001..=9.001).contains(&v));
        if (2.0..=4.0).contains(&t) {
            assert!((v - 3.0).abs() < 1e-4, "drifts to {v} at {t}");
        }
    }
    // a spline beside an eased and a linear segment meets their speed
    let mixed = CameraTrack { name: "m".into(), keys: vec![key(0.0, 0.0, None), key(2.0, 2.0, Some(Easing::EaseInOut)), key(4.0, 6.0, None), key(6.0, 9.0, Some(Easing::Linear)), key(8.0, 10.0, None)], ..Default::default() };
    for t in [2.0f32, 4.0, 6.0] {
        let h = 0.004;
        let (a, b) = ((x(&mixed, t) - x(&mixed, t - h)) / h, (x(&mixed, t + h) - x(&mixed, t)) / h);
        assert!((a - b).abs() < 0.06, "speed goes from {a} to {b} at {t}");
    }
    // automatic focus follows the subject without steps
    let push = CameraTrack { name: "f".into(), keys: vec![key(0.0, 0.0, None), CamKey { t: 4.0, position: [0.0, 2.0, -8.0], look_at: Some([0.0, 2.0, -10.0]), ..Default::default() }], ..Default::default() };
    let focus = |t: f32| eval_camera(&push, t, &|_| None, 0.0).unwrap().focus_distance;
    assert!((focus(0.0) - 10.0).abs() < 0.01 && (focus(4.0) - 2.0).abs() < 0.01 && (focus(3.99) - focus(4.0)).abs() < 0.1);
    // in the hand: it moves, a little, smoothly, and the same way every time
    let held = CameraTrack { handheld: 0.5, ..CameraTrack { name: "x".into(), keys: vec![key(0.0, 0.0, None)], ..Default::default() } };
    let at = |t: f32| eval_camera(&held, t, &|_| None, 0.0).unwrap();
    let mut most = 0.0f32;
    for i in 0..1200 {
        let (a, b) = (at(i as f32 / 60.0), at((i + 1) as f32 / 60.0));
        most = most.max(a.position[0].abs()).max(a.yaw.abs() * 0.05);
        assert!((a.position[0] - b.position[0]).abs() < 0.004 && (a.yaw - b.yaw).abs() < 0.12, "jerks at frame {i}");
        assert!(a.position[0].abs() < 0.05 && a.yaw.abs() < 1.5);
    }
    assert!(most > 0.005);
    assert_eq!(at(7.3), at(7.3));
}

/// Where a point lands in a 2.39 picture: x and y from -1 (left, bottom) to 1.
fn in_picture(c: &EvalCamera, p: [f32; 3]) -> [f32; 2] {
    let d = c.direction;
    let l = (d[0] * d[0] + d[2] * d[2]).sqrt();
    let r = [-d[2] / l, 0.0, d[0] / l];
    let u = [-r[2] * d[1], r[2] * d[0] - r[0] * d[2], r[0] * d[1]];
    let v: Vec<f32> = (0..3).map(|i| p[i] - c.position[i]).collect();
    let dot = |a: [f32; 3]| a[0] * v[0] + a[1] * v[1] + a[2] * v[2];
    let half = (c.hfov_deg.to_radians() * 0.5).tan();
    [dot(r) / dot(d) / half, dot(u) / dot(d) / half * 2.39]
}

#[test]
fn cinematic_shots_are_framed() {
    let a = ([0.0f32, 0.875, 0.0], 90.0f32, 1.75f32);
    let b = ([1.6f32, 0.825, 0.3], 270.0f32, 1.65f32);
    let places = |r: &EntityRef| Some(if matches!(r, EntityRef::Name(n) if n == "A") { a } else { b });
    let list: Vec<shots::Shot> = ["wide", "medium", "close_up", "over_shoulder", "two_shot"]
        .iter()
        .flat_map(|f| [("A", "B"), ("B", "A")].map(|(s, o)| serde_json::from_value(serde_json::json!({"framing": f, "subject": s, "other": o})).unwrap()))
        .collect();
    let far = |_: [f32; 3], _: [f32; 3]| f32::INFINITY;
    let mut s = shots::build("f", &list, &places, &|_, _| 0.0, &|_| 1.0, &far).unwrap();
    s.cameras.iter_mut().for_each(|c| c.handheld = 0.0);
    let line = [b.0[0] - a.0[0], b.0[2] - a.0[2]];
    let mut sides = vec![];
    for (i, sh) in list.iter().enumerate() {
        let c = eval(&s, s.cuts[i].t + 0.1).camera.unwrap();
        let of_a = i % 2 == 0;
        let (p, o) = if of_a { (a, b) } else { (b, a) };
        let eye = in_picture(&c, [p.0[0], p.0[1] + p.2 * 0.435, p.0[2]]);
        let top = in_picture(&c, [p.0[0], p.0[1] + p.2 * 0.5, p.0[2]]);
        let opp = in_picture(&c, [o.0[0], o.0[1] + o.2 * 0.435, o.0[2]]);
        assert!((0.1..0.5).contains(&eye[1]) && top[1] < 0.95 && eye[0].abs() < 0.75, "{}: eyes at {eye:?}, top at {top:?}", sh.framing);
        // one side of the line, always: whoever is on the left stays on the left
        sides.push(line[0] * (c.position[2] - a.0[2]) - line[1] * (c.position[0] - a.0[0]) > 0.0);
        let feet = in_picture(&c, [p.0[0], p.0[1] - p.2 * 0.5, p.0[2]]);
        match sh.framing.as_str() {
            "wide" => assert!(feet[1] > -1.0, "the feet are cut off: {feet:?}"),
            // room in front of the face: it sits away from the side it looks to
            "medium" | "close_up" => assert!(feet[1] < -1.0 && (opp[0] - eye[0]) * eye[0] < 0.0, "{eye:?} {opp:?}"),
            "two_shot" => assert!(opp[0].abs() < 0.9 && opp[0] * eye[0] < 0.0),
            _ => {}
        }
    }
    assert!(sides.iter().all(|x| *x == sides[0]), "the camera crosses the line: {sides:?}");
    // with a wall 1.2 m from the face the camera comes in front of it and the framing holds
    let near = shots::build("n", &list[4..5], &places, &|_, _| 0.0, &|_| 1.0, &|_, _| 1.2).unwrap();
    let c = eval(&near, 0.0).camera.unwrap();
    assert!(c.focus_distance < 1.2 && c.focal_mm < 60.0 && c.focal_mm > 18.0, "{c:?}");
}
