//! Off-thread video playback for "Photos & captures" using Windows Media Foundation (`IMFSourceReader`).
//!
//! Decodes H.264/MP4 video frames to RGBA off the UI thread (with hardware decoding enabled when available) and
//! decodes audio to 48 kHz stereo f32 PCM fed into an [`AudioSink`] (wired to `orbiters_sound::PcmStream` in
//! `orbiters-desktop`). Uses only built-in Windows OS components via the `windows` crate — no GPL codecs.
//! On non-Windows platforms, compiles cleanly as a stub.

/// Output sink receiving decoded interleaved stereo 48 kHz f32 audio samples from [`VideoPlayer`].
pub trait AudioSink: Send + Sync {
    fn push(&self, stereo_48khz_f32: &[f32]);
    fn clear(&self);
    fn buffered_frames(&self) -> usize;
    fn set_volume(&self, volume: f32);
    fn set_muted(&self, muted: bool);
    fn set_paused(&self, paused: bool);
}

/// One decoded RGBA video frame ready for upload to the viewer texture.
#[derive(Clone)]
pub struct DecodedFrame {
    pub serial: u64,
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
    pub error: Option<String>,
    pub frame_serial: u64,
}

#[cfg(windows)]
mod imp {
    use super::{AudioSink, DecodedFrame, PlayerState};
    use crate::encoder::MfGuard;
    use anyhow::{anyhow, Context};
    use std::path::{Path, PathBuf};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::{Duration, Instant};
    use windows::core::{GUID, HSTRING};
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;

    const AUDIO_RATE: u32 = 48_000;
    const AUDIO_CHANNELS: u32 = 2;
    /// Keep roughly 200 ms of decoded audio buffered ahead of playback.
    const AUDIO_TARGET_FRAMES: usize = (AUDIO_RATE as usize) / 5;

    enum Cmd {
        Play,
        Pause,
        Toggle,
        Seek(f64),
        Step(i32),
        SetLoop(bool),
        SetVolume(f32),
        SetMuted(bool),
        Stop,
    }

    struct Shared {
        state: Mutex<PlayerState>,
        frame: Mutex<Option<DecodedFrame>>,
    }

    pub struct VideoPlayer {
        tx: mpsc::Sender<Cmd>,
        shared: Arc<Shared>,
        audio: Option<Arc<dyn AudioSink>>,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    impl VideoPlayer {
        pub fn open(
            path: PathBuf,
            autoplay: bool,
            audio: Option<Arc<dyn AudioSink>>,
            on_frame: Arc<dyn Fn() + Send + Sync>,
        ) -> anyhow::Result<Self> {
            let (tx, rx) = mpsc::channel();
            let (ready_tx, ready_rx) = mpsc::sync_channel::<anyhow::Result<()>>(1);
            let shared = Arc::new(Shared {
                state: Mutex::new(PlayerState { playing: autoplay, ..Default::default() }),
                frame: Mutex::new(None),
            });
            let shared_w = shared.clone();
            let audio_w = audio.clone();
            let worker = std::thread::Builder::new()
                .name("video-player".into())
                .spawn(move || run_player(&path, autoplay, rx, ready_tx, shared_w, audio_w, on_frame))?;
            match ready_rx.recv_timeout(Duration::from_secs(5)) {
                Ok(Ok(())) => Ok(Self { tx, shared, audio, worker: Some(worker) }),
                Ok(Err(e)) => {
                    let _ = worker.join();
                    Err(e)
                }
                Err(_) => {
                    let _ = tx.send(Cmd::Stop);
                    let _ = worker.join();
                    Err(anyhow!("{}", orbiters_i18n::tr("Could not open video in time.")))
                }
            }
        }

        pub fn play(&self) {
            let _ = self.tx.send(Cmd::Play);
        }

        pub fn pause(&self) {
            let _ = self.tx.send(Cmd::Pause);
        }

        pub fn toggle_play(&self) {
            let _ = self.tx.send(Cmd::Toggle);
        }

        pub fn seek(&self, seconds: f64) {
            let _ = self.tx.send(Cmd::Seek(seconds));
        }

        pub fn step_frame(&self, delta: i32) {
            let _ = self.tx.send(Cmd::Step(delta));
        }

        pub fn set_loop(&self, looping: bool) {
            let _ = self.tx.send(Cmd::SetLoop(looping));
        }

        pub fn set_volume(&self, volume: f32) {
            if let Some(a) = &self.audio {
                a.set_volume(volume);
            }
            let _ = self.tx.send(Cmd::SetVolume(volume));
        }

        pub fn set_muted(&self, muted: bool) {
            if let Some(a) = &self.audio {
                a.set_muted(muted);
            }
            let _ = self.tx.send(Cmd::SetMuted(muted));
        }

        pub fn state(&self) -> PlayerState {
            self.shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }

        pub fn take_latest_frame(&self, last_serial: u64) -> Option<DecodedFrame> {
            let guard = self.shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.as_ref().filter(|f| f.serial > last_serial).cloned()
        }

        pub fn current_frame(&self) -> Option<DecodedFrame> {
            self.shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
        }
    }

