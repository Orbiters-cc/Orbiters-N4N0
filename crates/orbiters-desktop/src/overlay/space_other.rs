//! Space Calibrator, or a fork of it, turned off from VR settings and on again (batch 1235). What is changed, and where, is in
//! `docs/vr-space.md`: SteamVR's own two switches of it (its driver's, its app's start) and nothing of its files. What the
//! switches were is written down before they are touched, so that turning it on again puts back what there was, in a later
//! session too.

use super::walk::is_calibrator;
use crate::vr_space::Other;
use orbiters_openvr as vr;
use serde::{Deserialize, Serialize};
use std::ffi::CString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Asked to close, a program has this long.
const CLOSES: Duration = Duration::from_secs(4);
const EVERY: Duration = Duration::from_secs(1);

/// SteamVR's switches and Windows' programs: the real ones, or a test's.
pub trait Switches {
    /// The drivers SteamVR has, and which are on.
    fn drivers(&self) -> Vec<(String, bool)>;
    /// The driver's own switch in SteamVR's settings; `None` where it was never touched.
    fn driver_switch(&self, name: &str) -> Option<bool>;
    fn set_driver_switch(&mut self, name: &str, on: Option<bool>) -> bool;
    /// The applications SteamVR knows.
    fn apps(&self) -> Vec<String>;
    fn starts(&self, key: &str) -> bool;
    fn set_starts(&mut self, key: &str, on: bool) -> bool;
    /// Its process, while it runs.
    fn process(&self, key: &str) -> Option<u32>;
    fn close(&mut self, pid: u32);
    fn end(&mut self, pid: u32) -> bool;
    fn launch(&mut self, key: &str) -> bool;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Driver {
    name: String,
    /// SteamVR's switch of it as it was.
    was: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct App {
    key: String,
    started: bool,
    ran: bool,
}

/// What there was before it was turned off.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Before {
    drivers: Vec<Driver>,
    apps: Vec<App>,
}

#[derive(Default)]
pub struct OtherSpace {
    path: Option<PathBuf>,
    before: Option<Before>,
    is: Other,
    looked: Option<Instant>,
    /// Asked to close, and since when.
    closing: Vec<(String, u32, Instant)>,
    /// Its driver was loaded with this SteamVR.
    loaded: bool,
    /// The next start of SteamVR loads it.
    waits: bool,
    refused: bool,
}

impl OtherSpace {
    pub fn new(path: Option<PathBuf>) -> Self {
        let before = path.as_deref().and_then(|p| serde_json::from_slice(&std::fs::read(p).ok()?).ok());
        Self { path, before, ..Default::default() }
    }

    /// The overlay's turn: what was asked, and what there is now.
    pub fn turn(&mut self, s: &mut impl Switches, off: Option<bool>, now: Instant) -> Other {
        match off {
            Some(true) => self.turn_off(s, now),
            Some(false) => self.turn_on(s),
            None if self.looked.is_some_and(|t| now.saturating_duration_since(t) < EVERY) => return self.is,
            None => {}
        }
        self.looked = Some(now);
        self.closing.retain(|(key, pid, since)| match s.process(key) {
            Some(is) if is == *pid => {
                if now.saturating_duration_since(*since) >= CLOSES {
                    if !s.end(*pid) {
                        self.refused = true;
                    }
                    return false;
                }
                true
            }
            _ => false,
        });
        let on = s.drivers().iter().any(|(name, on)| *on && is_calibrator(name) && s.driver_switch(name) != Some(false));
        if on && self.before.is_none() && !self.waits {
            self.loaded = true;
        }
        if on && self.before.is_some() {
            // Turned on again in SteamVR itself: what was written down is no more.
            self.forget();
        }
        self.is = match (on, &self.before) {
            _ if self.waits => Other::Waits,
            (true, _) if self.refused => Other::Refused,
            (true, _) => Other::On,
            (false, Some(_)) => Other::Off,
            (false, None) => Other::None,
        };
        self.is
    }

