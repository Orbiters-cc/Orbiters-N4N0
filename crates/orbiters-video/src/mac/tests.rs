use super::*;
use crate::edit::{export_edited_video, is_edit_cancelled};
use crate::player::{AudioSink, MediaBackend, VideoPlayer};
use crate::probe::{probe_mp4_header, Reader};
use crate::{extract_thumbnail, probe_mp4};
use objc2_core_foundation::CGAffineTransform;
use std::fs;
use std::sync::{atomic::AtomicBool, Arc, Mutex};

extern "C" {
    static AVFileTypeQuickTimeMovie: &'static NSString;
}

const TIMEOUT: Duration = Duration::from_secs(5);

fn tone(path: &Path) -> TrackReader {
    let bytes = 2 * RATE * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((bytes + 36).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(bytes.to_le_bytes());
    for frame in 0..2 * RATE {
        let value = if (RATE..RATE + RATE / 10).contains(&frame) { (24000.0 * (frame as f64 * std::f64::consts::TAU / 48.0).sin()) as i16 } else { 0 };
        wav.extend(value.to_le_bytes());
    }
    fs::write(path, wav).unwrap();
    unsafe {
        let asset: Object = msg_send![class!(AVURLAsset), URLAssetWithURL: &*url(path).unwrap(), options: null::<Settings>()];
        let tracks: Object = msg_send![&asset, tracksWithMediaType: AVMediaTypeAudio];
        let track: Object = msg_send![&tracks, firstObject];
        TrackReader::new(&asset, &track, &audio_settings(), None).unwrap()
    }
}

fn wait(predicate: impl Fn() -> bool) {
    let started = Instant::now();
    while !predicate() {
        assert!(started.elapsed() < TIMEOUT);
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn fixture(path: &Path, fragmented: bool, rotated: bool, audio: bool) {
    autoreleasepool(|_| {
        let file_type = unsafe {
            if rotated {
                AVFileTypeQuickTimeMovie
            } else {
                AVFileTypeMPEG4
            }
        };
        let writer = Writer::new(path, file_type, 320, 192, 2_000_000, 10, audio).unwrap();
        if fragmented {
            unsafe {
                let () = msg_send![&writer.writer, setMovieFragmentInterval: Time::new(1,2)];
            }
        }
        if rotated {
            let transform = CGAffineTransform { a: 0., b: 1., c: -1., d: 0., tx: 192., ty: 0. };
            unsafe {
                let () = msg_send![&writer.video, setTransform: transform];
            }
        }
        let sound = audio.then(|| tone(&path.with_extension("wav")));
        let mut packet = sound.as_ref().and_then(|reader| reader.next().unwrap());
        writer.start(Time::at(0.0)).unwrap();
        let mut index = 0;
        while index < 60 || packet.is_some() {
            let audio_ready = || packet.is_some() && Writer::ready(writer.audio.as_ref().unwrap());
            wait(|| audio_ready() || (index < 60 && Writer::ready(&writer.video)));
            if audio_ready() {
                let input = writer.audio.as_ref().unwrap();
                writer.sound(input, packet.as_ref().unwrap()).unwrap();
                packet = sound.as_ref().unwrap().next().unwrap();
                if packet.is_none() {
                    unsafe {
                        let () = msg_send![input, markAsFinished];
                    }
                }
                continue;
            }
            writer
                .draw(Time::new(index, 30), |pixels| {
                    for row in 0..pixels.height {
                        let line = unsafe { std::slice::from_raw_parts_mut(pixels.data.add(row * pixels.stride), pixels.width * 4) };
                        for (column, pixel) in line.chunks_exact_mut(4).enumerate() {
                            let color = if (64..128).contains(&row) {
                                let level = if index & (1 << (column / 40)) != 0 { 250 } else { 5 };
                                [level, level, level, 255]
                            } else if column < 160 {
                                [10, 10, 240, 255]
                            } else {
                                [240, 10, 10, 255]
                            };
                            pixel.copy_from_slice(&color);
                        }
                    }
                    Ok(())
                })
                .unwrap();
            index += 1;
            if index == 60 {
                unsafe {
                    let () = msg_send![&writer.video, markAsFinished];
                }
            }
        }
        let snapshot = fragmented.then(|| {
            wait(|| fragments(&fs::read(path).unwrap()).len() >= 3);
            fs::read(path).unwrap()
        });
        writer.finish(Time::new(2, 1), || Ok(())).unwrap();
        if let Some(snapshot) = snapshot {
            fs::write(path, snapshot).unwrap();
        }
    });
}

fn number(bytes: &[u8]) -> usize {
    (0..8).map(|bit| usize::from(bytes[4 * (96 * 320 + bit * 40 + 20)] > 128) << bit).sum()
}

#[test]
fn metadata_and_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.mp4");
    fixture(&path, false, false, true);
    let header = probe_mp4_header(&path).unwrap();
    assert_eq!((header.width, header.height, header.layout.rotation_deg), (320, 192, 0));
    assert!(header.has_audio && header.avg_bitrate_bps > 0);
    assert!((header.duration_s - 2.).abs() < 0.001 && (header.fps - 30.).abs() < 0.01, "{header:?}");
    let info = probe_mp4(&path).unwrap();
    assert_eq!(info.video_frames, 60);
    assert!(info.audio_packets > 0);
    assert_eq!(info.bytes, fs::metadata(path.clone()).unwrap().len());
    let (width, height, image) = extract_thumbnail(&path, 100).unwrap();
    assert_eq!((width, height, image.len()), (100, 60, 24000));
    assert!(image[0] > 200 && image[2] < 40 && image[3] == 255);
    assert_eq!(number(&extract_thumbnail(&path, 0).unwrap().2), 0);
}

fn fragments(bytes: &[u8]) -> Vec<usize> {
    let mut at = 0;
    let mut found = Vec::new();
    while at + 8 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let length = if length == 1 && at + 16 <= bytes.len() { u64::from_be_bytes(bytes[at + 8..at + 16].try_into().unwrap()) as usize } else { length };
        if length < 8 || length > bytes.len() - at {
            break;
        }
        if &bytes[at + 4..at + 8] == b"moof" {
            found.push(at);
        }
        at += length;
    }
    found
}

#[test]
fn fragmented_player_seek_step_and_eof() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fragments.mp4");
    fixture(&path, true, false, false);
    let bytes = fs::read(&path).unwrap();
    assert!(fragments(&bytes).len() >= 2);
    let info = probe_mp4(&path).unwrap();
    assert_eq!(info.video_frames, 60);
    assert!(!info.has_audio);
    let mut player = VideoPlayer::open(path, false, None, Arc::new(|| {})).unwrap();
    let state = player.wait_ready(TIMEOUT);
    assert!(state.error.is_none() && !state.playing, "{state:?}");
    for (delta, expected) in
        [(0, 9), (1, 10), (-1, 9), (0, 14), (1, 15), (-1, 14), (0, 19), (1, 20), (-1, 19), (0, 29), (1, 30), (-1, 29), (0, 43), (-1, 42), (1, 43), (0, 55)]
    {
        let serial = player.state().frame_serial;
        if delta == 0 {
            player.seek((expected as f64 + 0.3) / 30.0);
        } else {
            player.step_frame(delta);
        }
        wait(|| player.state().error.is_some() || player.take_latest_frame(serial).is_some());
        let frame = player.current_frame().unwrap();
        assert_eq!(number(&frame.rgba), expected, "{:?}", player.state());
        assert!((frame.pts_s - expected as f64 / 30.0).abs() < 0.0001);
    }
    player.play();
    wait(|| player.state().ended);
    assert_eq!(number(&player.current_frame().unwrap().rgba), 59);
    assert!(player.close_with_timeout(TIMEOUT));
}

