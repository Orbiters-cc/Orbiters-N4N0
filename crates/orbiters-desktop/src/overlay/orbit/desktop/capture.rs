//! Windows Graphics Capture (`Capture`, `Looker`) and the process-wide shared Direct3D 11 device (`Gpu`).

use orbiters_core::locks::*;
use super::is_vrchat_window;
use super::super::detect::{self, Part};
use super::super::desk_shared::hand::{Card, Target};
use super::super::find_menu;
use super::hand::Eye;
use egui::Vec2;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_FLAG_DO_NOT_WAIT, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIDevice, IDXGIDevice3, DXGI_ERROR_WAS_STILL_DRAWING};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

/// Windows Graphics Capture of VRChat's window, alive only while there is something to look for; dropped, it costs nothing.
/// The frames stay on the GPU: only the small parts a look reads are copied out ([`detect::parts`]), batched in one GPU
/// submission and mapped without blocking the shared D3D11 multithread lock.
pub(super) struct Capture {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pub(super) pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    item: GraphicsCaptureItem,
    winrt: IDirect3DDevice,
    size: (i32, i32),
    staging: Vec<Option<(ID3D11Texture2D, u32, u32)>>,
    buffers: Vec<Vec<u8>>,
    hand: Eye,
}

/// Where a part was read from and how: x0, y0, width, height, the bytes of a row.
type ReadPart = (u32, u32, u32, u32, u32);

/// What a look at a frame found: VRChat's menu, when the menus were looked for; its camera panel's place, when that was; the hand player's card.
pub(super) struct Looked {
    menu: Option<detect::MenuSight>,
    camera: Option<detect::CameraLook>,
    /// The card on the avatar's screen, when it was asked for and is there.
    pub(super) hand: Option<(Target, Card)>,
    /// When Windows made this picture of the window, 100 ns of the counter.
    pub(super) made: i64,
}

/// The process-wide shared Direct3D 11 device used by `Looker`, `DesktopGpuSheet`, and `desk_translate`.
/// Sharing one multithread-protected D3D11 device avoids allocating 2-4 independent driver heaps and command queues
/// (~45 MB commit and ~25 MB VRAM per extra device).
#[derive(Clone)]
pub(in crate::overlay::orbit) struct Gpu {
    pub(in crate::overlay::orbit) device: ID3D11Device,
    pub(in crate::overlay::orbit) context: ID3D11DeviceContext,
    pub(in crate::overlay::orbit) winrt: IDirect3DDevice,
}

/// Wrapper allowing the MTA WinRT + multithread-protected D3D11 `Gpu` bundle to live in a process-wide
/// `Mutex`. Safe because `create_fresh` initializes the WinRT MTA (`hold_the_mta`) and enables
/// `ID3D11Multithread::SetMultithreadProtected(true)` before storing.
struct SharedGpu(Gpu);
// SAFETY: D3D11 device + multithread-protected immediate context + MTA WinRT IDirect3DDevice are agile across MTA threads.
unsafe impl Send for SharedGpu {}

static SHARED_GPU: Mutex<Option<SharedGpu>> = Mutex::new(None);

/// What of the capture could not be made: the step and Windows' code for the log (production 12-22: "capture: …"), its
/// words for whoever reads the whole line.
#[derive(Debug)]
pub(in crate::overlay::orbit) struct NotMade {
    step: &'static str,
    code: i32,
    words: String,
}

impl NotMade {
    fn at(step: &'static str, e: windows::core::Error) -> Self {
        Self { step, code: e.code().0, words: e.message() }
    }

    fn missing(step: &'static str) -> Self {
        Self { step, code: 0, words: String::new() }
    }
}

/// The step of a window with nothing in it.
const NO_SIZE: &str = "a window of no size"; // i18n: not shown (logged, never drawn)
/// How often a window of no size is looked at again.
const NO_SIZE_EVERY: Duration = Duration::from_secs(1);
/// A window that is closing is gone by then.
const GOES_WITHIN: Duration = Duration::from_secs(5);

impl NotMade {
    /// This Windows cannot give a window's picture at all (Windows 10 before 1903, production 12-28): nothing to try again.
    fn never(&self) -> bool {
        self.step == "capture item" && self.code == windows::Win32::Foundation::E_NOINTERFACE.0 // i18n: not shown (a step's name)
    }

