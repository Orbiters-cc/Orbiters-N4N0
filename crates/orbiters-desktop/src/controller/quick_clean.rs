//! Quick clean (batch 1201 C round 4, Enzo: "a 'quick clean' that will clean the world and avatar caches from vrchat and all the 3D
//! capture data for those who have already been reconstructed in 3D"; round 6: "make it possible to choose what we clean in a more
//! granular way").
//!
//! A checklist of rows, each measured and shown with what removing it costs before the one confirming press:
//! - VRChat's own caches, through `vrchat_cache` (its measured plan, identity-checked, never while VRChat runs): the worlds and
//!   avatars it downloaded (one cache for both: VRChat files them by download, not by kind, so they cannot be told apart from
//!   outside the game), the images it downloaded, its web cache. Never VRChat's pictures, settings, logs or `OSC` folder;
//! - the recordings of 3D captures already reconstructed, through `orbiters_core::cleanup::drop_recording`: their keyframes, depth
//!   frames and leftover runs, what only reconstructing again reads. What viewing, sharing, re-sharing and editing read stays: the
//!   3D view (splats, report, preview, sky, recorded cameras, thumbnail), the avatar's streams (the skeleton band gives a share its
//!   ground and eye height) and the video. Such a capture can no longer be reconstructed again (the row says it). Chosen one by
//!   one (a capture unticked is kept: [`KEEP_FILE`]) or by age;
//! - Orbiters' own caches, each registered in `cleanable::PARTS`.
//!
//! Ticked before the person chooses: what Quick clean did before the checklist (VRChat's downloads and the recordings); the
//! person's choice is kept in the settings. After a clean, each row says what it freed, or what it left and why.
//!
//! A capture qualifies only when all of this holds, looked at when measured and again right before its turn: its folder is a
//! session of the library the settings name now (a folder of its own right inside it, no link: review C2); its reconstruction is finished and whole (its last replacement settled, its report read, its splats read
//! back to the end); it still has a recording to free; it is not being recorded, reconstructed or waiting to be; no share of it is
//! under way or failed (a retry would want it as it is); and the person has not kept it. Right before its turn it is also held for
//! Quick clean under the admission lock a reconstruction and the library's clean-up take (review C11): neither can start on it
//! while its recording goes. One whose recording went only in part (a file in use, a crash) still qualifies for what is left.

use super::vrchat_cache::{Cleaned, Kind};
use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::cleanup::{self, Part};
use orbiters_core::reconstruction;
use orbiters_i18n::{mark, tr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A capture whose recording the person keeps: Quick clean leaves it.
pub const KEEP_FILE: &str = "keep-recording";

/// What the state carries of it, and what a surface asks: below the service (`layers`), the same here.
pub use crate::parts::quick_clean::{Ask, Capture, Choice, Outcome, Row, State, Status, RECORDINGS};

pub const DONE: &str = mark("{size} freed.");
pub const DONE_SOME: &str = mark("{size} freed; {count} left as they were ({why}).");
/// Recordings removed only in part (a file in use): said as such, never as "left as they were" (review C5).
pub const PARTLY_DONE: &str = mark("{size} freed; {count} only partly removed: a file was in use. Clean again to finish them.");
pub const PARTLY_AND_LEFT: &str = mark("{size} freed; {count} only partly removed (a file was in use), {left} left as they were ({why}).");
pub const CHANGED: &str = mark("they changed since they were measured");
/// Recordings of which nothing could go (a file in use stops their first step, the keyframes folder's rename): never said to have
/// changed (live run 2026-12-13).
pub const HELD: &str = mark("a file of theirs was in use or protected; clean again once it is free");
pub const CHANGED_OR_HELD: &str = mark("some changed since they were measured; in the others a file was in use or protected");
pub const RUNNING: &str = mark("Left: VRChat is running. Close it, then clean again.");
pub const NOTHING_CHOSEN: &str = mark("Nothing was chosen.");
pub const NO_CAPTURE: &str = mark("No capture to free with this choice.");
pub const ALL_FREED: &str = mark("{size} freed in all.");
pub const SOME_LEFT: &str = mark("{size} freed in all; some rows left things as they were.");

/// VRChat's rows: their ids, the part of VRChat's folder each is, their names and costs, ticked before the person chooses.
pub const VRCHAT_ROWS: [(&str, Kind, &str, &str, bool); 3] = [
    (
        "vrchat-downloads",
        Kind::WorldsAndAvatars,
        mark("VRChat's downloaded worlds and avatars"),
        mark("VRChat downloads them again when you visit a world or meet an avatar. VRChat keeps both in one cache: they go together."),
        true,
    ),
    (
        "vrchat-images",
        Kind::Pictures,
        mark("Images VRChat downloaded"),
        mark("Thumbnails, prints and images worlds showed: fetched again when shown. Never your own pictures."),
        false,
    ),
    ("vrchat-web", Kind::Web, mark("VRChat's web cache"), mark("What VRChat's video players and web panels downloaded: fetched again when needed."), false),
];

/// How often a clean's progress reaches the surfaces, at most (they spring between the steps).
const PROGRESS_EVERY: Duration = Duration::from_millis(120);

/// Bumped by each measure and clean: a live re-measure that began before one is not written over what it found.
static GENERATION: AtomicU64 = AtomicU64::new(0);
/// The live re-measure's thread runs (one per process).
static LIVE: AtomicBool = AtomicBool::new(false);

/// The live estimate (batch 1214, the owner: the size showed 0 KB in a world after a clean while VRChat downloaded avatars; it was
/// measured once, when first shown and right after a clean, and never again). VRChat's caches and Orbiters' own are measured again
/// on their own, one thread, each time after a wait of at least [`LIVE_SHARE`] times what the whole last measure took, and at least
/// [`LIVE_EVERY_IN_GAME`] while VRChat runs (avatars download as people arrive), [`LIVE_EVERY`] when it does not. A measure taking `c`
/// is followed by a wait of at least `100 c`: the thread is busy at most `c / 101 c`, under a hundredth of one core, however slow
/// the disk (review C9: an upper bound on the wait used to break that for measures over 1.2 s).
pub const LIVE_SHARE: u32 = 100;
pub const LIVE_EVERY_IN_GAME: Duration = Duration::from_secs(5);
pub const LIVE_EVERY: Duration = Duration::from_secs(30);

/// Until when (Unix ms) a surface that shows Quick clean's sizes asked for them: the window's Free space shortcut, its popup and Home's
/// card while the window shows, the overlay's Free space chip and page while its menus show. Nothing else shows them, so nothing
/// else has VRChat's caches walked (batch 1215: the walk ran every 5 s in a game and every 30 s at rest, for ever, the window closed).
static LIVE_WATCHED_UNTIL: AtomicU64 = AtomicU64::new(0);
/// How long one ask holds the sizes up (the surfaces ask again every two seconds while they show).
const LIVE_LEASE_MS: u64 = 6_000;
/// While no surface shows the sizes, the thread only looks once a minute whether its controller is gone.
const LIVE_IDLE: Duration = Duration::from_secs(60);
/// The live estimate's thread (its wake-ups are counted under this name).
const LIVE_LOOP: &str = "quick-clean-live";

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn live_watched() -> bool {
    LIVE_WATCHED_UNTIL.load(Ordering::Relaxed) > now_ms()
}

/// The live estimate's loop: `turn(watched)` measures (or not) and says the next wait, `None` once its controller is gone. Asleep
/// while no surface shows the sizes; a surface that begins to show them wakes it at once ([`Controller::watch_quick_clean`]).
fn live_loop(rest: &super::rest::Rest, mut turn: impl FnMut(bool) -> Option<Duration>) {
    let mut wait = LIVE_EVERY_IN_GAME;
    loop {
        rest.wait(Some(if live_watched() { wait } else { LIVE_IDLE }));
        match turn(live_watched()) {
            Some(next) => wait = next,
            None => break,
        }
    }
}

/// How long the live estimate waits after a measure that took `cost`.
pub fn live_wait(cost: Duration, vrchat_runs: bool) -> Duration {
    let least = if vrchat_runs { LIVE_EVERY_IN_GAME } else { LIVE_EVERY };
    cost.saturating_mul(LIVE_SHARE).max(least)
}

/// What a live re-measure changes of `shown`: VRChat's rows and Orbiters' own as measured now (`vrchat`, `parts`), the recordings
/// as they were (captures change only through the app, and a full measure looks at them again). None when nothing changed. Where a
/// size changed, what the last clean said goes: those are no longer the sizes it left.
pub fn refreshed(shown: &Status, vrchat: Option<&[(Kind, u64)]>, cache_plan: u64, running: bool, parts: &[(&str, &str, &str, u64)]) -> Option<Status> {
    let mut rows = rows_of(vrchat, &shown.captures, parts);
    let sizes = |rows: &[Row]| rows.iter().map(|r| (r.id.clone(), r.bytes)).collect::<Vec<_>>();
    let changed = sizes(&rows) != sizes(&shown.rows);
    if !changed && running == shown.vrchat_running && cache_plan == shown.cache_plan {
        return None;
    }
    let mut next = shown.clone();
    if changed {
        next.said = None;
        next.cleaned = false;
    } else {
        for row in &mut rows {
            row.outcome = shown.row(&row.id).and_then(|r| r.outcome.clone());
        }
    }
    next.rows = rows;
    next.cache_plan = cache_plan;
    next.vrchat_running = running;
    Some(next)
}

/// The recordings' row.
pub const RECORDINGS_TITLE: &str = mark("Recordings of reconstructed 3D captures");
pub const RECORDINGS_COST: &str = mark("They stay viewable, shareable and editable, but can no longer be reconstructed again: a better reconstruction later would need their recordings.");

/// What blocks a capture now (the controller's own rules: recorded, reconstructed, waiting).
pub type Blocked<'a> = &'a dyn Fn(&Path) -> Option<&'static str>;

/// Whether `dir`'s reconstruction is finished and whole: its last replacement settled, its report read, its splats read back to
/// the end. Only then may its recording go.
pub fn result_opens(dir: &Path) -> bool {
    if !cleanup::has_view(dir) || !reconstruction::settle_replacing(&reconstruction::result_dir(dir)) {
        return false;
    }
    if reconstruction::read_report(dir).is_none() {
        return false;
    }
    orbiters_reconstruct::ply::read(&reconstruction::result_dir(dir).join(reconstruction::PLY_FILE)).is_ok_and(|g| g.len() > 0)
}

/// What [`cleanup::drop_recording`] frees of `dir` (its keyframes, depth frames and leftover runs).
pub fn recording_bytes(dir: &Path) -> u64 {
    cleanup::capture_files(dir).iter().filter(|e| matches!(e.part, Part::Keyframes | Part::Depth | Part::Leftovers)).map(|e| e.bytes).sum()
}

/// Whether the capture `dir` qualifies (see the module's rules); `shared_pending`: a share of it is under way or failed. One whose
/// keyframes already went (a clean cut short by a file in use, or a crash: review C5) qualifies while something of its recording is
/// left, so a clean finishes it; one trimmed to its 3D view has none left.
pub fn qualifies(dir: &Path, blocked: Blocked<'_>, shared_pending: bool) -> bool {
    !shared_pending && blocked(dir).is_none() && recording_bytes(dir) > 0 && result_opens(dir)
}

/// Why a folder is no capture of the library the settings name now (compared, never said).
const NOT_IN_LIBRARY: &str = "not a session of the library"; // i18n: not shown (a reason compared, never said)

/// `blocked`, and a folder that is not a session right inside `root` (a folder of its own, no link: review C2) is blocked too.
pub fn in_library<'a>(root: &'a Path, blocked: Blocked<'a>) -> impl Fn(&Path) -> Option<&'static str> + 'a {
    move |d: &Path| if super::cleanup::session_folder(root, d) { blocked(d) } else { Some(NOT_IN_LIBRARY) }
}

