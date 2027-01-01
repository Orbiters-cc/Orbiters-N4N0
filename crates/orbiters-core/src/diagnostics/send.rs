//! The service's side of the diagnostics reports: one thread ("diagnostics-send") takes the reports waiting on disk
//! ([`super::spool`]) one at a time and posts each to `POST {api}/bugs`, as the contract the Unity tools and the server share
//! says (`tool: "N4N0"`).
//!
//! - **Consent**: read once a turn from the shared state the service writes when the setting is applied, and read again right
//!   before each request (the anonymous retry included): a "Turn off" between the two sends nothing. Off or not told yet,
//!   nothing goes; a report of another generation is dropped.
//! - **Where**: a report goes to the environment it was collected in, never another; with the credential of the account signed
//!   in there only when it is the very account the report was collected for ([`super::account_key`]), anonymously otherwise. A
//!   server under test (`ORBITERS_DIAGNOSTICS_API`) never gets a credential.
//! - **Folded**: the same problem once an hour, also across a restart (`reports-sent.json`: digests and times, deleted when
//!   reporting is turned off; a time in the future, the clock set back, is forgotten).
//! - **A run sends at most [`RUN_MAX`]**, the last [`ERRORS_RESERVED`] of them errors only.
//! - **Paced**: one every [`SPACING`]. Not reached (or 408, 429): the whole sender waits, 30 s then twice as long each time up to
//!   30 minutes, or what `Retry-After` says if longer. A 5xx holds only that report: tried again later ([`backoff`]) while the
//!   others go, dropped after [`ATTEMPTS`] tries. Another 4xx drops it.
//! - **Crash records** of panicking threads are masked and queued here.
//! - Nothing here writes to the app's log: a failure to report never makes a report.

use super::mask::Masker;
use super::{signature_key, spool, Crash, Kind, Mode, Severity, TrailLine, Waiting, REPEAT_SECONDS, TOOL};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const RUN_MAX: u32 = 200;
pub const ERRORS_RESERVED: u32 = 50;
pub const SPACING: Duration = Duration::from_secs(2);
pub const FIRST_BACKOFF: Duration = Duration::from_secs(30);
pub const LONGEST_BACKOFF: Duration = Duration::from_secs(30 * 60);
/// A report answered 5xx this many times is dropped.
pub const ATTEMPTS: u32 = 5;
const SIGNATURES_MAX: usize = 256;

/// What a request got: its status (none: not reached) and the `Retry-After` it said, in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: Option<u16>,
    pub retry_after: Option<u64>,
}

/// What became of a report posted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Taken,
    /// Refused for good (a 4xx other than 408 and 429): dropped.
    Refused,
    /// The server failed with it (5xx): that report later, the others go on.
    Failed,
    /// Not reached, or busy: kept, and the whole sender waits.
    Unreachable,
}

/// What a turn did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    Off,
    /// Reports wait for the notice.
    Untold,
    /// Backing off, or spacing two sends.
    Later,
    Nothing,
    /// The consent changed while the report was being sent: nothing went.
    Withdrawn,
    Sent(Outcome),
}

/// The system a report is made on: its name and version, and its platform.
#[derive(Clone, Debug)]
pub struct System {
    pub os: String,
    pub platform: String,
    /// The headset and the controllers of the run of SteamVR, in the service's own reports ([`super::vr_models`]).
    pub vr: Option<super::vr_models::Session>,
}

impl System {
    pub fn here() -> Self {
        Self { os: os_description(), platform: std::env::consts::OS.to_string(), vr: None }
    }
}

/// The network as the sender sees it (the real one: [`Http`]).
pub trait Net {
    /// The credential of the account signed in on `env` now, with its [`super::account_key`].
    fn credential(&mut self, env: &str) -> Option<(String, String)>;
    fn post(&mut self, env: &str, payload: &serde_json::Value, token: Option<&str>) -> Answer;
}

pub struct Sender {
    dir: PathBuf,
    mode: Mode,
    sent: u32,
    /// The problems sent within the hour (digests), and when (seconds since 1970).
    signatures: BTreeMap<String, i64>,
    failures: u32,
    next: Option<Instant>,
    /// A fixed masking for crash records (tests).
    masker: Option<Arc<Masker>>,
}