    /// The window went between being found and being asked for (VRChat closes: 60038): the next look finds another, or none. Windows says the
    /// same of a window it will not capture at all: one still refused after [`GOES_WITHIN`] is not going.
    /// (60217: it went, or had no size any more, one step later.)
    fn gone(&self) -> bool {
        self.no_size() || matches!(self.step, "capture item" | "frame pool") && self.code == windows::Win32::Foundation::E_INVALIDARG.0 // i18n: not shown (a step's name)
    }

    /// The window has no picture to give now, for as long as that lasts: no refusal.
    fn no_size(&self) -> bool {
        self.step == NO_SIZE
    }
}

impl std::fmt::Display for NotMade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({:#010X}) {}", self.step, self.code, self.words)
    }
}

impl std::error::Error for NotMade {}

impl orbiters_core::app_log::Plain for NotMade {
    fn plain(&self) -> String {
        format!("{} ({:#010X})", self.step, self.code)
    }
}

impl From<NotMade> for String {
    fn from(e: NotMade) -> Self {
        e.to_string()
    }
}

impl Gpu {
    /// Returns the process-wide shared D3D11 device (recreating it transparently if the device was removed/reset).
    pub(in crate::overlay::orbit) fn new() -> Result<Self, NotMade> {
        let mut slot = SHARED_GPU.locked();
        if let Some(existing) = slot.as_ref() {
            // SAFETY: plain D3D11 health check on a live device.
            if unsafe { existing.0.device.GetDeviceRemovedReason() }.is_ok() {
                return Ok(existing.0.clone());
            }
            *slot = None;
        }
        let made = Self::create_fresh()?;
        *slot = Some(SharedGpu(made.clone()));
        Ok(made)
    }

    fn create_fresh() -> Result<Self, NotMade> {
        // Its captures' objects stay valid whichever threads join and leave the apartment meanwhile.
        crate::hold_the_mta();
        let text = NotMade::at;
        let (mut device, mut context): (Option<ID3D11Device>, Option<ID3D11DeviceContext>) = (None, None);
        // SAFETY: the outputs are valid.
        unsafe {
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| text("Direct3D", e))?;
        let (device, context) = (device.ok_or_else(|| NotMade::missing("no Direct3D device"))?, context.ok_or_else(|| NotMade::missing("no Direct3D context"))?); // i18n: not shown (logged by the caller, never drawn)
        // Enable D3D11 thread safety so Looker, DesktopGpuSheet, and desk_translate can share one device safely.
        if let Ok(mt) = device.cast::<ID3D11Multithread>() {
            // SAFETY: plain COM call enabling critical-section synchronization on the immediate context.
            unsafe {
                let _ = mt.SetMultithreadProtected(true);
            }
        }
        let dxgi: IDXGIDevice = device.cast().map_err(|e| text("DXGI", e))?;
        // SAFETY: the DXGI device is alive for the call.
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|d| d.cast())
            .map_err(|e| text("device", e))?;
        Ok(Self { device, context, winrt })
    }

    /// Clears the cached shared device after a device-lost/capture failure so the next caller recreates it cleanly.
    pub(super) fn reset_shared() {
        let mut slot = SHARED_GPU.locked();
        *slot = None;
    }

    /// Releases unused DXGI/driver staging and swap-chain backing memory back to the OS when idle.
    pub(in crate::overlay::orbit) fn trim(&self) {
        if let Ok(dxgi3) = self.device.cast::<IDXGIDevice3>() {
            // SAFETY: plain DXGI trim hint on a live device.
            unsafe { dxgi3.Trim() };
        }
    }
}

/// The box (left, top, right, bottom) of a part at `[x0, y0, width, height]` of the client area, which lies at `offset` in the frame,
/// when the whole of it is inside a frame of `frame` pixels; `None` otherwise (and on an overflow).
pub(in crate::overlay::orbit) fn source_box([x0, y0, width, height]: [u32; 4], offset: (u32, u32), frame: (u32, u32)) -> Option<[u32; 4]> {
    let left = x0.checked_add(offset.0)?;
    let top = y0.checked_add(offset.1)?;
    let right = left.checked_add(width)?;
    let bottom = top.checked_add(height)?;
    (width > 0 && height > 0 && right <= frame.0 && bottom <= frame.1).then_some([left, top, right, bottom])
}

