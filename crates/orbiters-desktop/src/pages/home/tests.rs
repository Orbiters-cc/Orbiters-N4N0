#![cfg(test)]

use super::*;

mod person;

use crate::backend::{Backend, Ctl};
use crate::ipc::N4n0Command;
use crate::state::{N4n0Light, Snapshot};
use egui::{Event, Modifiers, PointerButton, RawInput};
use orbiters_ui::toast::Toasts;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// What Home asked of the app: settings changes and N4N0 commands; the launcher's actions and what it asked of
/// VRChat (REQUEST20 2: a new instance is made, as VRChat would answer, nothing reaches it).
#[derive(Default)]
struct Recorder {
    patches: Mutex<Vec<serde_json::Value>>,
    n4n0: Mutex<Vec<N4n0Command>>,
    launcher: Mutex<Vec<orbiters_core::launcher::Action>>,
    asked: Mutex<Vec<String>>,
    /// What VRChat says of an instance asked about (REQUEST21 7: whether it is still open).
    alive: Mutex<Option<bool>>,
    /// How long ago VRChat said it (the service kept the answer).
    age_ms: Mutex<u64>,
    /// By instance: what VRChat says of it, and what holds its answer back (verify-r21 Major 4: answers crossing).
    alive_by: Mutex<std::collections::HashMap<String, (Option<bool>, Option<Hold>)>>,
    /// By address: the picture VRChat answers with (none: it fails), and what holds it back.
    images: Mutex<std::collections::HashMap<String, (Option<Vec<u8>>, Option<Hold>)>>,
    /// Answers held back now.
    held: std::sync::atomic::AtomicUsize,
    /// Orbiters sign-ins asked for (each opens the browser in the app).
    sign_ins: Mutex<u32>,
    /// What was answered to the question to link the VRChat account (batch 1331).
    links: Mutex<Vec<crate::parts::vrchat_link::Ask>>,
}

/// Holds an answer back until the test drops the other end.
type Hold = Arc<Mutex<std::sync::mpsc::Receiver<()>>>;

impl Recorder {
    fn wait_for(&self, hold: Option<Hold>) {
        if let Some(hold) = hold {
            self.held.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = hold.lock().unwrap().recv();
            self.held.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// The instance VRChat makes in these tests.
const MADE: &str = "48213~hidden(usr_00000000-0000-4000-8000-000000000000)~region(us)~nonce(0a1b2c3d-0000-4000-8000-000000000000)";

impl Backend for Recorder {
    fn launcher(&self, action: orbiters_core::launcher::Action) -> bool {
        self.launcher.lock().unwrap().push(action);
        true
    }
    fn vrchat_data(&self, _scope: crate::controller::vrchat_data::Scope, request: crate::controller::vrchat_data::Request) -> crate::controller::vrchat_data::Result {
        use crate::controller::vrchat_data::{Request, Response};
        // Home's Wearing asks for its list whenever it shows (its own tests: wearing.rs): nobody wore anything here.
        if matches!(request, Request::Wearing { .. }) {
            return Ok(Response::Wearing(Vec::new()));
        }
        self.asked.lock().unwrap().push(format!("{request:?}"));
        match request {
            Request::CreateInstance { world, access, region } => Ok(Response::CreatedInstance(orbiters_core::vrchat_api::WorldInstance {
                world,
                id: MADE.into(),
                access: if access == orbiters_core::vrchat_api::CreateAccess::FriendsPlus { orbiters_core::vrchat_api::InstanceAccess::FriendsPlus } else { orbiters_core::vrchat_api::InstanceAccess::Unknown },
                region: format!("{region:?}").to_lowercase(),
                occupants: 0,
                capacity: None,
                friends: None,
                full: false,
                closed: false,
                can_join: true,
            })),
            Request::InstanceSeen { instance, .. } => {
                let by = self.alive_by.lock().unwrap().get(&instance).cloned();
                let age_ms = *self.age_ms.lock().unwrap();
                match by {
                    Some((open, hold)) => {
                        self.wait_for(hold);
                        Ok(Response::InstanceSeen { open, age_ms })
                    }
                    None => Ok(Response::InstanceSeen { open: *self.alive.lock().unwrap(), age_ms }),
                }
            }
            Request::Image { url } => {
                let (bytes, hold) = self.images.lock().unwrap().get(&url).cloned().unwrap_or((None, None));
                self.wait_for(hold);
                bytes.map(Response::Image).ok_or_else(|| "not found".to_string())
            }
            _ => Err("not in tests".into()),
        }
    }
    fn n4n0(&self, command: N4n0Command) {
        self.n4n0.lock().unwrap().push(command);
    }
    fn patch_settings(&self, patch: serde_json::Value) {
        self.patches.lock().unwrap().push(patch);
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
    fn import_raw_capture(&self, _dir: PathBuf) {}
    fn trash_session(&self, _dir: PathBuf) {}
    fn clean_up(&self, _trim: Vec<PathBuf>, _delete: Vec<PathBuf>) {}
    fn reconstruct(&self, _dir: PathBuf) {}
    fn stop_reconstruction(&self) {}
    fn unqueue_reconstruction(&self, _dir: PathBuf) {}
    fn send_to_mixer(&self, _dir: PathBuf, _title: String) {}
    fn sign_in(&self) {
        *self.sign_ins.lock().unwrap() += 1;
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
    fn vrchat_link(&self, ask: crate::parts::vrchat_link::Ask) {
        self.links.lock().unwrap().push(ask);
    }
    fn updates(&self, _action: crate::ipc::UpdateAction) {}
    fn quit(&self) {}
}

/// Home in a 1048 × 780 page, frame by frame. On All tools (`State::open_all_tools`) its cards are four to a row,
/// 233 wide from x 32, 128 high from y 168 (16 apart), as Home's were: fast walk, YouTube, Call, 3D picture, then
/// music, light, States, Tracking, then suggest, previous instances, the QR code scanner and what N4N0 says.
struct Harness {
    ctx: egui::Context,
    recorder: Arc<Recorder>,
    ctl: Ctl,
    snap: Snapshot,
    toasts: Toasts,
    state: State,
    time: f64,
}

impl Harness {
    /// N4N0's light on, fast walk off.
    fn new() -> Self {
        let ctx = egui::Context::default();
        orbiters_ui::install(&ctx);
        let recorder = Arc::new(Recorder::default());
        let ctl: Ctl = recorder.clone();
        let mut snap = Snapshot::new(Settings::default());
        snap.n4n0.light = Some(N4n0Light { on: true, color: 1, level: 0.6 });
        Self { ctx, recorder, ctl, snap, toasts: Toasts::default(), state: State::default(), time: 0.0 }
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_at(self.time + 1.0 / 60.0, events);
    }

    /// A frame at `time`; how soon it asked for the next.
    fn frame_at(&mut self, time: f64, events: Vec<Event>) -> Duration {
        self.time = time;
        let input =
            RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1048.0, 780.0))), time: Some(self.time), events, ..Default::default() };
        let (ctl, snap, toasts, state) = (&self.ctl, &self.snap, &mut self.toasts, &mut self.state);
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl, snap, toasts: &mut *toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
            show(ui, &mut cx, state);
        });
        // Nothing paints these frames.
        output.textures_delta.clear();
        crate::pages::rest::asked(&output)
    }

    /// What the next frame writes, a line each.
    fn texts(&mut self) -> String {
        self.texts_in(780.0)
    }

    /// The same in a window `height` high.
    fn texts_in(&mut self, height: f32) -> String {
        self.texts_sized(vec2(1048.0, height))
    }

    /// The same in a page of that size.
    fn texts_sized(&mut self, size: Vec2) -> String {
        self.time += 1.0 / 60.0;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(self.time), ..Default::default() };
        let (ctl, snap, toasts, state) = (&self.ctl, &self.snap, &mut self.toasts, &mut self.state);
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = Cx { ctl, snap, toasts: &mut *toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
            show(ui, &mut cx, state);
        });
        output.textures_delta.clear();
        crate::pages::rest::texts(&output)
    }

    /// Frames until what entered stands still.
    fn settle(&mut self) {
        for _ in 0..90 {
            self.frame(Vec::new());
        }
    }

    fn press(&mut self, at: Pos2) {
        self.frame(vec![Event::PointerMoved(at), button(at, true)]);
    }

    fn release(&mut self, at: Pos2) {
        self.frame(vec![button(at, false)]);
    }

    fn page(&self) -> Page {
        self.state.host.as_ref().map_or(Page::Home, |host| host.menu.page)
    }

    fn menu(&self) -> &Menu {
        &self.state.host.as_ref().expect("Home shown").menu
    }
}

fn button(at: Pos2, pressed: bool) -> Event {
    Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }
}

