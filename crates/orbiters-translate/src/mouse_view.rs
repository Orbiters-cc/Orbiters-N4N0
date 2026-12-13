//! Mouse-driven desktop view prediction fused with optical tracking (batch 1210).
//!
//! On desktop Windows VRChat, raw mouse deltas (`RIDEV_INPUTSINK`) give immediate camera rotation
//! with sub-millisecond input latency, zero input hooks, and zero reliance on optical flow during
//! fast pans. This module is platform-neutral so all maths, gating, calibration, and fusion are
//! unit-tested and replayed without a game or Windows APIs.
//!
//! Coordinate convention (matching [`crate::view_track::Pose`]):
//! - `yaw` (radians): positive turns left about world +Y; moving the mouse right (`dx > 0`) turns
//!   right (`dyaw < 0`).
//! - `pitch` (radians): positive looks up about the eye's side axis; moving the mouse up (`dy < 0`
//!   in Windows raw input) looks up (`dpitch > 0`), flipped when VRChat's invert-Y setting is on,
//!   and clamped to `[-PITCH_CLAMP, PITCH_CLAMP]`.
//!
//! Display timing convention:
//! - Let `M(t)` be the mouse-integrated camera pose at raw-input timestamp `t`, and `C(T)` be the
//!   smoothly blended optical correction at display time `T`.
//! - If VRChat takes `L_game` seconds from raw mouse input until its rendered frame hits the
//!   display, then at display time `T` the game image shows `V(T) = M(T - L_game) + C(T)`.
//! - Querying `V(t_present)` delays mouse prediction by `L_game` when the overlay would otherwise
//!   lead the game, so covers and game pixels move together on the same refresh.

use crate::view_track::{Pose, FOV_DEFAULT_DEG};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Vertical pitch clamp in radians (~88.8 degrees, matching `view_track::Pose::ahead`).
pub const PITCH_CLAMP: f32 = 1.55;

/// Initial guess for degrees per raw mouse count at `VRC_MOUSE_SENSITIVITY = 1.0` before optical
/// calibration has observed any turns.
pub const DEFAULT_BASE_DEG_PER_COUNT: f32 = 0.15;

/// Initial guess for game render+present latency (seconds) before lag calibration converges.
pub const DEFAULT_GAME_LATENCY_S: f64 = 0.016;

/// Plausible bounds for effective degrees per mouse count.
pub const MIN_DEG_PER_COUNT: f32 = 0.005;
pub const MAX_DEG_PER_COUNT: f32 = 2.0;

/// Bounds for calibrated game latency (seconds).
pub const MIN_GAME_LATENCY_S: f64 = 0.0;
pub const MAX_GAME_LATENCY_S: f64 = 0.080;

/// Maximum forward extrapolation horizon when `t_present - L_game > t_now`.
const MAX_EXTRAPOLATE_S: f64 = 0.020;

/// How long pose/mouse histories are kept (seconds).
const HISTORY_S: f64 = 4.0;

/// Maximum raw counts accepted in a single packet (guards against RDP/reconnect spikes).
const MAX_PACKET_COUNTS: i32 = 10_000;

/// VRChat's desktop input and camera settings (read from `HKCU\Software\VRChat\VRChat` on Windows,
/// or provided in tests/replays).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VrchatInputConfig {
    /// VRChat's `VRC_MOUSE_SENSITIVITY` preference (default 1.0 when unreadable).
    pub mouse_sensitivity: Option<f32>,
    /// VRChat's `VRC_INVERTED_MOUSE` preference (default false when unreadable).
    pub invert_y: Option<bool>,
    /// VRChat's desktop vertical FOV (`FIELD_OF_VIEW` / `VRC_LANDSCAPE_FOV`), degrees.
    pub fov_v_deg: Option<f32>,
}

impl VrchatInputConfig {
    pub fn effective_sensitivity(&self) -> f32 {
        self.mouse_sensitivity.filter(|v| v.is_finite() && *v >= 0.05 && *v <= 20.0).unwrap_or(1.0)
    }

    pub fn effective_fov_deg(&self) -> Option<f32> {
        self.fov_v_deg.filter(|v| v.is_finite() && (20.0..=115.0).contains(v))
    }
}

/// Live gating state deciding whether raw mouse deltas rotate VRChat's desktop view.
///
/// Mouse motion counts ONLY when VRChat has foreground focus with its cursor hidden and clipped
/// (locked mouse-look), and no VRChat menu, N4N0 menu, chatbox/free-cursor state, Alt modifier,
/// or detached camera-panel translation mode is active.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateState {
    /// `GetForegroundWindow() == vrchat_hwnd`
    pub vrchat_foreground: bool,
    /// `GetCursorInfo()` reports cursor hidden (`CURSOR_SHOWING == 0`).
    pub cursor_hidden: bool,
    /// `GetClipCursor()` reports cursor clipped to a tiny lock box inside VRChat's client rect.
    /// Free-cursor states (Quick Menu, Main Menu, Chatbox, Steam Overlay) release the clip rect.
    pub cursor_clipped: bool,
    /// VRChat's Quick Menu or Action Wheel is open (or wheel rim is opening), from `detect::Watcher`.
    pub vrchat_menu_open: bool,
    /// An N4N0 overlay menu/sheet, text field typing, or Left-Alt pointer hook is active.
    pub n4n0_menu_open: bool,
    /// Left or Right Alt is held (pointer release / window switching).
    pub alt_held: bool,
    /// Translating VRChat's detached camera panel picture rather than the main view.
    pub camera_panel: bool,
}

impl GateState {
    /// A fully open gate (mouse deltas rotate the view).
    pub const OPEN: Self = Self {
        vrchat_foreground: true,
        cursor_hidden: true,
        cursor_clipped: true,
        vrchat_menu_open: false,
        n4n0_menu_open: false,
        alt_held: false,
        camera_panel: false,
    };

    /// Whether raw mouse deltas may be integrated as VRChat camera rotation.
    pub fn allows_mouse(&self) -> bool {
        self.vrchat_foreground
            && self.cursor_hidden
            && self.cursor_clipped
            && !self.vrchat_menu_open
            && !self.n4n0_menu_open
            && !self.alt_held
            && !self.camera_panel
    }

    /// Compact bitmask for flight recording (no strings or PII).
    pub fn bits(&self) -> u8 {
        u8::from(self.vrchat_foreground)
            | (u8::from(self.cursor_hidden) << 1)
            | (u8::from(self.cursor_clipped) << 2)
            | (u8::from(self.vrchat_menu_open) << 3)
            | (u8::from(self.n4n0_menu_open) << 4)
            | (u8::from(self.alt_held) << 5)
            | (u8::from(self.camera_panel) << 6)
    }
}

/// Persisted mouse-to-view calibration state.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalibrationState {
    /// Degrees of camera turn per raw mouse count when `VRC_MOUSE_SENSITIVITY == 1.0`.
    pub base_deg_per_count: f32,
    /// Ratio of vertical pitch scale to horizontal yaw scale (normally 1.0).
    pub y_scale: f32,
    /// Learned or configured vertical inversion (`true`: mouse down looks up).
    pub invert_y: bool,
    /// Vertical field of view (degrees).
    pub fov_v_deg: f32,
    /// Measured lag from raw mouse input to game frame display (seconds).
    pub game_latency_s: f64,
    /// Number of optical sensitivity calibration samples incorporated.
    pub sens_samples: u32,
    /// Number of lag calibration updates performed.
    pub lag_samples: u32,
    /// Correlation R² of the most recent lag fit.
    pub last_r2: f32,
}

impl Default for CalibrationState {
    fn default() -> Self {
        Self {
            base_deg_per_count: DEFAULT_BASE_DEG_PER_COUNT,
            y_scale: 1.0,
            invert_y: false,
            fov_v_deg: FOV_DEFAULT_DEG,
            game_latency_s: DEFAULT_GAME_LATENCY_S,
            sens_samples: 0,
            lag_samples: 0,
            last_r2: 0.0,
        }
    }
}

impl CalibrationState {
    /// Strict check that a calibration is well-evidenced, finite, and within safe physical bounds
    /// before saving or loading across restarts.
    pub fn valid_for_restart(&self) -> bool {
        self.sens_samples >= 24
            && self.lag_samples >= 3
            && self.last_r2.is_finite()
            && (0.85..=1.0).contains(&self.last_r2)
            && self.base_deg_per_count.is_finite()
            && (0.04..=0.50).contains(&self.base_deg_per_count)
            && self.y_scale.is_finite()
            && (0.5..=2.0).contains(&self.y_scale)
            && self.fov_v_deg.is_finite()
            && (20.0..=115.0).contains(&self.fov_v_deg)
            && self.game_latency_s.is_finite()
            && (MIN_GAME_LATENCY_S..=MAX_GAME_LATENCY_S).contains(&self.game_latency_s)
    }

    /// Parses a persisted JSON calibration strictly (requiring every field to be present and valid
    /// rather than silently defaulting or clamping extreme values).
    pub fn from_json_strict(text: &str) -> Option<Self> {
        #[derive(Deserialize)]
        struct RawCalibration {
            base_deg_per_count: f32,
            y_scale: f32,
            invert_y: bool,
            fov_v_deg: f32,
            game_latency_s: f64,
            sens_samples: u32,
            lag_samples: u32,
            last_r2: f32,
        }
        let raw: RawCalibration = serde_json::from_str(text).ok()?;
        let cal = Self {
            base_deg_per_count: raw.base_deg_per_count,
            y_scale: raw.y_scale,
            invert_y: raw.invert_y,
            fov_v_deg: raw.fov_v_deg,
            game_latency_s: raw.game_latency_s,
            sens_samples: raw.sens_samples,
            lag_samples: raw.lag_samples,
            last_r2: raw.last_r2,
        };
        cal.valid_for_restart().then_some(cal)
    }

