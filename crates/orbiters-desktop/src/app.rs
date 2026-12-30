//! The window: glow background, frameless title bar, sidebar with a sliding pill, the pages with spring
//! entrances and toasts. The tray service does the work; this only reads its snapshot.

use crate::backend::Ctl;
use crate::controller::{Notice, NoticeKind};
use crate::ipc::UpdateAction;
use crate::pages::{self, Page, TITLE_H};
use crate::state::{AccountState, CaptureState, Snapshot, UpdateState};
use egui::{pos2, vec2, Align2, CursorIcon, Id, Rect, ResizeDirection, Sense, Ui, Vec2, ViewportCommand};
use orbiters_core::app_log::OrLog as _;
use orbiters_i18n::{tr, tr_n};
use orbiters_ui::anim::{self, Spring};
use orbiters_ui::glow::Mood;
use orbiters_ui::theme::{self, weight, Txt};
use orbiters_ui::{icons, n4n0_logo, toast, widgets};
use std::sync::Arc;

const SIDEBAR_W: f32 = 232.0;
/// The window's first frames are drawn at rest (batch 1230, no splash): the page it opens on as it is, nothing entering.
/// At least this many, and every one within [`OPENING_FOR`] of the first (what shows a frame or two later, a card over
/// the page, is there as it is too).
const OPENING_FRAMES: u8 = 2;
/// Between Settings' name and where in it, in what a window leaves for the next one.
const IN_SETTINGS: char = '>';
/// How long after the window's first frame what first shows is drawn at rest (seconds): less than a person takes to act.
const OPENING_FOR: f64 = 0.15;
/// How long the window's first frame waits at most for what its page shows (`App::ready_first_page`): the window is not
/// on screen yet, and its page is drawn from the lists the last run kept rather than from nothing.
const FIRST_PAGE_WAIT: std::time::Duration = std::time::Duration::from_millis(250);
/// How long, once its page is ready, the first frame still waits for the background alone: compiled for the first time
/// (a first run, new graphics drivers) it takes far longer, and then fades in when it comes (`Wallpaper::not_drawn_yet`).
const FIRST_BACKGROUND_WAIT: std::time::Duration = std::time::Duration::from_millis(30);

/// Whether the window's first frame is drawn now (`App::ready_first_page`): its page and background ready, or its page ready
/// for [`FIRST_BACKGROUND_WAIT`], or [`FIRST_PAGE_WAIT`] over.
fn first_frame_now(page: bool, background: bool, page_ready_for: Option<std::time::Duration>, waited: std::time::Duration) -> bool {
    (page && (background || page_ready_for.is_some_and(|d| d >= FIRST_BACKGROUND_WAIT))) || waited >= FIRST_PAGE_WAIT
}

pub struct App {
    ctl: Ctl,
    /// The window's own handle on Windows (0 offscreen), and whether it is kept out of screen captures now: while a first-person
    /// video with N4N0's panels records the game's part of the screen, this window is not one of those panels (batch 1214).
    hwnd: isize,
    /// Where the window is as the person leaves it, kept for the next window (batch 1228 N5).
    place: crate::window_place::Tracker,
    /// When the place was last written.
    place_written: Option<std::time::Instant>,
    out_of_captures: bool,
    /// False offscreen (screenshots): no window commands.
    windowed: bool,
    see_through: crate::see_through::Follow,
    reopening: crate::see_through::Reopening,
    /// The window before this one was full screen: this one goes so once it shows.
    full_screen_due: bool,
    gpu: Option<crate::gpu::Handles>,
    /// Whether the window's GPU device was lost (batch 1209): the window then starts again on its page.
    gpu_loss: Option<crate::gpu::Loss>,
    /// The page last said to [`crate::window_up`].
    page_said: Option<(Page, pages::settings_registry::Group)>,
    page: Page,
    page_since: f64,
    /// Unified off-page dwell and background/in-VR cache shedding (`pages::lifecycle`).
    cache_tracker: pages::lifecycle::CacheTracker,
    visit: u64,
    /// The window's first frames still to draw at rest ([`OPENING_FRAMES`]), and the visit they opened on: its entrances
    /// are over before they begin (the window shows its page as it is, with no splash before it: owner, 2026-12-20).
    opening_frames: u8,
    opening_visit: Option<u64>,
    /// When the first of them was drawn ([`OPENING_FOR`]).
    opening_at: Option<f64>,
    /// The window's first frame is still to wait for what its page shows (`App::ready_first_page`): only a window's.
    first_page_waits: bool,
    /// The background's scene could be drawn once: until then it comes in once it can (`Wallpaper::not_drawn_yet`).
    background_drawable: bool,
    toasts: toast::Toasts,
    /// The avatar gun card's picture of the avatar (`crate::avatar_gun_ui`), made at its first card.
    gun_pictures: Option<crate::worlds::Pictures>,
    /// "Sign in" to VRChat, grown out of the button pressed, on any page (batch 1260).
    vrchat_sign_in: pages::vrchat_sign_in::Window,
    /// The title bar's Explorer points, grown into their window.
    explorer_window: pages::launcher::explorer_window::Window,
    friend_world: Option<Box<pages::world_detail::State>>,
    home: pages::home::State,
    capture: pages::capture::State,
    projects: pages::projects::State,
    sessions: pages::sessions::State,
    /// History (batch 1216): the worlds visited and the videos played, by day; it holds both parts' states.
    history: pages::history::State,
    events: pages::events::State,
    /// The Automation tab (batch 1215).
    automation: pages::automation::State,
    settings: pages::settings::State,
    /// Social (batch 1201 D): its conversation, what is typed; the friends list beside it is Home's.
    social: pages::social::State,
    /// N4N0's bar in the title strip and the chat it grows into (REQUEST21 3).
    chat: crate::chat_bar::ChatBar,
    /// The mark in the sidebar, and the grid of its animations a press on it opens (batch 1261).
    logo: n4n0_logo::Player,
    logo_menu: pages::logo_menu::LogoMenu,
    /// Its opening waits: the window's first frames, drawn at rest and perhaps not on screen yet.
    logo_waits: bool,
    /// What lies behind the pages.
    wallpaper: crate::appearance::Wallpaper,
    /// The page (and Home's feature) last told to the usage statistics.
    usage_here: Option<(Page, Option<orbiters_n4n0_core::menu::Page>)>,
    /// The usage statistics' notice was closed here (the service's settings say so a moment later).
    usage_told: bool,
    /// The diagnostics reports' notice was answered here (the service's settings say so a moment later).
    diagnostics_told: bool,
    /// What's new (batch 1216 [6]): the dialog up, and whether this window already opened it by itself (once a window).
    whats_new: Option<pages::whats_new::WhatsNew>,
    whats_new_at_start: bool,
    /// Minimised for long while VRChat runs: the countdown to closing to the tray (`crate::window_rest`), on its clock.
    #[cfg(target_os = "macos")]
    cover: crate::mac_cover::Cover,
    #[cfg(target_os = "macos")]
    interrupted_videos: Vec<Notice>,
    /// What was last told of the service's state that the window shows.
    #[cfg(target_os = "macos")]
    told: Option<Told>,
    rest: crate::window_rest::Rest,
    rest_clock: std::time::Instant,
    /// True while the window is minimized or has an active rest offer, so non-minimized frames skip Win32 shell RPC (`SHQueryUserNotificationState`) and `idle_facts` scans completely.
    rest_tracking: bool,
    /// Last wall-clock time and window context passed to `cache_tracker.tick`, throttling steady-state dwell polling during 60fps scroll/animation.
    last_cache_tick: Option<std::time::Instant>,
    last_cache_state: Option<(Page, u64, bool, bool, bool)>,
    #[cfg(windows)]
    rest_card: crate::window_rest::card::Card,
    /// "Restart N4N0?" while it would interrupt something (`crate::restart_ask`).
    restart_ask: Option<crate::restart_ask::Ask>,
    /// The service asked this window to close (quit, an update): it closes whatever is open (ST04's question is the
    /// person's closes only).
    closing_by_service: bool,
    /// Measures the window's own frame work time, for the graphs of what N4N0 costs (`crate::perf::recorder`).
    live_meter: crate::perf::live::LiveMeter,
    /// Cached `Arc<Settings>` last applied to language/environment/picture-cap hooks (skips redundant per-frame checks).
    last_settings_arc: Option<Arc<orbiters_core::settings::Settings>>,
    /// Cached `(window_shown && !minimized, vrchat_busy)` last sent to `studio_player::conditions`.
    last_studio_cond: Option<(bool, bool)>,
    /// The window had the person's attention at the last look.
    was_focused: bool,
    /// Cached title-bar subtitle `(kind, raw, "·  raw")` to avoid per-frame `String` allocations.
    cached_subtitle: (u8, String, String),
    /// Cached sidebar version string `(development, lang, raw_version, formatted)` to avoid per-frame `format!`.
    cached_version: Option<(bool, orbiters_i18n::Language, String, String)>,
    /// Cached sidebar OSC port label `(lang, port, formatted)` to avoid per-frame `tr!`.
    cached_osc: Option<(orbiters_i18n::Language, u16, String)>,
    /// Last: dropped after every other part of the window.
    _saved: crate::ipc::Saved,
}

/// How long an inactive page keeps its decoded textures and 3D views before releasing them ([`pages::lifecycle::UNSEEN_FOR`]).
pub const UNSEEN_FOR: std::time::Duration = pages::lifecycle::UNSEEN_FOR;

/// A Mac window's three buttons, in macOS's own colours, and the room they take at the title bar's left.
const MAC_CLOSE: egui::Color32 = egui::Color32::from_rgb(0xff, 0x5f, 0x57);
const MAC_MINIMIZE: egui::Color32 = egui::Color32::from_rgb(0xfe, 0xbc, 0x2e);
const MAC_FULL_SCREEN: egui::Color32 = egui::Color32::from_rgb(0x28, 0xc8, 0x40);
const MAC_BUTTONS_W: f32 = 82.0;

impl App {
    /// The window of the window process.
    pub fn new(cc: &eframe::CreationContext<'_>, ctl: Ctl) -> Self {
        orbiters_core::start_trace::stage("app");
        orbiters_ui::install(&cc.egui_ctx);
        orbiters_core::start_trace::stage("fonts");
        if let Some(rs) = &cc.wgpu_render_state {
            crate::gpu::report_errors(&rs.device);
            orbiters_ui::install_wgpu(&rs.device, rs.target_format, 1, &mut rs.renderer.write().callback_resources);
        }
        crate::gpu::say_what_was_compiled();
        orbiters_core::start_trace::stage("pipelines");
        ctl.attach(&cc.egui_ctx);
        pages::wake_when_work_ends(&cc.egui_ctx);
        #[cfg(windows)]
        round_corners(cc);
        #[cfg(windows)]
        crisp_window_icons(cc);
        if let Some(gate) = ctl.window_gate() {
            gate.attach(win32_hwnd(cc), &cc.egui_ctx);
        }
        #[cfg(target_os = "macos")]
        crate::mac::install_window_menu(ctl.clone());
        #[cfg(target_os = "macos")]
        crate::mac_cover::watch(&cc.egui_ctx);
        let mut app = Self::offline(ctl);
        app.windowed = true;
        app.hwnd = win32_hwnd(cc);
        crate::window_up::is(app.hwnd);
        if crate::window_up::test_word("start") {
            crate::children::hang_here();
        }
        // Where the person left it, before it first shows (batch 1228 N5); the first start ever opens as it always did.
        #[cfg(windows)]
        {
            let placed = crate::window_place::load().and_then(|p| crate::window_place::fit(&p, &crate::window_place::win::screens()));
            if let Some(p) = placed.as_ref().filter(|_| !crate::window::on_its_ground()) {
                crate::window_place::win::put(app.hwnd, p);
            }
            app.place = crate::window_place::Tracker::from(placed);
        }
        #[cfg(not(windows))]
        {
            app.place = crate::window_place::Tracker::from(crate::window_place::load());
            #[cfg(target_os = "macos")]
            crate::window_place::mac::is(cc);
        }
        app.gpu = cc.wgpu_render_state.as_ref().map(crate::gpu::Handles::of_window);
        app.gpu_loss = cc.wgpu_render_state.as_ref().map(|rs| crate::gpu::Loss::of_window(rs, &cc.egui_ctx));
        crate::cleared_memory::after_a_new_device();
        crate::perf::held::watch("window");
        app.opening_frames = OPENING_FRAMES;
        app.logo.open();
        app.first_page_waits = true;
        // The background's pipelines, made on their thread from now: the first frame waits for them (`ready_first_page`).
        app.background_ahead(&cc.egui_ctx, &app.ctl.view());
        // Closed to the tray to save memory: back on the page it was on.
        if let Some(name) = crate::window_rest::resume::take() {
            let (page, full) = crate::window_rest::resume::page_of(&name);
            app.come_back(page);
            app.full_screen_due = full;
        }
        // A developer's timing of the thumbnail studio (pages/projects/photoshoot/dev_click.rs): its page first.
        if std::env::var_os("ORBITERS_STUDIO_CLICK").is_some() {
            app.go_named("Projects", 0.0); // i18n: not shown (a page's name inside the program)
        }
        orbiters_core::start_trace::stage("app made"); // i18n: not shown (the start trace)
        app
    }

    /// An app without a window (screenshots).
    pub fn offline(ctl: Ctl) -> Self {
        Self {
            ctl,
            hwnd: 0,
            place: Default::default(),
            place_written: None,
            out_of_captures: false,
            windowed: false,
            see_through: Default::default(),
            full_screen_due: false,
            reopening: Default::default(),
            gpu: None,
            gpu_loss: None,
            page_said: None,
            page: Page::Home,
            page_since: 0.0,
            cache_tracker: pages::lifecycle::CacheTracker::default(),
            visit: 0,
            opening_frames: 0,
            opening_visit: None,
            opening_at: None,
            first_page_waits: false,
            background_drawable: false,
            toasts: toast::Toasts::default(),
            gun_pictures: None,
            vrchat_sign_in: Default::default(),
            explorer_window: Default::default(),
            friend_world: None,
            home: Default::default(),
            capture: Default::default(),
            projects: Default::default(),
            sessions: Default::default(),
            history: Default::default(),
            events: Default::default(),
            automation: Default::default(),
            settings: Default::default(),
            social: Default::default(),
            chat: Default::default(),
            logo: Default::default(),
            logo_menu: Default::default(),
            logo_waits: false,
            wallpaper: Default::default(),
            usage_here: None,
            usage_told: false,
            diagnostics_told: false,
            whats_new: None,
            whats_new_at_start: false,
            #[cfg(target_os = "macos")]
            cover: Default::default(),
            #[cfg(target_os = "macos")]
            interrupted_videos: Vec::new(),
            #[cfg(target_os = "macos")]
            told: None,
            rest: Default::default(),
            rest_clock: std::time::Instant::now(),
            rest_tracking: false,
            last_cache_tick: None,
            last_cache_state: None,
            #[cfg(windows)]
            rest_card: Default::default(),
            restart_ask: None,
            closing_by_service: false,
            live_meter: crate::perf::live::LiveMeter::new(std::time::Instant::now()),
            last_settings_arc: None,
            last_studio_cond: None,
            was_focused: true,
            cached_subtitle: (0, String::new(), String::new()),
            cached_version: None,
            cached_osc: None,
            _saved: crate::ipc::Saved,
        }
    }

    /// Draws its next frames as the window's first are (at rest), as [`App::new`] does: for an app without a window.
    #[cfg(test)]
    pub fn open_at_rest(&mut self) {
        self.opening_frames = OPENING_FRAMES;
        self.logo.open();
    }

    /// When the page shown was entered, for its entrances: long before, on the visit the window opened on.
    fn entered(&self) -> f64 {
        if self.opening_visit == Some(self.visit) { self.page_since - 60.0 } else { self.page_since }
    }

    pub fn set_page(&mut self, page: Page, now: f64) {
        self.friend_world = None;
        if self.page == Page::Settings && page != Page::Settings {
            self.settings.stop_mic_test();
        }
        if self.page == Page::History && page != Page::History {
            self.history.leave_shared();
        }
        if self.page == Page::Social && page != Page::Social {
            self.social.leave(&self.ctl);
        }
        if self.page == Page::Home && page != Page::Home {
            self.home.left(&self.ctl);
        }
        // Home again while a feature's page shows: back to Home itself.
        if page == Page::Home && self.page == Page::Home {
            self.home.back_home();
        }
        if page != self.page || self.visit == 0 {
            self.page = page;
            self.page_since = now;
            self.visit += 1;
            // Where the VRChat sign-in, what N4N0 does from the account and the add-on show: what Orbiters said no to is asked again.
            if matches!(page, Page::Home | Page::Social | Page::Settings) {
                self.ctl.features_page_opened();
            }
        }
    }

    /// Unified off-page dwell eviction and hidden/in-VR background shedding (`pages::lifecycle::CacheTracker`).
    /// Runs on wall-clock `now` so a minimized or occluded window still sheds GPU/RAM cleanly.
    fn let_go_of_unseen(&mut self, ctx: &egui::Context, now: std::time::Instant) -> pages::lifecycle::Reclaimed {
        let snap = self.ctl.view();
        let (focused, minimized, vp_visible) = ctx.input(|i| {
            (
                i.viewport().focused.unwrap_or(true),
                i.viewport().minimized == Some(true),
                i.viewport().visible() != Some(false),
            )
        });
        let window_shown = crate::win_cover::is_shown(ctx) && vp_visible;
        if minimized || self.page != Page::Home {
            self.home.character_mut().no_door(&self.ctl);
        }
        self.let_go_of_unseen_with(ctx, now, &snap, focused, minimized, window_shown)
    }

    fn let_go_of_unseen_with(
        &mut self,
        ctx: &egui::Context,
        now: std::time::Instant,
        snap: &Snapshot,
        focused: bool,
        minimized: bool,
        window_shown: bool,
    ) -> pages::lifecycle::Reclaimed {
        let subpage_key = match self.page {
            Page::Home => self.home.subpage_key(),
            Page::Settings => u64::from(self.settings.in_appearance()),
            _ => 0,
        };
        let state_key = (self.page, subpage_key, minimized, window_shown, focused);
        let state_changed = self.last_cache_state != Some(state_key);
        let due = self.last_cache_tick.is_none_or(|t| now.saturating_duration_since(t) >= std::time::Duration::from_millis(250));
        if !state_changed && !due && !self.cache_tracker.has_pending_prune() {
            self.cache_tracker.keep_waiting(ctx, now);
            return pages::lifecycle::Reclaimed::default();
        }
        self.last_cache_state = Some(state_key);
        self.last_cache_tick = Some(now);
        let now_ms = crate::controller::unix_ms();
        let gun_active = snap.vrchat_link.offer.is_some()
            || snap.avatar_gun.card.as_ref().is_some_and(|c| c.up(now_ms))
            || snap.social_notice.group_photo.as_ref().is_some_and(|c| c.up(now_ms))
            || snap.social_notice.want_to_play.as_ref().is_some_and(|c| c.up(now_ms));
        let foreground_held = self.modal_up(ctx)
            || self.home.holds()
            || self.sessions.holds()
            || self.history.holds()
            || self.events.holds()
            || self.projects.holds();
        let win = pages::lifecycle::WindowContext {
            page: self.page,
            subpage_key,
            in_appearance: self.settings.in_appearance(),
            minimized,
            window_shown,
            focused,
            vr_active: snap.vrchat.running || snap.steamvr.running,
            foreground_held,
        };
        let mut pages = pages::lifecycle::Pages {
            home: &mut self.home,
            projects: &mut self.projects,
            sessions: &mut self.sessions,
            history: &mut self.history,
            events: &mut self.events,
            settings: &mut self.settings,
            gun_pictures: &mut self.gun_pictures,
            gun_active,
        };
        self.cache_tracker.tick(ctx, now, win, &mut pages, self.gpu.as_ref())
    }

    /// The GPU of an offscreen renderer (screenshots).
    pub fn set_gpu(&mut self, gpu: crate::gpu::Handles) {
        self.gpu = Some(gpu);
    }

    /// The page shown.
    pub fn shown_page(&self) -> Page {
        self.page
    }

    /// N4N0's bar and chat (REQUEST21 3).
    pub fn chat(&self) -> &crate::chat_bar::ChatBar {
        &self.chat
    }

    pub fn chat_mut(&mut self) -> &mut crate::chat_bar::ChatBar {
        &mut self.chat
    }

    /// Photos & captures with its capture element open on `part`: where every link of the Capture tab leads now
    /// (REQUEST21 5). Back on its gallery first (a capture's files, an open detail or viewer are left).
    pub fn open_capture(&mut self, part: pages::capture::Part, now: f64) {
        self.set_page(Page::Sessions, now);
        self.sessions.to_gallery();
        self.capture.reveal(part);
    }

    /// The page a name says (a window closed to the tray on it, N4N0's assistant): the Capture tab's old name opens
    /// Photos & captures on its capture element. Whether the name was one.
    fn go_named(&mut self, name: &str, now: f64) -> bool {
        if name == CAPTURE_PAGE {
            self.open_capture(pages::capture::Part::Actions, now);
            return true;
        }
        if name == GROUPS_SECTION {
            self.set_page(Page::Home, now);
            self.home_mut().open_groups();
            return true;
        }
        // Batch 1216: Visited worlds and Video history are History's filters now; their names (a window closed to the tray on
        // them, the assistant's app_worlds and app_videos) open History on that filter.
        if let Some(filter) = old_history_page(name) {
            self.set_page(Page::History, now);
            self.history.set_filter(filter);
            return true;
        }
        match page_named(name) {
            Some(page) => {
                self.set_page(page, now);
                true
            }
            None => false,
        }
    }

    /// What a card under one of N4N0's answers asked (batch 1129 I): the page it goes by, as its other ways there do.
    fn chat_handoff(&mut self, ctx: &egui::Context, handoff: crate::chat_bar::Handoff, now: f64) {
        use crate::chat_bar::Handoff;
        match handoff {
            Handoff::Place { world_id, instance, name, new } => {
                self.set_page(Page::Home, now);
                self.home.choose_place(world_id, instance, name, new);
            }
            Handoff::Profile => {
                self.set_page(Page::Home, now);
                self.home.back_home();
            }
            Handoff::Capture { dir, share: false } => {
                // As a capture turning on a sheet opens here ("session:").
                self.set_page(Page::Sessions, now);
                let middle = ctx.content_rect().center();
                self.sessions.open_session(ctx, dir, Rect::from_center_size(middle, vec2(300.0, 200.0)));
            }
            Handoff::Capture { dir, share: true } => {
                // As "Share to …" beside VRChat's camera opens here ("share-to:").
                let server = if self.ctl.view().settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
                if let Some(entry) = crate::controller::shares::session_entry(&dir, server) {
                    self.set_page(Page::Sessions, now);
                    self.sessions.gallery_mut().open_share_to(ctx, entry);
                }
            }
            Handoff::Picture { path, ask } => {
                self.set_page(Page::Sessions, now);
                self.sessions.gallery_mut().ask_picture(&path, ask, now);
            }
            Handoff::Project { path, unity } => {
                self.set_page(Page::Projects, now);
                self.projects.open_from_n4n0(ctx, path, unity);
            }
            Handoff::WorldPage { id } => {
                self.set_page(Page::History, now);
                self.history.ask_world(&id);
            }
            Handoff::Told(text) => self.toasts.push(ctx, toast::Kind::Info, text),
        }
    }

