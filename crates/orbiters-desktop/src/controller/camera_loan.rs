//! The app's camera lent to another VRChat of this computer (a marked one, `crate::roster`) for one picture, and given back to
//! the person's: whose process, log, OSC and camera the app follows meanwhile.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use super::Controller;
use crate::roster::SideMark;
use orbiters_core::osc::Latest;
use std::cell::RefCell;
use std::net::SocketAddr;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A loan of the camera: its own number (never another's), and its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Loan {
    pub id: u64,
    pub ends: Instant,
}

/// Whose camera the app follows: the VRChat's process, and the loan it is followed under (the person's: none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct CameraOwner {
    pub process: Option<u32>,
    pub loan: Option<u64>,
}

impl CameraOwner {
    /// Whether `now` is this one: the same loan (or none), and the same VRChat when this one was known.
    pub(super) fn still(self, now: Self) -> bool {
        self.loan == now.loan && (self.process.is_none() || self.process == now.process)
    }
}

/// A start that goes no further because VRChat's camera is not open, as far as is known: in whichever words the person is told.
#[derive(Clone, Copy, Debug)]
pub(super) struct CameraNotOpen(pub &'static str);

impl std::fmt::Display for CameraNotOpen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for CameraNotOpen {}

/// A step of a recording's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StartStep {
    /// Asked for.
    Asked,
    /// Accepted: it has its number, and the worker has been told nothing.
    Accepted(u64),
    /// About to change something of the camera and the avatar for it.
    Setup(u64),
}

/// A recording's start made for the add-on, on this thread: leave is taken under the start gate at each of its steps, and the
/// start ends where it is refused.
#[derive(Clone)]
pub(super) struct AddonStart {
    pub leave: Rc<dyn Fn(StartStep) -> anyhow::Result<super::through::Sending>>,
}

thread_local! {
    static STARTING: RefCell<Option<AddonStart>> = const { RefCell::new(None) };
}

/// The start being made for the add-on on this thread. Anybody else's is the person's.
pub(super) fn addon_start() -> Option<AddonStart> {
    STARTING.with(|s| s.borrow().clone())
}

impl Controller {
    /// Runs `start` (a recording's start) as the add-on's.
    pub(super) fn start_for_addon<R>(&self, start_of: AddonStart, start: impl FnOnce() -> R) -> R {
        struct Over;
        impl Drop for Over {
            fn drop(&mut self) {
                STARTING.with(|s| s.borrow_mut().take());
            }
        }
        STARTING.with(|s| *s.borrow_mut() = Some(start_of));
        let _over = Over;
        start()
    }

    /// Lends the app's camera to a marked VRChat, which the app follows from here: its process and log, its OSC input port and
    /// tree, its datagrams, and what it said of its camera and avatar (`values`, `camera`: as the app itself read them). The
    /// loan's number; `None` while it is lent already. It ends by itself after `lasts`.
    pub(super) fn lend_camera(&self, mark: &SideMark, values: Latest, camera: Option<bool>, lasts: Duration) -> Option<u64> {
        // One lend or give-back at a time, whole: two threads never interleave their steps (CTL2-5).
        let _one = self.lend_gate.lock().unwrap_or_else(|e| e.into_inner());
        if self.camera_loan.lock().unwrap().is_some() || !self.sides.lend(Some(&mark.session)) {
            return None;
        }
        let id = self.camera_loans.fetch_add(1, Ordering::Relaxed) + 1;
        *self.camera_loan.lock().unwrap() = Some(Loan { id, ends: Instant::now() + lasts });
        self.route_camera(Some(mark), Some(values), camera);
        Some(id)
    }

    /// Whether loan `id` is the one there is, and in its time (looked at or not since).
    pub(super) fn loan_is(&self, id: u64) -> bool {
        self.camera_loan.lock().unwrap().is_some_and(|l| l.id == id && l.ends > Instant::now())
    }

    /// Ends loan `id`, that one only: the app follows the person's VRChat again. One ended already, and another made since,
    /// is left alone.
    pub(super) fn return_camera(&self, id: u64) -> bool {
        self.end_loan(|l| l.id == id)
    }

    /// The person records, or chooses a VRChat: the camera is theirs at once, whoever it is lent to.
    pub(super) fn person_takes_camera(&self) {
        if self.end_loan(|_| true) {
            eprintln!("the camera was lent, and the person takes it"); // i18n: not shown (diagnostics)
        }
    }

    /// A loan not given back in its time is over, whatever became of its holder.
    pub(super) fn end_lapsed_loan(&self) {
        if self.end_loan(|l| l.ends <= Instant::now()) {
            eprintln!("the camera was lent and not given back in time: taken back"); // i18n: not shown (diagnostics)
        }
    }

    fn end_loan(&self, ends: impl Fn(&Loan) -> bool) -> bool {
        let _one = self.lend_gate.lock().unwrap_or_else(|e| e.into_inner());
        {
            // Compared and cleared inside the gate: never another's loan.
            let mut loan = self.camera_loan.lock().unwrap();
            if !loan.as_ref().is_some_and(&ends) {
                return false;
            }
            *loan = None;
        }
        self.sides.lend(None);
        self.route_camera(None, None, None);
        true
    }