    /// Keeps all fields finite and within safe physical ranges after deserialization.
    pub fn sanitized(mut self) -> Self {
        if !self.base_deg_per_count.is_finite() {
            self.base_deg_per_count = DEFAULT_BASE_DEG_PER_COUNT;
        }
        self.base_deg_per_count = self.base_deg_per_count.clamp(MIN_DEG_PER_COUNT, MAX_DEG_PER_COUNT);
        if !self.y_scale.is_finite() {
            self.y_scale = 1.0;
        }
        self.y_scale = self.y_scale.clamp(0.5, 2.0);
        if !self.fov_v_deg.is_finite() {
            self.fov_v_deg = FOV_DEFAULT_DEG;
        }
        self.fov_v_deg = self.fov_v_deg.clamp(20.0, 115.0);
        if !self.game_latency_s.is_finite() {
            self.game_latency_s = DEFAULT_GAME_LATENCY_S;
        }
        self.game_latency_s = self.game_latency_s.clamp(MIN_GAME_LATENCY_S, MAX_GAME_LATENCY_S);
        if !self.last_r2.is_finite() {
            self.last_r2 = 0.0;
        }
        self
    }
}

/// Pure counts → angle conversion (yaw, pitch delta in radians).
pub fn counts_to_radians(dx: i32, dy: i32, deg_per_count_x: f32, deg_per_count_y: f32, invert_y: bool) -> [f32; 2] {
    let dx = dx.clamp(-MAX_PACKET_COUNTS, MAX_PACKET_COUNTS) as f32;
    let dy = dy.clamp(-MAX_PACKET_COUNTS, MAX_PACKET_COUNTS) as f32;
    let dyaw = -dx * deg_per_count_x.to_radians();
    let sy = if invert_y { 1.0 } else { -1.0 };
    let dpitch = sy * dy * deg_per_count_y.to_radians();
    [dyaw, dpitch]
}

/// Diagnostic summary returned by [`MouseViewFusion::on_optical`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OpticalUpdate {
    /// Mouse-predicted rotation `[dyaw, dpitch]` over the lagged frame interval (radians).
    pub mouse_delta: [f32; 2],
    /// Raw mouse counts `[mx, my]` summed over the lagged frame interval.
    pub mouse_counts: [f32; 2],
    /// Innovation `opt_delta - mouse_delta` (radians).
    pub error: [f32; 2],
    /// True when mouse integration is temporarily suppressed due to optical disagreement.
    pub suppressed: bool,
    /// True when sensitivity or lag calibration updated on this frame.
    pub calibrated: bool,
}

#[derive(Clone, Copy, Debug)]
struct CumMouse {
    t: f64,
    cum_x: f64,
    cum_y: f64,
    epoch: u32,
    open: bool,
}

#[derive(Clone, Copy, Debug)]
struct CalObs {
    t0: f64,
    t1: f64,
    opt_dyaw: f32,
    opt_dpitch: f32,
}

/// Fuses high-rate raw mouse deltas (primary) with optical view tracking (correction + calibration).
#[derive(Clone, Debug)]
pub struct MouseViewFusion {
    config: VrchatInputConfig,
    cal: CalibrationState,
    /// Pure mouse-integrated camera pose (pitch adjusted so `mouse_pose.pitch + corr[1]` stays clamped).
    mouse_pose: Pose,
    /// Smoothly applied optical drift + non-mouse correction `(yaw, pitch)` in radians.
    corr: [f32; 2],
    /// Queued correction waiting to blend into `corr` without jumping.
    pending_corr: [f32; 2],
    /// True when `pending_corr` was driven by non-mouse motion (Q/E, stick, optical fallback).
    pending_non_mouse: bool,
    /// True when the last reconciled frame came within 0.15 s of a mouse packet taken as the view's turn: `pending_corr` is then a disagreement
    /// with the mouse ([`Self::doubt_rad`]), not a turn the mouse took no part in (a closed gate, a controller) being caught up.
    pending_from_mouse: bool,
    /// Smoothed mouse angular rate (rad/s) for tiny forward extrapolation when needed.
    mouse_rate: [f32; 2],
    /// Last optical angular rate (rad/s) for activity detection when mouse is idle.
    opt_rate: [f32; 2],
    /// Timestamp of the last optical observation so stale velocity ages out on frozen capture.
    last_optical_t: Option<f64>,
    /// Timestamp of the last accepted non-zero raw mouse delta.
    last_mouse_t: Option<f64>,
    /// Timestamp of the last raw mouse sample (used for rate `dt`).
    last_sample_t: Option<f64>,
    /// Incremented whenever the gate closes, so calibration never spans a gate outage.
    gate_epoch: u32,
    last_gate_open: bool,
    cum_x: f64,
    cum_y: f64,
    cum_history: VecDeque<CumMouse>,
    mouse_history: VecDeque<(f64, Pose)>,
    corr_history: VecDeque<(f64, [f32; 2])>,
    cal_obs: VecDeque<CalObs>,
    /// Huber-weighted exponentially-decayed RLS statistics for sensitivity calibration.
    rls_mm: f64,
    rls_mo: f64,
    rls_ym: f64,
    rls_yo: f64,
    /// Consecutive sure optical frames where mouse moved strongly but optical saw no rotation.
    mismatch_streak: u32,
    /// Optical divergence suppression active until this timestamp.
    suppressed_until: Option<f64>,
    /// Count of calibration updates since the last lag sweep.
    obs_since_lag_fit: u32,
    /// Monotonic counter incremented when calibration changed meaningfully (for persistence).
    cal_generation: u64,
    /// `(t_curr, mouse_pose_at_t_curr_minus_lag)` reconciled on the last sure optical frame,
    /// so latency/gain changes never skip or double-count integrated mouse motion.
    last_reconciled: Option<(f64, Pose)>,
    /// Confirmed calibration backed by two independent clean reversing windows, safe to persist.
    last_fit: Option<CalibrationState>,
    /// First clean reversing window waiting for an independent confirming window.
    candidate_fit: Option<(f64, CalibrationState)>,
    /// Earliest optical frame start timestamp eligible for calibration (pushed forward when walking).
    fit_after: f64,
}

impl MouseViewFusion {
    pub fn new(config: VrchatInputConfig, saved: Option<CalibrationState>) -> Self {
        let mut cal = saved.map(CalibrationState::sanitized).unwrap_or_default();
        if let Some(inv) = config.invert_y {
            cal.invert_y = inv;
        }
        if let Some(fov) = config.effective_fov_deg() {
            cal.fov_v_deg = fov;
        }
        Self {
            config,
            cal,
            mouse_pose: Pose::default(),
            corr: [0.0; 2],
            pending_corr: [0.0; 2],
            pending_non_mouse: false,
            pending_from_mouse: false,
            mouse_rate: [0.0; 2],
            opt_rate: [0.0; 2],
            last_optical_t: None,
            last_mouse_t: None,
            last_sample_t: None,
            gate_epoch: 0,
            last_gate_open: false,
            cum_x: 0.0,
            cum_y: 0.0,
            cum_history: VecDeque::new(),
            mouse_history: VecDeque::new(),
            corr_history: VecDeque::new(),
            cal_obs: VecDeque::new(),
            rls_mm: 0.0,
            rls_mo: 0.0,
            rls_ym: 0.0,
            rls_yo: 0.0,
            mismatch_streak: 0,
            suppressed_until: None,
            obs_since_lag_fit: 0,
            cal_generation: 0,
            last_reconciled: None,
            last_fit: None,
            candidate_fit: None,
            fit_after: f64::NEG_INFINITY,
        }
    }

    /// Updates VRChat's registry-sourced settings (e.g. if the user adjusts FOV or mouse sensitivity).
    pub fn set_config(&mut self, config: VrchatInputConfig) {
        if self.config != config {
            self.pause();
            self.rls_mm = 0.0;
            self.rls_mo = 0.0;
            self.rls_ym = 0.0;
            self.rls_yo = 0.0;
            self.last_fit = None;
            self.candidate_fit = None;
        }
        self.config = config;
        if let Some(inv) = config.invert_y {
            self.cal.invert_y = inv;
        }
        if let Some(fov) = config.effective_fov_deg() {
            self.cal.fov_v_deg = fov;
        }
    }

    pub fn calibration(&self) -> CalibrationState {
        self.cal
    }

    /// Returns a calibration only once two independent clean reversing motions agree on gain and latency.
    pub fn confirmed_calibration(&self) -> Option<CalibrationState> {
        self.last_fit
    }

    /// Excludes walking parallax from calibration by discarding in-flight fit windows and waiting
    /// for clean stationary-rotation intervals.
    pub fn walked_at(&mut self, now: f64) {
        if now > self.fit_after {
            self.cal_obs.clear();
            self.candidate_fit = None;
            self.rls_mm = 0.0;
            self.rls_mo = 0.0;
            self.rls_ym = 0.0;
            self.rls_yo = 0.0;
        }
        self.fit_after = self.fit_after.max(now + 0.25);
    }

    pub fn calibration_generation(&self) -> u64 {
        self.cal_generation
    }

    /// Effective horizontal degrees per mouse count right now.
    pub fn deg_per_count_x(&self) -> f32 {
        (self.cal.base_deg_per_count * self.config.effective_sensitivity()).clamp(MIN_DEG_PER_COUNT, MAX_DEG_PER_COUNT)
    }

    /// Effective vertical degrees per mouse count right now.
    pub fn deg_per_count_y(&self) -> f32 {
        (self.deg_per_count_x() * self.cal.y_scale).clamp(MIN_DEG_PER_COUNT, MAX_DEG_PER_COUNT)
    }

    pub fn fov_v_deg(&self) -> f32 {
        self.cal.fov_v_deg
    }

    /// Vertical FOV read directly from VRChat's registry, if present.
    pub fn authoritative_fov_deg(&self) -> Option<f32> {
        self.config.effective_fov_deg()
    }

    pub fn game_latency_s(&self) -> f64 {
        self.cal.game_latency_s
    }

