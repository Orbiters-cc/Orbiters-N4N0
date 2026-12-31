//! The app's own log (XCT-27): what went wrong in the service, the window, the overlay and the workers, on this computer
//! alone. An installed Windows build has no stderr; before this, whatever was written there was nowhere.
//!
//! **What it holds**, and never more: when, which process and component, the words of the app's own message, error kinds
//! and codes, counts, and files by their place in the app's own folders. **What it never holds**: tokens, cookies, account
//! names and ids, friends' and worlds' names, anything anyone wrote, VRChat's own log lines, a person's paths, the query of
//! a URL. It is held by how a line is made, not by searching for what must not be there: the file gets the message as it
//! stands in the source and, for each value in it, only what its *type* is known to say ([`Plain`]: numbers, durations,
//! error kinds and codes, the app's own files). A value of any other type (a text above all) is `…`. [`redacted`] goes over
//! the line once more, for what would get through a mistake in that.
//!
//! **Where it goes**: `<logs>/n4n0-app/n4n0.log`, with `n4n0.1.log` to `n4n0.4.log` before it: [`FILES`] files of [`LARGEST`],
//! [`DAYS`] days. The app never sends it anywhere: a person opens its folder or copies its last errors (Settings, App &
//! updates).
//!
//! **How**: [`log_error!`](crate::log_error), [`log_warn!`](crate::log_warn), [`log_info!`](crate::log_info), written like
//! `eprintln!`, and [`OrLog::or_log`] for a result nobody waits for. A value is given after the message
//! (`"{}: {e:#}", n, e = e`): one that is only captured (`"{e}"`) is `…` in the file. The whole line still goes to stderr,
//! where a developer or a worker's parent reads it. Nothing is written until [`open`] (no test ever opens one); then a line
//! is put in a queue. The writer starts with the first line or at service startup if it has old logs to expire.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

/// A file is set aside before it grows past this.
pub const LARGEST: u64 = 2 << 20;
/// How many files there are, with the one being written.
pub const FILES: usize = 5;
/// Nothing in them is older.
pub const DAYS: i64 = 14;
/// A file is set aside once its first line is this old, so that what is older than [`DAYS`] goes a piece at a time.
const DAYS_A_FILE: i64 = 2;
const FILE: &str = "n4n0.log";
/// A line is cut there.
const LONGEST: usize = 1000;
/// What waits to be written; more is counted as lost.
const QUEUE: usize = 512;
/// What one place in the source writes in an hour; then it is counted.
const AN_HOUR: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
        }
    }
}

/// One place in the source that writes to the log.
pub struct Site {
    module: &'static str,
    /// Its source file (empty when not known).
    file: &'static str,
    line: u32,
    text: &'static str,
    /// The hour (since 1970) above, its count below.
    count: AtomicU64,
}

impl Site {
    pub const fn new(module: &'static str, line: u32, text: &'static str) -> Self {
        Self::new_in(module, "", line, text)
    }

    /// [`Site::new`] with its source file, for what a diagnostics report says of where it is from.
    pub const fn new_in(module: &'static str, file: &'static str, line: u32, text: &'static str) -> Self {
        Self { module, file, line, text, count: AtomicU64::new(0) }
    }

    /// Whether a line is written, and what its count adds: the first [`AN_HOUR`] of an hour are, and how many more there
    /// were is said with the next hour's first.
    fn often(&self, hour: u64) -> Option<String> {
        let mut before = 0;
        let _ = self.count.try_update(Ordering::Relaxed, Ordering::Relaxed, |was| {
            before = was;
            Some(if was >> 32 != hour { hour << 32 | 1 } else if was as u32 == u32::MAX { was } else { was + 1 })
        });
        if before >> 32 != hour {
            let more = (before as u32).saturating_sub(AN_HOUR);
            return Some(if more > 0 { format!(" ({more} more before)") } else { String::new() });
        }
        ((before as u32) < AN_HOUR).then(String::new)
    }