/// What freeing recordings came to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recordings {
    pub freed: u64,
    /// Left as they were: they no longer qualified at their turn.
    pub left: usize,
    /// Removed only in part (a file in use): what went is in `freed`, the rest qualifies again.
    pub partial: usize,
    /// Left as they were though they qualified: nothing of them could go (a file in use or protected); they qualify again.
    pub held: usize,
}

impl std::ops::AddAssign for Recordings {
    fn add_assign(&mut self, o: Self) {
        self.freed += o.freed;
        self.left += o.left;
        self.partial += o.partial;
        self.held += o.held;
    }
}

impl Recordings {
    /// How many were left as they were, and why, as the result says it.
    fn left_said(&self) -> (usize, &'static str) {
        let why = match (self.left, self.held) {
            (0, _) => HELD,
            (_, 0) => CHANGED,
            _ => CHANGED_OR_HELD,
        };
        (self.left + self.held, why)
    }
}

/// The captures of `sessions` (folders of the library) that qualify, with what each frees.
pub fn captures(sessions: &[(PathBuf, String)], blocked: Blocked<'_>, shared_pending: &dyn Fn(&Path) -> bool) -> Vec<Capture> {
    sessions
        .iter()
        .filter(|(dir, _)| qualifies(dir, blocked, shared_pending(dir)))
        .map(|(dir, title)| Capture { dir: dir.clone(), title: title.clone(), bytes: recording_bytes(dir), kept: dir.join(KEEP_FILE).is_file(), made_at: 0 })
        .collect()
}

/// Frees the recordings of `list` that still qualify and are not kept, one after the other.
pub fn clean_captures(list: &[Capture], blocked: Blocked<'_>, shared_pending: &dyn Fn(&Path) -> bool) -> Recordings {
    clean_captures_reporting(list, blocked, shared_pending, &mut |_| {})
}

/// [`clean_captures`], telling `freed` the bytes of each file as it goes. A recording that fails part way counts what went before
/// the failure (it is gone), and as removed in part, not as left (review C5).
pub fn clean_captures_reporting(list: &[Capture], blocked: Blocked<'_>, shared_pending: &dyn Fn(&Path) -> bool, freed_now: &mut dyn FnMut(u64)) -> Recordings {
    let mut out = Recordings::default();
    for c in list {
        if c.kept || c.dir.join(KEEP_FILE).is_file() {
            continue;
        }
        if !qualifies(&c.dir, blocked, shared_pending(&c.dir)) {
            out.left += 1;
            continue;
        }
        let mut went = 0;
        match cleanup::drop_recording(&c.dir, &mut |bytes| {
            went += bytes;
            freed_now(bytes);
        }) {
            Ok(bytes) => out.freed += bytes,
            Err(_) if went > 0 => {
                out.freed += went;
                out.partial += 1;
            }
            Err(_) => out.held += 1,
        }
    }
    out
}


/// The checklist's rows as measured: VRChat's parts found in its folder (`vrchat`: their sizes; none without VRChat's folder),
/// the recordings (what the captures not kept free), and Orbiters' own parts (`parts`: id, name, cost, size).
pub fn rows_of(vrchat: Option<&[(Kind, u64)]>, captures: &[Capture], parts: &[(&str, &str, &str, u64)]) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(sizes) = vrchat {
        for (id, kind, title, cost, default_on) in VRCHAT_ROWS {
            // A part VRChat's folder does not have is not offered (its downloads always are).
            let found: Vec<u64> = sizes.iter().filter(|(k, _)| *k == kind).map(|(_, b)| *b).collect();
            if found.is_empty() && kind != Kind::WorldsAndAvatars {
                continue;
            }
            rows.push(Row { id: id.into(), title: title.into(), cost: cost.into(), bytes: found.iter().sum(), default_on, vrchat: true, outcome: None });
        }
    }
    let recordings = captures.iter().filter(|c| !c.kept).map(|c| c.bytes).sum();
    rows.push(Row { id: RECORDINGS.into(), title: RECORDINGS_TITLE.into(), cost: RECORDINGS_COST.into(), bytes: recordings, default_on: true, vrchat: false, outcome: None });
    for (id, title, cost, bytes) in parts {
        rows.push(Row { id: (*id).into(), title: (*title).into(), cost: (*cost).into(), bytes: *bytes, default_on: false, vrchat: false, outcome: None });
    }
    rows
}

/// What cleaning the rows needs of the service (fakes in tests).
pub trait Doers {
    /// VRChat runs now.
    fn vrchat_runs(&mut self) -> bool;
    /// Cleans VRChat's part `kind` as the measure shown planned it; none when that plan is no longer the one shown. `freed` hears
    /// what it freed so far (all of it, each time).
    fn vrchat(&mut self, kind: Kind, freed: &mut dyn FnMut(u64)) -> Option<Cleaned>;
    /// Frees the recordings of `chosen` that still qualify. `freed` hears each file's bytes as it goes.
    fn recordings(&mut self, chosen: &[Capture], freed: &mut dyn FnMut(u64)) -> Recordings;
    /// Empties Orbiters' part `id`: (freed, could not go); none for a part not registered. `freed` hears each entry's bytes as it
    /// goes.
    fn part(&mut self, id: &str, freed: &mut dyn FnMut(u64)) -> Option<(u64, u64)>;
}

fn freed_said(freed: u64) -> String {
    orbiters_i18n::fill(tr(DONE), &[("size", &super::vrchat_cache::bytes_said(freed))])
}

