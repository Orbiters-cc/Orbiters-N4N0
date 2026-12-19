//! The held hand player as VRChat's own frame has the avatar's screen (batch 1227, stream E).
//!
//! VRChat draws the avatar's player screen once per ITS frame, from the hand of that frame, and the picture stays up for every
//! vsync the frame is shown on (two at 36 fps on a 72 Hz headset, four at 17 fps). Before this, our video rode a smooth copy of
//! the controller delayed by a fixed 90 ms (`hand_anchor::HAND_DRAW`, filmed once in the sandbox on 2026-12-15), re-predicted at
//! every overlay turn: right at the frame rate it was filmed at, and off by however VRChat's frames differ from it elsewhere,
//! with a sawtooth of up to a whole VRChat frame on top (the camera's R2, `held_twin`).
//!
//! [`HandClock`] reads VRChat's frame clock with the camera's [`FrameTwin`] (its own instance: the camera's code, tests and
//! numbers are untouched) and places the screen at the hand of the VRChat frame shown on the vsync our picture lands on, less
//! what the avatar adds after the frame read the hand ([`AVATAR_LAG_S`]: its IK and the screen's constraint), held for that frame,
//! carried on under SteamVR's motion smoothing as the camera's tools are. Until the clock is learnt (a turning head teaches it),
//! or when VRChat's frames are too slow or too uneven to be told, the screen is placed exactly as before.
//!
//! Nothing here is shown to the person, asks anything or is learnt for later: it measures VRChat's frames as they come.

use super::held_twin::{self, FrameSeen, FrameTwin};
use crate::overlay::orbit::camera_reckon::{then, undone};
use orbiters_openvr::Matrix34;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// What the avatar adds after VRChat's frame read the hand, before the screen on its hand is drawn: VRChat's arm IK and the screen's
/// constraint to the hand bone. Derived from the only filmed measure (the 2026-12-15 sandbox lift, `hand_player/fixtures/production`
/// carry-*.csv: the screen 90 ms behind our then-undelayed video in the same eye picture) less the part of those 90 ms that VRChat's
/// frames make in that sandbox (the median of the vsync shown minus its frame's render moment, replayed from the 2026-12-19 sandbox's
/// compositor records: `replays_the_sandbox_s_frames`, 38.8 to 41.9 ms over six recordings at 70 to 73 fps on 72 Hz, median 40.3 ms).
/// Unproven in a headset: the filmed turn measures it (notes-hand-player.md).
pub const AVATAR_LAG_S: f32 = 0.050;

/// The clock is learnt this often until it is known, then this rarely: each fit asks SteamVR's history about 45 times (4 us an ask).
const LEARN_UNKNOWN: Duration = held_twin::LEARN_EVERY;
const LEARN_KNOWN: Duration = Duration::from_millis(500);
/// VRChat's frames slower than this are not followed (a stall, or a world at a few frames a second): the screen is placed as before.
const SLOWEST_FRAME_S: f64 = 0.1;

/// How the held screen is told to SteamVR (`ORBITERS_HAND_CARRY`, or in a sandbox turn the first word of `hand-carry.txt` in its
/// logs folder, `ORBITERS_SANDBOX_LOGS`, for the filmed comparison; the default is [`HandCarry::Device`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandCarry {
    /// As before batch 1227: in the room, at our turn's prediction less 90 ms.
    Turn,
    /// In the room, at VRChat's frame's hand less the avatar's lag, held for the frame (frozen while our loop stalls).
    Frame,
    /// The same pose told relative to the carrying controller: SteamVR keeps it on the controller at every vsync, also while our loop
    /// stalls (the overlay's stalls of 0.5 s in the owner's logs left the screen in the air before).
    Device,
}

impl HandCarry {
    pub fn chosen() -> Self {
        static CHOSEN: std::sync::OnceLock<HandCarry> = std::sync::OnceLock::new();
        *CHOSEN.get_or_init(|| {
            let sandboxed = || std::env::var_os("ORBITERS_SANDBOX_LOGS").and_then(|logs| std::fs::read_to_string(std::path::Path::new(&logs).join("hand-carry.txt")).ok());
            Self::named(std::env::var("ORBITERS_HAND_CARRY").ok().or_else(sandboxed).as_deref())
        })
    }

    pub fn named(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some("turn") => HandCarry::Turn,
            Some("frame") => HandCarry::Frame,
            _ => HandCarry::Device,
        }
    }
}

/// What placed the held screen this turn (`vr-test.log`'s `hand twin:` lines; stream A's recorder files it as `DeviceCarry`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandPath {
    /// Not carried (in the room, a friend's, not shown).
    Resting,
    /// Carried, at our turn's prediction less the old fixed 90 ms (`hand_anchor::HAND_DRAW`) (VRChat's clock not learnt, too slow or switched off).
    Legacy,
    /// Carried, at VRChat's frame's hand, in the room.
    Frame,
    /// Carried, at VRChat's frame's hand, told relative to the controller.
    Device,
}

