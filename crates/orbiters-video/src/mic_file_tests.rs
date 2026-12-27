//! A made-up microphone that stops halfway, through the recorder and a crop. Only Windows shows it: its writer waits a whole second at every
//! picture that is more than two seconds ahead of a sound track.

use super::*;
use crate::edit::{export_edited_video, VideoEditOptions};
use crate::encoder::{EncoderConfig, MfEncoder, LEAD};
use crate::voice::tests::whole_to_the_end;
use std::time::{Duration, Instant};

const SECONDS: u64 = 10;

#[test]
fn a_microphone_that_stops_halfway_holds_up_no_picture() {
    for unplugged in [false, true] {
        let dir = std::env::temp_dir().join(format!("orbiters-tests-{}", std::process::id())).join(format!("halfway-{unplugged}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("video.mp4");
        let config = EncoderConfig { path: video.clone(), out_width: 320, out_height: 240, fps: 30, bitrate_bps: 500_000, with_audio: true, fragmented: true };
        let mut encoder = MfEncoder::open(config, None).unwrap();
        let (stand_in, control) = (crate::mic::tests::StandIn::default(), Arc::new(RecordingControl::default()));
        let mut voice = Voice::of(stand_in.listen(), &control, &video, 0).unwrap();
        stand_in.opens(1);
        let mut slowest = Duration::ZERO;
        for i in 0..SECONDS * 30 {
            if i == SECONDS * 15 {
                if unplugged {
                    stand_in.unplugged.store(true, std::sync::atomic::Ordering::SeqCst);
                } else {
                    control.mic(false);
                }
            }
            let at = i as i64 * 333_333;
            let started = Instant::now();
            encoder.write_black_frame(at, 333_333).unwrap();
            slowest = slowest.max(started.elapsed());
            encoder.write_audio_pcm(&[0; 6400], at, 333_333).unwrap();
            stand_in.at(at as u64 * 100);
            voice.step(at as u64 * 100, 60_000_000);
        }
        assert!(voice.heard());
        assert!(voice.finish(SECONDS * 1_000_000_000));
        encoder.finish_recording().unwrap();
        join(&video);
        assert!(slowest < Duration::from_millis(900), "a picture waited {slowest:?}");
        assert!(!VoiceFile::beside(&video).exists(), "it is in the video");
        whole_to_the_end(&video, SECONDS as f64);

        for crop_norm in [None, Some([0.1, 0.1, 0.9, 0.9])] {
            LEAD.set(0);
            let options = VideoEditOptions { start_s: 1.5, end_s: Some(8.5), crop_norm, ..Default::default() };
            let copy = export_edited_video(&video, options, |_| {}).unwrap();
            assert!(LEAD.get() < 20_000_000, "the pictures were {} ms ahead of the sound", LEAD.get() / 10_000);
            whole_to_the_end(&copy.path, 7.0);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
