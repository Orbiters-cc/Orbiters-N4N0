//! How many frames a second the screen the window is on shows at most: the line a frame time is held against (`crate::live_graph`).
//! Asked while the window draws, at most once a second, so that a move to another screen or a changed rate is followed. A Mac's
//! variable-rate screen says its highest. Where the system does not say (Linux), it is not known, and nothing is drawn from a guess.

use std::time::Instant;

/// How often it is asked at most, seconds of egui's time.
const EVERY: f64 = 1.0;

fn key() -> egui::Id {
    egui::Id::unique("orbiters-screen-rate")
}

fn began_key() -> egui::Id {
    egui::Id::unique("orbiters-screen-began")
}

fn beat_key() -> egui::Id {
    egui::Id::unique("orbiters-screen-beat")
}

/// The screen's own beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// Seconds from one of its pictures to the next.
    pub period: f64,
    /// When one of them was shown, seconds of egui's time; none where the system does not say.
    pub shown: Option<f64>,
}

/// A frame of the window begins: called before anything else of it, so that egui's time of the frame and the clock are one.
pub fn begin(ctx: &egui::Context) {
    let at = ctx.input(|i| i.time);
    ctx.data_mut(|d| d.insert_temp(began_key(), (Instant::now(), at)));
}

/// Now, seconds of egui's time (which stands still while a frame is made).
pub fn clock(ctx: &egui::Context) -> f64 {
    let time = ctx.input(|i| i.time);
    let began = ctx.data(|d| d.get_temp::<(Instant, f64)>(began_key()));
    began.filter(|b| b.1 == time).map_or(time, |(began, at)| at + began.elapsed().as_secs_f64())
}

/// The beat of the window's screen, where its rate is known.
pub fn beat(ctx: &egui::Context) -> Option<Beat> {
    let period = 1.0 / f64::from(now(ctx)?);
    // (What the desktop is put together at is one screen's. That one's rate is told to a thousandth, the other to a whole number.)
    let own = ctx.data(|d| d.get_temp::<Option<Beat>>(beat_key())).flatten().filter(|b| (b.period / period - 1.0).abs() < 0.02);
    Some(own.unwrap_or(Beat { period, shown: None }))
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
        let composed = composed(clock(ctx));
        ctx.data_mut(|d| d.insert_temp(beat_key(), composed));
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

#[cfg(not(windows))]
fn composed(_now: f64) -> Option<Beat> {
    None
}

/// When Windows last put the desktop together for the screen, and how often it does. `now` is egui's time.
#[cfg(windows)]
fn composed(now: f64) -> Option<Beat> {
    use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let mut info = DWM_TIMING_INFO { cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let (mut ticks, mut second) = (0i64, 0i64);
    // SAFETY: plain queries into values of ours, the size of the one that has one told.
    unsafe {
        DwmGetCompositionTimingInfo(windows::Win32::Foundation::HWND::default(), &mut info).ok()?;
        QueryPerformanceCounter(&mut ticks).ok()?;
        QueryPerformanceFrequency(&mut second).ok()?;
    }
    let (rate, vblank) = (info.rateRefresh, info.qpcVBlank);
    let period = f64::from(rate.uiDenominator) / f64::from(rate.uiNumerator);
    let ago = (ticks as i128 - i128::from(vblank)) as f64 / second as f64;
    (sane((1.0 / period) as f32) && ago.abs() < 1.0).then_some(Beat { period, shown: Some(now - ago) })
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