    pub fn applied_correction(&self) -> [f32; 2] {
        self.corr
    }

    pub fn pending_correction(&self) -> [f32; 2] {
        self.pending_corr
    }

    /// How far (radians) the mouse's turn and the frames disagree: the correction the optical tracker found that is not yet
    /// blended in, while it comes from mouse movement taken as the view's turn (a burst VRChat did not use for its view, a
    /// gain still being learnt). Covers drawn meanwhile slide off their text, so the host holds them back until it is small
    /// again ([`Self::absorb_pending`]). Zero while the view turns without the mouse (its gate closed, a controller): the
    /// frames alone are then followed, and catching them up is the ordinary following, not a doubt (batch 1211 live run:
    /// counting it hid covers on every turn while VRChat's cursor lock was not recognised).
    pub fn doubt_rad(&self) -> f32 {
        if self.pending_from_mouse {
            self.pending_corr[0].hypot(self.pending_corr[1])
        } else {
            0.0
        }
    }

    /// Applies the pending correction at once. Only while nothing is drawn from the view (covers held back): the jump
    /// is then never seen, and covers come back where their text is instead of creeping there.
    pub fn absorb_pending(&mut self) {
        self.corr[0] += self.pending_corr[0];
        self.corr[1] += self.pending_corr[1];
        self.pending_corr = [0.0; 2];
    }

    pub fn is_suppressed(&self, t_now: f64) -> bool {
        self.suppressed_until.is_some_and(|until| t_now < until)
    }

    /// Current live fused pose (without game-latency delay).
    pub fn current_pose(&self) -> Pose {
        Pose {
            yaw: self.mouse_pose.yaw + self.corr[0],
            pitch: (self.mouse_pose.pitch + self.corr[1]).clamp(-PITCH_CLAMP, PITCH_CLAMP),
        }
    }

    /// Current estimated angular speed (radians/s) across mouse and optical.
    pub fn angular_speed(&self, t_now: f64) -> f32 {
        let mouse_fresh = self.last_mouse_t.is_some_and(|t| t_now - t < 0.08);
        let m = if mouse_fresh { self.mouse_rate[0].hypot(self.mouse_rate[1]) } else { 0.0 };
        let opt_fresh = self.last_optical_t.is_some_and(|t| t_now - t < 0.20);
        let o = if opt_fresh { self.opt_rate[0].hypot(self.opt_rate[1]) } else { 0.0 };
        m.max(o)
    }

    /// Whether the view is moving or settling and the overlay should redraw at display rate.
    pub fn is_active(&self, t_now: f64) -> bool {
        let recent_mouse = self.last_mouse_t.is_some_and(|t| t_now - t < 0.14);
        let pending = self.pending_corr[0].abs() + self.pending_corr[1].abs() > 0.0004;
        let moving = self.angular_speed(t_now) > 0.015;
        recent_mouse || pending || moving
    }

    /// Resets transient motion state (e.g. when a menu opened or window resized) while keeping
    /// learned calibration (`base_deg_per_count`, `fov_v_deg`, `game_latency_s`).
    pub fn pause(&mut self) {
        self.gate_epoch = self.gate_epoch.wrapping_add(1);
        self.last_gate_open = false;
        self.mouse_rate = [0.0; 2];
        self.opt_rate = [0.0; 2];
        self.last_optical_t = None;
        self.pending_corr = [0.0; 2];
        self.pending_non_mouse = false;
        self.pending_from_mouse = false;
        self.mismatch_streak = 0;
        self.suppressed_until = None;
        self.last_sample_t = None;
        self.cal_obs.clear();
        self.last_reconciled = None;
        self.candidate_fit = None;
    }

    /// Resets the whole view pose back to origin (e.g. new window size or switching to/from camera
    /// panel), keeping learned calibration.
    pub fn reset_view(&mut self) {
        self.pause();
        self.mouse_pose = Pose::default();
        self.corr = [0.0; 2];
        self.last_mouse_t = None;
        self.cum_history.clear();
        self.mouse_history.clear();
        self.corr_history.clear();
    }

    /// Feeds one raw mouse sample `(dx, dy)` stamped at QPC seconds `t` with live gating state.
    /// Returns `true` if the delta was integrated into the view.
    pub fn push_mouse(&mut self, t: f64, dx: i32, dy: i32, gate: GateState) -> bool {
        let open = gate.allows_mouse();
        if !open {
            if self.last_gate_open {
                self.gate_epoch = self.gate_epoch.wrapping_add(1);
                self.last_gate_open = false;
                self.mouse_rate = [0.0; 2];
            }
            self.record_cum(t);
            self.record_mouse_pose(t);
            return false;
        }
        if !self.last_gate_open {
            self.gate_epoch = self.gate_epoch.wrapping_add(1);
            self.last_gate_open = true;
            // Anchor the start of the open epoch right before integrating deltas without breaking monotonicity.
            if dx != 0 || dy != 0 {
                let floor_t = self
                    .cum_history
                    .back()
                    .map(|b| b.t)
                    .into_iter()
                    .chain(self.mouse_history.back().map(|(bt, _)| *bt))
                    .fold(f64::NEG_INFINITY, f64::max);
                let pre_t = (t - 0.002).max(floor_t);
                if pre_t < t {
                    self.record_cum(pre_t);
                    self.record_mouse_pose(pre_t);
                }
            }
        } else if (dx != 0 || dy != 0) && self.cum_history.back().is_some_and(|b| b.epoch == self.gate_epoch && t - b.t > 0.020) {
            // After an idle pause, anchor the flat plateau right before the new movement packet so
            // piecewise-linear interpolation does not smear this packet across the idle gap.
            let floor_t = self
                .cum_history
                .back()
                .map(|b| b.t)
                .into_iter()
                .chain(self.mouse_history.back().map(|(bt, _)| *bt))
                .fold(f64::NEG_INFINITY, f64::max);
            let pre_t = (t - 0.008).max(floor_t);
            if pre_t < t {
                self.record_cum(pre_t);
                self.record_mouse_pose(pre_t);
            }
        }
        let dx = dx.clamp(-MAX_PACKET_COUNTS, MAX_PACKET_COUNTS);
        let dy = dy.clamp(-MAX_PACKET_COUNTS, MAX_PACKET_COUNTS);
        if dx == 0 && dy == 0 {
            self.record_cum(t);
            self.record_mouse_pose(t);
            return false;
        }
        self.cum_x += dx as f64;
        self.cum_y += dy as f64;
        self.record_cum(t);

        if self.is_suppressed(t) {
            self.record_mouse_pose(t);
            return false;
        }

        let [dyaw, dpitch] = counts_to_radians(dx, dy, self.deg_per_count_x(), self.deg_per_count_y(), self.cal.invert_y);
        self.mouse_pose.yaw += dyaw;
        // Clamp the total fused pitch so pushing past straight up/down never accumulates dead travel.
        let total_pitch = (self.mouse_pose.pitch + self.corr[1] + dpitch).clamp(-PITCH_CLAMP, PITCH_CLAMP);
        self.mouse_pose.pitch = total_pitch - self.corr[1];

        if let Some(prev_t) = self.last_sample_t {
            let dt = (t - prev_t) as f32;
            if dt > 1e-4 && dt < 0.08 {
                let inst = [dyaw / dt, dpitch / dt];
                let a = (dt / 0.012).clamp(0.15, 0.7);
                self.mouse_rate = [
                    self.mouse_rate[0] * (1.0 - a) + inst[0] * a,
                    self.mouse_rate[1] * (1.0 - a) + inst[1] * a,
                ];
            } else if dt >= 0.08 {
                self.mouse_rate = [0.0; 2];
            }
        }
        self.last_sample_t = Some(t);
        self.last_mouse_t = Some(t);
        self.record_mouse_pose(t);
        true
    }

    /// Sums raw mouse counts `(mx, my)` over `(t0 - lag, t1 - lag]` if the gate stayed continuously
    /// open throughout that shifted window.
    pub fn raw_counts_between(&self, t0: f64, t1: f64, lag_s: f64) -> Option<[f32; 2]> {
        if t1 <= t0 {
            return Some([0.0, 0.0]);
        }
        let a = self.sample_cum(t0 - lag_s)?;
        let b = self.sample_cum(t1 - lag_s)?;
        if a.2 != b.2 {
            return None;
        }
        Some([(b.0 - a.0) as f32, (b.1 - a.1) as f32])
    }

    /// Predicted mouse rotation `[dyaw, dpitch]` (radians) between frame display times `t0` and `t1`
    /// using the calibrated `game_latency_s`, to seed [`crate::view_track::ViewTracker::step_with_prior`].
    pub fn prior_delta_for_optical(&self, t0: f64, t1: f64) -> Option<[f32; 2]> {
        if !self.last_gate_open || self.is_suppressed(t1) || self.last_mouse_t.is_none_or(|t| t1 - t > 0.15) {
            return None;
        }
        let counts = self.raw_counts_between(t0, t1, self.cal.game_latency_s)?;
        let dyaw = -counts[0] * self.deg_per_count_x().to_radians();
        let sy = if self.cal.invert_y { 1.0 } else { -1.0 };
        let dpitch = sy * counts[1] * self.deg_per_count_y().to_radians();
        Some([dyaw, dpitch])
    }

