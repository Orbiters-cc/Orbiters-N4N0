//! N4N0's world anchor on the avatar (batch 2026-11-30, M round 2; the Toolkit's `N4N0Installer.World`): while the overlay shows a
//! 3D capture that stays in VRChat's world ([`super::Controller::set_world_motion`]), the anchor is dropped (`N4N0/World/Hold` on,
//! over OSC, to the avatar's own local parameter); its eight readings come back over OSC and go to the overlay with VRChat's
//! speeds ([`crate::ipc::ToClient::Locomotion`]), where `orbiters_translate::motion::Locomotion` measures the world's motion from
//! them. A reading near its receiver's edge (the player walked away from it, or was teleported) drops it anew where the head is:
//! off, then on as soon as VRChat says the anchor is back at the head (point A reads 1 at the eyes' receiver: about 20 ms in
//! VRChat 2026-11-30, desktop), or after [`RELEASE_AT_MOST`] if it says nothing; the overlay is told each (`N4N0/World/Hold` 0
//! and 1 in its values): readings are not used while the anchor follows the head, and nothing is compared across a drop.
//! Meanwhile only the sticks say how the world moves, so the drop is as short as VRChat allows. An avatar without the anchor
//! ignores the parameter: nothing else is sent, and nothing to the account.
//!
//! **Another avatar** (`/avatar/change`, batch 1205: the owner wore one without N4N0 and came back, and the tracking was "very
//! bad"): the overlay is told to forget the last avatar's anchor ([`ANCHOR_AVATAR`]: its readings, its scale, the drop) and that it
//! is not held; the new avatar's anchor follows its head until it is held, which is done on its first reading (its parameters
//! exist then: a Hold sent with the change itself may reach an avatar not loaded yet), or after [`AVATAR_HOLD_AT_MOST`] if none
//! comes (an avatar without N4N0 says nothing: holding it is harmless, and the overlay then says there is no anchor).
//!
//! **Held where nothing reads it** (batch 1206, a live run in the VR sandbox: a fall at 32 m/s and a respawn): let go near the
//! edge, VRChat said nothing of the anchor coming back to the head, the wait held it anyway, still out of reach; every reading
//! then stayed 0, VRChat sends a value only when it changes, and nothing came for the four minutes left of the run (the sticks
//! alone carried the world). Now an avatar whose anchor has spoken that says nothing for [`SILENT_AFTER_HOLD`] after a hold is
//! let go and held again, until it reads: a respawn, a far teleport or a seat that carried the player off are dropped anew
//! where the player is.
//!
//! **Held far away before this start** (batch 1227 round 9, the VR sandbox: the app started again after a respawn): the Hold
//! parameter was still on from the last run, the anchor stayed where that run dropped it, out of reach, every reading 0 and
//! unchanged, so nothing ever came and the rule above (only for an anchor that has spoken) never let it go; the world followed
//! the sticks alone for the whole run. The same happens after an update, a crash or turning translation on again somewhere else.
//! Now the first silent hold of an avatar whose anchor has not spoken yet lets it go once too: an anchor out of reach comes back
//! to the head and reads; an avatar without N4N0 gets one ignored let-go and is left alone after it.

use orbiters_core::locks::*;
use orbiters_core::vrchat_log::LogEvent;
use orbiters_translate::motion::{anchor_value, ANCHOR_AVATAR, ANCHOR_EDGE, ANCHOR_HOLD, ANCHOR_LET_GO_AFTER_SILENCE_S, ANCHOR_SILENCE_S, TRACKING_SCALE};
use std::time::{Duration, Instant};

