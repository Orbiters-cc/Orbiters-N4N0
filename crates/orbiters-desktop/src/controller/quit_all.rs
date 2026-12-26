//! Quit everything (batch 1201 C, Enzo: "have a 'Quit everything' button on the 'All tools' window in the overlay that will
//! quit the VR and VRChat"). After the person's confirmation (All tools' tile, pressed twice): VRChat is asked to close the
//! way its own window's close does (Windows' close message to its windows: VRChat saves and quits as from its menu), it is
//! waited for, then SteamVR is asked the same way (its status window's close quits SteamVR). Nothing is ever killed: a
//! program that does not close in time is left running, and the person is told which.
//!
//! Every process acted on is the one identified at the confirmation (review 2, C03): its number, when it started and its
//! program's path, all three checked again right before each close is asked; a window is asked only if that very process owns
//! it at that moment. VRChat is `VRChat.exe` in a folder named VRChat; SteamVR's window is `vrmonitor.exe` in SteamVR's
//! folders, and its server (`vrserver.exe`, never asked, only waited for) too. A number Windows has given to another program
//! meanwhile is not that process: nothing is asked of it. SteamVR is not looked for again after VRChat closes: a session
//! started meanwhile is not this one.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::Locked as _;
use orbiters_i18n::{mark, tr};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What the state carries of it, defined below the service (`layers`), the same here.
pub use crate::parts::quit_all::{Ended, Selection, Stage, State, Status};
/// What it came to (the state's [`Ended`]).
pub type Outcome = Ended;

/// How long VRChat and then SteamVR are given to close.
pub const VRCHAT_WAIT: Duration = Duration::from_secs(40);
pub const STEAMVR_WAIT: Duration = Duration::from_secs(25);
/// The moment after the confirmation in which nothing is asked yet, and a press (the tile again, the menu button) cancels it whole
/// (batch 1202: the headset's view darkens meanwhile, with the way to cancel said).
pub const GRACE: Duration = Duration::from_secs(2);

/// The quit under way's gate (one runs at a time).
static GATE: Switch = Switch::new();

/// A step that asks a program to close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Vrchat,
    SteamVr,
    VirtualDesktop,
}

/// What decides, step by step, between a cancel and going on (review C10): taking a step and taking a cancel exclude each other,
/// so a cancel the press took is never followed by a close it meant to stop, and one that came too late is refused.
pub trait Gate {
    /// A cancel was taken.
    fn cancelled(&self) -> bool;
    /// Takes `step` (its program is asked to close right after): false when a cancel came first. Once SteamVR's step is taken no
    /// cancel is.
    fn pass(&self, step: Step) -> bool;
}

/// Any test's flag: cancelled when it says so.
impl<F: Fn() -> bool> Gate for F {
    fn cancelled(&self) -> bool {
        self()
    }
    fn pass(&self, _: Step) -> bool {
        !self()
    }
}

/// The service's gate: one lock over "cancelled" and "SteamVR's step taken".
pub struct Switch(std::sync::Mutex<(bool, bool)>);

impl Switch {
    pub const fn new() -> Self {
        Self(std::sync::Mutex::new((false, false)))
    }
    /// A new quit: nothing cancelled, nothing taken.
    pub fn reset(&self) {
        *self.0.locked() = (false, false);
    }
    /// A press asks to cancel: taken unless SteamVR's step was taken already. Whether it was taken.
    pub fn cancel(&self) -> bool {
        let mut g = self.0.locked();
        if !g.1 {
            g.0 = true;
        }
        g.0
    }
}

impl Default for Switch {
    fn default() -> Self {
        Self::new()
    }
}

impl Gate for Switch {
    fn cancelled(&self) -> bool {
        self.0.locked().0
    }
    fn pass(&self, step: Step) -> bool {
        let mut g = self.0.locked();
        if g.0 {
            return false;
        }
        if step != Step::Vrchat {
            g.1 = true;
        }
        true
    }
}

pub const VRCHAT_STAYED: &str = mark("VRChat did not close: SteamVR was left running. Close VRChat from its own menu, then try again.");
pub const STEAMVR_STAYED: &str = mark("SteamVR is still open: close it yourself");
pub const DONE: &str = mark("Selected programs closed.");
pub const NOTHING: &str = mark("None of the selected programs was running.");
pub const NOT_STARTED: &str = mark("Quit everything could not start. Try again.");
pub const CANCELLED: &str = mark("Quit everything was cancelled: nothing was closed.");
pub const CANCELLED_STEAMVR_STAYS: &str = mark("Cancelled: VRChat had already been asked to close. SteamVR stays open.");

