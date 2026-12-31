//! The windows the cards are shown in, on Windows.
//!
//! **A card is two windows that move as one**: under it the blur of what is behind (`blur`; it has no pixels of its own and no mouse), and over it
//! the words, drawn by the CPU as Orbiters' small windows are, with their own opacity. A card that slides is moved, both in one go, and not drawn
//! again: neither lags behind the other.
//!
//! **It never takes the focus**: shown without being made active, a press answered with "do not activate", no place on the taskbar.
//!
//! **A thread per showing**: one thread waits for news for as long as the app runs; the windows, the compositor and the painter are a second
//! one's, which ends with the last card and leaves nothing behind.

use super::blur::{Behind, Desk};
use super::{Card, Deck, Dress, Part, CANVAS, MARGIN, PAD};
use crate::backend::Ctl;
use crate::controller::vrchat_data::Scope;
use crate::desktop_notify::{self, Does};
use crate::state::Snapshot;
use egui::{pos2, Color32, ColorImage, Pos2, RawInput, Rect, ViewportId, ViewportInfo};
use orbiters_ui::software::Software;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetDeviceCaps, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, LOGPIXELSX, MONITORINFO, MONITOR_DEFAULTTONULL, MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows::Win32::UI::WindowsAndMessaging::{
    BeginDeferWindowPos, CreateWindowExW, DefWindowProcW, DeferWindowPos, DestroyWindow, DispatchMessageW, EndDeferWindowPos, LoadCursorW, MsgWaitForMultipleObjectsEx, PeekMessageW,
    PostThreadMessageW, RegisterClassW, SetCursor, SetLayeredWindowAttributes, ShowWindow, UpdateLayeredWindow, IDC_HAND, LWA_ALPHA, MA_NOACTIVATE, MSG, MWMO_INPUTAVAILABLE, PM_REMOVE,
    QS_ALLINPUT, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOSIZE, SWP_NOZORDER, SW_SHOWNOACTIVATE, ULW_ALPHA, WINDOW_EX_STYLE, WM_APP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_MOUSELEAVE: u32 = 0x02A3;
/// The words' window, and the blur's under it: no taskbar, never active; the mouse goes through the blur's.
pub(super) const WORDS_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_LAYERED.0 | WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0);
pub(super) const BLUR_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WORDS_STYLE.0 | WS_EX_NOREDIRECTIONBITMAP.0 | WS_EX_TRANSPARENT.0);
/// How often what the cards say is looked at again while they are up, and whether a program came to fill the screen.
const LOOK_AGAIN: Duration = Duration::from_millis(300);

/// What the cards ask of the app around them.
pub struct Door {
    /// Opens a page of the window.
    pub open: Arc<dyn Fn(String) + Send + Sync>,
    /// A press on a handle, and the page its news is on.
    pub press: Arc<dyn Fn(Does, String) + Send + Sync>,
    /// The state as it is; none once the app goes.
    pub look: Arc<dyn Fn() -> Option<Arc<Snapshot>> + Send + Sync>,
    /// How people's pictures are asked for.
    pub pictures: Arc<dyn Fn() -> Option<Ctl> + Send + Sync>,
}

/// Shows what [`desktop_notify::push`] tells from now on.
pub fn start(door: Door) {
    if cfg!(test) {
        return;
    }
    let door = Arc::new(door);
    let waits = move || loop {
        desktop_notify::wait_for_news();
        let door = door.clone();
        let up = std::thread::Builder::new().name("notify-cards".into()).spawn(move || show(&door)); // i18n: not shown (a thread's name)
        let over = match up {
            Ok(up) => up.join().is_ok(),
            Err(_) => false,
        };
        desktop_notify::showing_on(0);
        if !over {
            // (What could not be shown does not come round again at once.)
            log_warn!("the desktop's cards stopped");
            let _ = desktop_notify::take_news();
            std::thread::sleep(Duration::from_secs(1));
        }
    };
    if let Err(e) = std::thread::Builder::new().name("desktop-notify".into()).spawn(waits) { // i18n: not shown (a thread's name)
        log_warn!("desktop notify host: {e}", e = e); // i18n: not shown (log)
    }
}

// --- What the mouse does ---

enum Mouse {
    Over(i32, i32),
    Away,
    Down(i32, i32),
    Up(i32, i32),
}

