//! Unity while it opens a project, and Unity that looks stuck while opening one.
//!
//! **What happened** (the owner, 2026-12-01): Unity 2022.3 sat on its splash at "Compiling Scripts" for good, at 0 % CPU with no log
//! line, after this app replaced ten of the project's packages while that editor was loading their assemblies. So:
//!
//! - **One gate per project** ([`try_gate`], a lock file of this app's, shared by its window and its service): a package change
//!   ([`crate::vpm::change`], which every route takes: the panel, Update all, the bridge, the gallery's and My Avatar's) holds it
//!   from before it looks until it ends; Open in Unity holds it from before it repairs a change cut halfway until Unity started.
//!   Open pressed during a change waits for it ([`Openings::wait_for_change`]), then opens.
//! - **A change waits while Unity opens the project** ([`Openings::clear_of_opening`]): its editor there with no editor window
//!   yet. It runs by itself once the window is up or the editor gone, and the panel says so ([`Openings::waiting`]). A change in a
//!   project whose editor is open goes on as before (as Creator Companion's). What it checked before waiting is checked again
//!   after (`vpm::change`, REVIEW-2 F02).
//! - **One request, one token, one deadline** ([`Request`], REVIEW-2 F03): every wait of a change, or of an Open, shares its
//!   request's cancel and its [`WAIT_LIMIT`]; Cancel reaches every wait of the project ([`Openings::cancel`]), the deadline is
//!   looked at before what is waited for, and a change looks at its cancel once more right before it changes anything.
//! - **Looks stuck** ([`Openings::see`]): its splash on screen, and for [`STUCK_AFTER`] the editor and every process under it used
//!   no CPU to speak of, read or wrote next to nothing, and its log did not grow. A slow honest opening does one of these nearly
//!   all the time; one waiting on a slow server may not, which is why this is only said, never acted on by itself (REVIEW-2 F01).
//!   Anything that cannot be read (no window at all, counters, the log) is never taken for silence. A window of its own other than
//!   the splash (Safe Mode's question, another version, a licence) is someone being asked, never stuck. Editor.log is the user's,
//!   not a project's: trusted only with one editor running, else the editor's own `-logFile`; without either the wait is
//!   [`STUCK_AFTER_UNLOGGED`].
//! - **Closed only by the person** ([`Openings::end_stuck`], the panel's Close Unity and open again): that editor's process tree,
//!   by number, after checking at that moment that it is the very process that was seen (same start, same command line), that
//!   it still shows only its splash and that it is still silent. An editor that never showed its window has nothing unsaved.
//!
//! Only Windows tells the splash from the editor's window here. Elsewhere [`Face::Unknown`]: nothing waits and nothing is ever
//! called stuck. On a Mac a stalled package manager has its own warning, with no close action.
#[cfg(target_os = "macos")]
mod package_manager;
use crate::editor::{self, Editor};
use orbiters_i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use orbiters_core::locks::Locked as _;
use std::time::{Duration, Instant};

/// How long an editor on its splash may stay silent (no CPU, no disk, no log line) before it looks stuck, its log being its own.
pub const STUCK_AFTER: Duration = Duration::from_secs(90);
/// The same when no log can be read as its own (several editors share Editor.log): CPU and disk alone, so longer.
pub const STUCK_AFTER_UNLOGGED: Duration = Duration::from_secs(180);
/// CPU an editor tree may use and still be silent: 3 % of one core (a splash that only repaints).
const QUIET_CPU: f64 = 0.03;
/// Bytes per second it may read and write and still be silent (Unity Hub's pipe, a settings file).
const QUIET_IO_PER_SECOND: f64 = 64.0 * 1024.0;
/// How long a package change waits for Unity to finish opening, or Open for a change, before giving up: once per request.
pub const WAIT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// How often a wait looks again.
const EVERY: Duration = Duration::from_millis(1000);

