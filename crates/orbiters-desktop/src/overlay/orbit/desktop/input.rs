//! Win32 keyboard/mouse queries, message pumping, `Keys`, and the wheel-mode low-level hooks (`scroll`, `pointer`).

use super::window::{cursor, stack, PanelWindow, WHEEL};
use super::super::detect::MenuKey;
use egui::{pos2, vec2, Pos2, Vec2};
use orbiters_core::locks::*;
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_LMENU};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetClassNameW, GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId, PeekMessageW,
    TranslateMessage, MSG, PM_REMOVE,
};

/// Whether the screen's point `at` shows ours or VRChat's window, nothing that covers them: Windows' own hit testing.
pub(super) fn seen_at(at: (i32, i32), game: HWND) -> bool {
    // SAFETY: a plain query.
    let under = unsafe { windows::Win32::UI::WindowsAndMessaging::WindowFromPoint(POINT { x: at.0, y: at.1 }) };
    under == game || stack::ours(under)
}

/// A key that changes windows while Alt is held (Alt+Tab, Alt+Esc) or on its own (a Windows key): the pointer's hold gives the mouse back.
pub(super) fn switch_key_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_LWIN, VK_RWIN, VK_TAB};
    // SAFETY: plain queries.
    [VK_TAB, VK_ESCAPE, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0)
}

/// What is in front, for the log: its window class and its program's file name, never its title.
pub(super) fn front_said() -> String {
    use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain queries about the window in front; its process opened to read its program's name only, closed at once.
    unsafe {
        let front = GetForegroundWindow();
        if front.is_invalid() {
            return "no window".into(); // i18n: not shown (a log's line)
        }
        let mut class = [0u16; 64];
        let n = GetClassNameW(front, &mut class).max(0) as usize;
        let mut pid = 0u32;
        GetWindowThreadProcessId(front, Some(&mut pid));
        let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok().and_then(|process| {
            let mut buffer = [0u16; 512];
            let mut size = buffer.len() as u32;
            let read = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, windows::core::PWSTR(buffer.as_mut_ptr()), &mut size);
            let _ = windows::Win32::Foundation::CloseHandle(process);
            read.ok()?;
            let path = String::from_utf16_lossy(&buffer[..size as usize]);
            std::path::Path::new(&path).file_name().map(|f| f.to_string_lossy().into_owned())
        });
        let hung = windows::Win32::UI::WindowsAndMessaging::IsHungAppWindow(front).as_bool();
        format!("{} of {} (not answering {hung})", String::from_utf16_lossy(&class[..n]), program.unwrap_or_else(|| format!("process {pid}"))) // i18n: not shown (a log's line)
    }
}

pub(super) fn alt_held() -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(VK_LMENU.0 as i32) as u16 & 0x8000 != 0 }
}

pub(super) fn button_down() -> bool {
    // SAFETY: a plain query.
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000 != 0 }
}

/// This thread's shown window under the screen's point `p`, for a developer's press (`desk_dev_press`).
pub(super) fn card_window_at(p: (i32, i32)) -> Option<isize> {
    use windows::Win32::UI::WindowsAndMessaging::{EnumThreadWindows, GetWindowRect, IsWindowVisible};
    struct Ask {
        p: (i32, i32),
        found: Option<isize>,
    }
    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> windows::core::BOOL {
        // SAFETY: `data` is the `Ask` below, alive for the whole enumeration.
        let ask = unsafe { &mut *(data.0 as *mut Ask) };
        let mut r = RECT::default();
        // SAFETY: plain queries on a window of this thread.
        let shown = unsafe { IsWindowVisible(hwnd).as_bool() && GetWindowRect(hwnd, &mut r).is_ok() };
        if shown && (r.left..r.right).contains(&ask.p.0) && (r.top..r.bottom).contains(&ask.p.1) {
            ask.found = Some(hwnd.0 as isize);
            return windows::core::BOOL(0);
        }
        windows::core::BOOL(1)
    }
    let mut ask = Ask { p, found: None };
    // SAFETY: the callback only reads windows and writes `ask`, which outlives the call.
    unsafe {
        let _ = EnumThreadWindows(windows::Win32::System::Threading::GetCurrentThreadId(), Some(each), LPARAM(&mut ask as *mut Ask as isize));
    }
    ask.found
}

