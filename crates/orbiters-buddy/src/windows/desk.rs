//! Windows' desktop, read into a [`World`]: displays, taskbars, the windows that are seen, and which of them may be pushed. It is read
//! when Windows says that something changed, never by asking again and again.
//!
//! While a game runs nothing of that is done ([`game`]): anti-cheats look for programs that go through the windows of others, open
//! them, listen to them or read keys and the pointer. The displays are ground then, without what their taskbars take, and Windows says
//! by itself when that changes. Everything of that kind goes through one door, [`may`], which is shut meanwhile.
use crate::world::{Bar, P, Pane, R, Screen, World, p, r};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::LASTINPUTINFO;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    static DIRTY: Cell<bool> = const { Cell::new(true) };
    static FRONT: Cell<bool> = const { Cell::new(true) };
    static HEARD: Cell<u32> = const { Cell::new(0) };
}

/// What is asked of Windows about others: their windows and programs, the keys, the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Call {
    /// Which windows there are, and each of them.
    Windows,
    /// What rights a program has: it is opened for that.
    Program,
    /// To be told what the windows of others do.
    Hook,
    Front,
    /// The window at a place.
    Under,
    /// When something was pressed or moved last.
    Input,
    Keys,
    Pointer,
    /// To put a window of somebody else's elsewhere.
    Move,
}
thread_local! {
    static GAME: Cell<bool> = const { Cell::new(false) };
    static MADE: RefCell<Vec<Call>> = const { RefCell::new(vec![]) };
    static COUNT: Cell<u32> = const { Cell::new(0) };
}
/// The one door for all of [`Call`]: shut while a game runs. (In this crate's tests it is never open: they are not to look at the
/// desktop of whoever runs them.)
pub(super) fn may(call: Call) -> bool {
    COUNT.set(COUNT.get() + 1);
    if cfg!(test) {
        MADE.with_borrow_mut(|m| m.push(call));
    }
    !GAME.get() && !cfg!(test)
}
/// How often anything of [`Call`] was wanted so far, the door shut or not: nothing is while a game runs.
pub fn calls() -> u32 {
    COUNT.get()
}

/// Something moved, came or went.
pub fn dirty() {
    DIRTY.set(true);
}
pub fn is_dirty() -> bool {
    DIRTY.get()
}
/// Another window came to the front since this was asked last.
pub fn front_changed() -> bool {
    FRONT.replace(false)
}
/// How many of Windows' notices came, for measuring.
pub fn heard() -> u32 {
    HEARD.get()
}

unsafe extern "system" fn told(_: HWINEVENTHOOK, event: u32, w: HWND, object: i32, child: i32, _: u32, _: u32) {
    // (One that was on its way as they were let go of.)
    if GAME.get() {
        return;
    }
    HEARD.set(HEARD.get() + 1);
    if event == EVENT_SYSTEM_FOREGROUND {
        FRONT.set(true);
        DIRTY.set(true);
    } else if event == EVENT_SYSTEM_MINIMIZESTART || event == EVENT_SYSTEM_MINIMIZEEND || object == OBJID_WINDOW && child == 0 && !w.is_null() {
        // (A button's or a page's own window inside another is none of ours.)
        if event == EVENT_OBJECT_DESTROY || event == EVENT_OBJECT_REORDER || unsafe { GetAncestor(w, GA_ROOT) } == w {
            DIRTY.set(true);
        }
    }
}

