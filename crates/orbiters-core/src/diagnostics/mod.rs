//! Diagnostics reports (Enzo, 2026-12-02: the ecosystem is in beta, so every tool reports by default, N4N0 too): the app's
//! warnings and errors, its panics, a run that ended without quitting and a handful of milestones ([`event`]) go to Orbiters'
//! Issues page (`POST {api}/bugs`, the contract the Unity tools and the server share), so that a member's problem comes with
//! something to read. On unless turned off in Settings (`settings.diagnostics.enabled`); nothing is sent before the person was
//! told once (`settings.diagnostics.answered()`). See `docs/diagnostics.md`.
//!
//! **Where it hooks**: [`crate::app_log`], the one log of every process of the app. Each line written there feeds the trail
//! (the latest 60 lines within the last 10 minutes before a report, [`TRAIL_MAX`]); each warning and error written there
//! (after app_log's own limit of ten a place an hour) becomes a report; info lines and milestones ([`event`]) stay in the
//! local log and the trail ring only, never uploaded on their own; [`crate::panic_log`]'s hook writes a crash record;
//! [`bridge_logs`] takes the errors of the graphics and window crates (never their warnings, never other crates').
//!
//! **Consent**: the service writes the person's choice to the shared state when the setting is applied ([`setting_applied`],
//! [`spool::State`]); every process reads it before it keeps a line or a report. While off nothing is collected, not even the
//! trail; each turn off or on starts a new generation, and nothing of another generation is ever sent.
//!
//! **Threads**: a line costs its caller one `try_send` into a bounded channel ([`NOTES`]; more is counted as lost, never waited
//! for). One thread a process ("diagnostics", [`Collector`]) keeps the trail, folds a problem already queued by this process
//! within the hour, masks ([`mask`]: before anything is queued) and adds the report to the queue on disk. A panic writes a small
//! crash record of its own ([`panicked`]). The service alone sends ([`send`]).
//!
//! **Where it goes**: each report is bound to the Orbiters environment it was collected in and to an opaque key of the account
//! signed in then ([`account_key`], never the credential): it goes to that environment alone, with the credential only of that
//! very account, anonymously otherwise.
//!
//! **Never**: a debug build reports nothing unless asked (`ORBITERS_DIAGNOSTICS_DEBUG=1`: to the app's environment, from a queue
//! of its own; `ORBITERS_DIAGNOSTICS_API=<base>`: to a server under test, from another queue, never with a credential), nor do
//! the developer's commands (`--screenshot`, benches): only the app's own processes ([`ROLES`]).

#[cfg(windows)]
pub mod big_blocks;
mod ended;
pub use ended::installed;
#[cfg(windows)]
pub use ended::crash::Memory;

/// For diagnostic breadcrumbs only. No folder or program name leaves this process.
pub fn installation() -> crate::app_log::Word {
    crate::app_log::Word(match ended::installed() {
        Some(true) => "installed",
        Some(false) => "copy",
        None => "unknown",
    })
}
pub mod mask;
pub mod prepared;
pub mod send;
pub mod spool;
pub mod vr_models;

use crate::app_log::Level;
use crate::locks::*;
use mask::{keep, Identity, Masker};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The tool's name on the Issues page.
pub const TOOL: &str = "N4N0";
pub const MESSAGE_MAX: usize = 4000;
pub const STACK_MAX: usize = 12000;
pub const TRAIL_MAX: usize = 60;
/// Only lines from the last ten minutes travel with a warning or error report.
pub const TRAIL_WINDOW_MS: u64 = 10 * 60 * 1000;
pub const TRAIL_TEXT_MAX: usize = 300;
/// What is kept of a text until it is masked (a secret cut there goes with the rest at the final cut).
const MESSAGE_KEEP: usize = 8000;
const STACK_KEEP: usize = 24000;
/// The longest line a producer hands over (a graphics crate's error is cut there before it is copied).
pub const LINE_KEEP: usize = 1000;
/// Notes waiting for a process's thread; more are lost.
pub const NOTES: usize = 256;
/// The processes that report: the app's own, never a developer's command.
pub const ROLES: &[&str] = &["service", "window", "overlay", "orbit-desktop", "prepare-upload", "apply-update", "bridge-shot", "bridge-guard"];
/// The run's id, handed by the service to the processes it starts.
pub const SESSION_VARIABLE: &str = "ORBITERS_DIAGNOSTICS_SESSION";
/// A problem reported once is not again within this many seconds.
pub const REPEAT_SECONDS: i64 = 3600;
/// The masking (the signed-in credential, the names) is made again this often.
const IDENTITY_EVERY: Duration = Duration::from_secs(300);
/// A panic's frames kept, at most.
const FRAMES_MAX: usize = 60;
/// What a panic says when its message was made while running (it may hold anything): never sent.
pub const PANIC_TEXT_WITHHELD: &str = "(a message made while running: not sent)";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum Severity {
    Info,
    Warn,
    Error,
}

impl From<Level> for Severity {
    fn from(level: Level) -> Self {
        match level {
            Level::Error => Severity::Error,
            Level::Warn => Severity::Warn,
            Level::Info => Severity::Info,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Log,
    Event,
}

/// One earlier line of the log, as a report carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrailLine {
    pub at: String,
    pub level: Severity,
    pub text: String,
    /// Relative time (milliseconds against the report, negative when before it).
    #[serde(rename = "offsetMs", default, skip_serializing_if = "Option::is_none")]
    pub offset_ms: Option<i64>,
    /// When (milliseconds since 1970), to tell its generation: never sent.
    #[serde(skip)]
    pub at_ms: u64,
}

/// A report as it waits on disk: masked and cut, all but what the sender adds (the system, the user agent).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: String,
    pub at: String,
    pub message: String,
    pub severity: Severity,
    pub error_type: String,
    pub stack_trace: String,
    pub kind: Kind,
    pub session: String,
    pub tool_version: String,
    #[serde(default)]
    pub trail: Vec<TrailLine>,
    /// The consent it was collected under ([`spool::State::generation`]).
    #[serde(default)]
    pub generation: u128,
    /// The Orbiters API it was collected for: it goes there and nowhere else.
    #[serde(default)]
    pub env: String,
    /// [`account_key`] of the account signed in then.
    #[serde(default)]
    pub account: Option<String>,
    /// Answers 5xx so far, and when it may be tried again (seconds since 1970).
    #[serde(default)]
    pub attempts: u32,
    #[serde(default)]
    pub next_at: i64,
}

/// What a report is made of before it is masked.
#[derive(Clone, Debug)]
pub struct Raw {
    pub severity: Severity,
    pub kind: Kind,
    pub error_type: String,
    pub message: String,
    pub stack: String,
    pub at: String,
    pub at_ms: u64,
    /// Another run's (a run that ended without quitting, reported at the next start): its session, version and trail.
    pub session: Option<String>,
    pub version: Option<String>,
    pub trail: Option<Vec<TrailLine>>,
    /// When it was made, by this process's steady clock: one made before the consent the collector holds now is not kept,
    /// whatever the wall clock says (second look C).
    pub made: Instant,
}

/// How this build reports, if at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    /// A release build: to the app's environment, from the app's queue.
    Release,
    /// A debug build asked to (`ORBITERS_DIAGNOSTICS_DEBUG=1`): to the app's environment, from a queue of its own.
    Debug,
    /// A debug build pointed at a server under test (`ORBITERS_DIAGNOSTICS_API`): its own queue, never a credential.
    Override(String),
}

/// This build's [`Mode`]; `None`: it reports nothing.
pub fn mode() -> Option<Mode> {
    if !cfg!(debug_assertions) {
        return release_mode(std::env::var_os(orbiters_home::SANDBOX_VARIABLE).is_some());
    }
    if let Some(base) = std::env::var("ORBITERS_DIAGNOSTICS_API").ok().filter(|b| !b.is_empty()) {
        return Some(Mode::Override(format!("{}/", base.trim_end_matches('/'))));
    }
    (std::env::var("ORBITERS_DIAGNOSTICS_DEBUG").as_deref() == Ok("1")).then_some(Mode::Debug)
}

/// A release in a sandbox is somebody's trial: what goes wrong there, often on purpose, is no member's (60483: a program ended by a test).
fn release_mode(sandboxed: bool) -> Option<Mode> {
    (!sandboxed).then_some(Mode::Release)
}

/// Whether this build reports at all.
pub fn reporting_build() -> bool {
    mode().is_some()
}

/// The folder of the app's log, where the release queue is.
pub fn folder(logs: &Path) -> PathBuf {
    crate::app_log::folder(logs)
}

