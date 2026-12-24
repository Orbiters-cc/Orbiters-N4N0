//! VRChat's log read quickly for its menus, while a headset is on (batch 1235).
//!
//! The app reads the log about once a second, for everything. What it says of the Main Menu decides whether our parts may show at all, and a second over it
//! is a second of ours standing where nobody asked: this reads the same file five times a second, on a thread of its own, for as long as someone asks
//! ([`MenuLog::read`]), and says between which two reads each word came. The line's own time is a whole second.

use orbiters_core::vrchat_log::{HeldStill, LogWatcher, MainMenu};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(200);
/// Nobody asked for this long: the file is let go, and read again from the start of VRChat's run when someone does.
const LET_GO: Duration = Duration::from_secs(20);

/// What the log says, as last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    pub main_menu: MainMenu,
    pub held_still: HeldStill,
    /// The read before the one that brought the last change of each: it was written after this.
    pub main_menu_after: Option<Instant>,
    pub held_still_after: Option<Instant>,
}

#[derive(Default)]
struct Shared {
    path: Option<PathBuf>,
    asked: Option<Instant>,
    said: Option<Said>,
}

#[derive(Default)]
pub struct MenuLog {
    shared: Option<Arc<Mutex<Shared>>>,
}

impl MenuLog {
    /// What the log at `path` says now; `None` until it was read to its end. The first call starts the reading.
    pub fn read(&mut self, path: Option<&Path>, now: Instant) -> Option<Said> {
        use orbiters_core::locks::Locked;
        let path = path?;
        let shared = self.shared.get_or_insert_with(|| {
            let shared = Arc::new(Mutex::new(Shared::default()));
            let weak = Arc::downgrade(&shared);
            let _ = std::thread::Builder::new().name("orbit-menu-log".into()).spawn(move || follow(&weak));
            shared
        });
        let mut shared = shared.locked();
        shared.asked = Some(now);
        if shared.path.as_deref() != Some(path) {
            (shared.path, shared.said) = (Some(path.to_path_buf()), None);
        }
        shared.said.clone()
    }
}

/// Until the last [`MenuLog`] is gone.
fn follow(shared: &Weak<Mutex<Shared>>) {
    use orbiters_core::locks::Locked;
    let mut log: Option<(PathBuf, LogWatcher, Said, Instant)> = None;
    loop {
        let Some(shared) = shared.upgrade() else { return };
        let (path, wanted) = {
            let s = shared.locked();
            (s.path.clone(), s.asked.is_some_and(|t| t.elapsed() < LET_GO))
        };
        match path.filter(|_| wanted) {
            None => {
                log = None;
                shared.locked().said = None;
            }
            Some(path) => {
                if log.as_ref().is_none_or(|(p, ..)| *p != path) {
                    log = Some((path.clone(), LogWatcher::of_file(path.clone()), Said::default(), Instant::now()));
                }
                if let Some((_, watcher, said, before)) = log.as_mut() {
                    let now = Instant::now();
                    watcher.poll();
                    step(said, &watcher.state.main_menu, &watcher.state.held_still, *before);
                    *before = now;
                    let mut s = shared.locked();
                    if watcher.caught_up() && s.path.as_ref() == Some(&path) {
                        s.said = Some(said.clone());
                    }
                }
            }
        }
        drop(shared);
        std::thread::sleep(EVERY);
    }
}

/// `said` brought up to what was just read, the read before it at `before`.
fn step(said: &mut Said, main_menu: &MainMenu, held_still: &HeldStill, before: Instant) {
    if said.main_menu != *main_menu {
        if said.main_menu.changes != main_menu.changes {
            said.main_menu_after = Some(before);
        }
        said.main_menu = main_menu.clone();
    }
    if said.held_still != *held_still {
        if said.held_still.changes != held_still.changes {
            said.held_still_after = Some(before);
        }
        said.held_still = held_still.clone();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_line_is_known_within_two_reads_and_between_which() {
        let dir = std::env::temp_dir().join(format!("orbiters-menu-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("output_log_test.txt");
        let mut file = std::fs::File::create(&path).unwrap();
        writeln!(file, "2026.12.23 12:49:00 Debug      -  [Behaviour] Spawning players").unwrap();
        let mut log = MenuLog::default();
        let wait = |log: &mut MenuLog, done: &dyn Fn(&Said) -> bool| {
            let from = Instant::now();
            loop {
                if let Some(said) = log.read(Some(&path), Instant::now()).filter(|s| done(s)) {
                    return said;
                }
                assert!(from.elapsed() < Duration::from_secs(20), "never read");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        assert!(!wait(&mut log, &|_| true).held_still.still);
        let written = Instant::now();
        writeln!(file, "2026.12.23 12:49:12 Debug      -  [VRCVrIkController] [IK Debug Log] Immobile status changed to: True").unwrap();
        let said = wait(&mut log, &|s| s.held_still.still);
        assert!(said.held_still_after.unwrap() <= Instant::now() && said.main_menu_after.is_none());
        assert!(written.elapsed() < Duration::from_secs(5));
        drop(log);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
