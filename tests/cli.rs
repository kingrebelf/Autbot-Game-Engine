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
    let text = out.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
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
