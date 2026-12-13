//! Records VRChat's Stream Camera (Spout) or, on desktop with no camera open, VRChat's single window
//! client area (Windows Graphics Capture), with VRChat per-process WASAPI audio (guarded fallback to
//! default output only when per-process loopback is unsupported on this Windows version) and optional mic.

use crate::encoder::{create_video_device, enable_multithread, EncoderConfig, MfEncoder};
use crate::mixer::{AudioMixer, AudioPacket, SAMPLE_RATE};
use crate::{
    check_disk_space, letterbox_rect, reserve_video, video_base, RecordConfig, RecordProgress, RecordResult, RecordSource, RecordingControl, StopReason,
    VideoTarget, MIN_LIVE_FREE_BYTES,
};
use anyhow::{anyhow, Context};
use orbiters_audio::{AudioSource, Options as AudioOptions};
use orbiters_core::clock::now_ns;
use orbiters_core::video::{output_dimensions, target_bitrate_bps, CropRect, FramingGuide, VideoFps, MAX_SOURCE_FPS};
use orbiters_i18n::tr;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(test)]
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::{Interface, BOOL};
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WAIT_TIMEOUT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MonitorFromWindow, HMONITOR, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetWindow, GW_OWNER, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
};

/// Decision returned by [`FramePacer::step`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PacedStep {
    /// Fixed-rate mode (`30` / `60` fps): submit the current frame immediately with known fixed duration.
    Immediate { pts_100ns: i64, duration_100ns: i64 },
    /// Variable-rate mode (`Source`): a new frame arrived at `new_pending_pts`. If `emit_prev` is `Some((pts, dur))`,
    /// submit the previously buffered frame with `dur = new_pending_pts - pts`, then replace the buffer with the new frame.
    Advance { emit_prev: Option<(i64, i64)>, new_pending_pts: i64 },
}

/// Frame pacer supporting both fixed frame rates (30 / 60 fps) and variable-rate `VideoFps::Source`
/// (follows source frame arrivals up to [`MAX_SOURCE_FPS`] = 120 fps, emitting a 250 ms heartbeat on static scenes).
///
/// In `Source` mode, each frame's duration is computed from the NEXT emitted timestamp (`next_pts - this_pts`),
/// never from the interval before it, and the final frame is capped at stop time via [`FramePacer::flush_final`].
struct FramePacer {
    mode: VideoFps,
    epoch_ns: u64,
    next_slot: u64,
    last_emit_ns: Option<u64>,
    pending_pts_100ns: Option<i64>,
}

impl FramePacer {
    const MIN_SOURCE_GAP_NS: u64 = 1_000_000_000 / MAX_SOURCE_FPS as u64; // 8.333 ms (120 fps cap)
    const MAX_SOURCE_GAP_NS: u64 = 250_000_000; // 4 fps heartbeat floor when static/minimized
    const MIN_FINAL_DUR_100NS: i64 = 10_000; // 1 ms floor for a valid Media Foundation sample duration

    fn new(mode: VideoFps, epoch_ns: u64) -> Self {
        Self { mode, epoch_ns, next_slot: 0, last_emit_ns: None, pending_pts_100ns: None }
    }

    /// Evaluates whether a frame should be captured/emitted at `now_ns`.
    /// `new_source_frame` indicates a genuinely fresh frame delivered by Spout/WGC on this poll.
    fn step(&mut self, now_ns: u64, new_source_frame: bool) -> Option<PacedStep> {
        match self.mode {
            VideoFps::Fps30 | VideoFps::Fps60 => {
                let fps = u64::from(self.mode.as_u32());
                let slot = now_ns.saturating_sub(self.epoch_ns) * fps / 1_000_000_000;
                if slot < self.next_slot {
                    return None;
                }
                self.next_slot = slot + 1;
                let pts = (slot * 10_000_000 / fps) as i64;
                let duration = (self.next_slot * 10_000_000 / fps) as i64 - pts;
                Some(PacedStep::Immediate { pts_100ns: pts, duration_100ns: duration })
            }
            VideoFps::Source => {
                let Some(prev_ns) = self.last_emit_ns else {
                    if !new_source_frame && now_ns.saturating_sub(self.epoch_ns) < Self::MAX_SOURCE_GAP_NS {
                        return None;
                    }
                    let pts = (now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
                    self.last_emit_ns = Some(now_ns);
                    self.pending_pts_100ns = Some(pts);
                    return Some(PacedStep::Advance { emit_prev: None, new_pending_pts: pts });
                };
                let elapsed = now_ns.saturating_sub(prev_ns);
                if new_source_frame {
                    if elapsed < Self::MIN_SOURCE_GAP_NS {
                        return None;
                    }
                } else if elapsed < Self::MAX_SOURCE_GAP_NS {
                    return None;
                }
                let prev_pts = self.pending_pts_100ns.unwrap_or(0);
                let raw_pts = (now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
                let pts = raw_pts.max(prev_pts + 1);
                let prev_dur = (pts - prev_pts).max(1);
                self.last_emit_ns = Some(now_ns);
                self.pending_pts_100ns = Some(pts);
                Some(PacedStep::Advance { emit_prev: Some((prev_pts, prev_dur)), new_pending_pts: pts })
            }
        }
    }

    /// Flushes the final buffered frame in `Source` mode, capping its duration at `stop_now_ns`
    /// (never extending past stop by a full heartbeat interval).
    fn flush_final(&mut self, stop_now_ns: u64) -> Option<(i64, i64)> {
        let prev_pts = self.pending_pts_100ns.take()?;
        let stop_pts = (stop_now_ns.saturating_sub(self.epoch_ns) / 100) as i64;
        let max_dur = (Self::MAX_SOURCE_GAP_NS / 100) as i64;
        let dur = (stop_pts - prev_pts).clamp(Self::MIN_FINAL_DUR_100NS, max_dur);
        Some((prev_pts, dur))
    }
}

/// Copies `src` into a reusable private GPU texture so buffering a pending `Source` frame never aliases
/// the receiver's live snapshot surface.
fn copy_gpu_snapshot(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    src: &ID3D11Texture2D,
    cache: &mut Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
) -> anyhow::Result<ID3D11Texture2D> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { src.GetDesc(&mut desc) };
    let need_new = cache.as_ref().is_none_or(|(_, w, h, f)| *w != desc.Width || *h != desc.Height || *f != desc.Format);
    if need_new {
        let copy_desc = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: desc.SampleDesc,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32 | D3D11_BIND_RENDER_TARGET.0 as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { device.CreateTexture2D(&copy_desc, None, Some(&mut tex)) }.context("CreateTexture2D pending snapshot")?; // i18n: not shown
        let tex = tex.ok_or_else(|| anyhow!("CreateTexture2D pending snapshot returned None"))?; // i18n: not shown
        *cache = Some((tex, desc.Width, desc.Height, desc.Format));
    }
    let dst = cache.as_ref().unwrap().0.clone();
    unsafe { context.CopyResource(&dst, src) };
    Ok(dst)
}

struct PendingCpuFrame {
    data: Vec<u8>,
    width: u32,
    height: u32,
    stride: usize,
    bgra: bool,
}
struct Audio {
    packets: crossbeam_channel::Receiver<AudioPacket>,
    stop: Arc<AtomicBool>,
    workers: Vec<std::thread::JoinHandle<anyhow::Result<()>>>,
    system_fallback: Arc<AtomicBool>,
    dropped_packets: Arc<AtomicBool>,
}

fn queue_audio(tx: &crossbeam_channel::Sender<AudioPacket>, dropped: &AtomicBool, packet: &orbiters_audio::Packet<'_>, channels: u16) {
    if let Some(samples) = packet.samples {
        if packet.timestamp_error || tx.try_send(AudioPacket { at_ns: packet.at_ns, samples: samples.to_vec(), channels, frames: packet.frames }).is_err() {
            dropped.store(true, Ordering::Release);
        }
    }
}

impl Audio {
    fn open(config: &RecordConfig, control: &Arc<RecordingControl>, warn_system_audio: impl FnOnce() + Send + 'static) -> anyhow::Result<Self> {
        let (tx, packets) = crossbeam_channel::bounded(32);
        let mut audio = Self { packets, stop: Arc::new(AtomicBool::new(false)), workers: Vec::new(), system_fallback: Arc::default(), dropped_packets: Arc::default() };

        // Game audio: try VRChat per-process loopback first; fall back to system output loopback ONLY
        // when this Windows version does not support per-process loopback.
        let system_fallback = audio.system_fallback.clone();
        {
            let tx = tx.clone();
            let stop = audio.stop.clone();
            let dropped = audio.dropped_packets.clone();
            let control = control.clone();
            let pid = config.vrchat_pid;
            audio.workers.push(std::thread::Builder::new().name("video-audio-game".into()).spawn(move || {
                let opts = AudioOptions { rate: Some(SAMPLE_RATE), ..Default::default() };
                let run_source = |source: &AudioSource, mut ready: Box<dyn FnMut()>| {
                    orbiters_audio::capture_packets(
                        source,
                        &opts,
                        &stop,
                        |_, _| { ready(); Ok(()) },
                        |p| {
                            if !control.visible(now_ns()) {
                                return Ok(());
                            }
                            queue_audio(&tx, &dropped, p, 2);
                            Ok(())
                        },
                    )
                };
                let result = run_source(&AudioSource::Process(pid), Box::new(|| {}));
                let (_, ended) = match result {
                    Err(err) if orbiters_audio::is_process_loopback_unsupported(&err) => {
                        let mut warn = Some(warn_system_audio);
                        run_source(&AudioSource::SystemLoopback, Box::new(move || {
                            if let Some(warn) = warn.take() {
                                warn();
                                system_fallback.store(true, Ordering::Release);
                            }
                        }))
                    }
                    other => other,
                }?;
                match ended {
                    orbiters_audio::Ended::Lost(why) | orbiters_audio::Ended::Refused(why) => anyhow::bail!("{why}"),
                    _ => Ok(()),
                }
            })?);
        }

        if let Some(mic) = config.settings.record_mic.then(|| AudioSource::Mic(config.mic_id.clone())) {
            let tx = tx.clone();
            let stop = audio.stop.clone();
            let dropped = audio.dropped_packets.clone();
            let control = control.clone();
            audio.workers.push(std::thread::Builder::new().name("video-audio-mic".into()).spawn(move || {
                let opts = AudioOptions { rate: Some(SAMPLE_RATE), ..Default::default() };
                let (_, ended) = orbiters_audio::capture_packets(
                    &mic,
                    &opts,
                    &stop,
                    |_, _| Ok(()),
                    |p| {
                        if !control.visible(now_ns()) {
                            return Ok(());
                        }
                        queue_audio(&tx, &dropped, p, 1);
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

/// RAII WinRT MTA guard for single-window Windows Graphics Capture.
struct WinRtGuard(bool);

impl WinRtGuard {
    fn init() -> Self {
        Self(unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for WinRtGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

/// Verifies `hwnd` is a live window owned by `pid` (never captures another process's window or the screen).
fn verify_target_window(hwnd: HWND, pid: u32) -> anyhow::Result<HWND> {
    if hwnd.0.is_null() || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        anyhow::bail!("{}", tr("VRChat's window was not found."));
    }
    let mut wpid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut wpid)) };
    anyhow::ensure!(wpid == pid, "{}", tr("VRChat's window was not found."));
    Ok(hwnd)
}

/// Finds VRChat's main `UnityWndClass` window owned exclusively by `pid`.
fn find_vrchat_window(pid: u32) -> anyhow::Result<HWND> {
    struct Search {
        pid: u32,
        best_visible: Option<(HWND, u64)>,
        fallback: Option<HWND>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        let mut wpid = 0u32;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut wpid)) };
        if wpid != search.pid || unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok() {
            return BOOL(1);
        }
        let mut class = [0u16; 64];
        let len = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
        if len == 0 || String::from_utf16_lossy(&class[..len]) != "UnityWndClass" {
            return BOOL(1);
        }
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        if search.fallback.is_none() {
            search.fallback = Some(hwnd);
        }
        if !unsafe { IsIconic(hwnd) }.as_bool() {
            let mut rect = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut rect) }.is_ok() {
                let area = (rect.right - rect.left).max(0) as u64 * (rect.bottom - rect.top).max(0) as u64;
                if area > 0 && search.best_visible.is_none_or(|(_, best)| area > best) {
                    search.best_visible = Some((hwnd, area));
                }
            }
        }
        BOOL(1)
    }

    let mut search = Search { pid, best_visible: None, fallback: None };
    let _ = unsafe { EnumWindows(Some(enum_proc), LPARAM(&mut search as *mut Search as isize)) };
    let hwnd = search.best_visible.map(|(h, _)| h).or(search.fallback).ok_or_else(|| anyhow!("{}", tr("VRChat's window was not found.")))?;
    verify_target_window(hwnd, pid)
}

/// Computes the client area of `hwnd` inside a WGC frame of `(frame_w, frame_h)` pixels.
/// Returns `None` while the window is minimized or has zero client area.
fn client_crop_in_frame(hwnd: HWND, frame_w: u32, frame_h: u32) -> Option<CropRect> {
    if unsafe { IsIconic(hwnd) }.as_bool() || frame_w < 2 || frame_h < 2 {
        return None;
    }
    let mut client = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
        return None;
    }
    let cw = (client.right - client.left).max(0) as u32;
    let ch = (client.bottom - client.top).max(0) as u32;
    if cw < 2 || ch < 2 {
        return None;
    }
    let mut corner = POINT::default();
    let mut bounds = RECT::default();
    if !unsafe { ClientToScreen(hwnd, &mut corner) }.as_bool() {
        return None;
    }
    unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut bounds as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32) }.ok()?;
    // A queued frame may belong to the previous window size. Never guess its client origin.
    if bounds.right - bounds.left != frame_w as i32 || bounds.bottom - bounds.top != frame_h as i32 {
        return None;
    }
    let x = u32::try_from(corner.x - bounds.left).ok()?;
    let y = u32::try_from(corner.y - bounds.top).ok()?;
    (cw <= frame_w.checked_sub(x)? && ch <= frame_h.checked_sub(y)?).then_some(CropRect { x, y, width: cw, height: ch })
}