impl Ended {
    pub fn says(self) -> &'static str {
        tr(match self {
            Ended::Done => DONE,
            Ended::Nothing => NOTHING,
            Ended::VrchatStayed => VRCHAT_STAYED,
            Ended::VrchatOnlyStayed => mark("VRChat is still open: close it yourself"),
            Ended::SteamVrStayed => STEAMVR_STAYED,
            Ended::VirtualDesktopStayed => mark("Virtual Desktop is still running. Quit it from the system tray."),
            Ended::NotStarted => NOT_STARTED,
            Ended::Cancelled => CANCELLED,
            Ended::CancelledSteamVrStays => CANCELLED_STEAMVR_STAYS,
        })
    }
}

/// A process as identified: its number, when it started (the system's seconds), its program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub started: u64,
    pub exe: PathBuf,
}

/// The processes Quit everything acts on, identified at the confirmation.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Targets {
    pub vrchat: Vec<Proc>,
    /// SteamVR's status window's program: the one asked to close.
    pub monitor: Vec<Proc>,
    /// SteamVR's server: waited for, never asked.
    pub server: Vec<Proc>,
    pub streamer: Vec<Proc>,
}

fn named(exe: &Path, file: &str) -> bool {
    exe.file_name().is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(file))
}

fn under(exe: &Path, folder: &str) -> bool {
    exe.components().any(|c| c.as_os_str().to_string_lossy().eq_ignore_ascii_case(folder))
}

/// VRChat's and SteamVR's processes among `all`, by their programs: `VRChat.exe` in a folder named VRChat; `vrmonitor.exe`
/// and `vrserver.exe` under a SteamVR folder. A process whose program could not be read is none of them.
pub fn targets(all: &[Proc]) -> Targets {
    let pick = |f: &dyn Fn(&Proc) -> bool| all.iter().filter(|p| f(p)).cloned().collect::<Vec<_>>();
    Targets {
        vrchat: pick(&|p| named(&p.exe, "VRChat.exe") && p.exe.parent().and_then(|d| d.file_name()).is_some_and(|d| d.to_string_lossy().eq_ignore_ascii_case("VRChat"))),
        monitor: pick(&|p| named(&p.exe, "vrmonitor.exe") && under(&p.exe, "SteamVR")),
        server: pick(&|p| named(&p.exe, "vrserver.exe") && under(&p.exe, "SteamVR")),
        streamer: pick(&|p| named(&p.exe, "VirtualDesktop.Streamer.exe") && under(&p.exe, "Virtual Desktop Streamer")), // i18n: not shown (installation folder)
    }
}

impl Targets {
    fn only(mut self, selection: Selection) -> Self {
        if !selection.vrchat { self.vrchat.clear(); }
        if !selection.steamvr { self.monitor.clear(); self.server.clear(); }
        if !selection.virtual_desktop { self.streamer.clear(); }
        self
    }
}

/// What the computer does for it (a fake in tests: nothing real is ever closed by a test).
pub trait Machine {
    /// Every process now, identified.
    fn processes(&self) -> Vec<Proc>;
    /// Asks `p`'s own visible top-level windows to close (their close button's message), each only if `p` is still that very
    /// process and owns the window at that moment; whether any window took it.
    fn ask_to_close(&self, p: &Proc) -> bool;
    fn sleep(&self, d: Duration);
}

/// Whether `p` (that very process, not its number alone) still runs.
fn alive(m: &dyn Machine, p: &Proc) -> bool {
    m.processes().iter().any(|q| q == p)
}

/// Waits for `pids` to end within `within`: `Some(true)` ended, `Some(false)` not in time, `None` cancelled meanwhile.
fn wait_for(m: &dyn Machine, pids: &[Proc], within: Duration, cancelled: &dyn Fn() -> bool) -> Option<bool> {
    let step = Duration::from_millis(250);
    let start = Instant::now();
    loop {
        if pids.iter().all(|p| !alive(m, p)) {
            return Some(true);
        }
        if cancelled() {
            return None;
        }
        if start.elapsed() >= within {
            return Some(false);
        }
        m.sleep(step);
    }
}