impl Sender {
    pub fn new(dir: PathBuf, mode: Mode) -> Self {
        let signatures = std::fs::read(dir.join(spool::SENT)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        Self { dir, mode, sent: 0, signatures, failures: 0, next: None, masker: None }
    }

    /// With `masker` for crash records (tests).
    pub fn with_masker(mut self, masker: Masker) -> Self {
        self.masker = Some(Arc::new(masker));
        self
    }

    /// How many this run sent.
    pub fn sent(&self) -> u32 {
        self.sent
    }

    /// Whether a report for `env` may go from this sender.
    fn serves(&self, env: &str) -> bool {
        match &self.mode {
            Mode::Override(base) => env == base,
            _ => [crate::account::Server::Production, crate::account::Server::Development].iter().any(|s| s.api() == env),
        }
    }

    /// One turn: the consent, then the oldest report that may go, through `net`.
    pub fn turn(&mut self, now: i64, clock: Instant, system: &System, net: &mut dyn Net) -> Turn {
        let consent = spool::state(&self.dir);
        if !consent.on {
            return Turn::Off;
        }
        if !consent.told {
            return Turn::Untold;
        }
        if self.next.is_some_and(|next| clock < next) {
            return Turn::Later;
        }
        self.signatures.retain(|_, at| now - *at < REPEAT_SECONDS && *at <= now + 60);
        self.take_crashes(consent);
        let Some(report) = self.next_report(consent, now) else { return Turn::Nothing };
        let mut token = None;
        if let (Some(account), false) = (&report.account, matches!(self.mode, Mode::Override(_))) {
            token = net.credential(&report.env).filter(|(_, key)| key == account).map(|(token, _)| token);
        }
        let still = |dir: &std::path::Path| {
            let now = spool::state(dir);
            now.on && now.told && now.generation == consent.generation
        };
        if !still(&self.dir) {
            return Turn::Withdrawn;
        }
        let body = payload(&report, system);
        let mut answer = net.post(&report.env, &body, token.as_deref());
        if answer.status == Some(401) && token.is_some() {
            if !still(&self.dir) {
                return Turn::Withdrawn;
            }
            answer = net.post(&report.env, &body, None);
        }
        let result = outcome(answer.status);
        let waited = answer.retry_after.map(Duration::from_secs);
        match result {
            Outcome::Taken | Outcome::Refused => {
                self.change(consent.generation, &report.id, |_| None);
                if result == Outcome::Taken {
                    self.sent += 1;
                    self.signatures.insert(digest(&signature_key(report.severity, report.kind, &report.message)), now);
                    while self.signatures.len() > SIGNATURES_MAX {
                        let Some(oldest) = self.signatures.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) else { break };
                        self.signatures.remove(&oldest);
                    }
                    // Only while reporting is still on (under the lock a turn off takes): turned off meanwhile, nothing of it is kept.
                    if let (Ok(bytes), Some(_held)) = (serde_json::to_vec(&self.signatures), spool::hold(&self.dir, Duration::from_secs(1))) {
                        if holds(&self.dir, consent.generation) {
                            let _ = crate::write_atomic(&self.dir.join(spool::SENT), &bytes);
                        }
                    }
                }
                self.failures = 0;
                self.next = Some(clock + SPACING.max(waited.unwrap_or_default()));
            }
            Outcome::Failed => {
                let attempts = report.attempts + 1;
                let retry = backoff(attempts).max(waited.unwrap_or_default()).as_secs() as i64;
                self.change(consent.generation, &report.id, |w| (attempts < ATTEMPTS).then(|| Waiting { attempts, next_at: now + retry, ..w.clone() }));
                self.next = Some(clock + SPACING.max(waited.unwrap_or_default()));
            }
            Outcome::Unreachable => {
                self.failures = self.failures.saturating_add(1);
                self.next = Some(clock + backoff(self.failures).max(waited.unwrap_or_default()));
            }
        }
        Turn::Sent(result)
    }

    /// The crash records of panicking threads, masked and queued: only those of `consent` itself (the consent their hook took
    /// when the panic began), and only if it still holds under the lock (second look D); the others are dropped.
    fn take_crashes(&mut self, consent: spool::State) {
        let records = spool::crash_records(&self.dir);
        if records.is_empty() {
            return;
        }
        let masker = self.masker.clone().unwrap_or_else(|| Arc::new(Masker::new(&super::identity())));
        let Some(_held) = spool::hold(&self.dir, Duration::from_secs(1)) else { return };
        if !holds(&self.dir, consent.generation) {
            return;
        }
        let mut all = spool::read(&self.dir);
        for path in records {
            let crash: Option<Crash> = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if let Some(crash) = crash.filter(|c| c.generation == consent.generation) {
                let trail: Vec<TrailLine> = crash
                    .trail
                    .iter()
                    .map(|(at, level, text, at_ms)| TrailLine { at: at.clone(), level: *level, text: text.clone(), offset_ms: None, at_ms: *at_ms })
                    .collect();
                let mut raw = super::raw(
                    Severity::Error,
                    Kind::Log,
                    "panic".into(),
                    format!("thread '{}' panicked at {}: {}", crash.thread, crash.place, crash.message),
                    format!("{} · {}\n{}", crash.role, crash.place, crash.frames),
                );
                raw.at = crash.at;
                raw.at_ms = crash.at_ms;
                raw.session = Some(crash.session);
                raw.version = Some(crash.version);
                raw.trail = Some(trail);
                let mut report = super::made(&masker, raw, "", &[]);
                report.generation = consent.generation;
                report.env = crash.env;
                report.account = crash.account;
                all.push(report);
            }
            let _ = std::fs::remove_file(&path);
        }
        spool::trim(&mut all);
        let _ = spool::write(&self.dir, &all);
    }

