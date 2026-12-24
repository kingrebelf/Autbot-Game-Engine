//! A small HTTP/1.1 server for the agent API: loopback connections, one thread each, answers of known length.
//!
//! It exists because the API needs limits everywhere a client can hold something: a request that never
//! arrives, a body that is never sent, a length that is a lie, a connection left open. Each of those ends
//! in a timeout or an error for that client and nothing else. It knows only what the API uses: keep-alive,
//! `Content-Length` and chunked bodies, `Expect: 100-continue` (curl sends it for bodies over 1 KB), HEAD.

use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Connections open at once. Idle ones close by themselves, so this is only reached by a client that leaks them.
const MAX_CONNECTIONS: usize = 256;
/// Request line and headers together.
const MAX_HEAD: usize = 64 * 1024;
/// How long an open connection may sit between requests.
const IDLE: Duration = Duration::from_secs(60);
/// How long the request line and headers may take once they have begun, and one pause inside a body.
const STALL: Duration = Duration::from_secs(20);
/// How long a whole body may take.
const BODY: Duration = Duration::from_secs(300);

pub struct Response {
    pub status: u16,
    pub content_type: &'static str,
    pub body: Vec<u8>,
}

impl Response {
    pub fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Self {
        Response { status, content_type, body: body.into() }
    }
    pub fn json(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self::new(status, "application/json", body)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Length {
    None,
    Known(u64),
    Chunked,
}

/// The parsed start of a request.
#[derive(Debug)]
struct Head {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    length: Length,
    keep_alive: bool,
    expect: bool,
}

fn parse_head(raw: &[u8]) -> Result<Head, &'static str> {
    let text = std::str::from_utf8(raw).map_err(|_| "the request headers are not text")?;
    let mut lines = text.split("\r\n").flat_map(|l| l.split('\n'));
    let mut first = lines.next().unwrap_or("").split(' ');
    let (Some(method), Some(target), Some(version), None) = (first.next(), first.next(), first.next(), first.next()) else { return Err("the request line is not HTTP") };
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_alphabetic()) || target.is_empty() || !version.starts_with("HTTP/1.") {
        return Err("the request line is not HTTP/1.1");
    }
    let mut h = Head { method: method.into(), target: target.into(), headers: vec![], length: Length::None, keep_alive: version != "HTTP/1.0", expect: false };
    let mut chunked = false;
    for l in lines.filter(|l| !l.is_empty()) {
        let Some((name, value)) = l.split_once(':') else { return Err("a header has no ':'") };
        // (a space before the colon, or a line that continues the last one, is read differently by different servers)
        if name.is_empty() || name.contains([' ', '\t']) {
            return Err("a header name is malformed");
        }
        let (name, value) = (name.to_ascii_lowercase(), value.trim().to_string());
        match name.as_str() {
            "content-length" => {
                let n = value.parse::<u64>().ok().filter(|_| value.bytes().all(|b| b.is_ascii_digit())).ok_or("Content-Length is not a number")?;
                if !matches!(h.length, Length::None) && h.length != Length::Known(n) {
                    return Err("two different Content-Length headers");
                }
                h.length = Length::Known(n);
            }
            "transfer-encoding" if value.eq_ignore_ascii_case("chunked") => chunked = true,
            "transfer-encoding" => return Err("only chunked Transfer-Encoding is understood"),
            "connection" => {
                for t in value.split(',').map(str::trim) {
                    if t.eq_ignore_ascii_case("close") {
                        h.keep_alive = false;
                    } else if t.eq_ignore_ascii_case("keep-alive") {
                        h.keep_alive = true;
                    }
                }
            }
            "expect" => h.expect = value.eq_ignore_ascii_case("100-continue"),
            _ => {}
        }
        h.headers.push((name, value));
    }
    if chunked {
        if h.length != Length::None {
            return Err("both Content-Length and Transfer-Encoding");
        }
        h.length = Length::Chunked;
    }
    Ok(h)
}

/// A connection with what has been read from it and not used yet.
struct Conn {
    s: TcpStream,
    buf: Vec<u8>,
    pos: usize,
}

