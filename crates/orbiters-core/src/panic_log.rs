//! Panics written down. Release builds have no console (`windows_subsystem = "windows"`), so a thread that panics in
//! the tray service, the window or the overlay would die without a trace while the rest runs on half working. With
//! [`install`] called first thing in `main`, every process of the app notes each panic, on any thread, in
//! `%LOCALAPPDATA%/Orbiters/logs` ([`crate::paths::logs_dir`]): when, which process and thread, the message, where,
//! and the backtrace. The standard hook still runs after it (stderr, which a worker's parent reads as its log).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

use crate::locks::*;

/// A log is set aside as `<name>.old.log` once it grows past this, so a process's notes take at most twice it.
const MAX_LOG: u64 = 1 << 20;

/// Notes every panic of this process in [`crate::paths::logs_dir`], then lets the standard hook report it as usual.
pub fn install() {
    install_in(crate::paths::logs_dir());
}

/// [`install`], the notes going to `dir` (tests).
pub fn install_in(dir: PathBuf) {
    let process = process_name();
    let role = std::env::args().nth(1).filter(|a| a.starts_with("--") || !a.contains(['/', '\\']));
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The consent this panic is collected under, first, before anything slow (second look D): off now, nothing of it is a
        // diagnostic's, whatever happens while its backtrace is made.
        let consent = crate::diagnostics::panic_consent();
        let thread = std::thread::current();
        let message = info.payload_as_str().unwrap_or("(a value that is not text)");
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_else(|| "an unknown place".into()); // i18n: not shown (a log line)
        let places = crate::diagnostics::places();
        let backtrace_text = std::backtrace::Backtrace::force_capture().to_string();
        // A crash record for Orbiters, at once (the process may be dying): sent by the service, now or at its next start. Its
        // words only when they are a text of the source; a message made while running may hold anything.
        let static_message = info.payload().downcast_ref::<&'static str>().copied();
        let refused = crate::threads::refused(message);
        if !started_again(thread.name(), &location) {
            crate::diagnostics::panicked(consent, thread.name().unwrap_or("unnamed"), static_message.or(refused.as_deref()), &location, &places, &backtrace_text);
        }
        crate::app_log::panicked(info.location());
        ring(thread.name().unwrap_or("unnamed"));
        let who = match &role {
            Some(role) => format!("{process} {role}"),
            None => process.clone(),
        };
        let note = note(&crate::now_utc_iso(), &who, thread.name().unwrap_or("unnamed"), message, &location, &format!("{places}{backtrace_text}"));
        if let Err(e) = append(&dir, &process, &note) {
            eprintln!("the panic below could not be noted in {}: {e}", dir.display());
        }
        previous(info);
    }));
}

/// Whether nobody loses anything by this panic, noted here and reported nowhere: mio's poll, after a socket Windows refused once,
/// ends the network browser's thread at its next turn (production 59903), and both of its owners start a new one
/// ([`crate::osc::OscService::keep_discovery`], [`crate::lan::LanBrowser`]).
fn started_again(thread: Option<&str>, location: &str) -> bool {
    thread == Some("mDNS_daemon") && location.replace('\\', "/").contains("/sys/windows/selector.rs") // i18n: not shown (a thread and a file)
}

/// Rung each time a thread of one name panics ([`bell`]).
#[derive(Default)]
pub struct Bell {
    rung: Mutex<bool>,
    ring: Condvar,
}

impl Bell {
    /// Waits for it at most `wait`; whether it rang (since the last time this said so).
    pub fn heard(&self, wait: Duration) -> bool {
        let rung = self.rung.locked();
        let mut rung = self.ring.wait_timeout_while_locked(rung, wait, |rung| !*rung).0;
        std::mem::take(&mut *rung)
    }

    pub fn ring(&self) {
        *self.rung.locked() = true;
        self.ring.notify_all();
    }
}

