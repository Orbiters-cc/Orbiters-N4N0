//! How many frames a second the screen the window is on shows at most: the line a frame time is held against (`crate::live_graph`).
//! Asked while the window draws, at most once a second, so that a move to another screen or a changed rate is followed. A Mac's
//! variable-rate screen says its highest. Where the system does not say (Linux), it is not known, and nothing is drawn from a guess.

/// How often it is asked at most, seconds of egui's time.
const EVERY: f64 = 1.0;

fn key() -> egui::Id {
    egui::Id::unique("orbiters-screen-rate")
}

/// The rate as last asked, Hz.
pub fn now(ctx: &egui::Context) -> Option<f32> {
    ctx.data(|d| d.get_temp::<(f64, Option<f32>)>(key())).and_then(|(_, hz)| hz)
}

/// The window draws a frame: asks its screen's rate when that was not done for a second.
pub fn follow(ctx: &egui::Context, frame: &eframe::Frame) {
    let at = ctx.input(|i| i.time);
    if ctx.data(|d| d.get_temp::<(f64, Option<f32>)>(key())).is_none_or(|(last, _)| at - last >= EVERY || at < last) {
        set(ctx, at, of(frame));
    }
}

fn set(ctx: &egui::Context, at: f64, hz: Option<f32>) {
    ctx.data_mut(|d| d.insert_temp(key(), (at, hz.filter(|hz| sane(*hz)))));
}

/// The pictures of the app: no window, a screen of `hz`.
pub fn pretend(ctx: &egui::Context, hz: f32) {
    set(ctx, f64::MAX, Some(hz));
}

/// 0 and 1 are Windows' "the hardware's own", and no screen shows a thousand.
pub fn sane(hz: f32) -> bool {
    (24.0..=1000.0).contains(&hz)
}

#[cfg(target_os = "macos")]
fn of(frame: &eframe::Frame) -> Option<f32> {
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    let Ok(RawWindowHandle::AppKit(handle)) = frame.window_handle().map(|handle| handle.as_raw()) else { return None };
    // SAFETY: the window's own view, which lives for as long as the frame's handle; asked on the window's thread, where eframe draws.
    let view: &objc2_app_kit::NSView = unsafe { handle.ns_view.cast().as_ref() };
    Some(view.window()?.screen()?.maximumFramesPerSecond() as f32)
}

#[cfg(windows)]
fn of(frame: &eframe::Frame) -> Option<f32> {
    use raw_window_handle::{HasWindowHandle as _, RawWindowHandle};
    let Ok(RawWindowHandle::Win32(handle)) = frame.window_handle().map(|handle| handle.as_raw()) else { return None };
    of_window(Some(windows::Win32::Foundation::HWND(handle.hwnd.get() as *mut _)))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn of(_frame: &eframe::Frame) -> Option<f32> {
    None
}

/// The rate of the monitor showing `hwnd` (or of the primary one).
#[cfg(windows)]
pub fn of_window(hwnd: Option<windows::Win32::Foundation::HWND>) -> Option<f32> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY,
    };
    // SAFETY: plain Win32 display queries with initialized struct sizes.
    unsafe {
        let monitor = match hwnd {
            Some(h) if !h.is_invalid() => MonitorFromWindow(h, MONITOR_DEFAULTTOPRIMARY),
            _ => MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY),
        };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if !GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
            return None;
        }
        let mut mode = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
        let read = EnumDisplaySettingsW(windows::core::PCWSTR(info.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut mode).as_bool();
        read.then_some(mode.dmDisplayFrequency as f32).filter(|hz| sane(*hz))
    }
}
