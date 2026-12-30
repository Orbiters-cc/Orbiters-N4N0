use super::*;
use orbiters_character::format::{HumanBone, Shape, ShapeAt};
use orbiters_character::made_up::{character, Build};
use orbiters_character::speech::{Ear, AA, OU, RATE};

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
fn the_voice_opens_the_mouth_only_as_far_as_the_jaw_that_is_seen_leaves_it() {
    let mut o = own(&with(&["jawOpen", "eyeBlinkLeft", "eyeBlinkRight"]));
    let mut f = FaceTold::default();
    let mut seen = Seen { mouth: true, lids: true, closed: [1.0, 0.0], gaze: Some([Vec2::new(9.0, -4.0); 2]), ..Default::default() };
    o.face(0.011, Some(seen), None, &mut f);
    seen.told[Key::JawOpen] = 0.5;
    for _ in 0..60 {
        o.face(0.011, Some(seen), Some(&aa()), &mut f);
    }
    assert!((of(&f, (0, 0)) - 0.5).abs() < 0.01 && (of(&f, (0, 3)) - 0.5).abs() < 0.02, "half by the jaw, half by the voice: {f:?}");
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
    // It moves after all: the voice adds what that leaves.
    seen.told[Key::JawOpen] = 0.3;
    run(&mut o, &mut f, seen, 0.5);
    assert!((of(&f, (0, 1)) - 0.7).abs() < 0.02 && (of(&f, (0, 0)) - 0.3).abs() < 0.01, "{f:?}");
    // A jaw that is as far open as they say, or lips the face has closed over an open jaw.
    seen.told[Key::JawOpen] = 1.0;
    run(&mut o, &mut f, seen, 0.5);
    assert!(of(&f, (0, 1)) < 0.02, "{f:?}");
    seen.told[Key::MouthClosed] = 1.0;
    run(&mut o, &mut f, seen, 0.5);
    assert!(of(&f, (0, 1)) > 0.95, "{f:?}");
}

/// Somebody who says "ah, ah, ah" for so many seconds, at so many decibels: a throat's three resonances struck a hundred and twenty times a second,
/// no recording. Between the words nothing at all, as a headset's link cuts it.
fn ah_ah(db: f32, seconds: f32) -> Vec<f32> {
    let rate = RATE as f32;
    let mut of = [[0.0f32; 2]; 3];
    let sound: Vec<f32> = (0..(seconds * rate) as usize)
        .map(|i| {
            let mut x = if i % (RATE as usize / 120) == 0 { 1.0 } else { 0.0 };
            for (o, (at, wide)) in of.iter_mut().zip([(730.0, 80.0), (1090.0, 90.0), (2440.0, 150.0)]) {
                let r = (-std::f32::consts::PI * wide / rate).exp();
                let now = x * (1.0 - r) + 2.0 * r * (std::f32::consts::TAU * at / rate).cos() * o[0] - r * r * o[1];
                *o = [now, o[0]];
                x = now;
            }
            if (i as f32 / rate) % 0.4 < 0.25 { x } else { 0.0 }
        })
        .collect();
    let loud = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32 / 0.625).sqrt();
    sound.iter().map(|s| s / loud * 10f32.powf(db / 20.0)).collect()
}

/// What a room and a microphone add themselves, another sample each time.
fn room(db: f32, seconds: f32) -> Vec<f32> {
    let (mut seed, mut low) = (4242u32, 0.0);
    let sound: Vec<f32> = (0..(seconds * RATE as f32) as usize)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            low += ((seed >> 8) as f32 / 8_388_608.0 - 1.0 - low) * 0.5;
            low
        })
        .collect();
    let loud = (sound.iter().map(|s| s * s).sum::<f32>() / sound.len() as f32).sqrt();
    sound.iter().map(|s| s / loud * 10f32.powf(db / 20.0)).collect()
}

/// What a headset tells of the mouth.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sees {
    Nothing,
    /// Eyes and brows that move, and a jaw that only trembles.
    Still,
    /// The same, and that jaw went far a moment ago.
    StillAfterATalk,
    /// The jaw goes with the words, a quarter of the way.
    Good,
}

