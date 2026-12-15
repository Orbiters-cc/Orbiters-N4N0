//! Sequence-based OSC carry driver imitating VRChat menu controls: ordered steps with minimum hold times,
//! read-back condition waits, bounded retries, final verification, user-takeover abort, and neutral rollback.

use super::trace::{TraceEvent, TraceKind, TraceParam};
use super::{osc_as_f32, PosePlan, ScheduledMessage};
use orbiters_core::osc::OscValue;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// Grace period after the final step to allow the last VRChat echo to arrive before failing verification.
const VERIFY_GRACE_MS: u64 = 450;
const LOAD_WATCH: Duration = Duration::from_millis(800);
/// Window during which an incoming OSC echo matching our own write is treated as our echo, not manual input.
const ECHO_WINDOW: Duration = Duration::from_millis(2000);

/// A read-back condition that VRChat's echoed OSC parameter state should satisfy.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadbackCond {
    /// Parameter equals `value` (for floats, within `tol`).
    Equals { param: String, value: OscValue, tol: f32 },
    /// Any one of the inner conditions is satisfied.
    AnyOf(Vec<ReadbackCond>),
}

impl ReadbackCond {
    pub fn eq_int(param: impl Into<String>, value: i32) -> Self {
        Self::Equals { param: param.into(), value: OscValue::Int(value), tol: 0.0 }
    }

    pub fn eq_bool(param: impl Into<String>, value: bool) -> Self {
        Self::Equals { param: param.into(), value: OscValue::Bool(value), tol: 0.0 }
    }

    pub fn eq_float(param: impl Into<String>, value: f32, tol: f32) -> Self {
        Self::Equals { param: param.into(), value: OscValue::Float(value), tol }
    }

    pub fn is_satisfied(&self, observed: &BTreeMap<String, OscValue>) -> bool {
        match self {
            ReadbackCond::Equals { param, value, tol } => {
                let Some(actual) = observed.get(param) else {
                    return false;
                };
                values_match(actual, value, *tol)
            }
            ReadbackCond::AnyOf(list) => list.iter().any(|c| c.is_satisfied(observed)),
        }
    }
}

pub(crate) fn values_match(actual: &OscValue, expected: &OscValue, tol: f32) -> bool {
    match (actual, expected) {
        (OscValue::Bool(a), OscValue::Bool(b)) => a == b,
        (OscValue::Int(a), OscValue::Int(b)) => a == b,
        (OscValue::Float(a), OscValue::Float(b)) => (a - b).abs() <= tol.max(1e-4),
        (OscValue::Int(a), OscValue::Float(b)) => ((*a as f32) - b).abs() <= tol.max(1e-4),
        (OscValue::Float(a), OscValue::Int(b)) => (a - (*b as f32)).abs() <= tol.max(1e-4),
        (OscValue::Bool(a), OscValue::Int(b)) => (*a as i32) == *b,
        (OscValue::Int(a), OscValue::Bool(b)) => (*a != 0) == *b,
        _ => actual == expected,
    }
}

/// One ordered menu-emulation step emitted by the carry driver.
#[derive(Clone, Debug, PartialEq)]
pub struct CarryStep {
    pub label: String,
    /// OSC writes emitted when this step starts (and re-emitted on retry).
    pub sends: Vec<(String, OscValue)>,
    /// If this step holds a momentary Button or RadialPuppet down, record it here so abort releases it cleanly.
    pub holds_button: Option<(String, OscValue)>,
    /// Minimum duration in ms to hold/settle before moving on (even if read-back echoes immediately).
    pub min_hold_ms: u64,
    /// Optional read-back condition that must be observed before advancing.
    pub expect: Option<ReadbackCond>,
    /// Maximum wait (beyond `min_hold_ms`) for `expect` before retrying.
    pub expect_timeout_ms: u64,
    /// Maximum retries for this step on read-back timeout.
    pub max_retries: u8,
}

/// Terminal outcome emitted once when a carry sequence finishes or fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverOutcome {
    /// Target state verified via read-back.
    Verified { target_system_name: String },
    /// Aborted because the player took over or switched avatars.
    Aborted { reason: String },
    /// Retries or final verification failed; rollback to neutral was initiated (report once as a notice).
    Failed { target_system_name: String, reason: String },
}

