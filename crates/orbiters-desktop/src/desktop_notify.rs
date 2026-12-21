//! Bottom-right desktop notification card shown whenever Orbiters - N4N0 plays a notification sound (batch 1222 item 3).
//!
//! Runs inside the tray service using CPU-rendered [`crate::overlay::Canvas`] and a borderless per-pixel-alpha Win32
//! layered popup (`WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE`), matching Orbiters' dark
//! squircle design:
//! - Appears at the bottom-right of the primary screen's work area (above the taskbar) even when the main Orbiters - N4N0
//!   desktop window is minimized, closed to the tray, or behind VRChat / another app.
//! - NEVER steals focus from VRChat or any foreground window (`SW_SHOWNOACTIVATE`, `WM_MOUSEACTIVATE => MA_NOACTIVATE`).
//! - Clicking the card body brings/starts the main desktop window in front and navigates directly to the matching element
//!   (friend conversation in Social, group in Home › Groups, etc.). Clicking `×` dismisses it silently.
//! - Auto-dismisses after [`DEFAULT_DURATION_MS`] (paused while the pointer hovers the card), with clean deduplication
//!   and a compact stack of up to [`MAX_CARDS`] cards.

use crate::controller::notify_sounds::Cue;
use egui::{pos2, vec2, Align2, Color32, Painter, Pos2, Rect, Vec2};
use orbiters_core::locks::*;
use orbiters_i18n::{mark, tr};
use orbiters_ui::icons;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::widgets;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// Default auto-dismiss duration for a desktop notification card (ms), paused on hover.
pub const DEFAULT_DURATION_MS: u64 = 6_500;
/// Maximum simultaneously visible cards stacked above the taskbar.
pub const MAX_CARDS: usize = 3;
/// Fade-in and fade-out durations (ms).
pub const FADE_IN_MS: u64 = 180;
pub const FADE_OUT_MS: u64 = 320;

/// Card geometry in logical pixels (scaled cleanly by monitor DPI on Windows).
pub const CARD_W: f32 = 368.0;
pub const CARD_H: f32 = 76.0;
pub const CARD_GAP: f32 = 10.0;
pub const CLOSE_W: f32 = 40.0;
pub const MARGIN: i32 = 16;

/// Visual category of a desktop notification card (icon + accent tint).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NotifyKind {
    Message,
    Boop,
    Invite,
    InviteRequest,
    FriendAlert,
    GroupPhoto,
    WantToPlay,
    SentInvite,
    SentRequest,
}

impl NotifyKind {
    pub fn icon(self) -> &'static str {
        match self {
            Self::Message => icons::CHAT_CIRCLE_TEXT,
            Self::Boop => icons::SPARKLE,
            Self::Invite => icons::PAPER_PLANE_TILT,
            Self::InviteRequest => icons::ENVELOPE_SIMPLE,
            Self::FriendAlert => icons::BELL,
            Self::GroupPhoto => icons::CAMERA,
            Self::WantToPlay => icons::GAME_CONTROLLER,
            Self::SentInvite | Self::SentRequest => icons::CHECK_CIRCLE,
        }
    }

    pub fn accent(self) -> Color32 {
        match self {
            Self::Message | Self::GroupPhoto | Self::WantToPlay => theme::accent(),
            Self::Boop => Color32::from_rgb(244, 114, 182),
            Self::Invite | Self::InviteRequest | Self::FriendAlert => Color32::from_rgb(56, 189, 248),
            Self::SentInvite | Self::SentRequest => theme::OK,
        }
    }
}

/// Typed payload emitted whenever Orbiters - N4N0 plays a notification sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopNotice {
    pub id: u64,
    pub cue: Cue,
    pub kind: NotifyKind,
    pub title: String,
    pub subtitle: String,
    /// `ShowPage` target route opened in the main desktop window when clicked (e.g. `social-user:<id>`, `group:<id>`).
    pub route: String,
    pub duration_ms: u64,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

impl DesktopNotice {
    pub fn new(
        cue: Cue,
        kind: NotifyKind,
        title: impl Into<String>,
        subtitle: impl Into<String>,
        route: impl Into<String>,
    ) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            cue,
            kind,
            title: title.into(),
            subtitle: subtitle.into(),
            route: route.into(),
            duration_ms: DEFAULT_DURATION_MS,
        }
    }
}

