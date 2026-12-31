//! The real overlay on a desktop nobody sees, among windows made for it: a script says what happens, and pictures are taken of the
//! overlay's own window where Windows has it. Nothing of this comes near the desktop somebody is using.
use crate::film::{Cue, plan, read, write_png};
use orbiters_buddy::buddy::Buddy;
use orbiters_buddy::windows::desk::{self, wide};
use orbiters_buddy::windows::{App, Ask, Door, Set, Watch};
use orbiters_buddy::world::{P, R, p, r};
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::System::StationsAndDesktops::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const DESKTOP: &str = "N4N0BuddyRehearsal";

/// Whether this thread is on the desktop nobody sees. Everything here stops where it is not.
pub fn unseen() -> bool {
    let mut name = [0u16; 64];
    let mut n = 0;
    let ok = unsafe { GetUserObjectInformationW(GetThreadDesktop(GetCurrentThreadId()), UOI_NAME, name.as_mut_ptr().cast(), 128, &mut n) } != 0;
    let len = name.iter().position(|c| *c == 0).unwrap_or(0);
    ok && String::from_utf16_lossy(&name[..len]) == DESKTOP
}

unsafe extern "system" fn plain(w: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if m == WM_DESTROY && unsafe { GetWindowTextLengthW(w) } == 0 {
        unsafe { PostQuitMessage(0) };
    }
    unsafe { DefWindowProcW(w, m, a, b) }
}
/// The other program: "id,x,y,w,h" for each window, id 9 a taskbar.
pub fn windows(list: &str) {
    assert!(unseen(), "only on the desktop nobody sees");
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        for c in ["N4N0BuddyTest", "Shell_TrayWnd"] {
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: GetModuleHandleW(null()), lpszClassName: wide(c).leak().as_ptr(), hbrBackground: 6 as HBRUSH, ..zeroed() });
        }
        // The first ones are the furthest back.
        for q in list.split(';') {
            let n: Vec<i32> = q.split(',').map(|x| x.trim().parse().expect("a number")).collect();
            let (class, style, ex) = if n[0] == 9 { ("Shell_TrayWnd", WS_POPUP, WS_EX_TOPMOST | WS_EX_TOOLWINDOW) } else { ("N4N0BuddyTest", WS_OVERLAPPEDWINDOW, 0) };
            let w = CreateWindowExW(ex, wide(class).as_ptr(), wide(&format!("test {}", n[0])).as_ptr(), style | WS_VISIBLE, n[1], n[2], n[3], n[4], null_mut(), null_mut(), GetModuleHandleW(null()), null());
            assert!(!w.is_null());
        }
        // Never longer than a rehearsal can take.
        SetTimer(null_mut(), 0, 600_000, None);
        let mut m = zeroed::<MSG>();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if m.message == WM_TIMER && m.hwnd.is_null() {
                break;
            }
            DispatchMessageW(&m);
        }
    }
}

struct Glide {
    w: HWND,
    from: P,
    to: P,
    t: f32,
    secs: f32,
}
struct Since {
    cpu: [u64; 2],
    at: std::time::Instant,
    frames: u32,
    read: u32,
    heard: u32,
}
pub struct Rehearsal {
    mouse: Option<P>,
    /// The button is down on it, beside a game: its window is told where the pointer goes.
    down: bool,
    aim: Option<(P, P, f32, f32)>,
    cues: Vec<Cue>,
    t: f32,
    out: String,
    glides: Vec<Glide>,
    /// A strip of pictures: its name, how often, how many, those taken.
    strip: Option<(String, f32, usize, f32, Vec<Vec<u8>>)>,
    since: Option<Since>,
    others: PROCESS_INFORMATION,
    pub icons: Option<crate::icons::Stand>,
    /// How large it is: which of the sizes there are.
    pub size: usize,
    /// A button of the person's is down.
    button: bool,
}
impl Drop for Rehearsal {
    fn drop(&mut self) {
        if !self.others.hProcess.is_null() {
            unsafe { TerminateProcess(self.others.hProcess, 0) };
        }
    }
}