/// What an editor's windows show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Its editor window is up: the project is open.
    Open,
    /// Its splash only: still opening.
    Splash,
    /// No window of its at all (just started, or hidden): still opening, never called stuck.
    NoWindow,
    /// Still opening, with a window of its own asking the person something.
    Asking,
    /// This computer does not say.
    Unknown,
}

/// One look at an editor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub face: Option<Face>,
    /// CPU milliseconds of the editor and every process under it since they started.
    pub cpu_ms: Option<u64>,
    /// Bytes they read and wrote since they started.
    pub io: Option<u64>,
    /// The size of its log, only when that log is its own for sure.
    pub log: Option<u64>,
    /// Its own log is there to read and could not be: no silence is told from it.
    pub log_unreadable: bool,
    /// The log to show the person: its own `-logFile`, else Editor.log.
    pub log_path: Option<PathBuf>,
}

/// Which process an editor is: its number, when it started (seconds since the epoch, as the system says) and its command line.
/// A number alone is not enough: it is reused once its process ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub pid: u32,
    pub started: u64,
    pub command: Vec<String>,
}

/// What this app reads of the computer, and the one thing it does to it: a test has its own.
pub trait System: Send + Sync {
    /// The Unity editors open ([`editor::running`]).
    fn editors(&self) -> Vec<Editor>;
    /// Whether the project's lock file is held ([`crate::unity_open`]).
    fn locked(&self, project: &Path) -> bool;
    /// A look at the editor `pid`; `editors`, all those open now.
    fn look(&self, pid: u32, editors: &[Editor]) -> Look;
    /// Which process `pid` is now; none when it is gone or cannot be read.
    fn identity(&self, pid: u32) -> Option<Identity>;
    /// Ends the process `who` and every process under it, by number, if it is still `who` ([`editor::end_tree`]).
    fn end_tree(&self, who: &Identity) -> anyhow::Result<()>;
}

/// This computer.
pub struct Here;

impl System for Here {
    fn editors(&self) -> Vec<Editor> {
        editor::running()
    }
    fn locked(&self, project: &Path) -> bool {
        crate::unity_open(project)
    }
    fn look(&self, pid: u32, editors: &[Editor]) -> Look {
        let face = editor::face(pid);
        if face != Face::Splash {
            return Look { face: Some(face), ..Look::default() };
        }
        let Some((cpu, io, args)) = editor::work_of(pid) else { return Look { face: Some(face), ..Look::default() } };
        let size = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
        // A log that is its own and cannot be read says nothing: never a silence.
        let (log, log_unreadable, log_path) = match editor::own_log(&args) {
            Some(own) => (size(&own), size(&own).is_none(), Some(own)),
            // Editor.log is the last started editor's: its own only while it is the one editor here.
            None => {
                let shared = crate::editor_log();
                let ours = editors.len() == 1;
                let read = shared.as_deref().and_then(size);
                (read.filter(|_| ours), ours && read.is_none(), shared)
            }
        };
        Look { face: Some(face), cpu_ms: Some(cpu), io: Some(io), log, log_unreadable, log_path }
    }
    fn identity(&self, pid: u32) -> Option<Identity> {
        editor::identity(pid)
    }
    fn end_tree(&self, who: &Identity) -> anyhow::Result<()> {
        editor::end_tree(who)
    }
}

/// What a project's editor is doing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Verdict {
    #[default]
    Closed,
    /// Still opening the project; `asking`: a window of its own asks the person something.
    Opening { pid: u32, asking: bool },
    /// Open (or this computer does not tell opening from open).
    Open { pid: u32 },
    #[cfg(target_os = "macos")]
    PackageManager { log: PathBuf },
    /// Its splash only, silent for [`STUCK_AFTER`]: `who`, the very process (what Close Unity and open again may end), `log`:
    /// Unity's log.
    Stuck { who: Identity, log: Option<PathBuf> },
}

/// What one wait is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// A package change, for Unity to finish opening the project.
    ForUnity,
    /// Open in Unity, for a package change to end.
    ForChange,
}

