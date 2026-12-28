//! Where the time goes while an avatar is made ready, for the log and `character_load`: nothing is kept unless one of them asks.
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

static ON: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Vec<(&'static str, Instant, Duration)>> = Mutex::new(vec![]);

/// Begins anew.
pub fn begin() {
    ON.store(true, Ordering::Relaxed);
    SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear();
}

/// Nothing is seen any more.
pub fn over() {
    ON.store(false, Ordering::Relaxed);
    *SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = vec![];
}

/// What was seen since [`begin`]: what it was, when it was over, and how long it took, in the order they ended.
pub fn seen() -> Vec<(&'static str, Instant, Duration)> {
    SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

/// Something begins; it is over when this is let go of.
pub fn takes(what: &'static str) -> Takes {
    Takes(ON.load(Ordering::Relaxed).then(|| (what, Instant::now())))
}

pub struct Takes(Option<(&'static str, Instant)>);

impl Drop for Takes {
    fn drop(&mut self) {
        if let Some((what, began)) = self.0 {
            SEEN.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((what, Instant::now(), began.elapsed()));
        }
    }
}