/// [`run`] after its moment of grace ([`GRACE`], or `grace`): nothing is asked of anyone while it lasts, and a cancel then ends
/// it with nothing closed; a cancel while VRChat closes leaves SteamVR alone. `told` hears each step.
pub fn run_cancellable(m: &dyn Machine, t: &Targets, told: &mut dyn FnMut(State), waits: (Duration, Duration), grace: Duration, gate: &dyn Gate) -> Outcome {
    let cancelled = || gate.cancelled();
    let anything = t.vrchat.iter().chain(&t.monitor).chain(&t.server).chain(&t.streamer).any(|p| alive(m, p));
    if !anything {
        return Outcome::Nothing;
    }
    let start = Instant::now();
    while start.elapsed() < grace {
        if cancelled() {
            return Outcome::Cancelled;
        }
        m.sleep(Duration::from_millis(50).min(grace));
    }
    if cancelled() {
        return Outcome::Cancelled;
    }
    run_with(m, t, told, waits, gate)
}

/// Closes VRChat, waits for it, then SteamVR, all of them the processes of `t`; `told` hears each step.
pub fn run(m: &dyn Machine, t: &Targets, told: &mut dyn FnMut(State), waits: (Duration, Duration)) -> Outcome {
    run_with(m, t, told, waits, &|| false)
}

fn run_with(m: &dyn Machine, t: &Targets, told: &mut dyn FnMut(State), waits: (Duration, Duration), gate: &dyn Gate) -> Outcome {
    let cancelled = || gate.cancelled();
    let living = |list: &[Proc]| list.iter().filter(|p| alive(m, p)).cloned().collect::<Vec<_>>();
    let vrchat = living(&t.vrchat);
    let steamvr: Vec<Proc> = living(&t.monitor).into_iter().chain(living(&t.server)).collect();
    if vrchat.is_empty() && steamvr.is_empty() && living(&t.streamer).is_empty() {
        return Outcome::Nothing;
    }
    let mut vrchat_asked = false;
    if !vrchat.is_empty() {
        // A cancel taken before this asks nothing.
        if !gate.pass(Step::Vrchat) {
            return Outcome::Cancelled;
        }
        vrchat_asked = true;
        told(State::ClosingVrchat);
        for p in &vrchat {
            m.ask_to_close(p);
        }
        match wait_for(m, &vrchat, waits.0, &cancelled) {
            Some(true) => {}
            Some(false) if steamvr.is_empty() => return Outcome::VrchatOnlyStayed,
            Some(false) => return Outcome::VrchatStayed,
            None => return Outcome::CancelledSteamVrStays,
        }
        // Cancelled as VRChat ended: SteamVR is not asked.
        if cancelled() {
            return Outcome::CancelledSteamVrStays;
        }
    }
    // The SteamVR identified at the confirmation, and none other.
    let monitor = living(&t.monitor);
    let server = living(&t.server);
    if !monitor.is_empty() || !server.is_empty() {
        // The step and a cancel under one lock (review C10): a cancel taken while the processes above were listed is seen here.
        if !gate.pass(Step::SteamVr) {
            return if vrchat_asked { Outcome::CancelledSteamVrStays } else { Outcome::Cancelled };
        }
        told(State::ClosingSteamVr);
        for p in &monitor {
            m.ask_to_close(p);
        }
        let all: Vec<Proc> = monitor.into_iter().chain(server).collect();
        // Once SteamVR is asked there is nothing to cancel.
        if wait_for(m, &all, waits.1, &|| false) != Some(true) {
            return Outcome::SteamVrStayed;
        }
    }
    let streamers = living(&t.streamer);
    if !streamers.is_empty() {
        if !gate.pass(Step::VirtualDesktop) {
            return if vrchat_asked { Outcome::CancelledSteamVrStays } else { Outcome::Cancelled };
        }
        told(State::ClosingVirtualDesktop);
        for p in &streamers {
            m.ask_to_close(p);
        }
        if wait_for(m, &streamers, waits.1.min(Duration::from_secs(8)), &|| false) != Some(true) {
            return Outcome::VirtualDesktopStayed;
        }
    }
    Outcome::Done
}

/// This computer.
struct Here;

