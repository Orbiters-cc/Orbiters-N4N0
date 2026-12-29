//! The worn avatar out on the desktop (batch 1284): what its process and Home say of it, in the state where each finds the other.
//! `service::buddy` keeps the process.

use super::Shared;
use crate::state::{BuddyStage, BuddyStatus, Snapshot};

/// Its process, as `children::start` and the footprint name it.
pub const ROLE: &str = "desktop-avatar"; // i18n: not shown (a process's role)

/// The avatar that is to be out, or goes as soon as it can: the one Home shows, while the switch is on.
pub fn wanted(snap: &Snapshot) -> Option<&str> {
    snap.settings.home.on_desktop.then(|| crate::home_character::on_home(snap)).flatten()
}

impl super::Controller {
    fn buddy(self: &Shared, change: impl FnOnce(&mut BuddyStatus)) {
        self.update_if(|s| {
            let was = s.buddy;
            change(&mut s.buddy);
            s.buddy != was
        });
    }

    pub(crate) fn buddy_stage(self: &Shared, stage: BuddyStage) {
        self.buddy(|b| (b.stage, b.left, b.fell) = (stage, b.left && stage == BuddyStage::Ready, b.fell && stage == BuddyStage::In));
    }

    /// Where Home has its place for it; nowhere while Home is not to be seen.
    pub(crate) fn buddy_door(self: &Shared, at: Option<[i32; 2]>) {
        self.buddy(|b| b.door = at);
    }

    /// It jumped out of Home's place, and is to come out of it.
    pub(crate) fn buddy_leaves(self: &Shared) {
        self.buddy(|b| b.left = b.stage == BuddyStage::Ready);
    }

    /// Its process could not go on: the avatar is back on Home, which says so until it goes out again.
    pub(crate) fn buddy_fell(self: &Shared) {
        self.buddy(|b| (b.stage, b.left, b.fell) = (BuddyStage::In, false, true));
        self.patch_settings(&serde_json::json!({ "home": { "on_desktop": false } }));
    }
}