/// Cleans what `choice` ticks of the rows `shown` measured, at `now`, in their order: each row's outcome, by its id. `progress`
/// hears what the clean freed so far in all, as it goes (batch 1214: the progress bar).
pub fn clean_choice(shown: &Status, choice: &Choice, now: i64, d: &mut dyn Doers, progress: &mut dyn FnMut(u64)) -> Vec<(String, Outcome)> {
    let mut out: Vec<(String, Outcome)> = Vec::new();
    for row in shown.rows.iter().filter(|r| choice.ticked.contains(&r.id)) {
        let before: u64 = out.iter().map(|(_, o)| o.freed).sum();
        let outcome = if let Some((_, kind, ..)) = VRCHAT_ROWS.iter().find(|r| r.0 == row.id) {
            // Shown waiting at the press (VRChat ran), it waits, even if VRChat closed since (review C6); one that starts now stops it.
            if shown.vrchat_running || d.vrchat_runs() {
                Outcome { freed: 0, said: tr(RUNNING).into(), whole: false }
            } else {
                match d.vrchat(*kind, &mut |so_far| progress(before + so_far)) {
                    None => Outcome { freed: 0, said: tr(super::vrchat_cache::CHANGED).into(), whole: false },
                    Some(c) if c.stopped => Outcome { freed: c.freed, said: orbiters_i18n::fill(tr(super::vrchat_cache::STOPPED), &[("size", &super::vrchat_cache::bytes_said(c.freed))]), whole: false },
                    Some(c) if c.changed => Outcome { freed: c.freed, said: tr(super::vrchat_cache::CHANGED).into(), whole: false },
                    Some(c) if c.failed > 0 => Outcome {
                        freed: c.freed,
                        said: orbiters_i18n::fill(tr(super::vrchat_cache::PARTLY), &[("size", &super::vrchat_cache::bytes_said(c.freed)), ("count", &c.failed)]),
                        whole: false,
                    },
                    Some(c) => Outcome { freed: c.freed, said: freed_said(c.freed), whole: true },
                }
            }
        } else if row.id == RECORDINGS {
            let chosen: Vec<Capture> = shown.chosen_captures(choice, now).cloned().collect();
            if chosen.is_empty() {
                Outcome { freed: 0, said: tr(NO_CAPTURE).into(), whole: true }
            } else {
                let mut so_far = 0;
                let r = d.recordings(&chosen, &mut |bytes| {
                    so_far += bytes;
                    progress(before + so_far);
                });
                let size = super::vrchat_cache::bytes_said(r.freed);
                let (left, why) = r.left_said();
                let said = match (r.partial, left) {
                    (0, 0) => freed_said(r.freed),
                    (0, left) => orbiters_i18n::fill(tr(DONE_SOME), &[("size", &size), ("count", &left), ("why", &tr(why))]),
                    (partial, 0) => orbiters_i18n::fill(tr(PARTLY_DONE), &[("size", &size), ("count", &partial)]),
                    (partial, left) => orbiters_i18n::fill(tr(PARTLY_AND_LEFT), &[("size", &size), ("count", &partial), ("left", &left), ("why", &tr(why))]),
                };
                Outcome { freed: r.freed, said, whole: r.partial == 0 && left == 0 }
            }
        } else {
            let mut so_far = 0;
            match d.part(&row.id, &mut |bytes| {
                so_far += bytes;
                progress(before + so_far);
            }) {
                Some((freed, failed)) => Outcome { freed, said: super::cleanable::said(freed, failed), whole: failed == 0 },
                None => continue,
            }
        };
        progress(before + outcome.freed);
        out.push((row.id.clone(), outcome));
    }
    out
}

/// The whole clean in one line.
pub fn summary(outcomes: &[(String, Outcome)]) -> String {
    if outcomes.is_empty() {
        return tr(NOTHING_CHOSEN).into();
    }
    let freed = super::vrchat_cache::bytes_said(outcomes.iter().map(|(_, o)| o.freed).sum());
    let text = if outcomes.iter().all(|(_, o)| o.whole) { tr(ALL_FREED) } else { tr(SOME_LEFT) };
    orbiters_i18n::fill(text, &[("size", &freed)])
}

/// The service's own [`Doers`]; `root`: the library the settings name at the press.
struct Service<'a> {
    ctl: &'a Shared,
    plan: Option<super::vrchat_cache::Plan>,
    root: PathBuf,
}

impl Doers for Service<'_> {
    fn vrchat_runs(&mut self) -> bool {
        super::vrchat_cache::vrchat_runs_now()
    }

    fn vrchat(&mut self, kind: Kind, freed: &mut dyn FnMut(u64)) -> Option<Cleaned> {
        let plan = self.plan.as_ref()?;
        let part = super::vrchat_cache::Plan { id: plan.id, roots: plan.roots.iter().filter(|r| r.kind == kind).cloned().collect() };
        Some(super::vrchat_cache::clean_reporting(&part, &mut super::vrchat_cache::vrchat_runs_now, freed))
    }

    fn recordings(&mut self, chosen: &[Capture], freed: &mut dyn FnMut(u64)) -> Recordings {
        let ctl = self.ctl;
        let blocked = |d: &Path| ctl.cleanup_blocked(d);
        let blocked = in_library(&self.root, &blocked);
        let mut out = Recordings::default();
        for c in chosen {
            if c.kept || c.dir.join(KEEP_FILE).is_file() {
                continue;
            }
            // Held for its whole turn: no reconstruction or library clean-up starts on it meanwhile (review C11).
            let Some(_held) = ctl.reserve_for_quick_clean(&c.dir) else {
                out.left += 1;
                continue;
            };
            out += clean_captures_reporting(std::slice::from_ref(c), &blocked, &|d: &Path| ctl.share_pending(d), freed);
        }
        ctl.bump_library();
        out
    }

    fn part(&mut self, id: &str, freed: &mut dyn FnMut(u64)) -> Option<(u64, u64)> {
        let part = super::cleanable::PARTS.iter().find(|p| p.id() == id)?;
        Some(part.empty_reporting(self.ctl, freed))
    }
}

/// The moment a press judged the captures' ages by (review C1): what the surface showed, never later than now (a later one could
/// only add captures).
fn judged_at(at: i64) -> i64 {
    at.min(time::OffsetDateTime::now_utc().unix_timestamp())
}

/// When a session was made (its manifest's `created_utc`), in Unix seconds; 0 when it does not say.
fn made_at(created_utc: &str) -> i64 {
    time::OffsetDateTime::parse(created_utc, &time::format_description::well_known::Rfc3339).map_or(0, |t| t.unix_timestamp())
}

impl Controller {
    /// A surface shows Quick clean's sizes (the window's Free space shortcut, popup or card; the overlay's Free space chip or page):
    /// they are measured again while these keep coming, at once when one comes after none (batch 1215).
    pub fn watch_quick_clean(&self) {
        let was = live_watched();
        LIVE_WATCHED_UNTIL.store(now_ms() + LIVE_LEASE_MS, Ordering::Relaxed);
        if !was {
            self.rests.wake(LIVE_LOOP);
        }
    }

