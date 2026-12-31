//! [`Screen`] on Windows: it says when the session is locked, leaves the screen, and when its displays go off. A notice may be missed or
//! come out of order, so while it is unseen the session is asked as well, and whoever uses it sees it.
use super::*;
use std::sync::atomic::AtomicU32;
use crate::unseen::Screen;
use windows_sys::Win32::System::SystemInformation::GetTickCount;

/// How often the session is asked while it is unseen.
const ASKS: Duration = Duration::from_secs(2);
/// What arrives within so much of a notice was done before it (the keys that locked it, the mouse's last way). Milliseconds.
const LATE: u32 = 1500;
static USED: AtomicBool = AtomicBool::new(false);
/// When the last notice came, by Windows' own count.
static NOTICED: AtomicU32 = AtomicU32::new(0);

/// Somebody uses the app's window: it is seen until the next notice. Whether that counts ([`LATE`]).
pub fn used() -> bool {
    // SAFETY: takes nothing, returns a number.
    let counts = unsafe { GetTickCount() }.wrapping_sub(NOTICED.load(Ordering::Acquire)) >= LATE;
    if counts {
        USED.store(true, Ordering::Release);
    }
    counts
}

/// Says each change until the program ends: on a thread of its own, which has a window nobody sees for Windows to say it to.
pub fn watch(mut told: impl FnMut(bool)) {
    let (mut screen, mut said) = (Screen::default(), false);
    let (mut asks_at, mut dark_at) = (Instant::now(), Instant::now());
    unsafe {
        let class = wide("OrbitersN4N0Unseen").leak().as_ptr();
        let c = WNDCLASSW { lpfnWndProc: Some(heard), hInstance: GetModuleHandleW(null()), lpszClassName: class, ..zeroed() };
        RegisterClassW(&c);
        let w = CreateWindowExW(0, class, null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
        if w.is_null() {
            return;
        }
        WTSRegisterSessionNotification(w, NOTIFY_FOR_THIS_SESSION);
        // (This session's own: the computer's displays may be off while it is used from another one.)
        RegisterPowerSettingNotification(w, &windows_sys::Win32::System::SystemServices::GUID_SESSION_DISPLAY_STATUS, DEVICE_NOTIFY_WINDOW_HANDLE);
        let mut m = zeroed::<MSG>();
        loop {
            // (Most of it is sent, not posted: that is heard within the look for what is posted, which then finds nothing.)
            while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 {
                DispatchMessageW(&m);
            }
            if USED.swap(false, Ordering::AcqRel) {
                screen.used();
            }
            for t in TOLD.take() {
                // (What Windows answers may be a moment behind what it says.)
                asks_at = Instant::now() + ASKS;
                NOTICED.store(GetTickCount(), Ordering::Release);
                match t {
                    Told::Locked(is) => screen.locked = is,
                    Told::Away(is) => screen.away = is,
                    Told::Dark(is) => (screen.dark, dark_at) = (is, Instant::now()),
                    _ => {}
                }
            }
            if screen.unseen() && Instant::now() >= asks_at {
                asks_at = Instant::now() + ASKS;
                // (No answer: seen.)
                let (active, unlocked) = session().unwrap_or((true, true));
                screen.asked(active, unlocked);
                // A key or the mouse wakes the displays: one used since they went off is on.
                screen.dark &= idle().is_some_and(|idle| idle >= dark_at.elapsed());
            }
            if said != screen.unseen() {
                said = !said;
                told(said);
            }
            let wait = if said { asks_at.saturating_duration_since(Instant::now()).as_millis() as u32 + 10 } else { INFINITE };
            MsgWaitForMultipleObjectsEx(0, null(), wait, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

/// Whether this session is on a screen, and whether it is unlocked.
fn session() -> Option<(bool, bool)> {
    let (mut to, mut bytes) = (null_mut::<u16>(), 0);
    // SAFETY: Windows' own memory, read within its length and given back.
    unsafe {
        if WTSQuerySessionInformationW(WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut to, &mut bytes) == 0 || to.is_null() {
            return None;
        }
        let info = to.cast::<WTSINFOEXW>();
        let answer = (bytes as usize >= size_of::<WTSINFOEXW>() && (*info).Level == 1).then(|| {
            let of = &(*info).Data.WTSInfoExLevel1;
            (of.SessionState == WTSActive, of.SessionFlags as u32 != WTS_SESSIONSTATE_LOCK)
        });
        WTSFreeMemory(to.cast());
        answer
    }
}

/// How long nobody used this session.
fn idle() -> Option<Duration> {
    let mut info = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: an out-parameter on the stack, its size set. (Both count from the start of Windows and wrap together.)
    unsafe { (GetLastInputInfo(&mut info) != 0).then(|| Duration::from_millis(GetTickCount().wrapping_sub(info.dwTime).into())) }
}
