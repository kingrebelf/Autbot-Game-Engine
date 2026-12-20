use super::eval::{weights_1d, weights_2d, yaw_of};
use super::*;
use glam::Quat;

type Chan = (usize, &'static str, Vec<f32>, Vec<[f32; 4]>);

fn qx(deg: f32) -> [f32; 4] {
    Quat::from_rotation_x(deg.to_radians()).to_array()
}
fn qy(deg: f32) -> [f32; 4] {
    Quat::from_rotation_y(deg.to_radians()).to_array()
}

/// A tiny skeleton: root (moves) > spine > arm, one triangle, and the clips asked for.
fn write_model(tag: &str, clips: &[(&str, Vec<Chan>)]) -> String {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("autbot_animgraph_{tag}_{}_{n}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut bin: Vec<u8> = vec![];
    let mut views = vec![];
    let mut accessors = vec![];
    let mut put = |bin: &mut Vec<u8>, bytes: Vec<u8>, acc: Value| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        views.push(json!({"buffer": 0, "byteOffset": bin.len(), "byteLength": bytes.len()}));
        bin.extend(bytes);
        let mut a = acc;
        a["bufferView"] = json!(views.len() - 1);
        accessors.push(a);
        accessors.len() - 1
    };
    let f = |v: &[f32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let pos = put(&mut bin, f(&[0.0, 0.0, 0.0, 0.1, 0.0, 0.0, 0.0, 0.1, 0.0]), json!({"componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [0.1, 0.1, 0.0]}));
    let joints = put(&mut bin, vec![0u8; 12], json!({"componentType": 5121, "count": 3, "type": "VEC4"}));
    let weights = put(&mut bin, f(&[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]), json!({"componentType": 5126, "count": 3, "type": "VEC4"}));
    let idx = put(&mut bin, [0u16, 1, 2].iter().flat_map(|x| x.to_le_bytes()).collect(), json!({"componentType": 5123, "count": 3, "type": "SCALAR"}));
    let mut anims = vec![];
    for (name, chans) in clips {
        let mut samplers = vec![];
        let mut channels = vec![];
        for (node, path, times, values) in chans {
            let ti = put(&mut bin, f(times), json!({"componentType": 5126, "count": times.len(), "type": "SCALAR", "min": [times[0]], "max": [*times.last().unwrap()]}));
            let rot = *path == "rotation";
            let flat: Vec<f32> = values.iter().flat_map(|v| if rot { v.to_vec() } else { v[..3].to_vec() }).collect();
            let vi = put(&mut bin, f(&flat), json!({"componentType": 5126, "count": values.len(), "type": if rot { "VEC4" } else { "VEC3" }}));
            samplers.push(json!({"input": ti, "output": vi}));
            channels.push(json!({"sampler": samplers.len() - 1, "target": {"node": node, "path": path}}));
        }
        anims.push(json!({"name": name, "samplers": samplers, "channels": channels}));
    }
    std::fs::write(dir.join("m.bin"), &bin).unwrap();
    let gltf = json!({
        "asset": {"version": "2.0"},
        "scene": 0, "scenes": [{"nodes": [0, 3]}],
        "nodes": [
            {"name": "root", "children": [1]},
            {"name": "spine", "translation": [0.0, 1.0, 0.0], "children": [2]},
            {"name": "arm", "translation": [0.0, 0.5, 0.0]},
            {"name": "body", "mesh": 0, "skin": 0}
        ],
        "skins": [{"joints": [0, 1, 2]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": pos, "JOINTS_0": joints, "WEIGHTS_0": weights}, "indices": idx}]}],
        "animations": anims,
        "buffers": [{"uri": "m.bin", "byteLength": bin.len()}],
        "bufferViews": views,
        "accessors": accessors,
    });
    let p = dir.join("m.gltf");
    std::fs::write(&p, serde_json::to_string(&gltf).unwrap()).unwrap();
    p.to_string_lossy().to_string()
}

/// idle (1 s, spine still), walk (1 s: root 0 -> 1 m along z, spine 0 -> 20 deg), run (0.5 s: root 0 ->
/// 1.5 m, spine 40 -> 60 deg), wave (1 s: arm 90 deg about x), turn (1 s: root yaw 0 -> 90 deg),
/// jump (0.5 s: root up 1 m).
fn model() -> Model {
    let path = write_model(
        "std",
        &[
            ("idle", vec![(1, "rotation", vec![0.0, 1.0], vec![qx(0.0), qx(0.0)])]),
            ("walk", vec![(0, "translation", vec![0.0, 1.0], vec![[0.0; 4], [0.0, 0.0, 1.0, 0.0]]), (1, "rotation", vec![0.0, 1.0], vec![qx(0.0), qx(20.0)])]),
            ("run", vec![(0, "translation", vec![0.0, 0.5], vec![[0.0; 4], [0.0, 0.0, 1.5, 0.0]]), (1, "rotation", vec![0.0, 0.5], vec![qx(40.0), qx(60.0)])]),
            ("wave", vec![(2, "rotation", vec![0.0, 1.0], vec![qx(90.0), qx(90.0)])]),
            ("turn", vec![(0, "rotation", vec![0.0, 0.5, 1.0], vec![qy(0.0), qy(45.0), qy(90.0)])]),
            ("jump", vec![(0, "translation", vec![0.0, 0.5], vec![[0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 0.0, 0.0]])]),
        ],
    );
    crate::anim::load(&path).unwrap()
}

fn inst(m: &Model, g: Value) -> GraphInst {
    let g = parse(&g).unwrap_or_else(|e| panic!("{e}"));
    GraphInst::new(Arc::new(bind(&g, m).unwrap_or_else(|e| panic!("{e}"))))
}

fn spine_deg(p: &[Trs]) -> f32 {
    let (axis, a) = p[1].r.to_axis_angle();
    a.to_degrees() * axis.x.signum()
}

fn run_for(g: &mut GraphInst, m: &Model, secs: f32, dt: f32, out: &mut Vec<Trs>) -> Vec<String> {
    let mut ev = vec![];
    let n = (secs / dt).round() as usize;
    for _ in 0..n {
        g.update(m, dt, out);
        ev.extend(g.events.iter().map(|e| e.0.clone()));
    }
    ev
}

fn set(g: &mut GraphInst, name: &str, v: Value) {
    let mut m = Map::new();
    m.insert(name.into(), v);
    g.read_params(&m);
}

#[test]
fn node_names_and_clip_sampling() {
    let m = model();
    assert_eq!(m.names[..3], ["root", "spine", "arm"]);
    assert_eq!(def::node_by_name(&m, "spine").unwrap(), 1);
    assert!(def::node_by_name(&m, "spin").unwrap_err().contains("did you mean 'spine'"));
    let mut g = inst(&m, json!({"node": {"type": "clip", "clip": "walk"}}));
    let mut out = vec![];
    g.update(&m, 0.0, &mut out);
    g.update(&m, 0.5, &mut out);
    assert_eq!(out, m.pose(m.clip("walk"), 0.5));
    assert!((spine_deg(&out) - 10.0).abs() < 0.01);
}

#[test]
fn blend_space_weights() {
    assert_eq!(weights_1d(&[0.0, 1.4, 4.0], -1.0), vec![1.0, 0.0, 0.0]);
    assert_eq!(weights_1d(&[0.0, 1.4, 4.0], 9.0), vec![0.0, 0.0, 1.0]);
    let w = weights_1d(&[0.0, 1.4, 4.0], 2.7);
    assert!((w[1] - 0.5).abs() < 1e-5 && (w[2] - 0.5).abs() < 1e-5);
    // cartesian: on a sample it plays alone; between two it is shared; weights sum to 1
    let pts = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]];
    for (i, p) in pts.iter().enumerate() {
        for dir in [false, true] {
            let w = weights_2d(&pts, *p, dir);
            assert!((w[i] - 1.0).abs() < 1e-4, "{p:?} {dir}: {w:?}");
        }
    }
    let w = weights_2d(&pts, [0.0, 0.5], false);
    assert!((w[0] - 0.5).abs() < 1e-4 && (w[1] - 0.5).abs() < 1e-4, "{w:?}");
    // directional: half way round between forward and right at full speed, the idle has no share
    let a = 45f32.to_radians();
    let w = weights_2d(&pts, [a.sin(), a.cos()], true);
    assert!(w[0] < 0.05 && (w[1] - w[2]).abs() < 1e-3 && w[1] > 0.4, "{w:?}");
    for p in [[0.3, 0.2], [-0.7, 0.9], [2.0, 2.0]] {
        for dir in [false, true] {
            let s: f32 = weights_2d(&pts, p, dir).iter().sum();
            assert!((s - 1.0).abs() < 1e-4);
        }
    }
}

#[test]
fn blend1d_mixes_and_keeps_feet_in_phase() {
    let m = model();
    let graph = json!({"params": {"speed": 0.0}, "node": {"type": "blend1d", "param": "speed", "children": [{"at": 0, "node": "idle"}, {"at": 1, "node": "walk"}, {"at": 3, "node": "run"}]}});
    let mut g = inst(&m, graph.clone());
    let mut out = vec![];
    set(&mut g, "speed", json!(1.0));
    g.update(&m, 0.0, &mut out);
    assert!(spine_deg(&out).abs() < 0.01, "walk at its start");
    // half walk, half run: walk (1 s) and run (0.5 s) run at the mean length 0.75 s and stay in phase
    set(&mut g, "speed", json!(2.0));
    for _ in 0..7 {
        g.update(&m, 0.1, &mut out);
    }
    let st = g.state_json(&m);
    let ch = &st["layers"][0]["children"];
    let (nw, nr) = (ch[1]["normalized_time"].as_f64().unwrap(), ch[2]["normalized_time"].as_f64().unwrap());
    assert!((nw - nr).abs() < 1e-4, "in phase: {nw} {nr}");
    assert!((nw - 0.7 / 0.75).abs() < 1e-3, "{nw}");
    // and the pose is between walk's and run's at that phase
    let want = (20.0 * nw as f32 + (40.0 + 20.0 * nr as f32)) * 0.5;
    assert!((spine_deg(&out) - want).abs() < 0.5, "{} vs {want}", spine_deg(&out));
    // without sync each child keeps its own clock
    let mut graph2 = graph;
    graph2["node"]["sync"] = json!(false);
    let mut g = inst(&m, graph2);
    set(&mut g, "speed", json!(2.0));
    g.update(&m, 0.0, &mut out);
    for _ in 0..3 {
        g.update(&m, 0.1, &mut out);
    }
    let ch = g.state_json(&m)["layers"][0]["children"].clone();
    assert!((ch[1]["time"].as_f64().unwrap() - 0.3).abs() < 1e-4 && (ch[2]["time"].as_f64().unwrap() - 0.3).abs() < 1e-4);
}

fn locomotion() -> Value {
    json!({
        "params": {"speed": 0.0, "jump": "trigger", "dead": false},
        "node": {"type": "machine", "start": "move",
            "states": {
                "move": {"type": "blend1d", "param": "speed", "children": [{"at": 0, "node": "idle"}, {"at": 1, "node": "walk"}]},
                "jump": {"type": "clip", "clip": "jump", "loop": false},
                "dead": "wave"
            },
            "transitions": [
                {"from": "move", "to": "jump", "when": "jump", "duration": 0.2, "curve": "linear"},
                {"from": "jump", "to": "move", "exit_time": 1.0, "duration": 0.1},
                {"from": "*", "to": "dead", "when": "dead", "duration": 0, "priority": 5}
            ]}
    })
}

#[test]
fn state_machine_transitions_triggers_and_exit_time() {
    let m = model();
    let mut g = inst(&m, locomotion());
    let mut out = vec![];
    g.update(&m, 0.1, &mut out);
    assert_eq!(g.state(), "move");
    set(&mut g, "jump", json!(true));
    g.update(&m, 0.1, &mut out);
    assert_eq!(g.state(), "jump");
    let jump = g.graph.param("jump").unwrap();
    assert_eq!(g.consumed, vec![jump], "the trigger is used up");
    assert_eq!(g.params[jump], 0.0);
    // a linear 0.2 s cross-fade: half way after 0.1 s
    let st = g.state_json(&m);
    let tr = &st["layers"][0]["transition"];
    assert_eq!(tr["from"], "move");
    assert!((tr["progress"].as_f64().unwrap() - 0.5).abs() < 1e-4, "{tr}");
    let states = st["layers"][0]["states"].as_array().unwrap();
    assert!((states[0]["weight"].as_f64().unwrap() - 0.5).abs() < 1e-4 && (states[1]["weight"].as_f64().unwrap() - 0.5).abs() < 1e-4);
    g.update(&m, 0.1, &mut out);
    assert!(g.state_json(&m)["layers"][0]["transition"].is_null(), "done after 0.2 s");
    // the jump clip (0.5 s, not looping) ends, and exit_time 1.0 brings it back
    run_for(&mut g, &m, 0.3, 0.1, &mut out);
    g.update(&m, 0.05, &mut out);
    assert_eq!(g.state(), "move");
    // any-state transition with the highest priority, at once (duration 0)
    set(&mut g, "dead", json!(true));
    set(&mut g, "jump", json!(true));
    g.update(&m, 0.1, &mut out);
    assert_eq!(g.state(), "dead");
    assert!(g.state_json(&m)["layers"][0]["transition"].is_null());
    g.update(&m, 0.1, &mut out);
    assert_eq!(g.state(), "dead", "an any-state transition does not restart its own state");
    assert!(g.params[jump] > 0.5, "the jump trigger waits: no transition used it");
}

#[test]
fn nested_machines_report_their_path() {
    let m = model();
    let mut g = inst(&m, json!({"params": {"t": "trigger"}, "node": {"type": "machine", "start": "air", "states": {
        "air": {"type": "machine", "start": "rise", "states": {"rise": "jump", "fall": "idle"}, "transitions": [{"from": "rise", "to": "fall", "exit_time": 0.5, "duration": 0}]},
        "ground": "walk"}, "transitions": [{"from": "air", "to": "ground", "when": "t"}]}}));
    let mut out = vec![];
    g.update(&m, 0.1, &mut out);
    assert_eq!(g.state(), "air/rise");
    run_for(&mut g, &m, 0.3, 0.1, &mut out);
    assert_eq!(g.state(), "air/fall");
}

#[test]
fn match_phase_starts_the_target_in_step() {
    let m = model();
    let mut g = inst(&m, json!({"params": {"fast": false}, "node": {"type": "machine", "start": "walk", "states": {"walk": "walk", "run": "run"},
        "transitions": [{"from": "walk", "to": "run", "when": "fast", "duration": 0.2, "match_phase": true}]}}));
    let mut out = vec![];
    run_for(&mut g, &m, 0.4, 0.1, &mut out);
    set(&mut g, "fast", json!(true));
    g.update(&m, 0.0, &mut out);
    let run = &g.state_json(&m)["layers"][0]["states"][1]["node"];
    assert!((run["normalized_time"].as_f64().unwrap() - 0.4).abs() < 1e-3, "{run}");
}

#[test]
fn events_fire_once_per_loop_across_the_wrap() {
    let m = model();
    let mut g = inst(&m, json!({"node": "walk", "events": {"walk": [{"name": "foot_l", "time": 0.0}, {"name": "foot_r", "time": 0.5}, {"name": "late", "time": 0.95}]}}));
    let mut out = vec![];
    // 0.3 s steps do not divide the 1 s clip: wraps land between keys
    let ev = run_for(&mut g, &m, 9.9, 0.3, &mut out);
    let count = |n: &str| ev.iter().filter(|e| *e == n).count();
    // 33 frames = 9.9 s: foot_l at 0 (the start), 1, 2...9 = 10; foot_r at 0.5...9.5 = 10; late at 0.95..8.95 = 9
    assert_eq!((count("foot_l"), count("foot_r"), count("late")), (10, 10, 9), "{ev:?}");
    // backwards play fires them too
    let mut g = inst(&m, json!({"node": {"type": "clip", "clip": "walk", "speed": -1, "events": {"mid": 0.5}}}));
    let ev = run_for(&mut g, &m, 3.0, 0.25, &mut out);
    assert_eq!(ev.len(), 3, "{ev:?}");
}

#[test]
fn events_come_from_the_dominant_clip_only() {
    let m = model();
    let mut g = inst(&m, json!({"params": {"speed": 0.0}, "events": {"walk": {"step": 0.5}, "run": {"step": 0.25}},
        "node": {"type": "blend1d", "param": "speed", "children": [{"at": 1, "node": "walk"}, {"at": 3, "node": "run"}]}}));
    let mut out = vec![];
    set(&mut g, "speed", json!(1.5)); // walk 75%
    let ev = run_for(&mut g, &m, 4.0, 0.05, &mut out);
    // the synced pair runs at 0.875 s a pass: one step a pass from walk, none doubled by run
    let passes = 4.0 / 0.875;
    assert!((ev.len() as f32 - passes).abs() <= 1.0, "{} vs {passes}: {ev:?}", ev.len());
    assert!(g.events.iter().all(|e| e.1 == "walk"));
}

#[test]
fn root_motion_is_extracted_and_the_pose_stays_in_place() {
    let m = model();
    let mut g = inst(&m, json!({"node": "walk", "root_motion": "in_place"}));
    let mut out = vec![];
    let mut total = Vec3::ZERO;
    for _ in 0..25 {
        g.update(&m, 0.1, &mut out);
        total += g.motion.t;
        assert!(out[0].t.z.abs() < 1e-5, "the root stays where it stands: {:?}", out[0].t);
    }
    // 2.5 s of a clip that walks 1 m a second, across two wraps (the first frame only starts it)
    assert!((total.z - 2.4).abs() < 1e-3, "{total:?}");
    assert_eq!(g.state_json(&m)["root_motion"]["node"], "root");
    // yaw: the turn clip turns 90 degrees a pass; the pose keeps its heading
    let mut g = inst(&m, json!({"node": "turn", "root_motion": {"node": "root", "mode": "apply"}}));
    let mut yaw = 0.0;
    for _ in 0..11 {
        g.update(&m, 0.1, &mut out);
        yaw += g.motion.yaw;
        assert!(yaw_of(out[0].r).abs() < 1e-4);
    }
    assert!((yaw.to_degrees() - 90.0).abs() < 0.1, "{}", yaw.to_degrees());
    // blending walk and run: in sync, a pass of the pair is 0.75 s and covers 0.5 * 1 m + 0.5 * 1.5 m
    let mut g = inst(&m, json!({"params": {"speed": 2.0}, "root_motion": true, "node": {"type": "blend1d", "param": "speed", "children": [{"at": 1, "node": "walk"}, {"at": 3, "node": "run"}]}}));
    let mut total = 0.0;
    g.update(&m, 0.01, &mut out);
    for _ in 0..100 {
        g.update(&m, 0.01, &mut out);
        total += g.motion.t.z;
    }
    assert!((total - 1.25 / 0.75).abs() < 0.02, "{total}");
    // without root motion the root moves in the pose as authored
    let mut g = inst(&m, json!({"node": "walk"}));
    g.update(&m, 0.0, &mut out);
    g.update(&m, 0.5, &mut out);
    assert!((out[0].t.z - 0.5).abs() < 1e-5 && g.motion == Motion::default());
}

#[test]
fn layers_masks_and_additive() {
    let m = model();
    let w = |p: &[Trs]| p[2].r.to_axis_angle().1.to_degrees();
    // wave on the arm only, over walk, by a parameter
    let mut g = inst(&m, json!({"params": {"wave": 1.0}, "layers": [{"name": "base", "node": "walk"}, {"name": "wave", "node": "wave", "weight": "wave", "mask": "arm"}]}));
    let mut out = vec![];
    g.update(&m, 0.0, &mut out);
    g.update(&m, 0.5, &mut out);
    assert!((w(&out) - 90.0).abs() < 0.01, "the arm waves");
    assert!((spine_deg(&out) - 10.0).abs() < 0.01, "the spine still walks");
    set(&mut g, "wave", json!(0.5));
    g.update(&m, 0.0, &mut out);
    assert!((w(&out) - 45.0).abs() < 0.01, "half weight");
    // a mask from the spine down that leaves out the arm
    let mut g = inst(&m, json!({"layers": [{"node": "idle"}, {"node": "run", "mask": {"include": ["spine"], "exclude": ["arm"]}}]}));
    g.update(&m, 0.0, &mut out);
    assert!((spine_deg(&out) - 40.0).abs() < 0.01 && out[0].t.z.abs() < 1e-6, "spine from run, root from idle");
    assert!(def::mask_weights(&m, &["spine".into()], &["arm".into()]).unwrap() == vec![0.0, 1.0, 0.0, 0.0]);
    // additive: run's difference from its first frame (spine +40 -> +60) added onto walk
    let mut g = inst(&m, json!({"layers": [{"node": "walk"}, {"node": {"type": "clip", "clip": "run"}, "mode": "additive"}]}));
    g.update(&m, 0.0, &mut out);
    g.update(&m, 0.25, &mut out); // walk 5 deg, run 50 deg (+10 over its first frame)
    assert!((spine_deg(&out) - 15.0).abs() < 0.05, "{}", spine_deg(&out));
    // a blend node does the same inside a tree, with an explicit reference
    let mut g = inst(&m, json!({"node": {"type": "blend", "base": "walk", "top": "run", "mode": "additive", "reference": {"clip": "idle", "time": 0}, "weight": 0.5}}));
    g.update(&m, 0.0, &mut out);
    assert!((spine_deg(&out) - 20.0).abs() < 0.05, "0 + 0.5 * 40: {}", spine_deg(&out));
}

#[test]
fn json_errors_say_where_and_suggest() {
    let e = |g: Value| parse(&g).unwrap_err();
    assert!(e(json!({"node": {"type": "blnd1d"}})).contains("graph.node.type: unknown node type 'blnd1d' (did you mean 'blend1d'?)"));
    assert!(e(json!({"nod": "walk"})).contains("unknown key 'nod' (did you mean 'node'?)"));
    assert!(e(json!({"params": {"speed": 0}, "node": {"type": "blend1d", "param": "sped", "children": [{"at": 0, "node": "idle"}]}})).contains("unknown parameter 'sped' (did you mean 'speed'?)"));
    let mut g = locomotion();
    g["node"]["transitions"][0]["to"] = json!("jmp");
    assert!(e(g).contains("graph.node.transitions[0].to: unknown state 'jmp' (did you mean 'jump'?)"));
    let mut g = locomotion();
    g["node"]["transitions"][0]["when"] = json!("jump > 1");
    assert!(e(g).contains("is a trigger"));
    let mut g = locomotion();
    g["node"].as_object_mut().unwrap().remove("start");
    assert!(e(g).contains("needs \"start\""));
    let mut g = locomotion();
    g["node"]["transitions"][1].as_object_mut().unwrap().remove("exit_time");
    assert!(e(g).contains("would fire every frame"));
    assert!(e(json!({"params": {"x": "bogus"}, "node": "a"})).contains("graph.params.x"));
    assert!(e(json!({"layers": [{"node": "a", "weight": 0.5}]})).contains("first layer is the base"));
    assert!(e(json!({"node": "a", "root_motion": "aply"})).contains("did you mean 'apply'"));
    // against a model: clip and bone names
    let m = model();
    let b = |g: Value| bind(&parse(&g).unwrap(), &m).unwrap_err();
    assert!(b(json!({"node": "wlak"})).contains("graph.node.clip: unknown clip 'wlak' (did you mean 'walk'?)"));
    assert!(b(json!({"layers": [{"node": "idle"}, {"node": "wave", "mask": "amr"}]})).contains("unknown bone 'amr' (did you mean 'arm'?)"));
    assert!(b(json!({"node": {"clip": "walk", "events": {"x": 3.0}}})).contains("past the end"));
    // conditions written as text
    let g = parse(&json!({"params": {"s": 0, "g": true}, "node": {"type": "machine", "start": "a", "states": {"a": "x", "b": "y"},
        "transitions": [{"from": "a", "to": "b", "when": ["s >= 1.5", "!g"]}]}})).unwrap();
    let def::Node::Machine(mm) = &g.layers[0].node else { panic!() };
    let (si, gi) = (g.param("s").unwrap(), g.param("g").unwrap());
    assert_eq!(mm.transitions[0].when, vec![def::Cond::Cmp(si, def::Op::Ge, 1.5), def::Cond::Bool(gi, false)]);
}

#[test]
fn the_worked_example_in_the_docs_is_valid() {
    let doc = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/docs/ANIMATION_GRAPHS.md")).unwrap();
    let start = doc.find("```json\n").expect("a json block") + 8;
    let end = start + doc[start..].find("```").unwrap();
    let v: Value = serde_json::from_str(&doc[start..end]).unwrap();
    let g = parse(&v).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(g.layers.len(), 2);
}

#[test]
fn graphs_and_params_round_trip_through_a_scene() {
    let m = model();
    let mut e = crate::scene::Entity { mesh: "fox.glb".into(), anim_graph: locomotion(), ..Default::default() };
    e.anim_params.insert("speed".into(), json!(0.75));
    let saved = serde_json::to_string(&e).unwrap();
    assert!(saved.contains("\"anim_graph\"") && saved.contains("\"anim_params\""));
    let back: crate::scene::Entity = serde_json::from_str(&saved).unwrap();
    assert_eq!(back.anim_graph, e.anim_graph);
    assert_eq!(back.anim_params, e.anim_params);
    // the loaded entity's graph runs with its saved parameters
    let mut lib = Library::default();
    let mut g = GraphInst::new(lib.compile("fox.glb", &m, &back.anim_graph).unwrap());
    g.read_params(&back.anim_params);
    let mut out = vec![];
    g.update(&m, 0.0, &mut out);
    g.update(&m, 0.5, &mut out);
    assert_eq!(g.params_json()["speed"], json!(0.75));
    assert!((spine_deg(&out) - 0.75 * 10.0).abs() < 0.5, "{}", spine_deg(&out));
    // entities without a graph do not write the fields
    let plain = serde_json::to_string(&crate::scene::Entity::default()).unwrap();
    assert!(!plain.contains("anim_graph") && !plain.contains("anim_params"));
    // named graphs are resolved from the library
    lib.graphs.insert("loco".into(), locomotion());
    assert_eq!(lib.resolve(&json!("loco")).unwrap(), locomotion());
    assert!(lib.resolve(&json!("lcoo")).unwrap_err().contains("did you mean 'loco'"));
}

#[test]
fn parameters_are_checked_by_kind() {
    let m = model();
    let g = inst(&m, locomotion());
    let gr = &g.graph;
    let (speed, dead) = (gr.param("speed").unwrap(), gr.param("dead").unwrap());
    assert_eq!(gr.param_value(speed, &json!(2.5)).unwrap(), 2.5);
    assert!(gr.param_value(speed, &json!("fast")).unwrap_err().contains("float"));
    assert_eq!(gr.param_value(dead, &json!(true)).unwrap(), 1.0);
    assert!(gr.param_value(dead, &json!("x")).unwrap_err().contains("true or false"));
    assert!(gr.unknown_param("sped").contains("did you mean 'speed'"));
}
