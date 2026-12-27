//! What the flows can feel, from what is measured to what is told. No echo leaves a test and no VRChat runs: both are made up here.

use super::*;
use orbiters_core::settings::Settings;
use std::sync::atomic::AtomicU32;
use std::sync::Arc;

fn ctl() -> Shared {
    let ctl = Controller::new(Settings::default());
    ctl.start_senses();
    ctl
}

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn plays(ctl: &Shared, on: bool) {
    ctl.update(|s| (s.vrchat.running, s.vrchat.world.in_world, s.vrchat.world.arrived) = (on, on, on));
}

fn told(ctl: &Shared) -> Vec<Felt> {
    ctl.senses.locked().told.clone()
}

#[test]
fn frames_are_asked_for_while_a_flow_wants_them_and_a_freeze_is_told() {
    let ctl = ctl();
    plays(&ctl, true);
    assert_eq!(ctl.view().senses, Default::default());
    ctl.senses_want(vec![Feel::LAG]);
    until("the frames are asked for", || ctl.view().senses.frames);
    assert!(crate::panels_wanted::wanted_on_desktop(&{
        let mut s = (*ctl.view()).clone();
        s.settings = { let mut set = Settings::default(); set.orbit.camera_tiles = false; set.translate.enabled = false; set.into() };
        s
    }) || !(orbiters_core::here::HERE.desktop_panels && crate::senses_view::FRAMES_HERE), "the process that counts them runs, whatever the other settings say");
    // The world had just begun when the flow came on.
    ctl.senses.locked().senses.want([]);
    ctl.senses.locked().senses = Senses::default();
    ctl.senses.locked().senses.want([Feel::LAG]);
    ctl.pace(Some(Second { span_ms: 1_400, frames: 3, longest_ms: 1_300 }));
    assert!(told(&ctl).is_empty(), "it may be the way out of a world");
    until("told", || {
        ctl.pace(Some(Second { span_ms: 1_000, frames: 20, longest_ms: 50 }));
        !told(&ctl).is_empty()
    });
    assert_eq!(told(&ctl), [Felt { feel: Feel::LAG, value: Some(1_300) }]);
    ctl.senses_want(Vec::new());
    until("nothing is asked for any more", || ctl.view().senses == Default::default());
}

#[test]
fn echoes_are_sent_only_while_a_flow_wants_them_and_vrchat_runs() {
    let ctl = ctl();
    let sent = Arc::new(AtomicU32::new(0));
    let count = sent.clone();
    ctl.senses.locked().echo = Some(Arc::new(move || {
        // Three answers, then silence.
        (count.fetch_add(1, Ordering::Relaxed) < 3).then_some(30)
    }));
    let silent = Feel::Stall { seconds: 3 };
    ctl.senses_want(vec![silent.clone()]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((sent.load(Ordering::Relaxed), ctl.senses.locked().echoing), (0, false), "VRChat is closed");
    plays(&ctl, true);
    until("the silence is told", || !told(&ctl).is_empty());
    assert_eq!(told(&ctl)[0].feel, silent);
    assert_eq!(ctl.senses_now(&silent), Some(true));
    plays(&ctl, false);
    until("the thread ends with VRChat", || !ctl.senses.locked().echoing);
    let after = sent.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(1_200));
    assert_eq!((sent.load(Ordering::Relaxed), ctl.senses_now(&silent)), (after, None));
}

#[test]
fn a_lost_connection_is_told_once_and_an_old_one_never() {
    let ctl = ctl();
    let now = super::super::flows::now_s() as u64;
    ctl.senses_want(vec![Feel::Dropped]);
    ctl.update(|s| s.vrchat.world.dropped_at = Some(now - 3_600));
    until("the old one is known", || ctl.senses.locked().dropped.is_some());
    assert!(told(&ctl).is_empty());
    ctl.update(|s| s.vrchat.world.dropped_at = Some(now));
    until("the new one is told", || !told(&ctl).is_empty());
    ctl.update(|s| s.vrchat.world.in_world = true);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(told(&ctl).len(), 1);
}

