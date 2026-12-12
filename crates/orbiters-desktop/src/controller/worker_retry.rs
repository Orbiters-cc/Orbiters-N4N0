//! When the app starts the capture worker again on its own after a start failed (batch 1214). Production reports 478,
//! 480, 481 and 486 (138 from one account over a week): a copy of the app without `orbiters-capture` next to it tried to
//! start the worker at every tick that asked it something (the microphones every 15 ticks, each new world) and warned each
//! time. A failed start is now tried again after a wait that doubles up to [`LONGEST_WAIT`], and a cause is said once per
//! run. A person's own request (a recording, a 3D picture) still tries at once and shows its error.

use std::time::{Duration, Instant};

/// The wait after the first failed start.
pub(crate) const FIRST_WAIT: Duration = Duration::from_secs(30);
/// The wait never grows past this.
pub(crate) const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Default)]
pub(crate) struct WorkerRetry {
    /// Failed starts in a row.
    failures: u32,
    /// No start on the app's own before this.
    next_try: Option<Instant>,
    /// The causes the log was told this run (their log words: kind and code, never a path).
    said: Vec<String>,
}

impl WorkerRetry {
    /// Whether the app may try to start the worker on its own at `now`.
    pub(crate) fn may_try(&self, now: Instant) -> bool {
        self.next_try.is_none_or(|at| now >= at)
    }

    /// A start failed at `now` with `cause`: whether the log is to say it (the first time this run), and the wait before
    /// the next try.
    pub(crate) fn failed(&mut self, now: Instant, cause: String) -> (bool, Duration) {
        self.failures = self.failures.saturating_add(1);
        let wait = FIRST_WAIT.saturating_mul(1u32 << (self.failures - 1).min(16)).min(LONGEST_WAIT);
        self.next_try = Some(now + wait);
        let say = !self.said.contains(&cause);
        if say {
            self.said.push(cause);
        }
        (say, wait)
    }

    /// The worker started: the next failure waits [`FIRST_WAIT`] again. A cause already said is not said again this run.
    pub(crate) fn started(&mut self) {
        self.failures = 0;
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
            if retry.may_try(now) {
                tries += 1;
                if retry.failed(now, "capture worker missing".into()).0 {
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
            retry.failed(start, "capture worker missing".into());
        }
        assert!(!retry.may_try(start + Duration::from_secs(29 * 60)));
        retry.started();
        assert!(retry.may_try(start));
        assert_eq!(retry.failed(start, "capture worker missing".into()), (false, FIRST_WAIT));
    }

    /// The report says the cause: production's 138 said "an error of words alone".
    #[test]
    fn a_missing_worker_program_is_a_typed_cause_in_the_log() {
        use orbiters_core::app_log::Plain as _;
        let e = crate::worker::missing(std::path::Path::new("C:/somewhere/orbiters-capture.exe"));
        assert_eq!(e.plain(), "capture worker missing");
        assert!(e.to_string().contains("orbiters-capture.exe"), "the person still reads where it was looked for");
        // And the program next to the tests' is indeed missing: spawn says the same.
        if !crate::worker::sibling_exe("orbiters-capture").is_file() {
            let e = crate::worker::WorkerHandle::spawn(|_| {}, |_| {}, || {}).err().expect("no worker next to the tests");
            assert_eq!(e.plain(), "capture worker missing");
        }
    }
}
