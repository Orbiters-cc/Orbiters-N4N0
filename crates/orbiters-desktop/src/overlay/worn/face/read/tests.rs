//! Made-up packets, each as its sender lays it out.
use super::*;
use rosc::{OscBundle, OscMessage, OscPacket, OscType};

fn said(address: &str, args: Vec<OscType>) -> OscPacket {
    OscPacket::Message(OscMessage { addr: address.into(), args })
}
fn number(address: &str, v: f32) -> OscPacket {
    said(address, vec![OscType::Float(v)])
}
/// All in one bundle, and who said something in it.
fn hear(osc: &mut Osc, all: Vec<OscPacket>) -> Vec<Tongue> {
    let packet = rosc::encoder::encode(&OscPacket::Bundle(OscBundle { timetag: (0, 1).into(), content: all })).unwrap();
    let mut out = vec![];
    messages(&packet, &mut |address: &str, args: &Args| out.extend(osc.hear(address, args)));
    out
}
fn bytes(numbers: &[f32]) -> Vec<u8> {
    numbers.iter().flat_map(|n| n.to_le_bytes()).collect()
}
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 2e-3
}

#[test]
fn every_word_of_every_vocabulary_moves_something() {
    for (words, rows) in [(parameters(), PARAMETERS), (arkit(), ARKIT)] {
        for (name, moves) in rows {
            let both = name.contains("{S}");
            let many: usize = moves.split(' ').map(|m| if !both && m.contains("{S}") { 2 } else { 1 }).sum();
            for side in if both { &["Left", "Right"][..] } else { &[""][..] } {
                assert_eq!(words.moves[words.ids[&name.replace("{S}", side)]].len(), many, "{name}");
            }
        }
        assert_eq!(words.ids.len(), words.moves.len(), "no name twice");
    }
    for name in PICO.iter().filter(|n| !n.starts_with("eyeLook") && !n.starts_with("eyeBlink")) {
        assert!(arkit().ids.contains_key(*name), "{name}");
    }
    // Their places are the ones VRChat writes.
    assert!(BYTES.windows(2).all(|b| b[0].0 < b[1].0) && BYTES.len() == Key::GrinRight as usize - Key::EyeSquintRight as usize);
    assert_eq!((META[24], META[12], META[45], META[62], META[68]), ("JawDrop", "EyesClosedL", "LipSuckLT", "UpperLipRaiserR", "TongueOut"));
}

#[test]
fn messages_are_read_as_they_are_written() {
    let packet = OscPacket::Bundle(OscBundle {
        timetag: (0, 1).into(),
        content: vec![
            said("/a", vec![OscType::Int(7), OscType::Float(0.5), OscType::Bool(true)]),
            OscPacket::Bundle(OscBundle { timetag: (0, 1).into(), content: vec![said("/abc/d", vec![OscType::Blob(vec![1, 2, 3]), OscType::Float(2.0)])] }),
            said("/t", vec![OscType::String("text".into())]),
            said("/f", vec![OscType::Bool(false)]),
        ],
    });
    let packet = rosc::encoder::encode(&packet).unwrap();
    let mut out = vec![];
    messages(&packet, &mut |address: &str, a: &Args| out.push((address.to_string(), a.floats().to_vec(), a.on, a.blob.map(<[u8]>::to_vec))));
    assert_eq!(
        out,
        [
            ("/a".to_string(), vec![0.5], Some(true), None),
            ("/abc/d".to_string(), vec![2.0], None, Some(vec![1, 2, 3])),
            ("/f".to_string(), vec![], Some(false), None),
        ]
    );
    // Cut off anywhere, or anything else: read as far as it goes, and no further.
    for end in 0..packet.len() {
        messages(&packet[..end], &mut |_, _| {});
    }
    let mut deep = b"/x\0\0,\0\0\0".to_vec();
    for _ in 0..200 {
        let long = (deep.len() as u32).to_be_bytes();
        deep = [&b"#bundle\0\0\0\0\0\0\0\0\0"[..], &long[..], &deep[..]].concat();
    }
    messages(&deep, &mut |_, _| panic!("nobody goes so deep"));
}

