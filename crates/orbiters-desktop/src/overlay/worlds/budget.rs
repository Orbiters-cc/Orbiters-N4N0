//! How finely, and how often, a 3D picture is drawn beside a game (batch 1229 budget; PLAN E8 and E9).
//!
//! **What ships ([`Budget::shipped`], batch 1233): the chosen quality's own density, always, whatever the game leaves of the GPU and however
//! the head turns.** Only the rate follows the headroom, and never below the quality's own. The two ways to lower the density described next
//! shipped in 0.3.17-nightly.20 to .33: beside a game that is always GPU-bound they held the picture around the person at 54 % of Balanced
//! with a still head, about half its sharpness, which the owner refused in the headset; and the game had gained no frame from it that could
//! be measured (stand-in at 20, 30 and 38 fps). They stay for the benches (`--budget on`), to compare with.
//!
//! A batch (view.rs) draws one wide view per eye. What it costs the GPU follows the wide views' density (pixels per unit of tangent) for
//! about 40 % of it around the person, and not at all for a picture standing small. Two things here move that density, below the quality
//! the person chose and never above it, both in small steps a batch so that the picture never changes size, only its finest detail:
//!
//! - **The budget** (E8). The GPU time of a batch around the person is held at a budget taken from what the session leaves free: the game's
//!   and the compositor's GPU time against their frame times, as SteamVR reports them ([`Headroom`]): a batch takes at most half of what each
//!   headset frame leaves free. A GPU the game leaves idle needs no saving (and lowers its clocks between batches, which doubles what each one
//!   measures: no fixed share of the frame is asked, as it would soften the picture exactly then). Over budget, density goes down 3 % a batch; under it, up
//!   again only inside head motion (3 % a batch) or, slower than the eye notices, 1 % a batch. A dead band of 5 % keeps it from hunting.
//! - **Head motion** (E9). Fast turns lower the density: from 60 deg/s down to 70 % at 150, 50 % past it, by the same 3 % steps; it rises
//!   again inside the motion, or once the head has turned slower than 40 deg/s for 250 ms, by the slow 1 % steps.
//!
//! Its floor is 40 % of the chosen quality's density. Below the chosen density the resample pass lifts the edges by as much as the density
//! took off them ([`Budget::sharpen`]), so that less detail does not read as a softer picture.
//!
//! The batch rate follows the same headroom: as many batches as 30 % of the free GPU time pays for, up to half the headset's refresh
//! (at most 1.5 × the quality's own rate). It never goes below the quality's own rate (what the version before gave) nor below the
//! rate at which the wide views' margin still covers a [`TURN_COVERED`] turn: beside a game that leaves the GPU nothing, or falls behind
//! on it, the density steps back, not the rate. Batch 1229 round 2: 10 a second beside a GPU-bound game gave that game nothing
//! measurable (16.3 -> 16.4 fps) and showed older faces at the view's edge in turns over ~60 deg/s.

