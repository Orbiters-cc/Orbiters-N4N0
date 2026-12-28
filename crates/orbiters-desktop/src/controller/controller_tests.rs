#![cfg(test)]

/// Round 5 (batch 1201 G): VRChat's tree gives the camera's switches never sent; one VRChat did send is never overwritten.
#[test]
fn the_camera_s_switches_are_read_when_never_said() {
    use super::{burst, camera_switches_found, AUTO_LEVEL};
    use orbiters_core::osc::OscValue;
    let found = vec![
        ("/usercamera/Mode".to_string(), OscValue::Int(1)),
        (burst::SMOOTH.to_string(), OscValue::Bool(true)),
        (AUTO_LEVEL[0].to_string(), OscValue::Bool(false)),
        (AUTO_LEVEL[1].to_string(), OscValue::Bool(false)),
    ];
    let kept = camera_switches_found(&found, |path| path == burst::SMOOTH);
    assert_eq!(kept.iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>(), AUTO_LEVEL.to_vec());
    assert!(camera_switches_found(&[], |_| false).is_empty());
}
/// CTL-1 / audit F10: two threads that applied A then B (B holding both changes) can queue B then A. The file
/// must get B, whether A arrives in the same burst or after B was already written.
#[test]
fn the_settings_file_gets_the_newest_applied_whatever_the_queue_order() {
    use orbiters_core::settings::Settings;
    use std::sync::mpsc;
    use std::time::Duration;
    let (a, b) = {
        let mut a = Settings::default();
        a.storage_limit_gb = 1.0;
        let mut b = a.clone();
        b.storage_limit_gb = 2.0;
        (a, b)
    };
    let quiet = Duration::from_millis(40);
    // Each send, then (`true`) a wait until the writer has written: not a sleep, which a loaded machine (the
    // release gate's full parallel run) can outlast before the writer thread even runs, turning "after a write"
    // into "in one burst" (it failed so once: the code was right, the test's timing was not).
    let run = |sends: Vec<(u64, Settings, bool)>| {
        let (tx, rx) = mpsc::channel();
        let (wrote_tx, wrote) = mpsc::channel();
        let writer = std::thread::spawn(move || {
            let mut written = Vec::new();
            let watermark = std::sync::atomic::AtomicU64::new(0);
            super::write_settings_in_order(rx, quiet, &watermark, &mut |s: Settings| {
                written.push(s.storage_limit_gb);
                let _ = wrote_tx.send(());
                true
            });
            written
        });
        for (r, s, wait) in sends {
            tx.send((r, s)).unwrap();
            if wait {
                wrote.recv_timeout(Duration::from_secs(30)).expect("the writer wrote");
            }
        }
        drop(tx);
        writer.join().unwrap()
    };
    assert_eq!(run(vec![(2, b.clone(), false), (1, a.clone(), false)]), vec![2.0], "reversed in one burst");
    assert_eq!(run(vec![(2, b.clone(), true), (1, a.clone(), false)]), vec![2.0], "the older after a write");
    assert_eq!(run(vec![(1, a.clone(), true), (2, b.clone(), false)]), vec![1.0, 2.0], "in order");
}

/// verify-controller: the late end of a worker replaced since (its recording not the one under way) leaves the newer
/// worker's recording running; the end of the worker the recording runs on still ends it.
#[test]
fn a_replaced_workers_late_end_leaves_the_new_recording_alone() {
    use std::sync::atomic::Ordering;
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    // Worker 1 died, worker 2 was started and records (recording 5).
    ctl.worker_installed.store(2, Ordering::Release);
    ctl.recording_worker.store(2, Ordering::Release);
    ctl.capture_serial.store(5, Ordering::Release);
    ctl.recording_worker_number.store(5, Ordering::Release);
    ctl.update(|s| s.capture.state = super::CaptureState::Recording);
    ctl.on_worker_exit(1);
    assert_eq!(ctl.view().capture.state, super::CaptureState::Recording, "worker 1's late end");
    ctl.on_worker_exit(2);
    assert_eq!(ctl.view().capture.state, super::CaptureState::Idle, "its own worker ended");
}

/// verify2-controller: a worker whose end was heard while it was still the one installed (nothing recording), and
/// is acted on only after the next recording was numbered on a replacement, does not end that recording; the old
/// recording number of a worker is not taken for the new one either.
#[test]
fn a_workers_late_end_never_ends_a_recording_started_since() {
    use std::sync::atomic::Ordering;
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    // Worker 1 ran recording 3 earlier; it is still installed and idle when it dies.
    ctl.worker_installed.store(1, Ordering::Release);
    ctl.recording_worker.store(1, Ordering::Release);
    ctl.recording_worker_number.store(3, Ordering::Release);
    ctl.capture_serial.store(3, Ordering::Release);
    // Before its end is acted on: recording 4 is numbered and Starting (its Start not sent yet).
    ctl.capture_serial.store(4, Ordering::Release);
    ctl.update(|s| s.capture.state = super::CaptureState::Starting);
    ctl.on_worker_exit(1);
    assert_eq!(ctl.view().capture.state, super::CaptureState::Starting, "recording 4 is not worker 1's");
    // Recording 4 starts on worker 2; worker 1's end, heard again, leaves it.
    ctl.worker_installed.store(2, Ordering::Release);
    ctl.recording_worker.store(2, Ordering::Release);
    ctl.recording_worker_number.store(4, Ordering::Release);
    ctl.update(|s| s.capture.state = super::CaptureState::Recording);
    ctl.on_worker_exit(1);
    assert_eq!(ctl.view().capture.state, super::CaptureState::Recording);
}

/// verify2-controller: at Quit, a change applied but stalled before it was queued is written by the last flush; and
/// a write that failed in the debounce, with nothing newer after it, is tried again then (not dropped).
#[test]
fn quitting_writes_what_was_applied_even_if_never_queued_or_failed_once() {
    use orbiters_core::settings::Settings;
    use std::sync::atomic::Ordering;
    let ctl = super::Controller::new(Settings::default());
    let written = || ctl.test_settings_writes.lock().unwrap().iter().map(|s| s.storage_limit_gb).collect::<Vec<_>>();
    // Applied (revision 1, under the snapshot's lock, as `apply_settings` does), stalled before `queue_save`.
    {
        let mut s = ctl.snapshot.lock().unwrap();
        s.settings.storage_limit_gb = 7.0;
        ctl.settings_revision.fetch_add(1, Ordering::SeqCst);
    }
    ctl.flush_settings();
    assert_eq!(written(), vec![7.0], "the applied change is on disk");

    let ctl = super::Controller::new(Settings::default());
    let written = || ctl.test_settings_writes.lock().unwrap().iter().map(|s| s.storage_limit_gb).collect::<Vec<_>>();
    ctl.test_settings_failing.store(1, Ordering::SeqCst);
    let mut b = Settings::default();
    b.storage_limit_gb = 8.0;
    {
        let mut s = ctl.snapshot.lock().unwrap();
        s.settings.storage_limit_gb = 8.0;
        ctl.settings_revision.fetch_add(1, Ordering::SeqCst);
    }
    ctl.queue_save(1, b);
    // The debounced write fails; the writer is back waiting for a next change when the app quits.
    std::thread::sleep(super::SAVE_QUIET * 4);
    assert!(written().is_empty(), "the first write failed");
    ctl.flush_settings();
    assert_eq!(written(), vec![8.0], "tried again at the last flush");
}

/// verify-controller (CTL-1 at shutdown): a change queued after the last flush never starts a second writer that writes
/// an older copy over the flushed one; a newer one is still written.
#[test]
fn a_change_after_the_last_flush_never_writes_an_older_copy() {
    use orbiters_core::settings::Settings;
    let ctl = super::Controller::new(Settings::default());
    let with = |gb: f64| {
        let mut s = Settings::default();
        s.storage_limit_gb = gb;
        s
    };
    let written = || ctl.test_settings_writes.lock().unwrap().iter().map(|s| s.storage_limit_gb).collect::<Vec<_>>();
    ctl.queue_save(2, with(2.0));
    ctl.flush_settings();
    assert_eq!(written(), vec![2.0], "the flush wrote B");
    // A applied first (revision 1) and queued late, after the flush.
    ctl.queue_save(1, with(1.0));
    ctl.flush_settings();
    assert_eq!(written(), vec![2.0], "A is older than what is on disk");
    ctl.queue_save(3, with(3.0));
    assert_eq!(written(), vec![2.0, 3.0], "a newer change after the flush is written at once");
}

/// LIGHT-DESKTOP-9: the library is walked again when something changed, while recording, and every ten minutes;
/// the other 30 s turns ask only for the free space.
#[test]
fn the_library_is_walked_again_only_when_it_may_have_changed() {
    use std::time::{Duration, Instant};
    let mut sweep = super::StorageSweep::default();
    let dir = std::path::PathBuf::from("lib");
    let t0 = Instant::now();
    let m = 1u64;
    assert!(sweep.due(1, &dir, m, false, t0), "the first turn");
    assert!(!sweep.due(1, &dir, m, false, t0 + Duration::from_secs(30)), "nothing changed");
    assert!(sweep.due(2, &dir, m, false, t0 + Duration::from_secs(60)), "a session saved, trashed...");
    assert!(sweep.due(2, &dir, 2u64, false, t0 + Duration::from_secs(90)), "a folder added by hand");
    assert!(sweep.due(2, std::path::Path::new("other"), 2u64, false, t0 + Duration::from_secs(120)));
    assert!(sweep.due(2, std::path::Path::new("other"), 2u64, true, t0 + Duration::from_secs(150)), "recording");
    assert!(!sweep.due(2, std::path::Path::new("other"), 2u64, false, t0 + Duration::from_secs(180)));
    assert!(sweep.due(2, std::path::Path::new("other"), 2u64, false, t0 + Duration::from_secs(800)), "ten minutes");
}

/// verify-controller (LIGHT-DESKTOP-9): a session changed inside (its manifest rewritten, keyframes added), with the
/// library's own folder untouched, changes the fingerprint: the next 30 s turn walks the library, as before.
#[test]
fn a_change_inside_a_session_is_seen_on_the_next_turn() {
    use std::time::{Duration, SystemTime};
    let root = std::env::temp_dir().join(format!("orbiters-fingerprint-{}", uuid::Uuid::new_v4()));
    let session = root.join("Home 1");
    std::fs::create_dir_all(session.join("keyframes")).unwrap();
    std::fs::write(session.join("manifest.json"), b"{}").unwrap();
    let at = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + s);
    let touch = |p: &std::path::Path, s: u64| std::fs::File::options().write(true).open(p).unwrap().set_modified(at(s)).unwrap();
    touch(&session.join("manifest.json"), 0);
    let before = super::library_fingerprint(&root);
    assert_eq!(super::library_fingerprint(&root), before, "nothing changed");
    touch(&session.join("manifest.json"), 60);
    let after = super::library_fingerprint(&root);
    assert_ne!(after, before, "its manifest rewritten");
    let mut sweep = super::StorageSweep::default();
    let t0 = std::time::Instant::now();
    assert!(sweep.due(1, &root, before, false, t0));
    assert!(sweep.due(1, &root, after, false, t0 + Duration::from_secs(30)), "walked on the next turn");
    std::fs::remove_dir_all(root).ok();
}

/// CTL-11 c: an avatar change heard as an event invalidates the kit once (one epoch, the last avatar's), also with
/// two changes in one batch; a message given straight to `on_osc` still invalidates by itself.
#[test]
fn an_avatar_change_invalidates_the_kit_once() {
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    let epoch = || ctl.kit_epoch.lock().unwrap().clone();
    let start = epoch().0;
    ctl.on_osc_events(&mut vec![OscEvent::AvatarChanged { id: "avtr_a".into() }], clock::now_ns(), RECORD_PARAMETER);
    assert_eq!(epoch(), (start + 1, Some("avtr_a".into())));
    ctl.on_osc_events(&mut vec![OscEvent::AvatarChanged { id: "avtr_b".into() }, OscEvent::AvatarChanged { id: "avtr_c".into() }], clock::now_ns(), RECORD_PARAMETER);
    assert_eq!(epoch(), (start + 3, Some("avtr_c".into())), "one per change, the last avatar's");
    ctl.on_osc(vec![(AVATAR_CHANGE.to_string(), vec![OscValue::Text("avtr_d".into())])], clock::now_ns());
    assert_eq!(epoch(), (start + 4, Some("avtr_d".into())));
}

/// C-8: the keeper's answer about VRChat A's camera, arriving after the app followed VRChat B, is not shown for B;
/// one asked of B is.
#[test]
fn a_late_camera_answer_of_the_last_vrchat_is_not_shown() {
    use std::sync::atomic::Ordering;
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    let asked_a = ctl.camera_route.load(Ordering::Acquire);
    ctl.camera_route_changed();
    ctl.update(|s| s.camera_open_said = None);
    assert!(!ctl.apply_keeper_camera(asked_a, true));
    assert_eq!(ctl.view().camera_open_said, None);
    let asked_b = ctl.camera_route.load(Ordering::Acquire);
    assert!(ctl.apply_keeper_camera(asked_b, false));
    assert_eq!(ctl.view().camera_open_said, Some(false));
}

