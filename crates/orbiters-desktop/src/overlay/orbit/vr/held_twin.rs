//! The held camera's tools as VRChat's own frame has its panel (batch 1227, stream B).
//!
//! VRChat draws the camera panel it carries at the controller pose of ITS frame: the pose SteamVR predicted, at that frame's
//! `WaitGetPoses`, for when the frame lights the displays. That picture then stays up for the whole of VRChat's frame (two vsyncs
//! at 36 fps on a 72 Hz headset). Our tools used a fresh prediction at every overlay turn (about 89 a second): relative to the
//! panel they ran ahead by anything from nothing to a whole VRChat frame, a sawtooth that a wrist turn multiplies by the tool's
//! lever (200 deg/s, 27.8 ms, 25 cm: 24 mm).
//!
//! [`FrameTwin`] keeps VRChat's frame clock: which compositor frame is shown when, from `GetFrameTimings`, and the moment each
//! frame's poses were for (its "render moment"), learnt on the head, where the truth is free: the compositor keeps the head pose
//! each frame was drawn with (`hmd_pose`), and SteamVR's pose history says when the head was there. The same moment is then used
//! for the controllers (VRChat reads all poses from one `WaitGetPoses`), and one sample of the hands per VRChat frame is held for
//! every vsync that frame is shown on.
//!
//! What is assumed and not proven here (see the batch notes): that VRChat's controllers are drawn at the head's moment (no late
//! update of the hands), and that Virtual Desktop's repeated present shows VRChat's frame without moving the hands in it.
//!
//! Batch 1227 frame-clock2: the app takes each frame's render moment from the compositor's record ([`FrameTwin::horizon`]) and
//! VRChat's hands from our own polls ([`PoseRing`]). The head fit ([`FrameTwin::learn`]) and the hands held per frame
//! ([`FrameTwin::hands_for`]) stay for the tests and replays that compare the two clocks; the app no longer calls them.
#![cfg_attr(not(test), allow(dead_code))]

use crate::overlay::orbit::camera_reckon::{then, undone};
use orbiters_openvr::Matrix34;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many render moments the lead is the median of: about a second of turning at 36 fps, learnt at most every [`LEARN_EVERY`].
const LEADS_KEPT: usize = 24;
/// Render moments needed before the twin is used: one stray fit does not move the tools.
pub const LEADS_NEEDED: usize = 5;
/// At most one head fit this often (each asks SteamVR's history about 45 times, 4 us an ask).
pub const LEARN_EVERY: Duration = Duration::from_millis(60);
/// Where a frame's render moment is looked for, on our clock, about the vsync it was first seen after: from a frame's interval (and
/// this) before it, to this after it. A frame's poses are predicted for its display, which it is seen at, or for one of the vsyncs
/// it takes to draw before it. Looked for on our clock, not SteamVR's as the twin links it: that link runs behind by the least delay
/// a record is seen with, a whole frame for a compositor that records a frame once shown.
const WINDOW_BEFORE_S: f64 = 0.01;
const WINDOW_AFTER_S: f64 = 0.03;
/// A frame is fitted once its whole window is in the past by this much (SteamVR keeps about 100 ms of history).
const FIT_AFTER_S: f64 = 0.005;
/// The head must turn this fast (rad/s) or move this fast (m/s) around the moment for the moment to be told from its neighbours.
const DISCRIMINATES_RAD_S: f32 = 0.25;
const DISCRIMINATES_M_S: f32 = 0.15;
/// How far the best fit may still be from the compositor's head pose (radians, metres): a fit worse than this is another pose.
const FIT_AT_MOST_RAD: f32 = 0.009;
const FIT_AT_MOST_M: f32 = 0.004;
/// A lever, to weigh a position difference as an angle seen from the eyes (metres).
const LEVER_M: f32 = 0.25;
/// A frame due this little after a vsync is taken as shown on it (rounding of the clocks, a vsync read a little late).
const SHOWN_TOLERANCE_S: f64 = 0.002;
/// Frames kept, for the interval and for the frames just shown.
const FRAMES_KEPT: usize = 16;
/// How long the link between SteamVR's clock and ours is the least delay over (seconds of frames).
const LINKS_KEPT: usize = 240;

/// One compositor frame as `GetFrameTimings` gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSeen {
    pub index: u32,
    /// `m_flSystemTimeInSeconds`: SteamVR's clock.
    pub system_s: f64,
    pub presents: u32,
    /// `m_flWaitGetPosesCalledMs`, from the frame's system time.
    pub wait_get_poses_ms: f32,
    /// `m_flNewPosesReadyMs`, from the frame's system time: when VRChat's `WaitGetPoses` returned its poses (batch 1227
    /// frame-clock2: the moment its poses were predicted from). None where the compositor gives no sane value.
    pub new_poses_ready_ms: Option<f32>,
    /// `m_flNewFrameReadyMs`, from the frame's system time: when VRChat's frame was ready to show (its GPU work done).
    pub new_frame_ready_ms: Option<f32>,
    /// The head pose the scene application drew the frame with, when valid.
    pub head: Option<Matrix34>,
    /// `m_nReprojectionFlags`: [`MOTION_SMOOTHED`] when SteamVR's motion smoothing drew the frames between VRChat's.
    pub reprojection: u32,
}

/// `VRCompositor_ReprojectionMotion`: SteamVR synthesised the vsyncs between VRChat's frames from their motion (a held panel then
/// moves on between VRChat's frames rather than staying where its frame drew it). Logged; see the batch notes.
pub const MOTION_SMOOTHED: u32 = 0x08;

impl FrameSeen {
    pub fn from_timing(t: &orbiters_openvr::compositor::FrameTiming) -> Option<Self> {
        (t.system_time_s.is_finite() && t.system_time_s > 0.0).then(|| Self {
            index: t.frame_index,
            system_s: t.system_time_s,
            presents: t.num_frame_presents,
            wait_get_poses_ms: t.wait_get_poses_called_ms,
            new_poses_ready_ms: (t.new_poses_ready_ms.is_finite() && (-50.0..250.0).contains(&t.new_poses_ready_ms)).then_some(t.new_poses_ready_ms),
            new_frame_ready_ms: (t.new_frame_ready_ms.is_finite() && (-50.0..500.0).contains(&t.new_frame_ready_ms)).then_some(t.new_frame_ready_ms),
            head: t.hmd_pose.pose_is_valid.then_some(t.hmd_pose.device_to_absolute),
            reprojection: t.reprojection_flags,
        })
    }
}

/// A head fit's outcome, for the log (`held twin:` lines) and the tests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fitted {
    /// The render moment, seconds after the frame's system time, and how far the head then was from `hmd_pose` (radians at the eye).
    Learnt { lead_s: f32, residual_rad: f32 },
    /// The head was too still around the moment to tell it from its neighbours.
    TooStill,
    /// SteamVR's history did not reach, or no moment of it was near the compositor's pose.
    NoMatch,
}

/// What a frame's render moment is counted from, chosen by which gives the steadier moments (measured, never assumed): the frame's
/// own system time, or the next frame's. A compositor that predicts each frame for its real display (throttled, or the frame's
/// length known) puts the moment a steady time after the NEXT frame's beginning, whatever the frame's length; one that predicts for
/// the vsync after the frame's beginning puts it a steady time after the frame's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Own = 0,
    Next = 1,
}