#[test]
fn steam_link_says_a_face_weight_by_weight() {
    let mut o = Osc::default();
    // Its look alone: no mouth, no lids.
    let t = hear(&mut o, vec![said("/sl/eyeTrackedGazePoint", [1.0, 0.0, -1.0].map(OscType::Float).to_vec())]);
    assert_eq!(t, [Tongue::SteamLink]);
    let s = o.seen(Tongue::SteamLink);
    assert!(!s.mouth && !s.lids && s.gaze.unwrap()[0].abs_diff_eq(Vec2::new(45.0, 0.0), 1e-3));
    let w = |n: &str, v| number(&format!("/sl/xrfb/facew/{n}"), v);
    hear(
        &mut o,
        vec![
            w("EyesClosedL", 0.9),
            w("LidTightenerL", 0.5),
            w("JawDrop", 0.6),
            w("ToungeOut", 0.8),
            w("NobodyKnows", 1.0),
            number("/sl/xrfb/facec/LowerFace", 1.0),
        ],
    );
    let s = o.seen(Tongue::SteamLink);
    assert!(s.whole() && s.closed == [1.0, 0.0] && s.told[Key::JawOpen] == 0.6 && s.told[Key::TongueOut] == 0.8, "{s:?}");
    assert_eq!(s.told[Key::EyeSquintLeft], 0.0, "behind its lid");
}

#[test]
fn a_whole_face_comes_in_a_hundred_and_two_bytes() {
    let mut face = vec![0u8; 102];
    // Right eye to the right, left eye up, the left one shut, the jaw and the right corner of the mouth.
    (face[0], face[6], face[9], face[36], face[70]) = (128, 64, 255, 255, 51);
    let mut o = Osc::default();
    assert_eq!(hear(&mut o, vec![said("/tracking/face/v1", vec![OscType::Blob(face.clone())])]), [Tongue::Face]);
    let s = o.seen(Tongue::Face);
    assert!(s.whole() && s.closed == [1.0, 0.0] && s.told[Key::JawOpen] == 1.0 && close(s.told[Key::MouthCornerPullRight], 0.2));
    let [left, right] = s.gaze.unwrap();
    assert!(close(left.y / 57.29578, 64.0 / 255.0) && left.x == 0.0 && close(right.x / 57.29578, 128.0 / 255.0) && right.y == 0.0);
    face.pop();
    assert!(hear(&mut o, vec![said("/tracking/face/v1", vec![OscType::Blob(face)])]).is_empty());
}

#[test]
fn an_avatars_parameters_are_put_together() {
    let p = |n: &str, v: f32| number(&format!("/avatar/parameters/FT/v2/{n}"), v);
    let mut o = Osc::default();
    // Not one of them: an avatar's own.
    assert!(hear(&mut o, vec![number("/avatar/parameters/Tail", 1.0), number("/avatar/parameters/v2/Tail", 1.0)]).is_empty());
    let t = hear(
        &mut o,
        vec![p("SmileFrownLeft", -0.4), p("SmileFrownRight", 0.3), p("JawX", -0.5), p("JawOpen", 0.7), p("BrowExpressionLeft", 0.6), p("BrowInnerUp", 0.2)],
    );
    assert_eq!(t, [Tongue::Avatar; 6]);
    let s = o.seen(Tongue::Avatar);
    let t = &s.told;
    assert!(s.mouth && !s.lids && s.gaze.is_none());
    assert_eq!((t[Key::MouthFrownLeft], t[Key::MouthCornerPullLeft], t[Key::MouthCornerSlantRight], t[Key::MouthFrownRight]), (0.4, 0.0, 0.3, 0.0));
    assert_eq!((t[Key::JawLeft], t[Key::JawRight], t[Key::JawOpen]), (0.5, 0.0, 0.7));
    assert_eq!((t[Key::BrowOuterUpLeft], t[Key::BrowInnerUpLeft]), (0.6, 0.2), "what says less of a face says it finer");
    // The eyes: a lid three quarters of the way is open, the rest is how wide.
    hear(&mut o, vec![p("EyeLidLeft", 0.375), p("EyeLidRight", 0.875), p("EyeLeftX", 0.5), p("EyeRightX", 0.4), p("EyeY", -0.1)]);
    let s = o.seen(Tongue::Avatar);
    assert!(s.whole() && close(s.closed[0], 0.5) && s.closed[1] == 0.0 && close(s.told[Key::EyeWideRight], 0.5) && s.told[Key::EyeWideLeft] == 0.0);
    let [left, right] = s.gaze.unwrap();
    assert!(close(left.x.to_radians(), 0.5) && close(right.x.to_radians(), 0.4) && close(left.y.to_radians(), -0.1));
}

