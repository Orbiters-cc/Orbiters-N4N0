//! Off-thread video playback for "Photos & captures" using Media Foundation or AVFoundation.
//!
//! Decodes H.264/MP4 video frames to RGBA off the UI thread (with hardware decoding enabled when available) and
//! decodes audio to 48 kHz stereo f32 PCM fed into an [`AudioSink`] (wired to `orbiters_sound::PcmStream` in
//! `orbiters-desktop`). Uses only built-in OS codecs.

/// Output sink receiving decoded interleaved stereo 48 kHz f32 audio samples from [`VideoPlayer`].
pub trait AudioSink: Send + Sync {
    fn push(&self, stereo_48khz_f32: &[f32]);
    fn clear(&self);
    fn buffered_frames(&self) -> usize;
    fn set_volume(&self, volume: f32);
    fn set_muted(&self, muted: bool);
    fn set_paused(&self, paused: bool);
    /// Stereo frames actually drained to the output device since the last [`Self::clear`].
    fn played_frames(&self) -> u64 {
        0
    }
    /// Whether [`Self::played_frames`] tracks real audio render progress.
    fn tracks_played_frames(&self) -> bool {
        false
    }
    /// Monotonic counter incremented whenever the audio output device disconnects or changes.
    fn device_generation(&self) -> u64 {
        0
    }
}

/// One decoded RGBA video frame ready for upload to the viewer texture (shared via `Arc` so UI never clones 4K buffers).
#[derive(Clone)]
pub struct DecodedFrame {
    pub serial: u64,
    /// The last seek ([`VideoPlayer::seek_tagged`]) the decoder had carried out when it decoded this frame: a frame shown for a
    /// seek is the first one with its tag or a later one.
    pub seek: u64,
    pub pts_s: f64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Snapshot of player state polled cheaply by the UI thread without ever blocking on decode.
#[derive(Clone, Debug, Default)]
pub struct PlayerState {
    pub width: u32,
    pub height: u32,
    pub duration_s: f64,
    pub fps: f64,
    pub has_audio: bool,
    pub position_s: f64,
    pub playing: bool,
    pub looping: bool,
    pub ended: bool,
    pub loading: bool,
    pub error: Option<String>,
    /// Non-fatal display notice (e.g. HDR transfer function displayed without tone mapping).
    pub notice: Option<String>,
    pub frame_serial: u64,
}

/// Visible aperture rectangle inside a coded video buffer, plus clockwise display rotation in degrees (0, 90, 180, 270).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisibleLayout {
    pub offset_x: u32,
    pub offset_y: u32,
    pub width: u32,
    pub height: u32,
    pub rotation_deg: u32,
}

impl VisibleLayout {
    /// Final display dimensions after applying clockwise `rotation_deg`.
    pub const fn display_size(self) -> (u32, u32) {
        if self.rotation_deg == 90 || self.rotation_deg == 270 {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// Extracts the visible aperture from a decoded BGRA/RGB32 buffer into tightly packed top-down RGBA,
/// handling bottom-up stride and 0 / 90 / 180 / 270° clockwise rotation.
pub fn extract_visible_rgba(
    slice: &[u8],
    coded_h: u32,
    row_stride: usize,
    bottom_up: bool,
    layout: VisibleLayout,
) -> (u32, u32, Vec<u8>) {
    let vw = layout.width as usize;
    let vh = layout.height as usize;
    let ox = layout.offset_x as usize;
    let oy = layout.offset_y as usize;
    let ch = coded_h.max(layout.offset_y + layout.height) as usize;
    let (dw, dh) = layout.display_size();
    let (dw_u, dh_u) = (dw as usize, dh as usize);
    let mut rgba = vec![0u8; dw_u * dh_u * 4];

    for y in 0..vh {
        let coded_y = oy + y;
        let src_row = if bottom_up { ch.saturating_sub(1 + coded_y) } else { coded_y };
        let row_base = src_row * row_stride;
        // A headset recording normally has no rotation. Give the compiler
        // contiguous rows to shuffle, without a branch and bounds checks per
        // pixel. Keep the checked path below for rotated or truncated rows.
        if layout.rotation_deg == 0 {
            let start = row_base + ox * 4;
            if let Some(row) = slice.get(start..start + vw * 4) {
                let out = &mut rgba[y * vw * 4..(y + 1) * vw * 4];
                for (src, dst) in row.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
                    dst.copy_from_slice(&[src[2], src[1], src[0], 255]);
                }
                continue;
            }
        }
        for x in 0..vw {
            let si = row_base + (ox + x) * 4;
            if si + 2 >= slice.len() {
                continue;
            }
            let (dx, dy) = match layout.rotation_deg {
                90 => (vh - 1 - y, x),
                180 => (vw - 1 - x, vh - 1 - y),
                270 => (y, vw - 1 - x),
                _ => (x, y),
            };
            let di = (dy * dw_u + dx) * 4;
            rgba[di] = slice[si + 2];
            rgba[di + 1] = slice[si + 1];
            rgba[di + 2] = slice[si];
            rgba[di + 3] = 255;
        }
    }
    (dw, dh, rgba)
}

/// Raw frame returned by a [`MediaBackend`].
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) struct RawVideoFrame {
    pub(crate) pts_s: f64,
    pub(crate) duration_s: f64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// Raw decoded stereo 48 kHz f32 audio packet returned by a [`MediaBackend`].
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) struct RawAudioPacket {
    pub(crate) pts_s: f64,
    pub(crate) duration_s: f64,
    pub(crate) samples: Vec<f32>,
}

/// Stream metadata returned by a [`MediaBackend`].
#[cfg(any(windows, target_os = "macos", test))]
#[derive(Clone, Debug)]
pub(crate) struct StreamInfo {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) fps: f64,
    pub(crate) duration_s: f64,
    pub(crate) has_audio: bool,
    pub(crate) notice: Option<String>,
}

/// Abstract media reader backend so the player state machine can be tested deterministically with
/// blocked readers, long-GOP VFR streams, decode failures, loop-EOF loops, and audio device changes.
#[cfg(any(windows, target_os = "macos", test))]
pub(crate) trait MediaBackend {
    fn info(&self) -> StreamInfo;
    fn read_video(&mut self) -> anyhow::Result<Option<RawVideoFrame>>;
    /// Continuous playback only. Stepping and seeking always visit every frame.
    fn read_playing(&mut self, _now_s: f64) -> anyhow::Result<Option<RawVideoFrame>> {
        self.read_video()
    }
    fn read_audio(&mut self) -> anyhow::Result<Option<RawAudioPacket>>;
    fn seek(&mut self, seconds: f64) -> anyhow::Result<()>;
    fn previous_time(&self, _seconds: f64, _delta: i32) -> Option<f64> { None }
    fn reset_audio(&mut self, _seconds: f64) -> bool { false }
}

#[cfg(any(windows, target_os = "macos", test))]
mod engine {
    use super::{AudioSink, DecodedFrame, MediaBackend, PlayerState, RawVideoFrame};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{mpsc, Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    pub(crate) const AUDIO_RATE: u32 = 48_000;
    const AUDIO_TARGET_FRAMES: usize = (AUDIO_RATE as usize) / 5; // 200 ms

    pub(crate) enum Cmd {
        Play,
        Pause,
        Toggle,
        Seek(f64, u64),
        Step(i32),
        SetLoop(bool),
        SetVolume(f32),
        SetMuted(bool),
        SetRate(f64),
        Stop,
    }

    pub(crate) struct Shared {
        pub(crate) state: Mutex<PlayerState>,
        pub(crate) frame: Mutex<Option<Arc<DecodedFrame>>>,
        missed_by_viewer: AtomicU64,
        pub(crate) ready_cv: Condvar,
        pub(crate) done: Mutex<bool>,
        pub(crate) done_cv: Condvar,
        pub(crate) cancel: AtomicBool,
        /// The tag of the last seek asked for, and of the last one carried out.
        pub(crate) seeks_asked: AtomicU64,
        pub(crate) seek_done: AtomicU64,
        #[cfg(test)]
        pub(crate) loop_iters: AtomicU64,
    }

    pub(crate) struct PlayerCore {
        tx: mpsc::Sender<Cmd>,
        shared: Arc<Shared>,
        audio: Option<Arc<dyn AudioSink>>,
        worker: Option<std::thread::JoinHandle<()>>,
        close_timeout: Duration,
    }

    impl PlayerCore {
        pub(crate) fn spawn(
            autoplay: bool,
            audio: Option<Arc<dyn AudioSink>>,
            on_frame: Arc<dyn Fn() + Send + Sync>,
            open_backend: impl FnOnce(&AtomicBool) -> anyhow::Result<Box<dyn MediaBackend>> + Send + 'static,
        ) -> anyhow::Result<Self> {
            let (tx, rx) = mpsc::channel();
            let shared = Arc::new(Shared {
                state: Mutex::new(PlayerState { playing: autoplay, loading: true, ..Default::default() }),
                frame: Mutex::new(None),
                missed_by_viewer: AtomicU64::new(0),
                ready_cv: Condvar::new(),
                done: Mutex::new(false),
                done_cv: Condvar::new(),
                cancel: AtomicBool::new(false),
                seeks_asked: AtomicU64::new(0),
                seek_done: AtomicU64::new(0),
                #[cfg(test)]
                loop_iters: AtomicU64::new(0),
            });
            let shared_w = shared.clone();
            let audio_w = audio.clone();
            let worker = std::thread::Builder::new()
                .name("video-player".into())
                .spawn(move || {
                    run_loop(autoplay, rx, shared_w.clone(), audio_w, on_frame, open_backend);
                    let mut done = shared_w.done.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    *done = true;
                    shared_w.done_cv.notify_all();
                })?;
            Ok(Self { tx, shared, audio, worker: Some(worker), close_timeout: Duration::from_millis(400) })
        }

        pub(crate) fn play(&self) {
            let _ = self.tx.send(Cmd::Play);
        }

        pub(crate) fn pause(&self) {
            let _ = self.tx.send(Cmd::Pause);
        }

        pub(crate) fn toggle_play(&self) {
            let _ = self.tx.send(Cmd::Toggle);
        }

        pub(crate) fn seek(&self, seconds: f64) {
            self.seek_tagged(seconds);
        }

        pub(crate) fn seek_tagged(&self, seconds: f64) -> u64 {
            let tag = self.shared.seeks_asked.fetch_add(1, Ordering::AcqRel) + 1;
            let _ = self.tx.send(Cmd::Seek(seconds, tag));
            tag
        }

        pub(crate) fn step_frame(&self, delta: i32) {
            let _ = self.tx.send(Cmd::Step(delta));
        }

        pub(crate) fn set_loop(&self, looping: bool) {
            let _ = self.tx.send(Cmd::SetLoop(looping));
        }

        pub(crate) fn set_volume(&self, volume: f32) {
            if let Some(a) = &self.audio {
                a.set_volume(volume);
            }
            let _ = self.tx.send(Cmd::SetVolume(volume));
        }

        pub(crate) fn set_muted(&self, muted: bool) {
            if let Some(a) = &self.audio {
                a.set_muted(muted);
            }
            let _ = self.tx.send(Cmd::SetMuted(muted));
        }

        pub(crate) fn set_rate(&self, rate: f64) {
            let _ = self.tx.send(Cmd::SetRate(rate));
        }

        pub(crate) fn state(&self) -> PlayerState {
            self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }

        pub(crate) fn take_latest_frame(&self, last_serial: u64) -> Option<Arc<DecodedFrame>> {
            let guard = self.shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let frame = guard.as_ref().filter(|f| f.serial > last_serial)?;
            self.shared.missed_by_viewer.fetch_add(frame.serial - last_serial - 1, Ordering::Relaxed);
            Some(frame.clone())
        }

        pub(crate) fn current_frame(&self) -> Option<Arc<DecodedFrame>> {
            self.shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }

        /// Waits up to `timeout` for initial open + frame 0 (or terminal error). Intended for tests; UI polls asynchronously.
        pub(crate) fn wait_ready(&self, timeout: Duration) -> PlayerState {
            let deadline = Instant::now() + timeout;
            let mut st = self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while st.loading {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                let (guard, _) = self.shared.ready_cv.wait_timeout(st, rem).unwrap_or_else(std::sync::PoisonError::into_inner);
                st = guard;
            }
            st.clone()
        }

        /// Signals cancellation and waits up to `timeout` for the worker to exit and release OS file handles.
        /// Returns `true` if the worker exited cleanly within `timeout`; never hangs the caller indefinitely.
        pub(crate) fn close_with_timeout(&mut self, timeout: Duration) -> bool {
            self.shared.cancel.store(true, Ordering::Release);
            let _ = self.tx.send(Cmd::Stop);
            if let Some(a) = &self.audio {
                a.set_paused(true);
                a.clear();
            }
            let deadline = Instant::now() + timeout;
            let mut done = self.shared.done.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            while !*done {
                let rem = deadline.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    break;
                }
                let (guard, _) = self.shared.done_cv.wait_timeout(done, rem).unwrap_or_else(std::sync::PoisonError::into_inner);
                done = guard;
            }
            let finished = *done;
            drop(done);
            if finished {
                if let Some(w) = self.worker.take() {
                    let _ = w.join();
                }
            } else {
                // Detach blocked worker; it checks `cancel` the moment its blocked call unblocks and releases everything.
                let _ = self.worker.take();
            }
            finished
        }

        #[cfg(test)]
        pub(crate) fn loop_iters(&self) -> u64 {
            self.shared.loop_iters.load(Ordering::Acquire)
        }
    }

    /// A player let go ([`super::VideoPlayer::let_go`]): its thread gives back the file and the pictures in its own time.
    pub struct LetGo(Arc<Shared>);

