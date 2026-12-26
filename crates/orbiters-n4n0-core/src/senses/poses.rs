//! The poses a flow can start by (batch 1239): those of a locomotion add-on's menu (GoGo Loco and the like), and those N4N0 was shown.
//!
//! Which parameter says which pose is `locomotion-systems.json` (each add-on's entry says what it was read from), read by [`crate::locomotion`]
//! as for a pose kept across avatars. GoGo Loco: https://github.com/Franada/goloco (its menus, 1.8.3: `VRCEmote` 227 to 253 pressed for a moment
//! and 0 again, 255 to leave), 1.8.6 from its package. It is published without a licence, so nothing of it is here: the numbers are facts, the
//! names below are ours, and there are no pictures of its poses.
//!
//! What cannot be told: a pose of the body in a headset, a pose of an avatar without parameters for it, which of a creator's own slots of GoGo
//! Loco is what (it can be shown to N4N0), GoGo Loco's slots 128 to 202 (its creators' own; a press is all it says of them), and a chair of the
//! world, which is no pose of a menu: VRChat's own parameter `Seated` says it.

use super::{Feel, Felt};
use crate::controls::is_system_parameter;
use crate::flows::{marked, plain_name, ONE};
use crate::locomotion::{Catalog, NeutralPose, PoseKind, PoseSelector};
use orbiters_i18n::{mark, tr};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

#[cfg(test)]
#[path = "poses_tests.rs"]
mod tests;

/// How long a pose must be held to be one: a headset at the height where crouching begins goes over it and back.
pub const STEADY_MS: i64 = 500;
/// An avatar that loads says all of its parameters, and what it says first is how it is.
pub const LOADS_MS: i64 = 3_000;
/// Learning a pose: nothing was taken for this long.
pub const SHOWN_MOST_MS: i64 = 30_000;
/// It is taken once nothing changed for this long.
const SHOWN_CALM_MS: i64 = 1_500;
/// As many parameters as hold one pose at most.
const PARTS_MOST: usize = 4;
/// VRChat sends a radial's place in 255 steps: as near as this (thousandths) is the same.
const NEAR: i64 = 20;

/// Any pose of a kind, whichever it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Does {
    Sit,
    Lie,
    Kneel,
    Crouch,
}

impl Does {
    pub const ALL: [Does; 4] = [Does::Sit, Does::Lie, Does::Kneel, Does::Crouch];