    /// The oldest report that may go now; those of another generation or environment, folded into one sent within the hour, or
    /// past this run's budget, are dropped on the way; those waiting after a 5xx are passed over.
    fn next_report(&mut self, consent: spool::State, now: i64) -> Option<Waiting> {
        let _held = spool::hold(&self.dir, Duration::from_secs(1))?;
        if !holds(&self.dir, consent.generation) {
            return None;
        }
        let all = spool::read(&self.dir);
        let before = all.len();
        let mut found = None;
        let mut kept = Vec::with_capacity(all.len());
        for report in all {
            let key = digest(&signature_key(report.severity, report.kind, &report.message));
            let folded = self.signatures.get(&key).is_some_and(|at| now - *at < REPEAT_SECONDS);
            if report.severity == Severity::Info
                || report.generation != consent.generation
                || !self.serves(&report.env)
                || folded
                || !within_budget(self.sent, report.severity)
            {
                continue;
            }
            if found.is_none() && report.next_at <= now {
                found = Some(report.clone());
            }
            kept.push(report);
        }
        if kept.len() != before {
            spool::write(&self.dir, &kept).ok()?;
        }
        found
    }

    /// The report `id` as `f` makes it again, or gone, if consent `generation` still holds under the lock.
    fn change(&self, generation: u128, id: &str, f: impl Fn(&Waiting) -> Option<Waiting>) {
        let Some(_held) = spool::hold(&self.dir, Duration::from_secs(1)) else { return };
        if !holds(&self.dir, generation) {
            return;
        }
        let all = spool::read(&self.dir);
        let changed: Vec<Waiting> = all.iter().filter_map(|w| if w.id == id { f(w) } else { Some(w.clone()) }).collect();
        if changed != all {
            let _ = spool::write(&self.dir, &changed);
        }
    }
}

/// Whether consent `generation` holds now in `dir` (on, and that very one): read again under the lock before each rewrite of
/// the queue (a turn off meanwhile, here or on disk, leaves it to the turn off's purge).
fn holds(dir: &std::path::Path, generation: u128) -> bool {
    let now = spool::state(dir);
    now.on && generation != 0 && now.generation == generation
}

/// A fixed-size digest of a problem's signature: what `reports-sent.json` keeps of it.
pub fn digest(key: &str) -> String {
    digest_bytes(key.as_bytes())
}

pub fn digest_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a report of `severity` may go after `sent` this run: errors up to [`RUN_MAX`], the rest up to the errors' reserve.
pub fn within_budget(sent: u32, severity: Severity) -> bool {
    if severity == Severity::Error {
        sent < RUN_MAX
    } else {
        sent < RUN_MAX - ERRORS_RESERVED
    }
}

/// The wait after `failures` failures in a row: 30 s, then twice as long each time, 30 minutes at the most.
pub fn backoff(failures: u32) -> Duration {
    let factor = 1u32 << failures.saturating_sub(1).min(10);
    (FIRST_BACKOFF * factor).min(LONGEST_BACKOFF)
}

/// `nightly` for a nightly build (`0.3.13-nightly.68`), `dev` for a development build of before (`0.3.13-dev.36`),
/// `stable` otherwise (the server keeps it as text: `issueReportContext.js`).
pub fn channel(version: &str) -> &'static str {
    if version.contains("-nightly.") {
        "nightly"
    } else if version.contains("-dev") {
        "dev"
    } else {
        "stable"
    }
}

