//! Layered Win32 overlay windows (`PanelWindow`), hardware-composited `DesktopGpuSheet`, panel window manager (`Windows`),
//! custom accent cursor (`cursor`), and Z-order stacking (`stack`).

use super::capture::Gpu;
use super::super::desk_shared;
use super::super::zones::{Around, Zone};
use super::super::{Panel, Panels};
use crate::state::Snapshot;
use egui::Pos2;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClassNameW, GetCursorPos, GetWindowThreadProcessId, IsIconic, LoadCursorW,
    RegisterClassW, SetWindowDisplayAffinity, SetWindowPos, ShowWindow, UpdateLayeredWindow, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE,
    SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SW_HIDE, ULW_ALPHA, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

thread_local! {
    /// Where on the screen the pointer was as the last press came.
    static PRESSED_AT: std::cell::Cell<(i32, i32)> = const { std::cell::Cell::new((0, 0)) };
    /// What the panels' windows heard: a button going down or up, and which window.
    pub(super) static MOUSE: RefCell<Vec<(bool, isize)>> = const { RefCell::new(Vec::new()) };
    /// Whether newly created overlay `PanelWindow`s start excluded from Windows Graphics Capture (`WDA_EXCLUDEFROMCAPTURE`).
    pub(super) static EXCLUDE_OVERLAYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn pressed_at() -> (i32, i32) {
    PRESSED_AT.get()
}

/// Fast check to skip draining `MOUSE` across 9 card/widget buckets when no clicks arrived this turn.
pub(super) fn mouse_has_events() -> bool {
    MOUSE.with(|m| !m.borrow().is_empty())
}

/// Extracts click edges belonging to windows matching `owns` while leaving all others queued.
pub(super) fn drain_clicks(owns: impl Fn(isize) -> bool) -> Vec<bool> {
    MOUSE.with(|m| {
        let mut m = m.borrow_mut();
        if m.is_empty() {
            return Vec::new();
        }
        let (mine, rest): (Vec<_>, Vec<_>) = m.drain(..).partition(|(_, h)| owns(*h));
        *m = rest;
        mine.into_iter().map(|(down, _)| down).collect()
    })
}

/// What this thread's panel windows heard since the last call: a button going down or up, and which window
/// ([`PanelWindow::id`]).
pub(crate) fn take_presses() -> Vec<(bool, isize)> {
    MOUSE.with(|m| std::mem::take(&mut *m.borrow_mut()))
}

/// The mouse wheel's movement since last read, in Windows' units (120 a notch): from our windows' messages, or the pointer's hook.
pub(super) static WHEEL: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

/// Whether a window of ours made now starts out of captures: a window video records ([`EXCLUDE_OVERLAYS`]).
pub(in crate::overlay::orbit) fn exclude_overlays_now() -> bool {
    EXCLUDE_OVERLAYS.with(|c| c.get())
}

/// Records mouse wheel deltas forwarded from the DirectComposition sheet window procedure.
pub(in crate::overlay::orbit) fn record_wheel(delta: i32) {
    WHEEL.fetch_add(delta, std::sync::atomic::Ordering::Relaxed);
}

/// Records mouse button edges forwarded from the DirectComposition sheet window procedure.
pub(in crate::overlay::orbit) fn record_mouse(down: bool, hwnd: isize) {
    MOUSE.with(|m| m.borrow_mut().push((down, hwnd)));
}

/// Places a DirectComposition window in this thread's overlay Z-order layer.
pub(in crate::overlay::orbit) fn lay_hwnd(hwnd: HWND) {
    stack::lay(hwnd);
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // Over ours, the pointer VRChat shows on the desktop, in the accent chosen (REQUEST15 item 5); Windows' arrow until it is made.
        windows::Win32::UI::WindowsAndMessaging::WM_SETCURSOR
            if (lparam.0 & 0xffff) as u32 == windows::Win32::UI::WindowsAndMessaging::HTCLIENT && cursor::current().is_some() =>
        {
            // SAFETY: a cursor made by `cursor::follow`, never destroyed while the process lives.
            unsafe { windows::Win32::UI::WindowsAndMessaging::SetCursor(cursor::current()) };
            LRESULT(1)
        }
        windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL => {
            WHEEL.fetch_add(((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32, std::sync::atomic::Ordering::Relaxed);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            MOUSE.with(|m| m.borrow_mut().push((true, hwnd.0 as isize)));
            PRESSED_AT.set(super::input::cursor_at());
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            MOUSE.with(|m| m.borrow_mut().push((false, hwnd.0 as isize)));
            LRESULT(0)
        }
        // SAFETY: what the system passed on.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn class() -> windows::core::PCWSTR {
    let name = w!("OrbitersOrbitPanel");
    // SAFETY: registered once per process; a second time only fails.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let class = WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module.into(), lpszClassName: name, hCursor: cursor, ..Default::default() };
        RegisterClassW(&class);
    }
    name
}

/// A window of a panel: premultiplied pixels with per-pixel alpha, moved and faded without a new picture. `clicks` false lets them through (our pointer).
/// (Also the window process's card "Orbiters - N4N0 will minimize to save memory", `crate::window_rest::card`.)
pub(crate) struct PanelWindow {
    pub(super) hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    pub(super) bits: *mut u8,
    pub(super) size: SIZE,
    pub(super) shown: bool,
    pub(super) at: POINT,
    /// Source offset and visible sub-rectangle inside the DIB bitmap (`place_clipped` clips covers cleanly at window edges).
    pub(super) src: POINT,
    pub(super) visible_size: SIZE,
    pub(super) alpha: u8,
    /// New pixels are in its bitmap, not yet on the screen: `UpdateLayeredWindow` is what shows them, moved or not.
    pub(super) stale: bool,
    /// The bitmap the device context held before ours, put back before ours is deleted.
    first_bitmap: windows::Win32::Graphics::Gdi::HGDIOBJ,
    /// Its painted pixels take the mouse from what is under them (no `WS_EX_TRANSPARENT`).
    pub(super) catches: bool,
    /// Currently excluded from screen/window capture via `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`.
    excluded: std::cell::Cell<bool>,
}

/// Intersects a requested source sub-rectangle `(src, size)` with a DIB bitmap of `full` pixels.
/// Returns `None` when the intersection is empty or out of bounds so the caller hides the window
/// instead of clamping to a stray 1x1 pixel.
pub(crate) fn intersect_dib_rect(full: [u32; 2], src: [u32; 2], size: [u32; 2]) -> Option<([u32; 2], [u32; 2])> {
    if full[0] == 0 || full[1] == 0 || size[0] == 0 || size[1] == 0 {
        return None;
    }
    if src[0] >= full[0] || src[1] >= full[1] {
        return None;
    }
    let vw = size[0].min(full[0] - src[0]);
    let vh = size[1].min(full[1] - src[1]);
    if vw == 0 || vh == 0 {
        return None;
    }
    Some((src, [vw, vh]))
}

impl PanelWindow {
    /// What tells its presses from other windows' ([`take_presses`]).
    pub(crate) fn id(&self) -> isize {
        self.hwnd.0 as isize
    }

    /// Excludes this overlay window from Windows Graphics Capture while desktop window recording runs,
    /// keeping it fully visible to the user on screen, and restores `WDA_NONE` afterwards.
    pub(crate) fn set_exclude_from_capture(&self, exclude: bool) {
        if self.excluded.get() == exclude {
            return;
        }
        let affinity = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: live window owned by this thread; best-effort on older Windows versions.
        if unsafe { SetWindowDisplayAffinity(self.hwnd, affinity) }.is_ok() {
            self.excluded.set(exclude);
        }
    }

    /// Whether its painted pixels take the mouse from what is under them, from now on: with `false` every pixel of it lets the mouse through, as if it were not there.
    pub(super) fn catch_mouse(&mut self, on: bool) {
        if self.catches == on {
            return;
        }
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE};
        // SAFETY: a live window of this thread; only its extended style's one bit changes, which Windows' hit testing reads as it goes.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            let _ = SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if on { style & !transparent } else { style | transparent });
        }
        self.catches = on;
    }

    pub(crate) fn new(width: u32, height: u32, clicks: bool) -> anyhow::Result<Self> {
        let extra = if clicks { Default::default() } else { WS_EX_TRANSPARENT };
        // SAFETY: plain Win32 calls; every handle made here is released on drop.
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
                class(),
                w!("Orbiters"),
                WS_POPUP,
                0,
                0,
                width as i32,
                height as i32,
                None,
                None,
                None,
                None,
            )?;
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let header = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let bmi = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bitmap = match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(b) => b,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(hwnd);
                    return Err(e.into());
                }
            };
            let first_bitmap = SelectObject(dc, bitmap.into());
            let excluded = EXCLUDE_OVERLAYS.with(|c| c.get()) && SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE).is_ok();
            let size = SIZE { cx: width as i32, cy: height as i32 };
            Ok(Self {
                hwnd,
                dc,
                bitmap,
                bits: bits.cast(),
                size,
                shown: false,
                at: POINT::default(),
                src: POINT::default(),
                visible_size: size,
                alpha: 0,
                stale: true,
                first_bitmap,
                catches: clicks,
                excluded: std::cell::Cell::new(excluded),
            })
        }
    }

    /// New pixels in the part `changed` (x0, y0, x1, y1) of premultiplied RGBA of the window's size.
    pub(crate) fn picture(&mut self, rgba: &[u8], changed: [u32; 4]) {
        let (w, h) = (self.size.cx as usize, self.size.cy as usize);
        if rgba.len() < w * h * 4 {
            return;
        }
        self.stale = true;
        // SAFETY: the DIB section holds w x h 32-bit pixels for as long as the window lives.
        let out = unsafe { std::slice::from_raw_parts_mut(self.bits, w * h * 4) };
        for y in changed[1] as usize..(changed[3] as usize).min(h) {
            let (a, b) = ((y * w + changed[0] as usize) * 4, (y * w + (changed[2] as usize).min(w)) * 4);
            for (o, i) in out[a..b].chunks_exact_mut(4).zip(rgba[a..b].chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = i[3];
            }
        }
    }

    /// Puts the window where it goes, at this alpha, and shows it: above everything while VRChat has the keyboard (VRChat's a window among others, and what it has
    /// it may come above again), right above VRChat's window while another program has it ([`stack`]).
    pub(crate) fn place(&mut self, at: POINT, alpha: u8) {
        self.place_clipped(at, [0, 0], [self.size.cx.max(0) as u32, self.size.cy.max(0) as u32], alpha);
    }

    /// Places a clipped sub-rectangle (`src` offset and `size` pixels inside this window's DIB bitmap) at screen
    /// position `at`, so covers clip cleanly at VRChat's client edges with zero bitmap reallocation.
    /// Hides the window if the requested source region is empty or lies outside the DIB.
    pub(crate) fn place_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) {
        let full = [self.size.cx.max(0) as u32, self.size.cy.max(0) as u32];
        let Some(([sx, sy], [vw, vh])) = intersect_dib_rect(full, src, size) else {
            self.hide();
            return;
        };
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: AC_SRC_ALPHA as u8 };
        let origin = POINT { x: sx as i32, y: sy as i32 };
        let vis = SIZE { cx: vw as i32, cy: vh as i32 };
        // SAFETY: live handles; the structures outlive the call; `origin + vis` lies inside the DIB section.
        crate::perf::uploaded(u64::from(vw) * u64::from(vh));
        unsafe {
            let screen = GetDC(None);
            let updated = UpdateLayeredWindow(self.hwnd, Some(screen), Some(&at), Some(&vis), Some(self.dc), Some(&origin), COLORREF(0), Some(&blend), ULW_ALPHA);
            ReleaseDC(None, screen);
            if let Err(e) = updated {
                log_warn!("panel window: its picture was refused ({e}), it stays hidden", e = e); // i18n: not shown (a log's line)
                if self.shown {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                    self.shown = false;
                }
                self.stale = true;
                return;
            }
            if !self.shown {
                use windows::Win32::UI::WindowsAndMessaging::{SWP_NOMOVE, SWP_NOZORDER, SWP_SHOWWINDOW};
                stack::lay(self.hwnd);
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
            }
        }
        self.shown = true;
        self.at = at;
        self.src = origin;
        self.visible_size = vis;
        self.alpha = alpha;
        self.stale = false;
    }

    /// [`PanelWindow::place`] only when something changed: new pixels, not shown, moved or another alpha. A translation at rest is not given to Windows
    /// again every turn (verify-r15). Says whether it was.
    pub(crate) fn place_if_changed(&mut self, at: POINT, alpha: u8) -> bool {
        self.place_if_changed_clipped(at, [0, 0], [self.size.cx.max(0) as u32, self.size.cy.max(0) as u32], alpha)
    }

    /// [`PanelWindow::place_clipped`] only when pixels, position, clip rect, or alpha changed.
    pub(crate) fn place_if_changed_clipped(&mut self, at: POINT, src: [u32; 2], size: [u32; 2], alpha: u8) -> bool {
        let full = [self.size.cx.max(0) as u32, self.size.cy.max(0) as u32];
        let Some(([sx, sy], [vw, vh])) = intersect_dib_rect(full, src, size) else {
            let was = self.shown;
            self.hide();
            return was;
        };
        let origin = POINT { x: sx as i32, y: sy as i32 };
        let vis = SIZE { cx: vw as i32, cy: vh as i32 };
        if self.stale || !self.shown || self.at != at || self.src != origin || self.visible_size != vis || self.alpha != alpha {
            self.place_clipped(at, [sx, sy], [vw, vh], alpha);
            return true;
        }
        false
    }

    /// Its picture is on the screen: Windows took the last one and the window is visible (`crate::window_rest::card`).
    pub(crate) fn presented(&self) -> bool {
        // SAFETY: a plain query on a live window.
        self.shown && !self.stale && unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.hwnd) }.as_bool()
    }

    /// Above every other window of ours, in the layer this thread's windows lie in now ([`stack`]).
    pub(crate) fn raise(&self) {
        stack::lay(self.hwnd);
    }

    /// Its pixels as Windows has them: premultiplied BGRA rows of its width, from the top.
    pub(crate) fn bgra(&self) -> &[u8] {
        let (w, h) = (self.size.cx.max(0) as usize, self.size.cy.max(0) as usize);
        // SAFETY: the DIB section holds w x h 32-bit pixels for as long as the window lives.
        unsafe { std::slice::from_raw_parts(self.bits, w * h * 4) }
    }

    /// Its size in pixels.
    pub(crate) fn size(&self) -> [u32; 2] {
        [self.size.cx.max(0) as u32, self.size.cy.max(0) as u32]
    }

    pub(crate) fn hide(&mut self) {
        if self.shown {
            // SAFETY: a live window.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.shown = false;
        }
    }
}