/// Output of one [`PosePlayback::step_with_events`] call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriverTick {
    pub messages: Vec<ScheduledMessage>,
    pub outcome: Option<DriverOutcome>,
    pub traces: Vec<TraceEvent>,
}

#[derive(Clone, Debug)]
struct ActiveRun {
    target_system_id: String,
    target_system_name: String,
    pose_id: String,
    exact: bool,
    steps: Vec<CarryStep>,
    verify: Vec<ReadbackCond>,
    rollback: Vec<CarryStep>,
    step_idx: usize,
    step_sent: bool,
    step_started_at: Instant,
    started_at: Instant,
    attempt: u8,
    verify_since: Option<Instant>,
    rolling_back: bool,
    held: Option<(String, OscValue)>,
    emote_param: Option<String>,
    entry_float: Option<f32>,
    entry_radial: Option<f32>,
    stationary_target: bool,
    /// Parameters we sent recently, so their OSC echo is recognised as ours rather than user input.
    sent_recently: BTreeMap<String, (OscValue, Instant)>,
    /// Latest known values on the target avatar (seed + live echoes).
    observed: BTreeMap<String, OscValue>,
    /// Planned parameter names we still intend to write in upcoming steps.
    planned_params: std::collections::BTreeSet<String>,
    /// GoGo Loco's `Go/Pose` on the target, where it says it (see [`PosePlan::pose_flag`]).
    pose_flag: Option<String>,
    /// The target is GoGo Loco, whose controller never leaves a pose for moving.
    gogo: bool,
    /// Re-enter at most once if Local init cleared the first press during load.
    reasserted: bool,
    /// The avatar echoed our selector, then cleared it before we sent the release.
    interrupted_press: bool,
    accepted: bool,
    height: Option<super::PoseHeight>,
    /// Persistent choices are committed only in the same step as successful verification.
    on_success: Vec<(String, OscValue)>,
    /// The press can echo just after release when the receiver batches a frame.
    unacknowledged_press: Option<(String, OscValue)>,
}

impl ActiveRun {
    fn accepted_now(&self) -> bool {
        self.pose_flag.as_ref().is_none_or(|flag| matches!(self.observed.get(flag), Some(OscValue::Bool(true))))
    }

    fn calibrate_height(&mut self) -> Option<()> {
        let Some(scale) = &self.height else { return Some(()) };
        let eye = scale.target_eye?;
        scale.source_eye?;
        let sys = super::Catalog::shipped().system(&self.target_system_id)?;
        let pose = sys.poses.iter().find(|p| p.id == self.pose_id)?;
        let curve = sys.height.as_ref()?;
        let step = &mut self.steps[self.step_idx];
        let high = step.sends.iter().any(|(name, _)| name.ends_with("Go/Height"));
        let (raw, upper, limit) = curve.meters_to_raw(scale.offset_m, self.entry_float.unwrap_or(curve.neutral_raw), pose, eye, high)?;
        if limit.is_some() { return None; }
        for (name, value) in &mut step.sends {
            let v = if name.ends_with("Go/Float") { raw }
                else if name.ends_with("Go/Height") { upper.unwrap_or_default() }
                else { continue };
            *value = OscValue::Float(v);
            for check in self.verify.iter_mut().chain(step.expect.iter_mut()) {
                if let ReadbackCond::Equals { param, value, .. } = check {
                    if param == name { *value = OscValue::Float(v); }
                }
            }
        }
        Some(())
    }
}

/// Executes a planned pose-carry sequence with hold times, read-back waits, retries,
/// verification, abort on user takeover, and neutral rollback on failure.
#[derive(Clone, Debug, Default)]
pub struct PosePlayback {
    run: Option<ActiveRun>,
    /// Release message queued if an active run was aborted while holding a button down.
    pending_release: VecDeque<ScheduledMessage>,
    release_due: Option<Instant>,
    pending_traces: Vec<TraceEvent>,
}

