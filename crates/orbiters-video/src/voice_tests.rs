//! The microphone recorded beside a video, as Windows has it, put into it: an AAC file as an encoder streams it, made by each system's own
//! encoder from a made-up tone.

use super::*;
use crate::encoder::EncoderConfig;

/// Every track of the MP4 at `path`: `vide` or `soun`, whether a player uses it by itself, and how many seconds it says it is.
pub(crate) fn said(path: &Path) -> Vec<(String, bool, f64)> {
    let moov = movie(path).unwrap().unwrap();
    let boxes = child_boxes(&moov, 8, moov.len()).unwrap();
    let rate = boxes.iter().find(|b| &b.0 == b"mvhd").map(|b| read_mvhd_timescale(&moov[b.1..b.1 + b.2]).unwrap()).unwrap();
    let tracks = boxes.iter().filter(|b| &b.0 == b"trak").map(|(_, at, size, head)| {
        let trak = &moov[*at..at + size];
        let tkhd = child(&trak[*head..], b"tkhd").unwrap();
        let long = if tkhd[0] == 1 { (u64::from(word(tkhd, 28).unwrap()) << 32) + u64::from(word(tkhd, 32).unwrap()) } else { u64::from(word(tkhd, 20).unwrap()) };
        let kind = inspect_trak_mdia(trak, *head).unwrap().0.unwrap();
        (String::from_utf8_lossy(&kind).into_owned(), tkhd[3] & 1 == 1, long as f64 / f64::from(rate))
    });
    tracks.collect()
}

/// The picture, the game's sound, which a player uses, and the microphone, which it does not: each `seconds` long.
pub(crate) fn whole_to_the_end(path: &Path, seconds: f64) {
    let said = said(path);
    let mut kinds: Vec<_> = said.iter().map(|t| (t.0.as_str(), t.1)).collect();
    kinds.sort_by_key(|t| t.0 != "vide");
    assert_eq!(kinds, [("vide", true), ("soun", true), ("soun", false)], "{said:?}");
    assert!(said.iter().all(|t| (t.2 - seconds).abs() < 0.1), "{seconds} s: {said:?}");
}

/// Two seconds of 440 Hz, in 16 bits and stereo.
fn tone() -> Vec<u8> {
    (0..96_000).flat_map(|i| [((i as f32 * 440.0 / 48_000.0 * std::f32::consts::TAU).sin() * 8_000.0) as i16; 2]).flat_map(i16::to_le_bytes).collect()
}

#[cfg(target_os = "macos")]
fn streamed(video: &Path) -> PathBuf {
    let (wav, aac) = (video.with_extension("wav"), video.with_extension("aac"));
    let sound = tone();
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((36 + sound.len() as u32).to_le_bytes());
    bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    bytes.extend(48_000u32.to_le_bytes());
    bytes.extend(192_000u32.to_le_bytes());
    bytes.extend(b"\x04\0\x10\0data");
    bytes.extend((sound.len() as u32).to_le_bytes());
    bytes.extend(sound);
    std::fs::write(&wav, bytes).unwrap();
    assert!(std::process::Command::new("afconvert").args(["-f", "adts", "-d", "aac"]).args([&wav, &aac]).status().unwrap().success());
    aac
}

#[cfg(windows)]
fn streamed(video: &Path) -> PathBuf {
    let mut file = crate::encoder::VoiceFile::open(video).unwrap();
    for (i, chunk) in tone().chunks(3840).enumerate() {
        file.write(chunk, i as i64 * 200_000).unwrap();
    }
    file.finish().unwrap()
}

