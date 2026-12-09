//! Live Windows capture loop: VRChat Stream Camera (Spout, zero-copy D3D11) with desktop fallback to Windows
//! Graphics Capture of VRChat's window, synchronized with WASAPI game audio (per-process loopback with system
//! loopback fallback) and optional microphone.

use crate::encoder::{create_video_device, enable_multithread, EncoderConfig, MfEncoder};
use crate::mixer::{AudioMixer, AudioPacket, SAMPLE_RATE};
use crate::{check_disk_space, RecordConfig, RecordResult, RecordSource, StopReason, MIN_LIVE_FREE_BYTES};
use anyhow::{anyhow, Context};
use orbiters_audio::{AudioSource, Options as AudioOptions};
use orbiters_core::video::{output_dimensions, target_bitrate_bps, CropRect};
use orbiters_i18n::tr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{w, Interface};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetClientRect, GetWindowRect, IsWindow};

/// How long without a Spout sender before assuming VRChat closed and finalizing the recording.
const SOURCE_LOST_TIMEOUT: Duration = Duration::from_secs(2);
/// How often to recheck free disk space during recording.
const DISK_CHECK_EVERY: Duration = Duration::from_secs(2);
/// Audio jitter lead margin (ms) before emitting a 20 ms mixed chunk so late audio packets still mix in.
const AUDIO_LEAD_NS: u64 = 40_000_000;

/// Picks VRChat's Stream Camera Spout sender if one is currently active.
pub fn find_vrchat_spout_sender(preferred: &str) -> Option<String> {
    let senders = orbiters_spout::list_senders();
    if senders.is_empty() {
        return None;
    }
    if !preferred.is_empty() && senders.iter().any(|s| s == preferred) {
        return Some(preferred.to_string());
    }
    if senders.iter().any(|s| s == "VRCSender1") {
        return Some("VRCSender1".to_string());
    }
    if let Some(s) = senders.iter().find(|s| s.starts_with("VRCSender")) {
        return Some(s.clone());
    }
    for s in &senders {
        if let Some(info) = orbiters_spout::sender_info(s) {
            if info.description.to_ascii_lowercase().contains("vrchat") {
                return Some(s.clone());
            }
        }
    }
    None
}

/// Windows Graphics Capture of VRChat's window (desktop fallback when Stream Camera is not open).
struct WgcSource {
    window: HWND,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    _session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    size: (i32, i32),
    last_frame: Option<(ID3D11Texture2D, u32, u32, [u32; 2])>,
}

