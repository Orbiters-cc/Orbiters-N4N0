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

use orbiters_core::locks::*;
use orbiters_translate::motion::{anchor_value, ANCHOR_EDGE, ANCHOR_HOLD};
use std::time::{Duration, Instant};

/// How long the anchor follows the head at most before it is held again, when VRChat does not say it is back at the head
/// (its animator sees the parameter off a frame or two later: about 20 ms at 90 Hz).
const RELEASE_AT_MOST: Duration = Duration::from_millis(150);
/// Point A's reading at the receivers' middle while the anchor follows the head (1: at the receiver): `N4N0/World/A0`, or
/// `N4N0/World/Eyes/A0` on the second anchor (`orbiters_translate::motion::AnchorFrame`).
const A_AT_HEAD: f32 = 0.9999;

#[derive(Default)]
pub struct AnchorRuntime {
    /// The anchor is wanted held (a capture follows the world), and is being dropped anew since.
    held: bool,
    dropping_since: Option<Instant>,
    /// Drops so far, told to the overlay.
    drops: u32,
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
        {
            let mut a = self.world_anchor.locked();
            if a.held == on {
                return;
            }
            a.held = on;
            a.dropping_since = None;
            a.drops += on as u32;
        }
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(on)]));
        self.post_locomotion(vec![(ANCHOR_HOLD.to_string(), on as u8 as f32)]);
    }

    /// A reading of the anchor came (on the OSC receiving thread, which sends nothing itself): near the edge, the anchor is
    /// let go to follow the head, and held again as soon as it is back there.
    pub(super) fn world_anchor_reading(self: &super::Shared, name: &str, value: f32) {
        let since = {
            let mut a = self.world_anchor.locked();
            if back_at_head(a.dropping_since.is_some(), name, value) {
                a.dropping_since = None;
                if a.held {
                    a.drops += 1;
                    self.osc_action(|ctl| ctl.world_anchor_hold_again());
                }
                return;
            }
            if !redrop_due(a.held, a.dropping_since.is_some(), value) {
                return;
            }
            let now = Instant::now();
            a.dropping_since = Some(now);
            now
        };
        self.osc_action(|ctl| {
            let _ = ctl.with_osc(|o| o.send_bundle(vec![hold_message(false)]));
            ctl.post_locomotion(vec![(ANCHOR_HOLD.to_string(), 0.0)]);
        });
        // VRChat may say nothing (a reading lost, an avatar that changed meanwhile): held anyway after a while.
        let ctl = std::sync::Arc::downgrade(self);
        let _ = std::thread::Builder::new().name("n4n0-anchor-release".into()).spawn(move || {
            std::thread::sleep(RELEASE_AT_MOST);
            let Some(ctl) = ctl.upgrade() else { return };
            {
                let mut a = ctl.world_anchor.locked();
                if a.dropping_since != Some(since) {
                    return;
                }
                a.dropping_since = None;
                if !a.held {
                    return;
                }
                a.drops += 1;
            }
            ctl.osc_action(|ctl| ctl.world_anchor_hold_again());
        });
    }

    fn world_anchor_hold_again(self: &super::Shared) {
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(true)]));
        self.post_locomotion(vec![(ANCHOR_HOLD.to_string(), 1.0)]);
    }

    /// Another avatar: it starts with its anchor following the head; dropped again if one is wanted.
    pub(super) fn world_anchor_avatar_changed(self: &super::Shared) {
        {
            let mut a = self.world_anchor.locked();
            if !a.held {
                return;
            }
            a.dropping_since = None;
            a.drops += 1;
        }
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(true)]));
        self.post_locomotion(vec![(ANCHOR_HOLD.to_string(), 1.0)]);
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
}
