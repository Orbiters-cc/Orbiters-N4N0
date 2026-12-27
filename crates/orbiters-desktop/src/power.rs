//! What the computer runs on: its battery, and whether it is saving it.

use std::time::{Duration, Instant};

/// `(on its battery, saving it)`, asked again every ten seconds at most (a page draws by it). Whatever the computer that runs
/// the tests has: neither.
pub(crate) fn now() -> (bool, bool) {
    if cfg!(test) {
        return (false, false);
    }
    static SEEN: parking_lot::Mutex<Option<(Instant, (bool, bool))>> = parking_lot::Mutex::new(None);
    let mut seen = SEEN.lock();
    match *seen {
        Some((at, power)) if at.elapsed() < Duration::from_secs(10) => power,
        _ => seen.insert((Instant::now(), (on_battery(), saves_battery()))).1,
    }
}

#[cfg(windows)]
fn status() -> Option<windows::Win32::System::Power::SYSTEM_POWER_STATUS> {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: the OS writes to this local structure only for the call.
    unsafe { GetSystemPowerStatus(&mut status) }.ok().map(|()| status)
}

pub(crate) fn on_battery() -> bool {
    #[cfg(target_os = "macos")]
    return !crate::mac_display::on_power();
    #[cfg(windows)]
    return status().is_some_and(|s| s.ACLineStatus == 0);
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}

/// Battery saver (Windows), Low Power Mode (a Mac).
fn saves_battery() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_foundation::NSProcessInfo::processInfo().isLowPowerModeEnabled();
    #[cfg(windows)]
    return status().is_some_and(|s| s.SystemStatusFlag == 1);
    #[cfg(not(any(windows, target_os = "macos")))]
    false
}
