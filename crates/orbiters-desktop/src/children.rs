//! The programs of the app this process starts, and how Quit ends every one of them (batch 1129, stream A: "Quit N4N0 does
//! not close everything: two processes remain, and stopping one makes the other start it again").
//!
//! Every program of the app the service starts goes through [`start`]: the window, the SteamVR overlay, the panels around
//! VRChat's menus, the capture, call, voice and reconstruction workers, an upload's preparation, the bridge's input guard, a
//! picture of VRChat's window, the face finder. [`start`] keeps a handle of each. Two things follow:
//! - once Quit began ([`begin_quit`]) [`start`] starts nothing more: no keeper, sibling, worker's end or timer brings a
//!   process of ours back while the app goes, whatever it was waiting for when Quit came;
//! - Quit ends what is still running after its moment to leave ([`end_all`]): by the handle kept at its start, which names
//!   that very process and no other that may have its number since (never a process found by its name or its number).
//!
//! What a program of ours starts in turn (a browser, Unity, VRChat itself) is not ours to end: it is never in this list.

use crate::quit_times::Left;
use crate::state::BlockedPart;
use orbiters_core::app_log::Word;
use orbiters_core::locks::*;
use std::process::{Child, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// A program Windows refused to start ([`blocked_by_windows`]) is not asked of Windows again
/// before this: what asks it meanwhile gets the same refusal at once (no start tried at every tick, production 12-14).
pub const BLOCKED_AGAIN_AFTER: Duration = Duration::from_secs(10 * 60);

/// Windows' creation flags for a worker program of the app that is a console program (`orbiters-capture`, `-call`, `-voice`,
/// `-reconstruct`), talking over its piped standard input and output: DETACHED_PROCESS, no console at all. With
/// CREATE_NO_WINDOW, as before, Windows still gave each a hidden console host (`conhost.exe`), one more process of the app
/// while it runs: the capture worker's, there from the app's start to its end, was 5 MB of private memory and 12 MB of
/// working set with the window closed (measured, batch 1129 A). Such a worker starts no program of its own.
#[cfg_attr(not(windows), allow(dead_code))]
pub const CONSOLE_WORKER: u32 = 0x0000_0008;

/// How a process is tied to the service besides this list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tie {
    /// In the service's job ([`crate::worker::keep_with_service`]): Windows ends it with the service, even when the service is
    /// killed or crashes.
    Job,
    /// Deliberately outside it: it outlives a crash of the service on purpose and leaves when its standard input closes (the
    /// capture worker saves the session it records; the input guard lets go of what the bridge held down). Quit still ends
    /// it once its moment to leave is over.
    Own,
}

struct Known {
    pid: u32,
    what: &'static str,
    #[cfg(windows)]
    handle: std::os::windows::io::OwnedHandle,
}

#[derive(Default)]
struct Members {
    quitting: bool,
    /// How many are being started now.
    starting: usize,
    known: Vec<Known>,
    /// The parts Windows refused to start, with that refusal's code and when it came; a part that starts after all leaves.
    blocked: Vec<(BlockedPart, i32, Instant)>,
}

/// A list of programs and its Quit: the app's own ([`start`], [`end_all`]…), or a test's.
pub struct Family(Mutex<Members>, AtomicU64);

static APP: Family = Family::new();

/// Starts `cmd`, a program of the app, as `what` (its role, for the log): refused once Quit began.
pub fn start(cmd: &mut Command, what: &'static str, tie: Tie) -> std::io::Result<Child> {
    APP.start(cmd, what, tie)
}

/// [`start`] for what is of no use later: its program is asked of Windows again for `within` at most while somebody has its file.
pub fn start_within(cmd: &mut Command, what: &'static str, tie: Tie, within: Duration) -> std::io::Result<Child> {
    APP.start_within(cmd, what, tie, within)
}

/// The programs of the app this process started that still run, by their process number and role (the N4N0 page's
/// footprint names Orbiters' processes by them).
pub fn running() -> Vec<(u32, &'static str)> {
    let mut all = APP.running();
    all.extend(COUNTED.running());
    all
}

/// Programs of the app started elsewhere than [`start`]: the bridge add-on, which `addon::run` starts suspended and puts in
/// the service's job itself. Counted by [`running`] for the footprint (batch 1208, verification L3: N4N0's total left it out),
/// never ended from here (their owner ends them).
static COUNTED: Family = Family::new();

/// Counts `child` as one of the app's programs, as `what` ([`running`]), while it runs.
pub fn count(child: &Child, what: &'static str) {
    let mut family = COUNTED.0.locked();
    family.known.retain(Known::alive);
    match Known::of(child, what) {
        Ok(known) => family.known.push(known),
        Err(e) => log_warn!("{what} (process {}) is not counted in the footprint: {e}", child.id(), what = Word(what), e = e), // i18n: not shown (a log's line)
    }
}

/// The parts of the app Windows refused to start and that have not started since, in the order found.
pub fn blocked() -> Vec<BlockedPart> {
    APP.blocked()
}

/// A number that changes each time [`blocked`] does: the service looks at it every second.
pub fn blocked_revision() -> u64 {
    APP.1.load(Ordering::Acquire)
}

/// From now on nothing of the app is started ([`start`] refuses). Whether it was already so.
pub fn begin_quit() -> bool {
    APP.begin_quit()
}

/// Whether nothing of the app is started any more ([`begin_quit`]): a start refused for that is no failure (production
/// 58775: "capture worker: could not start (Other)", the refusal's own error, as the app quit).
pub fn quitting() -> bool {
    APP.quitting()
}

