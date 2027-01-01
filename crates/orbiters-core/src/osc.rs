//! OSC with VRChat. Orbiters - N4N0 receives avatar parameters through OSCQuery: it advertises a small OSC
//! server over mDNS (`_osc._udp`, `_oscjson._tcp`), VRChat discovers it and sends what its tree asks for:
//! `/avatar` brings `/avatar/change` and every avatar parameter (face tracking included, whichever app writes
//! it), `/tracking/vrsystem` the headset and wrist poses once the person allows it in VRChat's Tracking & IK
//! menu. That way it coexists with VRCFT, VRCOSC and other OSC apps instead of fighting for port 9001.
//! VRChat sends values when they change; its own OSCQuery service tells the current ones ([`OscService::vrchat_values`]).
//! Messages to VRChat (camera, dolly, HUD parameters) go to its input port (9000 by default).
//!
//! The desktop talks with the VRChat on its own machine, over the loopback interface ([`Network::Loopback`]). A phone
//! talks with VRChat on a Quest on the same Wi-Fi ([`Network::Lan`]): the services listen on the phone's address there
//! and are announced with it, messages go to the Quest's input port, and only that Quest is heard. The Quest takes no
//! launch options, so it finds the phone only through these announcements: the app holds Android's multicast lock
//! while the service runs, and starts it again when the Wi-Fi changes (another address).
//!
//! A phone whose system keeps mDNS to itself (iOS: multicast takes an entitlement Apple grants, Bonjour does not) uses
//! [`Discovery::Platform`]: the system's Bonjour registers the services and browses, the app hands what it sees to
//! [`OscService::saw`], and the answers VRChat takes also go to the chosen VRChat directly ([`announce`]).

use crate::locks::*;
use orbiters_i18n::tr;
use rosc::{OscMessage, OscPacket, OscType};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum OscValue {
    Bool(bool),
    Int(i32),
    Float(f32),
    Text(String),
}

impl OscValue {
    pub fn truthy(&self) -> bool {
        match self {
            OscValue::Bool(b) => *b,
            OscValue::Int(i) => *i != 0,
            OscValue::Float(f) => *f > 0.5,
            OscValue::Text(t) => !t.is_empty(),
        }
    }

    /// `None` also for a float that is not a finite number (NaN, an infinity, a double beyond a float's range).
    pub fn from_osc(arg: &OscType) -> Option<Self> {
        Some(match arg {
            OscType::Bool(b) => OscValue::Bool(*b),
            OscType::Int(i) => OscValue::Int(*i),
            OscType::Float(f) if f.is_finite() => OscValue::Float(*f),
            OscType::Double(d) if (*d as f32).is_finite() => OscValue::Float(*d as f32),
            // A long beyond an int keeps its size, as a float, rather than wrapping around.
            OscType::Long(l) => i32::try_from(*l).map_or(OscValue::Float(*l as f32), OscValue::Int),
            OscType::String(s) => OscValue::Text(s.clone()),
            _ => return None,
        })
    }

    /// [`OscValue::from_osc`] taking the argument: a text is moved rather than copied.
    fn from_osc_owned(arg: OscType) -> Option<Self> {
        match arg {
            OscType::String(s) => Some(OscValue::Text(s)),
            other => Self::from_osc(&other),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OscEvent {
    /// `/avatar/parameters/<name>`.
    Parameter {
        name: String,
        value: OscValue,
    },
    AvatarChanged {
        id: String,
    },
    /// Any other message (`/avatar/eyeheight`, `/tracking/vrsystem/head/pose`, ...), all its arguments.
    Values {
        address: String,
        values: Vec<OscValue>,
    },
}

pub const PARAMETERS_PREFIX: &str = "/avatar/parameters/";
pub const AVATAR_CHANGE: &str = "/avatar/change";
/// The avatar's name as set in its SDK (newer VRChat versions): in VRChat's OSCQuery tree, which carries it whole in
/// UTF-8 (its UDP messages may not yet), read once the avatar changed.
pub const AVATAR_NAME: &str = "/avatar/name";
/// N4N0's capture kit (contracts' `n4n0::params::CAPTURE_*`, `Docs/rig-frames.md`): its record toggle (N4N0 › Record
/// in the Action Menu, or the app while it records), whose changes start and stop recording, and its depth-frames
/// toggle. [`CAPTURE_PARAMETERS`] are all of N4N0's capture parameters, the camera rig's included: the app's own.
pub const RECORD_PARAMETER: &str = crate::contracts::n4n0::params::CAPTURE_RECORD;

/// Whether the avatar in this VRChat tree has the capture kit (`None`: the tree says nothing of the avatar).
pub fn capture_kit_in(vrchat: &[(String, OscValue)]) -> Option<bool> {
    let says = vrchat.iter().any(|(p, _)| p.starts_with(PARAMETERS_PREFIX));
    says.then(|| vrchat.iter().any(|(p, _)| p.strip_prefix(PARAMETERS_PREFIX) == Some(RECORD_PARAMETER)))
}
/// Whether the worn avatar's kit draws the camera marks, as VRChat's tree says: `None` when it says nothing of the avatar.
pub fn capture_marks_in(vrchat: &[(String, OscValue)]) -> Option<bool> {
    let says = vrchat.iter().any(|(p, _)| p.starts_with(PARAMETERS_PREFIX));
    says.then(|| vrchat.iter().any(|(p, _)| p.strip_prefix(PARAMETERS_PREFIX) == Some(MARKS_PARAMETER)))
}
pub const DEPTH_FRAMES_PARAMETER: &str = crate::contracts::n4n0::params::CAPTURE_DEPTH;
pub const CAPTURE_PARAMETERS: [&str; 10] = crate::contracts::n4n0::params::CAPTURE;
/// While on, the capture kit draws its camera marks into the handheld camera's frames (`Docs/camera-marks.md`); an avatar built before has none.
pub const MARKS_PARAMETER: &str = crate::contracts::n4n0::params::CAPTURE_MARKS;
/// Flipped while recording without the wearer: an avatar uploaded before it could be built has no such parameter.
pub const HIDE_SELF_PARAMETER: &str = crate::contracts::n4n0::params::CAPTURE_HIDE_SELF;

/// What VRChat sent last for each address (all of a message's arguments, and when, on the shared clock): a session's
/// initial values, N4N0's carried parameters, the camera's mode. An avatar change forgets the last avatar's parameters
/// (a session started then lists the avatar worn, not every avatar worn before); past [`Latest::MOST`] addresses, a new
/// one is not kept. It reads as the map it keeps.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Latest {
    values: HashMap<String, (Vec<OscValue>, u64)>,
}

impl Latest {
    /// Addresses kept at most: an avatar's parameters, the poses and the camera are a few hundred.
    pub const MOST: usize = 4096;

    /// What VRChat just sent to `address`, at `at_ns`.
    pub fn record(&mut self, address: String, values: Vec<OscValue>, at_ns: u64) {
        if address == AVATAR_CHANGE {
            self.values.retain(|a, _| !a.starts_with(PARAMETERS_PREFIX));
        }
        // Changed in place: most messages are an address already known.
        if let Some(latest) = self.values.get_mut(&address) {
            *latest = (values, at_ns);
        } else if self.values.len() < Self::MOST {
            self.values.insert(address, (values, at_ns));
        }
    }

    /// What was said at `address` is not known any more.
    pub fn forget(&mut self, address: &str) {
        self.values.remove(address);
    }

    /// The first argument VRChat last sent to `address`.
    pub fn first(&self, address: &str) -> Option<OscValue> {
        self.values.get(address).and_then(|(v, _)| v.first().cloned())
    }
}

impl std::ops::Deref for Latest {
    type Target = HashMap<String, (Vec<OscValue>, u64)>;

    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

/// What VRChat sends that the app reads: everything under these (the avatar, its changes and parameters; the headset
/// and wrist poses; the camera). Anything else that reaches the port is dropped where it arrives.
const ACCEPTED: [&str; 3] = ["/avatar/", "/tracking/vrsystem/", "/usercamera/"];
/// The longest address, and the most arguments, of a message passed on: VRChat's addresses are a few dozen bytes and
/// a pose has six floats, while one datagram could hold thousands of arguments, each a sample to record.
const MAX_ADDRESS: usize = 512;
const MAX_ARGUMENTS: usize = 16;

/// Turns one OSC packet (bundles included) into events, in the packet's order. Only what the app reads passes
/// ([`ACCEPTED`] addresses of at most [`MAX_ADDRESS`] bytes, with at most [`MAX_ARGUMENTS`] arguments).
pub fn events_from_packet(packet: &OscPacket, out: &mut Vec<OscEvent>) {
    take_events(packet.clone(), out);
}

/// [`events_from_packet`] taking the packet: addresses and texts are moved into the events, not copied.
fn take_events(packet: OscPacket, out: &mut Vec<OscEvent>) {
    // A list instead of recursion: how deep bundles nest is up to the sender.
    let mut todo = vec![packet];
    while let Some(packet) = todo.pop() {
        match packet {
            OscPacket::Message(m) => out.extend(event_of(m.addr, m.args)),
            OscPacket::Bundle(b) => todo.extend(b.content.into_iter().rev()),
        }
    }
}

/// The event of one message; `None` for one the app does not read.
fn event_of(mut address: String, args: Vec<OscType>) -> Option<OscEvent> {
    if address.len() > MAX_ADDRESS || args.len() > MAX_ARGUMENTS || !ACCEPTED.iter().any(|prefix| address.starts_with(prefix)) {
        return None;
    }
    if address.starts_with(PARAMETERS_PREFIX) {
        let value = args.into_iter().next().and_then(OscValue::from_osc_owned)?;
        address.drain(..PARAMETERS_PREFIX.len());
        return (!address.is_empty()).then_some(OscEvent::Parameter { name: address, value });
    }
    if address == AVATAR_CHANGE {
        return match args.into_iter().next() {
            Some(OscType::String(id)) if is_avatar_id(&id) => Some(OscEvent::AvatarChanged { id }),
            _ => None,
        };
    }
    // A float that is not a number has no meaning for any reader, and cannot travel in the app's state (JSON writes
    // it as null, which no number reads): the message is let go whole, as a pose with one value missing would mislead.
    if args.iter().any(|a| matches!(a, OscType::Float(_) | OscType::Double(_)) && OscValue::from_osc(a).is_none()) {
        return None;
    }
    let values: Vec<OscValue> = args.into_iter().filter_map(OscValue::from_osc_owned).collect();
    (!values.is_empty()).then_some(OscEvent::Values { address, values })
}

/// An avatar id as VRChat sends it (`avtr_` and a UUID, or a local test build's): it names files (the avatar's
/// manifest), so nothing that could lead out of a folder.
fn is_avatar_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-:".contains(&c))
}

/// Deepest nesting of bundles, and of arrays in a message's arguments, that the receiver decodes. rosc decodes
/// bundles recursively and nested arrays are dropped recursively: one datagram nested a few thousand deep would
/// overflow the receiving thread's stack. VRChat sends plain messages.
const MAX_NESTING: usize = 16;

/// Whether the bundles and arrays of a datagram nest at most [`MAX_NESTING`] deep, found without recursing.
/// Malformed sizes end the scan there: rosc refuses the packet before it reaches anything deeper.
fn nesting_within_limit(data: &[u8]) -> bool {
    // Elements still to look at: their bytes and how many bundles hold them.
    let mut todo = vec![(data, 0usize)];
    while let Some((element, depth)) = todo.pop() {
        if element.starts_with(b"#bundle\0") {
            if depth >= MAX_NESTING {
                return false;
            }
            // After the tag and the time tag: elements, each a big-endian size, then that many bytes.
            let mut rest = element.get(16..).unwrap_or(&[]);
            while let Some((size, after)) = rest.split_first_chunk::<4>() {
                let Some(inner) = after.get(..u32::from_be_bytes(*size) as usize) else { break };
                todo.push((inner, depth + 1));
                rest = &after[inner.len()..];
            }
        } else if array_depth(element) > MAX_NESTING {
            return false;
        }
    }
    true
}

/// How deep a message's arguments nest arrays (`[` in its type tags).
fn array_depth(message: &[u8]) -> usize {
    // The address, null-terminated and padded to four bytes, then the type tags (",f[ii]").
    let Some(end) = message.iter().position(|&b| b == 0) else { return 0 };
    let tags = message.get((end + 4) & !3..).unwrap_or(&[]);
    let (mut depth, mut deepest) = (0usize, 0usize);
    for &tag in tags.iter().take_while(|&&t| t != 0) {
        match tag {
            b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    deepest
}

/// OSCQuery node tree: all of `/avatar` (avatar changes and every parameter), the headset and wrist poses, and
/// the parameters named here (the Action Menu toggle) listed explicitly.
pub fn query_tree(parameters: &[String]) -> serde_json::Value {
    let mut params = serde_json::Map::new();
    for p in parameters {
        params.insert(
            p.clone(),
            serde_json::json!({ "FULL_PATH": format!("{PARAMETERS_PREFIX}{p}"), "TYPE": "T", "ACCESS": 2, "DESCRIPTION": "Orbiters - N4N0" }),
        );
    }
    let pose = |part: &str| {
        serde_json::json!({ "FULL_PATH": format!("/tracking/vrsystem/{part}"), "ACCESS": 0, "CONTENTS": {
            "pose": { "FULL_PATH": format!("/tracking/vrsystem/{part}/pose"), "TYPE": "ffffff", "ACCESS": 2 }
        } })
    };
    serde_json::json!({
        "DESCRIPTION": "root node", "FULL_PATH": "/", "ACCESS": 0,
        "CONTENTS": {
            "avatar": { "FULL_PATH": "/avatar", "ACCESS": 0, "CONTENTS": {
                "change": { "FULL_PATH": AVATAR_CHANGE, "TYPE": "s", "ACCESS": 2 },
                "parameters": { "FULL_PATH": "/avatar/parameters", "ACCESS": 0, "CONTENTS": params }
            } },
            "tracking": { "FULL_PATH": "/tracking", "ACCESS": 0, "CONTENTS": {
                "vrsystem": { "FULL_PATH": "/tracking/vrsystem", "ACCESS": 0, "CONTENTS": {
                    "head": pose("head"), "leftwrist": pose("leftwrist"), "rightwrist": pose("rightwrist")
                } }
            } }
        }
    })
}

/// The OSCQuery service's HOST_INFO: where its OSC server listens (`osc_ip`: 127.0.0.1 for the desktop, the phone's
/// Wi-Fi address on the network).
pub fn host_info(name: &str, osc_ip: Ipv4Addr, osc_port: u16) -> serde_json::Value {
    serde_json::json!({
        "NAME": name, "OSC_IP": osc_ip.to_string(), "OSC_PORT": osc_port, "OSC_TRANSPORT": "UDP",
        "EXTENSIONS": { "ACCESS": true, "CLIPMODE": false, "RANGE": true, "TYPE": true, "VALUE": true }
    })
}

/// How long [`OscService`]'s `Drop` rings its receiving thread before it leaves it to itself. A minute in this crate's tests,
/// so that a stop whose ringing is not heard takes a minute and shows, whatever the speed of the machine (with a second, a
/// busy one could not tell them apart). Two seconds for the person who quits (production 60288: 15.5 s): the thread ends with the
/// app anyway.
const RING_FOR: Duration = if cfg!(test) { Duration::from_secs(60) } else { Duration::from_secs(2) };

/// How long one read of the receiving thread waits at most, so that it ends by itself where its wake-up does not arrive, and lets its
/// port go: a wake-up a second at rest. Not on Windows, which can lose a datagram that comes just as such a read gives up (see
/// [`OscService::start_with`]).
const READ_FOR: Option<Duration> = if cfg!(windows) { None } else { Some(Duration::from_secs(1)) };

/// Whether `version` has yet to report what `file` keeps, and that it does now: once a version on a computer, not at each of its quits.
/// What cannot be kept is not reported, for the same reason.
fn first_of_version(file: &std::path::Path, version: &str) -> bool {
    if std::fs::read(file).is_ok_and(|kept| kept == version.as_bytes()) {
        return false;
    }
    if let Some(folder) = file.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    crate::write_atomic(file, version.as_bytes()).is_ok()
}

/// Why the receiving thread did not hear that it stops, as far as this side can tell.
fn unheard(handing_over: bool, rang: &std::io::Result<usize>) -> &'static str {
    match rang {
        _ if handing_over => "it is still handing over what it received", // i18n: not shown (the log)
        Err(_) => "its wake-up could not be sent",                         // i18n: not shown (the log)
        Ok(_) => "its wake-up was sent and did not arrive",                // i18n: not shown (the log)
    }
}

/// OSCQuery requests answered at once at most: each has a thread for up to a second and a half.
const MAX_ANSWERING: usize = 8;

/// Answers one OSCQuery request: HOST_INFO, the tree, or 404. The request may come in pieces, but whole within half a
/// second; the answer is given up on after a second (a client that stops reading).
fn serve_http(mut stream: TcpStream, tree: &str, host: &str) {
    let deadline = Instant::now() + Duration::from_millis(500);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let mut buf = [0u8; 2048];
    let mut n = 0;
    while n < buf.len() && !buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match stream.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(read) => n += read,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    let request = String::from_utf8_lossy(&buf[..n]);
    // No whole request line: no answer (half a line would read as the root).
    let Some((line, _)) = request.split_once("\r\n") else { return };
    let Some(path) = line.split_whitespace().nth(1) else { return };
    let (status, body) = if path.contains("HOST_INFO") {
        ("200 OK", host)
    } else if path == "/" || path.starts_with("/?") || path.starts_with("/avatar") || path.starts_with("/tracking") {
        ("200 OK", tree)
    } else {
        ("404 Not Found", "{}") // i18n: not shown (an HTTP answer, a request, or a test-only error)
    };
    let response = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()); // i18n: not shown (an HTTP answer, a request, or a test-only error)
    let _ = stream.write_all(response.as_bytes());
}

/// Largest answer [`http_get`] reads: VRChat's `/avatar` tree with every parameter of a big avatar is a few
/// hundred kilobytes.
const MAX_ANSWER: usize = 8 << 20;

/// `GET path` over HTTP/1.1 (identity or chunked body), for OSCQuery trees. `timeout` bounds the whole request,
/// answer included, which may be at most [`MAX_ANSWER`] bytes.
pub fn http_get(addr: SocketAddr, path: &str, timeout: Duration) -> anyhow::Result<String> {
    let (status, body) = http_request(addr, path, timeout)?;
    if status != 200 {
        return Err(http_status(status));
    }
    Ok(String::from_utf8(body)?)
}

/// `path` with the bytes a request line cannot hold written `%XX` (a parameter's name may hold a space).
fn encode_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~?=&!$'()*+,;:@".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// An answer of another status than 200: shown as before, and its status said to the log.
fn http_status(status: u16) -> anyhow::Error {
    crate::app_log::fault("HTTP status", Some(status as i64), tr!("HTTP status {status}", status = status)) // i18n: not shown (the log)
}

/// [`http_get`] with the answer's status: (status, body).
fn http_request(addr: SocketAddr, path: &str, timeout: Duration) -> anyhow::Result<(u16, Vec<u8>)> {
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_write_timeout(Some(timeout))?;
    let path = encode_path(path);
    // One write: `write!` would send every piece in its own segment.
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nAccept: application/json\r\nConnection: close\r\n\r\n").as_bytes())?; // i18n: not shown (an HTTP answer, a request, or a test-only error)
    let mut raw = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            let shown = tr!("no complete answer from {addr} within {ms} ms", addr = addr, ms = timeout.as_millis());
            return Err(crate::app_log::fault("no complete answer in ms", Some(timeout.as_millis() as i64), shown)); // i18n: not shown (the log)
        }
        stream.set_read_timeout(Some(left))?;
        let n = match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        };
        if raw.len() + n > MAX_ANSWER {
            let shown = tr!("the answer from {addr} is over {size} MB", addr = addr, size = MAX_ANSWER >> 20);
            return Err(crate::app_log::fault("answer over MB", Some((MAX_ANSWER >> 20) as i64), shown)); // i18n: not shown (the log)
        }
        raw.extend_from_slice(&chunk[..n]);
    }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(|| {
        // Nothing at all: VRChat closed the connection without a word (loading a world, quitting).
        let what = if raw.is_empty() { "connection closed without an answer" } else { "no HTTP header" }; // i18n: not shown (the log)
        crate::app_log::fault(what, (!raw.is_empty()).then_some(raw.len() as i64), tr("no HTTP header"))
    })?;
    let head = String::from_utf8_lossy(&raw[..split]).to_ascii_lowercase();
    let status = head.strip_prefix("http/1.").and_then(|h| h.split_whitespace().nth(1)).and_then(|s| s.parse::<u16>().ok());
    let status = status.ok_or_else(|| {
        let shown = tr!("not an HTTP answer: {first_line}", first_line = head.lines().next().unwrap_or(""));
        crate::app_log::fault("not an HTTP answer", None, shown) // i18n: not shown (the log)
    })?;
    let body = &raw[split + 4..];
    let body = if head.contains("transfer-encoding: chunked") { dechunk(body)? } else { body.to_vec() };
    Ok((status, body))
}