use orbiters_openvr::compositor::FrameTiming;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The lowest density, against the chosen quality's, unless [`Budget::preset`] said what that is: then 40 % of an Index-like eye's own
/// density ([`FLOOR_PER_TAN`]), the floor the bench's curve was read with (batch 1229 `decision-3x.md`): below it a batch saves almost nothing.
pub const FLOOR: f32 = 0.4;
/// 40 % of 548 pixels per unit of tangent, an Index-like eye's at its centre.
pub const FLOOR_PER_TAN: f32 = 220.0;
/// Density steps a batch: down, up inside head motion, up otherwise.
const STEP_DOWN: f32 = 0.03;
const STEP_UP_MOVING: f32 = 0.03;
const STEP_UP_SLOW: f32 = 0.01;
/// While a picture appears (view::REVEAL: it grows from its start view outward and fades in), the budget's steps may be this large: it settles
/// then, under cover of the picture appearing, rather than in small steps once it shows.
const STEP_APPEARING: f32 = 0.15;
/// The budget's dead band: within ±5 % of it nothing moves.
const DEAD_BAND: f64 = 0.05;
/// A batch at most this share of what each headset frame leaves free.
const FREE_SHARE: f64 = 0.5;
/// Batches whose GPU time the cost is read from (see [`Budget::cost`]).
const RECENT: usize = 8;
/// The lowest budget a batch is held at (ms): below it the floor holds whatever the batch costs.
const MIN_BUDGET_MS: f64 = 0.5;
/// Head speeds (degrees a second) where motion lowers the density, and to what.
const MOTION_FROM: f32 = 60.0;
const MOTION_FAST: f32 = 150.0;
const MOTION_MID_SCALE: f32 = 0.7;
const MOTION_FAST_SCALE: f32 = 0.5;
/// Density rises inside motion only above this head speed; below it, after [`QUIET_HOLD`], by the slow steps.
const RISE_INSIDE: f32 = 40.0;
const QUIET_HOLD: Duration = Duration::from_millis(250);
/// The free GPU time a second the batches may take. Batch 1229 M's probe: beside a game leaving half the GPU free, about 150 ms a second
/// of our batches cost it 1-2 % of its frames, as many as it missed alone.
const RATE_SHARE: f64 = 0.30;
/// The head turn (degrees a second) the wide views' margin ([`super::view::WIDE_MARGIN`]) covers between two batches at the lowest rate.
pub const TURN_COVERED: f32 = 150.0;
/// SteamVR's reprojection reason "the application's GPU work was late" (`VRCompositor_ReprojectionReason_Gpu`).
const LATE_ON_GPU: u32 = 0x02;
/// Frames read for the headroom (about 0.7 s at 90 Hz).
const FRAMES_KEPT: usize = 64;

/// What the game and the compositor leave of the GPU, from SteamVR's frame timings.
#[derive(Default)]
pub struct Headroom {
    frames: VecDeque<FrameTiming>,
    last_index: Option<u32>,
}

impl Headroom {
    /// SteamVR's latest frame timings, oldest first (some read before).
    pub fn observe(&mut self, frames: &[FrameTiming]) {
        let newer = |frame: u32, previous: u32| {
            let d = frame.wrapping_sub(previous);
            d != 0 && d < 1 << 31
        };
        if let (Some(last), Some(new)) = (self.last_index, frames.last()) {
            // A history going backwards is a compositor that started again: what was read goes.
            if new.frame_index != last && !newer(new.frame_index, last) {
                self.forget();
            }
        }
        for f in frames {
            if self.last_index.is_some_and(|last| !newer(f.frame_index, last)) {
                continue;
            }
            self.last_index = Some(f.frame_index);
            self.frames.push_back(*f);
            if self.frames.len() > FRAMES_KEPT {
                self.frames.pop_front();
            }
        }
    }

    /// No game reported (SteamVR gone, or no scene): nothing is known.
    pub fn forget(&mut self) {
        self.frames.clear();
        self.last_index = None;
    }

    /// The share of the GPU's time the game and the compositor leave free (0 to 1), with a headset frame of `frame_ms`: `None` with no
    /// frame read. The game's share is its GPU time over its own frame time (a game slower than the headset spreads its frame over several);
    /// the compositor's over the headset's frame. A game whose frames come late on the GPU leaves nothing.
    pub fn free(&self, frame_ms: f64) -> Option<f64> {
        if self.frames.len() < 8 {
            return None;
        }
        let median = |f: &dyn Fn(&FrameTiming) -> f32| {
            let mut v: Vec<f64> = self.frames.iter().map(|t| f(t) as f64).filter(|x| x.is_finite() && *x >= 0.0).collect();
            v.sort_by(f64::total_cmp);
            v.get(v.len() / 2).copied().unwrap_or(0.0)
        };
        let game_gpu = median(&|t| t.pre_submit_gpu_ms + t.post_submit_gpu_ms);
        let game_interval = median(&|t| t.client_frame_interval_ms).max(frame_ms);
        let compositor = median(&|t| t.compositor_render_gpu_ms);
        let late = self.frames.iter().filter(|t| t.reprojection_flags & LATE_ON_GPU != 0).count() as f64 / self.frames.len() as f64;
        let busy = game_gpu / game_interval.max(1.0) + compositor / frame_ms.max(1.0);
        let free = (1.0 - busy).clamp(0.0, 1.0);
        // A game late on the GPU in more than one frame in ten is GPU-bound, whatever its own times say.
        Some(if late > 0.1 { free.min(0.02) } else { free })
    }

