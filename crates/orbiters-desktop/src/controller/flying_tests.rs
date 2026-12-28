use super::super::burst::POSE;
use super::*;
use crate::state::CaptureState;
use orbiters_core::osc::OscEvent;
use orbiters_core::settings::{Photo3dLength, PictureMode, Settings};
use std::io::{Read, Write};
use std::net::UdpSocket;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const START: [f32; 6] = [1.0, 1.6, 2.0, 0.0, 90.0, 0.0];
/// Nothing here takes this long but what never comes.
const HANGS: Duration = Duration::from_secs(60);

/// VRChat with its camera open, `flying` as its tree says it (`None`: the tree has no such value).
fn vrchat(flying: Option<bool>) -> (Shared, UdpSocket) {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = socket.local_addr().unwrap().port();
    settings.sessions_dir = std::env::temp_dir().join(format!("orbiters-flying-{}", uuid::Uuid::new_v4()));
    let ctl = Controller::new(settings);
    *ctl.test_commands.lock().unwrap() = Some(Vec::new());
    // The tree below always answers. In the app's half second a busy computer may not: Flying is then not known, which is off.
    *ctl.test_camera_answers.lock().unwrap() = Some(HANGS);
    ctl.start_osc_with(false);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let tree = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut asked = [0u8; 2048];
            if stream.read(&mut asked).is_err() {
                continue;
            }
            let mut nodes = serde_json::json!({"Mode": {"FULL_PATH": "/usercamera/Mode", "TYPE": "i", "VALUE": [1]}});
            if let Some(flying) = flying {
                nodes["Flying"] = serde_json::json!({"FULL_PATH": FLYING, "TYPE": if flying { "T" } else { "F" }, "VALUE": [flying]});
            }
            let body = serde_json::json!({"FULL_PATH": "/usercamera", "CONTENTS": nodes}).to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        }
    });
    ctl.with_osc(|o| o.set_vrchat_query(Some(tree)));
    said(&ctl, POSE, START.map(OscValue::Float).to_vec());
    camera(&ctl, 1);
    (ctl, socket)
}

fn said(ctl: &Shared, address: &str, values: Vec<OscValue>) {
    ctl.on_osc(vec![(address.to_string(), values)], orbiters_core::clock::now_ns());
}

fn camera(ctl: &Shared, mode: i32) {
    said(ctl, "/usercamera/Mode", vec![OscValue::Int(mode)]);
}

/// The poses and Flying values VRChat received within `wait`, in order.
fn received(socket: &UdpSocket, wait: Duration) -> Vec<(String, Vec<rosc::OscType>)> {
    received_at(socket, wait).into_iter().map(|(_, message)| message).collect()
}

const LAST_WORD: &str = "/test/heard";

/// The poses and Flying values VRChat received up to now, for what was sent on this thread or by the OSC actions asked for on it: a word
/// of the test's own goes last, and once it is in, so is everything before it.
fn received_so_far(ctl: &Shared, socket: &UdpSocket) -> Vec<(String, Vec<rosc::OscType>)> {
    let (tx, rx) = std::sync::mpsc::channel();
    assert!(ctl.osc_action(move |_| {
        let _ = tx.send(());
    }));
    rx.recv_timeout(HANGS).expect("the OSC actions ran");
    ctl.with_osc(|o| o.send(LAST_WORD, vec![rosc::OscType::Bool(true)])).expect("OSC runs").unwrap();
    up_to_the_last_word(socket)
}

/// [`received_so_far`] once the app closed its OSC, all it had to say sent: the last word comes from a socket of the test's own.
fn received_at_the_end(ctl: &Shared, socket: &UdpSocket) -> Vec<(String, Vec<rosc::OscType>)> {
    assert!(ctl.with_osc(|_| ()).is_none(), "the app closed");
    let word = rosc::OscPacket::Message(rosc::OscMessage { addr: LAST_WORD.into(), args: vec![rosc::OscType::Bool(true)] });
    UdpSocket::bind("127.0.0.1:0").unwrap().send_to(&rosc::encoder::encode(&word).unwrap(), socket.local_addr().unwrap()).unwrap();
    up_to_the_last_word(socket)
}