/// Windows' notices. What moves is only listened to in the programs whose windows are seen: the mouse pointer's own movement is told
/// the same way, up to a thousand times a second, by nobody of these.
#[derive(Default)]
pub struct Ears {
    all: Vec<HWINEVENTHOOK>,
    of: HashMap<u32, HWINEVENTHOOK>,
}
impl Ears {
    fn hook(from: u32, to: u32, process: u32) -> HWINEVENTHOOK {
        if !may(Call::Hook) {
            return null_mut();
        }
        unsafe { SetWinEventHook(from, to, null_mut(), Some(told), process, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
    }
    pub fn new() -> Self {
        let all = [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_DESTROY, EVENT_OBJECT_REORDER),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
        ];
        Self { all: all.iter().map(|&(a, b)| Self::hook(a, b, 0)).collect(), of: HashMap::new() }
    }
    fn listen(&mut self, to: &[u32]) {
        self.of.retain(|id, h| {
            let kept = to.contains(id);
            if !kept {
                unsafe { UnhookWinEvent(*h) };
            }
            kept
        });
        for &id in to {
            self.of.entry(id).or_insert_with(|| Self::hook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, id));
        }
    }
}
impl Drop for Ears {
    fn drop(&mut self) {
        self.all.iter().chain(self.of.values()).for_each(|h| unsafe {
            UnhookWinEvent(*h);
        });
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn class(w: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(w, b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn area(q: RECT) -> R {
    r(q.left as f32, q.top as f32, q.right as f32, q.bottom as f32)
}
fn window_rect(w: HWND) -> Option<RECT> {
    let mut q = unsafe { zeroed::<RECT>() };
    (unsafe { GetWindowRect(w, &mut q) } != 0).then_some(q)
}
/// A window as it is seen, without the clear frame Windows keeps round it.
fn seen_rect(w: HWND) -> Option<RECT> {
    let mut q = unsafe { zeroed::<RECT>() };
    let told = unsafe { DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS as u32, (&raw mut q).cast(), size_of::<RECT>() as u32) };
    if told >= 0 && q.right > q.left { Some(q) } else { window_rect(w) }
}
fn cloaked(w: HWND) -> bool {
    let mut c = 0u32;
    unsafe { DwmGetWindowAttribute(w, DWMWA_CLOAKED as u32, (&raw mut c).cast(), 4) >= 0 && c != 0 }
}
/// What a program says of itself; none where it cannot be asked.
fn opened<T>(process: u32, ask: impl FnOnce(HANDLE) -> T) -> Option<T> {
    if !may(Call::Program) {
        return None;
    }
    // SAFETY: opened for that one question, and closed again.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if h.is_null() {
            return None;
        }
        let said = ask(h);
        CloseHandle(h);
        Some(said)
    }
}
/// Whether a program has more rights than others: its windows are left alone. One that cannot be asked counts as such.
fn mighty(process: u32) -> bool {
    opened(process, |h| unsafe {
        let mut token = null_mut();
        let mut up = TOKEN_ELEVATION { TokenIsElevated: 1 };
        if OpenProcessToken(h, TOKEN_QUERY, &mut token) != 0 {
            let mut n = 0;
            GetTokenInformation(token, TokenElevation, (&raw mut up).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
            CloseHandle(token);
        }
        up.TokenIsElevated != 0
    })
    .unwrap_or(true)
}
/// Whose window it is, and since when that program runs: both together are nobody else's, also after the window is gone.
pub(super) fn born(window: u64) -> Option<(u32, u64)> {
    let mut process = 0;
    unsafe { GetWindowThreadProcessId(window as HWND, &mut process) };
    if process == 0 {
        return None;
    }
    let since = |h| unsafe {
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [a, b, c, d] = &mut t;
        (GetProcessTimes(h, a, b, c, d) != 0).then(|| (process, u64::from(t[0].dwHighDateTime) << 32 | u64::from(t[0].dwLowDateTime)))
    };
    // (This one's own is opened by nobody.)
    if process == unsafe { GetCurrentProcessId() } {
        return since(unsafe { windows_sys::Win32::System::Threading::GetCurrentProcess() });
    }
    opened(process, since).flatten()
}

/// Every window there is, from the front to the back.
fn windows() -> Vec<HWND> {
    let mut all: Vec<HWND> = vec![];
    if may(Call::Windows) {
        unsafe { EnumWindows(Some(list), (&raw mut all) as LPARAM) };
    }
    all
}
/// The programs that have a window over all others now, but for this one and the taskbar's.
pub(super) fn tops() -> Vec<u32> {
    let (mut all, me) = (vec![], unsafe { GetCurrentProcessId() });
    for w in windows() {
        let mut process = 0;
        let over = unsafe { IsWindowVisible(w) != 0 && IsIconic(w) == 0 && GetWindowLongW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0 && GetWindowThreadProcessId(w, &mut process) != 0 };
        if over && process != me && !all.contains(&process) && seen_rect(w).is_some_and(|q| q.right - q.left > 40 && q.bottom - q.top > 16) && !cloaked(w) {
            all.push(process);
        }
    }
    all
}
/// Somebody is there: something was pressed or moved within some minutes.
pub(super) fn present() -> bool {
    let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() };
    last_input().is_some_and(|last| now.wrapping_sub(last) < 180_000)
}
/// The window in front; none on a desktop that is not shown.
fn front() -> HWND {
    if may(Call::Front) { unsafe { GetForegroundWindow() } } else { null_mut() }
}
/// When something was pressed or moved last, on Windows' clock.
fn last_input() -> Option<u32> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetLastInputInfo;
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    (may(Call::Input) && unsafe { GetLastInputInfo(&mut i) } != 0).then_some(i.dwTime)
}