    /// Whether the game's frames come late on the GPU now (in the last eight frames).
    pub fn gpu_late(&self) -> bool {
        self.frames.iter().rev().take(8).filter(|t| t.reprojection_flags & LATE_ON_GPU != 0).count() >= 2
    }
}

/// The density and rate controller (see the module).
pub struct Budget {
    /// The density the budget allows and the one head motion allows, against the chosen quality's.
    by_budget: f32,
    by_motion: f32,
    /// The last batches' GPU time around the person, smoothed (ms), and the last few of them.
    batch_ms: Option<f64>,
    recent: VecDeque<f64>,
    /// Any batch's GPU time, smoothed: what the rate pays for, and the last few.
    any_batch_ms: Option<f64>,
    any_recent: VecDeque<f64>,
    /// Head speed now (degrees a second), and since when it has been below [`RISE_INSIDE`].
    speed: f32,
    quiet_since: Option<Instant>,
    pub headroom: Headroom,
    /// Off: the chosen quality's density, always (benches compare; a device without GPU timestamps has nothing to hold a budget with).
    pub on: bool,
    /// Each of the two on its own (the bench's films judge each method apart).
    pub by_budget_on: bool,
    pub by_motion_on: bool,
    /// The lowest density, against the chosen quality's.
    floor: f32,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            by_budget: 1.0,
            by_motion: 1.0,
            batch_ms: None,
            recent: VecDeque::new(),
            any_batch_ms: None,
            any_recent: VecDeque::new(),
            speed: 0.0,
            quiet_since: None,
            headroom: Headroom::default(),
            on: true,
            by_budget_on: true,
            by_motion_on: true,
            floor: FLOOR,
        }
    }
}

impl Budget {
    /// The head's turning speed now (degrees a second).
    pub fn motion(&mut self, now: Instant, deg_per_s: f32) {
        self.speed = if deg_per_s.is_finite() { deg_per_s.max(0.0) } else { 0.0 };
        if self.speed < RISE_INSIDE {
            self.quiet_since.get_or_insert(now);
        } else {
            self.quiet_since = None;
        }
    }

    /// A batch's GPU time (from its timestamps), and whether it was a wide batch around the person (the only one density moves).
    pub fn batch(&mut self, gpu_ms: f64, around_wide: bool) {
        if !gpu_ms.is_finite() || gpu_ms <= 0.0 {
            return;
        }
        let smooth = |old: Option<f64>| Some(old.map_or(gpu_ms, |o| 0.7 * o + 0.3 * gpu_ms));
        let keep = |recent: &mut VecDeque<f64>| {
            recent.push_back(gpu_ms);
            if recent.len() > RECENT {
                recent.pop_front();
            }
        };
        self.any_batch_ms = smooth(self.any_batch_ms);
        keep(&mut self.any_recent);
        if around_wide {
            self.batch_ms = smooth(self.batch_ms);
            keep(&mut self.recent);
        }
    }

    /// What a batch costs by `smoothed` and the last few `recent`: the average, but never more than a quarter above the cheapest of them.
    /// A GPU left idle between batches lowers its clocks and one batch then takes twice its time or more (batch 1229 M); that is not the
    /// picture costing more, and the density must not fall for it. The game's own load is read apart ([`Headroom`]).
    fn cost(smoothed: Option<f64>, recent: &VecDeque<f64>) -> Option<f64> {
        let least = recent.iter().copied().fold(f64::INFINITY, f64::min);
        smoothed.map(|s| s.min(1.25 * least))
    }

    /// The GPU time a batch around the person is held at (ms), with a headset frame of `frame_ms`.
    pub fn budget_ms(&self, frame_ms: f64) -> f64 {
        let free = self.headroom.free(frame_ms).unwrap_or(1.0);
        (FREE_SHARE * free * frame_ms).max(MIN_BUDGET_MS)
    }

