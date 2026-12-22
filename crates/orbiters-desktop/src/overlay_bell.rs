//! What wakes the overlay's loop while it waits (`overlay::quiet`): below the overlay, as the service link rings it too (`layers`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A wake that is kept until taken: said before the wait, it is not lost.
pub struct Bell {
    woken: Mutex<bool>,
    ring: Condvar,
}

impl Bell {
    pub const fn new() -> Self {
        Self { woken: Mutex::new(false), ring: Condvar::new() }
    }

    pub fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.ring.notify_all();
    }

    /// Waits until `end` (give or take the system timer's tick: it is a heartbeat), or until woken (since the last wait too):
    /// whether it was woken. A wait's timeout ends on a tick of the system's timer, 15.6 ms apart: what is left of the wait
    /// below one is not waited for again (a second wake-up a turn, batch 1230 idle).
    pub fn wait_until(&self, end: Instant) -> bool {
        const TICK: Duration = Duration::from_millis(16);
        let mut woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if std::mem::take(&mut *woken) {
                return true;
            }
            let now = Instant::now();
            if now + TICK >= end {
                return false;
            }
            woken = self.ring.wait_timeout(woken, end - now).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// The overlay loop's.
pub static BELL: Bell = Bell::new();

/// What woke the loop.
#[derive(Clone, Copy, Debug)]
pub enum Why {
    /// The menu-input thread: a button, the two-tap sensor or the watch's wrist.
    Input = 0,
    /// The service: news, or the link lost.
    News = 1,
}

/// Wakes by [`Why`], since the start (`overlay::quiet::counts`).
pub(crate) static WAKES: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Something happened that the loop answers: it turns now if it waits, or after the turn it is in.
pub fn wake(why: Why) {
    WAKES[why as usize].fetch_add(1, Ordering::Relaxed);
    BELL.wake();
}