    /// What the file gets of a line: where it is from and the message as it stands in the source, its values as their
    /// types say them.
    pub fn words(&self, values: &[(&'static str, String)]) -> String {
        self.placed(&self.said(values))
    }

    /// The message as the file has it, without where it is from.
    fn said(&self, values: &[(&'static str, String)]) -> String {
        redacted(&filled(self.text, values)).replace(['\r', '\n'], " ")
    }

    /// `said` after where it is from, cut to the longest line.
    fn placed(&self, said: &str) -> String {
        let module = self.module.strip_prefix("orbiters_desktop::").or_else(|| self.module.strip_prefix("orbiters_")).unwrap_or(self.module);
        let mut out = format!("{module}:{} {said}", self.line);
        if let Some((at, _)) = out.char_indices().nth(LONGEST) {
            out.truncate(at);
        }
        out
    }
}

/// `text`, a format string, with each place in it as `values` says it: by name, or one after the other. One that is not
/// among them is `…`.
fn filled(text: &str, values: &[(&'static str, String)]) -> String {
    let mut unnamed = values.iter().filter(|(name, _)| name.is_empty());
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let mark = rest.as_bytes()[at];
        rest = &rest[at + 1..];
        if rest.as_bytes().first() == Some(&mark) {
            out.push(mark as char);
            rest = &rest[1..];
        } else if mark == b'{' {
            let end = rest.find('}').unwrap_or(rest.len());
            let name = rest[..end].split(':').next().unwrap_or_default().trim();
            let value = match name.parse::<usize>() {
                Ok(n) => values.iter().filter(|(name, _)| name.is_empty()).nth(n),
                Err(_) if name.is_empty() => unnamed.next(),
                Err(_) => values.iter().find(|(n, _)| *n == name),
            };
            out.push_str(value.map_or("…", |(_, said)| said));
            rest = rest.get(end + 1..).unwrap_or_default();
        }
    }
    out.push_str(rest);
    out
}

// What a value's type is known to say.

/// What may be in the file as it is. Never for a text that comes from anywhere but the source.
pub trait Plain {
    fn plain(&self) -> String;
}

macro_rules! as_shown {
    ($($t:ty),* $(,)?) => { $(impl Plain for $t { fn plain(&self) -> String { self.to_string() } })* };
}
as_shown!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, bool, std::process::ExitStatus);

macro_rules! as_debug {
    ($($t:ty),* $(,)?) => { $(impl Plain for $t { fn plain(&self) -> String { format!("{self:?}") } })* };
}
as_debug!(
    Duration,
    std::io::ErrorKind,
    std::num::ParseIntError,
    std::num::ParseFloatError,
    std::str::Utf8Error,
    std::sync::mpsc::RecvError,
    std::sync::mpsc::RecvTimeoutError,
    std::sync::mpsc::TryRecvError,
    std::time::SystemTimeError,
);

macro_rules! as_number {
    ($($t:ty),*) => { $(impl Plain for $t { fn plain(&self) -> String { format!("{self:.3}") } })* };
}
as_number!(f32, f64);

impl Plain for std::string::FromUtf8Error {
    fn plain(&self) -> String {
        self.utf8_error().plain()
    }
}

impl<T> Plain for std::sync::mpsc::SendError<T> {
    fn plain(&self) -> String {
        "nobody receives".into() // i18n: not shown (the log)
    }
}

impl<T> Plain for TrySendError<T> {
    fn plain(&self) -> String {
        match self {
            TrySendError::Full(_) => "the queue is full".into(), // i18n: not shown (the log)
            TrySendError::Disconnected(_) => "nobody receives".into(), // i18n: not shown (the log)
        }
    }
}

impl<T: Plain> Plain for Option<T> {
    fn plain(&self) -> String {
        self.as_ref().map_or_else(|| "none".into(), Plain::plain)
    }
}

macro_rules! as_inside {
    ($($t:ty),*) => { $(impl<T: Plain + ?Sized> Plain for $t { fn plain(&self) -> String { (**self).plain() } })* };
}
as_inside!(&T, &mut T, Box<T>, std::sync::Arc<T>);

/// A text of the source itself (a step's name, a kind), never one made while running.
#[derive(Clone, Copy, Debug)]
pub struct Word(pub &'static str);

impl fmt::Display for Word {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Plain for Word {
    fn plain(&self) -> String {
        source_words(self.0)
    }
}

/// A failure that came as words with codes in them, for the log: the first of the source's own `phrases` that is in it, and its codes (`0x887A0005`,
/// `os error 5`, `error 23`). Never more of it.
#[derive(Clone, Copy, Debug)]
pub struct Reason<'a> {
    pub words: &'a str,
    pub phrases: &'static [&'static str],
}

impl fmt::Display for Reason<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.words)
    }
}

impl Plain for Reason<'_> {
    fn plain(&self) -> String {
        let phrase = self.phrases.iter().find(|p| self.words.contains(**p)).copied().unwrap_or("other words"); // i18n: not shown (the log)
        let mut said = source_words(phrase);
        let mut after_error = false;
        for word in self.words.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()) {
            let hex = word.len() == 10 && word.strip_prefix("0x").is_some_and(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
            if hex || (after_error && word.len() <= 5 && word.bytes().all(|b| b.is_ascii_digit())) {
                said = format!("{said} {word}");
            }
            after_error = word == "error";
        }
        said
    }
}

/// Words of the source, which [`redacted`] would take for an id and hide: `not_found` begins as the id of a VRChat notification does
/// (59572: "sign-in start failed (…)", its reason gone). Said with spaces, they stay; ids and VRChat's own text are never `'static`.
fn source_words(words: &'static str) -> String {
    if words.split(' ').any(|w| IDS.iter().any(|id| w.starts_with(id))) { words.replace('_', " ") } else { words.into() }
}

/// What took how long: the source's own words and numbers only, so all of it may be in the file.
#[derive(Clone, Debug)]
pub struct Took(pub Vec<(&'static str, &'static str, Duration)>);

impl fmt::Display for Took {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return f.write_str("nothing"); // i18n: not shown (the log)
        }
        for (i, (what, how, took)) in self.0.iter().enumerate() {
            write!(f, "{}{what}{how} {} ms", if i == 0 { "" } else { ", " }, took.as_millis())?; // i18n: not shown (the log)
        }
        Ok(())
    }
}

impl Plain for Took {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// A place in the app's source.
impl Plain for std::panic::Location<'_> {
    fn plain(&self) -> String {
        format!("{}:{}", source_file(self.file()), self.line())
    }
}