unsafe extern "system" fn list(w: HWND, to: LPARAM) -> i32 {
    unsafe { (*(to as *mut Vec<HWND>)).push(w) };
    1
}
unsafe extern "system" fn display(m: HMONITOR, _: HDC, _: *mut RECT, to: LPARAM) -> i32 {
    let mut i = unsafe { zeroed::<MONITORINFO>() };
    i.cbSize = size_of::<MONITORINFO>() as u32;
    let (mut x, mut y) = (96, 96);
    unsafe {
        if GetMonitorInfoW(m, &mut i) != 0 {
            GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            (*(to as *mut Vec<(Screen, R)>)).push((Screen { id: m as u64, all: area(i.rcMonitor), scale: x as f32 / 96.0 }, area(i.rcWork)));
        }
    }
    1
}
/// The displays, each with what its taskbar leaves of it. One that hides itself takes nothing.
fn displays() -> Vec<(Screen, R)> {
    let mut v: Vec<(Screen, R)> = vec![];
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(display), (&raw mut v) as LPARAM) };
    v
}
/// The taskbars, by what is missing of the displays: nothing is asked of them, nor of any window.
fn taken(screens: &[(Screen, R)]) -> Vec<Bar> {
    let mut bars = vec![];
    for (s, free) in screens {
        let a = s.all;
        let sides = [r(a.x0, free.y1, a.x1, a.y1), r(a.x0, a.y0, a.x1, free.y0), r(a.x0, a.y0, free.x0, a.y1), r(free.x1, a.y0, a.x1, a.y1)];
        for (k, q) in sides.into_iter().enumerate() {
            if q.w().min(q.h()) > 6.0 {
                bars.push(Bar { id: s.id.rotate_left(8) ^ (1 << 62) ^ k as u64, r: q });
            }
        }
    }
    bars
}
/// How often the display shows a picture, times a second.
pub fn beat(m: u64) -> f32 {
    unsafe {
        let mut i = zeroed::<MONITORINFOEXW>();
        i.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let mut d = zeroed::<DEVMODEW>();
        d.dmSize = size_of::<DEVMODEW>() as u16;
        let ok = GetMonitorInfoW(m as HMONITOR, (&raw mut i).cast()) != 0 && EnumDisplaySettingsW(i.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut d) != 0;
        if ok && d.dmDisplayFrequency > 1 { d.dmDisplayFrequency as f32 } else { 60.0 }
    }
}