/// Sample preview card shown when clicking Play in Settings › Voice & assistant › Sounds.
pub fn preview_notice(cue: Cue) -> DesktopNotice {
    const SAMPLE_FRIEND: &str = "Kite"; // i18n: not shown
    match cue {
        Cue::Sent => DesktopNotice::new(
            cue,
            NotifyKind::SentInvite,
            tr("Invite sent"),
            tr!("Sent to {name}", name = SAMPLE_FRIEND),
            "settings:voice.sounds-sent",
        ),
        Cue::Message => DesktopNotice::new(
            cue,
            NotifyKind::Message,
            SAMPLE_FRIEND,
            tr("New message"),
            "settings:voice.sounds-message",
        ),
        Cue::Boop => DesktopNotice::new(
            cue,
            NotifyKind::Boop,
            SAMPLE_FRIEND,
            tr("Booped you"),
            "settings:voice.sounds-boop",
        ),
        Cue::GroupPhoto => DesktopNotice::new(
            cue,
            NotifyKind::GroupPhoto,
            tr("Group photo"),
            tr("Group photo announcement"),
            "settings:voice.sounds-group-photo",
        ),
        Cue::WantToPlay => DesktopNotice::new(
            cue,
            NotifyKind::WantToPlay,
            SAMPLE_FRIEND,
            tr("Wants to play with you"),
            "settings:voice.sounds-want-to-play",
        ),
        Cue::Other => DesktopNotice::new(
            cue,
            NotifyKind::Invite,
            SAMPLE_FRIEND,
            tr("Sent you an invite"),
            "settings:voice.sounds-other",
        ),
    }
}

/// Interactive zone hit-tested on a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Body,
    Close,
}

#[derive(Clone, Debug)]
pub struct CardSlot {
    pub notice: DesktopNotice,
    pub elapsed_ms: u64,
    pub remaining_ms: u64,
}

impl CardSlot {
    pub fn opacity(&self) -> f32 {
        let fade_in = (self.elapsed_ms as f32 / FADE_IN_MS as f32).clamp(0.0, 1.0);
        let fade_out = (self.remaining_ms as f32 / FADE_OUT_MS as f32).clamp(0.0, 1.0);
        fade_in.min(fade_out)
    }

    pub fn progress(&self) -> f32 {
        if self.notice.duration_ms == 0 {
            return 0.0;
        }
        (self.remaining_ms as f32 / self.notice.duration_ms as f32).clamp(0.0, 1.0)
    }
}

/// Ordered stack of active desktop notification cards (index 0 = bottom-most / newest or oldest).
/// Stored oldest-at-top, newest-at-bottom so new notifications arrive right above the taskbar.
#[derive(Clone, Debug, Default)]
pub struct Stack {
    cards: Vec<CardSlot>,
}

impl Stack {
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    pub fn len(&self) -> usize {
        self.cards.len()
    }

    pub fn cards(&self) -> &[CardSlot] {
        &self.cards
    }

    /// Inserts `notice` cleanly: replaces an existing active card with the same `(route, cue)` in-place
    /// (preventing duplicate overlapping spam) and bounds the stack to [`MAX_CARDS`].
    pub fn push(&mut self, notice: DesktopNotice) {
        let dur = notice.duration_ms.max(1_000);
        if let Some(existing) = self
            .cards
            .iter_mut()
            .find(|c| c.notice.route == notice.route && c.notice.cue == notice.cue)
        {
            existing.notice = notice;
            existing.remaining_ms = dur;
            existing.elapsed_ms = existing.elapsed_ms.max(FADE_IN_MS);
            return;
        }
        if self.cards.len() >= MAX_CARDS {
            self.cards.remove(0);
        }
        self.cards.push(CardSlot {
            notice,
            elapsed_ms: 0,
            remaining_ms: dur,
        });
    }

    /// Advances timers by `dt_ms`, pausing auto-dismiss for `hovered_id` while the pointer hovers over it.
    /// Returns `true` if any card faded, progressed, or expired.
    pub fn tick(&mut self, dt_ms: u64, hovered_id: Option<u64>) -> bool {
        if self.cards.is_empty() {
            return false;
        }
        for slot in &mut self.cards {
            slot.elapsed_ms = slot.elapsed_ms.saturating_add(dt_ms);
            if hovered_id == Some(slot.notice.id) {
                // Keep card fully visible while hovered.
                slot.remaining_ms = slot.remaining_ms.max(FADE_OUT_MS + 1);
            } else {
                slot.remaining_ms = slot.remaining_ms.saturating_sub(dt_ms);
            }
        }
        self.cards.retain(|s| s.remaining_ms > 0);
        true
    }