fn key(key: Key) -> Event {
    Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// The middle of a feature's card on All tools at the default window: four to a row, wherever the features this
/// computer has put it.
fn card_of(target: Target) -> Pos2 {
    let at = features().position(|t| t.0 == target).expect("a feature here");
    pos2(147.0 + 250.0 * (at % 4) as f32, 232.0 + 144.0 * (at / 4) as f32)
}

/// Enzo (batch 1308): "Remove the vr settings tile and Home title at the top on the home page". Home begins with what is on it, and Customize
/// stands at the end of its first heading, whichever that is. (Batch 1209 had taken the "N4N0 menu" over the title and the hint under it.)
#[test]
fn home_has_no_title_and_customize_ends_its_first_heading() {
    widgets::watch_controls();
    let mut h = Harness::new();
    h.settle();
    let texts = h.texts();
    assert!(!texts.lines().any(|l| l.trim() == "Home"), "no title:
{texts}");
    let row = |h: &Harness| [("Customize", 0.0), ("All tools", 0.0)].map(|(n, _)| widgets::control(&h.ctx, n).unwrap_or_else(|| panic!("{n} on Home")).0);
    let [look, tools] = row(&h);
    assert!((look.center().y - tools.center().y).abs() < 2.0 && look.right() < tools.left(), "alone, in the features' own line: {look:?} {tools:?}");
    let mut data = orbiters_core::launcher::LauncherState::default();
    data.possible.play = true;
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    if h.texts().lines().any(|l| l.trim() == "Where") {
        let [look, tools] = row(&h);
        assert!(look.bottom() < tools.top() && (look.right() - tools.right()).abs() < 3.0, "over the features, at the page's right edge: {look:?} {tools:?}");
    }
    let lower = texts.to_lowercase();
    assert!(!lower.contains("n4n0 menu"), "no eyebrow over Home's title:
{texts}");
    assert!(!lower.contains("pick a feature"), "no hint under Home's title:
{texts}");
    assert!(!lower.contains("talk to n4n0 at the top"), "no hint under Home's title:
{texts}");
}

/// Home drew itself twice a second to look at the music, and YouTube's page ten times a second to look for
/// answers, whether anything had changed or not (the architecture review's DUI-27): the window's landing page
/// never rested. What changes now asks for its own frame.
#[test]
fn home_at_rest_asks_for_no_frame() {
    let mut h = Harness::new();
    assert_eq!(crate::pages::rest::frames_a_minute(0.0, |t| h.frame_at(t, Vec::new())), 0, "Home, untouched");
    h.state.open_all_tools();
    let from = h.time;
    assert_eq!(crate::pages::rest::frames_a_minute(from, |t| h.frame_at(t, Vec::new())), 0, "All tools, untouched");
    // YouTube's page, nothing typed: at most its field's caret blinking (it drew 600 frames a minute).
    let youtube = card_of(Target::YouTube);
    h.press(youtube);
    h.release(youtube);
    assert_eq!(h.page(), Page::Search);
    let from = h.time;
    let frames = crate::pages::rest::frames_a_minute(from, |t| h.frame_at(t, Vec::new()));
    println!("YouTube's page at rest: {frames} frames a minute");
    assert!(frames <= 300, "YouTube's page, untouched: {frames} frames a minute");
}

/// What a frame of Home allocates at rest, and how long it takes (microseconds).
fn a_frame(h: &mut Harness) -> (u64, f64) {
    for _ in 0..240 {
        h.frame(Vec::new());
    }
    let from = std::time::Instant::now();
    let made = crate::test_alloc::count(|| (0..60).for_each(|_| h.frame(Vec::new())));
    (made / 60, from.elapsed().as_secs_f64() * 1e6 / 60.0)
}

/// DPG-6: a frame of Home costs the rows in view, however many friends: each row that could be joined made a set of
/// all of them.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_frame_of_home_costs_the_friends_in_view() {
    let frame = |friends: usize| {
        let (mut h, place, _) = friends_in_instances(false);
        let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
        let like = data.friends.iter().find(|f| f.name == "Nova Sample").unwrap().clone();
        // (In a friends' instance of one of them: asked whether its owner is a friend.)
        let place = orbiters_core::launcher::Place { instance_id: "5~friends(usr_many_7)~region(eu)".into(), access: orbiters_core::launcher::InstanceAccess::Friends, ..place };
        data.friends = (0..friends)
            .map(|i| {
                let mut f = like.clone();
                (f.id, f.name) = (format!("usr_many_{i}"), format!("Friend {i}"));
                f.whereabouts = orbiters_core::launcher::Whereabouts::World(place.clone());
                f
            })
            .collect();
        h.state.launcher_mut().set_data(Arc::new(data));
        a_frame(&mut h)
    };
    let ((few, few_us), (many, many_us)) = (frame(40), frame(1500));
    println!("Home, 40 friends: {few} allocations, {few_us:.0} us a frame; 1500 friends: {many}, {many_us:.0} us");
    assert!(many <= few + few / 10 + 20, "{many} allocations a frame with 1500 friends, {few} with 40");
}

/// DPG-8: the previous instances' sheet copied the whole history twice a frame, to draw some eight rows of it.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_frame_of_the_previous_instances_costs_the_rows_in_view() {
    widgets::watch_controls();
    let frame = |visits: usize| {
        let (mut h, _, _) = friends_in_instances(false);
        let rows = (0..visits)
            .map(|i| crate::pages::launcher::previous::Visit { world_id: format!("wrld_00000000-0000-4000-8000-{i:012}"), instance: format!("{i}~region(eu)"), name: format!("World {i}"), at: 1_794_990_000 - i as u64 })
            .collect();
        h.state.launcher_mut().places.previous.stand_in_rows(rows);
        h.settle();
        click(&mut h, "Previous instances");
        a_frame(&mut h)
    };
    let ((few, few_us), (many, many_us)) = (frame(40), frame(4000));
    println!("40 visits: {few} allocations, {few_us:.0} us a frame; 4000 visits: {many}, {many_us:.0} us");
    assert!(many <= few + few / 10 + 20, "{many} allocations a frame over 4000 visits, {few} over 40");
}

/// DPG-7: events past their end do not render a card. Keeping six of them in the published input should not
/// allocate more per frame than an empty event list.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_frame_of_where_does_not_copy_events() {
    use crate::pages::launcher::destinations::{EventSoon, HistoryView, SUGGESTION_BUILDS};
    let frame = |events| {
        let mut h = where_signed_in(Vec::new());
        h.state.launcher_mut().places.stand_in(Some(HistoryView::default()), events, None, true);
        for _ in 0..240 {
            h.frame(Vec::new());
        }
        SUGGESTION_BUILDS.with(|count| count.set(0));
        let allocations = crate::test_alloc::count(|| (0..60).for_each(|_| h.frame(Vec::new()))) / 60;
        let builds = SUGGESTION_BUILDS.with(std::cell::Cell::get);
        assert_eq!(builds, 0, "unchanged Where inputs built {builds} lists across 60 frames");
        (allocations, builds)
    };
    let (empty, empty_builds) = frame(Vec::new());
    let (ended, ended_builds) = frame((0..6).map(|i| EventSoon {
        id: format!("ended-{i}"),
        title: format!("An ended event {i}"),
        starts_at: 1_794_990_000,
        ends_at: Some(1_794_991_000),
        ..Default::default()
    }).collect());
    println!("Where allocations per frame: empty events {empty}, six ended events {ended}. Builds over 60 frames: {empty_builds}, {ended_builds}");
    assert!(ended <= empty + 5, "empty {empty}, ended {ended}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn where_refreshes_suggestions_when_events_arrive_or_expire() {
    use crate::pages::launcher::destinations::{EventSoon, HistoryView};
    let mut h = where_signed_in(Vec::new());
    assert!(!h.texts().contains("A new event"));
    let event = EventSoon { id: "test-event".into(), title: "A new event".into(), starts_at: 1_795_000_001, ends_at: Some(1_795_000_900), ..Default::default() };
    h.state.launcher_mut().places.stand_in(Some(HistoryView::default()), vec![event], None, true);
    assert!(h.texts().contains("A new event"));
    h.state.launcher_mut().stand_in(1_795_000_900, "");
    assert!(!h.texts().contains("A new event"));
}

/// DPG-2: Home drew itself at the monitor's rate for as long as it said "Connecting to VRChat…", which lasts until
/// Orbiters answers: a whole evening offline, in use or behind VRChat. It stands still at rest, and behind another
/// window; in use its spinner moves at the decorations' rate.
#[test]
fn home_connecting_to_vrchat_rests_too() {
    for (live, focused) in [(true, "at rest"), (false, "behind another window")] {
        let mut h = Harness::new();
        let mut data = orbiters_core::launcher::LauncherState::default();
        data.possible.play = true;
        h.state.launcher_mut().set_data(Arc::new(data));
        h.snap.vrchat_login.waiting = true;
        h.snap.vrchat_login.known = Some(orbiters_core::vrchat_api::User { id: "usr_test".into(), display_name: "Tester".into(), ..Default::default() });
        h.settle();
        let texts = h.texts();
        assert!(texts.contains("Connecting to VRChat as Tester…"), "{texts}");
        orbiters_ui::anim::set_live(&h.ctx, live);
        if live {
            // Renew the activity clock once. Supplying input to each frame would also schedule egui's own
            // input repaints, which do not come from the connecting state.
            h.frame(vec![Event::PointerGone]);
            let from = h.time + 1.0;
            let mut t = from;
            let mut frames = 0;
            while t < from + 10.0 {
                let delay = h.frame_at(t, Vec::new());
                assert!(delay < Duration::MAX, "the spinner advances while the window is in use");
                t += delay.as_secs_f64().max(1.0 / 60.0);
                frames += 1;
            }
            println!("Connecting on active Home: {frames} scheduled frames in 10 s");
            assert!(frames <= 10 * (orbiters_ui::anim::DECOR_FPS as usize + 3) + 30, "in use: {frames} frames in 10 s");
        }
        let from = h.time;
        let frames = crate::pages::rest::frames_a_minute(from, |t| h.frame_at(t, Vec::new()));
        println!("Connecting {focused}: {frames} scheduled frames in a minute");
        assert_eq!(frames, 0, "{focused}");
    }
}

/// Home's card names what plays and no more: a song going on is no change there, and is one on the music page.
#[test]
fn a_song_going_on_changes_the_music_page_only() {
    let playing = |position| orbiters_n4n0::media::Reading {
        media: Some(Media { title: "Song".into(), position: Some(position), duration: Some(200), ..Default::default() }),
        volume: Some(Volume { percent: 40, muted: false }),
        art: None,
    };
    assert!(music_shown(&playing(10), false) == music_shown(&playing(11), false), "Home");
    assert!(music_shown(&playing(10), true) != music_shown(&playing(11), true), "the music page");
    let mut louder = playing(10);
    louder.volume = Some(Volume { percent: 45, muted: false });
    assert!(music_shown(&playing(10), false) != music_shown(&louder, false));
}

/// REQUEST21 6, batch 1308: Home keeps Call and Suggest, side by side in one row (compact beside the launcher, cards
/// alone); every other feature is under All tools, one press
/// away, and still opens its page there; All tools' Home (or Escape) goes back.
#[cfg(not(target_os = "macos"))]
#[test]
fn home_keeps_call_and_suggest_and_all_tools_has_the_rest() {
    widgets::watch_controls();
    let names = |targets: &[Target]| -> Vec<&'static str> { targets.iter().map(|t| features().find(|f| f.0 == *t).map(|f| menu_text(f.2)).expect("a feature")).collect() };
    let kept = names(&[Target::Call, Target::Suggest]);
    let moved = names(&[Target::FastWalk, Target::YouTube, Target::Photo, Target::Music, Target::Light, Target::States, Target::Tracking, Target::Instances, Target::Qr]);
    assert_eq!(home_tiles().map(|t| t.0).collect::<Vec<_>>(), HOME_ONLY, "the two, in the owner's order");
    assert_eq!(features().count(), 11, "All tools keeps every one");
    for launcher in [false, true] {
        let mut h = Harness::new();
        if launcher {
            let mut data = orbiters_core::launcher::LauncherState::default();
            data.possible.play = true;
            h.state.launcher_mut().set_data(Arc::new(data));
        }
        h.settle();
        assert_eq!(h.state.launcher_mut().shown(), launcher);
        let rects: Vec<Rect> = kept.iter().map(|n| widgets::control(&h.ctx, n).unwrap_or_else(|| panic!("{n} on Home")).0).collect();
        // One row, the page's width shared.
        assert!(rects.iter().all(|r| (r.top() - rects[0].top()).abs() < 0.5 && (r.width() - rects[0].width()).abs() < 0.5), "{rects:?}");
        assert!(rects[0].left() < rects[1].left());
        for n in &moved {
            // (Previous instances is also Where's button, over Play: not a tile of the row.)
            if let Some((r, _)) = widgets::control(&h.ctx, n) {
                assert!(*n == names(&[Target::Instances])[0] && launcher && r.height() <= 32.5 && r.bottom() < rects[0].top(), "{n} is not on Home (launcher {launcher}): {r:?}");
            }
        }
        // All tools: every feature, and each opens its page as Home's did.
        let (all, on) = widgets::control(&h.ctx, "All tools").expect("All tools on Home");
        assert!(on);
        h.press(all.center());
        h.release(all.center());
        h.settle();
        for n in kept.iter().chain(&moved) {
            assert!(widgets::control(&h.ctx, n).is_some(), "{n} under All tools");
        }
        let (youtube, _) = widgets::control(&h.ctx, moved[1]).expect("YouTube");
        h.press(youtube.center());
        h.release(youtube.center());
        assert_eq!(h.page(), Page::Search);
        h.frame(vec![key(Key::Escape)]);
        h.settle();
        assert_eq!(h.page(), Page::Home);
        assert!(widgets::control(&h.ctx, moved[0]).is_some(), "back on All tools, where it was opened");
        h.frame(vec![key(Key::Escape)]);
        h.settle();
        assert!(widgets::control(&h.ctx, moved[0]).is_none(), "Escape on All tools: Home");
        assert!(widgets::control(&h.ctx, kept[1]).is_some());
    }
}

/// REQUEST20 2: Where above Play. Nothing chosen, Play does what it always did; a card chosen (nothing sent by the
/// choice), Play goes there: an invite accepted on the profile chosen, a new Friends+ instance made by VRChat first
/// and gone to, a public one named here without a VRChat sign-in. A chosen card that goes hands the choice back to
/// Home and says so; with VRChat running on the profile chosen, Where stands aside.
#[cfg(not(target_os = "macos"))]
#[test]
fn where_chooses_the_place_play_starts_vrchat_in() {
    use crate::pages::launcher::destinations::{Frequent, HistoryView};
    use orbiters_core::launcher::{Action, Game, GameProfile, InviteKind, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    let mut h = Harness::new();
    let data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, .. } = data.source.clone() else { panic!("the sample is signed in") };
    let invite = data.invites.iter().find(|i| i.kind == InviteKind::Invite).cloned().unwrap();
    let invite_world = invite.place.as_ref().unwrap().world_name.clone();
    let world = "wrld_00000000-0000-4000-8000-000000000301";
    let history = HistoryView { frequent: vec![Frequent { world_id: world.into(), name: "Lantern Garden".into(), visits: 5, score: 3.0, last: 0, picture: None }], last: None };
    let stage = |h: &mut Harness, data: &orbiters_core::launcher::LauncherState, signed_in: bool| {
        let l = h.state.launcher_mut();
        l.set_data(Arc::new(data.clone()));
        l.stand_in(1_795_000_000, "");
        l.places.stand_in(Some(history.clone()), Vec::new(), None, signed_in);
    };
    stage(&mut h, &data, true);
    h.settle();
    let click = |h: &mut Harness, label: &str| {
        let (r, on) = orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label} is drawn"));
        assert!(on, "{label} takes a press");
        h.press(r.center());
        h.release(r.center());
        h.frame(Vec::new());
    };
    let sent = |h: &Harness| h.recorder.launcher.lock().unwrap().clone();
    let mine = |action: Action| Action::As { account: me.clone(), action: Box::new(action) };
    // Nothing chosen: Play is VRChat's own start, on the profile under the buttons.
    click(&mut h, "Play in VR");
    assert_eq!(sent(&h), [mine(Action::PlayOn { mode: LaunchMode::Vr, profile: 0 })]);
    // The invite chosen: nothing goes until Play, then the invite is accepted into its own instance.
    click(&mut h, &invite_world);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(format!("invite:{}", invite.id).as_str()));
    assert_eq!(sent(&h).len(), 1, "a choice sends nothing");
    click(&mut h, "Play in Desktop");
    assert_eq!(sent(&h).last(), Some(&mine(Action::AcceptInviteOn { invite: invite.id.clone(), mode: LaunchMode::Desktop, profile: 0 })));
    // A place visited often: VRChat makes a new Friends+ instance (in VRChat's default region, none played yet),
    // then VRChat starts right in it.
    click(&mut h, "Lantern Garden");
    assert!(h.recorder.asked.lock().unwrap().is_empty(), "a choice asks nothing of VRChat");
    click(&mut h, "Play in VR");
    for _ in 0..4000 {
        if sent(&h).len() == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    assert_eq!(h.recorder.asked.lock().unwrap().as_slice(), [format!("CreateInstance {{ world: {world:?}, access: FriendsPlus, region: Us }}")]);
    let Some(Action::As { account, action }) = sent(&h).last().cloned() else { panic!("bound to the account") };
    assert_eq!(account, me);
    let Action::PlayAt { mode: LaunchMode::Vr, profile: 0, destination } = *action else { panic!("{action:?}") };
    assert_eq!((destination.world_id.as_str(), destination.instance_id.as_str()), (world, MADE));
    // The chosen invite goes (put away, accepted elsewhere): the choice is Home again, and the page says so.
    click(&mut h, &invite_world);
    let mut gone = data.clone();
    gone.invites.retain(|i| i.id != invite.id);
    h.state.launcher_mut().set_data(Arc::new(gone));
    h.frame(Vec::new());
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None);
    assert!(h.state.launcher_mut().places.notice().is_some_and(|n| n.contains(&invite_world)), "{:?}", h.state.launcher_mut().places.notice());
    // No VRChat sign-in: a new instance is a public one named here; nothing is asked of VRChat.
    stage(&mut h, &data, false);
    h.settle();
    click(&mut h, "Lantern Garden");
    click(&mut h, "Play in Desktop");
    let Some(Action::As { action, .. }) = sent(&h).last().cloned() else { panic!() };
    let Action::PlayAt { destination, .. } = *action else { panic!("{action:?}") };
    assert!(crate::controller::vrchat_data::public_instance(&destination.instance_id), "{}", destination.instance_id);
    assert_eq!(h.recorder.asked.lock().unwrap().len(), 1, "VRChat was asked nothing more");
    // VRChat runs on the profile chosen: Where stands aside (the Play part says it runs).
    let mut running = data.clone();
    running.game = Game::Running(LaunchMode::Vr);
    running.profiles = vec![GameProfile { profile: 0, account: Some("Sample Me".into()), running: Some(LaunchMode::Vr), starting: None, assistant: false }];
    stage(&mut h, &running, true);
    h.settle();
    assert!(orbiters_ui::widgets::control(&h.ctx, "Lantern Garden").is_none());
}

#[test]
fn a_mac_shows_no_feature_that_needs_vrchat_on_it() {
    let hidden = [Target::FastWalk, Target::Photo, Target::Tracking, Target::Qr];
    assert_eq!(features().any(|t| hidden.contains(&t.0)), orbiters_core::osc::VRCHAT_RUNS_HERE);
    assert!(features().any(|t| t.0 == Target::States) && features().any(|t| t.0 == Target::Light), "what goes over OSC stays");
}

#[test]
fn a_card_opens_its_page_on_the_press_and_home_comes_back() {
    let mut h = Harness::new();
    h.state.open_all_tools();
    h.settle();
    // YouTube's card: its page on the press, and the search field takes the keys.
    let youtube = card_of(Target::YouTube);
    h.press(youtube);
    assert_eq!(h.page(), Page::Search, "open on the press, before the release");
    h.release(youtube);
    h.settle();
    h.frame(vec![Event::Text("lofi".into())]);
    assert_eq!(h.menu().query, "lofi", "typed into the menu's field");
    h.frame(vec![key(Key::Escape)]);
    assert_eq!(h.page(), Page::Home);
    h.settle();

    // The light's card (away from its switch) opens the light's page; its Home button comes back on the release.
    let light = card_of(Target::Light) + vec2(0.0, 32.0);
    h.press(light);
    h.release(light);
    assert_eq!(h.page(), Page::Light);
    h.settle();
    let back = pos2(60.0, 64.0);
    h.press(back);
    assert_eq!(h.page(), Page::Light, "a button acts on its release");
    h.release(back);
    assert_eq!(h.page(), Page::Home);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_qr_code_scanner_scans_while_its_page_shows() {
    let mut h = Harness::new();
    h.state.open_all_tools();
    h.settle();
    // The third row: suggest, previous instances, the QR code scanner, then what N4N0 says.
    let qr = pos2(640.0, 490.0);
    h.press(qr);
    h.release(qr);
    assert_eq!(h.page(), Page::Qr);
    assert!(matches!(h.recorder.n4n0.lock().unwrap().as_slice(), [N4n0Command::Qr { on: true, .. }]));
    h.settle();
    // Back home: the scanner stops.
    let back = pos2(60.0, 64.0);
    h.press(back);
    h.release(back);
    assert_ne!(h.page(), Page::Qr);
    assert!(matches!(h.recorder.n4n0.lock().unwrap().as_slice(), [N4n0Command::Qr { on: true, .. }, N4n0Command::Qr { on: false, .. }]));
    h.settle();
    // MENU-13: the window leaves Home for another page on the scanner's page: the camera is let go at once (the
    // window's own), and read again once Home shows again, on the same page.
    h.press(qr);
    h.release(qr);
    assert_eq!(h.page(), Page::Qr);
    h.recorder.n4n0.lock().unwrap().clear();
    let ctl = h.ctl.clone();
    h.state.left(&ctl);
    assert!(matches!(h.recorder.n4n0.lock().unwrap().as_slice(), [N4n0Command::Qr { on: false, holder: orbiters_n4n0::MenuHolder::Window }]));
    h.frame(Vec::new());
    assert_eq!(h.page(), Page::Qr);
    assert!(matches!(h.recorder.n4n0.lock().unwrap().as_slice(), [_, N4n0Command::Qr { on: true, holder: orbiters_n4n0::MenuHolder::Window }]));
    h.press(back);
    h.release(back);
    h.settle();
    // Previous instances, beside it, opens its own page.
    h.press(pos2(397.0, 490.0));
    h.release(pos2(397.0, 490.0));
    assert_eq!(h.page(), Page::Instances);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn a_switch_acts_alone_and_shows_its_change_at_once() {
    let mut h = Harness::new();
    h.state.open_all_tools();
    h.settle();
    // Fast walk's switch: one change, saved as the setting; the card under it does nothing more.
    let walk = pos2(217.0, 208.0);
    h.press(walk);
    assert!(h.menu().fast_walk, "on at once");
    h.release(walk);
    let patches = h.recorder.patches.lock().unwrap().clone();
    assert_eq!(patches.len(), 1, "{patches:?}");
    assert_eq!(patches[0]["walk_boost"]["enabled"], serde_json::json!(true));
    assert_eq!(h.page(), Page::Home);

    // The light's switch: off at once, and it stays off while the service has not said so yet.
    let light = pos2(466.0, 352.0);
    h.press(light);
    h.release(light);
    h.frame(Vec::new());
    assert!(matches!(h.recorder.n4n0.lock().unwrap().as_slice(), [N4n0Command::Light { on: false, .. }]));
    assert!(!h.menu().light.expect("a light").on, "as switched, though the service still says on");
    assert_eq!(h.page(), Page::Home, "its card did not open the light's page");
}

/// Something asked on an avatar's states, then Back to the avatars' cards before the service's list said it (or
/// the avatar gone from the list): its time was only counted on an avatar's page, so on the cards it stayed for
/// ever, and the frame asked "when its time is up" was asked at every frame: about twenty a second, at rest.
#[test]
fn what_was_asked_of_the_states_ends_on_the_cards_too_and_the_page_rests() {
    use crate::state::{AvatarView, StateView, StatesView};
    widgets::watch_controls();
    for avatar_goes in [false, true] {
        let mut h = Harness::new();
        h.state.open_all_tools();
        let states = vec![StateView { id: "s1".into(), name: "Hoodie on".into(), ..Default::default() }];
        let party = StateView { id: "s9".into(), name: "Party".into(), ..Default::default() };
        h.snap.n4n0.states = StatesView {
            avatar_id: Some("avtr_a".into()),
            avatar_name: Some("Rexouium".into()),
            states: states.clone(),
            avatars: vec![
                AvatarView { id: "avtr_a".into(), name: Some("Rexouium".into()), worn: true, states },
                AvatarView { id: "avtr_b".into(), name: Some("Astrorex ✨".into()), worn: false, states: vec![party] },
            ],
            ..Default::default()
        };
        h.settle();
        let card = card_of(Target::States);
        h.press(card);
        h.release(card);
        h.settle();
        // The other avatar's states, and its default set: asked, and the service here never says it.
        let (other, _) = widgets::control(&h.ctx, "Astrorex ✨").expect("its card");
        h.press(other.center());
        h.release(other.center());
        h.settle();
        let (default, _) = widgets::control(&h.ctx, "Set as default").expect("drawn");
        h.press(default.center());
        h.release(default.center());
        assert_eq!(h.state.states.waiting(), 1, "asked, and waiting for the service's list");
        if avatar_goes {
            // Its last state deleted elsewhere, say: its card goes, and the cards show.
            h.snap.n4n0.states.avatars.pop();
            h.frame(Vec::new());
        } else {
            let (back, _) = widgets::control(&h.ctx, "Avatar state").expect("back to the cards");
            h.press(back.center());
            h.release(back.center());
        }
        // The cards come in (a second and a half: what was asked has four).
        h.settle();
        assert!(widgets::control(&h.ctx, "Rexouium").is_some(), "the cards");
        assert!(widgets::control(&h.ctx, "Set as default").is_none(), "and no avatar's page");
        assert_eq!(h.state.states.waiting(), 1, "still waiting, on the cards");
        // Its time passes on the cards: it is let go, and the page asks for no frame.
        let from = h.time;
        let frames = crate::pages::rest::frames_a_minute(from, |t| h.frame_at(t, Vec::new()));
        assert_eq!(h.state.states.waiting(), 0, "its time is up (the avatar gone: {avatar_goes})");
        assert_eq!(frames, 0, "the cards at rest (the avatar gone: {avatar_goes})");
    }
}

#[test]
fn the_states_page_saves_and_its_default_acts_on_the_press() {
    use crate::state::{AvatarView, StateView, StatesView};
    widgets::watch_controls();
    let mut h = Harness::new();
    h.state.open_all_tools();
    let states =
        vec![StateView { id: "s1".into(), name: "Hoodie on".into(), parameters: 10, pose_parameters: 2, eye_height: Some(1.6), ..Default::default() }];
    let party = StateView { id: "s9".into(), name: "Party".into(), ..Default::default() };
    h.snap.n4n0.states = StatesView {
        avatar_id: Some("avtr_a".into()),
        avatar_name: Some("Rexouium".into()),
        states: states.clone(),
        avatars: vec![
            AvatarView { id: "avtr_a".into(), name: Some("Rexouium".into()), worn: true, states },
            AvatarView { id: "avtr_b".into(), name: Some("Astrorex ✨".into()), worn: false, states: vec![party] },
        ],
        ..Default::default()
    };
    h.settle();
    // The States card: its page on the press, a card per avatar.
    let card = card_of(Target::States);
    h.press(card);
    assert_eq!(h.page(), Page::States, "open on the press");
    h.release(card);
    h.settle();
    assert!(widgets::control(&h.ctx, "Set as default").is_none(), "the avatars' cards first");
    // Another avatar's card: its states, which apply only once it is worn; its default is its own.
    let (other, _) = widgets::control(&h.ctx, "Astrorex ✨").expect("its card");
    h.press(other.center());
    h.release(other.center());
    h.settle();
    assert!(matches!(widgets::control(&h.ctx, "Apply"), Some((_, false))), "applied once it is worn");
    let (default, _) = widgets::control(&h.ctx, "Set as default").expect("drawn");
    h.press(default.center());
    assert!(
        matches!(h.recorder.n4n0.lock().unwrap().last(), Some(N4n0Command::States { action: StateAction::Default { id: Some(id) }, avatar: Some(a) }) if id == "s9" && a == "avtr_b"),
        "{:?}",
        h.recorder.n4n0.lock().unwrap()
    );
    h.release(default.center());
    // Back to the cards, then the avatar worn's.
    let (back, _) = widgets::control(&h.ctx, "Avatar state").expect("back to the cards");
    h.press(back.center());
    h.release(back.center());
    h.settle();
    let (worn, _) = widgets::control(&h.ctx, "Rexouium").expect("its card");
    h.press(worn.center());
    h.release(worn.center());
    h.settle();
    // Set as default is a choice: asked on the press, before the release.
    let (default, _) = widgets::control(&h.ctx, "Set as default").expect("drawn");
    h.press(default.center());
    assert!(
        matches!(h.recorder.n4n0.lock().unwrap().last(), Some(N4n0Command::States { action: StateAction::Default { id: Some(id) }, avatar: None }) if id == "s1"),
        "{:?}",
        h.recorder.n4n0.lock().unwrap()
    );
    h.release(default.center());
    h.frame(Vec::new());
    assert!(widgets::control(&h.ctx, "Default").is_some(), "marked at once, before the service says so");
    // Save with no name: the next "State n".
    let (save, _) = widgets::control(&h.ctx, "Save").expect("drawn");
    h.press(save.center());
    h.release(save.center());
    assert!(matches!(
        h.recorder.n4n0.lock().unwrap().last(),
        Some(N4n0Command::States { action: StateAction::Save { name: Some(name), .. }, avatar: None }) if name == "State 2"
    ));
}

#[test]
fn avatar_state_shows_detected_locomotion_and_toggles_keep_pose() {
    use crate::state::{AvatarView, LocomotionView, StatesView};
    widgets::watch_controls();
    let mut h = Harness::new();
    h.state.open_all_tools();
    h.snap.n4n0.states = StatesView {
        avatar_id: Some("avtr_a".into()),
        avatar_name: Some("Rexouium".into()),
        avatars: vec![AvatarView { id: "avtr_a".into(), name: Some("Rexouium".into()), worn: true, states: vec![] }],
        locomotion: Some(LocomotionView {
            system_id: "gogoloco_1_8_6".into(),
            system_name: "GoGo Loco 1.8.6".into(),
            unwritable: vec!["desktop_posture_upright".into()],
            has_float: true,
            secondary_systems: Vec::new(),
        }),
        ..Default::default()
    };
    h.settle();
    // The tile is renamed to "Avatar state".
    assert!(widgets::control(&h.ctx, "Avatar state").is_some(), "renamed tile on All tools");
    let card = card_of(Target::States);
    h.press(card);
    h.release(card);
    h.settle();
    let (_, controls) = widgets::record_controls(|| h.frame(Vec::new()));
    let toggle = controls.iter().find(|c| c.key == "orbiters-states-keep-pose").expect("keep pose toggle");
    h.press(toggle.rect.center());
    h.release(toggle.rect.center());
    assert!(
        h.recorder.patches.lock().unwrap().iter().any(|p| p.pointer("/n4n0/carry_pose").is_some()),
        "toggling Keep my pose patches n4n0.carry_pose"
    );
}

/// The list on its way out lets the press through to its button, which has it up again: it turns round and stays.
#[cfg(not(target_os = "macos"))]
#[test]
fn previous_instances_pressed_while_it_closes_is_up_again() {
    orbiters_ui::widgets::watch_controls();
    let mut h = Harness::new();
    let l = h.state.launcher_mut();
    l.set_data(Arc::new(orbiters_core::launcher::sample()));
    l.stand_in(1_795_000_000, "");
    l.places.stand_in(Some(crate::pages::launcher::destinations::HistoryView::default()), Vec::new(), None, true);
    l.places.previous.stand_in_rows(Vec::new());
    h.settle();
    let at = orbiters_ui::widgets::control(&h.ctx, "Previous instances").expect("its button is drawn").0.center();
    let press = |h: &mut Harness| {
        h.press(at);
        h.release(at);
    };
    let up = |h: &mut Harness| h.state.launcher_mut().places.previous.is_up();
    press(&mut h);
    h.settle();
    assert!(up(&mut h));
    h.frame(vec![key(Key::Escape)]);
    h.frame(Vec::new());
    assert!(!up(&mut h), "it closes");
    press(&mut h);
    assert!(up(&mut h), "up again");
    h.settle();
    assert!(up(&mut h), "and it stays");
}

/// REQUEST21 7: Where's Previous instances. Opening the list sends nothing; a row chosen is asked of VRChat (whether
/// it is still open), and only an open one becomes Where's choice, Play then starting VRChat in that very instance;
/// one VRChat says is closed offers a new instance of its world, which Play makes first and starts in; Escape puts the
/// list away with the choice kept. Signed out of VRChat, the list still shows and a row is a new public instance.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_previous_instance_chosen_in_where_is_where_play_starts_vrchat() {
    use crate::pages::launcher::destinations::HistoryView;
    use crate::pages::launcher::previous::Visit;
    use orbiters_core::launcher::{Action, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    let mut h = Harness::new();
    let data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, .. } = data.source.clone() else { panic!("the sample is signed in") };
    let world = |n: u32| format!("wrld_00000000-0000-4000-8000-{:012}", 500 + n);
    let rows = vec![
        Visit { world_id: world(1), instance: "31337~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)".into(), name: "Harbor Market".into(), at: 1_794_990_000 },
        Visit { world_id: world(2), instance: "4242~friends(usr_00000000-0000-4000-8000-000000000005)~region(jp)".into(), name: "Snowy Cabin".into(), at: 1_794_900_000 },
    ];
    let stage = |h: &mut Harness, data: &orbiters_core::launcher::LauncherState| {
        let l = h.state.launcher_mut();
        l.set_data(Arc::new(data.clone()));
        l.stand_in(1_795_000_000, "");
        l.places.stand_in(Some(HistoryView::default()), Vec::new(), None, true);
        l.places.previous.stand_in_rows(rows.clone());
    };
    stage(&mut h, &data);
    h.settle();
    let click = |h: &mut Harness, label: &str| {
        let (r, on) = orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label} is drawn"));
        assert!(on, "{label} takes a press");
        h.press(r.center());
        h.release(r.center());
        for _ in 0..30 {
            h.frame(Vec::new());
        }
    };
    let until = |h: &mut Harness, what: &str, done: &dyn Fn(&mut Harness) -> bool| {
        for _ in 0..4000 {
            if done(h) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
            h.frame(Vec::new());
        }
        panic!("{what}");
    };
    let sent = |h: &Harness| h.recorder.launcher.lock().unwrap().clone();
    // The list: nothing is sent or asked by opening it.
    click(&mut h, "Previous instances");
    assert!(h.state.launcher_mut().places.previous.is_up());
    assert!(orbiters_ui::widgets::control(&h.ctx, "Harbor Market").is_some() && orbiters_ui::widgets::control(&h.ctx, "Snowy Cabin").is_some());
    assert!(h.recorder.asked.lock().unwrap().is_empty() && sent(&h).is_empty(), "opening the list sends nothing");
    // Open: chosen once VRChat said so; Escape keeps the choice; Play starts VRChat in that instance.
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Harbor Market");
    until(&mut h, "VRChat's answer", &|h| h.state.launcher_mut().places.chosen_key().is_some());
    assert_eq!(h.recorder.asked.lock().unwrap().as_slice(), [format!("InstanceSeen {{ world: {:?}, instance: {:?}, max_age_ms: 30000 }}", world(1), rows[0].instance)]);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(rows[0].key().as_str()));
    assert!(sent(&h).is_empty(), "a choice starts nothing");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert!(!h.state.launcher_mut().places.previous.is_up(), "Escape puts the list away");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(rows[0].key().as_str()), "with the choice kept");
    click(&mut h, "Play in VR");
    let Some(Action::As { account, action }) = sent(&h).last().cloned() else { panic!("bound to the account: {:?}", sent(&h)) };
    assert_eq!(account, me);
    let Action::PlayAt { mode: LaunchMode::Vr, profile: 0, destination } = *action else { panic!("{action:?}") };
    assert_eq!((destination.world_id.as_str(), destination.instance_id.as_str()), (world(1).as_str(), rows[0].instance.as_str()));
    // Closed: not chosen by itself; a new instance of its world, made by VRChat at Play, then started in.
    *h.recorder.alive.lock().unwrap() = Some(false);
    click(&mut h, "Previous instances");
    click(&mut h, "Snowy Cabin");
    until(&mut h, "VRChat's answer", &|h| orbiters_ui::widgets::control(&h.ctx, "New instance of this world").is_some());
    assert_ne!(h.state.launcher_mut().places.chosen_key(), Some(rows[1].key().as_str()), "a closed instance is not taken silently");
    click(&mut h, "New instance of this world");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(rows[1].key().as_str()));
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    click(&mut h, "Play in Desktop");
    until(&mut h, "the new instance and the start", &|h| sent(&h).len() == 2);
    assert!(h.recorder.asked.lock().unwrap().iter().any(|a| a == &format!("CreateInstance {{ world: {:?}, access: FriendsPlus, region: Jp }}", world(2))), "{:?}", h.recorder.asked.lock().unwrap());
    let Some(Action::As { action, .. }) = sent(&h).last().cloned() else { panic!() };
    let Action::PlayAt { mode: LaunchMode::Desktop, destination, .. } = *action else { panic!("{action:?}") };
    assert_eq!((destination.world_id.as_str(), destination.instance_id.as_str()), (world(2).as_str(), MADE));
    // Signed out of VRChat: the list shows, a row is a new public instance at once, nothing asked of VRChat.
    let mut out = data.clone();
    out.source = Source::Nothing;
    out.possible = orbiters_core::launcher::Possible { play: true, ..Default::default() };
    out.invites.clear();
    let mut h = Harness::new();
    stage(&mut h, &out);
    h.settle();
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    assert!(h.recorder.asked.lock().unwrap().is_empty(), "nothing asked of VRChat signed out");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(rows[0].key().as_str()));
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    click(&mut h, "Play in VR");
    let last = match sent(&h).last().cloned() {
        Some(Action::As { action, .. }) => *action,
        Some(other) => other,
        None => panic!("Play sent nothing"),
    };
    let Action::PlayAt { destination, .. } = last else { panic!("{last:?}") };
    assert_eq!(destination.world_id, world(1));
    assert!(crate::controller::vrchat_data::public_instance(&destination.instance_id) && destination.instance_id.ends_with("~region(eu)"), "{}", destination.instance_id);
}

