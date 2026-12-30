//! Whether nobody uses this computer now: what lets a finished 3D capture train on in the background
//! (crate::controller::improve_ctl). Read from the system's own answers: the time since the last key or movement, the power
//! it runs on, whether a program fills the screen or keeps it on (a film, a game, a call), and what other programs take of the
//! graphics card. The processor is not asked: the worker needs little of it and never goes above other programs there
//! (orbiters_reconstruct::priority), so a computer that compiles all night still improves its captures. Nothing is hooked, recorded or kept.

use std::time::Duration;

/// Whether this system says any of it.
pub const HERE: bool = cfg!(any(windows, target_os = "macos"));

/// How long without a key or a movement before the person counts as away.
pub const AWAY: Duration = Duration::from_secs(5 * 60);
/// What other programs may take of the graphics card, percent, and still leave the computer free. A render or a game takes nearly
/// all of it. The share is of the card at the clock it runs at: at rest (210 of 3105 MHz) a chat program that keeps the last minutes
/// as a clip read 16 %, which stood in the way for good, and is about 1 % once the training has the card at its full clock.
const BUSY_GPU: f32 = 50.0;

/// What the system says of itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub since_input: Duration,
    pub mains: bool,
    pub full_screen: bool,
    /// A program keeps the screen on: a video in a window, a call. (On a Mac also one that listens to the microphone: a call may let the
    /// screen go dark there.)
    pub screen_kept: bool,
    /// Percent, what other programs take of the busiest graphics engine; `None` where it is not known.
    pub gpu: Option<f32>,
}

impl Look {
    /// Nobody is here, and nothing else works. `None`s do not stand in the way.
    pub fn free(&self) -> bool {
        self.since_input >= AWAY && self.mains && !self.full_screen && !self.screen_kept && self.gpu.is_none_or(|p| p < BUSY_GPU)
    }
}

/// Time since the last key, click or movement; `None` where the system does not say (nobody then ever counts as away).
#[cfg(windows)]
pub fn since_input() -> Option<Duration> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: an out-parameter on the stack, its size set.
    let ok = unsafe { GetLastInputInfo(&mut info) }.as_bool();
    // (Both count from the start of Windows and wrap together.)
    ok.then(|| Duration::from_millis(unsafe { GetTickCount() }.wrapping_sub(info.dwTime) as u64))
}

#[cfg(windows)]
fn mains() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: an out-parameter on the stack. (255: unknown, a desktop computer without a battery driver.)
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus != 0
}

/// A program fills the screen: a game, a film, a presentation (what Windows itself holds notifications back for).
#[cfg(windows)]
pub fn full_screen() -> bool {
    use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN};
    // SAFETY: takes nothing, returns a number.
    matches!(unsafe { SHQueryUserNotificationState() }, Ok(QUNS_BUSY | QUNS_PRESENTATION_MODE | QUNS_RUNNING_D3D_FULL_SCREEN))
}

/// What Windows itself keeps the screen on for: any program's request, made either way there is.
#[cfg(windows)]
fn screen_kept() -> bool {
    use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED};
    let mut state = 0u32;
    // SAFETY: an out-parameter on the stack, its size given.
    unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some((&raw mut state).cast()), 4) }.is_ok() && state & ES_DISPLAY_REQUIRED.0 != 0
}

