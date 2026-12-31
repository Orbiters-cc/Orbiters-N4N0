//! Whether nobody can see this session's screen: Windows says when it is locked or let go, and when its displays go off.
use super::*;

/// Says each change until the program ends: on a thread of its own, which has a window nobody sees for Windows to say it to.
pub fn watch(mut told: impl FnMut(bool)) {
    let (mut locked, mut dark, mut said) = (false, false, false);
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
            for t in TOLD.take() {
                match t {
                    Told::Locked(is) => locked = is,
                    Told::Dark(is) => dark = is,
                    _ => {}
                }
            }
            if said != (locked || dark) {
                said = !said;
                told(said);
            }
            MsgWaitForMultipleObjectsEx(0, null(), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}
