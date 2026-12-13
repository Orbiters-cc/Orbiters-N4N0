//! The front door: the one address an agent's MCP client is given. Streamable HTTP on 127.0.0.1, written by hand on the
//! standard library's sockets, as the rest of the tray service's listeners are. MCP's official Rust SDK (rmcp, Apache-2.0) is
//! sound, but its HTTP server brings tokio, hyper and axum into a process that has neither, for one POST route that answers
//! JSON: what it would save is the part this service must do its own way anyway (`Host`, `Origin` and token checks before
//! anything else).
//!
//! It speaks both eras of the protocol: `2026-07-28`, stateless, each request carrying its version in `_meta`, with
//! `server/discover`, the `Mcp-Method` and `Mcp-Name` headers and `resultType`; and `2025-11-25` to `2025-03-26`, for clients
//! that still start with `initialize` (it mints no session, which those revisions allow). Every answer is a single JSON
//! object: nothing here streams, and no stream is offered. A client that goes away during a call is noticed on its socket
//! and the call ends, releasing what it held.
//!
//! What answers behind it is an [`Answers`]: the add-on ([`behind::Behind`]), or [`closed::Closed`] where there is none. The address, the token
//! ([`keys`]) and what each client has of them ([`clients`]) are the app's either way.

pub mod behind;
pub mod clients;
pub mod closed;
pub mod keys;

use base64::Engine as _;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The current revision.
pub const MODERN: &str = "2026-07-28";
/// The revisions that start with `initialize`, newest first.
pub const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CLIENT_KEY: &str = "io.modelcontextprotocol/clientInfo";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";

const MAX_HEAD: usize = 16 * 1024;
const MAX_BODY: usize = 1 << 20;
/// Connections at most: a client keeps a few, and nothing else should be here.
const MAX_CONNECTIONS: usize = 16;
/// A connection that says nothing for this long goes.
const IDLE: Duration = Duration::from_secs(120);
/// A connection's socket is looked at this often: for the service stopping while it waits for a request, and during a call for
/// the client going away. It is the socket's read timeout.
const LOOK_EVERY: Duration = Duration::from_millis(200);


/// The address a client is given.
pub fn address_of(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}

/// What answers behind the front door, once a request passed every check of it.
pub trait Answers: Send + Sync {
    /// How it calls itself (`serverInfo`).
    fn info(&self) -> Value;
    /// What it says of itself to a client that connects.
    fn instructions(&self) -> String;
    /// Where the right token is, for a client given a wrong one (a sentence, or nothing).
    fn token_is(&self) -> &'static str {
        ""
    }
    /// How long a client may keep what was listed, in milliseconds.
    fn keep_ms(&self) -> u64;
    fn tools(&self) -> Value;
    fn resources(&self) -> Value;
    /// A resource's contents.
    fn resource(&self, uri: Option<&str>) -> Result<Value, (i64, String)>;
    fn prompts(&self) -> Value;
    fn prompt(&self, name: Option<&str>, arguments: &Value) -> Result<Value, (i64, String)>;
    /// Runs a tool: its result as MCP has it. `gone` becomes true when the client went away.
    fn call(&self, name: &str, arguments: &Value, gone: Arc<AtomicBool>) -> Value;
    /// A client made a request (`name`: what it calls itself, when it said).
    fn heard(&self, name: Option<&str>);
    /// Ten times a second while it listens.
    fn tick(&self) {}
}

/// Until a connection comes, for `most` at most.
#[cfg(target_os = "macos")]
fn wait_for_one(listener: &TcpListener, most: Duration) {
    use std::os::fd::AsRawFd;
    let mut fd = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: one descriptor of ours, alive for the call.
    unsafe { libc::poll(&mut fd, 1, most.as_millis().max(1) as i32) };
}