impl WgcSource {
    fn open() -> anyhow::Result<Self> {
        let window = unsafe { FindWindowW(w!("UnityWndClass"), w!("VRChat")) }.map_err(|_| anyhow!("VRChat window not found"))?; // i18n: not shown
        let (device, context) = create_video_device()?;
        let dxgi: IDXGIDevice = device.cast().context("IDXGIDevice")?; // i18n: not shown
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }.and_then(|d| d.cast()).context("CreateDirect3D11DeviceFromDXGIDevice")?; // i18n: not shown
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().context("IGraphicsCaptureItemInterop")?; // i18n: not shown
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.context("CreateForWindow")?; // i18n: not shown
        let size = item.Size().context("GraphicsCaptureItem::Size")?; // i18n: not shown
        if size.Width < 2 || size.Height < 2 {
            anyhow::bail!("VRChat window is minimized or empty"); // i18n: not shown
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).context("CreateFreeThreaded")?; // i18n: not shown
        let session = pool.CreateCaptureSession(&item).context("CreateCaptureSession")?; // i18n: not shown
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().context("StartCapture")?; // i18n: not shown
        Ok(Self {
            window,
            device,
            context,
            winrt,
            pool,
            _session: session,
            _item: item,
            size: (size.Width, size.Height),
            last_frame: None,
        })
    }

    fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.window)) }.as_bool()
    }

    fn client_area(&self, tex_w: u32, tex_h: u32) -> (u32, u32, [u32; 2]) {
        let (mut outer, mut client, mut corner) = (RECT::default(), RECT::default(), POINT::default());
        let ok = unsafe {
            GetWindowRect(self.window, &mut outer).is_ok() && GetClientRect(self.window, &mut client).is_ok() && ClientToScreen(self.window, &mut corner).as_bool()
        };
        if !ok {
            return (0, 0, [tex_w, tex_h]);
        }
        let left = (corner.x - outer.left).max(0) as u32;
        let top = (corner.y - outer.top).max(0) as u32;
        let w = (client.right - client.left).max(2) as u32;
        let h = (client.bottom - client.top).max(2) as u32;
        (left.min(tex_w.saturating_sub(2)), top.min(tex_h.saturating_sub(2)), [w.min(tex_w.saturating_sub(left)).max(2), h.min(tex_h.saturating_sub(top)).max(2)])
    }

    /// Waits briefly for the first frame to arrive so we know exact client dimensions.
    fn wait_first(&mut self, timeout: Duration) -> anyhow::Result<[u32; 2]> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some((_, _, _, area)) = self.poll() {
                return Ok(area);
            }
            std::thread::sleep(Duration::from_millis(8));
        }
        anyhow::bail!("{}", tr("VRChat's window did not deliver a frame. Make sure it is not minimized."))
    }

    fn poll(&mut self) -> Option<(ID3D11Texture2D, u32, u32, [u32; 2])> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        if let Some(frame) = newest {
            if let Ok(content) = frame.ContentSize() {
                if (content.Width, content.Height) != self.size && content.Width >= 2 && content.Height >= 2 {
                    self.size = (content.Width, content.Height);
                    let _ = self.pool.Recreate(&self.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content);
                    return self.last_frame.clone();
                }
                if let Ok(surf) = frame.Surface() {
                    if let Ok(access) = surf.cast::<IDirect3DDxgiInterfaceAccess>() {
                        if let Ok(tex) = unsafe { access.GetInterface::<ID3D11Texture2D>() } {
                            let (left, top, area) = self.client_area(content.Width as u32, content.Height as u32);
                            self.last_frame = Some((tex, left, top, area));
                        }
                    }
                }
            }
        }
        self.last_frame.clone()
    }
}

enum VideoSource {
    Spout {
        receiver: orbiters_spout::Receiver,
        name: String,
        is_float16: bool,
        last_seen: Instant,
    },
    Window(WgcSource),
}

