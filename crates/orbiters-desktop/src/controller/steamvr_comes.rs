//! That SteamVR begins, before the next look at the processes would find it; and that it is about to.
use super::Controller;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Comes {
    /// Windows said so, and nobody has looked yet.
    begins: AtomicBool,
    /// VRChat was started in VR with no SteamVR there, and the overlay has not been started for that yet.
    expected: AtomicBool,
}

impl Controller {
    /// Its server has just begun ([`crate::steamvr_start::on_begin`]): the processes are looked at now.
    pub(crate) fn steamvr_begins(&self) {
        self.steamvr_comes.begins.store(true, Ordering::Release);
        self.rests.wake("watchers");
    }

    /// Play in VR has started VRChat, which starts SteamVR: seconds from now.
    pub(super) fn steamvr_is_expected(&self) {
        self.steamvr_comes.expected.store(true, Ordering::Release);
        self.rests.wake("overlay-keeper");
    }

    /// Whether that happened since it was last asked.
    pub(crate) fn steamvr_expected(&self) -> bool {
        self.steamvr_comes.expected.swap(false, Ordering::AcqRel)
    }

    /// Whether that was said since it was last asked.
    pub(super) fn steamvr_begun(&self) -> bool {
        self.steamvr_comes.begins.swap(false, Ordering::AcqRel)
    }
}