    /// Switches to Photos & captures (if not already there), refreshes if needed, scrolls to `path`, and highlights it.
    pub(crate) fn focus_recorded_video(&mut self, ctx: &egui::Context, path: &std::path::Path, now: f64) {
        if self.page != Page::Sessions {
            self.set_page(Page::Sessions, now);
        }
        self.sessions.focus_video(path, now);
        ctx.request_repaint();
    }

    /// The capture element of Photos & captures (screenshots stage it).
    pub fn capture_mut(&mut self) -> &mut pages::capture::State {
        &mut self.capture
    }

    /// Settings, on a setting (its registry id, `account.vrchat`) or a sub-tab (`vr`): the sub-tab shows, the setting comes
    /// into view and is lit (`pages::settings::State::open`). An unknown name opens Settings as it was.
    pub fn open_settings(&mut self, target: &str, now: f64) {
        self.set_page(Page::Settings, now);
        self.settings.open(target, now);
    }

    pub fn settings_mut(&mut self) -> &mut pages::settings::State {
        &mut self.settings
    }

    /// The N4N0 tab's cards, in Settings › N4N0 companion (the avatar gun's picker).
    pub fn n4n0_mut(&mut self) -> &mut pages::n4n0::State {
        self.settings.n4n0_mut()
    }

    pub fn social_mut(&mut self) -> &mut pages::social::State {
        &mut self.social
    }

    /// The Automation tab's state (screenshots stage its dialog).
    pub fn automation_mut(&mut self) -> &mut pages::automation::State {
        &mut self.automation
    }

    pub fn home_mut(&mut self) -> &mut pages::home::State {
        &mut self.home
    }

    pub fn sessions_mut(&mut self) -> &mut pages::sessions::State {
        &mut self.sessions
    }

    /// History's worlds part (its world pages, their shares).
    pub fn worlds_mut(&mut self) -> &mut pages::worlds::State {
        &mut self.history.worlds
    }

    /// Stages the dedicated desktop World view on a deterministic fixture (screenshots and tests).
    pub fn open_friend_world_fixture(&mut self, ctx: &egui::Context, fixture: pages::world_detail::Fixture) {
        self.friend_world = Some(Box::new(pages::world_detail::State::staged(ctx, &self.ctl, fixture)));
    }

    pub fn history_mut(&mut self) -> &mut pages::history::State {
        &mut self.history
    }

    pub fn events_mut(&mut self) -> &mut pages::events::State {
        &mut self.events
    }

    /// History's videos part (the videos' history, the bookmark lists).
    pub fn videos_mut(&mut self) -> &mut pages::videos::State {
        &mut self.history.videos
    }

    pub fn projects_mut(&mut self) -> &mut pages::projects::State {
        &mut self.projects
    }

    /// Screenshots: the sign-in to VRChat grown out of a button.
    pub fn vrchat_sign_in_mut(&mut self) -> &mut pages::vrchat_sign_in::Window {
        &mut self.vrchat_sign_in
    }

    /// Screenshots: the mark's opening plays, as in a window just opened.
    pub fn open_logo(&mut self) {
        self.logo.open();
    }

    /// Screenshots: the window of the title bar's Explorer points.
    pub fn explorer_window_mut(&mut self) -> &mut pages::launcher::explorer_window::Window {
        &mut self.explorer_window
    }

    pub(crate) fn stage_vrchat_login(&mut self) {
        self.settings.stage_vrchat(true);
    }

    /// The web pages the frame asked for (`Context::open_url`) open in the browser. The window's own library has that part
    /// left out and drops them without a word, so a link in someone's profile did nothing; the overlay has its own (`tab.rs`).
    fn open_links(&mut self, ctx: &egui::Context) {
        for url in links_asked(ctx) {
            if let Err(e) = crate::controller::open_url(&url) {
                self.toasts.push(ctx, toast::Kind::Error, e.to_string());
            }
        }
    }

    pub fn toasts_mut(&mut self) -> &mut toast::Toasts {
        &mut self.toasts
    }

    /// Whether the page still reads something it will show (a list, pictures): screenshots wait for it.
    pub fn page_busy(&self) -> bool {
        match self.page {
            Page::Sessions => self.sessions.busy(),
            Page::History => self.history.busy(),
            Page::Events => self.events.busy(),
            Page::Projects => self.projects.busy(),
            _ => false,
        }
    }

    #[cfg(target_os = "macos")]
    fn notices_for_focus(&mut self, mut notices: Vec<Notice>, focused: bool) -> Vec<Notice> {
        if focused {
            notices.append(&mut self.interrupted_videos);
        } else {
            self.interrupted_videos.extend(notices.extract_if(.., |notice| matches!(notice, Notice::VideoSaved { interrupted: true, .. })));
        }
        notices
    }