/// What macOS itself keeps the screen on for: any program's assertion, whichever of its two names it was made under.
#[cfg(target_os = "macos")]
fn screen_kept() -> bool {
    use objc2_core_foundation::CFString;
    use std::ffi::c_void;
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMCopyAssertionsStatus(status: *mut *const c_void) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDictionaryGetValue(dictionary: *const c_void, key: *const c_void) -> *const c_void;
        fn CFNumberGetValue(number: *const c_void, kind: isize, value: *mut c_void) -> bool;
        fn CFRelease(object: *const c_void);
    }
    const SINT32: isize = 3;
    let mut status = std::ptr::null();
    // SAFETY: macOS gives a dictionary of names to numbers, ours to release; what it holds is read before that.
    unsafe {
        if IOPMCopyAssertionsStatus(&mut status) != 0 || status.is_null() {
            return false;
        }
        let held = ["PreventUserIdleDisplaySleep", "NoDisplaySleepAssertion"].into_iter().any(|name| {
            let name = CFString::from_str(name);
            let (number, mut level) = (CFDictionaryGetValue(status, (&raw const *name).cast()), 0i32);
            !number.is_null() && CFNumberGetValue(number, SINT32, (&raw mut level).cast()) && level > 0
        });
        CFRelease(status);
        held
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn screen_kept() -> bool {
    false
}

/// Whether a program but `ours` listens to a microphone: Core Audio's own list of who does. Nothing is listened to here, and macOS asks
/// for no permission. (A macOS before 14.2 has no such list: nobody.)
#[cfg(target_os = "macos")]
fn listened(ours: &[u32]) -> bool {
    use std::ffi::c_void;
    #[repr(C)]
    struct Address {
        selector: u32,
        scope: u32,
        element: u32,
    }
    #[link(name = "CoreAudio", kind = "framework")]
    unsafe extern "C" {
        fn AudioObjectGetPropertyDataSize(object: u32, address: *const Address, qualifiers: u32, qualifier: *const c_void, size: *mut u32) -> i32;
        fn AudioObjectGetPropertyData(object: u32, address: *const Address, qualifiers: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> i32;
    }
    const SYSTEM: u32 = 1;
    let numbers = |object: u32, selector: &[u8; 4]| -> Vec<u32> {
        let address = Address { selector: u32::from_be_bytes(*selector), scope: u32::from_be_bytes(*b"glob"), element: 0 };
        let mut size = 0u32;
        // SAFETY: a size query, then a read into a buffer of that size, its length passed; each property is a list of 32-bit numbers.
        unsafe {
            if AudioObjectGetPropertyDataSize(object, &address, 0, std::ptr::null(), &mut size) != 0 {
                return Vec::new();
            }
            let mut out = vec![0u32; size as usize / 4];
            size = (out.len() * 4) as u32;
            if AudioObjectGetPropertyData(object, &address, 0, std::ptr::null(), &mut size, out.as_mut_ptr().cast()) != 0 {
                return Vec::new();
            }
            out.truncate(size as usize / 4);
            out
        }
    };
    let first = |object: u32, selector: &[u8; 4]| numbers(object, selector).first().copied();
    // The processes Core Audio knows ('prs#'), those with an input running ('piri'), and whose they are ('ppid').
    numbers(SYSTEM, b"prs#").into_iter().any(|p| first(p, b"piri").is_some_and(|runs| runs != 0) && first(p, b"ppid").is_none_or(|pid| !ours.contains(&pid)))
}

#[cfg(not(target_os = "macos"))]
fn listened(_ours: &[u32]) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn since_input() -> Option<Duration> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }
    // SAFETY: takes two numbers, returns one: the session's state, any input (kCGAnyInputEventType).
    let s = unsafe { CGEventSourceSecondsSinceLastEventType(0, u32::MAX) };
    (s.is_finite() && s >= 0.0).then(|| Duration::from_secs_f64(s))
}

#[cfg(target_os = "macos")]
fn mains() -> bool {
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSGetTimeRemainingEstimate() -> f64;
    }
    // SAFETY: takes nothing, returns a number: -2 is unlimited, the mains (kIOPSTimeRemainingUnlimited).
    unsafe { IOPSGetTimeRemainingEstimate() == -2.0 }
}

#[cfg(target_os = "macos")]
pub fn full_screen() -> bool {
    false
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn since_input() -> Option<Duration> {
    None
}

#[cfg(not(any(windows, target_os = "macos")))]
fn mains() -> bool {
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn full_screen() -> bool {
    false
}

/// Looks every few seconds; the graphics card's counters are open only while nobody has been here long enough to ask.
#[derive(Default)]
pub struct Watch {
    gpu: Option<crate::perf::gpu::Gpu>,
}

impl Watch {
    /// `ours`: this app's processes, whose use does not count. `None`: the person is here (nothing else was read).
    pub fn look(&mut self, ours: &[u32]) -> Option<Look> {
        let since_input = since_input().filter(|t| *t >= AWAY);
        let Some(since_input) = since_input else {
            *self = Self::default();
            return None;
        };
        if self.gpu.is_none() {
            self.gpu = crate::perf::gpu::Gpu::open();
        }
        let gpu = self.gpu.as_mut().and_then(|g| g.sample()).map(|now| {
            let mut others: std::collections::HashMap<&str, f32> = Default::default();
            for (pid, engine, percent) in &now.engines {
                if !ours.contains(pid) {
                    *others.entry(engine).or_default() += percent;
                }
            }
            others.into_values().fold(0.0, f32::max)
        });
        Some(Look { since_input, mains: mains(), full_screen: full_screen(), screen_kept: screen_kept() || listened(ours), gpu })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of this Mac that keeps the screen on is seen while it does (`caffeinate`, macOS's own; nothing asks the person).
    #[cfg(target_os = "macos")]
    #[test]
    fn a_mac_says_when_a_program_keeps_the_screen_on() {
        let mut keeps = std::process::Command::new("/usr/bin/caffeinate").args(["-d", "-t", "20"]).spawn().unwrap();
        let seen = (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            screen_kept()
        });
        keeps.kill().unwrap();
        keeps.wait().unwrap();
        assert!(seen);
        // (Another program's may be there; the list of who listens is read all the same.)
        println!("still kept: {}, listened: {}", screen_kept(), listened(&[]));
    }

    #[test]
    fn free_only_with_nobody_here_and_nothing_else_at_work() {
        let free = Look { since_input: AWAY, mains: true, full_screen: false, screen_kept: false, gpu: Some(16.0) };
        assert!(free.free());
        assert!(Look { gpu: None, ..free }.free(), "what the system does not say does not stand in the way");
        for busy in [
            Look { since_input: AWAY - Duration::from_secs(1), ..free },
            Look { mains: false, ..free },
            Look { full_screen: true, ..free },
            Look { screen_kept: true, ..free },
            Look { gpu: Some(60.0), ..free },
        ] {
            assert!(!busy.free(), "{busy:?}");
        }
    }
}