impl Drop for PanelWindow {
    fn drop(&mut self) {
        // SAFETY: made in `new`, released once.
        unsafe {
            SelectObject(self.dc, self.first_bitmap);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Hardware-composited D3D11 + DirectComposition surface for the scrolling sheet (`Zone::Takeover`).
pub(in crate::overlay::orbit) struct DesktopGpuSheet {
    gpu: Gpu,
    dcomp: super::super::dcomp::DCompDevice,
    renderer: super::super::gpu_sheet::GpuSheetRenderer,
    window: Option<super::super::dcomp::DCompWindow>,
}

impl DesktopGpuSheet {
    pub(in crate::overlay::orbit) fn new() -> Result<Self, String> {
        let gpu = Gpu::new()?;
        let dcomp = super::super::dcomp::DCompDevice::new(&gpu.device)?;
        let renderer = super::super::gpu_sheet::GpuSheetRenderer::new(gpu.device.clone(), gpu.context.clone())?;
        Ok(Self { gpu, dcomp, renderer, window: None })
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(in crate::overlay::orbit) fn with_gpu(gpu: Gpu) -> Result<Self, String> {
        let dcomp = super::super::dcomp::DCompDevice::new(&gpu.device)?;
        let renderer = super::super::gpu_sheet::GpuSheetRenderer::new(gpu.device.clone(), gpu.context.clone())?;
        Ok(Self { gpu, dcomp, renderer, window: None })
    }

    /// Releases every GPU texture, render target, vertex/index buffer, and swapchain, then trims DXGI.
    /// Must be paired with `panels.evict_idle_caches` + `panels.stage.canvas.mark_gpu_behind()` so egui
    /// re-uploads textures cleanly on the next open.
    pub(in crate::overlay::orbit) fn evict_all(&mut self) {
        self.hide_and_clear();
        self.renderer.clear_all_textures();
        self.gpu.trim();
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(in crate::overlay::orbit) fn clear_all_textures(&mut self) {
        self.evict_all();
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(in crate::overlay::orbit) fn renderer_mut(&mut self) -> &mut super::super::gpu_sheet::GpuSheetRenderer {
        &mut self.renderer
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(in crate::overlay::orbit) fn render_composed_vr_style(
        &mut self,
        back_px: [u32; 2],
        compose_top: u32,
        clicks: bool,
    ) -> Result<(), String> {
        self.ensure_window(back_px[0], back_px[1], clicks)?;
        let backbuf = self.window.as_ref().unwrap().backbuffer()?;
        self.renderer.compose_vr_sheet(&backbuf, compose_top)?;
        self.present_sheet()?;
        Ok(())
    }

    #[cfg_attr(not(any(feature = "scroll-bench", feature = "ram-study")), allow(dead_code))]
    pub(in crate::overlay::orbit) fn device(&self) -> &ID3D11Device {
        &self.gpu.device
    }

    #[cfg_attr(not(any(feature = "scroll-bench", feature = "ram-study")), allow(dead_code))]
    pub(in crate::overlay::orbit) fn context(&self) -> &ID3D11DeviceContext {
        &self.gpu.context
    }

    #[cfg(all(windows, feature = "ram-study"))]
    pub(in crate::overlay::orbit) fn ram_stats(&self) -> serde_json::Value {
        let bufs = 3;
        let sc_bytes = self.window.as_ref().map_or(0usize, |w| {
            let [cw, ch] = w.size();
            (cw as usize) * (ch as usize) * 4 * bufs
        });
        serde_json::json!({
            "has_window": self.window.is_some(),
            "swapchain_est_bytes": sc_bytes,
            "renderer": self.renderer.ram_stats(),
        })
    }

    pub(in crate::overlay::orbit) fn window(&self) -> Option<&super::super::dcomp::DCompWindow> {
        self.window.as_ref()
    }

    pub(in crate::overlay::orbit) fn window_mut(&mut self) -> Option<&mut super::super::dcomp::DCompWindow> {
        self.window.as_mut()
    }

    pub(super) fn ensure_window(&mut self, width: u32, height: u32, clicks: bool) -> Result<(), String> {
        let needs_create = self.window.is_none();
        if needs_create {
            let mut win = super::super::dcomp::DCompWindow::new(&self.dcomp, &self.gpu.device, width, height, clicks)?;
            win.shape_to_sheet();
            self.window = Some(win);
            self.renderer.invalidate_page();
            return Ok(());
        }
        let win = self.window.as_mut().unwrap();
        if win.size() != [width, height] {
            self.renderer.clear_dst_rtvs();
            win.resize(&self.dcomp, width, height)?;
            self.renderer.invalidate_page();
        }
        win.catch_mouse(clicks);
        win.shape_to_sheet();
        Ok(())
    }

    pub(in crate::overlay::orbit) fn render_sheet_only(
        &mut self,
        canvas: &crate::overlay::Canvas,
        frame: crate::overlay::TessellatedFrame,
        post: &super::super::gpu_sheet::PostSpec,
        clicks: bool,
    ) -> Result<bool, String> {
        // SAFETY: plain D3D11 query.
        if let Err(e) = unsafe { self.gpu.device.GetDeviceRemovedReason() } {
            return Err(format!("D3D11 device removed: {e}")); // i18n: not shown (a log's line)
        }
        let px = canvas.pixel_size();
        self.ensure_window(px[0], px[1], clicks)?;
        let force = self.window.as_ref().is_none_or(|w| !w.has_frame());
        let backbuf = self.window.as_ref().unwrap().backbuffer()?;
        self.renderer.render_desktop_sheet(canvas, frame, post, &backbuf, force)
    }

    pub(in crate::overlay::orbit) fn present_sheet(&mut self) -> Result<(), String> {
        if let Some(win) = self.window.as_mut() {
            win.present(&self.dcomp)?;
        }
        Ok(())
    }

    pub(in crate::overlay::orbit) fn render_and_present(
        &mut self,
        canvas: &crate::overlay::Canvas,
        frame: crate::overlay::TessellatedFrame,
        post: &super::super::gpu_sheet::PostSpec,
        clicks: bool,
    ) -> Result<bool, String> {
        let drawn = self.render_sheet_only(canvas, frame, post, clicks)?;
        if drawn {
            self.present_sheet()?;
        }
        Ok(drawn)
    }

    pub(in crate::overlay::orbit) fn re_post_alpha(&mut self, alpha: u8) -> Result<bool, String> {
        let Some(win) = self.window.as_ref() else { return Ok(false) };
        if !win.has_frame() || win.alpha() == alpha {
            return Ok(false);
        }
        let drawn = {
            let backbuf = win.backbuffer()?;
            self.renderer.re_post_desktop_alpha(alpha, &backbuf)?
        };
        if drawn {
            self.window.as_mut().unwrap().present(&self.dcomp)?;
        }
        Ok(drawn)
    }

    /// The sheet closed (or VRChat's window went): its window and swap chain go (about 13 MB of video memory at 2560x1440)
    /// and the page's render target, trimming DXGI immediately; texture banks stay warm while the egui context is live and
    /// are cleared on idle eviction ([`Self::evict_all`]).
    pub(in crate::overlay::orbit) fn hide_and_clear(&mut self) {
        if let Some(w) = self.window.as_mut() {
            w.hide();
        }
        self.renderer.clear_caches();
        self.window = None;
        let _ = self.dcomp.commit();
        // SAFETY: synchronized via ID3D11Multithread on the shared immediate context.
        unsafe {
            self.gpu.context.ClearState();
            self.gpu.context.Flush();
        }
        self.gpu.trim();
    }

    /// On-demand premultiplied BGRA8 readback for mismatch report screenshots (never called during normal rendering).
    pub(in crate::overlay::orbit) fn readback_bgra(&mut self) -> Option<(POINT, [u32; 2], Vec<u8>)> {
        let win = self.window.as_ref().filter(|w| w.shown() && w.has_frame())?;
        let (at, alpha, size) = (win.at(), win.alpha(), win.size());
        if let Some((size, bgra)) = self.renderer.readback_last_desktop_bgra(alpha) {
            return Some((at, size, bgra));
        }
        let backbuf = win.backbuffer().ok()?;
        let bgra = self.renderer.readback_bgra(&backbuf, size)?;
        Some((at, size, bgra))
    }
}

/// The windows of the panels showing, by zone: each kept while hidden as long as its size is the panel's,
/// and released cleanly by [`Windows::evict_idle`] once menus stay closed.
#[derive(Default)]
pub(super) struct Windows {
    pub(super) list: HashMap<Zone, PanelWindow>,
    pub(super) gpu_sheet: Option<DesktopGpuSheet>,
    pub(super) gpu_sheet_failed: bool,
    /// Pictures put in windows so far: what the log counts.
    pub(super) painted: u64,
    /// The zones showing, in the order they lie, bottom first.
    pub(super) order: Vec<Zone>,
}

impl Windows {
    pub(super) fn hide_all(&mut self) {
        for w in self.list.values_mut() {
            w.hide();
        }
        if let Some(gpu) = self.gpu_sheet.as_mut() {
            gpu.hide_and_clear();
        }
    }

    /// Idle eviction: releases every hidden layered `PanelWindow` (HWND + GDI `HBITMAP` DIBSection)
    /// and evicts all GPU sheet texture banks + vertex/index buffers + DXGI driver memory.
    pub(super) fn evict_idle(&mut self) {
        self.hide_all();
        self.list.clear();
        self.order.clear();
        if let Some(gpu) = self.gpu_sheet.as_mut() {
            gpu.evict_all();
        }
    }

    pub(super) fn set_exclude_from_capture(&self, exclude: bool) {
        for w in self.list.values() {
            w.set_exclude_from_capture(exclude);
        }
        if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window) {
            w.set_exclude_from_capture(exclude);
        }
    }

    pub(super) fn shown_hwnds(&self) -> Vec<HWND> {
        let mut out: Vec<HWND> = self.list.values().filter(|w| w.shown).map(|w| w.hwnd).collect();
        if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).filter(|w| w.shown()) {
            out.push(w.hwnd());
        }
        out
    }

    #[cfg(test)]
    pub(super) fn zone_of(&self, hwnd: HWND) -> Option<Zone> {
        if self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).is_some_and(|w| w.hwnd() == hwnd) {
            return Some(Zone::Takeover);
        }
        self.list.iter().find(|(_, w)| w.hwnd == hwnd).map(|(z, _)| *z)
    }

    #[cfg(test)]
    pub(super) fn hwnd_of(&self, zone: Zone) -> Option<HWND> {
        if zone == Zone::Takeover {
            if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).filter(|w| w.shown()) {
                return Some(w.hwnd());
            }
        }
        self.list.get(&zone).map(|w| w.hwnd)
    }

    #[cfg(test)]
    pub(super) fn all_hwnds(&self) -> Vec<HWND> {
        let mut out: Vec<HWND> = self.list.values().map(|w| w.hwnd).collect();
        if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window) {
            out.push(w.hwnd());
        }
        out
    }

    #[cfg(test)]
    pub(super) fn shown_geom(&self, zone: Zone) -> Option<(POINT, SIZE)> {
        if zone == Zone::Takeover {
            if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).filter(|w| w.shown()) {
                let [cx, cy] = w.size();
                return Some((w.at(), SIZE { cx: cx as i32, cy: cy as i32 }));
            }
        }
        self.list.get(&zone).filter(|w| w.shown).map(|w| (w.at, w.size))
    }

    pub(super) fn raise_all(&self) {
        for zone in &self.order {
            if *zone == Zone::Takeover {
                if let Some(w) = self.gpu_sheet.as_ref().and_then(DesktopGpuSheet::window).filter(|w| w.shown()) {
                    w.raise();
                    continue;
                }
            }
            if let Some(w) = self.list.get(zone).filter(|w| w.shown) {
                w.raise();
            }
        }
    }

    pub(super) fn show(&mut self, panels: &mut Panels, snap: &Snapshot, origin: Pos2, open: Option<Around>) -> (bool, Option<Duration>) {
        if panels.takeover.is_none() {
            if let Some(gpu) = self.gpu_sheet.as_mut() {
                gpu.hide_and_clear();
            }
        } else if self.gpu_sheet.is_none() && !self.gpu_sheet_failed && !super::super::gpu_sheet::switched_off() {
            match DesktopGpuSheet::new() {
                Ok(gpu) => self.gpu_sheet = Some(gpu),
                Err(e) => {
                    log_warn!("desktop gpu sheet unavailable, falling back to layered window: {e}", e = e); // i18n: not shown (a log's line)
                    self.gpu_sheet_failed = true;
                }
            }
        }

        let mut sheet_presented: Option<Duration> = None;
        let mut use_gpu_takeover = panels.takeover.is_some() && self.gpu_sheet.is_some();
        if use_gpu_takeover {
            if let Some(w) = self.list.get_mut(&Zone::Takeover) {
                w.hide();
            }
            let takeover_clicks = catches_mouse(Zone::Takeover, open);
            let (_, _, takeover_alpha) = placed_at(panels.takeover.as_ref().unwrap(), origin);
            let takeover_px = panels.takeover.as_ref().unwrap().px;
            let force_takeover = self
                .gpu_sheet
                .as_ref()
                .unwrap()
                .window()
                .is_none_or(|w| w.size() != takeover_px || !w.has_frame());
            let sheet_began = Instant::now();
            let list = &mut self.list;
            let painted = &mut self.painted;
            let gpu = self.gpu_sheet.as_mut().unwrap();
            let res = panels.paint_desktop_gpu(
                snap,
                takeover_alpha,
                force_takeover,
                |panel, changed| {
                    *painted += 1;
                    paint_panel_window(list, panel, changed, open);
                },
                |canvas, frame, post| gpu.render_and_present(canvas, frame, post, takeover_clicks),
            );
            match res {
                Ok(true) => {
                    *painted += 1;
                    sheet_presented = Some(sheet_began.elapsed());
                }
                Ok(false) => match gpu.re_post_alpha(takeover_alpha) {
                    Ok(true) => {
                        *painted += 1;
                        sheet_presented = Some(sheet_began.elapsed());
                    }
                    Ok(false) => {}
                    Err(e) => {
                        log_warn!("desktop gpu sheet alpha pass failed, falling back to layered window: {e}", e = e); // i18n: not shown (a log's line)
                        self.gpu_sheet = None;
                        self.gpu_sheet_failed = true;
                        use_gpu_takeover = false;
                        if let Some(p) = panels.takeover.as_mut() {
                            p.painted = false;
                            p.dirty = true;
                        }
                    }
                },
                Err(e) => {
                    log_warn!("desktop gpu sheet render failed, falling back to layered window: {e}", e = e); // i18n: not shown (a log's line)
                    self.gpu_sheet = None;
                    self.gpu_sheet_failed = true;
                    use_gpu_takeover = false;
                    if let Some(p) = panels.takeover.as_mut() {
                        p.painted = false;
                        p.dirty = true;
                    }
                }
            }
        }

        if !use_gpu_takeover {
            let list = &mut self.list;
            let painted = &mut self.painted;
            let sheet_began = Instant::now();
            let mut layered_sheet = false;
            panels.paint(snap, |panel, changed| {
                *painted += 1;
                if panel.zone == Zone::Takeover {
                    layered_sheet = true;
                }
                paint_panel_window(list, panel, changed, open);
            });
            if layered_sheet {
                sheet_presented = Some(sheet_began.elapsed());
            }
        }

        for (zone, window) in &mut self.list {
            window.catch_mouse(catches_mouse(*zone, open));
        }
        if let Some(w) = self.gpu_sheet.as_mut().and_then(DesktopGpuSheet::window_mut) {
            w.catch_mouse(catches_mouse(Zone::Takeover, open));
        }

        let showing: Vec<(Zone, POINT, u8)> = panels.all().filter(|p| p.painted && p.shown).map(|p| placed_at(p, origin)).collect();
        let gpu_owns_takeover = use_gpu_takeover
            && self
                .gpu_sheet
                .as_ref()
                .and_then(DesktopGpuSheet::window)
                .is_some_and(super::super::dcomp::DCompWindow::has_frame);
        let came_up = place_in_order_with_gpu(
            &mut self.list,
            if gpu_owns_takeover { self.gpu_sheet.as_mut().and_then(DesktopGpuSheet::window_mut) } else { None },
            &showing,
        );
        self.order = showing.iter().map(|(z, _, _)| *z).collect();
        for (zone, window) in &mut self.list {
            if (*zone == Zone::Takeover && gpu_owns_takeover) || !showing.iter().any(|(z, _, _)| z == zone) {
                window.hide();
            }
        }
        if !showing.iter().any(|(z, _, _)| *z == Zone::Takeover) {
            if let Some(w) = self.gpu_sheet.as_mut().and_then(DesktopGpuSheet::window_mut) {
                w.hide();
            }
        }
        (came_up, sheet_presented)
    }
}

fn paint_panel_window(list: &mut HashMap<Zone, PanelWindow>, panel: &Panel, changed: [u32; 4], open: Option<Around>) {
    let [w, h] = panel.px;
    let clicks = catches_mouse(panel.zone, open);
    let window = list.entry(panel.zone).and_modify(|window| {
        if window.size.cx != w as i32 || window.size.cy != h as i32 {
            *window = PanelWindow::new(w, h, clicks).expect("a window was made before");
        }
    });
    let window = match window {
        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
        std::collections::hash_map::Entry::Vacant(e) => match PanelWindow::new(w, h, clicks) {
            Ok(made) => e.insert(made),
            Err(err) => {
                log_warn!("panel window: {err}", err = err);
                return;
            }
        },
    };
    window.picture(panel.pixels(), changed);
}

pub(super) fn catches_mouse(zone: Zone, open: Option<Around>) -> bool {
    !zone.passes_clicks() && open != Some(Around::Wheel)
}

#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn place_in_order(list: &mut HashMap<Zone, PanelWindow>, showing: &[(Zone, POINT, u8)]) -> bool {
    place_in_order_with_gpu(list, None, showing)
}

