//! The window comes back as it was left (batch 1228 N5, a user: "i'd love it if orbiters could remember the window size/state
//! when reopening both from entirely closed & from tray"). The window is a process of its own that ends when it closes, to the
//! tray or for good, and each start made it again at 1280 × 820 in the middle of the main screen: both ways back lost it.
//!
//! While it runs, its place as the person left it is kept in `window-place.json` beside the settings: the rectangle it has when
//! neither maximised nor minimised (in the screen's pixels), the display scale of the screen it was on, and whether it was
//! maximised. Minimised, what it was before is kept: it never comes back minimised (a start with Windows goes to the tray
//! without a window at all, as before). The next window process puts it back before it is first shown, fitted to the screens
//! there are now ([`fit`]): on the screen it was on if that screen is still there, else on the main screen; never larger than
//! the screen's free area, never with any of its title bar out of reach; its size kept in the screen's own scale when that
//! changed. With no file (the first start ever) the window opens as it always did.

use serde::{Deserialize, Serialize};

/// The window's title bar, in points: what must stay on a screen for it to be dragged back.
pub const TITLE_PT: i32 = 40;
/// The window's least size, in points (as `window.rs` makes it).
pub const MIN_PT: [i32; 2] = [1040, 700];

/// A rectangle in the screen's pixels: left, top, right, bottom.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Px {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Px {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self { left, top, right, bottom }
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    fn overlap(&self, other: &Px) -> i64 {
        let w = (self.right.min(other.right) - self.left.max(other.left)).max(0) as i64;
        let h = (self.bottom.min(other.bottom) - self.top.max(other.top)).max(0) as i64;
        w * h
    }
    #[cfg(test)]
    fn contains(&self, other: &Px) -> bool {
        other.left >= self.left && other.right <= self.right && other.top >= self.top && other.bottom <= self.bottom
    }
}

/// Where the window was left.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Its rectangle when neither maximised nor minimised (what it comes back to from maximised, too).
    pub rect: Px,
    /// The display scale of the screen it was on (1.0 at 96 dpi).
    pub scale: f32,
    pub maximized: bool,
}

/// A screen as it is now: its free area (without the taskbar) and its display scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub work: Px,
    pub scale: f32,
    pub primary: bool,
}

/// `saved` put on the screens there are now: its own screen when it is still there (the one it overlaps most), else the main
/// one. Kept as it was when it fits there with its whole title bar; else no larger than the screen's free area and moved onto
/// it. None when there is no screen at all.
pub fn fit(saved: &Placement, screens: &[Screen]) -> Option<Placement> {
    let own = screens.iter().filter(|s| s.work.overlap(&saved.rect) > 0).max_by_key(|s| s.work.overlap(&saved.rect));
    let gone = own.is_none();
    let screen = own.or_else(|| screens.iter().find(|s| s.primary)).or_else(|| screens.first())?;
    let saved_scale = if saved.scale.is_finite() && saved.scale > 0.1 { saved.scale } else { 1.0 };
    let k = screen.scale / saved_scale;
    let scaled = |v: i32| (v as f32 * k).round() as i32;
    let least = [(MIN_PT[0] as f32 * screen.scale).round() as i32, (MIN_PT[1] as f32 * screen.scale).round() as i32];
    let work = screen.work;
    let w = scaled(saved.rect.width()).max(least[0]).min(work.width());
    let h = scaled(saved.rect.height()).max(least[1]).min(work.height());
    let (mut left, mut top) = (saved.rect.left, saved.rect.top);
    if gone {
        // Its screen is gone: in the middle of the main one.
        left = work.left + (work.width() - w) / 2;
        top = work.top + (work.height() - h) / 2;
    }
    let title = (TITLE_PT as f32 * screen.scale).round() as i32;
    if !reachable(&Px::new(left, top, left + w, top + title), screens) {
        // Some of its title bar would be out of reach (off the screens, or under a taskbar): onto its screen's free area.
        left = left.clamp(work.left, work.right - w);
        top = top.clamp(work.top, work.bottom - h);
    }
    Some(Placement { rect: Px::new(left, top, left + w, top + h), scale: screen.scale, maximized: saved.maximized })
}

