//! Model Context Protocol server (stdio). Lets Claude Code, Codex or any MCP
//! client drive the engine: `autbot mcp` speaks MCP on stdin/stdout and forwards
//! tool calls to a running engine (starting one if needed).
//!
//! The tool list comes from the registry in tools.rs. This file is only the
//! protocol: JSON-RPC 2.0 framing (one message per line), version negotiation,
//! `tools/list`, `tools/call`, and turning screenshots into image content.
//!
//! Nothing but protocol messages may be written to stdout; logs go to stderr.

use crate::api::{self, RpcError};
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Protocol revisions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// Images larger than this are not inlined (the path is still returned).
const MAX_INLINE_IMAGE: u64 = 12 * 1024 * 1024;

const INSTRUCTIONS: &str = "Autbot Engine: an open-world game engine you control. Call describe_engine first. \
Use screenshot to see the world; coordinates are metres with +Y up. Tools check their arguments and explain what is wrong. \
Build with spawn_entity/batch/edit_terrain, test with play_test/assert_state/step, and read console_log or poll_events for script errors.";

pub fn b64(data: &[u8]) -> String {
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

/// Pick the protocol version to answer with: the client's if we speak it, else our newest.
pub fn negotiate(requested: Option<&str>) -> &'static str {
    requested.and_then(|r| PROTOCOL_VERSIONS.iter().copied().find(|v| *v == r)).unwrap_or(PROTOCOL_VERSIONS[0])
}

/// How tool calls reach the engine. A trait so the protocol can be tested without one.
pub trait Backend {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError>;
}

pub struct EngineBackend {
    pub port: u16,
    pub headless: bool,
    /// Extra arguments for an engine we start ourselves (--scene, --preset, --size...).
    pub engine_args: Vec<String>,
    child: Option<std::process::Child>,
}

impl EngineBackend {
    pub fn new(port: u16, headless: bool, engine_args: Vec<String>) -> Self {
        EngineBackend { port, headless, engine_args, child: None }
    }

    fn ensure_engine(&mut self) -> Result<(), RpcError> {
        let unavailable = |m: String| RpcError::new(RpcError::UNAVAILABLE, m);
        if api::health(self.port) {
            return Ok(());
        }
        // did an engine we started die?
        if let Some(c) = self.child.as_mut()
            && let Ok(Some(status)) = c.try_wait() {
                self.child = None;
                log::warn!("the engine exited ({status}); starting it again");
            }
        if self.child.is_none() {
            if api::port_in_use(self.port) {
                return Err(unavailable(format!("port {} is used by another program that is not an Autbot engine. Pick another with: autbot mcp --port <n>", self.port)));
            }
            let exe = std::env::current_exe().map_err(|e| unavailable(format!("cannot find the engine executable: {e}")))?;
            let mut cmd = std::process::Command::new(exe);
            if self.headless {
                cmd.arg("headless");
            }
            cmd.args(["--port", &self.port.to_string()]);
            cmd.args(&self.engine_args);
            // the engine's stdout must not reach ours (it would corrupt the protocol); keep its log on stderr
            // a headless engine watches its standard input, which closes when this process ends for any reason
            // (clients often kill their servers), so it is never left behind; a window is the person's own
            if self.headless {
                cmd.arg("--exit-with-parent").stdin(std::process::Stdio::piped());
            } else {
                cmd.stdin(std::process::Stdio::null());
            }
            cmd.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::inherit());
            self.child = Some(cmd.spawn().map_err(|e| unavailable(format!("failed to start the engine: {e}")))?);
        }
        for _ in 0..480 {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if api::health(self.port) {
                return Ok(());
            }
            if let Some(c) = self.child.as_mut()
                && let Ok(Some(status)) = c.try_wait() {
                    self.child = None;
                    return Err(unavailable(format!("the engine stopped while starting ({status}). Run 'autbot{} --port {}' in a terminal to see why (a missing or outdated GPU driver is the usual cause).", if self.headless { " headless" } else { "" }, self.port)));
                }
        }
        Err(unavailable("the engine did not start within 120 s".into()))
    }
}

impl Backend for EngineBackend {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
        self.ensure_engine()?;
        api::call(self.port, method, params)
    }
}

impl Drop for EngineBackend {
    /// A headless engine we started has no other owner: stop it when the client
    /// goes away. A windowed one is left running for the person at the screen.
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take()
            && self.headless {
                // closing its input asks it to stop
                drop(c.stdin.take());
                for _ in 0..100 {
                    if matches!(c.try_wait(), Ok(Some(_))) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                let _ = c.kill();
                let _ = c.wait();
            }
    }
}

