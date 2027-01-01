//! Updates of an installed app (`orbiters_update`). Channels (batch 1203, CHANNELS.md): nightly or stable, both from
//! orbiters.cc; the person's choice (Settings, else the setup's) or the default the feed's signed policy names, which
//! also withdraws bad versions (an install on one goes back to the newest good build: `orbiters_update::channels`).
//! The tray service looks for a newer release of the install's channel
//! a few seconds after it starts and every half hour (every two minutes in the development environment, whose feed is
//! the development server on this computer); a newer one's setup is downloaded in the background and checked
//! against the size and SHA-256 its signed release gives, then waits for the person. "Restart to update" (the window:
//! Settings' About, the sidebar) has the service start that setup and quit: the setup replaces the files once nothing
//! runs from the install folder any more, then starts the app again. While a recording, a reconstruction, a call or an
//! upload runs ([`Snapshot::busy_with`](crate::state::Snapshot::busy_with)), the restart waits for it to end, unless
//! the person restarts at once. A setup that is ready when the person quits the app is installed then, without a window, and
//! the app stays closed ([`installs_at_quit`], [`setup_at_quit`]; Windows and the Mac); one the app could not leave to a Quit is installed
//! when it starts next, before anything runs ([`pending_setup`]). Either once: one that failed is left to the person's restart.
//! A copy the setup did not install (a development build) never updates itself.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::downloads;
use super::{Controller, NoticeKind, Shared};
use crate::ipc::UpdateAction;
use crate::state::UpdateState;
use orbiters_update::channels::Purpose;
use orbiters_update::{InstallRecord, Release};
use orbiters_i18n::tr;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The first look, a moment after the app starts: a newer version shows beside its name at once.
const FIRST_LOOK: Duration = Duration::from_secs(5);
/// Then every so often (a request of a few hundred bytes), and more often in the development environment, whose
/// builds come one after another while they are being tried.
const EVERY: Duration = Duration::from_secs(30 * 60);
const EVERY_DEVELOPMENT: Duration = Duration::from_secs(2 * 60);
/// After a look that could not read every feed of the channel (review UP-13: a nightly feed down while stable answers):
/// looked at again this soon, not at the next regular look.
const RETRY_SOON: Duration = Duration::from_secs(5 * 60);
/// A restart waiting for the work to end looks this often.
const IDLE_POLL: Duration = Duration::from_secs(5);
/// Beside a downloaded setup ([`Ready`]).
const READY_FILE: &str = "ready.json";

/// One writer of the release notes kept ([`crate::release_notes::FILE`]) at a time.
static RELEASE_NOTES: Mutex<()> = Mutex::new(());

/// What restarts the app into a setup (the service: it starts the setup, then quits).
pub type Restarter = Box<dyn Fn(&Path, &Path) + Send + Sync>;

#[derive(Default)]
pub(super) struct UpdateRuntime {
    /// The install this app runs from; `None` for a copy the setup did not install.
    install: Option<PathBuf>,
    /// Its install record: the channel the setup chose, or none chosen.
    record: Option<InstallRecord>,
    /// Whether a manual check was asked for since the last look.
    asked: bool,
    /// The version whose download the person stopped: not begun again by itself in this run, only by Look now.
    stopped: Option<String>,
    restarter: Option<Restarter>,
}

/// A downloaded setup, as noted beside it: which release it installs, and whether it was started once.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Ready {
    version: String,
    sha256: String,
    size: u64,
    #[serde(default)]
    notes: String,
    /// Started to install it: an app that starts and is still older than it finds it failed, and leaves it to the
    /// person.
    #[serde(default)]
    started: bool,
    /// Older than the build that downloaded it, on purpose: the latest stable put in place of a newer nightly, or the good
    /// build that replaces a withdrawn one (`orbiters_update::channels`). Notes from before say no.
    #[serde(default)]
    older: bool,
    /// Why it was downloaded ([`Purpose`]): what [`authorized`] checks it against at the hand-over.
    #[serde(default)]
    purpose: Purpose,
    /// The signed release it was downloaded for, as the feed served it: checked again at every hand-over to the setup
    /// (review CH-02). A note without it (from before) is never installed: the next look downloads again (it resumes).
    #[serde(default)]
    signed: Option<orbiters_update::SignedRelease>,
    /// The feed it came from (`orbiters_update::feed_of`): an environment switched since drops it.
    #[serde(default)]
    feed: String,
    /// Windows refused to run its setup ([`blocked_by_windows`]): the app said so, and says it again at each start until
    /// another release replaces it or a restart into it works.
    #[serde(default)]
    blocked: bool,
    /// It was started once the work it had waited for was over, not at a press ([`came_back_by_itself`]).
    #[serde(default)]
    waited: bool,
}

/// The app that an update starts comes back this soon after the update began.
const COMES_BACK_WITHIN: Duration = Duration::from_secs(600);

/// Whether this start is the one of an update that had waited for running work to end: nobody pressed anything just now, and what fills the
/// screen may be a game.
pub fn came_back_by_itself() -> bool {
    !sandboxed() && came_back_in(&orbiters_update::updates_dir(), std::time::SystemTime::now())
}

fn came_back_in(dir: &Path, now: std::time::SystemTime) -> bool {
    let began = std::fs::metadata(dir.join(READY_FILE)).and_then(|m| m.modified());
    let soon = began.is_ok_and(|at| now.duration_since(at).is_ok_and(|since| since < COMES_BACK_WITHIN));
    soon && read_ready_in(dir).is_some_and(|r| r.started && r.waited)
}

// (In `children`, below the controller: the children's starts ask it too; `layers`, batch 1214.)
pub use crate::children::blocked_by_windows;

/// What the person is told when Windows blocked the update's setup: at the start that tried it, and at "Restart to update".
pub(crate) fn blocked_notice(version: &str) -> String {
    tr!("Windows blocked the update to {version}: Orbiters - N4N0 stays on this version. Settings, About says what can be done.", version = version)
}

/// What the person is told wherever `version` is offered to an app no update can replace where it is
/// ([`crate::state::UpdateStatus::to_move`]). Moved and opened there, it installs it by itself.
pub(crate) fn to_move_notice(version: &str) -> String {
    tr!("Version {version} is ready. To install it, quit N4N0, move it to the Applications folder and open it there.", version = version)
}

/// A setup that could not start ([`start_setup`]'s error): one Windows blocked is noted so (the next start, Settings and
/// the update button say it). True when it was blocked.
pub fn setup_refused(e: &std::io::Error) -> bool {
    setup_refused_in(&orbiters_update::updates_dir(), e)
}

fn setup_refused_in(dir: &Path, e: &std::io::Error) -> bool {
    if !blocked_by_windows(e) {
        return false;
    }
    let _folder = FOLDER.locked();
    if let Some(ready) = read_ready_in(dir).filter(|r| !r.blocked) {
        let _ = write_ready_in(dir, &Ready { blocked: true, ..ready });
    }
    true
}

/// What a hand-over to the setup goes by: the release key, where the policy accepted last is kept, the version running,
/// the channel chosen in Settings, the environment the settings name and the install's record.
struct Handover<'a> {
    key: [u8; 32],
    store: &'a Path,
    current: &'a str,
    in_settings: Option<&'a str>,
    development: bool,
    record: &'a InstallRecord,
}

/// Whether the downloaded `ready` may replace this build now (review CH-02, CH-04): its kept signed release checks out
/// and is the very one noted, it came from the feed of the environment the settings name, and
/// [`channels::authorize`](orbiters_update::channels::authorize) passes it with the channel and the policy of this
/// moment (the policy accepted last for that feed, without asking the network). Asked when it is downloaded, at the
/// restart (also one deferred until work ends) and at the next start.
fn authorized(ready: &Ready, at: &Handover) -> Result<Release, String> {
    use orbiters_update::channels;
    let signed = ready.signed.as_ref().ok_or_else(|| "no signed release kept with it".to_string())?; // i18n: not shown (a log line)
    let claimed: Release = serde_json::from_str(&signed.release).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(signed).map_err(|e| e.to_string())?;
    let release = orbiters_update::SignedRelease::open(&bytes, &at.key, &claimed.channel).map_err(|e| format!("{e:#}"))?;
    if release.version != ready.version || release.installer.sha256 != ready.sha256 || release.installer.size != ready.size {
        return Err("the note is not its signed release's".into()); // i18n: not shown (a log line)
    }
    let feed = orbiters_update::feed_of(at.development);
    if ready.feed != feed {
        return Err(format!("downloaded from {}, and the install follows {feed}", ready.feed)); // i18n: not shown (a log line)
    }
    let policy = channels::remembered(at.store, &feed, &at.key).unwrap_or_else(channels::Policy::fallback);
    let chosen = chosen_channel(at.in_settings, at.record);
    let channel = chosen.clone().unwrap_or_else(|| policy.default_channel.clone());
    let install = channels::Install { current: at.current, format: channels::DATA_FORMAT, channel: &channel, chosen: chosen.is_some(), policy: &policy };
    channels::authorize(&release, ready.purpose, &install)?;
    Ok(release)
}

/// What the settings file says of the update channel and the environment, read before the app loads its settings (the
/// hand-over at the start runs first).
fn settings_choice() -> (Option<String>, bool) {
    let value: serde_json::Value = std::fs::read(orbiters_core::paths::settings_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    (value["update_channel"].as_str().map(str::to_string), value["development"].as_bool().unwrap_or(false))
}

fn read_ready() -> Option<Ready> {
    read_ready_in(&orbiters_update::updates_dir())
}

fn read_ready_in(dir: &Path) -> Option<Ready> {
    serde_json::from_slice(&std::fs::read(dir.join(READY_FILE)).ok()?).ok()
}

/// Notes `ready` beside its setup; an error when the note could not be written (then nothing may rely on it).
fn write_ready(ready: &Ready) -> std::io::Result<()> {
    write_ready_in(&orbiters_update::updates_dir(), ready)
}

fn write_ready_in(dir: &Path, ready: &Ready) -> std::io::Result<()> {
    let path = dir.join(READY_FILE);
    let written = serde_json::to_vec_pretty(ready).map_err(std::io::Error::other).and_then(|json| orbiters_core::write_atomic(&path, &json));
    if let Err(e) = &written {
        log_warn!("updates: {}: {e}", path.display(), e = e);
    }
    written
}

/// The note kept for the release `ready` describes, when it is that note (version, digest AND size): it is kept as it is
/// (with whether it was started). One of the same version that differs (a note left from a damaged download) is not:
/// it is written again, never trusted for a Ready the restart would then call damaged (verifier, CORE-C6).
fn same_note(noted: Option<Ready>, ready: &Ready) -> Option<Ready> {
    noted.filter(|r| r.version == ready.version && r.sha256 == ready.sha256 && r.size == ready.size && r.signed == ready.signed && r.purpose == ready.purpose && r.feed == ready.feed)
}

/// Whether `setup` is the whole file `ready` names.
fn verified(setup: &Path, ready: &Ready) -> bool {
    std::fs::metadata(setup).is_ok_and(|m| m.len() == ready.size) && orbiters_update::sha256_file(setup).is_ok_and(|h| h == ready.sha256)
}

/// Removes what the updates folder holds but the setup of `keep` and its note (an installed update's setup, a
/// download given up).
fn tidy(keep: Option<&str>) {
    let folder = FOLDER.locked();
    tidy_in(&orbiters_update::updates_dir(), keep, &folder.writers);
}

/// Delay after startup before running the one-shot cache sweep (LF-3), so startup I/O is untouched.
const CACHE_SWEEP_DELAY: Duration = Duration::from_secs(15);
/// Dragged-out files may still be read by the drop target app: never delete before 24 h (LF-3).
const DRAGGED_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// Cached world and capture images not touched for 60 days are dropped (LF-3).
const CACHE_IMAGE_MAX_AGE: Duration = Duration::from_secs(60 * 24 * 3600);
/// Per-folder LRU byte budget for `<cache>/worlds` images and `<cache>/captures` (LF-3).
const CACHE_FOLDER_MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Stale `.tmp` leftovers beside settings are dropped once older than 24 h (LF-3).
const SETTINGS_TMP_MAX_AGE: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Default, PartialEq, Eq)]
struct SweepStats {
    files: usize,
    dirs: usize,
    bytes: u64,
}

fn entry_age(meta: &std::fs::Metadata, now: std::time::SystemTime) -> Option<Duration> {
    let mtime = meta.modified().ok()?;
    now.duration_since(mtime).ok()
}