/// What the process has for itself now, for a rehearsal's log.
pub fn memory(what: &str) {
    let mut m = unsafe { zeroed::<PROCESS_MEMORY_COUNTERS_EX>() };
    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
    println!("memory {what}: {} MB, own {} MB", m.WorkingSetSize >> 20, m.PrivateUsage >> 20);
}
fn test_window(id: f32) -> HWND {
    unsafe { FindWindowW(null(), wide(&format!("test {id}")).as_ptr()) }
}
/// The person puts a made-up window there: "id,x,y".
pub fn moved(to: &str) {
    let n: Vec<i32> = to.split(',').map(|x| x.parse().expect("a number")).collect();
    unsafe { SetWindowPos(test_window(n[0] as f32), null_mut(), n[1], n[2], 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
}
/// The made-up windows of a rehearsal that ended as if it crashed go.
pub fn closes() {
    for id in 1..10 {
        unsafe { PostMessageW(test_window(id as f32), WM_CLOSE, 0, 0) };
    }
}
/// Where the made-up windows are.
pub fn tells() {
    for id in 1..9 {
        let (w, mut q) = (test_window(id as f32), unsafe { zeroed::<RECT>() });
        if !w.is_null() && unsafe { GetWindowRect(w, &mut q) } != 0 {
            println!("window {id}: {},{} {}x{}", q.left, q.top, q.right - q.left, q.bottom - q.top);
        }
    }
}
/// The process' cycles so far, and those of a core. (Windows' own times are counted in ticks: work shorter than one is missed.)
fn cycles() -> [u64; 2] {
    let mut n = 0;
    unsafe { windows_sys::Win32::System::WindowsProgramming::QueryProcessCycleTime(GetCurrentProcess(), &mut n) };
    [n, unsafe { std::arch::x86_64::_rdtsc() }]
}

impl Watch for Rehearsal {
    fn before(&mut self, a: &mut App, dt: f32) {
        self.goes_on(a, dt);
    }
    fn pointer(&self) -> Option<P> {
        self.mouse
    }
    fn down(&self) -> bool {
        self.button
    }
}
fn bud(a: &mut App) -> &mut Buddy {
    a.buddy.as_mut().expect("it is out")
}

impl Rehearsal {
    /// The other program, as if its window were the app's.
    pub fn others(&self) -> u32 {
        self.others.dwProcessId
    }
    /// The desktop is made, this thread goes there, and the other program's windows come: all before anything of ours has one.
    pub fn begin(script: &str, out: &str, with: &str) -> Self {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let d = CreateDesktopW(wide(DESKTOP).as_ptr(), null(), null(), 0, GENERIC_ALL, null());
            assert!(!d.is_null() && SetThreadDesktop(d) != 0 && unseen(), "no desktop of its own");
            let exe = std::env::current_exe().expect("a path");
            let mut line = wide(&format!("\"{}\" --windows \"{with}\"", exe.display()));
            let mut on = wide(&format!("WinSta0\\{DESKTOP}"));
            let how = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, lpDesktop: on.as_mut_ptr(), ..zeroed() };
            let mut others = zeroed::<PROCESS_INFORMATION>();
            // (None: those of a rehearsal before this one, that ended in the middle, are there still.)
            assert!(with.is_empty() || CreateProcessW(null(), line.as_mut_ptr(), null(), null(), 0, CREATE_NO_WINDOW, null(), null(), &how, &mut others) != 0);
            // Its windows are there before the avatar is.
            let last = with.rsplit(';').next().and_then(|q| q.split(',').next()).and_then(|x| x.trim().parse().ok()).unwrap_or(1.0);
            for _ in 0..200 {
                if !test_window(last).is_null() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Self { mouse: None, down: false, aim: None, cues: read(script), t: 0.0, out: out.into(), glides: vec![], strip: None, since: None, others, icons: None, button: false, size: 1 }
        }
    }

    fn goes_on(&mut self, a: &mut App, dt: f32) {
        self.t += dt;
        if let Some((from, to, t, secs)) = &mut self.aim {
            *t += dt;
            let k = (*t / *secs).min(1.0);
            self.mouse = Some(*from + (*to - *from) * k);
        }
        if let (true, Some(q), Some(me)) = (self.down, self.mouse, a.touched()) {
            let mut q = POINT { x: q.x as i32, y: q.y as i32 };
            unsafe {
                ScreenToClient(me, &mut q);
                PostMessageW(me, WM_MOUSEMOVE, 1, ((q.y as u16 as isize) << 16) | q.x as u16 as isize);
            }
        }
        for g in &mut self.glides {
            g.t += dt;
            let q = g.from + (g.to - g.from) * (g.t / g.secs).min(1.0);
            unsafe { SetWindowPos(g.w, null_mut(), q.x as i32, q.y as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS) };
        }
        self.glides.retain(|g| g.t < g.secs);
        if let Some((name, every, n, next, got)) = &mut self.strip {
            if self.t >= *next {
                *next += *every;
                got.push(picture(a, self.mouse).2);
                if got.len() >= *n {
                    let [w, h] = CELL;
                    let rows = got.len().div_ceil(8);
                    let mut all = vec![255u8; w * 8 * h * rows * 4];
                    for (k, pic) in got.iter().enumerate() {
                        for y in 0..h {
                            let to = ((k / 8 * h + y) * w * 8 + k % 8 * w) * 4;
                            all[to..to + w * 4].copy_from_slice(&pic[y * w * 4..][..w * 4]);
                        }
                    }
                    write_png(std::path::Path::new(&format!("{}/{name}.png", self.out)), &all, (w * 8) as u32, (h * rows) as u32);
                    self.strip = None;
                }
            }
        }
        while self.cues.first().is_some_and(|c| c.at <= self.t) {
            let c = self.cues.remove(0);
            self.cue(a, &c.words);
        }
    }

    fn cue(&mut self, a: &mut App, w: &[String]) {
        let n = |k: usize| w.get(k).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
        let (t, doing, base) = (self.t, a.buddy.as_ref().map_or("in", |b| b.doing.name()), a.buddy.as_ref().map_or(p(0.0, 0.0), Buddy::base));
        let say = |what: &str| println!("{t:>6.2} {doing:<11} {:.0},{:.0}  {what}", base.x, base.y);
        let send = |m: u32, at: P, me: HWND| unsafe {
            let mut q = POINT { x: at.x as i32, y: at.y as i32 };
            // As Windows would: whoever is under it gets it.
            let under = WindowFromPoint(q);
            if under == me || m == WM_LBUTTONUP {
                ScreenToClient(me, &mut q);
                PostMessageW(me, m, 0, ((q.y as u16 as isize) << 16) | q.x as u16 as isize);
            }
            under == me
        };
        match w[0].as_str() {
            "say" => say(&w[1..].join(" ")),
            // From the place under it, hip heights right and up; "to" for a place of the desktop.
            "mouse" => {
                let to = bud(a).base() + p(n(1), -n(2)) * bud(a).size.hip;
                self.aim = Some((self.mouse.unwrap_or(to), to, 0.0, n(3).max(1e-3)));
            }
            "to" => self.aim = Some((self.mouse.unwrap_or(p(n(1), n(2))), p(n(1), n(2)), 0.0, n(3).max(1e-3))),
            "down" => {
                self.down = send(WM_LBUTTONDOWN, self.mouse.expect("a mouse"), a.touched().unwrap_or(a.window()));
                say(if self.down { "pressed: on the avatar" } else { "pressed: went through to what is under it" });
            }
            "up" => {
                self.down = false;
                send(WM_LBUTTONUP, self.mouse.expect("a mouse"), a.touched().unwrap_or(a.window()));
            }
            // Its menu is the app's: that it is asked for is said.
            "menu" => {
                send(WM_RBUTTONUP, self.mouse.expect("a mouse"), a.touched().unwrap_or(a.window()));
            }
            "state" => {
                let b = a.buddy.as_ref().expect("it is out");
                say(&format!("pushes {}, stays {}, hips {} px", b.pushes, b.stays, b.size.hip));
            }
            "move" => {
                let h = test_window(n(1));
                let mut q = unsafe { zeroed::<RECT>() };
                unsafe { GetWindowRect(h, &mut q) };
                let from = p(q.left as f32, q.top as f32);
                self.glides.push(Glide { w: h, from, to: from + p(n(2), n(3)), t: 0.0, secs: n(4).max(0.001) });
            }
            "where" => {
                let mut q = unsafe { zeroed::<RECT>() };
                unsafe { GetWindowRect(test_window(n(1)), &mut q) };
                say(&format!("window {}: {},{} {}x{}", n(1), q.left, q.top, q.right - q.left, q.bottom - q.top));
            }
            "close" => unsafe {
                PostMessageW(test_window(n(1)), WM_CLOSE, 0, 0);
            },
            "min" => unsafe {
                ShowWindowAsync(test_window(n(1)), SW_SHOWMINNOACTIVE);
            },
            "max" => unsafe {
                ShowWindowAsync(test_window(n(1)), SW_MAXIMIZE);
            },
            "normal" => unsafe {
                ShowWindowAsync(test_window(n(1)), SW_SHOWNOACTIVATE);
            },
            // A game runs, or no more; and how often Windows was asked about others so far.
            "beside" => {
                a.does(Ask::Game(n(1) > 0.0));
                say(if n(1) > 0.0 { "a game runs" } else { "no game runs" });
            }
            "calls" => say(&format!("Windows was asked about others {} times", desk::calls())),
            // A game over the whole first display, and gone again.
            "game" => {
                let h = test_window(n(1));
                let s = bud(a).world().screens[0].all;
                unsafe {
                    SetWindowLongW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
                    SetWindowPos(h, HWND_TOP, s.x0 as i32, s.y0 as i32, s.w() as i32, s.h() as i32, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS);
                }
                a.desk().front = Some(h);
            }
            // One fills the display and is in front, also before the avatar is out.
            "covers" => {
                let h = test_window(n(1));
                unsafe {
                    SetWindowLongW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE) as i32);
                    SetWindowPos(h, HWND_TOP, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS);
                }
                a.desk().front = Some(h);
                desk::dirty();
            }
            // Beside a game: Windows says that one fills the displays, or no more.
            "fills" => a.desk().said = Some(if n(1) > 0.0 { 2 } else { 5 }),
            "lock" | "unlock" => unsafe {
                SendMessageW(a.window(), WM_WTSSESSION_CHANGE, if w[0] == "lock" { 7 } else { 8 }, 0);
            },
            "seen" => {
                let shown = a.is_shown() && unsafe { IsWindowVisible(a.window()) } != 0;
                say(&format!("{}, {}", if shown { "shown" } else { "hidden" }, if a.is_made() { "on the graphics card" } else { "nothing on the graphics card" }));
            }
            // Switched on, or off again; and whether somebody may be in a call.
            "teases" => a.does(Ask::Set(Set { size: self.size, teases: n(1) > 0.0, ..Set::default() })),
            "lets" => a.desk().lets = Some(n(1) > 0.0),
            // The one that comes next, now: "pull", "nudge", "carry" or "swap".
            "prank" => {
                let b = bud(a);
                b.only = crate::film::PRANKS.iter().position(|k| Some(*k) == w.get(1).map(String::as_str));
                b.looks = true;
            }
            "button" => self.button = n(1) > 0.0,
            // The pointer goes to what it holds.
            "tohold" => self.mouse = bud(a).in_hand().or(self.mouse),
            "hands" => say(&format!("moves {:?}, out {}", bud(a).in_hand(), a.puts().any())),
            "icons" => self.icons.as_ref().expect("icons").tells(),
            "windows" => tells(),
            // The person puts icon k there.
            "puticon" => self.icons.as_ref().expect("icons").put(n(1) as usize, [n(2) as i32, n(3) as i32]),
            // As a crash: nothing is put back, nothing is said.
            "dies" => unsafe {
                TerminateProcess(GetCurrentProcess(), 7);
            },
            "pushes" => bud(a).pushes = n(1) > 0.0,
            "stays" => bud(a).stays = n(1) > 0.0,
            "size" => a.does(Ask::Set(Set { size: n(1) as usize, ..Set::default() })),
            "back" => a.does(Ask::PutBack),
            "pounce" => bud(a).pounce(Some(orbiters_buddy::moves::Held::Both), false),
            "home" => a.does(Ask::Home),
            "rest" => a.does(Ask::Rest(n(1) > 0.0)),
            "out" => a.does(Ask::Out { from: (w.len() > 1).then(|| door(&[n(1), n(2), n(3)])), waited: Some(0.0) }),
            "taken" => a.does(Ask::Taken),
            "called" => a.does(Ask::Called),
            "another" => a.does(Ask::Another),
            "shot" => {
                let (w1, h1, px) = whole(a, self.mouse);
                write_png(std::path::Path::new(&format!("{}/{}.png", self.out, w[1])), &px, w1, h1);
            }
            // name, every, how many
            "strip" => self.strip = Some((w[1].clone(), n(2), n(3) as usize, self.t, vec![])),
            "count" => {
                let now = Since { cpu: cycles(), at: std::time::Instant::now(), frames: a.frames, read: a.desk().read, heard: desk::heard() };
                if let Some(b) = self.since.take().filter(|_| w.len() > 1) {
                    let secs = now.at.duration_since(b.at).as_secs_f64();
                    let mut m = unsafe { zeroed::<PROCESS_MEMORY_COUNTERS_EX>() };
                    unsafe { GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut m).cast(), size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32) };
                    say(&format!(
                        "{}: {:.1} s, {:.2} % of a core, {:.1} pictures a second, desktop read {}, notices {}, memory {} MB (own {} MB)",
                        w[1], secs, (now.cpu[0] - b.cpu[0]) as f64 / (now.cpu[1] - b.cpu[1]) as f64 * 100.0, f64::from(now.frames - b.frames) / secs, now.read - b.read, now.heard - b.heard, m.WorkingSetSize >> 20, m.PrivateUsage >> 20
                    ));
                }
                self.since = Some(now);
            }
            "end" => a.end(),
            _ => {
                let edge = a.edge();
                let b = bud(a);
                match plan(w, b, b.world(), edge, &|k| test_window(k) as u64) {
                    Some(p) => b.at_once(p),
                    None => say(&format!("no way: {}", w.join(" "))),
                }
            }
        }
    }
}