/// Whether so little of the title bar of a window at `rect` is on a screen that the person cannot take hold of it (its screen was taken
/// away under it). A window dragged partly off by the person is not.
pub fn lost(rect: &Px, scale: f32, screens: &[Screen]) -> bool {
    let pt = |v: i32| (v as f32 * scale).round() as i32;
    let bar = Px::new(rect.left, rect.top, rect.right, rect.top + pt(TITLE_PT));
    let held = |s: &Screen| {
        let wide = bar.right.min(s.work.right) - bar.left.max(s.work.left);
        let high = bar.bottom.min(s.work.bottom) - bar.top.max(s.work.top);
        wide >= pt(120).min(rect.width()) && high >= pt(TITLE_PT) / 2
    };
    !screens.is_empty() && !screens.iter().any(held)
}

/// Whether all of `bar` is on the screens' free areas (one screen or several side by side).
fn reachable(bar: &Px, screens: &[Screen]) -> bool {
    let on = |x: i32, y: i32| screens.iter().any(|s| x >= s.work.left && x < s.work.right && y >= s.work.top && y < s.work.bottom);
    (0..=16).all(|i| {
        let x = (bar.left + bar.width() * i / 16).min(bar.right - 1);
        on(x, bar.top) && on(x, bar.bottom - 1)
    })
}

/// What the window is now, as the platform says it (see [`Tracker::follow`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    /// Its rectangle as it is on screen (maximised or not).
    pub rect: Px,
    pub scale: f32,
    pub maximized: bool,
    pub minimized: bool,
}

/// Keeps the window's place as the person leaves it, and says when it should be written.
#[derive(Default)]
pub struct Tracker {
    kept: Option<Placement>,
    written: Option<Placement>,
    /// Where it stood before the move that goes on, and when it was last seen to move ([`Tracker::follow_animated`]).
    stood: Option<Placement>,
    moved_at: f64,
}

/// A window that has not moved for this long, in seconds, stands: macOS takes a fifth of a second to maximise one, a step each frame.
#[cfg(any(target_os = "macos", test))]
const STANDS_AFTER: f64 = 0.4;

impl Tracker {
    /// Starts from what was put back (or nothing, on a first start).
    pub fn from(placed: Option<Placement>) -> Self {
        Self { kept: placed, written: placed, stood: placed, moved_at: f64::NEG_INFINITY }
    }

    /// The window as it is now: kept unless minimised (what it was before stays); a maximised window keeps the rectangle it
    /// had before, which is where it comes back to.
    pub fn follow(&mut self, now: Now) {
        if now.minimized || now.rect.width() <= 0 || now.rect.height() <= 0 {
            return;
        }
        let rect = if now.maximized { self.kept.map_or(now.rect, |k| k.rect) } else { now.rect };
        let scale = if now.maximized { self.kept.map_or(now.scale, |k| k.scale) } else { now.scale };
        self.kept = Some(Placement { rect, scale, maximized: now.maximized });
    }

    /// [`Tracker::follow`] where the system grows a window to its maximised size step by step: the steps are no place the person left it
    /// at, so once maximised it keeps where it stood before the first of them. `at`: now, in seconds.
    #[cfg(any(target_os = "macos", test))]
    pub fn follow_animated(&mut self, now: Now, at: f64) {
        let before = self.kept;
        if now.maximized {
            if let Some(b) = before.filter(|b| !b.maximized) {
                self.kept = if at - self.moved_at > STANDS_AFTER { Some(b) } else { self.stood.or(Some(b)) };
            }
            return self.follow(now);
        }
        self.follow(now);
        if self.kept != before {
            if at - self.moved_at > STANDS_AFTER {
                self.stood = before;
            }
            self.moved_at = at;
        }
    }