    impl Drop for VideoPlayer {
        fn drop(&mut self) {
            let _ = self.tx.send(Cmd::Stop);
            if let Some(a) = &self.audio {
                a.set_paused(true);
                a.clear();
            }
            if let Some(w) = self.worker.take() {
                let _ = w.join();
            }
        }
    }

    fn unpack_u64(v: u64) -> (u32, u32) {
        ((v >> 32) as u32, (v & 0xFFFF_FFFF) as u32)
    }

    struct OpenReader {
        reader: IMFSourceReader,
        v_stream: u32,
        a_stream: u32,
        /// Visible display dimensions (from native media type / display aperture, excluding H.264 16px macroblock padding).
        width: u32,
        height: u32,
        /// Coded decoded buffer height (used for bottom-up row indexing when `bottom_up` is true).
        coded_height: u32,
        fps: f64,
        duration_s: f64,
        has_audio: bool,
        bottom_up: bool,
        row_stride: usize,
    }

    fn open_reader(path: &Path) -> anyhow::Result<OpenReader> {
        unsafe {
            let url = HSTRING::from(path.as_os_str());
            let try_open = |hw: bool| -> anyhow::Result<IMFSourceReader> {
                let mut attrs = None;
                MFCreateAttributes(&mut attrs, 3)?;
                let attrs = attrs.ok_or_else(|| anyhow!("MFCreateAttributes returned None"))?; // i18n: not shown
                attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
                if hw {
                    let _ = attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1);
                }
                MFCreateSourceReaderFromURL(&url, Some(&attrs)).with_context(|| format!("open {}", path.display())) // i18n: not shown
            };
            let reader = try_open(true).or_else(|_| try_open(false))?;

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

            let dec_v = MFCreateMediaType()?;
            dec_v.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            dec_v.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(v_stream, None, &dec_v).context("configure RGB32 decoder")?; // i18n: not shown

            let cur_v = reader.GetCurrentMediaType(v_stream)?;
            let (coded_w, coded_h) = unpack_u64(cur_v.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let width = if native_w > 0 && native_w <= coded_w { native_w } else { coded_w };
            let height = if native_h > 0 && native_h <= coded_h { native_h } else { coded_h };
            let default_stride = cur_v.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((coded_w * 4) as i32);

            let has_audio = if reader.GetNativeMediaType(a_stream, 0).is_ok() {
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

            Ok(OpenReader {
                reader,
                v_stream,
                a_stream,
                width,
                height,
                coded_height: coded_h.max(height),
                fps,
                duration_s: (duration_100ns as f64 / 10_000_000.0).max(0.0),
                has_audio,
                bottom_up: default_stride < 0,
                row_stride: default_stride.unsigned_abs() as usize,
            })
        }
    }

    struct RawVideoFrame {
        pts_s: f64,
        rgba: Vec<u8>,
    }

    fn read_next_video(r: &mut OpenReader) -> anyhow::Result<Option<RawVideoFrame>> {
        unsafe {
            loop {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                r.reader.ReadSample(r.v_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
                if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                    if let Ok(cur) = r.reader.GetCurrentMediaType(r.v_stream) {
                        if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                            let (cw, ch) = unpack_u64(sz);
                            if cw > 0 && ch > 0 {
                                r.coded_height = ch;
                                if r.width == 0 || r.width > cw {
                                    r.width = cw;
                                }
                                if r.height == 0 || r.height > ch {
                                    r.height = ch;
                                }
                            }
                        }
                        let st = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or((r.width * 4) as i32);
                        r.bottom_up = st < 0;
                        r.row_stride = st.unsigned_abs() as usize;
                    }
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    return Ok(None);
                }
                let Some(sample) = sample else { continue };
                let buffer = sample.ConvertToContiguousBuffer()?;
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                buffer.Lock(&mut ptr, None, Some(&mut cur_len))?;
                let slice = std::slice::from_raw_parts(ptr as *const u8, cur_len as usize);
                let (w, h, ch) = (r.width as usize, r.height as usize, r.coded_height.max(r.height) as usize);
                let mut rgba = vec![0u8; w * h * 4];
                for y in 0..h {
                    let src_row = if r.bottom_up { ch - 1 - y } else { y };
                    let row_start = src_row * r.row_stride;
                    let dst_row = y * w * 4;
                    if row_start + w * 4 <= slice.len() {
                        let s = &slice[row_start..row_start + w * 4];
                        let d = &mut rgba[dst_row..dst_row + w * 4];
                        for (sp, dp) in s.chunks_exact(4).zip(d.chunks_exact_mut(4)) {
                            dp[0] = sp[2];
                            dp[1] = sp[1];
                            dp[2] = sp[0];
                            dp[3] = 255;
                        }
                    }
                }
                buffer.Unlock()?;
                let pts_s = (ts as f64 / 10_000_000.0).max(0.0);
                return Ok(Some(RawVideoFrame { pts_s, rgba }));
            }
        }
    }

