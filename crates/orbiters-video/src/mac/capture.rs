#[cfg(test)]
#[path = "capture_tests.rs"]
mod tests;
#[path = "window.rs"]
mod window;

use crate::encoder::{AvEncoder, EncoderConfig};
use crate::mixer::{AudioMixer, AudioPacket, SAMPLE_RATE};
use crate::pacing::{FramePacer, PacedStep};
use crate::{
    RecordConfig, RecordProgress, RecordResult, RecordSource, RecordingCancelledError, RecordingControl, StartConditionError, StopReason, VideoTarget,
};
use anyhow::{anyhow, ensure, Context, Result};
use objc2::rc::autoreleasepool;
use orbiters_audio::{AudioSource, Options};
use orbiters_core::clock::now_ns;
use orbiters_core::video::{camera_sender, output_dimensions, target_bitrate_bps, VideoSettings};
use orbiters_i18n::tr;
use orbiters_spout::{ChannelOrder, Receiver, SpoutError};
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use window::{GameAudio, Window};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PanelWindow {
    pub id: u32,
    pub owner: u32,
}

#[derive(Clone, Default)]
pub struct RecordingOptions {
    pub camera_session: Option<orbiters_spout::Session>,
    pub panels: Arc<Mutex<Vec<PanelWindow>>>,
    pub game_audio_pid: Option<u32>,
    pub receiving_game_audio: Arc<AtomicBool>,
}

struct Audio {
    game: Option<GameAudio>,
    receiving: Arc<AtomicBool>,
    mic: Option<std::thread::JoinHandle<()>>,
    stopped: Arc<AtomicBool>,
    dropped: Arc<AtomicBool>,
    packets: crossbeam_channel::Receiver<AudioPacket>,
    mic_received: bool,
    incomplete: bool,
}

impl Audio {
    fn open(config: &RecordConfig, options: &RecordingOptions) -> Result<Self> {
        options.receiving_game_audio.store(false, Ordering::Release);
        let game = GameAudio::open(options.game_audio_pid.unwrap_or(config.vrchat_pid));
        let (sender, packets) = crossbeam_channel::bounded(64);
        let dropped = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let mic = if config.settings.record_mic {
            let source = AudioSource::Mic(config.mic_id.clone());
            let stop = stopped.clone();
            let lost = dropped.clone();
            Some(std::thread::Builder::new().name("record-mic".into()).spawn(move || {
                let options = Options { rate: Some(SAMPLE_RATE), pro_audio: true, ..Default::default() };
                let _ = orbiters_audio::capture_packets(
                    &source,
                    &options,
                    &stop,
                    |_, _| Ok(()),
                    |packet| {
                        let sent = sender.try_send(AudioPacket {
                            at_ns: packet.at_ns,
                            frames: packet.frames,
                            channels: 1,
                            samples: packet.samples.unwrap_or_default().to_vec(),
                        });
                        if sent.is_err() || packet.discontinuity || packet.timestamp_error {
                            lost.store(true, Ordering::Release);
                        }
                        Ok(())
                    },
                );
                if !stop.load(Ordering::Acquire) {
                    lost.store(true, Ordering::Release);
                }
            })?)
        } else {
            None
        };
        Ok(Self { game, receiving: options.receiving_game_audio.clone(), mic, stopped, dropped, packets, mic_received: false, incomplete: false })
    }

    fn mix(&mut self, mixer: &mut AudioMixer) {
        if let Some(game) = &mut self.game {
            match game.mix(mixer, &mut self.incomplete) {
                Some(true) => self.receiving.store(true, Ordering::Release),
                Some(false) => (),
                None => {
                    self.incomplete = true;
                    self.receiving.store(false, Ordering::Release);
                    self.game = None;
                }
            }
        }
        for packet in self.packets.try_iter().take(64) {
            mixer.push(&packet, 1.0);
            self.mic_received = true;
        }
    }

    fn stop_mic(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(worker) = self.mic.take() {
            self.incomplete |= worker.join().is_err();
        }
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop_mic();
    }
}

