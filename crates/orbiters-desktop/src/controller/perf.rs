//! The service's side of the performance self-check (`crate::perf`): a sample every ten seconds while VRChat or SteamVR
//! runs (every minute otherwise), the hint said once in the window, and the Performance report made and sent on request.

use orbiters_core::app_log::OrLog as _;
use orbiters_core::locks::*;
use super::{Controller, Shared};
use crate::perf::{self, Command, ReportView};
use super::NoticeKind;
use std::time::{Duration, Instant};

impl Controller {
    pub(super) fn start_perf(self: &Shared) {
        let mut next = Instant::now() + Duration::from_millis(100);
        self.schedule(super::scheduler::Lane::Local, "perf", |_| (), move |ctl| {
            if ctl.quitting.load(std::sync::atomic::Ordering::Relaxed) {
                return super::scheduler::Step::Done;
            }
            let now = Instant::now();
            if now < next {
                return super::scheduler::Step::Wait(Some(next.saturating_duration_since(now)));
            }
            let snap = ctl.view();
            let mode = match (snap.vrchat.running, snap.steamvr.running) {
                (true, true) => "vr",
                (true, false) => "desktop",
                (false, true) => "steamvr",
                (false, false) => "idle",
            };
            next = Instant::now() + if mode == "idle" { perf::QUIET_WINDOW } else { perf::WINDOW };
            let began = Instant::now();
            let (line, lines) = {
                let mut keeper = perf::keeper().locked();
                match keeper.sample(Instant::now(), mode, perf::features(&snap)) {
                    Some(line) => (Some(line), Some(keeper.lines())),
                    None => (None, None),
                }
            };
            usage_sample(ctl, &snap, line.as_ref(), began);
            if let Some(lines) = lines {
                ctl.perf_follow(&lines);
            }
            super::scheduler::Step::Wait(Some(next.saturating_duration_since(Instant::now())))
        });
    }

    /// The hint of the last minute: in the window's state, and said once as a notice (unless muted).
    fn perf_follow(self: &Shared, lines: &[perf::Line]) {
        let muted = perf::hints_muted();
        let hint = perf::hint(lines).filter(|h| !muted.contains(&h.key));
        if let Some(h) = &hint {
            let tell = perf::keeper().locked().to_tell(h, &muted);
            if tell {
                let (title, advice) = h.words();
                crate::overlay::vr_log::line(&format!("performance self-check: {} ({:?})", h.key, h.part)); // i18n: not shown (a log's line)
                self.notify(NoticeKind::Info, format!("{title}. {advice}"));
            }
        }
        self.update_if(|s| {
            if s.perf.hint == hint {
                return false;
            }
            s.perf.hint = hint.clone();
            true
        });
    }

    /// What the window asks: a report made, sent, put away, or a hint muted.
    pub fn perf(self: &Shared, command: Command) {
        match command {
            Command::Make => {
                let already = self.view().perf.report.as_ref().is_some_and(|r| r.making || r.sending);
                if already {
                    return;
                }
                self.set_perf_report(Some(ReportView { making: true, ..Default::default() }));
                let ctl = self.clone();
                std::thread::Builder::new().name("perf-report".into()).spawn(move || {
                    let lines = perf::keeper().locked().lines();
                    let report = perf::report::make(&lines, &ctl.view());
                    let summary = perf::report::summary(&report);
                    let (path, error) = match perf::report::save(&report) {
                        Ok(p) => (Some(p), None),
                        Err(e) => (None, Some(e.to_string())),
                    };
                    *ctl.perf_last.locked() = Some(report);
                    ctl.set_perf_report(Some(ReportView { making: false, path, summary, sending: false, sent: None, error }));
                }).or_log("a thread could not be started");
            }
            Command::Send => {
                let Some(report) = self.perf_last.locked().clone() else { return };
                let Some(view) = self.view().perf.report.clone().filter(|r| !r.making && !r.sending) else { return };
                self.set_perf_report(Some(ReportView { sending: true, sent: None, error: None, ..view.clone() }));
                let ctl = self.clone();
                std::thread::Builder::new().name("perf-send".into()).spawn(move || {
                    let sent = perf::report::send(&report);
                    match &sent {
                        Ok(()) => {}
                        // (The computer without its connection: the page says it was not sent.)
                        Err(e @ perf::report::NotSent::NotReached(why)) if super::streak::passing_ureq(why) => log_info!("performance report: {e}", e = e), // i18n: not shown (a log's line)
                        Err(e) => log_warn!("performance report: {e}", e = e), // i18n: not shown (a log's line)
                    }
                    ctl.set_perf_report(Some(ReportView { sending: false, sent: Some(sent.is_ok()), error: sent.err().map(|e| e.to_string()), ..view }));
                }).or_log("a thread could not be started");
            }
            Command::Mute(key) => {
                perf::mute_hint(&key);
                self.update_if(|s| {
                    let had = s.perf.hint.as_ref().is_some_and(|h| h.key == key);
                    if had {
                        s.perf.hint = None;
                    }
                    had
                });
            }
            Command::Close => self.set_perf_report(None),
        }
    }

    fn set_perf_report(&self, report: Option<ReportView>) {
        self.update_if(|s| {
            if s.perf.report == report {
                return false;
            }
            s.perf.report = report;
            true
        });
    }
}

/// The beta's performance figures (`crate::usage::perf`): the self-check's sample with the GPU's counters and what N4N0 was doing, into
/// the usage statistics' spool, while they are on. `began` is when the self-check's own sample started: the time to here is what the
/// figures cost, the self-check's system call included, with what one of the recorder's readings cost. The graphics card's
/// figures are those readings' mean over the sample (`perf::recorder`): the graphs and the statistics have one reading of it.
fn usage_sample(ctl: &Controller, snap: &crate::state::Snapshot, line: Option<&perf::Line>, began: Instant) {
    use crate::usage::perf as up;
    let (gpu, readings) = ctl.recorder.locked().since_last_sample();
    let Some(spool) = crate::usage::spool::current() else { return };
    let enabled = snap.settings.usage.enabled;
    spool.origin(up::agent_driving(snap));
    spool.collecting(ctl.usage_stamp());
    if !enabled {
        spool.perf(Default::default(), false);
        return;
    }
    let Some(line) = line else { return };
    let (sessions, screens) = spool.context();
    let active = up::active(snap, line, &screens);
    let context = up::Context { mode: line.mode.clone(), screens, sessions, active };
    let sample = up::sample(line, gpu.as_ref(), context, crate::usage::now_ms(), began.elapsed() + readings);
    spool.perf(sample, true);
}