fn dechunk(mut data: &[u8]) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = data.windows(2).position(|w| w == b"\r\n").ok_or_else(|| crate::app_log::fault("bad chunk", None, tr("bad chunk")))?; // i18n: not shown (the log)
        let size_text = String::from_utf8_lossy(&data[..line_end]);
        let size = usize::from_str_radix(size_text.split(';').next().unwrap_or("").trim(), 16)?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Ok(out);
        }
        if data.len() < size {
            return Err(crate::app_log::fault("truncated chunk", None, tr("truncated chunk"))); // i18n: not shown (the log)
        }
        out.extend_from_slice(&data[..size]);
        data = data.get(size + 2..).unwrap_or(&[]);
    }
}

/// What VRChat's OSCQuery answers for `/avatar` while it has no avatar tree (404: just started, no avatar loaded yet).
/// VRChat answered: no failure to count, nor to warn of (batch 1214, production 489: "VRChat has not answered for 60 s
/// (31 reads in a row), the last: HTTP status 404", from 6 people). What was known of the avatar stays, as for a miss.
pub const NO_AVATAR_TREE: &str = "no avatar tree"; // i18n: not shown (the log)

/// Whether `e` is VRChat answering that it has no avatar tree ([`NO_AVATAR_TREE`]).
pub fn no_avatar_tree(e: &anyhow::Error) -> bool {
    crate::app_log::fault_of(e).is_some_and(|f| f.what == NO_AVATAR_TREE)
}

/// Current values VRChat reports through its OSCQuery tree at `addr` ([`OscService::vrchat_query`]): the avatar
/// (`/avatar/change`) and every avatar parameter, by address. `timeout` bounds the whole request. VRChat answering 404 is
/// the error [`no_avatar_tree`] tells apart.
pub fn vrchat_values(addr: SocketAddr, timeout: Duration) -> anyhow::Result<Vec<(String, OscValue)>> {
    let (status, body) = http_request(addr, "/avatar", timeout)?;
    if status == 404 {
        return Err(crate::app_log::fault(NO_AVATAR_TREE, Some(404), tr!("HTTP status {status}", status = status)));
    }
    if status != 200 {
        return Err(http_status(status));
    }
    let tree: serde_json::Value = serde_json::from_str(&String::from_utf8(body)?)?;
    let mut out = Vec::new();
    tree_values(&tree, &mut out);
    Ok(out)
}

/// VRChat's camera as its OSCQuery tree at `addr` has it (`/usercamera/Mode`, `/usercamera/Streaming`…): empty when
/// the tree has no such node (VRChat before 2025.3.3) or VRChat did not answer within `timeout`.
pub fn vrchat_camera_values(addr: SocketAddr, timeout: Duration) -> Vec<(String, OscValue)> {
    let mut out = Vec::new();
    if let Some(tree) = http_get(addr, "/usercamera", timeout).ok().and_then(|body| serde_json::from_str::<serde_json::Value>(&body).ok()) {
        tree_values(&tree, &mut out);
    }
    out
}

/// The current value of one node of VRChat's OSCQuery tree at `addr` (`/avatar/parameters/OrbitersRecord`): `None`
/// when VRChat has no such node (the avatar worn has no such parameter); an error when VRChat could not tell (not
/// reached, no answer within `timeout`, a node without a value).
pub fn vrchat_value(addr: SocketAddr, path: &str, timeout: Duration) -> anyhow::Result<Option<OscValue>> {
    let (status, body) = http_request(addr, path, timeout)?;
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        return Err(http_status(status));
    }
    let node: serde_json::Value = serde_json::from_slice(&body)?;
    let mut values = Vec::new();
    tree_values(&node, &mut values);
    let value = values.into_iter().find(|(p, _)| p == path).map(|(_, v)| v);
    value.map(Some).ok_or_else(|| anyhow::anyhow!("{}", tr!("VRChat's {path} has no value", path = path)))
}

/// Every value of one node of VRChat's OSCQuery tree at `addr`, when they are all numbers (`/usercamera/Pose`: six).
pub fn vrchat_node_values(addr: SocketAddr, path: &str, timeout: Duration) -> Option<Vec<OscValue>> {
    let node: serde_json::Value = serde_json::from_str(&http_get(addr, path, timeout).ok()?).ok()?;
    let values: Option<Vec<OscValue>> = node["VALUE"].as_array()?.iter().map(|v| v.as_f64().map(|f| f as f32).filter(|f| f.is_finite()).map(OscValue::Float)).collect();
    values.filter(|v| !v.is_empty())
}

/// Current values of an OSCQuery tree: every node with a `VALUE`, by full path (first value of each node).
pub fn tree_values(tree: &serde_json::Value, out: &mut Vec<(String, OscValue)>) {
    walk_tree(tree, &mut |node| out.push((node.path, node.value)));
}

/// A node of an OSCQuery tree that has a value: its full path, its first value, and whether OSC may write it (its
/// `ACCESS` is 2 or 3; VRChat's own avatar parameters, `VRMode`, `GestureLeft` or `Viseme`, are 1, read only). A node that
/// says nothing of its access counts as writable.
#[derive(Clone, Debug, PartialEq)]
pub struct TreeNode {
    pub path: String,
    pub value: OscValue,
    pub writable: bool,
}

/// Every node of an OSCQuery tree that has a value ([`TreeNode`]).
pub fn tree_nodes(tree: &serde_json::Value, out: &mut Vec<TreeNode>) {
    walk_tree(tree, &mut |node| out.push(node));
}

/// The avatar's nodes in VRChat's OSCQuery tree at `addr` (`/avatar`: its change, its parameters, its eye height),
/// with whether OSC may write each. `timeout` bounds the whole request.
pub fn vrchat_nodes(addr: SocketAddr, timeout: Duration) -> anyhow::Result<Vec<TreeNode>> {
    let tree: serde_json::Value = serde_json::from_str(&http_get(addr, "/avatar", timeout)?)?;
    let mut out = Vec::new();
    tree_nodes(&tree, &mut out);
    Ok(out)
}

fn walk_tree(tree: &serde_json::Value, f: &mut dyn FnMut(TreeNode)) {
    if let (Some(path), Some(kind), Some(value)) = (tree["FULL_PATH"].as_str(), tree["TYPE"].as_str(), tree["VALUE"].get(0)) {
        let v = match kind.chars().next() {
            Some('f') | Some('d') => value.as_f64().map(|f| f as f32).filter(|f| f.is_finite()).map(OscValue::Float),
            Some('i') | Some('h') => value.as_i64().map(|i| i32::try_from(i).map_or(OscValue::Float(i as f32), OscValue::Int)),
            Some('T') | Some('F') => value.as_bool().map(OscValue::Bool),
            Some('s') => value.as_str().map(|s| OscValue::Text(s.to_string())),
            _ => None,
        };
        if let Some(value) = v {
            let writable = tree["ACCESS"].as_u64().is_none_or(|access| access & 2 != 0);
            f(TreeNode { path: path.to_string(), value, writable });
        }
    }
    if let Some(children) = tree["CONTENTS"].as_object() {
        for child in children.values() {
            walk_tree(child, f);
        }
    }
}

/// Where VRChat runs, as the service reaches it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Network {
    /// VRChat on this machine (the desktop): the services listen on the loopback interface alone and are announced at
    /// 127.0.0.1, and messages go to VRChat's input port there (9000 unless its launch options say otherwise).
    Loopback { vrchat_port: u16 },
    /// VRChat on another device of the local network (a Quest, from a phone on the same Wi-Fi): the services listen on
    /// this device's address there (`ip`) and are announced with it, and only the VRChat chosen is talked with.
    Lan { ip: Ipv4Addr, vrchat: LanVrchat },
}

/// The VRChat a [`Network::Lan`] service talks with: the one at `ip` when the person entered its address, else the one
/// discovery finds (the one whose OSCQuery service is named `name` when several answer).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LanVrchat {
    pub ip: Option<Ipv4Addr>,
    /// Its OSCQuery service's name (`VRChat-Client-ABCDEF`).
    pub name: Option<String>,
    /// Its input port until its OSCQuery service says (VRChat's own default, 9000).
    pub osc_port: u16,
}

/// The input port VRChat listens on unless told otherwise.
pub const VRCHAT_OSC_PORT: u16 = 9000;

/// Whether VRChat can run on this computer. It has no Mac version: there the app talks with VRChat on another device of
/// the network ([`crate::lan`]), and what needs VRChat on the same computer (Spout, SteamVR, its log) has nothing to read. That
/// VRChat runs here says nothing of Spout or SteamVR: those have names of their own ([`crate::here`]).
pub const VRCHAT_RUNS_HERE: bool = crate::here::HERE.vrchat_runs;

/// How a service and VRChat find each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Discovery {
    /// They do not: the address is known another way (tests, a known port).
    #[default]
    Off,
    /// This process does it all over mDNS: it browses (mdns-sd) and multicasts the answers VRChat takes.
    Mdns,
    /// The system's Bonjour registers the services and browses, for an app that cannot use multicast freely: the app
    /// hands what it sees to [`OscService::saw`]. The answers VRChat takes are still made here: they go to the chosen
    /// VRChat directly, and over multicast where the system lets them.
    Platform,
}

/// What the system's Bonjour saw of a VRChat OSCQuery service ([`Discovery::Platform`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sighting {
    /// `name` (`VRChat-Client-ABCDEF`) is announced at `addresses`, on `port`.
    Found { name: String, addresses: Vec<Ipv4Addr>, port: u16 },
    /// `name` is said to be gone.
    Gone { name: String },
}

/// The ports a service would like (0: any the system gives). A service asked for ports taken gets others: VRChat only
/// sends to the ports it found, so an app that must start its services again keeps them when it can.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    pub osc: u16,
    pub query: u16,
}

/// Where messages to VRChat go, and whose datagrams the services take: VRChat's input port on this machine (loopback),
/// or the VRChat chosen on the network (LAN), once known.
#[derive(Debug)]
struct Route {
    lan: bool,
    /// Where messages to VRChat go (`None`: no VRChat chosen on the network yet).
    target: Mutex<Option<SocketAddr>>,
    /// The VRChat chosen on the network, the only one heard (LAN).
    peer: Mutex<Option<Ipv4Addr>>,
    /// The input port of this machine's VRChat (loopback): a VRChat whose OSCQuery says another port is one the
    /// app's add-on has beside the person's with ports of its own (`--osc`), never the one this app talks with.
    local_port: Option<u16>,
    /// A VRChat of the add-on's the app is lent to for a 3D picture: its input port and its OSCQuery service.
    lent: Mutex<Option<(SocketAddr, SocketAddr)>>,
    /// Whose datagrams are taken, by their source (`false`: dropped, a VRChat of the add-on's beside the person's).
    filter: Mutex<Option<FilterSlot>>,
}

/// A [`DatagramFilter`] in a [`Route`], which is printed for debugging.
#[derive(Clone)]
struct FilterSlot(DatagramFilter);

impl std::fmt::Debug for FilterSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DatagramFilter")
    }
}

/// Says whether a datagram from this source is taken ([`OscService::set_datagram_filter`]); it sees the datagram's bytes too,
/// so that what a VRChat the app does not follow says of its camera is still known (the app's choice among several VRChats).
pub type DatagramFilter = Arc<dyn Fn(SocketAddr, &[u8]) -> bool + Send + Sync>;

impl Route {
    fn of(network: &Network) -> Self {
        match network {
            Network::Loopback { vrchat_port } => {
                Self {
                    lan: false,
                    target: Mutex::new(Some(SocketAddr::from((Ipv4Addr::LOCALHOST, *vrchat_port)))),
                    peer: Mutex::new(None),
                    local_port: Some(*vrchat_port),
                    lent: Mutex::new(None),
                    filter: Mutex::new(None),
                }
            }
            Network::Lan { vrchat, .. } => Self {
                lan: true,
                target: Mutex::new(vrchat.ip.map(|ip| SocketAddr::from((ip, vrchat.osc_port)))),
                peer: Mutex::new(vrchat.ip),
                local_port: None,
                lent: Mutex::new(None),
                filter: Mutex::new(None),
            },
        }
    }

    fn target(&self) -> Option<SocketAddr> {
        if let Some((lent, _)) = *self.lent.locked() {
            return Some(lent);
        }
        *self.target.locked()
    }

    /// Whether a datagram from `from` is taken by the filter (no filter: all).
    fn takes(&self, from: SocketAddr, datagram: &[u8]) -> bool {
        let filter = self.filter.locked().clone();
        filter.is_none_or(|f| (f.0)(from, datagram))
    }

    /// Whether the VRChat OSCQuery service at `addr` is one this app talks with: it answers as VRChat and, on this
    /// machine, takes input on the app's VRChat port (a side session of the add-on's says its own `--osc` port).
    fn answers(&self, addr: SocketAddr) -> bool {
        vrchat_client_port(addr).is_some_and(|port| self.local_port.is_none_or(|local| port == local))
    }

    fn peer(&self) -> Option<Ipv4Addr> {
        *self.peer.locked()
    }

    /// The VRChat at `ip`, listening on `osc_port`, is the one talked with now (LAN).
    fn choose(&self, ip: Ipv4Addr, osc_port: u16) {
        *self.peer.locked() = Some(ip);
        *self.target.locked() = Some(SocketAddr::from((ip, osc_port)));
    }
}

/// Whose datagrams and requests the services take: this machine's own (loopback), or the chosen VRChat's (LAN). Before
/// a VRChat is chosen on the network, OSCQuery requests from the local network are answered (they read the tree, which
/// holds nothing of the person's), and no datagram is taken.
enum Heard {
    Local(LocalAddrs),
    Peer(Arc<Route>),
}

impl Heard {
    fn of(route: &Arc<Route>) -> Self {
        if route.lan {
            Heard::Peer(route.clone())
        } else {
            Heard::Local(LocalAddrs::default())
        }
    }

    /// Whether a datagram from `ip` is taken.
    fn datagram(&mut self, ip: std::net::IpAddr) -> bool {
        match self {
            Heard::Local(local) => local.contains(ip),
            Heard::Peer(route) => route.peer().is_some_and(|peer| ip == std::net::IpAddr::V4(peer)),
        }
    }

    /// Whether an OSCQuery request from `ip` is answered.
    fn request(&mut self, ip: std::net::IpAddr) -> bool {
        match self {
            Heard::Local(local) => local.contains(ip),
            Heard::Peer(route) => match (route.peer(), ip) {
                (Some(peer), ip) => ip == std::net::IpAddr::V4(peer),
                (None, std::net::IpAddr::V4(ip)) => on_lan(ip),
                (None, _) => false,
            },
        }
    }
}

/// An address of the local network (private or link-local), where a Quest on the same Wi-Fi is.
pub(crate) fn on_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local()
}