fn up_to_the_last_word(socket: &UdpSocket) -> Vec<(String, Vec<rosc::OscType>)> {
    let (mut out, since, mut buf) = (Vec::new(), Instant::now(), [0u8; 4096]);
    while !out.iter().any(|(address, _)| address == LAST_WORD) {
        assert!(since.elapsed() < HANGS, "the test's own word never came");
        if let Ok(n) = orbiters_core::osc::hear(socket, &mut buf) {
            if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                take(packet, &mut out);
            }
        }
    }
    out.retain(|(address, _)| address == POSE || address == FLYING);
    out
}

fn take(packet: rosc::OscPacket, out: &mut Vec<(String, Vec<rosc::OscType>)>) {
    match packet {
        rosc::OscPacket::Message(m) => out.push((m.addr, m.args)),
        rosc::OscPacket::Bundle(b) => b.content.into_iter().for_each(|p| take(p, out)),
    }
}

/// [`received`], with when each came.
fn received_at(socket: &UdpSocket, wait: Duration) -> Vec<(Instant, (String, Vec<rosc::OscType>))> {
    let (mut out, until, mut buf) = (Vec::new(), Instant::now() + wait, [0u8; 4096]);
    while Instant::now() < until {
        if let Ok(n) = orbiters_core::osc::hear(socket, &mut buf) {
            if let Ok((_, packet)) = rosc::decoder::decode_udp(&buf[..n]) {
                let mut came = Vec::new();
                take(packet, &mut came);
                came.retain(|(address, _)| address == POSE || address == FLYING);
                out.extend(came.into_iter().map(|message| (Instant::now(), message)));
            }
        }
    }
    out
}

fn off() -> Vec<(String, Vec<rosc::OscType>)> {
    vec![(FLYING.to_string(), vec![rosc::OscType::Bool(false)])]
}

const SHORT: Duration = Duration::from_millis(250);

#[test]
fn flying_is_what_it_was_before_the_flight() {
    // Off, or not known: off. On: theirs, left alone.
    for (tree, sent, expected) in [(Some(false), None, off()), (None, None, off()), (None, Some(false), off()), (Some(true), None, vec![]), (None, Some(true), vec![])] {
        let (ctl, socket) = vrchat(tree);
        if let Some(on) = sent {
            said(&ctl, FLYING, vec![OscValue::Bool(on)]);
        }
        let flown = ctl.flight_begins(3);
        // VRChat says what our poses did to it.
        said(&ctl, FLYING, vec![OscValue::Bool(true)]);
        received_so_far(&ctl, &socket);
        drop(flown);
        assert_eq!(received_so_far(&ctl, &socket), expected, "tree {tree:?}, sent {sent:?}");
        assert_eq!(*ctl.flight.lock().unwrap(), None);
        // Over: nothing of it is put back later, over what the person chose since.
        ctl.put_vrchat_back();
        assert!(received_so_far(&ctl, &socket).is_empty());
        ctl.shutdown();
    }
}

/// A picture right after one that was stopped: the Flying it finds is the first one's doing, not the person's.
#[test]
fn a_flight_after_another_keeps_what_was_before_both() {
    let (ctl, socket) = vrchat(None);
    let first = ctl.flight_begins(3);
    said(&ctl, FLYING, vec![OscValue::Bool(true)]);
    let second = ctl.flight_begins(4);
    received_so_far(&ctl, &socket);
    drop(first);
    assert!(received_so_far(&ctl, &socket).is_empty(), "the second one flies");
    drop(second);
    assert_eq!(received_so_far(&ctl, &socket), off());
    // And one begun after it was put back knows it is off, before VRChat repeats it.
    drop(ctl.flight_begins(5));
    assert_eq!(received_so_far(&ctl, &socket), off());
    ctl.shutdown();
}

#[test]
fn a_flight_that_breaks_puts_flying_back() {
    let (ctl, socket) = vrchat(Some(false));
    let broken = ctl.clone();
    let _ = std::thread::spawn(move || {
        let _flown = broken.flight_begins(3);
        std::panic::resume_unwind(Box::new("broken"));
    })
    .join();
    assert_eq!(received_so_far(&ctl, &socket), off());
    ctl.shutdown();
}

#[test]
fn the_app_closed_during_a_flight_puts_flying_back() {
    for (before, expected) in [(false, off()), (true, vec![])] {
        let (ctl, socket) = vrchat(Some(before));
        let flown = ctl.flight_begins(3);
        ctl.update(|s| s.capture.state = CaptureState::Recording);
        received_so_far(&ctl, &socket);
        // A flight that does not come back is not waited for longer than this.
        let asked = Instant::now();
        ctl.shutdown();
        assert!(asked.elapsed() < Duration::from_secs(5));
        assert_eq!(received_at_the_end(&ctl, &socket), expected);
        drop(flown);
    }
}