/// VRChat's frame clock and the hands held for its frame. See the module's note.
#[derive(Clone, Debug)]
pub struct FrameTwin {
    epoch: Instant,
    /// Ours minus SteamVR's, per record seen: the least is the link (a record is never seen before its system time).
    links: VecDeque<f64>,
    /// VRChat's frames, one per frame whatever the records: a record repeating the newest frame (more presents, the same head)
    /// is the same frame shown again.
    frames: VecDeque<FrameSeen>,
    /// For each of `frames`, the vsync it was first seen after (our clock, seconds from `epoch`): it is shown from then. Observed,
    /// whatever the compositor's records mean and whatever the moment its poses were predicted for.
    shown_from: VecDeque<f64>,
    /// The number of the newest frame in `frames` (counted by the twin from the first frame seen).
    pub(crate) newest: i64,
    /// Frames whose head pose waits to be fitted, with when each was first seen (our clock).
    pending: VecDeque<(FrameSeen, f64)>,
    /// Render moments found, from the frame's own system time and from the next frame's ([`Anchor`]).
    leads: [VecDeque<f32>; 2],
    learnt_at: Option<Instant>,
    /// Hands sampled for a render moment (SteamVR's clock), newest last: one sample per VRChat frame, taken as the frame begins
    /// (when VRChat read its own) and held for every vsync it is shown on.
    held: VecDeque<(f64, [Option<Matrix34>; 2])>,
    /// Fits made and kept since the start, for the log.
    pub fits: (u32, u32),
    /// The last vsync told to [`Self::observe`] (our clock), and the spacings between the vsyncs told: the display's period, measured.
    vsync: Option<f64>,
    periods: VecDeque<f64>,
    /// How the twin says whether VRChat's next frame is up on a vsync: forced ([`Predictor`]), or None: the one that said it right
    /// more often lately (both foresee every vsync and are scored when it comes).
    pub predictor: Option<Predictor>,
    /// The next vsync (our clock) and the newest frame each predictor said would be up on it; how often each was right lately.
    foreseen: Option<(f64, [Option<i64>; 3])>,
    pub scores: [f32; 3],
    /// Whether the tools follow SteamVR's motion smoothing ([`Self::smoothing`]); off only to compare in the tests.
    pub follow_smoothing: bool,
    /// Readings whose earlier frame had no held sample (taken from SteamVR's history instead).
    pub missed: u32,
    /// [`Self::anchor_spread`] for the leads as they were (their lengths and values folded): asked several times a turn, they change
    /// only when a fit is learnt.
    anchor_kept: std::cell::Cell<Option<(LeadsKey, Option<(Anchor, f32, f32)>)>>,
    /// SteamVR's vsync-to-photons time (seconds), once told ([`Self::set_photons`]): with it the render moments come from the
    /// compositor's own records ([`Self::horizon`]), never from a fit of the head.
    photons_s: Option<f32>,
    /// Per new frame: the vsync it was first seen after (ours) less when SteamVR says it was ready ([`Self::ready_link`]).
    ready_links: VecDeque<f64>,
}

type LeadsKey = [u64; 4];

/// How [`FrameTwin::shown`] says whether VRChat's next frame is up on the vsync a picture lands on, when VRChat's frames last a varying
/// number of vsyncs (a frame rate on a vsync's edge, or changing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Predictor {
    /// The share of VRChat's recent frame spacings that would bring it by then.
    Share,
    /// VRChat's cadence under its recent frames: each frame up on the first vsync at or after a steady beat, the beat's phase bounded
    /// by every recent frame; the share where the frames disagree with any steady beat (frame times at random about a vsync's edge).
    Phase,
    /// The translate stream's rule (F, 7ad4c69ea `up_at`): the frames the middle of the last three spacings brings are sure, one more as
    /// likely as the share of the recent spacings that bring it.
    Middle,
}

/// How much each vsync's outcome weighs in a predictor's score (about the last 20 vsyncs count).
const SCORE_WEIGHT: f32 = 0.05;
/// A chance of VRChat's next frame under this is none ([`FrameTwin::shown`]).
const NO_CHANCE: f32 = 0.01;
/// Spacings of vsyncs kept for the display's period.
const PERIODS_KEPT: usize = 32;

impl Default for FrameTwin {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

/// Seconds between two instants, signed.
fn signed(from: Instant, to: Instant) -> f64 {
    if to >= from { to.duration_since(from).as_secs_f64() } else { -from.duration_since(to).as_secs_f64() }
}

/// How far apart two poses are, as an angle at the eye: their turn, and their distance over [`LEVER_M`].
pub fn apart_rad(a: &Matrix34, b: &Matrix34) -> f32 {
    let d = undone(a);
    let r = then(&d, b);
    // atan2 of the skew part and the trace: exact for small turns, where acos of the trace loses a third of a milliradian in f32.
    let skew = [r.m[2][1] - r.m[1][2], r.m[0][2] - r.m[2][0], r.m[1][0] - r.m[0][1]];
    let turn = (skew[0] * skew[0] + skew[1] * skew[1] + skew[2] * skew[2]).sqrt().atan2(r.m[0][0] + r.m[1][1] + r.m[2][2] - 1.0);
    let dist = (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt();
    turn + dist / LEVER_M
}

fn median(values: &VecDeque<f32>) -> Option<f32> {
    if values.is_empty() {
        return None;
    }
    let mut v: Vec<f32> = values.iter().copied().collect();
    v.sort_by(f32::total_cmp);
    Some(v[v.len() / 2])
}

/// The median distance from the median: how steady a set of moments is.
fn spread(values: &VecDeque<f32>) -> Option<f32> {
    let m = median(values)?;
    median(&values.iter().map(|v| (v - m).abs()).collect())
}

/// VRChat's frame shown on a vsync ([`FrameTwin::shown`]): its render moment, and the next frame's with how likely it is up instead.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub render: Instant,
    pub next: Option<(Instant, f32)>,
}

/// The regime of VRChat's frames ([`FrameTwin::read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    /// Every recent frame lasted the same number of vsyncs: which frame is up is known.
    Steady,
    /// Recent frames lasted different numbers of vsyncs (a frame rate on a vsync's edge, or changing), no smoothing: the next frame
    /// is up or not as likely as the recent spacings say.
    Changing,
    /// SteamVR's motion smoothing (`VRCompositor_ReprojectionMotion` on the newest record): the vsyncs between VRChat's frames show
    /// its last two frames' motion carried on.
    Smoothed,
    /// VRChat's newest frame has been up far longer than its frames last: held (or, smoothed, carried on at most a frame).
    Stalled,
}

/// What the screen shows of a held object on the vsync landed on ([`FrameTwin::read`]): render moments (our clock) of VRChat's frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnScreen {
    /// That frame's pose.
    Frame(Instant),
    /// The two frames' poses weighed: the second as likely up as the weight.
    Blend(Instant, Instant, f32),
    /// The second frame's motion from the first carried on: `w` from 1 (the second's pose) to 1 + [`MOST_CARRIED`].
    CarriedOn(Instant, Instant, f32),
}

/// The shared reading of VRChat's frame clock (see [`FrameTwin::read`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub on_screen: OnScreen,
    /// The pose time the screen shows (our clock).
    pub pose_at: Instant,
    /// The twin's number of the newest VRChat frame seen.
    pub frame: i64,
    /// When VRChat's next frame is due up, when its cadence says.
    pub next_due: Option<Instant>,
    /// How far the pose shown lags the vsync landed on (seconds), and the spread of the render moments it rests on.
    pub lag_s: f32,
    pub spread_s: f32,
    /// 0 to 1: how sure the reading is (the chosen predictor's recent score, the chance of the likelier frame, the cadence's hold).
    pub confidence: f32,
    pub regime: Regime,
}

/// Smoothing carries a frame's motion on by at most this many of its spacings (one: as far as the next frame would bring it).
pub const MOST_CARRIED: f64 = 1.0;
/// A frame up longer than this many of the usual spacings, and at least this many vsyncs, is a stall.
const STALLED_AFTER: f64 = 2.5;
const STALLED_AT_LEAST_VSYNCS: f64 = 3.0;

/// How many of VRChat's newest frame spacings say whether its next frame is up by a vsync: a change of its frame rate is followed
/// within that many frames.
const SPACINGS_SEEN: usize = 6;

/// The moment whose pose an [`OnScreen`] shows (a carry's on the line of its two frames).
pub fn pose_time(on: OnScreen) -> Instant {
    match on {
        OnScreen::Frame(a) => a,
        OnScreen::Blend(a, b, w) => a + b.saturating_duration_since(a).mul_f32(w.clamp(0.0, 1.0)),
        OnScreen::CarriedOn(a, b, w) => b + b.saturating_duration_since(a).mul_f32((w - 1.0).max(0.0)),
    }
}

/// `a` moved toward `b` by `w` (0 to 1): the hands of two VRChat frames weighed by how likely each is shown. Their entries mixed,
/// the turn made a rotation again (the two are a frame apart: a few degrees at most).
pub fn blend(a: &Matrix34, b: &Matrix34, w: f32) -> Matrix34 {
    mixed(a, b, w.clamp(0.0, 1.0))
}

/// `b` carried on past `a` by `w - 1` of the way from `a` to `b` (`w` from 1 to 2): SteamVR's motion smoothing continuing VRChat's
/// last two frames' motion on the vsyncs it makes between them ([`FrameTwin::smoothing`]).
pub fn extrapolate(a: &Matrix34, b: &Matrix34, w: f32) -> Matrix34 {
    mixed(a, b, w.clamp(1.0, 2.0))
}

