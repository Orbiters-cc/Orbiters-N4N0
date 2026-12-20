//! Which of this process's overlays SteamVR can show now: shown, with some alpha. What the overlay's loop asks before it
//! takes its time ("nothing of ours shown", batch 1230 idle): an overlay is counted from what it was told, whoever told it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

/// Shown and alpha by overlay; an overlay starts hidden, fully opaque (SteamVR's own defaults).
static STATES: Mutex<Option<HashMap<u64, (bool, f32)>>> = Mutex::new(None);
static SEEN: AtomicUsize = AtomicUsize::new(0);

fn change(handle: u64, f: impl FnOnce(&mut (bool, f32))) {
    let mut states = STATES.lock().unwrap_or_else(PoisonError::into_inner);
    let states = states.get_or_insert_with(HashMap::new);
    f(states.entry(handle).or_insert((false, 1.0)));
    SEEN.store(states.values().filter(|(shown, alpha)| *shown && *alpha > 0.0).count(), Ordering::Relaxed);
}

pub(crate) fn shown(handle: u64, shown: bool) {
    change(handle, |s| s.0 = shown);
}

pub(crate) fn alpha(handle: u64, alpha: f32) {
    change(handle, |s| s.1 = alpha);
}

pub(crate) fn gone(handle: u64) {
    change(handle, |s| s.0 = false);
    if let Some(states) = STATES.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        states.remove(&handle);
    }
}

/// How many of this process's overlays are shown with some alpha now.
pub fn count() -> usize {
    SEEN.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_overlay_is_seen_shown_with_some_alpha_until_hidden_faded_or_destroyed() {
        let base = count();
        let h = 0xfeed_0001;
        alpha(h, 0.0);
        shown(h, true);
        assert_eq!(count(), base, "shown at alpha 0");
        alpha(h, 0.4);
        assert_eq!(count(), base + 1);
        shown(h, false);
        assert_eq!(count(), base, "hidden");
        shown(h, true);
        assert_eq!(count(), base + 1);
        gone(h);
        assert_eq!(count(), base, "destroyed");
        let fresh = 0xfeed_0002;
        shown(fresh, true);
        assert_eq!(count(), base + 1, "a new overlay is opaque");
        gone(fresh);
    }
}