    impl LetGo {
        /// Waits up to `timeout` until the file is free. Not on a window's thread: Windows' reader can take a second to end.
        pub fn wait(&self, timeout: Duration) -> bool {
            let done = self.0.done.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let (done, _) = self.0.done_cv.wait_timeout_while(done, timeout, |done| !*done).unwrap_or_else(std::sync::PoisonError::into_inner);
            *done
        }
    }

    impl PlayerCore {
        pub(crate) fn let_go(mut self) -> LetGo {
            self.close_timeout = Duration::ZERO;
            LetGo(self.shared.clone())
        }
    }

    impl Drop for PlayerCore {
        fn drop(&mut self) {
            self.close_with_timeout(self.close_timeout);
        }
    }

    fn trim_audio_samples(samples: &[f32], pkt_pts_s: f64, min_pts_s: f64) -> (&[f32], f64) {
        if pkt_pts_s >= min_pts_s {
            return (samples, pkt_pts_s);
        }
        let skip_frames = ((min_pts_s - pkt_pts_s) * AUDIO_RATE as f64).round().max(0.0) as usize;
        let skip_samples = (skip_frames * 2).min(samples.len() & !1);
        let actual_pts = pkt_pts_s + (skip_samples / 2) as f64 / AUDIO_RATE as f64;
        (&samples[skip_samples..], actual_pts)
    }

    /// Puts both streams back at `pos_s` (the frame shown) before play resumes after forward steps: stepping reads only
    /// pictures, so the sound reader was still where the last playback left it, up to 200 ms past the frames stepped over,
    /// or at its end (REC-10). Returns the first frame after `pos_s` to show next, or `None` at the end of the pictures.
    fn reposition_after_steps(backend: &mut dyn MediaBackend, pos_s: f64) -> anyhow::Result<Option<RawVideoFrame>> {
        let mut from = pos_s;
        for attempt in 0..3 {
            backend.seek(from)?;
            let mut first = true;
            let mut too_late = false;
            while let Some(f) = backend.read_video()? {
                // The demuxer landed after the shown frame: start earlier, as the exact seek does.
                if first && f.pts_s > pos_s + 0.002 && from > 0.0 && attempt < 2 {
                    too_late = true;
                    break;
                }
                first = false;
                if f.pts_s > pos_s + 0.0005 {
                    return Ok(Some(f));
                }
            }
            if !too_late {
                return Ok(None);
            }
            from = if attempt == 0 { (from - 2.0).max(0.0) } else { 0.0 };
        }
        Ok(None)
    }

    struct AudioPumpState {
        eof: bool,
        anchor_pts_s: Option<f64>,
        max_end_s: f64,
        last_dev_gen: u64,
        last_played_frames: u64,
        last_played_at: Instant,
    }

    fn pump_audio(
        backend: &mut dyn MediaBackend,
        audio: &dyn AudioSink,
        st: &mut AudioPumpState,
        min_pts_s: f64,
        cancel: &AtomicBool,
    ) {
        if st.eof || cancel.load(Ordering::Acquire) {
            return;
        }
        // Snapshot the deficit. Chasing a moving target can consume the whole
        // soundtrack while the output device drains each packet immediately.
        // Yield to picture and controls even if decoding or preroll is slow.
        let mut missing = AUDIO_TARGET_FRAMES.saturating_sub(audio.buffered_frames());
        // The device counts only PCM it actually played. If it ran dry while
        // we were decoding, the intervening silence is missing from that count.
        // Leave the video on its elapsed clock until a current packet arrives.
        if missing == AUDIO_TARGET_FRAMES && min_pts_s > st.max_end_s + 0.002 && audio.tracks_played_frames() {
            st.anchor_pts_s = None;
        }
        let start = Instant::now();
        for packet in 0..16 {
            if missing == 0 || cancel.load(Ordering::Acquire) || (packet > 0 && start.elapsed() >= Duration::from_millis(4)) {
                return;
            }
            match backend.read_audio() {
                Ok(Some(pkt)) => {
                    let end_s = pkt.pts_s + pkt.duration_s;
                    if end_s <= min_pts_s - 0.002 {
                        continue;
                    }
                    let (trimmed, start_pts) = trim_audio_samples(&pkt.samples, pkt.pts_s, min_pts_s);
                    if trimmed.len() >= 2 {
                        if st.anchor_pts_s.is_none() {
                            st.anchor_pts_s = Some(start_pts - audio.played_frames() as f64 / AUDIO_RATE as f64);
                        }
                        audio.push(trimmed);
                        missing = missing.saturating_sub(trimmed.len() / 2);
                        st.max_end_s = st.max_end_s.max(end_s);
                    }
                }
                Ok(None) | Err(_) => {
                    st.eof = true;
                    return;
                }
            }
        }
    }

    #[test]
    fn drained_audio_resuming_after_a_stall_keeps_the_video_clock_at_the_resumed_sample() {
        struct Audio {
            packet: Option<super::RawAudioPacket>,
            played: u64,
        }
        impl MediaBackend for Audio {
            fn info(&self) -> super::StreamInfo { unreachable!() }
            fn seek(&mut self, _: f64) -> anyhow::Result<()> { unreachable!() }
            fn read_video(&mut self) -> anyhow::Result<Option<RawVideoFrame>> { unreachable!() }
            fn read_audio(&mut self) -> anyhow::Result<Option<super::RawAudioPacket>> { Ok(self.packet.take()) }
        }
        impl AudioSink for Audio {
            fn push(&self, _: &[f32]) {}
            fn clear(&self) {}
            fn buffered_frames(&self) -> usize { 0 }
            fn played_frames(&self) -> u64 { self.played }
            fn tracks_played_frames(&self) -> bool { true }
            fn set_volume(&self, _: f32) {}
            fn set_muted(&self, _: bool) {}
            fn set_paused(&self, _: bool) {}
        }
        // Played 0.2s of PCM, then starved for 0.3s. The next packet starts
        // at 0.5s, while the device counter excludes silence on underrun.
        let mut reader = Audio {
            packet: Some(super::RawAudioPacket { pts_s: 0.5, duration_s: 0.2, samples: vec![0.0; 19_200] }),
            played: 0,
        };
        let sink = Audio { packet: None, played: 9600 };
        let mut state = AudioPumpState {
            eof: false, anchor_pts_s: Some(0.0), max_end_s: 0.2, last_dev_gen: 0,
            last_played_frames: 0, last_played_at: Instant::now(),
        };
        pump_audio(&mut reader, &sink, &mut state, 0.5, &AtomicBool::new(false));
        let position = state.anchor_pts_s.unwrap() + sink.played_frames() as f64 / AUDIO_RATE as f64;
        assert!((position - 0.5).abs() < 0.001, "clock rewound to {position} after the underrun");
    }

    fn has_interrupting_cmd(rx: &mpsc::Receiver<Cmd>, queued: &mut Vec<Cmd>, cancel: &AtomicBool) -> bool {
        if cancel.load(Ordering::Acquire) {
            return true;
        }
        while let Ok(c) = rx.try_recv() {
            let stop_or_seek = matches!(c, Cmd::Stop | Cmd::Seek(..) | Cmd::Step(_));
            queued.push(c);
            if stop_or_seek {
                return true;
            }
        }
        false
    }