fn place_in_order_with_gpu(
    list: &mut HashMap<Zone, PanelWindow>,
    mut gpu_takeover: Option<&mut super::super::dcomp::DCompWindow>,
    showing: &[(Zone, POINT, u8)],
) -> bool {
    let mut raise = false;
    for (zone, at, alpha) in showing {
        if *zone == Zone::Takeover {
            if let Some(window) = gpu_takeover.as_deref_mut() {
                let just_shown = window.place(*at, *alpha);
                if just_shown {
                    raise = true;
                } else if raise {
                    window.raise();
                }
                continue;
            }
        }
        if let Some(window) = list.get_mut(zone) {
            let was_up = window.shown;
            if window.stale || !window.shown || window.at != *at || window.alpha != *alpha {
                window.place(*at, *alpha);
            }
            if !was_up {
                raise = true;
            } else if raise {
                window.raise();
            }
        }
    }
    raise
}

/// Where the panel's window goes and its alpha ([`desk_shared::spot`]).
pub(in crate::overlay::orbit) fn placed_at(panel: &Panel, origin: Pos2) -> (Zone, POINT, u8) {
    let (zone, [x, y], alpha) = desk_shared::spot(panel, origin);
    (zone, POINT { x, y }, alpha)
}

// --------------------------------------------------------------------------------------------- the pointer over ours

