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
}

#[cfg(target_os = "macos")]
pub use imp::*;

#[cfg(target_os = "macos")]
// (Without the bridge, only the windows on screen are asked for.)
#[cfg_attr(not(feature = "bridge"), allow(dead_code))]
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
        fn CGWindowListCopyWindowInfo(option: u32, relative: u32) -> CFTypeRef;
        fn CGRectMakeWithDictionaryRepresentation(dict: CFTypeRef, rect: *mut CGRect) -> bool;
        static kCGWindowNumber: CFTypeRef;
        static kCGWindowOwnerPID: CFTypeRef;
        static kCGWindowBounds: CFTypeRef;
        static kCGWindowLayer: CFTypeRef;
        static kCGWindowIsOnscreen: CFTypeRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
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

    fn number(dict: CFTypeRef, key: CFTypeRef) -> Option<i64> {
        let mut out = 0i64;
        // SAFETY: the dictionary is alive for the caller's list; the value is a CFNumber when present.
        unsafe {
            let value = CFDictionaryGetValue(dict, key);
            (!value.is_null() && CFNumberGetValue(value, SINT64, &mut out as *mut i64 as *mut c_void)).then_some(out)
        }
    }

    fn list(option: u32) -> Vec<MacWindow> {
        let mut out = Vec::new();
        // SAFETY: the list is ours (copied) and released once; its entries are read while it lives.
        unsafe {
            let array = CGWindowListCopyWindowInfo(option, 0);
            if array.is_null() {
                return out;
            }
            for i in 0..CFArrayGetCount(array) {
                let dict = CFArrayGetValueAtIndex(array, i);
                let (Some(id), Some(owner)) = (number(dict, kCGWindowNumber), number(dict, kCGWindowOwnerPID)) else { continue };
                let mut rect = CGRect::default();
                let bounds = CFDictionaryGetValue(dict, kCGWindowBounds);
                if bounds.is_null() || !CGRectMakeWithDictionaryRepresentation(bounds, &mut rect) {
                    continue;
                }
                let on = CFDictionaryGetValue(dict, kCGWindowIsOnscreen);
                out.push(MacWindow {
                    id: id as u32,
                    owner: owner as u32,
                    x: rect.x,
                    y: rect.y,
                    width: rect.w,
                    height: rect.h,
                    layer: number(dict, kCGWindowLayer).unwrap_or(-1),
                    on_screen: !on.is_null() && CFBooleanGetValue(on),
                });
            }
            CFRelease(array);
        }
        out
    }

    /// Every window, on screen or not, of every process.
    pub fn windows() -> Vec<MacWindow> {
        list(LIST_ALL)
    }

    /// The windows on screen, front to back, those of the desktop left out.
    pub fn on_screen() -> Vec<MacWindow> {
        list(ON_SCREEN_ONLY | EXCLUDE_DESKTOP)
    }

    /// The ordinary window in front of all others now.
    pub fn front_window() -> Option<u32> {
        list(ON_SCREEN_ONLY | EXCLUDE_DESKTOP).into_iter().find(|w| w.layer == 0 && w.width > 1.0 && w.height > 1.0).map(|w| w.id)
    }
}
