//! That SteamVR begins, before the next look at the processes would find it.
use super::Controller;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Default)]
pub(super) struct Comes {
    /// Windows said so, and nobody has looked yet.
    begins: AtomicBool,
}

impl Controller {
    /// Its server has just begun ([`crate::steamvr_start::on_begin`]): the processes are looked at now.
    pub(crate) fn steamvr_begins(&self) {
        self.steamvr_comes.begins.store(true, Ordering::Release);
        self.rests.wake("watchers");
    }

    /// Whether that was said since it was last asked.
    pub(super) fn steamvr_begun(&self) -> bool {
        self.steamvr_comes.begins.swap(false, Ordering::AcqRel)
    }
}
