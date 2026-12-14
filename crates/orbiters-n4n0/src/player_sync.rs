//! The hand player's broadcasts on Orbiters' sync service (`/n4n0/players`, the server's
//! `backend/src/services/n4n0/players/README.md`): the owner creates one for the instance it is in and says on its socket what
//! plays; viewers in the same instance list them, join one's socket and follow its state.
//!
//! - The credential goes in `Authorization` only, never in an address (the service refuses `?t=`).
//! - The instance is the SHA-256 hex of `<world>:<instance>`, as for dropped cards.
//! - Nothing is sent on a socket before its `hello`; a `ping` goes at least every 10 s (45 s of silence closes it). The clock's
//!   offset comes from the ping with the smallest round trip: eight at join, then one every [`PING_EVERY`].
//! - An owner whose socket drops opens it again for up to [`OWNER_GRACE`] (the service keeps the broadcast 60 s); a 4404 (the
//!   service restarted, or the broadcast ended) says it is gone: the owner creates a new one (new code and tag).

use orbiters_core::account::Api;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(15);
/// How often a socket pings once the clock is known.
pub const PING_EVERY: Duration = Duration::from_secs(8);
/// How long an owner keeps opening its dropped socket again before the broadcast counts as gone.
pub const OWNER_GRACE: Duration = Duration::from_secs(50);
/// Pings at join, a little apart, for the clock.
const JOIN_PINGS: u32 = 8;

/// A broadcast as the service created it (`POST /n4n0/players`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Created {
    pub id: String,
    pub code: String,
    pub tag: u8,
    /// The join address in upper case, for the QR: `HTTPS://ORBITERS.CC/P/XXXXXXXX`.
    pub qr: String,
}

/// One of the instance's broadcasts (`GET /n4n0/players?instance=`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Listed {
    pub id: String,
    pub code: String,
    pub tag: u8,
    #[serde(default)]
    pub by: Option<String>,
    pub video: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub playing: bool,
    #[serde(default)]
    pub mode: Option<String>,
}

/// What plays, as the owner says it and viewers get it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlayState {
    #[serde(default)]
    pub seq: u64,
    pub video: String,
    #[serde(default)]
    pub title: String,
    pub pos_s: f64,
    #[serde(default = "one")]
    pub rate: f64,
    pub playing: bool,
    #[serde(default)]
    pub ad: bool,
    #[serde(default)]
    pub live: bool,
    /// `mine` (mode B) or `world` (mode A).
    #[serde(default = "mine")]
    pub mode: String,
    #[serde(default)]
    pub size_m: Option<f32>,
    /// When `pos_s` was true, in the service's clock (ms).
    #[serde(default)]
    pub at_ms: i64,
}

fn one() -> f64 {
    1.0
}

fn mine() -> String {
    "mine".into()
}

impl PlayState {
    /// Where the video is at `server_ms`, as a viewer reckons it (the README's rule).
    pub fn position_at(&self, server_ms: i64) -> f64 {
        if self.playing && !self.ad {
            (self.pos_s + self.rate * (server_ms - self.at_ms) as f64 / 1000.0).max(0.0)
        } else {
            self.pos_s
        }
    }
}

/// A message the service sent on a socket.
#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    Hello { tag: u8, server_ms: i64, state: Option<PlayState>, viewers: Option<u32>, owner_here: bool },
    Pong { c: Option<i64>, server_ms: i64 },
    State(PlayState),
    Owner { here: bool },
    Viewers(u32),
    Ack { seq: u64 },
    Ended(String),
    Error(String),
}