    /// Points the app at the VRChat of `to` (`None`: the person's). Called inside the gate.
    fn route_camera(&self, to: Option<&SideMark>, values: Option<Latest>, camera: Option<bool>) {
        let route = to.and_then(|m| m.query.map(|q| (SocketAddr::from(([127, 0, 0, 1], m.osc_in)), q)));
        let _ = self.with_osc(|o| o.lend(route));
        // Another VRChat's camera from here: an answer asked before the loan (or the give-back) is not this one's.
        self.camera_route_changed();
        let mut osc = self.osc_values.lock().unwrap();
        osc.camera_received = camera;
        osc.camera_command = None;
        osc.camera_commanded.clear();
        match values {
            Some(values) => {
                for (address, (args, at)) in values.iter() {
                    osc.latest.record(address.clone(), args.clone(), *at);
                }
            }
            // The person's VRChat says its own camera again when it moves: the lent one's pose is not theirs.
            None => osc.latest.forget(super::burst::POSE),
        }
        drop(osc);
        self.update(|s| s.camera_open_said = camera);
        match to.and_then(|m| m.pid) {
            // What was just put in is this VRChat's: followed as it stands.
            Some(pid) => *self.followed.lock().unwrap() = Some(pid),
            // Back to the VRChat the person's capture follows (theirs, or the one they chose), with its own camera state.
            None => {
                *self.followed.lock().unwrap() = None;
                self.follow_target();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::{Driver, VrchatRun};

    fn run(pid: u32, profile: u32, osc_in: u16, driver: Driver) -> VrchatRun {
        VrchatRun { pid, started_ns: orbiters_booster::vrchat::BornNs::of_ns(10_000_000_000), profile, profile_known: true, log: None, osc_in, query: None, account: None, account_sure: true, log_sure: true, signed_out: false, one_profile: true, world: None, desktop: Some(true), camera: None, driver }
    }

    fn mark() -> SideMark {
        SideMark { session: "p1-test".into(), profile: 1, osc_in: 9010, osc_out: 9011, pid: Some(20), log: None, query: Some(([127, 0, 0, 1], 60102).into()) }
    }

    fn controller() -> super::super::Shared {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.sides.put(mark());
        ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(20, 1, 9010, Driver::Person)]);
        ctl.follow_target();
        ctl
    }

    /// A loan not given back ends by itself, on the VRChat the person chose meanwhile.
    #[test]
    fn a_loan_ends_by_itself_and_the_camera_goes_back_to_the_person() {
        let ctl = controller();
        assert_eq!(*ctl.followed.lock().unwrap(), Some(5));
        let id = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
        ctl.end_lapsed_loan();
        assert_eq!((*ctl.followed.lock().unwrap(), ctl.sides.lent().is_some(), ctl.loan_is(id)), (Some(20), true, true), "in its time");
        ctl.camera_loan.lock().unwrap().as_mut().unwrap().ends = Instant::now();
        ctl.end_lapsed_loan();
        assert_eq!((*ctl.followed.lock().unwrap(), ctl.sides.lent().is_some(), ctl.loan_is(id)), (Some(5), false, false));
        // Nothing lent: nothing changes.
        ctl.end_lapsed_loan();
        assert_eq!(*ctl.followed.lock().unwrap(), Some(5));
    }

    /// Only the loan it names ends: one given back twice, or late, never ends the one made since.
    #[test]
    fn a_late_release_never_ends_the_next_loan() {
        let ctl = controller();
        let first = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
        assert_eq!(ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)), None, "one at a time, its own holder's included: no loan is made longer by asking again");
        assert!(ctl.return_camera(first));
        let second = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
        assert!(!ctl.return_camera(first) && ctl.loan_is(second) && *ctl.followed.lock().unwrap() == Some(20));
        // Both at once, many times: never two, and never one ended by the other's number.
        assert!(ctl.return_camera(second));
        for _ in 0..50 {
            let id = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
            let ends: Vec<bool> = std::thread::scope(|s| [id, first, id].map(|n| s.spawn({ let ctl = &ctl; move || ctl.return_camera(n) })).map(|t| t.join().unwrap()).to_vec());
            assert_eq!(ends.iter().filter(|e| **e).count(), 1);
            assert_eq!(*ctl.followed.lock().unwrap(), Some(5));
        }
    }

    /// The person choosing a VRChat, or recording, has the camera at once.
    #[test]
    fn the_person_takes_the_camera_at_any_moment() {
        let ctl = controller();
        let id = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
        ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(6, 2, 9000, Driver::Person), run(20, 1, 9010, Driver::Person)]);
        ctl.choose_vrchat(Some(6)).unwrap();
        assert_eq!((ctl.loan_is(id), *ctl.followed.lock().unwrap()), (false, Some(6)));
        let id = ctl.lend_camera(&mark(), Latest::default(), None, Duration::from_secs(60)).unwrap();
        assert_eq!(*ctl.followed.lock().unwrap(), Some(20));
        // A press on Record: refused or not (no camera is open here), the camera is the person's from the press on.
        let _ = ctl.start_capture(super::super::CapturePurpose::CameraOverlay);
        assert_eq!((ctl.loan_is(id), *ctl.followed.lock().unwrap()), (false, Some(6)));
    }
}