    fn is(self, kind: PoseKind) -> bool {
        match self {
            Does::Sit => kind == PoseKind::Sit,
            Does::Lie => matches!(kind, PoseKind::Lie | PoseKind::Prone),
            Does::Kneel => kind == PoseKind::Kneel,
            Does::Crouch => kind == PoseKind::Crouch,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum Pose {
    /// Any pose of its menu that does this.
    Any { does: Does },
    /// One of [`NAMED`], in whichever add-on the avatar has.
    One { pose: String },
    /// One N4N0 was shown ([`Learner`]), as the person named it.
    Learnt { name: String, held: Held },
}

/// How an avatar says a pose N4N0 was shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "held", rename_all = "snake_case")]
pub enum Held {
    /// A button of an add-on's menu: said for a moment as it is pressed, and in force until another or the add-on's own way out.
    Slot { family: String, slot: i32 },
    /// Parameters that keep these numbers while it is held.
    Parts { parts: Vec<Part> },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Part {
    pub parameter: String,
    /// Thousandths.
    pub to: i64,
}

/// The poses to choose from: as the add-ons' table calls each, and as a person reads it. One name can be several of an add-on's buttons
/// (GoGo Loco has four ways to sit sideways); one button alone is shown to N4N0 instead.
pub const NAMED: &[(&str, Does, &str)] = &[
    ("sit_chair", Does::Sit, mark("Sitting straight")),
    ("sit_crossed", Does::Sit, mark("Cross-legged")),
    ("sit_crossed_relax", Does::Sit, mark("Cross-legged, at ease")),
    ("sit_one_leg_cross", Does::Sit, mark("Sitting, one leg crossed")),
    ("sit_side", Does::Sit, mark("Sitting sideways")),
    ("sit_w", Does::Sit, mark("Sitting between the heels")),
    ("sit_legs_forward", Does::Sit, mark("Sitting, legs stretched out")),
    ("sit_legs_down", Does::Sit, mark("Sitting, legs down")),
    ("sit_lean_back", Does::Sit, mark("Sitting, leaning back")),
    ("sit_meditate", Does::Sit, mark("Meditating")),
    ("lie_back", Does::Lie, mark("Lying on the back")),
    ("lie_back_relax", Does::Lie, mark("Lying on the back, at ease")),
    ("lie_back_hip_lift", Does::Lie, mark("Lying on the back, hips up")),
    ("lie_side", Does::Lie, mark("Lying on the side")),
    ("lie_side_legs_forward", Does::Lie, mark("Lying on the side, legs forward")),
    ("lie_side_sleep", Does::Lie, mark("Asleep on the side")),
    ("prone_flat", Does::Lie, mark("Lying face down")),
    ("prone_propped", Does::Lie, mark("Lying face down, on the elbows")),
    ("prone_side", Does::Lie, mark("Lying half on the side")),
    ("prone_push_ups", Does::Lie, mark("Push-ups")),
    ("kneel_all4", Does::Kneel, mark("On all fours")),
    ("crouch_squat", Does::Crouch, mark("Squatting")),
    ("crouch_cute", Does::Crouch, mark("Crouching like a cat")),
];

/// The name of one of [`NAMED`], as a person reads it.
pub fn named(pose: &str) -> Option<&'static str> {
    NAMED.iter().find(|(id, ..)| *id == pose).map(|(.., name)| tr(name))
}

/// Those of [`NAMED`] that the menu of an add-on ([`crate::locomotion::SystemDef::id`]) has, in the same order; none: no add-on N4N0 knows.
pub fn offered(system: &str) -> Vec<&'static str> {
    let Some(system) = Catalog::shipped().system(system) else { return Vec::new() };
    let has = |id: &str| system.poses.iter().any(|p| !p.custom_slot && alike(&p.variant) == id);
    NAMED.iter().map(|(id, ..)| *id).filter(|id| has(id)).collect()
}

impl Pose {
    pub(super) fn problem(&self) -> Option<&'static str> {
        let whole = match self {
            Pose::Any { .. } => true,
            Pose::One { pose } => named(pose).is_some(),
            Pose::Learnt { name, held } => {
                !name.trim().is_empty() && match held {
                    Held::Slot { family, .. } => !family.is_empty(),
                    Held::Parts { parts } => !parts.is_empty() && parts.len() <= PARTS_MOST && parts.iter().all(|p| !p.parameter.is_empty()),
                }
            }
        };
        (!whole).then(|| tr("Choose a pose"))
    }

    pub fn name(&self) -> String {
        match self {
            Pose::Any { .. } => String::new(),
            Pose::One { pose } => marked(named(pose).unwrap_or("…")),
            Pose::Learnt { name, .. } => marked(if name.trim().is_empty() { "…" } else { name.trim() }),
        }
    }

    pub(super) fn says(&self) -> String {
        match self {
            Pose::Any { does: Does::Sit } => tr("When my avatar sits, by its menu").into(),
            Pose::Any { does: Does::Lie } => tr("When my avatar lies down, by its menu").into(),
            Pose::Any { does: Does::Kneel } => tr("When my avatar kneels, by its menu").into(),
            Pose::Any { does: Does::Crouch } => tr("When my avatar crouches, by its menu").into(),
            _ => tr!("When I take the pose “{pose}”", pose = self.name()),
        }
    }

    pub(super) fn checks(&self) -> String {
        match self {
            Pose::Any { does: Does::Sit } => tr("my avatar sits, by its menu").into(),
            Pose::Any { does: Does::Lie } => tr("my avatar lies down, by its menu").into(),
            Pose::Any { does: Does::Kneel } => tr("my avatar kneels, by its menu").into(),
            Pose::Any { does: Does::Crouch } => tr("my avatar crouches, by its menu").into(),
            _ => tr!("I am in the pose “{pose}”", pose = self.name()),
        }
    }

    pub(super) fn checks_not(&self) -> String {
        match self {
            Pose::Any { does: Does::Sit } => tr("my avatar does not sit, by its menu").into(),
            Pose::Any { does: Does::Lie } => tr("my avatar does not lie down, by its menu").into(),
            Pose::Any { does: Does::Kneel } => tr("my avatar does not kneel, by its menu").into(),
            Pose::Any { does: Does::Crouch } => tr("my avatar does not crouch, by its menu").into(),
            _ => tr!("I am not in the pose “{pose}”", pose = self.name()),
        }
    }

    /// The parameters that say it, but for those of the add-ons.
    fn parts(&self) -> &[Part] {
        match self {
            Pose::Learnt { held: Held::Parts { parts }, .. } => parts,
            _ => &[],
        }
    }
}

/// The pose of its menu an avatar is in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Stance {
    /// Not known: no add-on N4N0 knows, or an avatar comes in.
    #[default]
    Unknown,
    /// In none of them.
    Free,
    In(Taken),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Taken {
    pub kind: PoseKind,
    pub variant: String,
    pub family: String,
    /// The button of an add-on whose poses are pressed.
    pub slot: Option<i32>,
    /// A creator's own: what it looks like is not known.
    pub own: bool,
}

impl Stance {
    /// `pose` as the add-on's table has it. Standing, and crouching or lying as VRChat has every avatar do, are none.
    pub fn of(pose: &NeutralPose) -> Self {
        let Some(from) = pose.exact.as_ref().filter(|_| !pose.flying) else { return Stance::Free };
        let Some(system) = Catalog::shipped().system(&from.system_id) else { return Stance::Free };
        let Some(def) = from.pose_id.as_ref().and_then(|id| system.poses.iter().find(|p| p.id == *id)) else { return Stance::Free };
        let slot = match def.selector {
            PoseSelector::Emote { value, .. } => Some(value),
            PoseSelector::IntToggle { value: 0, .. } | PoseSelector::IdleSlot { .. } => return Stance::Free,
            // WetCat's are chosen for each height and come with it.
            _ if pose.kind == PoseKind::Stand || pose.variant.ends_with("_default") => return Stance::Free,
            _ => None,
        };
        Stance::In(Taken { kind: kind(&pose.variant, pose.kind), variant: pose.variant.clone(), family: from.family.clone(), slot, own: def.custom_slot })
    }
}

/// VRChat's parameters that say whether a pose is held, of all those N4N0 hears.
pub fn bears(name: &str) -> bool {
    matches!(name, "Upright" | "Seated" | "InStation" | "VRMode") || crate::locomotion::is_pose_parameter(name) // i18n: not shown (parameters' names)
}

#[derive(Clone, Debug)]
struct Hold {
    pose: Pose,
    /// As it is said now, and since when; none: not known.
    is: Option<bool>,
    since: i64,
    /// As it was last taken to be.
    was: Option<bool>,
}

/// The poses the flows want, and which are held.
#[derive(Debug, Default)]
pub(super) struct Poses {
    holds: Vec<Hold>,
    stance: Stance,
    /// The parameters of the poses that were shown to N4N0, as the avatar last said them.
    said: HashMap<String, Option<i64>>,
    loads: i64,
}

impl Poses {
    pub(super) fn want<'a>(&mut self, poses: impl Iterator<Item = &'a Pose>) {
        let mut was = std::mem::take(&mut self.holds);
        let mut said = std::mem::take(&mut self.said);
        for pose in poses {
            let kept = was.iter().position(|h| h.pose == *pose).map(|i| was.swap_remove(i));
            self.holds.push(kept.unwrap_or(Hold { pose: pose.clone(), is: None, since: i64::MIN / 2, was: None }));
            for p in pose.parts() {
                let known = said.remove(&p.parameter).flatten().or(self.said.get(&p.parameter).copied().flatten());
                self.said.insert(p.parameter.clone(), known);
            }
        }
        if self.holds.is_empty() {
            self.stance = Stance::Unknown;
        }
    }

