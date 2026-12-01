//! Unity while it opens a project, and Unity stuck while opening one.
//!
//! **What happened** (the owner, 2026-12-01): Unity 2022.3 sat on its splash at "Compiling Scripts" for good, at 0 % CPU with no log
//! line, after this app replaced ten of the project's packages while that editor was loading their assemblies. So:
//!
//! - **One gate per project** ([`try_gate`], a lock file of this app's, shared by its window and its service): a package change
//!   ([`crate::vpm::change`], which every route takes: the panel, Update all, the bridge, the gallery's and My Avatar's) holds it
//!   from before it looks until it ends; Open in Unity holds it from before it repairs a change cut halfway until Unity started.
//!   Open pressed during a change waits for it ([`Openings::wait_for_change`]), then opens.
//! - **A change waits while Unity opens the project** ([`Openings::clear_of_opening`]): its editor there with no editor window
//!   yet. It runs by itself once the window is up or the editor gone, can be cancelled ([`Openings::cancel`]), and the panel says
//!   so ([`Openings::waiting`]). A change in a project whose editor is open goes on as before (as Creator Companion's).
//! - **Stuck** ([`Openings::see`]): still on its splash, and for [`STUCK_AFTER`] the editor and every process under it used no
//!   CPU to speak of, read or wrote next to nothing, and its log did not grow. A slow honest opening does one of these all the
//!   time: script compiling burns CPU in the compiler under the editor, an import burns it in the editor or its import workers and
//!   reads the assets, resolving packages writes the log and the package manager's files, and each step of an opening writes a log
//!   line. A window of its own other than the splash (Safe Mode's question, another version, a licence) is someone being asked,
//!   never stuck. Editor.log is the user's, not a project's: trusted only with one editor running, else the editor's own
//!   `-logFile`; without either the wait is [`STUCK_AFTER_UNLOGGED`].
//! - **Fixed** by ending that editor's process tree, by number ([`Openings::end_stuck`]): an editor that never showed its window
//!   has nothing unsaved. An editor this app started is closed and opened again by itself once per opening ([`Openings::after_launch`]),
//!   said in a notice; stuck again, it is left for the person, with its log.
//!
//! Only Windows tells the splash from the editor's window here. Elsewhere [`Face::Unknown`]: nothing waits and nothing is ever
//! called stuck, as before.
use crate::editor::{self, Editor};
use orbiters_i18n::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// How long an editor on its splash may stay silent (no CPU, no disk, no log line) before it is stuck, its log being its own.
pub const STUCK_AFTER: Duration = Duration::from_secs(90);
/// The same when no log can be read as its own (several editors share Editor.log): CPU and disk alone, so longer.
pub const STUCK_AFTER_UNLOGGED: Duration = Duration::from_secs(180);
/// CPU an editor tree may use and still be silent: 3 % of one core (a splash that only repaints).
const QUIET_CPU: f64 = 0.03;
/// Bytes per second it may read and write and still be silent (Unity Hub's pipe, a settings file).
const QUIET_IO_PER_SECOND: f64 = 64.0 * 1024.0;
/// How long a package change waits for Unity to finish opening, or Open for a change, before giving up.
pub const WAIT_LIMIT: Duration = Duration::from_secs(30 * 60);
/// How often a wait looks again.
const EVERY: Duration = Duration::from_millis(1000);

/// What an editor's windows show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    /// Its editor window is up: the project is open.
    Open,
    /// Its splash only, or no window yet: still opening.
    Splash,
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
    /// The log to show the person: its own `-logFile`, else Editor.log.
    pub log_path: Option<PathBuf>,
}

/// What this app reads of the computer, and the one thing it does to it: a test has its own.
pub trait System: Send + Sync {
    /// The Unity editors open ([`editor::running`]).
    fn editors(&self) -> Vec<Editor>;
    /// Whether the project's lock file is held ([`crate::unity_open`]).
    fn locked(&self, project: &Path) -> bool;
    /// A look at the editor `pid`; `editors`, all those open now.
    fn look(&self, pid: u32, editors: &[Editor]) -> Look;
    /// Ends the process `pid` and every process under it, by number ([`editor::end_tree`]).
    fn end_tree(&self, pid: u32) -> anyhow::Result<()>;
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
        if face == Face::Open || face == Face::Unknown {
            return Look { face: Some(face), ..Look::default() };
        }
        let Some((cpu, io, args)) = editor::work_of(pid) else { return Look { face: Some(face), ..Look::default() } };
        let size = |p: &Path| std::fs::metadata(p).ok().map(|m| m.len());
        let (log, log_path) = match editor::own_log(&args) {
            Some(own) => (size(&own).or(Some(0)), Some(own)),
            // Editor.log is the last started editor's: its own only while it is the one editor here.
            None => {
                let shared = crate::editor_log();
                ((editors.len() == 1).then(|| shared.as_deref().and_then(size).unwrap_or(0)), shared)
            }
        };
        Look { face: Some(face), cpu_ms: Some(cpu), io: Some(io), log, log_path }
    }
    fn end_tree(&self, pid: u32) -> anyhow::Result<()> {
        editor::end_tree(pid)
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
    /// Still on its splash, silent for [`STUCK_AFTER`]. `again`: it is the second start of an opening, after the first was
    /// closed for the same reason. `log`: Unity's log.
    Stuck { pid: u32, again: bool, log: Option<PathBuf> },
}