/// The body of `POST /bugs` for `report` (the contract's field names).
pub fn payload(report: &Waiting, system: &System) -> serde_json::Value {
    let mut body = json!({
        // The random queue id survives a lost acknowledgement, anonymous fallback and restarts.
        "deliveryId": report.id,
        "message": report.message,
        "severity": report.severity,
        "errorType": report.error_type,
        "tool": TOOL,
        "stackTrace": report.stack_trace,
        "userAgent": format!("Orbiters - N4N0 {}", report.tool_version),
        "browserInfo": {
            "toolVersion": report.tool_version,
            "channel": channel(&report.tool_version),
            "os": system.os,
            "platform": system.platform,
            "session": report.session,
            "kind": match report.kind { Kind::Log => "log", Kind::Event => "event" },
            "trail": report.trail,
        },
    });
    if let Some(vr) = system.vr.as_ref().and_then(|vr| vr.field(&report.at)) {
        body["browserInfo"]["vr"] = vr;
    }
    body
}

/// The sender's thread, in the service.
pub fn run(dir: PathBuf) {
    let Some(mode) = super::mode() else { return };
    let _ = std::thread::Builder::new().name("diagnostics-send".into()).spawn(move || {
        super::QUIET.with(|q| q.set(true));
        // The start of a run is busy enough; a report is no hurry.
        std::thread::sleep(Duration::from_secs(10));
        let mut system = System::here();
        let mut sender = Sender::new(dir, mode);
        loop {
            let turn = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let now = time::OffsetDateTime::now_utc().unix_timestamp();
                system.vr = super::vr_models::current();
                sender.turn(now, Instant::now(), &system, &mut Http)
            }));
            std::thread::sleep(if matches!(turn, Ok(Turn::Sent(Outcome::Taken | Outcome::Refused | Outcome::Failed))) {
                SPACING
            } else {
                Duration::from_secs(3)
            });
        }
    });
}

/// The real network: the account files and Orbiters.
pub struct Http;

impl Net for Http {
    fn credential(&mut self, env: &str) -> Option<(String, String)> {
        let server = [crate::account::Server::Production, crate::account::Server::Development].into_iter().find(|s| s.api() == env)?;
        let account = crate::account::read(server)?;
        let key = super::account_key(env, account.user.as_deref().or(account.username.as_deref())?);
        let url = format!("{env}bugs");
        crate::origin::allowed(&account.token, &url).then_some((account.token, key))
    }

    fn post(&mut self, env: &str, payload: &serde_json::Value, token: Option<&str>) -> Answer {
        post_to(&crate::account::Api::at(env), token, payload)
    }
}

/// Posts `payload` to `api`'s `bugs`, with `token` when there is one.
pub fn post_to(api: &crate::account::Api, token: Option<&str>, payload: &serde_json::Value) -> Answer {
    let url = api.url("bugs");
    let mut request = api.agent().post(&url).config().timeout_global(Some(Duration::from_secs(20))).http_status_as_error(false).build();
    if let Some(token) = token {
        request = request.header("Authorization", &format!("Bearer {token}"));
    }
    match request.send_json(payload) {
        Ok(response) => {
            let retry_after =
                response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok()).map(|s| s.min(24 * 3600));
            Answer { status: Some(response.status().as_u16()), retry_after }
        }
        Err(_) => Answer::default(),
    }
}

/// What became of a report the person sent themselves ([`super::problem`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Orbiters has it, and says whether it kept the picture that came with it (an older server does not know pictures).
    Taken { picture: bool },
    /// Answered with this status.
    Refused(u16),
    Unreached,
}

/// The largest picture sent with one: the server takes requests of up to 1 MB, the picture grows by a third on its way.
pub const PICTURE_MOST: usize = 450 * 1024;

/// The body of a report the person sent themselves: every report's, and its picture (a PNG) as base64.
pub fn problem_body(report: &Waiting, system: &System, picture: Option<&[u8]>) -> serde_json::Value {
    use base64::Engine as _;
    let mut body = payload(report, system);
    if let Some(png) = picture.filter(|p| p.len() <= PICTURE_MOST) {
        body["picture"] = json!(base64::engine::general_purpose::STANDARD.encode(png));
    }
    body
}

/// Whether an answer says that the picture was kept.
fn picture_kept(answer: &serde_json::Value) -> bool {
    answer.get("pictureKept").and_then(serde_json::Value::as_bool) == Some(true)
}

/// Sends `report` now, with the account signed in when there is one. Blocking: on a thread of its own.
pub fn problem(report: &Waiting, picture: Option<&[u8]>) -> Problem {
    let body = problem_body(report, &System::here(), picture);
    super::prepared::Sealed::of(body, String::new(), report.env.clone(), report.account.clone()).send()
}

