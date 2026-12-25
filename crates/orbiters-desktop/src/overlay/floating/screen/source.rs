//! What of the computer shows: its main monitor, another one, or one window. And what a window needs that a monitor does not: a click
//! meant for it must not fall on another one lying over it, so it is brought to the front first; pointing at it alone never does that.

use super::desk::Place;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Source {
    /// The main monitor, whichever it is now.
    #[default]
    Main,
    /// A monitor and a window, by Windows' handles.
    Monitor(isize),
    Window(isize),
}

/// One of what can be shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Choice {
    pub source: Source,
    /// A monitor's number, from the left; a window's title.
    pub name: String,
}

/// At most this many are offered: every monitor, then the windows last used.
pub const MOST: usize = 12;

/// The monitors from left to right, numbered, then the windows, the last used first.
pub(super) fn listed(mut monitors: Vec<(isize, Place)>, windows: Vec<(isize, String)>) -> Vec<Choice> {
    monitors.sort_by_key(|(_, p)| (p.left, p.top));
    let monitors = monitors.into_iter().enumerate().map(|(i, (m, _))| Choice { source: Source::Monitor(m), name: (i + 1).to_string() });
    monitors.chain(windows.into_iter().map(|(w, name)| Choice { source: Source::Window(w), name })).take(MOST).collect()
}

#[cfg(windows)]
pub use of_windows::*;