fn entry_last_used(meta: &std::fs::Metadata) -> std::time::SystemTime {
    let mtime = meta.modified().ok();
    let atime = meta.accessed().ok();
    match (atime, mtime) {
        (Some(a), Some(m)) => a.max(m),
        (Some(a), None) => a,
        (None, Some(m)) => m,
        (None, None) => std::time::SystemTime::UNIX_EPOCH,
    }
}

/// Recursively removes regular files in `dir` whose modification time is at least `max_age` old,
/// never following symlinks/reparse points.
fn sweep_tree_by_age(dir: &Path, max_age: Duration, now: std::time::SystemTime, stats: &mut SweepStats) {
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else { return };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            sweep_tree_by_age(&path, max_age, now, stats);
        } else if meta.is_file() && entry_age(&meta, now).is_some_and(|age| age >= max_age) {
            let len = meta.len();
            if std::fs::remove_file(&path).is_ok() {
                stats.files += 1;
                stats.bytes += len;
            }
        }
    }
}

/// Sweeps matching files directly inside `dir` by age (`>= max_age` since last use) and enforces an
/// LRU total size cap (`max_bytes`), evicting oldest-used files first.
fn sweep_lru_files(
    dir: &Path,
    predicate: impl Fn(&str) -> bool,
    max_age: Duration,
    max_bytes: u64,
    now: std::time::SystemTime,
    stats: &mut SweepStats,
) {
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else { return };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(PathBuf, std::time::SystemTime, u64)> = Vec::new();
    let mut total_bytes: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !predicate(name) {
            continue;
        }
        let last_used = entry_last_used(&meta);
        let len = meta.len();
        let stale = now.duration_since(last_used).is_ok_and(|age| age >= max_age);
        if stale {
            if std::fs::remove_file(&path).is_ok() {
                stats.files += 1;
                stats.bytes += len;
            }
        } else {
            total_bytes = total_bytes.saturating_add(len);
            kept.push((path, last_used, len));
        }
    }
    if total_bytes > max_bytes {
        kept.sort_by_key(|(_, used, _)| *used);
        for (path, _, len) in kept {
            if total_bytes <= max_bytes {
                break;
            }
            if std::fs::remove_file(&path).is_ok() {
                stats.files += 1;
                stats.bytes += len;
                total_bytes = total_bytes.saturating_sub(len);
            }
        }
    }
}

/// Parses `<base>.bad-<digits>` into `(base, timestamp)`.
fn split_bad_backup(name: &str) -> Option<(&str, u64)> {
    let (base, digits) = name.rsplit_once(".bad-")?;
    if base.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ts = digits.parse::<u64>().ok()?;
    Some((base, ts))
}

/// Sweeps `<settings_dir>`: keeps only the newest `.bad-<seconds>` backup per base filename, and
/// removes `.tmp` leftovers older than `tmp_max_age`.
fn sweep_settings_leftovers(dir: &Path, tmp_max_age: Duration, now: std::time::SystemTime, stats: &mut SweepStats) {
    let Ok(dir_meta) = std::fs::symlink_metadata(dir) else { return };
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut bad_groups: std::collections::HashMap<String, Vec<(u64, std::time::SystemTime, PathBuf, u64)>> =
        std::collections::HashMap::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if let Some((base, ts)) = split_bad_backup(name) {
            let mtime = meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            bad_groups.entry(base.to_string()).or_default().push((ts, mtime, path, meta.len()));
        } else if name.ends_with(".tmp") && entry_age(&meta, now).is_some_and(|age| age >= tmp_max_age) {
            let len = meta.len();
            if std::fs::remove_file(&path).is_ok() {
                stats.files += 1;
                stats.bytes += len;
            }
        }
    }
    for (_, mut copies) in bad_groups {
        if copies.len() <= 1 {
            continue;
        }
        copies.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        for (_, _, path, len) in copies.into_iter().skip(1) {
            if std::fs::remove_file(&path).is_ok() {
                stats.files += 1;
                stats.bytes += len;
            }
        }
    }
}

fn is_cached_world_image(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg") || lower.ends_with(".webp") || lower.ends_with(".img")
}

/// LF-3: one-shot sweep of unbounded cache directories (`dragged`, legacy `thumbs`, `worlds` images,
/// `captures`) and duplicate `.bad-*` / stale `.tmp` files beside settings.
fn sweep_caches_in(cache_dir: &Path, settings_dir: Option<&Path>, now: std::time::SystemTime) -> SweepStats {
    let mut stats = SweepStats::default();
    sweep_tree_by_age(&cache_dir.join("dragged"), DRAGGED_MAX_AGE, now, &mut stats);

    // Legacy `<cache>/thumbs` (replaced by `thumbs-v2`; never read again).
    let legacy_thumbs = cache_dir.join("thumbs");
    if let Ok(meta) = std::fs::symlink_metadata(&legacy_thumbs) {
        if !meta.file_type().is_symlink() && meta.is_dir() && std::fs::remove_dir_all(&legacy_thumbs).is_ok() {
            stats.dirs += 1;
        }
    }

    sweep_lru_files(
        &cache_dir.join("worlds"),
        is_cached_world_image,
        CACHE_IMAGE_MAX_AGE,
        CACHE_FOLDER_MAX_BYTES,
        now,
        &mut stats,
    );
    sweep_lru_files(
        &cache_dir.join("captures"),
        |name| name.to_ascii_lowercase().ends_with(".img"),
        CACHE_IMAGE_MAX_AGE,
        CACHE_FOLDER_MAX_BYTES,
        now,
        &mut stats,
    );

    if let Some(dir) = settings_dir {
        sweep_settings_leftovers(dir, SETTINGS_TMP_MAX_AGE, now, &mut stats);
    }
    stats
}

/// The updates folder as this app writes it (batch 1214; Astra 1214 #3, #5). "Install Stable now" and the update check
/// can download at once; the first to be ready tidied the folder, the other's part with it, and the other failed naming
/// it (production 574: "updates: NotFound (os 2)" 5 s after 0.3.13 was ready). Now:
/// - one writer a setup ([`Writer`], admitted before its part is read): a second request for the same version joins the
///   one under way (two writers appending to one part made a file of both);
/// - the end of a download (its note, the cleanup) and every other cleanup are one at a time under this lock, each reading
///   the note as it is then: a download that may not be installed any more takes only its own files away, never a newer
///   note or setup.
struct Folder {
    /// The versions whose setup is being written; [`tidy`] leaves their files alone.
    writers: Vec<String>,
}

static FOLDER: Mutex<Folder> = Mutex::new(Folder { writers: Vec::new() });

/// The release feeds' reads, failing for a while ([`super::streak::Quiet::warns`]).
static UPDATES_FEED: super::streak::Quiet = super::streak::Quiet::new("updates"); // i18n: not shown (the log)

/// The channel policy's reads, likewise.
static UPDATES_POLICY: super::streak::Quiet = super::streak::Quiet::new("updates policy"); // i18n: not shown (the log)

/// What stopped the downloads of this run, by version: the log is told each once (production 12-18..12-21: 39 reports of one
/// connection that froze the same way at every try).
static DOWNLOADS_SAID: Mutex<std::collections::BTreeSet<(String, String)>> = Mutex::new(std::collections::BTreeSet::new());

/// Whether the log is to be told that `version`'s download stopped at `step` for `cause`: the first time this run.
fn download_failure_is_new(said: &mut std::collections::BTreeSet<(String, String)>, version: &str, step: &str, cause: &str) -> bool {
    said.insert((version.to_string(), format!("{step}: {cause}")))
}

/// Which addresses a download was asked of and what answered there, for the log: only the source's words and numbers.
struct AskedOf<'a>(&'a [orbiters_update::net::Asked]);

impl std::fmt::Display for AskedOf<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, a) in self.0.iter().enumerate() {
            write!(f, "{}{} ({}, {}) brought {} bytes", if i == 0 { "" } else { ", then " }, a.from, a.server, if a.ray { "cf-ray" } else { "no cf-ray" }, a.brought)?; // i18n: not shown (the log)
        }
        Ok(())
    }
}

impl orbiters_core::app_log::Plain for AskedOf<'_> {
    fn plain(&self) -> String {
        self.to_string()
    }
}

/// The one writer of a version's setup, while it lives.
struct Writer(String);

impl Writer {
    /// The writer of `version`'s setup; `None` when a download of it is under way already (this request joins it).
    fn admit(version: &str) -> Option<Self> {
        let mut folder = FOLDER.locked();
        if folder.writers.iter().any(|v| v == version) {
            return None;
        }
        folder.writers.push(version.to_string());
        Some(Self(version.to_string()))
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let mut folder = FOLDER.locked();
        if let Some(at) = folder.writers.iter().position(|v| *v == self.0) {
            folder.writers.remove(at);
        }
    }
}

/// A download of `version` that may not be installed any more: its setup and part go from `dir`, unless the note there is
/// of that very version (then they are the note's); nothing else is touched (under [`FOLDER`]).
fn drop_own(dir: &Path, version: &str) {
    let noted = std::fs::read(dir.join(READY_FILE)).ok().and_then(|b| serde_json::from_slice::<Ready>(&b).ok());
    if noted.is_some_and(|r| r.version == version) {
        return;
    }
    let name = orbiters_update::setup_file(version).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.is_empty() {
        return;
    }
    let _ = std::fs::remove_file(dir.join(&name));
    let _ = std::fs::remove_file(dir.join(format!("{name}.part")));
}

/// Whether `state` is another version's update ready: a download of `version` that ends, well or not, leaves it as it is.
fn another_ready(state: &UpdateState, version: &str) -> bool {
    matches!(state, UpdateState::Ready { version: ready, .. } | UpdateState::Restarting { version: ready, .. } if ready != version)
}

/// [`tidy`] in `dir`, sparing the setups (and their parts) of the versions `under_way`.
fn tidy_in(dir: &Path, keep: Option<&str>, under_way: &[String]) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let name_of = |version: &str| orbiters_update::setup_file(version).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let spared: Vec<String> = under_way.iter().flat_map(|v| { let n = name_of(v); [format!("{n}.part"), n] }).collect();
    let kept = keep.map(name_of);
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let keep_this = kept.as_ref().is_some_and(|k| *k == name) || (keep.is_some() && name == READY_FILE) || spared.contains(&name);
        if !keep_this {
            // One still running (the setup that just started this app) goes next time.
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// A sandboxed service (`--hidden --sandbox`, `children::sandboxed_service`) never updates itself: the updates folder, the
/// update ready in it and the setup it would start are the person's own install's (`orbiters_update` keeps them by Windows
/// account, not by the app's sandbox). 2026-12-04: a test's service started from a copy of an older install found the
/// person's downloaded update ready, marked it started and ran that real setup over the copy, which pointed the person's
/// installed-apps entry and shortcuts at the copy.
fn sandboxed() -> bool {
    // A sandboxed service, or a program the VR sandbox started for a test (any build profile, batch 1207): never an update.
    crate::children::sandboxed_service().is_some() || crate::steamvr_start::sandbox_test_app()
}

/// Whether an update can never replace this app where it is ([`crate::state::UpdateStatus::to_move`]): a Mac's alone.
fn to_move(_app: &Path) -> bool {
    #[cfg(target_os = "macos")]
    return crate::mac_update::on_a_read_only_disk(_app);
    #[cfg(not(target_os = "macos"))]
    false
}

/// The setup to install before the app starts: one that was ready, newer than this app and never started; it is
/// marked started. Returns it and the install folder. `found` is called once there is one, before its file is checked (the whole
/// of it is read: a second or more on a busy computer) and started: the person is told by then.
pub fn pending_setup(found: impl FnOnce()) -> Option<(PathBuf, PathBuf)> {
    if sandboxed() {
        return None;
    }
    waiting_setup(found, |_| true, || true)
}

/// Whether the update waiting is installed at this Quit: only one the person asked for (`by_person`: never a restart, a setup
/// or an uninstall asking the app to leave, a crash), with nothing under way that a restart to update would wait for
/// (`busy`: [`crate::state::Snapshot::busy_with`]), and never as Windows ends (`windows_ends`), which would cut the setup
/// short. Otherwise the next start installs it.
pub fn installs_at_quit(by_person: bool, busy: Option<&'static str>, windows_ends: bool) -> bool {
    by_person && busy.is_none() && !windows_ends
}

/// [`pending_setup`], for an app the person quits: the same checks. Going back a version is left to the next start: that
/// version's setup may be older than this way of installing. `go_on` is asked last, once the setup's file was read.
#[cfg(any(windows, target_os = "macos"))]
pub fn setup_at_quit(found: impl FnOnce(), go_on: impl FnOnce() -> bool) -> Option<(PathBuf, PathBuf)> {
    if sandboxed() {
        return None;
    }
    waiting_setup(found, goes_at_quit, go_on)
}

/// Whether `ready` may be installed at a Quit ([`setup_at_quit`]).
#[cfg(any(windows, target_os = "macos", test))]
fn goes_at_quit(ready: &Ready) -> bool {
    ready.purpose == Purpose::Update
}

/// The setup waiting, checked as every hand-over is, and marked started (`wanted`, `go_on`: nothing is when they say no).
fn waiting_setup(found: impl FnOnce(), wanted: impl FnOnce(&Ready) -> bool, go_on: impl FnOnce() -> bool) -> Option<(PathBuf, PathBuf)> {
    let (dir, record) = InstallRecord::of_this_program()?;
    let ready = read_ready()?;
    if ready.started || !wanted(&ready) {
        return None;
    }
    if to_move(&dir) {
        log_info!("updates: {version} waits until the app is moved off its read-only disk", version = ready.version); // i18n: not shown (a log's line)
        return None;
    }
    // With the channel, the environment and the policy of now: what the person chose since the download wins.
    let (in_settings, development) = settings_choice();
    let key = orbiters_update::public_key()?;
    let store = orbiters_update::policy_store();
    let at = Handover { key, store: &store, current: orbiters_core::app_version(), in_settings: in_settings.as_deref(), development, record: &record };
    if let Err(why) = authorized(&ready, &at) {
        log_info!("updates: the downloaded {version} is not installed: {why}", version = ready.version, why = why);
        tidy(None);
        return None;
    }
    let setup = orbiters_update::setup_file(&ready.version);
    if !setup.is_file() {
        return None;
    }
    found();
    if !verified(&setup, &ready) || !go_on() {
        return None;
    }
    // Going back a version: the settings are copied aside now, right before the setup replaces this build, or nothing is
    // installed.
    if ready.purpose != Purpose::Update {
        if let Err(e) = keep_settings_before(&orbiters_core::paths::settings_file(), &ready.version) {
            log_warn!("updates: {version} is not installed: the settings could not be kept aside ({e})", version = ready.version, e = e);
            return None;
        }
    }
    // Started once only: without the mark on disk, a setup that fails would start again at every start.
    write_ready(&Ready { started: true, ..ready }).ok()?;
    Some((setup, dir))
}

/// Starts `setup` to update the install in `dir` once this app has quit, then start it again (`hidden`: in the tray,
/// as it was). Not in the service's job: it outlives the app.
#[cfg(target_os = "macos")]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<Option<std::process::Child>> {
    crate::mac_update::start(setup, dir, hidden).map(|()| None)
}