static BELLS: Mutex<Vec<(&'static str, Weak<Bell>)>> = Mutex::new(Vec::new());

/// A bell for the threads named `thread`: a runtime whose only worker died says nothing itself, so its owner listens here
/// and looks. It rings no more once it is dropped.
pub fn bell(thread: &'static str) -> Arc<Bell> {
    let bell = Arc::new(Bell::default());
    let mut bells = BELLS.locked();
    bells.retain(|(_, b)| b.strong_count() > 0);
    bells.push((thread, Arc::downgrade(&bell)));
    bell
}

/// Tests (of other crates too): as after a panic of `thread`.
pub fn ring_for_tests(thread: &str) {
    ring(thread);
}

/// From the panic's hook: never waits (whoever panicked may hold anything).
fn ring(thread: &str) {
    let Ok(bells) = BELLS.try_lock() else { return };
    let rung: Vec<_> = bells.iter().filter(|(name, _)| *name == thread).filter_map(|(_, b)| b.upgrade()).collect();
    drop(bells);
    for bell in rung {
        if let Ok(mut rung) = bell.rung.try_lock() {
            *rung = true;
        }
        bell.ring.notify_all();
    }
}

/// The executable's name without its extension (`orbiters-desktop`): one log per program.
fn process_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .map(|name| crate::safe_file_name(&name))
        .unwrap_or_else(|| "orbiters".into())
}

/// One panic as it is noted.
fn note(at: &str, who: &str, thread: &str, message: &str, location: &str, backtrace: &str) -> String {
    format!("{at} {who} (process {}), thread '{thread}' panicked at {location}:\n{message}\n{backtrace}\n\n", std::process::id())
}

/// Adds `note` to `dir/<process>.log`, set aside first as `<process>.old.log` (replacing the one before) when it grew
/// past [`MAX_LOG`]. One write per note, so the notes of the window, the overlay and the service, which share the
/// program and its log, never mix.
fn append(dir: &Path, process: &str, note: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{process}.log"));
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG) {
        let _ = std::fs::rename(&path, dir.join(format!("{process}.old.log")));
    }
    std::fs::OpenOptions::new().create(true).append(true).open(&path)?.write_all(note.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_network_browsers_own_end_is_no_report() {
        let mio = r"C:\x\mio-1.2.4\src\sys\windows\selector.rs:454:9";
        assert!(started_again(Some("mDNS_daemon"), mio) && started_again(Some("mDNS_daemon"), &mio.replace('\\', "/")));
        assert!(!started_again(Some("osc-receive"), mio) && !started_again(None, mio));
        assert!(!started_again(Some("mDNS_daemon"), "src/service_daemon.rs:10:1"));
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orbiters-panics-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn notes_go_to_a_log_set_aside_when_it_grows() {
        let dir = temp("rotate");
        let first = note("2026-10-21T12:00:00Z", "orbiters-desktop --window", "osc-receive", "boom", "src/x.rs:1:2", "0: main");
        assert!(first.starts_with("2026-10-21T12:00:00Z orbiters-desktop --window (process "), "{first}");
        assert!(first.contains("thread 'osc-receive' panicked at src/x.rs:1:2:\nboom\n0: main"), "{first}");
        append(&dir, "orbiters-desktop", &first).unwrap();
        append(&dir, "orbiters-desktop", &first).unwrap();
        let log = dir.join("orbiters-desktop.log");
        assert_eq!(std::fs::read_to_string(&log).unwrap(), format!("{first}{first}"));
        // Past the limit, the log starts again and the full one is kept beside, once.
        std::fs::write(&log, vec![b'x'; MAX_LOG as usize + 1]).unwrap();
        append(&dir, "orbiters-desktop", &first).unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), first);
        assert_eq!(std::fs::metadata(dir.join("orbiters-desktop.old.log")).unwrap().len(), MAX_LOG + 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_thread_that_panics_leaves_a_note() {
        let dir = temp("hook");
        install_in(dir.clone());
        let thread = std::thread::Builder::new().name("noted".into()).spawn(|| panic!("the test panics on purpose")).unwrap();
        assert!(thread.join().is_err());
        // Back to the standard hook for the other tests.
        let _ = std::panic::take_hook();
        let log = std::fs::read_dir(&dir).unwrap().flatten().find(|e| e.file_name().to_string_lossy().ends_with(".log")).expect("a log").path();
        let text = std::fs::read_to_string(log).unwrap();
        assert!(text.contains("thread 'noted' panicked at ") && text.contains("panic_log.rs"), "{text}");
        assert!(text.contains("the test panics on purpose"), "{text}");
        std::fs::remove_dir_all(&dir).ok();
    }
}
