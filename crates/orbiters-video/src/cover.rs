//! What of the screen goes into a first-person video with N4N0's menus (batch 1214, REC-02).
//!
//! The game itself comes from VRChat's own window capture: nothing over it on screen can be in those pixels. Over it, only
//! N4N0's own panels are copied in from the capture of the monitor, and only where they are proven to be ours: a region of
//! one of our topmost windows over the game that no window of another program (a chat, a notification, the taskbar, a game
//! overlay such as Discord's, whose pop-ups would show through) overlaps. Everything else stays the game.
//!
//! The windows are read after a monitor frame is taken, so a layout read later says nothing of that frame by itself: a
//! monitor frame is used only when the same layout (the game's client area, the monitor, and every window over the game,
//! in order) was read both before that frame was taken and after it ([`Stability`]). A frame of a moving layout, or one
//! the layout could not be read for, is the game alone.

use std::collections::HashMap;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, HMONITOR, MONITORINFO};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClientRect, GetLayeredWindowAttributes, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED, WS_EX_TOPMOST,
};

/// A window above the game, as a first-person video with N4N0's menus treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Above {
    /// The game's own or Orbiters - N4N0's: kept in the video.
    Kept,
    /// Another program's: blacked out where it covers the game.
    Foreign,
}

fn intersect(a: RECT, b: RECT) -> Option<RECT> {
    let cut = RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) };
    (cut.right > cut.left && cut.bottom > cut.top).then_some(cut)
}

/// The windows above the game that lie over its client area, each cut to it. Only these make the layout: a window moving
/// elsewhere on the screen (beside the game, on the taskbar) changes nothing in the video and must not unsettle it.
pub(crate) fn over_client(client: RECT, above: Vec<(RECT, Above)>) -> Vec<(RECT, Above)> {
    above.into_iter().filter_map(|(r, a)| intersect(r, client).map(|cut| (cut, a))).collect()
}

/// `a` without `b`: at most four rectangles.
fn subtract(a: RECT, b: RECT) -> Vec<RECT> {
    let Some(cut) = intersect(a, b) else { return vec![a] };
    let mut out = Vec::new();
    if cut.top > a.top {
        out.push(RECT { left: a.left, top: a.top, right: a.right, bottom: cut.top });
    }
    if cut.bottom < a.bottom {
        out.push(RECT { left: a.left, top: cut.bottom, right: a.right, bottom: a.bottom });
    }
    if cut.left > a.left {
        out.push(RECT { left: a.left, top: cut.top, right: cut.left, bottom: cut.bottom });
    }
    if cut.right < a.right {
        out.push(RECT { left: cut.right, top: cut.top, right: a.right, bottom: cut.bottom });
    }
    out
}

/// The parts of `client` (the game's client area, screen coordinates) that a video with N4N0's menus takes from the screen:
/// where a kept window over the game lies, less every place another program's window overlaps (whatever the order, as a
/// panel of ours lets what is under it show through). The rest of the game is the game's own picture.
pub(crate) fn kept_regions(client: RECT, above: &[(RECT, Above)]) -> Vec<RECT> {
    let mut kept: Vec<RECT> = above.iter().filter(|(_, k)| *k == Above::Kept).filter_map(|(r, _)| intersect(*r, client)).collect();
    for (foreign, _) in above.iter().filter(|(_, k)| *k == Above::Foreign) {
        kept = kept.into_iter().flat_map(|r| subtract(r, *foreign)).collect();
    }
    kept
}

/// What decides which screen pixels may be in the video: the game's client area and its monitor (screen coordinates), and
/// every window over the game, top-down.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    pub client: RECT,
    pub monitor: RECT,
    pub above: Vec<(RECT, Above)>,
}

/// How long (capture clock, 100 ns) a layout must have been read the same before a screen frame counts as made with it:
/// a few refreshes even at 30 Hz, for the screen to catch up with a window that moved.
pub(crate) const SETTLE: i64 = 1_000_000;

/// Since when the layout read now has been read unchanged (in the capture clock's 100 ns units). A monitor frame taken at
/// `t` is only used when the same layout was read at least [`SETTLE`] before `t` and still is now: a window that moved,
/// appeared or went between the frame and the reading cannot be in it unseen.
#[derive(Default)]
pub(crate) struct Stability {
    last: Option<Layout>,
    since: i64,
}

impl Stability {
    /// A reading of the layout at `now`; `None`: it could not be read, and nothing is proven until it is read again.
    pub(crate) fn observe(&mut self, layout: Option<Layout>, now: i64) {
        if layout.is_none() || layout != self.last {
            self.since = now;
        }
        self.last = layout;
    }

    /// The layout a frame taken at `frame_time` was made with, when it is proven: read the same since at least
    /// [`SETTLE`] before the frame. A window's rectangle changes the moment it moves, while the screen shows it there a
    /// frame or two later: a frame taken just after a reading may still show a window where the reading says it no longer is.
    pub(crate) fn proves(&self, frame_time: i64) -> Option<&Layout> {
        self.last.as_ref().filter(|_| self.since.saturating_add(SETTLE) <= frame_time)
    }
}

