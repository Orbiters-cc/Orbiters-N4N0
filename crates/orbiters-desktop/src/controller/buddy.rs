//! The worn avatar out on the desktop (batch 1284): what its process and Home say of it, in the state where each finds the other.
//! `service::buddy` keeps the process.

use super::Shared;
use crate::state::{BuddyDoor, BuddyHeld, BuddyStage, BuddyStatus, Snapshot};

/// Its process, as `children::start` and the footprint name it.
pub const ROLE: &str = crate::last_ends::AVATAR;

/// The avatar that is to be out, or goes as soon as it can: the one Home shows, while the switch is on; or is made ready for that.
pub fn wanted(snap: &Snapshot) -> Option<&str> {
    (snap.settings.home.on_desktop || snap.buddy.ahead).then(|| crate::parts::on_home::on_home(snap)).flatten()
}

/// The person is in their headset, where nobody sees the desktop; or the computer has enough to do without it. (Beside a game it stays out,
/// on the taskbar: [`BuddyStatus::game`]. And a game or a film that fills a display its process sees by itself.)
pub fn rests(s: &Snapshot) -> bool {
    s.steamvr.running || makes_way(s)
}

/// The processor or the graphics card is under heavy load, and the person did not ask to see it all the same: with the switch that shows
/// the one on Home beside VRChat.
pub fn makes_way(s: &Snapshot) -> bool {
    s.buddy.heavy && !s.settings.home.force_show
}

/// Sent out, it has yet to be ready for that, and nothing it waits for keeps it.
pub fn is_due(s: &Snapshot) -> bool {
    s.settings.home.on_desktop && s.buddy.stage == BuddyStage::In && s.buddy.held.is_none() && !rests(s)
}

/// Whether it can be made ready before it is sent out.
pub fn may_be_ahead(s: &Snapshot) -> bool {
    !s.settings.home.on_desktop && !rests(s) && crate::parts::on_home::on_home(s).is_some()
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
        self.buddy(|b| {
            // (That it came home by itself is said until it goes out again: one made ready ahead has not.)
            let home = stage == BuddyStage::In || stage == BuddyStage::Ready && b.ahead;
            (b.stage, b.left, b.fell) = (stage, b.left && stage == BuddyStage::Ready, b.fell && home);
            (b.stayed, b.held) = (b.stayed && b.fell, b.held.filter(|_| stage == BuddyStage::Ready));
            (b.waited, b.taken) = (b.waited.filter(|_| b.left), b.taken && stage == BuddyStage::Landed);
            b.slow &= stage == BuddyStage::Out;
        });
    }

    /// It is made ready though nobody sent it out, or no more.
    pub(crate) fn buddy_ahead(self: &Shared, on: bool) {
        self.buddy(|b| b.ahead = on);
    }

    /// Its process sees what keeps it from coming out, or nothing does.
    pub(crate) fn buddy_held(self: &Shared, by: Option<BuddyHeld>) {
        self.buddy(|b| b.held = by.filter(|_| matches!(b.stage, BuddyStage::In | BuddyStage::Ready)));
    }

    /// Its pictures come too seldom to look smooth, or often enough again.
    pub(crate) fn buddy_slow(self: &Shared, on: bool) {
        self.buddy(|b| b.slow = on && b.stage == BuddyStage::Out);
    }

    /// A game runs, or no more.
    pub(crate) fn buddy_game(self: &Shared, on: bool) {
        self.buddy(|b| b.game = on);
    }

    /// The computer has heavy work to do for others, or no more.
    pub(crate) fn buddy_heavy(self: &Shared, on: bool) {
        self.buddy(|b| b.heavy = on);
    }

    /// Where Home has its place for it; nowhere while Home is not to be seen.
    pub(crate) fn buddy_door(self: &Shared, at: Option<BuddyDoor>) {
        self.buddy(|b| b.door = at);
    }

    /// Home lets it go, and it is to come out there; `waited`: Home shows it until then, after so many seconds.
    pub(crate) fn buddy_leaves(self: &Shared, waited: Option<f32>) {
        self.buddy(|b| {
            b.left = b.stage == BuddyStage::Ready;
            b.waited = waited.filter(|_| b.left);
        });
    }

    /// Home shows it again.
    pub(crate) fn buddy_taken(self: &Shared) {
        self.buddy(|b| b.taken = b.stage == BuddyStage::Landed);
    }

    /// Its process could not go on: the avatar is back on Home, which says so until it goes out again.
    pub(crate) fn buddy_fell(self: &Shared) {
        self.buddy(|b| *b = BuddyStatus { door: b.door, fell: true, stayed: matches!(b.stage, BuddyStage::In | BuddyStage::Ready), game: b.game, heavy: b.heavy, ..BuddyStatus::default() });
        self.patch_settings(&serde_json::json!({ "home": { "on_desktop": false } }));
    }
}