/// One package change or one Open in Unity: its cancel and its deadline, shared by every wait it makes (REVIEW-2 F03).
#[derive(Clone, Debug)]
pub struct Request {
    pub cancel: Arc<AtomicBool>,
    pub deadline: Instant,
    /// Held while a plan is made in the project, from the first copy kept to the last put away ([`Stop::safe`]).
    making: Arc<tokio::sync::Mutex<()>>,
    told: Option<fn(Making)>,
}

/// What of a plan is being made, for whoever waits for its end ([`Stop::telling`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Making {
    /// Nothing that must not be left.
    Nothing,
    Copies,
    Installs,
    PutsBack,
    Clears,
}
impl Making {
    pub const ALL: [Self; 5] = [Self::Nothing, Self::Copies, Self::Installs, Self::PutsBack, Self::Clears];
    pub fn word(self) -> &'static str {
        match self {
            Self::Nothing => "nothing that had to be finished", // i18n: not shown (the log)
            Self::Copies => "copying what the update replaces", // i18n: not shown (the log)
            Self::Installs => "installing the update", // i18n: not shown (the log)
            Self::PutsBack => "putting the project back as it was", // i18n: not shown (the log)
            Self::Clears => "clearing its copies", // i18n: not shown (the log)
        }
    }
}

/// Asks work of a process that is to end to stop, and says when the process may end ([`crate::keep::run`]).
#[derive(Clone, Debug, Default)]
pub struct Stop {
    asked: Arc<AtomicBool>,
    making: Arc<tokio::sync::Mutex<()>>,
    told: Option<fn(Making)>,
}

impl Stop {
    /// One whose work says what of a plan it makes as it begins with that.
    pub fn telling(told: fn(Making)) -> Self {
        Self { told: Some(told), ..Self::default() }
    }

    pub fn ask(&self) {
        self.asked.store(true, Ordering::Relaxed);
    }

    pub fn asked(&self) -> bool {
        self.asked.load(Ordering::Relaxed)
    }

    /// Asks, and returns once no package plan is being made: none begins after. Not from async code.
    pub fn safe(&self) {
        self.ask();
        drop(self.making.blocking_lock());
    }
}

impl Default for Request {
    fn default() -> Self {
        Self::new()
    }
}

impl Request {
    /// A request that may wait [`WAIT_LIMIT`] in all.
    pub fn new() -> Self {
        Self::with_cancel(Arc::default())
    }

    /// One whose cancel is the caller's (a job of the bridge, which `unity_cancel_job` sets).
    pub fn with_cancel(cancel: Arc<AtomicBool>) -> Self {
        Self { cancel, deadline: Instant::now() + WAIT_LIMIT, making: Arc::default(), told: None }
    }

    /// One that `stop` cancels, and that `stop` waits for once its plan is being made.
    pub fn stopped_by(stop: &Stop) -> Self {
        Self { making: stop.making.clone(), told: stop.told, ..Self::with_cancel(stop.asked.clone()) }
    }

    pub(crate) fn makes(&self, what: Making) {
        if let Some(told) = self.told {
            told(what);
        }
    }

    pub(crate) async fn making(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.making.lock().await
    }

    pub fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// Right before a change is made: not when it was cancelled meanwhile.
    pub fn go_on(&self, what: Waiting) -> anyhow::Result<()> {
        anyhow::ensure!(!self.cancelled(), "{}", cancelled(what));
        Ok(())
    }
}

fn cancelled(what: Waiting) -> &'static str {
    match what {
        Waiting::ForUnity => tr("Cancelled: the packages were not changed."),
        Waiting::ForChange => tr("Cancelled: Unity was not opened."),
    }
}

/// The silence of one editor, look after look.
#[derive(Clone, Debug)]
struct Silence {
    at: Instant,
    cpu: Option<u64>,
    io: Option<u64>,
    log: Option<u64>,
    since: Option<Instant>,
}

/// A wait being made, as the panel shows it and Cancel reaches it.
struct Entry {
    id: u64,
    what: Waiting,
    cancel: Arc<AtomicBool>,
}