/// What a full-screen picture is on: the display, or every one of them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Full {
    No,
    On(u64),
    All,
}

#[derive(Default)]
pub struct Desk {
    /// None while a game runs.
    ears: Option<Ears>,
    mighty: HashMap<u32, bool>,
    /// Displays, and what their taskbars leave of them, read again when Windows says so.
    screens: Vec<(Screen, R)>,
    /// In a rehearsal: the window that would be in front. (On a desktop that is not shown there is none.)
    pub front: Option<HWND>,
    /// And what Windows would say of what fills the displays, beside a game.
    pub said: Option<i32>,
    /// And whether it may put things elsewhere ([`super::alone`]).
    pub lets: Option<bool>,
    /// Somebody is at the computer, whatever Windows says: for a trial in a sandbox on a desktop nobody sees, and never otherwise.
    pub there: bool,
    /// How often it was read, for measuring.
    pub read: u32,
}
impl Desk {
    /// `game`: one runs.
    pub fn new(game: bool) -> Self {
        let mut desk = Self::default();
        desk.game(game);
        desk
    }
    /// A game runs, or no more: from here on nothing of [`Call`] is done, and what listens is let go of at once.
    pub fn game(&mut self, on: bool) {
        GAME.set(on);
        self.ears = (!on).then(Ears::new);
        self.mighty.clear();
        self.displays_changed();
    }
    pub fn displays_changed(&mut self) {
        self.screens.clear();
        dirty();
    }
    /// The desktop, where something changed since the last time.
    pub fn read(&mut self) -> Option<World> {
        if !DIRTY.replace(false) {
            return None;
        }
        self.read += 1;
        if self.screens.is_empty() {
            self.screens = displays();
        }
        let mut world = World { screens: self.screens.iter().map(|s| s.0).collect(), ..World::default() };
        if GAME.get() {
            world.bars = taken(&self.screens);
            return Some(world);
        }
        let mut of = vec![];
        let me = unsafe { GetCurrentProcessId() };
        for w in windows() {
            if unsafe { IsWindowVisible(w) == 0 || IsIconic(w) != 0 } {
                continue;
            }
            let mut process = 0;
            unsafe { GetWindowThreadProcessId(w, &mut process) };
            if process == me {
                continue;
            }
            let (style, ex) = unsafe { (GetWindowLongW(w, GWL_STYLE) as u32, GetWindowLongW(w, GWL_EXSTYLE) as u32) };
            // What clicks go through is not there: overlays, and other companions of this kind.
            if ex & WS_EX_TRANSPARENT != 0 {
                continue;
            }
            let Some(q) = seen_rect(w).map(area) else { continue };
            if q.w() < 2.0 || q.h() < 2.0 || !self.screens.iter().any(|s| s.0.all.over(&q)) || cloaked(w) {
                continue;
            }
            let name = class(w);
            if name == "Shell_TrayWnd" || name == "Shell_SecondaryTrayWnd" {
                if !of.contains(&process) {
                    of.push(process);
                }
                if let Some(q) = self.bar(q) {
                    world.bars.push(Bar { id: w as u64, r: q });
                }
                continue;
            }
            // The desktop itself, tips, menus and other small things that come and go.
            if matches!(name.as_str(), "Progman" | "WorkerW" | "#32768" | "tooltips_class32") || ex & WS_EX_NOACTIVATE != 0 || q.w() < 120.0 || q.h() < 60.0 {
                continue;
            }
            // Clear all over, whatever it is for.
            let mut alpha = 255u8;
            let mut how = 0;
            if ex & WS_EX_LAYERED != 0 && unsafe { GetLayeredWindowAttributes(w, null_mut(), &mut alpha, &mut how) } != 0 && how & LWA_ALPHA != 0 && alpha < 26 {
                continue;
            }
            if !of.contains(&process) {
                of.push(process);
            }
            let whole = self.screens.iter().any(|s| q.covers(&s.0.all));
            let zoomed = unsafe { IsZoomed(w) } != 0;
            let plain = style & WS_CAPTION == WS_CAPTION && style & WS_CHILD == 0 && ex & WS_EX_TOOLWINDOW == 0 && !name.starts_with("Windows.UI.Core") && !name.starts_with("XamlExplorerHost");
            // (Nor one that asks something, or that is asked something: a dialog, or what waits for one.)
            let asks = name == "#32770" || ex & WS_EX_DLGMODALFRAME != 0 || unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(w) == 0 || !GetWindow(w, GW_OWNER).is_null() };
            let moves = plain && !asks && !zoomed && !whole && unsafe { IsHungAppWindow(w) } == 0 && !*self.mighty.entry(process).or_insert_with(|| mighty(process));
            world.panes.push(Pane { id: w as u64, r: q, moves });
        }
        self.mighty.retain(|id, _| of.contains(id));
        if let Some(ears) = &mut self.ears {
            ears.listen(&of);
        }
        Some(world)
    }
    /// A taskbar that hides itself leaves a line at the edge: that is no ground.
    fn bar(&self, q: R) -> Option<R> {
        let s = self.screens.iter().find(|s| s.0.all.over(&q))?.0.all;
        let shown = r(q.x0.max(s.x0), q.y0.max(s.y0), q.x1.min(s.x1), q.y1.min(s.y1));
        (shown.w().min(shown.h()) > 6.0).then_some(shown)
    }
    /// Whether a game or a film has a display to itself. While a game runs Windows alone is asked, which does not say on which: all.
    pub fn full(&self) -> Full {
        let mut state = 0;
        let known = self.front.is_none() && unsafe { SHQueryUserNotificationState(&mut state) } >= 0;
        if GAME.get() {
            return if self.said.or(known.then_some(state)).is_some_and(fills) { Full::All } else { Full::No };
        }
        if known && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE) {
            return Full::All;
        }
        let w = self.front.unwrap_or_else(front);
        if w.is_null() || matches!(class(w).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") || unsafe { IsWindowVisible(w) } == 0 || cloaked(w) {
            return Full::No;
        }
        // (One that is only maximised, over a taskbar that hides itself, still has its title.)
        let titled = unsafe { GetWindowLongW(w, GWL_STYLE) as u32 } & WS_CAPTION == WS_CAPTION && unsafe { IsZoomed(w) } != 0;
        let q = window_rect(w).map(area).unwrap_or_default();
        self.screens.iter().find(|s| !titled && q.covers(&s.0.all)).map_or(Full::No, |s| Full::On(s.0.id))
    }
    /// The display with this place on it; nowhere: the first one, where it comes down from above.
    pub fn display(&self, at: Option<P>) -> u64 {
        let on = |at: P| self.screens.iter().find(|s| s.0.all.has(at));
        at.and_then(on).or_else(|| on(p(1.0, 1.0))).or(self.screens.first()).map_or(0, |s| s.0.id)
    }
    /// The window in front is this program's.
    pub fn front_is(&self, process: u32) -> bool {
        let mut of = 0;
        let w = self.front.unwrap_or_else(front);
        !w.is_null() && unsafe { GetWindowThreadProcessId(w, &mut of) } != 0 && of == process
    }
    /// The window somebody is busy with: it stays where it is.
    pub fn busy() -> Option<u64> {
        let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() };
        let quiet = last_input().is_some_and(|last| now.wrapping_sub(last) > 20_000);
        let w = front();
        (!quiet && !w.is_null()).then_some(w as u64)
    }
}