#[test]
fn uneven_timestamps_preserved_on_seek_and_trim() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vfr.mp4");
    let times = [0, 33, 48, 80, 90, 156, 166, 173, 197, 228, 312, 335, 358];
    autoreleasepool(|_| {
        let writer = Writer::new(&path, unsafe { AVFileTypeMPEG4 }, 160, 90, 1_000_000, 4, false).unwrap();
        writer.start(Time::at(0.0)).unwrap();
        for (index, time) in times.iter().enumerate() {
            wait(|| Writer::ready(&writer.video));
            writer
                .draw(Time::new(*time, 1000), |pixels| {
                    unsafe {
                        std::ptr::write_bytes(pixels.data, index as u8 * 16, pixels.height * pixels.stride);
                    }
                    Ok(())
                })
                .unwrap();
        }
        writer.finish(Time::new(390, 1000), || Ok(())).unwrap();
    });
    let mut reader = Reader::open(&path).unwrap();
    for index in (1..times.len()).rev() {
        let pts = times[index] as f64 / 1000.;
        reader.seek(pts + 0.003).unwrap();
        let frame = reader.read_video().unwrap().unwrap();
        assert!((frame.pts_s - pts).abs() < 0.0001);
        assert_eq!(reader.previous_time(pts, -1), Some(times[index - 1] as f64 / 1000.));
    }
    let options = VideoEditOptions { start_s: 0.086, end_s: Some(0.335), ..Default::default() };
    let result = export_edited_video(&path, options, |_| {}).unwrap();
    let mut reader = Reader::open(&result.path).unwrap();
    for time in &times[4..11] {
        let frame = reader.read_video().unwrap().unwrap();
        assert!((frame.pts_s - (time - 90) as f64 / 1000.).abs() < 0.0001);
    }
    assert!(reader.read_video().unwrap().is_none());
    assert!((reader.info().duration_s - 0.245).abs() < 0.0001, "{}", reader.info().duration_s);
}