    /// Incorporates an optical tracker frame step measured between `t_prev` and `t_curr`
    /// (frame display timestamps on the same clock as mouse samples).
    pub fn on_optical(
        &mut self,
        t_prev: f64,
        t_curr: f64,
        opt_delta: [f32; 2],
        sure: bool,
        optical_fov_deg: Option<f32>,
    ) -> OpticalUpdate {
        let dt = (t_curr - t_prev).max(1e-4) as f32;
        self.last_optical_t = Some(t_curr);
        if sure {
            let inst_opt = [opt_delta[0] / dt, opt_delta[1] / dt];
            self.opt_rate = [0.3 * self.opt_rate[0] + 0.7 * inst_opt[0], 0.3 * self.opt_rate[1] + 0.7 * inst_opt[1]];
        } else {
            self.opt_rate = [0.0; 2];
        }

        // Only adopt optically-learned FOV if VRChat's registry didn't give us an authoritative one.
        if self.config.effective_fov_deg().is_none() {
            if let Some(fov) = optical_fov_deg.filter(|v| v.is_finite() && (20.0..=115.0).contains(v)) {
                if (fov - self.cal.fov_v_deg).abs() >= 0.5 {
                    self.cal.fov_v_deg = fov;
                    self.cal_generation += 1;
                }
            }
        }

        let lag = self.cal.game_latency_s;
        let counts_opt = self.raw_counts_between(t_prev, t_curr, lag);
        let mouse_counts = counts_opt.unwrap_or([0.0, 0.0]);
        let sy = if self.cal.invert_y { 1.0 } else { -1.0 };
        let raw_mouse_delta = if counts_opt.is_none() {
            [0.0, 0.0]
        } else {
            [
                -mouse_counts[0] * self.deg_per_count_x().to_radians(),
                sy * mouse_counts[1] * self.deg_per_count_y().to_radians(),
            ]
        };
        let mouse_delta = if self.is_suppressed(t_curr) { [0.0, 0.0] } else { raw_mouse_delta };

        let mut out = OpticalUpdate {
            mouse_delta,
            mouse_counts,
            error: [opt_delta[0] - mouse_delta[0], opt_delta[1] - mouse_delta[1]],
            suppressed: self.is_suppressed(t_curr),
            calibrated: false,
        };

        if !sure {
            return out;
        }

        let raw_mouse_mag = raw_mouse_delta[0].hypot(raw_mouse_delta[1]);
        let opt_mag = opt_delta[0].hypot(opt_delta[1]);
        let count_mag = mouse_counts[0].abs() + mouse_counts[1].abs();

        // Secondary optical safety net: if mouse claims a clear turn (>1.43 deg/frame) while optical is sure
        // the world didn't rotate (<0.23 deg/frame) across two consecutive frames, VRChat is ignoring the
        // mouse (e.g. undetected UI/wheel/loading/seat). Suppress mouse briefly and unwind smoothly.
        if counts_opt.is_some() && raw_mouse_mag > 0.025 && opt_mag < 0.004 {
            self.mismatch_streak += 1;
            if self.mismatch_streak >= 2 {
                self.suppressed_until = Some(t_curr + 0.35);
                out.suppressed = true;
            }
        } else if opt_mag > 0.006 && (raw_mouse_delta[0] * opt_delta[0] + raw_mouse_delta[1] * opt_delta[1]) > 0.0 {
            self.mismatch_streak = 0;
            self.suppressed_until = None;
            out.suppressed = false;
        } else if count_mag < 2.0 {
            self.mismatch_streak = 0;
        }

        // Online sensitivity & latency calibration when gate was continuously open, no walking overlapped,
        // and pitch is away from clamp.
        let away_from_clamp = self.current_pose().pitch.abs() < PITCH_CLAMP - 0.15;
        if t_prev >= self.fit_after && counts_opt.is_some() && !out.suppressed && away_from_clamp {
            if opt_mag > 0.002 || count_mag >= 4.0 {
                self.cal_obs.push_back(CalObs { t0: t_prev, t1: t_curr, opt_dyaw: opt_delta[0], opt_dpitch: opt_delta[1] });
                while self.cal_obs.len() > 72 {
                    self.cal_obs.pop_front();
                }
                self.obs_since_lag_fit += 1;
            }
            if self.obs_since_lag_fit >= 8 && self.cal_obs.len() >= 10 {
                self.obs_since_lag_fit = 0;
                if self.fit_game_latency() {
                    out.calibrated = true;
                }
            }
            // Re-sample counts with updated lag and fit sensitivity.
            if let Some(c) = self.raw_counts_between(t_prev, t_curr, self.cal.game_latency_s) {
                if self.update_sensitivity(c, opt_delta) {
                    out.calibrated = true;
                }
            }
        }

        // Reconcile 100% of the optical discrepancy against the mouse pose ACTUALLY integrated
        // between the two capture timestamps (reflecting suppression, pitch clamping, and the
        // sensitivity/latency in effect). Blending the full innovation guarantees zero permanent
        // residual offset once the view settles.
        let lag_now = self.cal.game_latency_s;
        let after = self.sample_mouse_pose(t_curr - lag_now, t_curr);
        let before = match self.last_reconciled {
            Some((rt, rp)) if (rt - t_prev).abs() < 1e-4 => rp,
            _ => self.sample_mouse_pose(t_prev - lag_now, t_curr),
        };
        self.last_reconciled = Some((t_curr, after));
        out.mouse_delta = [after.yaw - before.yaw, after.pitch - before.pitch];
        out.error = [opt_delta[0] - out.mouse_delta[0], opt_delta[1] - out.mouse_delta[1]];
        self.pending_corr[0] += out.error[0];
        self.pending_corr[1] += out.error[1];
        let mouse_delta_mag = out.mouse_delta[0].hypot(out.mouse_delta[1]);
        if opt_mag > 0.001 || mouse_delta_mag > 0.001 || out.suppressed {
            self.pending_non_mouse = out.suppressed || self.last_mouse_t.is_none_or(|t| t_curr - lag_now - t > 0.15);
            self.pending_from_mouse = self.last_mouse_t.is_some_and(|t| t_curr - lag_now - t <= 0.15);
        }
        // Record the reconciled target correction (`corr + pending_corr`) at `t_curr` so OCR anchoring
        // via `pose_at_frame` never locks a line into a transient unblended pose while recovery unwinds.
        self.record_corr(t_curr);
        out
    }

    /// Advances smooth drift blending for display step `dt` seconds at time `t_now`.
    /// Never applies a sudden jump: per-frame step is strictly rate-limited.
    pub fn tick_blend(&mut self, t_now: f64, dt: f32) {
        let dt = dt.clamp(0.0, 0.1);
        if dt > 0.0 {
            let (tau, max_rate) = if self.pending_non_mouse {
                (0.025f32, 14.0f32)
            } else {
                // Slow, imperceptible drift removal (~180 ms time constant, capped at 1.2 rad/s).
                (0.18f32, 1.2f32)
            };
            let k = 1.0 - (-dt / tau).exp();
            let max_step = max_rate * dt;
            for axis in 0..2 {
                let raw_step = self.pending_corr[axis] * k;
                let step = raw_step.clamp(-max_step, max_step);
                let step = if step.abs() > self.pending_corr[axis].abs() { self.pending_corr[axis] } else { step };
                self.corr[axis] += step;
                self.pending_corr[axis] -= step;
                if self.pending_corr[axis].abs() < 1e-5 {
                    self.corr[axis] += self.pending_corr[axis];
                    self.pending_corr[axis] = 0.0;
                }
            }
        }
        // Decay mouse rate quickly to zero when raw mouse packets stop.
        if self.last_mouse_t.is_none_or(|t| t_now - t > 0.025) {
            let decay = (-dt / 0.015).exp();
            self.mouse_rate[0] *= decay;
            self.mouse_rate[1] *= decay;
            if self.mouse_rate[0].abs() < 1e-3 {
                self.mouse_rate[0] = 0.0;
            }
            if self.mouse_rate[1].abs() < 1e-3 {
                self.mouse_rate[1] = 0.0;
            }
        }
        if self.last_optical_t.is_some_and(|t| t_now - t >= 0.20) {
            self.opt_rate = [0.0; 2];
        }
        self.record_corr(t_now);
    }

    /// Predicted view pose for a display refresh presenting at `t_present` (when current clock is `t_now`).
    ///
    /// Evaluates mouse pose at `t_present - game_latency_s`:
    /// - When the overlay would otherwise lead VRChat (`t_present - game_latency_s <= t_now`),
    ///   interpolates the mouse pose history at that earlier time so covers move in lockstep with
    ///   VRChat's frame.
    /// - When `t_present - game_latency_s > t_now`, extrapolates ahead by at most 20 ms using the
    ///   recent mouse rate.
    pub fn pose_for_present(&self, t_now: f64, t_present: f64) -> Pose {
        let t_query = t_present - self.cal.game_latency_s;
        let m = self.sample_mouse_pose(t_query, t_now);
        Pose {
            yaw: m.yaw + self.corr[0],
            pitch: (m.pitch + self.corr[1]).clamp(-PITCH_CLAMP, PITCH_CLAMP),
        }
    }

    /// View pose corresponding to a captured VRChat frame whose display time was `t_frame_show`
    /// (used by the OCR reading thread to anchor newly read text into the world frame).
    pub fn pose_at_frame(&self, t_frame_show: f64, t_now: f64) -> Pose {
        let t_query = t_frame_show - self.cal.game_latency_s;
        let m = self.sample_mouse_pose(t_query, t_now);
        let c = self.sample_corr(t_frame_show);
        Pose {
            yaw: m.yaw + c[0],
            pitch: (m.pitch + c[1]).clamp(-PITCH_CLAMP, PITCH_CLAMP),
        }
    }

    fn record_cum(&mut self, t: f64) {
        if let Some(back) = self.cum_history.back_mut().filter(|b| t <= b.t + 1e-7 && b.epoch == self.gate_epoch && b.open == self.last_gate_open) {
            back.cum_x = self.cum_x;
            back.cum_y = self.cum_y;
        } else {
            self.cum_history.push_back(CumMouse { t, cum_x: self.cum_x, cum_y: self.cum_y, epoch: self.gate_epoch, open: self.last_gate_open });
        }
        while self.cum_history.len() > 2 && self.cum_history.front().is_some_and(|f| t - f.t > HISTORY_S) {
            self.cum_history.pop_front();
        }
    }