    pub(super) fn wanted(&self) -> bool {
        !self.holds.is_empty()
    }

    /// Whether one that N4N0 was shown is said by `name`.
    pub(super) fn listens_to(&self, name: &str) -> bool {
        self.said.contains_key(name)
    }

    /// An avatar comes in: what it says for a moment is how it is, and N4N0 may put it back into the pose of the last.
    pub(super) fn loads(&mut self, now: i64) {
        self.loads = now + LOADS_MS;
        self.stance = Stance::Unknown;
        self.said.values_mut().for_each(|v| *v = None);
        self.holds.iter_mut().for_each(|h| (h.is, h.was, h.since) = (None, None, now));
    }

    pub(super) fn stance(&mut self, now: i64, stance: Stance) -> Vec<Felt> {
        self.stance = stance;
        self.look(now)
    }

    pub(super) fn said(&mut self, now: i64, name: &str, to: i64) -> Vec<Felt> {
        match self.said.get_mut(name) {
            Some(kept) => *kept = Some(to),
            None => return Vec::new(),
        }
        self.look(now)
    }

    /// What is said of `pose` now. A parameter an avatar never said is at rest: VRChat says one as it changes.
    fn is(&self, pose: &Pose) -> Option<bool> {
        if let Pose::Learnt { held: Held::Parts { parts }, .. } = pose {
            return Some(parts.iter().all(|p| self.said.get(&p.parameter).copied().flatten().is_some_and(|v| near(v, p.to))));
        }
        let taken = match &self.stance {
            Stance::Unknown => return None,
            Stance::Free => return Some(false),
            Stance::In(taken) => taken,
        };
        Some(match pose {
            Pose::Any { does } => !taken.own && does.is(taken.kind),
            Pose::One { pose } => !taken.own && alike(&taken.variant) == pose,
            Pose::Learnt { held: Held::Slot { family, slot }, .. } => taken.family == *family && taken.slot == Some(*slot),
            Pose::Learnt { .. } => false,
        })
    }

