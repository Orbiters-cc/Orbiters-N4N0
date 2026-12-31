//! A small window of the avatar's on the desktop, its menu's or its word's: in the app's look and language, painted without the graphics
//! card. It never takes the keyboard nor the front, and has a thread of its own.

use egui::{pos2, vec2, CursorIcon, PointerButton, Rect, Ui};
use orbiters_ui::software::Software;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, LoadCursorW, PeekMessageW, RegisterClassW, SetCursor, ShowWindow, UpdateLayeredWindow,
    IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// Round what it shows, for its shadow.
pub const AROUND: f32 = 26.0;
/// (Windows' own number for it: its crate has it among the controls.)
const WM_MOUSELEAVE: u32 = 0x02A3;

/// What paints it, picture after picture.
pub struct Painter {
    ctx: egui::Context,
    software: Software,
    scale: f32,
    begun: Instant,
}

/// What a picture of it gave.
pub struct Frame<R> {
    pub said: R,
    /// The pointer is over something to press.
    pub hand: bool,
    /// It wants another one after so long.
    pub again: Duration,
}

impl Painter {
    pub fn new(settings: &orbiters_core::settings::Settings, scale: f32) -> Self {
        let ctx = egui::Context::default();
        crate::appearance::follow_in_plain_window(settings, || {});
        orbiters_ui::install(&ctx);
        Self { ctx, software: Software::new(8, 8), scale, begun: Instant::now() }
    }

    pub fn resize(&mut self, [w, h]: [i32; 2]) {
        self.software.resize(w as u32, h as u32);
    }

    pub fn frame<R>(&mut self, heard: Heard, mut show: impl FnMut(&mut Ui) -> R) -> Frame<R> {
        let (w, h) = self.software.size();
        let size = vec2(w as f32, h as f32) / self.scale;
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), time: Some(self.begun.elapsed().as_secs_f64()), ..Default::default() };
        raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(self.scale), ..Default::default() });
        raw.events = heard.events(self.scale);
        orbiters_ui::follow(&self.ctx);
        let mut said = None;
        let mut full = self.ctx.run_ui(raw, |ui| said = Some(show(ui)));
        self.software.set_textures(&mut full.textures_delta);
        let made = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        self.software.paint(&made, full.pixels_per_point, egui::Color32::TRANSPARENT);
        self.software.free_textures(&mut full.textures_delta);
        Frame {
            said: said.expect("egui shows it"),
            hand: full.platform_output.cursor_icon == CursorIcon::PointingHand,
            again: full.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay),
        }
    }

    pub fn pixels(&self) -> &[u8] {
        self.software.pixels()
    }
}

