//! VRChat's frame clock: one per process, for every tool that must move with VRChat's picture (batch 1227: the held camera's
//! tools, stream B; translations, stream F; the hand player can read it too).
//!
//! From the compositor's records (`GetFrameTimings`, the newest each overlay turn) it keeps which of VRChat's frames is shown
//! from which vsync (observed: the vsync each was first seen after), how long its frames take (their spacings, never a set
//! rate), the moment each frame's poses were predicted for (its render moment, learnt on the head: [`FrameTwin::learn`]) and when
//! each read its input (`WaitGetPoses`: [`FrameTwin::inputs`]). Which frame is up on a coming vsync is one answer for all
//! ([`FrameTwin::shown`], [`FrameTwin::inputs`]): the least number of frames VRChat's recent spacings bring, and the next with
//! the share of them that bring it.
//!
//! Stream B's notes on the render moment (the first version of this, `orbit::vr::held_twin`):
//!
//! VRChat draws the camera panel it carries at the controller pose of ITS frame: the pose SteamVR predicted, at that frame's
//! `WaitGetPoses`, for when the frame lights the displays. That picture then stays up for the whole of VRChat's frame (two vsyncs
//! at 36 fps on a 72 Hz headset).
//!
//! What is assumed and not proven here (see the batch notes): that VRChat's controllers are drawn at the head's moment (no late
//! update of the hands), that a frame's record is first seen on the vsync it is first shown on, that a frame reads its input
//! (sticks included) at its `WaitGetPoses`, `m_flWaitGetPosesCalledMs` after the start of the vsync the frame before it was first
//! shown on, and that Virtual Desktop's repeated present shows VRChat's frame without moving the hands in it.

use crate::overlay::orbit::camera_reckon::{then, undone};
pub use orbiters_translate::vrchat_frames::{Inputs, MOST_AGE_S};
use orbiters_openvr::Matrix34;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How many render moments the lead is the median of: about a second of turning at 36 fps, learnt at most every [`LEARN_EVERY`].
pub(crate) const LEADS_KEPT: usize = 24;
/// Render moments needed before the twin is used: one stray fit does not move the tools.
pub const LEADS_NEEDED: usize = 5;
/// At most one head fit this often (each asks SteamVR's history about 45 times, 4 us an ask).
pub const LEARN_EVERY: Duration = Duration::from_millis(60);
/// Where a frame's render moment is looked for, on our clock, about the vsync it was first seen after: from a frame's interval (and
/// this) before it, to this after it. A frame's poses are predicted for its display, which it is seen at, or for one of the vsyncs
/// it takes to draw before it. Looked for on our clock, not SteamVR's as the twin links it: that link runs behind by the least delay
/// a record is seen with, a whole frame for a compositor that records a frame once shown.
pub(crate) const WINDOW_BEFORE_S: f64 = 0.01;
pub(crate) const WINDOW_AFTER_S: f64 = 0.03;
/// A frame is fitted once its whole window is in the past by this much (SteamVR keeps about 100 ms of history).
pub(crate) const FIT_AFTER_S: f64 = 0.005;
/// The head must turn this fast (rad/s) or move this fast (m/s) around the moment for the moment to be told from its neighbours.
pub(crate) const DISCRIMINATES_RAD_S: f32 = 0.25;
pub(crate) const DISCRIMINATES_M_S: f32 = 0.15;
/// How far the best fit may still be from the compositor's head pose (radians, metres): a fit worse than this is another pose.
pub(crate) const FIT_AT_MOST_RAD: f32 = 0.009;
pub(crate) const FIT_AT_MOST_M: f32 = 0.004;
/// A lever, to weigh a position difference as an angle seen from the eyes (metres).
pub(crate) const LEVER_M: f32 = 0.25;
/// A frame due this little after a vsync is taken as shown on it (rounding of the clocks, a vsync read a little late).
pub(crate) const SHOWN_TOLERANCE_S: f64 = 0.002;
/// Frames kept, for the interval and for the frames just shown.
pub(crate) const FRAMES_KEPT: usize = 16;
/// How long the link between SteamVR's clock and ours is the least delay over (seconds of frames).
pub(crate) const LINKS_KEPT: usize = 240;

