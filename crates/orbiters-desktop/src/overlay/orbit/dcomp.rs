//! Hardware-composited desktop overlay window using DirectComposition + a DXGI flip-model
//! premultiplied-alpha swap chain.
//!
//! Replaces `UpdateLayeredWindow` for scrolling sheets (`Zone::Takeover`) on Windows so frames
//! render and present directly on the GPU without a 4.5 MB CPU DIB copy or GDI→DWM blit.
//! Uses minimal verified COM vtable wrappers over `dcomp.dll` so no extra Cargo features are needed.

use super::{desktop, panels};
use std::ffi::c_void;
use std::sync::OnceLock;
use windows::core::{w, BOOL, Error, GUID, HRESULT, Interface, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISwapChain1, DXGI_PRESENT, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, LoadCursorW,
    RegisterClassW, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, HTCLIENT,
    HTTRANSPARENT, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEWHEEL, WM_NCHITTEST, WM_SETCURSOR, WNDCLASSW, WS_EX_NOACTIVATE,
    WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT,
    WS_POPUP,
};

// --------------------------------------------------------------------------------------------- minimal dcomp.dll COM wrappers

const IID_IDCOMPOSITION_DEVICE: GUID = GUID::from_u128(0xc37ea93a_e7aa_450d_b16f_9746cb0407f3);