struct Picture<'a> {
    at: u64,
    width: u32,
    height: u32,
    stride: usize,
    pixels: &'a [u8],
    bgra: bool,
}

struct Camera {
    receiver: Receiver,
    session: orbiters_spout::Session,
    name: String,
    retry: Option<Instant>,
    lost: Option<Instant>,
}

impl Camera {
    fn open(preferred: &str, expected: Option<&orbiters_spout::Session>) -> Result<Self> {
        let unavailable = || {
            anyhow::Error::new(StartConditionError(
                tr("Turn on OSC in VRChat, or set its camera to Stream with Spout Stream on, then press Video again.").into(),
            ))
        };
        let session = orbiters_spout::session().filter(|current| expected.is_none_or(|wanted| wanted == current)).ok_or_else(unavailable)?;
        let names = orbiters_spout::list_senders();
        let name = camera_sender(names.iter().map(String::as_str), preferred).ok_or_else(unavailable)?.to_owned();
        let receiver = Receiver::new()?;
        Ok(Self { receiver, session, name, retry: None, lost: None })
    }

    fn poll(&mut self, consume: impl FnOnce(Picture<'_>) -> Result<()>) -> Result<bool> {
        ensure!(orbiters_spout::session().as_ref() == Some(&self.session), "{}", tr("The camera stream changed."));
        if self.retry.is_some_and(|retry| Instant::now() < retry) || !self.receiver.due() {
            return Ok(false);
        }
        let connected = if self.receiver.info().is_none() { self.receiver.connect(&self.name).map(|_| ()) } else { Ok(()) };
        let result = connected.and_then(|_| {
            self.receiver.receive(Duration::ZERO, |frame| {
                ensure!(orbiters_spout::session().as_ref() == Some(&self.session), "{}", tr("The camera stream changed."));
                consume(Picture {
                    at: now_ns().saturating_sub(frame.seen.elapsed().as_nanos() as u64),
                    width: frame.width,
                    height: frame.height,
                    stride: frame.stride,
                    pixels: frame.data,
                    bgra: frame.order == ChannelOrder::Bgra,
                })
            })
        });
        match result {
            Ok(Some(accepted)) => {
                self.lost = None;
                accepted?;
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(SpoutError::NotFound(_)) => {
                ensure!(self.lost.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(4), "{}", tr("The camera stopped delivering video frames."));
                self.retry = Some(Instant::now() + Duration::from_millis(150));
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }
}

enum Source {
    Camera(Camera),
    Window(Window),
}

struct FrameTimer(OwnedFd);

impl FrameTimer {
    fn new() -> std::io::Result<Self> {
        let queue = unsafe { libc::kqueue() };
        if queue < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self(unsafe { OwnedFd::from_raw_fd(queue) }))
    }

    fn wait(&self, nanos: u64) -> std::io::Result<()> {
        let timer = libc::kevent {
            ident: 1,
            filter: libc::EVFILT_TIMER,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_NSECONDS | libc::NOTE_CRITICAL,
            data: nanos as isize,
            udata: std::ptr::null_mut(),
        };
        let mut event = timer;
        let count = unsafe { libc::kevent(self.0.as_raw_fd(), &timer, 1, &mut event, 1, std::ptr::null()) };
        if count < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() != std::io::ErrorKind::Interrupted {
                return Err(error);
            }
        } else if event.flags & libc::EV_ERROR != 0 {
            return Err(std::io::Error::from_raw_os_error(event.data as i32));
        }
        Ok(())
    }
}

impl Source {
    fn poll(&mut self, consume: impl FnOnce(Picture<'_>) -> Result<()>) -> Result<bool> {
        match self {
            Self::Camera(camera) => camera.poll(consume),
            Self::Window(window) => window.poll(consume),
        }
    }
}

struct Recording {
    writer: AvEncoder,
    // Keep recovery scans out, even during a long stall or while finishing.
    _lock: std::fs::File,
    mixer: AudioMixer,
    pacer: FramePacer,
    epoch: u64,
    width: u32,
    height: u32,
    sound: bool,
}

impl Recording {
    fn start(settings: &VideoSettings, path: PathBuf, first: &Picture<'_>, sound: bool, clock: impl FnOnce() -> u64) -> Result<Self> {
        let (_, width, height) = output_dimensions(first.width, first.height, settings.resolution, settings.framing, settings.crop_to_guide);
        let writer = AvEncoder::open(EncoderConfig {
            path: path.clone(),
            out_width: width,
            out_height: height,
            fps: settings.fps.as_u32(),
            bitrate_bps: target_bitrate_bps(width, height, settings.fps, settings.quality),
            with_audio: sound,
            fragmented: true,
        })?;
        let lock = std::fs::File::open(path)?;
        lock.try_lock()?;
        let epoch = clock();
        Ok(Self { writer, _lock: lock, epoch, mixer: AudioMixer::new(epoch), pacer: FramePacer::new(settings.fps, epoch), width, height, sound })
    }

    fn step(&mut self, settings: &VideoSettings, now: u64, fresh: Option<Picture<'_>>) -> Result<()> {
        if !settings.fps.is_source() && self.writer.video_frames() != 0 {
            let fps = u64::from(settings.fps.as_u32());
            let slot = now.saturating_sub(self.epoch) * fps / 1_000_000_000;
            let next = (self.writer.end as u64 * fps).div_ceil(10_000_000);
            if slot.saturating_sub(next) <= fps / 2 {
                for missed in next..slot {
                    let at = self.epoch + (missed * 1_000_000_000).div_ceil(fps);
                    if let Some(PacedStep::Immediate { pts_100ns, duration_100ns }) = self.pacer.step(at, false) {
                        self.writer.submit(pts_100ns, duration_100ns)?;
                    }
                }
            }
        }
        let Some(step) = self.pacer.step(now, fresh.is_some()) else { return Ok(()) };
        if let PacedStep::Advance { emit_prev: Some((pts, duration)), .. } = step {
            self.writer.submit(pts, duration)?;
        }
        if let Some(frame) = fresh {
            let (crop, _, _) = output_dimensions(frame.width, frame.height, settings.resolution, settings.framing, settings.crop_to_guide);
            let dest = crate::letterbox_rect(crop.width, crop.height, self.width, self.height);
            if let Err(error) = self.writer.prepare(frame.pixels, frame.width, frame.height, frame.stride, frame.bgra, crop, dest) {
                self.pacer.flush_final(now);
                return Err(error);
            }
        }
        if let PacedStep::Immediate { pts_100ns, duration_100ns } = step {
            self.writer.submit(pts_100ns, duration_100ns)?;
        }
        Ok(())
    }

    fn drain(&mut self, now: u64, margin: u64) -> Result<()> {
        for chunk in self.mixer.drain_until(now, margin) {
            self.writer.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns)?;
        }
        Ok(())
    }

    fn finish(&mut self, stop: u64) -> Result<()> {
        if let Some((pts, duration)) = self.pacer.flush_final(stop) {
            self.writer.submit(pts, duration)?;
        }
        if self.sound {
            self.drain(self.epoch + self.writer.end as u64 * 100, 0)?;
        }
        Ok(())
    }
}

fn publish_indexed(partial: &Path, base: &str) -> Result<PathBuf> {
    let from = CString::new(partial.as_os_str().as_encoded_bytes())?;
    for number in 1u64.. {
        let name = if number == 1 { format!("{base}.mp4") } else { format!("{base} ({number}).mp4") };
        let path = partial.with_file_name(name);
        let to = CString::new(path.as_os_str().as_encoded_bytes())?;
        if unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } == 0 {
            return Ok(path);
        }
        let error = std::io::Error::last_os_error();
        if error.kind() != std::io::ErrorKind::AlreadyExists {
            return Err(error.into());
        }
    }
    unreachable!()
}

/// Save to a sibling first. If indexing, verification or publication fails the
/// original recording is still available for the next recovery scan.
fn publish(partial: &Path, base: &str) -> Result<PathBuf> {
    let dir = partial.parent().ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    let temp = tempfile::Builder::new().prefix(crate::EDIT_PREFIX).tempdir_in(dir)?;
    let indexed = temp.path().join("indexed.mp4");
    let mut file = std::fs::File::open(partial)?;
    let source = if let Some(end) = crate::fmp4::intact_prefix(&mut file)? {
        use std::io::{Read, Seek};
        let prefix = temp.path().join("intact.mp4");
        let mut copy = std::fs::File::create_new(&prefix)?;
        file.rewind()?;
        ensure!(std::io::copy(&mut file.take(end), &mut copy)? == end, std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
        prefix
    } else {
        partial.to_owned()
    };
    crate::probe::index_recording(&source, &indexed)?;
    std::fs::rename(indexed, partial)?;
    publish_indexed(partial, base)
}

pub(crate) fn recover(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let base = path.file_name()?.to_str()?.strip_prefix(crate::RECORDING_PREFIX)?.strip_suffix(".mp4")?;
            if base.is_empty() || !entry.file_type().ok()?.is_file() {
                return None;
            }
            let file = std::fs::File::open(&path).ok()?;
            file.try_lock().ok()?;
            let meta = file.metadata().ok()?;
            if meta.len() == 0 || meta.modified().ok()?.elapsed().ok()? < Duration::from_secs(30) {
                return None;
            }
            publish(&path, base).ok()
        })
        .collect()
}

