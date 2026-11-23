//! The app's camera lent to another VRChat of this computer (a marked one, `crate::roster`) for one picture, and given back to
//! the person's: whose process, log, OSC and camera the app follows meanwhile.

// Without the add-on (the feature `bridge` off) nothing asks for most of this; its tests still run.
#![cfg_attr(not(feature = "bridge"), allow(dead_code))]

use super::Controller;
use crate::roster::SideMark;
use orbiters_core::osc::{Latest, OscValue};
use std::net::SocketAddr;
use std::time::Instant;

impl Controller {
    /// Lends the app to a marked VRChat for a 3D picture (`None`: gives it back to the person's VRChat): the
    /// process and log watchers follow it, OSC goes to its input port and its tree, its datagrams are taken, and what it
    /// said of its camera and avatar is what the app knows now.
    pub(crate) fn lend_vrchat(&self, to: Option<SideMark>, values: Option<Latest>) {
        // One lend or give-back at a time, whole: two threads never interleave their four steps
        // (CTL2-5).
        let _one = self.lend_gate.lock().unwrap_or_else(|e| e.into_inner());
        match &to {
            Some(mark) => {
                self.sides.lend(Some(&mark.session));
            }
            None => {
                self.sides.lend(None);
            }
        }
        let route = to.as_ref().and_then(|m| m.query.map(|q| (SocketAddr::from(([127, 0, 0, 1], m.osc_in)), q)));
        let _ = self.with_osc(|o| o.lend(route));
        // Another VRChat's camera from here: an answer asked before the loan (or the give-back) is not this one's.
        self.camera_route_changed();
        let mut osc = self.osc_values.lock().unwrap();
        // The camera's opening was heard on that VRChat's own out port: the proof the app asks of a live
        // camera before it records (`require_live_camera`) is that VRChat's, not a value the app wrote.
        let camera_open = values.as_ref().and_then(|v| v.first(super::CAMERA_MODE)).map(|m| matches!(m, OscValue::Int(mode) if mode != 0));
        osc.camera_received = camera_open;
        osc.camera_command = None;
        osc.camera_commanded.clear();
        match values {
            Some(values) => {
                for (address, (args, at)) in values.iter() {
                    osc.latest.record(address.clone(), args.clone(), *at);
                }
            }
            // The person's VRChat says its own camera again when it moves: the lent one's pose is not theirs.
            None => {
                let mut kept = Latest::default();
                for (address, (args, at)) in osc.latest.iter().filter(|(a, _)| a.as_str() != super::burst::POSE) {
                    kept.record(address.clone(), args.clone(), *at);
                }
                osc.latest = kept;
            }
        }
        drop(osc);
        self.update(|s| s.camera_open_said = camera_open);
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

    /// Gives the camera back: the app follows the person's VRChat (or the one they chose) again.
    pub(super) fn take_camera_back(&self) {
        *self.camera_loan_ends.lock().unwrap() = None;
        self.lend_vrchat(None, None);
    }

    /// What was lent or held and not given back in its time is over (each look at the VRChats running): a holder that died
    /// leaves the person's camera and reconstructions theirs.
    pub(super) fn end_lapsed_leases(self: &super::Shared) {
        let now = Instant::now();
        let loan = { *self.camera_loan_ends.lock().unwrap() };
        if loan.is_some_and(|ends| ends <= now) {
            eprintln!("the camera was lent and not given back in time: taken back"); // i18n: not shown (diagnostics)
            self.take_camera_back();
        }
        let held = { *self.reconstructions_held_until.lock().unwrap() };
        if held.is_some_and(|until| until <= now) {
            *self.reconstructions_held_until.lock().unwrap() = None;
            self.next_reconstruction();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::{Driver, VrchatRun};

    fn run(pid: u32, profile: u32, osc_in: u16, driver: Driver) -> VrchatRun {
        VrchatRun { pid, started_s: 10, profile, profile_known: true, log: None, osc_in, query: None, account: None, world: None, desktop: Some(true), camera: None, driver }
    }

    fn mark() -> SideMark {
        SideMark { session: "p1-test".into(), profile: 1, osc_in: 9010, osc_out: 9011, pid: Some(20), log: None, query: Some(([127, 0, 0, 1], 60102).into()) }
    }

    /// A loan not given back ends by itself, on the VRChat the person chose meanwhile; a hold of reconstructions too.
    #[test]
    fn what_is_lent_or_held_ends_by_itself_and_goes_back_to_the_person() {
        let ctl = Controller::new(orbiters_core::settings::Settings::default());
        ctl.sides.put(mark());
        ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(20, 1, 9010, Driver::Person)]);
        ctl.follow_target();
        assert_eq!(*ctl.followed.lock().unwrap(), Some(5));
        assert!(ctl.sides.lend(Some("p1-test")));
        ctl.lend_vrchat(Some(mark()), Some(Latest::default()));
        *ctl.camera_loan_ends.lock().unwrap() = Some(Instant::now() + std::time::Duration::from_secs(60));
        ctl.end_lapsed_leases();
        assert_eq!((*ctl.followed.lock().unwrap(), ctl.sides.lent().is_some()), (Some(20), true), "in its time");
        // The person starts another of theirs and chooses it while it is lent.
        ctl.sides.set_roster(vec![run(5, 0, 9000, Driver::Person), run(6, 2, 9000, Driver::Person), run(20, 1, 9010, Driver::Person)]);
        ctl.sides.choose(Some(6));
        *ctl.camera_loan_ends.lock().unwrap() = Some(Instant::now());
        *ctl.reconstructions_held_until.lock().unwrap() = Some(Instant::now());
        ctl.end_lapsed_leases();
        assert_eq!((*ctl.followed.lock().unwrap(), ctl.sides.lent().is_some()), (Some(6), false), "back on the one they chose");
        assert_eq!((*ctl.camera_loan_ends.lock().unwrap(), *ctl.reconstructions_held_until.lock().unwrap()), (None, None));
        // Nothing lent, nothing held: nothing changes.
        ctl.end_lapsed_leases();
        assert_eq!(*ctl.followed.lock().unwrap(), Some(6));
    }
}