#[repr(C)]
struct IUnknownVtbl {
    query_interface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IDCompositionDeviceVtbl {
    base: IUnknownVtbl,
    commit: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    wait_for_commit_completion: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    get_frame_statistics: usize,
    create_target_for_hwnd: unsafe extern "system" fn(*mut c_void, HWND, BOOL, *mut *mut c_void) -> HRESULT,
    create_visual: unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IDCompositionTargetVtbl {
    base: IUnknownVtbl,
    set_root: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IDCompositionVisualVtbl {
    base: IUnknownVtbl,
    _slots_3_to_14: [usize; 12],
    set_content: unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT,
}

struct ComPtr(*mut c_void);

impl ComPtr {
    unsafe fn vtbl<T>(&self) -> &T {
        let vtbl_ptr = *(self.0 as *const *const T);
        &*vtbl_ptr
    }

    fn as_raw(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: valid COM pointer owned by this wrapper.
            unsafe {
                let vtbl = self.vtbl::<IUnknownVtbl>();
                (vtbl.release)(self.0);
            }
            self.0 = std::ptr::null_mut();
        }
    }
}

type DCompositionCreateDeviceFn = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;

fn dcomp_create_device_fn() -> Option<DCompositionCreateDeviceFn> {
    static FN: OnceLock<Option<DCompositionCreateDeviceFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let module: HMODULE = LoadLibraryExW(w!("dcomp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let proc = GetProcAddress(module, PCSTR(c"DCompositionCreateDevice".as_ptr().cast()))?;
        Some(std::mem::transmute::<_, DCompositionCreateDeviceFn>(proc))
    })
}

/// Shared DirectComposition device bound to the process's D3D11/DXGI device.
pub(crate) struct DCompDevice {
    raw: ComPtr,
    dxgi_factory: IDXGIFactory2,
}

impl DCompDevice {
    pub(crate) fn new(device: &ID3D11Device) -> Result<Self, String> {
        let create = dcomp_create_device_fn().ok_or_else(|| "dcomp.dll unavailable".to_string())?;
        let dxgi_device: IDXGIDevice = device.cast().map_err(|e| format!("IDXGIDevice: {e}"))?;
        let adapter = unsafe { dxgi_device.GetAdapter() }.map_err(|e| format!("GetAdapter: {e}"))?;
        let dxgi_factory: IDXGIFactory2 = unsafe { adapter.GetParent() }.map_err(|e| format!("IDXGIFactory2: {e}"))?;
        let mut raw: *mut c_void = std::ptr::null_mut();
        // SAFETY: `dxgi_device` is a valid IDXGIDevice; `IID_IDCOMPOSITION_DEVICE` matches the returned interface.
        let hr = unsafe { create(dxgi_device.as_raw(), &IID_IDCOMPOSITION_DEVICE, &mut raw) };
        if hr.is_err() || raw.is_null() {
            return Err(format!("DCompositionCreateDevice: {}", Error::from(hr)));
        }
        Ok(Self { raw: ComPtr(raw), dxgi_factory })
    }

    fn create_target_for_hwnd(&self, hwnd: HWND) -> Result<ComPtr, String> {
        let mut out: *mut c_void = std::ptr::null_mut();
        // SAFETY: valid IDCompositionDevice and HWND on this thread.
        let hr = unsafe { (self.raw.vtbl::<IDCompositionDeviceVtbl>().create_target_for_hwnd)(self.raw.as_raw(), hwnd, BOOL(1), &mut out) };
        if hr.is_err() || out.is_null() {
            return Err(format!("CreateTargetForHwnd: {}", Error::from(hr)));
        }
        Ok(ComPtr(out))
    }

    fn create_visual(&self) -> Result<ComPtr, String> {
        let mut out: *mut c_void = std::ptr::null_mut();
        // SAFETY: valid IDCompositionDevice.
        let hr = unsafe { (self.raw.vtbl::<IDCompositionDeviceVtbl>().create_visual)(self.raw.as_raw(), &mut out) };
        if hr.is_err() || out.is_null() {
            return Err(format!("CreateVisual: {}", Error::from(hr)));
        }
        Ok(ComPtr(out))
    }

    pub(crate) fn commit(&self) -> Result<(), String> {
        // SAFETY: valid IDCompositionDevice.
        let hr = unsafe { (self.raw.vtbl::<IDCompositionDeviceVtbl>().commit)(self.raw.as_raw()) };
        if hr.is_err() {
            return Err(format!("IDCompositionDevice::Commit: {}", Error::from(hr)));
        }
        Ok(())
    }
}

// --------------------------------------------------------------------------------------------- DirectComposition window class

unsafe extern "system" fn dcomp_wndproc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_NCHITTEST => {
            if (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TRANSPARENT.0 as isize) != 0 {
                return LRESULT(HTTRANSPARENT as isize);
            }
            let x = (lparam.0 & 0xffff) as i16 as i32;
            let y = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
            let mut pt = POINT { x, y };
            let mut rc = RECT::default();
            if ScreenToClient(hwnd, &mut pt).as_bool() && GetClientRect(hwnd, &mut rc).is_ok() {
                let w = (rc.right - rc.left).max(1) as f32;
                let zoom = w / 1024.0;
                if panels::on_the_sheet(pt.x as f32 + 0.5, pt.y as f32 + 0.5, zoom) <= 0.0 {
                    return LRESULT(HTTRANSPARENT as isize);
                }
            }
            LRESULT(HTCLIENT as isize)
        }
        WM_SETCURSOR if (lparam.0 & 0xffff) as u32 == HTCLIENT && desktop::cursor::current().is_some() => {
            windows::Win32::UI::WindowsAndMessaging::SetCursor(desktop::cursor::current());
            LRESULT(1)
        }
        WM_MOUSEWHEEL => {
            desktop::record_wheel(((wparam.0 >> 16) & 0xffff) as u16 as i16 as i32);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            desktop::record_mouse(true, hwnd.0 as isize);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            desktop::record_mouse(false, hwnd.0 as isize);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

fn dcomp_class() -> windows::core::PCWSTR {
    let name = w!("OrbitersOrbitSheetDComp");
    // SAFETY: registered once per process; duplicate registration is a harmless error.
    unsafe {
        let module = GetModuleHandleW(None).unwrap_or_default();
        let cursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(dcomp_wndproc),
            hInstance: module.into(),
            lpszClassName: name,
            hCursor: cursor,
            ..Default::default()
        };
        RegisterClassW(&class);
    }
    name
}

// --------------------------------------------------------------------------------------------- DCompWindow

/// The sheet's silhouette in a window of `size` pixels, as runs of rows `(top, bottom, left, right)` (bottom and right excluded): every pixel
/// [`panels::on_the_sheet`] covers at all, the rows of the same span together.
pub(crate) fn sheet_spans(size: [u32; 2]) -> Vec<(i32, i32, i32, i32)> {
    let [w, h] = size;
    let zoom = w.max(1) as f32 / 1024.0;
    let mut out: Vec<(i32, i32, i32, i32)> = Vec::new();
    for y in 0..h as i32 {
        let covered = |x: i32| panels::on_the_sheet(x as f32 + 0.5, y as f32 + 0.5, zoom) > 0.0;
        let Some(left) = (0..w as i32).find(|x| covered(*x)) else { continue };
        let right = (left..w as i32).rev().find(|x| covered(*x)).map_or(left + 1, |x| x + 1);
        match out.last_mut() {
            Some(run) if run.1 == y && run.2 == left && run.3 == right => run.1 = y + 1,
            _ => out.push((y, y + 1, left, right)),
        }
    }
    out
}

/// A DirectComposition-backed topmost non-activating window for the scrolling sheet (`Zone::Takeover`).
pub(crate) struct DCompWindow {
    hwnd: HWND,
    _target: ComPtr,
    _visual: ComPtr,
    swapchain: IDXGISwapChain1,
    size: [u32; 2],
    shown: bool,
    at: POINT,
    alpha: u8,
    catches: bool,
    has_frame: bool,
    /// Kept out of screen and window captures (`WDA_EXCLUDEFROMCAPTURE`), as every other window of ours while a window video records.
    excluded: std::cell::Cell<bool>,
    /// What its window region was cut for: its size and the sheet's look (retro, corner radius). `None`: no region yet.
    shaped: Option<([u32; 2], bool, u32)>,
}

impl DCompWindow {
    pub(crate) fn new(dcomp: &DCompDevice, device: &ID3D11Device, width: u32, height: u32, clicks: bool) -> Result<Self, String> {
        let (width, height) = (width.max(1), height.max(1));
        let extra = if clicks { Default::default() } else { WS_EX_TRANSPARENT };
        let ex_style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra;
        // SAFETY: plain Win32 window creation; destroyed on Drop if setup fails or when dropped.
        let hwnd = unsafe {
            CreateWindowExW(ex_style, dcomp_class(), w!("Orbiters"), WS_POPUP, 0, 0, width as i32, height as i32, None, None, None, None)
        }
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        let mut desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 3,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };
        let swapchain = match unsafe { dcomp.dxgi_factory.CreateSwapChainForComposition(device, &desc, None) } {
            Ok(sc) => sc,
            Err(_) => {
                desc.SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL;
                match unsafe { dcomp.dxgi_factory.CreateSwapChainForComposition(device, &desc, None) } {
                    Ok(sc) => sc,
                    Err(e) => {
                        unsafe { let _ = DestroyWindow(hwnd); }
                        return Err(format!("CreateSwapChainForComposition: {e}"));
                    }
                }
            }
        };
        let target = match dcomp.create_target_for_hwnd(hwnd) {
            Ok(t) => t,
            Err(e) => {
                unsafe { let _ = DestroyWindow(hwnd); }
                return Err(e);
            }
        };
        let visual = match dcomp.create_visual() {
            Ok(v) => v,
            Err(e) => {
                unsafe { let _ = DestroyWindow(hwnd); }
                return Err(e);
            }
        };
        // SAFETY: valid COM objects created on the same DirectComposition device.
        let hr_content = unsafe { (visual.vtbl::<IDCompositionVisualVtbl>().set_content)(visual.as_raw(), swapchain.as_raw()) };
        if hr_content.is_err() {
            unsafe { let _ = DestroyWindow(hwnd); }
            return Err(format!("IDCompositionVisual::SetContent: {}", Error::from(hr_content)));
        }
        let hr_root = unsafe { (target.vtbl::<IDCompositionTargetVtbl>().set_root)(target.as_raw(), visual.as_raw()) };
        if hr_root.is_err() {
            unsafe { let _ = DestroyWindow(hwnd); }
            return Err(format!("IDCompositionTarget::SetRoot: {}", Error::from(hr_root)));
        }
        if let Err(e) = dcomp.commit() {
            unsafe { let _ = DestroyWindow(hwnd); }
            return Err(e);
        }
        // Made while a window video records: out of it from its first frame, as `PanelWindow::new` does.
        let excluded = desktop::exclude_overlays_now();
        if excluded {
            // SAFETY: the window just made, on this thread.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) };
        }
        Ok(Self {
            hwnd,
            _target: target,
            _visual: visual,
            swapchain,
            size: [width, height],
            shown: false,
            at: POINT::default(),
            alpha: 255,
            catches: clicks,
            has_frame: false,
            excluded: std::cell::Cell::new(excluded),
            shaped: None,
        })
    }

    /// Cuts the window to the sheet's silhouette ([`panels::on_the_sheet`]) when its size or the look changed. A layered window let the mouse through
    /// its clear pixels to whatever lay under it, VRChat included; a composition window has no pixels Windows can read, and `HTTRANSPARENT` passes a
    /// press on only to windows of the same thread: outside its region a window is not there at all, for every process.
    pub(crate) fn shape_to_sheet(&mut self) {
        let key = (self.size, panels::look::retro(), panels::look::sheet_radius().to_bits());
        if self.shaped == Some(key) {
            return;
        }
        self.shaped = Some(key);
        let spans = sheet_spans(self.size);
        // SAFETY: regions made here; the one given to `SetWindowRgn` is the system's from then on, the others are deleted.
        unsafe {
            use windows::Win32::Graphics::Gdi::{CombineRgn, CreateRectRgn, DeleteObject, SetWindowRgn, RGN_OR};
            let region = CreateRectRgn(0, 0, 0, 0);
            for (top, bottom, left, right) in spans {
                let row = CreateRectRgn(left, top, right, bottom);
                CombineRgn(Some(region), Some(region), Some(row), RGN_OR);
                let _ = DeleteObject(row.into());
            }
            SetWindowRgn(self.hwnd, Some(region), false);
        }
    }

    /// Out of screen and window captures or back in them, as [`desktop::PanelWindow::set_exclude_from_capture`].
    pub(crate) fn set_exclude_from_capture(&self, exclude: bool) {
        if self.excluded.get() == exclude {
            return;
        }
        let affinity = if exclude { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE };
        // SAFETY: a live window of this thread.
        let _ = unsafe { SetWindowDisplayAffinity(self.hwnd, affinity) };
        self.excluded.set(exclude);
    }

    /// No press, move or wheel ever comes to it: Windows gives them to what lies under it, another program's window included. (`WS_EX_TRANSPARENT` alone
    /// passes them to this thread's windows only; with `WS_EX_LAYERED` Windows does not see the window when it looks for what the pointer is on.)
    pub(crate) fn let_the_mouse_through(&self) {
        use windows::Win32::UI::WindowsAndMessaging::{SetLayeredWindowAttributes, LWA_ALPHA, WS_EX_LAYERED};
        // SAFETY: a live window of this thread; its content is the composition's, the whole window opaque to it.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let _ = SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, style | (WS_EX_LAYERED | WS_EX_TRANSPARENT).0 as isize);
            let _ = SetLayeredWindowAttributes(self.hwnd, Default::default(), 255, LWA_ALPHA);
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub(crate) fn size(&self) -> [u32; 2] {
        self.size
    }

    pub(crate) fn shown(&self) -> bool {
        self.shown
    }

    pub(crate) fn at(&self) -> POINT {
        self.at
    }

    pub(crate) fn alpha(&self) -> u8 {
        self.alpha
    }

    pub(crate) fn has_frame(&self) -> bool {
        self.has_frame
    }

    pub(crate) fn catch_mouse(&mut self, on: bool) {
        if self.catches == on {
            return;
        }
        // SAFETY: live window on this thread; toggles WS_EX_TRANSPARENT only.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            let transparent = WS_EX_TRANSPARENT.0 as isize;
            let _ = SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, if on { style & !transparent } else { style | transparent });
        }
        self.catches = on;
    }