fn mixed(a: &Matrix34, b: &Matrix34, w: f32) -> Matrix34 {
    let mut m = a.m;
    for (i, row) in m.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v += (b.m[i][j] - *v) * w;
        }
    }
    // Gram-Schmidt on the columns.
    let col = |m: &[[f32; 4]; 3], c: usize| [m[0][c], m[1][c], m[2][c]];
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-9);
        v.map(|x| x / l)
    };
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let x = norm(col(&m, 0));
    let y0 = col(&m, 1);
    let y = norm(std::array::from_fn(|i| y0[i] - dot(x, y0) * x[i]));
    let z = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    for i in 0..3 {
        m[i][0] = x[i];
        m[i][1] = y[i];
        m[i][2] = z[i];
    }
    Matrix34 { m }
}

/// SteamVR's running start: a scene application gets its poses about this long before the vsync its frame begins on.
pub const RUNNING_START_S: f64 = 0.003;
/// Frames with a compositor render moment needed before the clock places (a fifth of a second at 17 fps).
const COMPOSITOR_LEADS_NEEDED: usize = 3;
/// Frames with a ready time needed before [`FrameTwin::ready_link`] links the clocks (half a second at 17 fps).
const READY_LINKS_NEEDED: usize = 8;
/// How late [`FrameTwin::ready_link`] puts a moment on our clock, about (the frames ready last are ready about this before a vsync).
const READY_LINK_LATE_S: f64 = 0.002;

/// A frame sends its OSC at least this long after it begins (its `WaitGetPoses`, then its update): something received sooner than this after a
/// frame's beginning came from the frame before ([`FrameTwin::sent_by_frame`], batch 1227 D).
pub(crate) const SENT_AFTER_BEGIN_S: f64 = 0.001;
/// A sample held for a render moment serves a frame whose moment is this close.
const HELD_MATCH_S: f64 = 0.002;
/// Samples held: the frame shown, the one being drawn, and a few more for frames whose moment moved when their record came.
const HELD_KEPT: usize = 6;
/// The frame interval is the median of this many of the newest spacings: a change of VRChat's frame rate is followed within
/// two frames.
const SPACINGS_KEPT: usize = 3;

impl FrameTwin {
    pub fn new(epoch: Instant) -> Self {
        Self { epoch, links: VecDeque::new(), frames: VecDeque::new(), shown_from: VecDeque::new(), newest: -1, pending: VecDeque::new(), leads: [VecDeque::new(), VecDeque::new()], learnt_at: None, held: VecDeque::new(), fits: (0, 0), vsync: None, periods: VecDeque::new(), predictor: None, foreseen: None, scores: [0.5; 3], follow_smoothing: true, missed: 0, anchor_kept: std::cell::Cell::new(None), photons_s: None, ready_links: VecDeque::new() }
    }

    fn local(&self, at: Instant) -> f64 {
        signed(self.epoch, at)
    }

    /// Ours minus SteamVR's clock, when known.
    fn link(&self) -> Option<f64> {
        self.ready_link().or_else(|| self.links.iter().copied().reduce(f64::min))
    }