/// Where this build's queue and consent are: the release's beside the log, a debug build's and an override's apart from it.
pub fn spool_dir(logs: &Path) -> PathBuf {
    match mode() {
        Some(Mode::Debug) => folder(logs).join("debug"),
        Some(Mode::Override(_)) => folder(logs).join("override"),
        _ => folder(logs),
    }
}

/// The Orbiters API reports collected now are for: the app's environment, or the server under test.
pub fn env_now() -> String {
    match mode() {
        Some(Mode::Override(base)) => base,
        _ => crate::account::Server::current().api().to_string(),
    }
}

/// An opaque key of an account on an environment: what a report keeps of who was signed in (never the credential).
pub fn account_key(env: &str, user: &str) -> String {
    let digest = Sha256::digest(format!("n4n0-diagnostics\0{env}\0{user}").as_bytes());
    digest[..16].iter().map(|b| format!("{b:02x}")).collect()
}

/// The key of the account signed in now on `env` (an override has none).
pub fn account_now(env: &str) -> Option<String> {
    if matches!(mode(), Some(Mode::Override(_))) {
        return None;
    }
    let server = [crate::account::Server::Production, crate::account::Server::Development].into_iter().find(|s| s.api() == env)?;
    let account = crate::account::read(server)?;
    Some(account_key(env, account.user.as_deref().or(account.username.as_deref())?))
}

enum Note {
    /// A line and when it was made (this process's steady clock).
    Line(TrailLine, Instant),
    Report(Box<Raw>),
    /// Consent on disk may have changed (a folder watch, or in-process `choose`): looked at when told, not five times a second
    /// (batch 1230 idle, on Windows too).
    #[cfg(any(windows, target_os = "macos"))]
    Consent,
}

struct Process {
    tx: SyncSender<Note>,
    dir: PathBuf,
    session: String,
    role: String,
    lost: AtomicU64,
    /// The trail, shared with the panic hook, and the consent its lines were kept under.
    trail: Arc<Mutex<VecDeque<TrailLine>>>,
    trail_consent: Arc<Mutex<u128>>,
}

static PROCESS: OnceLock<Process> = OnceLock::new();
/// When this process started reporting.
static PROCESS_STARTED: OnceLock<time::OffsetDateTime> = OnceLock::new();
/// The account key of this process's last report, for its panic's crash record.
static ACCOUNT: Mutex<Option<String>> = Mutex::new(None);
/// People's names the app knows now, by where they come from, and a count of their changes.
static NAMES: Mutex<BTreeMap<&'static str, Vec<String>>> = Mutex::new(BTreeMap::new());
static NAMES_CHANGED: AtomicU64 = AtomicU64::new(0);
/// At most this many names are masked by name (friends lists can be long; each is also masked by its kind of place).
const NAMES_MAX: usize = 3000;

thread_local! {
    /// Set on the diagnostics threads, and while a panic is reported: nothing done there is reported.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn quiet() -> bool {
    QUIET.with(Cell::get)
}

pub fn now_ms() -> u64 {
    (time::OffsetDateTime::now_utc().unix_timestamp_nanos() / 1_000_000).max(0) as u64
}

/// This process reports from now on, as `role`'s (one of [`ROLES`]; any other reports nothing). Once, in `main`, after
/// [`crate::app_log::open`]; never in a test. The service's run id is handed to the processes it starts.
pub fn start(logs: &Path, role: &str) {
    if !reporting_build() || !ROLES.contains(&role) {
        return;
    }
    let valid = |s: &String| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let session = std::env::var(SESSION_VARIABLE).ok().filter(valid).filter(|_| role != "service").unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
    if role == "service" {
        std::env::set_var(SESSION_VARIABLE, &session);
    }
    let _ = PROCESS_STARTED.set(time::OffsetDateTime::now_utc());
    let (tx, rx) = sync_channel(NOTES);
    let dir = spool_dir(logs);
    let trail = Arc::new(Mutex::new(VecDeque::new()));
    let mut collector = Collector::new(dir.clone(), session.clone(), role.to_string(), trail.clone());
    // What this process makes from now on is of the consent that holds now (until it changes).
    collector.consent();
    let trail_consent = collector.trail_consent.clone();
    #[cfg(any(windows, target_os = "macos"))]
    let consent_watched = {
        let consent_tx = tx.clone();
        crate::folder_watch::watch("diagnostics-consent", vec![dir.clone()], move || {
            let _ = consent_tx.try_send(Note::Consent);
        })
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let consent_watched = false;
    let process = Process { tx, dir, session, role: role.to_string(), lost: AtomicU64::new(0), trail, trail_consent };
    if PROCESS.set(process).is_err() {
        return;
    }
    if role == "service" {
        crate::app_log::marker(&run_marker(PROCESS.get().map_or("", |p| p.session.as_str())));
    }
    let started = std::thread::Builder::new().name("diagnostics".into()).spawn(move || {
        QUIET.with(|q| q.set(true));
        work(&rx, &mut collector, consent_watched);
    });
    if started.is_err() {
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "diagnostics: the thread could not be started");
    }
}

/// This run's id, once [`start`]ed.
pub fn session() -> Option<&'static str> {
    PROCESS.get().map(|p| p.session.as_str())
}