/// A window's own picture as the compositor has it, blue green red alpha.
fn print(w: HWND, how: u32) -> Option<([i32; 2], [usize; 2], Vec<u8>)> {
    unsafe {
        let mut q = zeroed::<RECT>();
        if w.is_null() || IsWindowVisible(w) == 0 || GetWindowRect(w, &mut q) == 0 {
            return None;
        }
        let (wide, high) = (q.right - q.left, q.bottom - q.top);
        let dc = GetWindowDC(w);
        let to = CreateCompatibleDC(dc);
        let mut head = zeroed::<BITMAPINFO>();
        head.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: wide, biHeight: -high, biPlanes: 1, biBitCount: 32, ..zeroed() };
        let mut bits = null_mut();
        let map = CreateDIBSection(dc, &head, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let old = SelectObject(to, map);
        // 2: with what the graphics card drew. (0: painted now, straight into this. On a desktop that is not shown nothing is painted.)
        let ok = if how == 0 { SendMessageW(w, WM_PRINT, to as usize, (PRF_CLIENT | PRF_ERASEBKGND) as isize) >= 0 } else { PrintWindow(w, to, how) != 0 };
        GdiFlush();
        let px = std::slice::from_raw_parts(bits.cast::<u8>(), (wide * high * 4) as usize).to_vec();
        SelectObject(to, old);
        DeleteObject(map);
        DeleteDC(to);
        ReleaseDC(w, dc);
        ok.then_some(([q.left, q.top], [wide as usize, high as usize], px))
    }
}