/// Reads one message (`None`: not one of the service's).
pub fn read(text: &str) -> Option<Heard> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let int = |k: &str| v.get(k).and_then(serde_json::Value::as_i64);
    Some(match v.get("type")?.as_str()? {
        "hello" => Heard::Hello {
            tag: int("tag").and_then(|t| u8::try_from(t).ok())?,
            server_ms: int("s")?,
            state: v.get("state").and_then(|s| serde_json::from_value(s.clone()).ok()),
            viewers: int("viewers").and_then(|n| u32::try_from(n).ok()),
            owner_here: v.get("owner_here").and_then(serde_json::Value::as_bool).unwrap_or(true),
        },
        "pong" => Heard::Pong { c: int("c"), server_ms: int("s")? },
        "state" => Heard::State(serde_json::from_value(v.clone()).ok()?),
        "owner" => Heard::Owner { here: v.get("here")?.as_bool()? },
        "viewers" => Heard::Viewers(u32::try_from(int("count")?).ok()?),
        "ack" => Heard::Ack { seq: u64::try_from(int("seq")?).ok()? },
        "ended" => Heard::Ended(v.get("reason").and_then(|r| r.as_str()).unwrap_or_default().to_string()),
        "error" => Heard::Error(v.get("code").and_then(|r| r.as_str()).unwrap_or_default().to_string()),
        _ => return None,
    })
}

/// The service's clock from this computer's: the offset of the ping with the smallest round trip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    best_rtt: Option<i64>,
    offset_ms: i64,
}

impl Clock {
    /// A pong for a ping sent at `sent` (this computer's ms) and read at `now`.
    pub fn pong(&mut self, sent: i64, server_ms: i64, now: i64) {
        let rtt = (now - sent).max(0);
        if self.best_rtt.is_none_or(|best| rtt <= best) {
            self.best_rtt = Some(rtt);
            self.offset_ms = server_ms - (sent + now) / 2;
        }
    }

    /// A first guess from `hello`'s `s` before any pong.
    pub fn guess(&mut self, server_ms: i64, now: i64) {
        if self.best_rtt.is_none() {
            self.offset_ms = server_ms - now;
        }
    }

    pub fn known(&self) -> bool {
        self.best_rtt.is_some()
    }

    pub fn server_ms(&self, local_ms: i64) -> i64 {
        local_ms + self.offset_ms
    }

    pub fn round_trip_ms(&self) -> Option<i64> {
        self.best_rtt
    }

    /// The service's clock minus this computer's (ms), once a pong set it.
    pub fn offset_ms(&self) -> Option<i64> {
        self.best_rtt.map(|_| self.offset_ms)
    }
}

/// This computer's clock in ms.
pub fn local_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}") // i18n: not shown (a header value)
}

/// Creates the member's broadcast in `instance` (the member's previous one ends).
pub fn create(api: &Api, token: &str, instance: &str, state: &PlayState) -> anyhow::Result<Created> {
    let response = api
        .agent()
        .post(&api.url("n4n0/players"))
        .config()
        .timeout_global(Some(TIMEOUT))
        .build()
        .header("Authorization", &bearer(token))
        .send_json(serde_json::json!({ "instance": instance, "video": state.video, "title": state.title, "pos_s": state.pos_s, "rate": state.rate, "playing": state.playing }))?;
    Api::json(response).map_err(|e| anyhow::anyhow!("{e}"))
}

/// Ends the broadcast `id` (its owner only). Best effort: a broadcast already gone is fine.
pub fn end(api: &Api, token: &str, id: &str) {
    let _ = api.agent().delete(&api.url(&format!("n4n0/players/{id}"))).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &bearer(token)).call();
}

/// The instance's broadcasts.
pub fn list(api: &Api, token: &str, instance: &str) -> anyhow::Result<Vec<Listed>> {
    let response = api.agent().get(&api.url(&format!("n4n0/players?instance={instance}"))).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &bearer(token)).call()?;
    Api::json(response).map_err(|e| anyhow::anyhow!("{e}"))
}

/// The broadcast a QR's code names, when it is in `instance`.
pub fn by_code(api: &Api, token: &str, code: &str, instance: &str) -> anyhow::Result<Option<Listed>> {
    let code: String = code.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let response = api.agent().get(&api.url(&format!("n4n0/players/by-code/{code}?instance={instance}"))).config().timeout_global(Some(TIMEOUT)).build().header("Authorization", &bearer(token)).call()?;
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    Api::json(response).map(Some).map_err(|e| anyhow::anyhow!("{e}"))
}