/// The same through Windows' poll (it was a look every 15 ms, some 67 a second with nobody there: BRG-7).
#[cfg(windows)]
fn wait_for_one(listener: &TcpListener, most: Duration) {
    use std::os::windows::io::AsRawSocket;
    // WSAPOLLFD, and POLLIN (POLLRDNORM | POLLRDBAND).
    #[repr(C)]
    struct PollFd {
        fd: usize,
        events: i16,
        revents: i16,
    }
    const POLLIN: i16 = 0x0300;
    #[link(name = "ws2_32")]
    extern "system" {
        fn WSAPoll(fds: *mut PollFd, n: u32, timeout: i32) -> i32;
    }
    let mut fd = PollFd { fd: listener.as_raw_socket() as usize, events: POLLIN, revents: 0 };
    // SAFETY: one socket of ours, alive for the call.
    if unsafe { WSAPoll(&mut fd, 1, most.as_millis().max(1) as i32) } < 0 {
        std::thread::sleep(Duration::from_millis(15));
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn wait_for_one(_: &TcpListener, _: Duration) {
    std::thread::sleep(Duration::from_millis(15));
}

/// A running listener. Dropping it closes the port and ends its connections and calls.
pub struct Server {
    port: u16,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    /// Listens on 127.0.0.1:`port` (0: any free one).
    pub fn start(answers: Arc<dyn Answers>, port: u16, token: String) -> std::io::Result<Self> {
        Self::start_looking_every(answers, port, token, LOOK_EVERY)
    }

    /// [`Server::start`] with its sockets looked at every `look` ([`LOOK_EVERY`]): a test makes it long, so that whether an
    /// answer waits for a look is plain whatever the speed of the machine.
    pub fn start_looking_every(answers: Arc<dyn Answers>, port: u16, token: String, look: Duration) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let connections = Arc::new(AtomicUsize::new(0));
        let shared = Arc::new(Shared { answers, token, port, look });
        let thread = std::thread::Builder::new().name("mcp-listen".into()).spawn(move || {
            let mut ticked = Instant::now();
            while !stopping.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if connections.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
                            connections.fetch_sub(1, Ordering::Relaxed);
                            continue;
                        }
                        let (shared, stop, count) = (shared.clone(), stopping.clone(), connections.clone());
                        let spawned = std::thread::Builder::new().name("mcp-client".into()).spawn(move || {
                            serve(&shared, stream, &stop);
                            count.fetch_sub(1, Ordering::Relaxed);
                        });
                        if spawned.is_err() {
                            connections.fetch_sub(1, Ordering::Relaxed);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => wait_for_one(&listener, Duration::from_millis(100).saturating_sub(ticked.elapsed())),
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
                if ticked.elapsed() >= Duration::from_millis(100) {
                    ticked = Instant::now();
                    shared.answers.tick();
                }
            }
        })?;
        Ok(Self { port, stop, thread: Some(thread) })
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Shared {
    answers: Arc<dyn Answers>,
    token: String,
    port: u16,
    look: Duration,
}

/// An HTTP request as read.
struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// An HTTP answer.
struct Reply {
    status: u16,
    reason: &'static str,
    extra: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn json(status: u16, reason: &'static str, body: &Value) -> Self {
        Self { status, reason, extra: "", body: body.to_string().into_bytes() }
    }

    /// A refusal, as a JSON-RPC error without an id.
    fn refused(status: u16, reason: &'static str, code: i64, message: &str) -> Self {
        Self::json(status, reason, &json!({ "jsonrpc": "2.0", "id": null, "error": { "code": code, "message": message } }))
    }
}

/// The name `Mcp-Name` carries: plain or `=?base64?…?=`.
fn decoded_name(value: &str) -> Option<String> {
    match value.strip_prefix("=?base64?").and_then(|v| v.strip_suffix("?=")) {
        Some(encoded) => String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded).ok()?).ok(),
        None => Some(value.to_string()),
    }
}

/// Whether a `Host` header names this listener: DNS rebinding sends a page's requests here under the attacker's name.
pub fn host_ok(host: Option<&str>, port: u16) -> bool {
    let Some(host) = host else { return false };
    let host = host.trim().to_ascii_lowercase();
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}") || host == format!("[::1]:{port}")
}

/// Whether an `Origin` header may be here: none (no browser sent this), or this listener's own. Never another site's.
pub fn origin_ok(origin: Option<&str>, port: u16) -> bool {
    let Some(origin) = origin else { return true };
    let origin = origin.trim().to_ascii_lowercase();
    origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}") || origin == format!("http://[::1]:{port}")
}