/// Whether something fills a display, by Windows' own word: a game, a film, or a talk being given.
fn fills(state: i32) -> bool {
    matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

/// A window's whole frame, its corner.
pub(super) fn whole_rect(id: u64) -> Option<[i32; 2]> {
    let w = id as HWND;
    window_rect(w).filter(|_| !is_away(id)).map(|q| [q.left, q.top])
}
/// Made as large as the display, or down on the taskbar: it has no place now, and is where it was left once that is over.
pub(super) fn is_away(id: u64) -> bool {
    unsafe { IsZoomed(id as HWND) != 0 || IsIconic(id as HWND) != 0 }
}
/// Its program does what it is told: it has nothing left to do then of what it was told before. Asked for so many milliseconds at most.
pub(super) fn answers(id: u64, most: u32) -> bool {
    unsafe { SendMessageTimeoutW(id as HWND, WM_NULL, 0, 0, SMTO_ABORTIFHUNG, most, null_mut()) != 0 }
}
/// Its corner goes there. Nothing else of it changes: not its size, not what it is before or behind, nor who has the keyboard.
pub(super) fn set_window(id: u64, to: [i32; 2]) {
    unsafe { SetWindowPos(id as HWND, null_mut(), to[0], to[1], 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
}
/// Its seen left side goes to `x`.
pub(super) fn slide(id: u64, x: i32) {
    let (Some(whole), Some(seen)) = (whole_rect(id), seen_rect(id as HWND)) else { return };
    if x != seen.left {
        set_window(id, [whole[0] + x - seen.left, whole[1]]);
    }
}
/// A button of the mouse is down.
pub(super) fn held() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    may(Call::Keys) && [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(i32::from(*k)) } < 0)
}
/// Whether what is seen there is this process's, or ours.
pub fn shows(at: P, process: u32) -> bool {
    if !may(Call::Under) {
        return false;
    }
    let mut of = 0;
    unsafe {
        let w = WindowFromPoint(POINT { x: at.x as i32, y: at.y as i32 });
        if w.is_null() {
            return false;
        }
        GetWindowThreadProcessId(w, &mut of);
        of == process || of == GetCurrentProcessId()
    }
}
/// Where the mouse is; none on a desktop that is not the one shown.
pub fn cursor() -> Option<P> {
    let mut q = POINT { x: 0, y: 0 };
    (may(Call::Pointer) && unsafe { GetCursorPos(&mut q) } != 0).then(|| p(q.x as f32, q.y as f32))
}

/// What the person does with the mouse and the keys, as far as the avatar has to know: whether anybody uses them now (never what is
/// typed or pressed), and how large the arrow is.
#[derive(Default)]
pub struct Hand {
    used: Option<std::time::Instant>,
    /// Windows' time of the last input of any kind, and where the pointer was then.
    last: Option<(u32, Option<P>)>,
    arrow: Option<(HCURSOR, P)>,
}
/// Nobody has pressed, typed or scrolled for so long: the pointer only rests there.
const FREE_AFTER: f32 = 2.5;
impl Hand {
    pub fn calm(&mut self, at: Option<P>) -> bool {
        let last = last_input().unwrap_or_default();
        // Something came, and the pointer did not move: a key, a click or the wheel.
        let other = self.last.is_some_and(|(t, was)| t != last && was == at);
        self.last = Some((last, at));
        if held() || other {
            self.used = Some(std::time::Instant::now());
        }
        self.used.is_none_or(|u| u.elapsed().as_secs_f32() > FREE_AFTER)
    }
    /// From its tip to the arrow's lower right end, as large as it is on the display; none while there is no pointer to see.
    pub fn arrow(&mut self, scale: f32) -> Option<P> {
        let mut now = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..unsafe { zeroed() } };
        if !may(Call::Pointer) || unsafe { GetCursorInfo(&mut now) } == 0 || now.flags != CURSOR_SHOWING {
            return None;
        }
        if self.arrow.is_none_or(|a| a.0 != now.hCursor) {
            self.arrow = Some((now.hCursor, extent(now.hCursor).unwrap_or(p(12.0 / 32.0, 19.0 / 32.0))));
        }
        self.arrow.map(|a| a.1 * (base_size() * scale))
    }
}
/// The size chosen for the pointer in Windows' settings.
fn base_size() -> f32 {
    use windows_sys::Win32::System::Registry::*;
    let (mut n, mut len) = (0u32, 4u32);
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide("Control Panel\\Cursors").as_ptr(), wide("CursorBaseSize").as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut n).cast(), &mut len) } == 0;
    if ok { (n as f32).clamp(32.0, 256.0) } else { 32.0 }
}
/// From the hot spot to the end of what is drawn of a cursor, of its picture's height.
fn extent(c: HCURSOR) -> Option<P> {
    unsafe {
        let mut i = zeroed::<ICONINFO>();
        if GetIconInfo(c, &mut i) == 0 {
            return None;
        }
        let colour = !i.hbmColor.is_null();
        let map = if colour { i.hbmColor } else { i.hbmMask };
        let mut b = zeroed::<BITMAP>();
        let known = GetObjectW(map, size_of::<BITMAP>() as i32, (&raw mut b).cast()) != 0;
        // One without colours has its two masks under each other.
        let (w, all) = (b.bmWidth.max(1), b.bmHeight.max(1));
        let h = if colour { all } else { all / 2 };
        let mut px = vec![0u32; (w * all) as usize];
        let mut head = zeroed::<BITMAPINFO>();
        head.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -all, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let dc = GetDC(null_mut());
        let read = known && GetDIBits(dc, map, 0, all as u32, px.as_mut_ptr().cast(), &mut head, DIB_RGB_COLORS) != 0;
        ReleaseDC(null_mut(), dc);
        DeleteObject(i.hbmMask);
        if colour {
            DeleteObject(i.hbmColor);
        }
        if !read {
            return None;
        }
        let seen = |x: i32, y: i32| {
            let at = |y: i32| px[(y * w + x) as usize];
            if colour { at(y) >> 24 > 100 } else { at(y) & 0xff_ffff == 0 || at(y + h) & 0xff_ffff != 0 }
        };
        let (mut x1, mut y1) = (0, 0);
        for y in 0..h {
            for x in 0..w {
                if seen(x, y) {
                    (x1, y1) = (x1.max(x + 1), y1.max(y + 1));
                }
            }
        }
        let end = p((x1 - i.xHotspot as i32).max(4) as f32, (y1 - i.yHotspot as i32).max(6) as f32);
        (x1 > 0).then(|| end * (1.0 / h as f32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prank::Thing;
    use crate::windows::places::Places;

    /// It is looked for on the display with its place in the app's window: a film on another one is nothing to it.
    #[test]
    fn the_display_it_comes_out_on() {
        let on = |id: u64, x: f32| (Screen { id, all: r(x, 0.0, x + 1920.0, 1080.0), scale: 1.0 }, r(x, 0.0, x + 1920.0, 1040.0));
        let desk = Desk { screens: vec![on(7, -1920.0), on(3, 0.0)], ..Desk::default() };
        assert_eq!(desk.display(Some(p(-600.0, 900.0))), 7);
        assert_eq!(desk.display(Some(p(600.0, 900.0))), 3);
        // From above, on the first; and where its place is on none any more.
        assert_eq!([desk.display(None), desk.display(Some(p(9000.0, 0.0)))], [3; 2]);
    }

    /// What was wanted of [`Call`] while `f` ran.
    fn made(f: impl FnOnce()) -> Vec<Call> {
        MADE.take();
        f();
        MADE.take()
    }
    /// All that is ever asked, as the overlay does it.
    fn everything(desk: &mut Desk, moves: &mut Places) {
        dirty();
        desk.read();
        desk.full();
        Desk::busy();
        cursor();
        shows(p(5.0, 5.0), 1);
        let mut hand = Hand::default();
        hand.calm(None);
        hand.arrow(1.0);
        moves.pane(5, 5);
        moves.all_back();
        mighty(1);
        assert!(!super::super::alone::lets(desk));
    }
    /// With no game all of it is asked, and each is known to the door; the moment one runs, what listens is let go of, and the desktop is
    /// read without any of it.
    #[test]
    fn a_game_shuts_the_door_on_everything_of_others() {
        use Call::*;
        let (mut desk, mut moves) = (Desk::new(false), Places::default());
        moves.begins(Thing::Icon(5), Some(p(0.0, 0.0)));
        let all = made(|| everything(&mut desk, &mut moves));
        for call in [Windows, Program, Front, Under, Input, Keys, Pointer, Move] {
            assert!(all.contains(&call), "{call:?} of {all:?}");
        }
        assert_eq!(made(|| desk.game(false)), vec![Hook; 4]);
        // As a game begins, and each time the desktop is read from there on.
        let game = made(|| {
            desk.game(true);
            assert!(desk.ears.is_none());
            for _ in 0..3 {
                desk.displays_changed();
                assert!(desk.read().is_some_and(|w| w.panes.is_empty()));
                desk.full();
            }
        });
        assert_eq!(game, vec![]);
        assert!(moves.any(), "what was moved before is put back once the game is over");
        // Whatever still asks finds it shut.
        everything(&mut desk, &mut moves);
        assert!(moves.any() && !may(Windows));
        assert_eq!(made(|| desk.game(false)), vec![Hook; 4], "over: it listens again");
        GAME.set(false);
    }
    /// Each of these is called at one place, behind the door, and nowhere else of what is drawn and decided here.
    #[test]
    fn there_is_one_door() {
        let (desk, all) = (include_str!("desk.rs"), concat!(include_str!("mod.rs"), include_str!("touch.rs"), include_str!("places.rs"), include_str!("alone.rs"), include_str!("icons.rs")));
        let desk = desk.split("mod tests {").next().unwrap();
        for name in ["EnumWindows", "OpenProcess", "SetWinEventHook", "GetForegroundWindow", "WindowFromPoint", "GetLastInputInfo", "GetAsyncKeyState", "GetCursorPos", "GetCursorInfo"] {
            let call = format!("{name}(");
            assert_eq!((desk.matches(&call).count(), all.matches(&call).count()), (1, 0), "{name}");
        }
        for name in ["SetWindowsHook", "GetKeyState(", "GetKeyboardState", "RegisterRawInput", "ReadProcessMemory", "EnumProcess"] {
            assert!(!desk.contains(name) && !all.contains(name), "{name}");
        }
    }
    /// The ground beside a game: what the taskbar leaves of each display; one that hides itself leaves all of it.
    #[test]
    fn the_taskbar_is_what_is_missing_of_a_display() {
        let screen = |id, x: f32| Screen { id, all: r(x, 0.0, x + 1920.0, 1080.0), scale: 1.0 };
        let bars = taken(&[(screen(1, 0.0), r(0.0, 0.0, 1920.0, 1032.0)), (screen(2, 1920.0), r(1920.0, 0.0, 3840.0, 1080.0)), (screen(3, 3840.0), r(3902.0, 0.0, 5760.0, 1080.0))]);
        assert_eq!(bars.iter().map(|b| b.r).collect::<Vec<_>>(), vec![r(0.0, 1032.0, 1920.0, 1080.0), r(3840.0, 0.0, 3902.0, 1080.0)]);
        assert_ne!(bars[0].id, bars[1].id);
    }
    #[test]
    fn a_full_screen_picture_is_told_by_windows_alone() {
        assert!([QUNS_BUSY, QUNS_RUNNING_D3D_FULL_SCREEN, QUNS_PRESENTATION_MODE].into_iter().all(fills));
        assert!(![QUNS_NOT_PRESENT, QUNS_ACCEPTS_NOTIFICATIONS, QUNS_QUIET_TIME, QUNS_APP].into_iter().any(fills));
    }
}