/// This device's addresses on the local network, by interface (`wlan0`, `Wi-Fi`): where a [`Network::Lan`] service may
/// listen (on a phone, the Wi-Fi's; never the cellular network's, which is no local one).
pub fn lan_addresses() -> Vec<(String, Ipv4Addr)> {
    if_addrs::get_if_addrs()
        .map(|list| {
            list.into_iter()
                .filter_map(|i| match i.ip() {
                    std::net::IpAddr::V4(ip) if on_lan(ip) && !ip.is_loopback() => Some((i.name, ip)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A socket a thread of ours waits at, and that may be closed under it: on Windows nothing else wakes a wait without a packet (tried
/// 2027-01-01: neither cancelling it nor shutting the socket down), and packets to this computer itself did not arrive in 60660.
struct Ear<S> {
    socket: std::mem::ManuallyDrop<S>,
    closed: AtomicBool,
}

impl<S> Ear<S> {
    fn new(socket: S) -> Arc<Self> {
        Arc::new(Self { socket: std::mem::ManuallyDrop::new(socket), closed: AtomicBool::new(false) })
    }
}

#[cfg(windows)]
impl<S: std::os::windows::io::AsRawSocket> Ear<S> {
    /// Closes it, whoever waits at it: that wait fails. Nobody begins another one: `stop` is set.
    fn close(&self) {
        #[link(name = "ws2_32")]
        extern "system" {
            fn closesocket(socket: std::os::windows::io::RawSocket) -> i32;
        }
        if !self.closed.swap(true, Ordering::AcqRel) {
            // SAFETY: this one's own socket, closed once: its drop leaves it alone from here on.
            unsafe { closesocket(self.socket.as_raw_socket()) };
        }
    }
}

#[cfg(not(windows))]
impl<S> Ear<S> {
    /// (Elsewhere a wait ends by itself: [`READ_FOR`].)
    fn close(&self) {}
}

impl<S> std::ops::Deref for Ear<S> {
    type Target = S;
    fn deref(&self) -> &S {
        &self.socket
    }
}

impl<S> Drop for Ear<S> {
    fn drop(&mut self) {
        if !*self.closed.get_mut() {
            // SAFETY: dropped here and nowhere else.
            unsafe { std::mem::ManuallyDrop::drop(&mut self.socket) };
        }
    }
}

/// A wake-up not heard by then does not arrive: the socket is closed instead ([`Ear::close`]). It takes less than a millisecond.
const HEARD_WITHIN: Duration = Duration::from_millis(200);

/// Running OSC + OSCQuery service. Dropping it stops everything.
pub struct OscService {
    /// What it sends from and hears VRChat with. Shared, never copied (`try_clone`): a program started while Windows copies a socket is given
    /// it too, and keeps the port for as long as it runs (measured 2026-12-30: 11 of 53 000 copies, with 16 programs started a second).
    sender: Arc<Ear<UdpSocket>>,
    /// The OSCQuery server's, for as long as its thread has it.
    listener: std::sync::Weak<Ear<TcpListener>>,
    pub osc_port: u16,
    pub query_port: u16,
    /// The address the services listen on (127.0.0.1, or this device's on the network).
    bound: Ipv4Addr,
    route: Arc<Route>,
    stop: Arc<AtomicBool>,
    mdns: Option<mdns_sd::ServiceDaemon>,
    browse_mdns: bool,
    wanted: Option<LanVrchat>,
    /// The address the services are announced with (see [`OscService::advertise`]).
    /// What VRChat is told about these services ([`loopback_answer`]), while advertised.
    announcement: Option<Announcement>,
    /// Where what the system's Bonjour sees goes ([`Discovery::Platform`]).
    sightings: Option<mpsc::Sender<Sighting>>,
    /// VRChat's own OSCQuery service, found over mDNS.
    vrchat_query: Arc<Mutex<Option<SocketAddr>>>,
    /// When the last packet came in ([`crate::clock::now_ns`]; 0: none yet).
    last_received: Arc<AtomicU64>,
    /// Datagrams read and dropped where they arrived ([`OscService::turned_away`]).
    turned_away: Arc<AtomicU64>,
    /// The receiving thread is in the caller's `on_events`: no wake-up reaches it there.
    handing_over: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

/// The OSC socket, with a receive buffer of a few megabytes: face tracking sends thousands of values a second, which
/// Windows' default buffer holds for only a moment of a busy receiving thread.
fn udp_socket(bind: SocketAddr) -> std::io::Result<UdpSocket> {
    #[cfg(any(test, feature = "test-support"))]
    let bind = TEST_BUSY.get().unwrap_or(bind);
    big_socket(bind)
}

/// The messages of a datagram, those in its bundles included, in its order; none of one that cannot be read or nests too deep.
pub fn messages_in(datagram: &[u8]) -> Vec<OscMessage> {
    let mut out = Vec::new();
    if !nesting_within_limit(datagram) {
        return out;
    }
    let mut todo: Vec<OscPacket> = rosc::decoder::decode_udp(datagram).map(|(_, p)| p).into_iter().collect();
    while let Some(packet) = todo.pop() {
        match packet {
            OscPacket::Message(m) => out.push(m),
            OscPacket::Bundle(b) => todo.extend(b.content.into_iter().rev()),
        }
    }
    out
}

/// Where a route of the person's listens (`orbiters_n4n0_core::routes`): this computer only, or with `others` its networks too,
/// which Windows' firewall asks about, so never in a run that must not listen there ([`no_network_listening`]).
pub fn route_listener(port: u16, others: bool) -> std::io::Result<UdpSocket> {
    let ip = if others && !no_network_listening() { Ipv4Addr::UNSPECIFIED } else { Ipv4Addr::LOCALHOST };
    big_socket(SocketAddr::from((ip, port)))
}

/// What routes send from: to this computer's programs, or to the one device `to`. It listens nowhere: a socket that only knows who
/// it talks to hears nobody else, and the firewall has nothing to ask.
pub fn route_sender(to: Option<SocketAddr>) -> std::io::Result<UdpSocket> {
    let Some(to) = to else { return UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)) };
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    // (Art-Net's lights are spoken to all at once.)
    if to.ip() == std::net::IpAddr::V4(Ipv4Addr::BROADCAST) {
        socket.set_broadcast(true)?;
    }
    socket.connect(&to.into())?;
    Ok(socket.into())
}

/// Has the system notice that the other end of a connection is gone without a word, within half a minute.
pub fn notices_the_end(stream: &std::net::TcpStream) -> std::io::Result<()> {
    socket2::SockRef::from(stream).set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(Duration::from_secs(10)).with_interval(Duration::from_secs(3)))
}

fn big_socket(bind: SocketAddr) -> std::io::Result<UdpSocket> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    if let Err(e) = socket.set_recv_buffer_size(4 << 20) {
        eprintln!("OSC receive buffer: {e}");
    }
    // macOS refuses a datagram larger than the send buffer, 9 KB by default: a big bundle would never leave.
    #[cfg(target_vendor = "apple")]
    if let Err(e) = socket.set_send_buffer_size(1 << 16) {
        eprintln!("OSC send buffer: {e}");
    }
    socket.bind(&bind.into())?;
    Ok(socket.into())
}

fn listener_lost(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::NotConnected | std::io::ErrorKind::AddrNotAvailable | std::io::ErrorKind::NetworkDown)
}

impl OscService {
    /// Starts listening, for the VRChat `network` says. With `advertise`, registers the OSCQuery services over mDNS so
    /// VRChat finds it, and looks for VRChat's own. `on_event` gets every event with its arrival time
    /// ([`crate::clock::now_ns`]).
    pub fn start(
        name: &str,
        parameters: &[String],
        network: Network,
        advertise: bool,
        on_event: impl Fn(OscEvent, u64) + Send + Sync + 'static,
    ) -> anyhow::Result<Self> {
        Self::start_batched(name, parameters, network, advertise, move |events: &mut Vec<OscEvent>, at| {
            for e in events.drain(..) {
                on_event(e, at);
            }
        })
    }

    /// [`OscService::start`] handing over a datagram's events at once (a bundle holds several), so that what they
    /// change is changed in one go: `on_events` gets the list and takes them out of it.
    pub fn start_batched(
        name: &str,
        parameters: &[String],
        network: Network,
        advertise: bool,
        on_events: impl FnMut(&mut Vec<OscEvent>, u64) + Send + 'static,
    ) -> anyhow::Result<Self> {
        Self::start_with(name, parameters, network, if advertise { Discovery::Mdns } else { Discovery::Off }, Ports::default(), on_events)
    }

    /// [`OscService::start_batched`], found the way `discovery` says, on the `ports` it would like.
    pub fn start_with(
        name: &str,
        parameters: &[String],
        network: Network,
        discovery: Discovery,
        ports: Ports,
        mut on_events: impl FnMut(&mut Vec<OscEvent>, u64) + Send + 'static,
    ) -> anyhow::Result<Self> {
        // On this machine both listen on 127.0.0.1 alone: VRChat sends OSC and asks OSCQuery at the address the
        // services are announced with, not at HOST_INFO's OSC_IP (checked with VRChat running, tests/vrchat_live.rs),
        // and Orbiters announces 127.0.0.1 itself ([`loopback_answer`]). A datagram spoofed from the LAN with this
        // machine's address as its source never reaches a loopback socket (review DSK-13). On the network, they listen
        // on this device's address there, which the answers give, and take only the chosen VRChat's datagrams.
        let bound = match &network {
            Network::Loopback { .. } => Ipv4Addr::LOCALHOST,
            Network::Lan { ip, .. } => *ip,
        };
        let route = Arc::new(Route::of(&network));
        let udp = udp_socket(SocketAddr::from((bound, ports.osc))).or_else(|e| {
            if ports.osc == 0 {
                return Err(e);
            }
            eprintln!("OSC port {} is taken ({e}): another one", ports.osc);
            udp_socket(SocketAddr::from((bound, 0)))
        })?;
        udp.set_read_timeout(READ_FOR)?;
        // On Windows it is read without a time limit, and rung awake when the service stops (see `Drop`): it can lose a datagram
        // that comes just as a read with a limit gives up (measured on busy cores: 137 of 2,104 with 50 ms, 5 of 205 with a
        // second, none of 1,287 without), and that one could be a press on the avatar's menu.
        let osc_port = udp.local_addr()?.port();
        let http = TcpListener::bind(SocketAddr::from((bound, ports.query))).or_else(|e| {
            if ports.query == 0 {
                return Err(e);
            }
            eprintln!("OSCQuery port {} is taken ({e}): another one", ports.query);
            TcpListener::bind(SocketAddr::from((bound, 0)))
        })?;
        let query_port = http.local_addr()?.port();
        let http = Ear::new(http);
        let stop = Arc::new(AtomicBool::new(false));
        let vrchat_query = Arc::new(Mutex::new(None));
        let last_received = Arc::new(AtomicU64::new(0));
        let turned_away = Arc::new(AtomicU64::new(0));
        // Own the sockets and any workers from the first spawn. If a later spawn fails,
        // Drop wakes and joins those already running before the controller retries.
        let mut service = Self {
            sender: Ear::new(udp), listener: Arc::downgrade(&http), osc_port, query_port, bound, route: route.clone(), stop: stop.clone(),
            mdns: None, browse_mdns: false, wanted: None, announcement: None, sightings: None,
            vrchat_query: vrchat_query.clone(), last_received: last_received.clone(),
            turned_away: turned_away.clone(), handing_over: Arc::default(), threads: Vec::new(),
        };
        let threads = &mut service.threads;
        {
            let stop = stop.clone();
            let udp = service.sender.clone();
            let last_received = last_received.clone();
            let turned_away = turned_away.clone();
            let handing_over = service.handing_over.clone();
            let mut heard = Heard::of(&route);
            let filter_route = route.clone();
            threads.push(std::thread::Builder::new().name("osc-receive".into()).spawn(move || {
                let mut buf = vec![0u8; 65536];
                let mut events = Vec::new();
                while !stop.load(Ordering::Relaxed) {
                    let (n, from) = match udp.recv_from(&mut buf) {
                        // Told to stop while it waited: nothing is handed over any more, to an app that ends or beside the next service.
                        Ok(_) if stop.load(Ordering::Relaxed) => return,
                        Ok(got) => got,
                        // Nothing came for [`READ_FOR`].
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                        Err(e) => {
                            if listener_lost(&e) { return; }
                            // A socket the system took back (a phone's app that was suspended) fails at once, every
                            // time, until the service is started again.
                            std::thread::sleep(Duration::from_millis(100));
                            continue;
                        }
                    };
                    if n == 0 || !heard.datagram(from.ip()) || !filter_route.takes(from, &buf[..n]) || !nesting_within_limit(&buf[..n]) {
                        turned_away.fetch_add(1, Ordering::Relaxed);
                        continue;
                    }
                    let at = crate::clock::now_ns();
                    last_received.store(at.max(1), Ordering::Relaxed);
                    if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                        take_events(packet, &mut events);
                        if !events.is_empty() {
                            handing_over.store(true, Ordering::Relaxed);
                            on_events(&mut events, at);
                            handing_over.store(false, Ordering::Relaxed);
                            events.clear();
                        }
                    }
                }
            })?);
        }
        {
            let stop = stop.clone();
            let tree: Arc<str> = query_tree(parameters).to_string().into();
            let host: Arc<str> = host_info(name, bound, osc_port).to_string().into();
            let mut heard = Heard::of(&route);
            threads.push(std::thread::Builder::new().name("oscquery-http".into()).spawn(move || {
                let answering = Arc::new(AtomicUsize::new(0));
                // Waits for connections without waking up in between (the service's end connects to wake it).
                for stream in http.incoming() {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if stream.as_ref().is_err_and(listener_lost) { return; }
                    let Ok(stream) = stream else {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    };
                    if !stream.peer_addr().is_ok_and(|from| heard.request(from.ip())) {
                        continue;
                    }
                    // Each answer on a thread of its own, a few at once: a client that sends its request slowly holds
                    // up no other.
                    if answering.fetch_add(1, Ordering::SeqCst) >= MAX_ANSWERING {
                        answering.fetch_sub(1, Ordering::SeqCst);
                        continue;
                    }
                    let (tree, host, done) = (tree.clone(), host.clone(), answering.clone());
                    let spawned = std::thread::Builder::new().name("oscquery-answer".into()).spawn(move || {
                        serve_http(stream, &tree, &host);
                        done.fetch_sub(1, Ordering::SeqCst);
                    });
                    if spawned.is_err() {
                        answering.fetch_sub(1, Ordering::SeqCst);
                    }
                }
            })?);
        }

        let wanted = match &network {
            Network::Loopback { .. } => None,
            Network::Lan { vrchat, .. } => Some(vrchat.clone()),
        };
        service.browse_mdns = discovery == Discovery::Mdns && !no_network_listening();
        service.wanted = wanted.clone();
        #[cfg(any(test, feature = "test-support"))]
        let (local_peer, local_browse) = (TEST_PEER.get(), TEST_BROWSE.get());
        #[cfg(not(any(test, feature = "test-support")))]
        let local_peer: Option<SocketAddr> = None;
        let announcement = if discovery != Discovery::Off {
            let instance = format!("{}-{}", name.replace(' ', "-"), osc_port);
            // Directly to the chosen VRChat too, where the system's Bonjour stands in for multicast.
            let direct = (discovery == Discovery::Platform).then(|| route.clone());
            let state = Announcing { stop: stop.clone(), ..Default::default() };
            #[cfg(any(test, feature = "test-support"))]
            let state = Announcing { local_peer, local_browse, ..state };
            let announcement = match &network {
                Network::Loopback { .. } => {
                    Announcement { state, interface: if local_peer.is_none() { primary_ipv4() } else { None }, host: HOST.to_string(), address: Ipv4Addr::LOCALHOST, instance, osc_port, query_port, direct }
                }
                // Its own host name: another app's answers on the network (the desktop's, at 127.0.0.1) never stand for
                // this device's.
                Network::Lan { ip, .. } => Announcement {
                    state,
                    interface: Some(*ip),
                    host: format!("{}.local", instance.to_ascii_lowercase()),
                    address: *ip,
                    instance,
                    osc_port,
                    query_port,
                    direct,
                },
            };
            // A VRChat already running finds the services from these answers at once (and again, in case one is lost).
            announce_later(announcement.clone(), &[300, 3500, 3500]);
            if discovery == Discovery::Platform {
                service.start_platform_browser(announcement.clone())?;
                Some(announcement)
            } else {
                if let Some(path) = handed_query_file() {
                    // The sandbox hands in sightings and never opens a multicast socket.
                    let (stop, found, a, route) = (stop.clone(), vrchat_query.clone(), announcement.clone(), route.clone());
                    threads.push(std::thread::Builder::new().name("oscquery-browse".into()).spawn(move || {
                        watch_vrchat(handed_sightings(path), &stop, &found, &a, wanted.as_ref(), &route)
                    })?);
                }
                Some(announcement)
            }
        } else {
            None
        };

        service.announcement = announcement;
        if service.browse_mdns {
            if let Err(e) = service.start_browser() {
                eprintln!("OSCQuery browse failed: {e}");
            }
        }
        Ok(service)
    }

    /// The desktop watcher calls this again when the daemon failed to start or its event stream ended.
    /// Keep the receiver, OSCQuery server and their ports while discovery recovers.
    pub fn keep_discovery(&mut self) {
        let mut announced = false;
        if let Some(a) = &self.announcement {
            if !a.state.sent.load(Ordering::Acquire) && a.state.sending.load(Ordering::Acquire) == 0 {
                announce_later(a.clone(), &[300]);
                announced = true;
            }
        }
        if !self.browse_mdns || self.browsing() { return; }
        self.sightings = None;
        if let Some(d) = self.mdns.take() { let _ = d.shutdown(); }
        self.threads.retain(|t| t.thread().name() != Some("oscquery-browse"));
        *self.vrchat_query.locked() = None;
        match self.start_browser() {
            Ok(()) => {
                if !announced {
                    if let Some(a) = &self.announcement {
                        if !a.state.sent.load(Ordering::Acquire) {
                            announce_later(a.clone(), &[300]);
                        }
                    }
                }
            }
            Err(e) => eprintln!("OSCQuery browse failed: {e}"),
        }
    }

    fn start_platform_browser(&mut self, a: Announcement) -> anyhow::Result<()> {
        let wanted = self.wanted.clone();
        // The system browses, and what it saw comes in through `saw`.
        let (tx, rx) = mpsc::channel::<Sighting>();
        let (stop, found, a, route) = (self.stop.clone(), self.vrchat_query.clone(), a, self.route.clone());
        // (The service's end hangs up, see `Drop`.)
        let next = move |most| match rx.recv_timeout(most) {
            Ok(sighting) => Some(Some(sighting)),
            Err(mpsc::RecvTimeoutError::Timeout) => Some(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
        };
        self.threads.push(std::thread::Builder::new().name("oscquery-browse".into()).spawn(move || watch_vrchat(next, &stop, &found, &a, wanted.as_ref(), &route))?);
        self.sightings = Some(tx);
        Ok(())
    }

    fn start_browser(&mut self) -> anyhow::Result<()> {
        let Some(a) = self.announcement.clone() else { return Ok(()) };
        #[cfg(any(test, feature = "test-support"))]
        if let Some(browse) = a.state.local_browse {
            drop(shared_discovery_socket(browse, None)?);
            return self.start_platform_browser(a);
        }
        // mdns-sd binds asynchronously. Its event channel can stay open forever with no IPv4
        // socket if the port was taken. Check the same shared bind before accepting the browser.
        drop(mdns_socket(None)?);
        let d = mdns_sd::ServiceDaemon::new()?;
        let events = match d.browse("_oscjson._tcp.local.") {
            Ok(events) => events,
            Err(e) => { let _ = d.shutdown(); return Err(e.into()); }
        };
        let (stop, found, route, wanted) = (self.stop.clone(), self.vrchat_query.clone(), self.route.clone(), self.wanted.clone());
        let next = move |most| match events.recv_timeout(most) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(info)) => Some(Some(Sighting::Found {
                name: info.get_fullname().to_string(),
                addresses: info.get_addresses_v4().into_iter().collect(),
                port: info.get_port(),
            })),
            Ok(mdns_sd::ServiceEvent::ServiceRemoved(_, name)) => Some(Some(Sighting::Gone { name })),
            Ok(_) | Err(mdns_sd::RecvTimeoutError::Timeout) => Some(None),
            Err(_) => None,
        };
        let thread = std::thread::Builder::new().name("oscquery-browse".into())
            .spawn(move || watch_vrchat(next, &stop, &found, &a, wanted.as_ref(), &route));
        match thread {
            Ok(t) => { self.threads.push(t); self.mdns = Some(d); Ok(()) }
            Err(e) => { let _ = d.shutdown(); Err(e.into()) }
        }
    }

    fn browsing(&self) -> bool {
        self.threads.iter().any(|t| t.thread().name() == Some("oscquery-browse") && !t.is_finished())
    }

    pub fn listening(&self) -> bool {
        self.threads.iter().all(|t| t.thread().name() == Some("oscquery-browse") || !t.is_finished())
    }

    /// Where the OSC socket listens (127.0.0.1, or this device's address on the network, and [`OscService::osc_port`]).
    pub fn local_osc_addr(&self) -> SocketAddr {
        self.sender.local_addr().unwrap_or_else(|_| SocketAddr::from((self.bound, self.osc_port)))
    }

    /// Where messages to VRChat go: its input port on this machine, or the chosen VRChat's on the network (`None`
    /// until one is: entered, or found by discovery).
    pub fn vrchat_target(&self) -> Option<SocketAddr> {
        self.route.target()
    }

    /// The VRChat to talk with on the network from now on (its address and input port: the person entered them, or
    /// chose it among several), whatever discovery found before. Nothing on this machine's own (loopback).
    pub fn choose_vrchat(&self, ip: Ipv4Addr, osc_port: u16) {
        if self.route.lan {
            self.route.choose(ip, osc_port);
        }
    }

    pub fn advertising(&self) -> bool {
        self.listening() && self.browsing() && self.announcement.as_ref().is_some_and(|a| a.state.sent.load(Ordering::Acquire))
    }

    /// Makes a running VRChat find the services again (VRChat sends avatar parameters only to the services it found,
    /// and looks for them only when it starts): what [`OscService::start`] does once, and the browsing thread does
    /// whenever a VRChat starts, done now. A VRChat that already knows them ignores the answer.
    pub fn rediscover(&self) {
        if let Some(a) = &self.announcement {
            announce_later(a.clone(), &[300, 3500]);
        }
    }

    /// What the system's Bonjour saw ([`Discovery::Platform`]; nothing otherwise).
    pub fn saw(&self, sighting: Sighting) {
        if let Some(tx) = &self.sightings {
            let _ = tx.send(sighting);
        }
    }

    /// Stops without telling VRChat the services are gone, for an app about to start them again on the same ports.
    pub fn stop_quietly(mut self) {
        self.announcement = None;
    }

    /// When VRChat (or anything else on this machine) last sent a packet ([`crate::clock::now_ns`]).
    pub fn last_received_ns(&self) -> Option<u64> {
        Some(self.last_received.load(Ordering::Relaxed)).filter(|&t| t != 0)
    }

    /// How many datagrams were read and dropped where they arrived: from a device that is not the one heard (on the network,
    /// any before a VRChat is chosen), empty, or nested too deep. Its rise is the proof that a datagram was looked at and
    /// refused, which no wait for nothing to happen can give.
    pub fn turned_away(&self) -> u64 {
        self.turned_away.load(Ordering::Relaxed)
    }

    /// VRChat's OSCQuery service when it was found.
    pub fn vrchat_query(&self) -> Option<SocketAddr> {
        if let Some((_, query)) = *self.route.lent.locked() {
            return Some(query);
        }
        *self.vrchat_query.locked()
    }

    /// Lends the app to another VRChat on this machine for a while (the add-on's 3D picture in a session of its
    /// own): messages go to `osc` and VRChat's tree is read from `query` until `None` gives it back.
    pub fn lend(&self, to: Option<(SocketAddr, SocketAddr)>) {
        *self.route.lent.locked() = to;
    }

    /// Where the app is lent to now ([`OscService::lend`]).
    pub fn lent(&self) -> Option<(SocketAddr, SocketAddr)> {
        *self.route.lent.locked()
    }

    /// Which datagrams are taken, by their source: the app drops those of the VRChats started beside the person's, which
    /// find these services over mDNS like any VRChat and would mix their avatar's values with the person's.
    pub fn set_datagram_filter(&self, filter: Option<DatagramFilter>) {
        *self.route.filter.locked() = filter.map(FilterSlot);
    }

    /// Uses this OSCQuery address for VRChat (tests, or a known port).
    pub fn set_vrchat_query(&self, addr: Option<SocketAddr>) {
        *self.vrchat_query.locked() = addr;
    }

    /// Where messages go now, or why none can.
    fn to_vrchat(&self) -> anyhow::Result<SocketAddr> {
        self.route.target().ok_or_else(|| anyhow::anyhow!("{}", tr("VRChat was not found on the network yet")))
    }

    /// Sends one message to VRChat's input port.
    pub fn send(&self, address: &str, args: Vec<OscType>) -> anyhow::Result<()> {
        let to = self.to_vrchat()?;
        let packet = OscPacket::Message(OscMessage { addr: address.to_string(), args });
        let bytes = rosc::encoder::encode(&packet)?;
        self.sender.send_to(&bytes, to)?;
        told_sent(&packet);
        Ok(())
    }

    /// Sends messages to VRChat's input port as one bundle, one datagram, to be applied at once (VRChat takes bundles:
    /// tests/vrchat_live.rs). Order within it is kept.
    pub fn send_bundle(&self, messages: Vec<(String, Vec<OscType>)>) -> anyhow::Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        let to = self.to_vrchat()?;
        let content = messages.into_iter().map(|(addr, args)| OscPacket::Message(OscMessage { addr, args })).collect();
        // Time tag 1: "immediately" (OSC 1.0).
        let packet = OscPacket::Bundle(rosc::OscBundle { timetag: (0, 1).into(), content });
        let bytes = rosc::encoder::encode(&packet)?;
        self.sender.send_to(&bytes, to)?;
        told_sent(&packet);
        Ok(())
    }
}