/// The account Where's previous instances are for, as the VRChat sign-in says (made-up): `user` signed in, or
/// connecting with its last known name.
fn vrchat_user(id: &str, name: &str) -> orbiters_core::vrchat_api::User {
    serde_json::from_value(serde_json::json!({ "id": id, "displayName": name })).unwrap()
}

/// verify-r21 Major 1 and verify2-r21 M3: with VRChat's session being restored (Connecting) and the friends list not
/// read yet, the previous instances' list neither offers to sign in nor turns a pick into a new public instance: the
/// instance picked is kept, Play starts nothing else meanwhile (not VRChat's own start, not a card chosen before), and it
/// is asked about once VRChat says who is signed in, even before the friends list arrives. Then Play goes there.
#[cfg(not(target_os = "macos"))]
#[test]
fn previous_instances_while_vrchat_connects_keep_the_pick_until_it_can_be_checked() {
    use orbiters_core::launcher::{Action, Source};
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(21, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    let mut data = (*h.state.launcher_mut().data).clone();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    // The friends list is VRCNext's copy (or nothing) while the session is restored.
    data.source = Source::Nothing;
    h.state.launcher_mut().set_data(Arc::new(data));
    h.snap.vrchat_login.user = None;
    h.snap.vrchat_login.allowed = false;
    h.snap.vrchat_login.restoring = true;
    h.snap.vrchat_login.known = Some(vrchat_user(&me, &name));
    h.settle();
    assert!(orbiters_ui::widgets::control(&h.ctx, "Sign in to VRChat").is_none(), "no sign-in while connecting");
    click(&mut h, "Previous instances");
    // The sheet says it is in front (chat and its keys stand aside), until it is put away.
    assert!(orbiters_ui::front::held(&h.ctx));
    click(&mut h, "Harbor Market");
    assert_eq!(h.state.launcher_mut().places.desk.selection().instance(), Some(&visit), "kept, not turned into a new public instance while connecting");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None, "not chosen before it was checked");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert!(!orbiters_ui::front::held(&h.ctx));
    try_click(&mut h, "Play in VR");
    let_pass(&mut h, 100);
    assert!(starts(&h).is_empty(), "Play while the pick is held: {:?}", starts(&h));
    assert!(h.recorder.asked.lock().unwrap().is_empty(), "nothing asked of VRChat before it says who is signed in");
    // VRChat says who it is; the friends list is still being read.
    *h.recorder.alive.lock().unwrap() = Some(true);
    h.snap.vrchat_login.restoring = false;
    h.snap.vrchat_login.allowed = true;
    h.snap.vrchat_login.known = None;
    h.snap.vrchat_login.user = Some(vrchat_user(&me, &name));
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    assert_eq!(h.recorder.asked.lock().unwrap().as_slice(), [format!("InstanceSeen {{ world: {:?}, instance: {:?}, max_age_ms: 30000 }}", visit.world_id, visit.instance)]);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(visit.key().as_str()), "rejoined once checked");
    click(&mut h, "Play in VR");
    let_pass(&mut h, 60);
    let sent = starts(&h);
    assert!(
        matches!(sent.as_slice(), [Action::PlayAt { destination, .. }] if (&destination.world_id, &destination.instance_id) == (&visit.world_id, &visit.instance)),
        "{sent:?}"
    );
}

/// verify-r21 Major 4: answers about instances cross. A later pick is never lost to an earlier pick's answer that
/// arrived after it, and a pick the person left (another card chosen) is not chosen again by its late answer.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_late_answer_never_takes_back_a_later_choice() {
    use crate::pages::launcher::destinations::HistoryView;
    use crate::pages::launcher::previous::Visit;
    use orbiters_core::launcher::Source;
    orbiters_ui::widgets::watch_controls();
    let mut h = Harness::new();
    let data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    let world = |n: u32| format!("wrld_00000000-0000-4000-8000-{:012}", 700 + n);
    let a = Visit { world_id: world(1), instance: "111~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)".into(), name: "Harbor Market".into(), at: 1_794_990_000 };
    let b = Visit { world_id: world(2), instance: "222~friends(usr_00000000-0000-4000-8000-000000000005)~region(jp)".into(), name: "Snowy Cabin".into(), at: 1_794_900_000 };
    {
        let l = h.state.launcher_mut();
        l.set_data(Arc::new(data.clone()));
        l.stand_in(1_795_000_000, "");
        l.places.stand_in(Some(HistoryView::default()), Vec::new(), None, true);
        l.places.previous.stand_in_rows(vec![a.clone(), b.clone()]);
    }
    h.snap.vrchat_login.allowed = true;
    h.snap.vrchat_login.user = Some(vrchat_user(&me, &name));
    h.settle();
    let press = |h: &mut Harness, label: &str| {
        let (r, _) = orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label} is drawn"));
        h.press(r.center());
        h.release(r.center());
    };
    // A answers after B, both before the next frame: B, the later pick, is what is chosen.
    let go = hold_open(&h, &a.instance, Some(true));
    h.recorder.alive_by.lock().unwrap().insert(b.instance.clone(), (Some(true), None));
    press(&mut h, "Previous instances");
    h.settle();
    press(&mut h, "Harbor Market");
    press(&mut h, "Snowy Cabin");
    undrawn_until(&h, "both asked about", |h| instance_checks(h) == 2);
    let_out(&h, go);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(b.key().as_str()), "the later pick, not left asking");
    // A picked, then left for Home world before VRChat answers: its late answer chooses nothing.
    let go = hold_open(&h, &a.instance, Some(true));
    press(&mut h, "Harbor Market");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    press(&mut h, "Home world");
    let_out(&h, go);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None, "Home world stays chosen");
}

/// Where, signed in to VRChat (verified) with the sample's friends list, its previous instances `rows` handed in.
fn where_signed_in(rows: Vec<crate::pages::launcher::previous::Visit>) -> Harness {
    use orbiters_core::launcher::Source;
    let mut h = Harness::new();
    let data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    {
        let l = h.state.launcher_mut();
        l.set_data(Arc::new(data));
        l.stand_in(1_795_000_000, "");
        l.places.stand_in(Some(crate::pages::launcher::destinations::HistoryView::default()), Vec::new(), None, true);
        if !rows.is_empty() {
            l.places.previous.stand_in_rows(rows);
        }
    }
    h.snap.vrchat_login.allowed = true;
    h.snap.vrchat_login.user = Some(vrchat_user(&me, &name));
    h.settle();
    h
}

/// Batch 1331: the question to link the VRChat account lay over "Play in Desktop" in a small window. It has its place in the page: Play stays where it
/// was and is pressed as before, and the answers are beside or under the words, never on them, whatever the width and the language.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_link_question_never_lies_on_play() {
    use crate::pages::vrchat_link_card as card;
    use crate::parts::vrchat_link::{Ask, Offer, Status};
    use orbiters_i18n::Language;
    widgets::watch_controls();
    let find = |h: &Harness, label: &str| widgets::control(&h.ctx, label).map(|c| c.0);
    let plays = |h: &Harness| ["Play in VR", "Play in Desktop"].map(|l| find(h, l).unwrap_or_else(|| panic!("{l} is drawn")));
    let inside = |r: Rect, size: Vec2| Rect::from_min_size(Pos2::ZERO, size).contains_rect(r);
    for language in [Language::En, Language::De, Language::Fr, Language::Ja, Language::Ru] {
        orbiters_i18n::in_language(language, || {
            // The page of the smallest window (1040 x 700, its side menu off), of a usual one, and of a narrow one.
            for size in [vec2(808.0, 700.0), vec2(1048.0, 820.0), vec2(520.0, 700.0)] {
                let mut h = where_signed_in(Vec::new());
                let settle = |h: &mut Harness, frames: usize| (0..frames).for_each(|_| drop(h.texts_sized(size)));
                settle(&mut h, 60);
                let before = plays(&h);
                for (why, popup) in [(false, true), (true, true), (true, false)] {
                    let at = format!("{language:?} {size:?} why {why} popup {popup}");
                    h.snap.vrchat_link = Status { read: true, open: true, friends_on_claim: why, offer: Some(Offer { vrchat_id: "usr_a".into(), display_name: "Nova Sample 1234567".into(), popup, ..Default::default() }), ..Default::default() };
                    settle(&mut h, 12);
                    assert_eq!(plays(&h), before, "{at}: Play does not move");
                    let answers: Vec<Rect> = [card::YES, card::NOT_NOW, card::NEVER].iter().filter_map(|l| find(&h, l)).collect();
                    assert_eq!(answers.len(), 3, "{at}: every answer is there");
                    // (Words are wider than the sign, which is 32.)
                    assert!(size.x < 800.0 || answers[2].width() > 60.0, "{at}: the way to end it is in words: {answers:?}");
                    for (i, a) in answers.iter().enumerate() {
                        assert!(before.iter().all(|p| !p.intersects(*a)), "{at}: {a:?} on Play {before:?}");
                        assert!(answers[i + 1..].iter().all(|b| !a.intersects(*b)), "{at}: {answers:?}");
                        assert!(a.right() <= size.x, "{at}: {a:?}");
                        assert!(size.x < 800.0 || inside(*a, size), "{at}: {a:?} is in sight without scrolling");
                    }
                }
            }
        });
    }
    // Each answer is what it says; and the page has the question, so nothing floats over it.
    let mut h = where_signed_in(Vec::new());
    h.snap.vrchat_link = Status { read: true, open: true, offer: Some(Offer { vrchat_id: "usr_a".into(), display_name: "Nova Sample".into(), popup: true, ..Default::default() }), ..Default::default() };
    h.settle();
    for (label, ask) in [(card::YES, Ask::Link { vrchat_id: "usr_a".into() }), (card::NOT_NOW, Ask::NotNow { vrchat_id: "usr_a".into() }), (card::NEVER, Ask::Never { vrchat_id: "usr_a".into() })] {
        let at = find(&h, label).unwrap().center();
        h.press(at);
        h.release(at);
        assert_eq!(h.recorder.links.lock().unwrap().last(), Some(&ask));
    }
    let asked = |h: &mut Harness, home: bool| {
        h.time += 1.0 / 60.0;
        let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1048.0, 780.0))), time: Some(h.time), ..Default::default() };
        let (ctl, snap, toasts, state) = (&h.ctl, &h.snap, &mut h.toasts, &mut h.state);
        let mut output = h.ctx.run_ui(input, |ui| {
            if home {
                let mut cx = Cx { ctl, snap, toasts: &mut *toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
                show(ui, &mut cx, state);
            }
            card::popup(ui, ctl, &snap.vrchat_link, ui.max_rect(), None);
        });
        output.textures_delta.clear();
        crate::pages::rest::texts(&output).matches("“Nova Sample” to Orbiters").count()
    };
    assert_eq!((0..30).map(|_| asked(&mut h, true)).max(), Some(1), "asked once on Home");
    assert_eq!((0..30).map(|_| asked(&mut h, false)).max(), Some(1), "the other pages keep the floating one");
}

/// Batch 1260: what stopped a start is said under Play, which may be past the end of the window (nothing there is drawn): the page goes to it.
#[cfg(windows)]
#[test]
fn a_start_easy_anti_cheat_stopped_comes_into_view() {
    use orbiters_core::anticheat::{Failure, Kind};
    let mut h = where_signed_in(Vec::new());
    let mut data = orbiters_core::launcher::sample();
    data.start_held = Some(orbiters_core::launcher::StartHeld { why: Some(Failure { kind: Kind::Repair, code: Some(30007), words: String::new() }), starts_at: None });
    h.state.launcher_mut().set_data(Arc::new(data));
    let says = "Easy Anti-Cheat needs a repair";
    let low = 420.0;
    assert!(!h.texts_in(low).contains(says), "past the end of this window, or this shows nothing");
    let seen = (0..120).filter(|_| h.texts_in(low).contains(says)).count();
    assert!(seen > 30 && h.texts_in(low).contains(says), "in view, and it stays: {seen}");
}

/// Batch 1129 D: Drop beside a copied link: offered where a card drops; while VRChat has not said (or not looked at) the avatar
/// worn, as it is, its click saying what it waits for; greyed where the avatar is known without N4N0 (or without its link
/// card), its click opening Unity projects (Add N4N0); none before the copy, nor without VRChat, nor (batch 1214) on an avatar
/// known without N4N0.
#[test]
fn drop_is_greyed_only_on_an_avatar_known_without_n4n0() {
    let mut snap = Snapshot::new(Settings::default());
    snap.vrchat.running = true;
    let mut menu = Menu::default();
    assert_eq!(drop_offer(&snap, &menu, false), None, "before the copy");
    assert_eq!(drop_offer(&snap, &menu, true), None, "VRChat has not confirmed an N4N0 avatar: Drop is hidden");
    snap.n4n0.avatar_id = Some("avtr_x".into());
    snap.n4n0.prop_sync = Some(8);
    assert_eq!(drop_offer(&snap, &menu, true), None, "loaded, not looked at yet: Drop stays hidden");
    snap.n4n0.avatar_read = true;
    snap.n4n0.prop_sync = None;
    assert_eq!(drop_offer(&snap, &menu, true), None, "without N4N0 Drop is hidden");
    snap.n4n0.prop_sync = Some(8);
    assert_eq!(drop_offer(&snap, &menu, true), Some(DropWhy::NoCard));
    menu.can_drop = true;
    assert_eq!(drop_offer(&snap, &menu, true), Some(DropWhy::Can));
    menu.can_drop = false;
    snap.vrchat.running = false;
    assert_eq!(drop_offer(&snap, &menu, true), None, "without VRChat");
    assert!(matches!(drop_act(DropWhy::Can, Target::DropPlaying), Act::Press(Target::DropPlaying)));
    assert!(matches!(drop_act(DropWhy::NoN4n0, Target::DropPlaying), Act::AddN4n0));
    assert!(matches!(drop_act(DropWhy::NoCard, Target::Drop(1)), Act::AddN4n0));
    assert!(matches!(drop_act(DropWhy::NoAvatarYet, Target::Drop(1)), Act::DropWaits));
    for why in [DropWhy::NoN4n0, DropWhy::NoCard] {
        assert!(why.greyed() && why.says().contains("Unity projects"), "{why:?}: says how to add it");
    }
    assert!(!DropWhy::NoAvatarYet.greyed() && !DropWhy::Can.greyed());
    assert!(!DropWhy::NoN4n0.visible() && !DropWhy::NoAvatarYet.visible() && DropWhy::Can.visible());
}

/// b1203 (Enzo's friend pressed "Sign in to VRChat" here and ended on the Orbiters website): Home's "Your VRChat
/// profile" card without a VRChat session offers what can be done now, by its name. Not signed in to Orbiters: the
/// Orbiters sign-in, said as such (pressed: that sign-in, which opens the browser); waiting in the browser, or Orbiters
/// said no: said, nothing to press; signed in (answered or not yet: yes by default): "Sign in to VRChat", which never
/// starts the Orbiters sign-in.
#[test]
fn the_vrchat_profile_card_never_sends_to_the_browser_under_vrchat_s_name() {
    use crate::pages::sign_in_words as words;
    use crate::state::AccountState;
    orbiters_ui::widgets::watch_controls();
    let fresh = |account: AccountState, refused: bool| {
        let mut h = Harness::new();
        let mut data = orbiters_core::launcher::sample();
        data.source = orbiters_core::launcher::Source::Nothing;
        data.possible.play = true;
        {
            let l = h.state.launcher_mut();
            l.set_data(Arc::new(data));
            l.stand_in(1_795_000_000, "");
        }
        h.snap.account.state = account;
        h.snap.vrchat_login.refused = refused;
        h.settle();
        h
    };
    let drawn = |h: &Harness, label: &str| orbiters_ui::widgets::control(&h.ctx, label).is_some();
    let vrchat = orbiters_i18n::tr("Sign in to VRChat");
    let orbiters = orbiters_i18n::tr(words::SIGN_IN_ORBITERS);

    // (Home's friends column and Where keep their own "Sign in to VRChat", which open Settings' VRChat card: it says
    // what stands in the way. This card is the one the friend pressed.)
    let card_line = orbiters_i18n::tr("Sign in to change your status, bio, picture and banner from here.");
    let mut h = fresh(AccountState::SignedOut, false);
    assert!(drawn(&h, orbiters), "not signed in to Orbiters: the Orbiters sign-in, by its name");
    assert!(!h.texts().contains(card_line));
    assert!(h.texts().contains(orbiters_i18n::tr(words::HOME_ORBITERS_FIRST)));
    click(&mut h, orbiters);
    assert_eq!(*h.recorder.sign_ins.lock().unwrap(), 1);

    let mut h = fresh(AccountState::SigningIn, false);
    assert!(!drawn(&h, orbiters));
    assert!(h.texts().contains(orbiters_i18n::tr(words::HOME_FINISH)));

    let mut h = fresh(AccountState::SignedIn { username: "TestMember".into() }, true);
    assert!(!drawn(&h, orbiters));
    assert!(h.texts().contains(orbiters_i18n::tr(words::HOME_NOT_OPEN)));

    let mut h = fresh(AccountState::SignedIn { username: "TestMember".into() }, false);
    assert!(drawn(&h, vrchat) && !drawn(&h, orbiters), "signed in, Orbiters not answered yet: the VRChat sign-in (yes by default)");
    assert!(h.texts().contains(card_line));
    // Every "Sign in to VRChat" of the page (the card's, Where's, the friends column's): none starts the Orbiters sign-in.
    click(&mut h, vrchat);
    assert_eq!(*h.recorder.sign_ins.lock().unwrap(), 0, "Sign in to VRChat never starts the Orbiters sign-in");
}

