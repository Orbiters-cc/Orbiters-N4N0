//! VRChat's camera goes to "Flying" by itself as soon as OSC places it (`/usercamera/Pose`), and stays so: the sticks then fly the
//! lens instead of walking, and the hand no longer moves it. After a flight of ours (a 3D picture, a scan), Flying is what it was
//! before it: off when VRChat did not say, and never switched off for someone who had it on.
//!
//! What it was is kept from the first pose until the flight's end, so that every way out can put it back: the flight's own end
//! (finished, stopped, given up, or its thread broken: [`Flown`]'s drop), and whatever puts VRChat back meanwhile
//! ([`Controller::flying_back`]: the worker gone, the app closed). A camera closed under the flight takes no message: it gets
//! its own when it opens again ([`Controller::flying_camera_opened`]).

use super::{Controller, Shared};
use orbiters_core::locks::*;
use orbiters_core::osc::OscValue;
use std::time::{Duration, Instant};

pub(super) const FLYING: &str = "/usercamera/Flying";
/// VRChat drops a Flying that reaches it in the same frame as a pose, whatever their order: the pose wins and it flies on
/// (measured 2026-12-22; 0.1 s after the pose it is taken). Several frames of a slow VRChat.
pub(super) const AFTER_LAST_POSE: Duration = Duration::from_millis(250);
/// How long the app, closed during a flight, waits for that flight to bring the camera back.
const LANDS_WITHIN: Duration = Duration::from_millis(1000);

/// A flight under way (or one whose camera was closed under it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Flight {
    /// The recording it flies for.
    owner: u64,
    /// Whether the camera was Flying before it.
    before: bool,
    /// The flight is over, its camera was closed: Flying goes back once that camera is open.
    owed: bool,
}

/// Held by a flight from before its first pose: dropped, Flying is as it was, [`AFTER_LAST_POSE`]. Never dropped under the
/// start gate, which others wait for.
pub(super) struct Flown {
    ctl: Shared,
    owner: u64,
}

impl Drop for Flown {
    fn drop(&mut self) {
        std::thread::sleep(AFTER_LAST_POSE);
        self.ctl.flight_over(self.owner);
    }
}

impl Controller {
    /// Before the first pose of `owner`'s flight. A flight that takes over from another keeps what it was before that one.
    /// Waits for VRChat's answer (half a second at most): never under the start gate.
    pub(super) fn flight_begins(self: &Shared, owner: u64) -> Flown {
        let mut flight = self.flight.locked();
        let before = match *flight {
            Some(other) => other.before,
            None => self.flying_now() == Some(true),
        };
        *flight = Some(Flight { owner, before, owed: false });
        drop(flight);
        Flown { ctl: self.clone(), owner }
    }

    /// Whether VRChat's camera is Flying: its tree, else what it last sent.
    fn flying_now(&self) -> Option<bool> {
        let said = self.camera_values().into_iter().find(|(p, _)| p == FLYING).map(|(_, v)| v.truthy());
        said.or_else(|| self.osc_values.locked().latest.get(FLYING).and_then(|(v, _)| v.first().map(OscValue::truthy)))
    }

    /// Whether the pose VRChat sends is its lens flying apart from its panel: a flight of ours, or Flying as VRChat last said it. Asked at every
    /// pose VRChat sends: nothing is read from its tree, and a flight just beginning (it holds its state while it asks VRChat) is one.
    pub(super) fn lens_away(&self) -> bool {
        let ours = match self.flight.try_lock() {
            Ok(flight) => flight.is_some_and(|f| !f.owed),
            Err(std::sync::TryLockError::Poisoned(flight)) => flight.get_ref().is_some_and(|f| !f.owed),
            Err(std::sync::TryLockError::WouldBlock) => true,
        };
        ours || self.osc_values.locked().latest.get(FLYING).and_then(|(v, _)| v.first().map(OscValue::truthy)) == Some(true)
    }

    /// `owner`'s flight sends no further pose. Nothing when another flight has the camera by now: that one's end does it. A
    /// recording that is not a flight does not matter: the lens stays where it is.
    fn flight_over(&self, owner: u64) {
        let mut flight = self.flight.locked();
        let Some(mine) = flight.filter(|f| f.owner == owner) else { return };
        self.send_flying_back(mine);
        let closed = self.view().camera_open_said == Some(false);
        *flight = (closed && !mine.before).then_some(Flight { owed: true, ..mine });
    }

    /// VRChat is put back as it was while a flight may still be under way: Flying too. The flight's own end says it again,
    /// after its last pose.
    pub(super) fn flying_back(&self) {
        let flight = self.flight.locked();
        if let Some(flight) = *flight {
            self.send_flying_back(flight);
        }
    }

    /// The app closes: a flight under way, whose recording was just stopped, brings the camera back first.
    pub(super) fn await_flight(&self) {
        let until = Instant::now() + LANDS_WITHIN;
        while self.flight.locked().is_some_and(|f| !f.owed) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// VRChat's camera was opened: one closed under a flight gets what that flight owed it.
    pub(super) fn flying_camera_opened(&self) {
        let mut flight = self.flight.locked();
        if let Some(owed) = flight.filter(|f| f.owed) {
            self.send_flying_back(owed);
            *flight = None;
        }
    }

    fn send_flying_back(&self, flight: Flight) {
        if flight.before {
            return;
        }
        let mut sent = false;
        self.on_recording_camera(|| sent = self.with_osc(|o| o.send(FLYING, vec![rosc::OscType::Bool(false)])).is_some_and(|r| r.is_ok()));
        if sent {
            self.osc_values.locked().latest.record(FLYING.to_string(), vec![OscValue::Bool(false)], orbiters_core::clock::now_ns());
        }
    }
}

#[cfg(test)]
#[path = "flying_tests.rs"]
mod tests;
