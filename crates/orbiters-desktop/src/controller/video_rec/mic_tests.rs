//! The videos' microphone (batch 1246): the setting is the one truth, and the video recording follows it at once.

use super::*;
use crate::state::VideoMic;

#[test]
fn a_press_during_a_video_turns_its_microphone_and_nothing_else() {
    let mut settings = orbiters_core::settings::Settings::default();
    settings.video.dir = orbiters_core::paths::local_data_root().join("video-mic-tests");
    let ctl = Controller::new(settings);
    let control = Arc::new(orbiters_video::RecordingControl::default());
    ctl.video_rec.locked().control = Some(control.clone());
    ctl.update(|s| s.video_rec = VideoRecStatus { session: 5, state: VideoRecState::Recording, mic: true, mic_track: true, mic_missing: true, ..Default::default() });
    let shown = || ctl.view().video_rec.microphone(ctl.view().settings.video.microphone);
    assert_eq!(shown(), Some(VideoMic::Missing));

    ctl.patch_settings(&VideoMic::Missing.press());
    assert_eq!((control.mic_on(), shown()), (false, Some(VideoMic::Off)));
    assert!(!ctl.view().settings.video.microphone, "the next videos too");
    ctl.patch_settings(&VideoMic::Off.press());
    assert_eq!((control.mic_on(), shown()), (true, Some(VideoMic::On)));
    assert!(!control.stopped());

    // Started without it: this video has no track to turn on, the next one will.
    ctl.update(|s| (s.video_rec.mic, s.video_rec.mic_track) = (false, false));
    ctl.patch_settings(&VideoMic::On.press());
    ctl.patch_settings(&VideoMic::Off.press());
    assert_eq!((shown(), ctl.view().video_rec.mic), (None, false));
    ctl.video_rec.locked().control = None;
    ctl.update(|s| s.video_rec = VideoRecStatus::default());
    assert_eq!(shown(), Some(VideoMic::On));
}

/// The first time, the microphone is opened only once the line that says so has been on the screen, and not at all when it is turned off there.
#[test]
fn nobody_is_listened_to_before_they_were_told() {
    for off in [false, true] {
        let mut settings = orbiters_core::settings::Settings::default();
        settings.video.dir = orbiters_core::paths::local_data_root().join("video-mic-tests");
        let ctl = Controller::new(settings);
        let control = Arc::new(orbiters_video::RecordingControl::default());
        let mut status = VideoRecStatus { session: 5, state: VideoRecState::Recording, from_vr: off, mic: true, mic_track: true, ..Default::default() };
        tell_first(&mut status, &control);
        assert!(if off { status.capsule } else { status.desktop_badge }, "what says it shows the video");
        ctl.update(|s| s.video_rec = status);
        ctl.video_rec.locked().control = Some(control.clone());
        ctl.line_on_screen(ctl.video_rec.locked());
        assert!(!control.mic_on() && !ctl.view().settings.video.microphone_told);
        if off {
            ctl.patch_settings(&VideoMic::On.press());
        }
        ctl.video_rec.locked().line_since = Instant::now().checked_sub(LINE_FOR);
        ctl.line_on_screen(ctl.video_rec.locked());
        let now = ctl.view();
        assert_eq!((control.mic_on(), now.settings.video.microphone, now.settings.video.microphone_told, now.video_rec.mic_waits), (!off, !off, true, false));
        ctl.video_rec.locked().control = None;
    }
}