impl Process {
    fn note(&self, note: Note) {
        if self.tx.try_send(note).is_err() {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// The service applied the settings ([`choose`]). Nothing in another process.
pub fn setting_applied(enabled: bool, told: bool) {
    if let Some(p) = PROCESS.get().filter(|p| p.role == "service") {
        choose(&p.dir, enabled, told, &RUN, spool::APPLY_WAIT);
    }
}

/// Whether diagnostics are on at a start in `logs` with the settings saying `enabled` (second look B): not when a turn off is
/// kept on disk ([`spool::veto`]: the app ended before the settings were saved), until the person turns them on.
pub fn enabled_at_start(logs: &Path, enabled: bool) -> bool {
    enabled_in(&spool_dir(logs), enabled)
}

pub(crate) fn enabled_in(dir: &Path, enabled: bool) -> bool {
    enabled && !spool::vetoed(dir)
}

/// The choice the service is to write, by folder (the last one wins), while it could not be written yet.
static WANTED: Mutex<Vec<(PathBuf, bool, bool)>> = Mutex::new(Vec::new());
/// One writer of the consent at a time in this process.
static CONSENT: Mutex<()> = Mutex::new(());
/// How often a consent that could not be written is tried again.
const CONSENT_RETRY: Duration = Duration::from_millis(500);

/// The person chose `on` (and `told`) for `dir` (second look A, B): a turn off is first off in this process and on disk at
/// once ([`spool::revoke`], [`spool::veto`]; neither waits for a lock), and the run's mark and record go; then the shared state
/// is written, now or, while the queue's lock is held, again every [`CONSENT_RETRY`] until it is (what waited is deleted then).
/// A turn on lifts the turn off only once its new consent is written. `wait`: how long each try waits for the queue's lock.
pub(crate) fn choose(dir: &Path, on: bool, told: bool, run: &'static Mutex<Option<Run>>, wait: Duration) {
    if !on {
        spool::revoke(dir);
        let _ = spool::veto(dir);
        if let Some(run) = run.locked().as_mut() {
            run.follow(spool::State::default(), time::OffsetDateTime::now_utc().unix_timestamp());
        }
    }
    {
        let mut wanted = WANTED.locked();
        wanted.retain(|(d, ..)| d != dir);
        wanted.push((dir.to_path_buf(), on, told));
    }
    if !settle(dir, run, wait) {
        let (dir, retry) = (dir.to_path_buf(), std::thread::Builder::new().name("diagnostics-consent".into()));
        let _ = retry.spawn(move || {
            QUIET.with(|q| q.set(true));
            loop {
                std::thread::sleep(CONSENT_RETRY);
                if settle(&dir, run, wait) {
                    return;
                }
            }
        });
    }
}

/// Writes the choice waiting for `dir`, if one is. `false`: it waits still (the lock was held).
fn settle(dir: &Path, run: &'static Mutex<Option<Run>>, wait: Duration) -> bool {
    let _one = CONSENT.locked();
    let Some(&(_, on, told)) = WANTED.locked().iter().find(|(d, ..)| d == dir) else { return true };
    if spool::apply_within(dir, on, told, now_ms(), wait).is_err() {
        return false;
    }
    // (a choice made meanwhile stays: it is the newer one)
    WANTED.locked().retain(|(d, o, t)| !(d == dir && *o == on && *t == told));
    if on {
        spool::lift(dir);
        if let Some(run) = run.locked().as_mut() {
            run.follow(spool::state(dir), time::OffsetDateTime::now_utc().unix_timestamp());
        }
    }
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(p) = PROCESS.get() {
        let _ = p.tx.try_send(Note::Consent);
    }
    true
}

/// A line of the log written (every level): the trail of the next report. From [`crate::app_log`].
pub(crate) fn trail(level: Level, text: &str) {
    if quiet() {
        return;
    }
    let Some(p) = PROCESS.get() else { return };
    p.note(Note::Line(TrailLine { at: crate::now_utc_iso(), level: level.into(), text: keep(text, LINE_KEEP), offset_ms: None, at_ms: now_ms() }, Instant::now()));
}

/// A warning or an error written by [`crate::log_warn!`]/[`crate::log_error!`]: `said` is the line as the log has it.
pub(crate) fn logged(level: Level, module: &'static str, file: &'static str, line: u32, said: &str) {
    if quiet() || level == Level::Info {
        return;
    }
    let Some(p) = PROCESS.get() else { return };
    let place = if file.is_empty() { module.to_string() } else { format!("{module} ({}:{line})", crate::app_log::source_file(file)) };
    p.note(Note::Report(Box::new(raw(level.into(), Kind::Log, module.to_string(), said.to_string(), format!("{} · {place}", p.role)))));
}

/// A failure said by [`crate::app_log::OrLog::or_log`] at `file:line`.
pub(crate) fn or_logged(file: &str, line: u32, said: &str) {
    if quiet() {
        return;
    }
    let Some(p) = PROCESS.get() else { return };
    let source = crate::app_log::source_file(file);
    p.note(Note::Report(Box::new(raw(Severity::Warn, Kind::Log, module_of(&source), said.to_string(), format!("{} · {source}:{line}", p.role)))));
}

/// `orbiters-desktop/src/controller/shares.rs` → `orbiters_desktop::controller::shares`.
fn module_of(source: &str) -> String {
    let path = source.trim_end_matches(".rs").replace("/src/", "/").replace('\\', "/");
    path.split('/').filter(|p| !p.is_empty() && *p != "mod" && *p != "lib" && *p != "main").map(|p| p.replace('-', "_")).collect::<Vec<_>>().join("::")
}

pub fn raw(severity: Severity, kind: Kind, error_type: String, message: String, stack: String) -> Raw {
    Raw { severity, kind, error_type, message, stack, at: crate::now_utc_iso(), at_ms: now_ms(), session: None, version: None, trail: None, made: Instant::now() }
}

/// One fact of an [`event`]: a count, a duration, a measure, a version or a word of the app's, never free text.
#[derive(Clone, Debug, PartialEq)]
pub struct Fact(String);

impl Fact {
    pub fn count(name: &'static str, n: u64) -> Self {
        Self(format!("{name} {n}"))
    }

    pub fn seconds(name: &'static str, seconds: f64) -> Self {
        Self(format!("{name} {seconds:.1} s"))
    }

    pub fn number(name: &'static str, value: f64) -> Self {
        Self(format!("{name} {value:.1}"))
    }

    /// A version as a server or a file says it: only when it is one (`0.3.13-dev.36`), else `?`.
    pub fn version(name: &'static str, version: &str) -> Self {
        let fine = !version.is_empty() && version.len() <= 32 && version.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
        Self(format!("{name} {}", if fine { version } else { "?" }))
    }

    pub fn word(name: &'static str, word: &'static str) -> Self {
        Self(format!("{name} {word}"))
    }
}

/// The words of an event: `what` and its facts.
pub fn event_text(what: &'static str, facts: &[Fact]) -> String {
    if facts.is_empty() {
        return what.to_string();
    }
    format!("{what} ({})", facts.iter().map(|f| f.0.as_str()).collect::<Vec<_>>().join(", "))
}

/// A milestone a member would notice (sign-in, an update, VRChat start/stop, a capture…): recorded only in the app's local
/// log and its bounded recent-history ring (carried when a warning or error is reported), never uploaded on its own.
/// Words of the app's own and [`Fact`]s: no free text can be given.
pub fn event(what: &'static str, facts: &[Fact]) {
    let text = event_text(what, facts);
    crate::app_log::event_line(&text);
}

/// People's names the app knows now from `source` (`"orbiters"`, `"vrchat"`, `"friends"`): masked by name in every report of
/// this process from now on. Names of fewer than three letters are left to the other rules.
pub fn set_names(source: &'static str, names: impl IntoIterator<Item = String>) {
    let mut names: Vec<String> = names.into_iter().map(|n| n.trim().to_string()).filter(|n| n.chars().count() >= 3).collect();
    names.sort();
    names.dedup();
    names.truncate(NAMES_MAX);
    let mut all = NAMES.locked();
    if all.get(source) != Some(&names) {
        all.insert(source, names);
        NAMES_CHANGED.fetch_add(1, Ordering::Relaxed);
    }
}

/// What a panicking thread writes ([`panicked`]), masked and queued by the service.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crash {
    pub at: String,
    pub at_ms: u64,
    pub role: String,
    pub session: String,
    pub version: String,
    pub env: String,
    pub account: Option<String>,
    pub thread: String,
    pub place: String,
    /// The panic's own words only when they are a text of the source (`&'static str`); else [`PANIC_TEXT_WITHHELD`].
    pub message: String,
    pub frames: String,
    pub trail: Vec<(String, Severity, String, u64)>,
    /// The consent it was collected under, taken when the panic began ([`panic_consent`]): another's is never sent.
    #[serde(default)]
    pub generation: u128,
}

/// The consent a panic beginning now is collected under, taken first in the hook, before its backtrace is made: `None` when
/// this process reports nothing or diagnostics are off (then nothing of the panic is a diagnostic's; the local panic log
/// stays as it is).
pub(crate) fn panic_consent() -> Option<u128> {
    if quiet() {
        return None;
    }
    let p = PROCESS.get()?;
    let state = spool::state(&p.dir);
    state.on.then_some(state.generation)
}

/// A panic of this process, from [`crate::panic_log`]'s hook, on the thread that panicked: a small crash record of its own (no
/// queue read, no masking here), bounded, for `consent` as the hook took it at the panic's start ([`panic_consent`]; `None`:
/// nothing). It is written only while that very consent holds, under the queue's lock if it is free at once
/// ([`spool::write_crash_under`]); the trail only if its lines were kept under that consent. `static_message`: the payload when
/// it is a text of the source. One raised while reporting is not reported.
pub(crate) fn panicked(consent: Option<u128>, thread: &str, message: Option<&str>, location: &str, places: &str, backtrace: &str) {
    if quiet() {
        return;
    }
    let (Some(p), Some(consent)) = (PROCESS.get(), consent) else { return };
    QUIET.with(|q| q.set(true));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let at_ms = now_ms();
        let same = p.trail_consent.try_locked().is_some_and(|c| *c == consent);
        let trail = if same { p.trail.try_locked().map(|t| t.iter().map(|l| (l.at.clone(), l.level, l.text.clone(), l.at_ms)).collect()).unwrap_or_default() } else { Vec::new() };
        let crash = Crash {
            at: crate::now_utc_iso(),
            at_ms,
            role: p.role.clone(),
            session: p.session.clone(),
            version: crate::app_version().to_string(),
            env: env_now(),
            account: ACCOUNT.try_locked().and_then(|a| a.clone()),
            thread: keep(thread, 64),
            place: crate::app_log::source_file(location),
            message: message.map_or_else(|| PANIC_TEXT_WITHHELD.to_string(), |m| keep(m, 500)),
            frames: format!("{places}{}", frames(backtrace)),
            trail,
            generation: consent,
        };
        if let Ok(bytes) = serde_json::to_vec(&crash) {
            let _ = spool::write_crash_under(&p.dir, consent, &bytes);
        }
    }));
    QUIET.with(|q| q.set(false));
}

