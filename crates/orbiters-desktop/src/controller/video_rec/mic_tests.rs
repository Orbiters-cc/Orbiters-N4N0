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