/// The socket's address for broadcast `id`, from the API's (`https` → `wss`; `http` to this computer → `ws`).
pub fn live_url(api: &Api, id: &str, owner: bool, instance: Option<&str>) -> String {
    let mut url = api.url(&format!("n4n0/players/{id}/live?role={}", if owner { "owner" } else { "viewer" }));
    if let Some(instance) = instance {
        url.push_str(&format!("&instance={instance}"));
    }
    if let Some(rest) = url.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = url.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        url
    }
}

/// What the owner's socket thread was told.
enum ToOwner {
    /// A state, and when (this computer's ms) its position was true.
    State(PlayState, i64),
    End,
}

/// How an owner's broadcast stands, for the menus.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnerNow {
    pub connected: bool,
    pub viewers: u32,
    /// The broadcast is over on the service's side (restarted, expired, replaced): create a new one to go on.
    pub gone: Option<String>,
}

/// The owner's socket, on a thread of its own: states go out as they come (the latest when several wait), pings keep it
/// alive and the clock known, a dropped socket is opened again.
pub struct OwnerLink {
    tx: mpsc::Sender<ToOwner>,
    now: Arc<Mutex<OwnerNow>>,
    viewers: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
}

impl OwnerLink {
    /// Opens broadcast `id`'s owner socket at `url` with `token`; `changed` is called whenever [`OwnerLink::now`] changes.
    #[cfg(not(target_os = "android"))]
    pub fn start(url: String, token: String, user_agent: String, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (tx, rx) = mpsc::channel();
        let now = Arc::new(Mutex::new(OwnerNow::default()));
        let viewers = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, v, s) = (now.clone(), viewers.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("hand player owner".into()).spawn(move || owner_loop(&url, &token, &user_agent, &rx, &n, &v, &s, &*changed)); // i18n: not shown (thread name)
        Self { tx, now, viewers, stop }
    }

    /// What plays now (sent at once, `seq` given here): its position is taken as true now.
    pub fn state(&self, state: PlayState) {
        let _ = self.tx.send(ToOwner::State(state, local_ms()));
    }

    pub fn now(&self) -> OwnerNow {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }

    pub fn viewers(&self) -> u32 {
        self.viewers.load(Ordering::Relaxed)
    }

    /// Ends the broadcast (`end` on the socket) and the thread.
    pub fn end(&self) {
        let _ = self.tx.send(ToOwner::End);
        self.stop.store(true, Ordering::Release);
    }
}

