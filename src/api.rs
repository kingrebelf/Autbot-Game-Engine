//! Local JSON-RPC server (HTTP on 127.0.0.1 only). Every request is executed on
//! the engine thread between frames, so agents see a consistent world.
//!
//! Simple form:
//!   POST /rpc  {"method": "command", "params": {"line": "fly"}}
//!   -> {"ok": true, "result": ...} | {"ok": false, "error": "...", "code": -32602}
//!
//! JSON-RPC 2.0 form (used when the request has "jsonrpc": "2.0"; batches allowed):
//!   POST /rpc  {"jsonrpc": "2.0", "id": 1, "method": "get_state"}
//!   -> {"jsonrpc": "2.0", "id": 1, "result": ...} | {..., "error": {"code", "message"}}
//!
//! GET /health -> {"ok": true, ...}    GET /tools -> the tool registry
//!
//! Safety: binds to loopback only; rejects requests that carry a browser Origin
//! from another site or a foreign Host header (so a web page cannot drive the
//! engine); caps the body size and the number of requests in flight.

use crossbeam_channel::{bounded, Receiver, Sender};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// Largest request body accepted (inline scenes and big batches fit comfortably).
pub const MAX_BODY: usize = 16 * 1024 * 1024;
/// Requests being handled at once; more are refused with 503.
pub const MAX_IN_FLIGHT: usize = 64;
const REPLY_TIMEOUT_SECS: u64 = 600;

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub const PARSE: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    /// The tool ran and failed (for example "no entity 7").
    pub const FAILED: i64 = -32000;
    /// The engine could not be reached or did not answer.
    pub const UNAVAILABLE: i64 = -32001;

    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError { code, message: message.into() }
    }
    pub fn invalid_params(m: String) -> Self {
        Self::new(Self::INVALID_PARAMS, m)
    }
    pub fn method_not_found(m: String) -> Self {
        Self::new(Self::METHOD_NOT_FOUND, m)
    }
    pub fn failed(m: String) -> Self {
        Self::new(Self::FAILED, m)
    }
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type Reply = Sender<Result<Value, RpcError>>;

pub struct ApiRequest {
    pub method: String,
    pub params: Value,
    pub reply: Reply,
}

/// True for the Host values a local client sends.
pub fn host_allowed(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let name = if let Some(rest) = h.strip_prefix('[') { rest.split(']').next().unwrap_or("") } else { h.rsplit_once(':').map(|(n, p)| if p.chars().all(|c| c.is_ascii_digit()) { n } else { h.as_str() }).unwrap_or(h.as_str()) };
    matches!(name, "127.0.0.1" | "localhost" | "::1")
}

/// True when a browser Origin header is absent-equivalent or a local page.
pub fn origin_allowed(origin: &str) -> bool {
    let o = origin.trim().to_ascii_lowercase();
    if o.is_empty() {
        return true;
    }
    let Some(rest) = o.strip_prefix("http://").or_else(|| o.strip_prefix("https://")) else { return false };
    host_allowed(rest.split('/').next().unwrap_or(""))
}

/// One parsed call from a request body.
struct Call {
    v2: bool,
    id: Option<Value>,
    method: String,
    params: Value,
}

fn parse_call(v: &Value) -> Result<Call, (bool, Option<Value>, RpcError)> {
    let v2 = v.get("jsonrpc").is_some();
    let id = v.get("id").cloned();
    let Some(obj) = v.as_object() else { return Err((v2, id, RpcError::new(RpcError::INVALID_REQUEST, "request must be a JSON object like {\"method\": \"get_state\", \"params\": {}}"))) };
    let Some(method) = obj.get("method").and_then(|m| m.as_str()).filter(|m| !m.is_empty()) else { return Err((v2, id, RpcError::new(RpcError::INVALID_REQUEST, "request needs a \"method\" string; call \"describe\" for the list"))) };
    let params = match obj.get("params") {
        None | Some(Value::Null) => json!({}),
        Some(p @ Value::Object(_)) => p.clone(),
        Some(_) => return Err((v2, id, RpcError::invalid_params(format!("{method}: \"params\" must be a JSON object")))),
    };
    Ok(Call { v2, id, method: method.to_string(), params })
}