impl Conn {
    /// Read more into the buffer, waiting no longer than `STALL` or until `deadline`. False at the end of the stream.
    fn more(&mut self, deadline: Instant) -> io::Result<bool> {
        let left = deadline.saturating_duration_since(Instant::now()).min(STALL);
        if left.is_zero() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.s.set_read_timeout(Some(left))?;
        if self.pos > 0 {
            self.buf.drain(..self.pos);
            self.pos = 0;
        }
        let mut chunk = [0u8; 16 * 1024];
        loop {
            match self.s.read(&mut chunk) {
                Ok(0) => return Ok(false),
                Ok(n) => {
                    self.buf.extend_from_slice(&chunk[..n]);
                    return Ok(true);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
    }

    fn rest(&self) -> &[u8] {
        &self.buf[self.pos..]
    }

    /// One line without its ending, at most `max` bytes.
    fn line(&mut self, max: usize, deadline: Instant) -> io::Result<String> {
        loop {
            if let Some(i) = self.rest().iter().position(|b| *b == b'\n') {
                let l = String::from_utf8_lossy(&self.rest()[..i]).trim_end_matches('\r').to_string();
                self.pos += i + 1;
                return Ok(l);
            }
            if self.rest().len() > max {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "a line is too long"));
            }
            if !self.more(deadline)? {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    fn take(&mut self, mut n: usize, out: &mut Vec<u8>, deadline: Instant) -> io::Result<()> {
        while n > 0 {
            if self.rest().is_empty() && !self.more(deadline)? {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the connection closed before the whole body arrived"));
            }
            let k = n.min(self.rest().len());
            out.extend_from_slice(&self.buf[self.pos..self.pos + k]);
            self.pos += k;
            n -= k;
        }
        Ok(())
    }
}

/// Where the headers end (after the blank line), if they are all there.
fn head_end(b: &[u8]) -> Option<usize> {
    (0..b.len()).find_map(|i| match &b[i..] {
        [b'\n', b'\n', ..] => Some(i + 2),
        [b'\n', b'\r', b'\n', ..] => Some(i + 3),
        _ => None,
    })
}

/// Why a body could not be read, as an HTTP status and a sentence.
#[derive(Debug)]
pub struct BodyError {
    pub status: u16,
    pub message: String,
}

pub struct Request<'a> {
    head: Head,
    conn: &'a mut Conn,
    /// The body has been read to its end (or there is none), so another request can follow.
    done: bool,
}

impl Request<'_> {
    pub fn method(&self) -> &str {
        &self.head.method
    }
    /// The path without its query.
    pub fn path(&self) -> &str {
        self.head.target.split('?').next().unwrap_or("")
    }
    /// A header by its lower-case name.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
    }

    /// The whole body, refused above `max` bytes without being read.
    pub fn body(&mut self, max: usize) -> Result<Vec<u8>, BodyError> {
        let too_large = || BodyError { status: 413, message: format!("request body too large (limit {} MiB)", max >> 20) };
        let bad = |e: io::Error| match e.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => BodyError { status: 408, message: "the request body did not arrive in time".into() },
            _ => BodyError { status: 400, message: format!("could not read the request body: {e}") },
        };
        if matches!(self.head.length, Length::Known(n) if n > max as u64) {
            return Err(too_large());
        }
        if self.head.expect && self.head.length != Length::None && self.conn.rest().is_empty() {
            self.conn.s.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").map_err(bad)?;
        }
        let deadline = Instant::now() + BODY;
        let mut out = vec![];
        match self.head.length {
            Length::None => {}
            // (grown as it arrives: a length alone reserves nothing)
            Length::Known(n) => self.conn.take(n as usize, &mut out, deadline).map_err(bad)?,
            Length::Chunked => loop {
                let l = self.conn.line(1024, deadline).map_err(bad)?;
                let size = l.split(';').next().unwrap_or("").trim();
                let n = usize::from_str_radix(size, 16).ok().filter(|_| size.bytes().all(|b| b.is_ascii_hexdigit())).ok_or_else(|| BodyError { status: 400, message: "a chunk size is malformed".into() })?;
                if n == 0 {
                    // trailers, up to the blank line
                    let mut left = 64;
                    while !self.conn.line(8192, deadline).map_err(bad)?.is_empty() {
                        left -= 1;
                        if left == 0 {
                            return Err(BodyError { status: 400, message: "too many trailers".into() });
                        }
                    }
                    break;
                }
                if n > max - out.len() {
                    return Err(too_large());
                }
                self.conn.take(n, &mut out, deadline).map_err(bad)?;
                if !self.conn.line(8, deadline).map_err(bad)?.is_empty() {
                    return Err(BodyError { status: 400, message: "a chunk is longer than its size".into() });
                }
            },
        }
        self.done = true;
        Ok(out)
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn send(s: &mut TcpStream, r: &Response, head_only: bool, keep: bool) -> io::Result<()> {
    let mut out = format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status));
    if r.status != 204 {
        out += &format!("Content-Type: {}\r\nContent-Length: {}\r\n", r.content_type, r.body.len());
    }
    out += if keep { "Connection: keep-alive\r\n\r\n" } else { "Connection: close\r\n\r\n" };
    let mut out = out.into_bytes();
    let body: &[u8] = if head_only || r.status == 204 { &[] } else { &r.body };
    // small answers leave in one packet
    if body.len() <= 64 * 1024 {
        out.extend_from_slice(body);
        s.write_all(&out)
    } else {
        s.write_all(&out)?;
        s.write_all(body)
    }
}