impl PosePlayback {
    /// Starts executing `plan` using `initial_values` as the already-known live values on the target avatar.
    pub fn start_with_values(
        &mut self,
        plan: &PosePlan,
        initial_values: &BTreeMap<String, OscValue>,
        now: Instant,
    ) {
        self.pending_release.clear();
        self.release_due = None;
        let mut steps = if !plan.steps.is_empty() {
            plan.steps.clone()
        } else {
            steps_from_scheduled_messages(&plan.messages)
        };
        if steps.is_empty() {
            self.run = None;
            return;
        }
        let mut on_success = Vec::new();
        if plan.pose_flag.is_some() {
            for step in &mut steps {
                if step.label == "saved_prefs" {
                    step.sends.retain(|(name, value)| {
                        if !name.ends_with("Go/Locomotion") { return true; }
                        on_success.push((name.clone(), value.clone()));
                        false
                    });
                }
                if step.label.starts_with("emote_release_") || step.label == "gogo_float_release" {
                    // A lost zero must never delay another button edge by seconds.
                    step.expect_timeout_ms = 0;
                    step.max_retries = 2;
                }
            }
            steps.retain(|s| !s.sends.is_empty());
        }
        let mut planned_params = std::collections::BTreeSet::new();
        for s in &steps {
            for (p, _) in &s.sends {
                planned_params.insert(p.clone());
            }
        }
        let mut trace = TraceEvent::new(TraceKind::Plan);
        trace.target_system = Some(plan.target_system_id.clone());
        trace.pose_id = Some(plan.target_pose_id.clone());
        trace.exact = Some(plan.exact);
        trace.step = Some(format!("{} steps", steps.len()));
        if let Some(h) = plan.height.as_ref().and_then(|scale| scale.target_eye) {
            trace.params.push(TraceParam::from_osc("EyeHeightAsMeters", &OscValue::Float(h)));
        }
        for name in ["Go/Pose", "Go/PosePlaySpace", "Go/FloatEnd", "Go/Mirror", "Go/Float", "Go/Height"] {
            if let Some(v) = initial_values.get(name) { trace.params.push(TraceParam::from_osc(name, v)); }
        }
        self.pending_traces.push(trace);

        self.run = Some(ActiveRun {
            target_system_id: plan.target_system_id.clone(),
            target_system_name: plan.target_system_name.clone(),
            pose_id: plan.target_pose_id.clone(),
            exact: plan.exact,
            steps,
            verify: plan.verify.clone(),
            rollback: plan.rollback.clone(),
            step_idx: 0,
            step_sent: false,
            step_started_at: now,
            started_at: now,
            attempt: 0,
            verify_since: None,
            rolling_back: false,
            held: None,
            emote_param: plan.emote_param.clone(),
            entry_float: plan.entry_float,
            entry_radial: plan.entry_radial,
            stationary_target: plan.stationary_target,
            sent_recently: BTreeMap::new(),
            observed: initial_values.clone(),
            planned_params,
            pose_flag: plan.pose_flag.clone(),
            gogo: plan.target_system_id.starts_with("gogoloco"),
            reasserted: false,
            interrupted_press: false,
            accepted: false,
            on_success,
            height: plan.height.clone(),
            unacknowledged_press: None,
        });
    }

    /// Convenience starter when no initial value map is supplied.
    pub fn start(&mut self, plan: &PosePlan, now: Instant) {
        self.start_with_values(plan, &BTreeMap::new(), now);
    }

    pub fn is_active(&self) -> bool {
        self.run.is_some() || !self.pending_release.is_empty()
    }

    /// Consume only the first GoGo press. Repeated wakes must not press the button twice.
    pub fn start_ready(&mut self, now: Instant) -> Option<DriverTick> {
        let run = self.run.as_ref()?;
        (run.gogo && run.step_idx == 0 && !run.step_sent && run.steps.first()?.label.starts_with("emote_press_"))
            .then(|| self.step_with_events(now))
    }

    /// In this phase the next possible write is always the release of our own pulse.
    pub fn release_only(&self) -> bool {
        !self.pending_release.is_empty() || self.run.as_ref().is_some_and(|r| {
            r.pose_flag.is_some() && r.held.is_some() && r.steps.get(r.step_idx)
                .is_some_and(|s| s.label.starts_with("emote_press_") || s.label == "gogo_float_press")
        })
    }