fn envelope(v2: bool, id: Option<Value>, r: Result<Value, RpcError>) -> Value {
    match (v2, r) {
        (true, Ok(result)) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        (true, Err(e)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": e.code, "message": e.message}}),
        (false, Ok(result)) => json!({"ok": true, "result": result}),
        (false, Err(e)) => json!({"ok": false, "error": e.message, "code": e.code}),
    }
}

fn run_call(tx: &Sender<ApiRequest>, c: Call) -> Value {
    let (rtx, rrx) = bounded(1);
    let (v2, id) = (c.v2, c.id);
    let r = if tx.send(ApiRequest { method: c.method, params: c.params, reply: rtx }).is_err() {
        Err(RpcError::new(RpcError::UNAVAILABLE, "engine is shutting down"))
    } else {
        match rrx.recv_timeout(std::time::Duration::from_secs(REPLY_TIMEOUT_SECS)) {
            Ok(r) => r,
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => Err(RpcError::new(RpcError::UNAVAILABLE, format!("the engine did not answer within {REPLY_TIMEOUT_SECS} s"))),
            // the engine dropped the request without answering: it is exiting
            Err(_) => Err(RpcError::new(RpcError::UNAVAILABLE, "engine stopped before answering")),
        }
    };
    envelope(v2, id, r)
}

/// Turn a request body into a response body. Returns None for a pure notification.
fn handle_body(tx: &Sender<ApiRequest>, body: &str) -> Option<Value> {
    let v: Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(e) => {
            let hint = if body.trim().is_empty() { " (the body is empty; send JSON like {\"method\": \"get_state\"})" } else { "" };
            // we cannot know which form the caller wanted; include both shapes
            return Some(json!({"ok": false, "error": format!("bad JSON: {e}{hint}"), "code": RpcError::PARSE, "jsonrpc": "2.0", "id": null}));
        }
    };
    if let Value::Array(items) = &v {
        if items.is_empty() {
            return Some(envelope(true, None, Err(RpcError::new(RpcError::INVALID_REQUEST, "empty batch"))));
        }
        if items.len() > 1000 {
            return Some(envelope(true, None, Err(RpcError::new(RpcError::INVALID_REQUEST, "batch too large (max 1000); use the 'batch' tool"))));
        }
        let out: Vec<Value> = items
            .iter()
            .filter_map(|it| match parse_call(it) {
                Ok(c) => {
                    let notify = c.v2 && c.id.is_none();
                    let r = run_call(tx, c);
                    (!notify).then_some(r)
                }
                Err((v2, id, e)) => Some(envelope(v2, id, Err(e))),
            })
            .collect();
        return if out.is_empty() { None } else { Some(Value::Array(out)) };
    }
    Some(match parse_call(&v) {
        Ok(c) => run_call(tx, c),
        Err((v2, id, e)) => envelope(v2, id, Err(e)),
    })
}

fn respond(req: tiny_http::Request, status: u16, body: String) {
    let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).expect("static header");
    let _ = req.respond(tiny_http::Response::from_string(body).with_status_code(status).with_header(header));
}

fn header<'a>(req: &'a tiny_http::Request, name: &'static str) -> Option<&'a str> {
    req.headers().iter().find(|h| h.field.equiv(name)).map(|h| h.value.as_str())
}

