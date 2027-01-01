//! The start trace (batch 1230): how long each stage of a process's start took, in milliseconds from the moment Windows
//! made the process (the loader's own time included), so that "the window is there in 0.6 s" can be split and kept honest.
//!
//! Each process of the app marks its stages ([`stage`]) and says them once, in its log, when its start is over ([`done`]):
//! `start: main 14, linked 22, device 160, … first frame 402`. With `ORBITERS_START_TRACE=<file>` set (the start bench,
//! `scripts/start-bench.py`), the same line is also appended to that file with the process's role, its id and the
//! wall-clock time it was made at (microseconds since 1970), so that the stages of the service and of the window it
//! starts can be put on one line of time.
//!
//! A mark costs a clock read and a push under a lock; after [`done`] marks are ignored. Elsewhere than on Windows and
//! macOS the clock starts at the first mark (`main`), which leaves the loader's own time out.

use crate::locks::*;
use crate::app_log::Word;
use crate::{log_info, log_warn};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct Trace {
    /// When the process was made (Windows/macOS) or first marked.
    born: SystemTime,
    /// Each stage and its time from `born`.
    stages: Vec<(&'static str, Duration)>,
    /// What the process had worked by the last stage, on all its threads.
    worked: Option<Duration>,
    /// The thread that marked the last stage, and what it had worked by then.
    own: Option<(std::thread::ThreadId, Duration)>,
    /// How often Windows had read from the disk for the process's memory, when that was last asked.
    reads: u64,
    /// [`COMPILED`] by the last stage.
    compiled: u32,
    /// The steps that took [`SLOW`] or longer: judged when the start is over ([`Slow::ours`]).
    slow: Vec<Slow>,
    over: bool,
}

/// A step of a start that took [`SLOW`] or longer.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slow {
    stage: &'static str,
    after: &'static str,
    took: Duration,
    /// What the thread that marked both ends of it worked meanwhile; of a step another thread began, the whole process.
    worked: Option<Duration>,
    /// How often Windows read from the disk for the process's memory: its own program's pages, on a computer that had put them away.
    reads: u64,
    /// The shaders compiled in it for the first time on this computer.
    compiled: u32,
    /// How long the computer had been on.
    on: Option<Duration>,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);
/// [`done`] was called: later marks (a frame's, every frame) cost one atomic read.
static OVER: AtomicBool = AtomicBool::new(false);

/// When Windows made this process.
#[cfg(windows)]
fn process_born() -> Option<SystemTime> {
    // SAFETY: the pseudo handle of this process.
    made_at(unsafe { windows::Win32::System::Threading::GetCurrentProcess() })
}

/// When Windows made the process `pid`, to the millisecond (its list of the processes says it to the second). None: gone, or not ours to ask.
#[cfg(windows)]
pub fn born_of(pid: u32) -> Option<SystemTime> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: a process opened to read its times only, closed at once.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let made = made_at(process);
        let _ = windows::Win32::Foundation::CloseHandle(process);
        made
    }
}

#[cfg(windows)]
fn made_at(process: windows::Win32::Foundation::HANDLE) -> Option<SystemTime> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    let (mut made, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: a handle its caller keeps open, and four FILETIMEs of this frame.
    unsafe { GetProcessTimes(process, &mut made, &mut exited, &mut kernel, &mut user) }.ok()?;
    // 100 ns ticks since 1601-01-01.
    let ticks = (u64::from(made.dwHighDateTime) << 32) | u64::from(made.dwLowDateTime);
    let since_1601 = Duration::from_nanos(ticks.checked_mul(100)?);
    let to_1970 = Duration::from_secs(11_644_473_600);
    Some(UNIX_EPOCH + since_1601.checked_sub(to_1970)?)
}

