//! Inspect a stuck overlay from outside its render thread. A successful OpenVR call is
//! acceptance of a texture, not proof it reached the display.
use orbiters_core::frame_progress::{self, Work};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Progress {
    counts: (u64, u64),
    waiting: Option<Instant>,
    reported: bool,
}

impl Progress {
    fn stalled(&mut self, now: Instant, counts: (u64, u64), pending: bool) -> bool {
        let (accepted, refused) = std::mem::replace(&mut self.counts, counts);
        if counts.0 != accepted || (!pending && counts.1 == refused) {
            self.waiting = None;
            self.reported = false;
        }
        if !pending && counts.1 == refused {
            return false;
        }
        let since = *self.waiting.get_or_insert(now);
        if self.reported || now.duration_since(since) <= Duration::from_secs(1) {
            return false;
        }
        self.reported = true;
        true
    }
}

pub(super) struct Watch(Arc<AtomicU64>);

impl Watch {
    pub(super) fn turn(&self) {
        self.0.fetch_add(1, Relaxed);
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.0.store(u64::MAX, Relaxed);
    }
}

pub(super) fn watch() -> Watch {
    let turns = Arc::new(AtomicU64::new(0));
    let watch = Watch(turns.clone());
    // SAFETY: returns the id of this (render) thread without taking a handle.
    let render = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
    // Never join a diagnostic worker that could itself be waiting for the graphics driver.
    let _ = std::thread::Builder::new().name("overlay-watch".into()).spawn(move || {
        let mut progress = Progress::default();
        let mut last = 0;
        loop {
            // Four looks a second find a stall of a second as well as ten did (batch 1230 idle: six fewer wake-ups a second).
            std::thread::sleep(Duration::from_millis(250));
            let turn = turns.load(Relaxed);
            if turn == u64::MAX {
                break;
            }
            // A capture or GPU wait can also strand the renderer before the submission.
            // An idle overlay still turns but need not submit a texture.
            let stuck = turn != 0 && turn == last;
            last = turn;
            let pending = stuck || frame_progress::active().any(|(_, work)| matches!(work, Work::Submit | Work::Upload | Work::FrameSync));
            if progress.stalled(Instant::now(), frame_progress::counts(), pending) {
                report(progress.counts, render, stuck);
            }
        }
    });
    watch
}

fn report((accepted, refused): (u64, u64), render: u32, stuck: bool) {
    use crate::{perf, vr_log};
    let pid = std::process::id();
    let log = |s: String| vr_log::append("overlay-exits.log", Some(vr_log::ROTATE_AT), format!("{} pid={pid} {s}\n", orbiters_core::now_utc_iso())); // i18n: not shown (local exit journal)
    // Preserve the original stacks of work even if collecting GPU counters then blocks.
    let threads: Vec<_> = frame_progress::active().collect();
    log(format!("OpenVR no acceptance >1s accepted={accepted} refused={refused} render={render} stuck={stuck} threads={threads:?}")); // i18n: not shown (local exit journal)
    let mut gpu = perf::gpu::Gpu::open();
    let _ = gpu.as_mut().and_then(|gpu| gpu.sample());
    let before = perf::system_times();
    std::thread::sleep(Duration::from_millis(300));
    let cpu = before.zip(perf::system_times()).and_then(|((b, t), (busy, total))| (total > t).then(|| 100 * busy.saturating_sub(b) / (total - t)));
    let sample = gpu.as_mut().and_then(|gpu| gpu.sample());
    let system = sample.as_ref().map(|g| g.system.round());
    let overlay = sample.map(|g| g.of(&[pid]).0.round());
    log(format!("OpenVR load percent cpu={cpu:?} gpu={system:?} overlay_gpu={overlay:?} now={:?}", frame_progress::counts())); // i18n: not shown (local exit journal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_blocked_submission_keeps_nested_work_on_the_right_thread() {
        // SAFETY: this test's calling thread.
        let tid = unsafe { windows::Win32::System::Threading::GetCurrentThreadId() };
        let here = || frame_progress::active().filter(|(id, _)| *id == tid).map(|(_, work)| work).collect::<Vec<_>>();
        let result = frame_progress::submit(|| {
            let _capture = frame_progress::doing(Work::Capture);
            let map = frame_progress::doing(Work::GpuMap);
            let marks = here();
            assert!(marks.contains(&Work::Submit) && marks.contains(&Work::Capture) && marks.contains(&Work::GpuMap));
            drop(map);
            assert!(!here().contains(&Work::GpuMap));
            Err(())
        });
        assert_eq!(result, Err(()));
        assert!(here().is_empty());
    }

    #[test]
    fn idle_is_quiet_and_one_submission_reports_once_until_recovery() {
        let mut p = Progress::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(!p.stalled(at(0), (0, 0), false));
        assert!(!p.stalled(at(3000), (0, 0), true));
        assert!(!p.stalled(at(4000), (0, 0), true));
        assert!(p.stalled(at(4100), (0, 0), true));
        assert!(!p.stalled(at(6000), (0, 0), true));
        assert!(!p.stalled(at(6100), (1, 0), true));
        assert!(p.stalled(at(7200), (1, 0), true));
    }

    #[test]
    fn continuing_refusals_count_but_a_single_error_and_idle_do_not() {
        let mut p = Progress::default();
        let start = Instant::now();
        assert!(!p.stalled(start, (0, 1), false));
        assert!(!p.stalled(start + Duration::from_secs(2), (0, 1), false));
        assert!(!p.stalled(start + Duration::from_secs(3), (0, 2), false));
        assert!(p.stalled(start + Duration::from_secs(5), (0, 19), false));
        assert!(!p.stalled(start + Duration::from_secs(6), (1, 20), false));
    }
}
