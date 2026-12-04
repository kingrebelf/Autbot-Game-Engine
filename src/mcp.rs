//! Model Context Protocol server (stdio). Lets Claude Code, Codex or any MCP
//! client drive the engine: `autbot mcp` speaks MCP on stdin/stdout and
//! forwards tool calls to a running engine (starting one if needed).

use crate::api;
use serde_json::{json, Value};
use std::io::{BufRead, Write};

struct Tool {
    name: &'static str,
    method: &'static str,
    description: &'static str,
    schema: fn() -> Value,
}

fn obj(props: Value, required: &[&str]) -> Value {
    json!({"type": "object", "properties": props, "required": required, "additionalProperties": true})
}
fn empty() -> Value {
    obj(json!({}), &[])
}

const TOOLS: &[Tool] = &[
    Tool { name: "describe_engine", method: "describe", description: "Start here. Returns engine overview, coordinate conventions, all API methods, console commands, settings, species, scripting reference and current state.", schema: empty },
    Tool { name: "command", method: "command", description: "Run an in-game console command (e.g. 'fly', 'tp 1200 -800', 'time 18.5', 'preset ultra', 'set tree_distance 5000', 'help').", schema: || obj(json!({"line": {"type": "string"}}), &["line"]) },
    Tool { name: "get_state", method: "get_state", description: "Player position/mode, time of day, FPS, GPU, streaming and render stats.", schema: empty },
    Tool {
        name: "screenshot",
        method: "screenshot",
        description: "Render the world and return the image. Optionally move the camera first (x,z[,y] world metres; yaw/pitch degrees; or look_at [x,y,z]) and set time_of_day. Waits for streaming to finish unless settle=false.",
        schema: || obj(json!({"x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}, "yaw": {"type": "number"}, "pitch": {"type": "number"}, "look_at": {"type": "array", "items": {"type": "number"}}, "time_of_day": {"type": "number"}, "width": {"type": "integer"}, "height": {"type": "integer"}, "hud": {"type": "boolean"}, "settle": {"type": "boolean"}, "path": {"type": "string"}}), &[]),
    },
    Tool { name: "set_camera", method: "set_camera", description: "Move the player/camera: x,y,z (feet position), yaw, pitch (degrees), look_at [x,y,z], mode walk|fly|noclip.", schema: || obj(json!({"x": {"type": "number"}, "y": {"type": "number"}, "z": {"type": "number"}, "yaw": {"type": "number"}, "pitch": {"type": "number"}, "look_at": {"type": "array", "items": {"type": "number"}}, "mode": {"type": "string", "enum": ["walk", "fly", "noclip"]}}), &[]) },
    Tool { name: "set_input", method: "set_input", description: "Hold movement input like a player (forward/right/up in -1..1, run, jump). Combine with wait to play-test. Send all zeros to stop.", schema: || obj(json!({"forward": {"type": "number"}, "right": {"type": "number"}, "up": {"type": "number"}, "run": {"type": "boolean"}, "jump": {"type": "boolean"}}), &[]) },
    Tool { name: "wait", method: "wait", description: "Let the simulation run for N seconds (scripts, physics, streaming).", schema: || obj(json!({"seconds": {"type": "number"}}), &["seconds"]) },
    Tool { name: "query_terrain", method: "query_terrain", description: "Height, slope, forest density and biome at {x,z} or a list of points [[x,z],...].", schema: || obj(json!({"x": {"type": "number"}, "z": {"type": "number"}, "points": {"type": "array"}}), &[]) },
    Tool { name: "edit_terrain", method: "edit_terrain", description: "Terrain edit stamp: kind flatten (to height, also clears vegetation), raise (by height), clear (remove vegetation only). Circle at x,z with radius and falloff.", schema: || obj(json!({"kind": {"type": "string", "enum": ["flatten", "raise", "clear"]}, "x": {"type": "number"}, "z": {"type": "number"}, "radius": {"type": "number"}, "height": {"type": "number"}, "falloff": {"type": "number"}}), &["kind", "x", "z"]) },
    Tool { name: "undo_terrain", method: "undo_terrain", description: "Remove the most recent terrain edit.", schema: empty },
    Tool {
        name: "spawn_entity",
        method: "spawn",
        description: "Create an entity. mesh: cube|sphere|cylinder|cone|plane|tree:<species>|path to .gltf/.glb. position [x,y,z] (with snap_to_ground=true, y is height above ground), rotation [yaw,pitch,roll] deg, scale [x,y,z], color [r,g,b] 0-1, emissive, script (Rhai, fn update(dt)), tags, data (any JSON), name, collider.",
        schema: || obj(json!({"mesh": {"type": "string"}, "name": {"type": "string"}, "position": {"type": "array", "items": {"type": "number"}}, "rotation": {"type": "array", "items": {"type": "number"}}, "scale": {"type": "array", "items": {"type": "number"}}, "color": {"type": "array", "items": {"type": "number"}}, "emissive": {"type": "number"}, "snap_to_ground": {"type": "boolean"}, "script": {"type": "string"}, "tags": {"type": "array", "items": {"type": "string"}}, "data": {}, "collider": {"type": "boolean"}}), &["mesh"]),
    },
    Tool { name: "update_entity", method: "update_entity", description: "Change any fields of an entity by id (same fields as spawn_entity).", schema: || obj(json!({"id": {"type": "integer"}}), &["id"]) },
    Tool { name: "delete_entity", method: "delete_entity", description: "Delete an entity by id.", schema: || obj(json!({"id": {"type": "integer"}}), &["id"]) },
    Tool { name: "get_entity", method: "get_entity", description: "Full JSON of one entity.", schema: || obj(json!({"id": {"type": "integer"}}), &["id"]) },
    Tool { name: "list_entities", method: "list_entities", description: "List entities, optionally filtered by tag.", schema: || obj(json!({"tag": {"type": "string"}}), &[]) },
    Tool { name: "run_script", method: "run_script", description: "Evaluate Rhai code once and return the result. See describe_engine for the scripting API.", schema: || obj(json!({"source": {"type": "string"}}), &["source"]) },
    Tool { name: "set_script", method: "set_script", description: "Install (or replace, or remove with empty source) a named global Rhai script; fn init() runs once, fn update(dt) every frame.", schema: || obj(json!({"name": {"type": "string"}, "source": {"type": "string"}}), &["name", "source"]) },
    Tool { name: "get_settings", method: "get_settings", description: "All render/world settings.", schema: empty },
    Tool { name: "set_settings", method: "set_settings", description: "Change settings, e.g. {\"tree_distance\": 5000, \"time_of_day\": 19} or {\"preset\": \"ultra\"}.", schema: || obj(json!({"preset": {"type": "string", "enum": ["low", "medium", "high", "ultra"]}}), &[]) },
    Tool { name: "census", method: "census", description: "Count streamed vegetation by species around x,z within radius.", schema: || obj(json!({"x": {"type": "number"}, "z": {"type": "number"}, "radius": {"type": "number"}}), &[]) },
    Tool { name: "save_scene", method: "save_scene", description: "Save settings, terrain edits, entities, scripts and player to a JSON file.", schema: || obj(json!({"path": {"type": "string"}}), &["path"]) },
    Tool { name: "load_scene", method: "load_scene", description: "Load a scene from a JSON file path or an inline scene object.", schema: || obj(json!({"path": {"type": "string"}, "scene": {"type": "object"}}), &[]) },
    Tool { name: "get_scene", method: "get_scene", description: "Return the whole scene as JSON.", schema: empty },
    Tool { name: "console_log", method: "console_log", description: "Recent console output, including script logs and errors.", schema: || obj(json!({"lines": {"type": "integer"}}), &[]) },
];

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if c.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

fn ensure_engine(port: u16, headless: bool) -> Result<(), String> {
    if api::health(port) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut cmd = std::process::Command::new(exe);
    if headless {
        cmd.arg("headless");
    }
    cmd.args(["--port", &port.to_string()]);
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    cmd.spawn().map_err(|e| format!("failed to start engine: {e}"))?;
    for _ in 0..240 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if api::health(port) {
            return Ok(());
        }
    }
    Err("engine did not start within 60 s".into())
}

pub fn run(port: u16, headless: bool) -> anyhow::Result<()> {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let id = msg.get("id").cloned();
        let method = msg["method"].as_str().unwrap_or("");
        let result: Option<Result<Value, (i64, String)>> = match method {
            "initialize" => {
                let pv = msg["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18").to_string();
                Some(Ok(json!({
                    "protocolVersion": pv,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": "autbot-engine", "version": crate::engine::VERSION},
                    "instructions": "Autbot Engine: an open-world game engine you control. Call describe_engine first. Use screenshot to see the world; coordinates are metres with +Y up."
                })))
            }
            "notifications/initialized" | "notifications/cancelled" => None,
            "ping" => Some(Ok(json!({}))),
            "tools/list" => Some(Ok(json!({"tools": TOOLS.iter().map(|t| json!({"name": t.name, "description": t.description, "inputSchema": (t.schema)()})).collect::<Vec<_>>()}))),
            "tools/call" => {
                let name = msg["params"]["name"].as_str().unwrap_or("");
                let args = msg["params"].get("arguments").cloned().unwrap_or(json!({}));
                Some(Ok(match TOOLS.iter().find(|t| t.name == name) {
                    None => json!({"content": [{"type": "text", "text": format!("unknown tool {name}")}], "isError": true}),
                    Some(tool) => match ensure_engine(port, headless).and_then(|_| api::call(port, tool.method, args)) {
                        Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                        Ok(v) => {
                            let mut content = vec![json!({"type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default()})];
                            if tool.name == "screenshot" {
                                if let Some(path) = v["path"].as_str() {
                                    if let Ok(bytes) = std::fs::read(path) {
                                        content.push(json!({"type": "image", "data": b64(&bytes), "mimeType": "image/png"}));
                                    }
                                }
                            }
                            json!({"content": content, "isError": false})
                        }
                    },
                }))
            }
            _ if id.is_some() => Some(Err((-32601, format!("method not found: {method}")))),
            _ => None,
        };
        if let (Some(id), Some(r)) = (id, result) {
            let resp = match r {
                Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
                Err((code, m)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": m}}),
            };
            writeln!(stdout, "{resp}")?;
            stdout.flush()?;
        }
    }
    Ok(())
}
