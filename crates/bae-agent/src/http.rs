//! MCP's Streamable HTTP transport (spec 2025-06-18, "Transports"), for the
//! desktop app: agents reach the running BAE at `http://127.0.0.1:<port>/mcp`.
//!
//! Only what the tools need: POST carries one JSON-RPC message (or batch) and
//! gets one JSON reply (no SSE streams; GET is 405), `Mcp-Session-Id` keeps one
//! [`BaeMcpServer`] (one agent session) per client, DELETE ends it. Plain
//! `std::net` with a thread per connection, like the stdio server avoids an
//! async runtime.
//!
//! Security: it listens on loopback only, every request needs the per-launch
//! bearer token, and `Host` / `Origin` must name the loopback address (DNS
//! rebinding: a web page must not reach it through a hostile domain). At most
//! [`MAX_CONNECTIONS`] connections are served at once (more get 503), and a
//! connection that has not sent an authorized request waits only
//! [`FIRST_REQUEST`] for each read.
//!
//! [`relay`] is the other end for clients that only start stdio servers
//! (`bae mcp --attach`).

use bae_model::ColdSort as _;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::Value as Json;

use crate::server::BaeMcpServer;

/// The path of the MCP endpoint.
pub const PATH: &str = "/mcp";
const SESSION_HEADER: &str = "mcp-session-id";
const MAX_HEADERS: usize = 64 * 1024;
const MAX_BODY: usize = 16 * 1024 * 1024;
/// An idle keep-alive connection is closed after this long.
const IDLE: Duration = Duration::from_secs(600);
/// Read timeout until a connection sends an authorized request.
pub const FIRST_REQUEST: Duration = Duration::from_secs(10);
/// Connections served at once; more are answered 503 and closed.
pub const MAX_CONNECTIONS: usize = 16;
/// Refused connections waiting for their 503 (more are closed at once).
const BUSY_QUEUE: usize = 32;
/// How long a refused connection may take to send its request.
const BUSY_DEADLINE: Duration = Duration::from_secs(2);
/// Sessions nobody used for this long are dropped.
const SESSION_TTL: Duration = Duration::from_secs(6 * 3600);

/// A new random token (OS randomness).
pub fn new_token() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// One connected client, for the app's status display.
#[derive(Clone, Debug)]
pub struct ClientInfo {
    pub session: String,
    /// The agent's name (from its MCP client name or `--name`).
    pub agent: String,
    pub connected: Instant,
    pub last_seen: Instant,
}

struct Session {
    server: BaeMcpServer,
    connected: Instant,
    last_seen: Instant,
}

struct Shared {
    port: u16,
    token: String,
    make: Box<dyn Fn() -> BaeMcpServer + Send + Sync>,
    sessions: Mutex<HashMap<String, Session>>,
    stop: AtomicBool,
    connections: AtomicUsize,
}

/// Counts a connection while it is served.
struct Counted<'a>(&'a AtomicUsize);

impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// A running endpoint; dropping it does not stop it (see [`Endpoint::stop`]).
#[derive(Clone)]
pub struct Endpoint {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("port", &self.shared.port)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// Listen on `127.0.0.1:port` (0: any free port) and serve sessions made by
    /// `make` (one per client) on background threads.
    pub fn start(
        port: u16,
        token: String,
        make: impl Fn() -> BaeMcpServer + Send + Sync + 'static,
    ) -> io::Result<Endpoint> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let shared = Arc::new(Shared {
            port: listener.local_addr()?.port(),
            token,
            make: Box::new(make),
            sessions: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
            connections: AtomicUsize::new(0),
        });
        // Refusals are answered on a thread of their own so a slow client
        // cannot hold the accept loop.
        let (busy, refused) = std::sync::mpsc::sync_channel::<TcpStream>(BUSY_QUEUE);
        std::thread::Builder::new()
            .name("mcp-http-busy".into())
            .spawn(move || refused.into_iter().for_each(refuse))?;
        let accept = shared.clone();
        std::thread::Builder::new()
            .name("mcp-http".into())
            .spawn(move || {
                for stream in listener.incoming() {
                    if accept.stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let Ok(stream) = stream else { continue };
                    if accept.connections.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                        accept.connections.fetch_sub(1, Ordering::Relaxed);
                        // Queue full: closed without an answer.
                        let _ = busy.try_send(stream);
                        continue;
                    }
                    let shared = accept.clone();
                    let spawned = std::thread::Builder::new()
                        .name("mcp-http-conn".into())
                        .spawn(move || {
                            let _count = Counted(&shared.connections);
                            if let Err(e) = serve_connection(&shared, stream) {
                                tracing::debug!("MCP connection: {e}");
                            }
                        });
                    if spawned.is_err() {
                        accept.connections.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            })?;
        tracing::info!("MCP endpoint on http://127.0.0.1:{}{PATH}", shared.port);
        Ok(Endpoint { shared })
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    pub fn token(&self) -> &str {
        &self.shared.token
    }

    /// `http://127.0.0.1:<port>/mcp`.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}{PATH}", self.shared.port)
    }