    pub fn next_due(&self) -> Option<Instant> {
        if let Some(due) = self.release_due {
            return Some(due);
        }
        let run = self.run.as_ref()?;
        if let Some(vs) = run.verify_since {
            return Some(vs + Duration::from_millis(VERIFY_GRACE_MS));
        }
        let step = run.steps.get(run.step_idx)?;
        if !run.step_sent {
            return Some(run.step_started_at);
        }
        let hold_end = run.step_started_at + Duration::from_millis(step.min_hold_ms);
        if run.rolling_back || self.release_only() {
            return Some(hold_end);
        }
        if step.label.starts_with("emote_release_") && run.pose_flag.is_some()
            && step.expect.as_ref().is_none_or(|c| c.is_satisfied(&run.observed))
            && ((!run.accepted && !run.interrupted_press && !run.reasserted)
                || (run.accepted_now() && run.steps[run.step_idx+1..].iter().all(|s| s.label == "saved_prefs")))
        {
            return Some(hold_end.max(run.started_at + LOAD_WATCH));
        }
        match &step.expect {
            None => Some(hold_end),
            Some(cond) => {
                if cond.is_satisfied(&run.observed) {
                    Some(hold_end)
                } else {
                    Some(hold_end + Duration::from_millis(step.expect_timeout_ms))
                }
            }
        }
    }

    /// Aborts any active sequence. If a momentary button is currently held down by us (and the player didn't
    /// take ownership of that same button), queues one clean release message (`0` or `false`).
    pub fn cancel(&mut self, taken: Option<&str>) {
        self.abort_with_reason(taken, "cancelled", Instant::now());
    }

    fn abort_with_reason(&mut self, taken: Option<&str>, reason: &str, now: Instant) {
        let Some(run) = self.run.take() else {
            return;
        };
        if !run.rolling_back {
            let mut trace = TraceEvent::new(TraceKind::Aborted);
            trace.target_system = Some(run.target_system_id);
            trace.pose_id = Some(run.pose_id);
            trace.reason = Some(reason.to_string());
            self.pending_traces.push(trace);
        }
        if let Some((btn_param, btn_val)) = run.held {
            if taken != Some(btn_param.as_str()) {
                let release_val = match btn_val {
                    OscValue::Bool(_) => OscValue::Bool(false),
                    OscValue::Float(_) => OscValue::Float(0.0),
                    _ => OscValue::Int(0),
                };
                self.pending_release.clear();
                self.pending_release.push_back(ScheduledMessage {
                    delay_ms: 0,
                    param: btn_param,
                    value: release_val,
                });
                self.release_due = Some(now);
            }
        }
    }

    /// Feeds an incoming OSC parameter value from VRChat into the active driver.
    /// Updates read-back state and aborts immediately if the player took manual control.
    pub fn observe(&mut self, name: &str, value: &OscValue) {
        self.observe_at(name, value, Instant::now());
    }