/// One compositor frame as `GetFrameTimings` gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameSeen {
    pub index: u32,
    /// `m_flSystemTimeInSeconds`: SteamVR's clock.
    pub system_s: f64,
    pub presents: u32,
    /// `m_flWaitGetPosesCalledMs`, from the frame's system time.
    pub wait_get_poses_ms: f32,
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
    pub(crate) epoch: Instant,
    /// Ours minus SteamVR's, per record seen: the least is the link (a record is never seen before its system time).
    pub(crate) links: VecDeque<f64>,
    /// VRChat's frames, one per frame whatever the records: a record repeating the newest frame (more presents, the same head)
    /// is the same frame shown again.
    pub(crate) frames: VecDeque<FrameSeen>,
    /// For each of `frames`, the vsync it was first seen after (our clock, seconds from `epoch`): it is shown from then. Observed,
    /// whatever the compositor's records mean and whatever the moment its poses were predicted for.
    pub(crate) shown_from: VecDeque<f64>,
    /// The number of the newest frame in `frames` (counted by the twin from the first frame seen).
    pub(crate) newest: i64,
    /// Frames whose head pose waits to be fitted, with when each was first seen (our clock).
    pub(crate) pending: VecDeque<(FrameSeen, f64)>,
    /// Render moments found, from the frame's own system time and from the next frame's ([`Anchor`]).
    pub(crate) leads: [VecDeque<f32>; 2],
    pub(crate) learnt_at: Option<Instant>,
    /// Hands sampled for a render moment (SteamVR's clock), newest last: one sample per VRChat frame, taken as the frame begins
    /// (when VRChat read its own) and held for every vsync it is shown on.
    pub(crate) held: VecDeque<(f64, [Option<Matrix34>; 2])>,
    /// Fits made and kept since the start, for the log.
    pub fits: (u32, u32),
    /// The compositor's records seen (its frame index, SteamVR's time): the display's period from them (an index is a vsync).
    pub(crate) records: VecDeque<(u32, f64)>,
    /// The last vsync told to [`Self::observe`] (our clock), and the spacings between the vsyncs told: the display's period, measured.
    pub(crate) vsync: Option<f64>,
    pub(crate) periods: VecDeque<f64>,
    /// How the twin says whether VRChat's next frame is up on a vsync: forced ([`Predictor`]), or None: the one that said it right
    /// more often lately (both foresee every vsync and are scored when it comes).
    pub predictor: Option<Predictor>,
    /// The next vsync (our clock) and the newest frame each predictor said would be up on it; how often each was right lately.
    pub(crate) foreseen: Option<(f64, [Option<i64>; 3])>,
    pub scores: [f32; 3],
    /// Whether the tools follow SteamVR's motion smoothing ([`Self::smoothing`]); off only to compare in the tests.
    pub follow_smoothing: bool,
}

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
pub(crate) const SCORE_WEIGHT: f32 = 0.05;
/// A chance of VRChat's next frame under this is none ([`FrameTwin::shown`]).
pub(crate) const NO_CHANCE: f32 = 0.01;
/// Spacings of vsyncs kept for the display's period.
pub(crate) const PERIODS_KEPT: usize = 32;