    fn record_mouse_pose(&mut self, t: f64) {
        if let Some(back) = self.mouse_history.back_mut().filter(|(bt, _)| t <= *bt + 1e-7) {
            back.1 = self.mouse_pose;
        } else {
            self.mouse_history.push_back((t, self.mouse_pose));
        }
        while self.mouse_history.len() > 2 && self.mouse_history.front().is_some_and(|(ft, _)| t - ft > HISTORY_S) {
            self.mouse_history.pop_front();
        }
    }

    fn record_corr(&mut self, t: f64) {
        let target = [self.corr[0] + self.pending_corr[0], self.corr[1] + self.pending_corr[1]];
        if let Some(back) = self.corr_history.back_mut().filter(|(bt, _)| t <= *bt + 1e-7) {
            back.1 = target;
        } else {
            self.corr_history.push_back((t, target));
        }
        while self.corr_history.len() > 2 && self.corr_history.front().is_some_and(|(ft, _)| t - ft > HISTORY_S) {
            self.corr_history.pop_front();
        }
    }

    /// Piecewise-linear interpolation of cumulative mouse counts at timestamp `t`, plus gate epoch.
    /// Returns `None` if `t` lies in a closed-gate span or straddles a gate transition.
    fn sample_cum(&self, t: f64) -> Option<(f64, f64, u32)> {
        let first = self.cum_history.front()?;
        let last = self.cum_history.back()?;
        if t <= first.t {
            return (first.open && first.t - t <= 0.1).then_some((first.cum_x, first.cum_y, first.epoch));
        }
        if t >= last.t {
            return last.open.then_some((last.cum_x, last.cum_y, last.epoch));
        }
        let i = self.cum_history.partition_point(|e| e.t <= t).max(1);
        let a = self.cum_history[i - 1];
        let b = self.cum_history[i];
        if !a.open || !b.open || a.epoch != b.epoch {
            return None;
        }
        let k = if b.t > a.t { (t - a.t) / (b.t - a.t) } else { 0.0 };
        Some((a.cum_x + (b.cum_x - a.cum_x) * k, a.cum_y + (b.cum_y - a.cum_y) * k, a.epoch))
    }

    fn sample_mouse_pose(&self, t: f64, t_now: f64) -> Pose {
        let Some(first) = self.mouse_history.front() else { return self.mouse_pose };
        let Some(last) = self.mouse_history.back() else { return self.mouse_pose };
        if t <= first.0 {
            return first.1;
        }
        if t >= last.0 {
            let ahead = (t - t_now.max(last.0)).clamp(0.0, MAX_EXTRAPOLATE_S) as f32;
            return Pose {
                yaw: self.mouse_pose.yaw + self.mouse_rate[0] * ahead,
                pitch: self.mouse_pose.pitch + self.mouse_rate[1] * ahead,
            };
        }
        let i = self.mouse_history.partition_point(|(at, _)| *at <= t).max(1);
        let (a, b) = (self.mouse_history[i - 1], self.mouse_history[i]);
        let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)) as f32 } else { 0.0 };
        Pose {
            yaw: a.1.yaw + (b.1.yaw - a.1.yaw) * k,
            pitch: a.1.pitch + (b.1.pitch - a.1.pitch) * k,
        }
    }

    fn sample_corr(&self, t: f64) -> [f32; 2] {
        let target = [self.corr[0] + self.pending_corr[0], self.corr[1] + self.pending_corr[1]];
        let Some(first) = self.corr_history.front() else { return target };
        let Some(last) = self.corr_history.back() else { return target };
        if t <= first.0 {
            return first.1;
        }
        if t >= last.0 {
            return target;
        }
        let i = self.corr_history.partition_point(|(at, _)| *at <= t).max(1);
        let (a, b) = (self.corr_history[i - 1], self.corr_history[i]);
        let k = if b.0 > a.0 { ((t - a.0) / (b.0 - a.0)) as f32 } else { 0.0 };
        [a.1[0] + (b.1[0] - a.1[0]) * k, a.1[1] + (b.1[1] - a.1[1]) * k]
    }

    /// Updates horizontal/vertical sensitivity from one optical interval using Huber-weighted RLS.
    fn update_sensitivity(&mut self, counts: [f32; 2], opt_delta: [f32; 2]) -> bool {
        let (mx, my) = (counts[0], counts[1]);
        let (oy, op) = (opt_delta[0], opt_delta[1]);
        let mut updated = false;

        // Horizontal axis: -oy / mx should equal rad_per_count_x.
        // Require a real turn (>= 8 counts and >= 0.46 deg optical) so micro-jitter never corrupts sensitivity.
        let use_x = mx.abs() >= 8.0 && oy.abs() >= 0.008 && (-oy * mx) > 0.0;
        // Vertical axis: (sy * op) / my should equal rad_per_count_y.
        let sy = if self.cal.invert_y { 1.0f32 } else { -1.0f32 };
        let use_y = my.abs() >= 8.0 && op.abs() >= 0.008 && (sy * op * my) > 0.0;

        if !use_x && !use_y {
            // Check if invert_y is flipped (only when registry did not explicitly specify invert_y).
            if self.config.invert_y.is_none() && my.abs() >= 12.0 && op.abs() >= 0.006 && (sy * op * my) < 0.0 {
                self.rls_ym = 0.9 * self.rls_ym + (my as f64) * (my as f64);
                self.rls_yo = 0.9 * self.rls_yo + (my as f64) * ((sy * op) as f64);
                if self.rls_ym > 400.0 && self.rls_yo < -0.5 * self.rls_ym * (MIN_DEG_PER_COUNT as f64).to_radians() {
                    self.cal.invert_y = !self.cal.invert_y;
                    self.rls_ym = 0.0;
                    self.rls_yo = 0.0;
                    self.cal_generation += 1;
                    return true;
                }
            }
            return false;
        }

        let current_rpc = self.deg_per_count_x().to_radians();
        let nom_dpc = DEFAULT_BASE_DEG_PER_COUNT * self.config.effective_sensitivity();
        let decay = 0.95f64;
        if use_x {
            let ratio_deg = (-oy / mx).to_degrees();
            if (0.25..=3.5).contains(&(ratio_deg / nom_dpc)) && (MIN_DEG_PER_COUNT..=MAX_DEG_PER_COUNT).contains(&ratio_deg) {
                let resid = (oy + mx * current_rpc).abs();
                // During bootstrap (<6 samples) accept large initial mismatch; once warmed up, Huber-damp outliers.
                let w = if self.cal.sens_samples < 6 { 1.0 } else { (0.015 / resid.max(1e-6)).min(1.0) } as f64;
                self.rls_mm = self.rls_mm * decay + w * (mx as f64) * (mx as f64);
                self.rls_mo = self.rls_mo * decay + w * (mx as f64) * (-oy as f64);
                self.cal.sens_samples = self.cal.sens_samples.saturating_add(1);
                updated = true;
            }
        }
        if use_y {
            let ratio_deg = (sy * op / my).to_degrees();
            if (0.25..=3.5).contains(&(ratio_deg / nom_dpc)) && (MIN_DEG_PER_COUNT..=MAX_DEG_PER_COUNT).contains(&ratio_deg) {
                let resid = (op - sy * my * current_rpc * self.cal.y_scale).abs();
                let w = if self.cal.sens_samples < 6 { 1.0 } else { (0.015 / resid.max(1e-6)).min(1.0) } as f64;
                // Also feed Y into shared sensitivity estimate when y_scale ~ 1.0.
                self.rls_mm = self.rls_mm * decay + 0.5 * w * (my as f64) * (my as f64);
                self.rls_mo = self.rls_mo * decay + 0.5 * w * (my as f64) * ((sy * op) as f64 / self.cal.y_scale as f64);
                self.rls_ym = self.rls_ym * decay + w * (my as f64) * (my as f64);
                self.rls_yo = self.rls_yo * decay + w * (my as f64) * ((sy * op) as f64);
                self.cal.sens_samples = self.cal.sens_samples.saturating_add(1);
                updated = true;
            }
        }
        if updated && self.rls_mm > 500.0 && self.cal.sens_samples >= 5 {
            let fitted_rpc = (self.rls_mo / self.rls_mm) as f32;
            let fitted_deg = fitted_rpc.to_degrees();
            if (MIN_DEG_PER_COUNT..=MAX_DEG_PER_COUNT).contains(&fitted_deg) {
                let sens = self.config.effective_sensitivity();
                let new_base = (fitted_deg / sens).clamp(MIN_DEG_PER_COUNT, MAX_DEG_PER_COUNT);
                // Smoothly approach fitted base with per-update step cap so an isolated outlier never yanks it.
                let alpha = if self.cal.sens_samples < 12 { 0.35 } else { 0.12 };
                let prev = self.cal.base_deg_per_count;
                let step = ((new_base - prev) * alpha).clamp(-0.15 * prev, 0.15 * prev);
                self.cal.base_deg_per_count = (prev + step).clamp(MIN_DEG_PER_COUNT, MAX_DEG_PER_COUNT);
                if (self.cal.base_deg_per_count - prev).abs() > 1e-4 {
                    self.cal_generation += 1;
                }
            }
            if self.rls_ym > 1500.0 {
                let fitted_y_deg = (self.rls_yo / self.rls_ym).to_degrees() as f32;
                let cur_x_deg = self.deg_per_count_x();
                if cur_x_deg > 1e-4 {
                    let ratio = (fitted_y_deg / cur_x_deg).clamp(0.5, 2.0);
                    // Only drift y_scale away from 1.0 if consistently >8% different.
                    let target = if (ratio - 1.0).abs() < 0.08 { 1.0 } else { ratio };
                    self.cal.y_scale = self.cal.y_scale * 0.9 + target * 0.1;
                }
            }
        }
        updated
    }

    /// Estimates `game_latency_s` by sweeping candidate lags in `[0, 80] ms` and minimizing
    /// least-squares error between optical deltas and lagged mouse counts.
    /// Updates only when lag is clearly identifiable (starts/stops/reversals produce a sharp minimum).
    fn fit_game_latency(&mut self) -> bool {
        const STEP_MS: usize = 2;
        const STEPS: usize = 41; // 0..=80 ms
        let mut scores = [f64::MAX; STEPS];
        let mut r2s = [0.0f64; STEPS];
        let sy = if self.cal.invert_y { 1.0f64 } else { -1.0f64 };

        for k in 0..STEPS {
            let lag = (k * STEP_MS) as f64 / 1000.0;
            let (mut s_mm, mut s_mo, mut s_oo, mut n) = (0.0f64, 0.0f64, 0.0f64, 0usize);
            for obs in &self.cal_obs {
                let Some(c) = self.raw_counts_between(obs.t0, obs.t1, lag) else { continue };
                let (mx, my) = (c[0] as f64, c[1] as f64);
                let (oy, op) = (-obs.opt_dyaw as f64, sy * obs.opt_dpitch as f64);
                s_mm += mx * mx + my * my;
                s_mo += mx * oy + my * op;
                s_oo += oy * oy + op * op;
                n += 1;
            }
            if n < 10 || s_mm < 200.0 || s_oo < 1e-4 || s_mo <= 0.0 {
                continue;
            }
            let scale = s_mo / s_mm;
            let scale_deg = scale.to_degrees() as f32;
            if !(MIN_DEG_PER_COUNT..=MAX_DEG_PER_COUNT).contains(&scale_deg) {
                continue;
            }
            // Sum of squared residuals: s_oo - s_mo^2 / s_mm
            let sse = (s_oo - s_mo * scale).max(0.0);
            scores[k] = sse / s_oo;
            r2s[k] = (1.0 - scores[k]).clamp(0.0, 1.0);
        }

        let mut valid: Vec<f64> = scores.iter().copied().filter(|s| s.is_finite() && *s < 1.0).collect();
        if valid.len() < 10 {
            return false;
        }
        valid.sort_by(f64::total_cmp);
        let median_err = valid[valid.len() / 2];
        let (best_k, best_err) = scores
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, e)| (i, *e))
            .unwrap_or((0, 1.0));
        let best_r2 = r2s[best_k];

        // Require high correlation (R² >= 0.85) AND clear identifiability (sharp valley vs median lag),
        // so constant-velocity stretches never pull lag randomly.
        if best_r2 < 0.85 || median_err - best_err < 0.002 || best_err > 0.75 * median_err {
            return false;
        }

        // Parabolic sub-step refinement when the minimum is interior.
        let frac = if best_k > 0 && best_k + 1 < STEPS && scores[best_k - 1] < 1.0 && scores[best_k + 1] < 1.0 {
            let denom = scores[best_k - 1] + scores[best_k + 1] - 2.0 * scores[best_k];
            if denom > 1e-9 {
                (0.5 * (scores[best_k - 1] - scores[best_k + 1]) / denom).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };
        let lag_est = (((best_k as f64 + frac) * STEP_MS as f64) / 1000.0).clamp(MIN_GAME_LATENCY_S, MAX_GAME_LATENCY_S);
        let alpha = if self.cal.lag_samples < 3 { 0.4 } else { 0.15 };
        let prev = self.cal.game_latency_s;
        self.cal.game_latency_s = (prev + (lag_est - prev) * alpha).clamp(MIN_GAME_LATENCY_S, MAX_GAME_LATENCY_S);
        self.cal.lag_samples = self.cal.lag_samples.saturating_add(1);
        self.cal.last_r2 = best_r2 as f32;
        if (self.cal.game_latency_s - prev).abs() > 0.0005 {
            self.cal_generation += 1;
        }
        // Only promote to a persistable `last_fit` once two independent clean reversing windows
        // agree on both sensitivity and game latency with low residual error.
        let mut signs = [[false; 2]; 2];
        let (mut residual, mut energy) = (0.0f32, 0.0f32);
        for obs in &self.cal_obs {
            let Some([x, y]) = self.raw_counts_between(obs.t0, obs.t1, self.cal.game_latency_s) else { continue };
            let measured = [obs.opt_dyaw, obs.opt_dpitch];
            let predicted = [-x * self.deg_per_count_x().to_radians(), sy as f32 * y * self.deg_per_count_y().to_radians()];
            for axis in 0..2 {
                if predicted[axis].abs() > 0.01 {
                    signs[axis][usize::from(predicted[axis] > 0.0)] = true;
                }
                residual += (predicted[axis] - measured[axis]).powi(2);
                energy += measured[axis].powi(2);
            }
        }
        if signs.contains(&[true, true]) && energy > 0.0 && residual < 0.05 * energy && self.cal.valid_for_restart() {
            let t = self.cal_obs.back().expect("cal_obs non-empty").t1;
            let mut candidate = self.cal;
            if !signs[1].iter().all(|s| *s) {
                candidate.y_scale = 1.0;
                candidate.invert_y = self.config.invert_y.unwrap_or(false);
            }
            candidate.fov_v_deg = self.config.effective_fov_deg().unwrap_or(FOV_DEFAULT_DEG);
            match self.candidate_fit {
                Some((since, prev_fit))
                    if (candidate.base_deg_per_count / prev_fit.base_deg_per_count - 1.0).abs() <= 0.08
                        && (candidate.game_latency_s - prev_fit.game_latency_s).abs() <= 0.008
                        && candidate.invert_y == prev_fit.invert_y
                        && (candidate.y_scale - prev_fit.y_scale).abs() <= 0.1 =>
                {
                    // Independent evidence: none of the first window's observations remain in this fit.
                    if t - since > HISTORY_S && self.cal_obs.front().is_some_and(|o| o.t0 > since) {
                        self.last_fit = Some(candidate);
                        self.cal_generation += 1;
                        self.candidate_fit = Some((t, candidate));
                    }
                }
                _ => self.candidate_fit = Some((t, candidate)),
            }
        }
        true
    }
}

