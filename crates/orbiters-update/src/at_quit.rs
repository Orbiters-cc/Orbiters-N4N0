//! An update installed once the person has quit the app (batch 1236): what the setup that installs it, the app that quits and
//! an app started again meanwhile say to each other, by two events of this Windows session.
//!
//! - They exist while a setup started at a Quit works: [`AtWork`] makes them first of all, and the app that quits leaves only
//!   once they are there ([`at_work`]).
//! - An app started meanwhile would hold the files being replaced: it asks to be opened afterwards ([`ask`]) and leaves at
//!   once. The setup then starts the new version when it is done.

use std::io;
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateEventW, OpenEventW, SetEvent, WaitForSingleObject, EVENT_MODIFY_STATE};

/// The setup's argument: it was started by the app the person just quit.
pub const ARGUMENT: &str = "--at-quit";

/// How the app is to open once the setup is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Open {
    /// With its window: the person started it.
    Window,
    /// In the tray: Windows or SteamVR did.
    Tray,
}

/// The event asking for `open`; a test's account sandbox has its own, which never meets the person's.
fn name(open: Open, sandbox: Option<&std::path::Path>) -> String {
    let what = match open {
        Open::Window => "OpenAfterUpdate", // i18n: not shown (a name of the app's own, never read by a person)
        Open::Tray => "TrayAfterUpdate",   // i18n: not shown (a name of the app's own, never read by a person)
    };
    let own = sandbox.map_or_else(String::new, |folder| {
        // FNV-1a of the folder, as the app's single instance names a sandbox's.
        let hash = folder.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        format!(".sandbox-{hash:016x}") // i18n: not shown (a name of the app's own, never read by a person)
    });
    format!("Local\\OrbitersDesktop.{what}{own}") // i18n: not shown (a name of the app's own, never read by a person)
}

struct Event(HANDLE);

// SAFETY: an event's handle may be used from any thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Event {
    /// Made, or opened when it is there; it stays set once set.
    fn made(name: &str) -> io::Result<Self> {
        // SAFETY: the name lives through the call.
        unsafe { CreateEventW(None, true, false, PCWSTR(HSTRING::from(name).as_ptr())) }.map(Self).map_err(io::Error::from)
    }

    fn open(name: &str) -> Option<Self> {
        // SAFETY: as above.
        unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(HSTRING::from(name).as_ptr())) }.map(Self).ok()
    }

    fn is_set(&self) -> bool {
        // SAFETY: our own handle, looked at without waiting.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

/// A setup started at a Quit, for as long as this is kept.
pub struct AtWork {
    window: Event,
    tray: Event,
}

impl AtWork {
    pub fn begin() -> io::Result<Self> {
        Self::begin_in(crate::setup_sandbox().as_deref())
    }

    fn begin_in(sandbox: Option<&std::path::Path>) -> io::Result<Self> {
        // The window's last: an app that finds it finds both.
        let tray = Event::made(&name(Open::Tray, sandbox))?;
        Ok(Self { window: Event::made(&name(Open::Window, sandbox))?, tray })
    }

    /// Whether the app was started meanwhile, and how it is to open: its window, if anyone asked for it.
    pub fn asked(&self) -> Option<Open> {
        match (self.window.is_set(), self.tray.is_set()) {
            (true, _) => Some(Open::Window),
            (false, true) => Some(Open::Tray),
            (false, false) => None,
        }
    }

    /// The setup is done: an app started from here on runs. What was asked until now.
    pub fn over(self) -> Option<Open> {
        self.asked()
    }
}

/// Whether a setup started at a Quit works now.
pub fn at_work() -> bool {
    at_work_in(crate::setup_sandbox().as_deref())
}

fn at_work_in(sandbox: Option<&std::path::Path>) -> bool {
    Event::open(&name(Open::Window, sandbox)).is_some()
}

/// Asks the setup at work to open the app once it is done; false when there is none.
pub fn ask(open: Open) -> bool {
    ask_in(open, crate::setup_sandbox().as_deref())
}

fn ask_in(open: Open, sandbox: Option<&std::path::Path>) -> bool {
    // SAFETY: our own handle.
    Event::open(&name(open, sandbox)).is_some_and(|event| unsafe { SetEvent(event.0) }.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app started while the setup works is opened once it is done, with its window if anyone wanted it; with no setup at
    /// work nothing is asked, and the app runs as ever.
    #[test]
    fn an_app_started_while_the_setup_works_is_opened_after_it() {
        let of = std::env::temp_dir().join(format!("orbiters-at-quit-{}", std::process::id()));
        let of = Some(of.as_path());
        assert!(!at_work_in(of) && !ask_in(Open::Window, of) && !ask_in(Open::Tray, of), "no setup at work");
        let setup = AtWork::begin_in(of).unwrap();
        assert!(at_work_in(of));
        assert_eq!(setup.asked(), None, "nobody started the app: it stays closed");
        assert!(ask_in(Open::Tray, of));
        assert_eq!(setup.asked(), Some(Open::Tray));
        assert!(ask_in(Open::Window, of));
        assert_eq!(setup.asked(), Some(Open::Window), "the person wants its window, SteamVR's start or not");
        assert_eq!(setup.over(), Some(Open::Window));
        assert!(!at_work_in(of) && !ask_in(Open::Window, of), "the version it starts finds no setup and runs");
        assert_eq!(AtWork::begin_in(of).unwrap().asked(), None, "the next one starts with nothing asked");
    }

    #[test]
    fn a_sandbox_never_meets_the_person_s_setup() {
        let (one, other) = (std::path::Path::new(r"C:\one"), std::path::Path::new(r"C:\other"));
        assert_eq!(name(Open::Window, None), r"Local\OrbitersDesktop.OpenAfterUpdate");
        assert_ne!(name(Open::Window, None), name(Open::Tray, None));
        assert_ne!(name(Open::Window, Some(one)), name(Open::Window, None));
        assert_ne!(name(Open::Window, Some(one)), name(Open::Window, Some(other)));
    }
}
