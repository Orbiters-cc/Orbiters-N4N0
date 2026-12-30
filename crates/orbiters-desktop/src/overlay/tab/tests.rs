use super::*;
use crate::state::Snapshot;
use egui::{Pos2, RawInput, Rect, ViewportId, ViewportInfo};
use orbiters_core::settings::Settings;
use orbiters_n4n0_core::menu::{Page, Target};
use orbiters_ui::widgets;
use std::sync::Arc;

/// The tab as the overlay's loop runs it: SteamVR's events turned into egui's by the tab's own functions, a frame of Home.
struct Run {
    ctx: egui::Context,
    tab: Tab,
    ctl: Ctl,
    snap: Arc<Snapshot>,
    time: f64,
    /// What SteamVR's keyboard was asked to do, in order.
    keyboard: Vec<KeyboardCall>,
}

impl Run {
    fn new() -> Self {
        widgets::watch_controls();
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let mut snap = Snapshot::new(Settings::default());
        snap.steamvr.running = true;
        snap.steamvr.overlay = true;
        Self { ctx, tab: Tab::default(), ctl: Arc::new(crate::screenshot::Still), snap: Arc::new(snap), time: 0.0, keyboard: Vec::new() }
    }

    /// One turn: SteamVR's events for the tab, then its frame.
    fn turn(&mut self, steamvr: &[vr::Event]) {
        let mut events = Vec::new();
        for e in steamvr {
            if !self.tab.keyboard_mut().event(e, &mut events) {
                assert!(laser(e, &mut events), "not a laser event: {}", e.event_type);
            }
        }
        self.time += 1.0 / 60.0;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(self.time), events, ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(PPP), focused: Some(true), ..Default::default() });
        let (tab, snap, ctl) = (&mut self.tab, &self.snap, &self.ctl);
        let mut out = self.ctx.run_ui(input, |ui| tab.show(ui, snap, ctl));
        out.textures_delta.clear();
        self.keyboard.extend(self.tab.keyboard_after(&self.ctx));
    }

    fn settle(&mut self) {
        for _ in 0..60 {
            self.turn(&[]);
        }
    }

    /// The laser on `at` (in the tab's points), pressed and let go there, as SteamVR sends it: in its mouse scale's pixels from the
    /// bottom left.
    fn click(&mut self, at: Pos2) {
        let (x, y) = (at.x * PPP, PX[1] as f32 - at.y * PPP);
        self.turn(&[vr::Event::mouse_event(vr::event::MOUSE_MOVE, x, y, 0), vr::Event::mouse_event(vr::event::MOUSE_BUTTON_DOWN, x, y, 1)]);
        self.turn(&[vr::Event::mouse_event(vr::event::MOUSE_BUTTON_UP, x, y, 1)]);
        self.settle();
    }

    fn control(&self, label: &str) -> Option<Pos2> {
        widgets::control(&self.ctx, label).map(|(r, _)| r.center())
    }

    fn page(&mut self) -> Page {
        self.tab.home_mut().menu_host().map_or(Page::Home, |h| h.menu.page)
    }
}

/// SteamVR's laser counts in the overlay's mouse scale (the tab's pixels) from the bottom left; Home gets points from the
/// top left. Its thumbstick scrolls.
#[test]
fn the_laser_is_home_s_pointer_in_its_points() {
    let mut out = Vec::new();
    assert!(laser(&vr::Event::mouse_event(vr::event::MOUSE_MOVE, 0.0, PX[1] as f32, 0), &mut out));
    assert!(laser(&vr::Event::mouse_event(vr::event::MOUSE_BUTTON_DOWN, PX[0] as f32, 0.0, 1), &mut out));
    assert!(laser(&vr::Event::scroll_event(vr::event::SCROLL_SMOOTH, 0.0, -1.0), &mut out));
    assert!(!laser(&vr::Event::mouse_event(vr::event::FOCUS_LEAVE, 0.0, 0.0, 0), &mut out));
    match out.as_slice() {
        [Event::PointerMoved(top_left), Event::PointerButton { pos: bottom_right, pressed: true, .. }, Event::MouseWheel { delta, .. }] => {
            assert_eq!(*top_left, Pos2::ZERO);
            assert_eq!(*bottom_right, Pos2::new(SIZE.x, SIZE.y));
            assert_eq!(delta.y, -1.0);
        }
        other => panic!("{other:?}"),
    }
}

/// The owner's ask (batch 1130 P): the tab is the window's Home, the same page from the same code, working under the
/// laser: All tools and the way back, a feature's page and its way back.
#[test]
fn the_tab_is_the_window_s_home_under_the_laser() {
    let mut run = Run::new();
    run.settle();
    let all_tools = run.control("All tools").expect("Home's All tools, drawn in the tab");
    assert!(all_tools.x < SIZE.x && all_tools.y < SIZE.y, "within the tab: {all_tools:?}");
    run.click(all_tools);
    let back = run.control("Back to Home").expect("All tools opened under the laser");
    run.click(back);
    assert!(run.control("Back to Home").is_none(), "back on Home");
    // A feature's page (as its card opens it) and its own way back.
    let host = run.tab.home_mut().menu_host().expect("Home's menu");
    let _ = host.press(Target::Tracking);
    run.settle();
    assert_eq!(run.page(), Page::Tracking);
    let home = run.control("Home").expect("the feature page's way back");
    run.click(home);
    assert_eq!(run.page(), Page::Home);
}