fn click(h: &mut Harness, label: &str) {
    let find = |h: &Harness| orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label} is drawn"));
    // Under the window's foot: the page is scrolled to it, as a person does.
    if find(h).0.bottom() > 770.0 {
        let down = vec2(0.0, 600.0 - find(h).0.bottom());
        h.frame(vec![Event::PointerMoved(pos2(400.0, 400.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: down, phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
        h.settle();
    }
    let (r, on) = find(h);
    assert!(on, "{label} takes a press");
    h.press(r.center());
    h.release(r.center());
    for _ in 0..30 {
        h.frame(Vec::new());
    }
}

#[cfg(target_os = "macos")]
#[test]
fn home_shows_an_update_and_a_repair_before_play_on_a_mac() {
    use orbiters_core::launcher::{EngineSetup, EngineTrouble, Game};
    orbiters_ui::widgets::watch_controls();
    let mut home = where_signed_in(Vec::new());
    let mut data = (*home.state.launcher_mut().data_for_tests()).clone();
    data.invites.clear();
    data.game = Game::NotRunning;
    let cache = crate::pages::cache_root();
    std::fs::create_dir_all(&cache).unwrap();
    for (name, words) in [("update", "Getting what runs VRChat on a Mac: 43 %"), ("preparing", "Repairing what runs VRChat…"), ("repair", "Repairing what runs VRChat: 50 %")] {
        data.engine_setup = (name == "update").then_some(EngineSetup::Downloading { percent: 43 });
        data.engine_trouble = (name != "update").then_some(EngineTrouble {
            action: orbiters_core::obelisk::EngineAction::Repair, paths: Vec::new(), repairing: true, percent: (name == "repair").then_some(50),
        });
        home.state.launcher_mut().set_data(Arc::new(data.clone()));
        home.settle();
        let texts = home.texts();
        assert!(texts.contains(words), "{texts}");
        if name != "update" {
            assert!(!texts.contains("Play VRChat"), "{texts}");
            let (button, enabled) = orbiters_ui::widgets::control(&home.ctx, "Play VRChat").unwrap();
            assert!(!enabled);
            let sent = home.recorder.launcher.lock().unwrap().len();
            home.press(button.center());
            home.release(button.center());
            assert_eq!(sent, home.recorder.launcher.lock().unwrap().len());
        }
        let mut canvas = crate::overlay::Canvas::new(1048, 780);
        let mut draw = |ui: &mut egui::Ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
            let mut cx = Cx { ctl: &home.ctl, snap: &home.snap, toasts: &mut home.toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
            show(ui, &mut cx, &mut home.state);
        };
        for frame in 0..8 {
            canvas.paint_ui(home.time + f64::from(frame) * 0.15, &mut draw);
        }
        let rgba = canvas.paint_ui(home.time + 1.3, draw);
        let path = cache.join(format!("home-{name}.png"));
        image::RgbaImage::from_raw(1048, 780, rgba.to_vec()).unwrap().save(&path).unwrap();
        println!("{}", path.display());
    }
}

/// The same over Wi-Fi: how to connect is asked first, the app and the pairing stand in the place of the cable's steps, the digits typed go to the engine, and the start
/// is made by itself. Where Wi-Fi is gone since it was chosen that is said, and the cable is never taken in its place.
#[cfg(target_os = "macos")]
#[test]
fn the_guide_over_wifi_asks_first_pairs_and_starts() {
    use orbiters_core::launcher::{Action, Game, LaunchMode, LauncherState};
    use orbiters_core::mac_vr::{Link, PairState, Paired, Pairing, VrJob, VrStatus};
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    h.snap.settings.launch.mac_vr = true;
    h.snap.launcher.vr.offered = true;
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    data.invites.clear();
    (data.vr.offered, data.vr.knows_wifi, data.game) = (true, true, Game::NotRunning);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    // A newer engine on its way: the button says so; then its parts for the headset, and only after them it is said to be ready.
    data.vr.engine = Some(43);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    assert!(h.texts().contains("Downloading what VR needs: 43 %"), "{}", h.texts());
    (data.vr.engine, data.vr.engine_new) = (None, Some("0.1.20".into()));
    let mut old_parts = VrStatus::default();
    (old_parts.pack.installed, old_parts.pack.update) = (true, true);
    data.vr.status = Some(old_parts);
    for (job, asked) in [(Some(VrJob::InstallForWifi), false), (None, true), (None, false)] {
        (data.vr.job, data.vr.engine_asked) = (job, asked);
        assert_eq!(data.vr.ready(), None, "{job:?} {asked}");
    }
    data.vr.status = None;
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    assert!(h.texts().contains("New engine ready: 0.1.20"), "{}", h.texts());
    // A press during the download waits for it.
    data.vr.engine = Some(43);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    click(&mut h, "Play in VR");
    data.vr.looks += 1;
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    assert!(h.texts().contains("Downloading what VR needs: 43 %"), "{}", h.texts());
    data.vr.engine = None;
    data.vr.engine_new = None;
    let says = |h: &mut Harness, data: &LauncherState, words: &str| {
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        let texts = h.texts();
        assert!(texts.contains(words), "{words}: {texts}");
    };
    let asked = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().map(|a| match a { Action::As { action, .. } => (**action).clone(), other => other.clone() }).collect::<Vec<_>>();
    let mut status = VrStatus::default();
    status.pack.installed = true;
    (data.vr.looks, data.vr.status) = (data.vr.looks + 1, Some(status.clone()));
    says(&mut h, &data, "Starting VRChat…");
    (data.vr.invitation, data.vr.invitation_known) = (Some("https://www.meta.com/s/a".into()), true);
    says(&mut h, &data, "the sound stays on this Mac");
    click(&mut h, "Use Wi-Fi");
    says(&mut h, &data, "Open the invitation");
    assert!(h.texts().contains("The sound stays on this Mac"), "before the steps too");
    click(&mut h, "It is installed");
    says(&mut h, &data, "It shows six digits, which you type here.");
    assert!(!asked(&h).contains(&Action::PairVr), "macOS' question waits for the press");
    click(&mut h, "Pair the headset");
    assert!(asked(&h).contains(&Action::PairVr));
    data.vr.pairing = Some(Pairing { state: PairState::EnterCode, headset: Some("Quest Pro".into()), answers: 2 });
    says(&mut h, &data, "Quest Pro shows six digits.");
    assert!(!asked(&h).iter().any(|a| matches!(a, Action::PlayOn { .. })));
    status.wifi.paired.push(Paired { id: "a".into(), name: "Quest Pro".into() });
    (data.vr.looks, data.vr.status, data.vr.pairing) = (data.vr.looks + 1, Some(status.clone()), None);
    says(&mut h, &data, "Starting VRChat…");
    assert_eq!(asked(&h).iter().filter(|a| matches!(a, Action::PlayOn { mode: LaunchMode::Vr, .. })).count(), 1);

    let mut h = where_signed_in(Vec::new());
    (h.snap.settings.launch.mac_vr, h.snap.settings.launch.mac_vr_link, h.snap.launcher.vr.offered) = (true, Some(Link::Wifi), true);
    status.wifi.paired.clear();
    (data.vr.looks, data.vr.status, data.vr.invitation) = (1, Some(status), None);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    click(&mut h, "Play in VR");
    data.vr.looks = 2;
    says(&mut h, &data, "cannot be set up over Wi-Fi right now");
}

/// Play in VR on a Mac, from the press to the picture in the headset: the guide is there before any answer, each step goes on when the engine sees it done, the start
/// is made once and by itself, one that failed leads back to what lacks, and a VRChat on the desktop is closed first, with the pause after it waited for.
#[cfg(target_os = "macos")]
#[test]
fn the_guide_leads_from_play_in_vr_to_the_picture_in_the_headset() {
    use orbiters_core::launcher::{Action, Game, LaunchMode, LauncherState};
    use orbiters_core::mac_vr::{App, Headset, Stage, VrRun, VrStatus, VrStop};
    orbiters_ui::widgets::watch_controls();
    let ready = {
        let mut status = VrStatus { app: Some(App { installed: true, ..Default::default() }), ..Default::default() };
        (status.pack.installed, status.tools.installed, status.headset.state) = (true, true, Headset::Ready);
        status
    };
    let begin = |game: Game| {
        let mut h = where_signed_in(Vec::new());
        h.snap.settings.launch.mac_vr = true;
        h.snap.launcher.vr.offered = true;
        let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
        data.invites.clear();
        (data.vr.offered, data.game) = (true, game);
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        click(&mut h, "Play in VR");
        (h, data)
    };
    let says = |h: &mut Harness, data: &LauncherState, words: &str| {
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        let texts = h.texts();
        assert!(texts.contains(words), "{words}: {texts}");
    };
    let starts = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().filter_map(|a| match a {
        Action::As { action, .. } => match **action { Action::PlayOn { mode, .. } => Some(mode), _ => None },
        _ => None,
    }).collect::<Vec<_>>();
    let answer = |data: &mut LauncherState, status: &VrStatus| (data.vr.looks, data.vr.status) = (data.vr.looks + 1, Some(status.clone()));

    let (mut h, mut data) = begin(Game::NotRunning);
    says(&mut h, &data, "Starting VRChat…");
    answer(&mut data, &VrStatus::default());
    says(&mut h, &data, "N4N0 downloads what sends VRChat's picture to the headset");
    assert_eq!(starts(&h), [], "nothing starts while something lacks");
    answer(&mut data, &ready);
    says(&mut h, &data, "Starting VRChat…");
    assert_eq!(starts(&h), [LaunchMode::Vr], "once, by itself");
    let run = |state, fps| Some(VrRun { state, fps, rate: None });
    (data.game, data.vr.run) = (Game::Starting(LaunchMode::Vr), run(Stage::OpenTheApp, None));
    says(&mut h, &data, "Open OXRSys, and leave it open.");
    // It failed over the question in the headset: back to that step, and on by itself once it is answered.
    (data.game, data.vr.run) = (Game::NotRunning, None);
    (data.vr.refused, data.vr.stopped) = (1, Some(VrStop { code: "unauthorized".into(), why: "w".into(), wait: None }));
    let mut asks = ready.clone();
    (asks.headset.state, asks.app) = (Headset::Unauthorized, None);
    says(&mut h, &data, "Looking for your headset…");
    answer(&mut data, &asks);
    says(&mut h, &data, "Waiting for your answer in the headset…");
    answer(&mut data, &ready);
    says(&mut h, &data, "Starting VRChat…");
    assert_eq!(starts(&h).len(), 2);
    // One that failed with nothing lacking says why, and waits for the press.
    (data.vr.refused, data.vr.stopped) = (2, Some(VrStop { code: "vr_no_connection".into(), why: "Not in time.".into(), wait: None }));
    says(&mut h, &data, "Looking for your headset…");
    answer(&mut data, &ready);
    says(&mut h, &data, "Not in time.");
    assert_eq!(starts(&h).len(), 2, "never again by itself");
    click(&mut h, "Try again");
    answer(&mut data, &ready);
    (data.game, data.vr.run) = (Game::Running(LaunchMode::Vr), run(Stage::Connected, None));
    says(&mut h, &data, "VRChat is opening");
    data.vr.run = run(Stage::Connected, Some(36.0));
    says(&mut h, &data, "Put the headset on: VRChat is there.");

    let (mut h, mut data) = begin(Game::Running(LaunchMode::Desktop));
    says(&mut h, &data, "Close it, and it starts in your headset by itself.");
    assert_eq!(starts(&h), []);
    data.game = Game::NotRunning;
    says(&mut h, &data, "Looking for your headset…");
    answer(&mut data, &ready);
    says(&mut h, &data, "Starting VRChat…");
    (data.vr.refused, data.vr.stopped) = (1, Some(VrStop { code: String::new(), why: "w".into(), wait: Some(2) }));
    says(&mut h, &data, "It starts by itself in");
    std::thread::sleep(Duration::from_millis(2100));
    h.settle();
    answer(&mut data, &ready);
    says(&mut h, &data, "Starting VRChat…");
    assert_eq!(starts(&h), [LaunchMode::Vr; 2]);
}

/// Play in VR on a Mac whose headset is paired: the press starts VRChat at once and once, with no guide in the way (owner, 2026-12-29); under the button stands what the
/// headset waits for, and the guide is one press from there. A start given up leaves nothing open, one that failed brings the guide with its reason.
#[cfg(target_os = "macos")]
#[test]
fn play_in_vr_starts_at_once_when_the_headset_is_ready() {
    use orbiters_core::launcher::{Action, Game, LaunchMode, LauncherState};
    use orbiters_core::mac_vr::{Link, Paired, Stage, VrRun, VrStatus, VrStop};
    orbiters_ui::widgets::watch_controls();
    let guide = "Start VRChat in the headset";
    let show = |h: &mut Harness, data: &LauncherState| {
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        h.texts()
    };
    let starts = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().filter(|a| matches!(a, Action::As { action, .. } if matches!(**action, Action::PlayOn { mode: LaunchMode::Vr, .. }))).count();
    let begin = || {
        let mut h = where_signed_in(Vec::new());
        (h.snap.settings.launch.mac_vr, h.snap.settings.launch.mac_vr_link, h.snap.launcher.vr.offered) = (true, Some(Link::Wifi), true);
        let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
        data.invites.clear();
        let mut status = VrStatus::default();
        status.pack.installed = true;
        status.wifi.paired.push(Paired { id: "a".into(), name: "Quest Pro".into() });
        (data.vr.offered, data.vr.knows_wifi, data.vr.status, data.vr.run_link, data.game) = (true, true, Some(status), Link::Wifi, Game::NotRunning);
        data.vr.invitation_known = true;
        show(&mut h, &data);
        click(&mut h, "Play in VR");
        let texts = show(&mut h, &data);
        assert!(texts.contains("Starting VRChat…") && !texts.contains(guide), "{texts}");
        assert_eq!(starts(&h), 1, "with no look before it");
        (h, data)
    };
    let run = |state, fps| Some(VrRun { state, fps, rate: None });
    let (mut h, mut data) = begin();
    (data.game, data.vr.run) = (Game::Starting(LaunchMode::Vr), run(Stage::OpenTheApp, None));
    let texts = show(&mut h, &data);
    assert!(texts.contains("open Orbiters VR in its library") && !texts.contains(guide), "{texts}");
    click(&mut h, "Show me how");
    assert!(show(&mut h, &data).contains(guide));

    let (mut h, mut data) = begin();
    (data.game, data.vr.run) = (Game::Running(LaunchMode::Vr), run(Stage::Connected, Some(36.0)));
    let texts = show(&mut h, &data);
    assert!(texts.contains("at 36 frames per second") && !texts.contains(guide), "{texts}");
    (data.game, data.vr.run) = (Game::NotRunning, None);
    let texts = show(&mut h, &data);
    assert!(!texts.contains(guide) && !texts.contains("Starting VRChat…"), "{texts}");

    let (mut h, mut data) = begin();
    (data.vr.refused, data.vr.stopped) = (1, Some(VrStop { code: "vr_no_connection".into(), why: "Not in time.".into(), wait: None }));
    show(&mut h, &data);
    data.vr.looks += 1;
    let texts = show(&mut h, &data);
    assert!(texts.contains("Not in time.") && texts.contains(guide), "{texts}");
    assert_eq!(starts(&h), 1);
}

/// Home in the headset is not drawn from the moment the game has the headset, and the window's not on another page: a start seen from there no more is over with the press, and
/// after the game nothing claims that VRChat did not start. One that failed meanwhile still brings the guide with its reason.
#[cfg(target_os = "macos")]
#[test]
fn a_press_of_play_in_vr_ends_with_the_page_that_is_left() {
    use orbiters_core::launcher::Game;
    use orbiters_core::mac_vr::{Link, Paired, VrStatus, VrStop};
    orbiters_ui::widgets::watch_controls();
    let guide = "Start VRChat in the headset";
    for fails in [false, true] {
        let mut h = where_signed_in(Vec::new());
        (h.snap.settings.launch.mac_vr, h.snap.settings.launch.mac_vr_link, h.snap.launcher.vr.offered) = (true, Some(Link::Wifi), true);
        let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
        data.invites.clear();
        let mut status = VrStatus::default();
        status.pack.installed = true;
        status.wifi.paired.push(Paired { id: "a".into(), name: "Quest Pro".into() });
        (data.vr.offered, data.vr.knows_wifi, data.vr.status, data.vr.run_link, data.game, data.vr.invitation_known) = (true, true, Some(status), Link::Wifi, Game::NotRunning, true);
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        click(&mut h, "Play in VR");
        h.settle();
        assert!(h.texts().contains("Starting VRChat…"), "{}", h.texts());
        let ctl = h.ctl.clone();
        h.state.left(&ctl);
        if fails {
            (data.vr.refused, data.vr.stopped) = (1, Some(VrStop { code: "vr_no_connection".into(), why: "Not in time.".into(), wait: None }));
        }
        // (The reason is said with what the headset lacks, once that is looked at again.)
        for _ in 0..2 {
            data.vr.looks += 1;
            h.state.launcher_mut().set_data(Arc::new(data.clone()));
            h.settle();
        }
        let texts = h.texts();
        assert!(!texts.contains("Starting VRChat…"), "{texts}");
        assert_eq!((texts.contains("Not in time."), texts.contains(guide)), (fails, fails), "{texts}");
    }
}

/// A Mac: the profile choice of Windows' Home under its one Play button, for one VRChat at a time. Play starts the profile
/// chosen; while one runs or starts, no other does, and nothing is sent.
#[cfg(target_os = "macos")]
#[test]
fn a_mac_s_play_starts_the_profile_chosen_and_none_beside_a_running_one() {
    use orbiters_core::launcher::{Action, Game, GameProfile, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    data.invites.clear();
    data.game = Game::NotRunning;
    let stage = |h: &mut Harness, data: &mut orbiters_core::launcher::LauncherState, game: Game, on: Option<u32>| {
        let mode = |p: u32, up: bool| (up && on == Some(p)).then_some(LaunchMode::Desktop);
        let (running, starting) = (matches!(game, Game::Running(_)), matches!(game, Game::Starting(_)));
        let profile = |p: u32, account: &str| GameProfile { profile: p, account: Some(account.into()), running: mode(p, running), starting: mode(p, starting), assistant: false };
        data.profiles = vec![profile(0, &name), profile(1, "Sample Alt")];
        data.game = game;
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
    };
    stage(&mut h, &mut data, Game::NotRunning, None);
    let sent = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().filter(|a| matches!(a, Action::As { action, .. } if matches!(**action, Action::PlayOn { .. }))).cloned().collect::<Vec<_>>();
    let on = |profile| Action::As { account: me.clone(), action: Box::new(Action::PlayOn { mode: LaunchMode::Desktop, profile }) };
    let own = format!("0 · {name}");
    click(&mut h, "Play VRChat");
    assert_eq!(sent(&h), [on(0)], "the default profile");
    click(&mut h, "1 · Sample Alt");
    click(&mut h, "Play VRChat");
    assert_eq!(sent(&h), [on(0), on(1)]);
    click(&mut h, "Another profile");
    click(&mut h, "Play VRChat");
    assert_eq!(sent(&h), [on(0), on(1), on(2)]);
    let played = |h: &Harness| orbiters_ui::widgets::control(&h.ctx, "Play VRChat").expect("the button stays").1;
    for game in [Game::Running(LaunchMode::Desktop), Game::Starting(LaunchMode::Desktop)] {
        stage(&mut h, &mut data, game, Some(1));
        for chip in ["Profile 2", own.as_str(), "1 · Sample Alt"] {
            click(&mut h, chip);
            assert!(!played(&h), "{chip}: Play starts nothing");
            let (r, _) = orbiters_ui::widgets::control(&h.ctx, "Play VRChat").unwrap();
            h.press(r.center());
            h.release(r.center());
        }
        assert_eq!(sent(&h).len(), 3);
    }
    // Quit: the one chosen starts.
    stage(&mut h, &mut data, Game::NotRunning, None);
    click(&mut h, &own);
    click(&mut h, "Play VRChat");
    assert_eq!(sent(&h).last(), Some(&on(0)));
    assert!(orbiters_ui::widgets::control(&h.ctx, "Play in VR").is_none() && orbiters_ui::widgets::control(&h.ctx, "Play in Desktop").is_none());
}

/// K2: where several profiles are used, an invite is offered on any profile not known to be another's (VRChat starts without it,
/// and it is delivered once its account is proven), and an event's private place too; on one known to be another's, as
/// before, not the invite. While VRChat's log cannot be read, nothing private is, and Home says that this is why and what to
/// do.
#[test]
fn a_private_place_is_offered_on_any_profile_not_known_to_be_another_s() {
    use crate::pages::launcher::destinations::EventSoon;
    use orbiters_core::launcher::{Action, Game, GameProfile, InstanceAccess, Invite, InviteKind, LogTrouble, Place, Source};
    orbiters_ui::widgets::watch_controls();
    let play = if cfg!(target_os = "macos") { "Play VRChat" } else { "Play in Desktop" };
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let Source::SignedIn { name, .. } = data.source.clone() else { panic!("the sample is signed in") };
    data.game = Game::NotRunning;
    data.several_profiles = true;
    data.profiles = vec![
        GameProfile { profile: 0, account: Some(name.clone()), ..Default::default() },
        // Nobody was ever seen on it: whose it is, the VRChat started there will say.
        GameProfile { profile: 1, ..Default::default() },
        GameProfile { profile: 2, account: Some("Sample Alt".into()), ..Default::default() },
    ];
    data.invites = vec![Invite {
        id: "synthetic".into(),
        from_id: String::new(),
        from_name: "Sample".into(),
        kind: InviteKind::Invite,
        from_icon: String::new(),
        received_at: 0,
        photo: None,
        message: String::new(),
        place: Some(Place {
            world_id: "wrld_00000000-0000-4000-8000-000000000801".into(),
            instance_id: "7~private(test)~region(eu)~nonce(synthetic)".into(),
            world_name: "Sample private room".into(),
            world_picture: String::new(),
            access: InstanceAccess::Invite,
            region: "eu".into(),
        }),
    }];
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    let event = |id: &str, n: u32, title: &str, instance: &str| EventSoon { id: id.into(), title: title.into(), starts_at: 1_795_000_000, location: Some(format!("wrld_00000000-0000-4000-8000-00000000090{n}:{instance}")), ..Default::default() };
    let events = vec![event("a", 1, "Sample open meetup", "5~region(eu)"), event("b", 2, "Sample closed meetup", "6~group(grp_x)~groupAccessType(members)~region(eu)")];
    h.state.launcher_mut().places.stand_in(Some(crate::pages::launcher::destinations::HistoryView::default()), events, None, true);
    h.settle();
    let sent = |h: &mut Harness| -> Vec<Action> {
        h.recorder.launcher.lock().unwrap().drain(..).map(|a| if let Action::As { action, .. } = a { *action } else { a }).collect()
    };
    let there = |h: &Harness, label: &str| orbiters_ui::widgets::control(&h.ctx, label).is_some();
    let own = format!("0 · {name}");
    for (chip, profile) in [(own.as_str(), 0), ("Profile 1", 1), ("Another profile", 3)] {
        click(&mut h, chip);
        click(&mut h, "Sample private room");
        click(&mut h, play);
        assert!(matches!(sent(&mut h).as_slice(), [Action::AcceptInviteOn { invite, profile: p, .. }] if invite == "synthetic" && *p == profile), "{chip}");
        click(&mut h, "Sample open meetup");
        click(&mut h, play);
        assert!(matches!(sent(&mut h).as_slice(), [Action::PlayAt { destination, profile: p, .. }] if destination.instance_id == "5~region(eu)" && *p == profile), "{chip}");
        click(&mut h, "Home world");
    }
    // (Without the invite, its card fits.)
    let invites = std::mem::take(&mut data.invites);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    click(&mut h, "Profile 1");
    click(&mut h, "Sample closed meetup");
    click(&mut h, play);
    assert!(matches!(sent(&mut h).as_slice(), [Action::PlayAt { destination, profile: 1, .. }] if destination.instance_id.starts_with("6~group")));
    click(&mut h, "Home world");
    data.invites = invites;
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    // Another account's: nothing private (an event's invite arrives at home).
    click(&mut h, "2 · Sample Alt");
    assert!(!there(&h, "Sample private room"));
    click(&mut h, "Sample closed meetup");
    click(&mut h, play);
    assert!(matches!(sent(&mut h).as_slice(), [Action::PlayOn { profile: 2, .. }]));
    // VRChat's log cannot be read: nothing private, on any profile; a public place and VRChat's own start stay.
    click(&mut h, &own);
    for trouble in [LogTrouble::NoFolder, LogTrouble::NotWritten, LogTrouble::Denied("/x/VRChat".into())] {
        data.log_trouble = Some(trouble.clone());
        h.state.launcher_mut().set_data(Arc::new(data.clone()));
        h.settle();
        assert!(!there(&h, "Sample private room"), "{trouble:?}");
        click(&mut h, "Sample open meetup");
        click(&mut h, play);
        assert!(matches!(sent(&mut h).as_slice(), [Action::PlayAt { destination, .. }] if destination.instance_id == "5~region(eu)"), "{trouble:?}");
        click(&mut h, "Home world");
        click(&mut h, play);
        assert!(matches!(sent(&mut h).as_slice(), [Action::PlayOn { profile: 0, .. }]), "{trouble:?}");
        let said = crate::pages::launcher::destinations::log_words(&trouble);
        assert!(said.contains("Private places need VRChat's log") && (said.contains("turn on Logging") || said.contains("allow Orbiters - N4N0 to read")), "why, and what to do: {said}");
    }
    // One profile alone: as it always was, whatever its log.
    data.several_profiles = false;
    data.profiles = vec![GameProfile::default()];
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    click(&mut h, "Sample private room");
    click(&mut h, play);
    assert!(matches!(sent(&mut h).as_slice(), [Action::AcceptInviteOn { profile: 0, .. }]));
}

/// R1: while a private place is on its way Home says both steps, then why it was not delivered, with another try; × gives it
/// up. Nothing of it is said where no place is.
#[test]
fn home_says_both_steps_of_a_private_place_and_why_it_was_not_delivered() {
    use crate::pages::launcher::hero::joining_line;
    use orbiters_core::launcher::{Action, Game, JoinFailure, JoinStep, Joining, LaunchMode, LogTrouble};
    orbiters_ui::widgets::watch_controls();
    let joining = |step: JoinStep| Joining { world: "Sample private room".into(), step };
    assert!(joining_line(&joining(JoinStep::Starting)).starts_with("Starting VRChat, then joining Sample private room"));
    assert!(joining_line(&joining(JoinStep::SigningIn)).contains("who is signed in"));
    assert!(joining_line(&joining(JoinStep::Entering)).contains("first world"));
    assert_eq!(joining_line(&joining(JoinStep::Arriving)), "Joining Sample private room…");
    for (why, says) in [
        (JoinFailure::OtherAccount, "another account"),
        (JoinFailure::NoProof, "did not say in time"),
        (JoinFailure::Gone, "closed too soon"),
        (JoinFailure::Log(LogTrouble::NotWritten), "Logging"),
        (JoinFailure::NotSent("no network".into()), "no network"),
        (JoinFailure::WentElsewhere("Sample Home".into()), "went to Sample Home instead"),
        (JoinFailure::Ignored, "while it was loading a world"),
        (JoinFailure::Refused("Bad response data.".into()), "could not find this instance"),
        (JoinFailure::Refused("Instance is closed.".into()), "(Instance is closed.)"),
        (JoinFailure::NotArrived, "did not go there"),
    ] {
        let line = joining_line(&joining(JoinStep::Failed(why)));
        assert!(line.starts_with("Sample private room was not joined") && line.contains(says), "{line}");
    }
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let there = |h: &Harness, label: &str| orbiters_ui::widgets::control(&h.ctx, label).is_some();
    let again = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().map(|a| if let Action::As { action, .. } = a { (**action).clone() } else { a.clone() }).filter(|a| matches!(a, Action::JoinAgain | Action::ForgetJoining)).collect::<Vec<_>>();
    data.game = Game::Starting(LaunchMode::Desktop);
    data.joining = Some(joining(JoinStep::Starting));
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    assert!(!there(&h, "Try again"), "on its way");
    data.game = Game::Running(LaunchMode::Desktop);
    data.joining = Some(joining(JoinStep::Failed(JoinFailure::OtherAccount)));
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    click(&mut h, "Try again");
    assert_eq!(again(&h), [Action::JoinAgain]);
    data.joining = None;
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    assert!(!there(&h, "Try again"));
}

/// Tenth verification: Join into a game that runs asks for that game alone (none is started for it if it is gone by then):
/// on an invite's card, and on a friend's profile.
#[cfg(target_os = "macos")]
#[test]
fn join_into_a_running_game_never_asks_for_a_start() {
    use orbiters_core::launcher::{Action, Game, GameProfile, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    for starting in [false, true] {
        let mut h = where_signed_in(Vec::new());
        let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
        let Source::SignedIn { name, .. } = data.source.clone() else { panic!() };
        let (running, start) = ((!starting).then_some(LaunchMode::Desktop), starting.then_some(LaunchMode::Desktop));
        data.game = if starting { Game::Starting(LaunchMode::Desktop) } else { Game::Running(LaunchMode::Desktop) };
        data.profiles = vec![GameProfile { profile: 0, account: Some(name), running, starting: start, assistant: false }, GameProfile { profile: 2, ..Default::default() }];
        h.state.launcher_mut().set_data(Arc::new(data));
        h.settle();
        let sent = |h: &Harness| h.recorder.launcher.lock().unwrap().iter().map(|a| if let Action::As { action, .. } = a { (**action).clone() } else { a.clone() }).collect::<Vec<_>>();
        if !starting {
            click(&mut h, "Join now");
            assert!(sent(&h).iter().any(|a| matches!(a, Action::AcceptInviteRunning { .. })) && !sent(&h).iter().any(|a| matches!(a, Action::AcceptInvite { .. })), "{:?}", sent(&h));
        }
        open_profile_of(&mut h, "Nova Sample");
        click(&mut h, "Join");
        assert!(sent(&h).iter().any(|a| matches!(a, Action::JoinRunning { .. })) && !sent(&h).iter().any(|a| matches!(a, Action::Play { .. } | Action::PlayAt { .. })), "{:?}", sent(&h));
    }
}

/// R4: the × of the chip chosen takes a profile that does not run off Home's choice (the default one's, one VRChat runs on, and
/// one not chosen have none), also one only added here.
#[test]
fn a_profile_s_chip_can_be_taken_off_the_choice() {
    use orbiters_core::launcher::{Action, Game, GameProfile, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let Source::SignedIn { name, .. } = data.source.clone() else { panic!("the sample is signed in") };
    data.game = Game::NotRunning;
    data.profiles = vec![GameProfile { profile: 0, account: Some(name.clone()), ..Default::default() }, GameProfile { profile: 1, account: Some("Sample Alt".into()), ..Default::default() }];
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    let x_of = |h: &mut Harness, label: &str| {
        let (chip, _) = orbiters_ui::widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label} is drawn"));
        h.press(pos2(chip.right() - 14.0, chip.center().y));
        h.release(pos2(chip.right() - 14.0, chip.center().y));
        h.settle();
    };
    let forgot = |h: &mut Harness| -> Vec<u32> {
        let sent: Vec<Action> = h.recorder.launcher.lock().unwrap().drain(..).map(|a| if let Action::As { action, .. } = a { *action } else { a }).collect();
        sent.into_iter().filter_map(|a| if let Action::ForgetProfile { profile } = a { Some(profile) } else { None }).collect()
    };
    let own = format!("0 · {name}");
    x_of(&mut h, &own);
    x_of(&mut h, &own);
    assert_eq!(forgot(&mut h), [0u32; 0], "the default one stays");
    // The first press chooses it; its × then takes it off.
    x_of(&mut h, "1 · Sample Alt");
    assert_eq!(forgot(&mut h), [0u32; 0]);
    x_of(&mut h, "1 · Sample Alt");
    assert_eq!(forgot(&mut h), [1]);
    // VRChat runs on it: no ×.
    data.game = Game::Running(LaunchMode::Desktop);
    data.profiles[1].running = Some(LaunchMode::Desktop);
    h.state.launcher_mut().set_data(Arc::new(data.clone()));
    h.settle();
    x_of(&mut h, "1 · Sample Alt");
    x_of(&mut h, "1 · Sample Alt");
    assert_eq!(forgot(&mut h), [0u32; 0]);
    // One added here and never started.
    data.game = Game::NotRunning;
    data.profiles.truncate(1);
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    click(&mut h, "Another profile");
    x_of(&mut h, "Profile 1");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Profile 1").is_none(), "gone at once");
}

fn frames_until(h: &mut Harness, what: &str, done: impl Fn(&mut Harness) -> bool) {
    for _ in 0..4000 {
        if done(h) {
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
    panic!("{what}");
}

/// verify-r21 Major 4: VRChat's "open" is good for a minute (`previous::OPEN_FOR`). Play on an instance chosen
/// longer ago asks VRChat again first: still open, VRChat starts there; closed since, nothing starts and the page
/// says so.
#[cfg(not(target_os = "macos"))]
#[test]
fn an_old_open_is_asked_again_at_play_and_a_closed_one_starts_nothing() {
    use crate::pages::launcher::previous::{Visit, OPEN_FOR};
    use orbiters_core::launcher::Action;
    orbiters_ui::widgets::watch_controls();
    let visit = Visit { world_id: "wrld_00000000-0000-4000-8000-000000000801".into(), instance: "4242~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)".into(), name: "Harbor Market".into(), at: 1_794_990_000 };
    let mut h = where_signed_in(vec![visit.clone()]);
    let instances = |h: &Harness| h.recorder.asked.lock().unwrap().iter().filter(|a| a.starts_with("Instance")).count();
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    // Within the minute: Play goes at once, nothing asked again.
    click(&mut h, "Play in VR");
    assert_eq!(instances(&h), 1);
    assert_eq!(h.recorder.launcher.lock().unwrap().len(), 1);
    // Older than that, closed meanwhile: asked again, nothing starts, the choice goes, and the page says why.
    h.state.launcher_mut().places.desk.age_check(OPEN_FOR + Duration::from_secs(5));
    *h.recorder.alive.lock().unwrap() = Some(false);
    click(&mut h, "Play in VR");
    frames_until(&mut h, "asked again", |h| h.recorder.asked.lock().unwrap().iter().filter(|a| a.starts_with("Instance")).count() == 2);
    frames_until(&mut h, "answered", |h| !h.state.launcher_mut().places.desk.rechecking());
    assert_eq!(h.recorder.launcher.lock().unwrap().len(), 1, "a closed instance starts nothing");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None);
    assert!(h.state.launcher_mut().places.notice().is_some_and(|n| n.contains("Harbor Market")), "{:?}", h.state.launcher_mut().places.notice());
    // Chosen again, aged, still open: asked again, then VRChat starts there.
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    h.state.launcher_mut().places.desk.age_check(OPEN_FOR + Duration::from_secs(5));
    let asked = instances(&h);
    click(&mut h, "Play in VR");
    frames_until(&mut h, "started after asking", |h| h.recorder.launcher.lock().unwrap().len() == 2);
    assert_eq!(instances(&h), asked + 1);
    let last = match h.recorder.launcher.lock().unwrap().last().cloned() {
        Some(Action::As { action, .. }) => *action,
        Some(other) => other,
        None => unreachable!(),
    };
    let Action::PlayAt { destination, .. } = last else { panic!("{last:?}") };
    assert_eq!(destination.instance_id, visit.instance);
}

/// verify-r21 Major 5: the history read is slow; the sheet is closed before it ends and opened again after: the
/// rows come (it never stays on its stand-ins).
#[cfg(not(target_os = "macos"))]
#[test]
fn a_history_read_ending_while_the_sheet_is_closed_is_not_lost() {
    use crate::pages::launcher::previous::Visit;
    orbiters_ui::widgets::watch_controls();
    let visit = Visit { world_id: "wrld_00000000-0000-4000-8000-000000000851".into(), instance: "77~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)".into(), name: "Snowy Cabin".into(), at: 1_794_990_000 };
    let mut h = where_signed_in(Vec::new());
    let (permit, wait) = std::sync::mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (reads, ended) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), Arc::new(std::sync::atomic::AtomicUsize::new(0)));
    let (counted, done, rows) = (reads.clone(), ended.clone(), vec![visit.clone()]);
    h.state.launcher_mut().places.previous.stand_in_reader(move || {
        counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = wait.lock().unwrap().recv_timeout(Duration::from_secs(5));
        done.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        rows.clone()
    });
    // The reader's thread starts when it gets the processor, and the read ends when it is let: each waited for as it happens,
    // never for a time a loaded machine may not give (green-main, batch 1214: read at once after the click, it was not begun yet).
    let reached = |n: &std::sync::atomic::AtomicUsize, what: &str| {
        let began = std::time::Instant::now();
        while n.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            assert!(began.elapsed() < Duration::from_secs(10), "{what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    click(&mut h, "Previous instances");
    reached(&reads, "read once the sheet opens");
    assert_eq!(reads.load(std::sync::atomic::Ordering::SeqCst), 1, "read once the sheet opens");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert!(!h.state.launcher_mut().places.previous.is_up());
    // The read ends while the sheet is closed.
    permit.send(()).unwrap();
    reached(&ended, "the read ended");
    click(&mut h, "Previous instances");
    let _ = permit.send(());
    frames_until(&mut h, "the rows after reopening", |h| orbiters_ui::widgets::control(&h.ctx, "Snowy Cabin").is_some());
}

/// verify-r21 Major 6: opening the previous instances from an empty cache sends nothing about them (no world's page,
/// no picture): their pictures are those kept on this computer or none. The first thing that goes is VRChat's "is it
/// still open?" for the one chosen.
#[cfg(not(target_os = "macos"))]
#[test]
fn opening_previous_instances_sends_no_world_id_until_one_is_asked_about() {
    use crate::pages::launcher::previous::Visit;
    orbiters_ui::widgets::watch_controls();
    let rows: Vec<Visit> = (0..8)
        .map(|n| Visit { world_id: format!("wrld_00000000-0000-4000-8000-0000000009{n:02}"), instance: format!("{n}~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)"), name: format!("Quiet World {n}"), at: 1_794_990_000 - n })
        .collect();
    let ids: Vec<String> = rows.iter().map(|r| r.world_id.clone()).collect();
    let mut h = where_signed_in(Vec::new());
    let handed = rows.clone();
    h.state.launcher_mut().places.previous.stand_in_reader(move || handed.clone());
    let sent = || crate::worlds::OUTBOUND.lock().unwrap().iter().filter(|id| ids.contains(id)).count();
    click(&mut h, "Previous instances");
    frames_until(&mut h, "the rows", |h| orbiters_ui::widgets::control(&h.ctx, "Quiet World 0").is_some());
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    assert_eq!(sent(), 0, "no world id sent by opening the list");
    assert!(h.recorder.asked.lock().unwrap().is_empty());
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Quiet World 0");
    frames_until(&mut h, "asked", |h| !h.recorder.asked.lock().unwrap().is_empty());
    assert!(h.recorder.asked.lock().unwrap()[0].starts_with("Instance"), "{:?}", h.recorder.asked.lock().unwrap());
    assert_eq!(sent(), 0, "still nothing to Orbiters about these worlds");
}

// --- verify2-r21 M3 and M4: Where's destination is one value with one owner. ---

/// A row of the history (made-up), `n` its number, of a kind the account can rejoin by its link.
#[cfg(not(target_os = "macos"))]
fn row_of(n: u32, name: &str) -> crate::pages::launcher::previous::Visit {
    crate::pages::launcher::previous::Visit {
        world_id: format!("wrld_00000000-0000-4000-8000-{:012}", 860 + n),
        instance: format!("{}~hidden(usr_00000000-0000-4000-8000-000000000004)~region(eu)", 4240 + n),
        name: name.into(),
        at: 1_794_990_000,
    }
}

/// What was sent to start VRChat, unwrapped of the account it is bound to.
#[cfg(not(target_os = "macos"))]
fn starts(h: &Harness) -> Vec<orbiters_core::launcher::Action> {
    use orbiters_core::launcher::Action;
    let bare = |a: Action| match a {
        Action::As { action, .. } => *action,
        a => a,
    };
    let start = |a: &Action| matches!(a, Action::Play { .. } | Action::PlayOn { .. } | Action::PlayAt { .. } | Action::AcceptInvite { .. } | Action::AcceptInviteOn { .. });
    h.recorder.launcher.lock().unwrap().iter().cloned().map(bare).filter(start).collect()
}

#[cfg(not(target_os = "macos"))]
fn instance_checks(h: &Harness) -> usize {
    h.recorder.asked.lock().unwrap().iter().filter(|a| a.starts_with("Instance")).count()
}

/// Frames and time, for what comes late to come.
#[cfg(not(target_os = "macos"))]
fn let_pass(h: &mut Harness, ms: u64) {
    let until = std::time::Instant::now() + Duration::from_millis(ms);
    while std::time::Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
        h.frame(Vec::new());
    }
}

/// Has VRChat's answer about `instance` be `open`, held back until what this gives is dropped ([`let_out`]).
#[cfg(not(target_os = "macos"))]
fn hold_open(h: &Harness, instance: &str, open: Option<bool>) -> std::sync::mpsc::Sender<()> {
    let (go, hold) = std::sync::mpsc::channel();
    h.recorder.alive_by.lock().unwrap().insert(instance.to_string(), (open, Some(Arc::new(Mutex::new(hold)))));
    go
}

/// Has VRChat's answer for the picture at `url` be `bytes`, held back as [`hold_open`]'s.
#[cfg(not(target_os = "macos"))]
fn hold_picture(h: &Harness, url: &str, bytes: Option<Vec<u8>>) -> std::sync::mpsc::Sender<()> {
    let (go, hold) = std::sync::mpsc::channel();
    h.recorder.images.lock().unwrap().insert(url.to_string(), (bytes, Some(Arc::new(Mutex::new(hold)))));
    go
}

/// Waits, no frame drawn, until `done`; then the moment a worker takes to hand on the answer it just got.
#[cfg(not(target_os = "macos"))]
fn undrawn_until(h: &Harness, what: &str, done: impl Fn(&Harness) -> bool) {
    let since = std::time::Instant::now();
    while !done(h) {
        assert!(since.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::sleep(Duration::from_millis(20));
}

/// Lets the answers `go` holds back come, once asked for: they wait for the next frame.
#[cfg(not(target_os = "macos"))]
fn let_out(h: &Harness, go: std::sync::mpsc::Sender<()>) {
    let held = |h: &Harness| h.recorder.held.load(std::sync::atomic::Ordering::SeqCst);
    undrawn_until(h, "asked for", |h| held(h) > 0);
    drop(go);
    undrawn_until(h, "answered", |h| held(h) == 0);
}

/// Presses `label` when it takes a press; whether it did.
#[cfg(not(target_os = "macos"))]
fn try_click(h: &mut Harness, label: &str) -> bool {
    match orbiters_ui::widgets::control(&h.ctx, label) {
        Some((_, true)) => {
            click(h, label);
            true
        }
        _ => false,
    }
}

/// `row_of(1)` chosen and open, its "open" older than a minute, the sheet put away.
#[cfg(not(target_os = "macos"))]
fn chosen_and_aged(rows: Vec<crate::pages::launcher::previous::Visit>) -> Harness {
    use crate::pages::launcher::previous::OPEN_FOR;
    orbiters_ui::widgets::watch_controls();
    let first = rows[0].name.clone();
    let mut h = where_signed_in(rows);
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Previous instances");
    click(&mut h, &first);
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    h.state.launcher_mut().places.desk.age_check(OPEN_FOR + Duration::from_secs(5));
    h
}

/// verify2-r21 M4, the verifier's own fixture: a pick made while Play's recheck is under way leaves Play usable.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_play_recovers_after_replacing_pick() {
    let visit = row_of(1, "Harbor Market");
    let mut h = chosen_and_aged(vec![visit.clone()]);
    let go = hold_open(&h, &visit.instance, Some(true));
    click(&mut h, "Play in VR");
    assert!(h.state.launcher_mut().places.desk.rechecking());
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    // Chosen, asked again by Play, and now for the new pick: all out before an answer comes.
    undrawn_until(&h, "the new pick asked about", |h| instance_checks(h) >= 3);
    let_out(&h, go);
    frames_until(&mut h, "replacement chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    assert!(h.state.launcher_mut().places.making().is_none(), "replacement resolved but Play is permanently busy");
    // And Play goes where the choice is, once.
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    click(&mut h, "Play in VR");
    frames_until(&mut h, "a start", |h| !starts(h).is_empty());
    let_pass(&mut h, 100);
    assert_eq!(starts(&h).len(), 1, "{:?}", starts(&h));
}

/// verify2-r21 M4: the earlier pick's worker, past its own check of the generation, stands still while the later
/// pick's answer arrives, then finishes: the later answer is neither lost nor replaced.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_a_stale_worker_never_erases_the_current_reply() {
    use crate::pages::launcher::previous::PAUSE;
    orbiters_ui::widgets::watch_controls();
    let (a, b) = (row_of(11, "Harbor Market"), row_of(12, "Snowy Cabin"));
    let mut h = where_signed_in(vec![a.clone(), b.clone()]);
    *h.recorder.alive.lock().unwrap() = Some(true);
    let (go, held) = std::sync::mpsc::channel::<()>();
    *PAUSE.lock().unwrap() = Some((a.instance.clone(), held));
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    undrawn_until(&h, "the earlier pick's worker stands still", |_| PAUSE.lock().unwrap().is_none());
    // No frame between B's answer and A's: both wait for the window.
    let (r, _) = orbiters_ui::widgets::control(&h.ctx, "Snowy Cabin").unwrap();
    h.press(r.center());
    undrawn_until(&h, "the later pick asked about", |h| instance_checks(h) == 2);
    let _ = go.send(());
    std::thread::sleep(Duration::from_millis(20));
    h.release(r.center());
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    let_pass(&mut h, 100);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(b.key().as_str()), "the later pick's answer");
}

/// verify2-r21 M3: a card chosen before, then a pick being checked when the sheet is put away: Play never launches
/// the earlier card.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_a_pending_pick_is_what_play_goes_to_not_the_card_before() {
    use orbiters_core::launcher::{Action, InviteKind};
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(31, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    let invite = h.state.launcher_mut().data.invites.iter().find(|i| i.kind == InviteKind::Invite).cloned().unwrap();
    let invite_world = invite.place.as_ref().unwrap().world_name.clone();
    click(&mut h, &invite_world);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(format!("invite:{}", invite.id).as_str()));
    let go = hold_open(&h, &visit.instance, Some(true));
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    try_click(&mut h, "Play in VR");
    let_out(&h, go);
    let_pass(&mut h, 100);
    let sent = starts(&h);
    assert!(sent.iter().all(|a| matches!(a, Action::PlayAt { destination, .. } if destination.instance_id == visit.instance)), "the earlier card: {sent:?}");
}

/// verify2-r21 M3: the profile chosen changes while Play's recheck is under way: nothing starts when the answer comes.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_a_profile_change_during_a_check_launches_nothing() {
    use orbiters_core::launcher::GameProfile;
    let visit = row_of(41, "Harbor Market");
    let mut h = chosen_and_aged(vec![visit.clone()]);
    let mut data = (*h.state.launcher_mut().data).clone();
    let plain = |profile| GameProfile { profile, account: None, running: None, starting: None, assistant: false };
    data.profiles = vec![plain(0), plain(1)];
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    h.state.launcher_mut().places.desk.age_check(Duration::from_secs(65));
    let go = hold_open(&h, &visit.instance, Some(true));
    click(&mut h, "Play in VR");
    h.state.launcher_mut().stand_in_profile(1);
    h.frame(Vec::new());
    let_out(&h, go);
    let_pass(&mut h, 150);
    assert!(starts(&h).is_empty(), "started on the profile left: {:?}", starts(&h));
    assert!(h.state.launcher_mut().places.making().is_none(), "busy ended");
}

/// verify2-r21 M3: an answer asked for one account is never an "open" for another: it is asked again as the new one.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_an_account_change_during_a_check_asks_again() {
    use orbiters_core::launcher::Source;
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(51, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    let go = hold_open(&h, &visit.instance, Some(true));
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    // The other account signs in before the answer comes, its friends list with it.
    let other = "usr_00000000-0000-4000-8000-0000000000ee";
    let mut data = (*h.state.launcher_mut().data).clone();
    let Source::SignedIn { name, .. } = data.source.clone() else { panic!() };
    data.source = Source::SignedIn { user_id: other.into(), name: name.clone() };
    h.state.launcher_mut().set_data(Arc::new(data));
    h.snap.vrchat_login.user = Some(vrchat_user(other, &name));
    h.frame(Vec::new());
    let_out(&h, go);
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    assert!(instance_checks(&h) >= 2, "the answer for the account before counted for this one");
}

/// verify2-r21 M3: VRChat starts running on the profile during Play's recheck (Where hides); when it stops, nothing is
/// launched for the press made long before.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_a_press_is_not_honoured_after_where_was_hidden() {
    use orbiters_core::launcher::{Game, GameProfile, LaunchMode};
    let visit = row_of(61, "Harbor Market");
    let mut h = chosen_and_aged(vec![visit.clone()]);
    let go = hold_open(&h, &visit.instance, Some(true));
    click(&mut h, "Play in VR");
    let before = h.state.launcher_mut().data.clone();
    let mut data = (*before).clone();
    data.game = Game::Running(LaunchMode::Vr);
    data.profiles = vec![GameProfile { profile: 0, account: None, running: Some(LaunchMode::Vr), starting: None, assistant: false }];
    h.state.launcher_mut().set_data(Arc::new(data));
    h.frame(Vec::new());
    let_out(&h, go);
    let_pass(&mut h, 100);
    h.state.launcher_mut().set_data(before);
    let_pass(&mut h, 150);
    assert!(starts(&h).is_empty(), "launched for an old press: {:?}", starts(&h));
    assert!(h.state.launcher_mut().places.making().is_none(), "busy ended");
}

/// verify2-r21 M3: Play pressed twice, and again while its recheck is under way, starts VRChat once.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_playing_twice_or_during_a_recheck_starts_once() {
    use orbiters_core::launcher::Action;
    let visit = row_of(71, "Harbor Market");
    let mut h = chosen_and_aged(vec![visit.clone()]);
    let go = hold_open(&h, &visit.instance, Some(true));
    let (r, _) = orbiters_ui::widgets::control(&h.ctx, "Play in VR").unwrap();
    for _ in 0..2 {
        h.press(r.center());
        h.release(r.center());
    }
    try_click(&mut h, "Play in Desktop");
    let_out(&h, go);
    frames_until(&mut h, "a start", |h| !starts(h).is_empty());
    let_pass(&mut h, 100);
    let sent = starts(&h);
    assert!(matches!(sent.as_slice(), [Action::PlayAt { destination, mode: orbiters_core::launcher::LaunchMode::Vr, .. }] if destination.instance_id == visit.instance), "{sent:?}");
    // A fresh "open", pressed twice in a row: once too.
    let (r, _) = orbiters_ui::widgets::control(&h.ctx, "Play in VR").unwrap();
    for _ in 0..60 {
        h.frame(Vec::new());
    }
    for _ in 0..2 {
        h.press(r.center());
        h.release(r.center());
    }
    let_pass(&mut h, 100);
    assert_eq!(starts(&h).len(), 2, "one more: {:?}", starts(&h));
}

/// verify2-r21 M3: an instance VRChat says is closed stays what is chosen, Play starts nothing (greyed, and says why),
/// and the line offers a new instance of its world; one VRChat did not say anything of is asked about again by Play.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_a_closed_choice_holds_play_and_an_unknown_one_is_asked_again() {
    use orbiters_core::launcher::Action;
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(81, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    *h.recorder.alive.lock().unwrap() = Some(false);
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "answered", |h| h.state.launcher_mut().places.notice().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert_eq!(h.state.launcher_mut().places.selected_key(), Some(visit.key().as_str()), "still what is chosen");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None, "and not gone to");
    assert!(!try_click(&mut h, "Play in VR"), "greyed");
    let_pass(&mut h, 50);
    assert!(starts(&h).is_empty(), "{:?}", starts(&h));
    // The line under Where: a new instance of its world, made at Play.
    click(&mut h, "New instance of this world");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(visit.key().as_str()));
    click(&mut h, "Play in VR");
    frames_until(&mut h, "made and gone to", |h| !starts(h).is_empty());
    assert!(matches!(starts(&h).as_slice(), [Action::PlayAt { destination, .. }] if destination.instance_id == MADE), "{:?}", starts(&h));
    // Home world chosen, then the card it left: asked about again, VRChat does not say.
    click(&mut h, "Home world");
    *h.recorder.alive.lock().unwrap() = None;
    let before = instance_checks(&h);
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "not said", |h| h.state.launcher_mut().places.notice().is_some_and(|n| n.contains("did not say")));
    assert_eq!(instance_checks(&h), before + 1);
    // Play asks again; open by now: there.
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Play in Desktop");
    frames_until(&mut h, "gone to", |h| starts(h).len() == 2);
    assert_eq!(instance_checks(&h), before + 2);
    assert!(matches!(starts(&h).last(), Some(Action::PlayAt { destination, .. }) if destination.instance_id == visit.instance), "{:?}", starts(&h));
}