/// A source's path from the crates' folder on (a build's own folder is a person's).
pub fn source_file(file: &str) -> String {
    let file = file.replace('\\', "/");
    match file.rsplit_once("crates/") {
        Some((_, inside)) => inside.into(),
        // Rust's own library names itself (`library/std/src/thread/functions.rs`): its file name alone said nothing.
        None if file.contains("rustc/") && file.contains("/library/") => file[file.rfind("/library/").unwrap_or_default() + 1..].into(),
        None => file.rsplit('/').next().unwrap_or_default().into(),
    }
}

impl Plain for std::io::Error {
    fn plain(&self) -> String {
        match (self.raw_os_error(), self.get_ref().and_then(|inside| of_error(inside))) {
            (Some(code), _) => format!("{:?} (os {code})", self.kind()),
            (None, Some(inside)) => format!("{:?}: {inside}", self.kind()),
            (None, None) => format!("{:?}", self.kind()),
        }
    }
}

impl Plain for serde_json::Error {
    fn plain(&self) -> String {
        match self.io_error_kind() {
            Some(kind) => format!("JSON: {kind:?}"),
            None => format!("JSON: {:?} at {}:{}", self.classify(), self.line(), self.column()), // i18n: not shown (the log)
        }
    }
}

impl Plain for ureq::Error {
    fn plain(&self) -> String {
        match self {
            ureq::Error::StatusCode(code) => format!("HTTP {code}"),
            ureq::Error::Io(e) => format!("HTTP: {}", e.plain()),
            ureq::Error::Timeout(_) => "HTTP: timed out".into(), // i18n: not shown (the log)
            // Its kind alone: the rest may hold an address.
            other => format!("HTTP: {}", kind(other)),
        }
    }
}

impl Plain for rusqlite::Error {
    fn plain(&self) -> String {
        match self.sqlite_error_code() {
            Some(code) => format!("SQLite: {code:?}"),
            None => format!("SQLite: {}", kind(self)),
        }
    }
}

/// Orbiters' refusal: its status and the contract's code (`not_linked`, said "not linked"), never its message, which is words for the person.
impl Plain for crate::account::ApiError {
    fn plain(&self) -> String {
        let code = self.code.as_deref().filter(|c| !c.is_empty() && c.len() <= 40 && c.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'));
        match code {
            // Its words apart (`not_linked` as "not linked"): `not_` begins a VRChat notification's id, which the line hides.
            Some(code) => format!("HTTP {} {}", self.status, code.replace('_', " ")),
            None => format!("HTTP {}", self.status),
        }
    }
}

// Orbiters' other refusals (batch 1209: these said "an error of words alone"): their kind and status, never their message.
impl Plain for crate::shares::RateLimited {
    fn plain(&self) -> String {
        format!("HTTP 429 rate limited, again in {} s", self.retry_after_s) // i18n: not shown (the log)
    }
}

impl Plain for crate::shares::ExplorerDailyLimit {
    fn plain(&self) -> String {
        "HTTP 429 explorer daily limit".into() // i18n: not shown (the log)
    }
}

impl Plain for crate::shares::RevisionConflict {
    fn plain(&self) -> String {
        format!("HTTP 409 revision conflict at {}", self.revision) // i18n: not shown (the log)
    }
}

impl Plain for crate::shares::ExplicitAcknowledgement {
    fn plain(&self) -> String {
        "HTTP 409 explicit acknowledgement".into() // i18n: not shown (the log)
    }
}

impl Plain for crate::community::Refused {
    fn plain(&self) -> String {
        crate::account::ApiError { status: self.status, message: String::new(), code: self.code.clone() }.plain()
    }
}

/// The beginning of the id Orbiters' server gave a request ([`crate::account`] checked its shape).
#[derive(Clone, Debug)]
pub(crate) struct RequestId(pub(crate) String);

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Plain for RequestId {
    fn plain(&self) -> String {
        self.0.clone()
    }
}

/// VRChat's refusal: its kind and status, never VRChat's words (production: "avatar favorites: not read: an error of words
/// alone").
impl Plain for crate::vrchat_api::Error {
    fn plain(&self) -> String {
        use crate::vrchat_api::Error::*;
        match self {
            RateLimited(wait) => format!("VRChat: rate limited, again in {} s", wait.as_secs().max(1)), // i18n: not shown (the log)
            Refused(status, _) => format!("VRChat: HTTP {status}"), // i18n: not shown (the log)
            other => format!("VRChat: {}", other.class().replace('_', " ")),
        }
    }
}

impl Plain for crate::keystore::StoreError {
    fn plain(&self) -> String {
        use crate::keystore::StoreError::*;
        match self {
            Unavailable(_) => "key store: unavailable", // i18n: not shown (the log)
            Locked(_) => "key store: locked", // i18n: not shown (the log)
            Refused(_) => "key store: refused", // i18n: not shown (the log)
            Damaged(_) => "key store: damaged", // i18n: not shown (the log)
        } // i18n: not shown (the log)
        .into()
    }
}

#[cfg(windows)]
impl Plain for windows::core::Error {
    fn plain(&self) -> String {
        format!("{:#010X}", self.code().0)
    }
}

/// A failure the log may say: what went wrong in the source's own words (never words made while running) and a number
/// that goes with it (an HTTP status, a size). Where an error was only `anyhow!("words")`, the log said "an error of
/// words alone"; [`fault`] keeps the shown words and gives the log this.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub what: &'static str,
    pub code: Option<i64>,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.code {
            Some(code) => write!(f, "{} {code}", self.what),
            None => f.write_str(self.what),
        }
    }
}

