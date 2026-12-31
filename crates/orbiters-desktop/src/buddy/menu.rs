//! The menu of the avatar on the desktop: a right click on it. In the app's look and language, painted without the graphics card in a
//! window that never takes the keyboard; a click beside it, or Escape, closes it. It has a thread of its own, and ends with it: the
//! avatar goes on meanwhile.
//!
//! While a game runs it looks at no key, and not where the pointer is: its own window tells it what happens over it, and it closes by
//! itself once the pointer has left it.

use crate::backend::Ctl;
use crate::pages::home::figure::BESIDE_A_GAME;
use egui::{pos2, vec2, Align2, CursorIcon, Id, PointerButton, Rect, Sense, Ui, Vec2};
use orbiters_buddy::windows::{Ask, Asker};
use orbiters_core::app_log::OrLog as _;
use orbiters_core::settings::HomeSettings;
use orbiters_i18n::{mark, tr};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::software::Software;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, widgets};
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, AC_SRC_ALPHA, AC_SRC_OVER,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos, LoadCursorW, PeekMessageW, RegisterClassW, SetCursor, ShowWindow, UpdateLayeredWindow,
    IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

const GO_HOME: &str = mark("Go home");
const STAY: &str = mark("Stay here");
const JUMP: &str = mark("Jump for the pointer");
const PUSH: &str = mark("Push windows");
const PUSH_SAYS: &str = mark("Moves your windows a little now and then. They go back when it goes home.");
const PUT_BACK: &str = mark("Put windows back");
const SIZE: &str = mark("Size");

const WIDE: f32 = 272.0;
const PAD: f32 = 8.0;
const ROW: f32 = 38.0;
const INSET: f32 = 12.0;
/// What can do nothing now.
const FAINT: f32 = 0.42;
/// Beside a game: how long it stays after the pointer left it, and where none ever came.
const LEFT_FOR: Duration = Duration::from_millis(1200);
const WAITS_FOR: Duration = Duration::from_secs(8);
/// (Windows' own number for it: its crate has it among the controls.)
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Round the panel, for its shadow.
const AROUND: f32 = 26.0;

/// What it shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    pub size: usize,
    pub stays: bool,
    pub jumps: bool,
    pub pushes: bool,
    /// Windows it moved are not where they were.
    pub moved: bool,
    /// A game runs: what would move windows or go after the pointer does nothing meanwhile.
    pub game: bool,
}

/// What was pressed in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pressed {
    Size(usize),
    Stay(bool),
    Jump(bool),
    Push(bool),
    PutBack,
    Home,
}

/// One line that does something: lit under the mouse.
fn line(ui: &Ui, rect: Rect, id: &str, glyph: &str, word: &str, says: &str) -> (bool, f32) {
    let resp = ui.interact(rect, Id::unique(id), Sense::click());
    let lit = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
    let p = ui.painter();
    p.rect_filled(rect, theme::radius(10.0), theme::alpha(theme::fg(), 0.07 * lit));
    let ink = theme::mix(theme::fg_2(), theme::fg(), 0.5 + 0.5 * lit);
    let y = rect.top() + ROW * 0.5;
    widgets::icon(p, pos2(rect.left() + INSET + 7.0, y), glyph, 16.0, ink);
    widgets::text_truncated(p, pos2(rect.left() + INSET + 26.0, y), Align2::LEFT_CENTER, &Txt::new(word, 13.5).weight(weight::MEDIUM).color(ink), rect.width() - INSET - 26.0 - 8.0);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, says));
    (widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)), y)
}