/// verify2-r21 M3: the last instance's card goes by the same rule: its "open" counts for a minute, then Play asks.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify2_the_last_instances_card_is_asked_again_once_its_open_is_old() {
    use crate::pages::launcher::destinations::{HistoryView, LastVisit};
    use crate::pages::launcher::previous::OPEN_FOR;
    use orbiters_core::launcher::Action;
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(91, "Harbor Market");
    let mut h = where_signed_in(Vec::new());
    let last = LastVisit { world_id: visit.world_id.clone(), instance: visit.instance.clone(), name: visit.name.clone(), at: visit.at, picture: None };
    h.state.launcher_mut().places.stand_in(Some(HistoryView { frequent: Vec::new(), last: Some(last) }), Vec::new(), Some(true), true);
    h.settle();
    click(&mut h, "Harbor Market");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(format!("recent:{}", visit.world_id).as_str()));
    click(&mut h, "Play in VR");
    assert_eq!((starts(&h).len(), instance_checks(&h)), (1, 0), "said open a moment ago: {:?}", starts(&h));
    h.state.launcher_mut().places.desk.age_check(OPEN_FOR + Duration::from_secs(5));
    *h.recorder.alive.lock().unwrap() = Some(false);
    click(&mut h, "Play in VR");
    frames_until(&mut h, "asked", |h| instance_checks(h) == 1);
    let_pass(&mut h, 100);
    assert_eq!(starts(&h).len(), 1, "closed meanwhile: nothing starts");
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None);
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Home world");
    click(&mut h, "Harbor Market");
    click(&mut h, "Play in Desktop");
    frames_until(&mut h, "gone to", |h| starts(h).len() == 2);
    assert!(matches!(starts(&h).last(), Some(Action::PlayAt { destination, .. }) if destination.instance_id == visit.instance));
}