/// C-1: the reason of a recording with no keyframe is worked out without holding `snapshot` while it waits for
/// `osc_values`. A start holds `osc_values` and then takes `snapshot` (`start_segment`): here that start can take
/// the snapshot while the reason waits.
#[test]
fn the_no_keyframe_reason_never_holds_the_snapshot_while_it_waits_for_osc_values() {
    use std::time::{Duration, Instant};
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    let start = ctl.osc_values.lock().unwrap();
    let saving = {
        let ctl = ctl.clone();
        std::thread::spawn(move || ctl.no_strip_reason())
    };
    std::thread::sleep(Duration::from_millis(100));
    let until = Instant::now() + Duration::from_secs(20);
    let mut took = false;
    while !took && Instant::now() < until {
        took = ctl.snapshot.try_lock().is_ok();
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(start);
    saving.join().unwrap();
    assert!(took, "the start (holding osc_values) could take the snapshot while the reason was being worked out");
}

/// The publish-rate log says a minute's publishes once, with the busiest second, and nothing for a silent minute.
#[test]
fn the_publish_rate_is_said_once_a_minute() {
    let mut rate = PublishRate::default();
    let mut publishes = 100;
    // What was published before it first looked counts in the first second.
    assert_eq!(rate.second(1, publishes, 3), None);
    let mut lines = Vec::new();
    for second in 1..180u64 {
        // The first minute: one a second, and a burst of 25; the second: nothing; the third: two.
        publishes += match second {
            1..=59 if second == 30 => 25,
            1..=59 => 1,
            130 | 131 => 1,
            _ => 0,
        };
        lines.extend(rate.second(1, publishes, 3).map(|line| (second, line)));
    }
    assert_eq!(
        lines,
        [
            (59, "183 publishes in a minute, at most 100 in one second, to 3 readers".to_string()),
            (179, "2 publishes in a minute, at most 1 in one second, to 3 readers".to_string())
        ]
    );
}

/// N-friend-lag: VRChat's wrists come every frame; they are kept, and the state goes out for them at most 20 times a
/// second a hand, only while VRChat's camera is open in VR (the camera's tools read them then, and nothing else).
#[test]
fn vrchat_wrists_are_handed_out_only_while_its_camera_is_open_in_vr() {
    let mut s = Snapshot::new(Settings::default());
    // Far ahead of any time another test gave hand 1.
    let base = 9_000_000_000_000_000u64;
    let frame = 11_111_111u64;
    let mut handed = 0;
    for f in 0..90u64 {
        handed += super::wrist_said(&mut s, 1, [f as f32; 6], base + f * frame) as u32;
    }
    assert_eq!(handed, 0, "camera closed: nothing handed out");
    assert_eq!(s.vrchat_wrists[1], Some([89.0; 6]), "but the latest kept");
    assert_eq!(s.vrchat_wrists_ns[1], base + 89 * frame);
    s.camera_open_said = Some(true);
    for f in 90..180u64 {
        handed += super::wrist_said(&mut s, 1, [f as f32; 6], base + f * frame) as u32;
    }
    assert_eq!(handed, 0, "desktop mode (no SteamVR): the tools there do not read them");
    s.steamvr.running = true;
    for f in 180..270u64 {
        handed += super::wrist_said(&mut s, 1, [f as f32; 6], base + f * frame) as u32;
    }
    assert!((18..=20).contains(&handed), "{handed} in a second at 90 Hz");
}

/// The same through VRChat's OSC: a second of wrists with the camera closed publishes nothing.
#[test]
fn a_second_of_vrchat_wrists_publishes_nothing_with_its_camera_closed() {
    let ctl = Controller::new(Settings::default());
    let before = ctl.publishes.load(Ordering::Relaxed);
    for f in 0..90 {
        let pose = (0..6).map(|i| OscValue::Float((f * 6 + i) as f32)).collect();
        ctl.on_osc_events(&mut vec![OscEvent::Values { address: "/tracking/vrsystem/leftwrist/pose".into(), values: pose }], clock::now_ns(), RECORD_PARAMETER);
    }
    assert_eq!(ctl.publishes.load(Ordering::Relaxed), before);
    assert!(ctl.snapshot.lock().unwrap().vrchat_wrists[0].is_some());
}

/// A publish hands out a snapshot that shares every part with the one before, but those that changed; a part that
/// was written to and holds what it held is the same part still; the camera path is kept whole and shown thinned.
#[test]
fn a_publish_shares_what_did_not_change() {
    use orbiters_core::slice::Slice;
    let ctl = Controller::new(Settings::default());
    let first = ctl.view();
    let told = ctl.publishes();
    ctl.update(|s| s.n4n0.afk = true);
    let second = ctl.view();
    assert_eq!(ctl.publishes(), told + 1);
    assert!(!Arc::ptr_eq(&first, &second) && second.n4n0.afk && !first.n4n0.afk, "the state handed out before stays as it was");
    assert!(Slice::same(&first.settings, &second.settings) && Slice::same(&first.capture, &second.capture) && Slice::same(&first.vrchat.world, &second.vrchat.world));
    assert!(Slice::same(&first.n4n0.lines, &second.n4n0.lines));
    // Written to, with what they held: nothing to hand out (XCT-18), and the same parts again at the next change.
    let told = ctl.publishes();
    ctl.update(|s| {
        s.osc.listening = first.osc.listening;
        s.capture.trail.clear();
        s.steamvr.overlay = false;
        s.vrchat.world.players.clear();
        s.settings.walk_boost.strength = first.settings.walk_boost.strength;
    });
    assert!(Arc::ptr_eq(&second, &ctl.view()) && ctl.publishes() == told, "nothing changed: nothing published");
    ctl.update(|s| s.n4n0.afk = false);
    let third = ctl.view();
    for same in [
        Slice::same(&second.osc, &third.osc),
        Slice::same(&second.capture, &third.capture),
        Slice::same(&second.steamvr, &third.steamvr),
        Slice::same(&second.vrchat.world, &third.vrchat.world),
        Slice::same(&second.settings, &third.settings),
    ] {
        assert!(same);
    }
    // One that changed is its own, and only that one.
    ctl.update(|s| s.settings.walk_boost.strength = first.settings.walk_boost.strength + 0.25);
    let fourth = ctl.view();
    assert!(!Slice::same(&third.settings, &fourth.settings) && Slice::same(&third.osc, &fourth.osc));
    assert_eq!(third.settings.walk_boost.strength, first.settings.walk_boost.strength, "the settings handed out before did not change under their readers");
    // A long camera path: 1500 points at most are shown, the first and the newest part of it among them.
    let mut recording = (*fourth).clone();
    recording.capture.trail = (0..6000).map(|i| [i as f32, 0.0, 0.0]).collect();
    ctl.set_snapshot(recording);
    let shown = ctl.view().capture.trail.clone();
    assert_eq!(shown.len(), 1500);
    assert_eq!((shown[0], shown[1], shown[1499]), ([0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [5996.0, 0.0, 0.0]));
    assert_eq!(ctl.trail.lock().unwrap().len(), 6000, "the whole path stays with the controller");
}

use super::*;

#[cfg(windows)]
#[test]
fn osc_startup_does_not_claim_to_advertise_with_discovery_suppressed() {
    // Each run has its own environment. The receiver and HOST_INFO are real, only the multicast
    // destination and the source of browser events are replaced by our private loopback peer.
    use orbiters_core::osc;
    use std::net::{Ipv4Addr, UdpSocket};
    const CASE: &str = "ORBITERS_TEST_OSC_STARTUP";
    let Ok(case) = std::env::var(CASE) else {
        for case in ["test", "clean", "restored", "busy", "browser", "anew"] {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", "controller::tests::osc_startup_does_not_claim_to_advertise_with_discovery_suppressed", "--nocapture"])
                .env(CASE, case).env_remove("ORBITERS_VRCHAT_OSCQUERY_FILE");
            if case == "clean" { cmd.env_remove("ORBITERS_NO_NETWORK_LISTENING"); }
            else { cmd.env("ORBITERS_NO_NETWORK_LISTENING", "1"); }
            // The peer and the discovery port are this test's own, on loopback.
            cmd.env("ORBITERS_TEST_ON_NETWORK", "1");
            let run = cmd.output().unwrap();
            assert!(run.status.success() && String::from_utf8_lossy(&run.stdout).contains("OSC startup checked"),
                "{case}: {} {}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        }
        return;
    };
    let peer = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = peer.local_addr().unwrap();
    let busy_browser = (case == "browser").then(osc::test_hold_discovery_port);
    osc::test_discovery_peer(addr, busy_browser.as_ref().map_or((Ipv4Addr::LOCALHOST, 0).into(), |s| s.local_addr().unwrap()));
    if case == "busy" { osc::test_busy_port(Some(addr)); }
    if case == "test" {
        // Uninstalled builds and sandboxed installs must keep ORBITERS_NO_NETWORK_LISTENING.
        crate::installed_service_network(false);
        assert!(osc::no_network_listening());
        std::env::set_var("ORBITERS_VR_SANDBOX_ROOT", "1");
        crate::installed_service_network(true);
        assert!(osc::no_network_listening());
        std::env::remove_var("ORBITERS_VR_SANDBOX_ROOT");
    }
    if matches!(case.as_str(), "restored" | "busy" | "browser" | "anew") { crate::installed_service_network(true); }
    let mut settings = Settings::default();
    settings.osc.vrchat_port = addr.port();
    let ctl = Controller::new(settings);
    ctl.start_network();
    if case == "busy" {
        for _ in 0..2 {
            assert!(ctl.view().osc.error.is_some() && !ctl.view().osc.listening && !ctl.view().osc.advertising);
            ctl.keep_osc();
        }
        osc::test_busy_port(None);
        ctl.keep_osc();
    }
    let (receiver, query) = ctl.with_osc(|o| (o.local_osc_addr(), o.query_port)).unwrap();
    let mut buf = [0; 2048];
    // Batch 1227 round 7: VRChat's OSC on again with nothing heard. The service starts anew on other ports, so under another name (its
    // instance carries its OSC port): a goodbye for the old one, then the new one announced, and its HOST_INFO gives the new port.
    if case == "anew" {
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut heard = |until: &dyn Fn(&[u8]) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                if let Ok(n) = peer.recv(&mut buf) {
                    if until(&buf[..n]) { return true; }
                }
            }
            false
        };
        let has_port = |b: &[u8], port: u16| b.windows(2).any(|p| p == port.to_be_bytes());
        assert!(heard(&|b| has_port(b, receiver.port())), "the first announcement");
        ctl.osc_found_anew();
        let (again, query_again) = ctl.with_osc(|o| (o.local_osc_addr(), o.query_port)).unwrap();
        assert_ne!(again.port(), receiver.port(), "other ports, so another name");
        assert_eq!(ctl.view().osc.port, Some(again.port()));
        let old_name = format!("-{}", receiver.port());
        let new_name = format!("-{}", again.port());
        assert!(heard(&|b| String::from_utf8_lossy(b).contains(&old_name) && has_port(b, receiver.port())), "a goodbye for the old name");
        assert!(heard(&|b| String::from_utf8_lossy(b).contains(&new_name) && has_port(b, again.port())), "the new name announced");
        let body = osc::http_get((Ipv4Addr::LOCALHOST, query_again).into(), "/?HOST_INFO", Duration::from_secs(3)).unwrap();
        assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["OSC_PORT"], again.port());
        let _ = query;
        println!("OSC startup checked");
        return;
    }
    if let Some(busy) = busy_browser {
        ctl.keep_osc();
        assert!(ctl.with_osc(|o| o.listening() && !o.advertising()).unwrap());
        peer.set_read_timeout(Some(Duration::from_millis(450))).unwrap();
        assert!(peer.recv(&mut buf).is_err(), "no announcement while the discovery port is held");
        assert!(ctl.with_osc(|o| o.listening() && !o.advertising()).unwrap());
        // The OSC receiver stays up and receives packets while discovery is blocked.
        let ping = rosc::OscPacket::Message(rosc::OscMessage { addr: "/avatar/parameters/OrbitersRecord".into(), args: vec![rosc::OscType::Bool(false)] });
        peer.send_to(&rosc::encoder::encode(&ping).unwrap(), receiver).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline && ctl.with_osc(|o| o.last_received_ns()).flatten().is_none() {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(ctl.with_osc(|o| o.last_received_ns()).flatten().is_some());
        drop(busy);
        ctl.keep_osc();
        assert_eq!(ctl.with_osc(|o| (o.local_osc_addr(), o.query_port)), Some((receiver, query)));
    }
    assert!(receiver.ip().is_loopback() && ctl.view().osc.port == Some(receiver.port()));
    let body = osc::http_get((Ipv4Addr::LOCALHOST, query).into(), "/?HOST_INFO", Duration::from_secs(3)).unwrap();
    assert_eq!(serde_json::from_str::<serde_json::Value>(&body).unwrap()["OSC_PORT"], receiver.port());
    if case == "test" {
        peer.set_read_timeout(Some(Duration::from_millis(650))).unwrap();
        assert!(peer.recv(&mut buf).is_err());
        assert!(!ctl.with_osc(|o| o.advertising()).unwrap(), "the loopback receiver alone cannot announce itself");
    } else {
        peer.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        for (record, port) in [("_oscjson", query), ("_osc", receiver.port())] {
            let n = peer.recv(&mut buf).unwrap();
            assert!(String::from_utf8_lossy(&buf[..n]).contains(record));
            assert!(buf[..n].windows(2).any(|p| p == port.to_be_bytes()));
        }
        let packet = rosc::OscPacket::Message(rosc::OscMessage { addr: CAMERA_MODE.into(), args: vec![rosc::OscType::Int(1)] });
        peer.send_to(&rosc::encoder::encode(&packet).unwrap(), receiver).unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && (ctl.view().camera_open_said != Some(true) || !ctl.with_osc(|o| o.advertising()).unwrap()) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.view().camera_open_said, Some(true));
        assert!(ctl.with_osc(|o| o.advertising()).unwrap());

        // A sighting only counts once the watcher has checked the peer's HOST_INFO.
        let vrchat = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let query = vrchat.local_addr().unwrap();
        let reply = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut stream, _) = vrchat.accept().unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).unwrap();
            let body = osc::host_info("VRChat-Client-TEST", Ipv4Addr::LOCALHOST, addr.port()).to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        });
        ctl.with_osc(|o| o.saw(osc::Sighting::Found {
            name: "VRChat-Client-TEST".into(), addresses: vec![Ipv4Addr::LOCALHOST], port: query.port(),
        })).unwrap();
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline && ctl.with_osc(|o| o.vrchat_query()).flatten() != Some(query) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(ctl.with_osc(|o| o.vrchat_query()).flatten(), Some(query));
        reply.join().unwrap();
    }
    ctl.shutdown();
    println!("OSC startup checked {case}");
}