/// How long the anchor follows the head at most before it is held again, when VRChat does not say it is back at the head
/// (its animator sees the parameter off a frame or two later: about 20 ms at 90 Hz).
const RELEASE_AT_MOST: Duration = Duration::from_millis(150);
/// Point A's reading at the receivers' middle while the anchor follows the head (1: at the receiver): `N4N0/World/A0`, or
/// `N4N0/World/Eyes/A0` on the second anchor (`orbiters_translate::motion::AnchorFrame`).
const A_AT_HEAD: f32 = 0.9999;
/// After another avatar, held this long at the latest when its anchor says nothing (an avatar without N4N0, or one whose readings
/// do not change until it is held): the time VRChat takes to make a new avatar's parameters (`super::KIT_SETTLE`).
const AVATAR_HOLD_AT_MOST: Duration = Duration::from_millis(1500);
/// After a hold, this long without a single reading of an avatar whose anchor reads (a head is never still: its readings change
/// every frame) and it is held out of reach: dropped anew.
pub const SILENT_AFTER_HOLD: Duration = Duration::from_millis(500);

#[derive(Default)]
pub struct AnchorRuntime {
    /// The anchor is wanted held (a capture follows the world), and is being dropped anew since.
    held: bool,
    dropping_since: Option<Instant>,
    /// Drops so far, told to the overlay.
    drops: u32,
    /// Another avatar since then, and no reading of its anchor yet: it is held at its first.
    awaiting: Option<Instant>,
    /// VRChat's tracking scale as its log last said (batch 1206), told to the overlay with the anchor.
    pub tracking_scale: Option<f32>,
    /// The holds so far (each one's number), whether a reading came since the last, and whether this avatar's anchor ever read.
    holds: u64,
    heard_since_hold: bool,
    reads: bool,
    /// The one let-go for an anchor that has not spoken yet (this run, this avatar) was tried.
    unheard_tried: bool,
    /// The last reading, and when readings came back after a silence ([`ANCHOR_SILENCE_S`]).
    heard_at: Option<Instant>,
    back_from_silence: Option<Instant>,
}

/// The tracking scale the latest of these log lines says, if one does.
pub fn tracking_scale(events: &[LogEvent]) -> Option<f32> {
    events.iter().rev().find_map(|e| match e {
        LogEvent::TrackingScale { millionths } => Some(*millionths as f32 / 1e6),
        _ => None,
    })
}

/// What a reading asks of the service.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    Nothing,
    /// Hold the anchor again (told to VRChat and the overlay): back at the head after a drop, or the new avatar's first reading.
    HoldAgain,
    /// Let it follow the head to drop it anew where the head is now (near a receiver's edge).
    LetGo,
    /// The same, this much later: the readings just came back from a silence, and the overlay first takes from them what the
    /// sticks drifted meanwhile ([`ANCHOR_LET_GO_AFTER_SILENCE_S`]; let go at once, the new drop kept that drift for good).
    LetGoIn(Duration),
}

impl AnchorRuntime {
    /// The overlay wants the anchor held or not: whether that changes anything (then VRChat and the overlay are told).
    pub fn want(&mut self, on: bool) -> bool {
        if self.held == on {
            return false;
        }
        self.held = on;
        self.dropping_since = None;
        self.awaiting = None;
        self.drops += on as u32;
        true
    }

    /// VRChat changed avatars: whether the overlay is to be told (only while the anchor is wanted).
    pub fn avatar_changed(&mut self, now: Instant) -> bool {
        self.dropping_since = None;
        self.reads = false;
        self.unheard_tried = false;
        if !self.held {
            self.awaiting = None;
            return false;
        }
        self.awaiting = Some(now);
        true
    }