/// Where the program was at a panic, as numbers from its start: a member's computer has no symbols, and every frame of a backtrace there is
/// `<unknown>` (production 60535), while that version's own turn these into names. Nothing where there are none.
pub(crate) fn places() -> String {
    #[cfg(windows)]
    return said_places(&big_blocks::callers());
    #[cfg(not(windows))]
    String::new()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn said_places(callers: &[usize]) -> String {
    if callers.is_empty() {
        return String::new();
    }
    let places: Vec<String> = callers.iter().map(|c| format!("{c:x}")).collect();
    format!("the program's own places: {}\n", places.join(" ")) // i18n: not shown (a report)
}

/// A backtrace's frames, each its function and its file from its crate on (`orbiters-desktop/src/x.rs:12:5`,
/// `wgpu-core-26.0.1/src/…`, `rustc/library/std/…`); a file anywhere else is left out. At most [`FRAMES_MAX`] frames.
pub fn frames(backtrace: &str) -> String {
    let mut out = String::new();
    let mut count = 0;
    for line in backtrace.lines() {
        let line = line.trim();
        if let Some(path) = line.strip_prefix("at ") {
            if let Some(short) = short_path(path) {
                out.push_str("      at ");
                out.push_str(&short);
                out.push('\n');
            }
            continue;
        }
        let Some((n, symbol)) = line.split_once(": ") else { continue };
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        count += 1;
        if count > FRAMES_MAX {
            break;
        }
        let symbol: String = symbol.chars().filter(|c| c.is_ascii_alphanumeric() || "_:<>{}()&,.' -#[]*".contains(*c)).take(200).collect();
        out.push_str(&format!("{n}: {symbol}\n"));
    }
    out
}

/// A source file's path from its crate on, if it is in a crate (the app's, the registry's, the standard library's).
pub fn short_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if let Some(at) = path.rfind("/crates/") {
        return Some(path[at + "/crates/".len()..].to_string());
    }
    if let Some(at) = path.find("/registry/src/") {
        let rest = &path[at + "/registry/src/".len()..];
        return rest.split_once('/').map(|(_, inside)| inside.to_string());
    }
    if let Some(at) = path.find("rustc/") {
        let rest = &path[at + "rustc/".len()..];
        return rest.split_once('/').map(|(_, inside)| format!("rustc/{inside}"));
    }
    None
}

/// The errors of other crates that are worth a report (the graphics and window crates': a lost device, a validation error, a
/// surface that cannot be made). Their warnings are never taken, nor any other crate's lines.
pub fn reported_target(target: &str) -> bool {
    let krate = target.split("::").next().unwrap_or_default();
    matches!(krate, "wgpu" | "wgpu_core" | "wgpu_hal" | "naga" | "egui_wgpu" | "eframe" | "egui_winit" | "winit")
        // The graphics drivers' debug layers speak through these: chatter, and only with the layers on.
        && !target.contains("dxgi::exception")
        && !target.starts_with("wgpu_hal::vulkan::instance")
        && !target.starts_with("wgpu_hal::gles::egl")
}

/// Whether a line of theirs is only kept beside a report, and is none itself: the computer had no memory left (E_OUTOFMEMORY,
/// production 59868), or wgpu's second line, which only says where its makers want to hear of the first.
fn beside_only(text: &str) -> bool {
    text.contains("0x8007000E") || text.contains(": Please report it to ") // i18n: not shown (words of wgpu's log)
}

/// A text formatted up to `max` bytes and no further (a wgpu error can be long: it is cut where it is made).
struct Capped {
    out: String,
    max: usize,
}

impl std::fmt::Write for Capped {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        let room = self.max.saturating_sub(self.out.len());
        if s.len() <= room {
            self.out.push_str(s);
            return Ok(());
        }
        let mut end = room;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        self.out.push_str(&s[..end]);
        Err(std::fmt::Error)
    }
}

/// `args` formatted, at most `max` bytes of it.
pub fn capped(args: std::fmt::Arguments<'_>, max: usize) -> String {
    let mut capped = Capped { out: String::new(), max };
    let _ = std::fmt::write(&mut capped, args);
    capped.out
}

struct Bridge;

impl log::Log for Bridge {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Error && reported_target(metadata.target())
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.enabled(record.metadata()) || quiet() {
            return;
        }
        let Some(p) = PROCESS.get() else { return };
        let text = capped(format_args!("{}: {}", record.target(), record.args()), LINE_KEEP);
        p.note(Note::Line(TrailLine { at: crate::now_utc_iso(), level: Severity::Error, text: text.clone(), offset_ms: None, at_ms: now_ms() }, Instant::now()));
        if beside_only(&text) {
            return;
        }
        p.note(Note::Report(Box::new(raw(Severity::Error, Kind::Log, record.target().to_string(), text, format!("{} · {}", p.role, record.target())))));
    }

    fn flush(&self) {}
}

/// The other crates' lines (the `log` facade) go to [`reported_target`]'s filter from now on: errors only. Once, in `main`.
pub fn bridge_logs() {
    static BRIDGE: Bridge = Bridge;
    if log::set_logger(&BRIDGE).is_ok() {
        log::set_max_level(log::LevelFilter::Error);
    }
}

/// The reason of a reconstruction's failure, out of a closed list, from what the worker said (its message is translated and
/// may name folders, worlds and captures: only the kinds and codes of the errors under it are looked at).
pub fn reconstruction_reason(message: &str) -> &'static str {
    let m = message.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| m.contains(w));
    if has(&["outofmemory", "out of memory", "out_of_memory", "e_outofmemory"]) {
        "gpu out of memory" // i18n: not shown (a diagnostics event)
    } else if has(&["device lost", "devicelost", "device_lost", "dxgi_error_device_removed", "device removed"]) {
        "gpu device lost" // i18n: not shown (a diagnostics event)
    } else if has(&["adapter", "no gpu", "requestadapter"]) {
        "no usable gpu" // i18n: not shown (a diagnostics event)
    } else if has(&["storagefull", "os error 112", "no space", "disk full", "os error 28"]) {
        "disk full" // i18n: not shown (a diagnostics event)
    } else if has(&["permissiondenied", "os error 5)", "os error 5 ", "access is denied", "os error 13"]) {
        "access denied" // i18n: not shown (a diagnostics event)
    } else if has(&["notfound", "os error 2)", "os error 3)", "os error 2 ", "os error 3 "]) {
        "a file was missing" // i18n: not shown (a diagnostics event)
    } else if has(&["keyframe"]) {
        "no keyframes" // i18n: not shown (a diagnostics event)
    } else {
        "other" // i18n: not shown (a diagnostics event)
    }
}

// A process's collecting.

/// What a process's diagnostics thread does with what its process logs: the trail, the folds, the masking, the queue. Each line
/// and report is kept only under the consent the shared state says now ([`spool::state`], by its id: what was made before this collector saw it is another's); a new generation empties the
/// trail.
pub struct Collector {
    dir: PathBuf,
    session: String,
    role: String,
    trail: Arc<Mutex<VecDeque<TrailLine>>>,
    /// The consent the trail's lines were kept under (read by the panic hook).
    trail_consent: Arc<Mutex<u128>>,
    generation: u128,
    /// When this collector first saw the consent it holds (steady clock): what was made before is another consent's.
    since: Instant,
    folds: HashMap<String, i64>,
    masker: Option<(Arc<Masker>, Instant, u64, Option<String>)>,
    /// A fixed masking (tests): never read again from this computer.
    fixed: Option<Arc<Masker>>,
}

impl Collector {
    pub fn new(dir: PathBuf, session: String, role: String, trail: Arc<Mutex<VecDeque<TrailLine>>>) -> Self {
        Self { dir, session, role, trail, trail_consent: Arc::new(Mutex::new(0)), generation: 0, since: Instant::now(), folds: HashMap::new(), masker: None, fixed: None }
    }

    /// With `masker` for every report (tests).
    pub fn with_masker(mut self, masker: Masker) -> Self {
        self.fixed = Some(Arc::new(masker));
        self
    }

    /// The consent now (off as soon as this process or the disk says so, [`spool::state`]); a new one empties the trail and the
    /// folds, and what was made before it is not kept.
    pub(crate) fn consent(&mut self) -> spool::State {
        let state = spool::state(&self.dir);
        if state.generation != self.generation {
            self.generation = state.generation;
            self.since = Instant::now();
            self.trail.locked().clear();
            *self.trail_consent.locked() = state.generation;
            self.folds.clear();
        }
        state
    }

    /// `line`, made at `made` (this process's steady clock), kept for the trail if the consent holds and it was made under it.
    pub fn line(&mut self, line: TrailLine, made: Instant) {
        let state = self.consent();
        if !state.on || made < self.since {
            return;
        }
        let mut trail = self.trail.locked();
        if line.at_ms > 0 {
            while trail.front().is_some_and(|old| old.at_ms > 0 && line.at_ms.saturating_sub(old.at_ms) > TRAIL_WINDOW_MS) {
                trail.pop_front();
            }
        }
        if trail.len() >= TRAIL_MAX {
            trail.pop_front();
        }
        trail.push_back(line);
    }

