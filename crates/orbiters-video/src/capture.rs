//! Records the already-published VRChat camera with its process audio and optional microphone.
use crate::encoder::{enable_multithread, EncoderConfig, MfEncoder};
use crate::mixer::{AudioMixer, AudioPacket, SAMPLE_RATE};
use crate::{check_disk_space, reserve_video, video_base, RecordConfig, RecordResult, RecordSource, RecordingControl, StopReason, MIN_LIVE_FREE_BYTES};
use anyhow::{anyhow, Context};
use orbiters_audio::{AudioSource, Options as AudioOptions};
use orbiters_core::clock::now_ns;
use orbiters_core::video::{output_dimensions, target_bitrate_bps};
use orbiters_i18n::tr;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};

struct Audio {
    packets: crossbeam_channel::Receiver<AudioPacket>,
    stop: Arc<AtomicBool>,
    workers: Vec<std::thread::JoinHandle<anyhow::Result<()>>>,
}

impl Audio {
    fn open(config: &RecordConfig, control: &Arc<RecordingControl>) -> anyhow::Result<Self> {
        let (tx, packets) = crossbeam_channel::bounded(32);
        let mut audio = Self { packets, stop: Arc::new(AtomicBool::new(false)), workers: Vec::new() };
        let mic = config.settings.record_mic.then(|| AudioSource::Mic(config.mic_id.clone()));
        for source in std::iter::once(AudioSource::Process(config.vrchat_pid)).chain(mic) {
            let tx = tx.clone();
            let stop = audio.stop.clone();
            let control = control.clone();
            audio.workers.push(std::thread::Builder::new().name("video-audio".into()).spawn(move || {
                let opts = AudioOptions { rate: Some(SAMPLE_RATE), ..Default::default() };
                let channels = if matches!(source, AudioSource::Mic(_)) { 1 } else { 2 };
                let (_, ended) = orbiters_audio::capture_packets(
                    &source,
                    &opts,
                    &stop,
                    |_, _| Ok(()),
                    |p| {
                        if !control.visible(now_ns()) {
                            return Ok(());
                        }
                        if !p.timestamp_error {
                            if let Some(samples) = p.samples {
                                let _ = tx.try_send(AudioPacket { at_ns: p.at_ns, samples: samples.to_vec(), channels, frames: p.frames });
                            }
                        }
                        Ok(())
                    },
                )?;
                match ended {
                    orbiters_audio::Ended::Lost(why) | orbiters_audio::Ended::Refused(why) => anyhow::bail!("{why}"),
                    _ => Ok(()),
                }
            })?);
        }
        Ok(audio)
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

pub(crate) fn run_recording(config: RecordConfig, control: Arc<RecordingControl>, progress: impl FnMut(&Path, &str, u64)) -> anyhow::Result<RecordResult> {
    let senders = orbiters_spout::list_senders();
    let name = orbiters_core::video::camera_sender(senders.iter().map(String::as_str), &config.spout_sender)
        .ok_or_else(|| anyhow!("{}", tr("In VRChat's camera, choose Stream mode and enable Spout Stream, then press Video again.")))?;
    record_sender(&config, &control, name, progress)
}

fn record_sender(
    config: &RecordConfig,
    control: &Arc<RecordingControl>,
    name: &str,
    mut progress: impl FnMut(&Path, &str, u64),
) -> anyhow::Result<RecordResult> {
    let dir = &config.settings.dir;
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    check_disk_space(dir)?;
    let process = unsafe { OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE, false, config.vrchat_pid)?.0) };
    let mut receiver = orbiters_spout::Receiver::for_video()?;
    let info = receiver.connect(name)?;
    anyhow::ensure!(info.width >= 2 && info.height >= 2, "{}", tr("Unsupported video size or frame rate."));
    let device = receiver.device().clone();
    enable_multithread(receiver.context());
    let (crop, w, h) = output_dimensions(info.width, info.height, config.settings.resolution, config.settings.framing, config.settings.crop_to_guide);
    let fps = config.settings.fps.as_u32();
    let base = video_base(&config.world_name);
    let path = reserve_video(dir, &base).with_context(|| dir.display().to_string())?;
    let settings = EncoderConfig {
        path: path.clone(),
        out_width: w,
        out_height: h,
        fps,
        bitrate_bps: target_bitrate_bps(w, h, config.settings.fps, config.settings.quality),
        with_audio: true,
        fragmented: true,
    };
    let encoder = MfEncoder::open(settings, Some((device.clone(), receiver.context().clone())));
    let mut submitted = false;
    let result = (|| {
        let mut encoder = encoder?;
        let epoch = now_ns();
        anyhow::ensure!(control.visible(epoch), "{}", tr("Video recording already stopped."));
        let mut audio = Audio::open(config, control)?;
        let mut mixer = AudioMixer::new(epoch);
        let mut last_disk = Instant::now();
        let mut next_slot = 0;
        let mut last_tex = None;
        let mut cpu = info.format == orbiters_spout::formats::R16G16B16A16_FLOAT;
        let mut last_frame_ns = epoch;
        let mut last_end = epoch;
        let mut reported = None;
        let mut audio_count = audio.workers.len() as u32;
        let mut lost_audio = false;
        let mut reason = loop {
            let now = now_ns();
            if !control.visible(now) {
                break StopReason::User;
            }
            if unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 0) } != WAIT_TIMEOUT {
                break StopReason::VrchatClosed;
            }
            if now.saturating_sub(last_frame_ns) > 2_000_000_000 {
                break StopReason::Error(tr("The camera stopped delivering video frames.").into());
            }
            if last_disk.elapsed() >= Duration::from_secs(2) {
                last_disk = Instant::now();
                match orbiters_core::disk::free_space(dir) {
                    None => break StopReason::Error(tr("Could not check free disk space.").into()),
                    Some(free) if free < MIN_LIVE_FREE_BYTES => break StopReason::LowDisk,
                    _ => {}
                }
            }
            let slot = (now - epoch) * u64::from(fps) / 1_000_000_000;
            if slot < next_slot {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            next_slot = slot + 1;
            let pts = (slot * 10_000_000 / u64::from(fps)) as i64;
            let duration = (next_slot * 10_000_000 / u64::from(fps)) as i64 - pts;
            match receiver.grab_snapshot() {
                Ok(Some((tex, current))) => {
                    if current != info || receiver.device() != &device {
                        break StopReason::Error(tr("The camera stream changed.").into());
                    }
                    last_frame_ns = now;
                    last_tex = Some(tex);
                }
                Ok(None) if receiver.info() == Some(&info) => {}
                Ok(None) => break StopReason::Error(tr("The camera stream changed.").into()),
                Err(e) => break StopReason::Error(e.to_string()),
            }
            let Some(tex) = &last_tex else { continue };
            if !cpu {
                if let Err(e) = encoder.write_gpu_frame(tex, crop, pts, duration) {
                    if submitted {
                        break StopReason::Error(e.to_string());
                    }
                    cpu = true;
                }
            }
            if cpu {
                let frame = receiver.read_snapshot(|f| {
                    encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, f.order == orbiters_spout::ChannelOrder::Bgra, crop, pts, duration)
                });
                if let Err(e) = frame.map_err(anyhow::Error::from).and_then(|written| written) {
                    break StopReason::Error(e.to_string());
                }
            }
            submitted = true;
            last_end = epoch + ((pts + duration) as u64) * 100;
            let seconds = (now - epoch) / 1_000_000_000;
            if reported != Some(seconds) {
                progress(&path, name, seconds);
                reported = Some(seconds);
            }
            if let Some(i) = audio.workers.iter().position(|w| w.is_finished()) {
                let worker = audio.workers.swap_remove(i);
                let _ = worker.join();
                audio_count -= 1;
                lost_audio = true;
            }
            for packet in audio.packets.try_iter().take(32) {
                mixer.push(&packet, 1.0);
            }
            let mut failed = None;
            for chunk in mixer.drain_until(now, 60_000_000) {
                if let Err(e) = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns) {
                    failed = Some(e);
                    break;
                }
            }
            if let Some(e) = failed {
                break StopReason::Error(format!("{e:#}"));
            }
        };
        audio.stop.store(true, Ordering::Release);
        for worker in audio.workers.drain(..) {
            if !matches!(worker.join(), Ok(Ok(()))) {
                lost_audio = true;
            }
        }
        for packet in audio.packets.try_iter() {
            mixer.push(&packet, 1.0);
        }
        for chunk in mixer.drain_until(last_end, 0) {
            if let Err(e) = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns) {
                reason = StopReason::Error(format!("{e:#}"));
                break;
            }
        }
        let frames = encoder.video_frames();
        let stats = encoder.finalize()?;
        anyhow::ensure!(frames > 0, "{}", tr("The camera stopped delivering video frames."));
        let bytes = std::fs::metadata(&path)?.len();
        let published = crate::publish_video(&path, &base)?;
        Ok(RecordResult {
            path: published,
            source: RecordSource::Spout(name.to_owned()),
            duration_s: (last_end - epoch) as f64 / 1e9,
            frames,
            width: w,
            height: h,
            bytes,
            hardware_encoder: stats.hardware_encoder,
            audio_tracks: audio_count,
            stopped_reason: reason,
            audio_incomplete: lost_audio,
        })
    })();
    if result.is_err() && !submitted {
        let _ = std::fs::remove_file(&path);
    }
    result.with_context(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiters_core::video::{FramingGuide, VideoFps, VideoSettings};

    #[test]
    fn lost_indicator_finalizes_the_published_clip_with_a_paused_odd_sized_camera() {
        verify_interrupted_recording(false);
    }

    #[test]
    fn closing_the_recorded_process_finalizes_while_the_sender_and_indicator_stay_up() {
        verify_interrupted_recording(true);
    }

    fn verify_interrupted_recording(close_process: bool) {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        // A private child waits on its own input. Closing the pipe exits it normally.
        let mut game = close_process.then(|| {
            Command::new("cmd.exe")
                .args(["/d", "/q"])
                .creation_flags(0x0800_0000)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap()
        });
        let name = format!("Orbiters-Video-Test-{}-{}", std::process::id(), now_ns());
        let mut sender = orbiters_spout::Sender::new(&name, 321, 181).unwrap();
        sender.send_rgba(&vec![128; 321 * 181 * 4]).unwrap();
        let dir = std::env::temp_dir().join(format!("{name}-{}", now_ns()));
        let config = RecordConfig {
            world_name: "Test/Camera".into(),
            settings: VideoSettings { dir: dir.clone(), crop_to_guide: true, framing: FramingGuide::Ratio1x1, fps: VideoFps::Fps30, ..Default::default() },
            vrchat_pid: game.as_ref().map_or_else(std::process::id, |c| c.id()),
            spout_sender: name.clone(),
            mic_id: None,
        };
        let control = Arc::new(RecordingControl::default());
        let delivered = Arc::new(AtomicBool::new(false));
        // Keep the indicator alive through setup. A deadline also bounds a failed exit detector.
        let result = std::thread::scope(|scope| {
            let beat = &control;
            let done = &delivered;
            let refresh = scope.spawn(move || {
                let until = Instant::now() + Duration::from_secs(20);
                while !done.load(Ordering::Acquire) && Instant::now() < until {
                    beat.shown(now_ns());
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
            control.shown(now_ns());
            let result = record_sender(&config, &control, &name, |partial, _, seconds| {
                assert!(!crate::is_finished_video(partial));
                if let Some(game) = game.as_mut() {
                    if seconds >= 1 {
                        drop(game.stdin.take());
                    }
                } else {
                    delivered.store(true, Ordering::Release);
                }
            });
            delivered.store(true, Ordering::Release);
            refresh.join().unwrap();
            result.unwrap()
        });
        if let Some(mut game) = game {
            drop(game.stdin.take());
            assert!(game.wait().unwrap().success());
            assert_eq!(result.stopped_reason, StopReason::VrchatClosed);
        } else {
            assert_eq!(result.stopped_reason, StopReason::User);
        }
        let info = crate::probe_mp4(&result.path).unwrap();
        assert_eq!((info.width, info.height), (180, 180));
        assert_eq!(info.video_frames, result.frames);
        assert!(info.video_frames > 4 && info.has_audio && info.audio_packets > 0, "{info:?}");
        assert!((info.duration_s - result.duration_s).abs() < 0.1, "{info:?} {result:?}");
        assert!(crate::is_finished_video(&result.path));
        std::fs::remove_file(result.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