/// Whether the `Authorization` header holds the token, compared in constant time.
pub fn token_ok(header: Option<&str>, token: &str) -> bool {
    let Some(given) = header.and_then(|h| h.trim().strip_prefix("Bearer ")) else { return false };
    !token.is_empty() && same_token(given.trim(), token)
}

/// Whether a token is the one there is, in a time that does not depend on where they differ.
pub fn same_token(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// One connection: its requests, one after the other.
fn serve(shared: &Shared, mut stream: TcpStream, stop: &AtomicBool) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(shared.look));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));
    let mut buffered = Vec::new();
    while let Some(request) = read_request(&mut stream, &mut buffered, stop) {
        // A request that could not be read leaves the connection's bytes in no known state: it ends there.
        let (reply, goes_on) = match request {
            Ok(request) => (answer(shared, &request, &stream), true),
            Err(reply) => (reply, false),
        };
        if write_reply(&mut stream, &reply).is_err() || !goes_on {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

/// The next request, `None` when the connection ended, the service stopped, or it stayed quiet too long.
fn read_request(stream: &mut TcpStream, buffered: &mut Vec<u8>, stop: &AtomicBool) -> Option<Result<Request, Reply>> {
    let begin = Instant::now();
    let mut chunk = [0u8; 8192];
    let head_end = loop {
        if let Some(at) = buffered.windows(4).position(|w| w == b"\r\n\r\n") {
            break at;
        }
        if buffered.len() > MAX_HEAD {
            return Some(Err(Reply::refused(431, "Request Header Fields Too Large", -32600, "The request's headers are too long."))); // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
        }
        if !read_some(stream, &mut chunk, buffered, stop, begin)? {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffered[..head_end]).into_owned();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let mut words = first.split(' ');
    let (method, path) = (words.next().unwrap_or_default().to_string(), words.next().unwrap_or_default().to_string());
    let headers: Vec<(String, String)> = lines.filter_map(|l| l.split_once(':')).map(|(n, v)| (n.trim().to_string(), v.trim().to_string())).collect();
    let mut request = Request { method, path, headers, body: Vec::new() };
    if request.header("Transfer-Encoding").is_some() {
        return Some(Err(Reply::refused(411, "Length Required", -32600, "Send a Content-Length."))); // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
    }
    let length: usize = match request.header("Content-Length") {
        Some(value) => match value.parse() {
            Ok(length) => length,
            Err(_) => return Some(Err(Reply::refused(400, "Bad Request", -32600, "A Content-Length that is not a number."))), // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
        },
        None => 0,
    };
    if length > MAX_BODY {
        return Some(Err(Reply::refused(413, "Content Too Large", -32600, "The request is too large."))); // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
    }
    let start = head_end + 4;
    while buffered.len() < start + length {
        if !read_some(stream, &mut chunk, buffered, stop, begin)? {
            return None;
        }
    }
    request.body = buffered[start..start + length].to_vec();
    buffered.drain(..start + length);
    Some(Ok(request))
}

/// Reads what came. `Some(false)`: the connection ended; `None`: time to go.
fn read_some(stream: &mut TcpStream, chunk: &mut [u8], buffered: &mut Vec<u8>, stop: &AtomicBool, begin: Instant) -> Option<bool> {
    loop {
        if stop.load(Ordering::Relaxed) || begin.elapsed() > IDLE {
            return None;
        }
        match stream.read(chunk) {
            Ok(0) => return Some(false),
            Ok(n) => {
                buffered.extend_from_slice(&chunk[..n]);
                return Some(true);
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return Some(false),
        }
    }
}

fn write_reply(stream: &mut TcpStream, reply: &Reply) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n", // i18n: not shown
        reply.status,
        reply.reason,
        reply.body.len()
    );
    head.push_str(reply.extra);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(&reply.body)
}

/// The checks every request passes before anything is looked at, then the call.
fn answer(shared: &Shared, request: &Request, stream: &TcpStream) -> Reply {
    if !host_ok(request.header("Host"), shared.port) {
        return Reply::refused(403, "Forbidden", -32600, "This service answers only under its own address."); // i18n: not shown
    }
    if !origin_ok(request.header("Origin"), shared.port) {
        return Reply::refused(403, "Forbidden", -32600, "Requests from web pages are refused."); // i18n: not shown
    }
    let path = request.path.split('?').next().unwrap_or_default();
    if path != "/mcp" {
        return Reply::refused(404, "Not Found", -32600, "The MCP endpoint is /mcp."); // i18n: not shown
    }
    if !token_ok(request.header("Authorization"), &shared.token) {
        let mut reply = Reply::refused(401, "Unauthorized", -32600, format!("Wrong or missing token. {}", shared.answers.token_is()).trim_end()); // i18n: not shown (the MCP client reads this HTTP answer)
        reply.extra = "WWW-Authenticate: Bearer\r\n"; // i18n: not shown
        return reply;
    }
    if request.method != "POST" {
        let mut reply = Reply::refused(405, "Method Not Allowed", -32600, "This endpoint takes POST only: it offers no stream."); // i18n: not shown
        reply.extra = "Allow: POST\r\n"; // i18n: not shown
        return reply;
    }
    if !request.header("Content-Type").is_some_and(|c| c.to_ascii_lowercase().starts_with("application/json")) {
        return Reply::refused(415, "Unsupported Media Type", -32600, "Send application/json."); // i18n: not shown
    }
    let Ok(message) = serde_json::from_slice::<Value>(&request.body) else {
        return Reply::refused(400, "Bad Request", -32700, "The body is not JSON."); // i18n: not shown
    };
    if message.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Reply::refused(400, "Bad Request", -32600, "A JSON-RPC 2.0 message is expected."); // i18n: not shown
    }
    rpc(shared, request, &message, stream)
}

/// Which era a request is of, or what to answer it.
fn era(request: &Request, message: &Value) -> Result<Option<String>, Reply> {
    let id = message.get("id").cloned().unwrap_or(Value::Null);
    let declared = message["params"]["_meta"][VERSION_KEY].as_str();
    let header = request.header("MCP-Protocol-Version");
    let unsupported = |requested: &str| {
        let mut supported = vec![MODERN];
        supported.extend(LEGACY);
        Reply::json(
            400,
            "Bad Request", // i18n: not shown
            &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32022, "message": "Unsupported protocol version", "data": { "supported": supported, "requested": requested } } }),
        )
    };
    let Some(declared) = declared else {
        // Without the metadata: the older era, whose header (when sent) names a version it knows.
        return match header {
            Some(version) if !LEGACY.contains(&version) && version != MODERN => Err(unsupported(version)),
            Some(version) if version == MODERN => {
                Err(header_mismatch(&id, "MCP-Protocol-Version says the current revision, whose requests carry it in _meta too.")) // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
            }
            _ => Ok(None),
        };
    };
    if declared != MODERN {
        return Err(unsupported(declared));
    }
    if header != Some(declared) {
        return Err(header_mismatch(&id, "MCP-Protocol-Version does not match _meta.")); // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
    }
    Ok(Some(declared.to_string()))
}

