use super::*;
use orbiters_character::format::{HumanBone, Shape, ShapeAt};
use orbiters_character::made_up::{character, Build};
use orbiters_character::speech::AA;

/// Somebody made up with these shapes, the last of them its visemes' "aa".
fn with(names: &[&str]) -> Character {
    let mut c = character(Build::HUMAN);
    c.meshes.truncate(1);
    c.meshes[0].shapes =
        names.iter().chain(&["said"]).map(|n| Shape { name: (*n).into(), offsets: vec![(0, Default::default(), Default::default())], weight: 0.0 }).collect();
    c.eyelids = [None; 3];
    c.visemes = vec![None; 15];
    c.visemes[AA] = Some((0, names.len()));
    c.humanoid.retain(|b| b.0 != HumanBone::Jaw);
    c
}
fn of(f: &FaceTold, s: ShapeAt) -> f32 {
    f.shaped.iter().filter(|x| x.0 == s).map(|x| x.1).sum()
}
fn own(c: &Character) -> Own {
    let mut o = Own::new(Arc::new(Shared::default()), vec![(FaceFrom::VirtualDesktop, Sight::named("orbiters-test-nobody"))]);
    o.wears(Shapes::of(c));
    o
}
fn aa() -> [f32; VISEMES] {
    std::array::from_fn(|i| if i == AA { 1.0 } else { 0.0 })
}

#[test]
fn a_mouth_that_is_seen_says_nothing_on_top_and_what_is_heard_comes_back() {
    let mut o = own(&with(&["jawOpen", "eyeBlinkLeft", "eyeBlinkRight"]));
    let mut f = FaceTold::default();
    let mut seen = Seen { mouth: true, lids: true, closed: [1.0, 0.0], gaze: Some([Vec2::new(9.0, -4.0); 2]), ..Default::default() };
    seen.told[Key::JawOpen] = 0.5;
    for _ in 0..60 {
        o.face(0.011, Some(seen), Some(&aa()), &mut f);
    }
    assert!((of(&f, (0, 0)) - 0.5).abs() < 0.01 && of(&f, (0, 3)) == 0.0, "{f:?}");
    assert!(f.lids && (of(&f, (0, 1)) - 1.0).abs() < 0.01 && of(&f, (0, 2)) == 0.0, "one eye winks");
    assert!(f.eyes.unwrap()[1].abs_diff_eq(Vec2::new(9.0, -4.0), 0.1));
    // It stops: the microphone's again, within a quarter of a second.
    let mut late = 0.0;
    while of(&f, (0, 3)) < 0.9 {
        o.face(0.011, None, Some(&aa()), &mut f);
        late += 0.011;
        assert!(late < 0.25);
    }
    assert!(!f.lids && f.eyes.is_none() && of(&f, (0, 0)) < 0.05);
}

#[test]
fn an_avatar_with_no_jaw_to_move_speaks_by_its_visemes_though_its_mouth_is_seen() {
    let mut o = own(&with(&["mouthSmileLeft"]));
    let mut f = FaceTold::default();
    let mut seen = Seen { mouth: true, ..Default::default() };
    seen.told[Key::MouthCornerPullLeft] = 0.8;
    for _ in 0..60 {
        o.face(0.011, Some(seen), Some(&aa()), &mut f);
    }
    assert!(of(&f, (0, 0)) > 0.95 && of(&f, (0, 1)) > 0.95);
}

/// Virtual Desktop sends a face that never moves while the headset may not look at it: the mouth stayed shut for whoever talked.
#[test]
fn a_mouth_that_never_moves_is_not_seen_and_the_voice_has_it() {
    let mut o = own(&with(&["jawOpen"]));
    let mut f = FaceTold::default();
    let mut seen = Seen { mouth: true, ..Default::default() };
    let run = |o: &mut Own, f: &mut FaceTold, seen: Seen, seconds: f32| (0..(seconds / 0.011) as usize).for_each(|_| o.face(0.011, Some(seen), Some(&aa()), f));
    run(&mut o, &mut f, seen, 2.0);
    assert!(of(&f, (0, 1)) > 0.95, "{f:?}");
    // It moves after all: seen, and nothing on top.
    seen.told[Key::JawOpen] = 0.3;
    run(&mut o, &mut f, seen, 0.5);
    assert!(of(&f, (0, 1)) == 0.0 && (of(&f, (0, 0)) - 0.3).abs() < 0.01, "{f:?}");
}