fn review_controller() -> (Shared, std::net::UdpSocket) {
    let socket=std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_millis(30))).unwrap();
    let mut settings=Settings::default();
    settings.osc.vrchat_port=socket.local_addr().unwrap().port();
    let ctl=Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.with_osc(|o|o.set_vrchat_query(Some(camera_tree())));
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(1)])],clock::now_ns());
    *ctl.test_commands.lock().unwrap()=Some(Vec::new());
    (ctl,socket)
}
fn review_dispatch_tree(record: Arc<AtomicBool>) -> std::net::SocketAddr {
    use std::io::{Read,Write};
    let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let addr=listener.local_addr().unwrap();
    std::thread::spawn(move || { for mut stream in listener.incoming().flatten() {
        let mut buf=[0u8;2048]; let n=stream.read(&mut buf).unwrap_or(0);
        let body=if String::from_utf8_lossy(&buf[..n]).starts_with("GET /avatar/parameters/N4N0/Capture/Record ") {
            format!(r#"{{"FULL_PATH":"/avatar/parameters/N4N0/Capture/Record","TYPE":"T","VALUE":[{}]}}"#,record.load(Ordering::Acquire))
        } else {r#"{"FULL_PATH":"/usercamera","CONTENTS":{"Mode":{"FULL_PATH":"/usercamera/Mode","TYPE":"i","VALUE":[1]}}}"#.into()};
        let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
    }}); addr
}
fn review_source() -> SourceSpec { SourceSpec::TestPattern {width:16,height:16,fps:1.,depth_every:4,frames:0} }

#[test]
fn review_world_rollover_sends_a_second_start_and_pause() {
    for paused in [false,true] {
        let (ctl,_socket)=review_controller();
        ctl.start_with(review_source(),false,false).unwrap();
        ctl.update(|s|s.capture.state=if paused {CaptureState::Paused} else {CaptureState::Recording});
        ctl.update(|s|s.vrchat.world.set(WorldState {in_world:true, world_id:Some("wrld_new".into()), world_name:Some("New world".into()), ..Default::default()}));
        ctl.start_segment(review_source(),false,false,0,true).unwrap();
        if paused { ctl.pause_capture(true).unwrap(); }
        let commands=ctl.test_commands.lock().unwrap();
        assert_eq!(commands.as_ref().unwrap().iter().filter(|c|matches!(c,WorkerCommand::Start(_))).count(),2);
        assert!(commands.as_ref().unwrap().iter().rev().find_map(|c|if let WorkerCommand::Start(start)=c {Some(start.world.as_ref().unwrap().id.as_deref())} else {None}).flatten()==Some("wrld_new"));
        if paused { assert!(matches!(commands.as_ref().unwrap().last(),Some(WorkerCommand::Pause))); }
        drop(commands);
        ctl.update(|s|s.capture.state=CaptureState::Idle);
        ctl.shutdown();
    }
}
#[test]
fn review_stop_cancels_taken_pending_start_at_thread_handoff() {
    let (ctl,_socket)=review_controller();
    ctl.update(|s|s.capture.state=CaptureState::Stopping);
    ctl.start_with(review_source(),false,false).unwrap();
    let pending=ctl.pending_start.lock().unwrap().take().unwrap();
    let barrier=Arc::new(std::sync::Barrier::new(2));
    let b=barrier.clone(); let c=ctl.clone();
    let thread=std::thread::spawn(move || {b.wait(); c.resume_pending(pending)});
    ctl.update(|s|s.capture.state=CaptureState::Idle);
    ctl.stop_capture(StopOf::Person).unwrap();
    barrier.wait();
    assert!(thread.join().unwrap().is_err());
    assert!(ctl.test_commands.lock().unwrap().as_ref().unwrap().is_empty());
    ctl.shutdown();
}
#[test]
fn review_avatar_action_cannot_start_but_can_stop() {
    let (ctl,_socket)=review_controller();
    let record=Arc::new(AtomicBool::new(true));
    ctl.with_osc(|o|o.set_vrchat_query(Some(review_dispatch_tree(record.clone()))));
    ctl.on_osc_events(&mut vec![OscEvent::Parameter {name:RECORD_PARAMETER.into(),value:OscValue::Bool(true)}],clock::now_ns(),RECORD_PARAMETER);
    actions_done(&ctl);
    assert!(ctl.test_commands.lock().unwrap().as_ref().unwrap().is_empty());
    ctl.take_notices();
    ctl.update(|s|s.capture.state=CaptureState::Recording);
    ctl.on_record_toggle(true);
    assert!(ctl.take_notices().is_empty(), "an echo during recording is not a new start");
    record.store(false,Ordering::Release);
    ctl.on_osc_events(&mut vec![OscEvent::Parameter {name:RECORD_PARAMETER.into(),value:OscValue::Bool(false)}],clock::now_ns(),RECORD_PARAMETER);
    actions_done(&ctl);
    assert!(ctl.test_commands.lock().unwrap().as_ref().unwrap().iter().any(|c|matches!(c,WorkerCommand::Stop)));
    ctl.update(|s|s.capture.state=CaptureState::Idle); ctl.shutdown();
}
#[test]
fn capture_reserves_an_active_video_stream_and_respects_the_final_camera_query() {
    let (ctl, socket) = review_controller();
    #[cfg(target_os = "macos")]
    ctl.test_camera_host(std::process::id());
    ctl.update(|s| s.settings.osc.drive_camera = false);
    let photo = [(CAMERA_MODE.into(), OscValue::Int(1)), (CAMERA_STREAMING.into(), OscValue::Bool(false))];
    assert!(ctl.acquire_camera_stream_status(STREAM_OWNER_VIDEO, &photo).switched);
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], clock::now_ns());
    ctl.start_with(SourceSpec::Spout { name: "VRCSender1".into(), extra: vec![] }, false, false).unwrap();
    assert!(ctl.camera_stream_owners.locked()[STREAM_OWNER_CAPTURE]);
    let started = received(&socket, Duration::from_millis(650));
    assert!(started.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))));
    ctl.release_camera_stream(STREAM_OWNER_VIDEO);
    assert!(received(&socket, Duration::from_millis(60)).is_empty());
    // The last received Mode is still the app's Stream echo. The game now answers Photo
    // on its live query. Stop must respect the newer choice, including the streaming flag.
    ctl.stop_capture(StopOf::Person).unwrap();
    ctl.on_worker_event(WorkerEvent::Stopped { session_dir: PathBuf::new(), manifest: Box::default(), reason: "stopped".into() });
    assert!(!ctl.camera_stream_owners.locked()[STREAM_OWNER_CAPTURE]);
    assert!(!received(&socket, Duration::from_millis(120)).iter().any(|(p, _)| p == CAMERA_MODE || p == CAMERA_STREAMING));
    assert_eq!(ctl.view().capture.state, CaptureState::Idle);
    ctl.shutdown();
}

/// The same state that says a recording is over says whether anything was saved of it, and why not.
#[test]
fn a_recording_without_a_keyframe_is_over_and_not_saved_at_once() {
    let ctl = super::Controller::new(orbiters_core::settings::Settings::default());
    for keyframes in [3, 0] {
        ctl.update(|s| {
            s.capture.state = CaptureState::Recording;
            s.capture.no_strip = None;
        });
        let mut manifest = Box::<orbiters_contracts::manifest::SessionManifest>::default();
        (manifest.stats.frames, manifest.stats.keyframes) = (40, keyframes);
        ctl.on_worker_event(WorkerEvent::Stopped { session_dir: PathBuf::new(), manifest, reason: "stopped".into() });
        let capture = ctl.view().capture.clone();
        assert_eq!((&capture.state, capture.saved, capture.no_strip.is_some()), (&CaptureState::Idle, keyframes > 0, keyframes == 0));
    }
    ctl.shutdown();
}

#[test]
fn review_photo_qr_stream_is_shared_and_restored() {
    let (ctl,socket)=review_controller();
    ctl.camera_qr(true);
    received_until(&socket,"the live reading's camera",|sent| sent.contains(&(CAMERA_MODE.into(),rosc::OscType::Int(2))) && sent.contains(&(CAMERA_STREAMING.into(),rosc::OscType::Bool(true))));
    assert!(ctl.avatar_before.lock().unwrap().is_none());
    ctl.open_stream_camera(&[(CAMERA_MODE.into(),OscValue::Int(2)),(CAMERA_STREAMING.into(),OscValue::Bool(true))]);
    ctl.camera_qr(false);
    assert!(received(&socket,Duration::from_millis(100)).is_empty());
    ctl.restore_camera();
    assert!(received(&socket,Duration::from_millis(200)).contains(&(CAMERA_MODE.into(),rosc::OscType::Int(1))));
    ctl.camera_qr(true);
    ctl.test_qr_events.lock().unwrap().as_ref().unwrap()(orbiters_n4n0::QrSeen::Code("https://example.com/".into()));
    assert!(matches!(ctl.view().camera_tools.qr,camera_tools::Qr::Found{..}));
    assert!(!ctl.camera_stream_owners.lock().unwrap()[1]);
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.camera_qr(true);
    assert_eq!(ctl.view().camera_tools.qr,camera_tools::Qr::NoStream);
    ctl.shutdown();
}
#[test]
fn review_visual_reopening_allows_stream_but_a_late_mode_echo_cannot_reopen_it() {
    let (ctl,socket)=review_controller();
    ctl.camera_mode_command(2);
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns());
    assert_eq!(ctl.view().camera_open_said,Some(true));
    assert!(!ctl.acquire_camera_stream(1,&[(CAMERA_MODE.into(),OscValue::Int(1))]));
    assert!(received(&socket,Duration::from_millis(50)).is_empty());
    ctl.update(|s|s.orbit.camera_panel_seen_ns=Some(clock::now_ns()));
    assert!(ctl.acquire_camera_stream(1,&[(CAMERA_MODE.into(),OscValue::Int(1))]));
    assert!(received(&socket,Duration::from_millis(50)).contains(&(CAMERA_MODE.into(),rosc::OscType::Int(2))));
    ctl.camera_qr(false); ctl.shutdown();
}

#[test]
fn review_stream_acquisition_cannot_write_mode_after_received_close() {
    let (ctl,socket)=review_controller();
    { let mut evidence=ctl.osc_values.lock().unwrap(); evidence.camera_received=Some(false); evidence.camera_closed_at=Some(clock::now_ns()); }
    assert!(!ctl.acquire_camera_stream(1,&[(CAMERA_MODE.into(),OscValue::Int(1))]));
    assert!(!ctl.camera_stream_owners.lock().unwrap()[1]);
    assert!(received(&socket,Duration::from_millis(100)).is_empty());
    ctl.shutdown();
}

