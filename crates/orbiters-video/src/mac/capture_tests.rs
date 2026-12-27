use crate::mixer::AudioPacket;
use super::*;
use orbiters_core::video::{CropRect, FramingGuide, VideoFps, VideoResolution};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::process::Command;
use std::process::Stdio;

struct Temp(tempfile::TempDir);

impl Temp {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn helper(&self, name: &str) -> PathBuf {
        let path = self.0.path().join(name);
        let status = Command::new("xcrun")
            .args([
                "clang",
                "-fobjc-arc",
                "-Wno-deprecated-declarations",
                "-framework",
                "AppKit",
                "-framework",
                "AVFoundation",
                "-framework",
                "CoreMedia",
                "-framework",
                "CoreVideo",
            ])
            .arg(format!("src/mac/proof/{name}.m"))
            .arg("-o")
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        path
    }

    fn read(&self, path: &Path) -> Value {
        let output = Command::new(self.helper("read")).arg(path).output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let data = serde_json::from_slice(&output.stdout).unwrap();
        eprintln!("{data}");
        data
    }
}

fn settings(dir: &Path, fps: VideoFps) -> VideoSettings {
    VideoSettings { dir: dir.into(), fps, resolution: VideoResolution::Source, framing: FramingGuide::Ratio1x1, crop_to_guide: true, microphone: false, ..Default::default() }
}

fn synthetic(path: &Path, count: u64) -> Result<Recording> {
    let settings = settings(path.parent().unwrap(), VideoFps::Fps30);
    let mut pixels = vec![0u8; 648 * 361 * 4];
    fn picture(at: u64, pixels: &[u8]) -> Picture<'_> {
        Picture { at, width: 641, height: 361, stride: 648 * 4, bgra: true, pixels }
    }
    let mut movie = Recording::start(&settings, path.into(), &picture(0, &[]), true, || 0)?;
    let mut chunk = 0;
    for index in 0..count {
        let at = (index * 1_000_000_000).div_ceil(30);
        for row in pixels.chunks_exact_mut(648 * 4) {
            let color = if index < 15 { [0, 0, 240, 255] } else { [0, 240, 0, 255] };
            for pixel in row[140 * 4..500 * 4].chunks_exact_mut(4) {
                pixel.copy_from_slice(&color);
            }
            let stripe = 145 + index as usize % 150;
            row[stripe * 4..stripe * 4 + 4].copy_from_slice(&[240, 0, 0, 255]);
        }
        movie.step(&settings, at, Some(picture(at, &pixels)))?;
        while chunk * 20_000_000 + 30_000_000 <= at || (index + 1 == count && chunk * 20_000_000 < at + 40_000_000) {
            let samples: Vec<_> = (0..960).map(|pos| if chunk < 25 { 0. } else { (pos as f32 * std::f32::consts::TAU / 48.).sin() * 0.25 }).collect();
            let at_ns = chunk * 20_000_000;
            let stereo = samples.iter().flat_map(|sample| [*sample, *sample]).collect();
            movie.mixer.push(&AudioPacket { at_ns, frames: 960, channels: 1, samples }, 1.);
            movie.mixer.push(&AudioPacket { at_ns, frames: 960, channels: 2, samples: stereo }, 1.);
            chunk += 1;
        }
        movie.drain(at, 60_000_000)?;
    }
    Ok(movie)
}

#[test]
fn hardware_crop_clock_and_no_replace() -> Result<()> {
    assert!(crate::can_record());
    let dir = Temp::new();
    let partial = dir.0.path().join(".orbiters-recording-test.mp4");
    let mut movie = synthetic(&partial, 90)?;
    movie.finish(3_000_000_000)?;
    let stats = movie.writer.finalize()?;
    assert!(stats.hardware_encoder && stats.fragmented);
    assert_eq!((stats.video_frames, stats.audio_samples), (90, 144000));
    let collision = dir.0.path().join("movie.mp4");
    std::fs::write(&collision, b"mine")?;
    assert!(synthetic(&collision, 1).is_err());
    let published = publish(&partial, "movie")?;
    assert_eq!(std::fs::read(collision)?, b"mine");
    assert_eq!(published, dir.0.path().join("movie (2).mp4"));
    let data = dir.read(&published);
    assert_eq!(data["h264"], true);
    assert_eq!(data["aac"], true);
    assert_eq!(data["width"], 360);
    assert_eq!(data["height"], 360);
    assert_eq!(data["frames"], 90);
    assert!((data["fps"].as_f64().unwrap() - 30.).abs() < 0.1);
    assert!((data["duration"].as_f64().unwrap() - 3.).abs() < 0.025);
    assert!((data["videoEnd"].as_f64().unwrap() - data["audioEnd"].as_f64().unwrap()).abs() < 0.025);
    assert!((data["tone"].as_f64().unwrap() - 0.5).abs() < 0.025);
    assert!((data["tone"].as_f64().unwrap() - data["green"].as_f64().unwrap()).abs() < 0.025);
    assert!(data["edge"][0].as_u64().unwrap() > 200 && data["final"][1].as_u64().unwrap() > 200);
    Ok(())
}