#[test]
fn the_page_sees_what_is_measured_while_it_looks() {
    let ctl = ctl();
    ctl.senses.locked().echo = Some(Arc::new(|| Some(24)));
    plays(&ctl, true);
    ctl.senses_look();
    until("the ping shows", || ctl.view().senses.now.is_some_and(|n| n.ping == Some(24)));
    assert!(ctl.view().senses.frames);
    ctl.senses_look();
    ctl.pace(None);
    until("a count Windows refuses is said", || ctl.view().senses.now.is_some_and(|n| n.says().is_some()));
    ctl.pace(Some(Second { span_ms: 1_000, frames: 20, longest_ms: 50 }));
    until("and no longer once it counts", || ctl.view().senses.now.is_some_and(|n| n.says().is_none()));
    until("it stops by itself", || ctl.view().senses == Default::default() && !ctl.senses.locked().echoing);
}

/// VRChat says a parameter: N4N0 hears it first, as from its receiving thread.
fn says(ctl: &Shared, name: &str, value: OscValue) {
    ctl.osc_values.locked().latest.record(format!("{}{name}", super::super::PARAMETERS_PREFIX), vec![value.clone()], orbiters_core::clock::now_ns());
    ctl.n4n0.on_parameter(name, &value);
    ctl.senses_parameter(name, &value);
}

fn gogo_loco(ctl: &Shared) {
    for (name, value) in [("Go/Float", OscValue::Float(0.25)), ("Go/Stationary", OscValue::Bool(false)), ("Go/StandIdle", OscValue::Int(0)), ("Go/StandType", OscValue::Int(0)), ("VRCEmote", OscValue::Int(0)), ("Upright", OscValue::Float(1.0))] {
        says(ctl, name, value);
    }
}

fn presses(ctl: &Shared, slot: i32) {
    says(ctl, "VRCEmote", OscValue::Int(slot));
    says(ctl, "VRCEmote", OscValue::Int(0));
}

#[test]
fn a_pose_the_avatar_takes_is_told_and_nothing_is_heard_without_a_flow_that_wants_one() {
    use orbiters_n4n0_core::senses::poses::{Does, Pose};
    let ctl = ctl();
    plays(&ctl, true);
    gogo_loco(&ctl);
    assert!(!ctl.senses_hear.load(Ordering::Relaxed));
    let sits = Feel::Pose { pose: Pose::Any { does: Does::Sit } };
    ctl.senses_want(vec![sits.clone()]);
    until("it stands", || ctl.senses_now(&sits) == Some(false));
    presses(&ctl, 246);
    until("it is told, though nothing more is said", || !told(&ctl).is_empty());
    assert_eq!((told(&ctl), ctl.senses_now(&sits)), (vec![Felt { feel: sits.clone(), value: None }], Some(true)));
    ctl.senses_want(Vec::new());
    assert!(!ctl.senses_hear.load(Ordering::Relaxed));
    // One more flow comes on while the avatar is in the pose: it did not take it.
    ctl.senses_want(vec![sits.clone()]);
    until("known", || ctl.senses_now(&sits) == Some(true));
    assert_eq!(told(&ctl).len(), 1);
}

#[test]
fn a_pose_is_learnt_from_what_the_avatar_says() {
    use crate::senses_view::{Ask, Learn};
    use orbiters_n4n0_core::senses::poses::{Held, Part};
    let ctl = ctl();
    plays(&ctl, true);
    says(&ctl, "Lean", OscValue::Int(1));
    ctl.senses_ask(Ask::Learn { on: true });
    until("it waits", || ctl.view().senses.learn == Some(Learn::Waiting));
    says(&ctl, "VelocityX", OscValue::Float(0.4));
    says(&ctl, "Lean", OscValue::Int(3));
    until("learnt", || ctl.view().senses.learn != Some(Learn::Waiting));
    assert_eq!(ctl.view().senses.learn, Some(Learn::Pose { held: Held::Parts { parts: vec![Part { parameter: "Lean".into(), to: 3_000 }] } }));
    ctl.senses_ask(Ask::Learn { on: false });
    until("over", || ctl.view().senses == Default::default());
    assert!(!ctl.senses_hear.load(Ordering::Relaxed));
}

