//! VRChat's frame clock, one for the whole app (batch 1227, frame-clock round): which VRChat frame is on screen on the vsync a picture
//! laid now lands on, drawn from which pose time, when the next is due, with a confidence and the regime its frames are in
//! ([`Reading`]). Built on [`FrameTwin`] (compositor frame records linked to our clock, each frame's render moment from its own
//! record); every tool that needs it reads this one instead of keeping its own copy.
//!
//! Fed by the tools that use it, from their own turn ([`turn`]): the first to turn in a vsync feeds it, the others find it fed. Nothing
//! feeds it, and it costs nothing, while no such tool is shown. Read only otherwise: [`read`], [`ready`], and [`with`] for what is
//! drawn from the clock, and [`hands_at`]: the hands of a VRChat frame redone from our own polls (batch 1227 frame-clock2: the
//! render moments from the compositor's records, no fit of the head, no call of SteamVR beyond the one record a turn).

use super::held_twin::{apart_rad, FrameSeen, FrameTwin, PoseRing, Sampled};
pub use super::held_twin::Reading;
use orbiters_openvr::{self as vr, Matrix34};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Two feeds closer than this are the same overlay turn (a second reader in it): the record is not read again.
const SAME_TURN: Duration = Duration::from_millis(3);

struct Shared {
    twin: FrameTwin,
    /// Our polls of the hands and the head ([`PoseRing`]): the poses VRChat's frames were drawn with, redone without a call.
    ring: PoseRing,
    fed: Option<Instant>,
    /// The newest frame whose head was checked, and how far VRChat's head in its record was from the head redone from our polls for
    /// that frame's render moment (millimetres at half a metre): the clock's own error, per frame, for the recorder.
    checked: i64,
    head_off_mm: Option<f32>,
    /// The newest frame at the recorder's previous held turn ([`recorder_facts`]).
    asked_newest: i64,
    logged: crate::overlay::vr_log::Every,
}

static CLOCK: LazyLock<Mutex<Shared>> = LazyLock::new(|| Mutex::new(Shared { twin: FrameTwin::default(), ring: PoseRing::default(), fed: None, checked: -1, head_off_mm: None, asked_newest: -1, logged: Default::default() }));

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    CLOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// One turn of the clock from the held camera's turn, while its tools are shown (nothing calls it otherwise, so it costs nothing
/// then): `polled`, when its poses were asked, `for_at` the moment they were predicted for, `poses` the hands and the head (left,
/// right, head), `vsync` the vsync before the turn as the loop's own reading of SteamVR has it, `photons` SteamVR's vsync to photons.
/// One call of SteamVR a turn: `GetFrameTimings` for the newest compositor record. Once per overlay turn whoever asks.
pub fn turn(steamvr: &vr::Client, polled: Instant, for_at: Instant, poses: [Option<Sampled>; 3], vsync: Option<Instant>, photons: f32) {
    turn_with(polled, for_at, poses, vsync, photons, || {
        let compositor = steamvr.compositor().ok()?;
        let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
        if compositor.frame_timings(&mut timings) != 1 {
            return None;
        }
        FrameSeen::from_timing(&timings[0])
    });
}

/// [`turn`] with a record already read by the caller (nightly.22's own clock, while a calibration check records with "Follow VRChat's
/// frame timing" off): no call of SteamVR here.
pub fn turn_seen(polled: Instant, for_at: Instant, poses: [Option<Sampled>; 3], vsync: Option<Instant>, photons: f32, seen: Option<FrameSeen>) {
    turn_with(polled, for_at, poses, vsync, photons, || seen);
}