#[test]
fn drop_flushes_rgba_after_rejected_short_input() -> Result<()> {
    let dir = Temp::new();
    let path = dir.0.path().join("sub/movie.mp4");
    let mut writer = AvEncoder::open(EncoderConfig {
        path: path.clone(),
        out_width: 321,
        out_height: 241,
        fps: 30,
        bitrate_bps: 1_500_000,
        with_audio: false,
        fragmented: true,
    })?;
    let crop = CropRect { x: 0, y: 0, width: 320, height: 240 };
    let pixels = [255, 0, 0, 255].repeat(320 * 240);
    assert!(writer.write_rgba_frame(&pixels[..pixels.len() - 1], 320, 240, 1280, false, crop, 0, 333333).is_err());
    writer.write_black_frame(0, 333333)?;
    writer.write_rgba_frame(&pixels, 320, 240, 1280, false, crop, 333333, 333333)?;
    drop(writer);
    let data = dir.read(&path);
    assert_eq!(data["frames"], 2);
    assert_eq!(data["width"], 320);
    assert_eq!(data["height"], 240);
    assert!(data["first"][0].as_u64().unwrap() < 15 && data["final"][0].as_u64().unwrap() > 200);
    assert!(crate::is_start_condition_error(&crate::check_disk_space_at(dir.0.path(), u64::MAX).unwrap_err()));
    Ok(())
}

#[test]
#[ignore = "isolated throughput and memory measurement, allocates a 127 MiB input"]
fn measure_hardware_writer() -> Result<()> {
    fn resources() -> (f64, i64) {
        let mut usage = std::mem::MaybeUninit::uninit();
        assert_eq!(unsafe { libc::getrusage(libc::RUSAGE_SELF, usage.as_mut_ptr()) }, 0);
        let usage = unsafe { usage.assume_init() };
        let seconds = |value: libc::timeval| value.tv_sec as f64 + value.tv_usec as f64 * 1e-6;
        (seconds(usage.ru_utime) + seconds(usage.ru_stime), usage.ru_maxrss / 1048576)
    }
    let dir = Temp::new();
    for (width, height, output_width, output_height) in [(1920, 1080, 1920, 1080), (3840, 2160, 3840, 2160), (7680, 4320, 1920, 1080)] {
        let crop = CropRect { x: 0, y: 0, width, height };
        let path = dir.0.path().join(format!("{width}.mp4"));
        let stride = width as usize * 4;
        let mut pixels = vec![128; stride * height as usize];
        let mut writer = AvEncoder::open(EncoderConfig {
            path: path.clone(),
            out_width: output_width + 1,
            out_height: output_height + 1,
            fps: 60,
            bitrate_bps: 35_000_000,
            with_audio: false,
            fragmented: true,
        })?;
        let (before, baseline) = resources();
        let start = Instant::now();
        for index in 0..120 {
            let offset = index as usize * stride * 4;
            pixels[offset..offset + stride * 4].fill(240);
            let at = index * 10_000_000 / 60;
            writer.write_rgba_frame(&pixels, width, height, stride, true, crop, at, (index + 1) * 10_000_000 / 60 - at)?;
        }
        let stats = writer.finalize()?;
        let elapsed = start.elapsed().as_secs_f64();
        let (after, peak) = resources();
        eprintln!(
            "{width} -> {output_width}, {:.1} fps, {:.1}% CPU, peak RSS {peak} MiB (previous peak {baseline})",
            120. / elapsed,
            100. * (after - before) / elapsed
        );
        if width == 7680 {
            assert!(peak - baseline < 126, "unexpected full-size 8K intermediate");
        }
        assert_eq!((stats.out_width, stats.out_height), (output_width, output_height));
        let data = dir.read(&path);
        assert_eq!(data["frames"], 120);
        assert_eq!(data["width"], output_width);
        assert_eq!(data["height"], output_height);
        assert!((data["fps"].as_f64().unwrap() - 60.).abs() < 0.1);
    }
    Ok(())
}