pub(crate) mod cursor {
    use super::*;
    use egui::Color32;
    use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, DestroyCursor, HCURSOR, ICONINFO, SM_CXCURSOR};

    static NOW: AtomicIsize = AtomicIsize::new(0);
    static KEY: AtomicU64 = AtomicU64::new(u64::MAX);

    pub(crate) fn side_for(dpi: u32) -> u32 {
        // SAFETY: a plain query.
        let side = unsafe { windows::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXCURSOR, dpi.max(96)) };
        (side.max(0) as u32).clamp(32, 256)
    }

    pub(crate) use super::desk_shared::arrow::{picture, BOX, TIP};

    pub(crate) fn current() -> Option<HCURSOR> {
        let h = NOW.load(Ordering::Relaxed);
        (h != 0).then_some(HCURSOR(h as *mut _))
    }

    pub(crate) fn follow(colour: Color32, dpi: u32) {
        let side = side_for(dpi);
        let key = (u64::from(u32::from_be_bytes([0, colour.r(), colour.g(), colour.b()])) << 16) | u64::from(side);
        if KEY.load(Ordering::Relaxed) == key {
            return;
        }
        KEY.store(key, Ordering::Relaxed);
        let Some(made) = make(side, colour) else { return };
        let old = NOW.swap(made.0 as isize, Ordering::Relaxed);
        if old != 0 {
            let mut p = POINT::default();
            // SAFETY: plain calls; `old` was made by `make` and is this process's alone; it is no longer handed out.
            unsafe {
                let _ = GetCursorPos(&mut p);
                if stack::ours(windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(p)) {
                    windows::Win32::UI::WindowsAndMessaging::SetCursor(Some(made));
                }
                let _ = DestroyCursor(HCURSOR(old as *mut _));
            }
        }
    }

    pub(crate) fn make(side: u32, colour: Color32) -> Option<HCURSOR> {
        let scale = side as f32 / BOX;
        let premultiplied = picture(side, scale, colour);
        let mut bgra = Vec::with_capacity(premultiplied.len());
        for p in premultiplied.chunks_exact(4) {
            let a = p[3];
            let un = |c: u8| if a == 0 { 0 } else { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 };
            bgra.extend_from_slice(&[un(p[2]), un(p[1]), un(p[0]), a]);
        }
        // SAFETY: plain GDI calls; the bitmaps made here are deleted before returning.
        unsafe {
            let header = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side as i32,
                biHeight: -(side as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            };
            let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let colour_bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
            let mask_bits = vec![0u8; (side as usize).div_ceil(16) * 2 * side as usize];
            let mask = windows::Win32::Graphics::Gdi::CreateBitmap(side as i32, side as i32, 1, 1, Some(mask_bits.as_ptr() as *const _));
            let hot = (TIP.x * scale).round() as u32;
            let icon = ICONINFO { fIcon: false.into(), xHotspot: hot, yHotspot: hot, hbmMask: mask, hbmColor: colour_bitmap };
            let made = CreateIconIndirect(&icon).ok();
            let _ = DeleteObject(colour_bitmap.into());
            let _ = DeleteObject(mask.into());
            made.map(|i| HCURSOR(i.0))
        }
    }
}