    /// Starts the live estimate once a surface asked for Quick clean (one thread per process; it ends with the controller).
    fn keep_live(self: &Shared) {
        if cfg!(test) || LIVE.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = std::sync::Arc::downgrade(self);
        #[cfg(target_os = "macos")]
        let rest = self.rest(LIVE_LOOP, |s| s.launcher.desktop_game.is_some());
        #[cfg(not(target_os = "macos"))]
        let rest = self.rest(LIVE_LOOP, |_| ());
        let spawned = std::thread::Builder::new().name(LIVE_LOOP.into()).spawn(move || {
            let mut said = None::<Instant>;
            live_loop(&rest, |watched| {
                let ctl = weak.upgrade()?;
                if !watched {
                    // Nothing shows the sizes: no walk of the caches until a surface asks again.
                    return Some(LIVE_EVERY_IN_GAME);
                }
                #[cfg(target_os = "macos")]
                let running = ctl.view().launcher.desktop_game.is_some();
                // A VRChat on this computer: one on the network leaves this computer's caches free (review C6).
                #[cfg(not(target_os = "macos"))]
                let running = ctl.view().vrchat.runs_here();
                // (`data_dir` is `paths::vrchat_log_dir` everywhere but on a Mac, where it is the engine's prefix.)
                let cost = ctl.quick_clean_live_tick(super::vrchat_cache::data_dir().as_deref(), running);
                let wait = live_wait(cost, running);
                // What it costs, in the log now and then (the first time, then every ten minutes).
                if said.is_none_or(|at| at.elapsed() >= Duration::from_secs(600)) {
                    said = Some(Instant::now());
                    log_info!("quick clean: measured again in {ms:.1} ms, next in {next} s (VRChat running: {running})", ms = cost.as_secs_f64() * 1000.0, next = wait.as_secs(), running = running); // i18n: not shown (a log's line)
                }
                Some(wait)
            });
            LIVE.store(false, Ordering::SeqCst);
        });
        if let Err(e) = spawned {
            LIVE.store(false, Ordering::SeqCst);
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }

    /// One live re-measure of VRChat's folder `data` (none: not on this computer) and Orbiters' own parts, `running` VRChat; the state
    /// changes only when a size did. What the measure took.
    pub(super) fn quick_clean_live_tick(&self, data: Option<&Path>, running: bool) -> Duration {
        let started = Instant::now();
        let generation = GENERATION.load(Ordering::SeqCst);
        if self.view().quick_clean.state != State::Measured {
            return started.elapsed();
        }
        let (vrchat, cache_plan) = match data {
            Some(d) => {
                let (sizes, plan) = super::vrchat_cache::remeasure_every(d);
                (Some(sizes), plan)
            }
            None => (None, 0),
        };
        let parts: Vec<(&str, &str, &str, u64)> = super::cleanable::PARTS.iter().map(|p| (p.id(), p.title(), p.cost(), p.measure(self))).collect();
        let cost = started.elapsed();
        if refreshed(&self.view().quick_clean, vrchat.as_deref(), cache_plan, running, &parts).is_some() {
            self.update(|s| {
                if s.quick_clean.state != State::Measured || GENERATION.load(Ordering::SeqCst) != generation {
                    return;
                }
                if let Some(next) = refreshed(&s.quick_clean, vrchat.as_deref(), cache_plan, running, &parts) {
                    s.quick_clean = next;
                }
            });
        }
        cost
    }

    /// The captures folder changed (review C2): the captures measured in the last one are no longer offered, and Quick clean is
    /// measured again in the new one when it was showing.
    pub(super) fn quick_clean_library_moved(self: &Shared) {
        let measured = self.update(|s| {
            s.quick_clean.captures.clear();
            if let Some(r) = s.quick_clean.rows.iter_mut().find(|r| r.id == RECORDINGS) {
                r.bytes = 0;
            }
            s.quick_clean.state == State::Measured
        });
        if measured {
            self.quick_clean(Ask::Measure);
        }
    }

    /// The library's sessions: their folders, names and when they were made.
    fn quick_clean_sessions(&self) -> Vec<(PathBuf, String, i64)> {
        super::list_sessions(&self.settings().sessions_dir)
            .into_iter()
            .map(|s| {
                let title = s.manifest.world.as_ref().and_then(|w| w.name.clone()).unwrap_or_else(|| s.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                (s.dir, title, made_at(&s.manifest.created_utc))
            })
            .collect()
    }

    /// Whether a share of `dir` is under way or failed (a retry would want it as it is).
    fn share_pending(&self, dir: &Path) -> bool {
        let key = dir.to_string_lossy();
        self.view().capture_shares.iter().any(|j| j.key == key && matches!(j.outcome, None | Some(super::shares::Outcome::Failed { .. })))
    }

    /// Home's Quick clean: measures, cleans what the person ticked of a measure (its confirming press), or keeps a capture.
    pub fn quick_clean(self: &Shared, ask: Ask) {
        if let Ask::Keep { dir, keep } = &ask {
            let marker = dir.join(KEEP_FILE);
            let root = self.settings().sessions_dir;
            if super::cleanup::session_folder(&root, dir) {
                let _ = if *keep { std::fs::write(&marker, b"") } else { std::fs::remove_file(&marker) };
                self.update(|s| {
                    if let Some(c) = s.quick_clean.captures.iter_mut().find(|c| &c.dir == dir) {
                        c.kept = *keep;
                    }
                    let recordings: u64 = s.quick_clean.captures.iter().filter(|c| !c.kept).map(|c| c.bytes).sum();
                    if let Some(r) = s.quick_clean.rows.iter_mut().find(|r| r.id == RECORDINGS) {
                        r.bytes = recordings;
                    }
                });
            }
            return;
        }
        let busy = self.update(|s| {
            let busy = matches!(s.quick_clean.state, State::Measuring | State::Cleaning);
            if !busy {
                s.quick_clean.state = if matches!(ask, Ask::Clean { .. }) { State::Cleaning } else { State::Measuring };
                s.quick_clean.said = None;
                s.quick_clean.cleaned = false;
                for r in &mut s.quick_clean.rows {
                    r.outcome = None;
                }
                // What the bar goes to: what the press frees as measured, the ages judged when shown.
                s.quick_clean.to_free = if let Ask::Clean { choice, at, .. } = &ask { s.quick_clean.total(choice, judged_at(*at)) } else { 0 };
                s.quick_clean.freed = 0;
            }
            busy
        });
        if busy {
            return;
        }
        // A live re-measure under way when this began is not written over what this finds.
        GENERATION.fetch_add(1, Ordering::Relaxed);
        self.keep_live();
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("quick-clean".into()).spawn(move || {
            let root = ctl.settings().sessions_dir;
            let busy = |d: &Path| ctl.cleanup_blocked(d);
            let blocked = in_library(&root, &busy);
            let shared = |d: &Path| ctl.share_pending(d);
            let mut outcomes: Vec<(String, Outcome)> = Vec::new();
            let mut said = None;
            if let Ask::Clean { plan, choice, at } = ask {
                let shown = ctl.view().quick_clean.clone();
                let plan = (shown.cache_plan == plan).then(|| Controller::vrchat_cache_plan(plan)).flatten();
                let now = judged_at(at);
                // At most a few times a second: the surfaces' bar springs between the steps.
                let mut told = std::time::Instant::now();
                let mut progress = |freed: u64| {
                    if told.elapsed() >= PROGRESS_EVERY {
                        told = std::time::Instant::now();
                        ctl.update(|s| s.quick_clean.freed = freed);
                    }
                };
                outcomes = clean_choice(&shown, &choice, now, &mut Service { ctl: &ctl, plan, root: root.clone() }, &mut progress);
                let freed: u64 = outcomes.iter().map(|(_, o)| o.freed).sum();
                // The clean is over: what follows is measuring again, said as such (review C5: a full bar while measuring read as
                // still cleaning).
                ctl.update(|s| {
                    s.quick_clean.freed = freed;
                    s.quick_clean.state = State::Measuring;
                });
                said = Some(summary(&outcomes));
            }
            // Measured (again, after a clean): VRChat's parts, the captures, Orbiters' own.
            let (vrchat, cache_plan, running) = match super::vrchat_cache::data_dir() {
                Some(data) => {
                    let (sizes, plan, _) = super::vrchat_cache::measure_every_into_plan(&data);
                    (Some(sizes), plan, super::vrchat_cache::vrchat_runs_now())
                }
                None => (None, 0, false),
            };
            let listed = ctl.quick_clean_sessions();
            let sessions: Vec<(PathBuf, String)> = listed.iter().map(|(d, t, _)| (d.clone(), t.clone())).collect();
            let made: std::collections::HashMap<&PathBuf, i64> = listed.iter().map(|(d, _, m)| (d, *m)).collect();
            let mut captures = captures(&sessions, &blocked, &shared);
            for c in &mut captures {
                c.made_at = made.get(&c.dir).copied().unwrap_or(0);
            }
            let parts: Vec<(&str, &str, &str, u64)> = super::cleanable::PARTS.iter().map(|p| (p.id(), p.title(), p.cost(), p.measure(&*ctl))).collect();
            let mut rows = rows_of(vrchat.as_deref(), &captures, &parts);
            for row in &mut rows {
                row.outcome = outcomes.iter().find(|(id, _)| *id == row.id).map(|(_, o)| o.clone());
            }
            let cleaned = !outcomes.is_empty() && outcomes.iter().all(|(_, o)| o.whole);
            ctl.update(|s| {
                let (freed, to_free) = (s.quick_clean.freed, s.quick_clean.to_free);
                s.quick_clean = Status { state: State::Measured, cache_plan, rows, captures, vrchat_running: running, said, cleaned, freed, to_free };
            });
        });
        if let Err(e) = spawned {
            self.update(|s| s.quick_clean.state = State::Unknown);
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::contracts::manifest::{KEYFRAMES_DIR, MANIFEST_FILE};

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Batch 1215 item 4: the live estimate walks nothing while no surface shows the sizes (before: every 5 s while VRChat ran,
    /// every 30 s otherwise, for ever, the window closed); a surface that begins to show them has them measured at once, and again
    /// at the live pace while it keeps asking. In its own process: the lease is the process's.
    #[test]
    fn the_live_estimate_walks_only_while_a_surface_shows_the_sizes() {
        const CHILD: &str = "ORBITERS_QUICK_CLEAN_LIVE_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "controller::quick_clean::tests::the_live_estimate_walks_only_while_a_surface_shows_the_sizes", "--nocapture"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            println!("{}", String::from_utf8_lossy(&result.stdout));
            assert!(result.status.success(), "{} {}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
            return;
        }
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        let rest = ctl.rest(LIVE_LOOP, |_| ());
        let walks = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Instant>::new()));
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let thread = {
            let (walks, stop) = (walks.clone(), stop.clone());
            std::thread::spawn(move || {
                live_loop(&rest, |watched| {
                    if stop.load(Ordering::SeqCst) {
                        return None;
                    }
                    if watched {
                        walks.lock().unwrap().push(Instant::now());
                        // A measure of 10 ms: the next one at the live pace (VRChat running).
                        return Some(live_wait(Duration::from_millis(10), true));
                    }
                    Some(LIVE_EVERY_IN_GAME)
                })
            })
        };
        std::thread::sleep(Duration::from_secs(8));
        let idle = walks.lock().unwrap().len();
        println!("no surface: {idle} walks in 8 s (before: one every {} s in a game)", LIVE_EVERY_IN_GAME.as_secs());
        assert_eq!(idle, 0, "no walk while nothing shows the sizes");
        let asked = Instant::now();
        ctl.watch_quick_clean();
        while walks.lock().unwrap().is_empty() && asked.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        let first = walks.lock().unwrap().first().map(|t| t.duration_since(asked));
        println!("a surface asked: first walk after {first:?}");
        assert!(first.is_some_and(|d| d < Duration::from_millis(500)), "measured at once: {first:?}");
        // Kept up while it asks every two seconds: the live pace.
        for _ in 0..4 {
            std::thread::sleep(Duration::from_secs(2));
            ctl.watch_quick_clean();
        }
        let shown = walks.lock().unwrap().len();
        println!("asked for 8 s: {shown} walks");
        assert!(shown >= 2, "{shown} walks while a surface shows the sizes");
        stop.store(true, Ordering::SeqCst);
        ctl.rests.wake(LIVE_LOOP);
        thread.join().unwrap();
    }

    fn scratch() -> Scratch {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-quick-clean-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    /// A session: a manifest, keyframes (its recording), and, when `result`, a finished reconstruction (splats that read back,
    /// a report), else none; `broken`: splats cut short.
    fn session(root: &Path, name: &str, result: bool, broken: bool) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(dir.join(KEYFRAMES_DIR)).unwrap();
        std::fs::write(dir.join(MANIFEST_FILE), b"{}").unwrap();
        std::fs::write(dir.join(KEYFRAMES_DIR).join("000001.png"), vec![1u8; 5000]).unwrap();
        std::fs::write(dir.join(orbiters_core::contracts::performance::SKELETON_FILE), b"skeleton").unwrap();
        if result {
            let out = reconstruction::result_dir(&dir);
            std::fs::create_dir_all(&out).unwrap();
            let mut g = orbiters_reconstruct::gaussians::Gaussians::default();
            g.push([0.0, 0.0, 1.0], [-3.0; 3], [1.0, 0.0, 0.0, 0.0], 1.0, [0.5; 3]);
            orbiters_reconstruct::ply::write(&out.join(reconstruction::PLY_FILE), &g).unwrap();
            if broken {
                let ply = out.join(reconstruction::PLY_FILE);
                let bytes = std::fs::read(&ply).unwrap();
                std::fs::write(&ply, &bytes[..bytes.len() - 10]).unwrap();
            }
            std::fs::write(out.join(reconstruction::REPORT_FILE), serde_json::to_vec(&reconstruction::Report::default()).unwrap()).unwrap();
        }
        dir
    }

    fn never(_: &Path) -> Option<&'static str> {
        None
    }

    fn no_share(_: &Path) -> bool {
        false
    }

    /// Only a capture reconstructed whole, idle, not shared-in-progress and not kept qualifies; its recording goes and its 3D view,
    /// its skeleton band and its manifest stay; every other state is left as it was.
    #[test]
    fn only_reconstructed_idle_captures_lose_their_recording() {
        let s = scratch();
        let done = session(&s.0, "done", true, false);
        let none = session(&s.0, "not-reconstructed", false, false);
        let broken = session(&s.0, "broken-result", true, true);
        let queued = session(&s.0, "queued", true, false);
        let sharing = session(&s.0, "sharing", true, false);
        let kept = session(&s.0, "kept", true, false);
        std::fs::write(kept.join(KEEP_FILE), b"").unwrap();
        let all: Vec<(PathBuf, String)> = [&done, &none, &broken, &queued, &sharing, &kept].iter().map(|d| ((*d).clone(), d.file_name().unwrap().to_string_lossy().into_owned())).collect();
        let blocked = |d: &Path| (d == queued.as_path()).then_some("it waits to be reconstructed");
        let shared = |d: &Path| d == sharing.as_path();
        let list = captures(&all, &blocked, &shared);
        let names: Vec<(&str, bool)> = list.iter().map(|c| (c.title.as_str(), c.kept)).collect();
        assert_eq!(names, [("done", false), ("kept", true)], "only reconstructed, whole and idle captures; kept ones listed as kept");
        assert!(list[0].bytes >= 5000);
        let r = clean_captures(&list, &blocked, &shared);
        assert!(r.freed >= 5000 && r.left == 0 && r.partial == 0, "{r:?}");
        assert!(!done.join(KEYFRAMES_DIR).exists(), "its recording went");
        assert!(cleanup::has_view(&done) && done.join(orbiters_core::contracts::performance::SKELETON_FILE).is_file() && done.join(MANIFEST_FILE).is_file(), "its view and its streams stay");
        for untouched in [&none, &broken, &queued, &sharing, &kept] {
            assert!(untouched.join(KEYFRAMES_DIR).join("000001.png").is_file(), "{} left alone", untouched.display());
        }
    }

    /// A capture that came to be reconstructed again, shared or kept between the measure and the press is left alone then.
    #[test]
    fn what_changed_since_the_measure_is_left_alone() {
        let s = scratch();
        let a = session(&s.0, "a", true, false);
        let b = session(&s.0, "b", true, false);
        let list = captures(&[(a.clone(), "a".into()), (b.clone(), "b".into())], &never, &no_share);
        assert_eq!(list.len(), 2);
        std::fs::write(b.join(KEEP_FILE), b"").unwrap();
        let blocked = |d: &Path| (d == a.as_path()).then_some("it is being reconstructed");
        assert_eq!(clean_captures(&list, &blocked, &no_share).left, 1);
        assert!(a.join(KEYFRAMES_DIR).join("000001.png").is_file() && b.join(KEYFRAMES_DIR).join("000001.png").is_file());
    }

    #[test]
    fn a_result_cut_short_does_not_open() {
        let s = scratch();
        assert!(result_opens(&session(&s.0, "ok", true, false)));
        assert!(!result_opens(&session(&s.0, "cut", true, true)));
        assert!(!result_opens(&session(&s.0, "none", false, false)));
    }

    /// A fake service: VRChat running or not, each VRChat part's result, recordings removed for real (temp folders), parts that
    /// free or fail; it notes what it was asked.
    #[derive(Default)]
    struct Fake {
        running: bool,
        plan_gone: bool,
        vrchat_failed: usize,
        asked: Vec<String>,
        part_fails: bool,
    }

    impl Doers for Fake {
        fn vrchat_runs(&mut self) -> bool {
            self.running
        }
        fn vrchat(&mut self, kind: Kind, freed: &mut dyn FnMut(u64)) -> Option<Cleaned> {
            self.asked.push(format!("vrchat {kind:?}"));
            if self.plan_gone {
                return None;
            }
            for so_far in [250, 500, 1_000] {
                freed(so_far);
            }
            Some(Cleaned { freed: 1_000, failed: self.vrchat_failed, ..Default::default() })
        }
        fn recordings(&mut self, chosen: &[Capture], freed: &mut dyn FnMut(u64)) -> Recordings {
            self.asked.push(format!("recordings {}", chosen.len()));
            clean_captures_reporting(chosen, &never, &no_share, freed)
        }
        fn part(&mut self, id: &str, freed: &mut dyn FnMut(u64)) -> Option<(u64, u64)> {
            self.asked.push(format!("part {id}"));
            for bytes in [4, 6] {
                freed(bytes);
            }
            Some(if self.part_fails { (10, 2) } else { (10, 0) })
        }
    }

    fn rows(captures: &[Capture]) -> Vec<Row> {
        let sizes = [(Kind::WorldsAndAvatars, 1_000), (Kind::Pictures, 300), (Kind::Web, 200)];
        rows_of(Some(&sizes), captures, &[("old-logs", "Logs", "Notes", 10)])
    }

    /// The rows: VRChat's three parts, the recordings, Orbiters' own; VRChat's downloads and the recordings ticked by default;
    /// without VRChat's folder its rows are not offered, and a part its folder lacks neither (its downloads always are).
    #[test]
    fn the_checklist_has_a_row_for_each_part() {
        let ids = |rows: Vec<Row>| rows.into_iter().map(|r| (r.id, r.default_on)).collect::<Vec<_>>();
        assert_eq!(
            ids(rows(&[])),
            [("vrchat-downloads".to_string(), true), ("vrchat-images".into(), false), ("vrchat-web".into(), false), (RECORDINGS.into(), true), ("old-logs".into(), false)]
        );
        assert_eq!(ids(rows_of(None, &[], &[])), [(RECORDINGS.to_string(), true)]);
        assert_eq!(ids(rows_of(Some(&[]), &[], &[])).len(), 2, "VRChat's downloads row even when empty, not its other parts");
        for r in rows(&[]) {
            assert!(!r.title.is_empty() && !r.cost.is_empty(), "{}", r.id);
        }
    }

    /// Nothing ticked: nothing is asked of anything, and it says so.
    #[test]
    fn nothing_ticked_cleans_nothing() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let mut fake = Fake::default();
        let out = clean_choice(&shown, &Choice::default(), 0, &mut fake, &mut |_| {});
        assert!(out.is_empty() && fake.asked.is_empty());
        assert_eq!(summary(&out), "Nothing was chosen.");
    }

    /// While VRChat runs its rows are left, each saying why; the others still go.
    #[test]
    fn vrchat_running_leaves_its_rows_and_cleans_the_rest() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let mut fake = Fake { running: true, ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-downloads".into(), "vrchat-web".into(), "old-logs".into()], age_days: 0 };
        let out = clean_choice(&shown, &choice, 0, &mut fake, &mut |_| {});
        assert_eq!(fake.asked, ["part old-logs"]);
        assert_eq!(out.len(), 3);
        for (id, o) in &out[..2] {
            assert!(!o.whole && o.freed == 0 && o.said.contains("VRChat is running"), "{id}: {o:?}");
        }
        assert!(out[2].1.whole && out[2].1.freed == 10);
        assert!(summary(&out).contains("some rows left"));
    }

    /// Only the VRChat parts ticked are cleaned, each on its own; a part that fails mid-way says what it freed and what it left,
    /// and a plan no longer the one shown cleans nothing.
    #[test]
    fn each_vrchat_part_is_cleaned_on_its_own() {
        let shown = Status { rows: rows(&[]), ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-images".into(), "old-logs".into()], age_days: 0 };
        let mut fake = Fake { vrchat_failed: 3, part_fails: true, ..Default::default() };
        let out = clean_choice(&shown, &choice, 0, &mut fake, &mut |_| {});
        assert_eq!(fake.asked, ["vrchat Pictures", "part old-logs"]);
        assert!(!out[0].1.whole && out[0].1.said.contains("3 files could not be removed"), "{:?}", out[0]);
        assert!(!out[1].1.whole && out[1].1.said.contains("2 could not be removed"), "{:?}", out[1]);
        let mut gone = Fake { plan_gone: true, ..Default::default() };
        let out = clean_choice(&shown, &Choice { ticked: vec!["vrchat-downloads".into()], age_days: 0 }, 0, &mut gone, &mut |_| {});
        assert!(out[0].1.freed == 0 && !out[0].1.whole);
        let mut fine = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec!["vrchat-downloads".into()], age_days: 0 }, 0, &mut fine, &mut |_| {});
        assert!(out[0].1.whole && out[0].1.freed == 1_000 && summary(&out) == "1 KB freed in all.", "{out:?}");
    }