#[test]
fn interrupted_and_missing_files_close() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unfinished.mp4");
    fixture(&path, true, false, false);
    let bytes = fs::read(&path).unwrap();
    let cutoff = fragments(&bytes)[1];
    fs::write(&path, &bytes[..cutoff + 11]).unwrap();
    let mut reader = Reader::open(&path).unwrap();
    let mut count = 0;
    while let Ok(Some(frame)) = reader.read_video() {
        assert_eq!(number(&frame.rgba), count);
        count += 1;
    }
    assert!((1..60).contains(&count));
    fs::write(&path, bytes).unwrap();
    let mut player = VideoPlayer::open(path.clone(), false, None, Arc::new(|| {})).unwrap();
    assert!(player.wait_ready(TIMEOUT).error.is_none());
    fs::remove_file(&path).unwrap();
    player.seek(1.0);
    wait(|| player.state().error.is_some() || player.state().position_s > 0.9);
    assert!(player.close_with_timeout(TIMEOUT));
    for empty in [false, true] {
        if empty {
            fs::write(&path, []).unwrap();
        }
        assert!(extract_thumbnail(&path, 64).is_err());
        let mut player = VideoPlayer::open(path.clone(), true, None, Arc::new(|| {})).unwrap();
        assert!(player.wait_ready(TIMEOUT).error.is_some());
        assert!(player.close_with_timeout(TIMEOUT));
    }
}

#[test]
fn rotated_mov_crop_matches_preview() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rotated.mov");
    fixture(&path, false, true, false);
    let header = probe_mp4_header(&path).unwrap();
    assert_eq!((header.width, header.height, header.layout.rotation_deg), (192, 320, 90));
    let (_, _, image) = extract_thumbnail(&path, 0).unwrap();
    assert!(image[0] > 200 && image[2] < 40, "{:?}", &image[..4]);
    let options = VideoEditOptions { crop_norm: Some([0.0, 0.51, 0.31, 1.0]), ..Default::default() };
    let result = export_edited_video(&path, options, |_| {}).unwrap();
    assert_eq!((result.width, result.height), (60, 158));
    let (width, height, image) = extract_thumbnail(&result.path, 0).unwrap();
    assert_eq!((width, height), (60, 158));
    assert!(image.chunks_exact(4).all(|pixel| pixel[0] < 60 && pixel[2] > 180));
}