    /// A reading of the anchor came.
    pub fn reading(&mut self, name: &str, value: f32, now: Instant) -> Reading {
        if anchor_value(name).is_none() {
            return Reading::Nothing;
        }
        self.heard_since_hold = true;
        self.reads = true;
        if self.heard_at.is_some_and(|h| now.saturating_duration_since(h) >= Duration::from_secs_f64(ANCHOR_SILENCE_S)) {
            self.back_from_silence = Some(now);
        }
        self.heard_at = Some(now);
        // The new avatar's first reading: it has N4N0's anchor and its parameters exist.
        if self.awaiting.take().is_some() && self.held {
            self.drops += 1;
            return Reading::HoldAgain;
        }
        if back_at_head(self.dropping_since.is_some(), name, value) {
            self.dropping_since = None;
            if self.held {
                self.drops += 1;
                return Reading::HoldAgain;
            }
            return Reading::Nothing;
        }
        if !redrop_due(self.held, self.dropping_since.is_some(), value) {
            return Reading::Nothing;
        }
        self.dropping_since = Some(now);
        let wait = self.back_from_silence.map_or(Duration::ZERO, |back| (back + Duration::from_secs_f64(ANCHOR_LET_GO_AFTER_SILENCE_S)).saturating_duration_since(now));
        // Out of reach (0: a teleport, a fall) nothing is left to read: at once.
        if wait.is_zero() || value <= 0.0 { Reading::LetGo } else { Reading::LetGoIn(wait) }
    }

    /// A let-go put off ([`Reading::LetGoIn`]): whether it is still to be done (nothing else happened since `since`).
    pub fn still_letting_go(&self, since: Instant) -> bool {
        self.held && self.dropping_since == Some(since)
    }

    /// The anchor was held (told to VRChat): that hold's number, for [`Self::silent_since_hold`].
    pub fn held_now(&mut self) -> u64 {
        self.holds += 1;
        self.heard_since_hold = false;
        self.holds
    }

    /// A while after hold `hold`: whether it is to be let go to be dropped anew (the anchor reads, nothing came since, nothing
    /// else happened since). Then it is being dropped (held again as after a drop near the edge).
    pub fn silent_since_hold(&mut self, hold: u64, now: Instant) -> bool {
        if !(self.held && (self.reads || !self.unheard_tried) && self.holds == hold && !self.heard_since_hold && self.dropping_since.is_none() && self.awaiting.is_none()) {
            return false;
        }
        self.unheard_tried |= !self.reads;
        self.dropping_since = Some(now);
        true
    }

    /// A while after a drop or an avatar change with nothing said: whether to hold it now (`since`: the moment that started it).
    pub fn timed_out(&mut self, since: Instant, avatar: bool) -> bool {
        let slot = if avatar { &mut self.awaiting } else { &mut self.dropping_since };
        if *slot != Some(since) {
            return false;
        }
        *slot = None;
        if !self.held {
            return false;
        }
        self.drops += 1;
        true
    }
}

/// What a reading asks of the anchor: nothing, or to drop it anew.
pub fn redrop_due(held: bool, dropping: bool, value: f32) -> bool {
    held && !dropping && value < ANCHOR_EDGE
}

/// While it is being dropped anew: whether this reading says the anchor is back at the head (then it is held there).
pub fn back_at_head(dropping: bool, name: &str, value: f32) -> bool {
    dropping && anchor_value(name).is_some_and(|(_, i)| i == 0) && value >= A_AT_HEAD
}

fn hold_message(on: bool) -> (String, Vec<rosc::OscType>) {
    (format!("{}{ANCHOR_HOLD}", orbiters_core::osc::PARAMETERS_PREFIX), vec![rosc::OscType::Bool(on)])
}

