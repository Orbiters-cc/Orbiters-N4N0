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
    /// A program keeps the screen on: a video in a window, a call. (Windows only.)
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
fn full_screen() -> bool {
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

#[cfg(not(windows))]
fn screen_kept() -> bool {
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
fn full_screen() -> bool {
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
fn full_screen() -> bool {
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
        Some(Look { since_input, mains: mains(), full_screen: full_screen(), screen_kept: screen_kept(), gpu })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