    fn turn_off(&mut self, s: &mut impl Switches, now: Instant) {
        self.refused = false;
        let drivers: Vec<Driver> = s.drivers().into_iter().filter(|(name, on)| (*on || self.waits) && is_calibrator(name)).map(|(name, _)| Driver { was: s.driver_switch(&name), name }).collect();
        if drivers.is_empty() {
            return;
        }
        let apps = s.apps().into_iter().filter(|key| is_calibrator(key)).map(|key| App { started: s.starts(&key), ran: s.process(&key).is_some(), key }).collect();
        let before = Before { drivers, apps };
        // Without a way back it is left as it is.
        if !self.write(&before) {
            self.refused = true;
            return;
        }
        let mut done = Vec::new();
        for d in &before.drivers {
            if !s.set_driver_switch(&d.name, Some(false)) {
                done.iter().for_each(|d: &&Driver| {
                    s.set_driver_switch(&d.name, d.was);
                });
                self.refused = true;
                self.forget();
                return;
            }
            done.push(d);
        }
        for app in &before.apps {
            if app.started {
                s.set_starts(&app.key, false);
            }
            if let Some(pid) = s.process(&app.key) {
                s.close(pid);
                self.closing.push((app.key.clone(), pid, now));
            }
        }
        self.waits = false;
        self.before = Some(before);
    }

    fn turn_on(&mut self, s: &mut impl Switches) {
        let Some(before) = self.before.take() else { return };
        let ok = before.drivers.iter().fold(true, |ok, d| s.set_driver_switch(&d.name, d.was) && ok);
        if !ok {
            self.before = Some(before);
            return;
        }
        self.waits = !self.loaded;
        for app in &before.apps {
            if app.started {
                s.set_starts(&app.key, true);
            }
            // Without its driver it only says that it has none.
            if app.ran && self.loaded {
                s.launch(&app.key);
            }
        }
        self.closing.clear();
        self.forget();
    }

    fn write(&self, before: &Before) -> bool {
        let Some(path) = &self.path else { return true };
        serde_json::to_vec_pretty(before)
            .map_err(std::io::Error::other)
            .and_then(|bytes| orbiters_core::write_atomic(path, &bytes))
            .map_err(|e| log_warn!("how Space Calibrator was set was not written down, so it stays as it is: {e}", e = e)) // i18n: not shown (the log)
            .is_ok()
    }