/// Batch 1215: the camera's Links button reads once on a press (the camera's stream held for that read only), lists the links read and
/// opens nothing; a pick opens through the QR code's own way (`Qr::Found`, a new scan's number, the same check); a link that was not
/// read never opens; a read with no link is said; the camera closing puts the list away.
#[test]
fn the_links_button_reads_once_and_a_pick_opens_as_a_qr_code_s_link() {
    let (ctl, _socket) = review_controller();
    let wait = |ctl: &Shared, done: &dyn Fn(&camera_tools::Links) -> bool| {
        let began = std::time::Instant::now();
        while !done(&ctl.view().camera_tools.links) && began.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(10));
        }
        ctl.view().camera_tools.links.clone()
    };
    *ctl.test_links_read.lock().unwrap() = Some(Ok(crate::camera_links::Read { lines: vec!["Join us: discord.gg/".into(), "orbiters".into(), "Open 12.30 - v1.2".into(), "orbiters.cc".into()] }));
    let qr_before = ctl.view().camera_tools.qr_generation;
    ctl.camera_links(true);
    let links = wait(&ctl, &|l| matches!(l, camera_tools::Links::Found(_)));
    let camera_tools::Links::Found(found) = links else { panic!("no links: {links:?}") };
    assert_eq!(found.iter().map(|l| l.url.as_str()).collect::<Vec<_>>(), ["https://discord.gg/orbiters", "https://orbiters.cc"]);
    assert!(!ctl.camera_stream_owners.lock().unwrap()[STREAM_OWNER_LINKS], "the stream is held for the read only");
    assert_eq!(ctl.view().camera_tools.qr, camera_tools::Qr::Off, "nothing opens before a pick");
    assert!(!ctl.camera_link_open("https://evil.example/"), "a link that was not read never opens");
    assert!(ctl.camera_link_open("https://orbiters.cc"));
    let view = ctl.view();
    assert_eq!(view.camera_tools.qr, camera_tools::Qr::Found { url: "https://orbiters.cc".into() }, "opened as a code's link");
    assert!(view.camera_tools.qr_generation > qr_before, "as a new scan's, so the overlay opens it");
    assert_eq!(view.camera_tools.links, camera_tools::Links::Off);
    assert!(!ctl.camera_link_open("https://orbiters.cc"), "once");
    // No link in what was read: said.
    *ctl.test_links_read.lock().unwrap() = Some(Ok(crate::camera_links::Read { lines: vec!["Welcome to the club".into()] }));
    ctl.camera_links(true);
    assert_eq!(wait(&ctl, &|l| !matches!(l, camera_tools::Links::Reading)), camera_tools::Links::NoLink { lines: 1 });
    // Read again, then VRChat's camera closes: the list goes with it.
    *ctl.test_links_read.lock().unwrap() = Some(Ok(crate::camera_links::Read { lines: vec!["discord.gg/abc".into()] }));
    ctl.camera_links(true);
    assert!(matches!(wait(&ctl, &|l| matches!(l, camera_tools::Links::Found(_))), camera_tools::Links::Found(_)));
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], clock::now_ns());
    assert_eq!(ctl.view().camera_tools.links, camera_tools::Links::Off);
    ctl.camera_links(true);
    assert_eq!(ctl.view().camera_tools.links, camera_tools::Links::NoStream, "no camera: said, nothing read");
    ctl.shutdown();
}

/// Batch 1237 (the owner: "scan qrcode by taking pics ... look at the pic to read the qrcode and then delete it"): on an avatar without N4N0 the QR code
/// button takes a picture and leaves the camera's mode alone; a picture without a code stays and the scan goes on; one with a code ends it, its site is
/// offered and nothing opens by itself; the picture goes to the bin after its note, or stays when it is kept; stopped, or with the camera closed, no
/// picture is read.
#[cfg(windows)]
#[test]
fn a_code_is_read_from_the_pictures_taken_and_that_picture_goes_unless_kept() {
    use camera_tools::{ByPicture, Fate, Links, Qr};
    use picture_scan::tests::{name, picture, Place};
    camera_tools::TEST_PICTURES.set(true);
    let place = Place::new("controller");
    // The month the scan lists is today's.
    let month = place.pictures.join(&orbiters_core::now_local_for_names()[..7]);
    std::fs::create_dir_all(&month).unwrap();
    let (ctl, socket) = review_controller();
    *ctl.test_pictures.lock().unwrap() = Some((place.pictures.clone(), place.bin.clone()));
    ctl.update(|s| {
        s.worn_kit = Some(false);
        s.vrchat.world.set(WorldState { log_file: Some(place.log.clone()), ..Default::default() });
    });
    let wait = |what: &str, done: &dyn Fn(&camera_tools::Status) -> bool| {
        let began = std::time::Instant::now();
        while !done(&ctl.view().camera_tools) {
            assert!(began.elapsed() < Duration::from_secs(20), "{what}: {:?}", ctl.view().camera_tools);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    let take = |second: u32, text: Option<&str>| {
        let path = month.join(name(second));
        picture(text).save(&path).unwrap();
        place.say(&path);
        path
    };
    let fate = |tools: &camera_tools::Status| tools.picture.map(|p| p.fate);
    // What VRChat says of its camera follows what it is told.
    let mode = Arc::new(std::sync::atomic::AtomicI32::new(1));
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_of(mode.clone()))));
    let capture = ("/usercamera/Capture".to_string(), rosc::OscType::Bool(true));
    let stream = (CAMERA_MODE.to_string(), rosc::OscType::Int(2));
    // The live reading's own time, shorter than the person's two seconds.
    let live_first = Duration::from_millis(700);
    ctl.camera_picture_pace.lock().unwrap()[0] = live_first;
    let began = Instant::now();
    ctl.camera_qr(true);
    assert!(ctl.view().camera_tools.qr == Qr::Looking || began.elapsed() >= live_first, "live first");
    // The live reading as ever, and no picture unasked.
    let sent = received_until(&socket, "the stream", |sent| sent.contains(&stream) && sent.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))));
    assert!(!sent.contains(&capture), "no picture unasked: {sent:?}");
    wait("a picture asked for", &|t| t.qr == Qr::Pictures(ByPicture::Take));
    assert!(began.elapsed() >= live_first, "the live reading has its time alone");
    assert!(!received(&socket, Duration::from_millis(300)).contains(&capture), "asked for in words only");
    // A second press takes one: the camera is in Photo mode for it, and streams again once it was read.
    mode.store(2, Ordering::Release);
    ctl.camera_picture_take();
    let mut sent = received_until(&socket, "the picture", |sent| sent.contains(&capture));
    sent.extend(received(&socket, Duration::from_millis(600)));
    let at = |what: &(String, rosc::OscType)| sent.iter().position(|m| m == what);
    let photo = at(&(CAMERA_MODE.into(), rosc::OscType::Int(1))).unwrap_or_else(|| panic!("out of the stream: {sent:?}"));
    assert!(at(&capture).is_some_and(|taken| taken > photo), "the press takes one: {sent:?}");
    assert!(!sent.contains(&stream), "not back before its picture: {sent:?}");
    let without = take(1, None);
    wait("no code", &|t| t.qr == Qr::Pictures(ByPicture::NoCode));
    received_until(&socket, "the stream again", |sent| sent.contains(&stream));
    let with = take(2, Some("https://orbiters.cc/w/a"));
    wait("a code", &|t| matches!(t.links, Links::Found(_)));
    let view = ctl.view();
    assert_eq!(view.camera_tools.qr, Qr::Off, "the scan is over, and nothing opened");
    let Links::Found(links) = &view.camera_tools.links else { unreachable!() };
    assert_eq!((links[0].shown(), links[0].url.as_str()), ("orbiters.cc", "https://orbiters.cc/w/a"));
    // (Its note is looked at after the file: on a busy computer its time may be over by now.)
    assert!(with.exists() || fate(&ctl.view().camera_tools) != Some(Fate::Going), "not before its note was read");
    // Opened meanwhile: the picture goes all the same.
    assert!(ctl.camera_link_open("https://orbiters.cc/w/a"));
    wait("the bin", &|t| fate(t) == Some(Fate::InTheBin));
    assert!(!with.exists() && place.bin.join(name(2)).exists() && without.exists());
    // Another, kept.
    ctl.camera_qr(true);
    wait("the scan begun", &|t| t.qr_pictures);
    let kept = take(3, Some("https://orbiters.cc/w/b"));
    wait("a code", &|t| fate(t) == Some(Fate::Going));
    ctl.camera_picture_keep(ctl.view().camera_tools.picture.unwrap().id);
    std::thread::sleep(Duration::from_millis(800));
    assert!(kept.exists());
    assert_eq!(fate(&ctl.view().camera_tools), Some(Fate::Kept));
    // The live reading is first: its page is found, and a picture taken after is not read, so it stays.
    ctl.camera_qr(true);
    wait("a picture asked for", &|t| t.qr == Qr::Pictures(ByPicture::Take));
    ctl.test_qr_events.lock().unwrap().as_ref().unwrap()(orbiters_n4n0::QrSeen::Code("https://orbiters.cc/w/live".into()));
    assert!(matches!(ctl.view().camera_tools.qr, Qr::Found { .. }));
    let late = take(6, Some("https://orbiters.cc/w/live"));
    std::thread::sleep(Duration::from_millis(700));
    assert!(late.exists());
    assert_eq!(fate(&ctl.view().camera_tools), Some(Fate::Kept), "the one before it");
    // Stopped, then with the camera closed: what is taken after is not read.
    for close in [false, true] {
        ctl.camera_qr(true);
        wait("the scan begun", &|t| t.qr_pictures);
        if close {
            ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], clock::now_ns());
        } else {
            ctl.camera_qr(false);
        }
        let after = take(4 + u32::from(close), Some("https://orbiters.cc/w/c"));
        std::thread::sleep(Duration::from_millis(700));
        assert!(after.exists());
        assert_eq!(ctl.view().camera_tools.qr, Qr::Off);
        assert_ne!(fate(&ctl.view().camera_tools), Some(Fate::Going));
    }
    ctl.shutdown();
}

/// A picture asked for while the person's own choice is Stream mode, and none comes: Photo mode is only for that picture, and their stream is as it was.
/// (Windows: on a Mac no scan takes a picture, `pictures_are_read_only_for_an_avatar_without_n4n0`, so the stream is never left for one.)
#[cfg(windows)]
#[test]
fn a_picture_for_the_scan_gives_the_person_s_stream_back() {
    use picture_scan::tests::Place;
    camera_tools::TEST_PICTURES.set(true);
    let place = Place::new("stream");
    let (ctl, socket) = review_controller();
    *ctl.test_pictures.lock().unwrap() = Some((place.pictures.clone(), place.bin.clone()));
    // The picture never comes: its time is shorter than the person's.
    ctl.camera_picture_pace.lock().unwrap()[1] = Duration::from_millis(600);
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_at(2))));
    ctl.update(|s| {
        s.worn_kit = Some(false);
        s.vrchat.world.set(WorldState { log_file: Some(place.log.clone()), ..Default::default() });
    });
    ctl.camera_qr(true);
    let until = Instant::now() + Duration::from_secs(20);
    while !ctl.view().camera_tools.qr_pictures {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(10));
    }
    received(&socket, Duration::from_millis(300));
    ctl.camera_picture_take();
    let modes = |sent: &[(String, rosc::OscType)]| -> Vec<i32> {
        sent.iter().filter_map(|(path, v)| match v { rosc::OscType::Int(m) if path == CAMERA_MODE => Some(*m), _ => None }).collect()
    };
    let mut sent = received_until(&socket, "the camera back", |sent| modes(sent).len() >= 3);
    // It can be asked for again.
    let until = Instant::now() + Duration::from_secs(20);
    while ctl.view().camera_tools.qr != camera_tools::Qr::Pictures(camera_tools::ByPicture::Take) {
        assert!(Instant::now() < until, "{:?}", ctl.view().camera_tools.qr);
        std::thread::sleep(Duration::from_millis(10));
    }
    sent.extend(received(&socket, Duration::from_millis(600)));
    // Stream mode as it was before the scan, Photo mode for the picture, and back.
    assert_eq!(modes(&sent), [2, 1, 2]);
    ctl.shutdown();
}

/// Held back (2026-12-25): as released, an avatar without N4N0 has the QR code button as before batch 1237. The camera is read live, no picture is asked
/// for, taken or read, and a second press stops the scan.
#[test]
fn a_code_is_read_live_only_while_reading_pictures_is_held_back() {
    use camera_tools::Qr;
    use picture_scan::tests::Place;
    let place = Place::new("held");
    let (ctl, socket) = review_controller();
    *ctl.test_pictures.lock().unwrap() = Some((place.pictures.clone(), place.bin.clone()));
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_at(1))));
    ctl.update(|s| {
        s.worn_kit = Some(false);
        s.vrchat.world.set(WorldState { log_file: Some(place.log.clone()), ..Default::default() });
    });
    let live_first = Duration::from_millis(100);
    ctl.camera_picture_pace.lock().unwrap()[0] = live_first;
    ctl.camera_qr(true);
    // Longer than the live reading is alone for with pictures on, then than a picture asked for takes to be.
    std::thread::sleep(live_first + Duration::from_millis(500));
    ctl.camera_picture_take();
    let mut sent = received_until(&socket, "the live reading", |sent| sent.contains(&(CAMERA_MODE.into(), rosc::OscType::Int(2))));
    sent.extend(received(&socket, Duration::from_millis(1000)));
    assert!(!sent.iter().any(|(path, _)| path == "/usercamera/Capture"), "no picture is taken: {sent:?}");
    let tools = ctl.view().camera_tools.clone();
    assert_eq!((tools.qr, tools.qr_pictures, tools.picture), (Qr::Looking, false, None));
    ctl.camera_qr(false);
    assert_eq!(ctl.view().camera_tools.qr, Qr::Off);
    ctl.shutdown();
}

/// With N4N0 on the avatar, while it is not known, or while something records, only the camera's stream is read, as before.
#[test]
fn pictures_are_read_only_for_an_avatar_without_n4n0() {
    camera_tools::TEST_PICTURES.set(true);
    let mut snap = Snapshot::new(Settings::default());
    for (kit, by) in [(None, false), (Some(true), false), (Some(false), cfg!(windows))] {
        snap.worn_kit = kit;
        assert_eq!(camera_tools::by_pictures(&snap), by, "{kit:?}");
    }
    snap.capture.state = CaptureState::Recording;
    assert!(!camera_tools::by_pictures(&snap));
}