/// What this process knows of openings: one for the app ([`here`]), one of its own for each test.
#[derive(Default)]
pub struct Openings {
    silences: Mutex<HashMap<u32, Silence>>,
    #[cfg(target_os = "macos")]
    started: Mutex<HashMap<u32, Identity>>,
    /// Every wait of each project: several may wait at once (an Open behind a change waiting for Unity).
    waits: Mutex<HashMap<String, Vec<Entry>>>,
    next: AtomicU64,
}

/// The app's.
pub fn here() -> &'static Openings {
    static HERE: OnceLock<Openings> = OnceLock::new();
    HERE.get_or_init(Openings::default)
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.locked()
}

fn key(project: &Path) -> String {
    crate::discovery::key(project)
}

/// The project's gate held: no package change and no start of Unity by this app meanwhile ([`try_gate`]).
#[derive(Debug)]
pub struct Gate {
    _file: std::fs::File,
}

/// The gate of `project` (`root`: Creator Companion's folder, where this app keeps its records), or none while another change or
/// start holds it. One file a project, named by its folder's key, left in place.
pub fn try_gate(root: &Path, project: &Path) -> std::io::Result<Option<Gate>> {
    // FNV-1a: the same name in the window and the service, whatever their build.
    let hash = key(project).bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    let file = crate::repos::dir(root).join("opening").join(format!("{hash:016x}.lock"));
    crate::disk::create_dir_all(file.parent().expect("a folder"))?;
    let opened = crate::disk::open(std::fs::File::options().create(true).write(true).truncate(false), &file)?;
    match opened.try_lock() {
        Ok(()) => Ok(Some(Gate { _file: opened })),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// Open in Unity met a package change of the project running: it waits for it ([`Openings::wait_for_change`]).
#[derive(Debug)]
pub struct ChangeRunning;

impl std::fmt::Display for ChangeRunning {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("A package change of this project is running: Unity opens once it ends."))
    }
}

impl std::error::Error for ChangeRunning {}

/// A wait shown by the panel while it lasts.
struct Registered<'a> {
    openings: &'a Openings,
    key: String,
    id: u64,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let mut waits = held(&self.openings.waits);
        if let Some(list) = waits.get_mut(&self.key) {
            list.retain(|e| e.id != self.id);
            if list.is_empty() {
                waits.remove(&self.key);
            }
        }
    }
}

impl Openings {
    /// The editor of `project` among `editors` (its lock file read only for an editor whose command line could not be).
    fn editor_of(&self, system: &dyn System, editors: &[Editor], project: &Path) -> Option<Editor> {
        let unread = editors.iter().any(|e| e.project.as_os_str().is_empty());
        editor::of(editors, project, unread && system.locked(project)).cloned()
    }

    /// Whether Unity is opening `project` now: its editor is there without its editor window. A question of its to the person
    /// counts (Unity is not done with the project), and so does no window at all; "cannot tell" does not.
    pub fn opening(&self, system: &dyn System, project: &Path) -> bool {
        let editors = system.editors();
        self.editor_of(system, &editors, project).is_some_and(|e| matches!(system.look(e.pid, &editors).face, Some(Face::Splash | Face::NoWindow | Face::Asking)))
    }

    /// What the editor of each of `projects` is doing, at `now`. Called again and again (the panel's looks), it follows how long
    /// each editor has been silent.
    pub fn see_all(&self, system: &dyn System, editors: &[Editor], projects: &[PathBuf], now: Instant) -> Vec<(PathBuf, Verdict)> {
        #[cfg(target_os = "macos")]
        held(&self.started).retain(|pid, _| editors.iter().any(|e| e.pid == *pid));
        held(&self.silences).retain(|pid, _| editors.iter().any(|e| e.pid == *pid));
        projects.iter().map(|p| (p.clone(), self.see(system, editors, p, now))).collect()
    }