    pub fn observe_at(&mut self, name: &str, value: &OscValue, now: Instant) {
        let Some(run) = self.run.as_mut() else {
            return;
        };
        if name == "EyeHeightAsMeters" {
            if let (Some(height), Some(eye)) = (&mut run.height, osc_as_f32(Some(value)).filter(|&v| v > 0.1 && v < 10.0)) {
                height.target_eye = Some(eye);
            }
            return;
        }
        if let Some(flag) = &run.pose_flag {
            if name == flag || (flag == "Go/Pose" && super::strip_vrcfury_prefix(name) == Some("Go/Pose")) {
                if !matches!(value, OscValue::Bool(_)) { return; }
                run.observed.insert(flag.clone(), value.clone());
                run.accepted |= value.truthy();
                return;
            }
        }
        run.observed.insert(name.to_string(), value.clone());
        if run.rolling_back {
            return;
        }

        // A station exit from the pose has a known cause. It is not a loading reset.
        if run.gogo && value.truthy() && (name == "Seated" || (name == "InStation" && !run.target_system_id.starts_with("gogoloco_1_8_6"))) {
            self.abort_with_reason(None, "entered_station", now);
            return;
        }

        // A release replaces the recent write for this button. Accept one still-outstanding
        // echo of the preceding press until the release echoes or its short transition ends.
        // Another selection always belongs to the wearer.
        if run.unacknowledged_press.as_ref().is_some_and(|(p, _)| p == name) {
            let released = run.sent_recently.get(name).filter(|(v, _)| !v.truthy());
            if !value.truthy() && released.is_some() {
                run.unacknowledged_press = None;
            } else if run.unacknowledged_press.as_ref().is_some_and(|(_, pressed)| values_match(value, pressed, 0.01)) {
                run.unacknowledged_press = None;
                if released.is_some_and(|(_, at)| now.saturating_duration_since(*at) <= Duration::from_millis(200)) {
                    return;
                }
            }
        }

        // Ignore our own recent writes echoing back from VRChat.
        if let Some((sent_val, sent_at)) = run.sent_recently.get(name) {
            if now.saturating_duration_since(*sent_at) <= ECHO_WINDOW
                && values_match(value, sent_val, 0.025)
            {
                return;
            }
        }
        // Ignore the currently held button value echoing back.
        if run.held.as_ref().is_some_and(|(p, v)| p == name && values_match(value, v, 0.01)) {
            return;
        }

        let is_emote = name == "VRCEmote"
            || name == "Go/VRCEmote"
            || run.emote_param.as_deref() == Some(name);
        if is_emote {
            if !value.truthy() {
                // GoGo's initialisation can clear an acknowledged selection before Go/Pose
                // ever turns true. Neither an initial zero nor our release echo qualifies.
                if matches!(value, OscValue::Int(0)) && run.unacknowledged_press.is_none()
                    && run.held.as_ref().is_some_and(|(p, _)| p == name)
                    && run.steps.get(run.step_idx).is_some_and(|s| s.label.starts_with("emote_press_"))
                {
                    run.interrupted_press = true;
                }
                return;
            }
            self.abort_with_reason(Some(name), "user_emote_input", now);
            return;
        }
        if name.ends_with("FloatReapply") || name.ends_with("FloatReset") {
            if !value.truthy() {
                return;
            }
            self.abort_with_reason(Some(name), "user_float_reapply", now);
            return;
        }
        if name == "Go/Float" || name == "Go/Height" || name.ends_with("LocoFloat") || name == "PlaySpace" {
            // Entering a GoGo Loco pose writes its own floor baseline via Float Driver (0.0..=0.255 across all
            // versions, including custom/1.8.3 slots that differ from 1.8.6). Allow that echo before we send height.
            let in_pose_entry = run
                .steps
                .get(run.step_idx)
                .is_some_and(|s| s.label.starts_with("emote_") || s.label == "persistent_prefs");
            if name == "Go/Float"
                && !run.sent_recently.contains_key(name)
                && (in_pose_entry
                    || osc_as_f32(Some(value))
                        .zip(run.entry_float)
                        .is_some_and(|(v, base)| (v - base).abs() < 0.02))
                && osc_as_f32(Some(value)).is_some_and(|v| (-0.01..=0.26).contains(&v))
            {
                return;
            }
            // Entering a GoGo Loco pose or startup init may briefly echo 0.0 or 0.25 before our height step runs.
            if (name == "Go/Float" || name.ends_with("LocoFloat"))
                && osc_as_f32(Some(value)).is_some_and(|v| v.abs() < 0.005 || (v - 0.25).abs() < 0.01)
                && run.step_idx == 0
            {
                return;
            }
            if run.planned_params.contains(name) {
                self.abort_with_reason(None, "user_height_input", now);
            }
            return;
        }
        if name == "Go/PoseRadial" || super::strip_vrcfury_prefix(name) == Some("Go/PoseRadial") {
            // Ignore the controller's known entry value and its startup zero only while held.
            if osc_as_f32(Some(value)).is_some_and(|v| {
                run.entry_radial.is_some_and(|def| (v - def).abs() < 0.02)
                    || (v.abs() < 0.005 && run.held.is_some() && run.step_idx == 0)
            }) {
                return;
            }
            if run.planned_params.contains(name) {
                self.abort_with_reason(None, "user_radial_input", now);
            }
            return;
        }
        if matches!(name, "Go/Stationary" | "LocoFix/Stationary" | "Stationary")
            && run.planned_params.contains(name)
            && value.truthy() != run.stationary_target
        {
            self.abort_with_reason(None, "user_stationary_input", now);
            return;
        }
        // Moving takes nothing over on GoGo Loco: its controller leaves a pose only on a press, its reset, `Go/Pose` off or
        // a station, and in a headset the avatar moves under the head all the time (batch 1216 H1).
        if name == "VelocityMagnitude"
            && !run.gogo
            && !run.stationary_target
            && osc_as_f32(Some(value)).is_some_and(|v| v > 0.25)
        {
            self.abort_with_reason(None, "user_moved", now);
            return;
        }
        if matches!(name, "SittingAnim" | "ResetPose" | "LocoFix/VRPoseMode") && value.truthy() {
            self.abort_with_reason(None, "user_pose_control", now);
        }
    }