fn tool_result(text: String, is_error: bool) -> Value {
    json!({"content": [{"type": "text", "text": text}], "isError": is_error})
}

fn call_tool(backend: &mut dyn Backend, params: &Value) -> Result<Value, RpcError> {
    let name = params.get("name").and_then(|n| n.as_str()).ok_or_else(|| RpcError::invalid_params("tools/call needs params.name (a string)".into()))?;
    let tool = crate::tools::find(name).ok_or_else(|| {
        let hint = crate::settings::suggest(name, crate::tools::registry().iter().map(|t| t.name)).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
        RpcError::invalid_params(format!("Unknown tool: {name}.{hint}"))
    })?;
    let args = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(a @ Value::Object(_)) => a.clone(),
        Some(_) => return Err(RpcError::invalid_params(format!("{name}: 'arguments' must be an object"))),
    };
    // Bad arguments are reported as a tool result (isError) so the model can read
    // the message and correct itself; they never reach the engine.
    if let Err(m) = tool.validate(&args) {
        return Ok(tool_result(m, true));
    }
    Ok(match backend.call(tool.name, args) {
        Err(e) => tool_result(e.message, true),
        Ok(v) => {
            let text = match &v {
                Value::String(s) => s.clone(),
                other => serde_json::to_string_pretty(other).unwrap_or_default(),
            };
            let mut content = vec![json!({"type": "text", "text": text})];
            if tool.images {
                for path in crate::agent::image_paths(&v) {
                    match std::fs::metadata(&path) {
                        Ok(m) if m.len() > MAX_INLINE_IMAGE => content.push(json!({"type": "text", "text": format!("(image {path} is {} MB, too large to inline; read the file instead)", m.len() / 1024 / 1024)})),
                        _ => match std::fs::read(&path) {
                            Ok(bytes) => content.push(json!({"type": "image", "data": b64(&bytes), "mimeType": if path.to_ascii_lowercase().ends_with(".png") { "image/png" } else { "image/jpeg" }})),
                            Err(e) => content.push(json!({"type": "text", "text": format!("(could not read image {path}: {e})")})),
                        },
                    }
                }
            }
            json!({"content": content, "isError": false})
        }
    })
}