fn serve(mut req: tiny_http::Request, tx: &Sender<ApiRequest>, port: u16) {
    let err = |code: i64, m: &str| json!({"ok": false, "error": m, "code": code}).to_string();
    if !header(&req, "Host").is_none_or(host_allowed) {
        return respond(req, 403, err(RpcError::INVALID_REQUEST, "forbidden: this server only answers requests addressed to 127.0.0.1 or localhost"));
    }
    if !header(&req, "Origin").is_none_or(origin_allowed) {
        return respond(req, 403, err(RpcError::INVALID_REQUEST, "forbidden: requests from web pages on other sites are not allowed"));
    }
    let path = req.url().split('?').next().unwrap_or("").to_string();
    let is_get = matches!(req.method(), tiny_http::Method::Get | tiny_http::Method::Head);
    match (is_get, path.as_str()) {
        (_, "/health") => return respond(req, 200, json!({"ok": true, "engine": "autbot", "version": crate::engine::VERSION, "port": port}).to_string()),
        (true, "/missions/editor" | "/missions/editor/") => {
            let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).expect("static header");
            let _ = req.respond(tiny_http::Response::from_string(crate::gameplay_api::EDITOR_HTML).with_header(header));
            return;
        }
        (true, "/tools") => return respond(req, 200, json!({"tools": crate::tools::registry().iter().map(|t| t.describe()).collect::<Vec<_>>()}).to_string()),
        (true, "/" | "/rpc") => return respond(req, 200, json!({"engine": "autbot", "version": crate::engine::VERSION, "usage": "POST /rpc {\"method\": \"describe\", \"params\": {}}", "see_also": ["/health", "/tools"]}).to_string()),
        (false, "/" | "/rpc") if *req.method() == tiny_http::Method::Post => {}
        (false, "/" | "/rpc") => return respond(req, 405, err(RpcError::INVALID_REQUEST, "use POST for /rpc")),
        _ => return respond(req, 404, err(RpcError::INVALID_REQUEST, "not found; POST JSON to /rpc")),
    }
    if req.body_length().is_some_and(|n| n > MAX_BODY) {
        return respond(req, 413, err(RpcError::INVALID_REQUEST, &format!("request body too large (limit {} MiB)", MAX_BODY / 1024 / 1024)));
    }
    let mut bytes = Vec::new();
    if let Err(e) = req.as_reader().take(MAX_BODY as u64 + 1).read_to_end(&mut bytes) {
        return respond(req, 400, err(RpcError::PARSE, &format!("could not read the request body: {e}")));
    }
    if bytes.len() > MAX_BODY {
        return respond(req, 413, err(RpcError::INVALID_REQUEST, &format!("request body too large (limit {} MiB)", MAX_BODY / 1024 / 1024)));
    }
    let Ok(body) = String::from_utf8(bytes) else { return respond(req, 400, err(RpcError::PARSE, "the request body is not valid UTF-8")) };
    match handle_body(tx, &body) {
        Some(v) => respond(req, 200, v.to_string()),
        None => {
            let _ = req.respond(tiny_http::Response::empty(204));
        }
    }
}

pub fn spawn_server(port: u16) -> anyhow::Result<Receiver<ApiRequest>> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("cannot listen on 127.0.0.1:{port}: {e}"))?;
    let (tx, rx) = crossbeam_channel::unbounded::<ApiRequest>();
    let in_flight = Arc::new(AtomicUsize::new(0));
    std::thread::Builder::new().name("rpc".into()).spawn(move || {
        for req in server.incoming_requests() {
            if in_flight.load(Ordering::Relaxed) >= MAX_IN_FLIGHT {
                respond(req, 503, json!({"ok": false, "error": format!("too many requests in flight (limit {MAX_IN_FLIGHT}); retry shortly"), "code": RpcError::UNAVAILABLE}).to_string());
                continue;
            }
            in_flight.fetch_add(1, Ordering::Relaxed);
            let tx = tx.clone();
            let counter = in_flight.clone();
            let spawned = std::thread::Builder::new().name("rpc-req".into()).spawn(move || {
                // a panic in here must not leak the slot
                struct Slot(Arc<AtomicUsize>);
                impl Drop for Slot {
                    fn drop(&mut self) {
                        self.0.fetch_sub(1, Ordering::Relaxed);
                    }
                }
                let _slot = Slot(counter);
                serve(req, &tx, port);
            });
            if spawned.is_err() {
                in_flight.fetch_sub(1, Ordering::Relaxed);
            }
        }
    })?;
    Ok(rx)
}