/// The display `at` is on, without its taskbar, and its scale.
pub fn display(at: [i32; 2]) -> (RECT, f32) {
    // SAFETY: questions about a display.
    unsafe {
        let m = MonitorFromPoint(POINT { x: at[0], y: at[1] }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let area = if GetMonitorInfoW(m, &mut info).as_bool() { info.rcWork } else { RECT { left: 0, top: 0, right: 1920, bottom: 1040 } };
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (area, (x as f32 / 96.0).clamp(1.0, 4.0))
    }
}

/// What its window heard since the last look.
#[derive(Clone, Copy, Debug, Default)]
pub struct Heard {
    pub at: Option<egui::Pos2>,
    pub down: Option<egui::Pos2>,
    pub up: Option<egui::Pos2>,
}

impl Heard {
    /// Since the last time this was asked, on this thread's window.
    pub fn take() -> Self {
        HEARD.take()
    }
    pub fn any(&self) -> bool {
        self.down.is_some() || self.up.is_some()
    }
    fn events(&self, scale: f32) -> Vec<egui::Event> {
        let on = |q: egui::Pos2| (q.to_vec2() / scale).to_pos2();
        let button = |q: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos: on(q), button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut all = vec![self.at.map_or(egui::Event::PointerGone, |q| egui::Event::PointerMoved(on(q)))];
        all.extend(self.down.map(|q| button(q, true)));
        all.extend(self.up.map(|q| button(q, false)));
        all
    }
}

thread_local! {
    static HEARD: RefCell<Heard> = const { RefCell::new(Heard { at: None, down: None, up: None }) };
    static HAND: Cell<bool> = const { Cell::new(false) };
    /// Where the pointer is over it, as its own window is told.
    static HOVER: Cell<Option<egui::Pos2>> = const { Cell::new(None) };
}

unsafe extern "system" fn heard(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let at = pos2(f32::from(b.0 as i16), f32::from((b.0 >> 16) as i16));
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if HOVER.replace(Some(at)).is_none() {
                let mut leaves = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                // SAFETY: this window is to be told when the pointer leaves it.
                let _ = unsafe { TrackMouseEvent(&mut leaves) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            HOVER.set(None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            HEARD.with_borrow_mut(|h| h.down = Some(at));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            HEARD.with_borrow_mut(|h| h.up = Some(at));
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // SAFETY: Windows' own arrow and hand.
            unsafe {
                if let Ok(c) = LoadCursorW(None, if HAND.get() { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
            }
            LRESULT(1)
        }
        // SAFETY: passed on as it came.
        _ => unsafe { DefWindowProcW(h, m, a, b) },
    }
}

/// Its window, with a picture of its own.
pub struct Popup {
    w: HWND,
    dc: HDC,
    map: HBITMAP,
    bits: *mut u8,
    size: [i32; 2],
    at: [i32; 2],
}

impl Popup {
    /// Where the pointer is over it, as its own window is told: nothing is asked of the pointer itself.
    pub fn hover() -> Option<egui::Pos2> {
        HOVER.get()
    }

    pub fn open(size: [i32; 2], at: [i32; 2]) -> anyhow::Result<Self> {
        // SAFETY: this thread's own window and picture, let go of in `drop`.
        unsafe {
            let me = GetModuleHandleW(None)?;
            // (A second time it is known already.)
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(heard), hInstance: me.into(), lpszClassName: w!("OrbitersBuddyMenu"), ..Default::default() }); // i18n: not shown (Win32 class)
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("OrbitersBuddyMenu"), w!("Orbiters - N4N0"), WS_POPUP, at[0], at[1], size[0], size[1], None, None, Some(me.into()), None)?; // i18n: not shown
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size[0], biHeight: -size[1], biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let map = match CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(map) => map,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(h);
                    return Err(e.into());
                }
            };
            SelectObject(dc, map.into());
            Ok(Self { w: h, dc, map, bits: bits.cast(), size, at })
        }
    }

    /// `shown`: how much of it is there, 0 to 1.
    pub fn show(&mut self, rgba: &[u8], hand: bool, shown: f32) {
        HAND.set(hand);
        let n = (self.size[0] * self.size[1]) as usize * 4;
        if rgba.len() < n {
            return;
        }
        // SAFETY: `n` bytes were made in `open`, and are this window's alone.
        let to = unsafe { std::slice::from_raw_parts_mut(self.bits, n) };
        for (o, i) in to.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *o = [i[2], i[1], i[0], i[3]];
        }
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (shown.clamp(0.0, 1.0) * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (at, size, from) = (POINT { x: self.at[0], y: self.at[1] }, SIZE { cx: self.size[0], cy: self.size[1] }, POINT::default());
        // SAFETY: as in `open`.
        unsafe {
            let _ = UpdateLayeredWindow(self.w, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            let _ = ShowWindow(self.w, SW_SHOWNOACTIVATE);
        }
    }

    /// The pointer in its picture, where it is over it.
    pub fn cursor(&self) -> Option<egui::Pos2> {
        let mut q = POINT::default();
        // SAFETY: a question.
        unsafe { GetCursorPos(&mut q) }.ok()?;
        let (x, y) = (q.x - self.at[0], q.y - self.at[1]);
        ((0..self.size[0]).contains(&x) && (0..self.size[1]).contains(&y)).then(|| pos2(x as f32, y as f32))
    }

    pub fn pump(&self) {
        let mut m = MSG::default();
        // SAFETY: this thread's own messages.
        unsafe {
            while PeekMessageW(&mut m, Some(self.w), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: made in `open`, on this thread.
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.map.into());
            let _ = DestroyWindow(self.w);
        }
    }
}