/// What is told of every message sent to VRChat once it went (the desktop app's flight recorder): set once by the program. A send
/// that failed is not told: a record of a message means it left.
pub static SENT: std::sync::OnceLock<fn(&str, &[OscType])> = std::sync::OnceLock::new();

/// Tells [`SENT`] of each message in a packet that was sent.
fn told_sent(packet: &OscPacket) {
    let Some(seen) = SENT.get() else { return };
    match packet {
        OscPacket::Message(m) => seen(&m.addr, &m.args),
        OscPacket::Bundle(b) => b.content.iter().for_each(told_sent),
    }
}

/// Whether this process must not listen on the network (`ORBITERS_NO_NETWORK_LISTENING`, set by the agents' test runs). On
/// Windows, the first time a program listens beyond loopback, its firewall asks the person in a window that takes the
/// foreground; a test program is named by a hash of its build, so each new one asks again, and while the prompt is up no game
/// or agent gets the focus. mDNS is what listens: a test run has nothing to find on the network anyway.
///
/// Tests need no variable for it: in them (`test-support` is switched on by tests' dependencies alone) it holds unless
/// [`network_asked_for`]. A plain `cargo test` once announced a stand-in VRChat that the person's own N4N0 connected to.
pub fn no_network_listening() -> bool {
    let tests = cfg!(any(test, feature = "test-support"));
    std::env::var_os("ORBITERS_NO_NETWORK_LISTENING").is_some() || (tests && !network_asked_for())
}

/// Whether somebody asked a test or an example, by `ORBITERS_TEST_ON_NETWORK=1`, to announce, browse or listen on the real
/// network, where their own Orbiters and VRChat hear it. Nothing sets it by default.
pub fn network_asked_for() -> bool {
    std::env::var_os("ORBITERS_TEST_ON_NETWORK").is_some_and(|v| v == "1")
}

/// Where the VR sandbox writes the VRChat OSCQuery service it found for a test app (`ORBITERS_VRCHAT_OSCQUERY_FILE`), read
/// only by a run under [`no_network_listening`]: such an app cannot browse mDNS (that listens on the network), so without
/// it the app never reads VRChat's tree (camera values, the worn avatar's parameters, an N4N0 kit). Batch 1213.
fn handed_query_file() -> Option<std::path::PathBuf> {
    no_network_listening().then(|| std::env::var_os("ORBITERS_VRCHAT_OSCQUERY_FILE")).flatten().map(Into::into)
}

/// The service in a handed file: one line, `VRChat-Client-ABCDEF 127.0.0.1:54321`. Anything else is no service.
fn handed_query(text: &str) -> Option<(String, std::net::SocketAddrV4)> {
    let mut words = text.split_whitespace();
    let (name, addr) = (words.next()?, words.next()?.parse().ok()?);
    (words.next().is_none() && name.starts_with("VRChat-Client-")).then(|| (name.to_string(), addr))
}

/// How often a handed file is read, and how often the service in it is told again (as mDNS repeats an announcement: one
/// refused while VRChat was still starting is tried again once [`REFUSED_FOR`] is over).
const HANDED_LOOK: Duration = Duration::from_millis(250);
const HANDED_AGAIN: Duration = Duration::from_secs(5);

/// The sightings of a handed file, as [`watch_vrchat`] takes them from mDNS: the service written there is found, the one
/// it replaces (VRChat started again) or that is no longer written is gone. Never waits longer than [`HANDED_LOOK`], so
/// the service's end does not wait for it.
fn handed_sightings(path: std::path::PathBuf) -> impl FnMut(Duration) -> Option<Option<Sighting>> {
    let mut known: Option<(String, std::net::SocketAddrV4)> = None;
    let mut told = Instant::now();
    let mut then: Option<Sighting> = None;
    move |most| {
        if let Some(sighting) = then.take() {
            return Some(Some(sighting));
        }
        let now = std::fs::read_to_string(&path).ok().and_then(|t| handed_query(&t));
        let found = |(name, addr): &(String, std::net::SocketAddrV4)| Sighting::Found { name: name.clone(), addresses: vec![*addr.ip()], port: addr.port() };
        if now != known {
            let gone = known.take().map(|(name, _)| Sighting::Gone { name });
            known = now;
            told = Instant::now();
            then = known.as_ref().map(found);
            if let Some(gone) = gone {
                return Some(Some(gone));
            }
            return Some(then.take());
        }
        if known.is_some() && told.elapsed() >= HANDED_AGAIN {
            told = Instant::now();
            return Some(known.as_ref().map(found));
        }
        std::thread::sleep(most.min(HANDED_LOOK));
        Some(None)
    }
}

/// The address this machine reaches the network from (no packet is sent: connecting a UDP socket only picks the
/// route), or `None` offline.
pub(crate) fn primary_ipv4() -> Option<std::net::Ipv4Addr> {
    if no_network_listening() {
        return None;
    }
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

#[derive(Clone, Debug, Default)]
struct Announcing {
    stop: Arc<AtomicBool>,
    sent: Arc<AtomicBool>,
    sending: Arc<AtomicUsize>,
    #[cfg(any(test, feature = "test-support"))]
    local_peer: Option<SocketAddr>,
    #[cfg(any(test, feature = "test-support"))]
    local_browse: Option<SocketAddr>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_BUSY: std::cell::Cell<Option<SocketAddr>> = const { std::cell::Cell::new(None) };
    static TEST_BROWSE: std::cell::Cell<Option<SocketAddr>> = const { std::cell::Cell::new(None) };
    static TEST_PEER: std::cell::Cell<Option<SocketAddr>> = const { std::cell::Cell::new(None) };
}

/// Exercise a real bind failure on a test-owned, occupied loopback port.
#[cfg(any(test, feature = "test-support"))]
pub fn test_busy_port(addr: Option<SocketAddr>) {
    assert!(addr.is_none_or(|a| a.ip().is_loopback() && a.port() != 0));
    TEST_BUSY.set(addr);
}

/// Only for a test process. Substitute a loopback listener for multicast and hand sightings in via saw().
#[cfg(any(test, feature = "test-support"))]
pub fn test_discovery_peer(peer: SocketAddr, browser: SocketAddr) {
    assert!(browser.ip().is_loopback());
    TEST_BROWSE.set(Some(browser));
    assert!(peer.ip().is_loopback() && peer.port() != 0);
    TEST_PEER.set(Some(peer));
}

/// A UDP port of this computer (0: any), for this program alone. Another that has it already, on whatever address, keeps it: this is an error
/// then. Nothing from the network reaches it, so that no firewall asks about it.
pub fn hold_loopback(port: u16) -> std::io::Result<UdpSocket> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    // (Elsewhere a plain bind is that already.)
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawSocket;
        extern "system" {
            fn setsockopt(s: usize, level: i32, optname: i32, optval: *const u8, optlen: i32) -> i32;
        }
        const SOL_SOCKET: i32 = 0xffff;
        const SO_EXCLUSIVEADDRUSE: i32 = !0x0004;
        let on: i32 = 1;
        // SAFETY: valid socket handle and 4-byte i32 option buffer.
        let rc = unsafe { setsockopt(socket.as_raw_socket() as usize, SOL_SOCKET, SO_EXCLUSIVEADDRUSE, (&on as *const i32).cast(), 4) };
        if rc != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    socket.bind(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)).into())?;
    Ok(socket.into())
}

/// Holds a loopback UDP port exclusively so even a shared (`SO_REUSEADDR`) mDNS bind is refused.
#[cfg(any(test, feature = "test-support"))]
pub fn test_hold_discovery_port() -> UdpSocket {
    hold_loopback(0).unwrap()
}

/// The services as Orbiters announces them: instance name, ports, the host name and address the answers give them,
/// and the interface the answers go out on (the default route's on the desktop: the machine's own multicast reaches its
/// VRChat; on a phone, the Wi-Fi's, never the cellular network's).
#[derive(Clone, Debug)]
struct Announcement {
    state: Announcing,
    interface: Option<Ipv4Addr>,
    instance: String,
    host: String,
    address: Ipv4Addr,
    osc_port: u16,
    query_port: u16,
    /// [`Discovery::Platform`]: the answers go to the chosen VRChat directly too, and multicast is only tried.
    direct: Option<Arc<Route>>,
}

/// The host name the desktop's answers give the services.
const HOST: &str = "orbiters-desktop.local";
/// How long VRChat may keep the answers' records, seconds.
const ANSWER_TTL: u32 = 120;

/// An mDNS answer for one service (`service` "_oscjson._tcp.local" or "_osc._udp.local", on `port`) of `host` at
/// `address` (the desktop's at 127.0.0.1, a phone's at its Wi-Fi address), in the only shape VRChat takes one
/// (vrc-oscquery-lib's MeaModDiscovery): the PTR record as the answer, the SRV, TXT and A records as additional records,
/// the way answers to queries come; it ignores announcements (every record an answer, RFC 6762) and queries only when it
/// starts, but takes such an answer whenever it hears one. mdns-sd announces only its interfaces' addresses, never
/// 127.0.0.1 (Windows lists no IPv4 loopback interface), and VRChat sends OSC and asks OSCQuery at the announced
/// address: so Orbiters makes these answers itself. `ttl` 0 says goodbye.
fn answer(service: &str, instance: &str, host: &str, address: Ipv4Addr, port: u16, ttl: u32) -> Vec<u8> {
    fn name(out: &mut Vec<u8>, name: &str) {
        for label in name.split('.').filter(|l| !l.is_empty()) {
            out.push(label.len().min(63) as u8);
            out.extend_from_slice(&label.as_bytes()[..label.len().min(63)]);
        }
        out.push(0);
    }
    fn record(out: &mut Vec<u8>, owner: &str, kind: u16, class: u16, ttl: u32, rdata: &[u8]) {
        name(out, owner);
        out.extend_from_slice(&kind.to_be_bytes());
        out.extend_from_slice(&class.to_be_bytes());
        out.extend_from_slice(&ttl.to_be_bytes());
        out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        out.extend_from_slice(rdata);
    }
    let full = format!("{instance}.{service}");
    // ID 0, a response with authority, no questions, one answer, three additional records.
    let mut out = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
    let mut ptr = Vec::new();
    name(&mut ptr, &full);
    record(&mut out, service, 12, 1, ttl, &ptr);
    // The others are this host's alone: class IN with the cache-flush bit.
    let mut srv = vec![0, 0, 0, 0];
    srv.extend_from_slice(&port.to_be_bytes());
    name(&mut srv, host);
    record(&mut out, &full, 33, 0x8001, ttl, &srv);
    let txt = b"txtvers=1";
    let mut text = vec![txt.len() as u8];
    text.extend_from_slice(txt);
    record(&mut out, &full, 16, 0x8001, ttl, &text);
    record(&mut out, host, 1, 0x8001, ttl, &address.octets());
    out
}

/// A shared UDP socket matching what mDNS discovery binds (`SO_REUSEADDR`, plus `SO_REUSEPORT` on Apple),
/// used both for sending mDNS answers and for verifying the discovery port can be bound before starting `mdns-sd`.
fn shared_discovery_socket(bind: SocketAddr, interface: Option<Ipv4Addr>) -> std::io::Result<socket2::Socket> {
    let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    // Apple's mDNSResponder holds the port with SO_REUSEPORT, which only others asking for it can share.
    #[cfg(target_vendor = "apple")]
    socket.set_reuse_port(true)?;
    socket.bind(&bind.into())?;
    if let Some(ip) = interface {
        socket.set_multicast_if_v4(&ip)?;
    }
    socket.set_multicast_loop_v4(true)?;
    Ok(socket)
}