fn header_mismatch(id: &Value, message: &str) -> Reply {
    Reply::json(400, "Bad Request", &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32020, "message": format!("Header mismatch: {message}") } })) // i18n: not shown
}

/// `Mcp-Method` and `Mcp-Name` say what the body says.
fn headers_match(request: &Request, method: &str, message: &Value) -> Result<(), String> {
    match request.header("Mcp-Method") {
        Some(value) if value == method => {}
        Some(value) => return Err(format!("Mcp-Method {value} does not match {method}.")), // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
        None => return Err("Mcp-Method is missing.".into()), // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
    }
    let named = match method {
        "tools/call" | "prompts/get" => message["params"]["name"].as_str(),
        "resources/read" => message["params"]["uri"].as_str(),
        _ => return Ok(()),
    };
    let header = request.header("Mcp-Name").ok_or("Mcp-Name is missing.")?; // i18n: not shown
    if decoded_name(header).as_deref() != named {
        return Err("Mcp-Name does not match the body.".to_string()); // i18n: not shown (the MCP client reads this HTTP/JSON-RPC answer)
    }
    Ok(())
}

/// One JSON-RPC message, after the checks.
fn rpc(shared: &Shared, request: &Request, message: &Value, stream: &TcpStream) -> Reply {
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response from a client that has been sent no request: nothing to do.
        return Reply { status: 202, reason: "Accepted", extra: "", body: Vec::new() }; // i18n: not shown
    };
    let id = message.get("id").cloned();
    let Some(id) = id.filter(|i| !i.is_null()) else {
        // Notifications: `notifications/initialized`, `notifications/cancelled`.
        shared.answers.heard(None);
        return Reply { status: 202, reason: "Accepted", extra: "", body: Vec::new() }; // i18n: not shown
    };
    let modern = match method {
        "initialize" => None,
        "server/discover" if message["params"]["_meta"][VERSION_KEY].is_null() && request.header("MCP-Protocol-Version").is_none() => None,
        _ => match era(request, message) {
            Ok(modern) => modern,
            Err(reply) => return reply,
        },
    };
    if modern.is_some() {
        if let Err(why) = headers_match(request, method, message) {
            return header_mismatch(&id, &why);
        }
    }
    let client = message["params"]["_meta"][CLIENT_KEY]["name"].as_str().or(message["params"]["clientInfo"]["name"].as_str());
    shared.answers.heard(client);
    let result = match method {
        "initialize" => {
            let asked = message["params"]["protocolVersion"].as_str().unwrap_or_default();
            let version = if LEGACY.contains(&asked) { asked } else { LEGACY[0] };
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                "serverInfo": shared.answers.info(),
                "instructions": shared.answers.instructions(),
            }))
        }
        "ping" => Ok(json!({})),
        "server/discover" => {
            let mut supported = vec![MODERN];
            supported.extend(LEGACY);
            Ok(json!({
                "supportedVersions": supported,
                "capabilities": { "tools": {}, "resources": {}, "prompts": {} },
                "instructions": shared.answers.instructions(),
                "ttlMs": shared.answers.keep_ms(),
                "cacheScope": "private",
                "serverInfo": shared.answers.info(),
            }))
        }
        "tools/list" => Ok(with_cache(shared, json!({ "tools": shared.answers.tools() }), modern.is_some())),
        "resources/list" => Ok(with_cache(shared, json!({ "resources": shared.answers.resources() }), modern.is_some())),
        "resources/templates/list" => Ok(with_cache(shared, json!({ "resourceTemplates": [] }), modern.is_some())),
        "resources/read" => shared.answers.resource(message["params"]["uri"].as_str()).map(|contents| with_cache(shared, json!({ "contents": contents }), modern.is_some())),
        "prompts/list" => Ok(with_cache(shared, json!({ "prompts": shared.answers.prompts() }), modern.is_some())),
        "prompts/get" => shared.answers.prompt(message["params"]["name"].as_str(), &message["params"]["arguments"]),
        "tools/call" => Ok(call_tool(shared, message, stream)),
        _ => {
            let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } });
            return if modern.is_some() { Reply::json(404, "Not Found", &body) } else { Reply::json(200, "OK", &body) }; // i18n: not shown
        }
    };
    match result {
        Ok(result) => Reply::json(200, "OK", &json!({ "jsonrpc": "2.0", "id": id, "result": decorate(shared, result, modern.is_some()) })),
        Err((code, message)) => {
            let body = json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
            Reply::json(200, "OK", &body)
        }
    }
}