/// From the samples of a microphone to the avatar's shapes: how far the mouth is open by all of them, and by the voice's alone, each hundredth of a second.
fn mouth(sees: Sees, sound: &[f32]) -> Vec<[f32; 2]> {
    // (One shape for all that is open: how far, whichever vowel it is taken for.)
    let mut c = with(&["jawOpen", "browDownLeft"]);
    c.visemes[OU] = c.visemes[AA];
    let mut o = own(&c);
    let (mut ear, mut f) = (Ear::new(), FaceTold::default());
    let seen = |jaw: f32, i: usize| {
        let mut seen = Seen { mouth: true, lids: true, ..Default::default() };
        seen.told[Key::JawOpen] = jaw;
        seen.told[Key::BrowLowererLeft] = 0.5 + 0.5 * (i as f32 * 0.05).sin();
        (sees != Sees::Nothing).then_some(seen)
    };
    if sees == Sees::StillAfterATalk {
        (0..200).for_each(|i| o.face(0.01, seen(0.14 - 0.13 * (i as f32 * 0.2).cos(), i), None, &mut f));
        (0..50).for_each(|i| o.face(0.01, seen(0.008, i), None, &mut f));
    }
    sound
        .chunks_exact(RATE as usize / 100)
        .enumerate()
        .map(|(i, part)| {
            ear.hear(part.iter().copied());
            let word = i % 40 < 25 && sees == Sees::Good;
            o.face(0.01, seen(if word { 0.25 } else { 0.01 + 0.008 * (i as f32 * 0.7).sin() }, i), Some(ear.visemes()), &mut f);
            let voice = of(&f, (0, 2));
            [voice + of(&f, (0, 0)), voice]
        })
        .collect()
}

/// Whoever talks opens their mouth, at a loud microphone and at one that gives next to nothing, whatever the headset says it sees; and it closes between
/// the words. (A jaw that had moved once and stood still shut the voice out for a whole talk, and so did a microphone at -45 decibels, 2026-12-30.)
#[test]
fn who_talks_opens_their_mouth_at_any_microphone_and_with_any_face() {
    for (db, noise) in [(-6.0, -45.0), (-30.0, -60.0), (-45.0, -65.0), (-55.0, -72.0)] {
        for sees in [Sees::Nothing, Sees::Still, Sees::StillAfterATalk, Sees::Good] {
            let sound: Vec<f32> = room(noise, 0.4).into_iter().chain(ah_ah(db, 4.0).into_iter().zip(room(noise, 4.0)).map(|(a, b)| a + b)).collect();
            let said: Vec<f32> = mouth(sees, &sound).iter().map(|m| m[0]).collect();
            let words = said[40..].chunks_exact(40);
            let far: Vec<f32> = words.clone().map(|w| w.iter().copied().fold(0.0, f32::max)).collect();
            assert!(far.iter().all(|w| *w > 0.5 && *w < 1.1), "{db} dB, {sees:?}: {far:.2?}");
            assert!(words.clone().all(|w| w.iter().any(|s| *s < 0.1)), "{db} dB, {sees:?}: it closes between the words");
        }
    }
}

/// Nobody talks: a room, however loud, and a breath leave the mouth to the face.
#[test]
fn a_room_and_a_breath_open_no_mouth_with_any_face() {
    for db in [-65.0, -45.0, -30.0] {
        for breath in [false, true] {
            let often = |i: usize| if breath { (i as f32 / RATE as f32 * std::f32::consts::PI * 0.7).sin().powi(2) } else { 1.0 };
            let sound: Vec<f32> = room(db, 5.0).into_iter().enumerate().map(|(i, s)| s * often(i)).collect();
            for sees in [Sees::Nothing, Sees::Still, Sees::Good] {
                let m = mouth(sees, &sound);
                let open = m.iter().filter(|m| m[1] > 0.08).count() as f32 / m.len() as f32;
                assert!(open < 0.03, "{db} dB, breath: {breath}, {sees:?}: open {:.0} % of the time", open * 100.0);
            }
        }
    }
}

/// A jaw that talks and the voice are one mouth: no further open than the wider of the two.
#[test]
fn a_jaw_that_talks_is_not_opened_twice() {
    let mut o = own(&with(&["jawOpen"]));
    let mut f = FaceTold::default();
    let half: [f32; VISEMES] = aa().map(|a| a * 0.5);
    for i in 0..400 {
        let mut seen = Seen { mouth: true, ..Default::default() };
        let jaw = 0.4 - 0.4 * (i as f32 * 0.01 * std::f32::consts::TAU * 1.5).cos();
        seen.told[Key::JawOpen] = jaw;
        o.face(0.01, Some(seen), Some(&half), &mut f);
        let all = of(&f, (0, 0)) + of(&f, (0, 1));
        assert!(i < 50 || all < 0.92 && all > 0.38, "{i}: {f:?}");
        assert!(i < 50 || jaw < 0.75 || of(&f, (0, 1)) < 0.1, "{i}: {f:?}");
    }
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