    /// Ours minus SteamVR's clock from when frames were ready (batch 1227 frame-clock2): a frame goes up on the first vsync after it is
    /// ready, and its record is seen from then (never before: no record is read with no present), so the vsync it was first seen after
    /// less its ready time is the link plus how long before that vsync it was ready, a few milliseconds at most for the frames ready
    /// last. The tenth percentile over the frames kept: a stray record does not move it. The old link (the least delay after a frame's
    /// system time) runs a whole frame behind. Once [`READY_LINKS_NEEDED`] frames have a ready time.
    fn ready_link(&self) -> Option<f64> {
        if self.photons_s.is_none() || self.ready_links.len() < READY_LINKS_NEEDED {
            return None;
        }
        let mut v: Vec<f64> = self.ready_links.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 10])
    }

    /// A frame's poses: when VRChat read them and the moment they were predicted for (our clock, seconds from the epoch), from its
    /// record alone. Its read (`system time + m_flNewPosesReadyMs`) put on our clock by [`Self::ready_link`] lands a few milliseconds
    /// late at most; SteamVR hands poses out a running start before a vsync, so the read is the running start before the nearest of
    /// our vsyncs, and the poses are for the photons of the vsync after that one (Valve's prediction for a scene application).
    fn compositor_moments(&self, frame: &FrameSeen) -> Option<(f64, f64)> {
        let link = self.ready_link()?;
        let (vsync, period, photons) = (self.vsync?, self.vsync_period()?, f64::from(self.photons_s?));
        // The ready link's lateness (about 2 ms) taken off before the nearest vsync is chosen.
        let read = frame.system_s + f64::from(frame.new_poses_ready_ms?) / 1000.0 + link - READY_LINK_LATE_S;
        let on = vsync + ((read + RUNNING_START_S - vsync) / period).round() * period;
        Some((on - RUNNING_START_S, on + period + photons))
    }

    /// SteamVR's clock at `at`.
    pub fn system_at(&self, at: Instant) -> Option<f64> {
        Some(self.local(at) - self.link()?)
    }

    /// Our instant for SteamVR's clock `system_s`.
    pub fn instant_of(&self, system_s: f64) -> Option<Instant> {
        let local = system_s + self.link()?;
        Some(if local >= 0.0 { self.epoch + Duration::from_secs_f64(local) } else { self.epoch.checked_sub(Duration::from_secs_f64(-local))? })
    }

    /// The newest compositor record, read at `now`, the last vsync at `vsync`. Cheap: does nothing when it is the record already seen.
    pub fn observe(&mut self, now: Instant, vsync: Instant, frame: FrameSeen) {
        self.record(now, vsync, frame);
        self.foresee();
    }

    /// Scores the predictors on the vsync they foresaw once it has come (the frames first seen after it are its truth), and has them
    /// foresee the next one. A few comparisons a vsync.
    fn foresee(&mut self) {
        let (Some(vsync), Some(period)) = (self.vsync, self.vsync_period()) else { return };
        if let Some((due, said)) = self.foreseen {
            if vsync + SHOWN_TOLERANCE_S < due {
                return;
            }
            self.foreseen = None;
            // Scored only on the vsync itself (a later one is another question).
            if vsync - due < period / 2.0 {
                let later = self.shown_from.iter().filter(|s| **s > due + SHOWN_TOLERANCE_S).count() as i64;
                let up = self.newest - later;
                for (score, said) in self.scores.iter_mut().zip(said) {
                    if let Some(said) = said {
                        *score += (f32::from(u8::from(said == up)) - *score) * SCORE_WEIGHT;
                    }
                }
            }
        }
        let due = vsync + period;
        let said = [Predictor::Share, Predictor::Phase, Predictor::Middle].map(|p| self.by(p, due).map(|(surely, more)| self.newest + surely + i64::from(more >= 0.5)));
        self.foreseen = Some((due, said));
    }

    /// The predictor used: forced, or the one right more often lately (the share unless another is clearly better).
    pub fn using(&self) -> Predictor {
        self.predictor.unwrap_or_else(|| {
            let best = if self.scores[2] > self.scores[1] { Predictor::Middle } else { Predictor::Phase };
            let score = self.scores[1].max(self.scores[2]);
            if score > self.scores[0] + 0.02 { best } else { Predictor::Share }
        })
    }

    fn by(&self, predictor: Predictor, landing: f64) -> Option<(i64, f32)> {
        match predictor {
            Predictor::Phase => self.by_phase(landing).or_else(|| self.by_share(landing)),
            Predictor::Share => self.by_share(landing),
            Predictor::Middle => self.by_middle(landing),
        }
    }

    fn record(&mut self, now: Instant, vsync: Instant, frame: FrameSeen) {
        let at = self.local(vsync.min(now));
        if let Some(was) = self.vsync.replace(at) {
            let step = at - was;
            // A display from 57 to 220 Hz; a turn that missed a vsync gives two periods, left out.
            if (0.0045..0.0175).contains(&step) {
                self.periods.push_back(step);
                while self.periods.len() > PERIODS_KEPT {
                    self.periods.pop_front();
                }
            }
        }
        let back = self.frames.back().copied();
        if back.is_some_and(|f| f.index == frame.index && f.system_s == frame.system_s) {
            return;
        }
        // A frame index or time going back is a new compositor (SteamVR restarted): everything learnt of the old one goes.
        if back.is_some_and(|f| frame.index < f.index || frame.system_s < f.system_s) {
            let (predictor, photons_s) = (self.predictor, self.photons_s);
            *self = Self { predictor, photons_s, ..Self::new(self.epoch) };
        }
        self.links.push_back(self.local(now) - frame.system_s);
        while self.links.len() > LINKS_KEPT {
            self.links.pop_front();
        }
        // A compositor that keeps one record per vsync repeats VRChat's frame with more presents and the very same head pose (a worn
        // headset's pose is never the same to the bit in two frames: its tracking moves by micrometres).
        let repeat = back.is_some_and(|f| frame.presents > f.presents && f.head.map(|h| h.m) == frame.head.map(|h| h.m));
        if repeat {
            return;
        }
        self.frames.push_back(frame);
        self.shown_from.push_back(self.local(vsync.min(now)));
        if let Some(ready) = frame.new_frame_ready_ms {
            self.ready_links.push_back(self.local(vsync.min(now)) - (frame.system_s + f64::from(ready) / 1000.0));
            while self.ready_links.len() > LINKS_KEPT {
                self.ready_links.pop_front();
            }
        }
        self.newest += 1;
        while self.frames.len() > FRAMES_KEPT {
            self.frames.pop_front();
            self.shown_from.pop_front();
        }
        if frame.head.is_some() {
            self.pending.push_back((frame, self.local(vsync.min(now))));
            while self.pending.len() > 8 {
                self.pending.pop_front();
            }
        }
    }

    /// VRChat's frame interval (seconds): the median of the newest spacings of its frames, so a change of frame rate is followed at
    /// once, and a frame rate is never assumed.
    pub fn interval(&self) -> Option<f64> {
        let n = self.frames.len();
        let from = n.saturating_sub(SPACINGS_KEPT + 1);
        let mut steps: Vec<f64> = (from + 1..n).map(|i| self.frames[i].system_s - self.frames[i - 1].system_s).filter(|s| *s > 0.004 && *s < 0.1).collect();
        if steps.is_empty() {
            return None;
        }
        steps.sort_by(f64::total_cmp);
        Some(steps[steps.len() / 2])
    }

    /// What render moments are counted from, and the moment, when learnt: the steadier of the two ([`Anchor`]).
    pub fn anchored(&self) -> Option<(Anchor, f32)> {
        self.anchor_spread().map(|(a, l, _)| (a, l))
    }

    /// [`Self::anchored`] with the spread of that anchor's leads.
    fn anchor_spread(&self) -> Option<(Anchor, f32, f32)> {
        if self.photons_s.is_some() {
            return self.compositor_leads();
        }
        // Every lead folded in (a few dozen multiplications, far less than the sorts it spares).
        let fold = |a: usize| self.leads[a].iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ u64::from(v.to_bits())).wrapping_mul(0x100_0000_01b3));
        let key = [self.leads[0].len() as u64, fold(0), self.leads[1].len() as u64, fold(1)];
        if let Some((k, kept)) = self.anchor_kept.get() {
            if k == key {
                return kept;
            }
        }
        let found = self.anchor_found();
        self.anchor_kept.set(Some((key, found)));
        found
    }

    fn anchor_found(&self) -> Option<(Anchor, f32, f32)> {
        let usable = |a: Anchor| (self.leads[a as usize].len() >= LEADS_NEEDED).then(|| (a, median(&self.leads[a as usize]), spread(&self.leads[a as usize])));
        match (usable(Anchor::Own), usable(Anchor::Next)) {
            (Some((_, Some(own), Some(so))), Some((_, Some(next), Some(sn)))) => Some(if sn + 0.0005 < so { (Anchor::Next, next, sn) } else { (Anchor::Own, own, so) }),
            (Some((a, Some(l), s)), _) | (None, Some((a, Some(l), s))) => Some((a, l, s.unwrap_or(0.0))),
            _ => None,
        }
    }

    /// How long after VRChat's `WaitGetPoses` returned the moment its poses are predicted for (seconds): SteamVR's running start
    /// (it hands a frame its poses about [`RUNNING_START_S`] before the vsync the frame begins on), the frame's vsync, and the vsync
    /// to the photons (Valve's pose prediction for a scene application). None until the photons are told and the vsyncs measured.
    /// Unproven in a headset: the recorder checks it per frame on the head ([`super::frame_clock`]'s head residual).
    pub fn horizon(&self) -> Option<f64> {
        Some(RUNNING_START_S + self.vsync_period()? + f64::from(self.photons_s?))
    }

    /// The vsync-to-photons time told once SteamVR gives it: from then on the render moments are the compositor's.
    pub fn set_photons(&mut self, photons_s: f32) {
        if photons_s.is_finite() && (0.0..0.1).contains(&photons_s) {
            self.photons_s = Some(photons_s);
        }
    }

    /// A frame's render moment after its own system time from its record alone: when its poses were ready plus [`Self::horizon`].
    fn compositor_lead(&self, frame: &FrameSeen) -> Option<f32> {
        let (_, target) = self.compositor_moments(frame)?;
        Some((target - self.link()? - frame.system_s) as f32)
    }

    /// The render moments the compositor's records give ([`Self::compositor_lead`]): their median and spread over the frames kept, once
    /// [`COMPOSITOR_LEADS_NEEDED`] frames have one. Always counted from the frame's own time ([`Anchor::Own`]).
    fn compositor_leads(&self) -> Option<(Anchor, f32, f32)> {
        let mut kept = [0f32; FRAMES_KEPT];
        let mut n = 0;
        for f in self.frames.iter().rev().take(FRAMES_KEPT) {
            if let Some(l) = self.compositor_lead(f) {
                kept[n] = l;
                n += 1;
            }
        }
        if n < COMPOSITOR_LEADS_NEEDED {
            return None;
        }
        let v = &mut kept[..n];
        v.sort_by(f32::total_cmp);
        let m = v[n / 2];
        let mut dev = [0f32; FRAMES_KEPT];
        for (d, x) in dev.iter_mut().zip(v.iter()) {
            *d = (x - m).abs();
        }
        dev[..n].sort_by(f32::total_cmp);
        Some((Anchor::Own, m, dev[n / 2]))
    }

    /// The newest frame's render moment (our clock).
    pub fn render_of_newest(&self) -> Option<Instant> {
        self.instant_of(self.render_of(self.newest)?)
    }

    /// The moment VRChat read the poses of the frame whose render moment is `render` (our clock): [`Self::horizon`] before it.
    pub fn read_of(&self, render: Instant) -> Option<Instant> {
        render.checked_sub(Duration::from_secs_f64(self.horizon()?))
    }

    /// The render moment, seconds after the anchoring frame's system time, when learnt.
    pub fn lead(&self) -> Option<f32> {
        self.anchored().map(|(_, l)| l)
    }

    /// Whether the twin can place: the clocks linked, the interval and the lead known.
    pub fn ready(&self) -> bool {
        self.link().is_some() && self.interval().is_some() && self.lead().is_some()
    }

    /// When frame `number` began (SteamVR's clock): seen, or on VRChat's newest cadence past the newest frame seen.
    fn begins(&self, number: i64) -> Option<f64> {
        let newest = self.frames.back()?;
        if number <= self.newest {
            let back = usize::try_from(self.newest - number).ok()?;
            return self.frames.len().checked_sub(back + 1).map(|i| self.frames[i].system_s);
        }
        // A frame's time follows the vsync a frame (itself, or the one before) is first up on, by a steady delay: the future ones from
        // the vsyncs the beat brings them up on (a frame rate on a vsync's edge alternates its spacings, which one interval misses).
        if self.using() == Predictor::Phase {
            if let Some(((shift, delay), link)) = self.begins_from_up().zip(self.link()) {
                if let Some(up) = self.up_on(number - shift) {
                    return Some(up - link + delay);
                }
            }
        }
        Some(newest.system_s + (number - self.newest) as f64 * self.interval()?)
    }

    /// How a frame's time follows the vsyncs frames are first up on: from its own (`0`, a compositor that records a frame once shown)
    /// or the one before's (`1`, a frame begun as the one before went up), whichever is steadier, and the delay (median).
    fn begins_from_up(&self) -> Option<(i64, f64)> {
        let link = self.link()?;
        let n = self.frames.len();
        let mut best: Option<(f64, i64, f64)> = None;
        for shift in [0usize, 1] {
            let mut d: Vec<f64> = (shift..n).map(|i| self.frames[i].system_s - (self.shown_from[i - shift] - link)).collect();
            if d.len() < 4 {
                continue;
            }
            d.sort_by(f64::total_cmp);
            let m = d[d.len() / 2];
            let mut dev: Vec<f64> = d.iter().map(|x| (x - m).abs()).collect();
            dev.sort_by(f64::total_cmp);
            let spread = dev[dev.len() / 2];
            if best.is_none_or(|(s, _, _)| spread + 1e-4 < s) {
                best = Some((spread, shift as i64, m));
            }
        }
        best.filter(|(spread, _, _)| *spread < 0.002).map(|(_, shift, delay)| (shift, delay))
    }

    /// The vsync (our clock) frame `number` is first up on: seen, or brought by VRChat's beat.
    fn up_on(&self, number: i64) -> Option<f64> {
        if number <= self.newest {
            let back = usize::try_from(self.newest - number).ok()?;
            return self.shown_from.len().checked_sub(back + 1).map(|i| self.shown_from[i]);
        }
        let (lo, hi, m, period) = self.beat()?;
        let vsync = self.vsync?;
        let beat = (lo + hi) / 2.0 + (number - self.newest) as f64 * m;
        Some(vsync + ((beat - vsync) / period - 1e-6).ceil() * period)
    }

    /// VRChat's beat under its recent frames ([`Predictor::Phase`]): the newest frame's beat lies in `lo..hi` (our clock), one beat
    /// every `m`; with the display's period. None where no steady beat fits.
    fn beat(&self) -> Option<(f64, f64, f64, f64)> {
        let period = self.vsync_period()?;
        let n = self.shown_from.len();
        let k = n.checked_sub(1)?.min(SPACINGS_SEEN);
        if k < 3 {
            return None;
        }
        let last = *self.shown_from.back()?;
        let m = (last - self.shown_from[n - 1 - k]) / k as f64;
        if !(0.004..0.1).contains(&m) {
            return None;
        }
        // The newest frame's beat: at most each frame's vsync carried forward by the beat, more than that less a vsync.
        let carried = (0..=k).map(|j| self.shown_from[n - 1 - j] + j as f64 * m);
        let hi = carried.clone().fold(f64::INFINITY, f64::min);
        let lo = carried.fold(f64::NEG_INFINITY, f64::max) - period;
        (lo <= hi + SHOWN_TOLERANCE_S).then_some((lo.min(hi), hi, m, period))
    }

    /// Frame `number`'s render moment (SteamVR's clock).
    fn render_of(&self, number: i64) -> Option<f64> {
        let (anchor, lead) = self.anchored()?;
        // A frame seen: its own record's moment (the compositor's, [`Self::compositor_lead`]).
        if self.photons_s.is_some() && (self.newest - self.frames.len() as i64 + 1..=self.newest).contains(&number) {
            let frame = &self.frames[self.frames.len() - 1 - usize::try_from(self.newest - number).ok()?];
            if let Some(own) = self.compositor_lead(frame) {
                return Some(frame.system_s + f64::from(own));
            }
        }
        Some(self.begins(number + anchor as i64)? + f64::from(lead))
    }

    /// Fits one waiting frame's head pose against SteamVR's history, at most every [`LEARN_EVERY`]. `history(s)` is the head as SteamVR
    /// says it was (or will be) `s` seconds from `now`.
    pub fn learn(&mut self, now: Instant, history: &mut dyn FnMut(f32) -> Option<Matrix34>) -> Option<Fitted> {
        if self.learnt_at.is_some_and(|at| now.saturating_duration_since(at) < LEARN_EVERY) {
            return None;
        }
        let now_local = self.local(now);
        let link = self.link()?;
        let before = self.interval().unwrap_or(0.03) + WINDOW_BEFORE_S;
        // The newest frame whose window is wholly past; older ones are dropped (history may not reach them).
        let ready = self.pending.iter().rposition(|(_, seen)| seen + WINDOW_AFTER_S + FIT_AFTER_S <= now_local)?;
        let (frame, seen) = self.pending[ready];
        self.pending.drain(..=ready);
        self.learnt_at = Some(now);
        let head = frame.head?;
        let (from, to) = (seen - before, seen + WINDOW_AFTER_S);
        let from_now = |t: f64| (t - now_local) as f32;
        let cost = |t: f64, history: &mut dyn FnMut(f32) -> Option<Matrix34>| history(from_now(t)).map(|h| apart_rad(&h, &head));
        // Coarse every 4 ms, then fine every 0.5 ms about the best.
        let mut best: Option<(f64, f32)> = None;
        let mut t = from;
        while t <= to + 1e-9 {
            if let Some(c) = cost(t, history) {
                if best.is_none_or(|(_, b)| c < b) {
                    best = Some((t, c));
                }
            }
            t += 0.004;
        }
        let Some((coarse, _)) = best else {
            self.fits.0 += 1;
            return Some(Fitted::NoMatch);
        };
        for k in -8..=8 {
            let t = coarse + f64::from(k) * 0.0005;
            if let Some(c) = cost(t, history) {
                if best.is_none_or(|(_, b)| c < b) {
                    best = Some((t, c));
                }
            }
        }
        let (at, residual) = best?;
        self.fits.0 += 1;
        // Told from its neighbours only if the head moved around it.
        let (Some(before), Some(after)) = (history(from_now(at - 0.01)), history(from_now(at + 0.01))) else { return Some(Fitted::NoMatch) };
        let d = undone(&before);
        let r = then(&d, &after);
        let turn = ((r.m[0][0] + r.m[1][1] + r.m[2][2] - 1.0) / 2.0).clamp(-1.0, 1.0).acos() / 0.02;
        let speed = (0..3).map(|i| (before.m[i][3] - after.m[i][3]).powi(2)).sum::<f32>().sqrt() / 0.02;
        if turn < DISCRIMINATES_RAD_S && speed < DISCRIMINATES_M_S {
            return Some(Fitted::TooStill);
        }
        let near = residual <= FIT_AT_MOST_RAD + FIT_AT_MOST_M / LEVER_M;
        // The window's edges are no fit: the moment lies outside what was searched.
        let inside = at > from + 0.001 && at < to - 0.001;
        if !near || !inside {
            return Some(Fitted::NoMatch);
        }
        // On the twin's clock: SteamVR's as linked.
        let at = at - link;
        let lead_s = (at - frame.system_s) as f32;
        let next = self.frames.iter().find(|f| f.system_s > frame.system_s).map(|f| f.system_s);
        for (anchor, since) in [(Anchor::Own, Some(frame.system_s)), (Anchor::Next, next)] {
            if let Some(since) = since {
                let leads = &mut self.leads[anchor as usize];
                leads.push_back((at - since) as f32);
                while leads.len() > LEADS_KEPT {
                    leads.pop_front();
                }
            }
        }
        self.fits.1 += 1;
        Some(Fitted::Learnt { lead_s, residual_rad: residual })
    }

    /// VRChat's frame shown on the vsync a picture laid now lands on, `landing_in` seconds from now: the newest frame seen, or a
    /// later one if VRChat's recent frame times bring it by then. Which frame is up is taken from when each frame was first seen (a
    /// vsync), never from its render moment: a compositor may show a frame later than the moment its poses were predicted for.
    /// When VRChat's recent frames would and would not bring the next one by then (a frame time on a vsync's edge: frames of 2 and
    /// 3 vsyncs in turn), no overlay can know which comes: the next is given with the share of recent frames that would have.
    pub fn shown(&self, now: Instant, landing_in: f32) -> Option<Shown> {
        let landing = self.local(now) + f64::from(landing_in.max(0.0));
        let (surely, more) = self.by(self.using(), landing)?;
        // A chance this small is the clocks' rounding: the next frame's hands are not asked for (they would be held from now, a
        // vsync before VRChat reads them).
        let more = if more < NO_CHANCE { 0.0 } else { more };
        let number = self.newest + surely;
        Some(Shown { render: self.instant_of(self.render_of(number)?)?, next: if more > 0.0 { self.instant_of(self.render_of(number + 1)?).map(|r| (r, more)) } else { None } })
    }

    /// The regime VRChat's frames are in for a picture landing at `landing` (our clock): see [`Regime`].
    fn regime_at(&self, landing: f64) -> Option<Regime> {
        let period = self.vsync_period()?;
        let newest = self.frames.back()?;
        let n = self.shown_from.len();
        let up = *self.shown_from.back()?;
        // The newest spacings in vsyncs, on the stack (asked every turn).
        let mut kept = [0i64; SPACINGS_SEEN];
        let mut count = 0;
        for i in n.saturating_sub(SPACINGS_SEEN + 1) + 1..n {
            let v = ((self.shown_from[i] - self.shown_from[i - 1]) / period).round() as i64;
            if v >= 1 {
                kept[count] = v;
                count += 1;
            }
        }
        let spacings = &kept[..count];
        let mut sorted = kept;
        sorted[..count].sort_unstable();
        let usual = sorted[..count].get(count / 2).copied().unwrap_or(1).max(1) as f64 * period;
        if landing - up > (STALLED_AFTER * usual).max(STALLED_AT_LEAST_VSYNCS * period) {
            return Some(Regime::Stalled);
        }
        if newest.reprojection & MOTION_SMOOTHED != 0 && n >= 2 {
            return Some(Regime::Smoothed);
        }
        Some(if spacings.windows(2).all(|w| w[0] == w[1]) { Regime::Steady } else { Regime::Changing })
    }

    /// The shared reading of VRChat's frame clock for a picture laid now that lands `landing_in` seconds from now ([`Reading`]): which
    /// frame the screen shows there and how (a frame's pose, two frames weighed, or SteamVR carrying the newest frame's motion on),
    /// the pose time that is, when the next frame is due, the lag with its spread, a confidence and the regime. Read only.
    ///
    /// Under motion smoothing the screen shows, on every vsync, the newest frame's motion carried on by the vsyncs since it went up: a
    /// frame that comes on time shows about what that carry already shows (its pose a frame later), so the answer does not rest on
    /// guessing whether the next frame is up. Without smoothing a frame stays on screen until the next: which one is up is foreseen
    /// as before ([`Self::shown`]), and a stalled frame is held.
    pub fn read(&self, now: Instant, landing_in: f32) -> Option<Reading> {
        let landing = self.local(now) + f64::from(landing_in.max(0.0));
        let regime = self.regime_at(landing)?;
        let period = self.vsync_period()?;
        let spread_s = self.anchor_spread()?.2;
        let next_due = self.up_on(self.newest + 1).and_then(|s| self.instant_at(s));
        // Smoothed: the frame certainly up by the vsync landed on (seen, or surely brought by VRChat's cadence), its motion from the
        // frame before carried on by the vsyncs since it went up. Where the next frame may or may not come, the carry stands for both:
        // on time it shows about the carried pose.
        // The frame `up`'s motion from the frame before carried on by the vsyncs since it went up (at most [`MOST_CARRIED`] of their
        // spacing), or the frame as it is on its own vsync.
        // A frame not seen yet goes up no sooner than the vsync after the newest told: every frame up by then has been seen.
        let goes_up = |number: i64| -> Option<f64> { if number > self.newest { Some(self.up_on(number)?.max(self.vsync? + period)) } else { self.up_on(number) } };
        let carried = |up: i64| -> Option<OnScreen> {
            let (went_up, before) = (goes_up(up)?, goes_up(up - 1)?);
            let between = went_up - before;
            let vsync = self.vsync?;
            let by = vsync + ((landing - vsync) / period).round() * period;
            let past = ((by - went_up) / between.max(period / 2.0)).clamp(0.0, MOST_CARRIED) as f32;
            let b = self.instant_of(self.render_of(up)?)?;
            Some(if past < 0.5 / (between / period).max(1.0) as f32 { OnScreen::Frame(b) } else { OnScreen::CarriedOn(self.instant_of(self.render_of(up - 1)?)?, b, 1.0 + past) })
        };
        let smoothed = self.frames.back()?.reprojection & MOTION_SMOOTHED != 0 && self.shown_from.len() >= 2;
        let (on_screen, confidence) = match regime {
            // Smoothed: the frame certainly up by the vsync landed on (seen, or surely brought by VRChat's cadence) carried on. Where
            // the next frame may or may not come, the carry stands for both: on time it shows about the carried pose.
            Regime::Smoothed => {
                let (surely, more) = self.by(self.using(), landing)?;
                let on = carried(self.newest + surely).or_else(|| carried(self.newest))?;
                // The next frame as likely as `more`: the pose time between the carry's and the next frame's, on the carry's line.
                let on = match (on, (more > NO_CHANCE).then(|| carried(self.newest + surely + 1)).flatten()) {
                    (OnScreen::CarriedOn(a, b, w), Some(next)) => {
                        let step = signed(a, b);
                        let carry = f64::from(w - 1.0) * step;
                        let then = signed(b, pose_time(next));
                        let w = 1.0 + ((1.0 - f64::from(more)) * carry + f64::from(more) * then) / step.max(1e-4);
                        OnScreen::CarriedOn(a, b, (w as f32).clamp(1.0, 1.0 + MOST_CARRIED as f32))
                    }
                    (on, _) => on,
                };
                (on, 1.0 - more.min(1.0 - more))
            }
            // Stalled: no frame is foreseen; the newest seen is held (carried at most one spacing under smoothing).
            Regime::Stalled if smoothed => (carried(self.newest)?, 0.0),
            Regime::Stalled => (OnScreen::Frame(self.instant_of(self.render_of(self.newest)?)?), 0.0),
            Regime::Steady | Regime::Changing => {
                let shown = self.shown(now, landing_in)?;
                match shown.next {
                    Some((next, w)) => (OnScreen::Blend(shown.render, next, w), if regime == Regime::Steady { self.scores[self.using() as usize] } else { w.max(1.0 - w) }),
                    None => (OnScreen::Frame(shown.render), if regime == Regime::Steady { self.scores[self.using() as usize] } else { 1.0 }),
                }
            }
        };
        let pose_at = pose_time(on_screen);
        let landing_at = now + Duration::from_secs_f32(landing_in.max(0.0));
        let lag_s = signed(pose_at, landing_at) as f32;
        Some(Reading { on_screen, pose_at, frame: self.newest, next_due, lag_s, spread_s, confidence: confidence.clamp(0.0, 1.0), regime })
    }

    fn instant_at(&self, local: f64) -> Option<Instant> {
        Some(if local >= 0.0 { self.epoch + Duration::from_secs_f64(local) } else { self.epoch.checked_sub(Duration::from_secs_f64(-local))? })
    }

    /// The hands the screen shows for a [`Reading`]: from the samples held per VRChat frame (`hands_for`; a frame gone by is never
    /// sampled again: without its sample the newest frame's hands are taken as they are).
    pub fn hands_read(&mut self, reading: &Reading, sample: &mut dyn FnMut(Instant) -> [Option<Matrix34>; 2]) -> [Option<Matrix34>; 2] {
        let mix = |a: [Option<Matrix34>; 2], b: [Option<Matrix34>; 2], f: &dyn Fn(&Matrix34, &Matrix34) -> Matrix34| -> [Option<Matrix34>; 2] {
            std::array::from_fn(|i| match (a[i], b[i]) {
                (Some(a), Some(b)) => Some(f(&a, &b)),
                (_, b) => b,
            })
        };
        match reading.on_screen {
            OnScreen::Frame(a) => self.hands_for(a, || sample(a)),
            OnScreen::Blend(a, b, w) => {
                let ha = self.hands_for(a, || sample(a));
                let hb = self.hands_for(b, || sample(b));
                mix(ha, hb, &|x, y| blend(x, y, w))
            }
            OnScreen::CarriedOn(a, b, w) => {
                let hb = self.hands_for(b, || sample(b));
                let ha = match self.held_for(a) {
                    Some(ha) => ha,
                    None => {
                        self.missed += 1;
                        self.hands_for(a, || sample(a))
                    }
                };
                mix(ha, hb, &|x, y| extrapolate(x, y, w))
            }
        }
    }

    /// The display's period (seconds), measured from the vsyncs told.
    pub fn vsync_period(&self) -> Option<f64> {
        let mut v: Vec<f64> = self.periods.iter().copied().collect();
        if v.len() < 4 {
            return None;
        }
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 2])
    }

    /// [`Predictor::Phase`]: VRChat's frames taken as up on the first vsync at or after a steady beat `u + j m` (`m` their mean
    /// spacing). Every recent frame bounds the beat's phase (it is up at or after its beat, and less than a vsync after); the next
    /// frame is up by `landing` surely when the latest phase brings it, not when the earliest does not, and in between as likely as
    /// the share of the phase's range that brings it. None where no steady beat fits the frames (frame times at random).
    fn by_phase(&self, landing: f64) -> Option<(i64, f32)> {
        let (lo, hi, m, period) = self.beat()?;
        // The vsync landed on, on the grid of the vsyncs told: a frame is up on it when its beat is at or before it (a beat a hair
        // after a vsync is up on the next one, so no tolerance here, or a steady frame rate gets a chance it does not have).
        let vsync = self.vsync?;
        let by = vsync + ((landing - vsync) / period).round() * period;
        let surely = ((by - hi) / m + 1e-6).floor().max(0.0) as i64;
        let beat = |q: i64| q as f64 * m;
        let next_lo = lo + beat(surely + 1);
        let next_hi = hi + beat(surely + 1);
        let more = if by >= next_hi { 1.0 } else if by < next_lo { 0.0 } else { ((by - next_lo) / (next_hi - next_lo).max(1e-6)) as f32 };
        Some((surely, more))
    }

    /// [`Predictor::Share`].
    fn by_share(&self, landing: f64) -> Option<(i64, f32)> {
        let since = landing - *self.shown_from.back()? + SHOWN_TOLERANCE_S;
        let n = self.frames.len();
        let mut spacings: Vec<f64> = (n.saturating_sub(SPACINGS_SEEN + 1) + 1..n).map(|i| self.shown_from[i] - self.shown_from[i - 1]).filter(|s| *s > 0.004 && *s < 0.1).collect();
        if spacings.is_empty() {
            spacings.push(self.interval()?);
        }
        // Frames ahead by each recent spacing; the least is sure, one more as likely as the share of spacings that bring it.
        let ahead = |s: f64| (since / s).floor().max(0.0) as i64;
        let surely = spacings.iter().map(|s| ahead(*s)).min()?;
        let more = spacings.iter().filter(|s| ahead(**s) > surely).count() as f32 / spacings.len() as f32;
        Some((surely, more))
    }

    /// [`Predictor::Middle`]: F's rule on the same spacings as [`Self::by_share`].
    fn by_middle(&self, landing: f64) -> Option<(i64, f32)> {
        let since = landing - *self.shown_from.back()? + SHOWN_TOLERANCE_S;
        let n = self.frames.len();
        let mut spacings: Vec<f64> = (n.saturating_sub(SPACINGS_SEEN + 1) + 1..n).map(|i| self.shown_from[i] - self.shown_from[i - 1]).filter(|s| *s > 0.004 && *s < 0.1).collect();
        if spacings.is_empty() {
            spacings.push(self.interval()?);
        }
        let ahead = |s: f64| (since / s).floor().max(0.0) as i64;
        let mut last: Vec<f64> = spacings.iter().rev().take(3).copied().collect();
        last.sort_by(f64::total_cmp);
        let surely = ahead(last[last.len() / 2]);
        let more = spacings.iter().filter(|s| ahead(**s) > surely).count() as f32 / spacings.len() as f32;
        Some((surely, more))
    }

    fn shown_number(&self, now: Instant, landing_in: f32) -> Option<i64> {
        let landing = self.local(now) + f64::from(landing_in.max(0.0));
        let since = landing - *self.shown_from.back()?;
        Some(self.newest + ((since + SHOWN_TOLERANCE_S) / self.interval()?).floor().max(0.0) as i64)
    }

    /// The render moment (our clock) of the VRChat frame being drawn now: the one after the frame up on the last vsync. Its hands are
    /// sampled now, near when VRChat sampled them ([`Self::hands_for`]): the same prediction, made at about the same moment, for the
    /// same moment.
    pub fn drawing(&self, now: Instant) -> Option<Instant> {
        self.instant_of(self.render_of(self.shown_number(now, 0.0)? + 1)?)
    }

    /// The render moment of the first VRChat frame that read input after `edge` (a grip's press as SteamVR dated it): the frame
    /// VRChat's grab took the panel in. A frame reads its input at its `WaitGetPoses`; on the twin's clock (linked by the least delay a
    /// record was seen with) that is taken as the frame's own time: it assumes a record shows from the frame's `WaitGetPoses`
    /// on. Unproven: stream A's recorder logs how late each record is first seen. The placing ([`Self::shown`]) does not rest on it.
    pub fn first_frame_after(&self, edge: Instant) -> Option<Instant> {
        let edge_sys = self.system_at(edge)?;
        let interval = self.interval()?;
        let newest = self.frames.back()?.system_s;
        let oldest = self.newest - self.frames.len() as i64 + 1;
        let number = (oldest..=self.newest).find(|n| self.begins(*n).is_some_and(|b| b >= edge_sys)).unwrap_or_else(|| self.newest + ((edge_sys - newest) / interval).ceil().max(0.0) as i64);
        self.instant_of(self.render_of(number)?)
    }

    /// The hands for the frame rendered at `render` (our clock): the ones held for it, or `sample()`'s (SteamVR's pose for that
    /// moment), then held. One sample of the controllers per VRChat frame, whatever the overlay's turns.
    pub fn hands_for(&mut self, render: Instant, sample: impl FnOnce() -> [Option<Matrix34>; 2]) -> [Option<Matrix34>; 2] {
        let at = self.local(render);
        if let Some((_, hands)) = self.held.iter().rev().find(|(t, _)| (t - at).abs() <= HELD_MATCH_S) {
            return *hands;
        }
        let hands = sample();
        self.held.push_back((at, hands));
        while self.held.len() > HELD_KEPT {
            self.held.pop_front();
        }
        hands
    }

    /// SteamVR's motion smoothing ([`MOTION_SMOOTHED`] on the newest record): on the vsyncs between VRChat's frames it shows no
    /// held picture but VRChat's last two frames' motion carried on (it extrapolates their pictures; an overlay is not touched by
    /// it). For the vsync a picture laid now lands on: the frame before the one up, and how far past the frame up its motion is
    /// carried (`1 + the vsyncs since the frame up went up over the vsyncs between the two`); None on a frame's own vsync, without
    /// smoothing, or while VRChat's next frame may come (smoothing throttles VRChat to a steady half or third: it does not).
    pub fn smoothing(&self, now: Instant, landing_in: f32) -> Option<(Instant, f32)> {
        if !self.follow_smoothing || self.frames.back()?.reprojection & MOTION_SMOOTHED == 0 {
            return None;
        }
        let landing = self.local(now) + f64::from(landing_in.max(0.0));
        let (surely, more) = self.by(self.using(), landing)?;
        if more > 0.0 {
            return None;
        }
        let up = self.newest + surely;
        let (went_up, before) = (self.up_on(up)?, self.up_on(up - 1)?);
        let between = went_up - before;
        let vsync = self.vsync?;
        let period = self.vsync_period()?;
        let by = vsync + ((landing - vsync) / period).round() * period;
        let past = by - went_up;
        if past < period / 2.0 || between < period / 2.0 {
            return None;
        }
        Some((self.instant_of(self.render_of(up - 1)?)?, 1.0 + (past / between).min(1.0) as f32))
    }

    /// The hands held for the frame rendered at `render`, never a new sample (a frame gone by cannot be sampled again).
    pub fn held_for(&self, render: Instant) -> Option<[Option<Matrix34>; 2]> {
        let at = self.local(render);
        self.held.iter().rev().find(|(t, _)| (t - at).abs() <= HELD_MATCH_S).map(|(_, hands)| *hands)
    }

    /// The render moment (our clock) of the VRChat frame that sent something received at `received` (batch 1227 D: its camera's pose over
    /// OSC): the newest frame begun before it came. VRChat sends its camera's pose from the frame whose hands placed the panel, after that
    /// frame's `WaitGetPoses`; the pose is the panel as the poses of that frame had it, so it is exact for that frame's render moment.
    pub fn sent_by_frame(&self, received: Instant) -> Option<Instant> {
        let at = self.system_at(received)? - SENT_AFTER_BEGIN_S;
        let oldest = self.newest - self.frames.len() as i64 + 1;
        let interval = self.interval()?;
        let newest = self.frames.back()?.system_s;
        // A frame not recorded yet (the pose came before its record was read): on VRChat's cadence past the newest.
        let ahead = ((at - newest) / interval).floor().max(0.0) as i64;
        let number = (oldest..=self.newest + ahead.min(4)).rev().find(|n| self.begins(*n).is_some_and(|b| b <= at))?;
        self.instant_of(self.render_of(number)?)
    }

    /// The render moment's lead as the fit learns it from the frames' heads, given (a test that feeds no heads).
    #[cfg(test)]
    pub(crate) fn given_lead(&mut self, lead_s: f32) {
        for _ in 0..LEADS_NEEDED {
            self.leads[0].push_back(lead_s);
        }
    }

    /// Forget the held samples (a take, a let-go, the camera closed).
    pub fn release(&mut self) {
        self.held.clear();
    }
}