fn turn_with(polled: Instant, for_at: Instant, poses: [Option<Sampled>; 3], vsync: Option<Instant>, photons: f32, record: impl FnOnce() -> Option<FrameSeen>) {
    let mut clock = shared();
    if clock.fed.is_some_and(|at| polled.saturating_duration_since(at) < SAME_TURN) {
        return;
    }
    clock.fed = Some(polled);
    clock.ring.push(polled, for_at, poses);
    clock.twin.set_photons(photons);
    let Some(seen) = record() else { return };
    let Shared { twin, ring, checked, head_off_mm, logged, .. } = &mut *clock;
    feed(twin, ring, checked, head_off_mm, polled, vsync.unwrap_or(polled), seen);
    if logged.due(Duration::from_secs(5)) {
        let reading = twin.read(Instant::now(), 0.0);
        crate::overlay::vr_log::line(&format!("frame clock: VRChat's frame every {:.1} ms, render moment {:?} ms after a frame's time from the compositor (horizon {:.1} ms), poses kept {} ms, regime {:?}, age on screen {:.1} ms, VRChat's head against ours redone {:?} mm", twin.interval().unwrap_or(0.0) * 1000.0, twin.anchored().map(|(_, l)| l * 1000.0), twin.horizon().unwrap_or(0.0) * 1000.0, ring.reach().as_millis(), reading.map(|r| r.regime), reading.map_or(0.0, |r| r.lag_s * 1000.0), head_off_mm)); // i18n: not shown (diagnostics)
    }
}

/// For the recorder, once per held turn: whether VRChat's frame on screen is one already shown at the previous turn (no new record
/// came between the two turns: the compositor shows the same frame again), and VRChat's frame rate (frames a second, from its
/// interval). None while the clock is not ready.
pub fn recorder_facts() -> (Option<bool>, Option<f32>) {
    let mut clock = shared();
    if !clock.twin.ready() {
        clock.asked_newest = -1;
        return (None, None);
    }
    let newest = clock.twin.newest;
    let reshown = (clock.asked_newest >= 0).then_some(newest == clock.asked_newest);
    clock.asked_newest = newest;
    let fps = clock.twin.interval().filter(|i| *i > 0.0).map(|i| (1.0 / i) as f32);
    (reshown, fps)
}

/// The record told to the twin, and a new frame's head checked against our polls (pure: the tests feed it).
pub(crate) fn feed(twin: &mut FrameTwin, ring: &PoseRing, checked: &mut i64, head_off_mm: &mut Option<f32>, polled: Instant, vsync: Instant, seen: FrameSeen) {
    twin.observe(polled, vsync, seen);
    if twin.newest != *checked && twin.ready() {
        *checked = twin.newest;
        *head_off_mm = head_check(twin, ring, &seen);
    }
}

/// VRChat's head in its newest record against the head redone from our polls for that frame's render moment ([`PoseRing::at`]), as
/// millimetres at half a metre (an angle at the eye and a shift).
fn head_check(twin: &FrameTwin, ring: &PoseRing, seen: &FrameSeen) -> Option<f32> {
    let head = seen.head?;
    let render = twin.render_of_newest()?;
    let redone = ring.at(twin.read_of(render)?, render)?[2]?;
    Some(apart_rad(&redone, &head) * 500.0)
}

/// The clock's reading for a picture laid now that lands `landing_in` seconds from now (see [`FrameTwin::read`]).
pub fn read(now: Instant, landing_in: f32) -> Option<Reading> {
    shared().twin.read(now, landing_in)
}

/// Whether the clock can place: the clocks linked, VRChat's interval and render moment known.
pub fn ready() -> bool {
    shared().twin.ready()
}

/// The last head check ([`head_check`]).
pub fn head_off_mm() -> Option<f32> {
    shared().head_off_mm
}

/// The hands VRChat's frame drew with, for a render moment (our clock): redone from our polls about its read.
pub fn hands_at(render: Instant) -> Option<[Option<Matrix34>; 2]> {
    let clock = shared();
    let read = clock.twin.read_of(render)?;
    clock.ring.at(read, render).map(|p| [p[0], p[1]])
}

/// The clock itself, for what is drawn from it beyond a reading (a take's frame, a sender's frame). `f` must not call back into
/// this module.
pub fn with<R>(f: impl FnOnce(&mut FrameTwin) -> R) -> R {
    f(&mut shared().twin)
}

/// Forget the polls (the camera let go or closed): a new carry starts from fresh ones.
pub fn release() {
    let mut clock = shared();
    clock.ring.clear();
    clock.twin.release();
}