/// A socket on the mDNS port, for the answers to go out from: VRChat's discovery may well hold to mDNS's rule that an
/// answer comes from that port.
fn mdns_socket(interface: Option<Ipv4Addr>) -> std::io::Result<socket2::Socket> {
    // This is what raised Windows' firewall prompt in test runs: it binds every interface.
    if no_network_listening() {
        return Err(std::io::Error::other("nothing listens on the network in this run")); // i18n: not shown (only when ORBITERS_NO_NETWORK_LISTENING is set, which the agents' test runs do; mDNS logs it)
    }
    shared_discovery_socket(SocketAddr::from(([0, 0, 0, 0], 5353)), interface)
}

/// Verifies the shared mDNS port (5353) can be bound right now before accepting an `mdns-sd` daemon.
pub(crate) fn check_mdns_port() -> std::io::Result<()> {
    mdns_socket(None).map(|_| ())
}

/// The answers for both services ([`answer`]), for one way out.
fn answers(a: &Announcement, ttl: u32) -> [Vec<u8>; 2] {
    [
        answer("_oscjson._tcp.local", &a.instance, &a.host, a.address, a.query_port, ttl),
        answer("_osc._udp.local", &a.instance, &a.host, a.address, a.osc_port, ttl),
    ]
}

/// Multicasts the answers for both services ([`answer`]) from the mDNS port, on the announcement's interface.
///
/// [`Discovery::Platform`] differs: multicast may be refused (iOS asks for an entitlement), so it is only tried, and
/// the answers go straight to the chosen VRChat's mDNS port. The system's Bonjour answers VRChat's own query when VRChat
/// starts; these are for a VRChat that started first, and for one on a network that hides mDNS.
fn announce(a: &Announcement, ttl: u32) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(peer) = a.state.local_peer {
        if no_network_listening() { return Err(std::io::ErrorKind::PermissionDenied.into()); }
        let bind = a.state.local_browse.unwrap_or_else(|| (Ipv4Addr::LOCALHOST, 0).into());
        let socket = shared_discovery_socket(bind, None)?;
        let peer: socket2::SockAddr = peer.into();
        for answer in answers(a, ttl) { socket.send_to(&answer, &peer)?; }
        return Ok(());
    }
    // Neither to the network nor to this computer's own mDNS, whichever [`Discovery`].
    if no_network_listening() {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    let group: socket2::SockAddr = SocketAddr::from(([224, 0, 0, 251], 5353)).into();
    let Some(route) = &a.direct else {
        // The default interface may have changed since a failed first announcement.
        let socket = mdns_socket(if a.address.is_loopback() { primary_ipv4() } else { a.interface })?;
        for answer in answers(a, ttl) {
            socket.send_to(&answer, &group)?;
        }
        return Ok(());
    };
    let socket = match mdns_socket(a.interface) {
        Ok(socket) => socket,
        // The mDNS port is the system's: from another one, which VRChat may or may not take.
        Err(_) => {
            let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
            if let Some(ip) = a.interface {
                let _ = socket.set_multicast_if_v4(&ip);
            }
            socket
        }
    };
    let peer = route.peer();
    for answer in answers(a, ttl) {
        let _ = socket.send_to(&answer, &group);
        if let Some(peer) = peer {
            socket.send_to(&answer, &SocketAddr::from((peer, 5353)).into())?;
        }
    }
    Ok(())
}

/// macOS keeps an app off the local network until the person allows it (Privacy & Security, Local Network): sends fail with
/// "no route to host" while it asks and after a no. Noticed on the announcements, and cleared by the first that goes out.
static NETWORK_REFUSED: AtomicBool = AtomicBool::new(false);

/// Whether the system keeps this app off the local network, as far as its last announcement could tell.
pub fn local_network_refused() -> bool {
    NETWORK_REFUSED.load(Ordering::Relaxed)
}

/// Asks the system now whether it keeps this app off the local network, by an empty multicast datagram to the discard
/// port: refused both while macOS' question is unanswered and after a no. Without a network it says no.
#[cfg(target_os = "macos")]
pub fn local_network_held() -> bool {
    if no_network_listening() { return false; }
    let Some(ip) = primary_ipv4() else { return false };
    let send = || {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::DGRAM, Some(socket2::Protocol::UDP))?;
        socket.set_multicast_if_v4(&ip)?;
        socket.set_multicast_ttl_v4(1)?;
        socket.set_multicast_loop_v4(false)?;
        socket.send_to(&[], &SocketAddr::from(([224, 0, 0, 251], 9)).into())
    };
    send().is_err_and(|e| refused_by_system(&e))
}

/// Whether a send failed because the system refused it (`EHOSTUNREACH` on Apple's systems).
fn refused_by_system(e: &std::io::Error) -> bool {
    cfg!(target_vendor = "apple") && e.raw_os_error() == Some(65)
}

/// [`announce`] after each pause of `waits` (milliseconds, in turn), on a thread of its own.
fn announce_later(a: Announcement, waits: &'static [u64]) {
    struct SendingGuard(Arc<AtomicUsize>);
    impl Drop for SendingGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::AcqRel);
        }
    }
    if no_network_listening() { return; }
    a.state.sending.fetch_add(1, Ordering::AcqRel);
    let guard = SendingGuard(a.state.sending.clone());
    if std::thread::Builder::new().name("oscquery-announce".into()).spawn(move || {
        let _guard = guard;
        for &wait in waits {
            std::thread::sleep(Duration::from_millis(wait));
            if a.state.stop.load(Ordering::Acquire) { break; }
            let result = announce(&a, ANSWER_TTL);
            a.state.sent.store(result.is_ok(), Ordering::Release);
            match result {
                Ok(()) => NETWORK_REFUSED.store(false, Ordering::Relaxed),
                Err(e) if refused_by_system(&e) => {
                    if !NETWORK_REFUSED.swap(true, Ordering::Relaxed) {
                        eprintln!("the system keeps this app off the local network until it is allowed: {e}");
                    }
                }
                Err(e) => eprintln!("OSCQuery announcement failed: {e}"),
            }
        }
    }).is_err() {
        // `guard` is dropped here, decrementing `sending`.
    }
}

/// This machine's addresses: loopback and every interface's, read again (at most once a second) when an unknown
/// address knocks, since interfaces come and go.
#[derive(Default)]
struct LocalAddrs {
    addrs: Vec<std::net::IpAddr>,
    read_at: Option<std::time::Instant>,
}

impl LocalAddrs {
    fn contains(&mut self, ip: std::net::IpAddr) -> bool {
        if ip.is_loopback() || self.addrs.contains(&ip) {
            return true;
        }
        if self.read_at.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.read_at = Some(std::time::Instant::now());
            self.addrs = if_addrs::get_if_addrs().map(|l| l.into_iter().map(|i| i.ip()).collect()).unwrap_or_default();
        }
        self.addrs.contains(&ip)
    }
}

/// Where to reach a `VRChat-Client-*` OSCQuery service announced with `addresses`: VRChat serves it on the loopback
/// interface, preferred over the LAN address it announces too. Only this machine's VRChat counts: an announcement
/// whose addresses are all another machine's (another PC running VRChat, or a host posing as one) gives `None`.
fn vrchat_address(addresses: &[Ipv4Addr], port: u16, local: &mut LocalAddrs) -> Option<SocketAddr> {
    let ip =
        if addresses.iter().any(|a| a.is_loopback()) { Ipv4Addr::LOCALHOST } else { *addresses.iter().find(|a| local.contains(std::net::IpAddr::V4(**a)))? };
    Some(SocketAddr::from((ip, port)))
}

/// Where to reach a `VRChat-Client-*` OSCQuery service announced with `addresses` on the local network: at the address
/// the person entered (`wanted`), else at the first address of the local network it announces. A VRChat elsewhere (an
/// address the person did not enter, one beyond the local network) gives `None`.
fn lan_vrchat_address(addresses: &[Ipv4Addr], port: u16, wanted: Option<Ipv4Addr>) -> Option<SocketAddr> {
    let ip = match wanted {
        Some(ip) => addresses.contains(&ip).then_some(ip)?,
        None => *addresses.iter().find(|a| on_lan(**a) && !a.is_loopback())?,
    };
    Some(SocketAddr::from((ip, port)))
}

/// `addresses` with those sharing the most leading bits with `own` first: a host announced with several (a link-local one,
/// another interface's) is reached on the network this device is on. The order is kept otherwise.
fn nearest_first(mut addresses: Vec<Ipv4Addr>, own: Ipv4Addr) -> Vec<Ipv4Addr> {
    addresses.sort_by_key(|a| (u32::from(*a) ^ u32::from(own)).leading_zeros());
    addresses.reverse();
    addresses
}

/// The input port VRChat's OSCQuery service at `addr` says (its HOST_INFO's `OSC_PORT`), when it answers as VRChat.
fn vrchat_client_port(addr: SocketAddr) -> Option<u16> {
    vrchat_client_port_within(addr, Duration::from_secs(1))
}

/// Whether the OSCQuery service at `addr` answers as VRChat's.
pub fn answers_as_vrchat(addr: SocketAddr) -> bool {
    vrchat_client_port(addr).is_some()
}

/// [`vrchat_client_port`] with its answer waited for up to `limit`: a test's stand-in on a busy machine can take longer
/// than the second VRChat is given, which is not what the test is about.
fn vrchat_client_port_within(addr: SocketAddr, limit: Duration) -> Option<u16> {
    let info = serde_json::from_str::<serde_json::Value>(&http_get(addr, "/?HOST_INFO", limit).ok()?).ok()?;
    let port = info["OSC_PORT"].as_u64().and_then(|p| u16::try_from(p).ok()).filter(|p| *p != 0)?;
    info["NAME"].as_str().is_some_and(|n| n.starts_with("VRChat")).then_some(port)
}

/// How often the VRChat service in use is asked whether it still answers, and how many times in a row it may not
/// before it counts as gone (VRChat quit or crashed without saying so).
const RECHECK: Duration = Duration::from_secs(15);
const MISSES: u32 = 2;
/// An announcement that did not answer as VRChat is not tried again for this long (a host repeating it).
const REFUSED_FOR: Duration = Duration::from_secs(30);

/// The VRChat OSCQuery services announced from this machine that answered as VRChat, the newest last: the one in use.
/// A service comes in only by answering, and goes only once it stops answering, whatever the network says: an
/// announcement or a goodbye from another host changes nothing.
#[derive(Default)]
struct VrchatServices {
    verified: Vec<(String, SocketAddr)>,
    refused: HashMap<String, Instant>,
    misses: u32,
}

impl VrchatServices {
    fn current(&self) -> Option<SocketAddr> {
        self.verified.last().map(|(_, addr)| *addr)
    }

    /// `name` announced at `addr`: kept, as the one in use, when it answers as VRChat. Whether it was.
    fn announced(&mut self, name: &str, addr: SocketAddr, answers: impl Fn(SocketAddr) -> bool) -> bool {
        if self.verified.iter().any(|(n, a)| n == name && *a == addr) || self.refused.get(name).is_some_and(|t| t.elapsed() < REFUSED_FOR) {
            return false;
        }
        if !answers(addr) {
            if self.refused.len() >= 64 {
                self.refused.clear();
            }
            self.refused.insert(name.to_string(), Instant::now());
            return false;
        }
        self.refused.remove(name);
        self.verified.retain(|(n, _)| n != name);
        self.verified.push((name.to_string(), addr));
        self.misses = 0;
        true
    }

    /// The network says `name` is gone: it goes when it no longer answers.
    fn removed(&mut self, name: &str, answers: impl Fn(SocketAddr) -> bool) {
        let Some(i) = self.verified.iter().position(|(n, _)| n == name) else { return };
        if answers(self.verified[i].1) {
            return;
        }
        self.verified.remove(i);
        self.drop_silent(&answers);
    }

    /// The service in use, asked again: gone after [`MISSES`] times in a row without an answer.
    fn recheck(&mut self, answers: impl Fn(SocketAddr) -> bool) {
        let Some(addr) = self.current() else { return };
        if answers(addr) {
            self.misses = 0;
            return;
        }
        self.misses += 1;
        if self.misses >= MISSES {
            self.verified.pop();
            self.misses = 0;
            self.drop_silent(&answers);
        }
    }

    /// Those that no longer answer go, newest first, so that the one in use answers.
    fn drop_silent(&mut self, answers: &impl Fn(SocketAddr) -> bool) {
        while self.current().is_some_and(|addr| !answers(addr)) {
            self.verified.pop();
        }
    }
}

/// Whether a `VRChat-Client-*` service named `full` is the one the person chose by name (any, without one): its
/// instance name, with or without the service's domain.
fn named(full: &str, name: Option<&str>) -> bool {
    let short = |s: &str| {
        let s = s.trim_end_matches('.');
        s.strip_suffix("._oscjson._tcp.local").unwrap_or(s).to_ascii_lowercase()
    };
    name.is_none_or(|name| short(full) == short(name))
}

/// Keeps `found` pointing at this machine's VRChat OSCQuery service (`VRChat-Client-*`) while it runs
/// ([`VrchatServices`]), or, on the network (`lan`: the VRChat wanted there), at the chosen VRChat's, whose address and
/// input port the `route` takes. A VRChat that starts while the services run looks for them only as it starts, before
/// it could hear them: when its own service shows up, they are announced again ([`announce`]) so that it finds them.
///
/// `next(most)` is what is seen next, `Some(None)` after `most` with nothing: it waits until the next look at the service in
/// use at most, so that what else is seen meanwhile never puts that look off.
fn watch_vrchat(
    mut next: impl FnMut(Duration) -> Option<Option<Sighting>>,
    stop: &AtomicBool,
    found: &Mutex<Option<SocketAddr>>,
    announcement: &Announcement,
    lan: Option<&LanVrchat>,
    route: &Route,
) {
    let mut services = VrchatServices::default();
    let mut local = LocalAddrs::default();
    let mut checked = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        let before = services.current();
        match next(RECHECK.saturating_sub(checked.elapsed())) {
            // A short name from the system's Bonjour, a full one from mdns-sd.
            Some(Some(Sighting::Found { name, addresses, port })) if name.starts_with("VRChat-Client-") => {
                let addr = match lan {
                    None => vrchat_address(&addresses, port, &mut local),
                    Some(wanted) if named(&name, wanted.name.as_deref()) => {
                        lan_vrchat_address(&nearest_first(addresses, announcement.address), port, wanted.ip)
                    }
                    Some(_) => None,
                };
                let Some(addr) = addr else { continue };
                if services.announced(&name, addr, |a| route.answers(a)) {
                    checked = Instant::now();
                    // After VRChat's discovery is up (it announced itself), twice, and once more later.
                    announce_later(announcement.clone(), &[2000, 3500, 10000]);
                }
            }
            Some(Some(Sighting::Gone { name })) => services.removed(&name, |a| route.answers(a)),
            Some(_) => {}
            None => return,
        }
        if checked.elapsed() >= RECHECK {
            checked = Instant::now();
            services.recheck(|a| route.answers(a));
        }
        if services.current() != before {
            let current = services.current();
            *found.locked() = current;
            // On the network, the VRChat found is the one talked with now, at the input port it says. One that went
            // stays chosen: the Quest may come back, and nothing else is heard meanwhile.
            if let (Some(wanted), Some(addr)) = (lan, current) {
                if let std::net::SocketAddr::V4(v4) = addr {
                    route.choose(*v4.ip(), vrchat_client_port(addr).unwrap_or(wanted.osc_port));
                }
            }
        }
    }
}

impl Drop for OscService {
    fn drop(&mut self) {
        self.stop_within(RING_FOR);
    }
}

impl OscService {
    /// Stops everything within about `limit`: why the receiving thread was not heard to stop, if it was not. Half of the limit is its
    /// own, whatever the rest took.
    fn stop_within(&mut self, limit: Duration) -> Option<&'static str> {
        let since = Instant::now();
        let mut why = None;
        self.stop.store(true, Ordering::Relaxed);
        // Rung first, to end while the rest is done.
        let ring = || self.sender.send_to(&[], (self.bound, self.osc_port));
        let _ = ring();
        // The browsing thread waits for what comes next: nothing comes any more.
        self.sightings = None;
        if let Some(d) = self.mdns.take() {
            let _ = d.shutdown();
        }
        // VRChat forgets the services.
        if let Some(a) = &self.announcement {
            let _ = announce(a, 0);
        }
        // The receiving thread and the OSCQuery server wait for what comes next: empty datagrams and a connection wake
        // them, to see they are done. One that cannot be woken is left behind rather than holding up the app's end.
        let mut rang = ring();
        let mut woken = TcpStream::connect_timeout(&SocketAddr::from((self.bound, self.query_port)), HEARD_WITHIN).is_ok();
        if !woken && cfg!(windows) {
            if let Some(listener) = self.listener.upgrade() {
                listener.close();
            }
            woken = true;
        }
        let until = (since + limit).max(Instant::now() + limit / 2);
        for t in self.threads.drain(..) {
            match t.thread().name() {
                Some("oscquery-http") if !woken => continue,
                // A ring can be lost (a full buffer, whose datagrams wake it too): again until it is heard.
                Some("osc-receive") => {
                    let begun = Instant::now();
                    let mut closed = false;
                    while !t.is_finished() && Instant::now() < until {
                        if !closed {
                            rang = ring();
                        }
                        std::thread::sleep(Duration::from_millis(1));
                        // (one that is in the caller's hands is waited for: it waits at nothing of its own)
                        if cfg!(windows) && !closed && begun.elapsed() > HEARD_WITHIN && !self.handing_over.load(Ordering::Relaxed) {
                            closed = true;
                            self.sender.close();
                            let code = rang.as_ref().err().and_then(|e| e.raw_os_error()).unwrap_or(0);
                            crate::log_info!("OSC: the receiver did not hear its wake-up within {ms} ms (os {code}): its socket was closed under it", ms = begun.elapsed().as_millis(), code = code); // i18n: not shown (the log)
                        }
                    }
                    if !t.is_finished() {
                        let said = unheard(self.handing_over.load(Ordering::Relaxed), &rang);
                        why = Some(said);
                        // (Whether the other socket of the same address answered tells a network that swallows both from this one alone.)
                        let (ms, own) = (since.elapsed().as_millis(), self.bound.is_loopback());
                        let (word, code) = (crate::app_log::Word(said), rang.as_ref().err().and_then(|e| e.raw_os_error()).unwrap_or(0));
                        if first_of_version(&crate::paths::config_dir().join("osc-not-heard"), crate::app_version()) {
                            crate::log_warn!("OSC: the receiver did not stop within {ms} ms: {why} (os {code}), this computer's own address {own}, OSCQuery woken {woken}", ms = ms, why = word, code = code, own = own, woken = woken); // i18n: not shown (the log)
                        } else {
                            crate::log_info!("OSC: the receiver did not stop again within {ms} ms: {why} (os {code}), this computer's own address {own}, OSCQuery woken {woken}", ms = ms, why = word, code = code, own = own, woken = woken); // i18n: not shown (the log)
                        }
                        continue;
                    }
                }
                _ => {}
            }
            let _ = t.join();
        }
        why
    }
}

