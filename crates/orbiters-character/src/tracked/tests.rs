use super::*;
use crate::format::Shape;
use crate::made_up::{Build, character};

fn found(names: &[&str]) -> HashMap<Key, (String, f32)> {
    let list: Vec<_> = names.iter().copied().enumerate().collect();
    let mut out = HashMap::new();
    for (k, i, far) in resolve(&list) {
        out.entry(k).or_insert((names[i].to_owned(), far));
    }
    out
}

fn with(names: &[&str]) -> Character {
    let mut c = character(Build::HUMAN);
    c.eye_look = None;
    c.humanoid.retain(|b| !matches!(b.0, HumanBone::EyeL | HumanBone::EyeR));
    c.meshes.truncate(1);
    c.meshes[0].shapes = names.iter().map(|n| Shape { name: (*n).into(), offsets: vec![], weight: 0.0 }).collect();
    c
}

fn shown(names: &[&str], t: &Told) -> HashMap<String, f32> {
    let c = with(names);
    let mut out = vec![];
    Tracked::find(&c).weights(t, &mut out);
    let n = out.len();
    let all: HashMap<_, _> = out.into_iter().map(|((_, i), w)| (names[i].to_owned(), w)).collect();
    assert_eq!(all.len(), n, "no shape twice");
    all
}

#[test]
fn every_row_is_of_a_word_and_every_word_has_its_own_name() {
    for (row, _) in ROWS {
        let whole = |s: &str| KEYS.iter().any(|k| k.1 == row.replace("{S}", s));
        assert!(whole("Left") && whole("Right"), "{row}");
    }
    for (k, name) in KEYS.iter().filter(|k| (k.0 as usize) < Key::GrinRight as usize) {
        assert_eq!(names()[*k as usize][0], norm(name));
        assert!(known(name) && known(&format!("LipTrack_{name}")), "{name}");
    }
    assert!(known("MouthNarrow") && known("Eye_Left_Wide") && !known("Skirt_Long") && !known("Blink"));
}

#[test]
fn faces_of_every_standard_are_known() {
    // Unified Expressions: each shape its own word.
    let ue: Vec<&str> = KEYS.iter().map(|k| k.1).filter(|k| !k.starts_with("Grin") && !k.ends_with("Morph") && !k.starts_with("TongueStep")).collect();
    let all = found(&ue);
    assert!(ue.iter().all(|n| all.values().any(|v| v.0 == *n)) && all.len() == ue.len());

    let arkit = found(&[
        "jawOpen",
        "mouthSmileLeft",
        "mouthLeft",
        "mouthPucker",
        "browInnerUp",
        "browDownRight",
        "mouthRollLower",
        "eyeWideLeft",
        "cheekPuff",
        "eyeLookInLeft",
    ]);
    for (k, n) in [
        (Key::JawOpen, "jawOpen"),
        (Key::MouthCornerPullLeft, "mouthSmileLeft"),
        (Key::MouthCornerSlantLeft, "mouthSmileLeft"),
        (Key::MouthUpperLeft, "mouthLeft"),
        (Key::MouthLowerLeft, "mouthLeft"),
        (Key::LipPuckerUpperLeft, "mouthPucker"),
        (Key::BrowInnerUpRight, "browInnerUp"),
        (Key::BrowPinchRight, "browDownRight"),
        (Key::LipSuckLowerRight, "mouthRollLower"),
        (Key::EyeWideLeft, "eyeWideLeft"),
        (Key::CheekPuffRight, "cheekPuff"),
        (Key::EyeLookInLeft, "eyeLookInLeft"),
    ] {
        assert_eq!(arkit.get(&k).map(|x| x.0.as_str()), Some(n), "{k:?}");
    }
    assert!(!arkit.contains_key(&Key::EyeWideRight), "never the other side's");

    let sranipal = found(&[
        "Eye_Left_Wide",
        "Eye_Right_squeeze",
        "Eye_Left_Right",
        "Jaw_Open",
        "Mouth_Ape_Shape",
        "Mouth_Smile_Left",
        "Mouth_Sad_Right",
        "Mouth_Pout",
        "Mouth_Upper_UpLeft",
        "Mouth_Upper_Overturn",
        "Tongue_LongStep1",
        "Tongue_LongStep2",
        "Cheek_Suck",
    ]);
    for (k, n) in [
        (Key::EyeWideLeft, "Eye_Left_Wide"),
        (Key::EyeSquintRight, "Eye_Right_squeeze"),
        (Key::EyeLookInLeft, "Eye_Left_Right"),
        (Key::JawOpen, "Jaw_Open"),
        (Key::MouthClosed, "Mouth_Ape_Shape"),
        (Key::MouthCornerPullLeft, "Mouth_Smile_Left"),
        (Key::MouthFrownRight, "Mouth_Sad_Right"),
        (Key::LipPuckerLowerRight, "Mouth_Pout"),
        (Key::MouthUpperUpLeft, "Mouth_Upper_UpLeft"),
        (Key::LipFunnelUpperLeft, "Mouth_Upper_Overturn"),
        (Key::TongueStep1, "Tongue_LongStep1"),
        (Key::TongueStep2, "Tongue_LongStep2"),
        (Key::CheekSuckLeft, "Cheek_Suck"),
    ] {
        assert_eq!(sranipal.get(&k).map(|x| x.0.as_str()), Some(n), "{k:?}");
    }
}