#[cfg(windows)]
mod of_windows {
    use super::{listed, Choice, Source};
    use crate::overlay::floating::screen::desk::{self, Place, RealPixels};
    use crate::overlay::floating::screen::stand_in;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, POINT, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, MonitorFromWindow, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY};
    use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetAncestor, GetForegroundWindow, GetShellWindow, GetWindow, GetWindowLongPtrW, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, SetForegroundWindow,
        SetWindowPos, ShowWindow, WindowFromPoint, GA_ROOT, GWL_EXSTYLE, GW_OWNER, HWND_TOP, SWP_NOMOVE, SWP_NOSIZE, SW_RESTORE, WS_EX_TOOLWINDOW,
    };

    fn window(handle: isize) -> HWND {
        HWND(handle as *mut _)
    }

    pub fn main_monitor() -> isize {
        // SAFETY: a plain query.
        unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }.0 as isize
    }

    fn monitors() -> Vec<(isize, Place)> {
        unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
            // SAFETY: `data` is the list below, alive for the call to `EnumDisplayMonitors` on this thread only.
            let all = unsafe { &mut *(data.0 as *mut Vec<isize>) };
            all.push(monitor.0 as isize);
            true.into()
        }
        let mut all: Vec<isize> = Vec::new();
        // SAFETY: the callback only runs during the call, with the list above.
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut Vec<isize> as isize)) };
        all.into_iter().filter_map(|m| Some((m, desk::place(HMONITOR(m as *mut _))?))).collect()
    }

    /// The windows a person would name: with a title, on the desktop, their own and not the overlay's.
    fn windows() -> Vec<(isize, String)> {
        unsafe extern "system" fn each(window: HWND, data: LPARAM) -> BOOL {
            // SAFETY: `data` is the list below, alive for the call to `EnumWindows` on this thread only; plain queries of a window it handed over.
            unsafe {
                let all = &mut *(data.0 as *mut Vec<(isize, String)>);
                let owned = GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid());
                let tool = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
                let (mut cloaked, mut pid) = (0u32, 0u32);
                let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
                GetWindowThreadProcessId(window, Some(&mut pid));
                if !IsWindowVisible(window).as_bool() || owned || tool || cloaked != 0 || window == GetShellWindow() || pid == std::process::id() {
                    return true.into();
                }
                let mut title = [0u16; 160];
                let n = GetWindowTextW(window, &mut title).max(0) as usize;
                let title = String::from_utf16_lossy(&title[..n]).trim().to_string();
                if !title.is_empty() {
                    all.push((window.0 as isize, title));
                }
            }
            true.into()
        }
        let mut all: Vec<(isize, String)> = Vec::new();
        // SAFETY: the callback only runs during the call, with the list above.
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
        all
    }

    pub fn choices() -> Vec<Choice> {
        if stand_in::here() {
            return listed(Vec::new(), windows().into_iter().filter(|(_, title)| title == stand_in::TITLE).collect());
        }
        listed(monitors(), windows())
    }

    /// The window of that title.
    pub fn titled(title: &str) -> Option<isize> {
        windows().into_iter().find(|(_, t)| t == title).map(|(w, _)| w)
    }

    /// The window what is typed goes to.
    pub fn typed_into() -> Source {
        // SAFETY: a plain query.
        Source::Window(unsafe { GetForegroundWindow() }.0 as isize)
    }

    /// The name Windows keeps for a monitor, to find it again the next time; none for the main one or a window.
    pub fn name_of(source: Source) -> Option<String> {
        let Source::Monitor(monitor) = source else { return None };
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: the larger structure, said by its size; a monitor that is gone only fails.
        let there = unsafe { GetMonitorInfoW(HMONITOR(monitor as *mut _), (&raw mut info).cast::<MONITORINFO>()) }.as_bool();
        let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(info.szDevice.len());
        there.then(|| String::from_utf16_lossy(&info.szDevice[..end]))
    }

    pub fn named(name: Option<&str>) -> Source {
        if stand_in::here() {
            return stand_in::only();
        }
        name.and_then(|name| monitors().into_iter().map(|(m, _)| Source::Monitor(m)).find(|s| name_of(*s).as_deref() == Some(name))).unwrap_or_default()
    }

    /// Where on the desktop it is now: none for what is gone, or a window that is put away.
    pub fn place(source: Source) -> Option<Place> {
        match source {
            Source::Main => desk::place(HMONITOR(main_monitor() as *mut _)),
            Source::Monitor(m) => desk::place(HMONITOR(m as *mut _)),
            Source::Window(w) => {
                let _real = RealPixels::here();
                let mut r = RECT::default();
                // SAFETY: plain queries of a window with a valid output; one that is gone only fails.
                let there = unsafe {
                    !IsIconic(window(w)).as_bool() && DwmGetWindowAttribute(window(w), DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), std::mem::size_of::<RECT>() as u32).is_ok()
                };
                (there && r.right > r.left && r.bottom > r.top).then_some(Place { left: r.left, top: r.top, width: r.right - r.left, height: r.bottom - r.top })
            }
        }
    }

    /// How large Windows writes there (1.5: 150 %). A window's is its monitor's: one that does not know of it is stretched to it by Windows.
    pub fn text_size(source: Source) -> f32 {
        let _real = RealPixels::here();
        let (mut x, mut y) = (0u32, 0u32);
        // SAFETY: plain queries with valid outputs; what is gone only fails.
        let asked = unsafe {
            let monitor = match source {
                Source::Main => HMONITOR(main_monitor() as *mut _),
                Source::Monitor(m) => HMONITOR(m as *mut _),
                Source::Window(w) => MonitorFromWindow(window(w), MONITOR_DEFAULTTONEAREST),
            };
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y)
        };
        if asked.is_ok() && x > 0 { x as f32 / 96.0 } else { 1.0 }
    }

    /// The main monitor by its own handle, as [`choices`] has it.
    pub fn exactly(source: Source) -> Source {
        if source == Source::Main { Source::Monitor(main_monitor()) } else { source }
    }

    /// A window that is put away (on the taskbar only).
    pub fn hidden(source: Source) -> bool {
        // SAFETY: a plain query.
        matches!(source, Source::Window(w) if unsafe { IsIconic(window(w)) }.as_bool())
    }

    /// It is still there (a window put away is).
    pub fn there(source: Source) -> bool {
        match source {
            Source::Main => true,
            Source::Monitor(_) => place(source).is_some(),
            // SAFETY: a plain query.
            Source::Window(w) => unsafe { IsWindow(Some(window(w))) }.as_bool(),
        }
    }

    /// Whether what is at `pixel` of the desktop is `source`: a monitor always, a window where no other lies over it.
    pub fn on_top(source: Source, [x, y]: [i32; 2]) -> bool {
        let Source::Window(w) = source else { return true };
        let _real = RealPixels::here();
        // SAFETY: plain queries.
        unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == window(w) }
    }

    /// Whether `process` runs as administrator; none where Windows does not let that be asked.
    fn raised(process: HANDLE) -> Option<bool> {
        let (mut token, mut is, mut size) = (HANDLE::default(), TOKEN_ELEVATION::default(), 0u32);
        // SAFETY: valid outputs, the buffer's size is what is passed, the token opened here is closed once.
        unsafe {
            OpenProcessToken(process, TOKEN_QUERY, &mut token).ok()?;
            let asked = GetTokenInformation(token, TokenElevation, Some((&raw mut is).cast()), std::mem::size_of::<TOKEN_ELEVATION>() as u32, &mut size);
            let _ = CloseHandle(token);
            asked.ok()?;
        }
        Some(is.TokenIsElevated != 0)
    }

    /// Whether Windows keeps our presses from the program at `pixel` of the desktop, or from the one that is typed into (none): it runs
    /// as administrator and we do not. Windows says nothing of what it dropped, so it is asked beforehand.
    pub fn refuses(pixel: Option<[i32; 2]>) -> bool {
        let _real = RealPixels::here();
        let mut pid = 0u32;
        // SAFETY: plain queries; the process opened here is closed once.
        unsafe {
            let window = pixel.map_or_else(|| GetForegroundWindow(), |[x, y]| WindowFromPoint(POINT { x, y }));
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid == 0 || pid == std::process::id() || raised(GetCurrentProcess()) == Some(true) {
                return false;
            }
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
            // Its token is kept from us too when it is above us.
            let above = raised(process).unwrap_or(true);
            let _ = CloseHandle(process);
            above
        }
    }

    /// A window comes to the front, opened again if it was put away.
    pub fn bring(source: Source) {
        let Source::Window(w) = source else { return };
        // SAFETY: plain calls on a window; one that is gone only fails.
        unsafe {
            if IsIconic(window(w)).as_bool() {
                let _ = ShowWindow(window(w), SW_RESTORE);
            }
            let _ = SetWindowPos(window(w), Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(window(w));
        }
    }
}

