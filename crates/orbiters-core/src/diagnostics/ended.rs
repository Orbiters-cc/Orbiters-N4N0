//! Why a run of the service ended without quitting (batch 1214). Production report 484 (13 runs of 6 people over five
//! days) said only "it crashed, or it was ended from outside", with the last lines of the log: nobody could tell a crash
//! from a kill. What the next start says now, each from what the run itself left:
//!
//! - a crash Windows was about to end it for (an exception nobody handled: an access violation in a driver's DLL, a
//!   stack overflow): its code and the module it happened in, with the offset there ([`install_crash_note`], written
//!   from the top-level exception filter without allocating);
//! - a panic: the crash record the panic hook wrote for that run (its place in the source);
//! - otherwise how long it ran, its last sign of life (the mark is rewritten every [`ALIVE_EVERY`]) and its memory then,
//!   and whether it was the installed app or a copy elsewhere (a test instance, a build folder): then it was ended from
//!   outside, or hung and was ended.
//!
//! A run that Windows ended with its sign-in or its start is not reported at all ([`super::ended_badly`]).

use std::path::Path;
use std::time::Duration;

/// The note a crash leaves beside the run's mark.
pub(crate) const CRASH_NOTE: &str = "service-crash.txt";
/// How often the run's mark says it is alive.
pub(crate) const ALIVE_EVERY: Duration = Duration::from_secs(60);

/// What the next start's report of a run that ended without quitting says: its message (the issue's title, grouped by
/// cause) and its facts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Why {
    pub message: String,
    pub facts: String,
}

/// The panic of that run, from its crash record: its place in the source and its words (the source's own, or withheld).
pub(crate) struct Panic<'a> {
    pub place: &'a str,
    pub message: &'a str,
}

/// The report of `before`, a run that ended without quitting, seen at `now` (seconds since 1970), with the crash note
/// it left and its panic, if any.
pub(crate) fn why(before: &super::Running, crash: Option<&str>, panic: Option<Panic<'_>>, now: i64) -> Why {
    let message = match (crash, &panic) {
        (Some(crash), _) => format!("The previous run of the app crashed: {crash}."), // i18n: not shown (a report)
        (None, Some(panic)) => format!("The previous run of the app ended after a panic at {}: {}", panic.place, panic.message), // i18n: not shown (a report)
        // Nothing of its own: ended from outside (Task Manager, a script, an installer), or it hung and was ended.
        (None, None) => "The previous run of the app ended without quitting: no crash and no panic was seen, so it was ended from outside or hung.".into(), // i18n: not shown (a report)
    };
    let mut facts = vec!["service · the previous run's mark was still there at this start".to_string()]; // i18n: not shown (a report)
    if before.alive > 0 {
        facts.push(format!("its last sign of life {} after it started, {} before this start", span(before.alive - before.started), span(now - before.alive))); // i18n: not shown (a report)
    } else {
        facts.push(format!("it started {} before this start, no later sign of life", span(now - before.started))); // i18n: not shown (a report)
    }
    if let Some(mb) = before.memory_mb {
        facts.push(format!("its memory then {mb} MB")); // i18n: not shown (a report)
    }
    if let Some(installed) = before.installed {
        facts.push(format!("the installed app: {}", if installed { "yes" } else { "no (a copy elsewhere)" })); // i18n: not shown (a report)
    }
    Why { message, facts: facts.join(" · ") }
}

/// A duration in whole units a person reads (`3 h 12 min`, `45 s`).
fn span(seconds: i64) -> String {
    let s = seconds.max(0);
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// The crash note of the run before (and it is gone: it is that run's alone).
pub(crate) fn take_crash_note(dir: &Path) -> Option<String> {
    let path = dir.join(CRASH_NOTE);
    let text = std::fs::read_to_string(&path).ok();
    let _ = std::fs::remove_file(&path);
    let text = text?;
    // Its own words only: what the filter writes is ASCII, a line.
    let text: String = text.lines().next()?.chars().filter(|c| c.is_ascii_graphic() || *c == ' ').take(160).collect();
    (!text.is_empty()).then_some(text)
}

/// The panic of run `session` among the crash records waiting in `dir`, if one is.
pub(crate) fn panic_of(dir: &Path, session: &str) -> Option<(String, String)> {
    super::spool::crash_records(dir).iter().rev().find_map(|path| {
        let crash: super::Crash = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (crash.session == session && crash.role == "service").then(|| (crash.place, crash.message))
    })
}

/// Whether this process is the installed app's (its folder has the installer's `install.json`), not a copy elsewhere.
pub(crate) fn installed() -> Option<bool> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.parent()?.join("install.json").is_file())
}