impl Machine for Here {
    fn processes(&self) -> Vec<Proc> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_exe(UpdateKind::Always));
        system.processes().values().filter_map(|p| Some(Proc { pid: p.pid().as_u32(), started: p.start_time(), exe: p.exe()?.to_path_buf() })).collect()
    }

    fn ask_to_close(&self, p: &Proc) -> bool {
        // Still that very process, right before its windows are asked.
        if !alive(self, p) {
            return false;
        }
        close_windows(p.pid)
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Posts Windows' close message to `pid`'s visible top-level windows (what their close button sends), each owned by `pid` when
/// it is posted; whether there was one.
#[cfg(windows)]
fn close_windows(pid: u32) -> bool {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GW_OWNER, WM_CLOSE};
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `data` is the pair below, alive for the call to `EnumWindows` on this thread only; `h` a window it handed over.
        unsafe {
            let (want, found) = &mut *(data.0 as *mut (u32, Vec<HWND>));
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid == *want && IsWindowVisible(h).as_bool() && GetWindow(h, GW_OWNER).is_err() {
                found.push(h);
            }
        }
        windows::core::BOOL(1)
    }
    let mut pair: (u32, Vec<HWND>) = (pid, Vec::new());
    // SAFETY: the callback fills `pair` during this call only; each window's owner is read again right before its message, and a
    // message to a window gone meanwhile only fails.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut pair as *mut (u32, Vec<HWND>) as isize));
        let mut any = false;
        for h in pair.1 {
            let mut owner = 0;
            GetWindowThreadProcessId(h, Some(&mut owner));
            if owner == pid {
                any |= PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok();
            }
        }
        any
    }
}

#[cfg(not(windows))]
fn close_windows(_pid: u32) -> bool {
    false
}

/// The VRChat of this computer asked to close, as its window's cross does, and waited for: whether it did. `account`'s own when several
/// run and it is known which is whose.
#[cfg_attr(test, allow(dead_code))]
pub(super) fn close_vrchat(only: Option<u32>) -> Result<(), String> {
    close_vrchat_on(&Here, only, Duration::from_secs(30))
}

fn close_vrchat_on(m: &dyn Machine, only: Option<u32>, within: Duration) -> Result<(), String> {
    let all: Vec<Proc> = targets(&m.processes()).vrchat;
    let ours: Vec<Proc> = all.iter().filter(|p| only.is_none_or(|pid| p.pid == pid)).cloned().collect();
    if ours.is_empty() {
        return Err(tr("VRChat was not running").into());
    }
    if only.is_none() && ours.len() > 1 {
        return Err(tr("Several VRChats run on this computer, and which one is this account's is not known").into());
    }
    ours.iter().for_each(|p| drop(m.ask_to_close(p)));
    if wait_for(m, &ours, within, &|| false) == Some(true) { Ok(()) } else { Err(Ended::VrchatOnlyStayed.says().into()) }
}

impl Controller {
    /// The VRChat Home started, asked to quit as its own Quit does and waited for. No other program is ever asked, nor ended: one started
    /// some other way is not known well enough.
    #[cfg(target_os = "macos")]
    pub(super) fn close_home_vrchat(&self) -> Result<(), String> {
        let others = || tr("N4N0 can only close a VRChat that was started from Home");
        if orbiters_home::sandbox().is_some() {
            return Err(others().into());
        }
        let machine = self.launcher_machine_now();
        let mac = machine.as_mac().ok_or_else(others)?;
        let session = self.view().launcher.desktop_game.and_then(|pid| mac.home_session(pid)).ok_or_else(others)?;
        let program = mac.program().ok_or_else(others)?;
        // The engine's Quit may take minutes to give up: the flows wait as long as they do on Windows, no longer.
        let (says, said) = std::sync::mpsc::channel();
        let asks = {
            let machine = machine.clone();
            move || drop(says.send(machine.as_mac().map_or(Ok(()), |mac| mac.close_session(&program, &session))))
        };
        std::thread::Builder::new().name("flow-close".into()).spawn(asks).map_err(|_| Ended::VrchatOnlyStayed.says().to_string())?;
        match said.recv_timeout(Duration::from_secs(30)) {
            Ok(Ok(())) => Ok(()),
            Ok(Err(why)) => {
                orbiters_core::log_warn!("a flow could not close VRChat: {why}", why = why); // i18n: not shown (a log's line)
                Err(Ended::VrchatOnlyStayed.says().into())
            }
            Err(_) => Err(Ended::VrchatOnlyStayed.says().into()),
        }
    }