/// Close after an answer to a request that was not read to its end. Closing with bytes unread would reset the
/// connection and could take the answer with it, so a little of the rest is read and dropped first.
fn linger(s: &mut TcpStream) {
    let _ = s.shutdown(Shutdown::Write);
    let _ = s.set_read_timeout(Some(Duration::from_millis(250)));
    let end = Instant::now() + Duration::from_secs(2);
    let mut sink = [0u8; 16 * 1024];
    while Instant::now() < end && matches!(s.read(&mut sink), Ok(n) if n > 0) {}
}

type Handler = dyn Fn(&mut Request) -> Response + Send + Sync;

fn converse(s: TcpStream, handler: &Handler) -> io::Result<()> {
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(Duration::from_secs(60)))?;
    let mut conn = Conn { s, buf: vec![], pos: 0 };
    loop {
        // wait for the next request, then for the rest of its headers
        if conn.rest().is_empty() {
            conn.s.set_read_timeout(Some(IDLE))?;
            let mut one = [0u8; 4096];
            let n = conn.s.read(&mut one)?;
            if n == 0 {
                return Ok(());
            }
            (conn.buf, conn.pos) = (one[..n].to_vec(), 0);
        }
        // (blank lines between requests are allowed)
        while matches!(conn.rest().first(), Some(b'\r' | b'\n')) {
            conn.pos += 1;
        }
        let deadline = Instant::now() + STALL;
        let mut refuse = None;
        let end = loop {
            if let Some(i) = head_end(conn.rest()) {
                break i;
            }
            if conn.rest().len() > MAX_HEAD {
                refuse = Some((431, "the request headers are too large"));
                break 0;
            }
            if !conn.more(deadline)? {
                return Ok(());
            }
        };
        let head = match refuse {
            Some(r) => Err(r),
            None => parse_head(&conn.rest()[..end]).map_err(|m| (400, m)),
        };
        let head = match head {
            Ok(h) => h,
            Err((status, m)) => {
                send(&mut conn.s, &Response::json(status, serde_json::json!({"ok": false, "error": m, "code": -32600}).to_string()), false, false)?;
                linger(&mut conn.s);
                return Ok(());
            }
        };
        conn.pos += end;
        let (head_only, keep) = (head.method == "HEAD", head.keep_alive);
        let done = matches!(head.length, Length::None | Length::Known(0));
        let mut req = Request { head, conn: &mut conn, done };
        let r = crate::robust::guard("a request", || handler(&mut req)).unwrap_or_else(|e| Response::json(500, serde_json::json!({"ok": false, "error": e, "code": -32000}).to_string()));
        let done = req.done;
        send(&mut conn.s, &r, head_only, keep && done)?;
        if !done {
            linger(&mut conn.s);
        }
        if !(keep && done) {
            return Ok(());
        }
    }
}