impl Default for FrameTwin {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

/// Seconds between two instants, signed.
pub(crate) fn signed(from: Instant, to: Instant) -> f64 {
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

/// How many of VRChat's newest frame spacings say whether its next frame is up by a vsync: a change of its frame rate is followed
/// within that many frames.
pub(crate) const SPACINGS_SEEN: usize = 6;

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

/// A sample held for a render moment serves a frame whose moment is this close.
pub(crate) const HELD_MATCH_S: f64 = 0.002;
/// Samples held: the frame shown, the one being drawn, and a few more for frames whose moment moved when their record came.
pub(crate) const HELD_KEPT: usize = 6;
/// The frame interval is the median of this many of the newest spacings: a change of VRChat's frame rate is followed within
/// two frames.
pub(crate) const SPACINGS_KEPT: usize = 3;

impl FrameTwin {
    pub fn new(epoch: Instant) -> Self {
        Self { epoch, links: VecDeque::new(), frames: VecDeque::new(), shown_from: VecDeque::new(), newest: -1, pending: VecDeque::new(), leads: [VecDeque::new(), VecDeque::new()], learnt_at: None, held: VecDeque::new(), fits: (0, 0), vsync: None, periods: VecDeque::new(), predictor: None, foreseen: None, scores: [0.5; 3], follow_smoothing: true, records: VecDeque::new() }
    }

    pub(crate) fn local(&self, at: Instant) -> f64 {
        signed(self.epoch, at)
    }

    /// Ours minus SteamVR's clock, when known.
    pub(crate) fn link(&self) -> Option<f64> {
        self.links.iter().copied().reduce(f64::min)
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
    pub(crate) fn foresee(&mut self) {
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
    /// The predictor used: forced, or the one right more often lately (the share unless another is clearly better).
    pub fn using(&self) -> Predictor {
        self.predictor.unwrap_or_else(|| {
            let best = if self.scores[2] > self.scores[1] { Predictor::Middle } else { Predictor::Phase };
            let score = self.scores[1].max(self.scores[2]);
            if score > self.scores[0] + 0.02 { best } else { Predictor::Share }
        })
    }

    pub(crate) fn by(&self, predictor: Predictor, landing: f64) -> Option<(i64, f32)> {
        match predictor {
            Predictor::Phase => self.by_phase(landing).or_else(|| self.by_share(landing)),
            Predictor::Share => self.by_share(landing),
            Predictor::Middle => self.by_middle(landing),
        }
    }

    pub(crate) fn record(&mut self, now: Instant, vsync: Instant, frame: FrameSeen) {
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
            let predictor = self.predictor;
            *self = Self { predictor, ..Self::new(self.epoch) };
        }
        self.records.push_back((frame.index, frame.system_s));
        while self.records.len() > FRAMES_KEPT {
            self.records.pop_front();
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
        let usable = |a: Anchor| (self.leads[a as usize].len() >= LEADS_NEEDED).then(|| (a, median(&self.leads[a as usize]), spread(&self.leads[a as usize])));
        match (usable(Anchor::Own), usable(Anchor::Next)) {
            (Some((_, Some(own), Some(so))), Some((_, Some(next), Some(sn)))) => Some(if sn + 0.0005 < so { (Anchor::Next, next) } else { (Anchor::Own, own) }),
            (Some((a, Some(l), _)), _) | (None, Some((a, Some(l), _))) => Some((a, l)),
            _ => None,
        }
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
    pub(crate) fn begins_from_up(&self) -> Option<(i64, f64)> {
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
    pub(crate) fn up_on(&self, number: i64) -> Option<f64> {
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
    pub(crate) fn beat(&self) -> Option<(f64, f64, f64, f64)> {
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

    /// The display's period (seconds), measured from the vsyncs told; else (turns further apart than a vsync, Optimized mode's 30
    /// a second) from the compositor's records ([`Self::period`]).
    pub fn vsync_period(&self) -> Option<f64> {
        let mut v: Vec<f64> = self.periods.iter().copied().collect();
        if v.len() < 4 {
            return self.period();
        }
        v.sort_by(f64::total_cmp);
        Some(v[v.len() / 2])
    }

    /// [`Predictor::Phase`]: VRChat's frames taken as up on the first vsync at or after a steady beat `u + j m` (`m` their mean
    /// spacing). Every recent frame bounds the beat's phase (it is up at or after its beat, and less than a vsync after); the next
    /// frame is up by `landing` surely when the latest phase brings it, not when the earliest does not, and in between as likely as
    /// the share of the phase's range that brings it. None where no steady beat fits the frames (frame times at random).
    pub(crate) fn by_phase(&self, landing: f64) -> Option<(i64, f32)> {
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
    pub(crate) fn by_share(&self, landing: f64) -> Option<(i64, f32)> {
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

    /// [`Predictor::Middle`]: F's rule on the same spacings as [`Self::by_share`]. In the FPS tool's 39,731 logged frames
    /// (2026-12-08 to 17) the middle of the last three guessed the frame up wrong 2.7 % of the time, the least of the last six 3.4 %.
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

    /// The display's period (seconds), from the compositor's records seen: the median of their time over their vsyncs.
    fn period(&self) -> Option<f64> {
        let mut steps: Vec<f64> = self
            .records
            .iter()
            .zip(self.records.iter().skip(1))
            .filter_map(|(a, b)| {
                let vsyncs = b.0.wrapping_sub(a.0);
                (vsyncs > 0 && vsyncs < 32).then(|| (b.1 - a.1) / f64::from(vsyncs))
            })
            .filter(|p| *p > 0.004 && *p < 0.05)
            .collect();
        if steps.is_empty() {
            return None;
        }
        steps.sort_by(f64::total_cmp);
        Some(steps[steps.len() / 2])
    }

    /// When frame `number` read its input (our clock, seconds from the epoch): its `WaitGetPoses`, that long after the vsync the
    /// frame before it was first shown on (VRChat begins a frame as the one before goes up). A frame not seen yet is taken to
    /// read with the newest one's offset, at the vsync the one before it is expected to go up on.
    fn input_of(&self, number: i64) -> Option<f64> {
        let period = self.vsync_period()?;
        let newest = self.frames.back()?;
        let wgp = |f: &FrameSeen| f64::from(f.wait_get_poses_ms.max(0.0)).min(period * 1000.0) / 1000.0;
        let before = number - 1;
        if before <= self.newest {
            let back = usize::try_from(self.newest - before).ok()?;
            let i = self.frames.len().checked_sub(back + 1)?;
            // A frame not seen yet read when its frames lately read (the middle of the last five): one frame's moment wanders by
            // up to a vsync (the sandbox's VRChat, round 4: from 13 ms before its frame's time to 25 after, in two bunches).
            return Some(self.shown_from[i] + self.frames.get(i + 1).map_or_else(|| self.usual_read(period), wgp));
        }
        // Past the newest frame: VRChat's newest cadence.
        let step = self.spacings().into_iter().fold(None, |m: Option<f64>, s| Some(m.map_or(s, |m| m.min(s)))).or_else(|| self.interval())?;
        let _ = newest;
        Some(*self.shown_from.back()? + (before - self.newest) as f64 * step + self.usual_read(period))
    }

    /// When VRChat's frames lately read their inputs, after the vsync each began on (seconds): the middle of the last five.
    fn usual_read(&self, period: f64) -> f64 {
        let mut last: Vec<f64> = self.frames.iter().rev().take(5).map(|f| f64::from(f.wait_get_poses_ms.max(0.0)).min(period * 1000.0) / 1000.0).collect();
        last.sort_by(f64::total_cmp);
        last.get(last.len() / 2).copied().unwrap_or(0.0)
    }

    /// The frame up on the vsync `landing_in` seconds from `now`, and how likely the one after it is up instead (0 to 1), for the
    /// translations: [`Predictor::Middle`] on the same frames the held tools read.
    fn up_at(&self, now: Instant, landing_in: f32) -> Option<(i64, f64)> {
        let landing = self.local(now) + f64::from(landing_in.max(0.0));
        // Translations take the middle spacing whatever the held tools use: it guessed the frame up best on the FPS tool's
        // 39,731 logged frames (2.7 % wrong; the least spacing 3.4 %), and in the translations' simulation (58 of 63 regimes on
        // the line; with the held tools' choice, which starts at the least spacing, 53: a heavy world's frames). The held tools'
        // simulation of random frame times favours the least spacing: which is right in a headset the scores will say.
        let (surely, more) = self.by(Predictor::Middle, landing)?;
        let more = if more < NO_CHANCE { 0.0 } else { more };
        Some((self.newest + surely, f64::from(more)))
    }

    /// When frame `number` went up or goes up (our clock): seen, or on VRChat's recent frame time past the newest.
    fn first_shown(&self, number: i64) -> Option<f64> {
        if number <= self.newest {
            let back = usize::try_from(self.newest - number).ok()?;
            return self.shown_from.len().checked_sub(back + 1).map(|i| self.shown_from[i]);
        }
        let mut last: Vec<f64> = self.spacings().into_iter().rev().take(3).collect();
        last.sort_by(f64::total_cmp);
        let step = last.get(last.len() / 2).copied().or_else(|| self.interval())?;
        Some(*self.shown_from.back()? + (number - self.newest) as f64 * step)
    }

    /// The newest spacings of the vsyncs VRChat's frames were first shown on (seconds).
    fn spacings(&self) -> Vec<f64> {
        let n = self.frames.len();
        (n.saturating_sub(SPACINGS_SEEN + 1) + 1..n).map(|i| self.shown_from[i] - self.shown_from[i - 1]).filter(|s| *s > 0.004 && *s < 0.1).collect()
    }

    /// How old VRChat's inputs are (seconds before `now`) in the picture up on the vsync something told now lands on, `landing_in`
    /// seconds from now, and in the frame VRChat makes now ([`Inputs`]): what translations hold the sticks' motion back by. The
    /// picture is [`Self::shown`]'s (the same frames, the same guess of the next): when VRChat's recent frames would and would not
    /// bring the next one by then, the moment is between the two by the share that would. Needs no render moment learnt.
    pub fn inputs(&self, now: Instant, landing_in: f32) -> Option<Inputs> {
        let at = self.local(now);
        let (number, more) = self.up_at(now, landing_in)?;
        let smoothed = self.frames.back().is_some_and(|f| f.reprojection & MOTION_SMOOTHED != 0);
        let mut cut = self.input_of(number)?;
        if smoothed {
            // SteamVR's motion smoothing draws the vsyncs between VRChat's frames by carrying the newest one on along its motion:
            // the world shown moves on by the time since that frame went up (91.5 % of the 39,731 frames the FPS tool logged,
            // 2026-12-08 to 17, were smoothed). No guess of the next frame: smoothing makes it the same picture either way.
            cut += (landing_at(self, now, landing_in) - self.first_shown(number)?).max(0.0);
        } else if more > 0.0 {
            cut += more * (self.input_of(number + 1)? - cut);
        }
        // The frame VRChat makes now: the one after the newest shown. Its input may be a moment ahead (at full rate VRChat reads a
        // millisecond or two after the vsync, our turn often just before): it is dated then, not now, so the sticks' motion is
        // counted on VRChat's own frame times. (Dated now, each frame's turn took our turn's jitter: 3 mrad at 200 deg/s, 90 Hz.)
        let drawing = self.input_of(self.newest + 1)?;
        let age = |t: f64| ((at - t).max(0.0) as f32).min(MOST_AGE_S);
        let shown_next = age(cut);
        let period = self.vsync_period()?;
        let newest = if !smoothed {
            ((at - drawing).max(-period) as f32).min(MOST_AGE_S)
        } else if drawing <= at {
            age(drawing)
        } else {
            // Smoothed, the world shown is carried on from the newest frame's motion (its own step): a frame not read yet has none.
            age(self.input_of(self.newest)?)
        };
        Some(Inputs { shown_next, newest, smoothed })
    }

    /// The newest of VRChat's frames seen.
    pub fn newest_frame(&self) -> Option<FrameSeen> {
        self.frames.back().copied()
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

    /// Forget the held samples (a take, a let-go, the camera closed).
    pub fn release(&mut self) {
        self.held.clear();
    }
}

/// The vsync `landing_in` seconds from `now`, on the clock's own time.
fn landing_at(clock: &FrameTwin, now: Instant, landing_in: f32) -> f64 {
    clock.local(now) + f64::from(landing_in.max(0.0))
}

/// The process's clock: the overlay loop's tools all read the same one (it runs on the overlay's thread; a lock costs nothing there).
static CLOCK: std::sync::Mutex<Option<(FrameTwin, Option<Instant>)>> = std::sync::Mutex::new(None);

/// `f` with the process's clock. Not to be called from inside `f`.
pub fn with<R>(f: impl FnOnce(&mut FrameTwin) -> R) -> R {
    let mut guard = CLOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (twin, _) = guard.get_or_insert_with(|| (FrameTwin::default(), None));
    f(twin)
}

/// The newest compositor record into the process's clock, once a turn whoever asks first (one `GetFrameTimings` of one record and
/// one `GetTimeSinceLastVsync`). Read at `polled`.
pub fn observe(steamvr: &orbiters_openvr::Client, polled: Instant) {
    {
        let mut guard = CLOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (_, last) = guard.get_or_insert_with(|| (FrameTwin::default(), None));
        if last.is_some_and(|t| polled.saturating_duration_since(t) < Duration::from_millis(2)) {
            return;
        }
        *last = Some(polled);
    }
    let Ok(compositor) = steamvr.compositor() else { return };
    let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
    if compositor.frame_timings(&mut timings) != 1 {
        return;
    }
    let Some(seen) = FrameSeen::from_timing(&timings[0]) else { return };
    // The vsync before the read: the frame recorded is shown from it at the latest.
    let vsync = steamvr.time_since_vsync().filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| polled.checked_sub(Duration::from_secs_f32(s))).unwrap_or(polled);
    with(|twin| twin.observe(polled, vsync, seen));
}

/// When the next vsync is, from now (seconds), by SteamVR's time since the last one and the clock's period.
pub fn to_next_vsync(steamvr: &orbiters_openvr::Client) -> Option<f32> {
    let since = steamvr.time_since_vsync().filter(|s| s.is_finite() && *s >= 0.0)?;
    let period = with(|t| t.vsync_period())? as f32;
    Some((period - since % period).max(0.0))
}

#[cfg(test)]
#[path = "vrchat_frame_turns.rs"]
mod turns;