/// Reads the windows over the game, top-down in Z order, and says which are kept.
pub(crate) struct Cover {
    /// Whether a process is Orbiters - N4N0 (the program running this, by its path), by pid.
    ours: HashMap<u32, bool>,
    exe: Option<String>,
}

impl Cover {
    pub(crate) fn new() -> Self {
        let exe = std::env::current_exe().ok().map(|p| p.to_string_lossy().to_lowercase());
        Self { ours: HashMap::new(), exe }
    }

    /// Every window that shows something and lies above `game` (screen coordinates), with what the video does with it.
    pub(crate) fn above(&mut self, game: HWND) -> Vec<(RECT, Above)> {
        let mut game_pid = 0u32;
        unsafe { GetWindowThreadProcessId(game, Some(&mut game_pid)) };
        let mut seen: Vec<HWND> = Vec::new();
        let mut state = (game, &mut seen);
        unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> BOOL {
            let (game, seen) = unsafe { &mut *(data.0 as *mut (HWND, &mut Vec<HWND>)) };
            if hwnd == *game {
                return false.into();
            }
            seen.push(hwnd);
            true.into()
        }
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut state as *mut _ as isize)) };
        let mut out = Vec::new();
        for hwnd in seen {
            if !shows_something(hwnd) {
                continue;
            }
            let Some(rect) = bounds(hwnd) else { continue };
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
            // (What else is on the screen of the one who runs the tests, or is shown by a test program beside this one, is no part of them.)
            if cfg!(test) && pid != std::process::id() {
                continue;
            }
            // Ours: a topmost window of Orbiters - N4N0 (its panels and badges). Its main window is not topmost and is never
            // copied in, even when keeping it out of captures did not take.
            let topmost = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
            let kept = (pid == game_pid || (topmost && self.is_ours(pid))) && !test_foreign(hwnd);
            out.push((rect, if kept { Above::Kept } else { Above::Foreign }));
        }
        out
    }

    /// The layout now: the game's client area and its monitor's rectangle (screen coordinates) and the windows over it.
    /// `None` when any of it cannot be read (the game minimized, the monitor gone).
    pub(crate) fn layout(&mut self, game: HWND, monitor: HMONITOR) -> Option<Layout> {
        if unsafe { IsIconic(game) }.as_bool() {
            return None;
        }
        let mut client = RECT::default();
        unsafe { GetClientRect(game, &mut client) }.ok()?;
        let mut corner = POINT::default();
        if !unsafe { ClientToScreen(game, &mut corner) }.as_bool() {
            return None;
        }
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
            return None;
        }
        let client = RECT { left: corner.x, top: corner.y, right: corner.x + client.right - client.left, bottom: corner.y + client.bottom - client.top };
        Some(Layout { client, monitor: info.rcMonitor, above: over_client(client, self.above(game)) })
    }

    fn is_ours(&mut self, pid: u32) -> bool {
        if pid == std::process::id() {
            return true;
        }
        let exe = self.exe.clone();
        *self.ours.entry(pid).or_insert_with(|| exe.is_some_and(|exe| image(pid).is_some_and(|path| path == exe)))
    }
}

fn shows_something(hwnd: HWND) -> bool {
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        return false;
    }
    let mut cloaked = 0u32;
    if unsafe { DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4) }.is_ok() && cloaked != 0 {
        return false;
    }
    // A click-through overlay over games (Discord's, Steam's) is counted: what it pops up would be in a panel's place.
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if style & WS_EX_LAYERED.0 != 0 {
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }.is_ok() && flags.0 & LWA_ALPHA.0 != 0 && alpha == 0 {
            return false;
        }
    }
    true
}

fn bounds(hwnd: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    if unsafe { DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut RECT as *mut _, std::mem::size_of::<RECT>() as u32) }.is_err() {
        unsafe { GetWindowRect(hwnd, &mut r) }.ok()?;
    }
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

fn image(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut name = vec![0u16; 1024];
    let mut length = name.len() as u32;
    let read = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut length) };
    let _ = unsafe { CloseHandle(process) };
    read.ok()?;
    Some(String::from_utf16_lossy(&name[..length as usize]).to_lowercase())
}

/// Tests' windows are all in the test program: these say which stand for another program's.
#[cfg(test)]
pub(crate) static TEST_FOREIGN: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

/// How many pictures had something of the screen laid over the game.
#[cfg(test)]
pub(crate) static TEST_LAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

#[cfg(test)]
fn test_foreign(hwnd: HWND) -> bool {
    TEST_FOREIGN.lock().unwrap_or_else(|e| e.into_inner()).contains(&(hwnd.0 as isize))
}

