//! Poses as an avatar's parameters say them: through the same reader that keeps a pose across avatars, with what each add-on's menu sends.

use super::*;
use crate::locomotion::PoseCarryMachine;
use crate::senses::Senses;
use orbiters_core::osc::OscValue::{self, Bool, Float, Int};
use std::time::Instant;

/// An avatar whose parameters are said to N4N0 as VRChat says them.
struct Avatar {
    machine: PoseCarryMachine,
    senses: Senses,
    now: i64,
}

impl Avatar {
    fn new(poses: Vec<Pose>) -> Self {
        let mut senses = Senses::default();
        senses.want(poses.into_iter().map(|pose| Feel::Pose { pose }));
        Avatar { machine: PoseCarryMachine::shipped(), senses, now: 1_000_000 }
    }

    fn gogo(poses: Vec<Pose>) -> Self {
        let mut a = Self::new(poses);
        a.has(&[("Go/Float", Float(0.25)), ("Go/Stationary", Bool(false)), ("Go/StandIdle", Int(0)), ("Go/StandType", Int(0)), ("VRCEmote", Int(0)), ("Upright", Float(1.0)), ("VRMode", Int(1))]);
        a
    }

    fn has(&mut self, said: &[(&str, OscValue)]) {
        for (name, value) in said {
            self.says(name, value.clone());
        }
        self.passes(1_000);
    }

    fn stance(&self) -> Stance {
        if self.machine.current_system().is_none() { Stance::Unknown } else { self.machine.current_pose().map_or(Stance::Free, |p| Stance::of(&p)) }
    }

    fn says(&mut self, name: &str, value: OscValue) -> Vec<Felt> {
        let thousandths = match value { Bool(b) => i64::from(b) * ONE, Int(n) => i64::from(n) * ONE, Float(f) => (f * ONE as f32).round() as i64, _ => return Vec::new() };
        self.machine.on_incoming_parameter(name, &value, Instant::now());
        let mut felt = self.senses.said(self.now, name, thousandths);
        let stance = self.stance();
        felt.extend(self.senses.stance(self.now, stance));
        felt
    }

    /// The service looks again only when it was told to.
    fn passes(&mut self, ms: i64) -> usize {
        let (end, mut felt) = (self.now + ms, 0);
        loop {
            let (now_felt, next) = self.senses.poses_due(self.now);
            felt += now_felt.len();
            match next {
                Some(next) if self.now + next <= end => self.now += next,
                _ => break,
            }
        }
        self.now = end;
        felt
    }

    /// A button of GoGo Loco's menu: its number for a moment, then 0.
    fn presses(&mut self, slot: i32) -> usize {
        let mut felt = self.says("VRCEmote", Int(slot)).len();
        felt += self.passes(160);
        felt += self.says("VRCEmote", Int(0)).len();
        felt + self.passes(2_000)
    }

    fn held(&self, pose: &Pose) -> Option<bool> {
        self.senses.now(self.now, &Feel::Pose { pose: pose.clone() })
    }
}

fn one(pose: &str) -> Pose {
    Pose::One { pose: pose.into() }
}

