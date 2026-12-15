//! Data-driven locomotion pose engine for carrying avatar pose and vertical position across avatar switches
//! purely over VRChat OSC, with no N4N0 component required on either avatar.
//!
//! All system definitions (detection rules, parameter aliases/types/saved flags, extracted controller state-machine
//! notes, pose clips, variant similarity scores, and height curves) come from `locomotion-systems.json`, shipped
//! with the app.

pub mod driver;
pub mod osc_config;
pub mod trace;

pub use driver::{CarryStep, DriverOutcome, DriverTick, PosePlayback, ReadbackCond};
pub use osc_config::{
    parse_avatar_osc_config, read_avatar_osc_config, read_avatar_osc_config_in, AvatarParamSchema, AvatarSchema,
};
pub use trace::{append_trace, append_trace_to, default_trace_path, TraceEvent, TraceKind, TraceParam};

use orbiters_core::osc::OscValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const SHIPPED_JSON: &str = include_str!("../../locomotion-systems.json");

/// Cover the last normal tree retry at +31.5 s with room for query timeouts.
pub const PARAM_WAIT_TIMEOUT: Duration = Duration::from_secs(45);
/// Default eye height in metres when VRChat has not reported `/avatar/eyeheight` or `EyeHeightAsMeters`.
pub const DEFAULT_EYE_HEIGHT_M: f32 = 1.6;
/// Minimum elapsed time after `/avatar/change` before declaring a confirmed avatar without locomotion unsupported
/// (prevents a transient loading placeholder from wiping a pending carry).
const UNSUPPORTED_SETTLE: Duration = Duration::from_millis(1200);

/// Coarse posture category: matched first when translating poses between different systems.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PoseKind {
    Stand,
    Crouch,
    Prone,
    Sit,
    Lie,
    Kneel,
    Other,
}

impl PoseKind {
    /// Ordered fallback kinds when the target locomotion system has no pose of the exact same kind.
    pub fn fallback_order(self) -> &'static [PoseKind] {
        match self {
            PoseKind::Stand => &[PoseKind::Stand],
            PoseKind::Crouch => &[PoseKind::Crouch, PoseKind::Sit, PoseKind::Kneel, PoseKind::Stand],
            PoseKind::Prone => &[PoseKind::Prone, PoseKind::Lie, PoseKind::Crouch, PoseKind::Sit],
            PoseKind::Sit => &[PoseKind::Sit, PoseKind::Crouch, PoseKind::Kneel, PoseKind::Lie, PoseKind::Stand],
            PoseKind::Lie => &[PoseKind::Lie, PoseKind::Prone, PoseKind::Sit, PoseKind::Crouch],
            PoseKind::Kneel => &[PoseKind::Kneel, PoseKind::Crouch, PoseKind::Sit, PoseKind::Stand],
            PoseKind::Other => &[PoseKind::Other, PoseKind::Stand, PoseKind::Sit],
        }
    }
}

/// Facing / side orientation of a pose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Facing {
    #[default]
    Forward,
    Left,
    Right,
    Up,
    Down,
}

/// Structured limitations / parameters that cannot be kept over OSC.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limitation {
    /// GoGo Loco's pose mirror (`Go/Mirror`) is animator-only and cannot be set over OSC directly.
    PoseMirrorLocal,
    /// Desktop Stand/Crouch/Prone posture is driven by VRChat's read-only `Upright` parameter.
    DesktopPostureLocal,
    /// Target system's height range cannot go below the floor (e.g. Nirvash `PlaySpace` starts at 0 m).
    BelowFloorUnsupported,
    /// Target height was clamped to the target system's range.
    HeightClamped { requested_m: f32, applied_m: f32 },
    /// Target system does not have an exact pose of the source posture kind.
    KindApproximated { from: PoseKind, to: PoseKind },
    /// Target system variant lacks a vertical float parameter (e.g. WetCat Locomotion 6.02 without Float).
    NoFloatOnTarget,
    /// Target system does not support flying mode.
    FlyingUnsupported,
}

/// Information about a detected locomotion system on an avatar, including resolved actual parameter names
/// (e.g. `"VRCEmote" -> "Go/VRCEmote"` or `"VF1_VRCEmote"`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedSystem {
    pub id: String,
    pub family: String,
    pub name: String,
    pub unwritable: Vec<String>,
    pub has_float: bool,
    /// Canonical catalog parameter name -> actual OSC parameter name on this avatar.
    #[serde(default)]
    pub resolved_params: BTreeMap<String, String>,
    /// Additional locomotion system display names detected on the same avatar (dual-system avatars).
    #[serde(default)]
    pub secondary_systems: Vec<String>,
}

impl DetectedSystem {
    /// Returns the actual OSC parameter name on this avatar for canonical parameter `canonical`.
    pub fn resolve<'a>(&'a self, canonical: &'a str) -> &'a str {
        self.resolved_params.get(canonical).map(String::as_str).unwrap_or(canonical)
    }
}

/// Exact raw snapshot from the source avatar for lossless same-system / same-family round-trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExactOrigin {
    pub system_id: String,
    pub family: String,
    pub pose_id: Option<String>,
    pub active_emote: Option<i32>,
    #[serde(default)]
    pub fly_emote: Option<i32>,
    /// Keyed by canonical catalog parameter name (so `Go/VRCEmote` -> `VRCEmote` transfers seamlessly).
    pub raw_params: BTreeMap<String, OscValue>,
    pub raw_float: Option<f32>,
    pub raw_height: Option<f32>,
    pub pose_default_float: Option<f32>,
    #[serde(default)]
    pub pose_radial: Option<f32>,
}

/// System-neutral description of an avatar's current pose and vertical position.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NeutralPose {
    pub kind: PoseKind,
    pub variant: String,
    pub facing: Facing,
    pub mirrored: bool,
    /// Vertical offset in metres relative to the pose's floor baseline (0.0 = neutral).
    pub height_offset_m: f32,
    /// Whether the user has adjusted vertical height away from the pose's default / neutral height.
    pub height_custom: bool,
    pub stationary: bool,
    pub no_locomotion: bool,
    pub pose_space: bool,
    #[serde(default)]
    pub flying: bool,
    #[serde(default)]
    pub fly_trigger_mode: bool,
    #[serde(default)]
    pub pose_radial: Option<f32>,
    #[serde(default)]
    pub source_eye_height_m: Option<f32>,
    pub exact: Option<ExactOrigin>,
}

/// One OSC message scheduled relative to the start of applying a pose.
#[derive(Clone, Debug, PartialEq)]
pub struct ScheduledMessage {
    pub delay_ms: u64,
    pub param: String,
    pub value: OscValue,
}

/// Re-evaluate the vertical offset at the height step. Neither avatar's scale is a default.
#[derive(Clone, Debug, PartialEq)]
pub struct PoseHeight {
    offset_m: f32,
    source_eye: Option<f32>,
    target_eye: Option<f32>,
}

/// The complete plan to apply a neutral pose onto a target avatar.
#[derive(Clone, Debug, PartialEq)]
pub struct PosePlan {
    pub target_system_id: String,
    pub target_system_name: String,
    pub target_pose_id: String,
    pub exact: bool,
    /// Ordered menu-emulation steps executed by [`PosePlayback`].
    pub steps: Vec<CarryStep>,
    /// Final read-back verification conditions checked after `steps` complete.
    pub verify: Vec<ReadbackCond>,
    /// Neutral-restore steps executed if retries or verification fail.
    pub rollback: Vec<CarryStep>,
    /// Flattened timeline view of `steps` (also receives any extra non-catalog carry params).
    pub messages: Vec<ScheduledMessage>,
    pub limitations: Vec<Limitation>,
    /// Resolved emote parameter name on the target avatar (e.g. `Go/VRCEmote` or `VRCEmote`).
    pub emote_param: Option<String>,
    /// Expected `Go/Float` baseline written by GoGo Loco's Float Driver on pose entry.
    pub entry_float: Option<f32>,
    /// Expected `Go/PoseRadial` default written by GoGo Loco's Left Init on pose entry.
    pub entry_radial: Option<f32>,
    /// Whether the target pose keeps locomotion stationary (ignores small velocity blips).
    pub stationary_target: bool,
    /// GoGo Loco's own `Go/Pose` on the target, where it says it: a pose press counts as taken only once it says `true`
    /// after the press, and still says so once the button is let go (batch 1216: the button's echo alone is no pose).
    pub pose_flag: Option<String>,
    pub height: Option<PoseHeight>,
}

impl PosePlan {
    /// Makes the pose press wait for GoGo Loco's `Go/Pose` (`flag`, as the target names it): the press step is done by
    /// the button's echo or the flag rising, and the carry is verified only with the flag on at the end.
    pub fn require_pose_flag(&mut self, flag: String) {
        let mut pressed = false;
        for step in self.steps.iter_mut().filter(|s| s.label.starts_with("emote_press_")) {
            pressed = true;
            step.expect = Some(match step.expect.take() {
                Some(echo) => ReadbackCond::AnyOf(vec![echo, ReadbackCond::eq_bool(flag.clone(), true)]),
                None => ReadbackCond::eq_bool(flag.clone(), true),
            });
        }
        if pressed {
            self.verify.push(ReadbackCond::eq_bool(flag.clone(), true));
            self.pose_flag = Some(flag);
        }
    }
}

/// Unobtainable or partially-covered locomotion system entry in the data file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapEntry {
    pub id: String,
    pub name: String,
    pub status: String,
    pub reason: String,
}

/// Extracted controller-logic documentation stored per system in `locomotion-systems.json`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct ControllerLogicDoc {
    #[serde(default)]
    pub menu_controls: Vec<String>,
    #[serde(default)]
    pub chains: Vec<String>,
    #[serde(default)]
    pub saved_interaction: String,
    #[serde(default)]
    pub exit_conditions: String,
    #[serde(default)]
    pub exposed_route: String,
}

#[derive(Clone, Debug, Deserialize)]
struct RawCatalog {
    #[allow(dead_code)]
    version: u32,
    #[serde(default)]
    variant_similarity: Vec<(String, String, f32)>,
    systems: Vec<RawSystemDef>,
    #[serde(default)]
    gaps: Vec<GapEntry>,
}

