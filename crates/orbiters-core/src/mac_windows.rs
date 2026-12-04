//! The windows macOS lists: what the VRChat bridge looks for its game's window in, and what the app's own window is covered by.

/// A window as macOS lists it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MacWindow {
    pub id: u32,
    pub owner: u32,
    /// The frame in points, title bar included.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub layer: i64,
    pub on_screen: bool,
    /// How opaque it is as a whole (1: what it holds may still be clear in places); `None` when macOS does not say.
    pub alpha: Option<f64>,
}

/// A frame in points: x, y, width, height.
pub type Frame = (f64, f64, f64, f64);

/// The display (of `displays`: id, frame) that `window`'s frame covers the most of; `None` when it covers none.
pub fn most_covered(window: Frame, displays: &[(u32, Frame)]) -> Option<u32> {
    let area = |d: &(f64, f64, f64, f64)| {
        let w = (window.0 + window.2).min(d.0 + d.2) - window.0.max(d.0);
        let h = (window.1 + window.3).min(d.1 + d.3) - window.1.max(d.1);
        w.max(0.0) * h.max(0.0)
    };
    displays.iter().map(|(id, d)| (*id, area(d))).filter(|(_, a)| *a > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

/// Whether the window is its whole display's: the game borderless or full screen.
pub fn whole_display(window: &MacWindow, display: Option<Frame>) -> bool {
    display.is_some_and(|(x, y, w, h)| (window.x - x).abs() < 1.0 && (window.y - y).abs() < 1.0 && (window.width - w).abs() < 1.0 && (window.height - h).abs() < 1.0)
}

/// The title bar the engine's window server gives the game's window, in points.
pub use crate::mac_sight::TITLE_BAR_POINTS;

/// The title bar of a window, in points: none when the window covers its whole display (the game borderless or full
/// screen), else the engine's 32.
pub fn title_points(window: &MacWindow, display: Option<Frame>) -> f64 {
    if whole_display(window, display) {
        0.0
    } else {
        TITLE_BAR_POINTS
    }
}

/// The rows of a window capture that are its title bar of `title` points, at the capture's own size: a capture of a frame
/// `frame_height` points high `image_height` pixels tall.
pub fn title_rows(image_height: u32, frame_height: f64, title: f64) -> u32 {
    if frame_height <= title || title <= 0.0 {
        return 0;
    }
    ((image_height as f64) * title / frame_height).round() as u32
}

/// Backing pixels per point of a display mode `pixel_width` pixels wide drawn `point_width` points wide (at least 1).
pub fn mode_scale(pixel_width: usize, point_width: usize) -> f64 {
    if point_width == 0 || pixel_width == 0 {
        return 1.0;
    }
    (pixel_width as f64 / point_width as f64).max(1.0)
}

#[cfg(not(target_os = "macos"))]
mod portable {
    /// Elsewhere nothing of macOS is asked.
    pub fn screen_recording() -> Option<bool> {
        None
    }
    pub fn ask_screen_recording() {}
}
#[cfg(not(target_os = "macos"))]
pub use portable::*;

#[cfg(target_os = "macos")]
pub use imp::*;

#[cfg(target_os = "macos")]
mod imp {
    use super::MacWindow;
    use std::ffi::c_void;

    type CFTypeRef = *const c_void;
    type CFIndex = isize;

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct CGRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
        fn CGRequestScreenCaptureAccess() -> bool;
        fn CGDisplayCopyDisplayMode(display: u32) -> CFTypeRef;
        fn CGDisplayModeGetWidth(mode: CFTypeRef) -> usize;
        fn CGDisplayModeGetPixelWidth(mode: CFTypeRef) -> usize;
        fn CGDisplayModeRelease(mode: CFTypeRef);
        fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> CFTypeRef;
        fn CGWindowListCreateDescriptionFromArray(windows: CFTypeRef) -> CFTypeRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        static kCGWindowNumber: CFTypeRef;
        static kCGWindowOwnerPID: CFTypeRef;
        static kCGWindowBounds: CFTypeRef;
        static kCGWindowLayer: CFTypeRef;
        static kCGWindowIsOnscreen: CFTypeRef;
        static kCGWindowAlpha: CFTypeRef;
        fn CGMainDisplayID() -> u32;
        fn CGGetDisplaysWithRect(rect: CGRect, max: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayBounds(display: u32) -> CGRect;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayCreate(allocator: CFTypeRef, values: *const CFTypeRef, count: CFIndex, callbacks: CFTypeRef) -> CFTypeRef;
        fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(array: CFTypeRef, index: CFIndex) -> CFTypeRef;
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFNumberGetValue(number: CFTypeRef, kind: CFIndex, out: *mut c_void) -> bool;
        fn CFBooleanGetValue(boolean: CFTypeRef) -> bool;
        fn CFRelease(object: CFTypeRef);
    }

    /// `kCGWindowListOptionAll`, `kCGWindowListOptionOnScreenOnly`, `kCGWindowListExcludeDesktopElements`.
    const LIST_ALL: u32 = 0;
    const ON_SCREEN_ONLY: u32 = 1;
    const EXCLUDE_DESKTOP: u32 = 16;
    /// `kCFNumberSInt64Type`.
    const SINT64: CFIndex = 4;
    /// `kCFNumberFloat64Type`.
    const FLOAT64: CFIndex = 6;

    fn number(dict: CFTypeRef, key: CFTypeRef) -> Option<i64> {
        let mut out = 0i64;
        // SAFETY: the dictionary is alive for the caller's list; the value is a CFNumber when present.
        unsafe {
            let value = CFDictionaryGetValue(dict, key);
            (!value.is_null() && CFNumberGetValue(value, SINT64, &mut out as *mut i64 as *mut c_void)).then_some(out)
        }
    }

    fn list(option: u32) -> Vec<MacWindow> {
        listed(option).0
    }

    /// The windows, and whether that is all of them: the list was given, and every entry of it could be read.
    fn listed(option: u32) -> (Vec<MacWindow>, bool) {
        // SAFETY: a plain query; the list is ours (copied).
        read(unsafe { CGWindowListCopyWindowInfo(option, 0) })
    }

    /// The window `id` alone, on screen or not; `None` when there is none.
    pub fn window(id: u32) -> Option<MacWindow> {
        let ids = [id as usize as CFTypeRef];
        // SAFETY: the array of window numbers (no objects: no callbacks) is ours and released once; the list is ours (copied).
        unsafe {
            let array = CFArrayCreate(std::ptr::null(), ids.as_ptr(), 1, std::ptr::null());
            if array.is_null() {
                return None;
            }
            let list = CGWindowListCreateDescriptionFromArray(array);
            CFRelease(array);
            read(list).0.into_iter().find(|w| w.id == id)
        }
    }

    /// What a list of macOS's says of its windows, and whether every entry could be read. The list is released.
    fn read(array: CFTypeRef) -> (Vec<MacWindow>, bool) {
        let mut out = Vec::new();
        let mut whole = true;
        // SAFETY: the list is the caller's, given over, and released once; its entries are read while it lives.
        unsafe {
            if array.is_null() {
                return (out, false);
            }
            for i in 0..CFArrayGetCount(array) {
                let dict = CFArrayGetValueAtIndex(array, i);
                let (Some(id), Some(owner)) = (number(dict, kCGWindowNumber), number(dict, kCGWindowOwnerPID)) else {
                    whole = false;
                    continue;
                };
                let mut rect = CGRect::default();
                let bounds = CFDictionaryGetValue(dict, kCGWindowBounds);
                if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut rect) {
                    whole = false;
                    continue;
                }
                let on = CFDictionaryGetValue(dict, kCGWindowIsOnscreen);
                let mut alpha = 0f64;
                let opacity = CFDictionaryGetValue(dict, kCGWindowAlpha);
                let alpha = (!opacity.is_null() && CFNumberGetValue(opacity, FLOAT64, &mut alpha as *mut f64 as *mut c_void)).then_some(alpha);
                out.push(MacWindow {
                    id: id as u32,
                    owner: owner as u32,
                    x: rect.x,
                    y: rect.y,
                    width: rect.w,
                    height: rect.h,
                    layer: number(dict, kCGWindowLayer).unwrap_or(-1),
                    on_screen: !on.is_null() && CFBooleanGetValue(on),
                    alpha,
                });
            }
            CFRelease(array);
        }
        (out, whole)
    }

    /// Every window, on screen or not, of every process.
    pub fn windows() -> Vec<MacWindow> {
        list(LIST_ALL)
    }

    /// The windows on screen, front to back, those of the desktop left out; `None` when they could not all be listed.
    pub fn on_screen() -> Option<Vec<MacWindow>> {
        let (windows, whole) = listed(ON_SCREEN_ONLY | EXCLUDE_DESKTOP);
        whole.then_some(windows)
    }

    /// The ordinary window in front of all others now.
    pub fn front_window() -> Option<u32> {
        list(ON_SCREEN_ONLY | EXCLUDE_DESKTOP).into_iter().find(|w| w.layer == 0 && w.width > 1.0 && w.height > 1.0).map(|w| w.id)
    }

    /// The display that shows most of `window` (by the area of each display it covers), else the main one.
    pub fn display_of(window: &MacWindow) -> Option<u32> {
        let rect = CGRect { x: window.x, y: window.y, w: window.width.max(1.0), h: window.height.max(1.0) };
        let mut displays = [0u32; 8];
        let mut count = 0u32;
        // SAFETY: plain queries into buffers of ours.
        unsafe {
            if CGGetDisplaysWithRect(rect, displays.len() as u32, displays.as_mut_ptr(), &mut count) != 0 || count == 0 {
                return Some(CGMainDisplayID());
            }
            let bounds: Vec<(u32, super::Frame)> = displays[..count as usize].iter().map(|d| {
                let b = CGDisplayBounds(*d);
                (*d, (b.x, b.y, b.w, b.h))
            }).collect();
            super::most_covered((window.x, window.y, window.width, window.height), &bounds).or(Some(CGMainDisplayID()))
        }
    }

    /// The frame of the display that shows most of `window`, in points.
    pub fn display_frame(window: &MacWindow) -> Option<super::Frame> {
        let display = display_of(window)?;
        // SAFETY: a plain query.
        let b = unsafe { CGDisplayBounds(display) };
        Some((b.x, b.y, b.w, b.h))
    }

    /// The main display's height, in points: macOS's global coordinates start at its top left, AppKit's at its foot.
    pub fn main_display_height() -> f64 {
        // SAFETY: plain queries.
        unsafe { CGDisplayBounds(CGMainDisplayID()) }.h
    }

    /// Backing pixels per point of the display that shows most of `window` (2 on a Retina display), from its display mode:
    /// `CGDisplayPixelsWide` and `CGDisplayBounds` both count points (1470 on this Mac's 2940-pixel panel).
    pub fn scale_of(window: &MacWindow) -> f64 {
        let Some(display) = display_of(window) else { return 1.0 };
        // SAFETY: plain queries; the mode is released.
        unsafe {
            let mode = CGDisplayCopyDisplayMode(display);
            if mode.is_null() {
                return 1.0;
            }
            let scale = super::mode_scale(CGDisplayModeGetPixelWidth(mode), CGDisplayModeGetWidth(mode));
            CGDisplayModeRelease(mode);
            scale
        }
    }

    /// Whether this process may record the screen (no question is shown).
    pub fn screen_recording() -> Option<bool> {
        // SAFETY: a plain query.
        Some(unsafe { CGPreflightScreenCaptureAccess() })
    }

    /// Asks macOS for Screen Recording for this process: its own question the first time, else nothing but the entry in
    /// System Settings, which is opened for the person to switch it on.
    pub fn ask_screen_recording() {
        // SAFETY: a plain call; macOS shows its own question at most once.
        let allowed = unsafe { CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess() };
        if !allowed {
            let _ = std::process::Command::new("/usr/bin/open").arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture").spawn();
        }
    }
}