/// Applies an optional framing guide crop centered inside `client`.
fn apply_guide_in_rect(client: CropRect, guide: FramingGuide, crop_to_guide: bool) -> CropRect {
    if !crop_to_guide || !guide.is_active() {
        return client;
    }
    let inner = guide.pixel_crop(client.width, client.height);
    CropRect {
        x: client.x + inner.x,
        y: client.y + inner.y,
        width: inner.width.min(client.width.saturating_sub(inner.x)),
        height: inner.height.min(client.height.saturating_sub(inner.y)),
    }
}

/// The client area of `hwnd` inside a WGC frame of its whole monitor `monitor` (`frame_w` x `frame_h` pixels): what the player
/// sees of the game there, N4N0's panels over it included. `None` while minimized.
fn client_crop_on_monitor(hwnd: HWND, monitor: HMONITOR, frame_w: u32, frame_h: u32) -> Option<CropRect> {
    client_on_monitor(hwnd, monitor, frame_w, frame_h).map(|(crop, _, _)| crop)
}

/// [`client_crop_on_monitor`], with the client area in screen coordinates and the monitor's top-left corner.
fn client_on_monitor(hwnd: HWND, monitor: HMONITOR, frame_w: u32, frame_h: u32) -> Option<(CropRect, RECT, POINT)> {
    if unsafe { IsIconic(hwnd) }.as_bool() {
        return None;
    }
    let mut client = RECT::default();
    unsafe { GetClientRect(hwnd, &mut client) }.ok()?;
    let mut corner = POINT::default();
    if !unsafe { ClientToScreen(hwnd, &mut corner) }.as_bool() {
        return None;
    }
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let on_screen = RECT { left: corner.x, top: corner.y, right: corner.x + (client.right - client.left), bottom: corner.y + (client.bottom - client.top) };
    let crop = screen_crop(on_screen, info.rcMonitor, frame_w, frame_h)?;
    Some((crop, on_screen, POINT { x: info.rcMonitor.left, y: info.rcMonitor.top }))
}

/// `masks` (screen coordinates) in a frame of the monitor whose top-left corner is `origin`, clipped to `frame_w` x `frame_h`.
fn masks_in_frame(masks: &[RECT], origin: POINT, frame_w: u32, frame_h: u32) -> Vec<RECT> {
    masks
        .iter()
        .filter_map(|m| {
            let r = RECT {
                left: (m.left - origin.x).max(0),
                top: (m.top - origin.y).max(0),
                right: (m.right - origin.x).min(frame_w as i32),
                bottom: (m.bottom - origin.y).min(frame_h as i32),
            };
            (r.right > r.left && r.bottom > r.top).then_some(r)
        })
        .collect()
}

