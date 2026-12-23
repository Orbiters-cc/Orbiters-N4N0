//! Windows' own part of the desktop's translation ([`super`]): VRChat's window through Windows Graphics Capture and Direct3D 11, a translation's window, the screen's clock.
//! A Mac's is [`super`]'s `mac.rs`, with the same names.

use super::{Surface, FOLLOW_SLOTS, SMALL};
use crate::overlay::orbit::desktop::{client_in_frame, source_box};
pub(super) use crate::overlay::orbit::desktop::{Gpu, PanelWindow};
use orbiters_core::app_log::OrLog as _;
use orbiters_translate::follow::Gray;
use std::time::Duration;
use windows::core::Interface;
use windows::Graphics::Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession};
use windows::Graphics::DirectX::DirectXPixelFormat;
pub use windows::Win32::Foundation::HWND as WindowId;
pub(super) use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11ShaderResourceView, ID3D11Texture2D, D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_RESOURCE_MISC_GENERATE_MIPS,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// The mouse tells the view's turn before the frames do ([`crate::overlay::orbit::desk_mouse`]).
pub(super) const MOUSE_TELLS: bool = true;

/// The window of handle `raw`, when it still is VRChat's (process `pid`): a closed window's handle may be another program's now (verify-r15).
pub(super) fn vrchat_window(raw: isize, pid: u32) -> Option<HWND> {
    let window = HWND(raw as *mut _);
    crate::overlay::orbit::desktop::is_vrchat_window(window, pid).then_some(window)
}

pub(super) fn in_front(window: HWND) -> bool {
    // SAFETY: a plain query.
    unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == window }
}

/// (The follower runs as every thread does.)
pub(super) fn follower_first() {}

/// The follower has a new view: the loop here waits on the screen's refresh and the mouse, not on it.
pub(super) fn wake() {}

/// Translation is turned on.
pub(super) fn begins() {}

/// (Windows asks nobody before a window is captured.)
pub(super) fn readable() -> bool {
    true
}

// --------------------------------------------------------------------------------------------- VRChat's window, captured

/// Windows Graphics Capture of VRChat's window, for the reading thread: a whole look, or its patches. Frames stay on the graphics card; only what is read comes
/// back.
pub(super) struct Grab {
    gpu: Gpu,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    size: (i32, i32),
    pub(super) window: isize,
    /// The newest frame, kept until a newer one comes: patches and looks read the same frame when nothing moved.
    pub(super) frame: Option<ID3D11Texture2D>,
    /// The last [`Grab::newest`] took a new frame.
    pub(super) fresh: bool,
    /// When the kept frame was taken: seconds of the performance counter ([`timing::seconds`]).
    pub(super) time: f64,
    /// Where the part read lies in the client area (VRChat's camera panel's picture, batch 1206; the client area's corner otherwise): every part asked for is
    /// in that part's pixels.
    pub(super) offset: [u32; 2],
    staging: Vec<Option<(ID3D11Texture2D, u32, u32)>>,
    /// The client area made [`SMALL`] times smaller on the graphics card ([`Grab::small`]): a texture with its mipmaps and its view, for a client area of the
    /// size kept; `None` until asked, or when the card cannot make mipmaps of it (the client area is then read whole and made smaller here).
    mips: Option<(ID3D11Texture2D, ID3D11ShaderResourceView, [u32; 2])>,
    mips_failed: bool,
}