    /// All tools' Quit everything, confirmed. A Mac can close only the VRChat Home started.
    pub fn quit_everything(self: &Shared, selection: Selection) {
        if !cfg!(any(windows, target_os = "macos")) || !selection.any() || orbiters_home::sandbox().is_some() || crate::steamvr_start::sandbox_test_app() {
            return;
        }
        #[cfg(target_os = "macos")]
        let (machine, session) = {
            let machine = self.launcher_machine_now();
            let Some(pid) = self.view().launcher.desktop_game.filter(|_| selection.vrchat) else { return };
            let Some(session) = machine.as_mac().and_then(|mac| mac.home_session(pid)) else { return };
            (machine, session)
        };
        let started = self.update(|s| {
            if s.quit_all.state.under_way() {
                return false;
            }
            s.quit_all = Status { state: State::Starting, said: None, ended: None };
            true
        });
        if !started {
            return;
        }
        GATE.reset();
        let ctl = self.clone();
        let spawned = std::thread::Builder::new().name("quit-everything".into()).spawn(move || {
            #[cfg(target_os = "macos")]
            let outcome = {
                std::thread::sleep(GRACE);
                if !GATE.pass(Step::Vrchat) {
                    Outcome::Cancelled
                } else if let Some(mac) = machine.as_mac().filter(|mac| mac.home_session_running(&session)) {
                    ctl.update(|s| s.quit_all.state = State::ClosingVrchat);
                    match mac.program() {
                        Some(program) if mac.close_session(&program, &session).is_ok() => Outcome::Done,
                        _ => Outcome::VrchatOnlyStayed,
                    }
                } else {
                    Outcome::Nothing
                }
            };
            #[cfg(not(target_os = "macos"))]
            let outcome = {
                let here = Here;
                // Identified at the confirmation, from the system itself (never the app's view, which can be late).
                let targets = targets(&here.processes()).only(selection);
                let mut told = |state: State| {
                    ctl.update(|s| s.quit_all.state = state);
                };
                run_cancellable(&here, &targets, &mut told, (VRCHAT_WAIT, STEAMVR_WAIT), GRACE, &GATE)
            };
            orbiters_core::log_info!("quit everything: {:?}", outcome); // i18n: not shown (a log's line)
            ctl.update(|s| s.quit_all = Status { state: State::Over, said: Some(outcome.says().to_string()), ended: Some(outcome) });
        });
        if let Err(e) = spawned {
            // Never left "closing" for ever: said, and the tile can be pressed again.
            self.update(|s| s.quit_all = Status { state: State::Over, said: Some(tr(NOT_STARTED).to_string()), ended: Some(Ended::NotStarted) });
            Err::<(), _>(e).or_log("a thread could not be started");
        }
    }