/// Off Windows the screen is not offered ([`super::OFFERED`]).
#[cfg(not(windows))]
pub use elsewhere::*;

#[cfg(not(windows))]
mod elsewhere {
    use super::{Choice, Source};

    pub fn choices() -> Vec<Choice> {
        super::listed(Vec::new(), Vec::new())
    }
    pub fn name_of(_source: Source) -> Option<String> {
        None
    }
    pub fn titled(_title: &str) -> Option<isize> {
        None
    }
    pub fn typed_into() -> Source {
        Source::Main
    }
    pub fn named(_name: Option<&str>) -> Source {
        Source::Main
    }
    pub fn on_top(_source: Source, _pixel: [i32; 2]) -> bool {
        true
    }
    pub fn refuses(_pixel: Option<[i32; 2]>) -> bool {
        false
    }
    pub fn bring(_source: Source) {}
    pub fn text_size(_source: Source) -> f32 {
        1.0
    }
    pub fn exactly(source: Source) -> Source {
        source
    }
    pub fn hidden(_source: Source) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitors_come_first_numbered_from_the_left_then_windows_as_last_used() {
        let at = |left| Place { left, top: 0, width: 1920, height: 1080 };
        let windows = (0..20).map(|i| (100 + i, format!("w{i}"))).collect();
        let all = listed(vec![(7, at(0)), (8, at(1920)), (9, at(-1920))], windows);
        let monitors: Vec<_> = all[..3].iter().map(|c| (c.source, c.name.as_str())).collect();
        assert_eq!(monitors, [(Source::Monitor(9), "1"), (Source::Monitor(7), "2"), (Source::Monitor(8), "3")]);
        assert_eq!((all[3].source, all.len()), (Source::Window(100), MOST));
    }
}