    /// Dismisses card `id` without navigating.
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.cards.len();
        self.cards.retain(|c| c.notice.id != id);
        self.cards.len() != before
    }

    /// Activates card `id`: removes it from the stack and returns its target route.
    pub fn activate(&mut self, id: u64) -> Option<String> {
        let pos = self.cards.iter().position(|c| c.notice.id == id)?;
        let slot = self.cards.remove(pos);
        Some(slot.notice.route)
    }

    /// Total canvas size needed to paint all active cards stacked vertically (with outer shadow/padding).
    pub fn canvas_size(&self) -> Vec2 {
        let n = self.cards.len().max(1);
        let h = n as f32 * CARD_H + (n.saturating_sub(1)) as f32 * CARD_GAP;
        vec2(CARD_W, h)
    }

    /// Rect of card at index `i` inside the stack canvas (newest card at bottom).
    pub fn card_rect(&self, i: usize) -> Rect {
        let y = i as f32 * (CARD_H + CARD_GAP);
        Rect::from_min_size(pos2(0.0, y), vec2(CARD_W, CARD_H))
    }

    /// Hit-tests logical canvas coordinate `p`, returning `(card_id, Part)`.
    pub fn hit_test(&self, p: Pos2) -> Option<(u64, Part)> {
        for (i, slot) in self.cards.iter().enumerate() {
            let r = self.card_rect(i);
            if r.contains(p) {
                let local = pos2(p.x - r.min.x, p.y - r.min.y);
                return Some((slot.notice.id, part_at(local)));
            }
        }
        None
    }
}

pub fn close_rect() -> Rect {
    Rect::from_min_max(pos2(CARD_W - CLOSE_W, 0.0), pos2(CARD_W, CARD_H))
}

pub fn part_at(local: Pos2) -> Part {
    if close_rect().contains(local) {
        Part::Close
    } else {
        Part::Body
    }
}

/// Paints a single bottom-right desktop notification card at `at` scaled by `s`.
pub fn paint_card(p: &Painter, at: Pos2, s: f32, slot: &CardSlot, hover: Option<Part>) {
    let mut p = p.clone();
    p.multiply_opacity(slot.opacity());
    let u = |x: f32, y: f32| at + vec2(x, y) * s;
    let rect = Rect::from_min_size(at, vec2(CARD_W, CARD_H) * s);
    let accent = slot.notice.kind.accent();

    // Dark squircle shell matching Orbiters' design with subtle hover lift and zero bright frame.
    let bg = if hover.is_some() {
        theme::alpha(theme::mix(theme::ink_950(), theme::ink_800(), 0.45), 0.97)
    } else {
        theme::alpha(theme::ink_950(), 0.94)
    };
    let radius = theme::CARD_RADIUS * s;
    widgets::frame(&p, rect, radius, bg);
    orbiters_ui::paint::stroke_squircle(
        &p,
        rect,
        theme::squircle(radius),
        egui::Stroke::new(1.0 * s, if hover == Some(Part::Body) { theme::alpha(accent, 0.55) } else { theme::white(0.11) }),
    );

    // Left squircle icon tile.
    let tile_size = 40.0;
    let tile = Rect::from_min_size(u(14.0, (CARD_H - tile_size) * 0.5), Vec2::splat(tile_size) * s);
    let tile_r = theme::TILE_RADIUS * s;
    widgets::frame(&p, tile, tile_r, theme::alpha(accent, 0.16));
    orbiters_ui::paint::stroke_squircle(&p, tile, theme::squircle(tile_r), egui::Stroke::new(1.0 * s, theme::alpha(accent, 0.36)));
    widgets::icon(&p, tile.center(), slot.notice.kind.icon(), 20.0 * s, accent);

    // Title & one-line subtitle (roomy for 20-35% longer French translations, truncated cleanly).
    let text_x = 66.0;
    let text_right = CARD_W - CLOSE_W - 8.0;
    let text_w = (text_right - text_x).max(40.0) * s;

    let title_str = if slot.notice.title.is_empty() {
        "Orbiters - N4N0"
    } else {
        slot.notice.title.as_str()
    };
    widgets::text_truncated(
        &p,
        u(text_x, 26.0),
        Align2::LEFT_CENTER,
        &Txt::new(title_str, 13.5 * s).weight(weight::SEMIBOLD).color(theme::fg()),
        text_w,
    );

    if !slot.notice.subtitle.is_empty() {
        widgets::text_truncated(
            &p,
            u(text_x, 47.0),
            Align2::LEFT_CENTER,
            &Txt::new(&slot.notice.subtitle, 12.0 * s).color(theme::fg_2()),
            text_w,
        );
    }

    // Subtle right close strip (`×`).
    let close_x = CARD_W - CLOSE_W;
    let close_zone = Rect::from_min_max(u(close_x, 0.0), u(CARD_W, CARD_H));
    p.line_segment([u(close_x, 18.0), u(close_x, CARD_H - 18.0)], egui::Stroke::new(1.0 * s, theme::white(0.09)));
    if hover == Some(Part::Close) {
        p.circle_filled(close_zone.center(), 13.0 * s, theme::white(0.14));
    }
    widgets::icon(
        &p,
        close_zone.center(),
        icons::X,
        13.5 * s,
        if hover == Some(Part::Close) { theme::fg() } else { theme::fg_3() },
    );

    // Thin bottom progress hairline showing remaining auto-dismiss time (pauses visibly on hover).
    let bar_x0 = 14.0;
    let bar_x1 = CARD_W - CLOSE_W - 10.0;
    let bar_w = (bar_x1 - bar_x0) * slot.progress();
    if bar_w > 1.0 {
        let bar = Rect::from_min_size(u(bar_x0, CARD_H - 6.0), vec2(bar_w, 2.0) * s);
        p.rect_filled(bar, 1.0 * s, theme::alpha(accent, if hover.is_some() { 0.85 } else { 0.48 }));
    }
}