    /// What the editor of `project` is doing, at `now`.
    pub fn see(&self, system: &dyn System, editors: &[Editor], project: &Path, now: Instant) -> Verdict {
        let Some(e) = self.editor_of(system, editors, project) else { return Verdict::Closed };
        #[cfg(target_os = "macos")]
        if let Some(log) = self.package_manager_stall(system, &e, editors.len() == 1) {
            return Verdict::PackageManager { log };
        }
        let look = system.look(e.pid, editors);
        self.judge(system, e.pid, &look, now)
    }

    fn judge(&self, system: &dyn System, pid: u32, look: &Look, now: Instant) -> Verdict {
        let mut silences = held(&self.silences);
        match look.face {
            Some(Face::Splash) => {}
            Some(face @ (Face::Asking | Face::NoWindow)) => {
                silences.remove(&pid);
                return Verdict::Opening { pid, asking: face == Face::Asking };
            }
            _ => {
                silences.remove(&pid);
                return Verdict::Open { pid };
            }
        }
        let s = silences.entry(pid).or_insert_with(|| Silence { at: now, cpu: look.cpu_ms, io: look.io, log: look.log, since: None });
        let elapsed = now.saturating_duration_since(s.at);
        // Two looks a moment apart say nothing of a rate.
        if elapsed >= Duration::from_millis(500) {
            let seconds = elapsed.as_secs_f64();
            // What was not read is never silence (REVIEW-2 F01): no counter, no readable log.
            let cpu = matches!((s.cpu, look.cpu_ms), (Some(a), Some(b)) if (b.saturating_sub(a) as f64) <= QUIET_CPU * seconds * 1000.0);
            let io = matches!((s.io, look.io), (Some(a), Some(b)) if (b.saturating_sub(a) as f64) <= QUIET_IO_PER_SECOND * seconds);
            let log = !look.log_unreadable && s.log == look.log;
            if cpu && io && log {
                s.since.get_or_insert(s.at);
            } else {
                s.since = None;
            }
            (s.at, s.cpu, s.io, s.log) = (now, look.cpu_ms, look.io, look.log);
        }
        let limit = if look.log.is_some() { STUCK_AFTER } else { STUCK_AFTER_UNLOGGED };
        let silent = s.since.is_some_and(|since| now.saturating_duration_since(since) >= limit);
        drop(silences);
        // Only a process that can be told apart from a later one under its number is ever offered to be closed.
        match system.identity(pid).filter(|_| silent) {
            Some(who) => Verdict::Stuck { who, log: look.log_path.clone() },
            None => Verdict::Opening { pid, asking: false },
        }
    }

