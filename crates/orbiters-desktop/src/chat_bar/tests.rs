use super::layout::{self, Bar, Hit, Strip};
use super::morph::{Morph, FADE};
use super::*;
use crate::app::App;
use crate::backend::Backend;
use crate::pages::Page;
use crate::state::{N4n0Confirmation, N4n0Line, Snapshot};
use egui::{vec2, Event, Pos2, RawInput, ViewportId, ViewportInfo};
use orbiters_core::settings::Settings;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

// --- The morph ---

/// Steps a morph at 60 frames a second for `seconds`; how many frames it moved in.
fn run(m: &mut Morph, from: f64, seconds: f64, reduced: bool) -> (f64, u32) {
    let mut moving = 0;
    let frames = (seconds * 60.0).round() as u32;
    for f in 1..=frames {
        if m.step(from + f as f64 / 60.0, reduced) {
            moving += 1;
        }
    }
    (from + seconds, moving)
}

#[test]
fn the_morph_opens_in_about_a_quarter_second_and_then_rests() {
    let mut m = Morph::default();
    assert!(!m.step(0.0, false) && m.closed(), "at rest it asks for nothing");
    m.set_open(true);
    let mut t = 0.0;
    let mut reached = None;
    for f in 1..=60 {
        t = f as f64 / 60.0;
        m.step(t, false);
        if reached.is_none() && m.shape() >= 0.95 {
            reached = Some(t);
        }
    }
    let reached = reached.expect("it opens");
    assert!((0.12..=0.35).contains(&reached), "95 % open after {reached:.3} s");
    assert!(m.at_rest() && m.shape() == 1.0 && m.openness() == 1.0, "settled open within a second");
    assert!(!m.step(t + 1.0 / 60.0, false), "and asks for no more frames");
}

#[test]
fn the_morph_overshoots_a_little_and_never_goes_under_the_bar() {
    let mut m = Morph::default();
    m.set_open(true);
    let mut peak = 0.0f32;
    for f in 1..=60 {
        m.step(f as f64 / 60.0, false);
        peak = peak.max(m.shape());
    }
    assert!(peak > 1.0 && peak < 1.06, "a spring's settle, not a wobble: peak {peak}");
    m.set_open(false);
    for f in 61..=120 {
        m.step(f as f64 / 60.0, false);
        assert!(m.shape() >= 0.0, "closing lands on the bar");
    }
    assert!(m.closed());
}

#[test]
fn an_opening_turned_back_half_way_shrinks_from_where_it_is() {
    let mut m = Morph::default();
    m.set_open(true);
    let (t, _) = run(&mut m, 0.0, 0.06, false);
    let mid = m.shape();
    assert!(mid > 0.1 && mid < 0.9, "half-way: {mid}");
    // Esc (or a press beside it): back from there, no jump.
    m.set_open(false);
    m.step(t + 1.0 / 60.0, false);
    assert!((m.shape() - mid).abs() < 0.12, "continuous: {mid} then {}", m.shape());
    let (t, moving) = run(&mut m, t + 1.0 / 60.0, 0.6, false);
    assert!(moving > 5 && m.closed(), "back in the bar, in one motion");
    // And reversed again while closing.
    m.set_open(true);
    run(&mut m, t, 0.05, false);
    m.set_open(false);
    run(&mut m, t + 0.05, 0.5, false);
    assert!(m.closed() && m.shape() == 0.0);
}

#[test]
fn reduced_motion_fades_the_chat_without_a_morph() {
    let mut m = Morph::default();
    m.step(0.0, true);
    m.set_open(true);
    m.step(1.0 / 60.0, true);
    assert_eq!(m.shape(), 1.0, "the chat's own shape at once, no growth");
    assert!(m.alpha() > 0.0 && m.alpha() < 1.0, "fading in: {}", m.alpha());
    let (t, moving) = run(&mut m, 1.0 / 60.0, 0.5, true);
    assert!(moving <= (FADE * 60.0).ceil() as u32 + 1, "a quick fade: {moving} frames");
    assert_eq!((m.alpha(), m.openness()), (1.0, 1.0));
    m.set_open(false);
    run(&mut m, t, 0.5, true);
    assert!(m.closed() && m.shape() == 0.0 && m.alpha() == 0.0);
}

// --- The strip ---

const WINDOWS_BUTTONS: f32 = 4.0 + 44.0 * 3.0;
/// "Orbiters - N4N0" and its BETA chip end about here.
const NAME_END: f32 = 172.0;

fn windows_strip(width: f32, right_reserved: f32) -> Strip {
    let window = Rect::from_min_size(Pos2::ZERO, vec2(width, 820.0));
    Strip::new(window, 40.0, NAME_END, width - right_reserved)
}

#[test]
fn the_bar_is_centred_and_shrinks_with_the_window() {
    for (width, wanted) in [(1280.0, 512.0), (1040.0, 416.0), (900.0, 360.0)] {
        let s = windows_strip(width, WINDOWS_BUTTONS);
        let Bar::Full(bar) = s.bar else { panic!("{width}: a bar") };
        assert_eq!(bar.center().x, width / 2.0, "{width}: centred on the window");
        assert_eq!(bar.width(), wanted, "{width}");
        assert_eq!((bar.top(), bar.height()), (layout::BAR_TOP, layout::BAR_H));
        assert!(bar.left() >= NAME_END + layout::GAP && bar.right() <= width - WINDOWS_BUTTONS - layout::GAP, "{width}: clear of the name and the buttons");
    }
    // The narrowest window still has a bar, narrower.
    let Bar::Full(bar) = windows_strip(640.0, WINDOWS_BUTTONS).bar else { panic!("a bar at 640") };
    assert!(bar.width() >= layout::BAR_MIN && bar.width() < 360.0);
}

#[test]
fn a_crowded_strip_slides_the_bar_then_gives_a_button() {
    // A recording's Stop beside the window buttons: less room on the right.
    let stop = WINDOWS_BUTTONS + 12.0 + 150.0;
    let Bar::Full(bar) = windows_strip(760.0, stop).bar else { panic!("still a bar") };
    assert!(bar.right() <= 760.0 - stop - layout::GAP, "off-centre, in the room there is");
    let s = windows_strip(640.0, stop);
    let Bar::Icon(icon) = s.bar else { panic!("a button at 640 with Stop: {:?}", s.bar) };
    assert!(icon.left() >= NAME_END + layout::GAP && icon.right() <= 640.0 - stop - layout::GAP);
    assert_eq!(s.hit(icon.center()), Hit::Bar);
}

#[test]
fn every_part_of_the_strip_keeps_its_job_at_every_width() {
    for width in [1280.0, 1040.0, 900.0, 640.0] {
        let s = windows_strip(width, WINDOWS_BUTTONS);
        let bar = s.bar.rect();
        let y = 20.0;
        assert_eq!(s.hit(pos2(60.0, y)), Hit::Kept, "{width}: the name");
        assert_eq!(s.hit(pos2(bar.center().x, y)), Hit::Bar, "{width}: the bar");
        assert_eq!(s.hit(pos2(bar.left() - 4.0, y)), Hit::Drag, "{width}: left of the bar drags");
        assert_eq!(s.hit(pos2(bar.right() + 4.0, y)), Hit::Drag, "{width}: right of the bar drags");
        assert_eq!(s.hit(pos2(bar.center().x, 2.0)), Hit::Drag, "{width}: above the bar drags");
        assert_eq!(s.hit(pos2(bar.center().x, 37.0)), Hit::Drag, "{width}: under the bar drags");
        for i in 0..3 {
            assert_eq!(s.hit(pos2(width - 4.0 - 44.0 * (3 - i) as f32 + 22.0, y)), Hit::Kept, "{width}: window button {i}");
        }
        assert_eq!(s.hit(pos2(bar.center().x, 60.0)), Hit::Outside);
        assert!(s.free_until() < bar.left(), "the world's name stops before the bar");
    }
}

#[test]
fn a_mac_strip_keeps_its_three_buttons_at_the_left() {
    // A Mac's buttons take 82 points before the name; nothing is on the right but a margin.
    let window = Rect::from_min_size(Pos2::ZERO, vec2(900.0, 700.0));
    let s = Strip::new(window, 40.0, 82.0 + NAME_END - 16.0, 900.0 - 12.0);
    let Bar::Full(bar) = s.bar else { panic!() };
    assert_eq!(bar.center().x, 450.0);
    assert_eq!(s.hit(pos2(30.0, 20.0)), Hit::Kept, "the red, yellow and green buttons");
}

#[test]
fn the_shape_is_the_bar_at_rest_and_the_chat_open_and_one_rect_between() {
    let window = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 820.0));
    let bar = windows_strip(1280.0, WINDOWS_BUTTONS).bar.rect();
    let panel = layout::panel(window);
    assert_eq!(panel.center().x, 640.0);
    assert_eq!(panel.top(), bar.top(), "the chat hangs where the bar is");
    assert!(panel.bottom() <= 820.0 - layout::PANEL_MARGIN);
    assert_eq!(layout::shape(bar, panel, 0.0), (bar, layout::BAR_RADIUS));
    assert_eq!(layout::shape(bar, panel, 1.0), (panel, layout::PANEL_RADIUS));
    let mut last = bar;
    for k in 1..=20 {
        let (r, radius) = layout::shape(bar, panel, k as f32 / 20.0);
        assert!(r.contains_rect(last) || r.width() >= last.width(), "it only grows");
        assert!(r.top() == bar.top() && (r.center().x - 640.0).abs() < 0.01, "anchored at the top, centred");
        assert!(radius >= layout::BAR_RADIUS.min(layout::PANEL_RADIUS) - 0.01);
        last = r;
    }
    // The field rides inside the shape all the way.
    let composer = Rect::from_min_size(pos2(panel.left() + 16.0, panel.bottom() - 90.0), vec2(panel.width() - 32.0, 52.0));
    for k in 0..=20 {
        let t = k as f32 / 20.0;
        let (shape, _) = layout::shape(bar, panel, t);
        let composer_now = composer.translate(vec2(0.0, shape.bottom() - panel.bottom()));
        let f = layout::field(Rect::from_min_size(bar.min + vec2(30.0, 5.0), vec2(300.0, 18.0)), composer_now, t);
        assert!(shape.expand(1.0).contains_rect(f), "t {t}: {f:?} in {shape:?}");
    }
}

// --- The thread ---

fn line(who: N4n0Who, text: &str, at_ms: u64) -> N4n0Line {
    N4n0Line { who, text: text.into(), at_ms, streaming: false, refs: Vec::new() }
}

