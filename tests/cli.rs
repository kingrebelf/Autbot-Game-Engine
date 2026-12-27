//! Integration tests that drive the real binary.
//!
//! The first group needs no GPU and always runs. The second group boots the
//! engine and renders, so it only runs when AUTBOT_GPU_TESTS=1 is set:
//!
//!     set AUTBOT_GPU_TESTS=1 && cargo test --release
//!
//! GPU tests use ports 47200+ so they never touch a game that is being played.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn exe() -> &'static str {
    env!("CARGO_BIN_EXE_autbot")
}
fn root() -> &'static str {
    env!("CARGO_MANIFEST_DIR")
}
fn run(args: &[&str]) -> (i32, String, String) {
    let o = Command::new(exe()).args(args).current_dir(root()).stdin(Stdio::null()).output().expect("run autbot");
    (o.status.code().unwrap_or(-1), String::from_utf8_lossy(&o.stdout).into_owned(), String::from_utf8_lossy(&o.stderr).into_owned())
}
fn gpu() -> bool {
    let on = std::env::var("AUTBOT_GPU_TESTS").map(|v| v == "1").unwrap_or(false);
    if !on {
        eprintln!("skipped: set AUTBOT_GPU_TESTS=1 to run GPU tests");
    }
    on
}
fn tmp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("autbot_test_{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d.join(name)
}

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn rpc(port: u16, body: &Value) -> Value {
    let mut s = TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
    let b = body.to_string();
    write!(s, "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let (head, text) = out.split_once("\r\n\r\n").unwrap_or(("", ""));
    // long replies come in chunks: "<hex length>\r\n<data>\r\n" ... "0\r\n\r\n"
    let joined;
    let text = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        let (mut rest, mut body) = (text, String::new());
        while let Some((len, tail)) = rest.split_once("\r\n") {
            let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
            if n == 0 || tail.len() < n {
                break;
            }
            body.push_str(&tail[..n]);
            rest = tail[n..].trim_start_matches("\r\n");
        }
        joined = body;
        joined.as_str()
    } else {
        text
    };
    let start = text.find(['{', '[']).unwrap_or(0);
    let end = text.rfind(['}', ']']).map(|i| i + 1).unwrap_or(text.len());
    serde_json::from_str(&text[start..end]).unwrap_or_else(|e| panic!("bad reply ({e}): {out}"))
}
fn call(port: u16, method: &str, params: Value) -> Value {
    rpc(port, &json!({"method": method, "params": params}))
}
fn wait_for_port(port: u16) {
    let t = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(t.elapsed() < Duration::from_secs(60), "engine did not start on port {port}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------- no GPU needed

/// A lost graphics card ends the engine with its reason, also when the engine itself no longer moves.
#[test]
fn a_lost_card_ends_the_engine_with_its_reason() {
    let ends = |how: &str| {
        let dir = tmp(&format!("card_{how}"));
        std::fs::create_dir_all(&dir).unwrap();
        let t = Instant::now();
        let mut c = Kill(Command::new(exe()).arg("version").env("AUTBOT_TEST_CARD_LOST", how).current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("run autbot"));
        let code = loop {
            if let Some(s) = c.0.try_wait().unwrap() {
                break s.code();
            }
            assert!(t.elapsed() < Duration::from_secs(60), "{how}: still running");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(code, Some(1), "{how}");
        let said = std::fs::read_to_string(dir.join("autbot_crash.log")).unwrap();
        assert!(said.contains("The graphics card was lost"), "{how}: {said}");
    };
    std::thread::scope(|s| {
        s.spawn(|| ends("panic"));
        s.spawn(|| ends("hang"));
    });
}

#[test]
fn help_lists_commands_and_controls() {
    let (code, out, _) = run(&["--help"]);
    assert_eq!(code, 0);
    for word in ["play", "headless", "mcp", "call", "tools", "shot", "bench", "--preset", "--port", "F1", "Esc"] {
        assert!(out.contains(word), "--help does not mention {word}");
    }
}

#[test]
fn bad_arguments_are_explained() {
    let (code, _, err) = run(&["frobnicate"]);
    assert_eq!(code, 2);
    assert!(err.contains("unknown command"));
    let (code, _, err) = run(&["shot", "--sizee", "3"]);
    assert_eq!(code, 2);
    assert!(err.contains("--size"), "no suggestion in: {err}");
    let (code, _, err) = run(&["headless", "--size", "bigxsmall"]);
    assert_eq!(code, 2, "{err}");
    let (code, _, err) = run(&["headless", "--preset", "insane"]);
    assert_eq!(code, 2, "{err}");
}

#[test]
fn tools_listing_is_valid_json_and_markdown_is_current() {
    let (code, out, _) = run(&["tools"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(&out).expect("tools prints JSON");
    let tools = v["tools"].as_array().expect("tools array");
    assert!(tools.len() >= 40);
    for t in tools {
        assert!(t["name"].is_string() && t["description"].is_string() && t["input_schema"]["type"] == "object", "{t}");
    }
    let (code, md, _) = run(&["tools", "--markdown"]);
    assert_eq!(code, 0);
    let disk = std::fs::read_to_string(format!("{}/docs/tools-reference.md", root())).unwrap().replace("\r\n", "\n");
    assert_eq!(md.replace("\r\n", "\n").trim(), disk.trim(), "run: autbot tools --markdown > docs/tools-reference.md");
}

#[test]
fn call_without_an_engine_says_how_to_start_one() {
    let (code, _, err) = run(&["call", "get_state", "--port", "47199"]);
    assert_eq!(code, 1);
    assert!(err.contains("headless"), "{err}");
    let (code, _, err) = run(&["call", "get_state", "{not json", "--port", "47199"]);
    assert_ne!(code, 0);
    assert!(err.to_lowercase().contains("json"), "{err}");
}

#[test]
fn mcp_handshake_and_tool_list_work_without_an_engine() {
    let mut c = Command::new(exe())
        .args(["mcp", "--port", "47198"])
        .current_dir(root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = c.stdin.take().unwrap();
    let mut lines = BufReader::new(c.stdout.take().unwrap()).lines();
    let mut ask = |msg: &str| -> Value {
        writeln!(stdin, "{msg}").unwrap();
        stdin.flush().unwrap();
        serde_json::from_str(&lines.next().expect("reply").unwrap()).expect("JSON reply")
    };
    let r = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#);
    assert_eq!(r["result"]["protocolVersion"], "2024-11-05");
    assert!(r["result"]["capabilities"]["tools"].is_object());
    let r = ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#);
    let tools = r["result"]["tools"].as_array().unwrap();
    assert!(tools.iter().any(|t| t["name"] == "screenshot"));
    assert!(tools.iter().all(|t| t["inputSchema"]["type"] == "object"));
    let r = ask("{oops");
    assert_eq!(r["error"]["code"], -32700);
    let r = ask(r#"{"jsonrpc":"2.0","id":3,"method":"nope"}"#);
    assert_eq!(r["error"]["code"], -32601);
    drop(ask);
    drop(stdin);
    let t = Instant::now();
    loop {
        if c.try_wait().unwrap().is_some() {
            break;
        }
        if t.elapsed() > Duration::from_secs(10) {
            let _ = c.kill();
            panic!("mcp server did not exit when stdin closed");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

// ---------------------------------------------------------------- GPU

/// Boot, load the vertical slice, render, and check the image is a real picture.
#[test]
fn gpu_shot_of_the_vertical_slice_is_not_blank() {
    if !gpu() {
        return;
    }
    let out = tmp("slice.png");
    let (code, stdout, err) = run(&[
        "shot", "--scene", "scenes/vertical_slice.json", "--preset", "low", "--size", "640x360", "--time", "12", "--hud", "--port", "47201", "--out",
        out.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stdout}\n{err}");
    let img = image::open(&out).expect("png written").to_rgb8();
    assert_eq!((img.width(), img.height()), (640, 360));
    let mut colours = std::collections::HashSet::new();
    let (mut min, mut max) = (255u8, 0u8);
    for p in img.pixels().step_by(7) {
        colours.insert((p[0] >> 3, p[1] >> 3, p[2] >> 3));
        let l = ((p[0] as u32 + p[1] as u32 + p[2] as u32) / 3) as u8;
        min = min.min(l);
        max = max.max(l);
    }
    assert!(colours.len() > 200, "image is nearly one colour ({} colours)", colours.len());
    assert!(max - min > 80, "image has no contrast ({min}..{max})");
}

/// Headless engine: state, entity round trip, scene save/load, error codes.
#[test]
fn gpu_headless_rpc_round_trip() {
    if !gpu() {
        return;
    }
    let port = 47202;
    let child = Command::new(exe())
        .args(["headless", "--scene", "scenes/vertical_slice.json", "--preset", "low", "--size", "640x360", "--port", &port.to_string()])
        .current_dir(root())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Kill(child);
    wait_for_port(port);

    let st = call(port, "get_state", json!({}));
    assert_eq!(st["ok"], true, "{st}");
    let before = st["result"]["entities"].as_u64().unwrap();
    assert!(before > 0, "vertical slice should have entities");

    let r = call(port, "spawn_entity", json!({"mesh": "cube", "position": [10, 1, 10], "snap_to_ground": true, "name": "t", "tags": ["test"]}));
    let id = r["result"]["id"].as_u64().expect("id");
    let e = call(port, "get_entity", json!({"id": id}));
    assert_eq!(e["result"]["name"], "t");

    let scene = tmp("round_trip.json");
    let path = scene.to_str().unwrap();
    assert_eq!(call(port, "save_scene", json!({"path": path}))["ok"], true);
    assert_eq!(call(port, "delete_entities", json!({"filter": {"tag": "test"}}))["ok"], true);
    assert_eq!(call(port, "get_state", json!({}))["result"]["entities"], before);
    let l = call(port, "load_scene", json!({"path": path}));
    assert_eq!(l["ok"], true, "{l}");
    assert_eq!(call(port, "get_state", json!({}))["result"]["entities"], before + 1);
    let q = call(port, "query_entities", json!({"tag": "test"}));
    assert_eq!(q["result"]["total"].as_u64(), Some(1), "{q}");

    // errors keep their codes and never take the engine down
    assert_eq!(call(port, "nope", json!({}))["code"], -32601);
    assert_eq!(call(port, "wait", json!({"seconds": "x"}))["code"], -32602);
    assert_eq!(call(port, "get_entity", json!({"id": 999999}))["code"], -32000);
    assert_eq!(call(port, "set_settings", json!({"msaa": 3}))["ok"], false);
    let j = rpc(port, &json!({"jsonrpc": "2.0", "id": 5, "method": "get_state"}));
    assert_eq!(j["id"], 5);
    assert!(j["result"].is_object());

    // a screenshot through the API, with real HUD numbers
    let png = tmp("api.png");
    let s = call(port, "screenshot", json!({"width": 320, "height": 200, "hud": true, "path": png.to_str().unwrap()}));
    assert_eq!(s["ok"], true, "{s}");
    assert!(std::fs::metadata(&png).unwrap().len() > 2000);
    let p = call(port, "profile", json!({"frames": 5, "warmup": 1, "width": 320, "height": 200}));
    assert!(p["result"]["render"]["draw_calls"].as_u64().unwrap_or(0) > 0, "render stats are empty: {p}");
}

/// The simulation core through the tools: the clock, bodies from physical values,
/// gravity, floating and sinking entities, and a player that swims, dives and surfaces.
#[test]
fn gpu_simulation_core() {
    if !gpu() {
        return;
    }
    let port = 47203;
    let child = Command::new(exe())
        .args(["headless", "--preset", "low", "--size", "320x200", "--port", &port.to_string()])
        .current_dir(root())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = Kill(child);
    wait_for_port(port);
    let ok = |v: Value| -> Value {
        assert_eq!(v["ok"], true, "{v}");
        v["result"].clone()
    };
    let num = |v: &Value| v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    let close = |a: f64, b: f64, rel: f64| (a - b).abs() <= rel * b.abs();

    // ---- the clock runs by default, can be frozen, sped up, and given a day length
    let st = ok(call(port, "get_state", json!({})));
    assert_eq!(st["clock"]["running"], true, "{}", st["clock"]);
    assert!(close(num(&st["clock"]["rate"]), 1.0, 1e-9) && close(num(&st["clock"]["day_length_s"]), 86_400.0, 1e-6));
    // from here on only `step` advances the simulation, so every number is exact
    ok(call(port, "set_paused", json!({"paused": true})));
    ok(call(port, "set_settings", json!({"time_scale": 0, "time_of_day": 12})));
    ok(call(port, "step", json!({"seconds": 5})));
    let sky = ok(call(port, "get_sky", json!({})));
    assert!(close(num(&sky["clock"]["time_of_day"]), 12.0, 1e-6), "frozen clock moved: {}", sky["clock"]);
    assert!(num(&sky["sun"]["elevation_deg"]) > 55.0, "noon sun at {}", sky["sun"]["elevation_deg"]);
    ok(call(port, "set_settings", json!({"time_scale": 3600})));
    ok(call(port, "step", json!({"seconds": 6})));
    let later = ok(call(port, "get_sky", json!({})));
    assert!(close(num(&later["clock"]["time_of_day"]), 18.0, 1e-3), "{}", later["clock"]);
    assert!(num(&later["sun"]["elevation_deg"]).abs() < 6.0, "sunset sun at {}", later["sun"]["elevation_deg"]);
    let az = num(&later["sun"]["azimuth_deg"]);
    assert!(az > 225.0 && az < 315.0, "the sun sets in the west, azimuth {az}");
    ok(call(port, "step", json!({"seconds": 8})));
    let st = ok(call(port, "get_state", json!({})));
    assert!(num(&st["day"]) == 1.0 && close(num(&st["time_of_day"]), 2.0, 1e-3), "day {} time {}", st["day"], st["time_of_day"]);
    assert!(num(&st["sun"]["elevation_deg"]) < -20.0);
    ok(call(port, "set_settings", json!({"time_scale": 1, "day_length_minutes": 24})));
    ok(call(port, "step", json!({"seconds": 60})));
    let st = ok(call(port, "get_state", json!({})));
    assert!(close(num(&st["clock"]["rate"]), 60.0, 1e-9) && close(num(&st["time_of_day"]), 3.0, 1e-3), "{} {}", st["clock"], st["time_of_day"]);
    ok(call(port, "set_settings", json!({"time_scale": 0, "day_length_minutes": 0, "time_of_day": 10})));

    // ---- bodies: consistent, derived, and contradictions refused
    let terra = ok(call(port, "get_body", json!({"body": "Terra"})));
    let ph = &terra["physical"];
    assert!(close(num(&ph["surface_gravity"]), 9.81, 1e-9) && close(num(&ph["day_length"]), 86_400.0, 1e-6), "{ph}");
    let g_const = 6.674e-11;
    assert!(close(num(&ph["mass"]) * g_const / num(&ph["radius"]).powi(2), 9.81, 1e-9));
    assert!(close(num(&ph["escape_velocity"]), (2.0 * 9.81 * num(&ph["radius"])).sqrt(), 1e-9));
    let pebble = ok(call(port, "define_body", json!({"name": "Pebble", "kind": "moon", "parent": "Terra", "radius": 20000, "density": 3000, "orbit": {"period": 36000}, "preset": "moon", "atmosphere": 0, "seed": 5, "day_length": 7200})));
    let expect_g = 4.0 / 3.0 * std::f64::consts::PI * g_const * 3000.0 * 20000.0;
    assert!(close(num(&pebble["physical"]["surface_gravity"]), expect_g, 1e-9), "{}", pebble["physical"]);
    assert!(close(num(&pebble["physical"]["orbit_period"]), 36000.0, 1e-9) && close(num(&pebble["physical"]["day_length"]), 7200.0, 1e-6), "{}", pebble["physical"]);
    let axis = num(&pebble["orbit"]["semi_major_axis"]);
    assert!(close(axis, (g_const * num(&ph["mass"]) * (36000.0f64 / std::f64::consts::TAU).powi(2)).cbrt(), 1e-9), "axis {axis}");
    let bad = call(port, "define_body", json!({"name": "Pebble", "radius": 20000, "mass": 1e18, "surface_gravity": 5}));
    assert!(bad["ok"] == false && bad.to_string().contains("contradict"), "{bad}");
    let bad = call(port, "define_body", json!({"name": "Pebble", "orbit": {"period": 36000, "semi_major_axis": 9.0e6}}));
    assert!(bad["ok"] == false && bad.to_string().contains("Kepler"), "{bad}");
    let bad = call(port, "define_body", json!({"name": "Nowhere", "radius": 20000}));
    assert!(bad["ok"] == false && bad.to_string().contains("orbit"), "{bad}");
    // one value changes that value and keeps the size
    let heavier = ok(call(port, "define_body", json!({"name": "Pebble", "surface_gravity": 2.0})));
    assert!(close(num(&heavier["radius"]), 20000.0, 1e-12) && close(num(&heavier["physical"]["density"]), 3000.0 * 2.0 / expect_g, 1e-9), "{}", heavier["physical"]);
    assert!(close(num(&heavier["orbit"]["semi_major_axis"]), axis, 1e-12), "the orbit stays");
    ok(call(port, "remove_body", json!({"name": "Pebble"})));

    // ---- gravity falls off with distance
    let r = num(&ph["radius"]);
    let g0 = ok(call(port, "gravity_at", json!({"lat": 0, "lon": 0})));
    let g1 = ok(call(port, "gravity_at", json!({"lat": 0, "lon": 0, "alt": r})));
    assert!(close(num(&g0["gravity"]), 9.81, 0.02), "{g0}");
    assert!(close(num(&g1["gravity"]), 9.81 * (r / num(&g1["distance_from_centre"])).powi(2), 1e-3), "{g1}");
    assert!(num(&g1["air_density"]) == 0.0 && num(&g0["air_density"]) > 0.5);

    // ---- find deep water on the equator
    let lons: Vec<[f64; 2]> = (0..7200).map(|i| [0.0, -180.0 + i as f64 * 0.05]).collect();
    let pts = ok(call(port, "query_terrain", json!({"latlon": lons})));
    let sea = num(&st["body"]["sea_level"]);
    let (k, bed) = pts.as_array().unwrap().iter().enumerate().map(|(i, p)| (i, num(&p["height"]))).find(|(_, h)| *h < sea - 8.0 && *h > sea - 60.0).expect("deep water on the equator");
    let lon = -180.0 + k as f64 * 0.05;
    let depth = sea - bed;

    // ---- matter: wood floats, stone sinks, both have weight (on a calm sea: the swell would rock the wood)
    ok(call(port, "set_settings", json!({"wind": 0.0})));
    let spawn = |mesh: &str, material: &str, height: f64| num(&ok(call(port, "spawn_entity", json!({"mesh": mesh, "material": material, "dynamic": true, "lat": 0, "lon": lon, "height": height})))["id"]) as u64;
    let (wood, stone) = (spawn("cube", "wood", depth + 2.0), spawn("cube", "stone", depth + 2.0));
    let w = ok(call(port, "get_entity", json!({"id": wood})));
    assert!(close(num(&w["physics"]["mass"]), 650.0, 1e-9) && close(num(&w["physics"]["weight"]), 650.0 * 9.81, 0.01) && w["physics"]["floats_in_water"] == true, "{}", w["physics"]);
    ok(call(port, "step", json!({"seconds": 40})));
    let w = ok(call(port, "get_entity", json!({"id": wood})));
    let s = ok(call(port, "get_entity", json!({"id": stone})));
    assert!(close(num(&w["physics"]["submerged"]), 0.65, 0.03), "wood floats 65% under: {}", w["physics"]);
    assert!((num(&w["position"][1]) - (sea + 0.5 - 0.65)).abs() < 0.05, "wood at {} (sea {sea})", w["position"][1]);
    assert!(s["physics"]["on_ground"] == true && num(&s["physics"]["submerged"]) == 1.0, "stone lies on the bed: {}", s["physics"]);
    assert!(num(&s["position"][1]) < sea - depth + 3.0, "stone at {} (bed {bed})", s["position"][1]);
    // a push needs a dynamic entity, and changes the velocity by impulse / mass
    let fixed = num(&ok(call(port, "spawn_entity", json!({"mesh": "cube", "lat": 0, "lon": lon, "height": depth + 50.0})))["id"]) as u64;
    let no = call(port, "apply_impulse", json!({"id": fixed, "impulse": [100, 0, 0]}));
    assert!(no["ok"] == false && no.to_string().contains("static"), "{no}");
    let pushed = ok(call(port, "apply_impulse", json!({"id": wood, "impulse": [650, 0, 0]})));
    assert!(close(num(&pushed["velocity"][0]), 1.0, 1e-3), "{pushed}");
    let mass = ok(call(port, "run_script", json!({"source": format!("[get_mass({wood}), get_weight({stone}), gravity_at(0.0)]")})));
    assert!(mass.to_string().contains("650"), "{mass}");
    assert!(ok(call(port, "list_materials", json!({})))["materials"].as_array().unwrap().iter().any(|m| m["name"] == "iron"));
    let bad = call(port, "spawn_entity", json!({"mesh": "cube", "material": "woood"}));
    assert!(bad["ok"] == false && bad.to_string().contains("wood"), "{bad}");

    // ---- the player in water: float, dive, come back up
    let seq = num(&ok(call(port, "poll_events", json!({})))["next_seq"]) as u64;
    ok(call(port, "set_camera", json!({"lat": 0, "lon": lon, "alt": depth - 1.45, "mode": "walk", "pitch": 0})));
    ok(call(port, "step", json!({"seconds": 5})));
    let st = ok(call(port, "get_state", json!({})));
    let pl = &st["player"];
    assert!(pl["in_water"] == true && pl["swimming"] == true && pl["head_under_water"] == false && st["camera"]["underwater"] == false, "floating: {pl} {}", st["camera"]);
    assert!(num(&st["camera"]["water_depth"]) < -0.1, "eyes above the water: {}", st["camera"]);
    ok(call(port, "set_input", json!({"crouch": true})));
    ok(call(port, "step", json!({"seconds": 3})));
    let st = ok(call(port, "get_state", json!({})));
    assert!(st["player"]["head_under_water"] == true && st["camera"]["underwater"] == true && num(&st["camera"]["water_depth"]) > 1.5, "dived: {} {}", st["player"], st["camera"]);
    assert!(num(&st["player"]["height_above_ground"]) >= -0.01, "not through the bed");
    ok(call(port, "set_input", json!({"jump": true})));
    ok(call(port, "step", json!({"seconds": 6})));
    ok(call(port, "set_input", json!({})));
    ok(call(port, "step", json!({"seconds": 2})));
    let st = ok(call(port, "get_state", json!({})));
    assert!(st["player"]["head_under_water"] == false && st["player"]["swimming"] == true && st["camera"]["underwater"] == false, "surfaced: {}", st["player"]);
    let ev = ok(call(port, "poll_events", json!({"since": seq, "types": ["entered_water", "submerged", "surfaced"]})));
    let kinds: Vec<&str> = ev["events"].as_array().unwrap().iter().filter_map(|e| e["type"].as_str()).collect();
    assert_eq!(kinds, ["entered_water", "submerged", "surfaced"], "{ev}");
    // physics presets are settings
    let s = ok(call(port, "set_settings", json!({"physics": "realistic"})));
    assert!(s["player_gravity_scale"] == 1.0 && s["air_drag"] == true && s["time_scale"] == 1.0);
    let s = ok(call(port, "set_settings", json!({"physics": "arcade"})));
    assert!(s["player_gravity_scale"] == 2.0 && s["air_drag"] == false && s["day_length_minutes"] == 20.0);
}