/// REQUEST23: the sample's friends with "Nova Sample" in a friends+ instance (joinable without asking) and "Pixel Fox"
/// in someone else's invite instance (not), Where signed in (or `connecting`).
fn friends_in_instances(connecting: bool) -> (Harness, orbiters_core::launcher::Place, String) {
    use orbiters_core::launcher::{InstanceAccess, Place, Presence, Source, Whereabouts};
    let mut h = Harness::new();
    let mut data = orbiters_core::launcher::sample();
    let Source::SignedIn { user_id: me, name } = data.source.clone() else { panic!("the sample is signed in") };
    let joinable = Place {
        world_id: "wrld_00000000-0000-4000-8000-000000000a01".into(),
        world_name: "Lantern Garden".into(),
        world_picture: String::new(),
        instance_id: "77123~hidden(usr_00000000-0000-4000-8000-0000000000aa)~region(eu)".into(),
        access: InstanceAccess::FriendsPlus,
        region: "eu".into(),
    };
    let invite = Place { instance_id: "88~private(usr_00000000-0000-4000-8000-0000000000bb)~region(eu)".into(), access: InstanceAccess::Invite, ..joinable.clone() };
    for f in data.friends.iter_mut() {
        if f.name == "Nova Sample" {
            (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::World(joinable.clone()));
        }
        if f.name == "Pixel Fox" {
            (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::World(invite.clone()));
        }
    }
    {
        let l = h.state.launcher_mut();
        l.set_data(Arc::new(data));
        l.stand_in(1_795_000_000, "");
        l.places.stand_in(Some(crate::pages::launcher::destinations::HistoryView::default()), Vec::new(), None, true);
    }
    if connecting {
        h.snap.vrchat_login.restoring = true;
        h.snap.vrchat_login.known = Some(vrchat_user(&me, &name));
    } else {
        h.snap.vrchat_login.allowed = true;
        h.snap.vrchat_login.user = Some(vrchat_user(&me, &name));
    }
    h.settle();
    (h, joinable, me)
}

fn friend_id(h: &mut Harness, name: &str) -> String {
    h.state.launcher_mut().data_for_tests().friends.iter().find(|f| f.name == name).unwrap().id.clone()
}

fn open_profile_of(h: &mut Harness, name: &str) {
    let id = friend_id(h, name);
    let ctx = h.ctx.clone();
    h.state.launcher_mut().open_profile(&ctx, &id, Rect::from_min_size(pos2(800.0, 300.0), vec2(200.0, 50.0)));
    h.settle();
}

/// REQUEST23: a friend in an instance that takes the account without asking shows Select where Request was; Select
/// asks nothing of the account (no invite request, no start): the instance becomes Where's choice (once VRChat says
/// it is open, the existing check), Play starts VRChat in it exactly as the friend's location names it, and when the
/// friend leaves it the choice goes back to Home and the row says so. Someone else's invite instance keeps Request.
#[cfg(not(target_os = "macos"))]
#[test]
fn select_on_a_friend_chooses_their_instance_in_where() {
    use orbiters_core::launcher::{Action, Presence, Whereabouts};
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, _) = friends_in_instances(false);
    open_profile_of(&mut h, "Pixel Fox");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Request invite").is_some(), "an invite instance: Request stays");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Select").is_none());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    open_profile_of(&mut h, "Nova Sample");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Request invite").is_none(), "Select in its place");
    let before = h.recorder.launcher.lock().unwrap().len();
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Select");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    let key_of = format!("previous:{}:{}", place.world_id, place.instance_id);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(key_of.as_str()));
    let sent: Vec<_> = h.recorder.launcher.lock().unwrap()[before..].to_vec();
    let close_only = |a: &Action| matches!(a, Action::CloseProfile) || matches!(a, Action::As { action, .. } if matches!(**action, Action::CloseProfile));
    assert!(sent.iter().all(close_only), "Select asks nothing of the account: {sent:?}");
    assert_eq!(h.recorder.asked.lock().unwrap().as_slice(), [format!("InstanceSeen {{ world: {:?}, instance: {:?}, max_age_ms: 30000 }}", place.world_id, place.instance_id)], "only the existing open check");
    assert!(h.state.launcher_mut().modal_open().is_none(), "back to Home, Where in view");
    click(&mut h, "Play in VR");
    let last = match h.recorder.launcher.lock().unwrap().last().cloned() {
        Some(Action::As { action, .. }) => *action,
        Some(other) => other,
        None => unreachable!(),
    };
    let Action::PlayAt { destination, .. } = last else { panic!("{last:?}") };
    assert_eq!((destination.world_id.as_str(), destination.instance_id.as_str()), (place.world_id.as_str(), place.instance_id.as_str()));
    // The friend leaves for another instance: the choice goes back to Home, said quietly.
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    for f in data.friends.iter_mut().filter(|f| f.name == "Nova Sample") {
        (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::Private);
    }
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    assert_eq!(h.state.launcher_mut().places.chosen_key(), None);
    assert!(h.state.launcher_mut().places.notice().is_some_and(|n| n.contains("Nova Sample")), "{:?}", h.state.launcher_mut().places.notice());
}

/// REQUEST23: the same on a friend's row of the list, under the pointer: Select where Request was (its pill as wide
/// as Request's), and a press chooses the instance without opening the profile or sending anything.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_friends_row_selects_their_instance() {
    use orbiters_core::launcher::Action;
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, _) = friends_in_instances(false);
    // The row's pill appears under the pointer: down the side panel until a row shows `label`.
    let over = |h: &mut Harness, label: &str| {
        for y in (60..760).step_by(12) {
            for _ in 0..12 {
                h.frame(vec![Event::PointerMoved(pos2(800.0, y as f32))]);
            }
            if let Some((r, _)) = orbiters_ui::widgets::control(&h.ctx, label).filter(|(r, _)| r.left() > 721.0) {
                return r;
            }
        }
        panic!("no row shows {label}");
    };
    let request = over(&mut h, "Request");
    let select = over(&mut h, "Select");
    assert_eq!(select.width(), request.width(), "no jump between the two");
    let before = h.recorder.launcher.lock().unwrap().len();
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Select");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    let key_of = format!("previous:{}:{}", place.world_id, place.instance_id);
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(key_of.as_str()));
    assert!(h.recorder.launcher.lock().unwrap()[before..].iter().all(|a| !matches!(a, Action::As { .. })), "nothing asked of the account");
    assert!(h.state.launcher_mut().modal_open().is_none(), "the row's profile did not open");
}

/// REQUEST23: VRChat saying the friend's instance is closed, or not answering, chooses nothing and the line under
/// Where says which (no sheet's row does); on another account's profile, Request stays.
#[cfg(not(target_os = "macos"))]
#[test]
fn select_on_a_closed_instance_chooses_nothing_and_says_so() {
    use orbiters_core::launcher::Action;
    orbiters_ui::widgets::watch_controls();
    for (open, said) in [(Some(false), "closed"), (None, "did not say")] {
        let (mut h, place, _) = friends_in_instances(false);
        // The answer held back: until it comes the line says it is being asked.
        let go = hold_open(&h, &place.instance_id, open);
        open_profile_of(&mut h, "Nova Sample");
        click(&mut h, "Select");
        assert!(h.state.launcher_mut().places.checking_line().is_some_and(|l| l.contains("Nova Sample")), "being asked: said");
        drop(go);
        frames_until(&mut h, "answered", |h| h.state.launcher_mut().places.notice().is_some());
        let line = h.state.launcher_mut().places.notice().unwrap();
        assert!(line.contains("Nova Sample") && line.contains(said), "{line}");
        assert_eq!(h.state.launcher_mut().places.chosen_key(), None);
        assert!(h.state.launcher_mut().places.checking_line().is_none());
        assert!(h.recorder.launcher.lock().unwrap().iter().all(|a| !matches!(a, Action::PlayAt { .. })));
    }
    // Another account's profile chosen under Play: this account cannot start VRChat there, Request as before.
    let (mut h, _, _) = friends_in_instances(false);
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    data.profiles = vec![orbiters_core::launcher::GameProfile { profile: 0, account: Some("Someone Else".into()), running: None, starting: None, assistant: false }];
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    open_profile_of(&mut h, "Nova Sample");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Select").is_none(), "no Select on another account's profile");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Request invite").is_some());
}

/// verify3-r21 M3 (the verifier's own fixture): the friend left before the window takes the answer Play waits for, in
/// the same frame: nothing starts.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify3_friend_departure_before_consuming_open_cancels_play() {
    use orbiters_core::launcher::{Presence, Whereabouts};
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, _) = friends_in_instances(false);
    open_profile_of(&mut h, "Nova Sample");
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Select");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.state.launcher_mut().places.desk.age_check(Duration::from_secs(65));
    let go = hold_open(&h, &place.instance_id, Some(true));
    click(&mut h, "Play in VR");
    assert!(h.state.launcher_mut().places.desk.rechecking(), "fixture armed");
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    for f in data.friends.iter_mut().filter(|f| f.name == "Nova Sample") {
        (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::Private);
    }
    h.state.launcher_mut().set_data(Arc::new(data));
    let_out(&h, go);
    h.frame(Vec::new());
    assert!(starts(&h).is_empty(), "a launch was sent in the departure frame: {:?}", starts(&h));
}

/// verify3-r21 M2: an "open" the service kept counts from when VRChat gave it: nearly a minute old at its arrival, it is
/// asked about again a few seconds later; the last instance's card too, for the profile chosen now only.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify3_an_open_the_service_kept_counts_from_when_vrchat_gave_it() {
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(1201, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    *h.recorder.alive.lock().unwrap() = Some(true);
    *h.recorder.age_ms.lock().unwrap() = 59_000;
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert_eq!(instance_checks(&h), 1);
    h.state.launcher_mut().places.desk.age_check(Duration::from_secs(2));
    // Answered from what was kept once more, past the minute by now: nothing starts from it.
    *h.recorder.age_ms.lock().unwrap() = 61_000;
    click(&mut h, "Play in VR");
    frames_until(&mut h, "asked again", |h| instance_checks(h) == 2);
    let_pass(&mut h, 200);
    assert!(starts(&h).is_empty(), "an answer older than a minute starts nothing: {:?}", starts(&h));
    // VRChat's own answer, now: there.
    *h.recorder.age_ms.lock().unwrap() = 0;
    click(&mut h, "Play in VR");
    frames_until(&mut h, "started", |h| starts(h).len() == 1);
}