/// `frame` (the camera's panel carried by `hand_now`, as our turn's prediction has the hand) put in the hand as VRChat's frame has it,
/// `hand_twin`: what was done to the panel in the hand's frame (its grip, any correction) is kept.
pub fn retimed(frame: &Matrix34, hand_now: &Matrix34, hand_twin: &Matrix34) -> Matrix34 {
    then(hand_twin, &then(&undone(hand_now), frame))
}

/// How the held camera's tools are told to SteamVR (`ORBITERS_CAMERA_CARRY`, for comparing in a headset, or in a sandbox turn the
/// first word of `camera-carry.txt` in its logs folder, `ORBITERS_SANDBOX_LOGS`: the sandbox starts the app with its own
/// environment; the default is [`Carry::Device`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    /// As before batch 1227: in the room, at our turn's prediction.
    Turn,
    /// In the room, at VRChat's frame's hands, held for the frame (fewest calls; frozen while our loop stalls).
    Frame,
    /// Relative to the holding controller, offset by what separates VRChat's frame's hand from the hand at the display: SteamVR keeps
    /// them on the controller at every vsync, also while our loop stalls.
    Device,
}

impl Carry {
    pub fn chosen() -> Self {
        static CHOSEN: std::sync::OnceLock<Carry> = std::sync::OnceLock::new();
        *CHOSEN.get_or_init(|| {
            let sandboxed = || std::env::var_os("ORBITERS_SANDBOX_LOGS").and_then(|logs| std::fs::read_to_string(std::path::Path::new(&logs).join("camera-carry.txt")).ok());
            Self::named(std::env::var("ORBITERS_CAMERA_CARRY").ok().or_else(sandboxed).as_deref())
        })
    }

