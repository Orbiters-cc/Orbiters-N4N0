//! What is kept of each opening of the setup, for a person to send when it does not open: a few lines in [`FILE`], which every message about it
//! names. The first is written before anything is tried, so that a setup that is ended from outside leaves one without an end. The version, the
//! time, Windows' number and how it went: nothing of the person.
//!
//! And the last word of a window's process that nothing watches ([`crate::watch`]): it opens itself again in the next way.

use crate::watch::{self, Way};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub const FILE: &str = "setup-openings.txt";
/// Past this it is begun anew.
const AT_MOST: u64 = 64 * 1024;

static KEPT: OnceLock<(PathBuf, Instant)> = OnceLock::new();

/// From here on this process says how its opening goes, as `who`. Never for an uninstall, which leaves nothing.
pub fn begin(who: &str) {
    let folders = [orbiters_update::local_data_dir().map(|d| d.join("Orbiters").join("logs")), Some(std::env::temp_dir())];
    let Some(file) = folders.into_iter().flatten().find_map(writable) else { return };
    if KEPT.set((file, Instant::now())).is_ok() {
        note(&format!("{who}, Windows {}", windows_number())); // i18n: not shown (a file for us)
    }
}

/// [`FILE`] in `folder`, where it can be written.
fn writable(folder: PathBuf) -> Option<PathBuf> {
    std::fs::create_dir_all(&folder).ok()?;
    let file = folder.join(FILE);
    let too_long = file.metadata().is_ok_and(|m| m.len() > AT_MOST);
    std::fs::OpenOptions::new().create(true).write(true).append(!too_long).truncate(too_long).open(&file).ok()?;
    Some(file)
}

/// Adds `line`, at once.
pub fn note(line: &str) {
    let Some((file, begun)) = KEPT.get() else { return };
    let now = time::OffsetDateTime::now_utc();
    let (hour, minute, second) = now.time().as_hms();
    let line = format!("{} {hour:02}:{minute:02}:{second:02} UTC  {}  process {}, {} ms: {line}\n", now.date(), env!("ORBITERS_VERSION"), std::process::id(), begun.elapsed().as_millis()); // i18n: not shown (a file for us)
    if let Ok(mut out) = std::fs::OpenOptions::new().append(true).open(file) {
        let _ = out.write_all(line.as_bytes());
    }
}

/// Where it is, for a message.
pub fn file() -> Option<String> {
    KEPT.get().map(|(file, _)| file.display().to_string())
}

/// What every message about an opening that went wrong ends with: the file to send; nothing where none could be written.
pub fn with_file(text: String) -> String {
    match file() {
        Some(file) => format!("{text}\n\n{}", orbiters_i18n::tr!("What happened is in this file, which helps us if you send it: {file}", file = file)),
        None => text,
    }
}

fn windows_number() -> String {
    #[repr(C)]
    struct Version {
        size: u32,
        number: [u32; 4],
        pack: [u16; 128],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn RtlGetVersion(version: *mut Version) -> i32;
    }
    let mut version = Version { size: std::mem::size_of::<Version>() as u32, number: [0; 4], pack: [0; 128] };
    // SAFETY: a structure of ours that says its size.
    unsafe { RtlGetVersion(&mut version) };
    format!("{}.{}.{}", version.number[0], version.number[1], version.number[2])
}

static HOW: OnceLock<(Vec<String>, Way)> = OnceLock::new();
/// The thread that says it (0: none yet), whether one began to, and whether it has.
static SAYS: AtomicU32 = AtomicU32::new(0);
static TAKEN: AtomicBool = AtomicBool::new(false);
static SAID: AtomicBool = AtomicBool::new(false);

/// A crash of this window's process with nobody watching it is answered by itself: `args` are its own, `way` is how it draws.
pub fn answers_for_itself(args: &[String], way: Way) {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetUnhandledExceptionFilter(filter: unsafe extern "system" fn(*const Exception) -> i32) -> *const std::ffi::c_void;
    }
    let _ = HOW.set((args.to_vec(), way));
    // SAFETY: a function of this program, there for as long as it runs.
    unsafe { SetUnhandledExceptionFilter(crashed) };
}

#[repr(C)]
struct Exception {
    record: *const u32,
    _context: *const std::ffi::c_void,
}

unsafe extern "system" fn crashed(what: *const Exception) -> i32 {
    const CONTINUE_SEARCH: i32 = 0;
    // SAFETY: what Windows gives a filter: a record whose first number is the code.
    let code = unsafe { what.as_ref().and_then(|w| w.record.as_ref()).copied() }.unwrap_or_default();
    if watch::hears() {
        note(&format!("it crashed: {code:#010x}, the watcher goes on from here")); // i18n: not shown (a file for us)
        return CONTINUE_SEARCH;
    }
    // The first to crash says it. Another thread that crashes meanwhile would end the process under it, and waits; the one that says it does
    // not wait for itself.
    let me = unsafe { GetCurrentThreadId() };
    if SAYS.compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire).is_err() {
        while SAYS.load(Ordering::Acquire) != me && !SAID.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(20));
        }
        return CONTINUE_SEARCH;
    }
    // On a thread with a stack of its own: this one's may be full. Windows starts none while a library is being loaded: then on this one.
    let says = std::thread::Builder::new().spawn(move || {
        if !TAKEN.swap(true, Ordering::AcqRel) {
            SAYS.store(unsafe { GetCurrentThreadId() }, Ordering::Release);
            last_word(code);
        }
    });
    let begun = Instant::now();
    while says.is_ok() && !TAKEN.load(Ordering::Acquire) && begun.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(5));
    }
    if !TAKEN.swap(true, Ordering::AcqRel) {
        last_word(code);
    } else if let Ok(says) = says {
        let _ = says.join();
    }
    SAID.store(true, Ordering::Release);
    CONTINUE_SEARCH
}

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
}

fn last_word(code: u32) {
    note(&format!("it crashed: {code:#010x}, nobody watches")); // i18n: not shown (a file for us)
    let Some((args, way)) = HOW.get() else { return };
    if !watch::shown() && *way != Way::Boxes {
        let again = watch::again(args, way.next());
        let started = std::env::current_exe().and_then(|me| crate::system::launch(&me, &again.iter().map(String::as_str).collect::<Vec<_>>()));
        if started.is_ok() {
            return;
        }
    }
    crate::system::message(&stopped(), false, true);
}

/// The words for a setup that ended on a fault of its own.
pub fn stopped() -> String {
    with_file(orbiters_i18n::tr("The setup of Orbiters - N4N0 stopped on a fault. Open it again.").to_string())
}

/// Of a file only a part of which came.
pub fn not_whole() -> &'static str {
    orbiters_i18n::tr("This file is not whole: its download broke off. Delete it, download the setup again from orbiters.cc/n4n0, and open the new file.")
}

/// Before the question of a setup that has no window of its own.
pub fn asked_by_windows() -> &'static str {
    orbiters_i18n::tr("The setup's own window could not open on this computer, so Windows asks you instead.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_written_where_it_can_be_and_never_grows_for_good() {
        let folder = std::env::temp_dir().join(format!("orbiters-openings-{}", std::process::id()));
        let file = writable(folder.clone()).expect("a folder of this test's");
        std::fs::write(&file, "one\n").unwrap();
        assert_eq!(writable(folder.clone()), Some(file.clone()));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "one\n", "what is there stays");
        std::fs::write(&file, vec![b'x'; AT_MOST as usize + 1]).unwrap();
        writable(folder.clone()).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
        // (a file where the folder should be)
        assert_eq!(writable(file.join("logs")), None);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