/// Handle one JSON-RPC message. Returns the response, or None for notifications.
fn handle_message(backend: &mut dyn Backend, msg: &Value) -> Option<Value> {
    let reply = |id: Value, r: Result<Value, RpcError>| match r {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err(e) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": e.code, "message": e.message}}),
    };
    let Some(obj) = msg.as_object() else {
        return Some(reply(Value::Null, Err(RpcError::new(RpcError::INVALID_REQUEST, "a message must be a JSON object"))));
    };
    let id = obj.get("id").cloned().filter(|i| !i.is_null());
    let Some(method) = obj.get("method").and_then(|m| m.as_str()) else {
        // a response to something we never asked, or garbage with an id
        return if obj.contains_key("result") || obj.contains_key("error") { None } else { Some(reply(id.unwrap_or(Value::Null), Err(RpcError::new(RpcError::INVALID_REQUEST, "missing 'method'")))) };
    };
    let null = Value::Null;
    let params = obj.get("params").unwrap_or(&null);
    let result = match method {
        "initialize" => {
            let pv = negotiate(params.get("protocolVersion").and_then(|v| v.as_str()));
            Ok(json!({
                "protocolVersion": pv,
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {"name": "autbot-engine", "title": "Autbot Engine", "version": crate::engine::VERSION},
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools": crate::tools::mcp_tools()})),
        "tools/call" => call_tool(backend, params),
        // optional features we do not offer: answer with empty lists so clients that probe them carry on
        "resources/list" => Ok(json!({"resources": []})),
        "resources/templates/list" => Ok(json!({"resourceTemplates": []})),
        "prompts/list" => Ok(json!({"prompts": []})),
        m if m.starts_with("notifications/") => return None,
        m => Err(RpcError::method_not_found(format!("Method not found: {m}"))),
    };
    // requests without an id are notifications: never answer them
    id.map(|id| reply(id, result))
}

/// Handle one line of input. Returns the line to write back, if any.
pub fn handle_line(backend: &mut dyn Backend, line: &str) -> Option<String> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": RpcError::PARSE, "message": format!("Parse error: {e}")}}).to_string()),
    };
    match &msg {
        // JSON-RPC batch (allowed by the 2025-03-26 revision)
        Value::Array(items) => {
            if items.is_empty() {
                return Some(json!({"jsonrpc": "2.0", "id": null, "error": {"code": RpcError::INVALID_REQUEST, "message": "empty batch"}}).to_string());
            }
            let out: Vec<Value> = items.iter().filter_map(|m| handle_message(backend, m)).collect();
            (!out.is_empty()).then(|| Value::Array(out).to_string())
        }
        m => handle_message(backend, m).map(|v| v.to_string()),
    }
}

pub fn run(port: u16, headless: bool, engine_args: Vec<String>) -> anyhow::Result<()> {
    let mut backend = EngineBackend::new(port, headless, engine_args);
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    let mut input = stdin.lock();
    let mut buf = Vec::new();
    loop {
        buf.clear();
        // read bytes, not a String: a line that is not UTF-8 must not end the server
        match input.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => {
                log::warn!("stdin: {e}");
                break;
            }
        }
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(resp) = handle_line(&mut backend, line) {
            // one message per line; serde_json never emits raw newlines
            if writeln!(stdout, "{resp}").and_then(|_| stdout.flush()).is_err() {
                break; // the client went away
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        calls: Vec<(String, Value)>,
        png: Option<String>,
    }

    impl Backend for Fake {
        fn call(&mut self, method: &str, params: Value) -> Result<Value, RpcError> {
            self.calls.push((method.to_string(), params.clone()));
            match method {
                "screenshot" => Ok(json!({"path": self.png.clone().unwrap_or_default(), "width": 2})),
                "delete_entity" => Err(RpcError::failed("no entity 99".into())),
                "command" => Ok(json!("mode: Fly")),
                _ => Ok(json!({"ok": true})),
            }
        }
    }

    fn send(b: &mut Fake, msg: Value) -> Option<Value> {
        handle_line(b, &msg.to_string()).map(|s| {
            assert!(!s.contains('\n'), "one message per line");
            serde_json::from_str(&s).unwrap()
        })
    }

    fn fake() -> Fake {
        Fake { calls: vec![], png: None }
    }

    #[test]
    fn base64_matches_the_standard() {
        assert_eq!(b64(b""), "");
        assert_eq!(b64(b"f"), "Zg==");
        assert_eq!(b64(b"fo"), "Zm8=");
        assert_eq!(b64(b"foo"), "Zm9v");
        assert_eq!(b64(b"foobar"), "Zm9vYmFy");
        assert_eq!(b64(&[0xff, 0xfe, 0xfd]), "//79");
    }

    #[test]
    fn initialize_negotiates_the_version() {
        let mut b = fake();
        for v in PROTOCOL_VERSIONS {
            let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": v, "capabilities": {}, "clientInfo": {"name": "t", "version": "1"}}})).unwrap();
            assert_eq!(r["result"]["protocolVersion"], *v);
            assert_eq!(r["jsonrpc"], "2.0");
            assert_eq!(r["id"], 1);
            assert!(r["result"]["capabilities"]["tools"].is_object());
            assert_eq!(r["result"]["serverInfo"]["name"], "autbot-engine");
            assert!(r["result"]["serverInfo"]["version"].is_string());
        }
        // a version we do not know (older, newer or missing): answer with our newest
        for v in [json!("1999-01-01"), json!("2099-01-01"), Value::Null, json!(5)] {
            let r = send(&mut b, json!({"jsonrpc": "2.0", "id": "a", "method": "initialize", "params": {"protocolVersion": v}})).unwrap();
            assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
            assert_eq!(r["id"], "a");
        }
        assert!(b.calls.is_empty(), "initialize must not start the engine");
    }

    #[test]
    fn notifications_get_no_answer() {
        let mut b = fake();
        assert!(send(&mut b, json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        assert!(send(&mut b, json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}})).is_none());
        assert!(send(&mut b, json!({"jsonrpc": "2.0", "method": "some/unknown/notification"})).is_none());
        assert!(send(&mut b, json!({"jsonrpc": "2.0", "id": 5, "result": {}})).is_none(), "stray responses are ignored");
    }

    #[test]
    fn tools_list_has_schemas() {
        let mut b = fake();
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), crate::tools::registry().len());
        for t in tools {
            assert!(t["name"].is_string() && t["description"].as_str().unwrap().len() > 10);
            assert_eq!(t["inputSchema"]["type"], "object");
        }
        assert!(b.calls.is_empty(), "listing tools must not start the engine");
    }

    #[test]
    fn tool_calls_return_text_and_errors() {
        let mut b = fake();
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "command", "arguments": {"line": "fly"}}})).unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert_eq!(r["result"]["content"][0], json!({"type": "text", "text": "mode: Fly"}));
        assert_eq!(b.calls[0], ("command".to_string(), json!({"line": "fly"})));
        // no arguments at all is fine for a tool without required parameters
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "get_state"}})).unwrap();
        assert_eq!(r["result"]["isError"], false);
        // the engine reports a failure: a tool error, not a protocol error
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "delete_entity", "arguments": {"id": 99}}})).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert_eq!(r["result"]["content"][0]["text"], "no entity 99");
        assert!(r.get("error").is_none());
    }

    #[test]
    fn bad_arguments_never_reach_the_engine() {
        let mut b = fake();
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "edit_terrain", "arguments": {"kind": "dig", "x": 0, "z": 0}}})).unwrap();
        assert_eq!(r["result"]["isError"], true);
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("flatten | raise | clear"));
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "command", "arguments": {}}})).unwrap();
        assert!(r["result"]["content"][0]["text"].as_str().unwrap().contains("missing required parameter 'line'"));
        assert!(b.calls.is_empty());
        // protocol-level mistakes are JSON-RPC errors
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "nope"}})).unwrap();
        assert_eq!(r["error"]["code"], -32602);
        assert!(r["error"]["message"].as_str().unwrap().contains("Unknown tool: nope"));
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "command", "arguments": "fly"}})).unwrap();
        assert_eq!(r["error"]["code"], -32602);
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call"})).unwrap();
        assert_eq!(r["error"]["code"], -32602);
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": 5}})).unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn screenshots_come_back_as_images() {
        let dir = std::env::temp_dir().join(format!("autbot_mcp_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("s.png");
        std::fs::write(&p, [0x89, b'P', b'N', b'G']).unwrap();
        let mut b = Fake { calls: vec![], png: Some(p.to_str().unwrap().to_string()) };
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "screenshot", "arguments": {"width": 640}}})).unwrap();
        let c = r["result"]["content"].as_array().unwrap();
        assert_eq!(c.len(), 2);
        assert_eq!(c[1]["type"], "image");
        assert_eq!(c[1]["mimeType"], "image/png");
        assert_eq!(c[1]["data"], b64(&[0x89, b'P', b'N', b'G']));
        // a path that cannot be read: still a result, with a note
        let mut b = Fake { calls: vec![], png: Some("nope/missing.png".into()) };
        let r = send(&mut b, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "screenshot"}})).unwrap();
        assert_eq!(r["result"]["isError"], false);
        assert!(r["result"]["content"][1]["text"].as_str().unwrap().contains("could not read image"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn malformed_input_gets_json_rpc_errors() {
        let mut b = fake();
        let parse = |b: &mut Fake, line: &str| -> Value { serde_json::from_str(&handle_line(b, line).unwrap()).unwrap() };
        assert_eq!(parse(&mut b, "{not json")["error"]["code"], -32700);
        assert_eq!(parse(&mut b, "{not json")["id"], Value::Null);
        assert_eq!(parse(&mut b, "42")["error"]["code"], -32600);
        assert_eq!(parse(&mut b, "\"hi\"")["error"]["code"], -32600);
        assert_eq!(parse(&mut b, "[]")["error"]["code"], -32600);
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":1}"#)["error"]["code"], -32600);
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":1,"method":"bogus/method"}"#)["error"]["code"], -32601);
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":1,"method":5}"#)["error"]["code"], -32600);
        // ids are echoed exactly, whatever their type
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":"abc","method":"ping"}"#), json!({"jsonrpc": "2.0", "id": "abc", "result": {}}));
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":0,"method":"ping"}"#)["id"], 0);
        // optional capability probes do not error
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#)["result"]["resources"], json!([]));
        assert_eq!(parse(&mut b, r#"{"jsonrpc":"2.0","id":1,"method":"prompts/list"}"#)["result"]["prompts"], json!([]));
    }

    #[test]
    fn batches() {
        let mut b = fake();
        let r: Value = serde_json::from_str(&handle_line(&mut b, r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/initialized"},{"jsonrpc":"2.0","id":2,"method":"nope"}]"#).unwrap()).unwrap();
        let a = r.as_array().unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0]["id"], 1);
        assert_eq!(a[1]["error"]["code"], -32601);
        assert!(handle_line(&mut b, r#"[{"jsonrpc":"2.0","method":"notifications/initialized"}]"#).is_none());
    }
}