    fn named(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some("turn") => Carry::Turn,
            Some("frame") => Carry::Frame,
            _ => Carry::Device,
        }
    }
}

/// The path that placed the held camera's tools this turn, for `vr-test.log` (`held twin:` lines) and stream A's recorder
/// (`CodePath` there: "device carry" is [`HeldPath::Device`] and [`HeldPath::Frame`]; "pinned/pending" is gone with the pin).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeldPath {
    /// Not held: the panel lies, the tools are in the room.
    Lying,
    /// Held, VRChat's clock not learnt yet: our turn's prediction (as before).
    TurnPrediction,
    /// Held, at VRChat's frame's hands, in the room.
    Frame,
    /// Held, at VRChat's frame's hands, carried by the controller.
    Device,
}

/// A device's pose as one of our polls had it: predicted for the moment the poll asked for, with SteamVR's velocities there (world
/// axes; none from the sandbox's driver).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sampled {
    pub pose: Matrix34,
    pub velocity: [f32; 3],
    pub angular: [f32; 3],
}

impl Sampled {
    pub fn of(p: &orbiters_openvr::Pose) -> Option<Self> {
        p.pose_is_valid.then_some(Self { pose: p.device_to_absolute, velocity: p.velocity, angular: p.angular_velocity })
    }

    /// The pose carried `dt` seconds on at its velocities (SteamVR's own way of predicting: a constant speed and turn).
    pub fn carried(&self, dt: f32) -> Matrix34 {
        let [wx, wy, wz] = self.angular;
        let angle = (wx * wx + wy * wy + wz * wz).sqrt() * dt;
        let mut m = self.pose.m;
        if angle.abs() > 1e-7 {
            let l = (wx * wx + wy * wy + wz * wz).sqrt();
            let (x, y, z) = (wx / l, wy / l, wz / l);
            let (s, c) = angle.sin_cos();
            let t = 1.0 - c;
            let r = [[t * x * x + c, t * x * y - s * z, t * x * z + s * y], [t * x * y + s * z, t * y * y + c, t * y * z - s * x], [t * x * z - s * y, t * y * z + s * x, t * z * z + c]];
            for col in 0..3 {
                let v = [m[0][col], m[1][col], m[2][col]];
                for (row, r) in r.iter().enumerate() {
                    m[row][col] = r[0] * v[0] + r[1] * v[1] + r[2] * v[2];
                }
            }
        }
        for (i, row) in m.iter_mut().enumerate() {
            row[3] += self.velocity[i] * dt;
        }
        Matrix34 { m }
    }
}

