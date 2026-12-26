//! What a person sees and presses of what a flow feels: the pose they show, and their microphone, named before it is opened.

use super::super::tests::{flow, signed_in};
use super::super::window_tests::Window;
use super::*;
use crate::senses_view::Now;
use egui::{vec2, Rect};
use orbiters_n4n0_core::flows::Step;
use orbiters_n4n0_core::senses::poses::{Held, Part};

fn lights() -> Feel {
    Feel::Said { phrases: vec!["lights off".into()], while_muted: false, without_vrchat: false }
}

fn made(feel: Feel, on: bool) -> Flow {
    Flow { on, ..Flow::new(Start::of_feel(feel), vec![Step::Tell { text: String::new() }]) }
}

/// A computer that hears, with VRChat running.
fn hears() -> Snapshot {
    let mut s = Snapshot::new(orbiters_core::settings::Settings::default());
    (s.vrchat.running, s.n4n0.voice.installed) = (true, true);
    s
}

#[test]
fn the_microphone_is_named_before_a_flow_opens_it_and_while_it_is_open() {
    if !orbiters_core::here::HERE.sound {
        return;
    }
    let line = |s: &Snapshot, f: &Flow| of_row(s, f).map(|l| (l.says, l.alone));
    let mut s = hears();
    s.mics = vec![orbiters_core::protocol::AudioDeviceInfo { id: "{1}".into(), name: "Desk mic".into(), ..Default::default() }].into();
    let off = made(lights(), false);
    assert_eq!(line(&s, &off), Some(("Turning it on opens your microphone (the one VRChat uses)".into(), false)));
    s.settings = {
        let mut set = (*s.settings).clone();
        set.n4n0.mic_device = "{1}".into();
        set.into()
    };
    assert_eq!(line(&s, &off), Some(("Turning it on opens your microphone (Desk mic)".into(), false)));
    assert!(opens_says(&s, &lights()).starts_with("While it is on and VRChat runs, N4N0 listens to your microphone (Desk mic)."));
    let on = made(lights(), true);
    (s.n4n0.voice.phrases, s.n4n0.voice.recognizer_loaded, s.n4n0.voice.mic) = (true, true, Some("Headset mic".into()));
    assert_eq!(line(&s, &on), Some(("N4N0 listens to your microphone (Headset mic)".into(), false)), "the one that is open, whatever was chosen");
    // Without its models it hears nothing: that is all there is to say of it.
    s.n4n0.voice.installed = false;
    assert!(line(&s, &on).is_some_and(|(says, alone)| alone && says.contains("490 MB")));
}

#[test]
fn a_flow_by_frames_that_cannot_be_counted_says_so() {
    let mut s = hears();
    let low = made(Feel::LOW, true);
    assert!(of_row(&s, &low).is_none());
    s.senses.now = Some(Now { uncounted: true, ..Default::default() });
    assert!(of_row(&s, &low).is_some_and(|l| l.alone));
    // One that only checks them may still start.
    let checks = Flow { start: Start::Press, only_if: vec![flows::Check::More(More::of_feel(Feel::LOW, false).unwrap())], ..low.clone() };
    assert!(of_row(&s, &checks).is_some_and(|l| !l.alone));
    assert!(of_row(&s, &Flow { on: false, ..low }).is_none() && of_row(&s, &made(Feel::SLOW, true)).is_none());
}

/// When it listens where nobody would expect it is said before it is on, and of a flow looked over; and only then.
#[test]
fn a_flow_that_hears_more_than_expected_says_so() {
    if !orbiters_core::here::HERE.sound {
        return;
    }
    let s = hears();
    let mut all = std::collections::BTreeSet::new();
    for (while_muted, without_vrchat) in [(false, false), (true, false), (false, true), (true, true)] {
        let feel = Feel::Said { phrases: vec!["lights off".into()], while_muted, without_vrchat };
        let flow = made(feel.clone(), false);
        for says in [opens_says(&s, &feel), of_row(&s, &flow).unwrap().says, look::listens_says(&flow).unwrap().to_string()] {
            assert_eq!(says.contains("muted in VRChat"), while_muted, "{says}");
            assert_eq!(says.contains("closed"), without_vrchat, "{says}");
            assert!(all.insert(says));
        }
    }
    assert!(look::listens_says(&made(Feel::LOW, false)).is_none());
}