    fn pump_audio(r: &OpenReader, audio: &dyn AudioSink, audio_eof: &mut bool, min_pts_s: f64) {
        if !r.has_audio || *audio_eof {
            return;
        }
        unsafe {
            while audio.buffered_frames() < AUDIO_TARGET_FRAMES {
                let mut flags = 0u32;
                let mut ts = 0i64;
                let mut sample = None;
                if r.reader.ReadSample(r.a_stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                    *audio_eof = true;
                    return;
                }
                if (flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                    *audio_eof = true;
                    return;
                }
                let Some(sample) = sample else { continue };
                let pts_s = ts as f64 / 10_000_000.0;
                let dur_s = sample.GetSampleDuration().unwrap_or(0) as f64 / 10_000_000.0;
                if pts_s + dur_s < min_pts_s - 0.04 {
                    continue;
                }
                let Ok(buffer) = sample.ConvertToContiguousBuffer() else { continue };
                let mut ptr = std::ptr::null_mut();
                let mut cur_len = 0u32;
                if buffer.Lock(&mut ptr, None, Some(&mut cur_len)).is_ok() {
                    let count = (cur_len as usize) / 4;
                    if count >= 2 {
                        let floats = std::slice::from_raw_parts(ptr as *const f32, count & !1);
                        audio.push(floats);
                    }
                    let _ = buffer.Unlock();
                }
            }
        }
    }

    fn seek_reader(r: &OpenReader, seconds: f64) -> anyhow::Result<()> {
        let clamped = seconds.clamp(0.0, r.duration_s.max(0.0));
        let pos_100ns = (clamped * 10_000_000.0).round() as i64;
        let var = PROPVARIANT::from(pos_100ns);
        unsafe {
            r.reader.SetCurrentPosition(&GUID::zeroed(), &var).context("SetCurrentPosition")?; // i18n: not shown
        }
        Ok(())
    }