/// Clips a floating-point cover rectangle `[cx - w/2, cy - h/2, w, h]` against a client viewport
/// `[0, 0, client_w, client_h]`.
///
/// Returns `Some((dst_x, dst_y, src_x, src_y, vis_w, vis_h))` when at least `MIN_VISIBLE_PX` of
/// the cover lies inside the viewport, or `None` when completely off-screen.
pub const MIN_VISIBLE_PX: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClippedRect {
    /// Top-left destination position in client pixels.
    pub dst: [i32; 2],
    /// Source offset inside the cover's full bitmap.
    pub src: [u32; 2],
    /// Visible clipped width and height (pixels).
    pub size: [u32; 2],
    /// True when any edge of the cover was clipped against the viewport.
    pub clipped: bool,
}

pub fn clip_cover_to_client(centre: [f32; 2], cover_px: [u32; 2], client: [u32; 2]) -> Option<ClippedRect> {
    if cover_px[0] == 0 || cover_px[1] == 0 || client[0] == 0 || client[1] == 0 {
        return None;
    }
    if !centre[0].is_finite() || !centre[1].is_finite() {
        return None;
    }
    let left = (centre[0] - cover_px[0] as f32 * 0.5).round() as i32;
    let top = (centre[1] - cover_px[1] as f32 * 0.5).round() as i32;
    let right = left.saturating_add(cover_px[0] as i32);
    let bottom = top.saturating_add(cover_px[1] as i32);

    let cw = client[0] as i32;
    let ch = client[1] as i32;

    let vl = left.max(0);
    let vt = top.max(0);
    let vr = right.min(cw);
    let vb = bottom.min(ch);

    if vr <= vl || vb <= vt {
        return None;
    }
    let vw = (vr - vl) as u32;
    let vh = (vb - vt) as u32;
    if vw < MIN_VISIBLE_PX || vh < MIN_VISIBLE_PX {
        return None;
    }
    let src = [(vl - left) as u32, (vt - top) as u32];
    let clipped = vl != left || vt != top || vr != right || vb != bottom;
    Some(ClippedRect { dst: [vl, vt], src, size: [vw, vh], clipped })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view_track::Lens;

    #[test]
    fn review_walking_one_way_and_gate_transitions_cannot_confirm_but_two_independent_reversing_motions_do() {
        // 1) Walking parallax must neither alter calibration nor confirm persistence.
        let mut walk_f = MouseViewFusion::new(Default::default(), None);
        let seed = walk_f.calibration();
        for n in 1..360 {
            let t = f64::from(n) / 60.0;
            let sign = if n % 50 < 25 { 1 } else { -1 };
            walk_f.walked_at(t);
            walk_f.push_mouse(t, sign * 18, 0, GateState::OPEN);
            walk_f.on_optical(t - 1.0 / 60.0, t, [-0.08 * sign as f32, 0.0], true, None);
            walk_f.tick_blend(t, 1.0 / 60.0);
        }
        assert_eq!(walk_f.calibration(), seed);
        assert!(walk_f.confirmed_calibration().is_none());

        // 2) One-way moving texture (always turning right, never reversing) must not confirm persistence.
        let mut oneway = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            None,
        );
        for n in 1..600 {
            let t = f64::from(n) / 60.0;
            let dx = if (n / 15) % 2 == 0 { 16 } else { 0 };
            oneway.push_mouse(t, dx, 0, GateState::OPEN);
            oneway.on_optical(t - 1.0 / 60.0, t, [-dx as f32 * 0.18_f32.to_radians(), 0.0], true, None);
            oneway.tick_blend(t, 1.0 / 60.0);
        }
        assert!(oneway.confirmed_calibration().is_none(), "one-way motion must not confirm calibration");

        // 3) Intervals crossing a closed gate are excluded from raw_counts_between.
        let mut gated = MouseViewFusion::new(Default::default(), None);
        gated.push_mouse(1.00, 10, 0, GateState::OPEN);
        gated.push_mouse(1.02, 10, 0, GateState { vrchat_menu_open: true, ..GateState::OPEN });
        gated.push_mouse(1.04, 10, 0, GateState::OPEN);
        assert!(gated.raw_counts_between(1.00, 1.04, 0.0).is_none());

        // 4) Two independent clean reversing motions (> HISTORY_S apart) confirm calibration for persistence.
        let true_dpc = 0.22f32;
        let true_lag = 0.020f64;
        let mut clean = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            None,
        );
        let angle_at = |t: f64| -> f64 {
            let burst = |local: f64| -> f64 {
                if !(0.0..2.4).contains(&local) {
                    0.0
                } else {
                    0.32 * (std::f64::consts::TAU * local / 0.8).sin() + 0.14 * (std::f64::consts::TAU * local / 0.35).sin()
                }
            };
            burst(t - 0.2) + burst(t - 7.0)
        };
        let mut prev_mx = 0.0f64;
        let mut prev_oy = 0.0f64;
        for step in 0..=1200 {
            let t = step as f64 / 120.0;
            let yaw = angle_at(t);
            let target_mx = -yaw.to_degrees() / true_dpc as f64;
            let dx = (target_mx - prev_mx).round() as i32;
            prev_mx += dx as f64;
            clean.push_mouse(t, dx, 0, GateState::OPEN);
            clean.tick_blend(t, 1.0 / 120.0);
            if step >= 2 && step % 2 == 0 {
                let t_prev = (step - 2) as f64 / 120.0;
                let oy = angle_at((t - true_lag).max(0.0));
                clean.on_optical(t_prev, t, [(oy - prev_oy) as f32, 0.0], true, Some(60.0));
                prev_oy = oy;
            }
        }
        let confirmed = clean.confirmed_calibration().expect("two independent clean reversing motions must confirm");
        assert!(confirmed.valid_for_restart());
        assert!((confirmed.base_deg_per_count - true_dpc).abs() < 0.02, "confirmed dpc={}", confirmed.base_deg_per_count);
        assert!((confirmed.game_latency_s - true_lag).abs() < 0.006, "confirmed lag_ms={}", confirmed.game_latency_s * 1000.0);
    }

    #[test]
    fn review_unconsumed_mouse_burst_recovers_its_original_board_position() {
        let mut f = MouseViewFusion::new(Default::default(), None);
        let lens = Lens::new([960, 540], 45.0);
        let board = lens.direction(&Pose::default().rows(), [480.0, 270.0]);
        for i in 0..120 {
            let t = i as f64 / 60.0;
            if (10..16).contains(&i) { f.push_mouse(t, 12, 0, GateState::OPEN); }
            if i > 0 { f.on_optical(t - 1.0 / 60.0, t, [0.0; 2], true, None); }
            f.tick_blend(t, 1.0 / 60.0);
        }
        let x = lens.project(&f.current_pose().rows(), board).unwrap()[0];
        assert!((x - 480.0).abs() < 2.0, "stationary board returned to {x}");
    }

    #[test]
    fn review_suppressed_burst_and_gain_change_leave_zero_residual() {
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(45.0) },
            Some(CalibrationState { base_deg_per_count: 0.25, game_latency_s: 0.016, ..Default::default() }),
        );
        let lens = Lens::new([960, 540], 45.0);
        let board = lens.direction(&Pose::default().rows(), [480.0, 270.0]);
        // Large burst (> 0.05 rad/frame) triggers optical suppression AND changes sensitivity mid-flight.
        for i in 0..150 {
            let t = i as f64 / 60.0;
            if (10..20).contains(&i) {
                f.push_mouse(t, 20, 0, GateState::OPEN);
            }
            if i == 15 {
                f.cal.base_deg_per_count = 0.12;
                f.cal.game_latency_s = 0.040;
            }
            if i > 0 {
                f.on_optical(t - 1.0 / 60.0, t, [0.0; 2], true, None);
            }
            f.tick_blend(t, 1.0 / 60.0);
        }
        let x = lens.project(&f.current_pose().rows(), board).unwrap()[0];
        assert!((x - 480.0).abs() < 1.0, "board left offset at {x}");
    }

    #[test]
    fn review_pose_at_frame_uses_reconciled_target_during_pending_recovery() {
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(45.0) },
            Some(CalibrationState { base_deg_per_count: 0.20, game_latency_s: 0.0, ..Default::default() }),
        );
        // Unconsumed mouse burst moves mouse_pose by -10 deg while optical confirms zero rotation.
        f.push_mouse(1.00, 0, 0, GateState::OPEN);
        f.push_mouse(1.02, 50, 0, GateState::OPEN);
        f.on_optical(1.00, 1.02, [0.0, 0.0], true, None);
        // Even before tick_blend finishes unwinding pending_corr, pose_at_frame (used by OCR anchoring)
        // must report the reconciled pose (~0 deg), not the transient -10 deg offset.
        let anchored = f.pose_at_frame(1.02, 1.02);
        assert!(anchored.yaw.abs().to_degrees() < 0.2, "OCR anchor pose corrupted by pending_corr: {:.2} deg", anchored.yaw.to_degrees());
    }

    #[test]
    fn review_frozen_capture_stops_requesting_display_rate() {
        let mut f = MouseViewFusion::new(Default::default(), None);
        f.on_optical(1.0, 1.02, [0.03, 0.0], true, None);
        for i in 0..60 { f.tick_blend(1.02 + i as f64 / 60.0, 1.0 / 60.0); }
        assert!(!f.is_active(2.1));
        // A fresh mouse packet immediately wakes activity again.
        assert!(f.push_mouse(2.12, 4, 0, GateState::OPEN));
        assert!(f.is_active(2.13));
    }

    #[test]
    fn counts_to_radians_handles_signs_sensitivity_and_inversion() {
        // Mouse right (+100) turns right (-yaw); mouse up (-50) pitches up (+pitch).
        let [dyaw, dpitch] = counts_to_radians(100, -50, 0.2, 0.2, false);
        assert!((dyaw - (-20.0_f32.to_radians())).abs() < 1e-5);
        assert!((dpitch - (10.0_f32.to_radians())).abs() < 1e-5);
        // Inverted Y flips pitch sign only.
        let [dyaw_i, dpitch_i] = counts_to_radians(100, -50, 0.2, 0.2, true);
        assert!((dyaw_i - dyaw).abs() < 1e-6);
        assert!((dpitch_i + dpitch).abs() < 1e-6);
    }

    #[test]
    fn reprojection_round_trips_after_mouse_rotation() {
        let lens = Lens::new([1920, 1080], 60.0);
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: 0.1, game_latency_s: 0.0, ..Default::default() }),
        );
        // Read a pixel at (960, 540) at pose 0, anchor it as a world direction.
        let p0 = f.pose_for_present(0.0, 0.0);
        let dir = lens.direction(&p0.rows(), [960.0, 540.0]);
        // Turn right 150 counts (15 deg) and up 50 counts (5 deg).
        f.push_mouse(0.01, 150, -50, GateState::OPEN);
        let p1 = f.pose_for_present(0.01, 0.01);
        assert!((p1.yaw.to_degrees() + 15.0).abs() < 1e-3);
        assert!((p1.pitch.to_degrees() - 5.0).abs() < 1e-3);
        let proj = lens.project(&p1.rows(), dir).expect("still in view");
        // Turning right moves a straight-ahead anchor LEFT; pitching up moves it DOWN.
        assert!(proj[0] < 960.0 - 200.0 && proj[1] > 540.0 + 60.0, "proj={proj:?}");
        // Turn back by the exact opposite counts -> lands on (960, 540) again!
        f.push_mouse(0.02, -150, 50, GateState::OPEN);
        let p2 = f.pose_for_present(0.02, 0.02);
        let back = lens.project(&p2.rows(), dir).expect("back in centre");
        assert!((back[0] - 960.0).abs() < 0.05 && (back[1] - 540.0).abs() < 0.05, "round-trip {back:?}");
    }

    #[test]
    fn pitch_clamps_without_dead_travel_when_reversing() {
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: 0.5, game_latency_s: 0.0, ..Default::default() }),
        );
        // Push way past +90 degrees (500 counts * 0.5 deg = 250 deg up).
        f.push_mouse(0.01, 0, -500, GateState::OPEN);
        assert!((f.current_pose().pitch - PITCH_CLAMP).abs() < 1e-4, "clamped at top");
        // Immediately pulling down 20 counts (10 deg) must move pitch down 10 deg right away, not eat dead travel.
        f.push_mouse(0.02, 0, 20, GateState::OPEN);
        let expected = PITCH_CLAMP - 10.0_f32.to_radians();
        assert!((f.current_pose().pitch - expected).abs() < 1e-3, "got {}, expected {expected}", f.current_pose().pitch);
    }

    #[test]
    fn gating_blocks_every_non_look_state() {
        assert!(GateState::OPEN.allows_mouse());
        let blocked = [
            GateState { vrchat_foreground: false, ..GateState::OPEN },
            GateState { cursor_hidden: false, ..GateState::OPEN },
            GateState { cursor_clipped: false, ..GateState::OPEN }, // Quick Menu / Main Menu / Chatbox / free cursor
            GateState { vrchat_menu_open: true, ..GateState::OPEN }, // Action Wheel / Quick Menu
            GateState { n4n0_menu_open: true, ..GateState::OPEN },   // N4N0 overlay menu / typing
            GateState { alt_held: true, ..GateState::OPEN },         // Alt held
            GateState { camera_panel: true, ..GateState::OPEN },     // Camera viewfinder translate
        ];
        let mut f = MouseViewFusion::new(VrchatInputConfig::default(), None);
        for (i, gate) in blocked.iter().enumerate() {
            assert!(!gate.allows_mouse(), "case {i} must block");
            assert!(!f.push_mouse(0.01 * (i + 1) as f64, 200, -100, *gate));
            assert_eq!(f.current_pose(), Pose::default(), "case {i} moved pose");
        }
        // Once gate opens again, mouse counts immediately take effect.
        assert!(f.push_mouse(0.20, 50, 0, GateState::OPEN));
        assert!(f.current_pose().yaw < -0.05);
    }

    #[test]
    fn drift_correction_blends_smoothly_and_never_jumps() {
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: 0.15, game_latency_s: 0.0, ..Default::default() }),
        );
        // Mouse moves 10 counts -> -1.5 deg yaw; optical disagrees by +6 deg (drift).
        f.push_mouse(0.0, 0, 0, GateState::OPEN);
        f.push_mouse(0.016, 10, 0, GateState::OPEN);
        let opt_delta = [-1.5_f32.to_radians() + 6.0_f32.to_radians(), 0.0];
        f.on_optical(0.0, 0.016, opt_delta, true, None);
        // Step frame-by-frame at 120 Hz: no single step may jump by more than 0.6 degrees.
        let mut prev = f.current_pose().yaw;
        let mut max_step_deg = 0.0f32;
        for k in 1..=60 {
            let t = 0.016 + k as f64 * (1.0 / 120.0);
            f.tick_blend(t, 1.0 / 120.0);
            let now = f.current_pose().yaw;
            max_step_deg = max_step_deg.max((now - prev).abs().to_degrees());
            prev = now;
        }
        assert!(max_step_deg < 0.65, "drift correction jumped {max_step_deg:.3} deg in one 120Hz frame");
        assert!(f.applied_correction()[0] > 1.0_f32.to_radians(), "drift was smoothly applied: {:?}", f.applied_correction());
    }

    #[test]
    fn calibrates_sensitivity_and_game_latency_from_optical_frames() {
        // True sensitivity = 0.24 deg/count, true game latency = 24 ms; start wrong (0.12 deg/count, 4 ms).
        let true_dpc = 0.24f32;
        let true_lag = 0.024f64;
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: 0.12, game_latency_s: 0.004, ..Default::default() }),
        );
        // Simulate 2.5 seconds at 120 Hz mouse + 60 Hz optical with starts, stops, and direction reversals.
        let angle_at = |t: f64| -> (f64, f64) {
            if t < 0.2 {
                (0.0, 0.0)
            } else {
                let s = t - 0.2;
                let yaw = 0.35 * (2.0 * std::f64::consts::PI * s / 0.8).sin() + 0.15 * (2.0 * std::f64::consts::PI * s / 0.35).sin();
                let pitch = 0.12 * (2.0 * std::f64::consts::PI * s / 0.6).sin();
                (yaw, pitch)
            }
        };
        let (mut prev_mx, mut prev_my) = (0.0f64, 0.0f64);
        let (mut prev_opt_yaw, mut prev_opt_pitch) = (0.0f64, 0.0f64);
        for step in 0..=300 {
            let t = step as f64 / 120.0;
            let (yaw, pitch) = angle_at(t);
            let target_mx = -yaw.to_degrees() / true_dpc as f64;
            let target_my = -pitch.to_degrees() / true_dpc as f64;
            let dx = (target_mx - prev_mx).round() as i32;
            let dy = (target_my - prev_my).round() as i32;
            prev_mx += dx as f64;
            prev_my += dy as f64;
            f.push_mouse(t, dx, dy, GateState::OPEN);
            f.tick_blend(t, 1.0 / 120.0);
            if step >= 2 && step % 2 == 0 {
                let t_prev = (step - 2) as f64 / 120.0;
                // Optical frame at `t` shows the game angle from `t - true_lag`.
                let (oy, op) = angle_at((t - true_lag).max(0.0));
                let opt_delta = [(oy - prev_opt_yaw) as f32, (op - prev_opt_pitch) as f32];
                prev_opt_yaw = oy;
                prev_opt_pitch = op;
                f.on_optical(t_prev, t, opt_delta, true, Some(60.0));
            }
        }
        let cal = f.calibration();
        assert!((cal.base_deg_per_count - true_dpc).abs() < 0.015, "sensitivity calibrated to {:.4} (true {true_dpc})", cal.base_deg_per_count);
        assert!((cal.game_latency_s - true_lag).abs() < 0.005, "latency calibrated to {:.1} ms (true {:.1} ms)", cal.game_latency_s * 1000.0, true_lag * 1000.0);
    }

    #[test]
    fn latency_delay_prevents_overlay_from_leading_game() {
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: 0.1, game_latency_s: 0.024, ..Default::default() }),
        );
        // Constant turn: 10 counts every 4 ms (= 250 deg/s).
        for k in 0..=20 {
            let t = k as f64 * 0.004;
            f.push_mouse(t, if k == 0 { 0 } else { 10 }, 0, GateState::OPEN);
        }
        // Now is t = 0.080 s (200 counts = -20 deg). Next display refresh is t_present = 0.088 s.
        // Game image at t_present = 0.088 s shows mouse from 0.088 - 0.024 = 0.064 s (160 counts = -16 deg).
        let p = f.pose_for_present(0.080, 0.088);
        assert!((p.yaw.to_degrees() - (-16.0)).abs() < 0.2, "got {:.2} deg, expected -16.0 deg (game-matched, not leading)", p.yaw.to_degrees());
    }

    #[test]
    fn non_mouse_turn_is_followed_by_optical() {
        let mut f = MouseViewFusion::new(VrchatInputConfig::default(), None);
        // Mouse never moves (e.g. Q/E keyboard comfort turn or gamepad stick).
        let mut t = 0.0;
        for _ in 0..30 {
            let next = t + 1.0 / 60.0;
            f.on_optical(t, next, [-0.03, 0.0], true, None);
            f.tick_blend(next, 1.0 / 60.0);
            t = next;
        }
        // Total turn = -0.90 rad; fused pose follows closely without needing any mouse deltas.
        assert!((f.current_pose().yaw - (-0.90)).abs() < 0.12, "non-mouse turn followed: {}", f.current_pose().yaw);
    }

    #[test]
    fn clip_cover_clips_at_edges_instead_of_dropping() {
        // Fully inside
        let inside = clip_cover_to_client([500.0, 300.0], [200, 40], [1920, 1080]).unwrap();
        assert!(!inside.clipped && inside.dst == [400, 280] && inside.src == [0, 0] && inside.size == [200, 40]);
        // Anchor is off the left edge (centre x = -40), yet 60 px of the 200 px cover is still on screen!
        let left_clip = clip_cover_to_client([-40.0, 300.0], [200, 40], [1920, 1080]).unwrap();
        assert!(left_clip.clipped);
        assert_eq!(left_clip.dst, [0, 280]);
        assert_eq!(left_clip.src, [140, 0]);
        assert_eq!(left_clip.size, [60, 40]);
        // Partially off bottom-right
        let br_clip = clip_cover_to_client([1900.0, 1070.0], [200, 40], [1920, 1080]).unwrap();
        assert!(br_clip.clipped);
        assert_eq!(br_clip.dst, [1800, 1050]);
        assert_eq!(br_clip.src, [0, 0]);
        assert_eq!(br_clip.size, [120, 30]);
        // Completely off screen
        assert!(clip_cover_to_client([-120.0, 300.0], [200, 40], [1920, 1080]).is_none());
    }

    #[test]
    fn slow_pan_with_fractional_counts_has_zero_rectifier_drift() {
        // Regression test: slow pan (9 deg/s yaw, 3 deg/s pitch) where individual frames alternate 0 and 1
        // counts must not flip-flop between DRIFT_GAIN and NON_MOUSE_GAIN and accumulate bias.
        let dpc = 0.18f32;
        let lag = 0.016f64;
        let mut f = MouseViewFusion::new(
            VrchatInputConfig { mouse_sensitivity: Some(1.0), invert_y: Some(false), fov_v_deg: Some(60.0) },
            Some(CalibrationState { base_deg_per_count: dpc, game_latency_s: lag, ..Default::default() }),
        );
        let angle_at = |t: f64| -> (f64, f64) {
            let yaw = 6.0_f64.to_radians() * (2.0 * std::f64::consts::PI * t / 4.0).sin();
            let pitch = -2.0_f64.to_radians() * (4.0 * std::f64::consts::PI * t / 4.0).sin();
            (yaw, pitch)
        };
        let (mut rx, mut ry) = (0.0f64, 0.0f64);
        let (mut prev_y, mut prev_p) = (0.0f64, 0.0f64);
        let (mut prev_opt_y, mut prev_opt_p) = (0.0f64, 0.0f64);
        let mut max_err_deg = 0.0f32;
        for frame in 0..=240 {
            let t = frame as f64 / 60.0;
            let (ty, tp) = angle_at(t);
            let dy_deg = (ty - prev_y).to_degrees();
            let dp_deg = (tp - prev_p).to_degrees();
            rx += -dy_deg / dpc as f64;
            ry += -dp_deg / dpc as f64;
            let dx = rx.round() as i32;
            let dy = ry.round() as i32;
            rx -= dx as f64;
            ry -= dy as f64;
            f.push_mouse(t - lag, dx, dy, GateState::OPEN);
            prev_y = ty;
            prev_p = tp;
            if frame > 0 {
                let (oy, op) = angle_at(t);
                let opt_d = [(oy - prev_opt_y) as f32, (op - prev_opt_p) as f32];
                f.on_optical((frame - 1) as f64 / 60.0, t, opt_d, true, None);
                prev_opt_y = oy;
                prev_opt_p = op;
            }
            f.tick_blend(t, 1.0 / 60.0);
            let p = f.pose_for_present(t, t);
            let err_deg = (p.yaw - ty as f32).hypot(p.pitch - tp as f32).to_degrees();
            max_err_deg = max_err_deg.max(err_deg);
        }
        assert!(max_err_deg < 0.35, "slow pan drifted {max_err_deg:.2} deg");
        let end = f.pose_for_present(4.0, 4.0);
        assert!(end.pitch.to_degrees().abs() < 0.25, "pitch failed to return to zero: {:.2} deg", end.pitch.to_degrees());
    }
}