/// A line with a switch at its end; what it does in full under it. `can`: it can be pressed.
#[allow(clippy::too_many_arguments)]
fn switch(ui: &mut Ui, rect: Rect, id: &'static str, glyph: &str, word: &str, says: Option<&str>, on: bool, can: bool) -> bool {
    let ink = |c: egui::Color32| if can { c } else { theme::alpha(c, FAINT) };
    let row = Rect::from_min_size(rect.min, vec2(rect.width() - 56.0, ROW));
    let p = ui.painter().clone();
    let y = row.center().y;
    widgets::icon(&p, pos2(row.left() + INSET + 7.0, y), glyph, 16.0, ink(theme::fg_2()));
    widgets::text_truncated(&p, pos2(row.left() + INSET + 26.0, y), Align2::LEFT_CENTER, &Txt::new(word, 13.5).weight(weight::MEDIUM).color(ink(theme::fg())), row.width() - INSET - 26.0);
    if let Some(says) = says {
        p.galley(pos2(row.left() + INSET + 26.0, row.bottom() - 6.0), small(ui, says), theme::fg_3());
    }
    let mut now = on;
    let at = Rect::from_center_size(pos2(rect.right() - INSET - 24.0, y), vec2(48.0, 28.0));
    let mut at = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt(id));
    if !can {
        at.multiply_opacity(FAINT);
        at.disable();
        widgets::toggle(&mut at, id, &mut now);
        return false;
    }
    // (All of the line is its switch.)
    let line = ui.interact(rect, Id::unique(id), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    widgets::toggle(&mut at, id, &mut now) || line.clicked()
}

fn small(ui: &Ui, says: &str) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::single_section(says.into(), Txt::new(says, 11.5).color(theme::fg_3()).format());
    job.wrap = egui::text::TextWrapping { max_width: WIDE - 2.0 * PAD - 2.0 * INSET - 26.0, max_rows: 4, ..Default::default() };
    ui.painter().layout_job(job)
}

/// The menu, its corner at `at`. Its size, and what was pressed.
pub fn show(ui: &mut Ui, at: egui::Pos2, s: &Shows) -> (Vec2, Option<Pressed>) {
    // (Why the two above it do nothing beside a game.)
    let says = if s.game { tr(BESIDE_A_GAME) } else { tr(PUSH_SAYS) };
    let more = small(ui, says).size().y + 6.0;
    let puts = s.moved && !s.game;
    let tall = 2.0 * PAD + 5.0 * ROW + more + if puts { ROW } else { 0.0 } + 13.0;
    let whole = Rect::from_min_size(at, vec2(WIDE, tall));
    widgets::panel(ui.painter(), whole, 18.0);
    let inner = whole.shrink(PAD);
    let mut pressed = None;
    let mut y = inner.top();
    let mut next = |h: f32| {
        y += h;
        Rect::from_min_size(pos2(inner.left(), y - h), vec2(inner.width(), h))
    };
    // How large: four of it, side by side.
    let row = next(ROW);
    let p = ui.painter().clone();
    widgets::icon(&p, pos2(row.left() + INSET + 7.0, row.center().y), icons::ARROWS_OUT, 16.0, theme::fg_2());
    widgets::text_truncated(&p, pos2(row.left() + INSET + 26.0, row.center().y), Align2::LEFT_CENTER, &Txt::new(tr(SIZE), 13.5).weight(weight::MEDIUM).color(theme::fg()), 84.0);
    for (k, px) in [12.0, 14.5, 17.5, 21.0].into_iter().enumerate() {
        let r = Rect::from_center_size(pos2(row.right() - INSET - 15.0 - (3 - k) as f32 * 33.0, row.center().y), vec2(30.0, 30.0));
        let resp = ui.interact(r, Id::unique(("buddy-size", k)), Sense::click());
        let lit = anim::toggle(ui.ctx(), resp.id.with("hover"), resp.hovered(), Spring::SNAPPY).clamp(0.0, 1.0);
        let on = anim::toggle(ui.ctx(), resp.id.with("on"), s.size == k, Spring::SOFT).clamp(0.0, 1.0);
        p.rect_filled(r, theme::radius(9.0), theme::mix(theme::alpha(theme::fg(), 0.08 * lit), theme::accent(), on));
        widgets::icon(&p, r.center(), icons::PERSON, px, theme::mix(theme::mix(theme::fg_2(), theme::fg(), lit), theme::on_accent(), on));
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, s.size == k, format!("{} {}", tr(SIZE), k + 1)));
        if widgets::activated(&resp.on_hover_cursor(CursorIcon::PointingHand)) {
            pressed = Some(Pressed::Size(k));
        }
    }
    let rect = next(ROW);
    if switch(ui, rect, "buddy-stay", icons::PAUSE, tr(STAY), None, s.stays, true) {
        pressed = Some(Pressed::Stay(!s.stays));
    }
    let rect = next(ROW);
    if switch(ui, rect, "buddy-jump", icons::HAND_GRABBING, tr(JUMP), None, s.jumps, !s.game) {
        pressed = Some(Pressed::Jump(!s.jumps));
    }
    let rect = next(ROW + more);
    if switch(ui, rect, "buddy-push", icons::ARROWS_OUT_CARDINAL, tr(PUSH), Some(says), s.pushes, !s.game) {
        pressed = Some(Pressed::Push(!s.pushes));
    }
    if puts {
        let rect = next(ROW);
        if line(ui, rect, "buddy-put-back", icons::ARROW_COUNTER_CLOCKWISE, tr(PUT_BACK), tr(PUT_BACK)).0 {
            pressed = Some(Pressed::PutBack);
        }
    }
    let rule = next(13.0);
    p.hline(rule.left() + INSET..=rule.right() - INSET, rule.center().y, theme::hairline());
    let rect = next(ROW);
    if line(ui, rect, "buddy-home", icons::HOUSE, tr(GO_HOME), tr(GO_HOME)).0 {
        pressed = Some(Pressed::Home);
    }
    (whole.size(), pressed)
}