#[test]
fn the_thread_names_n4n0_once_a_run_and_lets_the_card_say_its_question() {
    let mut snap = Snapshot::new(Settings::default());
    let question = "N4N0 will do this if you say yes: Boop \"Sam\".";
    snap.n4n0.lines = vec![
        line(N4n0Who::You, "Boop Sam", 1),
        line(N4n0Who::N4n0, "Sure.", 2),
        line(N4n0Who::N4n0, "One moment.", 3),
        line(N4n0Who::Note, question, 4),
        line(N4n0Who::Error, "Can't reach Orbiters.", 5),
    ]
    .into();
    snap.n4n0.confirmations = vec![N4n0Confirmation { id: "1".into(), title: String::new(), summary: question.into(), approve_url: format!("{}1", orbiters_n4n0::status::LOCAL_APPROVAL) }];
    snap.n4n0.thinking = true;
    let items = panel::items(&snap.n4n0);
    assert!(matches!(items[1], panel::Item::N4n0 { first: true, .. }) && matches!(items[2], panel::Item::N4n0 { first: false, .. }));
    assert!(!items.iter().any(|i| matches!(i, panel::Item::Note(_))), "the question is the card's");
    assert!(matches!(items[3], panel::Item::Error { .. }));
    assert!(matches!(items[4], panel::Item::Thinking), "dots before an answer's first words");
    assert!(matches!(items.last(), Some(panel::Item::Confirm(_))), "the question waits at the end");
    snap.n4n0.lines.push(N4n0Line { streaming: true, ..line(N4n0Who::N4n0, "Booping", 6) });
    assert!(!panel::items(&snap.n4n0).iter().any(|i| matches!(i, panel::Item::Thinking)), "the answer arriving says it all");
}

// --- The window ---

/// What the window asked of N4N0, and the snapshot it shows.
struct Recorder {
    snap: Mutex<Arc<Snapshot>>,
    n4n0: Mutex<Vec<N4n0Command>>,
    patches: Mutex<Vec<serde_json::Value>>,
    signed_in: Mutex<u32>,
    launcher: Mutex<Vec<orbiters_core::launcher::Action>>,
    worn: Mutex<Vec<(String, String)>>,
    asked: Mutex<Vec<crate::controller::vrchat_data::Request>>,
    favorites: Mutex<Vec<String>>,
}

impl Recorder {
    fn new(snap: Snapshot) -> Arc<Self> {
        Arc::new(Self { snap: Mutex::new(Arc::new(snap)), n4n0: Mutex::default(), patches: Mutex::default(), signed_in: Mutex::new(0), launcher: Mutex::default(), worn: Mutex::default(), asked: Mutex::default(), favorites: Mutex::default() })
    }

    fn set(&self, f: impl FnOnce(&mut Snapshot)) {
        let mut s = (**self.snap.lock().unwrap()).clone();
        f(&mut s);
        *self.snap.lock().unwrap() = Arc::new(s);
    }

    /// What was sent to N4N0, but what the window says of what it shows ([`Recorder::presented`]).
    fn sent(&self) -> Vec<N4n0Command> {
        self.everything().into_iter().filter(|c| !matches!(c, N4n0Command::Presented { .. })).collect()
    }

    /// The questions said to be presented in this window, with whose they were.
    fn presented(&self) -> Vec<(u64, u64)> {
        self.everything().iter().filter_map(|c| if let N4n0Command::Presented { stamp: Some(Stamp { epoch, question: Some(q), surface: Surface::Window, .. }) } = c { Some((*epoch, *q)) } else { None }).collect()
    }

    fn everything(&self) -> Vec<N4n0Command> {
        self.n4n0.lock().unwrap().clone()
    }
}

impl Backend for Recorder {
    fn n4n0(&self, command: N4n0Command) {
        self.n4n0.lock().unwrap().push(command);
    }
    fn launcher(&self, action: orbiters_core::launcher::Action) -> bool {
        self.launcher.lock().unwrap().push(action);
        true
    }
    fn wear_avatar(&self, account: String, avatar: String) {
        self.worn.lock().unwrap().push((account, avatar));
    }
    fn world_favorites_read(&self) {
        self.favorites.lock().unwrap().push("read".into());
    }
    fn world_favorite(&self, _: &str, world: &str, group: Option<&str>, on: bool) {
        self.favorites.lock().unwrap().push(format!("{} {world} {group:?}", if on { "add" } else { "remove" }));
    }
    /// VRChat as a recording: a world's two public instances, an invite sent; nothing reaches VRChat.
    fn vrchat_data(&self, _scope: crate::controller::vrchat_data::Scope, request: crate::controller::vrchat_data::Request) -> crate::controller::vrchat_data::Result {
        use crate::controller::vrchat_data::{Request, Response};
        use orbiters_core::launcher::InstanceAccess;
        use orbiters_core::vrchat_api::{WorldInstance, WorldInstances};
        self.asked.lock().unwrap().push(request.clone());
        let instance = |id: &str, occupants: u32| WorldInstance {
            world: WORLD.into(),
            id: id.into(),
            access: InstanceAccess::Public,
            region: "eu".into(),
            occupants,
            capacity: Some(32),
            friends: None,
            full: false,
            closed: false,
            can_join: true,
        };
        Ok(match request {
            Request::WorldInstances { .. } => Response::WorldInstances(WorldInstances { items: vec![instance("111~region(eu)", 3), instance("222~region(eu)", 14)], unavailable: 0, remaining: Vec::new() }),
            Request::InviteSelf { .. } => Response::Invited,
            _ => Response::ListError(crate::controller::vrchat_data::ListError::SignInRequired),
        })
    }
    fn patch_settings(&self, patch: serde_json::Value) {
        self.patches.lock().unwrap().push(patch);
    }
    fn view(&self) -> Arc<Snapshot> {
        self.snap.lock().unwrap().clone()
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
    fn import_raw_capture(&self, _dir: PathBuf) {}
    fn trash_session(&self, _dir: PathBuf) {}
    fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
    fn reconstruct(&self, _dir: PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: PathBuf) {}
    fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
    fn sign_in(&self) {
        *self.signed_in.lock().unwrap() += 1;
    }
    fn reopen_sign_in(&self) {}
    fn cancel_sign_in(&self) {}
    fn sign_out(&self) {}
    fn request_worker_log(&self) {}
    fn worker_log(&self) -> Option<Vec<String>> {
        None
    }
    fn upload_pictures(&self, _world_id: String, _world_name: String, _paths: Vec<PathBuf>) {}
    fn upload_preview(&self, _world_id: String, _world_name: String, _session: PathBuf) {}
    fn request_maps(&self) {}
    fn maps(&self) -> Option<crate::state::MapsMine> {
        None
    }
    fn frames(&self, _chunk: crate::state::FrameChunk) {}
    fn headset(&self, _in_use: bool) {}
    fn walk_boost(&self, _strength: f32) {}
    fn osc_reconnect(&self) {}
    fn updates(&self, _action: crate::ipc::UpdateAction) {}
    fn quit(&self) {}
}

/// A signed-in member, the assistant on, every question answered.
fn ready() -> Snapshot {
    let mut s = Snapshot::new(Settings::default());
    s.settings.usage = orbiters_core::settings::UsageSettings::answer(true);
    s.settings.diagnostics = orbiters_core::settings::DiagnosticsSettings::answer(true);
    s.settings.n4n0.enabled = true;
    s.settings.n4n0.assistant = true;
    s.account.state = AccountState::SignedIn { username: "Sample".into() };
    s
}

/// The window, frame by frame (on N4N0's page, which reads nothing from this computer while nobody presses).
struct Window {
    ctx: egui::Context,
    app: App,
    backend: Arc<Recorder>,
    time: f64,
    size: egui::Vec2,
    /// The last frame asked for another.
    repaint: bool,
    /// Frames painted on the offscreen GPU (the page's blur made for real), when given.
    gpu: Option<orbiters_ui::offscreen::Offscreen>,
    /// Another program's window has the keyboard.
    away: bool,
}

impl Window {
    fn new(snap: Snapshot, width: f32) -> Self {
        Self::painted(snap, width, None)
    }

    /// The window, painted on `gpu` from its first frame when given.
    fn painted(snap: Snapshot, width: f32, gpu: Option<orbiters_ui::offscreen::Offscreen>) -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        orbiters_ui::widgets::watch_controls();
        let backend = Recorder::new(snap);
        let ctl: Ctl = backend.clone();
        let mut app = App::offline(ctl);
        // A quiet page with the bar (on Social the bar is Social's N4N0 row: `the_bar_becomes_socials_n4n0_row_and_back`).
        app.set_page(Page::History, 0.0);
        if let Some(gpu) = &gpu {
            app.set_gpu(crate::gpu::Handles::of_offscreen(gpu));
        }
        let mut w = Self { ctx, app, backend, time: 0.0, size: vec2(width, 820.0), repaint: false, gpu, away: false };
        w.settle();
        w
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_after(1.0 / 60.0, events);
    }

    fn frame_after(&mut self, seconds: f64, events: Vec<Event>) {
        self.time += seconds;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)), time: Some(self.time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), focused: Some(!self.away), ..Default::default() });
        input.focused = !self.away;
        input.events = events;
        let app = &mut self.app;
        if let Some(gpu) = self.gpu.as_mut() {
            gpu.frame_timed(&self.ctx, input, |ui| {
                app.logic_offline(ui.ctx());
                app.draw(ui);
            })
            .expect("a painted frame");
            return;
        }
        let mut out = self.ctx.run_ui(input, |ui| {
            app.logic_offline(ui.ctx());
            app.draw(ui);
        });
        // Nothing paints these frames.
        out.textures_delta.clear();
        self.repaint = out.viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.repaint_delay < std::time::Duration::from_secs(1));
    }

    fn settle(&mut self) {
        for _ in 0..90 {
            self.frame(Vec::new());
        }
    }

    /// Settled, with `there` true of what is drawn: a thread's answer comes when it comes, so frames are drawn until it did.
    fn settle_until(&mut self, there: impl Fn(&Self) -> bool) {
        self.settle();
        let asked = std::time::Instant::now();
        while !there(self) && asked.elapsed() < std::time::Duration::from_secs(30) {
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame(Vec::new());
        }
        self.settle();
    }

    fn press(&mut self, p: Pos2) {
        self.frame(vec![Event::PointerMoved(p), Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        self.frame(vec![Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    }

    /// A key pressed and let go (egui tells a repeat from a press by the keys it holds down).
    fn key(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![
            Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
            Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers },
        ]);
    }

    fn type_text(&mut self, text: &str) {
        self.frame(vec![Event::Text(text.into())]);
    }

    fn focused(&self) -> bool {
        self.ctx.memory(|m| m.has_focus(field_id()))
    }

    fn chat(&self) -> &ChatBar {
        self.app.chat()
    }

    fn strip(&self) -> Strip {
        let w = self.size.x;
        Strip::new(Rect::from_min_size(Pos2::ZERO, self.size), crate::pages::TITLE_H, NAME_END, w - WINDOWS_BUTTONS)
    }

    fn bar(&self) -> Rect {
        self.app.chat().strip().expect("the strip was drawn").bar.rect()
    }
}

#[test]
fn the_shortcut_opens_the_chat_with_the_keyboard_in_it() {
    let mut w = Window::new(ready(), 1280.0);
    assert!(!w.focused() && !w.chat().shows());
    w.key(Key::J, Modifiers::COMMAND);
    w.frame(Vec::new());
    assert!(w.focused() && w.chat().is_open(), "Ctrl+J: the chat, nothing said in it yet");
    w.type_text("hello");
    assert_eq!(w.chat().draft(), "hello");
    w.settle();
    assert!(w.focused(), "the field kept the keyboard on its way down");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::Ask { text, .. }) if text == "hello"), "{:?}", w.backend.sent());
    assert_eq!(w.chat().draft(), "", "sent and cleared");
}

#[test]
fn ctrl_k_stays_the_settings_search_s_and_ctrl_j_is_the_chat_s_on_every_page() {
    let mut w = Window::new(ready(), 1280.0);
    w.app.set_page(Page::Settings, w.time);
    w.settle();
    w.key(Key::K, Modifiers::COMMAND);
    w.frame(Vec::new());
    assert!(!w.focused() && !w.chat().shows(), "Ctrl+K on Settings is its search's");
    w.key(Key::J, Modifiers::COMMAND);
    w.frame(Vec::new());
    assert!(w.focused(), "Ctrl+J: the bar, on Settings too");
}