/// Try `port`, then the next `tries - 1` ports. Returns the port that worked.
pub fn spawn_server_fallback(port: u16, tries: u16) -> anyhow::Result<(u16, Receiver<ApiRequest>)> {
    let mut last = None;
    for i in 0..tries.max(1) {
        let Some(p) = port.checked_add(i) else { break };
        match spawn_server(p) {
            Ok(rx) => return Ok((p, rx)),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("no port to try")))
}

/// Blocking client used by the MCP bridge and the `autbot call` CLI.
pub fn call(port: u16, method: &str, params: Value) -> Result<Value, RpcError> {
    use std::io::Write;
    let unavailable = |m: String| RpcError::new(RpcError::UNAVAILABLE, m);
    let body = json!({"method": method, "params": params}).to_string();
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3))
        .map_err(|e| unavailable(format!("no engine is answering on port {port} ({e}). Start one with 'autbot' (window) or 'autbot headless --port {port}'.")))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(REPLY_TIMEOUT_SECS + 10))).ok();
    write!(s, "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).and_then(|_| s.write_all(body.as_bytes())).map_err(|e| unavailable(format!("could not send the request: {e}")))?;
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).map_err(|e| unavailable(format!("the engine closed the connection: {e}")))?;
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| unavailable("the engine sent a malformed HTTP response".into()))?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let mut payload = raw[split + 4..].to_vec();
    // tiny_http uses chunked encoding for large bodies
    if head.contains("transfer-encoding: chunked") {
        payload = dechunk(&payload);
    }
    let v: Value = serde_json::from_slice(&payload).map_err(|e| unavailable(format!("the engine sent a response that is not JSON: {e}")))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v["result"].clone())
    } else {
        Err(RpcError::new(v["code"].as_i64().unwrap_or(RpcError::FAILED), v["error"].as_str().unwrap_or("unknown error")))
    }
}

/// Decode HTTP chunked transfer encoding. Tolerates a truncated tail.
pub fn dechunk(mut rest: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rest.len());
    while let Some(i) = rest.windows(2).position(|w| w == b"\r\n") {
        // chunk size, optionally followed by ";extension"
        let line = String::from_utf8_lossy(&rest[..i]);
        let n = usize::from_str_radix(line.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        let start = i + 2;
        let end = start.saturating_add(n);
        if end > rest.len() {
            out.extend_from_slice(&rest[start..]);
            break;
        }
        out.extend_from_slice(&rest[start..end]);
        rest = &rest[(end + 2).min(rest.len())..];
    }
    out
}

/// Is an Autbot engine answering on this port? (Not just any program.)
pub fn health(port: u16) -> bool {
    use std::io::Write;
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(300)) else { return false };
    s.set_read_timeout(Some(std::time::Duration::from_secs(2))).ok();
    if write!(s, "GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    String::from_utf8_lossy(&raw).contains("\"ok\":true")
}