#[test]
fn a_number_in_switches_is_that_number() {
    let on = |n: &str, v: bool| said(&format!("/avatar/parameters/v2/{n}"), vec![OscType::Bool(v)]);
    let mut o = Osc::default();
    hear(&mut o, vec![on("SmileFrownLeft4", true), on("SmileFrownLeft1", true), on("JawOpen2", true)]);
    let t = o.seen(Tongue::Avatar).told;
    assert!(close(t[Key::MouthCornerPullLeft], 5.0 / 7.0) && close(t[Key::JawOpen], 2.0 / 3.0));
    hear(&mut o, vec![on("SmileFrownLeftNegative", true), on("SmileFrownLeft1", false)]);
    let t = o.seen(Tongue::Avatar).told;
    assert!(t[Key::MouthCornerPullLeft] == 0.0 && close(t[Key::MouthFrownLeft], 4.0 / 7.0));
    // The number's own name as a switch, or no power of two: not told.
    assert!(hear(&mut o, vec![on("JawOpen", true), on("JawOpen3", true)]).is_empty());
}

#[test]
fn vrchats_messages_for_the_eyes_alone() {
    let mut o = Osc::default();
    let v = |a: &str, f: &[f32]| said(&format!("/tracking/eye/{a}"), f.iter().map(|f| OscType::Float(*f)).collect());
    hear(&mut o, vec![v("EyesClosedAmount", &[0.25])]);
    let s = o.seen(Tongue::Eyes);
    assert!(s.lids && s.closed == [0.25; 2] && s.gaze.is_none() && !s.mouth);
    hear(&mut o, vec![v("LeftRightPitchYaw", &[10.0, -5.0, 9.0, 4.0])]);
    assert_eq!(o.seen(Tongue::Eyes).gaze, Some([Vec2::new(-5.0, -10.0), Vec2::new(4.0, -9.0)]), "down counts up, right too");
    hear(&mut o, vec![v("CenterVecFull", &[0.0, 1.0, 1.0])]);
    assert!(o.seen(Tongue::Eyes).gaze.unwrap()[1].abs_diff_eq(Vec2::new(0.0, 45.0), 1e-3));
    assert!(hear(&mut o, vec![v("CenterVec", &[f32::NAN, 0.0, 1.0]), v("Anything", &[1.0])]).is_empty());
}

#[test]
fn babble_says_a_mouth_and_eyes() {
    let mut b = Babble::default();
    let mut say = |a: &str, v: f32| b.hear(a, &Args::of(&[v]));
    assert!(say("/mouthSmileLeft", 0.5) && say("/JawOpen", 0.4) && say("/mouthLeft", 0.3));
    assert!(!say("/vrcft/initialize", 1.0) && !say("/", 1.0) && !say("jawOpen", 1.0));
    let s = b.seen();
    assert!(s.mouth && !s.lids && s.gaze.is_none());
    assert_eq!((s.told[Key::MouthCornerSlantLeft], s.told[Key::JawOpen], s.told[Key::MouthLowerLeft]), (0.5, 0.4, 0.3));
    let mut say = |a: &str, v: f32| assert!(b.hear(a, &Args::of(&[v])));
    say("/LeftEyeLid", 0.25);
    say("/rightEyeLid", 1.0);
    say("/leftEyeX", -0.5);
    say("/RightEyeWiden", 0.6);
    let s = b.seen();
    assert!(s.whole() && s.closed == [0.75, 0.0] && s.gaze.unwrap()[0].x == -0.5 * FAR && s.told[Key::BrowOuterUpRight] == 0.6);
}