    /// Advances the driver and returns only the OSC messages due now (compatibility wrapper).
    pub fn step(&mut self, now: Instant) -> Vec<ScheduledMessage> {
        self.step_with_events(now).messages
    }

    /// Advances the driver at `now`, emitting due OSC messages, traces, and any terminal outcome.
    pub fn step_with_events(&mut self, now: Instant) -> DriverTick {
        let mut tick = DriverTick::default();
        tick.traces.append(&mut self.pending_traces);

        if let Some(due) = self.release_due {
            if due <= now {
                if let Some(msg) = self.pending_release.pop_front() {
                    tick.messages.push(msg);
                }
                self.release_due = if self.pending_release.is_empty() { None } else { Some(now) };
            }
            return tick;
        }

        let Some(run) = self.run.as_mut() else {
            return tick;
        };

        // Start the load watch at the actual first write, even if the worker woke up late.
        if run.step_idx == 0 && !run.step_sent && !run.reasserted && !run.rolling_back {
            run.started_at = now;
        }
        let age = now.saturating_duration_since(run.started_at);
        if run.pose_flag.is_some() && !run.rolling_back {
            let label = run.steps.get(run.step_idx).map_or("", |s| s.label.as_str());
            let entry = label.starts_with("emote_");
            if !entry && !run.accepted_now() {
                // In particular, do not advance from a rejected height hold into saved preferences.
                return self.begin_rollback(now, "pose_refused".into(), tick);
            }
            if age < LOAD_WATCH && (label == "saved_prefs" || label.is_empty()) {
                return tick;
            }
            if !run.step_sent && label == "gogo_float_press" && run.calibrate_height().is_none() {
                return self.begin_rollback(now, "height_unavailable".into(), tick);
            }
        }

        // Final verification phase after all normal steps completed.
        if let Some(verify_since) = run.verify_since {
            let verified = run.verify.iter().all(|c| c.is_satisfied(&run.observed));
            if verified {
                let elapsed_ms = now.saturating_duration_since(run.started_at).as_millis() as u64;
                let mut tr = TraceEvent::new(TraceKind::Verified);
                tr.target_system = Some(run.target_system_id.clone());
                tr.pose_id = Some(run.pose_id.clone());
                tr.exact = Some(run.exact);
                tr.elapsed_ms = Some(elapsed_ms);
                if !run.on_success.is_empty() {
                    let mut commit = TraceEvent::new(TraceKind::StepSend);
                    commit.step = Some("saved_locomotion".into());
                    commit.target_system = Some(run.target_system_id.clone());
                    commit.elapsed_ms = Some(elapsed_ms);
                    for (param, value) in std::mem::take(&mut run.on_success) {
                        commit.params.push(TraceParam::from_osc(&param, &value));
                        tick.messages.push(ScheduledMessage { delay_ms: 0, param, value });
                    }
                    tick.traces.push(commit);
                }
                tick.traces.push(tr);
                tick.outcome = Some(DriverOutcome::Verified {
                    target_system_name: run.target_system_name.clone(),
                });
                self.run = None;
                return tick;
            }
            if now.saturating_duration_since(verify_since) >= Duration::from_millis(VERIFY_GRACE_MS) {
                // The avatar said the pose is not in force, or never said it after the press: two different things.
                let reason = match run.pose_flag.as_ref().map(|flag| run.observed.get(flag)) {
                    Some(Some(said)) if !said.truthy() => "pose_refused",
                    Some(None) => "pose_flag_unseen",
                    _ => "readback_verification_mismatch",
                };
                return self.begin_rollback(now, reason.to_string(), tick);
            }
            return tick;
        }

        let Some(step) = run.steps.get(run.step_idx).cloned() else {
            if run.rolling_back {
                self.run = None;
                return tick;
            }
            run.verify_since = Some(now);
            return self.step_with_events(now);
        };

        if !run.step_sent {
            run.step_sent = true;
            run.step_started_at = now;
            run.held = step.holds_button.clone();
            if run.gogo && run.held.is_some() {
                run.unacknowledged_press.clone_from(&run.held);
            }
            if step.label.starts_with("emote_press_") {
                // What the avatar said of `Go/Pose` before this press says nothing of it: only what it says after.
                if let Some(flag) = &run.pose_flag {
                    run.observed.remove(flag);
                    run.accepted = false;
                    run.interrupted_press = false;
                }
            }
            let mut tr = TraceEvent::new(TraceKind::StepSend);
            tr.target_system = Some(run.target_system_id.clone());
            tr.pose_id = Some(run.pose_id.clone());
            tr.step = Some(step.label.clone());
            if step.label == "gogo_float_press" {
                tr.eye_height_m = run.height.as_ref().and_then(|h| h.target_eye);
            }
            tr.attempt = Some(run.attempt);
            tr.elapsed_ms = Some(now.saturating_duration_since(run.started_at).as_millis() as u64);
            for (p, v) in &step.sends {
                run.sent_recently.insert(p.clone(), (v.clone(), now));
                // VRChat sends a value only when it changes: what it never told us since the switch, it now holds as
                // written (an echo, or a driver of the avatar's overriding it, replaces this as it comes).
                run.observed.entry(p.clone()).or_insert_with(|| v.clone());
                tr.params.push(TraceParam::from_osc(p, v));
                tick.messages.push(ScheduledMessage {
                    delay_ms: 0,
                    param: p.clone(),
                    value: v.clone(),
                });
            }
            tick.traces.push(tr);
            return tick;
        }

        let elapsed_ms = now.saturating_duration_since(run.step_started_at).as_millis() as u64;
        if elapsed_ms < step.min_hold_ms {
            return tick;
        }

        if run.rolling_back {
            run.step_idx += 1;
            run.step_sent = false;
            if run.step_idx >= run.steps.len() {
                self.run = None;
            } else {
                // Immediately send the next rollback step if we're already at its time.
                return self.step_with_events(now);
            }
            return tick;
        }

        let cond_ok = step.expect.as_ref().is_none_or(|c| c.is_satisfied(&run.observed));
        // Release on schedule even when GoGo's Local init already cleared the button. A held press
        // repeated without an intervening release cannot produce another menu edge.
        let press = (step.label.starts_with("emote_press_") || step.label == "gogo_float_press") && run.pose_flag.is_some();
        if cond_ok || press {
            if step.label.starts_with("emote_release_") {
                if let Some(flag) = &run.pose_flag {
                    if !run.accepted_now() {
                        if (run.accepted || run.interrupted_press) && !run.reasserted && age < LOAD_WATCH
                            && run.step_idx > 0 && run.steps[run.step_idx - 1].label.starts_with("emote_press_")
                        {
                            run.reasserted = true;
                            run.step_idx -= 1;
                            run.step_sent = false;
                            run.attempt = 1;
                            return self.step_with_events(now);
                        }
                        // A button echo alone is not acceptance. Never lower a standing avatar or change
                        // its preferences when it has not entered the pose.
                        if !run.accepted && !run.reasserted && age < LOAD_WATCH { return tick; }
                        let reason = if run.accepted || run.reasserted || run.observed.contains_key(flag) { "pose_refused" } else { "pose_flag_unseen" };
                        return self.begin_rollback(now, reason.into(), tick);
                    }
                    // If only preferences remain, stay in the released state to watch for
                    // a late loading reset. A manual press or station change cancels first.
                    if age < LOAD_WATCH && run.steps[run.step_idx+1..].iter().all(|s| s.label == "saved_prefs") {
                        return tick;
                    }
                }
            }
            run.step_idx += 1;
            run.step_sent = false;
            run.attempt = 0;
            if run.step_idx >= run.steps.len() {
                run.verify_since = Some(now);
            }
            let next = self.step_with_events(now);
            tick.messages.extend(next.messages);
            tick.traces.extend(next.traces);
            tick.outcome = next.outcome;
            return tick;
        }

        // Condition not yet satisfied: check timeout.
        if elapsed_ms >= step.min_hold_ms.saturating_add(step.expect_timeout_ms) {
            if run.attempt < step.max_retries {
                run.attempt += 1;
                run.step_started_at = now;
                let mut tr = TraceEvent::new(TraceKind::StepRetry);
                tr.target_system = Some(run.target_system_id.clone());
                tr.pose_id = Some(run.pose_id.clone());
                tr.step = Some(step.label.clone());
                tr.attempt = Some(run.attempt);
                tr.elapsed_ms = Some(now.saturating_duration_since(run.started_at).as_millis() as u64);
                for (p, v) in &step.sends {
                    run.sent_recently.insert(p.clone(), (v.clone(), now));
                    run.observed.entry(p.clone()).or_insert_with(|| v.clone());
                    tr.params.push(TraceParam::from_osc(p, v));
                    tick.messages.push(ScheduledMessage {
                        delay_ms: 0,
                        param: p.clone(),
                        value: v.clone(),
                    });
                }
                tick.traces.push(tr);
                return tick;
            }
            let reason = format!("step_{}_readback_timeout", step.label);
            return self.begin_rollback(now, reason, tick);
        }

        tick
    }