    /// The poses that were held long enough by now.
    pub(super) fn look(&mut self, now: i64) -> Vec<Felt> {
        let mut felt = Vec::new();
        for i in 0..self.holds.len() {
            let is = self.is(&self.holds[i].pose);
            let h = &mut self.holds[i];
            if is != h.is {
                (h.is, h.since) = (is, now);
            }
            if now < self.loads {
                h.was = is;
            } else if h.was != h.is && now - h.since >= STEADY_MS {
                if h.is == Some(true) && h.was == Some(false) {
                    felt.push(Felt { feel: Feel::Pose { pose: h.pose.clone() }, value: None });
                }
                h.was = h.is;
            }
        }
        felt
    }

    /// When to look again (ms from now); none: only when something is said.
    pub(super) fn next(&self, now: i64) -> Option<i64> {
        self.holds.iter().filter(|h| h.was != h.is).map(|h| (h.since + STEADY_MS).max(self.loads) - now).min().map(|ms| ms.max(1))
    }

    pub(super) fn now(&self, pose: &Pose) -> Option<bool> {
        self.holds.iter().find(|h| h.pose == *pose)?.was
    }
}

/// GoGo Loco 1.8.3 has push-ups where later ones go on all fours, and the table gives them its kind.
fn kind(variant: &str, kind: PoseKind) -> PoseKind {
    if variant == "prone_push_ups" { PoseKind::Prone } else { kind }
}