/// Where a panel as large as `size` goes for a click at `at`: up and to the right of it, all of it on the display.
fn placed(at: [i32; 2], size: [i32; 2], area: RECT) -> [i32; 2] {
    let x = if at[0] + size[0] > area.right { at[0] - size[0] } else { at[0] };
    let y = if at[1] - size[1] < area.top { at[1] } else { at[1] - size[1] };
    [x.min(area.right - size[0]).max(area.left), y.min(area.bottom - size[1]).max(area.top)]
}

static OPEN: AtomicBool = AtomicBool::new(false);

/// Opens it for a right click at `at`, unless one is open.
pub fn open(at: [i32; 2], stays: bool, moved: bool, ctl: Ctl, asker: Asker) {
    if OPEN.swap(true, Ordering::AcqRel) {
        return;
    }
    super::aside("buddy-menu", move || {
        run(at, stays, moved, &ctl, &asker).or_log("the avatar's menu ended"); // i18n: not shown (the log)
        OPEN.store(false, Ordering::Release);
    });
}

fn run(at: [i32; 2], mut stays: bool, mut moved: bool, ctl: &Ctl, asker: &Asker) -> anyhow::Result<()> {
    let ctx = egui::Context::default();
    crate::appearance::follow_in_plain_window(&ctl.view().settings, || {});
    orbiters_ui::install(&ctx);
    let (area, scale) = display(at);
    let begun = Instant::now();
    let shows = |home: &HomeSettings, stays: bool, moved: bool, game: bool| Shows { size: home.desktop_size, stays, jumps: home.desktop_jumps, pushes: home.desktop_pushes, moved, game };
    let mut frame = |painter: &mut Software, input: Heard, s: &Shows| {
        let (w, h) = painter.size();
        let size = vec2(w as f32, h as f32) / scale;
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), time: Some(begun.elapsed().as_secs_f64()), ..Default::default() };
        raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() });
        raw.events = input.events(scale);
        orbiters_ui::follow(&ctx);
        let (mut said, mut wide) = (None, Vec2::ZERO);
        let mut full = ctx.run_ui(raw, |ui| (wide, said) = show(ui, pos2(AROUND, AROUND), s));
        painter.set_textures(&mut full.textures_delta);
        let made = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        painter.paint(&made, full.pixels_per_point, egui::Color32::TRANSPARENT);
        painter.free_textures(&mut full.textures_delta);
        let hand = full.platform_output.cursor_icon == CursorIcon::PointingHand;
        (wide, said, hand, full.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay))
    };
    // As large as its words need.
    let mut painter = Software::new(8, 8);
    let snap = ctl.view();
    let now = shows(&snap.settings.home, stays, moved, snap.buddy.game);
    let (size, ..) = frame(&mut painter, Heard::default(), &now);
    let px = [size.x + 2.0 * AROUND, size.y + 2.0 * AROUND].map(|n| (n * scale).ceil() as i32);
    let around = (AROUND * scale) as i32;
    let corner = placed(at, [px[0] - 2 * around, px[1] - 2 * around], area).map(|n| n - around);
    painter.resize(px[0] as u32, px[1] as u32);
    let mut popup = Popup::open(px, corner)?;
    let (mut next, mut last) = (Instant::now(), None);
    // (The click that opened it may be down still.)
    let mut was_down = true;
    let mut over = None::<Instant>;
    loop {
        popup.pump();
        let heard = HEARD.take();
        let snap = ctl.view();
        // Beside it, or Escape: gone. It has no keyboard: it looks at the keys, and takes none. (Beside a game not even that.)
        let game = snap.buddy.game;
        let at = if game { HOVER.get() } else { popup.cursor() };
        if at.is_some() {
            over = Some(Instant::now());
        }
        let left = game && over.map_or(begun.elapsed() > WAITS_FOR, |o| o.elapsed() > LEFT_FOR);
        let down = !game && [VK_LBUTTON, VK_RBUTTON].iter().any(|k| key(k.0));
        let beside = down && !was_down && at.is_none_or(|q| !Rect::from_min_size(pos2(AROUND, AROUND) * scale, size * scale).contains(q));
        was_down = down;
        if left || beside || !game && key(VK_ESCAPE.0) || !snap.settings.home.on_desktop {
            return Ok(());
        }
        let now = shows(&snap.settings.home, stays, moved, game);
        let heard = Heard { at, ..heard };
        if heard.any() || last != Some((now, heard.at)) || Instant::now() >= next {
            last = Some((now, heard.at));
            let (_, said, hand, again) = frame(&mut painter, heard, &now);
            popup.show(painter.pixels(), hand);
            next = Instant::now() + again.min(Duration::from_secs(60));
            let patch = |key: &str, to: serde_json::Value| ctl.patch_settings(serde_json::json!({ "home": { key: to } }));
            match said {
                None => {}
                Some(Pressed::Size(k)) => patch("desktop_size", k.into()),
                Some(Pressed::Jump(on)) => patch("desktop_jumps", on.into()),
                Some(Pressed::Push(on)) => patch("desktop_pushes", on.into()),
                Some(Pressed::Stay(on)) => {
                    stays = on;
                    asker.ask(Ask::Stay(on));
                }
                Some(Pressed::PutBack) => {
                    moved = false;
                    asker.ask(Ask::PutBack);
                    return Ok(());
                }
                Some(Pressed::Home) => {
                    patch("on_desktop", false.into());
                    return Ok(());
                }
            }
        }
        std::thread::sleep(Duration::from_millis(12));
    }
}

