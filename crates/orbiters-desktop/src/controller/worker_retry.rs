//! When the app starts the capture worker again on its own after a start failed (batch 1214). Production reports 478,
//! 480, 481 and 486 (138 from one account over a week): a copy of the app without `orbiters-capture` next to it tried to
//! start the worker at every tick that asked it something (the microphones every 15 ticks, each new world) and warned each
//! time. A failed start is now tried again after a wait that doubles up to [`LONGEST_WAIT`], and a cause is said once per
//! run. A person's own request (a recording, a 3D picture) still tries at once and shows its error.

use std::time::{Duration, Instant};

/// The wait after the first failed start.
pub(crate) const FIRST_WAIT: Duration = Duration::from_secs(30);
/// The wait never grows past this while the worker's program is missing (it comes back with an install, not by itself).
pub(crate) const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);
/// Any other cause may pass by itself: its wait never grows past this (Astra 1214 #9).
pub(crate) const LONGEST_TRANSIENT_WAIT: Duration = Duration::from_secs(2 * 60);
/// The cause of a worker whose program is not there (`worker::missing`'s log words).
pub(crate) const MISSING: &str = "capture worker missing"; // i18n: not shown (the log)
/// The cause of a worker Windows would not start (Smart App Control, a policy: production 12-14, os 4551). It does not pass
/// by itself either: the long wait, and the log was told once by `children` (the one report).
pub(crate) const BLOCKED: &str = "blocked by Windows"; // i18n: not shown (the log)

/// What a cause of Windows' "access denied" begins with (`Plain`'s words of an `std::io::Error`).
const DENIED: &str = "PermissionDenied"; // i18n: not shown (the log)

/// The cause a failed start is counted under: [`BLOCKED`] when Windows refused the program, else its plain words.
pub(crate) fn cause_of(e: &anyhow::Error) -> String {
    use orbiters_core::app_log::Plain as _;
    let blocked = e.chain().filter_map(|c| c.downcast_ref::<std::io::Error>()).any(crate::controller::update::blocked_by_windows);
    if blocked { BLOCKED.into() } else { e.plain() }
}

/// Whether a start that failed is worth a report: not a program that is missing beside a copy of the app outside an
/// installation (`installed` false: a test copy, a folder copied by hand), which never had it (production 12-19..12-22: 33
/// from one computer that runs such copies).
pub(crate) fn is_a_report(cause: &str, installed: Option<bool>) -> bool {
    cause != MISSING || installed != Some(false)
}

#[derive(Debug, Default)]
pub(crate) struct WorkerRetry {
    /// Failed starts in a row, of the cause [`Self::last`].
    failures: u32,
    last: Option<String>,
    /// No start on the app's own before this.
    next_try: Option<Instant>,
    /// The causes the log was told this run (their log words: kind and code, never a path).
    said: Vec<String>,
}

impl WorkerRetry {
    /// Whether the app may try to start the worker on its own at `now`; `program_there`: whether the worker's program is
    /// there now (one missing that came back is tried at once).
    pub(crate) fn may_try(&self, now: Instant, program_there: bool) -> bool {
        self.next_try.is_none_or(|at| now >= at) || (program_there && self.last.as_deref() == Some(MISSING))
    }

    /// A start failed at `now` with `cause`: whether the log is to say it (the first time this run), and the wait before
    /// the next try.
    pub(crate) fn failed(&mut self, now: Instant, cause: String) -> (bool, Duration) {
        // Another cause starts its own count.
        if self.last.as_deref() != Some(cause.as_str()) {
            self.failures = 0;
            self.last = Some(cause.clone());
        }
        self.failures = self.failures.saturating_add(1);
        let longest = if cause == MISSING || cause == BLOCKED { LONGEST_WAIT } else { LONGEST_TRANSIENT_WAIT };
        let wait = FIRST_WAIT.saturating_mul(1u32 << (self.failures - 1).min(16)).min(longest);
        self.next_try = Some(now + wait);
        // Denied once, right after an update put the program there: an antivirus still looked at it (60048, 60056). Said if the next try is too.
        let passes = self.failures == 1 && cause.starts_with(DENIED);
        // Windows' refusal was said where every program of the app starts (`children`): once, for all that start it.
        let say = !self.said.contains(&cause) && cause != BLOCKED && !passes;
        if say {
            self.said.push(cause);
        }
        (say, wait)
    }