#[test]
fn review_qr_close_and_cancel_restore_without_reopening_or_a_late_stream_toggle() {
    let (ctl,socket)=review_controller();
    ctl.camera_qr(true);
    received(&socket,Duration::from_millis(30));
    // The receive/publish interval: restoration must honor a received close already.
    { let mut evidence=ctl.osc_values.lock().unwrap(); evidence.camera_received=Some(false); evidence.camera_closed_at=Some(clock::now_ns()); }
    ctl.camera_qr(false);
    let sent=received(&socket,Duration::from_millis(550));
    assert!(!sent.iter().any(|(p,v)| p==CAMERA_MODE && *v!=rosc::OscType::Int(0)));
    assert!(!sent.contains(&(CAMERA_STREAMING.into(),rosc::OscType::Bool(true))));
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(1)])],clock::now_ns());
    ctl.camera_qr(true);
    received(&socket,Duration::from_millis(30));
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    let sent=received(&socket,Duration::from_millis(550));
    assert_eq!(ctl.view().camera_tools.qr,camera_tools::Qr::Off);
    assert!(!ctl.camera_stream_owners.lock().unwrap()[1]);
    assert!(!sent.iter().any(|(p,v)| p==CAMERA_MODE && *v!=rosc::OscType::Int(0)));
    assert!(!sent.contains(&(CAMERA_STREAMING.into(),rosc::OscType::Bool(true))));
    ctl.shutdown();
}

#[test]
fn review_camera_bootstrap_cannot_publish_across_reconnection() {
    let (ctl,_socket)=review_controller();
    let old=ctl.osc_generation.load(Ordering::Acquire);
    let route=ctl.camera_route.load(Ordering::Acquire);
    let release=Arc::new(std::sync::Barrier::new(2));
    let b=release.clone(); let c=ctl.clone();
    let response=std::thread::spawn(move || {b.wait(); c.apply_camera_seed(old,route,true)});
    ctl.start_osc_with(false);
    release.wait();
    response.join().unwrap();
    assert_eq!(ctl.view().camera_open_said,None);
    ctl.apply_camera_seed(ctl.osc_generation.load(Ordering::Acquire),ctl.camera_route.load(Ordering::Acquire),false);
    assert_eq!(ctl.view().camera_open_said,Some(false));
    ctl.shutdown();
}

/// verify-controller (C-8): the OSC start's camera seed asked of VRChat A, answering after the app followed VRChat B
/// within the same OSC connection, is not shown for B.
#[test]
fn the_start_seed_of_one_vrchat_is_not_shown_for_the_next() {
    let (ctl,_socket)=review_controller();
    let generation=ctl.osc_generation.load(Ordering::Acquire);
    let asked_a=ctl.camera_route.load(Ordering::Acquire);
    // The app follows another VRChat: same connection, a new route.
    ctl.camera_route_changed();
    ctl.update(|s| s.camera_open_said=None);
    assert!(!ctl.apply_camera_seed(generation,asked_a,true));
    assert_eq!(ctl.view().camera_open_said,None);
    ctl.shutdown();
}

#[test]
fn review_duplicate_and_delayed_mode_echoes_are_not_open_evidence() {
    let (ctl,_socket)=review_controller();
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.camera_mode_command(2);
    for offset in [0,1,3_000_000_000] {
        ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns()+offset);
        assert_eq!(ctl.view().camera_open_said,Some(false));
    }
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns());
    assert_eq!(ctl.view().camera_open_said,Some(true));
    assert_eq!(ctl.osc_values.lock().unwrap().camera_received,Some(false));
    ctl.camera_mode_command(1);
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns());
    assert_eq!(ctl.osc_values.lock().unwrap().camera_received,Some(false));
    ctl.start_osc_with(false);
    assert!(ctl.osc_values.lock().unwrap().camera_commanded.is_empty());
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns());
    assert_eq!(ctl.osc_values.lock().unwrap().camera_received,Some(true));
    ctl.shutdown();
}
/// A VRChat of the roster, as the watcher reads it from its log.
fn vrchat_run(pid: u32, profile: u32, osc_in: u16, driver: crate::roster::Driver, account: &str, world: &str) -> crate::roster::VrchatRun {
    crate::roster::VrchatRun {
        pid,
        started_ns: orbiters_booster::vrchat::BornNs::of_ns(u64::from(pid)),
        profile,
        profile_known: true,
        log: None,
        osc_in,
        query: None,
        account: Some((format!("usr_{account}"), account.to_string())),
        account_sure: true,
        log_sure: true,
        signed_out: false,
        one_profile: true,
        world: Some(world.to_string()),
        travels: Default::default(),
        desktop: Some(true),
        camera: None,
        driver,
    }
}

/// A datagram VRChat sends when its camera opens or closes.
fn mode_datagram(mode: i32) -> Vec<u8> {
    rosc::encoder::encode(&rosc::OscPacket::Message(rosc::OscMessage { addr: CAMERA_MODE.into(), args: vec![rosc::OscType::Int(mode)] })).unwrap()
}

/// The owner's case, 2026-11-15 13:48 (logs7/two-vrchats.png): his own VRChat (desktop, NEON HARBOR) beside the world
/// agent's (profile 1, held by no session after the update, its camera closed). A picture in his worked at 13:48:10 and
/// put his camera back in Stream mode (the app wrote Mode 2); at 13:48:56 VRChat's menu closed the camera and he opened
/// it again in Stream mode; the next picture said "Open VRChat's camera first". Now: his VRChat is the target, the agent's
/// datagrams never reach the app, and his camera opened again is the proof a picture needs.
#[test]
fn his_camera_opened_again_after_a_picture_is_proof_beside_an_agent_s_closed_one() {
    use crate::roster::{takes_datagram, Driver};
    let (ctl, _socket) = review_controller();
    ctl.sides.set_roster(vec![vrchat_run(8244, 1, 9010, Driver::Left, "Orbiters", "Paper Theater"), vrchat_run(37076, 0, 9000, Driver::Person, "junowave", "NEON HARBOR")]);
    ctl.follow_target();
    ctl.publish_runs();
    assert_eq!(ctl.sides.target().map(|t| t.pid), Some(37076), "his own, never the one the add-on left");
    assert_eq!(ctl.sides.app_pid(&[8244, 37076]), Some(37076));
    let shown = ctl.view().vrchat.runs.clone();
    assert_eq!(shown.len(), 2);
    assert!(shown.iter().any(|r| r.pid == 37076 && r.target && r.driver == crate::state::VrchatDriverShown::Person));
    assert!(shown.iter().any(|r| r.pid == 8244 && !r.target && r.driver == crate::state::VrchatDriverShown::Left));
    let t0 = clock::now_ns();
    // He opens the camera in Stream mode: proof.
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], t0);
    assert!(ctl.require_live_camera().is_ok());
    // The picture puts it back: the app writes Mode 2, VRChat echoes it.
    ctl.camera_mode_command(2);
    let written = clock::now_ns();
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], written + 1_000_000);
    // The agent's VRChat says its camera is closed: dropped, kept as its own.
    assert!(!takes_datagram(&ctl.sides, Some(8244), Some(37076), &mode_datagram(0)));
    assert_eq!(ctl.sides.camera_heard(8244).map(|h| h.0), Some(false));
    assert!(takes_datagram(&ctl.sides, Some(37076), Some(37076), &mode_datagram(0)), "his own is heard");
    // VRChat's menu closes his camera, then he opens it again in Stream mode.
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], written + 46_000_000_000);
    assert!(ctl.require_live_camera().is_err());
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], written + 60_000_000_000);
    assert_eq!(ctl.view().camera_open_said, Some(true));
    assert!(ctl.require_live_camera().is_ok(), "his camera opened again is his proof");
    // An echo of the app's own write, a moment after it, is still never proof.
    ctl.camera_mode_command(2);
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], clock::now_ns());
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], clock::now_ns());
    assert!(ctl.require_live_camera().is_err());
    ctl.shutdown();
}

/// The reverse: the person chose an agent's VRChat (its camera open) while their own has its camera closed. The
/// target's camera is what counts, their own VRChat's datagrams are dropped, and the notice names the VRChat.
#[test]
fn a_chosen_agent_s_vrchat_is_followed_and_the_persons_closed_camera_does_not_count() {
    use crate::roster::{takes_datagram, Driver};
    let (ctl, _socket) = review_controller();
    let session = "p1-3f2a9c0d1e2f".to_string();
    ctl.sides.set_roster(vec![vrchat_run(8244, 1, 9010, Driver::Session(session.clone()), "Orbiters", "Paper Theater"), vrchat_run(37076, 0, 9000, Driver::Person, "junowave", "NEON HARBOR")]);
    ctl.follow_target();
    // The session's camera opens while it is not followed: heard and kept.
    assert!(!takes_datagram(&ctl.sides, Some(8244), Some(37076), &mode_datagram(2)));
    ctl.choose_vrchat(Some(8244)).unwrap();
    assert_eq!(ctl.sides.target().map(|t| t.pid), Some(8244));
    assert_eq!(ctl.sides.chosen(), Some(8244));
    assert_eq!(ctl.view().camera_open_said, Some(true));
    assert!(ctl.require_live_camera().is_ok(), "its camera, heard while it was not followed");
    // His own closes its camera: not the target's.
    assert!(!takes_datagram(&ctl.sides, Some(37076), Some(8244), &mode_datagram(0)));
    assert!(ctl.require_live_camera().is_ok());
    let shown = ctl.view().vrchat.runs.clone();
    assert!(shown.iter().any(|r| r.pid == 8244 && r.target && r.chosen && r.driver == crate::state::VrchatDriverShown::Agent { session: "p1-3f2a…".into() }));
    // Back to his own: its camera closed, said as his, by name.
    ctl.choose_vrchat(None).unwrap();
    assert_eq!(ctl.sides.target().map(|t| t.pid), Some(37076));
    assert_eq!(ctl.sides.chosen(), None);
    assert_eq!(ctl.view().camera_open_said, Some(false));
    assert!(ctl.require_live_camera().is_err());
    orbiters_i18n::in_language(orbiters_i18n::Language::En, || assert_eq!(ctl.camera_first(), "Open the camera in junowave's VRChat first"));
    // No switch during a recording.
    ctl.update(|s| s.capture.state = CaptureState::Recording);
    assert!(ctl.choose_vrchat(Some(8244)).is_err());
    assert_eq!(ctl.sides.target().map(|t| t.pid), Some(37076));
    ctl.update(|s| s.capture.state = CaptureState::Idle);
    // The chosen one going away gives the default back.
    ctl.choose_vrchat(Some(8244)).unwrap();
    ctl.sides.set_roster(vec![vrchat_run(37076, 0, 9000, Driver::Person, "junowave", "NEON HARBOR")]);
    assert_eq!(ctl.sides.target().map(|t| t.pid), Some(37076));
    ctl.shutdown();
}

/// One VRChat: nothing new is shown, every datagram is taken as before, and the notice is the one of before.
#[test]
fn with_one_vrchat_nothing_changes() {
    use crate::roster::Driver;
    let (ctl, _socket) = review_controller();
    ctl.sides.set_roster(vec![vrchat_run(37076, 0, 9000, Driver::Person, "junowave", "NEON HARBOR")]);
    ctl.follow_target();
    ctl.publish_runs();
    assert_eq!(ctl.view().vrchat.runs.len(), 1);
    assert!(ctl.view().vrchat.several_target().is_none(), "nothing to choose, nothing said");
    orbiters_i18n::in_language(orbiters_i18n::Language::En, || assert_eq!(ctl.camera_first(), "Open VRChat's camera first"));
    let filter = crate::roster::datagram_filter(ctl.sides.clone());
    assert!(filter(std::net::SocketAddr::from(([127, 0, 0, 1], 50000)), &mode_datagram(0)), "every datagram, as before");
    assert_eq!(ctl.sides.app_pid(&[37076]), Some(37076));
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], clock::now_ns());
    assert!(ctl.require_live_camera().is_ok());
    ctl.shutdown();
}

#[test]
fn a_first_3d_picture_reaches_the_worker_on_fresh_settings() {
    let (ctl, _socket) = review_controller();
    // The picture start used by both World and People. The controller runs
    // normally up to the mock worker and a loopback camera.
    ctl.start_capture_owned(CapturePurpose::Short, || {}, || {}).unwrap();
    assert_eq!(ctl.test_commands.lock().unwrap().as_ref().unwrap().iter()
        .filter(|cmd| matches!(cmd, WorkerCommand::Start(_))).count(), 1);
    ctl.update(|s| s.capture.state = CaptureState::Idle);
    ctl.shutdown();
}

/// Batch 1228, a user: "if opening orbiters after vrchat, the additional camera menu does not appear". The app knew VRChat's camera closed (its
/// tree said so when the app found it, VRChat already running) and never asked again; VRChat's notification of the opening never came. The
/// keeper asks VRChat's tree in both states: the opening is learnt within its next turn, whichever started first.
#[test]
fn camera_keeper_reads_a_missed_opening_from_the_camera_tree() {
    let (ctl, _socket) = review_controller();
    ctl.update(|s| s.vrchat.running = true);
    // The app started after VRChat, with its camera closed: the tree is all it has, and says closed.
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_at(0))));
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(false));
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(false), "asked again, still closed");
    // The person opens VRChat's camera; no Mode reaches the app.
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_at(1))));
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(true), "the opening is learnt from VRChat's tree");
    assert_ne!(ctl.osc_values.lock().unwrap().camera_received, Some(true), "shown, never proof for a recording");
    // Closed again by a Mode message, then a Mode the app wrote itself sits in VRChat's tree with the camera closed: not an opening.
    ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], clock::now_ns());
    assert_eq!(ctl.view().camera_open_said, Some(false));
    ctl.osc_values.lock().unwrap().camera_commanded.insert(STREAM_MODE, clock::now_ns());
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree_at(STREAM_MODE))));
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(false), "a written Mode is no opening");
    ctl.shutdown();
}