impl std::error::Error for Fault {}

impl Plain for Fault {
    fn plain(&self) -> String {
        self.code.map_or_else(|| source_words(self.what), |code| format!("{} {code}", source_words(self.what)))
    }
}

/// An error that shows `shown` (the words a person may read, as before) and says [`Fault`] `what` and `code` to the log.
pub fn fault(what: &'static str, code: Option<i64>, shown: impl fmt::Display + Send + Sync + 'static) -> anyhow::Error {
    anyhow::Error::new(Fault { what, code }).context(shown)
}

/// What a refusal was about, piece by piece: the source's own words, as [`Fault`]'s are.
#[derive(Clone, Debug)]
struct Details(Vec<&'static str>);

impl fmt::Display for Details {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join(", "))
    }
}

impl std::error::Error for Details {}

impl Plain for Details {
    fn plain(&self) -> String {
        self.0.iter().map(|words| source_words(words)).collect::<Vec<_>>().join(", ")
    }
}

/// An error that shows `shown`, and says to the log that and its `details`.
pub fn fault_with(shown: &'static str, details: Vec<&'static str>) -> anyhow::Error {
    anyhow::Error::new(Details([vec![shown], details].concat())).context(shown)
}

/// The [`Fault`] in an error's causes, if one is.
pub fn fault_of(e: &anyhow::Error) -> Option<Fault> {
    e.chain().find_map(|c| c.downcast_ref::<Fault>().copied())
}

/// `e`, which the log can read where it was made of the source's own words alone: `anyhow!("no skeleton")` keeps its `&'static str`, one with a
/// value in it is a `String` and stays hidden.
pub fn readable(e: anyhow::Error) -> anyhow::Error {
    match e.downcast_ref::<&'static str>().copied() {
        Some(words) if e.chain().find_map(of_error).is_none() => fault(words, None, format!("{e:#}")),
        _ => e,
    }
}

/// The kinds and codes of what caused it, from the outside in: never its words.
impl Plain for anyhow::Error {
    fn plain(&self) -> String {
        let mut said: Vec<String> = self.chain().filter_map(of_error).collect();
        said.dedup();
        if said.is_empty() {
            return "an error of words alone".into(); // i18n: not shown (the log)
        }
        said.join(": ")
    }
}

/// The name of an error's kind, as its `Debug` begins.
fn kind(e: &dyn fmt::Debug) -> String {
    format!("{e:?}").chars().take_while(|c| c.is_ascii_alphanumeric()).take(40).collect()
}

/// The kind and code of an error of a type known here.
fn of_error(e: &(dyn std::error::Error + 'static)) -> Option<String> {
    macro_rules! any_of {
        ($($t:ty),* $(,)?) => { $(if let Some(e) = e.downcast_ref::<$t>() { return Some(e.plain()); })* };
    }
    any_of!(std::io::Error, serde_json::Error, ureq::Error, rusqlite::Error, std::num::ParseIntError, std::num::ParseFloatError, std::str::Utf8Error, std::string::FromUtf8Error);
    any_of!(std::sync::mpsc::RecvTimeoutError, std::sync::mpsc::RecvError, crate::account::ApiError, Fault, Details);
    any_of!(crate::shares::RateLimited, crate::shares::ExplorerDailyLimit, crate::shares::RevisionConflict, crate::shares::ExplicitAcknowledgement);
    any_of!(crate::community::Refused, crate::keystore::StoreError, crate::vrchat_api::Error);
    #[cfg(windows)]
    any_of!(windows::core::Error);
    None
}

/// Where a file is, as far as the app's own folders go: its folder and its name there, and only the kind of what lies
/// deeper (folders and files there are named after worlds, accounts and the person's own things). Any other file: whether
/// it is the person's, and its kind.
impl Plain for Path {
    fn plain(&self) -> String {
        use crate::paths;
        let own = [
            ("cache", paths::cache_dir()),
            ("logs", paths::logs_dir()),
            ("data", paths::local_data_root()),
            ("settings", paths::config_dir()),
            ("documents", paths::documents_root()),
        ];
        let app = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
        let own = own.into_iter().chain(app.map(|dir| ("app", dir)));
        let kind = self.extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .filter(|ext| matches!(ext.as_str(),
                "bin" | "dll" | "exe" | "glb" | "jpeg" | "jpg" | "json" | "log" | "mp4" | "png"
                    | "qoi" | "sqlite3" | "tmp" | "toml" | "txt" | "unity" | "wasm" | "zip"))
            .map_or_else(String::new, |ext| format!(".{ext}"));
        for (name, root) in own {
            let Ok(inside) = self.strip_prefix(&root) else { continue };
            let parts: Vec<String> = inside.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
            return match parts.as_slice() {
                [] => format!("<{name}>"),
                [one] if name != "documents" && ours(one) => format!("<{name}>/{one}"),
                [folder, _, ..] if ours(folder) => format!("<{name}>/{folder}/…{kind}"),
                _ => format!("<{name}>/…{kind}"),
            };
        }
        let of_the_person = orbiters_home::home_dir().is_some_and(|home| self.starts_with(home));
        format!("{}/…{kind}", if of_the_person { "~" } else { "" })
    }
}

/// These names are assigned by the app. An arbitrary lowercase name can still identify a person or a world.
fn ours(name: &str) -> bool {
    matches!(name, "settings.json" | "calibration.json" | "manifest.json" | "capture-content.json" | "pictures" | "camera-frames")
}

impl Plain for PathBuf {
    fn plain(&self) -> String {
        self.as_path().plain()
    }
}

impl Plain for std::path::Display<'_> {
    fn plain(&self) -> String {
        Path::new(&self.to_string()).plain()
    }
}