/// Maps a staging texture for CPU read without holding the shared D3D11 multithread lock across GPU waits:
/// polls with `D3D11_MAP_FLAG_DO_NOT_WAIT` in 1 ms steps first so `DesktopGpuSheet` can present freely on the main thread.
pub(super) fn map_staging_read(context: &ID3D11DeviceContext, staging: &ID3D11Texture2D) -> Option<D3D11_MAPPED_SUBRESOURCE> {
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    for _ in 0..40 {
        // SAFETY: staging texture belongs to this device and is readable by the CPU.
        match unsafe { context.Map(staging, 0, D3D11_MAP_READ, D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32, Some(&mut mapped)) } {
            Ok(()) => return Some(mapped),
            Err(e) if e.code() == DXGI_ERROR_WAS_STILL_DRAWING => std::thread::sleep(Duration::from_millis(1)),
            Err(_) => return None,
        }
    }
    // SAFETY: fallback blocking wait if the GPU queue took > 40 ms.
    unsafe { context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)) }.ok()?;
    Some(mapped)
}

impl Capture {
    pub(super) fn new(window: HWND, gpu: &Gpu) -> Result<Self, NotMade> {
        let text = NotMade::at;
        let Gpu { device, context, winrt } = gpu.clone();
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| text("capture item", e))?; // i18n: not shown (logged, never drawn)
        // SAFETY: a window handle; asking for one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.map_err(|e| text("capture item", e))?; // i18n: not shown
        let size = item.Size().map_err(|e| text("size", e))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(NotMade::missing(NO_SIZE));
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).map_err(|e| text("frame pool", e))?; // i18n: not shown
        let session = pool.CreateCaptureSession(&item).map_err(|e| text("session", e))?;
        // No pointer in the picture, and Windows' yellow border off: this looks at the game, nobody is shown being recorded.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(|e| text("start", e))?;
        Ok(Self { device, context, pool, session, item, winrt, size: (size.Width, size.Height), staging: Vec::new(), buffers: Vec::new(), hand: Eye::default() })
    }

    /// The newest frame's look, for VRChat's `menus`, its `camera` panel or both: `None` when no new frame came.
    /// Batches every `CopySubresourceRegion` into a single GPU flush before mapping any staging texture so 9 camera
    /// parts incur 1 GPU sync instead of 9 sequential stalls.
    pub(super) fn look(&mut self, window: HWND, ask: &Ask, menus: bool, camera: bool) -> Option<Looked> {
        let Ask { client, looks, shown, open, .. } = *ask;
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let frame = newest?;
        let content = frame.ContentSize().ok()?;
        if (content.Width, content.Height) != self.size {
            // The window changed size: frames of the new one from now on.
            self.size = (content.Width, content.Height);
            let _ = self.pool.Recreate(&self.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content);
            return None;
        }
        let surface = frame.Surface().ok()?;
        let access: IDirect3DDxgiInterfaceAccess = surface.cast().ok()?;
        // SAFETY: the surface is a Direct3D 11 texture, as the pool was made for.
        let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.ok()?;
        // What the copies may read: the frame's texture, and of it what this frame holds (REL-3).
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame_size = (desc.Width.min(content.Width.max(0) as u32), desc.Height.min(content.Height.max(0) as u32));
        let (dx, dy) = client_in_frame(window);
        let made = frame.SystemRelativeTime().map_or(0, |t| t.Duration);
        let hand = ask.hand.and_then(|target| {
            let at = source_box([0, 0, client.x as u32, client.y as u32], (dx, dy), frame_size)?;
            Some((target, self.hand.look((&self.device, &self.context), &texture, at, target)?))
        });
        // Each part keeps its slot, and so its staging texture, whichever of them a look reads: the menus' two first, the camera's lines after them.
        let menu_parts = find_menu::parts(client, &looks);
        let camera_parts = detect::camera_parts(client);
        // The Quick Menu's top corner last: it says how tall that menu is ([`find_menu::taller`]), and where a window has no such place nothing else is lost.
        let corner = Some(find_menu::corner(client, &looks)).filter(|r| menus && r.width() >= 1.0 && r.height() >= 1.0);
        let parts: Vec<Option<egui::Rect>> =
            menu_parts.iter().map(|r| menus.then_some(*r)).chain(camera_parts.iter().map(|r| camera.then_some(*r))).chain([corner]).collect();
        if self.buffers.len() < parts.len() {
            self.buffers.resize_with(parts.len(), Vec::new);
            self.staging.resize_with(parts.len(), || None);
        }
        // Pass 1: validate every region and queue all CopySubresourceRegion commands in a single GPU batch.
        let mut queued: Vec<(usize, u32, u32, u32, u32, ID3D11Texture2D)> = Vec::with_capacity(parts.len());
        for (i, part) in parts.iter().enumerate() {
            let Some(part) = part else { continue };
            let (x0, y0) = (part.min.x.max(0.0) as u32, part.min.y.max(0.0) as u32);
            let (width, height) = (part.width().ceil() as u32, part.height().ceil() as u32);
            if width == 0 || height == 0 {
                return None;
            }
            let [left, top, right, bottom] = source_box([x0, y0, width, height], (dx, dy), frame_size)?;
            let staging = self.staging_for(i, width, height)?;
            let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
            // SAFETY: both textures belong to this device and share format; `region` is inside `frame_size`.
            unsafe {
                self.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region));
            }
            queued.push((i, x0, y0, width, height, staging));
        }
        if !queued.is_empty() {
            // SAFETY: plain flush so the GPU begins all queued copies immediately before we map.
            unsafe { self.context.Flush() };
        }
        // Pass 2: map each staging texture (non-blocking poll first) and copy out its bytes.
        let mut read: Vec<Option<ReadPart>> = vec![None; parts.len()];
        for (i, x0, y0, width, height, staging) in queued {
            let mapped = map_staging_read(&self.context, &staging)?;
            // SAFETY: mapped pointer is valid for `RowPitch * height` bytes until `Unmap`.
            unsafe {
                let pitch = mapped.RowPitch;
                let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * height) as usize);
                self.buffers[i].clear();
                self.buffers[i].extend_from_slice(bytes);
                self.context.Unmap(&staging, 0);
                read[i] = Some((x0, y0, width, height, pitch));
            }
        }
        let part = |i: usize| -> Option<Part<'_>> {
            let (x0, y0, width, height, stride) = read[i]?;
            Some(Part { x0, y0, width, height, stride, bgra: &self.buffers[i] })
        };
        let mut menu = if menus { Some(find_menu::look(&part(0)?, &part(1)?, client, &looks)) } else { None };
        if let Some(sight) = menu.as_mut().filter(|sight| sight.menu == Some(super::super::zones::Around::QuickMenu)) {
            sight.taller = part(parts.len() - 1).and_then(|corner| find_menu::taller(&corner, sight.place.unwrap_or(looks.quick_menu).frame(client)));
        }
        let camera = if camera {
            let from = menu_parts.len();
            let lines: Option<Vec<Part<'_>>> = (from..parts.len() - 1).map(part).collect();
            Some(detect::camera_look(&lines?, client, shown, open))
        } else {
            None
        };
        Some(Looked { menu, camera, hand, made })
    }

    /// The whole of the window's last picture that was looked at for the hand player's card, made smaller and grey.
    pub(super) fn small_picture(&mut self) -> Option<crate::hand_player::quad5::Luma> {
        self.hand.whole((&self.device, &self.context))
    }

    fn staging_for(&mut self, i: usize, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if let Some((t, w, h)) = &self.staging[i] {
            if *w == width && *h == height {
                return Some(t.clone());
            }
        }
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut staging: Option<ID3D11Texture2D> = None;
        // SAFETY: the description and the output are valid.
        unsafe { self.device.CreateTexture2D(&description, None, Some(&mut staging)) }.ok()?;
        let staging = staging?;
        self.staging[i] = Some((staging.clone(), width, height));
        Some(staging)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = &self.item;
    }
}