#[test]
fn interrupted_writer_keeps_complete_fragments() -> Result<()> {
    const DESTINATION: &str = "ORBITERS_TEST_CRASH_MOVIE";
    if let Some(path) = std::env::var_os(DESTINATION) {
        let _movie = synthetic(Path::new(&path), 105)?;
        std::process::exit(42);
    }
    let dir = Temp::new();
    let path = dir.0.path().join(".orbiters-recording-cut.mp4");
    let status = Command::new(std::env::current_exe()?)
        .args(["--exact", "capture::tests::interrupted_writer_keeps_complete_fragments"])
        .env(DESTINATION, &path)
        .status()?;
    assert_eq!(status.code(), Some(42));
    let data = dir.read(&path);
    assert!(data["frames"].as_u64().unwrap() >= 30 && data["duration"].as_f64().unwrap() >= 1.);
    std::fs::File::open(&path)?.set_modified(std::time::SystemTime::now() - Duration::from_secs(60))?;
    let recovered = crate::recover_interrupted_recordings(dir.0.path());
    assert_eq!(recovered, vec![dir.0.path().join("cut.mp4")]);
    let mp4 = crate::mp4_edit::inspect_compliance(&recovered[0])?;
    assert!(mp4.is_progressive_faststart() && mp4.has_audio_mp4a, "{mp4:?}");
    assert_eq!(crate::probe_mp4(&recovered[0])?.video_frames, data["frames"].as_u64().unwrap());
    Ok(())
}

fn while_visible(run: impl FnOnce(Arc<RecordingControl>) -> Result<RecordResult>) -> Result<RecordResult> {
    let control = Arc::new(RecordingControl::default());
    control.shown(now_ns());
    let visible = control.clone();
    let heartbeat = std::thread::spawn(move || {
        let started = Instant::now();
        while !visible.stopped() && started.elapsed() < Duration::from_secs(15) {
            visible.shown(now_ns());
            std::thread::sleep(Duration::from_millis(100));
        }
    });
    let result = run(control.clone());
    control.stop();
    heartbeat.join().unwrap();
    result
}

#[test]
fn a_late_poll_holds_the_previous_picture_until_the_new_slot() -> Result<()> {
    let dir = Temp::new();
    let path = dir.0.path().join("late.mp4");
    let mut movie = synthetic(&path, 1)?;
    let settings = settings(dir.0.path(), VideoFps::Fps30);
    let pixels = [0, 245, 0, 255].repeat(640 * 360);
    movie.step(&settings, 100_000_000, Some(Picture { at: 100_000_000, width: 640, height: 360, stride: 2560, pixels: &pixels, bgra: true }))?;
    movie.finish(133_333_334)?;
    movie.writer.finalize()?;
    let data = dir.read(&path);
    assert_eq!(data["frames"], 4);
    assert_eq!(data["pictures"], 2);
    assert!((data["green"].as_f64().unwrap() - 0.1).abs() < 0.00002);
    Ok(())
}