    /// The density of the next batch around the person, against the chosen quality's (between [`FLOOR`] and 1): one step at most from the
    /// last. Called once a batch planned around the person, as its steps are a batch's. `appearing`: the picture is still appearing, the
    /// budget's steps may be larger ([`STEP_APPEARING`]).
    pub fn next_scale(&mut self, now: Instant, frame_ms: f64, appearing: bool) -> f32 {
        if !self.on {
            return 1.0;
        }
        let quiet_for = self.quiet_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        let rising_inside = self.speed >= RISE_INSIDE;
        let may_rise = rising_inside || quiet_for >= QUIET_HOLD;
        let up = if rising_inside { STEP_UP_MOVING } else { STEP_UP_SLOW };
        // Head motion: its target by speed; down only while moving that fast, up inside motion or by the slow ramp.
        let target = if self.by_motion_on { motion_scale(self.speed) } else { 1.0 };
        if target < self.by_motion {
            // Never under the floor: a step from below it would not show, and a still head would wait on it (`rises`).
            self.by_motion = (self.by_motion - STEP_DOWN).max(target).max(self.floor);
        } else if target > self.by_motion && may_rise {
            self.by_motion = (self.by_motion + up).min(target);
        }
        // The budget: against the smoothed GPU time of the last batches, which were drawn at the density shown (the lower of the two).
        if let Some(ms) = Self::cost(self.batch_ms, &self.recent).filter(|_| self.by_budget_on) {
            let budget = self.budget_ms(frame_ms);
            let binding = self.by_budget <= self.by_motion + 1e-4;
            let (down, up) = if appearing { (STEP_APPEARING, STEP_APPEARING) } else { (STEP_DOWN, up) };
            if ms > budget * (1.0 + DEAD_BAND) {
                // Only when it is the budget that holds the density: motion's own lower density says nothing of the budget's.
                if binding {
                    self.by_budget = (self.by_budget - down).max(self.floor);
                }
            } else if ms < budget * (1.0 - DEAD_BAND) && binding && (may_rise || appearing) {
                self.by_budget = (self.by_budget + up).min(1.0);
            }
        }
        self.scale()
    }

    /// A batch drawn now would come out at a higher density: the next step rises. A still head asks for no batch of its own, so without this
    /// the view would keep a fast turn's low density until the head moves again; with it, the density climbs back in its slow steps.
    pub fn rises(&self, now: Instant, frame_ms: f64) -> bool {
        if !self.on || self.scale() >= 1.0 {
            return false;
        }
        let quiet_for = self.quiet_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t));
        let rising_inside = self.speed >= RISE_INSIDE;
        if !rising_inside && quiet_for < QUIET_HOLD {
            return false;
        }
        let up = if rising_inside { STEP_UP_MOVING } else { STEP_UP_SLOW };
        let target = if self.by_motion_on { motion_scale(self.speed) } else { 1.0 };
        let motion = if target > self.by_motion { (self.by_motion + up).min(target) } else { self.by_motion };
        let budget = match Self::cost(self.batch_ms, &self.recent).filter(|_| self.by_budget_on) {
            Some(ms) if ms < self.budget_ms(frame_ms) * (1.0 - DEAD_BAND) && self.by_budget <= self.by_motion + 1e-4 => (self.by_budget + up).min(1.0),
            _ => self.by_budget,
        };
        budget.min(motion).clamp(self.floor, 1.0) > self.scale() + 1e-4
    }

    /// The density now, against the chosen quality's.
    pub fn scale(&self) -> f32 {
        if !self.on {
            return 1.0;
        }
        self.by_budget.min(self.by_motion).clamp(self.floor, 1.0)
    }

    /// How much the resample pass lifts the edges at density `scale` (0 at the chosen density): what bilinear filtering takes off the detail
    /// of a view `1 / scale` times coarser, measured on the bench's pictures (batch 1229 budget, `notes-budget.md`).
    pub fn sharpen(scale: f32) -> f32 {
        (SHARPEN_PER_LOSS * (1.0 - scale.clamp(FLOOR, 1.0))).max(0.0)
    }

    /// The lowest rate for the quality's own rate `preset_rate`: that rate, or the one at which the margin covers a [`TURN_COVERED`] turn.
    pub fn least_rate(preset_rate: f32) -> f32 {
        preset_rate.max(TURN_COVERED.to_radians() / super::view::WIDE_MARGIN)
    }

    /// Batches a second for the chosen quality's own rate `preset_rate` on a headset of `hz`: what 30 % of the free GPU time pays for
    /// at the last batches' cost, between [`Budget::least_rate`] and half the refresh (1.5 × `preset_rate` at most). A game short of GPU
    /// time, or late on it: the least rate (its room comes from the density).
    pub fn rate(&self, preset_rate: f32, hz: f32) -> f32 {
        let hz = if hz.is_finite() && hz > 1.0 { hz } else { 90.0 };
        let least = Self::least_rate(preset_rate);
        let most = (hz / 2.0).min(1.5 * preset_rate).max(least);
        if !self.on {
            return preset_rate;
        }
        if self.headroom.gpu_late() {
            return least;
        }
        let Some(ms) = Self::cost(self.any_batch_ms, &self.any_recent) else { return least };
        let frame_ms = 1000.0 / hz as f64;
        let free = self.headroom.free(frame_ms).unwrap_or(1.0);
        ((RATE_SHARE * free * 1000.0 / ms.max(0.05)) as f32).clamp(least, most)
    }

    /// A new picture, or one shown again: the chosen quality's density, motion forgotten (what the GPU leaves free is kept).
    /// The chosen quality's wide views have `per_tan` pixels per unit of tangent: the floor is [`FLOOR_PER_TAN`] of them (none below a
    /// quality already that coarse).
    pub fn preset(&mut self, per_tan: f32) {
        self.floor = (FLOOR_PER_TAN / per_tan.max(1.0)).clamp(FLOOR, 1.0);
        self.by_motion = self.by_motion.max(self.floor);
        self.by_budget = self.by_budget.max(self.floor);
    }

    /// The overlay's own: the density stays the chosen quality's, the rate follows the headroom (see the module).
    pub fn shipped() -> Self {
        Self { by_budget_on: false, by_motion_on: false, ..Self::default() }
    }

    /// Off, or with one method only (`budget`, `motion`): the bench's comparisons.
    pub fn with(budget: bool, motion: bool) -> Self {
        Self { on: budget || motion, by_budget_on: budget, by_motion_on: motion, ..Self::default() }
    }

    pub fn reset(&mut self) {
        let headroom = std::mem::take(&mut self.headroom);
        let (on, by_budget_on, by_motion_on, floor) = (self.on, self.by_budget_on, self.by_motion_on, self.floor);
        *self = Self { headroom, on, by_budget_on, by_motion_on, floor, ..Self::default() };
    }
}

