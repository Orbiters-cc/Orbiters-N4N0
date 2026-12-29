//! Windows' desktop, read into a [`World`]: displays, taskbars, the windows that are seen, and which of them may be pushed. It is read
//! when Windows says that something changed, never by asking again and again.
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
/// Whether a program has more rights than others: its windows are left alone. One that cannot be asked counts as such.
fn mighty(process: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process);
        if h.is_null() {
            return true;
        }
        let mut token = null_mut();
        let mut up = TOKEN_ELEVATION { TokenIsElevated: 1 };
        if OpenProcessToken(h, TOKEN_QUERY, &mut token) != 0 {
            let mut n = 0;
            GetTokenInformation(token, TokenElevation, (&raw mut up).cast(), size_of::<TOKEN_ELEVATION>() as u32, &mut n);
            CloseHandle(token);
        }
        CloseHandle(h);
        up.TokenIsElevated != 0
    }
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
            (*(to as *mut Vec<Screen>)).push(Screen { id: m as u64, all: area(i.rcMonitor), scale: x as f32 / 96.0 });
        }
    }
    1
}
fn displays() -> Vec<Screen> {
    let mut v: Vec<Screen> = vec![];
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(display), (&raw mut v) as LPARAM) };
    v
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
    ears: Ears,
    mighty: HashMap<u32, bool>,
    /// Displays, read again when Windows says so.
    screens: Vec<Screen>,
    /// In a rehearsal: the window that would be in front. (On a desktop that is not shown there is none.)
    pub front: Option<HWND>,
    /// How often it was read, for measuring.
    pub read: u32,
}
impl Desk {
    pub fn new() -> Self {
        Self { ears: Ears::new(), ..Default::default() }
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
        let mut world = World { screens: self.screens.clone(), ..World::default() };
        let mut all: Vec<HWND> = vec![];
        unsafe { EnumWindows(Some(list), (&raw mut all) as LPARAM) };
        let mut of = vec![];
        let me = unsafe { GetCurrentProcessId() };
        for w in all {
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
            if q.w() < 2.0 || q.h() < 2.0 || !self.screens.iter().any(|s| s.all.over(&q)) || cloaked(w) {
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
            let whole = self.screens.iter().any(|s| q.covers(&s.all));
            let zoomed = unsafe { IsZoomed(w) } != 0;
            let plain = style & WS_CAPTION == WS_CAPTION && style & WS_CHILD == 0 && ex & WS_EX_TOOLWINDOW == 0 && !name.starts_with("Windows.UI.Core") && !name.starts_with("XamlExplorerHost");
            let moves = plain && !zoomed && !whole && unsafe { IsHungAppWindow(w) } == 0 && !*self.mighty.entry(process).or_insert_with(|| mighty(process));
            world.panes.push(Pane { id: w as u64, r: q, moves });
        }
        self.mighty.retain(|id, _| of.contains(id));
        self.ears.listen(&of);
        Some(world)
    }
    /// A taskbar that hides itself leaves a line at the edge: that is no ground.
    fn bar(&self, q: R) -> Option<R> {
        let s = self.screens.iter().find(|s| s.all.over(&q))?.all;
        let shown = r(q.x0.max(s.x0), q.y0.max(s.y0), q.x1.min(s.x1), q.y1.min(s.y1));
        (shown.w().min(shown.h()) > 6.0).then_some(shown)
    }
    /// Whether a game or a film has a display to itself.
    pub fn full(&self) -> Full {
        let mut state = 0;
        if self.front.is_none() && unsafe { SHQueryUserNotificationState(&mut state) } >= 0 && (state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE) {
            return Full::All;
        }
        let w = self.front.unwrap_or_else(|| unsafe { GetForegroundWindow() });
        if w.is_null() || matches!(class(w).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd") || unsafe { IsWindowVisible(w) } == 0 || cloaked(w) {
            return Full::No;
        }
        // (One that is only maximised, over a taskbar that hides itself, still has its title.)
        let titled = unsafe { GetWindowLongW(w, GWL_STYLE) as u32 } & WS_CAPTION == WS_CAPTION && unsafe { IsZoomed(w) } != 0;
        let q = window_rect(w).map(area).unwrap_or_default();
        self.screens.iter().find(|s| !titled && q.covers(&s.all)).map_or(Full::No, |s| Full::On(s.id))
    }
    /// The window somebody is busy with: it stays where it is.
    pub fn busy() -> Option<u64> {
        let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        let now = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount() };
        let quiet = unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetLastInputInfo(&mut i) } != 0 && now.wrapping_sub(i.dwTime) > 20_000;
        let w = unsafe { GetForegroundWindow() };
        (!quiet && !w.is_null()).then_some(w as u64)
    }
}

/// Windows it moved, and where they were: they can all be put back.
#[derive(Default)]
pub struct Moves {
    /// Its window's left edge before, and where it was left last.
    was: RefCell<HashMap<u64, (i32, i32)>>,
}
impl Moves {
    pub fn any(&self) -> bool {
        !self.was.borrow().is_empty()
    }
    /// Its seen left side goes to `x`. Nothing else of it changes.
    pub fn go(&self, id: u64, x: i32) {
        let w = id as HWND;
        let (Some(whole), Some(seen)) = (window_rect(w), seen_rect(w)) else { return };
        // Never while a button is held: somebody may be moving it, or something in it.
        if x == seen.left || held() || unsafe { IsZoomed(w) != 0 || IsIconic(w) != 0 } {
            return;
        }
        let to = whole.left + x - seen.left;
        self.was.borrow_mut().entry(id).or_insert((whole.left, to)).1 = to;
        self.set(w, to, whole.top);
    }
    fn set(&self, w: HWND, x: i32, y: i32) {
        unsafe { SetWindowPos(w, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS) };
    }
    /// Each where it was, but for those somebody has moved since.
    pub fn back(&self) -> u32 {
        let mut n = 0;
        for (id, (was, left)) in self.was.borrow_mut().drain() {
            let w = id as HWND;
            if let Some(q) = window_rect(w).filter(|q| (q.left - left).abs() <= 2 && unsafe { IsZoomed(w) == 0 && IsIconic(w) == 0 }) {
                self.set(w, was, q.top);
                n += 1;
            }
        }
        n
    }
}
fn held() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|k| unsafe { GetAsyncKeyState(i32::from(*k)) } < 0)
}
/// Where the mouse is; none on a desktop that is not the one shown.
/// Whether what is seen there is this process's, or ours.
pub fn shows(at: P, process: u32) -> bool {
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
pub fn cursor() -> Option<P> {
    let mut q = POINT { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut q) } != 0).then(|| p(q.x as f32, q.y as f32))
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
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
        let mut last = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
        unsafe { GetLastInputInfo(&mut last) };
        let pressed = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|b| unsafe { GetAsyncKeyState(i32::from(*b)) } < 0);
        // Something came, and the pointer did not move: a key, a click or the wheel.
        let other = self.last.is_some_and(|(t, was)| t != last.dwTime && was == at);
        self.last = Some((last.dwTime, at));
        if pressed || other {
            self.used = Some(std::time::Instant::now());
        }
        self.used.is_none_or(|u| u.elapsed().as_secs_f32() > FREE_AFTER)
    }
    /// From its tip to the arrow's lower right end, as large as it is on the display; none while there is no pointer to see.
    pub fn arrow(&mut self, scale: f32) -> Option<P> {
        let mut now = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..unsafe { zeroed() } };
        if unsafe { GetCursorInfo(&mut now) } == 0 || now.flags != CURSOR_SHOWING {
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