/// Verify-r21 blocker 2: what sends is a fresh press of Enter, never a held Enter's repeats (egui marks a press of a key
/// it holds down as a repeat), nor the Enter that comes in the same moment as a paste; the text then needs its own fresh
/// Enter.
#[test]
fn a_held_enter_or_a_paste_never_sends() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("hello");
    let enter = |pressed: bool| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    // Enter pressed (it sends) and held.
    w.frame(vec![enter(true)]);
    assert_eq!(w.backend.sent().len(), 1, "{:?}", w.backend.sent());
    // While it is held: a reply pasted, and the key's repeats.
    w.frame(vec![Event::Paste("yes".into()), enter(true)]);
    w.frame(vec![enter(true)]);
    w.frame(vec![enter(true)]);
    assert_eq!(w.backend.sent().len(), 1, "a held Enter's repeats sent {:?}", w.backend.sent());
    assert_eq!(w.chat().draft(), "yes");
    w.frame(vec![enter(false)]);
    // A paste and a fresh Enter in the same moment: the paste needs its own Enter.
    w.frame(vec![Event::Paste(" please".into()), enter(true), enter(false)]);
    assert_eq!(w.backend.sent().len(), 1, "a paste with an Enter in the same moment sent {:?}", w.backend.sent());
    assert_eq!(w.chat().draft(), "yes please");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::Ask { text, .. }) if text == "yes please"), "{:?}", w.backend.sent());
}

#[test]
fn shift_enter_starts_a_line_and_a_composing_input_method_keeps_its_enter() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("first");
    w.key(Key::Enter, Modifiers::SHIFT);
    w.type_text("second");
    assert_eq!(w.chat().draft(), "first\nsecond");
    assert!(w.backend.sent().is_empty());
    // Japanese: the Enter that commits the composition is the input method's.
    w.frame(vec![Event::Ime(egui::ImeEvent::Preedit { text: "にほん".into(), active_range_chars: None })]);
    w.frame(vec![
        Event::Ime(egui::ImeEvent::Commit("日本".into())),
        Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
        Event::Key { key: Key::Enter, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE },
    ]);
    assert!(w.backend.sent().is_empty(), "the committing Enter sends nothing");
    assert!(w.chat().draft().ends_with("日本"), "{:?}", w.chat().draft());
    w.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::Ask { text, .. }) if text == "first\nsecond日本"));
}

#[test]
fn esc_and_a_press_beside_the_chat_shrink_it_back_and_keep_what_was_typed() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("half a thought");
    for _ in 0..4 {
        w.frame(Vec::new());
    }
    assert!(w.chat().is_open());
    // Esc half-way: it turns back.
    w.key(Key::Escape, Modifiers::NONE);
    assert!(!w.chat().is_open());
    w.settle();
    assert!(!w.chat().shows() && !w.focused());
    assert_eq!(w.chat().draft(), "half a thought", "kept for later");
    assert_eq!(w.app.shown_page(), Page::History, "Esc was the chat's, not the page's");
    // Back, then a press on the page beside it.
    w.press(w.bar().center());
    w.type_text("!");
    w.settle();
    assert!(w.chat().is_open());
    w.press(pos2(20.0, 780.0));
    w.settle();
    assert!(!w.chat().shows(), "a press beside the chat closes it");
}

#[test]
fn the_page_gets_no_keys_presses_or_wheel_while_the_chat_has_them() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("x");
    w.settle();
    let panel = layout::panel(Rect::from_min_size(Pos2::ZERO, w.size));
    // The chat's area takes what is over it, the backdrop what is beside it: the page under it is never reached.
    assert_eq!(w.ctx.layer_id_at(panel.center()).map(|l| l.order), Some(Order::Middle));
    let beside = w.ctx.layer_id_at(pos2(30.0, 700.0)).expect("a layer");
    assert_ne!(beside, LayerId::background(), "the page does not get the wheel or a press beside the chat");
    // The title strip stays the window's: it drags beside the chat, its buttons work.
    assert_eq!(w.ctx.layer_id_at(pos2(1280.0 - 30.0, 20.0)), Some(LayerId::background()));
    assert_eq!(w.ctx.layer_id_at(pos2(80.0, 20.0)), Some(LayerId::background()));
}

#[test]
fn a_press_in_the_strip_reaches_what_is_there() {
    // One width: the layout's own test has them all (`every_part_of_the_strip_keeps_its_job_at_every_width`).
    let width = 900.0;
    let mut w = Window::new(ready(), width);
    let strip = w.strip();
    let bar = w.bar();
    assert_eq!(bar, strip.bar.rect(), "the bar where the layout says");
    // Beside the bar the strip is the window's (it drags it): the field does not take the keyboard.
    w.press(pos2(bar.left() - 10.0, 20.0));
    assert!(!w.focused(), "a press beside the bar");
    assert_eq!(w.ctx.layer_id_at(pos2(bar.left() - 10.0, 20.0)), Some(LayerId::background()), "the strip under the pointer");
    w.press(pos2(width - 4.0 - 44.0 * 2.5, 20.0));
    assert!(!w.focused(), "the minimise button");
    // The bar takes it.
    w.press(bar.center());
    w.frame(Vec::new());
    assert!(w.focused(), "a press on the bar gives it the keyboard");
    assert_eq!(w.ctx.layer_id_at(bar.center()).map(|l| l.order), Some(Order::Middle));
}

#[test]
fn a_conversation_under_way_opens_from_the_bar_and_stays_across_pages() {
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::You, "Turn on fast walk", 1), line(N4n0Who::N4n0, "Fast walk is on.", 2)].into();
    let mut w = Window::new(snap, 1280.0);
    w.press(w.bar().center());
    w.settle();
    assert!(w.chat().is_open(), "a press on the bar goes back to the conversation");
    w.type_text("thanks");
    w.app.set_page(Page::Settings, w.time);
    w.settle();
    assert!(w.chat().is_open() && w.chat().draft() == "thanks", "the chat and what is typed stay over another page");
    w.key(Key::Escape, Modifiers::NONE);
    w.app.set_page(Page::Home, w.time);
    w.settle();
    assert_eq!(w.chat().draft(), "thanks");
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert!(w.chat().is_open(), "Ctrl+J with a conversation: the chat itself");
}

#[test]
fn a_streamed_answer_flows_in_and_the_window_rests_after() {
    let mut w = Window::new(ready(), 1280.0);
    // (On New Year's Day fireworks rise over every background, and the window does not rest.)
    w.backend.set(|s| s.settings.new_year.want(false));
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("tell me");
    w.key(Key::Enter, Modifiers::NONE);
    w.backend.set(|s| {
        s.n4n0.thinking = true;
        s.n4n0.lines.push(line(N4n0Who::You, "tell me", 1));
    });
    w.settle();
    let long = "Here is a long answer that arrives a few words at a time, as the server streams it.";
    w.backend.set(|s| s.n4n0.lines.push(N4n0Line { streaming: true, ..line(N4n0Who::N4n0, &long[..20], 2) }));
    w.frame(Vec::new());
    assert!(w.repaint, "streaming asks for frames");
    w.backend.set(|s| {
        s.n4n0.thinking = false;
        let last = s.n4n0.lines.last_mut().unwrap();
        last.text = long.into();
        last.streaming = false;
    });
    w.settle();
    // Rest: the chat open, nothing moving, the field without the keyboard (a blinking caret asks for frames).
    w.ctx.memory_mut(|m| m.surrender_focus(field_id()));
    // The window's own decorations (the glow's drift) rest half a minute after the last input: past that, only what
    // moves asks for frames.
    for _ in 0..40 {
        w.frame_after(1.0, Vec::new());
    }
    assert!(w.chat().is_open(), "still open");
    assert!(!w.repaint, "an open chat at rest asks for no frames");
}

#[test]
fn a_question_is_answered_with_its_buttons() {
    let mut snap = ready();
    let question = "N4N0 will do this if you say yes: Boop \"Sam\".";
    snap.n4n0.lines = vec![line(N4n0Who::You, "Boop Sam", 1), line(N4n0Who::Note, question, 2)].into();
    snap.n4n0.confirmations = vec![N4n0Confirmation { id: "7".into(), title: String::new(), summary: question.into(), approve_url: format!("{}7", orbiters_n4n0::status::LOCAL_APPROVAL) }];
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let (yes, on) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Yes, do it")).expect("Yes is drawn");
    assert!(on);
    w.press(yes.center());
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::AskAnswer { yes: true, stamp: Some(Stamp { question: Some(7), .. }) })), "{:?}", w.backend.sent());
    // The next question: its own buttons.
    w.backend.set(|s| s.n4n0.confirmations = vec![N4n0Confirmation { approve_url: format!("{}8", orbiters_n4n0::status::LOCAL_APPROVAL), ..s.n4n0.confirmations[0].clone() }]);
    w.settle();
    let (no, _) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("No, leave it")).expect("No is drawn");
    w.press(no.center());
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::AskAnswer { yes: false, stamp: Some(Stamp { question: Some(8), .. }) })), "{:?}", w.backend.sent());
}

#[test]
fn signed_out_and_assistant_off_say_so_and_lead_to_the_fix() {
    let mut snap = ready();
    snap.account.state = AccountState::SignedOut;
    let mut w = Window::new(snap, 1280.0);
    w.press(w.bar().center());
    w.settle();
    assert!(w.chat().is_open(), "the bar opens on why N4N0 cannot answer");
    w.type_text("ignored");
    assert_eq!(w.chat().draft(), "", "nothing is typed for nobody");
    let (sign_in, _) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr(crate::pages::sign_in_words::SIGN_IN_ORBITERS)).expect("Sign in to Orbiters is offered");
    w.press(sign_in.center());
    assert_eq!(*w.backend.signed_in.lock().unwrap(), 1);

    let mut off = ready();
    off.settings.n4n0.assistant = false;
    let mut w = Window::new(off, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let (on, _) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Turn on the assistant")).expect("Turn on is offered");
    w.press(on.center());
    let patch = w.backend.patches.lock().unwrap().last().cloned().expect("settings patched");
    assert_eq!(patch["n4n0"]["assistant"], serde_json::json!(true), "{patch}");
}

// --- Verify-r21 fixes ---

fn local_question(n: u64, summary: &str) -> N4n0Confirmation {
    N4n0Confirmation { id: format!("n4n0-{n}"), title: String::new(), summary: summary.into(), approve_url: format!("{}{n}", orbiters_n4n0::status::LOCAL_APPROVAL) }
}

/// Blocker 1: the card's Yes and No name the question it shows, a typed reply names the question shown when it was
/// sent, and an answered card says so instead of offering its buttons again.
#[test]
fn every_answer_from_the_chat_names_the_question_it_was_shown() {
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::You, "Boop Sam", 1)].into();
    snap.n4n0.confirmations = vec![local_question(7, "N4N0 will do this if you say yes: Boop \"Sam\".")];
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let (yes, _) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Yes, do it")).expect("Yes is drawn");
    w.press(yes.center());
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::AskAnswer { yes: true, stamp: Some(Stamp { question: Some(7), .. }) })), "{:?}", w.backend.sent());
    w.settle();
    assert!(orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Yes, do it")).is_none(), "the card says the answer went");
    let sent_before = w.backend.sent().len();
    w.press(yes.center());
    assert_eq!(w.backend.sent().len(), sent_before, "an answered card answers nothing more");
    // A typed reply goes with the question shown.
    w.type_text("no");
    w.key(Key::Enter, Modifiers::NONE);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::Ask { text, stamp: Some(Stamp { question: Some(7), .. }) }) if text == "no"), "{:?}", w.backend.sent());
}