impl Grab {
    pub(super) fn new(window: HWND, gpu: &Gpu) -> Result<Self, String> {
        let text = |what: &str, e: windows::core::Error| format!("{what}: {}", e.message());
        let interop = windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(|e| text("capture item", e))?; // i18n: not shown (logged, never drawn)
        // SAFETY: a window handle; asking for one that is gone only fails.
        let item: GraphicsCaptureItem = unsafe { interop.CreateForWindow(window) }.map_err(|e| text("capture item", e))?; // i18n: not shown (logged, never drawn)
        let size = item.Size().map_err(|e| text("size", e))?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, size).map_err(|e| text("frame pool", e))?; // i18n: not shown (logged, never drawn)
        let session = pool.CreateCaptureSession(&item).map_err(|e| text("session", e))?;
        // No pointer in the picture, and no yellow border: nobody is being recorded, the game's text is read.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture().map_err(|e| text("start", e))?;
        Ok(Self { gpu: gpu.clone(), pool, session, _item: item, size: (size.Width, size.Height), window: window.0 as isize, frame: None, fresh: false, time: 0.0, offset: [0, 0], staging: Vec::new(), mips: None, mips_failed: false })
    }

    /// The newest frame since the last call, kept; `false` when the window changed size (frames of its new size come next).
    pub(super) fn newest(&mut self) -> bool {
        self.fresh = false;
        let mut newest = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            newest = Some(frame);
        }
        let Some(frame) = newest else { return true };
        let Ok(content) = frame.ContentSize() else { return true };
        if (content.Width, content.Height) != self.size {
            self.size = (content.Width, content.Height);
            let _ = self.pool.Recreate(&self.gpu.winrt, DirectXPixelFormat::B8G8R8A8UIntNormalized, 2, content);
            self.frame = None;
            return false;
        }
        let texture = frame.Surface().ok().and_then(|s| s.cast::<IDirect3DDxgiInterfaceAccess>().ok()).and_then(|a| {
            // SAFETY: the surface is a Direct3D 11 texture, as the pool was made for.
            unsafe { a.GetInterface::<ID3D11Texture2D>() }.ok()
        });
        if texture.is_some() {
            self.frame = texture;
            self.fresh = true;
            // The frame's time, on the performance counter's clock in 100 ns steps.
            self.time = frame.SystemRelativeTime().map_or_else(|_| timing::seconds(), |t| t.Duration as f64 / 1e7);
        }
        true
    }

    /// Where the part read lies in the frame: the client area's place in it, and the part's in that.
    fn origin(&self) -> (u32, u32) {
        let (dx, dy) = client_in_frame(HWND(self.window as *mut _));
        (dx + self.offset[0], dy + self.offset[1])
    }

    fn staging_for(&mut self, i: usize, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if self.staging.len() <= i {
            self.staging.resize_with(i + 1, || None);
        }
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
        unsafe { self.gpu.device.CreateTexture2D(&description, None, Some(&mut staging)) }.ok()?;
        let staging = staging?;
        self.staging[i] = Some((staging.clone(), width, height));
        Some(staging)
    }

    /// The part `[x, y, w, h]` of the client area of the kept frame, into `out` as BGRA rows of the returned stride. `None` when there is no frame, or the part
    /// is not wholly inside it (a frame of the window's older size).
    pub(super) fn read(&mut self, slot: usize, part: [u32; 4], out: &mut Vec<u8>) -> Option<u32> {
        let texture = self.frame.clone()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let [left, top, right, bottom] = source_box(part, self.origin(), frame)?;
        let staging = self.staging_for(slot, part[2], part[3])?;
        let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: both textures are this device's, of one format; the box lies inside the frame (`source_box`); the mapping is read within its pitch and height
        // and unmapped at once.
        unsafe {
            self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region));
            self.gpu.context.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let pitch = mapped.RowPitch;
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * part[3]) as usize);
            out.clear();
            out.extend_from_slice(bytes);
            self.gpu.context.Unmap(&staging, 0);
            Some(pitch)
        }
    }

    /// Parts of the client area of the kept frame (`[x, y, w, h]`), in grey: all copied first, then each read, so the graphics card does them together. A part
    /// not wholly in the frame is `None`.
    pub(super) fn read_many(&mut self, parts: &[[u32; 4]]) -> Vec<Option<Gray>> {
        let Some(texture) = self.frame.clone() else { return vec![None; parts.len()] };
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let offset = self.origin();
        let copied: Vec<Option<ID3D11Texture2D>> = parts
            .iter()
            .enumerate()
            .map(|(i, part)| {
                let [left, top, right, bottom] = source_box(*part, offset, frame)?;
                let staging = self.staging_for(FOLLOW_SLOTS + i, part[2], part[3])?;
                let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
                // SAFETY: both textures are this device's, of one format; the box lies inside the frame (`source_box`).
                unsafe { self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &texture, 0, Some(&region)) };
                Some(staging)
            })
            .collect();
        parts.iter().zip(copied).map(|(part, staging)| self.mapped(&staging?, [part[2], part[3]])).collect()
    }

    /// A staging texture's `size` pixels, in grey.
    fn mapped(&self, staging: &ID3D11Texture2D, size: [u32; 2]) -> Option<Gray> {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: the texture is a staging one of at least `size`; the mapping is read within its pitch and height and unmapped at once.
        unsafe {
            self.gpu.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped)).ok()?;
            let pitch = mapped.RowPitch;
            let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, (pitch * size[1]) as usize);
            let gray = Gray::from_bgra(bytes, pitch, size[0], size[1]);
            self.gpu.context.Unmap(staging, 0);
            Some(gray)
        }
    }

    /// The client area of the kept frame ([`SMALL`] times smaller, in grey): what the view's turn is measured on. The graphics card makes it (mipmaps: each
    /// pixel the mean of the ones it covers), so a sixteenth of the frame comes back.
    pub(super) fn small(&mut self, client: [u32; 2]) -> Option<Gray> {
        let texture = self.frame.clone()?;
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: a plain read of the texture's description into a local.
        unsafe { texture.GetDesc(&mut desc) };
        let frame = (desc.Width.min(self.size.0.max(0) as u32), desc.Height.min(self.size.1.max(0) as u32));
        let [left, top, right, bottom] = source_box([0, 0, client[0], client[1]], self.origin(), frame)?;
        let small = [client[0] / SMALL, client[1] / SMALL];
        if small[0] < 16 || small[1] < 16 {
            return None;
        }
        if self.mips.as_ref().is_none_or(|m| m.2 != client) && !self.mips_failed {
            self.mips = self.made_mips(client);
            self.mips_failed = self.mips.is_none();
            if self.mips_failed {
                log_warn!("desk translate follow: no mipmaps here, the frame is made smaller by the processor"); // i18n: not shown (a log's line)
            }
        }
        let Some((mips, view, _)) = self.mips.clone() else {
            // Read whole and made smaller here.
            let mut bgra = Vec::new();
            let stride = self.read(0, [0, 0, client[0], client[1]], &mut bgra)?;
            let mut g = Gray::from_bgra(&bgra, stride, client[0], client[1]);
            let mut k = 1;
            while k < SMALL {
                g = g.half();
                k *= 2;
            }
            return Some(g);
        };
        let level = SMALL.trailing_zeros();
        let staging = self.staging_for(FOLLOW_SLOTS - 1, small[0], small[1])?;
        let region = D3D11_BOX { left, top, front: 0, right, bottom, back: 1 };
        let small_box = D3D11_BOX { left: 0, top: 0, front: 0, right: small[0], bottom: small[1], back: 1 };
        // SAFETY: the textures are this device's, of one format; the box lies inside the frame (`source_box`) and the mipmaps' first level is the client
        // area's size; the level copied out is at least `small` (mipmap sizes are rounded down).
        unsafe {
            self.gpu.context.CopySubresourceRegion(&mips, 0, 0, 0, 0, &texture, 0, Some(&region));
            self.gpu.context.GenerateMips(&view);
            self.gpu.context.CopySubresourceRegion(&staging, 0, 0, 0, 0, &mips, level, Some(&small_box));
        }
        self.mapped(&staging, small)
    }

    /// A texture of `client` pixels with its mipmaps down to [`SMALL`] times smaller, and the view the card makes them through.
    fn made_mips(&self, client: [u32; 2]) -> Option<(ID3D11Texture2D, ID3D11ShaderResourceView, [u32; 2])> {
        let description = D3D11_TEXTURE2D_DESC {
            Width: client[0],
            Height: client[1],
            MipLevels: SMALL.trailing_zeros() + 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        // SAFETY: the description and the output are valid.
        unsafe { self.gpu.device.CreateTexture2D(&description, None, Some(&mut texture)) }.ok()?;
        let texture = texture?;
        let mut view: Option<ID3D11ShaderResourceView> = None;
        // SAFETY: a view of all of the texture's levels (no description), into a local.
        unsafe { self.gpu.device.CreateShaderResourceView(&texture, None, Some(&mut view)) }.ok()?;
        Some((texture, view?, client))
    }

    /// Nothing new, or not due: asked again after `long`.
    pub(super) fn rest(&self, long: Duration) {
        std::thread::sleep(long);
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

// --------------------------------------------------------------------------------------------- a translation's window

impl Surface for PanelWindow {
    fn made(px: [u32; 2]) -> Option<Self> {
        PanelWindow::new(px[0], px[1], false).map_err(|e| log_warn!("translation window: {e}", e = e)).ok() // i18n: not shown (a log's line)
    }
    fn show(&mut self, premultiplied: &[u8]) {
        let [w, h] = self.size();
        self.picture(premultiplied, [0, 0, w, h]);
    }
    fn px(&self) -> [u32; 2] {
        self.size()
    }
    fn put(&mut self, at: POINT, alpha: u8) {
        self.place_if_changed(at, alpha);
    }
    fn put_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) {
        self.place_if_changed_clipped(at, src, size, alpha);
    }
    fn take_down(&mut self) {
        self.hide();
    }
}

// --------------------------------------------------------------------------------------------- the clock

/// The screen's clock: the performance counter, in seconds (Windows Graphics Capture's frames are stamped on it), and when what is given to Windows now shows.
pub(crate) mod timing {
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

    fn frequency() -> f64 {
        let mut f = 0i64;
        // SAFETY: a plain query into a local.
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1) as f64
    }

    /// Now, seconds of the performance counter.
    pub(crate) fn seconds() -> f64 {
        let mut c = 0i64;
        // SAFETY: a plain query into a local.
        let _ = unsafe { QueryPerformanceCounter(&mut c) };
        c as f64 / frequency()
    }

    /// The next refresh of the screen far enough from now for a window moved now to be in it (Windows composes the desktop at each), seconds of the counter;
    /// 8 ms from now when Windows does not say.
    pub(crate) fn shows_at() -> f64 {
        let now = seconds();
        let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        // SAFETY: the structure is ours, of its size; no window is named (the whole desktop's timing).
        let known = unsafe { DwmGetCompositionTimingInfo(windows::Win32::Foundation::HWND::default(), &mut info) }.is_ok();
        if !known || info.qpcRefreshPeriod == 0 {
            return now + 0.008;
        }
        let f = frequency();
        let (vblank, period) = (info.qpcVBlank as f64 / f, info.qpcRefreshPeriod as f64 / f);
        if !(0.002..0.1).contains(&period) {
            return now + 0.008;
        }
        next_refresh(now, vblank, period)
    }

    /// The first refresh (every `period` from the one at `vblank`) after the next 2 ms from `now`: moved within them (the rest of
    /// this turn), a window shows at that one.
    pub(crate) fn next_refresh(now: f64, vblank: f64, period: f64) -> f64 {
        let k = ((now + 0.002 - vblank) / period).ceil().max(0.0);
        vblank + k * period
    }
}