/// Is anything at all listening on this port?
pub fn port_in_use(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), std::time::Duration::from_millis(300)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_rules() {
        for h in ["127.0.0.1", "127.0.0.1:7777", "localhost", "LOCALHOST:7804", "[::1]:7777", "[::1]"] {
            assert!(host_allowed(h), "{h}");
        }
        for h in ["evil.example", "evil.example:7777", "127.0.0.1.evil.example", "localhost.evil.example:80", "192.168.1.5:7777", ""] {
            assert!(!host_allowed(h), "{h}");
        }
        assert!(origin_allowed(""));
        assert!(origin_allowed("http://localhost:3000"));
        assert!(origin_allowed("http://127.0.0.1:7777"));
        assert!(!origin_allowed("https://evil.example"));
        assert!(!origin_allowed("null"));
        assert!(!origin_allowed("file://"));
    }

    #[test]
    fn dechunk_handles_normal_and_truncated_input() {
        assert_eq!(dechunk(b"5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n"), b"hello world");
        assert_eq!(dechunk(b"5;ext=1\r\nhello\r\n0\r\n\r\n"), b"hello");
        assert_eq!(dechunk(b"ff\r\nshort"), b"short");
        assert_eq!(dechunk(b""), b"");
        assert_eq!(dechunk(b"zz\r\nabc"), b"");
        assert_eq!(dechunk(b"ffffffffffffffff\r\nabc"), b"abc", "a huge chunk size must not overflow");
    }

    /// A stand-in engine thread: answers every request by echoing it.
    fn echo_engine() -> Sender<ApiRequest> {
        let (tx, rx) = crossbeam_channel::unbounded::<ApiRequest>();
        std::thread::spawn(move || {
            for r in rx {
                let out = if r.method == "fail" { Err(RpcError::invalid_params("nope".into())) } else { Ok(json!({"method": r.method, "params": r.params})) };
                let _ = r.reply.send(out);
            }
        });
        tx
    }

    #[test]
    fn simple_and_jsonrpc2_envelopes() {
        let tx = echo_engine();
        let r = handle_body(&tx, r#"{"method": "get_state"}"#).unwrap();
        assert_eq!(r, json!({"ok": true, "result": {"method": "get_state", "params": {}}}));
        let r = handle_body(&tx, r#"{"method": "fail", "params": {}}"#).unwrap();
        assert_eq!(r, json!({"ok": false, "error": "nope", "code": -32602}));
        let r = handle_body(&tx, r#"{"jsonrpc": "2.0", "id": 7, "method": "x", "params": {"a": 1}}"#).unwrap();
        assert_eq!(r, json!({"jsonrpc": "2.0", "id": 7, "result": {"method": "x", "params": {"a": 1}}}));
        let r = handle_body(&tx, r#"{"jsonrpc": "2.0", "id": "s", "method": "fail"}"#).unwrap();
        assert_eq!(r, json!({"jsonrpc": "2.0", "id": "s", "error": {"code": -32602, "message": "nope"}}));
    }

    #[test]
    fn malformed_requests_get_errors_not_crashes() {
        let tx = echo_engine();
        let code = |body: &str| handle_body(&tx, body).unwrap()["code"].as_i64();
        assert_eq!(code("{nope"), Some(RpcError::PARSE));
        assert_eq!(code(""), Some(RpcError::PARSE));
        assert_eq!(code("42"), Some(RpcError::INVALID_REQUEST));
        assert_eq!(code("\"x\""), Some(RpcError::INVALID_REQUEST));
        assert_eq!(code("{}"), Some(RpcError::INVALID_REQUEST));
        assert_eq!(code(r#"{"method": 5}"#), Some(RpcError::INVALID_REQUEST));
        assert_eq!(code(r#"{"method": ""}"#), Some(RpcError::INVALID_REQUEST));
        assert_eq!(code(r#"{"method": "x", "params": [1, 2]}"#), Some(RpcError::INVALID_PARAMS));
        assert_eq!(code(r#"{"method": "x", "params": "fly"}"#), Some(RpcError::INVALID_PARAMS));
        // null params are the same as none
        assert_eq!(handle_body(&tx, r#"{"method": "x", "params": null}"#).unwrap()["ok"], true);
        let r = handle_body(&tx, "[]").unwrap();
        assert_eq!(r["error"]["code"], RpcError::INVALID_REQUEST);
    }

    #[test]
    fn jsonrpc2_batches_and_notifications() {
        let tx = echo_engine();
        let r = handle_body(&tx, r#"[{"jsonrpc":"2.0","id":1,"method":"a"},{"jsonrpc":"2.0","method":"note"},{"jsonrpc":"2.0","id":2,"method":"fail"},5]"#).unwrap();
        let a = r.as_array().unwrap();
        assert_eq!(a.len(), 3, "the notification gets no entry");
        assert_eq!(a[0]["id"], 1);
        assert_eq!(a[1]["error"]["code"], -32602);
        assert_eq!(a[2]["code"], RpcError::INVALID_REQUEST);
        assert!(handle_body(&tx, r#"[{"jsonrpc":"2.0","method":"note"}]"#).is_none());
    }

    #[test]
    fn a_dropped_request_reports_unavailable() {
        let (tx, rx) = crossbeam_channel::unbounded::<ApiRequest>();
        std::thread::spawn(move || {
            for r in rx {
                drop(r); // engine exits without replying
            }
        });
        let r = handle_body(&tx, r#"{"method": "x"}"#).unwrap();
        assert_eq!(r["code"], RpcError::UNAVAILABLE);
        let (tx, rx) = crossbeam_channel::unbounded::<ApiRequest>();
        drop(rx);
        assert_eq!(handle_body(&tx, r#"{"method": "x"}"#).unwrap()["code"], RpcError::UNAVAILABLE);
    }

    #[test]
    fn server_round_trip_and_limits() {
        // real sockets on a private port
        let port = 47_000 + (std::process::id() % 1000) as u16;
        let Ok(rx) = spawn_server(port) else { return };
        std::thread::spawn(move || {
            for r in rx {
                let _ = r.reply.send(Ok(json!({"echo": r.method, "big": "x".repeat(r.params["n"].as_u64().unwrap_or(0) as usize)})));
            }
        });
        assert!(health(port));
        assert!(port_in_use(port));
        assert!(spawn_server(port).is_err(), "the port is taken");
        let (p2, _rx2) = spawn_server_fallback(port, 5).unwrap();
        assert!(p2 > port, "falls back to the next free port");
        assert_eq!(call(port, "hello", json!({})).unwrap()["echo"], "hello");
        // a large reply comes back chunked and intact
        assert_eq!(call(port, "hello", json!({"n": 300_000})).unwrap()["big"].as_str().unwrap().len(), 300_000);
        // raw requests: wrong host, foreign origin, wrong verb, unknown path, oversize body
        let raw = |req: String| -> String {
            use std::io::Write;
            let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(req.as_bytes()).unwrap();
            let mut out = String::new();
            let _ = s.read_to_string(&mut out);
            out
        };
        let post = |extra: &str, body: &str| raw(format!("POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()));
        assert!(post("", r#"{"method":"x"}"#).starts_with("HTTP/1.1 200"));
        assert!(post("Origin: https://evil.example\r\n", r#"{"method":"x"}"#).starts_with("HTTP/1.1 403"));
        assert!(post("Origin: http://localhost:5173\r\n", r#"{"method":"x"}"#).starts_with("HTTP/1.1 200"));
        assert!(raw("POST /rpc HTTP/1.1\r\nHost: evil.example\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string()).starts_with("HTTP/1.1 403"));
        assert!(raw(format!("DELETE /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")).starts_with("HTTP/1.1 405"));
        assert!(raw(format!("GET /nope HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")).starts_with("HTTP/1.1 404"));
        assert!(raw(format!("GET /tools HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")).contains("describe_engine"));
        assert!(raw(format!("POST /rpc HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", MAX_BODY + 1)).starts_with("HTTP/1.1 413"));
        assert!(post("", "\u{0}\u{1}not json").contains("-32700"));
        // nothing listening
        let e = call(1, "x", json!({})).unwrap_err();
        assert_eq!(e.code, RpcError::UNAVAILABLE);
        assert!(e.message.contains("autbot headless"), "{}", e.message);
    }
}