// --------------------------------------------------------------------------------------------- the looks, on a thread of their own

/// What the loop asks of the looks now: which window, which of VRChat's things to look for, and at what pace.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ask {
    pub(super) window: isize,
    /// VRChat's process: the window is asked again to be its own before its capture starts.
    pub(super) pid: u32,
    pub(super) client: Vec2,
    pub(super) menus: bool,
    pub(super) menu_every: Duration,
    /// Which places its menus are looked for in ([`detect::Watcher::looks_at`]).
    pub(super) looks: find_menu::Where,
    /// Counted up for a new capture of the same window: its frames stopped ([`detect::Watcher::starved`]).
    pub(super) capture: u32,
    pub(super) camera: bool,
    /// Where the camera's panel shows, and whether VRChat says its camera is open.
    pub(super) shown: Option<egui::Rect>,
    pub(super) open: bool,
    /// The hand player's card, looked for in every picture of the window.
    pub(super) hand: Option<Target>,
}

/// What a look found, and when its frame was read.
pub(super) struct Answer {
    pub(super) at: Instant,
    pub(super) menu: Option<detect::MenuSight>,
    pub(super) camera: Option<detect::CameraLook>,
    pub(super) hand: Option<(Target, Card)>,
    /// How long the look took, reading the frame's parts back from the GPU included.
    pub(super) took: Duration,
}