/// When macOS made this process (`proc_pidinfo(PROC_PIDTBSDINFO)`).
#[cfg(target_os = "macos")]
fn process_born() -> Option<SystemTime> {
    let (secs, usecs) = crate::mac_process::born(std::process::id())?;
    UNIX_EPOCH.checked_add(Duration::from_secs(secs) + Duration::from_micros(u64::from(usecs)))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn process_born() -> Option<SystemTime> {
    None
}

/// The stage `stage` of this process's start is reached now.
pub fn stage(stage: &'static str) {
    if OVER.load(Ordering::Relaxed) {
        return;
    }
    outside::stage(stage);
    let now = SystemTime::now();
    let (own, me) = (own_work(), std::thread::current().id());
    let slow = {
        let mut trace = TRACE.locked();
        let trace = trace.get_or_insert_with(|| Trace {
            born: process_born().unwrap_or(now),
            stages: Vec::with_capacity(24),
            worked: None,
            own: None,
            reads: 0,
            compiled: 0,
            slow: Vec::new(),
            over: false,
        });
        if trace.over {
            return;
        }
        let at = now.duration_since(trace.born).unwrap_or_default();
        let before = trace.stages.last().copied();
        trace.stages.push((stage, at));
        let now = worked();
        let all = now.zip(trace.worked).map(|(now, before)| now.saturating_sub(before));
        trace.worked = now;
        let mine = own.zip(trace.own).filter(|(_, (thread, _))| *thread == me).map(|(now, (_, before))| now.saturating_sub(before));
        trace.own = own.map(|own| (me, own));
        let took = at.saturating_sub(before.map_or(Duration::ZERO, |b| b.1));
        crate::read_ahead::after_a_step(took, mine.or(all));
        let shaders = COMPILED.load(Ordering::Relaxed);
        let compiled = shaders.saturating_sub(std::mem::replace(&mut trace.compiled, shaders));
        slow_step(before, at).map(|after| (Slow { stage, after, took, worked: mine.or(all), reads: 0, compiled, on: None }, all))
    };
    let Some((mut slow, all)) = slow else { return };
    // What it was doing meanwhile: waiting (a disk, a driver, SteamVR) or working, and whether the computer has only just
    // started. A slow step's report said its name alone (production 12-24..12-25: three reports, no cause to be found).
    slow.on = crate::diagnostics::uptime();
    if let Some(reads) = disk_reads() {
        if let Some(trace) = TRACE.locked().as_mut() {
            slow.reads = reads.saturating_sub(std::mem::replace(&mut trace.reads, reads));
        }
    }
    let seconds = slow.took.as_secs();
    let ms = all.map(|d| d.as_millis() as u64);
    let own = slow.worked.map(|d| d.as_millis() as u64);
    let up = slow.on.map(|d| d.as_secs() / 60);
    // i18n: not shown (the log)
    log_info!(
        "start: the process worked {ms:?} ms of those {seconds} s, its thread {own:?} ms, with {reads} reads of its memory from the disk and {compiled} shaders compiled for the first time; the computer is on for {up:?} min",
        ms = ms, seconds = seconds, own = own, reads = slow.reads, compiled = slow.compiled, up = up
    );
    if slow.took >= NEVER_THE_COMPUTERS {
        slow.warn();
        return;
    }
    log_info!("start: {stage} came {seconds} s after {after}", stage = Word(stage), seconds = seconds, after = Word(slow.after)); // i18n: not shown (the log)
    if let Some(trace) = TRACE.locked().as_mut() {
        trace.slow.push(slow);
    }
}

/// A step of a start that takes this long is said in the log by itself, with its name: a start held up for minutes left no
/// word of where (2026-12-23).
const SLOW: Duration = Duration::from_secs(2);

/// The stages reached when SteamVR answers. It is often still starting itself, seconds on many computers (production
/// 12-24..12-25: seven reports from as many starts, 2 to 6 s), so such a wait is a line of the log until it is long.
const STEAMVR_ANSWERS: [&str; 3] = ["steamvr", "restored", "dashboard"];
const STEAMVR_SLOW_S: u64 = 30;
/// The stages reached when Windows has loaded the graphics driver, with the window already there on its ground: 5 s on an older
/// computer (59138), 3 s on another (59177).
const DRIVER_LOADED: [&str; 2] = ["instance", "adapters"];
const DRIVER_SLOW_S: u64 = 15;

/// The stage of `main`'s first line: before it nothing of the app ran. Windows or macOS read the program, and an antivirus looks at it
/// (60055, 60097, 60111: 2 to 4 s, each followed by a start as fast as any).
const PROGRAM_READ: &str = "main";
const PROGRAM_SLOW_S: u64 = 15;
/// A step in which shaders were compiled that were never compiled on this computer: once after an install, an update or a new driver, and
/// kept (60105: 1.7 s of work of a busy processor). Every start would say so if they were not kept.
const MADE_SLOW_S: u64 = 15;

/// Shaders compiled anew by this process so far ([`compiled`]).
static COMPILED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// `shaders` were compiled by this process so far, none of them kept from an earlier start: said before the stage they belong to is.
pub fn compiled(shaders: u32) {
    COMPILED.store(shaders, Ordering::Relaxed);
}

/// A computer switched on this short a while ago starts everything at once, and its disk is waited for by all of it: any step may
/// take this long then (59481, 59548, 59562, 59563).
const JUST_ON: Duration = Duration::from_secs(5 * 60);
const JUST_ON_SLOW_S: u64 = 15;

/// A step this slow is reported at once, whatever it waited for: the start may never be over.
const NEVER_THE_COMPUTERS: Duration = Duration::from_secs(60);
/// Another step this slow says that all of the computer is.
const SLOW_TOO: Duration = Duration::from_millis(600);
/// What one read from a disk that turns takes, about: a step whose reads come to a quarter of it waited for the disk.
const A_READ: Duration = Duration::from_millis(5);

impl Slow {
    /// Whether it is worth a report, once the start is over: `others` are the times of its other steps. What the app itself worked for is
    /// its own. What it waited for is the computer's where the disk was read for the program's own memory, or where other steps were slow
    /// as well (production 2026-12-29: 21 reports, all of a process that had worked 30 to 700 ms of 2 to 17 s, on computers where every
    /// step waited). A single wait in an otherwise fast start is looked into. SteamVR's from [`STEAMVR_SLOW_S`] on and the graphics driver's
    /// from [`DRIVER_SLOW_S`] on; of a computer on for less than [`JUST_ON`], none before [`JUST_ON_SLOW_S`].
    fn ours(&self, others: impl IntoIterator<Item = Duration>) -> bool {
        let seconds = self.took.as_secs();
        if self.on.is_some_and(|on| on < JUST_ON) && seconds < JUST_ON_SLOW_S {
            return false;
        }
        match self.stage {
            PROGRAM_READ => return seconds >= PROGRAM_SLOW_S,
            s if STEAMVR_ANSWERS.contains(&s) => return seconds >= STEAMVR_SLOW_S,
            s if DRIVER_LOADED.contains(&s) && seconds < DRIVER_SLOW_S => return false,
            _ if self.compiled > 0 && seconds < MADE_SLOW_S => return false,
            _ => {}
        }
        if self.worked.is_some_and(|worked| worked * 2 >= self.took) {
            return true;
        }
        let from_disk = A_READ * u32::try_from(self.reads).unwrap_or(u32::MAX) * 4 >= self.took;
        !from_disk && !others.into_iter().any(|other| other >= SLOW_TOO)
    }

    fn note(&self) {
        log_info!("start: {stage} came {seconds} s after {after}", stage = Word(self.stage), seconds = self.took.as_secs(), after = Word(self.after)); // i18n: not shown (the log)
    }

    fn warn(&self) {
        log_warn!("start: {stage} came {seconds} s after {after}", stage = Word(self.stage), seconds = self.took.as_secs(), after = Word(self.after)); // i18n: not shown (the log)
    }
}

/// A start over by then is not reported, whatever step of it took its seconds: that is a line of the log (issues of 2026-12-30: 2 to 4 s, on
/// computers busy with something else). What starts cost is known from the performance statistics.
const LATE: Duration = Duration::from_secs(15);

/// The slow steps of a start that are reported, of all its `stages`: of one that was over later than [`LATE`].
fn reported(slow: &[Slow], stages: &[(&'static str, Duration)]) -> Vec<Slow> {
    if stages.last().is_none_or(|(_, over)| *over <= LATE) {
        return Vec::new();
    }
    let mut before = Duration::ZERO;
    let steps: Vec<(&str, Duration)> = stages.iter().map(|(s, at)| (*s, at.saturating_sub(std::mem::replace(&mut before, *at)))).collect();
    let others = |of: &Slow| steps.iter().filter(|(s, took)| (*s, *took) != (of.stage, of.took)).map(|(_, took)| *took).collect::<Vec<_>>();
    slow.iter().filter(|s| s.ours(others(s))).copied().collect()
}

/// What this thread has worked so far.
#[cfg(windows)]
fn own_work() -> Option<Duration> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentThread, GetThreadTimes};
    let (mut made, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the pseudo handle of this thread, and four FILETIMEs of this frame.
    unsafe { GetThreadTimes(GetCurrentThread(), &mut made, &mut exited, &mut kernel, &mut user) }.ok()?;
    let of = |t: FILETIME| Duration::from_nanos(((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)).saturating_mul(100));
    Some(of(kernel) + of(user))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn own_work() -> Option<Duration> {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a timespec of ours for the clock to fill.
    (unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) } == 0).then(|| Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn own_work() -> Option<Duration> {
    None
}

/// How often Windows has read from the disk for this process's memory so far (its hard faults), from the call Task Manager makes too: some
/// milliseconds, so only after a slow step.
#[cfg(windows)]
fn disk_reads() -> Option<u64> {
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: i32, out: *mut core::ffi::c_void, size: u32, needed: *mut u32) -> i32;
    }
    const PROCESSES: i32 = 5;
    let mut buffer = vec![0u64; 128 * 1024];
    for _ in 0..4 {
        let mut needed = 0u32;
        // SAFETY: the buffer is as large as said, and aligned for the system's own structures.
        let status = unsafe { NtQuerySystemInformation(PROCESSES, buffer.as_mut_ptr().cast(), (buffer.len() * 8) as u32, &mut needed) };
        if status < 0 {
            buffer = vec![0u64; (needed as usize / 8).max(buffer.len()) + 16 * 1024];
            continue;
        }
        // SYSTEM_PROCESS_INFORMATION: the next one's offset at 0, the hard faults at 16, the process's number at 80; each begins on 8 bytes.
        let mut at = 0;
        while at + 11 <= buffer.len() {
            if buffer[at + 10] as u32 == std::process::id() {
                return Some(buffer[at + 2] & 0xFFFF_FFFF);
            }
            let next = (buffer[at] & 0xFFFF_FFFF) as usize / 8;
            if next == 0 {
                return None;
            }
            at += next;
        }
        return None;
    }
    None
}

#[cfg(not(windows))]
fn disk_reads() -> Option<u64> {
    None
}

/// How long this process has worked so far, on all its threads.
#[cfg(windows)]
fn worked() -> Option<Duration> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut made, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the pseudo handle of this process, and four FILETIMEs of this frame.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut exited, &mut kernel, &mut user) }.ok()?;
    // 100 ns ticks.
    let of = |t: FILETIME| Duration::from_nanos(((u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)).saturating_mul(100));
    Some(of(kernel) + of(user))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn worked() -> Option<Duration> {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: a timespec of ours for the clock to fill.
    (unsafe { libc::clock_gettime(libc::CLOCK_PROCESS_CPUTIME_ID, &mut t) } == 0).then(|| Duration::new(t.tv_sec as u64, t.tv_nsec as u32))
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn worked() -> Option<Duration> {
    None
}

/// The stage before this one, when it took [`SLOW`] or longer to come.
fn slow_step(before: Option<(&'static str, Duration)>, at: Duration) -> Option<&'static str> {
    let (after, then) = before.unwrap_or(("the process", Duration::ZERO)); // i18n: not shown (the log)
    (at.saturating_sub(then) >= SLOW).then_some(after)
}

/// The last stage reached.
pub fn last() -> Option<&'static str> {
    TRACE.locked().as_ref()?.stages.last().map(|(s, _)| *s)
}

/// How old this process is.
pub fn age() -> Option<Duration> {
    static BORN: std::sync::OnceLock<Option<SystemTime>> = std::sync::OnceLock::new();
    SystemTime::now().duration_since((*BORN.get_or_init(process_born))?).ok()
}

/// Milliseconds from the process's birth to `stage`, if it was marked.
pub fn at(stage: &str) -> Option<f64> {
    let trace = TRACE.locked();
    trace.as_ref()?.stages.iter().find(|(s, _)| *s == stage).map(|(_, d)| d.as_secs_f64() * 1000.0)
}

/// The start is over (`last` is marked now): the stages go to the log once, and to `ORBITERS_START_TRACE` when set.
/// Later calls do nothing.
pub fn done(role: &'static str, last: &'static str) {
    stage(last);
    let (line, born, stages, slow) = {
        let mut trace = TRACE.locked();
        let Some(trace) = trace.as_mut() else { return };
        if trace.over {
            return;
        }
        trace.over = true;
        OVER.store(true, Ordering::Relaxed);
        (said(&trace.stages), trace.born, trace.stages.clone(), std::mem::take(&mut trace.slow))
    };
    // Stage by stage: a line made while running is kept out of the log, the source's own words and numbers are not.
    let lines = stages.chunks_exact(STAGES_A_LINE);
    let rest = lines.remainder();
    for part in lines {
        let word = |i: usize| Word(part[i].0);
        let ms = |i: usize| part[i].1.as_millis() as u64;
        // i18n: not shown (the log)
        log_info!(
            "start, ms: {a} {a_ms}, {b} {b_ms}, {c} {c_ms}, {d} {d_ms}, {e} {e_ms}, {f} {f_ms}",
            a = word(0), a_ms = ms(0), b = word(1), b_ms = ms(1), c = word(2), c_ms = ms(2),
            d = word(3), d_ms = ms(3), e = word(4), e_ms = ms(4), f = word(5), f_ms = ms(5)
        );
    }
    for (stage, at) in rest {
        log_info!("start, ms: {stage} {ms}", stage = Word(*stage), ms = at.as_millis() as u64); // i18n: not shown (the log)
    }
    let late = reported(&slow, &stages);
    for step in &slow {
        if late.contains(step) {
            step.warn();
        } else {
            step.note();
        }
    }
    if let Some(file) = std::env::var_os("ORBITERS_START_TRACE").filter(|f| !f.is_empty()) {
        use std::io::Write as _;
        let born_us = born.duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
        let row = format!("{role}\t{pid}\t{born_us}\t{line}\n", pid = std::process::id());
        // One write of one line: lines of two processes do not interleave.
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
            let _ = f.write_all(row.as_bytes());
        }
    }
}

/// How many stages a line of the log says.
const STAGES_A_LINE: usize = 6;

/// `main 14.2, linked 22.0, …`
fn said(stages: &[(&'static str, Duration)]) -> String {
    stages.iter().map(|(s, d)| format!("{s} {:.1}", d.as_secs_f64() * 1000.0)).collect::<Vec<_>>().join(", ")
}

/// How far this process came, where another can read it that hears nothing of it (batch 1323): a window that never linked said nothing, and
/// whether anything of its own had run at all was not known (60317, 60388). Two words in the memory of the session, under the process's
/// number; nothing of it is a file, and it is gone with the process.
pub mod outside {
    /// A word's room, its end included.
    const WORD: usize = 32;

    #[cfg(windows)]
    mod win {
        use super::WORD;
        use std::sync::atomic::{AtomicPtr, Ordering};
        use windows::core::HSTRING;
        use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows::Win32::System::Memory::{CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ, FILE_MAP_WRITE, PAGE_READWRITE};

        static SHOWN: AtomicPtr<u8> = AtomicPtr::new(std::ptr::null_mut());

        fn name(pid: u32) -> HSTRING {
            HSTRING::from(format!("Local\\OrbitersStart-{pid}"))
        }

        pub fn show() {
            // SAFETY: memory of Windows' own paging file, as large as said; the mapping and its view are kept until the process ends.
            unsafe {
                let Ok(mapping) = CreateFileMappingW(INVALID_HANDLE_VALUE, None, PAGE_READWRITE, 0, 2 * WORD as u32, &name(std::process::id())) else { return };
                let view = MapViewOfFile(mapping, FILE_MAP_WRITE, 0, 0, 2 * WORD);
                SHOWN.store(view.Value.cast(), Ordering::Release);
            }
        }

        pub fn write(at: usize, word: &str) {
            let shown = SHOWN.load(Ordering::Acquire);
            if shown.is_null() {
                return;
            }
            let mut text = [0u8; WORD];
            let n = word.len().min(WORD - 1);
            text[..n].copy_from_slice(&word.as_bytes()[..n]);
            // SAFETY: a view of two words, `at` is one of them; who reads half a word of it takes it for none it knows.
            unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), shown.add(at * WORD), WORD) };
        }

        pub fn of(pid: u32) -> Option<[String; 2]> {
            let mut text = [0u8; 2 * WORD];
            // SAFETY: another process's mapping of the size asked for (or none), copied out and closed.
            unsafe {
                let mapping = OpenFileMappingW(FILE_MAP_READ.0, false, &name(pid)).ok()?;
                let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, text.len());
                let read = !view.Value.is_null();
                if read {
                    std::ptr::copy_nonoverlapping(view.Value.cast(), text.as_mut_ptr(), text.len());
                    let _ = UnmapViewOfFile(view);
                }
                let _ = CloseHandle(mapping);
                read.then_some(())?;
            }
            let word = |of: &[u8]| String::from_utf8_lossy(of.split(|b| *b == 0).next().unwrap_or_default()).into_owned();
            Some([word(&text[..WORD]), word(&text[WORD..])])
        }
    }

    /// From now on this process says how far it is.
    #[cfg(windows)]
    pub use win::show;

    pub(super) fn stage(stage: &str) {
        #[cfg(windows)]
        win::write(0, stage);
        #[cfg(not(windows))]
        let _ = (stage, WORD);
    }

    /// How far its link to the service is.
    pub fn link(said: &str) {
        #[cfg(windows)]
        win::write(1, said);
        #[cfg(not(windows))]
        let _ = said;
    }

    /// The last stage of the start of the process `pid`, and how far its link is; none: nothing of its own has run yet, or it says nothing.
    pub fn of(pid: u32) -> Option<[String; 2]> {
        #[cfg(windows)]
        return win::of(pid);
        #[cfg(not(windows))]
        {
            let _ = pid;
            None
        }
    }

    #[cfg(all(test, windows))]
    #[test]
    fn another_process_reads_how_far_this_one_is() {
        let me = std::process::id();
        assert_eq!(of(me), None, "it has not said that it says");
        show();
        link("asks for its link");
        stage("main");
        stage("a word far longer than any of a start's stages is");
        let [stage, link] = of(me).unwrap();
        assert_eq!((stage.len(), link.as_str()), (WORD - 1, "asks for its link"));
        super::outside::stage("log");
        assert_eq!(of(me).unwrap()[0], "log", "nothing of the longer one is left");
        assert_eq!(of(0xFFFF_FFF1), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow(stage: &'static str, seconds: u64, worked_ms: u64, reads: u64) -> Slow {
        Slow { stage, after: "log", took: Duration::from_secs(seconds), worked: Some(Duration::from_millis(worked_ms)), reads, compiled: 0, on: Some(Duration::from_secs(3600)) }
    }

    #[test]
    fn steamvrs_own_start_is_not_reported() {
        let ours = |stage, seconds| slow(stage, seconds, 60, 0).ours([]);
        assert!(!ours("steamvr", 6) && !ours("dashboard", 2));
        assert!(ours("steamvr", 30) && ours("drawn", 2) && ours("menus", 2) && ours("linked", 2));
        assert!(!ours("adapters", 5) && !ours("instance", 3) && ours("adapters", 15), "the graphics driver's own loading");
    }

    #[test]
    fn what_comes_before_the_app_or_once_is_not_reported() {
        assert!(!slow("main", 4, 3000, 0).ours([]), "60111: nothing of ours ran yet");
        assert!(slow("main", 15, 60, 0).ours([]));
        let pipelines = slow("pipelines", 2, 1703, 473);
        assert!(pipelines.ours([]), "work of its own at every start");
        assert!(!Slow { compiled: 12, ..pipelines }.ours([]), "60105: once, and kept");
    }

    /// 59481, 59548, 59562, 59563: a computer that has just been switched on is slow for everybody, for a while and up to a point.
    #[test]
    fn a_step_right_after_the_computer_was_switched_on_has_longer() {
        let after = |minutes: u64, stage, seconds| Slow { on: Some(Duration::from_secs(minutes * 60)), ..slow(stage, seconds, 60, 0) }.ours([]);
        assert!(!after(1, "linked", 14) && after(1, "linked", 15) && after(5, "linked", 2));
        assert!(!after(1, "steamvr", 20), "SteamVR keeps its own, longer time");
        assert!(Slow { on: None, ..slow("linked", 2, 60, 0) }.ours([]), "not known: as ever");
    }

    /// Batch 1277: the starts of production's 2026-12-29, where every step waited and nothing worked.
    #[test]
    fn a_wait_on_a_computer_where_everything_waits_is_not_reported() {
        let ms = Duration::from_millis;
        // 59766 to 59772: ground 4 s, device 5 s, pipelines 3 s, drawn 12 s.
        let stages = [("ground", ms(4100)), ("device", ms(9200)), ("pipelines", ms(12_300)), ("drawn", ms(24_600))];
        let steps = [slow("ground", 4, 93, 0), slow("device", 5, 140, 0), slow("pipelines", 3, 93, 0), slow("drawn", 12, 109, 0)];
        assert_eq!(reported(&steps, &stages), []);
        // 59791, 59798: one wait in an otherwise fast start is looked into, unless it was for the program's own pages on the disk.
        let one = Slow { took: ms(15_100), ..slow("ground", 15, 78, 3) };
        let late = [("linked", ms(60)), ("ground", ms(15_160)), ("device", ms(15_300))];
        assert_eq!(reported(&[one], &late), [one]);
        assert_eq!(reported(&[Slow { reads: 3000, ..one }], &late), []);
        // 60118, 60126: the window was there soon enough.
        let short = Slow { took: ms(2100), ..one };
        assert_eq!(reported(&[short], &[("linked", ms(60)), ("ground", ms(2160)), ("device", ms(2300))]), []);
        // Work of the app's own is reported wherever it is.
        let work = slow("ground", 4, 2500, 5000);
        assert_eq!(reported(&[work], &stages), [work]);
    }

    #[cfg(windows)]
    #[test]
    fn what_windows_read_for_the_process_is_known() {
        assert!(disk_reads().is_some());
        assert!(own_work().unwrap() <= worked().unwrap() + Duration::from_millis(50));
    }

    /// Work is told from a wait: what a slow step's line says.
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    #[test]
    fn what_the_process_worked_grows_with_work() {
        let before = super::worked().unwrap();
        let start = std::time::Instant::now();
        let mut n = 0u64;
        while super::worked().unwrap() < before + Duration::from_millis(50) {
            n = std::hint::black_box(n.wrapping_mul(31).wrapping_add(1));
            assert!(start.elapsed() < Duration::from_secs(60), "no work was counted");
        }
    }

    #[test]
    fn stages_are_said_in_order_with_their_milliseconds() {
        let line = said(&[("main", Duration::from_micros(14_240)), ("first frame", Duration::from_millis(402))]);
        assert_eq!(line, "main 14.2, first frame 402.0");
    }

    #[test]
    fn a_step_of_two_seconds_is_said_with_the_stage_before_it() {
        let ms = Duration::from_millis;
        assert_eq!(slow_step(Some(("linked", ms(100))), ms(2099)), None);
        assert_eq!(slow_step(Some(("linked", ms(100))), ms(282_100)), Some("linked"));
        assert_eq!(slow_step(None, ms(2500)), Some("the process"));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_process_was_born_before_now() {
        let born = process_born().expect("process_born");
        let age = SystemTime::now().duration_since(born).expect("born in the past");
        assert!(age < Duration::from_secs(24 * 3600), "{age:?}");
    }
}