/// What one wait is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// A package change, for Unity to finish opening the project.
    ForUnity,
    /// Open in Unity, for a package change to end.
    ForChange,
}

/// Something done by itself, to be said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub project: PathBuf,
    pub words: String,
}

/// What follows a look at an editor this app started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next {
    /// Look again later.
    Watch,
    /// Nothing more to do for it.
    Done,
    /// It was stuck and is closed: open the project again.
    Reopen,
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

/// An opening this app started: the editor, and how many starts it took.
#[derive(Clone, Copy, Debug)]
struct Launch {
    pid: u32,
    tries: u8,
    /// Closed because stuck: the next start of the project is its next try.
    again: bool,
}

/// What this process knows of openings: one for the app ([`here`]), one of its own for each test.
#[derive(Default)]
pub struct Openings {
    silences: Mutex<HashMap<u32, Silence>>,
    launches: Mutex<HashMap<String, Launch>>,
    waits: Mutex<HashMap<String, (Waiting, Arc<AtomicBool>)>>,
    notices: Mutex<Vec<Notice>>,
}

/// The app's.
pub fn here() -> &'static Openings {
    static HERE: OnceLock<Openings> = OnceLock::new();
    HERE.get_or_init(Openings::default)
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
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
    cancel: Arc<AtomicBool>,
}