/// The memory this process holds of its own (private bytes), in MB.
#[cfg(windows)]
pub(crate) fn memory_mb() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        cb: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        peak_paged_pool: usize,
        paged_pool: usize,
        peak_nonpaged_pool: usize,
        nonpaged_pool: usize,
        pagefile: usize,
        peak_pagefile: usize,
        private: usize,
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut Counters, cb: u32) -> i32;
    }
    let mut c = Counters { cb: std::mem::size_of::<Counters>() as u32, ..Counters::default() };
    // SAFETY: this process's pseudo-handle and a structure of ours with its size.
    (unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) } != 0).then(|| (c.private >> 20) as u64)
}

#[cfg(not(windows))]
pub(crate) fn memory_mb() -> Option<u64> {
    None
}

/// From now on an exception that would end this process (nobody handled it) leaves [`CRASH_NOTE`] in `dir`: its code,
/// the module it happened in and the offset there. Windows' own handling (its error reporting) goes on after.
#[cfg(windows)]
pub(crate) fn install_crash_note(dir: &Path) {
    crash::install(&dir.join(CRASH_NOTE));
}

#[cfg(not(windows))]
pub(crate) fn install_crash_note(_dir: &Path) {}

#[cfg(windows)]
pub(crate) mod crash {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt as _;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::OnceLock;

    #[repr(C)]
    struct ExceptionRecord {
        code: u32,
        flags: u32,
        record: *mut ExceptionRecord,
        address: *mut c_void,
        parameters: u32,
        information: [usize; 15],
    }

    #[repr(C)]
    pub(crate) struct ExceptionPointers {
        record: *mut ExceptionRecord,
        context: *mut c_void,
    }

    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn GetModuleHandleExW(flags: u32, name: *const c_void, module: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, name: *mut u16, size: u32) -> u32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, security: *const c_void, disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
        fn WriteFile(file: *mut c_void, buffer: *const u8, length: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
        fn FlushFileBuffers(file: *mut c_void) -> i32;
        fn CloseHandle(handle: *mut c_void) -> i32;
    }

    const CONTINUE_SEARCH: i32 = 0;
    const FROM_ADDRESS: u32 = 0x4;
    const UNCHANGED_REFCOUNT: u32 = 0x2;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    const NORMAL: u32 = 0x80;
    const INVALID: *mut c_void = -1isize as *mut c_void;

    /// The note's path, made once at install: nothing is allocated in the filter (the fault may be in the allocator).
    static PATH: OnceLock<Vec<u16>> = OnceLock::new();
    static PREVIOUS: AtomicUsize = AtomicUsize::new(0);
    static WRITTEN: AtomicBool = AtomicBool::new(false);

    pub(crate) fn install(path: &std::path::Path) {
        if PATH.set(path.as_os_str().encode_wide().chain([0]).collect()).is_err() {
            return;
        }
        // SAFETY: a function that lives as long as the process; the previous filter is kept and called after ours.
        let previous = unsafe { SetUnhandledExceptionFilter(Some(unhandled)) };
        PREVIOUS.store(previous.map_or(0, |f| f as usize), Ordering::SeqCst);
    }

    /// A line of fixed room, written without allocating.
    struct Line {
        bytes: [u8; 200],
        len: usize,
    }

    impl Line {
        fn push(&mut self, s: &[u8]) {
            for &b in s {
                if self.len < self.bytes.len() {
                    self.bytes[self.len] = b;
                    self.len += 1;
                }
            }
        }

        fn hex(&mut self, value: usize, digits: usize) {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let shown = (1..=16).rev().find(|d| value >> ((d - 1) * 4) != 0).unwrap_or(1).max(digits);
            for d in (0..shown).rev() {
                self.push(&[HEX[(value >> (d * 4)) & 0xF]]);
            }
        }
    }

    unsafe extern "system" fn unhandled(info: *mut ExceptionPointers) -> i32 {
        if !WRITTEN.swap(true, Ordering::SeqCst) {
            // SAFETY: Windows hands the filter the exception's record.
            unsafe { note(info) };
        }
        match PREVIOUS.load(Ordering::SeqCst) {
            0 => CONTINUE_SEARCH,
            // SAFETY: the filter that was there before ours, a function of the process.
            previous => unsafe { std::mem::transmute::<usize, Filter>(previous)(info) },
        }
    }

