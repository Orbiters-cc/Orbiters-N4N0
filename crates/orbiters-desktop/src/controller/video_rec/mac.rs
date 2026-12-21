use super::{camera_pid, Controller, Shared, Snapshot, VideoGame};
use crate::controller::{CameraState, OscValues, CAMERA_MODE, CAMERA_STREAMING, STREAM_MODE};
use crate::mac_display as game;
use crate::state::{OrbitNeeds, OrbitStatus};
use orbiters_core::locks::*;
use orbiters_core::mac_windows;
use orbiters_core::osc::OscValue;
use orbiters_video::capture::{PanelWindow, RecordingOptions};
use std::sync::atomic::Ordering;
use std::sync::Arc;

pub(in crate::controller) fn local_camera(ctl: &Controller, snap: &Snapshot) -> bool {
    camera_pid(snap).is_some_and(|pid| ctl.camera_session(pid).is_some())
        && crate::controller::lan::own_osc_pid(snap).is_some()
        && ctl.with_osc(|osc| {
            osc.lent().is_none() && osc.vrchat_target().is_some_and(|target| target.ip().is_loopback())
                && osc.vrchat_query().is_none_or(|target| target.ip().is_loopback())
        }).unwrap_or(true)
}

impl VideoGame {
    pub(super) fn find(ctl: &Controller, snap: &Snapshot, camera: bool) -> Result<Self, &'static str> {
        let absent = orbiters_i18n::mark("Start VRChat first to record a video.");
        let pid = camera_pid(snap).ok_or(absent)?;
        let session = ctl.camera_session(pid).ok_or(absent)?;
        if camera && (!orbiters_core::here::camera_frames() || !local_camera(ctl, snap)) {
            return Err(absent);
        }
        if !camera && (snap.orbit.needs == Some(OrbitNeeds::ScreenRecording) || mac_windows::screen_recording() != Some(true)) {
            return Err(OrbitNeeds::ScreenRecording.words());
        }
        let missing = orbiters_i18n::mark("VRChat's window was not found.");
        let owner = game::window_server(pid).ok_or(missing)?;
        let window = match &snap.orbit.recording_windows {
            Some(known) => mac_windows::window(known.game).and_then(|window| game::pick(&[window], owner)),
            None => mac_windows::on_screen().and_then(|windows| game::pick(&windows, owner)),
        }.ok_or(missing)?;
        let game = Self {
            pid, owner, window: Some(window.id as isize),
            route: camera.then(|| ctl.camera_route.load(Ordering::Acquire)),
            options: RecordingOptions { camera_session: Some(session), game_audio_pid: Some(owner), ..Default::default() },
        };
        game.panels(&snap.orbit);
        Ok(game)
    }

    pub(in crate::controller) fn current(&self, ctl: &Controller, snap: &Snapshot) -> bool {
        camera_pid(snap) == Some(self.pid) && ctl.camera_session(self.pid) == self.options.camera_session
            && self.route.is_none_or(|route| route == ctl.camera_route.load(Ordering::Acquire) && local_camera(ctl, snap))
            && snap.orbit.recording_windows.as_ref().is_none_or(|windows| Some(windows.game as isize) == self.window)
            && game::window_server(self.pid) == Some(self.owner)
    }

    fn panels(&self, status: &OrbitStatus) {
        let mut panels = self.options.panels.locked();
        panels.clear();
        if let Some(windows) = status.recording_windows.as_ref().filter(|windows| Some(windows.game as isize) == self.window) {
            panels.extend(windows.panels.iter().map(|&id| PanelWindow { id, owner: windows.owner }));
        }
    }

    pub(super) fn record(self, _: Shared, config: orbiters_video::RecordConfig, control: Arc<orbiters_video::RecordingControl>, progress: impl FnMut(orbiters_video::RecordProgress<'_>)) -> anyhow::Result<orbiters_video::RecordResult> {
        orbiters_video::capture::record_with_options(config, control, progress, self.options)
    }
}

impl Controller {
    pub(in crate::controller) fn defer_video_camera(&self, before: CameraState, mut evidence: std::sync::MutexGuard<'_, OscValues>) {
        if before.video && evidence.camera_close_choice == Some(before.choice_epoch) && evidence.camera_read_since >= before.started {
            evidence.video_after_close = Some(before);
            self.finish_video_camera_return(&mut evidence);
        }
    }