    /// A press that cancels the quit under way (the tile again, the headset's menu button), while it still can be: before anything
    /// was asked nothing closes; while VRChat closes SteamVR is left alone. Nothing once SteamVR was asked.
    pub fn cancel_quit(&self) {
        if self.view().quit_all.state.can_cancel_on_desktop() {
            // Refused once SteamVR's step was taken, whatever the state shown said.
            GATE.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn proc(pid: u32, started: u64, exe: &str) -> Proc {
        Proc { pid, started, exe: PathBuf::from(exe.replace('\\', std::path::MAIN_SEPARATOR_STR)) }
    }

    fn vrchat(pid: u32) -> Proc {
        proc(pid, 100, r"D:\SteamLibrary\steamapps\common\VRChat\VRChat.exe")
    }
    fn monitor(pid: u32) -> Proc {
        proc(pid, 50, r"C:\Program Files (x86)\Steam\steamapps\common\SteamVR\bin\win64\vrmonitor.exe")
    }
    fn server(pid: u32) -> Proc {
        proc(pid, 50, r"C:\Program Files (x86)\Steam\steamapps\common\SteamVR\bin\win64\vrserver.exe")
    }

    /// A computer of fakes: which processes run; which close when asked; asks only reach the very process (as `Here` checks).
    #[derive(Default)]
    struct Fake {
        running: RefCell<Vec<Proc>>,
        /// Processes that never close.
        stubborn: Vec<u32>,
        /// When a process closes, this one takes its place (another program given the same number).
        replaced_by: RefCell<Vec<(u32, Proc)>>,
        /// A process that ends when another closes (SteamVR's server with its window).
        takes_along: Vec<(u32, u32)>,
        asked: RefCell<Vec<Proc>>,
        /// Called at every listing of the processes with what it lists (a press arriving meanwhile).
        on_list: Option<Box<dyn Fn(&[Proc])>>,
    }

    impl Machine for Fake {
        fn processes(&self) -> Vec<Proc> {
            let list = self.running.borrow().clone();
            if let Some(f) = &self.on_list {
                f(&list);
            }
            list
        }
        fn ask_to_close(&self, p: &Proc) -> bool {
            if !alive(self, p) {
                return false;
            }
            self.asked.borrow_mut().push(p.clone());
            if !self.stubborn.contains(&p.pid) {
                let along: Vec<u32> = self.takes_along.iter().filter(|(a, _)| *a == p.pid).map(|(_, b)| *b).collect();
                self.running.borrow_mut().retain(|q| q != p && !along.contains(&q.pid));
                let next = self.replaced_by.borrow().iter().find(|(pid, _)| *pid == p.pid).map(|(_, q)| q.clone());
                if let Some(q) = next {
                    self.running.borrow_mut().push(q);
                }
            }
            true
        }
        fn sleep(&self, _d: Duration) {}
    }

    fn quick() -> (Duration, Duration) {
        (Duration::from_millis(30), Duration::from_millis(30))
    }

    fn asked_pids(fake: &Fake) -> Vec<u32> {
        fake.asked.borrow().iter().map(|p| p.pid).collect()
    }

    #[test]
    fn only_selected_programs_in_order_and_never_the_service() {
        for mask in 0..8 {
            let stream = proc(30, 80, r"C:\Program Files\Virtual Desktop Streamer\VirtualDesktop.Streamer.exe");
            let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20), stream,
                proc(40, 90, r"C:\Program Files\Virtual Desktop Streamer\VirtualDesktop.Service.exe"),
                proc(50, 90, r"C:\Other\VirtualDesktop.Streamer.exe")]), ..Default::default() };
            let selection = Selection { vrchat: mask & 1 != 0, steamvr: mask & 2 != 0, virtual_desktop: mask & 4 != 0 };
            let t = targets(&fake.processes()).only(selection);
            let result = run(&fake, &t, &mut |_| {}, quick());
            assert_eq!(result, if mask == 0 { Outcome::Nothing } else { Outcome::Done });
            assert_eq!(asked_pids(&fake), [10, 20, 30].into_iter().enumerate().filter_map(|(i, pid)| (mask & (1 << i) != 0).then_some(pid)).collect::<Vec<_>>());
        }
    }

    /// VRChat first, then SteamVR's window (its server waited for, never asked), each asked to close (never killed), in order.
    #[test]
    fn vrchat_closes_first_then_steamvr() {
        let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20), server(21)]), takes_along: vec![(20, 21)], ..Default::default() };
        let t = targets(&fake.processes());
        let mut steps = Vec::new();
        assert_eq!(run(&fake, &t, &mut |s| steps.push(s), quick()), Outcome::Done);
        assert_eq!(asked_pids(&fake), vec![10, 20], "the server is never asked, only waited for");
        assert_eq!(steps, vec![State::ClosingVrchat, State::ClosingSteamVr]);
    }

    /// Review 2, C03: a VRChat whose number Windows gave to another program before the confirmation's process is asked: that
    /// program is never asked to close. And only programs that are VRChat's and SteamVR's are targets at all.
    #[test]
    fn a_reused_process_number_is_never_asked_to_close() {
        let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20)]), ..Default::default() };
        let t = targets(&fake.processes());
        // VRChat 10 quit, and its number went to a text editor.
        *fake.running.borrow_mut() = vec![proc(10, 300, r"C:\Windows\notepad.exe"), monitor(20)];
        run(&fake, &t, &mut |_| {}, quick());
        assert!(!asked_pids(&fake).contains(&10), "{:?}", fake.asked.borrow());
        // By program only: a "VRChat.exe" elsewhere, a "vrmonitor.exe" outside SteamVR are none of them.
        let odd = targets(&[proc(1, 1, r"C:\Temp\VRChat.exe"), proc(2, 1, r"C:\Tools\vrmonitor.exe"), proc(3, 1, r"C:\x\VRChatHelper\VRChat.exe")]);
        assert_eq!(odd, Targets::default());
    }

    /// Review 2, C03: SteamVR is the one identified at the confirmation: a SteamVR started again while VRChat closed is not asked.
    #[test]
    fn a_steamvr_started_meanwhile_is_not_this_one() {
        let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20)]), ..Default::default() };
        let t = targets(&fake.processes());
        // While VRChat closes, the first SteamVR goes and another starts with new numbers.
        fake.replaced_by.borrow_mut().push((10, monitor(40)));
        fake.running.borrow_mut().retain(|p| p.pid != 20);
        assert_eq!(run(&fake, &t, &mut |_| {}, quick()), Outcome::Done);
        assert_eq!(asked_pids(&fake), vec![10], "the new SteamVR (40) is not asked");
    }

    /// A VRChat that does not close: SteamVR is left alone, and the person is told what to do.
    #[test]
    fn a_vrchat_that_stays_leaves_steamvr_running() {
        let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20)]), stubborn: vec![10], ..Default::default() };
        let t = targets(&fake.processes());
        assert_eq!(run(&fake, &t, &mut |_| {}, quick()), Outcome::VrchatStayed);
        assert_eq!(asked_pids(&fake), vec![10], "SteamVR never asked");
        assert!(Outcome::VrchatStayed.says().contains("SteamVR was left running"));
        let only = t.only(Selection { vrchat: true, ..Default::default() });
        let result = run(&fake, &only, &mut |_| {}, quick());
        assert_eq!(result, Outcome::VrchatOnlyStayed);
        assert!(!result.says().contains("SteamVR"));
    }

    #[test]
    fn a_steamvr_that_stays_is_said() {
        let fake = Fake { running: RefCell::new(vec![vrchat(10), monitor(20)]), stubborn: vec![20], ..Default::default() };
        let t = targets(&fake.processes());
        assert_eq!(run(&fake, &t, &mut |_| {}, quick()), Outcome::SteamVrStayed);
        let fake = Fake { running: RefCell::new(vec![monitor(20)]), ..Default::default() };
        let t = targets(&fake.processes());
        let mut steps = Vec::new();
        assert_eq!(run(&fake, &t, &mut |s| steps.push(s), quick()), Outcome::Done);
        assert_eq!(steps, vec![State::ClosingSteamVr]);
        let none = Fake::default();
        assert_eq!(run(&none, &Targets::default(), &mut |_| {}, quick()), Outcome::Nothing);
    }

    /// Batch 1237, a flow that closes VRChat: the account's own where it is known, none of several where it is not; never killed.
    #[test]
    fn a_flow_closes_its_own_vrchat_and_guesses_none() {
        let (soon, two) = (Duration::from_millis(30), || Fake { running: RefCell::new(vec![vrchat(10), vrchat(11), monitor(20)]), ..Default::default() });
        let fake = two();
        assert!(close_vrchat_on(&fake, None, soon).unwrap_err().contains("Several") && asked_pids(&fake).is_empty());
        assert!(close_vrchat_on(&fake, Some(20), soon).is_err() && asked_pids(&fake).is_empty(), "not a VRChat");
        assert_eq!((close_vrchat_on(&fake, Some(11), soon), asked_pids(&fake)), (Ok(()), vec![11]));
        assert_eq!((close_vrchat_on(&fake, None, soon), asked_pids(&fake)), (Ok(()), vec![11, 10]), "the only one left");
        assert!(close_vrchat_on(&fake, None, soon).is_err() && fake.running.borrow().iter().any(|p| p.pid == 20), "SteamVR stays");
        let fake = Fake { stubborn: vec![10], ..two() };
        assert_eq!(close_vrchat_on(&fake, Some(10), soon), Err(Outcome::VrchatOnlyStayed.says().to_string()));
        assert_eq!(fake.running.borrow().len(), 3, "asked, and left as it is");
    }

    /// Batch 1202: a cancel in the moment of grace closes nothing; while VRChat closes it leaves SteamVR alone; once SteamVR is asked
    /// it is too late, and it goes. Nothing running: nothing waits.
    #[test]
    fn a_cancel_stops_what_has_not_been_asked_yet() {
        let grace = Duration::from_millis(20);
        let fresh = || Fake { running: RefCell::new(vec![vrchat(10), monitor(20), server(21)]), takes_along: vec![(20, 21)], ..Default::default() };
        // In the grace: nothing asked.
        let fake = fresh();
        let t = targets(&fake.processes());
        let mut steps = Vec::new();
        assert_eq!(run_cancellable(&fake, &t, &mut |s| steps.push(s), quick(), grace, &|| true), Outcome::Cancelled);
        assert!(fake.asked.borrow().is_empty() && steps.is_empty());
        // While VRChat closes (it does not, at once): VRChat was asked, SteamVR never.
        let fake = Fake { stubborn: vec![10], ..fresh() };
        let t = targets(&fake.processes());
        let asked_once = std::cell::Cell::new(false);
        let cancel = || {
            let now = !fake.asked.borrow().is_empty();
            asked_once.set(now);
            now
        };
        assert_eq!(run_cancellable(&fake, &t, &mut |_| {}, (Duration::from_secs(5), quick().1), grace, &cancel), Outcome::CancelledSteamVrStays);
        assert!(asked_once.get());
        assert_eq!(asked_pids(&fake), vec![10]);
        // Asked once SteamVR was asked: it goes all the same.
        let fake = fresh();
        let t = targets(&fake.processes());
        let cancel = || fake.asked.borrow().iter().any(|p| p.pid == 20);
        assert_eq!(run_cancellable(&fake, &t, &mut |_| {}, quick(), grace, &cancel), Outcome::Done);
        assert_eq!(asked_pids(&fake), vec![10, 20]);
        // Not cancelled: as before, after the grace.
        let fake = fresh();
        let t = targets(&fake.processes());
        let mut steps = Vec::new();
        assert_eq!(run_cancellable(&fake, &t, &mut |s| steps.push(s), quick(), grace, &|| false), Outcome::Done);
        assert_eq!(steps, vec![State::ClosingVrchat, State::ClosingSteamVr]);
        assert_eq!(run_cancellable(&Fake::default(), &Targets::default(), &mut |_| {}, quick(), Duration::from_secs(60), &|| false), Outcome::Nothing, "nothing to wait for");
        // Review C10: a cancel taken while the processes are listed once more before SteamVR's close is seen there: SteamVR is never
        // asked. With VRChat closing first (the second listing without it: the first tells the wait it ended, the next looks for
        // SteamVR's window), and with SteamVR alone (the run's first listing).
        for vrchat_too in [true, false] {
            let switch = std::rc::Rc::new(Switch::new());
            let running = if vrchat_too { vec![vrchat(10), monitor(20), server(21)] } else { vec![monitor(20), server(21)] };
            let mut fake = Fake { running: RefCell::new(running), takes_along: vec![(20, 21)], ..Default::default() };
            let t = targets(&fake.processes());
            let (sw, without) = (switch.clone(), std::cell::Cell::new(0));
            let at = if vrchat_too { 2 } else { 1 };
            fake.on_list = Some(Box::new(move |list: &[Proc]| {
                if !list.iter().any(|p| p.pid == 10) {
                    without.set(without.get() + 1);
                    if without.get() == at {
                        assert!(sw.cancel(), "the press is taken: SteamVR's step was not taken yet");
                    }
                }
            }));
            let out = run_with(&fake, &t, &mut |_| {}, quick(), &*switch);
            assert!(!asked_pids(&fake).contains(&20), "SteamVR never asked after a cancel taken ({vrchat_too}): {:?}", fake.asked.borrow());
            assert_eq!(out, if vrchat_too { Outcome::CancelledSteamVrStays } else { Outcome::Cancelled });
        }
        // Once SteamVR's step is taken, a press is refused (and said as not taken).
        let switch = Switch::new();
        assert!(switch.pass(Step::Vrchat) && switch.pass(Step::SteamVr));
        assert!(!switch.cancel() && !switch.cancelled());
        // Which states a press may cancel.
        assert!(State::Starting.can_cancel() && State::ClosingVrchat.can_cancel() && !State::ClosingSteamVr.can_cancel() && !State::Over.can_cancel());
    }
}