/// Paints the entire active card stack onto `p` at scale `s`.
pub fn paint_stack(p: &Painter, s: f32, stack: &Stack, hovered: Option<(u64, Part)>) {
    for (i, slot) in stack.cards().iter().enumerate() {
        let r = stack.card_rect(i);
        let h = hovered.and_then(|(id, part)| (id == slot.notice.id).then_some(part));
        paint_card(p, pos2(r.min.x * s, r.min.y * s), s, slot, h);
    }
}

// --- Process-wide bus between `Controller::notify_sound` and the tray service popup host ---

struct Bus {
    queue: Mutex<Vec<DesktopNotice>>,
    wake: Condvar,
    #[cfg(test)]
    captured: Mutex<Vec<DesktopNotice>>,
}

static BUS: OnceLock<Bus> = OnceLock::new();

fn bus() -> &'static Bus {
    BUS.get_or_init(|| Bus {
        queue: Mutex::new(Vec::new()),
        wake: Condvar::new(),
        #[cfg(test)]
        captured: Mutex::new(Vec::new()),
    })
}

/// Emits a desktop notification card to the bottom-right popup host.
/// In unit tests, records the emitted payload for assertions without creating any OS window.
pub fn push(notice: DesktopNotice) {
    let b = bus();
    #[cfg(test)]
    {
        b.captured.locked().push(notice);
        return;
    }
    #[cfg(not(test))]
    {
        b.queue.locked().push(notice);
        b.wake.notify_all();
    }
}

/// Tests: drains every [`DesktopNotice`] emitted since the last call.
#[cfg(test)]
pub fn take_captured() -> Vec<DesktopNotice> {
    std::mem::take(&mut *bus().captured.locked())
}

/// Starts the background desktop notification card host inside the tray service.
/// `open_route` is called with the card's `ShowPage` target when the user clicks a card body.
pub fn start(open_route: Arc<dyn Fn(String) + Send + Sync>) {
    // A Mac (batch 1221 UI pass): the same notices in its Notification Center, as the app's own; a click opens the window on
    // the notice's page. No card of ours is drawn over another app there.
    #[cfg(target_os = "macos")]
    {
        if cfg!(test) {
            return;
        }
        crate::system_notice::route_clicks(open_route);
        let spawned = std::thread::Builder::new().name("desktop-notify".into()).spawn(mac_host); // i18n: not shown (thread name)
        if let Err(e) = spawned {
            log_warn!("desktop notify host: {e}", e = e); // i18n: not shown (log)
        }
        return;
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = open_route;
        return;
    }
    #[cfg(windows)]
    {
        if cfg!(test) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("desktop-notify".into()) // i18n: not shown (thread name)
            .spawn(move || win::run(open_route));
        if let Err(e) = spawned {
            log_warn!("desktop notify host: {e}", e = e); // i18n: not shown (log)
        }
    }
}