/// Batch 1228 audit: `/usercamera/Pose` comes only as VRChat's camera moves. Started after VRChat, with its camera open and still,
/// the app learns where the camera is from VRChat's tree (the keeper, as for the camera's Mode); a pose received after the question
/// wins over the tree's answer, and the zeros of a camera never out are no pose.
#[test]
fn camera_pose_is_read_from_the_tree_when_none_came() {
    use super::burst::{floats, POSE};
    use super::capture_ctl::usable_camera_pose;
    let pose = |v: f32| (0..6).map(|i| OscValue::Float(v + i as f32)).collect::<Vec<_>>();
    let latest = |ctl: &Shared| ctl.osc_values.lock().unwrap().latest.get(POSE).map(|(v, _)| floats(v));
    let (ctl, _socket) = review_controller();
    ctl.update(|s| s.vrchat.running = true);
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_pose_tree([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]))));
    assert_eq!(latest(&ctl), None, "no pose came over OSC");
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(true));
    assert_eq!(latest(&ctl), Some(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), "the keeper read the still camera's pose from the tree");
    let asked = clock::now_ns();
    ctl.on_osc(vec![(POSE.into(), pose(10.0))], clock::now_ns());
    assert!(ctl.take_camera_pose(Some(pose(1.0)), asked, "a test"));
    assert_eq!(latest(&ctl), Some(floats(&pose(10.0))), "a pose received since the question wins");
    assert!(!usable_camera_pose(&pose(0.0).iter().map(|_| OscValue::Float(0.0)).collect::<Vec<_>>()), "zeros: a camera never out");
    assert!(!usable_camera_pose(&pose(1.0)[..5]));
    ctl.shutdown();
}

/// Batch 1235: a tree with the camera open and zeros for its place tells nothing: the tools ask for the camera to be moved, until its pose comes.
#[test]
fn a_camera_with_no_known_place_is_said_so_until_it_moves() {
    use super::burst::POSE;
    let (ctl, _socket) = review_controller();
    ctl.update(|s| s.vrchat.running = true);
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_pose_tree([0.0; 6]))));
    ctl.follow_worn_kit();
    assert_eq!(ctl.view().camera_open_said, Some(true));
    assert!(ctl.view().camera_place_unknown, "open, and nothing tells where");
    ctl.on_osc(vec![(POSE.into(), (1..7).map(|i| OscValue::Float(i as f32)).collect())], clock::now_ns());
    ctl.follow_worn_kit();
    assert!(!ctl.view().camera_place_unknown, "it moved");
    ctl.shutdown();
}

/// VRChat's tree for [`camera_pose_is_read_from_the_tree_when_none_came`]: its camera open (Mode 1) at `pose`, by path.
fn camera_pose_tree(pose: [f32; 6]) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
            let node = serde_json::json!({"FULL_PATH":"/usercamera/Pose","TYPE":"ffffff","VALUE":pose});
            let body = if line.contains("/usercamera/Pose") { node } else {
                serde_json::json!({"FULL_PATH":"/usercamera","CONTENTS":{"Mode":{"FULL_PATH":"/usercamera/Mode","TYPE":"i","VALUE":[1]},"Pose":node}})
            }.to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        }
    });
    addr
}

#[test]
fn camera_query_repairs_a_missed_close_but_never_a_newer_opening() {
    let ctl = Controller::new(Settings::default());
    let route = ctl.camera_route.load(std::sync::atomic::Ordering::Acquire);
    let open = || ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(1)])], clock::now_ns());
    open();
    let stale = clock::now_ns();
    open();
    ctl.reconcile_camera_close(route, stale);
    assert_eq!(ctl.view().camera_open_said, Some(true));
    ctl.reconcile_camera_close(route + 1, clock::now_ns());
    assert_eq!(ctl.view().camera_open_said, Some(true));
    ctl.update(|s| s.orbit.camera_panel_seen_ns = Some(1));
    ctl.reconcile_camera_close(route, clock::now_ns());
    assert_eq!(ctl.view().camera_open_said, Some(false));
    assert!(ctl.view().orbit.camera_panel_seen_ns.is_none());
    assert!(ctl.osc_values.lock().unwrap().camera_closed_at.is_some());
    open();
    assert_eq!(ctl.view().camera_open_said, Some(true));
}

#[test]
fn camera_mode_is_published_on_receive_and_unknown_cannot_record() {
    let ctl = Controller::new(Settings::default());
    assert!(ctl.require_live_camera().is_err());
    assert!(ctl.start_capture_from(crate::ipc::RecordingOrigin::OtherUi).is_err());
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(1)])],clock::now_ns());
    assert_eq!(ctl.view().camera_open_said,Some(true));
    assert!(ctl.require_live_camera().is_err(), "cached received Mode without a fresh query cannot authorize recording");
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    assert_eq!(ctl.view().camera_open_said,Some(false));
    assert!(ctl.stop_capture(StopOf::Person).is_ok());
    assert!(!ctl.view().live_recording_running());
}

#[test]
fn query_seed_and_an_app_written_mode_do_not_authorize_recording() {
    let stand_in=std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut settings=Settings::default();
    settings.osc.vrchat_port=stand_in.local_addr().unwrap().port();
    let ctl=Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree())));
    ctl.update(|s| s.camera_open_said=Some(true));
    assert!(ctl.require_live_camera().is_err(), "a query seed alone is not proof");
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.camera_mode_command(2);
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(2)])],clock::now_ns());
    assert_eq!(ctl.view().camera_open_said,Some(false));
    assert!(ctl.require_live_camera().is_err(), "the app's Mode echo is not proof");
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(1)])],clock::now_ns());
    assert!(ctl.require_live_camera().is_ok());
    ctl.shutdown();
}

#[test]
fn a_miss_of_vrchats_tree_keeps_the_kit_known_and_says_nothing_until_it_lasts() {
    let ctl=Controller::new(Settings::default());
    ctl.on_osc(vec![(AVATAR_CHANGE.into(),vec![OscValue::Text("avtr_kit".into())])],clock::now_ns());
    let with_kit = vec![(format!("{PARAMETERS_PREFIX}{}", orbiters_core::osc::RECORD_PARAMETER), OscValue::Bool(false))];
    ctl.observe_worn_kit(true, || Some(with_kit.clone()));
    assert_eq!(ctl.view().worn_kit, Some(true));
    // VRChat loads a world: no answer. The kit stays known; the camera's tools do not go grey.
    ctl.observe_worn_kit(true, || None);
    assert_eq!(ctl.view().worn_kit, Some(true));
    // "No kit" is kept as well: a miss never offers or takes away the demo avatar.
    let without = vec![(format!("{PARAMETERS_PREFIX}Other"), OscValue::Bool(false))];
    ctl.observe_worn_kit(true, || Some(without));
    assert_eq!(ctl.view().worn_kit, Some(false));
    ctl.observe_worn_kit(true, || None);
    assert_eq!(ctl.view().worn_kit, Some(false));
    // VRChat gone: nothing is known.
    ctl.observe_worn_kit(false, || panic!("not asked"));
    assert_eq!(ctl.view().worn_kit, None);
    ctl.shutdown();
}

#[test]
fn misses_of_vrchats_tree_are_one_streak_said_once() {
    let stand_in = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = stand_in.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    let addr = stand_in.local_addr().unwrap();
    ctl.with_osc(|o| o.set_vrchat_query(Some(addr))).unwrap();
    let start = Instant::now();
    let miss = |s: u64| ctl.read_vrchat_avatar_tree(start + Duration::from_secs(s), |_| Err(std::io::Error::from(std::io::ErrorKind::TimedOut).into()));
    // A world load: 20 s of misses, each a miss (None), none said; then an answer ends it quietly.
    for s in (0..20).step_by(2) {
        assert_eq!(miss(s), (Some(Some(addr)), None));
    }
    assert_eq!(ctl.osc_misses.locked().count(), 10);
    let (_, tree) = ctl.read_vrchat_avatar_tree(start + Duration::from_secs(20), |_| Ok(Vec::new()));
    assert_eq!(tree, Some(Vec::new()));
    assert_eq!(ctl.osc_misses.locked().count(), 0);
    // A stuck VRChat: the streak lasts past the minute, and is said once (the streak test checks the timing).
    for s in (100..200).step_by(2) {
        miss(s);
    }
    assert_eq!(ctl.osc_misses.locked().count(), 50);
    // VRChat answers 404 for its avatar tree (batch 1214, production 489): an answer, the streak ends, nothing is
    // said; what was known of the avatar stays (None, as for a miss).
    let no_tree = || Err(orbiters_core::app_log::fault(orbiters_core::osc::NO_AVATAR_TREE, Some(404), "HTTP status 404"));
    assert_eq!(ctl.read_vrchat_avatar_tree(start + Duration::from_secs(201), |_| no_tree()), (Some(Some(addr)), None));
    assert_eq!(ctl.osc_misses.locked().count(), 0);
    for s in (202..300).step_by(2) {
        ctl.read_vrchat_avatar_tree(start + Duration::from_secs(s), |_| no_tree());
    }
    assert_eq!(ctl.osc_misses.locked().count(), 0, "a minute of 404 is no streak");
    miss(300);
    assert_eq!(ctl.osc_misses.locked().count(), 1);
    // Its OSCQuery gone: the streak is over.
    ctl.with_osc(|o| o.set_vrchat_query(None)).unwrap();
    assert_eq!(ctl.read_vrchat_avatar_tree(start + Duration::from_secs(400), |_| panic!("nothing to ask")), (Some(None), Some(Vec::new())));
    assert_eq!(ctl.osc_misses.locked().count(), 0);
    ctl.shutdown();
}

#[test]
fn a_kit_lookup_cannot_cross_an_avatar_change() {
    let ctl=Controller::new(Settings::default());
    let old=ctl.kit_epoch.lock().unwrap().clone();
    ctl.on_osc(vec![(AVATAR_CHANGE.into(),vec![OscValue::Text("avtr_first".into())])],clock::now_ns());
    assert!(!ctl.apply_kit_observation(&old,Some(true),None));
    assert_eq!(ctl.view().worn_kit,None);
    let first=ctl.kit_epoch.lock().unwrap().clone();
    assert!(ctl.apply_kit_observation(&first,Some(false),None));
    assert_eq!(ctl.view().worn_kit,Some(false));
    ctl.invalidate_kit(Some("avtr_second".into()));
    let second=ctl.kit_epoch.lock().unwrap().clone();
    assert!(!ctl.apply_kit_observation(&first,Some(true),None));
    assert!(!ctl.apply_kit_observation(&second,Some(true),None), "new avatar payload has not arrived yet");
    assert_eq!(ctl.view().worn_kit,None);
    ctl.on_osc(vec![(AVATAR_CHANGE.into(),vec![OscValue::Text("avtr_second".into())])],clock::now_ns());
    let second=ctl.kit_epoch.lock().unwrap().clone();
    assert!(ctl.apply_kit_observation(&second,Some(true),None));
    assert_eq!(ctl.view().worn_kit,Some(true));
}

#[test]
fn the_marks_known_of_an_avatar_outlive_a_tree_that_says_nothing_but_not_another_avatar() {
    let ctl=Controller::new(Settings::default());
    ctl.on_osc(vec![(AVATAR_CHANGE.into(),vec![OscValue::Text("avtr_marks".into())])],clock::now_ns());
    let first=ctl.kit_epoch.lock().unwrap().clone();
    assert!(ctl.apply_kit_observation_kept(&first,Some(true),Some(true),true));
    assert_eq!(ctl.view().worn_marks,Some(true));
    // OSCQuery timed out: the tree says nothing, the marks stay known.
    ctl.apply_kit_observation_kept(&first,None,None,true);
    assert_eq!(ctl.view().worn_marks,Some(true));
    // VRChat gone: forgotten.
    ctl.apply_kit_observation_kept(&first,None,None,false);
    assert_eq!(ctl.view().worn_marks,None);
    ctl.apply_kit_observation_kept(&first,Some(true),Some(true),true);
    ctl.on_osc(vec![(AVATAR_CHANGE.into(),vec![OscValue::Text("avtr_other".into())])],clock::now_ns());
    assert_eq!(ctl.view().worn_marks,None, "another avatar starts unknown");
}

#[test]
fn closing_the_camera_is_not_undone_by_recording_cleanup() {
    let (ctl, vrchat)=driving_vrchat();
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(0)])],clock::now_ns());
    ctl.restore_camera();
    let sent=received(&vrchat,Duration::from_millis(300));
    assert!(!sent.iter().any(|(p,v)| p==CAMERA_MODE && *v!=rosc::OscType::Int(0)));
    assert_eq!(ctl.view().camera_open_said,Some(false));
    ctl.shutdown();
}