    /// What should be written now (it changed since the last write).
    pub fn unwritten(&self) -> Option<Placement> {
        self.kept.filter(|k| Some(*k) != self.written)
    }

    pub fn wrote(&mut self, placement: Placement) {
        self.written = Some(placement);
    }
}

/// What a Mac says of the window itself: egui knows whether it is maximised only from when it was made (winit's own question changes the
/// window's style for a moment, which its events do not bear; a titled window that can be resized answers without that).
#[cfg(target_os = "macos")]
pub mod mac {
    use objc2::rc::Retained;
    use objc2_app_kit::{NSView, NSWindow};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::cell::RefCell;

    thread_local! {
        static WINDOW: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
    }

    /// Said once, on the thread that draws.
    pub fn is(window: &impl HasWindowHandle) {
        let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|handle| handle.as_raw()) else { return };
        // SAFETY: eframe's view, alive while it makes the app, on the main thread.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        WINDOW.set(view.window());
    }

    pub fn maximized() -> bool {
        WINDOW.with_borrow(|window| window.as_ref().is_some_and(|window| window.isZoomed()))
    }
}

/// Whether the window is maximised.
pub fn maximized(ctx: &egui::Context) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = ctx;
        mac::maximized()
    }
    #[cfg(not(target_os = "macos"))]
    ctx.input(|i| i.viewport().maximized == Some(true))
}

/// The file it is kept in.
fn file() -> std::path::PathBuf {
    orbiters_core::paths::config_dir().join("window-place.json")
}

/// The place kept, if any.
pub fn load() -> Option<Placement> {
    // (in a moment, or as by default: the window waits for it)
    let read = orbiters_core::at_hand::within(|| std::fs::read(file()).ok());
    if read.is_none() {
        NOT_READ.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    serde_json::from_slice(&read??).ok()
}

/// The file did not answer: the window is where it opens by default, and that is not where the person left it.
static NOT_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Keeps `placement` (best effort: the next start opens as by default without it).
pub fn save(placement: &Placement) -> bool {
    // (the first place of a window that was put nowhere: what is kept stays, until the person moves it)
    if NOT_READ.swap(false, std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    let placement = *placement;
    orbiters_core::at_hand::within(move || keep(&placement)).unwrap_or(false)
}

fn keep(placement: &Placement) -> bool {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let Ok(text) = serde_json::to_vec_pretty(placement) else { return false };
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)).is_ok()
}