pub(crate) fn run_recording(
    config: RecordConfig,
    control: Arc<RecordingControl>,
    progress: impl FnMut(RecordProgress<'_>),
    _warn_system_audio: impl FnOnce() + Send + 'static,
) -> Result<RecordResult> {
    record_with_options(config, control, progress, RecordingOptions::default())
}

pub fn record_with_options(
    config: RecordConfig,
    control: Arc<RecordingControl>,
    mut progress: impl FnMut(RecordProgress<'_>),
    options: RecordingOptions,
) -> Result<RecordResult> {
    let dir = &config.settings.dir;
    if !control.visible(now_ns()) {
        return Err(RecordingCancelledError.into());
    }
    std::fs::create_dir_all(dir)?;
    crate::check_disk_space(dir)?;
    let mut source = autoreleasepool(|_| -> Result<Source> {
        Ok(match config.target {
            VideoTarget::SpoutCamera => Source::Camera(Camera::open(&config.spout_sender, options.camera_session.as_ref())?),
            VideoTarget::DesktopWindow { hwnd } | VideoTarget::DesktopScreen { hwnd } => {
                let id = hwnd.and_then(|value| u32::try_from(value).ok()).ok_or_else(|| anyhow!("{}", tr("VRChat's window was not found.")))?;
                let panels = matches!(config.target, VideoTarget::DesktopScreen { .. }).then(|| options.clone());
                Source::Window(Window::open(id, config.vrchat_pid, panels, control.clone())?)
            }
            VideoTarget::HeadsetEye => return Err(StartConditionError(tr("SteamVR is not running.").into()).into()),
        })
    })?;
    let (name, kind) = match &source {
        Source::Camera(camera) => (camera.name.clone(), RecordSource::Spout(camera.name.clone())),
        Source::Window(_) => ("VRChat".to_owned(), RecordSource::Window("VRChat".into())),
    };
    if !control.visible(now_ns()) {
        return Err(RecordingCancelledError.into());
    }
    let mut audio = Audio::open(&config, &options)?;
    let sound = audio.game.is_some() || audio.mic.is_some();
    let base = crate::video_base(&config.world_name);
    let partial = dir.join(format!("{}{base}.mp4", crate::RECORDING_PREFIX));
    let partial = if partial.exists() { dir.join(format!("{}{base}-{}.mp4", crate::RECORDING_PREFIX, now_ns())) } else { partial };
    let mut recording = None::<Recording>;
    let timer = FrameTimer::new()?;
    let mut checked = Instant::now();
    let started = checked;
    let mut reported = None;
    let mut next = 0;
    let reason = loop {
        let now = now_ns();
        if !control.visible(now) {
            break StopReason::User;
        }
        if checked.elapsed() >= Duration::from_secs(2) {
            checked = Instant::now();
            match orbiters_core::disk::free_space(dir) {
                Some(bytes) if bytes < crate::MIN_LIVE_FREE_BYTES => break StopReason::LowDisk,
                None => break StopReason::Error(tr("Could not check free disk space.").into()),
                _ => (),
            }
        }
        if now < next {
            if let Err(error) = timer.wait(next - now) {
                break StopReason::Error(error.to_string());
            }
            continue;
        }
        let result = autoreleasepool(|_| -> Result<()> {
            let fresh = source.poll(|frame| {
                if !control.visible(now_ns()) {
                    return Err(RecordingCancelledError.into());
                }
                let current = match recording.as_mut() {
                    Some(current) => current,
                    None => {
                        let movie = Recording::start(&config.settings, partial.clone(), &frame, sound, now_ns)?;
                        if !control.visible(movie.epoch) {
                            return Err(RecordingCancelledError.into());
                        }
                        recording.insert(movie)
                    }
                };
                let time = if config.settings.fps.is_source() || current.writer.video_frames() == 0 { frame.at } else { now };
                current.step(&config.settings, time.max(current.epoch), Some(frame))
            })?;
            if let Some(current) = &mut recording {
                if !fresh {
                    if next != 0 && now < next + 8_000_000 {
                        timer.wait(2_000_000)?;
                        return Ok(());
                    }
                    current.step(&config.settings, now, None)?;
                }
                if !config.settings.fps.is_source() {
                    next = current.epoch + current.writer.end as u64 * 100 + 100;
                }
                if sound {
                    audio.mix(&mut current.mixer);
                    current.drain(now, 60_000_000)?;
                }
                let seconds = now.saturating_sub(current.epoch) / 1_000_000_000;
                if reported != Some(seconds) {
                    progress(RecordProgress { path: &partial, source: &name, seconds, no_game_sound: false, picture_hidden: false });
                    reported = Some(seconds);
                }
            } else if started.elapsed() > Duration::from_secs(4) {
                let message = match source {
                    Source::Camera(_) => tr("The camera stopped delivering video frames."),
                    Source::Window(_) => tr("VRChat's window did not deliver a frame. Make sure it is not minimized."),
                };
                return Err(StartConditionError(message.into()).into());
            }
            Ok(())
        });
        if let Err(error) = result {
            if recording.is_none() {
                return Err(error);
            }
            if crate::is_cancelled_error(&error) {
                break StopReason::User;
            }
            break StopReason::Error(error.to_string());
        }
        if next == 0 {
            if let Err(error) = timer.wait(2_000_000) {
                break StopReason::Error(error.to_string());
            }
        }
    };
    let stop = now_ns();
    drop(source);
    let mut current = recording.ok_or(RecordingCancelledError)?;
    audio.stop_mic();
    audio.mix(&mut current.mixer);
    let tracks = u32::from(audio.receiving.load(Ordering::Acquire)) + u32::from(audio.mic_received);
    let incomplete = audio.incomplete || audio.dropped.load(Ordering::Acquire) || tracks < 1 + u32::from(config.settings.record_mic);
    drop(audio);
    current.finish(stop)?;
    let duration_s = current.writer.end as f64 / 10_000_000.;
    let stats = current.writer.finalize().with_context(|| partial.display().to_string())?;
    let path = publish(&partial, &base).with_context(|| partial.display().to_string())?;
    Ok(RecordResult {
        bytes: path.metadata()?.len(),
        path,
        source: kind,
        duration_s,
        frames: stats.video_frames,
        width: stats.out_width,
        height: stats.out_height,
        hardware_encoder: stats.hardware_encoder,
        audio_tracks: tracks,
        audio_incomplete: incomplete,
        no_game_sound: false,
        seek_degraded: false,
        stopped_reason: reason,
    })
}