/// verify3-r21 M1: a destination verified for an account goes to the service bound to that account, also while the
/// friends list is not read yet: the service can tell a switch on the way.
#[cfg(not(target_os = "macos"))]
#[test]
fn verify3_a_verified_destination_keeps_its_account_to_the_service() {
    use orbiters_core::launcher::{Action, Source};
    orbiters_ui::widgets::watch_controls();
    let visit = row_of(1101, "Harbor Market");
    let mut h = where_signed_in(vec![visit.clone()]);
    let Source::SignedIn { user_id: me, .. } = h.state.launcher_mut().data.source.clone() else { panic!() };
    // Signed in, its list still to come.
    let mut data = (*h.state.launcher_mut().data).clone();
    data.source = Source::Nothing;
    data.friends.clear();
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Previous instances");
    click(&mut h, "Harbor Market");
    frames_until(&mut h, "chosen", |h| h.state.launcher_mut().places.chosen_key().is_some());
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    click(&mut h, "Play in VR");
    let sent = h.recorder.launcher.lock().unwrap().clone();
    assert!(matches!(sent.last(), Some(Action::As { account, action }) if *account == me && matches!(&**action, Action::PlayAt { destination, .. } if destination.instance_id == visit.instance)), "{sent:?}");
}

/// The owner, 2026-12-30: an invite's card lost its picture as it was chosen (VRChat gave no address with it: it is its world's page's).
#[test]
fn an_invites_card_keeps_its_picture_when_chosen() {
    use orbiters_core::launcher::InviteKind;
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data).clone();
    data.friends.clear();
    let invite = data.invites.iter_mut().find(|i| i.kind == InviteKind::Invite).unwrap();
    let place = invite.place.as_mut().unwrap();
    place.world_picture.clear();
    let (key, name) = (format!("invite:{}", invite.id), place.world_name.clone());
    let picture = h.ctx.load_texture("world", egui::ColorImage::filled([16, 9], egui::Color32::GREEN), Default::default());
    h.state.launcher_mut().places.of_worlds = Some(picture);
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some("ready"));
    click(&mut h, &name);
    h.settle();
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(key.as_str()));
    assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some("ready"));
}

// --- REQUEST23, the owner: "the world thumbnail doesn't load": the place chosen has its world's picture. ---

/// A made-up picture address of VRChat's (each test its own: what was read is kept on disk by address).
#[cfg(not(target_os = "macos"))]
fn thumb_url(n: u32) -> String {
    format!("https://api.vrchat.cloud/api/1/image/file_00000000-0000-4000-8000-{n:012}/1/256")
}

/// A made-up picture.
#[cfg(not(target_os = "macos"))]
fn png() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(16, 9, image::Rgba([40, 120, 200, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[cfg(not(target_os = "macos"))]
fn pictures_asked(h: &Harness) -> Vec<String> {
    h.recorder.asked.lock().unwrap().iter().filter(|a| a.starts_with("Image")).cloned().collect()
}

/// The friend `name` is in `world`, whose picture the friends list gives as `url`.
#[cfg(not(target_os = "macos"))]
fn puts_in(h: &mut Harness, name: &str, place: &orbiters_core::launcher::Place, world: u32, url: &str) -> orbiters_core::launcher::Place {
    use orbiters_core::launcher::{Presence, Whereabouts};
    let place = orbiters_core::launcher::Place { world_id: format!("wrld_00000000-0000-4000-8000-{world:012}"), world_picture: url.into(), ..place.clone() };
    let mut data = (*h.state.launcher_mut().data).clone();
    for f in data.friends.iter_mut().filter(|f| f.name == name) {
        (f.presence, f.whereabouts) = (Presence::InGame, Whereabouts::World(place.clone()));
    }
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    place
}

/// The friend's row under the pointer, its Select pressed (their profile, which reads their picture, not opened).
#[cfg(not(target_os = "macos"))]
fn select_on_row(h: &mut Harness, name: &str) {
    for y in (60..760).step_by(12) {
        for _ in 0..12 {
            h.frame(vec![Event::PointerMoved(pos2(800.0, y as f32))]);
        }
        if orbiters_ui::widgets::control(&h.ctx, "Select").is_some_and(|(r, _)| r.left() > 721.0) {
            return click(h, "Select");
        }
    }
    panic!("no row shows Select ({name}'s is the first that can)");
}

/// Selecting a friend's instance asks VRChat whether it is open and for that one world's picture, once, at the address
/// the friends list already has; nothing before the press.
#[cfg(not(target_os = "macos"))]
#[test]
fn selecting_a_friends_instance_asks_for_its_worlds_picture_once() {
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, _) = friends_in_instances(false);
    let url = thumb_url(1);
    let place = puts_in(&mut h, "Nova Sample", &place, 2001, &url);
    h.recorder.images.lock().unwrap().insert(url.clone(), (Some(png()), None));
    *h.recorder.alive.lock().unwrap() = Some(true);
    for _ in 0..30 {
        h.frame(Vec::new());
    }
    assert!(pictures_asked(&h).is_empty(), "nothing before the press");
    select_on_row(&mut h, "Nova Sample");
    frames_until(&mut h, "chosen, its picture asked for", |h| h.state.launcher_mut().places.chosen_key().is_some() && !pictures_asked(h).is_empty());
    let_pass(&mut h, 150);
    assert_eq!(pictures_asked(&h), [format!("Image {{ url: {url:?} }}")]);
    assert_eq!(h.recorder.asked.lock().unwrap().len(), 2, "that and whether it is open, nothing else: {:?}", h.recorder.asked.lock().unwrap());
    assert_eq!(h.state.launcher_mut().places.chosen_key(), Some(format!("previous:{}:{}", place.world_id, place.instance_id).as_str()));
}

/// While its picture is read the chosen card has the loading placeholder, then the picture; one that cannot be had is
/// the usual card, and is not asked for again and again.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_chosen_cards_picture_loads_shows_or_falls_back() {
    orbiters_ui::widgets::watch_controls();
    for (n, bytes) in [(11, Some(png())), (12, None)] {
        let (mut h, place, _) = friends_in_instances(false);
        let url = thumb_url(n);
        let place = puts_in(&mut h, "Nova Sample", &place, 2000 + n, &url);
        let ends = if bytes.is_some() { "ready" } else { "none" };
        let go = hold_picture(&h, &url, bytes);
        *h.recorder.alive.lock().unwrap() = Some(true);
        select_on_row(&mut h, "Nova Sample");
        let key = format!("previous:{}:{}", place.world_id, place.instance_id);
        assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some("loading"));
        drop(go);
        frames_until(&mut h, ends, |h| h.state.launcher_mut().places.picture_of(&key) == Some(ends));
        let_pass(&mut h, 100);
        assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some(ends));
        assert_eq!(pictures_asked(&h).len(), 1, "{:?}", pictures_asked(&h));
        // Home chosen, its card still offered: what is here stays, nothing more is asked.
        click(&mut h, "Home world");
        let_pass(&mut h, 100);
        assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some(ends));
        assert_eq!(pictures_asked(&h).len(), 1, "a card not chosen asks for nothing");
    }
}

/// A choice replaced before its picture came: the picture is not the next choice's, and the next one asks for its own.
#[cfg(not(target_os = "macos"))]
#[test]
fn a_late_picture_is_not_the_next_choices() {
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, _) = friends_in_instances(false);
    let (a, b) = (thumb_url(21), thumb_url(22));
    puts_in(&mut h, "Nova Sample", &place, 2021, &a);
    let go = hold_picture(&h, &a, Some(png()));
    // The second one's fails: whatever it shows is not the first one's.
    h.recorder.images.lock().unwrap().insert(b.clone(), (None, None));
    *h.recorder.alive.lock().unwrap() = Some(true);
    select_on_row(&mut h, "Nova Sample");
    frames_until(&mut h, "the first one's asked for", |h| pictures_asked(h).len() == 1);
    let place = puts_in(&mut h, "Nova Sample", &place, 2022, &b);
    select_on_row(&mut h, "Nova Sample");
    let key = format!("previous:{}:{}", place.world_id, place.instance_id);
    frames_until(&mut h, "the next choice", |h| h.state.launcher_mut().places.chosen_key() == Some(key.as_str()));
    frames_until(&mut h, "both asked for", |h| pictures_asked(h).len() == 2);
    let_out(&h, go);
    frames_until(&mut h, "none", |h| h.state.launcher_mut().places.picture_of(&key) == Some("none"));
    let_pass(&mut h, 100);
    assert_eq!(h.state.launcher_mut().places.picture_of(&key), Some("none"));
    assert_eq!(pictures_asked(&h), [format!("Image {{ url: {a:?} }}"), format!("Image {{ url: {b:?} }}")], "each once");
}

/// The other cards: a previous instance picked has its world's picture, at the address a friend there brought (none
/// asked while the list is browsed); so have a place visited often and an invite once chosen, each asked once.
#[cfg(not(target_os = "macos"))]
#[test]
fn every_kind_of_card_has_its_picture_once_chosen() {
    use crate::pages::launcher::destinations::{Frequent, HistoryView};
    use orbiters_core::launcher::InviteKind;
    orbiters_ui::widgets::watch_controls();
    // A previous instance: browsing asks for nothing, the pick for the open check and one picture.
    let rows: Vec<_> = (0..6).map(|n| row_of(1000 + n, &format!("Quiet World {n}"))).collect();
    let mut h = where_signed_in(rows.clone());
    let friend_place = orbiters_core::launcher::Place { world_id: rows[0].world_id.clone(), world_name: "Quiet World 0".into(), world_picture: String::new(), instance_id: "9~region(eu)".into(), access: orbiters_core::launcher::InstanceAccess::Public, region: "eu".into() };
    let url = thumb_url(31);
    {
        let mut data = (*h.state.launcher_mut().data).clone();
        let f = data.friends.iter_mut().find(|f| f.name == "Nova Sample").unwrap();
        f.whereabouts = orbiters_core::launcher::Whereabouts::World(orbiters_core::launcher::Place { world_picture: url.clone(), ..friend_place });
        h.state.launcher_mut().set_data(Arc::new(data));
    }
    h.recorder.images.lock().unwrap().insert(url.clone(), (Some(png()), None));
    *h.recorder.alive.lock().unwrap() = Some(true);
    click(&mut h, "Previous instances");
    let_pass(&mut h, 150);
    assert!(h.recorder.asked.lock().unwrap().is_empty(), "browsing sends nothing: {:?}", h.recorder.asked.lock().unwrap());
    click(&mut h, "Quiet World 0");
    frames_until(&mut h, "its picture", |h| h.state.launcher_mut().places.picture_of(&rows[0].key()) == Some("ready"));
    // (Its open check goes on a worker of its own: a busy computer has the picture first.)
    frames_until(&mut h, "its open check", |h| instance_checks(h) == 1);
    let_pass(&mut h, 200);
    assert_eq!((instance_checks(&h), pictures_asked(&h)), (1, vec![format!("Image {{ url: {url:?} }}")]));
    assert_eq!(h.recorder.asked.lock().unwrap().len(), 2, "{:?}", h.recorder.asked.lock().unwrap());
    // A place visited often, and an invite: their world's, once chosen.
    let mut h = where_signed_in(Vec::new());
    let mut data = (*h.state.launcher_mut().data).clone();
    let invite = data.invites.iter().find(|i| i.kind == InviteKind::Invite).cloned().unwrap();
    let invited = invite.place.clone().unwrap();
    let (often, often_url, invite_url) = ("wrld_00000000-0000-4000-8000-000000002032", thumb_url(32), thumb_url(33));
    let mut there = data.friends.iter_mut();
    for (world, url) in [(often.to_string(), &often_url), (invited.world_id.clone(), &invite_url)] {
        there.next().unwrap().whereabouts = orbiters_core::launcher::Whereabouts::World(orbiters_core::launcher::Place { world_id: world, world_picture: url.clone(), instance_id: "9~private(usr_x)~region(eu)".into(), ..invited.clone() });
    }
    h.state.launcher_mut().set_data(Arc::new(data));
    let view = HistoryView { frequent: vec![Frequent { world_id: often.into(), name: "Lantern Garden".into(), visits: 5, score: 3.0, last: 0, picture: None }], last: None };
    h.state.launcher_mut().places.stand_in(Some(view), Vec::new(), None, true);
    h.settle();
    assert!(pictures_asked(&h).is_empty(), "nothing before a choice: {:?}", pictures_asked(&h));
    for (n, (name, key, url)) in [("Lantern Garden".to_string(), format!("often:{often}"), often_url), (invited.world_name.clone(), format!("invite:{}", invite.id), invite_url)].into_iter().enumerate() {
        h.recorder.images.lock().unwrap().insert(url.clone(), (Some(png()), None));
        click(&mut h, &name);
        frames_until(&mut h, &name, |h| h.state.launcher_mut().places.picture_of(&key) == Some("ready"));
        let_pass(&mut h, 100);
        assert_eq!(pictures_asked(&h).len(), n + 1, "{:?}", pictures_asked(&h));
    }
}

/// REQUEST23: while VRChat's session is restored, Select holds the friend's instance (nothing chosen, nothing asked)
/// until VRChat says who is signed in; with VRChat running on the profile chosen (Where hidden), the profile keeps
/// Request invite as before.
#[cfg(not(target_os = "macos"))]
#[test]
fn select_waits_while_vrchat_connects_and_is_not_offered_while_it_runs() {
    use orbiters_core::launcher::{Game, GameProfile, LaunchMode, Source};
    orbiters_ui::widgets::watch_controls();
    let (mut h, place, me) = friends_in_instances(true);
    open_profile_of(&mut h, "Nova Sample");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Select").is_some(), "Select offered while connecting (held)");
    {
        click(&mut h, "Select");
        assert_eq!(h.state.launcher_mut().places.chosen_key(), None, "held while connecting");
        assert!(h.state.launcher_mut().places.checking_line().is_some_and(|l| l.contains("Nova Sample")), "said under Where");
        assert!(h.recorder.asked.lock().unwrap().is_empty());
        *h.recorder.alive.lock().unwrap() = Some(true);
        let name = h.snap.vrchat_login.known.clone().unwrap().display_name;
        h.snap.vrchat_login.restoring = false;
        h.snap.vrchat_login.known = None;
        h.snap.vrchat_login.allowed = true;
        h.snap.vrchat_login.user = Some(vrchat_user(&me, &name));
        frames_until(&mut h, "chosen once verified", |h| h.state.launcher_mut().places.chosen_key().is_some());
        assert!(h.recorder.asked.lock().unwrap()[0].contains(&place.instance_id));
    }
    // VRChat running on the profile chosen: Where is hidden, Request invite as before.
    let (mut h, _, _) = friends_in_instances(false);
    let mut data = (*h.state.launcher_mut().data_for_tests()).clone();
    let Source::SignedIn { name, .. } = data.source.clone() else { unreachable!() };
    data.game = Game::Running(LaunchMode::Vr);
    data.profiles = vec![GameProfile { profile: 0, account: Some(name), running: Some(LaunchMode::Vr), starting: None, assistant: false }];
    h.state.launcher_mut().set_data(Arc::new(data));
    h.settle();
    open_profile_of(&mut h, "Nova Sample");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Select").is_none(), "no Select while VRChat runs on the profile");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Request invite").is_some());
}

/// Batch 1201 D round 4 (owner, 2026-12-03). His own row at the top of the column: its status line opens the menu of
/// VRChat's statuses, and a choice goes as the account's own change (recorded here: nothing reaches VRChat); the rest of
/// the row opens his own profile in the modal everyone's opens in, with Edit status instead of boop and invite. With that
/// modal up, the wheel never scrolls Home behind it, over the modal or beside it ("it scrolls the elements behind instead").
#[cfg(not(target_os = "macos"))]
#[test]
fn the_own_row_sets_the_status_and_opens_the_own_profile_over_which_home_never_scrolls() {
    use orbiters_core::launcher::{Action, ProfileEdit, Status};
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let me = h.state.launcher_mut().data.me.clone().expect("the sample has its own account").id;
    let wheel = |at: Pos2| vec![Event::PointerMoved(at), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -240.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }];
    let play = |h: &Harness| orbiters_ui::widgets::control(&h.ctx, "Play in VR").map(|(r, _)| r.top());
    // Home scrolls under the wheel by itself (what the check below needs).
    let home_at = play(&h).expect("Play in VR is drawn");
    h.frame(wheel(pos2(300.0, 500.0)));
    h.settle();
    let scrolled = play(&h);
    assert_ne!(scrolled, Some(home_at), "Home scrolls under the wheel");

    // The status: its menu, a choice sent as the account's own.
    click(&mut h, "Change your status");
    assert!(h.state.launcher_mut().mine.status_open(), "the status line opens the status menu");
    click(&mut h, crate::pages::launcher::status_name(Status::Busy));
    let sent = h.recorder.launcher.lock().unwrap().clone();
    assert!(
        sent.iter().any(|a| matches!(a, Action::As { account, action } if *account == me && **action == Action::EditProfile(ProfileEdit::Status(Status::Busy)))),
        "{sent:?}"
    );
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert!(!h.state.launcher_mut().mine.status_open(), "Escape puts the menu away");

    // The rest of the row: his own profile, in the same modal.
    let (pill, _) = orbiters_ui::widgets::control(&h.ctx, "Change your status").expect("the status line");
    let on_name = pos2(pill.left() + 20.0, pill.top() - 10.0);
    h.press(on_name);
    h.release(on_name);
    h.settle();
    assert_eq!(h.state.launcher_mut().modal_open(), Some(me.as_str()), "the own profile opens");
    assert!(h.recorder.launcher.lock().unwrap().iter().any(|a| matches!(a, Action::As { action, .. } if **action == Action::OpenProfile { id: me.clone() })));
    assert!(orbiters_ui::widgets::control(&h.ctx, "Edit status").is_some(), "Edit status in one's own profile");
    assert!(orbiters_ui::widgets::control(&h.ctx, "Request invite").is_none(), "nothing to ask oneself");

    // The wheel over the modal, then beside it: Home stays where it was.
    let before = play(&h);
    for at in [pos2(524.0, 520.0), pos2(60.0, 600.0)] {
        h.frame(wheel(at));
        h.settle();
        assert_eq!(play(&h), before, "the wheel at {at:?} with the profile up: Home behind it does not move");
    }
}

/// Batch 1201 D round 5 (owner, 2026-12-04: "make it so I can also change my bio from my own profile page modal"). In his
/// own profile, the bio is written in place; Save sends it as the account's own change (recorded here: nothing reaches
/// VRChat). Escape while writing puts the writing away and leaves the window open.
#[cfg(not(target_os = "macos"))]
#[test]
fn the_own_profile_writes_the_bio_and_sends_it_as_the_accounts_own() {
    use orbiters_core::launcher::{Action, ProfileEdit};
    orbiters_ui::widgets::watch_controls();
    let mut h = where_signed_in(Vec::new());
    let me = h.state.launcher_mut().data.me.clone().expect("the sample has its own account").id;
    let ctx = h.ctx.clone();
    h.state.launcher_mut().open_profile(&ctx, &me, Rect::from_min_size(pos2(800.0, 40.0), vec2(200.0, 50.0)));
    h.settle();
    click(&mut h, "Change your bio");
    assert!(h.state.launcher_mut().mine.writing_bio(), "pressed, the bio is written in place");
    h.frame(vec![Event::Text(" Say hi.".into())]);
    click(&mut h, "Save");
    assert!(!h.state.launcher_mut().mine.writing_bio());
    let sent = h.recorder.launcher.lock().unwrap().clone();
    assert!(
        sent.iter().any(|a| matches!(a, Action::As { account, action } if *account == me && matches!(&**action, Action::EditProfile(ProfileEdit::Bio(t)) if t.ends_with("Say hi.")))),
        "{sent:?}"
    );
    // Escape while writing: the writing goes, the window stays.
    click(&mut h, "Change your bio");
    h.frame(vec![key(Key::Escape)]);
    h.settle();
    assert!(!h.state.launcher_mut().mine.writing_bio());
    assert_eq!(h.state.launcher_mut().modal_open(), Some(me.as_str()), "the window is still open");
}

/// Customize stands at the end of the topmost heading alone: with the avatars worn over Where, it lay over Where's Previous instances and took
/// its press.
#[cfg(not(target_os = "macos"))]
#[test]
fn customize_never_lies_over_where_s_own_button() {
    widgets::watch_controls();
    let h = where_signed_in(Vec::new());
    let [look, previous] = ["Customize", "Previous instances"].map(|n| widgets::control(&h.ctx, n).unwrap_or_else(|| panic!("{n} on Home")).0);
    assert!(!look.intersects(previous), "{look:?} {previous:?}");
}

/// That N4N0 listens shows on a Home somebody arranged as on the one that came: once, on the way to its tools wherever that stands and
/// whatever is hidden (that one cannot be); and nothing on the page moves as it begins.
#[test]
fn an_arranged_home_says_that_n4n0_listens_whatever_is_on_it() {
    use orbiters_core::board::Kept;
    widgets::watch_controls();
    let said = |h: &mut Harness| h.texts_in(3000.0).matches("Listening\u{2026}").count();
    let ids: Vec<&str> = arranged::pieces().iter().map(|p| p.id).collect();
    for first in ["wearing", "where", "play", "groups", "tools", "suggest", "automation"] {
        for hidden in [&[][..], &["tools", "avatars", "call", "suggest", "automation", "space", "groups", "wearing"][..]] {
            let mut h = where_signed_in(Vec::new());
            let order = std::iter::once(first).chain(ids.iter().copied().filter(|id| *id != first));
            h.snap.settings.home.panels = order.map(|id| Kept { id: id.into(), size: String::new(), hidden: hidden.contains(&id) }).collect();
            h.settle();
            let arrange = |h: &Harness| widgets::control(&h.ctx, crate::arrange_map::ARRANGE).expect("the way in").0;
            let before = arrange(&h);
            assert_eq!(said(&mut h), 0, "{first}: nothing listens");
            h.snap.n4n0.listening = true;
            h.settle();
            assert_eq!(arrange(&h), before, "{first} {hidden:?}: nothing moves");
            assert_eq!(said(&mut h), 1, "{first} {hidden:?}: on the way to its tools");
        }
    }
}