    /// The worker started: the next failure waits [`FIRST_WAIT`] again. A cause already said is not said again this run.
    pub(crate) fn started(&mut self) {
        self.failures = 0;
        self.last = None;
        self.next_try = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A day of ticks asking a worker that cannot start: a handful of tries, one line.
    #[test]
    fn a_worker_that_cannot_start_is_tried_rarely_and_said_once() {
        let start = Instant::now();
        let mut retry = WorkerRetry::default();
        let (mut tries, mut said) = (0, 0);
        // A tick a second, as the service's loop; every 15th asks the worker.
        for s in (0..24 * 3600u64).step_by(15) {
            let now = start + Duration::from_secs(s);
            if retry.may_try(now, false) {
                tries += 1;
                if retry.failed(now, MISSING.into()).0 {
                    said += 1;
                }
            }
        }
        assert_eq!(said, 1);
        // 30 s, 1, 2, 4, 8, 16 min, then every 30 min: 7 tries in the first hour, 48 over the next 23 hours or so.
        assert!(tries < 60, "{tries} tries in a day");
        // A new cause is said once too.
        assert!(retry.failed(start, "NotFound (os 2)".into()).0);
        assert!(!retry.failed(start, "NotFound (os 2)".into()).0);
    }

    #[test]
    fn a_start_resets_the_wait_but_not_what_was_said() {
        let start = Instant::now();
        let mut retry = WorkerRetry::default();
        for _ in 0..10 {
            retry.failed(start, MISSING.into());
        }
        assert!(!retry.may_try(start + Duration::from_secs(29 * 60), false));
        retry.started();
        assert!(retry.may_try(start, false));
        assert_eq!(retry.failed(start, MISSING.into()), (false, FIRST_WAIT));
    }

    /// 60048, 60056: a worker denied once after an update and started half a minute later is nothing to report; one still denied is.
    #[test]
    fn a_worker_denied_twice_in_a_row_is_said_and_once_is_not() {
        let now = Instant::now();
        let denied = || cause_of(&std::io::Error::from(std::io::ErrorKind::PermissionDenied).into());
        let mut retry = WorkerRetry::default();
        assert_eq!(retry.failed(now, denied()), (false, FIRST_WAIT));
        retry.started();
        assert!(!retry.failed(now, denied()).0);
        assert!(retry.failed(now, denied()).0);
        assert!(!retry.failed(now, denied()).0);
    }

    /// Astra 1214 #9: six failures of one cause, then another (a passing one): its own count and a short longest wait; a
    /// missing program that is back is tried at once.
    #[test]
    fn a_new_cause_or_a_program_back_is_not_kept_waiting() {
        let start = Instant::now();
        let mut retry = WorkerRetry::default();
        for _ in 0..6 {
            retry.failed(start, MISSING.into());
        }
        assert!(!retry.may_try(start + Duration::from_secs(60), false));
        assert!(retry.may_try(start + Duration::from_secs(60), true), "the program is back: tried at once");
        assert_eq!(retry.failed(start, "PermissionDenied (os 5)".into()).1, FIRST_WAIT, "another cause starts over");
        for _ in 0..10 {
            retry.failed(start, "PermissionDenied (os 5)".into());
        }
        assert_eq!(retry.failed(start, "PermissionDenied (os 5)".into()).1, LONGEST_TRANSIENT_WAIT);
        assert!(!retry.may_try(start + Duration::from_secs(60), true), "the program was not the cause");
    }

    /// Production 12-14 (issues cycle 3, item 1): "capture worker: could not start (os 4551)", tried again every 30 s to
    /// 2 min. With Windows' refusal faked: counted as blocked, waited out as long as a missing program, never a report of
    /// its own here (the one report is the start's, in `children`).
    #[cfg(windows)]
    #[test]
    fn a_worker_windows_blocks_waits_long_and_is_not_said_again_here() {
        let refused = anyhow::Error::from(std::io::Error::from_raw_os_error(4551)).context("capture worker");
        assert_eq!(cause_of(&refused), BLOCKED);
        assert_eq!(cause_of(&anyhow::Error::from(std::io::Error::from_raw_os_error(5))), "PermissionDenied (os 5)");
        let start = Instant::now();
        let mut retry = WorkerRetry::default();
        let (mut tries, mut said) = (0, 0);
        for s in (0..24 * 3600u64).step_by(15) {
            let now = start + Duration::from_secs(s);
            if retry.may_try(now, true) {
                tries += 1;
                if retry.failed(now, cause_of(&refused)).0 {
                    said += 1;
                }
            }
        }
        assert_eq!(said, 0);
        assert!(tries < 60, "{tries} tries in a day");
    }

    #[test]
    fn a_copy_outside_an_installation_reports_no_missing_worker() {
        assert!(!is_a_report(MISSING, Some(false)));
        assert!(is_a_report(MISSING, Some(true)) && is_a_report(MISSING, None));
        assert!(is_a_report("PermissionDenied (os 5)", Some(false)));
    }

    /// The report says the cause: production's 138 said "an error of words alone".
    #[test]
    fn a_missing_worker_program_is_a_typed_cause_in_the_log() {
        use orbiters_core::app_log::Plain as _;
        let e = crate::worker::missing(std::path::Path::new("C:/somewhere/orbiters-capture.exe"));
        assert_eq!(e.plain(), MISSING);
        assert!(e.to_string().contains("orbiters-capture.exe"), "the person still reads where it was looked for");
        // And the program next to the tests' is indeed missing: spawn says the same.
        if !crate::worker::sibling_exe("orbiters-capture").is_file() {
            let e = crate::worker::WorkerHandle::spawn(|_| {}, |_| {}, || {}).err().expect("no worker next to the tests");
            assert_eq!(e.plain(), "capture worker missing");
        }
    }
}