/// The window's place on Windows: read from the window, the screens, and put back.
#[cfg(windows)]
pub mod win {
    use super::{Now, Placement, Px, Screen};
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
    /// `MONITORINFO::dwFlags`: the main screen.
    const MONITORINFOF_PRIMARY: u32 = 1;
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsIconic, IsZoomed, SetWindowPos, ShowWindow, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE, SW_MAXIMIZE};

    fn px(r: RECT) -> Px {
        Px::new(r.left, r.top, r.right, r.bottom)
    }

    /// The screens there are now.
    pub fn screens() -> Vec<Screen> {
        unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
            // SAFETY: `out` is the vector `screens` passed, alive for the enumeration.
            let out = unsafe { &mut *(out.0 as *mut Vec<Screen>) };
            let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            // SAFETY: plain queries of a monitor Windows handed over.
            if unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
                let (mut x, mut y) = (96u32, 96u32);
                let dpi = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) }.map_or(96, |_| x.max(1));
                out.push(Screen { work: px(info.rcWork), scale: dpi as f32 / 96.0, primary: info.dwFlags & MONITORINFOF_PRIMARY != 0 });
            }
            true.into()
        }
        let mut screens: Vec<Screen> = Vec::new();
        // SAFETY: the callback writes only into `screens` while this call runs.
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut screens as *mut Vec<Screen> as isize));
        }
        screens
    }

    /// The window as it is now.
    pub fn now(hwnd: isize) -> Option<Now> {
        if hwnd == 0 {
            return None;
        }
        let hwnd = HWND(hwnd as *mut _);
        let mut r = RECT::default();
        // SAFETY: plain queries of our own window.
        unsafe {
            GetWindowRect(hwnd, &mut r).ok()?;
            let dpi = GetDpiForWindow(hwnd).max(1);
            Some(Now { rect: px(r), scale: dpi as f32 / 96.0, maximized: IsZoomed(hwnd).as_bool(), minimized: IsIconic(hwnd).as_bool() })
        }
    }

    /// Where the app's window of process `pid` stands, seen from outside, in the log's own words: none of its windows is asked anything.
    pub fn stands(pid: u32) -> &'static str {
        use crate::win_cover::{visibility_of, Visibility};
        use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetForegroundWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible};
        unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
            // SAFETY: `out` is the triple of the call below, alive while it runs; the rest are queries.
            unsafe {
                let (pid, largest, found) = &mut *(out.0 as *mut (u32, i64, isize));
                let (mut of, mut r) = (0u32, RECT::default());
                GetWindowThreadProcessId(hwnd, Some(&mut of));
                if of == *pid && GetWindowTextLengthW(hwnd) > 0 && GetWindowRect(hwnd, &mut r).is_ok() {
                    let size = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
                    if size > *largest {
                        (*largest, *found) = (size, hwnd.0 as isize);
                    }
                }
            }
            true.into()
        }
        let mut looked = (pid, 0i64, 0isize);
        // SAFETY: the callback writes only into `looked` while this call runs.
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut looked as *mut (u32, i64, isize) as isize));
        }
        let raw = looked.2;
        let Some(now) = now(raw) else { return "nowhere" }; // i18n: not shown (the log)
        let hwnd = HWND(raw as *mut _);
        let mut cloaked = 0u32;
        // SAFETY: queries of a window.
        let (shown, first) = unsafe {
            let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, (&raw mut cloaked).cast(), size_of::<u32>() as u32);
            (IsWindowVisible(hwnd).as_bool(), GetForegroundWindow() == hwnd)
        };
        match visibility_of(raw) {
            _ if now.minimized => "in the taskbar",                          // i18n: not shown (the log)
            _ if !shown => "hidden",                                         // i18n: not shown (the log)
            _ if cloaked != 0 => "on another of Windows' desktops",          // i18n: not shown (the log)
            _ if super::lost(&now.rect, now.scale, &screens()) => "where no screen is", // i18n: not shown (the log)
            Visibility::Occluded => orbiters_core::diagnostics::WINDOW_BEHIND,
            _ if first => "before the others",                               // i18n: not shown (the log)
            _ => "on the screen, another one has the keyboard",              // i18n: not shown (the log)
        }
    }

    /// The window to the taskbar (a made-up fault: `window_up::test_word`).
    pub fn minimize(hwnd: isize) {
        use windows::Win32::UI::WindowsAndMessaging::SW_MINIMIZE;
        // SAFETY: our own window, from its own thread.
        let _ = unsafe { ShowWindow(HWND(hwnd as *mut _), SW_MINIMIZE) };
    }

    /// Puts the window (not yet shown) where `placement` says. Twice: the first move may take it to a screen of another scale,
    /// whose own resize then follows; the second sets the size in that scale. Maximised, it is maximised there (and hidden again
    /// at once: it shows with its first frame, as always).
    pub fn put(hwnd: isize, placement: &Placement) {
        if hwnd == 0 {
            return;
        }
        let hwnd = HWND(hwnd as *mut _);
        let r = placement.rect;
        // SAFETY: our own window, from its own thread.
        unsafe {
            for _ in 0..2 {
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.width(), r.height(), SWP_NOZORDER | SWP_NOACTIVATE);
            }
            if placement.maximized {
                let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(l: i32, t: i32, r: i32, b: i32, scale: f32, primary: bool) -> Screen {
        Screen { work: Px::new(l, t, r, b), scale, primary }
    }

    fn placed(l: i32, t: i32, w: i32, h: i32, scale: f32, maximized: bool) -> Placement {
        Placement { rect: Px::new(l, t, l + w, t + h), scale, maximized }
    }

    /// One 1080p screen (its taskbar at the bottom) and a second one at its right.
    fn two() -> Vec<Screen> {
        vec![screen(0, 0, 1920, 1040, 1.0, true), screen(1920, 0, 3840, 1040, 1.0, false)]
    }

    #[test]
    fn comes_back_where_it_was_left() {
        let left = placed(200, 120, 1400, 900, 1.0, false);
        assert_eq!(fit(&left, &two()), Some(left), "resized and moved on the main screen");
        let there = placed(2100, 60, 1500, 950, 1.0, false);
        assert_eq!(fit(&there, &two()), Some(there), "on the second screen");
        let max = placed(2100, 60, 1500, 950, 1.0, true);
        assert_eq!(fit(&max, &two()), Some(max), "maximised there, its rectangle kept to come back to");
    }

    #[test]
    fn a_screen_gone_brings_it_back_on_the_main_one_whole() {
        let there = placed(2100, 60, 1500, 950, 1.0, true);
        let one = vec![screen(0, 0, 1920, 1040, 1.0, true)];
        let back = fit(&there, &one).unwrap();
        assert!(one[0].work.contains(&back.rect), "{back:?}");
        assert_eq!((back.rect.width(), back.rect.height()), (1500, 950));
        assert!(back.maximized, "maximised on the screen there is");
    }

    /// Batch 1277: opened again, a window whose screen went away under it is put back; one the person dragged partly off stays.
    #[test]
    fn a_window_away_from_every_screen_is_told_from_one_dragged_off() {
        let one = [screen(0, 0, 1920, 1040, 1.0, true)];
        let is = |l, t| lost(&Px::new(l, t, l + 1400, t + 900), 1.0, &one);
        assert!(is(2100, 60) && is(-1390, 60) && is(300, -500) && is(300, 1035) && is(-32000, -32000));
        assert!(!is(300, 100) && !is(1500, 100) && !is(-1000, 100) && !is(300, 1000));
        assert!(!lost(&Px::new(5000, 0, 6400, 900), 1.0, &[]), "no screen at all: nothing to put it on");
    }

    #[test]
    fn its_title_bar_is_always_in_reach() {
        // Dragged mostly above the top of the screen, or past its right edge, or under the taskbar.
        for left in [placed(300, -500, 1400, 900, 1.0, false), placed(1700, 100, 1400, 900, 1.0, false), placed(300, 1020, 1400, 900, 1.0, false)] {
            let back = fit(&left, &[screen(0, 0, 1920, 1040, 1.0, true)]).unwrap();
            let bar = Px::new(back.rect.left, back.rect.top, back.rect.right, back.rect.top + TITLE_PT);
            assert!(Px::new(0, 0, 1920, 1040).contains(&bar), "{left:?} -> {back:?}");
        }
        // Across two screens with its whole title bar on them: kept as it was.
        let across = placed(1500, 100, 1000, 800, 1.0, false);
        assert_eq!(fit(&across, &two()).unwrap().rect.left, 1500);
    }

    #[test]
    fn never_larger_than_the_screen_and_never_smaller_than_the_window_allows() {
        let big = placed(0, 0, 3000, 2000, 1.0, false);
        let back = fit(&big, &[screen(0, 0, 1920, 1040, 1.0, true)]).unwrap();
        assert_eq!((back.rect.width(), back.rect.height()), (1920, 1040));
        let tiny = placed(10, 10, 300, 200, 1.0, false);
        let back = fit(&tiny, &[screen(0, 0, 1920, 1040, 1.0, true)]).unwrap();
        assert_eq!((back.rect.width(), back.rect.height()), (1040, 700));
    }

    #[test]
    fn another_display_scale_keeps_its_size_in_points() {
        // Left at 100 %, the screen is at 150 % now: one and a half times the pixels, as large to the eye.
        let left = placed(100, 100, 1200, 800, 1.0, false);
        let back = fit(&left, &[screen(0, 0, 2560, 1400, 1.5, true)]).unwrap();
        assert_eq!((back.rect.width(), back.rect.height()), (1800, 1200));
        assert_eq!(back.scale, 1.5);
    }

    #[test]
    fn no_screen_no_place() {
        assert_eq!(fit(&placed(0, 0, 1280, 820, 1.0, false), &[]), None);
    }

    #[test]
    fn minimised_or_maximised_keeps_the_rectangle_to_come_back_to() {
        let mut t = Tracker::from(None);
        let normal = Px::new(100, 100, 1500, 1000);
        t.follow(Now { rect: normal, scale: 1.0, maximized: false, minimized: false });
        assert_eq!(t.unwritten(), Some(placed(100, 100, 1400, 900, 1.0, false)));
        t.wrote(t.unwritten().unwrap());
        assert_eq!(t.unwritten(), None, "nothing new to write");
        // Maximised: its rectangle before is what it comes back to.
        t.follow(Now { rect: Px::new(-8, -8, 1928, 1048), scale: 1.0, maximized: true, minimized: false });
        assert_eq!(t.unwritten(), Some(placed(100, 100, 1400, 900, 1.0, true)));
        t.wrote(t.unwritten().unwrap());
        // Minimised (to the taskbar, or before it closed to the tray): what it was before stays, never minimised.
        t.follow(Now { rect: Px::new(-32000, -32000, -31840, -31972), scale: 1.0, maximized: false, minimized: true });
        assert_eq!(t.unwritten(), None);
        // Restored and moved: kept.
        t.follow(Now { rect: Px::new(300, 200, 1700, 1100), scale: 1.0, maximized: false, minimized: false });
        assert_eq!(t.unwritten(), Some(placed(300, 200, 1400, 900, 1.0, false)));
    }

    /// A Mac maximises a window in steps, each of which is seen: it comes back maximised, and from that to where it stood before them.
    #[test]
    fn the_steps_to_maximised_are_not_where_it_was_left() {
        let at = |l, t, r, b, maximized| Now { rect: Px::new(l, t, r, b), scale: 2.0, maximized, minimized: false };
        let left = placed(95, 49, 1280, 820, 2.0, false);
        // (Put back on start, or moved there by hand a while ago.)
        for mut t in [Tracker::from(Some(left)), {
            let mut t = Tracker::from(None);
            t.follow_animated(at(300, 60, 1500, 880, false), 1.0);
            t.follow_animated(at(95, 49, 1375, 869, false), 1.1);
            t
        }] {
            t.follow_animated(at(95, 49, 1375, 869, false), 5.0);
            t.follow_animated(at(60, 43, 1410, 870, false), 9.0);
            t.follow_animated(at(10, 35, 1460, 871, false), 9.1);
            for seen in [9.2, 9.3, 30.0] {
                t.follow_animated(at(0, 33, 1470, 871, true), seen);
                assert_eq!(t.unwritten(), Some(Placement { maximized: true, ..left }));
            }
            // Given back its size, in steps too, then moved by hand.
            t.follow_animated(at(50, 40, 1420, 870, false), 31.0);
            t.follow_animated(at(95, 49, 1375, 869, false), 31.2);
            assert_eq!(t.kept, Some(left));
            t.follow_animated(at(120, 49, 1400, 869, false), 40.0);
            assert_eq!(t.kept, Some(placed(120, 49, 1280, 820, 2.0, false)));
        }
    }
}