/// Spawns WASAPI audio capture thread(s) pushing packets into `(game_rx, mic_rx)`.
fn spawn_audio_threads(
    vrchat_pid: Option<u32>,
    record_mic: bool,
    mic_id: Option<String>,
    stop: Arc<AtomicBool>,
) -> (
    crossbeam_channel::Receiver<AudioPacket>,
    Option<crossbeam_channel::Receiver<AudioPacket>>,
    Vec<std::thread::JoinHandle<()>>,
    Arc<AtomicU64>,
) {
    let (game_tx, game_rx) = crossbeam_channel::bounded::<AudioPacket>(512);
    let tracks_active = Arc::new(AtomicU64::new(0));
    let mut handles = Vec::new();

    // Game audio: try VRChat process loopback first (Windows 11), fall back to default system output loopback.
    {
        let stop = stop.clone();
        let active = tracks_active.clone();
        if let Ok(h) = std::thread::Builder::new().name("video-audio-game".into()).spawn(move || { // i18n: not shown (thread name)
            let opts = AudioOptions {
                rate: Some(SAMPLE_RATE),
                buffer: Duration::from_millis(200),
                pro_audio: true,
                follow_default: false,
            };
            let run_one = |src: AudioSource, tx: &crossbeam_channel::Sender<AudioPacket>, active: &AtomicU64| {
                let mut marked = false;
                orbiters_audio::capture_packets(
                    &src,
                    &opts,
                    &stop,
                    |_name, _fmt| {
                        if !marked {
                            active.fetch_add(1, Ordering::Relaxed);
                            marked = true;
                        }
                        Ok(())
                    },
                    |p| {
                        let pkt = AudioPacket {
                            at_ns: p.at_ns,
                            samples: p.samples.map(|s| s.to_vec()).unwrap_or_default(),
                            channels: 2,
                            frames: p.frames,
                        };
                        let _ = tx.try_send(pkt);
                        Ok(())
                    },
                )
            };
            let used_process = vrchat_pid.is_some_and(|pid| run_one(AudioSource::Process(pid), &game_tx, &active).is_ok());
            if !used_process && !stop.load(Ordering::Relaxed) {
                let _ = run_one(AudioSource::SystemLoopback, &game_tx, &active);
            }
        }) {
            handles.push(h);
        }
    }

    // Optional microphone track (off by default).
    let mic_rx = if record_mic {
        let (mic_tx, mic_rx) = crossbeam_channel::bounded::<AudioPacket>(512);
        let stop = stop.clone();
        let active = tracks_active.clone();
        if let Ok(h) = std::thread::Builder::new().name("video-audio-mic".into()).spawn(move || { // i18n: not shown (thread name)
            let opts = AudioOptions {
                rate: Some(SAMPLE_RATE),
                buffer: Duration::from_millis(200),
                pro_audio: true,
                follow_default: mic_id.is_none(),
            };
            let mut marked = false;
            let _ = orbiters_audio::capture_packets(
                &AudioSource::Mic(mic_id),
                &opts,
                &stop,
                |_name, _fmt| {
                    if !marked {
                        active.fetch_add(1, Ordering::Relaxed);
                        marked = true;
                    }
                    Ok(())
                },
                |p| {
                    let pkt = AudioPacket {
                        at_ns: p.at_ns,
                        samples: p.samples.map(|s| s.to_vec()).unwrap_or_default(),
                        channels: 1,
                        frames: p.frames,
                    };
                    let _ = mic_tx.try_send(pkt);
                    Ok(())
                },
            );
        }) {
            handles.push(h);
            Some(mic_rx)
        } else {
            None
        }
    } else {
        None
    };

    (game_rx, mic_rx, handles, tracks_active)
}