    fn begin_rollback(&mut self, now: Instant, reason: String, mut tick: DriverTick) -> DriverTick {
        let Some(run) = self.run.as_mut() else {
            return tick;
        };
        let target_name = run.target_system_name.clone();
        let mut tr = TraceEvent::new(TraceKind::FailedRollback);
        tr.target_system = Some(run.target_system_id.clone());
        tr.pose_id = Some(run.pose_id.clone());
        tr.elapsed_ms = Some(now.saturating_duration_since(run.started_at).as_millis() as u64);
        tr.reason = Some(reason.clone());
        tick.traces.push(tr);
        tick.outcome = Some(DriverOutcome::Failed {
            target_system_name: target_name,
            reason,
        });

        // What failed is said once; nothing else is undone. The plan's `rollback` (a reset emote, the pose index to 0,
        // stationary off) would stand the player up, and whatever part of the pose did take (the pose without its
        // height, an echo that was only late) is closer to what they had than standing: only a button we hold is let go.
        run.rollback.clear();
        let mut rb_steps: Vec<CarryStep> = Vec::new();
        if let Some((btn_param, btn_val)) = run.held.take() {
            let release_val = match btn_val {
                OscValue::Bool(_) => OscValue::Bool(false),
                OscValue::Float(_) => OscValue::Float(0.0),
                _ => OscValue::Int(0),
            };
            rb_steps.push(CarryStep {
                label: "release_held".into(),
                sends: vec![(btn_param, release_val)],
                holds_button: None,
                min_hold_ms: 50,
                expect: None,
                expect_timeout_ms: 0,
                max_retries: 0,
            });
        }
        if rb_steps.is_empty() {
            self.run = None;
            return tick;
        }
        run.steps = rb_steps;
        run.verify.clear();
        run.verify_since = None;
        run.rolling_back = true;
        run.step_idx = 0;
        run.step_sent = false;
        run.step_started_at = now;
        let next = self.step_with_events(now);
        tick.messages.extend(next.messages);
        tick.traces.extend(next.traces);
        tick
    }
}