/// Batch 1308, the owner: "On the close button confirmation dialog, remove VRChat when it's not running". The row names what runs, and what
/// stops while it asks goes from it.
#[cfg(windows)]
#[test]
fn home_s_close_names_only_what_runs() {
    let mut h = where_signed_in(Vec::new());
    h.snap.vrchat.running = false;
    h.snap.steamvr.running = true;
    h.snap.virtual_desktop_active = true;
    h.settle();
    let press = |h: &mut Harness| {
        let power = h.ctx.read_response(egui::Id::unique("home-quit-everything")).expect("Home's power button").rect.center();
        h.press(power);
        h.release(power);
        h.frame(Vec::new());
    };
    let named = |h: &mut Harness| {
        let texts = h.texts();
        ["VRChat", "SteamVR", "Virtual Desktop"].map(|name| texts.lines().any(|l| l.trim() == name))
    };
    press(&mut h);
    assert_eq!(named(&mut h), [false, true, true]);
    h.snap.steamvr.running = false;
    h.frame(Vec::new());
    assert_eq!(named(&mut h), [false, false, true]);
    // VRChat started while it asks: it is there to choose, and not chosen for the person.
    h.snap.vrchat.running = true;
    h.frame(Vec::new());
    assert_eq!(named(&mut h), [true, false, true]);
}

/// Batch 1308, the owner: "Remove the "play on desktop" icon from the steamvr overlay menu". In SteamVR's menus Home plays in VR alone, across
/// the row; the window keeps both. An invite's own two buttons go the same way.
#[cfg(windows)]
#[test]
fn in_steamvr_s_menus_home_plays_in_vr_alone() {
    let mut h = where_signed_in(Vec::new());
    let at = |h: &Harness, name: &str| orbiters_ui::widgets::control(&h.ctx, name).map(|(r, _)| r);
    let (vr, desk) = (at(&h, "Play in VR").expect("in VR"), at(&h, "Play in Desktop").expect("on the desktop"));
    crate::pages::on_dashboard(false, || h.settle());
    assert_eq!(at(&h, "Play in Desktop"), None);
    assert!((at(&h, "Play in VR").expect("in VR").width() - vr.union(desk).width()).abs() < 1.0, "across both places");
    assert!(!h.texts().contains("Keyboard and mouse, no headset"));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_home_close_confirms_only_vrchat() {
    use crate::pages::launcher::vr_start::arm_quit_for_fixture;
    use crate::parts::quit_all::Selection;
    use orbiters_core::launcher::{Game, LaunchMode};
    let mut home = where_signed_in(Vec::new());
    let mut data = (*home.state.launcher_mut().data_for_tests()).clone();
    data.invites.clear();
    data.game = Game::Running(LaunchMode::Desktop);
    data.desktop_game = Some(42);
    data.home_features = Some(Default::default());
    home.snap.launcher.desktop_game = data.desktop_game;
    home.snap.launcher.home_features = data.home_features;
    home.state.launcher_mut().set_data(Arc::new(data));
    home.settle();
    let power = home.ctx.read_response(egui::Id::unique("home-quit-everything")).expect("Home's power button").rect.center();
    home.press(power);
    home.release(power);
    let texts = home.texts();
    assert!(texts.lines().any(|s| s == "Close"), "{texts}");
    assert!(!texts.contains("SteamVR") && !texts.contains("Virtual Desktop"), "{texts}");

    let cache = crate::pages::cache_root();
    std::fs::create_dir_all(&cache).unwrap();
    let mut canvas = crate::overlay::Canvas::new(1048, 780);
    for armed in [false, true] {
        if armed {
            arm_quit_for_fixture(canvas.ctx(), u64::MAX, Selection::all(true));
        }
        let mut draw = |ui: &mut egui::Ui| {
            ui.painter().rect_filled(ui.max_rect(), 0.0, ui.visuals().panel_fill);
            let mut cx = Cx { ctl: &home.ctl, snap: &home.snap, toasts: &mut home.toasts, entered: 0.0, visit: 1, windowed: true, gpu: None, top: 40.0, go: None };
            show(ui, &mut cx, &mut home.state);
        };
        let start = home.time + if armed { 2.0 } else { 0.0 };
        for frame in 0..5 {
            canvas.paint_ui(start + f64::from(frame) * 0.15, &mut draw);
        }
        let rgba = canvas.paint_ui(start + 1.0, draw);
        let path = cache.join(format!("home-quit-{armed}.png"));
        image::RgbaImage::from_raw(1048, 780, rgba.to_vec()).unwrap().save(&path).unwrap();
        println!("{}", path.display());
    }
}

/// The labels Home shows, and a press on one of them.
fn press_on(h: &mut Harness, label: &str) {
    let (rect, enabled) = widgets::control(&h.ctx, label).unwrap_or_else(|| panic!("{label:?} is not there"));
    assert!(enabled, "{label:?} is greyed");
    h.press(rect.center());
    h.release(rect.center());
    h.settle();
}

fn on_feedback(member: Option<&str>, open: bool) -> Harness {
    let mut h = Harness::new();
    widgets::watch_controls();
    h.state.feedback_mut().stage(member, open, &[("2026-12-24T14:29:01Z", "window: the page Home opened"), ("2026-12-24T14:29:40Z", "capture: closed")]);
    h.settle();
    h.state.open_feedback(orbiters_core::feedback::Kind::Idea);
    h.settle();
    assert_eq!(h.page(), Page::Suggest);
    h
}

fn there(h: &Harness, label: &str) -> bool {
    widgets::control(&h.ctx, label).is_some()
}

/// The owner's ruling (2026-12-24): an idea is public unless its author's switch is off, the switch is only an idea's, and a change of
/// kind never takes "public" along; the switch is on again for the next idea.
#[test]
fn an_idea_goes_public_unless_switched_off_and_nothing_else_ever_does() {
    use orbiters_core::feedback::{Kind, Went};
    let mut h = on_feedback(Some("production/1"), true);
    h.state.feedback_mut().stage_words(Kind::Idea, None, "A bigger clock", false);
    h.settle();
    assert!(h.texts().contains("Everybody can read it in the Idea Box, with your name."));
    press_on(&mut h, "Send");
    h.state.feedback_mut().stage_words(Kind::Idea, None, "A bigger clock", true);
    h.settle();
    assert!(h.texts().contains("Only you and the Orbiters team can read it."));
    press_on(&mut h, "Send");
    h.state.feedback_mut().stage_words(Kind::Idea, None, "A bigger clock", false);
    h.settle();
    press_on(&mut h, "Feedback");
    let texts = h.texts();
    assert!(texts.contains("Only you and the Orbiters team can read it.") && !texts.contains("Public"), "{texts}");
    press_on(&mut h, "Send");
    let public: Vec<_> = h.state.feedback_mut().sent.iter().map(|n| (n.kind, n.public())).collect();
    assert_eq!(public, [(Kind::Idea, true), (Kind::Idea, false), (Kind::Feedback, false)]);
    let ids: std::collections::HashSet<_> = h.state.feedback_mut().sent.iter().map(|n| n.client_id.clone()).collect();
    assert_eq!(ids.len(), 3, "each is another one to Orbiters");
    // Not reached: the words stay, and the same goes again under its number.
    h.state.feedback_mut().stage_went(Went::Unreached);
    h.settle();
    assert_eq!(h.state.feedback_mut().text(), "A bigger clock");
    press_on(&mut h, "Try again");
    let sent = &h.state.feedback_mut().sent;
    assert_eq!(sent[3].client_id, sent[2].client_id);
}

/// Where Orbiters does not take ideas at their own place yet, they go to the team alone: no switch, and nothing on the page says
/// "public"; the switch comes once Orbiters says it can.
#[test]
fn with_its_place_closed_an_idea_offers_no_public_switch() {
    use orbiters_core::feedback::Kind;
    let mut h = on_feedback(Some("production/1"), false);
    h.state.feedback_mut().stage_words(Kind::Idea, None, "A bigger clock", false);
    h.settle();
    let texts = h.texts();
    assert!(texts.contains("Only you and the Orbiters team can read it."), "{texts}");
    assert!(!texts.contains("Public") && !texts.contains("Everybody can read it") && !there(&h, "Add a picture"), "{texts}");
    press_on(&mut h, "Send");
    assert_eq!(h.state.feedback_mut().sent.len(), 1);
    h.state.feedback_mut().stage(Some("production/1"), true, &[]);
    h.settle();
    let texts = h.texts();
    assert!(texts.contains("Public") && texts.contains("Everybody can read it in the Idea Box, with your name."), "{texts}");
}

/// A problem: a choice is enough, what goes can be read first, and what was read is what goes.
#[test]
fn a_problem_says_what_goes_with_it_before_it_goes() {
    use orbiters_core::feedback::Kind;
    let mut h = on_feedback(None, false);
    press_on(&mut h, "Problem");
    assert!(widgets::control(&h.ctx, "Send").is_some_and(|(_, enabled)| !enabled), "nothing said yet");
    press_on(&mut h, "A menu is wrong");
    assert!(h.texts().contains("You're signed out: the team can read it, but can't answer you."));
    h.state.feedback_mut().stage_reading();
    h.settle();
    let sealed = h.state.feedback_mut().made_now().expect("made while it is read");
    // What goes is long: Send is further down the page.
    let wheel = vec![Event::PointerMoved(pos2(600.0, 400.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -2000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }];
    h.frame(wheel);
    h.settle();
    press_on(&mut h, "Send");
    let sent = &h.state.feedback_mut().sent;
    assert_eq!((sent[0].kind, sent[0].choice, sent[0].public()), (Kind::Problem, Some("menu_wrong"), false));
    assert_eq!(sent[0].report.as_ref().unwrap().bytes(), sealed.bytes());
    assert!(String::from_utf8_lossy(sealed.bytes()).contains("window: the page Home opened"));
}

/// Signed out, an idea waits for the sign-in with its words kept; Settings opens where that is.
#[test]
fn signed_out_an_idea_keeps_its_words_and_offers_the_sign_in() {
    let mut h = on_feedback(None, false);
    h.state.feedback_mut().stage_words(orbiters_core::feedback::Kind::Idea, None, "A bigger clock", false);
    h.settle();
    assert!(!there(&h, "Send") && there(&h, "Sign in") && !there(&h, "Add a picture"));
    press_on(&mut h, "Sign in");
    assert!(h.state.feedback_mut().sent.is_empty());
    assert_eq!(h.state.feedback_mut().text(), "A bigger clock");
    assert!(h.state.holds(), "the window does not close to the tray over it");
}

fn on_talk(answered: impl FnOnce(&mut orbiters_core::feedback::mine::Talk)) -> Harness {
    let mut h = on_feedback(Some("production/1"), true);
    let (list, mut talk) = crate::screenshot::sample_feedback();
    answered(&mut talk);
    h.state.feedback_mut().stage_mine(list, Some(talk));
    h.settle();
    h
}

fn down(h: &mut Harness) {
    h.frame(vec![Event::PointerMoved(pos2(600.0, 400.0)), Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -4000.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE, source: egui::MouseWheelSource::Wheel }]);
    h.settle();
}

/// What was sent shows under the page with its state, and one pressed opens whole; Escape and Back go to the list, not to Home.
#[test]
fn what_was_sent_is_listed_and_one_opens_with_its_conversation() {
    let mut h = on_feedback(Some("production/1"), true);
    let (list, talk) = crate::screenshot::sample_feedback();
    h.state.feedback_mut().stage_mine(list, None);
    down(&mut h);
    let texts = h.texts();
    assert!(texts.contains("What you sent") && texts.contains("New answer") && texts.contains("Fixed in 0.3.18") && texts.contains("A menu is wrong"), "{texts}");
    let (list, _) = crate::screenshot::sample_feedback();
    h.state.feedback_mut().stage_mine(list, Some(talk));
    h.settle();
    let texts = h.texts();
    assert!(texts.contains("Would twice the size be enough") && texts.contains("Orbiters team") && !texts.contains("Your idea"), "{texts}");
    press_on(&mut h, "Back");
    assert_eq!(h.page(), Page::Suggest);
    let texts = h.texts();
    assert!(texts.contains("What you sent") && !texts.contains("Would twice the size be enough"), "{texts}");
    // Signed out, nothing of it stays.
    h.state.feedback_mut().stage(None, false, &[]);
    h.settle();
    assert!(!h.texts().contains("What you sent"));
}

/// An answer not taken keeps its words, and the same words go again under the same number; taken, they are in the conversation.
#[test]
fn an_answer_is_kept_until_orbiters_has_it() {
    use orbiters_core::feedback::mine::{Fail, From, Message, Status};
    let mut h = on_talk(|_| {});
    down(&mut h);
    assert!(widgets::control(&h.ctx, "Send").is_some_and(|(_, enabled)| !enabled), "nothing written yet");
    h.state.feedback_mut().mine.write(41, "Both arms, please.");
    h.settle();
    assert!(h.state.holds());
    press_on(&mut h, "Send");
    let first = h.state.feedback_mut().mine.number(41);
    h.state.feedback_mut().mine.said(41, Err(Fail::Refused("Wait for the team's answer.".into())));
    h.settle();
    let texts = h.texts();
    assert!(texts.contains("Wait for the team's answer.") && texts.contains("What you wrote is still here."), "{texts}");
    press_on(&mut h, "Send");
    assert_eq!(h.state.feedback_mut().mine.number(41), first);
    h.state.feedback_mut().mine.said(41, Ok(Message { id: 920, from: From::You, text: "Both arms, please.".into(), status: Status::New, done_version: None, created_at: 1_798_113_605 }));
    h.settle();
    assert!(h.texts().contains("Both arms, please.") && !h.state.holds());
    assert_eq!(h.state.feedback_mut().mine.done, ["Say 41", "Say 41"]);
}

/// Deleting asks once more, and says what goes; an idea the team took out has no switch.
#[test]
fn deleting_asks_first_and_an_idea_taken_out_has_no_switch() {
    let mut h = on_talk(|talk| (talk.item.withdrawn, talk.item.public, talk.item.public_url) = (true, false, None));
    assert!(h.texts().contains("The team took it out of the Idea Box") && !there(&h, "Open in the Idea Box"));
    down(&mut h);
    press_on(&mut h, "Delete");
    assert!(h.state.feedback_mut().mine.done.is_empty());
    press_on(&mut h, "Keep it");
    press_on(&mut h, "Delete");
    press_on(&mut h, "Delete it?");
    assert_eq!(h.state.feedback_mut().mine.done, ["Delete 41"]);
}

/// Orbiters has it: said so, and the next one starts empty with its switch on.
#[test]
fn once_sent_it_says_so_and_the_next_starts_anew() {
    use orbiters_core::feedback::{Kind, Went};
    let mut h = on_feedback(Some("production/1"), true);
    h.state.feedback_mut().stage_words(Kind::Idea, None, "A bigger clock", true);
    h.state.feedback_mut().answered(Went::Sent { picture: Some(false), url: None });
    h.settle();
    let texts = h.texts();
    assert!(texts.contains("Sent. Thank you!") && texts.contains("Your picture could not be kept. The rest arrived."), "{texts}");
    assert!(!h.state.holds());
    press_on(&mut h, "Write another");
    assert_eq!(h.state.feedback_mut().text(), "");
    assert!(h.texts().contains("Everybody can read it in the Idea Box, with your name."));
}

/// Behind Customize under the avatar's feet, for the animations that have it: a pad to draw on, whose drawing the avatar takes once the hand
/// rests, with undo, clear and its own drawing again; and a model from a file, or the shark. All of it with the keyboard too.
#[test]
fn a_person_draws_for_the_avatar_and_chooses_who_it_holds() {
    use crate::home_character::own::{tests as files, Whose};
    widgets::watch_controls();
    let mut h = Harness::new();
    let there = |h: &Harness, label: &str| widgets::control(&h.ctx, label);
    let key = |key, modifiers, pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
    let strokes = |h: &Harness| h.state.character.own().strokes().clone();
    h.state.standing = Some((figure::place(Rect::from_min_size(Pos2::ZERO, vec2(1048.0, 780.0)), false).unwrap(), 1.0));
    h.state.character.stand_in(|_, _| {}, "first-sip");
    h.settle();
    assert!(there(&h, figure::CHANGE).is_some() && there(&h, own::DRAW).is_none() && there(&h, own::MODEL).is_none());
    h.state.character.stand_in(|_, _| {}, "hello-in-there");
    h.settle();
    press_on(&mut h, own::DRAW);
    let pad = there(&h, "What it draws on the glass").expect("the pad").0;
    assert!(pad.width() > 200.0 && (pad.width() - pad.height()).abs() < 1.0 && pad.bottom() < 780.0, "{pad:?}");
    assert!(!there(&h, own::BUILT_IN).unwrap().1);
    // A stroke with the mouse: the avatar has it once the hand rests, not before.
    h.press(pad.center() - vec2(60.0, 0.0));
    for i in 1..=12 {
        h.frame(vec![Event::PointerMoved(pad.center() + vec2(-60.0 + 10.0 * i as f32, 4.0 * i as f32))]);
    }
    h.release(pad.center() + vec2(60.0, 48.0));
    assert!(strokes(&h).is_empty());
    h.settle();
    let drawn = strokes(&h);
    assert!(drawn.len() == 1 && drawn[0].len() > 9 && drawn[0][0][0] < 0.35 && drawn[0].last().unwrap()[0] > 0.65, "{drawn:?}");
    // One with the arrow keys: Space sets the pen down and lifts it.
    h.ctx.memory_mut(|m| m.request_focus(own::pad_id()));
    h.frame(vec![]);
    h.frame(vec![key(Key::Space, Modifiers::NONE, true), Event::Text(" ".into())]);
    h.frame(vec![key(Key::Space, Modifiers::NONE, false), key(Key::ArrowRight, Modifiers::NONE, true)]);
    (0..30).for_each(|_| h.frame(vec![]));
    h.frame(vec![key(Key::ArrowRight, Modifiers::NONE, false), key(Key::Space, Modifiers::NONE, true)]);
    h.settle();
    let two = strokes(&h);
    assert!(two.len() == 2 && two[1].len() > 9 && two[1][0] == [0.5, 0.5] && two[1].last().unwrap()[0] > 0.6, "{two:?}");
    // Undone; cleared, the avatar keeps what it has; its own again.
    h.frame(vec![key(Key::Z, Modifiers::COMMAND, true)]);
    h.settle();
    assert_eq!(strokes(&h), drawn);
    press_on(&mut h, "Clear");
    assert_eq!(strokes(&h), drawn);
    press_on(&mut h, own::BUILT_IN);
    assert!(strokes(&h).is_empty() && h.state.clothes.is_open());
    h.frame(vec![key(Key::Escape, Modifiers::NONE, true)]);
    h.settle();
    assert!(!h.state.clothes.is_open() && there(&h, own::BUILT_IN).is_none() && h.page() == Page::Home);
    // A press anywhere beside it closes it, on the avatar too (which stands right beside it).
    press_on(&mut h, own::DRAW);
    let lane = h.state.standing.unwrap().0.lane;
    let beside = pos2((lane.left + lane.right) * 0.5, 200.0);
    h.press(beside);
    h.release(beside);
    h.settle();
    assert!(!h.state.clothes.is_open());
    // Another animation: what it has in the same place.
    h.state.character.stand_in(|_, _| {}, "best-friend");
    h.settle();
    press_on(&mut h, own::MODEL);
    assert!(there(&h, own::YOURS).is_some_and(|c| c.1) && there(&h, own::SHARK).is_none());
    let dir = files::folder("page");
    let ctx = h.ctx.clone();
    for (path, holds) in [(dir.join("none.glb"), None), (files::model(&dir), Some("Teddy.obj"))] {
        h.state.character.bring(&ctx, Whose::Friend, path);
        frames_until(&mut h, "the file is read", |h| h.state.character.own().coming(Whose::Friend).is_none());
        h.settle();
        assert_eq!((h.state.character.own().name(Whose::Friend), h.state.character.own().why_not(Whose::Friend).is_some()), (holds, holds.is_none()));
        assert_eq!(h.texts().contains("could not be opened"), holds.is_none());
    }
    press_on(&mut h, own::SHARK);
    assert_eq!(h.state.character.own().name(Whose::Friend), None);
    // The hat, in the window that is open: three files go into it, one of them no model; it is taken out again.
    h.state.character.stand_in(|_, _| {}, "magic-hat");
    h.settle();
    assert!(h.texts().contains("Stars, a bow and a heart") && there(&h, own::TAKE_OUT).is_none());
    let hat = |h: &Harness| [0, 1, 2].map(|i| h.state.character.own().name(Whose::Hat(i)).is_some());
    for path in [files::model(&dir), dir.join("none.glb"), files::model(&dir)] {
        let at = hat(&h).iter().position(|p| !p).unwrap();
        h.state.character.bring(&ctx, Whose::Hat(at), path);
        frames_until(&mut h, "the file is read", |h| h.state.character.own().coming(Whose::Hat(at)).is_none());
        h.settle();
    }
    assert_eq!(hat(&h), [true, true, false]);
    press_on(&mut h, own::TAKE_OUT);
    assert_eq!(hat(&h).iter().filter(|p| **p).count(), 1);
    h.state.character.stand_in(|_, _| {}, "first-sip");
    h.settle();
    assert!(!h.state.clothes.is_open() && there(&h, own::YOURS).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