/// VRChat's frame clock for the hand player ([`held_twin::FrameTwin`]), fed only while the player shows.
pub struct HandClock {
    twin: FrameTwin,
    learnt: Option<Instant>,
    logged: Option<Instant>,
    pub path: HandPath,
    /// The readings' own say (diagnostics only, never used to place): [`LagSeen`].
    pub seen: LagSeen,
}

impl Default for HandClock {
    fn default() -> Self {
        Self { twin: FrameTwin::default(), learnt: None, logged: None, path: HandPath::Resting, seen: LagSeen::default() }
    }
}

impl HandClock {
    /// The newest compositor record (read at `now`, the last vsync at `vsync`) and, when due, one head fit against SteamVR's history.
    pub fn observe(&mut self, now: Instant, vsync: Instant, frame: FrameSeen, history: &mut dyn FnMut(f32) -> Option<Matrix34>) {
        self.twin.observe(now, vsync, frame);
        let every = if self.twin.ready() { LEARN_KNOWN } else { LEARN_UNKNOWN };
        if self.learnt.is_none_or(|t| now.saturating_duration_since(t) >= every) {
            if let Some(fitted) = self.twin.learn(now, history) {
                self.learnt = Some(now);
                if matches!(fitted, held_twin::Fitted::Learnt { .. }) && self.logged.is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_secs(5)) {
                    self.logged = Some(now);
                    crate::overlay::vr_log::line(&format!("hand twin: VRChat's frame every {:.1} ms ({} presents{}), its poses for {:?} ms after a frame's time, fits kept {} of {}, screen drawn {:.0} ms after its frame's hand, placed by {:?}, {}", self.twin.interval().unwrap_or(0.0) * 1000.0, frame.presents, if frame.reprojection & held_twin::MOTION_SMOOTHED != 0 { ", SteamVR motion smoothing" } else { "" }, self.twin.anchored().map(|(a, l)| (a, l * 1000.0)), self.twin.fits.1, self.twin.fits.0, AVATAR_LAG_S * 1000.0, self.path, self.seen.said())); // i18n: not shown (diagnostics)
                }
            }
        }
    }

    /// Whether VRChat's clock can place the screen: learnt, and VRChat's frames quick enough to be told one from the next.
    pub fn usable(&self) -> bool {
        self.twin.ready() && self.twin.interval().is_some_and(|i| i <= SLOWEST_FRAME_S)
    }

    /// The carrying hand `h` as the VRChat frame shown on the vsync `landing_in` seconds from now has it, less the avatar's lag; None
    /// while the clock cannot place (then the caller places as before). `sample(at)` is SteamVR's pose of the hands for `at` (its
    /// history when past): asked once per VRChat frame, the answer held for every vsync the frame is up.
    pub fn hand_shown(&mut self, now: Instant, landing_in: f32, h: usize, mut sample: impl FnMut(Instant) -> [Option<Matrix34>; 2]) -> Option<Matrix34> {
        if !self.usable() {
            return None;
        }
        let lag = Duration::from_secs_f32(AVATAR_LAG_S);
        let shown = self.twin.shown(now, landing_in)?;
        let back = |at: Instant| at.checked_sub(lag);
        let up = back(shown.render)?;
        let mut hand = self.twin.hands_for(up, || sample(up))[h]?;
        // VRChat's next frame as likely up as its recent frame times say: the two hands weighed (the camera's rule).
        if let Some((next, w)) = shown.next {
            if let Some(at) = back(next) {
                if let Some(b) = self.twin.hands_for(at, || sample(at))[h] {
                    hand = held_twin::blend(&hand, &b, w);
                }
            }
        }
        // SteamVR's motion smoothing carries VRChat's last two frames' motion on between them: the screen moves on there too.
        if let Some((before, w)) = self.twin.smoothing(now, landing_in) {
            if let Some(a) = back(before).and_then(|at| self.twin.held_for(at)).and_then(|hands| hands[h]) {
                hand = held_twin::extrapolate(&a, &hand, w);
            }
        }
        Some(hand)
    }

    /// Forget the held samples (a take, a let-go, the player closed or hidden).
    pub fn release(&mut self) {
        self.twin.release();
    }

    /// A change of what places the screen, said once.
    pub fn note(&mut self, path: HandPath) {
        if self.path != path {
            crate::overlay::vr_log::line(&format!("hand twin: the hand player placed by {path:?} (was {:?}), VRChat's clock {}", self.path, if self.usable() { "known" } else if self.twin.ready() { "too slow to follow" } else { "not learnt yet" })); // i18n: not shown (diagnostics)
            self.path = path;
        }
    }

    #[cfg(test)]
    pub(crate) fn twin_mut(&mut self) -> &mut FrameTwin {
        &mut self.twin
    }
}