/// OSC messages a stand-in VRChat received: (address, first argument).
fn received(socket: &std::net::UdpSocket, wait: Duration) -> Vec<(String, rosc::OscType)> {
    let mut out = Vec::new();
    let until = Instant::now() + wait;
    let mut buf = [0u8; 1024];
    while Instant::now() < until {
        if let Ok(n) = orbiters_core::osc::hear(socket, &mut buf) {
            if let Ok((_, rosc::OscPacket::Message(m))) = rosc::decoder::decode_udp(&buf[..n]) {
                out.push((m.addr, m.args[0].clone()));
            }
        }
    }
    out
}

/// What VRChat's port hears until it holds what `done` looks for; the clock is only against a hang.
fn received_until(socket: &std::net::UdpSocket, what: &str, done: impl Fn(&[(String, rosc::OscType)]) -> bool) -> Vec<(String, rosc::OscType)> {
    let (mut out, began) = (Vec::new(), Instant::now());
    while !done(&out) {
        assert!(began.elapsed() < Duration::from_secs(60), "{what} never came: {out:?}");
        out.extend(received(socket, Duration::from_millis(1)));
    }
    out
}

#[test]
fn recording_opens_vrchats_stream_camera_and_puts_it_back() {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    let off = vec![(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))];
    ctl.open_stream_camera(&off);
    let sent = received(&vrchat, Duration::from_millis(900));
    assert_eq!(sent, vec![(CAMERA_MODE.into(), rosc::OscType::Int(2)), (CAMERA_STREAMING.into(), rosc::OscType::Bool(true))]);
    // A world change restarts the session: the camera already streams and its first state is kept.
    let streaming = vec![(CAMERA_MODE.to_string(), OscValue::Int(2)), (CAMERA_STREAMING.to_string(), OscValue::Bool(true))];
    ctl.open_stream_camera(&streaming);
    assert!(received(&vrchat, Duration::from_millis(600)).is_empty());
    ctl.restore_camera();
    assert_eq!(
        received(&vrchat, Duration::from_millis(300)),
        vec![(CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(1))]
    );
    // Nothing more to put back.
    ctl.restore_camera();
    assert!(received(&vrchat, Duration::from_millis(200)).is_empty());
    ctl.shutdown();
}

#[test]
fn recording_from_the_app_switches_the_kit_on_and_back() {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    let record = format!("/avatar/parameters/{RECORD_PARAMETER}");
    let depth = format!("/avatar/parameters/{DEPTH_FRAMES_PARAMETER}");
    assert_eq!((record.as_str(), depth.as_str()), ("/avatar/parameters/N4N0/Capture/Record", "/avatar/parameters/N4N0/Capture/Depth"));
    // Depth frames already on: only the record toggle is switched.
    ctl.switch_kit_on(&[(record.clone(), OscValue::Bool(false)), (depth.clone(), OscValue::Bool(true))]);
    assert_eq!(received(&vrchat, Duration::from_millis(200)), vec![(record.clone(), rosc::OscType::Bool(true))]);
    // Recording, then the avatar reloads (a new world): its reset to off is switched back on, not a stop.
    ctl.update(|s| s.capture.state = CaptureState::Recording);
    *ctl.avatar_changed_at.lock().unwrap() = Some(Instant::now());
    ctl.on_record_toggle(false);
    assert!(ctl.is_capturing());
    let again = received(&vrchat, Duration::from_millis(200));
    assert!(again.contains(&(record.clone(), rosc::OscType::Bool(true))), "{again:?}");
    // The end puts both back as they were.
    ctl.restore_kit();
    assert_eq!(received(&vrchat, Duration::from_millis(200)), vec![(record, rosc::OscType::Bool(false)), (depth, rosc::OscType::Bool(true))]);
    assert!(ctl.avatar_before.lock().unwrap().is_none());
    ctl.shutdown();
}

/// A controller talking to a stand-in VRChat, recording with the Stream camera and the kit switched on.
fn driving_vrchat() -> (Shared, std::net::UdpSocket) {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.open_stream_camera(&[(CAMERA_MODE.to_string(), OscValue::Int(1)), (CAMERA_STREAMING.to_string(), OscValue::Bool(false))]);
    ctl.switch_kit_on(&[]);
    ctl.osc_values.lock().unwrap().forwarding = true;
    ctl.update(|s| s.capture.state = CaptureState::Starting);
    // Mode 2, record and depth on, then Spout Stream on: that one from a thread of its own, a moment later. Waited for by what comes, not
    // for a time: come later, it would be taken for what the end puts back.
    let on = received_until(&vrchat, "Spout Stream on", |sent| sent.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))));
    assert_eq!(on.len(), 4, "{on:?}");
    (ctl, vrchat)
}

/// Camera and kit as they were: Stream off, photo mode, record and depth frames off.
fn put_back() -> Vec<(String, rosc::OscType)> {
    vec![
        (CAMERA_STREAMING.into(), rosc::OscType::Bool(false)),
        (CAMERA_MODE.into(), rosc::OscType::Int(1)),
        ("/avatar/parameters/N4N0/Capture/Record".into(), rosc::OscType::Bool(false)),
        ("/avatar/parameters/N4N0/Capture/Depth".into(), rosc::OscType::Bool(false)),
    ]
}

#[test]
fn quitting_puts_vrchats_camera_and_kit_back() {
    let (ctl, vrchat) = driving_vrchat();
    ctl.shutdown();
    let mut back = received_until(&vrchat, "the camera and the kit put back", |sent| sent.len() >= put_back().len());
    back.extend(received(&vrchat, Duration::from_millis(300)));
    assert_eq!(back, put_back(), "that, and nothing after it");
    assert!(ctl.with_osc(|_| ()).is_none());
}

#[test]
fn a_failed_start_puts_vrchats_camera_and_kit_back() {
    let (ctl, vrchat) = driving_vrchat();
    ctl.on_worker_event(WorkerEvent::StartFailed { message: "The Spout receiver could not start.".into() });
    let mut back = received_until(&vrchat, "the camera and the kit put back", |sent| sent.len() >= put_back().len());
    back.extend(received(&vrchat, Duration::from_millis(300)));
    assert_eq!(back, put_back(), "that, and nothing after it");
    assert!(!ctl.osc_values.lock().unwrap().forwarding);
    assert_eq!(ctl.view().capture.state, CaptureState::Idle);
    ctl.shutdown();

    // A start that cannot reach the worker (no worker next to the test binary) puts them back too, also the
    // Spout Stream switch that follows the camera a moment later.
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    settings.sessions_dir = std::env::temp_dir().join(format!("orbiters-failed-start-{}", std::process::id()));
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.with_osc(|o| o.set_vrchat_query(Some(camera_tree())));
    ctl.on_osc(vec![(CAMERA_MODE.into(),vec![OscValue::Int(1)])],clock::now_ns());
    assert!(ctl.start_capture(CapturePurpose::CameraOverlay).is_err());
    let sent = received(&vrchat, Duration::from_millis(700));
    assert_eq!(sent.last(), Some(&("/avatar/parameters/N4N0/Capture/Depth".into(), rosc::OscType::Bool(false))), "{sent:?}");
    assert!(!sent.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))), "{sent:?}");
    assert_eq!(ctl.view().capture.state, CaptureState::Idle);
    ctl.shutdown();
}

/// The worker starts over at a new resolution ("resized"): the recording goes on, VRChat's camera stays as it is,
/// and a 3D picture's part at the old size waits for its own reconstruction (the next part follows at the end).
#[test]
fn a_new_resolution_keeps_recording_and_reconstructs_each_part() {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let root = std::env::temp_dir().join(format!("orbiters-resized-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let part = root.join("Picture 1080p");
    std::fs::create_dir_all(&part).unwrap();
    std::fs::write(part.join("manifest.json"), "{}").unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    settings.sessions_dir = root.clone();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    ctl.update(|s| {
        s.capture.state = CaptureState::Recording;
        s.capture.session_dir = Some(part.clone());
    });
    ctl.burst.lock().unwrap().recording = true;
    ctl.on_worker_event(WorkerEvent::Stopped { session_dir: part.clone(), manifest: Box::default(), reason: "resized".into() });
    assert_eq!(ctl.view().capture.state, CaptureState::Recording);
    assert!(ctl.burst.lock().unwrap().recording, "the 3D picture goes on");
    assert_eq!(ctl.reconstruct_queue.lock().unwrap().iter().collect::<Vec<_>>(), vec![&part], "waits for the recording to end");
    assert!(received(&vrchat, Duration::from_millis(200)).is_empty(), "VRChat's camera and kit untouched");
    ctl.shutdown();
    std::fs::remove_dir_all(&root).ok();
}

/// XCT-31: a thread that panics in a change of the state takes nobody with it: every other goes on changing it and
/// publishing. (Before, the lock it held was poisoned, and each one that came after panicked in turn.)
#[test]
fn a_panic_under_the_snapshot_does_not_stop_the_service() {
    let ctl = Controller::new(Settings::default());
    let c = ctl.clone();
    let panicked = std::thread::spawn(move || {
        c.update(|s| {
            s.n4n0.photo_countdown = Some(9);
            s.capture.error = Some("half a change".into());
            panic!("in a change of the state, on purpose");
        })
    });
    assert!(panicked.join().is_err());
    for n in [3, 2, 1] {
        let c = ctl.clone();
        std::thread::spawn(move || c.update(|s| s.n4n0.photo_countdown = Some(n))).join().expect("the next change is made");
        assert_eq!(ctl.view().n4n0.photo_countdown, Some(n), "and published");
        assert!(ctl.view().capture.error.is_none(), "the panicking update was discarded");
    }
    // The settings are changed whole or not at all.
    let before = ctl.settings();
    let c = ctl.clone();
    let panicked = std::thread::spawn(move || {
        c.update_settings(|s| {
            s.storage_limit_gb = 1.0;
            panic!("in a change of the settings, on purpose");
        })
    });
    assert!(panicked.join().is_err());
    assert_eq!(ctl.settings(), before, "nothing of half a change");
    ctl.update_settings(|s| s.storage_limit_gb = 2.0);
    assert_eq!(ctl.view().settings.storage_limit_gb, 2.0);
    ctl.shutdown();
}

#[test]
fn reading_vrchats_values_never_holds_the_osc_lock() {
    // What the test sends over OSC goes to a stand-in, never to a VRChat running on this computer.
    let stand_in = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = stand_in.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    let addr = stand_in.local_addr().unwrap();
    ctl.with_osc(|o| o.set_vrchat_query(Some(addr))).unwrap();
    let (query, values) = ctl.read_vrchat_avatar_values(|asked| {
        assert_eq!(asked, addr);
        assert!(ctl.osc.try_lock().is_ok(), "the query runs with the OSC lock free");
        Ok(vec![("/avatar/parameters/Test".into(), OscValue::Bool(true))])
    });
    assert_eq!(query, Some(Some(addr)));
    assert_eq!(values, [("/avatar/parameters/Test".into(), OscValue::Bool(true))]);
    // Not found yet (VRChat starting): nothing is asked, nothing is wrong.
    ctl.with_osc(|o| o.set_vrchat_query(None)).unwrap();
    let (query, values) = ctl.read_vrchat_avatar_values(|_| panic!("nothing to ask"));
    assert_eq!((query, values), (Some(None), Vec::new()));
    ctl.shutdown();
}

#[test]
fn an_avatars_parameters_go_with_it_and_addresses_kept_are_bounded() {
    let ctl = Controller::new(Settings::default());
    ctl.on_osc(
        vec![("/avatar/parameters/Old".into(), vec![OscValue::Bool(true)]), ("/tracking/vrsystem/head/pose".into(), vec![OscValue::Float(1.0); 6])],
        5,
    );
    ctl.on_osc(vec![(AVATAR_CHANGE.into(), vec![OscValue::Text("avtr_x".into())]), ("/avatar/parameters/New".into(), vec![OscValue::Int(2)])], 6);
    {
        let osc = ctl.osc_values.lock().unwrap();
        assert!(!osc.latest.contains_key("/avatar/parameters/Old"), "the last avatar's parameter went");
        for kept in ["/avatar/parameters/New", "/tracking/vrsystem/head/pose", AVATAR_CHANGE] {
            assert!(osc.latest.contains_key(kept), "{kept}");
        }
    }
    // A known address changes in place; past the bound, new ones are not kept.
    ctl.on_osc(vec![("/avatar/parameters/New".into(), vec![OscValue::Int(3)])], 7);
    assert_eq!(ctl.osc_values.lock().unwrap().latest["/avatar/parameters/New"], (vec![OscValue::Int(3)], 7));
    ctl.on_osc((0..MAX_LATEST + 10).map(|i| (format!("/avatar/parameters/P{i}"), vec![OscValue::Int(1)])).collect(), 8);
    assert_eq!(ctl.osc_values.lock().unwrap().latest.len(), MAX_LATEST);
    // A sample's index fits a byte: past 255 arguments, none is made rather than one wrapped around.
    assert_eq!(osc_samples("/x", &vec![OscValue::Int(1); 300], 0, false).count(), 256);
}

#[test]
fn a_world_change_splits_once_vrchat_finished_joining() {
    let mut split = WorldSplit::default();
    let t0 = Instant::now();
    let join = LogEvent::Joining { world_id: "wrld_4cf554b4-430c-4f8f-b53e-1f294eed230b".into(), instance: "1".into(), at: None };
    let room = LogEvent::JoinedRoom { name: "B".into() };
    // A join alone (one line a script can write) splits nothing; its room completes it.
    split.read(std::slice::from_ref(&join), true, t0);
    assert!(!split.take(true, t0));
    split.read(std::slice::from_ref(&room), true, t0);
    assert!(split.take(true, t0));
    // Another one soon after waits for its time.
    split.read(&[join.clone(), room.clone()], true, t0 + Duration::from_secs(1));
    assert!(!split.take(true, t0 + Duration::from_secs(2)));
    assert!(split.take(true, t0 + SPLIT_EVERY));
    // Read back from before the log was followed, or while nothing records: nothing.
    split.read(&[join.clone(), room.clone()], false, t0 + Duration::from_secs(60));
    assert!(!split.take(true, t0 + Duration::from_secs(60)));
    split.read(&[join, room], true, t0 + Duration::from_secs(61));
    assert!(!split.take(false, t0 + Duration::from_secs(61)));
    assert!(!split.take(true, t0 + Duration::from_secs(62)), "forgotten while nothing recorded");
}

/// Waits until the OSC action thread did everything asked of it so far.
fn actions_done(ctl: &Shared) {
    let (tx, rx) = mpsc::channel();
    ctl.osc_action(move |_| {
        let _ = tx.send(());
    });
    rx.recv_timeout(Duration::from_secs(5)).expect("the OSC actions ran");
}

fn camera_tree() -> std::net::SocketAddr {
    camera_tree_at(1)
}

fn camera_tree_at(mode: i32) -> std::net::SocketAddr {
    camera_tree_of(Arc::new(std::sync::atomic::AtomicI32::new(mode)))
}

/// [`camera_tree_at`], the mode changing as the test says.
fn camera_tree_of(mode: Arc<std::sync::atomic::AtomicI32>) -> std::net::SocketAddr {
    use std::io::{Read,Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr=listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf=[0u8;2048];
            if stream.read(&mut buf).is_err() { continue; }
            let body = serde_json::json!({"FULL_PATH":"/usercamera","CONTENTS":{"Mode":{"FULL_PATH":"/usercamera/Mode","TYPE":"i","VALUE":[mode.load(Ordering::Acquire)]}}}).to_string();
            let _=write!(stream,"HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",body.len(),body);
        }
    });
    addr
}