/// The table has one add-on's own word for lying on the back.
fn alike(variant: &str) -> &str {
    if variant == "lie_back_gireison" { "lie_back" } else { variant }
}

fn near(a: i64, b: i64) -> bool {
    // Whole numbers and switches are exact; so are a radial's ends.
    if a % ONE == 0 && b % ONE == 0 { a == b } else { (a - b).abs() <= NEAR }
}

/// What came of showing N4N0 a pose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    Pose(Held),
    /// No pose was taken, or the avatar says nothing of it.
    Nothing,
}

/// "Learn this pose": the person takes it, and what the avatar said meanwhile and holds on to is the pose.
#[derive(Debug)]
pub struct Learner {
    began: i64,
    stance: Stance,
    /// What the avatar had said before.
    before: HashMap<String, i64>,
    /// The parameters that changed: what each is now, and how often it changed.
    changed: BTreeMap<String, (i64, u32)>,
    last: Option<i64>,
}

impl Learner {
    /// `stance`: the pose the avatar is in already; `before`: its parameters as it last said them (thousandths).
    pub fn new(now: i64, stance: Stance, before: impl IntoIterator<Item = (String, i64)>) -> Self {
        let before = before.into_iter().map(|(name, to)| (plain_name(&name).to_string(), to)).collect();
        Self { began: now, stance, before, changed: BTreeMap::new(), last: None }
    }

    /// The avatar said `name` is `to` (thousandths).
    pub fn said(&mut self, now: i64, name: &str, to: i64) {
        let name = plain_name(name);
        // What VRChat, face tracking and touch say all the time is no pose, nor is what GoGo Loco says of any of its poses.
        let of_all = ["Go/Pose", "Go/Float", "Go/Height", "Go/Stationary", "Go/Locomotion"]; // i18n: not shown (parameters' names)
        if is_system_parameter(name) || of_all.iter().any(|p| name.starts_with(p)) {
            return;
        }
        let is = self.changed.entry(name.to_string()).or_insert((to, 0));
        *is = (to, is.1 + 1);
        self.last = Some(now);
    }

    /// The pose the avatar's add-on is in now.
    pub fn stance(&mut self, now: i64, stance: Stance) {
        if self.stance != stance {
            if matches!(&stance, Stance::In(t) if t.slot.is_some()) {
                self.last = Some(now);
            }
            self.stance = stance;
        }
    }

    /// What came of it, once it did.
    pub fn done(&self, now: i64) -> Option<Shown> {
        if self.last.is_some_and(|last| now - last >= SHOWN_CALM_MS) {
            if let Some(held) = self.held() {
                return Some(Shown::Pose(held));
            }
        }
        (now - self.began >= SHOWN_MOST_MS).then_some(Shown::Nothing)
    }

    fn held(&self) -> Option<Held> {
        if let Stance::In(Taken { slot: Some(slot), family, .. }) = &self.stance {
            // Its button says it whole, whatever else the avatar set off with it.
            if self.changed.keys().any(|n| n.ends_with("VRCEmote") || n.ends_with("SittingAnim")) {
                return Some(Held::Slot { family: family.clone(), slot: *slot });
            }
        }
        // One that went back to what it was, or to rest, was a press; one that keeps changing says something else.
        let kept = |f: fn(i64) -> bool| -> Vec<Part> {
            let steady = self.changed.iter().filter(|(name, (to, times))| f(*to) && *times <= 3 && *to != 0 && self.before.get(*name) != Some(to));
            steady.take(PARTS_MOST).map(|(n, (to, _))| Part { parameter: n.clone(), to: *to }).collect()
        };
        let whole = kept(|to| to % ONE == 0);
        let parts = if whole.is_empty() { kept(|to| to % ONE != 0) } else { whole };
        (!parts.is_empty()).then_some(Held::Parts { parts })
    }
}