thread_local! {
    static MOUSE: RefCell<Vec<(isize, Mouse)>> = const { RefCell::new(Vec::new()) };
}

fn at(l: LPARAM) -> (i32, i32) {
    (i32::from(l.0 as i16), i32::from((l.0 >> 16) as i16))
}

pub(super) unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let tell = |what: Mouse| MOUSE.with(|m| m.borrow_mut().push((hwnd.0 as isize, what)));
    let (x, y) = at(lparam);
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            let mut leaves = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            // SAFETY: the window the message is for.
            let _ = unsafe { TrackMouseEvent(&mut leaves) };
            tell(Mouse::Over(x, y));
        }
        WM_MOUSELEAVE => tell(Mouse::Away),
        WM_LBUTTONDOWN => tell(Mouse::Down(x, y)),
        WM_LBUTTONUP => tell(Mouse::Up(x, y)),
        // (Its window only takes the mouse where there is something to press.)
        WM_SETCURSOR => {
            // SAFETY: one of Windows' own pointers.
            if let Ok(hand) = unsafe { LoadCursorW(None, IDC_HAND) } {
                unsafe { SetCursor(Some(hand)) };
            }
            return LRESULT(1);
        }
        // SAFETY: the message as it came.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn pump() {
    let mut m = MSG::default();
    // SAFETY: this thread's own messages, the compositor's among them.
    unsafe {
        while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
            DispatchMessageW(&m);
        }
    }
}

// --- Where, and in what ---

/// Where the cards stand: above the taskbar of the main screen.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Place {
    pub(super) right: i32,
    pub(super) bottom: i32,
    /// Pixels to a point.
    scale: f32,
    /// Something is right of there that a card may not slide over: another screen, the taskbar.
    short: bool,
}

pub(super) fn place() -> Place {
    // SAFETY: queries, with places of ours to answer in.
    unsafe {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let main = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let (work, screen) = if GetMonitorInfoW(main, &mut info).as_bool() { (info.rcWork, info.rcMonitor) } else { (RECT { left: 0, top: 0, right: 1920, bottom: 1040 }, RECT { left: 0, top: 0, right: 1920, bottom: 1080 }) };
        let dc = GetDC(None);
        let dpi = GetDeviceCaps(Some(dc), LOGPIXELSX);
        ReleaseDC(None, dc);
        let scale = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 3.0) } else { 1.0 };
        let beside = MonitorFromPoint(POINT { x: screen.right + 8, y: work.bottom - 60 }, MONITOR_DEFAULTTONULL);
        Place { right: work.right, bottom: work.bottom, scale, short: !beside.is_invalid() || work.right < screen.right }
    }
}

/// Whether Windows shows what is behind a card now, and may: not where the person or the computer asks for less (transparency effects off, high
/// contrast, a battery being saved), not over a remote connection, not before Windows 11.
fn blurs(s: &Snapshot) -> bool {
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SystemParametersInfoW, SM_REMOTESESSION, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    if s.settings.orbit.rendering.is_optimized() || crate::power::now().1 {
        return false;
    }
    if orbiters_core::diagnostics::send::windows_version().is_none_or(|(_, _, build)| build < 22000) {
        return false;
    }
    let effects = windows::UI::ViewManagement::UISettings::new().and_then(|s| s.AdvancedEffectsEnabled()).unwrap_or(false);
    let mut contrast = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
    // SAFETY: a query, its size said, and a number.
    let (asked, remote) = unsafe {
        (SystemParametersInfoW(SPI_GETHIGHCONTRAST, contrast.cbSize, Some((&raw mut contrast).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)).is_ok(), GetSystemMetrics(SM_REMOTESESSION) != 0)
    };
    effects && !remote && !(asked && contrast.dwFlags.contains(HCF_HIGHCONTRASTON))
}

fn dress(s: &Snapshot, blurs: bool) -> Dress {
    let still = s.settings.reduce_motion || crate::appearance::system_reduces_motion();
    Dress::of(&s.settings.appearance, blurs, still)
}

// --- One card's windows ---

