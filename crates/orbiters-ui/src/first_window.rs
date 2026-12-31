//! What is on screen before a GPU is ready, drawn by Windows itself (batch 1236): a start used to show nothing until the
//! window's first whole frame, which waits for the graphics driver, for the service's answer and, on a busy computer, for both
//! for seconds.
//!
//! - [`show_ground`]: a window that exists already but would only show with its first frame, shown now with its ground's plain
//!   colour (the very colour its frames are cleared with). Nothing is drawn on it: it is the window, not a splash screen.
//! - [`Notice`]: a small window of its own that says one thing while there is no other window to say it in: an update being
//!   installed at a start (the app hands over to its setup, and the setup has no window yet).

use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreateSolidBrush, DeleteDC, DeleteObject, DrawTextW, EndPaint,
    FillRect, GdiFlush, GetDC, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, ReleaseDC, SelectObject, SetBkMode, SetTextColor, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DT_CENTER, DT_NOPREFIX, DT_WORDBREAK, HDC, MONITORINFO, MONITOR_DEFAULTTOPRIMARY, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, SRCCOPY, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, EnumThreadWindows, EnumWindows, GetClientRect, GetMessageW, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, LoadCursorW, LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW,
    SetTimer, SetWindowLongPtrW, ShowWindow, ShowWindowAsync, TranslateMessage, CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, IDC_ARROW, MSG, SW_HIDE, SW_RESTORE, SW_SHOW,
    SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, WM_APP, WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_LBUTTONUP, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};

/// A colour as GDI takes it.
fn colorref(c: egui::Color32) -> COLORREF {
    COLORREF(u32::from(c.r()) | u32::from(c.g()) << 8 | u32::from(c.b()) << 16)
}

/// The title of `hwnd`, as far as 64 characters go.
fn title_of(hwnd: HWND) -> String {
    let mut text = [0u16; 65];
    // SAFETY: a query into this frame's buffer.
    let n = unsafe { GetWindowTextW(hwnd, &mut text) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

/// The top-level window of this thread titled `title`, shown or not.
pub fn own_window(title: &str) -> Option<isize> {
    struct Looked<'a> {
        title: &'a str,
        found: Option<isize>,
    }
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the `Looked` of the call below, alive while it runs.
        let looked = unsafe { &mut *(out.0 as *mut Looked) };
        if title_of(hwnd) == looked.title {
            looked.found = Some(hwnd.0 as isize);
        }
        looked.found.is_none().into()
    }
    let mut looked = Looked { title, found: None };
    // SAFETY: the callback writes only into `looked` while this call runs.
    unsafe {
        let _ = EnumThreadWindows(GetCurrentThreadId(), Some(each), LPARAM(&mut looked as *mut Looked as isize));
    }
    looked.found
}

/// Whether the process `pid` (any other than this one, for `None`) shows a window a person can see, titled `title` when given.
pub fn is_shown(pid: Option<u32>, title: Option<&str>) -> bool {
    struct Looked<'a> {
        pid: Option<u32>,
        title: Option<&'a str>,
        found: bool,
    }
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the `Looked` of the call below, alive while it runs; the rest are queries.
        unsafe {
            let looked = &mut *(out.0 as *mut Looked);
            let (mut of, mut r) = (0u32, RECT::default());
            GetWindowThreadProcessId(hwnd, Some(&mut of));
            looked.found = looked.pid.map_or(of != std::process::id(), |pid| pid == of)
                && IsWindowVisible(hwnd).as_bool()
                && GetWindowRect(hwnd, &mut r).is_ok()
                && r.right - r.left > 50
                && looked.title.is_none_or(|title| title_of(hwnd) == title);
            (!looked.found).into()
        }
    }
    let mut looked = Looked { pid, title, found: false };
    // SAFETY: the callback writes only into `looked` while this call runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut looked as *mut Looked as isize));
    }
    looked.found
}

/// The minimized windows of the process `pid` are brought back; whether there was any.
pub fn bring_back(pid: u32) -> bool {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: `out` is the pair of the call below, alive while it runs; the rest are queries, and a wish posted to the window's thread.
        unsafe {
            let (pid, found) = &mut *(out.0 as *mut (u32, bool));
            let mut of = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut of));
            if of == *pid && IsWindowVisible(hwnd).as_bool() && IsIconic(hwnd).as_bool() {
                let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                *found = true;
            }
            true.into()
        }
    }
    let mut looked = (pid, false);
    // SAFETY: the callback writes only into `looked` while this call runs.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut looked as *mut (u32, bool) as isize));
    }
    looked.1
}

/// Pixels per point of the screen `hwnd` is on.
pub fn scale_of(hwnd: isize) -> f32 {
    // SAFETY: a query.
    unsafe { GetDpiForWindow(HWND(hwnd as *mut _)) }.max(96) as f32 / 96.0
}

