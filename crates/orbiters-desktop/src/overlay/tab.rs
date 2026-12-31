//! The Orbiters tab of SteamVR's dashboard: the window's Home, the same page from the same code ([`crate::pages::home`]),
//! under SteamVR's laser (batch 1130 P, the owner: "replace all the UI / pages of Orbiters N4N0 in the steamVR app menu by a
//! copy of the Home tab in the Orbiters N4N0 desktop window"). Its cards, Play and Options, Customize, the feature pages
//! Home opens and the way back are Home's own; nothing of them is drawn here.
//!
//! What only the tab does: it paints on the CPU as every surface of this process ([`orbiters_ui::software`]), over a still
//! picture of the window's own background made once by the window's code ([`crate::appearance::still`], `Backdrop`);
//! SteamVR's laser is its mouse and its scroll ([`laser`]); a text field of Home's types with SteamVR's keyboard
//! ([`Keyboard`]); what Home sends to the window's other pages (Settings, Unity projects) opens there, in the window on
//! the desktop ([`Tab::go`]); and a desktop file dialog, which nobody in a headset sees, is not offered
//! ([`crate::pages::on_dashboard`]).

use orbiters_core::locks::*;
use crate::backend::Ctl;
use crate::pages::{self, home, Go};
use crate::state::{CaptureState, Snapshot};
use egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Ui, Vec2};
use orbiters_i18n::{mark, tr};
use orbiters_openvr as vr;
use orbiters_ui::glow::Mood;
use orbiters_ui::software::Software;
use orbiters_ui::{look, theme, toast};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// The tab's picture in pixels, and its pixels a point: Home laid out at 1024 × 640 points (as a window of 1256 × 680 with
/// its sidebar), painted a quarter finer than a point for the headset.
pub const PX: [u32; 2] = [1280, 800];
pub const PPP: f32 = 1.25;
pub const SIZE: Vec2 = vec2(PX[0] as f32 / PPP, PX[1] as f32 / PPP);
/// Room over Home's content: the window has its title strip there, the tab nothing.
const TOP: f32 = 12.0;
/// How long the settings' look stays the same before the background's picture is made again (a colour being dragged).
const SETTLE: Duration = Duration::from_millis(400);

/// SteamVR's laser on the tab, as egui's pointer and wheel (`SetOverlayMouseScale` is [`PX`]; SteamVR counts from the bottom
/// left). Says whether `e` was one.
pub fn laser(e: &vr::Event, out: &mut Vec<Event>) -> bool {
    let at = |x: f32, y: f32| pos2(x / PPP, (PX[1] as f32 - y) / PPP);
    match e.event_type {
        vr::event::MOUSE_MOVE => {
            let (x, y, _) = e.mouse();
            out.push(Event::PointerMoved(at(x, y)));
        }
        vr::event::MOUSE_BUTTON_DOWN | vr::event::MOUSE_BUTTON_UP => {
            let (x, y, button) = e.mouse();
            let button = match button {
                2 => PointerButton::Secondary,
                4 => PointerButton::Middle,
                _ => PointerButton::Primary,
            };
            out.push(Event::PointerButton { pos: at(x, y), button, pressed: e.event_type == vr::event::MOUSE_BUTTON_DOWN, modifiers: Modifiers::NONE });
        }
        // The thumbstick or touchpad under the laser: SteamVR's deltas are a wheel's lines (positive y: up, as egui's).
        vr::event::SCROLL_SMOOTH | vr::event::SCROLL_DISCRETE => {
            let (x, y) = e.scroll();
            if x != 0.0 || y != 0.0 {
                out.push(Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: vec2(x, y),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                });
            }
        }
        _ => return false,
    }
    true
}

/// What the tab asks of SteamVR's keyboard after a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyboardCall {
    Show,
    Hide,
}

/// SteamVR's keyboard for Home's text fields (YouTube's search, Suggest, a state's name, the friends' search): it opens when
/// a field takes the keyboard, in its minimal mode (each key comes to the field as typed), and closes when the field lets
/// go; closed or Done in SteamVR, the field lets go.
#[derive(Debug, Default)]
pub struct Keyboard {
    open: bool,
    /// SteamVR closed it: the field that has the keyboard gives it up at the next frame.
    give_up: bool,
}