/// A field of Home's takes SteamVR's keyboard: it opens when the laser presses the field, each key typed reaches it (a
/// Backspace takes one back), and Done lets the field go without a line break; the keyboard is asked to close only when it
/// was opened.
#[test]
fn a_field_types_with_steamvr_s_keyboard() {
    let mut run = Run::new();
    run.settle();
    run.tab.home_mut().feedback_mut().stage(Some("production/1"), false, &[]);
    let _ = run.tab.home_mut().menu_host().expect("Home's menu").press(Target::Suggest);
    run.settle();
    assert_eq!(run.page(), Page::Suggest);
    assert!(run.keyboard.is_empty(), "nothing asked of the keyboard yet: {:?}", run.keyboard);
    let send = run.control("Send").expect("Suggest's Send");
    run.click(Pos2::new(send.x - 300.0, send.y - 70.0));
    assert_eq!(run.keyboard, [KeyboardCall::Show], "the field pressed takes SteamVR's keyboard");
    let key = |typed: &str| vr::Event::keyboard_event(vr::event::KEYBOARD_CHAR_INPUT, typed);
    run.turn(&[key("H"), key("i"), key("x"), key("\u{8}"), key("!")]);
    run.settle();
    assert_eq!(run.tab.home_mut().feedback_mut().text(), "Hi!");
    run.turn(&[vr::Event::keyboard_event(vr::event::KEYBOARD_DONE, "")]);
    run.settle();
    assert_eq!(run.tab.home_mut().feedback_mut().text(), "Hi!", "Done is no line break in the field");
    assert!(!run.ctx.text_edit_focused(), "Done let the field go");
    assert_eq!(run.keyboard, [KeyboardCall::Show], "SteamVR closed its keyboard itself: nothing to ask");
    // Pressed again, then the tab hides: the keyboard it opened is to be closed.
    run.click(Pos2::new(send.x - 300.0, send.y - 70.0));
    assert_eq!(run.keyboard, [KeyboardCall::Show, KeyboardCall::Show]);
    assert!(run.tab.hidden(&run.ctl.clone()), "hidden with its keyboard open");
    assert!(!run.tab.hidden(&run.ctl.clone()), "once");
}

/// What Home sends to another page of the window opens it on the desktop (the service's ShowPage), with a word in the tab.
#[test]
fn another_page_of_the_window_opens_on_the_desktop() {
    #[derive(Default)]
    struct Pages(std::sync::Mutex<Vec<String>>);
    impl crate::backend::Backend for Pages {
        fn show_page(&self, page: &str) {
            self.0.lock().unwrap().push(page.to_string());
        }
        fn view(&self) -> Arc<Snapshot> {
            Arc::new(Snapshot::new(Settings::default()))
        }
        fn take_notices(&self) -> Vec<crate::controller::Notice> {
            Vec::new()
        }
        fn library_version(&self) -> u64 {
            0
        }
        fn attach(&self, _ctx: &egui::Context) {}
        fn start_capture(&self) {}
        fn stop_capture(&self) {}
        fn pause_capture(&self, _paused: bool) {}
        fn start_test_capture(&self) {}
        fn import_raw_capture(&self, _dir: std::path::PathBuf) {}
        fn patch_settings(&self, _patch: serde_json::Value) {}
        fn trash_session(&self, _dir: std::path::PathBuf) {}
        fn clean_up(&self, _trim: Vec<std::path::PathBuf>, _delete: Vec<std::path::PathBuf>) {}
        fn reconstruct(&self, _dir: std::path::PathBuf) {}
        fn stop_reconstruction(&self) {}
        fn unqueue_reconstruction(&self, _dir: std::path::PathBuf) {}
        fn send_to_mixer(&self, _dir: std::path::PathBuf, _title: String) {}
        fn sign_in(&self) {}
        fn reopen_sign_in(&self) {}
        fn cancel_sign_in(&self) {}
        fn sign_out(&self) {}
        fn request_worker_log(&self) {}
        fn worker_log(&self) -> Option<Vec<String>> {
            None
        }
        fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<std::path::PathBuf>) {}
        fn upload_preview(&self, _world_id: String, _world_name: String, _session: std::path::PathBuf) {}
        fn request_maps(&self) {}
        fn maps(&self) -> Option<crate::state::MapsMine> {
            None
        }
        fn n4n0(&self, _command: crate::ipc::N4n0Command) {}
        fn frames(&self, _chunk: crate::state::FrameChunk) {}
        fn headset(&self, _in_use: bool) {}
        fn walk_boost(&self, _strength: f32) {}
        fn osc_reconnect(&self) {}
        fn updates(&self, _action: crate::ipc::UpdateAction) {}
        fn quit(&self) {}
    }
    let pages = Arc::new(Pages::default());
    let ctl: Ctl = pages.clone();
    let ctx = egui::Context::default();
    orbiters_ui::install(&ctx);
    let mut tab = Tab::default();
    for go in [Go::VrchatAccount, Go::Projects, Go::Settings("n4n0"), Go::ExplorerPoints, Go::FreeSpace] {
        tab.go(&ctx, &ctl, &crate::state::Snapshot::new(Default::default()), go);
    }
    assert_eq!(*pages.0.lock().unwrap(), ["vrchat-account", "page:Projects", "settings:n4n0", "settings:account.explorer-points", "page:Sessions"]);
    // Each is a page the window opens (`App`'s ShowPage): the assistant's names for its pages.
    for page in ["page:Projects", "page:Sessions"] {
        assert!(crate::controller::assistant::window_page(page).is_some(), "{page}");
    }
}