/// What the current revision wants on what may be cached.
fn with_cache(shared: &Shared, mut result: Value, modern: bool) -> Value {
    if modern {
        result["ttlMs"] = json!(shared.answers.keep_ms());
        result["cacheScope"] = json!("private");
    }
    result
}

/// What the current revision wants on every result.
fn decorate(shared: &Shared, mut result: Value, modern: bool) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        let info = result.as_object_mut().and_then(|o| o.remove("serverInfo")).unwrap_or_else(|| shared.answers.info());
        result["_meta"] = json!({ SERVER_KEY: info });
    }
    result
}

/// Runs a tool; a client going away while it runs ends it.
fn call_tool(shared: &Shared, message: &Value, stream: &TcpStream) -> Value {
    let name = message["params"]["name"].as_str().unwrap_or_default();
    // No arguments given is `{}`; an explicit `null` stays one, and the tool's schema refuses it.
    let args = message["params"].get("arguments").cloned().unwrap_or_else(|| json!({}));
    let gone = Arc::new(AtomicBool::new(false));
    let finished = Arc::new(AtomicBool::new(false));
    // It only looks, and ends at its next look once the call is over: the answer does not wait for that.
    if let Ok(socket) = stream.try_clone() {
        let (gone, finished) = (gone.clone(), finished.clone());
        std::thread::spawn(move || {
            let mut byte = [0u8; 1];
            // The socket's short read timeout ([`LOOK_EVERY`]) makes this a look every fifth of a second.
            while !finished.load(Ordering::Relaxed) {
                match socket.peek(&mut byte) {
                    Ok(0) => {
                        gone.store(true, Ordering::Relaxed);
                        return;
                    }
                    Ok(_) => std::thread::sleep(Duration::from_millis(50)),
                    Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                    Err(_) => {
                        gone.store(true, Ordering::Relaxed);
                        return;
                    }
                }
            }
        });
    }
    let result = shared.answers.call(name, &args, gone.clone());
    finished.store(true, Ordering::Relaxed);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_quiet_listener_waits_for_its_housekeeping_deadline() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let every = Duration::from_millis(100);
        let sample = |wait: &dyn Fn(Duration)| {
            let mut ticked = Instant::now();
            let end = ticked + every * 6;
            let mut waits = 0;
            while Instant::now() < end {
                assert_eq!(listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
                wait(every.saturating_sub(ticked.elapsed()));
                waits += 1;
                if ticked.elapsed() >= every {
                    ticked = Instant::now();
                }
            }
            waits
        };
        let before = sample(&|_| std::thread::sleep(Duration::from_millis(15)));
        let after = sample(&|until| wait_for_one(&listener, until));
        println!("BRG-7, quiet listener waits in 600 ms: {before} -> {after}");
        // Windows may round a wait short of the deadline. Allow extra
        // waits at those boundaries while detecting the old 15 ms cadence.
        assert!(after <= 18, "a quiet listener completed {after} waits");
    }

    #[test]
    fn only_this_listeners_own_name_passes_host_and_origin() {
        let port = 47615;
        assert!(host_ok(Some("127.0.0.1:47615"), port));
        assert!(host_ok(Some("LOCALHOST:47615"), port));
        for host in [None, Some("evil.example"), Some("evil.example:47615"), Some("127.0.0.1"), Some("127.0.0.1:1"), Some("127.0.0.1.evil.example:47615")] {
            assert!(!host_ok(host, port), "{host:?}");
        }
        assert!(origin_ok(None, port), "no browser sent this");
        assert!(origin_ok(Some("http://127.0.0.1:47615"), port));
        for origin in ["https://evil.example", "http://127.0.0.1:1", "http://127.0.0.1:47615.evil.example", "null", ""] {
            assert!(!origin_ok(Some(origin), port), "{origin}");
        }
    }

    #[test]
    fn the_token_is_a_bearer_token() {
        assert!(token_ok(Some("Bearer abc"), "abc"));
        assert!(token_ok(Some(" Bearer abc "), "abc"));
        for header in [None, Some("abc"), Some("Bearer abd"), Some("Bearer "), Some("Basic abc"), Some("bearer abc")] {
            assert!(!token_ok(header, "abc"), "{header:?}");
        }
        assert!(!token_ok(Some("Bearer "), ""), "no token, no way in");
    }

    #[test]
    fn a_name_in_base64_is_read() {
        assert_eq!(decoded_name("=?base64?SGVsbG8sIOS4lueVjA==?=").as_deref(), Some("Hello, 世界"));
        assert_eq!(decoded_name("walk").as_deref(), Some("walk"));
        assert_eq!(decoded_name("=?base64?***?="), None);
    }
}