/// Verify3-r21 B3: the window says a question is presented once its card is in view in the open chat, once, and for the member
/// shown; not while the chat is closed, nor for a card scrolled away or one of another member's.
#[test]
fn a_question_is_said_to_be_presented_when_its_card_is_in_view() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 5;
    snap.n4n0.lines = vec![line(N4n0Who::You, "Boop Sam", 1)].into();
    snap.n4n0.confirmations = vec![local_question(7, "N4N0 will do this if you say yes: Boop \"Sam\".")];
    let mut w = Window::new(snap, 1280.0);
    w.settle();
    assert!(w.backend.presented().is_empty(), "the chat is closed: {:?}", w.backend.presented());
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert_eq!(w.backend.presented(), [(5, 7)]);
    w.settle();
    assert_eq!(w.backend.presented().len(), 1, "once");
    // The next one, as it comes into view.
    w.backend.set(|s| s.n4n0.confirmations = vec![local_question(8, "N4N0 will do this if you say yes: Boop \"Mira\".")]);
    w.settle();
    assert_eq!(w.backend.presented(), [(5, 7), (5, 8)]);
    // Another member's window starts again, closed.
    w.backend.set(|s| {
        s.n4n0.account_epoch = 6;
        s.n4n0.confirmations.clear();
    });
    w.settle();
    w.backend.set(|s| s.n4n0.confirmations = vec![local_question(9, "N4N0 will do this if you say yes: Boop \"Kira\".")]);
    w.settle();
    assert_eq!(w.backend.presented().len(), 2, "closed");
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert_eq!(w.backend.presented().last(), Some(&(6, 9)));
}

/// Verify4-r21 P6: a question longer than the chat is presented, and can be answered, once all of it came into view; its end alone
/// is not all of it.
#[test]
fn a_long_question_is_presented_once_it_was_read_whole() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 5;
    snap.n4n0.lines = vec![line(N4n0Who::You, "Copy it", 1)].into();
    snap.n4n0.confirmations = vec![local_question(7, &format!("N4N0 asks to copy to your clipboard: {}", "some words of it ".repeat(130)))];
    let mut w = Window::new(snap, 900.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let (yes, on) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Yes, do it")).expect("Yes, at its end");
    assert!(!on && w.backend.presented().is_empty(), "its end only was in view: {:?}", w.backend.presented());
    w.press(yes.center());
    assert!(w.backend.sent().is_empty(), "{:?}", w.backend.sent());
    // Up to its beginning, then down again.
    let middle = yes.center();
    let scroll = |w: &mut Window, y: f32| {
        for _ in 0..30 {
            w.frame(vec![Event::PointerMoved(middle), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, y), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
        }
        w.settle();
    };
    scroll(&mut w, 120.0);
    scroll(&mut w, -60.0);
    scroll(&mut w, -120.0);
    assert_eq!(w.backend.presented(), [(5, 7)]);
    let (yes, on) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Yes, do it")).expect("Yes");
    assert!(on);
    w.press(yes.center());
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::AskAnswer { yes: true, stamp: Some(Stamp { question: Some(7), .. }) })), "{:?}", w.backend.sent());
}

/// Verify4-r21 P9: the window's Talk let go names its press.
#[test]
fn the_windows_talk_names_the_press_it_lets_go() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 5;
    snap.n4n0.voice.installed = true;
    let mut w = Window::new(snap, 1280.0);
    w.settle();
    let talk = w.ctx.read_response(egui::Id::unique("chat-bar-talk")).expect("the bar's Talk").rect;
    w.frame(vec![Event::PointerMoved(talk.center())]);
    let button = |pressed| Event::PointerButton { pos: talk.center(), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    w.frame(vec![button(true)]);
    w.frame(vec![]);
    w.frame(vec![button(false)]);
    w.frame(vec![]);
    let talks: Vec<N4n0Command> = w.backend.sent().into_iter().filter(|c| matches!(c, N4n0Command::Talk { .. })).collect();
    let [N4n0Command::Talk { down: true, stamp: Some(pressed), press: None }, N4n0Command::Talk { down: false, stamp: None, press: Some(let_go) }] = talks.as_slice() else { panic!("{talks:?}") };
    assert_eq!(pressed.seq, *let_go);
}

/// M8: New conversation in the window names the conversation the last frame showed, and whose.
#[test]
fn the_windows_new_conversation_names_the_one_it_shows() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 5;
    snap.n4n0.conversation = 3;
    snap.n4n0.lines = vec![line(N4n0Who::You, "Hi", 1)].into();
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let (new, _) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("New conversation")).expect("New conversation");
    w.press(new.center());
    assert!(
        matches!(w.backend.sent().last(), Some(N4n0Command::NewConversation { conversation: Some(3), stamp: Some(Stamp { epoch: 5, .. }) })),
        "{:?}",
        w.backend.sent()
    );
}

/// While who is signed in is not known the chat says so and offers nothing; what is typed stays.
#[test]
fn signing_in_says_so_and_keeps_what_is_typed() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    w.type_text("hello");
    w.backend.set(|s| s.n4n0.signed_as = SignedAs::Unknown);
    w.settle();
    let snap = w.backend.view();
    assert_eq!(gate(&snap), Gate::SigningIn);
    assert_eq!(panel::status_line(&snap), orbiters_i18n::tr("Signing in…"));
    w.key(Key::Enter, Modifiers::NONE);
    assert!(w.backend.sent().is_empty(), "{:?}", w.backend.sent());
    assert_eq!(w.chat().draft(), "hello");
    // Signed out is another thing: it leads to the sign-in.
    w.backend.set(|s| s.account.state = AccountState::SignedOut);
    assert_eq!(gate(&w.backend.view()), Gate::SignedOut);
}

/// Blocker 3 (the window): another Orbiters account signed in (N4N0's account epoch moves): what was typed goes, with
/// the chat; the same account (pages changed, a reconnect) keeps it.
#[test]
fn what_was_typed_goes_with_the_orbiters_account() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("A's unsent words");
    w.settle();
    w.app.set_page(Page::Settings, w.time);
    w.backend.set(|s| s.account.state = AccountState::Checking { username: Some("Sample".into()) });
    w.settle();
    assert_eq!(w.chat().draft(), "A's unsent words", "the same account (a page changed, a reconnect)");
    w.backend.set(|s| s.n4n0.account_epoch += 1);
    w.settle();
    assert_eq!(w.chat().draft(), "", "another account: nothing of A's draft");
    assert!(!w.chat().shows());
    // Nor its undo steps.
    w.key(Key::J, Modifiers::COMMAND);
    w.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(w.chat().draft(), "", "Ctrl+Z brings nothing of A's back");
}

/// Major 7: a sheet over the page (Previous instances) or the first-use notice owns the keyboard: Ctrl+J opens no chat
/// under it, Esc is the sheet's; and a chat that was open stands aside when a sheet comes up over it.
#[test]
fn a_sheet_or_a_notice_over_the_page_owns_the_keyboard() {
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::N4n0, "Hi.", 1)].into();
    // Made-up launcher data: Where and its sheet show.
    snap.launcher = orbiters_core::launcher::sample().into();
    let mut w = Window::new(snap.clone(), 1280.0);
    w.app.set_page(Page::Home, w.time);
    w.settle();
    w.app.home_mut().launcher_mut().places.previous.stand_in(Vec::new(), "");
    w.settle();
    assert!(w.app.home_mut().launcher_mut().places.previous.is_up(), "the sheet is up (precondition)");
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert!(!w.chat().shows() && !w.focused(), "Ctrl+J under the sheet opens nothing");
    // (Esc there is the sheet's: the chat consumes no key under a modal, `under_a_modal_the_chat_takes_no_key`.)
    w.app.home_mut().launcher_mut().places.previous.stand_in_close();
    w.settle();
    // The chat open, then a sheet comes up: the chat stands aside (its draft kept).
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("kept");
    w.settle();
    assert!(w.chat().is_open());
    w.app.home_mut().launcher_mut().places.previous.stand_in(Vec::new(), "");
    w.settle();
    assert!(!w.chat().shows() && !w.focused(), "the chat stood aside");
    assert_eq!(w.chat().draft(), "kept");
    // The first-use notice over the page: the same.
    snap.settings.usage = Default::default();
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert!(!w.chat().shows() && !w.focused(), "Ctrl+J under the first-use notice opens nothing");
}

/// Major 7, at the chat's edge: under a modal, the chat takes none of the frame's keys (Esc, the shortcut, typing): the
/// modal drawn after it gets them all; without one, the open chat takes Esc and holds the keys back from the page.
#[test]
fn under_a_modal_the_chat_takes_no_key() {
    let ctx = egui::Context::default();
    let snap = ready();
    let mut chat = ChatBar::default();
    let keys = || {
        vec![
            Event::Key { key: Key::J, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::COMMAND },
            Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE },
            Event::Text("x".into()),
        ]
    };
    let run = |chat: &mut ChatBar, modal: bool| -> (bool, bool, bool) {
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))), ..Default::default() };
        input.events = keys();
        let mut seen = (false, false, false);
        let mut out = ctx.run_ui(input, |ui| {
            chat.before_page(ui.ctx(), &snap, modal);
            // What the page (and a modal on it) gets.
            seen = ui.input(|i| (i.key_pressed(Key::Escape), i.events.iter().any(|e| matches!(e, Event::Text(_))), i.key_pressed(Key::J)));
        });
        out.textures_delta.clear();
        seen
    };
    assert_eq!(run(&mut chat, true), (true, true, true), "a modal gets Esc, the shortcut and the typing");
    assert!(!chat.is_open());
    chat.open();
    assert_eq!(run(&mut chat, true), (true, true, true), "an open chat stands aside for a modal");
    assert!(!chat.is_open());
    chat.open();
    assert_eq!(run(&mut chat, false), (false, false, false), "no modal: the open chat has the keys");
}

/// Major 8: the window's automatic rest to the tray waits while the chat is up, holds a draft, or Talk is held.
#[test]
fn the_automatic_rest_waits_for_the_chat() {
    let mut w = Window::new(ready(), 1280.0);
    let chat_vetoes = |w: &Window| {
        let snap = w.backend.view();
        w.app.idle_facts(&w.ctx, &snap).iter().any(|(fact, idle)| fact.contains("N4N0's chat") && !*idle)
    };
    assert!(!chat_vetoes(&w), "nothing of the chat at rest");
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("a draft");
    w.settle();
    assert!(chat_vetoes(&w), "the chat up with a draft");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.chat().shows());
    assert!(chat_vetoes(&w), "the draft alone, the chat closed");
    let snap = w.backend.view();
    assert!(!w.app.may_rest(&w.ctx, &snap));
}