/// No desktop file dialog is offered in the tab (nobody in the headset sees one, and the overlay's loop would wait on it);
/// the window keeps it.
#[test]
fn the_dashboard_offers_no_file_dialog() {
    assert!(!crate::pages::in_dashboard());
    assert!(crate::pages::on_dashboard(false, crate::pages::in_dashboard));
    assert!(!crate::pages::in_dashboard(), "only while the tab draws");
}

/// SteamVR's keyboard events: a key a character, Backspace and Enter as keys, a Done is Enter and lets the field go, a close
/// lets it go; anything else is not the keyboard's.
#[test]
fn steamvr_s_keyboard_events_are_keys() {
    let mut k = Keyboard::default();
    assert_eq!(k.follow(true), Some(KeyboardCall::Show));
    assert_eq!(k.follow(true), None);
    let mut out = Vec::new();
    assert!(k.event(&vr::Event::keyboard_event(vr::event::KEYBOARD_CHAR_INPUT, "a\u{8}\n"), &mut out));
    assert!(matches!(
        out.as_slice(),
        [Event::Text(a), Event::Key { key: Key::Backspace, pressed: true, .. }, Event::Key { key: Key::Backspace, pressed: false, .. }, Event::Key { key: Key::Enter, pressed: true, .. }, Event::Key { key: Key::Enter, pressed: false, .. }] if a == "a"
    ), "{out:?}");
    assert!(!k.event(&vr::Event::mouse_event(vr::event::MOUSE_MOVE, 0.0, 0.0, 0), &mut out));
    assert!(k.event(&vr::Event::keyboard_event(vr::event::KEYBOARD_CLOSED, ""), &mut out));
    assert_eq!(k.follow(false), None, "SteamVR closed it: nothing to ask");
}

/// Review of nightly.64, R4: the tab's background could not be made (its helper crashed, no device for a moment): it is asked for again a while later
/// at the same look, not only once the look changes. In tests no helper can start, so every picture fails at once.
#[test]
fn a_background_that_could_not_be_made_is_asked_for_again_later() {
    let snap = crate::screenshot::idle_snapshot(&Settings::default(), &[]);
    let mut backdrop = Backdrop::of(PX, PPP);
    backdrop.want(&snap, Instant::now());
    assert!(backdrop.coming.is_some(), "asked for");
    let began = Instant::now();
    while backdrop.coming.is_some() {
        assert!(backdrop.take().is_none());
        assert!(began.elapsed() < Duration::from_secs(10), "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
    let failed = backdrop.failed_at.expect("its failure kept");
    backdrop.want(&snap, failed + Duration::from_secs(1));
    assert!(backdrop.coming.is_none(), "not again at once");
    backdrop.want(&snap, failed + RETRY);
    assert!(backdrop.coming.is_some(), "asked for again once its time has gone by");
}

/// The owner's order in the headset: Play comes first, whole and without scrolling, its options beside its heading, then Where. The window, and SteamVR's tab with it, keeps
/// Where above Play.
#[cfg(target_os = "macos")]
#[test]
fn play_is_first_in_the_headset_alone() {
    for in_headset in [true, false] {
        let mut run = Run::new();
        run.snap = Arc::new(crate::screenshot::headset_home());
        if in_headset {
            run.tab = Tab::default().in_headset();
        }
        run.settle();
        let at = |label: &str| widgets::control(&run.ctx, label).map(|(r, _)| r);
        let options = at("Options");
        let (play, home) = (at("Play in VR"), at("Home world"));
        if in_headset {
            let (options, play, home) = (options.unwrap(), play.unwrap(), home.unwrap());
            assert!(options.bottom() <= play.top() + 4.0 && play.bottom() < home.top(), "{options:?} {play:?} {home:?}");
            assert!(play.top() > 0.0 && play.bottom() <= SIZE.y, "whole: {play:?}");
        } else {
            let home = home.unwrap();
            assert!(play.is_none_or(|play| home.bottom() < play.top()), "{home:?} {play:?}");
        }
    }
}