/// Gives every program of the app still running until `grace` to leave by itself, then ends each that has not, by its own
/// handle. Returns those it had to end.
pub fn end_all(grace: Duration) -> Vec<(u32, &'static str)> {
    APP.end_all(grace)
}

/// Ends the program `pid` this process started, by its own handle, and waits a moment for it to be gone. Whether it was one of them.
pub fn end(pid: u32) -> bool {
    APP.end(pid)
}

/// With what `child` ended, as soon as nothing of its own code runs any more ([`over`]); the inner one: none, where it was ended by a signal.
pub fn ended(child: &mut Child) -> Option<Option<i32>> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        if let Some(code) = exit_code_of(child.as_raw_handle()) {
            return Some(Some(code));
        }
    }
    child.try_wait().ok().flatten().map(|s| s.code())
}

/// The same of the program `pid`, if this process started it; none while it runs, and of any other. Its links say nothing of that: Windows
/// closes them only once it is gone (60607: a window that had closed was asked for an answer for 20 s).
pub fn ended_with(pid: u32) -> Option<i32> {
    APP.ended_with(pid)
}

/// Whether nothing of `child`'s own code runs any more. Windows can take seconds more to let go of what it held (a graphics driver's: 2 to 4 s,
/// production 59394 and 59822): nobody waits for that.
pub fn over(child: &mut Child) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        exit_code_of(child.as_raw_handle()).is_some() || !matches!(child.try_wait(), Ok(None))
    }
    #[cfg(not(windows))]
    !matches!(child.try_wait(), Ok(None))
}

/// The exit code of the program behind `handle`, once it is set.
#[cfg(windows)]
pub(crate) fn exit_code_of(handle: std::os::windows::io::RawHandle) -> Option<i32> {
    use windows::Win32::Foundation::{HANDLE, STILL_ACTIVE};
    use windows::Win32::System::Threading::GetExitCodeProcess;
    let mut code = 0;
    // SAFETY: a handle its owner keeps open during this call, and a number of this frame.
    unsafe { GetExitCodeProcess(HANDLE(handle), &mut code) }.is_ok().then_some(code).filter(|c| *c != STILL_ACTIVE.0 as u32).map(|c| c as i32)
}

/// Follows each program of the app that runs now until Quit's end: when it ended and when it was gone, for the log
/// ([`crate::quit_times`]). A thread of its own, only while the app quits.
pub fn follow() -> Following {
    APP.follow()
}

/// [`follow`]'s thread.
pub struct Following(std::sync::Arc<std::sync::atomic::AtomicBool>, Option<std::thread::JoinHandle<Vec<Left>>>);

impl Following {
    /// What it saw until now.
    pub fn seen(self) -> Vec<Left> {
        self.0.store(true, Ordering::Release);
        self.1.and_then(|thread| thread.join().ok()).unwrap_or_default()
    }
}