/// How long [`PoseRing`] keeps our polls: VRChat's frame at 17 fps (59 ms) shown up to two of its spacings late, with room.
pub const RING_KEPT: Duration = Duration::from_millis(250);
/// A read this much before the oldest poll kept is still taken from it (a poll's own lateness).
const RING_SLACK: Duration = Duration::from_millis(6);

/// Our own polls of the hands and the head (batch 1227 frame-clock2), [`RING_KEPT`] of them: what SteamVR predicted at each poll and
/// for when, so that the prediction VRChat got at its `WaitGetPoses` for its render moment is redone from the polls around that
/// read without asking SteamVR again (no call: the turn's own poll is kept). Index 0 and 1: the left and right hand, 2: the head.
#[derive(Clone, Debug, Default)]
pub struct PoseRing {
    polls: VecDeque<(Instant, Instant, [Option<Sampled>; 3])>,
}

impl PoseRing {
    /// One poll at `polled`, predicted for `for_at`.
    pub fn push(&mut self, polled: Instant, for_at: Instant, poses: [Option<Sampled>; 3]) {
        if self.polls.back().is_some_and(|(p, _, _)| *p > polled) {
            self.polls.clear();
        }
        self.polls.push_back((polled, for_at, poses));
        while self.polls.front().is_some_and(|(p, _, _)| polled.saturating_duration_since(*p) > RING_KEPT) {
            self.polls.pop_front();
        }
    }