/// The part of `client` (screen coordinates) on `monitor`, in that monitor's frame of `frame_w` x `frame_h`. `None` for a queued
/// frame of another size (the monitor changed mode) or when less than 2 x 2 pixels of the window are on it.
fn screen_crop(client: RECT, monitor: RECT, frame_w: u32, frame_h: u32) -> Option<CropRect> {
    if monitor.right - monitor.left != frame_w as i32 || monitor.bottom - monitor.top != frame_h as i32 {
        return None;
    }
    let (left, top) = (client.left.max(monitor.left), client.top.max(monitor.top));
    let (right, bottom) = (client.right.min(monitor.right), client.bottom.min(monitor.bottom));
    (right - left >= 2 && bottom - top >= 2).then(|| CropRect {
        x: (left - monitor.left) as u32,
        y: (top - monitor.top) as u32,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

/// The part of a headset eye's picture (`w` x `h`) a first-person video keeps: its middle, 16:9, about as much as VRChat's own
/// window shows of it (72 % of its width), so the lens's dark edges and the hidden corners stay out.
pub(crate) fn eye_crop(w: u32, h: u32) -> CropRect {
    let even = |v: f32| (v as u32) & !1;
    let mut cw = even(w as f32 * 0.72).max(2);
    let mut ch = even(cw as f32 * 9.0 / 16.0).max(2);
    if ch as f32 > h as f32 * 0.9 {
        ch = even(h as f32 * 0.9).max(2);
        cw = even(ch as f32 * 16.0 / 9.0).clamp(2, w.max(2));
    }
    CropRect { x: (w.saturating_sub(cw) / 2) & !1, y: (h.saturating_sub(ch) / 2) & !1, width: cw.min(w), height: ch.min(h) }
}

/// What a recording of what the player sees reads its frames from.
#[derive(Clone, Copy, Debug)]
enum Frames {
    /// VRChat's window (`screen` false: the game alone), or its monitor where the window is (`screen`: with what lies over it).
    Window { hwnd: Option<isize>, screen: bool },
    /// SteamVR's picture of the left eye.
    Eye,
}

/// Reads `tex` to CPU pixels through a staging texture kept in `staging` (when the GPU video processor cannot take it).
fn read_texture(
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    staging: &mut Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
    tex: &ID3D11Texture2D,
    mut f: impl FnMut(&[u8], u32, u32, usize) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    unsafe { tex.GetDesc(&mut desc) };
    let need_new = staging.as_ref().is_none_or(|(_, w, h, fmt)| *w != desc.Width || *h != desc.Height || *fmt != desc.Format);
    if need_new {
        let sd = D3D11_TEXTURE2D_DESC {
            Width: desc.Width,
            Height: desc.Height,
            MipLevels: 1,
            ArraySize: 1,
            Format: desc.Format,
            SampleDesc: desc.SampleDesc,
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut st = None;
        unsafe { device.CreateTexture2D(&sd, None, Some(&mut st)) }.context("CreateTexture2D staging")?; // i18n: not shown
        *staging = Some((st.ok_or_else(|| anyhow!("staging texture None"))?, desc.Width, desc.Height, desc.Format)); // i18n: not shown
    }
    let st = staging.as_ref().map(|s| s.0.clone()).ok_or_else(|| anyhow!("staging texture None"))?; // i18n: not shown
    unsafe {
        context.CopyResource(&st, tex);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).context("Map staging")?; // i18n: not shown
        let row_pitch = mapped.RowPitch as usize;
        let slice = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), row_pitch * desc.Height as usize);
        let res = f(slice, desc.Width, desc.Height, row_pitch);
        context.Unmap(&st, 0);
        res
    }
}

/// SteamVR's picture of the left eye, copied on the GPU each new compositor frame into a texture of our own.
struct EyeCapture {
    // Declared before the client: SteamVR's mirror streams are let go of while it is still connected.
    reader: orbiters_openvr::mirror::EyeReader,
    source: orbiters_openvr::compositor::MirrorSource,
    last_index: Option<u32>,
    last_new: Option<Instant>,
    snapshot: Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
    staging: Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
    bgra: bool,
    _client: orbiters_openvr::Client,
}

impl EyeCapture {
    fn open() -> anyhow::Result<Self> {
        let not_running = || anyhow::Error::new(crate::StartConditionError(tr("SteamVR is not running.").into()));
        let client = orbiters_openvr::Client::connect(orbiters_openvr::AppType::Background).map_err(|_| not_running())?;
        let source = client.compositor().map_err(|_| not_running())?.mirror_source();
        let reader = orbiters_openvr::mirror::EyeReader::new(client.dxgi_adapter_index()).map_err(|e| anyhow!(e))?;
        Ok(Self { reader, source, last_index: None, last_new: None, snapshot: None, staging: None, bgra: false, _client: client })
    }

    fn device(&self) -> (ID3D11Device, ID3D11DeviceContext) {
        let (d, c) = self.reader.device();
        (d.clone(), c.clone())
    }

    /// The eye's picture size now.
    fn size(&self) -> anyhow::Result<(u32, u32)> {
        let tex = self.reader.eye_texture(self.source, orbiters_openvr::compositor::Eye::Left).map_err(|e| anyhow!(e))?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        Ok((desc.Width, desc.Height))
    }

    /// The newest compositor frame's eye, copied, and the part kept; `None` while SteamVR has drawn no new frame.
    fn grab_latest(&mut self) -> Option<(ID3D11Texture2D, CropRect)> {
        use windows::Win32::Graphics::Dxgi::Common::*;
        let index = self.source.frame_index()?;
        if self.last_index == Some(index) {
            return None;
        }
        let tex = self.reader.eye_texture(self.source, orbiters_openvr::compositor::Eye::Left).ok()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { tex.GetDesc(&mut desc) };
        // The same bytes, seen as plain 8-bit colour the video processor takes (sRGB values are already what a video holds).
        let (format, bgra) = match desc.Format {
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB | DXGI_FORMAT_R8G8B8A8_TYPELESS => (DXGI_FORMAT_R8G8B8A8_UNORM, false),
            DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB | DXGI_FORMAT_B8G8R8A8_TYPELESS => (DXGI_FORMAT_B8G8R8A8_UNORM, true),
            _ => return None,
        };
        let (device, context) = self.reader.device();
        if self.snapshot.as_ref().is_none_or(|(_, w, h, f)| (*w, *h, *f) != (desc.Width, desc.Height, format)) {
            let copy_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32 | D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut copy = None;
            unsafe { device.CreateTexture2D(&copy_desc, None, Some(&mut copy)) }.ok()?;
            self.snapshot = Some((copy?, desc.Width, desc.Height, format));
        }
        let dst = self.snapshot.as_ref()?.0.clone();
        unsafe { context.CopyResource(&dst, &tex) };
        self.last_index = Some(index);
        self.last_new = Some(Instant::now());
        self.bgra = bgra;
        Some((dst, eye_crop(desc.Width, desc.Height)))
    }
}

/// Where a window recording's frames come from, as [`Frames`] chose.
enum FrameSource {
    Window { wgc: WgcWindowCapture, hwnd: HWND },
    Eye(EyeCapture),
}

impl FrameSource {
    fn grab_latest(&mut self) -> Option<(ID3D11Texture2D, CropRect)> {
        match self {
            Self::Window { wgc, hwnd } => wgc.grab_latest(*hwnd),
            Self::Eye(eye) => eye.grab_latest(),
        }
    }

    /// Nothing to show for now (a minimized window): black frames hold the time.
    fn resting(&self) -> bool {
        match self {
            Self::Window { hwnd, .. } => unsafe { IsIconic(*hwnd) }.as_bool(),
            Self::Eye(_) => false,
        }
    }

    fn bgra(&self) -> bool {
        match self {
            Self::Window { .. } => true,
            Self::Eye(eye) => eye.bgra,
        }
    }

    fn read_bgra(&mut self, tex: &ID3D11Texture2D, f: impl FnMut(&[u8], u32, u32, usize) -> anyhow::Result<()>) -> anyhow::Result<()> {
        match self {
            Self::Window { wgc, .. } => read_texture(&wgc.device, &wgc.context, &mut wgc.staging, tex, f),
            Self::Eye(eye) => {
                let (device, context) = eye.device();
                read_texture(&device, &context, &mut eye.staging, tex, f)
            }
        }
    }
}

/// Single-window Windows Graphics Capture session on a shared D3D11 device.
struct WgcWindowCapture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    closed: Arc<AtomicBool>,
    size: (i32, i32),
    snapshot: Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
    staging: Option<(ID3D11Texture2D, u32, u32, windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT)>,
    /// Capturing the window's whole monitor (a first-person video with N4N0's panels), cropped to the window.
    monitor: Option<HMONITOR>,
    /// With `monitor`: the windows over the game, and the view that blacks out other programs' (`cover.rs`).
    cover: Option<crate::cover::Cover>,
    target_view: Option<windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView>,
}

impl Drop for WgcWindowCapture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

impl WgcWindowCapture {
    fn open(hwnd: HWND, pid: u32, device: ID3D11Device, context: ID3D11DeviceContext, screen: bool) -> anyhow::Result<Self> {
        let dxgi: IDXGIDevice = device.cast().context("IDXGIDevice")?; // i18n: not shown
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|d| d.cast())
            .context("CreateDirect3D11DeviceFromDXGIDevice")?; // i18n: not shown
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().context("IGraphicsCaptureItemInterop")?; // i18n: not shown
        let monitor = screen.then(|| unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) });
        let item: GraphicsCaptureItem = match monitor {
            Some(monitor) => unsafe { interop.CreateForMonitor(monitor) }.context("CreateForMonitor")?, // i18n: not shown
            None => unsafe { interop.CreateForWindow(hwnd) }.context("CreateForWindow")?, // i18n: not shown
        };
        verify_target_window(hwnd, pid)?;
        let size = item.Size().context("GraphicsCaptureItem::Size")?; // i18n: not shown
        anyhow::ensure!(size.Width >= 2 && size.Height >= 2, "{}", tr("VRChat's window did not deliver a frame. Make sure it is not minimized."));
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size)
            .context("CreateFreeThreaded")?; // i18n: not shown
        let session = pool.CreateCaptureSession(&item).context("CreateCaptureSession")?; // i18n: not shown
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIncludeSecondaryWindows(false);
        let _ = session.SetIsBorderRequired(false);
        let closed = Arc::new(AtomicBool::new(false));
        let ended = closed.clone();
        item.Closed(&windows::Foundation::TypedEventHandler::new(move |_, _| {
            ended.store(true, Ordering::Release);
            Ok(())
        }))?;
        session.StartCapture().context("StartCapture")?; // i18n: not shown
        let cover = monitor.map(|_| crate::cover::Cover::new());
        Ok(Self { device, context, winrt, pool, session, _item: item, closed, size: (size.Width, size.Height), snapshot: None, staging: None, monitor, cover, target_view: None })
    }

    /// Drains the frame pool, handles resize/monitor-DPI pool recreation, and copies the newest frame
    /// into our own GPU texture so the WGC pool surface is returned immediately.
    fn grab_latest(&mut self, hwnd: HWND) -> Option<(ID3D11Texture2D, CropRect)> {
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let frame = newest?;
        let content = frame.ContentSize().ok()?;
        let resized = (content.Width, content.Height) != self.size;
        if resized && content.Width >= 2 && content.Height >= 2 {
            drop(frame);
            self.pool.Recreate(&self.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content).ok()?;
            self.size = (content.Width, content.Height);
            return None;
        }
        let surface = frame.Surface().ok()?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast().ok()?;
        let src: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        unsafe { src.GetDesc(&mut desc) };
        if (desc.Width, desc.Height) != (content.Width as u32, content.Height as u32) {
            return None;
        }
        let (client, masks) = match self.monitor {
            Some(monitor) => {
                let (crop, on_screen, origin) = client_on_monitor(hwnd, monitor, desc.Width, desc.Height)?;
                let above = self.cover.as_mut().map(|c| c.above(hwnd)).unwrap_or_default();
                (crop, masks_in_frame(&crate::cover::masks(on_screen, &above), origin, desc.Width, desc.Height))
            }
            None => (client_crop_in_frame(hwnd, desc.Width, desc.Height)?, Vec::new()),
        };
        let need_new = self
            .snapshot
            .as_ref()
            .is_none_or(|(_, w, h, f)| *w != desc.Width || *h != desc.Height || *f != desc.Format);
        if need_new {
            let copy_desc = D3D11_TEXTURE2D_DESC {
                Width: desc.Width,
                Height: desc.Height,
                MipLevels: 1,
                ArraySize: 1,
                Format: desc.Format,
                SampleDesc: desc.SampleDesc,
                Usage: D3D11_USAGE_DEFAULT,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32 | D3D11_BIND_RENDER_TARGET.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let mut tex = None;
            unsafe { self.device.CreateTexture2D(&copy_desc, None, Some(&mut tex)) }.ok()?;
            self.snapshot = Some((tex?, desc.Width, desc.Height, desc.Format));
            self.target_view = None;
        }
        let dst = self.snapshot.as_ref()?.0.clone();
        unsafe {
            self.context.CopyResource(&dst, &src);
        }
        if !masks.is_empty() {
            // Another program's window over the game: black where it covers it, never its pixels. No frame rather than one with them.
            if self.target_view.is_none() {
                let mut view = None;
                unsafe { self.device.CreateRenderTargetView(&dst, None, Some(&mut view)) }.ok()?;
                self.target_view = view;
            }
            let context: windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext1 = self.context.cast().ok()?;
            let view = self.target_view.as_ref()?;
            unsafe { context.ClearView(view, &[0.0, 0.0, 0.0, 1.0], Some(&masks)) };
        }
        Some((dst, client))
    }
}