#[test]
fn a_camera_closed_under_a_flight_gets_flying_back_when_it_opens() {
    let (ctl, socket) = vrchat(Some(false));
    let flown = ctl.flight_begins(3);
    camera(&ctl, 0);
    drop(flown);
    received_so_far(&ctl, &socket);
    camera(&ctl, 1);
    assert_eq!(received_so_far(&ctl, &socket), off());
    // Once: opened again later, it is the person's.
    camera(&ctl, 0);
    camera(&ctl, 1);
    assert!(received_so_far(&ctl, &socket).is_empty());
    // On before: nothing is owed.
    let (ctl, socket) = vrchat(Some(true));
    let flown = ctl.flight_begins(3);
    camera(&ctl, 0);
    drop(flown);
    camera(&ctl, 1);
    assert!(received_so_far(&ctl, &socket).is_empty());
    ctl.shutdown();
}

/// The picture itself, finished and stopped on the way: the camera is back where it was, then Flying is off; Flying on before
/// (shown on the shorter one, stopped) is left alone, as [`flying_is_what_it_was_before_the_flight`] has it for any flight.
#[test]
fn a_3d_picture_leaves_the_camera_as_it_found_it() {
    for (stopped, before) in [(false, false), (true, false), (true, true)] {
        let (ctl, socket) = vrchat(Some(before));
        ctl.update(|s| {
            s.vrchat.running = true;
            s.capture.state = CaptureState::Recording;
        });
        ctl.capture_serial.store(3, Ordering::Release);
        let flight = ctl.fly_3d_picture(3, Photo3dLength::Quick, PictureMode::World, super::super::burst::CameraBefore { pose: Some(START), focus: 2.0, smooth: None, eye_height: None }).unwrap();
        let mut sent = Vec::new();
        if stopped {
            // Once it flies: it waits for the camera to settle first.
            while sent.len() < 6 && !flight.is_finished() {
                sent.extend(received(&socket, Duration::from_millis(60)));
            }
            ctl.update(|s| s.capture.state = CaptureState::Stopping);
        }
        let mut landing = Vec::new();
        while !flight.is_finished() {
            landing.extend(received_at(&socket, SHORT));
        }
        landing.extend(received_at(&socket, SHORT));
        if !before {
            let [.., (pose, _), (flying, _)] = &landing[..] else { panic!("no landing") };
            assert!(flying.duration_since(*pose) >= Duration::from_millis(150), "in one frame with a pose VRChat drops it");
        }
        sent.extend(landing.into_iter().map(|(_, message)| message));
        flight.join().unwrap();
        if !before {
            assert_eq!(sent.pop(), off().pop(), "stopped {stopped}: Flying last");
        }
        assert_eq!(sent.pop(), Some((POSE.to_string(), START.map(rosc::OscType::Float).to_vec())), "stopped {stopped}: the camera back");
        assert!(sent.len() > 5 && sent.iter().all(|(address, _)| address == POSE), "stopped {stopped}: it flew, {}", sent.len());
        ctl.shutdown();
    }
}

/// Batch 1235, row 22: the pose VRChat sends during a flight of ours is told to the overlay as the lens's, not the panel's, also before
/// VRChat says Flying; and one after it as the panel's again.
#[test]
fn a_pose_during_a_flight_is_said_to_be_the_lens_s() {
    let (ctl, _socket) = vrchat(Some(false));
    // As the receiver hands it over: the overlay's copy of the panel is told there.
    let pose = |x: f32| {
        let values = [x, 1.6, 2.0, 0.0, 90.0, 0.0].map(OscValue::Float).to_vec();
        ctl.on_osc_events(&mut vec![OscEvent::Values { address: POSE.into(), values }], orbiters_core::clock::now_ns(), "");
    };
    pose(1.1);
    assert!(!ctl.view().vrchat_camera_flying, "in the hand");
    let flown = ctl.flight_begins(7);
    pose(1.2);
    assert!(ctl.view().vrchat_camera_flying, "N4N0 flies it");
    drop(flown);
    pose(1.3);
    assert!(!ctl.view().vrchat_camera_flying, "landed");
    said(&ctl, FLYING, vec![OscValue::Bool(true)]);
    pose(1.4);
    assert!(ctl.view().vrchat_camera_flying, "the person flies it");
}