#[test]
fn picos_packets_new_and_old() {
    let mut w = [0.0f32; 72];
    // The jaw, the left lid, the left eye toward the nose (to the right), the tongue; then what a voice says, which is no face.
    (w[7], w[28], w[2], w[51], w[60]) = (0.5, 0.75, 0.5, 1.0, 1.0);
    let older = [vec![0u8; 8], bytes(&w), vec![0; 100]].concat();
    let mut newer = [vec![0u8; 16], older.clone()].concat();
    assert_eq!(pico_packet(&newer, false), None, "that is something else of PICO's");
    newer[2] = 2;
    let s = pico_packet(&newer, false).unwrap();
    assert_eq!(pico_packet(&older, true), Some(s));
    assert!(s.whole() && s.closed == [0.75, 0.0] && s.told[Key::JawOpen] == 0.5 && s.told[Key::TongueOut] == 1.0);
    assert_eq!(s.gaze.unwrap(), [Vec2::new(0.5 * FAR, 0.0), Vec2::ZERO]);
    assert!(pico_packet(&newer[..200], false).is_none() && pico_packet(&[], false).is_none() && pico_packet(&[2; 10], false).is_none());
}

#[test]
fn alvrs_packets_piece_by_piece() {
    let turn = Quat::from_rotation_y(-20f32.to_radians()).to_array();
    let mut face = [0.0; 70];
    (face[24], face[12]) = (0.3, 1.0);
    let packet = [b"EyesQuat".to_vec(), bytes(&[turn, turn].concat()), b"Face2Fb\0".to_vec(), bytes(&face)].concat();
    let s = alvr_packet(&packet).unwrap();
    assert!(s.whole() && s.told[Key::JawOpen] == 0.3 && s.closed == [1.0, 0.0] && s.gaze.unwrap()[1].abs_diff_eq(Vec2::new(20.0, 0.0), 1e-3));
    // A Vive's: eyes and lips apart, one eye looking to the left, the jaw open behind closed lips.
    let (mut eyes, mut lips) = ([0.0; 14], [0.0; 37]);
    (eyes[8], eyes[2], lips[4], lips[13], lips[19], lips[9]) = (1.0, 0.5, 0.5, 0.7, 0.6, 0.4);
    let packet = [b"EyesHtc\0".to_vec(), bytes(&eyes), b"LipHtc\0\0".to_vec(), bytes(&lips), b"NewThing".to_vec()].concat();
    let s = alvr_packet(&packet).unwrap();
    assert!(s.whole() && s.closed == [0.0, 0.5] && s.gaze.unwrap()[0].x == -FAR);
    let t = &s.told;
    assert_eq!((t[Key::JawOpen], t[Key::MouthClosed], t[Key::MouthCornerPullLeft]), (0.5, 0.5, 0.7));
    assert!(close(t[Key::MouthUpperUpRight], 0.2) && t[Key::MouthUpperUpLeft] == 0.0);
    // Cut off, or somebody else's.
    assert!(alvr_packet(&packet[..40]).is_none() && alvr_packet(b"hello, is anybody there?").is_none());
}

#[test]
fn the_beyonds_eyes() {
    let mut raw = bytes(&[0.0, 0.0, 1.0, 0.5, 0.0, 0.75f32.sqrt(), 0.0, 0.0, 1.0, 1.0]);
    raw.extend(5i64.to_le_bytes());
    raw.extend(1i32.to_le_bytes());
    raw.extend(bytes(&[0.0, 0.5, 4.0, 4.0]));
    raw.extend([0; 4]);
    assert_eq!(raw.len(), BEYOND);
    let s = beyond(&raw).unwrap();
    assert!(s.lids && !s.mouth && s.closed == [0.0, 0.5]);
    let [left, right] = s.gaze.unwrap();
    assert!(left == Vec2::ZERO && right.abs_diff_eq(Vec2::new(30.0, 0.0), 1e-3));
    raw[48] = 0;
    assert_eq!(beyond(&raw), None);
}