impl Keyboard {
    /// After a frame: whether a text field of the page has the focus (`ctx.text_edit_focused()`).
    pub fn follow(&mut self, wants: bool) -> Option<KeyboardCall> {
        if wants == self.open {
            return None;
        }
        self.open = wants;
        Some(if wants { KeyboardCall::Show } else { KeyboardCall::Hide })
    }

    /// One of SteamVR's keyboard events (`event::KEYBOARD_*`) as the keys egui hears. Says whether `e` was one.
    pub fn event(&mut self, e: &vr::Event, out: &mut Vec<Event>) -> bool {
        let key = |out: &mut Vec<Event>, key: Key| {
            for pressed in [true, false] {
                out.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE });
            }
        };
        match e.event_type {
            vr::event::KEYBOARD_CHAR_INPUT => {
                let typed = e.keyboard_input();
                let mut text = String::new();
                for c in typed.chars() {
                    match c {
                        '\u{8}' | '\u{7f}' => {
                            if !text.is_empty() {
                                out.push(Event::Text(std::mem::take(&mut text)));
                            }
                            key(out, Key::Backspace);
                        }
                        '\n' | '\r' => {
                            if !text.is_empty() {
                                out.push(Event::Text(std::mem::take(&mut text)));
                            }
                            key(out, Key::Enter);
                        }
                        c if c.is_control() => {}
                        c => text.push(c),
                    }
                }
                if !text.is_empty() {
                    out.push(Event::Text(text));
                }
            }
            // Done is the field's Enter (a search searches); either way the keyboard is gone and the field lets go.
            vr::event::KEYBOARD_DONE => {
                key(out, Key::Enter);
                self.open = false;
                self.give_up = true;
            }
            vr::event::KEYBOARD_CLOSED => {
                self.open = false;
                self.give_up = true;
            }
            _ => return false,
        }
        true
    }

    /// The field gives the keyboard up at the next frame: ours was put away.
    pub fn let_go(&mut self) {
        self.give_up = true;
    }

    /// Before a frame: the focus is taken from the field when SteamVR closed its keyboard.
    pub fn before_frame(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.give_up) {
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    /// The tab hid: its keyboard goes with it. Says whether it was open (SteamVR is to close it).
    pub fn hidden(&mut self) -> bool {
        self.give_up = true;
        std::mem::take(&mut self.open)
    }
}

/// What the background's picture is made for: the settings' look, and the glow's mood (the window's while it records).
type Look = (orbiters_core::appearance::AppearanceSettings, Mood);

fn mood(snap: &Snapshot) -> Mood {
    match snap.capture.state {
        CaptureState::Importing => Mood::Importing,
        CaptureState::Recording | CaptureState::Paused | CaptureState::Starting => Mood::Recording,
        _ => Mood::Idle,
    }
}

/// The window's background behind the tab's Home: one still picture of it, made on a thread of its own when the tab shows
/// and its look changed (and once settled), then kept. Until it is there, and when no GPU could make it, the page's ink.
struct Backdrop {
    /// Its pixels, and how many a point: those of what it lies behind.
    px: [u32; 2],
    ppp: f32,
    /// The look of the picture painted, or being made.
    made: Option<Look>,
    /// The look seen last, and since when.
    seen: Option<(Look, Instant)>,
    coming: Option<mpsc::Receiver<anyhow::Result<crate::appearance::Still>>>,
    /// The brightest Home's words lie on over the picture shown (`None`: the glow, or none yet).
    ground: Option<egui::Color32>,
    /// The last picture could not be made, at this time: asked again once [`RETRY`] has gone by (review of nightly.64, R4: a helper that crashed
    /// left the tab without its background until the look changed).
    failed_at: Option<Instant>,
}

/// How long a background that could not be made is not asked for again.
const RETRY: Duration = Duration::from_secs(5);

impl Backdrop {
    fn of(px: [u32; 2], ppp: f32) -> Self {
        Self { px, ppp, made: None, seen: None, coming: None, ground: None, failed_at: None }
    }