/// A window of this thread.
pub(super) struct Window(pub(super) HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: ours, and gone only here.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

impl Window {
    pub(super) fn new(style: WINDOW_EX_STYLE, px: [i32; 2], over: Option<HWND>) -> windows::core::Result<Self> {
        static CLASS: std::sync::Once = std::sync::Once::new();
        // SAFETY: a class of this program's for as long as it runs, and a window of this thread of it.
        unsafe {
            let module = GetModuleHandleW(None).unwrap_or_default();
            CLASS.call_once(|| {
                RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: module.into(), lpszClassName: w!("OrbitersDesktopNotify"), ..Default::default() }); // i18n: not shown (Win32 class)
            });
            CreateWindowExW(style, w!("OrbitersDesktopNotify"), w!("Orbiters notification"), WS_POPUP, 0, 0, px[0], px[1], over, None, Some(module.into()), None).map(Self) // i18n: not shown
        }
    }
}

/// The words' picture, as Windows takes it.
pub(super) struct Picture {
    pub(super) dc: HDC,
    bitmap: HBITMAP,
    pub(super) bits: *mut u8,
    px: [i32; 2],
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: both ours, and gone only here.
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

impl Picture {
    pub(super) fn new(px: [i32; 2]) -> windows::core::Result<Self> {
        let header = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: px[0], biHeight: -px[1], biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: a picture in memory, `px` pixels of four bytes, let go of above.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            match CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: header, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bitmap) => {
                    SelectObject(dc, bitmap.into());
                    Ok(Self { dc, bitmap, bits: bits.cast(), px })
                }
                Err(e) => {
                    let _ = DeleteDC(dc);
                    Err(e)
                }
            }
        }
    }

    /// `rgba`'s part `[x0, y0, x1, y1]`, taken over.
    pub(super) fn take(&mut self, rgba: &[u8], [x0, y0, x1, y1]: [u32; 4]) {
        let (w, h) = (self.px[0] as usize, self.px[1] as usize);
        if rgba.len() < w * h * 4 || x1 as usize > w || y1 as usize > h {
            return;
        }
        // SAFETY: the picture's own bytes, `w` by `h` pixels of four.
        let out = unsafe { std::slice::from_raw_parts_mut(self.bits, w * h * 4) };
        for y in y0 as usize..y1 as usize {
            let row = (y * w + x0 as usize) * 4..(y * w + x1 as usize) * 4;
            for (o, i) in out[row.clone()].chunks_exact_mut(4).zip(rgba[row].chunks_exact(4)) {
                o.copy_from_slice(&[i[2], i[1], i[0], i[3]]);
            }
        }
    }
}

/// A card's two windows and what draws in them. (In the order they go: the words' is the blur's, which goes last.)
struct Shown {
    card: u64,
    words: Window,
    behind: Option<(Behind, Window)>,
    picture: Picture,
    ctx: egui::Context,
    painter: Software,
    at: Option<POINT>,
    share: f32,
    drawn: bool,
}

impl Shown {
    fn new(card: u64, desk: Option<&Desk>, d: &Dress, scale: f32) -> windows::core::Result<Self> {
        let px = [(CANVAS.x * scale).ceil() as i32, (CANVAS.y * scale).ceil() as i32];
        let behind = match desk.zip(d.tone.as_ref()) {
            Some((desk, tone)) => {
                let under = Window::new(BLUR_STYLE, px, None)?;
                // SAFETY: the window just made.
                unsafe { SetLayeredWindowAttributes(under.0, COLORREF(0), 255, LWA_ALPHA) }?;
                Some((Behind::new(desk, under.0, tone, scale)?, under))
            }
            None => None,
        };
        // (Owned by the blur's: always right above it.)
        let words = Window::new(WORDS_STYLE, px, behind.as_ref().map(|(_, under)| under.0))?;
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        Ok(Self { card, words, behind, picture: Picture::new(px)?, ctx, painter: Software::new(px[0] as u32, px[1] as u32), at: None, share: -1.0, drawn: false })
    }