/// What a Mac's Notification Center shows of `notice`: its title and line, or nothing. A friend alert is already the system's
/// own notification there (`controller::friend_watch`), and a confirmation of the person's own send stays in the window that
/// sent it: a Mac keeps every notification in its list, and "Invite sent" is not news.
#[cfg_attr(not(any(test, target_os = "macos")), allow(dead_code))]
pub fn mac_says(notice: &DesktopNotice) -> Option<(&str, &str)> {
    match notice.kind {
        NotifyKind::FriendAlert | NotifyKind::SentInvite | NotifyKind::SentRequest => None,
        NotifyKind::Message | NotifyKind::Boop | NotifyKind::Invite | NotifyKind::InviteRequest | NotifyKind::GroupPhoto | NotifyKind::WantToPlay => {
            Some((notice.title.as_str(), notice.subtitle.as_str()))
        }
    }
}

/// A Mac's host: each notice pushed, given to Notification Center quietly (its sound was the app's own, already played).
#[cfg(target_os = "macos")]
fn mac_host() {
    let b = bus();
    loop {
        let batch: Vec<DesktopNotice> = {
            let mut q = b.queue.locked();
            while q.is_empty() {
                q = b.wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
            q.drain(..).collect()
        };
        for notice in batch {
            if let Some((title, line)) = mac_says(&notice) {
                if let Err(e) = crate::system_notice::show_routed(title, line, &notice.route) {
                    orbiters_core::log_info!("desktop notify: the notification was not shown ({e})", e = e); // i18n: not shown (the log)
                }
            }
        }
    }
}

/// Route helper for a friend conversation in Social.
pub fn social_user_route(user_id: &str) -> String {
    if user_id.is_empty() {
        "page:Social".into()
    } else {
        format!("social-user:{user_id}")
    }
}

/// Route helper for a VRChat group (opens Home › Groups, or that group if known).
pub fn group_route(group_id: &str) -> String {
    if group_id.is_empty() {
        "page:Groups".into()
    } else {
        format!("group:{group_id}")
    }
}

/// Translation markers kept in the i18n catalog for notification card copy.
pub const STR_FRIEND: &str = mark("Friend");
pub const STR_NEW_MESSAGE: &str = mark("New message");
pub const STR_SENT_PICTURE: &str = mark("Sent a picture");
pub const STR_BOOPED_YOU: &str = mark("Booped you");
pub const STR_SENT_INVITE: &str = mark("Sent you an invite");
pub const STR_REQUESTED_INVITE: &str = mark("Requested an invite");
pub const STR_FRIEND_ALERT: &str = mark("Friend alert");
pub const STR_INVITE_REQUEST_SENT: &str = mark("Invite request sent");
pub const STR_GROUP_PHOTO_ANNOUNCEMENT: &str = mark("Group photo announcement");
pub const STR_WANTS_TO_PLAY: &str = mark("Wants to play with you");

#[cfg(windows)]
mod win {
    use super::{bus, paint_stack, Part, Stack, CARD_W, MARGIN};
    use egui::{pos2, vec2, RawInput, Rect, ViewportId, ViewportInfo};
    use orbiters_ui::software::Software;

    /// Minimal CPU canvas for bottom-right desktop notification cards (no `crate::overlay` dependency).
    struct NotifyCanvas {
        ctx: egui::Context,
        painter: Software,
        size: egui::Vec2,
    }

    impl NotifyCanvas {
        fn new(width: u32, height: u32) -> Self {
            let ctx = egui::Context::default();
            orbiters_ui::install(&ctx);
            Self { ctx, painter: Software::new(width, height), size: vec2(width as f32, height as f32) }
        }

        fn paint(&mut self, time: f64, mut draw: impl FnMut(&egui::Painter)) -> &[u8] {
            let mut input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), self.size)), time: Some(time), ..Default::default() };
            input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), ..Default::default() });
            orbiters_ui::follow(&self.ctx);
            let mut full = self.ctx.run_ui(input, |ui| draw(ui.painter()));
            self.painter.set_textures(&mut full.textures_delta);
            let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
            self.painter.paint(&primitives, full.pixels_per_point, egui::Color32::TRANSPARENT);
            self.painter.free_textures(&mut full.textures_delta);
            self.painter.pixels()
        }

        fn pixels(&self) -> &[u8] {
            self.painter.pixels()
        }
    }
    use orbiters_core::locks::*;
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, GetDeviceCaps, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject,
        AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC, LOGPIXELSX, MONITORINFO,
        MONITOR_DEFAULTTOPRIMARY,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, LoadCursorW, PeekMessageW, RegisterClassW, SetCursor, ShowWindow,
        TranslateMessage, UpdateLayeredWindow, IDC_ARROW, IDC_HAND, MA_NOACTIVATE, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_LBUTTONUP,
        WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    const WM_MOUSELEAVE: u32 = 0x02A3;

    #[derive(Default)]
    struct InputState {
        hover_px: Option<(i32, i32)>,
        click_px: Option<(i32, i32)>,
        tracking: bool,
        over_clickable: bool,
    }

    thread_local! {
        static INPUT: RefCell<InputState> = RefCell::new(InputState::default());
    }

    fn loword(l: isize) -> i32 {
        (l & 0xFFFF) as i16 as i32
    }

    fn hiword(l: isize) -> i32 {
        ((l >> 16) & 0xFFFF) as i16 as i32
    }

    unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            WM_MOUSEMOVE => {
                let x = loword(lparam.0);
                let y = hiword(lparam.0);
                INPUT.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.hover_px = Some((x, y));
                    if !st.tracking {
                        st.tracking = true;
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE,
                            hwndTrack: hwnd,
                            dwHoverTime: 0,
                        };
                        let _ = TrackMouseEvent(&mut tme);
                    }
                });
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                INPUT.with(|cell| {
                    let mut st = cell.borrow_mut();
                    st.hover_px = None;
                    st.tracking = false;
                });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let x = loword(lparam.0);
                let y = hiword(lparam.0);
                INPUT.with(|cell| {
                    cell.borrow_mut().click_px = Some((x, y));
                });
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hand = INPUT.with(|cell| cell.borrow().over_clickable);
                let cursor = if hand { IDC_HAND } else { IDC_ARROW };
                if let Ok(h) = LoadCursorW(None, cursor) {
                    SetCursor(Some(h));
                }
                LRESULT(1)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn register_class() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: w!("OrbitersDesktopNotify"), // i18n: not shown (Win32 class)
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        });
    }

    fn primary_work_area_and_scale() -> (RECT, f32) {
        unsafe {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let work = if GetMonitorInfoW(monitor, &mut info).as_bool() {
                info.rcWork
            } else {
                RECT { left: 0, top: 0, right: 1920, bottom: 1040 }
            };
            let dc = GetDC(None);
            let dpi = GetDeviceCaps(Some(dc), LOGPIXELSX);
            ReleaseDC(None, dc);
            let scale = if dpi > 0 { (dpi as f32 / 96.0).clamp(1.0, 2.5) } else { 1.0 };
            (work, scale)
        }
    }

    struct Popup {
        hwnd: HWND,
        dc: HDC,
        bitmap: HBITMAP,
        bits: *mut u8,
        w: u32,
        h: u32,
        at: POINT,
    }

    impl Popup {
        fn open(w: u32, h: u32, at: POINT) -> anyhow::Result<Self> {
            register_class();
            unsafe {
                let hinst = GetModuleHandleW(None).unwrap_or_default();
                let hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("OrbitersDesktopNotify"),
                    w!("Orbiters notification"), // i18n: not shown
                    WS_POPUP,
                    at.x,
                    at.y,
                    w as i32,
                    h as i32,
                    None,
                    None,
                    Some(hinst.into()),
                    None,
                )?;
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(Some(screen));
                ReleaseDC(None, screen);
                let header = BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                };
                let bmi = BITMAPINFO { bmiHeader: header, ..Default::default() };
                let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
                let bitmap = match CreateDIBSection(Some(dc), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = DeleteDC(dc);
                        let _ = DestroyWindow(hwnd);
                        return Err(e.into());
                    }
                };
                SelectObject(dc, bitmap.into());
                Ok(Self { hwnd, dc, bitmap, bits: bits.cast(), w, h, at })
            }
        }

        fn show(&mut self, rgba: &[u8]) {
            let n = (self.w * self.h) as usize;
            if rgba.len() < n * 4 {
                return;
            }
            let out = unsafe { std::slice::from_raw_parts_mut(self.bits, n * 4) };
            for (o, i) in out.as_chunks_mut::<4>().0.iter_mut().zip(rgba.as_chunks::<4>().0) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = i[3];
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let size = SIZE { cx: self.w as i32, cy: self.h as i32 };
            let origin = POINT { x: 0, y: 0 };
            unsafe {
                let screen = GetDC(None);
                let _ = UpdateLayeredWindow(
                    self.hwnd,
                    Some(screen),
                    Some(&self.at),
                    Some(&size),
                    Some(self.dc),
                    Some(&origin),
                    COLORREF(0),
                    Some(&blend),
                    ULW_ALPHA,
                );
                ReleaseDC(None, screen);
                let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }

        fn pump(&self) {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, Some(self.hwnd), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        fn close(self) {
            unsafe {
                let _ = DeleteDC(self.dc);
                let _ = DeleteObject(self.bitmap.into());
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    pub fn run(open_route: Arc<dyn Fn(String) + Send + Sync>) {
        let mut stack = Stack::default();
        let mut popup: Option<Popup> = None;
        let mut canvas: Option<(u32, u32, NotifyCanvas)> = None;
        let started = Instant::now();
        let mut last_tick = Instant::now();

        loop {
            // Drain incoming notifications; sleep completely idle when nothing is visible.
            {
                let b = bus();
                let mut q = b.queue.locked();
                while q.is_empty() && stack.is_empty() {
                    if let Some(p) = popup.take() {
                        p.close();
                    }
                    canvas = None;
                    INPUT.with(|c| *c.borrow_mut() = InputState::default());
                    q = b.wake.wait(q).unwrap_or_else(|e| e.into_inner());
                    last_tick = Instant::now();
                }
                for notice in q.drain(..) {
                    stack.push(notice);
                }
            }

            if let Some(p) = popup.as_ref() {
                p.pump();
            }

            let (work, scale) = primary_work_area_and_scale();
            let (hover_px, click_px) = INPUT.with(|cell| {
                let mut st = cell.borrow_mut();
                (st.hover_px, st.click_px.take())
            });

            let hovered = hover_px.and_then(|(x, y)| stack.hit_test(pos2(x as f32 / scale, y as f32 / scale)));
            INPUT.with(|cell| cell.borrow_mut().over_clickable = hovered.is_some());

            if let Some((cx, cy)) = click_px {
                if let Some((id, part)) = stack.hit_test(pos2(cx as f32 / scale, cy as f32 / scale)) {
                    match part {
                        Part::Close => {
                            stack.dismiss(id);
                        }
                        Part::Body => {
                            if let Some(route) = stack.activate(id) {
                                open_route(route);
                            }
                        }
                    }
                }
            }

            let now = Instant::now();
            let dt_ms = now.saturating_duration_since(last_tick).as_millis().min(200) as u64;
            last_tick = now;
            let hovered_id = hovered.map(|(id, _)| id);
            stack.tick(dt_ms, hovered_id);

            if stack.is_empty() {
                if let Some(p) = popup.take() {
                    p.close();
                }
                INPUT.with(|c| *c.borrow_mut() = InputState::default());
                continue;
            }

            let logical = stack.canvas_size();
            let px_w = ((CARD_W * scale).ceil() as u32).max(1);
            let px_h = ((logical.y * scale).ceil() as u32).max(1);
            let margin = (MARGIN as f32 * scale).round() as i32;
            let at = POINT {
                x: work.right - px_w as i32 - margin,
                y: work.bottom - px_h as i32 - margin,
            };

            let need_recreate = popup.as_ref().is_none_or(|p| p.w != px_w || p.h != px_h || p.at.x != at.x || p.at.y != at.y);
            if need_recreate {
                if let Some(old) = popup.take() {
                    old.close();
                }
                match Popup::open(px_w, px_h, at) {
                    Ok(p) => popup = Some(p),
                    Err(e) => {
                        log_warn!("desktop notify popup: {e}", e = e); // i18n: not shown (log)
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                }
            }

            let need_canvas = canvas.as_ref().is_none_or(|(cw, ch, _)| *cw != px_w || *ch != px_h);
            if need_canvas {
                canvas = Some((px_w, px_h, NotifyCanvas::new(px_w, px_h)));
            }
            if let (Some((_, _, c)), Some(p)) = (canvas.as_mut(), popup.as_mut()) {
                c.paint(started.elapsed().as_secs_f64(), |painter| {
                    paint_stack(painter, scale, &stack, hovered);
                });
                p.show(c.pixels());
            }

            std::thread::sleep(Duration::from_millis(24));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mac (batch 1221 UI pass): what came from someone else reaches its Notification Center with the card's words and page;
    /// a friend alert (already the system's own there) and the person's own sends do not, so nothing shows twice.
    #[test]
    fn a_mac_gives_notification_center_what_came_from_others_once() {
        let shown = |kind: NotifyKind| mac_says(&DesktopNotice::new(Cue::Other, kind, "Kite", "Invited you to Starlight Rooftop", social_user_route("usr_kite"))).map(|(t, b)| (t.to_string(), b.to_string()));
        for kind in [NotifyKind::Message, NotifyKind::Boop, NotifyKind::Invite, NotifyKind::InviteRequest, NotifyKind::GroupPhoto, NotifyKind::WantToPlay] {
            assert_eq!(shown(kind), Some(("Kite".to_string(), "Invited you to Starlight Rooftop".to_string())), "{kind:?}");
        }
        for kind in [NotifyKind::FriendAlert, NotifyKind::SentInvite, NotifyKind::SentRequest] {
            assert_eq!(shown(kind), None, "{kind:?}");
        }
    }

    #[test]
    fn stack_deduplicates_pauses_on_hover_and_expires_cleanly() {
        let mut stack = Stack::default();
        let m1 = DesktopNotice::new(Cue::Message, NotifyKind::Message, "Kite", "Hey there!", social_user_route("usr_kite"));
        let id1 = m1.id;
        stack.push(m1);
        assert_eq!(stack.len(), 1);

        // Duplicate (same route + cue) replaces in-place instead of spamming overlapping cards.
        let m2 = DesktopNotice::new(Cue::Message, NotifyKind::Message, "Kite", "Want to hop in?", social_user_route("usr_kite"));
        let id2 = m2.id;
        stack.push(m2);
        assert_eq!(stack.len(), 1);
        assert_eq!(stack.cards()[0].notice.id, id2);
        assert_ne!(id1, id2);
        assert_eq!(stack.cards()[0].notice.subtitle, "Want to hop in?");

        // Hovering pauses the auto-dismiss timer even past full duration.
        for _ in 0..20 {
            stack.tick(500, Some(id2));
        }
        assert_eq!(stack.len(), 1, "hovered card must stay open");

        // Unhovering lets the card expire cleanly.
        for _ in 0..20 {
            stack.tick(500, None);
        }
        assert!(stack.is_empty(), "unhovered card must expire cleanly");
    }

    #[test]
    fn stack_caps_at_max_cards_and_hit_tests_body_vs_close() {
        let mut stack = Stack::default();
        for i in 0..5 {
            stack.push(DesktopNotice::new(
                Cue::Other,
                NotifyKind::Invite,
                format!("Friend {i}"),
                "Invited you",
                social_user_route(&format!("usr_{i}")),
            ));
        }
        assert_eq!(stack.len(), MAX_CARDS);
        let first_id = stack.cards()[0].notice.id;
        let first_r = stack.card_rect(0);
        assert_eq!(stack.hit_test(first_r.center()), Some((first_id, Part::Body)));
        assert_eq!(stack.hit_test(pos2(first_r.right() - 10.0, first_r.center().y)), Some((first_id, Part::Close)));

        // Dismiss removes without returning a route.
        assert!(stack.dismiss(first_id));
        assert_eq!(stack.len(), MAX_CARDS - 1);

        // Activating body removes the card and returns its exact route.
        let next_id = stack.cards()[0].notice.id;
        let route = stack.activate(next_id).expect("route");
        assert!(route.starts_with("social-user:usr_"));
        assert_eq!(stack.len(), MAX_CARDS - 2);
    }

    #[test]
    fn notification_card_paints_cleanly_in_all_five_languages() {
        for language in orbiters_i18n::Language::TRANSLATED {
            orbiters_i18n::in_language(language, || {
                let mut stack = Stack::default();
                for cue in [Cue::Message, Cue::Boop, Cue::GroupPhoto] {
                    stack.push(preview_notice(cue));
                }
                stack.tick(FADE_IN_MS + 100, None);
                let sz = stack.canvas_size();
                let mut canvas = crate::overlay::Canvas::new(sz.x.ceil() as u32, sz.y.ceil() as u32);
                for _ in 0..2 {
                    canvas.paint(0.5, |p| paint_stack(p, 1.0, &stack, None));
                }
                assert!(canvas.pixels().iter().any(|&b| b != 0), "{language:?}: card painted");
            });
        }
    }
}