/// A value in a line, by what its type says: [`Plain`]'s, an error's type, or nothing. The macros call `shown()` on
/// `&&&Arg`, and the compiler takes the first of the three there is.
pub struct Arg<'a, T: ?Sized>(pub &'a T);

pub trait ByPlain {
    fn shown(&self) -> String;
}

impl<T: Plain + ?Sized> ByPlain for &&Arg<'_, T> {
    fn shown(&self) -> String {
        self.0.plain()
    }
}

pub trait ByError {
    fn shown(&self) -> String;
}

impl<T: std::error::Error + ?Sized> ByError for &Arg<'_, T> {
    fn shown(&self) -> String {
        let name = std::any::type_name::<T>().trim_start_matches('&');
        let mut said = vec![name.split('<').next().unwrap_or(name).to_string()];
        let mut cause = self.0.source();
        while let Some(e) = cause {
            said.extend(of_error(e));
            cause = e.source();
        }
        said.join(": ")
    }
}

pub trait ByNothing {
    fn shown(&self) -> String;
}

impl<T: ?Sized> ByNothing for Arg<'_, T> {
    fn shown(&self) -> String {
        "…".into()
    }
}

/// What the macros expand to.
#[macro_export]
macro_rules! log_line {
    (@bind $level:ident $text:literal [$(($($name:ident)? , $bound:ident))*] []) => {{
        static SITE: $crate::app_log::Site = $crate::app_log::Site::new_in(module_path!(), file!(), line!(), $text);
        $crate::app_log::line(&SITE, $crate::app_log::Level::$level, format_args!($text $(, $($name =)? $bound)*), &|| {
            #[allow(unused_imports)]
            use $crate::app_log::{ByError as _, ByNothing as _, ByPlain as _};
            vec![$((concat!($(stringify!($name))?), (&&&$crate::app_log::Arg($bound)).shown())),*]
        })
    }};
    (@bind $level:ident $text:literal [$($done:tt)*] [$name:ident = $value:expr $(, $($rest:tt)*)?]) => {
        match &$value { bound => $crate::log_line!(@bind $level $text [$($done)* ($name , bound)] [$($($rest)*)?]) }
    };
    (@bind $level:ident $text:literal [$($done:tt)*] [$value:expr $(, $($rest:tt)*)?]) => {
        match &$value { bound => $crate::log_line!(@bind $level $text [$($done)* (, bound)] [$($($rest)*)?]) }
    };
    ($level:ident $text:literal $(, $($values:tt)*)?) => { $crate::log_line!(@bind $level $text [] [$($($values)*)?]) };
}

/// Something broke, or what a person asked for did not work. Written like `eprintln!` ([`app_log`](crate::app_log)).
#[macro_export]
macro_rules! log_error { ($($line:tt)*) => { $crate::log_line!(Error $($line)*) }; }

/// Something did not work and the app goes on without it.
#[macro_export]
macro_rules! log_warn { ($($line:tt)*) => { $crate::log_line!(Warn $($line)*) }; }

/// Something worth knowing when reading what came after.
#[macro_export]
macro_rules! log_info { ($($line:tt)*) => { $crate::log_line!(Info $($line)*) }; }