    fn run_player(
        path: &Path,
        autoplay: bool,
        rx: mpsc::Receiver<Cmd>,
        ready: mpsc::SyncSender<anyhow::Result<()>>,
        shared: Arc<Shared>,
        audio: Option<Arc<dyn AudioSink>>,
        on_frame: Arc<dyn Fn() + Send + Sync>,
    ) {
        let _mf = match MfGuard::init() {
            Ok(g) => g,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };
        let mut r = match open_reader(path) {
            Ok(r) => r,
            Err(e) => {
                let _ = ready.send(Err(e));
                return;
            }
        };

        let mut serial = 0u64;
        let mut publish = |frame: RawVideoFrame, playing: bool, looping: bool, ended: bool, width: u32, height: u32, duration_s: f64| {
            serial += 1;
            let pts_s = frame.pts_s;
            {
                let mut f = shared.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                *f = Some(DecodedFrame { serial, pts_s, width, height, rgba: frame.rgba });
            }
            {
                let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                s.width = width;
                s.height = height;
                s.duration_s = duration_s.max(pts_s);
                s.position_s = pts_s;
                s.playing = playing;
                s.looping = looping;
                s.ended = ended;
                s.frame_serial = serial;
            }
            on_frame();
        };

        {
            let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            s.width = r.width;
            s.height = r.height;
            s.duration_s = r.duration_s;
            s.fps = r.fps;
            s.has_audio = r.has_audio;
            s.playing = autoplay;
        }

        // Decode frame 0 immediately so the viewer displays a crisp picture right away.
        let mut current_pos_s = 0.0f64;
        if let Ok(Some(first)) = read_next_video(&mut r) {
            current_pos_s = first.pts_s;
            let (w, h, dur) = (r.width, r.height, r.duration_s);
            publish(first, autoplay, false, false, w, h, dur);
        }

        let _ = ready.send(Ok(()));

        let mut playing = autoplay;
        let mut looping = false;
        let mut ended = false;
        let mut audio_eof = !r.has_audio;
        let mut pending: Option<RawVideoFrame> = None;
        let mut clock_base = Instant::now();
        let mut clock_pts_s = current_pos_s;

        if let Some(a) = &audio {
            a.set_paused(!playing);
        }

        let sync_state = |playing: bool, looping: bool, ended: bool, pos_s: f64, err: Option<String>| {
            let mut s = shared.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            s.playing = playing;
            s.looping = looping;
            s.ended = ended;
            s.position_s = pos_s;
            if let Some(e) = err {
                s.error = Some(e);
            }
            on_frame();
        };

        loop {
            // Drain any queued commands first.
            let wait = if playing {
                let elapsed_s = clock_pts_s + clock_base.elapsed().as_secs_f64();
                if let Some(a) = &audio {
                    pump_audio(&r, a.as_ref(), &mut audio_eof, elapsed_s);
                }
                if pending.is_none() {
                    match read_next_video(&mut r) {
                        Ok(Some(f)) => pending = Some(f),
                        Ok(None) => {
                            if looping {
                                if seek_reader(&r, 0.0).is_ok() {
                                    if let Some(a) = &audio {
                                        a.clear();
                                    }
                                    audio_eof = !r.has_audio;
                                    clock_base = Instant::now();
                                    clock_pts_s = 0.0;
                                    current_pos_s = 0.0;
                                    ended = false;
                                    continue;
                                }
                            }
                            playing = false;
                            ended = true;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                                a.clear();
                            }
                            sync_state(false, looping, true, r.duration_s.max(current_pos_s), None);
                        }
                        Err(e) => {
                            playing = false;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                            }
                            sync_state(false, looping, false, current_pos_s, Some(format!("{e:#}")));
                        }
                    }
                }
                if let Some(ref f) = pending {
                    let now_pts = clock_pts_s + clock_base.elapsed().as_secs_f64();
                    if f.pts_s <= now_pts + 0.004 {
                        let frame = pending.take().unwrap();
                        current_pos_s = frame.pts_s;
                        let (w, h, dur) = (r.width, r.height, r.duration_s);
                        publish(frame, true, looping, false, w, h, dur);
                        Duration::from_millis(0)
                    } else {
                        let rem = (f.pts_s - now_pts).clamp(0.001, 0.020);
                        Duration::from_secs_f64(rem)
                    }
                } else {
                    Duration::from_millis(16)
                }
            } else {
                Duration::from_millis(50)
            };

