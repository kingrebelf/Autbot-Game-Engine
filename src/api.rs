//! Local JSON-RPC server (HTTP POST on 127.0.0.1). Every request is executed
//! on the engine thread between frames, so agents see a consistent world.
//!
//!   POST /rpc  {"method": "command", "params": {"line": "fly"}}
//!   -> {"ok": true, "result": ...} | {"ok": false, "error": "..."}

use crossbeam_channel::{bounded, Receiver, Sender};
use serde_json::{json, Value};
use std::io::Read;

pub struct ApiRequest {
    pub method: String,
    pub params: Value,
    pub reply: Sender<Result<Value, String>>,
}

pub fn spawn_server(port: u16) -> anyhow::Result<Receiver<ApiRequest>> {
    let server = tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("cannot bind 127.0.0.1:{port}: {e}"))?;
    let (tx, rx) = crossbeam_channel::unbounded::<ApiRequest>();
    std::thread::Builder::new().name("rpc".into()).spawn(move || {
        for mut req in server.incoming_requests() {
            let tx = tx.clone();
            std::thread::spawn(move || {
                let mut body = String::new();
                let _ = req.as_reader().read_to_string(&mut body);
                let resp = if req.url() == "/health" {
                    json!({"ok": true})
                } else {
                    match serde_json::from_str::<Value>(&body) {
                        Ok(v) => {
                            let method = v.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
                            let params = v.get("params").cloned().unwrap_or(json!({}));
                            let (rtx, rrx) = bounded(1);
                            if tx.send(ApiRequest { method, params, reply: rtx }).is_err() {
                                json!({"ok": false, "error": "engine shutting down"})
                            } else {
                                match rrx.recv_timeout(std::time::Duration::from_secs(600)) {
                                    Ok(Ok(r)) => json!({"ok": true, "result": r}),
                                    Ok(Err(e)) => json!({"ok": false, "error": e}),
                                    Err(_) => json!({"ok": false, "error": "timeout"}),
                                }
                            }
                        }
                        Err(e) => json!({"ok": false, "error": format!("bad json: {e}")}),
                    }
                };
                let header = tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
                let _ = req.respond(tiny_http::Response::from_string(resp.to_string()).with_header(header));
            });
        }
    })?;
    Ok(rx)
}

/// Blocking client used by the MCP bridge and the `autbot call` CLI.
pub fn call(port: u16, method: &str, params: Value) -> Result<Value, String> {
    use std::io::Write;
    let body = json!({"method": method, "params": params}).to_string();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("engine not reachable on port {port}: {e}"))?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(600))).ok();
    write!(s, "POST /rpc HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    let json_start = resp.find("\r\n\r\n").map(|i| i + 4).ok_or("bad http response")?;
    let mut payload = &resp[json_start..];
    // tiny_http may use chunked encoding for large bodies
    let decoded;
    if resp[..json_start].to_ascii_lowercase().contains("transfer-encoding: chunked") {
        decoded = dechunk(payload);
        payload = &decoded;
    }
    let v: Value = serde_json::from_str(payload).map_err(|e| format!("bad response: {e}"))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v["result"].clone())
    } else {
        Err(v["error"].as_str().unwrap_or("unknown error").to_string())
    }
}

fn dechunk(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        let Some(i) = rest.find("\r\n") else { break };
        let n = usize::from_str_radix(rest[..i].trim(), 16).unwrap_or(0);
        if n == 0 {
            break;
        }
        let start = i + 2;
        if start + n > rest.len() {
            out.push_str(&rest[start..]);
            break;
        }
        out.push_str(&rest[start..start + n]);
        rest = &rest[(start + n + 2).min(rest.len())..];
    }
    out
}

pub fn health(port: u16) -> bool {
    std::net::TcpStream::connect_timeout(&std::net::SocketAddr::from(([127, 0, 0, 1], port)), std::time::Duration::from_millis(300)).is_ok()
}