    /// Notices from the controller become toasts.
    fn drain_notices(&mut self, ctx: &egui::Context) {
        let notices = self.ctl.take_notices();
        #[cfg(target_os = "macos")]
        let notices = self.notices_for_focus(notices, !self.windowed || ctx.input(|input| input.viewport().focused.unwrap_or(true)));
        for n in notices {
            // Shown at once, however the window is held (mac_cover.rs).
            #[cfg(target_os = "macos")]
            {
                self.cover.wake();
                ctx.request_repaint();
            }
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
                Notice::SessionSaved { reason, frames, keyframes, depth_frames } => {
                    // A part the recording goes on after (a new world, a new resolution) is no end to tell of.
                    if reason != "restarted" && reason != "resized" {
                        self.toasts.push(
                            ctx,
                            toast::Kind::Success,
                            tr!(
                                "Session saved: {frames} frames, {keyframes} keyframes, {depth_frames} depth frames.",
                                frames = orbiters_ui::format::integer(frames as f64),
                                keyframes = keyframes,
                                depth_frames = depth_frames
                            ),
                        );
                    }
                }
                Notice::VideoSaved { path, duration_s, interrupted } => {
                    let msg = if interrupted {
                        tr!("Recording ended early. Saved {seconds} s of video.", seconds = duration_s)
                    } else {
                        tr!("Video saved ({seconds} s).", seconds = duration_s)
                    };
                    let reveal_path = path.clone();
                    let focus_path = path;
                    let focus_ctx = ctx.clone();
                    self.toasts.push_action(ctx, toast::Kind::Success, msg, tr("Open folder"), move || {
                        crate::pages::editor::files::reveal(&reveal_path).or_log("could not open recording folder");
                        request_focus_recorded_video(&focus_ctx, focus_path.clone());
                    });
                }
            }
        }
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let snap = self.ctl.view();
        self.draw_with_snap(ui, &snap);
    }

    fn draw_with_snap(&mut self, ui: &mut Ui, snap: &Arc<Snapshot>) {
        let ctx = ui.ctx().clone();
        let optimized = snap.settings.orbit.rendering.is_optimized();
        let was_optimized = orbiters_ui::is_optimized();
        orbiters_ui::set_optimized(optimized);
        if optimized && !was_optimized {
            self.wallpaper.release_picture_texture();
            if let Some(gpu) = self.gpu.as_ref() {
                let mut r = gpu.textures.write();
                orbiters_ui::blur::shed_all(&mut r.callback_resources);
                orbiters_ui::background::shed_all(&mut r.callback_resources);
            }
        }
        let _galley_frame = widgets::enter_frame(&ctx);
        let settings_arc = snap.settings.arc();
        if !self.last_settings_arc.as_ref().is_some_and(|a| Arc::ptr_eq(a, &settings_arc)) {
            crate::language::follow(&settings_arc);
            // This process reads Orbiters too (the Map explorer's public pages): from the environment the service uses,
            // production included (else Unity's switch would decide).
            crate::controller::follow_environment(settings_arc.development);
            let pic_cap_mb = if settings_arc.orbit.rendering.is_optimized() {
                settings_arc.vrchat_pictures_mb.clamp(16, 24)
            } else {
                settings_arc.vrchat_pictures_mb.max(16)
            };
            crate::worlds::profile_pictures::set_cap(u64::from(pic_cap_mb) << 20);
            self.last_settings_arc = Some(settings_arc);
        }
        {
            let woken = ctx.clone();
            crate::appearance::follow_looks(&snap.settings);
            let through = crate::see_through::is_made() && crate::see_through::wanted(&snap.settings);
            orbiters_ui::see_through::set(through.then(|| crate::see_through::ground(&snap.settings.appearance)));
            if optimized {
                crate::appearance::follow_in_plain_window(&snap.settings, move || woken.request_repaint());
            } else {
                crate::appearance::follow_in_window(&snap.settings, &mut self.wallpaper, move || woken.request_repaint());
            }
        }
        self.follow_size(&ctx, snap.settings.appearance.size.zoom());
        orbiters_ui::follow(&ctx);
        let now = anim::time(&ctx);
        if self.visit == 0 {
            self.set_page(self.page, now);
        }
        // A background whose pipelines were not there for the first frame (their first making, without the compiled
        // shaders kept) comes in once they are, rather than all at once over the page.
        if !self.background_drawable {
            if self.background_ahead(&ctx, snap) {
                self.background_drawable = true;
            } else {
                self.wallpaper.not_drawn_yet(now);
            }
        }
        // The window's first frames: its page as it is, at rest (`OPENING_FRAMES`, `OPENING_FOR`).
        let opening = self.opening_frames > 0 || self.opening_at.is_some_and(|at| now - at < OPENING_FOR);
        anim::set_at_rest(&ctx, opening);
        if self.opening_frames > 0 {
            // The very first pass lays out what has its own layer (a card over the page): egui measures a new area unseen,
            // and the frame is drawn again with it in place, before anything is shown.
            if self.opening_at.is_none() {
                ctx.request_discard("the window's first frame: its layers laid out"); // i18n: not shown (egui's reason)
            }
            self.opening_frames -= 1;
            self.opening_visit.get_or_insert(self.visit);
            self.opening_at.get_or_insert(now);
        }
        let (focused, minimized, vp_visible) = ctx.input(|i| {
            (
                i.viewport().focused.unwrap_or(true),
                i.viewport().minimized == Some(true),
                i.viewport().visible() != Some(false),
            )
        });
        let visible_now = crate::win_cover::is_shown(&ctx) && vp_visible && !minimized;
        self.logo_waits = opening || !visible_now;
        if opening && self.logo.is_playing() {
            ctx.request_repaint();
        }
        anim::set_live(&ctx, focused && visible_now && !snap.settings.reduce_motion);

        let full = ui.max_rect();
        // Too small to lay out. (Not how a minimized window is known: no frame is drawn for one at all, only the logic
        // runs, where the pages' watches are told: `pages::watch::follow_window`.)
        if full.width() < 640.0 || full.height() < 400.0 {
            return;
        }
        if orbiters_ui::retro::on() {
            // The retro theme's ground: no background, no glow, and the picture of the person's own given back.
            self.wallpaper.release_picture_texture();
            orbiters_ui::retro::ground(ui.painter(), full);
        } else if optimized {
            // Optimized: a plain background, no shader passes, no glow, no picture.
            ui.painter().rect_filled(full, 0.0, theme::ink_950());
        } else if let Some(ground) = orbiters_ui::see_through::now() {
            // The desktop, under the least dark words can be read on: the window is cleared to nothing.
            self.wallpaper.release_picture_texture();
            ui.painter().rect_filled(full, 0.0, ground.tint());
            if let Some(gpu) = self.gpu.as_ref() {
                orbiters_ui::surface::set_textures(&ctx, &gpu.textures);
            }
        } else {
            let mood = match snap.capture.state {
                CaptureState::Importing => Mood::Importing,
                CaptureState::Recording | CaptureState::Paused | CaptureState::Starting => Mood::Recording,
                _ => Mood::Idle,
            };
            if self.wallpaper.covers(&snap.settings.appearance) {
                // Nothing of the glow would be seen; a custom picture sits over ink_950 while animated scenes composite
                // opaquely over ink_950 directly (no redundant full-window blended rect_filled pass).
                if snap.settings.appearance.background == orbiters_core::appearance::Background::Picture {
                    ui.painter().rect_filled(full, 0.0, theme::ink_950());
                }
            } else {
                orbiters_ui::background::paint_glow(ui.painter(), full, mood);
            }
            self.paint_background(ui, &snap, full, focused);
            if let Some(gpu) = self.gpu.as_ref() {
                orbiters_ui::surface::set_textures(&ctx, &gpu.textures);
            }
            orbiters_ui::surface::ground(ui.painter(), full);
        }
        orbiters_ui::surroundings::mark(ui.painter(), full);
        if let Some(gpu) = self.gpu.as_ref() {
            let pages::home::still_line::Moves { still, paused, sparing } = pages::home::still_line::moves(&snap, &pages::home::still_line::facts(&ctx, &snap), visible_now, crate::power::now().0);
            crate::home_character::view::tell(&ctx, crate::home_character::view::Window { gpu: gpu.clone(), still, paused, sparing });
        }

        let title = Rect::from_min_size(full.min, vec2(full.width(), TITLE_H));
        let body = Rect::from_min_max(pos2(full.left(), full.top() + TITLE_H), full.max);
        // The shortcut to N4N0's bar, Esc, and the keys of the page while the bar or the chat has the keyboard.
        {
            // What Unity projects' first visit shows at once, read now that the first page is drawn (not beside it).
            self.projects.warm();
            let modal = self.modal_up(&ctx);
            self.chat.before_page(&ctx, &snap, modal);
        }
        if self.page == Page::Home && self.friend_world.is_none() {
            // The avatar worn, on Home: under the side menu's words and the page's cards.
            let page = Rect::from_min_max(pos2(body.left() + SIDEBAR_W, full.top()), body.max);
            self.home.stand(ui, &snap, &self.ctl, full, page, self.visit);
            let worn = self.home.character_mut();
            // (Pictures of the pages, and tests, look for nothing on this computer.)
            let real = !cfg!(test) && !crate::home_character::view::is_at_once(&ctx);
            let look = self.projects.look_for_worn(&ctx, worn.nowhere().filter(|_| real), ctx.input(|i| i.viewport().focused.unwrap_or(true)));
            worn.looking = look == pages::projects::Look::Going;
            if look == pages::projects::Look::News {
                worn.look_now();
                ctx.request_repaint();
            }
        }
        if snap.vrchat.running && !snap.settings.home.force_show {
            self.projects.stop_looking_for_worn();
        }
        {
            let side = Rect::from_min_size(body.min, vec2(SIDEBAR_W, body.height()));
            self.sidebar(ui, &snap, side);
            // From the top of the window: the content scrolls on under the title bar (see `pages::under_top`).
            let page_rect = Rect::from_min_max(pos2(body.left() + SIDEBAR_W, full.top()), body.max);
            self.page(ui, &snap, page_rect);
            let told = self.usage_told || snap.settings.usage.told_all();
            if let Some(answer) = pages::usage_notice::show(ui, page_rect, told) {
                self.usage_told = true;
                self.ctl.patch_settings(serde_json::json!({ "usage": { "told": true, "told_perf": true, "told_account": true } }));
                if answer == pages::usage_notice::Answer::Settings {
                    self.open_settings("privacy.usage", now);
                }
            }
            // Diagnostics reports: their notice once the usage statistics' one is closed, never both at once; nothing is sent
            // before it is answered (or the switch moved in Settings).
            let diagnostics = &snap.settings.diagnostics;
            let diagnostics_told = self.diagnostics_told || diagnostics.told || !diagnostics.enabled;
            if told {
                if let Some(answer) = pages::diagnostics_notice::show(ui, page_rect, diagnostics_told) {
                    self.diagnostics_told = true;
                    let enabled = answer == pages::diagnostics_notice::Answer::Understood;
                    self.ctl.patch_settings(serde_json::json!({ "diagnostics": { "told": true, "enabled": enabled } }));
                }
            }
            // The VRChat account played here, once per account (b1203): after the notices, never over them.
            // Its picture, for Home's section too (one frame later there).
            let link_offer = snap.vrchat_link.offer.as_ref();
            let link_picture = link_offer.and_then(|o| {
                let pictures = self.gun_pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(&ctx, Some(self.ctl.clone())));
                pages::vrchat_link_card::picture(&ctx, pictures, &snap, o)
            });
            pages::vrchat_link_card::keep_picture(&ctx, link_offer, link_picture);
            if told && diagnostics_told {
                pages::vrchat_link_card::popup(ui, &self.ctl, &snap.vrchat_link, page_rect, link_picture);
            }
            // What's new (batch 1216 [6]): the new version's notes once the first-use notices are answered, by itself once a
            // window and never over another dialog; Settings > About opens it on request.
            let middle = Rect::from_center_size(page_rect.center(), vec2(96.0, 40.0));
            if let Some(request) = pages::whats_new::take_request(&ctx) {
                self.whats_new = pages::whats_new::WhatsNew::on_request(request, &crate::release_notes::running(), middle).or(self.whats_new.take());
            } else if told && diagnostics_told && !self.whats_new_at_start && self.whats_new.is_none() && !snap.update.whats_new.is_empty() && !self.modal_up(&ctx) {
                self.whats_new_at_start = true;
                self.whats_new = pages::whats_new::WhatsNew::at_start(&snap.update.whats_new, middle);
            }
            if let Some(dialog) = self.whats_new.as_mut() {
                if !dialog.show(&ctx, &self.ctl) {
                    self.whats_new = None;
                }
            }
        }
        let strip = self.title_bar(ui, &snap, title);
        // N4N0's bar in the strip, on every page, and the chat it grows into over the page (REQUEST21 3).
        {
            self.chat.show(ui, &self.ctl, &snap, strip, self.gpu.as_ref());
            if let Some(handoff) = self.chat.take_handoff() {
                self.chat_handoff(&ctx, handoff, now);
            }
            // Title bar Free space shortcut's anchored popup, reusing Home's Quick clean content on any page.
            pages::vrchat_cache_card::title_bar_popup(&ctx, &self.ctl, &snap);
            // The mark's animations, out of the mark or of their row in Settings.
            let still = snap.settings.reduce_motion || crate::appearance::system_reduces_motion();
            if self.logo_menu.show(&ctx, &*self.ctl, &snap.settings.appearance, still) {
                self.logo.open();
            }
            // The Explorer points' window, out of theirs; "Sign in" to VRChat, out of the button pressed.
            let ctl = self.ctl.clone();
            let asked = self.explorer_window.show(&ctx, &snap, || crate::worlds::Pictures::with_backend(&ctx, Some(ctl)), &mut self.gun_pictures);
            match asked {
                Some(pages::launcher::explorer_window::Act::Settings) => self.open_settings(pages::Go::ExplorerPoints.setting().unwrap_or_default(), now),
                Some(pages::launcher::explorer_window::Act::Capture(item)) => {
                    self.set_page(Page::Sessions, now);
                    self.sessions.gallery_mut().open_item(&ctx, *item);
                }
                None => {}
            }
            self.vrchat_sign_in.show(&ctx, &self.ctl, &snap);
            // A message's report dialog (Social's bubbles, N4N0's chat): over everything while it is up.
            pages::message_actions::show(&ctx, &self.ctl, &snap);
        }
        // "Restart N4N0?", when the restart would interrupt something.
        if let Some(ask) = self.restart_ask.as_mut() {
            let (up, now) = ask.show(&ctx);
            if now {
                self.ctl.restart(self.restart_page());
            }
            if !up {
                self.restart_ask = None;
            }
        }
        self.toasts.show(&ctx);
        if let Some(path) = take_focus_recorded_video(&ctx) {
            self.focus_recorded_video(&ctx, &path, now);
        }
        // "Talk with N4N0?": the wake word heard during a call.
        crate::wake_offer::window(&ctx, &self.ctl, snap.n4n0.voice.wake_offer);
        // A friend here offers to look at a 3D picture together (`crate::shared_view_ui`): over that card when both are up.
        let talk_up = crate::wake_offer::up(snap.n4n0.voice.wake_offer, crate::wake_offer::now_ms()).is_some();
        crate::shared_view_ui::window(&ctx, &self.ctl, snap.shared_view.offer.as_ref(), talk_up);
        // "No 3D picture of this world yet" (REQUEST13), over both when they are up, each card 12 above the one under it.
        let shared_up = snap.shared_view.offer.as_ref().is_some_and(|o| o.until_ms > crate::wake_offer::now_ms());
        let lift = if talk_up { crate::wake_offer::HEIGHT + 12.0 } else { 0.0 } + if shared_up { crate::shared_view_ui::HEIGHT + 12.0 } else { 0.0 };
        let lift = {
            let (height, look) = crate::addon_ask::window(&ctx, &self.ctl, &snap.addon_consent, lift);
            if look {
                self.open_settings("vrchat.bridge", anim::time(&ctx));
            }
            lift + height
        };
        crate::world_notice::window(&ctx, &self.ctl, snap.explorer.notice.as_ref(), lift);
        // The avatar gun's question or notice (`crate::avatar_gun_ui`), over all of them.
        let notice_up = snap.explorer.notice.as_ref().filter(|n| n.up(crate::controller::explorer::now_ms()));
        let lift = lift + notice_up.map_or(0.0, |n| crate::world_notice::size(n).y * 1.1 + 12.0);
        let gun_card = snap.avatar_gun.card.as_ref().filter(|c| c.up(crate::controller::unix_ms()));
        let picture = gun_card.filter(|c| !c.thumbnail.is_empty()).and_then(|c| {
            let scope = crate::controller::vrchat_data::Scope::of(&snap);
            let pictures = self.gun_pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(&ctx, Some(self.ctl.clone())));
            pictures.get(&ctx, &crate::worlds::Picture::Avatar { scope, avatar_id: c.avatar_id.clone(), url: c.thumbnail.clone() }).map(|t| t.id())
        });
        crate::avatar_gun_ui::window(&ctx, &self.ctl, gun_card, lift, picture);
        let lift = lift + gun_card.map_or(0.0, |c| crate::avatar_gun_ui::size(c).y * 1.1 + 12.0);
        // Group photo announcement & "Want to play with you" cards (batch 1211), plus author auto-invite status bar.
        let now_ms = crate::controller::unix_ms();
        let gp_card = snap.social_notice.group_photo.as_ref().filter(|c| c.up(now_ms));
        let wtp_card = snap.social_notice.want_to_play.as_ref().filter(|c| c.up(now_ms));
        let auto_inv = snap.social_notice.auto_invite.as_ref().filter(|a| a.active(now_ms));
        let gp_pic = gp_card.filter(|c| !c.group_icon.is_empty()).and_then(|c| {
            let scope = crate::controller::vrchat_data::Scope::of(&snap);
            let pictures = self.gun_pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(&ctx, Some(self.ctl.clone())));
            pictures.get(&ctx, &crate::worlds::Picture::Profile { scope, url: c.group_icon.clone(), user: None }).map(|t| t.id())
        });
        let wtp_pic = wtp_card.filter(|c| !c.from_icon.is_empty()).and_then(|c| {
            let scope = crate::controller::vrchat_data::Scope::of(&snap);
            let pictures = self.gun_pictures.get_or_insert_with(|| crate::worlds::Pictures::with_backend(&ctx, Some(self.ctl.clone())));
            pictures.get(&ctx, &crate::worlds::Picture::Profile { scope, url: c.from_icon.clone(), user: Some(c.from_id.clone()) }).map(|t| t.id())
        });
        let (_, open_social) = crate::social_notice_ui::window(&ctx, &self.ctl, gp_card, gp_pic, wtp_card, wtp_pic, auto_inv, lift);
        if let Some(user_id) = open_social {
            self.set_page(Page::Social, anim::time(&ctx));
            self.social.pick(pages::social::Conv::Person(user_id));
        }
        // The Mac's window has edges of its own (window.rs).
        if self.windowed && cfg!(not(target_os = "macos")) {
            resize_handles(ui, full);
        }
    }

    /// The window's size of everything (Settings, Appearance): egui's zoom, and the smallest window the pages are laid out for at it.
    fn follow_size(&mut self, ctx: &egui::Context, zoom: f32) {
        if (ctx.zoom_factor() - zoom).abs() > 0.001 {
            ctx.set_zoom_factor(zoom);
            if self.windowed {
                // In points, which are as large as the zoom makes them: a larger interface needs a larger window, up to what a small
                // screen has.
                let least = vec2(1040.0, 700.0) * (1.0 / zoom).max(0.93);
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(least));
            }
        }
    }

    /// The background chosen, over the glow.
    fn paint_background(&mut self, ui: &Ui, snap: &Snapshot, full: Rect, focused: bool) {
        let a = &snap.settings.appearance;
        let ctx = ui.ctx();
        let motion = crate::appearance::Motion {
            animate: a.animate,
            while_playing: a.animate_while_playing,
            reduced: snap.settings.reduce_motion || (a.background != orbiters_core::appearance::Background::None && crate::appearance::system_reduces_motion()),
            focused: focused
                && crate::win_cover::is_shown(ctx)
                && !ctx.input(|i| i.viewport().minimized.unwrap_or(false) || i.viewport().occluded.unwrap_or(false)),
            playing: snap.vrchat.running || snap.steamvr.running,
            resting: anim::is_resting(ctx),
        };
        let new_year = snap.new_year();
        self.wallpaper.paint_with(ui.painter(), full, a, motion, new_year.on);
        // Midnight passes while the window is in front: its next frame is then at the latest.
        if let Some(wait) = orbiters_core::new_year::next_change().filter(|w| focused && w.as_secs() < 3600) {
            ctx.request_repaint_after(wait);
        }
    }

    /// The title strip; says where it put N4N0's bar (drawn after it, with the chat).
    fn title_bar(&mut self, ui: &mut Ui, snap: &Snapshot, rect: Rect) -> crate::chat_bar::layout::Strip {
        let ctx = ui.ctx().clone();
        let id = Id::unique("orbiters-title-bar");
        let bar = ui.interact(rect, id, Sense::click_and_drag());
        if self.windowed {
            if bar.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
            if bar.double_clicked() {
                let maximized = crate::window_place::maximized(&ctx);
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
        }
        let p = ui.painter();
        let name = Txt::new("Orbiters - N4N0", 12.0).weight(weight::SEMIBOLD).tracking(0.025).color(theme::fg_2());
        // On a Mac the window's three buttons come first, where every Mac window has them.
        let lead = if cfg!(target_os = "macos") { MAC_BUTTONS_W } else { 16.0 };
        let r = widgets::text(p, pos2(rect.left() + lead, rect.center().y), Align2::LEFT_CENTER, &name);
        // The beta's chip after the app's name, over every page (Enzo, 2026-11-15).
        let r = r.union(beta_chip(ui, pos2(r.right() + 8.0, rect.center().y)));
        // While a recording runs, its Stop from every page (Enzo, F13): never a start.
        let live = !snap.capture.photo_3d && matches!(snap.capture.state, CaptureState::Starting | CaptureState::Recording | CaptureState::Paused | CaptureState::Stopping);
        let buttons_start = if cfg!(target_os = "macos") { rect.right() - 12.0 } else { rect.right() - 4.0 - 44.0 * 3.0 };
        let stop_btn = if live {
            let stopping = snap.capture.state == CaptureState::Stopping;
            let stop = widgets::Button::new(if stopping { tr("Stopping…") } else { tr("Stop recording") }).icon(icons::RECORD).variant(widgets::Variant::Stop).size(widgets::Size::Sm).enabled(!stopping);
            let stop_w = stop.desired_width(ui);
            let stop_at = Rect::from_min_size(pos2(rect.right() - if cfg!(target_os = "macos") { 12.0 } else { 4.0 + 44.0 * 3.0 + 12.0 } - stop_w, rect.top() + 6.0), vec2(stop_w, 28.0));
            Some((stop, stop_at))
        } else {
            None
        };
        // N4N0's bar takes the middle of what is left between the name and the buttons.
        let right_edge = stop_btn.as_ref().map_or(buttons_start, |(_, at)| at.left());
        let window_rect = Rect::from_min_max(rect.min, pos2(rect.right(), ui.max_rect().bottom()));
        let base_strip = crate::chat_bar::layout::Strip::new(window_rect, TITLE_H, r.right(), right_edge);
        let free_space_at = pages::vrchat_cache_card::title_bar_shortcut(ui, &self.ctl, snap, rect, &base_strip, right_edge);
        let strip = match free_space_at {
            Some(fs) => crate::chat_bar::layout::Strip::new(window_rect, TITLE_H, r.right(), fs.left()),
            None => base_strip,
        };
        let (sub_kind, sub_raw): (u8, &str) = match snap.capture.state {
            CaptureState::Recording => (1, tr("Recording")),
            CaptureState::Importing => (2, tr("Importing")),
            _ => match snap.vrchat.world.world_name.as_deref() {
                Some(name) => (3, name),
                None => (0, ""),
            },
        };
        if self.cached_subtitle.0 != sub_kind || self.cached_subtitle.1 != sub_raw {
            self.cached_subtitle.0 = sub_kind;
            self.cached_subtitle.1.clear();
            self.cached_subtitle.1.push_str(sub_raw);
            self.cached_subtitle.2.clear();
            if sub_kind != 0 {
                self.cached_subtitle.2.push_str("·  ");
                self.cached_subtitle.2.push_str(sub_raw);
            }
        }
        let sub = self.cached_subtitle.2.as_str();
        // The member's rank (b1216/shell [4]): small, just left of N4N0's bar, past a room that keeps dragging the window;
        // in a narrow bar it gives way first (`points::top_fit`). Beside the whole world's name when its title still fits
        // there; else the name is cut and the rank takes what is left, down to its points alone.
        let mut words_until = strip.free_until();
        let (mut open_points, mut points_at) = (false, None);
        if let (crate::chat_bar::layout::Bar::Full(bar_rect), Some(chip)) = (strip.bar, pages::launcher::points::chip(snap)) {
            let top = rect.top() + crate::chat_bar::layout::BAR_TOP;
            let drag_min = r.right() + TOP_DRAG_ROOM;
            let sub_w = if sub.is_empty() { 0.0 } else { widgets::text_size(ui, &Txt::new(sub, 12.0)).x.min(420.0) };
            let whole_name = r.right() + 8.0 + sub_w + 12.0;
            let right = bar_rect.left() - 10.0;
            use pages::launcher::points::{top_bar, TopForm};
            let placed = top_bar(ui, &chip, whole_name.max(drag_min), right, top, TopForm::Short).or_else(|| top_bar(ui, &chip, drag_min, right, top, TopForm::Points));
            if let Some((at, pressed)) = placed {
                words_until = at.left() - 12.0;
                (open_points, points_at) = (pressed, Some(at));
            }
        }
        // The world's name stops before the rank, or N4N0's bar.
        let sub_room = (words_until - r.right() - 8.0).clamp(0.0, 420.0);
        // A Mac's traffic lights leave a narrow window too little room for it: no lone "· …" there (batch 1221 UI pass).
        let sub = if cfg!(target_os = "macos") && sub_room < SUBTITLE_LEAST { "" } else { sub };
        widgets::sliding_value(
            ui,
            id.with("subtitle"),
            pos2(r.right() + 8.0, rect.center().y),
            Align2::LEFT_CENTER,
            sub,
            &Txt::new("", 12.0).color(theme::fg_3()),
            sub_room,
        );
        if let Some(at) = points_at {
            self.explorer_window.at(at);
            if open_points && self.explorer_window.pressed(at) {
                self.ctl.explorer(crate::controller::explorer::Command::PointsOpened);
            }
        }

        if let Some((stop, stop_at)) = stop_btn {
            if widgets::activated(&stop.show_at(ui, stop_at)) {
                self.ctl.stop_capture();
            }
        }
        // Window buttons, platform order.
        let close = if cfg!(windows) {
            tr("Close (Orbiters keeps running in the tray)")
        } else if cfg!(target_os = "macos") {
            tr("Close (Orbiters keeps running in the menu bar)")
        } else {
            tr("Quit")
        };
        if cfg!(target_os = "macos") {
            self.mac_window_buttons(ui, rect, id, close);
            return strip;
        }
        let buttons = [(icons::MINUS, tr("Minimize"), 15.0, false), (icons::SQUARE, tr("Maximize"), 12.0, false), (icons::X, close, 16.0, true)];
        for (i, (glyph, label, size, danger)) in buttons.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(rect.right() - 4.0 - 44.0 * (3 - i) as f32, rect.top() + 4.0), vec2(44.0, 32.0));
            let resp = ui.interact(b, id.with(i), Sense::click()).on_hover_text(label);
            let hover = anim::toggle(&ctx, id.with(("hover", i)), resp.hovered(), Spring::SNAPPY);
            let press = anim::toggle(&ctx, id.with(("press", i)), resp.is_pointer_button_down_on(), Spring::SNAPPY);
            let br = Rect::from_center_size(b.center(), b.size() * (1.0 - 0.14 * press));
            let (bg, fg) = if danger {
                (theme::alpha(theme::REC, 0.85 * hover), theme::mix(theme::fg_3(), egui::Color32::WHITE, hover))
            } else {
                (theme::white(0.08 * hover), theme::mix(theme::fg_3(), theme::fg(), hover))
            };
            let p = ui.painter();
            if hover > 0.001 {
                p.rect_filled(br, theme::radius(8.0), bg);
            }
            widgets::icon(p, br.center(), glyph, size, fg);
            if i == 2 {
                self.close_menu(ui, &resp);
            }
            if resp.clicked() && self.windowed {
                match i {
                    0 => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    1 => {
                        let maximized = crate::window_place::maximized(&ctx);
                        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                    }
                    // The window process ends; the tray service keeps running (and frees the window's memory).
                    _ => ctx.send_viewport_cmd(ViewportCommand::Close),
                }
            }
        }
        strip
    }

    /// The close button's right-click menu (batch 1129 A): hide the window, as its click does (the app goes on in the tray, or
    /// the menu bar), restart the whole app on this page (batch 1203 B), or end every process of the app, as the tray's Quit does. Where closing already quits (Linux, no tray
    /// yet) the click is all there is.
    fn close_menu(&mut self, ui: &Ui, close: &egui::Response) {
        #[derive(Clone, Copy)]
        enum Act {
            Hide,
            Restart,
            Exit,
        }
        if cfg!(target_os = "linux") {
            return;
        }
        let rows = || {
            vec![
                (tr("Hide window"), icons::EYE_SLASH, Act::Hide),
                (tr("Restart N4N0"), icons::ARROW_CLOCKWISE, Act::Restart),
                (tr("Exit all N4N0 processes"), icons::POWER, Act::Exit),
            ]
        };
        // Not drawn as a danger: quitting loses nothing (the recording under way is saved), as the tray's Quit.
        let picked = orbiters_ui::popup::context_menu(ui, close, "close", rows, |(label, glyph, _)| orbiters_ui::popup::Item::new(label).icon(glyph));
        match picked.map(|(_, _, act)| act) {
            Some(Act::Hide) if self.windowed => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
            // Batch 1203 B: the whole app closes and starts again on this page; asked first when it would interrupt something.
            // An unsaved thumbnail studio keeps the window first (ST04).
            Some(Act::Restart) if !self.studio_keeps_window(ui.ctx()) => self.restart_or_ask(ui.ctx(), close.rect),
            // The service closes this window first, then ends everything else (`Service::quit`).
            Some(Act::Exit) if !self.studio_keeps_window(ui.ctx()) => self.ctl.quit(),
            _ => {}
        }
    }

    /// The thumbnail studio refuses to be left (`photoshoot::Photoshoot::refuse_leave`): its page is shown and the window
    /// brought forward. Returns whether it refused.
    fn studio_keeps_window(&mut self, ctx: &egui::Context) -> bool {
        if !self.projects.studio_refuses_leave(ctx) {
            return false;
        }
        self.set_page(Page::Projects, ctx.input(|i| i.time));
        bring_to_front(ctx);
        true
    }

    /// "Restart N4N0": at once when nothing would be cut short, otherwise asked in a dialog that grows from `origin`.
    pub(crate) fn restart_or_ask(&mut self, ctx: &egui::Context, origin: Rect) {
        match crate::restart_ask::decide(&self.ctl.view()) {
            crate::restart_ask::Decision::Now => self.ctl.restart(self.restart_page()),
            crate::restart_ask::Decision::Ask(work) => {
                if self.restart_ask.is_none() {
                    self.restart_ask = Some(crate::restart_ask::Ask::new(work, origin));
                }
                bring_to_front(ctx);
            }
        }
    }

    /// The window's GPU device was lost (`why`): nothing more is drawn with it. eframe cannot make the window's device,
    /// surface and renderer again in this process, so the window starts again on this page, as when it closes to the tray
    /// to save memory: the page is kept for the next window ([`crate::window_rest::resume`]), the service is asked to open
    /// it once this one is gone, and this process ends at once, before another frame meets the dead device.
    fn start_again_after_gpu_loss(&self, why: &'static str) -> ! {
        log_warn!("the window's GPU device is gone ({why}): the window starts again on its page", why = orbiters_core::app_log::Word(why));
        crate::window_rest::resume::save(&self.page_to_come_back_on(&self.ctl.view().settings));
        self.ctl.reopen_window();
        orbiters_core::app_log::flush(std::time::Duration::from_secs(1));
        crate::ipc::end_here(0)
    }

    /// The system's side of a see-through window; an opaque one that is to be one opens again by itself on its page, once the line that
    /// says so was there to read ([`crate::see_through`]).
    fn follow_see_through(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        if !self.windowed {
            return;
        }
        // (Once it is on the screen: a Mac takes no hidden window there.)
        if self.full_screen_due && self.opening_frames == 0 {
            self.full_screen_due = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
        }
        let snap = self.ctl.view();
        self.see_through.follow(&snap.settings, frame);
        let (wanted, made) = (crate::see_through::wanted(&snap.settings), crate::see_through::is_made());
        let busy = wanted && !made && !self.may_rest(ctx, &snap);
        let (now, again) = self.reopening.step(ctx.input(|i| i.time), wanted, crate::see_through::can(), made, busy);
        if let Some(seconds) = again {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(seconds));
        }
        if now {
            log_info!("the window is made anew to be see-through");
            self.follow_place(ctx, true);
            crate::window_rest::resume::save_as_it_is(&self.page_to_come_back_on(&snap.settings), ctx.input(|i| i.viewport().fullscreen == Some(true)));
            self.ctl.remake_window();
            // (At once, as after the loss of the GPU: a window that closes first would show its old self on the way out.)
            orbiters_core::app_log::flush(std::time::Duration::from_secs(1));
            crate::ipc::end_here(0)
        }
    }

    /// Where the window opens again when it is made anew: this page, and in Settings its sub-tab; the see-through background's own settings where that
    /// is what it was made anew for.
    fn page_to_come_back_on(&self, settings: &orbiters_core::settings::Settings) -> String {
        let page = format!("{:?}", self.page);
        if self.page != Page::Settings {
            return page;
        }
        let group = self.settings.group();
        let through = !crate::see_through::is_made() && crate::see_through::wanted(settings);
        let at = if through && group == pages::settings_registry::Group::Appearance { "appearance.see-blur" } else { group.id() }; // i18n: not shown (a setting's id)
        format!("{page}{IN_SETTINGS}{at}")
    }

    /// Back there.
    fn come_back(&mut self, saved: &str) {
        let (page, at) = saved.split_once(IN_SETTINGS).map_or((saved, None), |(page, at)| (page, Some(at)));
        self.go_named(page, 0.0);
        if let Some(at) = at {
            self.settings.open(at, 0.0);
        }
    }

    /// The page the app comes back on after a restart (`relaunch.rs`): this one.
    fn restart_page(&self) -> Option<String> {
        Some(format!("{:?}", self.page))
    }

    /// A Mac's window buttons, where and as every Mac window has them: close, minimize and full screen as red, yellow
    /// and green dots at the bar's left, their signs shown while the pointer is over the three, grey while the window is
    /// not the front one.
    fn mac_window_buttons(&mut self, ui: &mut Ui, rect: Rect, id: Id, close: &str) {
        let ctx = ui.ctx().clone();
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let centre = |i: usize| pos2(rect.left() + 20.0 + 20.0 * i as f32, rect.center().y);
        let group = Rect::from_min_max(centre(0) - vec2(10.0, 10.0), centre(2) + vec2(10.0, 10.0));
        let over = ui.rect_contains_pointer(group);
        let buttons = [(MAC_CLOSE, icons::X, close), (MAC_MINIMIZE, icons::MINUS, tr("Minimize")), (MAC_FULL_SCREEN, icons::ARROWS_OUT, tr("Full screen"))];
        for (i, (colour, glyph, label)) in buttons.into_iter().enumerate() {
            let c = centre(i);
            let resp = ui.interact(Rect::from_center_size(c, vec2(18.0, 18.0)), id.with(("mac", i)), Sense::click()).on_hover_text(label);
            let down = resp.is_pointer_button_down_on();
            let p = ui.painter();
            let fill = if focused || over { colour } else { theme::ink_600() };
            p.circle_filled(c, 6.0, if down { theme::mix(fill, egui::Color32::BLACK, 0.25) } else { fill });
            p.circle_stroke(c, 6.0, egui::Stroke::new(0.5, theme::black(0.2)));
            if over {
                widgets::icon(p, c, glyph, 8.5, theme::black(0.6));
            }
            if i == 0 {
                self.close_menu(ui, &resp);
            }
            if resp.clicked() && self.windowed {
                match i {
                    // The window process ends; the menu bar's service keeps running (and frees the window's memory).
                    0 => ctx.send_viewport_cmd(ViewportCommand::Close),
                    1 => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                    _ => {
                        let full = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!full));
                    }
                }
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, snap: &Snapshot, rect: Rect) {
        let ctx = ui.ctx().clone();
        let now = anim::time(&ctx);
        let id = Id::unique("orbiters-sidebar");
        let inner = rect.shrink2(vec2(16.0, 0.0));

        // The N4N0 mark and the app's name: under the pointer the mark answers it, and pressed they open the grid of its animations.
        let logo_rect = Rect::from_min_size(pos2(inner.left() + 8.0, inner.top() + 8.0), n4n0_logo::size_for_width(36.0));
        let (name, maker) = (Txt::new("N4N0", 17.0).weight(weight::SEMIBOLD).tracking(0.02), Txt::new("Orbiters", 11.5).color(theme::fg_3()));
        let words = widgets::text_size(ui, &name).x.max(widgets::text_size(ui, &maker).x);
        let row = Rect::from_min_max(logo_rect.min, pos2(logo_rect.right() + 12.0 + words, logo_rect.bottom())).expand2(vec2(6.0, 4.0));
        let resp = ui.interact(row, id.with("logo"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tr(pages::logo_menu::TITLE)));
        widgets::note_control(&ctx, tr(pages::logo_menu::TITLE), row, true);
        if widgets::activated(&resp) {
            self.logo_menu.pressed(&resp);
        }
        let still = snap.settings.reduce_motion || crate::appearance::system_reduces_motion();
        let duo = self.logo_menu.duo(&snap.settings.appearance);
        self.logo.show(ui.painter(), logo_rect, duo, n4n0_logo::Now { over: resp.hover_pos(), still, waits: self.logo_waits });
        if resp.has_focus() {
            ui.painter().rect_stroke(row, theme::radius(12.0), egui::Stroke::new(2.0, theme::fg()), egui::StrokeKind::Middle);
        }
        resp.on_hover_text(tr(pages::logo_menu::TITLE));
        let p = ui.painter();
        let n4n0_r = widgets::text(p, pos2(logo_rect.right() + 12.0, logo_rect.center().y - 8.0), Align2::LEFT_CENTER, &name);
        let orb_r = widgets::text(p, pos2(logo_rect.right() + 12.0, logo_rect.center().y + 10.0), Align2::LEFT_CENTER, &maker);
        let title_w = n4n0_r.width();
        let mut name_wide = title_w.max(orb_r.width());
        // The development environment (batch 1215): a chip beside the name, as the Unity tools have one beside the account.
        // In Retro's wider letters it has no room beside an update's button, which says more.
        let offered = !matches!(snap.update.state, UpdateState::Idle | UpdateState::Checking) || !snap.update.blocked_parts.is_empty();
        let cramped = orbiters_ui::retro::on() && offered && inner.right() - (logo_rect.right() + 20.0 + title_w + widgets::text_size(ui, &dev_words()).x + 14.0) < 76.0;
        if snap.settings.development && !cramped {
            let chip = dev_chip(ui, pos2(logo_rect.right() + 12.0 + title_w + 8.0, logo_rect.center().y - 8.0), id.with("dev"));
            name_wide = name_wide.max(chip.right() - logo_rect.right() - 12.0);
        }
        self.update_button(ui, snap, pos2(inner.right(), logo_rect.center().y), logo_rect.right() + 12.0 + name_wide + 8.0, id.with("update"));

        // Navigation with a pill that slides to the active page.
        let nav_top = logo_rect.bottom() + 28.0;
        let settings_entry = Some((Page::Settings, tr("Settings"), icons::SLIDERS_HORIZONTAL));
        let items = [
            (Page::Home, tr("Home"), icons::HOUSE),
            (Page::Social, tr("Social"), icons::CHAT_CIRCLE_TEXT),
            (Page::Projects, tr("Unity projects"), icons::CUBE),
            (Page::Sessions, tr("Photos & captures"), icons::IMAGES),
            (Page::History, tr("History"), icons::CLOCK_COUNTER_CLOCKWISE),
            (Page::Events, tr("Events"), icons::CALENDAR_DOTS),
            (Page::Automation, tr("Automation"), icons::MAGIC_WAND),
        ];
        let item_rect = |i: usize| Rect::from_min_size(pos2(inner.left(), nav_top + i as f32 * 48.0), vec2(inner.width(), 44.0));
        // At the foot: the version with Orbiters' Discord on its line (b1216/shell [3]), Settings over them.
        let version_y = inner.bottom() - 22.0;
        let settings_rect = Rect::from_min_size(pos2(inner.left(), version_y - 16.0 - 44.0), vec2(inner.width(), 44.0));
        // The pill slides along the list, and crosses over to Settings (it never slides over the statuses).
        let active = items.iter().position(|(pg, _, _)| *pg == self.page);
        let last = ctx.data(|d| d.get_temp::<usize>(id.with("pill-last"))).unwrap_or(0).min(items.len().saturating_sub(1));
        if let Some(i) = active {
            ctx.data_mut(|d| d.insert_temp(id.with("pill-last"), i));
        }
        let in_list = anim::toggle(&ctx, id.with("pill-in-list"), active.is_some() || self.page != Page::Settings, Spring::SNAPPY);
        let pill_y = anim::value(&ctx, id.with("pill"), (item_rect(active.unwrap_or(last)).top() - nav_top) as f32, Spring::BOUNCY);
        let p = ui.painter();
        for (pill, alpha) in [(Rect::from_min_size(pos2(inner.left(), nav_top + pill_y), vec2(inner.width(), 44.0)), in_list), (settings_rect, 1.0 - in_list)] {
            if alpha > 0.01 && orbiters_ui::retro::on() {
                p.rect_filled(pill, theme::radius(14.0), theme::alpha(theme::accent(), alpha));
            } else if alpha > 0.01 {
                p.rect_filled(pill, theme::radius(14.0), theme::white(0.07 * alpha));
                let bar = Rect::from_center_size(pos2(pill.left() + 1.5, pill.center().y), vec2(3.0, 20.0));
                p.rect_filled(bar, theme::radius(1.5), theme::alpha(theme::accent(), alpha));
            }
        }

        let capturing = snap.is_capturing();
        for (i, (page, label, glyph)) in items.iter().copied().enumerate() {
            let (resp, p, x, r, label_rect) = nav_entry(ui, id.with(("item", page as u8)), item_rect(i), 0.0, 1.0, label, glyph, page == self.page);
            if widgets::pressed(&resp) {
                self.set_page(page, now);
            }
            // Photos & captures: how many captures it holds, and on its icon the dot of one under way (the Capture tab's,
            // which it took in).
            if page == Page::Sessions && capturing {
                let tone = if snap.capture.state == CaptureState::Importing { widgets::Tone::Info } else { widgets::Tone::Rec };
                let at = pos2(x + 18.0, r.center().y - 8.0);
                if orbiters_ui::retro::on() && page == self.page {
                    lit_ground(&p, at, 5.5);
                    let sign = if tone == widgets::Tone::Info { orbiters_ui::retro::Sign::Kind } else { orbiters_ui::retro::Sign::Rec };
                    p.add(orbiters_ui::retro::sign(at, 4.0, sign, theme::on_accent()));
                } else {
                    p.circle_filled(at, 5.5, theme::ink_950());
                    widgets::status_dot(&p, at, tone, true);
                }
            }
            // Automation: the microphone is open for a flow's phrases (batch 1239).
            if page == Page::Automation && crate::senses_view::listens(snap) {
                let at = pos2(x + 18.0, r.center().y - 8.0);
                let lit = orbiters_ui::retro::on() && page == self.page;
                if lit {
                    lit_ground(&p, at, 7.0);
                } else {
                    p.circle_filled(at, 8.0, theme::ink_950());
                }
                widgets::icon(&p, at, icons::MICROPHONE, 12.0, if lit { theme::on_accent() } else { theme::accent() });
                resp.on_hover_text(tr("N4N0 listens to your microphone"));
            }
            // Social: the Orbiters messages not seen yet (batch 1204), in the accent, while Orbiters carries them.
            let unread: usize = if page == Page::Social && snap.social.orbiters.open { snap.social.unread.values().sum() } else { 0 };
            if unread > 0 {
                let t = Txt::new(if unread > 99 { "99+".to_string() } else { unread.to_string() }, 11.0).weight(weight::SEMIBOLD).color(theme::on_accent());
                let s = widgets::text_size(ui, &t);
                match nav_badge(label_rect.right(), r, s.x.max(8.0) + 12.0) {
                    NavBadge::End(badge) => {
                        p.rect_filled(badge, theme::radius(10.0), theme::accent());
                        widgets::text(&p, badge.center(), Align2::CENTER_CENTER, &t);
                    }
                    NavBadge::OnIcon => icon_count(ui, &p, pos2(x + 9.0, r.center().y), &Txt { size: 9.5, ..t.clone() }, theme::accent()),
                }
            }
            if page == Page::Sessions && snap.storage.sessions > 0 {
                let t = Txt::new(snap.storage.sessions.to_string(), 11.0).color(theme::fg_3());
                let s = widgets::text_size(ui, &t);
                match nav_badge(label_rect.right(), r, s.x + 16.0) {
                    NavBadge::End(badge) => {
                        p.rect_filled(badge, theme::radius(10.0), theme::white(0.07));
                        widgets::text(&p, badge.center(), Align2::CENTER_CENTER, &t);
                    }
                    // The dot of a capture under way already sits on the icon's corner: it says more than the count then.
                    NavBadge::OnIcon if !capturing => icon_count(ui, &p, pos2(x + 9.0, r.center().y), &Txt { size: 9.5, ..t.clone() }.color(theme::fg_2()), theme::ink_800()),
                    NavBadge::OnIcon => {}
                }
            }
        }

        // Status at the bottom: the version, and the development environment when it is the one in use; at the right of its
        // line, Orbiters' Discord server (batch 1215; b1216/shell [3]); Settings over them, under the statuses.
        let discord = discord_link(ui, pos2(inner.right() - 4.0, version_y), id.with("discord"));
        let lang = orbiters_i18n::language();
        let version_stale = !self.cached_version.as_ref().is_some_and(|(dev, l, raw, _)| *dev == snap.settings.development && *l == lang && raw == &snap.version);
        if version_stale {
            let formatted = if snap.settings.development { tr!("v{version} · development", version = snap.version) } else { format!("v{}", snap.version) };
            self.cached_version = Some((snap.settings.development, lang, snap.version.clone(), formatted));
        }
        let version = self.cached_version.as_ref().map(|(_, _, _, f)| f.as_str()).unwrap_or("");
        let version_txt = Txt::new(version, 11.0).color(orbiters_ui::see_through::words(if snap.settings.development { theme::WARN } else { theme::fg_4() }));
        let shown = widgets::text_truncated(ui.painter(), pos2(inner.left() + 8.0, version_y), Align2::LEFT_CENTER, &version_txt, discord.left() - 10.0 - inner.left() - 8.0);
        let ver_resp = ui.interact(shown, id.with("version"), Sense::hover());
        if ver_resp.hovered() {
            ver_resp.on_hover_text(version);
        }
        if let Some((page, label, glyph)) = settings_entry {
            let (resp, ..) = nav_entry(ui, id.with(("item", page as u8)), settings_rect, 0.0, 1.0, label, glyph, page == self.page);
            if widgets::pressed(&resp) {
                self.set_page(page, now);
            }
        }
        // The statuses, over it: as many as the window is tall enough to leave clear of the navigation, the lowest first.
        let bottom = settings_rect.top() + 32.0;
        let nav_bottom = nav_top + items.len() as f32 * 48.0;
        let fits = |row: egui::Pos2| row.y > nav_bottom + 8.0;
        // New Year's fireworks keep away from behind its words. Not from the free strip between the pages and the statuses: the year burns there.
        let first = [176.0, 132.0, 88.0, 44.0].map(|up| bottom - 34.0 - up).into_iter().find(|y| fits(pos2(inner.left(), *y))).unwrap_or(settings_rect.top());
        let quiet = [Rect::from_min_max(rect.min, pos2(rect.right(), nav_bottom - 12.0)), Rect::from_min_max(pos2(rect.left(), first + 4.0), rect.max)];
        for (which, at) in [orbiters_ui::background::Words::SideMenu, orbiters_ui::background::Words::SideFoot].into_iter().zip(quiet) {
            orbiters_ui::background::words_at(&ctx, which, at);
        }
        let osc = &snap.osc;
        // OSC off by the camera tools' rule (batch 1227 round 7): never "OSC ready" then. The row says the state, its tip the how-to; the
        // menus over VRChat carry the line itself.
        let osc_off = crate::overlay::orbit::panels::osc_off_of(snap);
        let osc_tone = if osc_off.is_some_and(|off| off != crate::overlay::orbit::panels::OscOff::Orbiters) {
            widgets::Tone::Warn
        } else if osc.listening {
            if osc.advertising {
                widgets::Tone::Ok
            } else {
                widgets::Tone::Warn
            }
        } else {
            widgets::Tone::Off
        };
        let osc_off_text = osc_off.map(crate::overlay::orbit::panels::osc_off_state);
        let osc_text: &str = if let Some(text) = osc_off_text.as_deref() {
            text
        } else if osc.listening && (osc.advertising || osc.receiving) {
            match osc.port {
                Some(port) => {
                    if !self.cached_osc.as_ref().is_some_and(|(l, p, _)| *l == lang && *p == port) {
                        self.cached_osc = Some((lang, port, tr!("OSC ready · {port}", port = port)));
                    }
                    self.cached_osc.as_ref().map(|(_, _, s)| s.as_str()).unwrap_or("")
                }
                None => tr("OSC ready"),
            }
        } else if osc.enabled {
            tr("OSC unavailable")
        } else {
            tr("OSC off")
        };
        let (vrchat_text_cow, vrchat_tone): (std::borrow::Cow<'_, str>, widgets::Tone) = if orbiters_core::osc::VRCHAT_RUNS_HERE {
            let text = if snap.vrchat.running {
                std::borrow::Cow::Borrowed(snap.vrchat.world.world_name.as_deref().unwrap_or_else(|| tr("Running")))
            } else {
                std::borrow::Cow::Borrowed(tr("Not running"))
            };
            (text, if snap.vrchat.running { widgets::Tone::Ok } else { widgets::Tone::Off })
        } else {
            let (t, tone) = pages::network::sidebar_status(&snap.lan);
            (std::borrow::Cow::Owned(t), tone)
        };
        let osc_at = pos2(inner.left(), bottom - 34.0 - 44.0);
        if fits(osc_at) {
            let osc_row = side_status(ui, osc_at, tr("Action Menu"), osc_text, osc_tone, inner.width());
            if let Some(off) = osc_off {
                let (head, line) = crate::overlay::orbit::panels::osc_off_words(off);
                let _ = ui.interact(osc_row, id.with("osc-off-tip"), Sense::hover()).on_hover_text(format!("{head}\n{line}"));
            }
        }
        // Several VRChats on this computer: how many, and the one pictures are taken in (its account, its world); a press
        // opens Photos & captures' capture element on them, where another is chosen.
        let several = snap.vrchat.several_target().filter(|_| orbiters_core::osc::VRCHAT_RUNS_HERE);
        let (vrchat_label, vrchat_text): (std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>) = match several {
            Some(target) => {
                let who = crate::controller::vrchats::who(target);
                let text = match &target.world {
                    Some(world) => format!("{who} · {world}"),
                    None => who,
                };
                (std::borrow::Cow::Owned(tr_n("{count} VRChat", "{count} VRChats", snap.vrchat.runs.len() as u64)), std::borrow::Cow::Owned(text))
            }
            // Stream V: no sign-in here, VRCX or VRCNext follows VRChat: the row says through which.
            None => match pages::launcher::states::connected(&snap.launcher).filter(|_| snap.vrchat_login.user.is_none()) {
                Some(app) => (std::borrow::Cow::Owned(tr!("VRChat through {app}", app = pages::launcher::states::app_name(app))), vrchat_text_cow),
                None => (std::borrow::Cow::Borrowed("VRChat"), vrchat_text_cow),
            },
        };
        let vrchat_row = Rect::from_min_size(pos2(inner.left(), bottom - 34.0 - 88.0), vec2(inner.width(), 40.0));
        if several.is_some() && fits(vrchat_row.min) {
            let resp = ui.interact(vrchat_row, Id::unique("side-vrchats"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            if resp.hovered() {
                ui.painter().rect_filled(vrchat_row.shrink2(vec2(4.0, 0.0)), theme::radius(10.0), theme::white(0.04));
            }
            if widgets::pressed(&resp) {
                self.open_capture(pages::capture::Part::Vrchats, now);
            }
        }
        if fits(vrchat_row.min) {
            side_status(ui, vrchat_row.min, &vrchat_label, &vrchat_text, vrchat_tone, inner.width());
        }
        let (account_text, account_tone): (&str, widgets::Tone) = match &snap.account.state {
            AccountState::SignedIn { username } => (username.as_str(), widgets::Tone::Ok),
            AccountState::Checking { username } | AccountState::Offline { username } => (username.as_deref().unwrap_or(""), widgets::Tone::Warn),
            AccountState::Expired { .. } => (tr("Sign-in expired"), widgets::Tone::Warn),
            AccountState::SigningIn => (tr("Finishing in your browser"), widgets::Tone::Warn),
            AccountState::SignedOut | AccountState::Unknown => (tr("Not signed in"), widgets::Tone::Off),
        };
        let account_at = pos2(inner.left(), bottom - 34.0 - 132.0);
        if fits(account_at) {
            side_status(ui, account_at, "Orbiters", account_text, account_tone, inner.width());
        }
        // VRChat's servers as status.vrchat.com says (batch 1201 C), over the rest: a press opens that page.
        let service_row = Rect::from_min_size(pos2(inner.left(), bottom - 34.0 - 176.0), vec2(inner.width(), 40.0));
        if fits(service_row.min) {
            let service = &snap.vrchat_service;
            let resp = ui.interact(service_row, Id::unique("side-vrchat-service"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            let resp = if !resp.hovered() {
                resp
            } else if service.incidents.is_empty() {
                resp.on_hover_text(crate::controller::vrchat_service::PAGE)
            } else {
                resp.on_hover_text(service.incidents.join("\n"))
            };
            if resp.hovered() {
                ui.painter().rect_filled(service_row.shrink2(vec2(4.0, 0.0)), theme::radius(10.0), theme::white(0.04));
            }
            // Round 4: a fold, folded by default, its state kept between starts; unfolded, all the status page gives beside the side.
            let open = snap.settings.status_details_open;
            if widgets::pressed(&resp) {
                self.ctl.patch_settings(serde_json::json!({ "status_details_open": !open }));
            }
            let text: std::borrow::Cow<'_, str> = match service.incidents.first() {
                Some(first) if service.health.troubled() => std::borrow::Cow::Owned(format!("{} · {first}", service.health.says())),
                _ => std::borrow::Cow::Borrowed(service.health.says()),
            };
            side_status(ui, service_row.min, tr("VRChat servers"), &text, crate::appearance::service_tone(service.health), inner.width() - 22.0);
            widgets::icon(ui.painter(), pos2(service_row.right() - 12.0, service_row.center().y), if open { icons::CARET_LEFT } else { icons::CARET_RIGHT }, 13.0, theme::fg_3());
            if open {
                if pages::vrchat_status::details(ui, snap, &self.ctl, service_row) {
                    self.ctl.patch_settings(serde_json::json!({ "status_details_open": false }));
                }
            }
        }
    }

    /// The Update button beside the name (its right edge at `right_center`), as soon as a newer version is found: a
    /// progress ring while it downloads, then the green button that restarts into it (or, while a recording or another
    /// job would be cut short, what it waits for). Up to date, a part of the app Windows blocks is said there in the same
    /// place (production 12-14, os 4551), and it opens Settings, About. Nothing otherwise.
    fn update_button(&mut self, ui: &mut Ui, snap: &Snapshot, right_center: egui::Pos2, name_end: f32, id: Id) {
        use crate::update_offer::{self, Kind};
        use crate::update_pending;
        let ctx = ui.ctx().clone();
        let pending = update_pending::effective(&ctx, &snap.update);
        let Some(offer) = update_offer::in_the_window(snap, pending.as_ref()) else { return };
        let update_offer::Offer { kind, label, ref tip, fraction } = offer;
        let (spinner, live) = (kind == Kind::Restarting, matches!(kind, Kind::Ready | Kind::SetupBlocked | Kind::PartBlocked));
        // Windows blocking a part: the warning's tone, its own icon, and it leads to what can be done.
        let warn = offer.warns();
        let (tone, tone_hover, on_tone) = if warn { (theme::WARN, theme::WARN, theme::ink_950()) } else { (theme::accent(), theme::accent_hover(), theme::on_accent()) };
        let words = |size: f32| Txt::new(label, size).weight(weight::SEMIBOLD).color(if warn { tone } else if live { on_tone } else { tone });
        // Beside the name, in the room it leaves: a longer word ("Mettre à jour") first gives up the icon (a download keeps its ring, and starting keeps its spinner), then a little size.
        let (room, wide) = (right_center.x - name_end, widgets::text_size(ui, &words(11.5)).x);
        let with_icon = fraction.is_some() || spinner || wide + 34.0 <= room;
        let lead = if with_icon { 23.0 } else { 11.0 };
        let size = if lead + wide + 11.0 > room { (11.5 * (room - lead - 11.0) / wide).max(10.0) } else { 11.5 };
        let txt = words(size);
        let w = widgets::text_size(ui, &txt).x + lead + 11.0;
        let pill = Rect::from_min_size(pos2(right_center.x - w, right_center.y - 13.0), vec2(w, 26.0));
        let resp = ui.interact(pill, id, Sense::click()).on_hover_text(tip);
        let resp = if live { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
        let hover = anim::toggle(&ctx, id.with("hover"), live && resp.hovered(), Spring::SNAPPY);
        let press = anim::toggle(&ctx, id.with("press"), live && resp.is_pointer_button_down_on(), Spring::SNAPPY);
        let shown = Rect::from_center_size(pill.center(), pill.size() * (1.0 - 0.06 * press));
        let p = ui.painter();
        let fill = if warn {
            theme::alpha(tone, 0.14 + 0.08 * hover)
        } else if live {
            theme::mix(tone, tone_hover, hover)
        } else {
            theme::alpha(tone, 0.14)
        };
        p.rect_filled(shown, theme::radius(13.0), fill);
        if warn {
            p.rect_stroke(shown, theme::radius(13.0), egui::Stroke::new(1.0, theme::alpha(tone, 0.75)), egui::StrokeKind::Inside);
        }
        let at = pos2(shown.left() + 13.0, shown.center().y);
        match fraction {
            Some(f) => {
                orbiters_ui::paint::ring(p, at, 5.0, 2.0, theme::alpha(theme::accent(), 0.3));
                orbiters_ui::paint::arc(p, at, 5.0, -std::f32::consts::FRAC_PI_2, std::f32::consts::TAU * f.clamp(0.0, 1.0), 2.0, theme::accent());
            }
            None if spinner => {
                orbiters_ui::feedback::spinner(p, at, 5.0, 1.8, theme::accent());
            }
            None if with_icon && warn => widgets::icon(p, at, icons::WARNING, 12.5, tone),
            None if with_icon => widgets::icon(p, at, icons::DOWNLOAD_SIMPLE, 12.5, if live { on_tone } else { tone }),
            None => {}
        }
        widgets::text(p, pos2(shown.left() + lead, shown.center().y), Align2::LEFT_CENTER, &txt);
        if live && widgets::pressed(&resp) {
            if warn {
                self.open_settings("app.updates", anim::time(&ctx));
            } else {
                if let UpdateState::Ready { version, .. } = &snap.update.state {
                    update_pending::set(&ctx, update_offer::pressed(snap, version));
                }
                self.ctl.updates(UpdateAction::Restart { now: false });
            }
        }
    }

    /// Where the person is, for the usage statistics: told when it changed (a comparison a frame, a name only then).
    fn note_screen(&mut self) {
        let here = (self.page, (self.page == Page::Home).then(|| self.home.shown()).flatten());
        if self.usage_here != Some(here) {
            self.usage_here = Some(here);
            let page = format!("{:?}", here.0);
            let feature = here.1.map(|p| crate::usage::stable_name(&format!("{p:?}"))).unwrap_or_default();
            crate::usage::enter(&crate::usage::screen_name([page.into(), feature.into()]));
        }
    }

    /// Before the window's first frame (it is not on screen yet): what the page it opens on shows is asked for, and waited
    /// for a moment ([`FIRST_PAGE_WAIT`] at most), so that the first frame is the page as it is, laid out, from the lists
    /// the last run kept (and the service's first look at the launcher, for Home). What is still not in then shows as
    /// the page shows it while it loads.
    fn ready_first_page(&mut self, ui: &Ui) {
        let started = std::time::Instant::now();
        let mut page_ready_at = None;
        if self.visit == 0 {
            self.set_page(self.page, anim::time(ui.ctx()));
        }
        let background = loop {
            let snap = self.ctl.view();
            self.prepare(ui, &snap);
            let background = self.background_ahead(ui.ctx(), &snap);
            let page = match self.page {
                // Home and Social show the friends list beside them.
                Page::Home | Page::Social => snap.launcher_looked,
                Page::Sessions => pages::sessions::prepared(&self.sessions),
                Page::History => pages::history::prepared(&self.history),
                // Projects reads the list the last run kept as it is asked for; Events shows its own while it loads.
                Page::Projects | Page::Events | Page::Automation | Page::Settings => true,
            };
            let now = std::time::Instant::now();
            page_ready_at = if page { Some(page_ready_at.unwrap_or(now)) } else { None };
            if first_frame_now(page, background, page_ready_at.map(|at| now - at), now - started) {
                break background;
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        };
        orbiters_core::start_trace::stage("page ready"); // i18n: not shown (the start trace)
        if !background {
            orbiters_core::start_trace::stage("background later"); // i18n: not shown (the start trace)
        }
    }

    /// The pipelines of the background the settings choose, asked for ahead of its first frame; whether it can be drawn
    /// (or never will be, or the window draws none: optimized, offscreen).
    fn background_ahead(&self, ctx: &egui::Context, snap: &Snapshot) -> bool {
        let Some(gpu) = self.gpu.as_ref() else { return true };
        if snap.settings.orbit.rendering.is_optimized() || crate::appearance::retro_of(&snap.settings.appearance).is_some() {
            return true;
        }
        let made_for = crate::appearance::made_for(&snap.settings.appearance);
        let woken = ctx.clone();
        orbiters_ui::background::ahead(&gpu.device, &mut gpu.textures.write().callback_resources, made_for, move || woken.request_repaint())
    }

    /// What the page about to show asks for at its first frame is asked now, so that it is there (or nearly) when the
    /// page is drawn ([`App::ready_first_page`]). Nothing is drawn.
    fn prepare(&mut self, ui: &Ui, snap: &Arc<Snapshot>) {
        let mut cx = pages::Cx {
            ctl: &self.ctl,
            snap,
            toasts: &mut self.toasts,
            entered: self.page_since,
            visit: self.visit,
            windowed: self.windowed,
            gpu: self.gpu.as_ref(),
            top: TITLE_H,
            go: None,
        };
        match self.page {
            Page::Home => pages::home::prepare(ui, &mut cx, &mut self.home),
            Page::Projects => pages::projects::prepare(ui, &cx, &mut self.projects),
            Page::Sessions => pages::sessions::prepare(ui, &cx, &mut self.sessions),
            Page::History => pages::history::prepare(ui, &cx, &mut self.history),
            Page::Events => pages::events::prepare(ui, &cx, &mut self.events),
            Page::Social | Page::Automation | Page::Settings => {}
        }
    }

    fn page(&mut self, ui: &mut Ui, snap: &Arc<Snapshot>, rect: Rect) {
        let ctx = ui.ctx().clone();
        self.note_screen();
        // Enter: slide in from the right and fade up with a soft spring.
        let v = anim::spring_from(&ctx, Id::unique(("orbiters-page", self.visit)), [0.0], [1.0], Spring::SOFT)[0];
        let shifted = rect.translate(vec2(24.0 * (1.0 - v), 0.0));
        pages::set_page_motion(&ctx, pages::PageMotion { shift: vec2(24.0 * (1.0 - v), 0.0), opacity: v.clamp(0.0, 1.0), base: ui.opacity() });
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(shifted).id_salt(("page", self.visit)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        child.multiply_opacity(v.clamp(0.0, 1.0));
        let entered = self.entered();
        let mut cx = pages::Cx {
            ctl: &self.ctl,
            snap,
            toasts: &mut self.toasts,
            entered,
            visit: self.visit,
            windowed: self.windowed,
            gpu: self.gpu.as_ref(),
            top: TITLE_H,
            go: None,
        };
        // An editor being installed ends by opening its project, whatever page shows.
        self.projects.poll_opening(&ctx, &mut cx);
        if let Some(world) = &mut self.friend_world {
            if !world.show(&mut child, &mut cx, self.home.launcher_mut()) {
                self.friend_world = None;
            }
        }
        match self.page {
            _ if self.friend_world.is_some() => {}
            Page::Home => pages::home::show(&mut child, &mut cx, &mut self.home),
            Page::Projects => pages::projects::show(&mut child, &mut cx, &mut self.projects),
            Page::Social => {
                pages::social::show(&mut child, &mut cx, &mut self.social, self.home.launcher_mut());
                // What was typed to N4N0 there goes to N4N0 as typed in the bar; its whole chat, when asked.
                if let Some(text) = self.social.take_ask() {
                    self.chat.ask(&self.ctl, snap, &text);
                }
                if self.social.take_open_chat() {
                    self.chat.open();
                }
            }
            Page::Sessions => pages::sessions::show(&mut child, &mut cx, &mut self.sessions, &mut self.capture, &mut self.projects),
            Page::History => pages::history::show(&mut child, &mut cx, &mut self.history),
            Page::Events => pages::events::show(&mut child, &mut cx, &mut self.events),
            Page::Automation => pages::automation::show(&mut child, &mut cx, &mut self.automation, self.home.launcher_mut()),
            Page::Settings => pages::settings::show(&mut child, &mut cx, &mut self.settings),
        }
        // Auto-Accept requests and a friend's boops, opened from a friend's menu wherever its row is (batch 1215).
        pages::auto_accept::show(&mut child, &mut cx);
        pages::boop_picker::show(&mut child, &mut cx, self.home.launcher_mut());
        // A note about someone being written, from their row, their profile or their menu (batch 1260).
        pages::friend_note::show(&mut child, &mut cx, self.home.launcher_mut());
        // Set as background (batch 1232): a 3D capture's step, then the copy kept and shown, wherever it was asked.
        pages::capture_background::show(&ctx, &mut cx);
        pages::set_background::poll(&ctx, &mut cx);
        let mut go = cx.go;
        // "Sign in" to VRChat, where the person is (batch 1260): the page and what they were doing stay. Somebody signed in already:
        // their account, in Settings.
        if matches!(go, Some(pages::Go::VrchatAccount)) && self.vrchat_sign_in.pressed(snap, pages::grown::pressed_at(&ctx)) == pages::vrchat_sign_in::Press::Here {
            go = None;
        }
        if let Some(go) = go {
            match go {
                pages::Go::FriendWorld { id, name } => {
                    self.friend_world = Some(Box::new(pages::world_detail::State::open(&ctx, snap, &self.ctl, &id, &name)));
                }
                pages::Go::FreeSpace => {
                    self.set_page(Page::Sessions, anim::time(&ctx));
                    self.sessions.open_storage(false);
                }
                pages::Go::Projects => self.set_page(Page::Projects, anim::time(&ctx)),
                pages::Go::Feedback(kind) => {
                    self.set_page(Page::Home, anim::time(&ctx));
                    self.home.open_feedback(kind);
                }
                pages::Go::Automation => self.set_page(Page::Automation, anim::time(&ctx)),
                pages::Go::Place { world_id, instance, name, event, picture } => {
                    self.set_page(Page::Home, anim::time(&ctx));
                    self.home.choose_event_place(world_id, instance, name, event, picture);
                }
                pages::Go::Group { card, member } => {
                    self.set_page(Page::Home, anim::time(&ctx));
                    self.home.open_group(*card, member);
                }
                pages::Go::Conversation(user) => {
                    self.set_page(Page::Social, anim::time(&ctx));
                    self.social.pick(pages::social::Conv::Person(user));
                }
                pages::Go::Shared { world_id, instance, name, at, end } => {
                    self.set_page(Page::History, anim::time(&ctx));
                    self.history.open_shared(world_id, instance, name, at, end);
                }
                pages::Go::Visit { world_id, instance, name, new } => {
                    self.set_page(Page::Home, anim::time(&ctx));
                    self.home.choose_place(world_id, instance, name, new);
                }
                go => {
                    if let Some(target) = go.setting() {
                        self.open_settings(target, anim::time(&ctx));
                    }
                }
            }
        }
        // Select on a friend, on any page with the friends list: Home itself, where Where shows the instance chosen.
        if self.home.launcher_mut().places.take_to_home() {
            self.set_page(Page::Home, anim::time(&ctx));
            self.home.back_home();
        }
        // A capture set as background: the toast's Show opens Settings on the background (batch 1232).
        if pages::set_background::take_show(&ctx) {
            self.open_settings("appearance.background", anim::time(&ctx));
        }
        // The Notifications list's "All automations" (b1216/shell [5]): the tab, also before it shows in the side.
        if pages::friend_alerts::take_open_automation(&ctx) {
            self.set_page(Page::Automation, anim::time(&ctx));
        }
        // Settings' "OSC routes" (batch 1237): their tab, also before there is one.
        if pages::automation::osc::take_open(&ctx) {
            self.set_page(Page::Automation, anim::time(&ctx));
            self.automation.show_osc();
        }
    }
}

/// The chip that says this is a beta, its left end at `left_center`: the accent on a tint of it, as the website's badges are.
pub(crate) fn beta_chip(ui: &Ui, left_center: egui::Pos2) -> Rect {
    thread_local! {
        static BETA_WORD: std::cell::RefCell<Option<(orbiters_i18n::Language, String)>> = const { std::cell::RefCell::new(None) };
    }
    let lang = orbiters_i18n::language();
    BETA_WORD.with(|cell| {
        let mut slot = cell.borrow_mut();
        if !slot.as_ref().is_some_and(|(l, _)| *l == lang) {
            *slot = Some((lang, orbiters_i18n::tr_ctx("chip", "Beta").to_uppercase()));
        }
        let word = slot.as_ref().map(|(_, s)| s.as_str()).unwrap_or("BETA");
        let txt = Txt::new(word, 10.0).weight(weight::BOLD).tracking(0.06).color(theme::accent());
        let size = widgets::text_size(ui, &txt);
        let p = ui.painter();
        let chip = Rect::from_min_size(pos2(left_center.x, left_center.y - 9.0), vec2(size.x + 14.0, 18.0));
        p.rect_filled(chip, theme::radius(9.0), theme::alpha(theme::accent(), 0.16));
        widgets::text(p, chip.center(), Align2::CENTER_CENTER, &txt);
        chip
    })
}

/// A page's entry in the side, drawn in `rect` moved by `dx` at `alpha`: its response, the painter it used, where its icon
/// starts, where it is drawn and its label's rect (for a count beside it).
#[allow(clippy::too_many_arguments)]
fn nav_entry(ui: &Ui, id: Id, rect: Rect, dx: f32, alpha: f32, label: &str, glyph: &str, is_active: bool) -> (egui::Response, egui::Painter, f32, Rect, Rect) {
    let ctx = ui.ctx().clone();
    let r = rect.translate(vec2(dx, 0.0));
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let press = anim::toggle(&ctx, id.with("press"), resp.is_pointer_button_down_on(), Spring::SNAPPY);
    let target = if is_active {
        egui::Color32::WHITE
    } else if resp.hovered() {
        theme::fg_2()
    } else {
        theme::fg_3()
    };
    let fg = anim::color(&ctx, id.with("fg"), target, Spring::SNAPPY);
    let icon_c = anim::color(&ctx, id.with("ic"), if is_active { theme::accent() } else { target }, Spring::SNAPPY);
    let mut p = ui.painter().clone();
    p.multiply_opacity(alpha);
    let x = r.left() + 14.0 + 2.0 * press;
    if is_active {
        widgets::icon_fill(&p, pos2(x + 9.0, r.center().y), glyph, 18.0, icon_c);
    } else {
        widgets::icon(&p, pos2(x + 9.0, r.center().y), glyph, 18.0, icon_c);
    }
    let words = Txt::new(orbiters_ui::retro::caps(label), if orbiters_ui::retro::on() { 13.0 } else { 14.0 }).weight(weight::MEDIUM).color(fg);
    let label_rect = widgets::text_in_line(&p, pos2(x + 30.0, r.center().y), Align2::LEFT_CENTER, &words, f32::INFINITY);
    (resp, p, x, r, label_rect)
}

/// What a mark over the icon of the page's own row lies on in Retro, which lights the whole row: the row's colour. The dark it lies on
/// elsewhere was a hole in it.
fn lit_ground(p: &egui::Painter, at: egui::Pos2, half: f32) {
    let ground = Rect::from_center_size(at, egui::Vec2::splat(half * 2.0));
    orbiters_ui::retro::keep(p, ground);
    p.rect_filled(ground, 0.0, theme::accent());
}

fn side_status(ui: &Ui, top_left: egui::Pos2, label: &str, text: &str, tone: widgets::Tone, width: f32) -> Rect {
    let p = ui.painter();
    let row = Rect::from_min_size(top_left, vec2(width, 40.0));
    widgets::status_dot(p, pos2(row.left() + 15.0, row.center().y), tone, tone == widgets::Tone::Ok);
    widgets::text_truncated(p, pos2(row.left() + 30.0, row.center().y - 8.0), Align2::LEFT_CENTER, &Txt::new(label, 12.0).weight(weight::MEDIUM).color(theme::fg_3()), width - 40.0);
    widgets::text_truncated(p, pos2(row.left() + 30.0, row.center().y + 8.0), Align2::LEFT_CENTER, &Txt::new(text, 12.0).color(theme::fg_2()), width - 40.0);
    row
}

/// The least room the world's name is shown in on a Mac's top bar: its dot and a few letters (batch 1221 UI pass).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const SUBTITLE_LEAST: f32 = 64.0;

/// The top bar's room kept free to drag the window between the app's name (and its BETA chip) and the rank (b1216/shell [4]).
const TOP_DRAG_ROOM: f32 = 72.0;

/// Orbiters' Discord server, the invite the website gives (`server/frontend/src/components/shared/orbitersDiscord.js`).
pub const ORBITERS_DISCORD: &str = "https://discord.gg/orbiters";

/// The way to Orbiters' Discord server, on the version's line, its right end at `right_center`: its mark and "Discord" (a
/// name the same in every language, never cut), a press opens the invite in the browser. Where it went.
fn discord_link(ui: &mut Ui, right_center: egui::Pos2, id: Id) -> Rect {
    let ctx = ui.ctx().clone();
    let words = Txt::new(tr("Discord"), 11.5).weight(weight::MEDIUM);
    let w = 8.0 + 14.0 + 6.0 + widgets::text_size(ui, &words).x + 8.0;
    let row = Rect::from_min_size(pos2(right_center.x - w, right_center.y - 12.0), vec2(w, 24.0));
    let resp = ui.interact(row, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    let resp = if resp.hovered() {
        resp.on_hover_text(format!("{}\n{ORBITERS_DISCORD}", tr("Orbiters on Discord")))
    } else {
        resp
    };
    widgets::note_control(&ctx, tr("Orbiters on Discord"), row, true);
    let hover = anim::toggle(&ctx, id.with("hover"), resp.hovered(), Spring::SNAPPY);
    let p = ui.painter();
    if hover > 0.0 {
        p.rect_filled(row, theme::radius(12.0), theme::white(0.05 * hover));
    }
    let tint = theme::mix(theme::fg_3(), theme::fg(), hover);
    orbiters_ui::discord_logo::glyph(p, pos2(row.left() + 15.0, row.center().y), 14.0, theme::mix(tint, DISCORD_BLURPLE, 0.35 + 0.65 * hover));
    widgets::text(p, pos2(row.left() + 28.0, row.center().y), Align2::LEFT_CENTER, &words.color(tint));
    if widgets::pressed(&resp) {
        if let Err(e) = crate::controller::open_url(ORBITERS_DISCORD) {
            orbiters_core::log_warn!("the Discord invite could not be opened: {e}", e = e); // i18n: not shown (the log)
        }
    }
    row
}

/// Discord's own colour, for its mark.
const DISCORD_BLURPLE: egui::Color32 = egui::Color32::from_rgb(0x58, 0x65, 0xF2);

/// What that chip says.
fn dev_words() -> Txt {
    Txt::new(tr("dev mode"), 10.5).weight(weight::SEMIBOLD).color(theme::WARN)
}

/// "dev mode" beside the app's name while the development environment is on: the warning colour, outlined over a tint of
/// it, and what it means under the pointer. Its rect.
fn dev_chip(ui: &mut Ui, left_center: egui::Pos2, id: Id) -> Rect {
    let txt = dev_words();
    let w = widgets::text_size(ui, &txt).x + 14.0;
    let chip = Rect::from_min_size(pos2(left_center.x, left_center.y - 9.0), vec2(w, 18.0));
    let p = ui.painter();
    p.rect_filled(chip, theme::radius(9.0), theme::alpha(theme::WARN, 0.14));
    p.rect_stroke(chip, theme::radius(9.0), egui::Stroke::new(1.0, theme::alpha(theme::WARN, 0.75)), egui::StrokeKind::Inside);
    widgets::text(p, chip.center(), Align2::CENTER_CENTER, &txt);
    ui.interact(chip, id, Sense::hover()).on_hover_text(tr("Development environment: the Orbiters server on this computer, not orbiters.cc. Settings › App & updates › About turns it off."));
    chip
}

/// Invisible borders that resize the frameless window.
fn resize_handles(ui: &mut Ui, full: Rect) {
    let ctx = ui.ctx().clone();
    if crate::window_place::maximized(&ctx) {
        return;
    }
    let e = 5.0;
    let c = 12.0;
    let zones = [
        (Rect::from_min_size(full.min, Vec2::splat(c)), ResizeDirection::NorthWest, CursorIcon::ResizeNwSe),
        (Rect::from_min_size(pos2(full.right() - c, full.top()), Vec2::splat(c)), ResizeDirection::NorthEast, CursorIcon::ResizeNeSw),
        (Rect::from_min_size(pos2(full.left(), full.bottom() - c), Vec2::splat(c)), ResizeDirection::SouthWest, CursorIcon::ResizeNeSw),
        (Rect::from_min_size(full.max - Vec2::splat(c), Vec2::splat(c)), ResizeDirection::SouthEast, CursorIcon::ResizeNwSe),
        (Rect::from_min_max(pos2(full.left() + c, full.top()), pos2(full.right() - c, full.top() + e)), ResizeDirection::North, CursorIcon::ResizeVertical),
        (
            Rect::from_min_max(pos2(full.left() + c, full.bottom() - e), pos2(full.right() - c, full.bottom())),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (Rect::from_min_max(pos2(full.left(), full.top() + c), pos2(full.left() + e, full.bottom() - c)), ResizeDirection::West, CursorIcon::ResizeHorizontal),
        (
            Rect::from_min_max(pos2(full.right() - e, full.top() + c), pos2(full.right(), full.bottom() - c)),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];
    for (i, (rect, dir, cursor)) in zones.into_iter().enumerate() {
        let resp = ui.interact(rect, Id::unique(("orbiters-resize", i)), Sense::drag()).on_hover_cursor(cursor);
        if resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

impl App {
    /// While a first-person video with N4N0's panels records the game's part of the screen on the desktop, this window keeps out
    /// of it (`WDA_EXCLUDEFROMCAPTURE`): it is where the recording was started, not part of what the player sees in the game.
    fn keep_out_of_screen_videos(&mut self, snap: &Snapshot) {
        let want = self.hwnd != 0 && keeps_out_of_screen_videos(&snap.video_rec);
        if want == self.out_of_captures {
            return;
        }
        #[cfg(windows)]
        {
            use windows::Win32::UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE};
            let hwnd = windows::Win32::Foundation::HWND(self.hwnd as *mut _);
            // SAFETY: this process's own live window.
            let _ = unsafe { SetWindowDisplayAffinity(hwnd, if want { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) };
        }
        self.out_of_captures = want;
    }
}

/// Whether the window keeps out of captures for `video`: a first-person video with N4N0's panels, on the desktop, under way.
pub(crate) fn keeps_out_of_screen_videos(video: &crate::state::VideoRecStatus) -> bool {
    video.first_person
        && video.with_menus
        && !video.from_vr
        && matches!(video.state, crate::state::VideoRecState::Starting | crate::state::VideoRecState::Recording | crate::state::VideoRecState::Stopping)
}

/// Where a sidebar row's count goes (`row`, the label ending at `label_right`, the count's pill `wide`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum NavBadge {
    /// At the row's right end, clear of the label.
    End(Rect),
    /// The label leaves no room: small, on the icon's top-right corner, the way apps count on an icon.
    OnIcon,
}

/// At the row's right end, as before, when it clears the label; drawn over the label it was (Photos & captures' "105",
/// batch 1214), so it moves in against the row's edge and, where even that would touch the label, onto the icon's corner:
/// the page's name stays whole and the count still shows.
pub(crate) fn nav_badge(label_right: f32, row: Rect, wide: f32) -> NavBadge {
    // At the end as before; in against the edge; then a tighter pill (4 px less padding each side) a little closer.
    [(12.0, wide, 6.0), (4.0, wide, 6.0), (4.0, (wide - 8.0).max(18.0), 4.0)]
        .into_iter()
        .find_map(|(inset, wide, gap)| {
            let badge = Rect::from_min_size(pos2(row.right() - inset - wide, row.center().y - 10.0), vec2(wide, 20.0));
            (badge.left() >= label_right + gap).then_some(NavBadge::End(badge))
        })
        .unwrap_or(NavBadge::OnIcon)
}

/// A count on a sidebar icon's top-right corner (`icon`, the 18 px glyph's centre), ringed in the sidebar's ground so it
/// reads apart from the glyph.
fn icon_count(ui: &Ui, p: &egui::Painter, icon: egui::Pos2, t: &Txt, fill: egui::Color32) {
    let s = widgets::text_size(ui, t);
    let wide = (s.x + 8.0).max(15.0);
    // Its right end on the icon's (the label starts 12 px further on), so the pill never reaches the words.
    let badge = Rect::from_min_size(pos2(icon.x + 9.0 - wide, icon.y - 17.0), vec2(wide, 15.0));
    p.rect_filled(badge.expand(1.5), theme::radius(9.0), theme::ink_950());
    p.rect_filled(badge, theme::radius(7.5), fill);
    widgets::text(p, badge.center(), Align2::CENTER_CENTER, t);
}

#[cfg(test)]
mod nav_badge_tests {
    use super::*;

    /// Batch 1214 item 16: the count beside "Photos & captures" was painted over the label's end (img 01, "105" over "captures").
    /// The count never touches its label: at the row's end when there is room, in against the edge when that is enough, else on the icon.
    #[test]
    fn the_sidebar_count_never_lies_over_its_label() {
        let row = Rect::from_min_size(pos2(16.0, 300.0), vec2(200.0, 44.0));
        let NavBadge::End(roomy) = nav_badge(16.0 + 44.0 + 50.0, row, 36.0) else { panic!("a short label keeps its count at the end") };
        assert_eq!(roomy.right(), row.right() - 12.0, "as before, where there was room");
        // English "Photos & captures" ends about 162 px into the row: the old place (152..188) lay over it.
        let label_right = 16.0 + 162.0;
        if let NavBadge::End(b) = nav_badge(label_right, row, 36.0) {
            assert!(b.left() >= label_right + 4.0 && b.right() <= row.right(), "{b:?}");
        }
        // As rendered: the label ends at 178 of a 16..215 row and "105" is 35 wide: the tighter pill fits after it.
        let rendered = Rect::from_min_max(pos2(16.0, 300.0), pos2(215.0, 344.0));
        let NavBadge::End(b) = nav_badge(178.0, rendered, 35.0) else { panic!("the tighter pill fits the English label") };
        assert!(b.left() >= 182.0 && b.right() <= 211.0, "{b:?}");
        assert_eq!(nav_badge(16.0 + 190.0, row, 36.0), NavBadge::OnIcon, "no room: on the icon rather than over the words");
        for label_end in (40..200).step_by(3) {
            if let NavBadge::End(b) = nav_badge(16.0 + label_end as f32, row, 30.0) {
                assert!(b.left() >= 16.0 + label_end as f32 + 4.0, "{label_end}: {b:?}");
            }
        }
    }
}

/// Native Win32 HWND for the desktop window (`0` on non-Windows or if unavailable).
fn win32_hwnd(cc: &eframe::CreationContext<'_>) -> isize {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(handle) = cc.window_handle() {
            if let RawWindowHandle::Win32(h) = handle.as_raw() {
                return h.hwnd.get();
            }
        }
    }
    #[cfg(not(windows))]
    let _ = cc;
    0
}

/// Windows 11 rounds the corners of a frameless window only when asked.
#[cfg(windows)]
fn round_corners(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    let Ok(handle) = cc.window_handle() else { return };
    if let RawWindowHandle::Win32(h) = handle.as_raw() {
        let hwnd = HWND(h.hwnd.get() as *mut _);
        let pref = DWMWCP_ROUND;
        unsafe {
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &pref as *const _ as *const _, std::mem::size_of_val(&pref) as u32);
        }
    }
}

/// The window's icons from the program's own (`assets/icon.ico`, resource 1), at the sizes Windows draws them: the one picture
/// given at the window's creation is 256 pixels, which Windows shrinks to the taskbar's and Alt+Tab's sizes with its soft shadow
/// and a blurred glyph; the ICO has each small size drawn for legibility (batch 1213).
#[cfg(windows)]
fn crisp_window_icons(cc: &eframe::CreationContext<'_>) {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    let hwnd = win32_hwnd(cc);
    if hwnd == 0 {
        return;
    }
    let hwnd = HWND(hwnd as *mut _);
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else { return };
        for (which, metric) in [(ICON_SMALL, SM_CXSMICON), (ICON_BIG, SM_CXICON)] {
            let side = GetSystemMetrics(metric);
            // Resource 1: the application icon winresource embeds (`crates/build_resources.rs`).
            if let Ok(icon) = LoadImageW(Some(module.into()), PCWSTR(1 as *const u16), IMAGE_ICON, side, side, LR_DEFAULTCOLOR) {
                let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(which as usize)), Some(LPARAM(icon.0 as isize)));
            }
        }
    }
}

/// The window's icon (taskbar, Alt+Tab).
pub fn window_icon() -> egui::IconData {
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!("../assets/128x128@2x.png")));
    let Ok(mut reader) = decoder.read_info() else { return egui::IconData::default() };
    let mut buf = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let Ok(info) = reader.next_frame(&mut buf) else { return egui::IconData::default() };
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::Rgb => buf[..info.buffer_size()].as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        _ => return egui::IconData::default(),
    };
    egui::IconData { rgba, width: info.width, height: info.height }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        crate::screen_rate::begin(ctx);
        #[cfg(not(target_os = "macos"))]
        let _ = frame;
        self.say_where_it_stands();
        if let Some(why) = self.gpu_loss.as_ref().and_then(crate::gpu::Loss::lost) {
            self.start_again_after_gpu_loss(why);
        }
        let (focused, minimized, vp_visible, close_requested) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.focused.unwrap_or(true), vp.minimized == Some(true), vp.visible() != Some(false), vp.close_requested())
        });
        self.follow_place(ctx, false);
        let snap = self.ctl.view();
        // A Mac's window that macOS called covered is not drawn (eframe skips it), and macOS does not always say when
        // it shows again (mac_cover.rs).
        #[cfg(target_os = "macos")]
        let game_in_front = self.windowed && self.follow_cover(ctx, focused, crate::mac_cover::native(frame));
        #[cfg(not(target_os = "macos"))]
        let game_in_front = false;
        if self.ctl.take_show() {
            bring_to_front(ctx);
        }
        // The hand player says what it plays whatever page shows (batch 1214).
        self.home.report_player(ctx, &snap, &self.ctl);
        // Asked from the menus around VRChat: My Avatar, to add the capture kit, is on Projects.
        if let Some(page) = self.ctl.take_show_page() {
            if page == "chat" {
                // SteamVR's dashboard, where a question N4N0 asks cannot be answered.
                self.chat.open();
                bring_to_front(ctx);
            } else if page == "projects" {
                self.set_page(Page::Projects, anim::time(ctx));
            } else if let Some(worn) = crate::backend::add_n4n0_asked(&page) {
                // The camera's "Add N4N0 to my avatar" (batch 1209): Unity projects, its dialog that adds N4N0 open on the avatar worn.
                self.set_page(Page::Projects, anim::time(ctx));
                self.projects.ask_add_n4n0(ctx, worn);
                bring_to_front(ctx);
            } else if page == crate::automation_open::PAGE {
                self.set_page(Page::Automation, anim::time(ctx));
                self.automation.files.look();
                bring_to_front(ctx);
            } else if page == "vrchat-account" {
                // Previous instances' Connect VRChat in the menus around VRChat (REQUEST20 4): where Home's Sign in to VRChat leads.
                self.open_settings("account.vrchat", anim::time(ctx));
                bring_to_front(ctx);
            } else if page == "restart" {
                // The tray's Restart: here, where what it would interrupt can be asked.
                let middle = ctx.content_rect().center();
                self.restart_or_ask(ctx, Rect::from_center_size(middle, vec2(300.0, 200.0)));
            } else if let Some(asked) = page.strip_prefix(crate::hand_player::PAGE_PREFIX) {
                // "Play on hand player": in VR (SteamVR's) on an N4N0 avatar route straight to the avatar's hand screen (never duplicate in the desktop window);
                // otherwise play in the window.
                let (id, title) = asked.split_once('\t').unwrap_or((asked, ""));
                let snap = self.ctl.view();
                if crate::hand_player::place::in_headset(&snap) {
                    self.ctl.n4n0(crate::ipc::N4n0Command::Player { order: orbiters_n4n0::hand::PlayerOrder::Play { window_session: None, video: id.to_string(), title: title.to_string() } });
                    self.toasts.push(&ctx, orbiters_ui::toast::Kind::Info, tr(crate::hand_player::place::OPENING));
                } else {
                    self.set_page(Page::Home, anim::time(ctx));
                    self.home.play_on_hand_player(ctx, id, title);
                    bring_to_front(ctx);
                }
            } else if let Some(name) = page.strip_prefix("window:") {
                // The page a restart comes back on (relaunch.rs).
                self.go_named(name, anim::time(ctx));
            } else if let Some(target) = page.strip_prefix("settings:") {
                // A setting of the window's Settings, by its registry id or its sub-tab's (REQUEST21 2).
                self.open_settings(target, anim::time(ctx));
                bring_to_front(ctx);
            } else if let Some(dir) = page.strip_prefix("share-to:") {
                // "Share to …" beside VRChat's camera on the desktop: this window's own share dialog, on its friends.
                let server = if self.ctl.view().settings.development { orbiters_core::account::Server::Development } else { orbiters_core::account::Server::Production };
                if let Some(entry) = crate::controller::shares::session_entry(std::path::Path::new(dir), server) {
                    self.set_page(Page::Sessions, anim::time(ctx));
                    self.sessions.gallery_mut().open_share_to(ctx, entry);
                    bring_to_front(ctx);
                }
            } else if let Some(user_id) = page.strip_prefix("social-user:") {
                // "Open in Social" or a desktop notification card click: open the Social tab on that friend.
                self.set_page(Page::Social, anim::time(ctx));
                self.social.pick(pages::social::Conv::Person(user_id.to_string()));
                self.raise_to_front(ctx);
            } else if let Some(item) = page.strip_prefix("feedback:").and_then(|id| id.parse().ok()) {
                // The Orbiters team answered: that conversation.
                self.set_page(Page::Home, anim::time(ctx));
                self.home.open_feedback_talk(item);
                self.raise_to_front(ctx);
            } else if page.starts_with("group:") {
                // Group photo desktop notification card click: open Home › Groups.
                self.set_page(Page::Home, anim::time(ctx));
                self.home.open_groups();
                self.raise_to_front(ctx);
            } else if let Some(name) = crate::controller::assistant::window_page(&page) {
                // N4N0's assistant opened one of the window's pages (REQUEST20 6).
                if self.go_named(name, anim::time(ctx)) {
                    self.raise_to_front(ctx);
                }
            } else if let Some(file) = page.strip_prefix("media:") {
                // A video pressed in the overlay's Media page (batch 1213): it plays in Photos & captures' own player.
                let now = anim::time(ctx);
                self.set_page(Page::Sessions, now);
                self.sessions.gallery_mut().ask_picture(std::path::Path::new(file), crate::pages::gallery::PictureAsk::Open, now);
                bring_to_front(ctx);
            } else if let Some(dir) = page.strip_prefix("session:") {
                // Asked from a capture turning on a sheet: it opens here, in the app's own 3D viewer.
                self.set_page(Page::Sessions, anim::time(ctx));
                let middle = ctx.content_rect().center();
                self.sessions.open_session(ctx, std::path::PathBuf::from(dir), Rect::from_center_size(middle, vec2(300.0, 200.0)));
            }
        }
        self.ctl.set_background(!focused && (game_in_front || snap.vrchat.runs_here()));
        let was_focused = std::mem::replace(&mut self.was_focused, focused);
        if focused && !was_focused {
            // Back from another window, the browser say, where a VRChat link is proven.
            self.ctl.vrchat_link(crate::parts::vrchat_link::Ask::Look);
        }
        if let Some(gate) = self.ctl.window_gate() {
            gate.set_shows_resources(self.page == Page::Settings && self.settings.shows_resources());
        }
        // Minimized or occluded, no frame is drawn and only this runs: what the pages watch on their threads stops until the window
        // shows again (the microphones Settings listens to, Unity's editors, the folders).
        #[cfg(target_os = "macos")]
        let shown = self.cover.visible().filter(|_| self.windowed);
        #[cfg(windows)]
        let shown = self.windowed.then(|| {
            let unoccluded = self.ctl.window_gate().is_none_or(|g| {
                let visible = g.visibility() == crate::win_cover::Visibility::Visible;
                if visible {
                    g.watch_for_cover();
                }
                visible
            });
            unoccluded && vp_visible
        });
        #[cfg(not(any(windows, target_os = "macos")))]
        let shown = None;
        let window_shown = shown.unwrap_or(vp_visible);
        crate::win_cover::set_shown(ctx, window_shown);
        self.let_go_of_unseen_with(ctx, std::time::Instant::now(), &snap, focused, minimized, window_shown);
        // The instant studio's player costs nothing while VRChat is played or the window is away (studio_player.rs).
        let studio_cond = (window_shown && !minimized, snap.vrchat.runs_here() && !focused);
        if self.last_studio_cond != Some(studio_cond) {
            self.last_studio_cond = Some(studio_cond);
            crate::studio_player::conditions(crate::studio_player::Conditions {
                window_shown: studio_cond.0,
                vrchat_busy: studio_cond.1,
            });
        }
        pages::watch::follow_window_as(ctx, shown);
        self.follow_rest_with(ctx, &snap, minimized);
        if self.ctl.should_close() {
            self.closing_by_service = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        // A close the person asked for (the title bar's X, Alt+F4, the taskbar) waits while the thumbnail studio has
        // something unsaved or being saved: the studio is shown, pointing at its Save and Discard (ST04).
        if close_requested && !self.closing_by_service && self.studio_keeps_window(ctx) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        }
        self.drain_notices(ctx);
        if self.windowed {
            // (no frame follows of a window that is not seen)
            crate::window_up::at(crate::window_up::Place::Rest);
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        if self.windowed {
            crate::window_up::at(crate::window_up::Place::Page);
        }
        crate::screen_rate::follow(ui.ctx(), frame);
        self.follow_see_through(ui.ctx(), frame);
        if std::mem::take(&mut self.first_page_waits) {
            self.ready_first_page(ui);
        }
        let (start, worked) = (std::time::Instant::now(), crate::flight::thread_cpu_ns());
        let snap = self.ctl.view();
        self.keep_out_of_screen_videos(&snap);
        orbiters_core::start_trace::stage("frame");
        crate::start_shots::follow(ui.ctx());
        self.draw_with_snap(ui, &snap);
        let took = start.elapsed();
        if took >= std::time::Duration::from_secs(2) {
            // Before a slow start's own line, so that its report says which page it was (59067).
            let page = match self.page {
                Page::Home => "Home", // i18n: not shown (the log)
                Page::Social => "Social", // i18n: not shown (the log)
                Page::Sessions => "Photos & captures", // i18n: not shown (the log)
                Page::History => "History", // i18n: not shown (the log)
                Page::Projects => "Projects", // i18n: not shown (the log)
                Page::Events => "Events", // i18n: not shown (the log)
                Page::Automation => "Automation", // i18n: not shown (the log)
                Page::Settings => "Settings", // i18n: not shown (the log)
            };
            // How much of it was work: the rest was waited for (a file, a lock, memory that Windows had written away).
            let worked = crate::flight::thread_cpu_ns().saturating_sub(worked) / 1_000_000;
            orbiters_core::log_info!("the page {page} took {ms} ms to draw, {worked} ms of them at work", page = orbiters_core::app_log::Word(page), ms = took.as_millis() as u64, worked = worked); // i18n: not shown (the log)
        }
        self.open_links(ui.ctx());
        orbiters_core::start_trace::stage("drawn");
        orbiters_ui::autoscroll::paint(ui.ctx());
        let now = std::time::Instant::now();
        self.live_meter.turn(now.saturating_duration_since(start));
        // For the service's recording (`crate::perf::recorder`): a second it drew in, sent with the frame that ends it. A window at rest
        // draws nothing, sends nothing and is not woken for this.
        if let Some(turns) = self.live_meter.take("window", now, || true) {
            self.ctl.perf_live(turns);
        }
        if self.windowed {
            crate::window_up::at(crate::window_up::Place::Shapes);
        }
    }

    /// A drag out of the window asked for in the last frame (Photos & captures' cards) runs here, once that frame is on
    /// screen: Windows' drag loop is modal (`drag_out`).
    /// Then the mouse wheel's button scrolls what is under it, as in browsers (`orbiters_ui::autoscroll`).
    /// A developer's input feed, when set, joins the frame's input first (`dev_input`).
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        crate::dev_input::raw_input(ctx, raw_input);
        crate::drag_out::run_pending(ctx, raw_input);
        orbiters_ui::autoscroll::raw_input(ctx, raw_input);
        // (Last: where egui is told the pointer is, on a card of Home's that hangs crooked.)
        orbiters_ui::turn::raw_input(ctx, raw_input);
    }

    /// The window closes with Talk held: let go of it, or VRChat would stay muted and N4N0 go on listening.
    fn on_exit(&mut self) {
        // Closed (to the tray, or quit): its place as it was left, for the next window.
        if self.windowed {
            crate::window_up::at(crate::window_up::Place::Leaving);
            // Whatever holds what follows (a page, the graphics driver), the process is gone soon: held, it kept its link to the
            // service, and the app opened again asked a window that was no more.
            crate::ipc::leave_from_now();
        }
        self.write_place(true);
        self.social.leave(&self.ctl);
        self.chat.leave(&self.ctl);
        crate::usage::flush(&self.ctl);
        crate::ipc::leaving_at(crate::ipc::At::Pages);
        if self.windowed && crate::window_up::test_word("leave") {
            crate::children::hang_here();
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if orbiters_ui::see_through::now().is_some() { egui::Rgba::TRANSPARENT.to_array() } else { theme::ink_950().to_normalized_gamma_f32() }
    }
}