            let cmd = if wait.is_zero() {
                match rx.try_recv() {
                    Ok(c) => Some(c),
                    Err(mpsc::TryRecvError::Empty) => None,
                    Err(mpsc::TryRecvError::Disconnected) => return,
                }
            } else {
                match rx.recv_timeout(wait) {
                    Ok(c) => Some(c),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            };

            let mut cmds = Vec::new();
            if let Some(c) = cmd {
                cmds.push(c);
            }
            while let Ok(c) = rx.try_recv() {
                cmds.push(c);
            }

            // Coalesce consecutive Seek commands so fast scrubbing never backs up the decoder!
            let mut filtered = Vec::with_capacity(cmds.len());
            for c in cmds {
                if matches!(c, Cmd::Seek(_)) && matches!(filtered.last(), Some(Cmd::Seek(_))) {
                    *filtered.last_mut().unwrap() = c;
                } else {
                    filtered.push(c);
                }
            }

            for c in filtered {
                match c {
                    Cmd::Stop => return,
                    Cmd::Play => {
                        if ended {
                            let _ = seek_reader(&r, 0.0);
                            pending = None;
                            current_pos_s = 0.0;
                            ended = false;
                            audio_eof = !r.has_audio;
                            if let Some(a) = &audio {
                                a.clear();
                            }
                        }
                        playing = true;
                        clock_base = Instant::now();
                        clock_pts_s = current_pos_s;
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
                        if playing {
                            playing = false;
                            if let Some(a) = &audio {
                                a.set_paused(true);
                            }
                            sync_state(false, looping, ended, current_pos_s, None);
                        } else {
                            if ended {
                                let _ = seek_reader(&r, 0.0);
                                pending = None;
                                current_pos_s = 0.0;
                                ended = false;
                                audio_eof = !r.has_audio;
                                if let Some(a) = &audio {
                                    a.clear();
                                }
                            }
                            playing = true;
                            clock_base = Instant::now();
                            clock_pts_s = current_pos_s;
                            if let Some(a) = &audio {
                                a.set_paused(false);
                            }
                            sync_state(true, looping, false, current_pos_s, None);
                        }
                    }
                    Cmd::Seek(target_s) => {
                        let target_s = target_s.clamp(0.0, r.duration_s.max(0.0));
                        pending = None;
                        ended = false;
                        audio_eof = !r.has_audio;
                        if let Some(a) = &audio {
                            a.clear();
                        }
                        if seek_reader(&r, target_s).is_ok() {
                            // Decode forward to the frame closest to target_s (bounded so seeking stays snappy).
                            let mut shown = None;
                            for _ in 0..90 {
                                match read_next_video(&mut r) {
                                    Ok(Some(f)) => {
                                        let reached = f.pts_s + 0.004 >= target_s;
                                        shown = Some(f);
                                        if reached {
                                            break;
                                        }
                                    }
                                    _ => break,
                                }
                            }
                            if let Some(frame) = shown {
                                current_pos_s = frame.pts_s;
                                let (w, h, dur) = (r.width, r.height, r.duration_s);
                                publish(frame, playing, looping, false, w, h, dur);
                            } else {
                                current_pos_s = target_s;
                                sync_state(playing, looping, false, current_pos_s, None);
                            }
                            clock_base = Instant::now();
                            clock_pts_s = current_pos_s;
                        }
                    }
                    Cmd::Step(delta) => {
                        playing = false;
                        if let Some(a) = &audio {
                            a.set_paused(true);
                            a.clear();
                        }
                        let step_s = 1.0 / r.fps.max(1.0);
                        if delta > 0 {
                            let next = pending.take().or_else(|| read_next_video(&mut r).ok().flatten());
                            if let Some(frame) = next {
                                current_pos_s = frame.pts_s;
                                let (w, h, dur) = (r.width, r.height, r.duration_s);
                                publish(frame, false, looping, false, w, h, dur);
                            }
                        } else if delta < 0 {
                            let target = (current_pos_s - step_s * (-delta) as f64).max(0.0);
                            pending = None;
                            audio_eof = !r.has_audio;
                            if seek_reader(&r, (target - 0.5).max(0.0)).is_ok() {
                                let mut best = None;
                                for _ in 0..120 {
                                    match read_next_video(&mut r) {
                                        Ok(Some(f)) => {
                                            if f.pts_s + 0.002 >= current_pos_s && best.is_some() {
                                                pending = Some(f);
                                                break;
                                            }
                                            best = Some(f);
                                            if target == 0.0 {
                                                break;
                                            }
                                        }
                                        _ => break,
                                    }
                                }
                                if let Some(frame) = best {
                                    current_pos_s = frame.pts_s;
                                    let (w, h, dur) = (r.width, r.height, r.duration_s);
                                    publish(frame, false, looping, false, w, h, dur);
                                }
                            }
                        }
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
                }
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::{AudioSink, DecodedFrame, PlayerState};
    use std::path::PathBuf;
    use std::sync::Arc;

    pub struct VideoPlayer;

    impl VideoPlayer {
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
        pub fn step_frame(&self, _delta: i32) {}
        pub fn set_loop(&self, _looping: bool) {}
        pub fn set_volume(&self, _volume: f32) {}
        pub fn set_muted(&self, _muted: bool) {}
        pub fn state(&self) -> PlayerState {
            PlayerState::default()
        }
        pub fn take_latest_frame(&self, _last_serial: u64) -> Option<DecodedFrame> {
            None
        }
        pub fn current_frame(&self) -> Option<DecodedFrame> {
            None
        }
    }
}

pub use imp::VideoPlayer;
