//! VRChat's frame lead for live translation (batch 1227 round 7): how long after one of VRChat's frames began (its world as the
//! sticks left it) that frame is on the displays when what the overlay draws now lands. The sandbox's filmed turns put the shown
//! world about 60 ms ahead of VRChat's picture on fast stick turns; the eyes anchor's readings see 15 ms of it (VRChat's simulation),
//! the rest is VRChat's way from its frame to the displays, which only its frame clock tells.
//!
//! The clock is the held camera's ([`super::orbit::vr::held_twin::FrameTwin`]), read here with an instance of its own: the
//! compositor's frame timings, the time since the vsync and SteamVR's pose history, nothing of the camera's code or state. The
//! lead is a steady figure, not a per-frame one (a hold-back swinging with each frame was worse than none): the median of the last
//! three seconds, per refresh rate, given only while its spread is small. Unknown, under Motion Smoothing, with VRChat under 30
//! frames a second or its frames irregular, there is none, and only the readings' delay is held back (never worse than main).

use super::orbit::vr::held_twin::{Anchor, Fitted, FrameSeen, FrameTwin, MOTION_SMOOTHED};
use orbiters_openvr::{self as vr, Pose, Universe, MAX_DEVICES};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Samples kept (the median's window).
const KEPT: Duration = Duration::from_secs(3);
/// At least this many before a lead is given (about a second at 90 Hz).
const SAMPLES_NEEDED: usize = 60;
/// The most p10 to p90 of the samples may spread (seconds): more and the frames are irregular (stalls, a Steam Link chain).
pub const MOST_SPREAD_S: f32 = 0.015;
/// VRChat's frames slower than this (seconds) give none: 30 fps and less stall too often for a steady figure.
const SLOWEST_FRAME_S: f64 = 1.0 / 30.0;
/// The median, at most this often.
const MEDIAN_EVERY: Duration = Duration::from_millis(250);

pub struct FrameLead {
    twin: FrameTwin,
    samples: VecDeque<(Instant, f32)>,
    period: Option<f64>,
    last_fit: Option<Fitted>,
    smoothed: bool,
    value: Option<f32>,
    spread: Option<f32>,
    computed: Option<Instant>,
    logged: Option<Instant>,
}

impl Default for FrameLead {
    fn default() -> Self {
        Self { twin: FrameTwin::new(Instant::now()), samples: VecDeque::new(), period: None, last_fit: None, smoothed: false, value: None, spread: None, computed: None, logged: None }
    }
}

impl FrameLead {
    /// One overlay turn: the clock fed, and the steady lead (seconds) if there is one.
    pub fn turn(&mut self, steamvr: &vr::Client) -> Option<f32> {
        let polled = Instant::now();
        if let Ok(compositor) = steamvr.compositor() {
            let mut timings = [orbiters_openvr::compositor::FrameTiming::default(); 1];
            if compositor.frame_timings(&mut timings) == 1 {
                if let Some(seen) = FrameSeen::from_timing(&timings[0]) {
                    let vsync = steamvr.time_since_vsync().filter(|s| s.is_finite() && (0.0..0.1).contains(s)).and_then(|s| polled.checked_sub(Duration::from_secs_f32(s))).unwrap_or(polled);
                    self.smoothed = seen.reprojection & MOTION_SMOOTHED != 0;
                    self.twin.observe(polled, vsync, seen);
                }
            }
        }
        // The head fit, as the camera asks it: every turn, the clock itself fits at most every `held_twin::LEARN_EVERY` (60 ms).
        // Round 9's film learnt nothing with one fit per 500 ms: few fits fall while the head moves enough to tell frames apart.
        {
            let now = Instant::now();
            let mut history = |s: f32| {
                let mut past = [Pose::default(); MAX_DEVICES];
                steamvr.predicted_poses(Universe::Standing, s, &mut past);
                past[0].pose_is_valid.then_some(past[0].device_to_absolute)
            };
            if let Some(fitted) = self.twin.learn(now, &mut history) {
                self.last_fit = Some(fitted);
            }
        }
        // Per refresh rate: another display rate starts afresh.
        let period = self.twin.vsync_period();
        if let (Some(p), Some(was)) = (period, self.period) {
            if (p - was).abs() > 0.05 * was {
                self.samples.clear();
                self.value = None;
            }
        }
        if period.is_some() {
            self.period = period;
        }
        if !self.twin.ready() || self.smoothed || self.twin.interval().is_none_or(|i| i > SLOWEST_FRAME_S) {
            // Unknown or unsteady now: none, until steady again.
            self.samples.clear();
            self.value = None;
            self.spread = None;
        } else if let Some(s) = self.sample(steamvr, polled) {
            self.samples.push_back((polled, s));
        }
        while self.samples.front().is_some_and(|(at, _)| polled.saturating_duration_since(*at) > KEPT) {
            self.samples.pop_front();
        }
        if self.computed.is_none_or(|t| polled.saturating_duration_since(t) >= MEDIAN_EVERY) {
            self.computed = Some(polled);
            (self.value, self.spread) = steady(self.samples.iter().map(|(_, s)| *s));
        }
        if self.logged.is_none_or(|t| polled.saturating_duration_since(t) >= Duration::from_secs(5)) {
            self.logged = Some(polled);
            crate::overlay::vr_log::line(&format!("translate: VRChat's frame lead {:?} ms (spread {:?} ms, {} samples, frame every {:?} ms, motion smoothing {}, clock ready {}, fits kept {} of {}, last fit {:?})", self.value.map(|v| (v * 1000.0).round()), self.spread.map(|v| (v * 1000.0).round()), self.samples.len(), self.twin.interval().map(|i| (i * 1000.0).round()), self.smoothed, self.twin.ready(), self.twin.fits.1, self.twin.fits.0, self.last_fit)); // i18n: not shown (diagnostics)
        }
        self.value
    }

    /// This turn's lead: from the next vsync's landing back to the beginning of the VRChat frame shown on it.
    fn sample(&self, steamvr: &vr::Client, polled: Instant) -> Option<f32> {
        let since = f64::from(steamvr.time_since_vsync().filter(|s| s.is_finite())?);
        let landing_in = (self.period? - since).max(0.0) as f32;
        let shown = self.twin.shown(polled, landing_in)?;
        let (anchor, lead) = self.twin.anchored()?;
        // Its render moment counts from its own beginning, or from the next frame's ([`Anchor`]).
        let begun_to_render = lead as f64 + if anchor == Anchor::Next { self.twin.interval()? } else { 0.0 };
        let landing = polled + Duration::from_secs_f32(landing_in);
        let landing_after_render = if landing >= shown.render { landing.duration_since(shown.render).as_secs_f64() } else { -shown.render.duration_since(landing).as_secs_f64() };
        Some((landing_after_render + begun_to_render) as f32)
    }
}

/// The median of these leads and their p10 to p90 spread, when there are enough and they are steady.
pub fn steady(samples: impl Iterator<Item = f32>) -> (Option<f32>, Option<f32>) {
    let mut v: Vec<f32> = samples.filter(|s| s.is_finite()).collect();
    if v.len() < SAMPLES_NEEDED {
        return (None, None);
    }
    v.sort_by(f32::total_cmp);
    let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
    let spread = at(0.9) - at(0.1);
    ((spread <= MOST_SPREAD_S).then(|| at(0.5).clamp(0.0, orbiters_translate::motion::FRAME_LEAD_MAX)), Some(spread))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Steady frames give their median, bounded; irregular ones (a stall every few frames), too few or none give no lead.
    #[test]
    fn only_a_steady_lead_is_given() {
        let steady_45 = (0..200).map(|i| 0.045 + 0.002 * ((i as f32) * 1.7).sin());
        let (v, s) = steady(steady_45);
        assert!((v.expect("steady") - 0.045).abs() < 0.001 && s.unwrap() < 0.005);
        let stalls = (0..200).map(|i| if i % 4 == 0 { 0.145 } else { 0.045 });
        assert_eq!(steady(stalls).0, None, "a stall every fourth frame: not steady");
        assert_eq!(steady((0..20).map(|_| 0.045)).0, None, "too few");
        assert_eq!(steady((0..200).map(|_| 0.3)).0, Some(orbiters_translate::motion::FRAME_LEAD_MAX), "bounded");
    }
}