impl Drop for OwnerLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[cfg(not(target_os = "android"))]
#[allow(clippy::too_many_arguments)]
fn owner_loop(url: &str, token: &str, ua: &str, rx: &mpsc::Receiver<ToOwner>, now: &Mutex<OwnerNow>, viewers: &AtomicU32, stop: &AtomicBool, changed: &(dyn Fn() + Send + Sync)) {
    let auth = bearer(token);
    let mut latest: Option<(PlayState, i64)> = None;
    let mut seq = 0u64;
    let mut dropped_at: Option<Instant> = None;
    let set = |f: &dyn Fn(&mut OwnerNow)| {
        if let Ok(mut n) = now.lock() {
            let before = n.clone();
            f(&mut n);
            if *n != before {
                drop(n);
                changed();
            }
        }
    };
    while !stop.load(Ordering::Acquire) {
        let Ok(mut c) = orbiters_core::pipeline::open_url(url, ua, &[("Authorization", &auth)], Duration::from_millis(30)) else { // i18n: not shown (a header name)
            // Not reachable now: again in a moment, for the grace the service gives.
            let since = *dropped_at.get_or_insert_with(Instant::now);
            if since.elapsed() > OWNER_GRACE {
                set(&|n| n.gone = Some("unreachable".into()));
                return;
            }
            pause(stop, Duration::from_secs(2));
            continue;
        };
        let mut clock = Clock::default();
        let mut hello = false;
        let mut pings_sent = 0u32;
        let mut last_ping = Instant::now() - PING_EVERY;
        let mut sent_at: Vec<i64> = Vec::new();
        let mut first_after_connect = true;
        let closed = loop {
            if stop.load(Ordering::Acquire) {
                break None;
            }
            // What the player said since: the newest state, or the end.
            let mut end = false;
            while let Ok(m) = rx.try_recv() {
                match m {
                    ToOwner::State(s, at) => latest = Some((s, at)),
                    ToOwner::End => end = true,
                }
            }
            if end {
                let _ = c.send_text(r#"{"type":"end"}"#);
                c.close();
                return;
            }
            if hello {
                let ping_due = if pings_sent < JOIN_PINGS { last_ping.elapsed() >= Duration::from_millis(250) } else { last_ping.elapsed() >= PING_EVERY };
                if ping_due {
                    let at = local_ms();
                    sent_at.push(at);
                    if sent_at.len() > 16 {
                        sent_at.remove(0);
                    }
                    if c.send_text(&format!(r#"{{"type":"ping","c":{at}}}"#)).is_err() {
                        break c.closed_with();
                    }
                    pings_sent += 1;
                    last_ping = Instant::now();
                }
                if let Some((mut s, at)) = latest.take() {
                    seq = if first_after_connect { seq.max(1) } else { seq + 1 };
                    first_after_connect = false;
                    s.seq = seq;
                    let (s_sent, at) = stamped(s, at, local_ms());
                    s = s_sent;
                    s.at_ms = clock.server_ms(at);
                    let mut v = serde_json::to_value(&s).unwrap_or_default();
                    v["type"] = "state".into();
                    if c.send_text(&v.to_string()).is_err() {
                        latest = Some((s, at));
                        break c.closed_with();
                    }
                }
            }
            match c.next_message() {
                Ok(Some(text)) => match read(&text) {
                    Some(Heard::Hello { server_ms, viewers: count, .. }) => {
                        hello = true;
                        dropped_at = None;
                        clock.guess(server_ms, local_ms());
                        viewers.store(count.unwrap_or(0), Ordering::Relaxed);
                        set(&|n| {
                            n.connected = true;
                            n.viewers = count.unwrap_or(0);
                        });
                    }
                    Some(Heard::Pong { c: Some(sent), server_ms }) if sent_at.contains(&sent) => clock.pong(sent, server_ms, local_ms()),
                    Some(Heard::Viewers(count)) => {
                        viewers.store(count, Ordering::Relaxed);
                        set(&|n| n.viewers = count);
                    }
                    Some(Heard::Ended(reason)) => {
                        set(&|n| {
                            n.connected = false;
                            n.gone = Some(reason.clone());
                        });
                        return;
                    }
                    Some(Heard::Error(code)) => eprintln!("[hand player] the sync service said {code}"), // i18n: not shown (log)
                    _ => {}
                },
                Ok(None) => {}
                Err(_) => break c.closed_with(),
            }
        };
        set(&|n| n.connected = false);
        if stop.load(Ordering::Acquire) {
            let _ = c.send_text(r#"{"type":"end"}"#);
            return;
        }
        match closed {
            // Unknown or ended (a restart of the service), replaced by another socket of this owner, not the owner: gone.
            Some(4404 | 4409 | 4403 | 4401) => {
                set(&|n| n.gone = Some(format!("closed {}", closed.unwrap_or_default()))); // i18n: not shown (diagnostics)
                return;
            }
            _ => {
                dropped_at.get_or_insert_with(Instant::now);
                pause(stop, Duration::from_millis(500));
            }
        }
    }
}

/// How a followed broadcast stands, for the overlay.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewerNow {
    pub connected: bool,
    /// What plays, as the owner said it last.
    pub state: Option<PlayState>,
    /// The owner's socket is open (it may drop for a moment: the broadcast waits for it).
    pub owner_here: bool,
    /// The service's clock minus this computer's (ms), once known.
    pub offset_ms: Option<i64>,
    /// The broadcast is over (ended, expired, the service restarted): nothing more comes.
    pub gone: Option<String>,
}

/// A viewer's socket on a broadcast, on a thread of its own: the owner's states come in, pings keep it alive and the clock
/// known, a dropped socket is opened again (for a while).
pub struct ViewerLink {
    now: Arc<Mutex<ViewerNow>>,
    stop: Arc<AtomicBool>,
}

/// How long a viewer keeps opening its dropped socket again.
pub const VIEWER_GRACE: Duration = Duration::from_secs(30);

impl ViewerLink {
    /// Joins broadcast `url` (a viewer's [`live_url`]) with `token`; `changed` is called whenever [`ViewerLink::now`] changes.
    #[cfg(not(target_os = "android"))]
    pub fn start(url: String, token: String, user_agent: String, changed: Arc<dyn Fn() + Send + Sync>) -> Self {
        let now = Arc::new(Mutex::new(ViewerNow::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (n, s) = (now.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("hand player viewer".into()).spawn(move || viewer_loop(&url, &token, &user_agent, &n, &s, &*changed)); // i18n: not shown (thread name)
        Self { now, stop }
    }

    pub fn now(&self) -> ViewerNow {
        self.now.lock().map(|n| n.clone()).unwrap_or_default()
    }
}

impl Drop for ViewerLink {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// What a viewer makes of one message.
fn viewer_heard(now: &mut ViewerNow, heard: Heard) {
    match heard {
        Heard::Hello { state, owner_here, .. } => {
            now.connected = true;
            now.owner_here = owner_here;
            if state.is_some() {
                now.state = state;
            }
        }
        // An older state arriving late (a reconnect) never undoes a newer one.
        Heard::State(s) => {
            if now.state.as_ref().is_none_or(|was| s.seq >= was.seq || s.video != was.video) {
                now.state = Some(s);
            }
        }
        Heard::Owner { here } => now.owner_here = here,
        Heard::Ended(reason) => {
            now.connected = false;
            now.gone = Some(if reason.is_empty() { "ended".into() } else { reason }); // i18n: not shown (diagnostics)
        }
        _ => {}
    }
}

#[cfg(not(target_os = "android"))]
fn viewer_loop(url: &str, token: &str, ua: &str, now: &Mutex<ViewerNow>, stop: &AtomicBool, changed: &(dyn Fn() + Send + Sync)) {
    let auth = bearer(token);
    let mut dropped_at: Option<Instant> = None;
    let set = |f: &mut dyn FnMut(&mut ViewerNow)| {
        if let Ok(mut n) = now.lock() {
            let before = n.clone();
            f(&mut n);
            if *n != before {
                drop(n);
                changed();
            }
        }
    };
    while !stop.load(Ordering::Acquire) {
        let Ok(mut c) = orbiters_core::pipeline::open_url(url, ua, &[("Authorization", &auth)], Duration::from_millis(100)) else { // i18n: not shown (a header name)
            let since = *dropped_at.get_or_insert_with(Instant::now);
            if since.elapsed() > VIEWER_GRACE {
                set(&mut |n| n.gone = Some("unreachable".into())); // i18n: not shown (diagnostics)
                return;
            }
            pause(stop, Duration::from_secs(2));
            continue;
        };
        let mut clock = Clock::default();
        let mut hello = false;
        let mut pings_sent = 0u32;
        let mut last_ping = Instant::now() - PING_EVERY;
        let mut sent_at: Vec<i64> = Vec::new();
        let closed = loop {
            if stop.load(Ordering::Acquire) {
                break None;
            }
            if hello {
                let ping_due = if pings_sent < JOIN_PINGS { last_ping.elapsed() >= Duration::from_millis(250) } else { last_ping.elapsed() >= PING_EVERY };
                if ping_due {
                    let at = local_ms();
                    sent_at.push(at);
                    if sent_at.len() > 16 {
                        sent_at.remove(0);
                    }
                    if c.send_text(&format!(r#"{{"type":"ping","c":{at}}}"#)).is_err() {
                        break c.closed_with();
                    }
                    pings_sent += 1;
                    last_ping = Instant::now();
                }
            }
            match c.next_message() {
                Ok(Some(text)) => match read(&text) {
                    Some(Heard::Pong { c: Some(sent), server_ms }) if sent_at.contains(&sent) => {
                        clock.pong(sent, server_ms, local_ms());
                        let offset = clock.offset_ms();
                        set(&mut |n| n.offset_ms = offset);
                    }
                    Some(Heard::Error(code)) => eprintln!("[hand player] the sync service said {code}"), // i18n: not shown (log)
                    Some(heard) => {
                        let ended = matches!(heard, Heard::Ended(_));
                        if let Heard::Hello { server_ms, .. } = &heard {
                            hello = true;
                            dropped_at = None;
                            clock.guess(*server_ms, local_ms());
                        }
                        set(&mut |n| viewer_heard(n, heard.clone()));
                        if ended {
                            return;
                        }
                    }
                    None => {}
                },
                Ok(None) => {}
                Err(_) => break c.closed_with(),
            }
        };
        set(&mut |n| n.connected = false);
        if stop.load(Ordering::Acquire) {
            c.close();
            return;
        }
        match closed {
            // Unknown or ended, refused: gone.
            Some(4404 | 4409 | 4403 | 4401) => {
                set(&mut |n| n.gone = Some(format!("closed {}", closed.unwrap_or_default()))); // i18n: not shown (diagnostics)
                return;
            }
            _ => {
                dropped_at.get_or_insert_with(Instant::now);
                pause(stop, Duration::from_millis(500));
            }
        }
    }
}

/// How old a state's moment may be when it goes out; older (it waited for a socket), its position is carried to now.
const STAMP_KEPT_MS: i64 = 1000;

/// State `s`, true at `at` (this computer's ms), as it goes out at `now`: with its own moment, or carried to now when that is
/// older than [`STAMP_KEPT_MS`] (the service takes no moment far in the past).
fn stamped(mut s: PlayState, at: i64, now: i64) -> (PlayState, i64) {
    if now - at <= STAMP_KEPT_MS {
        return (s, at);
    }
    if s.playing && !s.ad {
        s.pos_s += s.rate * (now - at) as f64 / 1000.0;
    }
    (s, now)
}

fn pause(stop: &AtomicBool, d: Duration) {
    let until = Instant::now() + d;
    while Instant::now() < until && !stop.load(Ordering::Acquire) {
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_s_messages_are_read() {
        let hello = r#"{"type":"hello","role":"owner","id":"p_x","tag":42,"s":1000,"state":{"seq":0,"video":"aqz-KE-bpKQ","title":"Big Buck Bunny","pos_s":0,"rate":1,"playing":true,"ad":false,"live":false,"mode":"mine","size_m":null,"at_ms":990},"owner_here":true,"expires_at":0,"viewers":2,"code":"ABCDEFGH"}"#;
        let Some(Heard::Hello { tag, server_ms, state, viewers, owner_here }) = read(hello) else { panic!("hello") };
        assert_eq!((tag, server_ms, viewers, owner_here), (42, 1000, Some(2), true));
        assert_eq!(state.unwrap().video, "aqz-KE-bpKQ");
        assert_eq!(read(r#"{"type":"viewers","count":3}"#), Some(Heard::Viewers(3)));
        assert_eq!(read(r#"{"type":"pong","c":5,"s":9}"#), Some(Heard::Pong { c: Some(5), server_ms: 9 }));
        assert_eq!(read(r#"{"type":"ended","reason":"owner_gone"}"#), Some(Heard::Ended("owner_gone".into())));
        assert_eq!(read(r#"{"type":"owner","here":false}"#), Some(Heard::Owner { here: false }));
        assert_eq!(read(r#"{"type":"nope"}"#), None);
        assert_eq!(read("not json"), None);
    }

    /// The desktop's own sockets against a running sync service: `PLAYER_LIVE_API` (e.g. `http://127.0.0.1:4100`) and two
    /// members' desktop credentials in `PLAYER_LIVE_TOKENS` (comma separated). An owner and a viewer, as two apps would,
    /// meet in one instance; the viewer follows a play, a pause, a seek and a new video, then the end. Prints the times.
    #[test]
    #[ignore = "needs a running sync service and two members"]
    #[cfg(not(target_os = "android"))]
    fn live_owner_and_viewer_meet() {
        let (Ok(base), Ok(tokens)) = (std::env::var("PLAYER_LIVE_API"), std::env::var("PLAYER_LIVE_TOKENS")) else {
            panic!("PLAYER_LIVE_API and PLAYER_LIVE_TOKENS");
        };
        let tokens: Vec<String> = tokens.split(',').map(|t| t.trim().to_string()).collect();
        let (a, b) = (&tokens[0], &tokens[1]);
        // Both credentials were issued by that server (as a sign-in there records them).
        for t in &tokens {
            orbiters_core::origin::issued(t, &base);
        }
        let api = Api::at(&base);
        let instance = format!("{:016x}", local_ms()).repeat(4);
        let ua = || "Orbiters-N4N0/live-test".to_string();
        let state = |video: &str, pos_s: f64, playing: bool| PlayState { seq: 0, video: video.into(), title: "Live test".into(), pos_s, rate: 1.0, playing, ad: false, live: false, mode: "mine".into(), size_m: Some(0.6), at_ms: 0 };
        let wait = |what: &str, until: &dyn Fn() -> bool| {
            let start = Instant::now();
            while !until() {
                assert!(start.elapsed() < Duration::from_secs(10), "{what}: not within 10 s");
                std::thread::sleep(Duration::from_millis(5));
            }
            let ms = start.elapsed().as_millis();
            println!("LIVE {what}: {ms} ms");
        };
        let first = state("aqz-KE-bpKQ", 10.0, true);
        let created = create(&api, a, &instance, &first).expect("the broadcast is created");
        println!("LIVE created {} tag {} code {}", created.id, created.tag, created.code);
        let owner = OwnerLink::start(live_url(&api, &created.id, true, None), a.clone(), ua(), Arc::new(|| {}));
        owner.state(first.clone());
        let sent = Instant::now();
        wait("owner connected", &|| owner.now().connected);
        let listed = list(&api, b, &instance).expect("the instance is listed");
        assert!(listed.iter().any(|l| l.id == created.id && l.tag == created.tag), "{listed:?}");
        let by_code = by_code(&api, b, &created.code, &instance).expect("by code");
        assert_eq!(by_code.map(|l| l.id), Some(created.id.clone()));
        let viewer = ViewerLink::start(live_url(&api, &created.id, false, Some(&instance)), b.clone(), ua(), Arc::new(|| {}));
        wait("viewer has the state and the clock", &|| viewer.now().state.is_some() && viewer.now().offset_ms.is_some());
        wait("owner counts the viewer", &|| owner.viewers() == 1);
        // Where the viewer reckons the video, against where it truly is (both apps on this computer's clock).
        let off = |truth: f64| {
            let now = viewer.now();
            let at = now.state.as_ref().unwrap().position_at(local_ms() + now.offset_ms.unwrap());
            (at - truth).abs()
        };
        let e = off(10.0 + sent.elapsed().as_secs_f64());
        println!("LIVE playing: off by {:.0} ms", e * 1000.0);
        assert!(e < 0.1);
        // Paused at 20 s.
        owner.state(state("aqz-KE-bpKQ", 20.0, false));
        wait("pause reached the viewer", &|| viewer.now().state.is_some_and(|s| !s.playing));
        assert!(off(20.0) < 0.001);
        // A seek to 42 s, playing.
        owner.state(state("aqz-KE-bpKQ", 42.0, true));
        let sent = Instant::now();
        wait("seek reached the viewer", &|| viewer.now().state.is_some_and(|s| s.playing && s.pos_s == 42.0));
        std::thread::sleep(Duration::from_millis(700));
        let e = off(42.0 + sent.elapsed().as_secs_f64());
        println!("LIVE after the seek: off by {:.0} ms", e * 1000.0);
        assert!(e < 0.1);
        // Another video.
        owner.state(state("YE7VzlLtp-4", 0.0, true));
        wait("new video reached the viewer", &|| viewer.now().state.is_some_and(|s| s.video == "YE7VzlLtp-4"));
        // The end.
        owner.end();
        wait("viewer told of the end", &|| viewer.now().gone.is_some());
        end(&api, a, &created.id);
    }

    #[test]
    fn a_viewer_keeps_the_newest_state_and_hears_the_end() {
        let state = |seq: u64, video: &str, pos_s: f64| PlayState { seq, video: video.into(), title: String::new(), pos_s, rate: 1.0, playing: true, ad: false, live: false, mode: "mine".into(), size_m: None, at_ms: 0 };
        let mut now = ViewerNow::default();
        viewer_heard(&mut now, Heard::Hello { tag: 3, server_ms: 0, state: Some(state(4, "a", 10.0)), viewers: None, owner_here: true });
        assert!(now.connected && now.owner_here);
        viewer_heard(&mut now, Heard::State(state(5, "a", 20.0)));
        viewer_heard(&mut now, Heard::State(state(3, "a", 5.0)));
        assert_eq!(now.state.as_ref().map(|s| s.pos_s), Some(20.0), "a late older state is dropped");
        viewer_heard(&mut now, Heard::State(state(1, "b", 0.0)));
        assert_eq!(now.state.as_ref().map(|s| s.video.as_str()), Some("b"), "a new video is taken whatever its number (a new broadcast socket)");
        viewer_heard(&mut now, Heard::Owner { here: false });
        assert!(!now.owner_here);
        viewer_heard(&mut now, Heard::Ended(String::new()));
        assert_eq!((now.connected, now.gone.as_deref()), (false, Some("ended")));
    }

    #[test]
    fn a_state_goes_out_with_the_moment_it_was_true() {
        let s = PlayState { seq: 0, video: "v".into(), title: String::new(), pos_s: 10.0, rate: 1.0, playing: true, ad: false, live: false, mode: "mine".into(), size_m: None, at_ms: 0 };
        // Out 80 ms later: its own moment, its own position.
        let (out, at) = stamped(s.clone(), 1_000, 1_080);
        assert_eq!((out.pos_s, at), (10.0, 1_000));
        // Held 5 s by a dropped socket: carried to now.
        let (out, at) = stamped(s.clone(), 1_000, 6_000);
        assert_eq!((out.pos_s, at), (15.0, 6_000));
        // Paused: the same picture, whenever.
        let paused = PlayState { playing: false, ..s };
        assert_eq!(stamped(paused, 1_000, 6_000).0.pos_s, 10.0);
    }

    #[test]
    fn the_clock_offset_is_known_once_a_pong_came() {
        let mut clock = Clock::default();
        clock.guess(5_000, 1_000);
        assert_eq!(clock.offset_ms(), None);
        clock.pong(1_000, 5_050, 1_100);
        assert_eq!(clock.offset_ms(), Some(5_050 - 1_050));
    }

    #[test]
    fn a_viewer_reckons_the_position_as_the_service_says() {
        let s = PlayState { seq: 1, video: "v".into(), title: String::new(), pos_s: 10.0, rate: 1.0, playing: true, ad: false, live: false, mode: "mine".into(), size_m: None, at_ms: 1_000 };
        assert!((s.position_at(3_500) - 12.5).abs() < 1e-9);
        assert_eq!(PlayState { playing: false, ..s.clone() }.position_at(3_500), 10.0);
        assert_eq!(PlayState { ad: true, ..s.clone() }.position_at(3_500), 10.0);
        assert!((PlayState { rate: 1.05, ..s }.position_at(3_000) - 12.1).abs() < 1e-9);
    }

    #[test]
    fn the_clock_keeps_the_ping_with_the_smallest_round_trip() {
        let mut c = Clock::default();
        c.guess(10_000, 9_000);
        assert_eq!(c.server_ms(9_000), 10_000);
        c.pong(1_000, 2_100, 1_200); // 200 ms round trip, offset 1000
        c.pong(2_000, 3_050, 2_040); // 40 ms, offset 1030
        c.pong(3_000, 9_999, 3_500); // 500 ms: ignored
        assert_eq!(c.round_trip_ms(), Some(40));
        assert_eq!(c.server_ms(0), 1_030);
    }

    #[test]
    fn the_socket_s_address_follows_the_api_s() {
        let api = Api::at("https://api.orbiters.cc/");
        assert_eq!(live_url(&api, "p_1", true, None), "wss://api.orbiters.cc/n4n0/players/p_1/live?role=owner");
        let dev = Api::at("http://127.0.0.1:4100/");
        assert_eq!(live_url(&dev, "p_1", false, Some("ab")), "ws://127.0.0.1:4100/n4n0/players/p_1/live?role=viewer&instance=ab");
    }
}