    /// The clients with a session, most recent first.
    pub fn clients(&self) -> Vec<ClientInfo> {
        let sessions = self.shared.sessions.lock();
        let mut list: Vec<ClientInfo> = sessions
            .iter()
            .map(|(id, s)| ClientInfo {
                session: id.clone(),
                agent: s.server.agent_name().unwrap_or_else(|| "agent".into()),
                connected: s.connected,
                last_seen: s.last_seen,
            })
            .collect();
        list.cold_sort_by_key(|c| std::cmp::Reverse(c.last_seen));
        list
    }

    /// Stop accepting connections and end every session.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.sessions.lock().clear();
        // Wake the accept loop.
        let _ = TcpStream::connect(("127.0.0.1", self.shared.port));
    }
}

/// A request, for other local servers of the app too.
pub struct Request {
    pub method: String,
    pub path: String,
    /// By name in lower case.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

pub struct Response {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn empty(status: u16) -> Self {
        Response {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    pub fn text(status: u16, text: &str) -> Self {
        Response {
            status,
            headers: vec![("Content-Type", "text/plain; charset=utf-8".into())],
            body: text.as_bytes().to_vec(),
        }
    }

    pub fn json(value: &Json) -> Self {
        Response {
            status: 200,
            headers: vec![("Content-Type", "application/json".into())],
            body: value.to_string().into_bytes(),
        }
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        204 => "No Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// Answer a connection over [`MAX_CONNECTIONS`] with 503. The request is read
/// first and the rest drained after a half-close: closing a socket with unread
/// data resets the connection (Windows does so at once), and the client would
/// get an error instead of the answer.
fn refuse(mut stream: TcpStream) {
    let started = Instant::now();
    let left = || {
        BUSY_DEADLINE
            .saturating_sub(started.elapsed())
            .max(Duration::from_millis(1))
    };
    let _ = stream.set_write_timeout(Some(BUSY_DEADLINE));
    let mut head: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    while started.elapsed() < BUSY_DEADLINE
        && head.len() < MAX_HEADERS
        && !head.windows(4).any(|w| w == b"\r\n\r\n")
    {
        let _ = stream.set_read_timeout(Some(left()));
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let busy = Response::text(503, "too many connections to BAE");
    let _ = write_response(&mut stream, &busy, true);
    let _ = stream.shutdown(Shutdown::Write);
    while started.elapsed() < BUSY_DEADLINE {
        let _ = stream.set_read_timeout(Some(left()));
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
    }
}

fn serve_connection(shared: &Shared, stream: TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(FIRST_REQUEST))?;
    stream.set_nodelay(true)?;
    let mut trusted = false;
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }
        let request = match read_request(&mut reader) {
            Ok(Some(r)) => r,
            Ok(None) => break,
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                write_response(&mut writer, &Response::text(400, &e.to_string()), true)?;
                break;
            }
            Err(e) => return Err(e),
        };
        let close = request
            .header("connection")
            .is_some_and(|c| c.eq_ignore_ascii_case("close"));
        if !trusted && authorized(shared, &request) {
            // A client with the token may keep its connection open while idle.
            trusted = true;
            writer.set_read_timeout(Some(IDLE))?;
        }
        let response = handle(shared, &request);
        write_response(&mut writer, &response, close)?;
        if close {
            break;
        }
    }
    let _ = writer.shutdown(Shutdown::Both);
    Ok(())
}

fn bad(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// One HTTP/1.1 request; `None` at a clean end of the connection.
pub fn read_request(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(path)) = (parts.next(), parts.next()) else {
        return Err(bad("malformed request line"));
    };
    let (method, path) = (method.to_owned(), path.to_owned());
    let mut headers = HashMap::new();
    let mut size = line.len();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 {
            return Err(bad("connection closed in the headers"));
        }
        size += h.len();
        if size > MAX_HEADERS {
            return Err(bad("headers too large"));
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let chunked = headers
        .get("transfer-encoding")
        .is_some_and(|t| t.to_ascii_lowercase().contains("chunked"));
    let body = if chunked {
        read_chunked(reader)?
    } else {
        let len: usize = headers
            .get("content-length")
            .map(|l| l.parse().map_err(|_| bad("bad Content-Length")))
            .transpose()?
            .unwrap_or(0);
        if len > MAX_BODY {
            return Err(bad("body too large"));
        }
        let mut body = vec![0; len];
        reader.read_exact(&mut body)?;
        body
    };
    Ok(Some(Request {
        method,
        path,
        headers,
        body,
    }))
}

fn read_chunked(reader: &mut impl BufRead) -> io::Result<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let mut size = String::new();
        reader.read_line(&mut size)?;
        let hex = size.trim().split(';').next().unwrap_or("");
        let n = usize::from_str_radix(hex, 16).map_err(|_| bad("bad chunk size"))?;
        if body.len() + n > MAX_BODY {
            return Err(bad("body too large"));
        }
        if n == 0 {
            // Trailers until the empty line.
            loop {
                let mut t = String::new();
                if reader.read_line(&mut t)? == 0 || t.trim().is_empty() {
                    return Ok(body);
                }
            }
        }
        let start = body.len();
        body.resize(start + n, 0);
        reader.read_exact(&mut body[start..])?;
        let mut crlf = [0; 2];
        reader.read_exact(&mut crlf)?;
    }
}

pub fn write_response(w: &mut impl Write, r: &Response, close: bool) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status));
    for (name, value) in &r.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n", r.body.len()));
    if close {
        head.push_str("Connection: close\r\n");
    }
    head.push_str("\r\n");
    w.write_all(head.as_bytes())?;
    w.write_all(&r.body)?;
    w.flush()
}