    pub(in crate::controller) fn finish_video_camera_return(&self, evidence: &mut OscValues) {
        let Some(before) = evidence.video_after_close else { return };
        let snap = self.view();
        if before.route != self.camera_route.load(Ordering::Acquire) || before.pid != camera_pid(&snap) || !local_camera(self, &snap) {
            evidence.video_after_close = None;
            return;
        }
        if self.received_camera_closed(evidence) { return; }
        let Some((args, at)) = evidence.latest.get(CAMERA_MODE) else { return };
        let Some(&OscValue::Int(mode)) = args.first() else { return };
        if mode == 0 || *at < evidence.camera_read_since { return; }
        evidence.video_after_close = None;
        let _ = self.with_osc(|osc| {
            if !before.streaming {
                osc.send(CAMERA_STREAMING, vec![rosc::OscType::Bool(false)])?;
            }
            if mode == STREAM_MODE && before.mode != STREAM_MODE {
                let now = orbiters_core::clock::now_ns();
                evidence.camera_command = Some((before.mode, now));
                evidence.camera_commanded.insert(before.mode, now);
                osc.send(CAMERA_MODE, vec![rosc::OscType::Int(before.mode)])?;
            }
            Ok::<_, anyhow::Error>(())
        });
    }

    pub(in crate::controller) fn video_panels(&self, status: &OrbitStatus) {
        if let Some(game) = &self.video_rec.locked().game {
            game.panels(status);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{osc_controller, recv_osc, Notice, VideoRecState, VideoRecStatus};
    use crate::controller::{CAMERA_MODE, CAMERA_STREAMING};
    use crate::state::RecordingWindows;
    use orbiters_core::{clock::now_ns, osc::OscValue, video::{FramingGuide, VideoFps, VideoResolution}};
    use std::io::{BufRead, BufReader};
    use std::net::UdpSocket;
    use std::process::{Child, Command, Stdio};
    use std::time::{Duration, Instant};

    fn refused(ctl: &Shared) {
        assert!(!ctl.view().video_recording());
        ctl.start_video_recording(false, false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        ctl.start_view_video(false);
        assert_eq!(ctl.view().video_rec.state, VideoRecState::Idle);
        assert!(ctl.video_rec.locked().control.is_none());
    }

    #[test]
    fn only_a_home_game_on_a_camera_engine_can_record() {
        let (ctl, responder) = osc_controller();
        refused(&ctl);
        ctl.update(|snap| {
            snap.launcher.camera = true;
            snap.vrchat.remote = true;
        });
        ctl.with_osc(|osc| osc.set_vrchat_query(Some(responder.local_addr().unwrap())));
        refused(&ctl);
        let addr = responder.local_addr().unwrap();
        ctl.with_osc(|osc| osc.lend(Some((addr, addr))));
        refused(&ctl);
        ctl.with_osc(|osc| osc.lend(None));
        ctl.update(|snap| {
            snap.launcher.desktop_game = Some(std::process::id());
            snap.launcher.camera = false;
        });
        refused(&ctl);
        assert!(recv_osc(&responder, Duration::from_millis(100)).is_empty());
        ctl.shutdown();
    }

    #[test]
    fn a_closed_camera_returns_only_our_changes_on_the_same_route_once() {
        let (ctl, responder) = osc_controller();
        ctl.test_camera_host(std::process::id());
        let mode = |value| ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(value)])], now_ns());
        let sent = || recv_osc(&responder, Duration::from_millis(80));
        for (streaming, reopen, change_route, reopen_first) in [
            (false, 1, false, false), (false, 4, false, false), (false, 3, true, false),
            (true, 4, false, false), (false, 4, false, true),
        ] {
            let values = [(CAMERA_MODE.into(), OscValue::Int(1)), (CAMERA_STREAMING.into(), OscValue::Bool(streaming))];
            assert!(ctl.acquire_camera_stream_status(super::super::STREAM_OWNER_VIDEO, &values).switched);
            mode(2);
            ctl.assert_camera_streaming();
            assert!(sent().contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))));
            mode(0);
            if change_route { ctl.camera_route_changed(); }
            if reopen_first { mode(reopen); }
            ctl.release_camera_stream(super::super::STREAM_OWNER_VIDEO);
            if !reopen_first {
                assert!(sent().is_empty());
                mode(reopen);
            }
            if streaming || change_route {
                assert!(sent().is_empty());
            } else {
                assert_eq!(sent(), [(CAMERA_STREAMING.into(), rosc::OscType::Bool(false))]);
            }
            mode(reopen);
            assert!(sent().is_empty());
        }
        ctl.shutdown();
    }

    #[test]
    fn only_the_original_home_route_gets_its_camera_mode_back() {
        let (ctl, responder) = osc_controller();
        ctl.test_camera_host(std::process::id());
        for (mode, change_route) in [(1, false), (2, false), (3, false), (4, false), (1, true)] {
            let values = [(CAMERA_MODE.into(), OscValue::Int(mode)), (CAMERA_STREAMING.into(), OscValue::Bool(false))];
            let lease = ctl.acquire_camera_stream_status(super::super::STREAM_OWNER_VIDEO, &values);
            assert!(lease.acquired && lease.switched);
            let sent = recv_osc(&responder, Duration::from_millis(650));
            assert!(sent.contains(&(CAMERA_STREAMING.into(), rosc::OscType::Bool(true))));
            if mode != 2 { assert!(sent.contains(&(CAMERA_MODE.into(), rosc::OscType::Int(2)))); }
            ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], now_ns());
            if change_route { ctl.camera_route_changed(); }
            ctl.release_camera_stream(super::super::STREAM_OWNER_VIDEO);
            let restored = recv_osc(&responder, Duration::from_millis(200));
            if change_route {
                assert!(restored.is_empty());
            } else {
                assert_eq!(restored, [
                    (CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(mode)),
                ]);
            }
        }
        ctl.shutdown();
    }

    struct Helper(Child);

    impl Helper {
        fn start(command: &mut Command) -> (Self, String) {
            let mut helper = Self(command.stdout(Stdio::piped()).stdin(Stdio::piped()).spawn().unwrap());
            let mut output = String::new();
            BufReader::new(helper.0.stdout.as_mut().unwrap()).read_line(&mut output).unwrap();
            (helper, output)
        }
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            drop(self.0.stdin.take());
            let _ = self.0.wait();
        }
    }

    fn until(ctl: &Shared, heartbeat: bool, condition: impl Fn(&VideoRecStatus) -> bool) {
        let start = Instant::now();
        loop {
            let status = ctl.view().video_rec.clone();
            if condition(&status) { return; }
            assert!(status.state != VideoRecState::Idle && start.elapsed() < Duration::from_secs(12), "{status:?} {:?}", ctl.take_notices());
            if heartbeat { ctl.video_indicator(status.session, now_ns()); }
            std::thread::sleep(Duration::from_millis(80));
        }
    }

    fn begin(ctl: &Shared, socket: &UdpSocket) {
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(1)]), (CAMERA_STREAMING.into(), vec![OscValue::Bool(false)])], now_ns());
        ctl.start_video_recording(false, false);
        until(ctl, true, |status| status.switched_stream);
        assert_eq!(recv_osc(socket, Duration::from_millis(620)), [
            (CAMERA_MODE.into(), rosc::OscType::Int(2)), (CAMERA_STREAMING.into(), rosc::OscType::Bool(true)),
        ]);
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], now_ns());
    }

    fn restored(ctl: &Shared, socket: &UdpSocket) {
        until(ctl, true, |status| status.state == VideoRecState::Idle);
        let sent = recv_osc(socket, Duration::from_millis(100));
        assert!(sent.ends_with(&[
            (CAMERA_STREAMING.into(), rosc::OscType::Bool(false)), (CAMERA_MODE.into(), rosc::OscType::Int(1)),
        ]), "{sent:?}");
    }

    fn probe(ctl: &Shared, menus: bool, interrupted: bool) -> orbiters_video::Mp4Info {
        let notices = ctl.take_notices();
        let path = notices.iter().find_map(|notice| match notice {
            Notice::VideoSaved { path, interrupted: early, duration_s } if *early == interrupted && *duration_s > 0 => Some(path), _ => None,
        }).unwrap_or_else(|| panic!("{notices:?}"));
        let info = orbiters_video::probe_mp4(path).unwrap();
        eprintln!("{} {info:?}", path.display());
        let (width, height, rgba) = orbiters_video::extract_thumbnail(path, 240).unwrap();
        let center = ((height / 2 * width + width / 2) * 4) as usize;
        eprintln!("center RGBA {:?}", &rgba[center..center + 4]);
        assert!(rgba[center + 2] < 60 && rgba[center + usize::from(menus)] > 180);
        assert!(info.duration_s > 0.5 && info.video_frames >= 2);
        info
    }

    #[test]
    #[ignore = "needs a graphical Mac, clang and Python; run alone with a short TMPDIR"]
    fn home_recordings_with_synthetic_camera_and_own_windows() {
        let proof = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../orbiters-video/src/mac/proof");
        let dir = crate::pages::cache_root().join("recordings");
        std::fs::create_dir_all(&dir).unwrap();
        let exe = crate::pages::cache_root().join("wsd");
        assert!(Command::new("clang").args(["-fobjc-arc", "-framework", "AppKit"]).arg(proof.join("windows.m")).arg("-o").arg(&exe).status().unwrap().success());
        let (windows, ids) = Helper::start(&mut Command::new(exe));
        let ids: Vec<u32> = ids.split_whitespace().map(|value| value.parse().unwrap()).collect();
        let owner = windows.0.id();
        let (ctl, socket) = osc_controller();
        let shared = ctl.test_camera_host(owner);
        orbiters_core::here::engine_gives_camera(true);
        let panels = |panels| ctl.set_orbit_status(OrbitStatus {
            recording_windows: Some(RecordingWindows { game: ids[0], owner, panels }), ..Default::default()
        });
        panels(vec![ids[1]]);
        ctl.update(|snap| {
            let settings = &mut snap.settings.video;
            settings.dir = dir.clone();
            settings.resolution = VideoResolution::Source;
            settings.fps = VideoFps::Source;
            settings.record_mic = false;
            settings.framing = FramingGuide::Ratio1x1;
            settings.crop_to_guide = true;
        });
        assert!(ctl.view().video_recording());
        let addr = socket.local_addr().unwrap();
        ctl.with_osc(|osc| osc.lend(Some((addr, addr))));
        assert!(!local_camera(&ctl, &ctl.view()));
        ctl.with_osc(|osc| osc.lend(None));
        begin(&ctl, &socket);
        ctl.stop_video_recording();
        restored(&ctl, &socket);
        begin(&ctl, &socket);
        ctl.camera_route_changed();
        ctl.stop_video_recording();
        until(&ctl, false, |status| status.state == VideoRecState::Idle);
        assert!(recv_osc(&socket, Duration::from_millis(150)).is_empty());
        begin(&ctl, &socket);
        restored(&ctl, &socket);
        assert!(ctl.video_rec.locked().last_refusal.is_some());
        ctl.update(|snap| snap.settings.video.dir = crate::pages::cache_root().join("wsd"));
        begin(&ctl, &socket);
        restored(&ctl, &socket);
        assert!(ctl.take_notices().iter().any(|notice| matches!(notice, Notice::Toast { kind: super::super::NoticeKind::Error, .. })));
        ctl.update(|snap| snap.settings.video.dir = dir.clone());
        begin(&ctl, &socket);
        let (mut sender, ready) = Helper::start(Command::new("python3").arg(proof.join("sender.py")).arg(&shared));
        assert_eq!(ready.trim(), "ready");
        until(&ctl, true, |status| status.seconds >= 2);
        ctl.stop_video_recording();
        restored(&ctl, &socket);
        let info = probe(&ctl, false, false);
        assert_eq!((info.width, info.height), (360, 360));
        assert!(sender.0.wait().unwrap().success());

        begin(&ctl, &socket);
        let (mut sender, ready) = Helper::start(Command::new("python3").arg(proof.join("sender.py")).arg(&shared));
        assert_eq!(ready.trim(), "ready");
        until(&ctl, true, |status| status.seconds >= 2);
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(0)])], now_ns());
        until(&ctl, false, |status| status.state == VideoRecState::Idle);
        probe(&ctl, false, true);
        assert!(sender.0.wait().unwrap().success());
        assert!(recv_osc(&socket, Duration::from_millis(100)).is_empty());
        ctl.on_osc(vec![(CAMERA_MODE.into(), vec![OscValue::Int(2)])], now_ns());
        restored(&ctl, &socket);

        if mac_windows::screen_recording() == Some(true) {
            for menus in [false, true] {
                ctl.update(|snap| {
                    let settings = &mut snap.settings.video;
                    settings.first_person_menus = menus;
                    settings.crop_to_guide = false;
                    settings.fps = if menus { VideoFps::Fps60 } else { VideoFps::Fps30 };
                });
                ctl.start_view_video(false);
                let game = ctl.video_rec.locked().game.clone().unwrap();
                assert_eq!((game.owner, game.window, game.options.game_audio_pid), (owner, Some(ids[0] as isize), Some(owner)));
                assert_eq!(ctl.view().video_rec.with_menus, menus);
                assert_eq!(game.options.panels.locked()[0].id, ids[1]);
                until(&ctl, true, |status| status.seconds >= 1);
                if menus {
                    panels(vec![]);
                    assert!(game.options.panels.locked().is_empty());
                    until(&ctl, true, |status| status.seconds >= 2);
                    ctl.update(|snap| snap.launcher.desktop_game = None);
                    ctl.video_indicator(ctl.view().video_rec.session, now_ns());
                }
                until(&ctl, false, |status| status.state == VideoRecState::Idle);
                probe(&ctl, menus, true);
            }
        } else {
            eprintln!("No existing Screen Recording permission; skipped window recordings");
        }
        ctl.update(|snap| snap.launcher.desktop_game = None);
        ctl.follow_camera_host();
        orbiters_core::here::engine_gives_camera(false);
        ctl.shutdown();
    }
}