    /// `raw` masked and queued, if the consent holds, it was made under it, and this process did not queue the same problem
    /// within the hour. Info-level reports are never queued or uploaded (they stay in the trail ring carried on warnings/errors).
    /// Marked as queued only once it is on disk. `_lost`: notes this process lost: not said (a count may span consents).
    pub fn report(&mut self, raw: Raw, _lost: u64) -> std::io::Result<bool> {
        if raw.severity == Severity::Info {
            return Ok(false);
        }
        let state = self.consent();
        if !state.on || raw.made < self.since {
            return Ok(false);
        }
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        self.folds.retain(|_, at| now - *at < REPEAT_SECONDS && *at <= now + 60);
        let key = signature_key(raw.severity, raw.kind, &raw.message);
        if self.folds.contains_key(&key) {
            return Ok(false);
        }
        let env = env_now();
        let account = if self.fixed.is_some() { None } else { account_now(&env) };
        let masker = self.masker(&account);
        let trail: Vec<TrailLine> = self
            .trail
            .locked()
            .iter()
            .filter(|l| raw.at_ms == 0 || l.at_ms == 0 || raw.at_ms.saturating_sub(l.at_ms) <= TRAIL_WINDOW_MS)
            .cloned()
            .collect();
        let mut report = made(&masker, raw, &self.session, &trail);
        report.generation = state.generation;
        report.env = env;
        report.account = account.clone();
        *ACCOUNT.locked() = account;
        let kept = spool::append(&self.dir, &report, Duration::from_secs(2))?;
        if kept {
            if self.folds.len() >= 256 {
                if let Some(oldest) = self.folds.iter().min_by_key(|(_, at)| **at).map(|(k, _)| k.clone()) {
                    self.folds.remove(&oldest);
                }
            }
            self.folds.insert(key, now);
        }
        Ok(kept)
    }

    fn masker(&mut self, account: &Option<String>) -> Arc<Masker> {
        if let Some(fixed) = &self.fixed {
            return fixed.clone();
        }
        let changed = NAMES_CHANGED.load(Ordering::Relaxed);
        let stale = self.masker.as_ref().is_none_or(|(_, at, seen, who)| at.elapsed() >= IDENTITY_EVERY || *seen != changed || who != account);
        if stale {
            self.masker = Some((Arc::new(Masker::new(&identity())), Instant::now(), changed, account.clone()));
        }
        self.masker.as_ref().map(|m| m.0.clone()).unwrap_or_else(|| Arc::new(Masker::new(&basic_identity())))
    }

    pub fn role(&self) -> &str {
        &self.role
    }
}

/// How often the collector looks at the consent while nothing comes: a new one is seen within this, and only what was made
/// before it was seen is not kept.
const CONSENT_LOOK: Duration = Duration::from_millis(200);

fn consent_interval(watched: bool) -> Duration {
    if watched { Duration::from_secs(10) } else { CONSENT_LOOK }
}

fn work(rx: &Receiver<Note>, collector: &mut Collector, consent_watched: bool) {
    loop {
        let note = match rx.recv_timeout(consent_interval(consent_watched)) {
            Ok(note) => note,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                collector.consent();
                continue;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match note {
            Note::Line(line, made) => collector.line(line, made),
            Note::Report(raw) => {
                let lost = PROCESS.get().map_or(0, |p| p.lost.swap(0, Ordering::Relaxed));
                let _ = collector.report(*raw, lost);
            }
            #[cfg(any(windows, target_os = "macos"))]
            Note::Consent => {
                collector.consent();
            }
        }));
    }
}

/// What makes two reports the same problem: their severity and kind, and the message without what varies between two lines of
/// one problem (numbers, ids, quoted text); an event's words as they are.
pub fn signature_key(severity: Severity, kind: Kind, message: &str) -> String {
    let words = if kind == Kind::Event { message.to_string() } else { signature(message) };
    format!("{severity:?}|{kind:?}|{words}")
}

/// A message with what varies between two logs of the same problem left out: numbers, ids and quoted text (the Unity tools'
/// `IssueReportQueue.Signature`).
pub fn signature(message: &str) -> String {
    static VARIABLE: OnceLock<regex::Regex> = OnceLock::new();
    let variable = VARIABLE.get_or_init(|| {
        regex::Regex::new("(?i)\u{201C}[^\u{201D}]*\u{201D}|\"[^\"]*\"|'[^'\\s][^']*'|\\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\\b|\\b[0-9a-f]{6,}\\b|\\d+(?:\\.\\d+)?").expect("the signature's rule") // i18n: not shown
    });
    let head = mask::cut(message, 400);
    variable
        .replace_all(&head, |c: &regex::Captures<'_>| {
            let m = &c[0];
            // A run of hex letters alone ("deadbeef", "facade") is a word, not an id.
            let hex_word = m.len() >= 6 && m.bytes().all(|b| b.is_ascii_hexdigit()) && !m.bytes().any(|b| b.is_ascii_digit());
            if hex_word {
                m.to_string()
            } else {
                "#".to_string()
            }
        })
        .into_owned()
}

/// A problem the person tells of themselves (the bug at the top of the menus): `message`, with this process's last lines, masked and cut as every
/// report is. A warning by name: it is one to look at, and the server keeps no line under one. It waits in no queue: [`send::problem`] sends it at once.
pub fn problem(message: String) -> Waiting {
    let (session, role, trail) = here_now();
    let mut report = made(&Masker::new(&identity()), raw(Severity::Warn, Kind::Log, PROBLEM.to_string(), message, role), &session, &trail);
    report.env = env_now();
    report.account = account_now(&report.env);
    report
}

/// This process's run, its role, and its last lines.
fn here_now() -> (String, String, Vec<TrailLine>) {
    match PROCESS.get() {
        Some(p) => (p.session.clone(), p.role.clone(), p.trail.locked().iter().cloned().collect::<Vec<_>>()),
        None => (uuid::Uuid::new_v4().simple().to_string(), String::new(), Vec::new()),
    }
}

/// The error type of a report the person sent themselves.
pub const PROBLEM: &str = "ProblemReport";

/// `raw` masked and cut, as it waits to be sent (its generation, environment and account set by its collector).
pub fn made(masker: &Masker, raw: Raw, session: &str, trail: &[TrailLine]) -> Waiting {
    let trail = raw.trail.as_deref().unwrap_or(trail);
    let start = trail.len().saturating_sub(TRAIL_MAX);
    Waiting {
        id: uuid::Uuid::new_v4().simple().to_string(),
        at: raw.at,
        message: masker.redact(&keep(&raw.message, MESSAGE_KEEP), MESSAGE_MAX),
        severity: raw.severity,
        error_type: masker.redact(&raw.error_type, 200),
        stack_trace: masker.redact(&keep(&short_paths(&raw.stack), STACK_KEEP), STACK_MAX),
        kind: raw.kind,
        session: raw.session.unwrap_or_else(|| session.to_string()),
        tool_version: raw.version.unwrap_or_else(|| crate::app_version().to_string()),
        trail: trail[start..]
            .iter()
            .map(|l| TrailLine {
                at: l.at.clone(),
                level: l.level,
                text: masker.redact(&keep(&l.text, LINE_KEEP), TRAIL_TEXT_MAX),
                offset_ms: l.offset_ms.or_else(|| (raw.at_ms > 0 && l.at_ms > 0).then(|| (l.at_ms as i64).saturating_sub(raw.at_ms as i64))),
                at_ms: l.at_ms,
            })
            .collect(),
        generation: 0,
        env: String::new(),
        account: None,
        attempts: 0,
        next_at: 0,
    }
}

/// A text's source files from their crate on (see [`short_path`]), for the stacks the app writes itself.
pub fn short_paths(text: &str) -> String {
    static ROOTS: OnceLock<regex::Regex> = OnceLock::new();
    let roots = ROOTS.get_or_init(|| {
        regex::Regex::new(
            r"(?i)(?:[a-z]:)?[\\/][^\r\n:]*?[\\/](?:crates|registry[\\/]src[\\/][^\\/\r\n]+|git[\\/]checkouts[\\/][^\\/\r\n]+|rustc[\\/][0-9a-f]{6,})[\\/]",
        )
        .expect("the backtrace's rule") // i18n: not shown
    });
    roots.replace_all(text, "").into_owned()
}

/// Who and where this computer's reports are made: its user's folder and names, the Orbiters server, the signed-in member's
/// credential and name, the names the app knows now ([`set_names`]).
pub(crate) fn identity() -> Identity {
    let mut identity = basic_identity();
    let server = crate::account::Server::current();
    if let Some(account) = crate::account::read(server) {
        identity.secrets.push(account.token);
        identity.names.extend(account.username);
    }
    let names = NAMES.locked();
    identity.names.extend(names.values().flatten().cloned());
    identity
}