/// Whether `host` (a `Host` header, or an `Origin` without its scheme) names
/// this endpoint on the loopback interface.
pub fn loopback(host: &str, port: u16) -> bool {
    let Some((name, p)) = host.rsplit_once(':') else {
        return false;
    };
    p.parse::<u16>() == Ok(port) && matches!(name, "127.0.0.1" | "localhost" | "[::1]")
}

/// Constant-time comparison (the token must not leak through timing).
pub fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// The request carries the endpoint's bearer token.
fn authorized(shared: &Shared, req: &Request) -> bool {
    req.header("authorization")
        .and_then(|a| {
            a.strip_prefix("Bearer ")
                .or_else(|| a.strip_prefix("bearer "))
        })
        .is_some_and(|t| same(t.trim(), &shared.token))
}

fn handle(shared: &Shared, req: &Request) -> Response {
    if !req.header("host").is_some_and(|h| loopback(h, shared.port)) {
        return Response::text(403, "Host must be the loopback address");
    }
    if let Some(origin) = req.header("origin")
        && !origin
            .strip_prefix("http://")
            .is_some_and(|o| loopback(o, shared.port))
    {
        return Response::text(403, "cross-origin requests are not allowed");
    }
    if !authorized(shared, req) {
        let mut r = Response::text(
            401,
            "missing or wrong bearer token (see the BAE endpoint file)",
        );
        r.headers.push(("WWW-Authenticate", "Bearer".into()));
        return r;
    }
    if req.path.split('?').next() != Some(PATH) {
        return Response::text(404, "the MCP endpoint is /mcp");
    }
    let session_id = req.header(SESSION_HEADER).map(str::to_owned);
    match req.method.as_str() {
        "POST" => post(shared, req, session_id),
        "DELETE" => {
            let removed = session_id.and_then(|id| shared.sessions.lock().remove(&id));
            Response::empty(if removed.is_some() { 204 } else { 404 })
        }
        _ => {
            let mut r = Response::text(405, "use POST (this server sends no event streams)");
            r.headers.push(("Allow", "POST, DELETE".into()));
            r
        }
    }
}

fn is_initialize(msg: &Json) -> bool {
    msg.get("method").and_then(Json::as_str) == Some("initialize")
}