    /// Starts the picture for `snap`'s look when it changed and settled.
    fn want(&mut self, snap: &Snapshot, now: Instant) {
        let look = (snap.settings.appearance.clone(), mood(snap));
        match &self.seen {
            Some((seen, _)) if *seen == look => {}
            _ => self.seen = Some((look.clone(), now)),
        }
        let settled = self.seen.as_ref().is_some_and(|(_, since)| now.duration_since(*since) >= SETTLE) || self.made.is_none();
        if self.coming.is_some() || !settled || self.made.as_ref() == Some(&look) || self.failed_at.is_some_and(|at| now.saturating_duration_since(at) < RETRY) {
            return;
        }
        let (to, from) = mpsc::channel();
        let (appearance, mood) = look.clone();
        let (px, ppp) = (self.px, self.ppp);
        let made = std::thread::Builder::new().name("dashboard background".into()).spawn(move || { // i18n: not shown (a thread's name)
            let _ = to.send(crate::ground_helper::still(&appearance, mood, px, ppp));
        });
        if made.is_ok() {
            self.coming = Some(from);
        }
        // Not tried again for this look while it is being made, nor once it is; again a while after it failed ([`Backdrop::take`]).
        self.made = Some(look);
    }

    /// The picture made since the last call.
    fn take(&mut self) -> Option<crate::appearance::Still> {
        let got = self.coming.as_ref()?.try_recv();
        match got {
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                (self.coming, self.made, self.failed_at) = (None, None, Some(Instant::now()));
                None
            }
            Ok(made) => {
                self.coming = None;
                match made {
                    Ok(still) => {
                        self.ground = still.ground;
                        Some(still)
                    }
                    Err(e) => {
                        super::vr_log::line(&format!("dashboard: its background could not be made, it shows the page's ink: {e:#}")); // i18n: not shown (a log's line)
                        (self.made, self.failed_at) = (None, Some(Instant::now()));
                        None
                    }
                }
            }
        }
    }
}

/// The tab: Home, its toasts, SteamVR's keyboard for its fields, the background behind it.
pub struct Tab {
    home: home::State,
    friend_world: Option<Box<pages::world_detail::State>>,
    toasts: toast::Toasts,
    keyboard: Keyboard,
    backdrop: Backdrop,
    /// Each time the tab shows is a visit: Home's entrances play from then.
    visit: u64,
    entered: f64,
    shown: bool,
    /// In a headset on a Mac (`super::headset`), not in SteamVR's dashboard.
    in_headset: bool,
}

impl Default for Tab {
    fn default() -> Self {
        Self::of(PX, PPP)
    }
}

impl Tab {
    /// Home painted on `px` pixels, `ppp` of them a point: the dashboard's ([`Tab::default`]), or the first page of our own Quick Menu
    /// (`super::orbit::launcher`).
    pub fn of(px: [u32; 2], ppp: f32) -> Self {
        Self { home: home::State::in_dashboard(), friend_world: None, toasts: toast::Toasts::default(), keyboard: Keyboard::default(), backdrop: Backdrop::of(px, ppp), visit: 0, entered: 0.0, shown: false, in_headset: false }
    }

    /// The same page in a headset on a Mac.
    pub fn in_headset(self) -> Self {
        Self { in_headset: true, ..self }
    }