/// Minor 3: a draft longer than the composer adds no scroll region: the composer follows the caret.
#[test]
fn a_long_draft_follows_its_caret_without_a_second_scroll_region() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("start");
    for i in 0..14 {
        w.key(Key::Enter, Modifiers::SHIFT);
        w.type_text(&format!("line {i}"));
    }
    w.settle();
    assert!(w.chat().draft_offset() > 0.0, "the composer moved to its caret at the end");
    // The caret back at the start: the composer follows it up.
    let mut state = egui::TextEdit::load_state(&w.ctx, field_id()).expect("the field's state");
    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
    state.store(&w.ctx, field_id());
    w.settle();
    assert_eq!(w.chat().draft_offset(), 0.0);
}

/// Minor 5: a full conversation (its oldest lines dropped as new ones come) still lights the bar for a new answer.
#[test]
fn a_new_answer_lights_the_bar_in_a_full_conversation() {
    // The runtime keeps 60 lines: a full conversation, half of them answers.
    let mut snap = ready();
    snap.n4n0.lines = (0..60u64)
        .map(|i| N4n0Line { at_ms: 1000 + i, ..line(if i % 2 == 0 { N4n0Who::You } else { N4n0Who::N4n0 }, &format!("line {i}"), 0) })
        .collect::<Vec<_>>()
        .into();
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.chat().says_answered(&w.backend.view()), "seen with the chat open");
    // Two lines more, two dropped: as many answers as before, one of them new.
    w.backend.set(|s| {
        let mut lines: Vec<N4n0Line> = s.n4n0.lines.iter().skip(2).cloned().collect();
        lines.push(N4n0Line { at_ms: 5000, ..line(N4n0Who::You, "one more", 0) });
        lines.push(N4n0Line { at_ms: 5001, ..line(N4n0Who::N4n0, "a new answer", 0) });
        s.n4n0.lines = lines.into();
    });
    w.settle();
    assert!(w.chat().says_answered(&w.backend.view()), "the new answer lights the bar");
}

/// Major 9: the page's blur holds its GPU objects only while the chat shows: once it has closed, nothing is held,
/// over repeated cycles. On the offscreen GPU (skipped without one).
#[test]
fn the_blur_gives_its_gpu_objects_back_when_the_chat_has_closed() {
    use orbiters_ui::looks::{self, Fill, Looks};
    for frames in [Fill::Transparent, Fill::Glass] {
        // (On this thread alone: the tests beside it draw in the app's own.)
        looks::with(Looks { frames, ..Looks::ORBITERS }, || the_blur_is_given_back(frames));
    }
}

fn the_blur_is_given_back(frames: orbiters_ui::looks::Fill) {
    let Ok(gpu) = orbiters_ui::offscreen::Offscreen::new() else {
        eprintln!("no GPU adapter: skipped");
        return;
    };
    let textures = gpu.textures().clone();
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::N4n0, "Hi.", 1)].into();
    snap.settings.appearance.background = orbiters_core::appearance::Background::None;
    let mut w = Window::painted(snap, 1280.0, Some(gpu));
    for _ in 0..3 {
        w.key(Key::J, Modifiers::COMMAND);
        w.frame(Vec::new());
        assert_eq!(orbiters_ui::backdrop::count(&textures), 1, "there as the chat leaves the bar, {frames:?}");
        w.settle();
        assert_eq!(orbiters_ui::backdrop::count(&textures), 1, "the page blurred behind the open chat, {frames:?}");
        w.key(Key::Escape, Modifiers::NONE);
        w.settle();
        assert_eq!(orbiters_ui::backdrop::count(&textures), 0, "nothing held once closed, {frames:?}");
    }
}

/// Verify2 B1 (typed): "yes" typed and Enter pressed in the same moment while question 7 shows; question 8 arrives
/// before the next frame. What was sent is bound to the moment of the Enter: question 7, never 8.
#[test]
fn a_typed_reply_is_bound_to_the_question_shown_at_its_enter() {
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::You, "Boop Sam", 1)].into();
    snap.n4n0.confirmations = vec![local_question(7, "N4N0 will do this if you say yes: Boop \"Sam\".")];
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let enter = |pressed: bool| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    w.frame(vec![Event::Text("yes".into()), enter(true), enter(false)]);
    w.backend.set(|s| s.n4n0.confirmations = vec![local_question(8, "N4N0 will do this if you say yes: Boop \"Mira\".")]);
    w.frame(Vec::new());
    w.frame(Vec::new());
    let sent: Vec<Option<u64>> = w.backend.sent().iter().filter_map(|c| match c { N4n0Command::Ask { stamp, .. } => Some(stamp.and_then(|s| s.question)), _ => None }).collect();
    assert_eq!(sent, vec![Some(7)], "{:?}", w.backend.sent());
}

/// What is typed after an Enter in the same frame is the next message's.
#[test]
fn letters_after_an_enter_in_the_same_frame_are_the_next_message_s() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let enter = |pressed: bool| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    w.frame(vec![Event::Text("one".into()), enter(true), enter(false), Event::Text("two".into())]);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::Ask { text, .. }) if text == "one"), "{:?}", w.backend.sent());
    w.frame(Vec::new());
    assert_eq!(w.chat().draft(), "two");
}

/// A question is presented only where its card is in view: not while the chat is the bar, nor in the log of what N4N0 did.
#[test]
fn a_question_not_in_view_is_never_answered() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 4;
    snap.n4n0.lines = vec![line(N4n0Who::You, "Boop Sam", 1)].into();
    snap.n4n0.confirmations = vec![local_question(7, "N4N0 will do this if you say yes: Boop \"Sam\".")];
    let mut w = Window::new(snap, 1280.0);
    let last = |w: &Window| w.backend.sent().into_iter().rev().find_map(|c| match c { N4n0Command::Ask { stamp, .. } => stamp, _ => None }).unwrap();
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    w.app.chat_mut().show_log(true);
    w.settle();
    w.type_text("yes");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!((last(&w).question, last(&w).epoch), (None, 4), "what N4N0 did shows, not its question");
    w.settle();
    w.type_text("yes");
    w.key(Key::Enter, Modifiers::NONE);
    assert_eq!(last(&w).question, Some(7), "its card is back in view");
    let stamps: Vec<u64> = w.backend.sent().iter().filter_map(|c| match c { N4n0Command::Ask { stamp, .. } => stamp.map(|s| s.seq), _ => None }).collect();
    assert!(stamps.windows(2).all(|s| s[1] > s[0]), "each its own number: {stamps:?}");
}

/// Verify2 B3 (the window): letters and an Enter that come in the very frame another member's window state arrives were
/// typed into the last one's: nothing of them is sent or kept.
#[test]
fn what_arrives_with_the_next_member_s_state_was_typed_for_the_last_one() {
    let mut snap = ready();
    snap.n4n0.account_epoch = 4;
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.type_text("A's words");
    w.settle();
    w.backend.set(|s| s.n4n0.account_epoch = 5);
    let enter = |pressed: bool| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
    w.frame(vec![Event::Text(", and more".into()), enter(true), enter(false)]);
    w.settle();
    assert!(!w.backend.sent().iter().any(|c| matches!(c, N4n0Command::Ask { .. })), "{:?}", w.backend.sent());
    assert_eq!(w.chat().draft(), "");
}

// --- The window and the real service (the controller and N4N0's runtime), only the model faked: it is never asked ---

struct Real {
    ctx: egui::Context,
    app: App,
    ctl: crate::controller::Shared,
    time: f64,
}

impl Real {
    fn new() -> Self {
        let mut snap = ready();
        // A VRChat account of the sample's: N4N0 asks before it sets a status.
        snap.launcher = orbiters_core::launcher::sample().into();
        let ctl = crate::controller::Controller::new(snap.settings.clone());
        ctl.set_snapshot(snap);
        ctl.sign_in_for_test("a");
        ctl.assistant_actions_for_test(true);
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        orbiters_ui::widgets::watch_controls();
        let backend: Ctl = Arc::new(crate::backend::Local::new(ctl.clone()));
        let mut app = App::offline(backend);
        app.set_page(Page::Social, 0.0);
        let mut r = Self { ctx, app, ctl, time: 0.0 };
        r.settle();
        r
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 1.0 / 60.0;
        let mut input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 820.0))), time: Some(self.time), ..Default::default() };
        input.viewports.insert(ViewportId::ROOT, ViewportInfo { native_pixels_per_point: Some(1.0), focused: Some(true), ..Default::default() });
        input.events = events;
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| {
            app.logic_offline(ui.ctx());
            app.draw(ui);
        });
        out.textures_delta.clear();
    }

    fn settle(&mut self) {
        for _ in 0..60 {
            self.frame(Vec::new());
        }
    }

    fn open(&mut self) {
        let j = |pressed| Event::Key { key: Key::J, physical_key: None, pressed, repeat: false, modifiers: Modifiers::COMMAND };
        self.frame(vec![j(true), j(false)]);
        self.settle();
    }

    fn type_and_enter(&mut self, text: &str) {
        let enter = |pressed| Event::Key { key: Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(vec![Event::Text(text.into()), enter(true), enter(false)]);
    }

    /// Another surface (the overlay) says `text` to N4N0.
    fn elsewhere(&self, text: &str) {
        let stamp = Stamp { epoch: self.ctl.identity_epoch(), question: None, surface: Surface::Overlay, seq: orbiters_n4n0::next_input() };
        self.ctl.n4n0_command(N4n0Command::Ask { text: text.into(), stamp: Some(stamp) });
    }

    fn question(&self) -> Option<u64> {
        self.ctl.view().n4n0.confirmations.iter().rev().find_map(|c| c.local_question())
    }

    fn outcomes(&self) -> Vec<orbiters_n4n0_core::intents::Outcome> {
        self.ctl.view().n4n0.assistant.log.iter().map(|e| e.outcome).collect()
    }
}