#[derive(Default)]
struct LookerState {
    ask: Option<Ask>,
    stop: bool,
}

/// Windows Graphics Capture and the looks at its frames, on a thread of their own (L-deskcam-glitch, 2026-11-15).
/// Driven by a `Condvar`: when nothing is asked (`ask == None`), immediately drops the WGC session/pool/staging
/// textures, trims DXGI, and blocks with 0 wakeups/s until asked again.
pub(super) struct Looker {
    state: Arc<(Mutex<LookerState>, Condvar)>,
    answers: std::sync::mpsc::Receiver<Answer>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Looker {
    pub(super) fn start() -> Self {
        let state = Arc::new((Mutex::new(LookerState::default()), Condvar::new()));
        let (tx, answers) = std::sync::mpsc::channel();
        let shared = state.clone();
        let thread = std::thread::Builder::new()
            .name("orbit-looks".into())
            .spawn(move || {
                // SAFETY: this thread's own WinRT apartment, for the capture made on it.
                unsafe {
                    let _ = RoInitialize(RO_INIT_MULTITHREADED);
                }
                let mut gpu: Option<Gpu> = None;
                let mut capture: Option<((isize, u32), Capture)> = None;
                let mut never = false;
                // The window refused as one that goes, since when, and whether it was said that it stays.
                let mut going: Option<(isize, Instant, bool)> = None;
                let (mut last_menu, mut last_camera) = (None::<Instant>, None::<Instant>);
                loop {
                    let ask = {
                        let (lock, cvar) = &*shared;
                        let mut guard = lock.locked();
                        loop {
                            if guard.stop {
                                return;
                            }
                            if let Some(a) = guard.ask.filter(|_| !never) {
                                break a;
                            }
                            // Nothing to look for: tear down WGC immediately and trim DXGI before sleeping.
                            if capture.take().is_some() {
                                if let Some(g) = gpu.as_ref() {
                                    g.trim();
                                }
                            }
                            guard = cvar.wait_locked(guard);
                        }
                    };
                    if capture.as_ref().is_none_or(|(of, _)| *of != (ask.window, ask.capture)) {
                        // The old window's capture ends before the new one starts.
                        drop(capture.take());
                        if gpu.is_none() {
                            gpu = Gpu::new().map_err(|e| log_warn!("capture: {e}", e = e)).ok();
                        }
                        let window = HWND(ask.window as *mut _);
                        let mut empty = false;
                        capture = gpu
                            .as_ref()
                            .filter(|_| is_vrchat_window(window, ask.pid))
                            .and_then(|g| {
                                Capture::new(window, g)
                                    .map_err(|e| {
                                        (never, empty) = (e.never(), e.no_size());
                                        if never { orbiters_core::log_info!("capture: this Windows gives no window's picture: {e}", e = e) } else if e.gone() { // i18n: not shown (the log)
                                            let now = Instant::now();
                                            match going.as_mut().filter(|g| g.0 == ask.window) {
                                                None => {
                                                    going = Some((ask.window, now, false));
                                                    orbiters_core::log_info!("capture: the window goes: {e}", e = e); // i18n: not shown (the log)
                                                }
                                                Some((_, since, said)) if !*said && !e.no_size() && now.duration_since(*since) >= GOES_WITHIN => {
                                                    *said = true;
                                                    log_warn!("capture: refused for {seconds} s: {e}", seconds = now.duration_since(*since).as_secs(), e = e); // i18n: not shown (the log)
                                                }
                                                Some(_) => {}
                                            }
                                        } else { log_warn!("capture: {e}", e = e) } // i18n: not shown (the log)
                                    })
                                    .ok()
                            })
                            .map(|c| ((ask.window, ask.capture), c));
                        // Nothing is wrong with the device: it is kept, and the same window looked at again in a while.
                        if capture.is_none() && empty {
                            let (lock, cvar) = &*shared;
                            let same = |s: &mut LookerState| !s.stop && s.ask.is_some_and(|a| a.window == ask.window);
                            drop(cvar.wait_timeout_while_locked(lock.locked(), NO_SIZE_EVERY, same));
                            continue;
                        }
                        // A device lost (a driver's update, say) is made again next time.
                        if capture.is_none() {
                            gpu = None;
                            Gpu::reset_shared();
                            let (lock, cvar) = &*shared;
                            let guard = lock.locked();
                            if !guard.stop {
                                let _ = cvar.wait_timeout(guard, Duration::from_millis(100));
                            }
                            continue;
                        }
                    }
                    let now = Instant::now();
                    let menus_wait = if ask.menus {
                        last_menu.map_or(Duration::ZERO, |t| ask.menu_every.saturating_sub(now.duration_since(t)))
                    } else {
                        Duration::MAX
                    };
                    let camera_wait = if ask.camera {
                        last_camera.map_or(Duration::ZERO, |t| detect::CAMERA_LOOK_EVERY.saturating_sub(now.duration_since(t)))
                    } else {
                        Duration::MAX
                    };
                    let menus = ask.menus && menus_wait.is_zero();
                    let camera = ask.camera && camera_wait.is_zero();
                    if !menus && !camera && ask.hand.is_none() {
                        let wait = menus_wait.min(camera_wait).min(Duration::from_millis(200));
                        let (lock, cvar) = &*shared;
                        let guard = lock.locked();
                        if !guard.stop && guard.ask == Some(ask) {
                            let _ = cvar.wait_timeout(guard, wait);
                        }
                        continue;
                    }
                    let Some((_, c)) = capture.as_mut() else { continue };
                    let began = Instant::now();
                    let looked = c.look(HWND(ask.window as *mut _), &ask, menus, camera);
                    crate::perf::elsewhere(crate::perf::Part::Capture, began.elapsed());
                    let Some(looked) = looked else {
                        // The card is followed at the window's own pace: a wait on the condvar may last a whole refresh, this does not.
                        if ask.hand.is_some() {
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                        // No new frame yet: wait briefly on the condvar so a stop/ask-change wakes immediately.
                        let (lock, cvar) = &*shared;
                        let guard = lock.locked();
                        if !guard.stop && guard.ask == Some(ask) {
                            let _ = cvar.wait_timeout(guard, Duration::from_millis(4));
                        }
                        continue;
                    };
                    if menus {
                        last_menu = Some(now);
                    }
                    if camera {
                        last_camera = Some(now);
                    }
                    // (a picture of the window without the card says nothing, and comes many times a second)
                    if looked.menu.is_none() && looked.camera.is_none() && looked.hand.is_none() {
                        continue;
                    }
                    if tx.send(Answer { at: now, menu: looked.menu, camera: looked.camera, hand: looked.hand, took: now.elapsed() }).is_err() {
                        break;
                    }
                }
            })
            .ok();
        Self { state, answers, thread }
    }

    /// What to look for from now on; `None`: nothing, and the capture goes immediately.
    pub(super) fn ask(&self, ask: Option<Ask>) {
        let (lock, cvar) = &*self.state;
        let mut guard = lock.locked();
        if guard.ask != ask {
            guard.ask = ask;
            cvar.notify_one();
        }
    }

    /// What was found since the last call, in order.
    pub(super) fn answers(&self) -> Vec<Answer> {
        self.answers.try_iter().collect()
    }
}

impl Drop for Looker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        {
            let mut guard = lock.locked();
            guard.stop = true;
            guard.ask = None;
            cvar.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Where the client area's corner is in the frames of Windows Graphics Capture (the window's visual bounds).
pub(in crate::overlay::orbit) fn client_in_frame(window: HWND) -> (u32, u32) {
    let (mut corner, mut bounds) = (POINT::default(), RECT::default());
    // SAFETY: the outputs and their sizes are passed; a window gone only fails.
    let known = unsafe {
        ClientToScreen(window, &mut corner).as_bool()
            && DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut bounds as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32).is_ok()
    };
    if known {
        ((corner.x - bounds.left).max(0) as u32, (corner.y - bounds.top).max(0) as u32)
    } else {
        (0, 0)
    }
}