#[derive(Default)]
struct Sink(Mutex<Vec<f32>>);

impl AudioSink for Sink {
    fn push(&self, samples: &[f32]) {
        self.0.lock().unwrap().extend(samples);
    }
    fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
    fn buffered_frames(&self) -> usize {
        0
    }
    fn set_volume(&self, _: f32) {}
    fn set_muted(&self, _: bool) {}
    fn set_paused(&self, _: bool) {}
}

fn check_tone(samples: &[f32], expected: f64) {
    let onset = samples.iter().position(|sample| sample.abs() > 0.2).unwrap() as f64 / 96000.0;
    assert!((onset - expected).abs() < 0.003, "tone at {onset}, expected {expected}");
}

#[test]
fn exact_trim_sound_and_exclusive_publish() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.mp4");
    fixture(&path, false, false, true);
    let bytes = fs::read(&path).unwrap();
    let occupied = dir.path().join("source (trimmed).mp4");
    fs::write(&occupied, b"existing").unwrap();
    let options = VideoEditOptions { start_s: 13.0 / 30., end_s: Some(43.0 / 30.), ..Default::default() };
    let mut progress = Vec::new();
    let result = export_edited_video(&path, options, |value| progress.push(value)).unwrap();
    assert!(progress.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(progress.last(), Some(&1.0));
    assert_eq!(result.path, dir.path().join("source (trimmed) (2).mp4"));
    assert_eq!(fs::read(occupied).unwrap(), b"existing");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(result.frames, 30);
    let mut reader = Reader::open(&result.path).unwrap();
    assert!((reader.info().duration_s - 1.0).abs() < 0.001, "{}", reader.info().duration_s);
    for index in 13..43 {
        let frame = reader.read_video().unwrap().unwrap();
        assert_eq!(number(&frame.rgba), index);
        assert!((frame.pts_s - (index - 13) as f64 / 30.).abs() < 0.0001);
    }
    assert!(reader.read_video().unwrap().is_none());
    let mut samples = Vec::new();
    while let Some(packet) = reader.read_audio().unwrap() {
        samples.extend(packet.samples);
    }
    check_tone(&samples, 17.0 / 30.);
    let sink = Arc::new(Sink::default());
    let mut player = VideoPlayer::open(result.path, false, Some(sink.clone()), Arc::new(|| {})).unwrap();
    assert!(player.wait_ready(TIMEOUT).error.is_none());
    player.seek(0.2);
    wait(|| player.state().position_s > 0.19);
    player.play();
    wait(|| sink.0.lock().unwrap().len() >= 72000);
    player.pause();
    wait(|| !player.state().playing);
    check_tone(&sink.0.lock().unwrap(), 11.0 / 30.);
    let serial = player.state().frame_serial;
    player.step_frame(1);
    wait(|| player.take_latest_frame(serial).is_some());
    let position = player.current_frame().unwrap().pts_s;
    player.play();
    wait(|| sink.0.lock().unwrap().len() >= 60000);
    check_tone(&sink.0.lock().unwrap(), 17.0 / 30. - position);
    assert!(player.close_with_timeout(TIMEOUT));
}

#[test]
fn cancelled_export_removes_partial() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.mp4");
    fixture(&path, false, false, false);
    let cancel = Arc::new(AtomicBool::new(false));
    let options = VideoEditOptions { cancel: Some(cancel.clone()), ..Default::default() };
    let error = export_edited_video(&path, options, |value| {
        if value > 0.2 {
            cancel.store(true, Ordering::Release);
        }
    })
    .unwrap_err();
    assert!(is_edit_cancelled(&error), "{error}");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

fn rss_mib() -> f64 {
    let output = std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().parse::<f64>().unwrap() / 1024.0
}