/// Verify2 B1 through the window and the real service: yes typed and sent, or pressed, while question A shows, B asked
/// before it arrives: nothing of B is done, and B still waits; a yes typed on B is B's.
#[test]
fn a_reply_to_a_never_answers_b_through_the_real_service() {
    use orbiters_n4n0_core::intents::Outcome;
    let mut r = Real::new();
    r.elsewhere("put me in orange");
    let a = r.question().expect("N4N0 asks before it sets a status");
    r.open();
    let (yes, _) = orbiters_ui::widgets::control(&r.ctx, orbiters_i18n::tr("Yes, do it")).expect("A's card is drawn");
    // B is asked, and the window's next frame brings the yes typed at A.
    r.elsewhere("put me in red");
    let b = r.question().unwrap();
    assert_ne!(a, b);
    r.type_and_enter("yes");
    assert_eq!(r.question(), Some(b), "B still waits");
    assert!(!r.outcomes().iter().any(|o| matches!(o, Outcome::Done | Outcome::Failed)), "{:?}", r.outcomes());
    assert!(r.ctl.view().n4n0.lines.iter().any(|l| l.text.contains("asked something else")), "{:?}", r.ctl.view().n4n0.lines);
    // A press begun on A's card and let go on B's is neither's.
    let button = |pressed| Event::PointerButton { pos: yes.center(), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    r.settle();
    let (yes_b, _) = orbiters_ui::widgets::control(&r.ctx, orbiters_i18n::tr("Yes, do it")).expect("B's card is drawn");
    r.frame(vec![Event::PointerMoved(yes_b.center()), Event::PointerButton { pos: yes_b.center(), button: egui::PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
    r.elsewhere("put me in green");
    let c = r.question().unwrap();
    r.frame(vec![Event::PointerButton { pos: yes_b.center(), button: egui::PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
    let _ = button;
    assert_eq!(r.question(), Some(c), "C still waits");
    assert!(!r.outcomes().iter().any(|o| matches!(o, Outcome::Done | Outcome::Failed)));
    // No, on C, with C in view.
    r.settle();
    r.type_and_enter("no");
    assert_eq!(r.question(), None);
    assert_eq!(r.outcomes().last(), Some(&Outcome::Declined));
}

/// Verify2 B3 through the window and the real service: A's draft, sent as B takes over, does nothing as B; a command of
/// A's that arrives late is refused by the service whatever the window saw.
#[test]
fn a_s_draft_does_nothing_as_b_through_the_real_service() {
    let mut r = Real::new();
    r.open();
    r.frame(vec![Event::Text("turn on fast walk".into())]);
    r.settle();
    let epoch_a = r.ctl.identity_epoch();
    r.ctl.sign_in_for_test("b");
    assert_eq!(r.ctl.identity_epoch(), epoch_a + 1);
    r.type_and_enter("");
    r.settle();
    assert!(r.outcomes().is_empty() && !r.ctl.view().settings.walk_boost.enabled, "A's sentence ran as B");
    assert_eq!(r.app.chat().draft(), "");
    // As if the window had not seen B yet.
    let late = Stamp { epoch: epoch_a, question: None, surface: Surface::Window, seq: orbiters_n4n0::next_input() };
    r.ctl.n4n0_command(N4n0Command::Ask { text: "turn on fast walk".into(), stamp: Some(late) });
    assert!(r.outcomes().is_empty() && !r.ctl.view().settings.walk_boost.enabled);
    let lines = r.ctl.view().n4n0.lines.clone();
    assert!(lines.len() == 1 && !lines[0].text.contains("fast walk"), "a calm note, with nothing of A's: {lines:?}");
    // B's own.
    r.elsewhere("turn on fast walk");
    assert!(r.ctl.view().settings.walk_boost.enabled);
}

/// Verify3-r21 B3 through the window and the real service: the window's Yes counts once it presented the question, which it
/// does as its card shows; a press whose frame showed the card of no presented question answers nothing.
#[test]
fn a_yes_counts_once_the_card_showed_through_the_real_service() {
    use orbiters_n4n0_core::intents::Outcome;
    let mut r = Real::new();
    r.elsewhere("put me in orange");
    let question = r.question().expect("asked");
    // As a window that has drawn nothing of it would stamp it.
    let blind = Stamp { epoch: r.ctl.identity_epoch(), question: Some(question), surface: Surface::Window, seq: orbiters_n4n0::next_input() };
    r.ctl.n4n0_command(N4n0Command::AskAnswer { yes: true, stamp: Some(blind) });
    assert_eq!(r.question(), Some(question), "nothing showed it yet");
    r.open();
    let (no, _) = orbiters_ui::widgets::control(&r.ctx, orbiters_i18n::tr("No, leave it")).expect("its card");
    let button = |pressed| Event::PointerButton { pos: no.center(), button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    r.frame(vec![Event::PointerMoved(no.center())]);
    r.frame(vec![button(true)]);
    r.frame(vec![button(false)]);
    r.frame(Vec::new());
    assert_eq!(r.question(), None);
    assert_eq!(r.outcomes().last(), Some(&Outcome::Declined));
}

/// Verify3-r21 B5 through the real service's message handler: what a window or the overlay sent while it showed A (or as an
/// older process writes it, with no identity) shares, uploads, invites and starts nothing once B is signed in.
#[test]
fn what_was_sent_for_a_is_done_by_nobody_through_the_real_handler() {
    use crate::ipc::{Role, ToService};
    let service = crate::service::tests::service();
    let ctl = service.controller().clone();
    ctl.sign_in_for_test("a");
    let a = ctl.identity_epoch();
    ctl.sign_in_for_test("b");
    let entry = crate::controller::shares::remote_entry(Default::default());
    let request = crate::controller::shares::Request {
        id: "late".into(),
        server: orbiters_core::account::Server::current(),
        entry,
        extra: Vec::new(),
        operation: crate::controller::shares::Operation::Unshare(Default::default()),
    };
    let messages = |epoch: u64| {
        vec![
            ToService::CaptureShare { request: Box::new(request.clone()), epoch },
            ToService::UploadPictures { world_id: "wrld_1".into(), world_name: "W".into(), paths: vec!["x.png".into()], epoch },
            ToService::UploadPreview { world_id: "wrld_1".into(), world_name: "W".into(), session: "x".into(), epoch },
            ToService::Explorer { command: crate::controller::explorer::Command::ShareTo { offer: 1, recipients: vec![("usr_1".into(), "Sam".into())] }, epoch },
            ToService::SharedView { command: crate::ipc::SharedViewCommand::Share { contact: "c".into(), capture: 1, revision: 1, reach: 1.0, moved: [0.0; 2] }, epoch },
        ]
    };
    for epoch in [a, 0] {
        for message in messages(epoch) {
            // As it comes over the link; an older process' has no epoch at all.
            let mut json = serde_json::to_value(&message).unwrap();
            if epoch == 0 {
                json.as_object_mut().unwrap().remove("epoch").expect("it carries one");
            }
            let message: ToService = serde_json::from_value(json).unwrap();
            let what = format!("{message:?}");
            service.handle_for_test(Role::Window, message);
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while ctl.view().capture_shares.iter().any(|j| j.outcome.is_none()) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let view = ctl.view();
            assert!(view.uploads.is_empty(), "{what}");
            for job in view.capture_shares.iter() {
                let Some(crate::controller::shares::Outcome::Failed { message, .. }) = &job.outcome else { panic!("{what}: {:?}", job.outcome) };
                assert!(message.contains("signed in before"), "{what}: {message}");
            }
            assert!(view.shared_view.outgoing.is_none(), "{what}");
            ctl.update(|s| s.capture_shares.clear());
        }
    }
}

// --- Request23: Retry on a failed turn ---

fn failure(id: u64, at_ms: u64, retry_at_ms: u64, automatic: bool) -> orbiters_n4n0::TurnFailure {
    orbiters_n4n0::TurnFailure { id, at_ms, retry: true, retry_at_ms, automatic, admin_detail: None }
}

#[test]
fn a_failed_turn_offers_retry_on_its_own_line() {
    let mut snap = Snapshot::new(Settings::default());
    snap.n4n0.lines = vec![line(N4n0Who::You, "put me in orange", 1), line(N4n0Who::Error, "N4N0 is busy.", 2)].into();
    snap.n4n0.assistant.failure = Some(failure(9, 2, 0, false));
    assert!(matches!(panel::items(&snap.n4n0)[1], panel::Item::Error { failure: Some(f), .. } if f.id == 9));
    // Another error said since: the older line shows none.
    snap.n4n0.lines.push(line(N4n0Who::Error, "Something else.", 3));
    let items = panel::items(&snap.n4n0);
    assert!(matches!(items[1], panel::Item::Error { failure: Some(_), .. }) && matches!(items[2], panel::Item::Error { failure: None, .. }));
    // While N4N0 answers, no Retry.
    snap.n4n0.thinking = true;
    assert!(panel::items(&snap.n4n0).iter().all(|i| !matches!(i, panel::Item::Error { failure: Some(_), .. })));
    // The label counts the wait down, then says Retry.
    let f = failure(9, 2, 25_000, false);
    assert_eq!(f.label(0), "Retry in 25 s");
    assert_eq!(f.label(24_100), "Retry in 1 s");
    assert_eq!(f.label(25_000), "Retry");
    assert_eq!(failure(9, 2, 25_000, true).label(0), "Trying again in 25 s");
    assert_eq!(failure(9, 2, 240_000, false).label(0), "Retry in 4 min");
    assert_eq!(failure(9, 2, 7_200_000, false).label(0), "Retry in 2 h");
}

#[test]
fn the_chats_retry_is_one_send_a_press_and_waits_for_its_moment() {
    let mut snap = ready();
    snap.n4n0.lines = vec![line(N4n0Who::You, "put me in orange", 1), line(N4n0Who::Error, "N4N0 is busy.", 2)].into();
    snap.n4n0.assistant.failure = Some(failure(9, 2, now() + 3_600_000, false));
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let retry = |w: &Window| orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Retry")).is_some();
    assert!(!retry(&w), "it waits: its words say so");
    let waiting = orbiters_ui::widgets::control(&w.ctx, &failure(9, 2, now() + 3_600_000, false).label(now()));
    assert!(waiting.is_none_or(|(_, enabled)| !enabled), "disabled while it waits");
    let sent = w.backend.sent().len();
    if let Some((rect, _)) = waiting {
        w.press(rect.center());
    }
    assert_eq!(w.backend.sent().len(), sent, "too early");
    // Its moment: one press is one send, however often the button is pressed.
    w.backend.set(|s| s.n4n0.assistant.failure = Some(failure(9, 2, now().saturating_sub(1), false)));
    w.settle();
    let (rect, on) = orbiters_ui::widgets::control(&w.ctx, orbiters_i18n::tr("Retry")).expect("Retry is drawn");
    assert!(on);
    w.press(rect.center());
    w.press(rect.center());
    assert_eq!(w.backend.sent().iter().filter(|c| matches!(c, N4n0Command::RetryTurn { .. })).count(), 1);
    assert!(matches!(w.backend.sent().last(), Some(N4n0Command::RetryTurn { id: 9, stamp: Some(_) })), "{:?}", w.backend.sent());
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

// --- What an answer names (batch 1129 I) ---

const WORLD: &str = "wrld_0a1b2c3d-0000-4000-8000-000000000001";
const FRIEND: &str = "usr_0a1b2c3d-0000-4000-8000-0000000000a1";

/// A conversation whose answer names a world and a friend the tools gave with ids; VRChat closed, a VRChat account on show.
fn cited() -> Snapshot {
    use orbiters_n4n0::cited::Cited;
    let mut s = ready();
    s.vrchat.running = false;
    s.launcher.source = orbiters_core::launcher::Source::SignedIn { user_id: "usr_0a1b2c3d-0000-4000-8000-0000000000ff".into(), name: "me".into() };
    s.launcher.friends = vec![orbiters_core::launcher::Friend { id: FRIEND.into(), name: "Pebble".into(), ..Default::default() }].into();
    let refs = vec![
        Cited::World { id: WORLD.into(), name: "Sunset Chill House".into(), author: Some("Mira".into()), people: Some(4) },
        Cited::User { id: FRIEND.into(), name: "Pebble".into() },
    ];
    s.n4n0.lines = vec![line(N4n0Who::You, "good map for chilling with sun", 1), N4n0Line { refs, ..line(N4n0Who::N4n0, "Try Sunset Chill House, Pebble likes it.", 2) }].into();
    s
}

/// The chat open on `snap`'s conversation.
fn opened(snap: Snapshot) -> Window {
    let mut w = Window::new(snap, 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    assert!(w.chat().is_open());
    w
}

#[test]
fn an_answer_s_world_card_hands_the_world_to_home_and_play_stays_the_person_s() {
    let mut w = opened(cited());
    let (go, enabled) = orbiters_ui::widgets::control(&w.ctx, "Go there").expect("the world's card");
    assert!(enabled);
    w.press(go.center());
    // The chat goes, Home shows, and the world is handed to Where as a new instance of it (taken at Home's next frame,
    // by the previous instances' path: `destinations::tests::a_place_named_by_n4n0_is_where_s_choice_and_only_play_starts_it`).
    w.settle();
    assert!(!w.chat().is_open(), "put away: the person sees where it went");
    assert_eq!(w.app.shown_page(), Page::Home);
    assert!(w.backend.launcher.lock().unwrap().iter().all(|a| !matches!(a, orbiters_core::launcher::Action::Play { .. } | orbiters_core::launcher::Action::PlayAt { .. })), "nothing starts VRChat by itself");
    assert!(w.backend.sent().iter().all(|c| !matches!(c, N4n0Command::Ask { .. })), "nothing is said to N4N0 either");
}

#[test]
fn a_friend_s_card_opens_their_profile_for_the_account_on_show() {
    let mut w = opened(cited());
    let (profile, enabled) = orbiters_ui::widgets::control(&w.ctx, "Profile").expect("the friend's card");
    assert!(enabled);
    w.press(profile.center());
    w.settle();
    let sent = w.backend.launcher.lock().unwrap().clone();
    assert!(
        matches!(sent.as_slice(), [orbiters_core::launcher::Action::As { account, action }] if account == "usr_0a1b2c3d-0000-4000-8000-0000000000ff" && matches!(&**action, orbiters_core::launcher::Action::OpenProfile { id } if id == FRIEND)),
        "{sent:?}"
    );
    assert_eq!(w.app.shown_page(), Page::Home, "the profile opens over Home");
}

#[test]
fn a_card_s_main_action_says_why_it_cannot_be_done_and_does_nothing() {
    // VRChat runs: Where on Home takes no place. Signed out of VRChat (owner feedback on 0.3.13-dev.12: a greyed Profile was
    // a dead end): Profile opens the person's page on VRChat's website instead.
    let mut snap = cited();
    snap.vrchat.running = true;
    snap.launcher.source = orbiters_core::launcher::Source::default();
    let mut w = opened(snap);
    let (go, enabled) = orbiters_ui::widgets::control(&w.ctx, "Go there").expect("Go there drawn");
    assert!(!enabled, "Go there takes no press");
    w.press(go.center());
    w.settle();
    assert!(w.chat().is_open(), "nothing went anywhere");
    assert!(w.backend.launcher.lock().unwrap().is_empty());
    let (profile, enabled) = orbiters_ui::widgets::control(&w.ctx, "Profile").expect("Profile drawn");
    assert!(enabled, "Profile is never a dead button");
    super::cards::BROWSED.with(|b| b.borrow_mut().clear());
    w.press(profile.center());
    w.settle();
    assert_eq!(super::cards::BROWSED.with(|b| b.borrow().clone()), [format!("https://vrchat.com/home/user/{FRIEND}")]);
    assert!(w.backend.launcher.lock().unwrap().is_empty(), "nothing asked of the service");
}

/// A card's "…" opens its list over the chat, which stays: the list in front is the chat's own, not a page's menu that the
/// chat stands aside for (seen in the first picture of `--only chat-cards`: the chat closed under it).
#[test]
fn a_card_s_menu_opens_over_the_chat_and_the_chat_stays() {
    let mut w = opened(cited());
    let (more, enabled) = orbiters_ui::widgets::control(&w.ctx, "More").expect("a card's menu button");
    assert!(enabled);
    w.press(more.center());
    w.settle();
    assert!(w.chat().is_open(), "the chat stays under its card's menu");
    assert!(orbiters_ui::popup::any_open(&w.ctx), "the list is up");
    // A press elsewhere in the chat puts the list away, and the chat is still there.
    w.press(more.center() - vec2(300.0, 0.0));
    w.settle();
    assert!(w.chat().is_open() && !orbiters_ui::popup::any_open(&w.ctx));
}

// --- Round 2: every kind, and a world's instances ---

/// A folder of the test's own under the temporary folder, removed after.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new() -> Self {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("orbiters-chat-cards-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An answer naming an avatar, a picture, a project and an instance, as the tools gave them.
fn cited_more(dir: &std::path::Path) -> Snapshot {
    use orbiters_n4n0::cited::Cited;
    let mut s = cited();
    let picture = dir.join("VRChat_2026-11-28_21-04-10.png");
    std::fs::write(&picture, b"not decoded here").unwrap();
    let project = dir.join("Fox");
    std::fs::create_dir_all(&project).unwrap();
    let refs = vec![
        Cited::Avatar { id: "avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd".into(), name: "Fox Hoodie".into(), picture: None, from: None },
        Cited::Picture { path: picture.to_string_lossy().into(), world: "Rooftop Bar".into(), taken: 5 },
        Cited::Project { path: project.to_string_lossy().into(), name: "Fox".into(), unity: "2022.3.22f1".into(), category: "Avatars".into() },
        Cited::Instance { location: format!("{WORLD}:222~region(eu)"), world: "Sunset Chill House".into() },
    ];
    s.n4n0.lines = vec![line(N4n0Who::You, "my stuff", 1), N4n0Line { refs, ..line(N4n0Who::N4n0, "Fox Hoodie, your picture from Rooftop Bar, Fox, and Sunset Chill House.", 2) }].into();
    s
}

#[test]
fn an_avatar_s_card_wears_it_for_the_account_on_show() {
    let dir = Scratch::new();
    let mut w = opened(cited_more(&dir.0));
    let (wear, enabled) = orbiters_ui::widgets::control(&w.ctx, "Wear").expect("the avatar's card");
    assert!(enabled);
    w.press(wear.center());
    w.settle();
    assert_eq!(w.backend.worn.lock().unwrap().as_slice(), [("usr_0a1b2c3d-0000-4000-8000-0000000000ff".to_string(), "avtr_4432ea9b-729c-46e3-8eaf-846aa0a37fdd".to_string())]);
    assert!(w.chat().is_open(), "wearing stays in the chat: a notice says how it went");
}

#[test]
fn a_picture_s_and_a_project_s_cards_go_to_their_pages() {
    let dir = Scratch::new();
    let mut w = opened(cited_more(&dir.0));
    // Two "Open": the picture's (drawn first) and the project's; the registry keeps the last drawn, the project's.
    let (open, enabled) = orbiters_ui::widgets::control(&w.ctx, "Open").expect("an Open");
    assert!(enabled);
    w.press(open.center());
    w.settle();
    assert_eq!(w.app.shown_page(), Page::Projects, "the project's pane, in the Unity projects tab");
    assert!(!w.chat().is_open());
}

#[test]
fn a_world_s_card_lists_its_instances_and_invite_me_asks_for_that_one() {
    use crate::controller::vrchat_data::Request;
    let mut w = opened(cited());
    // Instances, as its menu's row does it (the rows of a menu are not noted for a test to find).
    w.app.chat_mut().expand_for_test(2, WORLD);
    w.settle_until(|w| orbiters_ui::widgets::control(&w.ctx, "Invite me").is_some());
    let asked = w.backend.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|r| matches!(r, Request::WorldInstances { world } if world == WORLD)), "{asked:?}");
    // The busiest first: Invite me on it asks VRChat for that very instance.
    let (invite, enabled) = orbiters_ui::widgets::control(&w.ctx, "Invite me").expect("the instances' rows");
    assert!(enabled);
    w.press(invite.center());
    w.settle_until(|w| w.backend.asked.lock().unwrap().iter().any(|r| matches!(r, Request::InviteSelf { .. })));
    let asked = w.backend.asked.lock().unwrap().clone();
    assert!(asked.iter().any(|r| matches!(r, Request::InviteSelf { world, instance } if world == WORLD && instance == "111~region(eu)")), "the last row drawn is the last instance listed: {asked:?}");
    assert!(w.chat().is_open(), "the list stays in the chat, the row says Invite sent");
}

/// Stream D's star on a world's card (its control, its path): the favourites are read once for it, a press puts the world in
/// them for the account signed in, and one already there shows filled with its list's name.
#[test]
fn a_world_s_card_has_the_favourites_star() {
    let me = "usr_0a1b2c3d-0000-4000-8000-0000000000ff";
    let mut snap = cited();
    snap.vrchat_login.user = Some(orbiters_core::vrchat_api::User { id: me.into(), ..Default::default() });
    snap.world_favorites = crate::world_favorites::Status { user: Some(me.into()), read: true, ..Default::default() };
    let mut w = opened(snap.clone());
    assert_eq!(w.backend.favorites.lock().unwrap().first().map(String::as_str), Some("read"));
    let (star, live) = orbiters_ui::widgets::control(&w.ctx, "Add to your VRChat favorites").expect("the world's star");
    assert!(live);
    w.press(star.center());
    w.settle();
    assert!(w.backend.favorites.lock().unwrap().iter().any(|f| f == &format!("add {WORLD} None")), "{:?}", w.backend.favorites.lock().unwrap());
    // Already a favourite: filled, its list named.
    let mut there = snap;
    there.world_favorites.groups = vec![("worlds1".into(), "Chill".into())];
    there.world_favorites.worlds = vec![orbiters_core::vrchat_api::WorldFavorite { id: "fvrt_1".into(), world: WORLD.into(), group: "worlds1".into() }];
    let w = opened(there);
    assert!(orbiters_ui::widgets::control(&w.ctx, "In your favorites: Chill").is_some());
}

/// Batch 1201 D round 4 (owner, 2026-12-03: "the N4N0 text field from the top bar [should] morph into becoming the N4N0 user
/// selection button here. Then when switching out of the Socials tab, it morphs back"). On Social the bar travels to the
/// N4N0 row and becomes it (one N4N0 at a time: the row is drawn once it has arrived); leaving, it travels back. With the
/// chat open (typing grows the bar into it), never the chat and the row at once; closed on Social, the bar docks.
#[test]
fn the_bar_becomes_socials_n4n0_row_and_back() {
    let mut w = Window::new(ready(), 1280.0);
    let t = w.time;
    w.app.set_page(Page::Social, t);
    w.frame(Vec::new());
    let early = crate::chat_bar::dock_progress(&w.ctx);
    assert!(early < 0.5, "on its way, not there at once: {early}");
    assert!(!crate::chat_bar::docked(&w.ctx), "no N4N0 row while the bar travels");
    // Every frame of the way there: exactly one N4N0 (the bar, the bar travelling, then the row), never two, never none.
    for n in 0..89 {
        w.frame(Vec::new());
        assert_eq!(crate::chat_bar::n4n0_shown(&w.ctx), 1, "frame {n} on the way to Social");
    }
    assert!(crate::chat_bar::docked(&w.ctx), "it became the row");
    let t = w.time;
    w.app.set_page(Page::History, t);
    for n in 0..60 {
        w.frame(Vec::new());
        assert_eq!(crate::chat_bar::n4n0_shown(&w.ctx), 1, "frame {n} on the way back");
    }
    let t = w.time;
    w.app.set_page(Page::Social, t);
    w.settle();
    let t = w.time;
    w.app.set_page(Page::History, t);
    w.frame(Vec::new());
    assert!(crate::chat_bar::dock_progress(&w.ctx) > 0.5, "on its way back from the row");
    w.settle();
    assert_eq!(crate::chat_bar::dock_progress(&w.ctx), 0.0, "the bar again");
    // The chat open as Social opens: it stays; closed, the bar docks.
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    let t = w.time;
    w.app.set_page(Page::Social, t);
    w.settle();
    assert!(!(w.chat().is_open() && crate::chat_bar::docked(&w.ctx)), "never the chat and the row at once");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(crate::chat_bar::docked(&w.ctx), "closed on Social: the bar becomes the row");
}

/// A window with the sample's friends, "Nova Sample" in a friends+ instance (their Select shows), signed in to VRChat.
fn window_with_friends(width: f32) -> (Window, orbiters_core::launcher::Place) {
    use orbiters_core::launcher::{InstanceAccess, Place, Presence, Source, Whereabouts};
    let mut data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    let place = Place {
        world_id: "wrld_00000000-0000-4000-8000-000000000a01".into(),
        world_name: "Lantern Garden".into(),
        world_picture: String::new(),
        instance_id: "77123~hidden(usr_00000000-0000-4000-8000-0000000000aa)~region(eu)".into(),
        access: InstanceAccess::FriendsPlus,
        region: "eu".into(),
    };
    for f in data.friends.iter_mut().filter(|f| f.name == "Nova Sample") {
        (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::World(place.clone()));
    }
    data.friends[0].look.icon = "https://api.vrchat.cloud/api/1/image/file_00000000-0000-4000-8000-000000000001/1/256".into();
    let mut snap = ready();
    snap.launcher = data.clone().into();
    snap.vrchat_login.allowed = true;
    snap.vrchat_login.user = Some(serde_json::from_value(serde_json::json!({ "id": me, "displayName": name })).unwrap());
    let mut w = Window::new(snap, width);
    let l = w.app.home_mut().launcher_mut();
    l.set_data(Arc::new(data));
    l.stand_in(1_795_000_000, "");
    l.places.stand_in(Some(crate::pages::launcher::destinations::HistoryView::default()), Vec::new(), None, true);
    (w, place)
}

/// Batch 1234 (owner: "when clicking Select I would like to be brought in the home tab scrolled to the top and have the
/// instance highlighted"): from Social, with Home left scrolled down and at its All tools, Select ends on Home itself, at its
/// top, the instance chosen, in view and lit for a moment; the light goes, the choice stays. The window at its usual width and
/// at its narrowest, where the friends list is a drawer and Where shows a card or two at a time.
#[test]
fn select_on_social_ends_on_home_with_the_instance_in_view() {
    use orbiters_ui::widgets::control;
    for width in [1280.0, 900.0] {
        let (mut w, place) = window_with_friends(width);
        w.app.set_page(Page::Home, w.time);
        w.settle();
        let top = control(&w.ctx, "Home world").expect("Where shows").0;
        for _ in 0..30 {
            w.frame(vec![Event::PointerMoved(pos2(400.0, 500.0)), Event::MouseWheel { source: egui::MouseWheelSource::Wheel, unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -60.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
        }
        w.settle();
        assert!(control(&w.ctx, "Home world").is_none_or(|(r, _)| r.top() < top.top() - 100.0), "{width}: Home scrolled down (precondition)");
        if width < 1000.0 {
            w.app.home_mut().open_all_tools();
            w.settle();
        }
        w.app.set_page(Page::Social, w.time);
        w.settle();
        let ctx = w.ctx.clone();
        let id = w.app.home_mut().launcher_mut().data_for_tests().friends.iter().find(|f| f.name == "Nova Sample").unwrap().id.clone();
        w.app.home_mut().launcher_mut().open_profile(&ctx, &id, Rect::from_min_size(pos2(600.0, 300.0), vec2(200.0, 50.0)));
        w.settle();
        let (at, _) = control(&w.ctx, "Select").expect("Select in the profile");
        w.press(at.center());
        for _ in 0..20 {
            w.frame(Vec::new());
        }
        assert_eq!(w.app.shown_page(), Page::Home, "{width}");
        let key = format!("previous:{}:{}", place.world_id, place.instance_id);
        assert_eq!(w.app.home_mut().launcher_mut().places.selected_key(), Some(key.as_str()), "{width}: chosen");
        let (card, _) = control(&w.ctx, "Lantern Garden").unwrap_or_else(|| panic!("{width}: its card is on the page of cards shown"));
        assert!((card.top() - top.top()).abs() < 8.0, "{width}: Home at its top: {card:?}, {top:?}");
        assert!(w.app.home_mut().launcher_mut().places.lighting(), "{width}: lit");
        w.settle();
        w.settle();
        w.settle();
        assert!(!w.app.home_mut().launcher_mut().places.lighting(), "{width}: for a moment");
        assert_eq!(w.app.home_mut().launcher_mut().places.selected_key(), Some(key.as_str()), "{width}: still chosen");
    }
}

/// Batch 1234: each row of the Notifications list and of the Automation tab starts with who it is about: their picture where
/// the friends list has it, their initial where it does not, both people of a rule about two.
#[test]
fn every_automation_row_starts_with_its_persons_picture() {
    use orbiters_n4n0_core::automations::{Act, Person, Rule, SetBy, Trigger};
    use orbiters_n4n0_core::watches::{Watch, When};
    let (mut w, _) = window_with_friends(1280.0);
    let data = w.app.home_mut().launcher_mut().data_for_tests();
    let orbiters_core::launcher::Source::SignedIn { user_id: me, .. } = data.source.clone() else { unreachable!() };
    let people: Vec<Person> = data.friends.iter().take(3).map(|f| Person::new(&f.id, &f.name)).collect();
    let pictured = data.friends[0].look.icon.clone();
    let texture = w.ctx.load_texture("face", egui::ColorImage::filled([8, 8], egui::Color32::RED), egui::TextureOptions::LINEAR);
    w.app.home_mut().launcher_mut().provide_picture(&pictured, texture);
    let gone = Person::new("usr_00000000-0000-4000-8000-0000000000ff", "Gone Friend");
    let watch = |id: u64, p: &Person| Watch { by: SetBy::Me, id, account: me.clone(), friend: p.id.clone(), name: p.name.clone(), when: When::Online, every: true, made_at: 1, armed: true, fired: 0, contains: None, on: id != 2 };
    w.backend.set(|s| {
        s.friend_watch.watches = vec![watch(1, &people[0]), watch(2, &people[1]), watch(3, &gone)];
        s.automations.account = Some(me.clone());
        s.automations.rules = vec![Rule { id: 1, account: me.clone(), trigger: Trigger::InviteRequest { from: vec![people[0].clone(), people[2].clone()] }, conditions: Vec::new(), act: Act::InviteToMyInstance, until: None, by: SetBy::Me, made_at: 1, paused: false, last_acted: None, acted: 0 }];
    });
    let expected = |id: &str| id == people[0].id;
    let drawn = |w: &mut Window| {
        w.app.home_mut().launcher_mut().row_faces.clear();
        w.frame(Vec::new());
        w.app.home_mut().launcher_mut().row_faces.clone()
    };
    w.app.set_page(Page::Automation, w.time);
    w.settle();
    let ids = |list: &[&Person]| list.iter().map(|p| (p.id.clone(), expected(&p.id))).collect::<Vec<_>>();
    assert_eq!(drawn(&mut w), ids(&[&people[0], &people[2], &people[0], &people[1], &gone]), "the rule's two people, then each alert's");
    w.app.set_page(Page::Home, w.time);
    w.settle();
    let ctx = w.ctx.clone();
    crate::pages::friend_alerts::open_list(&ctx, Rect::from_center_size(pos2(1197.0, 88.0), vec2(32.0, 32.0)));
    w.settle();
    assert_eq!(drawn(&mut w), ids(&[&people[0], &people[1], &gone]), "the Notifications list");
}

/// The empty chat's examples were a line to read: one pressed is written in the field for its sender to look at, and nothing goes.
/// What the person wrote is never written over.
#[test]
fn an_example_is_written_in_the_field_and_not_sent() {
    let mut w = Window::new(ready(), 1280.0);
    w.key(Key::J, Modifiers::COMMAND);
    w.settle();
    for example in ["Save this video for me", "Put my hoodie on"] {
        let (at, on) = orbiters_ui::widgets::control(&w.ctx, example).expect("drawn");
        assert!(on);
        w.press(at.center());
        w.settle();
        assert_eq!((w.chat().draft(), w.focused()), (example, true));
    }
    w.type_text(", please");
    w.settle();
    assert_eq!(w.chat().draft(), "Put my hoodie on, please", "it goes on where it ends");
    let (at, on) = orbiters_ui::widgets::control(&w.ctx, "Save this video for me").expect("drawn");
    assert!(!on, "the person's own words stay");
    w.press(at.center());
    w.settle();
    assert_eq!(w.chat().draft(), "Put my hoodie on, please");
    assert!(w.backend.sent().is_empty(), "{:?}", w.backend.sent());
}

/// Escape on the open list of states put away the whole editor behind it, and what was typed there.
#[test]
fn escape_closes_the_list_of_states_and_not_the_editor_under_it() {
    use crate::pages::friend_alerts;
    let (mut w, _) = window_with_friends(1280.0);
    w.app.set_page(Page::Home, w.time);
    w.settle();
    let friend = w.app.home_mut().launcher_mut().data_for_tests().friends[0].clone();
    friend_alerts::open_editor(&w.ctx, &friend, pos2(700.0, 300.0));
    w.settle();
    let (state, _) = orbiters_ui::widgets::control(&w.ctx, "Comes online").expect("the list's control");
    w.press(state.center());
    w.settle();
    assert!(orbiters_ui::popup::any_open(&w.ctx));
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!orbiters_ui::popup::any_open(&w.ctx) && friend_alerts::is_open(&w.ctx), "only the list");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!friend_alerts::is_open(&w.ctx), "then the editor");
}

/// With nothing said yet the bar only took the keyboard: what can be asked showed after a letter was typed and taken away.
#[test]
fn the_empty_chat_opens_from_the_bar_but_not_as_tab_passes_through() {
    let mut w = Window::new(ready(), 1280.0);
    assert!(!w.chat().shows() && !w.focused(), "not by itself");
    // A press, held as a hand does while the field leaves for the chat's foot.
    let button = |pos, pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    let at = w.bar().center();
    w.frame(vec![Event::PointerMoved(at), button(at, true)]);
    for _ in 0..6 {
        w.frame(Vec::new());
    }
    w.frame(vec![button(at, false)]);
    w.settle();
    assert!(w.chat().is_open() && w.focused(), "a press on the bar");
    w.key(Key::Escape, Modifiers::NONE);
    w.settle();
    assert!(!w.chat().shows() && !w.focused(), "Escape puts it away, for good");

    let tab_to_the_bar = |w: &mut Window| {
        for _ in 0..80 {
            w.key(Key::Tab, Modifiers::NONE);
            w.frame(Vec::new());
            if w.focused() {
                return;
            }
        }
        panic!("Tab never comes to the bar");
    };
    tab_to_the_bar(&mut w);
    for _ in 0..12 {
        w.frame(Vec::new());
    }
    w.key(Key::Tab, Modifiers::NONE);
    w.settle();
    assert!(!w.chat().shows() && !w.focused(), "Tab passed through");
    // Left while the keyboard is there, the window opens nothing as it is come back to.
    tab_to_the_bar(&mut w);
    w.away = true;
    w.settle();
    w.away = false;
    w.settle();
    assert!(!w.chat().shows(), "over the page, from another window");
    w.key(Key::Tab, Modifiers::NONE);
    tab_to_the_bar(&mut w);
    w.settle();
    assert!(w.chat().is_open() && w.focused(), "Tab stopped there");
}