/// A result nobody waits for, of something whose failure says something (a file not written, a thread not started, a worker
/// gone): what `let _ =` was.
pub trait OrLog {
    /// A failure is said once for each place in the source, then with its count at the 10th, the 100th…: `what` in the source's
    /// own words, and what the error's type says ([`Plain`]).
    fn or_log(self, what: &'static str);
}

impl<T, E: Plain> OrLog for Result<T, E> {
    #[track_caller]
    fn or_log(self, what: &'static str) {
        let place = std::panic::Location::caller();
        if let Err(e) = self {
            failed(place, what, &e);
        }
    }
}

/// What the line macros call: the whole line to stderr, what may be kept of it to the log.
pub fn line(site: &'static Site, level: Level, whole: fmt::Arguments<'_>, values: &dyn Fn() -> Vec<(&'static str, String)>) {
    // (Never `eprintln!`: it panics when stderr is closed.)
    let _ = writeln!(std::io::stderr(), "{whole}");
    let Some(sink) = SINK.get() else { return };
    let hour = time::OffsetDateTime::now_utc().unix_timestamp().max(0) as u64 / 3600;
    if let Some(count) = site.often(hour) {
        let said = site.said(&values());
        // A warning or an error is a diagnostics report too (the lines before it its trail, `Sink::send`), without the count
        // the log adds (it may span consents, second look H). A full disk is the computer's: the window says it, nothing is
        // reported.
        if level == Level::Info || !crate::disk::full_disk(&said) {
            crate::diagnostics::logged(level, site.module, site.file, site.line, &said);
        }
        sink.send(level, &site.placed(&format!("{said}{count}")));
    }
}

#[cold]
fn failed(place: &'static std::panic::Location<'static>, what: &'static str, e: &dyn Plain) {
    /// Distinct error kinds stay separate, with a bound on how many kinds each site remembers.
    type Counts = BTreeMap<(&'static str, u32, u32), BTreeMap<String, u64>>;
    static FAILED: Mutex<Counts> = Mutex::new(BTreeMap::new());
    let reason = e.plain();
    let n = {
        let mut all = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = all.entry((place.file(), place.line(), place.column())).or_default();
        count_failure(counts, &reason)
    };
    let Some(count) = counted(n) else { return };
    let said = redacted(&format!("{} {what}: {reason}{count}", place.plain()));
    let _ = writeln!(std::io::stderr(), "{said}");
    if !crate::disk::full_disk(&reason) {
        crate::diagnostics::or_logged(place.file(), place.line(), &redacted(&format!("{what}: {reason}")));
    }
    if let Some(sink) = SINK.get() {
        sink.send(Level::Warn, &said);
    }
}

/// Keep the first sixteen error kinds per site distinct, then count unfamiliar kinds together.
fn count_failure(counts: &mut BTreeMap<String, u64>, reason: &str) -> u64 {
    const MOST: usize = 16;
    let key = if counts.len() >= MOST && !counts.contains_key(reason) { "" } else { reason };
    let n = counts.entry(key.to_owned()).or_default();
    *n = n.saturating_add(1);
    *n
}

/// Whether the `n`th failure of a place is said, and what its count adds: the first, then the 10th, the 100th…
fn counted(n: u64) -> Option<String> {
    let mut digits = n;
    while digits >= 10 && digits.is_multiple_of(10) {
        digits /= 10;
    }
    (digits == 1).then(|| if n == 1 { String::new() } else { format!(" ({n} times)") })
}

/// A thread's panic ([`crate::panic_log`]): where, and nothing of its message.
pub(crate) fn panicked(place: Option<&std::panic::Location<'_>>) {
    if let Some(sink) = SINK.get() {
        let place = place.map_or_else(|| "?".into(), Plain::plain);
        sink.send(Level::Error, &format!("a thread panicked: {place}")); // i18n: not shown (the log)
    }
}

// The line's way out.

enum Msg {
    Line(String),
    Flush(SyncSender<()>),
}

struct Sink {
    dir: PathBuf,
    role: String,
    tx: OnceLock<Option<SyncSender<Msg>>>,
    lost: AtomicU64,
}

static SINK: OnceLock<Sink> = OnceLock::new();

/// Lines of this process go to the log in `logs` from now on, as `role`'s (`window`, `overlay`). Once, in `main`; never in
/// a test.
pub fn open(logs: &Path, role: &str) {
    let sink = SINK.get_or_init(|| Sink::new(logs, role));
    if role == "service" && sink.dir.is_dir() {
        sink.start();
    }
}

/// The log's folder in `logs`.
pub fn folder(logs: &Path) -> PathBuf {
    logs.join("n4n0-app")
}

/// A milestone ([`crate::diagnostics::event`]) as a line of the log: `event: ` and its words, looked over once more.
/// Never uploaded on its own; stays in the local log and the bounded recent-history ring carried on warnings/errors.
pub fn event_line(text: &str) {
    let said = redacted(text).replace(['\r', '\n'], " ");
    let _ = writeln!(std::io::stderr(), "event: {said}"); // i18n: not shown (the log)
    let line = format!("event: {said}"); // i18n: not shown (the log)
    if let Some(sink) = SINK.get() {
        sink.send(Level::Info, &line);
    } else {
        crate::diagnostics::trail(Level::Info, &line);
    }
}

/// A line of the log for itself, never a diagnostic's trail: written in this process's order, after all it said before
/// ([`crate::diagnostics`]' markers of consent and run).
pub(crate) fn marker(text: &str) {
    if let Some(sink) = SINK.get() {
        sink.write(Level::Info, text);
    }
}

/// Every line of the log in `logs`, the oldest first, in the order of the files.
pub fn all_lines(logs: &Path) -> Vec<String> {
    let dir = folder(logs);
    let mut out = Vec::new();
    for n in (0..FILES).rev() {
        let text = std::fs::read(file(&dir, n)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        out.extend(text.lines().map(str::to_string));
    }
    out
}

/// Waits until what was said is written, for `most` at the most: before the process ends.
pub fn flush(most: Duration) {
    if let Some(sink) = SINK.get() {
        sink.flush(most);
    }
}

impl Sink {
    fn new(logs: &Path, role: &str) -> Self {
        let known = matches!(role, "service" | "window" | "overlay" | "orbit-desktop" | "prepare-upload" | "apply-update" | "bridge-shot" | "bridge-guard");
        Self { dir: folder(logs), role: if known { role.into() } else { "app".into() }, tx: OnceLock::new(), lost: AtomicU64::new(0) }
    }

    fn start(&self) -> Option<&SyncSender<Msg>> {
        self.tx.get_or_init(|| {
            let (tx, rx) = sync_channel(QUEUE);
            let dir = self.dir.clone();
            std::thread::Builder::new().name("app-log".into()).spawn(move || write_all(&dir, &rx)).ok().map(|_| tx)
        }).as_ref()
    }

    fn send(&self, level: Level, said: &str) {
        crate::diagnostics::trail(level, said);
        self.write(level, said);
    }

    fn write(&self, level: Level, said: &str) {
        let line = |level: Level, said: &str| Msg::Line(format!("{} {} {} {said}\n", crate::now_utc_iso(), level.name(), self.role));
        let sent = self.start().is_some_and(|tx| {
            let lost = self.lost.swap(0, Ordering::Relaxed);
            if lost > 0 && tx.try_send(line(Level::Warn, &format!("{lost} lines were lost"))).is_err() { // i18n: not shown (the log)
                self.lost.fetch_add(lost, Ordering::Relaxed);
            }
            tx.try_send(line(level, said)).is_ok()
        });
        if !sent {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn flush(&self, most: Duration) {
        let Some(tx) = self.tx.get().and_then(Option::as_ref) else { return };
        let (done, written) = sync_channel(1);
        if tx.try_send(Msg::Flush(done)).is_ok() {
            let _ = written.recv_timeout(most);
        }
    }
}

/// The log's thread: ends with the process.
fn write_all(dir: &Path, rx: &Receiver<Msg>) {
    let expire = || {
        let _ = expire_idle(dir, time::OffsetDateTime::now_utc());
    };
    expire();
    loop {
        let first = match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(msg) => msg,
            Err(RecvTimeoutError::Timeout) => {
                expire();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let (mut lines, mut waiting) = (String::new(), Vec::new());
        for msg in std::iter::once(first).chain(rx.try_iter().take(QUEUE)) {
            match msg {
                Msg::Line(line) => lines.push_str(&line),
                Msg::Flush(done) => waiting.push(done),
            }
        }
        // A log that cannot be written is no reason to fail what was being done.
        let _ = write(dir, &lines, time::OffsetDateTime::now_utc());
        for done in waiting {
            let _ = done.try_send(());
        }
    }
}

/// The `n`th file, 0 the one being written.
fn file(dir: &Path, n: usize) -> PathBuf {
    if n == 0 {
        dir.join(FILE)
    } else {
        dir.join(format!("n4n0.{n}.log"))
    }
}

/// When the first line of a file was written.
fn first(path: &Path) -> Option<time::OffsetDateTime> {
    let mut head = [0; 20];
    std::fs::File::open(path).ok()?.read_exact(&mut head).ok()?;
    time::OffsetDateTime::parse(std::str::from_utf8(&head).ok()?, &time::format_description::well_known::Rfc3339).ok()
}

fn hold(dir: &Path) -> std::io::Result<std::fs::File> {
    let held = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("n4n0.lock"))?;
    held.lock()?;
    Ok(held)
}

fn expire_idle(dir: &Path, now: time::OffsetDateTime) -> std::io::Result<()> {
    if dir.is_dir() {
        let _held = hold(dir)?;
        expire_files(dir, now);
    }
    Ok(())
}

fn age(path: &Path, now: time::OffsetDateTime) -> Option<i64> {
    first(path).map(|at| (now - at).whole_days())
}

fn expire_files(dir: &Path, now: time::OffsetDateTime) {
    for n in 0..FILES {
        let path = file(dir, n);
        if path.exists() && age(&path, now).is_none_or(|d| d >= DAYS) {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Adds `lines`. The processes of the app share the files: one at a time, through a lock the system lets go of by itself
/// when its process ends.
fn write(dir: &Path, lines: &str, now: time::OffsetDateTime) -> std::io::Result<()> {
    if lines.is_empty() {
        return Ok(());
    }
    if lines.len() as u64 > LARGEST {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    std::fs::create_dir_all(dir)?;
    let _held = hold(dir)?;
    expire_files(dir, now);
    let path = file(dir, 0);
    let grown = |path: &Path| std::fs::metadata(path).map_or(0, |m| m.len());
    if grown(&path) > 0 && (grown(&path) + lines.len() as u64 > LARGEST || age(&path, now).is_none_or(|d| d >= DAYS_A_FILE)) {
        let _ = std::fs::remove_file(file(dir, FILES - 1));
        for n in (0..FILES - 1).rev() {
            let _ = std::fs::rename(file(dir, n), file(dir, n + 1));
        }
        if grown(&path) + lines.len() as u64 > LARGEST {
            return Err(std::io::ErrorKind::FileTooLarge.into());
        }
    }
    std::fs::OpenOptions::new().create(true).append(true).open(&path)?.write_all(lines.as_bytes())
}

/// The newest `most` errors and warnings of the log in `logs`, the oldest of them first.
pub fn last_errors(logs: &Path, most: usize) -> Vec<String> {
    last_errors_at(logs, most, time::OffsetDateTime::now_utc())
}

fn last_errors_at(logs: &Path, most: usize, now: time::OffsetDateTime) -> Vec<String> {
    let dir = folder(logs);
    let mut out: Vec<String> = Vec::new();
    for n in 0..FILES {
        let text = std::fs::read(file(&dir, n)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let told = |l: &&str| {
            let Some((at, fields)) = l.split_once(' ') else { return false };
            if !matches!(fields.split(' ').next(), Some("error" | "warn")) {
                return false;
            }
            time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339)
                .is_ok_and(|at| (now - at).whole_days() < DAYS)
        };
        out.extend(text.lines().rev().filter(told).take(most - out.len()).map(str::to_string));
        if out.len() >= most {
            break;
        }
    }
    out.reverse();
    out
}

// The second look, for what would get through a mistake.

const IDS: &[&str] = &[
    "usr_", "wrld_", "grp_", "avtr_", "file_", "inst_", "not_", "frq_", "prnt_", "inv_", "gmem_", "gpos_", "authcookie_", "eyJ", "gho_", "ghp_", "github_pat_", "sk-",
];

/// `text` without what looks like a token, an id, an address beyond its server, a person's folder, or a line of VRChat's log.
pub fn redacted(text: &str) -> String {
    let text = without_folders(text);
    if let Some(at) = vrchat_line(&text) {
        return format!("{}(a line of VRChat's log)", redacted(&text[..at])); // i18n: not shown (the log)
    }
    let parting = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | ',' | ';' | '|');
    let mut out = String::with_capacity(text.len());
    let mut secret = false;
    let mut rest = text.as_str();
    while !rest.is_empty() {
        let (word, after) = rest.split_at(rest.find(parting).unwrap_or(rest.len()));
        if !word.is_empty() {
            let name = word.trim_end_matches([':', '=']).to_ascii_lowercase();
            let scheme = matches!(name.as_str(), "bearer" | "basic");
            if secret && !scheme {
                out.push('…');
                secret = false;
            } else {
                out.push_str(&word_redacted(word));
                // `Bearer x`, `cookie: x`: what follows.
                secret = scheme || (word.len() > name.len() && matches!(name.as_str(), "token" | "cookie" | "set-cookie" | "auth" | "authorization" | "password" | "secret" | "key"));
            }
        }
        let parted = after.chars().next().map_or(0, char::len_utf8);
        out.push_str(&after[..parted]);
        rest = &after[parted..];
    }
    out
}

/// A person's own folder as `~`: this one's, and anyone's (another account's, another computer's text).
fn without_folders(text: &str) -> String {
    let mut text = text.to_string();
    if let Some(home) = orbiters_home::home_dir().map(|h| h.to_string_lossy().into_owned()).filter(|h| h.len() > 3) {
        let back = home.replace('/', "\\");
        for home in [home.replace('\\', "/"), back.replace('\\', "\\\\"), back] {
            let mut from = 0;
            while let Some(at) = text[from..].to_ascii_lowercase().find(&home.to_ascii_lowercase()).map(|at| from + at) {
                text.replace_range(at..at + home.len(), "~");
                from = at + 1;
            }
        }
    }
    for users in ["\\Users\\", "\\\\Users\\\\", "/Users/", "/home/"] {
        let mut from = 0;
        while let Some(at) = text[from..].find(users).map(|at| from + at) {
            let name = at + users.len();
            let end = text[name..].find(['\\', '/', '"', '\'', ')', ',', '\n']).map_or(text.len(), |n| name + n);
            // (With its disk: `D:`, `\\?\C:`.)
            let start = text[..at].rfind(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '(' | '`')).map_or(0, |s| s + text[s..].chars().next().map_or(1, char::len_utf8));
            text.replace_range(start..end, "~");
            from = start + 1;
        }
    }
    text
}

/// Where a line of VRChat's own log begins in `text`: `2026.11.25 21:24:42`.
fn vrchat_line(text: &str) -> Option<usize> {
    let shape = b"0000.00.00 00:00:00";
    text.as_bytes().windows(shape.len()).position(|w| w.iter().zip(shape).all(|(c, s)| if *s == b'0' { c.is_ascii_digit() } else { c == s }))
}

fn word_redacted(word: &str) -> String {
    if let Some((scheme, rest)) = word.split_once("://") {
        // The server alone: a path names what was looked at, a query may hold a key, what is before an `@` a password.
        let whole = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let server = whole.rsplit('@').next().unwrap_or_default();
        return format!("{scheme}://{server}{}", if rest.len() > whole.len() { "/…" } else { "" });
    }
    if word.contains('@') && word.contains('.') {
        return "…".into();
    }
    // An id at the start of a word or after a sign (`not_a_file_x` has none in its middle).
    if let Some(at) = IDS.iter().filter_map(|id| word.find(id)).filter(|at| *at == 0 || !word.as_bytes()[at - 1].is_ascii_alphanumeric() && word.as_bytes()[at - 1] != b'_').min() {
        return format!("{}…", &word[..at]);
    }
    if let Some((name, value)) = word.split_once('=') {
        if !value.is_empty() && value.parse::<f64>().is_err() {
            return format!("{name}=…");
        }
    }
    // A key: long, of one piece, with digits in it.
    let long = |part: &str| part.len() >= 20 && part.bytes().any(|b| b.is_ascii_digit()) && part.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+'));
    if word.split(['/', '\\', '.', ':']).any(long) {
        return "…".into();
    }
    word.into()
}

#[cfg(test)]
#[path = "app_log_tests.rs"]
mod tests;

#[test]
fn a_place_in_rusts_own_library_keeps_its_path_and_no_folder_of_a_person_does() {
    assert_eq!(source_file("/rustc/58cf8f9c35b3/library\\std\\src\\thread\\functions.rs:131:29"), "library/std/src/thread/functions.rs:131:29");
    assert_eq!(source_file("C:\\Users\\someone\\library\\x.rs"), "x.rs");
}