    fn run_loop(
        autoplay: bool,
        rx: mpsc::Receiver<Cmd>,
        shared: Arc<Shared>,
        audio: Option<Arc<dyn AudioSink>>,
        on_frame: Arc<dyn Fn() + Send + Sync>,
        open_backend: impl FnOnce(&AtomicBool) -> anyhow::Result<Box<dyn MediaBackend>>,
    ) {
        let opening = Instant::now();
        let notify_ui = || {
            if !shared.cancel.load(Ordering::Acquire) {
                on_frame();
            }
        };

        let set_terminal_error = |msg: String| {
            if let Some(a) = &audio {
                a.set_paused(true);
                a.clear();
            }
            {
                let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                s.loading = false;
                s.playing = false;
                s.error = Some(msg);
                shared.ready_cv.notify_all();
            }
            notify_ui();
        };

        // Open backend off the UI thread; if cancelled before or during open, exit cleanly without leaking anything.
        let mut backend = match open_backend(&shared.cancel) {
            Ok(b) => {
                if shared.cancel.load(Ordering::Acquire) {
                    drop(b);
                    return;
                }
                b
            }
            Err(e) => {
                if !shared.cancel.load(Ordering::Acquire) {
                    set_terminal_error(format!("{e:#}"));
                }
                return;
            }
        };

        let mut info = backend.info();
        {
            let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            s.width = info.width;
            s.height = info.height;
            s.duration_s = info.duration_s;
            s.fps = info.fps;
            s.has_audio = info.has_audio;
            s.notice = info.notice.clone();
            s.playing = autoplay;
        }

        // Require at least one valid decoded video frame before becoming ready.
        let first = match backend.read_video() {
            Ok(Some(frame)) => frame,
            Ok(None) => {
                if !shared.cancel.load(Ordering::Acquire) {
                    set_terminal_error(orbiters_i18n::tr("This video has no playable frames.").into());
                }
                return;
            }
            Err(e) => {
                if !shared.cancel.load(Ordering::Acquire) {
                    set_terminal_error(format!("{e:#}"));
                }
                return;
            }
        };

        if shared.cancel.load(Ordering::Acquire) {
            return;
        }

        orbiters_core::log_info!(
            "video playback ready size={}x{} fps={} open_ms={} audio_clock={}",
            first.width, first.height, info.fps, opening.elapsed().as_millis(),
            info.has_audio && audio.as_ref().is_some_and(|a| a.tracks_played_frames())
        );
        let mut serial = 0u64;
        let fallback_fps = info.fps.max(1.0);
        let mut publish = |frame: RawVideoFrame, playing: bool, looping: bool, ended: bool, dur_hint: f64| -> (f64, f64) {
            serial += 1;
            let pts_s = frame.pts_s;
            let fdur = if frame.duration_s > 0.0 { frame.duration_s } else { 1.0 / fallback_fps };
            let end_s = pts_s + fdur;
            let w = frame.width;
            let h = frame.height;
            if !shared.cancel.load(Ordering::Acquire) {
                {
                    let mut f = shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    *f = Some(Arc::new(DecodedFrame { serial, seek: shared.seek_done.load(Ordering::Acquire), pts_s, width: w, height: h, rgba: frame.rgba }));
                }
                {
                    let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    s.width = w;
                    s.height = h;
                    s.duration_s = dur_hint.max(end_s);
                    s.position_s = pts_s;
                    s.playing = playing;
                    s.looping = looping;
                    s.ended = ended;
                    s.loading = false;
                    s.frame_serial = serial;
                    shared.ready_cv.notify_all();
                }
                on_frame();
            }
            (pts_s, end_s)
        };

        let (mut current_pos_s, mut last_frame_end_s) = publish(first, autoplay, false, false, info.duration_s);
        let mut playing = autoplay;
        let mut looping = false;
        let mut ended = false;
        let mut video_eof = false;
        let mut frames_since_rewind = 1u64;
        let mut pending: Option<RawVideoFrame> = None;
        let mut clock_base = Instant::now();
        let mut clock_pts_s = current_pos_s;
        // Seconds of the video a second: 1 with sound, which sets the clock and is never stretched.
        let mut rate = 1.0f64;
        let mut terminal_error = false;
        let mut audio_st = AudioPumpState {
            eof: !info.has_audio,
            anchor_pts_s: None,
            max_end_s: 0.0,
            last_dev_gen: audio.as_ref().map_or(0, |a| a.device_generation()),
            last_played_frames: 0,
            last_played_at: Instant::now(),
        };
        // Set by forward steps: the sound reader is not at the frame shown until both streams are put back (REC-10).
        let mut sound_behind = false;

        if let Some(a) = &audio {
            a.set_paused(!playing);
            if playing && info.has_audio {
                pump_audio(backend.as_mut(), a.as_ref(), &mut audio_st, current_pos_s, &shared.cancel);
            }
        }

        let sync_state = |playing: bool, looping: bool, ended: bool, pos_s: f64, err: Option<String>| {
            if shared.cancel.load(Ordering::Acquire) {
                return;
            }
            {
                let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                s.playing = playing;
                s.looping = looping;
                s.ended = ended;
                s.position_s = pos_s;
                s.loading = false;
                if let Some(e) = err {
                    s.error = Some(e);
                }
                shared.ready_cv.notify_all();
            }
            on_frame();
        };

        let mut queued_cmds: Vec<Cmd> = Vec::new();
        let mut sample_start = Instant::now();
        let mut sample_pts = current_pos_s;
        let mut decoded = 0u64;
        let mut max_decode = Duration::ZERO;
        let mut max_refill = Duration::ZERO;

        loop {
            if shared.cancel.load(Ordering::Acquire) {
                return;
            }
            #[cfg(test)]
            shared.loop_iters.fetch_add(1, Ordering::AcqRel);

            let mut wait: Option<Duration> = None;
            let mut catch_up = None;

            if playing && !terminal_error {
                // Detect audio output device change / disconnect and resync audio cleanly to current video position.
                let mut audio_clock = None;
                let mut now_pts = clock_pts_s + clock_base.elapsed().as_secs_f64() * rate;
                if let Some(a) = &audio {
                    if info.has_audio {
                        let gen = a.device_generation();
                        if gen != audio_st.last_dev_gen {
                            audio_st.last_dev_gen = gen;
                            if backend.reset_audio(now_pts) {
                                audio_st.eof = false;
                                audio_st.max_end_s = 0.0;
                            }
                            a.clear();
                            audio_st.anchor_pts_s = None;
                            audio_st.last_played_frames = 0;
                            audio_st.last_played_at = Instant::now();
                            clock_pts_s = now_pts;
                            clock_base = Instant::now();
                        }
                        let refill_start = Instant::now();
                        pump_audio(backend.as_mut(), a.as_ref(), &mut audio_st, now_pts, &shared.cancel);
                        max_refill = max_refill.max(refill_start.elapsed());

                        // Couple playback clock to played audio when audio is actively draining.
                        if a.tracks_played_frames() {
                            if let Some(anchor) = audio_st.anchor_pts_s {
                                let played = a.played_frames();
                                if played > audio_st.last_played_frames {
                                    audio_st.last_played_frames = played;
                                    audio_st.last_played_at = Instant::now();
                                    let audio_pts = anchor + played as f64 / AUDIO_RATE as f64;
                                    audio_clock = Some((a, anchor));
                                    now_pts = audio_pts;
                                    clock_pts_s = audio_pts;
                                    clock_base = Instant::now();
                                } else if !audio_st.eof && a.buffered_frames() > 0 && audio_st.last_played_at.elapsed() < Duration::from_millis(120) {
                                    // Sink hasn't started draining yet (brief startup latency): hold video at anchor
                                    // so video doesn't race ahead during audio device warm-up.
                                    audio_clock = Some((a, anchor));
                                    now_pts = anchor + played as f64 / AUDIO_RATE as f64;
                                    clock_pts_s = now_pts;
                                    clock_base = Instant::now();
                                }
                            }
                        }
                    }
                }

                // Read next video frame if not already buffered and not at EOF.
                if pending.is_none() && !video_eof {
                    let before = Instant::now();
                    let next = backend.read_playing(now_pts);
                    max_decode = max_decode.max(before.elapsed());
                    // Decoding can consume most of a refresh interval. Waiting
                    // from the pre-decode timestamp adds that cost a second time.
                    now_pts = match audio_clock {
                        Some((a, anchor)) => anchor + a.played_frames() as f64 / AUDIO_RATE as f64,
                        None => clock_pts_s + clock_base.elapsed().as_secs_f64() * rate,
                    };
                    match next {
                        Ok(Some(f)) => {
                            frames_since_rewind += 1;
                            pending = Some(f);
                        }
                        Ok(None) => {
                            video_eof = true;
                        }
                        Err(e) => {
                            playing = false;
                            terminal_error = true;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                                a.clear();
                            }
                            sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                        }
                    }
                }

                if playing && !terminal_error {
                    if let Some(ref f) = pending {
                        if f.pts_s <= now_pts + 0.004 {
                            let frame = pending.take().unwrap();
                            // When even skipping RGB copies cannot keep up, don't
                            // spend seconds decoding old GOPs. Seek both tracks
                            // together, after giving real input first refusal.
                            if now_pts - (frame.pts_s + frame.duration_s) > 1.5 && now_pts < info.duration_s {
                                catch_up = Some(now_pts);
                            }
                            let dur_hint = info.duration_s;
                            let (pos, end) = publish(frame, true, looping, false, dur_hint);
                            current_pos_s = pos;
                            last_frame_end_s = end;
                            decoded += 1;
                            if sample_start.elapsed() >= Duration::from_secs(5) {
                                orbiters_core::log_info!(
                                    "video playback wall_ms={} media_ms={} frames={} viewer_missed={} max_decode_ms={} max_refill_ms={} late_ms={}",
                                    sample_start.elapsed().as_millis(), ((pos - sample_pts) * 1000.0) as i64, decoded,
                                    shared.missed_by_viewer.swap(0, Ordering::Relaxed), max_decode.as_millis(), max_refill.as_millis(),
                                    ((now_pts - pos).max(0.0) * 1000.0) as u64
                                );
                                sample_start = Instant::now();
                                sample_pts = pos;
                                decoded = 0;
                                max_decode = Duration::ZERO;
                                max_refill = Duration::ZERO;
                            }
                            wait = Some(Duration::ZERO);
                        } else {
                            let rem = ((f.pts_s - now_pts) / rate).clamp(0.001, 0.020);
                            wait = Some(Duration::from_secs_f64(rem));
                        }
                    } else if video_eof {
                        // Wait for both the final video frame's display duration AND any trailing audio to finish.
                        let target_end = last_frame_end_s.max(info.duration_s);
                        let video_done = now_pts + 0.002 >= target_end;
                        let audio_done = match &audio {
                            Some(a) if info.has_audio => {
                                if !audio_st.eof {
                                    false
                                } else if a.tracks_played_frames() {
                                    a.buffered_frames() == 0
                                } else {
                                    now_pts + 0.002 >= audio_st.max_end_s
                                }
                            }
                            _ => true,
                        };
                        if video_done && audio_done {
                            if looping {
                                if frames_since_rewind == 0 {
                                    // Guard against seekable input returning EOF immediately after rewind.
                                    playing = false;
                                    terminal_error = true;
                                    if let Some(a) = &audio {
                                        a.set_paused(true);
                                        a.clear();
                                    }
                                    sync_state(
                                        false,
                                        looping,
                                        false,
                                        current_pos_s,
                                        Some(orbiters_i18n::tr("Could not read frames after looping.").into()),
                                    );
                                } else if let Err(e) = backend.seek(0.0) {
                                    playing = false;
                                    terminal_error = true;
                                    if let Some(a) = &audio {
                                        a.set_paused(true);
                                        a.clear();
                                    }
                                    sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                                } else {
                                    if let Some(a) = &audio {
                                        a.clear();
                                    }
                                    audio_st.eof = !info.has_audio;
                                    audio_st.anchor_pts_s = None;
                                    audio_st.max_end_s = 0.0;
                                    audio_st.last_played_frames = 0;
                                    audio_st.last_played_at = Instant::now();
                                    video_eof = false;
                                    frames_since_rewind = 0;
                                    clock_base = Instant::now();
                                    clock_pts_s = 0.0;
                                    current_pos_s = 0.0;
                                    last_frame_end_s = 0.0;
                                    ended = false;
                                    sample_start = Instant::now();
                                    sample_pts = 0.0;
                                    decoded = 0;
                                    max_decode = Duration::ZERO;
                                    max_refill = Duration::ZERO;
                                    shared.missed_by_viewer.store(0, Ordering::Relaxed);
                                    // Yield to command draining on every iteration so Stop is never starved.
                                    wait = Some(Duration::ZERO);
                                }
                            } else {
                                playing = false;
                                ended = true;
                                if let Some(a) = &audio {
                                    a.set_paused(true);
                                    a.clear();
                                }
                                sync_state(false, looping, true, target_end.max(audio_st.max_end_s), None);
                            }
                        } else {
                            let rem_v = (target_end - now_pts).max(0.0) / rate;
                            let rem_a = if !audio_done { 0.015 } else { 0.0 };
                            wait = Some(Duration::from_secs_f64(rem_v.max(rem_a).clamp(0.002, 0.020)));
                        }
                    } else {
                        wait = Some(Duration::from_millis(10));
                    }
                }
            }

            // Receive commands: when paused (wait == None) and no queued commands, block on `rx.recv()` with ZERO idle wakes!
            if queued_cmds.is_empty() {
                match wait {
                    None => match rx.recv() {
                        Ok(c) => queued_cmds.push(c),
                        Err(_) => return,
                    },
                    Some(d) if d.is_zero() => match rx.try_recv() {
                        Ok(c) => queued_cmds.push(c),
                        Err(mpsc::TryRecvError::Empty) => {}
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    },
                    Some(d) => match rx.recv_timeout(d) {
                        Ok(c) => queued_cmds.push(c),
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    },
                }
            }
            while let Ok(c) = rx.try_recv() {
                queued_cmds.push(c);
            }

            if queued_cmds.is_empty() {
                if let Some(target) = catch_up {
                    orbiters_core::log_info!("video catching up late_ms={}", ((target - current_pos_s) * 1000.0) as u64);
                    queued_cmds.push(Cmd::Seek(target, shared.seek_done.load(Ordering::Acquire)));
                }
            }

            // Coalesce consecutive Seek commands so fast scrubbing never backs up the decoder.
            let mut filtered = Vec::with_capacity(queued_cmds.len());
            for c in queued_cmds.drain(..) {
                if matches!(c, Cmd::Stop) {
                    return;
                }
                if matches!(c, Cmd::Seek(..)) && matches!(filtered.last(), Some(Cmd::Seek(..))) {
                    *filtered.last_mut().unwrap() = c;
                } else {
                    filtered.push(c);
                }
            }

            let mut idx = 0;
            while idx < filtered.len() {
                let c = std::mem::replace(&mut filtered[idx], Cmd::Pause);
                idx += 1;
                let c = match c {
                    Cmd::Step(delta) if delta < 0 && !terminal_error => {
                        if let Some(time) = backend.previous_time(current_pos_s, delta) {
                            playing = false;
                            if let Some(sink) = &audio { sink.set_paused(true); }
                            // A step back is no seek anyone waits on: it keeps the tag of the last one carried out.
                            Cmd::Seek(time, shared.seek_done.load(Ordering::Acquire))
                        } else {
                            c
                        }
                    }
                    _ => c,
                };
                match c {
                    Cmd::Stop => return,
                    Cmd::Play => {
                        if terminal_error {
                            continue;
                        }
                        if ended {
                            if let Err(e) = backend.seek(0.0) {
                                terminal_error = true;
                                sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                                continue;
                            }
                            pending = None;
                            video_eof = false;
                            frames_since_rewind = 0;
                            current_pos_s = 0.0;
                            last_frame_end_s = 0.0;
                            ended = false;
                            audio_st.eof = !info.has_audio;
                            audio_st.anchor_pts_s = None;
                            audio_st.max_end_s = 0.0;
                            audio_st.last_played_frames = 0;
                            if let Some(a) = &audio {
                                a.clear();
                            }
                        }
                        if std::mem::take(&mut sound_behind) && info.has_audio && !ended {
                            match reposition_after_steps(backend.as_mut(), current_pos_s) {
                                Ok(next) => {
                                    video_eof = next.is_none();
                                    pending = next;
                                }
                                Err(e) => {
                                    terminal_error = true;
                                    sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                                    continue;
                                }
                            }
                            audio_st.eof = false;
                            audio_st.anchor_pts_s = None;
                            audio_st.max_end_s = 0.0;
                            audio_st.last_played_frames = 0;
                            if let Some(a) = &audio {
                                a.clear();
                            }
                        }
                        playing = true;
                        clock_base = Instant::now();
                        clock_pts_s = current_pos_s;
                        audio_st.last_played_at = Instant::now();
                        if let Some(a) = &audio {
                            a.set_paused(false);
                        }
                        sync_state(true, looping, false, current_pos_s, None);
                    }
                    Cmd::Pause => {
                        playing = false;
                        if let Some(a) = &audio {
                            a.set_paused(true);
                        }
                        sync_state(false, looping, ended, current_pos_s, None);
                    }
                    Cmd::Toggle => {
                        if terminal_error {
                            continue;
                        }
                        if playing {
                            playing = false;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                            }
                            sync_state(false, looping, ended, current_pos_s, None);
                        } else {
                            if ended {
                                if let Err(e) = backend.seek(0.0) {
                                    terminal_error = true;
                                    sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                                    continue;
                                }
                                pending = None;
                                video_eof = false;
                                frames_since_rewind = 0;
                                current_pos_s = 0.0;
                                last_frame_end_s = 0.0;
                                ended = false;
                                audio_st.eof = !info.has_audio;
                                audio_st.anchor_pts_s = None;
                                audio_st.max_end_s = 0.0;
                                audio_st.last_played_frames = 0;
                                if let Some(a) = &audio {
                                    a.clear();
                                }
                            }
                            if std::mem::take(&mut sound_behind) && info.has_audio && !ended {
                                match reposition_after_steps(backend.as_mut(), current_pos_s) {
                                    Ok(next) => {
                                        video_eof = next.is_none();
                                        pending = next;
                                    }
                                    Err(e) => {
                                        terminal_error = true;
                                        sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                                        continue;
                                    }
                                }
                                audio_st.eof = false;
                                audio_st.anchor_pts_s = None;
                                audio_st.max_end_s = 0.0;
                                audio_st.last_played_frames = 0;
                                if let Some(a) = &audio {
                                    a.clear();
                                }
                            }
                            playing = true;
                            clock_base = Instant::now();
                            clock_pts_s = current_pos_s;
                            audio_st.last_played_at = Instant::now();
                            if let Some(a) = &audio {
                                a.set_paused(false);
                            }
                            sync_state(true, looping, false, current_pos_s, None);
                        }
                    }
                    Cmd::Seek(target_s, tag) => {
                        shared.seek_done.store(tag, Ordering::Release);
                        if terminal_error {
                            continue;
                        }
                        sound_behind = false;
                        let target_s = target_s.clamp(0.0, info.duration_s.max(last_frame_end_s).max(0.0));
                        pending = None;
                        video_eof = false;
                        ended = false;
                        audio_st.eof = !info.has_audio;
                        audio_st.anchor_pts_s = None;
                        audio_st.max_end_s = 0.0;
                        audio_st.last_played_frames = 0;
                        if let Some(a) = &audio {
                            a.clear();
                        }

                        // Interruptible exact seek across arbitrary GOP length and VFR gaps.
                        let mut seek_from = target_s;
                        let mut shown: Option<RawVideoFrame> = None;
                        let mut interrupted = false;
                        let mut seek_err: Option<anyhow::Error> = None;

                        for attempt in 0..3 {
                            if let Err(e) = backend.seek(seek_from) {
                                seek_err = Some(e);
                                break;
                            }
                            let mut prev: Option<RawVideoFrame> = None;
                            let mut first_pts_after_seek: Option<f64> = None;
                            loop {
                                if has_interrupting_cmd(&rx, &mut queued_cmds, &shared.cancel) {
                                    interrupted = true;
                                    break;
                                }
                                // Seek preroll needs dependencies, not an RGB
                                // copy of every frame since the last keyframe.
                                match backend.read_playing(target_s) {
                                    Ok(Some(f)) => {
                                        if first_pts_after_seek.is_none() {
                                            first_pts_after_seek = Some(f.pts_s);
                                        }
                                        if f.pts_s > target_s + 0.0005 {
                                            if prev.is_some() {
                                                pending = Some(f);
                                                break;
                                            } else {
                                                // Demuxer landed after target_s: retry earlier if possible.
                                                prev = Some(f);
                                                break;
                                            }
                                        }
                                        prev = Some(f);
                                        if prev.as_ref().unwrap().pts_s + 0.0005 >= target_s {
                                            break;
                                        }
                                    }
                                    Ok(None) => {
                                        video_eof = true;
                                        break;
                                    }
                                    Err(e) => {
                                        seek_err = Some(e);
                                        break;
                                    }
                                }
                            }
                            if interrupted || seek_err.is_some() {
                                break;
                            }
                            // If first decoded frame was still after target_s and we didn't seek to 0 yet, retry earlier.
                            if let Some(fp) = first_pts_after_seek {
                                if fp > target_s + 0.002 && seek_from > 0.0 && attempt < 2 {
                                    seek_from = if attempt == 0 { (seek_from - 2.0).max(0.0) } else { 0.0 };
                                    pending = None;
                                    video_eof = false;
                                    continue;
                                }
                            }
                            shown = prev;
                            break;
                        }

                        if interrupted {
                            break;
                        }
                        if let Some(e) = seek_err {
                            playing = false;
                            terminal_error = true;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                                a.clear();
                            }
                            sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                            continue;
                        }
                        if let Some(frame) = shown {
                            frames_since_rewind = 1;
                            let dur_hint = info.duration_s;
                            let (pos, end) = publish(frame, playing, looping, false, dur_hint);
                            current_pos_s = pos;
                            last_frame_end_s = end;
                        } else {
                            current_pos_s = target_s;
                            sync_state(playing, looping, video_eof, current_pos_s, None);
                        }
                        clock_base = Instant::now();
                        clock_pts_s = current_pos_s;
                        audio_st.last_played_at = Instant::now();
                        info = backend.info();
                    }
                    Cmd::Step(delta) => {
                        if terminal_error {
                            continue;
                        }
                        playing = false;
                        if let Some(a) = &audio {
                            a.set_paused(true);
                            a.clear();
                        }
                        audio_st.anchor_pts_s = None;
                        audio_st.last_played_frames = 0;

                        if delta > 0 {
                            sound_behind = true;
                            let mut stepped: Option<RawVideoFrame> = None;
                            let mut err: Option<anyhow::Error> = None;
                            for _ in 0..delta {
                                if has_interrupting_cmd(&rx, &mut queued_cmds, &shared.cancel) {
                                    break;
                                }
                                let next = if let Some(p) = pending.take() {
                                    Ok(Some(p))
                                } else if video_eof {
                                    Ok(None)
                                } else {
                                    backend.read_video()
                                };
                                match next {
                                    Ok(Some(f)) => {
                                        stepped = Some(f);
                                    }
                                    Ok(None) => {
                                        video_eof = true;
                                        ended = true;
                                        break;
                                    }
                                    Err(e) => {
                                        err = Some(e);
                                        break;
                                    }
                                }
                            }
                            if let Some(e) = err {
                                terminal_error = true;
                                sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                            } else if let Some(frame) = stepped {
                                frames_since_rewind += 1;
                                let dur_hint = info.duration_s;
                                let (pos, end) = publish(frame, false, looping, false, dur_hint);
                                current_pos_s = pos;
                                last_frame_end_s = end;
                                ended = false;
                            } else {
                                sync_state(false, looping, ended, current_pos_s, None);
                            }
                        } else if delta < 0 {
                            // Exact backward frame stepping across arbitrary GOP lengths and large VFR gaps.
                            let steps_back = (-delta) as usize;
                            pending = None;
                            video_eof = false;
                            ended = false;
                            audio_st.eof = !info.has_audio;
                            let target_cur = current_pos_s;
                            let mut chosen: Option<RawVideoFrame> = None;
                            let mut next_after: Option<RawVideoFrame> = None;
                            let mut err: Option<anyhow::Error> = None;
                            let mut interrupted = false;

                            // Exponentially expand lookback until we start before `target_cur` (or hit 0.0).
                            let lookbacks = [0.5, 2.0, 8.0, 32.0, f64::INFINITY];
                            for back in lookbacks {
                                let seek_pos = if back.is_finite() { (target_cur - back).max(0.0) } else { 0.0 };
                                if let Err(e) = backend.seek(seek_pos) {
                                    err = Some(e);
                                    break;
                                }
                                let mut ring: std::collections::VecDeque<RawVideoFrame> = std::collections::VecDeque::with_capacity(steps_back + 1);
                                let mut first_pts: Option<f64> = None;
                                let mut hit_cur = None;
                                loop {
                                    if has_interrupting_cmd(&rx, &mut queued_cmds, &shared.cancel) {
                                        interrupted = true;
                                        break;
                                    }
                                    match backend.read_video() {
                                        Ok(Some(f)) => {
                                            if first_pts.is_none() {
                                                first_pts = Some(f.pts_s);
                                            }
                                            if f.pts_s >= target_cur - 1e-6 {
                                                hit_cur = Some(f);
                                                break;
                                            }
                                            if ring.len() == steps_back {
                                                ring.pop_front();
                                            }
                                            ring.push_back(f);
                                        }
                                        Ok(None) => break,
                                        Err(e) => {
                                            err = Some(e);
                                            break;
                                        }
                                    }
                                }
                                if interrupted || err.is_some() {
                                    break;
                                }
                                // Need enough prior frames unless we already started from the beginning (0.0).
                                if ring.len() >= steps_back || seek_pos <= 0.0 {
                                    if let Some(target_frame) = ring.pop_front() {
                                        // The next frame after `target_frame` is either the next entry in `ring` or `hit_cur`.
                                        next_after = ring.pop_front().or(hit_cur);
                                        chosen = Some(target_frame);
                                    } else if let Some(first_frame) = hit_cur {
                                        // Already at frame 0.
                                        chosen = Some(first_frame);
                                    }
                                    break;
                                }
                                // Otherwise lookback didn't go back far enough (e.g. VFR gap > 0.5 s): expand!
                            }

                            if interrupted {
                                break;
                            }
                            if let Some(e) = err {
                                terminal_error = true;
                                sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                            } else if let Some(frame) = chosen {
                                pending = next_after;
                                let dur_hint = info.duration_s;
                                let (pos, end) = publish(frame, false, looping, false, dur_hint);
                                current_pos_s = pos;
                                last_frame_end_s = end;
                            }
                        }
                        if backend.reset_audio(current_pos_s) {
                            audio_st.eof = !info.has_audio;
                            audio_st.max_end_s = 0.0;
                        }
                        clock_base = Instant::now();
                        clock_pts_s = current_pos_s;
                    }
                    Cmd::SetLoop(l) => {
                        looping = l;
                        sync_state(playing, looping, ended, current_pos_s, None);
                    }
                    Cmd::SetVolume(v) => {
                        if let Some(a) = &audio {
                            a.set_volume(v);
                        }
                    }
                    Cmd::SetMuted(m) => {
                        if let Some(a) = &audio {
                            a.set_muted(m);
                        }
                    }
                    Cmd::SetRate(r) => {
                        if audio.is_none() && r.is_finite() {
                            // From where it is now: no jump, forward or back.
                            if playing {
                                clock_pts_s += clock_base.elapsed().as_secs_f64() * rate;
                                clock_base = Instant::now();
                            }
                            rate = r.clamp(0.1, 4.0);
                        }
                    }
                }
                // A restart or seek changes the baseline for the next report.
                if !matches!(c, Cmd::SetLoop(_) | Cmd::SetVolume(_) | Cmd::SetMuted(_)) {
                    sample_start = Instant::now();
                    sample_pts = current_pos_s;
                    decoded = 0;
                    max_decode = Duration::ZERO;
                    max_refill = Duration::ZERO;
                    shared.missed_by_viewer.store(0, Ordering::Relaxed);
                }
            }
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
mod imp {
    pub use super::engine::LetGo;
    use super::engine::PlayerCore;
    use super::{AudioSink, DecodedFrame, PlayerState};
    #[cfg(windows)]
    use super::mf::MfReader as Reader;
    #[cfg(target_os = "macos")]
    use crate::probe::Reader;
    use std::path::PathBuf;
    use std::sync::atomic::Ordering;
    use std::sync::Arc;
    use std::time::Duration;