    /// The card as it is now, drawn. Whether anything of its picture changed.
    fn draw(&mut self, card: &mut Card, d: &Dress, scale: f32, time: f64) -> bool {
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, CANVAS)), time: Some(time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() });
        orbiters_ui::follow(&self.ctx);
        let mut full = self.ctx.run_ui(input, |ui| card.paint(ui.painter(), d));
        self.painter.set_textures(&mut full.textures_delta);
        let mut drawn = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        d.in_theme(&mut drawn);
        self.painter.paint(&drawn, full.pixels_per_point, Color32::TRANSPARENT);
        self.painter.free_textures(&mut full.textures_delta);
        let Some(damage) = self.painter.damage() else { return false };
        self.picture.take(self.painter.pixels(), damage);
        true
    }

    /// Its picture to Windows, `share` of it.
    fn present(&mut self, share: f32) {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (share * 255.0).round().clamp(0.0, 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
        let size = SIZE { cx: self.picture.px[0], cy: self.picture.px[1] };
        // SAFETY: a window and a picture of ours.
        let done = unsafe { UpdateLayeredWindow(self.words.0, None, None, Some(&size), Some(self.picture.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA) };
        if let Err(e) = done {
            log_warn!("a card could not be drawn: {e}", e = e);
        }
        if let Some((behind, _)) = &self.behind {
            let _ = behind.opacity(share);
        }
        self.share = share;
    }

    /// In sight, without taking the focus from whoever has it.
    fn appear(&mut self) {
        if std::mem::replace(&mut self.drawn, true) {
            return;
        }
        // SAFETY: windows of ours.
        unsafe {
            if let Some((_, under)) = &self.behind {
                let _ = ShowWindow(under.0, SW_SHOWNOACTIVATE);
            }
            let _ = ShowWindow(self.words.0, SW_SHOWNOACTIVATE);
        }
    }
}

/// All of `moved` to their places in one go.
fn put(moved: &[(HWND, POINT)]) {
    let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_NOACTIVATE;
    // SAFETY: windows of this thread.
    unsafe {
        let Ok(mut all) = BeginDeferWindowPos(moved.len() as i32) else { return };
        for (hwnd, at) in moved {
            match DeferWindowPos(all, *hwnd, None, at.x, at.y, 0, 0, flags) {
                Ok(next) => all = next,
                Err(_) => return,
            }
        }
        let _ = EndDeferWindowPos(all);
    }
}

// --- One showing, from the first card to the last ---

/// Asks for the picture at `url` of `user` as the pages do: kept on this computer, else asked of VRChat; `to` is told, and thread `wake` woken.
fn fetch(url: String, user: Option<String>, s: &Snapshot, backend: Option<Ctl>, to: Sender<(String, ColorImage)>, wake: u32) {
    let scope = Scope::of(s);
    orbiters_core::threads::start("card-picture", move || {
        let tell = move |url: &str, image: ColorImage| {
            if to.send((url.to_string(), image)).is_ok() {
                nudge(wake);
            }
        };
        let (before, after, address) = (tell.clone(), tell.clone(), url.clone());
        let via = backend.map(|b| crate::worlds::profile_fetch(&b, &scope));
        let reply = Box::new(move |image: Option<ColorImage>| {
            if let Some(image) = image {
                after(&address, image);
            }
        });
        let kept = crate::worlds::profile_pictures::Profiles::for_scope(&scope).load(&url, user.as_deref(), via, |image| before(&url, image), reply);
        if let Some(image) = kept {
            tell(&url, image);
        }
    });
}

fn nudge(thread: u32) {
    // SAFETY: a message to a thread of ours, which is refused when it has ended.
    let _ = unsafe { PostThreadMessageW(thread, WM_APP, WPARAM(0), LPARAM(0)) };
}

/// What the person does with the mouse.
#[derive(Default)]
struct Hand {
    over: Option<(isize, Pos2)>,
    held: Option<(u64, Part)>,
}

impl Hand {
    /// The presses made since the last look, on `shown` at `scale`.
    fn follow(&mut self, deck: &Deck, shown: &[Shown], scale: f32) -> Vec<(u64, Part)> {
        let part = |hwnd: isize, p: Pos2| {
            let card = shown.iter().find(|w| w.words.0 .0 as isize == hwnd)?.card;
            let part = deck.cards.iter().find(|c| c.notice.id == card && !c.is_leaving())?.plan.part_at(p)?;
            Some((card, part))
        };
        let mut done = vec![];
        for (hwnd, what) in MOUSE.with(|m| std::mem::take(&mut *m.borrow_mut())) {
            let p = |x: i32, y: i32| pos2(x as f32, y as f32) / scale;
            match what {
                Mouse::Over(x, y) => self.over = Some((hwnd, p(x, y))),
                Mouse::Away => self.over = self.over.filter(|(on, _)| *on != hwnd),
                Mouse::Down(x, y) => self.held = part(hwnd, p(x, y)),
                Mouse::Up(x, y) => {
                    let held = self.held.take();
                    done.extend(part(hwnd, p(x, y)).filter(|now| Some(*now) == held));
                }
            }
        }
        done
    }

    fn on(&self, deck: &Deck, shown: &[Shown]) -> Option<(usize, Part)> {
        let (hwnd, p) = self.over?;
        let card = shown.iter().find(|w| w.words.0 .0 as isize == hwnd)?.card;
        let i = deck.cards.iter().position(|c| c.notice.id == card)?;
        Some((i, deck.cards[i].plan.part_at(p)?))
    }
}

/// Shows what comes until nothing is left to show.
pub(super) fn show(door: &Door) {
    pump();
    // SAFETY: a query.
    let thread = unsafe { GetCurrentThreadId() };
    desktop_notify::showing_on(thread);
    let Some(mut snap) = (door.look)() else {
        let _ = desktop_notify::take_news();
        return;
    };
    let mut desk = blurs(&snap)
        .then(|| Desk::new().inspect_err(|e| log_warn!("Windows does not blur what is behind the cards: {e}", e = e)).ok())
        .flatten();
    let mut d = dress(&snap, desk.is_some());
    // (The figure on the desktop and its menu are drawn in this process too: their font is left as it was.)
    let (font, font_before) = (crate::appearance::window_face(&snap.settings.appearance).into_owned(), orbiters_ui::faces::asked());
    orbiters_ui::faces::choose(&font, move || nudge(thread));
    let (mut deck, mut shown, mut hand) = (Deck::default(), Vec::<Shown>::new(), Hand::default());
    let (tell, told): (Sender<(String, ColorImage)>, Receiver<_>) = channel();
    let (mut asked, mut pictures) = (HashSet::<String>::new(), HashMap::<String, ColorImage>::new());
    let (began, mut last, mut looked) = (Instant::now(), Instant::now(), Instant::now());
    let (mut stands, mut face) = (place(), orbiters_ui::faces::generation());
    let now = orbiters_core::launcher_seen::now;
    loop {
        pump();
        let dt = last.elapsed().min(Duration::from_millis(500)).as_secs_f32();
        last = Instant::now();
        let mut moves = deck.step(dt, d.still);

        // What came, and what is known by now.
        let news = desktop_notify::take_news();
        if !news.is_empty() || looked.elapsed() >= LOOK_AGAIN {
            looked = Instant::now();
            match (door.look)() {
                Some(s) => snap = s,
                None => break,
            }
            deck.follow(&snap, now());
            let (is, wears) = (place(), dress(&snap, desk.is_some() && blurs(&snap)));
            if is.scale != stands.scale || wears != d {
                // (Its pictures were in the painters that go with their windows.)
                shown.clear();
                deck.undress();
            }
            (stands, d) = (is, wears);
            if crate::controller::notify_sounds::covered() {
                deck.cards.iter_mut().for_each(Card::leave);
            }
            moves = true;
        }
        for notice in news {
            deck.push(notice, &snap, now());
        }
        if deck.is_empty() {
            break;
        }
        if std::mem::replace(&mut face, orbiters_ui::faces::generation()) != orbiters_ui::faces::generation() {
            deck.cards.iter_mut().for_each(|c| c.stale = true);
        }

        // Presses.
        for (id, part) in hand.follow(&deck, &shown, stands.scale) {
            let Some(card) = deck.cards.iter_mut().find(|c| c.notice.id == id) else { continue };
            act(door, card, part);
        }
        let over = hand.on(&deck, &shown);
        moves |= deck.point(over);

        // Their windows.
        shown.retain(|w| deck.cards.iter().any(|c| c.notice.id == w.card));
        for i in 0..deck.cards.len() {
            let card = &mut deck.cards[i];
            if shown.iter().any(|w| w.card == card.notice.id) {
                continue;
            }
            match Shown::new(card.notice.id, desk.as_ref(), &d, stands.scale) {
                Ok(new) => shown.push(new),
                Err(e) if desk.is_some() => {
                    // Without a blur then, all of them.
                    log_warn!("Windows does not blur what is behind a card: {e}", e = e);
                    shown.clear();
                    deck.undress();
                    if let Some(desk) = desk.take() {
                        desk.close();
                    }
                    d = dress(&snap, false);
                    moves = true;
                    break;
                }
                Err(e) => {
                    log_warn!("desktop notify popup: {e}", e = e); // i18n: not shown (log)
                    card.leave();
                }
            }
        }

        // Pictures of people.
        while let Ok((url, image)) = told.try_recv() {
            for card in &mut deck.cards {
                if let Some(w) = shown.iter().find(|w| w.card == card.notice.id) {
                    card.give(&w.ctx, &url, image.clone());
                }
            }
            pictures.insert(url, image);
            moves = true;
        }
        for card in &mut deck.cards {
            let Some(w) = shown.iter().find(|w| w.card == card.notice.id) else { continue };
            for (url, user) in card.wants() {
                if let Some(image) = pictures.get(&url) {
                    card.give(&w.ctx, &url, image.clone());
                } else if asked.insert(url.clone()) {
                    fetch(url, user, &snap, (door.pictures)(), tell.clone(), thread);
                }
            }
        }

        // Drawn where they changed, then all moved at once.
        let mut redrawn = vec![false; deck.cards.len()];
        for (card, new) in deck.cards.iter_mut().zip(&mut redrawn) {
            let Some(w) = shown.iter_mut().find(|w| w.card == card.notice.id) else { continue };
            if card.stale {
                *new = w.draw(card, &d, stands.scale, began.elapsed().as_secs_f64());
                if let Some((behind, _)) = &mut w.behind {
                    let line = d.outline(card.plan.plate, card.plan.corners).into_iter().map(|p| p * stands.scale).collect();
                    if let Err(e) = behind.cut(line) {
                        log_warn!("a card's blur has no shape: {e}", e = e);
                    }
                }
            }
        }
        let feet = deck.feet(d.still);
        let mut moved = vec![];
        for (i, card) in deck.cards.iter().enumerate() {
            let Some(w) = shown.iter_mut().find(|w| w.card == card.notice.id) else { continue };
            let k = stands.scale;
            let place = POINT {
                x: stands.right - w.picture.px[0] + ((PAD - MARGIN + card.aside(d.still, stands.short)) * k).round() as i32,
                y: stands.bottom - w.picture.px[1] + ((PAD - MARGIN - feet[i]) * k).round() as i32,
            };
            #[cfg(test)]
            super::over_windows::stands(card.notice.id, card.plan.plate, card.plan.handle, [place.x, place.y], k);
            if w.at != Some(place) {
                w.at = Some(place);
                moved.push((w.words.0, place));
                moved.extend(w.behind.as_ref().map(|(_, under)| (under.0, place)));
            }
            let share = card.opacity(d.still, stands.short);
            if redrawn[i] || (share - w.share).abs() > 0.002 {
                w.present(share);
            }
        }
        if !moved.is_empty() {
            put(&moved);
        }
        shown.iter_mut().for_each(Shown::appear);

        if moves || deck.cards.iter().any(|c| c.stale) {
            // (The blur's changes go out with this thread's messages.)
            pump();
            // SAFETY: waits for the screen's next picture.
            if unsafe { DwmFlush() }.is_err() {
                std::thread::sleep(Duration::from_millis(8));
            }
        } else {
            let rest = LOOK_AGAIN.min(Duration::from_secs_f32(deck.next().min(1.0))).as_millis() as u32 + 1;
            // SAFETY: waits for this thread's messages.
            unsafe { MsgWaitForMultipleObjectsEx(None, rest, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        }
    }
    desktop_notify::showing_on(0);
    drop(shown);
    if let Some(desk) = desk {
        desk.close();
    }
    // What was read of a font of the person's goes too.
    if orbiters_ui::faces::asked() == font {
        orbiters_ui::faces::choose(&font_before, || {});
    }
    MOUSE.with(|m| m.borrow_mut().clear());
}

/// A press on `part` of `card`, which leaves with it.
fn act(door: &Door, card: &mut Card, part: Part) {
    let route = card.notice.route.clone();
    let handle = card.says.handle.clone();
    card.leave();
    let does = match part {
        Part::Close => return,
        Part::Body => Does::Open(route.clone()),
        Part::Handle => match handle {
            Some(handle) => handle.does,
            None => return,
        },
    };
    let (open, press) = (door.open.clone(), door.press.clone());
    // (The window may take a moment to start: the cards move on meanwhile.)
    orbiters_core::threads::start("card-press", move || match does {
        Does::Open(page) => open(page),
        does => press(does, route),
    });
}