impl App {
    /// A turn begins: said for whoever waits for the window ([`crate::window_up`]), with what it would come back on.
    fn say_where_it_stands(&mut self) {
        if !self.windowed {
            return;
        }
        crate::window_up::turn();
        let at = (self.page, self.settings.group());
        if self.page_said.replace(at) != Some(at) {
            crate::window_up::page(self.page_to_come_back_on(&self.ctl.view().settings));
        }
        crate::window_up::unsaved(self.projects.studio_unsaved() || self.sessions.editing() || self.chat.holds());
        if crate::window_up::test_word("turn") {
            crate::children::hang_here();
        }
    }

    /// Follows where the window is (`window_place`): what the person leaves is written at most once a second while it moves,
    /// and when it closes.
    fn follow_place(&mut self, ctx: &egui::Context, closing: bool) {
        if !self.windowed {
            return;
        }
        // Full screen for a video is not where the person left the window: what it was before stays kept.
        if ctx.input(|i| i.viewport().fullscreen == Some(true)) {
            return self.write_place(closing);
        }
        #[cfg(windows)]
        {
            if let Some(now) = crate::window_place::win::now(self.hwnd) {
                self.place.follow(now);
            }
        }
        #[cfg(not(windows))]
        {
            // Points on a Mac: what its windows are placed in.
            let (outer, minimized, scale) = ctx.input(|i| {
                let vp = i.viewport();
                // Wayland tells no window where it is: its size alone is kept, and the desktop places it.
                let rect = if cfg!(target_os = "linux") { vp.outer_rect.or_else(|| Some(Rect::from_min_size(pos2(0.0, 0.0), i.viewport_rect().size()))) } else { vp.outer_rect };
                (rect, vp.minimized == Some(true), i.pixels_per_point())
            });
            if let Some(r) = outer {
                let rect = crate::window_place::Px::new(r.left() as i32, r.top() as i32, r.right() as i32, r.bottom() as i32);
                let now = crate::window_place::Now { rect, scale, maximized: crate::window_place::maximized(ctx), minimized };
                #[cfg(target_os = "macos")]
                self.place.follow_animated(now, ctx.input(|i| i.time));
                #[cfg(not(target_os = "macos"))]
                self.place.follow(now);
            }
        }
        self.write_place(closing);
    }