/// What a flow by a pose costs for each of the avatar's parameters (the receiving thread's time).
#[test]
fn hearing_poses_costs_little() {
    use orbiters_n4n0_core::senses::poses::{Does, Pose};
    let ctl = ctl();
    plays(&ctl, true);
    gogo_loco(&ctl);
    let each = |what: &str, name: &str| {
        let began = Instant::now();
        for i in 0..2_000 {
            ctl.senses_parameter(name, &OscValue::Float(0.9 + (i % 2) as f32 * 0.01));
        }
        let us = began.elapsed().as_secs_f64() * 1e6 / 2_000.0;
        eprintln!("a parameter heard, {what}: {us:.2} us"); // i18n: not shown (a test's measurement)
        us
    };
    let off = each("no flow", "Upright");
    ctl.senses_want(vec![Feel::Pose { pose: Pose::Any { does: Does::Sit } }]);
    let other = each("a flow, another parameter", "Tail/Wag");
    let height = each("a flow, the height", "Upright");
    assert!(off < 5.0 && other < 60.0 && height < 600.0, "{off} {other} {height}");
}

#[test]
fn a_phrase_is_told_while_vrchat_runs_and_what_was_said_just_before_a_mute_too() {
    let ctl = ctl();
    let said = |list: &[&str]| list.iter().map(|p| p.to_string()).collect::<Vec<_>>();
    let lights = Feel::Said { phrases: said(&["lights off", "turn off the light"]), while_muted: false, without_vrchat: false };
    ctl.senses_want(vec![lights.clone()]);
    ctl.senses_heard(&said(&["lights off"]));
    assert!(told(&ctl).is_empty(), "VRChat is closed");
    plays(&ctl, true);
    until("it runs", || ctl.senses.locked().running);
    ctl.senses_heard(&said(&["lights off", "turn off the light"]));
    assert_eq!(told(&ctl), [Felt { feel: lights.clone(), value: None }], "said two ways in one breath, once");
    says(&ctl, "MuteSelf", OscValue::Bool(true));
    until("the page knows", || ctl.view().senses.muted);
    ctl.senses_heard(&said(&["lights off"]));
    assert_eq!(told(&ctl).len(), 2, "it was said before the mute");
    ctl.senses.locked().unmuted = Instant::now().checked_sub(STILL_HEARD * 2);
    ctl.senses_heard(&said(&["lights off"]));
    assert_eq!(told(&ctl).len(), 2);
    says(&ctl, "MuteSelf", OscValue::Bool(false));
    ctl.senses_heard(&said(&["lights off"]));
    assert_eq!(told(&ctl).len(), 3);
}

/// From a flow turned on to its run, and back to nothing measured and nothing heard once it is off or its time is over.
#[test]
fn a_flow_that_is_on_is_felt_for_and_one_turned_off_lets_go() {
    use crate::controller::flows::tests::{kit, tell};
    use orbiters_n4n0_core::flows::{Check, Flow, More, Start, Went};
    let k = kit(0x9301, vec![]);
    k.in_a_room();
    let wanted = || k.ctl.senses.locked().wanted.clone();
    let hears = Feel::Said { phrases: vec!["lights off".into()], while_muted: false, without_vrchat: false };
    let id = k.on(Flow::new(Start::of_feel(hears.clone()), vec![tell()]));
    let slow = k.on(Flow { only_if: vec![Check::More(More::of_feel(Feel::SILENT, true).unwrap())], ..Flow::new(Start::of_feel(Feel::SLOW), vec![tell()]) });
    k.turn();
    assert_eq!(wanted(), [hears.clone(), Feel::SLOW, Feel::SILENT]);

    k.ctl.senses.locked().running = true;
    k.ctl.senses_heard(&["lights off".to_string()]);
    k.turn();
    assert_eq!((k.went(), k.flow(id).ran), (vec![Went::Done], 1));
    assert_eq!(k.band().expect("told in the headset").text, "N4N0 heard you say it");
    // The other checks whether the connection answers, which it never did: that is not known, and nothing is done.
    k.ctl.felt(vec![Felt { feel: Feel::SLOW, value: Some(200) }]);
    k.turn();
    assert_eq!(k.flow(slow).ran, 0);

    k.ctl.flows_switch(id, false).unwrap();
    k.turn();
    assert_eq!(wanted(), [Feel::SLOW, Feel::SILENT], "no flow listens: the microphone is closed");
    // One whose time is over lets go by itself: the task wakes for that alone.
    let until = super::super::flows::now_s() + 2;
    k.on(Flow { until: Some(until), ..k.flow(slow) });
    assert!(k.turn().is_some_and(|d| d <= Duration::from_secs(3)));
    std::thread::sleep(Duration::from_millis(2_300));
    k.turn();
    assert_eq!(wanted(), []);
}
