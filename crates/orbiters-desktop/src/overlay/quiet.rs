//! The overlay's loop while nothing of ours shows (batch 1230 idle, owner O1: half the resources in every mode, nothing
//! slower to answer). Then nothing of its turn changes what anyone sees until something happens, and what can happen is
//! few things: a button that opens something of ours (VRChat's menu buttons, N4N0's `open` and its two taps), the watch's
//! wrist turned towards the eyes, or news from the service (a notice, a card, a page to show). The menu-input thread
//! watches the first two at a calmer pace (`actions::sampler`), the service link the third, and each wakes the loop at
//! once ([`wake`]); between them the loop turns only as a heartbeat. Anything of ours shown (an overlay shown with some
//! alpha, counted where SteamVR is told: `orbiters_openvr::seen`), held, timed or moving, and it turns as before.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The loop's turn while quiet: the one Optimized already took in VRChat's world whenever nothing moved (what it does
/// between wakes, nothing shows); with SteamVR's dashboard up, the calm turn as before (the dashboard shows our tab).
pub fn heartbeat(dashboard: bool) -> Duration {
    if dashboard {
        super::CALM_TURN
    } else {
        Duration::from_millis(100)
    }
}

/// How long the loop stays at its usual pace after something of ours was up: what fades out after it is drawn as before.
pub const LINGER: Duration = Duration::from_secs(1);

/// The menu-input thread's pace while quiet: as often as the loop turned before (so a press is seen no later), and in
/// Optimized, whose loop turned ten times a second when nothing moved, at 40 a second (a press answered sooner than
/// before); with the headset off or SteamVR's dashboard up (which takes the controllers), ten times a second.
pub fn sampler_period(optimized: bool, unseen: bool) -> Duration {
    if unseen {
        Duration::from_millis(100)
    } else if optimized {
        Duration::from_millis(25)
    } else {
        super::TURN
    }
}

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

/// Wakes by [`Why`], and the loop's turns quiet and not, since the start: the resource map's counters (the stand-in bench, and
/// the live session's log with `ORBITERS_STEAMVR_CALLS=1`).
static WAKES: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
static TURNS: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];

/// Something happened that the loop answers: it turns now if it waits, or after the turn it is in.
pub fn wake(why: Why) {
    WAKES[why as usize].fetch_add(1, Ordering::Relaxed);
    BELL.wake();
}

/// A turn of the loop ended, quiet (it waits next) or not.
pub fn turned(quiet: bool) {
    TURNS[usize::from(quiet)].fetch_add(1, Ordering::Relaxed);
}

/// The counters: turns `[busy, quiet]`, wakes `[input, news]`.
pub fn counts() -> ([u64; 2], [u64; 2]) {
    let load = |a: &[AtomicU64; 2]| [a[0].load(Ordering::Relaxed), a[1].load(Ordering::Relaxed)];
    (load(&TURNS), load(&WAKES))
}

/// What the loop knows at the end of a turn that decides whether it may wait.
#[derive(Clone, Copy, Debug, Default)]
pub struct Turn {
    /// Something of ours shows, moves or is being timed ([`super::turn_length`]'s `ours`).
    pub ours: bool,
    /// Overlays of ours shown with some alpha ([`orbiters_openvr::seen::count`]).
    pub seen: usize,
    /// A page's animation or the camera carried: the loop turns with the refresh.
    pub moving: bool,
    /// The avatar's pads are being sent, or the walk boost is on: both read the sticks at every turn.
    pub sticks: bool,
    /// A button of ours is held, or N4N0's menu is open on the avatar's screen.
    pub held: bool,
}

/// Whether the loop may wait, from turn to turn: it may once nothing has been up for [`LINGER`].
#[derive(Debug, Default)]
pub struct Gate {
    busy_at: Option<Instant>,
}

impl Gate {
    pub fn step(&mut self, turn: Turn, now: Instant) -> bool {
        let calm = !turn.ours && turn.seen == 0 && !turn.moving && !turn.sticks && !turn.held;
        if !calm {
            self.busy_at = Some(now);
            return false;
        }
        self.busy_at.is_none_or(|at| now.saturating_duration_since(at) >= LINGER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_waits_only_once_nothing_was_up_for_a_moment() {
        let t = Instant::now();
        let mut gate = Gate::default();
        assert!(gate.step(Turn::default(), t), "nothing since the start");
        for busy in [
            Turn { ours: true, ..Default::default() },
            Turn { seen: 1, ..Default::default() },
            Turn { moving: true, ..Default::default() },
            Turn { sticks: true, ..Default::default() },
            Turn { held: true, ..Default::default() },
        ] {
            let mut gate = Gate::default();
            assert!(!gate.step(busy, t), "{busy:?}");
            assert!(!gate.step(Turn::default(), t + LINGER / 2), "{busy:?}: what fades out still draws");
            assert!(gate.step(Turn::default(), t + LINGER), "{busy:?}: a moment later");
        }
    }

    #[test]
    fn a_wake_said_before_the_wait_is_not_lost_and_is_taken_once() {
        static BELL: Bell = Bell::new();
        BELL.wake();
        let far = Instant::now() + Duration::from_secs(5);
        assert!(BELL.wait_until(far), "woken before it waited");
        let began = Instant::now();
        assert!(!BELL.wait_until(began + Duration::from_millis(60)), "taken");
        assert!(began.elapsed() >= Duration::from_millis(60 - 16), "waited, to a tick");
        let waker = std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(30));
            BELL.wake();
        });
        let began = Instant::now();
        assert!(BELL.wait_until(began + Duration::from_secs(5)));
        assert!(began.elapsed() < Duration::from_secs(2), "woken, not timed out");
        waker.join().unwrap();
    }
}