fn key(k: u16) -> bool {
    // SAFETY: a question, nothing more.
    unsafe { GetAsyncKeyState(i32::from(k)) < 0 }
}

/// The display `at` is on, without its taskbar, and its scale.
fn display(at: [i32; 2]) -> (RECT, f32) {
    // SAFETY: questions about a display.
    unsafe {
        let m = MonitorFromPoint(POINT { x: at[0], y: at[1] }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let area = if GetMonitorInfoW(m, &mut info).as_bool() { info.rcWork } else { RECT { left: 0, top: 0, right: 1920, bottom: 1040 } };
        let (mut x, mut y) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
        (area, (x as f32 / 96.0).clamp(1.0, 4.0))
    }
}

/// What its window heard since the last look.
#[derive(Clone, Copy, Debug, Default)]
struct Heard {
    at: Option<egui::Pos2>,
    down: Option<egui::Pos2>,
    up: Option<egui::Pos2>,
}

impl Heard {
    fn any(&self) -> bool {
        self.down.is_some() || self.up.is_some()
    }
    fn events(&self, scale: f32) -> Vec<egui::Event> {
        let on = |q: egui::Pos2| (q.to_vec2() / scale).to_pos2();
        let button = |q: egui::Pos2, pressed: bool| egui::Event::PointerButton { pos: on(q), button: PointerButton::Primary, pressed, modifiers: Default::default() };
        let mut all = vec![self.at.map_or(egui::Event::PointerGone, |q| egui::Event::PointerMoved(on(q)))];
        all.extend(self.down.map(|q| button(q, true)));
        all.extend(self.up.map(|q| button(q, false)));
        all
    }
}

thread_local! {
    static HEARD: RefCell<Heard> = const { RefCell::new(Heard { at: None, down: None, up: None }) };
    static HAND: Cell<bool> = const { Cell::new(false) };
    /// Where the pointer is over it, as its own window is told.
    static HOVER: Cell<Option<egui::Pos2>> = const { Cell::new(None) };
}

unsafe extern "system" fn heard(h: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    let at = pos2(f32::from(b.0 as i16), f32::from((b.0 >> 16) as i16));
    match m {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_MOUSEMOVE => {
            if HOVER.replace(Some(at)).is_none() {
                let mut leaves = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                // SAFETY: this window is to be told when the pointer leaves it.
                let _ = unsafe { TrackMouseEvent(&mut leaves) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            HOVER.set(None);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            HEARD.with_borrow_mut(|h| h.down = Some(at));
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            HEARD.with_borrow_mut(|h| h.up = Some(at));
            LRESULT(0)
        }
        WM_SETCURSOR => {
            // SAFETY: Windows' own arrow and hand.
            unsafe {
                if let Ok(c) = LoadCursorW(None, if HAND.get() { IDC_HAND } else { IDC_ARROW }) {
                    SetCursor(Some(c));
                }
            }
            LRESULT(1)
        }
        // SAFETY: passed on as it came.
        _ => unsafe { DefWindowProcW(h, m, a, b) },
    }
}

/// Its window, with a picture of its own.
struct Popup {
    w: HWND,
    dc: HDC,
    map: HBITMAP,
    bits: *mut u8,
    size: [i32; 2],
    at: [i32; 2],
}

impl Popup {
    fn open(size: [i32; 2], at: [i32; 2]) -> anyhow::Result<Self> {
        // SAFETY: this thread's own window and picture, let go of in `drop`.
        unsafe {
            let me = GetModuleHandleW(None)?;
            // (A second time it is known already.)
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(heard), hInstance: me.into(), lpszClassName: w!("OrbitersBuddyMenu"), ..Default::default() }); // i18n: not shown (Win32 class)
            let ex = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
            let h = CreateWindowExW(ex, w!("OrbitersBuddyMenu"), w!("Orbiters - N4N0"), WS_POPUP, at[0], at[1], size[0], size[1], None, None, Some(me.into()), None)?; // i18n: not shown
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            ReleaseDC(None, screen);
            let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size[0], biHeight: -size[1], biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let map = match CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(map) => map,
                Err(e) => {
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(h);
                    return Err(e.into());
                }
            };
            SelectObject(dc, map.into());
            Ok(Self { w: h, dc, map, bits: bits.cast(), size, at })
        }
    }

    fn show(&mut self, rgba: &[u8], hand: bool) {
        HAND.set(hand);
        let n = (self.size[0] * self.size[1]) as usize * 4;
        if rgba.len() < n {
            return;
        }
        // SAFETY: `n` bytes were made in `open`, and are this window's alone.
        let to = unsafe { std::slice::from_raw_parts_mut(self.bits, n) };
        for (o, i) in to.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
            *o = [i[2], i[1], i[0], i[3]];
        }
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let (at, size, from) = (POINT { x: self.at[0], y: self.at[1] }, SIZE { cx: self.size[0], cy: self.size[1] }, POINT::default());
        // SAFETY: as in `open`.
        unsafe {
            let _ = UpdateLayeredWindow(self.w, None, Some(&at), Some(&size), Some(self.dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            let _ = ShowWindow(self.w, SW_SHOWNOACTIVATE);
        }
    }

    /// The pointer in its picture, where it is over it.
    fn cursor(&self) -> Option<egui::Pos2> {
        let mut q = POINT::default();
        // SAFETY: a question.
        unsafe { GetCursorPos(&mut q) }.ok()?;
        let (x, y) = (q.x - self.at[0], q.y - self.at[1]);
        ((0..self.size[0]).contains(&x) && (0..self.size[1]).contains(&y)).then(|| pos2(x as f32, y as f32))
    }

    fn pump(&self) {
        let mut m = MSG::default();
        // SAFETY: this thread's own messages.
        unsafe {
            while PeekMessageW(&mut m, Some(self.w), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: made in `open`, on this thread.
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.map.into());
            let _ = DestroyWindow(self.w);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The menu as its window shows it, over a plain ground, for whoever looks at it: `ORBITERS_MENU_LOOK` names a folder
    /// (`ORBITERS_LANGUAGE` the language). Opens nothing.
    #[test]
    #[ignore = "a look, not a check"]
    fn a_look_at_it() {
        let folder = std::path::PathBuf::from(std::env::var_os("ORBITERS_MENU_LOOK").expect("a folder"));
        crate::language::follow(&Default::default());
        for (name, dark, moved, game) in [("dark", true, false, false), ("light", false, true, false), ("game", true, false, true)] {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            let size = vec2(WIDE + 2.0 * AROUND, 380.0);
            let scale = 2.0;
            let mut painter = Software::new((size.x * scale) as u32, (size.y * scale) as u32);
            let shows = Shows { size: 1, stays: false, jumps: true, pushes: moved, moved, game };
            for k in 0..40 {
                let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), size)), time: Some(f64::from(k) * 0.05), ..Default::default() };
                raw.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(scale), ..Default::default() });
                raw.events = vec![egui::Event::PointerMoved(pos2(100.0, 170.0))];
                let mut full = ctx.run_ui(raw, |ui| drop(show(ui, pos2(AROUND, AROUND), &shows)));
                painter.set_textures(&mut full.textures_delta);
                let made = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
                painter.paint(&made, full.pixels_per_point, if dark { egui::Color32::from_rgb(40, 60, 80) } else { egui::Color32::from_rgb(232, 236, 242) });
            }
            let (w, h) = painter.size();
            image::save_buffer(folder.join(format!("menu-{name}-{}.png", orbiters_i18n::language().tag())), painter.pixels(), w, h, image::ColorType::Rgba8).expect("written");
        }
    }

    /// All of it is on the display it was opened on, whatever corner that was in.
    #[test]
    fn it_opens_on_the_display() {
        let area = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        assert_eq!(placed([600, 900], [272, 300], area), [600, 600]);
        assert_eq!(placed([1900, 900], [272, 300], area), [1628, 600]);
        assert_eq!(placed([600, 100], [272, 300], area), [600, 100]);
        assert_eq!(placed([5, 1060], [272, 300], area), [5, 740]);
        assert_eq!(placed([-400, 500], [272, 300], RECT { left: -1920, right: 0, ..area }), [-400, 200]);
    }
}