#[test]
#[ignore = "isolated 60 Hz sources; needs existing Screen Recording permission and a graphical session"]
fn fixed_rate_movies_keep_motion_and_timestamps() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    std::fs::set_permissions(dir.0.path(), std::fs::Permissions::from_mode(0o700))?;
    let mut app = Command::new(dir.helper("windows")).arg("animate").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let line = BufReader::new(app.stdout.take().unwrap()).lines().next().unwrap()?;
    let ids: Vec<u32> = line.split_whitespace().map(|text| text.parse().unwrap()).collect();
    let owner = app.id();
    let hwnd = Some(ids[0] as isize);
    let read = dir.helper("read");
    let policy = |flag: &str| -> Result<()> {
        let status = Command::new("taskpolicy").args([flag, "-p", &std::process::id().to_string()]).status()?;
        ensure!(status.success(), "taskpolicy {flag}: {status}");
        Ok(())
    };
    let mut passed = true;
    for target in [VideoTarget::SpoutCamera, VideoTarget::DesktopWindow { hwnd }, VideoTarget::DesktopScreen { hwnd }] {
        for fps in [VideoFps::Fps60, VideoFps::Fps30] {
            let session = tempfile::tempdir()?;
            std::fs::set_permissions(session.path(), std::fs::Permissions::from_mode(0o700))?;
            let sender = if matches!(target, VideoTarget::SpoutCamera) {
                let mut sender = Command::new("python3").arg("src/mac/proof/sender.py").arg(session.path()).arg("animate").stdout(Stdio::piped()).spawn()?;
                assert_eq!(BufReader::new(sender.stdout.take().unwrap()).lines().next().unwrap()?, "ready");
                orbiters_spout::set_session(Some(orbiters_spout::Session { shared: session.path().into(), guest_tmp: session.path().into() }));
                Some(sender)
            } else {
                ensure!(orbiters_core::mac_windows::screen_recording() == Some(true), "Screen Recording unavailable");
                None
            };
            let options = RecordingOptions::default();
            let panels = options.panels.clone();
            let config = RecordConfig {
                world_name: String::new(),
                settings: VideoSettings { crop_to_guide: false, ..settings(dir.0.path(), fps) },
                target: target.clone(),
                spout_sender: "VRCSender1".into(),
                vrchat_pid: owner,
                mic_id: None,
            };
            policy("-b")?;
            let result = while_visible(|control| record_with_options(config, control.clone(), |progress| {
                if progress.seconds == 1 {
                    panels.lock().unwrap().push(PanelWindow { id: ids[1], owner });
                }
                if progress.seconds >= 4 {
                    control.stop();
                }
            }, options));
            policy("-B")?;
            orbiters_spout::set_session(None);
            let movie = result?;
            if let Some(mut sender) = sender {
                assert!(sender.wait()?.success());
            }
            let rate = fps.as_u32();
            let output = Command::new(&read).arg(movie.path).arg(rate.to_string()).output()?;
            ensure!(output.status.success(), "{output:?}");
            let data: Value = serde_json::from_slice(&output.stdout)?;
            let motion = data["pictures"].as_f64().unwrap() / movie.duration_s;
            eprintln!("{target:?} {rate}: {motion:.2} distinct/s {data}");
            passed &= motion > rate as f64 * 0.90 && data["timingError"].as_f64().unwrap() < 0.00002 && data["frames"] == movie.frames;
            passed &= (data["green"].as_f64().unwrap() >= 1.) == matches!(target, VideoTarget::DesktopScreen { .. });
        }
    }
    drop(app.stdin.take());
    app.wait()?;
    assert!(passed);
    Ok(())
}

#[test]
fn shared_memory_stall_close_reopen_resize_and_disconnect() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = Temp::new();
    std::fs::set_permissions(dir.0.path(), std::fs::Permissions::from_mode(0o700))?;
    let mut sender = Command::new("python3").arg("src/mac/proof/sender.py").arg(dir.0.path()).stdout(Stdio::piped()).spawn()?;
    let mut output = BufReader::new(sender.stdout.take().unwrap()).lines();
    assert_eq!(output.next().unwrap()?, "ready");
    orbiters_spout::set_session(Some(orbiters_spout::Session { shared: dir.0.path().to_path_buf(), guest_tmp: dir.0.path().to_path_buf() }));
    let config = RecordConfig {
        world_name: String::new(),
        settings: VideoSettings { crop_to_guide: false, ..settings(dir.0.path(), VideoFps::Source) },
        target: VideoTarget::SpoutCamera,
        spout_sender: "VRCSender1".into(),
        vrchat_pid: 0,
        mic_id: None,
    };
    let result = while_visible(|control| {
        crate::record(
            config,
            control.clone(),
            |progress| {
                assert!(!progress.no_game_sound);
                assert!(!crate::is_finished_video(progress.path));
                if progress.seconds >= 2 {
                    control.stop();
                }
            },
            || panic!(),
        )
    });
    orbiters_spout::set_session(None);
    let result = result?;
    assert!(sender.wait()?.success());
    assert_eq!(output.next().unwrap()?, "disconnected");
    assert_eq!(result.stopped_reason, StopReason::User);
    assert!(result.audio_incomplete && !result.no_game_sound && result.audio_tracks == 0);
    let data = dir.read(&result.path);
    assert!((7..=11).contains(&result.frames));
    assert_eq!(data["frames"], result.frames);
    assert_eq!(data["aac"], false);
    assert_eq!(data["width"], 640);
    assert_eq!(data["height"], 360);
    assert!(data["first"][0].as_u64().unwrap() > 200 && data["final"][1].as_u64().unwrap() > 200);
    assert!(data["finalEdge"][1].as_u64().unwrap() < 15);
    Ok(())
}