    pub struct VideoPlayer {
        core: PlayerCore,
    }

    impl VideoPlayer {
        /// Opens `path` asynchronously off the UI thread. Never blocks the caller on I/O or decoding.
        pub fn open(
            path: PathBuf,
            autoplay: bool,
            audio: Option<Arc<dyn AudioSink>>,
            on_frame: Arc<dyn Fn() + Send + Sync>,
        ) -> anyhow::Result<Self> {
            #[cfg(windows)]
            let sound = audio.is_some();
            let core = PlayerCore::spawn(autoplay, audio, on_frame, move |cancel| {
                if cancel.load(Ordering::Acquire) {
                    anyhow::bail!("cancelled"); // i18n: not shown
                }
                #[cfg(windows)]
                let r = Reader::open(&path, sound)?;
                #[cfg(target_os = "macos")]
                let r = Reader::open(&path)?;
                Ok(Box::new(r))
            })?;
            Ok(Self { core })
        }

        pub fn play(&self) {
            self.core.play();
        }

        pub fn pause(&self) {
            self.core.pause();
        }

        pub fn toggle_play(&self) {
            self.core.toggle_play();
        }

        pub fn seek(&self, seconds: f64) {
            self.core.seek(seconds);
        }

        /// [`Self::seek`], returning its tag: the frames shown for it carry it ([`DecodedFrame::seek`]).
        pub fn seek_tagged(&self, seconds: f64) -> u64 {
            self.core.seek_tagged(seconds)
        }

        pub fn step_frame(&self, delta: i32) {
            self.core.step_frame(delta);
        }

        pub fn set_loop(&self, looping: bool) {
            self.core.set_loop(looping);
        }

        pub fn set_volume(&self, volume: f32) {
            self.core.set_volume(volume);
        }

        pub fn set_muted(&self, muted: bool) {
            self.core.set_muted(muted);
        }

        /// How many seconds of the video play in one (0.1 to 4), for a player opened without sound; one with sound keeps to 1.
        pub fn set_rate(&self, rate: f64) {
            self.core.set_rate(rate);
        }

        pub fn state(&self) -> PlayerState {
            self.core.state()
        }

        pub fn take_latest_frame(&self, last_serial: u64) -> Option<Arc<DecodedFrame>> {
            self.core.take_latest_frame(last_serial)
        }

        pub fn current_frame(&self) -> Option<Arc<DecodedFrame>> {
            self.core.current_frame()
        }

        /// Waits up to `timeout` for initial open + first frame (or error). Use in tests; UI polls asynchronously.
        pub fn wait_ready(&self, timeout: Duration) -> PlayerState {
            self.core.wait_ready(timeout)
        }

        /// Stops without waiting: the sound ends now. What needs the file free (a new name, the bin) waits with the result, on a
        /// thread of its own.
        pub fn let_go(self) -> LetGo {
            self.core.let_go()
        }

        /// Signals stop and waits up to `timeout` for the decoder thread to release OS file handles.
        pub fn close_with_timeout(&mut self, timeout: Duration) -> bool {
            self.core.close_with_timeout(timeout)
        }
    }

}