fn post(shared: &Shared, req: &Request, session_id: Option<String>) -> Response {
    let msg: Json = match bae_model::read_json(&req.body) {
        Ok(m) => m,
        Err(e) => {
            return Response::json(&serde_json::json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": crate::protocol::code::PARSE_ERROR, "message": format!("parse error: {e}") },
            }));
        }
    };
    let now = Instant::now();
    let (server, new_id) = if is_initialize(&msg) {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let server = (shared.make)();
        let mut sessions = shared.sessions.lock();
        sessions.retain(|_, s| now.duration_since(s.last_seen) < SESSION_TTL);
        sessions.insert(
            id.clone(),
            Session {
                server: server.clone(),
                connected: now,
                last_seen: now,
            },
        );
        (server, Some(id))
    } else {
        let Some(id) = session_id else {
            return Response::text(400, "missing Mcp-Session-Id: send initialize first");
        };
        let mut sessions = shared.sessions.lock();
        let Some(s) = sessions.get_mut(&id) else {
            return Response::text(404, "unknown session (BAE restarted?): initialize again");
        };
        s.last_seen = now;
        (s.server.clone(), None)
    };
    let reply = server.handle_message(msg);
    let mut response = match reply {
        Some(r) => Response::json(&r),
        None => Response::empty(202),
    };
    if let Some(id) = new_id {
        response.headers.push(("Mcp-Session-Id", id));
    }
    response
}

/// `bae mcp --attach`: pass newline-delimited JSON-RPC from `input` to the
/// endpoint on `127.0.0.1:port` and its replies to `output`, until end of input.
pub fn relay(
    port: u16,
    token: &str,
    input: impl BufRead,
    mut output: impl Write,
) -> io::Result<()> {
    let mut conn: Option<(BufReader<TcpStream>, TcpStream)> = None;
    let mut session: Option<String> = None;
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let (status, headers, body) = match post_line(&mut conn, port, token, &session, &line) {
            Ok(r) => r,
            // A dropped keep-alive connection: once more on a new one.
            Err(_) => {
                conn = None;
                post_line(&mut conn, port, token, &session, &line)?
            }
        };
        if let Some(id) = headers.get(SESSION_HEADER) {
            session = Some(id.clone());
        }
        match status {
            200 => {
                output.write_all(&body)?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
            202 | 204 => {}
            _ => {
                // Answer requests with the endpoint's complaint so the client
                // shows it instead of waiting.
                let id = serde_json::from_str::<Json>(&line)
                    .ok()
                    .and_then(|m| m.get("id").cloned());
                if let Some(id) = id {
                    let reply = serde_json::json!({
                        "jsonrpc": "2.0", "id": id,
                        "error": { "code": -32000, "message": format!("BAE: {status} {}", String::from_utf8_lossy(&body)) },
                    });
                    output.write_all(reply.to_string().as_bytes())?;
                    output.write_all(b"\n")?;
                    output.flush()?;
                }
            }
        }
    }
    if let (Some(id), Some((_, w))) = (&session, conn.as_mut()) {
        let _ = write!(
            w,
            "DELETE {PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nMcp-Session-Id: {id}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        );
    }
    Ok(())
}

type Reply = (u16, HashMap<String, String>, Vec<u8>);

fn post_line(
    conn: &mut Option<(BufReader<TcpStream>, TcpStream)>,
    port: u16,
    token: &str,
    session: &Option<String>,
    line: &str,
) -> io::Result<Reply> {
    if conn.is_none() {
        let stream = TcpStream::connect(("127.0.0.1", port))?;
        stream.set_nodelay(true)?;
        *conn = Some((BufReader::new(stream.try_clone()?), stream));
    }
    let (reader, writer) = conn.as_mut().expect("connected above");
    let mut head = format!(
        "POST {PATH} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\n",
        line.len()
    );
    if let Some(id) = session {
        head.push_str(&format!("Mcp-Session-Id: {id}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    writer.write_all(line.as_bytes())?;
    writer.flush()?;
    let mut status_line = String::new();
    if reader.read_line(&mut status_line)? == 0 {
        return Err(io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "BAE closed the connection",
        ));
    }
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| bad("malformed status line"))?;
    let mut headers = HashMap::new();
    loop {
        let mut h = String::new();
        if reader.read_line(&mut h)? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((name, value)) = h.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|l| l.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0; len];
    reader.read_exact(&mut body)?;
    if headers
        .get("connection")
        .is_some_and(|c| c.eq_ignore_ascii_case("close"))
    {
        *conn = None;
    }
    Ok((status, headers, body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_hosts_only() {
        assert!(loopback("127.0.0.1:4100", 4100));
        assert!(loopback("localhost:4100", 4100));
        assert!(loopback("[::1]:4100", 4100));
        assert!(!loopback("127.0.0.1:4101", 4100));
        assert!(!loopback("evil.example:4100", 4100));
        assert!(!loopback("127.0.0.1", 4100));
        assert!(same("abc", "abc") && !same("abc", "abd") && !same("abc", "ab"));
    }
}