#[derive(Clone, Debug, Deserialize)]
struct RawSystemDef {
    id: String,
    family: String,
    name: String,
    source: String,
    detect: DetectRule,
    behavior: BehaviorDef,
    height: Option<HeightSpec>,
    #[serde(default)]
    unwritable: Vec<String>,
    #[serde(default)]
    controller_logic: ControllerLogicDoc,
    parameters: Vec<ParamDef>,
    #[serde(default)]
    poses: Vec<PoseDef>,
    #[serde(default)]
    poses_ref: Option<String>,
    #[serde(default)]
    emote_baselines: BTreeMap<i32, f32>,
    /// Selectors whose animation meaning differs from the shared GoGo table.
    #[serde(default)]
    emote_variants: BTreeMap<i32, String>,
    /// This version uses a button where the base menu exposes a radial.
    #[serde(default)]
    emote_buttons: Vec<i32>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DetectRule {
    #[serde(default)]
    pub required: Vec<String>,
    /// Each inner group must have at least one matching parameter (e.g. `[["Go/VRCEmote", "VRCEmote"]]`).
    #[serde(default)]
    pub any_groups: Vec<Vec<String>>,
    #[serde(default)]
    pub any_of: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
    /// Allow VRCFury-prefixed parameter names (`VF<digits>_<name>`) when exact names are absent.
    #[serde(default)]
    pub vrcfury_prefix_fallback: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemMode {
    Gogoloco,
    LocofixV7,
    LocofixV6,
    Nirvash,
}

#[derive(Clone, Debug, Deserialize)]
pub struct BehaviorDef {
    pub mode: SystemMode,
    #[serde(default = "default_pulse_ms")]
    pub pulse_ms: u64,
    #[serde(default = "default_float_pulse_ms")]
    pub float_pulse_ms: u64,
    #[serde(default)]
    pub post_pose_float_delay_ms: u64,
    #[serde(default)]
    pub post_float_release_ms: u64,
    #[serde(default)]
    pub post_pose_loco_delay_ms: u64,
    #[serde(default = "default_init_settle_ms")]
    pub init_settle_ms: u64,
    #[serde(default)]
    pub float_emote: Option<i32>,
    #[serde(default)]
    pub reset_emote: Option<i32>,
    #[serde(default)]
    pub reset_float_emote: Option<i32>,
    #[serde(default)]
    pub fly_emote_radial: Option<i32>,
    #[serde(default)]
    pub fly_emote_trigger: Option<i32>,
    #[serde(default)]
    pub vr_pose_mode_stand: Option<i32>,
    #[serde(default)]
    pub vr_pose_mode_crouch: Option<i32>,
    #[serde(default)]
    pub vr_pose_mode_prone: Option<i32>,
    #[serde(default = "default_upright_crouch")]
    pub upright_crouch: f32,
    #[serde(default = "default_upright_prone")]
    pub upright_prone: f32,
}

fn default_pulse_ms() -> u64 {
    160
}
fn default_float_pulse_ms() -> u64 {
    320
}
fn default_init_settle_ms() -> u64 {
    400
}
fn default_upright_crouch() -> f32 {
    0.72
}
fn default_upright_prone() -> f32 {
    0.35
}

#[derive(Clone, Debug, Deserialize)]
pub struct HeightSpec {
    pub param: String,
    pub neutral_raw: f32,
    #[serde(default)]
    pub curve: Vec<[f32; 2]>,
    #[serde(default)]
    pub high_param: Option<String>,
    #[serde(default)]
    pub high_threshold_raw: Option<f32>,
    #[serde(default)]
    pub reapply_param: Option<String>,
    #[serde(default)]
    pub reset_param: Option<String>,
    /// True for GoGo Loco's `go_Root_Y` + `go_Root_HeightAsMeters` eye-height-scaled curve.
    #[serde(default)]
    pub eye_scaled: bool,
    #[serde(default = "default_top_world_m")]
    pub top_world_m: f32,
    #[serde(default = "default_human_scale_per_eye_m")]
    pub human_scale_per_eye_m: f32,
    #[serde(default = "default_neutral_root_y")]
    pub neutral_root_y: f32,
    #[serde(default = "default_high_additive_root_y")]
    pub high_additive_root_y: f32,
}

fn default_top_world_m() -> f32 {
    5.0
}
fn default_human_scale_per_eye_m() -> f32 {
    0.654
}
fn default_neutral_root_y() -> f32 {
    1.4
}
fn default_high_additive_root_y() -> f32 {
    50.0
}

impl HeightSpec {
    /// World-space vertical coordinate (in metres above floor) for a GoGo Loco `(raw_float, raw_height)` pair.
    fn gogo_world_m(&self, raw_float: f32, raw_height: f32, eye_height_m: f32) -> f32 {
        let eye = eye_height_m.clamp(0.2, 5.0);
        let human_scale = self.human_scale_per_eye_m * eye;
        let neutral_m = self.neutral_root_y * human_scale;
        let f = raw_float.clamp(0.0, 1.0);
        let base_m = if f <= self.neutral_raw {
            let frac = if self.neutral_raw > 1e-4 { f / self.neutral_raw } else { 0.0 };
            frac * neutral_m
        } else {
            let span = (1.0 - self.neutral_raw).max(1e-4);
            let frac = (f - self.neutral_raw) / span;
            let top = self.top_world_m.max(neutral_m + 0.5);
            neutral_m + frac * (top - neutral_m)
        };
        let high_thresh = self.high_threshold_raw.unwrap_or(0.251);
        let extra_m = if raw_height > 0.001 && f > high_thresh {
            let h_frac = ((f - high_thresh) / (1.0 - high_thresh).max(1e-4)).clamp(0.0, 1.0);
            h_frac * raw_height.clamp(0.0, 1.0) * self.high_additive_root_y * human_scale
        } else {
            0.0
        };
        base_m + extra_m
    }

    /// Converts `(raw_float, raw_height)` relative to `base_raw` into a metres offset.
    pub fn raw_to_meters(
        &self,
        raw_float: f32,
        raw_height: Option<f32>,
        base_raw: f32,
        pose: Option<&PoseDef>,
        eye_height_m: f32,
    ) -> f32 {
        if self.eye_scaled {
            let cur = self.gogo_world_m(raw_float, raw_height.unwrap_or(0.0), eye_height_m);
            let base = self.gogo_world_m(base_raw, 0.0, eye_height_m);
            cur - base
        } else if !self.curve.is_empty() {
            let scale = pose.and_then(|p| p.height_scale).unwrap_or(1.0);
            (eval_curve(&self.curve, raw_float) - eval_curve(&self.curve, base_raw)) * scale
        } else {
            0.0
        }
    }

    /// Converts a metres offset relative to `base_raw` into `(raw_float, raw_height, Option<Limitation>)`.
    pub fn meters_to_raw(
        &self,
        meters: f32,
        base_raw: f32,
        pose: &PoseDef,
        eye_height_m: f32,
        allow_high: bool,
    ) -> Option<(f32, Option<f32>, Option<Limitation>)> {
        if self.eye_scaled {
            let eye = eye_height_m.clamp(0.2, 5.0);
            let human_scale = self.human_scale_per_eye_m * eye;
            let neutral_m = self.neutral_root_y * human_scale;
            let base_m = self.gogo_world_m(base_raw, 0.0, eye);
            let top = self.top_world_m.max(neutral_m + 0.5);
            let max_extra = if allow_high && self.high_param.is_some() {
                self.high_additive_root_y * human_scale
            } else {
                0.0
            };
            let max_m = top + max_extra;
            let desired_world = base_m + meters;
            let clamped_world = desired_world.clamp(0.0, max_m);
            let limitation = if (clamped_world - desired_world).abs() > 0.01 {
                Some(Limitation::HeightClamped {
                    requested_m: meters,
                    applied_m: clamped_world - base_m,
                })
            } else {
                None
            };
            if clamped_world <= neutral_m {
                let f = if neutral_m > 1e-4 {
                    (clamped_world / neutral_m) * self.neutral_raw
                } else {
                    0.0
                };
                return Some((f.clamp(0.0, self.neutral_raw), Some(0.0), limitation));
            }
            if clamped_world <= top || !allow_high || self.high_param.is_none() {
                let frac = ((clamped_world - neutral_m) / (top - neutral_m).max(1e-4)).clamp(0.0, 1.0);
                let f = self.neutral_raw + frac * (1.0 - self.neutral_raw);
                return Some((f.clamp(0.0, 1.0), Some(0.0), limitation));
            }
            let extra_needed = (clamped_world - top).max(0.0);
            let rh = (extra_needed / (self.high_additive_root_y * human_scale).max(1e-4)).clamp(0.0, 1.0);
            return Some((1.0, Some(rh), limitation));
        }

        let scale = pose.height_scale.unwrap_or(1.0);
        let min = self.curve.first()?[1] * scale;
        let max = self.curve.last()?[1] * scale;
        let applied = meters.clamp(min, max);
        let limitation = if meters < min && min == 0.0 {
            Some(Limitation::BelowFloorUnsupported)
        } else if (applied - meters).abs() > 0.005 {
            Some(Limitation::HeightClamped { requested_m: meters, applied_m: applied })
        } else {
            None
        };
        Some((invert_curve(&self.curve, applied / scale), None, limitation))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    Bool,
    Int,
    Float,
}

impl ParamType {
    pub fn from_osc(value: &OscValue) -> Option<Self> {
        match value {
            OscValue::Bool(_) => Some(ParamType::Bool),
            OscValue::Int(_) => Some(ParamType::Int),
            OscValue::Float(f) if f.is_finite() => Some(ParamType::Float),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamRole {
    PoseEmote,
    PoseIndex,
    PoseRadial,
    StandIdle,
    CrouchIdle,
    ProneIdle,
    VrStandIdle,
    VrCrouchIdle,
    VrProneIdle,
    VrPoseMode,
    StandType,
    FloatHeight,
    FloatHeightHigh,
    FloatReapply,
    FloatReset,
    Stationary,
    NoLocomotion,
    NoLocomotionVr,
    NoLocomotionFbt,
    PoseSpace,
    MirrorStand,
    MirrorCrouch,
    MirrorProne,
    ResetPose,
    Other,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ParamDef {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub param_type: ParamType,
    pub default: serde_json::Value,
    #[serde(default)]
    pub saved: bool,
    pub synced: bool,
    pub role: ParamRole,
    #[serde(default)]
    pub inverted: bool,
}

impl ParamDef {
    /// Checks type compatibility ONLY (no artificial float range rejection that could drop valid parameters).
    pub fn accepts(&self, value: &OscValue) -> bool {
        match (self.param_type, value) {
            (ParamType::Float, OscValue::Float(f)) => f.is_finite(),
            (ParamType::Int, OscValue::Int(_)) | (ParamType::Bool, OscValue::Bool(_)) => true,
            _ => false,
        }
    }

    pub fn matches_name(&self, name: &str) -> bool {
        self.name == name || self.aliases.iter().any(|a| a == name)
    }

    pub fn default_osc(&self) -> OscValue {
        match self.param_type {
            ParamType::Bool => OscValue::Bool(self.default.as_bool().unwrap_or(false)),
            ParamType::Int => OscValue::Int(self.default.as_i64().unwrap_or(0) as i32),
            ParamType::Float => OscValue::Float(self.default.as_f64().unwrap_or(0.0) as f32),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostureSlot {
    Stand,
    Crouch,
    Prone,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PoseSelector {
    Emote {
        param: String,
        value: i32,
        #[serde(default)]
        default_float: Option<f32>,
        #[serde(default)]
        default_radial: Option<f32>,
    },
    IdleSlot {
        posture: PostureSlot,
        param: String,
        value: i32,
        #[serde(default)]
        mirror_param: Option<String>,
    },
    LocofixV7Slot {
        posture: PostureSlot,
        desktop_param: String,
        vr_param: String,
        value: i32,
        #[serde(default)]
        stationary: bool,
    },
    LocofixV6Slot {
        posture: PostureSlot,
        param: String,
        value: f32,
        #[serde(default)]
        stationary: bool,
    },
    IntToggle {
        param: String,
        value: i32,
    },
}

#[derive(Clone, Debug, Deserialize)]
pub struct PoseDef {
    pub id: String,
    /// Per-pose travel of a normalized height blend (Nirvash blends from the clip's own floor to RootT.y = 4).
    #[serde(default)]
    pub height_scale: Option<f32>,
    pub clip: String,
    pub label: String,
    pub kind: PoseKind,
    pub variant: String,
    #[serde(default)]
    pub facing: Facing,
    #[serde(default)]
    pub vr_only: bool,
    #[serde(default)]
    pub desktop_only: bool,
    #[serde(default)]
    pub stationary_only: bool,
    /// Creator-populated slots have no portable meaning, even on another avatar with the same add-on.
    #[serde(default)]
    pub custom_slot: bool,
    pub selector: PoseSelector,
}

/// Resolved locomotion system definition.
#[derive(Clone, Debug)]
pub struct SystemDef {
    pub id: String,
    pub family: String,
    pub name: String,
    pub source: String,
    pub detect: DetectRule,
    pub behavior: BehaviorDef,
    pub height: Option<HeightSpec>,
    pub unwritable: Vec<String>,
    pub controller_logic: ControllerLogicDoc,
    pub parameters: Vec<ParamDef>,
    pub poses: Vec<PoseDef>,
}

impl SystemDef {
    pub fn param_by_role(&self, role: ParamRole) -> Option<&ParamDef> {
        self.parameters.iter().find(|p| p.role == role)
    }

    pub fn param_by_name(&self, name: &str) -> Option<&ParamDef> {
        let stripped = strip_vrcfury_prefix(name);
        self.parameters
            .iter()
            .find(|p| p.matches_name(name) || stripped.is_some_and(|s| p.matches_name(s)))
    }
}

/// Strips a VRCFury numeric prefix (`VF<digits>_`) when present.
pub fn strip_vrcfury_prefix(name: &str) -> Option<&str> {
    let rest = name.strip_prefix("VF")?;
    let idx = rest.find('_')?;
    if idx > 0 && rest[..idx].bytes().all(|b| b.is_ascii_digit()) {
        Some(&rest[idx + 1..])
    } else {
        None
    }
}

/// Resolves one canonical parameter name (plus its catalog aliases) against `schema`, checking `ParamType`.
/// Aliases are checked BEFORE the canonical name (so `Go/VRCEmote` wins over stock `VRCEmote` when both exist).
fn resolve_one_param(
    schema: &AvatarSchema,
    canonical: &str,
    aliases: &[String],
    expected_type: Option<ParamType>,
    allow_vrcfury_prefix: bool,
    require_writable: bool,
) -> Option<String> {
    let matches_entry = |entry: &AvatarParamSchema| -> bool {
        (!require_writable || entry.writable) && expected_type.is_none_or(|t| entry.param_type == t)
    };
    for alias in aliases {
        if let Some(entry) = schema.get(alias) {
            if matches_entry(entry) {
                return Some(entry.name.clone());
            }
        }
    }
    if let Some(entry) = schema.get(canonical) {
        if matches_entry(entry) {
            return Some(entry.name.clone());
        }
    }
    if allow_vrcfury_prefix {
        // Check VF<digits>_<alias> first, then VF<digits>_<canonical>.
        for target in aliases.iter().map(String::as_str).chain(std::iter::once(canonical)) {
            for (_, entry) in schema.iter() {
                if strip_vrcfury_prefix(&entry.name) == Some(target) && matches_entry(entry) {
                    return Some(entry.name.clone());
                }
            }
        }
    }
    None
}

/// Resolves a bare parameter name appearing in a `detect` rule (looking up its expected type & aliases in `sys`).
fn resolve_rule_name(sys: &SystemDef, schema: &AvatarSchema, name: &str, require_writable: bool) -> Option<String> {
    let pdef = sys.parameters.iter().find(|p| p.name == name);
    let expected_type = pdef.map(|p| p.param_type);
    let aliases: &[String] = pdef.map(|p| p.aliases.as_slice()).unwrap_or(&[]);
    resolve_one_param(
        schema,
        name,
        aliases,
        expected_type,
        sys.detect.vrcfury_prefix_fallback,
        require_writable,
    )
}

/// Complete catalog of locomotion systems loaded from `locomotion-systems.json`.
#[derive(Clone, Debug)]
pub struct Catalog {
    pub systems: Vec<SystemDef>,
    pub gaps: Vec<GapEntry>,
    similarity: BTreeMap<(String, String), f32>,
    all_param_names: BTreeSet<String>,
}

static SHIPPED: OnceLock<Catalog> = OnceLock::new();

impl Catalog {
    /// Returns the shipped locomotion catalog embedded in the binary.
    pub fn shipped() -> &'static Catalog {
        SHIPPED.get_or_init(|| Self::from_json(SHIPPED_JSON).expect("shipped locomotion-systems.json must be valid"))
    }

    /// Parses a locomotion catalog from JSON text.
    pub fn from_json(text: &str) -> anyhow::Result<Self> {
        let raw: RawCatalog = serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(text))?;
        let mut poses_by_id: BTreeMap<String, Vec<PoseDef>> = BTreeMap::new();
        for sys in &raw.systems {
            if !sys.poses.is_empty() {
                poses_by_id.insert(sys.id.clone(), sys.poses.clone());
            }
        }
        let mut systems = Vec::with_capacity(raw.systems.len());
        let mut all_param_names = BTreeSet::new();
        for sys in raw.systems {
            let mut poses = if !sys.poses.is_empty() {
                sys.poses
            } else if let Some(ref base_id) = sys.poses_ref {
                poses_by_id.get(base_id).cloned().unwrap_or_default()
            } else {
                Vec::new()
            };
            for pose in &mut poses {
                if let PoseSelector::Emote { value, default_float, default_radial, .. } = &mut pose.selector {
                    if let Some(variant) = sys.emote_variants.get(value) {
                        pose.variant = variant.clone();
                    }
                    if sys.emote_buttons.contains(value) {
                        *default_radial = None;
                    }
                    if let Some(baseline) = sys.emote_baselines.get(value) {
                        *default_float = Some(*baseline);
                    }
                }
            }
            for p in &sys.parameters {
                all_param_names.insert(p.name.clone());
                for alias in &p.aliases {
                    all_param_names.insert(alias.clone());
                }
            }
            systems.push(SystemDef {
                id: sys.id,
                family: sys.family,
                name: sys.name,
                source: sys.source,
                detect: sys.detect,
                behavior: sys.behavior,
                height: sys.height,
                unwritable: sys.unwritable,
                controller_logic: sys.controller_logic,
                parameters: sys.parameters,
                poses,
            });
        }
        let mut similarity = BTreeMap::new();
        for (a, b, score) in raw.variant_similarity {
            similarity.insert((a.clone(), b.clone()), score);
            similarity.insert((b, a), score);
        }
        Ok(Self { systems, gaps: raw.gaps, similarity, all_param_names })
    }

    pub fn system(&self, id: &str) -> Option<&SystemDef> {
        self.systems.iter().find(|s| s.id == id)
    }

    pub fn expected_param_type(&self, name: &str) -> Option<ParamType> {
        self.systems.iter().filter_map(|s| s.param_by_name(name)).map(|p| p.param_type).next()
    }

    /// Only correctly typed controls can identify a package or receive its writes.
    pub fn matches_parameter_type(&self, name: &str, value: &OscValue) -> bool {
        self.systems.iter().filter_map(|s| s.param_by_name(name)).any(|p| p.accepts(value))
    }

    /// Detects ALL supported locomotion systems present on an avatar (deduplicated by family, ordered by priority).
    /// Supports aliases (e.g. `Go/VRCEmote`), VRCFury prefixes (`VF1_VRCEmote`), type checks, and dual-system avatars.
    pub fn detect_all(&self, schema: &AvatarSchema) -> Vec<DetectedSystem> {
        let mut found: Vec<DetectedSystem> = Vec::new();
        let mut seen_families: BTreeSet<String> = BTreeSet::new();

        for sys in &self.systems {
            if seen_families.contains(&sys.family) {
                continue;
            }
            // Required parameters must exist with matching type and be writable.
            if !sys.detect.required.iter().all(|r| resolve_rule_name(sys, schema, r, true).is_some()) {
                continue;
            }
            // Every any_group must have at least one matching writable member.
            if !sys.detect.any_groups.iter().all(|group| {
                group.iter().any(|candidate| {
                    // Look up the parameter def that owns this candidate (e.g. Go/VRCEmote -> VRCEmote's ParamDef).
                    let pdef = sys.param_by_name(candidate);
                    let expected = pdef.map(|p| p.param_type);
                    resolve_one_param(schema, candidate, &[], expected, sys.detect.vrcfury_prefix_fallback, true)
                        .is_some()
                })
            }) {
                continue;
            }
            if !sys.detect.any_of.is_empty()
                && !sys.detect.any_of.iter().any(|a| resolve_rule_name(sys, schema, a, false).is_some())
            {
                continue;
            }
            if sys.detect.forbidden.iter().any(|f| resolve_rule_name(sys, schema, f, false).is_some()) {
                continue;
            }

            let mut resolved_params = BTreeMap::new();
            for p in &sys.parameters {
                if let Some(actual) = resolve_one_param(
                    schema,
                    &p.name,
                    &p.aliases,
                    Some(p.param_type),
                    sys.detect.vrcfury_prefix_fallback,
                    false,
                ) {
                    resolved_params.insert(p.name.clone(), actual);
                }
            }
            let has_float = sys.height.as_ref().is_some_and(|h| {
                resolved_params
                    .get(&h.param)
                    .is_some_and(|actual| schema.is_writable(actual))
            });
            seen_families.insert(sys.family.clone());
            found.push(DetectedSystem {
                id: sys.id.clone(),
                family: sys.family.clone(),
                name: sys.name.clone(),
                unwritable: sys.unwritable.clone(),
                has_float,
                resolved_params,
                secondary_systems: Vec::new(),
            });
        }

        if found.len() > 1 {
            let names: Vec<String> = found.iter().map(|d| d.name.clone()).collect();
            for (i, d) in found.iter_mut().enumerate() {
                d.secondary_systems = names
                    .iter()
                    .enumerate()
                    .filter(|(j, _)| *j != i)
                    .map(|(_, n)| n.clone())
                    .collect();
            }
        }
        found
    }

    /// Detects the primary locomotion system from an [`AvatarSchema`].
    pub fn detect_schema(&self, schema: &AvatarSchema) -> Option<DetectedSystem> {
        self.detect_all(schema).into_iter().next()
    }

    /// Convenience wrapper: detects the primary locomotion system from a bare set of parameter names
    /// (assuming catalog-expected types and writability).
    pub fn detect(&self, params: &BTreeSet<String>) -> Option<DetectedSystem> {
        let schema = AvatarSchema::from_names(params, self);
        self.detect_schema(&schema)
    }

    /// Similarity between two pose variants in `[0.0, 1.0]`.
    pub fn variant_similarity(&self, a: &str, b: &str) -> f32 {
        if a == b {
            return 1.0;
        }
        self.similarity.get(&(a.to_string(), b.to_string())).copied().unwrap_or(0.15)
    }

    pub fn is_known_control(&self, name: &str) -> bool {
        self.all_param_names.contains(name)
            || strip_vrcfury_prefix(name).is_some_and(|s| self.all_param_names.contains(s))
    }

    /// Whether `name` is a known locomotion pose parameter belonging to any supported system.
    pub fn is_pose_parameter(&self, name: &str) -> bool {
        let check = |n: &str| n.starts_with("Go/") || n.starts_with("LocoFix/") || self.all_param_names.contains(n);
        check(name) || strip_vrcfury_prefix(name).is_some_and(check)
    }

    /// Reads an avatar's current parameters into a system-neutral [`NeutralPose`] (convenience wrapper
    /// when parameter names are unprefixed / canonical).
    pub fn read_pose(
        &self,
        system_id: &str,
        values: &BTreeMap<String, OscValue>,
        last_pose_emote: Option<i32>,
        vr_mode: bool,
    ) -> Option<NeutralPose> {
        let sys = self.system(system_id)?;
        let mut resolved = BTreeMap::new();
        for p in &sys.parameters {
            for alias in &p.aliases {
                if values.contains_key(alias) {
                    resolved.insert(p.name.clone(), alias.clone());
                    break;
                }
            }
            if !resolved.contains_key(&p.name) && values.contains_key(&p.name) {
                resolved.insert(p.name.clone(), p.name.clone());
            }
        }
        let det = DetectedSystem {
            id: sys.id.clone(),
            family: sys.family.clone(),
            name: sys.name.clone(),
            unwritable: sys.unwritable.clone(),
            has_float: sys.height.is_some(),
            resolved_params: resolved,
            secondary_systems: Vec::new(),
        };
        self.read_pose_detected(&det, values, last_pose_emote, None, vr_mode, None)
    }

    /// Reads an avatar's current parameters into a system-neutral [`NeutralPose`] using the detected
    /// system's resolved actual parameter names (supporting `Go/VRCEmote`, `VF<N>_*`, eye-height scaling,
    /// flying, radial poses, and defaults for unheard parameters).
    pub fn read_pose_detected(
        &self,
        detected: &DetectedSystem,
        values: &BTreeMap<String, OscValue>,
        last_pose_emote: Option<i32>,
        active_fly_emote: Option<i32>,
        vr_mode: bool,
        eye_height_m: Option<f32>,
    ) -> Option<NeutralPose> {
        let sys = self.system(&detected.id)?;
        let get_param = |canonical: &str| -> Option<&OscValue> {
            let actual = detected.resolve(canonical);
            values.get(actual).or_else(|| values.get(canonical))
        };

        // Build canonicalized raw_params (filling unheard parameters with catalog defaults only where needed,
        // keeping observed values verbatim).
        let mut raw_params: BTreeMap<String, OscValue> = BTreeMap::new();
        for p in &sys.parameters {
            if let Some(v) = get_param(&p.name).filter(|v| p.accepts(v)) {
                raw_params.insert(p.name.clone(), v.clone());
            }
        }

        let effective_eye_h = eye_height_m
            .or_else(|| osc_as_f32(values.get("EyeHeightAsMeters")).filter(|&h| h > 0.1 && h < 10.0))
            .unwrap_or(DEFAULT_EYE_HEIGHT_M);

        let stationary = read_bool_role_map(sys, &raw_params, ParamRole::Stationary).unwrap_or(false);
        let no_locomotion = if vr_mode {
            read_bool_role_map(sys, &raw_params, ParamRole::NoLocomotionVr)
                .or_else(|| read_bool_role_map(sys, &raw_params, ParamRole::NoLocomotion))
                .unwrap_or(false)
        } else {
            read_bool_role_map(sys, &raw_params, ParamRole::NoLocomotion).unwrap_or(false)
        };
        let pose_space = read_bool_role_map(sys, &raw_params, ParamRole::PoseSpace).unwrap_or(false);

        let upright = osc_as_f32(values.get("Upright")).unwrap_or(1.0);
        let posture = read_posture_map(sys, &raw_params, vr_mode, upright);

        let mut active_emote: Option<i32> = None;
        let mut pose_default_float: Option<f32> = None;
        let mut pose_default_radial: Option<f32> = None;
        let mut mirrored = false;
        let mut flying = false;
        let mut fly_trigger_mode = false;
        let mut fly_emote_val: Option<i32> = None;

        let matched_pose: Option<&PoseDef> = match sys.behavior.mode {
            SystemMode::Gogoloco => {
                let live_emote = osc_as_i32(raw_params.get("VRCEmote")).filter(|&v| v != 0);
                // Check Beyond flying toggle first (VRCEmote 121..=124).
                let fly_code = live_emote
                    .filter(|c| (121..=124).contains(c))
                    .or(active_fly_emote.filter(|c| (121..=124).contains(c)));
                if let Some(fc) = fly_code.filter(|_| sys.behavior.fly_emote_radial.is_some()) {
                    flying = true;
                    fly_trigger_mode = sys.behavior.fly_emote_trigger == Some(fc);
                    fly_emote_val = Some(fc);
                    sys.poses.iter().find(|p| p.id == "stand_0")
                } else {
                    let candidate_emote = match live_emote {
                        Some(code)
                            if Some(code) != sys.behavior.float_emote
                                && Some(code) != sys.behavior.reset_float_emote =>
                        {
                            Some(code)
                        }
                        _ => last_pose_emote,
                    };
                    let emote_pose = candidate_emote.and_then(|code| {
                        sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::Emote { value, .. } if value == code))
                    });
                    if candidate_emote.is_some() && emote_pose.is_none() {
                        return None;
                    }
                    if let Some(p) = emote_pose {
                        if let PoseSelector::Emote { value, default_float, default_radial, .. } = p.selector {
                            active_emote = Some(value);
                            pose_default_float = default_float;
                            pose_default_radial = default_radial;
                        }
                        Some(p)
                    } else {
                        let stand_type = osc_as_i32(raw_params.get("Go/StandType")).unwrap_or(0);
                        if posture == PostureSlot::Stand && stand_type == 1 {
                            sys.poses.iter().find(|p| p.id == "stand_hover")
                        } else {
                            let (slot_param, mirror_role) = match posture {
                                PostureSlot::Stand => ("Go/StandIdle", ParamRole::MirrorStand),
                                PostureSlot::Crouch => ("Go/CrouchIdle", ParamRole::MirrorCrouch),
                                PostureSlot::Prone => ("Go/ProneIdle", ParamRole::MirrorProne),
                            };
                            mirrored = read_bool_role_map(sys, &raw_params, mirror_role).unwrap_or(false);
                            let default_slot = sys
                                .param_by_name(slot_param)
                                .and_then(|p| p.default.as_i64())
                                .unwrap_or(0) as i32;
                            let slot_val = osc_as_i32(raw_params.get(slot_param)).unwrap_or(default_slot);
                            sys.poses
                                .iter()
                                .find(|p| matches!(&p.selector, PoseSelector::IdleSlot { posture: po, param, value, .. } if *po == posture && param == slot_param && *value == slot_val))
                                .or_else(|| fallback_gogoloco_idle_pose(sys, posture, slot_val))
                        }
                    }
                }
            }
            SystemMode::LocofixV7 => {
                let (desk_param, vr_param) = match posture {
                    PostureSlot::Stand => ("LocoFix/DesktopStandPose", "LocoFix/VRStandPose"),
                    PostureSlot::Crouch => ("LocoFix/DesktopCrouchPose", "LocoFix/VRCrouchPose"),
                    PostureSlot::Prone => ("LocoFix/DesktopPronePose", "LocoFix/VRPronePose"),
                };
                // Treat unheard pose parameter as its catalog default (0).
                let slot_val = osc_as_i32(raw_params.get(if vr_mode { vr_param } else { desk_param })).unwrap_or(0);
                sys.poses.iter().find(|p| {
                    matches!(p.selector, PoseSelector::LocofixV7Slot { posture: po, value, stationary: st, .. }
                        if po == posture && value == slot_val && (st == stationary || posture == PostureSlot::Stand))
                })
            }
            SystemMode::LocofixV6 => {
                let raw = osc_as_f32(raw_params.get("LocoPoseFloat")).unwrap_or(0.0);
                sys.poses.iter().find(|p| {
                    matches!(p.selector, PoseSelector::LocofixV6Slot { posture: po, value, stationary: st, .. }
                        if po == posture && (value - raw).abs() < 0.04 && (st == stationary || posture == PostureSlot::Stand))
                })
            }
            SystemMode::Nirvash => {
                let code = osc_as_i32(raw_params.get("SittingAnim")).unwrap_or(0);
                sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::IntToggle { value, .. } if value == code))
            }
        };

        let (pose_id, kind, variant, facing) = match matched_pose {
            Some(p) if (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode) => {
                (Some(p.id.clone()), p.kind, p.variant.clone(), p.facing)
            }
            _ => return None,
        };

        let pose_radial = pose_default_radial.and_then(|def_r| {
            let cur = osc_as_f32(raw_params.get("Go/PoseRadial"))?;
            ((cur - def_r).abs() >= 0.02).then_some(cur.clamp(0.0, 1.0))
        });

        // Compute vertical offset in metres relative to the pose's floor baseline.
        let mut raw_float = None;
        let mut raw_height = None;
        let mut height_offset_m = 0.0f32;
        let mut height_custom = false;

        if let Some(ref h) = sys.height {
            if let Some(rf) = osc_as_f32(raw_params.get(&h.param)) {
                raw_float = Some(rf);
                let rh = h.high_param.as_ref().and_then(|hp| osc_as_f32(raw_params.get(hp)));
                raw_height = rh;

                // On GoGo Loco, Go/Float defaults to 0.0 before any pose/float is ever used, and 0.25 once initialized.
                let is_uninitialized_gogo =
                    sys.behavior.mode == SystemMode::Gogoloco && active_emote.is_none() && !flying && rf.abs() < 0.005;

                if !is_uninitialized_gogo && !flying {
                    let base_raw = pose_default_float.unwrap_or(h.neutral_raw);
                    let high_active = rh.unwrap_or(0.0) > 0.005 && rf > h.high_threshold_raw.unwrap_or(1.0);
                    if (rf - base_raw).abs() >= 0.015 || high_active {
                        height_offset_m = h.raw_to_meters(rf, rh, base_raw, matched_pose, effective_eye_h);
                        height_custom = height_offset_m.abs() >= 0.03 || (rf - base_raw).abs() >= 0.015;
                    }
                }
            }
        }

        Some(NeutralPose {
            kind,
            variant,
            facing,
            mirrored,
            height_offset_m,
            height_custom,
            stationary,
            no_locomotion,
            pose_space,
            flying,
            fly_trigger_mode,
            pose_radial,
            source_eye_height_m: Some(effective_eye_h),
            exact: Some(ExactOrigin {
                system_id: sys.id.clone(),
                family: sys.family.clone(),
                pose_id,
                active_emote,
                fly_emote: fly_emote_val,
                raw_params,
                raw_float,
                raw_height,
                pose_default_float,
                pose_radial,
            }),
        })
    }

    /// Convenience planner accepting a bare set of writable parameter names (builds an [`AvatarSchema`] and detects).
    pub fn plan_pose(
        &self,
        target_system_id: &str,
        target_available_params: &BTreeSet<String>,
        pose: &NeutralPose,
        vr_mode: bool,
    ) -> Option<PosePlan> {
        if target_available_params.is_empty() {
            return None;
        }
        let schema = AvatarSchema::from_names(target_available_params, self);
        let target_sys = self.system(target_system_id)?;
        let mut resolved_params = BTreeMap::new();
        for p in &target_sys.parameters {
            if let Some(actual) = resolve_one_param(
                &schema,
                &p.name,
                &p.aliases,
                Some(p.param_type),
                target_sys.detect.vrcfury_prefix_fallback,
                false,
            ) {
                resolved_params.insert(p.name.clone(), actual);
            }
        }
        let detected = DetectedSystem {
            id: target_sys.id.clone(),
            family: target_sys.family.clone(),
            name: target_sys.name.clone(),
            unwritable: target_sys.unwritable.clone(),
            has_float: target_sys
                .height
                .as_ref()
                .is_some_and(|h| resolved_params.get(&h.param).is_some_and(|a| schema.is_writable(a))),
            resolved_params,
            secondary_systems: Vec::new(),
        };
        self.plan_pose_for_detected(&detected, &schema, pose, vr_mode, None)
    }

    /// Plans the menu-emulating OSC sequence required to reproduce `pose` on `detected_target`.
    /// Same-system (or compatible GoGo Loco family) switches are exact; cross-system switches match posture
    /// kind first, then variant similarity, facing, stationary, and convert vertical height through metres.
    pub fn plan_pose_for_detected(
        &self,
        detected: &DetectedSystem,
        target_schema: &AvatarSchema,
        pose: &NeutralPose,
        vr_mode: bool,
        target_eye_height_m: Option<f32>,
    ) -> Option<PosePlan> {
        let target = self.system(&detected.id)?;
        if target_schema.is_empty() {
            return None;
        }
        let resolve_writable = |canonical: &str| -> Option<String> {
            let actual = detected.resolve(canonical);
            target_schema.is_writable(actual).then(|| actual.to_string())
        };
        let target_eye = target_eye_height_m
            .or(pose.source_eye_height_m)
            .unwrap_or(DEFAULT_EYE_HEIGHT_M);

        // Exact same-system or same GoGo Loco family path (including Go/VRCEmote <-> VRCEmote!).
        if let Some(ref origin) = pose.exact {
            // OSC exposes selectors, not a creator's clips. Match a catalogued action by its meaning first.
            // A missing binding must not turn a pose into a height-only plan or fall through to a guessed pose.
            if let Some(code) = origin.active_emote.filter(|_| origin.family == "gogoloco") {
                let source = self.system(&origin.system_id)?.poses.iter().find(|p| {
                    !p.custom_slot && matches!(p.selector, PoseSelector::Emote { value, .. } if value == code)
                })?;
                if target.family == "gogoloco" {
                    let mut matches = target.poses.iter().filter(|p| {
                        !p.custom_slot && p.kind == source.kind && p.variant == source.variant
                            && p.facing == source.facing && p.clip == source.clip
                            && (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode)
                            && matches!(p.selector, PoseSelector::Emote { .. })
                    });
                    let dest = matches.next()?;
                    if matches.next().is_some() {
                        return None;
                    }
                    let PoseSelector::Emote { value, default_float, default_radial, .. } = dest.selector else { return None };
                    resolve_writable("VRCEmote")?;
                    if origin.pose_radial.is_some() {
                        default_radial?;
                        resolve_writable("Go/PoseRadial")?;
                    }
                    let mut mapped = origin.clone();
                    mapped.active_emote = Some(value);
                    mapped.pose_id = Some(dest.id.clone());
                    if pose.height_custom {
                        resolve_writable("Go/Float")?;
                        let high = resolve_writable("Go/Height").is_some();
                        let height = target.height.as_ref()?;
                        let base = default_float.unwrap_or(height.neutral_raw);
                        // Preserve the exact controls when the two rigs have the same calibration.
                        let resized = pose.source_eye_height_m.is_some_and(|eye| (eye - target_eye).abs() > 0.001);
                        let different_floor = matches!(source.selector, PoseSelector::Emote { default_float: floor, .. } if floor != default_float);
                        if resized || different_floor || (!high && origin.raw_height.unwrap_or(0.0) > 0.0) {
                            let (raw, upper, limit) = height.meters_to_raw(pose.height_offset_m, base, dest, target_eye, high)?;
                            if limit.is_some() {
                                return None;
                            }
                            mapped.raw_float = Some(raw);
                            mapped.raw_height = upper;
                        }
                    }
                    return Some(self.plan_exact(target, &resolve_writable, pose, &mapped, vr_mode));
                }
            }
            let emote_supported = origin.active_emote.is_none_or(|code| {
                target.poses.iter().any(|p| {
                    matches!(
                        p.selector,
                        PoseSelector::Emote { value, .. } | PoseSelector::IntToggle { value, .. } if value == code
                    )
                })
            });
            let fly_supported = !pose.flying || target.behavior.fly_emote_radial.is_some();
            if emote_supported
                && fly_supported
                && (origin.system_id == target.id || (origin.family == target.family && origin.family == "gogoloco"))
            {
                return Some(self.plan_exact(target, &resolve_writable, pose, origin, vr_mode));
            }
        }

        // Standing with no custom height or flying does not cross-translate into another system's idle.
        if pose.kind == PoseKind::Stand
            && !pose.height_custom
            && !pose.flying
            && pose.exact.as_ref().is_some_and(|origin| origin.family != target.family)
        {
            return None;
        }

        let mut limitations = Vec::new();
        if pose.flying && target.behavior.fly_emote_radial.is_none() {
            limitations.push(Limitation::FlyingUnsupported);
        }

        let compatible: Vec<&PoseDef> = target
            .poses
            .iter()
            .filter(|p| !p.custom_slot && (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode))
            .filter(|p| match &p.selector {
                PoseSelector::Emote { param, .. }
                | PoseSelector::IdleSlot { param, .. }
                | PoseSelector::IntToggle { param, .. }
                | PoseSelector::LocofixV6Slot { param, .. } => resolve_writable(param).is_some(),
                PoseSelector::LocofixV7Slot { desktop_param, vr_param, .. } => {
                    resolve_writable(if vr_mode { vr_param } else { desktop_param }).is_some()
                }
            })
            .collect();

        let candidates: Vec<&PoseDef> = {
            let mut found = None;
            for &candidate_kind in pose.kind.fallback_order() {
                let matching: Vec<&PoseDef> = compatible.iter().copied().filter(|p| p.kind == candidate_kind).collect();
                if !matching.is_empty() {
                    if candidate_kind != pose.kind {
                        limitations.push(Limitation::KindApproximated { from: pose.kind, to: candidate_kind });
                    }
                    found = Some(matching);
                    break;
                }
            }
            found?
        };

        let chosen = candidates.into_iter().max_by(|a, b| {
            let sa = score_candidate(self, pose, a);
            let sb = score_candidate(self, pose, b);
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        })?;

        let carry_height = pose.height_custom;
        let mut steps: Vec<CarryStep> = Vec::new();
        let mut verify: Vec<ReadbackCond> = Vec::new();
        let rollback: Vec<CarryStep>;
        let mut emote_param_out: Option<String> = None;
        let mut entry_float: Option<f32> = None;
        let mut entry_radial: Option<f32> = None;
        let mut stationary_target = pose.stationary;

        match target.behavior.mode {
            SystemMode::Gogoloco => {
                let emote_actual = resolve_writable("VRCEmote");
                emote_param_out = emote_actual.clone();
                let mut persistent = Vec::new();
                if pose.stationary {
                    if let Some(p) = resolve_writable("Go/Stationary") {
                        persistent.push((p.clone(), OscValue::Bool(true)));
                        verify.push(ReadbackCond::eq_bool(p, true));
                    }
                }
                // Saved by VRChat for the avatar: with a pose press, written only once the pose took (batch 1216 M6).
                let loco_write = pose
                    .no_locomotion
                    .then(|| resolve_writable("Go/Locomotion"))
                    .flatten()
                    .map(|p| (p, OscValue::Bool(true)));
                if !matches!(chosen.selector, PoseSelector::Emote { .. }) {
                    persistent.extend(loco_write.clone());
                }
                let mut emote_pulsed = false;
                let mut base_raw = target.height.as_ref().map(|h| h.neutral_raw).unwrap_or(0.25);

                match &chosen.selector {
                    PoseSelector::Emote { value, default_float, default_radial, .. } => {
                        base_raw = default_float.unwrap_or(base_raw);
                        entry_float = *default_float;
                        entry_radial = *default_radial;
                        if let Some(ref em) = emote_actual {
                            steps.push(CarryStep {
                                label: format!("emote_press_{value}"),
                                sends: vec![(em.clone(), OscValue::Int(*value))],
                                holds_button: Some((em.clone(), OscValue::Int(*value))),
                                min_hold_ms: target.behavior.pulse_ms,
                                expect: Some(ReadbackCond::eq_int(em.clone(), *value)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            steps.push(CarryStep {
                                label: format!("emote_release_{value}"),
                                sends: vec![(em.clone(), OscValue::Int(0))],
                                holds_button: None,
                                min_hold_ms: target.behavior.post_pose_float_delay_ms.max(160),
                                expect: Some(ReadbackCond::eq_int(em.clone(), 0)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            verify.push(ReadbackCond::eq_int(em.clone(), 0));
                            emote_pulsed = true;
                        }
                    }
                    PoseSelector::IdleSlot { posture, param, value, mirror_param } => {
                        if let Some(p) = resolve_writable(param) {
                            persistent.push((p.clone(), OscValue::Int(*value)));
                            verify.push(ReadbackCond::eq_int(p, *value));
                        }
                        if let Some(mp) = mirror_param.as_deref().and_then(&resolve_writable) {
                            persistent.push((mp, OscValue::Bool(pose.mirrored)));
                        }
                        if !persistent.is_empty() {
                            steps.push(CarryStep {
                                label: "persistent_prefs".into(),
                                sends: std::mem::take(&mut persistent),
                                holds_button: None,
                                min_hold_ms: 80,
                                expect: None,
                                expect_timeout_ms: 0,
                                max_retries: 0,
                            });
                        }
                        if !vr_mode && *posture != PostureSlot::Stand {
                            limitations.push(Limitation::DesktopPostureLocal);
                        }
                    }
                    _ => {}
                }

                if pose.mirrored && emote_pulsed {
                    limitations.push(Limitation::PoseMirrorLocal);
                }

                if carry_height {
                    if let Some(ref h) = target.height {
                        if let Some(float_actual) = resolve_writable(&h.param) {
                            let high_actual = h.high_param.as_deref().and_then(&resolve_writable);
                            if let Some((rf, rh, lim)) =
                                h.meters_to_raw(pose.height_offset_m, base_raw, chosen, target_eye, high_actual.is_some())
                            {
                                if let Some(l) = lim {
                                    limitations.push(l);
                                }
                                push_gogo_float_steps(
                                    target,
                                    emote_actual.as_deref(),
                                    &float_actual,
                                    high_actual.as_deref(),
                                    rf,
                                    rh.unwrap_or(0.0),
                                    &mut steps,
                                    &mut verify,
                                );
                            }
                        } else {
                            limitations.push(Limitation::NoFloatOnTarget);
                        }
                    }
                }

                if emote_pulsed {
                    persistent.extend(loco_write);
                    if !persistent.is_empty() {
                        steps.push(CarryStep {
                            label: "saved_prefs".into(),
                            sends: persistent,
                            holds_button: None,
                            min_hold_ms: 40,
                            expect: None,
                            expect_timeout_ms: 0,
                            max_retries: 0,
                        });
                    }
                }

                rollback = build_gogo_rollback(target, emote_actual.as_deref(), resolve_writable("Go/Stationary").as_deref());
            }
            SystemMode::LocofixV7 => {
                let effective_stationary = chosen.stationary_only || (chosen.kind == PoseKind::Stand && pose.stationary);
                stationary_target = effective_stationary;
                let mut sends = Vec::new();
                if let Some(p) = resolve_writable("LocoFix/Stationary") {
                    sends.push((p.clone(), OscValue::Bool(effective_stationary)));
                    verify.push(ReadbackCond::eq_bool(p, effective_stationary));
                }
                let loco_canon = if vr_mode { "LocoFix/VRDisLocomotion" } else { "LocoFix/DesktopDisLocomotion" };
                if pose.no_locomotion {
                    if let Some(p) = resolve_writable(loco_canon) {
                        sends.push((p, OscValue::Bool(true)));
                    }
                }
                let mut pose_expect = None;
                if let PoseSelector::LocofixV7Slot { posture, desktop_param, vr_param, value, .. } = &chosen.selector {
                    let slot_canon = if vr_mode { vr_param } else { desktop_param };
                    if let Some(p) = resolve_writable(slot_canon) {
                        sends.push((p.clone(), OscValue::Int(*value)));
                        pose_expect = Some(ReadbackCond::eq_int(p.clone(), *value));
                        verify.push(ReadbackCond::eq_int(p, *value));
                    }
                    if vr_mode {
                        let mode_val = match posture {
                            PostureSlot::Stand => target.behavior.vr_pose_mode_stand.unwrap_or(1),
                            PostureSlot::Crouch => target.behavior.vr_pose_mode_crouch.unwrap_or(2),
                            PostureSlot::Prone => target.behavior.vr_pose_mode_prone.unwrap_or(3),
                        };
                        if let Some(p) = resolve_writable("LocoFix/VRPoseMode") {
                            sends.push((p.clone(), OscValue::Int(mode_val)));
                            pose_expect = Some(ReadbackCond::eq_int(p.clone(), mode_val));
                            verify.push(ReadbackCond::eq_int(p, mode_val));
                        }
                    } else if *posture != PostureSlot::Stand {
                        limitations.push(Limitation::DesktopPostureLocal);
                    }
                }
                if !sends.is_empty() {
                    steps.push(CarryStep {
                        label: "locofix_v7_pose".into(),
                        sends,
                        holds_button: None,
                        min_hold_ms: 120,
                        expect: pose_expect,
                        expect_timeout_ms: 800,
                        max_retries: 2,
                    });
                }

                if carry_height {
                    if let Some(ref h) = target.height {
                        if let Some(float_actual) = resolve_writable(&h.param) {
                            if let Some((raw_f, _, lim)) =
                                h.meters_to_raw(pose.height_offset_m, h.neutral_raw, chosen, target_eye, false)
                            {
                                if let Some(l) = lim {
                                    limitations.push(l);
                                }
                                let reapply = h.reapply_param.as_deref().and_then(&resolve_writable);
                                push_locofix_float_steps(target, &float_actual, reapply.as_deref(), raw_f, &mut steps, &mut verify);
                            }
                        } else {
                            limitations.push(Limitation::NoFloatOnTarget);
                        }
                    }
                }

                rollback = build_locofix_v7_rollback(
                    target,
                    resolve_writable("LocoFix/VRPoseMode").as_deref(),
                    resolve_writable("LocoFix/Stationary").as_deref(),
                    resolve_writable("LocoFix/LocoFloat").as_deref(),
                    resolve_writable("LocoFix/LocoFloatReset").as_deref(),
                );
            }
            SystemMode::LocofixV6 => {
                let effective_stationary = chosen.stationary_only || (chosen.kind == PoseKind::Stand && pose.stationary);
                stationary_target = effective_stationary;
                let mut sends = Vec::new();
                if let Some(p) = resolve_writable("LocoStationary") {
                    sends.push((p.clone(), OscValue::Bool(effective_stationary)));
                    verify.push(ReadbackCond::eq_bool(p, effective_stationary));
                }
                if pose.no_locomotion {
                    if let Some(p) = resolve_writable("DisLoco") {
                        sends.push((p, OscValue::Bool(true)));
                    }
                }
                let mut pose_expect = None;
                if let PoseSelector::LocofixV6Slot { posture, param, value, .. } = &chosen.selector {
                    if let Some(p) = resolve_writable(param) {
                        sends.push((p.clone(), OscValue::Float(*value)));
                        pose_expect = Some(ReadbackCond::eq_float(p.clone(), *value, 0.03));
                        verify.push(ReadbackCond::eq_float(p, *value, 0.03));
                    }
                    if *posture != PostureSlot::Stand {
                        limitations.push(Limitation::DesktopPostureLocal);
                    }
                }
                if !sends.is_empty() {
                    steps.push(CarryStep {
                        label: "locofix_v6_pose".into(),
                        sends,
                        holds_button: None,
                        min_hold_ms: 120,
                        expect: pose_expect,
                        expect_timeout_ms: 800,
                        max_retries: 2,
                    });
                }

                if carry_height {
                    if let Some(ref h) = target.height {
                        if let Some(float_actual) = resolve_writable(&h.param) {
                            if let Some((raw_f, _, lim)) =
                                h.meters_to_raw(pose.height_offset_m, h.neutral_raw, chosen, target_eye, false)
                            {
                                if let Some(l) = lim {
                                    limitations.push(l);
                                }
                                let reapply = h.reapply_param.as_deref().and_then(&resolve_writable);
                                push_locofix_float_steps(target, &float_actual, reapply.as_deref(), raw_f, &mut steps, &mut verify);
                            }
                        } else {
                            limitations.push(Limitation::NoFloatOnTarget);
                        }
                    }
                }

                rollback = build_locofix_v6_rollback(
                    resolve_writable("LocoStationary").as_deref(),
                    resolve_writable("LocoFloat").as_deref(),
                );
            }
            SystemMode::Nirvash => {
                let mut sit_code = 0;
                let mut sends = Vec::new();
                let mut pose_expect = None;
                if let PoseSelector::IntToggle { param, value } = &chosen.selector {
                    sit_code = *value;
                    if let Some(p) = resolve_writable(param) {
                        sends.push((p.clone(), OscValue::Int(*value)));
                        pose_expect = Some(ReadbackCond::eq_int(p.clone(), *value));
                        verify.push(ReadbackCond::eq_int(p, *value));
                    }
                }
                if carry_height {
                    if let Some(ref h) = target.height {
                        if let Some(p) = resolve_writable(&h.param) {
                            if let Some((raw_f, _, lim)) =
                                h.meters_to_raw(pose.height_offset_m, h.neutral_raw, chosen, target_eye, false)
                            {
                                if let Some(l) = lim {
                                    limitations.push(l);
                                }
                                sends.push((p.clone(), OscValue::Float(raw_f)));
                                verify.push(ReadbackCond::eq_float(p, raw_f, 0.03));
                            }
                        }
                    }
                }
                let settle_ms = target.behavior.post_pose_loco_delay_ms.max(220);
                if !sends.is_empty() {
                    steps.push(CarryStep {
                        label: "nirvash_pose".into(),
                        sends,
                        holds_button: None,
                        min_hold_ms: settle_ms,
                        expect: pose_expect,
                        expect_timeout_ms: 800,
                        max_retries: 2,
                    });
                }
                // Nirvash entry drivers overwrite `Locomotion` on pose entry: write `Locomotion` in Step 2 AFTER
                // pose entry completes! Note Desktop Lay (1..=3) forces Locomotion=false via LocoNotAllowed4Pose.
                let desktop_lay_locked = !vr_mode && (1..=3).contains(&sit_code);
                let desired_loco = !pose.stationary && !desktop_lay_locked;
                if sit_code != 0 {
                    if let Some(loco_p) = resolve_writable("Locomotion") {
                        steps.push(CarryStep {
                            label: "nirvash_locomotion".into(),
                            sends: vec![(loco_p.clone(), OscValue::Bool(desired_loco))],
                            holds_button: None,
                            min_hold_ms: 80,
                            expect: Some(ReadbackCond::eq_bool(loco_p.clone(), desired_loco)),
                            expect_timeout_ms: 800,
                            max_retries: 2,
                        });
                        verify.push(ReadbackCond::eq_bool(loco_p, desired_loco));
                    }
                }
                rollback = build_nirvash_rollback(
                    resolve_writable("SittingAnim").as_deref(),
                    carry_height.then(|| resolve_writable("PlaySpace")).flatten().as_deref(),
                );
            }
        }

        let messages = flatten_steps_to_messages(&steps);
        Some(PosePlan {
            target_system_id: target.id.clone(),
            target_system_name: target.name.clone(),
            target_pose_id: chosen.id.clone(),
            exact: false,
            steps,
            verify,
            rollback,
            messages,
            limitations,
            emote_param: emote_param_out,
            entry_float,
            entry_radial,
            stationary_target,
            pose_flag: None,
            height: None,
        })
    }

    fn plan_exact(
        &self,
        target: &SystemDef,
        resolve_writable: &dyn Fn(&str) -> Option<String>,
        pose: &NeutralPose,
        origin: &ExactOrigin,
        vr_mode: bool,
    ) -> PosePlan {
        let mut steps: Vec<CarryStep> = Vec::new();
        let mut verify: Vec<ReadbackCond> = Vec::new();
        let rollback: Vec<CarryStep>;
        let mut limitations: Vec<Limitation> = Vec::new();
        let mut emote_param_out: Option<String> = None;
        let mut entry_float: Option<f32> = None;
        let mut entry_radial: Option<f32> = None;
        let stationary_target = pose.stationary;

        match target.behavior.mode {
            SystemMode::Gogoloco => {
                let emote_actual = resolve_writable("VRCEmote");
                emote_param_out = emote_actual.clone();
                let mut persistent = Vec::new();
                // What VRChat saves for the avatar (`Go/Locomotion`) is written only once the pose took: a carry that
                // fails or that the wearer takes over leaves the avatar's own saved setting as it was (batch 1216 M6).
                let mut saved_writes = Vec::new();

                // Carry unsaved active controls (Go/Stationary) and explicit non-default Go/Locomotion.
                // Do NOT clobber target avatar's saved idle preferences when carrying an emote pose or flying!
                let carrying_idle = origin.active_emote.is_none() && !pose.flying;
                for p in &target.parameters {
                    if matches!(
                        p.role,
                        ParamRole::PoseEmote
                            | ParamRole::FloatHeight
                            | ParamRole::FloatHeightHigh
                            | ParamRole::PoseRadial
                            | ParamRole::Other
                    ) {
                        continue;
                    }
                    if p.saved && !carrying_idle {
                        // Only override Go/Locomotion if source explicitly had no_locomotion enabled.
                        if p.role != ParamRole::NoLocomotion || !pose.no_locomotion {
                            continue;
                        }
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        // Avoid writing default values onto saved parameters unnecessarily.
                        if p.saved && *val == p.default_osc() && !carrying_idle {
                            continue;
                        }
                        if let Some(actual) = resolve_writable(&p.name) {
                            if p.role == ParamRole::Stationary {
                                verify.push(ReadbackCond::eq_bool(actual.clone(), val.truthy()));
                            }
                            if p.saved && !carrying_idle {
                                saved_writes.push((actual, val.clone()));
                            } else {
                                persistent.push((actual, val.clone()));
                            }
                        }
                    }
                }
                if origin.active_emote.is_some() {
                    // A pose is the first write. Stationary and saved preferences can wait for acceptance.
                    saved_writes.append(&mut persistent);
                }
                if !persistent.is_empty() {
                    steps.push(CarryStep {
                        label: "persistent_prefs".into(),
                        sends: persistent,
                        holds_button: None,
                        min_hold_ms: 40,
                        expect: None,
                        expect_timeout_ms: 0,
                        max_retries: 0,
                    });
                }

                if pose.flying {
                    if let Some(fc) = origin
                        .fly_emote
                        .or(if pose.fly_trigger_mode && vr_mode {
                            target.behavior.fly_emote_trigger
                        } else {
                            target.behavior.fly_emote_radial
                        })
                    {
                        let effective_fc = if !vr_mode && Some(fc) == target.behavior.fly_emote_trigger {
                            target.behavior.fly_emote_radial.unwrap_or(123)
                        } else {
                            fc
                        };
                        if let Some(ref em) = emote_actual {
                            steps.push(CarryStep {
                                label: format!("fly_toggle_{effective_fc}"),
                                sends: vec![(em.clone(), OscValue::Int(effective_fc))],
                                holds_button: None, // Fly is a Toggle, NOT released to 0!
                                min_hold_ms: 120,
                                expect: Some(ReadbackCond::eq_int(em.clone(), effective_fc)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            verify.push(ReadbackCond::eq_int(em.clone(), effective_fc));
                        }
                    }
                } else {
                    // Pulse active pose emote (Button: press N, hold >= pulse_ms, release to 0).
                    if let Some(code) = origin.active_emote {
                        if let Some(target_pose) = target
                            .poses
                            .iter()
                            .find(|p| matches!(p.selector, PoseSelector::Emote { value, .. } if value == code))
                        {
                            if let PoseSelector::Emote { default_float, default_radial, .. } = target_pose.selector {
                                entry_float = default_float;
                                entry_radial = default_radial;
                            }
                        }
                        if let Some(ref em) = emote_actual {
                            steps.push(CarryStep {
                                label: format!("emote_press_{code}"),
                                sends: vec![(em.clone(), OscValue::Int(code))],
                                holds_button: Some((em.clone(), OscValue::Int(code))),
                                min_hold_ms: target.behavior.pulse_ms,
                                expect: Some(ReadbackCond::eq_int(em.clone(), code)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            steps.push(CarryStep {
                                label: format!("emote_release_{code}"),
                                sends: vec![(em.clone(), OscValue::Int(0))],
                                holds_button: None,
                                min_hold_ms: target.behavior.post_pose_float_delay_ms.max(160),
                                expect: Some(ReadbackCond::eq_int(em.clone(), 0)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            verify.push(ReadbackCond::eq_int(em.clone(), 0));
                        }
                    }

                    // Write custom Go/PoseRadial AFTER pose entry so Left Init does not overwrite it!
                    if let Some(radial) = origin.pose_radial {
                        if let Some(rad_p) = resolve_writable("Go/PoseRadial") {
                            steps.push(CarryStep {
                                label: "pose_radial".into(),
                                sends: vec![(rad_p.clone(), OscValue::Float(radial))],
                                holds_button: None,
                                min_hold_ms: 60,
                                expect: Some(ReadbackCond::eq_float(rad_p.clone(), radial, 0.025)),
                                expect_timeout_ms: 600,
                                max_retries: 1,
                            });
                            verify.push(ReadbackCond::eq_float(rad_p, radial, 0.025));
                        }
                    }

                    // Apply exact Go/Float (and Go/Height when writable) via RadialPuppet hold (emote 125 held >= 320ms > 238ms).
                    if pose.height_custom {
                        if let Some(rf) = origin.raw_float {
                            let float_actual = resolve_writable("Go/Float");
                            let high_actual = resolve_writable("Go/Height");
                            if let Some(ref fa) = float_actual {
                                let rh = if high_actual.is_some() { origin.raw_height.unwrap_or(0.0) } else { 0.0 };
                                push_gogo_float_steps(
                                    target,
                                    emote_actual.as_deref(),
                                    fa,
                                    high_actual.as_deref(),
                                    rf,
                                    rh,
                                    &mut steps,
                                    &mut verify,
                                );
                            } else {
                                limitations.push(Limitation::NoFloatOnTarget);
                            }
                        }
                    }
                }
                if !saved_writes.is_empty() {
                    steps.push(CarryStep {
                        label: "saved_prefs".into(),
                        sends: saved_writes,
                        holds_button: None,
                        min_hold_ms: 40,
                        expect: None,
                        expect_timeout_ms: 0,
                        max_retries: 0,
                    });
                }

                rollback = build_gogo_rollback(
                    target,
                    emote_actual.as_deref(),
                    resolve_writable("Go/Stationary").as_deref(),
                );
            }
            SystemMode::LocofixV7 | SystemMode::LocofixV6 => {
                let mut pose_sends = Vec::new();
                let mut pose_expect = None;
                let mut raw_float_val: Option<f32> = origin.raw_float;

                for p in &target.parameters {
                    if matches!(
                        p.role,
                        ParamRole::FloatReapply | ParamRole::FloatReset | ParamRole::Other | ParamRole::NoLocomotionFbt
                    ) {
                        continue;
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        if p.role == ParamRole::FloatHeight {
                            raw_float_val = osc_as_f32(Some(val));
                            continue;
                        }
                        if let Some(actual) = resolve_writable(&p.name) {
                            if matches!(
                                p.role,
                                ParamRole::PoseIndex
                                    | ParamRole::VrPoseMode
                                    | ParamRole::StandIdle
                                    | ParamRole::CrouchIdle
                                    | ParamRole::ProneIdle
                                    | ParamRole::VrStandIdle
                                    | ParamRole::VrCrouchIdle
                                    | ParamRole::VrProneIdle
                            ) {
                                pose_expect = Some(ReadbackCond::Equals {
                                    param: actual.clone(),
                                    value: val.clone(),
                                    tol: 0.03,
                                });
                                verify.push(ReadbackCond::Equals {
                                    param: actual.clone(),
                                    value: val.clone(),
                                    tol: 0.03,
                                });
                            } else if p.role == ParamRole::Stationary {
                                verify.push(ReadbackCond::eq_bool(actual.clone(), val.truthy()));
                            }
                            pose_sends.push((actual, val.clone()));
                        }
                    }
                }
                if !pose_sends.is_empty() {
                    steps.push(CarryStep {
                        label: "locofix_exact_pose".into(),
                        sends: pose_sends,
                        holds_button: None,
                        min_hold_ms: 120,
                        expect: pose_expect,
                        expect_timeout_ms: 800,
                        max_retries: 2,
                    });
                }
                if pose.height_custom || raw_float_val.is_some_and(|rf| (rf - 0.25).abs() >= 0.015) {
                    if let Some(rf) = raw_float_val {
                        if let Some(h) = target.height.as_ref() {
                            if let Some(float_actual) = resolve_writable(&h.param) {
                                let reapply = h.reapply_param.as_deref().and_then(&resolve_writable);
                                push_locofix_float_steps(
                                    target,
                                    &float_actual,
                                    reapply.as_deref(),
                                    rf,
                                    &mut steps,
                                    &mut verify,
                                );
                            } else {
                                limitations.push(Limitation::NoFloatOnTarget);
                            }
                        }
                    }
                }

                rollback = if target.behavior.mode == SystemMode::LocofixV7 {
                    build_locofix_v7_rollback(
                        target,
                        resolve_writable("LocoFix/VRPoseMode").as_deref(),
                        resolve_writable("LocoFix/Stationary").as_deref(),
                        resolve_writable("LocoFix/LocoFloat").as_deref(),
                        resolve_writable("LocoFix/LocoFloatReset").as_deref(),
                    )
                } else {
                    build_locofix_v6_rollback(
                        resolve_writable("LocoStationary").as_deref(),
                        resolve_writable("LocoFloat").as_deref(),
                    )
                };
            }
            SystemMode::Nirvash => {
                // Step 1: SittingAnim (+ PlaySpace / PoseSpace if custom/present).
                // Step 2 (after entry driver settle >= 220ms): Locomotion!
                let mut pose_sends = Vec::new();
                let mut pose_expect = None;
                let mut sit_code = 0;
                let mut wrote_playspace = false;
                for p in &target.parameters {
                    if matches!(p.role, ParamRole::ResetPose | ParamRole::Stationary) {
                        continue;
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        if p.role == ParamRole::PoseIndex {
                            sit_code = osc_as_i32(Some(val)).unwrap_or(0);
                        }
                        if p.saved && *val == p.default_osc() && p.role != ParamRole::FloatHeight {
                            continue;
                        }
                        if let Some(actual) = resolve_writable(&p.name) {
                            if p.role == ParamRole::PoseIndex {
                                pose_expect = Some(ReadbackCond::eq_int(actual.clone(), sit_code));
                                verify.push(ReadbackCond::eq_int(actual.clone(), sit_code));
                            } else if p.role == ParamRole::FloatHeight {
                                wrote_playspace = true;
                                if let Some(f) = osc_as_f32(Some(val)) {
                                    verify.push(ReadbackCond::eq_float(actual.clone(), f, 0.03));
                                }
                            }
                            pose_sends.push((actual, val.clone()));
                        }
                    }
                }
                if !wrote_playspace && pose.height_custom {
                    if let (Some(rf), Some(ps_actual)) = (origin.raw_float, resolve_writable("PlaySpace")) {
                        pose_sends.push((ps_actual.clone(), OscValue::Float(rf)));
                        verify.push(ReadbackCond::eq_float(ps_actual, rf, 0.03));
                    }
                }
                let settle_ms = target.behavior.post_pose_loco_delay_ms.max(220);
                if !pose_sends.is_empty() {
                    steps.push(CarryStep {
                        label: "nirvash_exact_pose".into(),
                        sends: pose_sends,
                        holds_button: None,
                        min_hold_ms: settle_ms,
                        expect: pose_expect,
                        expect_timeout_ms: 800,
                        max_retries: 2,
                    });
                }
                let desktop_lay_locked = !vr_mode && (1..=3).contains(&sit_code);
                if sit_code != 0 {
                    if let Some(loco_val) = origin.raw_params.get("Locomotion") {
                        let desired = loco_val.truthy() && !desktop_lay_locked;
                        if let Some(loco_p) = resolve_writable("Locomotion") {
                            steps.push(CarryStep {
                                label: "nirvash_locomotion".into(),
                                sends: vec![(loco_p.clone(), OscValue::Bool(desired))],
                                holds_button: None,
                                min_hold_ms: 80,
                                expect: Some(ReadbackCond::eq_bool(loco_p.clone(), desired)),
                                expect_timeout_ms: 800,
                                max_retries: 2,
                            });
                            verify.push(ReadbackCond::eq_bool(loco_p, desired));
                        }
                    }
                }
                rollback = build_nirvash_rollback(
                    resolve_writable("SittingAnim").as_deref(),
                    resolve_writable("PlaySpace").as_deref(),
                );
            }
        }

        let messages = flatten_steps_to_messages(&steps);
        PosePlan {
            target_system_id: target.id.clone(),
            target_system_name: target.name.clone(),
            target_pose_id: origin.pose_id.clone().unwrap_or_else(|| "exact".into()),
            exact: true,
            steps,
            verify,
            rollback,
            messages,
            limitations,
            emote_param: emote_param_out,
            entry_float,
            entry_radial,
            stationary_target,
            pose_flag: None,
            height: None,
        }
    }
}

fn push_gogo_float_steps(
    target: &SystemDef,
    emote_actual: Option<&str>,
    float_actual: &str,
    high_actual: Option<&str>,
    rf: f32,
    rh: f32,
    steps: &mut Vec<CarryStep>,
    verify: &mut Vec<ReadbackCond>,
) {
    let mut press_sends = Vec::new();
    let mut holds = None;
    if let (Some(apply_emote), Some(em)) = (target.behavior.float_emote, emote_actual) {
        press_sends.push((em.to_string(), OscValue::Int(apply_emote)));
        holds = Some((em.to_string(), OscValue::Int(apply_emote)));
    }
    press_sends.push((float_actual.to_string(), OscValue::Float(rf)));
    if let Some(ha) = high_actual {
        let high_val = if rf > target.height.as_ref().and_then(|h| h.high_threshold_raw).unwrap_or(1.0) {
            rh
        } else {
            0.0
        };
        press_sends.push((ha.to_string(), OscValue::Float(high_val)));
        // The height above Go/Float's range is the wearer's too: checked as Go/Float is (batch 1216 H2).
        verify.push(ReadbackCond::eq_float(ha.to_string(), high_val, 0.03));
    }
    steps.push(CarryStep {
        label: "gogo_float_press".into(),
        sends: press_sends,
        holds_button: holds,
        // Must exceed Timer Regulator's Pose Space Init (0.0167s / 0.07 = 238ms) so Timer 125 sets Go/PosePlaySpace=1!
        min_hold_ms: target.behavior.float_pulse_ms.max(300),
        expect: Some(ReadbackCond::eq_float(float_actual.to_string(), rf, 0.025)),
        expect_timeout_ms: 900,
        max_retries: 2,
    });
    verify.push(ReadbackCond::eq_float(float_actual.to_string(), rf, 0.03));

    if let (Some(_), Some(em)) = (target.behavior.float_emote, emote_actual) {
        steps.push(CarryStep {
            label: "gogo_float_release".into(),
            sends: vec![(em.to_string(), OscValue::Int(0))],
            holds_button: None,
            // Wait past Pose Space End (0.0167s / 0.05 = 333ms) for clean FloatEnd=0 / FloatFactor=0 settle.
            min_hold_ms: target.behavior.post_float_release_ms.max(360),
            expect: Some(ReadbackCond::eq_int(em.to_string(), 0)),
            expect_timeout_ms: 800,
            max_retries: 2,
        });
        verify.push(ReadbackCond::eq_int(em.to_string(), 0));
    }
}

fn push_locofix_float_steps(
    target: &SystemDef,
    float_actual: &str,
    reapply_actual: Option<&str>,
    raw_f: f32,
    steps: &mut Vec<CarryStep>,
    verify: &mut Vec<ReadbackCond>,
) {
    let mut press_sends = vec![(float_actual.to_string(), OscValue::Float(raw_f))];
    let mut holds = None;
    if let Some(ra) = reapply_actual {
        press_sends.push((ra.to_string(), OscValue::Bool(true)));
        holds = Some((ra.to_string(), OscValue::Bool(true)));
    }
    steps.push(CarryStep {
        label: "locofix_float_press".into(),
        sends: press_sends,
        holds_button: holds,
        min_hold_ms: target.behavior.pulse_ms,
        expect: Some(ReadbackCond::eq_float(float_actual.to_string(), raw_f, 0.025)),
        expect_timeout_ms: 800,
        max_retries: 2,
    });
    verify.push(ReadbackCond::eq_float(float_actual.to_string(), raw_f, 0.03));
    if let Some(ra) = reapply_actual {
        steps.push(CarryStep {
            label: "locofix_float_release".into(),
            sends: vec![(ra.to_string(), OscValue::Bool(false))],
            holds_button: None,
            min_hold_ms: 80,
            expect: Some(ReadbackCond::eq_bool(ra.to_string(), false)),
            expect_timeout_ms: 800,
            max_retries: 2,
        });
        verify.push(ReadbackCond::eq_bool(ra.to_string(), false));
    }
}

fn build_gogo_rollback(target: &SystemDef, emote_actual: Option<&str>, stat_actual: Option<&str>) -> Vec<CarryStep> {
    let mut out = Vec::new();
    let reset = target.behavior.reset_emote.unwrap_or(255);
    if let Some(em) = emote_actual {
        let mut s1 = vec![(em.to_string(), OscValue::Int(reset))];
        if let Some(st) = stat_actual {
            s1.push((st.to_string(), OscValue::Bool(false)));
        }
        out.push(CarryStep {
            label: "rollback_reset_press".into(),
            sends: s1,
            holds_button: Some((em.to_string(), OscValue::Int(reset))),
            min_hold_ms: target.behavior.pulse_ms,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        });
        out.push(CarryStep {
            label: "rollback_reset_release".into(),
            sends: vec![(em.to_string(), OscValue::Int(0))],
            holds_button: None,
            min_hold_ms: 60,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        });
    }
    out
}

fn build_locofix_v7_rollback(
    target: &SystemDef,
    vr_mode_p: Option<&str>,
    stat_p: Option<&str>,
    float_p: Option<&str>,
    reset_p: Option<&str>,
) -> Vec<CarryStep> {
    let mut sends = Vec::new();
    if let Some(p) = vr_mode_p {
        sends.push((p.to_string(), OscValue::Int(0)));
    }
    if let Some(p) = stat_p {
        sends.push((p.to_string(), OscValue::Bool(false)));
    }
    if let Some(p) = float_p {
        sends.push((p.to_string(), OscValue::Float(0.25)));
    }
    let mut holds = None;
    if let Some(p) = reset_p {
        sends.push((p.to_string(), OscValue::Bool(true)));
        holds = Some((p.to_string(), OscValue::Bool(true)));
    }
    let mut out = Vec::new();
    if !sends.is_empty() {
        out.push(CarryStep {
            label: "rollback_locofix_v7".into(),
            sends,
            holds_button: holds,
            min_hold_ms: target.behavior.pulse_ms,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        });
    }
    if let Some(p) = reset_p {
        out.push(CarryStep {
            label: "rollback_locofix_v7_release".into(),
            sends: vec![(p.to_string(), OscValue::Bool(false))],
            holds_button: None,
            min_hold_ms: 40,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        });
    }
    out
}

fn build_locofix_v6_rollback(stat_p: Option<&str>, float_p: Option<&str>) -> Vec<CarryStep> {
    let mut sends = Vec::new();
    if let Some(p) = stat_p {
        sends.push((p.to_string(), OscValue::Bool(false)));
    }
    if let Some(p) = float_p {
        sends.push((p.to_string(), OscValue::Float(0.25)));
    }
    if sends.is_empty() {
        Vec::new()
    } else {
        vec![CarryStep {
            label: "rollback_locofix_v6".into(),
            sends,
            holds_button: None,
            min_hold_ms: 40,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        }]
    }
}

fn build_nirvash_rollback(sit_p: Option<&str>, play_p: Option<&str>) -> Vec<CarryStep> {
    let mut sends = Vec::new();
    if let Some(p) = sit_p {
        sends.push((p.to_string(), OscValue::Int(0)));
    }
    if let Some(p) = play_p {
        sends.push((p.to_string(), OscValue::Float(0.0)));
    }
    if sends.is_empty() {
        Vec::new()
    } else {
        vec![CarryStep {
            label: "rollback_nirvash".into(),
            sends,
            holds_button: None,
            min_hold_ms: 40,
            expect: None,
            expect_timeout_ms: 0,
            max_retries: 0,
        }]
    }
}

fn flatten_steps_to_messages(steps: &[CarryStep]) -> Vec<ScheduledMessage> {
    let mut out = Vec::new();
    let mut t_ms = 0u64;
    for step in steps {
        for (p, v) in &step.sends {
            out.push(ScheduledMessage { delay_ms: t_ms, param: p.clone(), value: v.clone() });
        }
        t_ms = t_ms.saturating_add(step.min_hold_ms);
    }
    out
}

/// Checks if a parameter name belongs to any supported locomotion system in the shipped catalog.
pub fn is_pose_parameter(name: &str) -> bool {
    Catalog::shipped().is_pose_parameter(name)
}

/// Checks if a parameter name should be fed into [`PoseCarryMachine::on_incoming_parameter`].
pub fn is_watched_parameter(name: &str) -> bool {
    is_pose_parameter(name)
        || matches!(
            name,
            "Upright"
                | "VRMode"
                | "VelocityMagnitude"
                | "Seated"
                | "Grounded"
                | "AFK"
                | "TrackingType"
                | "EyeHeightAsMeters"
                | "InStation"
        )
}

/// Actions returned by [`PoseCarryMachine`] for the runtime to execute.
#[derive(Clone, Debug, PartialEq)]
pub enum CarryAction {
    None,
    /// Apply the planned pose sequence to VRChat.
    Apply(PosePlan),
    /// The target avatar has no supported locomotion system.
    UnsupportedTarget,
    /// The wait for the target expired.
    Done,
}

/// What carrying the pose over an avatar switch came to, for the wearer: a notice and the Avatar state sheet's line.
/// Read off the carry's own trace (one per ending), so every path that ends a carry says it the same way.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum CarryReport {
    /// The new avatar took the pose (`system_id`: its add-on).
    Kept { system_id: String },
    /// The new avatar took only part of it (it did not answer every step).
    NotFullyRestored { system_id: String },
    /// The new avatar has no sitting or lying add-on N4N0 knows.
    NoAddon,
    /// The new avatar's add-on has no pose close to the one held.
    NoMatchingPose { system_id: String },
    /// The pose held was taken before N4N0 watched: which one it is, nothing says.
    UnknownPose,
    /// The new avatar never said its parameters in time.
    NoAnswer,
}

impl CarryReport {
    /// The report a carry trace ends with, if it is an ending the wearer is told of. A carry the wearer took over
    /// (a press of their own while it waited or played) ends silently: they chose.
    pub fn from_trace(ev: &TraceEvent) -> Option<Self> {
        match ev.kind {
            TraceKind::Verified => Some(Self::Kept { system_id: ev.target_system.clone().unwrap_or_default() }),
            TraceKind::FailedRollback => {
                Some(Self::NotFullyRestored { system_id: ev.target_system.clone().unwrap_or_default() })
            }
            TraceKind::UnsupportedTarget => Some(match &ev.target_system {
                Some(id) => Self::NoMatchingPose { system_id: id.clone() },
                None => Self::NoAddon,
            }),
            TraceKind::PoseUnknown => Some(Self::UnknownPose),
            TraceKind::Timeout => Some(Self::NoAnswer),
            _ => None,
        }
    }

    /// Whether the pose was kept.
    pub fn kept(&self) -> bool {
        matches!(self, Self::Kept { .. })
    }
}

/// An add-on's name as people know it, without its version, from a catalog id or name (`gogoloco_1_8_3`,
/// `GoGo Loco 1.8.6`): what the wearer reads.
pub fn addon_display_name(id_or_name: &str) -> &str {
    let s = id_or_name.to_ascii_lowercase();
    if s.starts_with("gogoloco") || s.starts_with("gogo loco") {
        "GoGo Loco" // i18n: not shown (a product's name)
    } else if s.starts_with("locofix") || s.starts_with("wetcat") {
        "WetCat's Locomotion" // i18n: not shown (a product's name)
    } else if s.starts_with("nirvash") {
        "Nirvash's Lay/Sitting" // i18n: not shown (a product's name)
    } else {
        id_or_name
    }
}

#[derive(Clone, Debug)]
struct PendingCarry {
    pose: NeutralPose,
    target_avatar: String,
    started_at: Instant,
}

#[derive(Clone, Debug)]
enum CarryPhase {
    Idle,
    WaitingForParams(PendingCarry),
}

/// Deterministic state machine for live pose tracking, local OSC config + OSCQuery + live-OSC detection,
/// post-switch readiness settling, dual-system selection, one-shot transfer, and cancellation on player takeover.
#[derive(Clone, Debug)]
pub struct PoseCarryMachine {
    catalog: &'static Catalog,
    current_avatar: Option<String>,
    /// All locomotion systems detected on the currently worn avatar (primary first).
    detected_systems: Vec<DetectedSystem>,
    /// Merged parameter schema for the current avatar (local OSC config + OSCQuery + live OSC).
    schema: AvatarSchema,
    /// Continuously updated live parameter values from startup / last avatar change.
    values: BTreeMap<String, OscValue>,
    /// The GoGo Loco pose last chosen from the menu (its `VRCEmote` code), until the add-on itself would leave it.
    last_pose_emote: Option<i32>,
    active_fly_emote: Option<i32>,
    /// GoGo Loco's own `Go/Pose` as the avatar last said it (`None`: this avatar never said it, older GoGo Loco).
    /// While it says `false` no pose is in force, whatever was pressed.
    go_pose: Option<bool>,
    /// A pose press came after `Go/Pose` last rose: when the old pose's `Go/Pose` falls next, it is the old pose ending
    /// for this new one, which stays.
    press_pending: bool,
    /// Preserved across avatar switches so VR mode isn't lost if VRChat doesn't resend `VRMode`.
    vr_mode: bool,
    eye_height_m: Option<f32>,
    /// True once OSCQuery confirmed the current avatar with a non-empty parameter set.
    oscquery_confirmed: bool,
    /// Timestamp of the first live OSC parameter received for the current avatar.
    first_param_at: Option<Instant>,
    /// Pending diagnostic traces to be flushed by the runtime.
    traces: Vec<TraceEvent>,
    phase: CarryPhase,
    /// The carry dispatched to the avatar worn and still playing (with when): an avatar switch before that avatar took
    /// the pose carries this pose on, not the half-loaded avatar's (batch 1216 M7).
    in_flight: Option<(PendingCarry, Instant)>,
    /// How many times OSCQuery showed this avatar loaded, and when first: a first read may be partial, so an avatar is
    /// said to have no add-on only after a second one (batch 1216 M5).
    looks: u8,
    last_look_at: Option<Instant>,
    first_look_at: Option<Instant>,
    /// The avatar worn sent a locomotion add-on's own parameter itself (not VRChat's built-ins alone): with no OSCQuery
    /// read, that is what lets a carry press anything (VRChat's OSC config file may be an older upload's, batch 1216 H3).
    addon_evidence: bool,
    /// Parameter names this avatar sent itself since it loaded (kept when an OSCQuery read replaces the schema).
    live_names: BTreeSet<String>,
    /// OSCQuery can expose only a prefix of a menu during load. A clock or a cached
    /// file cannot confirm a version inferred from missing controls.
    last_tree: Option<(AvatarSchema, Instant)>,
    stable_tree: bool,
}

impl Default for PoseCarryMachine {
    fn default() -> Self {
        Self::shipped()
    }
}

impl PoseCarryMachine {
    fn new(catalog: &'static Catalog) -> Self {
        Self {
            catalog,
            current_avatar: None,
            detected_systems: Vec::new(),
            schema: AvatarSchema::new(),
            values: BTreeMap::new(),
            last_pose_emote: None,
            active_fly_emote: None,
            go_pose: None,
            press_pending: false,
            vr_mode: false,
            eye_height_m: None,
            oscquery_confirmed: false,
            first_param_at: None,
            traces: Vec::new(),
            phase: CarryPhase::Idle,
            in_flight: None,
            looks: 0,
            last_look_at: None,
            first_look_at: None,
            addon_evidence: false,
            live_names: BTreeSet::new(),
            last_tree: None,
            stable_tree: false,
        }
    }

    pub fn shipped() -> Self {
        Self::new(Catalog::shipped())
    }

    pub fn catalog(&self) -> &Catalog {
        self.catalog
    }

    pub fn current_system(&self) -> Option<&DetectedSystem> {
        self.detected_systems.first()
    }

    pub fn detected_systems(&self) -> &[DetectedSystem] {
        &self.detected_systems
    }

    pub fn live_values(&self) -> &BTreeMap<String, OscValue> {
        &self.values
    }

    /// The GoGo Loco pose in force (its emote code), as far as N4N0 saw it chosen: `None` once the add-on left it.
    pub fn last_pose_emote(&self) -> Option<i32> {
        self.last_pose_emote.filter(|_| self.go_pose != Some(false))
    }

    /// The avatar says it is in a GoGo Loco pose (`Go/Pose`) that N4N0 never saw chosen (taken before it watched).
    pub fn pose_unknown(&self) -> bool {
        self.go_pose == Some(true) && self.last_pose_emote.is_none() && self.active_fly_emote.is_none()
    }

    pub fn drain_traces(&mut self) -> Vec<TraceEvent> {
        std::mem::take(&mut self.traces)
    }

    pub fn cancel(&mut self) {
        self.in_flight = None;
        if matches!(self.phase, CarryPhase::WaitingForParams(_)) {
            let mut tr = TraceEvent::new(TraceKind::Aborted);
            tr.reason = Some("cancelled_while_waiting".into());
            self.traces.push(tr);
        }
        self.phase = CarryPhase::Idle;
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, CarryPhase::Idle)
    }

    /// Updates the current avatar's eye height in metres (from `/avatar/eyeheight`).
    pub fn on_eye_height(&mut self, height_m: f32) {
        if height_m.is_finite() && height_m > 0.1 && height_m < 10.0 {
            self.eye_height_m = Some(height_m);
        }
    }

    /// Next deadline at which [`Self::tick`] should be called (either settle-ready or wait-timeout).
    pub fn next_due(&self) -> Option<Instant> {
        let CarryPhase::WaitingForParams(p) = &self.phase else {
            return None;
        };
        let timeout = p.started_at + PARAM_WAIT_TIMEOUT;
        if let Some(target) = self.pick_target_system(&p.pose) {
            // GoGo dispatches while handling the live event itself. A clock cannot supply missing evidence.
            if target.family != "gogoloco" && self.evidence() && (self.oscquery_confirmed || self.first_param_at.is_some()) {
                let settle_ms = self
                    .catalog
                    .system(&target.id)
                    .map(|s| s.behavior.init_settle_ms)
                    .unwrap_or(400);
                let anchor = self.first_param_at.unwrap_or(p.started_at);
                let ready_at = anchor + Duration::from_millis(settle_ms);
                return Some(ready_at.min(timeout));
            }
        } else if let Some(first) = self.first_look_at.filter(|_| self.looks >= 2) {
            // A loaded avatar with no add-on N4N0 knows, read twice: said once it settled, not when the wait runs out
            // (which would read as "did not answer").
            return Some((first + UNSUPPORTED_SETTLE).min(timeout));
        }
        Some(timeout)
    }

    /// Reads the current avatar's pose into a [`NeutralPose`], picking the active system on dual-system avatars.
    pub fn current_pose(&self) -> Option<NeutralPose> {
        let (_, pose) = self.read_active_source_pose()?;
        Some(pose)
    }

    fn read_active_source_pose(&self) -> Option<(&DetectedSystem, NeutralPose)> {
        let mut fallback = None;
        for sys in &self.detected_systems {
            if let Some(pose) = self.catalog.read_pose_detected(
                sys,
                &self.values,
                self.last_pose_emote(),
                self.active_fly_emote,
                self.vr_mode,
                self.eye_height_m,
            ) {
                let active = pose.kind != PoseKind::Stand
                    || pose.flying
                    || (sys.family != "nirvash" && pose.height_custom);
                if active {
                    return Some((sys, pose));
                }
                if fallback.is_none() {
                    fallback = Some((sys, pose));
                }
            }
        }
        fallback
    }

    fn pick_target_system(&self, pose: &NeutralPose) -> Option<&DetectedSystem> {
        if let Some(ref origin) = pose.exact {
            if let Some(same_id) = self.detected_systems.iter().find(|s| s.id == origin.system_id) {
                return Some(same_id);
            }
            if let Some(same_fam) = self.detected_systems.iter().find(|s| s.family == origin.family) {
                return Some(same_fam);
            }
        }
        self.detected_systems.first()
    }

    fn recompute_detection(&mut self) {
        let prev_ids: Vec<String> = self.detected_systems.iter().map(|s| s.id.clone()).collect();
        self.detected_systems = self.catalog.detect_all(&self.schema);
        let new_ids: Vec<String> = self.detected_systems.iter().map(|s| s.id.clone()).collect();
        if new_ids != prev_ids && !new_ids.is_empty() {
            let mut tr = TraceEvent::new(TraceKind::Detect);
            tr.target_system = Some(new_ids.join("+"));
            self.traces.push(tr);
        }
    }

    /// Called when VRChat switches to `new_avatar_id` (via `/avatar/change`).
    pub fn on_avatar_switch(&mut self, new_avatar_id: &str, keep_pose: bool, now: Instant) {
        let changed = self.current_avatar.as_deref() != Some(new_avatar_id);
        let in_flight = self
            .in_flight
            .take()
            .filter(|(_, at)| now.saturating_duration_since(*at) < PARAM_WAIT_TIMEOUT)
            .map(|(carry, _)| carry);
        let pose = if !keep_pose {
            None
        } else if let CarryPhase::WaitingForParams(prev) = &self.phase {
            // A switch (or the same avatar's load said again) before the last avatar settled: the pose held before it
            // goes on.
            Some(prev.pose.clone())
        } else if let Some(prev) = in_flight {
            // The last avatar was being given the pose and had not taken it yet: that pose goes on, not what the
            // half-loaded avatar showed (batch 1216 M7).
            let mut tr = TraceEvent::new(TraceKind::SwitchSnapshot);
            tr.pose_id = prev.pose.exact.as_ref().and_then(|e| e.pose_id.clone());
            tr.reason = Some("carried_on_from_playback".into());
            self.traces.push(tr);
            Some(prev.pose)
        } else if changed {
            self.capture_source_pose()
        } else {
            None
        };
        let pending = pose.map(|pose| PendingCarry { pose, target_avatar: new_avatar_id.to_string(), started_at: now });

        self.current_avatar = Some(new_avatar_id.to_string());
        self.detected_systems.clear();
        self.schema = AvatarSchema::new();
        // Preserve vr_mode across switches: VRChat doesn't always resend VRMode on every avatar load.
        self.last_pose_emote = None;
        self.active_fly_emote = None;
        self.go_pose = None;
        self.press_pending = false;
        self.values.clear();
        self.oscquery_confirmed = false;
        self.first_param_at = None;
        self.looks = 0;
        self.last_look_at = None;
        self.first_look_at = None;
        self.addon_evidence = false;
        self.live_names.clear();
        self.eye_height_m = None;
        self.last_tree = None;
        self.stable_tree = false;
        self.phase = match pending {
            Some(p) => CarryPhase::WaitingForParams(p),
            None => CarryPhase::Idle,
        };
    }

    /// The pose held on the avatar being left, if one is worth carrying (a snapshot trace says so).
    fn capture_source_pose(&mut self) -> Option<NeutralPose> {
        // An unknown or creator-defined slot cannot be identified on another avatar, even with the same menu.
        if let Some(code) = self.last_pose_emote() {
            if let Some(sys) = self.detected_systems.iter().find(|s| s.family == "gogoloco") {
                let known = self.catalog.system(&sys.id).is_some_and(|s| s.poses.iter().any(|p| {
                    !p.custom_slot && matches!(p.selector, PoseSelector::Emote { value, .. } if value == code)
                }));
                if !known {
                    let mut tr = TraceEvent::new(TraceKind::UnsupportedTarget);
                    tr.target_system = Some(sys.id.clone());
                    tr.reason = Some("unmapped_source_slot".into());
                    tr.pose_id = Some(format!("emote_{code}"));
                    self.traces.push(tr);
                    return None;
                }
            }
        }
        // No guess from an unidentified pose's floor height or saved idles.
        if self.pose_unknown() {
            let mut tr = TraceEvent::new(TraceKind::PoseUnknown);
            tr.source_system = self.detected_systems.first().map(|s| s.id.clone());
            tr.reason = Some("go_pose_on_press_unseen".into());
            self.traces.push(tr);
            return None;
        }
        let (source_id, mut pose) = self.read_active_source_pose().and_then(|(sys, pose)| {
            let worth_carrying =
                pose.kind != PoseKind::Stand || pose.flying || (sys.family != "nirvash" && pose.height_custom);
            worth_carrying.then(|| (sys.id.clone(), pose))
        })?;
        let mut tr = TraceEvent::new(TraceKind::SwitchSnapshot);
        tr.source_system = Some(source_id);
        pose.source_eye_height_m = self.eye_height_m;
        if let Some(h) = self.eye_height_m {
            tr.params.push(TraceParam::from_osc("EyeHeightAsMeters", &OscValue::Float(h)));
        }
        tr.pose_id = pose.exact.as_ref().and_then(|e| e.pose_id.clone());
        if let Some(origin) = &pose.exact {
            for name in ["Go/PoseRadial", "Go/Float", "Go/Height", "Go/Stationary", "Go/Mirror", "Go/PosePlaySpace", "Go/FloatEnd"] {
                if let Some(value) = origin.raw_params.get(name).or_else(|| self.values.get(name)) {
                    tr.params.push(TraceParam::from_osc(name, value));
                }
            }
        }
        self.traces.push(tr);
        Some(pose)
    }

    /// The carry handed to the runtime has ended on that avatar (taken, failed or taken over): nothing goes on from it.
    pub fn playback_ended(&mut self) {
        self.in_flight = None;
    }

    /// Whether the avatar worn showed its add-on live: an OSCQuery read of it, or a parameter of an add-on it sent.
    fn evidence(&self) -> bool {
        self.looks > 0 || self.addon_evidence
    }

    /// One OSCQuery read of the avatar worn (several calls for one read share its time).
    fn note_look(&mut self, now: Instant) {
        if self.last_look_at != Some(now) {
            self.looks = self.looks.saturating_add(1);
            self.last_look_at = Some(now);
        }
        self.first_look_at.get_or_insert(now);
        self.oscquery_confirmed = true;
        if self.first_param_at.is_none() {
            self.first_param_at = Some(now);
        }
    }

    /// A tentative profile needs a second live list, even when it first appears on the
    /// last ordinary avatar refresh. A repeated incomplete list still cannot authorize a press.
    pub fn needs_profile_confirmation(&self) -> bool {
        self.is_active() && self.last_tree.is_some() && !self.stable_tree
            && self.current_system().is_some_and(|s| s.family == "gogoloco")
    }

    /// A carry waits on an avatar OSCQuery showed once with no add-on N4N0 knows: read it again before saying so.
    pub fn wants_another_look(&self) -> bool {
        match &self.phase {
            CarryPhase::WaitingForParams(p) => match self.pick_target_system(&p.pose) {
                Some(target) => target.family == "gogoloco",
                None => self.looks <= 1,
            },
            CarryPhase::Idle => false,
        }
    }

    /// Feeds the parameter schema read from VRChat's local OSC config JSON (`<avtr_id>.json`).
    /// Does not immediately fire until the avatar's animator is confirmed initialized (via first live OSC
    /// output or OSCQuery confirmation + settle delay).
    pub fn on_local_osc_config(&mut self, avatar_id: &str, config: &AvatarSchema, now: Instant) -> CarryAction {
        if self.current_avatar.is_none() {
            self.current_avatar = Some(avatar_id.to_string());
        } else if self.current_avatar.as_deref() != Some(avatar_id) {
            return CarryAction::None;
        }
        // VRChat's file may be an older upload's: once OSCQuery read the avatar itself, the file adds nothing.
        if self.looks == 0 {
            self.schema.merge(config, false);
            self.recompute_detection();
        }
        self.try_dispatch(now)
    }

    /// Called with confirmed OSCQuery avatar parameters (`param_names` = writable matched params, `values` = current values).
    pub fn on_avatar_parameters(
        &mut self,
        avatar_id: Option<&str>,
        param_names: &BTreeSet<String>,
        values: &BTreeMap<String, OscValue>,
        now: Instant,
    ) -> CarryAction {
        let Some(id) = avatar_id else { return CarryAction::None };
        if self.current_avatar.is_none() {
            self.current_avatar = Some(id.to_string());
        } else if self.current_avatar.as_deref() != Some(id) {
            return CarryAction::None;
        }

        let mut merged = AvatarSchema::new();
        for (k, v) in values {
            let writable = param_names.contains(k);
            if let Some(pt) = ParamType::from_osc(v) {
                merged.insert(AvatarParamSchema {
                    name: k.clone(),
                    param_type: pt,
                    writable,
                    readable: true,
                });
            }
            if writable || is_watched_parameter(k) {
                self.update_live_value(k, v);
            }
        }
        // Also ensure any name in `param_names` without a value entry is recorded as writable.
        for name in param_names {
            if !merged.contains(name) {
                let pt = self.catalog.expected_param_type(name).unwrap_or(ParamType::Int);
                merged.insert(AvatarParamSchema {
                    name: name.clone(),
                    param_type: pt,
                    writable: true,
                    readable: true,
                });
            }
        }

        self.stable_tree = match &self.last_tree {
            Some((prior, at)) if *prior == merged => now.saturating_duration_since(*at) >= Duration::from_millis(40),
            _ => {
                self.last_tree = Some((merged.clone(), now));
                false
            }
        };
        // The runtime filters out unrelated parameters. Even a matching tree with no remaining
        // controls must replace the cached file before confirm_avatar can authorize a press.
        // Keep only bindings the new avatar itself has already sent alongside the tree.
        if !merged.is_empty() {
            self.note_look(now);
        }
        for name in &self.live_names {
            if let Some(entry) = self.schema.get(name).filter(|_| !merged.contains(name)) {
                merged.insert(entry.clone());
            }
        }
        self.schema = merged;
        self.recompute_detection();

        self.try_dispatch(now)
    }

    /// OSCQuery showed `avatar_id` worn with its parameters (whichever they are, a locomotion add-on's or not): the
    /// avatar is loaded, so an avatar with no add-on N4N0 knows is said so once it settled, not when the wait runs out.
    pub fn confirm_avatar(&mut self, avatar_id: &str, now: Instant) -> CarryAction {
        if self.current_avatar.as_deref() != Some(avatar_id) {
            return CarryAction::None;
        }
        self.note_look(now);
        self.try_dispatch(now)
    }

    /// Called whenever VRChat sends an incoming `/avatar/parameters/<name>` OSC message.
    /// Continuously updates the live value table and learns parameter names/types even before detection completes!
    pub fn on_incoming_parameter(&mut self, name: &str, value: &OscValue, now: Instant) -> CarryAction {
        if !is_watched_parameter(name) {
            return CarryAction::None;
        }
        if self.first_param_at.is_none() && self.current_avatar.is_some() {
            self.first_param_at = Some(now);
        }
        if matches!(self.phase, CarryPhase::WaitingForParams(_)) {
            let is_emote = name == "VRCEmote"
                || name == "Go/VRCEmote"
                || strip_vrcfury_prefix(name).is_some_and(|s| s == "VRCEmote" || s == "Go/VRCEmote");
            // Moving is no choice of the wearer's: in a headset the avatar moves under the head, and the loading
            // avatar snaps to it (batch 1216). Only a press is.
            let user_took_over = (is_emote
                || matches!(name, "SittingAnim" | "LocoFix/VRPoseMode" | "ResetPose"))
                && value.truthy();
            if user_took_over {
                let mut tr = TraceEvent::new(TraceKind::Aborted);
                tr.reason = Some(format!("user_input_while_waiting:{name}"));
                self.traces.push(tr);
                self.phase = CarryPhase::Idle;
            }
        }

        // Always keep live values updated and learn unknown parameter schemas from live OSC!
        if self.schema.learn_from_osc(name, value) {
            self.recompute_detection();
        }
        if self.current_avatar.is_some() {
            self.live_names.insert(name.to_string());
            // An add-on's own parameter (stock `VRCEmote` and VRChat's built-ins are every avatar's).
            if name != "VRCEmote" && self.catalog.is_pose_parameter(name) {
                self.addon_evidence = true;
            }
        }
        self.update_live_value(name, value);
        self.try_dispatch(now)
    }

    /// Checks readiness deadlines and timeouts.
    pub fn tick(&mut self, now: Instant) -> CarryAction {
        self.try_dispatch(now)
    }

    fn gogo_ready(&self, target: &DetectedSystem, pose: &NeutralPose) -> bool {
        let tree = self.last_tree.as_ref().map(|(schema, _)| schema);
        let writable = |name| {
            let actual = target.resolve(name);
            self.schema.is_writable(actual) && tree.is_some_and(|s| s.is_writable(actual))
        };
        // OSC-only discovery needs both sides of the binding, not one late Mirror
        // packet or the three names that happen to match Lite while a Full avatar loads.
        let live = |name| self.live_names.contains(target.resolve(name));
        let live_pose = self.live_names.iter().any(|name| {
            (name == "Go/Pose" || strip_vrcfury_prefix(name) == Some("Go/Pose"))
                && matches!(self.values.get(name), Some(OscValue::Bool(_)))
        });
        let live_menu = live("VRCEmote") && live("Go/Stationary") && live("Go/Float") && live_pose;
        let tree_menu = writable("VRCEmote") && writable("Go/Stationary") && writable("Go/Float");
        if !tree_menu && !live_menu { return false; }
        let lite = target.id == "gogoloco_broke";
        if lite && !(self.stable_tree && tree_menu && tree.is_some_and(|s| {
            s.iter().any(|(name, _)| name == "Go/Pose" || strip_vrcfury_prefix(name) == Some("Go/Pose"))
        })) { return false; }

        // Derive sensitivity from the stock tables. A lone read without StandType
        // cannot distinguish an old menu from a partially listed newer upload.
        let Some(origin) = pose.exact.as_ref().filter(|o| o.family == "gogoloco") else { return true };
        let Some(code) = origin.active_emote else { return true };
        let sensitive = self.catalog.systems.iter().filter(|s| s.family == "gogoloco").any(|s| {
            s.poses.iter().any(|p| matches!(p.selector, PoseSelector::Emote { value, .. } if value == code)
                && (p.variant != pose.variant || p.kind != pose.kind || p.facing != pose.facing))
        });
        !sensitive || (tree_menu && self.stable_tree && writable("Go/StandIdle") &&
            tree.is_some_and(|s| self.catalog.detect_schema(s).is_some_and(|d| d.id == target.id)))
    }

    fn try_dispatch(&mut self, now: Instant) -> CarryAction {
        let pending = match &self.phase {
            CarryPhase::WaitingForParams(p) => p.clone(),
            CarryPhase::Idle => return CarryAction::None,
        };

        if self.current_avatar.as_deref() != Some(pending.target_avatar.as_str()) {
            return CarryAction::None;
        }

        if now.saturating_duration_since(pending.started_at) >= PARAM_WAIT_TIMEOUT {
            self.phase = CarryPhase::Idle;
            if self.looks > 0 && self.pick_target_system(&pending.pose).is_none() {
                // OSCQuery read it and no add-on is among its parameters: that is the reason.
                let mut tr = TraceEvent::new(TraceKind::UnsupportedTarget);
                tr.elapsed_ms = Some(now.saturating_duration_since(pending.started_at).as_millis() as u64);
                tr.reason = Some("no_addon_at_timeout".into());
                self.traces.push(tr);
                return CarryAction::UnsupportedTarget;
            }
            let mut tr = TraceEvent::new(TraceKind::Timeout);
            tr.elapsed_ms = Some(now.saturating_duration_since(pending.started_at).as_millis() as u64);
            self.traces.push(tr);
            return CarryAction::Done;
        }

        // Nothing known of it yet; once OSCQuery confirmed it loaded, an empty locomotion schema means no add-on.
        if self.schema.is_empty() && !self.oscquery_confirmed {
            return CarryAction::None;
        }

        let Some(target) = self.pick_target_system(&pending.pose).cloned() else {
            // Only once OSCQuery read it twice (a first read may be partial) and it settled since the first.
            if self.looks >= 2
                && self.first_look_at.is_some_and(|first| now.saturating_duration_since(first) >= UNSUPPORTED_SETTLE)
            {
                self.phase = CarryPhase::Idle;
                let mut tr = TraceEvent::new(TraceKind::UnsupportedTarget);
                tr.elapsed_ms = Some(now.saturating_duration_since(pending.started_at).as_millis() as u64);
                self.traces.push(tr);
                return CarryAction::UnsupportedTarget;
            }
            return CarryAction::None;
        };

        // Nothing is pressed on what VRChat's file alone says: the avatar itself must show its add-on (an OSCQuery read,
        // or a parameter of it sent live), batch 1216 H3.
        if !self.evidence() {
            return CarryAction::None;
        }
        // Wait until the new avatar's animator has actually initialized (either OSCQuery confirmed or live OSC arrived)
        // AND the system's startup settle delay has elapsed (GoGo Local init / LocoFix reinitialize / Nirvash init).
        if !self.oscquery_confirmed && self.first_param_at.is_none() {
            return CarryAction::None;
        }
        let settle_ms = self
            .catalog
            .system(&target.id)
            .map(|s| s.behavior.init_settle_ms)
            .unwrap_or(400);
        // A file can describe a previous upload. Require evidence specific to this add-on before a press.
        let ready = if target.family == "gogoloco" {
            self.gogo_ready(&target, &pending.pose)
        } else if self.oscquery_confirmed {
            // If `on_avatar_parameters` was called synchronously in tests with elapsed == 0, honor OSCQuery
            // confirmation if either `first_param_at` settled or this is an immediate test call without pending settle.
            let elapsed_since_switch = now.saturating_duration_since(pending.started_at);
            elapsed_since_switch >= Duration::from_millis(settle_ms) || self.first_param_at == Some(now)
        } else {
            self.first_param_at
                .is_some_and(|t| now.saturating_duration_since(t) >= Duration::from_millis(settle_ms))
        };
        if !ready {
            return CarryAction::None;
        }

        // If the target GoGo avatar already has a non-zero emote active, the player already triggered one.
        if target.family == "gogoloco" {
            let em = target.resolve("VRCEmote");
            if self.values.get(em).is_some_and(OscValue::truthy) {
                self.cancel();
                return CarryAction::None;
            }
        }

        let Some(mut plan) =
            self.catalog
                .plan_pose_for_detected(&target, &self.schema, &pending.pose, self.vr_mode, self.eye_height_m)
        else {
            self.phase = CarryPhase::Idle;
            let mut tr = TraceEvent::new(TraceKind::UnsupportedTarget);
            tr.target_system = Some(target.id.clone());
            self.traces.push(tr);
            return CarryAction::UnsupportedTarget;
        };

        // Require an affirmative post-press flag even when the first tree omits it.
        // A later matching live flag can still confirm the pose.
        if target.family == "gogoloco" {
            let flag = self
                .schema
                .iter()
                .find(|(name, entry)| {
                    entry.readable && (name.as_str() == "Go/Pose" || strip_vrcfury_prefix(name) == Some("Go/Pose"))
                })
                .map(|(name, _)| name.clone());
            plan.require_pose_flag(flag.unwrap_or_else(|| "Go/Pose".into()));
            if plan.pose_flag.is_some() && pending.pose.height_custom {
                plan.height = Some(PoseHeight {
                    offset_m: pending.pose.height_offset_m,
                    source_eye: pending.pose.source_eye_height_m,
                    target_eye: self.eye_height_m,
                });
            }
        }
        self.phase = CarryPhase::Idle;
        self.in_flight = Some((pending, now));
        CarryAction::Apply(plan)
    }

    fn update_live_value(&mut self, name: &str, value: &OscValue) {
        if name == "VRMode" {
            if let Some(m) = osc_as_i32(Some(value)) {
                self.vr_mode = m != 0;
            }
        }
        if name == "EyeHeightAsMeters" {
            if let Some(h) = osc_as_f32(Some(value)) {
                self.on_eye_height(h);
            }
        }
        let is_emote = name == "VRCEmote"
            || name == "Go/VRCEmote"
            || strip_vrcfury_prefix(name).is_some_and(|s| s == "VRCEmote" || s == "Go/VRCEmote");
        if is_emote {
            // If an avatar has both Go/VRCEmote and stock VRCEmote, prefer Go/VRCEmote for GoGo tracking.
            let shadowed_by_go = name == "VRCEmote" && self.schema.contains("Go/VRCEmote");
            if !shadowed_by_go {
                if let Some(code) = osc_as_i32(Some(value)) {
                    if (203..=253).contains(&code) && code != 214 {
                        if self.last_pose_emote != Some(code) || !self.press_pending {
                            let mut tr = TraceEvent::new(TraceKind::PoseSeen);
                            tr.pose_id = Some(format!("emote_{code}"));
                            self.traces.push(tr);
                        }
                        self.last_pose_emote = Some(code);
                        self.press_pending = true;
                        self.active_fly_emote = None;
                    } else if (121..=124).contains(&code) {
                        self.forget_pose("fly");
                        self.active_fly_emote = Some(code);
                    } else if code == 255 || (1..=101).contains(&code) || code == 214 {
                        self.forget_pose(if code == 255 { "reset" } else { "other_emote" });
                        self.active_fly_emote = None;
                    } else if code == 0 {
                        // Button release: keeps last_pose_emote, clears fly toggle.
                        self.active_fly_emote = None;
                    }
                }
            }
        }
        // GoGo Loco's own word on whether a pose is in force (its pose states set it, their exits clear it). Moving
        // never ends a GoGo Loco pose: its controller leaves one only on a new press, the reset, `Go/Pose` off or a
        // station (batch 1216: the old rule on `VelocityMagnitude` dropped every pose in a headset).
        if name == "Go/Pose" || strip_vrcfury_prefix(name) == Some("Go/Pose") {
            let on = value.truthy();
            let was = self.go_pose.replace(on);
            if on {
                self.press_pending = false;
            } else if was == Some(true) {
                if self.press_pending {
                    // The old pose ending for the new one just pressed: that one stays known.
                    self.press_pending = false;
                } else {
                    self.forget_pose("go_pose_off");
                }
            }
        }
        // A station: GoGo Loco 1.8.6 leaves a held pose when VRChat seats the avatar (`Seated`), 1.8.3 in any station
        // (`InStation`). Where the avatar says `Go/Pose`, that says it already: its exit sets it off (batch 1216 M9).
        if value.truthy() && self.go_pose.is_none() && matches!(name, "Seated" | "InStation") {
            let v186 = self.detected_systems.first().is_some_and(|s| s.id.starts_with("gogoloco_1_8_6"));
            if (name == "Seated") == v186 {
                self.forget_pose(if name == "Seated" { "seated" } else { "in_station" });
            }
        }
        self.values.insert(name.to_string(), value.clone());
    }

    fn forget_pose(&mut self, reason: &str) {
        if let Some(code) = self.last_pose_emote.take() {
            let mut tr = TraceEvent::new(TraceKind::PoseForgotten);
            tr.pose_id = Some(format!("emote_{code}"));
            tr.reason = Some(reason.to_string());
            self.traces.push(tr);
        }
        self.press_pending = false;
    }
}

fn score_candidate(catalog: &Catalog, neutral: &NeutralPose, cand: &PoseDef) -> f32 {
    let mut score = catalog.variant_similarity(&neutral.variant, &cand.variant);
    if cand.facing == neutral.facing {
        score += 0.12;
    }
    if cand.stationary_only == neutral.stationary {
        score += 0.08;
    }
    score
}

fn read_bool_role_map(sys: &SystemDef, values: &BTreeMap<String, OscValue>, role: ParamRole) -> Option<bool> {
    let def = sys.param_by_role(role)?;
    let raw = osc_as_bool(values.get(&def.name))?;
    Some(if def.inverted { !raw } else { raw })
}

fn read_posture_map(sys: &SystemDef, values: &BTreeMap<String, OscValue>, vr_mode: bool, upright: f32) -> PostureSlot {
    if vr_mode {
        if let Some(def) = sys.param_by_role(ParamRole::VrPoseMode) {
            if let Some(mode) = osc_as_i32(values.get(&def.name)) {
                if sys.behavior.vr_pose_mode_stand == Some(mode) {
                    return PostureSlot::Stand;
                }
                if sys.behavior.vr_pose_mode_crouch == Some(mode) {
                    return PostureSlot::Crouch;
                }
                if sys.behavior.vr_pose_mode_prone == Some(mode) {
                    return PostureSlot::Prone;
                }
            }
        }
    }
    if upright <= sys.behavior.upright_prone {
        PostureSlot::Prone
    } else if upright <= sys.behavior.upright_crouch {
        PostureSlot::Crouch
    } else {
        PostureSlot::Stand
    }
}

/// Maps GoGo Loco's higher CrouchIdle (3..16) and ProneIdle (1..10) indices onto their shared pose clips.
fn fallback_gogoloco_idle_pose(sys: &SystemDef, posture: PostureSlot, slot: i32) -> Option<&PoseDef> {
    let emote_id = match (posture, slot) {
        (PostureSlot::Crouch, 3) => "emote_248",
        (PostureSlot::Crouch, 4) => "emote_253",
        (PostureSlot::Crouch, 5) => "emote_252",
        (PostureSlot::Crouch, 6) => "emote_250",
        (PostureSlot::Crouch, 7) => "emote_251",
        (PostureSlot::Crouch, 8) => "emote_238",
        (PostureSlot::Crouch, 10) => "emote_227",
        (PostureSlot::Crouch, 11) => "emote_253",
        (PostureSlot::Crouch, 12) => "emote_228",
        (PostureSlot::Crouch, 13..=16) => "emote_253",
        (PostureSlot::Prone, 1) => "emote_245",
        (PostureSlot::Prone, 2) => "emote_246",
        (PostureSlot::Prone, 3) => "emote_230",
        (PostureSlot::Prone, 4) => "emote_244",
        (PostureSlot::Prone, 5) => "emote_231",
        (PostureSlot::Prone, 6) => "emote_229",
        (PostureSlot::Prone, 7) => "emote_232",
        (PostureSlot::Prone, 8..=10) => "emote_241",
        _ => return None,
    };
    sys.poses.iter().find(|p| p.id == emote_id)
}

fn eval_curve(curve: &[[f32; 2]], x: f32) -> f32 {
    if curve.is_empty() {
        return 0.0;
    }
    if x <= curve[0][0] {
        return curve[0][1];
    }
    for win in curve.windows(2) {
        let [x0, y0] = win[0];
        let [x1, y1] = win[1];
        if x <= x1 {
            let span = (x1 - x0).max(1e-6);
            let t = ((x - x0) / span).clamp(0.0, 1.0);
            return y0 + t * (y1 - y0);
        }
    }
    curve.last().unwrap()[1]
}

fn invert_curve(curve: &[[f32; 2]], y: f32) -> f32 {
    if curve.is_empty() {
        return 0.0;
    }
    if y <= curve[0][1] {
        return curve[0][0];
    }
    for win in curve.windows(2) {
        let [x0, y0] = win[0];
        let [x1, y1] = win[1];
        if y <= y1 {
            let span = (y1 - y0).max(1e-6);
            let t = ((y - y0) / span).clamp(0.0, 1.0);
            return x0 + t * (x1 - x0);
        }
    }
    curve.last().unwrap()[0]
}

pub(crate) fn osc_as_f32(v: Option<&OscValue>) -> Option<f32> {
    match v? {
        OscValue::Float(f) if f.is_finite() => Some(*f),
        OscValue::Int(i) => Some(*i as f32),
        OscValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

pub(crate) fn osc_as_i32(v: Option<&OscValue>) -> Option<i32> {
    match v? {
        OscValue::Int(i) => Some(*i),
        OscValue::Float(f) if f.is_finite() => Some(f.round() as i32),
        OscValue::Bool(b) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

pub(crate) fn osc_as_bool(v: Option<&OscValue>) -> Option<bool> {
    match v? {
        OscValue::Bool(b) => Some(*b),
        OscValue::Int(i) => Some(*i != 0),
        OscValue::Float(f) if f.is_finite() => Some(*f > 0.5),
        _ => None,
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod tests_from_main;