#[test]
#[ignore = "synthetic high resolution decode and resident memory measurement; run alone"]
fn long_decode() {
    let dir = tempfile::tempdir().unwrap();
    for (width, height) in [(1920, 1080), (3840, 2160)] {
        let path = dir.path().join(format!("{height}.mp4"));
        let frames = 1200;
        autoreleasepool(|_| {
            let writer = Writer::new(&path, unsafe { AVFileTypeMPEG4 }, width, height, 16_000_000, 30, false).unwrap();
            writer.start(Time::at(0.0)).unwrap();
            for index in 0..frames {
                wait(|| Writer::ready(&writer.video));
                autoreleasepool(|_| {
                    writer.draw(Time::new(index, 30), |pixels| {
                        unsafe {
                            std::ptr::write_bytes(pixels.data, 64, pixels.stride * pixels.height);
                            std::ptr::write_bytes(pixels.data.add(index as usize % 900 * pixels.stride), 224, 120 * pixels.stride);
                        }
                        Ok(())
                    })
                })
                .unwrap();
            }
            writer.finish(Time::new(frames, 30), || Ok(())).unwrap();
        });
        let baseline = rss_mib();
        let mut reader = Reader::open(&path).unwrap();
        let mut rss = Vec::new();
        let started = Instant::now();
        for index in 1..=frames {
            let frame = reader.read_video().unwrap().unwrap();
            assert_eq!(frame.rgba.len(), (width * height * 4) as usize);
            if index % 120 == 0 {
                rss.push(rss_mib());
            }
            std::hint::black_box(frame);
        }
        let speed = frames as f64 / started.elapsed().as_secs_f64();
        assert!(reader.read_video().unwrap().is_none());
        drop(reader);
        let peak = rss.iter().copied().fold(0.0, f64::max);
        eprintln!("synthetic {width}x{height} {frames} frames: {speed:.1} fps; RSS MiB before {baseline:.1}, samples {rss:.1?}, after {:.1}", rss_mib());
        assert!(peak < rss[0] + 100.0);
    }
}

#[test]
fn mac_copy_between_keyframes_and_crop_are_progressive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.mp4");
    fixture(&path, false, false, true);
    for cropped in [true, false] {
        let options = VideoEditOptions { start_s: 13.0 / 30., end_s: Some(43.0 / 30.), crop_norm: cropped.then_some([0., 0., 0.5, 1.]), ..Default::default() };
        let result = export_edited_video(&path, options, |_| {}).unwrap();
        let mp4 = crate::mp4_edit::inspect_compliance(&result.path).unwrap();
        assert!(mp4.is_progressive_faststart() && mp4.has_audio_mp4a, "{mp4:?}");
        assert!(!result.stream_copied, "removed frames must never be recoverable");
        assert_eq!(result.frames, 30);
        assert_eq!(result.width, if cropped { 160 } else { 320 });
    }
}

#[test]
fn mac_poster_looks_past_black_frames() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("dark.mp4");
    autoreleasepool(|_| {
        let writer = Writer::new(&path, unsafe { AVFileTypeMPEG4 }, 160, 90, 1_000_000, 4, false).unwrap();
        writer.start(Time::at(0.0)).unwrap();
        for index in 0..30 {
            wait(|| Writer::ready(&writer.video));
            writer
                .draw(Time::new(index, 30), |pixels| {
                    unsafe { std::ptr::write_bytes(pixels.data, if index < 15 { 0 } else { 200 }, pixels.height * pixels.stride) };
                    Ok(())
                })
                .unwrap();
        }
        writer.finish(Time::new(1, 1), || Ok(())).unwrap();
    });
    let (w, h, rgba) = extract_thumbnail(&path, 80).unwrap();
    assert_eq!((w, h), (80, 45));
    assert!(rgba[0] > 170);
}

