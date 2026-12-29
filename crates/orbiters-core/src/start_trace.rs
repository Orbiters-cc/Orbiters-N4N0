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
    over: bool,
}

static TRACE: Mutex<Option<Trace>> = Mutex::new(None);
/// [`done`] was called: later marks (a frame's, every frame) cost one atomic read.
static OVER: AtomicBool = AtomicBool::new(false);

/// When Windows made this process.
#[cfg(windows)]
fn process_born() -> Option<SystemTime> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let (mut made, mut exited, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
    // SAFETY: the pseudo handle of this process, and four FILETIMEs of this frame.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut made, &mut exited, &mut kernel, &mut user) }.ok()?;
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
    let now = SystemTime::now();
    let slow = {
        let mut trace = TRACE.locked();
        let trace = trace.get_or_insert_with(|| Trace { born: process_born().unwrap_or(now), stages: Vec::with_capacity(24), worked: None, over: false });
        if trace.over {
            return;
        }
        let at = now.duration_since(trace.born).unwrap_or_default();
        let before = trace.stages.last().copied();
        trace.stages.push((stage, at));
        let now = worked();
        let of_it = now.zip(trace.worked).map(|(now, before)| now.saturating_sub(before));
        trace.worked = now;
        slow_step(before, at).map(|(after, seconds)| (after, seconds, of_it))
    };
    if let Some((after, seconds, of_it)) = slow {
        // What it was doing meanwhile: waiting (a disk, a driver, SteamVR) or working, and whether the computer has only just
        // started. A slow step's report said its name alone (production 12-24..12-25: three reports, no cause to be found).
        let ms = of_it.map(|d| d.as_millis() as u64);
        let on = crate::diagnostics::uptime();
        let up = on.map(|d| d.as_secs() / 60);
        log_info!("start: the process worked {ms:?} ms of those {seconds} s; the computer is on for {up:?} min", ms = ms, seconds = seconds, up = up); // i18n: not shown (the log)
        if ours(stage, seconds, on) {
            log_warn!("start: {stage} came {seconds} s after {after}", stage = Word(stage), seconds = seconds, after = Word(after)); // i18n: not shown (the log)
        } else {
            log_info!("start: {stage} came {seconds} s after {after}", stage = Word(stage), seconds = seconds, after = Word(after)); // i18n: not shown (the log)
        }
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

/// A computer switched on this short a while ago starts everything at once, and its disk is waited for by all of it: any step may
/// take this long then (59481, 59548, 59562, 59563).
const JUST_ON: Duration = Duration::from_secs(5 * 60);
const JUST_ON_SLOW_S: u64 = 15;

/// Whether a slow step is worth a report: any step of the app's own, SteamVR's from [`STEAMVR_SLOW_S`] on and the graphics
/// driver's from [`DRIVER_SLOW_S`] on; of a computer `on` for less than [`JUST_ON`], none before [`JUST_ON_SLOW_S`].
fn ours(stage: &str, seconds: u64, on: Option<Duration>) -> bool {
    if on.is_some_and(|on| on < JUST_ON) && seconds < JUST_ON_SLOW_S {
        return false;
    }
    match stage {
        s if STEAMVR_ANSWERS.contains(&s) => seconds >= STEAMVR_SLOW_S,
        s if DRIVER_LOADED.contains(&s) => seconds >= DRIVER_SLOW_S,
        _ => true,
    }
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

/// The stage before and the whole seconds since it, when this one took [`SLOW`] or longer to come.
fn slow_step(before: Option<(&'static str, Duration)>, at: Duration) -> Option<(&'static str, u64)> {
    let (after, then) = before.unwrap_or(("the process", Duration::ZERO)); // i18n: not shown (the log)
    let took = at.saturating_sub(then);
    (took >= SLOW).then_some((after, took.as_secs()))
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
    let (line, born, stages) = {
        let mut trace = TRACE.locked();
        let Some(trace) = trace.as_mut() else { return };
        if trace.over {
            return;
        }
        trace.over = true;
        OVER.store(true, Ordering::Relaxed);
        (said(&trace.stages), trace.born, trace.stages.clone())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steamvrs_own_start_is_not_reported() {
        let ours = |stage, seconds| super::ours(stage, seconds, Some(Duration::from_secs(3600)));
        assert!(!ours("steamvr", 6) && !ours("dashboard", 2));
        assert!(ours("steamvr", 30) && ours("drawn", 2) && ours("menus", 2) && ours("linked", 2));
        assert!(!ours("adapters", 5) && !ours("instance", 3) && ours("adapters", 15), "the graphics driver's own loading");
    }

    /// 59481, 59548, 59562, 59563: a computer that has just been switched on is slow for everybody, for a while and up to a point.
    #[test]
    fn a_step_right_after_the_computer_was_switched_on_has_longer() {
        let after = |minutes: u64, stage, seconds| super::ours(stage, seconds, Some(Duration::from_secs(minutes * 60)));
        assert!(!after(1, "linked", 14) && after(1, "linked", 15) && after(5, "linked", 2));
        assert!(!after(1, "steamvr", 20), "SteamVR keeps its own, longer time");
        assert!(super::ours("linked", 2, None), "not known: as ever");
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
        assert_eq!(slow_step(Some(("linked", ms(100))), ms(282_100)), Some(("linked", 282)));
        assert_eq!(slow_step(None, ms(2500)), Some(("the process", 2)));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_process_was_born_before_now() {
        let born = process_born().expect("process_born");
        let age = SystemTime::now().duration_since(born).expect("born in the past");
        assert!(age < Duration::from_secs(24 * 3600), "{age:?}");
    }
}
