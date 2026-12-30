//! The block as the engine itself reads it: its own code (`host/trackers.mm`), from a checkout of the engine's source.
//!
//!     ORBITERS_ENGINE_SOURCE=<obelisk-vr> cargo test -p orbiters-trackers --test engine -- --ignored
#![cfg(target_os = "macos")]

use orbiters_trackers::block::{Block, Received};
use orbiters_trackers::*;
use std::process::Command;

#[test]
#[ignore = "needs the engine's source (the first lines say how)"]
fn the_engine_takes_what_is_written() {
    let source = std::env::var("ORBITERS_ENGINE_SOURCE").expect("ORBITERS_ENGINE_SOURCE is set");
    let folder = std::env::temp_dir().join(format!("n4n0-block-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (program, file) = (folder.join("engine"), folder.join("memory"));
    let here = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/engine.cpp");
    let made = Command::new("clang++")
        .args(["-std=c++20", "-fobjc-arc", "-I", &source, "-I", &format!("{source}/host"), "-I", &format!("{source}/common"), "-o"])
        .arg(&program)
        .arg(here)
        .arg(format!("{source}/host/trackers.mm"))
        .status()
        .unwrap();
    assert!(made.success());

    let mut memory = vec![0u64; 65536 / 8];
    let at = memory.as_mut_ptr().cast::<u8>();
    let (mut block, received) = unsafe { (Block::over(at), Received::over(at)) };
    assert!(!block.taken() && received.newest(0).is_none());
    let turn = Quat::from_rotation_y(1.0);
    let speed = Speed { linear: Vec3::new(1.0, 2.0, 3.0), angular: Vec3::new(4.0, 5.0, 6.0) };
    let pose = Pose { at_ns: 12345, place: Vec3::new(0.5, 1.0, -0.25), turn, speed: Some(speed) };
    let foot = Tracker {
        serial: point_serial(Part::LeftFoot),
        name: Some("左足".into()),
        source: Source::Slime,
        part: Some(Part::LeftFoot),
        state: State::Good,
        battery: Some(Battery { share: 0.5, charging: true }),
        pose: Some(pose),
    };
    let lost = Tracker {
        serial: "LHR-1".into(),
        source: Source::BaseStations,
        part: Some(Part::RightAnkle),
        state: State::Lost,
        battery: None,
        pose: None,
        ..foot.clone()
    };
    let off = Tracker { serial: "LHR-2".into(), state: State::Off, ..lost.clone() };
    assert_eq!(block.write(&[&foot, &lost, &off]), 0);

    let bytes: Vec<u8> = memory.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(&file, bytes).unwrap();
    let ran = Command::new(&program).arg(&file).arg(&folder).output().unwrap();
    let said = String::from_utf8(ran.stdout).unwrap();
    assert!(ran.status.success(), "{said}");
    let told: Vec<&str> = said.lines().filter(|l| l.contains('|')).collect();
    assert_eq!(
        told,
        [
            "N4N0-left_foot|SlimeVR Tracker|3|31|0.50|12345|0.000 0.479 0.000 0.878|0.500 1.000 -0.250|1.000 2.000 3.000|4.000 5.000 6.000",
            "LHR-1|Vive Tracker|14|1|0.00|0|0.000 0.000 0.000 0.000|0.000 0.000 0.000|0.000 0.000 0.000|0.000 0.000 0.000",
        ]
    );
    for (word, bytes) in memory.iter_mut().zip(std::fs::read(&file).unwrap().chunks_exact(8)) {
        *word = u64::from_le_bytes(bytes.try_into().unwrap());
    }
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(block.taken() && block.refused().next().is_none());
    let look = received.newest(1).unwrap();
    assert_eq!((look.number, look.headset_ns, look.head.unwrap().place, look.hands[0]), (2, 2000, Vec3::new(0.2, 1.6, 0.2), None));
    assert_eq!(look.hands[1].unwrap().speed, Some(Speed { linear: Vec3::new(0.5, 0.0, 0.0), angular: Vec3::new(0.0, 0.0, 0.25) }));
    assert!(received.newest(2).is_none());
}