pub(super) fn cursor_at() -> (i32, i32) {
    if let Some(at) = super::super::desk_dev_press::cursor() {
        return at;
    }
    let mut p = POINT::default();
    // SAFETY: the output is valid.
    let _ = unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

pub(super) fn full_screen_exclusive() -> bool {
    // SAFETY: a plain query.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN)
}

pub(super) fn client_size(window: HWND) -> Vec2 {
    let mut r = RECT::default();
    // SAFETY: the output is valid; a window gone only fails.
    let _ = unsafe { GetClientRect(window, &mut r) };
    vec2((r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

pub(super) fn client_origin(window: HWND) -> Pos2 {
    let mut p = POINT::default();
    // SAFETY: the output is valid.
    let _ = unsafe { ClientToScreen(window, &mut p) };
    pos2(p.x as f32, p.y as f32)
}

/// Whether the keyboard is VRChat's: its window in front, or one of ours.
pub(super) fn front_is(game: HWND) -> bool {
    // SAFETY: a plain query.
    let front = unsafe { GetForegroundWindow() };
    front == game || stack::ours(front)
}

pub(in crate::overlay::orbit) fn pump() {
    let mut msg = MSG::default();
    // SAFETY: this thread's own messages.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Whether a key was pressed since the last look: it is down now, or Windows says it was in between (`since`), and it was up at that look. Held, Windows repeats it
/// (and the mouse's listener notes it for as long as it is down): counted again, the Esc that opened VRChat's Quick Menu took ours away as they came.
pub(super) fn pressed_now(was: bool, down: bool, since: bool) -> bool {
    !was && (down || since)
}

/// Esc and R pressed since the last look, with the game in front.
#[derive(Default)]
pub(super) struct Keys {
    was: [bool; 2],
    digits: [bool; 9],
    /// The numbers as a corner card's keys (with Left Alt).
    card: [bool; 9],
}

impl Keys {
    /// The key just pressed, Esc before R when both were.
    pub(super) fn pressed(&mut self) -> Option<MenuKey> {
        let mut any = None;
        for (i, (was, (code, key))) in self.was.iter_mut().zip([(VK_ESCAPE.0 as i32, MenuKey::Esc), (0x52, MenuKey::R)]).enumerate() {
            // SAFETY: a plain query.
            let state = unsafe { GetAsyncKeyState(code) } as u16;
            let down = state & 0x8000 != 0;
            let packet_edge = super::super::desk_mouse::take_menu_edge(i);
            if pressed_now(*was, down, state & 1 != 0 || packet_edge) {
                any = any.or(Some(key));
            }
            *was = down;
        }
        any
    }

    pub(super) fn digit(&mut self, live: bool) -> Option<usize> {
        if !live {
            self.digits = [true; 9];
            return None;
        }
        let mut pressed = None;
        for (i, was) in self.digits.iter_mut().enumerate() {
            // SAFETY: a plain query.
            let down = unsafe { GetAsyncKeyState(0x31 + i as i32) } as u16 & 0x8000 != 0;
            if down && !*was {
                pressed = pressed.or(Some(i));
            }
            *was = down;
        }
        pressed
    }

    pub(super) fn card_digit(&mut self, live: bool) -> Option<usize> {
        if !live {
            self.card = [true; 9];
            return None;
        }
        let mut pressed = None;
        for (i, was) in self.card.iter_mut().enumerate() {
            // SAFETY: a plain query.
            let down = unsafe { GetAsyncKeyState(0x31 + i as i32) } as u16 & 0x8000 != 0;
            if down && !*was {
                pressed = pressed.or(Some(i));
            }
            *was = down;
        }
        pressed
    }

    pub(super) fn reset(&mut self) {
        let _ = self.pressed();
    }
}

pub(super) fn kept_from_game(takes: bool, kept: &std::sync::atomic::AtomicBool, down: bool) -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    if down {
        kept.store(takes, Relaxed);
        takes
    } else {
        kept.swap(false, Relaxed)
    }
}

/// The scroll wheel on the ring, with no key held: a hook that only keeps from the game what VRChat's wheel has no use for.
pub mod scroll {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, MSLLHOOKSTRUCT, WH_MOUSE_LL,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT,
    };

    static SET: AtomicBool = AtomicBool::new(false);
    static ENGAGED: AtomicBool = AtomicBool::new(false);
    static NOTCHES: AtomicI32 = AtomicI32::new(0);
    static MOVED: AtomicI32 = AtomicI32::new(0);
    static DOWNS: AtomicU32 = AtomicU32::new(0);
    static LEFT: AtomicBool = AtomicBool::new(false);
    static REST_X: AtomicI32 = AtomicI32::new(0);
    static REST_Y: AtomicI32 = AtomicI32::new(0);
    const LEAVE: i32 = 24;

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && SET.load(Ordering::Relaxed) {
            // SAFETY: for WH_MOUSE_LL, lparam is a live MSLLHOOKSTRUCT.
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            match wparam.0 as u32 {
                WM_MOUSEWHEEL => {
                    NOTCHES.fetch_add((info.mouseData >> 16) as u16 as i16 as i32, Ordering::Relaxed);
                    MOVED.store(0, Ordering::Relaxed);
                    ENGAGED.store(true, Ordering::Relaxed);
                    return LRESULT(1);
                }
                WM_MOUSEMOVE if ENGAGED.load(Ordering::Relaxed) => {
                    let off = (info.pt.x - REST_X.load(Ordering::Relaxed)).abs() + (info.pt.y - REST_Y.load(Ordering::Relaxed)).abs();
                    if MOVED.fetch_add(off, Ordering::Relaxed) + off > LEAVE {
                        ENGAGED.store(false, Ordering::Relaxed);
                    }
                }
                WM_LBUTTONDOWN | WM_LBUTTONUP => {
                    let down = wparam.0 as u32 == WM_LBUTTONDOWN;
                    if kept_from_game(down && ENGAGED.load(Ordering::Relaxed), &LEFT, down) {
                        if down {
                            DOWNS.fetch_add(1, Ordering::Relaxed);
                        }
                        return LRESULT(1);
                    }
                }
                _ => {}
            }
        }
        // SAFETY: passing on what the system passed.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    #[derive(Default)]
    pub struct Scroller {
        thread: Option<(u32, std::thread::JoinHandle<()>)>,
        lit: Option<usize>,
        taken_notches: i32,
        downs: u32,
    }

    impl Scroller {
        pub fn follow(&mut self, wanted: bool) {
            if !wanted {
                self.stop();
                return;
            }
            if self.thread.is_none() {
                self.begin();
            }
            if !ENGAGED.load(Ordering::Relaxed) {
                self.lit = None;
            }
            let notches = NOTCHES.load(Ordering::Relaxed);
            let steps = (notches - self.taken_notches) / 120;
            if steps != 0 {
                self.taken_notches += steps * 120;
                let next = match self.lit {
                    None if steps < 0 => 0,
                    None => CELLS - 1,
                    Some(at) => (at as i32 - steps).rem_euclid(CELLS as i32) as usize,
                };
                self.lit = Some(next);
            }
        }

        pub fn lit(&self) -> Option<usize> {
            self.lit
        }

        pub fn take_click(&mut self) -> Option<usize> {
            let downs = DOWNS.load(Ordering::Relaxed);
            if downs == self.downs {
                return None;
            }
            self.downs = downs;
            log_info!("orbit: a scroll's click on cell {:?}", self.lit); // i18n: not shown (a log's line)
            let cell = self.lit;
            ENGAGED.store(false, Ordering::Relaxed);
            self.lit = None;
            cell
        }

        fn begin(&mut self) {
            ENGAGED.store(false, Ordering::Relaxed);
            LEFT.store(false, Ordering::Relaxed);
            MOVED.store(0, Ordering::Relaxed);
            self.taken_notches = NOTCHES.load(Ordering::Relaxed);
            self.downs = DOWNS.load(Ordering::Relaxed);
            self.lit = None;
            let (x, y) = cursor_at();
            REST_X.store(x, Ordering::Relaxed);
            REST_Y.store(y, Ordering::Relaxed);
            let (tx, rx) = std::sync::mpsc::channel();
            let spawned = std::thread::Builder::new().name("orbit-scroll-hook".into()).spawn(move || {
                // SAFETY: a low-level hook of this thread, unset below.
                unsafe {
                    let module = GetModuleHandleW(None).unwrap_or_default();
                    let Ok(set) = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), Some(module.into()), 0) else {
                        let _ = tx.send(0);
                        return;
                    };
                    SET.store(true, Ordering::Relaxed);
                    let _ = tx.send(windows::Win32::System::Threading::GetCurrentThreadId());
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                    SET.store(false, Ordering::Relaxed);
                    let _ = UnhookWindowsHookEx(set);
                }
                log_info!("orbit: the scroll wheel's hook ended"); // i18n: not shown (a log's line)
            });
            if let (Ok(handle), Ok(id)) = (spawned, rx.recv_timeout(Duration::from_secs(1))) {
                if id != 0 {
                    self.thread = Some((id, handle));
                }
            }
        }

        pub fn stop(&mut self) {
            SET.store(false, Ordering::Relaxed);
            ENGAGED.store(false, Ordering::Relaxed);
            if let Some((id, handle)) = self.thread.take() {
                // SAFETY: a message to the hook's own thread.
                unsafe {
                    let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
                drop(handle);
            }
            self.lit = None;
        }
    }

    impl Drop for Scroller {
        fn drop(&mut self) {
            self.stop();
        }
    }

    const CELLS: usize = 6;
}

pub mod pointer {
    #[derive(Debug, Default)]
    pub(in crate::overlay::orbit::desktop) struct Edges {
        queue: std::collections::VecDeque<bool>,
        game_holds: bool,
    }

    pub(in crate::overlay::orbit::desktop) const EDGES_AT_MOST: usize = 64;

    impl Edges {
        pub(in crate::overlay::orbit::desktop) fn started(game_holds: bool) -> Self {
            Self { queue: Default::default(), game_holds }
        }

        pub(in crate::overlay::orbit::desktop) fn edge(&mut self, down: bool) -> bool {
            if !down && std::mem::take(&mut self.game_holds) {
                return false;
            }
            if self.queue.len() >= EDGES_AT_MOST {
                return false;
            }
            self.queue.push_back(down);
            true
        }

        pub(in crate::overlay::orbit::desktop) fn take(&mut self) -> Vec<bool> {
            self.queue.drain(..).collect()
        }
    }

    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, MSLLHOOKSTRUCT, WH_MOUSE_LL,
        WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN,
        WM_RBUTTONUP,
    };

    static DX: AtomicI64 = AtomicI64::new(0);
    static DY: AtomicI64 = AtomicI64::new(0);
    static REST_X: AtomicI32 = AtomicI32::new(0);
    static REST_Y: AtomicI32 = AtomicI32::new(0);
    static EDGES: std::sync::Mutex<Option<Edges>> = std::sync::Mutex::new(None);
    static SET: AtomicBool = AtomicBool::new(false);
    static RIGHT: AtomicBool = AtomicBool::new(false);
    static MIDDLE: AtomicBool = AtomicBool::new(false);
    static GAME: AtomicI64 = AtomicI64::new(0);
    static HOLD: AtomicBool = AtomicBool::new(false);

    pub fn hold(on: bool) {
        HOLD.store(on, Ordering::Relaxed);
    }

    pub(in crate::overlay::orbit::desktop) fn takes_now(game: isize) -> bool {
        if game != 0 && HOLD.load(Ordering::Relaxed) {
            return true;
        }
        // SAFETY: a plain query.
        let front = unsafe { GetForegroundWindow() };
        game != 0 && (front.0 as isize == game || stack::ours(front))
    }

    unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if code >= 0 && SET.load(Ordering::Relaxed) {
            let message = wparam.0 as u32;
            if matches!(message, WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP) {
                let down = message == WM_RBUTTONDOWN || message == WM_MBUTTONDOWN;
                let button = if message == WM_RBUTTONDOWN || message == WM_RBUTTONUP { &RIGHT } else { &MIDDLE };
                if kept_from_game(takes_now(GAME.load(Ordering::Relaxed) as isize), button, down) {
                    return LRESULT(1);
                }
                // SAFETY: passing on what the system passed.
                return unsafe { CallNextHookEx(None, code, wparam, lparam) };
            }
        }
        if code >= 0 && SET.load(Ordering::Relaxed) && takes_now(GAME.load(Ordering::Relaxed) as isize) {
            let message = wparam.0 as u32;
            // SAFETY: for WH_MOUSE_LL, lparam is a live MSLLHOOKSTRUCT.
            let info = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
            match message {
                WM_MOUSEMOVE => {
                    DX.fetch_add((info.pt.x - REST_X.load(Ordering::Relaxed)) as i64, Ordering::Relaxed);
                    DY.fetch_add((info.pt.y - REST_Y.load(Ordering::Relaxed)) as i64, Ordering::Relaxed);
                    return LRESULT(1);
                }
                WM_LBUTTONDOWN | WM_LBUTTONUP => {
                    let down = message == WM_LBUTTONDOWN;
                    let swallowed = EDGES.locked().get_or_insert_with(Edges::default).edge(down);
                    if swallowed {
                        return LRESULT(1);
                    }
                }
                WM_MOUSEWHEEL => {
                    WHEEL.fetch_add((info.mouseData >> 16) as u16 as i16 as i32, Ordering::Relaxed);
                    return LRESULT(1);
                }
                _ => {}
            }
        }
        // SAFETY: passing on what the system passed.
        unsafe { CallNextHookEx(None, code, wparam, lparam) }
    }

    const START: Vec2 = vec2(0.0, -140.0);
    const PX: u32 = 32;

    #[derive(Default)]
    pub struct Pointer {
        thread: Option<(u32, std::thread::JoinHandle<()>)>,
        at: Option<Pos2>,
        taken: (i64, i64),
        window: Option<PanelWindow>,
        look: (u32, u32),
    }

    impl Pointer {
        pub fn active(&self) -> bool {
            self.thread.is_some()
        }

        pub fn at(&self) -> Option<Pos2> {
            self.at
        }

        /// `wheel`: VRChat's wheel's centre and its unit in the window, over whose top it starts.
        #[allow(clippy::too_many_arguments)]
        pub fn follow(&mut self, wanted: bool, origin: Pos2, client: Vec2, wheel: (Pos2, f32), game: HWND, keep: bool) {
            if !wanted {
                self.stop();
                return;
            }
            let _ = keep;
            if self.thread.is_none() {
                let start = self.at.unwrap_or(origin + wheel.0.to_vec2() + START * wheel.1);
                self.at = Some(start);
                self.taken = (0, 0);
                GAME.store(game.0 as isize as i64, Ordering::Relaxed);
                self.begin();
            }
            let (dx, dy) = (DX.load(Ordering::Relaxed), DY.load(Ordering::Relaxed));
            let moved = vec2((dx - self.taken.0) as f32, (dy - self.taken.1) as f32);
            self.taken = (dx, dy);
            let window = egui::Rect::from_min_size(origin, client);
            let at = (self.at.unwrap_or(origin) + moved).clamp(window.min, window.max);
            self.at = Some(at);
            let accent = super::super::super::panels::look::accent();
            // SAFETY: a plain query; a window gone answers 0.
            let px = (PX * unsafe { windows::Win32::UI::HiDpi::GetDpiForWindow(game) }.max(96) / 96).clamp(PX, PX * 4);
            let look = (u32::from_be_bytes([0, accent.r(), accent.g(), accent.b()]), px);
            if self.look != look {
                self.look = look;
                self.window = None;
            }
            let scale = px as f32 / cursor::BOX;
            if self.window.is_none() {
                self.window = PanelWindow::new(px, px, false).map_err(|e| log_warn!("pointer window: {e}", e = e)).ok().map(|mut w| {
                    let picture = cursor::picture(px, scale, accent);
                    w.picture(&picture, [0, 0, px, px]);
                    w
                });
            }
            if let Some(w) = self.window.as_mut() {
                let tip = cursor::TIP.to_vec2() * scale;
                let spot = POINT { x: (at.x - tip.x).round() as i32, y: (at.y - tip.y).round() as i32 };
                if !w.shown || w.at != spot {
                    w.place(spot, 255);
                }
            }
        }

        fn begin(&mut self) {
            DX.store(0, Ordering::Relaxed);
            DY.store(0, Ordering::Relaxed);
            RIGHT.store(false, Ordering::Relaxed);
            MIDDLE.store(false, Ordering::Relaxed);
            let (x, y) = cursor_at();
            REST_X.store(x, Ordering::Relaxed);
            REST_Y.store(y, Ordering::Relaxed);
            let (tx, rx) = std::sync::mpsc::channel();
            let abandoned = std::sync::Arc::new(AtomicBool::new(false));
            let late = abandoned.clone();
            let spawned = std::thread::Builder::new().name("orbit-mouse-hook".into()).spawn(move || {
                // SAFETY: a low-level hook of this thread, unset below.
                unsafe {
                    let module = GetModuleHandleW(None).unwrap_or_default();
                    let Ok(set) = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), Some(module.into()), 0) else {
                        let _ = tx.send(0);
                        return;
                    };
                    let held = windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x01) as u16 & 0x8000 != 0;
                    *EDGES.locked() = Some(Edges::started(held));
                    if late.load(Ordering::Acquire) || tx.send(windows::Win32::System::Threading::GetCurrentThreadId()).is_err() {
                        let _ = UnhookWindowsHookEx(set);
                        return;
                    }
                    SET.store(true, Ordering::Relaxed);
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                    SET.store(false, Ordering::Relaxed);
                    let _ = UnhookWindowsHookEx(set);
                }
            });
            let answer = rx.recv_timeout(Duration::from_secs(1));
            if answer.is_err() {
                abandoned.store(true, Ordering::Release);
            }
            drop(rx);
            if let (Ok(handle), Ok(id)) = (spawned, answer) {
                if id != 0 {
                    self.thread = Some((id, handle));
                }
            }
        }

        pub(in crate::overlay::orbit::desktop) fn window(&self) -> Option<&PanelWindow> {
            self.window.as_ref()
        }

        pub fn raise(&self) {
            if let Some(w) = self.window.as_ref().filter(|w| w.shown) {
                w.raise();
            }
        }

        pub fn stop(&mut self) {
            SET.store(false, Ordering::Relaxed);
            HOLD.store(false, Ordering::Relaxed);
            if let Some((id, handle)) = self.thread.take() {
                // SAFETY: a message to the hook's own thread.
                unsafe {
                    let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0));
                }
                let _ = handle.join();
            }
            if let Some(w) = self.window.as_mut() {
                w.hide();
            }
            self.at = None;
        }

        /// Drops the hidden pointer HWND + GDI bitmap when desktop overlays are idle.
        pub(in crate::overlay::orbit::desktop) fn evict(&mut self) {
            if !self.active() {
                self.window = None;
                self.look = (0, 0);
            }
        }

        pub fn take_buttons(&mut self) -> Vec<bool> {
            EDGES.locked().as_mut().map(Edges::take).unwrap_or_default()
        }
    }

    impl Drop for Pointer {
        fn drop(&mut self) {
            self.stop();
        }
    }
}