impl super::Controller {
    /// The overlay wants the anchor held (a capture follows the world) or not.
    pub(super) fn world_anchor_wanted(self: &super::Shared, on: bool) {
        // VRChat's tracking scale, said long before (at the avatar's load): told again to whoever asks for the anchor.
        let scale = self.world_anchor.locked().tracking_scale;
        if let (true, Some(s)) = (on, scale) {
            self.post_locomotion(vec![(TRACKING_SCALE.to_string(), s)]);
        }
        if !self.world_anchor.locked().want(on) {
            return;
        }
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(on)]));
        self.post_locomotion(vec![(ANCHOR_HOLD.to_string(), on as u8 as f32)]);
        if on {
            self.world_anchor_check_heard();
        }
    }

    /// A reading of the anchor came (on the OSC receiving thread, which sends nothing itself): near the edge, the anchor is
    /// let go to follow the head, and held again as soon as it is back there.
    pub(super) fn world_anchor_reading(self: &super::Shared, name: &str, value: f32) {
        let now = Instant::now();
        match self.world_anchor.locked().reading(name, value, now) {
            Reading::Nothing => return,
            Reading::HoldAgain => {
                self.osc_action(|ctl| ctl.world_anchor_hold_again());
                return;
            }
            Reading::LetGo => {}
            Reading::LetGoIn(wait) => {
                let ctl = std::sync::Arc::downgrade(self);
                let _ = std::thread::Builder::new().name("n4n0-anchor-let-go".into()).spawn(move || {
                    std::thread::sleep(wait);
                    let Some(ctl) = ctl.upgrade() else { return };
                    if ctl.world_anchor.locked().still_letting_go(now) {
                        ctl.world_anchor_let_go(now);
                    }
                });
                return;
            }
        }
        self.world_anchor_let_go(now);
    }

    /// Lets the anchor follow the head to drop it anew (already marked as being dropped since `since`).
    fn world_anchor_let_go(self: &super::Shared, since: Instant) {
        self.osc_action(|ctl| {
            let _ = ctl.with_osc(|o| o.send_bundle(vec![hold_message(false)]));
            ctl.post_locomotion(vec![(ANCHOR_HOLD.to_string(), 0.0)]);
        });
        // VRChat may say nothing (a reading lost, an avatar that changed meanwhile): held anyway after a while.
        self.world_anchor_hold_later(since, RELEASE_AT_MOST, false);
    }

    /// After a hold: dropped anew if its anchor says nothing a while ([`SILENT_AFTER_HOLD`]: held out of its reach).
    fn world_anchor_check_heard(self: &super::Shared) {
        let hold = self.world_anchor.locked().held_now();
        let ctl = std::sync::Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("n4n0-anchor-heard".into()).spawn(move || {
            std::thread::sleep(SILENT_AFTER_HOLD);
            let Some(ctl) = ctl.upgrade() else { return };
            let now = Instant::now();
            if ctl.world_anchor.locked().silent_since_hold(hold, now) {
                ctl.world_anchor_let_go(now);
            }
        });
    }

    /// Holds the anchor again after `wait` unless something else did meanwhile (`since`: the drop or the avatar change).
    fn world_anchor_hold_later(self: &super::Shared, since: Instant, wait: Duration, avatar: bool) {
        let ctl = std::sync::Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("n4n0-anchor-release".into()).spawn(move || {
            std::thread::sleep(wait);
            let Some(ctl) = ctl.upgrade() else { return };
            if ctl.world_anchor.locked().timed_out(since, avatar) {
                ctl.osc_action(|ctl| ctl.world_anchor_hold_again());
            }
        });
    }

    fn world_anchor_hold_again(self: &super::Shared) {
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(true)]));
        self.post_locomotion(vec![(ANCHOR_HOLD.to_string(), 1.0)]);
        self.world_anchor_check_heard();
    }

    /// Another avatar: it starts with its anchor following the head. The overlay forgets the last one's and waits; the new one is
    /// held at its first reading, or after a while if it says nothing (see the module's doc).
    pub(super) fn world_anchor_avatar_changed(self: &super::Shared) {
        let now = Instant::now();
        if !self.world_anchor.locked().avatar_changed(now) {
            return;
        }
        self.post_locomotion(vec![(ANCHOR_AVATAR.to_string(), 1.0), (ANCHOR_HOLD.to_string(), 0.0)]);
        self.world_anchor_hold_later(now, AVATAR_HOLD_AT_MOST, true);
    }

    /// VRChat's log lines read: a new tracking scale is told to the overlay (batch 1206: the world's scale for the anchor and the
    /// sticks, exact where learning it from the head's moves was 10 to 45 % off in the owner's session).
    pub(super) fn world_anchor_log(self: &super::Shared, events: &[LogEvent]) {
        let Some(scale) = tracking_scale(events) else { return };
        let changed = {
            let mut anchor = self.world_anchor.locked();
            let changed = anchor.tracking_scale != Some(scale);
            anchor.tracking_scale = Some(scale);
            changed
        };
        if changed {
            self.post_locomotion(vec![(TRACKING_SCALE.to_string(), scale)]);
        }
    }

    /// Values for the overlay's estimate of how VRChat's world moves ([`crate::ipc::ToClient::Locomotion`]).
    pub(super) fn post_locomotion(self: &super::Shared, values: Vec<(String, f32)>) {
        let mut subs = self.subscribers.locked();
        // Only the readers that show things (the overlay, a window): the tray's mailbox would only keep them.
        subs.retain(|m| !m.shows_notices() || m.post(crate::ipc::ToClient::Locomotion { values: values.clone() }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Batch 1206: of the lines VRChat writes at an avatar's load (several, the last one right), the latest scale is told.
    #[test]
    fn the_latest_tracking_scale_of_vrchat_s_log_is_the_one_told() {
        let events = [LogEvent::TrackingScale { millionths: 1_043_738 }, LogEvent::LeftRoom { at: None }, LogEvent::TrackingScale { millionths: 1_063_266 }];
        assert_eq!(tracking_scale(&events), Some(1.063266));
        assert_eq!(tracking_scale(&[LogEvent::LeftRoom { at: None }]), None);
    }

    /// A reading near its edge drops the anchor anew, once, and only while it is held.
    #[test]
    fn a_reading_near_its_edge_drops_the_anchor_anew_once_and_it_is_held_when_back_at_the_head() {
        assert!(!redrop_due(true, false, 0.9), "well inside");
        assert!(redrop_due(true, false, 0.1), "near the edge");
        assert!(redrop_due(true, false, 0.0), "past it: a teleport");
        assert!(!redrop_due(true, true, 0.0), "already being dropped");
        assert!(!redrop_due(false, false, 0.0), "not held: nothing follows the world");
        const A0: &str = "N4N0/World/A0";
        assert!(back_at_head(true, A0, 1.0), "let go and back at the head: held there");
        assert!(back_at_head(true, "N4N0/World/Eyes/A0", 1.0), "the second anchor's too");
        assert!(!back_at_head(true, A0, 0.6), "not yet back");
        assert!(!back_at_head(true, "N4N0/World/B0", 1.0), "only point A at the eyes says it");
        assert!(!back_at_head(true, "N4N0/World/Eyes/A1", 1.0), "only point A at the eyes says it");
        assert!(!back_at_head(false, A0, 1.0), "not being dropped: nothing to do");
        assert_eq!(hold_message(true).0, "/avatar/parameters/N4N0/World/Hold");
    }

    /// Batch 1227 round 7: readings back from a silence (VRChat's contacts over its cap) near the edge let the anchor go only a
    /// moment after they came back; readings that never stopped let it go at once.
    #[test]
    fn after_a_silence_the_anchor_is_let_go_a_moment_later() {
        const A0: &str = "N4N0/World/Eyes/A0";
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let mut a = AnchorRuntime::default();
        assert!(a.want(true));
        assert_eq!(a.reading(A0, 0.8, at(0.0)), Reading::Nothing);
        assert_eq!(a.reading(A0, 0.7, at(0.02)), Reading::Nothing);
        // Silent 0.6 s, back near the edge.
        let Reading::LetGoIn(wait) = a.reading(A0, 0.1, at(0.62)) else { panic!("put off") };
        assert!((wait.as_secs_f64() - ANCHOR_LET_GO_AFTER_SILENCE_S).abs() < 1e-6);
        assert!(a.still_letting_go(at(0.62)), "nothing else meanwhile");
        assert_eq!(a.reading(A0, 0.05, at(0.64)), Reading::Nothing, "being dropped already");
        let mut c = AnchorRuntime::default();
        assert!(c.want(true));
        assert_eq!(c.reading(A0, 0.8, at(0.0)), Reading::Nothing);
        assert_eq!(c.reading(A0, 0.0, at(0.62)), Reading::LetGo, "out of reach after the silence (a fall): at once");
        let mut b = AnchorRuntime::default();
        assert!(b.want(true));
        assert_eq!(b.reading(A0, 0.8, at(0.0)), Reading::Nothing);
        assert_eq!(b.reading(A0, 0.1, at(0.02)), Reading::LetGo, "never silent: at once");
        assert!(b.want(false) && !b.still_letting_go(at(0.02)), "not wanted any more: nothing to let go");
    }

    /// Batch 1205, the owner's "switching to an avatar not equipped by N4N0 and then switching back seem to have thrown the use of
    /// the 3D space help away": on `/avatar/change` the Hold was sent again at once (to an avatar whose parameters may not exist
    /// yet) and the overlay kept the last avatar's anchor. Now, on faked OSC: the overlay is told, the avatar without N4N0 says
    /// nothing and is held after a while (harmless), and the avatar with it is held at its first reading.
    #[test]
    fn another_avatar_is_held_at_its_first_reading_and_the_overlay_forgets_the_last() {
        const A0: &str = "N4N0/World/Eyes/A0";
        const B1: &str = "N4N0/World/Eyes/B1";
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut a = AnchorRuntime::default();
        assert!(!a.avatar_changed(at(0)), "not wanted: nothing to tell");
        assert!(a.want(true) && !a.want(true), "translation on: held once");
        // The avatar with N4N0 reads and walks away from its anchor: dropped anew, held back at the head.
        assert_eq!(a.reading(A0, 0.8, at(10)), Reading::Nothing);
        assert_eq!(a.reading(B1, 0.2, at(20)), Reading::LetGo);
        assert_eq!(a.reading(A0, 1.0, at(40)), Reading::HoldAgain);
        // Another avatar (no N4N0): told, then nothing comes; held after the wait (to nothing).
        assert!(a.avatar_changed(at(1000)));
        assert!(!a.timed_out(at(999), true), "an older wait does nothing");
        assert!(a.timed_out(at(1000), true), "nothing read: held anyway");
        // Back to the avatar with N4N0: told again; its very first reading holds it, whatever its value.
        assert!(a.avatar_changed(at(5000)));
        assert_eq!(a.reading("VelocityX", 1.0, at(5100)), Reading::Nothing, "not the anchor's");
        assert_eq!(a.reading(B1, 0.8, at(5200)), Reading::HoldAgain, "the new avatar's first reading");
        assert!(!a.timed_out(at(5000), true), "already held: the wait does nothing");
        assert_eq!(a.reading(A0, 0.9, at(5210)), Reading::Nothing);
        // (Readings all along: a silence would put the let-go off, batch 1227 round 7.)
        for ms in (5400..6000).step_by(200) {
            assert_eq!(a.reading(A0, 0.8, at(ms)), Reading::Nothing);
        }
        // A change while a drop waits for the head: the drop's wait is over, the new avatar's starts.
        assert_eq!(a.reading(B1, 0.1, at(6000)), Reading::LetGo);
        assert!(a.avatar_changed(at(6010)));
        assert!(!a.timed_out(at(6000), false), "the drop's wait is gone with the old avatar");
        assert_eq!(a.reading(A0, 1.0, at(6050)), Reading::HoldAgain);
        // Translation off: an avatar change tells nothing.
        assert!(a.want(false));
        assert!(!a.avatar_changed(at(7000)));
        assert_eq!(a.reading(A0, 1.0, at(7010)), Reading::Nothing);
    }

    /// Batch 1206's live run: falling at 32 m/s the anchor was let go, VRChat said nothing of it at the head, the wait held it
    /// out of reach, and no reading came again (all 0, unchanged) for the four minutes left. Now a hold that hears nothing lets
    /// it go again, until it reads; an avatar without N4N0 (never read) is left alone, and so is a hold that was heard.
    #[test]
    fn a_hold_that_hears_nothing_is_dropped_anew_until_the_anchor_reads() {
        const A0: &str = "N4N0/World/Eyes/A0";
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mut a = AnchorRuntime::default();
        assert!(a.want(true));
        let first = a.held_now();
        assert!(a.silent_since_hold(first, at(500)), "never read yet: let go once (perhaps held out of reach before this start)");
        assert_eq!(a.reading(A0, 1.0, at(520)), Reading::HoldAgain, "back at the head: held there");
        a.held_now();
        assert_eq!(a.reading(A0, 0.9, at(600)), Reading::Nothing);
        let heard = a.held_now();
        assert_eq!(a.reading(A0, 0.8, at(700)), Reading::Nothing);
        assert!(!a.silent_since_hold(heard, at(1100)), "heard since: nothing to do");
        for ms in (900..2000).step_by(200) {
            assert_eq!(a.reading(A0, 0.8, at(ms)), Reading::Nothing);
        }
        // The fall: near the edge, let go; VRChat says nothing; held by the wait, out of reach.
        assert_eq!(a.reading(A0, 0.1, at(2000)), Reading::LetGo);
        assert!(a.timed_out(at(2000), false));
        let stuck = a.held_now();
        assert!(!a.silent_since_hold(stuck - 1, at(2700)), "an older hold's check does nothing");
        assert!(a.silent_since_hold(stuck, at(2700)), "nothing heard since the hold: dropped anew");
        assert!(!a.silent_since_hold(stuck, at(2710)), "once");
        assert_eq!(a.reading(A0, 1.0, at(2730)), Reading::HoldAgain, "back at the head (respawned): held there");
        let again = a.held_now();
        assert_eq!(a.reading(A0, 0.99, at(2800)), Reading::Nothing);
        assert!(!a.silent_since_hold(again, at(3300)), "it reads again");
        // Not wanted any more: nothing.
        let last = a.held_now();
        assert!(a.want(false));
        assert!(!a.silent_since_hold(last, at(4000)));
    }

    /// Batch 1227 round 9 (the VR sandbox): the app started again after a respawn with the Hold still on in VRChat from its
    /// last run, the anchor out of reach, every reading 0 and unchanged: nothing came all run and the world followed the sticks
    /// alone. The first silent hold lets it go once; it reads at the head and is held there. An avatar without N4N0 gets that
    /// one let-go and is then left alone, also after the next holds.
    #[test]
    fn an_anchor_held_out_of_reach_before_this_start_is_let_go_once() {
        const A0: &str = "N4N0/World/Eyes/A0";
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        // N4N0's avatar, its anchor left dropped far away by the last run.
        let mut a = AnchorRuntime::default();
        assert!(a.want(true));
        let hold = a.held_now();
        assert!(a.silent_since_hold(hold, at(500)), "silent from the start: let go");
        assert_eq!(a.reading(A0, 1.0, at(530)), Reading::HoldAgain, "it follows the head and reads: held where the player is");
        let held = a.held_now();
        assert_eq!(a.reading(A0, 0.98, at(560)), Reading::Nothing, "and it reads from then on");
        assert!(!a.silent_since_hold(held, at(1100)));
        // An avatar without N4N0: one let-go, then never again.
        let mut b = AnchorRuntime::default();
        assert!(b.want(true));
        let h = b.held_now();
        assert!(b.silent_since_hold(h, at(500)), "one let-go: perhaps an anchor out of reach");
        assert!(b.timed_out(at(500), false), "nothing said: held again after the wait");
        let h2 = b.held_now();
        assert!(!b.silent_since_hold(h2, at(2500)), "still nothing: no N4N0, left alone");
        // Another avatar: its own one try.
        assert!(b.avatar_changed(at(3000)));
        assert!(b.timed_out(at(3000), true));
        let h3 = b.held_now();
        assert!(b.silent_since_hold(h3, at(5000)), "the new avatar's anchor may be out of reach too: one let-go");
    }
}
