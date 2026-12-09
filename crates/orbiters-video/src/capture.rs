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
                let (_, ended) = orbiters_audio::capture_packets(&source, &opts, &stop, |_, _| Ok(()), |p| {
                    if !control.visible(now_ns()) { return Ok(()); }
                    if !p.timestamp_error {
                        if let Some(samples) = p.samples {
                            let _ = tx.try_send(AudioPacket { at_ns: p.at_ns, samples: samples.to_vec(), channels, frames: p.frames });
                        }
                    }
                    Ok(())
                })?;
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
        for worker in self.workers.drain(..) { let _ = worker.join(); }
    }
}

pub(crate) fn run_recording(config: RecordConfig, control: Arc<RecordingControl>, mut progress: impl FnMut(&Path, &str, u64)) -> anyhow::Result<RecordResult> {
    let dir = &config.settings.dir;
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    check_disk_space(dir)?;
    let process = unsafe { OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE, false, config.vrchat_pid)?.0) };
    let senders = orbiters_spout::list_senders();
    let name = orbiters_core::video::camera_sender(senders.iter().map(String::as_str), &config.spout_sender)
        .ok_or_else(|| anyhow!("{}", tr("VRChat's camera is not streaming yet. Turn on Stream Camera in VRChat's camera, then try again.")))?;
    let mut receiver = orbiters_spout::Receiver::new()?;
    let info = receiver.connect(name)?;
    anyhow::ensure!(info.width >= 2 && info.height >= 2, "invalid source dimensions");
    let device = receiver.device().clone();
    enable_multithread(&device);
    let (crop, w, h) = output_dimensions(info.width, info.height, config.settings.resolution, config.settings.framing, config.settings.crop_to_guide);
    let fps = config.settings.fps.as_u32();
    let base = video_base(&config.world_name);
    let path = reserve_video(dir, &base).with_context(|| dir.display().to_string())?;
    let settings = EncoderConfig {
        path: path.clone(), out_width: w, out_height: h, fps,
        bitrate_bps: target_bitrate_bps(w, h, config.settings.fps, config.settings.quality), with_audio: true, fragmented: true,
    };
    let encoder = MfEncoder::open(settings, Some((device.clone(), receiver.context().clone())));
    let result = (|| {
        let mut encoder = encoder?;
        let epoch = now_ns();
        anyhow::ensure!(control.visible(epoch), "{}", tr("Video recording already stopped."));
        let mut audio = Audio::open(&config, &control)?;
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
            if !control.visible(now) { break StopReason::User; }
            if unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 0) } != WAIT_TIMEOUT { break StopReason::VrchatClosed; }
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
            let write = if cpu {
                receiver.receive(Duration::from_millis(4), |f| {
                    anyhow::ensure!((f.width, f.height) == (info.width, info.height), "{}", tr("The camera resolution changed."));
                    encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, f.order == orbiters_spout::ChannelOrder::Bgra, crop, pts, duration)
                }).map_err(anyhow::Error::from).and_then(|frame| frame.transpose())
            } else {
                match receiver.grab_snapshot() {
                    Ok(latest) => {
                        if let Some((tex, current)) = latest {
                            if (current.width, current.height, current.format) != (info.width, info.height, info.format) || receiver.device() != &device {
                                break StopReason::Error(tr("The camera resolution changed.").into());
                            }
                            last_frame_ns = now;
                            last_tex = Some(tex);
                        }
                        match &last_tex {
                            Some(tex) => match encoder.write_gpu_frame(tex, crop, pts, duration) {
                                Err(_) if encoder.video_frames() == 0 => { cpu = true; continue; }
                                result => result.map(Some),
                            },
                            None => Ok(None),
                        }
                    }
                    Err(e) => Err(e.into()),
                }
            };
            match write {
                Ok(Some(())) => {
                    if cpu { last_frame_ns = now; }
                    last_end = epoch + ((pts + duration) as u64) * 100;
                    let seconds = (now - epoch) / 1_000_000_000;
                    if reported != Some(seconds) {
                        progress(&path, name, seconds);
                        reported = Some(seconds);
                    }
                }
                Ok(None) => continue,
                Err(e) => break StopReason::Error(format!("{e:#}")),
            }
            if let Some(i) = audio.workers.iter().position(|w| w.is_finished()) {
                let worker = audio.workers.swap_remove(i);
                let _ = worker.join();
                audio_count -= 1;
                lost_audio = true;
            }
            for packet in audio.packets.try_iter().take(32) { mixer.push(&packet, 1.0); }
            let mut failed = None;
            for chunk in mixer.drain_until(now, 60_000_000) {
                if let Err(e) = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns) { failed = Some(e); break; }
            }
            if let Some(e) = failed { break StopReason::Error(format!("{e:#}")); }
        };
        audio.stop.store(true, Ordering::Release);
        for worker in audio.workers.drain(..) { if !matches!(worker.join(), Ok(Ok(()))) { lost_audio = true; } }
        for packet in audio.packets.try_iter() { mixer.push(&packet, 1.0); }
        for chunk in mixer.drain_until(last_end, 0) {
            if let Err(e) = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns) {
                reason = StopReason::Error(format!("{e:#}")); break;
            }
        }
        let frames = encoder.video_frames();
        let stats = encoder.finalize()?;
        anyhow::ensure!(frames > 0, "{}", tr("The camera stopped delivering video frames."));
        let bytes = std::fs::metadata(&path)?.len();
        let published = crate::publish_video(&path, &base)?;
        Ok(RecordResult {
            path: published, source: RecordSource::Spout(name.to_owned()), duration_s: (last_end - epoch) as f64 / 1e9,
            frames, width: w, height: h, bytes, hardware_encoder: stats.hardware_encoder,
            audio_tracks: audio_count, stopped_reason: reason, audio_incomplete: lost_audio,
        })
    })();
    if result.is_err() && std::fs::metadata(&path).is_ok_and(|m| m.len() == 0) { let _ = std::fs::remove_file(&path); }
    result.with_context(|| path.display().to_string())
}
