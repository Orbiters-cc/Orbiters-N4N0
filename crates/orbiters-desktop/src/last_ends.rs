//! How long Windows still held the last windows and desktop avatars of this run after they had ended (batch 1323). A process that ended has its
//! exit code at once, and is gone only when everything of it was let go of (a graphics driver took 2 to 4 s, production 59394): its links are
//! there that long, and a window opened meanwhile was taken for the one that ended (60607). Whether that is what stood behind the other
//! reports of a window that did not come up is told by these lines: one for each that ended, and the last of them said once more before such a
//! report, so that they are in its trail however long ago it was. The log only.

use orbiters_core::app_log::{OrLog as _, Word};
use orbiters_core::locks::*;
use std::collections::VecDeque;
use std::process::Child;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The last this many are said again.
const KEPT: usize = 2;
/// How often a program that runs is looked at: its exit code comes before it is gone, and Windows wakes nobody for that.
const LOOK: Duration = Duration::from_secs(1);
/// Held for longer than this, what is left of it is looked at.
const LONG: Duration = Duration::from_secs(1);

/// One that ended.
#[derive(Clone, Copy, Debug)]
struct End {
    pid: u32,
    what: &'static str,
    ended: Instant,
    /// Since when Windows is done with it; none while it holds it.
    gone: Option<Instant>,
}

impl End {
    fn held(&self) -> Duration {
        self.gone.unwrap_or_else(Instant::now).saturating_duration_since(self.ended)
    }
}

static LAST: Mutex<VecDeque<End>> = Mutex::new(VecDeque::new());

/// The avatar on the desktop, as its process is started.
pub const AVATAR: &str = "desktop-avatar"; // i18n: not shown (a process's role)

/// Whether the ends of the programs started as `what` are followed.
pub fn is_followed(what: &str) -> bool {
    what == "window" || cfg!(windows) && what == AVATAR
}

/// Follows `child` until Windows is done with it: what it says then is [`said`]. A thread that waits, for as long as the program runs.
pub fn follow(child: &Child, what: &'static str) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle as _;
        let Ok(process) = child.as_handle().try_clone_to_owned() else { return };
        let pid = child.id();
        std::thread::Builder::new().name("last-ends".into()).stack_size(64 << 10).spawn(move || win::until_gone(&process, pid, what)).or_log("a thread could not be started"); // i18n: not shown (the log)
    }
    // Elsewhere nothing tells an end from being gone.
    #[cfg(not(windows))]
    let _ = (child, what);
}

fn ended(end: End) {
    let mut last = LAST.locked();
    last.push_back(end);
    while last.len() > KEPT {
        last.pop_front();
    }
}

fn gone(pid: u32, ended: Instant, at: Instant) {
    if let Some(end) = LAST.locked().iter_mut().find(|e| e.pid == pid && e.ended == ended) {
        end.gone = Some(at);
    }
}

/// Said before a window that did not come up is: what the last ends were, so that its trail has them.
pub fn say_again() {
    // (elsewhere no end is followed: nothing is known of one)
    if cfg!(not(windows)) {
        return;
    }
    let last: Vec<End> = LAST.locked().iter().copied().collect();
    if last.is_empty() {
        log_info!("before it: no window and no desktop avatar of this run had ended"); // i18n: not shown (the log)
    }
    for end in last {
        let held = if end.gone.is_some() { Word("was held by Windows for") } else { Word("is still held by Windows after") }; // i18n: not shown (the log)
        log_info!("before it: a {what} ended {ago} s ago and {held} {ms} ms", what = Word(end.what), ago = end.ended.elapsed().as_secs(), held = held, ms = end.held().as_millis() as u64); // i18n: not shown (the log)
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::io::{AsRawHandle as _, OwnedHandle};
    use windows::Win32::Foundation::{FILETIME, HANDLE, WAIT_TIMEOUT};
    use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows::Win32::System::Threading::{GetProcessTimes, WaitForSingleObject, INFINITE};

    /// How long ago Windows says that `process` ended; none while it has not said so.
    fn ended_ago(process: HANDLE) -> Option<Duration> {
        let (mut made, mut exited, mut kernel, mut user) = Default::default();
        // SAFETY: a handle its owner keeps open during this call, and times of this frame.
        unsafe { GetProcessTimes(process, &mut made, &mut exited, &mut kernel, &mut user) }.ok()?;
        let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        // SAFETY: a plain query.
        let now = ticks(unsafe { GetSystemTimeAsFileTime() });
        (ticks(exited) != 0).then(|| Duration::from_nanos(now.saturating_sub(ticks(exited)).saturating_mul(100)))
    }

    pub(super) fn until_gone(process: &OwnedHandle, pid: u32, what: &'static str) {
        let handle = HANDLE(process.as_raw_handle());
        // SAFETY: a handle this thread owns until it ends.
        let is_there = |ms: u32| unsafe { WaitForSingleObject(handle, ms) } == WAIT_TIMEOUT;
        let (mut there, begun) = (true, Instant::now());
        let code = loop {
            if let Some(code) = crate::children::exit_code_of(process.as_raw_handle()) {
                break code;
            }
            // (gone, and its code is the one that says it runs: nothing to tell)
            if !there {
                return;
            }
            there = is_there(LOOK.as_millis() as u32);
        };
        let seen = Instant::now();
        // (the clock may have been set meanwhile: never before it was started, nor of more than the last look)
        let ago = ended_ago(handle).unwrap_or_default().min(seen.saturating_duration_since(begun)).min(LOOK * 2);
        let end = End { pid, what, ended: seen.checked_sub(ago).unwrap_or(seen), gone: None };
        ended(end);
        let mut left = 0;
        if is_there(LONG.as_millis() as u32) {
            left = orbiters_ui::at_work::Work::of(pid, None).map_or(0, |w| w.threads().0);
            is_there(INFINITE);
        }
        let at = Instant::now();
        gone(pid, end.ended, at);
        log_info!(
            "a {what} (process {pid}) ended with {code} and was held by Windows for {ms} ms more ({left} of its threads were left after a second)", // i18n: not shown (the log)
            what = Word(what), pid = pid, code = code, ms = at.saturating_duration_since(end.ended).as_millis() as u64, left = left
        );
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::children::tests::HeldAtItsEnd;

    /// 60607 and the 18 that may be the same: whether the window before it was still there is in the trail of each.
    #[test]
    fn what_ended_is_said_with_how_long_windows_held_it() {
        let of = |pid: u32| LAST.locked().iter().find(|e| e.pid == pid).copied();
        let within = |what: &dyn Fn() -> bool| {
            let until = Instant::now() + Duration::from_secs(8);
            while Instant::now() < until && !what() {
                std::thread::sleep(Duration::from_millis(20));
            }
            what()
        };
        let held = HeldAtItsEnd::new(0, |cmd| cmd.spawn().unwrap());
        let pid = held.child.id();
        follow(&held.child, "window");
        assert!(within(&|| of(pid).is_some_and(|e| e.gone.is_none() && e.held() >= Duration::from_millis(1500))), "it ended, and is still held: {:?}", of(pid));
        drop(held);
        assert!(within(&|| of(pid).is_some_and(|e| e.gone.is_some())), "gone");
        let end = of(pid).unwrap();
        assert!((1500..6000).contains(&end.held().as_millis()), "{end:?}");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(of(pid).unwrap().held(), end.held(), "counted to its end");
    }

    #[test]
    fn the_window_and_the_avatar_are_followed_and_no_other_program() {
        assert!(is_followed("window") && is_followed(AVATAR) && !is_followed("capture worker"));
    }
}