    /// Resizes the window and its DXGI flip-model swap chain in place.
    pub(crate) fn resize(&mut self, dcomp: &DCompDevice, width: u32, height: u32) -> Result<(), String> {
        let (width, height) = (width.max(1), height.max(1));
        if self.size == [width, height] {
            return Ok(());
        }
        // SAFETY: callers release any temporary RTVs to backbuffer 0 before calling resize.
        unsafe {
            self.swapchain
                .ResizeBuffers(3, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())
                .map_err(|e| format!("ResizeBuffers: {e}"))?;
            let _ = SetWindowPos(self.hwnd, None, 0, 0, width as i32, height as i32, windows::Win32::UI::WindowsAndMessaging::SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER);
        }
        self.size = [width, height];
        self.has_frame = false;
        dcomp.commit()
    }

    /// Returns the swap chain's back buffer (`ID3D11Texture2D`) for rendering the next frame.
    pub(crate) fn backbuffer(&self) -> Result<ID3D11Texture2D, String> {
        // SAFETY: buffer 0 always exists on a valid flip-model swap chain.
        unsafe { self.swapchain.GetBuffer::<ID3D11Texture2D>(0) }.map_err(|e| format!("GetBuffer(0): {e}"))
    }

    /// Presents the rendered back buffer without blocking on vsync.
    pub(crate) fn present(&mut self, dcomp: &DCompDevice) -> Result<(), String> {
        let first = !self.has_frame;
        // SAFETY: non-blocking present (`SyncInterval = 0`); DWM latches into the next compositor frame.
        unsafe { self.swapchain.Present(0, DXGI_PRESENT(0)) }.ok().map_err(|e| format!("Present: {e}"))?;
        self.has_frame = true;
        if first {
            dcomp.commit()?;
        }
        Ok(())
    }

    /// Moves and/or reveals the window without stealing focus. Returns true if it just became visible.
    pub(crate) fn place(&mut self, at: POINT, alpha: u8) -> bool {
        let moved = self.at != at;
        let was_shown = self.shown;
        if moved || !self.shown {
            // SAFETY: live window on this thread.
            unsafe {
                let _ = SetWindowPos(self.hwnd, None, at.x, at.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER);
                if !self.shown {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                    desktop::lay_hwnd(self.hwnd);
                }
            }
            self.at = at;
            self.shown = true;
        }
        self.alpha = alpha;
        !was_shown
    }

    pub(crate) fn raise(&self) {
        if self.shown {
            desktop::lay_hwnd(self.hwnd);
        }
    }

    pub(crate) fn hide(&mut self) {
        if self.shown {
            // SAFETY: live window on this thread.
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.shown = false;
        }
    }
}

impl Drop for DCompWindow {
    fn drop(&mut self) {
        // SAFETY: window created in `new`, destroyed once on Drop.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