impl Family {
    pub fn follow(&self) -> Following {
        let begun = Instant::now();
        let known: Vec<Known> = self.0.locked().known.iter().filter_map(Known::again).collect();
        let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let told = over.clone();
        let thread = std::thread::Builder::new().name("quit-follows".into()).spawn(move || {
            let mut left: Vec<Left> = known.iter().map(|k| Left { what: k.what, ended: None, held: None, gone: None }).collect();
            loop {
                let last = told.load(Ordering::Acquire);
                for (k, l) in known.iter().zip(&mut left).filter(|(_, l)| l.gone.is_none()) {
                    if l.ended.is_none() && k.ending() {
                        l.ended = Some(begun.elapsed());
                        l.held = k.exit_code().and_then(crate::ipc::held_at);
                    }
                    if !k.still_there() {
                        l.gone = Some(begun.elapsed());
                    }
                }
                if last || left.iter().all(|l| l.gone.is_some()) {
                    return left;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        Following(over, thread.ok())
    }

    pub const fn new() -> Self {
        Self(Mutex::new(Members { quitting: false, starting: 0, known: Vec::new(), blocked: Vec::new() }), AtomicU64::new(0))
    }

    pub fn start(&self, cmd: &mut Command, what: &'static str, tie: Tie) -> std::io::Result<Child> {
        self.start_within(cmd, what, tie, if cfg!(windows) { orbiters_update::starts::FREE_WITHIN } else { Duration::ZERO })
    }

    /// [`Family::start`], its program asked of Windows again for `within` at most while somebody has its file ([`orbiters_update::starts`]).
    fn start_within(&self, cmd: &mut Command, what: &'static str, tie: Tie, within: Duration) -> std::io::Result<Child> {
        let mut family = self.0.locked();
        if family.quitting {
            return Err(std::io::Error::other(format!("{what} was not started: the app is quitting"))); // i18n: not shown (a log's line)
        }
        family.known.retain(Known::alive);
        let part = BlockedPart::of_program(cmd.get_program());
        // Refused by Windows a moment ago: the same answer, without asking again.
        if let Some((_, code, _)) = family.blocked.iter().find(|(p, _, at)| Some(*p) == part && at.elapsed() < BLOCKED_AGAIN_AFTER) {
            return Err(std::io::Error::from_raw_os_error(*code));
        }
        // Not held while it starts: an antivirus that looks at the program keeps Windows at it for as long as it likes, and whoever asked for
        // the others would wait behind it (batch 1323). Quit either sees this one in the list, or this one sees Quit.
        family.starting += 1;
        drop(family);
        let (started, refused) = orbiters_update::starts::when_free(within, || !self.quitting(), || cmd.spawn());
        if !refused.is_zero() {
            let how = Word(if started.is_ok() { "was started once its file was free" } else { "was not started" }); // i18n: not shown (the log)
            log_info!("{what}: Windows refused its program for {ms} ms, it {how}", what = Word(what), ms = refused.as_millis() as u64, how = how); // i18n: not shown (the log)
        }
        family = self.0.locked();
        family.starting -= 1;
        if family.quitting {
            drop(family);
            if let Ok(mut child) = started {
                let _ = child.kill();
            }
            return Err(std::io::Error::other(format!("{what} was not started: the app is quitting"))); // i18n: not shown (a log's line)
        }
        let child = match started {
            Ok(child) => child,
            Err(e) => {
                if let Some(part) = part {
                    self.refused(&mut family, part, &e);
                }
                return Err(e);
            }
        };
        if let Some(part) = part {
            let before = family.blocked.len();
            family.blocked.retain(|(p, ..)| *p != part);
            if family.blocked.len() != before {
                self.1.fetch_add(1, Ordering::AcqRel);
                log_info!("{what}: started after all, Windows no longer blocks it", what = Word(what)); // i18n: not shown (a log's line)
            }
        }
        if tie == Tie::Job {
            crate::worker::keep_with_service(&child);
        }
        if crate::last_ends::is_followed(what) {
            crate::last_ends::follow(&child, what);
        }
        match Known::of(&child, what) {
            Ok(known) => family.known.push(known),
            // Its job still ends it with the service; an own one leaves when its input closes.
            Err(e) => log_warn!("{what} (process {}) is not in the app's list: {e}", child.id(), what = Word(what), e = e), // i18n: not shown (a log's line)
        }
        Ok(child)
    }

    /// `part` could not start with `e`: one Windows blocked is noted (for [`BLOCKED_AGAIN_AFTER`], and for the person until it
    /// starts), and said in the log once a run: the one report of it, whatever starts it again later.
    fn refused(&self, family: &mut Members, part: BlockedPart, e: &std::io::Error) {
        if !blocked_by_windows(e) {
            return;
        }
        let code = e.raw_os_error().unwrap_or_default();
        match family.blocked.iter_mut().find(|(p, ..)| *p == part) {
            Some(noted) => noted.2 = Instant::now(),
            None => {
                family.blocked.push((part, code, Instant::now()));
                self.1.fetch_add(1, Ordering::AcqRel);
                static SAID: Mutex<Vec<BlockedPart>> = Mutex::new(Vec::new());
                let mut said = SAID.locked();
                if !said.contains(&part) {
                    said.push(part);
                    log_warn!("Windows blocked {program}: {e}; what needs it is off until it starts", program = Word(part.file()), e = e); // i18n: not shown (a log's line)
                }
            }
        }
    }

    /// The parts Windows refused to start, in the order found.
    pub fn blocked(&self) -> Vec<BlockedPart> {
        self.0.locked().blocked.iter().map(|(p, ..)| *p).collect()
    }

    pub fn begin_quit(&self) -> bool {
        std::mem::replace(&mut self.0.locked().quitting, true)
    }

    pub fn quitting(&self) -> bool {
        self.0.locked().quitting
    }

    /// The programs still running, by their process number and role.
    pub fn running(&self) -> Vec<(u32, &'static str)> {
        let mut family = self.0.locked();
        family.known.retain(Known::alive);
        family.known.iter().map(|k| (k.pid, k.what)).collect()
    }

    pub fn ended_with(&self, pid: u32) -> Option<i32> {
        self.0.locked().known.iter().find(|k| k.pid == pid).and_then(Known::exit_code)
    }

    pub fn end(&self, pid: u32) -> bool {
        // (out of the list first: nobody waits behind the end of it)
        let known = {
            let mut family = self.0.locked();
            let Some(i) = family.known.iter().position(|k| k.pid == pid) else { return false };
            family.known.swap_remove(i)
        };
        if let Ending::Refused(e) = known.finish() {
            log_info!("{what} (process {pid}) could not be ended yet: {e}", what = Word(known.what), pid = pid, e = e); // i18n: not shown (a log's line)
        }
        wait_for_exit(std::slice::from_ref(&known), Duration::from_secs(2));
        if known.still_there() {
            // Windows lets go of it when its driver does: Quit still sees it.
            self.0.locked().known.push(known);
        }
        true
    }

    pub fn end_all(&self, grace: Duration) -> Vec<(u32, &'static str)> {
        let until = Instant::now() + grace;
        // (one that is being started now is not in the list yet: a start takes a moment, and one that is held is not waited for)
        let begun = Instant::now();
        while self.0.locked().starting > 0 && begun.elapsed() < grace.min(STARTS_IN) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let mut known = std::mem::take(&mut self.0.locked().known);
        loop {
            // (what has ended is Windows' to clear away: a quit does not wait for that, and what comes after it looks for itself)
            known.retain(|k| k.alive() && !k.ending());
            if known.is_empty() || Instant::now() >= until {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let mut ended = Vec::new();
        let mut refused = Vec::new();
        for k in &known {
            match k.finish() {
                Ending::Ended => ended.push((k.pid, k.what)),
                Ending::Gone => {}
                Ending::Refused(e) => refused.push((k, e)),
            }
        }
        // What was ended is waited for a moment, so that it is gone when this returns.
        wait_for_exit(&known, Duration::from_secs(2));
        // Windows refuses to end a program that is leaving already (0x80070005): it has a while longer to be gone.
        until_gone(|| refused.iter().any(|(k, _)| k.still_there()), LEAVING_LONGER);
        for (k, e) in refused {
            if k.still_there() {
                log_warn!("{what} (process {}) still running after the final quit wait: {e}; its exit code is set: {ending}", k.pid, what = Word(k.what), e = e, ending = k.ending()); // i18n: not shown (a log's line)
            } else {
                log_info!("{what} left during the final quit wait", what = Word(k.what));
            }
        }
        ended
    }
}

/// What Windows takes to start a program that nobody holds, many times over.
const STARTS_IN: Duration = Duration::from_secs(1);

/// What a program Windows would not end, as it was leaving, still gets after the others are gone.
const LEAVING_LONGER: Duration = Duration::from_secs(4);

fn wait_for_exit(known: &[Known], wait: Duration) {
    until_gone(|| known.iter().any(Known::still_there), wait);
}

fn until_gone(there: impl Fn() -> bool, wait: Duration) {
    let until = Instant::now() + wait;
    while Instant::now() < until && there() {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// What ending a program came to.
#[derive(Debug)]
enum Ending {
    Ended,
    /// It left by itself between the look and the end.
    Gone,
    Refused(std::io::Error),
}

impl Known {
    /// Ends it. Windows refuses to end a process that is already exiting (0x80070005, production 513: "could not be ended:
    /// Other: 0x80070005" at the quits of one computer): one that left between the look and the end is [`Ending::Gone`].
    fn finish(&self) -> Ending {
        match self.end() {
            Ok(()) => Ending::Ended,
            Err(_) if !self.alive() => Ending::Gone,
            Err(e) => Ending::Refused(e),
        }
    }

    /// Not yet gone, after it was ended.
    fn still_there(&self) -> bool {
        #[cfg(unix)]
        return self.alive() || !self.exited();
        #[cfg(not(unix))]
        return self.alive();
    }
}

#[cfg(windows)]
impl Known {
    fn of(child: &Child, what: &'static str) -> std::io::Result<Self> {
        use std::os::windows::io::AsHandle;
        Ok(Self { pid: child.id(), what, handle: child.as_handle().try_clone_to_owned()? })
    }

    /// The same program, by a handle of its own.
    fn again(&self) -> Option<Self> {
        Some(Self { pid: self.pid, what: self.what, handle: self.handle.try_clone().ok()? })
    }

    /// Its exit code is set: none of its own code runs any more, though Windows may still be busy letting go of it.
    fn ending(&self) -> bool {
        self.exit_code().is_some()
    }

    fn exit_code(&self) -> Option<i32> {
        use std::os::windows::io::AsRawHandle;
        exit_code_of(self.handle.as_raw_handle())
    }

    fn alive(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
        use windows::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: a handle this list owns.
        unsafe { WaitForSingleObject(HANDLE(self.handle.as_raw_handle()), 0) == WAIT_TIMEOUT }
    }

    fn end(&self) -> std::io::Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::Threading::TerminateProcess;
        // SAFETY: a handle this list owns, of the very process it started.
        unsafe { TerminateProcess(HANDLE(self.handle.as_raw_handle()), 1) }.map_err(std::io::Error::other)
    }
}

/// A Mac (and Linux): by its number, and only while that number is still a child of this process that has not ended (a
/// number taken again by another program has another parent).
#[cfg(unix)]
impl Known {
    fn of(child: &Child, what: &'static str) -> std::io::Result<Self> {
        Ok(Self { pid: child.id(), what })
    }

    fn again(&self) -> Option<Self> {
        Some(Self { pid: self.pid, what: self.what })
    }

    /// Only Windows tells a program's end from the time it is gone.
    fn ending(&self) -> bool {
        false
    }

    fn exit_code(&self) -> Option<i32> {
        None
    }

    fn ours(&self) -> Option<sysinfo::System> {
        let mut system = sysinfo::System::new();
        let pid = sysinfo::Pid::from_u32(self.pid);
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::Some(&[pid]), true, sysinfo::ProcessRefreshKind::nothing());
        let process = system.process(pid)?;
        let mine = process.parent() == Some(sysinfo::Pid::from_u32(std::process::id())) && process.status() != sysinfo::ProcessStatus::Zombie;
        mine.then_some(system)
    }

    fn alive(&self) -> bool {
        self.ours().is_some()
    }

    /// Ended for good: it is a child of this process and has exited (not reaped here, so that its owner's `wait` still has it).
    /// sysinfo stops listing a killed process before the kernel is done with it; this asks the kernel itself.
    fn exited(&self) -> bool {
        // SAFETY: a zeroed siginfo is a valid out-value; WNOWAIT leaves the child to be waited for by its owner.
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let said = unsafe { libc::waitid(libc::P_PID, self.pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) };
        // (not a child any more, or already waited for: nothing of it is left)
        #[cfg(target_os = "linux")]
        // SAFETY: filled by the call above when it said something.
        let pid = unsafe { info.si_pid() };
        #[cfg(not(target_os = "linux"))]
        let pid = info.si_pid;
        said != 0 || pid != 0
    }

    fn end(&self) -> std::io::Result<()> {
        let Some(system) = self.ours() else { return Ok(()) };
        let ended = system.process(sysinfo::Pid::from_u32(self.pid)).is_some_and(|p| p.kill());
        if ended { Ok(()) } else { Err(std::io::Error::other("the system refused")) } // i18n: not shown (a log's line)
    }
}

/// The folder a whole sandboxed service runs in (`--hidden --sandbox <folder>`, and `--show`/`--quit --sandbox <folder>` for
/// it, set by `harness::prepare`): a test's or a measurement's own app, with its own single instance, beside the person's
/// (`service::run` says what it leaves out).
static SANDBOXED: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// [`SANDBOXED`], in a service started so (and in `--show`/`--quit` for it).
pub fn sandboxed_service() -> Option<&'static std::path::Path> {
    SANDBOXED.get().map(std::path::PathBuf::as_path)
}

/// `harness::prepare` names the sandbox of a whole service, once.
pub fn set_sandboxed_service(root: std::path::PathBuf) -> anyhow::Result<()> {
    SANDBOXED.set(root).map_err(|_| anyhow::anyhow!("the sandbox was given already")) // i18n: not shown (a developer's command line)
}

/// Neither VRChat nor SteamVR runs here: what `--idle-service` and a sandboxed service ask before they start.
pub fn require_idle_host() -> anyhow::Result<()> {
    #[cfg(windows)]
    let processes = orbiters_booster::programs::scan().into_iter().map(|p| p.name);
    #[cfg(target_os = "linux")]
    let processes = orbiters_core::processes::all().into_iter().map(|p| p.name);
    // A Mac: every process's name (VRChat under the engine is `VRChat.exe` there too).
    #[cfg(target_os = "macos")]
    let processes = {
        let mut system = sysinfo::System::new();
        system.refresh_processes_specifics(sysinfo::ProcessesToUpdate::All, true, sysinfo::ProcessRefreshKind::nothing()); // not on Windows
        system.processes().values().map(|p| p.name().to_string_lossy().into_owned()).collect::<Vec<_>>()
    };
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    let processes = std::iter::empty::<String>();
    let names = ["vrchat.exe", "vrchat", "vrserver.exe", "vrserver"];
    anyhow::ensure!(
        !processes.into_iter().any(|p| names.iter().any(|name| p.eq_ignore_ascii_case(name))),
        "VRChat or SteamVR runs: not an idle computer" // i18n: not shown (a developer's command line)
    );
    Ok(())
}

/// A development build's test of Quit (quit_tests.rs) makes `role` hang when told to leave: `ORBITERS_TEST_HANG_AT_QUIT`.
/// A release build never reads it.
pub fn test_hang(role: &str) -> bool {
    cfg!(debug_assertions) && std::env::var("ORBITERS_TEST_HANG_AT_QUIT").is_ok_and(|v| v == role)
}

/// [`test_hang`]: this thread, for good.
pub fn hang_here() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Whether starting a setup failed because Windows would not run it: Application Control (Smart App Control, or a policy
/// of a managed computer: 4551, production 12-13 "the update could not start: Uncategorized (os 4551)"), Smart App
/// Control's own verdicts (4580-4583), a group policy (1260), or the antivirus (225). Nothing the app can change: the person
/// is told what it means.
pub fn blocked_by_windows(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(4551 | 4580..=4583 | 1260 | 225))
}

/// Starts `cmd`, a program written to the disk a moment ago, asked again for as long as `within` while the system denies it: an antivirus that
/// still looks at a new program has Windows answer "access denied" for it (production 60064: an update's setup, not started and the old
/// version kept), or "in use by another process" while it holds the file open for itself.
pub(crate) fn start_new(cmd: &mut Command, within: Duration) -> std::io::Result<Child> {
    orbiters_update::starts::when_free(within, || true, || cmd.spawn()).0
}

/// An app that is not the person's own: a sandboxed one (its own account folders), a harness's or a test's.
pub(crate) fn sandboxed() -> bool {
    std::env::var_os(orbiters_home::SANDBOX_VARIABLE).is_some() || sandboxed_service().is_some() || orbiters_core::paths::roots().is_some()
}

/// The avatar on the desktop is tried out where nobody sees it, beside whatever else this computer does: somebody counts as there, and no
/// load as heavy. Only ever in a sandbox.
pub(crate) fn is_trial() -> bool {
    sandboxed() && std::env::var_os("ORBITERS_SANDBOX_THERE").is_some()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    #[cfg(windows)]
    use std::path::Path;

    /// A program that waits a minute and leaves only when ended.
    fn sleeper() -> Command {
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let mut cmd = Command::new("ping");
            cmd.args(["-n", "60", "127.0.0.1"]).creation_flags(0x0800_0000);
            cmd
        };
        #[cfg(unix)]
        let mut cmd = {
            let mut cmd = Command::new("sleep");
            cmd.arg("60");
            cmd
        };
        cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        cmd
    }

    /// A file held as an antivirus holds one it looks at: whoever opens it waits, until this is dropped (an opportunistic lock, never answered).
    #[cfg(windows)]
    pub(crate) struct HeldFile {
        file: std::fs::File,
        over: Box<Overlapped>,
    }

    #[cfg(windows)]
    #[repr(C)]
    struct Overlapped {
        internal: [usize; 2],
        offset: u64,
        event: windows::Win32::Foundation::HANDLE,
    }

    #[cfg(windows)]
    impl HeldFile {
        pub(crate) fn new(path: &std::path::Path) -> Self {
            use std::os::windows::fs::OpenOptionsExt;
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::Threading::CreateEventW;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn DeviceIoControl(file: HANDLE, code: u32, given: *const u8, n: u32, got: *mut u8, m: u32, done: *mut u32, over: *mut Overlapped) -> i32;
            }
            const FSCTL_REQUEST_BATCH_OPLOCK: u32 = 0x0009_0008;
            const OVERLAPPED_IO: u32 = 0x4000_0000;
            let file = std::fs::File::options().read(true).custom_flags(OVERLAPPED_IO).open(path).unwrap();
            // SAFETY: an event of this process, and a request that its own structure outlives: both are kept in `Self`.
            unsafe {
                let mut over = Box::new(Overlapped { internal: [0; 2], offset: 0, event: CreateEventW(None, true, false, None).unwrap() });
                let (begun, mut done) = (Instant::now(), 0);
                // (one that just started it may have it open for a moment more)
                while DeviceIoControl(HANDLE(file.as_raw_handle()), FSCTL_REQUEST_BATCH_OPLOCK, std::ptr::null(), 0, std::ptr::null_mut(), 0, &mut done, &mut *over) != 0
                    || std::io::Error::last_os_error().raw_os_error() != Some(997)
                {
                    assert!(begun.elapsed() < Duration::from_secs(5), "{} could not be held: {}", path.display(), std::io::Error::last_os_error());
                    std::thread::sleep(Duration::from_millis(5));
                }
                Self { file, over }
            }
        }

        /// Somebody waits for it now.
        pub(crate) fn is_waited_for(&self) -> bool {
            // SAFETY: the event this owns.
            unsafe { windows::Win32::System::Threading::WaitForSingleObject(self.over.event, 0) == windows::Win32::Foundation::WAIT_OBJECT_0 }
        }
    }

    #[cfg(windows)]
    impl Drop for HeldFile {
        fn drop(&mut self) {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::{CloseHandle, HANDLE};
            use windows::Win32::System::Threading::WaitForSingleObject;
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn CancelIo(file: HANDLE) -> i32;
            }
            // SAFETY: the request is over (answered, or given up here) before its structure goes; whoever waits goes on once the file is closed.
            unsafe {
                CancelIo(HANDLE(self.file.as_raw_handle()));
                WaitForSingleObject(self.over.event, 2000);
                let _ = CloseHandle(self.over.event);
            }
        }
    }

    /// 60388: an antivirus looked at the program being started, and Windows was at it for 4 s. Whoever asks for the other programs does not wait
    /// behind that, and Quit leaves nothing that starts after it.
    #[cfg(windows)]
    #[test]
    fn a_start_that_windows_is_held_at_holds_up_nobody_else() {
        use std::os::windows::process::CommandExt;
        let dir = std::env::temp_dir().join(format!("orbiters-held-start-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("held.exe");
        std::fs::copy(Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("where.exe"), &program).unwrap();
        let held = HeldFile::new(&program);
        let family = std::sync::Arc::new(Family::new());
        let starts = {
            let (family, program) = (family.clone(), program.clone());
            std::thread::spawn(move || family.start(Command::new(program).arg("cmd").stdout(std::process::Stdio::null()).creation_flags(0x0800_0000), "test", Tie::Own).map(|c| c.id()))
        };
        let begun = Instant::now();
        while !held.is_waited_for() {
            assert!(begun.elapsed() < Duration::from_secs(10), "it is not being started");
            std::thread::sleep(Duration::from_millis(5));
        }
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let family = family.clone();
            std::thread::spawn(move || tx.send((family.running(), family.ended_with(1), family.begin_quit())));
        }
        let answered = rx.recv_timeout(Duration::from_secs(3));
        let begun = Instant::now();
        let left = answered.is_ok().then(|| family.end_all(Duration::from_millis(300)));
        let took = begun.elapsed();
        drop(held);
        assert_eq!(answered, Ok((Vec::new(), None, false)), "asked while it is being started");
        assert!(left.unwrap().is_empty() && took < Duration::from_secs(3), "Quit does not wait for it: {took:?}");
        assert!(starts.join().unwrap().is_err(), "the app quits: it is not started");
        assert!(family.running().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A program that ended and that Windows does not let go of, as a graphics driver does it for seconds: this process is its debugger, and
    /// looks at its end only when this is dropped.
    #[cfg(windows)]
    pub(crate) struct HeldAtItsEnd {
        pub(crate) child: Child,
        event: windows::Win32::System::Diagnostics::Debug::DEBUG_EVENT,
    }

    #[cfg(windows)]
    impl HeldAtItsEnd {
        /// `started`: starts the command it is given, which is a program that waits. It ends with `code`.
        pub(crate) fn new(code: u32, started: impl FnOnce(&mut Command) -> Child) -> Self {
            use std::os::windows::io::AsRawHandle;
            use std::os::windows::process::CommandExt;
            use windows::Win32::Foundation::{DBG_CONTINUE, HANDLE};
            use windows::Win32::System::Diagnostics::Debug::{ContinueDebugEvent, WaitForDebugEvent, DEBUG_EVENT, EXIT_PROCESS_DEBUG_EVENT};
            use windows::Win32::System::Threading::{TerminateProcess, CREATE_NO_WINDOW, DEBUG_ONLY_THIS_PROCESS};
            let child = started(sleeper().creation_flags((CREATE_NO_WINDOW | DEBUG_ONLY_THIS_PROCESS).0));
            let (mut event, mut told) = (DEBUG_EVENT::default(), false);
            let begun = Instant::now();
            loop {
                assert!(begun.elapsed() < Duration::from_secs(30), "its end was not seen");
                // SAFETY: the debugger's own calls, on the thread that started the program, and an end asked for by its owner's handle.
                unsafe {
                    if WaitForDebugEvent(&mut event, 200).is_ok() {
                        if event.dwDebugEventCode == EXIT_PROCESS_DEBUG_EVENT {
                            return Self { child, event };
                        }
                        let _ = ContinueDebugEvent(event.dwProcessId, event.dwThreadId, DBG_CONTINUE);
                    } else if !std::mem::replace(&mut told, true) {
                        TerminateProcess(HANDLE(child.as_raw_handle()), code).unwrap();
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    impl Drop for HeldAtItsEnd {
        fn drop(&mut self) {
            use windows::Win32::Foundation::DBG_CONTINUE;
            // SAFETY: as above.
            let _ = unsafe { windows::Win32::System::Diagnostics::Debug::ContinueDebugEvent(self.event.dwProcessId, self.event.dwThreadId, DBG_CONTINUE) };
            let _ = self.child.wait();
        }
    }

    /// 60606, 60607: its exit code is set, and Windows has yet to let go of it.
    #[cfg(windows)]
    #[test]
    fn a_program_that_is_over_is_known_while_windows_still_holds_it() {
        let family = Family::new();
        let mut held = HeldAtItsEnd::new(7, |cmd| family.start(cmd, "test", Tie::Own).unwrap());
        assert!(matches!(held.child.try_wait(), Ok(None)), "it is not gone");
        assert_eq!((ended(&mut held.child), family.ended_with(held.child.id())), (Some(Some(7)), Some(7)));
        assert!(over(&mut held.child));
        let mut runs = family.start(&mut sleeper(), "test", Tie::Own).unwrap();
        assert_eq!((ended(&mut runs), family.ended_with(runs.id()), family.ended_with(1)), (None, None, None));
        runs.kill().unwrap();
        let _ = runs.wait();
    }

    #[test]
    fn a_program_is_over_once_its_own_code_is() {
        let mut child = sleeper().spawn().unwrap();
        assert!(!over(&mut child));
        child.kill().unwrap();
        let begun = Instant::now();
        while !over(&mut child) {
            assert!(begun.elapsed() < Duration::from_secs(20), "it is not over");
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = child.wait();
    }

    /// The same on Windows, where a program another one holds open for itself is "in use" and not denied.
    #[cfg(windows)]
    #[test]
    fn a_new_program_held_open_for_a_moment_is_started() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-new-program-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("setup.exe");
        std::fs::copy(std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("where.exe"), &program).unwrap();
        let start = |within| {
            let mut cmd = Command::new(&program);
            cmd.arg("/?").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            start_new(&mut cmd, within)
        };
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&program).unwrap();
        assert_eq!(start(Duration::from_millis(300)).unwrap_err().raw_os_error(), Some(32));
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            drop(held);
        });
        start(Duration::from_secs(20)).unwrap().wait().unwrap();
        later.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Production 60064: a setup denied for a moment is started all the same; one denied for good says so once its time is over.
    #[cfg(unix)]
    #[test]
    fn a_new_program_denied_for_a_moment_is_started() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("orbiters-new-program-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("setup");
        std::fs::write(&program, "#!/bin/sh\nexit 0\n").unwrap();
        let denied = start_new(&mut Command::new(&program), Duration::from_millis(300)).unwrap_err();
        assert_eq!(denied.kind(), std::io::ErrorKind::PermissionDenied);
        let allowed = program.clone();
        let later = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(400));
            std::fs::set_permissions(&allowed, std::fs::Permissions::from_mode(0o755)).unwrap();
        });
        assert!(start_new(&mut Command::new(&program), Duration::from_secs(20)).unwrap().wait().unwrap().success());
        later.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A program that does not leave by itself is ended by Quit, by its own handle, after its moment (and before it, nothing
    /// is touched); once Quit began nothing starts any more.
    #[test]
    fn quit_ends_what_hangs_and_starts_nothing_after() {
        let family = Family::new();
        let mut hung = family.start(&mut sleeper(), "a test's sleeper", Tie::Own).unwrap();
        let pid = hung.id();
        assert_eq!(family.running(), vec![(pid, "a test's sleeper")]);
        assert!(!family.quitting());
        assert!(!family.begin_quit());
        assert!(family.quitting(), "a start refused from now on is no failure");
        let refused = family.start(&mut sleeper(), "a second one", Tie::Own);
        assert!(refused.is_err(), "nothing starts once Quit began");
        let begun = Instant::now();
        let ended = family.end_all(Duration::from_millis(300));
        assert!(begun.elapsed() >= Duration::from_millis(300), "its moment to leave was given");
        assert_eq!(ended, vec![(pid, "a test's sleeper")]);
        assert!(matches!(hung.try_wait(), Ok(Some(_))), "it is gone when end_all returns");
        assert!(family.running().is_empty());
    }

    /// 10WH: Quit's log says when each program was gone, those that left before Quit came to wait for them too.
    #[test]
    fn quit_sees_when_each_program_is_gone() {
        let family = Family::new();
        let mut first = family.start(&mut sleeper(), "the first", Tie::Own).unwrap();
        let mut stays = family.start(&mut sleeper(), "stays", Tie::Own).unwrap();
        let following = family.follow();
        first.kill().unwrap();
        first.wait().unwrap();
        std::thread::sleep(Duration::from_millis(200));
        let seen = following.seen();
        assert_eq!(seen.iter().map(|l| (l.what, l.gone.is_some())).collect::<Vec<_>>(), [("the first", true), ("stays", false)], "{seen:?}");
        #[cfg(windows)]
        assert!(seen[0].ended.is_some() && seen[1].ended.is_none(), "{seen:?}");
        stays.kill().unwrap();
        stays.wait().unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_refusal_is_checked_on_the_same_handle_after_the_final_wait() {
        use std::os::windows::process::CommandExt;
        let mut child = Command::new("cmd.exe").args(["/d", "/c", "set /p x="])
            .creation_flags(0x0800_0000).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
        let k = Known::of(&child, "delayed quit").unwrap();
        let pipe = child.stdin.take().unwrap();
        // Simulate a refusal while the child is still alive. An immediate recheck would report it.
        wait_for_exit(std::slice::from_ref(&k), Duration::from_millis(40));
        assert!(k.still_there());
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(pipe);
        });
        wait_for_exit(std::slice::from_ref(&k), Duration::from_secs(2));
        assert!(!k.still_there());
        release.join().unwrap();
        child.wait().unwrap();
    }

    /// Production 513 (nightly.31 to .53): "could not be ended: Other: 0x80070005" at quit. Windows answers access denied to
    /// ending a process that has already exited (a child that left between the look and the end): that is no failure.
    #[cfg(windows)]
    #[test]
    fn a_child_that_just_left_is_not_a_failure_to_end_it() {
        let mut quick = Command::new("cmd");
        quick.args(["/C", "exit 0"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
        let mut child = quick.spawn().unwrap();
        let known = Known::of(&child, "a test's quick one").unwrap();
        child.wait().unwrap();
        assert!(!known.alive());
        // What Windows says: the very error of the reports.
        let refused = known.end().unwrap_err();
        let code = refused.get_ref().and_then(|e| e.downcast_ref::<windows::core::Error>()).map(|e| e.code().0 as u32);
        assert_eq!(code, Some(0x8007_0005), "{refused:?}");
        // It is no failure: it is gone.
        assert!(matches!(known.finish(), Ending::Gone), "{:?}", known.finish());
        let family = Family::new();
        family.0.locked().known.push(known);
        assert!(family.end_all(Duration::ZERO).is_empty());
    }

    /// Production 12-14 (issues cycle 3, item 1): "capture worker: could not start (os 4551)", Windows' Application Control
    /// refusing a program inside the install. With Windows' very refusal faked: the part is noted (the window and Settings say
    /// it), not asked of Windows again for a while (what asks meanwhile gets the same answer at once), and it leaves the list
    /// once it starts after all. Any other failure is not Windows blocking it.
    #[cfg(windows)]
    #[test]
    fn a_program_windows_blocks_is_noted_not_asked_again_and_cleared_once_it_starts() {
        let family = Family::new();
        let revision = || family.1.load(Ordering::Acquire);
        let dir = std::env::temp_dir().join(format!("orbiters-blocked-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let program = dir.join("orbiters-capture.exe");
        let capture = || {
            let mut cmd = Command::new(&program);
            cmd.args(["/C", "exit 0"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            cmd
        };
        // Not Windows' doing: nothing noted.
        family.refused(&mut family.0.locked(), BlockedPart::Capture, &std::io::Error::from_raw_os_error(2));
        assert!(family.blocked().is_empty() && revision() == 0);
        // Windows' refusal, as `Command::spawn` returns it.
        family.refused(&mut family.0.locked(), BlockedPart::Capture, &std::io::Error::from_raw_os_error(4551));
        assert_eq!(family.blocked(), vec![BlockedPart::Capture]);
        let noted = revision();
        assert_eq!(noted, 1);
        // Asked again at once (the next tick, a press of record): the same answer, and Windows is not asked (the program is
        // not even there: asking would have said "not found").
        let again = family.start(&mut capture(), "capture worker", Tie::Own).unwrap_err();
        assert_eq!(again.raw_os_error(), Some(4551));
        assert!(blocked_by_windows(&again));
        assert_eq!(revision(), noted, "nothing new to say");
        // Its wait over, it is asked again: there now (allowed), it starts and leaves the list.
        family.0.locked().blocked[0].2 = Instant::now() - BLOCKED_AGAIN_AFTER - Duration::from_secs(1);
        std::fs::copy(std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32").join("cmd.exe"), &program).unwrap();
        let mut child = family.start(&mut capture(), "capture worker", Tie::Own).unwrap();
        child.wait().unwrap();
        assert!(family.blocked().is_empty());
        assert_eq!(revision(), noted + 1, "the window is told");
        // Another program of the app (not one of the parts) is never noted.
        assert_eq!(BlockedPart::of_program(std::ffi::OsStr::new("C:/x/orbiters-desktop.exe")), None);
        assert_eq!(BlockedPart::of_program(std::ffi::OsStr::new("C:/x/Orbiters-Voice.EXE")), Some(BlockedPart::Voice));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// One that leaves by itself within its moment is not ended; one that ended long ago is not touched (its number may be
    /// another program's by now).
    #[test]
    fn what_leaves_by_itself_is_not_ended() {
        let family = Family::new();
        #[cfg(windows)]
        let mut quick = Command::new("cmd");
        #[cfg(windows)]
        quick.args(["/C", "exit 0"]);
        #[cfg(unix)]
        let mut quick = Command::new("true");
        let mut child = family.start(&mut quick, "a quick one", Tie::Own).unwrap();
        child.wait().unwrap();
        family.begin_quit();
        assert!(family.end_all(Duration::from_secs(5)).is_empty());
    }
}