/// The screen told relative to the controller SteamVR shows at `hand_display`: where `screen` is, in that controller's frame.
pub fn relative(screen: &Matrix34, hand_display: &Matrix34) -> Matrix34 {
    then(&undone(hand_display), screen)
}

/// How far behind the carrying hand the screen's readings say it was drawn, for the log only (never used to place): each reading of
/// the screen taken while the hand moved is compared with the hand at its dated moment less each candidate delay, the screen's place
/// in the hand as kept; the delay that fits best over the last readings is said. The readings' own dating (`screen_watch`: a window
/// picture 45 ms before it came, an eye picture 88 ms) is in it: the number says what a reading sees, not VRChat's clock.
#[derive(Clone, Debug)]
pub struct LagSeen {
    /// The hand's poses as placed each turn, for the moments they were predicted for (the last 0.4 s).
    hands: VecDeque<(Instant, Matrix34)>,
    /// Forgetting sums of the squared miss (radians at the eye) per candidate delay, and readings counted.
    sums: [f32; LAG_CANDIDATES],
    count: u32,
}

/// Candidate delays: 0 to 150 ms by 10.
const LAG_CANDIDATES: usize = 16;
const LAG_STEP_S: f32 = 0.010;
/// Each new reading weighs this much against the older ones.
const LAG_FORGET: f32 = 0.95;
/// A hand moving at least this fast around a reading tells the delays apart (rad/s; m/s).
const LAG_MOVING_RAD_S: f32 = 0.35;
const LAG_MOVING_M_S: f32 = 0.10;

impl Default for LagSeen {
    fn default() -> Self {
        Self { hands: VecDeque::new(), sums: [0.0; LAG_CANDIDATES], count: 0 }
    }
}

impl LagSeen {
    /// The carrying hand this turn, for the moment its pose was predicted for.
    pub fn hand(&mut self, at: Instant, hand: Matrix34) {
        self.hands.push_back((at, hand));
        while self.hands.front().is_some_and(|(t, _)| at.saturating_duration_since(*t) > Duration::from_millis(400)) {
            self.hands.pop_front();
        }
    }

    pub fn clear(&mut self) {
        self.hands.clear();
    }

    fn hand_at(&self, at: Instant) -> Option<Matrix34> {
        let i = self.hands.iter().position(|(t, _)| *t >= at)?;
        let (t1, b) = self.hands[i];
        if i == 0 {
            return (t1 == at).then_some(b);
        }
        let (t0, a) = self.hands[i - 1];
        let w = at.duration_since(t0).as_secs_f32() / t1.duration_since(t0).as_secs_f32().max(1e-6);
        Some(held_twin::blend(&a, &b, w))
    }

    /// A reading of the screen (`world`, dated `at`) while carried, its place in the hand being `local`.
    pub fn reading(&mut self, at: Instant, world: &Matrix34, local: &Matrix34) {
        let moving = match (self.hand_at(at.checked_sub(Duration::from_millis(20)).unwrap_or(at)), self.hand_at(at + Duration::from_millis(20))) {
            (Some(a), Some(b)) => {
                let turn = held_twin::apart_rad(&a, &b) - (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt() / 0.25;
                let speed = (0..3).map(|i| (a.m[i][3] - b.m[i][3]).powi(2)).sum::<f32>().sqrt() / 0.04;
                turn / 0.04 >= LAG_MOVING_RAD_S || speed >= LAG_MOVING_M_S
            }
            _ => false,
        };
        if !moving {
            return;
        }
        let mut misses = [f32::NAN; LAG_CANDIDATES];
        for (k, miss) in misses.iter_mut().enumerate() {
            let Some(at) = at.checked_sub(Duration::from_secs_f32(k as f32 * LAG_STEP_S)) else { return };
            let Some(hand) = self.hand_at(at) else { return };
            *miss = held_twin::apart_rad(&then(&hand, local), world).min(0.1);
        }
        for (sum, miss) in self.sums.iter_mut().zip(misses) {
            *sum = *sum * LAG_FORGET + miss * miss;
        }
        self.count += 1;
    }

    /// The best-fitting delay (ms) and how many moving readings said it.
    pub fn best(&self) -> Option<(f32, u32)> {
        (self.count >= 8).then(|| {
            let k = (0..LAG_CANDIDATES).min_by(|a, b| self.sums[*a].total_cmp(&self.sums[*b])).unwrap_or(0);
            (k as f32 * LAG_STEP_S * 1000.0, self.count)
        })
    }

    fn said(&self) -> String {
        match self.best() {
            Some((ms, n)) => format!("moving readings fit the hand {ms:.0} ms before their dating ({n})"), // i18n: not shown (diagnostics)
            None => format!("{} moving readings", self.count), // i18n: not shown (diagnostics)
        }
    }
}

#[cfg(test)]
#[path = "hand_twin_tests.rs"]
mod tests;