fn open(snap: Snapshot, feel: Feel, me: &str) -> Window {
    let mut w = Window::new(snap);
    let f = Flow { start: Start::of_feel(feel), on: false, ..flow(2, me) };
    w.state.stage(Rect::from_center_size(egui::pos2(640.0, 300.0), vec2(600.0, 72.0)), Some(f)).stage(None, false);
    w.settle();
    w.said();
    w
}

/// "One I show N4N0": what the avatar is seen to hold becomes the pose, and what was seen for another block before never does.
#[test]
fn a_pose_that_is_shown_becomes_the_block_s() {
    let (mut snap, me) = signed_in();
    let held = |n: i64| Held::Parts { parts: vec![Part { parameter: "Lean".into(), to: n * 1_000 }] };
    snap.vrchat.running = true;
    snap.senses.learn = Some(Learn::Pose { held: held(9) });
    let mut w = open(snap, any(Does::Sit), &me);
    let start = |w: &mut Window| w.state.editor().unwrap().flow.start.clone();
    w.click(w.at("One I show N4N0").center());
    assert!(w.said().iter().any(|s| s == "Learn { on: true }"));
    assert_eq!(start(&mut w), Start::of_feel(any(Does::Sit)), "that was shown to another block");
    w.snap.senses.learn = Some(Learn::Waiting);
    w.settle();
    w.snap.senses.learn = Some(Learn::Nothing);
    w.settle();
    w.click(w.at("Show it again").center());
    w.snap.senses.learn = Some(Learn::Waiting);
    w.settle();
    w.snap.senses.learn = Some(Learn::Pose { held: held(3) });
    w.settle();
    assert_eq!(start(&mut w), Start::Pose { pose: Pose::Learnt { name: "My pose".into(), held: held(3) } });
    assert_eq!(w.said().iter().filter(|s| *s == "Learn { on: false }").count(), 1);
    // One of the menu's again.
    w.click(w.at("Kneels").center());
    assert_eq!(start(&mut w), Start::of_feel(any(Does::Kneel)));
}

/// What the avatar's menu has is offered, and nothing it has not; without one known, every pose there is.
#[test]
fn only_the_poses_of_the_avatar_worn_are_offered() {
    let (mut snap, me) = signed_in();
    let drawn = |w: &Window, id: &str| widgets::control(&w.ctx, poses::NAMED.iter().find(|n| n.0 == id).unwrap().2).is_some();
    let w = open(snap.clone(), any(Does::Lie), &me);
    assert!(NAMED.iter().filter(|(_, d, _)| *d == Does::Lie).all(|(id, ..)| drawn(&w, id)));
    let systems = orbiters_n4n0_core::locomotion::Catalog::shipped().systems.iter();
    let (system, has) = systems.map(|s| (s, poses::offered(&s.id))).find(|(_, has)| has.contains(&"lie_back") && !has.contains(&"prone_push_ups")).expect("an add-on without push-ups");
    snap.n4n0.states.locomotion = Some(orbiters_n4n0::status::LocomotionView { system_id: system.id.clone(), system_name: system.name.clone(), ..Default::default() });
    let w = open(snap, any(Does::Lie), &me);
    for (id, does, _) in NAMED {
        assert_eq!(drawn(&w, id), *does == Does::Lie && has.contains(id), "{id}");
    }
}

/// One that opens the microphone is never on by being finished: it takes "Turn on", beside which the microphone is named.
#[test]
fn a_flow_that_listens_waits_for_a_press() {
    if !orbiters_core::here::HERE.sound {
        return;
    }
    let (snap, me) = signed_in();
    let mut w = Window::new(snap);
    w.state.stage(Rect::from_center_size(egui::pos2(640.0, 300.0), vec2(600.0, 72.0)), Some(Flow { id: 0, on: false, start: Start::of_feel(lights()), ..flow(2, &me) }));
    w.settle();
    assert!(w.said().iter().all(|s| !s.starts_with("SaveFlow")));
    w.click(w.at("Turn on").center());
    assert!(w.said().iter().any(|s| s.starts_with("SaveFlow") && s.contains("on: true") && s.contains("lights off")));
}