#[test]
fn what_was_recorded_beside_a_video_becomes_its_second_sound_track() {
    let dir = std::env::temp_dir().join(format!("orbiters-tests-{}", std::process::id())).join("voice");
    std::fs::create_dir_all(&dir).unwrap();
    let video = dir.join("two.mp4");
    let _ = std::fs::remove_file(&video);
    let config = EncoderConfig { path: video.clone(), out_width: 320, out_height: 240, fps: 30, bitrate_bps: 500_000, with_audio: true, fragmented: false };
    #[cfg(target_os = "macos")]
    let mut writer = crate::encoder::AvEncoder::open(config).unwrap();
    #[cfg(windows)]
    let mut writer = crate::encoder::MfEncoder::open(config, None).unwrap();
    for i in 0..60 {
        writer.write_black_frame(i * 333_333, 333_333).unwrap();
        if i < 50 {
            for half in 0..2 {
                writer.write_audio_pcm(&[0; 3840], (i * 2 + half) * 200_000, 200_000).unwrap();
            }
        }
    }
    writer.finalize().unwrap();
    // Its index at the front, as a recording that ended has it: every packet lies further on once there is one more track.
    let made = dir.join("made.mp4");
    std::fs::rename(&video, &made).unwrap();
    crate::mp4_edit::rewrite_faststart_with_edits(&made, &video, Default::default()).unwrap();
    let before = crate::probe_mp4(&video).unwrap();

    // One of before batch 1246: a copy of it has no second track to get.
    carry(&video, &video, 0.5, 1.5);
    assert_eq!(tracks(&video).unwrap(), 1);

    let aac = streamed(&video);
    // Cut in the middle of a packet, as a computer that lost its power leaves it.
    let whole = std::fs::read(&aac).unwrap();
    std::fs::write(&aac, &whole[..whole.len() - 5]).unwrap();
    let sound = adts(&aac).unwrap();
    assert!(sound.packets.len() > 85, "{}", sound.packets.len());
    // In the pass that writes its index at the front, as a recording that ended gets it: the same tracks, nothing copied twice.
    let at_once = dir.join("at-once.mp4");
    crate::mp4_edit::rewrite_with_voice(&made, &at_once, Default::default(), Some(&sound)).unwrap();
    // No room for a second copy: the video stays as it is, and nothing is left beside it.
    let alone = std::fs::read(&video).unwrap();
    let full = join_with(&video, &sound, Some(alone.len() as u64)).unwrap_err();
    assert_eq!((full.kind(), half(&video).exists()), (io::ErrorKind::StorageFull, false));
    assert!(std::fs::read(&video).unwrap() == alone && !has(&video));
    join(&video, &sound).unwrap();
    assert!(has(&video) && said(&video) == said(&at_once), "{:?} {:?}", said(&video), said(&at_once));

    assert_eq!(tracks(&video).unwrap(), 2);
    let after = crate::probe_mp4(&video).unwrap();
    assert_eq!((after.video_frames, after.width, after.height), (before.video_frames, before.width, before.height), "the picture is as it was");
    // Its packets, read back by their places in the new file.
    let kept = second(&video).unwrap().unwrap();
    let bytes = |sound: &Sound| {
        let file = std::fs::read(&sound.file).unwrap();
        sound.packets.iter().map(|(at, long)| file[*at as usize..][..*long as usize].to_vec()).collect::<Vec<_>>()
    };
    assert_eq!(bytes(&kept), bytes(&sound));
    assert_eq!(bytes(&second(&at_once).unwrap().unwrap()), bytes(&sound));
    // Its pictures are found where the index says they are, either way.
    assert_eq!(crate::extract_thumbnail(&at_once, 32).unwrap(), crate::extract_thumbnail(&video, 32).unwrap());
    #[cfg(target_os = "macos")]
    {
        let heard = crate::capture::tests::sounds(&video);
        assert_eq!((heard[0].0, heard[1].0), (true, false), "a player uses the first");
        assert!(heard[1].1[1..7].iter().all(|hz| (430..=450).contains(hz)), "macOS plays it: {heard:?}");
    }

    // What a power cut leaves of making it again goes once the video is whole, nobody has it and it was not touched for a while.
    let working = dir.join(".orbiters-edit-two.mp4");
    let left = half(&working);
    let whole = std::fs::read(&video).unwrap();
    std::fs::write(&left, &whole[..whole.len() / 2]).unwrap();
    std::fs::write(&working, &whole[..whole.len() - 9]).unwrap();
    crate::remove_half_joined(&dir, std::time::Duration::ZERO);
    assert!(left.exists(), "the video is not whole");
    std::fs::write(&working, &whole).unwrap();
    crate::remove_half_joined(&dir, std::time::Duration::from_secs(30));
    assert!(left.exists(), "written a moment ago");
    let held = crate::open_alone(&left).unwrap();
    crate::remove_half_joined(&dir, std::time::Duration::ZERO);
    assert!(left.exists(), "somebody has it");
    drop(held);
    crate::remove_half_joined(&dir, std::time::Duration::ZERO);
    assert!(!left.exists() && working.exists());
    let _ = std::fs::remove_dir_all(dir);
}