/// Posts these very bytes to `env`, with the credential of `account` ([`super::account_key`]) while it is the one signed in there.
pub(super) fn send_problem(env: &str, account: Option<&str>, body: &[u8]) -> Problem {
    let api = crate::account::Api::at(env);
    let token = account.and_then(|account| Http.credential(env).filter(|(_, key)| key == account)).map(|(token, _)| token);
    let post = |token: Option<&str>| {
        let mut request = api
            .agent()
            .post(&api.url("bugs"))
            .config()
            .timeout_global(Some(Duration::from_secs(30)))
            .http_status_as_error(false)
            .build()
            .header("Content-Type", "application/json");
        if let Some(token) = token {
            request = request.header("Authorization", &format!("Bearer {token}"));
        }
        request.send(body).ok()
    };
    let mut answer = post(token.as_deref());
    // A credential Orbiters no longer knows: without it, as the queue's are.
    if token.is_some() && answer.as_ref().is_some_and(|a| a.status().as_u16() == 401) {
        answer = post(None);
    }
    match answer {
        Some(mut a) if a.status().is_success() => Problem::Taken { picture: a.body_mut().read_json::<serde_json::Value>().is_ok_and(|v| picture_kept(&v)) },
        Some(a) => Problem::Refused(a.status().as_u16()),
        None => Problem::Unreached,
    }
}

#[test]
fn a_problems_picture_goes_with_it_and_is_said_kept_only_when_it_was() {
    let report = super::made(&super::Masker::new(&Default::default()), super::raw(super::Severity::Warn, Kind::Log, super::PROBLEM.into(), "x".into(), String::new()), "s", &[]);
    let system = System { os: "test".into(), platform: "test".into(), vr: None };
    let body = problem_body(&report, &system, Some(b"png"));
    assert_eq!(body["picture"], "cG5n");
    assert_eq!((body["errorType"].as_str(), body["severity"].as_str()), (Some("ProblemReport"), Some("WARN")));
    assert!(problem_body(&report, &system, None).get("picture").is_none());
    assert!(problem_body(&report, &system, Some(&vec![0; PICTURE_MOST + 1])).get("picture").is_none(), "never over the server's limit");
    assert!(picture_kept(&json!({ "success": true, "pictureKept": true })));
    assert!(!picture_kept(&json!({ "success": true, "issueId": 3 })), "an older server");
}

/// What an answer's status (none: not reached) makes of a report.
pub fn outcome(status: Option<u16>) -> Outcome {
    match status {
        Some(200..=299) => Outcome::Taken,
        Some(408 | 429) | None => Outcome::Unreachable,
        Some(400..=499) => Outcome::Refused,
        Some(_) => Outcome::Failed,
    }
}

/// Native Windows version, including the build where process audio loopback became available.
#[cfg(windows)]
pub fn windows_version() -> Option<(u32, u32, u32)> {
    #[repr(C)]
    struct OsVersionInfoW {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        service_pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(info: *mut OsVersionInfoW) -> i32;
    }
    let mut info = OsVersionInfoW { size: std::mem::size_of::<OsVersionInfoW>() as u32, major: 0, minor: 0, build: 0, platform: 0, service_pack: [0; 128] };
    // SAFETY: a structure of ours with its size set, as RtlGetVersion asks.
    (unsafe { RtlGetVersion(&mut info) } == 0).then_some((info.major, info.minor, info.build))
}

/// The system's name and version: `Windows 11 (10.0.22631)`, `macOS 15.1`, `Linux (Ubuntu 24.04 LTS)`.
pub fn os_description() -> String {
    #[cfg(windows)]
    {
        if let Some((major, minor, build)) = windows_version() {
            let name = match (major, build) {
                (10, b) if b >= 22000 => "Windows 11".to_string(),
                (10, _) => "Windows 10".to_string(),
                (major, _) => format!("Windows {major}"),
            };
            return format!("{name} ({major}.{minor}.{build})");
        }
        "Windows".into()
    }
    #[cfg(target_os = "macos")]
    {
        let mut buffer = [0u8; 64];
        let mut size = buffer.len();
        let name = c"kern.osproductversion";
        // SAFETY: a buffer of ours and its size, as sysctlbyname asks.
        let read = unsafe { libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) } == 0;
        let version = read.then(|| String::from_utf8_lossy(&buffer[..size.min(buffer.len())]).trim_end_matches('\0').to_string());
        return version.map_or_else(|| "macOS".into(), |v| format!("macOS {v}"));
    }
    #[cfg(target_os = "linux")]
    {
        let pretty = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_string())));
        return pretty.map_or_else(|| "Linux".into(), |p| format!("Linux ({p})"));
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        std::env::consts::OS.to_string()
    }
}