    /// `exception 0xC0000005 in d3d11.dll at +0x1A2B3`: the module's file name alone (never its folder).
    unsafe fn note(info: *mut ExceptionPointers) {
        let Some(path) = PATH.get() else { return };
        let mut line = Line { bytes: [0; 200], len: 0 };
        // SAFETY: the pointers Windows gave, checked for null.
        let (code, address) = unsafe {
            let record = if info.is_null() { std::ptr::null_mut() } else { (*info).record };
            if record.is_null() { (0, 0) } else { ((*record).code, (*record).address as usize) }
        };
        line.push(b"exception 0x");
        line.hex(code as usize, 8);
        let mut module = std::ptr::null_mut();
        // SAFETY: an address and an out pointer of ours; the module is not kept.
        if address != 0 && unsafe { GetModuleHandleExW(FROM_ADDRESS | UNCHANGED_REFCOUNT, address as *const c_void, &mut module) } != 0 {
            let mut name = [0u16; 260];
            // SAFETY: a buffer of ours with its size.
            let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) } as usize;
            let name = &name[..n.min(name.len())];
            let base = name.iter().rposition(|&c| c == u16::from(b'\\') || c == u16::from(b'/')).map_or(0, |i| i + 1);
            line.push(b" in ");
            for &c in name[base..].iter().take(64) {
                let c = u8::try_from(c).ok().filter(|c| c.is_ascii_graphic()).unwrap_or(b'?');
                line.push(&[c]);
            }
            line.push(b" at +0x");
            line.hex(address - module as usize, 1);
        } else {
            line.push(b" in no module");
        }
        line.push(b"\n");
        // SAFETY: the note's path, NUL-ended; a handle of ours, closed.
        unsafe {
            let file = CreateFileW(path.as_ptr(), GENERIC_WRITE, 0, std::ptr::null(), CREATE_ALWAYS, NORMAL, std::ptr::null_mut());
            if file.is_null() || file == INVALID {
                return;
            }
            let mut written = 0;
            WriteFile(file, line.bytes.as_ptr(), line.len as u32, &mut written, std::ptr::null_mut());
            FlushFileBuffers(file);
            CloseHandle(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(alive: i64) -> super::super::Running {
        super::super::Running {
            session: "old".into(),
            version: "1".into(),
            started: 10_000,
            boot: 500,
            logon: None,
            alive,
            memory_mb: Some(812),
            installed: Some(false),
        }
    }

    /// Production 484: every report said "it crashed, or it was ended from outside". Each cause is its own now.
    #[test]
    fn the_report_says_how_the_run_ended() {
        let crashed = why(&run(10_000 + 3 * 3600 + 120), Some("exception 0xC0000005 in d3d11.dll at +0x1A2B3"), None, 10_000 + 3 * 3600 + 160);
        assert_eq!(crashed.message, "The previous run of the app crashed: exception 0xC0000005 in d3d11.dll at +0x1A2B3.");
        assert_eq!(
            crashed.facts,
            "service · the previous run's mark was still there at this start · its last sign of life 3 h 2 min after it started, 40 s before this start · its memory then 812 MB · the installed app: no (a copy elsewhere)"
        );
        let panicked = why(&run(10_100), None, Some(Panic { place: "orbiters-desktop/src/service.rs:12", message: "called `Option::unwrap()` on a `None` value" }), 20_000);
        assert!(panicked.message.starts_with("The previous run of the app ended after a panic at orbiters-desktop/src/service.rs:12"), "{}", panicked.message);
        let killed = why(&run(0), None, None, 10_045);
        assert!(killed.message.contains("no crash and no panic was seen"), "{}", killed.message);
        assert!(killed.facts.contains("it started 45 s before this start, no later sign of life"), "{}", killed.facts);
    }

    #[test]
    fn the_crash_note_is_read_once_and_kept_to_its_words() {
        let dir = std::env::temp_dir().join(format!("orbiters-ended-note-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join(CRASH_NOTE), "exception 0xC00000FD in orbiters-desktop.exe at +0x12\nmore\u{1}").unwrap();
        assert_eq!(take_crash_note(&dir).as_deref(), Some("exception 0xC00000FD in orbiters-desktop.exe at +0x12"));
        assert_eq!(take_crash_note(&dir), None, "that run's alone");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The filter, in a process of its own that dies of an exception nobody handles: it leaves the note.
    #[cfg(windows)]
    #[test]
    fn an_unhandled_exception_leaves_its_code_and_module() {
        let dir = std::env::temp_dir().join(format!("orbiters-ended-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "diagnostics::ended::tests::crashing_child", "--ignored", "--nocapture", "--test-threads=1"])
            .env("ORBITERS_TEST_CRASH_DIR", &dir)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success());
        let note = take_crash_note(&dir).expect("the crash note");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(note.starts_with("exception 0xE04F5242 in "), "{note}");
        assert!(note.to_ascii_lowercase().contains("kernelbase.dll at +0x"), "{note}");
    }

    /// The child of the test above: installs the filter and raises an exception nobody handles.
    #[cfg(windows)]
    #[test]
    #[ignore = "run by an_unhandled_exception_leaves_its_code_and_module in a process of its own"]
    fn crashing_child() {
        #[link(name = "kernel32")]
        extern "system" {
            fn RaiseException(code: u32, flags: u32, count: u32, arguments: *const usize);
            fn SetErrorMode(mode: u32) -> u32;
        }
        let Some(dir) = std::env::var_os("ORBITERS_TEST_CRASH_DIR") else { return };
        // No Windows Error Reporting dialog on the screen for a test's crash.
        // SAFETY: this process's own error mode.
        unsafe { SetErrorMode(0x0001 | 0x0002) };
        install_crash_note(std::path::Path::new(&dir));
        // SAFETY: an exception of the test's own; nothing handles it and the process ends.
        unsafe { RaiseException(0xE04F_5242, 1, 0, std::ptr::null()) };
    }
}
