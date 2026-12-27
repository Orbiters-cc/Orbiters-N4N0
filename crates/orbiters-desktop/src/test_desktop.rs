//! A desktop of a test's own, for real windows: they have an order among themselves there, and the person at the computer never
//! sees them. And the check that none of this program's windows took the keyboard from that person meanwhile.

use std::time::Duration;
use windows::core::{Owned, HSTRING};
use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop, DESKTOP_CREATEWINDOW, DESKTOP_ENUMERATE, DESKTOP_READOBJECTS, DESKTOP_WRITEOBJECTS, HDESK};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// The window in front on the person's desktop, and the process it is of (0: none is, or it closed since).
fn front() -> (isize, u32) {
    let mut process = 0;
    // SAFETY: plain queries; a window that is gone has no process.
    let window = unsafe { GetForegroundWindow() };
    unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
    (window.0 as isize, process)
}

/// Whether process `me` took the front since `before`. The person clicking another program, or a program of theirs coming up, is
/// none of the test's doing.
fn took_it(before: isize, (window, process): (isize, u32), me: u32) -> bool {
    window != before && process == me
}

/// Runs `work` on a thread whose windows are on a desktop of its own, named after `name`. Panics as it does, and when a window of
/// this process came in front on the person's desktop at any moment of it.
pub(crate) fn on_its_own(name: &str, work: impl FnOnce() + Send + 'static) {
    let name = HSTRING::from(format!("{name}-{}", uuid::Uuid::new_v4()));
    let access = DESKTOP_CREATEWINDOW.0 | DESKTOP_ENUMERATE.0 | DESKTOP_READOBJECTS.0 | DESKTOP_WRITEOBJECTS.0;
    // SAFETY: owned here until the thread with the windows has ended.
    let desktop = unsafe { Owned::new(CreateDesktopW(&name, None, None, Default::default(), access, None).expect("create test desktop")) };
    let handle = (*desktop).0 as usize;
    // The thread's own question would be answered for its desktop only: the person's is asked here.
    let (before, me) = (front().0, std::process::id());
    let worker = std::thread::spawn(move || {
        // SAFETY: the handle is the process's, and this new thread has no windows or hooks yet.
        unsafe { SetThreadDesktop(HDESK(handle as *mut _)) }.expect("attach test desktop");
        work();
    });
    let mut taken = false;
    while !worker.is_finished() {
        taken |= took_it(before, front(), me);
        std::thread::sleep(Duration::from_millis(1));
    }
    if let Err(panic) = worker.join() {
        std::panic::resume_unwind(panic);
    }
    assert!(!taken && !took_it(before, front(), me), "a window of this program took the keyboard on the person's desktop");
}

#[test]
fn only_a_window_of_this_program_takes_the_front() {
    let (me, other) = (10, 20);
    assert!(took_it(1, (2, me), me), "ours came up");
    assert!(took_it(0, (2, me), me), "where none was in front");
    assert!(!took_it(1, (3, other), me), "the person clicked another program");
    assert!(!took_it(1, (0, 0), me), "between two windows");
    assert!(!took_it(1, (1, me), me), "it was in front before");
}