pub(crate) fn run_recording(
    config: RecordConfig,
    control: Arc<RecordingControl>,
    progress: impl FnMut(RecordProgress<'_>),
    warn_system_audio: impl FnOnce() + Send + 'static,
) -> anyhow::Result<RecordResult> {
    match config.target {
        VideoTarget::SpoutCamera => {
            let senders = orbiters_spout::list_senders();
            let name = orbiters_core::video::camera_sender(senders.iter().map(String::as_str), &config.spout_sender).ok_or_else(|| {
                anyhow::Error::new(crate::StartConditionError(
                    tr("Turn on OSC in VRChat, or set its camera to Stream with Spout Stream on, then press Video again.").into(),
                ))
            })?;
            record_sender(&config, &control, name, progress, warn_system_audio)
        }
        VideoTarget::DesktopWindow { hwnd } => record_window(&config, &control, Frames::Window { hwnd, screen: false }, progress, warn_system_audio),
        VideoTarget::DesktopScreen { hwnd } => record_window(&config, &control, Frames::Window { hwnd, screen: true }, progress, warn_system_audio),
        VideoTarget::HeadsetEye => record_window(&config, &control, Frames::Eye, progress, warn_system_audio),
    }
}

fn record_sender(
    config: &RecordConfig,
    control: &Arc<RecordingControl>,
    name: &str,
    mut progress: impl FnMut(RecordProgress<'_>),
    warn_system_audio: impl FnOnce() + Send + 'static,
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
        if !control.visible(epoch) {
            return Err(anyhow::Error::new(crate::RecordingCancelledError));
        }
        let mut audio = Audio::open(config, control, warn_system_audio)?;
        let mut mixer = AudioMixer::new(epoch);
        let mut last_disk = Instant::now();
        let mut pacer = FramePacer::new(config.settings.fps, epoch);
        let mut last_tex: Option<ID3D11Texture2D> = None;
        let mut pending_gpu_cache = None;
        let mut pending_gpu: Option<ID3D11Texture2D> = None;
        let mut pending_cpu: Option<PendingCpuFrame> = None;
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
            let frame_timeout_ns = if submitted || pending_gpu.is_some() || pending_cpu.is_some() { 2_000_000_000 } else { 4_000_000_000 };
            if now.saturating_sub(last_frame_ns) > frame_timeout_ns {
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
            let mut got_new = false;
            match receiver.grab_snapshot_fresh() {
                Ok(Some((tex, current, fresh))) => {
                    if current != info || receiver.device() != &device {
                        break StopReason::Error(tr("The camera stream changed.").into());
                    }
                    last_frame_ns = now;
                    if fresh || last_tex.is_none() {
                        last_tex = Some(tex);
                    }
                    got_new = fresh;
                }
                Ok(None) if receiver.info() == Some(&info) => {}
                Ok(None) => break StopReason::Error(tr("The camera stream changed.").into()),
                Err(e) => break StopReason::Error(e.to_string()),
            }
            let Some(tex) = last_tex.clone() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            let Some(step) = pacer.step(now, got_new) else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };

            let mut emitted_timing: Option<(i64, i64)> = None;
            match step {
                PacedStep::Immediate { pts_100ns, duration_100ns } => {
                    if !cpu {
                        if let Err(e) = encoder.write_gpu_frame(&tex, crop, pts_100ns, duration_100ns) {
                            if submitted {
                                break StopReason::Error(e.to_string());
                            }
                            cpu = true;
                        }
                    }
                    if cpu {
                        let frame = receiver.read_snapshot(|f| {
                            encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, f.order == orbiters_spout::ChannelOrder::Bgra, crop, pts_100ns, duration_100ns)
                        });
                        if let Err(e) = frame.map_err(anyhow::Error::from).and_then(|written| written) {
                            break StopReason::Error(e.to_string());
                        }
                    }
                    emitted_timing = Some((pts_100ns, duration_100ns));
                }
                PacedStep::Advance { emit_prev, .. } => {
                    if let Some((pts_100ns, duration_100ns)) = emit_prev {
                        if let Some(prev_tex) = pending_gpu.take() {
                            if !cpu {
                                if let Err(e) = encoder.write_gpu_frame(&prev_tex, crop, pts_100ns, duration_100ns) {
                                    if submitted {
                                        break StopReason::Error(e.to_string());
                                    }
                                    cpu = true;
                                }
                            }
                            if cpu {
                                let frame = receiver.read_snapshot(|f| {
                                    encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, f.order == orbiters_spout::ChannelOrder::Bgra, crop, pts_100ns, duration_100ns)
                                });
                                if let Err(e) = frame.map_err(anyhow::Error::from).and_then(|written| written) {
                                    break StopReason::Error(e.to_string());
                                }
                            }
                            emitted_timing = Some((pts_100ns, duration_100ns));
                        } else if let Some(prev_cpu) = pending_cpu.take() {
                            if let Err(e) = encoder.write_rgba_frame(&prev_cpu.data, prev_cpu.width, prev_cpu.height, prev_cpu.stride, prev_cpu.bgra, crop, pts_100ns, duration_100ns) {
                                break StopReason::Error(e.to_string());
                            }
                            emitted_timing = Some((pts_100ns, duration_100ns));
                        }
                    }
                    // Buffer current frame until next timestamp determines its exact duration.
                    if cpu {
                        let snap = receiver.read_snapshot(|f| PendingCpuFrame {
                            data: f.data.to_vec(),
                            width: f.width,
                            height: f.height,
                            stride: f.stride,
                            bgra: f.order == orbiters_spout::ChannelOrder::Bgra,
                        });
                        match snap {
                            Ok(f) => pending_cpu = Some(f),
                            Err(e) => break StopReason::Error(e.to_string()),
                        }
                    } else {
                        match copy_gpu_snapshot(&device, receiver.context(), &tex, &mut pending_gpu_cache) {
                            Ok(copy) => pending_gpu = Some(copy),
                            Err(e) => break StopReason::Error(e.to_string()),
                        }
                    }
                }
            }

            if let Some((pts, duration)) = emitted_timing {
                submitted = true;
                last_end = epoch + ((pts + duration) as u64) * 100;
            }
            let seconds = (now - epoch) / 1_000_000_000;
            if reported != Some(seconds) {
                progress(RecordProgress { path: &path, source: name, seconds, audio_system_fallback: audio.system_fallback.load(Ordering::Acquire) });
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
        let stop_now = now_ns();
        if let Some((pts, duration)) = pacer.flush_final(stop_now) {
            let flush_res = if let Some(prev_tex) = pending_gpu.take() {
                if !cpu {
                    encoder.write_gpu_frame(&prev_tex, crop, pts, duration)
                } else {
                    receiver
                        .read_snapshot(|f| encoder.write_rgba_frame(f.data, f.width, f.height, f.stride, f.order == orbiters_spout::ChannelOrder::Bgra, crop, pts, duration))
                        .map_err(anyhow::Error::from)
                        .and_then(|r| r)
                }
            } else if let Some(prev_cpu) = pending_cpu.take() {
                encoder.write_rgba_frame(&prev_cpu.data, prev_cpu.width, prev_cpu.height, prev_cpu.stride, prev_cpu.bgra, crop, pts, duration)
            } else {
                Ok(())
            };
            if let Err(e) = flush_res {
                if !matches!(reason, StopReason::Error(_)) {
                    reason = StopReason::Error(e.to_string());
                }
            } else if encoder.video_frames() > 0 {
                submitted = true;
                last_end = epoch + ((pts + duration) as u64) * 100;
            }
        }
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
        if frames == 0 {
            match reason {
                StopReason::User => return Err(anyhow::Error::new(crate::RecordingCancelledError)),
                StopReason::Error(e) => return Err(anyhow::Error::new(crate::StartConditionError(e))),
                _ => return Err(anyhow::Error::new(crate::StartConditionError(tr("The camera stopped delivering video frames.").into()))),
            }
        }
        let stats = encoder.finalize()?;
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
            audio_incomplete: lost_audio || audio.dropped_packets.load(Ordering::Acquire),
            audio_system_fallback: audio.system_fallback.load(Ordering::Acquire),
        })
    })();
    if result.is_err() && !submitted {
        let _ = std::fs::remove_file(&path);
    }
    result.with_context(|| path.display().to_string())
}