/// Runs the live video recording session on a worker thread.
pub(crate) fn run_recording(
    config: RecordConfig,
    stop: Arc<AtomicBool>,
    elapsed_ms: Arc<AtomicU64>,
    source_slot: Arc<Mutex<Option<RecordSource>>>,
    ready_tx: std::sync::mpsc::SyncSender<Result<RecordSource, String>>,
) -> anyhow::Result<RecordResult> {
    let dir = config.output_path.parent().ok_or_else(|| anyhow!("invalid output path"))?; // i18n: not shown
    std::fs::create_dir_all(dir)?;
    check_disk_space(dir)?;

    // 1. Open video source: Spout Stream Camera first, else desktop VRChat window (never an eye in VR).
    let (mut source, src_w, src_h, d3d, record_source) = open_source(&config)?;
    *source_slot.lock().unwrap() = Some(record_source.clone());

    // 2. Compute crop and output dimensions (always even, respecting framing guide when crop_to_guide is on).
    let (crop, out_w, out_h) = output_dimensions(src_w, src_h, config.settings.resolution, config.settings.framing, config.settings.crop_to_guide);
    let fps = config.settings.fps.as_u32();
    let bitrate_bps = target_bitrate_bps(out_w, out_h, config.settings.fps, config.settings.quality);

    // 3. Open Media Foundation H.264 + AAC Fragmented MP4 encoder on the same D3D11 device.
    let enc_cfg = EncoderConfig {
        path: config.output_path.clone(),
        out_width: out_w,
        out_height: out_h,
        fps,
        bitrate_bps,
        with_audio: true,
        fragmented: true,
    };
    let mut encoder = MfEncoder::open(enc_cfg, Some(d3d))?;

    // 4. Start audio capture threads (game loopback + optional mic).
    let audio_stop = Arc::new(AtomicBool::new(false));
    let (game_rx, mic_rx, audio_threads, audio_tracks_active) =
        spawn_audio_threads(config.vrchat_pid, config.settings.record_mic, config.mic_id.clone(), audio_stop.clone());

    let _ = ready_tx.try_send(Ok(record_source.clone()));

    let epoch_ns = orbiters_core::clock::now_ns();
    let started = Instant::now();
    let mut mixer = AudioMixer::new(epoch_ns);
    let frame_period = Duration::from_nanos(1_000_000_000 / fps as u64);
    let frame_dur_100ns = (10_000_000 / fps as i64).max(1);
    let mut next_tick = started;
    let mut last_disk_check = started;
    let mut stop_reason = StopReason::User;
    let mut last_spout_tex: Option<ID3D11Texture2D> = None;

    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if now < next_tick {
            std::thread::sleep((next_tick - now).min(Duration::from_millis(5)));
            continue;
        }
        let now_ns = orbiters_core::clock::now_ns();
        let pts_100ns = (now_ns.saturating_sub(epoch_ns) / 100) as i64;
        elapsed_ms.store(started.elapsed().as_millis() as u64, Ordering::Relaxed);

        // Drain incoming audio packets into the mixer.
        while let Ok(pkt) = game_rx.try_recv() {
            mixer.push(&pkt, 1.0);
        }
        if let Some(mrx) = &mic_rx {
            while let Ok(pkt) = mrx.try_recv() {
                mixer.push(&pkt, 0.95);
            }
        }
        for chunk in mixer.drain_until(now_ns, AUDIO_LEAD_NS) {
            if let Err(e) = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns) {
                stop_reason = StopReason::Error(format!("{e:#}"));
                break;
            }
        }
        if !matches!(stop_reason, StopReason::User) {
            break;
        }

        // Capture & encode one video frame.
        let frame_res = match &mut source {
            VideoSource::Spout { receiver, name, is_float16, last_seen } => {
                if *is_float16 {
                    match receiver.receive(Duration::from_millis(4), |f| {
                        let bgra = f.order == orbiters_spout::ChannelOrder::Bgra;
                        encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, bgra, crop, pts_100ns, frame_dur_100ns)
                    }) {
                        Ok(Some(Ok(()))) => {
                            *last_seen = Instant::now();
                            Ok(())
                        }
                        Ok(Some(Err(e))) => Err(e),
                        Ok(None) => Ok(()),
                        Err(_) => {
                            if last_seen.elapsed() >= SOURCE_LOST_TIMEOUT {
                                stop_reason = StopReason::VrchatClosed;
                                break;
                            }
                            let _ = receiver.connect(name);
                            Ok(())
                        }
                    }
                } else {
                    match receiver.grab_snapshot() {
                        Ok(Some((tex, info))) => {
                            *last_seen = Instant::now();
                            last_spout_tex = Some(tex.clone());
                            // Recompute crop safely if sender size changed mid-recording.
                            let active_crop = if info.width == src_w && info.height == src_h {
                                crop
                            } else if config.settings.crop_to_guide && config.settings.framing.is_active() {
                                config.settings.framing.pixel_crop(info.width, info.height)
                            } else {
                                CropRect { x: 0, y: 0, width: info.width, height: info.height }
                            };
                            encoder.write_gpu_frame(&tex, active_crop, pts_100ns, frame_dur_100ns)
                        }
                        Ok(None) => {
                            if let Some(tex) = &last_spout_tex {
                                encoder.write_gpu_frame(tex, crop, pts_100ns, frame_dur_100ns)
                            } else {
                                Ok(())
                            }
                        }
                        Err(_) => {
                            if last_seen.elapsed() >= SOURCE_LOST_TIMEOUT {
                                stop_reason = StopReason::VrchatClosed;
                                break;
                            }
                            let _ = receiver.connect(name);
                            Ok(())
                        }
                    }
                }
            }
            VideoSource::Window(wgc) => {
                if !wgc.alive() {
                    stop_reason = StopReason::VrchatClosed;
                    break;
                }
                if let Some((tex, left, top, area)) = wgc.poll() {
                    let local_crop = if area[0] == src_w && area[1] == src_h {
                        crop
                    } else if config.settings.crop_to_guide && config.settings.framing.is_active() {
                        config.settings.framing.pixel_crop(area[0], area[1])
                    } else {
                        CropRect { x: 0, y: 0, width: area[0], height: area[1] }
                    };
                    let win_crop = CropRect {
                        x: left + local_crop.x,
                        y: top + local_crop.y,
                        width: local_crop.width,
                        height: local_crop.height,
                    };
                    encoder.write_gpu_frame(&tex, win_crop, pts_100ns, frame_dur_100ns)
                } else {
                    Ok(())
                }
            }
        };
        if let Err(e) = frame_res {
            stop_reason = StopReason::Error(format!("{e:#}"));
            break;
        }

        // Periodic disk space check so we stop & finalize cleanly before the disk hits 0 bytes.
        if last_disk_check.elapsed() >= DISK_CHECK_EVERY {
            last_disk_check = Instant::now();
            if orbiters_core::disk::free_space(dir).is_some_and(|free| free < MIN_LIVE_FREE_BYTES) {
                stop_reason = StopReason::LowDisk;
                break;
            }
        }

        next_tick += frame_period;
        if next_tick + frame_period * 2 < Instant::now() {
            next_tick = Instant::now();
        }
    }

    // Stop audio threads and flush remaining mixed audio chunks up to the end timestamp.
    audio_stop.store(true, Ordering::Relaxed);
    let end_ns = orbiters_core::clock::now_ns();
    while let Ok(pkt) = game_rx.try_recv() {
        mixer.push(&pkt, 1.0);
    }
    if let Some(mrx) = &mic_rx {
        while let Ok(pkt) = mrx.try_recv() {
            mixer.push(&pkt, 0.95);
        }
    }
    for chunk in mixer.drain_until(end_ns, 0) {
        let _ = encoder.write_audio_pcm(&chunk.bytes, chunk.pts_100ns, chunk.duration_100ns);
    }
    for h in audio_threads {
        let _ = h.join();
    }

    let stats = encoder.finalize()?;
    let bytes = std::fs::metadata(&stats.path).map(|m| m.len()).unwrap_or(0);
    let duration_s = started.elapsed().as_secs_f64();

    Ok(RecordResult {
        path: stats.path,
        source: record_source,
        duration_s,
        frames: stats.video_frames,
        width: stats.out_width,
        height: stats.out_height,
        bytes,
        hardware_encoder: stats.hardware_encoder,
        audio_tracks: audio_tracks_active.load(Ordering::Relaxed) as u32,
        stopped_reason: stop_reason,
    })
}