#[test]
fn a_look_and_a_tremble_are_smooth_and_not_late() {
    let mut o = own(&with(&["jawOpen"]));
    let mut f = FaceTold::default();
    let mut seen = Seen { mouth: true, ..Default::default() };
    seen.told[Key::JawOpen] = 1.0;
    // Two pictures of the headset after a word begins, most of it shows; at any rate of pictures the same.
    for (hz, n) in [(72.0, 3), (144.0, 6)] {
        o.face(10.0, None, None, &mut f);
        for _ in 0..n {
            o.face(1.0 / hz, Some(seen), None, &mut f);
        }
        assert!((of(&f, (0, 0)) - 0.926).abs() < 0.01, "{}", of(&f, (0, 0)));
    }
}

#[test]
fn without_a_mirror_there_is_no_microphone_and_no_face() {
    let mut o = own(&with(&["jawOpen"]));
    o.shared.speaks.store(true, Ordering::Relaxed);
    let mut f = Some(FaceTold::default());
    o.now(0.011, false, &mut f);
    assert!(f.is_none() && o.ear.is_none());
    // Nor with one, where it is not wanted: only lids that blink by themselves.
    o.shared.speaks.store(false, Ordering::Relaxed);
    o.now(0.011, true, &mut f);
    let f = f.unwrap();
    assert!(o.ear.is_none() && f.shaped.is_empty() && f.eyes.is_none() && !f.lids);
}

#[cfg(windows)]
#[test]
fn who_tells_it_is_known_with_a_mirror_or_none_and_with_the_switch_at_once() {
    const NAME: &str = "orbiters-test-face-who-tells";
    let from = sight::pretend::Streamer::new(NAME);
    let person = Person::default();
    person.shared.sees.store(true, Ordering::Relaxed);
    let mut o = Own::new(person.shared.clone(), vec![(FaceFrom::VirtualDesktop, Sight::named(NAME))]);
    o.wears(Shapes::of(&with(&["jawOpen"])));
    let mut f = None;
    for i in 0..60 {
        from.write(&sight::pretend::face(&[(24, 0.2 + 0.01 * i as f32)], 1, Some([0.0, 0.0, 0.0, 1.0])));
        o.now(0.03, false, &mut f);
    }
    assert!(f.is_none() && person.from() == FaceFrom::VirtualDesktop);
    from.write(&sight::pretend::face(&[(24, 0.9)], 1, Some([0.0, 0.0, 0.0, 1.0])));
    o.now(0.01, true, &mut f);
    assert!(f.as_ref().is_some_and(|f| f.eyes.is_some() && f.lids && of(f, (0, 0)) > 0.1));
    person.shared.sees.store(false, Ordering::Relaxed);
    o.now(0.01, true, &mut f);
    assert!(f.as_ref().is_some_and(|f| f.eyes.is_none() && !f.lids) && person.from() == FaceFrom::default());
    person.shared.sees.store(true, Ordering::Relaxed);
    drop(o);
    assert_eq!(person.from(), FaceFrom::default());
}

#[test]
fn everyone_who_tells_it_is_said_and_nobody_with_what_helps() {
    let mut person = Person::default();
    for from in FaceFrom::ALL {
        person.shared.tells(Some(from));
        assert_eq!(person.from(), from);
    }
    person.shared.tells(None);
    person.help = help_with("alvr_server", false, false);
    assert_eq!(person.from(), FaceFrom::Nobody(FaceHelp::Alvr));
    // Whose face would come by VRChat's own port, which is left alone, is promised nothing.
    let left = |help| if ports::VRCHATS_PORT { help } else { FaceHelp::Nothing };
    assert_eq!(help_with("vrlink", false, false), left(FaceHelp::SteamLink));
    assert_eq!(help_with("vrlink", false, true), left(FaceHelp::Silent));
    assert_eq!(help_with("lighthouse", false, false), left(FaceHelp::VrcFaceTracking));
    assert_eq!(help_with("lighthouse", true, true), FaceHelp::Nothing);
}
