//! What lies over the game in a first-person video with N4N0's menus (batch 1214).
//!
//! That video is the screen under VRChat's window (its client area, followed every frame), so that N4N0's panels over the
//! game are in it. Nothing else of the desktop may be: every window of another program that lies over the game (a chat, a
//! notification, the taskbar, a browser dragged across) is blacked out of the frame where it covers the game, frame by frame.
//! Kept: the game's own windows and Orbiters - N4N0's (its main window keeps itself out of captures while such a video
//! records; its panels are what the video is for). Windows that show nothing (hidden, minimized, cloaked, fully transparent)
//! are not counted, and neither are click-through overlays drawn over games (Discord's, Steam's, the GPU driver's): they
//! span the whole game, are empty but for what they pop up, and blacking them out would black out the whole video.
//! Measured 2026-12-12 with Discord running: its overlay window covered VRChat's client area exactly and the video was
//! black from start to end.

use std::collections::HashMap;
use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetLayeredWindowAttributes, GetWindowLongW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_ALPHA, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

/// A window above the game, as a first-person video with N4N0's menus treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Above {
    /// The game's own or Orbiters - N4N0's: kept in the video.
    Kept,
    /// Another program's: blacked out where it covers the game.
    Foreign,
}

/// The parts of `client` (the game's client area, screen coordinates) that `above` (windows over the game, screen
/// coordinates) cover and that must not be in the video: each foreign window's overlap with the game.
pub(crate) fn masks(client: RECT, above: &[(RECT, Above)]) -> Vec<RECT> {
    above
        .iter()
        .filter(|(_, kind)| *kind == Above::Foreign)
        .filter_map(|(r, _)| {
            let cut = RECT { left: r.left.max(client.left), top: r.top.max(client.top), right: r.right.min(client.right), bottom: r.bottom.min(client.bottom) };
            (cut.right > cut.left && cut.bottom > cut.top).then_some(cut)
        })
        .collect()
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
            let kept = (pid == game_pid || self.is_ours(pid)) && !test_foreign(hwnd);
            out.push((rect, if kept { Above::Kept } else { Above::Foreign }));
        }
        out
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
    let style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
    if is_game_overlay(style) {
        return false;
    }
    if style & WS_EX_LAYERED.0 != 0 {
        let mut alpha = 255u8;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
        if unsafe { GetLayeredWindowAttributes(hwnd, None, Some(&mut alpha), Some(&mut flags)) }.is_ok() && flags.0 & LWA_ALPHA.0 != 0 && alpha == 0 {
            return false;
        }
    }
    true
}

/// A click-through layered window: an overlay drawn over games, which the mouse passes through to the game under it.
fn is_game_overlay(ex_style: u32) -> bool {
    let both = WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
    ex_style & both == both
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

    /// Only another program's window is cut out, and only where it covers the game; ours and the game's stay; one beside the
    /// game takes nothing.
    #[test]
    fn only_another_program_s_window_over_the_game_is_blacked_out() {
        let game = r(100, 100, 1380, 820);
        let above = [
            (r(0, 0, 400, 300), Above::Foreign),     // a chat window over the game's top-left corner
            (r(600, 400, 900, 600), Above::Kept),    // an N4N0 panel
            (r(1500, 100, 1900, 500), Above::Foreign), // another program beside the game
            (r(0, 780, 2560, 840), Above::Foreign),  // the taskbar over the game's bottom edge
        ];
        assert_eq!(masks(game, &above), vec![r(100, 100, 400, 300), r(100, 780, 1380, 820)]);
        assert!(masks(game, &[(r(600, 400, 900, 600), Above::Kept)]).is_empty());
    }

    /// Discord's overlay (ex style 0x2800a8 as measured) lies over the whole game and the mouse goes through it: not
    /// counted. A layered window that takes clicks (a chat with a translucent background) and a plain one are.
    #[test]
    fn a_click_through_game_overlay_does_not_black_out_the_video() {
        assert!(is_game_overlay(0x2800a8));
        assert!(!is_game_overlay(WS_EX_LAYERED.0));
        assert!(!is_game_overlay(WS_EX_TRANSPARENT.0));
        assert!(!is_game_overlay(0x100));
    }
}