fn record_window(
    config: &RecordConfig,
    control: &Arc<RecordingControl>,
    frames: Frames,
    mut progress: impl FnMut(RecordProgress<'_>),
    warn_system_audio: impl FnOnce() + Send + 'static,
) -> anyhow::Result<RecordResult> {
    use windows::Win32::UI::HiDpi::{SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
    // This dedicated recording thread measures the target in the physical pixels WGC delivers.
    let previous_dpi = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    struct RestoreDpi(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT);
    impl Drop for RestoreDpi {
        fn drop(&mut self) { unsafe { SetThreadDpiAwarenessContext(self.0) }; }
    }
    anyhow::ensure!(!previous_dpi.0.is_null(), "{}", tr("VRChat's window was not found."));
    let _restore_dpi = RestoreDpi(previous_dpi);
    let _winrt = WinRtGuard::init();
    let dir = &config.settings.dir;
    std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    check_disk_space(dir)?;
    let process = unsafe { OwnedHandle::from_raw_handle(OpenProcess(PROCESS_SYNCHRONIZE, false, config.vrchat_pid)?.0) };
    let no_frame = match frames {
        Frames::Eye => tr("The headset's view did not deliver a frame. Make sure SteamVR shows VRChat."),
        Frames::Window { .. } => tr("VRChat's window did not deliver a frame. Make sure it is not minimized."),
    };
    let (mut source, device, context, init_w, init_h) = match frames {
        Frames::Window { hwnd: explicit_hwnd, screen } => {
            let hwnd = match explicit_hwnd {
                Some(raw) => verify_target_window(HWND(raw as *mut _), config.vrchat_pid)?,
                None => find_vrchat_window(config.vrchat_pid)?,
            };
            anyhow::ensure!(control.visible(now_ns()), "{}", tr("Video recording already stopped."));
            let mut init_client = RECT::default();
            if unsafe { IsIconic(hwnd) }.as_bool() || unsafe { GetClientRect(hwnd, &mut init_client) }.is_err() {
                anyhow::bail!("{}", no_frame);
            }
            let init_w = (init_client.right - init_client.left).max(0) as u32;
            let init_h = (init_client.bottom - init_client.top).max(0) as u32;
            anyhow::ensure!(init_w >= 2 && init_h >= 2, "{}", no_frame);
            let (device, context) = create_video_device()?;
            let wgc = WgcWindowCapture::open(hwnd, config.vrchat_pid, device.clone(), context.clone(), screen)?;
            (FrameSource::Window { wgc, hwnd }, device, context, init_w, init_h)
        }
        Frames::Eye => {
            anyhow::ensure!(control.visible(now_ns()), "{}", tr("Video recording already stopped."));
            let eye = EyeCapture::open()?;
            let (eye_w, eye_h) = eye.size()?;
            anyhow::ensure!(eye_w >= 16 && eye_h >= 16, "{}", no_frame);
            let crop = eye_crop(eye_w, eye_h);
            let (device, context) = eye.device();
            enable_multithread(&context);
            (FrameSource::Eye(eye), device, context, crop.width, crop.height)
        }
    };
    let (_, w, h) = output_dimensions(init_w, init_h, config.settings.resolution, config.settings.framing, config.settings.crop_to_guide);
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
    let encoder = MfEncoder::open(settings, Some((device.clone(), context.clone())));
    let mut submitted = false;
    let source_name = if matches!(frames, Frames::Eye) { "SteamVR" } else { "VRChat" };
    enum PendingWinFrame {
        Texture(ID3D11Texture2D, CropRect, CropRect),
        Black,
    }
    let result = (|| {
        let mut encoder = encoder?;
        let epoch = now_ns();
        if !control.visible(epoch) {
            return Err(anyhow::Error::new(crate::RecordingCancelledError));
        }
        let mut audio = Audio::open(config, control, warn_system_audio)?;
        let mut mixer = AudioMixer::new(epoch);
        let mut last_disk = Instant::now();
        let mut pacer = FramePacer::new(config.settings.fps, epoch);
        let mut last_valid: Option<(ID3D11Texture2D, CropRect, CropRect)> = None;
        let mut pending_win_cache = None;
        let mut pending_win: Option<PendingWinFrame> = None;
        let mut cpu = false;
        let mut last_end = epoch;
        let mut reported = None;
        let mut audio_count = audio.workers.len() as u32;
        let mut lost_audio = false;
        let mut first_deadline = Instant::now() + Duration::from_secs(3);

        let write_win_frame = |encoder: &mut MfEncoder,
                               wgc: &mut FrameSource,
                               cpu: &mut bool,
                               submitted: bool,
                               frame: &PendingWinFrame,
                               pts: i64,
                               duration: i64|
         -> anyhow::Result<()> {
            match frame {
                PendingWinFrame::Texture(tex, crop, dest) => {
                    let mut res = if !*cpu {
                        encoder.write_gpu_frame_letterboxed(tex, *crop, *dest, pts, duration)
                    } else {
                        Err(anyhow!("cpu")) // i18n: not shown
                    };
                    if res.is_err() && !*cpu && !submitted {
                        *cpu = true;
                    }
                    if *cpu {
                        let bgra = wgc.bgra();
                        res = wgc.read_bgra(tex, |px, tw, th, stride| {
                            encoder.write_rgba_frame_letterboxed(px, tw, th, stride, bgra, *crop, *dest, pts, duration)
                        });
                    }
                    res
                }
                PendingWinFrame::Black => encoder.write_black_frame(pts, duration),
            }
        };

        let mut reason = loop {
            let now = now_ns();
            if !control.visible(now) {
                break StopReason::User;
            }
            let window_gone = match &source {
                FrameSource::Window { wgc, hwnd } => wgc.closed.load(Ordering::Acquire) || verify_target_window(*hwnd, config.vrchat_pid).is_err(),
                FrameSource::Eye(_) => false,
            };
            if unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), 0) } != WAIT_TIMEOUT || window_gone {
                break StopReason::VrchatClosed;
            }
            // SteamVR closed, or stopped drawing for long: what was recorded is kept.
            if let FrameSource::Eye(eye) = &source {
                if eye.last_new.is_some_and(|at| at.elapsed() > Duration::from_secs(3)) {
                    break StopReason::Error(tr("The headset's view stopped.").into());
                }
            }
            if last_disk.elapsed() >= Duration::from_secs(2) {
                last_disk = Instant::now();
                match orbiters_core::disk::free_space(dir) {
                    None => break StopReason::Error(tr("Could not check free disk space.").into()),
                    Some(free) if free < MIN_LIVE_FREE_BYTES => break StopReason::LowDisk,
                    _ => {}
                }
            }
            let mut got_new = false;
            if let Some((tex, client)) = source.grab_latest() {
                let crop = apply_guide_in_rect(client, config.settings.framing, config.settings.crop_to_guide);
                let dest = letterbox_rect(crop.width, crop.height, w, h);
                last_valid = Some((tex, crop, dest));
                got_new = true;
            }
            let has_frame_or_iconic = last_valid.is_some() || source.resting();
            if !has_frame_or_iconic {
                if Instant::now() > first_deadline {
                    break StopReason::Error(no_frame.into());
                }
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
            let Some(step) = pacer.step(now, got_new) else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };

            let mut emitted_timing: Option<(i64, i64)> = None;
            match step {
                PacedStep::Immediate { pts_100ns, duration_100ns } => {
                    let cur = if let Some((tex, crop, dest)) = &last_valid {
                        PendingWinFrame::Texture(tex.clone(), *crop, *dest)
                    } else {
                        first_deadline = Instant::now() + Duration::from_secs(3);
                        PendingWinFrame::Black
                    };
                    if let Err(e) = write_win_frame(&mut encoder, &mut source, &mut cpu, submitted, &cur, pts_100ns, duration_100ns) {
                        break StopReason::Error(format!("{e:#}"));
                    }
                    emitted_timing = Some((pts_100ns, duration_100ns));
                }
                PacedStep::Advance { emit_prev, .. } => {
                    if let (Some((pts_100ns, duration_100ns)), Some(prev)) = (emit_prev, pending_win.take()) {
                        if let Err(e) = write_win_frame(&mut encoder, &mut source, &mut cpu, submitted, &prev, pts_100ns, duration_100ns) {
                            break StopReason::Error(format!("{e:#}"));
                        }
                        emitted_timing = Some((pts_100ns, duration_100ns));
                    }
                    if let Some((tex, crop, dest)) = &last_valid {
                        match copy_gpu_snapshot(&device, &context, tex, &mut pending_win_cache) {
                            Ok(copy) => pending_win = Some(PendingWinFrame::Texture(copy, *crop, *dest)),
                            Err(e) => break StopReason::Error(format!("{e:#}")),
                        }
                    } else {
                        first_deadline = Instant::now() + Duration::from_secs(3);
                        pending_win = Some(PendingWinFrame::Black);
                    }
                }
            }

            if let Some((pts, duration)) = emitted_timing {
                submitted = true;
                last_end = epoch + ((pts + duration) as u64) * 100;
            }
            let seconds = (now - epoch) / 1_000_000_000;
            if reported != Some(seconds) {
                progress(RecordProgress { path: &path, source: source_name, seconds, audio_system_fallback: audio.system_fallback.load(Ordering::Acquire) });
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

        let stop_now = now_ns();
        if let (Some((pts, duration)), Some(prev)) = (pacer.flush_final(stop_now), pending_win.take()) {
            if let Err(e) = write_win_frame(&mut encoder, &mut source, &mut cpu, submitted, &prev, pts, duration) {
                if !matches!(reason, StopReason::Error(_)) {
                    reason = StopReason::Error(format!("{e:#}"));
                }
            } else if encoder.video_frames() > 0 {
                submitted = true;
                last_end = epoch + ((pts + duration) as u64) * 100;
            }
        }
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
        if frames == 0 {
            match reason {
                StopReason::User => return Err(anyhow::Error::new(crate::RecordingCancelledError)),
                StopReason::Error(e) => return Err(anyhow::Error::new(crate::StartConditionError(e))),
                _ => return Err(anyhow::Error::new(crate::StartConditionError(no_frame.into()))),
            }
        }
        let stats = encoder.finalize()?;
        let bytes = std::fs::metadata(&path)?.len();
        let published = crate::publish_video(&path, &base)?;
        Ok(RecordResult {
            path: published,
            source: RecordSource::Window(source_name.to_owned()),
            duration_s: (last_end - epoch) as f64 / 1e9,
            frames,
            width: w,
            height: h,
            bytes,
            hardware_encoder: stats.hardware_encoder,
            audio_tracks: audio_count,
            stopped_reason: reason,
            audio_incomplete: lost_audio || audio.dropped_packets.load(Ordering::Acquire),
            audio_system_fallback: audio.system_fallback.load(Ordering::Acquire),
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
    use orbiters_core::video::{FramingGuide, VideoFps, VideoResolution, VideoSettings};

    #[test]
    fn source_fps_pacer_caps_at_120fps_handles_variable_rates_and_emits_static_heartbeats() {
        let epoch = 1_000_000_000u64;
        let mut p = FramePacer::new(VideoFps::Source, epoch);
        let mut emitted = Vec::new();
        // 1) Exact reviewer edge case: PTS 0 ms, 250 ms (heartbeat), 260 ms (fresh frame), stop at 265 ms!
        assert!(matches!(p.step(epoch, true), Some(PacedStep::Advance { emit_prev: None, new_pending_pts: 0 })));
        if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p.step(epoch + 250_000_000, false) {
            emitted.push(e);
        }
        if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p.step(epoch + 260_000_000, true) {
            emitted.push(e);
        }
        if let Some(final_e) = p.flush_final(epoch + 265_000_000) {
            emitted.push(final_e);
        }
        assert_eq!(emitted, vec![(0, 2_500_000), (2_500_000, 100_000), (2_600_000, 50_000)], "each frame's duration must match next PTS and final frame must cap at stop");

        // 2) 5-minute simulated timeline with 90 -> 45 -> 144 Hz, static pauses, and stop 5 ms after a heartbeat.
        let mut p5 = FramePacer::new(VideoFps::Source, epoch);
        let mut samples: Vec<(i64, i64)> = Vec::new();
        let mut t_ns = epoch;
        let mut push_segment = |duration_s: u64, hz: u64| {
            let end_ns = t_ns + duration_s * 1_000_000_000;
            if hz == 0 {
                // Static pause polled every 10 ms with fresh=false.
                while t_ns < end_ns {
                    if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p5.step(t_ns, false) {
                        samples.push(e);
                    }
                    t_ns += 10_000_000;
                }
            } else {
                let step_ns = 1_000_000_000 / hz;
                while t_ns < end_ns {
                    if let Some(PacedStep::Advance { emit_prev: Some(e), .. }) = p5.step(t_ns, true) {
                        samples.push(e);
                    }
                    t_ns += step_ns;
                }
            }
        };
        push_segment(60, 90);
        push_segment(60, 45);
        push_segment(60, 144); // capped <= 120 fps
        push_segment(60, 0);   // 4 fps static heartbeats
        push_segment(60, 60);
        // Stop 5 ms after the last emitted timestamp.
        let stop_ns = t_ns + 5_000_000;
        if let Some(last) = p5.flush_final(stop_ns) {
            samples.push(last);
        }
        // Every adjacent pair must satisfy pts_i + dur_i == pts_{i+1} with zero gaps or overlaps!
        for win in samples.windows(2) {
            assert_eq!(win[0].0 + win[0].1, win[1].0, "duration must equal delta to next PTS: {win:?}");
            assert!(win[0].1 > 0);
        }
        let total_s = samples.last().map(|(pts, dur)| (*pts + *dur) as f64 / 10_000_000.0).unwrap();
        assert!((total_s - 300.0).abs() < 0.2, "5-minute timeline duration drifted: {total_s:.3}s");
        // Check 144 Hz segment (120..180 s) stayed capped <= 120 fps and static segment (180..240 s) stayed ~4 fps!
        let seg_144 = samples.iter().filter(|(pts, _)| *pts >= 1_200_000_000 && *pts < 1_800_000_000).count();
        let seg_static = samples.iter().filter(|(pts, _)| *pts >= 1_800_000_000 && *pts < 2_400_000_000).count();
        assert!(seg_144 <= 60 * 120 + 2 && seg_144 >= 60 * 65, "144Hz segment capped cleanly: {seg_144}");
        assert!((235..=245).contains(&seg_static), "60s static segment must emit ~240 heartbeats, got {seg_static}");
    }

    #[test]
    fn source_fps_spout_records_rate_changes_and_static_hold_without_duplicates() {
        let name = format!("Orbiters-Video-SourceFps-{}-{}", std::process::id(), now_ns());
        let mut sender = orbiters_spout::Sender::new(&name, 160, 120).unwrap();
        sender.send_rgba(&vec![32u8; 160 * 120 * 4]).unwrap();
        let dir = std::env::temp_dir().join(format!("{name}-out"));
        let _ = std::fs::remove_dir_all(&dir);
        let config = RecordConfig {
            world_name: "SourceRate".into(),
            settings: VideoSettings { dir: dir.clone(), fps: VideoFps::Source, ..Default::default() },
            vrchat_pid: std::process::id(),
            spout_sender: name.clone(),
            mic_id: None,
            target: VideoTarget::SpoutCamera,
        };
        let control = Arc::new(RecordingControl::default());
        let started = Arc::new(AtomicBool::new(false));
        let stop_feeder = Arc::new(AtomicBool::new(false));
        let result = std::thread::scope(|scope| {
            let beat = &control;
            let live = &started;
            let done = &stop_feeder;
            let feeder = scope.spawn(move || {
                // Keep indicator alive while encoder & audio open, before starting the timed rate sequence.
                let wait_until = Instant::now() + Duration::from_secs(15);
                while !live.load(Ordering::Acquire) && !done.load(Ordering::Acquire) && Instant::now() < wait_until {
                    beat.shown(now_ns());
                    std::thread::sleep(Duration::from_millis(20));
                }
                // Publish: 0.4s @ ~90Hz, 0.4s @ ~45Hz, 0.4s @ ~144Hz, then 1.0s static hold.
                let mut frame_n = 1u8;
                let mut push_for = |dur: Duration, interval: Duration| {
                    let until = Instant::now() + dur;
                    while Instant::now() < until && !done.load(Ordering::Acquire) {
                        beat.shown(now_ns());
                        frame_n = frame_n.wrapping_add(3);
                        let _ = sender.send_rgba(&vec![frame_n; 160 * 120 * 4]);
                        std::thread::sleep(interval);
                    }
                };
                push_for(Duration::from_millis(400), Duration::from_millis(11)); // ~90 Hz
                push_for(Duration::from_millis(400), Duration::from_millis(22)); // ~45 Hz
                push_for(Duration::from_millis(400), Duration::from_millis(7));  // ~144 Hz
                // Static 1.0 s hold: sender stays open & accessible, publishes NOTHING new.
                let hold_until = Instant::now() + Duration::from_secs(1);
                while Instant::now() < hold_until && !done.load(Ordering::Acquire) {
                    beat.shown(now_ns());
                    std::thread::sleep(Duration::from_millis(40));
                }
                beat.stop();
            });
            control.shown(now_ns());
            let r = record_sender(&config, &control, &name, |_| {
                started.store(true, Ordering::Release);
            }, || {});
            stop_feeder.store(true, Ordering::Release);
            feeder.join().unwrap();
            r
        });
        let res = result.expect("Source FPS Spout recording must succeed");
        let info = crate::probe_mp4(&res.path).unwrap();
        // With 1.2s active (~90/45/120Hz -> ~80-115 frames) + 1.0s static (~4 heartbeats),
        // total frames must be well below 120*2.2=264 (proving the 1s static hold did NOT record 120 duplicates!).
        assert!(info.video_frames >= 25 && info.video_frames < 170, "unexpected Source frame count (duplicates?): {}", info.video_frames);
        assert!(info.duration_s >= 1.8 && info.duration_s <= 3.0, "duration should match ~2.2s real time, got {:.2}s", info.duration_s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Batch 1214 (first-person video with N4N0's panels): the monitor's frame is cut to where VRChat's client area is on it,
    /// a window partly off the monitor keeps its part on it, and a frame of another size than the monitor's is never guessed at.
    #[test]
    fn screen_crop_keeps_the_game_s_area_of_its_monitor() {
        let rect = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        let primary = rect(0, 0, 2560, 1440);
        assert_eq!(screen_crop(rect(100, 80, 1380, 800), primary, 2560, 1440), Some(CropRect { x: 100, y: 80, width: 1280, height: 720 }));
        // A second monitor to the left, at negative coordinates.
        let left = rect(-1920, 0, 0, 1080);
        assert_eq!(screen_crop(rect(-1800, 40, -520, 760), left, 1920, 1080), Some(CropRect { x: 120, y: 40, width: 1280, height: 720 }));
        // Half off the monitor: the half on it.
        assert_eq!(screen_crop(rect(2000, 100, 3000, 700), primary, 2560, 1440), Some(CropRect { x: 2000, y: 100, width: 560, height: 600 }));
        assert_eq!(screen_crop(rect(3000, 100, 4000, 700), primary, 2560, 1440), None, "not on this monitor");
        assert_eq!(screen_crop(rect(100, 80, 1380, 800), primary, 1920, 1080), None, "a frame of the monitor's old mode");
    }

    /// The headset eye's part a first-person video keeps: 16:9, centred, even, inside the eye, for square and wide eyes.
    #[test]
    fn eye_crop_is_a_centred_even_16_9_middle() {
        for (w, h) in [(2016, 2224), (1832, 1920), (2880, 1600), (1000, 400)] {
            let c = eye_crop(w, h);
            assert!(c.x + c.width <= w && c.y + c.height <= h, "{w}x{h}: {c:?} inside");
            assert!(c.width % 2 == 0 && c.height % 2 == 0 && c.x % 2 == 0 && c.y % 2 == 0, "{w}x{h}: {c:?} even");
            let ratio = c.width as f32 / c.height as f32;
            assert!((ratio - 16.0 / 9.0).abs() < 0.05, "{w}x{h}: {c:?} is 16:9 ({ratio})");
            assert!((c.x as i64 * 2 + c.width as i64 - w as i64).abs() <= 2 && (c.y as i64 * 2 + c.height as i64 - h as i64).abs() <= 2, "{w}x{h}: {c:?} centred");
        }
        assert_eq!(eye_crop(2016, 2224).width, 1450, "72 % of the eye's width, as VRChat's window shows");
    }

    #[test]
    fn letterbox_rect_preserves_aspect_on_resize_and_portrait_to_landscape() {
        // Exact match fills output.
        assert_eq!(letterbox_rect(1920, 1080, 1280, 720), CropRect { x: 0, y: 0, width: 1280, height: 720 });
        // Resized to 4:3 inside 16:9 -> centered pillarbox (960x720 at x=160).
        assert_eq!(letterbox_rect(800, 600, 1280, 720), CropRect { x: 160, y: 0, width: 960, height: 720 });
        // Resized to ultrawide 21:9 inside 16:9 -> centered letterbox.
        let r = letterbox_rect(2560, 1080, 1280, 720);
        assert_eq!(r.x, 0);
        assert_eq!(r.width, 1280);
        assert!(r.height < 720 && r.y > 0 && r.y * 2 + r.height <= 720);
        assert_eq!((r.y % 2, r.height % 2), (0, 0), "NV12 chroma stays aligned");
        // Resized narrower (180x240 inside 320x240) -> pillarbox at x=70, w=180.
        assert_eq!(letterbox_rect(180, 240, 320, 240), CropRect { x: 70, y: 0, width: 180, height: 240 });
    }

    #[test]
    fn saturated_audio_queue_keeps_its_bound_and_reports_lost_sound() {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let dropped = AtomicBool::new(false);
        let p = orbiters_audio::Packet { at_ns: 7, frames: 1, samples: Some(&[0.4, 0.6]), timestamp_error: false, discontinuity: false };
        queue_audio(&tx, &dropped, &p, 2);
        assert!(!dropped.load(Ordering::Acquire));
        queue_audio(&tx, &dropped, &p, 2);
        assert!(dropped.load(Ordering::Acquire));
        assert_eq!(rx.len(), 1);
    }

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
            target: VideoTarget::SpoutCamera,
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
            let result = record_sender(&config, &control, &name, |p| {
                assert!(!crate::is_finished_video(p.path));
                if let Some(game) = game.as_mut() {
                    if p.seconds >= 1 {
                        drop(game.stdin.take());
                    }
                } else {
                    delivered.store(true, Ordering::Release);
                }
            }, || {});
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

    /// The tests that put windows on the screen and record it, one at a time: one's windows would be in the other's picture.
    static ON_SCREEN: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Proves single-window WGC records ONLY the target window's client pixels, excludes an overlapping
    /// topmost window marked `WDA_EXCLUDEFROMCAPTURE`, and survives a mid-recording resize with letterboxing
    /// at the fixed starting output dimensions.
    #[test]
    fn window_capture_records_only_target_window_excludes_overlay_and_survives_resize() {
        let _screen = ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        use windows::core::w;
        use windows::Win32::Foundation::{COLORREF, LRESULT, WPARAM};
        use windows::Win32::Graphics::Gdi::{
            BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW, PeekMessageW, RegisterClassW,
            SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage, GWLP_USERDATA, HWND_TOPMOST, MSG, PM_REMOVE,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_SHOWNOACTIVATE, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_ERASEBKGND, WM_PAINT, WNDCLASSW,
            WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
        };

        unsafe extern "system" fn solid_wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            match msg {
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let color = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as u32;
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                    let brush = unsafe { CreateSolidBrush(COLORREF(color)) };
                    let mut rc = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                    unsafe {
                        FillRect(hdc, &rc, brush);
                        let _ = DeleteObject(brush.into());
                        let _ = EndPaint(hwnd, &ps);
                    }
                    LRESULT(0)
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }

        let (ready_tx, ready_rx) = mpsc::sync_channel::<(isize, isize)>(1);
        let stop_ui = Arc::new(AtomicBool::new(false));
        let resize_now = Arc::new(AtomicBool::new(false));
        let stop_ui_t = stop_ui.clone();
        let resize_t = resize_now.clone();

        let ui_thread = std::thread::spawn(move || {
            let class_name = w!("OrbitersVideoWgcTestWin");
            let wc = WNDCLASSW { lpfnWndProc: Some(solid_wnd_proc), lpszClassName: class_name, ..Default::default() };
            unsafe { RegisterClassW(&wc) };

            // Target window: standard top-level window (WS_OVERLAPPEDWINDOW + WS_EX_APPWINDOW, shown via
            // SW_SHOWNOACTIVATE so it never steals focus) with exact 320x240 client area painted solid bright
            // green (BGR = 0x0028DC00 -> R=0, G=220, B=40). This also tests client-area cropping of the title bar.
            let mut wr = RECT { left: 0, top: 0, right: 320, bottom: 240 };
            let _ = unsafe { AdjustWindowRectEx(&mut wr, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW) };
            let target = unsafe {
                CreateWindowExW(
                    WS_EX_APPWINDOW,
                    class_name,
                    w!("OrbitersWgcTarget"),
                    WS_OVERLAPPEDWINDOW,
                    60,
                    60,
                    wr.right - wr.left,
                    wr.bottom - wr.top,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            unsafe { SetWindowLongPtrW(target, GWLP_USERDATA, 0x0028_DC00isize) };

            // Overlapping topmost overlay window: solid bright magenta (BGR = 0x00FF00FF -> R=255, G=0, B=255),
            // explicitly excluded from capture with WDA_EXCLUDEFROMCAPTURE.
            let overlay = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class_name,
                    w!("OrbitersWgcExcludedOverlay"),
                    WS_POPUP,
                    90,
                    90,
                    200,
                    160,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap();
            unsafe {
                SetWindowLongPtrW(overlay, GWLP_USERDATA, 0x00FF_00FFisize);
                let _ = SetWindowDisplayAffinity(overlay, WDA_EXCLUDEFROMCAPTURE);
                let _ = ShowWindow(target, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
                let _ = SetWindowPos(overlay, Some(HWND_TOPMOST), 90, 90, 200, 160, SWP_NOACTIVATE);
                let _ = InvalidateRect(Some(target), None, true);
                let _ = InvalidateRect(Some(overlay), None, true);
            }

            let mut msg = MSG::default();
            let settle = Instant::now() + Duration::from_millis(120);
            while Instant::now() < settle {
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = ready_tx.send((target.0 as isize, overlay.0 as isize));

            let mut resized = false;
            while !stop_ui_t.load(Ordering::Acquire) {
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }
                if !resized && resize_t.load(Ordering::Acquire) {
                    resized = true;
                    // Resize target to narrower client aspect (180x240) mid-recording -> must keep 320x240 output with pillarbox.
                    let mut rr = RECT { left: 0, top: 0, right: 180, bottom: 240 };
                    let _ = unsafe { AdjustWindowRectEx(&mut rr, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW) };
                    unsafe {
                        SetWindowDisplayAffinity(overlay, WDA_NONE).unwrap();
                        let _ = SetWindowPos(target, None, 0, 0, rr.right - rr.left, rr.bottom - rr.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
                        let _ = InvalidateRect(Some(target), None, true);
                    }
                }
                // Repaint periodically so WGC delivers fresh frames after resize too.
                unsafe {
                    let _ = InvalidateRect(Some(target), None, false);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            unsafe {
                let _ = DestroyWindow(overlay);
                let _ = DestroyWindow(target);
            }
        });

        let (target_raw, _overlay_raw) = ready_rx.recv_timeout(Duration::from_secs(5)).expect("test windows created");
        let dir = std::env::temp_dir().join(format!("orbiters-wgc-isolation-{}-{}", std::process::id(), now_ns()));
        let config = RecordConfig {
            world_name: "WgcTest".into(),
            settings: VideoSettings {
                dir: dir.clone(),
                resolution: VideoResolution::Source,
                fps: VideoFps::Fps30,
                framing: FramingGuide::None,
                crop_to_guide: false,
                ..Default::default()
            },
            vrchat_pid: std::process::id(),
            spout_sender: String::new(),
            mic_id: None,
            target: VideoTarget::DesktopWindow { hwnd: Some(target_raw) },
        };
        let control = Arc::new(RecordingControl::default());
        let first_frame_at = Arc::new(std::sync::Mutex::new(None::<Instant>));
        let result = std::thread::scope(|scope| {
            let beat = &control;
            let done = Arc::new(AtomicBool::new(false));
            let done_t = done.clone();
            let resize_trigger = resize_now.clone();
            let first_t = first_frame_at.clone();
            let started = Instant::now();
            let refresh = scope.spawn(move || {
                while !done_t.load(Ordering::Acquire) {
                    beat.shown(now_ns());
                    if let Some(t0) = *first_t.lock().unwrap() {
                        if t0.elapsed() >= Duration::from_millis(300) {
                            resize_trigger.store(true, Ordering::Release);
                        }
                        if t0.elapsed() >= Duration::from_millis(900) {
                            beat.stop();
                            break;
                        }
                    } else if started.elapsed() >= Duration::from_secs(6) {
                        beat.stop();
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            });
            control.shown(now_ns());
            let r = record_window(&config, &control, Frames::Window { hwnd: Some(target_raw), screen: false }, |_| {
                let mut g = first_frame_at.lock().unwrap();
                g.get_or_insert_with(Instant::now);
            }, || {});
            done.store(true, Ordering::Release);
            refresh.join().unwrap();
            r
        });
        stop_ui.store(true, Ordering::Release);
        ui_thread.join().unwrap();

        let result = result.expect("window recording should succeed");
        assert_eq!(result.stopped_reason, StopReason::User);
        assert_eq!((result.width, result.height), (320, 240), "output size stays pinned to initial client size");
        let info = crate::probe_mp4(&result.path).unwrap();
        assert_eq!((info.width, info.height), (320, 240));
        assert!(info.video_frames >= 6, "expected multiple frames, got {info:?}");

        let frames = crate::probe::decode_frames_rgba(&result.path, 60).unwrap();
        assert!(!frames.is_empty());
        let (_, _, first) = &frames[0];
        for (x, y) in [(6, 6), (312, 6), (6, 232), (312, 232)] {
            let at = (y * 320 + x) * 4;
            assert!(first[at + 1] > 160 && first[at] < 70, "non-client pixels at ({x}, {y})");
        }
        let mut saw_green_center = false;
        let mut saw_pillarbox_after_resize = false;
        for (fw, fh, rgba) in &frames {
            assert_eq!((*fw, *fh), (320, 240));
            // Check center pixel (where the excluded magenta overlay sat on screen).
            let cx = (*fw / 2) as usize;
            let cy = (*fh / 2) as usize;
            let ci = (cy * *fw as usize + cx) * 4;
            let (cr, cg, cb) = (rgba[ci], rgba[ci + 1], rgba[ci + 2]);
            if cg > 160 && cr < 70 && cb < 100 {
                saw_green_center = true;
            }
            // Check left edge (x=10) for black pillarbox bar after mid-recording resize to 180x240.
            let li = (cy * *fw as usize + 10) * 4;
            if rgba[li] < 30 && rgba[li + 1] < 30 && rgba[li + 2] < 30 && cg > 160 {
                saw_pillarbox_after_resize = true;
            }
            // Prove ZERO magenta pixels from the excluded overlay leaked anywhere in the frame.
            for px in rgba.chunks_exact(4) {
                assert!(
                    !(px[0] > 180 && px[2] > 180 && px[1] < 80),
                    "excluded magenta overlay pixel leaked into recorded frame: {:?}",
                    px
                );
            }
        }
        assert!(saw_green_center, "expected target window's green pixels in center of recorded video");
        assert!(saw_pillarbox_after_resize, "expected black pillarbox bars after mid-recording resize");

        std::fs::remove_file(result.path).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    /// Batch 1214 (a first-person video with or without N4N0's panels): the same game window under a topmost window of ours that
    /// is not kept out of captures, and under another program's window (cyan) over its lower-left part. The screen target records
    /// what of ours lies over the game (the panel's magenta in the middle) and blacks out the other program's window (never a
    /// cyan pixel); the window target records the game alone (no magenta, no cyan). Both stay at the game's client size.
    #[test]
    fn screen_capture_keeps_what_lies_over_the_game_and_window_capture_does_not() {
        let _screen = ON_SCREEN.lock().unwrap_or_else(|e| e.into_inner());
        use windows::core::w;
        use windows::Win32::Foundation::{COLORREF, LRESULT, WPARAM};
        use windows::Win32::Graphics::Gdi::{BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT};
        use windows::Win32::UI::WindowsAndMessaging::{
            AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetWindowLongPtrW, PeekMessageW, RegisterClassW,
            SetWindowLongPtrW, ShowWindow, TranslateMessage, GWLP_USERDATA, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WM_ERASEBKGND, WM_PAINT, WNDCLASSW,
            WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
        };
        unsafe extern "system" fn solid(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
            match msg {
                WM_ERASEBKGND => LRESULT(1),
                WM_PAINT => {
                    let color = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as u32;
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
                    let brush = unsafe { CreateSolidBrush(COLORREF(color)) };
                    let mut rc = RECT::default();
                    let _ = unsafe { GetClientRect(hwnd, &mut rc) };
                    unsafe {
                        FillRect(hdc, &rc, brush);
                        let _ = DeleteObject(brush.into());
                        let _ = EndPaint(hwnd, &ps);
                    }
                    LRESULT(0)
                }
                _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
            }
        }
        let (ready_tx, ready_rx) = mpsc::sync_channel::<(isize, isize)>(1);
        let stop_ui = Arc::new(AtomicBool::new(false));
        let stop_ui_t = stop_ui.clone();
        let ui = std::thread::spawn(move || {
            let class_name = w!("OrbitersVideoScreenTestWin");
            let wc = WNDCLASSW { lpfnWndProc: Some(solid), lpszClassName: class_name, ..Default::default() };
            unsafe { RegisterClassW(&wc) };
            let mut wr = RECT { left: 0, top: 0, right: 320, bottom: 240 };
            let _ = unsafe { AdjustWindowRectEx(&mut wr, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW | WS_EX_TOPMOST) };
            let game = unsafe {
                CreateWindowExW(WS_EX_APPWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE, class_name, w!("OrbitersScreenGame"), WS_OVERLAPPEDWINDOW, 80, 80, wr.right - wr.left, wr.bottom - wr.top, None, None, None, None)
            }
            .unwrap();
            unsafe { SetWindowLongPtrW(game, GWLP_USERDATA, 0x0028_DC00isize) };
            let mut corner = POINT::default();
            let _ = unsafe { ClientToScreen(game, &mut corner) };
            // A panel of ours in the middle of the game's client area, shown in captures (WDA_NONE, the default).
            let panel = unsafe {
                CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class_name, w!("OrbitersScreenPanel"), WS_POPUP, corner.x + 110, corner.y + 80, 100, 80, None, None, None, None)
            }
            .unwrap();
            // Another program's window (a chat, say) over the game's lower-left part.
            let other = unsafe {
                CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class_name, w!("OrbitersScreenOther"), WS_POPUP, corner.x + 10, corner.y + 150, 60, 60, None, None, None, None)
            }
            .unwrap();
            unsafe {
                SetWindowLongPtrW(panel, GWLP_USERDATA, 0x00FF_00FFisize);
                SetWindowLongPtrW(other, GWLP_USERDATA, 0x00FF_FF00isize);
                let _ = ShowWindow(game, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
                let _ = ShowWindow(other, SW_SHOWNOACTIVATE);
            }
            let mut msg = MSG::default();
            let _ = ready_tx.send((game.0 as isize, other.0 as isize));
            while !stop_ui_t.load(Ordering::Acquire) {
                while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
                    let _ = unsafe { TranslateMessage(&msg) };
                    unsafe { DispatchMessageW(&msg) };
                }
                unsafe {
                    let _ = InvalidateRect(Some(game), None, false);
                    let _ = InvalidateRect(Some(panel), None, false);
                    let _ = InvalidateRect(Some(other), None, false);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            unsafe {
                let _ = DestroyWindow(other);
                let _ = DestroyWindow(panel);
                let _ = DestroyWindow(game);
            }
        });
        let (game, other) = ready_rx.recv_timeout(Duration::from_secs(5)).expect("test windows created");
        crate::cover::TEST_FOREIGN.lock().unwrap_or_else(|e| e.into_inner()).push(other);
        std::thread::sleep(Duration::from_millis(200));
        let record = |screen: bool| {
            let dir = std::env::temp_dir().join(format!("orbiters-wgc-screen-{}-{}-{screen}", std::process::id(), now_ns()));
            let config = RecordConfig {
                world_name: "ScreenTest".into(),
                settings: VideoSettings { dir: dir.clone(), resolution: VideoResolution::Source, fps: VideoFps::Fps30, ..Default::default() },
                vrchat_pid: std::process::id(),
                spout_sender: String::new(),
                mic_id: None,
                target: if screen { VideoTarget::DesktopScreen { hwnd: Some(game) } } else { VideoTarget::DesktopWindow { hwnd: Some(game) } },
            };
            let control = Arc::new(RecordingControl::default());
            let result = std::thread::scope(|scope| {
                let beat = &control;
                let done = Arc::new(AtomicBool::new(false));
                let done_t = done.clone();
                let started = Instant::now();
                let refresh = scope.spawn(move || {
                    while !done_t.load(Ordering::Acquire) {
                        beat.shown(now_ns());
                        if started.elapsed() >= Duration::from_millis(1200) {
                            beat.stop();
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(25));
                    }
                });
                control.shown(now_ns());
                let r = record_window(&config, &control, Frames::Window { hwnd: Some(game), screen }, |_| {}, || {});
                done.store(true, Ordering::Release);
                refresh.join().unwrap();
                r
            });
            let result = result.expect("recording should succeed");
            assert_eq!((result.width, result.height), (320, 240), "screen={screen}: the game's client size");
            let frames = crate::probe::decode_frames_rgba(&result.path, 60).unwrap();
            assert!(frames.len() >= 4, "screen={screen}: {} frames", frames.len());
            let magenta = |px: &[u8]| px[0] > 180 && px[2] > 180 && px[1] < 80;
            let green = |px: &[u8]| px[1] > 160 && px[0] < 70;
            let (_, _, last) = frames.last().unwrap();
            let at = |x: usize, y: usize| &last[(y * 320 + x) * 4..(y * 320 + x) * 4 + 4];
            assert!(green(at(10, 10)) && green(at(310, 230)), "screen={screen}: the game's corners are the game's: {:?} {:?}", at(10, 10), at(310, 230));
            let middle_magenta = magenta(at(160, 120));
            let any_magenta = frames.iter().any(|(_, _, rgba)| rgba.chunks_exact(4).any(magenta));
            let cyan = |px: &[u8]| px[1] > 180 && px[2] > 180 && px[0] < 80;
            assert!(!frames.iter().any(|(_, _, rgba)| rgba.chunks_exact(4).any(cyan)), "screen={screen}: another program's window is never in the video");
            let black = |px: &[u8]| px[0] < 30 && px[1] < 30 && px[2] < 30;
            assert!(if screen { black(at(40, 180)) } else { green(at(40, 180)) }, "screen={screen}: under the other program's window: {:?}", at(40, 180));
            std::fs::remove_file(&result.path).unwrap();
            let _ = std::fs::remove_dir(dir);
            (middle_magenta, any_magenta)
        };
        let with_panels = record(true);
        let game_alone = record(false);
        crate::cover::TEST_FOREIGN.lock().unwrap_or_else(|e| e.into_inner()).clear();
        stop_ui.store(true, Ordering::Release);
        ui.join().unwrap();
        assert!(with_panels.0, "with N4N0's panels: the panel over the game is in the video");
        assert!(!game_alone.1, "the game alone: nothing over it is in the video");
    }
}