/// Windows 11's round corners, for a window without a frame.
fn round(hwnd: HWND) {
    let pref = DWMWCP_ROUND;
    // SAFETY: an attribute of our own window, read from this frame.
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
    }
}

/// Hides `hwnd` from the screen while it is shown and first painted, so that no unpainted frame of it is ever seen.
fn cloak(hwnd: HWND, on: bool) {
    let on = BOOL::from(on);
    // SAFETY: as in [`round`].
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &on as *const _ as *const _, std::mem::size_of_val(&on) as u32);
    }
}

fn fill(dc: HDC, r: &RECT, color: egui::Color32) {
    // SAFETY: a brush made and deleted here.
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        FillRect(dc, r, brush);
        let _ = DeleteObject(brush.into());
    }
}

/// Shows `hwnd`, a window of this thread not shown yet, with its ground in `ground`; it takes the foreground when `active`. What
/// draws in it later goes over it. None: something else of Windows is its ground already.
pub fn show_ground(hwnd: isize, ground: Option<egui::Color32>, active: bool, maximized: bool) {
    let hwnd = HWND(hwnd as *mut _);
    round(hwnd);
    cloak(hwnd, true);
    // SAFETY: our own window, from its own thread; the device context is given back here.
    unsafe {
        let _ = ShowWindow(hwnd, if maximized { SW_SHOWMAXIMIZED } else if active { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if let Some(ground) = ground {
            let dc = GetDC(Some(hwnd));
            let mut r = RECT::default();
            if GetClientRect(hwnd, &mut r).is_ok() {
                fill(dc, &r, ground);
            }
            let _ = GdiFlush();
            ReleaseDC(Some(hwnd), dc);
        }
    }
    cloak(hwnd, false);
}

/// The size of the setup's window while it installs, in points: a notice before it is as large, and in the same place.
pub const SETUP_SIZE: [f32; 2] = [760.0, 640.0];

/// What a [`Notice`] says, and in which colours.
#[derive(Clone, Debug)]
pub struct Said {
    /// Its title, in the taskbar too.
    pub title: String,
    pub text: String,
    /// Its size, in points; it is in the middle of the main screen.
    pub size: [f32; 2],
    pub ground: egui::Color32,
    pub words: egui::Color32,
    /// The colour of the bar that says it goes on.
    pub accent: egui::Color32,
    /// It comes up beside what the person does meanwhile: it does not take the keyboard, is before the windows that are not ready, and goes
    /// at a click on it.
    pub aside: bool,
}

/// The message that ends a notice's window.
const LEAVE: u32 = WM_APP + 1;
/// How long the bar takes from one side to the other.
const SWEEP: f32 = 1.4;

/// A small window that says one thing until it is dropped, on a thread of its own: whatever its maker does meanwhile does not
/// hold it up.
pub struct Notice {
    hwnd: isize,
}

struct Shown {
    said: Said,
    scale: f32,
    began: std::time::Instant,
}

impl Notice {
    /// Shows it; back once it is on screen. `None` when Windows gives no window: nothing depends on it.
    pub fn show(said: Said) -> Option<Self> {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new().name("first-window".into()).spawn(move || run(said, &tx)).ok()?;
        rx.recv_timeout(std::time::Duration::from_secs(2)).ok().flatten().map(|hwnd| Self { hwnd })
    }
}

impl Drop for Notice {
    fn drop(&mut self) {
        // SAFETY: a message to our own window, which its own thread ends.
        unsafe {
            let _ = PostMessageW(Some(HWND(self.hwnd as *mut _)), LEAVE, WPARAM(0), LPARAM(0));
        }
    }
}

fn run(said: Said, tx: &std::sync::mpsc::Sender<Option<isize>>) {
    // SAFETY: a window class and a window of this thread, ended by this thread; `shown` outlives the window.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(monitor, &mut info);
        let (mut x, mut y) = (96u32, 96u32);
        let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        let scale = x.max(1) as f32 / 96.0;
        let [w, h] = said.size.map(|v| (v * scale).round() as i32);
        let m = info.rcMonitor;
        let at = [m.left + (m.right - m.left - w) / 2, m.top + (m.bottom - m.top - h) / 2];
        let Ok(module) = GetModuleHandleW(None) else {
            let _ = tx.send(None);
            return;
        };
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(proc),
            hInstance: module.into(),
            // The program's own icon (resource 1).
            hIcon: LoadIconW(Some(module.into()), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("OrbitersFirstWindow"),
            ..Default::default()
        };
        // (0 when it is registered already: a second notice of this process uses it.)
        RegisterClassW(&class);
        let title = HSTRING::from(said.title.as_str());
        let (style, show) = if said.aside { (WS_EX_APPWINDOW | WS_EX_TOPMOST, SW_SHOWNOACTIVATE) } else { (WS_EX_APPWINDOW, SW_SHOW) };
        let made = CreateWindowExW(style, class.lpszClassName, &title, WS_POPUP, at[0], at[1], w, h, None, None, Some(module.into()), None);
        let Ok(hwnd) = made else {
            let _ = tx.send(None);
            return;
        };
        let shown = Box::new(Shown { said, scale, began: std::time::Instant::now() });
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &*shown as *const Shown as isize);
        round(hwnd);
        cloak(hwnd, true);
        let _ = ShowWindow(hwnd, show);
        let dc = GetDC(Some(hwnd));
        paint(hwnd, dc, &shown);
        let _ = GdiFlush();
        ReleaseDC(Some(hwnd), dc);
        cloak(hwnd, false);
        SetTimer(Some(hwnd), 1, 16, None);
        let _ = tx.send(Some(hwnd.0 as isize));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(shown);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: the window's own procedure, on its own thread; the pointer is `run`'s box, or null before it is set.
    unsafe {
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_TIMER => {
                let _ = InvalidateRect(Some(hwnd), None, false);
                return LRESULT(0);
            }
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                if let Some(shown) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shown).as_ref() {
                    paint(hwnd, dc, shown);
                }
                let _ = EndPaint(hwnd, &ps);
                return LRESULT(0);
            }
            // (one aside is out of the way at once)
            WM_LBUTTONUP | WM_CLOSE if (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Shown).as_ref().is_some_and(|s| s.said.aside) => {
                let _ = ShowWindow(hwnd, SW_HIDE);
                return LRESULT(0);
            }
            // What it says goes on whether it is closed or not: it leaves when it is over.
            WM_CLOSE => return LRESULT(0),
            LEAVE => {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// Where the bar's moving part is, `t` seconds in: from and to, of the bar's length.
fn sweep(t: f32) -> (f32, f32) {
    let k = (t / SWEEP).fract();
    let eased = k * k * (3.0 - 2.0 * k);
    let head = eased * 1.35;
    ((head - 0.35).clamp(0.0, 1.0), head.clamp(0.0, 1.0))
}

fn paint(hwnd: HWND, dc: HDC, shown: &Shown) {
    let px = |v: f32| (v * shown.scale).round() as i32;
    let said = &shown.said;
    // SAFETY: everything made here is let go here; the picture is put on `dc` whole.
    unsafe {
        let mut r = RECT::default();
        if GetClientRect(hwnd, &mut r).is_err() {
            return;
        }
        let back = CreateCompatibleDC(Some(dc));
        let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
        let before = SelectObject(back, bitmap.into());
        fill(back, &r, said.ground);
        let font = CreateFontW(
            -px(20.0), 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, CLEARTYPE_QUALITY, 0,
            w!("Segoe UI"), // i18n: not shown (a font's name)
        );
        let font_before = SelectObject(back, font.into());
        SetBkMode(back, TRANSPARENT);
        SetTextColor(back, colorref(said.words));
        let middle = r.bottom / 2;
        let mut text: Vec<u16> = said.text.encode_utf16().collect();
        let mut at = RECT { left: px(40.0), top: middle - px(44.0), right: r.right - px(40.0), bottom: middle + px(16.0) };
        DrawTextW(back, &mut text, &mut at, DT_CENTER | DT_WORDBREAK | DT_NOPREFIX);
        let long = px(220.0);
        let left = (r.right - long) / 2;
        let bar = RECT { left, top: middle + px(24.0), right: left + long, bottom: middle + px(27.0) };
        let mix = |a: u8, b: u8| ((u16::from(a) * 5 + u16::from(b)) / 6) as u8;
        let (g, f) = (said.ground, said.words);
        fill(back, &bar, egui::Color32::from_rgb(mix(g.r(), f.r()), mix(g.g(), f.g()), mix(g.b(), f.b())));
        let (from, to) = sweep(shown.began.elapsed().as_secs_f32());
        fill(back, &RECT { left: left + (long as f32 * from) as i32, right: left + (long as f32 * to) as i32, ..bar }, said.accent);
        let _ = BitBlt(dc, 0, 0, r.right, r.bottom, Some(back), 0, 0, SRCCOPY);
        SelectObject(back, font_before);
        let _ = DeleteObject(font.into());
        SelectObject(back, before);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(back);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_given_to_windows_blue_first() {
        assert_eq!(colorref(egui::Color32::from_rgb(1, 2, 3)).0, 0x0003_0201);
    }

    #[test]
    fn the_bar_stays_on_its_length_and_starts_again() {
        for i in 0..200 {
            let (from, to) = sweep(i as f32 * 0.02);
            assert!((0.0..=1.0).contains(&from) && (0.0..=1.0).contains(&to) && from <= to, "{i}: {from} {to}");
        }
        assert_eq!(sweep(0.0), sweep(SWEEP * 2.0));
    }
}