#[cfg(not(test))]
fn test_foreign(_: HWND) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(l: i32, t: i32, rr: i32, b: i32) -> RECT {
        RECT { left: l, top: t, right: rr, bottom: b }
    }

    /// REC-02: only a window of ours over the game is taken from the screen, and never where another program's window overlaps
    /// it (above or under it); the rest of the game is its own picture.
    /// Found live (b1214 recording): the layout held every window above the game anywhere on the screen, so a window moving
    /// beside the game (the person working in a browser next to it) unsettled it and our panels left the video every time.
    /// Only what lies over the game counts, cut to it.
    #[test]
    fn a_window_moving_beside_the_game_does_not_unsettle_the_layout() {
        let client = r(0, 0, 800, 600);
        let layout = |beside_x: i32| Layout {
            client,
            monitor: r(0, 0, 2560, 1440),
            above: over_client(client, vec![(r(100, 100, 300, 200), Above::Kept), (r(beside_x, 0, beside_x + 400, 300), Above::Foreign), (r(700, 500, 1000, 900), Above::Foreign)]),
        };
        assert_eq!(layout(1200).above, vec![(r(100, 100, 300, 200), Above::Kept), (r(700, 500, 800, 600), Above::Foreign)], "beside: left out; partly over: cut");
        let mut s = Stability::default();
        s.observe(Some(layout(1200)), 0);
        s.observe(Some(layout(1500)), SETTLE / 2);
        assert!(s.proves(SETTLE + 1).is_some(), "a window moving beside the game changes nothing");
        s.observe(Some(layout(600)), SETTLE * 2);
        assert!(s.proves(SETTLE * 2 + 1).is_none(), "one moving over it does");
    }

    #[test]
    fn only_our_panels_less_any_other_window_come_from_the_screen() {
        let game = r(100, 100, 1380, 820);
        let above = [
            (r(0, 0, 400, 300), Above::Foreign),       // a chat over the game's top-left corner
            (r(600, 400, 900, 600), Above::Kept),      // an N4N0 panel
            (r(850, 550, 1000, 700), Above::Foreign),  // a notification over the panel's corner
            (r(1300, 700, 1500, 900), Above::Kept),    // a panel half off the game
            (r(1500, 100, 1900, 500), Above::Foreign), // another program beside the game
        ];
        let kept = kept_regions(game, &above);
        let area: i64 = kept.iter().map(|k| ((k.right - k.left) * (k.bottom - k.top)) as i64).sum();
        assert_eq!(area, 300 * 200 - 50 * 50 + 80 * 120);
        for k in &kept {
            assert!(intersect(*k, game) == Some(*k), "inside the game: {k:?}");
            for (f, kind) in &above {
                if *kind == Above::Foreign {
                    assert!(intersect(*k, *f).is_none(), "{k:?} overlaps another program's {f:?}");
                }
            }
        }
        assert!(kept_regions(game, &[(r(0, 0, 400, 300), Above::Foreign)]).is_empty(), "no panel: the game alone");
        // A game overlay over the whole game (Discord's): nothing of the screen is taken.
        assert!(kept_regions(game, &[(r(600, 400, 900, 600), Above::Kept), (game, Above::Foreign)]).is_empty());
    }

    /// REC-02: a monitor frame is used only when the layout read before it was taken is still the layout now. A window that
    /// moved after the frame (a chat dragged 30 px), or a reading that failed, proves nothing until read again unchanged.
    #[test]
    fn a_frame_is_only_used_with_a_layout_read_before_and_after_it() {
        let layout = |x: i32| Layout { client: r(0, 0, 800, 600), monitor: r(0, 0, 1920, 1080), above: vec![(r(x, 0, x + 200, 100), Above::Foreign)] };
        // Times in units of SETTLE: t(1) is one settling time.
        let t = |k: i64| k * SETTLE / 10;
        let mut s = Stability::default();
        assert!(s.proves(t(1)).is_none(), "nothing read yet");
        s.observe(Some(layout(0)), t(10));
        assert!(s.proves(t(9)).is_none(), "a frame taken before the first reading");
        assert!(s.proves(t(15)).is_none(), "a frame taken just after a reading may still show the windows where they were");
        assert!(s.proves(t(21)).is_some());
        s.observe(Some(layout(0)), t(30));
        assert_eq!(s.proves(t(25)), Some(&layout(0)), "read the same well before and after the frame");
        s.observe(Some(layout(30)), t(40));
        assert!(s.proves(t(35)).is_none(), "the chat moved after the frame was taken: its old place is unknown");
        assert!(s.proves(t(45)).is_none(), "the chat just moved: the screen may not show it there yet");
        assert!(s.proves(t(51)).is_some());
        s.observe(None, t(60));
        assert!(s.proves(t(75)).is_none(), "the windows could not be read");
        s.observe(Some(layout(30)), t(80));
        assert!(s.proves(t(85)).is_none() && s.proves(t(91)).is_some(), "proven again only a settling time after the new reading");
    }
}