    /// The recordings: only the captures ticked (not kept) and old enough go, for real, on temp folders.
    #[test]
    fn the_recordings_go_by_choice_and_age() {
        let s = scratch();
        let now = 100 * 86_400;
        let old = session(&s.0, "old", true, false);
        let recent = session(&s.0, "recent", true, false);
        let kept = session(&s.0, "kept", true, false);
        std::fs::write(kept.join(KEEP_FILE), b"").unwrap();
        let mut list = captures(&[(old.clone(), "old".into()), (recent.clone(), "recent".into()), (kept.clone(), "kept".into())], &never, &no_share);
        for c in &mut list {
            c.made_at = now - if c.title == "recent" { 2 } else { 40 } * 86_400;
        }
        let shown = Status { rows: rows(&list), captures: list, ..Default::default() };
        let mut fake = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 30 }, now, &mut fake, &mut |_| {});
        assert_eq!(fake.asked, ["recordings 1"]);
        assert!(out[0].1.whole && out[0].1.freed >= 5_000, "{out:?}");
        assert!(!old.join(orbiters_core::contracts::manifest::KEYFRAMES_DIR).exists(), "the old one's recording went");
        for left in [&recent, &kept] {
            assert!(left.join(orbiters_core::contracts::manifest::KEYFRAMES_DIR).join("000001.png").is_file(), "{} stays", left.display());
        }
        // Nothing old enough: said, nothing removed.
        let mut none = Fake::default();
        let out = clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 90 }, now, &mut none, &mut |_| {});
        assert!(none.asked.is_empty() && out[0].1.said == "No capture to free with this choice.");
    }

    /// Batch 1214 (the owner: "a progress bar while cleaning"): the clean says what it freed so far, in all, as it goes: never
    /// backwards, each row's bytes on top of the rows before, ending at what it freed.
    #[test]
    fn a_clean_tells_its_progress_as_it_goes() {
        let s = scratch();
        let old = session(&s.0, "old", true, false);
        let list = captures(&[(old.clone(), "old".into())], &never, &no_share);
        let shown = Status { rows: rows(&list), captures: list, ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-downloads".into(), RECORDINGS.into(), "old-logs".into()], age_days: 0 };
        assert_eq!(shown.total(&choice, 0), 1_000 + shown.captures[0].bytes + 10, "what the bar goes to");
        let mut heard = Vec::new();
        let out = clean_choice(&shown, &choice, 0, &mut Fake::default(), &mut |so_far| heard.push(so_far));
        let freed: u64 = out.iter().map(|(_, o)| o.freed).sum();
        assert!(heard.windows(2).all(|w| w[0] <= w[1]), "never backwards: {heard:?}");
        assert_eq!(&heard[..3], [250, 500, 1_000], "VRChat's part as it goes");
        assert!(heard.iter().any(|b| *b > 1_000 && *b < freed), "the recordings file by file: {heard:?}");
        // Batch 1214's headset look: a clean of only Orbiters' own parts (3D worlds, 1.1 GB) kept the bar empty until the end.
        assert!(heard.contains(&(freed - 6)), "Orbiters' own part entry by entry, not only once done: {heard:?}");
        assert_eq!(heard.last(), Some(&freed), "ends at what it freed");
        assert_eq!(freed, shown.total(&choice, 0));
    }

    /// A folder like VRChat's, with its worlds and avatars cache holding `bytes` in a first download.
    fn vrchat_folder(root: &Path) -> PathBuf {
        let data = root.join("VRChat");
        std::fs::create_dir_all(data.join("Cache-WindowsPlayer").join("avtr_1").join("v1")).unwrap();
        std::fs::write(data.join("Cache-WindowsPlayer").join("avtr_1").join("v1").join("__data"), vec![0u8; 1_000]).unwrap();
        data
    }

    /// Batch 1214, the stale estimate's cause (the owner saw 0 KB in a world after a clean while VRChat downloaded avatars): Quick clean
    /// was measured when first shown and right after a clean, never again. The live re-measure follows what VRChat downloads, keeps the
    /// plan a press confirms while the folders are the same, counts VRChat's downloads in the estimate while it runs (a press frees them
    /// once it is closed), lets go of the last clean's words once a size changed, and leaves a clean under way alone.
    #[test]
    fn the_estimate_follows_what_vrchat_downloads_after_a_clean() {
        let s = scratch();
        let data = vrchat_folder(&s.0);
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|st| st.quick_clean = Status { state: State::Measured, said: Some("747 MB freed in all.".into()), cleaned: true, ..Default::default() });
        ctl.quick_clean_live_tick(Some(&data), false);
        let first = ctl.view().quick_clean.clone();
        let downloads = |st: &Status| st.row("vrchat-downloads").map(|r| r.bytes);
        assert_eq!(downloads(&first), Some(1_000));
        assert!(first.said.is_none() && !first.cleaned, "the last clean's words went with the sizes they spoke of");
        // People arrive: VRChat downloads their avatars.
        for (i, bytes) in [(2, 4_000usize), (3, 20_000)] {
            let dir = data.join("Cache-WindowsPlayer").join(format!("avtr_{i}")).join("v1");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("__data"), vec![0u8; bytes]).unwrap();
        }
        ctl.quick_clean_live_tick(Some(&data), true);
        let grown = ctl.view().quick_clean.clone();
        assert_eq!(downloads(&grown), Some(25_000), "the size follows the downloads");
        assert_eq!(grown.cache_plan, first.cache_plan, "the same folders: a press still confirms the plan shown");
        let choice = grown.default_choice();
        assert_eq!(grown.estimate(&choice, 0), 25_000, "shown while VRChat runs");
        assert_eq!(grown.total(&choice, 0), 0, "a press now leaves them for when VRChat is closed");
        // Nothing changed: the state is not touched.
        ctl.quick_clean_live_tick(Some(&data), true);
        assert_eq!(ctl.view().quick_clean, grown);
        // A clean under way is never written over.
        ctl.update(|st| st.quick_clean.state = State::Cleaning);
        std::fs::write(data.join("Cache-WindowsPlayer").join("avtr_1").join("v1").join("more"), vec![0u8; 9_000]).unwrap();
        ctl.quick_clean_live_tick(Some(&data), true);
        assert_eq!(downloads(&ctl.view().quick_clean), Some(25_000));
    }

    /// What a live re-measure costs on a large VRChat cache (run by hand: `-- --ignored live_measure_cost --nocapture`): 3,000
    /// downloads of two files each, as VRChat files them (`<id>/<version>/__data` and `__info`), with the system's listing warm, as
    /// it is from the second measure on.
    #[test]
    #[ignore]
    fn live_measure_cost() {
        let s = scratch();
        let data = s.0.join("VRChat");
        for i in 0..3_000 {
            let dir = data.join("Cache-WindowsPlayer").join(format!("{i:016x}")).join("0123456789abcdef");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("__data"), vec![0u8; 512]).unwrap();
            std::fs::write(dir.join("__info"), b"info").unwrap();
        }
        let cache = data.join("Cache-WindowsPlayer");
        let whole = |label: &str| {
            let mut costs = Vec::new();
            for _ in 0..5 {
                let at = Instant::now();
                assert_eq!(super::super::vrchat_cache::size(&cache).0, 3_000 * (512 + 4));
                costs.push(at.elapsed());
            }
            costs.sort();
            println!("{label}: median {:?}, slowest {:?}; wait in a world {:?}", costs[2], costs[4], live_wait(costs[2], true));
        };
        whole("every folder walked (a full measure)");
        // The live re-measure: the downloads settled (their folders' times older than two minutes, as an hour from now they are).
        let later = std::time::SystemTime::now() + Duration::from_secs(3_600);
        super::super::vrchat_cache::size_known(&cache, later);
        let mut costs = Vec::new();
        for _ in 0..5 {
            let at = Instant::now();
            assert_eq!(super::super::vrchat_cache::size_known(&cache, later), 3_000 * (512 + 4));
            costs.push(at.elapsed());
        }
        costs.sort();
        println!("live re-measure, only what changed walked: median {:?}, slowest {:?}; wait in a world {:?}", costs[2], costs[4], live_wait(costs[2], true));
        // One download more: walked, the rest known.
        let dir = cache.join("ffffffffffffffff").join("0123456789abcdef");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("__data"), vec![0u8; 1_000]).unwrap();
        let at = Instant::now();
        assert_eq!(super::super::vrchat_cache::size_known(&cache, std::time::SystemTime::now()), 3_000 * (512 + 4) + 1_000);
        println!("live re-measure with a new download, now (every folder younger than two minutes walked again): {:?}", at.elapsed());
    }

    /// The live re-measure walks again only what changed: a download's folder while it is young (VRChat writes its files into it, which
    /// does not change the time of the folder above), else when its time changed; a settled one counts what it held; one removed goes.
    #[test]
    fn the_live_walk_reads_again_only_what_changed() {
        use super::super::vrchat_cache::size_known;
        let s = scratch();
        let root = s.0.join("Cache-WindowsPlayer");
        std::fs::create_dir_all(root.join("a").join("v1")).unwrap();
        std::fs::write(root.join("a").join("v1").join("__data"), vec![0u8; 100]).unwrap();
        std::fs::write(root.join("loose"), vec![0u8; 7]).unwrap();
        let now = std::time::SystemTime::now();
        let settled = now + Duration::from_secs(3_600);
        assert_eq!(size_known(&root, now), 107);
        // VRChat goes on writing into the download's own folder.
        std::fs::write(root.join("a").join("v1").join("__info"), vec![0u8; 50]).unwrap();
        assert_eq!(size_known(&root, now), 157, "young: walked again");
        assert_eq!(size_known(&root, settled), 157, "settled: its last size, not walked");
        std::fs::write(root.join("a").join("v1").join("late"), vec![0u8; 9]).unwrap();
        assert_eq!(size_known(&root, settled), 157, "settled and unchanged above: known until its walk is due");
        // Review C8: it is walked again once its last walk is old enough, and the late bytes count from then on.
        let due = settled + super::super::vrchat_cache::RECHECK_AFTER;
        assert_eq!(size_known(&root, due), 166, "walked again: the late write counts");
        // A new download changes the folder above it: walked.
        std::fs::create_dir_all(root.join("b").join("v1")).unwrap();
        std::fs::write(root.join("b").join("v1").join("__data"), vec![0u8; 1_000]).unwrap();
        assert_eq!(size_known(&root, due), 1_157 + 9, "the new one walked, the settled one known (its late bytes were counted at its walk)");
        std::fs::remove_dir_all(root.join("a")).unwrap();
        assert_eq!(size_known(&root, due), 1_007, "one removed goes");
    }

    /// The live estimate's pace: at least a hundred times what the whole measure took, at least 5 s in a world and 30 s otherwise.
    /// Review C9: the wait used to be capped at 2 min, so a measure over 1.2 s (a slow disk, a huge cache) took more than a hundredth
    /// of a core; now the share stays under it whatever the measure costs.
    #[test]
    fn the_live_estimate_costs_at_most_a_hundredth_of_a_core() {
        assert_eq!(live_wait(Duration::from_millis(3), true), LIVE_EVERY_IN_GAME);
        assert_eq!(live_wait(Duration::from_millis(3), false), LIVE_EVERY);
        assert_eq!(live_wait(Duration::from_millis(400), true), Duration::from_secs(40));
        for ms in [1u64, 50, 400, 1_200, 1_500, 3_000, 10_000, 60_000] {
            for in_game in [true, false] {
                let cost = Duration::from_millis(ms);
                let share = cost.as_secs_f64() / (cost + live_wait(cost, in_game)).as_secs_f64();
                assert!(share <= 0.01, "{ms} ms measured, in game {in_game}: {share}");
            }
        }
    }

    /// Review C1: the overlay judges ages at midnight UTC (its facts stay equal across idle turns); the press carries that moment,
    /// so a capture shown as too recent at 18:00 (made at noon seven days before) is not cleaned with the ten-day-old one shown.
    #[test]
    fn a_capture_shown_too_recent_is_never_cleaned() {
        let s = scratch();
        let day = 86_400;
        let midnight = 20_000 * day;
        let evening = midnight + 18 * 3_600;
        let old = session(&s.0, "ten-days", true, false);
        let edge = session(&s.0, "seven-days-at-noon", true, false);
        let mut list = captures(&[(old.clone(), "old".into()), (edge.clone(), "edge".into())], &never, &no_share);
        list[0].made_at = evening - 10 * day;
        list[1].made_at = midnight - 7 * day + 12 * 3_600;
        let shown = Status { rows: rows(&list), captures: list, ..Default::default() };
        let choice = Choice { ticked: vec![RECORDINGS.into()], age_days: 7 };
        // What the overlay shows, judged at midnight: only the ten-day-old one.
        let shown_now: Vec<&str> = shown.chosen_captures(&choice, midnight).map(|c| c.title.as_str()).collect();
        assert_eq!(shown_now, ["old"]);
        // The press carries that moment; the clean judges by it, never by its own later clock.
        let Ask::Clean { choice, at, .. } = shown.request(&choice, midnight) else { panic!() };
        assert_eq!(at, midnight);
        assert!(judged_at(at) <= at && judged_at(i64::MAX) <= time::OffsetDateTime::now_utc().unix_timestamp(), "never later than now");
        let mut fake = Fake::default();
        let out = clean_choice(&shown, &choice, at, &mut fake, &mut |_| {});
        assert_eq!(fake.asked, ["recordings 1"]);
        assert!(!old.join(KEYFRAMES_DIR).exists(), "the one shown went");
        assert!(edge.join(KEYFRAMES_DIR).join("000001.png").is_file(), "the one shown as too recent stays");
        assert_eq!(out[0].1.freed, shown.total(&choice, at), "it freed what the button said");
    }

    /// Review C6: VRChat's rows shown waiting at the press (it ran) are not asked for, and are left even if VRChat closed before the
    /// clean began; the request leaves everything else as chosen.
    #[test]
    fn vrchat_rows_shown_waiting_are_left_even_once_it_closed() {
        let mut shown = Status { rows: rows(&[]), vrchat_running: true, cache_plan: 7, ..Default::default() };
        let choice = Choice { ticked: vec!["vrchat-downloads".into(), "vrchat-images".into(), "old-logs".into()], age_days: 0 };
        let Ask::Clean { plan, choice: asked, at } = shown.request(&choice, 5) else { panic!() };
        assert_eq!((plan, at), (7, 5));
        assert_eq!(asked.ticked, ["old-logs"], "only what the press frees now");
        // VRChat closed between the last look and the clean: still left, as shown.
        let mut closed = Fake::default();
        let out = clean_choice(&shown, &choice, 0, &mut closed, &mut |_| {});
        assert_eq!(closed.asked, ["part old-logs"], "VRChat's caches untouched");
        assert!(out.iter().filter(|(id, _)| id.starts_with("vrchat-")).all(|(_, o)| o.freed == 0 && !o.whole));
        // Not running when shown: the request asks for them.
        shown.vrchat_running = false;
        let Ask::Clean { choice: asked, .. } = shown.request(&choice, 5) else { panic!() };
        assert_eq!(asked.ticked, choice.ticked);
    }

    /// Review C5: a recording that fails part way (a depth file in use) counts what went, says it was only partly removed (never
    /// "left as they were"), and qualifies again so the next clean finishes it.
    #[test]
    fn a_recording_removed_in_part_is_said_and_finished_next_time() {
        let s = scratch();
        let dir = session(&s.0, "locked", true, false);
        let depth = dir.join(orbiters_core::contracts::manifest::DEPTH_DIR);
        std::fs::create_dir_all(&depth).unwrap();
        std::fs::write(depth.join("000001.bin"), vec![2u8; 3_000]).unwrap();
        let list = captures(&[(dir.clone(), "locked".into())], &never, &no_share);
        assert_eq!(list.len(), 1);
        // The depth frames cannot go: held open without delete sharing (Windows), or a folder that refuses removal elsewhere.
        #[cfg(windows)]
        let hold = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).share_mode(0x1).open(depth.join("000001.bin")).unwrap()
        };
        #[cfg(not(windows))]
        let hold = {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&depth, std::fs::Permissions::from_mode(0o500)).unwrap();
        };
        let r = clean_captures(&list, &never, &no_share);
        assert_eq!((r.partial, r.left), (1, 0), "removed in part, not left: {r:?}");
        assert!(r.freed >= 5_000, "the keyframes that went count: {r:?}");
        let shown = Status { rows: rows(&list), captures: list.clone(), ..Default::default() };
        struct Partly;
        impl Doers for Partly {
            fn vrchat_runs(&mut self) -> bool {
                false
            }
            fn vrchat(&mut self, _: Kind, _: &mut dyn FnMut(u64)) -> Option<Cleaned> {
                None
            }
            fn recordings(&mut self, _: &[Capture], _: &mut dyn FnMut(u64)) -> Recordings {
                Recordings { freed: 5_000, partial: 1, ..Default::default() }
            }
            fn part(&mut self, _: &str, _: &mut dyn FnMut(u64)) -> Option<(u64, u64)> {
                None
            }
        }
        let out = clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 0 }, 0, &mut Partly, &mut |_| {});
        assert!(!out[0].1.whole && out[0].1.said.contains("only partly removed") && !out[0].1.said.contains("left as they were"), "{:?}", out[0]);
        drop(hold);
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&depth, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        // What is left qualifies again (its keyframes went already), and the next clean finishes it.
        let again = captures(&[(dir.clone(), "locked".into())], &never, &no_share);
        assert_eq!(again.len(), 1, "offered again for what is left");
        let r = clean_captures(&again, &never, &no_share);
        assert!(r.partial == 0 && r.left == 0 && r.freed >= 3_000, "{r:?}");
        assert!(!depth.exists() && cleanup::has_view(&dir), "finished, its view kept");
        assert!(captures(&[(dir, "locked".into())], &never, &no_share).is_empty(), "nothing left to offer");
    }

    /// Live run 2026-12-13: a keyframe held open (a viewer, an antivirus) stops the keyframes folder's rename, the first step, so
    /// nothing of the recording goes. Said as a file in use, never as "changed since measured"; offered again, and finished once free.
    #[cfg(windows)]
    #[test]
    fn a_recording_of_which_nothing_could_go_is_said_held_not_changed() {
        use std::os::windows::fs::OpenOptionsExt;
        let s = scratch();
        let dir = session(&s.0, "held", true, false);
        let list = captures(&[(dir.clone(), "held".into())], &never, &no_share);
        assert_eq!(list.len(), 1);
        let hold = std::fs::OpenOptions::new().read(true).share_mode(0x1).open(dir.join(KEYFRAMES_DIR).join("000001.png")).unwrap();
        let r = clean_captures(&list, &never, &no_share);
        assert_eq!((r.freed, r.partial, r.left, r.held), (0, 0, 0, 1), "nothing went, and it had not changed: {r:?}");
        assert!(dir.join(KEYFRAMES_DIR).join("000001.png").is_file());
        let shown = Status { rows: rows(&list), captures: list.clone(), ..Default::default() };
        struct Held(Recordings);
        impl Doers for Held {
            fn vrchat_runs(&mut self) -> bool {
                false
            }
            fn vrchat(&mut self, _: Kind, _: &mut dyn FnMut(u64)) -> Option<Cleaned> {
                None
            }
            fn recordings(&mut self, _: &[Capture], _: &mut dyn FnMut(u64)) -> Recordings {
                self.0
            }
            fn part(&mut self, _: &str, _: &mut dyn FnMut(u64)) -> Option<(u64, u64)> {
                None
            }
        }
        let said = |r: Recordings| clean_choice(&shown, &Choice { ticked: vec![RECORDINGS.into()], age_days: 0 }, 0, &mut Held(r), &mut |_| {})[0].1.clone();
        let out = said(r);
        assert!(!out.whole && out.said.contains("in use") && !out.said.contains("changed since"), "{out:?}");
        let both = said(Recordings { left: 1, held: 1, ..Default::default() });
        assert!(both.said.contains("2 left") && both.said.contains("changed since") && both.said.contains("in use"), "{both:?}");
        let changed = said(Recordings { left: 1, ..Default::default() });
        assert!(changed.said.contains("changed since") && !changed.said.contains("in use"), "{changed:?}");
        drop(hold);
        let again = captures(&[(dir.clone(), "held".into())], &never, &no_share);
        assert_eq!(again.len(), 1, "offered again");
        let r = clean_captures(&again, &never, &no_share);
        assert!(r.held == 0 && r.left == 0 && r.freed >= 5_000, "{r:?}");
        assert!(!dir.join(KEYFRAMES_DIR).exists() && cleanup::has_view(&dir));
    }

    /// Review C2: a capture measured in the last library is never cleaned once the captures folder is another one, nor a session that
    /// is a link to a folder outside the library.
    #[test]
    fn only_sessions_of_the_current_library_are_cleaned() {
        let s = scratch();
        let (a, b) = (s.0.join("A"), s.0.join("B"));
        std::fs::create_dir_all(&b).unwrap();
        let in_a = session(&a, "in-a", true, false);
        let list = captures(&[(in_a.clone(), "in-a".into())], &in_library(&a, &never), &no_share);
        assert_eq!(list.len(), 1, "measured in A");
        // The captures folder is now B: the capture measured in A stays.
        let r = clean_captures(&list, &in_library(&b, &never), &no_share);
        assert_eq!((r.freed, r.left), (0, 1));
        assert!(in_a.join(KEYFRAMES_DIR).join("000001.png").is_file());
        // A link in the library to a reconstructed session elsewhere is not one of its sessions.
        #[cfg(windows)]
        {
            let outside = session(&s.0, "outside", true, false);
            let link = b.join("linked");
            assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&outside).output().unwrap().status.success());
            assert!(captures(&[(link.clone(), "linked".into())], &in_library(&b, &never), &no_share).is_empty(), "not offered");
            let forged = Capture { dir: link.clone(), title: "linked".into(), bytes: 5_000, kept: false, made_at: 0 };
            assert_eq!(clean_captures(&[forged], &in_library(&b, &never), &no_share).left, 1);
            assert!(outside.join(KEYFRAMES_DIR).join("000001.png").is_file(), "what the link leads to stays");
            std::fs::remove_dir(&link).unwrap();
        }
        // The library moved: the service drops what it measured in the last one.
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.update(|st| st.quick_clean = Status { state: State::Unknown, rows: rows(&list), captures: list.clone(), ..Default::default() });
        ctl.quick_clean_library_moved();
        let st = ctl.view().quick_clean.clone();
        assert!(st.captures.is_empty() && st.row(RECORDINGS).is_some_and(|r| r.bytes == 0));
    }

    /// Review C11: Quick clean, a reconstruction and the library's clean-up are admitted under one lock: a session Quick clean holds
    /// is neither reconstructed (started or queued) nor cleaned up by the library, and one waiting to be reconstructed or cleaned up is
    /// never held by Quick clean.
    #[test]
    fn quick_clean_and_a_reconstruction_never_take_one_session_together() {
        let s = scratch();
        let mut settings = orbiters_core::settings::Settings::default();
        settings.sessions_dir = s.0.clone();
        let ctl = Controller::new(settings);
        let dir = session(&s.0, "one", true, false);
        let held = ctl.reserve_for_quick_clean(&dir).expect("nothing else has it");
        assert!(ctl.reserve_for_quick_clean(&dir).is_none(), "held once");
        let err = ctl.queue_reconstruction(dir.clone()).expect_err("held by Quick clean");
        assert!(err.to_string().contains("being deleted"), "{err}");
        assert!(ctl.view().reconstruct_queue.is_empty(), "not queued");
        assert!(ctl.clean_up(vec![dir.clone()], vec![]).is_err(), "the library's clean-up leaves it");
        drop(held);
        // The other way: waiting to be reconstructed, Quick clean does not take it.
        ctl.update(|st| st.reconstruct_queue.set(vec![dir.clone()]));
        assert!(ctl.reserve_for_quick_clean(&dir).is_none());
        ctl.update(|st| st.reconstruct_queue.set(vec![]));
        assert!(ctl.reserve_for_quick_clean(&dir).is_some(), "free again");
    }

    #[test]
    fn a_session_s_date_is_read() {
        assert_eq!(made_at("2026-12-01T10:00:00Z"), 1_796_119_200);
        assert_eq!(made_at("not a date"), 0);
    }
}
