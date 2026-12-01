//! Quit everything (batch 1201 C, Enzo: "have a 'Quit everything' button on the 'All tools' window in the overlay that will
//! quit the VR and VRChat"). After the person's confirmation (All tools' tile, pressed twice): VRChat is asked to close the
//! way its own window's close does (Windows' close message to its windows: VRChat saves and quits as from its menu), it is
//! waited for, then SteamVR is asked the same way (its status window's close quits SteamVR). Nothing is ever killed: a
//! program that does not close in time is left running, and the person is told which.

use super::{Controller, Shared};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

/// How long VRChat and then SteamVR are given to close.
const VRCHAT_WAIT: Duration = Duration::from_secs(40);
const STEAMVR_WAIT: Duration = Duration::from_secs(25);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Idle,
    ClosingVrchat,
    ClosingSteamVr,
    /// Over: what it came to is in [`Status::said`].
    Over,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub state: State,
    pub said: Option<String>,
}

pub const VRCHAT_STAYED: &str = mark("VRChat did not close: SteamVR was left running. Close VRChat from its own menu, then try again.");
pub const STEAMVR_STAYED: &str = mark("VRChat closed, but SteamVR did not: close it from its own window.");
pub const DONE: &str = mark("VRChat and SteamVR closed.");
pub const NOTHING: &str = mark("Neither VRChat nor SteamVR was running.");

/// What it came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done,
    Nothing,
    VrchatStayed,
    SteamVrStayed,
}

impl Outcome {
    pub fn says(self) -> &'static str {
        tr(match self {
            Outcome::Done => DONE,
            Outcome::Nothing => NOTHING,
            Outcome::VrchatStayed => VRCHAT_STAYED,
            Outcome::SteamVrStayed => STEAMVR_STAYED,
        })
    }
}

/// What the computer does for it (a fake in tests: nothing real is ever closed by a test).
pub trait Machine {
    /// VRChat's processes now.
    fn vrchat(&self) -> Vec<u32>;
    /// SteamVR's status window's process (`vrmonitor`), and its server's (`vrserver`) as long as it runs.
    fn steamvr(&self) -> Vec<u32>;
    /// Asks a process's windows to close, as their close button does; whether any took it.
    fn ask_to_close(&self, pid: u32) -> bool;
    fn alive(&self, pid: u32) -> bool;
    fn sleep(&self, d: Duration);
}

/// Closes VRChat, waits for it, then SteamVR; `told` hears each step.
pub fn run(m: &dyn Machine, told: &mut dyn FnMut(State), waits: (Duration, Duration)) -> Outcome {
    let step = Duration::from_millis(250);
    let wait_for = |pids: &[u32], within: Duration| {
        let start = Instant::now();
        loop {
            if pids.iter().all(|p| !m.alive(*p)) {
                return true;
            }
            if start.elapsed() >= within {
                return false;
            }
            m.sleep(step);
        }
    };
    let (vrchat, steamvr) = (m.vrchat(), m.steamvr());
    if vrchat.is_empty() && steamvr.is_empty() {
        return Outcome::Nothing;
    }
    if !vrchat.is_empty() {
        told(State::ClosingVrchat);
        for pid in &vrchat {
            m.ask_to_close(*pid);
        }
        if !wait_for(&vrchat, waits.0) {
            return Outcome::VrchatStayed;
        }
    }
    let steamvr = m.steamvr();
    if steamvr.is_empty() {
        return Outcome::Done;
    }
    told(State::ClosingSteamVr);
    for pid in &steamvr {
        m.ask_to_close(*pid);
    }
    if wait_for(&steamvr, waits.1) { Outcome::Done } else { Outcome::SteamVrStayed }
}

/// This computer.
struct Here {
    vrchat: Vec<u32>,
}

impl Machine for Here {
    fn vrchat(&self) -> Vec<u32> {
        self.vrchat.clone()
    }

    fn steamvr(&self) -> Vec<u32> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
        let mut system = System::new();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
        // The status window is what is closed; the server is waited for as well (it goes once the monitor quits SteamVR).
        system
            .processes()
            .values()
            .filter(|p| ["vrmonitor.exe", "vrserver.exe"].iter().any(|n| p.name().eq_ignore_ascii_case(n)))
            .map(|p| p.pid().as_u32())
            .collect()
    }

    fn ask_to_close(&self, pid: u32) -> bool {
        close_windows(pid)
    }

    fn alive(&self, pid: u32) -> bool {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        let mut system = System::new();
        let pid = Pid::from_u32(pid);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing());
        system.process(pid).is_some()
    }

    fn sleep(&self, d: Duration) {
        std::thread::sleep(d);
    }
}

/// Posts Windows' close message to `pid`'s visible top-level windows (what their close button sends); whether there was one.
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
    // SAFETY: the callback fills `pair` during this call only; posting a message to a window gone meanwhile only fails.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut pair as *mut (u32, Vec<HWND>) as isize));
        let mut any = false;
        for h in pair.1 {
            any |= PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok();
        }
        any
    }
}