/// Starts `setup` to update the install in `dir` once this app has quit, then start it again (`hidden`: in the tray,
/// as it was). Not in the service's job: it outlives the app. Its process, for who waits for its window.
#[cfg(windows)]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<Option<std::process::Child>> {
    let mut cmd = std::process::Command::new(setup);
    cmd.arg("--update").arg("--dir").arg(dir).arg("--relaunch");
    if hidden {
        cmd.arg("--hidden");
    }
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::children::start_new(&mut cmd, Duration::from_secs(6)).map(Some)
}

/// The arguments of a setup started at the person's Quit: no window, and the app stays closed.
#[cfg(windows)]
fn at_quit_args(dir: &Path) -> Vec<std::ffi::OsString> {
    ["--update", "--silent", orbiters_update::at_quit::ARGUMENT, "--dir"].map(Into::into).into_iter().chain([dir.into()]).collect()
}

/// Starts `setup` to update the install in `dir` once this app has gone, for good. Not in the service's job, as [`start_setup`].
#[cfg(windows)]
pub fn start_setup_at_quit(setup: &Path, dir: &Path) -> std::io::Result<std::process::Child> {
    let mut cmd = std::process::Command::new(setup);
    cmd.args(at_quit_args(dir));
    cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    crate::children::start_new(&mut cmd, orbiters_update::starts::FREE_WITHIN)
}

/// The Mac's: the application is swapped once this app has gone, and stays closed (`crate::mac_update`).
#[cfg(target_os = "macos")]
pub fn start_setup_at_quit(setup: &Path, dir: &Path) -> std::io::Result<std::process::Child> {
    crate::mac_update::start_at_quit(setup, dir)
}

/// Not yet on Linux, and never Windows' setup.
#[cfg(target_os = "linux")]
pub fn start_setup(setup: &Path, dir: &Path, hidden: bool) -> std::io::Result<Option<std::process::Child>> {
    crate::linux::update::start(setup, dir, hidden).map(|()| None)
}

/// The channel the person chose: in Settings (a channel there is), else in the setup; `None`: none chosen, the feed's
/// default is followed.
fn chosen_channel(in_settings: Option<&str>, record: &InstallRecord) -> Option<String> {
    match in_settings {
        Some(channel) if orbiters_update::channels::is_channel(channel) => Some(channel.to_string()),
        _ if record.channel_chosen && orbiters_update::channels::is_channel(&record.channel) => Some(record.channel.clone()),
        _ => None,
    }
}

/// Right before an older build replaces this one: the app's settings file (`settings`: `orbiters_core::paths::
/// settings_file`, the Mac's `orbiters-desktop/settings.json` as well as Windows' `Orbiters/Desktop/settings.json`; review
/// CH-05) copied beside it as `settings.json.before-<version>`, whole or not at all, since the older build drops what it
/// does not know when it saves them. No settings file is nothing to keep; a copy that fails is an error, and the older
/// build is then not installed.
fn keep_settings_before(settings: &Path, version: &str) -> std::io::Result<()> {
    if !settings.exists() {
        return Ok(());
    }
    let copy = settings.with_file_name(format!("settings.json.before-{version}"));
    orbiters_core::write_atomic(&copy, &std::fs::read(settings)?)
}

impl Controller {
    /// Schedules the one-shot low-priority cache sweep (LF-3) on the IO scheduler after a short delay. Started beside
    /// [`Self::start_updates`], not inside it: whatever runs in a sandboxed service, its first step is to stop.
    pub(super) fn start_cache_sweep(self: &Shared) {
        if cfg!(test) || sandboxed() {
            return;
        }
        use super::scheduler::{Lane, Step};
        let mut waited = false;
        self.schedule(Lane::Io, "cache-sweep", |_| (), move |c| {
            if c.quitting.load(Ordering::Relaxed) {
                return Step::Done;
            }
            if !waited {
                waited = true;
                return Step::Wait(Some(CACHE_SWEEP_DELAY));
            }
            let cache = orbiters_core::paths::cache_dir();
            let settings = orbiters_core::paths::settings_file().parent().map(Path::to_path_buf);
            let swept = sweep_caches_in(&cache, settings.as_deref(), std::time::SystemTime::now());
            if swept.files > 0 || swept.dirs > 0 {
                // i18n: not shown (a log's line)
                log_info!(
                    "cache sweep: removed {files} files and {dirs} legacy folders ({kb} KB)",
                    files = swept.files,
                    dirs = swept.dirs,
                    kb = swept.bytes / 1024
                );
            }
            Step::Done
        });
    }

    /// What's new and the updates ([`Self::start_release_notes`], then [`Self::start_updates`]), on a thread and once the window
    /// may link: right after an update they write and delete files the antivirus may still be reading and wait for the disk, for
    /// as long as Windows makes them (2026-12-23: a start's window came 4 min 42 s late, held up in this part of it).
    pub(crate) fn start_updating(self: &Shared) {
        let ctl = self.clone();
        std::thread::Builder::new().name("updates-start".into()).spawn(move || {
            let began = Instant::now();
            ctl.start_release_notes();
            let notes = began.elapsed();
            ctl.start_updates();
            if began.elapsed() >= Duration::from_secs(2) {
                // A line of the log, no report: nothing waits for this thread (production 12-24: 11 of 10 people, 2 to 75 s of a busy disk).
                // i18n: not shown (the log)
                log_info!("updates: their start took {all} ms, the release notes {notes} ms of it", all = began.elapsed().as_millis() as u64, notes = notes.as_millis() as u64);
            }
        }).or_log("a thread could not be started");
    }

    /// Starts looking for updates, for an app the setup installed.
    pub(super) fn start_updates(self: &Shared) {
        if !orbiters_core::here::HERE.updates || sandboxed() {
            return;
        }
        let Some((dir, record)) = InstallRecord::of_this_program() else { return };
        if orbiters_update::public_key().is_none() {
            log_info!("updates: this build has no release key; it does not update itself");
            return;
        }
        // An update that installed (this app is its version or newer) leaves its setup behind, and one that may no longer
        // be installed goes (review CH-02).
        let settings = self.view().settings.clone();
        let keep = read_ready().is_some_and(|ready| {
            let store = orbiters_update::policy_store();
            let key = orbiters_update::public_key().unwrap_or_default();
            let at = Handover { key, store: &store, current: orbiters_core::app_version(), in_settings: settings.update_channel.as_deref(), development: settings.development, record: &record };
            authorized(&ready, &at).is_ok()
        });
        if !keep {
            tidy(None);
        }
        let chosen = chosen_channel(self.view().settings.update_channel.as_deref(), &record);
        let to_move = to_move(&dir);
        self.update(|s| {
            s.update.enabled = true;
            s.update.to_move = to_move;
            // Until the feed's policy is read: the choice, else the built-in default.
            s.update.channel = chosen.clone().unwrap_or_else(|| orbiters_update::channels::DEFAULT_CHANNEL.into());
            s.update.chosen = chosen.is_some();
        });
        // Its setup blocked by Windows at the last restart or at this start (`setup_refused`): said now, before any look.
        if let Some(ready) = read_ready().filter(|r| keep && r.blocked && verified(&orbiters_update::setup_file(&r.version), r)) {
            self.show_blocked(ready);
        }
        {
            let mut u = self.updates.locked();
            u.install = Some(dir);
            u.record = Some(record);
            u.asked = false;
        }
        use super::scheduler::{Lane, Step};
        let mut next = Instant::now() + FIRST_LOOK;
        self.schedule(Lane::Io, "updates", |s| s.update.restart_when_idle, move |c| {
            if c.quitting.load(Ordering::Relaxed) {
                return Step::Done;
            }
            let asked = std::mem::replace(&mut c.updates.locked().asked, false);
            if asked {
                c.updates.locked().stopped = None;
            }
            if asked || Instant::now() >= next {
                let looked = c.look_for_update();
                let after = next_look(looked, orbiters_update::development());
                // i18n: not shown (a log's line)
                log_info!("updates: the look was {looked:?}; the next look in {secs} s", looked = looked, secs = after.as_secs());
                next = Instant::now() + after;
            }
            let waiting = c.view().update.restart_when_idle;
            if waiting && c.busy_with().is_none() {
                c.restart_to_update(true, true);
            }
            let until = next.saturating_duration_since(Instant::now());
            Step::Wait(Some(if waiting { IDLE_POLL.min(until) } else { until }))
        });
    }

    /// What's new (batch 1216 [6], [`crate::release_notes`]): at the start, before [`Self::start_updates`] tidies the updates
    /// folder, the notes of the update that installed this version are kept from its downloaded note, and the versions
    /// whose notes the window shows are put in the state. Nothing is asked of the network.
    pub(super) fn start_release_notes(self: &Shared) {
        let running = crate::release_notes::running();
        let _write = RELEASE_NOTES.locked();
        let path = crate::release_notes::file();
        let mut store = crate::release_notes::read_at(&path);
        let mut changed = false;
        // The downloaded update this start installed: its note is still there, started, of this very version.
        let installed = if sandboxed() { None } else { read_ready().filter(|r| r.started && r.version == running) };
        if let Some(ready) = &installed {
            let released = ready.signed.as_ref().and_then(|s| serde_json::from_str::<Release>(&s.release).ok()).map(|r| r.released).unwrap_or_default();
            changed |= store.keep(&ready.version, &released, &ready.notes);
        }
        let show = crate::release_notes::to_show(&running, &store, installed.is_some());
        if show.is_empty() {
            changed |= store.mark_seen(&running);
        }
        if changed {
            if let Err(e) = crate::release_notes::write_at(&path, &store) {
                log_warn!("release notes: {}: {e}", path.display(), e = e);
            }
        }
        let versions: Vec<String> = show.into_iter().map(|k| k.version).collect();
        if !versions.is_empty() {
            // i18n: not shown (a log's line)
            log_info!("release notes: What's new shows {versions:?} when the window is first shown", versions = versions);
        }
        self.update(|s| s.update.whats_new = versions);
    }

