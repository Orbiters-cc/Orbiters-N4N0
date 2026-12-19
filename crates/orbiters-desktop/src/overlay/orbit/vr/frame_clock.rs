//! VRChat's frame clock, one for the whole app (batch 1227, frame-clock round): which VRChat frame is on screen on the vsync a picture
//! laid now lands on, drawn from which pose time, when the next is due, with a confidence and the regime its frames are in
//! ([`Reading`]). Built on [`FrameTwin`] (compositor frame records linked to our clock, the render moment learnt from VRChat's
//! head); every tool that needs it reads this one instead of keeping its own copy.
//!
//! Fed by the tools that use it, from their own turn ([`turn`]): the first to turn in a vsync feeds it, the others find it fed. Nothing
//! feeds it, and it costs nothing, while no such tool is shown. Read only otherwise: [`read`], [`ready`], and [`with`] for what is
//! drawn from the clock and the hands sampled per VRChat frame (one sample of the controllers per frame, shared by every reader).

use super::held_twin::{Fitted, FrameSeen, FrameTwin, MOTION_SMOOTHED};
pub use super::held_twin::{pose_time, OnScreen, Reading, Regime};
use orbiters_openvr::{self as vr, Pose, Universe, MAX_DEVICES};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Two feeds closer than this are the same overlay turn (a second reader in it): the record is not read again.
const SAME_TURN: Duration = Duration::from_millis(3);

struct Shared {
    twin: FrameTwin,
    fed: Option<Instant>,
    logged: crate::overlay::vr_log::Every,
}

static CLOCK: LazyLock<Mutex<Shared>> = LazyLock::new(|| Mutex::new(Shared { twin: FrameTwin::default(), fed: None, logged: Default::default() }));

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    CLOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One turn of the clock, from a reader's turn (`polled`: when its poses were asked): the newest compositor frame's record, and at
/// most every [`super::held_twin::LEARN_EVERY`] a head fit (about 45 asks of SteamVR's history). Once per overlay turn whoever asks.
pub fn turn(steamvr: &vr::Client, polled: Instant) {
    let mut clock = shared();
    if clock.fed.is_some_and(|at| polled.saturating_duration_since(at) < SAME_TURN) {
        return;
    }
    clock.fed = Some(polled);
    let Ok(compositor) = steamvr.compositor() else { return };
    let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
    if compositor.frame_timings(&mut timings) != 1 {
        return;
    }
    let Some(seen) = FrameSeen::from_timing(&timings[0]) else { return };
    // The vsync before the read: the frame recorded is shown from it at the latest.
    let vsync = steamvr.time_since_vsync().filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| polled.checked_sub(Duration::from_secs_f32(s))).unwrap_or(polled);
    clock.twin.observe(polled, vsync, seen);
    let now = Instant::now();
    let mut history = |s: f32| {
        let mut past = [Pose::default(); MAX_DEVICES];
        steamvr.predicted_poses(Universe::Standing, s, &mut past);
        past[0].pose_is_valid.then_some(past[0].device_to_absolute)
    };
    let Shared { twin, logged, .. } = &mut *clock;
    if let Some(fitted) = twin.learn(now, &mut history) {
        if matches!(fitted, Fitted::Learnt { .. }) && logged.due(Duration::from_secs(2)) {
            let regime = twin.read(now, 0.0).map(|r| r.regime);
            crate::overlay::vr_log::line(&format!("held twin: VRChat's frame every {:.1} ms ({} presents{}), its poses for {:?} ms after a frame's time (median), last fit {fitted:?}, fits kept {} of {}, next frame foreseen right {:.0}% by spacings, {:.0}% by beat, {:.0}% by the middle spacing (using {:?}), regime {regime:?}", twin.interval().unwrap_or(0.0) * 1000.0, seen.presents, if seen.reprojection & MOTION_SMOOTHED != 0 { ", SteamVR motion smoothing" } else { "" }, twin.anchored().map(|(a, l)| (a, l * 1000.0)), twin.fits.1, twin.fits.0, twin.scores[0] * 100.0, twin.scores[1] * 100.0, twin.scores[2] * 100.0, twin.using())); // i18n: not shown (diagnostics)
        }
    }
}

/// The clock's reading for a picture laid now that lands `landing_in` seconds from now (see [`FrameTwin::read`]).
pub fn read(now: Instant, landing_in: f32) -> Option<Reading> {
    shared().twin.read(now, landing_in)
}

/// Whether the clock can place: the clocks linked, VRChat's interval and render moment known.
pub fn ready() -> bool {
    shared().twin.ready()
}

/// The clock itself, for what is drawn from it beyond a reading (the hands sampled per VRChat frame, a take's frame, a sender's frame).
/// `f` must not call back into this module.
pub fn with<R>(f: impl FnOnce(&mut FrameTwin) -> R) -> R {
    f(&mut shared().twin)
}