#[cfg(not(windows))]
fn close_windows(_pid: u32) -> bool {
    false
}

impl Controller {
    /// All tools' Quit everything, confirmed: VRChat, then SteamVR (Windows only; nothing on another system).
    pub fn quit_everything(self: &Shared) {
        if !cfg!(windows) {
            return;
        }
        let started = self.update(|s| {
            if matches!(s.quit_all.state, State::ClosingVrchat | State::ClosingSteamVr) {
                return false;
            }
            s.quit_all = Status { state: State::ClosingVrchat, said: None };
            true
        });
        if !started {
            return;
        }
        let vrchat: Vec<u32> = {
            let view = self.view();
            let mut pids: Vec<u32> = view.vrchat.runs.iter().map(|r| r.pid).collect();
            pids.extend(view.vrchat.pid.filter(|p| !pids.contains(p)));
            pids
        };
        let ctl = self.clone();
        std::thread::Builder::new()
            .name("quit-everything".into())
            .spawn(move || {
                let here = Here { vrchat };
                let mut told = |state: State| {
                    ctl.update(|s| s.quit_all.state = state);
                };
                let outcome = run(&here, &mut told, (VRCHAT_WAIT, STEAMVR_WAIT));
                orbiters_core::log_info!("quit everything: {:?}", outcome); // i18n: not shown (a log's line)
                ctl.update(|s| s.quit_all = Status { state: State::Over, said: Some(outcome.says().to_string()) });
            })
            .or_log("a thread could not be started");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A computer of fakes: which processes run, which close when asked, after how many looks.
    #[derive(Default)]
    struct Fake {
        vrchat: Vec<u32>,
        steamvr: RefCell<Vec<u32>>,
        /// Processes that never close.
        stubborn: Vec<u32>,
        asked: RefCell<Vec<u32>>,
        gone: RefCell<Vec<u32>>,
    }

    impl Machine for Fake {
        fn vrchat(&self) -> Vec<u32> {
            self.vrchat.clone()
        }
        fn steamvr(&self) -> Vec<u32> {
            self.steamvr.borrow().iter().copied().filter(|p| !self.gone.borrow().contains(p)).collect()
        }
        fn ask_to_close(&self, pid: u32) -> bool {
            self.asked.borrow_mut().push(pid);
            if !self.stubborn.contains(&pid) {
                self.gone.borrow_mut().push(pid);
            }
            true
        }
        fn alive(&self, pid: u32) -> bool {
            !self.gone.borrow().contains(&pid)
        }
        fn sleep(&self, _d: Duration) {}
    }

    fn quick() -> (Duration, Duration) {
        (Duration::from_millis(30), Duration::from_millis(30))
    }

    /// VRChat first, then SteamVR, each asked to close (never killed), and the steps told in order.
    #[test]
    fn vrchat_closes_first_then_steamvr() {
        let fake = Fake { vrchat: vec![10, 11], steamvr: RefCell::new(vec![20, 21]), ..Default::default() };
        let mut steps = Vec::new();
        assert_eq!(run(&fake, &mut |s| steps.push(s), quick()), Outcome::Done);
        assert_eq!(*fake.asked.borrow(), vec![10, 11, 20, 21]);
        assert_eq!(steps, vec![State::ClosingVrchat, State::ClosingSteamVr]);
    }

    /// A VRChat that does not close: SteamVR is left alone, and the person is told what to do.
    #[test]
    fn a_vrchat_that_stays_leaves_steamvr_running() {
        let fake = Fake { vrchat: vec![10], steamvr: RefCell::new(vec![20]), stubborn: vec![10], ..Default::default() };
        assert_eq!(run(&fake, &mut |_| {}, quick()), Outcome::VrchatStayed);
        assert_eq!(*fake.asked.borrow(), vec![10], "SteamVR never asked");
        assert!(Outcome::VrchatStayed.says().contains("SteamVR was left running"));
    }

    #[test]
    fn a_steamvr_that_stays_is_said() {
        let fake = Fake { vrchat: vec![10], steamvr: RefCell::new(vec![20]), stubborn: vec![20], ..Default::default() };
        assert_eq!(run(&fake, &mut |_| {}, quick()), Outcome::SteamVrStayed);
        // SteamVR alone (VRChat already closed): only SteamVR.
        let fake = Fake { steamvr: RefCell::new(vec![20]), ..Default::default() };
        let mut steps = Vec::new();
        assert_eq!(run(&fake, &mut |s| steps.push(s), quick()), Outcome::Done);
        assert_eq!(steps, vec![State::ClosingSteamVr]);
        assert_eq!(run(&Fake::default(), &mut |_| {}, quick()), Outcome::Nothing);
    }
}