    /// Writes the window's place when it changed (`now`: whatever the time since the last write).
    fn write_place(&mut self, now: bool) {
        if !self.windowed {
            return;
        }
        let due = now || self.place_written.is_none_or(|t| t.elapsed() >= std::time::Duration::from_secs(1));
        if let Some(p) = self.place.unwritten().filter(|_| due) {
            self.place_written = Some(std::time::Instant::now());
            if crate::window_place::save(&p) {
                self.place.wrote(p);
            }
        }
    }

    /// What must ALL hold for the window to close itself to the tray (`crate::window_rest`): safe by construction, the
    /// window closes only on an explicit list of idle facts, and any work of the window counts (every page `Job` and
    /// the few other threads that write: `pages::Working`), so a job added later blocks it without anyone listing it
    /// (SWEEP-18: a project copy, a Library move, a package update, a Toolkit install were cut by a list of busy
    /// things that did not name them).
    pub(crate) fn idle_facts(&self, ctx: &egui::Context, snap: &Snapshot) -> [(&'static str, bool); 14] {
        use crate::state::UploadState;
        [
            ("no work of the window runs (a job, a copy, a move, an install, a save, a scan)", pages::working_now() == 0), // i18n: not shown (a reason in code, never displayed)
            ("no upload prepares or sends", !snap.uploads.iter().any(|u| matches!(u.state, UploadState::Preparing | UploadState::Sending))), // i18n: not shown (a reason in code, never displayed)
            ("no reconstruction runs", snap.reconstruction.is_none()), // i18n: not shown (a reason in code, never displayed)
            ("nothing records or imports", !snap.is_capturing()), // i18n: not shown (a reason in code, never displayed)
            ("no clean-up runs", snap.cleanup.is_none()), // i18n: not shown (a reason in code, never displayed)
            ("no share is under way", !snap.capture_shares.iter().any(|j| j.outcome.is_none())), // i18n: not shown (a reason in code, never displayed)
            ("no call", snap.n4n0.calls.call.is_none()), // i18n: not shown (a reason in code, never displayed)
            ("no menu is open", !orbiters_ui::popup::any_open(ctx)), // i18n: not shown (a reason in code, never displayed)
            ("nothing is open on Home (a profile, the music page)", !self.home.holds()), // i18n: not shown (a reason in code, never displayed)
            ("nothing is open in Photos & captures or the captures (a picture, an editor, a viewer, a dialog)", !self.sessions.holds()), // i18n: not shown (a reason in code, never displayed)
            ("no world's page or Share window is open", !self.history.holds()), // i18n: not shown (a reason in code, never displayed)
            ("no event's or picture's window is open", !self.events.holds()), // i18n: not shown (a reason in code, never displayed)
            ("no dialog is open on Unity projects", !self.projects.holds()), // i18n: not shown (a reason in code, never displayed)
            // N4N0's chat up, something typed in it, Talk held: closing would lose them (verify-r21 8).
            ("N4N0's chat is closed, nothing is typed in it, Talk is not held", !self.chat.holds()), // i18n: not shown (a reason in code, never displayed)
        ]
    }

    /// Whether the window may rest to the tray as far as its own work goes (every fact of [`App::idle_facts`]).
    pub(crate) fn may_rest(&self, ctx: &egui::Context, snap: &Snapshot) -> bool {
        self.idle_facts(ctx, snap).iter().all(|(_, idle)| *idle)
    }

    /// Something of the window's holds the foreground (a sheet, a dialog, a viewer, a list, the first-use notice): the
    /// keyboard and the pointer are its own, and N4N0's chat stands aside (verify-r21 major 7). Each says so itself as it
    /// is shown (`orbiters_ui::front`, verify2-r21 M5); what a page holds in its own layer is added at once.
    pub(crate) fn modal_up(&self, ctx: &egui::Context) -> bool {
        let page = match self.page {
            Page::Home => self.home.modal_up(),
            Page::Sessions => self.sessions.holds(),
            Page::History => self.history.holds(),
            Page::Events => self.events.holds(),
            Page::Projects => self.projects.holds(),
            _ => false,
        };
        page || orbiters_ui::front::held(ctx)
    }

    /// A Mac's window held hidden: drawn only when it shows after all, or has something to show. Whether a game of the engine
    /// is in front.
    #[cfg(target_os = "macos")]
    fn follow_cover(&mut self, ctx: &egui::Context, focused: bool, native: crate::mac_cover::Native) -> bool {
        use crate::mac_cover::{look, woken, Step, LOOK_GAME};
        let told = Told::of(&self.ctl.view());
        if woken() || self.told.replace(told.clone()).is_some_and(|before| before != told) {
            self.cover.wake();
        }
        let (said, hidden) = ctx.input(|i| (i.viewport().minimized == Some(true), i.viewport().occluded == Some(true)));
        // eframe asks macOS once, as the window is made, and never again: it is told.
        let (minimized, correct) = self.cover.minimized(said, native.minimized);
        if let Some(is) = correct {
            ctx.send_viewport_cmd(ViewportCommand::Minimized(is));
        }
        if minimized {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(LOOK_GAME));
            return false;
        }
        match self.cover.step(self.rest_clock.elapsed().as_secs_f64(), hidden, focused, || look(native.id)) {
            Step::AsAsked => {}
            Step::Draw(again) => {
                // (asking for it asks for a frame now: only ever when this one is to be drawn)
                ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(again));
            }
            Step::Wait(again) => ctx.request_repaint_after(std::time::Duration::from_secs_f64(again)),
        }
        self.cover.game()
    }

    /// One look at the countdown to closing to the tray: the offer up, taken down, or the window closing (as its
    /// close button does, its page kept for the next window). Looked at again when the countdown needs it.
    fn follow_rest_with(&mut self, ctx: &egui::Context, snap: &Snapshot, minimized: bool) {
        use crate::window_rest::{Facts, Step, Where};
        if !self.windowed {
            return;
        }
        // Fast path: when the window is open (not minimized) and no rest timer/offer was active,
        // `Rest::step` is a guaranteed no-op — avoid the Win32 `SHQueryUserNotificationState` shell RPC
        // (~0.20 ms/frame) and the 14-item `idle_facts` scan on every active frame.
        if !minimized && !self.rest_tracking {
            return;
        }
        if minimized {
            self.rest_tracking = true;
        }
        let vrchat = snap.vrchat.running && snap.vrchat.runs_here();
        let may_need_desktop = minimized && snap.settings.close_minimized_window && vrchat;
        #[cfg(windows)]
        let desktop = may_need_desktop && crate::window_rest::card::can_show();
        #[cfg(not(windows))]
        let desktop = false;
        let now = self.rest_clock.elapsed().as_secs_f64();
        let now_ms = crate::wake_offer::now_ms();
        // What the desktop card confirms on the screen, and a Keep open pressed on it: read right before the look, so
        // that a press arriving before the close happens wins (verify2).
        #[cfg(windows)]
        let (card_shows, kept_on_desktop) = if minimized {
            (self.rest.offer(now, now_ms).is_some_and(|(o, _)| self.rest_card.shows() == Some(o.id)), self.rest_card.take_keep())
        } else {
            (false, false)
        };
        #[cfg(not(windows))]
        let (card_shows, kept_on_desktop) = (false, false);
        let facts = Facts {
            minimized,
            vrchat,
            seen_at: crate::window_rest::where_seen(snap.steamvr.running, snap.steamvr.overlay, snap.steamvr.headset_in_use, desktop),
            working: if may_need_desktop { !self.idle_facts(ctx, snap).iter().all(|(_, idle)| *idle) } else { false },
            on: snap.settings.close_minimized_window,
            shown_in_vr: snap.window_rest.shown,
            kept_in_vr: snap.window_rest.kept,
            card_shows,
            kept_on_desktop,
        };
        match self.rest.step(now, now_ms, &facts) {
            Step::Show(offer, Where::Vr) => self.ctl.window_rest(Some(offer)),
            Step::Show(_, Where::Desktop) | Step::Nothing => {}
            Step::Withdraw => {
                self.ctl.window_rest(None);
                #[cfg(windows)]
                self.rest_card.hide();
            }
            Step::Close => {
                #[cfg(windows)]
                self.rest_card.hide();
                self.ctl.window_rest(None);
                crate::window_rest::resume::save(&self.page_to_come_back_on(&self.ctl.view().settings));
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
        }
        // The desktop card shows its offer wherever a card can be seen (its countdown runs once Windows confirmed it);
        // where it cannot (a game in exclusive full screen), it is not drawn and the countdown pauses.
        #[cfg(windows)]
        match self.rest.offer(now, now_ms) {
            Some((offer, Where::Desktop)) if facts.seen_at == Some(Where::Desktop) => {
                self.rest_card.present(offer.id, ctx.pixels_per_point(), offer.left(now_ms), offer.seconds(now_ms));
            }
            _ => self.rest_card.hide(),
        }
        if !minimized {
            self.rest_tracking = false;
        }
        if let Some(t) = self.rest.next_look(now) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(t));
        }
    }
}