fn open_source(config: &RecordConfig) -> anyhow::Result<(VideoSource, u32, u32, (ID3D11Device, ID3D11DeviceContext), RecordSource)> {
    // Priority 1: VRChat Stream Camera via Spout (works identically in VR and Desktop, never records a distorted eye).
    if let Some(name) = find_vrchat_spout_sender(&config.spout_sender) {
        let mut receiver = orbiters_spout::Receiver::new().context("Spout receiver")?; // i18n: not shown
        if let Ok(info) = receiver.connect(&name) {
            let is_float16 = info.format == orbiters_spout::formats::R16G16B16A16_FLOAT;
            let dev = receiver.device().clone();
            let ctx = receiver.context().clone();
            enable_multithread(&dev);
            return Ok((
                VideoSource::Spout { receiver, name: name.clone(), is_float16, last_seen: Instant::now() },
                info.width,
                info.height,
                (dev, ctx),
                RecordSource::Spout(name),
            ));
        }
    }

    // Priority 2: Desktop VRChat window capture via WGC (only when desktop window fallback is allowed).
    if config.allow_window_fallback {
        let mut wgc = WgcSource::open().map_err(|_| anyhow!("{}", tr("VRChat's window or Stream Camera was not found.")))?;
        let area = wgc.wait_first(Duration::from_secs(2))?;
        let dev = wgc.device.clone();
        let ctx = wgc.context.clone();
        return Ok((VideoSource::Window(wgc), area[0], area[1], (dev, ctx), RecordSource::Window));
    }

    anyhow::bail!("{}", tr("VRChat's camera is not streaming yet. Turn on Stream Camera in VRChat's camera, then try again."))
}