const CELL: [usize; 2] = [300, 330];
/// The part of the desktop round the avatar.
fn picture(a: &mut App, mouse: Option<P>) -> (u32, u32, Vec<u8>) {
    let b = bud(a).base();
    part(a, mouse, [(b.x - CELL[0] as f32 * 0.5) as i32, (b.y - CELL[1] as f32 * 0.74) as i32], CELL)
}
fn whole(a: &mut App, mouse: Option<P>) -> (u32, u32, Vec<u8>) {
    let s = bud(a).world().screens[0].all;
    part(a, mouse, [s.x0 as i32, s.y0 as i32], [s.w() as usize, s.h() as usize])
}
/// The windows are drawn where Windows says they are, the overlay is what it has in it.
fn part(a: &mut App, mouse: Option<P>, from: [i32; 2], [w, h]: [usize; 2]) -> (u32, u32, Vec<u8>) {
    let mut px = [74, 104, 128, 255].repeat(w * h);
    // The icons as Windows draws them.
    if let Some(([ix, iy], [iw, ih], pic)) = crate::icons::list().and_then(|w| print(w, 0)) {
        for y in 0..h as i32 {
            for x in 0..w as i32 {
                let (sx, sy) = (x + from[0] - ix, y + from[1] - iy);
                if sx >= 0 && sy >= 0 && sx < iw as i32 && sy < ih as i32 {
                    let q = &pic[(sy as usize * iw + sx as usize) * 4..][..3];
                    px[(y as usize * w + x as usize) * 4..][..3].copy_from_slice(&[q[2], q[1], q[0]]);
                }
            }
        }
    }
    let mut fill = |b: R, c: [u8; 3]| {
        let b = b.moved(-from[0] as f32, -from[1] as f32);
        for y in b.y0.max(0.0) as usize..(b.y1.max(0.0) as usize).min(h) {
            for x in b.x0.max(0.0) as usize..(b.x1.max(0.0) as usize).min(w) {
                px[(y * w + x) * 4..][..3].copy_from_slice(&c);
            }
        }
    };
    let world = bud(a).world().clone();
    // (Beside a game it knows of none: they are there all the same.)
    let mut panes: Vec<R> = world.panes.iter().rev().map(|q| q.r).collect();
    if a.touched().is_some() {
        panes = (1..9).map(|id| test_window(id as f32)).filter(|w| !w.is_null() && unsafe { IsWindowVisible(*w) } != 0).map(|w| {
            let mut q = unsafe { zeroed::<RECT>() };
            unsafe { GetWindowRect(w, &mut q) };
            r(q.left as f32 + 7.0, q.top as f32, q.right as f32 - 7.0, q.bottom as f32 - 7.0)
        }).collect();
    }
    for q in panes {
        fill(r(q.x0 - 1.0, q.y0 - 1.0, q.x1 + 1.0, q.y1 + 1.0), [60, 62, 68]);
        fill(q, [236, 238, 242]);
        fill(r(q.x0, q.y0, q.x1, q.y0 + 32.0), [250, 250, 252]);
    }
    for b in &world.bars {
        fill(b.r, [32, 34, 40]);
    }
    // What the compositor has is over black: how clear it is comes from the same picture taken once more.
    if let Some((at, [ow, oh], pic)) = print(a.window(), 2) {
        // (On its way out of a window that one is larger than its picture.)
        let [cw, ch] = orbiters_buddy::draw::extent(bud(a).drawn()).map(|n| n as usize);
        let clear = a.taken();
        for y in 0..oh as i32 {
            for x in 0..ow as i32 {
                let (tx, ty) = (at[0] + x - from[0], at[1] + y - from[1]);
                if tx < 0 || ty < 0 || tx >= w as i32 || ty >= h as i32 {
                    continue;
                }
                let q = &pic[(y as usize * ow + x as usize) * 4..][..4];
                let o = &mut px[(ty as usize * w + tx as usize) * 4..][..4];
                let there = (y as usize) < ch && (x as usize) < cw;
                let solid = clear.as_ref().map_or(255, |c| if there { c[(y as usize * cw + x as usize) * 4 + 3] } else { 0 });
                for k in 0..3 {
                    o[k] = (u32::from(q[2 - k]) + u32::from(o[k]) * (255 - u32::from(solid)) / 255).min(255) as u8;
                }
            }
        }
    }
    if let Some(m) = mouse {
        for (dx, dy) in (0..12).flat_map(|y| (0..=y * 2 / 3).map(move |x| (x, y))) {
            let (x, y) = (m.x as i32 + dx - from[0], m.y as i32 + dy - from[1]);
            if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                px[(y as usize * w + x as usize) * 4..][..3].copy_from_slice(&[200, 30, 30]);
            }
        }
    }
    (w as u32, h as u32, px)
}

/// Its place in a window that is not there: x, y, and how tall it is in it.
pub fn door(n: &[f32]) -> Door {
    Door { at: p(n[0], n[1]), tall: n.get(2).copied().filter(|t| *t > 0.0).unwrap_or(600.0), process: 0 }
}
