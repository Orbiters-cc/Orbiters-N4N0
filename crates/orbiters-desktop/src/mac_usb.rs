//! Whether a Meta headset hangs on this Mac's USB, from the list macOS keeps of what is plugged in: the maker's number alone is read, no serial and no name.
//! It tells a cable that carries data from one that only charges, which obelisk-cli's look (`adb`) cannot while Developer Mode is off.

/// Meta's (Oculus') number among USB's makers.
#[cfg(target_os = "macos")]
const META: i64 = 0x2833;

/// Whether one is there; `None` when macOS did not say.
pub fn headset() -> Option<bool> {
    #[cfg(target_os = "macos")]
    return any(c"IOUSBHostDevice", "idVendor", META);
    #[cfg(not(target_os = "macos"))]
    None
}

/// Whether a device of `class` has `number` under `name` in macOS' own list. Reads only: no device is opened, so nothing is asked of the person.
#[cfg(target_os = "macos")]
fn any(class: &std::ffi::CStr, name: &str, number: i64) -> Option<bool> {
    use objc2_core_foundation::CFString;
    use std::ffi::{c_char, c_void};
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOServiceMatching(name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingServices(port: u32, matching: *mut c_void, found: *mut u32) -> i32;
        fn IOIteratorNext(iterator: u32) -> u32;
        fn IORegistryEntryCreateCFProperty(entry: u32, key: *const c_void, allocator: *const c_void, options: u32) -> *const c_void;
        fn IOObjectRelease(object: u32) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFGetTypeID(object: *const c_void) -> usize;
        fn CFNumberGetTypeID() -> usize;
        fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> u8;
        fn CFRelease(object: *const c_void);
    }
    const SINT64: isize = 4;
    let key = CFString::from_str(name);
    // SAFETY: the matching dictionary is taken over by the call it goes to; every object and property macOS hands out is released once, a property read as a
    // number only when it is one.
    unsafe {
        let matching = IOServiceMatching(class.as_ptr());
        let mut found = 0;
        if matching.is_null() || IOServiceGetMatchingServices(0, matching, &mut found) != 0 {
            return None;
        }
        let mut seen = false;
        loop {
            let device = IOIteratorNext(found);
            if device == 0 {
                break;
            }
            let value = IORegistryEntryCreateCFProperty(device, (&raw const *key).cast(), std::ptr::null(), 0);
            if !value.is_null() {
                let mut read = 0i64;
                seen |= CFGetTypeID(value) == CFNumberGetTypeID() && CFNumberGetValue(value, SINT64, (&raw mut read).cast()) != 0 && read == number;
                CFRelease(value);
            }
            IOObjectRelease(device);
        }
        IOObjectRelease(found);
        Some(seen)
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    /// The real list, by hand: `--ignored`. It answers with nothing plugged in too, and a number that is there is found (a laptop's battery says one).
    #[test]
    #[ignore = "reads this Mac's own devices"]
    fn macos_answers_and_a_number_there_is_found() {
        println!("headset on USB: {:?}", super::headset());
        assert!(super::headset().is_some());
        assert_eq!(super::any(c"AppleSmartBattery", "MaxCapacity", 100), Some(true));
        assert_eq!(super::any(c"AppleSmartBattery", "MaxCapacity", -7), Some(false));
    }
}