    fn opened_there(&self) -> &'static str {
        if self.in_headset { tr(OPENED_ON_MAC) } else { tr(OPENED_ON_DESKTOP) }
    }

    /// Home in the tab (the screenshots and tests stage it).
    pub fn home_mut(&mut self) -> &mut home::State {
        &mut self.home
    }

    /// Releases cached dashboard Home state and backdrop after the tab stays hidden so idle VRAM/RAM stays minimal.
    pub fn evict(&mut self) {
        self.home = home::State::in_dashboard();
        self.friend_world = None;
        self.backdrop = Backdrop::of(self.backdrop.px, self.backdrop.ppp);
        self.shown = false;
    }

    pub fn keyboard_mut(&mut self) -> &mut Keyboard {
        &mut self.keyboard
    }

    /// What `f` draws, in the window's colours over the tab's background.
    pub fn dressed<R>(&self, snap: &Snapshot, f: impl FnOnce() -> R) -> R {
        let ground = self.backdrop.ground;
        let tokens = look::Tokens::of(&crate::appearance::look(&snap.settings.appearance));
        let tokens = ground.map_or(tokens, |g| tokens.over(g));
        theme::in_tokens(&tokens, || theme::with_background(ground.is_some(), f))
    }

    /// A frame of the tab: Home, as the window draws it, in the window's colours over the background's picture.
    pub fn show(&mut self, ui: &mut Ui, snap: &Snapshot, ctl: &Ctl) {
        let ctx = ui.ctx().clone();
        let now = orbiters_ui::anim::time(&ctx);
        if !self.shown {
            self.shown = true;
            self.visit += 1;
            self.entered = now;
        }
        self.keyboard.before_frame(&ctx);
        // The colours the window's pages have over this background (`appearance::follow_in_window`), on this thread alone: the
        // menus around VRChat's in this process keep theirs.
        let tokens = look::Tokens::of(&crate::appearance::look(&snap.settings.appearance));
        let ground = self.backdrop.ground;
        let tokens = ground.map_or(tokens, |g| tokens.over(g));
        let Self { home, friend_world, toasts, visit, entered, in_headset, .. } = self;
        let go = theme::in_tokens(&tokens, || {
            theme::with_background(ground.is_some(), || {
                pages::on_dashboard(*in_headset, || {
                    let mut cx = pages::Cx { ctl, snap, toasts: &mut *toasts, entered: *entered, visit: *visit, windowed: false, gpu: None, top: TOP, go: None };
                    if let Some(world) = friend_world {
                        if world.show(ui, &mut cx, home.launcher_mut()) {
                            let go = cx.go;
                            toasts.show(&ctx);
                            return go;
                        }
                        *friend_world = None;
                    }
                    home::show(ui, &mut cx, home);
                    let go = cx.go;
                    toasts.show(&ctx);
                    go
                })
            })
        });
        if let Some(go) = go {
            self.go(&ctx, ctl, snap, go);
        }
    }

    /// Home sent the person to another page of the window (Settings, Unity projects): it opens there, in the window on the
    /// desktop, and the tab says so. Home stays.
    fn go(&mut self, ctx: &egui::Context, ctl: &Ctl, snap: &Snapshot, go: Go) {
        let page = match go {
            Go::FriendWorld { id, name } => {
                self.friend_world = Some(Box::new(pages::world_detail::State::open(ctx, snap, ctl, &id, &name)));
                return;
            }
            Go::VrchatAccount => "vrchat-account".to_string(),
            Go::Settings(target) => format!("settings:{target}"),
            Go::ExplorerPoints => "settings:account.explorer-points".to_string(),
            Go::Projects => "page:Projects".to_string(),
            Go::FreeSpace => "page:Sessions".to_string(),
            Go::Automation => crate::controller::assistant::AUTOMATION.to_string(),
            // Only the window's Settings, Events and History offer them: the tab shows Home.
            Go::Feedback(_) | Go::Place { .. } | Go::Visit { .. } | Go::Shared { .. } => return,
            Go::Group { card, .. } => format!("group:{}", card.id),
            Go::Conversation(user) => format!("social-user:{user}"),
        };
        ctl.show_page(&page);
        self.toasts.push(ctx, toast::Kind::Info, self.opened_there());
    }

    /// What the frame asked of the computer: a web page opens in the browser on the desktop, a text copied goes to its
    /// clipboard (VRChat pastes from it).
    pub fn platform(&mut self, ctx: &egui::Context, output: &egui::PlatformOutput) {
        use orbiters_n4n0::Clipboard as _;
        for command in &output.commands {
            match command {
                egui::OutputCommand::OpenUrl(open) => match crate::controller::open_url(&open.url) {
                    Ok(()) => self.toasts.push(ctx, toast::Kind::Info, self.opened_there()),
                    Err(e) => self.toasts.push(ctx, toast::Kind::Error, e.to_string()),
                },
                egui::OutputCommand::CopyText(text) => {
                    if let Err(e) = crate::device::WindowsClipboard.copy(text) {
                        self.toasts.push(ctx, toast::Kind::Error, e);
                    }
                }
                _ => {}
            }
        }
    }

    /// After a frame: what SteamVR's keyboard is to do.
    pub fn keyboard_after(&mut self, ctx: &egui::Context) -> Option<KeyboardCall> {
        self.keyboard.follow(ctx.text_edit_focused())
    }

    /// The service's notices, as the window's toasts (only while the tab shows: the window has them too).
    pub fn notices(&mut self, ctx: &egui::Context, notices: Vec<crate::controller::Notice>) {
        use crate::controller::{Notice, NoticeKind};
        if !self.shown {
            return;
        }
        for n in notices {
            match n {
                Notice::Toast { kind, message } => {
                    let kind = match kind {
                        NoticeKind::Info => toast::Kind::Info,
                        NoticeKind::Success => toast::Kind::Success,
                        NoticeKind::Warning => toast::Kind::Warning,
                        NoticeKind::Error => toast::Kind::Error,
                    };
                    self.toasts.push(ctx, kind, message);
                }
                Notice::Retract { messages } => self.toasts.retract(ctx, &messages),
                Notice::SessionSaved { .. } => {}
                Notice::VideoSaved { duration_s, .. } => {
                    self.toasts.push(ctx, toast::Kind::Success, orbiters_i18n::tr!("Video saved ({seconds} s).", seconds = duration_s));
                }
            }
        }
    }

    /// The tab hid (the dashboard closed, another tab chosen): what Home's page holds lets go (the QR code scanner, the
    /// friends a Share to … reads, MENU-13), as when the window leaves Home; shown again, it takes them up again.
    /// Says whether SteamVR's keyboard was open for it (to be closed).
    pub fn hidden(&mut self, ctl: &Ctl) -> bool {
        if !std::mem::take(&mut self.shown) {
            return false;
        }
        self.friend_world = None;
        self.home.left(ctl);
        self.keyboard.hidden()
    }

    /// The background's picture for `snap`'s look, made while the tab shows: `Some` once one is there to paint under the
    /// next frames.
    pub fn backdrop(&mut self, snap: &Snapshot, now: Instant) -> Option<crate::appearance::Still> {
        self.backdrop.want(snap, now);
        self.backdrop.take()
    }

    /// Whether the background's picture is being made (frames will follow it).
    pub fn backdrop_coming(&self) -> bool {
        self.backdrop.coming.is_some()
    }
}

