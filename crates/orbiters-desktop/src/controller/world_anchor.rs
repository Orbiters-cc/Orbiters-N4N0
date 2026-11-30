//! N4N0's world anchor on the avatar (batch 2026-11-30, M round 2; the Toolkit's `N4N0Installer.World`): while the overlay shows a
//! 3D capture that stays in VRChat's world ([`super::Controller::set_world_motion`]), the anchor is dropped (`N4N0/World/Hold` on,
//! over OSC, to the avatar's own local parameter); its eight readings come back over OSC and go to the overlay with VRChat's
//! speeds ([`crate::ipc::ToClient::Locomotion`]), where `orbiters_translate::motion::Locomotion` measures the world's motion from
//! them. A reading near its receiver's edge (the player walked away from it, or was teleported) drops it anew where the head is:
//! off, then on a moment later; every drop is counted to the overlay (`N4N0/World/Drop`), whose last readings then belong to
//! the drop before. An avatar without the anchor ignores the parameter: nothing else is sent, and nothing to the account.

use orbiters_core::locks::*;
use orbiters_translate::motion::{ANCHOR_DROP, ANCHOR_EDGE, ANCHOR_HOLD};
use std::time::{Duration, Instant};

/// How long the anchor follows the head before it is held again: VRChat's animator has to see the parameter off (a frame or
/// two at 45-90 Hz) for the constraint to follow the head, then on to freeze there.
const RELEASE_FOR: Duration = Duration::from_millis(150);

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

fn hold_message(on: bool) -> (String, Vec<rosc::OscType>) {
    (format!("{}{ANCHOR_HOLD}", orbiters_core::osc::PARAMETERS_PREFIX), vec![rosc::OscType::Bool(on)])
}

impl super::Controller {
    /// The overlay wants the anchor held (a capture follows the world) or not.
    pub(super) fn world_anchor_wanted(self: &super::Shared, on: bool) {
        let drop = {
            let mut a = self.world_anchor.locked();
            if a.held == on {
                return;
            }
            a.held = on;
            a.dropping_since = None;
            if on {
                a.drops += 1;
            }
            on.then_some(a.drops)
        };
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(on)]));
        if let Some(drops) = drop {
            self.post_locomotion(vec![(ANCHOR_DROP.to_string(), drops as f32)]);
        }
    }

    /// A reading of the anchor came (on the OSC receiving thread): near the edge, the anchor is dropped anew where the head is.
    pub(super) fn world_anchor_reading(self: &super::Shared, value: f32) {
        {
            let mut a = self.world_anchor.locked();
            if !redrop_due(a.held, a.dropping_since.is_some(), value) {
                return;
            }
            a.dropping_since = Some(Instant::now());
        }
        self.osc_action(|ctl| {
            let _ = ctl.with_osc(|o| o.send_bundle(vec![hold_message(false)]));
            std::thread::sleep(RELEASE_FOR);
            let drops = {
                let mut a = ctl.world_anchor.locked();
                a.dropping_since = None;
                if !a.held {
                    return;
                }
                a.drops += 1;
                a.drops
            };
            let _ = ctl.with_osc(|o| o.send_bundle(vec![hold_message(true)]));
            ctl.post_locomotion(vec![(ANCHOR_DROP.to_string(), drops as f32)]);
        });
    }

    /// Another avatar: it starts with its anchor following the head; dropped again if one is wanted.
    pub(super) fn world_anchor_avatar_changed(self: &super::Shared) {
        let drops = {
            let mut a = self.world_anchor.locked();
            if !a.held {
                return;
            }
            a.dropping_since = None;
            a.drops += 1;
            a.drops
        };
        let _ = self.with_osc(|o| o.send_bundle(vec![hold_message(true)]));
        self.post_locomotion(vec![(ANCHOR_DROP.to_string(), drops as f32)]);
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
    fn a_reading_near_its_edge_drops_the_anchor_anew_once() {
        assert!(!redrop_due(true, false, 0.9), "well inside");
        assert!(redrop_due(true, false, 0.1), "near the edge");
        assert!(redrop_due(true, false, 0.0), "past it: a teleport");
        assert!(!redrop_due(true, true, 0.0), "already being dropped");
        assert!(!redrop_due(false, false, 0.0), "not held: nothing follows the world");
        assert_eq!(hold_message(true).0, "/avatar/parameters/N4N0/World/Hold");
    }
}