/// CTL-10: the kit probe (every keeper turn while VRChat runs) asks VRChat for its avatar's tree only, not for its
/// camera's as well.
#[test]
fn the_kit_probe_asks_for_the_avatar_tree_only() {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or_default().to_string();
            log.lock().unwrap().push(line);
            let body = r#"{"FULL_PATH":"/avatar","CONTENTS":{"parameters":{"FULL_PATH":"/avatar/parameters","CONTENTS":{"VRCEmote":{"FULL_PATH":"/avatar/parameters/VRCEmote","TYPE":"i","VALUE":[0]}}}}}"#;
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
        }
    });
    let ctl = Controller::new(Settings::default());
    ctl.start_osc_with(false);
    // The OSC start's own camera seed asks `/usercamera` until the camera is known: known here, and that thread let
    // go (it looks every 100 ms) before the tree answers, so only the probe asks it.
    ctl.update(|s| s.camera_open_said = Some(true));
    std::thread::sleep(std::time::Duration::from_millis(400));
    ctl.with_osc(|o| o.set_vrchat_query(Some(addr)));
    let _ = ctl.worn_avatar_has_kit();
    let asked = asked.lock().unwrap().clone();
    assert!(!asked.is_empty(), "the avatar's tree was asked for");
    assert!(asked.iter().all(|l| !l.contains("/usercamera")), "{asked:?}");
}

fn vrchat_tree(record: Arc<AtomicBool>) -> std::net::SocketAddr {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).unwrap_or(0);
            let answer = if String::from_utf8_lossy(&buf[..n]).starts_with("GET /avatar/parameters/N4N0/Capture/Record ") {
                let body = format!(r#"{{"FULL_PATH":"/avatar/parameters/N4N0/Capture/Record","TYPE":"T","VALUE":[{}]}}"#, record.load(Ordering::Relaxed));
                format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len())
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n".to_string()
            };
            let _ = s.write_all(answer.as_bytes());
        }
    });
    addr
}

#[test]
fn a_record_toggle_vrchat_does_not_confirm_is_ignored() {
    // What the test sends over OSC goes to a stand-in, never to a VRChat running on this computer.
    let stand_in = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = stand_in.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    let record = Arc::new(AtomicBool::new(true));
    ctl.with_osc(|o| o.set_vrchat_query(Some(vrchat_tree(record.clone()))));
    ctl.update(|s| s.capture.state = CaptureState::Recording);
    // "Off" over OSC while VRChat's avatar says on (a datagram posing as VRChat's): still recording.
    ctl.record_toggled(false);
    actions_done(&ctl);
    assert!(ctl.is_capturing());
    assert_eq!(ctl.view().osc.last_event.as_deref(), Some("N4N0/Capture/Record = off"));
    // VRChat says off too: the recording stops (no worker in tests: it ends at once).
    record.store(false, Ordering::Relaxed);
    ctl.record_toggled(false);
    actions_done(&ctl);
    assert!(!ctl.is_capturing());
    ctl.shutdown();
}

#[test]
fn record_toggles_faster_than_acted_on_are_acted_on_once() {
    let ctl = Controller::new(Settings::default());
    let (hold, wait) = mpsc::channel::<()>();
    ctl.osc_action(move |_| {
        let _ = wait.recv();
    });
    for on in [true, false, true, false] {
        ctl.record_toggled(on);
    }
    hold.send(()).unwrap();
    actions_done(&ctl);
    assert_eq!(ctl.view().osc.last_event.as_deref(), Some("N4N0/Capture/Record = off"));
    // Only the final off may run. No intermediate start or error.
    assert!(ctl.take_notices().is_empty());
}

#[test]
fn a_burst_of_avatar_changes_switches_the_kit_on_once() {
    let vrchat = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    vrchat.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let mut settings = Settings::default();
    settings.osc.vrchat_port = vrchat.local_addr().unwrap().port();
    let ctl = Controller::new(settings);
    ctl.start_osc_with(false);
    *ctl.avatar_before.lock().unwrap() = Some(AvatarToggles { depth: false });
    ctl.update(|s| s.capture.state = CaptureState::Recording);
    for _ in 0..50 {
        ctl.on_avatar_changed();
    }
    let sent = received(&vrchat, KIT_SETTLE + Duration::from_millis(700));
    assert_eq!(sent.len(), 2, "record and depth switched on once: {sent:?}");
    ctl.update(|s| s.capture.state = CaptureState::Idle);
    ctl.shutdown();
}

/// DCT-2: two changes at once are acted on in the order they were made, whichever thread is the slower: what runs is as the
/// newest has it. A change made by what acting does comes after, and waits for nobody.
#[test]
fn settings_are_acted_on_in_the_order_they_changed() {
    let ctl = Controller::new(Settings::default());
    let (first, stalled) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(Some(wait));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (first, acted, weak) = (Mutex::new(first), seen.clone(), Arc::downgrade(&ctl));
    *ctl.test_settings_acted.lock().unwrap() = Some(Arc::new(move |s, done| {
        if done {
            return acted.lock().unwrap().push((s.walk_boost.strength, s.walk_boost.enabled));
        }
        let held = wait.lock().unwrap().take();
        if let Some(wait) = held {
            first.lock().unwrap().send(()).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(20));
            weak.upgrade().unwrap().update_settings(|s| s.walk_boost.enabled = true);
        }
    }));
    std::thread::scope(|scope| {
        scope.spawn(|| ctl.set_walk_boost(0.25, false));
        stalled.recv().unwrap();
        // The second is made, and its thread is done, while the first is still acted on.
        scope.spawn(|| ctl.set_walk_boost(0.75, false)).join().unwrap();
        assert_eq!(ctl.settings().walk_boost.strength, 0.75);
        go.send(()).unwrap();
    });
    assert_eq!(*seen.lock().unwrap(), [(0.25, false), (0.75, false), (0.75, true)]);
}

#[test]
fn a_settings_patch_keeps_what_changed_meanwhile() {
    let ctl = Controller::new(Settings::default());
    // The avatar's radial moves after the window read its copy of the settings.
    ctl.set_walk_boost(0.9, true);
    ctl.patch_settings(&serde_json::json!({ "n4n0": { "wake_word": true }, "walk_boost": { "enabled": true }, "osc": { "vrchat_port": "x" } }));
    let s = ctl.settings();
    assert!(s.n4n0.wake_word && s.walk_boost.enabled);
    assert_eq!(s.walk_boost.strength, 0.9, "the radial's change stays");
    assert_eq!(s.osc.vrchat_port, 9000, "a value that does not fit is left out");
    assert!(ctl.view().settings.n4n0.wake_word, "published");
}

#[test]
fn initial_values_prefer_fresh_ones() {
    let mut latest = HashMap::new();
    latest.insert("/avatar/parameters/Old".to_string(), (vec![OscValue::Int(1)], 10));
    latest.insert("/avatar/parameters/Fresh".to_string(), (vec![OscValue::Float(0.9)], 120));
    latest.insert("/tracking/vrsystem/head/pose".to_string(), (vec![OscValue::Float(0.0), OscValue::Float(1.6)], 50));
    let vrchat = vec![
        ("/avatar/parameters/Old".to_string(), OscValue::Int(5)),
        ("/avatar/parameters/Fresh".to_string(), OscValue::Float(0.1)),
        ("/avatar/change".to_string(), OscValue::Text("avtr_1".into())),
    ];
    let samples = initial_samples(vrchat, &latest, 100);
    let short: Vec<(&str, Option<u8>, &OscValue)> = samples.iter().map(|s| (s.address.as_str(), s.index, &s.value)).collect();
    assert_eq!(
        short,
        vec![
            ("/avatar/change", None, &OscValue::Text("avtr_1".into())),
            ("/avatar/parameters/Fresh", None, &OscValue::Float(0.9)),
            ("/avatar/parameters/Old", None, &OscValue::Int(5)),
            ("/tracking/vrsystem/head/pose", Some(0), &OscValue::Float(0.0)),
            ("/tracking/vrsystem/head/pose", Some(1), &OscValue::Float(1.6)),
        ]
    );
    assert!(samples.iter().all(|s| s.initial && s.at_ns == 0));
}

#[test]
fn log_avatar_fallback_keeps_local_sdk_and_live_osc_avatars() {
    let mut last = None;
    // VRChat already running when Orbiters starts (N4N0 has no avatar yet): seed from log once.
    assert_eq!(log_avatar_fallback(true, true, Some("avtr_1"), &mut last, None), Some("avtr_1"));
    // Same log avatar on later ticks while wearing a local SDK Build & Test avatar: never clobber it.
    assert_eq!(log_avatar_fallback(true, true, Some("avtr_1"), &mut last, Some("local:sdk_123")), None);
    // Switching to a new uploaded avatar in the log after startup updates N4N0 even if OSC missed it.
    assert_eq!(log_avatar_fallback(true, true, Some("avtr_2"), &mut last, Some("local:sdk_123")), Some("avtr_2"));
    assert_eq!(log_avatar_fallback(true, true, Some("avtr_2"), &mut last, Some("avtr_2")), None);
    // VRChat closes: state resets.
    assert_eq!(log_avatar_fallback(false, true, Some("avtr_2"), &mut last, None), None);
    assert!(last.is_none());
    // If OSC already reported a local SDK avatar before the log first caught up with an old uploaded ID, keep OSC.
    assert_eq!(log_avatar_fallback(true, true, Some("avtr_old"), &mut last, Some("local:sdk_999")), None);
    assert_eq!(last.as_deref(), Some("avtr_old"));
}

/// Batch 1233: N4N0 started (or restarted) while a Build & Test avatar is worn takes that one from the log, never the avatar
/// uploaded that was worn before it; and an avatar changed or cloned while N4N0 was off is the last one the log names.
#[test]
fn log_avatar_fallback_takes_the_avatar_worn_when_n4n0_starts() {
    let line = |what: &str| format!("2026.12.22 02:23:23 Debug      -  {what}");
    let started_after = |lines: &[&str]| {
        let mut world = orbiters_core::vrchat_log::WorldState::default();
        for event in lines.iter().filter_map(|l| orbiters_core::vrchat_log::parse_line(&line(l))) {
            world.apply(&event);
        }
        log_avatar_fallback(true, true, world.local_avatar_id.as_deref(), &mut None, None).map(str::to_string)
    };
    let (own, clone) = ("Loading Avatar Data:avtr_own", "Loading Avatar Data:avtr_cloned");
    let test = "Loading Avatar Data:local:sdk_PlayerB1217";
    assert_eq!(started_after(&[own, "Saving Avatar Data:avtr_own", test]).as_deref(), Some("local:sdk_PlayerB1217"));
    assert_eq!(started_after(&[own, test, clone]).as_deref(), Some("avtr_cloned"));
    assert_eq!(started_after(&[own, clone]).as_deref(), Some("avtr_cloned"));
    // Put on while N4N0 runs and hears it over OSC: nothing to take from the log.
    assert_eq!(log_avatar_fallback(true, true, Some("local:sdk_a"), &mut Some("avtr_own".into()), Some("local:sdk_a")), None);
}