    fn forget(&mut self) {
        self.before = None;
        if let Some(path) = &self.path {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// SteamVR's own, and Windows'.
pub struct Real<'a>(pub &'a vr::Client);

/// In the VR sandbox, a stand-in is what there is of it: the person's own calibrator is never touched by a test. Its driver is
/// a name with switches of its own; its program, one the test started.
const STAND_IN: &str = "standin_spacecalibrator"; // i18n: not shown (a driver's name)

fn stand_in() -> bool {
    std::env::var_os("ORBITERS_SANDBOX_LOGS").is_some_and(|logs| PathBuf::from(logs).join("stand-in-calibrator.on").is_file())
}

fn section(name: &str) -> Option<CString> {
    CString::new(format!("driver_{name}")).ok() // i18n: not shown (SteamVR's settings)
}

impl Switches for Real<'_> {
    fn drivers(&self) -> Vec<(String, bool)> {
        let mut drivers = self.0.driver_names();
        if crate::steamvr_start::sandbox_test_app() {
            drivers.retain(|(name, _)| !is_calibrator(name));
            if stand_in() {
                drivers.push((STAND_IN.into(), true));
            }
        }
        drivers
    }
    fn driver_switch(&self, name: &str) -> Option<bool> {
        self.0.setting_bool(&section(name)?, c"enable")
    }
    fn set_driver_switch(&mut self, name: &str, on: Option<bool>) -> bool {
        let Some(section) = section(name) else { return false };
        match on {
            Some(on) => self.0.set_setting_bool(&section, c"enable", on),
            None => self.0.remove_setting(&section, c"enable"),
        }
    }
    fn apps(&self) -> Vec<String> {
        let mut keys = self.0.application_keys();
        if crate::steamvr_start::sandbox_test_app() {
            keys.retain(|key| !is_calibrator(key) || key.contains("standin"));
        }
        keys
    }
    fn starts(&self, key: &str) -> bool {
        self.0.application_auto_launch(key)
    }
    fn set_starts(&mut self, key: &str, on: bool) -> bool {
        self.0.set_application_auto_launch(key, on).is_ok()
    }
    fn process(&self, key: &str) -> Option<u32> {
        self.0.application_process(key)
    }
    fn close(&mut self, pid: u32) {
        close(pid);
    }
    fn end(&mut self, pid: u32) -> bool {
        end(pid)
    }
    fn launch(&mut self, key: &str) -> bool {
        self.0.launch_overlay_application(key).is_ok()
    }
}

/// Asks each of its windows to close, the hidden ones too: a program that lives in SteamVR's dashboard shows none.
#[cfg(windows)]
fn close(pid: u32) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, PostMessageW, WM_CLOSE};
    unsafe extern "system" fn each(h: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `h` is a window the call hands over; `data` is the process' number, no pointer.
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != 0 && pid as isize == data.0 {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        windows::core::BOOL(1)
    }
    // SAFETY: the callback keeps nothing.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(pid as isize)) };
}
#[cfg(not(windows))]
fn close(_pid: u32) {}

#[cfg(windows)]
fn end(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    // SAFETY: the handle is opened and closed here; SteamVR named this process as the application's a moment ago.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let done = TerminateProcess(process, 0).is_ok();
        let _ = CloseHandle(process);
        done
    }
}
#[cfg(not(windows))]
fn end(_pid: u32) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const DRIVER: &str = "01spacecalibrator";
    const APP: &str = "someone.SpaceCalibrator";

    /// SteamVR as a table; `stubborn`: its program does not close when asked.
    #[derive(Clone, Default, Debug, PartialEq)]
    struct Table {
        drivers: Vec<String>,
        switches: BTreeMap<String, bool>,
        starts: BTreeMap<String, bool>,
        runs: BTreeMap<String, u32>,
        stubborn: bool,
        locked: bool,
        ended: usize,
    }

    impl Switches for Table {
        fn drivers(&self) -> Vec<(String, bool)> {
            self.drivers.iter().map(|d| (d.clone(), self.switches.get(d).copied().unwrap_or(true))).collect()
        }
        fn driver_switch(&self, name: &str) -> Option<bool> {
            self.switches.get(name).copied()
        }
        fn set_driver_switch(&mut self, name: &str, on: Option<bool>) -> bool {
            if self.locked {
                return false;
            }
            match on {
                Some(on) => self.switches.insert(name.into(), on),
                None => self.switches.remove(name),
            };
            true
        }
        fn apps(&self) -> Vec<String> {
            self.starts.keys().cloned().collect()
        }
        fn starts(&self, key: &str) -> bool {
            self.starts[key]
        }
        fn set_starts(&mut self, key: &str, on: bool) -> bool {
            self.starts.insert(key.into(), on);
            true
        }
        fn process(&self, key: &str) -> Option<u32> {
            self.runs.get(key).copied()
        }
        fn close(&mut self, pid: u32) {
            if !self.stubborn {
                self.runs.retain(|_, p| *p != pid);
            }
        }
        fn end(&mut self, pid: u32) -> bool {
            self.ended += 1;
            self.runs.retain(|_, p| *p != pid);
            true
        }
        fn launch(&mut self, key: &str) -> bool {
            self.runs.insert(key.into(), 77);
            true
        }
    }

    fn table() -> Table {
        Table {
            drivers: vec!["lighthouse".into(), DRIVER.into(), "orbiters".into()],
            starts: [(APP.to_string(), true), ("another.app".to_string(), true)].into(),
            runs: [(APP.to_string(), 12), ("another.app".to_string(), 13)].into(),
            ..Default::default()
        }
    }

    fn file(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("orbiters-vr-space-other-{name}-{}.json", std::process::id()))
    }

    #[test]
    fn it_is_turned_off_for_good_and_on_again_as_it_was() {
        let path = file("off");
        let (mut s, mut o, t) = (table(), OtherSpace::new(Some(path.clone())), Instant::now());
        let later = |ms| t + Duration::from_millis(ms);
        assert_eq!(o.turn(&mut s, None, t), Other::On);
        assert_eq!(o.turn(&mut s, Some(true), later(100)), Other::Off);
        assert_eq!((s.switches.get(DRIVER), s.starts[APP], s.process(APP)), (Some(&false), false, None));
        assert!(s.starts["another.app"] && s.process("another.app").is_some() && s.switches.len() == 1, "nothing else is touched: {s:?}");
        assert!(path.exists() && s.ended == 0);
        // On again in the same session: as it was, its driver being there still.
        assert_eq!(o.turn(&mut s, Some(false), later(2000)), Other::On);
        assert!(!path.exists());
        assert_eq!((s.switches.get(DRIVER), s.starts[APP], s.process(APP)), (None, true, Some(77)));
    }

    #[test]
    fn a_later_session_can_turn_it_on_for_the_next_start() {
        let path = file("later");
        let (mut s, t) = (table(), Instant::now());
        s.switches.insert(DRIVER.into(), true);
        OtherSpace::new(Some(path.clone())).turn(&mut s, Some(true), t);
        let mut o = OtherSpace::new(Some(path.clone()));
        assert_eq!(o.turn(&mut s, None, t), Other::Off);
        assert_eq!(o.turn(&mut s, Some(false), t + Duration::from_secs(1)), Other::Waits);
        assert_eq!((s.switches.get(DRIVER), s.starts[APP], s.process(APP)), (Some(&true), true, None), "without its driver it is not started");
        assert_eq!(o.turn(&mut s, None, t + Duration::from_secs(3)), Other::Waits);
        // Off again before that start.
        assert_eq!(o.turn(&mut s, Some(true), t + Duration::from_secs(5)), Other::Off);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_program_that_does_not_close_is_ended_and_one_turned_on_in_steamvr_is_believed() {
        let path = file("stubborn");
        let (mut s, mut o, t) = (Table { stubborn: true, ..table() }, OtherSpace::new(Some(path.clone())), Instant::now());
        let later = |s| t + Duration::from_secs(s);
        o.turn(&mut s, Some(true), t);
        o.turn(&mut s, None, later(2));
        assert_eq!((s.ended, s.process(APP)), (0, Some(12)), "it has a moment to save");
        o.turn(&mut s, None, later(5));
        assert_eq!((s.ended, s.process(APP)), (1, None));
        s.switches.insert(DRIVER.into(), true);
        assert_eq!(o.turn(&mut s, None, later(7)), Other::On);
        assert!(!path.exists());
    }

    #[test]
    fn what_cannot_be_put_back_or_is_refused_changes_nothing() {
        let before = table();
        let t = Instant::now();
        // The file cannot be written.
        let mut s = before.clone();
        let mut o = OtherSpace::new(Some(std::env::temp_dir().join("orbiters-no-such-folder").join("\0").join("x.json")));
        assert_eq!(o.turn(&mut s, Some(true), t), Other::Refused);
        assert_eq!(s, before);
        // SteamVR does not take the switch.
        let path = file("refused");
        let mut s = Table { locked: true, ..before.clone() };
        assert_eq!(OtherSpace::new(Some(path.clone())).turn(&mut s, Some(true), t), Other::Refused);
        assert_eq!(s, Table { locked: true, ..before });
        assert!(!path.exists());
        // None there: nothing to turn off, nothing to say.
        let mut s = Table { drivers: vec!["lighthouse".into()], ..table() };
        assert_eq!(OtherSpace::new(None).turn(&mut s, Some(true), t), Other::None);
        assert!(s.starts[APP]);
    }
}