#[cfg(windows)]
mod mf {
    use super::engine::AUDIO_RATE;
    use super::{extract_visible_rgba, MediaBackend, RawAudioPacket, RawVideoFrame, StreamInfo, VisibleLayout};
    use crate::encoder::MfGuard;
    use anyhow::{anyhow, Context};
    use std::path::Path;
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8X8_UNORM};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    const AUDIO_CHANNELS: u32 = 2;

    fn unpack_u64(v: u64) -> (u32, u32) {
        ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
    }

    /// Reads `MF_MT_MINIMUM_DISPLAY_APERTURE` or `MF_MT_GEOMETRIC_APERTURE` from a media type if present.
    pub(crate) unsafe fn read_display_aperture(mt: &IMFMediaType, coded_w: u32, coded_h: u32) -> Option<(u32, u32, u32, u32)> {
        for key in [&MF_MT_MINIMUM_DISPLAY_APERTURE, &MF_MT_GEOMETRIC_APERTURE] {
            let mut buf = [0u8; 16];
            if unsafe { mt.GetBlob(key, &mut buf, None) }.is_ok() {
                // MFVideoArea layout: OffsetX (i16 value, u16 fract), OffsetY (i16 value, u16 fract), Area (i32 cx, i32 cy)
                let ox = i16::from_le_bytes([buf[2], buf[3]]).max(0) as u32;
                let oy = i16::from_le_bytes([buf[6], buf[7]]).max(0) as u32;
                let cx = i32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]);
                let cy = i32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
                if cx > 0 && cy > 0 {
                    let w = (cx as u32).min(coded_w.saturating_sub(ox));
                    let h = (cy as u32).min(coded_h.saturating_sub(oy));
                    if w > 0 && h > 0 {
                        return Some((ox, oy, w, h));
                    }
                }
            }
        }
        None
    }

    /// Reads clockwise rotation in degrees (0, 90, 180, 270) from `MF_MT_VIDEO_ROTATION`.
    pub(crate) unsafe fn read_rotation_deg(mt: &IMFMediaType) -> u32 {
        match unsafe { mt.GetUINT32(&MF_MT_VIDEO_ROTATION) }.unwrap_or(0) {
            90 => 90,
            180 => 180,
            270 => 270,
            _ => 0,
        }
    }

    /// Detects HDR transfer functions (PQ / HLG) on `mt`.
    pub(crate) unsafe fn detect_hdr_notice(mt: &IMFMediaType) -> Option<String> {
        let tf = unsafe { mt.GetUINT32(&MF_MT_TRANSFER_FUNCTION) }.unwrap_or(0);
        // MFVideoTransFunc_2084 = 15 (HDR10/PQ), MFVideoTransFunc_HLG = 16
        if tf == 15 || tf == 16 {
            Some(orbiters_i18n::tr("HDR video is shown without tone mapping; colours may look flat.").into())
        } else {
            None
        }
    }

    /// Reads decoded pictures back from the graphics card through one texture of ours (batch 1237). Locking a sample's own buffer makes
    /// Media Foundation keep such a texture for every sample of its pool: a dozen of 8 MB each for a 1080p video.
    struct ReadBack {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        texture: Option<(ID3D11Texture2D, D3D11_TEXTURE2D_DESC)>,
    }

    impl ReadBack {
        /// `sample`'s picture, by `with(bytes, height, bytes a row)`, top row first. None when it is not one 32-bit texture of the card: it
        /// is then read as any other sample.
        fn read<T>(&mut self, sample: &IMFSample, with: impl FnOnce(&[u8], u32, usize) -> T) -> Option<T> {
            use windows::core::Interface;
            // SAFETY: COM calls on objects held here; the mapped bytes are read before they are unmapped.
            unsafe {
                if sample.GetBufferCount().ok()? != 1 {
                    return None;
                }
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0).ok()?.cast().ok()?;
                let mut picture: Option<ID3D11Texture2D> = None;
                buffer.GetResource(&ID3D11Texture2D::IID, (&raw mut picture).cast()).ok()?;
                let (picture, slice) = (picture?, buffer.GetSubresourceIndex().ok()?);
                let mut desc = D3D11_TEXTURE2D_DESC::default();
                picture.GetDesc(&mut desc);
                if !matches!(desc.Format, DXGI_FORMAT_B8G8R8X8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM) || desc.SampleDesc.Count != 1 || desc.MipLevels != 1 {
                    return None;
                }
                let same = |d: &D3D11_TEXTURE2D_DESC| (d.Width, d.Height, d.Format) == (desc.Width, desc.Height, desc.Format);
                if !self.texture.as_ref().is_some_and(|(_, d)| same(d)) {
                    let ours = D3D11_TEXTURE2D_DESC {
                        ArraySize: 1,
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                        ..desc
                    };
                    let mut made = None;
                    self.device.CreateTexture2D(&ours, None, Some(&mut made)).ok()?;
                    self.texture = Some((made?, ours));
                }
                let (texture, _) = self.texture.as_ref()?;
                self.context.CopySubresourceRegion(texture, 0, 0, 0, 0, &picture, slice, None);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                self.context.Map(texture, 0, D3D11_MAP_READ, 0, Some(&mut map)).ok()?;
                let row = map.RowPitch as usize;
                let out = with(std::slice::from_raw_parts(map.pData.cast::<u8>(), row * desc.Height as usize), desc.Height, row);
                self.context.Unmap(texture, 0);
                Some(out)
            }
        }
    }

    pub(super) struct MfReader {
        reader: IMFSourceReader,
        first: Option<RawVideoFrame>,
        ahead: Option<(IMFSample, i64)>,
        _manager: Option<IMFDXGIDeviceManager>,
        /// Reads the graphics card's pictures back, when they are decoded there.
        back: Option<ReadBack>,
        v_stream: u32,
        a_stream: u32,
        layout: VisibleLayout,
        coded_height: u32,
        fps: f64,
        duration_s: f64,
        has_audio: bool,
        notice: Option<String>,
        bottom_up: bool,
        row_stride: usize,
        _mf: MfGuard, // Must drop AFTER reader so MFShutdown/CoUninitialize run after COM release.
    }

    /// `CODECAPI_AVDecNumWorkerThreads`.
    const DECODER_THREADS: GUID = GUID::from_u128(0x9561c3e8_ea9e_4435_9b1e_a93e691894d8);

    /// The decoder's threads for a video without sound (a background, a card): by default it takes one per processor, and each holds
    /// its own pictures: 106 MB for a 720p file on 20 processors, 42 MB with two. The pictures are the same. The numbers leave room
    /// for twice the speed; from a larger picture on, the decoder chooses.
    fn silent_decoder_threads(width: u32, height: u32, fps: f64) -> Option<u32> {
        let rate = f64::from(width) * f64::from(height) * fps;
        let limit = |w: f64, h: f64, fps: f64| w * h * fps * 1.05;
        if rate <= 0.0 {
            None
        } else if rate <= limit(1280.0, 720.0, 60.0) {
            Some(2)
        } else if rate <= limit(1920.0, 1088.0, 60.0) {
            Some(4)
        } else {
            None
        }
    }

    impl MfReader {
        /// `sound`: whether its sound is going to be read. One left selected and never read piles up in the source reader, all that
        /// was played of it, for as long as the picture plays.
        pub(super) fn open(path: &Path, sound: bool) -> anyhow::Result<Self> {
            // Windows now and then takes ten seconds and more to say that it cannot read a file with nothing in it.
            if std::fs::metadata(path).is_ok_and(|m| m.len() == 0) {
                return Err(anyhow!("{}", orbiters_i18n::tr("This video has no playable frames.")));
            }
            // The simple converter avoids both the device startup cost and
            // the GPU chroma filtering visible in low-resolution edits. At
            // headset resolution it managed about 60 Mpix/s under load. Keep
            // half that budget free for the viewer, sound and other apps.
            let simple = Self::configured(path, false, sound);
            let high_rate = simple.as_ref().map_or(true, |r| {
                f64::from(r.layout.width) * f64::from(r.layout.height) * r.fps > 30_000_000.0
            });
            if high_rate {
                // Actually read a picture. Some drivers accept RGB32 during
                // setup but fail when asked for the first buffer.
                if let Ok(mut reader) = Self::configured(path, true, sound) {
                    if let Ok(Some(first)) = reader.read_video() {
                        reader.first = Some(first);
                        orbiters_core::log_info!("video reader using D3D11");
                        return Ok(reader);
                    }
                }
            }
            orbiters_core::log_info!("video reader using software conversion");
            simple
        }

        fn configured(path: &Path, accelerated: bool, sound: bool) -> anyhow::Result<Self> {
            let mf = MfGuard::init()?;
            unsafe {
                let url = HSTRING::from(path.as_os_str());
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 3)?;
                let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
                let mut back = None;
                let manager = if accelerated {
                    let (device, context) = crate::encoder::create_video_device()?;
                    let mut token = 0;
                    let mut manager = None;
                    MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
                    let manager = manager.context("create playback device manager")?; // i18n: not shown
                    manager.ResetDevice(&device, token)?;
                    attrs.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
                    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
                    attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
                    back = Some(ReadBack { device, context, texture: None });
                    Some(manager)
                } else {
                    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
                    None
                };
                let reader = MFCreateSourceReaderFromURL(&url, Some(&attrs)).with_context(|| format!("open {}", path.display()))?; // i18n: not shown
                crate::encoder::first_sound_only(&reader);

                let v_stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
                let a_stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

                let native_v = reader.GetNativeMediaType(v_stream, 0).context("no video stream")?; // i18n: not shown
                let (native_w, native_h) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0));
                let (fps_num, fps_den) = unpack_u64(native_v.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0));
                let fps = if fps_num > 0 && fps_den > 0 {
                    (fps_num as f64 / fps_den as f64).clamp(1.0, 240.0)
                } else {
                    30.0
                };
                let rotation_deg = read_rotation_deg(&native_v);
                let notice = detect_hdr_notice(&native_v);
                let native_ap = read_display_aperture(&native_v, native_w.max(1), native_h.max(1));

                let dec_v = MFCreateMediaType()?;
                dec_v.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                dec_v.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
                reader.SetCurrentMediaType(v_stream, None, &dec_v).context("configure RGB32 decoder")?; // i18n: not shown

                let threads = if sound { None } else { silent_decoder_threads(native_w, native_h, fps) };
                if accelerated || threads.is_some() {
                    // The video processor should convert colour only. Its default
                    // frame-rate conversion retimes and drops variable-rate samples.
                    use windows::core::Interface;
                    let pipeline: IMFSourceReaderEx = reader.cast()?;
                    for index in 0.. {
                        let mut category = GUID::zeroed();
                        let mut transform = None;
                        if pipeline.GetTransformForStream(v_stream, index, Some(&mut category), &mut transform).is_err() {
                            break;
                        }
                        if let (true, Some(threads), Some(decoder)) = (category == MFT_CATEGORY_VIDEO_DECODER, threads, &transform) {
                            // A decoder without the setting keeps its own number of threads.
                            let _ = decoder.GetAttributes().and_then(|a| a.SetUINT32(&DECODER_THREADS, threads));
                        }
                        if accelerated && category == MFT_CATEGORY_VIDEO_PROCESSOR {
                            let processor = transform.context("no video processor")?; // i18n: not shown
                            processor.GetAttributes()?.SetUINT32(&MF_XVP_DISABLE_FRC, 1)?;
                        }
                    }
                }
                let cur_v = reader.GetCurrentMediaType(v_stream)?;
                let (coded_w, coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
                let (ox, oy, vw, vh) = read_display_aperture(&cur_v, coded_w, coded_h)
                    .or(native_ap)
                    .unwrap_or_else(|| {
                        let w = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
                        let h = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
                        (0, 0, w, h)
                    });
                let layout = VisibleLayout { offset_x: ox, offset_y: oy, width: vw, height: vh, rotation_deg };
                let default_stride = cur_v.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);

                let has_audio = if !sound {
                    reader.GetNativeMediaType(a_stream, 0).is_ok() && reader.SetStreamSelection(a_stream, false).is_ok()
                } else if reader.GetNativeMediaType(a_stream, 0).is_ok() {
                    let dec_a = MFCreateMediaType()?;
                    dec_a.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                    dec_a.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, AUDIO_RATE)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, AUDIO_CHANNELS)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, AUDIO_CHANNELS * 4)?;
                    dec_a.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, AUDIO_RATE * AUDIO_CHANNELS * 4)?;
                    reader.SetCurrentMediaType(a_stream, None, &dec_a).is_ok()
                } else {
                    false
                };

                let duration_100ns = reader
                    .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                    .ok()
                    .and_then(|v| {
                        let inner = &v.Anonymous.Anonymous;
                        if inner.vt.0 == 21 {
                            Some(inner.Anonymous.uhVal as i64)
                        } else if inner.vt.0 == 20 {
                            Some(inner.Anonymous.hVal)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(0);

                Ok(Self {
                    reader,
                    first: None,
                    ahead: None,
                    _manager: manager,
                    back,
                    v_stream,
                    a_stream,
                    layout,
                    coded_height: coded_h.max(layout.offset_y + layout.height),
                    fps,
                    duration_s: (duration_100ns as f64 / 10_000_000.0).max(0.0),
                    has_audio,
                    notice,
                    bottom_up: default_stride < 0,
                    row_stride: default_stride.unsigned_abs() as usize,
                    _mf: mf,
                })
            }
        }
    }

    impl MediaBackend for MfReader {
        fn info(&self) -> StreamInfo {
            let (width, height) = self.layout.display_size();
            StreamInfo {
                width,
                height,
                fps: self.fps,
                duration_s: self.duration_s,
                has_audio: self.has_audio,
                notice: self.notice.clone(),
            }
        }

        fn read_video(&mut self) -> anyhow::Result<Option<RawVideoFrame>> {
            self.read_playing(0.0)
        }

        fn read_playing(&mut self, now_s: f64) -> anyhow::Result<Option<RawVideoFrame>> {
            if let Some(first) = self.first.take() {
                return Ok(Some(first));
            }
            // Advance the H.264 decoder for dependencies, but avoid the GPU
            // readback and RGBA allocation for frames already off screen. Keep
            // the last sample due until we see the next timestamp. Some MFTs
            // report nominal durations even for variable-rate recordings.
            // Look ahead at most one frame and bound work before checking input.
            let mut due = None;
            let mut skipped = 0;
            unsafe {
                loop {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    if let Some((frame, pts)) = self.ahead.take() {
                        sample = Some(frame);
                        ts = pts;
                    } else {
                        self.reader.ReadSample(self.v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                    }
                    if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                        // Never interpret the previous sample with a new format.
                        due = None;
                        if let Ok(cur) = self.reader.GetCurrentMediaType(self.v_stream) {
                            if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                                let (cw, ch) = unpack_u64(sz);
                                if cw > 0 && ch > 0 {
                                    self.coded_height = ch;
                                    if let Some((ox, oy, vw, vh)) = read_display_aperture(&cur, cw, ch) {
                                        self.layout.offset_x = ox;
                                        self.layout.offset_y = oy;
                                        self.layout.width = vw;
                                        self.layout.height = vh;
                                    } else {
                                        if self.layout.width == 0 || self.layout.offset_x + self.layout.width > cw {
                                            self.layout.offset_x = 0;
                                            self.layout.width = cw;
                                        }
                                        if self.layout.height == 0 || self.layout.offset_y + self.layout.height > ch {
                                            self.layout.offset_y = 0;
                                            self.layout.height = ch;
                                        }
                                    }
                                }
                            }
                            let st = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((self.layout.width * 4) as i32);
                            self.bottom_up = st < 0;
                            self.row_stride = st.unsigned_abs() as usize;
                        }
                    }
                    let (sample, ts) = if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        let Some(last) = due else { return Ok(None) };
                        last
                    } else {
                        let Some(sample) = sample else { continue };
                        if ts as f64 > now_s * 1e7 {
                            if let Some(last) = due {
                                self.ahead = Some((sample, ts));
                                last
                            } else {
                                (sample, ts)
                            }
                        } else if now_s > 0.0 && skipped < 6 {
                            due = Some((sample, ts));
                            skipped += 1;
                            continue;
                        } else {
                            (sample, ts)
                        }
                    };
                    let layout = self.layout;
                    let read = self.back.as_mut().and_then(|b| b.read(&sample, |bytes, height, row| extract_visible_rgba(bytes, height, row, false, layout)));
                    let (dw, dh, rgba) = if let Some(read) = read {
                        read
                    } else {
                        let buffer = sample.ConvertToContiguousBuffer()?;
                        let mut ptr = std::ptr::null_mut();
                        let mut cur_len = 0u32;
                        buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                        let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
                        let read = extract_visible_rgba(slice, self.coded_height, self.row_stride, self.bottom_up, self.layout);
                        buffer.Unlock()?;
                        read
                    };
                    let pts_s = (ts as f64 / 10_000_000.0).max(0.0);
                    let dur_s = sample.GetSampleDuration().unwrap_or(0).max(0) as f64 / 10_000_000.0;
                    return Ok(Some(RawVideoFrame { pts_s, duration_s: dur_s, width: dw, height: dh, rgba }));
                }
            }
        }

        fn read_audio(&mut self) -> anyhow::Result<Option<RawAudioPacket>> {
            if !self.has_audio {
                return Ok(None);
            }
            unsafe {
                loop {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut sample = None;
                    self.reader.ReadSample(self.a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                    if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                        return Ok(None);
                    }
                    let Some(sample) = sample else { continue };
                    let pts_s = (ts as f64 / 10_000_000.0).max(0.0);
                    let dur_s = sample.GetSampleDuration().unwrap_or(0).max(0) as f64 / 10_000_000.0;
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let mut ptr = std::ptr::null_mut();
                    let mut cur_len = 0u32;
                    buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                    let count = ((cur_len as usize) / 4) & !1;
                    let samples = if count >= 2 {
                        std::slice::from_raw_parts(ptr as *const f32, count).to_vec()
                    } else {
                        Vec::new()
                    };
                    buffer.Unlock()?;
                    if !samples.is_empty() {
                        let actual_dur = if dur_s > 0.0 { dur_s } else { (samples.len() / 2) as f64 / AUDIO_RATE as f64 };
                        return Ok(Some(RawAudioPacket { pts_s, duration_s: actual_dur, samples }));
                    }
                }
            }
        }

        fn seek(&mut self, seconds: f64) -> anyhow::Result<()> {
            self.first = None;
            self.ahead = None;
            let clamped = seconds.clamp(0.0, self.duration_s.max(seconds).max(0.0));
            let pos_100ns = (clamped * 10_000_000.0).round() as i64;
            let var = PROPVARIANT::from(pos_100ns);
            unsafe {
                self.reader.SetCurrentPosition(&GUID::zeroed(), &var).context("SetCurrentPosition")?; // i18n: not shown
            }
            Ok(())
        }
    }

    /// Use the same format-change handling as playback. On the first ReadSample the
    /// decoder may pad both axes (2280x1282 becomes 2288x1296, stride 9152).
    /// Skip a black headset lead-in without decoding the entire recording.
    pub(crate) fn poster_frame(path: &Path) -> anyhow::Result<RawVideoFrame> {
        let mut reader = MfReader::configured(path, false, false)?;
        let first = reader.read_video()?.context("no video frame decoded")?; // i18n: not shown
        let visible = |frame: &RawVideoFrame| {
            frame.rgba.chunks_exact(4).step_by(97)
                .filter(|pixel| pixel[..3].iter().any(|&v| v > 18))
                .take(8).count() >= 8
        };
        if visible(&first) { return Ok(first); }
        let duration = reader.duration_s;
        for t in [0.35, 1.25, 3.0, 6.0, duration * 0.6] {
            if t <= 0.0 || t >= duration || reader.seek(t).is_err() { continue; }
            // Seeking may land on the preceding key frame. Skip expired samples
            // in batches, allowing at most a second at the highest source rate.
            for _ in 0..20 {
                let Ok(Some(frame)) = reader.read_playing(t) else { break };
                if visible(&frame) { return Ok(frame); }
                if frame.pts_s + 1.0 / reader.fps >= t { break; }
            }
        }
        Ok(first)
    }

    /// The first frame read after a seek to the middle of each of `count` equal parts (`crate::frames_along`).
    pub(crate) fn frames_along(path: &Path, count: usize, mut each: impl FnMut(usize, RawVideoFrame) -> bool) -> anyhow::Result<()> {
        let mut reader = MfReader::configured(path, false, false)?;
        for i in 0..count {
            reader.seek(reader.duration_s * (i as f64 + 0.5) / count as f64)?;
            let Some(frame) = reader.read_video()? else { break };
            if !each(i, frame) {
                break;
            }
        }
        Ok(())
    }

    pub(crate) use read_display_aperture as read_aperture;
    pub(crate) use read_rotation_deg as read_rotation;

    #[cfg(test)]
    mod fragment_times {
        use super::*;
        use crate::encoder::{create_synthetic_bgra_texture, create_video_device, EncoderConfig, MfEncoder};
        use crate::mixer::{CHUNK_DURATION_100NS, CHUNK_FRAMES};
        use orbiters_core::video::CropRect;

        /// Without fragment start times Media Foundation read real Source-rate recordings up to 0.3 s off from the
        /// first fragment holding a key frame on (frame steps skipped and repeated frames; `crate::fmp4`). Every
        /// fragment of a finished recording has its start time, and Media Foundation reads each frame where written.
        #[test]
        fn media_foundation_reads_a_variable_rate_recording_at_its_written_times() {
            let dir = std::env::temp_dir().join(format!("orbiters-fragment-times-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("uneven.mp4");
            let (w, h) = (640u32, 360u32);
            // On the GPU, as recordings are made, with frames 8 to 33 ms apart.
            let device = create_video_device().ok();
            let mut enc = MfEncoder::open(
                EncoderConfig { path: path.clone(), out_width: w, out_height: h, fps: 60, bitrate_bps: 1_500_000, with_audio: true, fragmented: true },
                device.clone(),
            )
            .unwrap();
            let crop = CropRect { x: 0, y: 0, width: w, height: h };
            let mut written = Vec::new();
            let mut pts = 0i64;
            let mut audio_at = 0i64;
            for f in 0..300u32 {
                // REC-12: a static hold in the middle, as a Source-rate recording writes it (four pictures a second): its
                // fragments hold too few samples for a start time in place.
                let duration = if (100..140).contains(&f) { 2_500_000 } else { 80_000 + ((f * 7919) % 26) as i64 * 10_000 };
                let pixels: Vec<u8> = (0..w * h).flat_map(|i| [(i + f * 5) as u8, (i / w + f * 3) as u8, f as u8, 255]).collect();
                match &device {
                    Some((dev, _)) => enc.write_gpu_frame(&create_synthetic_bgra_texture(dev, w, h, &pixels).unwrap(), crop, pts, duration).unwrap(),
                    None => enc.write_rgba_frame(&pixels, w, h, (w * 4) as usize, true, crop, pts, duration).unwrap(),
                }
                written.push(pts as f64 / 1e7);
                pts += duration;
                while audio_at < pts {
                    let pcm: Vec<u8> = (0..CHUNK_FRAMES).flat_map(|i| (((i as f32 * 0.05).sin() * 8000.0) as i16).to_le_bytes().repeat(2)).collect();
                    enc.write_audio_pcm(&pcm, audio_at, CHUNK_DURATION_100NS).unwrap();
                    audio_at += CHUNK_DURATION_100NS;
                }
            }
            let stats = enc.finalize().unwrap();
            assert!(!stats.seek_degraded, "every fragment was timed");

            // Read only: a second repair pass would hide fragments the first one skipped (REC-12).
            let times = crate::fmp4::add_fragment_start_times(&path).unwrap();
            assert!(times.present > 3 && times.written == 0 && times.skipped == 0, "every fragment has its start time once finished: {times:?}");

            // A late viewer must catch up without paying to copy every missed
            // picture. Reading one exact frame after that must still work.
            let mut playback = MfReader::open(&path, true).unwrap();
            let first = playback.read_video().unwrap().unwrap();
            assert!((first.pts_s - written[0]).abs() < 0.001);
            let current = playback.read_playing(written[5] + 0.002).unwrap().unwrap();
            assert!((current.pts_s - written[5]).abs() < 0.001, "show the picture due now, got {} instead of {}", current.pts_s, written[5]);
            let next = playback.read_video().unwrap().unwrap();
            assert!((next.pts_s - written[6]).abs() < 0.001, "step by exactly one frame");
            drop(playback);
            let mut reader = MfReader::open(&path, true).unwrap();
            let mut read = Vec::new();
            while let Some(frame) = reader.read_video().unwrap() {
                read.push(frame.pts_s);
            }
            assert_eq!(read.len(), written.len());
            // Batch 1237: read back through one texture of ours, a picture is the one Media Foundation's own copy gives, byte for byte.
            if let (Ok(mut ours), Ok(mut theirs)) = (MfReader::configured(&path, true, false), MfReader::configured(&path, true, false)) {
                theirs.back = None;
                let mut same = 0;
                while let (Ok(Some(a)), Ok(Some(b))) = (ours.read_video(), theirs.read_video()) {
                    assert!((a.pts_s, a.width, a.height) == (b.pts_s, b.width, b.height) && a.rgba == b.rgba, "picture {same} differs");
                    same += 1;
                    if same == 40 {
                        break;
                    }
                }
                assert!(same == 40 && ours.back.as_ref().is_some_and(|b| b.texture.is_some()), "{same} pictures, through our texture");
            }
            let worst = read.iter().zip(&written).map(|(r, w)| (r - w).abs()).fold(0.0, f64::max);
            assert!(worst < 0.001, "Media Foundation reads frames up to {:.1} ms from where they were written", worst * 1000.0);
            drop(reader);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}

#[cfg(windows)]
pub(crate) use mf::{frames_along, poster_frame, read_aperture, read_rotation};

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    use super::{AudioSink, DecodedFrame, PlayerState};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    pub struct VideoPlayer;
    pub struct LetGo;

    impl LetGo {
        pub fn wait(&self, _timeout: Duration) -> bool {
            true
        }
    }

    impl VideoPlayer {
        pub fn let_go(self) -> LetGo {
            LetGo
        }
        pub fn open(
            _path: PathBuf,
            _autoplay: bool,
            _audio: Option<Arc<dyn AudioSink>>,
            _on_frame: Arc<dyn Fn() + Send + Sync>,
        ) -> anyhow::Result<Self> {
            anyhow::bail!("{}", orbiters_i18n::tr("In-app video playback is only available on Windows for now."))
        }
        pub fn play(&self) {}
        pub fn pause(&self) {}
        pub fn toggle_play(&self) {}
        pub fn seek(&self, _seconds: f64) {}
        pub fn seek_tagged(&self, _seconds: f64) -> u64 {
            0
        }
        pub fn step_frame(&self, _delta: i32) {}
        pub fn set_loop(&self, _looping: bool) {}
        pub fn set_volume(&self, _volume: f32) {}
        pub fn set_muted(&self, _muted: bool) {}
        pub fn set_rate(&self, _rate: f64) {}
        pub fn state(&self) -> PlayerState {
            PlayerState::default()
        }
        pub fn take_latest_frame(&self, _last_serial: u64) -> Option<Arc<DecodedFrame>> {
            None
        }
        pub fn current_frame(&self) -> Option<Arc<DecodedFrame>> {
            None
        }
        pub fn wait_ready(&self, _timeout: Duration) -> PlayerState {
            PlayerState::default()
        }
        pub fn close_with_timeout(&mut self, _timeout: Duration) -> bool {
            true
        }
    }
}

pub use imp::{LetGo, VideoPlayer};

#[cfg(test)]
mod tests {
    use super::engine::PlayerCore;
    use super::*;
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    struct MockSink {
        pushed: Mutex<VecDeque<f32>>,
        played: AtomicU64,
        dev_gen: AtomicU64,
        paused: AtomicBool,
        tracks: bool,
        total_pushed: AtomicUsize,
    }

    impl MockSink {
        fn new(tracks: bool) -> Arc<Self> {
            Arc::new(Self {
                pushed: Mutex::new(VecDeque::new()),
                played: AtomicU64::new(0),
                dev_gen: AtomicU64::new(0),
                paused: AtomicBool::new(false),
                tracks,
                total_pushed: AtomicUsize::new(0),
            })
        }
        fn drain_frames(&self, frames: usize) -> Vec<f32> {
            let mut q = self.pushed.lock().unwrap();
            let take = (frames * 2).min(q.len());
            let out: Vec<f32> = q.drain(..take).collect();
            self.played.fetch_add((take / 2) as u64, Ordering::AcqRel);
            out
        }
        fn bump_device(&self) {
            self.dev_gen.fetch_add(1, Ordering::AcqRel);
        }
    }

    impl AudioSink for MockSink {
        fn push(&self, stereo: &[f32]) {
            self.total_pushed.fetch_add(stereo.len() / 2, Ordering::AcqRel);
            self.pushed.lock().unwrap().extend(stereo.iter().copied());
        }
        fn clear(&self) {
            self.pushed.lock().unwrap().clear();
            self.played.store(0, Ordering::Release);
        }
        fn buffered_frames(&self) -> usize {
            self.pushed.lock().unwrap().len() / 2
        }
        fn set_volume(&self, _v: f32) {}
        fn set_muted(&self, _m: bool) {}
        fn set_paused(&self, p: bool) {
            self.paused.store(p, Ordering::Release);
        }
        fn played_frames(&self) -> u64 {
            self.played.load(Ordering::Acquire)
        }
        fn tracks_played_frames(&self) -> bool {
            self.tracks
        }
        fn device_generation(&self) -> u64 {
            self.dev_gen.load(Ordering::Acquire)
        }
    }

    struct FakeBackend {
        frames: Vec<(f64, f64, u8)>, // (pts_s, dur_s, tag_r)
        keyframes: Vec<usize>,
        audio: Vec<(f64, f64, f32)>, // (pts_s, dur_s, marker_val)
        v_idx: usize,
        a_idx: usize,
        fail_after: Option<usize>,
        eof_after_seek: bool,
        seeks: usize,
        duration_s: f64,
        dropped_flag: Option<Arc<AtomicBool>>,
    }

    impl Drop for FakeBackend {
        fn drop(&mut self) {
            if let Some(f) = &self.dropped_flag {
                f.store(true, Ordering::Release);
            }
        }
    }

    impl MediaBackend for FakeBackend {
        fn info(&self) -> StreamInfo {
            StreamInfo {
                width: 4,
                height: 4,
                fps: 30.0,
                duration_s: self.duration_s,
                has_audio: !self.audio.is_empty(),
                notice: None,
            }
        }
        fn read_video(&mut self) -> anyhow::Result<Option<RawVideoFrame>> {
            if self.eof_after_seek && self.seeks > 0 {
                return Ok(None);
            }
            if let Some(limit) = self.fail_after {
                if self.v_idx >= limit {
                    anyhow::bail!("simulated decode error at frame {}", self.v_idx);
                }
            }
            let Some(&(pts_s, dur_s, tag)) = self.frames.get(self.v_idx) else {
                return Ok(None);
            };
            self.v_idx += 1;
            let mut rgba = vec![0u8; 4 * 4 * 4];
            for px in rgba.chunks_exact_mut(4) {
                px[0] = tag;
                px[1] = 10;
                px[2] = 20;
                px[3] = 255;
            }
            Ok(Some(RawVideoFrame { pts_s, duration_s: dur_s, width: 4, height: 4, rgba }))
        }
        fn read_audio(&mut self) -> anyhow::Result<Option<RawAudioPacket>> {
            let Some(&(pts_s, dur_s, val)) = self.audio.get(self.a_idx) else {
                return Ok(None);
            };
            self.a_idx += 1;
            let n_frames = (dur_s * 48_000.0).round().max(1.0) as usize;
            Ok(Some(RawAudioPacket { pts_s, duration_s: dur_s, samples: vec![val; n_frames * 2] }))
        }
        fn seek(&mut self, seconds: f64) -> anyhow::Result<()> {
            self.seeks += 1;
            // Land at the latest keyframe <= seconds (simulating real long-GOP demuxer).
            let kf = self
                .keyframes
                .iter()
                .copied()
                .filter(|&i| self.frames.get(i).is_some_and(|f| f.0 <= seconds + 1e-6))
                .last()
                .unwrap_or(0);
            self.v_idx = kf;
            self.a_idx = self.audio.iter().position(|a| a.0 + a.1 >= seconds).unwrap_or(self.audio.len());
            Ok(())
        }
    }

    /// Batch 1235, the speed of a background's video: half as fast shows half as much of it in the same time, twice twice, and a
    /// change while it plays goes on from the frame shown.
    #[test]
    fn a_silent_video_plays_at_the_speed_asked_from_where_it_is() {
        let mut player = PlayerCore::spawn(true, None, Arc::new(|| {}), |_| Ok(Box::new(FakeBackend {
            frames: (0..1200).map(|i| (i as f64 / 60.0, 1.0 / 60.0, 1)).collect(),
            keyframes: vec![0],
            audio: Vec::new(),
            v_idx: 0, a_idx: 0, fail_after: None, eof_after_seek: false,
            seeks: 0, duration_s: 20.0, dropped_flag: None,
        }))).unwrap();
        // It is measured once it plays: how long a player takes to begin is not what this test asks.
        let opened = Instant::now();
        while player.state().position_s <= 0.0 {
            assert!(opened.elapsed() < Duration::from_secs(20), "it never began: {:?}", player.state());
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut last = player.state().position_s;
        for rate in [0.5, 2.0] {
            player.set_rate(rate);
            std::thread::sleep(Duration::from_millis(60));
            let (from, at) = (player.state().position_s, Instant::now());
            assert!(from >= last && from - last < 0.4, "no jump at {rate}: {last} then {from}");
            std::thread::sleep(Duration::from_millis(600));
            last = player.state().position_s;
            let measured = (last - from) / at.elapsed().as_secs_f64();
            assert!((measured / rate - 1.0).abs() < 0.2, "{measured} of the video a second at {rate}");
        }
        assert!(player.close_with_timeout(Duration::from_secs(20)));
    }

    #[test]
    fn after_starvation_playback_jumps_to_the_clock_instead_of_showing_expired_frames() {
        let audio = MockSink::new(true);
        let sink = audio.clone();
        let calls = AtomicUsize::new(0);
        let on_frame = Arc::new(move || {
            // The sound device kept running while the decoder could not run.
            if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                sink.played.store(21 * 48_000, Ordering::Release);
            }
        });
        let mut player = PlayerCore::spawn(true, Some(audio), on_frame, |_| Ok(Box::new(FakeBackend {
            frames: (0..1500).map(|i| (i as f64 / 60.0, 1.0 / 60.0, 1)).collect(),
            keyframes: (0..1500).step_by(60).collect(),
            audio: (0..1250).map(|i| (i as f64 / 50.0, 0.02, 0.1)).collect(),
            v_idx: 0, a_idx: 0, fail_after: None, eof_after_seek: false,
            seeks: 0, duration_s: 25.0, dropped_flag: None,
        }))).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while player.state().position_s < 20.99 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        let state = player.state();
        assert!(player.close_with_timeout(Duration::from_secs(20)));
        assert!(state.position_s >= 20.99 && state.frame_serial < 10, "overdue frames streamed to the viewer: {state:?}");
    }

    #[test]
    fn audio_that_drains_during_refill_cannot_starve_the_next_picture() {
        // The output thread drains each packet before we can read another.
        // Never consume the entire soundtrack before showing picture two.
        struct Drain(AtomicU64);
        impl AudioSink for Drain {
            fn push(&self, pcm: &[f32]) { self.0.fetch_add((pcm.len() / 2) as u64, Ordering::Relaxed); }
            fn clear(&self) { self.0.store(0, Ordering::Relaxed); }
            fn buffered_frames(&self) -> usize { 0 }
            fn played_frames(&self) -> u64 { self.0.load(Ordering::Relaxed) }
            fn tracks_played_frames(&self) -> bool { true }
            fn set_volume(&self, _: f32) {}
            fn set_muted(&self, _: bool) {}
            fn set_paused(&self, _: bool) {}
        }
        let audio = Arc::new(Drain(AtomicU64::new(0)));
        let (sent, received) = std::sync::mpsc::channel();
        let on_frame = {
            let audio = audio.clone();
            Arc::new(move || { let _ = sent.send(audio.played_frames()); })
        };
        let mut player = PlayerCore::spawn(true, Some(audio), on_frame, |_| Ok(Box::new(FakeBackend {
            frames: vec![(0.0, 0.016, 1), (0.016, 0.016, 2)],
            keyframes: vec![0],
            audio: (0..500).map(|i| (i as f64 * 0.02, 0.02, 0.1)).collect(),
            v_idx: 0,
            a_idx: 0,
            fail_after: None,
            eof_after_seek: false,
            seeks: 0,
            duration_s: 10.0,
            dropped_flag: None,
        }))).unwrap();
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), 0);
        let played = received.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(player.close_with_timeout(Duration::from_secs(20)));
        assert!(played <= 48_000 / 2, "sound got {played} samples ahead of the second picture");
    }

    #[test]
    fn a_frame_due_when_decode_finishes_is_shown_without_waiting_a_second_interval() {
        // At 60 Hz the sound device drains 800 stereo frames during a slow
        // decode. Stop the worker at EOF so the test observes the displayed
        // frame before trailing audio drains, independent of scheduler speed.
        struct Clocked(FakeBackend, Arc<MockSink>, std::sync::mpsc::Sender<()>, std::sync::mpsc::Receiver<()>);
        impl MediaBackend for Clocked {
            fn info(&self) -> StreamInfo { self.0.info() }
            fn seek(&mut self, pos: f64) -> anyhow::Result<()> { self.0.seek(pos) }
            fn read_audio(&mut self) -> anyhow::Result<Option<RawAudioPacket>> { self.0.read_audio() }
            fn read_video(&mut self) -> anyhow::Result<Option<RawVideoFrame>> {
                let frame = self.0.read_video()?;
                if frame.is_none() {
                    let _ = self.2.send(());
                    let _ = self.3.recv_timeout(Duration::from_secs(5));
                } else if self.0.v_idx > 1 {
                    self.1.drain_frames(800);
                }
                Ok(frame)
            }
        }
        let (finished, until_finished) = std::sync::mpsc::channel();
        let (resume, wait) = std::sync::mpsc::channel();
        let sink = MockSink::new(true);
        let mut player = PlayerCore::spawn(true, Some(sink.clone()), Arc::new(|| {}), move |_| {
            let video = FakeBackend {
                frames: (0..60).map(|i| (i as f64 / 60.0, 1.0 / 60.0, i)).collect(),
                keyframes: vec![0],
                audio: vec![(0.0, 1.3, 0.1)],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: 1.3,
                dropped_flag: None,
            };
            Ok(Box::new(Clocked(video, sink, finished, wait)))
        }).unwrap();
        until_finished.recv_timeout(Duration::from_secs(5)).unwrap();
        let turns = player.loop_iters();
        let latest = player.take_latest_frame(0).unwrap();
        resume.send(()).unwrap();
        assert_eq!(latest.rgba[0], 59, "a slow consumer gets the latest frame");
        assert_eq!(turns, 60, "no extra wait for a frame already due on the audio clock");
        assert!(player.close_with_timeout(Duration::from_secs(20)));
    }

    #[test]
    fn blocked_open_never_stalls_caller_and_cancelled_open_leaks_nothing() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let gate_w = gate.clone();
        let backend_dropped = Arc::new(AtomicBool::new(false));
        let dropped_w = backend_dropped.clone();
        let sink = MockSink::new(true);
        let callbacks = Arc::new(AtomicUsize::new(0));
        let cb_w = callbacks.clone();

        let t0 = Instant::now();
        let mut player = PlayerCore::spawn(
            true,
            Some(sink.clone()),
            Arc::new(move || { cb_w.fetch_add(1, Ordering::AcqRel); }),
            move |_cancel| {
                let mut open = gate_w.0.lock().unwrap();
                while !*open {
                    open = gate_w.1.wait(open).unwrap();
                }
                Ok(Box::new(FakeBackend {
                    frames: vec![(0.0, 0.033, 99)],
                    keyframes: vec![0],
                    audio: vec![(0.0, 0.05, 0.5)],
                    v_idx: 0,
                    a_idx: 0,
                    fail_after: None,
                    eof_after_seek: false,
                    seeks: 0,
                    duration_s: 0.033,
                    dropped_flag: Some(dropped_w),
                }))
            },
        )
        .unwrap();
        // The reader stays blocked until this test lets it go on, so waiting for it would never end.
        assert!(t0.elapsed() < Duration::from_secs(10), "open must return immediately without blocking");
        assert!(player.state().loading);

        // Close/switch item while reader is still blocked -> must return within bounded timeout!
        let c0 = Instant::now();
        let finished = player.close_with_timeout(Duration::from_millis(50));
        assert!(!finished, "reader is still blocked");
        assert!(c0.elapsed() < Duration::from_secs(10), "close must not hang on blocked reader");

        // Now unblock the obsolete open and verify zero frames, zero audio, zero callbacks, and handle released.
        {
            let mut open = gate.0.lock().unwrap();
            *open = true;
            gate.1.notify_all();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while !backend_dropped.load(Ordering::Acquire) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(backend_dropped.load(Ordering::Acquire), "obsolete backend handle must be dropped immediately");
        assert_eq!(sink.total_pushed.load(Ordering::Acquire), 0, "obsolete open must push zero audio");
        assert_eq!(callbacks.load(Ordering::Acquire), 0, "obsolete open must emit zero callbacks");
        assert!(player.current_frame().is_none(), "obsolete open must publish zero frames");
    }

    /// Let go while its reader stands still: back at once, and who waits for the file learns when it is free.
    #[test]
    fn a_player_let_go_is_not_waited_for() {
        let gate = Arc::new((Mutex::new(false), Condvar::new()));
        let held = gate.clone();
        let player = PlayerCore::spawn(false, None, Arc::new(|| {}), move |_| {
            let open = held.0.lock().unwrap();
            drop(held.1.wait_while(open, |open| !*open).unwrap());
            anyhow::bail!("nothing to play")
        })
        .unwrap();
        // The reader stays so until this test lets it go on: a wait for it would never end.
        let freed = player.let_go();
        assert!(!freed.wait(Duration::from_millis(50)), "its reader still has the file");
        *gate.0.lock().unwrap() = true;
        gate.1.notify_all();
        assert!(freed.wait(Duration::from_secs(20)), "the file is free");
    }

    #[test]
    fn zero_frame_and_mid_stream_decode_errors_and_loop_eof_fail_terminally() {
        // 1. Header-readable clip with 0 decodable frames -> terminal error, not infinite Loading.
        let p0 = PlayerCore::spawn(false, None, Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![],
                keyframes: vec![],
                audio: vec![],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: 2.0,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let st0 = p0.wait_ready(Duration::from_secs(20));
        assert!(!st0.loading);
        assert!(st0.error.is_some(), "zero-frame clip must report a terminal error");

        // 2. Fixture failing after the first frame -> surfaces error in PlayerState.
        let p1 = PlayerCore::spawn(false, None, Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![(0.0, 0.033, 1), (0.033, 0.033, 2)],
                keyframes: vec![0],
                audio: vec![],
                v_idx: 0,
                a_idx: 0,
                fail_after: Some(1),
                eof_after_seek: false,
                seeks: 0,
                duration_s: 1.0,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let st1 = p1.wait_ready(Duration::from_secs(20));
        assert!(st1.error.is_none());
        p1.play();
        let deadline = Instant::now() + Duration::from_secs(20);
        while p1.state().error.is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(p1.state().error.as_deref().unwrap_or("").contains("simulated decode error"));

        // 3. Reader returning EOF immediately after every loop seek -> terminates instead of spinning forever, exits promptly.
        let mut p2 = PlayerCore::spawn(false, None, Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![(0.0, 0.01, 7)],
                keyframes: vec![0],
                audio: vec![],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: true,
                seeks: 0,
                duration_s: 0.01,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let _ = p2.wait_ready(Duration::from_secs(20));
        p2.set_loop(true);
        p2.play();
        let deadline = Instant::now() + Duration::from_secs(20);
        while p2.state().error.is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(p2.state().error.is_some(), "repeated EOF after loop rewind must become a terminal error");
        assert!(p2.close_with_timeout(Duration::from_secs(20)), "worker must exit");
    }

    #[test]
    fn long_gop_vfr_seek_and_bidirectional_step_visit_every_frame_in_order() {
        // 150 frames in ONE GOP (only frame 0 is a keyframe), with a 1.5 s VFR gap between frame 10 and 11!
        let mut frames = Vec::new();
        let mut t = 0.0;
        for i in 0..150u8 {
            let dur = if i == 10 { 1.5 } else if i >= 100 { 0.008 } else { 0.025 };
            frames.push((t, dur, i.wrapping_add(1)));
            t += dur;
        }
        let total = t;
        let expected_tags: Vec<u8> = frames.iter().map(|f| f.2).collect();
        let expected_pts: Vec<f64> = frames.iter().map(|f| f.0).collect();

        let player = PlayerCore::spawn(false, None, Arc::new(|| {}), move |_| {
            Ok(Box::new(FakeBackend {
                frames,
                keyframes: vec![0],
                audio: vec![],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: total,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let _ = player.wait_ready(Duration::from_secs(20));

        // Seek past 130 frames inside a single GOP (previous 90-frame cap would fail here!).
        let target_idx = 135;
        player.seek(expected_pts[target_idx]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while player.current_frame().map(|f| f.rgba[0]) != Some(expected_tags[target_idx]) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.current_frame().unwrap().rgba[0], expected_tags[target_idx], "seek must reach frame 135 in single GOP");

        // Step backward across the 1.5 s VFR gap from frame 11 -> frame 10 (previous 0.5 s lookback would fail!).
        player.seek(expected_pts[11]);
        let deadline = Instant::now() + Duration::from_secs(20);
        while player.current_frame().map(|f| f.rgba[0]) != Some(expected_tags[11]) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        player.step_frame(-1);
        let deadline = Instant::now() + Duration::from_secs(20);
        while player.current_frame().map(|f| f.rgba[0]) != Some(expected_tags[10]) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.current_frame().unwrap().rgba[0], expected_tags[10], "back-step across 1.5s VFR gap must hit frame 10");

        // Step forward immediately -> must return exact frame 11!
        player.step_frame(1);
        let deadline = Instant::now() + Duration::from_secs(20);
        while player.current_frame().map(|f| f.rgba[0]) != Some(expected_tags[11]) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(player.current_frame().unwrap().rgba[0], expected_tags[11], "reverse then forward must return exact original frame");

        // Step forward through frames 0..15 from start: visits every single frame once in exact order.
        player.seek(0.0);
        let deadline = Instant::now() + Duration::from_secs(20);
        while player.current_frame().map(|f| f.rgba[0]) != Some(expected_tags[0]) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut seen = vec![player.current_frame().unwrap().rgba[0]];
        let mut last_serial = player.current_frame().unwrap().serial;
        for _ in 1..15 {
            player.step_frame(1);
            let dl = Instant::now() + Duration::from_secs(20);
            while player.current_frame().unwrap().serial == last_serial && Instant::now() < dl {
                std::thread::sleep(Duration::from_millis(2));
            }
            let f = player.current_frame().unwrap();
            last_serial = f.serial;
            seen.push(f.rgba[0]);
        }
        assert_eq!(seen, expected_tags[..15]);
    }

    /// REC-10: play, pause, step one frame forward, play. Stepping reads only pictures, so the sound resumed from
    /// where the reader was left (up to 200 ms further on) or, at its end, not at all. It now resumes at the frame shown.
    #[test]
    fn sound_resumes_at_the_stepped_frame() {
        // Pictures every 0.1 s; sound packets of 0.05 s, packet k carrying the value (k + 1) / 100.
        let run = |packets: usize| {
            let sink = MockSink::new(false);
            let audio: Vec<(f64, f64, f32)> = (0..packets).map(|k| (k as f64 * 0.05, 0.05, (k + 1) as f32 / 100.0)).collect();
            let player = PlayerCore::spawn(false, Some(sink.clone()), Arc::new(|| {}), move |_| {
                Ok(Box::new(FakeBackend {
                    frames: (0..20u8).map(|i| (i as f64 * 0.1, 0.1, i + 1)).collect(),
                    keyframes: vec![0],
                    audio,
                    v_idx: 0,
                    a_idx: 0,
                    fail_after: None,
                    eof_after_seek: false,
                    seeks: 0,
                    duration_s: 2.0,
                    dropped_flag: None,
                }))
            })
            .unwrap();
            let _ = player.wait_ready(Duration::from_secs(20));
            player.play();
            std::thread::sleep(Duration::from_millis(20));
            player.pause();
            player.step_frame(1);
            std::thread::sleep(Duration::from_millis(80));
            // The frame the step shows (0.1 s unless the machine was slow enough for play to pass a frame first).
            let shown = player.take_latest_frame(0).expect("a frame").pts_s;
            assert!(shown > 0.05, "the step showed {shown}");
            player.play();
            let dl = Instant::now() + Duration::from_secs(20);
            while sink.buffered_frames() == 0 {
                assert!(Instant::now() < dl, "no sound after resuming ({packets} packets)");
                std::thread::sleep(Duration::from_millis(2));
            }
            let first = sink.drain_frames(1)[0];
            player.pause();
            // The packet holding the frame shown.
            (first, ((shown / 0.05 + 1e-6).floor() + 1.0) as f32 / 100.0)
        };
        // The reader had read ahead 200 ms: the sound must start at the frame shown (0.03 for 0.1 s).
        let (got, want) = run(40);
        assert_eq!(got, want, "sound after the step starts at the frame shown");
        // All the sound was already read (three packets, to 0.15 s): it must still play from the frame shown.
        let (got, want) = run(3);
        assert_eq!(got, want, "sound near its end after the step");
    }

    #[test]
    fn paused_decoder_has_zero_idle_wakes_and_trailing_audio_and_device_reconnect_resync() {
        // 1. Paused decoder blocks on commands with 0 idle wakes over 180 ms.
        let p_idle = PlayerCore::spawn(false, None, Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![(0.0, 0.25, 1), (0.25, 0.25, 2)],
                keyframes: vec![0],
                audio: vec![],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: 0.5,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let _ = p_idle.wait_ready(Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
        let before = p_idle.loop_iters();
        std::thread::sleep(Duration::from_millis(180));
        let after = p_idle.loop_iters();
        assert_eq!(before, after, "paused decoder must not poll/wake periodically (before={before}, after={after})");

        // 2. Single-frame clip with 0.15 s display duration + 0.25 s trailing audio must not end immediately at frame 0.
        let sink = MockSink::new(true);
        let p_tail = PlayerCore::spawn(false, Some(sink.clone()), Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![(0.0, 0.15, 55)],
                keyframes: vec![0],
                audio: vec![(0.0, 0.10, 0.1), (0.10, 0.15, 0.9)],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: 0.15,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let _ = p_tail.wait_ready(Duration::from_secs(20));
        p_tail.play();
        std::thread::sleep(Duration::from_millis(40));
        assert!(!p_tail.state().ended, "clip with 0.15s frame + 0.25s trailing audio must not end immediately");
        assert!(sink.buffered_frames() > 0, "trailing audio must remain buffered and not be cleared at video EOF");
        // Drain all audio gradually and confirm clip ends only after audio drains and duration elapses.
        let dl = Instant::now() + Duration::from_secs(20);
        while !p_tail.state().ended && Instant::now() < dl {
            let _ = sink.drain_frames(2400);
            std::thread::sleep(Duration::from_millis(15));
        }
        assert!(p_tail.state().ended, "clip must end once trailing audio and last frame duration complete");

        // 3. Device change discards stale buffered audio and resumes from current position.
        let sink2 = MockSink::new(true);
        let p_dev = PlayerCore::spawn(false, Some(sink2.clone()), Arc::new(|| {}), |_| {
            Ok(Box::new(FakeBackend {
                frames: vec![(0.0, 0.5, 1), (0.5, 0.5, 2)],
                keyframes: vec![0],
                audio: vec![(0.0, 0.08, 0.11), (0.08, 0.08, 0.22), (0.16, 0.08, 0.33), (0.24, 0.08, 0.44), (0.32, 0.08, 0.55)],
                v_idx: 0,
                a_idx: 0,
                fail_after: None,
                eof_after_seek: false,
                seeks: 0,
                duration_s: 1.0,
                dropped_flag: None,
            }))
        })
        .unwrap();
        let _ = p_dev.wait_ready(Duration::from_secs(20));
        p_dev.play();
        std::thread::sleep(Duration::from_millis(30));
        assert!(sink2.buffered_frames() > 0);
        // Simulate audio output lost while wall clock advances ~180 ms, then reconnects.
        std::thread::sleep(Duration::from_millis(180));
        sink2.bump_device();
        std::thread::sleep(Duration::from_millis(40));
        let drained = sink2.drain_frames(480);
        assert!(
            drained.first().copied().unwrap_or(0.0) > 0.25,
            "after device reconnect, stale early audio (0.11) must be discarded; got first sample {:?}",
            drained.first()
        );
    }

    #[test]
    fn unrotated_video_keeps_the_crop_stride_orientation_and_opaque_alpha() {
        let layout = VisibleLayout { offset_x: 1, offset_y: 1, width: 2, height: 2, rotation_deg: 0 };
        let mut bgr = vec![0; 48];
        bgr[4..12].copy_from_slice(&[1, 2, 3, 0, 4, 5, 6, 23]);
        bgr[20..28].copy_from_slice(&[7, 8, 9, 0, 10, 11, 12, 0]);
        let (_, _, pixels) = extract_visible_rgba(&bgr, 3, 16, true, layout);
        assert_eq!(pixels, [9, 8, 7, 255, 12, 11, 10, 255, 3, 2, 1, 255, 6, 5, 4, 255]);
        let (_, _, short) = extract_visible_rgba(&bgr[..24], 3, 16, true, layout);
        assert_eq!(&short[..8], &[9, 8, 7, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn extract_visible_rgba_handles_aperture_and_90_180_270_rotation() {
        // 4x2 BGRA buffer with aperture offset (1,0) size 2x2: pixels (0,0)=R1, (1,0)=R2, (0,1)=R3, (1,1)=R4
        let mut buf = vec![0u8; 4 * 2 * 4];
        let set = |b: &mut [u8], x: usize, y: usize, r: u8| {
            let i = (y * 4 + x) * 4;
            b[i] = 0;     // B
            b[i + 1] = 0; // G
            b[i + 2] = r; // R
            b[i + 3] = 255;
        };
        set(&mut buf, 1, 0, 10);
        set(&mut buf, 2, 0, 20);
        set(&mut buf, 1, 1, 30);
        set(&mut buf, 2, 1, 40);

        let (w0, h0, r0) = extract_visible_rgba(&buf, 2, 16, false, VisibleLayout { offset_x: 1, offset_y: 0, width: 2, height: 2, rotation_deg: 0 });
        assert_eq!((w0, h0), (2, 2));
        assert_eq!([r0[0], r0[4], r0[8], r0[12]], [10, 20, 30, 40]);

        let (w90, h90, r90) = extract_visible_rgba(&buf, 2, 16, false, VisibleLayout { offset_x: 1, offset_y: 0, width: 2, height: 2, rotation_deg: 90 });
        assert_eq!((w90, h90), (2, 2));
        // 90° CW: top-left becomes old bottom-left (30), top-right becomes old top-left (10)
        assert_eq!([r90[0], r90[4], r90[8], r90[12]], [30, 10, 40, 20]);

        let (_, _, r180) = extract_visible_rgba(&buf, 2, 16, false, VisibleLayout { offset_x: 1, offset_y: 0, width: 2, height: 2, rotation_deg: 180 });
        assert_eq!([r180[0], r180[4], r180[8], r180[12]], [40, 30, 20, 10]);

        let (_, _, r270) = extract_visible_rgba(&buf, 2, 16, false, VisibleLayout { offset_x: 1, offset_y: 0, width: 2, height: 2, rotation_deg: 270 });
        assert_eq!([r270[0], r270[4], r270[8], r270[12]], [20, 40, 10, 30]);
    }
}