/// What the window shows of the service's state whatever its page (its side bar, Home): a change of it is drawn at once even
/// where the window is held hidden (mac_cover.rs). Nothing in it changes but when something happened.
#[cfg(target_os = "macos")]
#[derive(Clone)]
struct Told {
    vrchat: (bool, Option<String>, Option<String>),
    launcher: Arc<orbiters_core::launcher::LauncherState>,
    account: Arc<crate::state::AccountStatus>,
    settings: Arc<orbiters_core::settings::Settings>,
    capture: CaptureState,
    update: std::mem::Discriminant<UpdateState>,
    osc: (bool, bool, Option<u16>),
    lan: (std::mem::Discriminant<crate::state::LanLink>, Option<String>),
    call: bool,
}

#[cfg(target_os = "macos")]
impl Told {
    fn of(snap: &Snapshot) -> Told {
        Told {
            vrchat: (snap.vrchat.running, snap.vrchat.world.world_id.clone(), snap.vrchat.world.world_name.clone()),
            launcher: snap.launcher.arc(),
            account: snap.account.arc(),
            settings: snap.settings.arc(),
            capture: snap.capture.state,
            update: std::mem::discriminant(&snap.update.state),
            osc: (snap.osc.listening, snap.osc.advertising, snap.osc.port),
            lan: (std::mem::discriminant(&snap.lan.link), snap.lan.peer_label.clone()),
            call: snap.n4n0.calls.call.is_some(),
        }
    }
}