/// Listen on `addr` and answer every request with `handler`, on threads of its own, until the program ends.
/// Returns the address listened on (for port 0).
pub fn serve(addr: impl ToSocketAddrs, handler: impl Fn(&mut Request) -> Response + Send + Sync + 'static) -> io::Result<SocketAddr> {
    let listener = TcpListener::bind(addr)?;
    let local = listener.local_addr()?;
    let handler: Arc<Handler> = Arc::new(handler);
    let open = Arc::new(AtomicUsize::new(0));
    struct Slot(Arc<AtomicUsize>);
    impl Drop for Slot {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
    std::thread::Builder::new().name("http".into()).spawn(move || {
        for s in listener.incoming() {
            let Ok(mut s) = s else {
                // out of handles, most likely: wait for some to close
                std::thread::sleep(Duration::from_millis(50));
                continue;
            };
            let slot = Slot(open.clone());
            if open.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                let _ = s.set_write_timeout(Some(Duration::from_millis(100)));
                let _ = send(&mut s, &Response::json(503, format!("{{\"ok\": false, \"error\": \"too many connections (limit {MAX_CONNECTIONS}); close some\", \"code\": -32001}}")), false, false);
                continue;
            }
            let handler = handler.clone();
            let _ = std::thread::Builder::new().name("http-conn".into()).spawn(move || {
                let _slot = slot;
                let _ = converse(s, &*handler);
            });
        }
    })?;
    Ok(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn echo() -> SocketAddr {
        serve("127.0.0.1:0", |r| {
            if r.path() == "/panic" {
                panic!("on purpose");
            }
            if r.path() == "/lazy" {
                return Response::json(200, "\"unread\"");
            }
            let line = format!("{} {} ", r.method(), r.path());
            match r.body(1000) {
                Ok(b) => Response::new(200, "text/plain", [line.as_bytes(), &b].concat()),
                Err(e) => Response::new(e.status, "text/plain", e.message),
            }
        })
        .unwrap()
    }

    /// Send raw bytes, then read to the end of the connection.
    fn raw(a: SocketAddr, req: &[u8]) -> String {
        let mut s = TcpStream::connect(a).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        s.write_all(req).unwrap();
        let mut out = vec![];
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn several_requests_share_a_connection() {
        let r = raw(echo(), b"POST /a?q=1 HTTP/1.1\r\nHost: x\r\nContent-Length: 3\r\n\r\nabcGET /b HTTP/1.1\r\n\r\n\r\nPOST /c HTTP/1.1\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nhe\r\n3;x=y\r\nllo\r\n0\r\nT: 1\r\n\r\n");
        assert_eq!(r.matches("HTTP/1.1 200 OK").count(), 3, "{r}");
        for want in ["POST /a abc", "GET /b ", "POST /c hello"] {
            assert!(r.contains(want), "{want}: {r}");
        }
        assert!(r.contains("Connection: keep-alive") && r.contains("Connection: close"));
    }

    #[test]
    fn head_has_a_length_and_no_body() {
        let r = raw(echo(), b"HEAD /h HTTP/1.0\r\n\r\n");
        assert!(r.contains("Content-Length: 8") && r.ends_with("\r\n\r\n"), "{r}");
    }

    #[test]
    fn bad_requests_are_refused_and_the_server_goes_on() {
        let a = echo();
        for (req, status) in [
            ("hello\r\n\r\n", 400),
            ("GET / HTTP/2\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nno colon\r\n\r\n", 400),
            ("GET / HTTP/1.1\r\nA : b\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: -1\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: +5\r\n\r\n", 400),
            ("POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 2\r\n\r\nab", 400),
            ("POST / HTTP/1.1\r\nContent-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\nab", 400),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n", 400),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n1\r\nabc\r\n", 400),
            // lengths that would not fit in memory reserve nothing
            ("POST / HTTP/1.1\r\nContent-Length: 18446744073709551615\r\n\r\n", 413),
            ("POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nffffffffffffffff\r\n", 413),
            ("GET /panic HTTP/1.1\r\nConnection: close\r\n\r\n", 500),
            ("GET /b HTTP/1.1\r\nConnection: close\r\n\r\n", 200),
        ] {
            let r = raw(a, req.as_bytes());
            assert!(r.starts_with(&format!("HTTP/1.1 {status}")), "{req:?}: {r}");
        }
        let long = format!("GET / HTTP/1.1\r\nA: {}\r\n\r\n", "x".repeat(MAX_HEAD + 20_000));
        assert!(raw(a, long.as_bytes()).starts_with("HTTP/1.1 431"));
    }

    #[test]
    fn a_body_nobody_read_closes_the_connection() {
        let r = raw(echo(), b"POST /lazy HTTP/1.1\r\nContent-Length: 40\r\n\r\nGET /smuggled HTTP/1.1\r\n\r\n");
        assert!(r.contains("unread") && r.contains("Connection: close") && !r.contains("smuggled"), "{r}");
    }

    #[test]
    fn expect_continue_is_answered_before_the_body() {
        let mut s = TcpStream::connect(echo()).unwrap();
        s.write_all(b"POST /e HTTP/1.1\r\nContent-Length: 2\r\nExpect: 100-continue\r\nConnection: close\r\n\r\n").unwrap();
        let mut b = [0u8; 25];
        s.read_exact(&mut b).unwrap();
        assert_eq!(&b, b"HTTP/1.1 100 Continue\r\n\r\n");
        s.write_all(b"ok").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        assert!(out.ends_with("POST /e ok"), "{out}");
    }

    #[test]
    fn idle_connections_do_not_block_others() {
        let a = echo();
        let idle: Vec<TcpStream> = (0..100).map(|_| TcpStream::connect(a).unwrap()).collect();
        let mut half = TcpStream::connect(a).unwrap();
        half.write_all(b"POST / HTTP/1.1\r\nContent-Len").unwrap();
        assert!(raw(a, b"GET /b HTTP/1.1\r\nConnection: close\r\n\r\n").contains("GET /b"));
        drop((idle, half));
    }
}