/// [`identity`] without what takes reading a file.
pub(crate) fn basic_identity() -> Identity {
    let host = crate::account::Server::current().api().split("://").nth(1).and_then(|r| r.split(['/', ':']).next()).map(str::to_string);
    Identity {
        user_folder: orbiters_home::home_dir().map(|h| h.to_string_lossy().into_owned()),
        user_name: std::env::var("USERNAME").or_else(|_| std::env::var("USER")).ok(),
        computer_name: computer_name(),
        api_host: host,
        secrets: Vec::new(),
        names: Vec::new(),
    }
}

fn computer_name() -> Option<String> {
    if let Ok(name) = std::env::var("COMPUTERNAME") {
        return Some(name);
    }
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut buffer = [0u8; 256];
        // SAFETY: the buffer and its length, as gethostname asks.
        if unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) } == 0 {
            let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
            let name = String::from_utf8_lossy(&buffer[..end]).into_owned();
            return Some(name.trim_end_matches(".local").to_string()).filter(|n| !n.is_empty());
        }
    }
    std::env::var("HOSTNAME").ok()
}

// A run that ended without quitting.

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Running {
    pub session: String,
    pub version: String,
    /// When it started, and when the computer had started (seconds since 1970): a run of another start of the computer was ended
    /// by its shutdown, not by a crash. A run that turned diagnostics on has started then (nothing of before it is its).
    pub started: i64,
    pub boot: i64,
    /// The sign-in session of the person on the computer (Windows' logon id): a run of another sign-in was ended by its sign-out.
    #[serde(default)]
    pub logon: Option<String>,
    /// Its last sign of life (seconds since 1970; 0 before its first), rewritten every [`ended::ALIVE_EVERY`], with its own
    /// memory then; and whether it was the installed app (batch 1214: what a report of its end says, [`ended::why`]).
    #[serde(default)]
    pub alive: i64,
    #[serde(default)]
    pub memory_mb: Option<u64>,
    /// What Windows could still give programs then, and the most it can (MB).
    #[serde(default)]
    pub left_mb: Option<u64>,
    #[serde(default)]
    pub limit_mb: Option<u64>,
    /// Who held it then, where little was left.
    #[serde(default)]
    pub holders: Option<holders::Holders>,
    #[serde(default)]
    pub installed: Option<bool>,
    /// The consent the mark was made under ([`spool::State::generation`]): a mark of another is never reported (a mark of a
    /// build before this field: 0, never).
    #[serde(default)]
    pub generation: u128,
    /// The error the service stopped on, its kinds and codes ([`ended_on_error`]).
    #[serde(default)]
    pub error: Option<String>,
    /// Its process id (0: a build before this field), for Windows' own entry of its crash ([`crash_log`]).
    #[serde(default)]
    pub pid: u32,
}

/// Whether a mark left by `before` says its run ended without quitting, seen from a start at `boot` in sign-in `logon`.
pub(crate) fn ended_badly(before: &Running, session: &str, boot: Option<i64>, logon: Option<&str>) -> bool {
    let same_boot = boot.is_some_and(|b| (b - before.boot).abs() < 300);
    let same_logon = match (logon, before.logon.as_deref()) {
        (Some(now), Some(then)) => now == then,
        (Some(_), None) => false,
        (None, _) => true,
    };
    same_boot && same_logon && before.session != session
}

/// The service's run as its mark and its crash record say it, following the person's consent (Astra 1214 #1): while
/// diagnostics are on, the mark of this generation is on disk and the record armed; off, neither is there and nothing is
/// written; turned on again, a new mark starts then (nothing of before it: no sign of life, no memory, no line).
pub(crate) struct Run {
    dir: PathBuf,
    mark: Running,
    /// The mark is on disk (diagnostics on).
    marked: bool,
    /// Quit: nothing is written again.
    closed: bool,
    /// The crash record is armed with the mark (the service; never a test in its own process).
    arms: bool,
}

const RUNNING: &str = "service-running.json";
#[cfg_attr(not(windows), allow(dead_code))]
mod holders;
pub use holders::programs_are;
#[cfg(any(windows, target_os = "macos", test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod around;
#[cfg(any(windows, target_os = "macos", test))]
mod unseen;
#[cfg(any(windows, target_os = "macos", test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod crash_log;
#[cfg(target_os = "macos")]
mod mac_crash;
#[cfg(windows)]
pub use crash_log::Recorded;
#[cfg(windows)]
pub mod witness;

impl Run {
    pub(crate) fn new(dir: PathBuf, session: String, boot: Option<i64>, logon: Option<String>) -> Self {
        let mark = Running {
            session,
            version: crate::app_version().to_string(),
            started: 0,
            boot: boot.unwrap_or(0),
            logon,
            alive: 0,
            memory_mb: None,
            left_mb: None,
            limit_mb: None,
            holders: None,
            installed: None,
            generation: 0,
            error: None,
            pid: std::process::id(),
        };
        Self { dir, mark, marked: false, closed: false, arms: false }
    }

    /// Follows consent `state`, seen at `now` (seconds since 1970).
    pub(crate) fn follow(&mut self, state: spool::State, now: i64) {
        if self.closed {
            return;
        }
        if !state.on {
            self.unmark();
            return;
        }
        if self.marked && self.mark.generation == state.generation {
            return;
        }
        // The log says from where the lines are this consent's and this run's ([`consent_marker`]): what an unclean end of it
        // carries starts there, in the order of the file, whatever their times.
        crate::app_log::marker(&consent_marker(state.generation, &self.mark.session));
        self.mark = Running {
            started: now,
            alive: 0,
            memory_mb: None,
            left_mb: None,
            limit_mb: None,
            holders: None,
            installed: ended::installed(),
            generation: state.generation,
            error: None,
            ..self.mark.clone()
        };
        self.marked = put_mark(&self.dir, &self.mark, "tmp").is_ok();
        if self.marked && self.arms {
            if let Some(session) = ended::session_bytes(&self.mark.session) {
                let _ = ended::arm(&self.dir, session, ended::record_generation(state.generation));
            }
        }
    }

    fn unmark(&mut self) {
        if self.arms {
            ended::disarm();
        }
        remove_marks(&self.dir);
        self.marked = false;
    }

    /// A quit: the mark and the record go, and nothing is written again.
    pub(crate) fn close(&mut self) {
        self.unmark();
        self.closed = true;
    }
}

/// The mark written whole beside (`.<tmp>`), then named: no flush (a sign of life is worth no wait on the disk).
fn put_mark(dir: &Path, mark: &Running, tmp: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(RUNNING);
    let beside = dir.join(format!("{RUNNING}.{tmp}"));
    std::fs::write(&beside, serde_json::to_vec(mark)?)?;
    std::fs::rename(&beside, &path)
}