#[test]
fn every_pose_of_every_add_on_s_menu_has_a_name_to_choose_and_every_name_is_a_pose() {
    let mut found = std::collections::BTreeSet::new();
    for id in ["gogoloco_1_8_6_beyond", "gogoloco_1_8_6", "gogoloco_1_8_3", "gogoloco_broke", "locofix_v7", "locofix_v6", "nirvash_laydown_v10"] {
        for p in &Catalog::shipped().system(id).unwrap().poses {
            let menu = !matches!(p.selector, PoseSelector::IdleSlot { .. } | PoseSelector::IntToggle { value: 0, .. }) && p.kind != PoseKind::Stand && !p.variant.ends_with("_default") && !p.custom_slot;
            if menu {
                let (_, does, _) = NAMED.iter().find(|(v, ..)| *v == alike(&p.variant)).unwrap_or_else(|| panic!("{id}: {} has no name", p.variant));
                assert!(does.is(kind(&p.variant, p.kind)), "{id}: {} is no {does:?}", p.id);
                found.insert(alike(&p.variant).to_string());
            }
        }
    }
    let missing: Vec<_> = NAMED.iter().filter(|(v, ..)| !found.contains(*v)).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn a_pose_of_gogo_loco_is_told_once_as_it_is_taken_and_again_after_it_was_left() {
    let (crossed, sits, lies) = (one("sit_crossed"), Pose::Any { does: Does::Sit }, Pose::Any { does: Does::Lie });
    let mut a = Avatar::gogo(vec![crossed.clone(), sits.clone(), lies.clone()]);
    assert_eq!((a.held(&crossed), a.held(&sits)), (Some(false), Some(false)));
    assert_eq!(a.presses(246), 2, "cross-legged, which is a way to sit");
    assert_eq!((a.held(&crossed), a.held(&sits), a.held(&lies)), (Some(true), Some(true), Some(false)));
    assert_eq!(a.presses(246), 0, "it is in it already");
    assert_eq!(a.presses(244), 0, "another way to sit");
    assert_eq!((a.held(&crossed), a.held(&sits)), (Some(false), Some(true)));
    assert_eq!(a.presses(255), 0, "the way out");
    assert_eq!(a.held(&sits), Some(false));
    assert_eq!(a.presses(246), 2);
    assert_eq!(a.presses(241), 1, "it lies down");
    // Walking, looking around and changing height are no pose.
    assert_eq!(a.says("Upright", Float(0.5)).len() + a.passes(2_000), 0);
}

#[test]
fn a_pose_is_told_by_an_avatar_whose_parameters_vrcfury_renamed() {
    let mut a = Avatar::new(vec![one("sit_crossed")]);
    a.has(&[("VF7_Go/Float", Float(0.25)), ("VF7_Go/Stationary", Bool(false)), ("VF7_Go/StandIdle", Int(0)), ("VF7_Go/StandType", Int(0)), ("VF7_Go/VRCEmote", Int(0)), ("Upright", Float(1.0))]);
    a.says("VF7_Go/VRCEmote", Int(246));
    a.passes(160);
    a.says("VF7_Go/VRCEmote", Int(0));
    assert_eq!(a.passes(2_000), 1);
}

#[test]
fn the_other_add_ons_poses_are_told_too() {
    let mut nirvash = Avatar::new(vec![one("lie_side"), Pose::Any { does: Does::Sit }]);
    nirvash.has(&[("SittingAnim", Int(0)), ("PlaySpace", Float(0.0)), ("PoseSpace", Bool(false)), ("Locomotion", Bool(true)), ("Upright", Float(1.0))]);
    nirvash.says("SittingAnim", Int(2));
    assert_eq!(nirvash.passes(1_000), 1);
    nirvash.says("SittingAnim", Int(52));
    assert_eq!(nirvash.passes(1_000), 1);
    let mut wetcat = Avatar::new(vec![one("sit_meditate")]);
    wetcat.has(&[("LocoFix/Stationary", Bool(false)), ("LocoFix/LocoFloat", Float(0.25)), ("LocoFix/VRCrouchPose", Int(3)), ("LocoFix/VRStandPose", Int(0)), ("VRMode", Int(1)), ("Upright", Float(1.0))]);
    assert_eq!(wetcat.held(&one("sit_meditate")), Some(false), "it is how this avatar crouches, and it stands");
    // A head that goes over the limit and back takes no pose.
    for up in [0.7, 0.74, 0.7, 0.75] {
        wetcat.says("Upright", Float(up));
        assert_eq!(wetcat.passes(200), 0);
    }
    wetcat.says("Upright", Float(0.5));
    assert_eq!(wetcat.passes(1_000), 1);
}

#[test]
fn an_avatar_that_comes_in_with_a_pose_does_not_take_it() {
    let sits = Pose::Any { does: Does::Sit };
    let mut a = Avatar::gogo(vec![sits.clone()]);
    a.senses.avatar_loads(a.now);
    assert_eq!(a.held(&sits), None);
    assert_eq!(a.presses(246), 0, "N4N0 put it back into it, or it was saved");
    assert_eq!(a.passes(5_000), 0);
    assert_eq!(a.held(&sits), Some(true));
    assert_eq!(a.presses(255), 0);
    assert_eq!(a.presses(246), 1);
    // With no add-on N4N0 knows, nothing is known.
    assert_eq!(Avatar::new(vec![sits.clone()]).held(&sits), None);
}

fn shows(a: &mut Avatar, said: &[(&str, OscValue, i64)]) -> Shown {
    let mut l = Learner::new(a.now, a.stance(), Vec::new());
    for (name, value, then) in said {
        let to = match value { Bool(b) => i64::from(*b) * ONE, Int(n) => i64::from(*n) * ONE, Float(f) => (f * ONE as f32).round() as i64, _ => 0 };
        l.said(a.now, name, to);
        a.says(name, value.clone());
        l.stance(a.now, a.stance());
        assert_eq!(l.done(a.now), None);
        a.now += then;
    }
    loop {
        a.now += 100;
        if let Some(done) = l.done(a.now) {
            return done;
        }
    }
}

#[test]
fn a_pose_shown_to_n4n0_is_known_again() {
    // A creator's own slot of GoGo Loco, among what else the avatar says meanwhile.
    let mut a = Avatar::gogo(Vec::new());
    let shown = shows(&mut a, &[("VelocityX", Float(0.2), 50), ("VRCEmote", Int(212), 160), ("Go/Pose", Bool(true), 30), ("VRCEmote", Int(0), 100), ("Go/Float", Float(0.18), 10), ("GestureLeft", Int(2), 10)]);
    let slot = Held::Slot { family: "gogoloco".into(), slot: 212 };
    assert_eq!(shown, Shown::Pose(slot.clone()));
    let mine = Pose::Learnt { name: "On the wall".into(), held: slot };
    let mut a = Avatar::gogo(vec![mine.clone()]);
    assert_eq!(a.presses(212), 1);
    assert_eq!((a.presses(213), a.held(&mine)), (0, Some(false)));

    // An avatar with poses of its own: two parameters hold this one, and another is a press.
    let mut b = Avatar::new(Vec::new());
    let shown = shows(&mut b, &[("Poses/Click", Bool(true), 100), ("Poses/Click", Bool(false), 100), ("VF3_Poses/Which", Int(4), 200), ("Poses/On", Bool(true), 0), ("Tail_Angle", Float(0.31), 0), ("Blend", Float(0.4), 10)]);
    let parts = |list: &[(&str, i64)]| Held::Parts { parts: list.iter().map(|(p, to)| Part { parameter: p.to_string(), to: *to }).collect() };
    assert_eq!(shown, Shown::Pose(parts(&[("Poses/On", 1_000), ("Poses/Which", 4_000)])));
    let Shown::Pose(held) = shown else { unreachable!() };
    let mine = Pose::Learnt { name: "Leaning".into(), held };
    let mut b = Avatar::new(vec![mine.clone()]);
    b.passes(1_000);
    assert_eq!(b.held(&mine), Some(false));
    b.says("Poses/On", Bool(true));
    assert_eq!(b.passes(1_000), 0, "it is another of them until it says which");
    b.says("VF12_Poses/Which", Int(4));
    assert_eq!(b.passes(1_000), 1, "the number VRCFury gives it is another at each upload");
    b.says("VF12_Poses/Which", Int(5));
    b.passes(1_000);
    assert_eq!(b.held(&mine), Some(false));

    // Nothing taken, and a pose GoGo Loco says no name of.
    let mut c = Avatar::gogo(Vec::new());
    assert_eq!(shows(&mut c, &[("Upright", Float(0.8), 10)]), Shown::Nothing);
    assert_eq!(shows(&mut c, &[("VRCEmote", Int(150), 160), ("Go/Pose", Bool(true), 10), ("VRCEmote", Int(0), 10)]), Shown::Nothing);
}

#[test]
fn a_radial_s_place_is_near_enough_and_a_number_is_exact() {
    assert!(near(500, 498) && near(1_000, 996) && !near(500, 540));
    assert!(near(3_000, 3_000) && !near(3_000, 4_000) && !near(0, 1_000));
}

#[test]
fn a_pose_flow_is_whole_only_with_a_pose() {
    assert!(Feel::Pose { pose: one("sit_crossed") }.problem().is_none());
    assert!(Feel::Pose { pose: one("") }.problem().is_some());
    assert!(Feel::Pose { pose: Pose::Learnt { name: " ".into(), held: Held::Slot { family: "gogoloco".into(), slot: 212 } } }.problem().is_some());
    assert!(Feel::Pose { pose: Pose::Learnt { name: "Mine".into(), held: Held::Parts { parts: Vec::new() } } }.problem().is_some());
    let kept = serde_json::to_string(&Feel::Pose { pose: Pose::Any { does: Does::Lie } }).unwrap();
    assert_eq!(kept, r#"{"feel":"pose","pose":{"by":"any","does":"lie"}}"#);
}