    /// Ends `who`, the editor of `project` that looked stuck, at the person's press, and waits (up to `wait`) for it to be gone.
    /// Checked again at `now`, nothing is ended unless it is still the very process seen (same number, start and command line),
    /// still that project's editor, still on its splash alone and still silent: an editor that showed a window, worked or logged
    /// since, or another process that took its number, is left alone and said so.
    pub fn end_stuck(&self, system: &dyn System, project: &Path, who: &Identity, now: Instant, wait: Duration, sleep: &dyn Fn(Duration)) -> anyhow::Result<()> {
        let editors = system.editors();
        anyhow::ensure!(
            self.editor_of(system, &editors, project).is_some_and(|e| e.pid == who.pid),
            "{}",
            tr!("Unity no longer has {path} open.", path = project.display())
        );
        anyhow::ensure!(system.identity(who.pid).as_ref() == Some(who), "{}", tr("Unity on this project was started again since: nothing was closed."));
        match self.see(system, &editors, project, now) {
            Verdict::Stuck { who: seen, .. } if seen == *who => {}
            _ => anyhow::bail!("{}", tr("Unity is working again or shows a window now: it was left open.")),
        }
        system.end_tree(who)?;
        held(&self.silences).remove(&who.pid);
        let began = Instant::now();
        while system.editors().iter().any(|e| e.pid == who.pid) {
            anyhow::ensure!(began.elapsed() < wait, "{}", tr("Unity is still closing. Try again in a moment."));
            sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    /// What `project` waits for now, if it waits (a change waiting for Unity first: that is what the person can act on).
    pub fn waiting(&self, project: &Path) -> Option<Waiting> {
        let waits = held(&self.waits);
        let list = waits.get(&key(project))?;
        list.iter().find(|e| e.what == Waiting::ForUnity).or(list.first()).map(|e| e.what)
    }

    /// Ends every wait of `project`: what waited is not done.
    pub fn cancel(&self, project: &Path) {
        for e in held(&self.waits).get(&key(project)).into_iter().flatten() {
            e.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn register(&self, project: &Path, what: Waiting, request: &Request) -> Registered<'_> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        held(&self.waits).entry(key(project)).or_default().push(Entry { id, what, cancel: request.cancel.clone() });
        Registered { openings: self, key: key(project), id }
    }

    /// Whether a wait is over: `Some(Err)` when cancelled or past the request's deadline (looked at before what is waited for: a
    /// waiter that wakes late does not go on), `Some(Ok)` when what it waits for is over.
    fn over(what: Waiting, request: &Request, busy: bool) -> Option<anyhow::Result<()>> {
        let late = match what {
            Waiting::ForUnity => tr("Unity is still opening this project: the packages were not changed. Try again once it is open."),
            Waiting::ForChange => tr("A package change of this project is still running: Unity was not opened. Try again once it ends."),
        };
        if request.cancelled() {
            Some(Err(anyhow::anyhow!("{}", cancelled(what))))
        } else if Instant::now() >= request.deadline {
            Some(Err(anyhow::anyhow!("{late}")))
        } else if !busy {
            Some(Ok(()))
        } else {
            None
        }
    }

    /// Waits, before a package change of `project`, while Unity is opening it; at once when it is not (but a request cancelled or
    /// out of time is refused).
    pub async fn clear_of_opening(&self, system: &dyn System, project: &Path, request: &Request) -> anyhow::Result<()> {
        self.clear_of_opening_every(system, project, request, EVERY).await
    }

    async fn clear_of_opening_every(&self, system: &dyn System, project: &Path, request: &Request, every: Duration) -> anyhow::Result<()> {
        if let Some(end) = Self::over(Waiting::ForUnity, request, self.opening(system, project)) {
            return end;
        }
        let _wait = self.register(project, Waiting::ForUnity, request);
        loop {
            tokio::time::sleep(every).await;
            if let Some(end) = Self::over(Waiting::ForUnity, request, self.opening(system, project)) {
                return end;
            }
        }
    }

    /// The gate of `project` for a package change ([`try_gate`]), waiting while another change or start of it holds it.
    pub async fn gate_for_change(&self, root: &Path, project: &Path, request: &Request) -> anyhow::Result<Gate> {
        let mut gate = try_gate(root, project)?;
        if let Some(end) = Self::over(Waiting::ForChange, request, gate.is_none()) {
            return end.map(|()| gate.take().expect("free"));
        }
        let _wait = self.register(project, Waiting::ForChange, request);
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let mut gate = try_gate(root, project)?;
            if let Some(end) = Self::over(Waiting::ForChange, request, gate.is_none()) {
                return end.map(|()| gate.take().expect("free"));
            }
        }
    }

    /// Waits, before Open in Unity starts it, while a package change of `project` holds its gate; at once when none does.
    pub fn wait_for_change(&self, root: &Path, project: &Path, request: &Request, every: Duration) -> anyhow::Result<()> {
        let busy = || try_gate(root, project).map(|g| g.is_none());
        if let Some(end) = Self::over(Waiting::ForChange, request, busy()?) {
            return end;
        }
        let _wait = self.register(project, Waiting::ForChange, request);
        loop {
            std::thread::sleep(every);
            if let Some(end) = Self::over(Waiting::ForChange, request, busy()?) {
                return end;
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod fake;
#[cfg(test)]
mod tests;