#[test]
fn mac_recovery_saves_intact_prefix_once_without_overwriting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".orbiters-recording-test.mp4");
    fixture(&path, true, false, false);
    let bytes = fs::read(&path).unwrap();
    fs::write(&path, &bytes[..fragments(&bytes)[2] + 11]).unwrap();
    let edit = dir.path().join(".orbiters-edit-copy.mp4");
    fs::write(&edit, &bytes).unwrap();
    let occupied = dir.path().join("test.mp4");
    fs::write(&occupied, b"existing").unwrap();
    assert!(crate::recover_interrupted_recordings(dir.path()).is_empty());
    let file = fs::File::open(&path).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(60)).unwrap();
    file.lock().unwrap();
    assert!(crate::recover_interrupted_recordings(dir.path()).is_empty());
    drop(file);
    let recovered = crate::recover_interrupted_recordings(dir.path());
    assert_eq!(recovered, vec![dir.path().join("test (2).mp4")]);
    assert!(crate::mp4_edit::inspect_compliance(&recovered[0]).unwrap().is_progressive_faststart());
    assert!(probe_mp4(&recovered[0]).unwrap().video_frames > 0);
    assert_eq!(fs::read(occupied).unwrap(), b"existing");
    assert_eq!(fs::read(edit).unwrap(), bytes);
    assert!(!path.exists());
    assert!(crate::recover_interrupted_recordings(dir.path()).is_empty());
}

#[test]
fn stored_samples_are_only_the_kept_frames_even_without_edit_lists() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("numbered.mp4");
    fixture(&path, false, false, true);
    for (first, end, crop) in [(13, 60, false), (0, 43, false), (13, 43, false), (13, 43, true), (0, 60, false)] {
        let options = VideoEditOptions {
            start_s: first as f64 / 30.,
            end_s: Some(end as f64 / 30.),
            crop_norm: crop.then_some([0., 0., 0.5, 1.]),
            prefer_stream_copy: true,
            ..Default::default()
        };
        let result = export_edited_video(&path, options, |_| {}).unwrap();
        let (scale, times) = crate::mp4_edit::stored_sample_times(&result.path, b"vide");
        let kept = end - first;
        assert_eq!(times.len(), kept, "{first}..{end} cropped={crop}");
        for (frame, time) in times.iter().enumerate() {
            assert_eq!(time * 30, frame as u64 * u64::from(scale), "{first}..{end} frame {frame}");
        }
        let (rate, audio) = crate::mp4_edit::stored_sample_times(&result.path, b"soun");
        assert_eq!(rate, 48_000);
        // Fresh AAC has encoder priming and final packet padding. Account for
        // both, and check every packet's time independently of its edit list.
        let samples = kept * rate as usize / 30;
        let priming = 2112; // Apple AAC encoder delay, in PCM samples
        assert_eq!(audio.len(), (samples + priming).div_ceil(1024), "{first}..{end}");
        for (i, time) in audio.iter().enumerate() {
            assert_eq!(*time, i as u64 * 1024);
        }
        assert_eq!(result.stream_copied, first == 0 && end == 60 && !crop);
    }
}

#[test]
fn a_whole_file_export_cannot_restore_an_earlier_cuts_hidden_frames() {
    use crate::mp4_edit::{rewrite_faststart_with_edits, stored_sample_times, TrackEdits};
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.mp4");
    let edited = dir.path().join("edited.mp4");
    fixture(&original, false, false, false);
    rewrite_faststart_with_edits(&original, &edited, TrackEdits {
        duration_100ns: 10_000_000, video_offset_100ns: 5_000_000, write_elst: true, ..Default::default()
    }).unwrap();
    assert_eq!(stored_sample_times(&edited, b"vide").1.len(), 60);
    let result = export_edited_video(&edited, VideoEditOptions::default(), |_| {}).unwrap();
    assert_eq!(stored_sample_times(&result.path, b"vide").1.len(), 30);
    let mut reader = Reader::open(&result.path).unwrap();
    for frame in 15..45 {
        assert_eq!(number(&reader.read_video().unwrap().unwrap().rgba), frame);
    }
    assert!(reader.read_video().unwrap().is_none());
}