#[test]
#[ignore = "needs existing Screen Recording permission and a graphical session; never prompts"]
fn only_selected_windows_resize_and_close() -> Result<()> {
    ensure!(orbiters_core::mac_windows::screen_recording() == Some(true), "Screen Recording unavailable");
    let dir = Temp::new();
    let mut app = Command::new(dir.helper("windows")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let line = BufReader::new(app.stdout.take().unwrap()).lines().next().unwrap()?;
    let ids: Vec<u32> = line.split_whitespace().map(|text| text.parse().unwrap()).collect();
    let owner = app.id();
    let mut commands = app.stdin.take().unwrap();
    let options = RecordingOptions::default();
    let mut window = autoreleasepool(|_| Window::open(ids[0], owner, Some(options.clone()), Arc::new(RecordingControl::default())))?;
    let read = |source: &mut Window, channel: usize| -> Result<u32> {
        let start = Instant::now();
        loop {
            let mut width = 0;
            autoreleasepool(|_| {
                source.poll(|frame| {
                    let center = frame.stride * (frame.height as usize / 2) + frame.width as usize / 2 * 4;
                    let pixel = &frame.pixels[center..center + 4];
                    eprintln!("{}x{} center {pixel:?}", frame.width, frame.height);
                    assert!(pixel[0] < 60, "unselected blue window leaked");
                    if pixel[channel] > 180 {
                        width = frame.width;
                    }
                    Ok(())
                })
            })?;
            if width > 0 {
                return Ok(width);
            }
            ensure!(start.elapsed() < Duration::from_secs(4), "window timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    read(&mut window, 2)?;
    options.panels.lock().unwrap().push(PanelWindow { id: ids[1], owner });
    read(&mut window, 1)?;
    options.panels.lock().unwrap().clear();
    let width = read(&mut window, 2)?;
    commands.write_all(b"r")?;
    let start = Instant::now();
    while read(&mut window, 1)? < width * 11 / 10 {
        assert!(start.elapsed() < Duration::from_secs(5));
    }
    drop(window);
    let config = RecordConfig {
        world_name: String::new(),
        settings: VideoSettings { crop_to_guide: false, ..settings(dir.0.path(), VideoFps::Fps30) },
        target: VideoTarget::DesktopScreen { hwnd: Some(ids[0] as isize) },
        spout_sender: String::new(),
        vrchat_pid: owner,
        mic_id: None,
    };
    let captured = while_visible(|control| {
        record_with_options(
            config,
            control.clone(),
            |progress| {
                assert!(!progress.no_game_sound);
                if progress.seconds == 1 {
                    commands.write_all(b"c").unwrap();
                }
                if progress.seconds >= 5 {
                    control.stop();
                }
            },
            options.clone(),
        )
    });
    drop(commands);
    assert!(app.wait()?.success());
    let captured = captured?;
    assert!(matches!(captured.stopped_reason, StopReason::Error(_)));
    assert!(options.receiving_game_audio.load(Ordering::Acquire));
    assert_eq!(captured.audio_tracks, 1);
    let data = dir.read(&captured.path);
    assert_eq!(data["aac"], true);
    assert!(data["first"][0].as_u64().unwrap() > 200 && data["first"][1].as_u64().unwrap() > 200);
    assert!(data["first"][2].as_u64().unwrap() < 60);
    assert!((data["videoEnd"].as_f64().unwrap() - data["audioEnd"].as_f64().unwrap()).abs() < 0.025);
    Ok(())
}

#[test]
fn mac_published_recording_has_a_front_index() -> Result<()> {
    let dir = Temp::new();
    let partial = dir.0.path().join(".orbiters-recording-test.mp4");
    let mut movie = synthetic(&partial, 90)?;
    movie.finish(3_000_000_000)?;
    movie.writer.finalize()?;
    let published = publish(&partial, "movie")?;
    let mp4 = crate::mp4_edit::inspect_compliance(&published)?;
    assert!(mp4.is_progressive_faststart() && mp4.has_audio_mp4a, "{mp4:?}");
    assert_eq!(crate::probe_mp4(&published)?.video_frames, 90);
    Ok(())
}

/// Every sound track of the movie at `path`: whether a player uses it by itself, the pitch of each quarter of a second (0: silent), and
/// its seconds.
pub(crate) fn sounds(path: &Path) -> Vec<(bool, Vec<u64>, f64)> {
    let output = Command::new(Temp::new().helper("sounds")).arg(path).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let tracks: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap();
    tracks.iter().map(|t| (t["on"].as_bool().unwrap(), t["hz"].as_array().unwrap().iter().map(|hz| hz.as_u64().unwrap()).collect(), t["seconds"].as_f64().unwrap())).collect()
}

/// Batch 1246: the game (1000 Hz here) is the first track and the one a player uses, the microphone (440 Hz) the second; turned off or
/// pulled out halfway, the video goes on and only the second is silent from there, to the end. A copy, cut or cropped, has its part of both.
#[test]
fn a_video_has_the_game_and_the_microphone_as_two_sound_tracks() -> Result<()> {
    for unplugged in [false, true] {
        two_sound_tracks(unplugged)?;
    }
    Ok(())
}

fn two_sound_tracks(unplugged: bool) -> Result<()> {
    let dir = Temp::new();
    let partial = dir.0.path().join(".orbiters-recording-test.mp4");
    let settings = VideoSettings { microphone: true, ..settings(dir.0.path(), VideoFps::Fps30) };
    let pixels = vec![90u8; 640 * 360 * 4];
    let picture = |at| Picture { at, width: 640, height: 360, stride: 2560, pixels: &pixels, bgra: true };
    let mut movie = Recording::start(&settings, partial.clone(), &picture(0), true, || 0)?;
    let (microphone, control) = (crate::mic::tests::StandIn::default(), Arc::new(RecordingControl::default()));
    movie.mic = Some(Mic::new(0, control.clone(), microphone.listen()));
    microphone.opens(1);
    for index in 0..150u64 {
        let at = index * 20_000_000;
        if index == 75 {
            if unplugged {
                microphone.unplugged.store(true, Ordering::SeqCst);
                microphone.opens(0);
            } else {
                control.mic(false);
            }
        }
        movie.step(&settings, at, Some(picture(at)))?;
        let samples = (0..960).flat_map(|i| [(i as f32 * std::f32::consts::TAU / 48.).sin() * 0.25; 2]).collect();
        movie.mixer.push(&AudioPacket { at_ns: at, frames: 960, channels: 2, samples }, 1.);
        microphone.at(at);
        movie.drain(at, 60_000_000)?;
    }
    movie.mic.as_mut().unwrap().stop();
    movie.finish(3_000_000_000)?;
    movie.writer.finalize()?;
    let video = publish(&partial, "movie")?;

    let near = |hz: &[u64], wanted: u64| hz.iter().all(|hz| hz.abs_diff(wanted) <= wanted / 25);
    let heard = sounds(&video);
    assert_eq!(heard.iter().map(|t| t.0).collect::<Vec<_>>(), [true, false], "{heard:?}");
    assert!(near(&heard[0].1[1..11], 1000), "{heard:?}");
    assert!(near(&heard[1].1[1..5], 440) && near(&heard[1].1[7..11], 0), "{heard:?}");

    crate::voice::tests::whole_to_the_end(&video, 3.);

    // N4N0's own player plays the first.
    use crate::player::MediaBackend as _;
    let mut reader = crate::probe::Reader::open(&video)?;
    let mut game = Vec::new();
    while let Some(packet) = reader.read_audio()? {
        game.extend(packet.samples);
    }
    let left: Vec<f32> = game.chunks(2).skip(12_000).take(48_000).map(|s| s[0]).collect();
    let rises = left.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
    assert!(rises.abs_diff(1000) < 10, "{rises} Hz");

    for crop_norm in [None, Some([0.1, 0.1, 0.9, 0.9])] {
        let options = crate::edit::VideoEditOptions { start_s: 0.75, end_s: Some(2.5), crop_norm, ..Default::default() };
        let copy = crate::edit::export_edited_video(&video, options, |_| {})?;
        crate::voice::tests::whole_to_the_end(&copy.path, 1.75);
        let heard = sounds(&copy.path);
        assert_eq!(heard.iter().map(|t| t.0).collect::<Vec<_>>(), [true, false], "{heard:?}");
        assert!(near(&heard[0].1[1..6], 1000), "{heard:?}");
        assert!((heard[0].2 - heard[1].2).abs() < 0.01, "the voice stays with the game's sound: {heard:?}");
        assert!(near(&heard[1].1[..2], 440) && near(&heard[1].1[4..6], 0), "{heard:?}");
    }
    Ok(())
}
