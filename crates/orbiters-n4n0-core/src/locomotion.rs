//! Data-driven locomotion pose engine for carrying avatar pose and vertical position across avatar switches.
//!
//! All system definitions (detection rules, parameter names, pose clips, variant similarity scores, and height curves)
//! come from `locomotion-systems.json`, shipped with the app and optionally overridden from `<config>/locomotion-systems.json`.

use orbiters_core::osc::OscValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const SHIPPED_JSON: &str = include_str!("../locomotion-systems.json");

/// Maximum time we wait for a newly switched avatar's parameter list to arrive.
pub const PARAM_WAIT_TIMEOUT: Duration = Duration::from_secs(20);
/// Window after applying a pose during which we re-apply if VRChat resets parameters back to defaults.
pub const SETTLE_WINDOW: Duration = Duration::from_secs(6);
/// Grace window after sending our own OSC writes so late echoes don't look like overrides.
pub const ECHO_GRACE: Duration = Duration::from_millis(600);
/// Minimum gap between re-apply attempts during the settle window.
pub const REAPPLY_COOLDOWN: Duration = Duration::from_millis(700);
/// Maximum re-apply attempts after the initial apply.
pub const MAX_REAPPLIES: u8 = 3;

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
            PoseKind::Stand => &[PoseKind::Stand, PoseKind::Crouch, PoseKind::Sit],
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
    /// GoGo Loco's pose mirror (`Go/Mirror`) is animator-only and cannot be set over OSC.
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
}

/// Information about a detected locomotion system on an avatar.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedSystem {
    pub id: String,
    pub family: String,
    pub name: String,
    pub unwritable: Vec<String>,
    pub has_float: bool,
}

/// Exact raw snapshot from the source avatar for lossless same-system / same-family round-trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExactOrigin {
    pub system_id: String,
    pub family: String,
    pub pose_id: Option<String>,
    pub active_emote: Option<i32>,
    pub raw_params: BTreeMap<String, OscValue>,
    pub raw_float: Option<f32>,
    pub raw_height: Option<f32>,
    pub pose_default_float: Option<f32>,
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
    pub exact: Option<ExactOrigin>,
}

/// One OSC message scheduled relative to the start of applying a pose.
#[derive(Clone, Debug, PartialEq)]
pub struct ScheduledMessage {
    pub delay_ms: u64,
    pub param: String,
    pub value: OscValue,
}

/// The complete plan to apply a neutral pose onto a target avatar.
#[derive(Clone, Debug, PartialEq)]
pub struct PosePlan {
    pub target_system_id: String,
    pub target_system_name: String,
    pub target_pose_id: String,
    pub exact: bool,
    pub messages: Vec<ScheduledMessage>,
    /// Persistent parameters we expect VRChat to hold after apply (used to detect VRChat default resets).
    pub expected_persistent: BTreeMap<String, OscValue>,
    pub limitations: Vec<Limitation>,
}

/// Unobtainable or partially-covered locomotion system entry in the data file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GapEntry {
    pub id: String,
    pub name: String,
    pub status: String,
    pub reason: String,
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
    parameters: Vec<ParamDef>,
    #[serde(default)]
    poses: Vec<PoseDef>,
    #[serde(default)]
    poses_ref: Option<String>,
    #[serde(default)]
    extra_poses: Vec<PoseDef>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct DetectRule {
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub any_of: Vec<String>,
    #[serde(default)]
    pub forbidden: Vec<String>,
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
    #[serde(default)]
    pub post_pose_float_delay_ms: u64,
    #[serde(default)]
    pub float_emote: Option<i32>,
    #[serde(default)]
    pub reset_emote: Option<i32>,
    #[serde(default)]
    pub reset_float_emote: Option<i32>,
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
    150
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
    pub min_m: f32,
    pub max_m: f32,
    pub curve: Vec<[f32; 2]>,
    #[serde(default)]
    pub high_param: Option<String>,
    #[serde(default)]
    pub high_threshold_raw: Option<f32>,
    #[serde(default)]
    pub high_max_m: Option<f32>,
    #[serde(default)]
    pub reapply_param: Option<String>,
    #[serde(default)]
    pub reset_param: Option<String>,
    #[serde(default)]
    pub apply_emote: Option<i32>,
}

impl HeightSpec {
    /// Converts a raw system float (and optional extended height float) into metres using the controller's curve.
    pub fn raw_to_meters(&self, raw: f32, high_raw: Option<f32>) -> f32 {
        let base = eval_curve(&self.curve, raw);
        let extra = match (high_raw, self.high_threshold_raw, self.high_max_m) {
            (Some(h), Some(thresh), Some(max_h)) if raw > thresh && h > 0.001 => h.clamp(0.0, 1.0) * max_h,
            _ => 0.0,
        };
        base + extra
    }