// --------------------------------------------------------------------------------------------- where ours lie among other programs' windows

pub(crate) mod stack {
    use super::*;
    use std::cell::Cell;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindow, GetWindowLongPtrW, IsWindowVisible, GWL_EXSTYLE, GW_HWNDPREV, HWND_NOTOPMOST, HWND_TOP, SWP_NOMOVE,
    };

    thread_local! {
        static ABOVE: Cell<isize> = const { Cell::new(0) };
    }

    pub(crate) fn set(game: Option<HWND>) -> bool {
        let new = game.map_or(0, |h| h.0 as isize);
        ABOVE.with(|a| a.replace(new)) != new
    }

    pub(crate) fn above() -> Option<HWND> {
        let a = ABOVE.with(Cell::get);
        (a != 0).then_some(HWND(a as *mut _))
    }

    fn flags() -> windows::Win32::UI::WindowsAndMessaging::SET_WINDOW_POS_FLAGS {
        SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOOWNERZORDER
    }

    pub(in crate::overlay::orbit::desktop) fn topmost(hwnd: HWND) -> bool {
        // SAFETY: a plain query; a window gone answers 0.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) };
        style & WS_EX_TOPMOST.0 as isize != 0
    }

    pub(crate) fn ours(hwnd: HWND) -> bool {
        if hwnd.is_invalid() {
            return false;
        }
        let mut pid = 0u32;
        let mut name = [0u16; 32];
        // SAFETY: plain queries about a window; the buffer outlives the call.
        let n = unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            GetClassNameW(hwnd, &mut name)
        };
        let cls = String::from_utf16_lossy(&name[..n.max(0) as usize]);
        pid == std::process::id() && matches!(cls.as_str(), "OrbitersOrbitPanel" | "OrbitersOrbitSheetDComp")
    }

    pub(crate) fn over(game: HWND) -> Option<HWND> {
        // SAFETY: plain queries walking Windows' order; a window gone ends the walk.
        let mut at = unsafe { GetWindow(game, GW_HWNDPREV) }.ok();
        for _ in 0..4096 {
            let h = at.filter(|h| !h.is_invalid())?;
            // SAFETY: a plain query.
            if unsafe { IsWindowVisible(h) }.as_bool() && !ours(h) {
                return Some(h);
            }
            at = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
        }
        None
    }

    pub(crate) fn lay(hwnd: HWND) {
        let flags = flags();
        // SAFETY: plain calls on live windows; a window gone only fails.
        unsafe {
            match above() {
                Some(game) if topmost(game) => {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                    if let Some(cover) = over(game) {
                        let _ = SetWindowPos(hwnd, Some(cover), 0, 0, 0, 0, flags);
                        let landed = windows::Win32::UI::WindowsAndMessaging::GetWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::GW_HWNDPREV);
                        if landed.ok() != Some(cover) {
                            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
                            let _ = SetWindowPos(hwnd, Some(cover), 0, 0, 0, 0, flags);
                        }
                    }
                }
                Some(game) => match over(game) {
                    Some(cover) if !topmost(cover) => {
                        let _ = SetWindowPos(hwnd, Some(cover), 0, 0, 0, 0, flags);
                    }
                    _ => {
                        if topmost(hwnd) {
                            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
                        }
                        let _ = SetWindowPos(hwnd, Some(HWND_TOP), 0, 0, 0, 0, flags);
                    }
                },
                None => {
                    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                }
            }
        }
    }

    pub(crate) fn holds(game: HWND, shown: &[HWND]) -> bool {
        if shown.is_empty() {
            return true;
        }
        let mut seen = 0;
        // SAFETY: plain queries walking Windows' order.
        let mut at = unsafe { GetWindow(game, GW_HWNDPREV) }.ok();
        for _ in 0..4096 {
            let Some(h) = at.filter(|h| !h.is_invalid()) else { break };
            if shown.contains(&h) {
                seen += 1;
                if seen == shown.len() {
                    return true;
                }
            } else if unsafe { IsWindowVisible(h) }.as_bool() && !ours(h) {
                return false;
            }
            at = unsafe { GetWindow(h, GW_HWNDPREV) }.ok();
        }
        seen == shown.len()
    }
}

/// Whether VRChat's window `game` shows on the screen: visible, not minimised and not cloaked.
pub(super) fn on_screen(game: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: plain queries; the output and its size are passed.
    unsafe {
        let visible = windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(game).as_bool() && !IsIconic(game).as_bool();
        let _ = DwmGetWindowAttribute(game, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, std::mem::size_of::<u32>() as u32);
        visible && cloaked == 0
    }
}