    /// Keeps the notes of `releases` the feed offered that are this version or one to download ([`crate::release_notes`]).
    fn keep_release_notes<'a>(&self, releases: impl IntoIterator<Item = &'a Release>) {
        let _write = RELEASE_NOTES.locked();
        let path = crate::release_notes::file();
        let mut store = crate::release_notes::read_at(&path);
        let mut changed = false;
        for r in releases {
            changed |= store.keep(&r.version, &r.released, &r.notes);
        }
        if changed {
            if let Err(e) = crate::release_notes::write_at(&path, &store) {
                log_warn!("release notes: {}: {e}", path.display(), e = e);
            }
        }
    }

    /// The window was closed on What's new: this version's notes were seen.
    fn release_notes_seen(&self) {
        {
            let _write = RELEASE_NOTES.locked();
            let path = crate::release_notes::file();
            let mut store = crate::release_notes::read_at(&path);
            if store.mark_seen(&crate::release_notes::running()) {
                if let Err(e) = crate::release_notes::write_at(&path, &store) {
                    log_warn!("release notes: {}: {e}", path.display(), e = e);
                }
            }
        }
        self.update_if(|s| !std::mem::take(&mut s.update.whats_new).is_empty());
    }

    /// Lets the service restart the app into a setup.
    pub fn set_restarter(&self, restarter: Restarter) {
        self.updates.locked().restarter = Some(restarter);
    }

    /// What a restart would cut short now.
    pub fn busy_with(&self) -> Option<&'static str> {
        self.snapshot.locked().busy_with()
    }

    pub fn update_action(self: &Shared, action: UpdateAction) {
        if sandboxed() {
            // What's new is the app's own notes, not an update: in a sandbox too.
            if action == UpdateAction::NotesSeen {
                self.release_notes_seen();
            }
            return;
        }
        match action {
            UpdateAction::NotesSeen => self.release_notes_seen(),
            UpdateAction::Check => {
                self.update_if(|s| {
                    if matches!(s.update.state, UpdateState::Idle | UpdateState::Failed { .. }) {
                        s.update.state = UpdateState::Checking;
                        true
                    } else {
                        false
                    }
                });
                self.updates.locked().asked = true;
                self.rests.wake("updates");
            }
            UpdateAction::Restart { now } => self.restart_to_update(now, false),
            UpdateAction::CancelRestart => {
                self.update_if(|s| std::mem::replace(&mut s.update.restart_when_idle, false));
            }
            UpdateAction::InstallStable => {
                self.update_if(|s| {
                    if !matches!(s.update.state, UpdateState::Restarting { .. }) {
                        s.update.state = UpdateState::Checking;
                        true
                    } else {
                        false
                    }
                });
                let c = self.clone();
                let _ = std::thread::Builder::new().name("updates-stable".into()).spawn(move || c.install_stable());
            }
        }
    }

    /// "Install Stable now": the latest stable release, downloaded to replace this newer build, once it may
    /// ([`authorized`] for [`Purpose::Stable`]: Stable chosen, not withdrawn, a data format this build's data reads). The
    /// settings are copied aside at the hand-over.
    fn install_stable(self: &Shared) {
        let Some(key) = orbiters_update::public_key() else { return };
        let (release, signed) = match orbiters_update::net::fetch_signed_release(orbiters_update::STABLE, &key) {
            Ok(both) => both,
            Err(e) => {
                let message = tr!("Orbiters could not be asked for updates ({error}).", error = format!("{e:#}"));
                self.update(|s| s.update.state = UpdateState::Failed { message });
                return;
            }
        };
        if let Err(why) = orbiters_update::channels::downgrade(&release, orbiters_update::channels::DATA_FORMAT) {
            self.notify(NoticeKind::Warning, why.clone());
            self.update(|s| s.update.stable_refused = Some(why));
            return;
        }
        self.download_update(release, signed, Purpose::Stable);
    }

    /// The policy this install goes by now: the feed's, asked now, continued from the one accepted last for this feed
    /// (never an older one, never forgetting withdrawals when the feed cannot be read: review CH-03), remembered when new.
    fn current_policy(key: &[u8; 32]) -> Result<orbiters_update::channels::Policy, String> {
        use orbiters_update::channels;
        let store = orbiters_update::policy_store();
        let feed = orbiters_update::feed();
        let fetched = orbiters_update::net::fetch_policy(key);
        match &fetched {
            // An answer that is none of the feed's (a network's filter: production 12-18 and 12-19, from two people whose
            // other connections were cut too) passes with the network, and says its status; one that does not check out is
            // said at once.
            channels::Fetched::Failed(phase, _) => {
                let answered_for = matches!(phase, channels::PolicyFailure::Status(_) | channels::PolicyFailure::Headers | channels::PolicyFailure::Body);
                let (why, status) = (orbiters_core::app_log::Word(phase.reason()), phase.status().unwrap_or(0));
                if UPDATES_POLICY.warns_at(Instant::now(), false, answered_for) {
                    log_warn!("updates: the channel policy: {why}, HTTP {status}", why = why, status = status);
                } else {
                    log_info!("updates: the channel policy: {why}, HTTP {status}", why = why, status = status);
                }
            }
            // No answer (offline, a timeout, a restart: production 12-12..12-14 as warnings): the release feeds asked next
            // say whether that lasts.
            channels::Fetched::Unreached(why) => log_info!("updates: the channel policy not reached: {why}", why = why),
            _ => {}
        }
        let (policy, new) = channels::continue_policy(channels::remembered(&store, &feed, key), fetched)?;
        if let Some(bytes) = new {
            if let Err(e) = channels::remember(&store, &feed, &bytes) {
                log_warn!("updates: {}: {e}", store.display(), e = e);
            }
        }
        Ok(policy)
    }

    /// Asks the feed's policy and the releases of the channel this install follows; downloads the one [`choose`] picks:
    /// a newer one, or the build the policy names in place of this one when it was withdrawn.
    ///
    /// [`choose`]: orbiters_update::channels::choose
    ///
    /// [`Looked::Incomplete`] when a feed of the channel could not be read: the updates thread looks again soon
    /// ([`next_look`]), and a look that found nothing newer says it was incomplete instead of "Up to date" (review UP-13).
    fn look_for_update(self: &Shared) -> Looked {
        use orbiters_update::channels::{self, Choice};
        let Some(key) = orbiters_update::public_key() else { return Looked::Complete };
        let ready = matches!(self.snapshot.locked().update.state, UpdateState::Ready { .. } | UpdateState::Restarting { .. });
        if !ready {
            self.update(|s| s.update.state = UpdateState::Checking);
        }
        // Never read a policy and none can be read now: no update this time (a withdrawal it may hold is not known).
        let policy = match Self::current_policy(&key) {
            Ok(policy) => policy,
            Err(why) => {
                if !ready {
                    let message = tr!("Orbiters could not be asked for updates ({error}).", error = why);
                    self.update(|s| s.update.state = UpdateState::Failed { message });
                }
                return Looked::Incomplete;
            }
        };
        let record = self.updates.locked().record.clone();
        let chosen = record.as_ref().and_then(|r| chosen_channel(self.view().settings.update_channel.as_deref(), r));
        let channel = chosen.clone().unwrap_or_else(|| policy.default_channel.clone());
        self.update(|s| {
            s.update.channel = channel.clone();
            s.update.chosen = chosen.is_some();
        });
        // What is ready may not be any more (another channel, a withdrawal): it goes first.
        let settings = self.view().settings.clone();
        self.revalidate_ready(settings.update_channel.as_deref(), settings.development);
        // Settings › About, Get every nightly: the newest nightly, not the one orbiters.cc offers everyone.
        orbiters_update::set_every_nightly(settings.every_nightly);
        let ready = matches!(self.snapshot.locked().update.state, UpdateState::Ready { .. } | UpdateState::Restarting { .. });
        let mut offered = Vec::new();
        let mut failure = None;
        for file in channels::feeds_of(&channel) {
            match orbiters_update::net::fetch_signed_release(file, &key) {
                Ok(both) => {
                    UPDATES_FEED.answered();
                    offered.push(both)
                }
                // Nothing out on this channel yet.
                Err(e) if orbiters_update::net::none_published(&e) => {}
                Err(e) => {
                    // Offline, a timeout, a restart (production 12-12..12-14: "updates: …: HTTP 503", "os 11001"): a line of
                    // the log; a warning once that lasted, or for anything else (a signature that does not check out).
                    if UPDATES_FEED.warns_late(&e) {
                        log_warn!("updates: {file}: {e:#}", file = file, e = e);
                    } else {
                        log_info!("updates: {file}: {e:#}", file = file, e = e);
                    }
                    failure.get_or_insert(e);
                }
            }
        }
        if offered.is_empty() {
            if let Some(e) = failure {
                if !ready {
                    let error = format!("{e:#}");
                    let message = if orbiters_update::development() {
                        tr!("The development server could not be asked for updates ({error}).", error = error)
                    } else {
                        tr!("Orbiters could not be asked for updates ({error}).", error = error)
                    };
                    self.update(|s| s.update.state = UpdateState::Failed { message });
                }
                return Looked::Incomplete;
            }
        }
        // Each feed is the channel's own answer: one that could not be read is kept, not covered by another that answered.
        let looked = if failure.is_some() { Looked::Incomplete } else { Looked::Complete };
        let checked = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default();
        let current = orbiters_core::app_version();
        let releases: Vec<Release> = offered.iter().map(|(r, _)| r.clone()).collect();
        // This very version on the feed: its notes, for About's What's new (a fresh install has none yet).
        self.keep_release_notes(releases.iter().filter(|r| r.version == current));
        let signed_of = |release: &Release| offered.iter().find(|(r, _)| r == release).map(|(_, s)| s.clone());
        // On stable with a newer (nightly) build: the latest stable, for "Install Stable now", and why not when it cannot.
        // (Never a withdrawn one: the button installs what it shows, checked again at the hand-over, CH-04.)
        let behind = channels::stable_behind(&channel, current, &releases, &policy).cloned();
        self.update(|s| {
            s.update.checked = Some(checked);
            s.update.stable_behind = behind.as_ref().map(|r| r.version.clone());
            s.update.stable_refused = behind.as_ref().and_then(|r| channels::downgrade(r, channels::DATA_FORMAT).err());
        });
        let (release, purpose) = match channels::choose(&channel, current, channels::DATA_FORMAT, &releases, &policy) {
            Choice::Update(release) => (release, Purpose::Update),
            Choice::Rollback(release) => {
                orbiters_core::diagnostics::event("update check: this version was withdrawn, going back", &[orbiters_core::diagnostics::Fact::version("version", &release.version)]); // i18n: not shown (a diagnostics event)
                (release, Purpose::Rollback)
            }
            Choice::RollbackRefused(_, why) => {
                self.update(|s| s.update.state = UpdateState::Failed { message: tr!("This version was taken back because of a problem. {why}", why = why) });
                return looked;
            }
            Choice::Stay => {
                // What is still ready was checked above (a stable chosen on purpose stays); nothing else is. The note is read
                // again under the folder's lock: one a download noted while the feed was asked is that download's to keep.
                if !ready {
                    let folder = FOLDER.locked();
                    if read_ready().is_none() {
                        tidy_in(&orbiters_update::updates_dir(), None, &folder.writers);
                    }
                    drop(folder);
                    // Nothing newer among the feeds that answered; one that did not may have had it: not "up to date".
                    let after = stayed(failure.as_ref().map(|e| format!("{e:#}")));
                    self.update_if(|s| {
                        let checking = matches!(s.update.state, UpdateState::Checking);
                        if checking {
                            s.update.state = after.clone();
                            s.update.download_failed = None;
                        }
                        checking
                    });
                }
                return looked;
            }
        };
        // A valid offer of a feed that answered is taken even when another feed failed (a newer stable while nightly is down).
        let same = matches!(&self.view().update.state, UpdateState::Ready { version, .. } if *version == release.version);
        if !same {
            let Some(signed) = signed_of(&release) else { return looked };
            if self.updates.locked().stopped.as_deref() == Some(release.version.as_str()) {
                self.say_stopped(&release.version);
                return looked;
            }
            // Its notes are kept now: shown at its first start, also when a newer download replaces it before a restart.
            self.keep_release_notes([&release]);
            orbiters_core::diagnostics::event("update check: a newer version found, downloading", &[orbiters_core::diagnostics::Fact::version("version", &release.version)]); // i18n: not shown (a diagnostics event)
            self.download_update(release, signed, purpose);
        }
        looked
    }

    /// Whether `ready` may be installed now, with the channel chosen in `in_settings`, the environment `development` and
    /// the policy accepted last ([`authorized`]).
    fn authorize_ready(&self, ready: &Ready, in_settings: Option<&str>, development: bool) -> Result<Release, String> {
        let key = orbiters_update::public_key().ok_or_else(|| "this build has no release key".to_string())?; // i18n: not shown (a log line)
        let record = self.updates.locked().record.clone().ok_or_else(|| "not an installed copy".to_string())?; // i18n: not shown (a log line)
        let store = orbiters_update::policy_store();
        authorized(ready, &Handover { key, store: &store, current: orbiters_core::app_version(), in_settings, development, record: &record })
    }

    /// Drops the downloaded update at once when it may no longer be installed: called when the channel or the environment
    /// changes (`in_settings`, `development`: the new settings), and before each look (review CH-02). A download still
    /// running is checked again when it ends.
    pub(super) fn revalidate_ready(self: &Shared, in_settings: Option<&str>, development: bool) {
        // The note as it is now, and its cleanup, under the folder's lock: a download that ends meanwhile waits.
        let folder = FOLDER.locked();
        let Some(ready) = read_ready() else { return };
        if let Err(why) = self.authorize_ready(&ready, in_settings, development) {
            log_info!("updates: the downloaded {version} is dropped: {why}", version = ready.version, why = why);
            tidy_in(&orbiters_update::updates_dir(), None, &folder.writers);
            drop(folder);
            self.update_if(|s| {
                let was = matches!(&s.update.state, UpdateState::Ready { version, .. } if *version == ready.version);
                if was {
                    s.update.state = UpdateState::Idle;
                    s.update.restart_when_idle = false;
                }
                was
            });
        }
    }

    fn say_stopped(self: &Shared, version: &str) {
        let message = tr!("The download of version {version} was stopped. Look now starts it again.", version = version);
        self.update_if(|s| {
            let mine = !another_ready(&s.update.state, version);
            if mine {
                s.update.state = UpdateState::Failed { message };
            }
            mine
        });
    }

    /// Downloads a release's setup (going on from an earlier try), notes it with its signed release, and tells the person
    /// it is ready, once it may still be installed (the channel may have changed while it downloaded).
    fn download_update(self: &Shared, release: Release, signed: orbiters_update::SignedRelease, purpose: Purpose) {
        let version = release.version.clone();
        let setup = orbiters_update::setup_file(&version);
        let older = purpose != Purpose::Update;
        let ready = Ready {
            version: version.clone(),
            sha256: release.installer.sha256.clone(),
            size: release.installer.size,
            notes: release.notes.clone(),
            started: false,
            older,
            purpose,
            signed: Some(signed),
            feed: orbiters_update::feed(),
            blocked: false,
            waited: false,
        };
        // The one writer of this setup, before anything of it is read; a second request joins the first.
        let Some(_writer) = Writer::admit(&version) else {
            log_info!("updates: {version} is downloading already", version = version); // i18n: not shown (a log's line)
            return;
        };
        if !verified(&setup, &ready) {
            // A disk without room for it: said before a byte is asked for, with what is missing.
            let part = setup.with_file_name(format!("{}.part", setup.file_name().unwrap_or_default().to_string_lossy())).metadata().map_or(0, |m| m.len());
            let folder = orbiters_update::updates_dir();
            let there = folder.ancestors().find(|d| d.is_dir()).unwrap_or(&folder);
            if let Some(message) = crate::disk_full::no_room_for_update(&version, there, release.installer.size.saturating_sub(part)) {
                log_info!("updates: no room on the disk for {version}", version = version); // i18n: not shown (a log's line)
                orbiters_core::disk::found_full();
                self.update_if(|s| {
                    let mine = !another_ready(&s.update.state, &version);
                    if mine {
                        s.update.state = UpdateState::Failed { message };
                        s.update.download_failed = Some(version.clone());
                    }
                    mine
                });
                return;
            }
            self.update(|s| {
                s.update.state = UpdateState::Downloading { version: version.clone(), fraction: 0.0 };
                s.update.download_failed = None;
            });
            let mut shown = 0.0f32;
            let mut step = orbiters_update::net::Step("starting"); // i18n: not shown (the log)
            let started = std::time::Instant::now();
            let mut transfer = orbiters_update::net::Transfer::default();
            let stop = downloads::begin(downloads::UPDATE);
            stop.fetch_or(self.quitting.load(Ordering::Relaxed), Ordering::Relaxed);
            let downloaded = orbiters_update::net::download_traced(
                &release.installer,
                &setup,
                |have, total| {
                    let fraction = have as f32 / total.max(1) as f32;
                    if fraction < shown || fraction - shown >= 0.01 || fraction >= 1.0 {
                        shown = fraction;
                        self.update(|s| {
                            if let UpdateState::Downloading { fraction: f, .. } = &mut s.update.state {
                                *f = fraction;
                            }
                        });
                    }
                },
                &stop,
                &mut step,
                &mut transfer,
            );
            downloads::ended(downloads::UPDATE);
            if let Err(e) = downloaded {
                // The person's own Stop: nothing of it stays, and this version is not begun again by itself in this run.
                if stop.load(Ordering::Relaxed) && !self.quitting.load(Ordering::Relaxed) {
                    log_info!("updates: the download of {version} was stopped by the person", version = version); // i18n: not shown (a log's line)
                    let _ = std::fs::remove_file(orbiters_update::net::part_of(&setup));
                    self.updates.locked().stopped = Some(version.clone());
                    self.say_stopped(&version);
                    return;
                }
                // Stopped as the app quits: no failure (batch 1214, production 545: "updates: an error of words alone").
                if self.quitting.load(Ordering::Relaxed) || step == orbiters_update::net::STOPPED {
                    log_info!("updates: the download of {version} stopped", version = version); // i18n: not shown (a log's line)
                    return;
                }
                // Where it failed, and what (production 574: "updates: NotFound (os 2)" said no step).
                // (A computer without a network goes on from the part at the next look: 60222, 60246.)
                if !super::streak::offline(&e) && download_failure_is_new(&mut DOWNLOADS_SAID.locked(), &version, step.0, &orbiters_core::app_log::Plain::plain(&e)) {
                    log_warn!("updates: {step}, HTTP {status}, {have}/{size} bytes, partial {partial}, resumed {resumed}, {asked}, {ms} ms: {e:#}",
                        step = orbiters_core::app_log::Word(step.0), status = transfer.status.unwrap_or(0), have = transfer.received, size = release.installer.size,
                        partial = transfer.partial, resumed = transfer.resumed, asked = AskedOf(&transfer.asked), ms = started.elapsed().as_millis(), e = e);
                } else {
                    log_info!("updates: {step} again, HTTP {status}, {have}/{size} bytes, {ms} ms", // i18n: not shown (a log's line)
                        step = orbiters_core::app_log::Word(step.0), status = transfer.status.unwrap_or(0), have = transfer.received, size = release.installer.size, ms = started.elapsed().as_millis());
                }
                orbiters_core::diagnostics::event("update: the download failed", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
                let message = tr!("Version {version} could not be downloaded: {error}", version = version, error = e);
                self.update_if(|s| {
                    let mine = !another_ready(&s.update.state, &version);
                    if mine {
                        s.update.state = UpdateState::Failed { message };
                        s.update.download_failed = Some(version.clone());
                    }
                    mine
                });
                return;
            }
            if transfer.asked.len() > 1 {
                log_info!("updates: {version} came from elsewhere: {asked}", version = version, asked = AskedOf(&transfer.asked)); // i18n: not shown (a log's line)
            }
        }
        // Its note and the cleanup, one download at a time, with the note as it is now.
        let folder = FOLDER.locked();
        // The channel, the environment or the policy may have changed while it downloaded (review CH-02): then only its own
        // files go, and what another download made ready stays.
        let settings = self.view().settings.clone();
        if let Err(why) = self.authorize_ready(&ready, settings.update_channel.as_deref(), settings.development) {
            log_info!("updates: the downloaded {version} is dropped: {why}", version = version, why = why);
            drop_own(&orbiters_update::updates_dir(), &version);
            drop(folder);
            self.update_if(|s| {
                let mine = matches!(&s.update.state, UpdateState::Downloading { version: v, .. } if *v == version);
                if mine {
                    s.update.state = UpdateState::Idle;
                }
                mine
            });
            return;
        }
        // Noted already (it was started once): kept as it is, with whether Windows blocked its setup.
        let noted = same_note(read_ready(), &ready);
        let blocked = noted.as_ref().is_some_and(|r| r.blocked);
        if noted.is_none() {
            // Ready only once noted: the restart reads the note, and without it would call the setup damaged.
            if let Err(e) = write_ready(&ready) {
                drop(folder);
                if !self.quitting.load(Ordering::Relaxed) {
                    let message = tr!("Version {version} could not be downloaded: {error}", version = version, error = e);
                    self.update_if(|s| {
                        let mine = !another_ready(&s.update.state, &version);
                        if mine {
                            s.update.state = UpdateState::Failed { message };
                            s.update.download_failed = Some(version.clone());
                        }
                        mine
                    });
                }
                return;
            }
        }
        tidy_in(&orbiters_update::updates_dir(), Some(&version), &folder.writers);
        drop(folder);
        orbiters_core::diagnostics::event("update: downloaded and ready", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
        self.update(|s| s.update.state = UpdateState::Ready { version: version.clone(), notes: release.notes.clone(), older, blocked });
        // (One Windows blocked was said at the start already.)
        if self.view().update.to_move {
            self.notify(NoticeKind::Info, to_move_notice(&version));
        } else if !blocked {
            self.notify(NoticeKind::Info, tr!("Orbiters - N4N0 {version} is ready: restart it to update (Settings, About).", version = version));
        }
    }

    /// The setup of the update ready could not start (`e`): Windows blocking it is noted and said with what it means
    /// (production 12-13, os 4551: the person was told nothing and stayed on the old version); any other failure is said as
    /// it was.
    pub fn update_start_failed(&self, e: &std::io::Error) {
        self.update_start_failed_in(&orbiters_update::updates_dir(), e);
    }

    fn update_start_failed_in(&self, dir: &Path, e: &std::io::Error) {
        if !setup_refused_in(dir, e) {
            self.update_if(|s| match std::mem::take(&mut s.update.state) {
                UpdateState::Restarting { version, notes, older } => {
                    s.update.state = UpdateState::Ready { version, notes, older, blocked: false };
                    true
                }
                other => {
                    s.update.state = other;
                    false
                }
            });
            self.notify(NoticeKind::Error, tr!("The update could not start: {error}", error = e));
            return;
        }
        self.update_blocked(dir);
    }

    /// The parts of the app Windows refused to start ([`crate::children::blocked`]) as the window and Settings show them, each
    /// newly found one said once: Windows blocking a program inside the install as it blocks a setup (production 12-14,
    /// "capture worker: could not start (os 4551)", nothing said to the person). `seen`: the revision looked at last; the
    /// service looks every second, a number compared and nothing more.
    pub(crate) fn blocked_follow(&self, seen: &mut u64) {
        let revision = crate::children::blocked_revision();
        if revision == *seen {
            return;
        }
        *seen = revision;
        self.blocked_parts_are(crate::children::blocked());
    }

    /// `parts` are what Windows blocks now: shown, and the new ones said.
    pub(crate) fn blocked_parts_are(&self, parts: Vec<crate::state::BlockedPart>) {
        let mut new = Vec::new();
        self.update_if(|s| {
            if s.update.blocked_parts == parts {
                return false;
            }
            new = parts.iter().filter(|p| !s.update.blocked_parts.contains(p)).copied().collect();
            s.update.blocked_parts = parts.clone();
            true
        });
        for part in new {
            self.notify(NoticeKind::Warning, part.notice());
        }
    }

    /// At the start: the update noted `ready` and blocked by Windows shows so, and the person is told.
    fn show_blocked(&self, ready: Ready) {
        let version = ready.version.clone();
        self.update(|s| s.update.state = UpdateState::Ready { version: ready.version, notes: ready.notes, older: ready.older, blocked: true });
        self.notify(NoticeKind::Warning, blocked_notice(&version));
    }

    /// The update ready shows as blocked by Windows, and the person is told.
    fn update_blocked(&self, dir: &Path) {
        let mut version = None;
        self.update_if(|s| match std::mem::take(&mut s.update.state) {
            UpdateState::Ready { version: v, notes, older, .. } | UpdateState::Restarting { version: v, notes, older } => {
                version = Some(v.clone());
                s.update.state = UpdateState::Ready { version: v, notes, older, blocked: true };
                true
            }
            other => {
                s.update.state = other;
                false
            }
        });
        let version = version.or_else(|| read_ready_in(dir).map(|r| r.version)).unwrap_or_default();
        self.notify(NoticeKind::Warning, blocked_notice(&version));
    }

    /// Restarts into the downloaded update: at once when nothing would be cut short (or `now`), otherwise once the
    /// running work ends. `waited`: that is now.
    fn restart_to_update(self: &Shared, now: bool, waited: bool) {
        let (version, notes, older) = match self.view().update.state.clone() {
            UpdateState::Restarting { .. } => return,
            UpdateState::Ready { version, notes, older, .. } => (version, notes, older),
            _ => {
                self.notify(NoticeKind::Warning, tr("No update is ready yet."));
                return;
            }
        };
        if self.view().update.to_move {
            log_info!("updates: {version} waits until the app is moved off its read-only disk", version = version); // i18n: not shown (a log's line)
            self.notify(NoticeKind::Info, to_move_notice(&version));
            return;
        }
        if !now {
            if let Some(work) = self.busy_with() {
                let first = self.update_if(|s| !std::mem::replace(&mut s.update.restart_when_idle, true));
                if first {
                    self.notify(NoticeKind::Info, tr!("Orbiters - N4N0 restarts to update once {work} ends.", work = tr(work)));
                }
                return;
            }
        }
        self.update(|s| {
            s.update.restart_when_idle = false;
            s.update.state = UpdateState::Restarting { version: version.clone(), notes: notes.clone(), older };
        });
        let setup = orbiters_update::setup_file(&version);
        let Some(ready) = read_ready().filter(|r| r.version == version && verified(&setup, r)) else {
            // Gone or damaged since: it downloads again.
            tidy(None);
            orbiters_core::diagnostics::event("update: the download was damaged, downloading again", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
            let message = tr!("The downloaded update ({version}) was damaged: it downloads again.", version = version);
            self.update(|s| s.update.state = UpdateState::Failed { message });
            self.update_action(UpdateAction::Check);
            return;
        };
        // With the channel, environment and policy of now (a restart deferred until work ended included): review CH-02.
        let settings = self.view().settings.clone();
        if let Err(why) = self.authorize_ready(&ready, settings.update_channel.as_deref(), settings.development) {
            log_info!("updates: the downloaded {version} is not installed: {why}", version = version, why = why);
            tidy(None);
            self.update(|s| s.update.state = UpdateState::Idle);
            self.notify(NoticeKind::Warning, tr!("Version {version} is no longer for this install: Orbiters looks for updates again.", version = version));
            self.update_action(UpdateAction::Check);
            return;
        }
        // Going back a version: the settings are copied aside right before, or it is not installed (review CH-05).
        if ready.purpose != Purpose::Update {
            if let Err(e) = keep_settings_before(&orbiters_core::paths::settings_file(), &version) {
                let message = tr!("Version {version} is not installed: the settings could not be kept aside first ({error}).", version = version, error = e);
                self.update(|s| s.update.state = UpdateState::Failed { message });
                return;
            }
        }
        // Asked for by the person: it goes even when the mark could not be written.
        let _ = write_ready(&Ready { started: true, waited, ..ready });
        let u = self.updates.locked();
        match (&u.restarter, &u.install) {
            (Some(restart), Some(dir)) => {
                orbiters_core::diagnostics::event("update: restarting to install", &[orbiters_core::diagnostics::Fact::version("version", &version)]); // i18n: not shown (a diagnostics event)
                restart(&setup, dir)
            }
            _ => {
                drop(u);
                self.update(|s| s.update.state = UpdateState::Ready { version, notes, older, blocked: false });
                self.notify(NoticeKind::Error, tr("This window cannot restart Orbiters - N4N0 to update."));
            }
        }
    }
}

/// Whether a look read every feed of the channel it follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Looked {
    Complete,
    /// A feed could not be read (or the policy): what it may offer is not known yet.
    Incomplete,
}

/// When the updates thread looks next after a look that ended `looked`.
fn next_look(looked: Looked, development: bool) -> Duration {
    let every = if development { EVERY_DEVELOPMENT } else { EVERY };
    match looked {
        Looked::Complete => every,
        Looked::Incomplete => every.min(RETRY_SOON),
    }
}

/// What Settings shows after a look that found nothing newer: up to date, or, when a feed of the channel could not be read
/// (`failed`, its error), that the look was incomplete (review UP-13: a nightly feed answering 503 while stable answered
/// read as "Up to date").
pub(crate) fn stayed(failed: Option<String>) -> UpdateState {
    match failed {
        None => UpdateState::Idle,
        Some(error) => UpdateState::Failed {
            message: tr!("Not every update channel could be checked ({error}). Orbiters - N4N0 looks again in a few minutes.", error = error),
        },
    }
}

#[cfg(test)]
mod tests {
    /// Production 12-18..12-21: one connection that froze at every try sent 39 reports.
    #[test]
    fn a_download_that_stops_the_same_way_is_said_once() {
        let mut said = std::collections::BTreeSet::new();
        assert!(super::download_failure_is_new(&mut said, "1.2.3", "receiving", "timed out"));
        assert!((0..38).all(|_| !super::download_failure_is_new(&mut said, "1.2.3", "receiving", "timed out")));
        assert!(super::download_failure_is_new(&mut said, "1.2.3", "receiving", "ConnectionReset"));
        assert!(super::download_failure_is_new(&mut said, "1.2.4", "receiving", "timed out"));
    }

    /// Every way the app reaches an update (the one ready at start, the updates loop, a person's Check, Restart and Install
    /// Stable) stops first in a sandboxed service: none of them may read the person's updates folder or start a setup.
    /// Production 574: two downloads at once ("Install Stable now" and the update check); the first one ready tidied the
    /// other's part away. What is under way is spared; the rest goes as before.
    #[test]
    fn tidying_spares_a_download_under_way() {
        let dir = std::env::temp_dir().join(format!("orbiters-tidy-under-way-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let name = |v: &str| orbiters_update::setup_file(v).file_name().unwrap().to_string_lossy().into_owned();
        for file in [name("0.3.13"), format!("{}.part", name("0.3.14-nightly.32")), name("0.3.14-nightly.30"), READY_FILE.to_string()] {
            std::fs::write(dir.join(file), b"x").unwrap();
        }
        tidy_in(&dir, Some("0.3.13"), &["0.3.14-nightly.32".to_string()]);
        let mut left: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        let mut want = vec![name("0.3.13"), format!("{}.part", name("0.3.14-nightly.32")), READY_FILE.to_string()];
        want.sort();
        assert_eq!(left, want);
        tidy_in(&dir, None, &[]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Astra 1214 #5: two requests for the same setup (two "Install Stable now" over a part left by a stopped download): one
    /// writer, the second joins it; once the first is done, a new one may start.
    #[test]
    fn one_writer_a_setup_and_a_second_request_joins_it() {
        let first = Writer::admit("0.3.13-test-writer").expect("the first writes");
        assert!(Writer::admit("0.3.13-test-writer").is_none(), "the second joins the first");
        let other = Writer::admit("0.3.14-test-writer").expect("another version has its own writer");
        drop(first);
        assert!(Writer::admit("0.3.13-test-writer").is_some(), "free again once the first ended (any way it ended)");
        drop(other);
    }

    /// Astra 1214 #3: a newer nightly and an older Stable download at once, the person back on Nightly meanwhile: the
    /// Stable one may not be installed when it ends. In either order of their ends, the nightly's note and setup stay, and
    /// the Stable one takes only its own files away; a download that ends never undoes another version's Ready.
    #[test]
    fn a_rejected_download_takes_only_its_own_files_in_either_order() {
        let name = |v: &str| orbiters_update::setup_file(v).file_name().unwrap().to_string_lossy().into_owned();
        let (nightly, stable) = ("0.3.14-nightly.60", "0.3.13");
        let note = |dir: &Path| {
            let ready = Ready {
                version: nightly.into(),
                sha256: "00".into(),
                size: 1,
                notes: String::new(),
                started: false,
                older: false,
                purpose: Purpose::Update,
                signed: None,
                feed: "test".into(),
                blocked: false,
                waited: false,
            };
            std::fs::write(dir.join(READY_FILE), serde_json::to_vec(&ready).unwrap()).unwrap();
        };
        let left = |dir: &Path| {
            let mut left: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            left.sort();
            left
        };
        let mut want = vec![name(nightly), READY_FILE.to_string()];
        want.sort();
        for stable_first in [false, true] {
            let dir = std::env::temp_dir().join(format!("orbiters-update-order-{stable_first}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(name(stable)), b"stable").unwrap();
            std::fs::write(dir.join(format!("{}.part", name(nightly))), b"night").unwrap();
            let nightly_ends = |dir: &Path| {
                std::fs::rename(dir.join(format!("{}.part", name(nightly))), dir.join(name(nightly))).unwrap();
                note(dir);
                // Its cleanup spares what is still being written.
                let writers: Vec<String> = if stable_first { Vec::new() } else { vec![stable.to_string()] };
                tidy_in(dir, Some(nightly), &writers);
            };
            if stable_first {
                drop_own(&dir, stable);
                nightly_ends(&dir);
            } else {
                nightly_ends(&dir);
                drop_own(&dir, stable);
            }
            assert_eq!(left(&dir), want, "stable first: {stable_first}");
            let _ = std::fs::remove_dir_all(&dir);
        }
        let ready = UpdateState::Ready { version: nightly.into(), notes: String::new(), older: false, blocked: false };
        assert!(another_ready(&ready, stable), "the Stable download's end leaves the nightly's Ready");
        assert!(!another_ready(&ready, nightly));
        assert!(!another_ready(&UpdateState::Downloading { version: stable.into(), fraction: 0.5 }, stable));
    }

    #[test]
    fn a_sandboxed_service_never_updates() {
        let source = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/controller/update.rs")).unwrap();
        for (entry, guard) in [
            ("pub fn pending_setup(found: impl FnOnce()) -> Option<(PathBuf, PathBuf)> {", "if sandboxed() {"),
            ("pub fn setup_at_quit(found: impl FnOnce(), go_on: impl FnOnce() -> bool) -> Option<(PathBuf, PathBuf)> {", "if sandboxed() {"),
            ("pub(super) fn start_updates(self: &Shared) {", "|| sandboxed() {"),
            ("pub(super) fn start_cache_sweep(self: &Shared) {", "|| sandboxed() {"),
            ("pub fn update_action(self: &Shared, action: UpdateAction) {", "if sandboxed() {"),
        ] {
            let at = source.find(entry).unwrap_or_else(|| panic!("{entry} is gone: guard what replaced it"));
            let first = source[at + entry.len()..].lines().map(str::trim).find(|l| !l.is_empty()).unwrap();
            assert!(first.contains(guard), "{entry} must stop first in a sandboxed service, not: {first}");
        }
    }

    use super::*;
    use crate::state::{CaptureState, Snapshot};

    /// Batch 1236: a waiting update is installed at a Quit only when the person quit, nothing it would cut short is under way
    /// (the rule of "Restart to update") and Windows stays up.
    #[test]
    fn an_update_is_installed_at_the_persons_quit_only() {
        assert!(installs_at_quit(true, None, false));
        assert!(!installs_at_quit(false, None, false), "a restart, a setup or an uninstall asking the app to leave");
        assert!(!installs_at_quit(true, None, true), "Windows shutting down, restarting or signing out");
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        s.capture.state = CaptureState::Stopping;
        assert!(!installs_at_quit(true, s.busy_with(), false), "a recording still being saved");
        s.capture.state = CaptureState::Idle;
        s.reconstruct_queue.push(PathBuf::from("session"));
        assert!(!installs_at_quit(true, s.busy_with(), false), "a reconstruction waiting");
    }

    /// Going back a version, whose setup may know nothing of a Quit, waits for the next start.
    #[test]
    fn only_a_newer_version_is_installed_at_quit() {
        let of = |purpose| Ready { purpose, ..Default::default() };
        assert!(goes_at_quit(&of(Purpose::Update)));
        assert!(!goes_at_quit(&of(Purpose::Stable)) && !goes_at_quit(&of(Purpose::Rollback)));
    }

    /// The app stays closed after an update at Quit, and nothing shows.
    #[cfg(windows)]
    #[test]
    fn a_setup_at_quit_is_silent_and_leaves_the_app_closed() {
        let args = at_quit_args(Path::new(r"C:\P\Orbiters - N4N0"));
        assert_eq!(args, ["--update", "--silent", "--at-quit", "--dir", r"C:\P\Orbiters - N4N0"]);
    }

    #[test]
    fn a_restart_waits_for_work_it_would_cut_short() {
        let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
        assert_eq!(s.busy_with(), None);
        s.reconstruct_queue.push(PathBuf::from("session"));
        assert_eq!(s.busy_with(), Some("the reconstruction"), "one waiting counts");
        s.reconstruct_queue.clear();
        s.capture.state = CaptureState::Stopping;
        assert_eq!(s.busy_with(), Some("the recording"), "still being saved");
        s.capture.state = CaptureState::Idle;
        s.n4n0.voice.downloading = Some(0.3);
        assert_eq!(s.busy_with(), Some("the speech models' download"));
    }

    /// Verifier (CORE-C6): a note of the same version whose size differs is not the note of this download.
    #[test]
    fn a_stale_note_of_the_same_version_is_not_reused() {
        let ready = Ready { version: "0.3.6-dev.20".into(), sha256: "ab".repeat(32), size: 1000, notes: String::new(), started: false, older: false, ..Default::default() };
        assert_eq!(same_note(Some(Ready { started: true, ..ready.clone() }), &ready).map(|r| r.started), Some(true), "the same: kept, started too");
        assert!(same_note(Some(Ready { size: 999, ..ready.clone() }), &ready).is_none(), "another size: written again");
        assert!(same_note(Some(Ready { sha256: "cd".repeat(32), ..ready.clone() }), &ready).is_none());
        assert!(same_note(None, &ready).is_none());
    }

    /// A staged download signed with a test key, as `download_update` notes it.
    fn staged(private: &[u8], channel: &str, version: &str, purpose: Purpose) -> Ready {
        let release = Release {
            product: orbiters_update::PRODUCT.into(),
            channel: channel.into(),
            version: version.into(),
            released: String::new(),
            commit: String::new(),
            notes: String::new(),
            installer: orbiters_update::Artifact { url: format!("{version}/OrbitersSetup-{version}.exe"), sha256: "ab".repeat(32), size: 10 },
            data_format: orbiters_update::channels::DATA_FORMAT,
        };
        let signed = orbiters_update::SignedRelease::sign(&release, private).unwrap();
        Ready {
            version: version.into(),
            sha256: release.installer.sha256.clone(),
            size: 10,
            older: purpose != Purpose::Update,
            purpose,
            signed: Some(signed),
            feed: orbiters_update::feed_of(false),
            ..Default::default()
        }
    }

    fn record(channel: &str, chosen: bool) -> InstallRecord {
        serde_json::from_value(serde_json::json!({
            "product": orbiters_update::PRODUCT, "version": "0.3.14-nightly.1", "channel": channel, "channel_chosen": chosen,
            "files": [], "desktop_shortcut": false, "start_with_windows": false, "installed": ""
        }))
        .unwrap()
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Review CH-02: a nightly downloaded, then Stable chosen (in Settings, or in the setup's record), is not installed at
    /// the restart or at the next start; nor one from the other environment's feed, nor a note without its signed release.
    #[test]
    fn a_nightly_staged_before_a_switch_to_stable_is_not_installed() {
        let (private, key) = orbiters_update::generate_key().unwrap();
        let dir = temp("handover");
        let store = dir.join("update-policy.json");
        let ready = staged(&private, "nightly", "0.3.14-nightly.2", Purpose::Update);
        let rec = record("stable", false);
        let at = |in_settings, development, record| Handover { key, store: &store, current: "0.3.14-nightly.1", in_settings, development, record };
        assert!(authorized(&ready, &at(None, false, &rec)).is_ok(), "following the default (nightly, no policy read yet)");
        assert!(authorized(&ready, &at(Some("stable"), false, &rec)).is_err(), "Stable chosen in Settings since");
        let chose_stable = record("stable", true);
        assert!(authorized(&ready, &at(None, false, &chose_stable)).is_err(), "Stable chosen in the setup");
        assert!(authorized(&ready, &at(None, true, &rec)).is_err(), "the development environment since");
        assert!(authorized(&Ready { signed: None, ..ready.clone() }, &at(None, false, &rec)).is_err(), "a note from before");
        assert!(authorized(&Ready { size: 11, ..ready.clone() }, &at(None, false, &rec)).is_err(), "a note that is not its release's");
        let (other, _) = orbiters_update::generate_key().unwrap();
        assert!(authorized(&staged(&other, "nightly", "0.3.14-nightly.2", Purpose::Update), &at(None, false, &rec)).is_err(), "another key");
        // The default flipped to stable (a policy accepted since, remembered for this feed): dropped too.
        let mut to_stable = orbiters_update::channels::Policy::fallback();
        to_stable.default_channel = "stable".into();
        to_stable.serial = 2;
        let bytes = serde_json::to_vec(&orbiters_update::channels::SignedPolicy::sign(&to_stable, &private).unwrap()).unwrap();
        orbiters_update::channels::remember(&store, &orbiters_update::feed_of(false), &bytes).unwrap();
        assert!(authorized(&ready, &at(None, false, &rec)).is_err(), "the default is stable now");
        assert!(authorized(&ready, &at(Some("nightly"), false, &rec)).is_ok(), "nightly chosen stays nightly");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review CH-02/CH-03: a build withdrawn after it was downloaded is not installed, and "Install Stable now" holds only
    /// while Stable is chosen (CH-04).
    #[test]
    fn a_build_withdrawn_after_its_download_is_not_installed() {
        let (private, key) = orbiters_update::generate_key().unwrap();
        let dir = temp("withdrawn");
        let store = dir.join("update-policy.json");
        let ready = staged(&private, "nightly", "0.3.14-nightly.2", Purpose::Update);
        let rec = record("nightly", true);
        let at = Handover { key, store: &store, current: "0.3.14-nightly.1", in_settings: None, development: false, record: &rec };
        assert!(authorized(&ready, &at).is_ok());
        let mut pulled = orbiters_update::channels::Policy::fallback();
        pulled.withdrawn = vec!["0.3.14-nightly.2".into()];
        pulled.serial = 4;
        let bytes = serde_json::to_vec(&orbiters_update::channels::SignedPolicy::sign(&pulled, &private).unwrap()).unwrap();
        orbiters_update::channels::remember(&store, &orbiters_update::feed_of(false), &bytes).unwrap();
        assert!(authorized(&ready, &at).is_err());
        // An older stable for "Install Stable now".
        let stable = staged(&private, "stable", "0.3.13", Purpose::Stable);
        let on = |in_settings| Handover { key, store: &store, current: "0.3.14-nightly.1", in_settings, development: false, record: &rec };
        assert!(authorized(&stable, &on(Some("stable"))).is_ok());
        assert!(authorized(&stable, &on(Some("nightly"))).is_err(), "switched back to nightly before the restart");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review CH-05: the settings kept aside before going back are the app's own file, the Mac's
    /// `orbiters-desktop/settings.json` as well as Windows' `Orbiters/Desktop/settings.json`; a copy that fails stops the
    /// install, a missing file is nothing to keep.
    #[test]
    fn going_back_keeps_the_app_settings_file_aside_on_a_mac_too() {
        let base = temp("mac-settings");
        let mac = orbiters_core::paths::config_dir_at(&base, false).join("settings.json");
        assert!(mac.ends_with("orbiters-desktop/settings.json"), "{}", mac.display());
        std::fs::create_dir_all(mac.parent().unwrap()).unwrap();
        std::fs::write(&mac, br#"{"update_channel":"stable"}"#).unwrap();
        keep_settings_before(&mac, "0.3.13").unwrap();
        assert_eq!(std::fs::read(base.join("orbiters-desktop").join("settings.json.before-0.3.13")).unwrap(), br#"{"update_channel":"stable"}"#);
        let windows = orbiters_core::paths::config_dir_at(&base, true).join("settings.json");
        assert!(windows.ends_with("Orbiters/Desktop/settings.json"));
        assert!(keep_settings_before(&windows, "0.3.13").is_ok(), "no settings file: nothing to keep");
        assert!(keep_settings_before(&base, "0.3.13").is_err(), "a copy that fails");
        // What the app keeps aside is the file it saves, not the setup's idea of it.
        #[cfg(not(windows))]
        assert_ne!(orbiters_update::app_settings_file(), Some(orbiters_core::paths::settings_file()), "the setup's path is Windows' layout");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_ready_note_reads_back_and_is_checked_against_its_file() {
        let dir = std::env::temp_dir().join(format!("orbiters-desktop-ready-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let setup = dir.join("OrbitersSetup-9.9.9.exe");
        std::fs::write(&setup, b"setup").unwrap();
        let ready = Ready { version: "9.9.9".into(), sha256: orbiters_update::sha256_file(&setup).unwrap(), size: 5, notes: String::new(), started: false, older: false, ..Default::default() };
        assert!(verified(&setup, &ready));
        assert!(!verified(&setup, &Ready { size: 6, ..ready.clone() }), "another size");
        assert!(!verified(&setup, &Ready { sha256: "0".repeat(64), ..ready.clone() }), "another file");
        let json = serde_json::to_string(&ready).unwrap();
        assert_eq!(serde_json::from_str::<Ready>(&json).unwrap(), ready);
        let old: Ready = serde_json::from_str(r#"{"version":"1.0.0","sha256":"ab","size":1}"#).unwrap();
        assert!(!old.started, "a note without the field was never started");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Review UP-13: on nightly, a nightly feed that fails (a 503, a bad signature) while stable answers with an older
    /// release is no "up to date": the look says it was incomplete and comes back soon. A newer stable that answered is
    /// still taken, and a check that read everything stays as it was.
    #[test]
    fn a_failed_nightly_feed_beside_a_healthy_stable_is_an_incomplete_look() {
        use orbiters_update::channels::{self, Choice};
        let release = |channel: &str, version: &str| Release {
            product: orbiters_update::PRODUCT.into(),
            channel: channel.into(),
            version: version.into(),
            released: String::new(),
            commit: String::new(),
            notes: String::new(),
            installer: orbiters_update::Artifact { url: format!("{version}/OrbitersSetup-{version}.exe"), sha256: "ab".repeat(32), size: 10 },
            data_format: channels::DATA_FORMAT,
        };
        let policy = channels::Policy::fallback();
        let current = "0.3.14-nightly.64";
        // nightly.json failed; stable.json answered with the older stable: nothing to take from what answered.
        let older_stable = [release("stable", "0.3.13")];
        assert_eq!(channels::choose("nightly", current, channels::DATA_FORMAT, &older_stable, &policy), Choice::Stay);
        let after = stayed(Some("nightly.json: 503 Service Unavailable".into()));
        match &after {
            UpdateState::Failed { message } => assert!(message.contains("503") && !message.contains("Up to date"), "{message}"),
            other => panic!("an incomplete look read as {other:?}"),
        }
        assert_eq!(next_look(Looked::Incomplete, false), RETRY_SOON, "looked at again soon, not in half an hour");
        assert!(next_look(Looked::Incomplete, false) < next_look(Looked::Complete, false));
        assert_eq!(next_look(Looked::Incomplete, true), EVERY_DEVELOPMENT.min(RETRY_SOON), "never later than the regular look");
        // Every feed read and nothing newer: up to date, at the regular pace.
        assert_eq!(stayed(None), UpdateState::Idle);
        assert_eq!(next_look(Looked::Complete, false), EVERY);
        // A newer stable among what answered is still offered, with nightly down.
        let newer_stable = [release("stable", "0.3.15")];
        assert!(matches!(channels::choose("nightly", current, channels::DATA_FORMAT, &newer_stable, &policy), Choice::Update(r) if r.version == "0.3.15"));
    }

    /// Production 12-13 (issues cycle 2): "the update could not start: Uncategorized (os 4551)", Windows' Application Control
    /// refusing the setup; the start that tried it only wrote a line to the log, and the person stayed on the old version
    /// told nothing. Now the note says it was blocked, the next start shows it and says so, and "Restart to update" failing
    /// that way says what it means.
    #[test]
    fn a_setup_windows_blocks_is_said_at_start_and_at_restart_to_update() {
        use crate::controller::{Controller, Notice};
        let refused = std::io::Error::from_raw_os_error(4551);
        assert!(blocked_by_windows(&refused) && blocked_by_windows(&std::io::Error::from_raw_os_error(1260)));
        assert!(!blocked_by_windows(&std::io::Error::from_raw_os_error(2)) && !blocked_by_windows(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)));
        let dir = std::env::temp_dir().join(format!("orbiters-update-blocked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ready = Ready { version: "9.9.9".into(), sha256: "ab".repeat(32), size: 5, notes: "Notes".into(), started: true, ..Default::default() };
        write_ready_in(&dir, &ready).unwrap();
        // Any other failure: not noted.
        assert!(!setup_refused_in(&dir, &std::io::Error::from_raw_os_error(2)));
        assert!(!read_ready_in(&dir).unwrap().blocked);
        // At the start that tried it (service.rs, before anything runs): noted, started still.
        assert!(setup_refused_in(&dir, &refused));
        let noted = read_ready_in(&dir).unwrap();
        assert!(noted.blocked && noted.started);
        // The same release found again by a look keeps its note, blocked too; another release is a new note.
        assert!(same_note(Some(noted.clone()), &Ready { blocked: false, started: false, ..noted.clone() }).is_some_and(|r| r.blocked));
        assert!(same_note(Some(noted.clone()), &Ready { version: "9.9.10".into(), ..ready.clone() }).is_none());
        let notices = |c: &Controller| c.take_notices().into_iter().filter_map(|n| match n { Notice::Toast { kind, message } => Some((kind, message)), _ => None }).collect::<Vec<_>>();
        // The next start: shown in Settings and said.
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.show_blocked(noted);
        assert_eq!(c.view().update.state, UpdateState::Ready { version: "9.9.9".into(), notes: "Notes".into(), older: false, blocked: true });
        assert_eq!(notices(&c), vec![(NoticeKind::Warning, blocked_notice("9.9.9"))]);
        // "Restart to update" refused the same way: shown and said, not "could not start: Uncategorized".
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.update(|s| s.update.state = UpdateState::Ready { version: "9.9.9".into(), notes: String::new(), older: false, blocked: false });
        c.update_start_failed_in(&dir, &refused);
        assert!(matches!(c.view().update.state, UpdateState::Ready { blocked: true, .. }));
        assert_eq!(notices(&c), vec![(NoticeKind::Warning, blocked_notice("9.9.9"))]);
        // Any other failure is said as before.
        c.update_start_failed_in(&dir, &std::io::Error::from(std::io::ErrorKind::NotFound));
        assert!(matches!(notices(&c).as_slice(), [(NoticeKind::Error, _)]));
        // Batch 1220 item 1: Restarting rolls back cleanly to Ready on non-blocking IO errors and to Ready(blocked) on Windows block.
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.update(|s| s.update.state = UpdateState::Restarting { version: "9.9.9".into(), notes: "Notes".into(), older: false });
        c.update_start_failed_in(&dir, &std::io::Error::from(std::io::ErrorKind::NotFound));
        assert_eq!(c.view().update.state, UpdateState::Ready { version: "9.9.9".into(), notes: "Notes".into(), older: false, blocked: false });
        assert!(matches!(notices(&c).as_slice(), [(NoticeKind::Error, _)]));
        c.update(|s| s.update.state = UpdateState::Restarting { version: "9.9.9".into(), notes: "Notes".into(), older: false });
        c.update_start_failed_in(&dir, &refused);
        assert_eq!(c.view().update.state, UpdateState::Ready { version: "9.9.9".into(), notes: "Notes".into(), older: false, blocked: true });
        assert_eq!(notices(&c), vec![(NoticeKind::Warning, blocked_notice("9.9.9"))]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An update told to wait for running work installs itself when that is over, maybe in a game: the app that comes back is no start of the
    /// person's. One they press Restart for is, and so is one they open later.
    #[test]
    fn the_app_an_update_brings_back_by_itself_is_told_from_one_the_person_opens() {
        let dir = std::env::temp_dir().join(format!("orbiters-came-back-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let now = std::time::SystemTime::now() + Duration::from_secs(5);
        assert!(!came_back_in(&dir, now), "no update");
        for (started, waited) in [(true, true), (true, false), (false, true)] {
            write_ready_in(&dir, &Ready { started, waited, ..Default::default() }).unwrap();
            assert_eq!(came_back_in(&dir, now), started && waited);
        }
        write_ready_in(&dir, &Ready { started: true, waited: true, ..Default::default() }).unwrap();
        assert!(!came_back_in(&dir, now + COMES_BACK_WITHIN), "opened later, where its setup never started it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Production 60285: from its disk image, "Restart to update" closed the app for an install that could only fail. (A recording runs
    /// here, so that without the guard the restart waits for it rather than touching this computer's own update.)
    #[test]
    fn an_app_on_a_read_only_disk_says_to_move_it_and_restarts_into_nothing() {
        use crate::controller::{Controller, Notice};
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.update(|s| {
            s.update.to_move = true;
            s.update.state = UpdateState::Ready { version: "9.9.9".into(), notes: String::new(), older: false, blocked: false };
            s.capture.state = crate::state::CaptureState::Recording;
        });
        c.restart_to_update(false, false);
        assert!(!c.view().update.restart_when_idle && matches!(c.view().update.state, UpdateState::Ready { .. }));
        assert!(matches!(c.take_notices().as_slice(), [Notice::Toast { kind: NoticeKind::Info, message }] if *message == to_move_notice("9.9.9")));
        // The system's own disk is read-only on every Mac; the folder of temporary files is not.
        #[cfg(target_os = "macos")]
        assert!(to_move(Path::new("/System/Applications")) && !to_move(&std::env::temp_dir()));
    }

    /// Production 12-14 (issues cycle 3, item 1): Windows blocked the capture worker and the person was told nothing. A part
    /// found blocked shows (the window's button beside the name, Settings, About) and is said once; another one found later
    /// is said too; one that starts after all leaves, and nothing is said again for what was already shown.
    #[test]
    fn a_part_windows_blocks_shows_and_is_said_once() {
        use crate::controller::{Controller, Notice};
        use crate::state::BlockedPart;
        let notices = |c: &Controller| c.take_notices().into_iter().filter_map(|n| match n { Notice::Toast { kind, message } => Some((kind, message)), _ => None }).collect::<Vec<_>>();
        let c = Controller::new(orbiters_core::settings::Settings::default());
        c.blocked_parts_are(vec![BlockedPart::Capture]);
        assert_eq!(c.view().update.blocked_parts, vec![BlockedPart::Capture]);
        assert_eq!(notices(&c), vec![(NoticeKind::Warning, BlockedPart::Capture.notice())]);
        c.blocked_parts_are(vec![BlockedPart::Capture]);
        assert!(notices(&c).is_empty(), "said once");
        c.blocked_parts_are(vec![BlockedPart::Capture, BlockedPart::Voice]);
        assert_eq!(notices(&c), vec![(NoticeKind::Warning, BlockedPart::Voice.notice())]);
        c.blocked_parts_are(vec![BlockedPart::Voice]);
        assert_eq!(c.view().update.blocked_parts, vec![BlockedPart::Voice]);
        assert!(notices(&c).is_empty());
        // The service's look: nothing changed since, nothing done.
        let mut seen = crate::children::blocked_revision();
        c.blocked_follow(&mut seen);
        assert_eq!(c.view().update.blocked_parts, vec![BlockedPart::Voice]);
    }

    /// LF-3: dragged files older than 24 h (never younger), legacy `thumbs` (sparing `thumbs-v2`),
    /// stale world/capture cache images (sparing world JSONs), duplicate `.bad-*` backups (keeping the
    /// newest per base file), and stale `.tmp` files are swept cleanly.
    #[test]
    fn lf3_cache_sweep_cleans_unbounded_caches_and_spares_active_files() {
        let root = std::env::temp_dir().join(format!("orbiters-lf3-sweep-{}", uuid::Uuid::new_v4()));
        let cache = root.join("cache");
        let settings = root.join("settings");
        let dragged_orbiters = cache.join("dragged").join("orbiters");
        let legacy_thumbs = cache.join("thumbs");
        let thumbs_v2 = cache.join("thumbs-v2");
        let worlds_prod = cache.join("worlds").join("production");
        let captures = cache.join("captures");
        for d in [&dragged_orbiters, &legacy_thumbs, &thumbs_v2, &worlds_prod, &captures, &settings] {
            std::fs::create_dir_all(d).unwrap();
        }

        let now = std::time::SystemTime::now();
        let write_aged = |path: &Path, bytes: &[u8], age: Duration| {
            std::fs::write(path, bytes).unwrap();
            let t = now - age;
            let times = std::fs::FileTimes::new().set_modified(t).set_accessed(t);
            std::fs::File::options().write(true).open(path).unwrap().set_times(times).unwrap();
        };

        // 1. dragged/** : < 24 h stays, >= 24 h goes.
        let drag_fresh = cache.join("dragged").join("recent.png");
        let drag_old = cache.join("dragged").join("old.png");
        let drag_remote_fresh = dragged_orbiters.join("fresh-pic.png");
        let drag_remote_old = dragged_orbiters.join("old-pic.png");
        write_aged(&drag_fresh, b"fresh", Duration::from_secs(2 * 3600));
        write_aged(&drag_old, b"old-drag", Duration::from_secs(25 * 3600));
        write_aged(&drag_remote_fresh, b"fresh-r", Duration::from_secs(12 * 3600));
        write_aged(&drag_remote_old, b"old-r", Duration::from_secs(48 * 3600));

        // 2. legacy `thumbs` removed outright; `thumbs-v2` untouched.
        std::fs::write(legacy_thumbs.join("old.bin"), b"legacy").unwrap();
        std::fs::write(thumbs_v2.join("keep.bin"), b"v2").unwrap();

        // 3. `worlds` images > 60 days dropped; fresh image and `production/*.json` kept.
        let world_old = cache.join("worlds").join("wrld_old.png");
        let world_fresh = cache.join("worlds").join("wrld_fresh.png");
        let world_json = worlds_prod.join("wrld_old.json");
        write_aged(&world_old, b"world-old", Duration::from_secs(65 * 24 * 3600));
        write_aged(&world_fresh, b"world-fresh", Duration::from_secs(5 * 24 * 3600));
        write_aged(&world_json, b"{}", Duration::from_secs(90 * 24 * 3600));

        // 4. `captures` `*.img` > 60 days dropped; fresh kept.
        let cap_old = captures.join("prod-1-deadbeef.img");
        let cap_fresh = captures.join("prod-2-cafebabe.img");
        write_aged(&cap_old, b"cap-old", Duration::from_secs(70 * 24 * 3600));
        write_aged(&cap_fresh, b"cap-fresh", Duration::from_secs(3 * 24 * 3600));

        // 5. settings `.bad-*`: keep newest per base, drop older; `.tmp`: drop >= 24 h, keep < 24 h.
        let bad_1 = settings.join("settings.json.bad-1700000100");
        let bad_2 = settings.join("settings.json.bad-1700000200");
        let bad_3 = settings.join("settings.json.bad-1700000300");
        let other_bad = settings.join("vr-audio.json.bad-1700000050");
        let tmp_old = settings.join("vr-audio.json.99-1.tmp");
        let tmp_fresh = settings.join("settings.json.99-2.tmp");
        let live_settings = settings.join("settings.json");
        for f in [&bad_1, &bad_2, &bad_3, &other_bad, &live_settings] {
            std::fs::write(f, b"{}").unwrap();
        }
        write_aged(&tmp_old, b"tmp-old", Duration::from_secs(36 * 3600));
        write_aged(&tmp_fresh, b"tmp-fresh", Duration::from_secs(60));

        let stats = sweep_caches_in(&cache, Some(&settings), now);
        assert_eq!(stats.dirs, 1, "legacy thumbs removed");
        assert_eq!(stats.files, 7, "2 dragged + 1 world + 1 capture + 2 old .bad + 1 old .tmp");

        assert!(drag_fresh.exists() && drag_remote_fresh.exists(), "files < 24 h in dragged must stay");
        assert!(!drag_old.exists() && !drag_remote_old.exists(), "files >= 24 h in dragged must be swept");
        assert!(!legacy_thumbs.exists() && thumbs_v2.join("keep.bin").exists());
        assert!(!world_old.exists() && world_fresh.exists() && world_json.exists());
        assert!(!cap_old.exists() && cap_fresh.exists());
        assert!(!bad_1.exists() && !bad_2.exists() && bad_3.exists(), "newest settings.json.bad-* kept");
        assert!(other_bad.exists(), "newest backup of another base file kept");
        assert!(!tmp_old.exists() && tmp_fresh.exists() && live_settings.exists());

        // Verify LRU byte cap evicts oldest first even when under max_age.
        let lru_dir = root.join("lru");
        std::fs::create_dir_all(&lru_dir).unwrap();
        let a = lru_dir.join("a.img");
        let b = lru_dir.join("b.img");
        let c = lru_dir.join("c.img");
        write_aged(&a, &[0u8; 60], Duration::from_secs(300));
        write_aged(&b, &[0u8; 60], Duration::from_secs(200));
        write_aged(&c, &[0u8; 60], Duration::from_secs(100));
        let mut lru_stats = SweepStats::default();
        sweep_lru_files(&lru_dir, |n| n.ends_with(".img"), Duration::from_secs(3600), 120, now, &mut lru_stats);
        assert_eq!(lru_stats.files, 1);
        assert!(!a.exists() && b.exists() && c.exists(), "oldest evicted to meet byte cap");

        let _ = std::fs::remove_dir_all(&root);
    }
}