#[cfg(target_os = "macos")]
impl PartialEq for Told {
    fn eq(&self, other: &Told) -> bool {
        // (a part nothing changed is the very same one: looked into only where it is not)
        fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
            Arc::ptr_eq(a, b) || a == b
        }
        same(&self.launcher, &other.launcher)
            && same(&self.account, &other.account)
            && same(&self.settings, &other.settings)
            && (&self.vrchat, self.capture, self.update, self.osc, &self.lan, self.call) == (&other.vrchat, other.capture, other.update, other.osc, &other.lan, other.call)
    }
}

/// The Capture tab's name, as a window closed to the tray on it saved it and N4N0's assistant names it: it took its
/// place in Photos & captures (REQUEST21 5).
const CAPTURE_PAGE: &str = "Capture"; // i18n: not shown (the window's own page names)

/// Home's Groups section, as N4N0's assistant names it (REQUEST22 1): Home opens on it.
const GROUPS_SECTION: &str = "Groups"; // i18n: not shown (the window's own page names)

/// The page of a name [`App::follow_rest`] saved (its `Debug` name).
fn page_named(name: &str) -> Option<Page> {
    PAGES.into_iter().find(|p| format!("{p:?}") == name)
}

/// The filter of History a page name from before batch 1216 stands for: Visited worlds' (`Worlds`), Video history's
/// (`Videos`).
fn old_history_page(name: &str) -> Option<pages::history::Filter> {
    match name {
        "Worlds" => Some(pages::history::Filter::Worlds), // i18n: not shown (a page's name inside the program)
        "Videos" => Some(pages::history::Filter::Videos), // i18n: not shown (a page's name inside the program)
        _ => None,
    }
}

fn focus_recorded_video_id() -> Id {
    Id::unique("orbiters-focus-recorded-video")
}

fn request_focus_recorded_video(ctx: &egui::Context, path: std::path::PathBuf) {
    ctx.data_mut(|d| d.insert_temp(focus_recorded_video_id(), path));
    ctx.request_repaint();
}

fn take_focus_recorded_video(ctx: &egui::Context) -> Option<std::path::PathBuf> {
    ctx.data_mut(|d| d.remove_temp::<std::path::PathBuf>(focus_recorded_video_id()))
}

/// The window's pages, in the sidebar's order.
const PAGES: [Page; 8] = [Page::Home, Page::Social, Page::Projects, Page::Sessions, Page::History, Page::Events, Page::Automation, Page::Settings];

/// Shows the window and gives it focus (a second launch, tray, or desktop notification click).
fn bring_to_front(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
    ctx.send_viewport_cmd(ViewportCommand::Focus);
    ctx.request_repaint();
}

impl App {
    /// Restores from minimized/hidden and raises this window to the foreground (Win32 `ShowWindow` + `SetForegroundWindow`).
    fn raise_to_front(&self, ctx: &egui::Context) {
        bring_to_front(ctx);
        #[cfg(windows)]
        if self.hwnd != 0 {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW};
            let hwnd = HWND(self.hwnd as *mut std::ffi::c_void);
            // SAFETY: live Win32 handle owned by this process's window.
            unsafe {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    /// Routes a `ShowPage` target string (from a desktop notification click, tray, or overlay) directly to its page & element.
    #[cfg(test)]
    pub(crate) fn apply_route_for_test(&mut self, ctx: &egui::Context, page: &str) {
        let now = anim::time(ctx);
        if let Some(user_id) = page.strip_prefix("social-user:") {
            self.set_page(Page::Social, now);
            self.social.pick(pages::social::Conv::Person(user_id.to_string()));
        } else if let Some(item) = page.strip_prefix("feedback:").and_then(|id| id.parse().ok()) {
            self.set_page(Page::Home, now);
            self.home.open_feedback_talk(item);
        } else if page.starts_with("group:") {
            self.set_page(Page::Home, now);
            self.home.open_groups();
        } else if let Some(target) = page.strip_prefix("settings:") {
            self.open_settings(target, now);
        } else if let Some(name) = crate::controller::assistant::window_page(page) {
            self.go_named(name, now);
        }
    }

    /// Offscreen frames call this instead of eframe's `logic`.
    pub fn logic_offline(&mut self, ctx: &egui::Context) {
        pages::watch::follow_window(ctx);
        self.drain_notices(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pages::capture::Part;

    /// A window made anew comes back in the sub-tab of Settings it was in; the one that becomes see-through on that background's own settings.
    #[test]
    fn a_window_made_anew_comes_back_where_it_was_in_settings() {
        use orbiters_core::appearance::Background;
        let anew = |target: &str, background: Background| {
            let mut settings = orbiters_core::settings::Settings::default();
            settings.appearance.background = background;
            let mut app = App::offline(Arc::new(crate::screenshot::Still));
            app.open_settings(target, 0.0);
            let kept = app.page_to_come_back_on(&settings);
            let mut next = App::offline(Arc::new(crate::screenshot::Still));
            next.come_back(&kept);
            assert_eq!((next.page, next.settings.group()), (Page::Settings, app.settings.group()), "{kept}");
            kept
        };
        assert_eq!(anew("vr", Background::SeeThrough), "Settings>vr");
        assert_eq!(anew("appearance", Background::PatternWaves), "Settings>appearance");
        assert_eq!(anew("appearance", Background::SeeThrough), "Settings>appearance.see-blur");
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        app.come_back("History");
        assert_eq!((app.page, app.page_to_come_back_on(&Default::default()).as_str()), (Page::History, "History"), "and other pages by name, as an older window left it");
    }

    /// Batch 1230 (owner, 2026-12-20: "We can remove the splash screen"): the window's first frame is its page, at rest:
    /// Home's controls are there and the page stands where it ends, at full opacity, nothing over it. A page entered after
    /// that still comes in. (On main the first frame drew the splash alone: Home's "All tools" was not drawn, DPG-29.)
    #[test]
    fn the_window_opens_on_its_page_at_rest() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        widgets::watch_controls();
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        app.open_at_rest();
        let frame = |t: f64, app: &mut App| {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(t), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
            pages::page_motion(&ctx)
        };
        let first = frame(0.0, &mut app);
        assert_eq!((first.opacity, first.shift), (1.0, Vec2::ZERO), "the first frame: Home at rest");
        assert!(widgets::control(&ctx, "All tools").is_some(), "Home's controls are drawn at the first frame");
        let second = frame(1.0 / 60.0, &mut app);
        assert_eq!((second.opacity, second.shift), (1.0, Vec2::ZERO), "and it stays so");
        let third = frame(0.1, &mut app);
        assert_eq!((third.opacity, third.shift), (1.0, Vec2::ZERO), "within the opening's moment too");
        app.set_page(Page::Settings, 0.5);
        let entering = frame(0.5, &mut app);
        assert!(entering.opacity < 0.5, "a page entered later still comes in: {entering:?}");
    }

    /// New Year's fireworks keep away from behind the side menu's words, and not from the free strip between its pages and its statuses: the year
    /// and the mark burn there (`new-year-evening.wgsl`), and with all of the menu quiet they were never seen.
    #[test]
    fn fireworks_keep_away_from_the_side_menus_words_and_the_year_still_shows() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        app.open_at_rest();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(0.0), ..Default::default() };
        let mut output = ctx.run_ui(input, |ui| app.draw(ui));
        output.textures_delta.clear();
        let said: Vec<(String, egui::Pos2)> = output.shapes.iter().filter_map(|s| match &s.shape { egui::epaint::Shape::Text(t) if t.pos.x < SIDEBAR_W => Some((t.galley.text().to_owned(), t.visual_bounding_rect().center())), _ => None }).collect();
        let quiet: Vec<Rect> = orbiters_ui::background::words_now(&ctx).into_iter().flatten().collect();
        // Its middle is 318 points over the window's lower edge, and it is some 90 high.
        let year = Rect::from_center_size(pos2(132.0, 820.0 - 318.0), vec2(236.0, 90.0));
        assert!(!quiet.iter().any(|q| q.intersects(year)), "{quiet:?} over {year:?}");
        for words in ["Home", "Automation", "Settings"] {
            let at = said.iter().find(|(text, _)| text == words).expect(words).1;
            assert!(quiet.iter().any(|q| q.contains(at)), "{words} at {at:?}: {quiet:?}");
        }
        // Nor from behind a page's title and what stands right under it: both "Accounts" of Settings, in its list and over its cards.
        app.set_page(Page::Settings, 1.0);
        for time in [1.0, 3.0, 3.1] {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(time), ..Default::default() };
            output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
        }
        let quiet: Vec<Rect> = orbiters_ui::background::words_now(&ctx).into_iter().flatten().collect();
        let titles: Vec<egui::Pos2> = output.shapes.iter().filter_map(|s| match &s.shape { egui::epaint::Shape::Text(t) if t.galley.text() == "Accounts" => Some(t.visual_bounding_rect().center()), _ => None }).collect();
        assert!(titles.len() >= 2 && titles.iter().all(|at| quiet.iter().any(|q| q.contains(*at))), "{titles:?}: {quiet:?}");
    }