/// The mark and what its writes leave beside it: gone.
fn remove_marks(dir: &Path) {
    for name in [RUNNING, ALIVE, MARK_TMP, "service-exit.json"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// Where a sign of life is written before it is named the mark, and where a new mark is.
const ALIVE: &str = "service-running.json.alive";
const MARK_TMP: &str = "service-running.json.tmp";

/// The line of the log from which the lines are consent `generation`'s and run `session`'s (written in the service's own
/// order, after all it said before).
pub(crate) fn consent_marker(generation: u128, session: &str) -> String {
    format!("diagnostics: reports from here (consent {generation:032x}, run {session})") // i18n: not shown (the log)
}

/// The line of the log a start of the service begins with ([`start`]): an unclean end's lines stop at the one that reports it.
pub(crate) fn run_marker(session: &str) -> String {
    format!("diagnostics: run {session} starts") // i18n: not shown (the log)
}

/// The service's run, once [`service_started`].
static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// A sign of life of the run in `cell` at `now` ([`beat_with`]).
pub(crate) fn beat(cell: &Mutex<Option<Run>>, now: i64, memory: impl FnOnce() -> Option<u64>) -> bool {
    beat_with(cell, now, memory, || {})
}

/// A sign of life of the run in `cell` at `now` (second look E): the run and its consent taken first, then its memory
/// sampled (`sample`) and the sign written beside the mark, outside the lock (a slow disk never holds a quit or a change of
/// consent); then (`before_publish` in between, for the tests), under the lock, it becomes the mark only if the run is still
/// marked by that very consent and start, and the consent still holds; else it is deleted. `false`: the run is over.
pub(crate) fn beat_with(cell: &Mutex<Option<Run>>, now: i64, sample: impl FnOnce() -> Option<u64>, before_publish: impl FnOnce()) -> bool {
    let (dir, mut mark) = {
        let run = cell.locked();
        match run.as_ref() {
            None => return false,
            Some(run) if run.closed => return false,
            Some(run) if !run.marked => return true,
            Some(run) => (run.dir.clone(), run.mark.clone()),
        }
    };
    mark.alive = now;
    mark.memory_mb = sample();
    let computer = ended::computer_mb();
    (mark.left_mb, mark.limit_mb) = computer.unzip();
    mark.holders = computer.and_then(|(left, limit)| holders::where_little_is_left(left, limit));
    let staged = dir.join(ALIVE);
    let written = serde_json::to_vec(&mark).is_ok_and(|bytes| std::fs::write(&staged, bytes).is_ok());
    before_publish();
    let mut run = cell.locked();
    let Some(run) = run.as_mut() else {
        let _ = std::fs::remove_file(&staged);
        return false;
    };
    let consent = spool::state(&dir);
    let same = !run.closed && run.marked && run.mark.generation == mark.generation && run.mark.started == mark.started;
    if written && same && consent.on && consent.generation == mark.generation && std::fs::rename(&staged, dir.join(RUNNING)).is_ok() {
        run.mark.alive = mark.alive;
        run.mark.memory_mb = mark.memory_mb;
        (run.mark.left_mb, run.mark.limit_mb) = (mark.left_mb, mark.limit_mb);
        run.mark.holders = mark.holders;
    } else {
        let _ = std::fs::remove_file(&staged);
    }
    !run.closed
}

/// The report of `before`, a run that ended without quitting, if what it left is the consent `state`'s now: its mark of this
/// very consent (never one made while off or before the last turn on), its crash record if it is that run's and consent's,
/// its panic (of that consent, [`ended::panic_of`]), and `lines`: its lines of the log after its consent's marker
/// ([`trail_after_marker`]).
pub(crate) fn unclean_report(
    before: Running,
    state: spool::State,
    record: Option<ended::Record>,
    panic: Option<(String, String, bool)>,
    lines: Vec<TrailLine>,
    now: i64,
) -> Option<Raw> {
    if !state.on || before.generation == 0 || before.generation != state.generation {
        return None;
    }
    let record = record.filter(|r| r.is_of(&before));
    let trail = lines;
    let panic = panic.as_ref().map(|(place, message, fatal)| ended::Panic { place, message, fatal: *fatal });
    let why = ended::why(&before, record.as_ref(), panic, now);
    let mut raw = raw(Severity::Warn, Kind::Log, "unclean-exit".into(), why.message, why.facts);
    raw.session = Some(before.session);
    raw.version = Some(before.version);
    raw.trail = Some(trail);
    Some(raw)
}

/// The report `raw` with the `crash` macOS wrote of that run: its cause where the run left none itself (`known`), else a fact beside.
#[cfg(target_os = "macos")]
pub(crate) fn with_mac_crash(mut raw: Raw, known: bool, crash: Option<String>) -> Raw {
    match crash {
        Some(crash) if known => raw.stack.push_str(&format!(" · macOS recorded a crash of it: {crash}")), // i18n: not shown (a report)
        Some(crash) => raw.message = format!("The previous run of the app crashed: {crash}."), // i18n: not shown (a report)
        None => raw.stack.push_str(" · macOS recorded no crash of it"), // i18n: not shown (a report)
    }
    raw
}

/// The service is the app's (the single instance): a run of before that left its mark ended without quitting (a crash, an
/// error, ended from outside) in this very start and sign-in of the computer, and is reported now if diagnostics were on for
/// it and still are, with the last lines of the app's log from that run. This run leaves its own mark while diagnostics are
/// on, until [`closing`]. An end that points at nothing of the app is no report: `counted` gets its name, for the usage statistics
/// ([`unseen`]).
pub fn service_started(logs: &Path, counted: impl Fn(&'static str) + Send + 'static) {
    let Some(p) = PROCESS.get().filter(|p| p.role == "service") else { return };
    let path = p.dir.join(RUNNING);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let boot = boot_time(now);
    let logon = logon_session();
    let state = spool::state(&p.dir);
    // What a crash of the run before left (it is that run's alone: read and gone, reported or not).
    let record = ended::take_crash_record(&p.dir);
    if let Some(before) = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice::<Running>(&b).ok()) {
        if ended_badly(&before, &p.session, boot, logon.as_deref()) {
            let lines = trail_after_marker(&crate::app_log::all_lines(logs), &before, &p.session, TRAIL_MAX);
            let panic = ended::panic_of(&p.dir, &before.session, before.generation);
            #[cfg(windows)]
            let (witnessed, gone) = (witness::read(&p.dir, &before), witness::seen_at(&p.dir));
            #[cfg(windows)]
            // Windows' logs are asked beside the start: they may take their time, and the report waits for nobody.
            let _ = std::thread::Builder::new().name("unclean-exit".into()).spawn(move || {
                let (record, lived_through) = ended::blamed(record.filter(|r| r.is_of(&before)), witnessed);
                // (a crash at an address of no module: Windows knows which library was there before it was unloaded)
                let nameless = record.is_none_or(|r| r.refused.is_none() && r.module == ended::Module::None);
                let logged = if nameless { crash_log::of(&before, now) } else { crash_log::Looked::default() };
                let around = around::of(&before, now);
                let record = match logged.entry.as_ref().filter(|l| record.is_none_or(|r| r.code == l.code && l.module != ended::Module::External)) {
                    Some(entry) => entry.record(&before).map(|r| ended::Record { caller: record.and_then(|r| r.caller), ..r }),
                    None => record,
                };
                let quiet = before.error.is_none() && record.is_none() && panic.as_ref().is_none_or(|p| !p.2);
                if let Some(how) = around.ended_with_windows(&before, witnessed).filter(|_| quiet) {
                    crate::log_info!("the run before ended with Windows ({how}): not reported", how = crate::app_log::Word(how)); // i18n: not shown (the log)
                    return;
                }
                // Nothing of its own says why it ended: what is around it does, or it is a number.
                let unseen = (quiet && logged.entry.is_none())
                    .then(|| unseen::of(&before, witnessed, gone.filter(|_| witnessed.is_some()), &lines, &around, now, crate::app_version()));
                if let Some(unseen::Unseen::Counted(how)) = unseen {
                    crate::log_info!("the run before ended from outside ({how}): counted, not reported", how = crate::app_log::Word(how)); // i18n: not shown (the log)
                    counted(how);
                    return;
                }
                let mut said = around.said(&before);
                if before.version != crate::app_version() {
                    said.push(format!("found by a start of version {}", crate::app_version())); // i18n: not shown (a report)
                }
                if let Some(raw) = unclean_report(before, state, record, panic, lines, now) {
                    let mut raw = witness::annotate(raw, witnessed, &logged);
                    if let Some(unseen::Unseen::Cause(cause)) = unseen {
                        raw.message = cause;
                    }
                    for fact in lived_through.into_iter().chain(said) {
                        raw.stack.push_str(&format!(" · {fact}"));
                    }
                    p.note(Note::Report(Box::new(raw)));
                }
            });
            // macOS's own report of a crash is waited for beside the start.
            #[cfg(target_os = "macos")]
            let _ = std::thread::Builder::new().name("unclean-exit".into()).spawn(move || {
                let (pid, started, known) = (before.pid, before.started, before.error.is_some() || panic.as_ref().is_some_and(|p| p.2));
                let crash = mac_crash::of(pid, started);
                let unseen = (!known && record.is_none() && crash.is_none()).then(|| unseen::of(&before, None, None, &lines, &around::Around::default(), now, crate::app_version()));
                if let Some(unseen::Unseen::Counted(how)) = unseen {
                    crate::log_info!("the run before ended from outside ({how}): counted, not reported", how = crate::app_log::Word(how)); // i18n: not shown (the log)
                    counted(how);
                    return;
                }
                let Some(raw) = unclean_report(before, state, record, panic, lines, now) else { return };
                let mut raw = with_mac_crash(raw, known, crash);
                if let Some(unseen::Unseen::Cause(cause)) = unseen {
                    raw.message = cause;
                }
                p.note(Note::Report(Box::new(raw)));
            });
            #[cfg(not(any(windows, target_os = "macos")))]
            let _ = &counted;
            #[cfg(not(any(windows, target_os = "macos")))]
            if let Some(raw) = unclean_report(before, state, record, panic, lines, now) {
                p.note(Note::Report(Box::new(raw)));
            }
        }
    }
    remove_marks(&p.dir);
    let mut run = Run::new(p.dir.clone(), p.session.clone(), boot, logon);
    run.arms = true;
    run.follow(state, now);
    *RUN.locked() = Some(run);
    // Its sign of life, until it quits.
    let _ = std::thread::Builder::new().name("diagnostics-alive".into()).spawn(move || loop {
        std::thread::sleep(ended::ALIVE_EVERY);
        // Modules loaded since (a driver, SteamVR's) are named by a crash in them from now on.
        ended::refresh_modules();
        if !beat(&RUN, time::OffsetDateTime::now_utc().unix_timestamp(), ended::memory_mb) {
            return;
        }
        // A record its run could not let go of while it was being written is let go of now.
        ended::retry_cleanup();
        if let Some((times, longest)) = ended::memory_waits() {
            crate::log_info!("memory: Windows refused the app some {times} times, and gave it {longest} ms later at most", times = times, longest = longest); // i18n: not shown (the log)
        }
    });
}

/// The service quits on purpose (Quit, an update's restart): its run ended as it should.
pub fn closing() {
    if let Some(run) = RUN.locked().as_mut() {
        run.close();
    }
}

/// Test-only guard that writes a real running mark (`service-running.json`) into `dir` and installs it into the
/// process's [`RUN`] slot so integration tests can verify [`closing`] removes the mark synchronously.
#[cfg(feature = "test-support")]
pub struct TestRun {
    dir: PathBuf,
    _guard: std::sync::MutexGuard<'static, ()>,
}

#[cfg(feature = "test-support")]
impl TestRun {
    pub fn arm(dir: &Path) -> Self {
        static TEST_RUN_LOCK: Mutex<()> = Mutex::new(());
        let guard = TEST_RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let mut run = Run::new(dir.to_path_buf(), uuid::Uuid::new_v4().simple().to_string(), boot_time(now), logon_session());
        run.arms = false;
        run.follow(spool::State { on: true, generation: 1, ..spool::State::default() }, now);
        *RUN.locked() = Some(run);
        Self { dir: dir.to_path_buf(), _guard: guard }
    }

    pub fn mark_exists(&self) -> bool {
        self.dir.join(RUNNING).is_file()
    }
}

#[cfg(feature = "test-support")]
impl Drop for TestRun {
    fn drop(&mut self) {
        if let Some(mut run) = RUN.locked().take() {
            run.unmark();
        }
    }
}

/// The service stops on `e`, returned to `main` (a start that could not be made, the tray's loop): the run's mark says so, by
/// its kinds and codes, so that the next start reports it as what it is.
pub fn ended_on_error(e: &anyhow::Error) {
    use crate::app_log::Plain as _;
    if let Some(run) = RUN.locked().as_mut().filter(|r| r.marked && !r.closed) {
        run.mark.error = Some(keep(&e.plain(), 200));
        let _ = put_mark(&run.dir, &run.mark, "tmp");
    }
}

/// The words of a trail's line for another start that found the run there.
const OPENED_AGAIN: &str = "service the app was started again"; // i18n: not shown (a report)
/// What such a start says itself where it asked the run for nothing. It is the same line in a trail (60666 read as an app opened in vain).
pub const HIDDEN_START: &str = "a hidden start beside the app that runs: it is asked for nothing"; // i18n: not shown (the log)
/// How the service's line begins about a window that is up, and what is in it of one nobody sees.
pub const WINDOW_STANDS: &str = "the window stands"; // i18n: not shown (the log)
pub const WINDOW_BEHIND: &str = "behind other windows"; // i18n: not shown (the log)

/// The trail of `before`'s unclean end in `lines` (the app's log, the oldest first): the service's lines after the last marker
/// of its consent and run ([`consent_marker`]), in the order of the file whatever their times, up to the start of the run that
/// reports it, `now` ([`run_marker`]), the newest `most` of them. No marker: nothing (second look C).
///
/// Another start between the two is one that found `before` running and left (the person opened the app again, SteamVR started it), or
/// one that installed an update first: it is a line of the trail. The trail used to end there, hours before the end (production 2026-12: 9 of 40 reports).
pub(crate) fn trail_after_marker(lines: &[String], before: &Running, now: &str, most: usize) -> Vec<TrailLine> {
    let marker = consent_marker(before.generation, &before.session);
    let words = |l: &String| -> Option<(String, String)> {
        let mut parts = l.splitn(4, ' ');
        let (_, _, role, words) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
        Some((role.to_string(), words.to_string()))
    };
    let Some(from) = lines.iter().rposition(|l| words(l).is_some_and(|(role, w)| role == "service" && w == marker)) else { return Vec::new() };
    let mut out = Vec::new();
    for line in &lines[from + 1..] {
        let Some((role, w)) = words(line) else { continue };
        if role != "service" {
            continue;
        }
        if w == run_marker(now) {
            break;
        }
        if w.starts_with("diagnostics: run ") && w.ends_with(" starts") {
            if let Some(mut line) = trail_line(line) {
                line.text = OPENED_AGAIN.into();
                out.push(line);
            }
            continue;
        }
        if w.starts_with("diagnostics: reports from here") {
            continue;
        }
        if let Some(line) = trail_line(line) {
            out.push(line);
        }
    }
    let cut = out.len().saturating_sub(most);
    out.split_off(cut)
}

/// `<at> <level> <role> <words>`, a line of the app's log, as a trail's line.
fn trail_line(line: &str) -> Option<TrailLine> {
    let mut parts = line.splitn(3, ' ');
    let at = parts.next()?.to_string();
    let level = match parts.next()? {
        "error" => Severity::Error,
        "warn" => Severity::Warn,
        _ => Severity::Info,
    };
    let at_ms =
        time::OffsetDateTime::parse(&at, &time::format_description::well_known::Rfc3339).map_or(0, |t| (t.unix_timestamp_nanos() / 1_000_000).max(0) as u64);
    Some(TrailLine { at, level, text: parts.next()?.to_string(), offset_ms: None, at_ms })
}

/// When the computer started (seconds since 1970), roughly.
fn boot_time(now: i64) -> Option<i64> {
    uptime().map(|up| now - up.as_secs() as i64)
}

#[cfg(windows)]
pub(crate) fn uptime() -> Option<Duration> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount64() -> u64;
    }
    // SAFETY: no arguments, no state.
    Some(Duration::from_millis(unsafe { GetTickCount64() }))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub(crate) fn uptime() -> Option<Duration> {
    #[cfg(target_os = "linux")]
    let clock = libc::CLOCK_BOOTTIME;
    #[cfg(target_os = "macos")]
    let clock = libc::CLOCK_MONOTONIC;
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a timespec of ours for the clock to fill.
    (unsafe { libc::clock_gettime(clock, &mut t) } == 0).then(|| Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
pub(crate) fn uptime() -> Option<Duration> {
    None
}

/// Windows' id of the person's sign-in (the logon session of this process's token, `TOKEN_STATISTICS.AuthenticationId`): a
/// sign-out and a sign-in give another one. Elsewhere none (a run is told apart by the computer's start alone).
#[cfg(windows)]
pub(crate) fn logon_session() -> Option<String> {
    use std::ffi::c_void;
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: i32, info: *mut c_void, length: u32, returned: *mut u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_STATISTICS: i32 = 10;
    let mut token: *mut c_void = std::ptr::null_mut();
    // SAFETY: this process's own pseudo-handle and a handle of ours, closed below.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    // TOKEN_STATISTICS is 56 bytes; AuthenticationId (a LUID) is its bytes 8 to 16.
    let mut stats = [0u64; 8];
    let mut returned = 0u32;
    // SAFETY: a buffer of ours, aligned and large enough, with its size.
    let ok = unsafe { GetTokenInformation(token, TOKEN_STATISTICS, stats.as_mut_ptr().cast(), std::mem::size_of_val(&stats) as u32, &mut returned) } != 0;
    // SAFETY: the token opened above.
    unsafe { CloseHandle(token) };
    ok.then(|| format!("{:016x}", stats[1]))
}

/// (macOS numbers each sign-in, its audit session: `launchctl print gui/<user>` says the same one.)
#[cfg(target_os = "macos")]
pub(crate) fn logon_session() -> Option<String> {
    /// `auditinfo_addr` of <bsm/audit.h>: the user, a mask of two, the terminal (a number, a kind, an address of four), the session, flags.
    #[repr(C)]
    #[derive(Default)]
    struct AuditInfo {
        user: u32,
        mask: [u32; 2],
        terminal: [u32; 6],
        session: i32,
        flags: u64,
    }
    unsafe extern "C" {
        fn getaudit_addr(info: *mut AuditInfo, size: i32) -> i32;
    }
    let mut info = AuditInfo::default();
    // SAFETY: a query about this process into a structure of ours, its size passed.
    let ok = unsafe { getaudit_addr(&mut info, std::mem::size_of::<AuditInfo>() as i32) } == 0;
    (ok && info.session > 0).then(|| format!("{:016x}", info.session))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(crate) fn logon_session() -> Option<String> {
    None
}

#[cfg(test)]
mod tests;