/// The next datagram at `socket`, within its own read timeout, for a test's stand-in: none is lost at that limit, as Windows
/// can with a plain read (see [`OscService::start`]).
#[cfg(any(test, feature = "test-support"))]
pub fn hear(socket: &UdpSocket, buf: &mut [u8]) -> std::io::Result<usize> {
    let until = socket.read_timeout()?.map(|limit| Instant::now() + limit);
    socket.set_nonblocking(true)?;
    let got = loop {
        match socket.recv_from(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && until.is_none_or(|t| Instant::now() < t) => std::thread::sleep(Duration::from_millis(1)),
            got => break got.map(|(n, _)| n),
        }
    };
    socket.set_nonblocking(false)?;
    got
}

#[cfg(test)]
mod platform_tests {
    use super::*;

    /// A stand-in for a VRChat's OSCQuery service: answers HOST_INFO as VRChat, with `osc_port`.
    fn vrchat(osc_port: u16) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf);
                let body = serde_json::json!({ "NAME": "VRChat-Client-TEST", "OSC_PORT": osc_port }).to_string();
                let _ = stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes());
            }
        });
        addr
    }

    fn lan_service(ports: Ports) -> OscService {
        let network = Network::Lan { ip: Ipv4Addr::LOCALHOST, vrchat: LanVrchat { osc_port: VRCHAT_OSC_PORT, ..Default::default() } };
        OscService::start_with("Test", &[], network, Discovery::Platform, ports, |_, _| {}).unwrap()
    }

    /// XCT-23: the browsing thread sleeps until something is seen; the service's end wakes it, it does not wait for its next look
    /// ([`RECHECK`]).
    #[test]
    fn the_browsing_thread_ends_with_the_service() {
        let service = lan_service(Ports::default());
        assert!(service.threads.iter().any(|t| t.thread().name() == Some("oscquery-browse")));
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        drop(service);
        assert!(started.elapsed() < RECHECK / 2, "{:?}", started.elapsed());
    }

    /// The browsing thread waits until the next look at the VRChat service in use at most: what else is seen meanwhile (other
    /// services, the daemon's own events) does not put that look off a whole wait, so a VRChat gone without a word is gone
    /// after [`MISSES`] looks [`RECHECK`] apart, as when the wait was a quarter of a second (before review 1124's W3).
    #[test]
    fn what_is_seen_between_two_looks_does_not_put_the_next_one_off() {
        let (stop, found) = (AtomicBool::new(false), Mutex::new(None));
        let route = Route::of(&Network::Loopback { vrchat_port: 9000 });
        let a = Announcement { state: Announcing::default(), interface: None, instance: "Test-1".into(), host: "test-1.local".into(), address: Ipv4Addr::LOCALHOST, osc_port: 1, query_port: 2, direct: None };
        let mut asked = Vec::new();
        watch_vrchat(
            |most| {
                asked.push(most);
                if asked.len() > 1 {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(300));
                Some(Some(Sighting::Gone { name: "Another-Service".into() }))
            },
            &stop,
            &found,
            &a,
            None,
            &route,
        );
        assert!(asked[0] <= RECHECK, "{asked:?}");
        assert!(asked[1] <= RECHECK - Duration::from_millis(300), "the next look stays where it was: {asked:?}");
    }

    #[test]
    fn a_handed_file_holds_one_vrchat_service() {
        let addr = std::net::SocketAddrV4::new(Ipv4Addr::LOCALHOST, 54321);
        assert_eq!(handed_query("VRChat-Client-ABCDEF 127.0.0.1:54321\n"), Some(("VRChat-Client-ABCDEF".into(), addr)));
        assert_eq!(handed_query(""), None);
        assert_eq!(handed_query("VRChat-Client-ABCDEF"), None, "no address");
        assert_eq!(handed_query("VRChat-Client-ABCDEF 127.0.0.1"), None, "no port");
        assert_eq!(handed_query("VRCFT 127.0.0.1:54321"), None, "another OSC app");
        assert_eq!(handed_query("VRChat-Client-ABCDEF 127.0.0.1:54321 more"), None);
    }

    /// The VR sandbox's test app reads VRChat's service from the file the sandbox writes (it cannot browse mDNS): the one
    /// written is found and used, one written in its place (VRChat started again) replaces it, and the file going takes it
    /// away once it no longer answers.
    #[test]
    fn a_service_handed_in_a_file_is_found_replaced_and_gone() {
        let dir = std::env::temp_dir().join(format!("orbiters-handed-{}-{}", std::process::id(), crate::clock::now_ns()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("vrchat-oscquery.txt");
        let mut next = handed_sightings(path.clone());
        let look = |next: &mut dyn FnMut(Duration) -> Option<Option<Sighting>>| next(Duration::from_millis(10)).unwrap();
        assert!(look(&mut next).is_none(), "no file, nothing seen");
        std::fs::write(&path, "VRChat-Client-AAAAAA 127.0.0.1:50001").unwrap();
        assert!(matches!(look(&mut next), Some(Sighting::Found { name, addresses, port: 50001 }) if name == "VRChat-Client-AAAAAA" && addresses == vec![Ipv4Addr::LOCALHOST]));
        assert!(look(&mut next).is_none(), "the same is not told again at once");
        std::fs::write(&path, "VRChat-Client-BBBBBB 127.0.0.1:50002").unwrap();
        assert!(matches!(look(&mut next), Some(Sighting::Gone { name }) if name == "VRChat-Client-AAAAAA"));
        assert!(matches!(look(&mut next), Some(Sighting::Found { name, port: 50002, .. }) if name == "VRChat-Client-BBBBBB"));
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(look(&mut next), Some(Sighting::Gone { name }) if name == "VRChat-Client-BBBBBB"));
        assert!(look(&mut next).is_none());

        // Through the watcher, as the app's browsing thread runs it: the VRChat answering at the handed address is used.
        let vrchat = vrchat(VRCHAT_OSC_PORT);
        std::fs::write(&path, format!("VRChat-Client-CCCCCC {vrchat}")).unwrap();
        let (stop, found) = (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(None)));
        let route = Route::of(&Network::Loopback { vrchat_port: VRCHAT_OSC_PORT });
        let a = Announcement { state: Announcing::default(), interface: None, instance: "Test-1".into(), host: "test-1.local".into(), address: Ipv4Addr::LOCALHOST, osc_port: 1, query_port: 2, direct: None };
        let watcher = {
            let (stop, found, path) = (stop.clone(), found.clone(), path.clone());
            std::thread::spawn(move || watch_vrchat(handed_sightings(path), &stop, &found, &a, None, &route))
        };
        let begin = Instant::now();
        while *found.lock().unwrap() != Some(vrchat) {
            assert!(begin.elapsed() < Duration::from_secs(30), "the handed VRChat was never used");
            std::thread::sleep(Duration::from_millis(20));
        }
        stop.store(true, Ordering::Relaxed);
        let ending = Instant::now();
        watcher.join().unwrap();
        assert!(ending.elapsed() < Duration::from_secs(2), "the watcher ends without waiting for its next look");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_host_with_several_addresses_is_reached_on_this_device_s_network() {
        let ip = |s: &str| s.parse::<Ipv4Addr>().unwrap();
        let addresses = vec![ip("127.0.0.1"), ip("169.254.150.121"), ip("10.0.0.9"), ip("192.168.1.134")];
        let sorted = nearest_first(addresses, ip("192.168.1.20"));
        assert_eq!(sorted[0], ip("192.168.1.134"));
        // And it is what gets chosen, loopback never.
        assert_eq!(lan_vrchat_address(&sorted, 5000, None), Some(SocketAddr::from((ip("192.168.1.134"), 5000))));
        assert_eq!(
            lan_vrchat_address(&nearest_first(vec![ip("127.0.0.1"), ip("169.254.1.1")], ip("192.168.1.20")), 5000, None),
            Some(SocketAddr::from((ip("169.254.1.1"), 5000)))
        );
    }

    #[test]
    fn ports_asked_for_are_kept_and_taken_ones_replaced() {
        // Ports below those the computer gives out by itself: nothing gets one of them between its return and the last start.
        let mut at = 20_000 + (std::process::id() % 10_000) as u16 * 2;
        let (first, wanted) = loop {
            let wanted = Ports { osc: at, query: at + 1 };
            let first = lan_service(wanted);
            if (first.osc_port, first.query_port) == (wanted.osc, wanted.query) {
                break (first, wanted);
            }
            at += 2;
            assert!(at < 45_000, "no two free ports");
        };
        // Taken: others, and no failure.
        let second = lan_service(wanted);
        assert_ne!((second.osc_port, second.query_port), (wanted.osc, wanted.query));
        drop(second);
        // Free again, on purpose without a goodbye: the same ones.
        first.stop_quietly();
        let again = lan_service(wanted);
        assert_eq!((again.osc_port, again.query_port), (wanted.osc, wanted.query));
    }

    /// The answers reach the chosen VRChat directly, in the shape VRChat takes, with this service's ports.
    #[test]
    fn answers_go_directly_to_the_chosen_vrchat() {
        let route = Arc::new(Route { lan: true, target: Mutex::new(None), peer: Mutex::new(None), local_port: None, lent: Mutex::new(None), filter: Mutex::new(None) });
        let a = Announcement {
            state: Announcing::default(),
            interface: None,
            instance: "Test-4242".into(),
            host: "test-4242.local".into(),
            address: Ipv4Addr::new(192, 168, 1, 20),
            osc_port: 4242,
            query_port: 4243,
            direct: Some(route),
        };
        let [query, osc] = answers(&a, ANSWER_TTL);
        let text = |b: &[u8]| String::from_utf8_lossy(b).to_string();
        assert!(text(&query).contains("_oscjson"), "{query:?}");
        assert!(text(&osc).contains("_osc"), "{osc:?}");
        assert!(query.windows(2).any(|w| w == 4243u16.to_be_bytes()), "the query port is in the SRV record");
        assert!(osc.windows(2).any(|w| w == 4242u16.to_be_bytes()), "the OSC port is in the SRV record");
        assert!(query.windows(4).any(|w| w == [192, 168, 1, 20]), "the phone's address is in the A record");
        // A test announces nothing. On the network, no chosen VRChat and a socket that may not multicast: nothing fails.
        let sent = announce(&a, ANSWER_TTL);
        if no_network_listening() {
            assert_eq!(sent.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
        } else {
            sent.unwrap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// CORE2-8: a float that is not a number never leaves the reader: a pose with one is let go whole, a parameter with
    /// one too, and the finite ones pass as before.
    #[test]
    fn floats_that_are_not_numbers_stay_out() {
        let pose = "/tracking/vrsystem/leftwrist/pose";
        let six = |bad: f32| vec![OscType::Float(0.1), OscType::Float(1.2), OscType::Float(0.3), OscType::Float(bad), OscType::Float(0.0), OscType::Float(0.0)];
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(event_of(pose.into(), six(bad)), None, "{bad}");
            assert_eq!(event_of("/avatar/parameters/Speed".into(), vec![OscType::Float(bad)]), None, "{bad}");
        }
        assert_eq!(event_of(pose.into(), vec![OscType::Double(1e300)]), None, "a double beyond a float");
        assert!(matches!(event_of(pose.into(), six(0.5)), Some(OscEvent::Values { values, .. }) if values.len() == 6));
        assert_eq!(
            event_of("/avatar/parameters/Speed".into(), vec![OscType::Float(0.25)]),
            Some(OscEvent::Parameter { name: "Speed".into(), value: OscValue::Float(0.25) })
        );
        let tree = serde_json::json!({"FULL_PATH": "/avatar/parameters/Big", "TYPE": "f", "VALUE": [1e300], "ACCESS": 3});
        let mut nodes = Vec::new();
        walk_tree(&tree, &mut |n| nodes.push(n));
        assert!(nodes.is_empty(), "OSCQuery's value beyond a float is no value");
    }

    /// How long a test waits for what has to come: far longer than a machine running the whole test suite takes, and only
    /// waited in full by a test that fails.
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Waits for `n` events at least.
    fn wait_for(got: &Mutex<Vec<(OscEvent, u64)>>, n: usize) {
        let begin = Instant::now();
        while got.lock().unwrap().len() < n {
            assert!(begin.elapsed() < PATIENCE, "{n} events never came: {:?}", got.lock().unwrap());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits for the service to have read and dropped `n` datagrams in all.
    fn wait_turned_away(svc: &OscService, n: u64) {
        let begin = Instant::now();
        while svc.turned_away() < n {
            assert!(begin.elapsed() < PATIENCE, "the service never read the datagram it should drop ({} dropped)", svc.turned_away());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Production 60288: a quit waited 15.5 s for a receiver that did not hear its wake-up, and the log did not say why.
    #[test]
    fn a_receiver_that_does_not_stop_is_left_behind_with_its_reason() {
        let (entered, inside) = mpsc::channel();
        let (let_go, held) = mpsc::channel::<()>();
        let held = Mutex::new(held);
        let mut svc = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, move |_, _| {
            let _ = entered.send(());
            let _ = held.lock().unwrap().recv();
        }).unwrap();
        let msg = OscPacket::Message(OscMessage { addr: "/avatar/parameters/A".into(), args: vec![OscType::Bool(true)] });
        UdpSocket::bind("127.0.0.1:0").unwrap().send_to(&rosc::encoder::encode(&msg).unwrap(), ("127.0.0.1", svc.osc_port)).unwrap();
        inside.recv_timeout(PATIENCE).unwrap();
        assert_eq!(svc.stop_within(Duration::from_millis(50)), Some("it is still handing over what it received"));
        drop(let_go);
        let mut idle = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, |_, _| {}).unwrap();
        assert_eq!(idle.stop_within(PATIENCE), None);
    }

    /// Left behind by a stop it did not hear, the receiver still handed over the next datagram, and it kept its port for good.
    #[test]
    fn a_receiver_that_missed_its_wake_up_hands_nothing_over_and_ends() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let mut svc = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        let (client, port) = (UdpSocket::bind("127.0.0.1:0").unwrap(), svc.osc_port);
        let msg = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: "/avatar/parameters/A".into(), args: vec![OscType::Bool(true)] })).unwrap();
        client.send_to(&msg, ("127.0.0.1", port)).unwrap();
        wait_for(&got, 1);
        // (Back in its read by now.)
        std::thread::sleep(Duration::from_millis(50));
        svc.stop.store(true, Ordering::Relaxed);
        client.send_to(&msg, ("127.0.0.1", port)).unwrap();
        assert_eq!(svc.stop_within(PATIENCE), None);
        assert_eq!(got.lock().unwrap().len(), 1);
        // Its wake-up goes elsewhere, as where this computer's own network is silent (60660): it ends by itself, or its socket is closed.
        {
            let mut deaf = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, |_, _| {}).unwrap();
            let elsewhere = UdpSocket::bind("127.0.0.1:0").unwrap();
            deaf.osc_port = elsewhere.local_addr().unwrap().port();
            let (heard_at, asked_at) = (deaf.sender.local_addr().unwrap(), deaf.listener.upgrade().unwrap().local_addr().unwrap());
            if cfg!(windows) {
                let nobody = TcpListener::bind("127.0.0.1:0").unwrap();
                deaf.query_port = nobody.local_addr().unwrap().port();
            }
            assert_eq!(deaf.stop_within(Duration::from_secs(10)), None);
            drop(deaf);
            assert!(UdpSocket::bind(heard_at).is_ok() && TcpListener::bind(asked_at).is_ok(), "and both ports are free");
        }
    }

    /// Every quit is a run of its own: a computer whose receiver never hears would report at each.
    #[test]
    fn an_unheard_receiver_is_reported_once_a_version() {
        let dir = std::env::temp_dir().join(format!("orbiters-osc-not-heard-{}", std::process::id()));
        let file = dir.join("said");
        let said = ["0.3.20", "0.3.20", "0.3.21", "0.3.21"].map(|v| first_of_version(&file, v));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(said, [true, false, true, false]);
    }

    #[test]
    fn receives_parameters_and_serves_tree() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let svc = OscService::start("Orbiters - N4N0 test", &["OrbitersRecord".into()], Network::Loopback { vrchat_port: 9 }, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        assert!(!cfg!(windows) || svc.sender.read_timeout().unwrap().is_none(), "Windows can lose what comes just as a read with a limit gives up");
        let client = UdpSocket::bind("127.0.0.1:0").unwrap();
        let send = |addr: &str, args: Vec<OscType>| {
            let msg = OscPacket::Message(OscMessage { addr: addr.into(), args });
            client.send_to(&rosc::encoder::encode(&msg).unwrap(), ("127.0.0.1", svc.osc_port)).unwrap();
        };
        let before = crate::clock::now_ns();
        send("/avatar/parameters/OrbitersRecord", vec![OscType::Bool(true)]);
        send(
            "/tracking/vrsystem/head/pose",
            vec![OscType::Float(0.1), OscType::Float(1.6), OscType::Float(0.0), OscType::Float(0.0), OscType::Float(90.0), OscType::Float(0.0)],
        );
        send("/avatar/change", vec![OscType::String("avtr_x".into())]);
        wait_for(&got, 3);
        let got = got.lock().unwrap();
        assert_eq!(got[0].0, OscEvent::Parameter { name: "OrbitersRecord".into(), value: OscValue::Bool(true) });
        assert!(got[0].1 >= before && got[0].1 <= crate::clock::now_ns());
        match &got[1].0 {
            OscEvent::Values { address, values } => {
                assert_eq!((address.as_str(), values.len(), &values[4]), ("/tracking/vrsystem/head/pose", 6, &OscValue::Float(90.0)))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(got[2].0, OscEvent::AvatarChanged { id: "avtr_x".into() });

        let mut s = TcpStream::connect(("127.0.0.1", svc.query_port)).unwrap();
        s.write_all(b"GET /?HOST_INFO HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("\"OSC_PORT\"") && resp.contains(&svc.osc_port.to_string()));
        let tree = query_tree(&["OrbitersRecord".into()]);
        assert_eq!(tree["CONTENTS"]["avatar"]["CONTENTS"]["parameters"]["CONTENTS"]["OrbitersRecord"]["ACCESS"], 2);
        assert_eq!(tree["CONTENTS"]["tracking"]["CONTENTS"]["vrsystem"]["CONTENTS"]["leftwrist"]["CONTENTS"]["pose"]["TYPE"], "ffffff");
    }

    #[test]
    fn reads_current_values_from_vrchat_tree() {
        // A stand-in for VRChat's OSCQuery service, answering in chunks like .NET's HttpListener can.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let tree = serde_json::json!({ "FULL_PATH": "/avatar", "ACCESS": 0, "CONTENTS": {
            "change": { "FULL_PATH": "/avatar/change", "TYPE": "s", "ACCESS": 3, "VALUE": ["avtr_1234"] },
            "parameters": { "FULL_PATH": "/avatar/parameters", "ACCESS": 0, "CONTENTS": {
                "v2": { "FULL_PATH": "/avatar/parameters/v2", "ACCESS": 0, "CONTENTS": {
                    "JawOpen": { "FULL_PATH": "/avatar/parameters/v2/JawOpen", "TYPE": "f", "ACCESS": 3, "VALUE": [0.25] }
                } },
                "Viseme": { "FULL_PATH": "/avatar/parameters/Viseme", "TYPE": "i", "ACCESS": 1, "VALUE": [7] },
                "MuteSelf": { "FULL_PATH": "/avatar/parameters/MuteSelf", "TYPE": "T", "ACCESS": 1, "VALUE": [false] }
            } }
        } })
        .to_string();
        let tree_copy = tree.clone();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).starts_with("GET /avatar HTTP/1.1"));
            let (a, b) = tree.split_at(tree.len() / 2);
            let body = format!("{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len());
            s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n{body}").as_bytes()).unwrap();
        });
        let mut values = vrchat_values(addr, PATIENCE).unwrap();
        server.join().unwrap();
        values.sort_by(|a, b| a.0.cmp(&b.0));
        // With what OSC may write: VRChat's own are read only.
        let mut nodes = Vec::new();
        tree_nodes(&serde_json::from_str(&tree_copy).unwrap(), &mut nodes);
        nodes.sort_by(|a, b| a.path.cmp(&b.path));
        let writable: Vec<(&str, bool)> = nodes.iter().map(|n| (n.path.as_str(), n.writable)).collect();
        assert_eq!(
            writable,
            vec![
                ("/avatar/change", true),
                ("/avatar/parameters/MuteSelf", false),
                ("/avatar/parameters/Viseme", false),
                ("/avatar/parameters/v2/JawOpen", true)
            ]
        );
        let mut silent = Vec::new();
        tree_nodes(&serde_json::json!({ "FULL_PATH": "/avatar/parameters/Old", "TYPE": "T", "VALUE": [true] }), &mut silent);
        assert!(silent[0].writable, "a tree that says nothing of access: writable");
        assert_eq!(
            values,
            vec![
                ("/avatar/change".into(), OscValue::Text("avtr_1234".into())),
                ("/avatar/parameters/MuteSelf".into(), OscValue::Bool(false)),
                ("/avatar/parameters/Viseme".into(), OscValue::Int(7)),
                ("/avatar/parameters/v2/JawOpen".into(), OscValue::Float(0.25)),
            ]
        );
    }

    /// Field reports (batch 1209) said "an error of words alone": what failed now reaches the log as a kind and a code,
    /// never words made while running, and a person still reads the words of before.
    #[test]
    fn what_fails_in_an_answer_can_be_said_to_the_log() {
        use crate::app_log::Plain as _;
        fn serve(answer: &'static [u8]) -> SocketAddr {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                let (mut s, _) = listener.accept().unwrap();
                let _ = s.read(&mut [0u8; 1024]);
                let _ = s.write_all(answer);
            });
            addr
        }
        let said = |answer: &'static [u8]| http_get(serve(answer), "/avatar", PATIENCE).unwrap_err();
        let status = said(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n");
        assert_eq!(status.plain(), "HTTP status 503");
        assert!(status.to_string().contains("503"), "{status}");
        assert_eq!(crate::app_log::fault_of(&status).and_then(|f| f.code), Some(503));
        assert_eq!(said(b"").plain(), "connection closed without an answer");
        assert_eq!(said(b"SSH-2.0-other\r\n\r\n").plain(), "not an HTTP answer");
        assert_eq!(said(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n40\r\nshort").plain(), "truncated chunk");
        // An empty tree (VRChat answering while it loads) is JSON's end of input, which the log says too.
        let empty = vrchat_values(serve(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n"), PATIENCE).unwrap_err();
        assert!(empty.plain().starts_with("JSON: Eof"), "{}", empty.plain());
    }

    #[test]
    fn answers_that_never_end_or_grow_too_big_are_refused() {
        // One byte every 100 ms, forever: every read is quick, the whole answer never comes.
        let slow = TcpListener::bind("127.0.0.1:0").unwrap();
        let slow_addr = slow.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = slow.accept().unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n");
            while s.write_all(b" ").is_ok() {
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let started = Instant::now();
        assert!(http_get(slow_addr, "/avatar", Duration::from_millis(500)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());

        // A body larger than any OSCQuery tree.
        let big = TcpListener::bind("127.0.0.1:0").unwrap();
        let big_addr = big.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = big.accept().unwrap();
            let _ = s.read(&mut [0u8; 1024]);
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n");
            let block = vec![b' '; 1 << 20];
            for _ in 0..(MAX_ANSWER >> 20) + 2 {
                if s.write_all(&block).is_err() {
                    break;
                }
            }
            // Closed only once the client gave up.
            let _ = s.read(&mut [0u8; 16]);
        });
        let err = http_get(big_addr, "/avatar", Duration::from_secs(10)).unwrap_err();
        assert!(err.to_string().contains("MB"), "{err}");
    }

    #[test]
    fn only_this_machines_vrchat_counts() {
        let mut local = LocalAddrs::default();
        // VRChat announces the loopback address with its LAN one: loopback wins.
        let addr = vrchat_address(&[Ipv4Addr::new(192, 0, 2, 7), Ipv4Addr::LOCALHOST], 50000, &mut local);
        assert_eq!(addr, Some(SocketAddr::from(([127, 0, 0, 1], 50000))));
        // Another machine's VRChat (TEST-NET-1, never this machine's), or an announcement without an address.
        assert_eq!(vrchat_address(&[Ipv4Addr::new(192, 0, 2, 7)], 50000, &mut local), None);
        assert_eq!(vrchat_address(&[], 50000, &mut local), None);
        // One of this machine's own addresses.
        if let Some(ip) = primary_ipv4() {
            assert_eq!(vrchat_address(&[Ipv4Addr::new(192, 0, 2, 7), ip], 50000, &mut local), Some(SocketAddr::from((ip, 50000))));
        }
    }

    /// `depth` bundles, one inside the other, around a message.
    fn nested_bundles(depth: usize, message: &OscMessage) -> Vec<u8> {
        let mut packet = rosc::encoder::encode(&OscPacket::Message(message.clone())).unwrap();
        for _ in 0..depth {
            let mut outer = b"#bundle\0".to_vec();
            outer.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
            outer.extend_from_slice(&(packet.len() as u32).to_be_bytes());
            outer.extend_from_slice(&packet);
            packet = outer;
        }
        packet
    }

    #[test]
    fn deep_nesting_is_dropped_without_recursing() {
        let message = OscMessage { addr: "/avatar/parameters/Viseme".into(), args: vec![OscType::Int(3)] };
        let shallow = nested_bundles(3, &message);
        assert!(nesting_within_limit(&shallow));
        assert!(nesting_within_limit(&nested_bundles(MAX_NESTING, &message)));
        assert!(!nesting_within_limit(&nested_bundles(MAX_NESTING + 1, &message)));
        // Arrays nested in a message's arguments.
        let arrays = |depth: usize| {
            let mut content = vec![OscType::Int(1)];
            for _ in 0..depth {
                content = vec![OscType::Array(rosc::OscArray { content })];
            }
            rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: "/x".into(), args: content })).unwrap()
        };
        assert!(nesting_within_limit(&arrays(2)) && !nesting_within_limit(&arrays(MAX_NESTING + 1)));

        // Bundles are walked in order, at any depth they are allowed.
        let (_, packet) = rosc::decoder::decode_udp(&shallow).unwrap();
        let second = OscPacket::Message(OscMessage { addr: "/avatar/eyeheight".into(), args: vec![OscType::Float(1.5)] });
        let both = OscPacket::Bundle(rosc::OscBundle { timetag: (0, 1).into(), content: vec![packet, second] });
        let mut events = Vec::new();
        events_from_packet(&both, &mut events);
        assert_eq!(
            events,
            vec![
                OscEvent::Parameter { name: "Viseme".into(), value: OscValue::Int(3) },
                OscEvent::Values { address: "/avatar/eyeheight".into(), values: vec![OscValue::Float(1.5)] },
            ]
        );

        // A datagram nested 3,000 deep (rosc alone would overflow the receiving thread's stack) is dropped, and the
        // service keeps receiving.
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let svc = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        let client = udp_socket(SocketAddr::from(([127, 0, 0, 1], 0))).unwrap();
        let deep = nested_bundles(3000, &message);
        assert!(deep.len() < 65_000);
        client.send_to(&deep, ("127.0.0.1", svc.osc_port)).unwrap();
        client.send_to(&shallow, ("127.0.0.1", svc.osc_port)).unwrap();
        wait_for(&got, 1);
        std::thread::sleep(Duration::from_millis(100));
        let got = got.lock().unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, OscEvent::Parameter { name: "Viseme".into(), value: OscValue::Int(3) });
    }

    /// The desktop's answer: its services at 127.0.0.1, under its own name.
    fn loopback_answer(service: &str, instance: &str, port: u16, ttl: u32) -> Vec<u8> {
        answer(service, instance, HOST, Ipv4Addr::LOCALHOST, port, ttl)
    }

    /// The answer VRChat reads: a response with one answer and three additional records, the PTR to the instance,
    /// the SRV with the port and host, the TXT, and the host's A record at 127.0.0.1; every TTL 0 for a goodbye.
    #[test]
    fn loopback_answers_have_the_shape_vrchat_reads() {
        fn read_name(buf: &[u8], at: &mut usize) -> String {
            let mut labels = Vec::new();
            loop {
                let n = buf[*at] as usize;
                *at += 1;
                if n == 0 {
                    return labels.join(".");
                }
                labels.push(String::from_utf8(buf[*at..*at + n].to_vec()).unwrap());
                *at += n;
            }
        }
        for ttl in [120, 0] {
            let a = loopback_answer("_oscjson._tcp.local", "Orbiters-desktop-50123", 50124, ttl);
            assert_eq!(&a[..12], &[0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3]);
            let mut at = 12;
            let mut records = Vec::new();
            for _ in 0..4 {
                let owner = read_name(&a, &mut at);
                let kind = u16::from_be_bytes([a[at], a[at + 1]]);
                let class = u16::from_be_bytes([a[at + 2], a[at + 3]]);
                let record_ttl = u32::from_be_bytes(a[at + 4..at + 8].try_into().unwrap());
                let len = u16::from_be_bytes([a[at + 8], a[at + 9]]) as usize;
                at += 10;
                records.push((owner, kind, class, record_ttl, a[at..at + len].to_vec()));
                at += len;
            }
            assert_eq!(at, a.len(), "nothing after the records");
            let full = "Orbiters-desktop-50123._oscjson._tcp.local";
            let (owner, kind, class, record_ttl, data) = &records[0];
            assert_eq!((owner.as_str(), *kind, *class, *record_ttl), ("_oscjson._tcp.local", 12, 1, ttl));
            assert_eq!(read_name(data, &mut 0), full);
            let (owner, kind, class, _, data) = &records[1];
            assert_eq!((owner.as_str(), *kind, *class), (full, 33, 0x8001));
            assert_eq!(u16::from_be_bytes([data[4], data[5]]), 50124);
            assert_eq!(read_name(data, &mut 6), HOST);
            assert_eq!((records[2].1, &records[2].4[..]), (16, &b"\x09txtvers=1"[..]));
            assert_eq!((records[3].0.as_str(), records[3].1, &records[3].4[..]), (HOST, 1, &[127u8, 0, 0, 1][..]));
            assert!(records.iter().all(|r| r.3 == ttl));
        }
    }

    #[test]
    fn a_service_not_advertised_listens_on_the_loopback_interface_only() {
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let svc = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        assert!(svc.sender.local_addr().unwrap().ip().is_loopback());
        if no_network_listening() {
            return;
        }
        let Some(ip) = primary_ipv4() else { return };
        // Sent to this machine's LAN address: nothing listens there.
        let client = UdpSocket::bind((ip, 0)).unwrap();
        let msg = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: "/avatar/parameters/OrbitersRecord".into(), args: vec![OscType::Bool(true)] }))
            .unwrap();
        let _ = client.send_to(&msg, (ip, svc.osc_port));
        std::thread::sleep(Duration::from_millis(300));
        assert!(got.lock().unwrap().is_empty());
    }

    #[test]
    fn only_what_the_app_reads_passes() {
        let message = |addr: &str, args: Vec<OscType>| OscPacket::Message(OscMessage { addr: addr.into(), args });
        let mut events = Vec::new();
        for packet in [
            message("/chatbox/input", vec![OscType::String("hi".into()), OscType::Bool(true)]),
            message("/input/Jump", vec![OscType::Int(1)]),
            message(&format!("/avatar/parameters/{}", "x".repeat(600)), vec![OscType::Bool(true)]),
            message("/tracking/vrsystem/head/pose", vec![OscType::Float(0.0); MAX_ARGUMENTS + 1]),
            message("/avatar/change", vec![OscType::String(r"..\..\settings".into())]),
            message("/avatar/parameters/", vec![OscType::Bool(true)]),
        ] {
            events_from_packet(&packet, &mut events);
        }
        assert!(events.is_empty(), "{events:?}");
        events_from_packet(&message("/usercamera/Mode", vec![OscType::Int(2)]), &mut events);
        events_from_packet(&message("/avatar/parameters/Big", vec![OscType::Long(1 << 40)]), &mut events);
        events_from_packet(&message("/avatar/change", vec![OscType::String("avtr_4cf554b4-430c-4f8f-b53e-1f294eed230b".into())]), &mut events);
        assert_eq!(
            events,
            vec![
                OscEvent::Values { address: "/usercamera/Mode".into(), values: vec![OscValue::Int(2)] },
                OscEvent::Parameter { name: "Big".into(), value: OscValue::Float((1u64 << 40) as f32) },
                OscEvent::AvatarChanged { id: "avtr_4cf554b4-430c-4f8f-b53e-1f294eed230b".into() },
            ]
        );
    }

    #[test]
    fn a_request_in_pieces_gets_its_answer_and_half_a_request_none() {
        let svc = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, |_, _| {}).unwrap();
        let mut s = TcpStream::connect(("127.0.0.1", svc.query_port)).unwrap();
        s.set_nodelay(true).unwrap();
        s.write_all(b"GET /?HOST").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        s.write_all(b"_INFO HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        let mut answer = String::new();
        s.read_to_string(&mut answer).unwrap();
        assert!(answer.contains("\"OSC_PORT\""), "{answer}");
        // A request line never finished: no tree comes back.
        let mut half = TcpStream::connect(("127.0.0.1", svc.query_port)).unwrap();
        half.write_all(b"GET /av").unwrap();
        let mut answer = String::new();
        let _ = half.read_to_string(&mut answer);
        assert!(answer.is_empty(), "{answer}");
        // Stopping wakes the server: it ends at once.
        let started = Instant::now();
        drop(svc);
        assert!(started.elapsed() < PATIENCE, "the threads were not woken by the stop: {:?}", started.elapsed());
    }

    #[test]
    fn reads_one_value_of_vrchats_tree() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                let mut buf = [0u8; 1024];
                let n = s.read(&mut buf).unwrap();
                let request = String::from_utf8_lossy(&buf[..n]).into_owned();
                let answer = if request.starts_with("GET /avatar/parameters/Orbiters%20Record HTTP/1.1") {
                    let body = r#"{"FULL_PATH":"/avatar/parameters/Orbiters Record","TYPE":"T","ACCESS":3,"VALUE":[true]}"#;
                    format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
                };
                s.write_all(answer.as_bytes()).unwrap();
            }
        });
        assert_eq!(vrchat_value(addr, "/avatar/parameters/Orbiters Record", PATIENCE).unwrap(), Some(OscValue::Bool(true)));
        assert_eq!(vrchat_value(addr, "/avatar/parameters/Nope", PATIENCE).unwrap(), None, "the avatar has no such parameter");
        server.join().unwrap();
        // Nothing listens: VRChat cannot tell, which is not a no.
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(vrchat_value(gone, "/avatar/parameters/Nope", Duration::from_millis(500)).is_err());
    }

    /// Production (batch 1214, report 489): VRChat answers 404 for `/avatar` for a minute after it starts; that is an
    /// answer, told apart from VRChat not answering.
    #[test]
    fn a_404_for_the_avatar_tree_is_an_answer_without_a_tree() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            for answer in ["HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n", "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\n\r\n"] {
                let (mut s, _) = listener.accept().unwrap();
                let _ = s.read(&mut [0u8; 1024]).unwrap();
                s.write_all(answer.as_bytes()).unwrap();
            }
        });
        let e = vrchat_values(addr, PATIENCE).unwrap_err();
        assert!(no_avatar_tree(&e), "{e:#}");
        use crate::app_log::Plain as _;
        assert_eq!(e.plain(), "no avatar tree 404");
        let e = vrchat_values(addr, PATIENCE).unwrap_err();
        assert!(!no_avatar_tree(&e), "another status is a failure: {e:#}");
        server.join().unwrap();
        let gone = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(!no_avatar_tree(&vrchat_values(gone, Duration::from_millis(500)).unwrap_err()), "not reached is a miss");
    }

    #[test]
    fn only_vrchat_answers_as_vrchat() {
        let host = |info: &'static str| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                if let Ok((mut s, _)) = listener.accept() {
                    let _ = s.read(&mut [0u8; 1024]);
                    let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{info}", info.len()).as_bytes());
                }
            });
            addr
        };
        // Each stand-in answers at once, so only a failing test waits the whole limit.
        let is_vrchat_client = |addr| vrchat_client_port_within(addr, PATIENCE).is_some();
        assert!(is_vrchat_client(host(r#"{"NAME":"VRChat-Client-A1B2C3","OSC_IP":"127.0.0.1","OSC_PORT":9000}"#)));
        assert!(!is_vrchat_client(host(r#"{"NAME":"VRCFT","OSC_IP":"127.0.0.1","OSC_PORT":9010}"#)), "another OSC app");
        assert!(!is_vrchat_client(host(r#"{"NAME":"Orbiters desktop","OSC_PORT":50000}"#)), "this one");
        assert!(!is_vrchat_client(host(r#"{"NAME":"VRChat-Client-A1B2C3"}"#)), "no OSC port");
        // On this machine, only the VRChat on the app's port is the app's: one the add-on started with `--osc=9010:…`
        // is a side session, and the app never talks with it or reads its tree (measured 2026-11-15: each VRChat
        // advertises its own `VRChat-Client-*` service with its own OSC port).
        let route = Route::of(&Network::Loopback { vrchat_port: 9000 });
        assert!(route.answers(host(r#"{"NAME":"VRChat-Client-A1B2C3","OSC_IP":"127.0.0.1","OSC_PORT":9000}"#)));
        assert!(!route.answers(host(r#"{"NAME":"VRChat-Client-0D0E0D","OSC_IP":"127.0.0.1","OSC_PORT":9010}"#)), "a side session");
    }

    #[test]
    fn a_lent_app_talks_with_the_lent_vrchat_and_a_filter_drops_side_sessions() {
        let route = Route::of(&Network::Loopback { vrchat_port: 9000 });
        assert_eq!(route.target(), Some(SocketAddr::from(([127, 0, 0, 1], 9000))));
        let (side, query) = (SocketAddr::from(([127, 0, 0, 1], 9010)), SocketAddr::from(([127, 0, 0, 1], 60102)));
        *route.lent.lock().unwrap() = Some((side, query));
        assert_eq!(route.target(), Some(side));
        *route.lent.lock().unwrap() = None;
        assert_eq!(route.target(), Some(SocketAddr::from(([127, 0, 0, 1], 9000))), "given back");
        assert!(route.takes(side, &[]), "no filter: everything");
        *route.filter.lock().unwrap() = Some(FilterSlot(Arc::new(|from: SocketAddr, _: &[u8]| from.port() != 57303)));
        assert!(!route.takes(SocketAddr::from(([127, 0, 0, 1], 57303)), &[]));
        assert!(route.takes(SocketAddr::from(([127, 0, 0, 1], 50000)), &[]));
    }

    #[test]
    fn vrchat_is_kept_until_it_stops_answering() {
        let (real, other, fake) =
            (SocketAddr::from(([127, 0, 0, 1], 50001)), SocketAddr::from(([127, 0, 0, 1], 50002)), SocketAddr::from(([127, 0, 0, 1], 50003)));
        let answering = std::cell::RefCell::new(vec![real, other]);
        let answers = |addr: SocketAddr| answering.borrow().contains(&addr);
        let (a, b) = ("VRChat-Client-AAAAAA._oscjson._tcp.local.", "VRChat-Client-BBBBBB._oscjson._tcp.local.");
        let mut s = VrchatServices::default();
        assert!(s.announced(a, real, answers));
        // An announcement that does not answer, then a goodbye for the real one from someone else: nothing changes.
        assert!(!s.announced("VRChat-Client-EVIL._oscjson._tcp.local.", fake, answers));
        s.removed(a, answers);
        assert_eq!(s.current(), Some(real));
        // A second VRChat; once it stops answering, the first is used again.
        assert!(s.announced(b, other, answers));
        assert_eq!(s.current(), Some(other));
        answering.borrow_mut().retain(|addr| *addr != other);
        s.recheck(answers);
        assert_eq!(s.current(), Some(other), "one miss is not enough");
        s.recheck(answers);
        assert_eq!(s.current(), Some(real));
        // VRChat quits: its goodbye is believed once it no longer answers.
        answering.borrow_mut().clear();
        s.removed(a, answers);
        assert_eq!(s.current(), None);
    }

    /// A stand-in Quest on the loopback range: its own address (127.0.0.2 and so on stand for the devices of a Wi-Fi).
    /// macOS has only 127.0.0.1 unless an administrator aliases others: the tests that need them do not run there.
    #[cfg_attr(target_vendor = "apple", allow(dead_code))]
    fn device(last: u8) -> UdpSocket {
        let socket = UdpSocket::bind((Ipv4Addr::new(127, 0, 0, last), 0)).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        socket
    }

    /// An HTTP request to the service's OSCQuery from `from`; its answer (empty when it was refused). The service closes
    /// the connection once it answered, and at once when it refuses, so the long limits are only ever waited by a failing
    /// test (800 ms once ended before a busy machine's answer came: empty, as if refused).
    #[cfg_attr(target_vendor = "apple", allow(dead_code))]
    fn ask_from(from: Ipv4Addr, to: SocketAddr, path: &str) -> String {
        let socket = socket2::Socket::new(socket2::Domain::IPV4, socket2::Type::STREAM, Some(socket2::Protocol::TCP)).unwrap();
        socket.bind(&SocketAddr::from((from, 0)).into()).unwrap();
        socket.connect_timeout(&to.into(), PATIENCE).unwrap();
        let mut stream: TcpStream = socket.into();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes()).unwrap();
        let mut answer = String::new();
        let _ = stream.read_to_string(&mut answer);
        answer
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn on_the_network_only_the_chosen_vrchat_is_heard_and_messages_go_to_it() {
        // The phone at 127.0.0.1, its Quest at 127.0.0.2, another device at 127.0.0.3.
        let quest = device(2);
        let other = device(3);
        let quest_port = quest.local_addr().unwrap().port();
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let network = Network::Lan { ip: Ipv4Addr::LOCALHOST, vrchat: LanVrchat { ip: Some(Ipv4Addr::new(127, 0, 0, 2)), name: None, osc_port: quest_port } };
        let svc = OscService::start("Orbiters - N4N0 phone", &[], network, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        assert_eq!(svc.local_osc_addr().ip(), std::net::IpAddr::V4(Ipv4Addr::LOCALHOST));
        let message = |addr: &str| {
            rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: addr.into(), args: vec![OscType::Bool(true)] })).unwrap()
        };
        let to = ("127.0.0.1", svc.osc_port);
        other.send_to(&message("/avatar/parameters/FromElsewhere"), to).unwrap();
        quest.send_to(&message("/avatar/parameters/FromTheQuest"), to).unwrap();
        wait_for(&got, 1);
        std::thread::sleep(Duration::from_millis(100));
        let names: Vec<String> = got
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(e, _)| match e {
                OscEvent::Parameter { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(names, vec!["FromTheQuest"], "another device's datagram is dropped");
        // Messages go to the Quest's input port.
        svc.send("/avatar/parameters/Hoodie", vec![OscType::Bool(true)]).unwrap();
        let mut buf = [0u8; 512];
        let (n, from) = quest.recv_from(&mut buf).unwrap();
        assert_eq!(from.port(), svc.osc_port, "from the service's own socket");
        let (_, packet) = rosc::decoder::decode_udp(&buf[..n]).unwrap();
        assert!(matches!(packet, OscPacket::Message(m) if m.addr == "/avatar/parameters/Hoodie"));
        assert_eq!(svc.vrchat_target(), Some(SocketAddr::from(([127, 0, 0, 2], quest_port))));
        // Its OSCQuery answers the Quest, with the phone's address as where OSC goes, and nobody else.
        let query = SocketAddr::from((Ipv4Addr::LOCALHOST, svc.query_port));
        let answer = ask_from(Ipv4Addr::new(127, 0, 0, 2), query, "/?HOST_INFO");
        assert!(answer.contains("\"OSC_IP\":\"127.0.0.1\"") && answer.contains(&svc.osc_port.to_string()), "{answer}");
        assert!(ask_from(Ipv4Addr::new(127, 0, 0, 3), query, "/?HOST_INFO").is_empty(), "another device is not answered");
        // Stopping wakes the threads bound on the network address: it ends at once.
        let started = Instant::now();
        drop(svc);
        assert!(started.elapsed() < PATIENCE, "the threads were not woken by the stop: {:?}", started.elapsed());
    }

    #[cfg(not(target_vendor = "apple"))]
    #[test]
    fn on_the_network_nothing_is_heard_nor_sent_until_a_vrchat_is_chosen() {
        let quest = device(4);
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let network = Network::Lan { ip: Ipv4Addr::LOCALHOST, vrchat: LanVrchat { osc_port: VRCHAT_OSC_PORT, ..Default::default() } };
        let svc = OscService::start("Orbiters - N4N0 phone", &[], network, false, move |e, at| sink.lock().unwrap().push((e, at))).unwrap();
        assert_eq!(svc.vrchat_target(), None);
        let err = svc.send("/avatar/parameters/Hoodie", vec![OscType::Bool(true)]).unwrap_err();
        assert!(err.to_string().contains("not found on the network"), "{err}");
        let bytes = rosc::encoder::encode(&OscPacket::Message(OscMessage { addr: "/avatar/parameters/Early".into(), args: vec![OscType::Int(1)] })).unwrap();
        quest.send_to(&bytes, ("127.0.0.1", svc.osc_port)).unwrap();
        // Read and dropped before anything is chosen (a sleep here once ended before the service had read it: chosen in the
        // meantime, the Quest's early datagram was then rightly heard).
        wait_turned_away(&svc, 1);
        assert!(got.lock().unwrap().is_empty(), "no VRChat chosen: nothing is heard");
        // Chosen (entered, or among several): heard, and sent to.
        let quest_port = quest.local_addr().unwrap().port();
        svc.choose_vrchat(Ipv4Addr::new(127, 0, 0, 4), quest_port);
        quest.send_to(&bytes, ("127.0.0.1", svc.osc_port)).unwrap();
        wait_for(&got, 1);
        assert_eq!(got.lock().unwrap().len(), 1);
        svc.send_bundle(vec![("/avatar/parameters/A".into(), vec![OscType::Int(1)]), ("/avatar/parameters/B".into(), vec![OscType::Int(2)])]).unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = quest.recv_from(&mut buf).unwrap();
        assert!(matches!(rosc::decoder::decode_udp(&buf[..n]).unwrap().1, OscPacket::Bundle(b) if b.content.len() == 2));
        // On this machine (the desktop's), there is nothing to choose.
        let local = OscService::start("Orbiters - N4N0 test", &[], Network::Loopback { vrchat_port: 9 }, false, |_, _| {}).unwrap();
        local.choose_vrchat(Ipv4Addr::new(127, 0, 0, 4), 1);
        assert_eq!(local.vrchat_target(), Some(SocketAddr::from(([127, 0, 0, 1], 9))));
    }

    #[test]
    fn a_phone_s_answers_give_its_own_name_and_wifi_address() {
        let host = "orbiters---n4n0-50123.local";
        let a = answer("_osc._udp.local", "Orbiters---N4N0-50123", host, Ipv4Addr::new(192, 168, 1, 20), 50123, 120);
        assert_eq!(&a[..12], &[0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3]);
        // The A record last: the host's name, then its address.
        let mut tail = Vec::new();
        for label in host.split('.') {
            tail.push(label.len() as u8);
            tail.extend_from_slice(label.as_bytes());
        }
        tail.push(0);
        tail.extend_from_slice(&[0, 1, 0x80, 0x01, 0, 0, 0, 120, 0, 4, 192, 168, 1, 20]);
        assert!(a.ends_with(&tail));
        // The desktop's are as they were: at 127.0.0.1, under its own name.
        assert_eq!(loopback_answer("_osc._udp.local", "x", 1, 0), answer("_osc._udp.local", "x", HOST, Ipv4Addr::LOCALHOST, 1, 0));
        assert_eq!(host_info("Orbiters - N4N0", Ipv4Addr::new(192, 168, 1, 20), 50123)["OSC_IP"], "192.168.1.20");
    }

    #[test]
    fn a_vrchat_on_the_network_is_taken_by_its_address_or_its_name() {
        let (quest, phone_hotspot) = (Ipv4Addr::new(192, 168, 1, 30), Ipv4Addr::new(10, 0, 0, 5));
        // Discovery takes the first address of the local network it announces; an entered address only that one.
        assert_eq!(lan_vrchat_address(&[Ipv4Addr::new(8, 8, 8, 8), quest], 41000, None), Some(SocketAddr::from((quest, 41000))));
        assert_eq!(lan_vrchat_address(&[quest], 41000, Some(phone_hotspot)), None);
        assert_eq!(lan_vrchat_address(&[phone_hotspot, quest], 41000, Some(quest)), Some(SocketAddr::from((quest, 41000))));
        assert_eq!(lan_vrchat_address(&[Ipv4Addr::new(8, 8, 8, 8)], 41000, None), None, "beyond the local network");
        assert_eq!(lan_vrchat_address(&[Ipv4Addr::LOCALHOST], 41000, None), None, "the phone's own loopback is no Quest");
        // By name, with or without the service's domain.
        let full = "VRChat-Client-A1B2C3._oscjson._tcp.local.";
        assert!(named(full, None) && named(full, Some("VRChat-Client-A1B2C3")) && named(full, Some("vrchat-client-a1b2c3._oscjson._tcp.local.")));
        assert!(!named(full, Some("VRChat-Client-FFFFFF")));
        for (_, ip) in lan_addresses() {
            assert!(on_lan(ip) && !ip.is_loopback(), "{ip}");
        }
    }

    #[test]
    fn the_latest_values_forget_an_avatar_s_parameters_with_it_and_are_bounded() {
        let mut latest = Latest::default();
        latest.record("/avatar/parameters/Old".into(), vec![OscValue::Bool(true)], 5);
        latest.record("/usercamera/Mode".into(), vec![OscValue::Int(1)], 5);
        latest.record(AVATAR_CHANGE.into(), vec![OscValue::Text("avtr_x".into())], 6);
        assert!(!latest.contains_key("/avatar/parameters/Old"));
        assert_eq!(latest.first("/usercamera/Mode"), Some(OscValue::Int(1)));
        latest.record("/usercamera/Mode".into(), vec![OscValue::Int(2)], 7);
        assert_eq!(latest["/usercamera/Mode"], (vec![OscValue::Int(2)], 7));
        for i in 0..Latest::MOST + 5 {
            latest.record(format!("/avatar/parameters/P{i}"), vec![OscValue::Int(1)], 8);
        }
        assert_eq!(latest.len(), Latest::MOST);
    }

    #[test]
    fn discovery_port_bind_failure_retries_while_osc_receiver_stays_up() {
        const CHILD: &str = "ORBITERS_TEST_OSC_DISCOVERY_PORT";
        if std::env::var_os(CHILD).is_none() {
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "osc::tests::discovery_port_bind_failure_retries_while_osc_receiver_stays_up", "--nocapture"])
                .env(CHILD, "1")
                .env_remove("ORBITERS_NO_NETWORK_LISTENING")
                // Its discovery port and its peer are this test's own, on loopback.
                .env("ORBITERS_TEST_ON_NETWORK", "1")
                .env_remove("ORBITERS_VRCHAT_OSCQUERY_FILE")
                .output()
                .unwrap();
            assert!(
                run.status.success(),
                "{} {}",
                String::from_utf8_lossy(&run.stdout),
                String::from_utf8_lossy(&run.stderr)
            );
            return;
        }
        // A shared mDNS socket coexists with another shared socket, while an exclusive holder blocks it.
        let shared = shared_discovery_socket((Ipv4Addr::LOCALHOST, 0).into(), None).unwrap();
        let shared_addr = shared.local_addr().unwrap().as_socket().unwrap();
        assert!(shared_discovery_socket(shared_addr, None).is_ok(), "shared discovery sockets must coexist");
        drop(shared);

        let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let peer_addr = peer.local_addr().unwrap();
        let busy = test_hold_discovery_port();
        let busy_addr = busy.local_addr().unwrap();
        assert!(shared_discovery_socket(busy_addr, None).is_err(), "exclusive hold must refuse shared discovery bind");

        test_discovery_peer(peer_addr, busy_addr);
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = got.clone();
        let mut svc = OscService::start(
            "Orbiters - N4N0 test",
            &["OrbitersRecord".into()],
            Network::Loopback { vrchat_port: peer_addr.port() },
            true,
            move |e, at| sink.lock().unwrap().push((e, at)),
        )
        .unwrap();
        let (osc_port, query_port) = (svc.osc_port, svc.query_port);

        // While the discovery port is held: listening stays up, browser & announcements stay off, retries do not claim advertising.
        assert!(svc.listening() && !svc.browsing() && !svc.advertising());
        svc.keep_discovery();
        assert!(svc.listening() && !svc.browsing() && !svc.advertising());
        peer.set_read_timeout(Some(Duration::from_millis(450))).unwrap();
        let mut buf = [0u8; 2048];
        assert!(peer.recv(&mut buf).is_err(), "no announcement can leave while discovery port is refused");
        assert!(svc.listening() && !svc.browsing() && !svc.advertising());

        // The OSC receiver keeps working throughout the discovery outage.
        let packet = OscPacket::Message(OscMessage { addr: "/avatar/parameters/OrbitersRecord".into(), args: vec![OscType::Bool(true)] });
        peer.send_to(&rosc::encoder::encode(&packet).unwrap(), (Ipv4Addr::LOCALHOST, osc_port)).unwrap();
        wait_for(&got, 1);
        assert_eq!(got.lock().unwrap()[0].0, OscEvent::Parameter { name: "OrbitersRecord".into(), value: OscValue::Bool(true) });

        // Once the discovery port is released, keep_discovery recovers browser + announcements on the same OSC/OSCQuery ports.
        drop(busy);
        svc.keep_discovery();
        assert_eq!((svc.osc_port, svc.query_port), (osc_port, query_port));
        assert!(svc.listening() && svc.browsing());
        peer.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        for (record, port) in [("_oscjson", query_port), ("_osc", osc_port)] {
            let n = peer.recv(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).contains(record));
            assert!(buf[..n].windows(2).any(|p| p == port.to_be_bytes()));
        }
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && !svc.advertising() {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(svc.advertising());
        assert_eq!((svc.osc_port, svc.query_port), (osc_port, query_port));
        drop(svc);
        TEST_PEER.set(None);
        TEST_BROWSE.set(None);
    }
}