/// The frames Home's threads ask the tab's context for (a picture arrived, YouTube answered): the window's are woken by
/// eframe; the overlay's loop takes them here ([`Repaint::take`]).
#[derive(Default)]
pub struct Repaint {
    at: std::sync::Mutex<Option<Instant>>,
}

impl Repaint {
    /// Follows `ctx`'s requests from now on.
    pub fn of(ctx: &egui::Context) -> std::sync::Arc<Self> {
        let repaint = std::sync::Arc::new(Self::default());
        let to = repaint.clone();
        ctx.set_request_repaint_callback(move |info| {
            let at = Instant::now() + info.delay;
            let mut asked = to.at.locked();
            *asked = Some(asked.map_or(at, |a| a.min(at)));
        });
        repaint
    }

    /// The earliest frame asked for since the last call.
    pub fn take(&self) -> Option<Instant> {
        self.at.locked().take()
    }
}

/// What the tab says when something opened on the desktop (a page of the window, a web page in the browser).
const OPENED_ON_DESKTOP: &str = mark("Opened on your desktop: look at it in SteamVR's Desktop view");

const OPENED_ON_MAC: &str = mark("Opened on your Mac's screen");

/// What the tab is drawn on: its egui context and its picture. Made when it shows, let go of when it stays hidden.
pub struct Surface {
    pub ctx: egui::Context,
    pub repaint: std::sync::Arc<Repaint>,
    pub painter: Software,
}

impl Surface {
    /// Whether the page is looked at now: what plays or loads in it goes by that.
    #[cfg(unix)]
    pub fn in_front(&self, yes: bool) {
        pages::watch::follow_window_as(&self.ctx, Some(yes));
    }

    pub fn new() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let repaint = Repaint::of(&ctx);
        Self { ctx, repaint, painter: super::painter() }
    }

    /// One frame of `tab` at `time`, with what was pressed since the last.
    pub fn run(&self, tab: &mut Tab, snap: &Snapshot, ctl: &Ctl, events: Vec<Event>, time: f64) -> egui::FullOutput {
        let mut input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(pos2(0.0, 0.0), SIZE)), time: Some(time), events, ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(PPP), focused: Some(true), ..Default::default() });
        orbiters_ui::follow(&self.ctx);
        self.ctx.run_ui(input, |ui| tab.show(ui, snap, ctl))
    }

    /// Paints that frame: only what changed ([`Software::damage`] says where).
    pub fn paint(&mut self, full: &mut egui::FullOutput) {
        self.painter.set_textures(&mut full.textures_delta);
        let primitives = self.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
        self.painter.paint(&primitives, full.pixels_per_point, theme::ink_950());
        self.painter.free_textures(&mut full.textures_delta);
    }

    /// When egui wants the next frame (animations, springs; `Duration::MAX`: nothing to repaint).
    pub fn delay(full: &egui::FullOutput) -> Duration {
        full.viewport_output.get(&egui::ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay)
    }
}

#[cfg(test)]
mod tests;