/// Converts legacy flat `ScheduledMessage` lists into timed [`CarryStep`] groups.
fn steps_from_scheduled_messages(messages: &[ScheduledMessage]) -> Vec<CarryStep> {
    if messages.is_empty() {
        return Vec::new();
    }
    let mut sorted = messages.to_vec();
    sorted.sort_by_key(|m| m.delay_ms);
    let mut groups: Vec<(u64, Vec<(String, OscValue)>)> = Vec::new();
    for m in sorted {
        if let Some(last) = groups.last_mut().filter(|(d, _)| *d == m.delay_ms) {
            last.1.push((m.param, m.value));
        } else {
            groups.push((m.delay_ms, vec![(m.param, m.value)]));
        }
    }
    let mut steps = Vec::with_capacity(groups.len());
    for (idx, (delay, sends)) in groups.iter().enumerate() {
        let next_delay = groups.get(idx + 1).map(|(d, _)| *d);
        let min_hold_ms = next_delay.map_or(0, |nd| nd.saturating_sub(*delay));
        let holds_button = sends
            .iter()
            .find(|(p, v)| (p == "VRCEmote" || p == "Go/VRCEmote" || p.ends_with("FloatReapply")) && v.truthy())
            .cloned();
        steps.push(CarryStep {
            label: format!("group_{idx}"),
            sends: sends.clone(),
            holds_button,
            min_hold_ms,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        });
    }
    steps
}