#[test]
fn a_finer_shape_goes_before_the_same_of_another_standard() {
    let both = found(&["mouthSmileLeft", "MouthCornerPullLeft", "MouthCornerPullRight", "browDownLeft", "BrowLowererLeft"]);
    assert_eq!(both[&Key::MouthCornerPullLeft].0, "MouthCornerPullLeft");
    assert!(!both.contains_key(&Key::MouthCornerSlantLeft) && !both.contains_key(&Key::BrowPinchLeft), "not twice for one smile");
    let sided = found(&["BrowDown", "BrowDown_L"]);
    assert_eq!((sided[&Key::BrowLowererLeft].0.as_str(), sided[&Key::BrowLowererRight].0.as_str()), ("BrowDown_L", "BrowDown"));
}

#[test]
fn shapes_sculpted_for_tracking_go_before_those_of_the_menus_and_as_far_as_they_should() {
    let names = [
        "CheekPuff_L",
        "LipTrack_CheekPuff_L",
        "LipTrack_JawOpen",
        "LipTrack_LowerLipLeft",
        "LipTrack_Pout_Pucker",
        "LipTrack_JawLeft",
        "MouthNarrow",
        "EyesWide_L",
        "BrowUp",
    ];
    let all = found(&names);
    assert_eq!(all[&Key::CheekPuffLeft], ("LipTrack_CheekPuff_L".into(), 0.714));
    assert_eq!(all[&Key::MouthLowerLeft], ("LipTrack_LowerLipLeft".into(), 0.426));
    let mut t = Told::default();
    t[Key::LipPuckerUpperLeft] = 1.0;
    let v = shown(&names, &t);
    assert_eq!((v["LipTrack_Pout_Pucker"], v["MouthNarrow"], v.len()), (0.2, 0.6, 2));
    assert_eq!(found(&["CheekPuff_L", "LipTrack_CheekPuff_L"])[&Key::CheekPuffLeft].1, 1.0, "only on that base");
}

#[test]
fn a_shape_of_several_words_goes_as_far_as_the_one_that_moves_it_most() {
    let mut t = Told::default();
    (t[Key::LipPuckerUpperLeft], t[Key::LipPuckerLowerRight]) = (0.3, 0.7);
    (t[Key::JawOpen], t[Key::EyeLookInLeft]) = (0.5, 0.4);
    let v = shown(&["mouthPucker", "jawOpen", "eyeLookInLeft"], &t);
    assert_eq!((v["mouthPucker"], v["jawOpen"], v["eyeLookInLeft"]), (0.7, 0.5, 0.4));
    assert!(shown(&["mouthPucker", "jawOpen"], &Told::default()).is_empty());
}

#[test]
fn eyes_that_are_bones_are_not_turned_by_shapes_too() {
    let mut c = with(&["eyeLookInLeft", "jawOpen"]);
    assert_eq!(Tracked::find(&c).shapes().count(), 2);
    c.humanoid.push((HumanBone::EyeL, 0));
    assert_eq!(Tracked::find(&c).shapes().collect::<Vec<_>>(), [(0, 1)]);
    assert!(Tracked::find(&c).speaks() && !Tracked::find(&with(&["mouthPucker"])).speaks());
}

#[test]
fn a_smile_that_shows_the_teeth_is_one_shape_of_it() {
    let mut t = Told::default();
    (t[Key::MouthCornerPullLeft], t[Key::MouthUpperUpLeft]) = (0.8, 0.5);
    let v = shown(&["mouthSmileLeft"], &t);
    assert!((v["mouthSmileLeft"] - 1.0).abs() < 1e-6, "a whole smile is told as 0.8");
    let v = shown(&["Smile_L", "Grin_L", "MouthUpperUpLeft"], &t);
    assert!((v["Grin_L"] - 0.5).abs() < 1e-6 && (v["Smile_L"] - 0.807).abs() < 1e-3 && !v.contains_key("MouthUpperUpLeft"), "{v:?}");
    let v = shown(&["mouthSmileLeft", "mouthUpperUpLeft", "cheekSquintLeft"], &t);
    assert!((v["mouthUpperUpLeft"] - 0.3).abs() < 1e-6 && (v["cheekSquintLeft"] - 0.25).abs() < 1e-6, "{v:?}");
}

#[test]
fn a_tongue_goes_out_in_its_steps() {
    let mut t = Told::default();
    t[Key::TongueOut] = 0.75;
    let v = shown(&["Tongue_LongStep1", "Tongue_LongStep2"], &t);
    assert_eq!((v["Tongue_LongStep1"], v["Tongue_LongStep2"]), (1.0, 0.5));
    let v = shown(&["TongueOut", "Tongue_LongStep1", "Tongue_LongStep2"], &t);
    assert_eq!((v["TongueOut"], v.len()), (0.75, 1));
}

#[test]
fn a_shape_read_under_another_name_is_still_known_by_its_own() {
    // As the reader leaves "MouthDimpleLeft", which the stage calls a grin: no sculpted one.
    let c = with(&["Grin_L", "own:MouthDimpleLeft", "MouthOpen", "own:LipTrack_JawOpen", "Smile_L"]);
    let own = own_names(&c.meshes[0]);
    assert_eq!(own, [(0, "MouthDimpleLeft"), (2, "LipTrack_JawOpen"), (4, "Smile_L")]);
    let of = resolve(&own);
    assert!(of.contains(&(Key::MouthDimpleLeft, 0, 1.0)) && of.contains(&(Key::JawOpen, 2, 1.0)) && !of.iter().any(|x| x.0 == Key::GrinLeft));
}