/// How much edge lift a step of density below the chosen one gets (see [`Budget::sharpen`]).
const SHARPEN_PER_LOSS: f32 = 0.9;

/// The density head motion allows at `speed` degrees a second.
fn motion_scale(speed: f32) -> f32 {
    if speed <= MOTION_FROM {
        1.0
    } else if speed <= MOTION_FAST {
        1.0 - (1.0 - MOTION_MID_SCALE) * (speed - MOTION_FROM) / (MOTION_FAST - MOTION_FROM)
    } else {
        MOTION_FAST_SCALE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: u32, game_gpu: f32, interval: f32, late: bool) -> FrameTiming {
        FrameTiming {
            frame_index: index,
            pre_submit_gpu_ms: game_gpu,
            client_frame_interval_ms: interval,
            compositor_render_gpu_ms: 0.6,
            reprojection_flags: if late { LATE_ON_GPU } else { 0 },
            ..Default::default()
        }
    }

    fn fed(game_gpu: f32, interval: f32, late: bool) -> Headroom {
        let mut h = Headroom::default();
        let frames: Vec<FrameTiming> = (0..40).map(|i| frame(i, game_gpu, interval, late)).collect();
        h.observe(&frames);
        h
    }

    #[test]
    fn headroom_reads_the_game_against_its_own_frame() {
        let t = 1000.0 / 90.0;
        // A game at 90 Hz taking 5.5 ms: about half free.
        let half = fed(5.5, t as f32, false).free(t).unwrap();
        assert!((0.38..0.48).contains(&half), "{half}");
        // A game at 30 fps taking 20 ms of its 33: a third free, though 20 ms is more than the headset's frame.
        let third = fed(20.0, 33.3, false).free(t).unwrap();
        assert!((0.3..0.36).contains(&third), "{third}");
        // Late on the GPU: nothing free, whatever the times.
        assert!(fed(5.0, 50.0, true).free(t).unwrap() <= 0.02);
        // Nothing read yet: not known.
        assert_eq!(Headroom::default().free(t), None);
        // The same frames again add nothing.
        let mut h = fed(5.5, t as f32, false);
        let again: Vec<FrameTiming> = (0..40).map(|i| frame(i, 50.0, 50.0, true)).collect();
        h.observe(&again);
        assert_eq!(h.free(t), Some(half));
    }

    #[test]
    fn the_budget_is_half_of_what_each_frame_leaves_free() {
        let t = 1000.0 / 90.0;
        let mut b = Budget::default();
        // Nothing known: half the frame.
        assert!((b.budget_ms(t) - 5.56).abs() < 0.01);
        b.headroom = fed(7.0, t as f32, false);
        // 7 + 0.6 of 11.1: 0.32 free, half of it 1.76 ms.
        assert!((b.budget_ms(t) - 0.5 * (1.0 - 7.6 / t) * t).abs() < 0.01, "{}", b.budget_ms(t));
        // A headset at 120 Hz: half of 8.3 ms.
        assert!((Budget::default().budget_ms(1000.0 / 120.0) - 4.17).abs() < 0.01);
        b.headroom = fed(20.0, 25.0, true);
        assert_eq!(b.budget_ms(t), MIN_BUDGET_MS);
    }

    /// A batch whose cost follows its density as the bench measured it (typical picture around the person: 4.09 ms at native, 75 % of
    /// which is the quality's own: a + b × density).
    fn cost(scale: f32) -> f64 {
        0.82 + 3.27 * (0.75 * scale as f64)
    }

    #[test]
    fn density_settles_at_the_budget_in_small_steps_without_hunting() {
        let start = Instant::now();
        let t = 1000.0 / 90.0;
        let mut b = Budget::default();
        // A game at 90 Hz taking 5.3 ms: a budget of about 2.6 ms.
        b.headroom = fed(5.3, t as f32, false);
        let budget = b.budget_ms(t);
        assert!((2.4..2.8).contains(&budget), "{budget}");
        let mut scales = vec![b.scale()];
        for i in 0..400 {
            let now = start + Duration::from_millis(33 * i);
            // A slow pan, under the speed where density rises inside motion.
            b.motion(now, 20.0);
            b.batch(cost(b.scale()), true);
            scales.push(b.next_scale(now, t, false));
        }
        assert!(scales.windows(2).all(|w| (w[1] - w[0]).abs() <= STEP_DOWN + 1e-6), "steps of 3 % at most");
        let last = *scales.last().unwrap();
        let settled = cost(last);
        assert!((settled - budget).abs() / budget <= DEAD_BAND + 0.05, "held near the budget: {settled} at {last}");
        // Settled: the last 100 batches change density at most twice (the dead band).
        let changes = scales[300..].windows(2).filter(|w| w[0] != w[1]).count();
        assert!(changes <= 2, "{changes} changes once settled");
        assert!(scales.iter().all(|s| *s >= FLOOR && *s <= 1.0));
    }

    /// Batch 1233: a GPU-bound game all along (late, or slower than the headset and nearly all of its frame on the GPU), each batch dear:
    /// the picture around the person keeps the chosen density, still, turning slowly and turning fast, and nothing is asked again for it.
    #[test]
    fn what_ships_never_lowers_the_density() {
        let t = 1000.0 / 72.0;
        for (game_gpu, interval, late) in [(13.0, 27.8, true), (26.0, 27.8, false), (5.0, 13.9, false)] {
            let start = Instant::now();
            let mut b = Budget::shipped();
            b.preset(410.0);
            b.headroom = fed(game_gpu, interval, late);
            for i in 0..300u64 {
                let now = start + Duration::from_millis(33 * i);
                b.motion(now, [0.0, 20.0, 250.0][(i / 100) as usize]);
                b.batch(6.0, true);
                assert_eq!(b.next_scale(now, t, i < 10), 1.0, "batch {i}, game {game_gpu} ms");
                assert!(!b.rises(now, t));
                assert!(b.rate(30.0, 72.0) >= 30.0, "nor the rate");
            }
            b.reset();
            assert_eq!(b.next_scale(start, t, true), 1.0, "nor the next picture's");
        }
    }

    #[test]
    fn motion_lowers_density_inside_fast_turns_and_raises_it_slowly_after() {
        let start = Instant::now();
        let t = 1000.0 / 90.0;
        let mut b = Budget::default();
        let mut now = start;
        let mut step = |b: &mut Budget, speed: f32, batches: usize| {
            let mut out = Vec::new();
            for _ in 0..batches {
                now += Duration::from_millis(33);
                b.motion(now, speed);
                out.push(b.next_scale(now, t, false));
            }
            out
        };
        // No budget reading: only motion moves it.
        assert!(step(&mut b, 30.0, 10).iter().all(|s| *s == 1.0), "a slow pan keeps the chosen density");
        let fast = step(&mut b, 250.0, 30);
        assert!((fast.last().unwrap() - MOTION_FAST_SCALE).abs() < 1e-6, "{fast:?}");
        assert!((1.0 - fast[0] - STEP_DOWN).abs() < 1e-6, "one step a batch");
        // Stopped dead: nothing rises for 250 ms, then 1 % a batch.
        let stopped = step(&mut b, 0.0, 40);
        assert!(stopped[..7].iter().all(|s| (*s - MOTION_FAST_SCALE).abs() < 1e-6), "held: {stopped:?}");
        assert!(stopped.windows(2).all(|w| w[1] - w[0] <= STEP_UP_SLOW + 1e-6));
        assert!(stopped.last().unwrap() > &MOTION_FAST_SCALE);
        // Turning again at a moderate speed: rises inside the motion, 3 % a batch, to what that speed allows.
        let again = step(&mut b, 100.0, 30);
        assert!((again.last().unwrap() - motion_scale(100.0)).abs() < 1e-6, "{again:?}");
    }

    #[test]
    fn off_or_small_keeps_the_chosen_density() {
        let start = Instant::now();
        let mut b = Budget { on: false, ..Budget::default() };
        b.motion(start, 300.0);
        b.batch(9.0, true);
        assert_eq!(b.next_scale(start, 11.1, false), 1.0);
        assert_eq!(b.rate(30.0, 90.0), 30.0);
        // A batch that is not around the person moves no density.
        let mut b = Budget::default();
        for i in 0..50 {
            b.batch(9.0, false);
            assert_eq!(b.next_scale(start + Duration::from_millis(33 * i), 11.1, false), 1.0);
        }
    }

    #[test]
    fn the_rate_follows_the_free_gpu_and_never_falls_under_the_quality_or_the_turn_covered() {
        let mut b = Budget::default();
        // Nothing known yet: the quality's own rate.
        assert_eq!(b.rate(30.0, 90.0), 30.0);
        b.batch(2.0, true);
        // A free GPU, batches of 2 ms: half the refresh, at most 1.5 × the quality's rate.
        assert_eq!(b.rate(30.0, 90.0), 45.0);
        assert_eq!(b.rate(20.0, 90.0), 30.0);
        assert_eq!(b.rate(30.0, 72.0), 36.0);
        // A game leaving about a third free (20 ms of its 33, the compositor 0.6 of 11.1): 104 ms a second; at 2 ms a batch the most, at
        // 6 ms 17.3 a second, which the quality's own 30 holds up.
        b.headroom = fed(20.0, 33.3, false);
        assert_eq!(b.rate(30.0, 90.0), 45.0);
        for _ in 0..40 {
            b.batch(6.0, true);
        }
        assert_eq!(b.rate(30.0, 90.0), 30.0);
        // Late on the GPU: still the quality's rate, never fewer.
        b.headroom = fed(20.0, 25.0, true);
        assert_eq!(b.rate(30.0, 90.0), 30.0);
        // Light's 20 a second is under what the margin needs for a 150 deg/s turn (0.105 rad: 24.9 a second).
        let least = Budget::least_rate(20.0);
        assert!((least - 24.9).abs() < 0.1, "{least}");
        assert_eq!(b.rate(20.0, 90.0), least);
        // Between two batches at the least rate the head turns no more than the margin.
        assert!(TURN_COVERED.to_radians() / least <= super::super::view::WIDE_MARGIN + 1e-6);
    }

    #[test]
    fn a_slow_batch_now_and_then_moves_nothing() {
        let start = Instant::now();
        let mut b = Budget::default();
        b.headroom = fed(5.3, 11.1, false);
        let budget = b.budget_ms(1000.0 / 90.0);
        for i in 0..200 {
            // Every fourth batch three times its cost (clocks lowered between batches).
            let ms = cost(b.scale()) * if i % 4 == 3 { 3.0 } else { 1.0 };
            b.motion(start + Duration::from_millis(33 * i), 20.0);
            b.batch(ms, true);
            b.next_scale(start + Duration::from_millis(33 * i), 1000.0 / 90.0, false);
        }
        // The cost read is at most 1.25 x the least of the last batches: slow ones can only hold it a little under the budget, never over.
        let settled = cost(b.scale());
        assert!(settled <= budget * 1.05 && settled >= budget * 0.75, "{settled} against {budget} at {}", b.scale());
    }

    #[test]
    fn while_appearing_it_settles_in_large_steps() {
        let start = Instant::now();
        let mut b = Budget::default();
        b.headroom = fed(5.3, 11.1, false);
        let mut n = 0;
        while b.scale() > 0.8 && n < 50 {
            b.batch(cost(b.scale()), true);
            b.next_scale(start + Duration::from_millis(33 * n), 1000.0 / 90.0, true);
            n += 1;
        }
        assert!(n <= 6, "settled within the reveal's first batches: {n}");
    }

    #[test]
    fn a_still_head_asks_for_batches_until_the_density_is_back() {
        let t0 = Instant::now();
        let mut b = Budget { by_budget_on: false, ..Budget::default() };
        // Balanced: its floor (54 %) above the fast turn's 50 %.
        b.preset(410.0);
        b.motion(t0, 220.0);
        for _ in 0..20 {
            b.next_scale(t0, 11.1, false);
        }
        assert!(b.scale() < 0.6);
        b.motion(t0 + Duration::from_millis(10), 0.0);
        assert!(!b.rises(t0 + Duration::from_millis(100), 11.1), "not before the quiet hold");
        let later = t0 + Duration::from_millis(400);
        let mut batches = 0;
        while b.rises(later, 11.1) {
            b.next_scale(later, 11.1, false);
            batches += 1;
            assert!(batches < 100);
        }
        assert!((b.scale() - 1.0).abs() < 1e-4, "back at the chosen density, {}", b.scale());
        assert!(batches >= 40, "in slow steps: {batches}");
    }

    /// The controller's CPU each frame (`cargo test ... controller_cpu -- --ignored --nocapture`): 64 frame timings read, the head's speed, a
    /// step, the rate and whether a still head wants a batch.
    #[test]
    #[ignore]
    fn controller_cpu() {
        let start = Instant::now();
        let mut b = Budget::default();
        b.preset(410.0);
        let n = 20_000u32;
        let t0 = std::time::Instant::now();
        for i in 0..n {
            let now = start + Duration::from_micros(11_111 * i as u64);
            b.headroom.observe(&[frame(i, 6.0 + (i % 7) as f32 * 0.3, 11.1, false)]);
            b.motion(now, (i % 300) as f32);
            if i % 3 == 0 {
                b.batch(2.0 + (i % 5) as f64 * 0.2, true);
                b.next_scale(now, 11.1, false);
            }
            std::hint::black_box(b.rate(30.0, 90.0));
            std::hint::black_box(b.rises(now, 11.1));
        }
        let per = t0.elapsed().as_secs_f64() * 1e6 / n as f64;
        println!("controller: {per:.2} us a frame ({} build)", if cfg!(debug_assertions) { "debug" } else { "release" });
    }

    #[test]
    fn the_floor_is_forty_percent_of_native() {
        let mut b = Budget::default();
        b.preset(410.0);
        assert!((b.floor - 0.537).abs() < 0.01);
        b.preset(307.0);
        assert!((b.floor - 0.717).abs() < 0.01);
        b.preset(150.0);
        assert_eq!(b.floor, 1.0);
        b.preset(1000.0);
        assert_eq!(b.floor, FLOOR);
    }

    #[test]
    fn sharpening_is_none_at_the_chosen_density_and_grows_below_it() {
        assert_eq!(Budget::sharpen(1.0), 0.0);
        assert!(Budget::sharpen(0.5) > Budget::sharpen(0.75));
        assert_eq!(Budget::sharpen(0.1), Budget::sharpen(FLOOR));
    }
}