    /// How far back the polls kept reach from the newest.
    pub fn reach(&self) -> Duration {
        match (self.polls.front(), self.polls.back()) {
            (Some(a), Some(b)) => b.0.saturating_duration_since(a.0),
            _ => Duration::ZERO,
        }
    }

    pub fn clear(&mut self) {
        self.polls.clear();
    }

    /// SteamVR's prediction made at `read` for `target`, as our polls about `read` had it: each poll's pose carried from the moment
    /// it was predicted for to `target` at its velocities, the two polls around `read` weighed by nearness. A read after the newest
    /// poll takes the newest (a frame not read yet: VRChat will get about that). None for a read older than the polls kept.
    pub fn at(&self, read: Instant, target: Instant) -> Option<[Option<Matrix34>; 3]> {
        let carried = |(_, for_at, poses): &(Instant, Instant, [Option<Sampled>; 3])| -> [Option<Matrix34>; 3] {
            let dt = signed(*for_at, target) as f32;
            poses.map(|p| p.map(|p| p.carried(dt)))
        };
        let newest = self.polls.back()?;
        if read >= newest.0 {
            return Some(carried(newest));
        }
        let oldest = self.polls.front()?;
        if read <= oldest.0 {
            return (oldest.0.saturating_duration_since(read) <= RING_SLACK).then(|| carried(oldest));
        }
        let i = self.polls.iter().rposition(|(p, _, _)| *p <= read)?;
        let (a, b) = (&self.polls[i], &self.polls[i + 1]);
        let w = (signed(a.0, read) / signed(a.0, b.0).max(1e-6)) as f32;
        let (ca, cb) = (carried(a), carried(b));
        Some(std::array::from_fn(|k| match (ca[k], cb[k]) {
            (Some(x), Some(y)) => Some(blend(&x, &y, w)),
            (x, y) => y.or(x),
        }))
    }
}

/// How long the held camera's tools take to go over from our turn's prediction to VRChat's frame's hands and back (batch 1227
/// frame-clock2: never a jump when the clock is learnt or lost).
pub const EASE_S: f32 = 0.15;

/// The way over between today's placing (the hand as our turn predicts it) and VRChat's frame's hands: the correction in the hand's
/// own frame (`hand_now⁻¹ · hand_then`) weighed from none to whole over [`EASE_S`], and back to none, from the last one known, when
/// the clock has no reading.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ease {
    pub weight: f32,
    last: Option<Matrix34>,
}

pub const IDENTITY: Matrix34 = Matrix34 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]] };

impl Ease {
    /// One turn `dt` seconds after the last, with this turn's correction when the clock gives one: the correction to apply, or
    /// None (today's placing).
    pub fn step(&mut self, correction: Option<Matrix34>, dt: f32) -> Option<Matrix34> {
        let step = (dt.max(0.0) / EASE_S).min(1.0);
        if let Some(c) = correction {
            self.last = Some(c);
            self.weight = (self.weight + step).min(1.0);
        } else {
            self.weight = (self.weight - step).max(0.0);
        }
        if self.weight <= 0.0 {
            self.last = None;
            return None;
        }
        // Eased in and out (smoothstep): no corner where the way over starts or ends.
        let w = self.weight * self.weight * (3.0 - 2.0 * self.weight);
        self.last.map(|c| blend(&IDENTITY, &c, w))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// The correction VRChat's frame's hand makes to our turn's hand, in the hand's own frame: `hand_now⁻¹ · hand_then`.
pub fn correction(hand_now: &Matrix34, hand_then: &Matrix34) -> Matrix34 {
    then(&undone(hand_now), hand_then)
}

/// `frame` (carried by `hand_now`) with a [`correction`] applied in the hand: `hand_now · c · hand_now⁻¹ · frame`.
pub fn corrected(frame: &Matrix34, hand_now: &Matrix34, c: &Matrix34) -> Matrix34 {
    retimed(frame, hand_now, &then(hand_now, c))
}

#[cfg(test)]
#[path = "held_twin_tests.rs"]
mod tests;