    /// Converts metres into the target system's raw float (and optional extended height float).
    pub fn meters_to_raw(&self, meters: f32, has_high: bool) -> (f32, Option<f32>, Option<Limitation>) {
        if meters < self.min_m - 0.01 {
            let lim = if self.min_m >= 0.0 {
                Limitation::BelowFloorUnsupported
            } else {
                Limitation::HeightClamped { requested_m: meters, applied_m: self.min_m }
            };
            return (invert_curve(&self.curve, self.min_m), None, Some(lim));
        }
        if meters > self.max_m + 0.01 {
            if has_high {
                if let Some(high_max) = self.high_max_m {
                    let excess = (meters - self.max_m).clamp(0.0, high_max);
                    let high_raw = (excess / high_max).clamp(0.0, 1.0);
                    let applied = self.max_m + excess;
                    let lim = if (applied - meters).abs() > 0.05 {
                        Some(Limitation::HeightClamped { requested_m: meters, applied_m: applied })
                    } else {
                        None
                    };
                    return (invert_curve(&self.curve, self.max_m), Some(high_raw), lim);
                }
            }
            return (
                invert_curve(&self.curve, self.max_m),
                None,
                Some(Limitation::HeightClamped { requested_m: meters, applied_m: self.max_m }),
            );
        }
        let clamped = meters.clamp(self.min_m, self.max_m);
        (invert_curve(&self.curve, clamped), has_high.then_some(0.0), None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamType {
    Bool,
    Int,
    Float,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamRole {
    PoseEmote,
    PoseIndex,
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
    pub param_type: ParamType,
    pub default: serde_json::Value,
    pub synced: bool,
    pub role: ParamRole,
    #[serde(default)]
    pub inverted: bool,
}

impl ParamDef {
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
    pub parameters: Vec<ParamDef>,
    pub poses: Vec<PoseDef>,
}

impl SystemDef {
    pub fn param_by_role(&self, role: ParamRole) -> Option<&ParamDef> {
        self.parameters.iter().find(|p| p.role == role)
    }

    pub fn param_by_name(&self, name: &str) -> Option<&ParamDef> {
        self.parameters.iter().find(|p| p.name == name)
    }

    pub fn is_default_value(&self, name: &str, value: &OscValue) -> bool {
        let Some(def) = self.param_by_name(name) else { return false };
        if osc_approx_eq(&def.default_osc(), value) {
            return true;
        }
        // GoGo Loco's Go/Float defaults to 0.0 in ExpressionParameters and 0.25 in the neutral standing driver.
        if def.role == ParamRole::FloatHeight {
            if let (Some(h), OscValue::Float(v)) = (&self.height, value) {
                if (*v - h.neutral_raw).abs() < 0.015 {
                    return true;
                }
            }
        }
        false
    }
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
        SHIPPED.get_or_init(|| Self::from_json(SHIPPED_JSON).expect("shipped locomotion-systems.json must be valid")) // i18n: not shown
    }

    /// Loads an override table from `path` if present and valid, otherwise falls back to the shipped table.
    pub fn load_or_shipped(path: Option<&Path>) -> Catalog {
        if let Some(p) = path {
            if let Ok(text) = std::fs::read_to_string(p) {
                if let Ok(cat) = Self::from_json(&text) {
                    return cat;
                }
            }
        }
        Self::shipped().clone()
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
            poses.extend(sys.extra_poses);
            for p in &sys.parameters {
                all_param_names.insert(p.name.clone());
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

    /// Detects the most specific supported locomotion system matching an avatar's parameter names.
    pub fn detect(&self, params: &BTreeSet<String>) -> Option<DetectedSystem> {
        for sys in &self.systems {
            if !sys.detect.required.iter().all(|r| params.contains(r)) {
                continue;
            }
            if !sys.detect.any_of.is_empty() && !sys.detect.any_of.iter().any(|a| params.contains(a)) {
                continue;
            }
            if sys.detect.forbidden.iter().any(|f| params.contains(f)) {
                continue;
            }
            let has_float = sys.height.as_ref().is_some_and(|h| params.contains(&h.param));
            return Some(DetectedSystem {
                id: sys.id.clone(),
                family: sys.family.clone(),
                name: sys.name.clone(),
                unwritable: sys.unwritable.clone(),
                has_float,
            });
        }
        None
    }

    /// Similarity between two pose variants in `[0.0, 1.0]`.
    pub fn variant_similarity(&self, a: &str, b: &str) -> f32 {
        if a == b {
            return 1.0;
        }
        self.similarity.get(&(a.to_string(), b.to_string())).copied().unwrap_or(0.15)
    }

    /// Whether `name` is a known locomotion pose parameter belonging to any supported system.
    pub fn is_pose_parameter(&self, name: &str) -> bool {
        name.starts_with("Go/") || name.starts_with("LocoFix/") || self.all_param_names.contains(name)
    }

    /// Reads an avatar's current parameters into a system-neutral [`NeutralPose`].
    pub fn read_pose(
        &self,
        system_id: &str,
        values: &BTreeMap<String, OscValue>,
        last_pose_emote: Option<i32>,
        vr_mode: bool,
    ) -> Option<NeutralPose> {
        let sys = self.system(system_id)?;
        let raw_params: BTreeMap<String, OscValue> = sys
            .parameters
            .iter()
            .filter_map(|p| values.get(&p.name).map(|v| (p.name.clone(), v.clone())))
            .collect();

        let stationary = read_bool_role(sys, values, ParamRole::Stationary).unwrap_or(false);
        let no_locomotion = if vr_mode {
            read_bool_role(sys, values, ParamRole::NoLocomotionVr)
                .or_else(|| read_bool_role(sys, values, ParamRole::NoLocomotion))
                .unwrap_or(false)
        } else {
            read_bool_role(sys, values, ParamRole::NoLocomotion).unwrap_or(false)
        };
        let pose_space = read_bool_role(sys, values, ParamRole::PoseSpace).unwrap_or(false);

        let upright = osc_as_f32(values.get("Upright")).unwrap_or(1.0); // i18n: not shown
        let posture = read_posture(sys, values, vr_mode, upright);

        let mut active_emote: Option<i32> = None;
        let mut pose_default_float: Option<f32> = None;
        let mut mirrored = false;

        let matched_pose: Option<&PoseDef> = match sys.behavior.mode {
            SystemMode::Gogoloco => {
                // Check live VRCEmote first, then remembered momentary pose emote.
                let live_emote = osc_as_i32(values.get("VRCEmote")).filter(|&v| v != 0);
                let candidate_emote = live_emote.or(last_pose_emote);
                let emote_pose = candidate_emote.and_then(|code| {
                    sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::Emote { value, .. } if value == code))
                });
                if let Some(p) = emote_pose {
                    if let PoseSelector::Emote { value, default_float, .. } = p.selector {
                        active_emote = Some(value);
                        pose_default_float = default_float;
                    }
                    Some(p)
                } else {
                    // Idle pose according to current posture.
                    let stand_type = osc_as_i32(values.get("Go/StandType")).unwrap_or(0);
                    if posture == PostureSlot::Stand && stand_type == 1 {
                        sys.poses.iter().find(|p| p.id == "stand_hover")
                    } else {
                        let (slot_param, mirror_role) = match posture {
                            PostureSlot::Stand => ("Go/StandIdle", ParamRole::MirrorStand),
                            PostureSlot::Crouch => ("Go/CrouchIdle", ParamRole::MirrorCrouch),
                            PostureSlot::Prone => ("Go/ProneIdle", ParamRole::MirrorProne),
                        };
                        mirrored = read_bool_role(sys, values, mirror_role).unwrap_or(false);
                        let slot_val = osc_as_i32(values.get(slot_param)).unwrap_or(0);
                        sys.poses
                            .iter()
                            .find(|p| matches!(&p.selector, PoseSelector::IdleSlot { posture: po, param, value, .. } if *po == posture && param == slot_param && *value == slot_val))
                            .or_else(|| {
                                // Some GoGo CrouchIdle/ProneIdle indices map to the same clips as emotes.
                                fallback_gogoloco_idle_pose(sys, posture, slot_val)
                            })
                            .or_else(|| sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::IdleSlot { posture: po, .. } if po == posture)))
                    }
                }
            }
            SystemMode::LocofixV7 => {
                let (desk_param, vr_param) = match posture {
                    PostureSlot::Stand => ("LocoFix/DesktopStandPose", "LocoFix/VRStandPose"),
                    PostureSlot::Crouch => ("LocoFix/DesktopCrouchPose", "LocoFix/VRCrouchPose"),
                    PostureSlot::Prone => ("LocoFix/DesktopPronePose", "LocoFix/VRPronePose"),
                };
                let slot_val = if vr_mode {
                    osc_as_i32(values.get(vr_param)).or_else(|| osc_as_i32(values.get(desk_param))).unwrap_or(0)
                } else {
                    osc_as_i32(values.get(desk_param)).or_else(|| osc_as_i32(values.get(vr_param))).unwrap_or(0)
                };
                sys.poses
                    .iter()
                    .find(|p| matches!(p.selector, PoseSelector::LocofixV7Slot { posture: po, value, stationary: st, .. } if po == posture && value == slot_val && st == stationary))
                    .or_else(|| {
                        sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::LocofixV7Slot { posture: po, value, .. } if po == posture && value == slot_val))
                    })
                    .or_else(|| sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::LocofixV7Slot { posture: po, .. } if po == posture)))
            }
            SystemMode::LocofixV6 => {
                let raw_idx = osc_as_f32(values.get("LocoPoseFloat")).unwrap_or(0.0);
                // Quantize to nearest 0.125 step.
                let quantized = (raw_idx * 8.0).round() / 8.0;
                sys.poses
                    .iter()
                    .find(|p| matches!(p.selector, PoseSelector::LocofixV6Slot { posture: po, value, stationary: st, .. } if po == posture && (value - quantized).abs() < 0.04 && st == stationary))
                    .or_else(|| {
                        sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::LocofixV6Slot { posture: po, value, .. } if po == posture && (value - quantized).abs() < 0.04))
                    })
                    .or_else(|| sys.poses.iter().find(|p| matches!(p.selector, PoseSelector::LocofixV6Slot { posture: po, .. } if po == posture)))
            }
            SystemMode::Nirvash => {
                let code = osc_as_i32(values.get("SittingAnim")).unwrap_or(0);
                sys.poses
                    .iter()
                    .find(|p| matches!(p.selector, PoseSelector::IntToggle { value, .. } if value == code))
                    .or_else(|| sys.poses.first())
            }
        };

        let (pose_id, kind, variant, facing) = match matched_pose {
            Some(p) => (Some(p.id.clone()), p.kind, p.variant.clone(), p.facing),
            None => (None, PoseKind::Stand, "stand_default".to_string(), Facing::Forward),
        };

        // Compute vertical offset in metres relative to the pose's floor baseline.
        let mut raw_float = None;
        let mut raw_height = None;
        let mut height_offset_m = 0.0f32;
        let mut height_custom = false;

        if let Some(ref h) = sys.height {
            if let Some(rf) = osc_as_f32(values.get(&h.param)) {
                raw_float = Some(rf);
                let rh = h.high_param.as_ref().and_then(|hp| osc_as_f32(values.get(hp)));
                raw_height = rh;

                // On GoGo Loco, Go/Float defaults to 0.0 before any pose/float is ever used, and 0.25 once initialized.
                let is_uninitialized_gogo = sys.behavior.mode == SystemMode::Gogoloco
                    && active_emote.is_none()
                    && rf.abs() < 0.005
                    && rh.unwrap_or(0.0) < 0.005;

                if !is_uninitialized_gogo {
                    let base_raw = pose_default_float.unwrap_or(h.neutral_raw);
                    let high_active = rh.unwrap_or(0.0) > 0.005 && rf > h.high_threshold_raw.unwrap_or(1.0);
                    if (rf - base_raw).abs() >= 0.015 || high_active {
                        let current_m = h.raw_to_meters(rf, rh);
                        let base_m = h.raw_to_meters(base_raw, None);
                        height_offset_m = current_m - base_m;
                        height_custom = height_offset_m.abs() >= 0.03;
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
            exact: Some(ExactOrigin {
                system_id: sys.id.clone(),
                family: sys.family.clone(),
                pose_id,
                active_emote,
                raw_params,
                raw_float,
                raw_height,
                pose_default_float,
            }),
        })
    }

    /// Plans the OSC messages required to reproduce `pose` on `target_system_id`.
    /// Same-system (or compatible same-family) switches are exact; cross-system switches match kind first,
    /// then variant similarity, facing, stationary, and convert vertical height between controller curves.
    pub fn plan_pose(
        &self,
        target_system_id: &str,
        target_available_params: &BTreeSet<String>,
        pose: &NeutralPose,
        vr_mode: bool,
    ) -> Option<PosePlan> {
        let target = self.system(target_system_id)?;
        let can_write = |name: &str| target_available_params.is_empty() || target_available_params.contains(name);

        // Exact same-system or same GoGo Loco family path.
        if let Some(ref origin) = pose.exact {
            if origin.system_id == target.id || (origin.family == target.family && origin.family == "gogoloco") {
                return Some(self.plan_exact(target, &can_write, pose, origin));
            }
        }

        // Cross-system matching: kind first, then variant similarity, facing, stationary.
        let mut limitations = Vec::new();
        let compatible: Vec<&PoseDef> = target
            .poses
            .iter()
            .filter(|p| (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode))
            .collect();

        let (chosen_kind, candidates): (PoseKind, Vec<&PoseDef>) = {
            let mut found = None;
            for &candidate_kind in pose.kind.fallback_order() {
                let matching: Vec<&PoseDef> = compatible.iter().copied().filter(|p| p.kind == candidate_kind).collect();
                if !matching.is_empty() {
                    if candidate_kind != pose.kind {
                        limitations.push(Limitation::KindApproximated { from: pose.kind, to: candidate_kind });
                    }
                    found = Some((candidate_kind, matching));
                    break;
                }
            }
            match found {
                Some(f) => f,
                None => (PoseKind::Stand, compatible),
            }
        };
        let _ = chosen_kind;

        let chosen = candidates
            .into_iter()
            .max_by(|a, b| {
                let sa = score_candidate(self, pose, a);
                let sb = score_candidate(self, pose, b);
                sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
            })?;

        let mut messages = Vec::new();
        let mut expected_persistent = BTreeMap::new();
        let pulse_ms = target.behavior.pulse_ms;

        macro_rules! push_persistent {
            ($delay_ms:expr, $param:expr, $val:expr) => {{
                let param_name: &str = $param;
                if can_write(param_name) {
                    let val = $val;
                    messages.push(ScheduledMessage { delay_ms: $delay_ms, param: param_name.to_string(), value: val.clone() });
                    expected_persistent.insert(param_name.to_string(), val);
                }
            }};
        }

        match target.behavior.mode {
            SystemMode::Gogoloco => {
                push_persistent!(0, "Go/Stationary", OscValue::Bool(pose.stationary));
                push_persistent!(0, "Go/Locomotion", OscValue::Bool(pose.no_locomotion));

                let mut emote_pulsed = false;
                let mut target_default_float = target.height.as_ref().map(|h| h.neutral_raw).unwrap_or(0.25);

                match &chosen.selector {
                    PoseSelector::Emote { param, value, default_float } => {
                        if can_write(param) {
                            messages.push(ScheduledMessage { delay_ms: 0, param: param.clone(), value: OscValue::Int(*value) });
                            messages.push(ScheduledMessage { delay_ms: pulse_ms, param: param.clone(), value: OscValue::Int(0) });
                            emote_pulsed = true;
                        }
                        if let Some(df) = default_float {
                            target_default_float = *df;
                        }
                    }
                    PoseSelector::IdleSlot { posture, param, value, mirror_param } => {
                        push_persistent!(0, param, OscValue::Int(*value));
                        if let Some(mp) = mirror_param {
                            push_persistent!(0, mp, OscValue::Bool(pose.mirrored));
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

                if pose.height_custom {
                    if let Some(ref h) = target.height {
                        if can_write(&h.param) {
                            let has_high = h.high_param.as_deref().is_some_and(&can_write);
                            let base_m = h.raw_to_meters(target_default_float, None);
                            let (raw_f, high_f, lim) = h.meters_to_raw(base_m + pose.height_offset_m, has_high);
                            if let Some(l) = lim {
                                limitations.push(l);
                            }
                            let delay = if emote_pulsed { target.behavior.post_pose_float_delay_ms } else { 0 };
                            if let Some(apply_emote) = h.apply_emote {
                                if can_write("VRCEmote") {
                                    messages.push(ScheduledMessage { delay_ms: delay, param: "VRCEmote".into(), value: OscValue::Int(apply_emote) });
                                }
                            }
                            push_persistent!(delay, &h.param, OscValue::Float(raw_f));
                            if let (Some(hp), Some(hf)) = (&h.high_param, high_f) {
                                push_persistent!(delay, hp, OscValue::Float(hf));
                            }
                            if h.apply_emote.is_some() && can_write("VRCEmote") {
                                messages.push(ScheduledMessage { delay_ms: delay + pulse_ms, param: "VRCEmote".into(), value: OscValue::Int(0) });
                            }
                        }
                    }
                }
            }
            SystemMode::LocofixV7 => {
                let effective_stationary = chosen.stationary_only || pose.stationary;
                push_persistent!(0, "LocoFix/Stationary", OscValue::Bool(effective_stationary));
                push_persistent!(0, "LocoFix/DesktopDisLocomotion", OscValue::Bool(pose.no_locomotion));
                push_persistent!(0, "LocoFix/VRDisLocomotion", OscValue::Bool(pose.no_locomotion));

                if let PoseSelector::LocofixV7Slot { posture, desktop_param, vr_param, value, .. } = &chosen.selector {
                    push_persistent!(0, desktop_param, OscValue::Int(*value));
                    push_persistent!(0, vr_param, OscValue::Int(*value));
                    if vr_mode {
                        let mode_val = match posture {
                            PostureSlot::Stand => target.behavior.vr_pose_mode_stand.unwrap_or(1),
                            PostureSlot::Crouch => target.behavior.vr_pose_mode_crouch.unwrap_or(2),
                            PostureSlot::Prone => target.behavior.vr_pose_mode_prone.unwrap_or(3),
                        };
                        push_persistent!(0, "LocoFix/VRPoseMode", OscValue::Int(mode_val));
                    } else if *posture != PostureSlot::Stand {
                        limitations.push(Limitation::DesktopPostureLocal);
                    }
                }

                if pose.height_custom {
                    if let Some(ref h) = target.height {
                        if can_write(&h.param) {
                            let (raw_f, _, lim) = h.meters_to_raw(pose.height_offset_m, false);
                            if let Some(l) = lim {
                                limitations.push(l);
                            }
                            push_persistent!(0, &h.param, OscValue::Float(raw_f));
                            if let Some(ref reapply) = h.reapply_param {
                                if can_write(reapply) {
                                    messages.push(ScheduledMessage { delay_ms: 0, param: reapply.clone(), value: OscValue::Bool(true) });
                                    messages.push(ScheduledMessage { delay_ms: pulse_ms, param: reapply.clone(), value: OscValue::Bool(false) });
                                }
                            }
                        }
                    }
                }
            }
            SystemMode::LocofixV6 => {
                let effective_stationary = chosen.stationary_only || pose.stationary;
                push_persistent!(0, "LocoStationary", OscValue::Bool(effective_stationary));
                push_persistent!(0, "DisLoco", OscValue::Bool(pose.no_locomotion));

                if let PoseSelector::LocofixV6Slot { posture, param, value, .. } = &chosen.selector {
                    push_persistent!(0, param, OscValue::Float(*value));
                    if *posture != PostureSlot::Stand {
                        limitations.push(Limitation::DesktopPostureLocal);
                    }
                }

                if pose.height_custom {
                    if let Some(ref h) = target.height {
                        if can_write(&h.param) {
                            let (raw_f, _, lim) = h.meters_to_raw(pose.height_offset_m, false);
                            if let Some(l) = lim {
                                limitations.push(l);
                            }
                            push_persistent!(0, &h.param, OscValue::Float(raw_f));
                            if let Some(ref reapply) = h.reapply_param {
                                if can_write(reapply) {
                                    messages.push(ScheduledMessage { delay_ms: 0, param: reapply.clone(), value: OscValue::Bool(true) });
                                    messages.push(ScheduledMessage { delay_ms: pulse_ms, param: reapply.clone(), value: OscValue::Bool(false) });
                                }
                            }
                        } else {
                            limitations.push(Limitation::NoFloatOnTarget);
                        }
                    }
                }
            }
            SystemMode::Nirvash => {
                if let PoseSelector::IntToggle { param, value } = &chosen.selector {
                    push_persistent!(0, param, OscValue::Int(*value));
                }
                // Nirvash Locomotion is inverted: false = stationary, true = locomotion enabled.
                push_persistent!(0, "Locomotion", OscValue::Bool(!pose.stationary)); // i18n: not shown
                push_persistent!(0, "PoseSpace", OscValue::Bool(pose.pose_space));

                if pose.height_custom {
                    if let Some(ref h) = target.height {
                        if can_write(&h.param) {
                            let (raw_f, _, lim) = h.meters_to_raw(pose.height_offset_m, false);
                            if let Some(l) = lim {
                                limitations.push(l);
                            }
                            push_persistent!(0, &h.param, OscValue::Float(raw_f));
                        }
                    }
                }
            }
        }

        Some(PosePlan {
            target_system_id: target.id.clone(),
            target_system_name: target.name.clone(),
            target_pose_id: chosen.id.clone(),
            exact: false,
            messages,
            expected_persistent,
            limitations,
        })
    }

    fn plan_exact(
        &self,
        target: &SystemDef,
        can_write: &dyn Fn(&str) -> bool,
        pose: &NeutralPose,
        origin: &ExactOrigin,
    ) -> PosePlan {
        let mut messages = Vec::new();
        let mut expected_persistent = BTreeMap::new();
        let mut limitations = Vec::new();
        let pulse_ms = target.behavior.pulse_ms;

        match target.behavior.mode {
            SystemMode::Gogoloco => {
                // Send all persistent non-emote, non-float parameters present on both source and target.
                for p in &target.parameters {
                    if matches!(p.role, ParamRole::PoseEmote | ParamRole::FloatHeight | ParamRole::FloatHeightHigh) {
                        continue;
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        if can_write(&p.name) {
                            messages.push(ScheduledMessage { delay_ms: 0, param: p.name.clone(), value: val.clone() });
                            expected_persistent.insert(p.name.clone(), val.clone());
                        }
                    }
                }

                // Pulse active pose emote if one was active on the previous avatar.
                let mut emote_pulsed = false;
                if let Some(code) = origin.active_emote {
                    if can_write("VRCEmote") {
                        messages.push(ScheduledMessage { delay_ms: 0, param: "VRCEmote".into(), value: OscValue::Int(code) });
                        messages.push(ScheduledMessage { delay_ms: pulse_ms, param: "VRCEmote".into(), value: OscValue::Int(0) });
                        emote_pulsed = true;
                    }
                }

                // Apply exact Go/Float (and Go/Height) after pose entry if height was custom.
                if pose.height_custom {
                    if let Some(rf) = origin.raw_float {
                        if can_write("Go/Float") {
                            let delay = if emote_pulsed { target.behavior.post_pose_float_delay_ms } else { 0 };
                            if let Some(apply_emote) = target.behavior.float_emote {
                                if can_write("VRCEmote") {
                                    messages.push(ScheduledMessage { delay_ms: delay, param: "VRCEmote".into(), value: OscValue::Int(apply_emote) });
                                }
                            }
                            messages.push(ScheduledMessage { delay_ms: delay, param: "Go/Float".into(), value: OscValue::Float(rf) });
                            expected_persistent.insert("Go/Float".into(), OscValue::Float(rf));
                            if let Some(rh) = origin.raw_height {
                                if can_write("Go/Height") {
                                    messages.push(ScheduledMessage { delay_ms: delay, param: "Go/Height".into(), value: OscValue::Float(rh) });
                                    expected_persistent.insert("Go/Height".into(), OscValue::Float(rh));
                                }
                            }
                            if target.behavior.float_emote.is_some() && can_write("VRCEmote") {
                                messages.push(ScheduledMessage { delay_ms: delay + pulse_ms, param: "VRCEmote".into(), value: OscValue::Int(0) });
                            }
                        }
                    }
                }
            }
            SystemMode::LocofixV7 | SystemMode::LocofixV6 => {
                let mut sent_float = false;
                for p in &target.parameters {
                    if matches!(p.role, ParamRole::FloatReapply | ParamRole::FloatReset) {
                        continue;
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        if can_write(&p.name) {
                            if p.role == ParamRole::FloatHeight {
                                sent_float = true;
                            }
                            messages.push(ScheduledMessage { delay_ms: 0, param: p.name.clone(), value: val.clone() });
                            expected_persistent.insert(p.name.clone(), val.clone());
                        }
                    }
                }
                if pose.height_custom {
                    if sent_float {
                        if let Some(reapply) = target.height.as_ref().and_then(|h| h.reapply_param.as_deref()) {
                            if can_write(reapply) {
                                messages.push(ScheduledMessage { delay_ms: 0, param: reapply.to_string(), value: OscValue::Bool(true) });
                                messages.push(ScheduledMessage { delay_ms: pulse_ms, param: reapply.to_string(), value: OscValue::Bool(false) });
                            }
                        }
                    } else {
                        limitations.push(Limitation::NoFloatOnTarget);
                    }
                }
            }
            SystemMode::Nirvash => {
                for p in &target.parameters {
                    if p.role == ParamRole::ResetPose {
                        continue;
                    }
                    if let Some(val) = origin.raw_params.get(&p.name) {
                        if can_write(&p.name) {
                            messages.push(ScheduledMessage { delay_ms: 0, param: p.name.clone(), value: val.clone() });
                            expected_persistent.insert(p.name.clone(), val.clone());
                        }
                    }
                }
            }
        }

        PosePlan {
            target_system_id: target.id.clone(),
            target_system_name: target.name.clone(),
            target_pose_id: origin.pose_id.clone().unwrap_or_else(|| "exact".into()),
            exact: true,
            messages,
            expected_persistent,
            limitations,
        }
    }
}

/// Checks if a parameter name belongs to any supported locomotion system in the shipped catalog.
pub fn is_pose_parameter(name: &str) -> bool {
    Catalog::shipped().is_pose_parameter(name)
}

/// Checks if a parameter name should be fed into [`PoseCarryMachine::observe_parameter`].
pub fn is_watched_parameter(name: &str) -> bool {
    is_pose_parameter(name) || matches!(name, "Upright" | "VRMode" | "VelocityMagnitude" | "Seated" | "Grounded") // i18n: not shown
}

/// Parses a VRChat LocalLow avatar OSC config JSON (`<LocalLow>/VRChat/VRChat/OSC/<usr>/Avatars/<avtr>.json`)
/// and extracts the set of writable/present parameter names.
pub fn parse_osc_config_json(text: &str) -> Option<BTreeSet<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let params = value.get("parameters")?.as_array()?;
    let mut names = BTreeSet::new();
    for entry in params {
        if let Some(name) = entry.get("name").and_then(|n| n.as_str()).filter(|n| !n.is_empty()) {
            names.insert(name.to_string());
        } else if let Some(addr) = entry.get("input").and_then(|i| i.get("address")).and_then(|a| a.as_str()) {
            if let Some(name) = addr.strip_prefix("/avatar/parameters/").filter(|n| !n.is_empty()) {
                names.insert(name.to_string());
            }
        }
    }
    (!names.is_empty()).then_some(names)
}

/// Looks up an avatar's OSC config file under `<vrchat_root>/OSC/<usr_*>/Avatars/<avatar_id>.json`.
/// Only reads under `vrchat_root`; never scans outside it.
pub fn read_osc_config_params(vrchat_root: &Path, avatar_id: &str) -> Option<BTreeSet<String>> {
    if avatar_id.is_empty() || avatar_id.contains('/') || avatar_id.contains('\\') || avatar_id.contains("..") {
        return None;
    }
    let osc_dir = vrchat_root.join("OSC");
    let entries = std::fs::read_dir(&osc_dir).ok()?;
    let filename = format!("{avatar_id}.json");
    let mut best: Option<(std::time::SystemTime, BTreeSet<String>)> = None;
    for entry in entries.flatten() {
        let candidate = entry.path().join("Avatars").join(&filename); // i18n: not shown
        if !candidate.is_file() {
            continue;
        }
        let mtime = std::fs::metadata(&candidate).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        if let Ok(text) = std::fs::read_to_string(&candidate) {
            if let Some(names) = parse_osc_config_json(&text) {
                if best.as_ref().is_none_or(|(prev, _)| mtime >= *prev) {
                    best = Some((mtime, names));
                }
            }
        }
    }
    best.map(|(_, names)| names)
}

/// Actions returned by [`PoseCarryMachine`] for the runtime to execute.
#[derive(Clone, Debug, PartialEq)]
pub enum CarryAction {
    None,
    /// Apply the planned pose messages to VRChat.
    Apply(PosePlan),
    /// Re-apply the planned pose after VRChat reset a parameter back to its default during settle.
    Reapply(PosePlan),
    /// The target avatar has no supported locomotion system.
    UnsupportedTarget,
    /// The person changed their own pose or moved after the switch; stop fighting them.
    CancelledByUser,
    /// Settle window completed or timed out cleanly.
    Done,
}

#[derive(Clone, Debug)]
struct PendingCarry {
    source_system: DetectedSystem,
    pose: NeutralPose,
    target_avatar: String,
    started_at: Instant,
}

#[derive(Clone, Debug)]
struct SettlingState {
    avatar: String,
    plan: PosePlan,
    applied_at: Instant,
    last_send: Instant,
    reapplies: u8,
}

#[derive(Clone, Debug)]
enum CarryPhase {
    Idle,
    WaitingForParams(PendingCarry),
    Settling(SettlingState),
}

/// Deterministic state machine for live pose tracking, delayed avatar parameter arrival,
/// VRChat default-reset re-application, and yielding immediately to user input.
#[derive(Clone, Debug)]
pub struct PoseCarryMachine {
    catalog: Catalog,
    current_avatar: Option<String>,
    current_system: Option<DetectedSystem>,
    values: BTreeMap<String, OscValue>,
    last_pose_emote: Option<i32>,
    vr_mode: bool,
    phase: CarryPhase,
}

impl Default for PoseCarryMachine {
    fn default() -> Self {
        Self::shipped()
    }
}

impl PoseCarryMachine {
    pub fn new(catalog: Catalog) -> Self {
        Self {
            catalog,
            current_avatar: None,
            current_system: None,
            values: BTreeMap::new(),
            last_pose_emote: None,
            vr_mode: false,
            phase: CarryPhase::Idle,
        }
    }

    pub fn shipped() -> Self {
        Self::new(Catalog::shipped().clone())
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    pub fn current_system(&self) -> Option<&DetectedSystem> {
        self.current_system.as_ref()
    }

    pub fn last_pose_emote(&self) -> Option<i32> {
        self.last_pose_emote
    }

    pub fn is_active(&self) -> bool {
        !matches!(self.phase, CarryPhase::Idle)
    }

    /// Next deadline when [`Self::tick`] will expire waiting or settling.
    pub fn next_due(&self) -> Option<Instant> {
        match &self.phase {
            CarryPhase::Idle => None,
            CarryPhase::WaitingForParams(p) => Some(p.started_at + PARAM_WAIT_TIMEOUT),
            CarryPhase::Settling(s) => Some(s.applied_at + SETTLE_WINDOW),
        }
    }

    /// Reads the current avatar's pose into a [`NeutralPose`], if a supported locomotion system is detected.
    pub fn current_pose(&self) -> Option<NeutralPose> {
        let sys = self.current_system.as_ref()?;
        self.catalog.read_pose(&sys.id, &self.values, self.last_pose_emote, self.vr_mode)
    }

    /// Called when VRChat switches to `new_avatar_id` (via `/avatar/change` or log).
    pub fn on_avatar_switch(&mut self, new_avatar_id: &str, keep_pose: bool, now: Instant) {
        if self.current_avatar.as_deref() == Some(new_avatar_id) {
            return;
        }
        // Snapshot the outgoing pose before resetting live state.
        let pending = if keep_pose {
            match &self.phase {
                // Rapid A -> B -> C switch: preserve the original pose from A if B never finished settling.
                CarryPhase::WaitingForParams(prev) => Some(PendingCarry {
                    source_system: prev.source_system.clone(),
                    pose: prev.pose.clone(),
                    target_avatar: new_avatar_id.to_string(),
                    started_at: now,
                }),
                _ => self.current_system.clone().and_then(|sys| {
                    self.catalog.read_pose(&sys.id, &self.values, self.last_pose_emote, self.vr_mode).map(|pose| PendingCarry {
                        source_system: sys,
                        pose,
                        target_avatar: new_avatar_id.to_string(),
                        started_at: now,
                    })
                }),
            }
        } else {
            None
        };

        self.current_avatar = Some(new_avatar_id.to_string());
        self.current_system = None;
        self.last_pose_emote = None;
        self.values.clear();
        self.phase = match pending {
            Some(p) => CarryPhase::WaitingForParams(p),
            None => CarryPhase::Idle,
        };
    }

    /// Called once the avatar's parameter list (from OSCQuery or LocalLow OSC config) and current values arrive.
    pub fn on_avatar_parameters(
        &mut self,
        avatar_id: Option<&str>,
        param_names: &BTreeSet<String>,
        values: &BTreeMap<String, OscValue>,
        now: Instant,
    ) -> CarryAction {
        if let Some(id) = avatar_id {
            if self.current_avatar.is_none() {
                self.current_avatar = Some(id.to_string());
            } else if self.current_avatar.as_deref() != Some(id) {
                return CarryAction::None;
            }
        }

        for (k, v) in values {
            if is_watched_parameter(k) {
                self.update_live_value(k, v);
            }
        }

        let detected = self.catalog.detect(param_names);
        if detected.is_some() || !param_names.is_empty() {
            self.current_system = detected.clone();
        }

        let pending = match &self.phase {
            CarryPhase::WaitingForParams(p) => p.clone(),
            _ => return CarryAction::None,
        };

        if let Some(id) = avatar_id {
            if id != pending.target_avatar {
                return CarryAction::None;
            }
        }

        if now.saturating_duration_since(pending.started_at) >= PARAM_WAIT_TIMEOUT {
            self.phase = CarryPhase::Idle;
            return CarryAction::Done;
        }

        // Empty parameter set means OSCQuery hasn't populated yet: keep waiting.
        if param_names.is_empty() {
            return CarryAction::None;
        }

        let Some(target) = detected else {
            self.phase = CarryPhase::Idle;
            return CarryAction::UnsupportedTarget;
        };

        let Some(plan) = self.catalog.plan_pose(&target.id, param_names, &pending.pose, self.vr_mode) else {
            self.phase = CarryPhase::Idle;
            return CarryAction::UnsupportedTarget;
        };

        // Remember active emote if our plan sends one, so a subsequent switch remembers it too.
        if let Some(msg) = plan.messages.iter().find(|m| m.param == "VRCEmote" && matches!(m.value, OscValue::Int(c) if (212..=253).contains(&c))) {
            if let OscValue::Int(code) = msg.value {
                self.last_pose_emote = Some(code);
            }
        }

        self.phase = CarryPhase::Settling(SettlingState {
            avatar: pending.target_avatar,
            plan: plan.clone(),
            applied_at: now,
            last_send: now,
            reapplies: 0,
        });
        let _ = pending.source_system;
        CarryAction::Apply(plan)
    }

    /// Called whenever VRChat sends an incoming `/avatar/parameters/<name>` OSC message.
    pub fn on_incoming_parameter(&mut self, name: &str, value: &OscValue, now: Instant) -> CarryAction {
        if !is_watched_parameter(name) {
            return CarryAction::None;
        }
        self.update_live_value(name, value);

        let settling = match &mut self.phase {
            CarryPhase::Settling(s) => s,
            _ => return CarryAction::None,
        };

        if now.saturating_duration_since(settling.applied_at) >= SETTLE_WINDOW {
            self.phase = CarryPhase::Idle;
            return CarryAction::Done;
        }

        let in_echo_grace = now.saturating_duration_since(settling.last_send) < ECHO_GRACE;

        // Moving away after grace window means the person took control.
        if name == "VelocityMagnitude" {
            if let Some(speed) = osc_as_f32(Some(value)) {
                if speed > 0.35 && !in_echo_grace {
                    self.phase = CarryPhase::Idle;
                    return CarryAction::CancelledByUser;
                }
            }
            return CarryAction::None;
        }

        let Some(target_sys) = self.catalog.system(&settling.plan.target_system_id) else {
            return CarryAction::None;
        };

        // Ignore parameters not belonging to the target locomotion system.
        let Some(param_def) = target_sys.param_by_name(name) else {
            return CarryAction::None;
        };

        // Momentary pose reset or a different pose emote picked by the person: stop immediately.
        if param_def.role == ParamRole::PoseEmote {
            if let Some(code) = osc_as_i32(Some(value)) {
                if code == 0 {
                    return CarryAction::None;
                }
                if target_sys.behavior.reset_emote == Some(code) {
                    self.phase = CarryPhase::Idle;
                    return CarryAction::CancelledByUser;
                }
                let planned_emote = settling
                    .plan
                    .messages
                    .iter()
                    .find(|m| m.param == name && matches!(m.value, OscValue::Int(c) if c != 0))
                    .and_then(|m| osc_as_i32(Some(&m.value)));
                let planned_float_emote = target_sys.behavior.float_emote;
                if Some(code) != planned_emote && Some(code) != planned_float_emote {
                    self.phase = CarryPhase::Idle;
                    return CarryAction::CancelledByUser;
                }
            }
            return CarryAction::None;
        }

        if matches!(param_def.role, ParamRole::FloatReapply | ParamRole::FloatReset | ParamRole::ResetPose) {
            if param_def.role == ParamRole::ResetPose && matches!(value, OscValue::Bool(true)) {
                self.phase = CarryPhase::Idle;
                return CarryAction::CancelledByUser;
            }
            return CarryAction::None;
        }

        // Check against the persistent value we applied.
        let Some(expected) = settling.plan.expected_persistent.get(name) else {
            // User changed a locomotion parameter we didn't touch (after echo grace) -> respect the user.
            if !in_echo_grace && !target_sys.is_default_value(name, value) {
                self.phase = CarryPhase::Idle;
                return CarryAction::CancelledByUser;
            }
            return CarryAction::None;
        };

        if osc_approx_eq(expected, value) {
            return CarryAction::None;
        }

        // Value differs from what we applied.
        if in_echo_grace {
            return CarryAction::None;
        }

        // Did VRChat revert this parameter back to its default?
        if target_sys.is_default_value(name, value) {
            if settling.reapplies < MAX_REAPPLIES && now.saturating_duration_since(settling.last_send) >= REAPPLY_COOLDOWN {
                settling.reapplies += 1;
                settling.last_send = now;
                let plan = settling.plan.clone();
                return CarryAction::Reapply(plan);
            }
            return CarryAction::None;
        }

        // Non-default value different from ours: the person chose a new pose/height themselves.
        self.phase = CarryPhase::Idle;
        CarryAction::CancelledByUser
    }

    /// Periodic tick to expire waiting / settling phases cleanly.
    pub fn tick(&mut self, now: Instant) -> CarryAction {
        match &self.phase {
            CarryPhase::WaitingForParams(p) if now.saturating_duration_since(p.started_at) >= PARAM_WAIT_TIMEOUT => {
                self.phase = CarryPhase::Idle;
                CarryAction::Done
            }
            CarryPhase::Settling(s) if now.saturating_duration_since(s.applied_at) >= SETTLE_WINDOW => {
                let _ = &s.avatar;
                self.phase = CarryPhase::Idle;
                CarryAction::Done
            }
            _ => CarryAction::None,
        }
    }

    fn update_live_value(&mut self, name: &str, value: &OscValue) {
        if name == "VRMode" {
            if let Some(m) = osc_as_i32(Some(value)) {
                self.vr_mode = m != 0;
            }
        }
        if name == "VRCEmote" {
            if let Some(code) = osc_as_i32(Some(value)) {
                if (212..=253).contains(&code) && code != 214 {
                    self.last_pose_emote = Some(code);
                } else if code == 255 {
                    self.last_pose_emote = None;
                }
            }
        }
        if name == "VelocityMagnitude" {
            if let Some(speed) = osc_as_f32(Some(value)) {
                let stationary = matches!(self.values.get("Go/Stationary"), Some(OscValue::Bool(true)));
                if speed > 0.25 && !stationary {
                    self.last_pose_emote = None;
                }
            }
        }
        self.values.insert(name.to_string(), value.clone());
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

fn read_bool_role(sys: &SystemDef, values: &BTreeMap<String, OscValue>, role: ParamRole) -> Option<bool> {
    let def = sys.param_by_role(role)?;
    let raw = osc_as_bool(values.get(&def.name))?;
    Some(if def.inverted { !raw } else { raw })
}

fn read_posture(sys: &SystemDef, values: &BTreeMap<String, OscValue>, vr_mode: bool, upright: f32) -> PostureSlot {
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

fn osc_as_f32(v: Option<&OscValue>) -> Option<f32> {
    match v? {
        OscValue::Float(f) if f.is_finite() => Some(*f),
        OscValue::Int(i) => Some(*i as f32),
        OscValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

fn osc_as_i32(v: Option<&OscValue>) -> Option<i32> {
    match v? {
        OscValue::Int(i) => Some(*i),
        OscValue::Float(f) if f.is_finite() => Some(f.round() as i32),
        OscValue::Bool(b) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

fn osc_as_bool(v: Option<&OscValue>) -> Option<bool> {
    match v? {
        OscValue::Bool(b) => Some(*b),
        OscValue::Int(i) => Some(*i != 0),
        OscValue::Float(f) if f.is_finite() => Some(*f > 0.5),
        _ => None,
    }
}

fn osc_approx_eq(a: &OscValue, b: &OscValue) -> bool {
    match (a, b) {
        (OscValue::Bool(x), OscValue::Bool(y)) => x == y,
        (OscValue::Int(x), OscValue::Int(y)) => x == y,
        (OscValue::Float(x), OscValue::Float(y)) => (x - y).abs() < 0.015,
        (OscValue::Int(x), OscValue::Float(y)) | (OscValue::Float(y), OscValue::Int(x)) => (*x as f32 - y).abs() < 0.05,
        (OscValue::Bool(x), OscValue::Int(y)) | (OscValue::Int(y), OscValue::Bool(x)) => *x == (*y != 0),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    // Real parameter lists taken verbatim from each extracted package / public repo.
    fn gogo_186_beyond_params() -> BTreeSet<String> {
        set(&[
            "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
            "Go/StandIdle", "Go/StandType", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming",
            "Go/PuppetX", "Go/PuppetY", "Go/Height", "Go/StandIdleMirror", "Go/CrouchIdleMirror",
            "Go/ProneIdleMirror", "Go/Dash", "Go/DashDistance", "Go/Dash/Right/FistWeight", "Go/Station/Chair",
        ])
    }

    fn gogo_186_params() -> BTreeSet<String> {
        set(&[
            "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
            "Go/StandIdle", "Go/StandType", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming",
            "Go/PuppetX", "Go/PuppetY", "Go/Height", "Go/StandIdleMirror", "Go/CrouchIdleMirror",
            "Go/ProneIdleMirror",
        ])
    }

    fn gogo_183_lastation_params() -> BTreeSet<String> {
        set(&[
            "VRCEmote", "Go/Float", "Go/PoseRadial", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
            "Go/StandIdle", "Go/CrouchIdle", "Go/ProneIdle", "Go/Swimming", "Go/PuppetX", "Go/PuppetY", "Go/Height",
        ])
    }

    fn gogo_broke_params() -> BTreeSet<String> {
        set(&[
            "VRCEmote", "Go/Float", "Go/Stationary", "Go/Locomotion", "Go/Jump&Fall",
            "Go/CrouchIdle", "Go/ProneIdle", "Go/ScaleFloat",
        ])
    }

    fn locofix_v7_params() -> BTreeSet<String> {
        set(&[
            "LocoFix/Stationary", "LocoFix/LocoFloat", "LocoFix/DesktopStandPose", "LocoFix/DesktopCrouchPose",
            "LocoFix/DesktopPronePose", "LocoFix/VRStandPose", "LocoFix/VRCrouchPose", "LocoFix/VRPronePose",
            "LocoFix/KeepPose", "LocoFix/DesktopDisLocomotion", "LocoFix/VRDisLocomotion",
            "LocoFix/FBTDisLocomotion", "LocoFix/DesktopProneHeadlock", "LocoFix/LocoFloatReapply",
            "LocoFix/VRPoseMode", "LocoFix/LocoFloatReset",
        ])
    }

    fn locofix_v6_params() -> BTreeSet<String> {
        set(&["DisLoco", "LocoStationary", "LocoPoseFloat", "LocoFloat", "LocoFloatReapply"])
    }

    fn nirvash_v10_params() -> BTreeSet<String> {
        set(&["SittingAnim", "PlaySpace", "PoseSpace", "Locomotion", "ResetPose"])
    }

    #[test]
    fn detects_every_supported_system_from_real_package_parameter_lists() {
        let cat = Catalog::shipped();
        assert_eq!(cat.detect(&gogo_186_beyond_params()).unwrap().id, "gogoloco_1_8_6_beyond");
        assert_eq!(cat.detect(&gogo_186_params()).unwrap().id, "gogoloco_1_8_6");
        assert_eq!(cat.detect(&gogo_183_lastation_params()).unwrap().id, "gogoloco_1_8_3");
        assert_eq!(cat.detect(&gogo_broke_params()).unwrap().id, "gogoloco_broke");
        assert_eq!(cat.detect(&locofix_v7_params()).unwrap().id, "locofix_v7");
        assert_eq!(cat.detect(&locofix_v6_params()).unwrap().id, "locofix_v6");
        assert_eq!(cat.detect(&nirvash_v10_params()).unwrap().id, "nirvash_laydown_v10");
        assert!(cat.detect(&set(&["Hoodie", "Hue", "VRMode"])).is_none());
    }

    #[test]
    fn parses_vrchat_osc_config_json_and_reads_from_temp_dir() {
        let json = "\u{feff}{\"id\":\"avtr_test_1\",\"name\":\"Demo\",\"parameters\":[\
            {\"name\":\"SittingAnim\",\"input\":{\"address\":\"/avatar/parameters/SittingAnim\",\"type\":\"Int\"}},\
            {\"name\":\"PlaySpace\",\"input\":{\"address\":\"/avatar/parameters/PlaySpace\",\"type\":\"Float\"}},\
            {\"name\":\"Locomotion\",\"input\":{\"address\":\"/avatar/parameters/Locomotion\",\"type\":\"Bool\"}}\
        ]}";
        let names = parse_osc_config_json(json).unwrap();
        assert_eq!(Catalog::shipped().detect(&names).unwrap().id, "nirvash_laydown_v10");

        let root = std::env::temp_dir().join(format!("orbiters-loco-osc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let av_dir = root.join("OSC").join("usr_123").join("Avatars");
        std::fs::create_dir_all(&av_dir).unwrap();
        std::fs::write(av_dir.join("avtr_test_1.json"), json).unwrap();
        let read = read_osc_config_params(&root, "avtr_test_1").unwrap();
        assert_eq!(read, names);
        assert!(read_osc_config_params(&root, "../escape").is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn same_system_round_trip_is_exact_for_every_system() {
        let cat = Catalog::shipped();

        // 1. GoGo Loco 1.8.6: active pose emote 246 (sit crossed legs) + custom vertical float 0.50 + stationary.
        let gogo_vals = BTreeMap::from([
            ("VRCEmote".into(), OscValue::Int(0)), // momentary already released
            ("Go/Float".into(), OscValue::Float(0.50)),
            ("Go/Stationary".into(), OscValue::Bool(true)),
            ("Go/Locomotion".into(), OscValue::Bool(false)),
            ("Go/StandIdle".into(), OscValue::Int(1)),
            ("Go/CrouchIdle".into(), OscValue::Int(2)),
            ("Go/ProneIdle".into(), OscValue::Int(4)),
            ("Go/StandIdleMirror".into(), OscValue::Bool(true)),
        ]);
        let neutral = cat.read_pose("gogoloco_1_8_6", &gogo_vals, Some(246), false).unwrap();
        assert_eq!(neutral.kind, PoseKind::Sit);
        assert_eq!(neutral.variant, "sit_crossed");
        assert!(neutral.height_custom);
        assert!(neutral.stationary);
        let plan = cat.plan_pose("gogoloco_1_8_6", &gogo_186_params(), &neutral, false).unwrap();
        assert!(plan.exact);
        assert!(plan.messages.iter().any(|m| m.delay_ms == 0 && m.param == "VRCEmote" && m.value == OscValue::Int(246)));
        assert!(plan.messages.iter().any(|m| m.delay_ms == 150 && m.param == "VRCEmote" && m.value == OscValue::Int(0)));
        assert!(plan.messages.iter().any(|m| m.delay_ms == 300 && m.param == "VRCEmote" && m.value == OscValue::Int(125)));
        assert!(plan.messages.iter().any(|m| m.delay_ms == 300 && m.param == "Go/Float" && m.value == OscValue::Float(0.50)));
        assert!(plan.messages.iter().any(|m| m.delay_ms == 450 && m.param == "VRCEmote" && m.value == OscValue::Int(0)));
        assert_eq!(plan.expected_persistent.get("Go/Stationary"), Some(&OscValue::Bool(true)));
        assert_eq!(plan.expected_persistent.get("Go/StandIdleMirror"), Some(&OscValue::Bool(true)));

        // 2. WetCat Locomotion 7.0: VR prone stationary lay-on-back + custom float 0.45.
        let v7_vals = BTreeMap::from([
            ("LocoFix/Stationary".into(), OscValue::Bool(true)),
            ("LocoFix/VRPoseMode".into(), OscValue::Int(3)),
            ("LocoFix/VRPronePose".into(), OscValue::Int(0)),
            ("LocoFix/LocoFloat".into(), OscValue::Float(0.45)),
        ]);
        let neutral_v7 = cat.read_pose("locofix_v7", &v7_vals, None, true).unwrap();
        assert_eq!(neutral_v7.kind, PoseKind::Lie);
        assert_eq!(neutral_v7.variant, "lie_back_relax");
        let plan_v7 = cat.plan_pose("locofix_v7", &locofix_v7_params(), &neutral_v7, true).unwrap();
        assert!(plan_v7.exact);
        assert_eq!(plan_v7.expected_persistent.get("LocoFix/VRPoseMode"), Some(&OscValue::Int(3)));
        assert_eq!(plan_v7.expected_persistent.get("LocoFix/VRPronePose"), Some(&OscValue::Int(0)));
        assert_eq!(plan_v7.expected_persistent.get("LocoFix/LocoFloat"), Some(&OscValue::Float(0.45)));
        assert!(plan_v7.messages.iter().any(|m| m.param == "LocoFix/LocoFloatReapply" && m.value == OscValue::Bool(true)));
        assert!(plan_v7.messages.iter().any(|m| m.delay_ms == 150 && m.param == "LocoFix/LocoFloatReapply" && m.value == OscValue::Bool(false)));

        // 3. WetCat Locomotion 6.02: crouch meditate sit (0.375) + stationary + float 0.5.
        let v6_vals = BTreeMap::from([
            ("Upright".into(), OscValue::Float(0.5)),
            ("LocoStationary".into(), OscValue::Bool(true)),
            ("LocoPoseFloat".into(), OscValue::Float(0.375)),
            ("LocoFloat".into(), OscValue::Float(0.5)),
        ]);
        let neutral_v6 = cat.read_pose("locofix_v6", &v6_vals, None, false).unwrap();
        assert_eq!(neutral_v6.kind, PoseKind::Sit);
        let plan_v6 = cat.plan_pose("locofix_v6", &locofix_v6_params(), &neutral_v6, false).unwrap();
        assert!(plan_v6.exact);
        assert_eq!(plan_v6.expected_persistent.get("LocoPoseFloat"), Some(&OscValue::Float(0.375)));
        assert_eq!(plan_v6.expected_persistent.get("LocoFloat"), Some(&OscValue::Float(0.5)));

        // 4. Nirvash v10: SittingAnim = 52 (sit crossed legs) + PlaySpace = 0.5 + stationary (Locomotion = false).
        let nirv_vals = BTreeMap::from([
            ("SittingAnim".into(), OscValue::Int(52)),
            ("PlaySpace".into(), OscValue::Float(0.5)),
            ("PoseSpace".into(), OscValue::Bool(true)),
            ("Locomotion".into(), OscValue::Bool(false)),
        ]);
        let neutral_n = cat.read_pose("nirvash_laydown_v10", &nirv_vals, None, false).unwrap();
        assert_eq!(neutral_n.kind, PoseKind::Sit);
        assert!(neutral_n.stationary, "Nirvash Locomotion=false means stationary");
        let plan_n = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &neutral_n, false).unwrap();
        assert!(plan_n.exact);
        assert_eq!(plan_n.expected_persistent.get("SittingAnim"), Some(&OscValue::Int(52)));
        assert_eq!(plan_n.expected_persistent.get("PlaySpace"), Some(&OscValue::Float(0.5)));
        assert_eq!(plan_n.expected_persistent.get("Locomotion"), Some(&OscValue::Bool(false)));
    }

    #[test]
    fn cross_system_matrix_preserves_kind_wherever_target_supports_it() {
        let cat = Catalog::shipped();
        let all_systems: Vec<&SystemDef> = cat.systems.iter().collect();
        let mut pairs_checked = 0usize;

        for src in &all_systems {
            for src_pose in &src.poses {
                let neutral = NeutralPose {
                    kind: src_pose.kind,
                    variant: src_pose.variant.clone(),
                    facing: src_pose.facing,
                    mirrored: false,
                    height_offset_m: 1.0,
                    height_custom: true,
                    stationary: src_pose.stationary_only,
                    no_locomotion: false,
                    pose_space: false,
                    exact: None, // force cross-system path
                };
                for dst in &all_systems {
                    for vr_mode in [false, true] {
                        let dst_params: BTreeSet<String> = dst.parameters.iter().map(|p| p.name.clone()).collect();
                        let plan = cat
                            .plan_pose(&dst.id, &dst_params, &neutral, vr_mode)
                            .unwrap_or_else(|| panic!("no plan for {}:{} -> {}", src.id, src_pose.id, dst.id));
                        let target_pose = dst
                            .poses
                            .iter()
                            .find(|p| p.id == plan.target_pose_id)
                            .unwrap_or_else(|| panic!("unknown target pose {}", plan.target_pose_id));
                        let target_has_kind = dst
                            .poses
                            .iter()
                            .any(|p| p.kind == src_pose.kind && (!p.vr_only || vr_mode) && (!p.desktop_only || !vr_mode));
                        if target_has_kind {
                            assert_eq!(
                                target_pose.kind, src_pose.kind,
                                "kind lost for {}:{} ({:?}) -> {}:{} ({:?}) vr={vr_mode}",
                                src.id, src_pose.id, src_pose.kind, dst.id, target_pose.id, target_pose.kind
                            );
                        }
                        assert!(!plan.messages.is_empty(), "plan must emit messages for {} -> {}", src.id, dst.id);
                        pairs_checked += 1;
                    }
                }
            }
        }
        assert!(pairs_checked > 500, "checked {pairs_checked} pose pairs");
    }

    #[test]
    fn cross_system_height_converts_between_controller_curves() {
        let cat = Catalog::shipped();
        // WetCat LocoFix v7 at LocoFloat = 0.50 is exactly +2.0 m.
        let v7_vals = BTreeMap::from([
            ("LocoFix/Stationary".into(), OscValue::Bool(false)),
            ("LocoFix/VRPoseMode".into(), OscValue::Int(2)),
            ("LocoFix/VRCrouchPose".into(), OscValue::Int(3)), // Meditate Sit
            ("LocoFix/LocoFloat".into(), OscValue::Float(0.50)),
        ]);
        let neutral = cat.read_pose("locofix_v7", &v7_vals, None, true).unwrap();
        assert!((neutral.height_offset_m - 2.0).abs() < 0.02, "expected +2.0 m, got {}", neutral.height_offset_m);

        // Convert to Nirvash (0..1 => 0..3.7 m): +2.0 m => ~0.5405, and Meditate Sit => Sitting Legs Crossed (52).
        let to_nirv = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &neutral, true).unwrap();
        assert_eq!(to_nirv.expected_persistent.get("SittingAnim"), Some(&OscValue::Int(52)));
        let Some(OscValue::Float(ps)) = to_nirv.expected_persistent.get("PlaySpace") else { panic!("missing PlaySpace") };
        assert!((ps - (2.0 / 3.7)).abs() < 0.02, "expected ~0.54, got {ps}");

        // Negative height (-0.8 m) into Nirvash clamps at 0.0 and notes BelowFloorUnsupported.
        let below = NeutralPose {
            kind: PoseKind::Sit,
            variant: "sit_crossed".into(),
            facing: Facing::Forward,
            mirrored: false,
            height_offset_m: -0.8,
            height_custom: true,
            stationary: true,
            no_locomotion: false,
            pose_space: false,
            exact: None,
        };
        let clamped = cat.plan_pose("nirvash_laydown_v10", &nirvash_v10_params(), &below, false).unwrap();
        assert_eq!(clamped.expected_persistent.get("PlaySpace"), Some(&OscValue::Float(0.0)));
        assert!(clamped.limitations.contains(&Limitation::BelowFloorUnsupported));
    }

    #[test]
    fn timing_state_machine_handles_late_params_vrchat_override_and_user_cancel() {
        let mut m = PoseCarryMachine::shipped();
        let t0 = Instant::now();

        // Avatar A has GoGo Loco 1.8.6, user sits crossed legs (246) and floats up.
        let a_vals = BTreeMap::from([
            ("Go/Float".into(), OscValue::Float(0.45)),
            ("Go/Stationary".into(), OscValue::Bool(true)),
        ]);
        assert_eq!(m.on_avatar_parameters(Some("avtr_a"), &gogo_186_params(), &a_vals, t0), CarryAction::None);
        assert_eq!(m.on_incoming_parameter("VRCEmote", &OscValue::Int(246), t0 + Duration::from_millis(50)), CarryAction::None);
        assert_eq!(m.on_incoming_parameter("VRCEmote", &OscValue::Int(0), t0 + Duration::from_millis(200)), CarryAction::None);
        assert_eq!(m.last_pose_emote(), Some(246));

        // Switch to Avatar B (Nirvash v10) with keep_pose = true.
        let t1 = t0 + Duration::from_secs(1);
        m.on_avatar_switch("avtr_b", true, t1);
        assert!(m.is_active());

        // Late parameters: first empty parameter poll keeps waiting.
        assert_eq!(m.on_avatar_parameters(Some("avtr_b"), &BTreeSet::new(), &BTreeMap::new(), t1 + Duration::from_millis(500)), CarryAction::None);
        assert!(m.is_active());

        // Now Avatar B's parameters arrive!
        let t2 = t1 + Duration::from_secs(2);
        let action = m.on_avatar_parameters(Some("avtr_b"), &nirvash_v10_params(), &BTreeMap::new(), t2);
        let CarryAction::Apply(plan) = action else { panic!("expected Apply, got {action:?}") };
        assert_eq!(plan.expected_persistent.get("SittingAnim"), Some(&OscValue::Int(52)));

        // Within echo grace (<600ms), VRChat echoing default 0 does NOT trigger reapply yet.
        assert_eq!(m.on_incoming_parameter("SittingAnim", &OscValue::Int(0), t2 + Duration::from_millis(200)), CarryAction::None);

        // After echo grace (800ms), VRChat resets SittingAnim back to default 0 -> Reapply!
        let t3 = t2 + Duration::from_millis(800);
        let reapply = m.on_incoming_parameter("SittingAnim", &OscValue::Int(0), t3);
        assert!(matches!(reapply, CarryAction::Reapply(_)), "expected Reapply, got {reapply:?}");

        // Now after grace, the PERSON chooses a different pose (SittingAnim = 53) -> CancelledByUser immediately!
        let t4 = t3 + Duration::from_millis(900);
        let cancelled = m.on_incoming_parameter("SittingAnim", &OscValue::Int(53), t4);
        assert_eq!(cancelled, CarryAction::CancelledByUser);
        assert!(!m.is_active(), "must stop fighting the person");

        // Subsequent default reset does nothing because carry is done.
        assert_eq!(m.on_incoming_parameter("SittingAnim", &OscValue::Int(0), t4 + Duration::from_secs(1)), CarryAction::None);
    }

    #[test]
    fn rapid_switch_preserves_original_pose_until_final_avatar_loads() {
        let mut m = PoseCarryMachine::shipped();
        let t0 = Instant::now();
        m.on_avatar_parameters(Some("avtr_a"), &nirvash_v10_params(), &BTreeMap::from([("SittingAnim".into(), OscValue::Int(1))]), t0);
        // Switch A -> B -> C before B's parameters ever arrive.
        m.on_avatar_switch("avtr_b", true, t0 + Duration::from_secs(1));
        m.on_avatar_switch("avtr_c", true, t0 + Duration::from_secs(2));
        let action = m.on_avatar_parameters(Some("avtr_c"), &gogo_186_params(), &BTreeMap::new(), t0 + Duration::from_secs(3));
        let CarryAction::Apply(plan) = action else { panic!("expected Apply on C, got {action:?}") };
        // Lay on back (SittingAnim=1) -> GoGo Loco lie_back (emote 241).
        assert!(plan.messages.iter().any(|msg| msg.param == "VRCEmote" && msg.value == OscValue::Int(241)));
    }
}