    /// Batch 1261: the mark's opening plays once for a window, from when its first frames are over: the window waits for none of it. It does
    /// not play again on another page, nor as the window comes back from the taskbar; at rest it asks for no frame.
    #[test]
    fn the_marks_opening_plays_once_for_each_window() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        app.open_at_rest();
        let mut time = 0.0;
        let mut frame = |app: &mut App, minimized: bool| {
            time += 1.0 / 60.0;
            let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(time), ..Default::default() };
            input.viewports.insert(egui::ViewportId::ROOT, egui::ViewportInfo { minimized: Some(minimized), ..Default::default() });
            let mut output = ctx.run_ui(input, |ui| app.draw(ui));
            output.textures_delta.clear();
            app.logo.is_playing()
        };
        let frames = (0..240).take_while(|_| frame(&mut app, false)).count() as f64 / 60.0;
        let len = f64::from(n4n0_logo::Duo::Typed.len());
        assert!((frames - len - OPENING_FOR).abs() < 0.08, "{frames} s of an opening of {len}");
        app.set_page(Page::Settings, 5.0);
        assert!(!(0..20).any(|_| frame(&mut app, false)), "another page");
        assert!(!(0..5).any(|_| frame(&mut app, true)) && !(0..20).any(|_| frame(&mut app, false)), "back from the taskbar");
    }

    /// Batch 1230: the first frame waits for its page, and for a background compiled for the first time only a moment
    /// (it fades in when it comes): a first run is not slower than the splash's.
    #[test]
    fn the_first_frame_waits_for_its_page_and_only_a_moment_for_its_background() {
        let ms = std::time::Duration::from_millis;
        assert!(!first_frame_now(false, true, None, ms(100)), "the page's lists are not in yet");
        assert!(first_frame_now(true, true, Some(ms(0)), ms(20)), "page and background ready");
        assert!(!first_frame_now(true, false, Some(ms(10)), ms(40)), "the background is nearly there");
        assert!(first_frame_now(true, false, Some(ms(30)), ms(60)), "the background comes later and fades in");
        assert!(first_frame_now(false, false, None, ms(250)), "never longer than its bound");
    }

    /// Batch 1230: what shows over the page at the window's first frame (the beta's notice) is there as it is too.
    #[test]
    fn the_notice_over_the_first_page_is_there_at_once() {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        assert!(!app.ctl.view().settings.usage.told_all(), "the notice shows");
        app.open_at_rest();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(0.0), ..Default::default() };
        let mut output = ctx.run_ui(input.clone(), |ui| app.draw(ui));
        output.textures_delta.clear();
        // The notice's way in, as it stands after that frame.
        let mut enter = 0.0;
        let mut output = ctx.run_ui(input, |ui| {
            anim::set_at_rest(ui.ctx(), false);
            enter = anim::spring_from(ui.ctx(), Id::unique("orbiters-usage-notice").with("enter"), [0.0], [1.0], Spring::SOFT)[0];
        });
        output.textures_delta.clear();
        assert_eq!(enter, 1.0, "the notice is in at the first frame");
    }

    /// The first run's notices hold no page, and Tab still comes to them first while nothing has the keyboard: Enter closes one, Escape none.
    #[test]
    fn tab_comes_to_the_first_run_s_notices_first() {
        use egui::{Event, Key, Modifiers};
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        orbiters_ui::widgets::watch_controls();
        let mut app = App::offline(Arc::new(crate::screenshot::Still));
        let mut time = 0.0;
        let mut run = |app: &mut App, frames: usize, key: Option<Key>| {
            for i in 0..frames {
                time += 1.0 / 60.0;
                let events = key.filter(|_| i == 0).map(|key| [true, false].map(|pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }).to_vec()).unwrap_or_default();
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(time), events, ..Default::default() };
                let mut output = ctx.run_ui(input, |ui| app.draw(ui));
                output.textures_delta.clear();
            }
        };
        run(&mut app, 60, None);
        for notice in ["usage", "diagnostics"] {
            let button = || orbiters_ui::widgets::control(&ctx, "Got it").map(|(r, _)| r);
            run(&mut app, 60, Some(Key::Escape));
            let at = button().unwrap_or_else(|| panic!("{notice}: Escape closed it"));
            run(&mut app, 3, Some(Key::Tab));
            let focused = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).map(|r| r.rect);
            assert!(focused.is_some_and(|r| at.expand(4.0).contains_rect(r)), "{notice}: Tab came to {focused:?}, its button is at {at:?}");
            run(&mut app, 60, Some(Key::Enter));
        }
        assert!(app.usage_told && app.diagnostics_told, "Enter closed both");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn interrupted_video_waits_for_the_window_to_return() {
        let mut app = App::offline(Arc::new(pages::capture::tests::Recorder::default()));
        let saved = |interrupted| Notice::VideoSaved { path: "video.mp4".into(), duration_s: 2, interrupted };
        let immediate = app.notices_for_focus(vec![saved(true), saved(false)], false);
        assert!(matches!(immediate.as_slice(), [Notice::VideoSaved { interrupted: false, .. }]));
        assert!(app.notices_for_focus(vec![], false).is_empty());
        assert_eq!(app.interrupted_videos.len(), 1);
        let mut canvas = crate::overlay::Canvas::zoomed(480, 180, 1.);
        for frame in 0..15 {
            let rgba = canvas.paint_ui(frame as f64 / 30., |ui| {
                app.drain_notices(ui.ctx());
                app.toasts.show(ui.ctx());
            });
            if frame == 14 {
                assert!(rgba.chunks_exact(4).any(|pixel| pixel[3] > 128));
                let cache = crate::pages::cache_root();
                std::fs::create_dir_all(&cache).unwrap();
                image::save_buffer(cache.join("interrupted-video.png"), rgba, 480, 180, image::ColorType::Rgba8).unwrap();
            }
        }
        assert!(app.interrupted_videos.is_empty());
        assert!(app.notices_for_focus(vec![], true).is_empty());
    }

    /// Ninth verification: a window macOS alone put back from the Dock (its picture there pressed) is told to eframe, which holds
    /// it minimized for ever otherwise, and drawn at once where it is held hidden too; a change of what it shows as well.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_window_put_back_from_the_dock_by_macos_is_drawn_again() {
        use crate::mac_cover::{woken, Native, WATCHING};
        let _watching = WATCHING.lock().unwrap_or_else(|e| e.into_inner());
        let _ = woken();
        let mut app = App::offline(Arc::new(pages::capture::tests::Recorder::default()));
        let ctx = egui::Context::default();
        let pass = |app: &mut App, said: bool, occluded: bool, native: bool| {
            let info = egui::ViewportInfo { minimized: Some(said), occluded: Some(occluded), ..Default::default() };
            let input = egui::RawInput { viewports: std::iter::once((egui::ViewportId::ROOT, info)).collect(), ..Default::default() };
            let out = ctx.run_logic(&input, |ctx| {
                app.follow_cover(ctx, false, Native { id: Some(u32::MAX), minimized: Some(native) });
            });
            out.viewport_commands.into_values().flatten().collect::<Vec<_>>()
        };
        assert!(pass(&mut app, true, true, true).is_empty(), "in the Dock: nothing to tell");
        assert_eq!(pass(&mut app, true, false, false), [ViewportCommand::Minimized(false)]);
        std::thread::sleep(std::time::Duration::from_millis(300));
        app.cover = Default::default();
        assert_eq!(pass(&mut app, true, true, false), [ViewportCommand::Minimized(false), ViewportCommand::RequestPaintWhileHidden], "held hidden too");
        // Told, and hidden for certain (its number is none macOS lists): no more frames, until what it shows changes.
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(pass(&mut app, false, true, false).is_empty());
        app.told.as_mut().unwrap().vrchat.0 ^= true;
        assert_eq!(pass(&mut app, false, true, false), [ViewportCommand::RequestPaintWhileHidden]);
        // Minimized by macOS alone (Command M): told as well.
        assert_eq!(pass(&mut app, false, false, true), [ViewportCommand::Minimized(true)]);
    }

    /// REQUEST21 5: the Capture tab left the sidebar; every way that opened it opens Photos & captures with its capture
    /// element open on the part it showed: a window closed to the tray on it, N4N0's assistant opening "the capture
    /// page", the sidebar's VRChats. Every other page's name still finds its page.
    #[test]
    fn every_link_of_the_capture_tab_opens_photos_and_captures_on_its_part() {
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        assert!(page_named(CAPTURE_PAGE).is_none(), "no Capture page any more");
        assert!(!PAGES.iter().any(|p| format!("{p:?}") == CAPTURE_PAGE));
        for p in PAGES {
            assert_eq!(page_named(&format!("{p:?}")), Some(p));
        }
        // Closed to the tray on Capture, or the assistant's "open the capture page" (its window name is the tab's).
        assert_eq!(crate::controller::assistant::window_page("page:Capture"), Some(CAPTURE_PAGE));
        let mut app = App::offline(ctl.clone());
        assert!(app.go_named(CAPTURE_PAGE, 1.0));
        assert_eq!(app.page, Page::Sessions);
        assert!(app.capture.is_open());
        assert_eq!(app.capture.revealing(), Some(Part::Actions));
        // The sidebar's VRChats: on the one pictures are taken in.
        let mut app = App::offline(ctl.clone());
        app.open_capture(Part::Vrchats, 1.0);
        assert_eq!(app.page, Page::Sessions);
        assert_eq!(app.capture.revealing(), Some(Part::Vrchats));
        // Another page's name: that page, the element left as it was.
        let mut app = App::offline(ctl);
        assert!(app.go_named("Events", 1.0));
        // A press on a flow's notification (batch 1237).
        app.apply_route_for_test(&egui::Context::default(), crate::controller::assistant::AUTOMATION);
        assert_eq!(app.page, Page::Automation);
        assert!(app.go_named("Events", 1.0));
        assert_eq!(app.page, Page::Events);
        assert!(!app.capture.is_open());
        assert!(!app.go_named("Nowhere", 1.0));
    }

    /// Batch 1216 [1]: Visited worlds and Video history became History. Every way that opened one of them opens History on
    /// its filter (a window closed to the tray on them, the assistant's app_worlds and app_videos), a card of N4N0's
    /// answers opens the world's page there, and the sidebar has one History where Visited worlds was.
    #[test]
    fn every_link_of_visited_worlds_and_video_history_opens_history_on_its_filter() {
        use orbiters_n4n0_core::intents::Page as AssistantPage;
        use pages::history::Filter;
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        assert_eq!(PAGES.iter().filter(|p| **p == Page::History).count(), 1);
        assert_eq!(PAGES.iter().position(|p| *p == Page::History), Some(4), "where Visited worlds was");
        for (asked, filter) in [(AssistantPage::AppWorlds, Filter::Worlds), (AssistantPage::AppVideos, Filter::Videos)] {
            let page = format!("page:{}", asked.window_name().unwrap());
            let name = crate::controller::assistant::window_page(&page).expect("a window page");
            let mut app = App::offline(ctl.clone());
            app.set_page(Page::Home, 0.5);
            assert!(app.go_named(name, 1.0), "{name}");
            assert_eq!((app.page, app.history.filter()), (Page::History, filter), "{name}");
        }
        // Closed to the tray on History: back on it, on the filter it had.
        let mut app = App::offline(ctl.clone());
        app.history.set_filter(Filter::Videos);
        assert!(app.go_named(&format!("{:?}", Page::History), 1.0));
        assert_eq!((app.page, app.history.filter()), (Page::History, Filter::Videos));
        // A card of N4N0's answers: the world's page, on History.
        let mut app = App::offline(ctl);
        app.chat_handoff(&egui::Context::default(), crate::chat_bar::Handoff::WorldPage { id: "wrld_1".into() }, 1.0);
        assert_eq!(app.page, Page::History);
    }

    /// verify-r22 Minor 4: N4N0's assistant's "open my groups" opens Home on its Groups section, and nothing more: the
    /// page's name carries no group and no write.
    #[test]
    fn the_assistant_opens_the_groups_section_and_nothing_more() {
        use orbiters_n4n0_core::intents::Page as AssistantPage;
        assert!(AssistantPage::AppGroups.on_window());
        assert_eq!(AssistantPage::of_key("app_groups"), Some(AssistantPage::AppGroups));
        let page = format!("page:{}", AssistantPage::AppGroups.window_name().unwrap());
        assert_eq!(crate::controller::assistant::window_page(&page), Some(GROUPS_SECTION));
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let mut app = App::offline(ctl);
        app.set_page(Page::History, 0.5);
        assert!(app.go_named(GROUPS_SECTION, 1.0));
        assert_eq!(app.page, Page::Home);
        let groups = app.home_mut().groups_mut();
        assert!(groups.reveal, "the section comes into view");
        assert!(groups.open.is_none() && groups.studio.is_none() && groups.flow.is_none(), "no group, no write");
    }

    /// Batch 1130 O: a 3D view left open on Photos & captures closes once the window has shown other pages for a minute
    /// (what it held comes back), not before (a look at Home and back finds it), not while its page shows, and not when
    /// closing would lose something (here: a picture of the view being saved). On the offscreen GPU (skipped without one).
    #[test]
    fn a_3d_view_left_unseen_for_a_minute_closes_and_gives_its_memory_back() {
        let Ok(gpu) = orbiters_ui::offscreen::Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let handles = crate::gpu::Handles::of_offscreen(&gpu);
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        let at = |app: &mut App, seconds: u64| {
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                app.let_go_of_unseen(ctx, start + std::time::Duration::from_secs(seconds));
            });
        };
        let minute = UNSEEN_FOR.as_secs();
        let none = std::env::temp_dir().join("orbiters-no-such-capture-b1130o");
        let mut app = App::offline(ctl);
        app.set_page(Page::Sessions, 1.0);
        app.sessions.open_view_of(&ctx, &handles, &none);
        at(&mut app, 0);
        at(&mut app, 10 * minute);
        assert!(app.sessions.has_view(), "its page shows: it stays");
        app.set_page(Page::Home, 2.0);
        at(&mut app, 10 * minute);
        at(&mut app, 11 * minute - 1);
        assert!(app.sessions.has_view(), "a look at another page: it stays");
        app.set_page(Page::Sessions, 3.0);
        at(&mut app, 11 * minute);
        app.set_page(Page::History, 4.0);
        at(&mut app, 11 * minute + 1);
        at(&mut app, 12 * minute);
        assert!(app.sessions.has_view(), "back on its page in between: the minute starts again");
        at(&mut app, 12 * minute + 1);
        assert!(!app.sessions.has_view(), "a minute on other pages: closed");
        // A picture of the view being saved: kept, whatever the time.
        app.set_page(Page::Sessions, 5.0);
        app.sessions.open_view_of(&ctx, &handles, &none);
        app.sessions.viewer_mut().expect("open").hold_for_test();
        at(&mut app, 13 * minute);
        app.set_page(Page::Home, 6.0);
        at(&mut app, 13 * minute);
        at(&mut app, 30 * minute);
        assert!(app.sessions.has_view(), "something would be lost: it stays");
    }

    #[test]
    fn projects_textures_left_unseen_for_a_minute_are_released() {
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let ctx = egui::Context::default();
        let start = std::time::Instant::now();
        let at = |app: &mut App, seconds: u64| {
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                app.let_go_of_unseen(ctx, start + std::time::Duration::from_secs(seconds));
            });
        };
        let minute = UNSEEN_FOR.as_secs();
        let mut app = App::offline(ctl);
        app.set_page(Page::Projects, 1.0);
        let tex = ctx.load_texture("test-project-thumb", egui::ColorImage::filled([64, 64], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        app.projects.put_thumb_for_test("avtr_test".into(), tex, 1);
        assert!(app.projects.has_unseen_textures());
        at(&mut app, 0);
        at(&mut app, 10 * minute);
        assert!(app.projects.has_unseen_textures(), "stays while Projects is open");
        app.set_page(Page::Home, 2.0);
        at(&mut app, 10 * minute);
        at(&mut app, 11 * minute - 1);
        assert!(app.projects.has_unseen_textures(), "stays before UNSEEN_FOR");
        at(&mut app, 11 * minute + 1);
        assert!(!app.projects.has_unseen_textures(), "released after UNSEEN_FOR away from Projects");
    }

    /// A minimized window gives back the decoded textures of every page, the one it shows included. (Those of a page left for a
    /// minute: `projects_textures_left_unseen_for_a_minute_are_released`.)
    #[test]
    fn a_minimized_window_drops_the_textures_of_the_page_it_shows() {
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let start = std::time::Instant::now();
        let mut app = App::offline(ctl);
        app.set_page(Page::Projects, 1.0);
        let tex = ctx.load_texture("shown-thumb", egui::ColorImage::filled([64, 64], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        let id = tex.id();
        app.projects.put_thumb_for_test("avtr_shown".into(), tex, 1);
        let mut minimized = egui::RawInput::default();
        minimized.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(true);
        let mut reclaimed = pages::lifecycle::Reclaimed::default();
        let _ = ctx.run_logic(&minimized, |ctx| {
            reclaimed = app.let_go_of_unseen(ctx, start);
        });
        assert!(!reclaimed.background_shed && app.projects.has_unseen_textures(), "minimized a moment ago: it stays");
        let _ = ctx.run_logic(&minimized, |ctx| {
            reclaimed = app.let_go_of_unseen(ctx, start + pages::lifecycle::HIDDEN_SHED_FOR);
        });
        assert!(reclaimed.background_shed, "minimized triggers background shed");
        assert!(!app.projects.has_unseen_textures(), "active page textures shed when minimized");
        assert!(ctx.tex_manager().read().meta(id).is_none(), "nothing else holds the texture");
    }

    /// A sheet, a dialog or a friend's card left open kept every page's pictures for as long as the window was away. On screen beside VRChat
    /// it still does: what it lies over would come back in front of the person.
    #[test]
    fn a_hidden_window_drops_its_pictures_whatever_it_has_open() {
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let start = std::time::Instant::now();
        let mut app = App::offline(ctl);
        app.set_page(Page::Projects, 1.0);
        let tex = ctx.load_texture("shown-thumb", egui::ColorImage::filled([64, 64], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        app.projects.put_thumb_for_test("avtr_shown".into(), tex, 1);
        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        snap.vrchat.running = true;
        let mut away = |app: &mut App, minimized: bool, after: std::time::Duration| {
            let mut reclaimed = pages::lifecycle::Reclaimed::default();
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                orbiters_ui::front::hold(ctx, egui::Id::unique("a-sheet"));
                assert!(app.modal_up(ctx));
                reclaimed = app.let_go_of_unseen_with(ctx, start + after, &snap, false, minimized, true);
            });
            reclaimed.background_shed
        };
        let (long, hidden) = (pages::lifecycle::BACKGROUND_SHED_FOR, pages::lifecycle::HIDDEN_SHED_FOR);
        assert!(!away(&mut app, false, std::time::Duration::ZERO) && !away(&mut app, false, long * 4), "on screen: what is open holds");
        assert!(app.projects.has_unseen_textures());
        assert!(!away(&mut app, true, long * 5));
        assert!(away(&mut app, true, long * 5 + hidden), "minimized: nothing holds");
        assert!(!app.projects.has_unseen_textures());
    }

    /// Minimized while a pass was still owed (in the middle of a movement): that pass came sooner than the clean-up's look at its
    /// timers, and the wait for the clean-up was lost with it.
    #[test]
    fn a_window_minimized_in_the_middle_of_a_movement_still_waits_for_its_clean_up() {
        let ctx = egui::Context::default();
        let mut app = App::offline(Arc::new(pages::capture::tests::Recorder::default()));
        let snap = Snapshot::new(orbiters_core::settings::Settings::default());
        let start = std::time::Instant::now();
        let waits = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = waits.clone();
        ctx.set_request_repaint_callback(move |asked| seen.lock().unwrap().push(asked.delay));
        let mut pass = |minimized: bool, ms: u64| {
            waits.lock().unwrap().clear();
            let _ = ctx.run_logic(&egui::RawInput::default(), |ctx| {
                app.let_go_of_unseen_with(ctx, start + std::time::Duration::from_millis(ms), &snap, false, minimized, true);
            });
            waits.lock().unwrap().last().copied()
        };
        pass(false, 0);
        ctx.request_repaint();
        assert_eq!(pass(true, 300), Some(std::time::Duration::ZERO), "the pass that was owed");
        let wait = pass(true, 400).expect("the clean-up's own pass is asked for again");
        assert!(wait >= pages::lifecycle::HIDDEN_SHED_FOR - std::time::Duration::from_millis(100) && wait <= pages::lifecycle::HIDDEN_SHED_FOR, "{wait:?}");
    }

    /// On a real GPU: a minimized window gives back what its background is drawn into and its pages' textures, by the driver's own
    /// count, and is drawn again when it is back.
    // wgpu exposes allocator reports on DX12 and Vulkan. Metal returns None for every frame.
    #[cfg(any(windows, target_os = "linux"))]
    #[test]
    fn a_minimized_window_gives_back_its_gpu_memory_and_is_drawn_again() {
        use orbiters_ui::offscreen::Offscreen;
        use pages::lifecycle::HIDDEN_SHED_FOR;

        let _gpu_lock = crate::gpu::testing::lock();
        let Ok(mut gpu) = Offscreen::new() else {
            eprintln!("no GPU adapter: skipped");
            return;
        };
        let handles = crate::gpu::Handles::of_offscreen(&gpu);
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        anim::set_live(&ctx, false);

        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let mut app = App::offline(ctl);
        app.set_gpu(handles.clone());

        let gpu_bytes = |g: &Offscreen| -> u64 {
            g.device()
                .generate_allocator_report()
                .map(|r| r.allocations.iter().map(|a| a.size).sum::<u64>())
                .unwrap_or(0)
        };
        // 1. A page's texture and the background, on the GPU.
        let tex = ctx.load_texture("gpu-thumb", egui::ColorImage::filled([64, 64], egui::Color32::WHITE), egui::TextureOptions::LINEAR);
        app.projects.put_thumb_for_test("avtr_gpu".into(), tex, 1);
        let mut settings = orbiters_core::settings::Settings::default();
        settings.appearance.background = orbiters_core::appearance::Background::PatternWaves;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 820.0));
        let input1 = egui::RawInput { screen_rect: Some(screen), time: Some(1.0), ..Default::default() };
        let motion = crate::appearance::Motion {
            animate: false,
            while_playing: false,
            reduced: false,
            focused: true,
            playing: false,
            resting: false,
        };
        let _ = gpu
            .frame(
                &ctx,
                input1,
                |ui| {
                    app.wallpaper.paint(ui.painter(), ui.max_rect(), &settings.appearance, motion);
                },
                true,
            )
            .expect("initial offscreen GPU frame");
        let _ = gpu.device().poll(eframe::wgpu::PollType::Poll);
        let before_gpu = gpu_bytes(&gpu);

        // 2. Minimize / occlude the window past HIDDEN_SHED_FOR -> immediate GPU + texture reclamation!
        let start = std::time::Instant::now();
        let mut min_input = egui::RawInput::default();
        min_input.viewports.entry(egui::ViewportId::ROOT).or_default().minimized = Some(true);
        let mut reclaimed = pages::lifecycle::Reclaimed::default();
        let _ = ctx.run_logic(&min_input, |ctx| {
            app.let_go_of_unseen(ctx, start);
            reclaimed = app.let_go_of_unseen(ctx, start + HIDDEN_SHED_FOR);
        });
        assert!(reclaimed.background_shed, "background shedding ran");
        assert!(reclaimed.textures_freed >= 1, "freed dropped egui textures directly on GPU: {reclaimed:?}");
        assert!(reclaimed.gpu_targets_freed >= 1, "freed background offscreen GPU target: {reclaimed:?}");
        let after_gpu = gpu_bytes(&gpu);
        // More than the small texture (64 KB at most as a GPU keeps it): the background's own went too.
        assert!(after_gpu + 128 * 1024 < before_gpu, "the GPU's memory comes back: before={before_gpu}, after={after_gpu}");

        // 3. Restoring the window re-hydrates background + textures cleanly and renders non-empty pixels.
        let input2 = egui::RawInput { screen_rect: Some(screen), time: Some(2.0), ..Default::default() };
        let image = gpu
            .frame(
                &ctx,
                input2,
                |ui| {
                    app.let_go_of_unseen(ui.ctx(), start + HIDDEN_SHED_FOR + std::time::Duration::from_secs(5));
                    app.wallpaper.paint(ui.painter(), ui.max_rect(), &settings.appearance, motion);
                },
                true,
            )
            .expect("restored offscreen GPU frame")
            .expect("captured image");
        assert!(
            image.pixels.iter().any(|p| p.r() != 0 || p.g() != 0 || p.b() != 0),
            "restored frame renders non-empty pixels cleanly"
        );
    }

    /// Batch 1297: a visit to Home, Social or Settings asks again for what Orbiters said no to; staying on one, or a visit to
    /// another page, does not.
    #[test]
    fn opening_a_page_of_the_accounts_features_has_them_asked_again() {
        let recorder = Arc::new(pages::capture::tests::Recorder::default());
        let opened = || recorder.features_opened.load(std::sync::atomic::Ordering::Relaxed);
        let mut app = App::offline(recorder.clone());
        use Page::*;
        for (page, times) in [(Home, 1), (Home, 1), (Projects, 1), (Social, 2), (Settings, 3), (Settings, 3), (History, 3), (Home, 4)] {
            app.set_page(page, 1.0);
            assert_eq!(opened(), times, "{page:?}");
        }
    }

    /// Batch 1220 item 1: clicking the sidebar Update pill transitions immediately on the click frame to "Updating…"
    /// before any service reply arrives, and rolls back cleanly if the service reports failure or a Windows block.
    #[test]
    fn sidebar_update_pill_gives_immediate_feedback_before_service_reply() {
        use crate::ipc::UpdateAction;
        use egui::{Event, PointerButton, RawInput};
        use std::sync::Mutex;

        struct UpdateRecorder {
            snap: Mutex<Snapshot>,
            actions: Mutex<Vec<UpdateAction>>,
        }
        impl crate::backend::Backend for UpdateRecorder {
            fn view(&self) -> Arc<Snapshot> { Arc::new(self.snap.lock().unwrap().clone()) }
            fn take_notices(&self) -> Vec<crate::controller::Notice> { Vec::new() }
            fn library_version(&self) -> u64 { 0 }
            fn attach(&self, _: &egui::Context) {}
            fn start_capture(&self) {}
            fn stop_capture(&self) {}
            fn pause_capture(&self, _: bool) {}
            fn start_test_capture(&self) {}
            fn import_raw_capture(&self, _: std::path::PathBuf) {}
            fn trash_session(&self, _: std::path::PathBuf) {}
            fn clean_up(&self, _: Vec<std::path::PathBuf>, _: Vec<std::path::PathBuf>) {}
            fn reconstruct(&self, _: std::path::PathBuf) {}
            fn stop_reconstruction(&self) {}
            fn unqueue_reconstruction(&self, _: std::path::PathBuf) {}
            fn send_to_mixer(&self, _: std::path::PathBuf, _: String) {}
            fn patch_settings(&self, _: serde_json::Value) {}
            fn n4n0(&self, _: crate::ipc::N4n0Command) {}
            fn sign_in(&self) {}
            fn reopen_sign_in(&self) {}
            fn cancel_sign_in(&self) {}
            fn sign_out(&self) {}
            fn request_worker_log(&self) {}
            fn worker_log(&self) -> Option<Vec<String>> { None }
            fn upload_pictures(&self, _: String, _: String, _: Vec<std::path::PathBuf>) {}
            fn upload_preview(&self, _: String, _: String, _: std::path::PathBuf) {}
            fn request_maps(&self) {}
            fn maps(&self) -> Option<crate::state::MapsMine> { None }
            fn frames(&self, _: crate::state::FrameChunk) {}
            fn headset(&self, _: bool) {}
            fn walk_boost(&self, _: f32) {}
            fn osc_reconnect(&self) {}
            fn updates(&self, action: UpdateAction) { self.actions.lock().unwrap().push(action); }
            fn quit(&self) {}
        }

        let mut snap = Snapshot::new(orbiters_core::settings::Settings::default());
        snap.update.enabled = true;
        snap.update.state = UpdateState::Ready { version: "0.3.16".into(), notes: String::new(), older: false, blocked: false };
        let rec = Arc::new(UpdateRecorder { snap: Mutex::new(snap), actions: Mutex::new(Vec::new()) });
        let ctl: Ctl = rec.clone();
        let mut app = App::offline(ctl);
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        anim::set_live(&ctx, false);

        let pill_id = Id::unique("sidebar-update");
        let run = |app: &mut App, t: f64, events: Vec<Event>| -> (Option<Rect>, String) {
            let input = RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 120.0))), time: Some(t), events, ..Default::default() };
            let mut rect = None;
            let mut out = ctx.run_ui(input, |ui| {
                let s = app.ctl.view();
                app.update_button(ui, &s, pos2(220.0, 40.0), 100.0, pill_id);
                rect = ui.ctx().read_response(pill_id).map(|r| r.rect);
            });
            out.textures_delta.clear();
            let texts: Vec<String> = out.shapes.iter().filter_map(|s| match &s.shape { egui::epaint::Shape::Text(t) => Some(t.galley.text().to_owned()), _ => None }).collect();
            (rect, texts.join(" "))
        };

        let (rect, texts) = run(&mut app, 0.5, vec![]);
        assert!(texts.contains(tr("Update")), "shows Update before click: {texts}");
        let center = rect.expect("pill rect").center();
        run(&mut app, 0.52, vec![Event::PointerMoved(center)]);
        run(&mut app, 0.53, vec![Event::PointerButton { pos: center, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        run(&mut app, 0.54, vec![Event::PointerButton { pos: center, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        assert_eq!(rec.actions.lock().unwrap().as_slice(), &[UpdateAction::Restart { now: false }]);

        // Next frame with unchanged Ready snapshot: already shows "Updating…" and ignores duplicate clicks!
        let (rect2, texts2) = run(&mut app, 0.55, vec![]);
        assert!(texts2.contains(tr("Updating…")), "immediate Updating… feedback on click frame: {texts2}");
        let c2 = rect2.expect("busy pill rect").center();
        run(&mut app, 0.56, vec![Event::PointerButton { pos: c2, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]);
        run(&mut app, 0.57, vec![Event::PointerButton { pos: c2, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]);
        assert_eq!(rec.actions.lock().unwrap().len(), 1, "disabled while starting update");

        // Rollback when service reports Windows blocked setup.
        rec.snap.lock().unwrap().update.state = UpdateState::Ready { version: "0.3.16".into(), notes: String::new(), older: false, blocked: true };
        let (_, texts3) = run(&mut app, 0.60, vec![]);
        assert!(texts3.contains(tr("Update")) && !texts3.contains(tr("Updating…")), "clean rollback on blocked error: {texts3}");
    }

    /// Batch 1220 item 2: focusing a newly recorded video works both when switching from another tab and when
    /// already on Photos & captures, scrolling directly to the video card and highlighting it.
    #[test]
    fn focus_recorded_video_switches_from_home_and_scrolls_when_already_on_gallery() {
        let ctl: Ctl = Arc::new(pages::capture::tests::Recorder::default());
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        anim::set_live(&ctx, false);

        let video_path = std::path::PathBuf::from(r"C:\made-up\Videos\2026-12-16 After The Rain.mp4");
        let mut app = App::offline(ctl);
        app.set_page(Page::Home, 0.5);

        // Case 1: From another tab (Home) -> switches to Photos & captures and focuses the video.
        request_focus_recorded_video(&ctx, video_path.clone());
        let taken = take_focus_recorded_video(&ctx).expect("queued focus request");
        app.focus_recorded_video(&ctx, &taken, 1.0);
        assert_eq!(app.page, Page::Sessions, "switched from Home to Photos & captures");
        assert_eq!(app.sessions.gallery_mut().focused_video_key(), Some(video_path.to_string_lossy().as_ref()));

        // Case 2: Already on Photos & captures (even after switching to another filter/video) -> re-focuses and refreshes.
        let second_video = std::path::PathBuf::from(r"C:\made-up\Videos\2026-12-16 Midnight Bar.mp4");
        app.focus_recorded_video(&ctx, &second_video, 2.0);
        assert_eq!(app.page, Page::Sessions, "remains on Photos & captures");
        assert_eq!(app.sessions.gallery_mut().focused_video_key(), Some(second_video.to_string_lossy().as_ref()));
    }
}

/// Takes the web pages asked for out of the frame's output, and leaves the rest of it (a text copied) where it is.
fn links_asked(ctx: &egui::Context) -> Vec<String> {
    ctx.output_mut(|out| {
        let mut links = Vec::new();
        out.commands.retain(|command| match command {
            egui::OutputCommand::OpenUrl(open) => {
                links.push(open.url.clone());
                false
            }
            _ => true,
        });
        links
    })
}

#[cfg(test)]
mod link_tests {
    /// A link clicked in a profile reaches the browser, once, and a text copied in the same frame is still copied.
    #[test]
    fn a_link_asked_for_in_a_frame_is_taken_once() {
        let ctx = egui::Context::default();
        let mut taken = Vec::new();
        let mut again = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.ctx().open_url(egui::OpenUrl::new_tab("https://example.com/me"));
            ui.ctx().copy_text("a name".into());
            taken.extend(super::links_asked(ui.ctx()));
            again.extend(super::links_asked(ui.ctx()));
        });
        out.textures_delta.clear();
        assert_eq!(taken, ["https://example.com/me"]);
        assert!(again.is_empty());
        assert!(matches!(out.platform_output.commands.as_slice(), [egui::OutputCommand::CopyText(t)] if t == "a name"));
    }
}