impl Drop for Registered<'_> {
    fn drop(&mut self) {
        let mut waits = held(&self.openings.waits);
        if waits.get(&self.key).is_some_and(|(_, c)| Arc::ptr_eq(c, &self.cancel)) {
            waits.remove(&self.key);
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
    /// counts (Unity is not done with the project); "cannot tell" does not.
    pub fn opening(&self, system: &dyn System, project: &Path) -> bool {
        let editors = system.editors();
        self.editor_of(system, &editors, project).is_some_and(|e| matches!(system.look(e.pid, &editors).face, Some(Face::Splash | Face::Asking)))
    }

    /// What the editor of each of `projects` is doing, at `now`. Called again and again (the panel's looks, an opening's watch),
    /// it follows how long each editor has been silent.
    pub fn see_all(&self, system: &dyn System, editors: &[Editor], projects: &[PathBuf], now: Instant) -> Vec<(PathBuf, Verdict)> {
        held(&self.silences).retain(|pid, _| editors.iter().any(|e| e.pid == *pid));
        projects.iter().map(|p| (p.clone(), self.see(system, editors, p, now))).collect()
    }

    /// What the editor of `project` is doing, at `now`.
    pub fn see(&self, system: &dyn System, editors: &[Editor], project: &Path, now: Instant) -> Verdict {
        let Some(e) = self.editor_of(system, editors, project) else { return Verdict::Closed };
        let look = system.look(e.pid, editors);
        self.judge(project, e.pid, &look, now)
    }

    fn judge(&self, project: &Path, pid: u32, look: &Look, now: Instant) -> Verdict {
        let mut silences = held(&self.silences);
        match look.face {
            Some(Face::Splash) => {}
            Some(Face::Asking) => {
                silences.remove(&pid);
                return Verdict::Opening { pid, asking: true };
            }
            _ => {
                silences.remove(&pid);
                return Verdict::Open { pid };
            }
        }
        let s = silences.entry(pid).or_insert_with(|| Silence { at: now, cpu: look.cpu_ms, io: look.io, log: look.log, since: None });
        let elapsed = now.saturating_duration_since(s.at);
        // Two looks a moment apart (the panel's and an opening's watch) say nothing of a rate.
        if elapsed >= Duration::from_millis(500) {
            let seconds = elapsed.as_secs_f64();
            let cpu = match (s.cpu, look.cpu_ms) {
                (Some(a), Some(b)) => (b.saturating_sub(a) as f64) <= QUIET_CPU * seconds * 1000.0,
                // Not read: never silent, so never stuck.
                _ => false,
            };
            let io = match (s.io, look.io) {
                (Some(a), Some(b)) => (b.saturating_sub(a) as f64) <= QUIET_IO_PER_SECOND * seconds,
                _ => true,
            };
            let log = s.log == look.log;
            if cpu && io && log {
                s.since.get_or_insert(s.at);
            } else {
                s.since = None;
            }
            (s.at, s.cpu, s.io, s.log) = (now, look.cpu_ms, look.io, look.log);
        }
        let limit = if look.log.is_some() { STUCK_AFTER } else { STUCK_AFTER_UNLOGGED };
        if s.since.is_some_and(|since| now.saturating_duration_since(since) >= limit) {
            let again = held(&self.launches).get(&key(project)).is_some_and(|l| l.pid == pid && l.tries >= 2);
            Verdict::Stuck { pid, again, log: look.log_path.clone() }
        } else {
            Verdict::Opening { pid, asking: false }
        }
    }

    /// This app started `pid` on `project`: its first try, or the next one after a stuck start was closed.
    pub fn launched(&self, project: &Path, pid: u32) {
        let mut launches = held(&self.launches);
        let tries = launches.get(&key(project)).filter(|l| l.again).map_or(1, |l| l.tries.saturating_add(1));
        launches.insert(key(project), Launch { pid, tries, again: false });
    }

    /// Ends the editor `pid` of `project`, stuck while opening, and waits (up to `wait`) for it to be gone. Refused when it is
    /// no longer that project's editor or shows its editor window now: only an editor with nothing unsaved is ended so.
    pub fn end_stuck(&self, system: &dyn System, project: &Path, pid: u32, wait: Duration, sleep: &dyn Fn(Duration)) -> anyhow::Result<()> {
        let editors = system.editors();
        let e = self.editor_of(system, &editors, project).filter(|e| e.pid == pid).ok_or_else(|| anyhow::anyhow!("{}", tr!("Unity no longer has {path} open.", path = project.display())))?;
        anyhow::ensure!(
            matches!(system.look(e.pid, &editors).face, Some(Face::Splash)),
            "{}",
            tr("Unity is not stuck any more: it was left open.")
        );
        // The next start of the project is the next try of this opening.
        {
            let mut launches = held(&self.launches);
            let launch = launches.entry(key(project)).or_insert(Launch { pid, tries: 1, again: false });
            launch.tries = launch.tries.max(1);
            launch.again = true;
        }
        system.end_tree(pid)?;
        held(&self.silences).remove(&pid);
        let began = Instant::now();
        while system.editors().iter().any(|e| e.pid == pid) {
            anyhow::ensure!(began.elapsed() < wait, "{}", tr("Unity is still closing. Try again in a moment."));
            sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    /// A look at the editor `pid` this app started on `project`, at `now`: stuck on the first start of an opening, it is closed
    /// (the caller opens the project again, [`Next::Reopen`]) and said once ([`Openings::notices`]); stuck on a later one, it is
    /// left for the person.
    pub fn after_launch(&self, system: &dyn System, project: &Path, name: &str, pid: u32, now: Instant) -> Next {
        let ours = held(&self.launches).get(&key(project)).filter(|l| l.pid == pid).copied();
        let Some(launch) = ours else { return Next::Done };
        let editors = system.editors();
        match self.see(system, &editors, project, now) {
            Verdict::Opening { pid: p, .. } if p == pid => Next::Watch,
            Verdict::Stuck { pid: p, .. } if p == pid && launch.tries < 2 => match self.end_stuck(system, project, pid, Duration::from_secs(30), &std::thread::sleep) {
                Ok(()) => {
                    held(&self.notices).push(Notice {
                        project: project.to_path_buf(),
                        words: tr!("Unity stopped responding while opening {name}. Orbiters closed it and is opening the project again.", name = name),
                    });
                    Next::Reopen
                }
                Err(e) => {
                    eprintln!("closing the stuck editor of {} did not work: {e:#}", project.display());
                    Next::Done
                }
            },
            _ => Next::Done,
        }
    }

    /// What was done by itself since the last call.
    pub fn notices(&self) -> Vec<Notice> {
        std::mem::take(&mut *held(&self.notices))
    }

    /// What `project` waits for now, if it waits.
    pub fn waiting(&self, project: &Path) -> Option<Waiting> {
        held(&self.waits).get(&key(project)).map(|(w, _)| *w)
    }

    /// Ends the wait of `project`: what waited is not done.
    pub fn cancel(&self, project: &Path) {
        if let Some((_, cancel)) = held(&self.waits).get(&key(project)) {
            cancel.store(true, Ordering::Relaxed);
        }
    }

    fn register(&self, project: &Path, what: Waiting) -> Registered<'_> {
        let cancel = Arc::new(AtomicBool::new(false));
        held(&self.waits).insert(key(project), (what, cancel.clone()));
        Registered { openings: self, key: key(project), cancel }
    }

    /// Whether a wait is over: `Some(Ok)` when what it waits for is, `Some(Err)` when cancelled or too long.
    fn over(what: Waiting, wait: &Registered, began: Instant, limit: Duration, busy: bool) -> Option<anyhow::Result<()>> {
        let (cancelled, late) = match what {
            Waiting::ForUnity => (tr("Cancelled: the packages were not changed."), tr("Unity is still opening this project: the packages were not changed. Try again once it is open.")),
            Waiting::ForChange => (tr("Cancelled: Unity was not opened."), tr("A package change of this project is still running: Unity was not opened. Try again once it ends.")),
        };
        if wait.cancel.load(Ordering::Relaxed) {
            Some(Err(anyhow::anyhow!("{cancelled}")))
        } else if !busy {
            Some(Ok(()))
        } else if began.elapsed() >= limit {
            Some(Err(anyhow::anyhow!("{late}")))
        } else {
            None
        }
    }

    /// Waits, before a package change of `project`, while Unity is opening it; at once when it is not. Cancellable from the
    /// panel; given up after `limit`.
    pub async fn clear_of_opening(&self, system: &dyn System, project: &Path, limit: Duration) -> anyhow::Result<()> {
        if !self.opening(system, project) {
            return Ok(());
        }
        let wait = self.register(project, Waiting::ForUnity);
        let began = Instant::now();
        loop {
            tokio::time::sleep(EVERY).await;
            if let Some(end) = Self::over(Waiting::ForUnity, &wait, began, limit, self.opening(system, project)) {
                return end;
            }
        }
    }

    /// The gate of `project` for a package change ([`try_gate`]), waiting while another change of it holds it.
    pub async fn gate_for_change(&self, root: &Path, project: &Path, limit: Duration) -> anyhow::Result<Gate> {
        if let Some(gate) = try_gate(root, project)? {
            return Ok(gate);
        }
        let wait = self.register(project, Waiting::ForChange);
        let began = Instant::now();
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let gate = try_gate(root, project)?;
            if let Some(end) = Self::over(Waiting::ForChange, &wait, began, limit, gate.is_none()) {
                return end.map(|()| gate.expect("free"));
            }
        }
    }

    /// Waits, before Open in Unity starts it, while a package change of `project` holds its gate; at once when none does.
    pub fn wait_for_change(&self, root: &Path, project: &Path, limit: Duration, every: Duration) -> anyhow::Result<()> {
        let free = || try_gate(root, project).map(|g| g.is_some());
        if free()? {
            return Ok(());
        }
        let wait = self.register(project, Waiting::ForChange);
        let began = Instant::now();
        loop {
            std::thread::sleep(every);
            if let Some(end) = Self::over(Waiting::ForChange, &wait, began, limit, !free()?) {
                return end;
            }
        }
    }
}

/// Watches the editor `pid` this app just started on `project` until it is open or gone, on a thread of its own. Stuck on the
/// first try, it is closed and `reopen` called (which starts the next watch).
pub(crate) fn watch_launch(project: PathBuf, name: String, pid: u32, reopen: impl FnOnce() + Send + 'static) {
    here().launched(&project, pid);
    let said = project.display().to_string();
    let spawned = std::thread::Builder::new().name("unity-opening".into()).spawn(move || {
        let began = Instant::now();
        // An opening longer than this is not watched further: the panel still shows a stuck editor.
        while began.elapsed() < WAIT_LIMIT {
            std::thread::sleep(Duration::from_secs(2));
            match here().after_launch(&Here, &project, &name, pid, Instant::now()) {
                Next::Watch => continue,
                Next::Done => return,
                Next::Reopen => return reopen(),
            }
        }
    });
    if let Err(e) = spawned {
        eprintln!("the opening of {said} is not watched: {e}");
    }
}

#[cfg(test)]
mod tests;
